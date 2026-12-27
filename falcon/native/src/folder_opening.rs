//! Folder opening, scan landings, native pickers, and sort and resume memory.
//! `wire` registers the opening and cap callbacks and delegates the sort menu.
//! `frame` drains openings and rereads and records resume positions at their original timer sites.
//!
//! Readable by others: `memory` shares the last folder with photos, the scan's on-screen
//! folder and the sort and resume memory. `generation()` is the live list's generation, which
//! folder opening alone bumps; features compare against it (startup's workers clone it from
//! `FolderMemory::generation` before `State` exists). Library and rendering share the scan tags and
//! presentation notification (`scans()`). File operations share the reread and its landing request.
//! The colour, export and Library title pickers, the timer and the save sequence use the picker
//! channel and its open latch (`picker()`); startup uses the existing explicit-open action.
//! Shutdown cancels an unfinished date read through `cancel_date_taken_on_close`.
//! The timer publishes the length of its list snapshot through `Shared::publish_frame_length`.

use crate::*;
use window_state::Frame;

// Test-only laps: where a landing's time goes, part by part (`folder_landing_tests.rs` reads them). Nothing in
// the app: `lap` is an empty function there.
#[cfg(test)]
type Laps = Option<(Instant, Vec<(&'static str, Duration)>)>;
#[cfg(test)]
thread_local! {
    pub(crate) static LAPS: RefCell<Laps> = const { RefCell::new(None) };
}
#[cfg(test)]
fn lap(name: &'static str) {
    LAPS.with(|l| if let Some((at, laps)) = l.borrow_mut().as_mut() {
        let now = Instant::now();
        laps.push((name, now - *at));
        *at = now;
    });
}
#[cfg(not(test))]
#[inline(always)]
fn lap(_: &'static str) {}

// ── open a folder (drag-drop / argv / picker): swap the shot list, reset per-folder state ──
// Split into three parts so the multi-second `scan_folder` can run OFF the UI thread (U1, RED):
//   flush_old()  — persist the OUTGOING folder's cull state (N1 guard); runs before we lose it.
//   apply_scan() — the UI-thread SWAP (Part B): atomic shots swap + generation bump + cache reset.
//   order_again  — a sort pick and a Date taken landing: the list on screen is ordered from memory on
//                  a worker (`resort`), and apply_scan lands it by photo; no folder is listed (lag8).
//   start_listing — a file operation's reread (R13): scan on its own thread, the tick applies it only
//                  if the folder really changed (`file_queue::Reread`).
//   take_out     — a delete's landing at its press: flush → apply, with no scan (`support::take_out_scan`).
//   begin_open   — explicit opens share target resolution and a scan worker. begin_reload supplies
//                  an ordinary request; a front-page entry or Back carries its proposed history.
//                  The tick accepts the newest scan, flushes the outgoing folder, then swaps.

type FolderPrefs = Rc<RefCell<Vec<(String, String)>>>;
type PhotoPresented = Arc<(Mutex<u64>, std::sync::Condvar)>;
type PickResult = (PickKind, Option<PathBuf>);

pub(crate) fn cancel_date_taken_on_close(folders: &folder_table::FolderTable) {
    *folders.row().taken_pass.borrow_mut() = None;
}

pub(crate) struct State {
    pub(crate) memory: FolderMemory,
    scans: Scans,
    picker: Picker,
    pub(crate) rereads: Reread,
    actions: Actions,
    // The Library owner supplies its open session.
    library_opening: Rc<RefCell<library_open::OpenSession>>,
    local: Local,
}

struct Local {
    in_front: Cell<Option<bool>>, // Falcon in front, as last known: the refresh on coming back compares against it
    last_lv_idx: Cell<usize>,
}

impl State {
    pub(crate) fn new(
        memory: FolderMemory, scans: Scans, picker: Picker, rereads: Reread, actions: Actions,
        library_opening: Rc<RefCell<library_open::OpenSession>>,
    ) -> Self {
        Self {
            memory, scans, picker, rereads, actions, library_opening,
            local: Local {
                in_front: Cell::new(None),
                // D2: the last shot index recorded into the resume LRU (one update per settled shot change).
                last_lv_idx: Cell::new(usize::MAX),
            },
        }
    }

    /// An empty landing has a scanned folder. An argv photo can still be resolving before
    /// the scan overlay is raised. Neither is a bare start.
    pub(crate) fn start_screen_shown(&self, app: &MainWindow) -> bool {
        app.get_empty_state() && app.get_photo_view_shown() && !app.get_scanning()
            && self.memory.scanned_dir.borrow().is_empty()
            && self.scans.resolving.get() != Some(self.scans.scan_id.load(Ordering::Relaxed))
    }

    /// An explicit open is on its way: its target is being resolved, or its folder read.
    pub(crate) fn open_in_flight(&self, app: &MainWindow) -> bool {
        in_flight(app, &self.scans.resolving, &self.scans.scan_id)
    }

    // An explicit reopen reads the current folder with its photo still on
    // screen. It deliberately has no scanning overlay or ordinary input hold.
    pub(crate) fn reopening_for_crumb(&self) -> bool {
        self.scans.reopen_pending.borrow().holds_crumb(self.scans.scan_id.load(Ordering::Relaxed), Instant::now())
    }

    pub(crate) fn take_out_action(&self) -> &dyn Fn(file_queue::TakeOut) {
        &*self.actions.take_out
    }

    pub(crate) fn note_own_move(&self, dir: &Path, pairs: &[(PathBuf, PathBuf)]) {
        self.rereads.reread.borrow_mut().note_own_move(dir, pairs);
    }

    /// The native file picker's channel and its open latch: the colour and export pickers send their results
    /// into it, and the save sequence drains it.
    pub(crate) fn picker(&self) -> &Picker {
        &self.picker
    }

    /// The scans' tags and the photo-presented notification, for the rendering notifier.
    pub(crate) fn scans(&self) -> &Scans {
        &self.scans
    }

    /// The live list's generation (`FolderMemory::generation`), for the features that compare against it.
    pub(crate) fn generation(&self) -> &Arc<AtomicU64> {
        self.memory.generation()
    }
}

impl Shared {
    pub(crate) fn publish_frame_length(&self, len: usize) {
        self.photos.len.store(len, Ordering::Relaxed);
    }
}

#[path = "front_nav.rs"]
pub(crate) mod front_nav;
#[path = "folder_edges.rs"]
pub(crate) mod folder_edges;

pub(crate) fn publish_landing(app: &MainWindow, dir: &Path, front_page: bool) {
    let (path, name) = if front_page {
        (dir.to_string_lossy(), identity::folder_own_name(dir))
    } else { ("".into(), "".into()) };
    app.set_front_page_name(name.as_ref().into());
    app.set_front_page_folder(path.as_ref().into());
    let crumbs = if front_page { title_row::crumbs(dir, None) } else { Vec::new() };
    title_row::set_crumbs(app, &crumbs);
}

use falcon_decode::dir_class::Platform;

#[cfg(test)]
thread_local! {
    pub(crate) static OPEN_PLATFORM: Cell<Platform> = const { Cell::new(Platform::HERE) };
}

/// Take the same platform to both workers that the tree and search used on the interface thread.
pub(crate) fn open_platform() -> Platform {
    #[cfg(test)]
    { OPEN_PLATFORM.get() }
    #[cfg(not(test))]
    { Platform::HERE }
}

/// Both explicit scan workers start here, before a lookup inside the folder (even the review
/// file's existence). Automatic rereads and walks use the ordinary catalogue directly.
fn cloud_listing(platform: Platform, dir: &Path, cancelled: impl Fn() -> bool) -> Option<std::io::Result<falcon_decode::FolderCatalogue>> {
    // The scan worker keeps the download policy it has: after the directory pass it reads the
    // review data, the export record and photo headers exactly as before this guard existed.
    // The guard saves and restores whatever policy it finds.
    falcon_decode::FolderCatalogue::read_cloud_open(platform, dir, cancelled)
}

/// Finish the opened folder first. Only a successful, photo-less listing can start the bounded look.
pub(crate) fn finish_open(mut catalogue: falcon_decode::FolderCatalogue, cancelled: impl Fn() -> bool + Send + Sync + 'static)
    -> std::io::Result<(falcon_decode::FolderScan, bool)> {
    let scan = catalogue.finish(&cancelled)?;
    let kind = catalogue.landing(!scan.shots.is_empty(), roll_view::app_walk_config, cancelled);
    Ok((scan, kind == falcon_decode::walk::FolderLanding::FrontPage))
}

#[derive(Clone)]
pub(crate) struct FolderMemory {
    /// Accepted photo or front-page folder. Unset on launch, on an unreadable open and on No photos.
    pub(crate) open_folder: Rc<RefCell<Option<PathBuf>>>,
    pub(crate) front: Rc<RefCell<front_nav::State>>,
    /// A card's "Show all in library" asked for the Library on this folder: until its open lands (or ends another way) the
    /// Library starts no roll on the folder open before it (`library_bridge::roll_held`).
    pub(crate) library_for: Rc<RefCell<Option<PathBuf>>>,
    pub(crate) cur_dir: Rc<RefCell<String>>,
    pub(crate) last_scanned_dir: Rc<RefCell<support::LastScannedDir>>,
    pub(crate) scanned_dir: Rc<RefCell<String>>,
    shown_folder: Rc<RefCell<support::ShownFolder>>,
    pub(crate) viewed_lru: FolderPrefs,
    pub(crate) sort_lru: FolderPrefs,
    pub(crate) sort_last_used: Rc<RefCell<String>>,
    generation: Arc<AtomicU64>,
}

impl FolderMemory {
    pub(crate) fn land(&self, dir: &Path, has_photos: bool, front_page: bool, identity: Option<support::FolderId>) {
        let spelling = dir.to_string_lossy();
        if has_photos {
            *self.cur_dir.borrow_mut() = spelling.to_string();
        }
        self.last_scanned_dir.borrow_mut().record(&spelling, has_photos);
        *self.scanned_dir.borrow_mut() = spelling.to_string();
        self.shown_folder.borrow_mut().record(&spelling, identity);
        *self.open_folder.borrow_mut() = (has_photos || front_page).then(|| dir.to_owned());
    }

    /// The live list's generation. Startup's worker contexts clone it before `State` exists; features read it
    /// through `State::generation`.
    pub(crate) fn generation(&self) -> &Arc<AtomicU64> {
        &self.generation
    }


    pub(crate) fn new(boot: &Settings, init_dir_str: &str, len0: usize) -> Self {
        // loaded at boot (direct launch), seed it with the REMEMBERED last folder so the picker still
        // opens there and settings keep the memory — NOT a load. flush_old's `!old.is_empty()` guard
        // means this can never wipe that folder's selection (empty shots → no flush).
        let cur_dir = Rc::new(RefCell::new(boot.last_dir.clone()));
        // v0.8.98 (v0.8.97-audit C9): the SCAN domain's own folder memory, which is NOT `cur_dir`. The
        // line above is deliberately "the last folder that actually had PHOTOS"; apply_scan's
        // same-folder test needs "the last folder a scan LANDED on", and using `cur_dir` for both let a
        // photo-less open — and a plain no-argv launch, where `cur_dir` starts on the remembered folder
        // the picker will open — leave the test stale, so the next genuine open looked like a rescan and
        // never resolved the panels. See support::LastScannedDir for the full argument and the seed rule
        // (`len0 > 0` = the same condition that gates the boot panel resolution below).
        let last_scanned_dir = Rc::new(RefCell::new(support::LastScannedDir::at_boot(init_dir_str, len0 > 0)));
        // v0.8.121 (Round-B fix F20 = audit Y3): the same scan-domain answer as a plain string, for the
        // events centre's folder-identity rule (O6's `resume_target`, and the delete record's
        // `can-recover`). O6 wired both to `cur_dir` — the photos-only memory — so opening a folder with
        // NO photos left `cur_dir` naming the previous one: the "resume where you were?" row kept a live
        // pill that could only bounce off an empty shot list, silently, and a live delete record kept
        // offering a Recover that would restore into (and reload) the folder the user had just left.
        // Seeded by `LastScannedDir::at_boot`'s own rule, which is exactly when the boot resume entry is
        // minted, so the boot offer survives and any photo-less landing retires it.
        let scanned_dir: Rc<RefCell<String>> =
            Rc::new(RefCell::new(if len0 > 0 { init_dir_str.to_owned() } else { String::new() }));
        // R1 alias (1 November safety round): …and that folder's physical identity, so an explicit open
        // of it under another spelling is still a same-folder reopen (`support::ShownFolder`).
        let shown_folder = Rc::new(RefCell::new(support::ShownFolder::default()));
        // v0.3.61: the resume-at-last-shot LRU — (folder, last-viewed shot) pairs in Falcon's OWN
        // settings (NOT the folder JSON, so folders stay clean until culled). Seeded from settings,
        // updated on settle, queried on folder open, serialised via build_settings.
        let viewed_lru = Rc::new(RefCell::new(boot.last_viewed.clone()));
        // v0.8.49: the sort machinery's live state — the per-folder sort MRU (settings), the global
        // last-PICKED spec, the CURRENT folder's json-resident attrs (sort/resume), and whether its
        // selection JSON exists (the persistence routing flag; owner rule 3: json folders keep their
        // attrs in the json and consume no MRU cap slot). Seeded for the boot folder further down.
        let sort_lru = Rc::new(RefCell::new(boot.sort_folders.clone()));
        let sort_last_used = Rc::new(RefCell::new(boot.sort_last_used.clone()));
        // (The folder's json-resident attrs and the routing flag are the folder's own:
        // `folder_table::FolderRow::attrs` and `had_file`.)
        // The live list's generation: every landing bumps it in the critical section that installs the list
        // (`apply_scan`), so a worker or a captured identity that compares against it drops what it did for a
        // folder that has since been replaced. Folder opening is its one writer.
        let generation = Arc::new(AtomicU64::new(0));
        let open_folder = Rc::new(RefCell::new((len0 > 0).then(|| PathBuf::from(init_dir_str))));
        Self { front: Rc::default(), library_for: Rc::default(), open_folder, cur_dir, last_scanned_dir, scanned_dir, shown_folder, viewed_lru, sort_lru, sort_last_used, generation }
    }
}

pub(crate) struct Scans {
    resolving: Rc<Cell<Option<u64>>>,
    // Only the failed request can hand its retained partial folder to the reread.
    // Every explicit open, including a Library open, changes scan_id immediately.
    recovering: Rc<Cell<Option<u64>>>,
    final_taken: Cell<Option<u64>>,
    pub(crate) scan_done: Arc<Mutex<Option<ScanDone>>>,
    pub(crate) early_scan: Arc<Mutex<Option<ScanDone>>>,
    pub(crate) photo_open_id: Arc<AtomicU64>,
    pub(crate) photo_presented: PhotoPresented,
    pub(crate) scan_id: Arc<AtomicU64>,
    pub(crate) resolved_open: Arc<Mutex<Option<support::ResolvedOpen>>>,
    scan_hud: Rc<RefCell<support::ScanHudMemory>>,
    reopen_pending: Rc<RefCell<support::PendingReopen>>,
    sort_reload_req: Arc<Mutex<Option<PathBuf>>>,
}

/// `State::open_in_flight`, on the scans' own cells.
fn in_flight(app: &MainWindow, resolving: &Cell<Option<u64>>, scan_id: &AtomicU64) -> bool {
    app.get_scanning() || resolving.get() == Some(scan_id.load(Ordering::Relaxed))
}

impl Scans {
    fn accept_listing(
        &self, app: &MainWindow, reread: &mut file_queue::Reread, generation: u64, pushes: u64,
        stamps: Option<&support::ListingStamps>, holds: impl FnOnce() -> support::LandingHolds,
    ) -> file_queue::Acceptance {
        let recovering = self.recovering.get() == Some(self.scan_id.load(Ordering::Relaxed)) && app.get_opening_photo();
        let mut accepted = reread.accept(generation, pushes, stamps, !app.get_front_page_folder().is_empty(), || {
            let mut holds = holds();
            if recovering {
                // This listing replaces the retired scan. A step past a loading tile
                // waits for this very list too. Keep dialogs and the welcome guide.
                holds.opening_photo = false;
                if app.get_opening_boundary_wait() { holds.modal_open = app.get_inspection_blocked(); }
            }
            holds.any()
        });
        if let file_queue::Acceptance::Land(done, _) = &mut accepted {
            if recovering {
                // After all freshness checks, promote this new listing as the final
                // stage of the photo on screen. Its source checks, Undo, view and
                // pending navigation belong to that photo, never the failed target.
                done.id = self.photo_open_id.load(Ordering::Relaxed);
                self.recovering.set(None);
            }
        }
        accepted
    }

    /// `State::open_in_flight` as a check that owns its cells (the work done ahead of a first use waits for the photo
    /// Falcon was started with: `window_render`, `first_use::first_photo_settled`). At a launch with a target it is true
    /// from the start, before the open itself runs.
    pub(crate) fn in_flight_probe(&self) -> impl Fn(&MainWindow) -> bool + 'static {
        let (resolving, scan_id) = (self.resolving.clone(), self.scan_id.clone());
        move |app| in_flight(app, &resolving, &scan_id)
    }

    pub(crate) fn new(launch_target: bool) -> Self {
        // v0.8.49: a position-chip sort pick posts the folder here — possibly from the Date-taken
        // pre-warm thread — and the tick drives the same proven rescan, landing back on the photo on
        // screen AT THAT MOMENT via select_start. Folder-tag-guarded at the drain exactly like reload_req.
        let sort_reload_req = Arc::new(Mutex::new(None::<PathBuf>));
        // U1: a completed OFF-THREAD folder scan (the tick applies the swap). `scan_id` tags each scan so a
        // second open started mid-scan supersedes the first (only the latest id is applied).
        let scan_done = Arc::new(Mutex::new(None::<ScanDone>));
        let early_scan = Arc::new(Mutex::new(None::<ScanDone>));
        let photo_open_id = Arc::new(AtomicU64::new(0));
        let photo_presented = Arc::new((Mutex::new(0u64), std::sync::Condvar::new()));
        let scan_id = Arc::new(AtomicU64::new(0));
        let resolved_open = Arc::new(Mutex::new(None::<support::ResolvedOpen>));
        let scan_hud = Rc::new(RefCell::new(support::ScanHudMemory::default()));
        // R3 (1 November safety round): the explicit reopen of the folder on screen scanning off-thread.
        let reopen_pending = Rc::new(RefCell::new(support::PendingReopen::default()));
        Self { resolving: Rc::new(Cell::new(launch_target.then_some(0))), recovering: Rc::default(), final_taken: Cell::new(None), scan_done, early_scan, photo_open_id, photo_presented, scan_id, resolved_open, scan_hud, reopen_pending, sort_reload_req }
    }
}

pub(crate) struct Reread {
    pub(crate) landing_name: Rc<RefCell<Option<support::Named>>>,
    pub(crate) reread: Rc<RefCell<file_queue::Reread>>,
    pub(crate) preview_landing: Rc<RefCell<Option<String>>>,
}

impl Reread {
    pub(crate) fn new() -> Self {
        // R2: the photo the next reread lands on, read at acceptance. It is on the interface thread, beside
        // the request and not in it, so a Move worker posting its own request can't drop a Recover's name.
        let landing_name = Rc::new(RefCell::new(None::<support::Named>));
        // R13: the reread after a file operation, off this thread: wanted, listing, or waiting to land.
        let reread = Rc::new(RefCell::new(file_queue::Reread::default()));
        // R6: the photo a take-out landed on, until the person leaves it (`support::on_preview_landing`).
        let preview_landing = Rc::new(RefCell::new(None::<String>));
        Self { landing_name, reread, preview_landing }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum PickKind {
    OpenFolder,
    PinFolder,
    Icc,
    Watermark,
}

pub(crate) struct Picker {
    pub(crate) pick_tx: Sender<PickResult>,
    pub(crate) pick_rx: Rc<Receiver<PickResult>>,
    pub(crate) picker_busy: Rc<Cell<bool>>,
}

impl Picker {
    pub(crate) fn new() -> Self {
        // ── async native file pickers (G7) ──────────────────────────────────────────
        // The blocking rfd dialog freezes the UI thread the whole time it's open. Instead, run each
        // dialog on a throwaway worker thread and hand the chosen PathBuf back over this channel; the UI
        // tick drains it and acts on the main thread (begin_reload / arm_custom_icc / the watermark decode
        // all stay UI-thread as before). `picker_busy` is one latch so a second click can't stack a
        // second native dialog while one is open. (rfd inits COM per-call, so a worker-thread dialog is
        // safe — this is exactly what rfd::AsyncFileDialog does internally.)
        // v0.9.61 (A1.2; ported to the trunk as v0.8.128): the receiver is an `Rc` so the SHUTDOWN TAIL
        // can drain it too. A profile or a watermark picked in the last frame before ⌘Q (or, on the
        // trunk, before the window closes) is a real user choice sitting in this channel; both feed
        // `build_settings`, so letting the tick be the only reader meant the choice was silently thrown
        // away by the very act of quitting. Single-threaded by construction (both ends are the UI
        // thread), so `Rc` is the right handle — a `Receiver` is not `Sync`.
        let (pick_tx, pick_rx) = channel::<(PickKind, Option<PathBuf>)>();
        let pick_rx = Rc::new(pick_rx);
        let picker_busy = Rc::new(Cell::new(false));
        Self { pick_tx, pick_rx, picker_busy }
    }
}

pub(crate) fn open_at_launch(launch_target: Option<PathBuf>, begin_reload: &Rc<dyn Fn(PathBuf)>) {
    if let Some(path) = launch_target {
        let open = begin_reload.clone();
        slint::Timer::single_shot(Duration::ZERO, move || open(path));
    }
}

pub(crate) fn outgoing_flush(
    app: &MainWindow, shots: &Arc<Mutex<identity::LiveList>>, review: &Rc<review_store::ReviewStore>,
    folders: &Rc<folder_table::FolderTable>, rot: &Rc<RotState>, undo_stack: &Rc<RefCell<UndoRedo>>,
    generation: &Arc<AtomicU64>,
) -> Rc<dyn Fn()> {
    let flush_old: Rc<dyn Fn()> = {
        let shots = shots.clone();
        let review = review.clone();
        let folders = folders.clone(); // still the OLD folder's row at this instant: the landing replaces it after this flush
        let rot = rot.clone(); // v0.8.0: the OLD folder's live deltas are still in its row here
        let undo_stack_fo = undo_stack.clone(); // v0.9.61 (A1.1): the outgoing folder's apply drain prunes undo
        let generation_fo = generation.clone(); // v0.9.61 (A1.1): …and is gen-checked like the tick's
        let awz_xr = app.as_weak();
        Rc::new(move || {
            // v0.9.61 (A1.1): DRAIN THE APPLY SLOT FOR THE OUTGOING FOLDER FIRST. `RotState::
            // on_folder_swap` discards whatever is in it a few lines below (finding #5 — a batch that
            // lands after a swap must not mutate the NEW folder), and until now that discard threw away
            // real, already-written work: the files were patched on disk, but this folder's JSON kept
            // listing their deltas, so the next Apply here would rotate them AGAIN. Rebasing them into
            // the snapshot the flush below writes is what makes the swap-time discard honest.
            {
                let live_gen = generation_fo.load(Ordering::Relaxed);
                if let Some((batch_gen, applied)) = rot.take_apply_batch() {
                    if batch_gen == live_gen && !applied.is_empty() {
                        log_event(&format!(
                            "rotation apply: {} written shot(s) rebased into the outgoing folder's journal before the swap",
                            applied.len()
                        ));
                        support::rebase_only(&rot, &undo_stack_fo, &applied);
                    }
                }
            }
            // Flush the OLD folder's selection (to the OLD folder) BEFORE the swap — otherwise a cull
            // change made <~1 s before a folder change (between periodic saves) is lost when we re-seed
            // for the new folder (B4).
            let old = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
            // The OUTGOING folder's row. Its review file is in its own folder: the row's spelling, never
            // `cur_dir`, which is next-launch memory and stays on an EARLIER photo'd folder through an
            // empty landing.
            let row = folders.row();
            // The stars and marks are those of this very list: both were installed in one stretch.
            debug_assert!(
                Arc::ptr_eq(&review.index(), shots.lock().unwrap_or_else(|e| e.into_inner()).index()),
                "the review store is parallel to the live list"
            );
            // The one shared save, as a folder being left asks for it (`SaveReason::Leaving`).
            // N1: only when the OUTGOING folder actually had shots loaded (`save_target`, inside): a
            // photo-less folder has nothing to say, and an empty selection_map must never be written:
            // aimed at `cur_dir`, as this flush once was, it WIPED that earlier folder's ratings. A real
            // folder's ratings are saved by ITS OWN pre-swap flush when you navigate away from it.
            // v0.8.69 (E/H2): if XMP sync is ON, the OLD folder's pending rating deltas are enqueued
            // first, BEFORE the landing reseeds the journal for the new folder (swap path) or drains
            // the barrier (delete path), so a rating changed <1 s before a swap/delete still reaches
            // its sidecar. Issue #11 batch B1: an unchanged folder whose last save is on disk is not
            // rewritten, so a window that changed nothing can't erase another window's edits. Asked
            // here, before the swap's `begin_review_visit`; the attempt record outlives it anyway.
            support::save_row(
                support::SaveReason::Leaving,
                &support::RowView {
                    row: &row,
                    shots: &old,
                    folders: review.index().folders(),
                    ratings: &review.ratings(),
                    marks: &review.marks(),
                    xmp_sync: awz_xr.upgrade().is_some_and(|a| a.get_xmp_sync()),
                },
                support::enqueue_review_data,
            );
        })
    };
    flush_old
}

pub(crate) struct Startup<'a> {
    pub(crate) shots: &'a Arc<Mutex<identity::LiveList>>,
    pub(crate) folders: &'a Rc<folder_table::FolderTable>,
    pub(crate) current: &'a Rc<RefCell<usize>>,
    pub(crate) len_atomic: &'a Arc<AtomicUsize>,
    pub(crate) cur_atomic: &'a Arc<AtomicUsize>,
    pub(crate) undo_stack: &'a Rc<RefCell<UndoRedo>>,
    pub(crate) file_history: &'a Rc<RefCell<support::FileHistory>>,
    pub(crate) file_queue: &'a file_queue::FileQueue,
    pub(crate) sel_status_slot: &'a Arc<Mutex<Option<support::OpResult>>>,
    pub(crate) act_seq: &'a Rc<Cell<u64>>,
    pub(crate) applying_rotations: &'a Arc<AtomicBool>,
    pub(crate) rot: &'a Rc<RotState>,
    pub(crate) review: &'a Rc<review_store::ReviewStore>,
    pub(crate) scrub_dim: &'a Arc<std::sync::atomic::AtomicU32>,
    pub(crate) detail_epoch: &'a Arc<AtomicU64>,
    pub(crate) detail_dim: &'a Arc<AtomicU32>,
    pub(crate) output: &'a Arc<AtomicU32>,
    pub(crate) raw: &'a Arc<AtomicBool>,
    pub(crate) fast: &'a Rc<FastTier>,
    pub(crate) l2: &'a Rc<RefCell<L2Store>>,
    pub(crate) detail: &'a Rc<DetailTier>,
    pub(crate) parked_done: &'a Rc<RefCell<Vec<support::UploadDone>>>,
    pub(crate) meta: &'a Rc<meta::PerShotMeta>,
    pub(crate) roi: &'a Rc<RoiZoom>,
    pub(crate) film: &'a Rc<Film>,
    pub(crate) cloud_retry: &'a Rc<RefCell<HashMap<usize, cloud_sweep::CloudRetry>>>,
    pub(crate) navigation: &'a navigation::State,
    pub(crate) comparison: &'a comparison::State,
    pub(crate) photo_details: &'a photo_details::State,
    pub(crate) selection: &'a Rc<review_selection::State>,
    pub(crate) notices: &'a Rc<operation_notices::State>,
    pub(crate) delete_recover: &'a delete_recover::State,
    pub(crate) library_opening: &'a Rc<RefCell<library_open::OpenSession>>,
    pub(crate) roll: &'a Rc<RefCell<roll_view::RollView>>,
}

type BeginOpen = Rc<dyn Fn(PathBuf, Option<front_nav::Trip>)>;

/// Same-folder scans, including the full list after opening one photo,
/// keep the live review. A combined list has a different save owner.
fn replaces_blocked_review(done: &ScanDone, row: &folder_table::FolderRow, review: &review_store::ReviewStore) -> bool {
    let leaving = match &done.library {
        Some(ready) => ready.prepared.folders.values().any(|folder| folder.owner != row.folder),
        None => done.dir != Path::new(&row.spelling),
    };
    leaving && matches!(library_persistence::photo_save(row, review), Some(library_persistence::PhotoSave::BlockedEdits(_)))
}

/// The Library shown on a folder opened the ordinary way (`wire_front`'s `onto`, as a card's "Show all in library").
type Onto = Rc<dyn Fn(&MainWindow, PathBuf)>;

/// Only the short, already classified opening stages need fresh path observations.
fn provisional_pictures(shots: &[Shot], sidecars: &mut HashSet<PathBuf>) -> support::WorkedAhead {
    for shot in shots.iter().filter(|s| !s.cloud_placeholder) {
        sidecars.extend(shot.jpg.iter().map(|p| falcon_decode::sidecar_path_for(p, false))
            .chain(shot.raw.iter().map(|p| falcon_decode::sidecar_path_for(p, true))));
    }
    support::WorkedAhead { provisional: Some(support::ListingStamps::provisional(shots)), ..Default::default() }
}

pub(crate) struct Actions {
    begin_open: BeginOpen,
    apply_scan: Rc<dyn Fn(ScanDone)>,
    start_listing: Rc<dyn Fn(file_queue::ListingTicket)>,
    take_out: Rc<dyn Fn(file_queue::TakeOut)>,
    begin_resolved: Rc<dyn Fn(support::ResolvedOpen)>,
    pub(crate) begin_reload: Rc<dyn Fn(PathBuf)>,
}

impl Actions {
    pub(crate) fn new(
        app: &MainWindow, memory: &FolderMemory, scans: &Scans, rereads: &Reread,
        flush_old: Rc<dyn Fn()>, inputs: Startup<'_>,
    ) -> Self {
        let shots = inputs.shots;
        let folders = inputs.folders;
        let current = inputs.current;
        let len_atomic = inputs.len_atomic;
        let cur_atomic = inputs.cur_atomic;
        let generation = memory.generation();
        let undo_stack = inputs.undo_stack;
        let file_history = inputs.file_history;
        let file_queue = inputs.file_queue;
        let sel_status_slot = inputs.sel_status_slot;
        let act_seq = inputs.act_seq;
        let applying_rotations = inputs.applying_rotations;
        let rot = inputs.rot;
        let review = inputs.review;
        let fast = inputs.fast;
        let l2 = inputs.l2;
        let detail = inputs.detail;
        let settings = |dim: &Arc<AtomicU32>, sharp| Arc::new(crate::photo_flight::DecodeSettings {
            dim: dim.clone(), sharp, output: inputs.output.clone(), raw: inputs.raw.clone(), epoch: inputs.detail_epoch.clone(),
        });
        {
            let mut pump = fast.pump.0.lock().unwrap_or_else(|e| e.into_inner());
            pump.claims.settings = Some(settings(inputs.scrub_dim,false));
            pump.list = (generation.load(Ordering::Relaxed), shots.lock().unwrap_or_else(|e| e.into_inner()).index().clone());
        }
        fast.uploads.borrow_mut().settings = Some(settings(inputs.scrub_dim,false));
        detail.previews.borrow_mut().settings = Some(settings(inputs.scrub_dim,false));
        detail.requests.borrow_mut().settings = Some(settings(inputs.detail_dim,true));
        detail.uploads.borrow_mut().settings = Some(settings(inputs.detail_dim,true));
        let parked_done = inputs.parked_done;
        let meta = inputs.meta;
        let roi = inputs.roi;
        let film = inputs.film;
        let cloud_retry = inputs.cloud_retry;
        let navigation = inputs.navigation;
        let comparison = inputs.comparison;
        let photo_details = inputs.photo_details;
        let selection = inputs.selection;
        let notices = inputs.notices;
        let delete_recover = inputs.delete_recover;
        let library_opening = inputs.library_opening;
        let roll = inputs.roll;
        roll.borrow_mut().bind_selection(selection.selection.clone());
        let cur_dir = &memory.cur_dir;
        let last_scanned_dir = &memory.last_scanned_dir;
        let shown_folder = &memory.shown_folder;
        let viewed_lru = &memory.viewed_lru;
        let sort_lru = &memory.sort_lru;
        let scan_done = &scans.scan_done;
        let early_scan = &scans.early_scan;
        let photo_open_id = &scans.photo_open_id;
        let photo_presented = &scans.photo_presented;
        let scan_id = &scans.scan_id;
        let resolved_open = &scans.resolved_open;
        let scan_hud = &scans.scan_hud;
        let reopen_pending = &scans.reopen_pending;
        let reread = &rereads.reread;
        let preview_landing = &rereads.preview_landing;
        let del_pending = &delete_recover.del_pending;
        let compare = &comparison.compare;
        let cmp_a_idx = &comparison.cmp_a_idx;
        let cmp_b_idx = &comparison.cmp_b_idx;
        let view = navigation.view();
        let nav_count = &navigation.nav_count;
        let held_dir = &navigation.held_dir;
        let wheel_accum = &navigation.wheel_accum;
        let wheel_advance = &navigation.wheel_advance;
        let exif_model = &photo_details.exif_model;
        let panel_lru = &photo_details.panel_lru;
        let panel_min_seen = &photo_details.panel_min_seen;
        let cmp_info_last = &photo_details.cmp_info_last;
        let cmp_info_by_us = &photo_details.cmp_info_by_us;
        let sel_gen = &selection.sel_gen;
        let select_set = &selection.select_set;
        let notif_pending = &notices.pending;
        let toast_counts_unread = &notices.toast_counts_unread;
        let toast_left = &notices.toast_left;

        let flush_old = {
            let folders = folders.clone();
            Rc::new(move || {
                if !library_persistence::owns(Path::new(&folders.row().spelling)) { flush_old(); }
            })
        };

        // Delete round, Stage B: for a take-out's list, which reads nothing. `apply_scan` is the one writer.
        // Never read before the first landing: a delete needs a photo on screen, and every list lands there.
        // The sort is the list's, kept here; what the review read found is the folder's (`FolderRow::review_load`).
        let applied_sort = Rc::new(Cell::new((SortMethod::Name, false)));
        // How long the last landing took to work out where it lands, for the take-out's log line.
        let landing_took = Rc::new(Cell::new(Duration::ZERO));
        let apply_scan: Rc<dyn Fn(ScanDone)> = {
            let scrub_dim = inputs.scrub_dim.clone();
            let detail_epoch = inputs.detail_epoch.clone();
            // Only this open's preceding provisional stage. It is never a full folder listing.
            let provisional = RefCell::new(None::<(u64, support::ListingStamps)>);
            let memory = memory.clone();
            let roll = roll.clone();
            let root_choice = reread.clone();
            let library_opening = library_opening.clone();
            let applied_sort = applied_sort.clone();
            let landing_took = landing_took.clone();
            let (cmp_a_idx, cmp_b_idx) = (cmp_a_idx.clone(), cmp_b_idx.clone());
            let photo_open_id = photo_open_id.clone();
            let shots = shots.clone();
            let generation = generation.clone();
            let del_pending = del_pending.clone(); // F4: a folder swap clears any pending delete identity
            let len_atomic = len_atomic.clone();
            // v0.8.26 (§64): the fast tier (cache + failed + uploading + pump) — one clone; its four
            // display state clears after the queue and its claims move under the list lock.
            let fast = fast.clone();
            let l2 = l2.clone(); // v0.7.7: the RAM L2 is per-folder — cleared on swap alongside the VRAM cache
            let applying_at_swap = applying_rotations.clone(); // `rescan_carries`' guard for Recover during Apply
            // v0.8.30 (§64): the detail tier (cache + order + failed + uploading) — one clone; its swap-clears
            // run via `detail.on_folder_swap()` below (was three .clear() lines routed through
            // drop_developed_caches + a scattered det_uploading.set(None)).
            let detail = detail.clone();
            // Parked uploads follow their claims. A compatible selected result moves to its
            // new place with its upload mark, and the landing releases the rest.
            let parked_done = parked_done.clone();
            // v0.9.4 (§66/P4a): the per-shot-metadata tier (orient_cache + shot_gamut + wb + exif + dims +
            // cloud_tagged) — ONE clone; its swap clears+reseeds run via `meta.on_folder_swap()` below (was
            // seven scattered lines: orient_cache.reset, shot_gamut/wb/exif/dims .clear()s, the cloud reseed,
            // exif_built.set(None)).
            let meta = meta.clone();
            // v0.8.31 (§64): the ROI/zoom tier (tiles + region + failed + src) — one clone; its swap-clears run
            // via `roi.on_folder_swap()` below (was `roi_tiles` via drop_developed_caches + three scattered
            // lines: roi_region.take(), roi_failed.clear(), roi_src.clear()).
            let roi = roi.clone();
            // v0.8.32 (§64): the film/thumbnail tier (thumbs + pending + frost + failed) — ONE clone; its
            // swap-clears run via `film.on_folder_swap()` below (was four scattered lines here: `thumb_cache`/
            // `thumb_pending`/`frost_map` clones + a `thumb_failed` clone a few lines further down).
            let film = film.clone();
            let rot = rot.clone(); // v0.8.0: index-keyed rotation state is per-folder (+ v0.9.4 apply_slot/rot_acked)
            let current = current.clone();
            let cur_atomic = cur_atomic.clone();
            let review = review.clone();
            // v0.9.4 (§66/P4a): the view/nav transients (compare, pan_carry, shown, last_seen, blur_key,
            // last_film_key, film_pos/base/follow/target/dragging, scrubbing, nav_dir) — ONE clone; their swap
            // reset runs via `view.reset_for_swap(start)` below (was `nav_dir.set(1)` + a twelve-line block).
            // v0.8.89: exif_cache/exif_requested/exif_retry/exif_built/dims_requested are swap-cleared via
            // `meta.on_folder_swap` (PerShotMeta), so no loose clones here. v0.8.93: cs_built joined them.
            let view = view.clone();
            let preview_priority = navigation.preview_priority.clone();
            let exif_model = exif_model.clone(); // v0.8.95 (V14): the swap blanks the rows, not just the name
            // v0.8.159 (B2, Q19): the floating panels' close-all / re-resolve edges live at this same
            // choke point, for the same reason every other per-folder reset does.
            let remap_floating_panels = photo_details.scan_panel_remap_command();
            let cloud_retry = cloud_retry.clone(); // v0.8.183 (W7): folder-scoped like every latch it governs
            let cur_dir = cur_dir.clone();
            let undo_stack = undo_stack.clone();
            let folders = folders.clone(); // the per-folder table: this is where a folder's row is landed
            let sel_gen = sel_gen.clone();
            // v0.8.129 (W1-1): the transient selection rides the scan choke point — captured by NAME
            // before the swap, rebuilt after it. The SAME exit helper every user route uses is
            // `review_selection::State::leave_empty_filter` (L27: one helper, every edge).
            let select_set_sc = select_set.clone();
            let selection_sc = selection.clone();
            let awz_restore_sc = app.as_weak();
            let notices_sc = notices.clone();
            // v0.8.123 (I1a): the rating-VALUE filter + the filter MODE are per-folder state and this
            // is the folder chokepoint — see Review's filter refresh below.
            // v0.8.126 (R2/R5/R6b): the compare-half presented-shot records, the banked compare-wheel
            // notches and the navigation-kind tag are all per-folder state, reset at this choke point.
            // (`compare` itself is reset by `view.reset_for_swap` on this trunk — the v0.9.x bundle.)
            let reset_compare_for_scan = comparison.scan_reset_command();
            let nav_count = nav_count.clone(); // landing by photo: read at acceptance, never written here
            let file_history = file_history.clone(); // R8: undo steps of a photo that came back
            // R4 (1 November safety round): the single view's held key, wheel bank and wheel pace clock.
            let (held_dir, wheel_accum, wheel_advance) = (held_dir.clone(), wheel_accum.clone(), wheel_advance.clone());
            let flush_old = flush_old.clone();
            let notif_ap = notif_pending.clone(); // D2: the resume-ask toast
            let viewed_lru = viewed_lru.clone(); // D2 (v0.3.61): per-folder resume memory (settings)
            // v0.8.49: the sort machinery — attrs seeding + MRU routing at the swap choke point.
            let sort_lru = sort_lru.clone();
            // v0.8.89: the per-folder floating-panel min-state memory rides the SAME swap choke point.
            let panel_lru = panel_lru.clone();
            let panel_min_seen = panel_min_seen.clone();
            // v0.8.160 (R2/U2): …and the compare-edge pair, cleared at the forced compare exit below.
            let cmp_info_last = cmp_info_last.clone();
            let cmp_info_by_us = cmp_info_by_us.clone();
            // v0.8.98 (v0.8.97-audit C9): the scan domain's own folder memory — the same-folder test.
            let last_scanned_dir = last_scanned_dir.clone();
            let reopen_pending = reopen_pending.clone(); // R3: an explicit reopen's landing
            let aw = app.as_weak();
            Rc::new(move |done: ScanDone| {
                let _allowed = crate::ui_thread::allow("a folder's new list is applied on the interface thread (the landing)", 8);
                let compare_slots = view.compare.get().then(|| [cmp_a_idx.get(), cmp_b_idx.get()]);
                let (current_id, departed, other) = {
                    let live = shots.lock().unwrap_or_else(|e|e.into_inner());
                    let departed = compared_departures(&done, &live, compare_slots);
                    let other = compare_slots.filter(|_| !departed.is_empty()).and_then(|[a, b]| {
                        live.index().id_at(if aw.upgrade().is_some_and(|app| app.get_cmp_focus() == 1) { a } else { b })
                    });
                    (live.index().id_at(*current.borrow()), departed, other)
                };
                if done.library.is_none() && done.id == 0 && !done.partial && !done.scan_err {
                    if let Some(member) = library_open::member(&done.dir) {
                        selection_sc.select_set.borrow().remap_member(member.record.folder, &done.shots);
                    }
                }
                let done=match library_open::reconcile_scan(done,current_id,&departed,other) {Ok(done)=>done,Err(())=>return};
                let library_member=done.library.is_none() && done.id==0 && library_open::member(&done.dir).is_some();
                if done.library.as_ref().is_some_and(|ready| !library_opening.borrow().valid(ready.ticket)) { return; }
                preview_priority.resume_bar_pace("folder");
                let request_id = done.id;
                let is_library = done.library.is_some();
                let overview = done.library.as_ref().is_some_and(|ready| ready.overview);
                let library_move = done.library.as_ref().is_some_and(|ready| ready.ticket.moving);
                // v0.8.90 (v0.8.89-audit FIX 3): capture a floating-panel toggle from the FINAL frame
                // before this drain. The tick recorder (step_persistence) is DEFERRED, so a toggle made
                // after the last tick has NOT been recorded yet — without this, flush_old below would
                // write the OUTGOING folder's attrs WITHOUT it, and on a cross-folder swap the
                // panel_min_seen reseed further down would then silently discard the change (the
                // recorder compares against the reseeded pair → no-op). Runs the SAME shared body as
                // the tick recorder (record_panel_min_toggle — the ordering invariant is documented on
                // the fn), against the OUTGOING folder's dir/routing, BEFORE flush_old reads
                // the row's attrs. On a same-folder rescan this is just a benign early capture (the next
                // tick's recorder no-ops on the updated `panel_min_seen`).
                if let Some(a) = aw.upgrade() {
                    settings_quit::record_panel_min_toggle(
                        (a.get_info_min(), a.get_raw_min(), a.get_info_view()),
                        eff_resume_cap(a.get_sort_cap_custom(), a.get_sort_cap_tier()) as usize,
                        &panel_min_seen,
                        &cur_dir.borrow(),
                        folders.row().had_file.get(),
                        &folders.row().attrs,
                        &panel_lru,
                        &sel_gen,
                    );
                }
                let scan_same_folder = if is_library { library_move } else {
                    !last_scanned_dir.borrow().opens_new_folder(&done.dir.display().to_string())
                };
                // A return can bring both a new list and new marks. Merge while the live photos
                // still have their old positions, before even the outgoing save can write over
                // the other window's changes. A file job's own reread has no returned change.
                let mut done = done;
                let returned_review = if let crate::review_return::Origin::Returned(change) = done.review_origin {
                    done.review_origin = Default::default();
                    // An explicit retry can replace the one-folder view parked
                    // behind the Library. Never merge a combined list by name.
                    let retry = done.id != 0 && support::review_data_unresolved(&done.dir)
                        && library_open::recording_allowed();
                    let ordinary = scan_same_folder && !is_library && !library_member
                        && !library_persistence::owns(&done.dir) && (retry || aw.upgrade().is_some_and(|a|
                            !a.get_library_mounted() && !a.get_library_list() && !a.get_empty_state()));
                    if ordinary {
                        let old = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                        change.before_swap(&folders.row(), &old, &review);
                    }
                    ordinary
                } else { false };
                // Flush the OUTGOING folder's cull state to ITS OWN folder RIGHT BEFORE the swap (N1). Doing it
                // here — not at begin_reload — captures any edits the user made to the old folder WHILE the new
                // one scanned off-thread (the old folder stays live during an async scan). `shots`/`cur_dir` still
                // point at the old folder at this instant (the swap is below), and for the async OPEN path the
                // worker read the NEW folder's selection JSON (a different file), so this old-folder flush can't
                // race it. (The sync move-rescan already flushed before its apply_selection; this is then a
                // harmless same-value re-flush.)
                lap("start");
                flush_old();
                lap("flush_old");
                // The same-folder disk read can lag the queued flush. Carry the live journal only
                // AFTER this final drain (an Apply result may have arrived while scanning), so neither
                // a new rating nor a cleared/already-applied rotation can be reset by stale disk data.
                if returned_review {
                    // The row already holds the merged attributes, or a newer local save
                    // superseded this read. Don't fill a cleared field from the older listing.
                    done.attrs = Default::default();
                    done.had_file = folders.row().had_file.get();
                    done.review_load = folders.row().review_load.get();
                }
                if departed.is_empty() { done.reread_moves = None; }
                // lag8: a folder open's worker made the number badges' plan from the same names.
                let tile_plan = done.ahead.tile_plan.take();
                // lag8: an order of the list on screen (`resort`) lands by its places while every place of the
                // list on screen still holds the photo it ordered: nothing has landed since, at most a fact
                // was corrected in place (`LiveList::amend`). It takes the ORDER only (fix 3): each place gets
                // the photo on screen now, never the worker's copy, so a cloud flag that cleared or a type
                // learned meanwhile stays, and no photo looks changed. (A correction from the bytes, just
                // below, fixes a photo where it stands, so the places stay true.)
                let reorder = done.ahead.reorder.take().filter(|r| {
                    let live = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    !is_library && scan_same_folder && resort::same_photos(&r.of, &live) && r.from.len() == live.len() && r.from.len() == done.shots.len()
                });
                // The very list it ordered: the worker's copies are its photos as they are. A list corrected in
                // place since: each place takes the photo on screen now.
                if let Some(r) = reorder.as_ref() {
                    let live = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    if !Arc::ptr_eq(&r.of, &live) {
                        done.shots = r.from.iter().enumerate().map(|(place, &at)| Shot { id: place, ..live[at as usize].clone() }).collect();
                    }
                }
                // Open-time check (2 November): a rescan reads names only, so what readers learned from
                // the bytes goes back on both lists first, from one snapshot. Identity checks and
                // promotion below then compare like with like, and no rescan undoes a correction.
                if let Some(learned) = falcon_decode::BytesLearned::snapshot() {
                    correct_list_from(&learned, &shots);
                    for s in done.shots.iter_mut() {
                        if let Some(fixed) = learned.corrected(s) {
                            *s = fixed;
                        }
                    }
                }
                // R3 (1 November safety round): an explicit reopen of this folder, scanned off-thread.
                let reopen = if is_library { None } else {
                    let reopen = reopen_pending.borrow_mut().take_landing(done.id);
                    reopen
                };
                // A successful retry merged before the outgoing flush above. A failed
                // one keeps this visit's marks, turns and protection against writes.
                let review_dir = PathBuf::from(done.dir.display().to_string());
                let unresolved = !is_library && support::review_data_unresolved(&review_dir);
                if scan_same_folder && unresolved && library_open::recording_allowed() {
                    // A passive listing can see a file without reconciling its marks.
                    // Only the checked merge above can lift this visit's protection.
                    done.review_load = folders.row().review_load.get();
                }
                let retry = reopen.is_some() && unresolved;
                let scan_same_folder =
                    scan_same_folder && (!retry || matches!(done.review_load, support::ReviewLoad::Unresolved(_)));
                if let Some(reorder) = reorder.as_ref().filter(|_| scan_same_folder) {
                    // The same carry for a list in another order, by its places: each photo's live stars
                    // and mark, the moved-out entries as they are (no photo left), the rotations.
                    let (ratings, marks) = (review.ratings(), review.marks());
                    let carried: Vec<i32> = reorder.from.iter().map(|&at| ratings[at as usize]).collect();
                    let marks: Vec<u8> = reorder.from.iter().map(|&at| marks[at as usize]).collect();
                    if done.sort.0 == SortMethod::Rating && done.ratings == carried { done.source_order.clear(); }
                    (done.ratings, done.marks) = (carried, marks);
                    done.extra = folders.row().leftovers.borrow().clone();
                    done.rotations = rot.rotations_snapshot();
                } else if !is_library && scan_same_folder && !done.scan_err {
                    let old = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    support::carry_live_review_of(
                        // The scan is this folder's listing: only this folder's photos of the list on
                        // screen hand their live values on to it.
                        Some((folders.row().folder, &identity::ListFolders::One(folders.row().folder))),
                        &mut done, &old, &review.ratings(), &review.marks(), &folders.row().leftovers.borrow(),
                        rot.rotations_snapshot(),
                    );
                }
                if !is_library { library_persistence::refresh_scan(&mut done); }
                if (scan_same_folder && !done.scan_err) || retry {
                    // R3: its order was sorted by what it read; sort again by the carried ratings, land
                    // on the requested photo, and accept it as the synchronous rescan it replaces (id 0).
                    // A retry also lands on the requested photo.
                    if let Some(requested) = &reopen {
                        photo_open::settle_reopen(&mut done, requested);
                    }
                }
                // THE ORDER OF THIS LANDING'S LIST IS SETTLED HERE, before the list gets its ids: a
                // reopen's rating re-sort above, then the two below. Nothing after this block re-orders
                // `done.shots`.
                lap("carry_live");
                let settling = Instant::now();
                // The promotion's own rating re-sort, under the promotion's own gate. (It was the first
                // act of the promotion's carry; a promotion is a scan with an id, which lands by no photo
                // name, so nothing between here and that carry reads the order it changes.)
                if scan_same_folder && aw.upgrade().is_some_and(|a| photo_open::promotion_applies(&a, &done)) {
                    photo_open::refresh_rating_sort(&mut done);
                }
                // Landing by photo (Delete round, 3 November), its first half: a reread that lands by
                // photo sorts a Rating order again by the carried values.
                let named = photo_open::settle_order(&mut done);
                lap("settle_order");
                // Leave without saving also discards the old values if the new
                // combined list includes that folder among its other folders.
                let discard = done.library.is_some() && replaces_blocked_review(&done, &folders.row(), &review);
                let mut library = done.library.take();
                // THE FOLDER'S ROW, IN TWO PHASES. Here the landing gets the row it will fill: a
                // same-folder landing the open row, with all that is live in it (each field then takes the
                // reset or reseed it always had); any other landing a NEW row, so nothing of the folder
                // that was left is there to survive (`folder_table::FolderTable::land`). Everything above
                // read the OUTGOING folder's row: its last flush and the live carry.
                // Everything below writes this landing's, through `row`. The new row becomes the OPEN one
                // (`folders.row()`) only in the stretch that swaps the list, further down (`folders.open`).
                // `outgoing` is the row that was open: the same row on a same-folder landing. It is held to
                // the end of this landing for the two things a folder that is left still has to say, below.
                let outgoing = folders.row();
                let (before, before_ids) = shots.lock().unwrap_or_else(|e| e.into_inner()).snapshot();
                let library_previous = is_library.then(|| library_open::previous_stamps(&folders, &before_ids));
                let row = if let Some(ready) = library.as_mut() {
                    let carry = if discard { &[][..] } else { before.as_slice() };
                    library_open::stage_rows(ready, &mut done, &folders, carry, &before_ids, &review.ratings(), &review.marks())
                } else {
                    let row = folders.land(&done.dir.display().to_string(), scan_same_folder, done.identity);
                    row
                };
                done.library = library;
                // R21: the one thing a new row takes from the folder before it. The drive's answer
                // stands until a listing brings one (`delete_asks`, below), in whichever folder it was
                // given; every listing of a folder being opened brings one, so this only keeps a
                // landing that brings none from resetting it.
                row.drive_asks.set(outgoing.drive_asks.get());
                // The landing's identity: each photo's id in the list about to go live, and what became of
                // each photo of the list that is live now (`FolderRow::land_list`). HERE, because the
                // order is final from here on and both lists carry what readers learned from the bytes.
                // Outside the list's lock: the swap below only installs the result. A file keeps its id
                // for the row's whole visit, so "the id is still there" says nothing about its state; the
                // verdict does. Everything below that asks "which photo is which" reads it: the landing by
                // photo and Compare's halves just below, then the two carries. It is checked against
                // `identity_map` at every landing in a debug build; a release build maps the two lists
                // nowhere else in a landing.
                let landing = {
                    let (live, live_ids) = shots.lock().unwrap_or_else(|e| e.into_inner()).snapshot();
                    if let Some(ready) = &done.library {
                        folders.land_list((&live, &live_ids), &done.shots, &ready.prepared.owners)
                    } else if let Some(reorder) = reorder.as_ref().filter(|_| scan_same_folder && done.source_order.is_empty()) {
                        row.land_reordered((&live, &live_ids), &done.shots, &reorder.from)
                    } else { row.land_list((&live, &live_ids), &done.shots) }
                };
                lap("land_list");
                // Landing by photo, its second half: after the live carry, in the place a reopen
                // settles. The list on screen, the photo the person is on and their navigation count are
                // all read here, at acceptance, never at the press (L54).
                let compare_landing = {
                    let on_screen = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    let compare = view.compare.get().then(|| support::ComparePair { a: cmp_a_idx.get(), b: cmp_b_idx.get(), focus: aw.upgrade().map_or(0, |a| a.get_cmp_focus()) });
                    // Refresh the Review pin against the outgoing list at acceptance. The Library's
                    // settled order and identity verdict still own the landing; the pin supplies its walk.
                    let pinned = aw.upgrade().map(|a| review_pin::order(&a)).unwrap_or_default();
                    let by_photo = named.is_some();
                    let settled = photo_open::settle_landing(&mut done, named, landing.verdict.same(), &on_screen, *current.borrow(), nav_count.get(), compare);
                    if by_photo && pinned.list().is_some() && review_pin::another_photo(on_screen.get(*current.borrow()), done.shots.get(done.start)) {
                        review_pin::note_landed();
                    }
                    landing_took.set(settling.elapsed());
                    settled
                };
                // R6: a fresh visit (or that retry) records what its review read found. While the file
                // couldn't be read, nothing is saved to the folder (`support::save_selection_via`), and
                // the person is told once, amber, when the folder lands with photos.
                if !scan_same_folder || retry {
                    if let Some(warning) = support::note_review_load(&review_dir, done.review_load) {
                        if !done.shots.is_empty() {
                            notif_ap.borrow_mut().push(NotifEntry::warn(warning, Instant::now()));
                        }
                    }
                }
                lap("settle_landing");
                let departed = done.library.as_ref().map_or(departed.as_slice(), |ready| ready.reread_departed.as_slice());
                if let Some([a, b]) = compare_slots.filter(|_| !departed.is_empty()) {
                    for slot in [Some(a), (a != b).then_some(b)].into_iter().flatten() {
                        let Some(shot) = before.get(slot) else { continue };
                        if before_ids.id_at(slot).is_some_and(|id| departed.contains(&id))
                            && landing.verdict.same().get(slot).is_none_or(Option::is_none)
                        {
                            notif_ap.borrow_mut().push(operation_notices::compare_photo_removed(shot, Instant::now()));
                        }
                    }
                }
                let old = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let bucket = scrub_dim.load(Ordering::Relaxed);
                let epoch = detail_epoch.load(Ordering::Relaxed);
                let preceding = provisional.take();
                let previous_partial = preceding.as_ref().filter(|(id,_)| *id == done.id).map(|(_,s)| s);
                let applying = applying_at_swap.load(Ordering::SeqCst);
                let mut promotion = if !is_library && scan_same_folder && !applying && reopen.is_none() {
                    aw.upgrade().and_then(|a| photo_open::Promotion::take_with(
                        &landing.verdict, &a, &mut done, (&old, *current.borrow()), (&fast, &detail, &film, &roi), &rot, &undo_stack,
                        (&meta,generation.load(Ordering::Relaxed)), previous_partial, Some(&l2)))
                } else { None };
                let promoted = promotion.as_ref().is_some_and(|p| p.follows_view());
                provisional.replace(done.ahead.provisional.take().map(|s| (done.id, s)));
                let mut new_stamps = done.stamps.take();
                if let Some(listed) = new_stamps.as_mut() {
                    listed.remember_unknown_sidecars(&done.changed_sources);
                }
                let carries = photo_open::carry_landing(is_library, photo_open::rescan_carries(done.id, reopen.is_some(), scan_same_folder, applying), applying);
                let stored_stamps = row.listing_stamps.borrow();
                let previous = library_previous.as_ref().or(stored_stamps.as_ref());
                if (scan_same_folder || is_library) && roll.borrow().picture().is_some() {
                    if let (Some(previous), Some(listed)) = (previous, new_stamps.as_ref()) {
                        for (i, shot) in done.shots.iter().enumerate() {
                            if shot.jpg.iter().chain(&shot.raw).any(|p| previous.contains_key(p) && previous.get(p) != listed.get(p) || done.changed_sources.contains(p)) {
                                let folder = done.library.as_ref().map_or(row.folder, |ready| ready.prepared.owners[i]);
                                roll.borrow_mut().changed_thumbnail(folder, &shot.name, None);
                            }
                        }
                    }
                }
                let mut rescan_carry = match (previous, new_stamps.as_ref()) {
                    (Some(previous), Some(listed)) if carries => {
                        Some(photo_open::RescanCarry::take_for_scan(&landing.verdict, (&old, &done.shots), (previous, listed), done.start,
                            (&fast, &detail, &film, &roi), &l2, &rot, &undo_stack, (&meta, generation.load(Ordering::Relaxed)), &done.changed_sources, |i,j| {
                                let turns = if let Some(ready) = &done.library {
                                    &ready.prepared.folders[&ready.prepared.keys[j].folder].rotations
                                } else { &done.rotations };
                                rot.delta_of(i) == turns.get(&done.shots[j].name).copied().unwrap_or(0)
                            }))
                    }
                    _ => None,
                };
                let previous_place = *current.borrow();
                let selected = current_id.filter(|id| scan_same_folder && !applying && reopen.is_none()
                    && landing.index.id_at(done.start) == Some(*id));
                let (keep_fast, keep_detail) = selected.and_then(|id| {
                    promotion.as_ref().map(|p| p.selected_sources(id))
                        .or_else(|| rescan_carry.as_ref().map(|c| c.selected_sources(id)))
                }).unwrap_or_default();
                let mut flight_camera = None;
                if let Some(a) = aw.upgrade().filter(|_| promotion.is_some() || rescan_carry.is_some()) {
                    let stage = match compare_landing {
                        photo_open::CompareLanding::Stays(left,right) => [Some(left), Some(right)],
                        _ => [Some(done.start), None],
                    };
                    let fit = !promoted && rescan_carry.is_none() || a.get_zoom() <= 1.0;
                    let wanted = photo_open::ReadyRenditions { index: &landing.index, shots: &done.shots, rotation: &rot,
                        camera: fast.camera.landing_policy(&a, stage, bucket, fit), bucket,
                        cm: support::cm_bake_key(a.get_output_gamut()), epoch };
                    if done.shots.get(done.start).is_some_and(crate::camera_view::eligible) {
                        flight_camera = Some(fast.camera.pending_policy(wanted.camera));
                    }
                    if let Some(p) = &mut promotion { p.retain_renditions(&wanted); }
                    if let Some(c) = &mut rescan_carry { c.retain_renditions(&wanted); }
                }
                drop(stored_stamps);
                // Read before the swap, while `old` is what every index addresses. Every carrying reread
                // keeps the view (`RescanCarry::keep_view`) and, unless it re-sorted, the scroll (R3).
                let kept_view = rescan_carry.as_ref().and_then(|carry| {
                    if is_library && !library_move { return None; }
                    let a = aw.upgrade()?;
                    let mut view = carry.keep_view(a.get_zoom(), (a.get_pan_x(), a.get_pan_y()), *current.borrow(), compare_landing, &roi.tiles.borrow())?;
                    carry.include_pending_tiles(&mut view, *current.borrow(), &roi.kept_tiles.borrow());
                    Some(view)
                });
                let kept_scroll = rescan_carry.as_ref().and_then(|carry| {
                    if overview || is_library && !library_move { return None; }
                    let leading = aw.upgrade().is_some_and(|a| photo_open::pending_edges(&a).0);
                    carry.keep_scroll(*current.borrow(), generation.load(Ordering::Relaxed), leading, view.free_scroll())
                });
                // Delete round (R42): where the strip's and the grid's tiles are on screen now, for the slide,
                // read here for the view's and the scroll's reason (L54). Only with a kept scroll: a re-sort snaps.
                let slide_from = kept_scroll.as_ref().and_then(|kept| {
                    let a = aw.upgrade()?;
                    let (strip, grid) = tile_slide::seen(&a, old.len(), &film, view.film_pos.get());
                    Some(tile_slide::SlideFrom::read(kept.identity(), done.shots.len(), strip, grid, &film.slide.borrow()))
                });
                lap("carry_take");
                // L43: replaced at every landing, so a partial stage or an unreadable folder clears it
                // and the next landing sets it.
                *row.listing_stamps.borrow_mut() = new_stamps;
                let mut library = done.library.take();
                let ScanDone { ahead: _, review_origin, changed_sources: _, stamps: _, partial, pending_edges, source_order: _, id, dir, shots: new_vec, ratings: rv, marks: mv, start, land, land_by_photo: _, extra, rotations, attrs, had_file, from_ledger, identity, manifest, sort, front_page, scan_err, scan_denied, unlisted_target, review_load, taken_pass: handed_over, delete_asks, member_listing, reread_moves: _, library: _ } = done;
                applied_sort.set(sort);
                row.review_load.set(review_load);
                if let Some(asks) = delete_asks {
                    row.drive_asks.set(asks); // R21: the answer lands with the list it came with
                }
                // v0.8.130 (W2-4): the folder's export record rides the scan exactly as `had_file`
                // does, and lands at the same swap -- so the ctx row's availability and the New/Edited
                // classification can never describe the folder we just left.
                *row.export_manifest.borrow_mut() = manifest;
                let new_len = new_vec.len();
                // A full ordinary relisting can remove a chosen photo or change the name it has
                // after pairing. Carry that list's photos by basename while its old positions
                // still address the old listing. A Library window only changes what is in view.
                let overview_anchor = overview.then(|| before_ids.id_at(select_set_sc.borrow().anchor()?)).flatten();
                let sel_same_folder = scan_same_folder;
                let sel_carry = (sel_same_folder && !is_library && !partial && !scan_err && !select_set_sc.borrow().is_empty())
                    .then(|| select_set_sc.borrow().capture());
                lap("sel_carry");
                let new_arc = Arc::new(new_vec);
                // ── v0.8.155 (D3, OWNER RULING Q14): THE NUMBER-BADGE PLAN IS DECIDED AT FOLDER OPEN
                //    AND LATCHED FOR THE SESSION. ─────────────────────────────────────────────────────
                // v0.8.85 rebuilt it here on EVERY landing, and said so as a virtue: "open/drop/argv,
                // re-sort, delete/recover/move all land here, so the chip's per-file column choice can
                // never go stale relative to what's on screen". The ruling inverts the priority, and
                // the sweep's Q14 gives the concrete reason: the plan's column choice is FOLDER-WIDE
                // and majority-gated, so deleting ONE photo can relabel the badges of photographs the
                // user never touched — a folder holding `10001_v1_2048` and `10002_v1_2048` badges
                // 10001/10002, and deleting either leaves the survivor badged `2048`. Badges that move
                // under a cull are worse than badges that describe the folder you opened.
                //
                // THE EDGE ENUMERATION (L27 — every route that reaches this line, not just the ones the
                // ruling names). Ordinary `ScanDone` origins have two forms; Library opens and moves
                // carry their typed window context and the actual selected owner row:
                //   • `id != 0` — the off-thread scan: Open button, drag-and-drop, argv re-open and the
                //     async picker. Every one of these is a folder OPEN in the user's terms, so all of
                //     them refresh.
                //   • `id == 0` — a same-folder landing: move-rejects, undo-move, delete, recover and
                //     (corrected 2 November, it was listed above) the re-sort (`order_again`), plus a settled reopen, and
                //     (Delete round, Stage B) a delete's take-out, which `support::take_out_scan` builds.
                //     These are exactly the mid-session reconciliations the ruling names, and they keep
                //     the plan. A re-sort keeping it changes nothing: the plan is order-independent by
                //     construction (`falcon_decode::tile_number_plan`).
                // `!scan_same_folder` is ORed in as a belt: if any future route ever reached the sync
                // path with a different directory, that is a folder change however it arrived, and the
                // badges must describe the folder on screen.
                //
                // THE LATCH IS PER-FOLDER, so it needs no L43 demotion edge beyond the one it already
                // has: the next folder open replaces it wholesale. There is no state here that can
                // outlive the justifying condition — the plan and the folder are swapped in the same
                // statement.
                if id != 0 || !scan_same_folder {
                    // lag8: the open's worker made it already, for these photos (taken above).
                    *row.tile_plan.borrow_mut() = match tile_plan {
                        Some((count, plan)) if count == new_arc.len() => plan,
                        _ => support::plan_from_shots(&new_arc),
                    };
                }
                lap("tile_plan");
                if let Some(ready) = library.as_mut() {
                    library_open::install_rows(ready, &folders);
                    folders.prepare_window(&ready.prepared.owners);
                }
                // Swap + bump generation UNDER ONE lock so a worker can never read the new
                // gen with the old snapshot (or vice-versa) — see the worker paired read (B1/B2).
                let (fast_upload, detail_upload);
                {
                    let mut pump = fast.pump.0.lock().unwrap_or_else(|e| e.into_inner());
                    let mut s = shots.lock().unwrap_or_else(|e| e.into_inner());
                    let gen = generation.load(Ordering::Relaxed).wrapping_add(1);
                    let selected = selected.map(|id| (id,new_arc[start].has_raw));
                    let migrate = |claims: &mut crate::photo_flight::Claims, allowed, camera| {
                        claims.land(gen, previous_place, selected, start, allowed, camera)
                    };
                    let zoom_sources = promotion.as_ref().map(|p| &p.carried)
                        .or_else(|| rescan_carry.as_ref().map(|c| &c.carried));
                    roi.sources.land(gen, zoom_sources.filter(|_| scan_same_folder));
                    fast.camera.land(gen,flight_camera.as_ref());
                    pump.land_list(gen, landing.index.clone(), previous_place, selected, start, keep_fast, flight_camera.clone());
                    fast_upload = migrate(&mut fast.uploads.borrow_mut(), keep_fast, flight_camera.clone())
                        && fast.uploading.borrow().contains(&previous_place);
                    detail_upload = migrate(&mut detail.uploads.borrow_mut(), keep_detail, None)
                        && detail.uploading.get() == Some(previous_place);
                    migrate(&mut detail.previews.borrow_mut(),keep_fast,flight_camera);
                    let pending = migrate(&mut detail.requests.borrow_mut(), keep_detail, None)
                        && detail.sent.borrow().contains(&previous_place);
                    detail.sent.borrow_mut().clear();
                    if pending { detail.sent.borrow_mut().insert(start); }
                    cur_atomic.store(start, Ordering::Relaxed);
                    support::begin_review_landing(is_library);
                    s.install(new_arc.clone(), landing.index.clone());
                    generation.fetch_add(1, Ordering::Relaxed);
                }
                // THE LANDING'S ONE STRETCH. The list with its ids just above, the folder's row and the
                // stars and marks here: the three change together, with nothing between them that can
                // panic, call into Slint or run a callback. A landing that dies before this stretch
                // leaves the old list, the old row and the old values, and one that dies after it leaves
                // the new three: a save can never pair one folder's list with another folder's file.
                // (Until here `folders.row()` was still the row that was open; the new row was filled
                // through `row`.)
                folders.open(&row);
                review.install(landing.index.clone(), rv, mv);
                if library_persistence::owns(Path::new(&row.spelling)) {
                    library_persistence::arm_photo(row.clone(), new_arc.clone(), landing.index.clone(), &review,
                        attrs.clone(), rotations.clone());
                }
                // Back to the current photo's own folder ends the combined list. Its edit
                // history can follow only after the ordinary writer has the folder back.
                let returning_to_folder = !is_library && !library_member && library_open::library_installed()
                    && reopen.is_some() && scan_same_folder && !applying && !partial && !scan_err
                    && !library_persistence::owns(&dir);
                library_open::install_context(is_library || library_member, new_arc.clone(), landing.index.clone());
                if let Some(ready) = &library {
                    let accepted = library_opening.borrow_mut().accepted(ready, &landing.index);
                    debug_assert!(accepted, "the validated Library request stays current during atomic landing");
                    // The list, the row and the review values above are in: a landing a click on a tile of the Library
                    // asked for shows the photo view (the ONE call; `roll_open.rs` has how it knows).
                    if accepted { roll_open::landed(&aw, ready.ticket); }
                }
                // Date taken sort: leaving the folder, or the list leaving Date taken, stops its read. A
                // Delete during the read doesn't (the old generation guard lost the re-sort, known issue O1).
                {
                    // A folder that was left takes its read with it HERE, after the list swap, where the
                    // slot was always emptied: dropping the read stops it and files what it read
                    // (`support::PassHandle`), so the moment is kept, not left to when the old row goes.
                    if !Rc::ptr_eq(&outgoing, &row) {
                        *outgoing.taken_pass.borrow_mut() = None;
                    }
                    let mut slot = row.taken_pass.borrow_mut();
                    if slot.as_ref().is_some_and(|p| !support::pass_survives_landing(scan_same_folder, sort.0 == SortMethod::Taken, p.pick.is_some())) {
                        *slot = None;
                    }
                    if let Some(handle) = handed_over {
                        *slot = Some(support::ActivePass::handed_over(handle, generation.load(Ordering::Relaxed)));
                    }
                }
                lap("swap+install");
                len_atomic.store(new_len, Ordering::Relaxed);
                // v0.9.4 (§66/P4a): the per-shot-metadata tier's swap clear+reseed, BY CONSTRUCTION (see
                // PerShotMeta::on_folder_swap). ABSORBS the seven scattered lines this fn used to run: the
                // orient_cache.reset (here, right after the gen bump — reseeds under the new gen so every
                // stale-folder worker's read/write is a no-op), the shot_gamut/wb_cache/wb_requested/exif_cache/
                // exif_requested/dims_requested clears (~40 lines below), the cloud_tagged reseed, and
                // exif_built.set(None). Folding them up here is provably inert — nothing between the old
                // positions reads/writes these stores, and no tick step runs mid-apply_scan (the intervening
                // tier/rot lines touch only OTHER per-folder state; order among the nine is irrelevant).
                meta.on_folder_swap(generation.load(Ordering::Relaxed), new_len, &new_arc);
                // v0.8.129 (W1-1): …and rebuild the selection against the shots that are now live. Every
                // carried name that still exists keeps its membership: a delete of one photo prunes
                // exactly that one, and a RE-SORT follows the photographs, because the key is the file
                // stem and not the slot. An empty carry list clears the set AND its anchor.
                // ── v0.8.159 (B2 mechanism 7, OWNER RULING Q19): THE CLOSE-TRIGGER MATRIX'S TWO
                //    FOLDER-SIDE EDGES, at the ONE choke point every scan passes through. ─────────────
                //
                //   FOLDER CHANGE  → close ALL. Ruled, and it is the only close that ignores pins: a
                //                    panel is about a photograph in the folder you were culling.
                //   SAME-FOLDER RESCAN (delete · move-rejects · undo-move · recover · every sort pick)
                //                  → RE-RESOLVE. A pinned panel follows its photograph to its new slot
                //                    and CLOSES if that photograph has left the folder — which is the
                //                    ruling's "pinned photo deleted → that panel CLOSES", delivered as
                //                    a consequence of the identity carry rather than as a delete hook,
                //                    so it holds for a BULK delete and for a move-out too (mechanism 8:
                //                    every edge through one door). Unpinned panels never close on a
                //                    delete; they follow the new current.
                //
                // A recover/undo does NOT resurrect a closed panel: it re-runs this same path with the
                // photograph back, and a panel that is gone is gone (ruled — reopening is one
                // right-click, and resurrect machinery is not worth its state).
                lap("meta_swap");
                remap_floating_panels(scan_same_folder, &new_arc, &landing.index, start, new_len);
                let (sel_had, sel_kept) = selection_sc.restore_scan_selection(sel_carry, new_arc.clone(), landing.index.clone(), sel_same_folder, is_library);
                if let Some(id) = overview_anchor {
                    select_set_sc.borrow_mut().restore_anchor(landing.index.position_of(id));
                }
                if sel_had && sel_kept == 0 {
                    // The remap emptied a live selection (its photos were deleted, or this is a new
                    // folder). Through the ONE exit helper, so the view can never be stranded on a
                    // category whose chip has just unmounted — and marked NOT user-initiated, so a swap
                    // raises no recovery toast (spec R-E: a swap is not a clear the user asked for).
                    if let Some(a) = aw.upgrade() { selection_sc.leave_empty_filter(&a); }
                }
                // v0.8.131 (F-P4 rule 2): RETIRE THE [Restore] OFFER when the folder under it changes —
                // the Resume pill's retirement, extended to its sibling as it should have been. The
                // stash, the pill and the sentence go together: leaving the sentence would describe a
                // selection cleared in a folder the user has left.
                if !sel_same_folder {
                    let stale = selection_sc.discard_stale_scan_restore(&dir);
                    if stale {
                        if let Some(a) = awz_restore_sc.upgrade() {
                            // Only the pill's OWN card is taken down. A newer toast has already
                            // cleared `toast-restore` for its own reasons, and killing whatever is on
                            // screen at a folder swap would eat somebody else's sentence.
                            if a.get_toast_restore() {
                                a.set_toast_restore(false);
                                notices_sc.expire_restore_toast();
                            }
                        }
                    }
                }
                // v0.8.69 (E/H2): reseed the XMP-sync journal to the NEW folder's ratings (name-keyed, and names
                // repeat across folders → it MUST be cleared + reseeded so a swap never mass-writes sidecars).
                lap("selection_restore");
                if reorder.is_some() {
                    // lag8: the same photos in another order, with their stars carried: the journal ends
                    // exactly as a reseed leaves it (its names are this list's), writing only what differs.
                    let mut journal = row.xmp_journal.borrow_mut();
                    for (shot, &stars) in new_arc.iter().zip(review.ratings().iter()) {
                        let stars = stars.clamp(0, 5) as u8;
                        if journal.get(&shot.name) != Some(&stars) {
                            journal.insert(shot.name.clone(), stars);
                        }
                    }
                } else {
                    support::reseed_xmp_journal(&new_arc, &review.ratings(), &row.xmp_journal);
                }
                lap("xmp_journal");
                *row.leftovers.borrow_mut() = extra; // N8: this folder's moved-out entries (per-folder state)
                *current.borrow_mut() = start;
                if let Some(app) = aw.upgrade() {
                    app.set_library_list(is_library || library_member);
                    if is_library || library_member {
                        counter_order::publish_list(&app, landing.index.id_at(start));
                    }
                }
                if library_member {
                    library_open::ordinary_landed(dir.clone(),new_arc.clone(),landing.index.clone(),start,
                        row.listing_stamps.borrow().clone().unwrap_or_default(),member_listing);
                }
                // v0.9.4 (§66/P4a): `nav_dir.set(1)` used to sit HERE — folded into `view.reset_for_swap(start)`
                // below (one of ViewReset's thirteen transients; the move down a few lines is inert — apply_scan
                // is atomic on the UI thread and nothing between reads nav_dir).
                // LV5 chokepoint (§6.0): a folder swap drops the SAME six developed-cache stores as a
                // gamut/profile change — route them through `drop_developed_caches` so the two paths can
                // never diverge (any colour-dependent cache added there is dropped on swap too, for free).
                lap("ui_list_flags");
                drop_developed_caches(&fast.cache, &detail, &roi, &l2);
                // Restore the selected upload mark after the display reset.
                fast.on_folder_swap();
                if fast_upload { fast.uploading.borrow_mut().insert(start); }
                // v0.8.112 (R1a): forget the per-format cost MEASUREMENTS with the folder they were
                // taken in. Each folder is then judged from the static prior plus its own frames — which
                // is the premise the whole posture rests on, since the flood happens at OPEN, exactly
                // when the only honest answer is the prior. (v0.8.111 left these process-global with no
                // reset anywhere, so a class learned in a folder of 12 MP HEICs governed the next
                // folder's open.) Placed at the same chokepoint as the tier swap-clears, deliberately:
                // one place to read, one place that can rot.
                // Keeping prepared work (2 November): a carrying rescan is the same folder, so it keeps
                // its learned cost and the HEIC service record, with fewer decodes to relearn them from.
                if !promoted && rescan_carry.is_none() { support::reset_fast_cost(); }
                // v0.8.196 fix tail (skeptic A, O4): …and the efficiency posture's LATENCY estimate, which
                // takes the NEW generation rather than merely emptying: in-flight decodes are not
                // cancelled at a swap, and `latency_ewma_update(None, s)` seeds OUTRIGHT, so without the
                // stamp the first straggler from the folder just left became this folder's `L` in full
                // (a 2.5 s HEIC setting a 12 MP JPEG folder's clock to the 5 fps floor). Read after the
                // `generation.fetch_add` above, so the value adopted is the one workers will compare to.
                support::reset_fast_latency(generation.load(Ordering::Relaxed));
                // v0.8.149 (F8): …and the hardware lane's per-folder memory, at the SAME chokepoint and
                // for the same reason. `reset_fast_cost` now also resets F1's service ledger (so every
                // folder opens with the flood protections armed); this bumps the decline memo's
                // generation, so a file that spent the whole hardware budget for nothing in the last
                // folder is asked again in this one — the memo can never outlive the folder that taught
                // it, and it cannot grow across a session of swaps.
                hwheic::note_folder_swap();
                // v0.8.30 (§64): the detail tier's swap-clear, by construction (see DetailTier::on_folder_swap)
                // = clear_developed() {cache, order, failed} + the `uploading` slot. Its {cache, order, failed}
                // were ALSO just cleared by drop_developed_caches (they stay there for the GAMUT path); this
                // second clear is the same harmless no-op as fast's. This ABSORBS the standalone
                // `det_uploading.set(None)` that used to sit ~60 lines below (moved up here, provably inert to
                // move — nothing between reads/writes it, and no tick step runs mid-apply_scan).
                detail.on_folder_swap();
                // A GPU result may be parked here or arrive later through the channel.
                if detail_upload { detail.uploading.set(Some(start)); }
                parked_done.borrow_mut().retain_mut(|done| {
                    let gen = generation.load(Ordering::Relaxed);
                    let keep = done.relocate(gen,start);
                    if !keep { render_upload::release_upload(done,gen,&fast.uploading,&detail.uploading); }
                    keep
                });
                // v0.8.31 (§64): the ROI/zoom tier's swap-clear, by construction (see RoiZoom::on_folder_swap)
                // = clear_developed() {tiles} + the three swap-EXTRAs (region overlay, the (gen,idx) failure
                // latch, the source-dim memo). `tiles` was ALSO just cleared by drop_developed_caches (it stays
                // there for the GAMUT path); this second clear is the same harmless no-op as fast's/detail's.
                // This ABSORBS the three scattered lines that used to sit here — `roi_region.take()`,
                // `roi_failed…clear()`, `roi_src…clear()` — provably inert to fold in (nothing between
                // reads/writes them and no tick step runs mid-apply_scan). F9: the (gen,idx) keys can't collide
                // across folders, but clearing keeps the set bounded across a long session of swaps.
                roi.on_folder_swap();
                // v0.9.4 (§66/P4a): `shot_gamut.borrow_mut().clear()` used to sit HERE — folded up into
                // `meta.on_folder_swap()` above (one of PerShotMeta's nine stores; see the note there).
                // v0.8.167: …and its sibling, the FILE-side answer for managed derived frames. Cleared
                // at the same chokepoint for the same reason, and generation-keyed besides (L43: the
                // folder generation is what un-sets it, and a swap moves the generation).
                // v0.8.32 (§64): the film/thumbnail tier's swap-clear, by construction (see Film::on_folder_swap)
                // = {thumbs, pending, frost, failed}. This ABSORBS the four scattered lines that used to sit here
                // — the thumb_cache/thumb_pending/frost_map clears + the `thumb_failed…clear()` ~14 lines below —
                // into ONE call, provably inert to fold up (nothing between reads/writes them, and no tick step
                // runs mid-apply_scan; the intervening rot/apply_slot/rot_acked lines touch only OTHER per-folder
                // stores). A3 (§61): the old folder's frost mips are meaningless (indices re-keyed) — clearing
                // stops a new-folder fast decode reading a stale same-index mip as its backdrop (the §61 bug this
                // extraction hardens by construction). The (gen,idx) failure keys can't collide across folders,
                // but clearing keeps the set bounded across a long session of swaps. Unlike fast/detail/roi there
                // is NO drop_developed_caches overlap on any film store, so this is the SOLE clear (no double-clear).
                film.on_folder_swap();
                film.arm_open(id, new_len);
                // v0.9.4 (§66/P4a): the rotation tier's swap reset, BY CONSTRUCTION (see RotState::on_folder_swap).
                // ABSORBS the four scattered rotation-domain lines this fn used to run — `rot.clear_indexed()`,
                // `rot.load_rotations(...)`, `*apply_slot.lock() = None` (finding #5, folder-stale batch), and
                // `rot_acked.borrow_mut().clear()` (finding #7, per-folder ack) — into ONE call. `apply_slot` +
                // `rot_acked` are now owned RotState fields, so a swap clears them by construction. Replacing (not
                // merging) the deltas stops folder A's deltas from bleeding into folder B.
                // The turns by name and the ack are the landed row's since (`row.rotations`, `row.rot_acked`,
                // reached by `rot` through the table): this call still replaces the first and clears the
                // second at EVERY landing, so a same-folder landing keeps neither by being in the row.
                // v0.9.61 (A1.1): whatever the worker published in the sliver between `flush_old`'s drain
                // (a few lines up, which rebased and persisted the outgoing folder's written shots) and
                // this call is written-but-unjournaled — say so, by name, rather than dropping it silently.
                lap("tiers");
                lap("tiers");
                if let Some((_, orphaned)) = rot.on_folder_swap(&rotations, &new_arc) {
                    if !orphaned.is_empty() {
                        log_event(&format!(
                            "rotation apply: {} shot(s) were written but landed after the outgoing folder's journal flush ({}…) — their rotation is on disk and their pending delta stays recorded; re-check that folder before applying rotations there again",
                            orphaned.len(),
                            orphaned.first().map(|(_, n, _, _)| n.as_str()).unwrap_or("")
                        ));
                    }
                }
                if is_library { rot.load_window_rotations(&new_arc, &landing.index); }
                // v0.8.49: seed the swapped-in folder's live attrs + routing flag (REPLACING the old
                // folder's — flush_old above already persisted those). A json folder frees its MRU slots:
                // any MRU-held memory migrates into the attrs first and is written into the json by the
                // next flush (owner rule 3 — such folders consume no cap slots). SAME-FOLDER rescans keep
                // the LIVE attr fields where set — the disk state can lag the async writer by a beat (a
                // sort pick / dwell just before the rescan must not regress).
                // Issue #11 batch B1: the attrs as the file has them, for this load's baseline below, so
                // MRU memory migrated into a journal folder and live attrs a rescan keeps stay dirty and
                // reach the next flush; the gated final flushes would otherwise skip them. A fresh open
                // reads disk, so this folder's earlier save attempts no longer say anything about it.
                // R1: an attempt whose bytes are still unsaved is kept (this open read those bytes).
                lap("rot_swap");
                let disk_attrs = attrs.clone();
                if !scan_same_folder {
                    support::forget_review_attempts(Path::new(&dir.display().to_string()));
                }
                {
                    let dir_str = dir.display().to_string();
                    // v0.8.98 (v0.8.97-audit C9): the test reads the SCAN domain's memory, not `cur_dir`
                    // (which only tracks folders that had photos, and starts on the remembered folder
                    // after a plain launch). `last_scanned_dir` still points at the PREVIOUS scan here —
                    // the tail records this one, unconditionally. See support::LastScannedDir.
                    let same_folder = scan_same_folder; // v0.8.132 (J16 (f)): the arm's one answer
                    row.had_file.set(had_file);
                    // A same-folder landing keeps each LIVE field where one is set, over what the file
                    // holds; another folder's row is new, so its file's attrs stand alone
                    // (`folder_table::landed_attrs` has the rule and its reason).
                    let mut fa = folder_table::landed_attrs(same_folder, row.attrs.borrow().clone(), attrs);
                    // R6 (1 November safety round): a folder whose review file couldn't be read keeps its
                    // settings memory, since nothing can be saved into that file this visit.
                    if had_file && !matches!(review_load, support::ReviewLoad::Unresolved(_)) {
                        if fa.resume_shot.is_none() {
                            fa.resume_shot = lru_get(&viewed_lru.borrow(), &dir_str);
                        }
                        if fa.sort.is_none() {
                            fa.sort = lru_get(&sort_lru.borrow(), &dir_str);
                        }
                        // v0.8.89: migrate any MRU-held panel min-state into the json attrs (owner rule 3).
                        if fa.panel_min.is_none() {
                            fa.panel_min =
                                lru_get(&panel_lru.borrow(), &dir_str).as_deref().and_then(decode_panel_min);
                        }
                        viewed_lru.borrow_mut().retain(|(d, _)| d != &dir_str);
                        sort_lru.borrow_mut().retain(|(d, _)| d != &dir_str);
                        panel_lru.borrow_mut().retain(|(d, _)| d != &dir_str);
                    }
                    *row.attrs.borrow_mut() = fa;
                    // v0.8.89: restore this folder's remembered floating-panel min-states. Same precedence as
                    // sort/resume (json attr → settings MRU → None).
                    // v0.8.97 (owner Q1): THE folder-open choke point for the whole four-field panel state.
                    // Memory wins where it exists (and reopens both panels visible — the memory only ever
                    // stored the min flags); with no memory the launch preference decides, exactly as if
                    // the seg's cell had just been clicked. A SAME-FOLDER rescan still skips the restore
                    // entirely — the live UI already reflects the user's state, re-applying would fight a
                    // toggle made mid-scan, and under the new model it would also yank panels the user
                    // just hid back on screen after every post-op rescan. Seed panel_min_seen so the tick
                    // recorder ignores the restore.
                    if !same_folder {
                        if let Some(a) = aw.upgrade() {
                            let cap = eff_resume_cap(a.get_sort_cap_custom(), a.get_sort_cap_tier()) as usize;
                            let json_attr = if had_file { row.attrs.borrow().panel_min } else { None };
                            let mem = resolve_panel_min(json_attr, &panel_lru.borrow(), &dir_str, cap);
                            photo_details::apply_panels_open(&a, mem);
                            photo_details::reseed_panel_min_seen(&a, &panel_min_seen); // v0.8.98: ONE reseed body, seven sites
                        }
                    }
                }
                // v0.9.63 (merge): main's loose `support::take_apply_batch(&apply_slot)` + the
                // `rot_acked.borrow_mut().clear()` that stood here on the trunk are BOTH already done on
                // this branch, thirty lines up, by `rot.on_folder_swap(…)` — v0.9.4 (§66/P4a) moved
                // `apply_slot` and `rot_acked` INSIDE `RotState` so a swap clears them by construction,
                // and v0.9.61 (A1.1) made that call RETURN the orphaned batch so the same sentence is
                // logged from the same one place. Re-adding them here would drain an already-drained
                // slot and clear an already-cleared ack.
                // v0.8.32 (§64): `thumb_failed.clear()` used to sit HERE — folded up into `film.on_folder_swap()`
                // above (the (gen,idx) latch is one of Film's four stores; see the note there).
                // v0.9.4 (§66/P4a): the wb_cache/wb_requested/exif_cache/exif_requested/dims_requested clears, the
                // cloud_tagged reseed block, and exif_built.set(None) used to sit HERE — folded up into
                // `meta.on_folder_swap()` above (PerShotMeta's stores; see the note there). v0.8.89: the
                // exif_retry empty-parse map is one of those stores now, so it clears there too, and v0.8.93's
                // cs_built (the colour chip's own signature) is reset in the same place.
                // v0.8.183 (W7): the cloud sweep's attempt + backoff ledger is folder-scoped exactly like the
                // latches it governs, but it arrived on the trunk AFTER the v0.9.4 fold, so it is not one of
                // PerShotMeta's stores and keeps its own line at this same chokepoint.
                lap("attrs");
                cloud_retry.borrow_mut().clear();
                // v0.8.99 (H2a): close out the OUTGOING folder's browse-lane decode statistics before
                // the new one starts filling the buckets — otherwise a short folder (the 5-shot HEIC
                // testkit) never reaches a reporting window and its numbers are never seen at all.
                flush_decode_stats();
                // v0.8.99 (H1): …and probe the codec if THIS is the first folder with a HEIC in it.
                // Latched process-wide, so opening ten HEIC folders still logs one line. On macOS the
                // probe is a stub line (Image I/O has no codec registry to interrogate). An order of the
                // list on screen has the photos its own landing already looked through.
                if reorder.is_none() {
                    probe_heic_once(&new_arc);
                }
                // A carrying rescan took its stack out above and restores it below. An explicit
                // return from a combined list carries no pictures but keeps the same photos' edits.
                if returning_to_folder {
                    library_marks::return_to_folder(&mut undo_stack.borrow_mut(), &new_arc, &landing.verdict);
                } else {
                    *undo_stack.borrow_mut() = UndoRedo::default();
                }
                // (move-undo pairs are folder-TAGGED, so a folder switch invalidates them by identity in the
                //  tick's step #11 — no explicit clear here, which previously also wiped a same-folder re-scan)
                // v0.9.4 (§66/P4a): the view/nav transients' swap reset, BY CONSTRUCTION (see
                // ViewReset::reset_for_swap). ABSORBS the twelve scattered lines this fn used to run here —
                // compare/pan_carry, shown/last_seen/blur_key/last_film_key, and the filmstrip gesture state
                // (film_pos/base/follow/target/dragging + scrubbing, audit ORANGE) — plus the `nav_dir.set(1)`
                // that used to sit up in the payload block, into ONE call. The filmstrip recentres on `start`;
                // a scroll/drag/scrub started on the OLD strip (live during an async scan) can no longer strand
                // the new strip off its start shot or freeze the frosted backdrop.
                view.reset_for_swap(start);
                // v0.8.126 (R2 / audit N1+N14): the COMPARE halves' presented-shot records, beside
                // the single view's (which `view.reset_for_swap` above owns on this trunk).
                // Belt-and-braces now that `HalfFrame` carries the generation — the (gen, idx) key
                // already makes a surviving record read `Clear` — but the two records answer the same
                // question `shown` does, and there is no defensible reason for one to be reset here and
                // the others not. The compare-ENTRY reset the finding also suggested is deliberately
                // NOT added: a same-folder re-entry legitimately wants the `Hold` arm to keep valid
                // pixels, and clearing there would cost a needless loading flash.
                reset_compare_for_scan();
                // R4 (1 November safety round): a held arrow and banked wheel notches belong to the
                // folder being left; this tick's wheel step runs after this landing. Same-folder landings
                // (the photo-first promotion, re-sorts, post-op rescans) keep them.
                if !scan_same_folder {
                    navigation::end_gestures_on_folder_change(Instant::now(), &held_dir, &wheel_accum, &wheel_advance);
                }
                // v0.9.63 (merge): the trunk's twelve loose lines here — last_seen, the backdrop-key
                // invalidate, the widened last_film_key sentinel, and the whole filmstrip gesture reset
                // — are `view.reset_for_swap(start)` above on this branch (v0.9.4 §66/P4a). The merge
                // widened the bundle's tuple to seven and moved it onto `BackdropKey::invalidate`, so
                // the two trunks now reset the SAME state through one call instead of twelve.
                // R1 (1 November safety round): a map read from this process's unsaved save bytes is
                // newer than the file, so the baseline starts dirty (empty never matches a snapshot) and
                // the backstop and the final flush write it again, whatever became of that save.
                lap("stats+undo+view");
                // A returned review already has the file's baseline, advanced by the outgoing
                // save if needed. Rebuilding from the live marks could hide an unsaved edit.
                if !returned_review {
                    let adopted = support::adopted_baseline_stays_dirty(
                        from_ledger, new_len > 0, scan_same_folder, &row.baseline.borrow());
                    // The list's one pass for its marked photos, which the store keeps for the saves
                    // (`review_store::ReviewStore::marked_of`: the values were installed above).
                    let mut m = review.marked_of(row.folder, &new_arc);
                    merge_selection_extra(&mut m, &row.leftovers.borrow()); // N8: baseline matches the flushes
                    // v0.8.0: deltas already reloaded above. B1: the file's attrs, not the merged live ones.
                    // The state as loaded, one object for the merge base and for the baseline.
                    let loaded = std::sync::Arc::new(crate::review_peek::ReviewSnapshot { photos: m, rotations: rot.rotations_snapshot(), attrs: disk_attrs });
                    if !is_library && !scan_same_folder {
                        row.photo_review.borrow_mut().opened_with(
                            loaded.clone(),
                            review_origin.stamp().filter(|_| !matches!(review_load, support::ReviewLoad::Unresolved(_))),
                            from_ledger,
                        );
                    }
                    *row.baseline.borrow_mut() = if adopted { support::Baseline::default() } else { loaded.into() };
                }
                lap("baseline");
                selection_sc.refresh_scan_filters(&aw, scan_same_folder);
                lap("filters");
                memory.land(&dir, new_len > 0, front_page, identity);
                {
                    let mut nav = memory.front.borrow_mut();
                    nav.land(request_id, front_page);
                    nav.remember_empty(&dir, new_len == 0 && !front_page && !scan_err, request_id != 0 && !is_library);
                }
                if let Some(a) = aw.upgrade() {
                    // Safety round review R2 (1 November, owner: grey it out): Apply rotations is faded while
                    // the folder it acts on is marked unreadable. Set at every landing, after the mark
                    // (`note_review_load` above) and `cur_dir` are written, the only places either input
                    // changes, so it clears exactly when the mark does or Apply's folder changes.
                    a.set_apply_rotations_waits(support::apply_rotations_waits(&cur_dir.borrow()));
                    // v0.8.116 (D-A): the swap publishes the FOLDER; the tick fills all three tiers on the
                    // first shot. Written together so the outgoing folder's filename can never be shown
                    // under the incoming folder's path.
                    support::publish_folder_words(&a, &dir);
                    publish_landing(&a, &dir, front_page);
                    a.set_info_name("".into());
                    // v0.8.95 (v0.8.94-audit V14): …and the metadata UNDER that name. The swap clears
                    // `exif_cache` + `exif_built` above (meta.on_folder_swap), so with the panel expanded
                    // across the swap the build's `render` is None and its two writers never run — the
                    // tick then rewrites `info-name` with folder B's first filename while folder A's
                    // shot's camera / lens / ISO / shutter / date / artist are still on screen, until B's
                    // off-thread parse lands. The cache is empty by construction here, so this blanks
                    // unconditionally (the mount edge's `contains_key` test would answer the same). Same
                    // helper as that edge — one honest blank, three edges (expand, immersive exit, swap).
                    photo_details::blank_exif_panel(&a, &exif_model);
                    // v0.8.160 (R2/U2, the second arm): the compare-edge latch belongs to the folder
                    // being LEFT, and this is a FORCED exit. Carried across a folder CHANGE it makes the
                    // next tick's restore arm write `info-min = false` against the incoming folder's
                    // freshly seeded pair — B's panel springs open against B's own remembered layout and
                    // the blind recorder banks the write as B's arrangement. There is nothing to
                    // restore: the panel that was minimised belongs to a folder that is gone. A
                    // same-folder rescan keeps the latch, because there the restore is correct.
                    if !scan_same_folder {
                        photo_details::clear_compare_info_latch(&cmp_info_last, &cmp_info_by_us);
                    }
                    // v0.9.4 (§66/P4a): the folder-swap transient-UI reset (Scanning overlay [async-gated],
                    // region/compare, confirm dialog + captured delete identity, both context menus, zoom/pan)
                    // folded into one `reset_transient_ui` helper — was ~12 scattered `a.set_*` lines here.
                    if is_library && !library_move { a.set_scanning(false); }
                    // A promotion or a kept rescan restores zoom and pan later in this same
                    // landing. Keep the intent as well, even if the old scale happened to be 1.
                    let request = (a.get_zoom_mode(), a.get_zoom_request_pct());
                    reset_transient_ui(&a, &del_pending, id != 0);
                    // F31.1: an Export sheet still open was opened over the folder that just left; its Export
                    // would read this one. A same-folder rescan (or a move inside a Library list) keeps it.
                    if !scan_same_folder {
                        crate::export_editor::invalidate_sheet(&a);
                    }
                    if promoted || kept_view.is_some() {
                        a.set_zoom_mode(request.0);
                        a.set_zoom_request_pct(request.1);
                    }
                    a.set_opening_wait_dir(0);
                    a.set_opening_before(partial && pending_edges.0);
                    a.set_opening_after(partial && pending_edges.1);
                    a.set_opening_photo(partial);
                    if partial {
                        a.set_photo_ready(false);
                        a.set_cur_failed(false);
                    }
                    photo_open_id.store(if partial { id } else { 0 }, Ordering::Relaxed);
                    // v0.8.49: the swap also invalidates the position-chip sort menu (same C2 rule) and
                    // syncs the menu's marks to the sort actually APPLIED to the swapped-in list.
                    crate::sort_overview::landing_menu(&a, overview);
                    if !is_library {
                        let menu = support::menu_sort(sort, row.taken_pass.borrow().as_ref().and_then(|p| p.pick));
                        let menu = root_choice.borrow().pending_root_sort(&dir).unwrap_or(menu);
                        a.set_sort_method(menu.0.as_i32());
                        a.set_sort_desc(menu.1);
                        // The roll's order follows the open folder's, but not while the Library stands on a folder
                        // above it (`roll_open::show_above`: the roll has that folder's own order).
                        if !(library_member || a.get_library_mounted() && root_choice.borrow().live_sort(&dir).is_some()
                            || crate::roll_open::above(&dir)) {
                            a.set_roll_folder_sort_method(menu.0.as_i32());
                            a.set_roll_folder_sort_desc(menu.1);
                            a.set_roll_root_has_journal(had_file);
                        }
                    }
                    // (v0.8.50's title-bar path menu was closed here too, for the same C2 reason — its
                    // "Copy path" read the CURRENT shot. v0.8.192 retired the menu; the pill's click
                    // reads `cur` at dispatch time, so there is nothing left to invalidate at the swap.)
                    // The folder row's menu lists the folders beside the folder that just left, and the list behind
                    // its "…" that folder's own path: both close at the swap.
                    a.set_row_menu_open(false);
                    a.set_row_list_open(false);
                    a.set_empty_state(new_len == 0);
                    if new_len == 0 {
                        // M2: distinguish "folder unreadable" (scan IO error) from "folder genuinely has no
                        // photos" — the honest empty-state, not the misleading "No photos" one.
                        support::set_empty_stage_text(
                            &a,
                            if scan_err { tr_noop!("Couldn't read this folder") } else { tr_noop!("No photos in this folder") },
                        );
                    }
                }
                lap("memory+ui");
                // 1.1.0-rc.1 (issue #11 batch, M5): on the Mac, a refused listing also says which
                // permission may be missing. Other systems keep the plain empty state.
                if scan_err {
                    if let Some(msg) = support::folder_denied_notice(scan_denied, cfg!(target_os = "macos")) {
                        notif_ap.borrow_mut().push(NotifEntry::warn(i18n::tr(msg), Instant::now()));
                    }
                }
                // 1.1.0-rc.1 (issue #11 batch, O2): an opened file the final scan doesn't list says the
                // folder opened instead (it lands on the first photo), and no resume offer competes with it.
                if !partial {
                    if let Some(name) = &unlisted_target {
                        notif_ap.borrow_mut().push(NotifEntry::warn(
                            tr_format!("Couldn't show {name} — opened its folder instead.", name = name), Instant::now()));
                    }
                }
                // D2 (v0.3.61): the resume ask — Falcon's settings remember the last-viewed shot for
                // this folder; if it differs from where we land, offer to jump (ask, never auto). A SYNC
                // move/undo/delete/recover re-scan skips it: same folder, user already in place.
                // A genuine async open offers after its final stage, whether opened by photo or folder
                // (`resume_offer_allowed`). Partial stages and rereads never offer; the saved position
                // is not overwritten by the partial photo before this final-stage comparison.
                if !is_library && !partial && support::resume_offer_allowed(id != 0, land.is_some()) && new_len > 0 && unlisted_target.is_none() {
                    // v0.8.49: a json folder's memory comes from ITS json attr (migrated above; gated on
                    // the resume cap — 0 = feature off, the attr is ignored, never scrubbed); other
                    // folders use the settings LRU exactly as before.
                    let lv_opt = if had_file {
                        aw.upgrade()
                            .filter(|a| eff_resume_cap(a.get_resume_cap_custom(), a.get_resume_cap_tier()) > 0)
                            .and_then(|_| row.attrs.borrow().resume_shot.clone())
                    } else {
                        lru_get(&viewed_lru.borrow(), &dir.display().to_string())
                    };
                    if let Some(lv) = lv_opt {
                        if let Some(idx) = support::resume_index_in(&new_arc, &identity::ListFolders::One(row.folder), &identity::ReviewKey::new(row.folder, &lv)) {
                            if idx != start {
                                notif_ap.borrow_mut().push(
                                    NotifEntry::info(tr_format!("You were at {photo} last time — resume?", photo = lv), Instant::now())
                                        .with_resume(idx as i32, &lv)
                                        .in_dir(&dir.display().to_string()), // v0.8.120 (O6)
                                );
                            }
                        }
                    }
                }
                // v0.8.36 (ITEM 3): register this landed folder + warn (once) if another LIVE Falcon window
                // already has it open (selection edits are last-writer-wins). Only a real async OPEN (id != 0)
                // that lands with photos warns — a sync move/undo re-scan (id == 0) is the same already-
                // registered folder. reap_stale_temps clears any `.falcontmp` a prior crash left mid-write.
                if !is_library && id != 0 && new_len > 0 && !promoted {
                    if let Some(w) = support::register_open_folder(&dir, true) {
                        notif_ap.borrow_mut().push(NotifEntry::warn(w, Instant::now()));
                    }
                }
                lap("resume+register");
                if let (Some(promotion), Some(a)) = (promotion, aw.upgrade()) {
                    promotion.restore(&a, &fast, &detail, &film, &rot, &undo_stack, &roi, (&meta,generation.load(Ordering::Relaxed)), Some(&l2));
                }
                // Restore the carried history before returning any turns to the Library.
                if let Some(carry) = rescan_carry {
                    carry.restore((&fast, &detail, &film, &roi), &l2, &rot, &undo_stack, (&meta, generation.load(Ordering::Relaxed)));
                }
                // R8: after the carry, so the steps of a photo that came back and the stack it put back
                // address this list. Another folder has its own Ctrl+Z, and says "another folder" afresh.
                {
                    let mut hist = file_history.borrow_mut();
                    let returned = std::mem::take(&mut hist.returning);
                    if scan_same_folder {
                        support::return_parked_steps(&mut undo_stack.borrow_mut(), returned, &new_arc, &landing.index, &identity::ListFolders::One(row.folder));
                    } else {
                        hist.nudged = false;
                    }
                }
                library_marks::finish_landing(&mut undo_stack.borrow_mut(), &new_arc, &landing.verdict);
                // After every reset above, like the carry itself. The next tick's `step_bookkeeping` then
                // captures the kept zoom as a normal pan carry, and the tick moves the kept tiles in right
                // after its clear.
                if let (Some(kept), Some(a)) = (kept_view, aw.upgrade()) {
                    kept.restore(&a, &view.compare, (&cmp_a_idx, &cmp_b_idx), &roi);
                    if let Some(half) = library.as_ref().and_then(|ready| ready.overview_half) {
                        crate::comparison::commit_move(&a, &cmp_a_idx, &cmp_b_idx, half, start, &mut current.borrow_mut());
                    }
                }
                // What a press in the Library carried with this open (`roll_open.rs`: a Compare row's pair, or a row of
                // the view of one photo): after every reset above (a fresh list closes Compare and is at Fit) and in the
                // same landing as the switch, so what it asks is sent before the photo view's first frame: Compare, the
                // panels and the zoom to Fit are pressed there, each behind its own gate in the photo view
                // (`view_rows::act`: a dialog; View EXIF's limit of open panels), for a photo still in the landed list;
                // Zoom 1:1 only starts its wait for the photo's first picture (`roll_open::photo_shown`), and Immersive
                // on a Mac only starts the window's own change to full screen.
                if let (Some(ready), Some(a)) = (&library, aw.upgrade()) {
                    roll_open::at_landing(&a, &ready.prepared.keys, generation.load(Ordering::Relaxed));
                }
                // R46: the blue edge, on the stage this landing has settled. What is lit carries through the landing's
                // map; a photo the person brought back (a Recover's, an Undo move's, and nothing else) that lands off
                // what the strip or the grid shows lights its side, judged in the tick once they have settled. Taken
                // at every landing, so nothing waits for a later one; a landing that keeps nothing clears it.
                lap("carry_restore");
                let brought = std::mem::take(&mut file_history.borrow_mut().brought_back);
                let stage = blue_edge::Stage { current: *current.borrow(), halves: view.compare.get().then(|| (cmp_a_idx.get(), cmp_b_idx.get())) };
                film.edge.borrow_mut().landed(kept_scroll.as_ref().map(|kept| kept.identity()), &brought, &new_arc, stage);
                // R3: the strip back to where the person scrolled it, and the rest for the tick. Set at
                // every landing, so a re-sort or a folder change leaves nothing behind it. A take-out and
                // a reread landing in one tick are one landing to the steps that hold the scroll.
                if let Some(strip) = kept_scroll.as_ref().and_then(|kept| kept.strip) {
                    view.restore_free_scroll(strip);
                }
                selection_sc.merge_landing_scroll(kept_scroll);
                // R42: every landing, so one that keeps nothing (a re-sort, another folder) ends a slide with the snap.
                film.slide.borrow_mut().landed(slide_from);
                lap("edge+slide");
                eprintln!("opened {} ({} shots)", dir.display(), new_len);
            })
        };

        // R13 (Delete round, Stage B): a file operation's reread, off this thread. It reads what a folder's listing reads,
        // by the rules of a same-folder reread, with what it needs taken here. The tick decides what to do with the result.
        let start_listing: Rc<dyn Fn(file_queue::ListingTicket)> = {
            let shots = shots.clone();
            let folders = folders.clone();
            let sort_lru = sort_lru.clone();
            let generation = generation.clone();
            let file_queue = file_queue.clone();
            let aw = app.as_weak();
            Rc::new(move |ticket: file_queue::ListingTicket| {
                let library = library_open::member(&ticket.dir);
                let cap = aw.upgrade().map_or(0, |a| eff_resume_cap(a.get_sort_cap_custom(), a.get_sort_cap_tier()) as usize);
                let live_sort = if library.is_some() {
                    library_open::active_photo_sort().map(|(method,desc)| support::encode_sort_spec(method,desc))
                } else { folders.row().attrs.borrow().sort.clone() };
                let input = file_queue::ListingInput {
                    review_on_return: (ticket.returning && library.is_none() && aw.upgrade().is_some_and(|a|
                        !a.get_library_mounted() && !a.get_library_list() && !a.get_empty_state()))
                        .then(|| crate::review_return::ReturnCheck::for_row(&folders.row(), &ticket.dir)),
                    library,
                    live: shots.lock().unwrap_or_else(|e| e.into_inner()).clone(),
                    live_sort,
                    sort_lru: sort_lru.borrow().clone(),
                    sort_cap: cap,
                    // A reread never starts a date read, and its sort reads nothing. With no read running, it
                    // reads a few dates. During a read it reads none, so the order on
                    // screen changes once, at the read's own landing.
                    inline_dates: folders.row().taken_pass.borrow().is_none(),
                };
                file_queue::spawn_listing(ticket, input, generation.clone(), file_queue.clone());
            })
        };

        // Delete round, Stage B (3 November): the press of a delete, at the tick's top. The next photo shows
        // at once, because the list really is shorter, and the file goes behind it on the queue. In this order:
        // the record, with the photos' undo steps, from the list their places address; the landing, whose
        // own `flush_old` runs first, while the photo is still listed, so a star and any fresh XMP are queued;
        // and the job, whose barrier then covers them, THEN enumerates (`file_queue::run_delete`, v0.8.70
        // FIX 4). R40: redo clears here, after the gates, because the Mac's menu arm presses from inside a tick.
        let take_out: Rc<dyn Fn(file_queue::TakeOut)> = {
            let shots = shots.clone();
            let current = current.clone();
            let generation = generation.clone();
            let undo_stack = undo_stack.clone();
            let file_history = file_history.clone();
            let file_queue = file_queue.clone();
            let act_seq = act_seq.clone();
            let apply_scan = apply_scan.clone();
            let folders = folders.clone();
            let applied_sort = applied_sort.clone();
            let landing_took = landing_took.clone();
            let preview_landing = preview_landing.clone();
            let (reopen_pending, scan_id, scan_done) = (reopen_pending.clone(), scan_id.clone(), scan_done.clone());
            let last_scanned_dir = last_scanned_dir.clone();
            let (tcu, tleft) = (toast_counts_unread.clone(), toast_left.clone());
            let compare = compare.clone();
            let (cmp_a_idx, cmp_b_idx) = (cmp_a_idx.clone(), cmp_b_idx.clone());
            let film = film.clone(); // R35: the strip's thumbnail of the photo going
            let aw = app.as_weak();
            Rc::new(move |press: file_queue::TakeOut| {
                if !library_open::permit(library_open::WriteAction::Files) { return; }
                let began = Instant::now();
                // Nothing lands between a press and this drain, so its places still address the list. F1's
                // rule holds it anyway: a delete that isn't of the list it was pressed on doesn't happen.
                if press.gen != generation.load(Ordering::Relaxed) {
                    log_event(&format!("delete: the list changed under the press of {} — refusing", press.name));
                    if let Some(a) = aw.upgrade() {
                        show_transient_toast(&a, &tcu, &tleft, i18n::tr("Folder changed — delete cancelled"), 10_000);
                    }
                    return;
                }
                support::note_file_press(&undo_stack); // R7
                if let Some(a) = aw.upgrade() {
                    operation_notices::clear_recovered_card(&a, &tleft); // R36
                }
                // R35: the small picture of each photo going, while its place still addresses the strip's
                // thumbnails, before the renumber: for the card of one photo, and the lines of a selection's fold
                // (R33). No decode: a blank tile if it isn't loaded. Memory only.
                let pictures: Vec<(String, slint::Image)> = {
                    let thumbs = film.thumbs.borrow();
                    press.targets.iter().map(|(at, shot)| (shot.name.clone(), thumbs.get(at).map_or_else(slint::Image::default, |(img, _)| img.clone()))).collect()
                };
                // R3 (1 November safety round), as `order_again`: a reopen still scanning is an older listing,
                // which would bring the photo back.
                if reopen_pending.borrow_mut().superseded_by_rescan(scan_id.load(Ordering::Relaxed)) {
                    support::begin_explicit_scan(&scan_id, &scan_done);
                }
                let on_screen = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let was_on = on_screen.get(*current.borrow()).map(|s| s.name.clone());
                let name = press.name.clone();
                // The folder as `apply_scan` asks: a list that carries no review of its own has to land as
                // this same folder, for the live ratings and marks to come across (`carry_live_review_on_rescan`).
                let done = support::take_out_scan(
                    &on_screen, &press.targets, PathBuf::from(last_scanned_dir.borrow().dir()), folders.row().listing_stamps.borrow().as_ref(),
                    folders.row().attrs.borrow().clone(), folders.row().had_file.get(), folders.row().export_manifest.borrow_mut().take(), support::AppliedScan { sort: applied_sort.get(), review_load: folders.row().review_load.get() },
                );
                // R5: which Compare half this empties, and what takes its place, by photo, for its Ctrl+Z. With
                // the Review panel's pinned list (A5), the list the landing below walks (`apply_scan` asks for the
                // same one): the seat names the photo the half will show.
                let pinned = aw.upgrade().map(|a| review_pin::order(&a)).unwrap_or_default();
                let seats = if compare.get() { support::seats_emptied((cmp_a_idx.get(), cmp_b_idx.get()), &on_screen, &done.shots, pinned.list()) } else { Vec::new() };
                // v0.8.186 (U1/U3): ONE stamp per delete, shared by the record and its events row.
                let seq = next_act_seq(&act_seq);
                // The ids of the list the press's targets address: nothing has landed since it was read above.
                let on_screen_ids = shots.lock().unwrap_or_else(|e| e.into_inner()).index().clone();
                let job = file_queue::press_delete(&file_history, &undo_stack, seq, press, &on_screen_ids, seats);
                let Some(job) = job else { return; };
                for (photo, picture) in pictures {
                    file_history.borrow_mut().hold_picture(seq, &photo, picture);
                }
                let returning = file_history.borrow_mut().hold_returning();
                apply_scan(done);
                file_history.borrow_mut().release_returning(returning);
                file_queue.push(job, None);
                let landed = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let now_on = landed.get(*current.borrow()).map(|s| s.name.clone());
                operation_notices::note_preview_landing(&preview_landing, was_on, now_on); // R6
                log_event(&format!("delete: take-out {name} in {} ms ({} photos left, landing by photo {} us)",
                    began.elapsed().as_millis(), landed.len(), landing_took.get().as_micros()));
            })
        };

        // ASYNC open (drop / picker) — show "Scanning…", then run scan_folder on a worker so a large CR3+JPG
        // shoot never freezes the UI thread (U1). The tick drains the ScanDone and applies it (apply_scan,
        // which flushes the old folder just before the swap — capturing edits made during the scan).
        // If a new explicit open cancels a partially opened folder and then fails,
        // finish the retained folder through the existing same-folder reconciliation.
        let recover_partial: Rc<dyn Fn()> = {
            let aw = app.as_weak();
            let reread = reread.clone();
            let cur_dir = cur_dir.clone();
            let recovering = scans.recovering.clone();
            let scan_id = scan_id.clone();
            let reopen_pending = reopen_pending.clone();
            Rc::new(move || {
                if aw.upgrade().is_some_and(|a| a.get_opening_photo()) {
                    // The latest open failed. Neither it nor an older reopen can
                    // still land, so they must not hold the replacement listing.
                    let id = scan_id.load(Ordering::Relaxed);
                    reopen_pending.borrow_mut().superseded_by_rescan(id);
                    recovering.set(Some(id));
                    let dir = PathBuf::from(&*cur_dir.borrow());
                    reread.borrow_mut().want(dir, true);
                }
            })
        };
        // Only a replacement can lose the ordinary folder's in-memory edits.
        // Let its worker finish before asking. The early photo and nearby stages
        // cannot prove the folder will open, and must never replace the old list
        // while the question is up. Hold the completed result, not permission
        // to discard edits on some later request.
        let guarded_scan: Rc<dyn Fn(ScanDone)> = {
            let pending = Rc::new(RefCell::new(None::<(u64, ScanDone)>));
            let request = scan_id.clone();
            let recover = recover_partial.clone();
            let front = memory.front.clone();
            let opening = library_opening.clone();
            let stay = {
                let opening = opening.clone();
                move |done: &ScanDone| {
                    front.borrow_mut().cancel_open();
                    if done.library.is_some() {
                        opening.borrow_mut().close();
                        roll_open::cancel_open();
                    }
                    recover();
                }
            };
            app.on_leave_folder_answer({
                let pending = pending.clone();
                let request = request.clone();
                let land = apply_scan.clone();
                let stay = stay.clone();
                move |leave| {
                    let Some((id, done)) = pending.take() else { return };
                    if request.load(Ordering::Relaxed) != id
                        || done.library.as_ref().is_some_and(|r| !opening.borrow().valid(r.ticket)) { return; }
                    if leave { land(done); } else { stay(&done); }
                }
            });
            let (folders, review, shots, current) = (folders.clone(), review.clone(), shots.clone(), current.clone());
            let (aw, hud, notices) = (app.as_weak(), scan_hud.clone(), notices.clone());
            Rc::new(move |done| {
                if !replaces_blocked_review(&done, &folders.row(), &review) {
                    apply_scan(done);
                    return;
                }
                if done.partial { return; }
                let Some(a) = aw.upgrade() else { return };
                // Another completed open never inherits an earlier answer.
                // The handler checks the request and Library ticket before cleanup.
                if pending.borrow().is_some() {
                    if a.get_confirm_kind() == confirm_dialog::ConfirmKind::LeaveFolder as i32 {
                        a.invoke_confirm_answer(0);
                    } else {
                        a.invoke_leave_folder_answer(false);
                    }
                }
                let live = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                hud.borrow_mut().restore(&a, live.get(*current.borrow()));
                if done.scan_err {
                    let msg = support::folder_denied_notice(done.scan_denied, cfg!(target_os = "macos"))
                        .unwrap_or(tr_noop!("Couldn't read this folder"));
                    notices.push_pending(|| NotifEntry::warn(i18n::tr(msg), Instant::now()));
                    stay(&done);
                    return;
                }
                if let Some(dialog) = confirm_dialog::wired() {
                    pending.replace(Some((request.load(Ordering::Relaxed), done)));
                    confirm_dialog::ask(&a, &dialog, confirm_dialog::ConfirmKind::LeaveFolder);
                }
            })
        };
        let begin_resolved: Rc<dyn Fn(support::ResolvedOpen)> = {
            let resolving = scans.resolving.clone();
            let resolved_open = resolved_open.clone();
            let front = memory.front.clone();
            let root_choice = reread.clone();
            let recover_partial = recover_partial.clone();
            let scan_hud = scan_hud.clone();
            let shots = shots.clone();
            let current = current.clone();
            let scan_done = scan_done.clone();
            let early_scan = early_scan.clone();
            let scan_id = scan_id.clone();
            let cur_dir = cur_dir.clone();
            let len_atomic = len_atomic.clone();
            let sel_status_slot = sel_status_slot.clone();
            // v0.8.49 sort inputs, SNAPSHOTTED at spawn (v0.8.61: json attr → MRU → Name; the worker
            // reads the target folder's own json attr itself via load_selection).
            let sort_lru = sort_lru.clone();
            let folders = folders.clone(); // R3: a reopen sorts by the live attr, as a same-folder reread
            let reopen_pending = reopen_pending.clone(); // R3
            let aw = app.as_weak();
            Rc::new(move |resolved: support::ResolvedOpen| {
                let support::ResolvedOpen { id, path, requested_at, target, identity, shown_alias, foreground, trip } = resolved;
                if scan_id.load(Ordering::Relaxed) != id { return; }
                resolving.set(None);
                let (dir, sel) = match target {
                    Ok(target) => target,
                    Err(e) => {
                        log_event(&format!("scan: couldn't open {} ({e}) — keeping the current folder", path.display()));
                        recover_partial();
                        if let Some(a) = aw.upgrade() {
                            let live = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                            scan_hud.borrow_mut().restore(&a, live.get(*current.borrow()));
                        }
                        return;
                    }
                };
                let platform = open_platform();
                let trip = trip.unwrap_or_default();
                if trip.missing_photo {
                    if let Some(a) = aw.upgrade() { missing_history_photo(&a); }
                }
                front.borrow_mut().resolved(id, trip);
                // A file or a folder dropped, or a file opened from Finder, while the Library is shown (`roll_stand`): a file
                // shows the photo view (a dropped one in the full view only when it is a photo; else the Library stays), a
                // dropped folder's roll has the top.
                roll_stand::drop_resolved(&aw, &path, &dir, sel.is_some());
                // (v0.9.21, item 6: the v0.9.12 macOS falcon.log re-point into the opened folder is
                // RETIRED — the log lives at the ONE central home next to Falcon.app; see process_life.rs.)
                // Re-opening the ALREADY-open folder is a same-folder RESCAN, never a fresh open: the scan
                // reads the selection JSON, and a rating typed meanwhile would be clobbered by that stale
                // snapshot on apply (audit ORANGE), so `apply_scan` carries the live state over it. A
                // DIFFERENT folder reads a different JSON, so the async edit-capture (apply_scan's flush) is sound.
                // v0.3.60 review: gate on len>0 — on an empty launch cur_dir is SEEDED to the remembered
                // folder without loading it, so opening THAT folder must take the fresh-open (id != 0) path
                // or the D2 resume-ask is skipped. With nothing loaded there are no live edits to clobber.
                // R1 alias (1 November safety round): the same folder under another spelling (a case
                // variant, a junction or link, a mapped drive, a trailing separator) is a reopen too, and
                // it rescans with the ON-SCREEN spelling, so the string-keyed same-folder tests in
                // `apply_scan` carry the live edits. Its own statement: the `cur_dir` borrow ends here.
                let again = support::reopen_on_screen(
                    len_atomic.load(Ordering::Relaxed) > 0, &cur_dir.borrow(), &dir, shown_alias.as_deref(), sel.as_deref());
                if let Some((dir, sel)) = again {
                    if let Some(a) = aw.upgrade() {
                        let live = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                        scan_hud.borrow_mut().restore(&a, live.get(*current.borrow()));
                    }
                    // R3 (1 November safety round): the rescan used to run here, on the interface thread,
                    // so a slow or stalled folder froze the window. It runs on a worker now
                    // (`support::reopen_scan`). The list on screen stays live (no "Scanning…", no
                    // first-photo stage); `apply_scan` carries what changed meanwhile and settles the
                    // order (`photo_open::settle_reopen`); a file operation's rescan first retires it.
                    // An explicit reopen superseded pending scans (begin_reload); internal reloads retire
                    // only this reopen of their own folder.
                    reopen_pending.borrow_mut().start(id, sel.clone());
                    // A failed read left a live, editable visit. Use the checked
                    // return path to reconcile its marks against the actual save
                    // target, including edits made while this worker runs.
                    let retry = (library_open::recording_allowed() && support::review_data_unresolved(&dir))
                        .then(|| crate::review_return::ReturnCheck::for_row(&folders.row(), &dir));
                    let (scan_done, scan_id, sel_status_slot) = (scan_done.clone(), scan_id.clone(), sel_status_slot.clone());
                    let start_date_read = folders.row().taken_pass.borrow().is_none();
                    let sort_lru_snap = sort_lru.borrow().clone();
                    let sort_cap = aw
                        .upgrade()
                        .map(|a| eff_resume_cap(a.get_sort_cap_custom(), a.get_sort_cap_tier()) as usize)
                        .unwrap_or(0);
                    let live_sort = folders.row().attrs.borrow().sort.clone();
                    let session_sort = root_choice.borrow().live_sort(&dir).filter(|_| sort_cap == 0);
                    let pending = resolved_open.clone();
                    let worker = std::thread::Builder::new().name("falcon-scan".into()).spawn(move || {
                        if scan_id.load(Ordering::Relaxed) != id { return; }
                        // Send a failed reopen through the same id-checked failure
                        // path as a missing target. Only the latest open can recover.
                        let failed = |e| {
                            support::publish_latest(&scan_id, &pending, id, support::ResolvedOpen {
                                id, path, requested_at, target: Err(e), identity, shown_alias, foreground, trip: None,
                            });
                        };
                        let local_warn: Mutex<Option<support::OpResult>> = Mutex::new(None); // landed scans only
                        let cancelled = || scan_id.load(Ordering::Relaxed) != id;
                        let request = scan_id.clone();
                        let first = match cloud_listing(platform, &dir, cancelled).transpose() {
                            Ok(first) => first,
                            Err(e) => return failed(e),
                        };
                        let read = |dir: &Path| finish_open(match first {
                            Some(catalogue) => catalogue,
                            None => falcon_decode::FolderCatalogue::read(dir, cancelled)?,
                        }, move || request.load(Ordering::Relaxed) != id);
                        let date_read = start_date_read.then_some(&cancelled as &dyn Fn() -> bool);
                        let order = support::ReopenSort {
                            live_sort,sort_lru:&sort_lru_snap,sort_cap,session_sort,date_read,inline_dates:false,finish_dates:false
                        };
                        let result = match retry {
                            Some(check) => support::reopen_with_review(id, dir.clone(), sel, order, check.retry_open(&dir), read),
                            None => support::reopen_scan_order(id, dir.clone(), sel, order, &local_warn, read),
                        };
                        match result {
                            Ok(done) => {
                                if support::publish_latest(&scan_id, &scan_done, id, done) {
                                    if let Some(w) = local_warn.lock().unwrap_or_else(|e| e.into_inner()).take() {
                                        *sel_status_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(w);
                                    }
                                    support::reap_stale_temps(&dir);
                                }
                            }
                            Err(e) => failed(e),
                        }
                    });
                    if let Err(e) = worker {
                        log_event(&format!("scan: couldn't start scan worker ({e}) — keeping the current folder"));
                        recover_partial();
                    }
                    return;
                }
                // NOTE: the OLD folder's flush happens in apply_scan (just before the swap), NOT here — so an
                // edit made to the old folder while this scan runs off-thread is still captured (see apply_scan).
                if let Some(a) = aw.upgrade() {
                    scan_hud.borrow_mut().remember(&a);
                    a.set_opening_wait_dir(0);
                    a.set_scanning(true);
                    a.set_path_text(tr_format!("Scanning {folder}…", folder = hud_dir(&dir)).into());
                    // v0.8.116 (D-A): the scanning overlay names a folder, not a photo — tiers absent, and
                    // cleared so no previous folder's filename survives into this string's tier choice.
                    a.set_path_mid("".into());
                    a.set_path_dir("".into());
                    // The title bar's row (ways A and B): the scan's sentence shows, as today (P8).
                    title_row::set_crumbs(&a, &[]);
                }
                let scan_done = scan_done.clone();
                let early_scan = early_scan.clone();
                let scan_id = scan_id.clone();
                let sel_status_slot = sel_status_slot.clone();
                // v0.8.49: snapshot the sort inputs on the UI thread; the worker resolves the final spec
                // once it has the target folder's json attr (from its own load_selection below).
                let sort_lru_snap = sort_lru.borrow().clone();
                let sort_cap = aw
                    .upgrade()
                    .map(|a| eff_resume_cap(a.get_sort_cap_custom(), a.get_sort_cap_tier()) as usize)
                    .unwrap_or(0);
                // Preload the visible region. Sorting, selection, Home/End, Compare and the file and
                // whole-folder actions still wait for complete discovery; this only supplies pixels.
                let early_count = aw.upgrade().map_or(21, |a| photo_open::visible_batch_len(&a));
                let worker = std::thread::Builder::new().name("falcon-scan".into()).spawn(move || {
                    let _foreground = foreground;
                    if scan_id.load(Ordering::Relaxed) != id { return; }
                    // Off the UI thread: walk the folder, pair RAW+JPG, load + apply the selection JSON.
                    // Load into a LOCAL warn slot: a corrupt selection preserve (.corrupt rename) is a safe
                    // side-effect that can happen for any scan, but the WARNING must only surface for the
                    // folder that actually LANDS — else a superseded open would toast a corruption warning for
                    // a folder the user never sees (lens self-check). Forwarded into the real slot inside the
                    // publish guard below.
                    let local_warn: Mutex<Option<support::OpResult>> = Mutex::new(None);
                    let cancelled = || scan_id.load(Ordering::Relaxed) != id;
                    let first = cloud_listing(platform, &dir, cancelled);
                    if cancelled() { return; }
                    let failed = matches!(first, Some(Err(_)));
                    let delete_asks = support::delete_asks_at_open(&dir);
                    // On a failed cloud fetch do not try paths below it. Leave review data protected
                    // and pass the listing error through to the usual unreadable-folder landing.
                    let (review_stamp, had_file, review) = if failed {
                        (None, false, (BTreeMap::new(), BTreeMap::new(), Default::default(), false,
                            support::ReviewLoad::Unresolved(support::ReviewUnreadable::ReadError)))
                    } else {
                        let review_st = review_data_state(&dir);
                        let stamp = crate::review_peek::return_stamp(&dir).ok();
                        let had_file = review_data_present(review_st, &dir);
                        // Prefer unsaved bytes from this session. One read serves every batch.
                        (stamp, had_file, support::load_selection_through_ledger(review_st, &dir, &local_warn))
                    };
                    let (sel_map, rotations, attrs, from_ledger, review_load) = review;
                    // R6 (1 November safety round): moved-out leftovers only from a review file that was read.
                    let read_review = review_load == support::ReviewLoad::Loaded;
                    // v0.8.49: sort the fresh scan (off-thread), THEN land: select_start resolves over the
                    // sorted order.
                    let (method, desc) = resolve_sort_spec(
                        attrs.sort.as_deref(),
                        &sort_lru_snap,
                        &dir.display().to_string(),
                        sort_cap,
                    );
                    let mut catalogue = first.unwrap_or_else(|| falcon_decode::FolderCatalogue::read(&dir, cancelled));
                    let mut first_published = false;
                    let mut provisional_sidecars = HashSet::new();
                    if let Some(filename) = &sel {
                        let target = dir.join(filename);
                        let early_shot = catalogue.as_mut().ok().and_then(|c| c.requested_shot(&target, || scan_id.load(Ordering::Relaxed) != id).ok().flatten())
                            .filter(|s| !s.cloud_placeholder && !s.is_unsupported());
                        if let Some(shot) = early_shot {
                            let early_shots = vec![shot];
                            let (ratings, marks) = apply_selection(&sel_map, &early_shots);
                            let extra = if read_review { selection_leftover(sel_map.clone(), &early_shots) } else { BTreeMap::new() };
                            let ahead = provisional_pictures(&early_shots, &mut provisional_sidecars);
                            let early = ScanDone { ahead, review_origin: crate::review_return::Origin::Open(review_stamp), changed_sources: HashSet::new(), stamps: None, partial: true, pending_edges: (true, true), source_order: Vec::new(), id, dir: dir.clone(), shots: early_shots,
                                ratings, marks, start: 0, land: Some(0), land_by_photo: None, extra, rotations: rotations.clone(),
                                attrs: attrs.clone(), had_file, from_ledger, identity, manifest: None, sort: (method, desc), front_page: false, scan_err: false, scan_denied: false, unlisted_target: None, review_load, taken_pass: None, delete_asks: Some(delete_asks) , reread_moves: None, member_listing: None, library: None };
                            if support::publish_latest(&scan_id, &early_scan, id, early) {
                                log_event(&format!("scan: request {id} first shot ready in {} ms", requested_at.elapsed().as_millis()));
                                // Continue metadata discovery immediately. Preview decoding is an
                                // independent foreground lane; no frame-presentation barrier here.
                                first_published = true;
                            }
                        }
                    }
                    if scan_id.load(Ordering::Relaxed) != id { return; }
                    // v1.0.6: the nearby batch must never replace the clicked photo's request before the UI
                    // has taken it, so it waits, bounded, for that hand-off: one tick, never a decode or a
                    // presented frame. Both lists can then land while the selected decode continues.
                    let first_consumed = first_published && photo_open::request_taken(
                        || early_scan.lock().unwrap_or_else(|e| e.into_inner()).is_none(),
                        || scan_id.load(Ordering::Relaxed) != id,
                        photo_open::REQUEST_HANDOFF_LIMIT,
                    );
                    if first_published && !first_consumed && scan_id.load(Ordering::Relaxed) == id {
                        log_event(&format!("scan: request {id} nearby stage skipped: first request not taken within {} ms",
                            photo_open::REQUEST_HANDOFF_LIMIT.as_millis()));
                    }
                    if first_consumed && photo_open::supports_nearby_sort(method) {
                        if let Some(filename) = &sel {
                            let nearby_at = Instant::now();
                            let cancelled = || scan_id.load(Ordering::Relaxed) != id;
                            let candidates = catalogue.as_ref().ok().and_then(|c| c.simple_candidates());
                            let paths = candidates.and_then(|c| {
                                // Clicking a RAW in a JPG+RAW pair selects the same group as its JPG.
                                let stem = Path::new(filename).file_stem()?.to_str()?;
                                let primary = c.iter().find(|candidate| candidate.name == stem)?.path.clone();
                                photo_open::nearby_window(c, &primary, method, desc, early_count)
                            });
                            if let Some(window) = paths.filter(|p| p.paths.len() > 1) {
                                let pending_edges = window.pending_edges;
                                let paths = window.paths;
                                if let Some(Ok(Some(scan))) = catalogue.as_mut().ok().map(|c| c.scan_batch(&paths, cancelled)) {
                                    let mut nearby_shots = scan.shots;
                                    sort_scanned_shots(&mut nearby_shots, method, desc, &sel_map, &scan.metadata);
                                    let start = select_start(&nearby_shots, &sel);
                                    let (ratings, marks) = apply_selection(&sel_map, &nearby_shots);
                                    let extra = if read_review { selection_leftover(sel_map.clone(), &nearby_shots) } else { BTreeMap::new() };
                                    let count = nearby_shots.len();
                                    let ahead = provisional_pictures(&nearby_shots, &mut provisional_sidecars);
                                    let nearby = ScanDone { ahead, review_origin: crate::review_return::Origin::Open(review_stamp), changed_sources: scan.changed_sources, stamps: None, partial: true, pending_edges, source_order: Vec::new(), id, dir: dir.clone(),
                                        shots: nearby_shots, ratings, marks, start, land: Some(start), land_by_photo: None, extra,
                                        rotations: rotations.clone(), attrs: attrs.clone(), had_file, from_ledger, identity, manifest: None,
                                        sort: (method, desc), front_page: false, scan_err: false, scan_denied: false, unlisted_target: None, review_load, taken_pass: None, delete_asks: Some(delete_asks) , reread_moves: None, member_listing: None, library: None };
                                    if support::publish_latest(&scan_id, &early_scan, id, nearby) {
                                        log_event(&format!("scan: request {id} nearby {count} shots ready in {} ms after first photo; headers={} ms reads={} readers={}",
                                            nearby_at.elapsed().as_millis(), scan.headers_ms, scan.header_reads, scan.readers));
                                    }
                                }
                            }
                        }
                    }
                    if scan_id.load(Ordering::Relaxed) != id { return; }
                    let manifest = if failed { None } else { read_export_manifest(&dir).map(|m| m.files) };
                    // M2: a genuine async OPEN of an unreadable folder must not read as "No photos". Capture
                    // the IO error, log it WITH the folder path, and publish an empty, scan_err-flagged
                    // ScanDone so the "Scanning…" overlay clears to the honest "Couldn't read this folder"
                    // empty-state. With unsaved marks in an unreadable folder, the guard
                    // instead shows the warning and keeps the edited list.
                    let request = scan_id.clone();
                    let scan_res = catalogue.and_then(|c| finish_open(c, move || request.load(Ordering::Relaxed) != id));
                    if scan_id.load(Ordering::Relaxed) != id { return; }
                    // Stale-temp cleanup follows publication, outside the ready path.
                    let scan_err = scan_res.is_err();
                    // 1.1.0-rc.1 (issue #11 batch, M5): a refused listing gets the Mac permission hint.
                    let scan_denied = matches!(scan_res, Err(ref e) if e.kind() == std::io::ErrorKind::PermissionDenied);
                    if let Err(ref e) = scan_res {
                        log_event(&format!("scan: couldn't read {} ({e})", dir.display()));
                    }
                    let (mut new_vec, metadata, changed_sources, front_page) = match scan_res {
                        Ok((scan, front_page)) => {
                            log_appledouble_skips(scan.appledouble, &dir);
                            support::log_scan_timing(&dir, &scan);
                            (scan.shots, scan.metadata, scan.changed_sources, front_page)
                        }
                        Err(_) => (Vec::new(), BTreeMap::new(), HashSet::new(), false),
                    };
                    if scan_id.load(Ordering::Relaxed) != id { return; }
                    let source_order = if method == SortMethod::Rating { new_vec.iter().map(|s| s.name.clone()).collect() } else { Vec::new() };
                    // Date taken: read what's unread, bounded. A folder that settled lands in the right
                    // order, and a read that outlives the wait lands in file-date order and goes along.
                    let taken_pass = (method == SortMethod::Taken && !scan_err).then(|| {
                        let input = support::PassInput { dir: dir.clone(), shots: Arc::new(new_vec.clone()), stamps: support::listing_stamps_of(&metadata), order_desc: Some(desc), write_allowed: sort_cap > 0 };
                        support::taken_before_sort(input, &|| scan_id.load(Ordering::Relaxed) != id)
                    }).flatten();
                    let sort_at = Instant::now();
                    sort_scanned_shots(&mut new_vec, method, desc, &sel_map, &metadata);
                    log_event(&format!("scan: request {id} sorted {} shots in {} ms; ready in {} ms", new_vec.len(), sort_at.elapsed().as_millis(), requested_at.elapsed().as_millis()));
                    // 1.1.0-rc.1 (issue #11 batch, O2): an opened file the scan doesn't list lands on the
                    // first photo with a notice, never silently.
                    let matched = select_match(&new_vec, &sel);
                    let start = matched.unwrap_or(0);
                    let unlisted_target = support::unlisted_target(scan_err, &sel, matched);
                    let (rv, mv) = apply_selection(&sel_map, &new_vec);
                    // On a scan error don't treat every remembered entry as a "moved-out" leftover (empty scan
                    // ⇒ all would qualify); carry no leftovers so a transient read error can't rewrite state.
                    let extra = if read_review && !scan_err { selection_leftover(sel_map, &new_vec) } else { BTreeMap::new() };
                    let cleanup_dir = dir.clone();
                    // lag8: the number-badge plan of the whole list, here rather than in the landing.
                    let ahead = support::WorkedAhead { tile_plan: Some((new_vec.len(), support::plan_from_shots(&new_vec))), ..Default::default() };
                    let stamps = (!scan_err).then(|| {
                        let mut stamps = support::listing_stamps(metadata);
                        for path in provisional_sidecars { stamps.refresh_sidecar(path); }
                        stamps
                    });
                    let done = ScanDone { ahead, review_origin: crate::review_return::Origin::Open(review_stamp), changed_sources, stamps, partial: false, pending_edges: (false, false), source_order, id, dir, shots: new_vec, ratings: rv, marks: mv, start, land: None, land_by_photo: None, extra, rotations, attrs, had_file, from_ledger, identity, manifest, sort: (method, desc), front_page, scan_err, scan_denied, unlisted_target, review_load, taken_pass, delete_asks: Some(delete_asks) , reread_moves: None, member_listing: None, library: None }; // v0.8.37 (FIX A3): a genuine async OPEN has no landing hint → the resume offer is allowed
                    // Publish ONLY if this is still the latest scan (a later open bumped scan_id) and we would
                    // not regress a newer already-pending result. Else a SLOW scan finishing AFTER a faster
                    // LATER one would overwrite the newer ScanDone — the tick then discards it (id mismatch),
                    // losing the newer folder AND latching the Scanning overlay on forever (audit RED).
                    let mut slot = scan_done.lock().unwrap_or_else(|e| e.into_inner());
                    if scan_id.load(Ordering::Relaxed) == id && slot.as_ref().is_none_or(|d| d.id <= id) {
                        *slot = Some(done);
                        if let Some(w) = local_warn.lock().unwrap_or_else(|e| e.into_inner()).take() {
                            *sel_status_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(w);
                        }
                    }
                    drop(slot);
                    if !failed && scan_id.load(Ordering::Relaxed) == id { support::reap_stale_temps(&cleanup_dir); }
                });
                if let Err(e) = worker {
                    log_event(&format!("scan: couldn't start scan worker ({e})"));
                    recover_partial();
                    if let Some(a) = aw.upgrade() {
                        let live = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                        scan_hud.borrow_mut().restore(&a, live.get(*current.borrow()));
                    }
                }
            })
        };

        // Filesystem target probing also belongs off-thread: even is_dir() can stall
        // on network/cloud storage. Every explicit open retires old scans immediately.
        let begin_open: BeginOpen = {
            let preview_priority = navigation.preview_priority.clone();
            let resolving = scans.resolving.clone();
            let front = memory.front.clone();
            let visible_signal = film.visible_signal.clone();
            let recover_partial = recover_partial.clone();
            let scan_hud = scan_hud.clone();
            let shots = shots.clone();
            let current = current.clone();
            let scan_id = scan_id.clone();
            let scan_done = scan_done.clone();
            let resolved_open = resolved_open.clone();
            let early_scan = early_scan.clone();
            let photo_presented = photo_presented.clone();
            let shown_folder = shown_folder.clone();
            let aw = app.as_weak();
            Rc::new(move |path: PathBuf, mut trip: Option<front_nav::Trip>| {
                if !mac_experiment::allows_open(&path) {
                    log_event("mac-experiment: external open ignored; this diagnostic uses its private fixture");
                    return;
                }
                preview_priority.resume_bar_pace("folder");
                if let Some(a) = aw.upgrade().filter(|a| a.get_confirm_kind() == confirm_dialog::ConfirmKind::LeaveFolder as i32) {
                    a.invoke_confirm_answer(0);
                }
                front.borrow_mut().supersede();
                library_open::close();
                if let Some(a) = aw.upgrade() { crate::roll_open::end_above(&a); } // the Library follows what opens now
                let id = support::begin_explicit_scan(&scan_id, &scan_done);
                resolving.set(Some(id));
                *early_scan.lock().unwrap_or_else(|e| e.into_inner()) = None;
                photo_presented.1.notify_all();
                visible_signal.1.notify_all();
                *resolved_open.lock().unwrap_or_else(|e| e.into_inner()) = None;
                let requested_at = Instant::now();
                // Keep the existing folder HUD intact until a target has been resolved.
                // On an invalid argv target this also preserves the empty-launch state.
                let request = scan_id.clone();
                let pending = resolved_open.clone();
                let shown = shown_folder.borrow().clone(); // R1 alias: the folder on screen, for the worker
                let foreground = crate::read_scheduler::ForegroundRead::start();
                let worker = std::thread::Builder::new().name("falcon-open".into()).spawn(move || {
                    if request.load(Ordering::Relaxed) != id { return; }
                    // A Back or Forward to a place whose folder is gone opens that folder anyway (`front_nav::open_target`).
                    let target = front_nav::open_target(&path, trip.as_mut());
                    // R1 alias (1 November safety round): the target folder's identity, and whether it
                    // is the folder on screen under another spelling. Read here, never on the interface
                    // thread; the on-screen folder is probed only when the identities already match.
                    let identity = target.as_ref().ok().and_then(|(dir, _)| support::folder_identity(dir));
                    let shown_alias = shown.alias_of(identity, support::folder_identity);
                    support::publish_latest(&request, &pending, id, support::ResolvedOpen { id, path, requested_at, target, identity, shown_alias, foreground, trip });
                });
                if let Err(e) = worker {
                    resolving.set(None);
                    log_event(&format!("scan: couldn't start target worker ({e})"));
                    recover_partial();
                    if let Some(a) = aw.upgrade() {
                        let live = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                        scan_hud.borrow_mut().restore(&a, live.get(*current.borrow()));
                    }
                }
            })
        };

        let ordinary = begin_open.clone();
        let begin_reload = Rc::new(move |path| ordinary(path, None));
        Self { apply_scan: guarded_scan, start_listing, take_out, begin_resolved, begin_reload, begin_open }
    }
}

#[cfg(test)]
pub(crate) fn wire_front(app: &MainWindow, memory: &FolderMemory, begin_open: BeginOpen) {
    wire_front_with_photo(app, memory, begin_open, &Scans::new(false), || None);
}

fn photo_at_press(shots: &Arc<Mutex<identity::LiveList>>, current: &Rc<RefCell<usize>>, nav: &navigation::State)
    -> impl Fn() -> Option<roll_open::Stay> + use<> {
    let (shots, current) = (shots.clone(), current.clone());
    let count = nav.nav_count.clone();
    move || {
        let list = shots.lock().unwrap_or_else(|e| e.into_inner());
        let at = *current.borrow();
        let id = list.index().id_at(at)?;
        // A wheel notch is only a request. The frame counts it when it actually moves.
        let stamp = count.get();
        let (photos, place, moves) = (shots.clone(), current.clone(), count.clone());
        roll_open::Stay::new(list.get(at)?, move || {
            stamp == moves.get()
                && photos.lock().unwrap_or_else(|e| e.into_inner()).index().id_at(*place.borrow()) == Some(id)
        })
    }
}

fn missing_history_photo(app: &MainWindow) {
    crate::roll_view::choice::say(app, i18n::tr("The previous photo is no longer available."));
}

pub(crate) fn wire_front_with_photo(app: &MainWindow, memory: &FolderMemory, begin_open: BeginOpen, scans: &Scans,
    photo_at_press: impl Fn() -> Option<crate::roll_open::Stay> + 'static) {
    let weak = app.as_weak();
    let folder = memory.open_folder.clone();
    let enter = begin_open.clone();
    let open_for_library = begin_open.clone();
    // A card: its folder opens the ordinary way. The page it was entered from is a place of the chain already (the
    // window's look once a tick, `front_nav::look_at_window`, with its scroll place).
    app.on_front_enter(move |path, _scroll| {
        if !weak.upgrade().is_some_and(|a| a.get_front_page_open()) { return; }
        let Some(page) = folder.borrow().clone() else { return };
        let target = PathBuf::from(path.as_str());
        if !target.is_absolute() || target == page { return; }
        enter(target, None);
    });
    // A card's "Show all in library": the card's folder opens the ordinary way (as a click on a folder in the title
    // bar's arrow menu), and the Library shows; it starts no roll on the page's own folder while that open is on its way.
    // Its "Show all in photo view" opens nothing the ordinary way and never shows the Library: the card's folder's
    // whole list is made with the Library unshown and the page stays until the photo view opens at the list's first
    // photo (`roll_open::ask_unshown`; the owner, 1 December 2026: "the new show all in photo view button still had
    // the library view flashed for a moment before landing in photo view").
    // A Back or Forward to a Library place hands its trip to the open below for the length of its press, whichever
    // way it reaches it (directly, or through "Show in library view": `wire_nav`), so a place whose folder is gone is
    // opened all the same (`front_nav::open_target`). Only an open of that very folder takes it.
    let weak = app.as_weak();
    let library_for = memory.library_for.clone();
    let open = open_for_library;
    let nav_library: Rc<RefCell<Option<front_nav::Trip>>> = Rc::default();
    let onto = std::rc::Rc::new({
        let nav_library = nav_library.clone();
        move |a: &MainWindow, target: PathBuf| {
            *library_for.borrow_mut() = Some(target.clone());
            let trip = nav_library.borrow_mut().take()
                .filter(|t| t.folder.as_deref().is_some_and(|f| crate::row_menu::same_folder(f, &target)));
            open(target, trip);
            a.invoke_toolbar_action("library".into(), 0., 0.);
        }
    });
    // A different roll root would open through the ordinary folder worker for the Library button.
    // Read its own sort with the same preference order before making its unshown roll.
    let target_photo = Rc::new({
        let remembered = memory.sort_lru.clone();
        let busy = scans.in_flight_probe();
        let scan_id = scans.scan_id.clone();
        move |a: &MainWindow, target: PathBuf, origin: Option<PathBuf>, stay: Option<roll_open::Stay>| {
            let cap = eff_resume_cap(a.get_sort_cap_custom(), a.get_sort_cap_tier()) as usize;
            // The first picture clears scanning. Its photo id survives promotion even when
            // its position changes. A fresh open of the very same file has a new scan id.
            let stay = match stay {
                Some(stay) if stay.exact_visit() => {
                    let (scan, here) = (scan_id.clone(), scan_id.load(Ordering::Relaxed));
                    let stay = stay.during_visit(move || scan.load(Ordering::Relaxed) == here);
                    if busy(a) || a.get_opening_photo() {
                        roll_open::after_discovery(target, origin, stay, remembered.borrow().clone(), cap, a.get_library_mounted());
                        return;
                    }
                    Some(stay)
                }
                other => other,
            };
            crate::roll_open::ask_target(target, origin, stay, remembered.borrow().clone(), cap, a.get_library_mounted());
        }
    });
    let photo_at_press = Rc::new(photo_at_press);
    let open_folder = begin_open.clone();
    wire_nav(app, memory, begin_open, onto.clone(), nav_library, {
        let (target_photo, photo_at_press) = (target_photo.clone(), photo_at_press.clone());
        let (folder, front) = (memory.open_folder.clone(), memory.front.clone());
        move |a, root, photo| {
            let (landed, trip) = front_nav::State::defer_combined(&front, &root, a.get_library_mounted());
            let current = if a.get_library_mounted() || a.get_front_page_open() { None } else { photo_at_press() };
            let (open, folder_if_missing, weak) = (open_folder.clone(), root.clone(), a.as_weak());
            let stay = roll_open::Stay::history(photo, current, a.get_front_page_open(), landed, move || {
                let Some(a) = weak.upgrade() else { return };
                open(folder_if_missing, Some(trip));
                missing_history_photo(&a);
            });
            if !a.get_library_mounted() { roll_open::end_above(a); }
            target_photo(a, root, folder.borrow().clone(), Some(stay));
        }
    });
    let card = std::rc::Rc::new({
        let target_photo = target_photo.clone();
        let (onto, folder) = (onto.clone(), memory.open_folder.clone());
        move |path: slint::SharedString, photo: bool| {
            let Some(a) = weak.upgrade().filter(|a| a.get_front_page_open()) else { return };
            let target = PathBuf::from(path.as_str());
            if !target.is_absolute() { return; }
            if photo { target_photo(&a, target, folder.borrow().clone(), None); } else { onto(&a, target); }
        }
    });
    app.on_front_library({ let card = card.clone(); move |path| card(path, false) });
    app.on_front_photo(move |path| card(path, true));
    // The pair on the open folder (the front page's heading, the Folders panel's open row). "Show all in library": the
    // Library on it, where it is not what shows. While the photo view shows a list the Library opened, the Library
    // still stands on that list's folder (a whole year, say) and the open folder is the photo's own: the buttons are
    // the open folder's, so it is opened the ordinary way first, as a card's folder is. "Show all in photo view": the
    // open folder's whole list, made with the Library unshown where it is not what shows (`roll_open::ask_unshown`),
    // else by the Library that shows (`roll_open::ask_first`), and its first photo opened. Pressed over the photo view
    // while the Library stands on a folder above the open one (`roll_open::show_above`), either button is about the
    // open folder: that Library ends first, so "Show all in library" shows the open folder's at the photo shown.
    let weak = app.as_weak();
    let folder = memory.open_folder.clone();
    let onto_menu = onto.clone();
    let menu_photo = target_photo.clone();
    let pair = std::rc::Rc::new(move |photo: bool, stay| {
        let Some(a) = weak.upgrade() else { return };
        if a.get_library_mounted() {
            // The Library shows the folder already: its own button returns it to the folder's top (the owner, 1
            // December 2026: "a click on it simply returns to the beginning of the folder in the library view (reset
            // to top)"), using the same placement as a heading jump.
            if photo { crate::roll_open::ask_first(None); } else { a.invoke_roll_seek_top(); }
            return;
        }
        crate::roll_open::end_above(&a);
        let open = folder.borrow().clone();
        let elsewhere = open.as_ref().filter(|open| {
            if !crate::library_open::library_installed() { return false; }
            // A repeated press can arrive while the roll is walking the new folder. The
            // installed list still owns the current sort until the replacement lands.
            if let Some(root) = roll_open::installed_root() { return !crate::row_menu::same_folder(&root, open); }
            roll_open::library_at().is_some_and(|at| !crate::row_menu::same_folder(&at, open))
        });
        if photo {
            if let Some(target) = elsewhere {
                target_photo(&a, target.clone(), open.clone(), stay);
            } else if let Some(open) = open {
                crate::roll_open::ask_unshown(open.clone(), Some(open), stay);
            }
            return;
        }
        match elsewhere {
            Some(open) => onto(&a, open.clone()),
            None => a.invoke_toolbar_action("library".into(), 0., 0.),
        }
    });
    app.on_show_all_in_photo_view({ let pair = pair.clone(); move || pair(true, None) });
    app.on_show_all_in_library({ let pair = pair.clone(); move || pair(false, None) });
    // A parent name and the menu share the list change. Only the name requires an exact
    // landing. The menu and the active name's double click can fall back to the first photo.
    let weak = app.as_weak();
    let folder = memory.open_folder.clone();
    let title_photo = Rc::new({
        let pair = pair.clone();
        move |path: slint::SharedString, by_name: bool| {
            let Some(a) = weak.upgrade() else { return };
            let target = PathBuf::from(path.as_str());
            if !target.is_absolute() { return; }
            let open = folder.borrow().clone();
            let same = |p: &Path| crate::row_menu::same_folder(p, &target);
            if a.get_library_mounted() {
                if crate::title_row::live_folder(&a).as_deref().is_some_and(same) {
                    pair(true, None);
                } else {
                    // Leave this Library in place until the other list's first photo lands.
                    menu_photo(&a, target, open, None);
                }
                return;
            }
            // On a narrow bar the active folder can itself be in "…". Keep its ordinary open.
            if by_name && crate::title_row::live_folder(&a).as_deref().is_some_and(same) {
                a.invoke_title_crumb(0, path);
                return;
            }
            let stay = if by_name {
                let Some(stay) = photo_at_press() else { return };
                Some(stay.requiring_match())
            } else if a.get_front_page_open() { None } else { photo_at_press() };
            if stay.is_some() && roll_open::already_connected(&target) { return; }
            if open.as_deref().is_some_and(same) {
                pair(true, stay);
            } else {
                roll_open::end_above(&a);
                menu_photo(&a, target, open, stay);
            }
        }
    });
    app.on_title_ancestor({ let title_photo = title_photo.clone(); move |path| title_photo(path, true) });
    app.on_row_menu_photo(move |path| title_photo(path, false));
    // "Show in library view" in a title bar folder menu: the Library on THE MENU'S FOLDER (the owner, 2 December 2026:
    // the rows act on "the folder where the menu is opened from"). The open folder's own menu: the Folders panel's open
    // row's "Show all in library" (the Library button's own action, so the Library stands at the photo shown). The
    // folder whose photos the Library already holds as the photo view's list (a list it opened on a folder above the
    // photo's): the Library button, which shows that roll at the photo shown. A folder above the open one while the
    // photo view holds an ordinary list (the owner, 2 December 2026, way B: "at the photo you were looking at"): the
    // Library shows it and nothing is opened, so the photo view keeps its folder, list and photo
    // (`roll_open::show_above`), and its roll stands at the photo shown. Any other folder (in the Library, or above the
    // folder of a list the Library opened): opened the ordinary way and the Library shown on it, as a front page card's
    // "Show all in library", from its top. The row is greyed for the folder the Library shows already.
    let weak = app.as_weak();
    let folder = memory.open_folder.clone();
    let remembered = memory.sort_lru.clone();
    let onto = onto_menu;
    app.on_row_menu_library(move |path| {
        let Some(a) = weak.upgrade() else { return };
        let target = PathBuf::from(path.as_str());
        if !target.is_absolute() { return; }
        let same = |p: &Path| crate::row_menu::same_folder(p, &target);
        let library = crate::roll_open::library_at();
        let open = folder.borrow().clone();
        if a.get_library_mounted() {
            if !library.as_deref().is_some_and(same) { onto(&a, target); }
        } else if open.as_deref().is_some_and(same) {
            pair(false, None);
        } else if crate::library_open::library_installed() {
            if library.as_deref().is_some_and(same) { a.invoke_toolbar_action("library".into(), 0., 0.); } else { onto(&a, target); }
        } else if let Some(open) = open {
            let cap = eff_resume_cap(a.get_sort_cap_custom(), a.get_sort_cap_tier()) as usize;
            crate::roll_open::show_above(&a, target, open, remembered.borrow().clone(), cap);
            a.invoke_toolbar_action("library".into(), 0., 0.);
        } else {
            onto(&a, target);
        }
    });
    let weak = app.as_weak();
    app.on_front_show_all(move || {
        if let Some(a) = weak.upgrade().filter(|a| a.get_front_page_open()) {
            a.invoke_toolbar_action("library".into(), 0., 0.);
        }
    });
}

/// THE TITLE BAR'S BACK AND FORWARD (`front_nav`): the place before or after the shown one, reached by the plainest
/// way, AS IT WAS LEFT (its photo, a front page's scroll place, a Library's Folder | Timeline and level). The same
/// folder's Library, where the switch shows that folder's (`roll_open::switch_library`): the title bar's own way between
/// the views (the switch's Library half), and the Library's Folder | Timeline switch and its levels as the bottom bar
/// picks them; where the switch would show the Library on a folder above it (`roll_open::show_above`), as the Library on
/// another folder below (its own "Show in library view", which ends the Library above). From the Library to the photo side: the switch's Photo
/// half when what lies under the Library IS that place (`Place::shown_by`; a front page is put back at its scroll
/// place); else, as from anywhere, the place opened: a front page's folder with the scroll place to put the kept page
/// back at, a single-folder photo the ordinary way, or the combined list at its saved file. From the Library the
/// photo view is shown only when the open lands. The Library on another folder: while a photo shows and that folder holds it (the
/// open folder is that folder or inside it), as "Show in library view" in that folder's title bar menu
/// (`row_menu_library`), so the Library stands at the photo shown (the owner's rule of 17 November 2026: a photo on
/// screen is the person's place); else that folder opened and the Library shown on it from its top, as a card's "Show
/// all in library" (the chain keeps no place inside a Library). Its Folder | Timeline and level go with it to the roll
/// that starts there (`roll_view::ask_cut_for`: the roll left ends in Folder). Every open carries the place's folder
/// (`Trip::folder`; a Library place's reaches the open through `onto`, for the length of the press, on either way): a
/// place whose folder is gone is opened all the same (`front_nav::open_target`) and shows what Falcon shows for a
/// folder it cannot read (the photo side: the empty view "Couldn't read this folder"; the Library: the outline folder
/// with an x and the same words, `roll_view::root_unreadable`); the next Back goes on from it.
fn wire_nav(app: &MainWindow, memory: &FolderMemory, begin_open: BeginOpen, onto: Onto,
    nav_library: Rc<RefCell<Option<front_nav::Trip>>>, combined: impl Fn(&MainWindow, PathBuf, PathBuf) + 'static) {
    use front_nav::View;
    let weak = app.as_weak();
    let front = memory.front.clone();
    let open_folder = memory.open_folder.clone();
    let go = Rc::new(move |forward: bool| {
        let Some(a) = weak.upgrade() else { return };
        let here = front.borrow().history.here().map(|p| p.folder.clone());
        let Some(to) = front.borrow_mut().history.go(forward) else { return };
        roll_open::end_first();
        a.invoke_photo_preview_pace_reset();
        let mounted = a.get_library_mounted();
        // The same folder's Library, and the switch shows that folder's (not the Library on a folder above it).
        let shows = crate::roll_open::switch_library(open_folder.borrow().as_deref());
        let same = here.as_deref() == Some(to.folder.as_path())
            && (shows.as_deref().is_some_and(|f| crate::row_menu::same_folder(f, &to.folder))
                || front.borrow().empty_folder() == Some(&to.folder));
        // The place's folder goes with the open: gone, it is still opened (`front_nav::open_target`).
        let place = to.folder.clone();
        let trip = |restore: Option<f32>| Some(front_nav::Trip { restore, photo_view: mounted, folder: Some(place.clone()), ..Default::default() });
        match to.view {
            View::Library { timeline, level } if same => {
                if !mounted { a.invoke_toolbar_action("library".into(), 0., 0.); }
                if a.get_roll_timeline() != timeline { a.invoke_roll_pick_timeline(timeline); }
                if timeline && a.get_roll_timeline_level() != level { a.invoke_roll_pick_level(level); }
            }
            View::Library { timeline, level } => {
                let holds_photo = !mounted && !a.get_front_page_open() && open_folder.borrow().as_deref()
                    .is_some_and(|open| open.ancestors().any(|p| crate::row_menu::same_folder(p, &to.folder)));
                // The place's trip, for an open of its folder on either way (`onto`); never the photo view after it.
                *nav_library.borrow_mut() = Some(front_nav::Trip { folder: Some(place.clone()), ..Default::default() });
                if holds_photo {
                    a.invoke_row_menu_library(to.folder.to_string_lossy().as_ref().into());
                } else {
                    onto(&a, to.folder.clone());
                }
                nav_library.borrow_mut().take(); // a way that opened nothing leaves no trip for a later open
                crate::roll_view::ask_cut_for(to.folder, timeline, level);
            }
            View::Front | View::Photo | View::Combined if mounted && front.borrow().shows_under(&to) => {
                if to.view == View::Front { front.borrow_mut().restore_shown(to.scroll); }
                a.invoke_toolbar_action("photo-view".into(), 0., 0.);
            }
            View::Front => begin_open(to.folder, trip(Some(to.scroll))),
            View::Combined => {
                if let Some(photo) = to.photo { combined(&a, to.folder, photo); }
            }
            View::Photo => begin_open(to.photo.unwrap_or(to.folder), trip(None)),
        }
    });
    app.on_nav_back({ let go = go.clone(); move || go(false) });
    app.on_nav_forward(move || go(true));
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    folder_edges::wire(app, shared);
    pinned_folders::screen::wire(app, &shared.pinned, shared.folder_opening.actions.begin_reload.clone());
    wire_front_with_photo(app, &shared.folder_opening.memory, shared.folder_opening.actions.begin_open.clone(),
        &shared.folder_opening.scans, photo_at_press(&shared.photos.shots, &shared.photos.current, &shared.navigation));
    let state = &shared.folder_opening;
    let cur_dir = &state.memory.cur_dir;
    let shots = &shared.photos.shots;
    let sort_lru = &state.memory.sort_lru;
    let sort_last_used = &state.memory.sort_last_used;
    let folders = &shared.photos.folders;
    let sort_reload_req = &state.scans.sort_reload_req;
    let applying_rotations = &shared.rotation.applying_rotations;
    let reopen_pending = &state.scans.reopen_pending;
    let scan_id = &state.scans.scan_id;
    let scan_done = &state.scans.scan_done;
    let reread = &state.rereads.reread;
    let roll = &shared.library.roll;
    let current = &shared.photos.current;

    // ── v0.8.49: the position-chip SORT menu picks ──────────────────────────────────────────────
    // A pick re-sorts without listing the folder (lag8): the tick orders the list on screen from what
    // memory holds (`order_again` → `resort`, on a worker) and lands the order through the one landing,
    // `apply_scan`, by photo: the photo on screen when it lands stays selected — only its position number
    // changes and the view follows it, keeping zoom and Compare (`RescanCarry::keep_view`). A Library
    // member, or a list with no whole listing behind it, is listed on the reread's thread instead. Persistence: the
    // GLOBAL last-used spec always updates (an explicit pick is the one writer); the per-folder
    // memory routes json-attr vs capped MRU (owner rule 3). Date taken reads its folder's capture dates
    // OFF-thread first (`support::TakenPass`): the order and that memory change once, when the read ends.
    {
        let awz = app.as_weak();
        let cur_dir_sp = cur_dir.clone();
        let shots_sp = shots.clone();
        let sort_lru_sp = sort_lru.clone();
        let sort_last_sp = sort_last_used.clone();
        let folders_sp = folders.clone();
        let sort_rl = sort_reload_req.clone();
        let applying_sp = applying_rotations.clone(); // fix round 1: no re-sort while Apply rotations runs
        let (reopen_pending_sp, scan_id_sp, scan_done_sp) = (reopen_pending.clone(), scan_id.clone(), scan_done.clone());
        let root_choice = reread.clone();
        let sort_roll = roll.clone();
        let sort_current = current.clone();
        let apply_pick = Rc::new(move |method: SortMethod, desc: bool| {
            let Some(a) = awz.upgrade() else { return };
            a.set_sort_open(false);
            // Fix round 1 (1 November, F13-apply-4): the authoritative atomic, not the greyed rows'
            // property (a tick behind). Both sort callbacks and the Mac menu bar's Sort rows land here.
            if applying_sp.load(Ordering::SeqCst) {
                return;
            }
            if method.as_i32() == a.get_shown_sort_method() && desc == a.get_shown_sort_desc() {
                // The Library's folder order picked as the menu already reads (the Mac's Sort menu lets its ticked row
                // be picked): still the person's pick, so a higher folder's order that is being read does not replace
                // it (`roll_open::sort_picked`).
                if !a.get_ordinary_sort_enabled() && !a.get_date_sort_only() { crate::roll_open::sort_picked(); }
                return;
            }
            if !a.get_ordinary_sort_enabled() {
                let id = a.get_library_list().then(|| shots_sp.lock().unwrap_or_else(|e| e.into_inner())
                    .index().id_at(*sort_current.borrow())).flatten();
                counter_order::sort_library(&a, &mut sort_roll.borrow_mut(), id, (method, desc));
                if a.get_date_sort_only() {
                    a.set_roll_timeline_sort_method(method.as_i32());
                    a.set_roll_timeline_sort_desc(desc);
                    return;
                }
                crate::roll_open::sort_picked(); // a folder order still being read does not replace this pick
                a.set_roll_folder_sort_method(method.as_i32());
                a.set_roll_folder_sort_desc(desc);
                let root = sort_roll.borrow().folder().map(|p| p.to_path_buf())
                    .or_else(|| library_open::session().and_then(|s| s.borrow().root()).map(|p| (*p).clone()));
                let Some(root) = root else { return };
                let spec = encode_sort_spec(method, desc);
                *sort_last_sp.borrow_mut() = spec.clone();
                let cap = eff_resume_cap(a.get_sort_cap_custom(), a.get_sort_cap_tier()) as usize;
                counter_order::remember_root(&root, spec, cap, a.get_roll_root_has_journal(),
                    &folders_sp, &mut sort_lru_sp.borrow_mut(), support::enqueue_review_data);
                if !a.get_library_list() && root == Path::new(cur_dir_sp.borrow().as_str()) {
                    // A pending ordinary pick for this same root has been superseded.
                    *folders_sp.row().taken_pass.borrow_mut() = None;
                    sort_rl.lock().unwrap_or_else(|e|e.into_inner()).take_if(|dir|dir == &root);
                    a.set_sort_method(method.as_i32());
                    a.set_sort_desc(desc);
                    root_choice.borrow_mut().choose_root_sort(root,(method,desc),true);
                }
                return;
            }
            // The photo view's own pick is the roll's order too, but not while the Library stands on a folder above the
            // open one (`roll_open::show_above`: the roll has that folder's own order; the pick is given to the roll
            // when that ends, `roll_open::end_above`).
            if !crate::roll_open::above(Path::new(cur_dir_sp.borrow().as_str())) {
                a.set_roll_folder_sort_method(method.as_i32());
                a.set_roll_folder_sort_desc(desc);
            }
            if method.as_i32() == a.get_sort_method() && desc == a.get_sort_desc() {
                return; // picked the already-active spec — nothing to re-sort
            }
            a.set_sort_method(method.as_i32());
            a.set_sort_desc(desc);
            let spec = encode_sort_spec(method, desc);
            *sort_last_sp.borrow_mut() = spec.clone(); // the global last-PICKED spec
            let dir = cur_dir_sp.borrow().clone();
            if dir.is_empty() {
                return; // empty state: the pick still primes the global default for the next open
            }
            let cap = eff_resume_cap(a.get_sort_cap_custom(), a.get_sort_cap_tier()) as usize;
            let snap = shots_sp.lock().unwrap_or_else(|e| e.into_inner()).clone();
            // A Date taken pick is remembered at its landing, so a reread during the read uses the old
            // order and closing Falcon leaves the old order for next time.
            if method != SortMethod::Taken || snap.is_empty() {
                support::remember_sort(cap, folders_sp.row().had_file.get(), &mut folders_sp.row().attrs.borrow_mut(), &mut sort_lru_sp.borrow_mut(), &dir, spec);
            }
            if snap.is_empty() {
                return;
            }
            let dir_pb = PathBuf::from(&dir);
            if method != SortMethod::Taken {
                root_choice.borrow_mut().choose_root_sort(dir_pb.clone(),(method,desc),false);
            } else {
                root_choice.borrow_mut().supersede_deferred_sort();
            }
            if method == SortMethod::Taken {
                support::cancel_date_cache_removal(&dir_pb); // the person came back within the 20 seconds
                // This reread lands seconds from now, so a reopen still scanning would land before it,
                // an older listing that puts the menu back on the old sort (known issue O1). Retire it
                // now, as `order_again` does.
                if reopen_pending_sp.borrow_mut().superseded_by_rescan(scan_id_sp.load(Ordering::Relaxed)) {
                    support::begin_explicit_scan(&scan_id_sp, &scan_done_sp);
                }
                // What the person chose changes once: the read runs off-thread, the menu already shows
                // the pick, and the tick lands it when the read ends. A warm pick ends at once. A
                // direction flip during a read only updates the pick, with no landing of its own.
                let row = folders_sp.row();
                let mut slot = row.taken_pass.borrow_mut();
                if let Some(active) = slot.as_mut() {
                    active.pick = Some(desc);
                    return;
                }
                let stamps = row.listing_stamps.borrow().clone().unwrap_or_default();
                let handle = support::TakenPass::start(support::PassInput { dir: dir_pb, shots: snap, stamps, order_desc: None, write_allowed: cap > 0 });
                *slot = Some(support::ActivePass::picked(handle, desc));
            } else {
                if support::date_cache_removal_wanted(method, desc) {
                    support::schedule_date_cache_removal(&dir_pb);
                }
                *folders_sp.row().taken_pass.borrow_mut() = None; // another sort stops the read; what it read stays
                *sort_rl.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir_pb);
            }
        });
        counter_order::wire_sort(app, apply_pick);
    }

    // Open-folder picker (title-bar button + empty-state button). G7: the native dialog runs on a
    // worker thread and the chosen path comes back via `pick_tx`; the tick calls begin_reload. The
    // window stays live while the dialog is open.
    {
        let shared = shared.clone();
        app.on_open_folder(move || {
            let tx = &shared.folder_opening.picker.pick_tx;
            let busy = &shared.folder_opening.picker.picker_busy;
            let cur_dir = &shared.folder_opening.memory.cur_dir;
            // Accept a single photo OR a whole folder from one button: pick an image and begin_reload
            // (in the tick, via resolve_existing_target) opens its folder and selects it; to open a folder, pick
            // any image inside it. (rfd has no single "file-or-folder" dialog, so a filtered file picker
            // — which still lets you navigate into any folder — is the one-button way to accept both.)
            // The filter USES the falcon-decode ext constants directly (RAW_EXTS / JPEG / PNG / TIFF /
            // HEIC / WebP + the surfaced-but-undecodable set); "All files" is the escape hatch for
            // anything not listed. Order: the broad "All photos" default first, then per-family, then
            // All files. (v0.8.64, C1 audit ORANGE fix: RAW_EXTS used to be a hand-mirrored copy in
            // support.rs that silently went stale — it's now a re-export, so this filter and
            // falcon-decode's decode dispatch can never drift apart again.)
            if busy.get() {
                return; // a picker is already open
            }
            busy.set(true);
            let tx = tx.clone();
            let start = cur_dir.borrow().clone();
            std::thread::spawn(move || {
                // RAW_EXTS is process_life.rs's re-export of falcon_decode::RAW_EXTS (also drives the W1
                // association families) — one list, not a hand-mirrored copy.
                // v0.8.56 (audit YELLOW 2): "apng" joins the finished set + the PNG-family filter (it
                // decodes via the png crate's default frame since v0.8.55, but the picker omitted it).
                // jxl/gif/bmp DECODE since v0.8.55 too — kept in the second list (they were already in
                // "All photos" through it); only avif/tga remain truly undecodable there.
                const FIN_EXTS: &[&str] =
                    &["jpg", "jpeg", "png", "apng", "tif", "tiff", "heic", "heif", "webp"];
                const OTHER_IMG_EXTS: &[&str] = &["avif", "jxl", "gif", "bmp", "tga"];
                let all_photos: Vec<&str> =
                    FIN_EXTS.iter().chain(RAW_EXTS).chain(OTHER_IMG_EXTS).copied().collect();
                // Language packs (round 2): the title and the worded filter names are marked; the
                // format names ("JPEG", "RAW", "PNG / TIFF / HEIC / WebP") stay as they are.
                let mut dlg = rfd::FileDialog::new()
                    .set_title(i18n::tr("Open a photo (or any photo in a folder)"))
                    .add_filter(i18n::tr("All photos"), &all_photos)
                    .add_filter("JPEG", &["jpg", "jpeg"])
                    .add_filter("RAW", RAW_EXTS)
                    .add_filter(
                        "PNG / TIFF / HEIC / WebP",
                        &["png", "apng", "tif", "tiff", "heic", "heif", "webp"],
                    )
                    .add_filter(i18n::tr("All files"), &["*"]);
                if !start.is_empty() {
                    dlg = dlg.set_directory(&start);
                }
                let _ = tx.send((PickKind::OpenFolder, dlg.pick_file()));
            });
        });
    }

    // The Folders panel's "Open folder…" — a TRUE folder
    // picker. rfd 0.15.4 has no combined file-or-folder dialog (its Windows backend sets
    // FOS_PICKFOLDERS exclusively for folder mode — IFileDialog can't mix it with file picking), so
    // the panel offers the two honest paths ("Open folder…", "Open image…") instead of a file picker
    // pretending to be both. The picked folder rides the
    // SAME channel + choke points as a picked file: PickKind::OpenFolder → begin_reload →
    // resolve_existing_target, which maps a directory to (itself, no selection) — the drag-drop folder path.
    // The start screen shares this dialog and busy latch. Its result saves a pin.
    {
        let shared = shared.clone();
        let pick_folder = Rc::new(move |kind| {
            let tx = &shared.folder_opening.picker.pick_tx;
            let busy = &shared.folder_opening.picker.picker_busy;
            let cur_dir = &shared.folder_opening.memory.cur_dir;
            if busy.get() {
                return; // a picker is already open
            }
            busy.set(true);
            let tx = tx.clone();
            let start = cur_dir.borrow().clone();
            std::thread::spawn(move || {
                let title = match kind {
                    PickKind::PinFolder => i18n::tr("Pin this folder to start screen"),
                    _ => i18n::tr("Open a folder of photos"),
                };
                let mut dlg = rfd::FileDialog::new().set_title(title);
                if !start.is_empty() {
                    dlg = dlg.set_directory(&start);
                }
                let _ = tx.send((kind, dlg.pick_folder()));
            });
        });
        let open = pick_folder.clone();
        app.on_open_folder_direct(move || open(PickKind::OpenFolder));
        app.on_pick_folder_to_pin(move || pick_folder(PickKind::PinFolder));
    }
    {
        // v0.8.11 (F3 / #16): typed resume-position cap (the CustomSeg's Custom slot). Clamp 0..500;
        // typing 0 = OFF (land on the "0" preset + clear existing marks — the natural reset gesture,
        // mirroring the watermark custom setters). Then re-trim the in-memory LRU to the new cap so
        // "clear existing" + "suppress the resume prompt" take effect at once (persist rides the ~1 s
        // periodic save via build_settings' resume_cap_* + last_viewed).
        let awz = app.as_weak();
        let shared = shared.clone();
        app.on_set_resume_cap_custom(move |t| {
            let vlru = &shared.folder_opening.memory.viewed_lru;
            if let (Ok(v), Some(a)) = (t.trim().parse::<f32>(), awz.upgrade()) {
                if !v.is_finite() {
                    return;
                }
                let v = (v.round() as i32).clamp(0, 500);
                if v == 0 {
                    a.set_resume_cap_tier(0); // the "0" (Off) preset
                    a.set_resume_cap_custom(0);
                } else {
                    a.set_resume_cap_custom(v);
                }
                let cap = eff_resume_cap(a.get_resume_cap_custom(), a.get_resume_cap_tier()) as usize;
                trim_resume_lru(&mut vlru.borrow_mut(), cap);
            }
        });
    }
    {
        // v0.8.11 (F3 / #16): a resume-cap PRESET pick (0 / 3 / 10) — the CustomSeg already set the
        // tier + cleared custom in Slint; reconcile the in-memory LRU to the new cap (picking 0 clears).
        let awz = app.as_weak();
        let shared = shared.clone();
        app.on_resume_cap_changed(move || {
            let vlru = &shared.folder_opening.memory.viewed_lru;
            if let Some(a) = awz.upgrade() {
                let cap = eff_resume_cap(a.get_resume_cap_custom(), a.get_resume_cap_tier()) as usize;
                trim_resume_lru(&mut vlru.borrow_mut(), cap);
            }
        });
    }
    {
        // v0.8.49: typed sort-memory cap (the CustomSeg's Custom slot) — mirrors set_resume_cap_custom
        // exactly: clamp 0..500, typing 0 lands on the "0" preset + clears the MRU, then re-trim so
        // "clear existing" + "stop remembering" take effect at once (persist rides the periodic save).
        let awz = app.as_weak();
        let shared = shared.clone();
        app.on_set_sort_cap_custom(move |t| {
            let slru = &shared.folder_opening.memory.sort_lru;
            if let (Ok(v), Some(a)) = (t.trim().parse::<f32>(), awz.upgrade()) {
                if !v.is_finite() {
                    return;
                }
                let v = (v.round() as i32).clamp(0, 500);
                if v == 0 {
                    a.set_sort_cap_tier(0); // the "0" (Off) preset
                    a.set_sort_cap_custom(0);
                } else {
                    a.set_sort_cap_custom(v);
                }
                let cap = eff_resume_cap(a.get_sort_cap_custom(), a.get_sort_cap_tier()) as usize;
                trim_resume_lru(&mut slru.borrow_mut(), cap);
            }
        });
    }
    {
        // v0.8.49: a sort-cap PRESET pick (0 / 3 / 10) — reconcile the sort MRU to the new cap
        // (picking 0 clears; json-resident attrs are untouched — they live with the folder).
        let awz = app.as_weak();
        let shared = shared.clone();
        app.on_sort_cap_changed(move || {
            let slru = &shared.folder_opening.memory.sort_lru;
            if let Some(a) = awz.upgrade() {
                let cap = eff_resume_cap(a.get_sort_cap_custom(), a.get_sort_cap_tier()) as usize;
                trim_resume_lru(&mut slru.borrow_mut(), cap);
            }
        });
    }
}

pub(crate) enum Step<'a> {
    QueueRequest,
    AskOnReturn,
    AcceptReread {
        now: Instant,
        generation: &'a AtomicU64,
        working_said: &'a RefCell<Option<(u64, String)>>,
        landing_holds: &'a dyn Fn(bool) -> support::LandingHolds,
    },
    SortAndList {
        now: Instant,
        generation: &'a AtomicU64,
        landing_holds: &'a dyn Fn(bool) -> support::LandingHolds,
    },
    ScanResults { landing_holds: &'a dyn Fn(bool) -> support::LandingHolds },
    PickerResults,
    #[cfg(target_os = "macos")]
    MacOpenDocuments,
    CheckedKind,
    ResumeRecord { current: usize, stopped: bool, shots: &'a [Shot] },
}

pub(crate) fn frame(frame: &Frame<'_>, step: Step<'_>) {
    match step {
        Step::QueueRequest => queue_request(frame),
        Step::AskOnReturn => queue_return_refresh(frame),
        Step::AcceptReread { now, generation, working_said, landing_holds } =>
            accept_reread(frame, now, generation, working_said, landing_holds),
        Step::SortAndList { now, generation, landing_holds } =>
            sort_and_list(frame, now, generation, landing_holds),
        Step::ScanResults { landing_holds } => scan_results(frame, landing_holds),
        Step::PickerResults => picker_results(frame),
        #[cfg(target_os = "macos")]
        Step::MacOpenDocuments => mac_open_documents(frame),
        Step::CheckedKind => checked_kind(frame),
        Step::ResumeRecord { current, stopped, shots } => resume_record(frame, current, stopped, shots),
    }
}

// Keep the timer bodies verbatim under aliases for the same cells.
pub(crate) fn landing_holds(
    frame: &Frame<'_>, now: Instant, reload_pending: bool, applying_rotations_t: &AtomicBool,
) -> support::LandingHolds {
    let app = frame.app;
    let transfers_t = &frame.shared.transfers;
    let file_queue_t = &frame.shared.transfers.queue;
    let film_dragging_t = &frame.shared.filmstrip.film_dragging;
    let scrubbing_t = &frame.shared.navigation.scrubbing;
    let film_follow_t = &frame.shared.filmstrip.film_follow;
    let free_scroll_at_t = &frame.shared.filmstrip.free_scroll_at;
    let reopen_pending_t = &frame.shared.folder_opening.scans.reopen_pending;

    // The window's own holds (its open menus and dialogs, a scan, a photo opening): the struct's base below. Read
    // first, as its own statement, so the timer body's `&app` keeps its allowance on this one line; the reads are
    // property getters and nothing below writes the window, so the order changes no value.
    let from_window = support::LandingHolds::from_window(app);
    // What a landing that arrives on its own waits for, because it would close or end it. A person's
    // own act (a take-out, a pick) doesn't wait. No timeout, because nothing is lost by waiting.
    support::LandingHolds {
        position_op: transfers_t.holding_position() || !file_queue_t.quiet(),
        reload_pending,
        applying_rotations: applying_rotations_t.load(Ordering::SeqCst),
        film_dragging: film_dragging_t.get(),
        scrubbing: *scrubbing_t.borrow(),
        scrolled_lately: support::scrolled_lately(film_follow_t.get(), app.get_grid_open(), free_scroll_at_t.get().map(|at| now.saturating_duration_since(at))),
        reopen_pending: reopen_pending_t.borrow().holds_landing(now),
        ..from_window
    }
}

fn queue_request(frame: &Frame<'_>) {
    let reload_req_t = &frame.shared.transfers.reload_req;
    let reread_t = &frame.shared.folder_opening.rereads.reread;

    // A Move's worker posts the folder here, when it has finished.
    if let Some(p) = reload_req_t.try_lock().ok().and_then(|mut g| g.take()) {
        // R44: the worker posts its pairs before this request, so a request seen here always finds them.
        transfers::frame(frame, transfers::Step::FoldMove);
        reread_t.borrow_mut().want(p, true);
    }
}

fn queue_return_refresh(frame: &Frame<'_>) {
    let in_front_t = &frame.shared.folder_opening.local.in_front;
    let last_scanned_t = &frame.shared.folder_opening.memory.last_scanned_dir;
    let reread_t = &frame.shared.folder_opening.rereads.reread;

    // The refresh on coming back (11 November 2026): Falcon has just become the active program, so another
    // program may have saved a photo beside the one on screen, or over it. It asks for a reread of the folder on
    // screen, and the reread does the rest: the holds below, the out-of-date checks, landing by photo with the
    // view kept. Ahead of the acceptance, so a listing out there now is older than the ask and lists again.
    let active = background_memory::falcon_is_active();
    library_bridge::check_review_counts(frame, in_front_t, active);
    file_queue::ask_on_return(in_front_t, active, last_scanned_t.borrow().dir(), reread_t);
}

/// A successful reread can establish a departure only for the folder it actually listed.
fn compared_departures(done: &ScanDone, live: &identity::LiveList, pair: Option<[usize; 2]>) -> Vec<identity::ShotId> {
    let (Some(own_moves), Some([a, b]), Some(stamps)) = (&done.reread_moves, pair, &done.stamps) else { return Vec::new() };
    fn files(shot: &Shot) -> impl Iterator<Item = &PathBuf> {
        shot.jpg.iter().chain(&shot.raw)
    }
    [Some(a), (a != b).then_some(b)].into_iter().flatten().filter_map(|slot| {
        let shot = live.get(slot)?;
        if !files(shot).any(|path| path.parent() == Some(done.dir.as_path()))
            || files(shot).any(|path| stamps.contains_key(path))
            || files(shot).all(|path| own_moves.contains(path))
        {
            return None;
        }
        // A listed file can lack a stamp. A surviving file of a pair also keeps the photo alive.
        if done.shots.iter().any(|listed| files(listed).any(|path| files(shot).any(|old| old == path))) { return None; }
        live.index().id_at(slot)
    }).collect()
}

fn accept_reread(frame: &Frame<'_>, now: Instant, gen_t: &AtomicU64, working_said_t: &RefCell<Option<(u64, String)>>, landing_holds: &dyn Fn(bool) -> support::LandingHolds) {
    let app = frame.app;
    let shots_t = &frame.shared.photos.shots;
    let cur_t = &frame.shared.photos.current;
    let compare_t = &frame.shared.comparison.compare;
    let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
    let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;
    let notif_log_t = &frame.shared.notices.log;
    let notif_model_t = &frame.shared.notices.model;
    let toast_left_t = &frame.shared.notices.toast_left;
    let toast_counts_unread_t = &frame.shared.notices.toast_counts_unread;
    // The scan domain drives the post-op rescan drains' folder-tag guard (N7).
    // A photo-less detour leaves `cur_dir` behind. See LastScannedDir::still_on_screen.
    let last_scanned_t = &frame.shared.folder_opening.memory.last_scanned_dir;
    let scanned_dir_t = &frame.shared.folder_opening.memory.scanned_dir;
    let reread_t = &frame.shared.folder_opening.rereads.reread;
    let landing_name_t = &frame.shared.folder_opening.rereads.landing_name;
    let preview_landing_t = &frame.shared.folder_opening.rereads.preview_landing;
    let library_opening_t = &frame.shared.folder_opening.library_opening;
    let reopen_pending_t = &frame.shared.folder_opening.scans.reopen_pending;
    let scan_id_t = &frame.shared.folder_opening.scans.scan_id;
    let scan_done_t = &frame.shared.folder_opening.scans.scan_done;
    let apply_scan_t = &frame.shared.folder_opening.actions.apply_scan;
    let folders_t = &frame.shared.photos.folders;
    let file_queue_t = &frame.shared.transfers.queue;
    let file_history_t = &frame.shared.transfers.file_history;
    let undo_stack_t = &frame.shared.transfers.undo_stack;
    let sel_status_slot_t = &frame.shared.transfers.result;

    // N5/N6/N7) A completed file-op (delete / recover / move / undo-move) wants the folder re-scanned.
    // R13: the listing runs on its own thread, and only its LANDING happens here — at the very TOP,
    // BEFORE the (shots_now, gen_now) snapshot — so the reload's swapped-in
    // shots/ratings/marks/cur_dir/generation become ONE consistent set the whole rest of the tick
    // reads. (It used to run mid-tick inside review_selection::step_selection, which left the tick-top snapshot + every
    // earlier step stale against the new ratings — a periodic flush could then persist a
    // position-garbled map (N5) — and review_selection::step_selection's own thumb requests carried a dead generation,
    // latching thumb_pending forever after a move-rescan (N6).) Folder-TAG guard (N7): the request holds
    // the folder the op ran on; re-scan ONLY if the user is STILL on it — a folder switch mid-op must
    // not yank them back (the move already hit disk; reopening that folder rescans it anyway).
    //
    // v0.8.99 (R0c): "still on it" is asked of the SCAN memory, not `cur_dir`. `cur_dir` is the
    // last folder that had PHOTOS, so a PHOTO-LESS detour (A → empty B) left it saying A while B
    // was on screen — and a rescan queued for A fired and yanked the user back out of B. Same
    // staleness the C9 panel gate and the M2 sort merge already moved off `cur_dir`. The failing
    // guard DROPS the request: a rescan of a folder nobody is looking at is moot — reopening it reads
    // the disk truth then. It has nothing to give a returning photo's steps, or to land on (R8).
    // R17, R36: a clean Recover's landing is over, whether its photo landed or not.
    let recover_over = |named: Option<support::Named>| {
        let list = shots_t.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let halves = compare_t.get().then(|| (cmp_a_idx_t.get(), cmp_b_idx_t.get()));
        operation_notices::recover_over(app, named, (&list, *cur_t.borrow(), halves), working_said_t, notif_log_t, notif_model_t, now, &scanned_dir_t.borrow(), toast_left_t, toast_counts_unread_t);
    };
    if reread_t.borrow_mut().forget_unless(|dir| last_scanned_t.borrow().still_on_screen(&dir.display().to_string())) {
        recover_over(file_queue::no_landing(file_history_t, undo_stack_t, landing_name_t, None));
    }
    {
        let listed = last_scanned_t.borrow();
        reread_t.borrow_mut().root_sort_view(Some(Path::new(listed.dir())),app.get_library_mounted(),
            app.get_library_list(),library_opening_t.borrow().active());
    }
    // A passive return that found a changed Library member would otherwise wait for Sort,
    // while the overview waited for that same reread. Hand its listing to the order worker.
    // Its own eventual window landing retains every ordinary hold, including Sort.
    let stage_return = app.get_sort_open() && library_opening_t.borrow().overview_waiting()
        && reread_t.borrow().waiting_return_member().is_some_and(|dir| library_open::member(dir).is_some());
    let accepted = {
        let row = folders_t.row();
        let stamps = row.listing_stamps.borrow();
        frame.shared.folder_opening.scans.accept_listing(app, &mut reread_t.borrow_mut(), gen_t.load(Ordering::Relaxed), file_queue_t.pushes(), stamps.as_ref(), || {
            let mut holds = landing_holds(false);
            if stage_return { holds.sort_open = false; }
            holds
        })
    };
    let land_review = |change: crate::review_return::Change| {
        if app.get_library_mounted() || app.get_library_list() || app.get_empty_state() { return; }
        let shots = shots_t.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let row = folders_t.row();
        let rot = &frame.shared.photos.rot;
        let store = &frame.shared.photos.review;
        let before = rot.delta_idx.borrow().clone();
        if change.land(&row, &shots, store, rot) {
            rotation_controls::turns_moved(frame.shared, &before);
            frame.shared.review_selection.refresh_scan_filters(&app.as_weak(), true);
            if !app.get_compare() {
                let current = *cur_t.borrow();
                support::sync_cull_ui(app, store.rating_at(current), store.marks_at(current));
            }
            app.set_apply_rotations_waits(support::apply_rotations_waits(&row.spelling));
        }
    };
    let same_list = |delete_asks| {
        if let Some(asks) = delete_asks {
            folders_t.row().drive_asks.set(asks);
        }
        let (on_screen, on_screen_ids) = shots_t.lock().unwrap_or_else(|e| e.into_inner()).snapshot();
        recover_over(file_queue::no_landing(file_history_t, undo_stack_t, landing_name_t, Some((&on_screen, &on_screen_ids, folders_t.row().folder))));
    };
    match accepted {
        file_queue::Acceptance::Nothing | file_queue::Acceptance::Discarded => {}
        file_queue::Acceptance::Failed => recover_over(file_queue::no_landing(file_history_t, undo_stack_t, landing_name_t, None)),
        file_queue::Acceptance::Unchanged(asks) => same_list(asks),
        file_queue::Acceptance::Review(change, asks) => {
            land_review(change);
            same_list(asks);
        }
        file_queue::Acceptance::Land(mut done, warn) => {
            if stage_return {
                if !done.scan_err {
                    if let Some(member) = library_open::member(&done.dir) {
                        frame.shared.review_selection.select_set.borrow().remap_member(member.record.folder, &done.shots);
                    }
                }
                let pair = compare_t.get().then(|| [cmp_a_idx_t.get(), cmp_b_idx_t.get()]);
                let (id, departed, other) = {
                    let live = shots_t.lock().unwrap_or_else(|e|e.into_inner());
                    let departed = compared_departures(&done, &live, pair);
                    let other = pair.filter(|_| !departed.is_empty()).and_then(|[a, b]| {
                        live.index().id_at(if app.get_cmp_focus() == 1 { a } else { b })
                    });
                    (live.index().id_at(*cur_t.borrow()), departed, other)
                };
                done = match library_open::reconcile_member(*done, id, &departed, other) {
                    Err(()) => return, // The worker owns this listing. No photo or menu has moved.
                    Ok(ordinary) => Box::new(ordinary),
                };
            }
            // The full landing merges any returned review before it saves and carries live edits.
            // R3 (1 November safety round), as `order_again`: a reopen still scanning is an older listing.
            if reopen_pending_t.borrow_mut().superseded_by_rescan(scan_id_t.load(Ordering::Relaxed)) {
                support::begin_explicit_scan(scan_id_t, scan_done_t);
            }
            // R2: lands by photo, on a Recover's named photo if it has one, read now, so the newest
            // press's name wins and a step the person has taken counts.
            let named = landing_name_t.borrow_mut().take();
            // A recovery already follows the opening photo through promotion.
            if done.id == 0 { done.land_by_photo = Some(named.clone().unwrap_or_default()); }
            if let Some(w) = warn {
                *sel_status_slot_t.lock().unwrap_or_else(|e| e.into_inner()) = Some(w);
            }
            let photo_on = |list: &[Shot]| list.get(*cur_t.borrow()).map(|s| s.name.clone());
            let was_on = photo_on(&shots_t.lock().unwrap_or_else(|e| e.into_inner()).clone());
            apply_scan_t(*done);
            // R45 (owner chose A): zoomed on Always sharp, the photo that came back shows its preview at
            // once and sharpens in place, as a delete's landing does (R6). The hold stays for arrows.
            if named.is_some() {
                operation_notices::note_preview_landing(preview_landing_t, was_on, photo_on(&shots_t.lock().unwrap_or_else(|e| e.into_inner()).clone()));
            }
            recover_over(named);
        }
    }
}

fn sort_and_list(frame: &Frame<'_>, now: Instant, gen_t: &AtomicU64, landing_holds: &dyn Fn(bool) -> support::LandingHolds) {
    let app = frame.app;
    let file_queue_t = &frame.shared.transfers.queue;
    let sort_reload_t = &frame.shared.folder_opening.scans.sort_reload_req;
    let last_scanned_t = &frame.shared.folder_opening.memory.last_scanned_dir;
    let folders_t = &frame.shared.photos.folders;
    let reload_req_t = &frame.shared.transfers.reload_req;
    let reread_t = &frame.shared.folder_opening.rereads.reread;
    let sort_lru_t = &frame.shared.folder_opening.memory.sort_lru;
    let transfers_t = &frame.shared.transfers;
    let start_listing_t = &frame.shared.folder_opening.actions.start_listing;
    let apply_scan_t = &frame.shared.folder_opening.actions.apply_scan;
    let on_screen = |dir: &Path| last_scanned_t.borrow().still_on_screen(&dir.display().to_string());
    // What a landing that arrives on its own waits for (the Date taken read's).
    let held = || landing_holds(reload_req_t.try_lock().map_or(true, |g| g.is_some()) || reread_t.borrow().wanted_or_running()).any();

    // lag8: an order worked out off this thread (`resort`) lands here, through `apply_scan`, by photo.
    // Asked first, so a pick below that replaces it stops it before it could land.
    if reread_t.borrow().resort.working() {
        // What every order waits for (fix 1 and 2): Apply's writes, and a Recover's or an Undo move's
        // reread while their photos' steps wait for it. Then a landing on its own waits for what it closes.
        let reread_asked = reload_req_t.try_lock().map_or(true, |g| g.is_some()) || reread_t.borrow().wanted_or_running();
        let every = resort::every_order_waits(&frame.shared.rotation.applying_rotations, reread_asked, &frame.shared.transfers.file_history.borrow());
        let wait = every || held();
        let live = frame.shared.photos.shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let landing = reread_t.borrow_mut().resort.accept(gen_t.load(Ordering::Relaxed), &live, on_screen, |own| every || (own && wait));
        match landing {
            resort::ResortLanding::Nothing => {}
            resort::ResortLanding::Again { dir, sort, on_its_own } => {
                log_event("re-sort: the list changed while it was ordered, ordering it again");
                order_again(frame, dir, Some(sort), None, on_its_own, gen_t);
            }
            resort::ResortLanding::Land { dir, sort, ordered } => {
                log_event(&format!("re-sort: {} photos ordered in {} ms, no listing", ordered.shots.len(), ordered.took.as_millis()));
                let row = folders_t.row();
                let manifest = row.export_manifest.borrow_mut().take();
                let done = support::order_scan(dir, ordered, sort, row.listing_stamps.borrow().clone(), row.attrs.borrow().clone(),
                    row.had_file.get(), manifest, row.review_load.get());
                drop(row);
                apply_scan_t(done);
            }
        }
    }

    // v0.8.49: a position-chip sort pick posts the folder here. R13: it stays in its slot until the
    // queue is quiet, so it orders what the jobs left. lag8: the order is worked out from memory on
    // a worker, and lands by photo (above): the photo on screen THEN, not the one at the pick (its
    // position number changes, the view follows). id 0 ⇒ no resume offer.
    let sort_asked = file_queue_t.quiet().then(|| sort_reload_t.try_lock().ok().and_then(|mut g| g.take())).flatten();
    if let Some(p) = sort_asked {
        if on_screen(&p) {
            order_again(frame, p, None, None, false, gen_t);
        }
    }
    // Date taken sort: a `falcon.cache` whose 20 seconds are up goes to the writer.
    support::send_due_date_cache_removals(now);
    // Date taken sort: a read that has ended lands once nothing it would close is open. This runs
    // after the file operations' reread above, which lands by photo in the order on screen.
    let pass_ended = folders_t.row().taken_pass.borrow_mut().as_mut().map(|p| {
        let on_screen = frame.shared.photos.shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
        (p.handle.ended(), p.order_is_settled(gen_t.load(Ordering::Relaxed), &on_screen))
    });
    if let Some((ended, settled)) = pass_ended {
        match support::pass_landing_due(ended, settled, held()) {
            support::PassDue::Reading | support::PassDue::Hold => {}
            support::PassDue::Settled => {
                let settled_pass = folders_t.row().taken_pass.borrow_mut().take();
                if let Some(active) = settled_pass {
                    // Its rows go into the memo on a worker: nothing here reads them, and the next
                    // order to read them waits for the memo's lock.
                    let handle = active.handle;
                    if std::thread::Builder::new().name("falcon-date-merge".into()).spawn(move || handle.merge_finished()).is_err() {
                        log_event("date read: couldn't start the merge's thread, its rows go into the memo here");
                    }
                    log_event("date read: the order on screen is already right, no landing");
                }
            }
            support::PassDue::Land => {
                // Its own statement: the order's start and `apply_scan` read the slot.
                let landing_pass = folders_t.row().taken_pass.borrow_mut().take();
                if let Some(active) = landing_pass {
                    let p = active.handle.dir().to_path_buf();
                    let dir = p.display().to_string();
                    if on_screen(&p) {
                        if let Some(desc) = active.pick {
                            let cap = eff_resume_cap(app.get_sort_cap_custom(), app.get_sort_cap_tier()) as usize;
                            support::remember_sort(cap, folders_t.row().had_file.get(), &mut folders_t.row().attrs.borrow_mut(), &mut sort_lru_t.borrow_mut(), &dir, encode_sort_spec(SortMethod::Taken, desc));
                            reread_t.borrow_mut().choose_root_sort(p.clone(),(SortMethod::Taken,desc),false);
                        }
                        // The read's rows go into the memo on the order's worker, before it sorts.
                        order_again(frame, p, None, Some(active.handle), true, gen_t);
                    } else {
                        active.handle.merge_finished();
                    }
                }
            }
        }
    }
    // R13: a reread starts once the queue is quiet, after whatever landed above, so it reads what the
    // jobs did and isn't older than the list it will be compared with.
    if reread_t.borrow().due(now, file_queue_t.quiet(), transfers_t.holding_position()) {
        let ticket = reread_t.borrow_mut().start(gen_t.load(Ordering::Relaxed), file_queue_t.pushes());
        if let Some(ticket) = ticket {
            start_listing_t(ticket);
        }
    }
}

/// lag8: order the folder on screen again, without listing it (`resort`). `sort` is the order to
/// make, or `None` for the one the folder's sort settles on now (a pick has just set it), resolved
/// as a same-folder reread resolves it. A list that can't be ordered from memory is listed again
/// on the reread's thread instead, in that order: a Library member's (the Library owns its listing
/// and order), or one with no stamps (a partial or unreadable listing). `merge` is a Date taken
/// read whose rows go into the memo before the sort reads them.
fn order_again(frame: &Frame<'_>, dir: PathBuf, sort: Option<crate::roll_model::PhotoSort>, merge: Option<support::PassHandle>, on_its_own: bool, gen_t: &AtomicU64) {
    let app = frame.app;
    let reread_t = &frame.shared.folder_opening.rereads.reread;
    let folders_t = &frame.shared.photos.folders;
    let scans = &frame.shared.folder_opening.scans;
    // R3 (1 November safety round): an explicit reopen still scanning this folder is an older listing,
    // which would land after this order and put the old one back. It is retired.
    if scans.reopen_pending.borrow_mut().superseded_by_rescan(scans.scan_id.load(Ordering::Relaxed)) {
        support::begin_explicit_scan(&scans.scan_id, &scans.scan_done);
    }
    let row = folders_t.row();
    let sort = sort.unwrap_or_else(|| {
        let cap = eff_resume_cap(app.get_sort_cap_custom(), app.get_sort_cap_tier()) as usize;
        let json_sort = support::sort_attr_at_rescan(true, row.attrs.borrow().sort.as_deref(), None);
        let session_sort = (cap == 0).then(|| reread_t.borrow().live_sort(&dir)).flatten();
        session_sort.unwrap_or_else(|| resolve_sort_spec(json_sort.as_deref(), &frame.shared.folder_opening.memory.sort_lru.borrow(), &dir.display().to_string(), cap))
    });
    let stamps = row.listing_stamps.borrow().clone();
    let member = library_open::member(&dir).is_some();
    let Some(stamps) = stamps.filter(|_| !member) else {
        if let Some(pass) = merge {
            pass.merge_finished(); // before the listing's sort reads the memo
        }
        let sort = if member { library_open::active_photo_sort().unwrap_or(sort) } else { sort };
        reread_t.borrow_mut().want_sorted(dir, sort);
        return;
    };
    let live = frame.shared.photos.shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let ratings = frame.shared.photos.review.ratings().to_vec();
    let written = crate::library_saving::rotations::own_writes_in(&dir);
    let input = resort::ResortInput { dir, live, ratings, stamps, written, sort, gen: gen_t.load(Ordering::Relaxed), on_its_own };
    reread_t.borrow_mut().resort.start(input, merge);
}

fn scan_results(frame: &Frame<'_>, landing_holds: &dyn Fn(bool) -> support::LandingHolds) {
    let app = frame.app;
    let resolved_open_t = &frame.shared.folder_opening.scans.resolved_open;
    let begin_resolved_t = &frame.shared.folder_opening.actions.begin_resolved;
    let apply_scan_t = &frame.shared.folder_opening.actions.apply_scan;
    let library_opening_t = &frame.shared.folder_opening.library_opening;
    let reload_req_t = &frame.shared.transfers.reload_req;
    let reread_t = &frame.shared.folder_opening.rereads.reread;

    // U1) apply a completed OFF-THREAD folder scan — the (UI-thread) swap. Drained HERE at the tick
    // top, like reload_req, so the swapped-in shots/ratings/marks/cur_dir/generation are ONE
    // consistent set for the rest of the tick. Only the LATEST scan is applied: a second open started
    // mid-scan bumped scan_id, so an older worker's ScanDone (stale id) is discarded — never swapped in.
    let resolved = resolved_open_t.try_lock().ok().and_then(|mut g| g.take());
    if let Some(resolved) = resolved {
        begin_resolved_t(resolved);
    }
    // An explicit open does not land while Apply rotations runs or finishes: its scan waits in its slot, and
    // every photo the Apply hands back is folded into the journal of the folder it was planned in first
    // (`rotation_controls::holds_folder_landing`).
    let apply_holds = crate::rotation_controls::holds_folder_landing(&frame.shared.rotation.applying_rotations);
    land_open_scan_slots(&frame.shared.folder_opening.scans, apply_holds, &**apply_scan_t);
    if let Some(ready) = library_bridge::poll_opening(frame, library_opening_t, reload_req_t, reread_t, landing_holds) {
        if ready.overview {
            // A far window: the Sort menu's drag (never onto a photo only in the cloud), or the Resume button's photo
            // outside the installed list (`OpenSession::resume_jump`), which the shown Library goes to as it lands.
            let far = library_opening_t.borrow().far_landing(&ready);
            let Some(resumed) = far else {
                library_opening_t.borrow_mut().cancel_overview();
                return;
            };
            let comparison = &frame.shared.comparison;
            let half = if resumed { None } else { comparison.overview_half(app) };
            if !resumed && comparison.compare.get() && half.is_none() {
                library_opening_t.borrow_mut().cancel_overview();
                frame.shared.library.overview.borrow_mut().refuse_target();
                frame.shared.refuse_compare_navigation();
                return;
            }
            let ready = if let Some(half) = half {
                let other = frame.shared.photos.review.id_at(comparison.half_index(1 - half));
                let Some(ready) = library_opening_t.borrow_mut().keep_overview_partner(ready, half, other) else { return; };
                ready
            } else {
                ready
            };
            let old_rank = {
                let open = library_opening_t.borrow();
                let from = half.map_or_else(|| *frame.shared.photos.current.borrow(), |half| comparison.half_index(half));
                frame.shared.photos.review.id_at(from)
                    .and_then(|id| open.photo(id)).and_then(|key| open.position(key)).map(|p| p.rank)
            };
            let start = ready.start;
            let rank = ready.prepared.rank_at(start);
            apply_scan_t(ready.into_scan());
            (frame.shared.navigation.prime_jump())(start);
            let thumbnails = &frame.shared.thumbnails;
            if !thumbnails.fast.cache.borrow().contains_key(&start)
                && !thumbnails.film.thumbs.borrow().contains_key(&start) {
                // The thumbnail worker can reuse the parked Library's source; its stamp check,
                // orientation and colour bake stay on the ordinary visible-thumbnail path.
                crate::comparison::ask_target_thumbnail(&crate::comparison::ThumbAsk {
                    tx: &thumbnails.request, film: &thumbnails.film, rot: &frame.shared.photos.rot,
                }, frame.shared.folder_opening.generation().load(Ordering::Relaxed), start);
            }
            frame.shared.navigation.nav_dir.set(if old_rank.is_some_and(|old| old > rank) { -1 } else { 1 });
            frame.shared.follow_filmstrip();
            // Resume's photo is current now: the shown Library's roll and outline go to it, as Resume within the list
            // does through the shared jump entry (`navigation.rs`, `sel_jump`).
            if resumed { crate::roll_stand::jumped(app); }
        } else { apply_scan_t(ready.into_scan()); }
    }
}

fn land_open_scan_slots(
    scans: &Scans,
    apply_holds: bool,
    apply_scan: &dyn Fn(ScanDone),
) {
    if apply_holds { return; }
    // The worker may refill the early slot while the first callback runs. A request id
    // alone cannot distinguish that nearby list from the full list taken in this pass.
    // Remember completion across ticks, even if the early slot is busy when we return.
    let Ok(mut early) = scans.early_scan.try_lock() else { return };
    let first = early.take();
    drop(early);
    let current = |done: &ScanDone| done.id == scans.scan_id.load(Ordering::Relaxed)
        && scans.final_taken.get() != Some(done.id);
    if let Some(done) = first.filter(current) {
        apply_scan(done);
    }
    let full = scans.scan_done.try_lock().ok().and_then(|mut guard| guard.take());
    if let Some(done) = full.filter(current) {
        scans.final_taken.set(Some(done.id));
        apply_scan(done);
    }
}

fn picker_results(frame: &Frame<'_>) {
    let app = frame.app;
    let shared = frame.shared;
    let pick_rx_t = &shared.folder_opening.picker.pick_rx; // the same channel the save sequence drains at close
    let picker_busy_t = &shared.folder_opening.picker.picker_busy; // a landed result clears the double-open latch
    let begin_reload_t = &shared.folder_opening.actions.begin_reload; // a picked folder opens through it, here in the tick
    let icc_pick_key_t = &shared.display_colour.icc_pick_key;
    let dcol_t = &shared.display_colour.display_colors;
    let dact_t = &shared.display_colour.display_active;
    let dlive_t = &shared.display_colour.display_live;
    let dopen_t = &shared.display_colour.display_open;
    let dfail_t = &shared.display_colour.display_failed;
    let notif_pending_t = &shared.notices.pending;

    // G7) async file-picker results: the native dialog ran on a worker thread (the window stayed
    // live); act on the returned PathBuf HERE on the UI thread. `picker_busy` clears for the next
    // open whether the user picked a file or cancelled.
    while let Ok((kind, picked)) = pick_rx_t.try_recv() {
        picker_busy_t.set(false);
        if let Some(path) = picked {
            match kind {
                PickKind::OpenFolder => begin_reload_t(path),
                PickKind::PinFolder => shared.pinned.borrow_mut().pin(path),
                PickKind::Icc => {
                    // v0.8.107: route the chosen profile to the display its SECTION was about.
                    let key = icc_pick_key_t.borrow().clone();
                    display_colour::apply_picked_icc(
                        app, &key, &path, dcol_t, dact_t, dlive_t, dopen_t, dfail_t,
                        notif_pending_t,
                    );
                }
                // v0.8.151 (F5): the pick is a PATH; the decode + sRGB conversion happen on a
                // worker and land in the drain below. Nothing about the pick's outcome is
                // decided here any more — including `wm-type`, which must not switch to Image
                // for a PNG that turns out to be unreadable.
                PickKind::Watermark => shared.request_picked_watermark(path),
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn mac_open_documents(frame: &Frame<'_>) {
    let begin_reload_t = &frame.shared.folder_opening.actions.begin_reload;

    // odoc (macOS "Open With → Falcon" / associated-file double-click): the objc
    // `application:openURLs:` handler pushed the opened path(s) into `ODOC_PENDING` on the AppKit
    // main thread; drain them HERE and route through the SAME `begin_reload` channel argv /
    // drag-drop use (a file → its parent folder, landing on the file via `select_start`). At cold
    // launch the event arrives just after `app.run()` starts, so the first tick after it opens the
    // delivered folder; while already open it switches folders (begin_reload's same-folder guard
    // makes a redundant re-open a same-folder rescan, off the interface thread since R3). v0.9.16 (Round B item 6): a MULTI-file
    // open takes the FIRST path only — the spike's per-path loop made the LAST selection win and
    // thrashed begin_reload N times for a single Finder gesture. The handler's log line already
    // records the full URL count; the drop is logged here too so a field report can see it.
    #[cfg(target_os = "macos")]
    {
        let odoc: Vec<PathBuf> = {
            let mut g = macos_open::ODOC_PENDING.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *g)
        };
        if odoc.len() > 1 {
            log_event(&format!("odoc: {} extra path(s) dropped (first wins)", odoc.len() - 1));
        }
        if let Some(p) = odoc.into_iter().next() {
            // While the Library is shown, a photo opened so shows the photo view, as the same photo dropped on the
            // window does (`roll_stand::opened`); a folder stays as it was.
            roll_stand::opened(&frame.app.as_weak(), &p);
            (*begin_reload_t)(p);
        }
    }
}

fn checked_kind(frame: &Frame<'_>) {
    let cur_t = &frame.shared.photos.current;
    let shots_t = &frame.shared.photos.shots;
    let thumb_gen_t = &frame.shared.thumbnails.thumb_gen;
    let compare_t = &frame.shared.comparison.compare;
    let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
    let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;

    // Open-time check (2 November): the photo you are looking at (both halves in Compare) takes
    // what its bytes said. `current` from last tick is fine: a label lags one tick at most.
    step_checked_kind(*cur_t.borrow(), shots_t, thumb_gen_t);
    if compare_t.get() {
        step_checked_kind(cmp_a_idx_t.get(), shots_t, thumb_gen_t);
        step_checked_kind(cmp_b_idx_t.get(), shots_t, thumb_gen_t);
    }
}

fn resume_record(frame: &Frame<'_>, c: usize, stopped: bool, shots_now: &[Shot]) {
    let app = frame.app;
    let cur_dir_t = &frame.shared.folder_opening.memory.cur_dir;
    let folders_t = &frame.shared.photos.folders;
    let scr_t = &frame.shared.navigation.scrubbing;
    let last_lv_idx = &frame.shared.folder_opening.local.last_lv_idx;
    let viewed_lru_t = &frame.shared.folder_opening.memory.viewed_lru;

    // D2 (v0.3.61): record the last-viewed photo for THIS folder, once the view is settled
    // (`step_resume_record`; the rule itself is `record_resume_position`).
    {
        let dir = cur_dir_t.borrow().clone();
        let row = folders_t.row();
        step_resume_record(
            app, c, stopped, *scr_t.borrow(), last_lv_idx, &dir, shots_now,
            row.had_file.get(), &row.attrs, viewed_lru_t,
        );
    }
}

/// D2 (v0.3.61): THE ONE RECORDING OF THE RESUME POSITION (17 November 2026: one function for its two
/// callers, the tick's `step_resume_record` and the shutdown's SaveSettings step). The rule lives here
/// only. The cap is the window's "Resume position memory" (`eff_resume_cap`; 0 = off). v0.8.49 (owner
/// rule 3): a folder WITH a review file keeps the photo in its live attrs (`folder_attrs.resume_shot`,
/// written by the review flushes) and takes no settings slot; any other folder, and every folder while
/// the cap is 0, goes through the settings' list (`lru_upsert`: cap 0 records nothing and clears the
/// list; the review file's attr is left untouched rather than scrubbed). No folder (`""`) records nothing.
pub(crate) fn record_resume_position(
    app: &MainWindow,
    dir: &str,
    shot: &str,
    sel_json_present: bool,
    folder_attrs: &RefCell<FolderAttrs>,
    viewed_lru: &RefCell<Vec<(String, String)>>,
) {
    if !crate::library_open::recording_allowed() { return; }
    if dir.is_empty() {
        return;
    }
    let cap = eff_resume_cap(app.get_resume_cap_custom(), app.get_resume_cap_tier()) as usize;
    if cap > 0 && sel_json_present {
        let mut fa = folder_attrs.borrow_mut();
        if fa.resume_shot.as_deref() != Some(shot) {
            fa.resume_shot = Some(shot.to_string());
        }
    } else {
        lru_upsert(&mut viewed_lru.borrow_mut(), dir, shot, cap);
    }
}

/// D2 (v0.3.61): the tick's recording of the resume position — only when SETTLED (`stopped`, not
/// scrubbing), so a scrub doesn't churn the memory and the remembered photo is one the person dwelt
/// on; once per genuine stop (`last_lv_idx`).
///
/// 17 November 2026 (the owner: "1. yes"): NOT while a folder's open is in its first, partial stage
/// (`opening-photo`, which `apply_scan` sets from the stage). That stage shows the photo opened by its
/// file before the folder has arrived; recording it there made the final stage's resume offer compare
/// that photo with itself, so opening a photo's file never offered. The skip leaves `last_lv_idx`
/// alone, so the first settled tick after the final stage records the opened photo.
pub(crate) fn step_resume_record(
    app: &MainWindow,
    c: usize,
    stopped: bool,
    scrubbing: bool,
    last_lv_idx: &Cell<usize>,
    dir: &str,
    shots: &[Shot],
    sel_json_present: bool,
    folder_attrs: &RefCell<FolderAttrs>,
    viewed_lru: &RefCell<Vec<(String, String)>>,
) {
    if !stopped || scrubbing || app.get_opening_photo() || last_lv_idx.get() == c {
        return;
    }
    last_lv_idx.set(c);
    if let Some(s) = shots.get(c) {
        record_resume_position(app, dir, &s.name, sel_json_present, folder_attrs, viewed_lru);
    }
}

/// Open-time check (2 November): the photo at `idx` takes what a reader learned from its bytes, so
/// its label corrects itself while you look at it. The drop_cloud_tags pattern: interface thread,
/// copy-on-write, only `kind`, `has_jpg` and `sniffed` change, nothing moves or is renamed, and no
/// new generation. Every surface reads the live list each tick; the tile keys carry `thumb_gen`.
pub(crate) fn step_checked_kind(
    idx: usize,
    shots_owner: &std::sync::Mutex<crate::identity::LiveList>,
    thumb_gen: &std::cell::Cell<u64>,
) -> bool {
    if !falcon_decode::bytes_learned_any() {
        return false;
    }
    let mut owner = shots_owner.lock().unwrap_or_else(|e| e.into_inner());
    let Some(fixed) = owner.get(idx).and_then(falcon_decode::learned_from_bytes) else { return false };
    owner.amend(|list| {
        if let Some(shot) = list.get_mut(idx) {
            falcon_decode::take_checked_kind(shot, &fixed);
        }
    });
    thumb_gen.set(thumb_gen.get().wrapping_add(1));
    true
}

/// Open-time check (2 November): before a new list is compared with the live one (`apply_scan`),
/// the live list takes the same answers the new list is about to, from one snapshot. Otherwise
/// `photo_open::same_photo` would see a corrected photo and its uncorrected rescan as two photos,
/// and promotion would drop its frames, zoom and undo. Clones the list only when something changes.
pub(crate) fn correct_list_from(
    learned: &falcon_decode::BytesLearned,
    shots_owner: &std::sync::Mutex<crate::identity::LiveList>,
) {
    let mut owner = shots_owner.lock().unwrap_or_else(|e| e.into_inner());
    let fixes: Vec<(usize, Shot)> =
        owner.iter().enumerate().filter_map(|(i, s)| learned.corrected(s).map(|f| (i, f))).collect();
    if fixes.is_empty() {
        return;
    }
    owner.amend(|list| {
        for (i, fixed) in fixes {
            falcon_decode::take_checked_kind(&mut list[i], &fixed);
        }
    });
}

#[cfg(test)]
#[path = "folder_open_tests.rs"]
mod tests;
#[cfg(all(test, windows))]
pub(crate) use tests::cloud_fixture;

#[cfg(test)]
#[path = "folder_landing_tests.rs"]
mod landing_tests;

#[cfg(test)]
pub(crate) use landing_tests::{round245_detail_decoded, round248_zoom_event, ZoomEvent};

#[cfg(test)]
#[path = "folder_leaving_tests.rs"]
mod leaving_tests;

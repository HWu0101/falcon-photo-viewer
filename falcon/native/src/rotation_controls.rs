//! Turn previews, consent for write-back, and applying the worker's completed turns.
//! Photos retains the rotation table and auto-orient preference. The timer folds a
//! ready apply batch once, at its original nonblocking position.
//!
//! APPLY'S END NEVER WAITS ON THE INTERFACE THREAD ([`apply_tick`]). The fold queues the review file without the turns
//! just written and asks the writer to say when it is on disk ([`JournalWait`]); the timer looks at that answer once a
//! tick. The worker does not post its own result: it leaves it, with the busy flag and the sort picks' switch it holds,
//! for the timer ([`ApplyEnd`]), which posts it after the writer's answer. So the result is never said over a journal
//! that is not written, a second Apply cannot start before then, and the window keeps drawing however slow the disk is.
//!
//! Readable by others: `applying_rotations` is the existing worker/landing flag, and
//! `State::invalidator` supplies the same per-photo refresh to Undo and the GIF lane.
//! The close path acknowledges pending rotations through `RotState::acknowledge_close_reminder`.

use std::cell::OnceCell;

use crate::*;

type Invalidate = dyn Fn(usize);
/// The fold of one batch the Apply worker handed back; what it left with the writer (`None`: an empty batch).
type ApplyBatch<'a> = dyn Fn(Vec<(usize, String, u8, u8)>) -> Option<JournalWait> + 'a;
/// The worker's hand-back: the folder generation the batch was planned in, and each photo written (its place, its
/// name, its orientation as written, the turn written).
pub(crate) type HandedBack = Mutex<Option<(u64, Vec<(usize, String, u8, u8)>)>>;

/// A FOLDED BATCH WHOSE JOURNAL IS WITH THE WRITER: what the interface thread keeps, instead of waiting, until the
/// writer says the review file without the applied turns is on disk.
pub(crate) struct JournalWait {
    /// The writer's answer when it comes. `None`: nothing was queued (none of the folder's photos are loaded), so
    /// there is nothing to wait for.
    pub(crate) flush: Option<support::FolderFlush>,
    /// The folder the batch was folded into.
    pub(crate) row: Rc<folder_table::FolderRow>,
    /// That folder's turns as the fold left them: what the close reminder is told once the writer has answered. A
    /// turn the person makes while the answer is out is not among them, so the close still asks about it.
    pub(crate) turns: BTreeMap<String, u8>,
}

impl JournalWait {
    /// Has the writer answered (or was there nothing to wait for)? Never waits.
    fn answered(&self, now: Instant) -> bool {
        self.flush.as_ref().is_none_or(|flush| flush.answered(now))
    }
}

/// WHAT THE APPLY WORKER LEAVES WHEN ITS LAST PHOTO IS WRITTEN: its result line, and the two things it holds while it
/// runs. Dropped unposted (the app is being torn down), the busy guard says the operation failed, as for a worker
/// that never finished.
pub(crate) struct ApplyHeld {
    pub(crate) result: support::OpResult,
    /// The sort picks' Apply-only switch.
    pub(crate) applying: support::FlagGuard,
    /// The one busy flag of the file operations, and the slot the result goes into.
    pub(crate) busy: OpGuard,
}

impl ApplyHeld {
    /// Say the result and let go, in the worker's own order: the result into the operation's slot, the sort switch
    /// down, then the busy flag.
    fn post(self) {
        let ApplyHeld { result, applying, busy } = self;
        *busy.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
        drop(applying);
        drop(busy);
    }
}

enum ApplyEndPhase {
    /// No worker has ended (none runs, or one is writing).
    Open,
    /// The worker has ended; the timer posts its result once everything it handed back is folded and written.
    Held(ApplyHeld),
    /// Falcon is quitting: no timer will come, so a worker that ends now posts its own result and lets go at once.
    Quitting,
}

/// THE END OF AN APPLY, kept between the worker (which ends first) and the timer (which says so last). The worker
/// thread never waits here and neither does the interface thread: the worker leaves its result and goes.
#[derive(Clone)]
pub(crate) struct ApplyEnd(Arc<Mutex<ApplyEndPhase>>);

impl ApplyEnd {
    pub(crate) fn new() -> Self {
        ApplyEnd(Arc::new(Mutex::new(ApplyEndPhase::Open)))
    }

    /// The worker, after its last photo's hand-back: leave the result and what it holds for the timer. While Falcon
    /// is quitting it posts them itself, because the shutdown waits on the busy flag and no timer runs any more.
    pub(crate) fn park(&self, held: ApplyHeld) {
        let mut phase = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*phase, ApplyEndPhase::Quitting) {
            drop(phase);
            held.post();
        } else {
            *phase = ApplyEndPhase::Held(held);
        }
    }

    /// Has the worker ended and left its result? Asked without waiting: `false` when the worker is leaving it this
    /// very instant (the next tick sees it).
    pub(crate) fn ended(&self) -> bool {
        match self.0.try_lock() {
            Ok(phase) => matches!(*phase, ApplyEndPhase::Held(_)),
            Err(std::sync::TryLockError::Poisoned(phase)) => matches!(**phase.get_ref(), ApplyEndPhase::Held(_)),
            Err(std::sync::TryLockError::WouldBlock) => false,
        }
    }

    fn take(&self, then: ApplyEndPhase) -> Option<ApplyHeld> {
        let mut phase = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match std::mem::replace(&mut *phase, then) {
            ApplyEndPhase::Held(held) => Some(held),
            ApplyEndPhase::Quitting => {
                *phase = ApplyEndPhase::Quitting;
                None
            }
            ApplyEndPhase::Open => None,
        }
    }

    /// The timer: everything the worker handed back is folded and its journal written. Post the result, let go.
    pub(crate) fn settle(&self) {
        if let Some(held) = self.take(ApplyEndPhase::Open) {
            held.post();
        }
    }

    /// Falcon is quitting (the shutdown, before it waits for the file operation to end): a result left for the timer
    /// is posted now and the busy flag comes down, and a worker still writing its last photo will do the same itself.
    /// What it handed back and the journal are the shutdown's next steps, as for a quit in the middle of an Apply.
    pub(crate) fn release_for_quit(&self) {
        if let Some(held) = self.take(ApplyEndPhase::Quitting) {
            held.post();
        }
    }
}

/// ONE TICK OF APPLY'S HAND-BACK. Three steps, in the order that keeps Apply's promises with no wait in any of them:
///
/// 1. THE WRITER'S ANSWER for the batch folded last. While it is out nothing else here runs: the next batch is not
///    folded (one review-file write per answer, never one per tick against a slow disk) and the worker's result is not
///    posted. When it comes, the close reminder is told about the turns that fold left (when no landing came between,
///    which clears that itself).
/// 2. THE FOLD of whatever the worker has handed back so far, under the generation it was planned in (a batch of
///    another folder is dropped: its folder folded and saved it when it was left). `fold` queues the journal and
///    returns what to wait for.
/// 3. THE END: the worker has left its result, nothing it handed back is unfolded and no answer is out. Its result is
///    posted and the busy flag comes down. Whether the worker has ended is read BEFORE the hand-back is taken, so a
///    photo it handed back just before ending is never missed.
pub(crate) fn apply_tick(end: &ApplyEnd, waiting: &RefCell<Option<(u64, JournalWait)>>, handed_back: &HandedBack, generation: u64,
    open_row: &dyn Fn() -> Rc<folder_table::FolderRow>, now: Instant, fold: &ApplyBatch<'_>) {
    if waiting.borrow().as_ref().is_some_and(|(_, wait)| !wait.answered(now)) {
        return;
    }
    let acknowledge = |planned_in: u64, wait: JournalWait| {
        if planned_in == generation && Rc::ptr_eq(&open_row(), &wait.row) {
            *wait.row.rot_acked.borrow_mut() = wait.turns; // acknowledge → a quiet close
        }
    };
    if let Some((planned_in, wait)) = waiting.borrow_mut().take() {
        acknowledge(planned_in, wait);
    }
    let ended = end.ended();
    // `try_lock`: a tick that meets the worker mid-append folds 16 ms later; the interface thread never waits for it.
    let batch = match handed_back.try_lock() {
        Ok(mut slot) => slot.take(),
        Err(std::sync::TryLockError::Poisoned(slot)) => slot.into_inner().take(),
        Err(std::sync::TryLockError::WouldBlock) => return,
    };
    if let Some(wait) = batch.filter(|(planned_in, _)| *planned_in == generation).and_then(|(_, applied)| fold(applied)) {
        if wait.flush.is_some() {
            *waiting.borrow_mut() = Some((generation, wait));
            return;
        }
        acknowledge(generation, wait);
    }
    if ended {
        end.settle();
    }
}

/// A FOLDER THE PERSON OPENS DOES NOT LAND WHILE APPLY ROTATIONS RUNS OR FINISHES (`folder_opening.rs`
/// `scan_results` asks this before it takes an explicit open's scan; the landings that come by themselves wait on
/// the same flag, `LandingHolds::applying_rotations`). `applying` is the Apply's own flag: up from its start until
/// its result is posted, so across the worker's writes, the folds and the journal's write.
///
/// WHY: a landing moves the folder generation, and a photo the worker hands back after that is of another
/// generation: [`apply_tick`] cannot fold it into the folder on screen, so its file is turned while its folder's
/// journal still lists the turn, and the next Apply there turns it twice. With no landing during an Apply, every
/// photo handed back is folded into the journal of the folder it was planned in, and that journal is written,
/// before any list is swapped. The scan's result waits in its slot meanwhile: the window shows what it shows
/// during any folder open that is still scanning, and Apply's own "Applying rotations…".
pub(crate) fn holds_folder_landing(applying: &AtomicBool) -> bool {
    applying.load(Ordering::SeqCst)
}

/// The shutdown's file-operation step (`settings_quit.rs`), before it waits for the busy flag: [`ApplyEnd::release_for_quit`].
pub(crate) fn finish_for_quit(shared: &Shared) {
    shared.rotation.apply_end.release_for_quit();
}

impl RotState {
    pub(crate) fn acknowledge_close_reminder(&self) {
        *self.row().rot_acked.borrow_mut() = self.rotations_snapshot();
    }
}

pub(crate) struct State {
    pub(crate) applying_rotations: Arc<AtomicBool>,
    apply_cloud_agreed: Rc<RefCell<HashSet<PathBuf>>>,
    prepared: OnceCell<Prepared>,
    apply_rot_apply: OnceCell<Rc<ApplyBatch<'static>>>,
    /// The Apply worker's result, left for the timer until its journal is written ([`ApplyEnd`]).
    pub(crate) apply_end: ApplyEnd,
    /// The folded batch whose journal the writer has not answered for yet, with the generation it was folded under.
    journal_wait: RefCell<Option<(u64, JournalWait)>>,
    /// Apply and Discard over the Library: its question, its job and its close wait (`library_rotations.rs`).
    pub(crate) library: library_rotations::State,
}

struct Prepared {
    rot_invalidate: Rc<Invalidate>,
}

pub(crate) struct InvalidationInputs<'a> {
    pub(crate) roll: &'a Rc<RefCell<roll_view::RollView>>,
    pub(crate) shots: &'a Arc<Mutex<identity::LiveList>>,
    pub(crate) rot: &'a Rc<RotState>,
    pub(crate) fast: &'a Rc<FastTier>,
    pub(crate) detail: &'a Rc<DetailTier>,
    pub(crate) roi: &'a Rc<RoiZoom>,
    pub(crate) film: &'a Rc<Film>,
    pub(crate) shown: &'a Rc<RefCell<Option<support::ShownRec>>>,
    pub(crate) glass: &'a window_glass::State,
    pub(crate) meta: &'a Rc<meta::PerShotMeta>,
}

impl State {
    pub(crate) fn new() -> Self {
        let applying_rotations = Arc::new(AtomicBool::new(false));
        // 2026-10-28 (the cloud-only round, owner answer 10): APPLY ROTATIONS ASKS FIRST. Its Apply button
        // asks here instead of raising the confirm itself: the plan the run will write is built, the
        // files it will read (`falcon_decode::rotation_reads`) are asked fresh (metadata only) whether they
        // are only in the cloud, and the confirm (kind 5) shows Copy and Move's own line when any are. The
        // files counted are the ones the user then agrees to download (`apply_cloud_agreed`); the run
        // skips any other it finds online-only.
        let apply_cloud_agreed: Rc<RefCell<HashSet<PathBuf>>> = Rc::new(RefCell::new(HashSet::new()));

        Self {
            applying_rotations, apply_cloud_agreed,
            prepared: OnceCell::new(), apply_rot_apply: OnceCell::new(),
            apply_end: ApplyEnd::new(), journal_wait: RefCell::new(None),
            library: library_rotations::State::default(),
        }
    }

    pub(crate) fn bind_invalidation(&self, inputs: InvalidationInputs<'_>) {
        let InvalidationInputs { roll, shots, rot, fast, detail, roi, film, shown, glass,
            meta } = inputs;
        let blur_key = glass.backdrop_key();

        let rot_invalidate: Rc<dyn Fn(usize)> = {
            let (roll, list, rotation) = (roll.clone(), shots.clone(), rot.clone());
            let fast = fast.clone(); // v0.8.26 (§64): fast VRAM cache via FastTier
            let detail = detail.clone(); // v0.8.30 (§64): detail cache + LRU via DetailTier
            let roi = roi.clone(); // v0.8.31 (§64): ROI tiles + overlay via RoiZoom
            let film = film.clone(); // v0.8.32 (§64): thumbnail cache via Film
            let shown = shown.clone();
            let blur_key = blur_key.clone();
            let meta = meta.clone(); // v0.9.4 (§66/P4a): exif_cache/exif_requested via PerShotMeta; v0.8.89: + exif_retry
            Rc::new(move |idx: usize| {
                {
                    let list = list.lock().unwrap_or_else(|e| e.into_inner());
                    if let (Some(folder), Some(shot)) = (list.index().folder_at(idx), list.get(idx)) {
                        roll.borrow_mut().changed_thumbnail(folder, &shot.name, Some(rotation.delta_of(idx)));
                    }
                }
                rotate_invalidate(
                    idx, &fast.cache, &detail.cache, &detail.order, &roi.tiles, &roi.region,
                    &film, &shown, &blur_key,
                );
                // item b: oriented dims re-request for this shot. N21: the re-request gate is
                // `!exif_cache.contains_key(&idx) && exif_requested.insert(idx)` — dropping only the
                // cached row leaves the "requested" latch set, so the re-parse never re-fires. Clear both.
                meta.exif_cache.borrow_mut().remove(&idx);
                meta.exif_requested.borrow_mut().remove(&idx);
                // v0.8.89: also drop the empty-parse retry record so the rotate re-request is immediate
                // (no leftover backoff) and gets a fresh attempt budget.
                meta.exif_retry.borrow_mut().remove(&idx);
            })
        };

        assert!(self.prepared.set(Prepared { rot_invalidate }).is_ok());
    }

    pub(crate) fn invalidator(&self) -> &Invalidate {
        &*self.prepared.get().unwrap().rot_invalidate
    }

    pub(crate) fn bind_apply_completion(&self, app: &MainWindow, shared: &Shared) {
        let roll = &shared.library.roll;
        let rot = &shared.photos.rot;
        let undo_stack = &shared.transfers.undo_stack;
        let meta = &shared.photos.meta;
        let fast = &shared.thumbnails.fast;
        let detail = &shared.render.cells.detail;
        let roi = &shared.render.cells.roi;
        let film = &shared.thumbnails.film;
        let shown = &shared.render.cells.shown;
        let blur_key = shared.glass.backdrop_key();
        let commands = &shared.photo_marks.commands;
        let folders = &shared.photos.folders;
        let review = &shared.photos.review;
        let shots = &shared.photos.shots;

        // ── v0.8.0 S2: Apply rotations — write pending manual rotations into the ORIGINAL files ──
        // Falcon's FIRST mutation of user originals. A worker-thread batch (never the UI thread) over a
        // snapshot of the pending deltas: each shot's finished-JPEG side gets an in-place 2-byte EXIF patch
        // (XMP-sidecar fallback on any anomaly), its RAW side an XMP sidecar. The whole write-safety contract
        // + its fixture battery live in `falcon_decode::apply_rotation`. Successful shots come back via
        // `apply_slot`; failed shots KEEP their delta (non-fatal, reported). See §62 / CODEBASE_REVIEW §5.
        // Tick-side application of one apply batch: clear each applied delta, re-base it to the WRITTEN
        // orientation (so under auto-orient the display is a NO-OP — no flicker/re-upload), invalidate that
        // shot's orientation caches, queue the JSON without those turns and ask the writer to say when it is on disk.
        // It returns that question with what the close reminder is told once it is answered (`JournalWait`): the
        // timer looks at the answer each tick (`apply_tick`); nothing here waits.
        let apply_rot_apply: Rc<ApplyBatch<'static>> = {
            let roll = roll.clone();
            let rot = rot.clone(); // v0.9.4 (§66/P4a): rot_acked re-baseline via rot.row().rot_acked
            let undo_stack = undo_stack.clone(); // finding #8: prune applied shots' rotation undo entries
            let meta = meta.clone(); // v0.9.4 (§66/P4a): orient_cache + exif_cache/exif_requested/exif_built via PerShotMeta
            let fast = fast.clone(); // v0.8.26 (§64): fast VRAM cache via FastTier
            let detail = detail.clone(); // v0.8.30 (§64): detail cache + LRU via DetailTier
            let roi = roi.clone(); // v0.8.31 (§64): ROI tiles + overlay via RoiZoom
            let film = film.clone(); // v0.8.32 (§64): thumbnail cache via Film
            let shown = shown.clone();
            let blur_key = blur_key.clone();
            let rotation_review = commands.clone();
            let folders = folders.clone();
            let review = review.clone();
            let shots = shots.clone();
            let awz_xr = app.as_weak();
            Rc::new(move |applied: Vec<(usize, String, u8, u8)>| {
                if applied.is_empty() {
                    return None;
                }
                // v0.8.128 (A1.2): the DURABLE half — subtract the written delta (finding #6: only the
                // delta we snapshotted, so a rotate made after the plan snapshot survives as a fresh
                // residual), re-base to the written orientation (v0.8.102: `new_base` is in RESIDUAL
                // terms, the same units `rot.base` holds), and prune the applied shots' rotation undo
                // entries (finding #8) — now `support::rebase_only`, because the shutdown tail must run
                // exactly this and NOTHING else. It returns the shots whose EFFECTIVE display turns
                // moved, which is the only thing the pixel-tier eviction below was ever gated on.
                let moved = support::rebase_only(&rot, &undo_stack, &applied);
                for (idx, name, _, _) in &applied {
                    let idx = *idx;
                    if let Some(folder) = review.index().folder_at(idx) {
                        roll.borrow_mut().changed_thumbnail(folder, name, Some(rot.delta_of(idx)));
                    }
                    // A re-decode must re-read the NEW on-disk orientation (pixels unchanged — only the tag),
                    // so drop the cached JPG-side base + the EXIF dims row (item 3).
                    meta.orientation_written(idx);
                }
                // Apply starts with Auto-orient on. Evict only if the effective turn actually
                // moved, e.g. if the person changed the setting while the job ran.
                for idx in moved {
                    rotate_invalidate(
                        idx, &fast.cache, &detail.cache, &detail.order, &roi.tiles, &roi.region,
                        &film, &shown, &blur_key,
                    );
                }
                rotation_review.note_rotation_change(); // badges / counts / "Rotated" chip refresh
                // Queue the journal now: the applied deltas are gone from rotations_snapshot(), so the JSON
                // no longer lists them (item 5 — the delta map IS the crash-recovery journal, no separate WAL).
                // Into the open folder's own review file (the row's spelling). A batch reaches here only
                // under the generation it was planned in, so this is the folder its photos are in.
                // The one shared save, as a finished Apply asks for it (`SaveReason::ApplyFinished`): it
                // always writes, advances the baseline, and (v0.8.69, E/H2) enqueues any pending XMP
                // rating deltas AFTER the journal and BEFORE the barrier queued below.
                let row = folders.row();
                let snap = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                // The live save: the store's kept map and the writer's own text (`support::save_row_live`), so the
                // fold neither looks at the whole list nor writes the journal out on this thread.
                let saved = support::save_row_live(
                    support::SaveReason::ApplyFinished,
                    &support::RowView {
                        row: &row,
                        shots: &snap,
                        folders: review.index().folders(),
                        ratings: &review.ratings(),
                        marks: &review.marks(),
                        xmp_sync: awz_xr.upgrade().is_some_and(|a| a.get_xmp_sync()),
                    },
                    &review,
                    support::enqueue_review_snapshot,
                );
                // v0.8.36 (ITEM 1, barrier b): the sidecar/EXIF writes already fsync'd on the apply worker; the
                // selection JSON (the crash-recovery journal, with the applied deltas removed) must be durable too
                // before the "applied" toast, which must not claim success over an un-flushed journal. The barrier
                // is QUEUED here behind that JSON and its answer kept, never waited for on this thread: the result
                // and the close reminder's acknowledgement follow the answer (`apply_tick`). Past 10 seconds the
                // flush counts as not confirmed, is logged, and Apply ends, so a hung drive never wedges the app.
                let flush = (saved != support::RowSaved::NothingLoaded)
                    .then(|| support::begin_folder_flush(vec![PathBuf::from(&row.spelling)], std::time::Duration::from_secs(10)));
                Some(JournalWait { flush, turns: rot.rotations_snapshot(), row })
            })
        };

        assert!(self.apply_rot_apply.set(apply_rot_apply).is_ok());
    }
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    // THE LIBRARY'S TURNS (`roll_turns.rs`): the animated-GIF verdicts it shares with the photo view, and the photo
    // view's copy of a turn the Library's manager made ([`show_library_turns`]). Weak handles: the roll's thread-local
    // keeps this side, and it must not keep the photo view alive.
    {
        let rot = Rc::downgrade(&shared.photos.rot);
        let shots = Arc::downgrade(&shared.photos.shots);
        let meta = Rc::downgrade(&shared.photos.meta);
        let commands = Rc::downgrade(&shared.photo_marks.commands);
        let invalidate = Rc::downgrade(&shared.rotation.prepared.get().expect("bound before the wiring").rot_invalidate);
        library_rotations::wire(app, shared);
        roll_view::wire_turns_photo(roll_view::TurnsPhotoSide {
            anim: shared.render.cells.gif_animated.clone(),
            mirror: Box::new(move |turned| {
                let (Some(rot), Some(shots), Some(meta), Some(commands), Some(invalidate)) =
                    (rot.upgrade(), shots.upgrade(), meta.upgrade(), commands.upgrade(), invalidate.upgrade()) else { return };
                if show_library_turns(&rot, &shots, turned, &*invalidate) {
                    meta.exif_built.set(None);
                    commands.note_rotation_change();
                }
            }),
        });
    }
    // v0.8.0: Auto-orient (EXIF) live toggle. Update BOTH mirrors (the workers' atomic + RotState.auto,
    // which `compose` reads), then sweep every rotation-baked cache so textures re-upload at the new
    // effective turns — decode-free from RAM L2 for the fast tier (item a). Persisted via build_settings.
    {
        let set_auto_orient = shared.clone();
        app.on_set_auto_orient(move |on| {
            let ao = &set_auto_orient.photos.auto_orient;
            let rot = &set_auto_orient.photos.rot;
            let fast = &set_auto_orient.thumbnails.fast; // v0.8.26 (§64): fast VRAM cache via FastTier
            let detail = &set_auto_orient.render.cells.detail; // v0.8.30 (§64): detail cache + LRU via DetailTier
            let roi = &set_auto_orient.render.cells.roi; // v0.8.31 (§64): ROI tiles + overlay via RoiZoom
            let film = &set_auto_orient.thumbnails.film; // v0.8.32 (§64): thumbnail cache + pending via Film
            let thumb_gen = &set_auto_orient.thumbnails.thumb_gen; // v0.8.32 (§64): the monotonic arrival counter stays OUT of Film
            let shown = &set_auto_orient.render.cells.shown;
            let meta = &set_auto_orient.photos.meta; // v0.9.4 (§66/P4a): exif_cache/exif_requested/exif_built via PerShotMeta; v0.8.89: + exif_retry
            let blur_key = set_auto_orient.glass.backdrop_key();
            ao.store(on, Ordering::Relaxed);
            rot.auto.set(on);
            rotate_invalidate_all(
                &fast.cache, &detail.cache, &detail.order, &roi.tiles, &roi.region,
                film, thumb_gen, shown, blur_key,
            );
            // The flip re-orients EVERY shot, so every cached EXIF row (oriented Dimensions) is now
            // stale. Clear the caches + request latches wholesale so the settled shot re-requests
            // lazily next tick and the rest refill on visit (N21: both the row AND the "requested"
            // latch must go, or the gate never re-fires); rebuild the panel via exif_built = None.
            meta.exif_cache.borrow_mut().clear();
            meta.exif_requested.borrow_mut().clear();
            // v0.8.89: drop the empty-parse retry state too — a re-request must start fresh, not inherit
            // a stale backoff/attempt count from before the flip.
            meta.exif_retry.borrow_mut().clear();
            meta.exif_built.set(None);
            log_event(&format!("auto-orient: {}", if on { "ON" } else { "OFF" }));
        });
    }
    // Rotate one shot ±1 quarter-turn (idx -1 = current shot). Records an undo entry (prior delta),
    // refreshes caches + the EXIF panel + the Selection badges/counts (sel_gen), bumps the dirty
    // counter. Wired to the R / Shift+R keybinds AND both context menus.
    {
        let rotate_shot = shared.clone();
        // v0.8.187 (W6): the refusal's inputs — the lane's animated record, the folder generation it
        // is keyed by, and the two channels `say_edit_result` routes between.
        // v0.8.187 (X5): the spoken refusal's own de-duplication memo — (folder gen, index, when).
        // R and Shift+R are ordinary auto-repeating keys, so a held key drove one identical row per
        // repeat into the events panel. The rotate ACT needs no such guard (each press is a real,
        // separately-undoable quarter turn); a refusal is the same sentence about the same photograph
        // every time, and the second one carries no information.
        let refuse_memo: Rc<Cell<Option<(u64, usize, Instant)>>> = Rc::new(Cell::new(None));
        let awz_rot = app.as_weak();
        app.on_rotate_shot(move |idx: i32, dir: i32| {
            let rot = &rotate_shot.photos.rot;
            let shots = &rotate_shot.photos.shots;
            let current = &rotate_shot.photos.current;
            let undo_stack = &rotate_shot.transfers.undo_stack;
            let aseq_rot = &rotate_shot.act_seq; // v0.8.186 (U1)
            let rotation_review = &rotate_shot.photo_marks.commands;
            let meta = &rotate_shot.photos.meta; // v0.9.4 (§66/P4a): exif_built via PerShotMeta
            let rot_invalidate = rotate_shot.rotation.invalidator();
            let shots_ro = &rotate_shot.photos.shots; // v0.8.155 (D1b)
            let tcu_ro = &rotate_shot.notices.toast_counts_unread;
            let tleft_ro = &rotate_shot.notices.toast_left;
            let anim_ro = &rotate_shot.render.cells.gif_animated;
            let gen_ro = rotate_shot.folder_opening.generation();
            let np_ro = &rotate_shot.notices.pending;
            let sd_ro = &rotate_shot.folder_opening.memory.scanned_dir;
            // Stage 5 (map G1): a list of several folders turns through the Library's manager, each photo in its own
            // folder (`roll_turns.rs`, `photo_view_turn`), asked before the ordinary write gate that holds such a
            // list; the modal gate, the target and the GIF check below are the same.
            let several = library_open::marks_through_library();
            if !several && !library_open::permit(library_open::WriteAction::Rotation) { return; }
            // v0.8.34 (C2 belt-and-suspenders): a menu-captured index must never mutate state while a modal
            // is open — same discipline as the keyboard dispatch + delete-shot. The primary C2 fix closes the
            // menus on swap; this guarantees a stale index can't rotate even if some future vector left one open.
            let Some(a) = awz_rot.upgrade() else { return };
            if a.get_modal_open() {
                return;
            }
            let (snap, snap_ids) = shots.lock().unwrap_or_else(|e| e.into_inner()).snapshot();
            let idx = if idx < 0 { *current.borrow() } else { idx as usize };
            let Some(shot) = snap.get(idx) else { return };
            // ── v0.8.187 (W6 / X1, owner ruling D25): THE HONEST ANSWER, AT THE ONE CHOKEPOINT ───
            // Every rotate invoker in the app lands here: the R and Shift+R chords (both dispatch
            // `invoke_rotate_shot(-1, ±1)`) and the four context-menu rows (two menus × CW/CCW).
            // The menu rows ALSO grey on the PROVEN-animated half of the record
            // (`ctx-rotate-blocked`, published by `on_ctx_populate`), so a row the app already knows
            // is impossible never has to be pressed to find out. What must never happen is the
            // third thing, which is what shipped: the delta recorded, the strip tile and the EXIF
            // dims turning, the export writing a rotated file, and the animated picture on the
            // stage never moving.
            //
            // ── X1: AND THE UNKNOWN IS RESOLVED HERE RATHER THAN GUESSED ─────────────────────
            // The record is fed by the PLAYBACK LANE, which only ever sees the current shot after
            // its decode lands — so `None` (nobody has looked) was reachable through all six
            // invokers: a menu three tiles away, a Review-panel tile, and even R on the shot on
            // screen inside its own decode window. The first draft of this fix described a
            // compensating refusal at this line that did not exist; the silent wrong rotation went
            // straight through. So an unknown GIF is PROBED, synchronously and boundedly:
            // `falcon_decode::gif_is_animated` walks BLOCK STRUCTURE ONLY (no LZW, no pixel buffer)
            // and stops at the SECOND frame, so the cost is O(1) blocks and does not scale with the
            // clip. The verdict — either verdict — is memoised, so this runs at most once per GIF
            // per folder and every later press, menu populate and zoom gate reads the answer.
            //
            // A PROBE ERROR REFUSES. A truncated file, a sharing violation, a OneDrive placeholder
            // that will not open: the app does not know, so it must not record a rotation it may
            // never be able to show. The sentence says which case it is rather than blaming the
            // file's format.
            //
            // Routed through `say_edit_result` so the sentence lands as a visible EVENTS ROW while
            // the panel is open, instead of a toast painted behind it (the v0.8.184 discipline).
            // v1.0.0-rc (queue item 27, L28): THE VERDICT IS A SHARED BODY NOW. The probe, the memo
            // and the three log lines moved to `gif_rotate_verdict` unchanged, because this round adds
            // a SECOND rotate door (`on_bulk_rotate`) and a copy of this reasoning in it would be one
            // edit away from disagreeing with this one. What stays here is what is single-shot about
            // the refusal: the subject naming, the 1 s de-duplication memo, and the spoken sentence.
            let gen_now = gen_ro.load(Ordering::Relaxed);
            let verdict = gif_rotate_verdict(shot, idx, anim_ro, gen_now, RotDoor::One);
            if verdict != RotVerdict::Turn {
                // Every answer named, so a new one has to be decided here (5 October 2026, review O3).
                // `CloudOnly` is the selection door's answer and cannot reach this door; were it ever
                // to, "couldn't check" is the honest sentence — never "animated".
                let (base, why) = match verdict {
                    RotVerdict::Animated => {
                        (support::ANIMATED_ROTATE_REFUSAL, "is an animated GIF (the playback lane has no rotation)")
                    }
                    RotVerdict::Unreadable | RotVerdict::CloudOnly => {
                        (support::ANIMATED_ROTATE_UNREADABLE, "is a GIF that could not be checked")
                    }
                    RotVerdict::Turn => unreachable!("guarded by the `if` above"),
                };
                // v0.8.187 (X5): the refusal NAMES ITS SUBJECT when the target is not the photo on
                // screen — the success path has said so since v0.8.155 (D1b), and a refusal about an
                // invisible photograph is exactly as ambiguous as a silent edit to one.
                let cur_now = *current.borrow();
                let subject = (idx != cur_now).then(|| {
                    shots_ro
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .get(idx)
                        .map(|s| s.seq_stem())
                        .unwrap_or_default()
                });
                let msg = support::refusal_with_subject(base, subject.as_deref());
                log_event(&format!("rotate: refused — #{idx} {why}"));
                // v0.8.187 (X5): once per (shot, ~1 s). A held R repeated the identical row.
                let now = Instant::now();
                let fresh = support::refusal_is_fresh(
                    refuse_memo.get(),
                    gen_now,
                    idx,
                    now,
                    Duration::from_millis(support::REFUSAL_REPEAT_MS),
                );
                if fresh {
                    refuse_memo.set(Some((gen_now, idx, now)));
                    say_edit_result(
                        &a, tcu_ro, tleft_ro, np_ro, &sd_ro.borrow(), &msg, 5_000, None,
                    );
                }
                return;
            }
            if several {
                // One action with the Library's one history stamp (no photo-view entry), the photo view's copy from
                // its receipt; the same words as below.
                let quarter = if dir >= 0 { 1 } else { -1 };
                let turned = roll_view::photo_view_turn(shots, &rotation_review.store, &[idx], quarter, false, np_ro)
                    .is_some_and(|m| !m.turned.is_empty());
                if turned && idx != *current.borrow() {
                    note_offscreen_edit(&a, tcu_ro, tleft_ro, shots_ro, idx, |name| support::edit_on_subject("Rotated", name));
                }
                return;
            }
            let name = shot.name.clone();
            // The Undo step names the photo by its id (the list and its ids were read together above).
            let Some(id) = snap_ids.id_at(idx) else { return };
            let (old, _new) = rot.rotate(&rot.key(&name), idx, if dir >= 0 { 1 } else { -1 });
            push_undo_rot(undo_stack, next_act_seq(aseq_rot), &name, id, old);
            rot_invalidate(idx);
            meta.exif_built.set(None);
            rotation_review.note_rotation_change();
            // v0.8.155 (D1b): a rotate from a context menu can land on an off-screen shot, and the
            // rotation is invisible until the photographer navigates to it. `idx` is resolved above
            // (the -1 = current form is already folded in), so this compares the RESOLVED target.
            if idx != *current.borrow() {
                note_offscreen_edit(&a, tcu_ro, tleft_ro, shots_ro, idx, |name| support::edit_on_subject("Rotated", name));
            }
        });
    }
    // ── v1.0.0-rc (queue item 27, sheet 2.1 B2 b, OWNER RULING): ROTATE ACTS ON ALL SELECTED ──────
    // "Rotate acts on all selected with one Undo for the batch and a note for skipped animated GIFs."
    //
    // Index-free, like `bulk-mark` and `copy-selected`: the subject IS the selection. The gate is
    // re-asked HERE (`bulk_actions_allowed`), as every bulk door re-asks it — a menu row's enablement
    // can be one populate stale, so the answer that matters is the one taken at click time (L21/L26).
    //
    // ONE undo entry, ONE `sel_gen` bump, ONE `exif_built` reset, ONE sentence, ONE log line. The GIF
    // verdict is `gif_rotate_verdict`, the SAME body the single door asks — never `AnimatedGifs::is`,
    // which answers "not blocked" for a GIF nobody has probed and would let a batch record a rotation
    // it can never show.
    {
        let shots_br = shared.photos.shots.clone();
        let ss = shared.review_selection.select_set.clone();
        let undo_br = shared.transfers.undo_stack.clone();
        let aseq_br = shared.act_seq.clone();
        let rotation_review = shared.photo_marks.commands.clone();
        let meta_br = shared.photos.meta.clone();
        let bulk_rotate = shared.clone();
        let awz_br = app.as_weak();
        let photo_gate = app.as_weak();
        app.on_bulk_rotate(move |dir: i32| {
            let rot = &bulk_rotate.photos.rot;
            let rot_invalidate_br = bulk_rotate.rotation.invalidator();
            let anim_br = &bulk_rotate.render.cells.gif_animated;
            let gen_br = bulk_rotate.folder_opening.generation();
            let tcu_br = &bulk_rotate.notices.toast_counts_unread;
            let tleft_br = &bulk_rotate.notices.toast_left;
            let np_br = &bulk_rotate.notices.pending;
            let sd_br = &bulk_rotate.folder_opening.memory.scanned_dir;
            // Stage 5 (map G1): a list of several folders turns through the Library's manager, as the single door.
            let several = library_open::marks_through_library();
            if !several && !library_open::permit(library_open::WriteAction::Rotation) { return; }
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            let Some(a) = awz_br.upgrade() else { return };
            if a.get_modal_open() {
                return;
            }
            if !support::bulk_actions_allowed(ss.borrow().len(), a.get_compare(), a.get_immersive()) {
                return;
            }
            let targets = support::bulk_targets(&ss.borrow());
            let (snap, snap_ids) = shots_br.lock().unwrap_or_else(|e| e.into_inner()).snapshot();
            let gen_now = gen_br.load(Ordering::Relaxed);
            let cw = dir >= 0;
            let (mut animated, mut unreadable, mut cloud) = (0usize, 0usize, 0usize);
            // Each turn names its photo by id, for the one Undo step of the batch.
            let mut turns: Vec<(String, identity::ShotId, u8)> = Vec::new();
            // On a list of several folders: the places the verdict lets turn, for the Library's one action.
            let mut eligible: Vec<usize> = Vec::new();
            for &i in &targets {
                // A stale index (a rescan retired the photograph between the populate and the click) is
                // dropped rather than aborting the batch — the bulk copy door's own rule.
                let (Some(shot), Some(id)) = (snap.get(i), snap_ids.id_at(i)) else { continue };
                match gif_rotate_verdict(shot, i, anim_br, gen_now, RotDoor::Selection) {
                    RotVerdict::Turn if several => eligible.push(i),
                    RotVerdict::Turn => {
                        let name = shot.name.clone();
                        let (old, _new) = rot.rotate(&rot.key(&name), i, if cw { 1 } else { -1 });
                        rot_invalidate_br(i);
                        turns.push((name, id, old));
                    }
                    RotVerdict::Animated => animated += 1,
                    RotVerdict::Unreadable => unreadable += 1,
                    RotVerdict::CloudOnly => cloud += 1,
                }
            }
            if several {
                // ONE Library action (its one history stamp; no photo-view entry), the photo view's copy from its
                // receipts, and the same sentence; a batch that turned nothing only because folders refused says
                // their notice alone.
                let marked = (!eligible.is_empty())
                    .then(|| roll_view::photo_view_turn(&shots_br, &rotation_review.store, &eligible, if cw { 1 } else { -1 }, true, np_br))
                    .flatten();
                let turned = marked.as_ref().map_or(0, |m| m.turned.len());
                if turned == 0 && animated + unreadable + cloud == 0 && marked.as_ref().is_some_and(|m| !m.refused.is_empty()) {
                    return;
                }
                let sentence = support::bulk_rotate_sentence(turned, cw, animated, unreadable, cloud);
                log_event(&format!(
                    "bulk-rotate (several folders): {} ({} targets)",
                    support::bulk_rotate_sentence_english(turned, cw, animated, unreadable, cloud), // logs stay English
                    targets.len()
                ));
                let seq = if turned == 0 { None } else { library_marks::undo_top() };
                say_edit_result(&a, tcu_br, tleft_br, np_br, &sd_br.borrow(), &sentence, 5_000, seq);
                return;
            }
            let seq = next_act_seq(&aseq_br);
            support::push_undo_bulk_rot(&undo_br, seq, turns.clone());
            if !turns.is_empty() {
                meta_br.exif_built.set(None);
            }
            rotation_review.note_rotation_change();
            let sentence = support::bulk_rotate_sentence(turns.len(), cw, animated, unreadable, cloud);
            log_event(&format!(
                "bulk-rotate: {} ({} targets)",
                support::bulk_rotate_sentence_english(turns.len(), cw, animated, unreadable, cloud), // logs stay English
                targets.len()
            ));
            // NO ask-first toast: a rotation states its own direction and ONE Ctrl+Z reverts the batch.
            // (The digits ask because a bulk RATING's direction is decided at press time — see
            // `bulk_rate_target` — which does not apply here.)
            say_edit_result(
                &a,
                tcu_br,
                tleft_br,
                np_br,
                &sd_br.borrow(),
                &sentence,
                5_000,
                if turns.is_empty() { None } else { Some(seq) },
            );
        });
    }
    // v0.8.0: Discard rotations (confirm-kind 4) — clear every manual delta for the folder, invalidate
    // each affected shot's rotation-baked caches, and drop the now-dangling rotation undo entries (cull
    // history survives). NON-undoable: the confirm dialog is the guard (a bulk re-add would need N undo
    // entries; the JSON persists so nothing is silently lost either way). The next flush writes the
    // now-empty rotations map. Image files are never touched (that is stage 2's EXIF/XMP writer).
    {
        let discard_rotations = shared.clone();
        let awz = app.as_weak();
        let photo_gate = app.as_weak();
        app.on_discard_rotations(move || {
            let rot = &discard_rotations.photos.rot;
            let rot_invalidate = discard_rotations.rotation.invalidator();
            let meta = &discard_rotations.photos.meta; // v0.9.4 (§66/P4a): exif_built via PerShotMeta
            let rotation_review = &discard_rotations.photo_marks.commands;
            let undo_stack = &discard_rotations.transfers.undo_stack;
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            if !library_open::permit(library_open::WriteAction::Rotation) { return; }
            let idxs = rot.clear_all_deltas();
            for idx in &idxs {
                rot_invalidate(*idx);
            }
            {
                let mut s = undo_stack.borrow_mut();
                // v1.0.0-rc (item 27): a grouped rotation goes with them — every delta it could
                // restore has just been cleared, so it is dropped WHOLE (see `UndoEntry::BulkRot`).
                // v1.0.0-rc TAIL (skeptic R2): the term is `support::act_is_a_rotation` so a ROW can
                // call the same expression this line does — spelled inline here, it had none.
                s.undo.retain(|a| !support::act_is_a_rotation(a));
                s.redo.retain(|a| !support::act_is_a_rotation(a));
            }
            if !idxs.is_empty() {
                meta.exif_built.set(None);
                rotation_review.note_rotation_change();
            }
            if let Some(a) = awz.upgrade() {
                a.set_confirm_kind(0); // close the confirm modal (instant op — no sel-busy)
            }
        });
    }
    {
        let apply_rotations_ask = shared.clone();
        let awz = app.as_weak();
        app.on_apply_rotations_ask(move || {
            let shots = &apply_rotations_ask.photos.shots;
            let rot = &apply_rotations_ask.photos.rot;
            let agreed = &apply_rotations_ask.rotation.apply_cloud_agreed;
            let cur_dir = &apply_rotations_ask.folder_opening.memory.cur_dir; // safety round review R2: the folder Apply acts on
            if !library_open::permit(library_open::WriteAction::Rotation) { return; }
            // Safety round review R2 (1 November, owner: grey it out): while this folder's review file
            // couldn't be read, Apply isn't asked (its button is faded too); the confirm never opens.
            if support::apply_rotations_waits(&cur_dir.borrow()) {
                return;
            }
            if !rot.auto.get() {
                agreed.borrow_mut().clear();
                if let Some(a) = awz.upgrade() {
                    library_rotations::review_folder(&a, &apply_rotations_ask);
                }
                return;
            }
            let snap = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let plans = support::rotation_apply_plans(rot, &snap);
            let cloud: HashSet<PathBuf> = plans
                .iter()
                .flat_map(|(_, _, plan)| falcon_decode::rotation_reads(plan))
                .filter(|p| falcon_decode::file_is_cloud_placeholder(p))
                .map(Path::to_path_buf)
                .collect();
            if !cloud.is_empty() {
                log_event(&format!("rotation apply: {} cloud-only file(s) would be downloaded — asking", cloud.len()));
            }
            let notice = review_selection::cloud_download_notice(cloud.len()); // "" for none: the line unmounts
            *agreed.borrow_mut() = cloud;
            if let Some(a) = awz.upgrade() {
                apply_rotations_ask.confirm_dialog.tell_apply(notice);
                confirm_dialog::ask(&a, &apply_rotations_ask.confirm_dialog, confirm_dialog::ConfirmKind::ApplyRotations);
            }
        });
    }
    {
        // The Apply worker: build the plan snapshot on the UI thread (RotState is UI-thread only), then
        // patch off-thread. Progress via the export-progress counters (N/M); its result is left for the timer
        // (`ApplyEnd`), which posts it into sel_status_slot once the journal is written.
        let apply_rotations = shared.clone();
        let apply_slot = shared.photos.rot.apply_slot.clone(); // v0.9.4 (§66/P4a): the worker→tick hand-off, now a RotState field
        let start_shared = shared.clone();
        let start_window = app.as_weak();
        let start = move |msg: &str| transfers::try_start(&start_window, &start_shared, msg);
        let awz = app.as_weak();
        app.on_apply_rotations(move || {
            let shots = &apply_rotations.photos.shots;
            let rot = &apply_rotations.photos.rot;
            let cur_dir = &apply_rotations.folder_opening.memory.cur_dir;
            let slot = &apply_rotations.transfers.result;
            let busy = &apply_rotations.transfers.busy;
            let generation = apply_rotations.folder_opening.generation(); // finding #5: pin the folder gen into the batch
            let op_cancel_ap = &apply_rotations.transfers.cancel; // fix round 1 (CS-32): the quit latch, polled per photo
            let applying = &apply_rotations.rotation.applying_rotations; // fix round 1 (F13-apply-4): the sort picks' switch
            let apply_agreed = &apply_rotations.rotation.apply_cloud_agreed; // the cloud-only round: the ask's answer
            let Some(a) = awz.upgrade() else { return };
            if a.get_opening_photo() { return; }
            if a.get_confirm_kind() != confirm_dialog::ConfirmKind::ApplyRotations as i32 { return; }
            if !library_open::permit(library_open::WriteAction::Rotation) { return; }
            let dir = cur_dir.borrow().clone();
            // Safety round review R2 (1 November, owner: grey it out): the same answer as the button and
            // the ask, so a confirm left open writes nothing to a photo whose review file can't take
            // the save that follows; it just closes.
            if !rot.auto.get() || support::apply_rotations_waits(&dir) {
                a.set_confirm_kind(0);
                return;
            }
            let snap = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
            // Pin the folder generation with the plan snapshot — the drain drops the batch if a folder
            // swap bumps this before it lands (finding #5).
            let apply_gen = generation.load(Ordering::Relaxed);
            // v0.8.103 (V1): the plan is three fields and no shot. v0.8.102 carried the whole `Shot`
            // so the worker could re-probe `decoder_consumed_turns` (three file opens per rotated
            // shot, one of them a COM decoder open for a HEIC) — and a probe that failed degraded
            // silently to 0, re-basing that shot a quarter-turn past what the user saw. The apply
            // path now derives the number from `base_turns` and the value it composes on, so there is
            // nothing to probe, nothing to clone, and no failure mode off the UI thread.
            // 2026-10-28 (the cloud-only round): built by the one function the ask uses too.
            let plans = support::rotation_apply_plans(rot, &snap);
            // …and the files the user agreed to download when the ask counted them (owner answer 10).
            let agreed = std::mem::take(&mut *apply_agreed.borrow_mut());
            if plans.is_empty() || dir.is_empty() {
                a.set_confirm_kind(0);
                return;
            }
            if !start(i18n::tr("Applying rotations…")) {
                return; // another op already running
            }
            // Fix round 1 (1 November, F13-apply-4): the sort picks grey from this instant (the tick
            // re-derives the property from the atomic after that). The guard is made here, so even a
            // spawn that never runs lowers the switch, and moved into the worker below.
            applying.store(true, Ordering::SeqCst);
            a.set_applying_rotations(true);
            let applying_guard = support::FlagGuard(applying.clone());
            // Feedback matches the sibling Selection batch ops (copy/move): the "Applying rotations…"
            // toast + sel-busy dim while the worker runs, then the result line. NOT the export-progress
            // card (that gates the web-export sheet); the op is a handful of 2-byte patches — near-instant.
            let (slot, busy, apply_slot) = (slot.clone(), busy.clone(), apply_slot.clone());
            let writes = library_persistence::sessions()
                .map(|saving| saving.borrow().jpeg_writes.clone())
                .unwrap_or_default();
            let cancel = op_cancel_ap.clone();
            let end = apply_rotations.rotation.apply_end.clone();
            std::thread::spawn(move || {
                // Drop guard clears sel_busy (+ a failure banner) even if the worker panics. kind = -1:
                // an in-place write-back has no result folder to "reveal".
                let guard = OpGuard { busy: busy.clone(), slot: slot.clone(), kind: -1, origin: None };
                // Fix round 1: bound after `guard`, so it drops first — the sort switch is down
                // before `sel_busy` lets another Apply raise it again.
                let applying = applying_guard;
                let mut applied: Vec<(usize, String, u8, u8)> = Vec::new();
                let mut failed: Vec<String> = Vec::new();
                let mut cloud_now = 0usize; // the cloud-only round (owner answer 11)
                for (i, (idx, name, plan)) in plans.iter().enumerate() {
                    // Fix round 1 (1 November, CS-32): Falcon is quitting (any route, both platforms;
                    // the save sequence raises the latch, then waits for this worker). Stop before
                    // this photo's first read; its turn and the rest stay pending, and the photos
                    // already written are published, so the shutdown's drain takes every one.
                    if cancel.load(Ordering::SeqCst) {
                        log_event(&format!(
                            "rotation apply: stopped for quit — {} photo(s) not written, their turns stay pending",
                            plans.len() - i
                        ));
                        break;
                    }
                    // 2026-10-28 (the cloud-only round, owner answer 11): THE LAST LOOK BEFORE THE
                    // FIRST READ. A file made online-only after the user's answer, and not among the
                    // files they agreed to download, is not read: the photo is skipped (its turn
                    // stays pending) and the result says so.
                    let freed = support::rotation_freed_files(
                        &falcon_decode::rotation_reads(plan), &agreed, falcon_decode::file_is_cloud_placeholder,
                    );
                    if freed > 0 {
                        cloud_now += freed;
                        log_event(&format!("rotation apply {name}: skipped — {freed} file(s) only in the cloud now, not agreed to download"));
                        continue;
                    }
                    // v0.8.102 (the F1/F2 RED) / v0.8.103 (V1): `apply_rotation` reports
                    // `new_base_turns` in the app's OWN residual terms — it derives the turns the
                    // platform decoder already consumed from `base_turns` and the absolute value it
                    // composes on, so nothing is probed here and the "Apply is a visual no-op under
                    // auto-orient" invariant holds for HEIC without a per-shot file read.
                    let rep = writes.apply_photo(plan);
                    log_event(&format!(
                        "rotation apply {name}: finished={:?} raw={:?} ok={}",
                        rep.finished_action, rep.raw_action, rep.ok
                    ));
                    if rep.ok {
                        // Carry the SNAPSHOTTED delta we just wrote (finding #6) so the drain subtracts
                        // exactly that, preserving any rotate the user made after the snapshot.
                        //
                        // v0.9.61 (A1.1 — THE LOAD-BEARING FIX): published HERE, one shot at a time,
                        // the instant its bytes are on disk. It used to be handed over once at the
                        // END of the batch, which meant the delta map (the crash-recovery journal)
                        // still listed every shot the worker had ALREADY written: a ⌘Q, a crash, a
                        // kill or a folder swap anywhere inside the batch left the whole batch's
                        // deltas recorded against files that no longer needed them, and the next
                        // Apply rotated them a SECOND time. Per-shot publishing shrinks that
                        // unrecoverable window from "the whole batch" to "the shot in flight".
                        applied.push((*idx, name.clone(), rep.new_base_turns, plan.delta & 3));
                        support::publish_applied(
                            &apply_slot,
                            apply_gen,
                            (*idx, name.clone(), rep.new_base_turns, plan.delta & 3),
                        );
                    } else {
                        let reasons: Vec<String> = [&rep.finished_action, &rep.raw_action].into_iter()
                            .filter_map(|action| match action {
                                falcon_decode::SideAction::Failed(reason) => Some(support::rotation_failure_message(reason)),
                                _ => None,
                            }).collect();
                        failed.push(format!("{name}: {}", reasons.join("; ")));
                    }
                }
                // The result is LEFT, not posted: the last photos handed back are not folded yet and their journal
                // is not written. The timer posts it, and lets the two guards go, after the writer's answer.
                let msg = support::rotation_apply_line(applied.len(), &failed, cloud_now);
                end.park(ApplyHeld { result: (msg, OpSeverity::from_err(!failed.is_empty()), -1, None), applying, busy: guard });
            });
        });
    }
}

/// THE PHOTO VIEW'S COPY OF A LIBRARY TURN (`roll_turns.rs`, `shown`; map G2, risk R7): on a list of several folders,
/// each turned photo's place in the list takes the journal's new value into the photo view's display turns
/// (`RotState::show_turn`, what the stage, the strip, the grid and the Review panel read), and only THEN are that
/// place's pictures invalidated, because the invalidation writes the value it reads into the roll's index. One pass over
/// the list for the whole batch; the list's lock is released before the invalidation takes it. Whether a place changed.
pub(crate) fn show_library_turns(rot: &RotState, shots: &Mutex<identity::LiveList>, turned: &[(identity::FolderIx, String, u8)],
    invalidate: &dyn Fn(usize)) -> bool {
    let wanted: HashMap<(identity::FolderIx, &str), u8> = turned.iter().map(|(f, n, t)| ((*f, n.as_str()), *t & 3)).collect();
    let places: Vec<usize> = {
        let list = shots.lock().unwrap_or_else(|e| e.into_inner());
        let index = list.index().clone();
        list.iter().enumerate().filter_map(|(i, shot)| {
            let turns = *wanted.get(&(index.folder_at(i)?, shot.name.as_str()))?;
            (rot.delta_of(i) != turns).then(|| {
                rot.show_turn(i, turns);
                i
            })
        }).collect()
    };
    for &i in &places {
        invalidate(i);
    }
    !places.is_empty()
}

/// The photo view shown again after the Library (`library_bridge::frame_mount`): a list of one folder took its folder
/// back with the turns made in the roll (`library_persistence::resume_photo` rewrites the display turns), so each place
/// whose display turn moved since `before` has its pictures invalidated at its new turn.
pub(crate) fn turns_moved(shared: &Shared, before: &HashMap<usize, u8>) {
    let rot = &shared.photos.rot;
    let moved: Vec<usize> = {
        let now = rot.delta_idx.borrow();
        now.iter().filter(|(place, turns)| before.get(place) != Some(turns)).map(|(place, _)| *place)
            .chain(before.keys().filter(|place| !now.contains_key(place)).copied())
            .collect()
    };
    let invalidate = shared.rotation.invalidator();
    for &place in &moved {
        invalidate(place);
    }
    if !moved.is_empty() {
        shared.photos.meta.exif_built.set(None);
        shared.photo_marks.commands.note_rotation_change();
    }
}

pub(crate) fn frame(frame: &Frame<'_>, gen_t: &AtomicU64) {
    let apply_slot_t = &frame.shared.photos.rot.apply_slot; // v0.8.0 S2 / v0.9.4: drain applied rotations (rot.apply_slot)
    let state = &frame.shared.rotation;
    let apply_rot_apply_t = &**state.apply_rot_apply.get().unwrap();

    // v0.8.0 S2) apply whatever the rotation write-back worker has published SO FAR: for each shot it
    // patched, clear its delta, re-base it to the written orientation, invalidate its orientation
    // caches + flush JSON. v0.9.61 (A1.1): the worker publishes PER SHOT now, so this drains
    // incrementally while the batch is still running and the journal shrinks continuously instead of
    // in one lump at the end.
    //
    // finding #5: drop a batch whose folder generation no longer matches — a folder swap landed
    // between this batch's plan snapshot and here, so its (idx, name, base) belong to the OLD folder.
    //
    // v0.8.128 (A1.1): THE OLD JUSTIFICATION FOR THAT DROP WAS FALSE and is deleted. It read
    // "Dropping is safe: … the OLD folder's JSON still lists their deltas … and the next Apply on
    // that folder re-converges via the patcher's CAS/idempotency (a file already at target = no
    // write, delta cleared benignly)". There is no such CAS: `apply_rotation` composes base + delta
    // and writes the result, and on a later visit the base is re-read from a file that ALREADY
    // carries the turn — so a still-listed delta rotates the user's photograph a SECOND time.
    // Dropping is safe only because the OUTGOING folder's entries are now drained and persisted
    // BEFORE the swap discards them (see `flush_old`), which makes this arm a guard against
    // cross-folder mutation rather than a silent discard of finished work.
    //
    // `try_lock` is deliberate HERE (unlike the swap + exit drains, which use `lock()`): a tick
    // that loses the race retries 16 ms later, and the UI thread must never block on the worker.
    //
    // The fold's journal is written by the writer thread and its answer looked at here once a tick; the worker's
    // result is posted after it. The three steps and their order: `apply_tick`.
    apply_tick(&state.apply_end, &state.journal_wait, apply_slot_t, gen_t.load(Ordering::Relaxed),
        &|| frame.shared.photos.folders.row(), Instant::now(), apply_rot_apply_t);
    // Apply and Discard over the Library: its count, its question, its job's result (`library_rotations.rs`).
    library_rotations::frame(frame);
}

/// v0.8.0: evict shot `idx`'s ROTATION-BAKED artifacts after its display turns change — the entry
/// point the stage-1b manual rotate calls (nothing calls it in 1a, where the delta map is always
/// empty; the auto_orient flag is boot-applied). EVICTED — everything whose pixels or rect were
/// baked under the old turns:
///   • the fast VRAM texture (rotated at upload) — the index re-enters `wanted`, and with RAM-L2 ON
///     re-uploads FromRam (rotation-only, decode-free; the L2 bytes are unrotated and stay valid);
///   • the detail texture — re-requested through the normal step_detail path (its bytes are not
///     RAM-cached, so this is the one re-decode; the ROI worker's full-RGB source cache is also
///     unrotated and survives, so zoom tiles re-crop without a re-decode);
///   • the ROI tiles + the shown-region latch (display rects + pixels both stale);
///   • the RAM thumb (the one CPU-rotated payload) — the filmstrip/Selection rebuild re-requests it
///     with the new delta.
/// RESET: `shown` (a 180° flip keeps dims, so the dims_changed present check alone would never
/// fire) and `blur_key` (the frosted backdrop re-composites at the new orientation). The upload
/// in-flight markers are NOT touched — landers carry their baked turns and every drain drops a
/// mismatch, then self-heals through the normal re-request paths.
///
/// F5 (thumb-refresh chain, verified end-to-end): this evicts `thumb_cache[idx]` but deliberately
/// does NOT bump `thumb_gen` itself (unlike the folder-wide `rotate_invalidate_all`, which must,
/// since it clears every cell at once with no arrival to re-trigger the strip). The single-shot path
/// self-heals through the ARRIVAL instead: the rotated shot is the current shot (always strip-visible),
/// so `need_thumb` sees it missing-from-cache + not-pending and re-requests it with the live delta
/// (`rot.delta_of`); `drain_thumbs` bumps `thumb_gen` on that landing (it bumps for EVERY current-folder
/// arrival) which is the key the filmstrip/Selection rebuilds watch. If the rotate fires while a thumb
/// is mid-flight (pending, so nothing to evict), `drain_thumbs`'s own `applied != rot.compose` guard
/// drops the stale-turns lander, frees the pending slot, bumps the gen, and the cell re-requests live.
/// WIRED (not dead): the main.rs `rot_invalidate` closure calls this (then also drops the shot's cached
/// EXIF rows so the oriented-dims panel re-requests); on_rotate_shot / undo / redo / discard drive it.
pub(crate) fn rotate_invalidate(
    idx: usize,
    cache: &RefCell<FastCache>,
    detail: &RefCell<DetailCache>,
    order: &RefCell<crate::identity::ShotQueue>,
    roi_tiles: &RefCell<Vec<RoiTile>>,
    roi_region: &RefCell<Option<RegionState>>,
    film: &Film,
    shown: &RefCell<Option<support::ShownRec>>,
    blur_key: &RefCell<BackdropKey>,
) {
    cache.borrow_mut().remove(&idx);
    detail.borrow_mut().remove(&idx);
    order.borrow_mut().retain(|&i| i != idx);
    let turned = crate::identity::live_id(idx); // the photo's tiles go, by its id
    roi_tiles.borrow_mut().retain(|t| Some(t.id) != turned);
    let region_stale = matches!(&*roi_region.borrow(), Some(rg) if rg.id == idx);
    if region_stale {
        *roi_region.borrow_mut() = None;
    }
    // Round 2b (re-check T2): a thumbnail removed here is a loss the whole-folder feeder hears.
    film.thumb_sources.borrow_mut().remove(&idx);
    if film.thumbs.borrow_mut().remove(&idx).is_some() {
        film.losses.set(film.losses.get().wrapping_add(1));
    }
    film.mipless.borrow_mut().remove(&idx);
    *shown.borrow_mut() = None;
    window_glass::invalidate_backdrop(blur_key);
}

/// v0.8.0 (item a): the FOLDER-WIDE rotation sweep for a live "Auto-orient" toggle — the effective
/// turns of EVERY shot may change at once, so evict every rotation-baked store. Mirrors
/// `rotate_invalidate` but wholesale: the fast VRAM cache re-uploads FromRam decode-free (RAM L2 is
/// UNROTATED — deliberately kept), the detail tier re-decodes on demand, thumbs re-decode (bump
/// `thumb_gen` so the strip/grid re-request them with the new compose). `frost_map` is unrotated too
/// (rotated at composite) and is kept. `shown`/`blur_key` reset so the current shot re-presents.
pub(crate) fn rotate_invalidate_all(
    cache: &RefCell<FastCache>,
    detail: &RefCell<DetailCache>,
    order: &RefCell<crate::identity::ShotQueue>,
    roi_tiles: &RefCell<Vec<RoiTile>>,
    roi_region: &RefCell<Option<RegionState>>,
    film: &Film,
    thumb_gen: &Cell<u64>,
    shown: &RefCell<Option<support::ShownRec>>,
    blur_key: &RefCell<BackdropKey>,
) {
    cache.borrow_mut().clear();
    detail.borrow_mut().clear();
    order.borrow_mut().clear();
    roi_tiles.borrow_mut().clear();
    *roi_region.borrow_mut() = None;
    film.thumbs.borrow_mut().clear();
    film.thumb_sources.borrow_mut().clear();
    film.pending.borrow_mut().clear();
    film.mipless.borrow_mut().clear();
    film.losses.set(film.losses.get().wrapping_add(1)); // round 2b (re-check T2): the whole folder refills
    thumb_gen.set(thumb_gen.get().wrapping_add(1)); // strip/grid re-request rotated thumbs
    *shown.borrow_mut() = None;
    window_glass::invalidate_backdrop(blur_key);
}


#[cfg(test)]
#[path = "rotation_controls_tests.rs"]
mod tests;

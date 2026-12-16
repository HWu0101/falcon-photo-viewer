//! Rotation: `RotState` (the turns not yet applied and the applied base, per photo), how turns compose and publish,
//! the orientation cache of decoded bases, the plan Apply rotations runs from (`rotation_apply_plans`,
//! `rotation_freed_files`), and the words of a refused or failed rotation (the animated-GIF refusals,
//! `rotation_failure_message`).
use super::*;

// ───────────────────────────── v0.8.0 — display rotation state ─────────────────────────────

/// Compose the DISPLAY turns for one shot: `(base·auto + delta) mod 4`. `base` = the EXIF-derived
/// clockwise quarter-turns of the decoded source; `auto` OFF treats it as 0 (the user disabled
/// auto-orientation); `delta` = the manual rotate (stage 1b writes it; 1a plumbs it at 0). Pure —
/// unit-tested in rotation_state_tests.rs.
pub(crate) fn compose_turns(auto: bool, base: u8, delta: u8) -> u8 {
    ((if auto { base } else { 0 }) + delta) & 3
}

/// The per-session rotation state the TICK composes display turns from (UI-thread only, like the
/// caches). `base` = EXIF base turns per shot INDEX, cached as each tier's decode result drains
/// (the workers read the file; the tick never does file I/O for it). The manual turns keyed by shot
/// FILENAME (the rating/selection key — survives re-scans) are the folder's own and live in its row
/// (`folder_table::FolderRow::rotations`, reached through `folders`); `delta_idx` = the same
/// resolved to indexes for O(1) per-tick lookups (rebuilt on folder swap). Stage 1a keeps both delta
/// maps EMPTY — the manual-rotate UI is stage 1b — but every consumer already composes through them.
pub(crate) struct RotState {
    /// The FINISHED image's base per shot — what the thumb and fast tiers decode, always (the fast
    /// tier is the JPG even in RAW mode; a RAW-only shot's embedded preview inherits the RAW's tag).
    pub(crate) base: RefCell<crate::identity::ByShot<u8>>,
    /// v0.8.183 (W8): …and the RAW's own metadata orientation, which is a DIFFERENT FACT about a
    /// different file. See [`RotState::note_base_from`] for what one map cost.
    pub(crate) base_raw: RefCell<crate::identity::ByShot<u8>>,
    pub(crate) delta_idx: RefCell<HashMap<usize, u8>>,
    /// Mirror of the persisted `auto_orient` setting (kept in lock-step with the workers' atomic).
    pub(crate) auto: Cell<bool>,
    /// v0.8.183 (W8): mirror of the RAW-develop mode, for the same reason and kept the same way —
    /// it is what decides WHICH of the two bases is the display base.
    pub(crate) raw_mode: Cell<bool>,
    /// v0.9.4 (§66/P4a): the worker→tick hand-off of APPLIED rotations, folded in from the loose
    /// `apply_slot` handle so a folder swap clears it BY CONSTRUCTION (finding #5 — an in-flight apply
    /// batch is folder-stale). `Some((folder gen, [(idx, name, new base turns, snapshotted delta)]))`
    /// while a batch is queued for the tick drain. Worker-shared → stays `Arc<Mutex>` (the apply worker
    /// clones `rot.apply_slot` out at spawn and fills it off-thread; `rot` itself never crosses the thread).
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    pub(crate) apply_slot: Arc<Mutex<Option<(u64, Vec<(usize, String, u8, u8)>)>>>,
    /// The per-folder table. Two things this state used to own are the folder's and live in its row:
    /// the manual turns by name (`FolderRow::rotations`, the on-disk journal) and the close
    /// reminder's ack (`FolderRow::rot_acked`). Every method asks for the open folder's row where it
    /// reads ([`RotState::row`]), so a turn can't be written into a folder that was left.
    folders: Rc<crate::folder_table::FolderTable>,
}

impl RotState {
    /// A rotation state over a table of its own: one row, never landed. For the units that turn
    /// photos without a window.
    #[cfg(test)]
    pub(crate) fn new(auto: bool) -> RotState {
        RotState::in_table(auto, Rc::new(crate::folder_table::FolderTable::new()))
    }

    /// The app's rotation state, over the app's per-folder table.
    pub(crate) fn in_table(auto: bool, folders: Rc<crate::folder_table::FolderTable>) -> RotState {
        RotState {
            base: RefCell::new(crate::identity::ByShot::new()),
            base_raw: RefCell::new(crate::identity::ByShot::new()),
            delta_idx: RefCell::new(HashMap::new()),
            auto: Cell::new(auto),
            raw_mode: Cell::new(false),
            apply_slot: Arc::new(Mutex::new(None)),
            folders,
        }
    }

    /// The open folder's row: its manual turns by name (`rotations`) and the close reminder's ack
    /// (`rot_acked`). Asked for at each use, never kept across a landing.
    pub(crate) fn row(&self) -> Rc<crate::folder_table::FolderRow> {
        self.folders.row()
    }

    /// The open folder's photo of this name, as a key: for the callers whose name is the open
    /// list's by construction (the list's own photo, an Undo step of this visit, a batch of this
    /// generation). The one place a bare name gets its folder.
    pub(crate) fn key(&self, name: &str) -> crate::identity::ReviewKey {
        crate::identity::ReviewKey::new(self.row().folder, name)
    }

    /// The row of the folder a key names: its journal is the one a turn of that photo belongs in.
    /// `None`: that folder has no row (it is not open), so there is no journal to read or write.
    fn row_of(&self, key: &impl TurnKey) -> Option<Rc<crate::folder_table::FolderRow>> {
        match key.folder() {
            Some(folder) => self.folders.row_of(folder),
            None => Some(self.row()),
        }
    }

    /// The manual turn recorded for a photo, by its name in its folder, 0 if none.
    pub(crate) fn delta_named(&self, key: impl TurnKey) -> u8 {
        self.row_of(&key).and_then(|row| row.rotations.borrow().get(key.name()).copied()).unwrap_or(0)
    }

    /// Folder-swap reset, BY CONSTRUCTION (v0.9.4 §66/P4a). Absorbs the FOUR rotation-domain lines
    /// `apply_scan` used to run — `clear_indexed()` (drop the per-index base + delta caches),
    /// `load_rotations()` (re-seed the manual deltas from the new folder's recorded rotations), the
    /// in-flight apply-batch clear (`apply_slot` → `None`, folder-stale), and the close-reminder ack clear
    /// (`rot_acked`, per-folder) — into ONE call at the swap chokepoint. `rots` = the new folder's recorded
    /// rotations (name-keyed); `shots` = its shot list (to resolve names → indices).
    ///
    /// The turns by name and the ack are the open folder's row's now (`folders`), and `apply_scan` lands
    /// that row before it calls this. Being in the row is not being kept: this still REPLACES the turns
    /// and CLEARS the ack at every landing, a same-folder one included, exactly as it did when both
    /// were fields here.
    ///
    /// COMPILE-TIME GUARD: opens with an EXHAUSTIVE destructure of `self` WITHOUT `..`, so any field added
    /// to `RotState` later fails to compile until this swap decides its fate. `base`/the row's turns/
    /// `delta_idx` are reset by the delegated `clear_indexed` + `load_rotations` (kept as separate methods —
    /// `clear_indexed` for the unit test, `load_rotations` for the initial folder load); `apply_slot` +
    /// the row's `rot_acked` are the swap-EXTRAs cleared here; `auto` is the persisted auto-orient mirror and is
    /// DELIBERATELY NOT swap-reset (it survives folder swaps, kept in lock-step with the workers' atomic).
    ///
    /// v0.9.61 (A1.1): RETURNS whatever was still in `apply_slot` instead of dropping it on the
    /// floor. The caller drains and rebases the outgoing folder's published shots BEFORE this runs
    /// (`flush_old`), so anything left here was published in the sliver between that drain and this
    /// call — files that ARE written but whose journal entries can no longer be rebased into the
    /// folder they belong to. That is exactly the state a log line has to name (L30): silently
    /// discarding it is how the double-rotation stayed invisible.
    #[must_use = "the discarded batch names written-but-unjournaled shots — log it"]
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    pub(crate) fn on_folder_swap(
        &self,
        rots: &BTreeMap<String, u8>,
        shots: &[Shot],
    ) -> Option<(u64, Vec<(usize, String, u8, u8)>)> {
        // The destructure IS the guard: a new field can't be added without deciding its swap fate here.
        // `base`/`base_raw`/`delta_idx` (and the row's turns by name) are handled by the two delegated methods below
        // (bound to `_` so no borrow is held across those `&self` calls); `auto` is intentionally untouched.
        //
        // v1.0 MERGE [A-1]: `raw_mode` is DELIBERATELY not reset here. It mirrors the session RAW-develop mode
        // (a persisted user toggle, re-mirrored from the workers' atomic), not per-folder state — dropping
        // the user's develop mode at a folder swap would be a behaviour change, not a hygiene fix. It sits
        // with `auto` on the survives-the-swap side of this guard.
        let Self {
            base: _,
            base_raw: _,
            delta_idx: _,
            auto: _,
            raw_mode: _,
            apply_slot,
            folders,
        } = self;
        // v0.8.0: shot indices are re-keyed — drop the per-index base cache, then REPLACE the manual deltas
        // with the new folder's recorded rotations (resolved to the new indices). Replacing (not merging) is
        // what stops folder A's deltas from bleeding into folder B.
        self.clear_indexed();
        self.load_rotations(rots, shots);
        // finding #5: drop any apply batch still queued from the OLD folder so the drain can't mutate THIS
        // folder's rot state/JSON (a batch landing AFTER this is caught by the drain's gen guard). finding #7:
        // the unapplied-rotations close-reminder ack is per-folder — clear it so a stale cross-folder residual
        // can't false-match this folder's snapshot and suppress the reminder.
        let orphaned = apply_slot.lock().unwrap_or_else(|e| e.into_inner()).take();
        folders.row().rot_acked.borrow_mut().clear();
        orphaned
    }
    /// Display turns for shot `idx` from the CACHED base of the source the DEVELOP MODE is showing —
    /// for the payload-less sites (ROI request mapping, the img-aspect anchor, FromRam enqueue) and
    /// for the full-res tier's own landing guard. 0 until some tier of that shot has drained.
    pub(crate) fn effective(&self, idx: usize) -> u8 {
        self.effective_from(idx, self.raw_mode.get())
    }
    /// Display turns composed from an EXPLICIT base — used whenever a payload is in hand (its own
    /// base always wins: a RAW+JPG pair may in principle disagree, and each tier must display what
    /// IT decoded).
    pub(crate) fn compose(&self, base: u8, idx: usize) -> u8 {
        compose_turns(
            self.auto.get(),
            base,
            self.delta_idx.borrow().get(&idx).copied().unwrap_or(0),
        )
    }
    /// The manual delta for shot `idx` (0 in stage 1a — the map is empty). Rides into the thumb /
    /// EXIF requests so those workers, which read the EXIF base themselves (the lazy worker-side
    /// rule) but must stay STATELESS w.r.t. the delta map, can finish the compose. Bit-for-bit the
    /// delta arm `compose()` uses.
    pub(crate) fn delta_of(&self, idx: usize) -> u8 {
        self.delta_idx.borrow().get(&idx).copied().unwrap_or(0)
    }
    /// Cache a FINISHED-image base orientation — the thumb and fast tiers' own truth, since both
    /// always decode the finished JPG/HEIC (or, for a RAW-only shot, its embedded preview, which
    /// inherits the RAW's tag). Bounded by the folder's shot count (1 byte each); cleared on swap.
    ///
    /// v0.8.183 (W8): this used to be "every drain calls this; last writer wins — the tiers agree on
    /// real cameras", and [`RotState::note_base_from`] is where that assumption is now stated
    /// honestly. Kept as the finished-source shorthand its two callers and every rotation row use.
    pub(crate) fn note_base(&self, idx: usize, base: u8) {
        self.base.borrow_mut().insert(idx, base);
    }

    /// v0.8.183 (W8) — **THE ONE WRITER RULE.** Cache a tier-reported base orientation, keyed to the
    /// SOURCE the tier decoded; the display base is then keyed to the develop MODE
    /// ([`RotState::effective`]).
    ///
    /// **WHY THE OLD MAP COULD NOT BE RIGHT.** `base` was one `HashMap<idx, u8>` written by three
    /// drains from TWO sources of truth: the thumb and fast drains write the finished image's EXIF
    /// (the fast tier is always the JPG, even in RAW mode), while the detail drain in RAW mode
    /// writes the RAW's own metadata orientation. On the ordinary Lightroom/Capture One export —
    /// a JPG carrying orientation 1 beside a RAW that does not — the two disagree, last writer wins,
    /// and both heavy landing guards (`turns != rot.effective(id)`) then drop the OTHER tier's frame
    /// with its in-flight mark already cleared: fully re-askable, no latch, one extra 45 MP decode
    /// per flip. Worse, the fast tier's want filter reads the same map, so a detail landing made
    /// every cached fast frame for that shot read stale at once.
    ///
    /// **AND IT FALSIFIED AN INVARIANT THIS FILE STATES.** The H3 note in `render_display::step_display` says a `DetailCache`
    /// entry is "live-turns by construction" because "every rotation mutation evicts the shot
    /// synchronously". A cross-tier `note_base` is a mutation of `effective` that evicts NOTHING — so
    /// a full-res frame baked at the RAW's orientation could stand on the stage, at the wrong
    /// rotation, with no path that ever re-checked it. That is the durable harm; the ping-pong itself
    /// settles.
    ///
    /// **THE RULE.** One slot per source, so no tier can overwrite another's truth, and one
    /// mode-keyed read for the display: RAW mode shows the RAW's tag, JPG mode the finished image's.
    /// A mode flip invalidates through the existing epoch path (`on_set_raw` bumps `det_epoch` and
    /// calls `clear_developed`), so nothing cached under the old mode's base survives it. For a
    /// RAW-less shot in RAW mode the two slots hold the same number by construction, which is why
    /// the writer needs only the MODE and not a per-shot probe.
    ///
    /// FALSIFIER (L28): route both sources into one slot and the RAW+JPG row reddens — the fast
    /// tier's own frame reads stale the instant the full-res lands; make [`RotState::effective`]
    /// prefer the finished slot in RAW mode and the stage shows the JPG's orientation over the RAW
    /// the mode says it is developing.
    pub(crate) fn note_base_from(&self, idx: usize, base: u8, from_raw: bool) {
        if from_raw {
            self.base_raw.borrow_mut().insert(idx, base);
        } else {
            self.note_base(idx, base);
        }
    }

    /// v0.8.183 (W8) — the display turns as the tier that decoded THIS SOURCE sees them: the
    /// finished image's base for the thumb/fast tiers (`from_raw = false`), the RAW's for a RAW-mode
    /// full-res. Asked by the fast tier's landing guard, its want filter and the stage's own
    /// stale-entry filter, so a frame is only ever measured against the base it was baked from.
    /// Falls back to the other slot while a source has not been read yet (a RAW-only shot, or the
    /// first tick of a folder), so it is total.
    #[must_use]
    pub(crate) fn effective_from(&self, idx: usize, from_raw: bool) -> u8 {
        let (mine, theirs) = if from_raw {
            (&self.base_raw, &self.base)
        } else {
            (&self.base, &self.base_raw)
        };
        let base = mine
            .borrow()
            .get(&idx)
            .copied()
            .or_else(|| theirs.borrow().get(&idx).copied())
            .unwrap_or(0);
        self.compose(base, idx)
    }

    /// v0.8.183 (W8): mirror of the RAW-develop mode (kept in lock-step with the workers' atomic,
    /// exactly as `auto` is), because which SOURCE the stage is showing is what decides which base
    /// is the display base.
    pub(crate) fn set_raw_mode(&self, on: bool) {
        self.raw_mode.set(on);
    }

    /// v0.8.183 (W8) — the APPLY path's re-base, and the one place a base write is about BOTH files.
    ///
    /// `apply_rotation` rewrites every side the shot has (the finished image in place or by sidecar,
    /// the RAW by its own `.xmp` composed on the RAW's own fresh embedded value) — but it reports
    /// only the FINISHED side's new base, which is what `RotApplyPlan::base_turns` was in too. So
    /// this records what the report knows and FORGETS what it does not: the RAW slot is dropped
    /// rather than guessed, and the next RAW-mode full-res decode reads the truth off the file.
    /// Until then `effective` falls back to the finished slot — which, for two files just turned by
    /// the same delta, is the same picture.
    pub(crate) fn note_base_applied(&self, idx: usize, base: u8) {
        self.base.borrow_mut().insert(idx, base);
        self.base_raw.borrow_mut().remove(&idx);
    }
    /// Folder swap: drop everything index-keyed (the row's turns by name are re-seeded per-folder by
    /// `load_rotations` right after, so a manual delta never leaks across folders — v0.8.0 1b).
    pub(crate) fn clear_indexed(&self) {
        self.base.borrow_mut().clear();
        self.base_raw.borrow_mut().clear(); // v0.8.183 (W8): both slots, by the same hand
        self.delta_idx.borrow_mut().clear();
    }
    /// v0.8.0 (1b): seed the manual deltas for a freshly-scanned folder from its selection JSON.
    /// The row's `rotations` become EXACTLY this folder's recorded rotations (in-folder AND moved-out
    /// names — the latter are preserved by being re-serialized wholesale on save, mirroring the
    /// leftovers' keep-absent-names policy, `folder_table::FolderRow::leftovers`); `delta_idx` resolves only the names present in `shots`.
    /// Replaces (not merges) so folder A's deltas can't bleed into folder B. 0-turn entries are skipped.
    pub(crate) fn load_rotations(&self, rots: &BTreeMap<String, u8>, shots: &[Shot]) {
        let row = self.row();
        let mut by_name = row.rotations.borrow_mut();
        let mut di = self.delta_idx.borrow_mut();
        by_name.clear();
        di.clear();
        for (name, &t) in rots {
            let t = t & 3;
            if t != 0 {
                by_name.insert(name.clone(), t);
            }
        }
        for (i, s) in shots.iter().enumerate() {
            if let Some(&t) = by_name.get(&s.name) {
                di.insert(i, t);
            }
        }
    }
    /// Resolve display deltas from each photo's actual row after a Library window lands. The
    /// generic per-owner journals stay writable capabilities; the installed context holds edits.
    pub(crate) fn load_window_rotations(&self, shots: &[Shot], index: &crate::identity::ShotIndex) {
        let mut deltas = self.delta_idx.borrow_mut();
        deltas.clear();
        for (i, shot) in shots.iter().enumerate() {
            if let Some(row) = index.folder_at(i).and_then(|owner|self.folders.row_of(owner)) {
                if let Some(&turn) = row.rotations.borrow().get(&shot.name) {
                    if turn & 3 != 0 { deltas.insert(i, turn & 3); }
                }
            }
        }
    }

    /// The on-disk rotation map: every recorded manual delta (in-folder + moved-out), 0-turns
    /// omitted, keyed by file NAME. Deterministically ordered (BTreeMap) so the flush's string diff
    /// is stable. This is BOTH what `save_selection` writes and what the dirty-check serializes.
    pub(crate) fn rotations_snapshot(&self) -> BTreeMap<String, u8> {
        self.row().turns_snapshot()
    }
    /// Set the manual delta for one shot in BOTH maps at once (name = the durable key, idx = the
    /// live per-folder view). A 0 REMOVES the entry (the map lists only actually-rotated shots).
    ///
    /// The name is a name IN A FOLDER ([`TurnKey`]): the turn goes into that folder's journal, never
    /// into another folder's entry of the same name. A key whose folder has no row writes nothing.
    pub(crate) fn set_delta(&self, key: impl TurnKey, idx: usize, turns: u8) {
        let Some(row) = self.row_of(&key) else { return };
        let t = turns & 3;
        row.rotations.set(key.name(), t);
        if t == 0 {
            self.delta_idx.borrow_mut().remove(&idx);
        } else {
            self.delta_idx.borrow_mut().insert(idx, t);
        }
    }
    /// The display turn of one place in the list, alone: for a list of several folders, whose turns the Library's
    /// journal holds (`rotation_controls::show_library_turns`); the rows' by-name journals stay as landed. A 0 removes
    /// the entry.
    pub(crate) fn show_turn(&self, idx: usize, turns: u8) {
        let t = turns & 3;
        if t == 0 {
            self.delta_idx.borrow_mut().remove(&idx);
        } else {
            self.delta_idx.borrow_mut().insert(idx, t);
        }
    }
    /// Apply a ±1 quarter-turn to shot (`name`,`idx`), returning `(old_delta, new_delta)` for the
    /// undo stack. `dir` = +1 CW / -1 CCW; wraps mod 4; the entry is removed when it returns to 0.
    pub(crate) fn rotate(&self, key: impl TurnKey + Copy, idx: usize, dir: i32) -> (u8, u8) {
        let old = self.delta_named(key) & 3;
        let new = (old as i32 + dir).rem_euclid(4) as u8;
        self.set_delta(key, idx, new);
        (old, new)
    }
    /// Distinct IN-FOLDER shots with a non-zero manual delta (the "Rotated" filter + chip count).
    pub(crate) fn count_rotated(&self) -> usize {
        self.delta_idx.borrow().values().filter(|&&t| t & 3 != 0).count()
    }
    /// Discard every manual delta for the CURRENT folder — returns the affected shot INDICES so the
    /// caller can invalidate each one's rotation-baked caches. Moved-out (index-less) names go too.
    pub(crate) fn clear_all_deltas(&self) -> Vec<usize> {
        let idxs: Vec<usize> = self.delta_idx.borrow().keys().copied().collect();
        self.row().rotations.borrow_mut().clear();
        self.delta_idx.borrow_mut().clear();
        idxs
    }
    /// v0.9.61 (A1.1): take whatever the apply worker has published SO FAR, leaving the slot empty.
    /// The worker appends per shot now (not once per batch), so this is called every tick AND —
    /// crucially — by the folder swap and the shutdown tail, both of which used to throw the slot
    /// away. `None` when nothing is pending. Never blocks the caller against the worker for longer
    /// than one `push`: the worker holds this mutex only to append a four-field tuple.
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    pub(crate) fn take_apply_batch(&self) -> Option<(u64, Vec<(usize, String, u8, u8)>)> {
        self.apply_slot.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

/// A photo's name for the rotation journal, WITH the folder it is a name in.
///
/// The journal is a folder's own (`folder_table::FolderRow::rotations`, keyed by the bare name, as
/// on disk), so every read and write of a turn says whose name it is: an `identity::ReviewKey`.
/// The bare `&str` form exists for the units only, whose one list is the open folder's; the app
/// cannot pass a bare name.
pub(crate) trait TurnKey {
    /// The folder the name is in; `None` (the units' bare names): the open one.
    fn folder(&self) -> Option<crate::identity::FolderIx>;
    fn name(&self) -> &str;
}

impl TurnKey for &crate::identity::ReviewKey {
    fn folder(&self) -> Option<crate::identity::FolderIx> {
        Some(self.folder)
    }
    fn name(&self) -> &str {
        &self.name
    }
}

#[cfg(test)]
impl<T: AsRef<str> + ?Sized> TurnKey for &T {
    fn folder(&self) -> Option<crate::identity::FolderIx> {
        None
    }
    fn name(&self) -> &str {
        (**self).as_ref()
    }
}

/// v0.9.61 (A1.1): the apply worker's per-shot publish. Appends one written shot to the pending
/// batch under `gen`; a slot holding a DIFFERENT generation is REPLACED rather than appended to (a
/// folder swap landed mid-batch — the drain's gen guard would drop the mixture anyway, and mixing
/// two folders' entries into one Vec would defeat that guard rather than feed it).
///
/// A free fn over the `Arc<Mutex<…>>` rather than a `RotState` method because `RotState` is an
/// `Rc` the UI thread owns: the worker clones the slot out at spawn and never sees the state.
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
pub(crate) fn publish_applied(
    slot: &Mutex<Option<(u64, Vec<(usize, String, u8, u8)>)>>,
    gen: u64,
    entry: (usize, String, u8, u8),
) {
    let mut g = slot.lock().unwrap_or_else(|e| e.into_inner());
    match g.as_mut() {
        Some((g0, v)) if *g0 == gen => v.push(entry),
        _ => *g = Some((gen, vec![entry])),
    }
}

/// v0.9.61 (A1.2): THE REBASE CORE of an applied-rotation batch — the part that must run on EVERY
/// route, including the shutdown tail where there is no UI left to update.
///
/// For each written shot it subtracts the delta the worker actually WROTE (leaving any rotate the
/// user made after the plan snapshot as a fresh pending residual — finding #6), re-bases the shot to
/// the written orientation, and finally prunes that shot's rotation undo/redo entries (finding #8 —
/// a post-Apply Ctrl+Z must not compose a stale turn onto the re-based orientation). Returns the
/// indices whose EFFECTIVE display turns moved, so a caller that owns pixel caches can invalidate
/// exactly those (under auto-orient the effective turns do NOT move — apply is a visual no-op).
///
/// WHY IT IS A FUNCTION: the exit tail must not run the tick's full closure. That closure also drops
/// GPU/EXIF caches nothing will read again, calls `save_selection` itself and takes a SECOND
/// `writer_barrier` — worst case 30 s of exit on a hung drive, to do work whose only durable output
/// the tail's own flush produces one line later. This is the durable half, alone; the tick keeps its
/// UI half and calls this for the rest, so the two can never diverge.
pub(crate) fn rebase_only(
    rot: &RotState,
    undo_stack: &RefCell<UndoRedo>,
    applied: &[(usize, String, u8, u8)],
) -> Vec<usize> {
    let mut moved: Vec<usize> = Vec::new();
    for (idx, name, new_base, snap_delta) in applied {
        let idx = *idx;
        // `effective` already folds the live auto-orient flag, so before/after tells us whether the
        // DISPLAY actually moves.
        let old_eff = rot.effective(idx);
        let residual = rot.delta_of(idx).wrapping_sub(*snap_delta) & 3;
        // The batch is of the list on screen (its generation was checked by the caller), so its
        // names are the open folder's.
        rot.set_delta(&rot.key(name), idx, residual); // 0 removes the entry; residual keeps it pending
        rot.note_base_applied(idx, *new_base); // v0.8.183 (W8): both sides moved; only one is known
        if rot.effective(idx) != old_eff {
            moved.push(idx);
        }
    }
    if !applied.is_empty() {
        let applied_names: std::collections::HashSet<&str> =
            applied.iter().map(|(_, n, _, _)| n.as_str()).collect();
        undo_stack.borrow_mut().forget_applied_turns(|name, _| applied_names.contains(name));
    }
    moved
}

/// Map a worker-read raw EXIF orientation to base turns, logging the mirrored-variant drop ONCE per
/// session (Falcon honors the rotation component only; flips are out of scope).
pub(crate) static MIRROR_LOGGED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
pub(crate) fn note_orientation(o: Option<u32>) -> u8 {
    let o = o.unwrap_or(1);
    if falcon_decode::orientation_is_mirrored(o) && !MIRROR_LOGGED.swap(true, Ordering::Relaxed) {
        log_event(&format!(
            "orientation: mirrored EXIF value {o} seen — mirroring dropped, rotation honored (once-per-session note)"
        ));
    }
    falcon_decode::orientation_to_turns(o)
}

/// F2b (CODEBASE_REVIEW_2026-07 §5 defect #1 / perf §4.4): a worker-visible per-shot cache of the
/// JPG/finished-side EXIF base orientation (turns 0..3). v0.8.0 made every fast/thumb/EXIF decode
/// re-open the file + re-parse EXIF for the orientation — uncached across re-decodes and unshared
/// across tiers (an ~18-way per-decode `File::open` + kamadak parse). This caches it so the disk read
/// happens ONCE per shot per folder; later decodes/tiers read the slot and skip the read entirely.
/// Slot values: -1 = unknown (unread), 0..3 = cached turns. `gen`-keyed so a stale-folder worker
/// neither reads nor writes it; re-seeded (resized) on folder swap. Only the JPG/finished side is
/// shared here — the detail tier's RAW-side read (in RAW mode) stays direct, since a RAW+JPG pair may
/// carry disagreeing orientations (the RAW-ungated base semantics the tick's `compose` gates are
/// untouched). A plain `Mutex<Vec<i16>>` (not `Vec<AtomicI16>`) matches the crate's uniform lock
/// style and the folder-swap resize needs an exclusive point anyway; the lock is an O(1) slot access,
/// never held across the file read (the workers already take short per-decode `shots`/`pump` locks).
pub(crate) struct OrientCache {
    gen: u64,
    base: Vec<i16>,
}

impl OrientCache {
    pub(crate) fn new() -> OrientCache {
        OrientCache { gen: u64::MAX, base: Vec::new() }
    }
    /// Folder swap: re-seed for `len` shots under generation `gen` (every slot unknown = -1).
    pub(crate) fn reset(&mut self, gen: u64, len: usize) {
        self.gen = gen;
        self.base.clear();
        self.base.resize(len, -1);
    }
    /// v0.8.0 S2: mark one shot's cached base UNKNOWN so the next fast/thumb decode re-reads the file's
    /// orientation. Called after Apply rewrites a shot's on-disk EXIF Orientation — the pixels are
    /// unchanged (a 2-byte tag patch), so a stale cached base would otherwise re-note the OLD orientation
    /// on the next re-decode and mis-display the shot. Gen-agnostic: setting the slot to -1 defeats the
    /// hit check under any generation; the next miss re-fills it correctly.
    pub(crate) fn invalidate(&mut self, idx: usize) {
        if let Some(slot) = self.base.get_mut(idx) {
            *slot = -1;
        }
    }
    /// v0.9.4: read-only accessors for the `PerShotMeta` swap-contract test (meta.rs) — prove `reset`
    /// re-stamped the generation, resized the slot vector, and left every slot unknown.
    #[cfg(test)]
    pub(crate) fn gen_for_test(&self) -> u64 {
        self.gen
    }
    #[cfg(test)]
    pub(crate) fn len_for_test(&self) -> usize {
        self.base.len()
    }
    #[cfg(test)]
    pub(crate) fn all_unknown_for_test(&self) -> bool {
        self.base.iter().all(|&v| v < 0)
    }
}

/// The pure hit-decision: `Some(turns)` when the cache holds a live value for this shot (matching gen
/// AND a filled `>= 0` slot), else `None` (must read from disk). Split out so the gen/slot discipline
/// is unit-testable without a `Shot` or a file.
fn orient_cache_hit(cache_gen: u64, slot: Option<i16>, req_gen: u64) -> Option<u8> {
    if cache_gen == req_gen {
        if let Some(v) = slot {
            if v >= 0 {
                return Some(v as u8);
            }
        }
    }
    None
}

/// The cached JPG/finished-side base-orientation turns (0..3) for shot `idx` under generation `gen`.
/// A HIT returns without touching the disk; a MISS reads once (via the bounded kamadak reader inside
/// `read_orientation`) and fills the slot. A gen/range mismatch (a folder swap raced the worker) reads
/// direct without caching. The lock is a SHORT O(1) critical section — never held across the file read.
pub(crate) fn cached_base_jpg(cache: &Mutex<OrientCache>, idx: usize, gen: u64, shot: &Shot) -> u8 {
    cached_base_from(cache, idx, gen, || falcon_decode::roll_thumb::local_base_orientation(shot))
}

pub(crate) fn cached_base_from(cache: &Mutex<OrientCache>, idx: usize, gen: u64, read: impl FnOnce() -> Option<u32>) -> u8 {
    {
        let c = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = orient_cache_hit(c.gen, c.base.get(idx).copied(), gen) {
            return hit; // HIT — no disk read
        }
    }
    // MISS (or gen/range mismatch): read from disk WITHOUT holding the lock (note_orientation still
    // logs the mirrored-variant note once, exactly as the direct call sites did).
    let b = note_orientation(read());
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    if c.gen == gen {
        if let Some(slot) = c.base.get_mut(idx) {
            *slot = b as i16;
        }
    }
    b
}

/// THE RESULT LINE of Apply rotations, one composition for the photo view's run (`rotation_controls.rs`) and the
/// Library's (`library_rotations.rs`): how many photos were written, the ones that failed, each as its caller names it,
/// and the files skipped because they are only in the cloud now.
pub(crate) fn rotation_apply_line(written: usize, failed: &[String], cloud_now: usize) -> String {
    let head = if failed.is_empty() {
        tr_format!("rotation apply: {written} written", written = written)
    } else {
        tr_format!(
            "rotation apply: {written} written, {failed} failed ({names})",
            written = written,
            failed = failed.len(),
            names = failed.join(", ")
        )
    };
    head + &super::clause_cloud_now(cloud_now)
}

/// Render structured decoder failures here, where the active language is available.
pub(crate) fn rotation_failure_message(failure: &falcon_decode::RotationFailure) -> String {
    use crate::i18n::tr;
    use falcon_decode::RotationFailureReason as Reason;
    let reason = match &failure.reason {
        Reason::ReadOnly => tr("rotation target is read-only").to_string(),
        Reason::NotFile => tr("rotation path is not a file").to_string(),
        Reason::NotDirectory => tr("rotation parent is not a directory").to_string(),
        Reason::InvalidPath => tr("rotation path contains NUL").to_string(),
        Reason::SidecarUnrecognised => tr("existing sidecar structure unrecognised — not modified").to_string(),
        Reason::SidecarTooLarge => tr("existing sidecar exceeds the 4 MB read cap — not modified").to_string(),
        Reason::SidecarNotUtf8 => tr("existing sidecar is not valid UTF-8 — not modified").to_string(),
        Reason::Verify { target, found: Some(found) } => tr_format!(
            "rotation verification failed: read {found}, expected {target}", found = found, target = target),
        Reason::Verify { target, found: None } => tr_format!(
            "rotation verification failed: orientation unreadable, expected {target}", target = target),
        Reason::Io(error) => tr_format!("rotation I/O failed: {error}", error = error),
    };
    tr_format!("{path}: {reason}", path = failure.path.display(), reason = reason)
}

/// ── v0.8.187 (W6, owner ruling D25): THE ANIMATED-GIF ROTATION REFUSAL, IN ONE PLACE ────────────
///
/// The owner's words were "honest telling the user that rotating animated gif is currently not
/// supported (if they clicked the keyboard shortcut)". House style for a refusal in this app is a
/// plain sentence naming the subject and the reason, no exclamation and no apology (compare
/// "Watermark not ready — the logo PNG is missing or failed to load."), and "yet" is the app's own
/// word for a limit it intends to lift.
///
/// ONE constant because two surfaces speak it: the R / Shift+R chord's refusal (through
/// `say_edit_result`, so it lands as a visible EVENTS ROW whenever the panel is open — the v0.8.184
/// occlusion discipline) and any future menu tooltip. The MENU rows do not speak it: they grey,
/// which is the other half of the L21 "grey or speak, never a silent no-op" rule.
pub(crate) const ANIMATED_ROTATE_REFUSAL: &str = tr_noop!("Rotating an animated GIF isn't supported yet");

/// v0.8.187 (X1): the OTHER refusal — the app could not READ the file well enough to know. A
/// truncated GIF, a sharing violation, a cloud placeholder that will not open. It must not say
/// "animated" (that would be a claim about the photograph the app has not earned) and it must not
/// silently rotate (the whole defect). It says which case it is, in the same plain grammar.
pub(crate) const ANIMATED_ROTATE_UNREADABLE: &str =
    tr_noop!("Couldn't check this GIF, so it wasn't rotated — an animated GIF can't be turned yet");

/// v0.8.187 (X5): a refusal NAMES ITS SUBJECT when the subject is not on screen.
///
/// The success path has done this since v0.8.155 (D1b) -- a context-menu rotate that lands on an
/// off-screen photograph says which one -- and a REFUSAL about an invisible photograph is exactly as
/// ambiguous as a silent edit to one. Both menus can target a tile the reader is not looking at, so
/// "Rotating an animated GIF isn't supported yet" over a filmstrip right-click three tiles away
/// leaves him checking the wrong picture. Same em-dash join and the same `seq_stem` the success
/// sentence uses, so the two read as one family.
///
/// `name` is `None` for the on-screen target (the subject is obvious -- it fills the stage) and for
/// a target whose name cannot be resolved.
///
/// Language packs (round 2): `base` is one of the two refusal constants (English ids); each, with
/// and without its subject, is one whole message, shown translated. Any other base keeps the
/// composed English.
pub(crate) fn refusal_with_subject(base: &'static str, name: Option<&str>) -> String {
    match name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => match base {
            ANIMATED_ROTATE_REFUSAL => tr_format!("Rotating an animated GIF isn't supported yet — {name}", name = n),
            ANIMATED_ROTATE_UNREADABLE => tr_format!(
                "Couldn't check this GIF, so it wasn't rotated — an animated GIF can't be turned yet — {name}",
                name = n
            ),
            _ => format!("{base} \u{2014} {n}"),
        },
        None => i18n::tr(base).to_string(),
    }
}

/// v0.8.187 (X5): may this refusal SPEAK, or has it just spoken?
///
/// R and Shift+R are ordinary auto-repeating keys. A held key drove one identical row per repeat
/// into the events panel -- the same sentence about the same photograph, ~30 times a second, burying
/// whatever was under it. The rotate ACT needs no such guard (each press is a real, separately
/// undoable quarter turn); a refusal carries no new information the second time.
///
/// Keyed on (folder generation, index) so moving to another photograph -- or to another folder --
/// speaks immediately, which is the case where the reader really is being told something new.
pub(crate) fn refusal_is_fresh(
    memo: Option<(u64, usize, std::time::Instant)>,
    gen: u64,
    idx: usize,
    now: std::time::Instant,
    window: std::time::Duration,
) -> bool {
    !matches!(memo, Some((g, i, t)) if g == gen && i == idx && now.duration_since(t) < window)
}

/// v0.8.187 (X5): the refusal's repeat window. One second is long enough to swallow a key held
/// through several repeats and short enough that a deliberate second press is heard.
pub(crate) const REFUSAL_REPEAT_MS: u64 = 1000;

/// v0.8.187 (X2): what the app says when it UN-does a rotation the reader never asked it to undo.
/// A delta recorded before the app knew the file was animated is unreachable once the refusal is in
/// place — the tile and the export honour it, the stage cannot, and rotating back is refused — so
/// the truth arriving has to end it. It is a STATE CHANGE the user did not initiate, which is
/// precisely the class that must be announced rather than performed quietly.
pub(crate) const ANIMATED_ROTATE_RESET: &str =
    tr_noop!("This animated GIF's rotation was reset — the viewer can't turn one");

/// 2026-10-28 (the cloud-only round, owner answer 10) — **THE APPLY ROTATIONS PLAN**, one per photo
/// with a pending turn: factored out of `on_apply_rotations` so the ask that counts its cloud-only
/// files (`apply-rotations-ask`) and the run read one list. The body is the handler's, verbatim.
pub(crate) fn rotation_apply_plans(rot: &RotState, snap: &[Shot]) -> Vec<(usize, String, falcon_decode::RotApplyPlan)> {
    let mut plans: Vec<(usize, String, falcon_decode::RotApplyPlan)> = Vec::new();
    let di = rot.delta_idx.borrow();
    let base = rot.base.borrow();
    for (&idx, &t) in di.iter() {
        if t & 3 == 0 {
            continue;
        }
        let Some(shot) = snap.get(idx) else { continue };
        plans.push((
            idx,
            shot.name.clone(),
            falcon_decode::RotApplyPlan {
                // v1.0.0-rc MICRO-TAIL (A-Y3b): `has_jpg` — a RAW's undecodable
                // passenger is not the picture and must never be opened `read+write`
                // for an EXIF patch. `None` here routes the rotation to the sidecar
                // arms, which is what a RAW-only shot has always done.
                finished: shot.jpg.clone().filter(|_| shot.has_jpg),
                finished_is_jpeg: shot.has_jpg && shot.is_jpeg_source(),
                raw: shot.raw.clone(),
                base_turns: base.get(&idx).copied().unwrap_or(0),
                delta: t & 3,
            },
        ));
    }
    plans
}

/// The cloud-only round (owner answers 10–11): of the files Apply rotations will read for one photo
/// (`falcon_decode::rotation_reads`), how many are only in the cloud now and were not among the files
/// the user agreed to download. Asked just before the photo's write; a photo with any is skipped,
/// not downloaded, and counted into the result.
///
/// FALSIFIER (L28): drop the `agreed` term and the agreed row of
/// `the_apply_run_skips_only_a_file_freed_up_after_the_answer` reddens.
#[must_use]
pub(crate) fn rotation_freed_files(
    reads: &[&Path], agreed: &HashSet<PathBuf>, probe: impl Fn(&Path) -> bool,
) -> usize {
    reads.iter().filter(|p| !agreed.contains(**p) && probe(p)).count()
}

#[cfg(test)]
#[path = "rotation_state_tests.rs"]
mod tests;

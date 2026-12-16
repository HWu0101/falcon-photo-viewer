//! Tests of `rotation_state.rs`, mounted from it as `tests`: Apply rotations' drain and run, `RotState`, and the
//! rotation failure and refusal words.
use super::*;

#[cfg(test)]
mod apply_drain_tests {
    use super::*;

    fn shot_named(name: &str) -> Shot {
        Shot {
            id: 0,
            name: name.to_string(),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(PathBuf::from("C:/f/a.jpg")),
            kind: falcon_decode::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        }
    }

    /// v0.9.61 (A1.2): the REBASE CORE — the half of the apply drain that must run on every exit
    /// route. Three things at once: the residual subtraction (only the delta the worker WROTE),
    /// the re-base to the written orientation, and the undo prune. The returned `moved` list is the
    /// pixel-eviction gate, and under auto-orient it must be EMPTY, because apply is a visual no-op
    /// there (base += delta, delta → 0) and evicting would flicker every applied shot.
    ///
    /// FALSIFIERS (assert granularity): replace the residual with a blanket `set_delta(name, idx, 0)`
    /// → the `"a rotate made after the snapshot survives"` assert reddens with 0; drop the
    /// `note_base` call → the `"…and its base moved to what was written"` assert reddens; drop the
    /// undo prune → the `"the applied shot's Rot entry is gone"` assert reddens; return every index
    /// from `rebase_only` instead of only the changed ones → the `"auto-orient: nothing to evict"`
    /// assert reddens with a non-empty list.
    #[test]
    fn rebase_only_subtracts_what_was_written_and_prunes_that_shots_undo() {
        let rot = RotState::new(true); // auto-orient ON — the ordinary case
        let shots = [shot_named("A"), shot_named("B")];
        rot.load_rotations(&BTreeMap::from([("A".into(), 1u8), ("B".into(), 2u8)]), &shots);
        rot.note_base(0, 0);
        rot.note_base(1, 0);
        // The user rotates A once MORE after the worker's plan snapshot was taken.
        rot.set_delta("A", 0, 2);
        let undo: RefCell<UndoRedo> = RefCell::new(UndoRedo::default());
        // Each step is for the id of its photo in `shots` (A first, B second).
        let ids = crate::identity::test_ids(shots.len());
        let id = |at: usize| ids.id_at(at).expect("an id for every photo of the list");
        push_undo_rot(&undo, 1, "A", id(0), 1);
        push_undo_rot(&undo, 2, "B", id(1), 0);
        undo.borrow_mut().redo.push(Act { seq: 3, entry: UndoEntry::Rot { name: "A".into(), id: id(0), delta: 1 } });

        // The worker wrote A's snapshotted delta of 1 (new base 1) and B's 2 (new base 2).
        let moved = rebase_only(&rot, &undo, &[(0, "A".into(), 1, 1), (1, "B".into(), 2, 2)]);

        assert_eq!(rot.delta_of(0), 1, "a rotate made after the snapshot survives as a residual");
        assert_eq!(rot.delta_of(1), 0, "a shot with no later rotate is fully cleared");
        assert_eq!(rot.effective(1), 2, "…and its base moved to what was written");
        assert!(moved.is_empty(), "auto-orient: nothing to evict — apply is a visual no-op");
        // The journal the crash-recovery path reads no longer lists the shot that is done.
        assert_eq!(rot.rotations_snapshot(), BTreeMap::from([("A".into(), 1u8)]));
        let u = undo.borrow();
        assert!(
            !u.undo.iter().any(|a| matches!(&a.entry, UndoEntry::Rot { name, .. } if name == "B")),
            "the applied shot's Rot entry is gone from undo"
        );
        assert!(
            !u.redo.iter().any(|a| matches!(&a.entry, UndoEntry::Rot { name, .. } if name == "A")),
            "…and from redo (a stale turn must not be re-composable onto the new base)"
        );

        // AUTO-ORIENT OFF: the effective turns DO move (base is treated as 0, delta → 0), so the
        // pixel tiers must be evicted — the other half of the gate.
        let rot = RotState::new(false);
        let shots = [shot_named("A")];
        rot.load_rotations(&BTreeMap::from([("A".into(), 1u8)]), &shots);
        let undo: RefCell<UndoRedo> = RefCell::new(UndoRedo::default());
        let moved = rebase_only(&rot, &undo, &[(0, "A".into(), 1, 1)]);
        assert_eq!(moved, vec![0], "auto-orient OFF: the shot re-renders unrotated, so evict it");
    }

    /// v0.9.61 (A1.1): the worker's per-shot publish. Appends within one generation; REPLACES on a
    /// generation change, so a folder swap mid-batch can never leave two folders' entries in one Vec
    /// where the drain's single gen check would wave the mixture through.
    /// FALSIFIER: make the `Some((g0, v)) if *g0 == gen` arm unconditional (append regardless) →
    /// the `"a new generation replaces, never appends"` assert reddens with 3 entries and the old
    /// folder's rows riding into the new folder's drain.
    #[test]
    fn publish_applied_appends_within_a_generation_and_replaces_across_one() {
        #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
        let slot: Mutex<Option<(u64, Vec<(usize, String, u8, u8)>)>> = Mutex::new(None);
        publish_applied(&slot, 7, (0, "A".into(), 1, 1));
        publish_applied(&slot, 7, (1, "B".into(), 2, 2));
        {
            let g = slot.lock().unwrap();
            let (gen, v) = g.as_ref().unwrap();
            assert_eq!(*gen, 7);
            assert_eq!(v.len(), 2, "each written shot is published the moment it lands");
        }
        publish_applied(&slot, 8, (0, "C".into(), 3, 1));
        let g = slot.lock().unwrap();
        let (gen, v) = g.as_ref().unwrap();
        assert_eq!(*gen, 8);
        assert_eq!(v.len(), 1, "a new generation replaces, never appends");
        assert_eq!(v[0].1, "C");
    }

    /// v0.9.61 (J10 / A1.2): THE SHUTDOWN ORDER. Four things it has to get right, each of which was
    /// a comment before and is an assert now: the boundary wait is conditional (fix round 1: on a
    /// file operation in flight or ⌘Q, `shutdown_waits_for_file_op`); both worker hand-offs are
    /// drained BEFORE the flush that persists them; the staged-edit revert precedes the settings
    /// snapshot that reads the keymap it reverts; and the writer barrier is after every write.
    ///
    /// FALSIFIERS (assert granularity): move `RevertStagedEdits` after `SaveSettings` in
    /// `graceful_shutdown_steps` → the `"revert precedes the snapshot it protects"` assert reddens;
    /// move `WriterBarrier` before `FlushSelection` → the `"the barrier is last of the writes"`
    /// assert reddens; make the boundary wait unconditional → the `"an idle exit doesn't wait"` assert
    /// reddens; move either drain after `FlushSelection` → the drain-before-flush assert reddens; move
    /// `RemoveDateCaches` after `WriterBarrier` → the removals assert reddens.
    #[test]
    fn the_shutdown_tail_runs_its_steps_in_the_one_correct_order() {
        use ShutdownStep::*;
        let record = |wait_for_file_op: bool| {
            let mut seen = Vec::new();
            graceful_shutdown_steps(wait_for_file_op, &mut |s| seen.push(s));
            seen
        };
        let at = |v: &[ShutdownStep], s: ShutdownStep| v.iter().position(|x| *x == s).unwrap();

        let normal = record(false);
        assert!(!normal.contains(&AwaitFileOpBoundary), "an idle exit doesn't wait for a file-op boundary");
        let quit = record(true);
        assert_eq!(quit[0], AwaitFileOpBoundary, "…and when it does, it waits FIRST of all");
        assert_eq!(quit.len(), normal.len() + 1, "the wait is the ONLY difference between the routes");

        for v in [&normal, &quit] {
            assert!(
                at(v, FlushSelection) < at(v, RemoveDateCaches) && at(v, RemoveDateCaches) < at(v, WriterBarrier),
                "the waiting falcon.cache removals go out before the barrier that makes them happen"
            );
            assert!(
                at(v, DrainAppliedRotations) < at(v, FlushSelection),
                "applied rotations are drained before the flush that would otherwise persist them as pending"
            );
            assert!(
                at(v, DrainPickerResults) < at(v, SaveSettings),
                "a picked profile/watermark is drained before the settings snapshot that carries it"
            );
            assert!(
                at(v, RevertStagedEdits) < at(v, SaveSettings),
                "revert precedes the snapshot it protects (build_settings reads the keymap)"
            );
            assert!(
                at(v, WriterBarrier) > at(v, SaveSettings) && at(v, WriterBarrier) > at(v, FlushSelection),
                "the barrier is last of the writes, or it drains nothing"
            );
            assert_eq!(*v.last().unwrap(), UnregisterFolder, "the registry entry goes last");
        }
    }

    /// Fix round 1 (1 November, CS-32): a file operation still running at exit makes EVERY exit wait
    /// for it first, not only ⌘Q. On Windows `immediate` is always false, so before this a second
    /// press of × mid-Apply skipped the wait, drained the hand-off once and left every photo the
    /// worker wrote afterwards listed as pending (turned twice on the next launch).
    ///
    /// FALSIFIER (L28): make `shutdown_waits_for_file_op` return `immediate` alone → the
    /// `(false, true)` assert reddens.
    #[test]
    fn a_file_operation_in_flight_makes_every_exit_wait_first() {
        use ShutdownStep::*;
        assert!(shutdown_waits_for_file_op(false, true), "Windows second × mid-Apply waits");
        assert!(shutdown_waits_for_file_op(true, false), "⌘Q keeps its step");
        assert!(!shutdown_waits_for_file_op(false, false), "an idle exit costs nothing");
        let mut seen = Vec::new();
        graceful_shutdown_steps(shutdown_waits_for_file_op(false, true), &mut |s| seen.push(s));
        let at = |s: ShutdownStep| seen.iter().position(|x| *x == s).unwrap();
        assert_eq!(seen[0], AwaitFileOpBoundary, "the wait comes first");
        assert!(at(AwaitFileOpBoundary) < at(DrainAppliedRotations) && at(DrainAppliedRotations) < at(FlushSelection),
            "the wait precedes the drain, which precedes the flush");
    }

    /// Fix round 1 (1 November, F13-apply-4, owner: "Apply rotations only"): the sort picks' switch
    /// comes down however the Apply worker ends. A finished run and a panicking one both leave it
    /// lowered; a guard still held keeps it raised.
    ///
    /// FALSIFIER (L28): delete the `store(false, …)` in `FlagGuard::drop` → the finished-run assert
    /// reddens (and the panic one).
    #[test]
    fn the_apply_only_switch_comes_down_however_the_worker_ends() {
        let flag = Arc::new(AtomicBool::new(true));
        {
            let _held = FlagGuard(flag.clone());
            assert!(flag.load(Ordering::SeqCst), "raised while the worker runs");
        }
        assert!(!flag.load(Ordering::SeqCst), "a finished run lowers it");
        flag.store(true, Ordering::SeqCst);
        let guard = FlagGuard(flag.clone());
        let worker = std::thread::spawn(move || {
            let _held = guard;
            panic!("a worker that crashes mid-run");
        });
        assert!(worker.join().is_err(), "the worker panicked");
        assert!(!flag.load(Ordering::SeqCst), "a panicked run lowers it too");
    }

    /// v0.9.61 (A1.5 / J10): the tail is a `Once`. The ⌘Q key equivalent and the
    /// `applicationShouldTerminate:` hook are two doors into ONE exit; a second pass would write a
    /// settings snapshot over one already flushed and take a second 10 s writer barrier.
    /// FALSIFIER: delete the `SHUTDOWN_ONCE.call_once` wrapper (call the steps directly) → the
    /// `"a second arrival emits nothing"` assert reddens with a full second sequence.
    #[test]
    fn the_shutdown_tail_can_only_run_once() {
        let mut first = Vec::new();
        assert!(graceful_shutdown(false, &mut |s| first.push(s)), "the first arrival runs the tail");
        assert!(!first.is_empty());
        let mut second = Vec::new();
        assert!(!graceful_shutdown(true, &mut |s| second.push(s)), "the second arrival is refused");
        assert!(second.is_empty(), "a second arrival emits nothing");
    }

    /// 2026-10-28 (the cloud-only round, owner answers 10–11) — **APPLY ROTATIONS SKIPS ONLY A FILE
    /// FREED UP AFTER THE ANSWER.** A file the user agreed to download is read; a cloud-only file
    /// they were not asked about is not; a local file always is.
    ///
    /// FALSIFIER (L28): drop the `agreed` term from `rotation_freed_files` and the agreed row reddens.
    #[test]
    fn the_apply_run_skips_only_a_file_freed_up_after_the_answer() {
        let (a, b) = (PathBuf::from("C:/f/a.JPG"), PathBuf::from("C:/f/a.CR3"));
        let reads = [a.as_path(), b.as_path()];
        let all_cloud = |_: &Path| true;
        let agreed_a: HashSet<PathBuf> = [a.clone()].into_iter().collect();
        assert_eq!(rotation_freed_files(&reads, &HashSet::new(), all_cloud), 2, "nothing agreed: both refused");
        assert_eq!(rotation_freed_files(&reads, &agreed_a, all_cloud), 1, "the agreed file may download");
        assert_eq!(rotation_freed_files(&reads, &HashSet::new(), |_: &Path| false), 0, "local files are read");
        // …and the result's clause, the owner's sentence.
        assert_eq!(clause_cloud_now(0), "");
        assert_eq!(clause_cloud_now(1), " · 1 file was skipped because it is only in the cloud now.");
        assert_eq!(clause_cloud_now(3), " · 3 files were skipped because they are only in the cloud now.");
    }
}

#[cfg(test)]
mod rot_state_tests {
    use super::*;
    #[test]
    fn compose_turns_contract() {
        assert_eq!(compose_turns(true, 1, 0), 1); // auto-orient applies the EXIF base
        assert_eq!(compose_turns(false, 1, 0), 0); // auto OFF: base treated as 0 everywhere
        assert_eq!(compose_turns(false, 1, 3), 3); // ... but deltas still apply
        assert_eq!(compose_turns(true, 3, 2), 1); // wraps mod 4
        assert_eq!(compose_turns(true, 0, 0), 0);
    }
    #[test]
    fn rot_state_composes_and_clears() {
        let r = RotState::new(true);
        assert_eq!(r.effective(7), 0); // unknown shot → upright
        r.note_base(7, 1);
        assert_eq!(r.effective(7), 1);
        r.delta_idx.borrow_mut().insert(7, 3);
        assert_eq!(r.effective(7), 0); // (1+3)&3
        r.auto.set(false);
        assert_eq!(r.effective(7), 3); // base suppressed, delta stands
        r.auto.set(true);
        assert_eq!(r.compose(2, 7), 1); // explicit payload base beats the cached one
        r.clear_indexed();
        assert_eq!(r.effective(7), 0);
    }

    /// v0.8.103 (V5): **the "Apply is a visual no-op under auto-orient" invariant, on the algebra that
    /// actually decides it.**
    ///
    /// The decode-side round-trip test (`falcon-decode/tests/heic.rs`) used to carry a row credited
    /// with this invariant; it was a tautology of the row three lines above it (`eff_before` was
    /// literally defined as the expression that row asserted), and nothing in that file could reach
    /// `compose_turns`, `RotState::effective` or the drain at all. This is where the branch lives:
    /// main.rs's apply drain does exactly two things per applied shot — subtract the SNAPSHOTTED delta
    /// and re-base on `RotApplyReport::new_base_turns` — and then compares the composed turns before
    /// and after to decide whether every pixel tier of that shot is evicted and re-rendered.
    ///
    /// Under auto-orient the pair must cancel: base += delta while delta → 0. Under auto-orient OFF
    /// it must NOT — the applied turn leaves the display entirely (the base is suppressed and the
    /// delta is gone), which is precisely why main.rs evicts there. Both directions are asserted,
    /// because an invariant tested in one direction only cannot tell "always true" from "always
    /// equal".
    ///
    /// FALSIFIER (L28): report the FILE-ABSOLUTE turns from `apply_rotation` instead of the residual
    /// — v0.8.102's F1 RED, and equally what a degraded `decoder_consumed_turns` probe produced —
    /// i.e. feed `(base + delta + 1) & 3` in as `new_base` on the HEIC-shaped rows, and `new_eff`
    /// lands one quarter-turn past `old_eff`: Apply moves the photo the user just placed, and every
    /// tier is evicted to re-render it wrong. Drop the `wrapping_sub(snap_delta)` and a rotate made
    /// AFTER the plan snapshot is silently discarded instead of surviving as a residual.
    #[test]
    #[expect(clippy::identity_op, reason = "0 + delta mirrors the (base + delta) & 3 the app computes, here with a base of 0")]
    fn apply_re_bases_without_moving_the_display() {
        // AUTO ON: the display must not move for any (base, delta) the app can hold.
        for (base, delta) in [(0u8, 1u8), (0, 2), (0, 3), (1, 1), (1, 3), (2, 3), (3, 2), (3, 3)] {
            let r = RotState::new(true);
            r.note_base(0, base);
            r.set_delta("IMG.HEIC", 0, delta);
            let old_eff = r.effective(0);
            assert_eq!(old_eff, compose_turns(true, base, delta), "the pre-Apply display turns");
            // What `apply_rotation` reports for a finished side, in its own stated contract terms.
            let new_base = (base + delta) & 3;
            // main.rs's drain, verbatim: subtract the delta we snapshotted and wrote, then re-base.
            let residual = r.delta_of(0).wrapping_sub(delta) & 3;
            r.set_delta("IMG.HEIC", 0, residual);
            r.note_base(0, new_base);
            assert_eq!(
                r.effective(0),
                old_eff,
                "Apply must be a VISUAL NO-OP under auto-orient (base {base}, delta {delta})"
            );
            // …and the pending delta is gone, so a second Apply has nothing left to write.
            assert_eq!(r.delta_of(0), 0, "the applied delta is consumed (base {base}, delta {delta})");
        }
        // A rotate made AFTER the plan snapshot survives as a fresh pending delta (finding #6), and
        // the display still lands where the user last put it.
        {
            let r = RotState::new(true);
            r.note_base(0, 0);
            r.set_delta("LATE.HEIC", 0, 1); // snapshotted
            let snap_delta = 1u8;
            r.set_delta("LATE.HEIC", 0, 2); // the user pressed R again while the worker ran
            let residual = r.delta_of(0).wrapping_sub(snap_delta) & 3;
            r.set_delta("LATE.HEIC", 0, residual);
            r.note_base(0, (0 + snap_delta) & 3);
            assert_eq!(r.delta_of(0), 1, "the post-snapshot rotate survives as a pending delta");
            assert_eq!(r.effective(0), 2, "…and the display shows both turns");
        }
        // AUTO OFF: the applied turn leaves the display, so the tiers MUST be evicted. Pinning the
        // difference is what keeps main.rs's `old_eff != new_eff` branch a real decision.
        {
            let r = RotState::new(false);
            r.note_base(0, 0);
            r.set_delta("Z.JPG", 0, 1);
            let old_eff = r.effective(0);
            assert_eq!(old_eff, 1, "auto OFF still shows the manual delta");
            r.set_delta("Z.JPG", 0, r.delta_of(0).wrapping_sub(1) & 3);
            r.note_base(0, 1);
            assert_eq!(r.effective(0), 0, "auto OFF: the applied turn is no longer displayed");
            assert_ne!(r.effective(0), old_eff, "…so this shot's pixel tiers must be evicted");
        }
    }

    fn tshot(name: &str) -> Shot {
        Shot { id: 0, name: name.to_string(), has_raw: false, has_jpg: true, raw: None, jpg: None, kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None }
    }

    /// v0.9.4 (§66/P4a): the RotState folder-swap contract — populate the OLD folder's rotation state
    /// (cached base, a manual delta, a queued apply batch, a non-empty close-ack), swap to a NEW folder,
    /// and assert the per-index caches are dropped, the deltas are RESEEDED from the new folder's recorded
    /// rotations (old ones don't bleed in), the two swap-EXTRAs (apply_slot, rot_acked) are cleared, and
    /// the persisted `auto` setting survives.
    #[test]
    fn on_folder_swap_reseeds_deltas_and_clears_extras() {
        let r = RotState::new(true);
        r.note_base(2, 1);
        r.delta_idx.borrow_mut().insert(2, 3);
        r.row().rotations.borrow_mut().insert("old.jpg".to_string(), 3);
        *r.apply_slot.lock().unwrap() = Some((7, vec![(2, "old.jpg".to_string(), 1, 3)]));
        r.row().rot_acked.borrow_mut().insert("old.jpg".to_string(), 3);

        // NEW folder: one recorded rotation for "b.jpg" (2 turns); shots = [a.jpg, b.jpg].
        let mut rots = BTreeMap::new();
        rots.insert("b.jpg".to_string(), 2u8);
        let shots = [tshot("a.jpg"), tshot("b.jpg")];
        let _ = r.on_folder_swap(&rots, &shots);

        assert!(r.base.borrow().is_empty(), "per-index base cache dropped on swap (clear_indexed)");
        assert_eq!(r.row().rotations.borrow().get("b.jpg"), Some(&2), "new folder's recorded delta seeded");
        assert!(r.row().rotations.borrow().get("old.jpg").is_none(), "old folder's delta does not bleed in");
        assert_eq!(r.delta_idx.borrow().get(&1), Some(&2), "delta resolved to the new index (b.jpg = #1)");
        assert!(r.apply_slot.lock().unwrap().is_none(), "in-flight apply batch cleared on swap (finding #5)");
        assert!(r.row().rot_acked.borrow().is_empty(), "close-reminder ack cleared on swap (finding #7)");
        assert!(r.auto.get(), "auto-orient setting survives the folder swap (NOT swap-reset)");
    }

    /// Idempotence: a second swap in a row equals one — clean, deterministic, `auto` preserved.
    #[test]
    fn rot_on_folder_swap_is_idempotent() {
        let r = RotState::new(false);
        r.note_base(0, 1);
        *r.apply_slot.lock().unwrap() = Some((1, vec![]));
        r.row().rot_acked.borrow_mut().insert("x".to_string(), 1);
        let mut rots = BTreeMap::new();
        rots.insert("b.jpg".to_string(), 1u8);
        let shots = [tshot("a.jpg"), tshot("b.jpg")];
        let _ = r.on_folder_swap(&rots, &shots);
        let _ = r.on_folder_swap(&rots, &shots);
        assert!(r.base.borrow().is_empty());
        assert_eq!(r.row().rotations.borrow().get("b.jpg"), Some(&1));
        assert!(r.apply_slot.lock().unwrap().is_none());
        assert!(r.row().rot_acked.borrow().is_empty());
        assert!(!r.auto.get(), "auto-orient=false preserved across repeat swaps");
    }

    #[test]
    fn orient_cache_hit_discipline() {
        // F2b: a HIT needs BOTH a matching gen AND a filled (>= 0) slot; anything else re-reads.
        assert_eq!(orient_cache_hit(5, Some(2), 5), Some(2));
        assert_eq!(orient_cache_hit(5, Some(0), 5), Some(0)); // 0 turns is a real cached value, not "unknown"
        assert_eq!(orient_cache_hit(5, Some(-1), 5), None); // unread slot → must read the disk
        assert_eq!(orient_cache_hit(5, Some(2), 6), None); // stale-folder worker (gen mismatch) → read direct
        assert_eq!(orient_cache_hit(5, None, 5), None); // idx out of range → read direct
    }

    #[test]
    fn orient_cache_reset_and_fill_read_once() {
        let cache = Mutex::new(OrientCache::new());
        cache.lock().unwrap().reset(3, 2); // gen 3, 2 shots, all unknown
        {
            let c = cache.lock().unwrap();
            assert_eq!(c.gen, 3);
            assert_eq!(c.base, vec![-1, -1]);
        }
        // A fileless shot → read_orientation None → note_orientation → 0 turns; the MISS fills the slot.
        let shot = tshot("x.jpg");
        assert_eq!(cached_base_jpg(&cache, 1, 3, &shot), 0);
        assert_eq!(cache.lock().unwrap().base, vec![-1, 0], "slot 1 cached, slot 0 untouched");
        // A gen-mismatched read (stale-folder worker) reads direct but must NOT write the cache.
        assert_eq!(cached_base_jpg(&cache, 0, 999, &shot), 0);
        assert_eq!(cache.lock().unwrap().base, vec![-1, 0], "stale-gen read leaves the cache untouched");
        // reset re-seeds under a new gen and shot count.
        cache.lock().unwrap().reset(4, 3);
        let c = cache.lock().unwrap();
        assert_eq!(c.gen, 4);
        assert_eq!(c.base, vec![-1, -1, -1]);
    }

    #[test]
    fn manual_delta_arithmetic_wraps_and_removes_at_zero() {
        let r = RotState::new(true);
        // CW from 0 → 1 → 2 → 3 → 0 (wrap); the entry vanishes at 0.
        assert_eq!(r.rotate("a.jpg", 0, 1), (0, 1));
        assert_eq!(r.rotate("a.jpg", 0, 1), (1, 2));
        assert_eq!(r.rotate("a.jpg", 0, 1), (2, 3));
        assert!(r.row().rotations.borrow().contains_key("a.jpg"));
        assert_eq!(r.rotate("a.jpg", 0, 1), (3, 0));
        assert!(!r.row().rotations.borrow().contains_key("a.jpg"), "0 removes the entry");
        assert!(!r.delta_idx.borrow().contains_key(&0), "delta_idx removed in lock-step");
        // CCW wraps the other way: 0 → 3.
        assert_eq!(r.rotate("a.jpg", 0, -1), (0, 3));
        assert_eq!(r.delta_idx.borrow().get(&0), Some(&3));
    }

    #[test]
    fn rotations_load_snapshot_roundtrip_keeps_moved_out_names() {
        let r = RotState::new(true);
        let shots = [tshot("in1.jpg"), tshot("in2.jpg")];
        let mut on_disk: BTreeMap<String, u8> = BTreeMap::new();
        on_disk.insert("in1.jpg".into(), 1);
        on_disk.insert("gone.jpg".into(), 2); // a moved-out shot: present in JSON, absent from the scan
        r.load_rotations(&on_disk, &shots);
        // in-folder name resolves to an index; the moved-out name stays name-keyed (no index).
        assert_eq!(r.delta_idx.borrow().get(&0), Some(&1));
        assert_eq!(r.delta_idx.borrow().len(), 1);
        assert_eq!(r.effective(0), 1);
        // the snapshot re-serializes BOTH (keep-absent-names) — mirrors the leftovers' policy.
        let snap = r.rotations_snapshot();
        assert_eq!(snap.get("in1.jpg"), Some(&1));
        assert_eq!(snap.get("gone.jpg"), Some(&2));
        assert_eq!(snap.len(), 2);
        // count-rotated counts only IN-FOLDER rotated shots.
        assert_eq!(r.count_rotated(), 1);
        // a fresh load REPLACES (folder B's deltas can't bleed in).
        r.load_rotations(&BTreeMap::new(), &shots);
        assert!(r.rotations_snapshot().is_empty());
        assert_eq!(r.count_rotated(), 0);
    }

    #[test]
    fn clear_all_deltas_returns_affected_indices() {
        let r = RotState::new(true);
        r.rotate("a.jpg", 3, 1);
        r.rotate("b.jpg", 7, 2);
        let mut idxs = r.clear_all_deltas();
        idxs.sort();
        assert_eq!(idxs, vec![3, 7]);
        assert!(r.rotations_snapshot().is_empty());
        assert_eq!(r.count_rotated(), 0);
    }

    #[test]
    fn selection_file_roundtrips_rotations_and_old_json_loads_clean() {
        // A modern file with both cull + rotations round-trips.
        let mut photos = BTreeMap::new();
        photos.insert("p.jpg".to_string(), Sel { rating: 4, flag: true, reject: false });
        let mut rots = BTreeMap::new();
        rots.insert("p.jpg".to_string(), 1u8);
        rots.insert("q.jpg".to_string(), 3u8);
        let f = SelectionFile { comment: sel_comment(), version: sel_version(), photos: photos.clone(), rotations: rots.clone(), sort: None, resume_shot: None, info_min: None, raw_min: None, info_view: None };
        let j = serde_json::to_string_pretty(&f).unwrap();
        assert!(j.contains("\"rotations\""), "rotations serialize as a top-level object");
        let back: SelectionFile = serde_json::from_str(&j).unwrap();
        assert_eq!(back.rotations, rots);
        assert_eq!(back.photos, photos);
        // An OLD JSON with no `rotations` key loads clean (missing ⇒ empty).
        let old = r#"{"version":1,"photos":{"p.jpg":{"rating":2}}}"#;
        let parsed: SelectionFile = serde_json::from_str(old).unwrap();
        assert!(parsed.rotations.is_empty());
        // An all-clean file omits the key entirely (skip_serializing_if).
        let empty = SelectionFile { comment: String::new(), version: 1, photos: BTreeMap::new(), rotations: BTreeMap::new(), sort: None, resume_shot: None, info_min: None, raw_min: None, info_view: None };
        assert!(!serde_json::to_string(&empty).unwrap().contains("rotations"));
        // The dirty-check subject changes when ONLY a rotation changes (so the flush fires).
        let a = selection_dirty_json(&photos, &BTreeMap::new(), &FolderAttrs::default());
        let b = selection_dirty_json(&photos, &rots, &FolderAttrs::default());
        assert_ne!(a, b, "a rotation-only edit must trip the flush diff");
    }

    /// v0.8.49: the folder attrs (sort spec + resume shot) round-trip through the selection JSON;
    /// old files (no keys) load to None; None-attrs files omit the keys entirely; and the dirty
    /// subject trips on an attr-only change (so a sort/resume edit flushes like a rotation).
    /// FORWARD-COMPAT (documented behavior, pinned): serde IGNORES unknown keys on load — a FUTURE
    /// key survives a pure load — but a rewrite by THIS build drops it (the struct is rebuilt), so
    /// an OLDER build rewriting a v0.8.49 file likewise drops `sort`/`resume_shot` (accepted loss).
    #[test]
    fn selection_file_folder_attrs_roundtrip_and_compat() {
        let attrs = FolderAttrs { sort: Some("taken.desc".into()), resume_shot: Some("HWU_7781".into()), panel_min: None };
        let f = SelectionFile {
            comment: sel_comment(),
            version: sel_version(),
            photos: BTreeMap::new(),
            rotations: BTreeMap::new(),
            sort: attrs.sort.clone(),
            resume_shot: attrs.resume_shot.clone(),
            info_min: None,
            raw_min: None,
            info_view: None,
        };
        let j = serde_json::to_string_pretty(&f).unwrap();
        let back: SelectionFile = serde_json::from_str(&j).unwrap();
        assert_eq!(back.sort.as_deref(), Some("taken.desc"));
        assert_eq!(back.resume_shot.as_deref(), Some("HWU_7781"));
        // Old file: keys absent → None (and a legacy retired `last_viewed` key is simply ignored).
        let old = r#"{"version":1,"photos":{"p.jpg":{"rating":2}},"last_viewed":"p.jpg"}"#;
        let parsed: SelectionFile = serde_json::from_str(old).unwrap();
        assert!(parsed.sort.is_none() && parsed.resume_shot.is_none());
        // None attrs → the keys are omitted (a pre-v0.8.49 reader sees an unchanged shape).
        let none = SelectionFile { comment: String::new(), version: 1, photos: BTreeMap::new(), rotations: BTreeMap::new(), sort: None, resume_shot: None, info_min: None, raw_min: None, info_view: None };
        let jn = serde_json::to_string(&none).unwrap();
        assert!(!jn.contains("sort") && !jn.contains("resume_shot"));
        // Unknown-key tolerance (the forward-compat half that DOES hold): a future key parses fine.
        let future = r#"{"version":1,"photos":{},"some_future_key":42}"#;
        assert!(serde_json::from_str::<SelectionFile>(future).is_ok());
        // The dirty subject trips on an attr-only change.
        let a = selection_dirty_json(&BTreeMap::new(), &BTreeMap::new(), &FolderAttrs::default());
        let b = selection_dirty_json(&BTreeMap::new(), &BTreeMap::new(), &attrs);
        assert_ne!(a, b, "a sort/resume-only edit must trip the flush diff");
    }

    /// v0.8.89: the floating-panel min-state round-trips through the journal, old files load to None,
    /// a None panel_min omits both keys (byte-identical), a panel toggle trips the dirty subject, and —
    /// the additive-schema tolerance in BOTH directions — a NEW journal's panel keys are IGNORED by an
    /// old reader (no deny_unknown_fields) and a NEW reader tolerates their absence.
    /// v0.8.138 (X3) — …AND THE THIRD KEY, `info_view`, WITH ITS COMPAT ROW.
    ///
    /// FALSIFIER (L28): give `info_view` a `#[serde(default = ...)]` that is anything but None, or
    /// drop its `skip_serializing_if`, and the "an old journal reads as STANDARD" / "None omits the
    /// key" asserts redden. Change `pack_panel_min`'s absent-view default from STANDARD to SIMPLE
    /// and the old-record row reddens with the exact number — which IS the backward-compat promise:
    /// a folder arranged before this release must not reopen in a view that did not exist then.
    #[test]
    fn selection_file_panel_min_roundtrip_and_additive_tolerance() {
        let attrs =
            FolderAttrs { sort: None, resume_shot: None, panel_min: Some((true, false, INFO_VIEW_FULL)) };
        let f = SelectionFile {
            comment: sel_comment(),
            version: sel_version(),
            photos: BTreeMap::new(),
            rotations: BTreeMap::new(),
            sort: None,
            resume_shot: None,
            info_min: attrs.panel_min.map(|(i, _, _)| i),
            raw_min: attrs.panel_min.map(|(_, r, _)| r),
            info_view: attrs.panel_min.map(|(_, _, v)| v),
        };
        let j = serde_json::to_string_pretty(&f).unwrap();
        assert!(j.contains("\"info_min\"") && j.contains("\"raw_min\""), "panel keys serialize");
        assert!(j.contains("\"info_view\""), "v0.8.138: the view key serializes too");
        let back: SelectionFile = serde_json::from_str(&j).unwrap();
        assert_eq!(
            pack_panel_min(back.info_min, back.raw_min, back.info_view),
            Some((true, false, INFO_VIEW_FULL)),
            "round-trips, view and all"
        );

        // BACKWARD-COMPAT: an OLD journal (no panel keys) → all None → pack → None (default un-minimized).
        let old = r#"{"version":1,"photos":{"p.jpg":{"rating":2}}}"#;
        let parsed: SelectionFile = serde_json::from_str(old).unwrap();
        assert_eq!(pack_panel_min(parsed.info_min, parsed.raw_min, parsed.info_view), None);

        // v0.8.138 (X3) THE COMPAT ROW THAT MATTERS: a v0.8.89..v0.8.137 journal — the two panel
        // booleans present, `info_view` ABSENT, which is every record this app has ever written.
        // It must read as its OLD meaning: minimised exactly as recorded, and the STANDARD view,
        // because standard is the only view those releases could leave the panel in (`exif-expanded`
        // was born false and was never persisted). Nothing is migrated and nothing is rewritten.
        let legacy = r#"{"version":1,"photos":{},"info_min":true,"raw_min":false}"#;
        let lp: SelectionFile = serde_json::from_str(legacy).unwrap();
        assert_eq!(
            pack_panel_min(lp.info_min, lp.raw_min, lp.info_view),
            Some((true, false, INFO_VIEW_STANDARD)),
            "an old record keeps its old meaning: minimised, STANDARD view"
        );
        // A hand-edited / future-Falcon view value out of range does not poison the record — it
        // degrades to STANDARD rather than to a view the app cannot draw.
        let weird = r#"{"version":1,"photos":{},"info_min":false,"raw_min":false,"info_view":9}"#;
        let wp: SelectionFile = serde_json::from_str(weird).unwrap();
        assert_eq!(
            pack_panel_min(wp.info_min, wp.raw_min, wp.info_view),
            Some((false, false, INFO_VIEW_STANDARD)),
            "an out-of-range view clamps to STANDARD"
        );

        // None panel_min → the keys are omitted (a pre-v0.8.89 reader sees an unchanged shape).
        let none = SelectionFile {
            comment: String::new(), version: 1, photos: BTreeMap::new(), rotations: BTreeMap::new(),
            sort: None, resume_shot: None, info_min: None, raw_min: None, info_view: None,
        };
        let jn = serde_json::to_string(&none).unwrap();
        assert!(!jn.contains("info_min") && !jn.contains("raw_min"), "None omits both keys");
        assert!(!jn.contains("info_view"), "v0.8.138: …and the view key too — all three or none");

        // FORWARD-COMPAT: a NEW journal carrying the panel keys parses under the SAME struct with no
        // deny_unknown_fields — i.e. an older build (which has no such fields) would simply ignore them.
        let future = r#"{"version":1,"photos":{},"info_min":true,"raw_min":true,"some_future_key":1}"#;
        assert!(serde_json::from_str::<SelectionFile>(future).is_ok(), "unknown keys tolerated on load");

        // The dirty subject trips on a panel-only change (so a journal folder's toggle flushes).
        let a = selection_dirty_json(&BTreeMap::new(), &BTreeMap::new(), &FolderAttrs::default());
        let b = selection_dirty_json(&BTreeMap::new(), &BTreeMap::new(), &attrs);
        assert_ne!(a, b, "a panel-min-only edit must trip the flush diff");
    }
}

#[cfg(test)]
mod rotation_failure_message_tests {
    use super::*;
    use falcon_decode::{RotationFailure, RotationFailureReason as Reason};

    #[test]
    fn every_failure_is_translated_and_preserves_path_and_os_details() {
        let cases = [
            (Reason::ReadOnly, "旋转目标为只读"),
            (Reason::NotFile, "旋转路径不是文件"),
            (Reason::NotDirectory, "旋转目标的父路径不是文件夹"),
            (Reason::InvalidPath, "旋转路径包含空字符"),
            (Reason::SidecarUnrecognised, "无法识别现有附属文件的结构，未作修改"),
            (Reason::SidecarTooLarge, "现有附属文件超过 4 MB 读取上限，未作修改"),
            (Reason::SidecarNotUtf8, "现有附属文件不是有效的 UTF-8 编码，未作修改"),
            (Reason::Verify { target: 6, found: Some(1) }, "旋转校验失败：读取到 1，预期为 6"),
            (Reason::Verify { target: 6, found: None }, "旋转校验失败：无法读取方向，预期为 6"),
            (Reason::Io("OS sharing violation 32".into()), "旋转读写失败：OS sharing violation 32"),
        ];
        for (reason, expected) in cases {
            let failure = RotationFailure { path: PathBuf::from("照片{6}.xmp"), reason };
            crate::i18n::use_test_pack("zh-CN", "none", include_str!("../translations/zh-CN.json"));
            assert_eq!(rotation_failure_message(&failure), format!("照片{{6}}.xmp：{expected}"));
            #[cfg(falcon_pseudo_language)] {
                crate::i18n::use_pseudo_language();
                let text = rotation_failure_message(&failure);
                assert_eq!(text.matches("⟦").count(), 2, "both path template and reason must be translated: {text}");
                assert!(text.contains("照片{6}.xmp"), "{text}");
                assert_ne!(text, format!("照片{{6}}.xmp: {expected}"));
            }
            crate::i18n::use_english();
        }
    }

    /// v0.8.187 (X5): a refusal names its subject when the subject is off screen, and it speaks
    /// once per (shot, second) rather than once per key repeat.
    ///
    /// FALSIFIER (L28): make `refusal_with_subject` ignore its `name` and the off-screen row
    /// reddens; make `refusal_is_fresh` ignore the index and the "another photograph" row reddens
    /// (a held key walking the strip would go silent); ignore the generation and the folder-swap
    /// row reddens.
    #[test]
    fn the_rotate_refusal_names_its_subject_and_does_not_repeat_itself() {
        use std::time::{Duration, Instant};
        let base = ANIMATED_ROTATE_REFUSAL;
        assert_eq!(refusal_with_subject(base, None), base, "the shot on screen needs no name");
        assert_eq!(
            refusal_with_subject(base, Some("HWU_1234")),
            format!("{base} — HWU_1234"),
            "an off-screen target is named, in the success path's own em-dash form"
        );
        assert_eq!(refusal_with_subject(base, Some("   ")), base, "an unresolvable name says nothing");

        let t0 = Instant::now();
        let win = Duration::from_millis(REFUSAL_REPEAT_MS);
        assert!(refusal_is_fresh(None, 3, 7, t0, win), "the first press always speaks");
        let memo = Some((3u64, 7usize, t0));
        assert!(!refusal_is_fresh(memo, 3, 7, t0 + Duration::from_millis(30), win), "a key repeat is silent");
        assert!(
            refusal_is_fresh(memo, 3, 7, t0 + Duration::from_millis(1200), win),
            "…and a deliberate second press, after the window, is heard"
        );
        assert!(refusal_is_fresh(memo, 3, 8, t0 + Duration::from_millis(30), win), "another photograph speaks");
        assert!(refusal_is_fresh(memo, 4, 7, t0 + Duration::from_millis(30), win), "another folder speaks");
    }
}

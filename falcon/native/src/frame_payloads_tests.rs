//! Tests of `frame_payloads.rs`, mounted from it as `tests`: the thumbnail queue, the present gate and the full-res
//! pump.
use super::*;

#[cfg(test)]
mod cold_thumbnail_queue_tests {
    use super::*;
    #[test]
    fn idle_blocking_worker_ignores_a_priority_only_wakeup() {
        let (tx,rx) = std::sync::mpsc::channel();
        let mut queue = ThumbQueue::new(rx);
        let mut waits = 0;
        let result = queue.take_with_idle_hook(ThumbQueue::try_take, || {
            waits += 1;
            tx.send(if waits == 1 { ThumbReq::promote(1,7,0) } else { ThumbReq::explicit(2,7,0) }).unwrap();
        }).unwrap();
        assert_eq!(waits,2,"the idle worker must wait again after a no-op promotion");
        assert_eq!(result,ThumbReq::explicit(2,7,0));
        assert!(queue.try_take().is_none());
    }
    #[test]
    fn visible_priority_upgrade_works_at_capacity_without_duplicate_running_work() {
        let (tx,rx) = std::sync::mpsc::channel();
        let mut queue = ThumbQueue::new(rx);
        let mut pending = HashSet::from([1,2]);
        tx.send(ThumbReq::speculative(1,7,0)).unwrap();
        tx.send(ThumbReq::speculative(2,7,0)).unwrap();
        crate::folder_grid::feed_visible_thumb(&tx,&mut pending,2,7,0,2);
        assert_eq!(queue.try_take(),Some(ThumbReq::explicit(2,7,0)));
        crate::folder_grid::feed_visible_thumb(&tx,&mut pending,2,7,0,2);
        assert_eq!(queue.try_take(),Some(ThumbReq::speculative(1,7,0)));
        assert!(queue.try_take().is_none(),"a promotion cannot duplicate an in-flight job");
        crate::folder_grid::feed_visible_thumb(&tx,&mut pending,3,7,0,2);
        assert!(queue.try_take().is_none(),"new requests still obey the pending cap");
        // 2026-10-28 (the cloud-only round): round 2b's whole-folder request and its downgrade on
        // promotion are gone. Every job is checked by the worker, whichever lane it is in.
    }
    /// A retirement removes only that shot's still-queued job, from either lane. It cannot stop a
    /// running job, cross a folder generation, or drop a re-request sent after it.
    /// FALSIFIER: skip `park`'s `retire` branch and the retirements are queued as jobs.
    #[test]
    fn a_retirement_removes_only_that_shots_queued_job() {
        let (tx,rx) = std::sync::mpsc::channel();
        let mut queue = ThumbQueue::new(rx);
        for r in [ThumbReq::explicit(1,7,0),ThumbReq::explicit(2,7,0),ThumbReq::speculative(3,7,0),ThumbReq::explicit(4,7,1)] {
            tx.send(r).unwrap();
        }
        assert_eq!(queue.try_take(),Some(ThumbReq::explicit(1,7,0)),"shot 1 is decoding");
        for r in [ThumbReq::retire(1,7),ThumbReq::retire(2,7),ThumbReq::retire(3,7),ThumbReq::retire(4,6)] {
            tx.send(r).unwrap();
        }
        tx.send(ThumbReq::explicit(2,7,0)).unwrap();
        assert_eq!(queue.try_take(),Some(ThumbReq::explicit(4,7,1)),"another generation's retirement leaves it");
        assert_eq!(queue.try_take(),Some(ThumbReq::explicit(2,7,0)),"a re-request sent after the retirement is kept");
        assert!(queue.try_take().is_none(),"2's and 3's queued jobs are gone, and no retirement became a job");
    }
    /// Wake-up neutral: an idle worker woken by a retirement alone waits again.
    #[test]
    fn an_idle_worker_waits_again_after_a_retirement() {
        let (tx,rx) = std::sync::mpsc::channel();
        let mut queue = ThumbQueue::new(rx);
        let mut waits = 0;
        let result = queue.take_with_idle_hook(ThumbQueue::try_take, || {
            waits += 1;
            tx.send(if waits == 1 { ThumbReq::retire(1,7) } else { ThumbReq::explicit(2,7,0) }).unwrap();
        }).unwrap();
        assert_eq!(waits,2);
        assert_eq!(result,ThumbReq::explicit(2,7,0));
    }
}

#[cfg(test)]
mod present_gate_tests {
    use super::*;

    /// The rows are states the app can actually be in: `standin_slot_free` is derived here exactly
    /// as the call site derives it, so no row can assert an unreachable one (L34).
    fn gate(
        shown: Option<ShownRec>,
        shown_dims: (u32, u32),
        shown_standin: bool,
        key: ShownRec,
        main_dims: Option<(u32, u32)>,
        placeholder_wanted: bool,
        standin_some: bool,
    ) -> Present {
        let slot_free = shown != Some((key.0, false, key.2));
        present_decision(
            shown, shown_dims, shown_standin, key, main_dims, placeholder_wanted, standin_some,
            slot_free,
        )
    }

    const E: u64 = 7; // the develop epoch before the flip
    const F: u64 = 8; // ...and after it (`on_set_raw`'s fetch_add(1))
    const FULL: (u32, u32) = (8192, 5464); // the R5: a CR3's develop and its own JPG, to the pixel
    const PROXY: (u32, u32) = (2560, 1707); // the same shot's fast scrub frame
    const TINY: (u32, u32) = (240, 160); // a source whose long side is <= THUMB_DIM

    /// v0.8.185 (B1) — **THE PRESENT GATE SEES A DEVELOP-CONFIG CHANGE.** The round's reason for
    /// existing: the owner's RAW/JPG flip did nothing while zoomed, because the record of what was on
    /// the stage carried the shot and the tier but not the develop config, and under the §43
    /// always-sharp hold those two are IDENTICAL either side of the flip.
    ///
    /// Rows 1 and 2 are the differential (L28 sub-clause): the same shot, the same tier, the same
    /// dims, the same everything EXCEPT the epoch — one presents, the other must not. A test that
    /// only asserted "an epoch change presents" would pass just as well against `|..| true`.
    ///
    /// FALSIFIER (L28), per row:
    ///   * row 0 — make the gate always present and the steady state reddens.
    ///   * row 1 — compare the key WITHOUT its epoch (`(shown.0, shown.1) == (key.0, key.1)`, the
    ///     pre-v0.8.185 two-term key): the flip stops presenting. THIS IS THE RED-FIRST ROW; the
    ///     reddening edit was applied and run before the fix went in.
    ///   * row 2 — make `same_key` ignore the epoch in the other direction (`shown.is_some()`), or
    ///     hard-code `!same_key` true, and the no-op row reddens.
    ///   * rows 3-4 — drop the `key.0` / `key.1` terms from the comparison.
    ///   * row 5 — drop `dims_changed` from the disjunction.
    ///   * row 6 — drop `(shown_standin && main_some)`.
    ///   * row 7 — drop the outer `&& main_some` and the §43 hold reddens (it would present an empty
    ///     stage over the held sharp pixels, which is the blur flash the mode exists to remove).
    ///   * rows 8-10 — drop `standin_slot_free` from the placeholder arm (row 9 reddens: the
    ///     placeholder re-presents every tick) or drop the placeholder arm entirely (row 8).
    ///   * row 11 — drop the `standin_some` arm.
    #[test]
    fn the_present_gate_sees_a_develop_config_change() {
        // 0) CONTROL — the steady state. Same shot, same tier, same dims, same epoch: the stage is
        //    already correct and the gate must stay shut (it runs at 62.5 Hz).
        assert!(
            !gate(Some((3, true, E)), FULL, false, (3, true, E), Some(FULL), false, false).presents(),
            "CONTROL: a settled full-res stage re-presents nothing"
        );

        // 1) THE OWNER'S SCENARIO — THE FIX. Zoomed, "Always sharp" ON, JPG -> RAW: the flip bumped
        //    the epoch and emptied the detail cache, the hold kept the old pixels, and the new-mode
        //    frame has now landed at IDENTICAL dims under the IDENTICAL key. Only the epoch differs.
        assert!(
            gate(Some((3, true, E)), FULL, false, (3, true, F), Some(FULL), false, false).presents(),
            "THE FIX: a new-epoch frame presents even at an identical (idx, tier, dims)"
        );

        // 2) ...AND ITS DIFFERENTIAL. The identical row with the epoch UNMOVED must not present, or
        //    row 1 proves nothing about the epoch.
        assert!(
            !gate(Some((3, true, F)), FULL, false, (3, true, F), Some(FULL), false, false).presents(),
            "DIFFERENTIAL: it is the EPOCH doing the work in row 1, not a constant true"
        );

        // 3) A different SHOT (the ordinary browse present).
        assert!(gate(Some((3, true, E)), FULL, false, (4, true, E), Some(FULL), false, false).presents());

        // 4) A different TIER at the same shot, at COINCIDENT dims — the stand-in-sized source where
        //    the fast frame and the full-res frame are the same size, so only the tier term can see
        //    it. (v0.8.185 W5: these dims are TINY, not FULL — no path writes full-res dims onto a
        //    `want_full == false` record, and a row the app cannot reach proves nothing.)
        assert!(gate(Some((3, false, E)), TINY, false, (3, true, E), Some(TINY), false, false).presents());

        // 5) SAME KEY, NEW DIMS — a fast entry re-uploaded at a bigger want bucket.
        assert!(
            gate(Some((3, false, E)), PROXY, false, (3, false, E), Some(FULL), false, false).presents(),
            "dims_changed still carries the same-key sharpen"
        );

        // 6) STAND-IN -> REAL AT IDENTICAL DIMS: a <=256 px source, where the thumb stand-in and the
        //    real fast frame have the same key AND the same dims. Only `shown_standin` can see it.
        assert!(
            gate(Some((3, false, E)), TINY, true, (3, false, E), Some(TINY), false, false).presents(),
            "the stand-in latch is the only term that can see this transition"
        );
        assert!(
            !gate(Some((3, false, E)), TINY, false, (3, false, E), Some(TINY), false, false).presents(),
            "...and with real pixels already on the stage it stays shut"
        );

        // 7) THE §43 HOLD SURVIVES B1. Mid-flip: the detail cache is empty (`main == None`), the
        //    stand-in is suppressed by `hold_sharp`, the epoch has ALREADY moved. Nothing presents —
        //    the previous sharp frame is held, which is the whole point of the mode.
        assert!(
            !gate(Some((3, true, E)), FULL, false, (3, false, F), None, false, false).presents(),
            "THE INVARIANT: an epoch bump alone never blanks the stage — the hold still holds"
        );

        // 8) THE PLACEHOLDER — an unsupported/failed source with no frame: presented once, keyed
        //    (c, false, epoch).
        assert!(gate(Some((2, true, E)), FULL, false, (3, false, E), None, true, false).presents());

        // 9) ...and NOT again on the next tick, once the record holds that very key.
        assert!(
            !gate(Some((3, false, E)), (0, 0), true, (3, false, E), None, true, false).presents(),
            "the placeholder is once per landing, not once per tick"
        );

        // 10) ...but a develop-config change re-presents it once (harmless, and consistent: the
        //     record is stamped with the epoch that was live when the stage was written).
        assert!(gate(Some((3, false, E)), (0, 0), true, (3, false, F), None, true, false).presents());

        // 11) THE STAND-IN ARM — a 256 px thumb going up while both tiers are still empty.
        assert!(gate(Some((2, true, E)), FULL, false, (3, false, E), None, false, true).presents());
    }

    /// v0.8.185 (W3) — **THE ARRIVAL TAG EXCLUDES THE EPOCH-ONLY FAST RE-PRESENT, AND NOTHING ELSE.**
    ///
    /// `arr` (the `frameprof:` arrival percentile) exists to find the PUBLISH tail: the distribution
    /// of the frame a user calls "the photo appearing". v0.8.168 (F2) already excluded the two cheap
    /// presents — the 256 px stand-in and the failed-shot placeholder — because folding cheap frames
    /// in moves the percentile DOWN, toward "the arrivals are fine". B1 created a third cheap
    /// present: the fast tier re-handing Slint a texture it is already displaying because the develop
    /// epoch moved under it. Its provokers (Resolution limit, Adaptive Hi-Res, Simulate VRAM) are the
    /// mid-run A/B campaign controls, so it would pollute the instrument exactly when it is read.
    ///
    /// BOTH DIRECTIONS ARE THE POINT. The detail-branch epoch landing looks identical on (idx, tier,
    /// dims) and must stay TAGGED — it is the RAW-flip fix's own case, a genuinely decoded,
    /// staged and published 45 MP frame, and the most interesting publish-tail sample there is.
    ///
    /// FALSIFIER (L28), per row:
    ///   * rows 1-2 — drop the `!key.1` term and row 2 (the RAW-flip landing) reddens: the fix's own
    ///     publish would stop being measured. THIS IS THE RED-FIRST PAIR.
    ///   * row 3 — drop the `main_dims == Some(shown_dims)` term and a re-present at NEW dims (a real
    ///     re-upload) is silently dropped from the instrument.
    ///   * row 4 — drop the `ep != key.2` term and every steady-state fast re-present goes untagged.
    ///   * row 5 — drop `!shown_standin` and the stand-in -> real transition at coincident dims stops
    ///     being an arrival, which is the v0.8.168 F2 rule inverted.
    ///   * rows 6-7 — return `Arrival` for `!main_some` and the two F2 exclusions redden.
    ///   * row 8 — return `Arrival` unconditionally and the `No` row reddens.
    #[test]
    fn the_arrival_tag_excludes_the_epoch_only_fast_re_present() {
        // 1) THE EXCLUSION: at fit, the fast tier re-presents the SAME cached texture because the
        //    epoch moved (a res-limit / hi-res / sim-VRAM flip mid-campaign). Nothing was decoded.
        assert_eq!(
            gate(Some((3, false, E)), PROXY, false, (3, false, F), Some(PROXY), false, false),
            Present::Untagged,
            "THE W3 FIX: a redundant fast re-present is not a photograph appearing"
        );

        // 2) ITS DIFFERENTIAL — the SAME shape on the DETAIL tier is the RAW-flip landing: a real
        //    45 MP decode, staged and published. Identical (idx, dims), only `tier` differs.
        assert_eq!(
            gate(Some((3, true, E)), FULL, false, (3, true, F), Some(FULL), false, false),
            Present::Arrival,
            "THE INVARIANT: the fix's own case is a genuine publish and stays measured"
        );

        // 3) A fast re-present at NEW dims is a real re-upload (a bucket grow), epoch or no epoch.
        assert_eq!(
            gate(Some((3, false, E)), PROXY, false, (3, false, F), Some(FULL), false, false),
            Present::Arrival
        );

        // 4) A fast present at the SAME dims but a different SHOT is an ordinary browse arrival.
        assert_eq!(
            gate(Some((2, false, E)), PROXY, false, (3, false, E), Some(PROXY), false, false),
            Present::Arrival
        );

        // 5) STAND-IN -> REAL at coincident dims with the epoch ALSO moved: pixels that were never
        //    the real frame cannot be "the same pixels again" — this is the real frame's first
        //    arrival and is tagged.
        assert_eq!(
            gate(Some((3, false, E)), TINY, true, (3, false, F), Some(TINY), false, false),
            Present::Arrival,
            "a stand-in on the stage is not a redundant re-present of the real frame"
        );

        // 6-7) THE v0.8.168 (F2) EXCLUSIONS, unchanged: the stand-in and the placeholder present
        //      without being tagged.
        assert_eq!(
            gate(Some((2, true, E)), FULL, false, (3, false, E), None, false, true),
            Present::Untagged,
            "F2: a 256 px thumb is a cheap frame with no publish in its gap"
        );
        assert_eq!(
            gate(Some((2, true, E)), FULL, false, (3, false, E), None, true, false),
            Present::Untagged,
            "F2: the failed-shot placeholder is no texture at all"
        );

        // 8) AND NO PRESENT IS NO TAG.
        assert_eq!(
            gate(Some((3, true, E)), FULL, false, (3, true, E), Some(FULL), false, false),
            Present::No
        );
    }

    /// v0.8.114 (V9) — THE POP HAND-OFF, once. One function behind the fixed pool, the mac elastic
    /// pool's `try_fast`, and the test rig's `pop_all`, so the tick's cost DECISION and the pool's
    /// in-flight FACT are linked in exactly one place.
    ///
    /// FALSIFIER (L28): drop the `costly_q.remove → costly_inflight.insert` hand-off and the marked
    /// row's count stays 0 — the cap would never see its own dispatches and would re-grant a full
    /// capful every tick, which is v0.8.110's flood. Return the count BEFORE the insert and the
    /// regime annotation stops counting the sample itself, which is what
    /// [`FAST_COST_QUIET_REGIME`]'s "itself included" means.
    #[test]
    fn the_pool_pop_moves_the_cost_mark_from_queued_to_decoding() {
        let mut p = Pump {
            claims: Default::default(), list: Default::default(), retired: Vec::new(), times: None,
            queue: VecDeque::from(vec![7, 8, 9]),
            inflight: HashSet::new(),
            costly_q: HashSet::from([7, 9]), // 8 is a JPEG: queued, never marked
            costly_inflight: HashSet::new(),
            deferred: Default::default(), local_only_q: HashSet::new(),
        };
        assert_eq!(pump_pop(&mut p), Some((7, 1, false)), "a marked pop counts itself");
        assert_eq!(pump_pop(&mut p), Some((8, 1, false)), "a cheap pop does not raise the costly count");
        assert_eq!(pump_pop(&mut p), Some((9, 2, false)));
        assert_eq!(pump_pop(&mut p), None, "an empty queue pops nothing");
        assert_eq!(p.inflight, HashSet::from([7, 8, 9]), "every pop is in flight");
        assert_eq!(p.costly_inflight, HashSet::from([7, 9]), "…and only the marked ones are costly");
        assert!(p.costly_q.is_empty(), "the mark is CONSUMED at pop, never left to be re-counted");

        // v0.8.114 (V4-yellow) — `clear_queue`: the queue and its marks go together, at every clear
        // site (backpressure, folder swap, VRAM-OOM recovery). FALSIFIER: clear only `queue` and a
        // stale mark survives for a later `prime_jump` front-push to consume.
        p.queue.push_back(11);
        p.costly_q.insert(11);
        p.clear_queue();
        assert!(p.queue.is_empty() && p.costly_q.is_empty(), "the queue's cost marks go with it");
        assert_eq!(p.inflight.len(), 3, "…and NOTHING in flight is touched (the queue-only rule)");
        assert_eq!(p.costly_inflight.len(), 2);
    }

    /// v0.8.123 (I5b) — THE JUMP'S FRONT-PUSH CANNOT ENQUEUE THE SAME SHOT TWICE.
    ///
    /// The duplicate was invisible rather than loud: `pump_pop` moves the cost mark out of `costly_q`
    /// on the FIRST pop, so a second copy of the id popped with no `costly_inflight` entry and the
    /// concurrency cap could not see the decode for its whole multi-second life.
    ///
    /// FALSIFIER (L28): put the old `queue.front() != Some(idx)` guard back (or drop the `retain`) and
    /// row 2 fails with two copies of the id and an UNCOUNTED second pop; drop the `inflight` guard and
    /// row 4 fails (an already-running decode would be re-queued).
    #[test]
    fn a_primed_jump_enqueues_its_target_exactly_once() {
        let mut p = Pump {
            claims: Default::default(), list: Default::default(), retired: Vec::new(), times: None,
            queue: [7usize, 3, 9, 4].into_iter().collect(),
            inflight: HashSet::new(),
            costly_q: HashSet::new(),
            costly_inflight: HashSet::new(),
            deferred: Default::default(), local_only_q: HashSet::new(),
        };
        // Row 1: a target NOT in the queue — the plain front-push, unchanged.
        assert!(pump_push_front(&mut p, 12, true, false));
        assert_eq!(p.queue.iter().copied().collect::<Vec<_>>(), vec![12, 7, 3, 9, 4]);
        // Row 2: a target already MID-queue — the case that used to double it. It moves to the head,
        // and there is exactly ONE of it.
        assert!(pump_push_front(&mut p, 9, true, false));
        assert_eq!(p.queue.iter().copied().collect::<Vec<_>>(), vec![9, 12, 7, 3, 4]);
        assert_eq!(p.queue.iter().filter(|&&x| x == 9).count(), 1, "exactly once");
        // Row 3: …and the accounting that made the duplicate matter. Every pop of a marked id is
        // COUNTED; with a duplicate present the second pop was not, because the mark was gone.
        let (i, n, _) = pump_pop(&mut p).expect("the head");
        assert_eq!((i, n), (9, 1), "the jump target pops first and is counted as costly");
        assert!(p.costly_inflight.contains(&9));
        // Row 4: an already-DECODING target is left alone — re-queueing it could only duplicate it.
        assert!(!pump_push_front(&mut p, 9, true, false), "in flight ⇒ nothing to do");
        assert!(!p.queue.contains(&9));
        // Row 5: a CHEAP target takes no mark, so the cap never sees it (the JPEG lane, unchanged).
        assert!(pump_push_front(&mut p, 5, false, false));
        assert!(!p.costly_q.contains(&5));
    }

    /// 2026-10-28 (the cloud-only round, design 4) — **THE PUMP CARRIES "NOBODY IS LOOKING AT IT" TO
    /// THE WORKER.** A marked id pops with its mark (and loses it, so a later unmarked push of the same
    /// id is not refused); `clear_queue` drops the marks with the queue; a front-push marks or unmarks
    /// as its caller says (the hover ask `true`, `prime_jump`'s jump target `false`).
    ///
    /// FALSIFIER (L28): drop the `local_only_q.remove` from `pump_pop` and the first pop reads
    /// unmarked; drop it from `clear_queue` and the clear row reddens.
    #[test]
    fn the_pump_carries_the_speculative_mark_to_the_worker() {
        let mut p = Pump {
            claims: Default::default(), list: Default::default(), retired: Vec::new(), times: None,
            queue: VecDeque::from(vec![3, 4]),
            inflight: HashSet::new(),
            costly_q: HashSet::new(),
            costly_inflight: HashSet::new(),
            deferred: Default::default(), local_only_q: HashSet::from([3]),
        };
        assert_eq!(pump_pop(&mut p), Some((3, 0, true)), "the mark rides with the job");
        assert!(p.local_only_q.is_empty(), "…and is consumed");
        assert_eq!(pump_pop(&mut p), Some((4, 0, false)), "an unmarked id is the photo on screen");
        p.queue.extend([5, 6]);
        p.local_only_q.extend([5, 6]);
        p.clear_queue();
        assert!(p.local_only_q.is_empty(), "the marks are a property of the queue");
        assert!(pump_push_front(&mut p, 8, false, true), "the hover's ask");
        assert!(p.local_only_q.contains(&8));
        assert!(pump_push_front(&mut p, 8, false, false), "…then the jump lands on it");
        assert!(!p.local_only_q.contains(&8), "the photo on screen may download");
        assert_eq!(pump_pop(&mut p), Some((8, 0, false)));
    }
}

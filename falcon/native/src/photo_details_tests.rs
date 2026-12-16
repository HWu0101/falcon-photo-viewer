use super::*;

#[cfg(test)]
mod float_exif_step_tests {
    use super::*;

    fn shot(id: usize) -> Shot {
        Shot {
            id,
            name: format!("IMG_{id:04}.JPG"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(format!("C:/f/IMG_{id:04}.JPG"))),
            kind: SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        }
    }

    struct Rig {
        entries: RefCell<Vec<support::FloatExifEntry>>,
        cache: RefCell<HashMap<usize, Vec<(String, String)>>>,
        requested: RefCell<HashSet<usize>>,
        retry: RefCell<HashMap<usize, ExifRetry>>,
        built: RefCell<Vec<(usize, bool, usize)>>,
        rebuilds: Cell<usize>,
        rot: RotState,
        tx: Sender<(usize, u64, u8)>,
        rx: Receiver<(usize, u64, u8)>,
    }
    impl Rig {
        fn new(entries: Vec<support::FloatExifEntry>) -> Rig {
            let (tx, rx) = channel();
            Rig {
                entries: RefCell::new(entries),
                cache: RefCell::new(HashMap::new()),
                requested: RefCell::new(HashSet::new()),
                retry: RefCell::new(HashMap::new()),
                built: RefCell::new(Vec::new()),
                rebuilds: Cell::new(0),
                rot: RotState::new(true),
                tx,
                rx,
            }
        }
        fn tick(&self, c: usize, shots: &[Shot], settled: bool) {
            let bumped = &self.rebuilds;
            step_float_exif(
                c, Instant::now(), 1, shots, &crate::identity::ListFolders::One(crate::identity::FolderIx::of("")), &self.entries, &self.cache, &self.requested,
                &self.retry, &self.tx, &self.rot, &self.built, settled,
                &|| bumped.set(bumped.get() + 1),
            );
        }
        /// Every index the single EXIF worker was asked to parse, in order.
        fn asked(&self) -> Vec<usize> {
            self.rx.try_iter().map(|(i, _, _)| i).collect()
        }
    }

    fn panel(idx: usize, pinned: bool) -> support::FloatExifEntry {
        support::FloatExifEntry { key: vec![format!("IMG_{idx:04}")], folder: crate::identity::FolderIx::of(""), idx, pinned, x: 0.0, y: 0.0 }
    }

    /// v0.8.160 (P2/U4) — **AN UNPINNED FLOATING PANEL DOES NOT PARSE EVERY PHOTOGRAPH THE USER
    /// SCROLLS PAST.**
    ///
    /// One unpinned panel + a held arrow key was one parse REQUEST per index passed, each landing on
    /// the SINGLE exif worker, each paying `shots.lock()` + a full `Vec<Shot>` clone on the pool's
    /// own mutex plus a bounded 4 MB file read — and the DOCKED panel's own settle request then
    /// queued behind that backlog. The re-target now waits for the same
    /// `stopped && now - last_motion >= SETTLE_MS` term the docked panel has always used, so a
    /// browse asks for the shot the reader stopped on and nothing else.
    ///
    /// FALSIFIER (L28): delete the `if settled` gate around job (1) in `step_float_exif` and the
    /// first assertion below reads 10 requested indices instead of 1.
    #[test]
    fn a_held_browse_asks_for_one_parse_not_one_per_index() {
        let shots: Vec<Shot> = (0..40).map(shot).collect();
        let rig = Rig::new(vec![panel(0, false)]);

        // The first tick is a settled one — the panel opens on the shot the reader was looking at.
        rig.tick(0, &shots, true);
        assert_eq!(rig.asked(), vec![0], "the panel asks for its own shot once");

        // …then the arrow key goes down: ten indices pass with nothing settled.
        for c in 1..11 {
            rig.tick(c, &shots, false);
        }
        assert_eq!(
            rig.asked(),
            Vec::<usize>::new(),
            "a held browse must not queue one parse per index on the single exif worker"
        );
        assert_eq!(
            rig.entries.borrow()[0].idx,
            0,
            "…and it has not re-targeted mid-motion, so the republish (a full Vec<Shot> clone and a \
             whole-model set_vec ON THE UI THREAD) has not run per frame either"
        );
        let mid = rig.rebuilds.get();

        // The key comes up. NOW it re-targets, asks once, and republishes once.
        rig.tick(10, &shots, true);
        assert_eq!(rig.asked(), vec![10], "the settle asks for the shot the reader stopped on");
        assert_eq!(rig.entries.borrow()[0].idx, 10, "…and the panel is on it");
        assert_eq!(rig.rebuilds.get(), mid + 1, "…with exactly one republish");
    }

    /// …and the PINNED panel is exempt, because its one-shot parse is for a photograph the reader
    /// has already browsed away from: it must not wait for a settle that may never come.
    ///
    /// FALSIFIER (L28): move the `settled` gate to the top of `step_float_exif` (i.e. gate job (2)
    /// as well) and this row's first assertion finds an empty channel.
    #[test]
    fn a_pinned_panel_still_gets_its_one_shot_parse_during_motion() {
        let shots: Vec<Shot> = (0..40).map(shot).collect();
        let rig = Rig::new(vec![panel(3, true)]);
        // Motion from the very first tick — the pin was dropped on #3 and the reader kept going.
        rig.tick(7, &shots, false);
        assert_eq!(rig.asked(), vec![3], "the pinned panel's parse goes out during motion");
        for c in 8..18 {
            rig.tick(c, &shots, false);
        }
        assert_eq!(rig.asked(), Vec::<usize>::new(), "…once — the in-flight latch holds it");
        assert_eq!(rig.entries.borrow()[0].idx, 3, "a pinned panel never follows `current`");
    }
}

#[cfg(test)]
mod drain_exif_tests {
    use super::*;

    // v0.8.89: shared harness — the retry-aware drain_exif needs a shots slice (name lookup for the log),
    // an exif_requested latch set, an exif_retry map, and an Instant. Helpers keep the tests terse.
    type Chan = (
        Sender<(usize, u64, Vec<(String, String)>, u8, u8)>,
        Receiver<(usize, u64, Vec<(String, String)>, u8, u8)>,
    );
    struct Harness {
        cache: RefCell<HashMap<usize, Vec<(String, String)>>>,
        requested: RefCell<HashSet<usize>>,
        retry: RefCell<HashMap<usize, ExifRetry>>,
        cur: RefCell<usize>,
        built: Cell<Option<(usize, bool, u32)>>,
    }
    impl Harness {
        fn new(cur: usize) -> Harness {
            Harness {
                cache: RefCell::new(HashMap::new()),
                requested: RefCell::new(HashSet::new()),
                retry: RefCell::new(HashMap::new()),
                cur: RefCell::new(cur),
                built: Cell::new(Some((cur, false, 0u32))),
            }
        }
        #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
        fn drain(&self, rx: &Receiver<(usize, u64, Vec<(String, String)>, u8, u8)>, gen_now: u64, rot: &RotState, now: Instant) {
            drain_exif(rx, gen_now, &[], &self.cache, &self.requested, &self.retry, &self.cur, &self.built, rot, now);
        }
    }

    /// F1 (§5 defect #4): drain_exif must DROP a landing whose baked `applied` turns no longer match
    /// the live compose (a rotate / auto-flip fired after the request), so the (idx)-keyed request gate
    /// re-fires and the panel self-heals; a matching, live-folder landing is cached (and clears
    /// exif_built when it's the on-screen shot). Mirrors the thumb drain's turns guard.
    #[test]
    fn drops_stale_rotation_landing_and_caches_the_live_one() {
        let (tx, rx): Chan = channel();
        let rot = RotState::new(true); // auto on, empty deltas → compose(base, idx) == base
        let h = Harness::new(0);
        let gen_now = 7u64;
        let now = Instant::now();

        // (a) base 1 (empty deltas → live compose == 1). A landing baked at turns 2 is stale → dropped.
        //     v0.8.90 (v0.8.89-audit YELLOW): the drop must NOT clear the request latch — the path
        //     that changed the compose already cleared it and re-requested, so the latch belongs to
        //     that still-outstanding correctly-oriented request. v0.8.89's clear here re-armed the
        //     settle gate mid-flight → a redundant parallel parse whose empty result double-counted
        //     the bounded retry budget on a mid-copy file (no backoff spacing between the pair).
        h.requested.borrow_mut().insert(3);
        tx.send((3, gen_now, vec![("Dimensions".into(), "stale".into())], 1, 2)).unwrap();
        h.drain(&rx, gen_now, &rot, now);
        assert!(!h.cache.borrow().contains_key(&3), "stale-turns landing is dropped (self-heals via re-request)");
        assert!(
            h.requested.borrow().contains(&3),
            "an orientation-stale drop LEAVES the latch set — the re-requesting rotate/auto-orient path owns it"
        );

        // (b) A landing baked at the live turns (base 1 → 1) for the CURRENT shot is cached and clears
        //     exif_built so the panel rebuilds.
        tx.send((0, gen_now, vec![("Dimensions".into(), "fresh".into())], 1, 1)).unwrap();
        h.drain(&rx, gen_now, &rot, now);
        assert_eq!(
            h.cache.borrow().get(&0).map(|r| r[0].1.clone()),
            Some("fresh".to_string()),
            "matching-turns landing for the current shot is cached",
        );
        assert_eq!(h.built.get(), None, "the current shot's landing clears exif_built for a rebuild");

        // (c) A stale-FOLDER landing (gen mismatch) is dropped regardless of turns.
        tx.send((9, gen_now + 1, vec![("Dimensions".into(), "old".into())], 0, 0)).unwrap();
        h.drain(&rx, gen_now, &rot, now);
        assert!(!h.cache.borrow().contains_key(&9), "stale-generation landing is dropped");
    }

    /// v0.8.89: the retry state table — `exif_drain_decision` classifies a landing (Store / Retry / GiveUp).
    #[test]
    fn drain_decision_state_table() {
        // Non-empty → always Store, regardless of prior attempts.
        assert_eq!(exif_drain_decision(false, 0, EXIF_RETRY_CAP), ExifDrain::Store);
        assert_eq!(exif_drain_decision(false, 9, EXIF_RETRY_CAP), ExifDrain::Store);
        // Empty under the cap → Retry (attempts_before + 1 < cap). cap 5: 0..=3 prior empties retry.
        for before in 0..(EXIF_RETRY_CAP - 1) {
            assert_eq!(exif_drain_decision(true, before, EXIF_RETRY_CAP), ExifDrain::Retry, "before={before}");
        }
        // Empty AT the cap (this is the Nth==cap attempt) → GiveUp.
        assert_eq!(exif_drain_decision(true, EXIF_RETRY_CAP - 1, EXIF_RETRY_CAP), ExifDrain::GiveUp);
        assert_eq!(exif_drain_decision(true, EXIF_RETRY_CAP, EXIF_RETRY_CAP), ExifDrain::GiveUp);
    }

    /// v0.8.89: the request gate is pure — request only when NOT cached, NOT in-flight, and the backoff
    /// has elapsed. (First attempt: no retry record → backoff_ready true → fires like the pre-v0.8.89 gate.)
    #[test]
    fn should_request_truth_table() {
        assert!(exif_should_request(false, false, true), "fresh shot, backoff ready → request");
        assert!(!exif_should_request(true, false, true), "already cached (or gave up) → never request");
        assert!(!exif_should_request(false, true, true), "a parse is in flight → don't double-request");
        assert!(!exif_should_request(false, false, false), "backoff not elapsed → wait");
    }

    /// v0.8.89: backoff is monotonic non-decreasing and caps (1→750ms, 2→1.5s, 3→3s, 4+→6s).
    #[test]
    fn retry_backoff_schedule() {
        assert_eq!(exif_retry_backoff(1), Duration::from_millis(750));
        assert_eq!(exif_retry_backoff(2), Duration::from_millis(1500));
        assert_eq!(exif_retry_backoff(3), Duration::from_millis(3000));
        assert_eq!(exif_retry_backoff(4), Duration::from_millis(6000));
        assert_eq!(exif_retry_backoff(5), Duration::from_millis(6000), "capped at the attempt-4 spacing");
    }

    /// v0.8.89 END-TO-END: an empty parse (mid-copy / locked file) is NOT cached — it clears the latch,
    /// records an attempt with a scheduled backoff, and STAYS retryable; a later NON-empty parse (the
    /// import finished) then caches and clears the retry record. This is the empty→retry→success path.
    #[test]
    fn empty_parse_retries_then_succeeds() {
        let (tx, rx): Chan = channel();
        let rot = RotState::new(true);
        let h = Harness::new(0);
        let g = 1u64;
        let now = Instant::now();

        // First settle sent a request (latch set); an EMPTY result lands.
        h.requested.borrow_mut().insert(0);
        tx.send((0, g, vec![], 0, 0)).unwrap();
        h.drain(&rx, g, &rot, now);
        assert!(!h.cache.borrow().contains_key(&0), "an empty parse is NOT cached (stays retryable)");
        assert!(!h.requested.borrow().contains(&0), "the request latch is cleared so the gate re-arms");
        assert_eq!(h.retry.borrow().get(&0).map(|r| r.attempts), Some(1), "first empty records attempt 1");
        assert!(h.retry.borrow()[&0].next_at > now, "a spaced retry is scheduled");

        // Second settle re-requests (latch set) → still empty (file still importing).
        h.requested.borrow_mut().insert(0);
        tx.send((0, g, vec![], 0, 0)).unwrap();
        h.drain(&rx, g, &rot, now);
        assert_eq!(h.retry.borrow().get(&0).map(|r| r.attempts), Some(2), "second empty records attempt 2");

        // Third settle re-requests → the import finished, a REAL parse lands.
        h.requested.borrow_mut().insert(0);
        tx.send((0, g, vec![("ISO".into(), "100".into())], 0, 0)).unwrap();
        h.drain(&rx, g, &rot, now);
        assert_eq!(
            h.cache.borrow().get(&0).map(|r| r[0].1.clone()),
            Some("100".to_string()),
            "the successful parse is cached (self-healed with no manual tap)",
        );
        assert!(!h.retry.borrow().contains_key(&0), "a good parse clears the retry record");
        assert_eq!(h.built.get(), None, "the successful landing rebuilds the panel");
    }

    /// v0.8.89: a genuinely EXIF-less file must NOT spin forever — after EXIF_RETRY_CAP empties the empty
    /// is cached honestly (so the panel shows its no-data state and the request gate stops firing).
    #[test]
    fn empty_parse_gives_up_after_cap() {
        let (tx, rx): Chan = channel();
        let rot = RotState::new(true);
        let h = Harness::new(0);
        let g = 1u64;
        let now = Instant::now();

        for attempt in 1..=EXIF_RETRY_CAP {
            h.requested.borrow_mut().insert(0);
            tx.send((0, g, vec![], 0, 0)).unwrap();
            h.drain(&rx, g, &rot, now);
            if attempt < EXIF_RETRY_CAP {
                assert!(!h.cache.borrow().contains_key(&0), "attempt {attempt}: still retryable, not cached");
            }
        }
        // After the cap: the empty is cached honestly, the retry record is gone, the gate is blocked.
        assert_eq!(h.cache.borrow().get(&0).map(|r| r.len()), Some(0), "gave up → empty vec cached honestly");
        assert!(!h.retry.borrow().contains_key(&0), "the retry record is cleared on give-up");
        assert!(!h.requested.borrow().contains(&0), "the latch is cleared (the cached empty blocks re-request)");
    }

    // ── v0.8.93 (ruling 5): the EXIF pipeline gates on the panel being MOUNTED ────────────────────

    /// The rebuild trigger's edge, over a scripted (info-open, info-min, immersive) walk. What changed
    /// from v0.8.92: the edge is EXPANDED, so a minimize→expand round trip inside an already-open panel
    /// fires (it did not before — `info-open` never moved), and minimizing is a collapse. v0.8.95
    /// (v0.8.94-audit V4): …and IMMERSIVE is part of the predicate, because it unmounts the panel
    /// without touching either field — entering is a collapse, leaving is an edge.
    #[test]
    fn mounted_edge_fires_on_the_mount_transition_only() {
        let last = Cell::new(false);
        let e = |open: bool, min: bool| mounted_edge(support::info_expanded(open, min), &last);
        // boot fully-off → no edge, no matter how long it sits there
        assert!(!e(false, false));
        assert!(!e(false, false));
        // off → minimized (the transient-stub restore never lands here, but the seg's Minimised cell
        // does): still collapsed, still no rebuild — the stub shows nothing to rebuild.
        assert!(!e(true, true));
        assert!(!e(true, true));
        // minimized → EXPANDED: the edge (this is the case v0.8.92's info-open tracker MISSED).
        assert!(e(true, false), "expand from the stub rebuilds");
        assert!(!e(true, false), "…exactly once; steady expanded is not an edge");
        // expanded → minimized (the − button / the i key): a collapse, never an edge.
        assert!(!e(true, true));
        // …and back: an edge again (every expand re-triggers, so a stale panel is impossible).
        assert!(e(true, false));
        // expanded → fully-off (the seg's Off cell) → back to expanded: edge.
        assert!(!e(false, false));
        assert!(e(true, false));
        // fully-off with a REMEMBERED min (Off leaves info-min alone): off is off.
        assert!(!e(false, true));
        assert!(!e(false, true));
        // …and restoring to the minimized state from off is still not an edge.
        assert!(!e(true, true));

        // v0.8.95 (V4): the IMMERSIVE axis, with both fields pinned at expanded the whole time.
        let m = |imm: bool| mounted_edge(support::info_expanded(true, false) && !imm, &last);
        assert!(m(false), "expanding out of the stub while windowed: the edge");
        assert!(!m(false), "…exactly once");
        assert!(!m(true), "entering immersive unmounts the panel — a collapse, never an edge");
        assert!(!m(true), "…and steady immersive stays collapsed however long it lasts");
        assert!(m(false), "LEAVING immersive REMOUNTS it: the edge the two-field tracker missed");
        assert!(!m(false), "…exactly once");
    }

    /// v0.8.94 (v0.8.93-audit C12): the deferral's LOAD-BEARING half, tested as a decision rather
    /// than as an ordering convention. `exif_should_request_now` carries the mount term, so an
    /// unmounted panel emits no request for ANY combination of the other three inputs — including the
    /// one combination that matters (a scheduled retry whose backoff has elapsed). Before this the
    /// only "collapsed" coverage was 600 drains of an empty channel, which is a no-op by construction.
    ///
    /// v0.8.95 (v0.8.94-audit V18): what this proves, precisely. Moving the `if !mounted_now
    /// { return; }` gate below the request site is no longer a REGRESSION at all — the predicate
    /// refuses wherever the gate sits — so no test can or should fail on that edit. What THIS test
    /// makes load-bearing is the predicate's `mounted` TERM: drop the parameter (or stop consulting
    /// it inside `exif_should_request_now`) and the first loop below fails immediately. It proves
    /// nothing about the CALL SITE — it invokes the predicate directly, so a call site that passed a
    /// constant `true` would sail past it (and would be behaviorally inert anyway: the early return
    /// above the request site still refuses — that redundancy is the belt-and-braces the term buys).
    /// The wiring is covered by the OBSERVABLE instead: the rig test
    /// `expand_after_collapsed_navigation_renders_blank_not_the_previous_shot` drives the real
    /// `step_settle_exif` collapsed and asserts `exif_requested` stays empty, so ANY arrangement that
    /// lets a request out while unmounted fails there. Still: do not "simplify" the call site back to
    /// `exif_should_request(cached, in_flight, backoff_ready)` — the guarantee would revert to being
    /// a property of one `return`'s position.
    #[test]
    fn collapsed_panel_emits_no_exif_request() {
        // The one state where the difference bites: nothing cached, nothing in flight, a retry whose
        // backoff has elapsed. Mounted, that is a request; unmounted, it must be silence.
        assert!(exif_should_request(false, false, true), "mounted-side preconditions are all GO");
        assert!(exif_should_request_now(true, false, false, true), "mounted ⇒ the request goes out");
        for cached in [false, true] {
            for in_flight in [false, true] {
                for backoff_ready in [false, true] {
                    assert!(
                        !exif_should_request_now(false, cached, in_flight, backoff_ready),
                        "unmounted ⇒ no request (cached={cached} in_flight={in_flight} ready={backoff_ready})"
                    );
                }
            }
        }
        // Mounted, the predicate is exactly the pre-existing one — the gate ADDS a term, it does
        // not redefine the others (an unmounted-only change, byte-identical while mounted).
        for cached in [false, true] {
            for in_flight in [false, true] {
                for backoff_ready in [false, true] {
                    assert_eq!(
                        exif_should_request_now(true, cached, in_flight, backoff_ready),
                        exif_should_request(cached, in_flight, backoff_ready),
                        "mounted: unchanged"
                    );
                }
            }
        }
    }

}

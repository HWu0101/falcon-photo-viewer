use crate::render_prefetch::{allow_detail_neighbors, zoomed_detail_ahead};
use super::*;

#[cfg(windows)]
const GIB: u64 = 1024 * 1024 * 1024;

#[cfg(windows)]
#[test]
fn round167_windows_preparation_has_a_fixed_memory_floor() {
    let mut large = L2Store::new(l2_budget_bytes(128 * GIB), 128 * GIB);
    let mut small = L2Store::new(l2_budget_bytes(8 * GIB), 8 * GIB);
    large.sample_work_ahead(6 * GIB, 6 * GIB, || 0);
    small.sample_work_ahead(14 * GIB / 10, 14 * GIB / 10, || 0);
    assert!(small.work_ahead_pressure().active, "1.4 GiB free must pause preparation");
    assert!(!large.work_ahead_pressure().active, "6 GiB free must not pause preparation");

    let low = l2::L2_LOW_WATER_MIN;
    let resume = low + memory_pressure::WINDOWS_WORK_AHEAD_RESERVE;
    large.sample_work_ahead(low - 1, low - 1, || 0);
    for _ in 0..l2::L2_CALM_SAMPLES {
        large.sample_work_ahead(resume - 1, resume - 1, || 0);
        assert!(large.work_ahead_pressure().active, "the reserve is not yet free");
    }
    for _ in 0..l2::L2_CALM_SAMPLES {
        large.sample_work_ahead(resume, resume, || 0);
    }
    assert!(!large.work_ahead_pressure().active, "the same reserve lifts the pause on the large store");
}

#[cfg(windows)]
fn settled_whole_folder_cap(pressure: memory_pressure::Pressure, mode: u8) -> Option<usize> {
    let limits = support::mode_limits(
        mode, support::CustomLimits::BALANCED_COPY, None, 4, 20.0, None, None, None,
    );
    frame_control::whole_folder_thumbnail_cap(
        limits, pressure, false, || true,
        || (crate::hands_clock::injected(false), Duration::from_millis(IDLE_DEEPEN_MS)),
    )
}

#[cfg(windows)]
#[test]
fn round150_windows_balanced_resumes_preparation_at_two_gib() {
    let mut ram = L2Store::new(l2_budget_bytes(8 * GIB), 8 * GIB);
    ram.sample_work_ahead(GIB, GIB, || 0);
    for _ in 1..l2::L2_CALM_SAMPLES {
        let pressure = ram.work_ahead_pressure();
        assert_eq!(pressure.publish_gate(support::PublishGate::Full), support::PublishGate::Park);
        assert_eq!(settled_whole_folder_cap(pressure, support::MODE_BALANCED), None);
        ram.sample_work_ahead(2 * GIB, 2 * GIB, || 0);
    }
    assert!(ram.work_ahead_pressure().active, "three readings are still too few");
    ram.sample_work_ahead(2 * GIB, 2 * GIB, || 0);
    let pressure = ram.work_ahead_pressure();
    assert_eq!(pressure.publish_gate(support::PublishGate::Full), support::PublishGate::Full,
        "steady 2 GiB must bring photo preparation back");
    assert!(!fast_holds(false, pressure.active).frames);
    let cap = settled_whole_folder_cap(pressure, support::MODE_BALANCED)
        .expect("the settled whole-folder pass must reopen");
    assert!(cap > THUMB_CACHE_MAX && cap <= support::WHOLE_FOLDER_THUMBS);
    assert_eq!(cap, pressure.thumbnail_cap(support::WHOLE_FOLDER_THUMBS),
        "the feeder and eviction must use the same allowance");
}

#[cfg(windows)]
#[test]
fn round150_windows_performance_refill_cannot_spend_the_low_water_mark() {
    let mut ram = L2Store::new(l2_budget_bytes(8 * GIB), 8 * GIB);
    ram.sample_work_ahead(GIB, GIB, || 0);
    for _ in 0..l2::L2_CALM_SAMPLES {
        ram.sample_work_ahead(3 * GIB, 3 * GIB, || 0);
    }
    let pressure = ram.work_ahead_pressure();
    assert_eq!(pressure.publish_gate(support::PublishGate::Full), support::PublishGate::Full,
        "the existing calm readings must still resume photo preparation");
    let folder_len = 12_000;
    let cap = settled_whole_folder_cap(pressure, support::MODE_PERFORMANCE).unwrap_or(THUMB_CACHE_MAX);
    let returning = cap.min(folder_len).saturating_sub(THUMB_CACHE_MAX);
    let refill = returning as u64 * memory_pressure::REFILL_THUMB_BYTES;
    let after_refill = (3 * GIB).checked_sub(refill).expect("the refill must fit in free memory");
    assert!(after_refill >= 3 * GIB / 2, "refilling {returning} thumbnails would retrigger the hold");

    // Reading steadily before the work lands can't spend its reservation again. After it lands,
    // even crediting every byte of the modeled refill must leave the same allowance.
    for _ in 0..l2::L2_CALM_SAMPLES {
        ram.sample_work_ahead(3 * GIB, 3 * GIB, || 0);
    }
    assert_eq!(settled_whole_folder_cap(ram.work_ahead_pressure(), support::MODE_PERFORMANCE), Some(cap));
    for _ in 0..l2::L2_CALM_SAMPLES {
        ram.sample_work_ahead(after_refill, after_refill, || refill);
    }
    assert_eq!(settled_whole_folder_cap(ram.work_ahead_pressure(), support::MODE_PERFORMANCE), Some(cap));
    for _ in 0..l2::L2_CALM_SAMPLES {
        ram.sample_work_ahead(13 * GIB / 2, 13 * GIB / 2, || refill);
    }
    assert_eq!(settled_whole_folder_cap(ram.work_ahead_pressure(), support::MODE_PERFORMANCE),
        Some(support::WHOLE_FOLDER_THUMBS_MAX), "the usual full cap returns when there is room");
}

/// Falsifier: the old always-clear Windows pressure gate lets the whole-folder pass run on a low sample.
#[cfg(windows)]
#[test]
fn round149_windows_low_ram_holds_only_preparation_ahead_until_recovery() {
    let mut ram = L2Store::new(l2_budget_bytes(8 * GIB), 8 * GIB);
    let explicit = support::ExplicitSet::new(1, false, 0, 0, 8, Some(4), 5);
    let want = |id| explicit.holds(id);
    let whole_folder_cap = support::WHOLE_FOLDER_THUMBS_MAX;
    let check = |ram: &L2Store, held: bool| {
        let pressure = ram.work_ahead_pressure();
        let holds = fast_holds(false, pressure.active);
        let gate = pressure.publish_gate(support::PublishGate::Full);
        let whole_folder_runs = settled_whole_folder_cap(pressure, support::MODE_PERFORMANCE).is_some();
        assert_eq!(whole_folder_runs, !held, "settled whole-folder thumbnails must hold and resume");
        assert_eq!(pressure.thumbnail_cap(whole_folder_cap), if held { THUMB_CACHE_MAX } else { whole_folder_cap });
        assert!(!holds.gesture, "pressure alone must not inhibit the RAM cache's own shrink");
        for (id, pauses) in [(1, false), (4, false), (5, false), (6, held)] {
            assert_eq!(support::fast_speculation_held(holds.frames, want(id)), pauses);
            assert_eq!(support::full_res_publish_held(gate, want(id), None), pauses);
        }
    };
    check(&ram, false);
    ram.sample_work_ahead(GIB, GIB, || 0);
    check(&ram, true);
    ram.sample_work_ahead(7 * GIB / 4, 7 * GIB / 4, || 0);
    check(&ram, true);
    for _ in 1..l2::L2_CALM_SAMPLES {
        ram.sample_work_ahead(8 * GIB, 8 * GIB, || 0);
        check(&ram, true);
    }
    ram.sample_work_ahead(8 * GIB, 8 * GIB, || 0);
    check(&ram, false);
}

    /// The old merged hold (gesture || memory) prevents Disable and invents a posture edge.
    /// Exercise the production input split and real RAM-cache controller without a Mac.
    #[test]
    fn memory_pressure_does_not_mask_l2_disable_or_change_gesture_posture() {
        let mut pressure = memory_pressure::Pressure::default();
        pressure.sample(l2::PressureZone::Low);
        for gesture in [false, true] {
            let holds = fast_holds(gesture, pressure.active);
            assert!(holds.frames, "low RAM still pauses speculative fast preparation");
            let mut cache = L2Store::new(4 * 1024 * 1024 * 1024, 16 * 1024 * 1024 * 1024);
            cache.set_effective_budget(l2::L2_RUNTIME_FLOOR, 0, &|_| false);
            let action = cache.pressure_sample(0, 0, holds.gesture, &|_| false);
            if gesture {
                assert_eq!(action, l2::PressureAction::None, "a real gesture retains its existing protection");
                assert_eq!(cache.effective_budget(), l2::L2_RUNTIME_FLOOR);
            } else {
                assert_eq!(action, l2::PressureAction::Disable { from: l2::L2_RUNTIME_FLOOR },
                    "system memory pressure alone must allow the cache to empty");
                assert_eq!(cache.effective_budget(), 0);
            }
            // These are the same gesture inputs used by the posture edge key and its line.
            assert_eq!(holds.gesture, fast_holds(gesture, false).gesture,
                "a memory transition must not masquerade as a gesture transition");
        }
    }

    /// The pure decision maps directly off the prior-value bool: false (was live) ⇒ Latch, true
    /// (already lost) ⇒ Ignore. Pins the contract the callback + the tests both depend on.
    #[test]
    fn device_lost_action_maps_prior_value() {
        assert_eq!(device_lost_action(false), DeviceLostAction::Latch);
        assert_eq!(device_lost_action(true), DeviceLostAction::Ignore);
    }

    /// The tick halts its GPU pumps IFF the device is lost — asserted against the REAL predicate the
    /// tick site calls (`if should_halt_gpu_pumps(gpu_lost) { return }`), not a local re-statement. So
    /// inverting or removing the production gate now fails this test (v0.8.74, M1 audit fix: the old
    /// version asserted a `|d| !d` closure defined in the test body — a tautology decoupled from the
    /// tick). Once lost, every pump is halted so a TDR never triggers a per-frame submit/create storm.
    #[test]
    fn gpu_pumps_gate_on_the_latch() {
        assert!(!should_halt_gpu_pumps(false), "live device: the pumps run (not halted)");
        assert!(should_halt_gpu_pumps(true), "lost device: the pumps are halted (no op storm)");
    }

    /// The adaptive scrub ceiling never drops below the fast-tier cap and never exceeds 4 K.
    #[test]
    fn adapt_max_for_brackets_the_fast_cap_and_4k() {
        // The macOS FALLBACK (screen_long == SCRUB_DIM_MIN) yields the 2880 cap the tester was
        // pinned to — sub-native on the 3024 panel: this is the pre-probe behaviour we lift off.
        assert_eq!(adapt_max_for(SCRUB_DIM_MIN), SCRUB_DIM_MAX); // 2048 → 2880 (the phantom ceiling)
        // Once the probe lands, the true panel long side becomes the ceiling (native scrub on Mac).
        assert_eq!(adapt_max_for(3024), 3024); // the tester's MacBook Pro 14 panel
        assert_eq!(adapt_max_for(3840), 3840); // a 4K screen
        assert_eq!(adapt_max_for(5120), 4096); // 5K clamps at the 4K ceiling
        assert_eq!(adapt_max_for(1280), SCRUB_DIM_MAX); // tiny screen floors at the fast cap
    }

    /// The boot-seed scrub resolution stays inside the fast-tier band [MIN, MAX].
    #[test]
    fn boot_scrub_dim_for_clamps_into_the_fast_band() {
        assert_eq!(boot_scrub_dim_for(SCRUB_DIM_MIN), SCRUB_DIM_MIN); // 2048 fallback → 2048 (field log)
        assert_eq!(boot_scrub_dim_for(3024), SCRUB_DIM_MAX); // big screen → capped at 2880
        assert_eq!(boot_scrub_dim_for(1500), SCRUB_DIM_MIN); // below the floor → floored
        assert_eq!(boot_scrub_dim_for(3840), SCRUB_DIM_MAX);
    }

    #[test]
    fn zoomed_detail_window_is_budget_honest() {
        let frame = 179_000_000u64; // 8192×5464 RGBA
        // The 16 GB workstation (detail budget ≈1.9 GB) banks 7 ahead.
        assert_eq!(zoomed_detail_ahead(1_895_000_000, frame), 7);
        // A floor-budget card (~1 frame) must NOT widen past what it can hold —
        // decoding frames straight into eviction is the churn this fn prevents.
        assert_eq!(zoomed_detail_ahead(180_000_000, frame), 1);
        // Huge budgets clamp at the ceiling (reversal-waste bound).
        assert_eq!(zoomed_detail_ahead(64_000_000_000, frame), DETAIL_AHEAD_ZOOM_MAX);
        // A zero estimate can't divide-by-zero.
        assert_eq!(zoomed_detail_ahead(1_895_000_000, 0), DETAIL_AHEAD_ZOOM_MAX);
    }

    #[test]
    fn detail_neighbor_gate_defers_only_a_fast_rhythm() {
        let thr = NAV_RATE_THRESHOLD;
        // Flag ON, not zoomed, not extended-still:
        assert!(!allow_detail_neighbors(true, false, 8.0, thr, false), "fast rhythm → defer");
        assert!(allow_detail_neighbors(true, false, 1.0, thr, false), "slow rhythm → allow");
        assert!(allow_detail_neighbors(true, false, 8.0, thr, true), "extended stillness → allow");
        // Flag OFF → the pre-v0.7.9 settle-only rule: ALWAYS allow, whatever the rate.
        assert!(allow_detail_neighbors(false, false, 8.0, thr, false), "flag off → old rule");
        // zoom_sharp bypass → ALWAYS allow (the §43 paced display path must never starve).
        assert!(allow_detail_neighbors(true, true, 8.0, thr, false), "zoom-sharp → allow");
    }

    #[test]
    fn upload_pick_drains_fast_lane_first_then_arrival_order() {
        // Backlog lanes in arrival order: detail, fast, detail, fast (true = fast lane).
        let lanes = [false, true, false, true];
        // Priority ON: the OLDEST fast job (index 1) jumps ahead of the two waiting detail jobs.
        assert_eq!(pick_upload_idx(lanes.iter().copied(), true), 1);
        // Priority OFF (flag off OR zoom-sharp bypass): strict arrival order = the front (index 0).
        assert_eq!(pick_upload_idx(lanes.iter().copied(), false), 0);
        // Priority ON, no fast pending → oldest detail (front).
        assert_eq!(pick_upload_idx([false, false, false].iter().copied(), true), 0);
        // Priority ON, all fast → front (already arrival order among the fast lane).
        assert_eq!(pick_upload_idx([true, true].iter().copied(), true), 0);
    }

    #[test]
    fn bench_probe_rides_the_fast_lane() {
        // The B4 upload probe must measure the SAME lane fast frames ride (§60), so a mixed-load
        // bench reflects the priority discipline rather than FIFO contention.
        let (tx, _rx) = std::sync::mpsc::channel::<f32>();
        assert!(is_fast_lane(&UploadJob::BenchProbe { w: 8, h: 8, n: 0, reply: tx }));
    }

    #[test]
    fn ram_l2_frame_does_not_preempt_when_detail_sched_off() {
        // LV14 (§6.0): the untested flag interaction — RAM L2 ON (so FromRam jobs exist) but the detail
        // scheduler OFF. The upload thread's gate is `priority = detail_sched && !zoom_sharp`; with the
        // scheduler off that's FALSE, so it reverts to strict arrival order and a FromRam (fast-lane)
        // frame must NOT jump ahead of a Detail job that arrived earlier. The ON case is asserted too, so
        // the test pins that the FLAG — not the lane classification — is what gates the reordering.
        let earlier_detail = UploadJob::Detail {
            dt: Detail {
                ticket: Default::default(), id: 1, gen: 0, epoch: 0, rgba: Vec::new(),
                w: 8, h: 8, ms: 0, gpu: false, skipped: None, yuv: None, base: 0,
            },
            started: Instant::now(),
            turns: 0,
            paced: false,
        };
        let from_ram = UploadJob::FromRam {
            ticket: Default::default(),
            rendition: Default::default(),
            id: 2, gen: 0, rgba: Arc::from(vec![0u8; 4]),
            w: 8, h: 8, blur: Arc::from(vec![0u8; 4]), bw: 2, bh: 2,
            dim: 8, turns: 0, sup: false, gamut: Gamut::Srgb, dst: Gamut::Srgb,
        };
        let menu = UploadJob::MenuBackdrop { layers: Vec::new(), stage: backdrop::Rect::new(0.,0.,8.,8.),
            region: backdrop::Rect::new(0.,0.,8.,8.), dst:Gamut::Srgb, chrome:[23;3] };
        let menu_jobs=[&from_ram,&menu,&earlier_detail];
        assert_eq!(pick_photo_upload(menu_jobs.iter().copied(),Some((0,1)),true),2,"displayed photo before menu");
        assert_eq!(pick_photo_upload(menu_jobs.iter().copied(),Some((0,9)),true),1,"menu before neighboring frames");
        assert_eq!(pick_photo_upload(menu_jobs.iter().copied(),None,false),0,"diagnostic FIFO remains FIFO");
        let jobs = [&from_ram, &earlier_detail];
        assert_eq!(pick_photo_upload(jobs.iter().copied(), Some((0,1)), true), 1,
            "displayed detail preempts a neighboring fast upload");
        assert_eq!(pick_photo_upload(jobs.iter().copied(), Some((1,1)), true), 0,
            "stale generation must not get foreground priority");
        assert_eq!(pick_photo_upload(jobs.iter().copied(), Some((0,1)), false), 0,
            "disabled scheduling preserves FIFO");
        assert_eq!(pick_photo_upload(jobs.iter().copied(), Some((0,2)), true), 0,
            "current preview still wins when it is the displayed photo");
        // The exhaustive lane classification (H3) on the REAL jobs: FromRam is fast, Detail is not.
        assert!(is_fast_lane(&from_ram), "a RAM-served frame rides the fast lane");
        assert!(!is_fast_lane(&earlier_detail), "a full-res detail frame is the detail lane");

        // Backlog in arrival order: [Detail @0, FromRam @1].
        let lanes = [is_fast_lane(&earlier_detail), is_fast_lane(&from_ram)];
        assert_eq!(lanes, [false, true], "arrival order: earlier Detail, then FromRam");

        let zoom_sharp = false;
        let detail_sched_off = false;
        let detail_sched_on = true;
        // detail_sched OFF → priority false → take the FRONT: the earlier Detail, NOT the fast FromRam.
        assert_eq!(
            pick_upload_idx(lanes.iter().copied(), detail_sched_off && !zoom_sharp),
            0,
            "ram_l2 ON + detail_sched OFF must revert to arrival order (FromRam does not preempt Detail)"
        );
        // detail_sched ON → the fast-lane FromRam preempts (index 1) — the reordering is flag-gated.
        assert_eq!(
            pick_upload_idx(lanes.iter().copied(), detail_sched_on && !zoom_sharp),
            1,
            "detail_sched ON: the fast-lane FromRam preempts the earlier Detail"
        );
    }

    #[test]
    fn budgets_never_below_floors_and_grow_with_vram() {
        // Even a starved card keeps a usable scrub buffer + one detail frame…
        let tiny = budgets_for_vram(512_000_000, 3840);
        assert!(tiny.fast >= FAST_BUDGET_MIN, "fast budget floor");
        assert!(tiny.detail >= DETAIL_BUDGET_MIN, "detail budget floor");
        assert!(tiny.ahead >= PREFETCH_AHEAD && tiny.behind >= PREFETCH_BEHIND);
        // …and more VRAM buys a strictly bigger scrub budget.
        let big = budgets_for_vram(16_000_000_000, 3840);
        assert!(big.fast > tiny.fast, "budgets scale up with VRAM");
    }

    /// R3 — **THE FAST WORKER DECODES A FAR JOB WHEN IT IS THE HOVER ASK. THE ROW THAT WOULD
    /// HAVE CAUGHT THE FIELD BUG.**
    ///
    /// Round 31 rowed the hand-off (`support::pump_pop`) and the pump's queue and stopped there;
    /// nothing drove `run_fast_job`, so the worker's chase-latest skip — which popped the hover's
    /// far ask and discarded it, silently, on every tick, while the card said "Loading…" — was
    /// never in front of a test. This row calls the SAME function both pool shapes call (the fixed
    /// pool's dequeue loop, and on macOS the elastic worker's `Job::Fast` arm), on a real
    /// decodable JPEG, with `current` 500 shots away, and reads the frame channel.
    ///
    /// Leg (a), the ask published: a `Decoded` for that index ARRIVES, the job reports it sent,
    /// and `inflight` is left to the tick's drain. Leg (b), no ask (`-1`): nothing arrives and the
    /// worker self-clears — the chase-latest rule still holds for the prefetch window's own
    /// speculative asks, which is what makes leg (a) an exemption rather than a deletion.
    ///
    /// FALSIFIER (L28), RUN: drop the `idx as i64 != hover_ask` term from `support::fast_job_stale`
    /// and leg (a) reddens with `left: None right: Some(0)` — which is the red this row was FIRST
    /// run against, on the pre-fix worker, before either call site was changed.
    #[test]
    fn the_fast_worker_decodes_a_far_job_when_it_is_the_hover_ask() {
        // A real, decodable JPEG in a PROCESS-UNIQUE temp dir — `posture::tests::tiny_jpeg_shots`'
        // recipe, and `falcon_decode::scan_folder` mints the `Shot` the worker reads, so nothing
        // in the decode path is a stand-in, and no image of the owner's is read.
        let dir = std::env::temp_dir().join(format!("falcon_fastjob_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (64u32, 48u32);
        let mut rgb = vec![0u8; (w as usize) * (h as usize) * 3];
        for (i, px) in rgb.iter_mut().enumerate() {
            *px = ((i * 37) & 0xff) as u8; // non-flat, so the file carries real AC coefficients
        }
        let bytes = falcon_decode::encode_jpeg_rgb(&rgb, w, h, 90).expect("encode the fixture");
        std::fs::write(dir.join("hover.jpg"), &bytes).expect("write the fixture");
        let shots = falcon_decode::scan_folder(&dir).expect("scan the fixture folder");
        assert_eq!(shots.len(), 1, "premise: exactly one shot for the worker to be asked for");

        // The worker context, headless: the pump a worker would have popped from, `current` at 500
        // (so index 0 is far by any measure), and an mpsc whose RECEIVER this row holds.
        let (tx, rx) = std::sync::mpsc::sync_channel::<Decoded>(4);
        let (derive_tx, _derive_rx) = std::sync::mpsc::sync_channel::<support::DeriveJob>(1);
        let pump: Arc<(Mutex<Pump>, Condvar)> = Arc::new((
            Mutex::new(Pump {
                claims: Default::default(), list: Default::default(), retired: Vec::new(), times: None,
                queue: VecDeque::new(),
                inflight: HashSet::new(),
                costly_q: HashSet::new(),
                costly_inflight: HashSet::new(),
                deferred: Default::default(), local_only_q: HashSet::new(),
            }),
            Condvar::new(),
        ));
        let hover_ask = Arc::new(AtomicI64::new(-1));
        let ctx = FastWorkerCtx {
            camera: None,
            pump: pump.clone(),
            cur_atomic: Arc::new(AtomicUsize::new(500)),
            hover_ask: hover_ask.clone(),
            tx,
            shots: Arc::new(Mutex::new(identity::LiveList::unlanded(shots))),
            generation: Arc::new(AtomicU64::new(0)),
            scrub_dim_atomic: Arc::new(AtomicU32::new(2048)),
            fast_super: Arc::new(AtomicBool::new(false)),
            async_blur: Arc::new(AtomicBool::new(false)),
            frost_thumb: Arc::new(AtomicBool::new(false)),
            frost_map: Arc::new(Mutex::new(HashMap::new())),
            frost_misses: Arc::new(AtomicUsize::new(0)),
            fast_decodes: Arc::new(AtomicUsize::new(0)),
            fast_memory: Default::default(), fast_failed: Arc::new(Mutex::new(HashSet::new())),
            orient_cache: Arc::new(Mutex::new(OrientCache::new())),
            detail_dim: Arc::new(AtomicU32::new(2560)),
            adapt_max: 2880,
            raw_mode: Arc::new(AtomicBool::new(false)),
            det_epoch: Arc::new(AtomicU64::new(0)),
            derive_tx,
            cloud_skipped: Arc::new(Mutex::new(HashSet::new())),
        };

        // ── LEG (a): the hover is asking for index 0, and index 0 is 500 shots from `current`.
        hover_ask.store(0, Ordering::Relaxed);
        pump.0.lock().unwrap().inflight.insert(0); // as `support::pump_pop` would have left it
        let sent = run_fast_job(&ctx, 0, 1, false);
        let got = rx.try_recv().ok().map(|d| d.id);
        assert_eq!(
            got,
            Some(0),
            "the hover's ask is far BY DEFINITION: the worker that pops it must decode it, not \
             discard it as a stale window job (the 2026-09-07 field report)"
        );
        assert!(sent, "…and the job reports that it sent a frame");
        assert!(
            pump.0.lock().unwrap().inflight.contains(&0),
            "…and leaves `inflight` to the tick's drain, which is what a SENT frame means"
        );

        // ── LEG (b): the same far index with no ask standing — the chase-latest rule, intact.
        pump.0.lock().unwrap().inflight.insert(0);
        hover_ask.store(-1, Ordering::Relaxed);
        let sent = run_fast_job(&ctx, 0, 1, false);
        assert!(rx.try_recv().is_err(), "a far job nobody asked for is still skipped");
        assert!(!sent, "…and the worker reports that it sent nothing");
        assert!(
            !pump.0.lock().unwrap().inflight.contains(&0),
            "…and self-clears `inflight`, because no frame will arrive to clear it"
        );

        // ── 2026-10-28 (the cloud-only round, design 4): A PREVIEW AHEAD NEVER READS A FILE THAT
        // IS ONLY IN THE CLOUD. The same worker, the same real file, the probe standing in for a
        // placeholder (no test can make one). See `a_preview_ahead_never_reads_a_cloud_only_file`.
        hover_ask.store(0, Ordering::Relaxed); // within reach, so only the cloud rule can refuse it
        let cloud = |_: &std::path::Path| true;
        // (c) marked (nobody is looking at it), not the current photo: refused before any read —
        //     no frame, nothing latched, `inflight` and the cost mark released, the file noted.
        {
            let mut p = pump.0.lock().unwrap();
            p.inflight.insert(0);
            p.costly_inflight.insert(0);
        }
        let sent = run_fast_job_with(&ctx, 0, 1, true, cloud);
        assert!(!sent && rx.try_recv().is_err(), "a cloud-only file ahead is not decoded");
        assert!(ctx.fast_failed.lock().unwrap().is_empty(), "…and is not a failure");
        {
            let p = pump.0.lock().unwrap();
            assert!(!p.inflight.contains(&0) && !p.costly_inflight.contains(&0), "…its slot is free");
        }
        assert!(
            ctx.cloud_skipped.lock().unwrap().contains(&(0, 0, support::CloudFile::Finished)),
            "…and its file is noted, so the tick asks no more"
        );
        // (d) the same job unmarked (a photo on screen): read, as viewing may download.
        ctx.cloud_skipped.lock().unwrap().clear();
        pump.0.lock().unwrap().inflight.insert(0);
        assert!(run_fast_job_with(&ctx, 0, 1, false, cloud), "the photo on screen is decoded");
        assert_eq!(rx.try_recv().ok().map(|d| d.id), Some(0));
        // (e) marked, but it has become the current photo since: read.
        ctx.cur_atomic.store(0, Ordering::Relaxed);
        assert!(run_fast_job_with(&ctx, 0, 1, true, cloud), "the current photo is never refused");
        assert_eq!(rx.try_recv().ok().map(|d| d.id), Some(0));
        // (f) marked and far, the file on this device: read as before.
        ctx.cur_atomic.store(500, Ordering::Relaxed);
        assert!(run_fast_job_with(&ctx, 0, 1, true, |_: &std::path::Path| false), "a local file is decoded");
        assert_eq!(rx.try_recv().ok().map(|d| d.id), Some(0));
        assert!(ctx.cloud_skipped.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
#[test]
fn handoff_148_photo_return_window_survives_zero_byte_parked_expiry() {
    let _ids = crate::identity::test_ids(16);
    let mut store = crate::L2Store::new(crate::l2::L2_BOOT_FLOOR, 16 << 30);
    let c = 5;
    let explicit = crate::support::ExplicitSet::new(c, false, 0, 0, 16, None, -1);
    for i in 0..16 {
        store.insert_developed(i, crate::l2::DevelopedFrame {
            epoch: 7, w: 1, h: 1,
            pixels: std::sync::Arc::new(crate::l2::DevelopedPixels::OutputRgba(vec![0; 4])),
        }, c, &|i| explicit.holds(i));
    }
    // The Library has scrolled to the other end. The photo window stays around its last photo.
    super::trim_parked_photo_ram(&mut store, 0, &|i| i.abs_diff(15), &explicit, (c, 16, 1));
    let kept: Vec<_> = (0..16).filter(|&i| store.developed(i, 7).is_some()).collect();
    assert_eq!(kept, [4, 5, 6, 7, 8], "falsifier: expire the normal detail neighbours on return");
    assert_eq!(store.bytes(), 20);
}


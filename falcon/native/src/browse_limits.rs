//! Browse mode, adaptive resolution, rate and cache meter, and both benchmark flows.
//! Entry points: State construction, the original callback positions, and the ordered frame steps.
//! Readable by others: the sampled verdict, current browse rate, benchmark liveness, and
//! the detail pacing inputs for Navigation and Render. Render supplies its existing budget,
//! cache, upload and displayed-count handles. Frame keeps the presentation counter and log.

use crate::*;

#[derive(Clone, Copy)]
pub(crate) struct DetailRate<'a>(&'a Cell<f32>);

impl<'a> DetailRate<'a> {
    pub(crate) fn new(cell: &'a Cell<f32>) -> Self {
        Self(cell)
    }
}

pub(crate) trait MeasuredRate {
    fn get(&self) -> f32;
    fn set(&self, value: f32);
}

impl MeasuredRate for DetailRate<'_> {
    fn get(&self) -> f32 {
        self.0.get()
    }

    fn set(&self, value: f32) {
        self.0.set(value);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DetailProbe<'a>(&'a RefCell<support::DetailPace>);

impl<'a> DetailProbe<'a> {
    pub(crate) fn new(cell: &'a RefCell<support::DetailPace>) -> Self {
        Self(cell)
    }
}

/// Retains the original leaf guard through consecutive hold/pace updates.
pub(crate) struct PaceUpdate<'a>(std::cell::RefMut<'a, support::DetailPace>);

impl PaceUpdate<'_> {
    pub(crate) fn note_pace(&mut self, fps: f32, interval_ms: u64, at_hold: bool) {
        self.0.note_pace(fps, interval_ms, at_hold);
    }

    pub(crate) fn note_hold(&mut self) {
        self.0.note_hold();
    }

    pub(crate) fn on_step(&mut self, next: usize, now: Instant) -> (bool, Option<support::DetailPaceSample>) {
        (self.0.was_held(), self.0.on_step(next, now))
    }

    pub(crate) fn note_landing(&mut self, idx: usize, at: Instant) {
        self.0.note_landing(idx, at);
    }
}

pub(crate) trait PaceEvents {
    fn borrow_mut(&self) -> PaceUpdate<'_>;
}

impl PaceEvents for DetailProbe<'_> {
    fn borrow_mut(&self) -> PaceUpdate<'_> {
        PaceUpdate(self.0.borrow_mut())
    }
}

// SHIM until the headless browse rigs pass owner-issued pacing inputs.
#[cfg(test)]
impl MeasuredRate for Cell<f32> {
    fn get(&self) -> f32 {
        Cell::get(self)
    }

    fn set(&self, value: f32) {
        Cell::set(self, value);
    }
}

#[cfg(test)]
impl PaceEvents for RefCell<support::DetailPace> {
    fn borrow_mut(&self) -> PaceUpdate<'_> {
        PaceUpdate(RefCell::borrow_mut(self))
    }
}

pub(crate) struct Adaptation {
    adapt_want: Rc<Cell<u32>>,
    adapt_want_super: Rc<Cell<bool>>,
    bias_engaged_seen: Rc<Cell<Option<bool>>>,
    mode_hold_ask: Rc<Cell<bool>>,
    bias_since: Rc<RefCell<Instant>>,
    bias_applied: Rc<Cell<bool>>,
    user_super_applied: Rc<Cell<bool>>,
    adapt_since: Rc<RefCell<Instant>>,
}

impl Adaptation {
    pub(crate) fn new(boot_dim: u32) -> Self {
        // adaptive-resolution target debounce (don't re-decode mid drag-resize)
        let adapt_want = Rc::new(Cell::new(boot_dim));
        let adapt_want_super = Rc::new(Cell::new(true)); // Quality sub/supersample debounce target
        // v0.8.196 fix tail (skeptic B, R6): the SAMPLING BIAS's own debounce, and the user's own tier as
        // the step last applied it. The bias is the one efficiency consumer whose every edge costs a
        // window of re-decodes, so it waits `EFFICIENCY_BIAS_DEBOUNCE_MS` for the posture to mean it;
        // `user_super_applied` is what tells a POSTURE flip from a USER flip at the apply site.
        let bias_engaged_seen = Rc::new(Cell::new(None::<bool>));
        // 2026-10-26 (round 2a): the ask toast's battery pill asks the tick to hold the saved mode until
        // the power source changes; the tick takes the ask (see `mode_hold` at the tick's state).
        let mode_hold_ask = Rc::new(Cell::new(false));
        let bias_since = Rc::new(RefCell::new(Instant::now()));
        let bias_applied = Rc::new(Cell::new(false));
        let user_super_applied = Rc::new(Cell::new(true));
        let adapt_since = Rc::new(RefCell::new(Instant::now()));
        Self {
            adapt_want, adapt_want_super, bias_engaged_seen, mode_hold_ask,
            bias_since, bias_applied, user_super_applied, adapt_since,
        }
    }
}

pub(crate) struct State {
    adaptation: Adaptation,
    fps_at: Rc<RefCell<Instant>>,
    fps_renders: Rc<Cell<u64>>,
    pub(crate) cur_fps: Rc<Cell<u32>>,
    detail_fps: Rc<Cell<f32>>,
    detail_pace: Rc<RefCell<support::DetailPace>>,
    bench_running: Rc<Cell<bool>>,
    cache_meter_reading: Cell<Option<MeterReading>>,
}

impl State {
    pub(crate) fn new(adaptation: Adaptation) -> Self {
        let fps_at = Rc::new(RefCell::new(Instant::now()));
        let fps_renders = Rc::new(Cell::new(0u64));
        let cur_fps = Rc::new(Cell::new(0u32));
        // §43: sustained full-res LANDING rate (EMA fps) — the zoomed always-sharp browse caps to this
        // so it paces to what decode+convert+upload really sustains (the bench times decode ONLY, which
        // over-reports). 0 = not yet measured (falls back to bench).
        let detail_fps = Rc::new(Cell::new(0.0f32));
        // v0.8.124 (R4): the pace probe that decides what a landing is EVIDENCE of — see
        // `support::DetailPace`. It replaces a bare `RefCell<Instant>` seeded with `Instant::now()`,
        // whose "previous landing" at process start was really "boot", and at a folder swap was really
        // "the previous folder's last landing". Both are `None` now, and the swap clears it beside the
        // `detail_fps` zeroing, so no non-browse interval can ever seed the EWMA at full weight.
        let detail_pace = Rc::new(RefCell::new(support::DetailPace::default()));
        // benchmark (runs on a worker thread; flag guards re-entry)
        let bench_running = Rc::new(Cell::new(false));
        Self {
            adaptation, fps_at, fps_renders, cur_fps, detail_fps, detail_pace, bench_running,
            cache_meter_reading: Cell::new(None),
        }
    }
}

impl Shared {
    pub(crate) fn detail_browse_rate(&self) -> DetailRate<'_> {
        DetailRate::new(&self.browse_limits.detail_fps)
    }

    pub(crate) fn detail_browse_probe(&self) -> DetailProbe<'_> {
        DetailProbe::new(&self.browse_limits.detail_pace)
    }

    pub(crate) fn browse_bench_running(&self) -> bool {
        self.browse_limits.bench_running.get()
    }

    pub(crate) fn cache_meter_reading(&self) -> Option<MeterReading> {
        self.browse_limits.cache_meter_reading.get()
    }

    pub(crate) fn photo_bar_behind_target(&self) -> usize {
        self.cache_meter_reading().filter(|reading| reading.feed != MeterFeed::Library)
            .map_or(0, |reading| reading.before.1)
    }
}

type BenchChannel = (Sender<Option<BenchResult>>, Receiver<Option<BenchResult>>);
type PostureChannel = (Sender<()>, Receiver<()>);

pub(crate) fn benchmark_channels() -> (BenchChannel, PostureChannel) {
    let (bench_tx, bench_rx) = channel::<Option<BenchResult>>(); // §43 benchmark results (None = folder emptied)
    // v0.9.9 (P6): a one-shot completion signal for the TEMPORARY dev posture bench. It shares the §43
    // `bench_running` guard but is LOG-ONLY — it never sends a BenchResult; the worker sends `()` here
    // when done and the tick drain clears the shared guard on the UI thread (drain_bench is untouched).
    let (posture_done_tx, posture_done_rx) = channel::<()>();
    ((bench_tx, bench_rx), (posture_done_tx, posture_done_rx))
}

pub(crate) fn wire_fps(app: &MainWindow) {
    // ── settings / speed callbacks ──
    let awz = app.as_weak();
    app.on_set_fps(move |fps| {
        if let Some(a) = awz.upgrade() {
            let f = fps.clamp(1.0, 120.0);
            a.set_scrub_fps(f);
            a.set_fps_text(support::fps_title(f));
        }
    });
}

/// The benchmark's best for a mode's limit, off the window: the browse-sustained rate at the preview
/// tier the mode browses at. Every reader of the window's benchmark for the speed limits takes it
/// here: the mode's limits each tick (the greyed stops, the panel's line with the rate), Custom's
/// typed speed, Balanced's limit on Custom's card and the ask before a mode change. Any benchmark
/// result counts, from the current folder or from generated test images, on Windows and on a Mac
/// alike (the owner, 7 December 2026: "3 should show the speed limit like windows").
pub(crate) fn bench_best_fps(app: &MainWindow, tier_super: bool) -> Option<f32> {
    support::mode_bench_fps(app.get_benchmarked(), app.get_bench_sub_fps(), app.get_bench_super_fps(), tier_super)
}

pub(crate) fn wire_mode(
    app: &MainWindow,
    state: &State,
    toast_counts_unread: &Rc<Cell<bool>>,
    toast_left: &Rc<Cell<i32>>,
) {
    let mode_hold_ask = &state.adaptation.mode_hold_ask;
    // v0.8.171 (OWNER RULING): HEIC speed priority. One store, like  beside it — the
    // router reads the atomic per decode, so there is nothing to invalidate and nothing to un-set
    // (L43). Persisted off the Slint property by `build_settings` on the ~1 s dirty compare.
    // 2026-10-26 (round 2a, owner rulings): THE MODE ROW. One store, like the rows beside it — the
    // tick re-reads the atomic every pass, so there is nothing to invalidate, no folder to reopen and
    // no latch to un-set (L43). The tick logs the mode IN EFFECT off its own decision, so this line
    // reports only what the user chose (on battery the mode in effect may still be Power saver).
    app.on_set_mode(|m| {
        let live = support::set_saved_mode(m);
        log_event(&format!("mode: {} chosen", support::mode_log_name(live)));
    });
    app.on_set_battery_power_saver(|on| {
        support::set_battery_power_saver(on);
        log_event(&format!("mode: Eco on battery {}", if on { "on" } else { "off" }));
    });
    // The background wait: a stop sends its seconds; the typed value is parsed and brought into the
    // 5 s – 5 min range (the CustomSeg contract: the caller validates and restores keyboard focus).
    app.on_set_bg_wait_custom({
        let awz = app.as_weak();
        move |t| {
            if let (Ok(v), Some(a)) = (t.trim().parse::<f32>(), awz.upgrade()) {
                if v.is_finite() {
                    let s = (v.round().max(0.0) as u32).clamp(support::BG_WAIT_MIN_S, support::BG_WAIT_MAX_S);
                    a.set_bg_wait_s(s as i32);
                }
            }
        }
    });
    // 2026-10-27 (round 2b): Custom's typed numbers. One callback for the card's rows — the row and
    // the text — parsed and brought into the row's range (the CustomSeg contract: the caller
    // validates; the markup restores keyboard focus). The speed is held to this machine's best when a
    // benchmark result exists (`support::custom_ceiling`), so the card never shows a limit the
    // tick would not spend. A stop writes its property directly in the markup.
    app.on_set_custom_number({
        let awz = app.as_weak();
        move |row, t| {
            let Some(a) = awz.upgrade() else { return };
            let bench = bench_best_fps(&a, a.get_quality_super() != 0);
            if let Some(c) = support::custom_typed(support::custom_limits_of(&a), row, &t, bench) {
                support::set_custom_limits_on(&a, c);
            }
        }
    });
    // ── THE SPEED PANEL'S PICK, AND THE ASK BEFORE A MODE CHANGE ─────────────────────────────────
    //
    // A stop above the mode's limit is greyed. Picking one (or typing a custom rate above it) does
    // not change the speed: a toast asks, with two pills (owner's wording, 26 October). When Power
    // saver is in effect only because of the power state, the toast says so and offers the saved
    // mode until the power source changes instead. The ask's subject rides on three toast properties
    // (`toast-mode-ask`, `-target`, `-fps`), cleared by every raise and every dismissal with the
    // rating question's flag (`support::clear_bulk_ask`), so a stale pill can never act.
    {
        let awz = app.as_weak();
        let tcu = toast_counts_unread.clone();
        let tleft = toast_left.clone();
        app.on_pick_fps(move |fps| {
            let Some(a) = awz.upgrade() else { return };
            let f = fps.clamp(1.0, 120.0);
            let limit = a.get_mode_limit_fps();
            let in_effect = support::mode_from_settings(a.get_mode_in_effect());
            let forced = a.get_mode_forced();
            // Balanced's own limit at the user's preview tier, for a pick made in Power saver.
            let bench = bench_best_fps(&a, a.get_quality_super() != 0);
            let balanced_limit = support::mode_ceiling(support::MODE_BALANCED, bench).0;
            let ask = support::mode_ask(f, limit, in_effect, forced != 0, support::saved_mode(), balanced_limit);
            let (text, kind, target, yes, no) = match ask {
                None => {
                    a.invoke_set_fps(f);
                    return;
                }
                Some(support::ModeAsk::Hold { saved }) => {
                    let text = if forced == 2 {
                        tr_format!("{mode} is on because Battery saver is on.", mode = support::mode_name(support::MODE_POWER_SAVER))
                    } else {
                        tr_format!(
                            "{mode} is on because Falcon is running on battery.",
                            mode = support::mode_name(support::MODE_POWER_SAVER)
                        )
                    };
                    let yes = tr_format!("Use {mode} until the power source changes", mode = support::mode_name(saved));
                    (text, 2, saved, yes, tr_format!("Keep {mode}", mode = support::mode_name(support::MODE_POWER_SAVER)))
                }
                Some(support::ModeAsk::Switch { target }) => {
                    let text = tr_format!(
                        "{fps} photos/s needs {mode}.",
                        fps = f.round() as i32,
                        mode = support::mode_name(target)
                    );
                    let yes = tr_format!("Switch to {mode}", mode = support::mode_name(target));
                    (text, 1, target, yes, tr_format!("Keep {mode}", mode = support::mode_name(in_effect)))
                }
            };
            // Raise FIRST (every raise clears every other raiser's pills, this one's included),
            // then arm the ask's subject on the card.
            show_transient_toast(&a, &tcu, &tleft, &text, 10_000);
            a.set_toast_mode_yes(yes.into());
            a.set_toast_mode_no(no.into());
            a.set_toast_mode_target(i32::from(target));
            a.set_toast_mode_fps(f);
            a.set_toast_mode_ask(kind);
            log_event(&format!(
                "mode: {} fps is above {}'s limit of {} — asked before changing anything",
                f.round() as i32,
                support::mode_log_name(in_effect),
                limit.round() as i32
            ));
        });
    }
    {
        // [Switch to …] / [Use … until the power source changes]: ONE call. The handler takes the
        // ask's subject, dismisses the card (which clears it), and only then acts — the
        // `bulk-rate-yes` order (F-P1 rule 4), so the act cannot be undone by its own dismissal.
        let awz = app.as_weak();
        let hold = mode_hold_ask.clone();
        app.on_mode_ask_yes(move || {
            let Some(a) = awz.upgrade() else { return };
            let (kind, target, fps) = (a.get_toast_mode_ask(), a.get_toast_mode_target(), a.get_toast_mode_fps());
            a.invoke_dismiss_toast();
            match kind {
                1 => {
                    let live = support::set_saved_mode(target);
                    a.set_mode(i32::from(live));
                    log_event(&format!("mode: {} chosen from the speed panel", support::mode_log_name(live)));
                }
                2 => {
                    hold.set(true);
                    log_event(&format!(
                        "mode: {} until the power source changes, from the speed panel",
                        support::mode_log_name(support::mode_from_settings(target))
                    ));
                }
                _ => return, // no question is armed: nothing to answer
            }
            a.invoke_set_fps(fps);
        });
    }
}

pub(crate) fn wire_benchmarks(
    app: &MainWindow,
    state: &State,
    shots: &Arc<Mutex<identity::LiveList>>,
    bench_tx: &Sender<Option<BenchResult>>,
    posture_done_tx: &Sender<()>,
    use_nvjpeg: &Arc<AtomicBool>,
    async_blur: &Arc<AtomicBool>,
    upload_job_tx: &std::sync::mpsc::SyncSender<UploadJob>,
    detail_cap: &Rc<Cell<u32>>,
    detail_budget: &Rc<Cell<u64>>,
    nworkers: usize,
    cores: usize,
    nvjpeg_avail: bool,
) {
    let bench_running = &state.bench_running;
    // ── benchmark: measure decode throughput at the scrub + zoom tiers ──
    // Runs on a worker thread; decodes fresh (uncached) frames and times them — cache state can't
    // skew it. §43: three timings — the image's sub/super DCT tiers bracketing THIS screen (CPU
    // pool, the scrub path) + native full res (nvJPEG SERIAL — one hardware unit, the zoom path —
    // or the parallel CPU decode without CUDA). SOURCE is the user's choice: the open folder's real
    // photos (W from their actual size), or synthetic frames the app generates at a target MP and
    // deletes (so you can bench for a bigger camera with no such folder open).
    let bench_running_cb = bench_running.clone();
    let shots_bench = shots.clone();
    let bench_tx_cb = bench_tx.clone();
    let use_nv_bench = use_nvjpeg.clone();
    let async_blur_bench = async_blur.clone(); // B4: bench the pool at its real per-frame work (blur mip)
    let bench_upload_tx = upload_job_tx.clone(); // B4: probe the REAL upload thread for the staging rate
    let detail_cap_bench = detail_cap.clone(); // §60: mixed-bench detail probe mirrors THIS machine's real detail-upload ceiling
    // v0.8.174 (F2b): …and the BUDGET beside it — `budgets_for_vram` is the authority on how many
    // bytes this card can carry, and the probe's cumulative target is now bounded by it.
    let detail_budget_bench = detail_budget.clone();
    let awz = app.as_weak();
    app.on_run_benchmark(move |force_synthetic| {
        if bench_running_cb.get() {
            return;
        }
        // v0.8.81 hotfix 2: the welcome's no-folder run passes force_synthetic=true — the synthetic
        // (target-MP) path for THAT run only. The persisted "Benchmark with" seg
        // (bench_use_synthetic, saved off the property by build_settings) is never written here, so
        // the user's Settings choice survives. Settings' own button always passes false.
        let synthetic = force_synthetic
            || awz.upgrade().map(|a| a.get_bench_use_synthetic()).unwrap_or(false);
        // Current-folder mode: guard the empty folder BEFORE flipping any flags (with no shots the
        // worker would index snap[j % 0] and panic, and the button would hang on "Benchmarking…" —
        // B3). Synthetic mode makes its OWN images, so it needs no open folder.
        // 1.0.15 (review R1): a refused run is a run with no usable result — it clears the previous
        // one exactly as the drain's `None` arm does, so the old recommendation can't stay live.
        if !synthetic && shots_bench.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            if let Some(a) = awz.upgrade() {
                support::show_bench_no_result(&a);
            }
            return;
        }
        bench_running_cb.set(true);
        // Capture the screen long side on the UI thread (a cheap syscall, but keep it off the
        // worker); the worker derives W + the bracketing tiers from the chosen source.
        let screen_s = screen_long();
        let target_mp = awz.upgrade().map(|a| a.get_bench_target_mp()).unwrap_or(45);
        // §60: the machine's ACTUAL detail-upload ceiling — budgets_for_vram (~266) derives this as
        // 8192 on a capable card, roi_base on a weak one. Read live on the UI thread (so a Simulate-
        // VRAM override is honoured too) and moved into the worker, so the mixed stage's detail probe
        // is sized to the REAL detail upload — not the unconditional 8192 that over-stressed weak
        // machines ~4–10× (their real detail uploads cap at roi_base).
        let detail_cap_now = detail_cap_bench.get();
        // v0.8.174 (F2b): the same read for the budget — the probe's cumulative staging target is
        // min(800 MB, this card's detail budget), so a shared-memory iGPU is never asked to hold a
        // desktop card's figure. Live, like the cap beside it (Simulate VRAM moves both).
        let detail_budget_now = detail_budget_bench.get();
        // v0.8.174 (F1): ARM the run's OOM latch — the one thing that un-sets it (L43). Done on the
        // UI thread before the worker spawns, so no probe can read a signal left over from a
        // previous run (or from ordinary VRAM pressure earlier in the session).
        // v0.8.183 (W4): the belt behind the lease — `BENCH_OOM` is the second thing that can quiet
        // a detail-probe injector, so a run must not clear it out from under one that is still
        // alive. With the lease this is unreachable; saying so out loud costs one relaxed load.
        if support::bench_injectors_live() == 0 {
            support::bench_oom_arm();
        } else {
            support::log_event(
                "benchmark: an injector lease is still live — leaving the OOM latch armed",
            );
        }
        if let Some(a) = awz.upgrade() {
            a.set_bench_running(true);
            a.set_bench_text(if synthetic { i18n::tr("generating test images…").into() } else { i18n::tr("benchmarking…").into() });
        }
        let shots_bench = shots_bench.clone();
        let bench_tx_cb = bench_tx_cb.clone();
        let use_nv = use_nv_bench.load(Ordering::Relaxed);
        // B4: read the blur flag ONCE here (the pool reads the same atomic per frame) so the bench
        // workers do the exact same per-frame work production does — decode + the 160 px blur mip
        // when async_blur is on, plain decode when off.
        let use_blur = async_blur_bench.load(Ordering::Relaxed);
        let bench_upload_tx = bench_upload_tx.clone();
        std::thread::spawn(move || {
            // v0.8.67 (D): panic guard — the welcome panel drives this SAME worker, and a stranded
            // `bench_running` would hang BOTH Run-benchmark buttons on "Benchmarking…" forever (the
            // flag only clears through the drain). Mirrors the posture-round guard pattern: catch,
            // log honestly, send None (drain_bench clears the flags; nothing is marked benchmarked).
            let tx_guard = bench_tx_cb.clone();
            let bench_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // Resolve (snapshot, W, temp-dir-guard) for the chosen source. The guard (Some only in
            // synthetic mode) deletes the generated frames when this closure returns — including
            // every early return + any panic below.
            let (snap, w, _tmp) = if synthetic {
                let long = mp_to_long_side(target_mp);
                match synth_bench_dir(long, BENCH_FULLRES_SRC_MAX) {
                    Some(guard) => {
                        // Wrap to match the folder branch's `Arc<Vec<Shot>>` (the shots mutex holds an Arc).
                        // M2: honest log if the just-generated synthetic dir somehow can't be read (a real
                        // bug on a dir we just wrote); the empty-shots bench path below degrades gracefully.
                        let shots = Arc::new(scan_folder(&guard.0).unwrap_or_else(|e| {
                            log_event(&format!("posture/bench: couldn't read synthetic dir {} ({e})", guard.0.display()));
                            Vec::new()
                        }));
                        (shots, long, Some(guard))
                    }
                    None => {
                        let _ = bench_tx_cb.send(None); // generation failed — clear the flags
                        return;
                    }
                }
            } else {
                let shots = shots_bench.lock().unwrap_or_else(|e| e.into_inner()).clone();
                // W = the folder's real image long side, so the tiers bracket the screen for the
                // images actually on disk. Take the MAX over a bounded header-read sample (not the
                // first-by-stem image — a mixed folder with a small web export sorted first would
                // otherwise benchmark the wrong tier; review finding). The largest shot is the real
                // browse-cost driver. Fall back to the target MP if no header reads.
                let w = shots
                    .iter()
                    // v1.0.0-rc TAIL 3 (verifier Y4): the bound is NOT sized for a 256 KB read any
                    // more — R3 deleted that window. It is sized for the per-shot OPEN + marker
                    // walk, whose cost is one file handle and a few KB of sequential read
                    // (~14–35 µs per file on warm NVMe, measured in §C.5), so 64 keeps this boot
                    // benchmark's own probing off the critical path on a folder of any size.
                    .take(64)
                    .filter_map(source_dimensions)
                    .map(|(a, b)| a.max(b))
                    .max()
                    .unwrap_or_else(|| mp_to_long_side(target_mp));
                (shots, w, None)
            };
            let n = snap.len();
            if n == 0 {
                let _ = bench_tx_cb.send(None); // folder emptied / scan produced nothing
                return;
            }
            // §43-SPEC: sub/super = the image's DCT tiers BRACKETING the physical screen
            // (screen-AND-image-relative — super = tier ≥ S, sub = the one below).
            let (sub_res, super_res) = bench_tiers(w, screen_s);
            // Scale the frame count to the pool width so every worker gets enough frames for
            // clean work-stealing. A FIXED 24 badly undercounted a 16-wide pool (~1.5 frames/worker
            // → the wall-time was dominated by thread-spawn + stragglers, reading ~39 f/s where the
            // pool actually sustains ~48; spike PLAN §35.16). ~6 frames/worker sits on the plateau.
            let bench_frames = (nworkers * BENCH_FRAMES_PER_WORKER).max(48);
            // Parallel decode of `bench_frames` frames (work-stolen across nworkers); returns
            // wall-time seconds. Same path the scrub pool uses → realistic throughput. B4: when
            // `use_blur` (the async_blur flag) is on, each worker ALSO builds the 160 px frosted-
            // glass mip — the identical `downscale_rgba` the live pool now runs per frame — so the
            // decode number reflects the real per-frame pool cost, not a blur-free lower bound.
            // 1.0.15: returns (SUCCESSFUL decodes, seconds) — `support::bench_pool_run` — and the
            // rate counts only those (`support::bench_rate`, 0 when nothing decoded).
            let run = |res: u32, label: Option<&str>| -> (usize, f32) {
                let timing = crate::preview_timing::Bench::new(label.is_some());
                let result = support::bench_pool_run(nworkers, bench_frames, |j| timing.job(|| {
                    let Some(shot) = snap.get(j % n) else { return false };
                    // super=true pins the decode to the DCT stop ≥ res — and the §43 tiers ARE
                    // stops of the target-MP image, so each run times its own tier exactly (on a
                    // folder of that size; other folders time their nearest stop, which is still
                    // the honest scrub cost).
                    match timing.decoding(|| fast_frame_rgba(shot, res, true)) {
                        Ok((rgba, dw, dh)) => {
                            if use_blur {
                                falcon_decode::stage_timing::during(falcon_decode::stage_timing::Part::Post, || {
                                    std::hint::black_box(falcon_decode::downscale_frost_rgba(&rgba, dw, dh, BLUR_DIM));
                                });
                            }
                            true
                        }
                        Err(_) => false,
                    }
                }));
                if let Some(label) = label { timing.report(label, "pool", result.0); }
                result
            };
            let fps = support::bench_rate;
            // Warm the OS file cache once so the first tier isn't penalised by cold disk
            // reads (keeps the tiers comparable and the result repeatable). These are the DECODE
            // POOL rates; the SUSTAINED rate below is min(decode, upload).
            let _ = run(sub_res, None);
            let (sub_ok, sub_secs) = run(sub_res, Some("sub"));
            let sub_decode = fps(sub_ok, sub_secs);
            let (super_ok, super_secs) = run(super_res, Some("super"));
            let super_decode = fps(super_ok, super_secs);
            // ── v0.9.23 (one-pool): SERIAL per-decode latency at each scrub tier ──────────────
            // Single-thread, 1 warmup + median of 6 — the L in the macOS elastic pool's
            // smoothness floor (floor = ceil(r × L), pool_gov::derive_floor). Measured INSIDE the
            // bench so the floor's input is persisted evidence, never a constant. The OS file
            // cache is already warm from the pool runs above, so this times the decode, not the
            // disk. Same decode call as the pool runs (sup=true pins the DCT stop ≥ res — each
            // tier times itself exactly). ~1–2 s total; runs on both platforms (the record is
            // shared, and the periodic save must round-trip it) — only the macOS boot READS it.
            // ── v0.9.60 (W2-5b / findings FIX OPTION A): L MUST INCLUDE THE READ ─────────────
            // The comment above is the defect, stated by the code itself: "the OS file cache is
            // already warm from the pool runs above, so this times the decode, not the disk". On
            // the round-4 tester's machine the governed lane is a COLD read off an external USB
            // SSD, and L is the input to the pool's smoothness floor — a floor derived from a
            // warm-cache number under-sizes the pool by exactly the read it left out.
            //
            // Two mac-only corrections, both degrading to the old behaviour if anything refuses:
            //   * SAMPLE COLD SHOTS FIRST. The throughput runs above touched `snap[j % n]` for
            //     j < bench_frames, so on any folder bigger than that prefix the shots after it
            //     have never been read this session. `ser_lat_skip` starts there.
            //   * HOLD THE PAGES OUT (`support::defeat_page_cache`, F_GLOBAL_NOCACHE on the
            //     vnode, so Image I/O's own reads are covered): every sample after the first
            //     re-reads from the device, and the median of six is a real-read figure. See that
            //     fn for the precise limit of the guarantee.
            // Windows keeps the warm-cache sample byte-identically: `#[cfg]`, not a flag.
            // ── v0.9.62 (B2.5 / audit J16 + E-Q4): SAY HOW MANY SAMPLES WERE ACTUALLY COLD ─────
            // v0.9.60's line said "page-cache defeated, sampled past the warmed prefix" whenever the
            // guard was armed — a statement about what was ATTEMPTED, printed as though it were what
            // happened. On a folder smaller than the warmed prefix the `.cycle()` wrapped straight
            // back into shots the throughput runs had just read, and the SYNTHETIC case (n = 8, well
            // under `bench_frames`) wrapped every time: the line then stated the exact opposite of
            // what the run did. A sample is COLD only when all three hold — the nocache guard armed
            // for it, its shot sits PAST the warmed prefix, and this pass has not already read it —
            // and the line reports the count per tier over the six timed samples.
            //
            // The sampler also stops cycling: it walks the unread tail in order and takes what is
            // there (≥ 2 timed samples). Only when the tail cannot supply that does it fall back to
            // the wrap-around walk — and then the cold count is 0/6, which is the honest number.
            #[cfg(target_os = "macos")]
            let ser_lat_skip = if n > bench_frames { bench_frames } else { 0 };
            #[cfg(not(target_os = "macos"))]
            let ser_lat_skip = 0usize;
            // `(median_ms, cold_samples, timed_samples)`.
            let ser_lat = |res: u32| -> (f32, usize, usize) {
                // The walk, as (index, shot) pairs so a repeat can be recognised. macOS prefers the
                // shots nothing has read this session; Windows keeps the exact v0.9.23 cycle.
                #[cfg(target_os = "macos")]
                let picks: Vec<(usize, &Shot)> = {
                    let tail: Vec<(usize, &Shot)> =
                        snap.iter().enumerate().skip(ser_lat_skip).take(7).collect();
                    // 7 = 1 warm-up + 6 timed; fewer than 3 in the tail cannot produce the ≥2 timed
                    // samples a median needs, so that folder takes the wrap-around walk instead.
                    if tail.len() >= 3 {
                        tail
                    } else {
                        snap.iter().enumerate().cycle().take(7).collect()
                    }
                };
                #[cfg(not(target_os = "macos"))]
                let picks: Vec<(usize, &Shot)> = snap.iter().enumerate().cycle().take(7).collect();
                let mut times: Vec<f32> = Vec::new();
                let mut cold = 0usize;
                let mut read_here: Vec<usize> = Vec::new();
                let mut warm = true;
                for (idx, shot) in picks {
                    // The guard lives across the decode and drops (restoring the vnode flag) at
                    // the end of the iteration. None = couldn't open / flag refused → warm sample,
                    // i.e. exactly what this loop measured before.
                    #[cfg(target_os = "macos")]
                    let _nocache = shot
                        .jpg
                        .as_deref()
                        .or(shot.raw.as_deref())
                        .and_then(support::defeat_page_cache);
                    // The three conditions, evaluated BEFORE this pass records the read.
                    #[cfg(target_os = "macos")]
                    let is_cold =
                        _nocache.is_some() && idx >= ser_lat_skip && !read_here.contains(&idx);
                    #[cfg(not(target_os = "macos"))]
                    let is_cold = false;
                    read_here.push(idx);
                    let t0 = Instant::now();
                    if fast_frame_rgba(shot, res, true).is_ok() {
                        let ms = t0.elapsed().as_secs_f32() * 1000.0;
                        if std::mem::replace(&mut warm, false) {
                            continue; // 1 warmup (codec/alloc paths), like the posture arm
                        }
                        times.push(ms);
                        if is_cold {
                            cold += 1;
                        }
                    }
                }
                if times.is_empty() {
                    return (0.0, 0, 0); // no successful decode → honest "not measured"
                }
                times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                (times[times.len() / 2], cold, times.len()) // median — robust to one AV/IO hiccup
            };
            let (sub_lat_ms, sub_cold, sub_n) = ser_lat(sub_res);
            let (super_lat_ms, super_cold, super_n) = ser_lat(super_res);
            log_event(&format!(
                "benchmark: serial per-decode latency sub {sub_lat_ms:.0} ms / super {super_lat_ms:.0} ms (smoothness-floor input{})",
                // v0.9.62 (B2.5 / L30): the line now says what the run MEASURED, not what it tried.
                if cfg!(target_os = "macos") {
                    format!(
                        "; sub: cold {sub_cold}/{sub_n}, super: cold {super_cold}/{super_n} — folder has {n}, warmed prefix {}",
                        ser_lat_skip.min(n)
                    )
                } else {
                    String::new()
                }
            ));
            // Full-res on the zoom path's real engine. nvJPEG is ONE serial NVJPG unit, so its
            // honest rate is a serial loop (a fresh context — the app's two live in the detail/ROI
            // workers) over a few distinct JPEGs, native planar-YUV like the E4 zoom path. No
            // CUDA / no JPEG sources / all decodes fail → the parallel CPU full decode, same as
            // the app's fallback tier. v0.9.9 (P6): on macOS the accel engine is Image I/O, not nvJPEG,
            // so the Mac arm models the zoom path's `decode_full` (native RGB via the Apple media engine)
            // as the same serial loop — so `full_decode`/`full_gpu` reflect the REAL engine, not the CPU
            // fallback. Windows is byte-for-byte unchanged (its arm is cfg-gated, not edited).
            let mut full: Option<(u32, bool)> = None;
            let hardware_timing = crate::preview_timing::Bench::new(use_nv);
            if use_nv {
                #[cfg(target_os = "macos")]
                {
                    let mut dec = ImageIODecoder::new();
                    let jpeg_shots: Vec<&Shot> = snap
                        .iter()
                        .filter(|s| s.is_jpeg_source())
                        .take(BENCH_FULLRES_SRC_MAX)
                        .collect();
                    if !jpeg_shots.is_empty() {
                        let _ = dec.decode_full(jpeg_shots[0]); // warm the codec alloc paths
                        let start = Instant::now();
                        let mut done = 0usize;
                        for s in jpeg_shots.iter().copied().cycle().take(BENCH_FULLRES_DECODES) {
                            if hardware_timing.job(|| hardware_timing.decoding(|| {
                                falcon_decode::stage_timing::during(falcon_decode::stage_timing::Part::CodecIo, || dec.decode_full(s))
                            })).is_ok() {
                                done += 1;
                            }
                        }
                        if done > 0 {
                            full = Some((fps(done, start.elapsed().as_secs_f32().max(0.001)), true));
                            hardware_timing.report("full", "ImageIO", done);
                        }
                    }
                }
                #[cfg(not(target_os = "macos"))]
                if let Some(mut ctx) = NvjpegContext::new() {
                    let srcs: Vec<Vec<u8>> = hardware_timing.before_timer(|| snap.iter()
                        .filter_map(|s| jpeg_bytes(s).ok())
                        .take(BENCH_FULLRES_SRC_MAX)
                        .collect());
                    if !srcs.is_empty() {
                        // max_long = 0 → native, the same call the E4 zoom path makes.
                        let _ = ctx.decode_full_yuv(&srcs[0], 0); // warm the context alloc paths
                        let start = Instant::now();
                        let mut done = 0usize;
                        for b in srcs.iter().cycle().take(BENCH_FULLRES_DECODES) {
                            if hardware_timing.job(|| hardware_timing.decoding(|| {
                                falcon_decode::stage_timing::during(falcon_decode::stage_timing::Part::Decode, || ctx.decode_full_yuv(b, 0))
                            })).is_some() {
                                done += 1;
                            }
                        }
                        if done > 0 {
                            full = Some((fps(done, start.elapsed().as_secs_f32().max(0.001)), true));
                            hardware_timing.report("full", "nvjpeg", done);
                        }
                    }
                }
            }
            let (full_decode, full_gpu) = full.unwrap_or_else(|| {
                // Parallel CPU full decodes are ~1 s each at 45 MP — a small pool-scaled count
                // keeps the whole bench bounded while still spanning several work-steal rounds.
                // 1.0.15: counts the decodes that SUCCEEDED, like the hardware loops above.
                let frames = (nworkers * 2).max(8);
                let timing = crate::preview_timing::Bench::new(true);
                let (ok, secs) = support::bench_pool_run(nworkers, frames, |j| timing.job(|| {
                    snap.get(j % n).is_some_and(|shot| timing.decoding(|| decode_full_rgb(shot)).is_ok())
                }));
                timing.report("full", "cpu", ok);
                (fps(ok, secs), false)
            });
            // 1.0.15: a tier that decoded nothing has no figure, so the run has no usable result —
            // it ends here as a failed run (the drain's `None` arm clears any earlier result),
            // before the upload and mixed stages spend time and memory on frames that never decode.
            if !support::bench_decodes_usable(sub_decode, super_decode, full_decode) {
                log_event(&format!(
                    "benchmark: no usable result — successful decodes {sub_ok}/{bench_frames} at {sub_res} px, \
                     {super_ok}/{bench_frames} at {super_res} px, full rate {full_decode} (nothing is marked benchmarked)"
                ));
                let _ = bench_tx_cb.send(None);
                return;
            }
            // ── B4: measure the SERIAL UPLOAD STAGE through the REAL upload thread ──
            // A BenchProbe job round-trips through the actual upload thread (it waits its turn
            // behind any live upload — idle during a bench — so the number includes the real
            // serialization), creating `n` textures at the tier's true frame size via the same
            // create_texture staging path production frames use. Nothing is cached or displayed.
            // Sized from a representative aspect so each probe stages the same bytes/frame the
            // scrub/zoom tiers actually upload.
            let probe_dims = |res: u32| -> Option<(u32, u32)> {
                snap.iter()
                    .take(BENCH_FULLRES_SRC_MAX)
                    .find_map(|s| fast_frame_rgba(s, res, true).ok().map(|(_, dw, dh)| (dw, dh)))
            };
            let aspect = probe_dims(super_res)
                .or_else(|| probe_dims(sub_res))
                .map(|(dw, dh)| dh as f32 / dw.max(1) as f32)
                .unwrap_or(2.0 / 3.0);
            let upload_fps = |long: u32| -> u32 {
                let pw = long.max(1);
                let ph = ((long as f32 * aspect).round() as u32).max(1);
                let mb = (pw as f32 * ph as f32 * 4.0) / 1_000_000.0;
                // v0.8.174 (F2b) — THE CUMULATIVE TARGET IS A FACT ABOUT THIS BOX. The old comment
                // here read "~800 MB cumulative staging → a stable multi-ms window while only ONE
                // texture is live at a time (bounded VRAM even at the 179 MB native tier)", and its
                // second clause was the 08-07 defect in one sentence: `create_texture_rgba` queues a
                // `write_texture` that pins the texture AND its full-size staging until the next
                // submit, so with nothing submitting (a benchmark on the static welcome card gives
                // Slint no reason to draw) all ~800 MB were live AT ONCE. F0 fixed the mechanism —
                // the probe arm submits per iteration, so one texture + one staging really is the
                // peak — and this is the belt: the target is min(800 MB, this card's own detail
                // budget), because 800 MB is a desktop figure and the failing box's whole shared
                // budget was 4244 MB. `bench_probe_count` owns the arithmetic (unit-tested).
                let count = support::bench_probe_count(mb, detail_budget_now);
                // v0.8.174 (F1): don't even queue a probe once the run has seen an OOM — the tier
                // is reported unsustainable through the SAME non-binding 0 a dead upload thread
                // produces (iso_sustained/browse_sustained then leave the decode rate standing).
                if support::bench_oom_fired() {
                    support::bench_oom_report(&format!("the {pw} px upload probe"));
                    return 0;
                }
                let (rtx, rrx) = channel::<f32>();
                if bench_upload_tx
                    .send(UploadJob::BenchProbe { w: pw, h: ph, n: count, reply: rtx })
                    .is_err()
                {
                    return 0; // upload thread gone (shutdown) — non-binding
                }
                match rrx.recv_timeout(std::time::Duration::from_secs(30)) {
                    // The probe answers 0.0 when IT aborted mid-loop (support::bench_probe_ms), so
                    // this one conversion covers the abort, the timeout and the shutdown alike.
                    Ok(ms) => {
                        support::bench_oom_report(&format!("the {pw} px upload probe"));
                        support::bench_upload_fps(count, ms)
                    }
                    _ => 0, // timed out / probe failed — treat as non-binding, sustained = decode
                }
            };
            // v0.8.174 (F2a): the FULL tier's probe asks for what this machine can actually stage.
            // `full_res` (the label, and what the recommendation reads) stays the image's true long
            // side; only the ASK is clamped — 8216 px × 4 B ≈ 180 MB a frame is a size the app never
            // uploads on a box whose detail_cap is 2560, so measuring it there measured nothing real
            // and cost 1.44 GB of pending staging. The mixed stage's detail probe has been clamped
            // this way since v0.7.9 for the identical reason; this is the same expression, computed
            // ONCE here and reused by that probe below (`dpw`), so the two can never drift.
            let dpw = support::bench_probe_long(w, detail_cap_now);
            let sub_upload = upload_fps(sub_res);
            let super_upload = upload_fps(super_res);
            let full_upload = upload_fps(dpw);
            // ── v0.7.9 (§60): the MIXED browse-load stage — the HONEST device-limit number ───────
            // Isolation LIES about browsing: the v0.7.9 spike proved a 179 MB detail upload costs ~2×
            // more under pool contention and that at ~10 detail/s the naive FIFO fast rate collapses
            // while the shipped priority discipline holds a higher floor. So the sub/super SUSTAINED
            // numbers (what the R5 device-limit marker reports) are measured HERE, through the app's
            // OWN two-lane upload thread: the decode pool runs the tier's frames while (a) each decoded
            // frame rides a fast-lane BenchProbe upload end-to-end and (b) a driver injects DETAIL-lane
            // probes at 10/s — one pre-allocated ~179 MB buffer, never a per-injection alloc. With
            // detail_sched ON the fast probes preempt the detail probes exactly as a live browse; OFF,
            // the number honestly drops (flag-aware, like the B4 async_blur breakdown). N=10 is the
            // pre-Lever-2 worst rhythm, so the result is a FLOOR that also exercises Lever 1. Full is
            // skipped — browsing doesn't happen at full res, and it would double the 179 MB churn for a
            // marker no tier reads. Detail buffer = the real detail-upload size (native, capped at THIS
            // machine's detail_cap — it mirrors the real detail-upload ceiling: 8192 on a capable card,
            // roi_base on a weak one). On the capable R5 II dev box that is 8192×5464×4 ≈ 179 MB; a weak
            // card sizes the probe to its own (smaller) ceiling instead of over-stressing at 8192.
            // v0.8.174 (F2a): `dpw` is computed once, above the upload probes — the Full probe now
            // asks for the same ceiling this one always has (support::bench_probe_long).
            let dph = (((dpw as f32) * aspect).round() as u32).max(1);
            let detail_buf: Arc<[u8]> = vec![0u8; (dpw as usize) * (dph as usize) * 4].into();
            let mixed_fps = |res: u32| -> u32 {
                // Injector: one detail-lane probe / 100 ms (10/s) until told to stop. try_send never
                // blocks — a full channel means the upload thread is already saturated (the realistic
                // heavy-browse condition), so we skip that tick; Disconnected = shutdown → exit.
                // v0.8.183 (W4): a LEASE, not a bare spawn. The stop below used to be two plain
                // statements AFTER the `thread::scope` block — and `thread::scope` re-panics after
                // joining, so an unwind through the stage skipped both and left a thread staging
                // ~179 MB onto the PRODUCTION upload queue every 100 ms for the life of the
                // process. `BenchInjector`'s `Drop` makes the stop identical on every exit.
                let _injector = {
                    let tx = bench_upload_tx.clone();
                    let buf = detail_buf.clone();
                    support::BenchInjector::spawn(move |stop| {
                        // v0.8.174 (F1): the latch ends the injection stream too — the arm on the
                        // upload thread already skips the staging, and stopping here means the
                        // channel isn't fed either.
                        while !stop.load(Ordering::Relaxed) && !support::bench_oom_fired() {
                            match tx.try_send(UploadJob::BenchDetailProbe { buf: buf.clone(), w: dpw, h: dph }) {
                                Ok(()) | Err(std::sync::mpsc::TrySendError::Full(_)) => {}
                                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => break,
                            }
                            std::thread::sleep(std::time::Duration::from_millis(100));
                        }
                    })
                };
                // Fast pipeline: the pool decodes bench_frames frames (same work-steal + per-frame blur
                // as the isolated decode run); EACH decoded frame then rides a fast-lane BenchProbe(n=1)
                // through the REAL upload thread and the worker blocks on that probe's private reply — so
                // one completed unit = decode + fast upload, end-to-end, contending live with the injected
                // detail lane. Wall time over bench_frames completions = the sustained browse rate.
                let counter = AtomicUsize::new(0);
                let done = AtomicUsize::new(0);
                let start = Instant::now();
                std::thread::scope(|s| {
                    for _ in 0..nworkers {
                        let snap = &snap;
                        let counter = &counter;
                        let done = &done;
                        let tx = bench_upload_tx.clone();
                        s.spawn(move || loop {
                            // v0.8.174 (F1): the mixed stage's drain stops at the first OOM as well.
                            // Each of these units is a decode PLUS a fast-lane staging job, so a pool
                            // running on after the device refused memory is the same accumulation the
                            // isolated probe just stopped doing, eighteen threads wide.
                            if support::bench_oom_fired() {
                                break;
                            }
                            let j = counter.fetch_add(1, Ordering::Relaxed);
                            if j >= bench_frames {
                                break;
                            }
                            let Some(shot) = snap.get(j % n) else { continue };
                            if let Ok((rgba, dw, dh)) = fast_frame_rgba(shot, res, true) {
                                // Exactly the isolated stage's per-frame pool work: async_blur ON → the
                                // pool builds the blur mip here and the fast probe stays staging-only;
                                // OFF → the probe builds it. The blur is counted once in either flag state.
                                if use_blur {
                                    std::hint::black_box(falcon_decode::downscale_frost_rgba(&rgba, dw, dh, BLUR_DIM));
                                }
                                let (rtx, rrx) = channel::<f32>();
                                if tx.send(UploadJob::BenchProbe { w: dw, h: dh, n: 1, reply: rtx }).is_err() {
                                    break; // upload thread gone (shutdown) — stop this worker
                                }
                                if rrx.recv_timeout(std::time::Duration::from_secs(30)).is_ok() {
                                    done.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                        });
                    }
                });
                let secs = start.elapsed().as_secs_f32().max(0.001);
                // v0.8.183 (W4): the stop + JOIN that used to live here — guaranteeing NO orphan
                // detail injections outlive the stage (a handful of already-queued probes just drain
                // as inert markers) — is now `_injector`'s destructor, which the early `return`s
                // below and any unwind run identically. Keeping it as a statement was the bug.
                let completed = done.load(Ordering::Relaxed);
                // v0.8.174 (F1): an aborted stage reports NOTHING, not a partial rate. Whatever it
                // banked was measured either side of a device that ran out of memory, and the
                // frames it never ran would have been the slow ones. 0 is the same non-binding
                // answer a dead upload thread gives, and `browse_sustained` reads it that way.
                if support::bench_oom_fired() {
                    support::bench_oom_report(&format!("the {res} px mixed browse-load stage"));
                    return 0;
                }
                if completed == 0 {
                    return 0; // upload thread gone → non-binding (caller falls back to the isolated min)
                }
                ((completed as f32 / secs).round() as u32).clamp(1, 100_000)
            };
            let mixed_sub = mixed_fps(sub_res);
            let mixed_super = mixed_fps(super_res);
            let _ = bench_tx_cb.send(Some(BenchResult {
                sub_res,
                super_res,
                full_res: w,
                // v0.7.9 (§60): sub/super SUSTAINED := the MIXED browse-load number (clamped to the
                // isolated ceiling); Full keeps the isolated min (no mixed stage — no full-res browse).
                sub_fps: browse_sustained(mixed_sub, sub_decode, sub_upload),
                super_fps: browse_sustained(mixed_super, super_decode, super_upload),
                full_fps: iso_sustained(full_decode, full_upload),
                sub_decode,
                super_decode,
                full_decode,
                sub_upload,
                super_upload,
                full_upload,
                full_gpu,
                // v0.9.23 (one-pool): the serial latencies ride the same result → drain → live
                // source → persisted record path as everything else.
                sub_lat_ms,
                super_lat_ms,
                // v0.9.60 (W2-5c): the provenance the result must carry to be readable later —
                // WHAT was decoded (the same bounded 64-shot sample the tier W is derived from,
                // so the label describes the material the tiers were chosen for) and at WHAT
                // width the throughput runs ran.
                src_fmt: support::bench_format_label(
                    &snap.iter().take(64).map(|s| s.finished_format()).collect::<Vec<_>>(),
                ),
                pool_w: nworkers as u32,
                // v0.8.82 (tester issue 9): provenance rides with the record — the drain writes
                // it to the persisted properties alongside the fps it describes.
                synthetic,
                synth_mp: if synthetic { target_mp } else { 0 },
                // v0.8.174 (F2c): the size the Full tier's upload probe REALLY staged. Equal to
                // `full_res` where this card carries the frame; the box's own ceiling where it does
                // not — and then `bench_clamp_note` says so, on both bench surfaces and after a
                // restart, so a clamped Full number is never read as the camera's own size.
                full_probe_res: dpw,
            }));
            }));
            if bench_result.is_err() {
                // The catch_unwind above (v0.8.67 D). The falcon.log line is the honest record; the
                // None keeps the UI unstranded (running flag cleared, nothing marked benchmarked).
                log_event("benchmark: worker PANICKED — clearing the running guard (see any PANIC lines above)");
                let _ = tx_guard.send(None);
            }
        });
    });

    // v0.9.9 (P6): the TEMPORARY dev "posture benchmark" trigger. Shares the §43 `bench_running` guard
    // (so the two benches can't run at once), reads the target MP + screen long side on the UI thread,
    // then runs the LOG-ONLY instrument on a background thread. A one-shot `posture_done_tx` clears the
    // shared guard on the UI thread (the tick drain) — nothing routes through drain_bench.
    let bench_running_pb = bench_running.clone();
    let use_nv_pb = use_nvjpeg.clone();
    let posture_done_pb = posture_done_tx.clone();
    let awz = app.as_weak();
    app.on_run_posture_bench(move || {
        if bench_running_pb.get() {
            return; // either bench already running
        }
        bench_running_pb.set(true);
        let target_mp = awz.upgrade().map(|a| a.get_bench_target_mp()).unwrap_or(45);
        let screen_s = screen_long();
        let accel_on = use_nv_pb.load(Ordering::Relaxed);
        if let Some(a) = awz.upgrade() {
            a.set_bench_running(true); // reuse the §43 running affordance — disables BOTH Run buttons
        }
        let done_tx = posture_done_pb.clone();
        std::thread::spawn(move || {
            // Send-on-Drop guard constructed FIRST: the completion signal that clears the shared
            // `bench_running` guard on the UI thread (tick drain) then fires on BOTH a normal return
            // AND an unwind, so a panic in the (designed-panic-free) body can't strand the guard
            // `true` and permanently disable both Run buttons for the session (audit hardening).
            let _done = PostureDoneGuard::new(done_tx);
            run_posture_bench(nworkers, cores, target_mp, screen_s, nvjpeg_avail, accel_on);
        });
    });

    // ── v0.8.67 (D): the welcome panel's RECOMMENDED card — one-tap apply of the bench-derived
    // scrub stop + quality tier. Recomputed HERE from the LIVE bench properties via the same pure
    // fn that composed the card text (support::bench_recommendation), so the text and the effect
    // can never skew. The writes ride the exact existing surfaces: scrub_fps + fps_text mirror
    // on_set_fps; quality_super mirrors the Fast View seg's Faster/Sharper cells (a plain property
    // write — the fast tier reads it live per decode, and both persist straight off their properties
    // via build_settings), so it also turns Ultrafast off, as those cells do.
    let awz = app.as_weak();
    app.on_apply_bench_rec(move || {
        let Some(a) = awz.upgrade() else { return };
        support::apply_bench_rec(&a);
    });
}

pub(crate) fn wire_custom_fields(app: &MainWindow) {
    // ── Phase B: custom slider inputs. Rust owns parse + clamp so INVALID input is REJECTED
    //    (non-numeric text simply does nothing; out-of-range values clamp to the control's range).
    //    Picking a named stop on the slider clears the custom override (done Slint-side). ──
    // §43: benchmark target megapixels — parse-rejecting; the field echoes the clamped value
    // (garbage re-echoes the current value so the field never lies; W derives at bench time).
    {
        let awz = app.as_weak();
        app.on_set_bench_target_mp(move |t| {
            if let Some(a) = awz.upgrade() {
                if let Ok(v) = t.trim().parse::<f32>() {
                    if v.is_finite() {
                        let mp = (v.round() as i32).clamp(BENCH_MP_MIN, BENCH_MP_MAX);
                        a.set_bench_target_mp(mp);
                        a.set_bench_target_mp_text(slint::format!("{mp}"));
                        return;
                    }
                }
                a.set_bench_target_mp_text(slint::format!("{}", a.get_bench_target_mp()));
            }
        });
    }
    {
        // Speed popup custom SCRUB fps — parse-rejecting front-end for the panel's pick (round 2a:
        // `pick-fps`, which asks before a rate above the mode's limit and otherwise commits through
        // the existing set-fps, which clamps 1..120 and drives the scrub clock).
        let awz = app.as_weak();
        app.on_set_fps_custom(move |t| {
            if let (Ok(v), Some(a)) = (t.trim().parse::<f32>(), awz.upgrade()) {
                if v.is_finite() && v > 0.0 {
                    a.invoke_pick_fps(v);
                }
            }
        });
    }
}

// §43 benchmark: the tiers are DERIVED per run — the target-MP image's DCT stops bracketing the
// screen (bench_tiers) for sub/super on the CPU pool, + native full res on the zoom path's real
// engine. Each run decodes fresh (uncached) frames, so results are stable regardless of cache state.
// Benchmark frames = this × pool width (floored at 48). A fixed total (was 24) undercounts a wide
// pool: ~1.5 frames/worker at 16 wide is straggler-dominated (~39 f/s measured where the pool holds
// ~48). ~6/worker sits on the throughput plateau; see PLAN §35.16 / the scrub spike.
pub(crate) const BENCH_FRAMES_PER_WORKER: usize = 6;
// §43 full-res timing: nvJPEG is ONE serial hardware unit, so a handful of native decodes gives a
// stable rate (~12 f/s @ 45 MP ≈ 1.3 s of bench time); the no-CUDA CPU fallback is parallel and
// scales its frame count to the pool instead. SRC_MAX bounds the JPEG bytes held in RAM for the
// serial loop (~8 × ~20 MB R5 files ≈ 160 MB, freed when the run ends).
const BENCH_FULLRES_DECODES: usize = 16;
const BENCH_FULLRES_SRC_MAX: usize = 8;
// B4 (v0.7.6): persisted-bench schema version. The pre-B4 bench timed ONLY the parallel decode pool
// (blind to the per-frame blur-mip cost + the serial upload stage), so every saved fps was optimistic
// — e.g. "Supersample 4096: 66" where maximized browsing sustained 13. Bumping this DISCARDS those
// decode-only saves on load (benchmarked=false → "device not yet tested") so the user re-benches once
// and the persisted numbers become the honest sustained rate. Bump again on any future change to what
// the persisted bench fields MEAN.
//   v2 (v0.7.6): sub/super/full sustained = the ISOLATED min(pool, upload).
//   v3 (v0.7.9): sub/super sustained = the MIXED browse-load number (fast frames measured through the
//                shipped two-lane upload thread WHILE 179 MB detail probes contend at 10/s); Full keeps
//                the isolated min. The isolated numbers over-report browsing, so v2 saves are discarded.
//   v4 (v0.8.174): the upload probes SUBMIT (F0). Every v2/v3 upload number was measured on a loop that
//                created textures and never flushed their writes, so it timed a queue filling up rather
//                than the copy the app pays — and on a shared-memory box it timed the run into an OOM.
//                The number's MEANING changed, so v3 saves are discarded like v2 before them. Same bump
//                also covers F2's clamped Full probe (measured at this machine's detail-upload ceiling).
pub(crate) const BENCH_SCHEMA_VER: i32 = 4;

/// §43 synthetic benchmark: deletes its temp dir on drop, so a generated-image bench cleans up
/// even if the worker returns early or panics mid-run.
struct BenchTempDir(PathBuf);
impl Drop for BenchTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// §43 "Target size" benchmark: generate `count` synthetic JPEG test frames at the target long
/// side into a fresh temp dir, so decode throughput can be measured for a chosen image SIZE with
/// no folder of that size open. Content = a smooth gradient (structure) + a per-pixel, NON-grid-
/// aligned high-frequency texture on all three channels (cheap odd-multiplier hashes — no trig over
/// 45 M pixels). The review caught that an 8-px XOR aliased the JPEG 8×8 DCT grid (constant within
/// every block → DC-only → trivially compressible → optimistic fps); odd multipliers vary every
/// pixel so each block carries real intra-block AC, giving a decode cost representative of a
/// detailed photo. Encoded ONCE and written to `count` files (identical decode cost = a stable
/// measurement). Returns a drop-guard over the dir, or `None` if allocation/encode/write failed.
fn synth_bench_dir(long: u32, count: usize) -> Option<BenchTempDir> {
    let long = long.clamp(256, 24576);
    let (w, h) = (long, (long * 2 / 3).max(2)); // 3:2 frame
    // Fallible allocation: a huge target MP would otherwise vec![] its way to an uncatchable
    // handle_alloc_error abort on a RAM-constrained machine (review finding). On OOM → None →
    // the bench clears its flags gracefully ("no photos to benchmark" path).
    let bytes_len = (w as usize).checked_mul(h as usize)?.checked_mul(3)?;
    let mut rgb: Vec<u8> = Vec::new();
    rgb.try_reserve_exact(bytes_len).ok()?;
    rgb.resize(bytes_len, 0);
    for y in 0..h {
        let row = (y as usize) * (w as usize) * 3;
        let gy = (y * 255 / h) as i32;
        for x in 0..w {
            let i = row + (x as usize) * 3;
            let (xi, yi) = (x as i32, y as i32);
            let gx = (x * 255 / w) as i32;
            // ±32 high-frequency detail; odd multipliers → not aligned to the 8×8 DCT grid.
            let t1 = (((xi * 7) ^ (yi * 5)) & 0x3f) - 32;
            let t2 = (((xi * 3) ^ (yi * 11)) & 0x3f) - 32;
            let t3 = (((xi * 13) ^ (yi * 9)) & 0x3f) - 32;
            rgb[i] = (gx + t1).clamp(0, 255) as u8;
            rgb[i + 1] = (gy + t2).clamp(0, 255) as u8;
            rgb[i + 2] = ((gx + gy) / 2 + t3).clamp(0, 255) as u8;
        }
    }
    let bytes = falcon_decode::encode_jpeg_rgb(&rgb, w, h, 90).ok()?;
    drop(rgb); // free the RGB buffer (≈135 MB at 45 MP) before writing the small JPEGs
    // Process-scoped dir; pre-clean any stale leftover (a recycled PID from a crashed prior run).
    let dir = std::env::temp_dir().join(format!("falcon_bench_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok()?;
    let guard = BenchTempDir(dir.clone());
    for k in 0..count.max(1) {
        if std::fs::write(dir.join(format!("falcon_bench_{k:02}.jpg")), &bytes).is_err() {
            return None; // `guard` drops here → the partial dir is removed
        }
    }
    Some(guard)
}

// (fps_to_frac — the scrub-slider device-limit mapping — retired with the §43 bench rework:
// the darkened region modelled the old Speed-mode fps estimate, which no longer exists.)

// ─────────────────────────── v0.9.9 (P6): the dev "posture benchmark" ───────────────────────────
// A TEMPORARY measurement instrument for the upcoming battery/posture design, grafted onto the §43
// bench infrastructure (same `synth_bench_dir` frames, same fast-tier decode the live pool uses) but
// LOG-ONLY: every line is `posture-bench: …` in falcon.log — nothing routes through `drain_bench` or
// the §43 UI fields. The pure matrix runner + plan builder + QoS binding live in `mod posture`; this
// is the orchestration (header, frames, CPU matrix, the macOS Image I/O arm, the done line). Removed
// once the posture design lands.

/// macOS: the Image I/O accel arm — the Apple-media-engine JPEG path the app's detail/ROI slot uses.
/// (a) `decode_scaled` single-thread latency over ~12 frames (1 warmup); (b) throughput with 2 then 4
/// threads, each a per-thread `ImageIODecoder::new()` pulling off a shared atomic pool; (c)
/// `decode_full` single-thread latency over ~8 frames. JPEG is the format under test; the Shots are
/// filtered the way the §43 full-res arm filters them (`is_jpeg_source`). Log-only; a miss is logged
/// and does not abort the run.
#[cfg(target_os = "macos")]
fn posture_imageio_arm(shots: &[Shot], stop: u32) {
    let jpeg_shots: Vec<&Shot> = shots.iter().filter(|s| s.is_jpeg_source()).collect();
    if jpeg_shots.is_empty() {
        log_event("posture-bench: imageio FAILED no jpeg shots");
        return;
    }
    let n = jpeg_shots.len();
    // (a) decode_scaled 1T latency (1 warmup, then ~12 measured).
    let mut dec = ImageIODecoder::new();
    let _ = dec.decode_scaled(jpeg_shots[0], stop);
    let mut lat: Vec<f64> = Vec::new();
    for s in jpeg_shots.iter().copied().cycle().take(12) {
        let t = Instant::now();
        if dec.decode_scaled(s, stop).is_ok() {
            lat.push(t.elapsed().as_secs_f64() * 1000.0);
        }
    }
    let (scaled_avg, scaled_med) = posture::avg_med(&mut lat);
    // (b) pool throughput at 2 then 4 threads — per-thread decoder instances, shared-atomic work-steal.
    let pool_fps = |threads: usize| -> f64 {
        let frames = threads * 8; // a few frames per thread — enough to span several work-steal rounds
        let counter = AtomicUsize::new(0);
        let done = AtomicUsize::new(0);
        let start = Instant::now();
        std::thread::scope(|sc| {
            let mut handles = Vec::with_capacity(threads);
            for _ in 0..threads {
                let counter = &counter;
                let done = &done;
                let js = &jpeg_shots;
                handles.push(sc.spawn(move || {
                    let mut d = ImageIODecoder::new();
                    loop {
                        let j = counter.fetch_add(1, Ordering::Relaxed);
                        if j >= frames {
                            break;
                        }
                        if d.decode_scaled(js[j % n], stop).is_ok() {
                            done.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }));
            }
            // Join each worker explicitly and SWALLOW a panic (mirrors posture::run_cell's discipline):
            // an ImageIO FFI panic in one worker then degrades the measurement — its frames simply don't
            // count in `done`, so this pool's fps reads low/zero and the arm still reaches its normal log
            // line — instead of the scope re-panicking on the owner and poisoning the whole posture run.
            for h in handles {
                let _ = h.join();
            }
        });
        let secs = start.elapsed().as_secs_f64().max(0.001);
        done.load(Ordering::Relaxed) as f64 / secs
    };
    let f2 = pool_fps(2);
    let f4 = pool_fps(4);
    log_event(&format!(
        "posture-bench: imageio scaled 1t avg_ms={scaled_avg:.2} med_ms={scaled_med:.2}; pool2 fps={f2:.1}; pool4 fps={f4:.1}"
    ));
    // (c) decode_full 1T latency (1 warmup, then ~8 measured).
    let mut df = ImageIODecoder::new();
    let _ = df.decode_full(jpeg_shots[0]);
    let mut full_lat: Vec<f64> = Vec::new();
    for s in jpeg_shots.iter().copied().cycle().take(8) {
        let t = Instant::now();
        if df.decode_full(s).is_ok() {
            full_lat.push(t.elapsed().as_secs_f64() * 1000.0);
        }
    }
    let (full_avg, _full_med) = posture::avg_med(&mut full_lat);
    log_event(&format!("posture-bench: imageio full 1t avg_ms={full_avg:.2}"));
}

/// The posture bench body — runs on a BACKGROUND thread (the caller spawns it). Generates synthetic
/// frames at the standard §43 target long side, runs the CPU throughput matrix (widths × QoS) at the
/// sub-tier stop logging each cell as it completes, then (macOS, accel on) the Image I/O arm. Every
/// cell is guarded so a failure logs and the run continues — the instrument never crashes the app.
fn run_posture_bench(nworkers: usize, cores: usize, target_mp: i32, screen_s: u32, nvjpeg_avail: bool, accel_on: bool) {
    let start_all = Instant::now();
    let long = mp_to_long_side(target_mp);
    let (stop, _sup) = bench_tiers(long, screen_s);
    let os = if cfg!(target_os = "macos") { "macos" } else { "windows" };
    // On mac, split the logical-CPU count into performance / efficiency cores (the posture lever).
    let cores_str = {
        #[cfg(target_os = "macos")]
        {
            match (sysctl_u32(b"hw.perflevel0.logicalcpu\0"), sysctl_u32(b"hw.perflevel1.logicalcpu\0")) {
                (Some(p), Some(e)) => format!("cores={cores} (p={p} e={e})"),
                _ => format!("cores={cores}"),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            format!("cores={cores}")
        }
    };
    let ram_mb = falcon_decode::total_ram_bytes().map(|r| r / (1024 * 1024)).unwrap_or(0);
    let engine = if cfg!(target_os = "macos") {
        "imageio"
    } else if nvjpeg_avail {
        "nvjpeg"
    } else {
        "none"
    };
    let on_off = if accel_on { "on" } else { "off" };
    // v0.9.11: the version token rides CARGO_PKG_VERSION — the previous hardcoded literal needed a
    // hand-bump every release and silently lagged when missed (log-only; output identical to a bump).
    log_event(&format!(
        "posture-bench: start v{} os={os} {cores_str} ram_mb={ram_mb} accel={engine}({on_off}) target={long} stop={stop}",
        env!("CARGO_PKG_VERSION")
    ));

    // Frame source: reuse the §43 synthetic generator at the same target long side (decode cost per
    // frame is identical by §43's own design, so cycling a modest count is sound). The guard deletes
    // the temp dir when this fn returns — including every early return below.
    let _tmp = match synth_bench_dir(long, 16) {
        Some(g) => g,
        None => {
            log_event("posture-bench: FAILED to generate synthetic frames");
            return;
        }
    };
    let shots = scan_folder(&_tmp.0).unwrap_or_default();
    if shots.is_empty() {
        log_event("posture-bench: FAILED no synthetic shots scanned");
        return;
    }

    // CPU matrix: widths {2,3,4,6,8,pool} × qos {Default, Utility(mac-only)} at the sub-tier stop.
    let include_utility = cfg!(target_os = "macos");
    let plan = posture::build_posture_plan(nworkers, include_utility);
    posture::run_posture_matrix(&plan, &shots, stop, None, |r| match &r.err {
        None => log_event(&format!(
            "posture-bench: fast width={} qos={} fps={:.1} avg_ms={:.2} med_ms={:.2} frames={}",
            r.width, r.qos.tag(), r.fps, r.avg_ms, r.med_ms, r.frames
        )),
        Some(why) => log_event(&format!(
            "posture-bench: fast width={} qos={} FAILED {why}",
            r.width, r.qos.tag()
        )),
    });

    // macOS Image I/O arm — only when the accel toggle is on (off = the CPU-only escape hatch).
    #[cfg(target_os = "macos")]
    if accel_on {
        posture_imageio_arm(&shots, stop);
    }

    log_event(&format!("posture-bench: done in {:.1}s", start_all.elapsed().as_secs_f64()));
}

/// v0.9.9 (P6): a send-on-Drop completion guard for the TEMPORARY posture-bench worker thread. The
/// bench body shares the §43 `bench_running` UI guard, and the UI thread only re-enables BOTH Run
/// buttons once it receives the `()` this delivers on `posture_done_tx` (the tick drain). Constructing
/// it FIRST in the thread body makes the completion signal fire on BOTH a normal return AND an unwind,
/// so a panic anywhere in the (designed-panic-free) body can't strand the shared guard `true` for the
/// rest of the session — which would permanently disable both benchmark Run buttons. `Drop` uses
/// `std::thread::panicking()` to distinguish the unwind path, where it also logs the abort so the
/// failure is visible in falcon.log for the non-dev Mac tester. (Logging lives in browse_limits.rs by the
/// `mod posture` contract — the guard stays here beside the callback and the other `posture-bench:`
/// lines rather than in the pure core.)
struct PostureDoneGuard {
    tx: std::sync::mpsc::Sender<()>,
}
impl PostureDoneGuard {
    fn new(tx: std::sync::mpsc::Sender<()>) -> Self {
        Self { tx }
    }
}
impl Drop for PostureDoneGuard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            log_event("posture-bench: PANIC — run aborted, guard released");
        }
        // Clear the shared guard on the UI thread (tick drain) — on a normal return OR an unwind.
        let _ = self.tx.send(());
    }
}

static THUMB_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(support::MODE_BALANCED);

pub(crate) struct Local {
    bench_rx: Receiver<Option<BenchResult>>,
    posture_done_rx: Receiver<()>,
    detail_fps_gen: Cell<u64>,
    cache_meter_last: MeterLast,
}

impl Local {
    pub(crate) fn new(bench_rx: Receiver<Option<BenchResult>>, posture_done_rx: Receiver<()>) -> Self {
        // landing EWMA and is never otherwise cleared, so a slow (CPU-fallback-heavy) folder would poison
        // the always-sharp pacing cap for the WHOLE session and starve the next folder. Keyed off gen_now,
        // it fires at every landing (`apply_scan` bumps the generation each time).
        let detail_fps_gen: Cell<u64> = Cell::new(u64::MAX);
        // The cache bar's records between ticks: its last publication's dedup key (skip redundant property writes on idle
        // ticks) and what its diagnostic line last said. See `MeterLast` and `browse_limits::publish_cache_meter`.
        let cache_meter_last = MeterLast::default();
        Self { bench_rx, posture_done_rx, detail_fps_gen, cache_meter_last }
    }
}

// v0.8.195 fix tail (skeptic B, R2/O1 and R1c): the state-derived sentences the SHEET needs,
// published on their own edges rather than every tick. Each composes a `String`, so an
// unconditional per-tick write would allocate 62.5 times a second to say the same thing; the memo
// keys are the exact inputs their composers read, so a change of state is a change of key and
// nothing else is (L45: a dedup record keyed on less than what produced the output is not a cache).
/// (mode in effect, saved mode, battery switch, the override, power snapshot, ceiling ×10, the
/// user's browse stop, bound, the bias is masking a Sharper preview stop) — everything
/// `support::mode_note` reads.
pub(crate) type ModeNoteKey = (support::ModeInEffect, u8, bool, bool, support::PowerSnapshot, i32, i32, support::LimitBound, bool);
/// (mode in effect, the user's browse stop, ceiling ×10, limit ×10, bound) — everything
/// `support::scrub_fps_mode_note` and the speed panel's greying read.
type FpsNoteKey = (u8, i32, i32, i32, support::LimitBound);

pub(crate) struct PowerWatch {
    power_watch_rx: Receiver<support::PowerWatchEvent>,
    power_now: Cell<support::PowerSnapshot>,
    power_sampled: Cell<bool>,
    mode_seen: Cell<Option<(support::ModeInEffect, support::PowerSnapshot)>>,
    mode_hold: Cell<Option<support::PowerSnapshot>>,
    mode_note_seen: Cell<Option<ModeNoteKey>>,
    fps_note_seen: Cell<Option<FpsNoteKey>>,
    eff_leaf_seen: Cell<Option<bool>>,
    custom_seen: Cell<Option<support::CustomLimits>>,
}

impl PowerWatch {
    pub(crate) fn start() -> Self {
        // ── v0.8.195 (EFFICIENCY MODE, A): THE POWER WATCHER ──────────────────────────────
        // Started here for the same reason as the line above: the tick owns the receiving end. The
        // thread reads `GetSystemPowerStatus` every 2 s at LOWEST priority and posts the first snapshot
        // plus every change; the tick's cost is a `try_iter` that is empty on essentially every frame,
        // and NO consumer of the posture ever calls Windows.
        Self::with_receiver(support::start_power_watch())
    }

    fn with_receiver(power_watch_rx: Receiver<support::PowerWatchEvent>) -> Self {
        // The last snapshot the watcher published. `UNKNOWN` until the first event lands — the arm that
        // never engages Auto, so a session's opening ticks can never spend an unmeasured power state as
        // if it were a measurement.
        let power_now: Cell<support::PowerSnapshot> = Cell::new(support::PowerSnapshot::UNKNOWN);
        // 2026-10-26 (round 2a): the mode in effect's EDGE and the power reading it was decided under,
        // so the log says each change once and a POWER change can be told from a click (only the first
        // toasts — `support::mode_edge`). `None` until the first snapshot has landed: the BOOT line states
        // the baseline, and a transition about that same baseline would be a change that never happened —
        // the v0.8.178 (W4 tail) seeding lesson.
        let mode_seen: Cell<Option<(support::ModeInEffect, support::PowerSnapshot)>> = Cell::new(None);
        // The ask toast's "Use Balanced until the power source changes": the power reading it was chosen
        // under, cleared the first tick that reading changes (`support::mode_override_step`, L43). The
        // pill only asks (`mode_hold_ask`); the tick stores the reading it is deciding under.
        let mode_hold: Cell<Option<support::PowerSnapshot>> = Cell::new(None);
        let mode_note_seen: Cell<Option<ModeNoteKey>> = Cell::new(None);
        let fps_note_seen: Cell<Option<FpsNoteKey>> = Cell::new(None);
        // …and the leaf's own mount bit, written on change only.
        let eff_leaf_seen: Cell<Option<bool>> = Cell::new(None);
        // 2026-10-27 (round 2b): Custom's numbers as last logged (None until the first tick adopts them,
        // which the boot line already states). The tile scope and whole-folder cursor belong to the grid.
        let custom_seen: Cell<Option<support::CustomLimits>> = Cell::new(None);
        Self { power_watch_rx, power_now, power_sampled: Cell::new(false), mode_seen, mode_hold, mode_note_seen, fps_note_seen, eff_leaf_seen, custom_seen }
    }

    pub(crate) fn on_battery(&self) -> Option<bool> {
        self.power_sampled.get().then(|| self.power_now.get().source == support::PowerSource::Dc)
    }

    #[cfg(test)]
    pub(crate) fn with_sample(source: Option<support::PowerSource>) -> Self {
        let watch = Self::with_receiver(std::sync::mpsc::channel().1);
        if let Some(source) = source {
            watch.power_now.set(support::PowerSnapshot { source, saver: false });
            watch.power_sampled.set(true);
        }
        watch
    }
}

pub(crate) struct Verdict {
    pub(crate) mode_eff: support::ModeInEffect,
    pub(crate) custom_now: support::CustomLimits,
    pub(crate) limits: support::EfficiencyLimits,
    pub(crate) power_saver: bool,
    pub(crate) quality_bias: bool,
}

pub(crate) fn frame_verdict(
    frame: &window_state::Frame<'_>,
    power: &PowerWatch,
    now: Instant,
    nworkers: usize,
    mark_power: impl FnOnce(),
) -> Verdict {
    let app = frame.app;
    let state = &frame.shared.browse_limits;
    let shots_t = &frame.shared.photos.shots;
    let cur_t = &frame.shared.photos.current;
    let toast_counts_unread_t = &frame.shared.notices.toast_counts_unread;
    let toast_left_t = &frame.shared.notices.toast_left;
    let PowerWatch {
        power_watch_rx, power_now, power_sampled, mode_seen, mode_hold, mode_note_seen,
        fps_note_seen, eff_leaf_seen, custom_seen,
    } = power;
    let Adaptation {
        mode_hold_ask: mode_hold_ask_t, bias_engaged_seen: bias_engaged_seen_t,
        bias_since: bias_since_t, bias_applied: bias_applied_t, ..
    } = &state.adaptation;
    // ── 2026-10-26 (round 2a): THE MODE IN EFFECT AND ITS LIMITS, DERIVED IN ONE PLACE ──────────
    //
    // ONE expression, TWO callers — the boot line inside the drain below (the only moment at
    // which a MEASURED snapshot exists to state a verdict about) and the mode block under it.
    // Written as a closure rather than evaluated twice by hand for the v0.8.178 reason: two
    // hand-written evaluations are how a log comes to describe a state the app is not in.
    //
    // Every input is LIVE and none is memoised (L43): the folder's own smoothed fast-decode
    // latency, this box's worker count, the user's own browse setting, the persisted benchmark
    // (the mode's share of its best, and a first-run latency seed), and the dev lever. Performance
    // drops all of it in the same tick: `mode_limits` returns `RELEASED`, inert by construction.
    // v0.8.196 fix tail (skeptic A, O5): the latency the derivation reads is the one for the
    // format the browse is about to spend its next decode on — the DISPLAYED shot's — with the
    // folder's most-decoded format as the fallback.
    // The list is snapshotted lower down (`shots_now`); this is the one read that has to
    // happen before it, so it takes the same lock for one index and nothing else.
    let c_kind = {
        let sl = shots_t.lock().unwrap_or_else(|e| e.into_inner());
        sl.get(*cur_t.borrow()).map(|sh| sh.kind)
    };
    // 2026-10-27 (round 2b): Custom's numbers, off its card every tick (the wait's discipline, L43);
    // `mode_limits` reads them only while Custom is in effect.
    let custom_now = support::custom_limits_of(app);
    let derive_limits = |mode: u8| {
        // The preview tier the mode browses at: Power saver's is Faster preview.
        let tier_super = support::efficiency_quality_super(
            app.get_quality_super() != 0,
            mode == support::MODE_POWER_SAVER,
        );
        support::mode_limits(
            mode,
            custom_now,
            support::fast_latency_ewma(c_kind),
            nworkers,
            app.get_scrub_fps().max(1.0),
            support::efficiency_seed(
                app.get_benchmarked(),
                app.get_bench_sub_fps(),
                app.get_bench_super_fps(),
                tier_super,
                nworkers,
            ),
            support::efficiency_sim_latency(),
            bench_best_fps(app, tier_super),
        )
    };
    // The ask toast's battery pill, taken here so the override stores the reading this tick
    // decides under; then any power change since clears it (L43).
    let decide_mode = |snap: support::PowerSnapshot| {
        support::mode_in_effect(
            support::saved_mode(),
            support::battery_power_saver(),
            snap,
            !support::efficiency_enabled(),
            mode_hold.get().is_some(),
        )
    };
    // ── v0.8.195: DRAIN THE POWER WATCHER, THEN DECIDE THE MODE ONCE ──────────────────────────
    //
    // The drain answers empty on essentially every tick. The FIRST event carries the boot line:
    // it is the only moment at which a MEASURED snapshot exists, so this is where L30 is paid —
    // the line names the mode in effect, never merely that a watcher started.
    for ev in power_watch_rx.try_iter() {
        power_now.set(ev.now);
        power_sampled.set(true);
        if ev.prev.is_none() {
            // v0.8.195 fix tail (skeptic B, O3): the probe clause comes from the EVENT's own
            // `Option`, so a simulated read cannot print a microsecond figure it did not measure.
            let eff = decide_mode(ev.now);
            log_event(&format!(
                "{}{}{}",
                support::mode_boot_line(
                    support::saved_mode(),
                    support::battery_power_saver(),
                    eff,
                    ev.now,
                    support::power_sim(),
                    !support::efficiency_enabled(),
                ),
                support::efficiency_limits_clause(derive_limits(eff.mode)),
                support::efficiency_boot_suffix(ev.probe_us)
            ));
            // The baseline is ADOPTED, not announced twice (`support::mode_edge`'s `Adopt` row).
            mode_seen.set(Some((eff, ev.now)));
        }
    }
    mark_power();
    // ── THE MODE IN EFFECT, COMPUTED ONCE PER TICK ─────────────────────────────────────────────
    //
    // HOISTED ABOVE THE v0.8.157 POSTURE BLOCK, deliberately: the compare wheel's applier
    // (`step_compare_browse_advance`, below) is one of the three browse-rate sites and it runs
    // BEFORE that block, and the background release's evaluation further down reads it too.
    //
    // Live inputs, no state but the override: the drained snapshot, the saved mode and the
    // battery switch (atomics read fresh — L43), the session switch, and the override, which any
    // power change clears. Every consumer below reads THESE locals.
    if mode_hold_ask_t.take() {
        mode_hold.set(Some(power_now.get()));
    }
    mode_hold.set(support::mode_override_step(mode_hold.get(), power_now.get()));
    let mode_eff = decide_mode(power_now.get());
    // …and the numbers that mode decides, derived from the same live inputs on the same tick.
    // EVERY consumer below reads THIS value — the concurrency cap, the decode runway, the kept
    // window, all three browse-rate executors, the sharp-photo caps, Power saver's cuts, the
    // meter's leaf and every sentence — so the app cannot be running one mode and describing
    // another.
    let limits = derive_limits(mode_eff.mode);
    // A change of the speed setting wakes the thumbnail workers waiting for a seat (`thumb_width`).
    if THUMB_MODE.swap(mode_eff.mode, Ordering::Relaxed) != mode_eff.mode {
        crate::thumb_width::SEATS.changed();
    }
    // Power saver's own cuts (Efficiency mode's): the settled sharp fill withheld, speculative
    // publishes paced, the stale-upgrade sweep held, Faster preview.
    let power_saver = limits.quiet;
    // …and the SAMPLING BIAS, which is Power saver through a 2 s quiet window (skeptic B, R6).
    // Smoothing, not a latch (L43): a pure function of how long the LIVE bit has held its
    // current answer, so a genuine change reaches the tier 2 s later each way.
    if bias_engaged_seen_t.get() != Some(power_saver) {
        bias_engaged_seen_t.set(Some(power_saver));
        *bias_since_t.borrow_mut() = now;
    }
    let bias_held_ms = now.duration_since(*bias_since_t.borrow()).as_millis() as u64;
    bias_applied_t.set(support::efficiency_bias_step(
        bias_held_ms,
        power_saver,
        bias_applied_t.get(),
    ));
    let quality_bias = bias_applied_t.get();
    // ONE line per change of the mode in effect, and a toast only when a POWER change moved
    // Power saver in or out (the switch on): the user's own clicks need no announcement, and the
    // boot baseline is already stated by the `mode:` line above. `support::mode_edge` decides;
    // this site only performs what the table says.
    let saved_now = support::saved_mode();
    match support::mode_edge(mode_seen.get(), mode_eff, power_now.get()) {
        support::ModeEdge::Nothing | support::ModeEdge::Adopt => {}
        support::ModeEdge::Log => {
            log_event(&format!(
                "{}{}",
                support::mode_transition_line(mode_eff, saved_now, power_now.get(), support::power_sim()),
                support::efficiency_limits_clause(limits)
            ));
        }
        support::ModeEdge::LogAndToast => {
            log_event(&format!(
                "{}{}",
                support::mode_transition_line(mode_eff, saved_now, power_now.get(), support::power_sim()),
                support::efficiency_limits_clause(limits)
            ));
            if let Some((prev, _)) = mode_seen.get() {
                show_transient_toast(
                    app,
                    toast_counts_unread_t,
                    toast_left_t,
                    &support::mode_power_toast(prev, mode_eff, saved_now),
                    6_000,
                );
            }
        }
    }
    mode_seen.set(Some((mode_eff, power_now.get())));
    // ── THE SENTENCES THE SHEET SHOWS, on their own edges ──────────────────────────────────────
    publish_mode_sentences(app, mode_note_seen, mode_eff, saved_now, mode_hold.get().is_some(), power_now.get(), limits);
    // v0.8.196 (WAVE 2, §C): the leaf's MOUNT BIT — while Power saver is in effect, whatever the
    // reason. Written on change only; the glyph lives inside the cache meter's 62 px footprint,
    // so its tip is composed with the meter's in `browse_limits::step_cache_meter`.
    if eff_leaf_seen.get() != Some(limits.quiet) {
        eff_leaf_seen.set(Some(limits.quiet));
        app.set_efficiency_leaf(limits.quiet);
    }
    // …and the browse-speed popup: its note (empty unless the mode is binding; the markup mounts
    // on the emptiness, L4) and the limit its stops are greyed above.
    {
        let key = (
            mode_eff.mode,
            app.get_scrub_fps().round() as i32,
            (limits.ceiling_fps.min(1000.0) * 10.0) as i32,
            (limits.limit_fps.min(1000.0) * 10.0) as i32,
            limits.bound,
        );
        if fps_note_seen.get() != Some(key) {
            fps_note_seen.set(Some(key));
            app.set_fps_eff_note(support::scrub_fps_mode_note(limits, app.get_scrub_fps()).into());
            app.set_mode_limit_fps(if limits.limit_fps.is_finite() { limits.limit_fps } else { -1.0 });
        }
    }
    // 2026-10-27 (round 2b): Balanced's own limit, which Custom's speed row shows until the user
    // picks a speed (Custom starts as a copy of Balanced) — and ONE log line per change of Custom's
    // numbers, after the first tick adopts them, naming the limit Custom actually spends.
    {
        let bench = bench_best_fps(app, app.get_quality_super() != 0);
        let balanced = support::mode_ceiling(support::MODE_BALANCED, bench).0.round() as i32;
        if app.get_custom_fps_balanced() != balanced {
            app.set_custom_fps_balanced(balanced);
        }
        if custom_seen.replace(Some(custom_now)).is_some_and(|was| was != custom_now) {
            let limit = support::custom_ceiling(custom_now.fps, bench).0;
            let shown = if limit.is_finite() { limit.round() as i32 } else { 0 };
            log_event(&support::custom_log_line(custom_now, shown, cfg!(target_os = "macos")));
        }
    }
    Verdict { mode_eff, custom_now, limits, power_saver, quality_bias }
}

/// THE SHEET'S TWO SENTENCES ABOUT THE MODE, each tick of [`frame_verdict`] once the mode in effect and its limits are
/// decided, and in a row (`ultrafast_ui_tests`) the same way. The mode row's status line: what is in effect and why, then
/// what it is doing to the browse, written only when its key changes; the key is exactly what the composer reads (the
/// session switch is constant for the process). The Fast View card's own note (skeptic B, R4): while Power saver holds
/// the tier, the Seg below sits on the person's own choice; the same mount-on-emptiness grammar.
pub(crate) fn publish_mode_sentences(
    app: &MainWindow,
    seen: &Cell<Option<ModeNoteKey>>,
    mode_eff: support::ModeInEffect,
    saved_now: u8,
    held: bool,
    power: support::PowerSnapshot,
    limits: support::EfficiencyLimits,
) {
    // Whether Eco moves the person's browsing preview (Sharper chosen, Ultrafast off): the Eco sentence of the status
    // line and of the Fast View card is said only then, so a flip of Ultrafast alone changes the key.
    let eco_moves = support::eco_moves_preview(app.get_quality_super() != 0, app.get_ultrafast());
    let key = (
        mode_eff,
        saved_now,
        support::battery_power_saver(),
        held,
        power,
        (limits.ceiling_fps.min(1000.0) * 10.0) as i32,
        app.get_scrub_fps().round() as i32,
        limits.bound,
        eco_moves && limits.quiet,
    );
    if seen.get() != Some(key) {
        seen.set(Some(key));
        app.set_mode_note(
            support::mode_note(
                saved_now,
                support::battery_power_saver(),
                mode_eff,
                power,
                support::power_sim(),
                !support::efficiency_enabled(),
                held,
                limits,
                app.get_scrub_fps().max(1.0),
                eco_moves,
            )
            .into(),
        );
        // The mode in effect and whether the power state imposed it (0 chosen, 1 battery, 2 Battery saver): the speed
        // panel's ask reads both to choose its wording.
        app.set_mode_in_effect(i32::from(mode_eff.mode));
        app.set_mode_forced(match mode_eff.reason {
            support::ModeReason::Chosen => 0,
            support::ModeReason::Battery => 1,
            support::ModeReason::BatterySaver => 2,
        });
    }
    // Nothing on the Fast View card while Ultrafast is on.
    app.set_fastview_eff_note(support::efficiency_sampling_sentence(limits, eco_moves).into());
}

pub(crate) fn frame_reset_detail(frame: &window_state::Frame<'_>, local: &Local, gen_now: u64) {
    let detail_fps_gen = &local.detail_fps_gen;
    let detail_fps_t = &frame.shared.browse_limits.detail_fps;
    let detail_pace_t = &frame.shared.browse_limits.detail_pace;
    // P1 (v0.7.5): a folder swap clears the sustained full-res landing EWMA so the previous folder's
    // (possibly CPU-fallback-throttled) pacing cap can't poison the new folder's always-sharp
    // browse. Mirrors momentum_split_ahead's vel_gen reset; keyed off gen_now → covers every swap.
    if detail_fps_gen.get() != gen_now {
        detail_fps_gen.set(gen_now);
        detail_fps_t.set(0.0);
        // v0.8.124 (R5b): …and the clock the rate is MEASURED against, in the same breath.
        // v0.8.123 zeroed only the rate, so folder B's first landing folded an interval that
        // began in folder A — and because the rate had just been zeroed, `detail_fps_fold`'s
        // `ema <= 0.0` branch took that cross-folder interval as the SEED, at full weight. The
        // doc that carried the safety argument cited the zeroing as the defence; it was the
        // amplifier.
        detail_pace_t.borrow_mut().on_folder_swap();
    }
}

pub(crate) fn frame_benchmarks(frame: &window_state::Frame<'_>, local: &Local) {
    let app = frame.app;
    let bench_running_t = &frame.shared.browse_limits.bench_running;
    let bench_rx = &local.bench_rx;
    let posture_done_rx = &local.posture_done_rx;
    drain_bench(bench_rx, bench_running_t, app);
    // v0.9.9 (P6): the dev posture bench signals completion here (LOG-ONLY — it never routes a
    // BenchResult through drain_bench). Clear the SHARED `bench_running` guard on the UI thread so
    // both Run buttons re-enable. A `while` drain matches the other consumers (never more than one).
    while posture_done_rx.try_recv().is_ok() {
        bench_running_t.set(false);
        app.set_bench_running(false);
    }
}

pub(crate) fn frame_adaptive(
    frame: &window_state::Frame<'_>,
    now: Instant,
    stopped: bool,
    adapt_max: u32,
    scrub_dim_atomic_t: &AtomicU32,
    fast_super_t: &AtomicBool,
    fast_t: &FastTier,
    l2_t: &RefCell<L2Store>,
    quality_bias: bool,
    power_saver: bool,
) {
    let app = frame.app;
    let bk_t = frame.shared.glass.backdrop_key().as_ref();
    let Adaptation {
        adapt_want: adapt_want_t, adapt_want_super: adapt_want_super_t,
        adapt_since: adapt_since_t, user_super_applied: user_super_applied_t, ..
    } = &frame.shared.browse_limits.adaptation;
    step_adaptive_res(
        app, now, stopped, adapt_max, adapt_want_t, adapt_want_super_t, adapt_since_t,
        scrub_dim_atomic_t, fast_super_t, &fast_t.cache, l2_t, bk_t,
        // v0.8.196 fix tail (skeptic B, R6): whose flip is whose — a change here is the USER
        // moving his own Fast View Seg, which clears both caches exactly as it always has.
        user_super_applied_t,
        // v0.8.196 fix tail: the SAMPLING half takes the DEBOUNCED posture, so a flapping power
        // source cannot move the decoded tier every 2 s…
        quality_bias,
        // …while the OBSERVABILITY half keeps the live bit, because the log must name what is
        // true right now and consumer 5's own hold is keyed on exactly this term.
        power_saver
    );
}

pub(crate) fn frame_cache_meter(
    frame: &window_state::Frame<'_>,
    local: &Local,
    view: window_state::View<'_>,
    sharp: Option<&render_prefetch::SharpWindow>,
    fast_t: &FastTier,
    detail_t: &DetailTier,
    film_t: &Film,
    eff_win: &Cell<(usize, usize)>,
    meter_win: &Cell<(usize, usize)>,
    limits: support::EfficiencyLimits,
    raw_t: &AtomicBool,
) {
    let app = frame.app;
    let cache_meter_last = &local.cache_meter_last;
    let window_state::View { current: c, len, generation: gen_now, shots: shots_now } = view;
    // 8c-bis) cache-status meter feed (title bar): live fast-cache fill behind/ahead of current.
    // v0.8.112 (R6): …measured against the narrower of the retention window and the DECODE
    // runway, so a costly-format folder is not reported as permanently behind for prefetching
    // exactly what the posture told it to prefetch.
    // v0.8.196 fix tail: the leaf's sentence is composed HERE, where all four of its inputs are
    // in hand (the posture, the user's own browse stop, the mode and the power snapshot), and the
    // meter is handed the finished string. See `support::efficiency_leaf_tip`.
    let leaf_tip = support::efficiency_leaf_tip(limits, app.get_scrub_fps().max(1.0));
    // 4 December 2026 (the owner, message 796: "it currently still shows photo view cache in library, which should be
    // corrected to cache status of the library"): while the Library is shown, the Library feeds the bar.
    let reading = &frame.shared.browse_limits.cache_meter_reading;
    let library = || {
        let meter = frame.shared.library.roll.try_borrow().ok().and_then(|roll| roll.cache_meter());
        if let Some(m) = meter {
            reading.set(Some(library_meter_reading(m)));
        }
        meter
    };
    let photo = || {
        if let Some(meter) = step_cache_meter(app, c, len, sharp, fast_t, &detail_t.cache, eff_win, meter_win,
            &leaf_tip, cache_meter_last,
            // The cloud-only round (owner answer 8): found-cloud photos are left out of both numbers.
            shots_now, &film_t.cloud_skipped, gen_now, raw_t.load(Ordering::Relaxed),
            &frame.shared.photos.rot)
        {
            reading.set(Some(meter));
        }
    };
    feed_cache_meter(app, library, photo, &leaf_tip, cache_meter_last);
    if !app.get_cache_meter_show() {
        reading.set(None);
    }
}

pub(crate) fn frame_photo_rate(frame: &window_state::Frame<'_>, now: Instant, rc_t: &Cell<u64>) {
    let State { fps_at: fa_t, fps_renders: fr_t, cur_fps: fps_t, .. } = &frame.shared.browse_limits;
    // 9) the PHOTO rate (distinct photographs put on the stage per second) — NOT a frame rate.
    // v0.8.150 (J2): the fn's own doc used to claim otherwise; the real present rate is
    // `present_frames`, counted in the rendering notifier and reported as `frames=`.
    update_photo_rate(now, fa_t, rc_t, fr_t, fps_t);
}

/// 0) benchmark results (worker thread) → bench UI fields. §43: three timings — the sub/super
///    DCT tiers bracketing the screen (the scrub pick) + native full res (the zoomed always-sharp
///    rate). `None` means the run produced no usable result (the folder emptied, image generation
///    failed, the worker panicked, or no sampled photo decoded) — clear the running flag, DON'T mark
///    benchmarked (B3), and since 1.0.15 clear the PREVIOUS result too (`clear_bench_result`), so a
///    failed rerun can't leave an older run's rates and recommendation live and saved.
pub(crate) fn drain_bench(rx: &Receiver<Option<BenchResult>>, running: &Cell<bool>, app: &MainWindow) {
    while let Ok(r) = rx.try_recv() {
        running.set(false);
        app.set_bench_running(false);
        let Some(r) = r else {
            support::show_bench_no_result(app);
            continue;
        };
        app.set_benchmarked(true);
        app.set_bench_w(r.full_res as i32); // the real benchmarked long side → reload rebuilds the same label
        // v0.7.9 (§60): the persisted/consumed sub/super fps are the BROWSE-SUSTAINED mixed-load rate
        // (fast frames measured through the shipped upload discipline WHILE 179 MB detail probes
        // contend); Full stays the isolated min. These feed the R5 device-limit marker + always-sharp cap.
        app.set_bench_sub_fps(r.sub_fps as i32);
        app.set_bench_super_fps(r.super_fps as i32);
        app.set_bench_fullres_fps(r.full_fps as i32);
        app.set_bench_full_gpu(r.full_gpu);
        // v0.9.23 (one-pool): the serial per-decode latencies land in their single live source
        // (the GPU-memo pattern) — build_settings stamps every save from it, so the macOS floor's
        // r×L inputs persist with the record. No Slint property (no UI reads them).
        set_bench_lat(BenchLat { sub_ms: r.sub_lat_ms, super_ms: r.super_lat_ms });
        // Lead with the browse-sustained numbers; keep the ISOLATED decode/upload breakdown compact in
        // the tail so the user can see each stage's contention-free rate (and which binds). Row wraps.
        // v0.9.60 (W2-5c): the live source for the provenance, written by the SAME drain that
        // writes the numbers it describes (the BenchLat pattern one line above).
        set_bench_prov(support::BenchProv { src_fmt: r.src_fmt.clone(), pool_w: r.pool_w });
        // Language packs (round 2): the readout is one message; the provenance tail is its own ` · `
        // clause, separator included.
        app.set_bench_text(slint::format!(
            "{}{}",
            tr_format!(
                "Faster preview {sub_res}: {sub_fps}, Sharper preview {super_res}: {super_fps}, Full {full_res}: {full_fps} fps (browse-sustained; decode {sub_decode}/{super_decode}, upload {sub_upload}/{super_upload})",
                sub_res = r.sub_res,
                sub_fps = r.sub_fps,
                super_res = r.super_res,
                super_fps = r.super_fps,
                full_res = r.full_res,
                full_fps = r.full_fps,
                sub_decode = r.sub_decode,
                super_decode = r.super_decode,
                sub_upload = r.sub_upload,
                super_upload = r.super_upload
            ),
            // "" on Windows by construction — the row's bytes there are unchanged.
            support::bench_provenance_tail(&r.src_fmt, r.full_gpu, r.pool_w, r.synthetic, r.synth_mp)
        ));
        app.set_zoom_sharp_note(zoom_sharp_note(r.full_fps as i32, r.full_gpu));
        // v0.8.67 (D): the welcome panel's RECOMMENDED card — same pure derivation the Apply
        // callback re-runs (support::bench_recommendation), composed Rust-side (slint! strings
        // can't interpolate).
        // v0.8.160 (B4/U11): the card's "Applied" state needs no un-latching here — publishing a
        // NEW recommendation re-evaluates the binding by itself, which is what deriving buys.
        // Generated runs provide labelled starting settings; on a Mac they govern the runtime limits too, as on Windows.
        support::publish_bench_rec(
            app,
            r.sub_fps as i32,
            r.super_fps as i32,
            r.full_res,
            screen_long(),
        );
        // v0.8.82 (tester issue 9): provenance lands with the SAME drain that writes the result —
        // the properties build_settings persists and restore_bench_ui round-trips. The note is
        // composed here (Rust-side — slint! can't concat int+string); Fast View mounts it only
        // while the "Benchmark with" seg contradicts the result's real source.
        app.set_bench_synthetic(r.synthetic);
        app.set_bench_synth_mp(r.synth_mp);
        // v0.8.119 (Y64): both directions — the mount gate is the seg disagreement, not the source.
        app.set_bench_synth_note(bench_provenance_note(r.synthetic, r.synth_mp));
        // v0.8.174 (F2c): the SAME pattern for the Full tier's clamp — the size the upload probe
        // really staged, plus the sentence that says so, written by the drain that wrote the fps.
        // `bench_clamp_note` answers "" when nothing was clamped, and neither surface mounts "".
        app.set_bench_clamp_res(r.full_probe_res as i32);
        app.set_bench_clamp_note(support::bench_clamp_note(r.full_res, r.full_probe_res));
        // 7b (v0.8.63): the benchmark result is durable diagnostics — route it through log_event (which
        // still echoes to stderr) so it lands in falcon.log with a timestamp, not just the console.
        log_event(&format!(
            "benchmark: browse-sustained sub {}={} super {}={} full {}={} fps | decode {}/{}/{} upload {}/{}/{} ({}{})",
            r.sub_res, r.sub_fps, r.super_res, r.super_fps, r.full_res, r.full_fps,
            r.sub_decode, r.super_decode, r.full_decode, r.sub_upload, r.super_upload, r.full_upload,
            // v0.9.10 (Mac fix 3): the full-res bench arm exercises ImageIODecoder on macOS (since 2554558),
            // not nvJPEG — name the engine that actually served. Windows string is byte-identical (`nvJPEG`);
            // cfg-split like the v0.9.9 `GPU/nvJPEG` vs `Image I/O` detail-log precedent (main.rs).
            if r.full_gpu {
                if cfg!(target_os = "macos") { "Image I/O" } else { "nvJPEG" }
            } else {
                "CPU"
            },
            // v0.8.82 (tester issue 9): the log line carries the run's provenance too.
            if r.synthetic { format!(", synthetic {} MP", r.synth_mp) } else { String::new() }
        )); // 7b (v0.8.63): via log_event → falcon.log (was bare eprintln)
    }
}

/// 9) The PHOTO RATE — distinct photographs put on the stage per second — sampled every 500 ms.
///
/// # v0.8.150 (J2): THIS DOC USED TO SAY THE OPPOSITE, AND IT COST A ROUND
///
/// Until this version the comment here read *"fps from the real present rate (rendering notifier),
/// sampled every 500 ms"*, and every word of that after "fps" was false. `photo_count` is
/// incremented in exactly two places, both inside [`step_display`], both under `if prev_idx !=
/// Some(c)` — *"a distinct photo was shown → nav/scrub fps"*. The rendering notifier has never
/// touched it. The 2026-08-05 settings-jank investigation lost real time to the difference: a
/// `fps=0` window means "no new PHOTOGRAPH reached the stage", which during §43's deliberate
/// sharp-frame hold is the app working exactly as designed, and it was being read as dropped frames.
///
/// Two things follow, and both are done rather than noted:
///   * the field this feeds is `photos=` on the `perf:` line and `N photos/s` on the dev HUD — the
///     name now says which rate it is;
///   * the real present rate exists beside it as `frames=`, counted in the rendering notifier where
///     it always should have been (see `present_frames` in main). Before v0.8.150 Falcon had NO
///     presented-frame instrument at all, so the only dropped-frame evidence in a log was
///     `worst_tick=` — which is why the investigation had to reason from tick length alone.
pub(crate) fn update_photo_rate(
    now: Instant,
    fps_at: &RefCell<Instant>,
    photo_count: &Cell<u64>,
    fps_renders: &Cell<u64>,
    cur_fps: &Cell<u32>,
) {
    let win = now.duration_since(*fps_at.borrow());
    if win >= Duration::from_millis(500) {
        let shown = photo_count.get().saturating_sub(fps_renders.get());
        cur_fps.set((shown as f32 / win.as_secs_f32()).round() as u32);
        fps_renders.set(photo_count.get());
        *fps_at.borrow_mut() = now;
    }
}


/// Cache-status meter feed. Reports two things per direction (BEHIND / AHEAD of the current shot),
/// over the hardware-sized prefetch window (`prefetch_ahead`/`behind` — the "win=A+B" HUD numbers):
///   • the SPLIT — each half's share of the bar's width ∝ shots available to cache that way, so the
///     total width is constant and the divider moves toward whichever end the user is near (near the
///     folder end, few shots ahead ⇒ a short right half). A non-empty side floors at MIN_LEN so it
///     stays visible; a truly empty side (folder edge) is 0 (the other half spans the whole bar).
///   • the FILL — cached ÷ available in that direction (the traffic-light colour + fill length),
///     filling toward the centre. So "10 shots left, all cached" is a short but 100%-green right half.
/// Cheap (≤ pa+pb HashMap probes/tick); property writes gate on a quantised change so an idle folder
/// does no UI churn.
///
/// v0.8.113 — THE RULE THE METER IS MEASURED AGAINST. It answers "how full is the cache against the
/// STEADY prefetch target?", and **a pause is not a target change**. The transient zero-window
/// states (G7/H4's collapse for a decode the user is waiting on, the folder-open priming hold) do
/// not move the denominator: on those ticks the meter writes NOTHING and holds its last steady
/// reading, numerator and denominator alike. See [`support::meter_available`] for why (and for what
/// publishing 0/0 did to the indicator instead).
///
/// v0.8.114 — …and the target is per SHOT: the frames the prefetcher is actually trying to bank in
/// each direction (cheap ones over the whole retention window, costly ones only inside the runway),
/// counted by `step_prefetch_fast` into `meter_win`. See [`support::meter_attempted`].
pub(crate) fn step_cache_meter(
    app: &MainWindow,
    c: usize,
    len: usize,
    sharp: Option<&render_prefetch::SharpWindow>,
    fast: &FastTier,
    detail: &RefCell<DetailCache>,
    eff_win: &Cell<(usize, usize)>,
    // v0.8.112 (R6) / v0.8.114 (V4): how many frames each side `step_prefetch_fast` is actually
    // trying to prefetch this tick, counted PER SHOT (`support::meter_attempted`). Where the costly
    // posture narrows things it, not `eff_win`, is the honest denominator — see below.
    meter_win: &Cell<(usize, usize)>,
    // v0.8.196 (WAVE 2, §C): the leaf's SENTENCE, composed once in the tick from the one
    // state-aware composer (`support::efficiency_leaf_tip`) and handed here already written.
    //
    // v0.8.196 fix tail: it arrives as a STRING rather than as `EfficiencyLimits`, because after the
    // skeptics' composer pass the sentence depends on the posture AND the user's browse stop AND the
    // mode AND the power snapshot — four things this step has no business knowing and no way to
    // read. The tick knows all four; this step's job is to decide when the tip is republished.
    leaf_tip: &str,
    // L45: the dedup record is keyed on the CONFIG as well as the reading. The tip's leading clause
    // is derived from `limits`, so a posture change with an unchanged cache reading must still
    // re-publish — a dedup record that ignores what produced the output is the class L45 names.
    last: &MeterLast,
    // 2026-10-28 (the cloud-only round, owner answer 8): a photo whose file (the one each tier reads)
    // was found only in the cloud is never prepared, so it is left out of both numbers.
    shots: &[Shot],
    cloud: &support::CloudNotes,
    gen_now: u64,
    raw_mode: bool,
    rot: &RotState,
) -> Option<MeterReading> {
    if len < 2 {
        // One photo or none: the bar hides and the Eco leaf keeps its place (7B; the owner, message 852).
        hide_cache_meter(app, leaf_tip);
        return None;
    }
    // `available` = frames that EXIST in each direction, capped by the window the app tries to keep
    // hot. k stays in [1, dir_avail], so c+k ≤ len-1 and c-k ≥ 0.
    // D1: while ZOOMED the user browses on the DETAIL (sharp) tier, so the meter must report the
    // full-res banking over the live zoomed window, in list order. Unzoomed keeps the fast-scrub feed.
    // A5: the meter counts along the lane (`review_pin::Lane`): `here` and `places` are `c` and `len`
    // with nothing pinned, and the pinned list's with the Review panel's pin on, as the windows it
    // reads (`eff_win`, `meter_win`) are counted.
    let (ahead_avail, behind_avail, ahead_cached, behind_cached) = if let Some(window) = sharp {
        let lane = window.lane();
        let here = lane.here();
        let d = detail.borrow();
        let (aa, ba) = (window.later, window.earlier);
        let noted = support::cloud_noted_in(cloud, gen_now, shots, support::ReadTier::Detail { raw_mode }, ((here - ba)..=(here + aa)).map(|at| lane.photo(at)));
        let (aa, ac) = support::meter_side((1..=aa).map(|k| lane.photo(here + k)), |i| d.contains_key(&i), &noted);
        let (ba, bc) = support::meter_side((1..=ba).map(|k| lane.photo(here - k)), |i| d.contains_key(&i), &noted);
        (aa, ba, ac, bc)
    } else {
        // Use the EFFECTIVE (VRAM-capped) window, not the boot prefetch_ahead/behind. At 4K proxies
        // the fast budget holds far fewer frames than the boot window wants (e.g. ~78 vs 105+35), so
        // a genuinely-FULL cache was reading ~56% (stuck yellow) against the boot denominator. eff_win
        // is what the app actually tries to keep hot → a full cache now reads 100 % (green).
        //
        // v0.8.112 (R6): …and after v0.8.111 that sentence stopped being true for a COSTLY format.
        // The decode runway is 8 forward, so on a cold HEIC folder the forward half could never
        // exceed ~8/78 ≈ 10% — a permanently red bar reporting an app that is behaving exactly as
        // designed, which is the same dishonesty the eff_win change above was written to remove. The
        // denominator is now the NARROWER of the two: the meter answers "is the app keeping up with
        // what it is TRYING to prefetch?", which after v0.8.111 is the runway, not the retention
        // window. Where nothing is narrowed the two are equal and this is byte-identical.
        //
        // v0.8.113: …and the clause R6 was missing — that "narrower of the two" is only a TARGET
        // while there IS one. The window publishes (0,0) during a PAUSE (G7/H4's collapse, the
        // folder-open priming hold), and a pause is not a target: `meter_available` returns None
        // there and the meter HOLDS its last steady reading rather than publishing a meaningless
        // 0/0 that unmounted both halves of the bar. See its doc for the owner-reported symptom.
        //
        // v0.8.114 (V4): …and R6's "narrower of the two" was FOLDER-grain. It read `pf_win`, which
        // is set by `(lo..=hi).any(is_costly)` — so ONE HEIC anywhere within ±105 shots dropped a
        // JPEG folder's denominator to 8+3, the eight nearest frames warmed instantly and the bar
        // read ~100 % green with ~100 forward frames stone cold. The denominator is now counted per
        // SHOT by `step_prefetch_fast` itself (`support::meter_attempted`), which is where the
        // classification snapshot lives — so the meter stays off the classifier.
        let order = crate::review_pin::current();
        let lane = order.lane(c, len);
        let here = lane.here();
        let Some((aa, ba)) = support::meter_available(eff_win.get(), meter_win.get(), here, lane.len()) else {
            hold_cache_meter(app, last, MeterFeed::Photo, leaf_tip);
            return None;
        };
        let cache = fast.cache.borrow();
        let skipped = fast.meter_skipped.borrow();
        let (a, b) = eff_win.get();
        let lo = here.saturating_sub(b);
        let hi = here.saturating_add(a).min(lane.len() - 1);
        let noted = support::cloud_noted_in(cloud, gen_now, shots, support::ReadTier::Fast, (lo..=hi).map(|at| lane.photo(at)));
        let ready = |i: usize| cache.get(&i).is_some_and(|entry| {
            fast.camera.browse_ready(i, entry, rot.effective_from(i, false),
                shots.get(i).is_some_and(|s| crate::camera_view::uses_camera(s, raw_mode)))
        });
        let admitted = |place: &usize| !skipped.contains(place);
        let (aa, ac) = support::meter_side((here + 1..=hi).filter(admitted).take(aa).map(|at| lane.photo(at)), ready, &noted);
        let (ba, bc) = support::meter_side((lo..here).rev().filter(admitted).take(ba).map(|at| lane.photo(at)), ready, &noted);
        (aa, ba, ac, bc)
    };
    // "Sharp" while zoomed (full-res banking), "Cache" otherwise (fast-scrub proxies).
    let feed = if sharp.is_some() { MeterFeed::Sharp } else { MeterFeed::Photo };
    let reading = MeterReading {
        feed, before: (behind_cached, behind_avail), after: (ahead_cached, ahead_avail), at: MeterAt::Slot(c),
    };
    publish_cache_meter(app, reading, leaf_tip, last);
    Some(reading)
}

/// Which view feeds the cache bar, and so which words its tooltip says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MeterFeed {
    /// The photo view: its browsing previews behind and ahead of the photo shown ("Cache: behind …, ahead …").
    Photo,
    /// The photo view while zoomed: its full-resolution copies ("Sharp: behind …, ahead …").
    Sharp,
    /// The Library: its thumbnails above and below the screen ("Cache: above …, below …").
    Library,
}
impl MeterFeed {
    /// Its part of the dedup key: a thousands digit over the left half's length percentage (0 to 100), so a switch of
    /// view (or of zoom) publishes the new view's reading at once, even when the two readings' fills and split are
    /// equal (L45: the key covers everything the output depends on).
    fn code(self) -> u32 {
        match self {
            Self::Photo => 0,
            Self::Sharp => 1000,
            Self::Library => 2000,
        }
    }
}

/// One reading of the bar: (ready, available) for its left half (behind the photo shown, or above the Library's
/// screen) and for its right half (ahead of it, or below the screen).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MeterReading {
    pub(crate) feed: MeterFeed,
    pub(crate) before: (usize, usize),
    pub(crate) after: (usize, usize),
    /// Where it was read. Only the diagnostic line says it ([`meter_line`]).
    pub(crate) at: MeterAt,
}

/// Where a reading of the bar was taken, for its diagnostic line ([`meter_line`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MeterAt {
    /// The photo view: the current slot when the tick read it (`c`), a place in the installed list. It can be ahead of
    /// the photo presented (after a jump, before its picture arrives), and in a bounded Timeline it is not the photo's
    /// rank in the Library's order (Codex review 169).
    Slot(usize),
    /// The Library: the screen's ranks, tiles or cards, when its window was asked for (from, to; the second not
    /// included).
    Ranks(usize, usize),
}

/// The cache bar's records between ticks: what it last published, and what its diagnostic line last said.
#[derive(Debug)]
pub(crate) struct MeterLast {
    /// The last publication's dedup key ([`publish_cache_meter`]). It starts at a key no reading makes.
    key: Cell<(u32, u32, u32, u32)>,
    /// The view and the four exact counts the diagnostic line last said (Codex review 169: keyed on these, not on what
    /// the bar shows, so a count change whose fills and split round the same says its line, and a new sentence of the
    /// Eco leaf over the same counts says none).
    line: Cell<Option<MeterLineKey>>,
}
/// What the diagnostic line is keyed on: the view, then (ready, available) before and after ([`MeterLast::line`]).
type MeterLineKey = (MeterFeed, (usize, usize), (usize, usize));
impl Default for MeterLast {
    fn default() -> Self {
        Self { key: Cell::new((u32::MAX, u32::MAX, u32::MAX, u32::MAX)), line: Cell::new(None) }
    }
}

fn library_meter_reading(meter: crate::roll_picture::LibraryMeter) -> MeterReading {
    let (from, to) = meter.drawn;
    MeterReading { feed: MeterFeed::Library, before: meter.above, after: meter.below, at: MeterAt::Ranks(from, to) }
}

/// The bar hides (one photo or none in the photo view, a Library list that fits on the screen or has no photos, a view
/// without its own reading yet). While Eco is in effect the title bar keeps the meter's cell for the Eco leaf alone,
/// exactly where it stands beside the bar (the owner's answer 7B, 5 December 2026; and message 852, 6 December 2026:
/// "the leaf always shows when eco is on, regardless of photo open or not"), and the tooltip is the leaf's sentence
/// alone (`leaf_tip`, empty while Eco is not in effect).
fn hide_cache_meter(app: &MainWindow, leaf_tip: &str) {
    if app.get_cache_meter_show() {
        app.set_cache_meter_show(false);
    }
    if app.get_cache_meter_tip().as_str() != leaf_tip {
        app.set_cache_meter_tip(leaf_tip.into());
    }
}

/// A tick with no reading from `feed` (a pause: see `support::meter_available`; or a Library with no window yet). A
/// shown bar holds its last reading when that reading is this view's own (the photo view's, zoomed or not, or the
/// Library's), and hides when it is the other view's: the Library never shows the photo view's counts, nor the photo
/// view the Library's. A hidden bar stays hidden (Codex review 169: a bar never published is no view's, so the first
/// photo-view open of a list, before its first reading, hides it too), with the leaf's current sentence.
fn hold_cache_meter(app: &MainWindow, last: &MeterLast, feed: MeterFeed, leaf_tip: &str) {
    let shown_library = last.key.get().2 / 1000 * 1000 == MeterFeed::Library.code();
    if !app.get_cache_meter_show() || shown_library != (feed == MeterFeed::Library) {
        hide_cache_meter(app, leaf_tip);
    }
}

#[cfg(test)]
thread_local! {
    /// The cache bar's diagnostic lines ([`meter_line`]), for the rows (the log writes them only while Diagnostic
    /// logging is on).
    pub(crate) static METER_LINES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// THE CACHE BAR'S DIAGNOSTIC LINE (the owner, message 827; Codex reviews 165 and 169): written when the view or one of
/// the four counts changes ([`MeterLast`]), never per frame: the view, where the reading was taken ([`MeterAt`]) and the
/// four counts. The log writes it only while Diagnostic logging is on.
pub(crate) fn meter_line(reading: &MeterReading) -> String {
    let MeterReading { feed, before: (bc, ba), after: (ac, aa), at } = *reading;
    let (view, left, right) = match feed {
        MeterFeed::Photo => ("photo view", "behind", "ahead"),
        MeterFeed::Sharp => ("photo view zoomed (sharp copies)", "behind", "ahead"),
        MeterFeed::Library => ("Library", "above", "below"),
    };
    let at = match at {
        MeterAt::Slot(c) => format!("current slot {c}"),
        MeterAt::Ranks(from, to) => format!("drawn ranks {from}..{to}"),
    };
    format!("cache bar: {view}, {at}, {left} {bc}/{ba}, {right} {ac}/{aa}")
}

/// THE LIBRARY'S FEED (4 December 2026, the owner, message 796: "the cache indicator should always show the current
/// cache - in photo view it is fine, but it currently still shows photo view cache in library, which should be
/// corrected to cache status of the library"). While the Library is shown, the bar counts the Library's own
/// thumbnails: `feed` gives the Library's count above and below its screen (`RollView::cache_meter`, counted over the
/// Library's own window by `Picture::cache_meter`), published through the same path as the photo view's. Returns false
/// while the photo view is shown: then `step_cache_meter` feeds the bar.
/// - No reading (no window yet: a layout settling, a folder opening, an empty Library): the bar holds the Library's last
///   reading ([`hold_cache_meter`]).
/// - Nothing above and nothing below (the whole list fits on the screen): the bar hides, as the photo view's hides for
///   a list of one photo.
pub(crate) fn library_cache_meter(
    app: &MainWindow,
    feed: impl FnOnce() -> Option<crate::roll_picture::LibraryMeter>,
    leaf_tip: &str,
    last: &MeterLast,
) -> bool {
    if !app.get_library_mounted() {
        return false;
    }
    match feed() {
        None => hold_cache_meter(app, last, MeterFeed::Library, leaf_tip),
        Some(m) if m.above.1 == 0 && m.below.1 == 0 => hide_cache_meter(app, leaf_tip),
        Some(m) => publish_cache_meter(
            app,
            library_meter_reading(m),
            leaf_tip,
            last,
        ),
    }
    true
}

/// One tick of the cache bar, as `frame_cache_meter` runs it: the Library feeds it while the Library is shown
/// ([`library_cache_meter`], from `library`), the photo view otherwise (`photo`: the tick's `step_cache_meter`).
pub(crate) fn feed_cache_meter(
    app: &MainWindow,
    library: impl FnOnce() -> Option<crate::roll_picture::LibraryMeter>,
    photo: impl FnOnce(),
    leaf_tip: &str,
    last: &MeterLast,
) {
    if !library_cache_meter(app, library, leaf_tip, last) {
        photo();
    }
}

/// THE ONE PUBLISHING PATH of the cache bar, for both views: the two halves' split and fill, the dedup, and the
/// tooltip with the Eco leaf's sentence in front.
pub(crate) fn publish_cache_meter(
    app: &MainWindow,
    reading: MeterReading,
    leaf_tip: &str,
    last: &MeterLast,
) {
    let MeterReading { feed, before: (before_cached, before_avail), after: (after_cached, after_avail), .. } = reading;
    // The diagnostic line: when the view or one of the four counts changes, whatever the bar shows ([`MeterLast`]).
    let said = Some((feed, reading.before, reading.after));
    let counts_changed = last.line.replace(said) != said;
    if counts_changed {
        let line = meter_line(&reading);
        support::log_event(&line);
        #[cfg(test)]
        METER_LINES.with(|lines| lines.borrow_mut().push(line));
    }
    // FILL fraction (cached ÷ available). An empty direction (folder edge) is trivially "full" — no
    // gap to show — but it also gets len==0 below, so it renders as nothing, not a green stub.
    let frac_after = if after_avail == 0 { 1.0 } else { after_cached as f32 / after_avail as f32 };
    let frac_before =
        if before_avail == 0 { 1.0 } else { before_cached as f32 / before_avail as f32 };
    // SPLIT: each half's width share ∝ its available count (sum == 1, so total width is constant). A
    // non-empty side floors at MIN_LEN (stays visible) by stealing from the other; a 0-count side
    // (edge) stays 0 so the other half spans the full bar.
    let total_avail = (after_avail + before_avail).max(1) as f32;
    let mut len_before = before_avail as f32 / total_avail;
    let mut len_after = after_avail as f32 / total_avail;
    const MIN_LEN: f32 = 0.14; // ~8 px of the 62 px bar — a legible minimum half
    if before_avail > 0 && after_avail > 0 {
        if len_before < MIN_LEN {
            len_before = MIN_LEN;
            len_after = 1.0 - MIN_LEN;
        } else if len_after < MIN_LEN {
            len_after = MIN_LEN;
            len_before = 1.0 - MIN_LEN;
        }
    }
    let pct = |f: f32| (f * 100.0).round() as u32;
    // dedup key: (before fill %, after fill %, before length % + the feed's thousands digit) — length_after
    // is 1-before. The feed digit flips the key across the zoom boundary and across a switch of view, so the tip's
    // words refresh even if both readings happen to share the same percentages.
    // v0.8.196: …and the posture epoch, so the leaf's own sentence is not stale behind an unchanged
    // reading (L45). v0.8.196 fix tail: it is now a hash of THE SENTENCE ITSELF rather than of two of
    // the several things the sentence derives from — the dedup record keys on exactly what it
    // publishes, which is the strongest form of the rule and the only one that cannot fall behind a
    // composer change. FNV-1a over the bytes; a released posture composes "" and hashes to the basis.
    let fnv = |h: u32, b: u8| (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    let mut eff_key = leaf_tip.bytes().fold(0x811c_9dc5u32, fnv);
    // The Library's and the zoomed photo view's readings: the four exact counts too, so a reading with the same fills
    // and split but other numbers (a window made shorter, its pictures all ready before and after) still renews the
    // tooltip. The unzoomed photo view's key has no counts: its windows can hold thousands of previews, and one
    // publish for each of them would redraw the bar far more often than its picture changes.
    if feed != MeterFeed::Photo {
        for n in [before_cached, before_avail, after_cached, after_avail] {
            eff_key = (n as u64).to_le_bytes().into_iter().fold(eff_key, fnv);
        }
    }
    let key = (pct(frac_before), pct(frac_after), pct(len_before) + feed.code(), eff_key);
    if last.key.get() != key || !app.get_cache_meter_show() {
        last.key.set(key);
        app.set_cache_meter_show(true);
        app.set_cache_frac_before(frac_before);
        app.set_cache_frac_after(frac_after);
        app.set_cache_len_before(len_before);
        app.set_cache_len_after(len_after);
        // Language packs (round 2): each feed's readout is one whole message.
        let readout = match feed {
            MeterFeed::Sharp => tr_format!(
                "Sharp: behind {behind_cached}/{behind_avail}, ahead {ahead_cached}/{ahead_avail}",
                behind_cached = before_cached,
                behind_avail = before_avail,
                ahead_cached = after_cached,
                ahead_avail = after_avail
            ),
            MeterFeed::Photo => tr_format!(
                "Cache: behind {behind_cached}/{behind_avail}, ahead {ahead_cached}/{ahead_avail}",
                behind_cached = before_cached,
                behind_avail = before_avail,
                ahead_cached = after_cached,
                ahead_avail = after_avail
            ),
            MeterFeed::Library => tr_format!(
                "Cache: above {above_cached}/{above_avail}, below {below_cached}/{below_avail}",
                above_cached = before_cached,
                above_avail = before_avail,
                below_cached = after_cached,
                below_avail = after_avail
            ),
        };
        let leaf = leaf_tip;
        // v0.8.196 (WAVE 2, §C): THE LEAF'S TIP RIDES THIS ONE, and that is a deliberate deviation
        // from §1C's "Tip on the leaf" — recorded in the round's §C. The meter already owns a
        // hoisted, display-only tooltip twin at the window root (v0.8.120/Y74) which is the ONE
        // tooltip in this app that live-updates while hovered and takes no ~600 ms dwell, because it
        // describes a continuously-changing readout. A second TouchArea over the leaf's 12 px would
        // have stolen `cmta`'s hover there, needed its own reset on every one of the meter's five
        // documented leave paths (L22), and split one indicator's explanation across two tooltips
        // with two different dwells. One hover writer, one sentence, the leaf's clause first.
        app.set_cache_meter_tip(if leaf.is_empty() {
            readout.into()
        } else {
            // The leaf's sentence, then the readout: one message, so a pack can order the two.
            tr_format!("{leaf} · {readout}", leaf = leaf, readout = readout).into()
        });
    }
}

/// 4b) adaptive scrub resolution — §43: the fast-scrub tier ALWAYS follows the window now (the
/// old OFF/fixed-res and Speed/fps-target arms are retired: dropping resolution alone never bought
/// the fps it promised — scrub-30fps memory). The window long edge sets the target dim and
/// `quality_super` picks which DCT stop brackets it (sub = the stop below, faster/softer ·
/// super = the stop above → downsampled, sharp). Applied only when stopped + 250 ms-debounced.
/// Stage 3 (v0.7.7): only a TIER FLIP clears the caches now — a same-tier GROW keeps the stale
/// entries displaying while the dim-aware wanted filter re-decodes over them (no maximize flash),
/// and a SHRINK keeps the superset frames (B3). Drives BOTH `scrub_dim_atomic` (target long side)
/// and `fast_super_atomic` (the bracketing pick).
pub(crate) fn step_adaptive_res(
    app: &MainWindow,
    now: Instant,
    stopped: bool,
    adapt_max: u32,
    adapt_want: &Cell<u32>,
    adapt_want_super: &Cell<bool>,
    adapt_since: &RefCell<Instant>,
    scrub_dim_atomic: &AtomicU32,
    fast_super_atomic: &AtomicBool,
    cache: &RefCell<FastCache>,
    l2: &RefCell<L2Store>, // v0.7.7: the RAM tier mirrors the VRAM keep/clear rules here
    blur_key: &RefCell<BackdropKey>,
    // v0.8.196 fix tail (skeptic B, R6): the USER's own Fast View tier as it stood when this step
    // last APPLIED one. It is the whole of "whose flip is this?" — a change here is the user moving
    // his own Seg, which clears exactly as it always has; a flip with this unchanged is the
    // posture's, and the posture's edges may not cost him a window of re-decodes.
    user_super_applied: &Cell<bool>,
    // v0.8.196 fix tail (skeptic B, R6): the DEBOUNCED sampling bias — the posture through a 2 s
    // quiet window. Deliberately a SEPARATE argument from `efficiency` below: this one moves the
    // decoded tier and every edge of it costs a window of re-decodes, so it waits for the posture to
    // mean it; that one is the live posture bit and the log must name what is true right now.
    bias: bool,
    // v0.8.195 (EFFICIENCY MODE, consumer 5): OBSERVABILITY ONLY at this site. The suppression
    // itself lives in `step_prefetch_fast`, where the ask is made — this step marks the frames
    // stale and has never dispatched anything. What it owns is the one line a reader greps for, and
    // a grow whose sweep is being withheld must not print the same sentence as one whose sweep is
    // running (U15: three outcomes, three sentences, and this is now the fourth).
    efficiency: bool,
) {
    // The window long side in PHYSICAL px, rounded UP to ADAPT_STEP and clamped — the target
    // the sub/supersample tiers then bracket. (No "% of window": the fast decode only lands on
    // 1/2ⁿ DCT stops, so the tier choice IS the real lever — see PLAN §35.14.)
    let win_long = (app.get_stage_w().max(app.get_stage_h()) * app.window().scale_factor()).max(1.0);
    let want = (((win_long / ADAPT_STEP as f32).ceil() as u32).max(1) * ADAPT_STEP)
        .clamp(SCRUB_DIM_MIN, adapt_max);
    // 0 = Subsample, 1 = Supersample.
    // v0.8.196 (WAVE 2, §A): while the posture is engaged the fast tier is BIASED to Subsample —
    // the DCT stop below the window instead of the one above it, which roughly halves the decoded
    // frame (the owner's laptop was paying 447–1733 ms for 2176 px supersampled frames on battery).
    // The user's own setting is untouched and comes back on release through this very block: a
    // change of `want_super` IS a tier flip, so the existing flip path clears both caches on the way
    // in and on the way out, exactly as a hand-flipped seg does. Nothing latches (L43).
    let user_super = app.get_quality_super() != 0;
    let want_super = support::efficiency_quality_super(user_super, bias);
    // ── v0.8.196 TAIL 2 (verifier DEVIATION 3a-i) — WHERE THE APPLIED BIT WOULD GO STALE. ──────
    // While the bias is MASKING his Seg, `want_super` is false for either of the user's values, so
    // the apply block below is structurally blind to a change he makes there — and item 9's whole
    // point is to send him to that Seg while the posture holds it. Left un-synced, the bit says
    // "Supersample" long after he picked Subsample, and his NEXT genuine flip reads as the
    // POSTURE's: `user_flip` false, so it takes the grow path instead of the clear the ruling
    // promises it takes "exactly as it always has".
    //
    // The re-sync belongs HERE and only here, i.e. exactly where the masking is. Outside the mask
    // `want_super` tracks `user_super`, so the apply block sees his change itself; pre-syncing there
    // would make an ordinary released Subsample→Supersample flip stop clearing, which is the
    // v0.7.7 §57 invariant this whole term exists to keep.
    if bias {
        user_super_applied.set(user_super);
    }

    if want != adapt_want.get() || want_super != adapt_want_super.get() {
        adapt_want.set(want);
        adapt_want_super.set(want_super);
        *adapt_since.borrow_mut() = now;
    }
    // Apply BOTH atomics atomically-enough (same tick, stopped, debounced) when EITHER changed —
    // a tier flip changes the decoded resolution just as a dim change does.
    let old_want = scrub_dim_atomic.load(Ordering::Relaxed);
    let old_super = fast_super_atomic.load(Ordering::Relaxed);
    if (want != old_want || want_super != old_super)
        && stopped
        && now.duration_since(*adapt_since.borrow()) >= Duration::from_millis(250)
    {
        window_render::set_fast_decode_target(scrub_dim_atomic, fast_super_atomic, want, want_super);
        // B3 (v0.7.6) + stage 3 (v0.7.7): only a supersample-TIER FLIP (a different decoded
        // resolution at the SAME bucket — the dim tags can't tell old from new) still clears; both
        // VRAM and L2 wipe together. On a SHRINK the cached frames are a strict quality SUPERSET
        // (larger than the new want) and the GPU downsamples them for free → KEEP (B3). On a
        // same-tier GROW (the maximize case) we now ALSO keep BOTH tiers: the stale entries keep
        // DISPLAYING (image-fit upscaled, slightly soft) while the dim-aware wanted filter marks
        // them for re-decode — each landing replaces its entry in place, so a maximize sharpens
        // within ~a second instead of flashing an empty stage (the deferred maximize fix #4). The
        // byte-budget eviction reclaims the mixed-dim overhang lazily (farthest-outside-window
        // first, so the visible neighbourhood's stand-ins survive), and the eff_win frame-bytes
        // estimate sizes off the LARGEST cached frame → conservative during the mix, self-heals.
        let dim_grew = want > old_want;
        let tier_flip = want_super != old_super;
        // ── v0.8.196 FIX TAIL (skeptic B, R6 — CONFIRMED): WHOSE FLIP, AND WHAT IT COSTS. ───────
        //
        // The round made the posture flip the tier, and `tier_flip` unconditionally cleared the fast
        // VRAM cache AND the RAM L2 — **including the frame on the stage**. On the machine this wave
        // exists for that is a soft or blank stage plus a cold strip at EVERY engage and EVERY
        // release, on a predicate that flaps: unplug mid-browse and the photograph under the cursor
        // goes soft; replug and it happens again. The block's own neighbour names the symptom (the
        // same-tier grow arm exists so a maximize "sharpens within ~a second instead of flashing an
        // empty stage").
        //
        // Half of it was never necessary, and the code's own B3 rule says so. A tier flip is only a
        // CLEAR when the app cannot tell the old frames from the new ones — which is the USER's
        // flip, where both directions are possible and the entries carry no tier tag. The posture's
        // flip has a KNOWN DIRECTION at each edge:
        //   * ENGAGE (Supersample → Subsample) is a **SHRINK**: the cached frames are a strict
        //     quality superset of the new want and the GPU downsamples them for free. B3's own
        //     words. KEEP, mark nothing, re-decode nothing — the edge costs zero and nothing moves.
        //   * RELEASE (Subsample → Supersample) is a **GROW**: the cached frames are a quality
        //     subset, so they stay on stage as stand-ins and are marked for re-decode through the
        //     ordinary wanted path, exactly as a window grow's are. `dim = 0` is that mark: it
        //     satisfies no want (`l2::dim_satisfies`), so `fast_want_class` answers `Some(true)`
        //     (stale-upgrade) and each landing replaces its entry in place. Nothing flashes.
        let user_flip = user_super != user_super_applied.get();
        let cleared = tier_flip && user_flip;
        // A tier flip UP is a grow in quality even at an unchanged dim, which is what the log says.
        let grew = dim_grew || (tier_flip && want_super);
        // log_event, not eprintln: a clear is a full re-decode, so it MUST be visible in
        // falcon.log forensics — the 2026-07-06 lag hunt chased invisible flips.
        // v0.8.195 fix tail (skeptic A, O3): the four-way suffix is `support::adaptive_res_suffix`
        // now — a pure fn with a table. It shipped as an inline `if` chain with no test anywhere in
        // the tree touching either literal, and the round's own close claimed otherwise.
        log_event(&format!(
            "scrub res → {want} px ({}){}",
            if want_super { "supersample" } else { "subsample" },
            support::adaptive_res_suffix(cleared, grew, efficiency)
        ));
        user_super_applied.set(user_super);
        if cleared {
            // v0.7.7 (§57 fix): clear BOTH tiers. Frames already decoded at the OLD tier that are
            // still in flight (the pool's drain_buf, or handed to the serial upload thread) land
            // AFTER this clear — they carry a `sup` tier tag and are rejected by the sup guard in
            // step_upload_drain (and dropped early in step_upload_fast), so they never re-enter
            // either cache. Deliberately DON'T flush the pump queue/inflight here: step_prefetch_fast
            // rebuilds the queue every tick and inflight self-corrects — the tag makes the late
            // results harmless, so a flush would only add churn.
            window_render::clear_fast_decode_tiers(cache, l2);
        } else if tier_flip && want_super {
            // THE RELEASE EDGE: keep every frame, invalidate every claim. See the block above.
            window_render::mark_fast_decode_tiers_stale(cache, l2);
        }
        // (The ENGAGE edge — `tier_flip && !want_super` — deliberately does nothing at all: B3.)
        window_glass::invalidate_backdrop(blur_key); // geometry changed → rebuild the frosted backdrop either way
    }
}

#[cfg(test)]
#[path = "browse_limits_tests.rs"]
mod tests;

pub(crate) fn thumbnail_mode() -> u8 {
    THUMB_MODE.load(Ordering::Relaxed)
}

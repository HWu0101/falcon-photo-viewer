//! The window's fast, detail, zoom and animated image pipeline.
//!
//! `State` gathers the render handles from startup. `wire` installs the render
//! controls. `frame` and the steps that return values run at the timer's original
//! call sites. The timer still owns the worker receivers in `Pumps`.
//!
//! Readable by others: `State::cells` provides the render caches, source dimensions,
//! animated GIF facts, detail cap and frost preference. `cache_windows` shares the
//! current ranges with the grid and cache meter. `detail_queued` is the timer's
//! liveness check. The owner commands below keep the cross-feature writes in place.
use crate::cloud_sweep::step_cloud_retry_with;
use crate::render_display::{step_display, step_gif_advance};
use crate::render_prefetch::{momentum_split_ahead, step_prefetch_detail, step_prefetch_fast, zoomed_detail_ahead};
use crate::render_upload::{step_upload_detail, step_upload_drain, step_upload_fast, step_vram_recovery};
use crate::roi::{step_roi_compare, step_roi_single, step_upload_roi};

use crate::*;
use falcon_decode::DecodeError;
use falcon_nvjpeg::Request as CardRequest;

pub(crate) struct Cells {
    pub(crate) adapt_max: u32,
    pub(crate) actual_vram: u64,
    pub(crate) roi_base: u32,
    pub(crate) fast_budget: Rc<Cell<u64>>,
    pub(crate) detail_budget: Rc<Cell<u64>>,
    pub(crate) prefetch_ahead: Rc<Cell<usize>>,
    pub(crate) prefetch_behind: Rc<Cell<usize>>,
    pub(crate) detail_cap: Rc<Cell<u32>>,
    pub(crate) roi_max: Rc<Cell<u32>>,
    pub(crate) roi_ss: Rc<Cell<f32>>,
    pub(crate) vram_target: Rc<Cell<VramTier>>,
    pub(crate) last_oom: Rc<Cell<Instant>>,
    pub(crate) shown: Rc<RefCell<Option<support::ShownRec>>>,
    pub(crate) shown_dims: Rc<RefCell<(u32, u32)>>,
    pub(crate) shown_standin: Rc<Cell<bool>>,
    pub(crate) l2: Rc<RefCell<L2Store>>,
    pub(crate) detail: Rc<DetailTier>,
    pub(crate) roi: Rc<RoiZoom>,
    pub(crate) gif_animated: Rc<RefCell<tick::AnimatedGifs>>,
    pub(crate) roi_settle: Rc<RefCell<Instant>>,
    pub(crate) last_view: Rc<Cell<(f32, f32, f32)>>,
    pub(crate) gpu_store: Rc<RefCell<Option<Gpu>>>,
    pub(crate) upload_gpu_tx_slot: Rc<RefCell<Option<Sender<Gpu>>>>,
    pub(crate) cloud_retry: Rc<RefCell<HashMap<usize, cloud_sweep::CloudRetry>>>,
    pub(crate) parked_done: Rc<RefCell<Vec<support::UploadDone>>>,
    pub(crate) raw_mode: Arc<AtomicBool>,
    pub(crate) det_epoch: Arc<AtomicU64>,
    pub(crate) det_busy: Arc<AtomicBool>,
    pub(crate) det_cpu: Arc<AtomicBool>,
    pub(crate) detail_dim_atomic: Arc<AtomicU32>,
    pub(crate) scrub_dim_atomic: Arc<AtomicU32>,
    pub(crate) fast_super: Arc<AtomicBool>,
    pub(crate) async_blur: Arc<AtomicBool>,
    pub(crate) frost_thumb: Arc<AtomicBool>,
    pub(crate) ram_l2: Arc<AtomicBool>,
    pub(crate) detail_sched: Arc<AtomicBool>,
    pub(crate) upload_zoom_sharp: Arc<AtomicBool>,
    pub(crate) roi_busy: Arc<AtomicBool>,
    pub(crate) roi_decode_ms: support::RoiDecodeMs,
    pub(crate) vram_oom: Arc<AtomicBool>,
    pub(crate) gpu_lost: Arc<AtomicBool>,
    pub(crate) stage_release: Arc<AtomicBool>,
    pub(crate) stage_resident: Arc<AtomicU64>,
    pub(crate) stage_kept: Arc<AtomicU64>,
    pub(crate) upload_degraded: Arc<AtomicU32>,
    pub(crate) upload_focus: Arc<Mutex<Option<(u64, usize)>>>,
    pub(crate) use_nvjpeg: Arc<AtomicBool>,
    pub(crate) nvjpeg_choice: Arc<AtomicBool>,
    pub(crate) det_awaited: Arc<AtomicI64>,
    pub(crate) detail_ahead_atomic: Arc<AtomicUsize>,
    pub(crate) upload_job_tx: std::sync::mpsc::SyncSender<UploadJob>,
    pub(crate) req_tx: Sender<crate::photo_flight::SharpRequest>,
    pub(crate) roi_req_tx: Sender<RoiReq>,
    pub(crate) photo_count: Rc<Cell<u64>>,
    pub(crate) last_detail_ms: Rc<Cell<u32>>,
    pub(crate) last_detail_gpu: Rc<Cell<bool>>,
}

pub(crate) struct FrameSeeds {
    pub(crate) gpu_memory: gpu_memory::GpuMemory,
    pub(crate) l2_pressure_at: RefCell<Instant>,
    pub(crate) background_t: RefCell<background_memory::Background>,
    pub(crate) bg_forced: Option<background_memory::Target>,
    pub(crate) bg_enabled: bool,
    pub(crate) bg_mem_started: Instant,
    pub(crate) last_cloud_sweep: RefCell<Instant>,
    pub(crate) det_last_nav: Cell<(usize, Instant, bool)>,
    pub(crate) eff_win: Cell<(usize, usize)>,
    pub(crate) pf_win: Cell<(usize, usize)>,
    pub(crate) meter_win: Cell<(usize, usize)>,
    pub(crate) vel_t: Cell<Instant>,
}

#[derive(Default)]
struct SharpBrowseLog {
    shown: Option<(u64, usize, Instant)>,
    waiting: Option<(u64, usize, Instant)>,
}

impl SharpBrowseLog {
    fn observe(&mut self, gen: u64, shown: Option<usize>, awaited: Option<usize>, now: Instant) -> Option<String> {
        // On the tick that pays the step, navigation has already cleared its awaited slot.
        let previous_wait = self.waiting;
        if self.waiting.map(|(g, i, _)| (g, i)) != awaited.map(|id| (gen, id)) {
            self.waiting = awaited.map(|id| (gen, id, now));
        }
        let id = shown?;
        if self.shown.map(|(g, i, _)| (g, i)) == Some((gen, id)) { return None; }
        let previous = self.shown.replace((gen, id, now));
        let rate = previous.filter(|(g, _, _)| *g == gen)
            .map(|(_, _, t)| now.duration_since(t).as_secs_f64()).filter(|s| *s > 0.0)
            .map_or_else(|| "first".to_owned(), |secs| format!("{:.2}/s", 1.0 / secs));
        let wait_ms = previous_wait.filter(|(g, i, _)| (*g, *i) == (gen, id))
            .map_or(0, |(_, _, t)| now.duration_since(t).as_millis());
        Some(format!("sharp browse: full-res #{id} shown, rate={rate} sharp_wait={wait_ms}ms"))
    }
}

struct Local {
    sharp_browse_log: RefCell<SharpBrowseLog>,
    integrated: std::cell::OnceCell<bool>,
    gpu_memory: gpu_memory::GpuMemory,
    fast_uploads: Cell<u32>,
    l2_hits: Cell<u32>,
    l2_pressure_at: RefCell<Instant>,
    background_t: RefCell<background_memory::Background>,
    bg_forced: Option<background_memory::Target>,
    bg_enabled: bool,
    bg_released: Cell<background_memory::Released>,
    bg_mem_started: Instant,
    bg_mem_log_at: Cell<Option<Instant>>,
    alloc_sampled_at: Cell<Option<Instant>>,
    last_cloud_sweep: RefCell<Instant>,
    last_restore_t: Cell<Option<Instant>>,
    vram_restore_mem_t: Cell<support::VramRestoreMemory>,
    det_last_nav: Cell<(usize, Instant, bool)>,
    det_nav_rate: Cell<f32>,
    eff_win: Cell<(usize, usize)>,
    pf_win: Cell<(usize, usize)>,
    meter_win: Cell<(usize, usize)>,
    primed_gen: Cell<u64>,
    primed_c: Cell<usize>,
    open_prime: Cell<Option<Instant>>,
    scrub_vel: Cell<f32>,
    vel_gen: Cell<u64>,
    vel_c: Cell<usize>,
    vel_t: Cell<Instant>,
    split_committed: Cell<f32>,
    gpu_lost_handled: Cell<bool>,
    settings_throttle_on: Cell<bool>,
    interact_gate_on: Cell<Option<(support::GateArm, bool)>>,
    last_full_publish: Cell<Option<Instant>>,
    parked_full: RefCell<Option<Detail>>,
    pg_last_print: Cell<Option<Instant>>,
    pg_suppressed: Cell<u32>,
    panel_vp_seen: Cell<(f32, f32)>,
}

pub(crate) struct Pumps {
    pub(crate) upload_done_rx: Receiver<UploadDone>,
    pub(crate) rx: Receiver<Decoded>,
    pub(crate) det_rx: Receiver<Detail>,
    pub(crate) roi_res_rx: Receiver<RoiRes>,
    pub(crate) roi_yuv_res_rx: Receiver<RoiYuvRes>,
    pub(crate) dims_res_rx: Receiver<tick::DimsAnswer>,
    pub(crate) gif: GifLane,
}

type CacheWindow = Cell<(usize, usize)>;

pub(crate) struct State {
    pub(crate) cells: Cells,
    local: std::cell::OnceCell<Local>,
}

impl State {
    pub(crate) fn new(cells: Cells) -> Self {
        Self { cells, local: std::cell::OnceCell::new() }
    }

    pub(crate) fn seed_frame(&self, seeds: FrameSeeds) {
        let FrameSeeds {
            gpu_memory,
            l2_pressure_at,
            background_t,
            bg_forced,
            bg_enabled,
            bg_mem_started,
            last_cloud_sweep,
            det_last_nav,
            eff_win,
            pf_win,
            meter_win,
            vel_t,
        } = seeds;
        // Perf diagnostics (v0.2.8a): count fast-frame uploads + worst tick between periodic logs, so
        // falcon.log surfaces a prefetch THRASH (high steady upload churn = window > cache capacity).
        let fast_uploads = Cell::new(0u32);
        let l2_hits = Cell::new(0u32); // v0.7.7: frames served from RAM this perf window (acceptance).
                                       // v0.8.170: the full-res tier feeds it too — see the  field.
        // What this absence has released so far (for the log), and the memory line's clock.
        let bg_released = Cell::new(background_memory::Released::default());
        let bg_mem_log_at: Cell<Option<Instant>> = Cell::new(None);
        let alloc_sampled_at: Cell<Option<Instant>> = Cell::new(None);
        // v0.8.183 (W3b): the VRAM restore's failure memory — when the target tier was last restored,
        // and how many of those restores the card answered with another OOM inside their own band.
        let last_restore_t: Cell<Option<Instant>> = Cell::new(None);
        let vram_restore_mem_t: Cell<support::VramRestoreMemory> = Cell::new(Default::default());
        // U1: ids currently in flight on the upload thread — prefetch/readiness treat them as in-progress;
        // the drain (or a Failed reply) always clears them (stamped, replied, retryable). v0.8.26 (§64):
        // this set lives in FastTier now — reached via `fast_t.uploading`. v0.8.30 (§64): the DETAIL upload
        // slot likewise lives in DetailTier now — reached via `detail_t.uploading`.
        // Ids REQUESTED from the detail worker whose results haven't been dequeued yet: a decoded frame
        // can sit in det_rx while an earlier one bands, and it's in neither the cache, the pending slot,
        // nor det_busy — without this the prefetch re-decoded each shot ~2× (boot log). A SET, not one
        // slot: the worker outpaces the banding, so several undequeued results can be outstanding at
        // once (a single latch got overwritten — #2/#3 still double-decoded). Dequeue removes the
        // matching sent mark. A list landing moves a compatible selected mark and clears the rest,
        // so a revoked queued request can end without a reply.
        // v0.7.9 (Lever 2): EWMA of the recent landing rate (landings/s), folded once per landing in
        // step_prefetch_detail. A scrub rhythm pushes it over NAV_RATE_THRESHOLD → a micro-pause defers
        // the neighbor prefetch burst to genuine stillness; a slow tap-inspect rhythm stays under it.
        let det_nav_rate: Cell<f32> = Cell::new(0.0);
        // v0.8.111 (the pool posture, lever 3 — OPEN PRIMING). `primed_gen` = the folder generation the
        // hold was armed for; `open_prime` = when it was armed (`None` = disarmed). Keying on the
        // generation arms it at EVERY folder land — the boot scan and every `apply_scan` swap alike —
        // without a second latch to keep in step with the scan chokepoints.
        //
        // Nearby photos (2 November): the collapse below now applies only to HEIC, a RAW develop and the
        // Mac (`support::priming_shuts_window`). On other formats the hold keeps the window and rations the
        // asks to two photos each side (`support::open_let_through`). Arming and release are unchanged.
        //
        // While the hold is on, the fast window collapses to the DISPLAYED shot, so that shot's full-res
        // decode is dispatched before 18 workers take multi-second HEVC decodes of photos nobody has
        // looked at (the owner's `full-res #0: 9966ms` on a drag-in). It releases when that decode has
        // LANDED — not when it was dispatched; that distinction is measured and is the whole reason the
        // latch exists (see `support::open_prime_holds`) — or at `OPEN_PRIME_MAX_MS` for a detail tier
        // that never engages, so no pathological folder leaves the browse suppressed.
        //
        // v0.8.112 (R4): `primed_c` = the shot index it was armed FOR. The hold is that shot's, not the
        // tier's: navigate off it and the premise ("protect the photo the user just dropped in") is
        // gone, so the browse gets its runway back immediately.
        let primed_gen: Cell<u64> = Cell::new(u64::MAX);
        let primed_c: Cell<usize> = Cell::new(usize::MAX);
        let open_prime: Cell<Option<Instant>> = Cell::new(None);
        // A3 (v0.3.67): adaptive-momentum prefetch-split state (see momentum_split_ahead). scrub_vel =
        // a smoothed SIGNED frames/sec; split_committed = the deadband-held ahead share; vel_gen = the
        // folder generation the state belongs to (a swap resets it → the new folder starts symmetric).
        let scrub_vel: Cell<f32> = Cell::new(0.0);
        let vel_gen: Cell<u64> = Cell::new(u64::MAX);
        let vel_c: Cell<usize> = Cell::new(usize::MAX);
        let split_committed: Cell<f32> = Cell::new(0.67); // P2: 2:1 ahead:behind default (= BASE_AHEAD)
        // M1 (v0.8.73): one-shot guard so the device-loss handling (log + quit) fires exactly once — the
        // latch stays set, so every later tick would otherwise re-enter. Moved into the tick (UI-thread only).
        let gpu_lost_handled: Cell<bool> = Cell::new(false);
        // v0.8.157 (§4): the settings-open throttle's EDGE, so the log says ENGAGED and RELEASED exactly
        // once each instead of 62.5 times a second. UI-thread-only, like every other Cell in this block.
        let settings_throttle_on: Cell<bool> = Cell::new(false);
        // v0.8.176 (W2): the INTERACTION arm's edge, for the same one-line-each-way reason.
        // v0.8.178 (W4): …and it tracks the arm's three-valued GATE now, so the log names WHICH state
        // the burst is in rather than only whether something is holding it.
        // v0.8.178 (W4 tail): `None` until the first tick computes a state. A cell seeded to a VALUE
        // claims the app was in that state before it ran, and boot's clocks make the first computed
        // answer `Pace` — so the old `Full` seed opened every session with a transition line for a
        // transition that never happened.
        // v0.8.178 (W4 tail 2): …and it tracks the LADDER ROW, not the three-valued state, so a change
        // between two rows that both answer `Pace` is still a change the log reports.
        // v0.8.179 (W4 wave-2 tail): the ARM and the fast tier's hold — see the edge below for why the
        // arm alone stopped being one posture.
        let interact_gate_on: Cell<Option<(support::GateArm, bool)>> = Cell::new(None);
        // v0.8.176 (W2): the last (Review-panel, folder-grid) viewport offsets this tick saw. A panel
        // scroll moves a Slint `Flickable` internally and calls NO Rust callback — the only thing that
        // crosses back is the `sel-vp-y` / `grid-vp-y` mirror the demand-loaders already read every tick.
        // So a CHANGE in either mirror is the panel-scroll stamp, and it costs two f32 compares on a path
        // that was already reading both properties. `f32::NAN` seeds it so the very first tick cannot
        // register a scroll (NAN != NAN, but the stamp is guarded on `is_finite` below).
        let panel_vp_seen: Cell<(f32, f32)> = Cell::new((f32::NAN, f32::NAN));
        // …and the pacing clock for speculative full-res publishes while it is engaged. `None` = nothing
        // has been published yet this session, which must not read as "a publish just happened".
        let last_full_publish: Cell<Option<Instant>> = Cell::new(None);
        // v0.8.160 (P4/U5): the one full-res frame the publish pace is holding back, if any. Held
        // rather than dropped (the decode is already paid for) and re-validated by the next tick.
        let parked_full: RefCell<Option<Detail>> = RefCell::new(None);
        // §D: the posture log's quiet window — when it last printed, and how many arm changes it has
        // swallowed since. Both live beside `interact_gate_on`, which they only ever qualify.
        let pg_last_print: Cell<Option<Instant>> = Cell::new(None);
        let pg_suppressed: Cell<u32> = Cell::new(0);
        let local = Local {
            sharp_browse_log: RefCell::default(),
            gpu_memory,
            fast_uploads,
            l2_hits,
            l2_pressure_at,
            background_t,
            bg_forced,
            bg_enabled,
            bg_released,
            bg_mem_started,
            bg_mem_log_at,
            integrated: std::cell::OnceCell::new(),
            alloc_sampled_at,
            last_cloud_sweep,
            last_restore_t,
            vram_restore_mem_t,
            det_last_nav,
            det_nav_rate,
            eff_win,
            pf_win,
            meter_win,
            primed_gen,
            primed_c,
            open_prime,
            scrub_vel,
            vel_gen,
            vel_c,
            vel_t,
            split_committed,
            gpu_lost_handled,
            settings_throttle_on,
            interact_gate_on,
            last_full_publish,
            parked_full,
            pg_last_print,
            pg_suppressed,
            panel_vp_seen,
        };
        assert!(self.local.set(local).is_ok(), "render frame seeded twice");
    }

    fn local(&self) -> &Local {
        self.local.get().expect("render frame seeded before the timer")
    }

    pub(crate) fn cache_windows(&self) -> (&CacheWindow, &CacheWindow) {
        let local = self.local();
        (&local.eff_win, &local.meter_win)
    }

    pub(crate) fn detail_queued(&self) -> bool {
        !self.cells.detail.sent.borrow().is_empty()
    }

    pub(crate) fn open_priming(&self) -> bool {
        self.local().open_prime.get().is_some()
    }
}

impl Pumps {
    pub(crate) fn gif_loading(&self) -> bool {
        self.gif.gif_inflight.get().is_some()
    }
}

impl Shared {
    pub(crate) fn advance_render_epoch(&self) {
        advance_develop_epoch(&self.render.cells.det_epoch);
    }

    pub(crate) fn drop_developed_render_caches(&self) {
        drop_developed_caches(&self.thumbnails.fast.cache, &self.render.cells.detail,
            &self.render.cells.roi, &self.render.cells.l2);
    }

    pub(crate) fn reset_render_colour_presentation(&self) {
        reset_colour_presentation(&self.render.cells.roi, &self.render.cells.shown);
    }
}

// Keep the two HEIC registrations’ original closure captures.
pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    let use_nvjpeg = &shared.render.cells.use_nvjpeg;
    let nvjpeg_choice = &shared.render.cells.nvjpeg_choice;
    let async_blur = &shared.render.cells.async_blur;
    let ram_l2 = &shared.render.cells.ram_l2;
    let detail_sched = &shared.render.cells.detail_sched;
    let frost_thumb = &shared.render.cells.frost_thumb;
    let detail = &shared.render.cells.detail;
    let roi = &shared.render.cells.roi;
    let detail_dim_atomic = &shared.render.cells.detail_dim_atomic;
    let detail_cap = &shared.render.cells.detail_cap;
    let det_epoch = &shared.render.cells.det_epoch;
    let fast_budget = &shared.render.cells.fast_budget;
    let detail_budget = &shared.render.cells.detail_budget;
    let prefetch_ahead = &shared.render.cells.prefetch_ahead;
    let prefetch_behind = &shared.render.cells.prefetch_behind;
    let roi_max = &shared.render.cells.roi_max;
    let roi_ss = &shared.render.cells.roi_ss;
    let vram_target = &shared.render.cells.vram_target;
    let raw_mode = &shared.render.cells.raw_mode;
    let adapt_max = shared.render.cells.adapt_max;
    let roi_base = shared.render.cells.roi_base;
    let actual_vram = shared.render.cells.actual_vram;
    let current = &shared.photos.current;
    let meta = &shared.photos.meta;
    let rot = &shared.photos.rot;
    let fast = &shared.thumbnails.fast;
    let film = &shared.thumbnails.film;

    app.on_set_faster_raw_preview(falcon_decode::set_faster_raw_preview);
    app.on_set_faster_progressive_thumbnails(falcon_decode::set_faster_progressive_thumbnails);

    let un = use_nvjpeg.clone();
    let uc = nvjpeg_choice.clone();
    // The toggle is enabled only while the accelerator is available, so a flip is both the new
    // choice and the new runtime state (1.0.15: the choice is what gets saved).
    app.on_set_nvjpeg(move |on| {
        un.store(on, Ordering::Relaxed);
        uc.store(on, Ordering::Relaxed);
    });

    app.on_set_cmyk_os_route(|on| {
        // v1.0.0-rc TAIL (OWNER RULING, CMYK): live, per decode, never memoised — the
        // `heic_speed_priority` discipline immediately below.
        falcon_decode::set_cmyk_os_route(on);
        support::log_event(&format!(
            "cmyk jpeg decoding: {}",
            if on { "Windows (colour-managed)" } else { "Falcon (portable)" }
        ));
    });
    app.on_set_heic_speed_priority(|on| {
        support::set_heic_speed_priority(on);
        log_event(&format!(
            "heic speed priority: {} — a hardware-lane HEIC decode the browse has moved past {}",
            if on { "ON" } else { "OFF" },
            if on {
                "now STOPS between tiles and hands the video engine back to the photo on screen;                  a shot you return to re-decodes"
            } else {
                "runs to completion, which is the shipped default"
            }
        ));
    });
    // B1: dev toggle → the shared atomic the pool + upload thread both read per job (live flip).
    let ab_cb = async_blur.clone();
    app.on_set_async_blur(move |on| ab_cb.store(on, Ordering::Relaxed));
    // v0.7.7: dev toggle → the L2-gate atomic the tick reads at the deposit + hit sites. A flip to
    // OFF stops deposits/hits at once; any entries already parked linger until the next clear (they
    // just aren't served) — harmless. No worker reads this, so no cross-thread visibility to reason.
    let rl_cb = ram_l2.clone();
    // v0.9.23 (one-pool): the live flip ANDs the same platform gate as the boot seed — on macOS
    // (non-classic) the effective gate stays pinned off however the DEVELOPER toggle flips.
    app.on_set_ram_l2(move |on| rl_cb.store(on && l2_allowed(), Ordering::Relaxed));
    // v0.7.9 (§60): dev toggle → the shared flag BOTH levers read (the tick's Lever-2 gate + the
    // upload thread's Lever-1 priority). Live flip; the thread re-reads per job, the tick per landing.
    let ds_cb = detail_sched.clone();
    app.on_set_detail_sched(move |on| ds_cb.store(on, Ordering::Relaxed));
    // A3 (§61): dev toggle → the atomic the fast decode pool reads per job (live flip; the thumb
    // workers keep writing the map regardless). pool18 needs no callback — it's boot-only, persisted
    // straight off its Slint property by build_settings (like `dev_hud`), and applied on next launch.
    let ft_cb = frost_thumb.clone();
    app.on_set_frost_thumb(move |on| ft_cb.store(on, Ordering::Relaxed));

    // ── #15) retry a stuck decode: clear the sticky "permanently failed" marks for the CURRENT shot
    //    (full-res in `det_failed`, plus EXIF/WB "requested" latches) so the prefetch re-attempts it.
    //    Bounded by the explicit user tap — a transient cause (locked file, passing OOM) is recoverable,
    //    a genuinely-corrupt file simply fails again and re-shows the notice (no retry storm). ──
    {
        let cur_rt = current.clone();
        let detail = detail.clone(); // v0.8.30 (§64): det_failed latch via DetailTier
        let fast = fast.clone(); // v0.8.26 (§64): fast_failed latch via FastTier
        let meta = meta.clone(); // v0.9.4 (§66/P4a): exif/dims/wb request latches + cache + exif_built via PerShotMeta; v0.8.89: + exif_retry
        let film_rt = film.clone(); // v0.8.121 (Round-B fix F17): …and the THUMB failure latch
        let roi_rt = roi.clone(); // v0.8.187 (W3, audit M3): …and the ROI/zoom-tile failure latch
        let awz_rt = app.as_weak();
        app.on_retry_detail(move || {
            let c = *cur_rt.borrow();
            detail.failed.borrow_mut().remove(&c);
            detail.refused.borrow_mut().retain(|&(i, _), _| i != c);
            fast.memory.lock().unwrap_or_else(|e| e.into_inner()).retain(|&(_, i)| i != c);
            // F4: fast_failed is now (gen, idx)-keyed — clear this shot's mark for ANY gen (only the
            // current-gen one can be live; old-gen entries are harmless but go too).
            fast.failed.lock().unwrap_or_else(|e| e.into_inner()).retain(|&(_, i)| i != c);
            // v0.8.121 (Round-B fix F17 = audit Y14, L25): the THUMB latch too. Y48 turned this
            // latch into a permanent broken-image mark on all three thumbnail surfaces, and the one
            // affordance the app already calls "try this photo again" did not clear it — so a
            // transient AV / OneDrive lock (the cause Y48's own doc names) left a false "no picture
            // here" glyph on the strip, the dock and the Selection grid for the rest of the session.
            // Dropping the pending slot with it re-opens the request gate (`!failed && pending
            // .insert(idx)`), so the strip re-decodes on the next tick.
            film_rt.failed.lock().unwrap_or_else(|e| e.into_inner()).retain(|&(_, i)| i != c);
            film_rt.pending.borrow_mut().remove(&c);
            // ── v0.8.187 (W3, audit M3): …AND THE ROI/ZOOM LATCH, WHICH THIS AFFORDANCE PROMISED
            //    AND DID NOT DELIVER. ─────────────────────────────────────────────────────────────
            // This handler is the app's "try this photo again" tap. It already clears the FULL-RES,
            // FAST and THUMB latches for `c` — every sibling of the same shape — and left the ROI
            // one, so a transient failure on the hi-res zoom source (an AV scan, a OneDrive lock,
            // a passing OOM on an over-cap panorama) meant the zoom stayed permanently soft for
            // that photo with the one visible retry affordance unable to touch it. The app's own
            // five-latch enumeration is `step_cloud_retry`'s sweep, which has always included this
            // one; both user-facing re-arm hands now match it.
            //
            // Same `retain` shape as the two siblings above (the latch is (gen, idx)-keyed and only
            // the current-gen entry can be live; old-gen entries are harmless but go too), and
            // deliberately NOT `RoiZoom::clear_developed` — see the note in `on_set_raw`.
            roi_rt.failed.lock().unwrap_or_else(|e| e.into_inner()).retain(|&(_, i)| i != c);
            meta.exif_requested.borrow_mut().remove(&c);
            // N21) the EXIF request gate is `!exif_cache.contains_key(&c)` — a cached-EMPTY result (parse
            // failure on a locked/still-importing file) short-circuits it, so clearing only the request
            // latch never re-fires. Drop the cached-empty entry (and the dims latch) so the tap actually
            // re-parses off-thread. v0.8.89: also drop the retry record so a shot that already hit the
            // cap (its empty is now cached) gets a full fresh attempt budget on the explicit user tap.
            meta.exif_cache.borrow_mut().remove(&c);
            meta.exif_retry.borrow_mut().remove(&c);
            meta.dims_requested.borrow_mut().remove(&c);
            meta.wb_requested.borrow_mut().remove(&c);
            meta.exif_built.set(None); // force the EXIF panel to rebuild once the re-parse lands
            if let Some(a) = awz_rt.upgrade() {
                a.set_detail_failed(false); // immediate feedback; the tick re-asserts if it fails again
            }
            log_event(&format!("retry: cleared failed/decode latches for #{c} (user requested)"));
        });
    }

    // adaptive hi-res toggle: set the full-res decode cap (8192 on, manual limit off) and
    // drop the detail cache + region overlay so the current shot reloads under the new policy.
    let ddim_roi = detail_dim_atomic.clone();
    let detcap_roi = detail_cap.clone();
    let detail_roi = detail.clone(); // v0.8.30 (§64): developed set via DetailTier::clear_developed
    let detep_roi = det_epoch.clone();
    let roi_hires = roi.clone(); // v0.8.31 (§64): ROI developed set (tiles via clear_developed) + overlay
    let awz = app.as_weak();
    app.on_set_roi_hi_res(move |on| {
        if let Some(a) = awz.upgrade() {
            let dim =
                if on { detcap_roi.get() } else { (a.get_res_limit() as u32).clamp(RES_LIMIT_MIN, RES_LIMIT_MAX) };
            ddim_roi.store(dim, Ordering::Relaxed);
            // v0.8.172 (G3): the full-res target moved, so the one-decode arm's SIZE gate may have
            // just opened or closed. Re-stated from the ONE producer (never a second, shorter
            // sentence that could drift), because this is one of the three controls the dev-box A/B
            // is performed with and a campaign must be able to read the arm's status after the move
            // rather than infer it from the boot line taken before it.
            log_event(&support::heic_one_decode_line(
                support::heic_one_decode(), dim, adapt_max,
            ));
            a.set_region_active(false);
        }
        *roi_hires.region.borrow_mut() = None; // v0.8.31 (§64): overlay descriptor (lockstep with tiles)
        roi_hires.clear_developed(); // v0.8.31 (§64): ROI {tiles} — was `tiles_roi.borrow_mut().clear()`
        detep_roi.fetch_add(1, Ordering::Release); // H7: bump AFTER the ddim.store above (accept-by-stamp ⇒ Release); rejects in-flight details decoded at the old cap
        detail_roi.clear_developed(); // v0.8.30 (§64): {cache, order, failed} — was 3 scattered .clear()s
    });

    // manual resolution limit (ROI off): clamp + echo; reload detail if it's the active policy.
    let ddim_rl = detail_dim_atomic.clone();
    // A smaller JPEG stop may fit. Reset the old result on an actual change.
    let detail_rl = detail.clone();
    let detep_rl = det_epoch.clone();
    let roi_rlim = roi.clone(); // v0.8.31 (§64): ROI developed set (tiles via clear_developed) + overlay
    let awz = app.as_weak();
    app.on_set_res_limit(move |v| {
        let rl = (v.round() as u32).clamp(RES_LIMIT_MIN, RES_LIMIT_MAX);
        if let Some(a) = awz.upgrade() {
            a.set_res_limit(rl as i32);
            a.set_res_limit_text(slint::format!("{rl}"));
            if !a.get_roi_hi_res() {
                ddim_rl.store(rl, Ordering::Relaxed);
                // v0.8.172 (G3): the same re-statement as the hi-res toggle's — this is the OTHER
                // control that moves the number the arm's size gate reads.
                log_event(&support::heic_one_decode_line(
                    support::heic_one_decode(), rl, adapt_max,
                ));
                detep_rl.fetch_add(1, Ordering::Release); // H7: bump AFTER the ddim.store (accept-by-stamp ⇒ Release)
                // v0.8.187 (W4): {cache, order, failed} — the whole developed set, via the ONE
                // definition of it, exactly like the hi-res toggle and the sim-VRAM control. See
                // the clone-site note for the scaled-stop scenario this un-wedges.
                detail_rl.clear_developed();
                *roi_rlim.region.borrow_mut() = None; // v0.8.31 (§64): overlay descriptor (lockstep with tiles)
                roi_rlim.clear_developed(); // v0.8.31 (§64): ROI {tiles} — was `tiles_rl.borrow_mut().clear()`
            }
        }
    });

    // dev-only: simulate a card with `gb` of VRAM (0 = the real card) by re-sizing the
    // texture budgets + prefetch window live, so the low-VRAM path can be tested here.
    let fb_sv = fast_budget.clone();
    let db_sv = detail_budget.clone();
    let pa_sv = prefetch_ahead.clone();
    let pb_sv = prefetch_behind.clone();
    let detcap_sv = detail_cap.clone();
    let roimax_sv = roi_max.clone();
    let roiss_sv = roi_ss.clone();
    let ddim_sv = detail_dim_atomic.clone();
    let detep_sv = det_epoch.clone();
    let fast_sv = fast.clone(); // v0.8.26 (§64): fast VRAM cache via FastTier
    let detail_sv = detail.clone(); // v0.8.30 (§64): detail developed set via DetailTier
    let roi_sim = roi.clone(); // v0.8.31 (§64): ROI developed set (tiles via clear_developed) + overlay
    let target_sv = vram_target.clone();
    let awz = app.as_weak();
    app.on_set_sim_vram(move |gb| {
        let vram = if gb <= 0 { actual_vram } else { gb as u64 * 1_000_000_000 };
        let t = budgets_for_vram(vram, roi_base);
        fb_sv.set(t.fast);
        db_sv.set(t.detail);
        pa_sv.set(t.ahead);
        pb_sv.set(t.behind);
        detcap_sv.set(t.detail_cap);
        roimax_sv.set(t.roi_max);
        roiss_sv.set(t.ss);
        target_sv.set(t); // the recovery now climbs back to THIS (simulated) tier, not the startup one

        // re-derive the detail decode cap (when ROI on) + reject in-flight decodes at the old cap
        if let Some(a) = awz.upgrade() {
            if a.get_roi_hi_res() {
                ddim_sv.store(t.detail_cap, Ordering::Relaxed);
                // v0.8.172 (G3): and this is the control the dev box's A/B is actually GATED on —
                // §4's own note says so. Simulate VRAM is how a capable card's 8192 full-res target
                // is brought inside the fast tier's ceiling so the arm can engage at all, so the run
                // that performs that move is precisely the run that must not be reading a boot line
                // taken before it.
                log_event(&support::heic_one_decode_line(
                    support::heic_one_decode(), t.detail_cap, adapt_max,
                ));
            }
            a.set_region_active(false);
        }
        detep_sv.fetch_add(1, Ordering::Release); // H7: bump AFTER the ddim.store above (accept-by-stamp ⇒ Release)
        // drop the texture caches so the new budget + cap take effect immediately
        fast_sv.cache.borrow_mut().clear();
        detail_sv.clear_developed(); // v0.8.30 (§64): {cache, order, failed} — was 3 scattered .clear()s
        *roi_sim.region.borrow_mut() = None; // v0.8.31 (§64): overlay descriptor (lockstep with tiles)
        roi_sim.clear_developed(); // v0.8.31 (§64): ROI {tiles} — was `tiles_sv.borrow_mut().clear()`
        log_event(&format!(
            "SIM VRAM {} MB → fast {} / detail {} MB; prefetch {}+{}; detail_cap {} roi_max {} ss {}",
            vram / 1_000_000,
            t.fast / 1_000_000,
            t.detail / 1_000_000,
            t.ahead,
            t.behind,
            t.detail_cap,
            t.roi_max,
            t.ss,
        ));
    });

    // ── RAW develop toggle: re-decode the on-stop frame in the new mode ──
    let raw_s = raw_mode.clone();
    let rot_raw = rot.clone(); // v0.8.183 (W8): the display-base mirror moves with the mode
    let detail_s = detail.clone(); // v0.8.30 (§64): detail developed set via DetailTier
    let det_ep_s = det_epoch.clone();
    let roi_raw = roi.clone(); // v0.8.31 (§64): ROI developed set (tiles via clear_developed) + overlay
    let meta_raw = meta.clone(); // fix round 2 (CS-13): the white-balance latches
    let awz_raw = app.as_weak();
    app.on_set_raw(move |on| {
        let Some(app)=awz_raw.upgrade() else {return;};
        if !view::accept_raw_mode(&app,on,&raw_s,&rot_raw,&det_ep_s) {return;}
        // Fix round 2 (`CS-13`): in RAW mode the view reads the RAW, so a white-balance reading that
        // Preview skipped because the RAW was only in the cloud may be asked for now.
        if on {
            photo_details::rearm_wb_for_raw_mode(&meta_raw.wb_requested, &meta_raw.wb_cache);
        }
        // {cache, order, failed}: `failed` IS cleared here — a shot that failed as JPG may develop fine
        // as RAW (& vice-versa) — so this is a true clear_developed(), unlike the res-limit handler.
        detail_s.clear_developed(); // v0.8.30 (§64): was 3 scattered .clear()s
        // Drop the hi-res zoom tiles + overlay too (#1): they were cropped from the OLD mode's source
        // (e.g. the JPG), so without this a zoomed-in view would keep showing the wrong source until
        // the next re-request. Clearing forces step_roi to re-decode under the new mode.
        roi_raw.clear_developed(); // v0.8.31 (§64): ROI {tiles} — was `tiles_raw.borrow_mut().clear()`
        roi_raw.region.borrow_mut().take(); // overlay descriptor (lockstep with tiles)
        // ── v0.8.187 (W3, audit M3): AND THE ROI FAILURE LATCH, FOR THE REASON THE LINE ABOVE
        //    ALREADY GIVES ABOUT `detail.failed`. ─────────────────────────────────────────────────
        // `clear_developed()` five lines up is a TRUE clear here because "a shot that failed as JPG
        // may develop fine as RAW (& vice-versa)" — a mode flip changes the DECODE PATH, so a
        // failure recorded under the old path is not evidence about the new one. That argument is
        // about the source, not about the tier, and the ROI tier reads the same sources: a
        // (gen, idx) entry in `roi.failed` stops the zoom tiles being requested for the folder's
        // life, so one transient RAW-side failure meant no hi-res zoom on that photo even after the
        // user flipped back to JPG. Only a folder swap cleared it.
        //
        // NOT FOLDED INTO `RoiZoom::clear_developed` (the fix-shape trap the skeptic pair named,
        // and the reason this is a CALL-SITE clear): `drop_developed_caches` routes through that
        // method, so folding `failed` in would make every gamut/ICC switch drop a folder-scoped
        // latch — which `roi.rs`'s `clear_developed_clears_only_the_tiles` row deliberately pins,
        // and which must stay green.
        roi_raw.failed.lock().unwrap_or_else(|e| e.into_inner()).clear();
        // ── v0.8.185 (B3): WHY NO `shown` RESET AND NO `blur_key` INVALIDATION HERE ──────────────
        // The output-gamut handler does both, and this one deliberately does neither.
        //   • `shown`: the epoch bump three lines above IS the reset now. The present record carries
        //     `det_epoch` (v0.8.185 B1), so `step_display`'s gate sees this flip structurally — for
        //     THIS handler and for every future one — instead of each handler remembering to null a
        //     record it has no other reason to know about. That is the fix for the owner's report:
        //     under the §43 zoomed hold the key `(c, true)` and the dims were both unchanged across
        //     a JPG↔RAW flip, so nothing presented and the old develop stayed on the stage.
        //   • `blur_key`: VERIFIED unnecessary, not overlooked. The frosted backdrop is composed
        //     from `backdrop_mip_src` — the FAST tier's 160 px frost mip, falling back to the thumb
        //     tier's — and neither tier reads `raw_mode`: both decode the finished file (`shot.jpg`)
        //     through `Lane::Fast` / `Lane::Thumb`. A mode flip changes no mip byte and clears no
        //     fast entry (this handler drops the DETAIL and ROI stores only, so `have_pack` holds
        //     too), leaving nothing in `BlurKey` to move. Should the develop's dims differ from the
        //     finished file's, the B1 re-present rewrites `img-aspect` and the key's `img` rect
        //     rebuilds it anyway. Contrast the two handlers that DO invalidate: `rotate_invalidate`
        //     (the mips are cached unrotated and composed rotated — a 180° turn keeps dims, so the
        //     key alone would never fire) and the gamut chokepoint (the composite is colour-managed;
        //     `cm` is in the key and the fast cache is emptied under it).
        if let Some(a) = awz_raw.upgrade() {
            a.set_region_active(false);
            a.set_region_a_active(false);
            a.set_region_b_active(false);
        }
    });

    {
        // ── v0.8.169 (item 7, OWNER RULING): THE HEIC LANE CAP'S TWO DOORS. ─────────────────────
        // The seg's stop picks (`4` / `Uncapped`) and the typed Custom slot land here; both write
        // the ONE atomic through `support::set_heic_lane_cap`, refresh the note beside the control,
        // and say so in the log — a dev lever the owner is going to A/B has to leave a line, or the
        // run's own log cannot answer which arm it was (the `heic hw:` boot line only knows the
        // value at boot).
        //
        // LIVE, and the claim is grounded rather than hoped: the tick's per-pass `lane_cap` read
        // (`support::heic_lane_cap()`, beside the settings throttle) re-asks the atomic every tick,
        // so the next admission decision after this store already uses the new number. Nothing
        // needs a restart and nothing latches (L43).
        //
        // Persistence rides the ~1 s periodic save through `build_settings`, exactly as the cone
        // and linger tuners above do.
        let awz = app.as_weak();
        let apply = move |a: &MainWindow, want: usize| {
            let before = support::heic_lane_cap();
            let live = support::set_heic_lane_cap(want);
            a.set_heic_lane_cap(live as i32);
            // v0.8.172 (G10): THE WITNESS, written at the ONE door both the seg and the typed slot
            // pass through. From here on this install's stored number is a CHOICE, so a stored `0`
            // means Uncapped and survives every later launch instead of migrating to the default.
            a.set_heic_lane_cap_set(true);
            a.set_heic_lane_cap_note(
                support::lane_cap_note(support::heic_lane_cap_env(), live).into(),
            );
            let now = support::heic_lane_cap();
            log_event(&format!(
                "heic lane cap: setting -> {} ({}); effective {:?} (was {:?}){}",
                live,
                if live == 0 { "uncapped" } else { "capped" },
                now,
                before,
                if support::heic_lane_cap_env().is_some() {
                    " — INERT this run: FALCON_HEIC_LANE_CAP is set and wins"
                } else {
                    ""
                }
            ));
        };
        let apply_seg = apply;
        let awz_seg = awz.clone();
        app.on_set_heic_lane_cap(move |n| {
            if let Some(a) = awz_seg.upgrade() {
                apply_seg(&a, n.max(0) as usize);
            }
        });
        app.on_set_heic_lane_cap_custom(move |t| {
            // Parse-rejecting like the cone/linger setters: garbage or blank leaves the value
            // untouched. Clamped to 1..=LANE_CAP_UI_MAX — 0 is not expressible here because 0
            // already means UNCAPPED, which is the seg's own stop, and a cap wider than the decode
            // pool is arithmetically inert (`admission_cap` mins against the costly cap).
            if let (Ok(v), Some(a)) = (t.trim().parse::<f32>(), awz.upgrade()) {
                if v.is_finite() {
                    let n = (v.round() as i64).clamp(1, support::LANE_CAP_UI_MAX as i64) as usize;
                    apply(&a, n);
                }
            }
        });
    }
    {
        // v0.8.43: the DEVELOPER GPU-backend pick (the Auto | Vulkan | DX12 Seg). The backend is bound ONCE
        // at boot, so a change only takes effect on the NEXT launch (the card caption says so). Persistence
        // rides the ~1 s periodic save (build_settings reads the Seg index → gpu_backend_override). The one
        // side effect that must happen in Rust is on Auto: CLEAR the live GPU memo so the next boot re-tunes
        // (Vulkan/DX12 just leave the memo dormant under the pin). The Seg has already set gpu-backend-sel.
        let awz = app.as_weak();
        app.on_set_gpu_backend_override(move |sel| {
            if sel == 0 {
                set_gpu_memo(GpuMemo::default()); // Auto = total reset → next boot auto-tunes
                if let Some(a) = awz.upgrade() {
                    a.set_gpu_timings("".into());
                    a.set_gpu_cur_backend("".into());
                    a.set_gpu_cur_adapter("".into());
                }
                log_event("gpu: DEVELOPER backend override → Auto — cleared memo + pin; next launch re-tunes");
            } else {
                log_event(&format!(
                    "gpu: DEVELOPER backend override → {} (pinned; takes effect next launch)",
                    if sel == 1 { "Vulkan" } else { "DX12" }
                ));
            }
        });
    }
}

// Keep the original frame calls and their borrowed arguments together.
fn drain_source_dims(frame: &Frame<'_>, gen_now: u64, pumps: &'_ Pumps) {
        let roi_t = &frame.shared.render.cells.roi;
        let dims_res_rx = &pumps.dims_res_rx;

        drain_dims(dims_res_rx, gen_now, roi_t);
}

// Keep the original frame calls and their borrowed arguments together.
fn prepare(frame: &Frame<'_>, view: window_state::View<'_>) {
        let c = view.current;
        let len = view.len;
        let roi_t = &frame.shared.render.cells.roi;
        let det_awaited_t = &frame.shared.render.cells.det_awaited;
        let fast_t = &frame.shared.thumbnails.fast;
        let compare_t = &frame.shared.comparison.compare;
        let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
        let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;

        // `step_bookkeeping` just cleared the tiles, as it does on any new `last_seen`: a kept view's
        // tiles come back here.
        roi_t.tiles.borrow_mut().append(&mut roi_t.kept_tiles.borrow_mut());
        // 2026-10-25 (round 3 step a): the photos the user asked for, published to the decode workers
        // as soon as the current photo is known and before any step dispatches work. A running job
        // that just became one of them is raised to normal priority here. `det_awaited_t` is written
        // further down, so this reads last tick's, one tick stale like every other reader of it.
        let explicit = support::ExplicitSet::new(c, compare_t.get(), cmp_a_idx_t.get(),
            cmp_b_idx_t.get(), len, fast_t.hover_pin.get(), det_awaited_t.load(Ordering::Relaxed));
        work_room::selection(explicit);
        if prep_priority::PREP.enabled() { prep_priority::PREP.publish(explicit); }
}

// Keep the original frame calls and their borrowed arguments together.
pub(crate) fn background(
    frame: &Frame<'_>,
    c: usize, len: usize,
    now: Instant,
    mode_eff: &'_ support::ModeInEffect,
    custom_now: &'_ support::CustomLimits,
    stage_release_now: &'_ dyn Fn(),
    user_input_at: &'_ Cell<Option<Instant>>,
) -> (bool, bool) {
        let local = frame.shared.render.local();
        let gpu_memory = &local.gpu_memory;
        let background_t = &local.background_t;
        let bg_forced = local.bg_forced;
        let bg_enabled = local.bg_enabled;
        let bg_released = &local.bg_released;
        let bg_mem_started = local.bg_mem_started;
        let bg_mem_log_at = &local.bg_mem_log_at;
        let alloc_sampled_at = &local.alloc_sampled_at;
        let detail_t = &frame.shared.render.cells.detail;
        let stage_release_t = &frame.shared.render.cells.stage_release; // stages 4, 5
        let stage_resident_t = &frame.shared.render.cells.stage_resident;
        let stage_kept_t = &frame.shared.render.cells.stage_kept;
        let app = frame.app;
        let gpu_t = &frame.shared.render.cells.gpu_store;
        let fast_t = &frame.shared.thumbnails.fast;

        // 2026-10-25 (graphics-memory sharing, round 1): THE BACKGROUND RELEASE'S ONE EVALUATION PER
        // TICK, above its first consumer (the full-detail fill just below). The fast holds, the
        // publish gate and the release step further down all read `bg_hold` from here.
        let bg_cache_bytes = background_memory::cache_bytes(fast_t, detail_t);
        let roll_bytes = frame.shared.library.roll.borrow().parked_bytes();
        // The away allowance covers both expendable allocations. A mounted
        // Library keeps its visible pages and only the hidden photos count.
        let releasable = bg_cache_bytes + if app.get_library_mounted() { 0 } else { roll_bytes.0 };
        let bg_measured = gpu_memory.latest(now);
        // Round 2a: the policy of the mode in effect, with the user's wait, read every tick.
        let bg_policy = background_memory::Policy::for_mode(
            mode_eff.mode,
            custom_now,
            bg_forced,
            (app.get_bg_wait_s().max(0) as u32).clamp(support::BG_WAIT_MIN_S, support::BG_WAIT_MAX_S),
        );
        // Stage 5: what is already on its way out (textures handed to the upload thread and not yet let go,
        // and its kept source textures, which the hold gives back) is not "Falcon's other use" of the card.
        let bg_leaving = support::retired_bytes() + stage_kept_t.load(Ordering::Relaxed);
        let bg_final = background_memory::final_cache_target(bg_policy.target, bg_measured, releasable + bg_leaving);
        let active = background_memory::falcon_is_active();
        let minimised = app.window().is_minimized();
        let bg_obs = background_memory::observe(
            active,
            user_input_at.get().map(|at| now.saturating_duration_since(at)),
            minimised,
        );
        let bg_change = if bg_enabled {
            background_t.borrow_mut().step(now, bg_obs, &bg_policy, releasable, bg_final)
        } else {
            None
        };
        if let Some(change) = bg_change {
            // Stage 5: a line that says memory was released is written when it HAS been. The release's
            // start (the staging pool and kept source textures go) and its target (the last evicted
            // textures go) ask the upload thread and wait for its answer, bounded; Falcon is not in
            // front at either moment.
            if matches!(change, background_memory::Change::ReleaseStarted { .. } | background_memory::Change::Reduced) {
                stage_release_now();
            }
            background_memory::log_change(change, &bg_policy, &background_t.borrow(), bg_released,
                bg_cache_bytes, bg_measured);
        }
        // Round 2c, the Mac rule: memory pressure or swapping during a release that keeps a share
        // (Turbo's, Custom's) drops it to the requested photos at once, until Falcon is back in
        // front. Asked on every held tick, the release's first included; never on Windows.
        let bg_guard = if bg_enabled {
            background_t.borrow_mut().guard(background_memory::mac_guard_trips(cfg!(target_os = "macos"), bg_measured))
        } else {
            None
        };
        if let Some(change) = bg_guard {
            stage_release_now(); // stage 5: as above, the guard releases at once
            background_memory::log_change(change, &bg_policy, &background_t.borrow(), bg_released,
                bg_cache_bytes, bg_measured);
        }
        if bg_enabled {
            release_parked_view(frame, now, c, len, mode_eff.mode, bg_policy, bg_measured,
                bg_cache_bytes, roll_bytes, stage_release_now);
        }
        let bg_hold = background_t.borrow().holds();
        // Stage 4: while memory is held back in the background, the upload thread gives its staging pool
        // and kept source textures back too (`support::StageLink::tend`).
        if bg_hold {
            stage_release_t.store(true, Ordering::Relaxed);
        }
        // 18 November 2026 (the out-of-memory hunt): the allocator sampled every 5 s while Diagnostic logging is on
        // (Windows), timed, for the `memory:` line and the out-of-memory line.
        oom_watch::sample_allocator(gpu_t.borrow().as_ref().map(|g| &g.0), now, alloc_sampled_at, support::diagnostic_logging_enabled());
        background_memory::log_memory(now, bg_mem_started, bg_mem_log_at, background_t.borrow().phase(), bg_cache_bytes,
            fast_t.cache.borrow().len(), detail_t.cache.borrow().len(), stage_resident_t.load(Ordering::Relaxed),
            support::retired_bytes(), bg_measured, || gpu_memory.last_any());
        (bg_hold, active == Some(true) && !minimised)
}

// Keep the original frame calls and their borrowed arguments together.
/// The simulated/real tier and the rendering adapter's latest OS allowance
/// both constrain the room available for the next graphics allocation.
fn available_graphics(cells: &Cells, sample: Option<gpu_memory::Sample>, integrated: bool, used: u64) -> u64 {
    let t = cells.vram_target.get();
    background_memory::headroom(sample, integrated).unwrap_or(u64::MAX)
        .min(t.usable.max(t.fast + t.detail).saturating_sub(used))
}

fn requested_photos(shared: &window_state::WindowState, current: usize, len: usize) -> support::ExplicitSet {
    let cmp = &shared.comparison;
    support::ExplicitSet::new(current, cmp.compare.get(), cmp.cmp_a_idx.get(), cmp.cmp_b_idx.get(), len,
        shared.thumbnails.fast.hover_pin.get(), shared.render.cells.det_awaited.load(Ordering::Relaxed))
}

fn trim_parked_photo_ram(l2: &mut L2Store, target: usize, distance: &dyn Fn(usize) -> usize,
    explicit: &support::ExplicitSet, (current, len, direction): (usize, usize, i32)) {
    // The nearest positions of the ordinary unzoomed detail window, in the
    // same browsing direction and Review pin order as detail preparation.
    let order = review_pin::current();
    let direction = i64::from(direction);
    let near: [_; DETAIL_AHEAD + DETAIL_BEHIND] = std::array::from_fn(|at| {
        let step = if at < DETAIL_AHEAD { (at + 1) as i64 } else { -((at - DETAIL_AHEAD + 1) as i64) };
        review_pin::next_photo(len, current, direction * step, order.list()).to
    });
    l2.trim_parked(target, distance, &|i| explicit.holds(i) || near.contains(&i));
}

/// Apply both causes before OOM recovery and before either view asks for
/// another upload. Only one allowance is applied to each hidden store.
fn release_parked_view(frame: &Frame<'_>, now: Instant, c: usize, len: usize, mode: u8,
    policy: background_memory::Policy, measured: Option<gpu_memory::Sample>, photo_bytes: u64,
    roll_bytes: (u64, usize), release_staging: &dyn Fn()) {
    use background_memory::ParkedSample;
    let local = frame.shared.render.local();
    let cells = &frame.shared.render.cells;
    let fast = &frame.shared.thumbnails.fast;
    let app = frame.app;
    let library = app.get_library_mounted();
    let roll = &frame.shared.library.roll;
    let gpu = cells.gpu_store.borrow();
    let integrated = gpu.as_ref().is_some_and(|g| *local.integrated.get_or_init(||
        matches!(g.0.adapter_info().device_type, wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::Cpu)));
    let (ram_bytes, ram_room) = {
        let l2 = cells.l2.borrow();
        (l2.bytes(), l2.thumbnail_room())
    };
    let target = cells.vram_target.get();
    let used = photo_bytes.saturating_add(roll_bytes.0);
    let free = available_graphics(cells, measured, integrated, used);
    let size = app.window().size();
    let next = if library {
        u64::from(size.width) * u64::from(size.height) * 4 + roll.borrow().rebuild_bytes()
    } else {
        let cap = u64::from(cells.detail_dim_atomic.load(Ordering::Relaxed));
        let dims = if cells.raw_mode.load(Ordering::Relaxed) {
            cells.roi.raw_src.borrow().get(&c).copied()
        } else { cells.roi.src.borrow().get(&c).copied() };
        match dims {
            Some((w, h)) if w > 0 && h > 0 => {
                let scale = (cap as f64 / f64::from(w.max(h))).min(1.0);
                (f64::from(w) * scale).ceil() as u64 * (f64::from(h) * scale).ceil() as u64 * 4
            }
            _ => u64::from(cells.detail_cap.get()).min(cap).pow(2) * 4,
        }
    }.max(1);
    let oom = cells.vram_oom.swap(false, Ordering::Relaxed);
    let emergency = oom || free < next || background_memory::shared_pool_tight(measured);
    let reserve = next.saturating_mul(4);
    let pressure = 1.0 - free.min(reserve) as f64 / reserve as f64;
    let position = if library {
        roll.borrow().scroll_travel()
    } else { frame.shared.navigation.nav_count.get() as f64 };
    let mut controller = local.background_t.borrow_mut();
    let hidden = controller.step_view(now, mode, policy, ParkedSample {
        library_shown: library, position, graphics: if library { photo_bytes } else { roll_bytes.0 },
        ram: if library { ram_bytes } else { roll_bytes.1 }, ram_room,
        usable_vram: target.usable, integrated: cfg!(windows) && integrated, pressure, exhausted: emergency,
    });
    let away = controller.allowed_bytes(now);
    let mut remaining_pages = if library { 0 } else { roll_bytes.0 };
    let mut reclaimed = 0;
    if !library {
        let page_cap = hidden.graphics.into_iter().chain(away.map(|n| n.saturating_sub(photo_bytes))).min().unwrap_or(u64::MAX);
        let ram_cap = if away.is_some() { 0 } else { hidden.ram.unwrap_or(usize::MAX) };
        if let Some((device, queue)) = gpu.as_ref().filter(|_| roll_bytes.0 > page_cap || roll_bytes.1 > ram_cap) {
            let cmp = &frame.shared.comparison;
            let mut indices = vec![];
            if cmp.compare.get() { indices.extend([cmp.cmp_a_idx.get(), cmp.cmp_b_idx.get()]); }
            indices.extend(fast.hover_pin.get());
            indices.extend(usize::try_from(cells.det_awaited.load(Ordering::Relaxed)).ok());
            let requested: Vec<_> = {
                let list = frame.shared.photos.shots.lock().unwrap_or_else(|e| e.into_inner());
                indices.into_iter().filter(|&i| i != c && i < len).filter_map(|i|
                    roll_stand::shown(library_open::library_installed(), list.index().id_at(i), list.get(i))).collect()
            };
            let mut roll = roll.borrow_mut();
            roll.release_parked(app, device, queue, page_cap, ram_cap, free.saturating_sub(next), &requested);
            remaining_pages = roll.parked_bytes().0;
            reclaimed = roll_bytes.0.saturating_sub(remaining_pages);
        }
    }
    let photo_limit = controller.photo_allowed(now, remaining_pages);
    let explicit = requested_photos(frame.shared, c, len);
    let trim_graphics = photo_limit.filter(|n| photo_bytes > *n);
    let trim_ram = hidden.ram.filter(|n| library && ram_bytes > *n);
    let place = (library && (trim_graphics.is_some() || trim_ram.is_some()))
        .then(|| roll.borrow().visible_place(app)).flatten();
    let list = place.as_ref().map(|_| frame.shared.photos.shots.lock().unwrap_or_else(|e| e.into_inner()).snapshot());
    let distance = |i: usize| {
        if let (Some(place), Some((shots, index))) = (&place, &list) {
            let rank = index.folder_at(i).zip(shots.get(i)).and_then(|(owner, shot)|
                roll.borrow().cache_rank(place, owner, shot));
            return rank.map_or_else(|| place.snapshot.order.photos.len().saturating_add(i.abs_diff(c)),
                |rank| rank.abs_diff(place.rank));
        }
        i.abs_diff(c)
    };
    if let Some(allowed) = trim_graphics {
        let r = background_memory::release_to(allowed, &distance, &explicit, fast, &cells.detail,
            &frame.shared.thumbnails.fast_gen);
        if away.is_some() {
            let mut sum = local.bg_released.get();
            sum.bytes += r.bytes;
            sum.previews += r.previews;
            sum.full += r.full;
            local.bg_released.set(sum);
        }
        if library { reclaimed = r.bytes; }
    }
    if let Some(bytes) = trim_ram {
        trim_parked_photo_ram(&mut cells.l2.borrow_mut(), bytes, &distance, &explicit,
            (c, len, frame.shared.navigation.nav_dir.get()));
    }
    if oom {
        if reclaimed > 0 {
            // Retry with the parked allocations returned first. Another refusal
            // without expendable parked bytes runs the existing recovery ladder.
            cells.last_oom.set(now);
            release_staging();
        } else {
            cells.vram_oom.store(true, Ordering::Relaxed);
        }
    }
}

pub(crate) fn hidden_photo_hold(frame: &Frame<'_>) -> bool {
    frame.app.get_library_mounted() && frame.shared.render.local().background_t.borrow().view_releasing()
}

fn stopped_photo(frame: &Frame<'_>, now: Instant) -> bool {
    zoom_source::settled(now.saturating_duration_since(*frame.shared.navigation.last_motion.borrow()),
        frame.shared.render.local().background_t.borrow().since_return(now))
}

pub(crate) fn zoom_preparation_room(ram: &L2Store) -> usize {
    zoom_source::memory_room(ram.sampled_free_ram, ram.work_ahead_ram_floor())
}

pub(crate) fn zoom_preparation_gate(mode_allowed: bool, view_active: bool, ready: bool,
    pressure: bool, accelerated: bool) -> (Option<&'static str>, bool) {
    let hold = if !mode_allowed { Some("mode or power changed") }
        else if !view_active { Some("view inactive") }
        else if pressure { Some("memory pressure") }
        else if accelerated { Some("accelerated decoder") }
        else { None };
    (hold, ready && hold.is_none())
}

pub(crate) fn prepare_zoom(frame: &Frame<'_>, view: window_state::View<'_>, now: Instant,
    mode: u8, off_battery: bool, foreground: bool, pressure: bool, browsing: bool) {
    let app = frame.app;
    let cells = &frame.shared.render.cells;
    let nav = &frame.shared.navigation;
    let cmp = &frame.shared.comparison;
    let focus_b = app.get_cmp_focus() == 1;
    let compare = cmp.compare.get();
    let idx = if compare && view.len > 0 {
        comparison::compare_cull_target(app.get_cmp_focus(), cmp.cmp_a_idx.get().min(view.len - 1),
            cmp.cmp_b_idx.get().min(view.len - 1))
    } else { view.current };
    let shot = view.shots.get(idx);
    let raw = cells.raw_mode.load(Ordering::Relaxed);
    let dst = Gamut::from_i32(frame.shared.display_colour.output_gamut.load(Ordering::Relaxed) as i32);
    let sources = &cells.roi.sources;
    let key = shot.map(|s| sources.key(idx, view.generation, raw && s.has_raw, dst, falcon_color::custom_profile_gen()));
    let ready = if compare {
        let half = if focus_b { cmp.cmp_half_b.get() } else { cmp.cmp_half_a.get() };
        half.gen == view.generation && half.idx == idx as i64 && half.detail && !half.raw_mode && half.w > 0 && half.h > 0
    } else {
        app.get_photo_ready() && app.get_detail_live() && !cells.shown_standin.get() && *cells.shown.borrow() == Some((idx, true, cells.det_epoch.load(Ordering::Relaxed)))
    };
    let (hold, can_start) = zoom_preparation_gate(zoom_source::mode_allows(mode, off_battery),
        foreground && app.get_photo_view_shown() && app.get_roi_hi_res(), ready, pressure,
        cells.use_nvjpeg.load(Ordering::Relaxed) && sources.accelerated.load(Ordering::Relaxed));
    let other = if compare && view.len > 0 {
        let other_idx = (if focus_b { cmp.cmp_a_idx.get() } else { cmp.cmp_b_idx.get() }).min(view.len - 1);
        let dims = cells.roi.tile_dimensions(other_idx, view.shots.get(other_idx), raw);
        dims.filter(|&(w,h)| other_idx != idx && w.max(h) > cells.detail_cap.get()).map(|size| {
            let other_key = sources.key(other_idx, view.generation, raw && view.shots[other_idx].has_raw,
                dst, falcon_color::custom_profile_gen());
            (other_key, zoom_source::rgb_bytes(size))
        })
    } else { None };
    sources.ram_floor.store(cells.l2.borrow().work_ahead_ram_floor(), Ordering::Relaxed);
    let room = zoom_preparation_room(&cells.l2.borrow());
    sources.focus(key.clone(), requested_photos(frame.shared, view.current, view.len), hold, mode, room, other);
    let (Some(key), Some(shot)) = (key, shot) else { return };
    if !can_start || !shot.has_jpg || !shot.is_jpeg_source() || (raw && shot.has_raw)
        || app.get_inspection_blocked() || app.get_opening_photo() || cells.roi_busy.load(Ordering::Relaxed)
        || browsing || *nav.held_dir.borrow() != 0 || app.get_sel_dragging() || tile_rows::pointer_held()
        || idx != *nav.last_seen.borrow() || !stopped_photo(frame, now)
        || now.saturating_duration_since(*cells.roi_settle.borrow()) < Duration::from_millis(ROI_SETTLE_MS) {
        return;
    }
    let since_input = thumb_width::GESTURES.since(now).min(now.saturating_duration_since(nav.last_input.get()));
    if !folder_grid::photo_view_settled(*nav.scrubbing.borrow(), frame.shared.filmstrip.film_dragging.get(), since_input) {
        return;
    }
    if let Some(dims) = cells.roi.src.borrow().get(&idx).copied().filter(|&(w,h)| w.max(h) > cells.detail_cap.get()) {
        sources.prepare(key, shot, dims, cells.l2.borrow().work_ahead_ram_floor());
    }
}

pub(crate) fn detail_window(
    frame: &Frame<'_>,
    now: Instant,
    limits: support::EfficiencyLimits,
    bg_hold: bool,
) -> (bool, usize, usize, usize, u64, usize, usize) {
        let detail_budget_t = &frame.shared.render.cells.detail_budget;
        let detail_cap_t = &frame.shared.render.cells.detail_cap;
        let detail_t = &frame.shared.render.cells.detail;
        let detail_ahead_atomic_t = &frame.shared.render.cells.detail_ahead_atomic; // zoomed detail-window (v0.3.51)
        let app = frame.app;
        let scr_t = &frame.shared.navigation.scrubbing;
        let compare_t = &frame.shared.comparison.compare;
        let film_dragging_t = &frame.shared.filmstrip.film_dragging;

        // v0.3.51 ZOOMED DETAIL-WINDOW (PLAN §39.0): while zoomed in single view, widen the
        // full-res window to what the VRAM detail budget actually HOLDS, so stepping through a
        // burst at zoom runs on pre-decoded sharp frames (§38.2: the serial nvJPEG refill
        // sustains ~14 f/s — far above judge-and-step pace, so the bank stays full). The frame
        // estimate adapts to the folder (average of the cached frames; the decode-cap 3:2 frame
        // before anything is cached). Unzoomed keeps today's DETAIL_AHEAD/BEHIND; a VRAM-OOM
        // recovery halves the budget and the window follows it next tick (self-healing).
        let zoomed = !compare_t.get() && app.get_zoom() > 1.001;
        let est_frame = {
            let d = detail_t.cache.borrow();
            if d.is_empty() {
                let cap = detail_cap_t.get() as u64;
                cap * (cap * 2 / 3) * 4 // 3:2 frame at the decode cap (≈179 MB at 8192)
            } else {
                d.values().map(|(_, w, h)| *w as u64 * *h as u64 * 4).sum::<u64>()
                    / d.len() as u64
            }
        };
        let capacity = zoomed_detail_ahead(detail_budget_t.get(), est_frame);
        // E3: idle-deepen — settled a while, unzoomed, no active gesture → widen to the budget
        // capacity (same split as zoomed) so the detail worker banks a deep neighbourhood. Gated on
        // NO motion (scrub/drag/recent) so it never competes with an active browse; ROI is zoom-only
        // (excluded by !zoomed). The worker's per-shot decode still lands current-first on any move.
        //
        // v0.8.182 (2026-08-13 owner report): …AND NOT IN COMPARE, which is the head of the churn
        // the owner filmed. The arm is `support::idle_deepen_allowed` now — one predicate, one
        // table of rows — because the term it was missing is the one this call site cannot see:
        // `zoomed` ALREADY carries `!compare`, so `!zoomed` read TRUE in compare and the widened
        // window collided with compare's three uncounted pins. The stillness bool is computed here,
        // off `last_motion`, exactly as it was.
        //
        // v0.8.195 (EFFICIENCY MODE, consumer 1; Power saver's since round 2a): …AND NOT IN POWER SAVER. The widened
        // window is pure speculation — it fires precisely when the user has STOPPED, which is when a
        // battery has the least to gain from decoding photographs nobody has asked for — and the
        // ordinary (3, 1) window below is untouched. Nothing banked is torn down either: the KEEP cap
        // three lines down follows the budget CAPACITY, not this window.
        //
        // 2026-10-25 (graphics-memory sharing, round 1): …AND NOT WHILE THE BACKGROUND RELEASE HOLDS,
        // and after a return the stillness interval counts from the return too, so the fill waits
        // its usual pause instead of re-banking the whole window the moment the user is back.
        let idle_deepen = support::idle_deepen_allowed(
            zoomed,
            compare_t.get(),
            *scr_t.borrow(),
            film_dragging_t.get(),
            stopped_photo(frame, now),
            // Round 2b: withheld in Power saver, and in Custom, whose "Sharp photos kept ready" is
            // already the most it prepares (`EfficiencyLimits::settled_fill`).
            !limits.settled_fill(),
            bg_hold,
        );
        // 2026-10-26 (round 2a): the zoomed and settled windows stay within the mode's allowance for
        // sharp photos (about 2 GB in Balanced; about 1 GB and 3 + 1 in Power saver). The ladder's
        // budget still applies — the smaller of the two wins — and in Performance `wide` IS
        // `capacity`. The ordinary 3 + 1 window below keeps the budget's own capacity in every mode.
        let wide = zoomed_detail_ahead(detail_budget_t.get().min(limits.detail_bytes_max), est_frame);
        // 2026-10-27 (round 2b): Custom's own numbers — kept ready, or while zoomed — fitted to what the
        // ladder's budget holds at this folder's frame size (`support::custom_detail_window`). The
        // other modes keep the windows below.
        let det_frames = (detail_budget_t.get() / est_frame.max(1)) as usize;
        let custom_detail = limits.mode == support::MODE_CUSTOM;
        let (det_ahead, det_behind) = if custom_detail {
            support::custom_detail_window(if zoomed { limits.detail_zoom_max } else { limits.detail_keep }, det_frames)
        } else if zoomed || idle_deepen {
            support::mode_detail_window(wide, if wide >= 4 { 2 } else { DETAIL_BEHIND }, limits)
        } else {
            // A1 (PLAN §39.1): the UNZOOMED window is capacity-clamped too — a floor-budget card
            // (iGPU / 8 GB post-OOM) otherwise decodes neighbours straight into eviction and
            // re-requests them forever (a slow idle churn). No change where the budget fits 3+1.
            (DETAIL_AHEAD.min(capacity), DETAIL_BEHIND.min(capacity))
        };
        // E3: the KEEP cap follows the budget capacity (stable across idle↔motion), so a deepened
        // cache isn't torn down when the window narrows on the next step; byte budget is the guard.
        let det_cache_cap = if custom_detail {
            // …and in Custom it holds BOTH of its windows, for the same reason.
            support::custom_detail_cache_cap(limits, det_frames)
        } else {
            DETAIL_CACHE_MAX.max(wide + DETAIL_BEHIND + 2)
        };
        // v0.8.182 (2026-08-13 owner report): the WANT-LIST CEILING, from the same two numbers the
        // window above is sized from — the byte budget's frame count minus one slack, under the
        // count cap, floored at the on-screen set. `step_prefetch_detail` truncates its list to it.
        // See `support::detail_wanted_cap`: the tier may want more than the cache can retire for
        // exactly as long as it takes the LRU to evict a still-wanted frame, and then it is a
        // livelock, not a slow tier.
        // 2026-10-26 (round 2a review R2): …and what the full-resolution cache may RETAIN agrees with
        // what those windows ask for. While the mode's sharp-photo allowance sizes the window (zoomed,
        // or settled and widening) it is also the byte budget the eviction keeps to and the want
        // list's ceiling, so a strict allowance never decodes a neighbour it cannot keep. The ordinary
        // 3 + 1 keeps the card's own budget, as before; in Performance the two are the same.
        let det_retain_bytes = if zoomed || idle_deepen {
            detail_budget_t.get().min(limits.detail_bytes_max)
        } else {
            detail_budget_t.get()
        };
        let wanted_cap = if zoomed {
            // Reserve the displayed photo in both limits before counting neighbours.
            ((det_retain_bytes / est_frame.max(1)) as usize).saturating_sub(1).min(det_cache_cap.saturating_sub(1))
        } else {
            support::detail_wanted_cap(det_retain_bytes, est_frame, det_cache_cap, compare_t.get())
        };
        // Round 2b (review A1): the jump-away radius is the window's wider side — Custom may keep more
        // behind than ahead — so nothing the window asks for is given up as "jumped away" and asked
        // for again on the next tick. The worker, the HEIC watch and both upload checks read it.
        let det_reach = support::detail_jump_radius(det_ahead, det_behind);
        detail_ahead_atomic_t.store(det_reach, Ordering::Relaxed);
        (zoomed, det_ahead, det_behind, det_cache_cap, det_retain_bytes, wanted_cap, det_reach)
}

// Keep the original frame calls and their borrowed arguments together.
fn vram_recovery(
    frame: &Frame<'_>,
    view: window_state::View<'_>,
    now: Instant,
    stage_release_now: &'_ dyn Fn(),
) {
        let c = view.current;
        let local = frame.shared.render.local();
        let adapt_max = frame.shared.render.cells.adapt_max;
        let roi_base = frame.shared.render.cells.roi_base;
        let last_restore_t = &local.last_restore_t;
        let vram_restore_mem_t = &local.vram_restore_mem_t;
        let drain_buf = &frame.shared.thumbnails.fast.drain_buf;
        let fast_budget_t = &frame.shared.render.cells.fast_budget;
        let detail_budget_t = &frame.shared.render.cells.detail_budget;
        let detail_cap_t = &frame.shared.render.cells.detail_cap;
        let roi_max_t = &frame.shared.render.cells.roi_max;
        let roi_ss_t = &frame.shared.render.cells.roi_ss;
        let vram_target_t = &frame.shared.render.cells.vram_target;
        let last_oom_t = &frame.shared.render.cells.last_oom;
        let detail_t = &frame.shared.render.cells.detail;
        let roi_t = &frame.shared.render.cells.roi;
        let parked_done_t = &frame.shared.render.cells.parked_done;
        let det_epoch_t = &frame.shared.render.cells.det_epoch;
        let detail_dim_atomic_t = &frame.shared.render.cells.detail_dim_atomic;
        let vram_oom_t = &frame.shared.render.cells.vram_oom;
        let app = frame.app;
        let gpu_t = &frame.shared.render.cells.gpu_store;
        let fast_t = &frame.shared.thumbnails.fast;
        let fast_gen_t = &frame.shared.thumbnails.fast_gen; // v0.8.187 (Y1): the fast tier's arrival counter, into the tick

        // 1b) VRAM-pressure recovery (see fn doc above).
        step_vram_recovery(
            app, c, now, roi_base, adapt_max, vram_oom_t, vram_target_t, last_oom_t, fast_budget_t,
            detail_budget_t, detail_cap_t, detail_dim_atomic_t, det_epoch_t, roi_ss_t, roi_max_t,
            // v0.8.187 (W4): …and the FULL-RES FAILURE LATCH, which both rungs move the cap under.
            &detail_t.cache, &detail_t.order, &detail_t.failed,
            fast_gen_t, // v0.8.187 (X4): the degrade rung's wholesale eviction must re-key the tiles
            &roi_t.tiles, &roi_t.region, &fast_t.cache, drain_buf, &fast_t.pump, gpu_t,
            &stage_release_now, // stage 5: the evicted textures and the upload thread's pools really go
            &detail_t.uploading,
            // v0.8.178 (W4 tail): the step clears `det_uploading`, so it also drops the drain's
            // carry — the marks and the carry leave by the same hand.
            &fast_t.uploading, parked_done_t,
            // v0.8.183 (W3b): the restore's failure memory — when this session last climbed back to
            // the target tier, and how many of those climbs the card answered with another OOM.
            last_restore_t, vram_restore_mem_t,
        );
}

// Keep the original frame calls and their borrowed arguments together.
#[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
pub(crate) fn publish_posture(
    frame: &Frame<'_>,
    view: window_state::View<'_>,
    now: Instant,
    bg_hold: bool,
    power_saver: bool,
    limits: support::EfficiencyLimits,
    #[cfg(target_os = "macos")]
    mac_pool_gov_t: &'_ Option<Rc<MacPoolGov>>,
) -> (bool, bool, bool, Option<usize>, support::GateArm, support::PublishGate, memory_pressure::Pressure, FastHolds) {
        let c = view.current;
        let len = view.len;
        let local = frame.shared.render.local();
        let drain_buf = &frame.shared.thumbnails.fast.drain_buf;
        let det_sent = &frame.shared.render.cells.detail.sent;
        let parked_full = &local.parked_full;
        let panel_vp_seen = &local.panel_vp_seen;
        let detail_t = &frame.shared.render.cells.detail;
        let parked_done_t = &frame.shared.render.cells.parked_done;
        #[cfg(target_os = "macos")]
        let stage_release_t = &frame.shared.render.cells.stage_release;
        let det_awaited_t = &frame.shared.render.cells.det_awaited;
        let app = frame.app;
        let shared = frame.shared;
        let gpu_t = &frame.shared.render.cells.gpu_store;
        let scr_t = &frame.shared.navigation.scrubbing;
        let lm_t = &frame.shared.navigation.last_motion;
        let fast_t = &frame.shared.thumbnails.fast;
        #[cfg(target_os = "macos")]
        let fast_gen_t = &frame.shared.thumbnails.fast_gen;
        let compare_t = &frame.shared.comparison.compare;
        let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
        let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;
        let film_dragging_t = &frame.shared.filmstrip.film_dragging;
        let sel_model = &frame.shared.review_selection.rows.model;
        let last_sel_key = &frame.shared.review_selection.rows.key;
        let li_t = &frame.shared.navigation.last_input;
        let sel_vp_prog = &frame.shared.review_selection.rows.scroll;

        // "Moving" = scrubbing / strip-dragging / motion within SETTLE_MS (rapid tapping) — still
        // used by the G7 prefetch throttle. (The v0.3.33/34 upload-turn priority machinery this
        // once governed retired with U1: uploads live on their own thread now.)
        let moving = *scr_t.borrow()
            || film_dragging_t.get()
            || now.duration_since(*lm_t.borrow()) < Duration::from_millis(SETTLE_MS);
        // U1: the staging memcpys live on the upload THREAD now — the tick only feeds jobs
        // (nearest-first fast, single-flight detail, ≤2 tiles) and drains finished textures.
        // The old upload-turn governor + 16 MB detail banding retire with the cost they managed.
        let gpu_ready = gpu_t.borrow().is_some();
        // ── v0.8.157 (§4 + §5): THE TWO NEW POSTURE TERMS, computed ONCE per tick ────────────────
        // Here rather than beside `cost_view` further down, because step 3 (the full-res publish) is
        // one of the two things §4 governs and it runs before that point. Two `OnceLock` reads and
        // one Slint property; `classic_posture()` is the same answer `FastCostView::is_classic`
        // would give (`fast_cost_view` returns the inert view iff it is true).
        //
        // §4 — THE SETTINGS-OPEN THROTTLE (owner ruling 1: THROTTLE, not stop). While the Settings
        // sheet is open, EVERY format spends the costly-format concurrency budget regardless of its
        // lane prior, and speculative full-res publishes pace. SCOPE IS THE SETTINGS SHEET ALONE:
        // not the export sheet (it needs its own decodes to show a sample), not welcome. It restores
        // instantly on close with no hysteresis, because the term is re-read every tick and nothing
        // latches on it.
        //
        // §5 — THE LANE CAP LEVER (owner ruling 2: ship it toggleable and measure). Default OFF, so
        // this wave changes nothing by default. See `support::heic_lane_cap`.
        //
        // Both are inert under `FALCON_CLASSIC_POSTURE=1`, which keeps that switch the byte-for-byte
        // revert its own doc promises whatever else the environment happens to export.
        //
        // v0.8.195 fix tail (skeptic A, O2 — CONFIRMED): … **THESE TWO, and no longer everything.**
        // The sentence above was written when these were the only two posture terms and it read as
        // an invariant about the whole tick. EFFICIENCY MODE (v0.8.195) is deliberately NOT gated on
        // that switch — classic posture reverts the v0.8.111 posture, not every later feature, and
        // one lever per concern is this file's own rule — so with the classic switch set AND the
        // posture engaged the runway still narrows and speculative publishes still pace.
        // `FALCON_EFFICIENCY=0` is what reverts those; the classic boot line now says so out loud
        // (`support::classic_posture_boot_line`), and
        // `classic_posture_does_not_revert_the_efficiency_narrowing_and_the_line_says_so` pins both
        // halves.
        let posture_live = !support::classic_posture();
        let settings_throttle =
            posture_live && app.get_settings_open() && support::settings_throttle_enabled();
        let lane_cap = if posture_live { support::heic_lane_cap() } else { None };
        // ── v0.8.176 (W2): THE INTERACTION ARM OF THE PUBLISH PACE (manifest #5(a), second clause) ──
        //
        // THE PANEL-SCROLL STAMP first, because the predicate below consumes it. Both docked panels
        // mirror their `Flickable` viewport to a root property so the tick's demand-loaders can pin
        // exactly the visible tiles; a scroll therefore shows up here as a CHANGED mirror and nowhere
        // else in Rust. `sel_vp_y` is the Review panel (the owner's first report — "review-panel
        // scroll after a photo switch"), `grid_vp_y` the folder-grid dock, which scrolls the same way
        // for the same reason. Reads two Slint properties and compares two f32s; the properties are
        // read again by `review_selection::step_selection` / `step_folder_grid` later this same tick regardless.
        //
        // ── v0.8.178 (W4 tail): …AND THE ONE CHANGE THAT IS NOT A SCROLL ─────────────────────────
        // `step_folder_grid`'s follow-recenter WRITES `grid-vp-y` — that is how a browse keeps the
        // current shot's row on screen in the dock — and this detector then read the app's own write
        // as a user panel scroll one tick later and stamped `li_t`. So a wheel browse with the grid
        // dock open parked its own runway for the park window's length out of every step interval,
        // which is a large fraction of a browse. The recenter now records the value it wrote and
        // `support::panel_scroll_stamped` recognises it; a REAL scroll lands on a different offset
        // and still stamps, including one that lands in the same tick as a recenter.
        //
        // ── v0.8.178 (W4 tail 2): AND THE REVIEW PANEL HAS ONE TOO ───────────────────────────────
        // The tail's first pass said in this very comment that it did not, and that was false.
        // `review_selection::step_selection`'s open-edge recenter writes `sel-scroll-y` and bumps `sel-scroll-seq`
        // (in `review_selection.rs`), and the .slint `changed scroll-seq` handler mirrors that value straight
        // into `sel-vp-y` — the property read three lines below. Worse than the dock's case, because
        // that edge fires on a GENERATION change as well as an open: opening a folder with the
        // Review panel already open stamped the input clock one tick later and parked the NEW
        // folder's opening burst for the whole park window — at the exact moment its runway most
        // needs to fill. Both mirrors carry a memo now, and the two panels are one rule.
        //
        // ── v1.0.0-rc (FIX 2026-09-07, round X1 / F5): …AND THE MEMO WAITED EXACTLY ONE TICK ─────
        // "One tick's memos, consumed whether they matched or not" was this block's own comment, and
        // it is an assumption about the Slint event loop that no Rust reading can check. The grid
        // writes `grid-vp-y` DIRECTLY, so its memo always matched on the next tick and the
        // assumption held for the panel the tail was written against. The Review panel writes
        // `sel-scroll-y` + `sel-scroll-seq` and the `.slint` `changed scroll-seq` handler does the
        // mirroring, so if that lands two ticks later the memo is already spent, the app reads its
        // OWN recenter as a gesture and parks the new folder's opening burst for 3 000 ms — the
        // v0.8.178 tail-3 bug re-entering through timing rather than through code. The lifecycle is
        // `support::panel_scroll_memo_step` now: consumed when the mirror ARRIVES, dropped when a
        // real scroll overtakes it, and expired after `PANEL_MEMO_MAX_TICKS` so it can never
        // swallow a later scroll. Rowed by `the_recenter_memo_waits_for_its_mirror`.
        {
            let vp_now = (app.get_sel_vp_y(), app.get_grid_vp_y());
            let (sy, gy) = panel_vp_seen.replace(vp_now);
            let (sel_stamp, sel_next) =
                support::panel_scroll_memo_step(sy, vp_now.0, sel_vp_prog.get());
            let (grid_stamp, grid_next) =
                support::panel_scroll_memo_step(gy, vp_now.1, shared.grid_viewport_memo());
            sel_vp_prog.set(sel_next);
            shared.set_grid_viewport_memo(grid_next);
            if sel_stamp || grid_stamp {
                li_t.set(now);
                crate::thumb_width::gesture(now); // a panel scroll is a gesture (`thumb_width::GestureClock`)
            }
            if grid_stamp {
                shared.stamp_free_scroll(now);
            }
        }
        // …and the terms themselves. `last_motion` carries the browse gestures (held-arrow scrub,
        // both wheel paths, every `current` change); `last_input` carries the three surfaces that
        // stamp nothing else (stage drag, stage zoom, panel scroll).
        //
        // ── v0.8.178 (W4): THE TWO CLOCKS STAY TWO CLOCKS ───────────────────────────────────────
        // v0.8.176 composed `max(last_motion, last_input)` into one 200 ms window here, and W3
        // measured what that costs: real gestures have event gaps wider than the window, so the arm
        // cycled engaged/released every 200–800 ms MID-GESTURE and every release handed the queue
        // back at FULL rate while the hand was still on the app. The `max()` is gone. The two clocks
        // go to `publish_gate::speculative_publish_arm` separately, because they want different answers —
        // a browse must never park (v0.8.175's always-sharp wheel depends on paced arrivals during a
        // spin), while a drag or a panel scroll can yield speculation completely.
        //
        // The answer feeds BOTH publish sites, the detail tier's dispatch and the upload drain, so
        // the 250 ms constant, the displayed-shot exemption and the since-last-publish term are still
        // the settings arm's, shared rather than forked. `step_prefetch_fast` below is deliberately
        // NOT given this term: its `settings_throttle` argument governs the CONCURRENCY BUDGET (every
        // format spending the costly ceiling), which is the sheet's ruling and has no business
        // engaging because a hand moved.
        let since_motion = now.saturating_duration_since(*lm_t.borrow());
        let since_input = now.saturating_duration_since(li_t.get());
        let interact_arm = posture_live && support::interact_pace_enabled();
        //
        // v0.8.178 (W4 tail): ONE evaluation of the ladder per tick, and the edge log below reads
        // the SAME answer rather than a second call with the sheet forced out of it. That second
        // call made the log a report on a gate the app was not using: with the sheet open it printed
        // "PARKED", and the park's three behaviour claims, while the effective gate was row 1's
        // `Pace` and dispatch + drain were running free.
        //
        // v0.8.178 (W4 tail 2): the evaluation answers the ROW, and the row answers the state. The
        // four holding sites take the state; the edge log below is keyed on the ROW, because three
        // rows answer `Pace` and a log keyed on the state goes silent across every change between
        // them (see the `GateArm` doc).
        //
        // v0.8.195 (EFFICIENCY MODE, consumer 2): …and the posture promotes a `Full` answer to
        // `Pace`, applied to the ladder's ANSWER and only to its Full arms. On battery the
        // speculative runway still fills — the sheet's "throttled, not stopped" shape is right here
        // too — but it fills at one publish per 250 ms instead of as a burst. Rows that already hold
        // something are untouched, which is why this composes after the ladder rather than in front
        // of it. It answers a ROW (`GateArm::Efficiency`) because the edge log below is keyed on the
        // row: promote the gate behind the arm's back and the log would print "speculation released
        // — the burst has the queue back" over a paced runway.
        // ZOOMFIX (27 November 2026): …and a frame the person drove (a hover, a menu, a button) holds speculation while it
        // is recent and newer than the browse (`support::driven_publish_arm`); it may only ever hold more.
        let publish_arm = support::driven_publish_arm(
            support::efficiency_publish_arm(
                support::speculative_publish_arm(
                    settings_throttle,
                    Some(since_motion),
                    Some(since_input),
                    interact_arm,
                ),
                power_saver,
            ),
            Some(since_motion),
            i_slint_backend_winit::falcon_interaction_age(now),
        );
        let publish_gate = publish_arm.gate();
        // v0.8.179 (W4 wave-2 tail): …and the FAST tier's own term, which is not the gate. Wave 2
        // keyed that tier on `Park`, so pausing mid-drag for 900 ms — a zoom inspection pause, the
        // thing a person does with a photograph — dropped the arm to `Tail`, and `Tail` freed the
        // tier: the whole held `drain_buf` drained unpaced and the full `win=53+26` want set went
        // back out to 18 workers, ~1.2–1.8 s of staging with the hand still on the mouse. The detail
        // tier survives that transition because its tail release is PACED; this tier has no paced
        // posture to fall back on, so it holds through a tail whose input is still the newer clock.
        // Computed HERE, once, from terms already in hand, and threaded to both fast steps in place
        // of the gate. See `support::fast_hold_engaged`.
        let fast_hold =
            support::fast_hold_engaged(publish_arm, Some(since_motion), Some(since_input));
        // On unified-memory Macs, low RAM must free textures as well as reduce worker
        // count. Gesture parking alone retains the very frames we need to release.
        #[cfg(target_os = "macos")]
        let pressure = if let Some(g) = &mac_pool_gov_t {
            // Round 2a: the pool works to the rate the mode in effect allows, and its floor follows.
            let rate = support::efficiency_scrub_cap(app.get_scrub_fps().max(1.0), limits);
            g.set_floor_rate(rate);
            g.step(now, fast_hold, rate);
            *g.memory.borrow()
        } else { memory_pressure::Pressure::default() };
        #[cfg(windows)]
        let pressure = frame.shared.render.cells.l2.borrow().work_ahead_pressure();
        #[cfg(not(any(windows, target_os = "macos")))]
        let pressure = memory_pressure::Pressure::default();
        #[cfg(target_os = "macos")]
        {
            if pressure.active {
                stage_release_t.store(true, Ordering::Relaxed); // stage 4: the staging pool is given back too
                let explicit = support::ExplicitSet::new(c, compare_t.get(), cmp_a_idx_t.get(),
                    cmp_b_idx_t.get(), len, fast_t.hover_pin.get(), det_awaited_t.load(Ordering::Relaxed));
                let shed_previews = memory_pressure::shed(&explicit, fast_t, detail_t, fast_gen_t, drain_buf,
                    parked_full, det_sent, parked_done_t);
                // Round 2c review P1: the previews just shed are let go by the panels that are not
                // refreshing too (a closed Review panel, a grid hidden by immersive mode), as after a
                // mode's trim; the refreshing feeds heard it through `fast_gen`, inside the shed.
                background_memory::release_after_trim(shed_previews, app.get_sel_open(), sel_model, last_sel_key,
                    folder_grid::grid_refills(app, len), |refreshes| shared.release_grid_model(refreshes));
            }
        }
        // Both holds park speculative publishes. Windows RAM pressure also drops queued and parked
        // frames. The background release uses the same work shedding and releases unused graphics.
        let publish_gate = if bg_hold { support::PublishGate::Park } else { pressure.publish_gate(publish_gate) };
        if bg_hold || (cfg!(windows) && pressure.active) {
            let explicit = support::ExplicitSet::new(c, compare_t.get(), cmp_a_idx_t.get(),
                cmp_b_idx_t.get(), len, fast_t.hover_pin.get(), det_awaited_t.load(Ordering::Relaxed));
            memory_pressure::shed_work(&explicit, fast_t, detail_t, drain_buf, parked_full,
                det_sent, parked_done_t, bg_hold && local.background_t.borrow().holds());
            if bg_hold {
                background_memory::release_unrefreshed_models(app.get_sel_open(), sel_model, last_sel_key,
                    folder_grid::grid_refills(app, len), |refreshes| shared.release_grid_model(refreshes));
            }
        }
        // Codex review 128: while a landing's leftovers are on their way back (`let_go`) and headroom is tight, work
        // ahead waits for them, as under the holds beside it; what the screen asks for still goes. Asked only while
        // something is pending (the probe is one system call).
        let release_hold = {
            let pending = crate::let_go::pending_bytes();
            pending > 0 && falcon_decode::avail_ram_bytes()
                .is_some_and(|avail| frame.shared.render.cells.l2.borrow().work_ahead_waits(avail, pending))
        };
        let holds = fast_holds(fast_hold, pressure.active || bg_hold || release_hold);
        (moving, gpu_ready, settings_throttle, lane_cap, publish_arm, publish_gate, pressure, holds)
}

// Keep the original frame calls and their borrowed arguments together.
fn upload_fast(
    frame: &Frame<'_>,
    view: window_state::View<'_>,
    gpu_ready: bool,
    holds: &'_ FastHolds,
    pumps: &'_ Pumps,
) {
        let c = view.current;
        let len = view.len;
        let gen_now = view.generation;
        let upload_job_tx = &frame.shared.render.cells.upload_job_tx;
        let drain_buf = &frame.shared.thumbnails.fast.drain_buf;
        let fast_super_t = &frame.shared.render.cells.fast_super;
        let rot_t = &frame.shared.photos.rot;
        let fast_t = &frame.shared.thumbnails.fast;
        let compare_t = &frame.shared.comparison.compare;
        let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
        let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;
        let output_gamut_t = &frame.shared.display_colour.output_gamut;
        let rx = &pumps.rx;

        // v0.8.160 (P1/U3): the cap in force is NO LONGER COMPOSED HERE. `admission_cap(costly_cap,
        // lane_cap)` was one number with no idea whether this folder is lane-served, and the ONE
        // budget counter spent it on every format — so the lever tightened folders and formats it
        // has no subject in. `step_prefetch_fast` derives it from the same `lane_bound_heic` term
        // its membership guard uses and publishes it through `cap_eff`; the two instruments that
        // NAME a cap (the `costly=N/CAP` field and the posture line below) read that.
        step_upload_fast(
            // v0.8.179 (W4 wave 2): `len` + the two half indices, for the one thing — this step's
            // publish hold asks `support::displayed_shot` too, so an on-screen COMPARE half's fast
            // frame publishes during a gesture exactly as the detail tier's does.
            c, len, gen_now, rx, drain_buf, gpu_ready, fast_t, compare_t, cmp_a_idx_t,
            cmp_b_idx_t, output_gamut_t, fast_super_t, upload_job_tx, rot_t,
            // v0.8.179 (W4 wave 2): …and the fast tier's hold term — NOT the gate: this tier has no
            // paced posture (a paced 80-frame refill is ~20 s), so its answer is held-or-free and it
            // holds through a gesture's tail as well. See `support::fast_hold_engaged`.
            holds.frames,
        );
}

// Keep the original frame calls and their borrowed arguments together.
fn upload_detail(
    frame: &Frame<'_>,
    view: window_state::View<'_>,
    now: Instant,
    det_reach: usize,
    gpu_ready: bool,
    publish_gate: support::PublishGate,
    live_browse: bool,
    pumps: &'_ Pumps,
) {
        let c = view.current;
        let len = view.len;
        let gen_now = view.generation;
        let local = frame.shared.render.local();
        let upload_job_tx = &frame.shared.render.cells.upload_job_tx;
        let det_sent = &frame.shared.render.cells.detail.sent;
        let last_full_publish = &local.last_full_publish;
        let parked_full = &local.parked_full;
        let detail_t = &frame.shared.render.cells.detail;
        let det_epoch_t = &frame.shared.render.cells.det_epoch;
        let det_awaited_t = &frame.shared.render.cells.det_awaited;
        let raw_t = &frame.shared.render.cells.raw_mode;
        let rot_t = &frame.shared.photos.rot;
        let compare_t = &frame.shared.comparison.compare;
        let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
        let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;
        let det_rx = &pumps.det_rx;

        // 3) hand dequeue-validated full-res frames to the upload thread (see fn doc above).
        step_upload_detail(
            // v0.8.178 (W4 tail): `len` + the two half indices, for the one thing — the publish
            // gate's exemption is `support::displayed_shot` now, so an on-screen COMPARE half is
            // exempt here exactly as it already was at the dispatch hold and the drain bound.
            c, len, gen_now, det_reach, det_rx, det_epoch_t, gpu_ready, detail_t,
            compare_t, cmp_a_idx_t, cmp_b_idx_t, det_sent, upload_job_tx, rot_t,
            // v0.8.157 (§4): the throttle term + the publish clock (see the step's own note).
            // v0.8.160 (P4): …and the one-frame park the pace uses instead of a `return`.
            // v0.8.176 (W2): the term is the composed pace now — the settings arm OR the interaction
            // arm. v0.8.178 (W4): …and it is a three-valued GATE, whose `Park` state is served by
            // this same one-frame park. The step still asks one predicate one question.
            publish_gate, last_full_publish, parked_full,
            // v0.8.183 (W8): the develop mode, for the base-orientation slot this tier writes.
            raw_t.load(Ordering::Relaxed),
            frame.shared.navigation.detail_upload_target(frame.app, now, c, len, live_browse,
                det_awaited_t.load(Ordering::Relaxed)),
            now,
        );
}

// Keep the original frame calls and their borrowed arguments together.
fn upload_roi(
    frame: &Frame<'_>,
    view: window_state::View<'_>,
    gpu_ready: bool,
    pumps: &'_ Pumps,
) {
        let c = view.current;
        let len = view.len;
        let gen_now = view.generation;
        let upload_job_tx = &frame.shared.render.cells.upload_job_tx;
        let rot_t = &frame.shared.photos.rot;
        let compare_t = &frame.shared.comparison.compare;
        let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
        let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;
        let output_gamut_t = &frame.shared.display_colour.output_gamut;
        let roi_res_rx = &pumps.roi_res_rx;
        let roi_yuv_res_rx = &pumps.roi_yuv_res_rx;

        // 3b) hand validated hi-res tiles to the upload thread (see fn doc above).
        step_upload_roi(
            // v0.8.178 (W4 tail 2): `len` — its "still wanted" test clamps the halves with it.
            c, len, gen_now, Gamut::from_i32(output_gamut_t.load(Ordering::Relaxed) as i32), roi_res_rx,
            roi_yuv_res_rx, gpu_ready, compare_t, cmp_a_idx_t, cmp_b_idx_t, upload_job_tx,
            rot_t, frame.app, (frame.shared.render.cells.roi_max.get(), frame.shared.render.cells.roi_ss.get()),
        );
}

// Keep the original frame calls and their borrowed arguments together.
fn upload_drain(
    frame: &Frame<'_>,
    view: window_state::View<'_>,
    now: Instant,
    limits: support::EfficiencyLimits,
    det_reach: usize,
    sharp_window: Option<&render_prefetch::SharpWindow>,
    det_cache_cap: usize,
    det_retain_bytes: u64,
    publish_gate: support::PublishGate,
    pumps: &'_ Pumps,
) {
        let c = view.current;
        let len = view.len;
        let gen_now = view.generation;
        let local = frame.shared.render.local();
        let fast_uploads = &local.fast_uploads;
        let eff_win = &local.eff_win;
        let fast_budget_t = &frame.shared.render.cells.fast_budget;
        let l2_t = &frame.shared.render.cells.l2;
        let detail_t = &frame.shared.render.cells.detail;
        let roi_t = &frame.shared.render.cells.roi;
        let parked_done_t = &frame.shared.render.cells.parked_done;
        let det_epoch_t = &frame.shared.render.cells.det_epoch;
        let fast_super_t = &frame.shared.render.cells.fast_super;
        let ram_l2_t = &frame.shared.render.cells.ram_l2;
        let det_awaited_t = &frame.shared.render.cells.det_awaited;
        let app = frame.app;
        let shared = frame.shared;
        let dms_t = &frame.shared.render.cells.last_detail_ms;
        let dgpu_t = &frame.shared.render.cells.last_detail_gpu;
        let rot_t = &frame.shared.photos.rot;
        let meta_t = &frame.shared.photos.meta;
        let fast_t = &frame.shared.thumbnails.fast;
        let fast_gen_t = &frame.shared.thumbnails.fast_gen;
        let film_t = &frame.shared.thumbnails.film;
        let compare_t = &frame.shared.comparison.compare;
        let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
        let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;
        let output_gamut_t = &frame.shared.display_colour.output_gamut;
        let sel_model = &frame.shared.review_selection.rows.model;
        let last_sel_key = &frame.shared.review_selection.rows.key;
        let upload_done_rx = &pumps.upload_done_rx;

        // 3d) drain the upload thread's finished textures → wrap + cache-insert + evict (U1).
        let explicit = support::ExplicitSet::new(c, compare_t.get(), cmp_a_idx_t.get(), cmp_b_idx_t.get(), len,
            fast_t.hover_pin.get(), det_awaited_t.load(Ordering::Relaxed));
        l2_t.borrow_mut().limit_developed(
            usize::try_from(limits.detail_bytes_max).unwrap_or(usize::MAX),
            if limits.mode == support::MODE_CUSTOM { det_cache_cap } else { usize::MAX },
            c, &|i| explicit.holds(i),
        );
        let previews_trimmed = step_upload_drain(
            // v0.8.178 (W4 tail): `len` — the bound's exemption clamps the compare halves with it.
            c, len, gen_now, det_epoch_t, Gamut::from_i32(output_gamut_t.load(Ordering::Relaxed) as i32),
            // §57 fix: the live fast tier, read here beside `cur_gamut` — an old-tier lander after a
            // Sub/Super flip is dropped by the sup guard (kept out of both the FastCache and L2).
            fast_super_t.load(Ordering::Relaxed),
            upload_done_rx, &fast_t.cache, fast_budget_t, fast_uploads,
            fast_gen_t, // v0.8.187 (Y1): the arrival counter this insert moves
            &meta_t.shot_gamut,
            &fast_t.uploading,
            // v0.8.183 (W6): the two failure latches a FATAL upload failure records into.
            &fast_t.failed, &detail_t.failed,
            eff_win,
            // 2026-10-26 (round 2a): the previews the mode keeps — Balanced and Power saver evict
            // beyond their kept window, Performance keeps today's count limit.
            limits.keep_count().map_or(FAST_CACHE_MAX, |n| n.min(FAST_CACHE_MAX)),
            // 2026-10-26 (round 2a re-check R3): …and whether that limit is a mode's, so every preview
            // it releases reaches the panels below, the arrival's included.
            limits.keep_count().is_some(),
            // v1.0.0-rc (queue item 31): the hovered Review tile, exempt from the fast eviction for
            // as long as its card is on screen — the frame was fetched BECAUSE it sits outside the
            // window, so without this it is the first thing the next over-budget insert takes.
            &fast_t.hover_pin,
            // Stage 3: the L2 deposit is tagged with the FRAME's own decode-time dim (rides in
            // UploadDone::Fast), so the drain no longer reads the live scrub bucket at all.
            l2_t, ram_l2_t.load(Ordering::Relaxed),
            det_reach, sharp_window, det_cache_cap, &detail_t.cache, &detail_t.order,
            det_retain_bytes, dms_t, dgpu_t, &detail_t.uploading, &frame.shared.detail_browse_probe(),
            now, compare_t, cmp_a_idx_t, cmp_b_idx_t, &roi_t.tiles, &roi_t.region,
            frame.shared.render.cells.vram_target.get().detail, rot_t,
            // v0.8.122 (M7): the film tier — a successful full-res landing clears that shot's
            // thumb-failure latch (see `heal_thumb_failure`).
            film_t,
            // v0.8.128 (SEL-LAG P1): where a staged frosted-backdrop canvas is published.
            &shared.glass.backdrop_sink(app),
            // v0.8.178 (W4): the drain bound + where the frames it holds wait. See the step's params.
            publish_gate,
            parked_done_t,
            // v1.0.0-rc (round X2 / F1): the awaited-frame mirror — the heavy bound and BOTH of this
            // step's evictions ask it.
            det_awaited_t, (frame.shared.render.cells.roi_max.get(), frame.shared.render.cells.roi_ss.get()),
        );
        // 2026-10-26 (round 2a re-check R3): …and when the drain's retention released previews (a mode
        // narrowed its kept window over a warm cache), the panels that are not refreshing let go of
        // their rows, as the background release does. The refreshing feeds heard it through
        // `fast_gen`, inside the drain.
        background_memory::release_after_trim(previews_trimmed, app.get_sel_open(), sel_model,
            last_sel_key, folder_grid::grid_refills(app, len), |refreshes| shared.release_grid_model(refreshes));
}

// Keep the original frame calls and their borrowed arguments together.
fn publish_awaited(frame: &Frame<'_>, scrub_block: Option<usize>, wheel_block: Option<usize>) {
        let det_awaited_t = &frame.shared.render.cells.det_awaited;

        // ── v1.0.0-rc (FIX 2026-09-07, round X2 / F1): THE AWAITED MIRROR'S ONE WRITE ────────────
        //
        // Both browse steps have now answered, so this is the only place in the app that knows the
        // whole answer, and it is the only place that writes it. UNCONDITIONAL: the store runs on
        // every tick, so a released key or a spent wheel clears the mirror by construction rather
        // than by a second rule somebody has to remember (ledger L43 — a posture that can only ever
        // be SET is a one-way trap). `support::detail_awaited_mirror` owns the composition rule and
        // is rowed; this line owns nothing but the store.
        //
        // ORDER: this sits BEFORE `step_prefetch_detail`, which is the step that ASKS the worker for
        // a full-res frame — the FB-09-07 (b) ordering rule, "publish the mirror before the ask", so
        // the worker's supersession watch can never judge a job against a mirror that was written
        // after the job was queued. The TWO steps that read it earlier in the tick —
        // `step_upload_detail`, and `step_upload_drain` for both its heavy bound and the two
        // evictions inside it — take the previous tick's answer, which is never late: a frame
        // cannot land before the gate that waits for it has blocked, and the block is
        // re-evaluated on every tick of the browse. `step_l2_pressure`'s own `ExplicitSet` is
        // built later still, so it reads this tick's.
        det_awaited_t.store(
            support::detail_awaited_mirror(scrub_block, wheel_block),
            Ordering::Relaxed,
        );
}

// Keep the original frame calls and their borrowed arguments together.
pub(crate) fn arm_prime(
    frame: &Frame<'_>,
    view: window_state::View<'_>,
    now: Instant,
    moving: bool,
    posture_on: bool,
) -> (f32, bool) {
        let c = view.current;
        let len = view.len;
        let gen_now = view.generation;
        let shots_now = view.shots;
        let local = frame.shared.render.local();
        let primed_gen = &local.primed_gen;
        let primed_c = &local.primed_c;
        let open_prime = &local.open_prime;
        let scrub_vel = &local.scrub_vel;
        let vel_gen = &local.vel_gen;
        let vel_c = &local.vel_c;
        let vel_t = &local.vel_t;
        let split_committed = &local.split_committed;
        let raw_t = &frame.shared.render.cells.raw_mode;

        // 6) fast-tier prefetch refill (see fn doc above).
        // A3: momentum-adaptive ahead-share of the fast capacity (0.5 = symmetric at rest). Relaxes
        // via `moving` (the app's motion state, incl. the settle-tail) so the share holds steady
        // through an active scrub and only rebalances to symmetric once stopped.
        let split_ahead =
            momentum_split_ahead(now, c, gen_now, moving, vel_gen, vel_c, vel_t, scrub_vel, split_committed);
        frame.shared.thumbnails.fast.camera.velocity.set(if moving { scrub_vel.get() } else { 0.0 });
        // v0.8.111 (lever 3): arm the open-priming hold on every folder land — the generation is the
        // signal, so the boot scan and every swap get it without a second latch. Then ask whether it
        // still holds: the DISPLAYED shot's full-res decode being underway ends it, and so does
        // OPEN_PRIME_MAX_MS. Disarm on the same tick it stops holding, so it is one-shot per folder.
        // Under FALCON_CLASSIC_POSTURE it is never armed (`posture_on` false) — v0.8.110 ordering.
        // Nearby photos (2 November): it arms on every format, but it shuts the window only where
        // `prime_shuts_c` says so (the current photo is HEIC or a RAW develop, or the app is on the Mac).
        // Read once per tick, above the log line that reports it.
        let prime_shuts_c = shots_now.get(c).is_some_and(|s| {
            support::priming_shuts_window(cfg!(target_os = "macos"), s.kind, raw_t.load(Ordering::Relaxed) && s.has_raw)
        });
        if primed_gen.get() != gen_now {
            primed_gen.set(gen_now);
            primed_c.set(c); // v0.8.112 (R4): the shot the hold belongs to
            // v0.8.114 (V11): a SECOND folder landing inside the 500 ms bound overwrites a live
            // hold — drag in a folder and immediately drag in another, or any re-scan that bumps
            // the generation while the first folder's full-res is still decoding. v0.8.112 dropped
            // that `Instant` silently, so the log showed two `armed` lines and one `released`.
            // Retire the old one with its own honest reason first, in the same three-reason style.
            if let Some(at) = open_prime.take() {
                log_event(&format!(
                    "pool posture: open-priming released after {} ms — superseded by a new folder land",
                    now.duration_since(at).as_millis()
                ));
            }
            open_prime.set((posture_on && len > 0).then_some(now));
            // v0.8.112 (R7): lever 3 was the one lever with no log line at all, and its hold is
            // usually shorter than the perf cadence — so a log could not show it armed, held or
            // released, and every question about the folder-open ordering had to be inferred from
            // decode timings. One line each way, with the reason.
            if posture_on && len > 0 {
                let window = if prime_shuts_c { "fast window collapsed" } else { "nearest photos may pass" };
                log_event(&format!("pool posture: open-priming armed on #{c} ({window})"));
            }
        }
        // v0.8.151 (ORANGE-1): the ARM is one of the two places in this bracket that can call
        // `log_event`, and it fires on the folder-open tick — the very tick every folder-open
        // measurement is about. Its own label, so a slow open can no longer be read as a slow
        // prefetch.
        (split_ahead, prime_shuts_c)
}

// Keep the original frame calls and their borrowed arguments together.
pub(crate) fn prime_hold(frame: &Frame<'_>, view: window_state::View<'_>, now: Instant) -> bool {
        let c = view.current;
        let local = frame.shared.render.local();
        let primed_c = &local.primed_c;
        let open_prime = &local.open_prime;
        let detail_t = &frame.shared.render.cells.detail;
        let det_busy_t = &frame.shared.render.cells.det_busy;

        let prime_hold = {
            // LANDED = the PRIMED shot's full-res is on the stage, or the tier has refused it.
            // Deliberately NOT "the request went out": see `support::open_prime_holds` for the
            // measurement that distinction is worth (2913 ms against 1351 ms on the same file).
            // v0.8.112 (R4): keyed on `primed_c`, the index the latch was armed for — asking about
            // the LIVE `c` meant a user who arrowed away was waiting on a landing that could never
            // happen (the detail tier issues no request while scrubbing), so the hold followed a
            // global busy flag instead of the shot it was protecting.
            let pc = primed_c.get();
            let navigated = pc != c;
            let detail_landed =
                detail_t.cache.borrow().contains_key(&pc) || detail_t.failed.borrow().contains(&pc);
            let holds = open_prime.get().is_some_and(|at| {
                support::open_prime_holds(
                    true,
                    navigated,
                    detail_landed,
                    det_busy_t.load(Ordering::Relaxed),
                    now.duration_since(at).as_millis() as u64,
                )
            });
            if !holds {
                if let Some(at) = open_prime.take() {
                    // Three honest reasons, in the order the predicate tests them. The last one is
                    // deliberately not "the tier never engaged": the same arm also releases a hold
                    // whose decode has FINISHED but not yet been published into the detail cache
                    // (the upload hop), and claiming otherwise would put a false statement in the
                    // log that this round exists to make readable.
                    let why = if navigated {
                        "navigated away"
                    } else if detail_landed {
                        "full-res landed"
                    } else {
                        "detail tier idle past the 500 ms bound"
                    };
                    log_event(&format!(
                        "pool posture: open-priming released after {} ms — {why}",
                        now.duration_since(at).as_millis()
                    ));
                }
            }
            holds
        };
        prime_hold
}

// Keep the original frame calls and their borrowed arguments together.
#[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
pub(crate) fn prefetch_policy(
    frame: &Frame<'_>,
    view: window_state::View<'_>,
    now: Instant,
    zoomed: bool,
    posture_on: bool,
    costly_cap: usize,
    #[cfg(target_os = "macos")]
    mac_pool_gov_t: &'_ Option<Rc<MacPoolGov>>,
) -> (support::FastCostView, bool, bool, bool, usize, bool, Cell<bool>, Cell<usize>) {
        let c = view.current;
        let shots_now = view.shots;
        let local = frame.shared.render.local();
        let det_sent = &frame.shared.render.cells.detail.sent;
        let det_last_nav = &local.det_last_nav;
        let detail_t = &frame.shared.render.cells.detail;
        let det_busy_t = &frame.shared.render.cells.det_busy;
        let det_cpu_t = &frame.shared.render.cells.det_cpu;
        let roi_busy_t = &frame.shared.render.cells.roi_busy;
        let app = frame.app;
        let scr_t = &frame.shared.navigation.scrubbing;
        let lm_t = &frame.shared.navigation.last_motion;
        let film_dragging_t = &frame.shared.filmstrip.film_dragging;

        // v0.8.111: one snapshot of the per-format cost classification for this whole call, so the
        // answer cannot change halfway through building one queue. Inert (all-Cheap) under the
        // classic revert, which is what makes that switch a byte-for-byte v0.8.110 restore.
        let cost_view = support::fast_cost_view();
        // v0.8.123 (I2): the displayed shot's LANE PRIOR, read ONCE here from that same snapshot and
        // handed to all four readers of it this tick — the derive suppression's own `capped` term,
        // the shared standing gate (`detail_tier_gated`, via `fast_tier_is_display`), the
        // interactive duck's dispatch predicate, and the detail tier itself. It was already the
        // derive's input; making it a `let` is what lets the other three ask the same question
        // rather than three hand-mirrored copies of it (the v0.8.114 one-predicate rule).
        let costly_c = shots_now.get(c).is_some_and(|s| cost_view.costly_by_prior(s.kind));
        // §43 zoomed always-sharp state, computed ONCE per tick. v0.8.114 hoists it above the
        // interactive duck (which must know about the one mode where the detail tier IS the display
        // path); step 6b still mirrors it to the upload thread and hands it to the tier.
        let zoom_sharp_disp = zoomed && app.get_zoom_always_sharp();
        // v0.8.112 (R2 — ANOMALY-1): is the user waiting on a decode RIGHT NOW? Same two sources as
        // H4's window collapse and deliberately WITHOUT its `!moving` term — this gate rations only
        // speculative costly work and leaves the displayed shot exempt, so a scrub keeps its own
        // frames while the detail decode it is waiting on gets the box. The cap bounds pool SLOTS,
        // not CPU (the Store HEVC codec is internally multi-threaded), so "4 of 18 workers" still
        // tripled the latency of the one decode the user was waiting on: 2400–3100 ms against the
        // 610–790 ms the same 48 MP class costs with the queue drained.
        //
        // …plus the IMMINENT clause, which is what makes the measurement move. This step runs BEFORE
        // `step_prefetch_detail` in the tick, so "in flight" alone is always one tick late: on the
        // tick a browse settles, the fast tier dispatched a fresh capful of HEVC decodes microseconds
        // before the detail tier asked for the frame the user had just stopped on, and those cannot
        // be cancelled — measured at 1549/2626 ms against the 787–967 ms the same shots take once the
        // queue is drained.
        //
        // v0.8.114 (V2): the clause is now `support::detail_c_dispatch` — the SAME function
        // `step_prefetch_detail` asks whether to push `c`, so the two cannot drift. v0.8.112
        // hand-mirrored the tier's gate and the mirror was wrong three ways: it missed the
        // TAP-FROM-STILLNESS route (the tier fires immediately there while `now - last_motion ≈ 0`
        // made the mirror say not-imminent), it missed §43 ZOOM-SHARP entirely (the one mode where
        // this tier IS the display path), and it held the budget at zero through the ~0.2 s upload
        // hop of every landing, when the tier will not ask at all.
        //
        // And the arm that decides the owner's measurement: the duck fires on `AtSettle` too. While
        // a user is actively stepping the tier defers `c` to the settle — but it WILL ask, for that
        // same shot, the moment the stepping pauses. v0.8.112 read that as "not imminent" and let a
        // fresh capful out on the ~16 ms tick between one full-res landing and the next request,
        // which is the whole of his 810–910 ms / 2500–3200 ms alternation. The suppression is now
        // BROWSE-AWARE: it holds through the stepping itself and releases the moment the tier
        // genuinely cannot ask (scrub-hold, filmstrip drag, worker busy, frame already here or on
        // its way).
        let detail_imminent = support::detail_c_dispatch(
            *scr_t.borrow(),
            zoom_sharp_disp,
            film_dragging_t.get(),
            costly_c, // v0.8.123 (I2)
            det_busy_t.load(Ordering::Relaxed),
            det_last_nav.get().2,
            now.duration_since(*lm_t.borrow()).as_millis() as u64,
            !detail_t.cache.borrow().contains_key(&c)
                && !detail_t.failed.borrow().contains(&c)
                && detail_t.uploading.get() != Some(c)
                && !det_sent.borrow().contains(&c),
        ) != support::DetailCDispatch::No;
        // …and the SIBLING of `det_cpu`, not a fourth clause of the predicate above: the displayed
        // shot's full-res is DECODED but still travelling to the screen — decoded-and-queued
        // (`det_sent`, before the tick drains the result) or staging on the U1 upload thread.
        //
        // MEASURED, and this is why it is a separate term (5 paired runs, 100-file 48 MP flood):
        // the exclusions above make `detail_c_dispatch` honest — during that hop the tier will not
        // ask for `c` — but "the tier will not ask for c" is a different question from "is the user
        // waiting on a frame". They ARE: it is decoded and they still cannot see it. Folding the hop
        // into the dispatch predicate alone released the budget for the ~0.2 s publish window, a
        // fresh capful of 48 MP HEVC decodes went out on that tick, and it landed on top of the
        // neighbour decode the tier issued microseconds later: the first neighbour full-res after a
        // drag-in measured 3184–3379 ms against 1081–1126 ms, and the thumbnail pass reached 50 of
        // 100 at 6.3 s against 4.7 s. `det_cpu` covers the DECODE half of that journey; this covers
        // its tail, and together they mean "the frame the user is waiting on is still in flight".
        let detail_c_in_flight =
            detail_t.uploading.get() == Some(c) || det_sent.borrow().contains(&c);
        let interactive_busy = roi_busy_t.load(Ordering::Relaxed)
            || det_cpu_t.load(Ordering::Relaxed)
            || detail_c_in_flight
            || detail_imminent;
        // v0.8.112 (branch arm): the cap is a share of the pool that is ACTUALLY RUNNING. On
        // the mac's ELASTIC pool the width is governed at 1 Hz between a bench-derived floor
        // and the P-core ceiling, so the boot-time `costly_prefetch_cap(nworkers)` is a share of
        // the FIXED pool — which this trunk does not spawn unless the classic hatch is armed.
        // Shadowed per tick from the governor's live target, so 'a quarter of the pool' stays
        // true as the pool breathes.
        //
        // v0.8.114 (V12): gated on the cost view REPORTING A CAPPED FORMAT. On this trunk nothing
        // does — Image I/O decodes HEIC in hardware, so `costly_by_prior` is false for every kind
        // and the shadowed value is never consulted — and taking the governor's `Mutex` on the UI
        // thread 60×/s for a number that cannot be read is the part worth not doing. The day a
        // costly lane appears on macOS the gate opens with it, which is the design intent.
        // HEIC is the question because HEIC is the only capped PRIOR that exists
        // (`support::fast_cost_prior` matches exactly one kind); whoever adds a second one is
        // editing that match and will find this line from it.
        #[cfg(target_os = "macos")]
        let costly_cap = match (&mac_pool_gov_t, posture_on && cost_view.any_costly()) {
            (Some(g), true) => support::costly_prefetch_cap(g.gate.target()),
            _ => costly_cap,
        };
        // v0.8.115 (DERIVE-DON'T-DECODE): ONE decision, made here, handed to BOTH the fast prefetch
        // (which then does not queue `c`) and the detail prefetch (which then asks the worker to
        // derive `c`'s fast frame from the master it is about to decode). Computing it once is what
        // makes "suppressed" and "derived" the same fact rather than two that have to agree — the
        // v0.8.114 lesson about hand-mirrored predicates, applied before it can bite.
        //
        // It reads the LANE PRIOR (`costly_by_prior`), never the live measured class: no
        // measurement may change which decodes are dispatched, exactly as no measurement may lift
        // the cap. Under `FALCON_CLASSIC_POSTURE=1` the view answers "cheap" for every format, so
        // this is false everywhere and the round reverts with the rest of the posture.
        //
        // ON THIS TRUNK IT IS INERT BY CONSTRUCTION, and for the same reason the cap and the runway
        // are: `heic_fast_accelerated()` is `cfg!(target_os = "macos")`, so `fast_cost_prior`
        // classifies EVERY kind Cheap, `costly_by_prior` is false for every shot, and this predicate
        // can never be true on a Mac. The derive is a Windows/Linux software-HEVC lever — on macOS
        // Image I/O decodes HEIC in hardware and the fast decode is genuinely cheap, so there is
        // nothing to trade a second decode away from. The line is compiled and exercised on both
        // trunks (the pure-function rows drive the software lane explicitly) so the arms cannot
        // drift; only the live answer differs. v0.9.47: the two v0.8.116 terms below are inert here
        // for the SAME reason — `capped` is false, so nothing downstream of it is ever consulted.
        // v0.8.116 (R2): the tier question is `fast_tier_is_display` now — `detail_tier_gated` plus the
        // WHEEL-hold, which never sets `scrubbing` and which the detail tier defers exactly like a
        // key-hold (its `AtSettle` answer). v0.8.116 (R1): and the fourth term, `det_frame_coming` —
        // the tier must actually be going to produce a master, or the suppression is one nothing will
        // ever lift. The three in-flight phases are read from the same stores the tier's own dispatch
        // predicate reads, a few lines above.
        // v0.8.117 (F5): the wheel-hold term is `rapid && !settled` now, and the elapsed is measured
        // from the LANDING THE BIT BELONGS TO. `det_last_nav` is written by `step_prefetch_detail`,
        // which runs LATER in this same tick, so the bit read here is the PREVIOUS landing's — a
        // latched `true` that, on its own, survived the whole dwell after a wheel browse and switched
        // the v0.8.115 suppression off for the next tap from stillness (the displayed shot then paid
        // BOTH a full costly fast decode and its detail decode). Reading the gap from
        // `det_last_nav.1` makes the staleness self-correcting: inside a genuine hold the landings are
        // < SETTLE_MS apart and the answer stays true; after a dwell the gap is large and the latched
        // bit cannot speak for the new landing.
        // v0.8.118 (THE R-2 FLIP, owner default, driven by the measurement F11 asked for): the
        // wheel-hold arm is RETIRED inside `fast_tier_is_display` — it answers `detail_tier_gated`
        // again — so during a rapid hold NOTHING is dispatched for a shot the user is passing and the
        // settle shot gets the machine (v0.8.115's posture). A 30-landing 80 ms browse of the 48 MP
        // HEIC flood held a costly peak of 17-18 against a cap of 4 and an inflight peak of 18 (paced,
        // 4/4 and 4), and its settle shot paid 5.5-6.8 s against the paced 0.9 s: the displayed shot is
        // EXEMPT at admission, so the arm bought one uncancellable multi-second decode per shot passed
        // and most of them landed after the user had gone past. Both arguments below stay wired — the
        // arm is gated off inside the function, not deleted — because R-2 was a VETOABLE default and
        // this is the evidence that vetoed it.
        // v0.8.118 (V3): and the epoch note the F5 paragraph above owed. This site feeds
        // `fast_tier_is_display` the gap since the recorded LANDING, while `detail_c_dispatch` above is
        // fed the gap since the last MOTION — one monotonic `now`, one `Instant`, so no clock drift,
        // but two different zeros. The two share the expression and the constant, not the input, so
        // they can straddle SETTLE_MS one tick apart (motion fresh, nav old); a landing implies a
        // stamped motion, so the window is one tick wide, and it lands on the safe side because
        // `derive_c_fast_frame` also requires `det_frame_coming` before it suppresses anything.
        let (_, last_nav_at, last_nav_rapid) = det_last_nav.get();
        // Restoring the developed frame does not run the worker that could derive a missing
        // preview. Let the fast tier restore or prepare its own representation in that case.
        let cells = &frame.shared.render.cells;
        let derive_c = support::derive_c_fast_frame(
            costly_c, // v0.8.123 (I3a): the SAME lane answer the §43 predicate read this tick
            support::fast_tier_is_display(
                *scr_t.borrow(),
                zoom_sharp_disp,
                film_dragging_t.get(),
                costly_c, // v0.8.123 (I2): a costly key-hold takes the wheel's posture
                last_nav_rapid,
                now.duration_since(last_nav_at).as_millis() as u64,
            ),
            detail_t.failed.borrow().contains(&c),
            support::det_frame_coming(
                detail_t.cache.borrow().contains_key(&c),
                det_sent.borrow().contains(&c),
                detail_t.uploading.get() == Some(c),
            ),
        ) && !(cells.ram_l2.load(Ordering::Relaxed)
            && cells.l2.borrow().developed(c, cells.det_epoch.load(Ordering::Relaxed)).is_some());
        // v0.8.116 (R5): the ASK is narrower than the suppression — the detail worker pays a ~52 ms
        // copy of the master to feed the derive, and a shot whose scrub frame is already in hand needs
        // no frame produced for it.
        // v0.8.117 (F12): the fast prefetch PUBLISHES that answer rather than this site recomputing
        // half of it. v0.8.116 read `fast.cache` alone, which is one of FOUR things that un-want an
        // index — the want list also excludes `buffered` and `uploading`, and the RAM-L2 arm serves
        // `c` FromRam on this same tick without touching the pool (`ram_l2` defaults ON, so that is
        // the shipping path for a step BACK across a warm cache, which is the very case this
        // predicate's falsifier names). Seeded false so the two early exits inside the step (empty
        // folder / drain backpressure) keep v0.8.116's answer rather than silently skipping the ask.
        let c_serves = Cell::new(false);
        // v0.8.160 (P1/U3): the cap the prefetch step actually spends, published back for the
        // `costly=N/CAP` denominator and the posture line. Seeded with the shipped cap so a tick
        // that returns early still names a real number.
        let cap_eff = Cell::new(costly_cap);
        // v0.8.151 (ORANGE-1): everything above since `prime_hold` is the PREDICATE block —
        // `fast_cost_view`, `costly_c`, `detail_c_dispatch`, `derive_c_fast_frame` — several of
        // which take process-wide locks. It is arithmetic and atomics, so it should be free; that
        // is a claim, and this label is what makes it a measurement.
        (cost_view, costly_c, zoom_sharp_disp, interactive_busy, costly_cap, derive_c, c_serves, cap_eff)
}

// Keep the original frame calls and their borrowed arguments together.
pub(crate) fn defer_thumbnails(frame: &Frame<'_>, now: Instant, prime_hold: bool) -> bool {
        let local = frame.shared.render.local();
        let open_prime = &local.open_prime;
        let det_cpu_t = &frame.shared.render.cells.det_cpu;
        let app = frame.app;

        // Current photo before new thumbnail decodes. After its preview lands, NVIDIA
        // detail can overlap the CPU thumbs; CPU-bound detail gets a bounded quiet start.
        photo_open::defer_thumbnails(
            prime_hold, app.get_photo_ready(), det_cpu_t.load(Ordering::Relaxed),
            open_prime.get().map(|at| now.duration_since(at)))
}

// Keep the original frame calls and their borrowed arguments together.
fn prefetch_fast(
    frame: &Frame<'_>,
    view: window_state::View<'_>,
    cur_atomic_t: &'_ AtomicUsize,
    cost_view: support::FastCostView,
    costly_cap: usize,
    cap_eff: &'_ Cell<usize>,
    settings_throttle: bool,
    lane_cap: Option<usize>,
    split_ahead: f32,
    moving: bool,
    prime_hold: bool,
    prime_shuts_c: bool,
    interactive_busy: bool,
    derive_c: bool,
    c_serves: &'_ Cell<bool>,
    holds: &'_ FastHolds,
    thumbnail_startup_hold: bool,
    limits: support::EfficiencyLimits,
) {
        let c = view.current;
        let len = view.len;
        let gen_now = view.generation;
        let shots_now = view.shots;
        let local = frame.shared.render.local();
        let upload_job_tx = &frame.shared.render.cells.upload_job_tx;
        let l2_hits = &local.l2_hits;
        let drain_buf = &frame.shared.thumbnails.fast.drain_buf;
        let eff_win = &local.eff_win;
        let pf_win = &local.pf_win;
        let meter_win = &local.meter_win;
        let fast_budget_t = &frame.shared.render.cells.fast_budget;
        let prefetch_ahead_t = &frame.shared.render.cells.prefetch_ahead;
        let prefetch_behind_t = &frame.shared.render.cells.prefetch_behind;
        let shown_t = &frame.shared.render.cells.shown;
        let l2_t = &frame.shared.render.cells.l2;
        let det_cpu_t = &frame.shared.render.cells.det_cpu;
        let scrub_dim_atomic_t = &frame.shared.render.cells.scrub_dim_atomic;
        let fast_super_t = &frame.shared.render.cells.fast_super;
        let ram_l2_t = &frame.shared.render.cells.ram_l2;
        let roi_busy_t = &frame.shared.render.cells.roi_busy;
        let app = frame.app;
        let rot_t = &frame.shared.photos.rot;
        let fast_t = &frame.shared.thumbnails.fast;
        let film_t = &frame.shared.thumbnails.film;
        let compare_t = &frame.shared.comparison.compare;
        let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
        let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;
        let output_gamut_t = &frame.shared.display_colour.output_gamut;

        // Nearby photos (2 November): the one term both let-through inputs read. Where priming shuts
        // the window it is the collapse's business, so this equals the start-up hold alone.
        let opening_hold = thumbnail_startup_hold || (prime_hold && !prime_shuts_c);
        step_prefetch_fast(
            c, len, shots_now, cur_atomic_t, drain_buf, fast_t,
            // v0.8.179 (W4 wave 2): the compare state, for the dispatch hold's exemption — both
            // on-screen halves keep asking for their own frames while a gesture holds the window.
            compare_t, cmp_a_idx_t, cmp_b_idx_t,
            fast_budget_t,
            prefetch_ahead_t, prefetch_behind_t, eff_win, pf_win, meter_win, cost_view,
            // v0.8.157 (§4/§5) + v0.8.160 (P1): the SHIPPED cap, the out-cell the derived one is
            // published through, and the two terms that widen who spends it.
            costly_cap, cap_eff, settings_throttle, lane_cap,
            split_ahead, &frame.shared.navigation.preview_priority,
            // v0.7.7 RAM L2 (stage 1): a wanted frame still in RAM is served from RAM (upload-only),
            // never re-decoded — read the gate + bucket fresh (post-adaptive_res this tick).
            gen_now, l2_t, ram_l2_t.load(Ordering::Relaxed), scrub_dim_atomic_t.load(Ordering::Relaxed),
            // §57 fix: the live fast tier — a FromRam job stamps it so a mid-flight tier flip drops
            // the frame at the drain (same atomic step_adaptive_res + the pool worker use).
            output_gamut_t, fast_super_t, upload_job_tx, l2_hits,
            // G7: collapse the window while a zoom-source decode runs (CPU contention fix) — but
            // NEVER during ANY active motion: an ROI decode left in flight when the user takes off
            // again belongs to a shot they're leaving; the fast tier must win then. `moving` (not
            // just key-hold `scrubbing`) — else a WHEEL scrub, which never sets `scrubbing`, would
            // be starved for the whole in-flight decode (step_wheel_advance stamps last_motion, so
            // `moving` covers the wheel gesture + its SETTLE tail).
            // v0.8.99 (H4): the DETAIL tier's non-accelerated full decodes collapse it too. ROI
            // only engages above detail_cap, so every iPhone HEIC zoom (12 MP and 48 MP alike) was
            // served by the detail tier — with no starvation protection at all. See
            // support::collapse_fast_window.
            // v0.8.111 (lever 3): …and the folder-open priming hold collapses it the same way, for
            // the window BEFORE H4 has anything to collapse for. The two OVERLAP by design: the
            // hold runs until the decode it was protecting has LANDED, and H4 holds the window shut
            // for that decode's whole duration, so the browse never sees a gap between them. (It is
            // NOT a hand-off at dispatch — releasing there was measured and rejected: at folder
            // open `last_motion` is the boot instant, so H4 reads the app as MOVING and declines to
            // collapse anything for SETTLE_MS, and the window went straight back into exactly that
            // gap — 2913 ms against 1351 ms on the same file.)
            // Nearby photos (2 November): priming collapses it only where `prime_shuts_c` says so. On
            // other formats the window stays real and the asks are rationed below. The two photos each
            // side can then overlap the current photo's real decode on normal routes (a plain open,
            // Delete or sort change on JPEG; a photo-first PNG whose list lands later). That is accepted
            // because they are few and below normal priority, not because they cannot overlap. With the
            // window real, the frost feeder can also run on it for a moment once the start-up hold has
            // ended and `defer_thumbs` is off: speculative, below normal, inside its own pending share.
            collapse_fast_window(
                roi_busy_t.load(Ordering::Relaxed),
                det_cpu_t.load(Ordering::Relaxed),
                moving,
            ) || (prime_hold && prime_shuts_c),
            interactive_busy,
            derive_c,
            c_serves, // v0.8.117 (F12): the step's own answer about `c`, out
            rot_t,
            // v0.8.179 (W4 wave 2): the dispatch hold's term, and deliberately a SEPARATE argument
            // from `settings_throttle` above — that one governs the costly concurrency budget (the
            // sheet's ruling), this one holds the ask itself while a gesture is live.
            holds.frames || opening_hold,
            // Nearby photos (2 November): …which still governs everything further out. Once the current
            // photo's own frame is on stage, its neighbours may pass an opening hold, never a gesture,
            // memory or background hold. The upload side keeps `holds.frames` alone, so they publish.
            support::open_let_through(
                cfg!(target_os = "macos"), opening_hold, holds.frames, app.get_photo_ready(),
                shown_t.borrow().as_ref().map(|(i, _, _)| *i), c,
            ),
            // v0.8.195 (EFFICIENCY MODE, consumers 3 + 5): every format on the costly runway + cap,
            // and no stale-upgrade ask leaves after a scrub-dim grow. Both cuts compose with
            // machinery this step already owns; see its own parameter doc.
            // v0.8.196 (WAVE 2, §A): …and the runway and the cap are now DERIVED numbers that ride
            // in the same value as the bit, so the step cannot read one and act on the other.
            limits,
            // The cloud-only round: the workers' notes of files found only in the cloud.
            &film_t.cloud_skipped,
        );
}

// Keep the original frame calls and their borrowed arguments together.
pub(crate) fn log_posture(
    frame: &Frame<'_>,
    now: Instant,
    holds: &'_ FastHolds,
    settings_throttle: bool,
    cap_eff: &'_ Cell<usize>,
    publish_arm: support::GateArm,
    derive_c: bool,
    c_serves: &'_ Cell<bool>,
) -> bool {
        let local = frame.shared.render.local();
        let settings_throttle_on = &local.settings_throttle_on;
        let interact_gate_on = &local.interact_gate_on;
        let pg_last_print = &local.pg_last_print;
        let pg_suppressed = &local.pg_suppressed;

        // ── v0.8.157 (§4) + v0.8.160 (P1/U3): THE SETTINGS-THROTTLE POSTURE LINE. ───────────────
        // One line each way, so a measurement pass can correlate a `frameprof:` window with the
        // posture that produced it instead of inferring it from the sheet's own timing. It runs
        // HERE, after the prefetch step, because it QUOTES A CAP and the cap is derived inside that
        // step: a line logged above it would name last tick's folder. (Nothing between the term's
        // computation and this point reads `settings_throttle_on`.)
        if settings_throttle != settings_throttle_on.get() {
            settings_throttle_on.set(settings_throttle);
            log_event(&if settings_throttle {
                format!(
                    "pool posture: settings-open throttle ENGAGED — every format now spends the \
                     costly concurrency budget (cap {}, ceiling {}) and speculative full-res \
                     publishes pace to one per {} ms; the displayed shot's own frames, explicit \
                     decodes and the visible strip's thumbs are exempt \
                     (FALCON_SETTINGS_THROTTLE=0 disables)",
                    cap_eff.get(),
                    support::costly_prefetch_ceiling(cap_eff.get()),
                    support::SETTINGS_PUBLISH_PACE_MS,
                )
            } else {
                "pool posture: settings-open throttle RELEASED — the format-aware posture is back \
                 in force; decodes already in flight drain under the marks they were admitted with \
                 (no hysteresis, nothing latched)"
                    .to_string()
            });
        }
        // ── v0.8.176 (W2): THE INTERACTION ARM'S EDGE, beside the sheet's, in the same grammar. ────
        // Change-only, so a browse prints two lines per gesture rather than 62.5 a second. A
        // measurement pass zips these against the `frameprof:` windows exactly as it does the
        // settings pair. NOTE the arm is reported even while the sheet is open — the two arms answer
        // the same question independently, and a reader needs to know which one is holding the burst.
        // v0.8.178 (W4): three states, three sentences. A measurement pass has to be able to read
        // WHICH one held a given `frameprof:` window — "engaged" was ambiguous the moment the gate
        // gained a park.
        //
        // ── v0.8.178 (W4 tail): KEYED ON THE EFFECTIVE GATE, AND SEEDED RATHER THAN ASSUMED ──────
        // Two fixes, both about the log telling the truth. (1) It was keyed on a second evaluation
        // with the sheet forced out, so an open sheet printed "PARKED" and the park's three
        // behaviour claims while the app was actually in row 1's `Pace` with dispatch and the drain
        // running free — the reader would have attributed the sheet's dropped frames to a park that
        // was not in force. It reports the arm that ACTUALLY answered now. (2) The edge cell was
        // seeded to `Full`, but boot seeds both clocks to `now`, so the first tick answers `Pace`
        // and the log opened every session by announcing a Full→Pace transition that never
        // happened. `None` = "no state observed yet": the first tick records, and says nothing.
        //
        // v0.8.178 (W4 tail 2): keyed on the ROW, not the state. Three of the six rows answer
        // `Pace`, so a sheet closing onto a live browse and that browse then stopping is three real
        // posture changes and zero changes of the state — keyed on the state the log printed
        // nothing across all of it and left a line standing whose named reason had stopped being
        // true two changes earlier.
        // v0.8.179 (W4 wave-2 tail): keyed on the ROW **and the fast tier's hold**, because the row
        // alone stopped naming one posture the moment that hold gained its tail term. `Tail` with
        // the input clock newer holds this tier; `Tail` with the motion clock newer frees it; both
        // are `GateArm::Tail`, and the two lines say opposite things about `dec=`/`up=`. Keyed on
        // the arm alone the log would have printed "the fast tier runs free" over an inspection
        // pause that was holding it — the wave-1 tail's finding, one wave later.
        //
        // ── v0.8.196 (WAVE 2, §D): …AND THE QUIET WINDOW THE FIELD LOG ASKED FOR. ────────────────
        // On the owner's laptop the two rows that alternate at browse cadence — `Efficiency` (the
        // posture's promotion of `Quiet`) and `Browse` (a live browse's motion gap) — answer the SAME
        // gate and describe the SAME behaviour, and the arm-keyed edge printed 30+ lines in 20 s. The
        // key stays the arm (v0.8.178's finding is not in doubt); what is new is that an arm change
        // which leaves the GATE and the fast-tier HOLD alone prints at most once per
        // `EFFICIENCY_LOG_QUIET_MS`, and the ones it swallows are counted onto the next line that
        // does print. A behaviour change still prints AT ONCE. The decision is a pure table
        // (`support::posture_log_decision`); this site only performs it.
        let key = (publish_arm, holds.gesture);
        match support::posture_log_decision(
            interact_gate_on.get(),
            key,
            pg_last_print.get().map(|t| now.duration_since(t).as_millis() as u64),
            pg_suppressed.get(),
        ) {
            support::PostureLogAction::Nothing => {}
            support::PostureLogAction::Seed => interact_gate_on.set(Some(key)),
            support::PostureLogAction::Hold => {
                interact_gate_on.set(Some(key));
                pg_suppressed.set(pg_suppressed.get().saturating_add(1));
            }
            support::PostureLogAction::Print(swallowed) => {
                interact_gate_on.set(Some(key));
                pg_suppressed.set(0);
                // v0.8.196 fix tail (skeptic A, O3): the tally names the TRUE AGE of what it
                // summarises, so it is read BEFORE the clock is re-stamped.
                let age = pg_last_print.get().map(|t| now.duration_since(t).as_millis() as u64);
                pg_last_print.set(Some(now));
                log_event(&format!(
                    "{}{}",
                    support::publish_gate_posture_line(publish_arm, holds.gesture),
                    support::posture_log_tally(swallowed, age)
                ));
            }
        }
        // …read straight back out, so "already serving" is ONE fact with ONE producer.
        support::derive_ask(derive_c, c_serves.get())
}

// Keep the original frame calls and their borrowed arguments together.
fn prefetch_detail(
    frame: &Frame<'_>,
    view: window_state::View<'_>,
    now: Instant,
    thumbnail_startup_hold: bool,
    det_ahead: usize,
    det_behind: usize,
    wanted_cap: usize,
    zoom_sharp_disp: bool,
    costly_c: bool,
    derive_ask: bool,
    publish_gate: support::PublishGate,
) {
        let c = view.current;
        let len = view.len;
        let gen_now = view.generation;
        let shots_now = view.shots;
        let local = frame.shared.render.local();
        let upload_job_tx = &frame.shared.render.cells.upload_job_tx;
        let req_tx = &frame.shared.render.cells.req_tx;
        let l2_hits = &local.l2_hits;
        let det_sent = &frame.shared.render.cells.detail.sent;
        let det_last_nav = &local.det_last_nav;
        let det_nav_rate = &local.det_nav_rate;
        let last_full_publish = &local.last_full_publish;
        let l2_t = &frame.shared.render.cells.l2;
        let detail_t = &frame.shared.render.cells.detail;
        let det_epoch_t = &frame.shared.render.cells.det_epoch;
        let det_busy_t = &frame.shared.render.cells.det_busy;
        let detail_dim_atomic_t = &frame.shared.render.cells.detail_dim_atomic;
        let ram_l2_t = &frame.shared.render.cells.ram_l2;
        let detail_sched_t = &frame.shared.render.cells.detail_sched; // v0.7.9 Lever 2 gate (read per landing)
        let upload_zoom_sharp_t = &frame.shared.render.cells.upload_zoom_sharp; // v0.7.9: mirror zoom-sharp for the upload thread
        let det_awaited_t = &frame.shared.render.cells.det_awaited;
        let raw_t = &frame.shared.render.cells.raw_mode;
        let scr_t = &frame.shared.navigation.scrubbing;
        let lm_t = &frame.shared.navigation.last_motion;
        let nav_dir_t = &frame.shared.navigation.nav_dir;
        let rot_t = &frame.shared.photos.rot;
        let film_t = &frame.shared.thumbnails.film;
        let compare_t = &frame.shared.comparison.compare;
        let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
        let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;
        let film_dragging_t = &frame.shared.filmstrip.film_dragging;
        let output_gamut_t = &frame.shared.display_colour.output_gamut;

        // 6b) full-res-first prefetch (see fn doc above). §43: the zoomed always-sharp browse is
        // paced by THIS tier, so the mode bypasses the scrub/settle gates inside (zoom_sharp).
        // `zoom_sharp_disp` is computed ONCE above (the interactive duck reads it too, v0.8.114) and
        // mirrored to the upload thread here (Lever 1 falls back to arrival order while it's live,
        // so the paced detail display path is never preempted by fast frames).
        upload_zoom_sharp_t.store(zoom_sharp_disp, Ordering::Relaxed);
        step_prefetch_detail(
            c, len, now, if thumbnail_startup_hold { 0 } else { det_ahead }, if thumbnail_startup_hold { 0 } else { det_behind },
            wanted_cap, // v0.8.182: the list may not outrun the cache — see the truncate in the step
            zoom_sharp_disp,
            costly_c, // v0.8.123 (I2)
            scr_t, film_dragging_t, lm_t, det_busy_t,
            nav_dir_t, detail_t, compare_t, cmp_a_idx_t, cmp_b_idx_t,
            det_sent, req_tx, derive_ask, det_last_nav,
            detail_sched_t.load(Ordering::Relaxed), det_nav_rate,
            gen_now,
            detail_dim_atomic_t.load(Ordering::Relaxed),
            ram_l2_t.load(Ordering::Relaxed),
            l2_t,
            l2_hits,
            output_gamut_t,
            det_epoch_t,
            upload_job_tx,
            rot_t,
            // v0.8.172 (G9): the settings-sheet publish pace, applied at ENQUEUE for the RAM serve.
            // The SAME two values `step_upload_detail` is handed below.
            // v0.8.176 (W2): …and "the SAME two values" is why this one moves with it. A RAM serve
            // stages ~19.7 MB on Slint's own queue exactly like a decoded frame.
            // v0.8.178 (W4): the same gate ALSO holds this step's speculative DISPATCH while it
            // answers `Park` — see the hold at the ask site.
            publish_gate,
            last_full_publish,
            // v1.0.0-rc (round X2 / F1): the awaited-frame mirror. This step runs AFTER the two
            // browse steps, so it reads THIS tick's answer — for both of its holds, the RAM serve's
            // publish gate and the dispatch hold.
            det_awaited_t,
            // The cloud-only round: the notes, and the file this tier reads (the RAW in RAW mode).
            shots_now, raw_t.load(Ordering::Relaxed), &film_t.cloud_skipped,
        );
}

// Keep the original frame calls and their borrowed arguments together.
fn roi_single(
    frame: &Frame<'_>,
    view: window_state::View<'_>,
    now: Instant,
    dims_req_tx_t: &'_ Sender<(usize, u64)>,
) {
        let c = view.current;
        let len = view.len;
        let gen_now = view.generation;
        let detail_cap_t = &frame.shared.render.cells.detail_cap;
        let roi_max_t = &frame.shared.render.cells.roi_max;
        let roi_ss_t = &frame.shared.render.cells.roi_ss;
        let roi_t = &frame.shared.render.cells.roi;
        let gif_animated_t = &frame.shared.render.cells.gif_animated;
        let roi_settle_t = &frame.shared.render.cells.roi_settle;
        let last_view_t = &frame.shared.render.cells.last_view;
        let roi_busy_t = &frame.shared.render.cells.roi_busy;
        let roi_decode_ms_t = &frame.shared.render.cells.roi_decode_ms;
        let roi_req_tx_t = &frame.shared.render.cells.roi_req_tx;
        let app = frame.app;
        let raw_t = &frame.shared.render.cells.raw_mode;
        let scr_t = &frame.shared.navigation.scrubbing;
        let lm_t = &frame.shared.navigation.last_motion;
        let rot_t = &frame.shared.photos.rot;
        let meta_t = &frame.shared.photos.meta;
        let compare_t = &frame.shared.comparison.compare;

        // 6c) adaptive hi-res (zoomed region) for the single view (see fn doc above).
        // v0.8.31 (§64): the ROI-tier stores (src, tiles, region, failed) collapse to one `&roi_t`
        // (&RoiZoom); the gesture/handshake handles (last_view, roi_settle, roi_busy, roi_req_tx) + the
        // budget tier (detail_cap, roi_max, roi_ss) stay individual params.
        step_roi_single(
            app, c, len, now, gen_now, scr_t, compare_t, last_view_t, roi_settle_t,
            lm_t, // fix round 2 (CS-77): a zoom decode waits until the photo has stopped
            roi_decode_ms_t[0].load(Ordering::Relaxed), // …for half its last decode, at most 150 ms
            roi_t, &meta_t.dims_requested, dims_req_tx_t, roi_busy_t,
            roi_req_tx_t, detail_cap_t, roi_max_t, frame.shared.render.cells.vram_target.get().detail,
            roi_ss_t, raw_t.load(Ordering::Relaxed),
            gif_animated_t, // no hi-res overlay over an animated GIF
            rot_t, view.shots,
        );
}

// Keep the original frame calls and their borrowed arguments together.
fn roi_compare(
    frame: &Frame<'_>,
    view: window_state::View<'_>,
    now: Instant,
    dims_req_tx_t: &'_ Sender<(usize, u64)>,
) {
        let len = view.len;
        let gen_now = view.generation;
        let detail_cap_t = &frame.shared.render.cells.detail_cap;
        let roi_max_t = &frame.shared.render.cells.roi_max;
        let roi_ss_t = &frame.shared.render.cells.roi_ss;
        let roi_t = &frame.shared.render.cells.roi;
        let roi_settle_t = &frame.shared.render.cells.roi_settle;
        let last_view_t = &frame.shared.render.cells.last_view;
        let roi_busy_t = &frame.shared.render.cells.roi_busy;
        let roi_decode_ms_t = &frame.shared.render.cells.roi_decode_ms;
        let roi_req_tx_t = &frame.shared.render.cells.roi_req_tx;
        let app = frame.app;
        let raw_t = &frame.shared.render.cells.raw_mode;
        let scr_t = &frame.shared.navigation.scrubbing;
        let lm_t = &frame.shared.navigation.last_motion;
        let rot_t = &frame.shared.photos.rot;
        let meta_t = &frame.shared.photos.meta;
        let compare_t = &frame.shared.comparison.compare;
        let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
        let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;

        // 6d) compare ROI: per-half hi-res tiles for both halves (see fn doc above).
        step_roi_compare(
            app, len, now, gen_now, scr_t, compare_t, last_view_t, roi_settle_t,
            lm_t, // fix round 2 (CS-77): the same in Compare
            roi_decode_ms_t[1].load(Ordering::Relaxed),
            cmp_a_idx_t, cmp_b_idx_t, roi_t, &meta_t.dims_requested, dims_req_tx_t,
            roi_busy_t, roi_req_tx_t, detail_cap_t, roi_max_t, roi_ss_t, raw_t.load(Ordering::Relaxed),
            rot_t, view.shots,
        );
}

// Keep the original frame calls and their borrowed arguments together.
pub(crate) fn gif_advance(
    frame: &Frame<'_>,
    view: window_state::View<'_>,
    now: Instant,
    zoomed: bool,
    pumps: &'_ Pumps,
) -> bool {
        let c = view.current;
        let gen_now = view.generation;
        let shots_now = view.shots;
        let shown_t = &frame.shared.render.cells.shown;
        let shown_standin_t = &frame.shared.render.cells.shown_standin;
        let gif_animated_t = &frame.shared.render.cells.gif_animated;
        let det_epoch_t = &frame.shared.render.cells.det_epoch;
        let app = frame.app;
        let dims_t = &frame.shared.render.cells.shown_dims;
        let rc_t = &frame.shared.render.cells.photo_count;
        let compare_t = &frame.shared.comparison.compare;
        let output_gamut_t = &frame.shared.display_colour.output_gamut;
        let gif_player_t = &pumps.gif.gif_player;
        let gif_inflight_t = &pumps.gif.gif_inflight;
        let gif_req_tx_t = &pumps.gif.gif_req_tx;
        let gif_res_rx = &pumps.gif.gif_res_rx;

        // 6e) animated GIF (formats batch F2): advance + present the current frame when the current shot
        // is a playable GIF — it OWNS the stage (step_display then no-ops). Frozen while zoomed (ROI
        // reflects the shown frame) and yields to the static first-frame path in compare. The one-time
        // decode + sRGB→output-gamut bake run on the falcon-gif worker, so this never stalls the tick;
        // the live gamut index rides in so a mid-playback switch invalidates the baked store (v0.8.56).
        step_gif_advance(
            app, c, gen_now, output_gamut_t.load(Ordering::Relaxed), now, shots_now, gif_player_t,
            gif_inflight_t, gif_req_tx_t, gif_res_rx,
            compare_t.get(), zoomed, shown_t, dims_t, shown_standin_t, rc_t,
            gif_animated_t, // v0.8.187 (W6): where the lane records what only it can know
            det_epoch_t,
        )
}

// Keep the original frame calls and their borrowed arguments together.
fn verified_gif_rotations(frame: &Frame<'_>, view: window_state::View<'_>) {
        let gen_now = view.generation;
        let shots_now = view.shots;
        let gif_animated_t = &frame.shared.render.cells.gif_animated;
        let app = frame.app;
        let rot_t = &frame.shared.photos.rot;
        let meta_t = &frame.shared.photos.meta;
        let notif_pending_t = &frame.shared.notices.pending;
        let rot_invalidate_t = frame.shared.rotation.invalidator(); // v0.8.187 (X2): the frozen-delta clear evicts like a manual rotate
        let undo_stack_t = &frame.shared.transfers.undo_stack;
        let toast_counts_unread_t = &frame.shared.notices.toast_counts_unread;
        let toast_left_t = &frame.shared.notices.toast_left;
        let scanned_dir_t = &frame.shared.folder_opening.memory.scanned_dir;

        // ── v0.8.187 (X2): A DELTA THE REFUSAL WOULD OTHERWISE FREEZE ───────────────────────
        //
        // W6 stops NEW rotations of an animated GIF. It says nothing about the ones already
        // recorded — and there are two reachable sources of those: every delta written by a build
        // before this one (the deltas persist in the folder's JSON, by NAME, for ever), and any
        // written through the window X1 closed. Left alone, such a delta is now UNREACHABLE: the
        // filmstrip tile, the EXIF dimensions and the web export all honour it, the stage never
        // does, and the one control that could undo it — rotating back — is exactly what the app
        // now refuses. A frozen state with no way out is ledger L43's whole subject.
        //
        // So the moment the truth ARRIVES for an index (from the playback lane here, or from X1's
        // bounded probe at the rotate chokepoint), a non-zero delta on that shot is cleared and the
        // clearing is SAID. `take_proven_animated` drains once per index per folder, so this fires
        // exactly once and never on a shot that was already known.
        {
            let newly = gif_animated_t.borrow_mut().take_proven_animated(gen_now);
            for idx in newly {
                let Some(shot) = shots_now.get(idx) else { continue };
                if rot_t.delta_of(idx) & 3 == 0 {
                    continue; // nothing frozen — the common case, and it costs one map lookup
                }
                let name = shot.name.clone();
                rot_t.set_delta(&rot_t.key(&name), idx, 0);
                // The same eviction the manual rotate paths run: the tiles, the EXIF dims row and
                // the present record all baked the delta that has just gone.
                rot_invalidate_t(idx);
                meta_t.exif_built.set(None);
                frame.shared.photo_marks.commands.note_rotation_change();
                // Prune the undo stack's entries for this shot too — a Ctrl+Z that put the frozen
                // delta BACK would re-create the state this block exists to end.
                {
                    let mut st = undo_stack_t.borrow_mut();
                    // v1.0.0-rc (item 27): a grouped rotation HOLDING this name is dropped WHOLE, not
                    // trimmed — a Ctrl+Z that restored four of five turns would leave a state the
                    // photographer never made, with no second press to finish it (see `UndoEntry::BulkRot`).
                    // v1.0.0-rc TAIL (skeptic R2): the closure moved to `support::act_turns_name`,
                    // for the reason stated there — an inline predicate is one no row can call.
                    st.undo.retain(|a| !support::act_turns_name(a, &name));
                    st.redo.retain(|a| !support::act_turns_name(a, &name));
                }
                log_event(&format!(
                    "rotate: cleared the frozen manual rotation on #{idx} ({name}) — proved an animated GIF"
                ));
                say_edit_result(
                    app, toast_counts_unread_t, toast_left_t, notif_pending_t,
                    &scanned_dir_t.borrow(), i18n::tr(support::ANIMATED_ROTATE_RESET), 6_000, None,
                );
            }
        }
}

// Keep the original frame calls and their borrowed arguments together.
fn display(frame: &Frame<'_>, view: window_state::View<'_>, gif_active: bool) {
        let c = view.current;
        let gen_now = view.generation;
        let shots_now = view.shots;
        let detail_cap_t = &frame.shared.render.cells.detail_cap;
        let shown_t = &frame.shared.render.cells.shown;
        let shown_standin_t = &frame.shared.render.cells.shown_standin;
        let detail_t = &frame.shared.render.cells.detail;
        let roi_t = &frame.shared.render.cells.roi;
        let det_epoch_t = &frame.shared.render.cells.det_epoch;
        let app = frame.app;
        let dims_t = &frame.shared.render.cells.shown_dims;
        let rc_t = &frame.shared.render.cells.photo_count;
        let scr_t = &frame.shared.navigation.scrubbing;
        let pan_carry_t = &frame.shared.navigation.pan_carry; // zoom persistence (v0.3.50)
        let rot_t = &frame.shared.photos.rot;
        let meta_t = &frame.shared.photos.meta;
        let fast_t = &frame.shared.thumbnails.fast;
        let film_t = &frame.shared.thumbnails.film;
        let compare_t = &frame.shared.comparison.compare;
        let preview_landing_t = &frame.shared.folder_opening.rereads.preview_landing;

        // 7) display: prefer full-res when cached + not fast-scrubbing (see fn doc above).
        // G1: presents a thumb stand-in when neither tier holds c yet, and publishes the
        // photo-ready / cur-loading / stage-stale signals the interaction + cull gates read.
        let quick_oom = fast_t.memory.lock().unwrap_or_else(|e| e.into_inner()).contains(&(gen_now, c));
        step_display(
            app, &fast_t.camera, c, gen_now, shots_now, scr_t, &detail_t.cache, &fast_t.cache, shown_t, dims_t,
            shown_standin_t, rc_t, &film_t.thumbs, &fast_t.failed, &detail_t.failed,
            (quick_oom,
             detail_t.refused.borrow().get(&(c, det_epoch_t.load(Ordering::Relaxed))) == Some(&falcon_decode::DecodeError::Oom)), &meta_t.cloud_tagged, pan_carry_t,
            gif_active, rot_t, det_epoch_t, preview_landing_t,
            |idx, shot| roi_t.browse_aspect(idx, shot, rot_t, app.get_raw_mode(), film_t, (&detail_t.cache, detail_cap_t.get())),
        );
        let sharp_log = &frame.shared.render.local().sharp_browse_log;
        if support::diagnostic_logging_enabled() && navigation::zoom_sharp_active(app) && !gif_active {
            let on_stage = shown_t.borrow().filter(|&(id, full, _)| id == c && full).map(|(id, _, _)| id);
            let awaited = usize::try_from(frame.shared.render.cells.det_awaited.load(Ordering::Relaxed)).ok();
            if let Some(line) = sharp_log.borrow_mut().observe(gen_now, on_stage, awaited, Instant::now()) {
                log_event(&line);
            }
        } else if sharp_log.borrow().shown.is_some() || sharp_log.borrow().waiting.is_some() {
            *sharp_log.borrow_mut() = SharpBrowseLog::default();
        }
        publish_detail_badge(app, detail_t, c, *scr_t.borrow(), compare_t.get(), gif_active);
}

pub(crate) fn publish_detail_badge(
    app: &MainWindow,
    detail: &DetailTier,
    current: usize,
    scrubbing: bool,
    compare: bool,
    gif_active: bool,
) {
    let cached = detail.cache.borrow().contains_key(&current);
    let failed = detail.failed.borrow().contains(&current);
    // The 1:1 badge claims true sharpness only when the full-res DETAIL frame is what is shown
    // (settled and cached), never over the upscaled browsing picture or the camera's stored
    // picture: amber "Loading…" otherwise (badge markup).
    app.set_detail_live(!scrubbing && cached);
    // The badge's QUIET word at Fit, through the pure predicate. Two of its terms are borrowed
    // rather than re-derived, deliberately (a third spelling of one question is a third answer):
    // `cur-unsupported` is `step_display`'s own term, published by the step that computes it, and
    // `gif_active` is what `step_gif_advance` returned this tick. On a GIF tick `step_display`
    // returns before it refreshes `cur-unsupported`, so that read can be one shot stale there;
    // it cannot matter, because `gif_active` is the term that answers first.
    app.set_detail_pending(support::detail_pending(
        scrubbing, gif_active, app.get_cur_unsupported(), cached, failed,
    ));
    // A STUCK full-res or RAW decode failure on the current single-view shot: the stage is showing
    // a soft browsing picture, so say so (the tap-to-retry pill) and never pass it off as the 1:1.
    // Only when settled (not mid-scrub) and not in Compare, which publishes its own failure state
    // for the focused half.
    app.set_detail_failed(!scrubbing && !compare && failed && !cached);
}

// Keep the original frame calls and their borrowed arguments together.
fn upload_notices(frame: &Frame<'_>, now: Instant) {
        let upload_degraded_t = &frame.shared.render.cells.upload_degraded; // D4: drained into the events centre
        let notif_pending_t = &frame.shared.notices.pending;

        // D4 (W4): surface upload-thread degradations in the events centre — they were log-only
        // (silent to the user). swap(0) → each occurrence notifies once, no per-tick cost.
        {
            let d = upload_degraded_t.swap(0, Ordering::Relaxed);
            if d != 0 {
                let mut p = notif_pending_t.borrow_mut();
                if d & 1 != 0 {
                    p.push(NotifEntry::warn(
                        i18n::tr("GPU YUV convert unavailable — full-res frames use the standard upload path (same quality, slightly slower)."),
                        now,
                    ));
                }
                if d & 2 != 0 {
                    p.push(NotifEntry::warn(
                        i18n::tr("A frame upload crashed and was skipped — the photo reloads automatically."),
                        now,
                    ));
                }
            }
        }
}

// Keep the original frame calls and their borrowed arguments together.
fn cloud_landed(frame: &Frame<'_>, view: window_state::View<'_>) {
        let gen_now = view.generation;
        let shots_now = view.shots;
        let cloud_retry_t = &frame.shared.render.cells.cloud_retry; // v0.8.183 (W7): the sweep's attempt + backoff ledger
        let shots_t = &frame.shared.photos.shots;
        let meta_t = &frame.shared.photos.meta;
        let film_t = &frame.shared.thumbnails.film;
        let thumb_gen_t = &frame.shared.thumbnails.thumb_gen;

        // 8b-i) 2026-10-28 (the cloud-only round, design 6): a photo on screen whose frame landed this
        // tick may have just been downloaded by viewing it — its cloud notes and scan tag are
        // re-checked (metadata only), so its tile turns into the picture (owner answer 2).
        cloud_sweep::step_cloud_landed_with(
            gen_now, shots_now, film_t, shots_t, &meta_t.cloud_tagged, cloud_retry_t, thumb_gen_t,
            falcon_decode::file_is_cloud_placeholder,
        );
}

// Keep the original frame calls and their borrowed arguments together.
fn cloud_retry(
    frame: &Frame<'_>,
    view: window_state::View<'_>,
    now: Instant,
    strip_window: (i64, usize),
    thumb_keep: &'_ [usize],
) {
        let c = view.current;
        let gen_now = view.generation;
        let shots_now = view.shots;
        let local = frame.shared.render.local();
        let last_cloud_sweep = &local.last_cloud_sweep;
        let eff_win = &local.eff_win;
        let detail_t = &frame.shared.render.cells.detail;
        let roi_t = &frame.shared.render.cells.roi;
        let cloud_retry_t = &frame.shared.render.cells.cloud_retry;
        let shots_t = &frame.shared.photos.shots;
        let meta_t = &frame.shared.photos.meta;
        let fast_t = &frame.shared.thumbnails.fast;
        let film_t = &frame.shared.thumbnails.film;
        let thumb_gen_t = &frame.shared.thumbnails.thumb_gen;

        // 8b) v0.8.24 (D3): cloud-placeholder retry sweep (~30 s; free on local folders via the is_empty
        // gate — see step_cloud_retry_with). Clears the per-session failure latches of tagged shots so an
        // offline/paused OneDrive placeholder isn't a permanent dead-end, and drops the tag on hydration.
        // The cloud-only round: …and re-checks the notes of photos on screen or near the current one,
        // so a file downloaded outside Falcon comes back within about 30 s.
        let sweep_pin = film_t.pinned.borrow();
        let (sweep_pa, sweep_pb) = eff_win.get();
        let sweep_near = |i: usize| {
            sweep_pin.contains(&i)
                || (i as i64 >= strip_window.0 && (i as i64) < strip_window.0 + strip_window.1 as i64)
                || thumb_keep.iter().any(|&k| i.abs_diff(k) <= 1)
                || (i + sweep_pb >= c && i <= c + sweep_pa)
        };
        step_cloud_retry_with(
            now, gen_now, shots_now,
            // v1.0.0-rc TAIL (skeptic B, Y2): the swappable shot list itself, so a placeholder that
            // has ARRIVED can be re-classified from its bytes in place. Without it the sweep clears
            // the latches every 30 s and every tier re-fails as whatever the NAME said, for ever.
            shots_t,
            &meta_t.cloud_tagged, last_cloud_sweep,
            &fast_t.failed, &detail_t.failed, &film_t.failed, &roi_t.failed, &meta_t.dims_requested,
            // v0.8.183 (W7): the per-shot attempt + backoff ledger the sweep now honours. It is NOT a
            // PerShotMeta store — it landed on the trunk after the v0.9.4 fold — so it keeps its own handle.
            cloud_retry_t,
            cloud_sweep::CloudSweep { notes: &film_t.cloud_skipped, c, near: &sweep_near, thumb_gen: thumb_gen_t },
            falcon_decode::file_is_cloud_placeholder,
        );
        drop(sweep_pin);
}

// Keep the original frame calls and their borrowed arguments together.
fn l2_pressure(
    frame: &Frame<'_>,
    view: window_state::View<'_>,
    now: Instant,
    holds: &'_ FastHolds,
) {
        let c = view.current;
        let len = view.len;
        let local = frame.shared.render.local();
        let l2_pressure_at = &local.l2_pressure_at;
        let l2_t = &frame.shared.render.cells.l2;
        let det_awaited_t = &frame.shared.render.cells.det_awaited;
        let fast_t = &frame.shared.thumbnails.fast;
        let compare_t = &frame.shared.comparison.compare;
        let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
        let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;

        // 9a) v0.7.7 stage 2: the L2 RAM-pressure controller (~1 s cadence; transitions logged,
        // silent in steady state — on a big-RAM box this never fires). Anchored on `c` so a
        // pressure eviction keeps the visible neighbourhood, like every other L2 eviction.
        // v0.8.181 (pre-merge review): …and the fast tier's hold, which is the ONE thing in this app
        // that deliberately holds decoded RAM back for the length of a gesture. The controller may
        // shed against it; it may not spend the irreversible step on it. Only the gesture
        // input applies here; a memory pause must still allow the cache's final Disable step.
        // v1.0.0-rc (FIX 2026-09-07, round X1 / F2): …and the fast tier's EXPLICIT SET, because a
        // pressure shed evicts by distance from `c` exactly as the deposit path does, and the
        // frames the user asked for are the farthest ones there are. Built here, from the same
        // cells `step_upload_drain` reads, so the two evictions over the one set ask one predicate.
        // v1.0.0-rc (FIX 2026-09-07, round X2 / F1): …and the SEVENTH term, the frame a blocked
        // always-sharp browse is waiting for. Its RAM resident is what the full-res tier's RAM serve
        // publishes into the very map the advance gate is stopped on, so shedding it under pressure
        // turns a 15–40 ms serve into a whole decode of the one frame the browse cannot proceed
        // without.
        let l2_explicit = support::ExplicitSet::new(
            c,
            compare_t.get(),
            cmp_a_idx_t.get(),
            cmp_b_idx_t.get(),
            len,
            fast_t.hover_pin.get(),
            det_awaited_t.load(Ordering::Relaxed),
        );
        step_l2_pressure(
            now, c, l2_pressure_at, l2_t, holds.gesture, &l2_explicit,
            #[cfg(windows)] &frame.shared.thumbnails.film,
        );
}

// Keep the original frame calls and their borrowed arguments together.
fn perf_log(
    frame: &Frame<'_>,
    view: window_state::View<'_>,
    now: Instant,
    cap_eff: &'_ Cell<usize>,
    last_perf_log: &'_ RefCell<Instant>,
    worst_tick_ms: &'_ Cell<u32>,
    worst_tick_step: &'_ Cell<&'static str>,
    fps_t: &'_ Cell<u32>,
    pfr_t: &'_ Cell<u32>,
    fast_decodes_t: &'_ AtomicUsize,
    frost_misses_t: &'_ AtomicUsize,
) {
        let c = view.current;
        let local = frame.shared.render.local();
        let fast_uploads = &local.fast_uploads;
        let l2_hits = &local.l2_hits;
        let drain_buf = &frame.shared.thumbnails.fast.drain_buf;
        let eff_win = &local.eff_win;
        let pf_win = &local.pf_win;
        let fast_budget_t = &frame.shared.render.cells.fast_budget;
        let l2_t = &frame.shared.render.cells.l2;
        let fast_t = &frame.shared.thumbnails.fast;

        step_perf_log(
            c, now, last_perf_log, fast_uploads, worst_tick_ms, worst_tick_step, &fast_t.pump, &fast_t.cache, drain_buf,
            // v0.8.157 (§5) + v0.8.160 (P1): the cap the PREFETCH STEP derived and spent, not the
            // boot constant and not a call-site re-composition — the `costly=N/CAP` field must name
            // the cap that actually governed the window, or a lever-tightened run prints a
            // denominator no admission ever used (and an UNGOVERNED folder prints one that never
            // applied to it).
            fps_t, pfr_t, eff_win, pf_win, cap_eff.get(), fast_budget_t, frame.shared.glass.rebuilds(), fast_decodes_t,
            frost_misses_t,
            l2_t, l2_hits,
            || frame.shared.cache_meter_reading().map(|reading| {
                (reading, frame.app.get_cache_len_before(), frame.app.get_cache_len_after())
            }),
        );
}

// Keep the original frame calls and their borrowed arguments together.
fn upload_focus(frame: &Frame<'_>, gen_t: &'_ AtomicU64) {
        let upload_focus_t = &frame.shared.render.cells.upload_focus; // v1.0.6: the displayed (generation, photo), published each tick
        let app = frame.app;
        let cur_t = &frame.shared.photos.current;

        *upload_focus_t.lock().unwrap_or_else(|e| e.into_inner()) =
            (!app.get_compare()).then(|| (gen_t.load(Ordering::Relaxed), *cur_t.borrow()));
}

        // Stage 5 (15 November 2026): "release everything on the upload thread now and wait for its
        // answer" (`support::release_uploads_now`, at most `RELEASE_BOUND`), for the two steps that must
        // not go on, or log, before the memory is really free: the background release just below and
        // the out-of-memory recovery further down.
// Keep the original frame calls and their borrowed arguments together.
pub(crate) fn release_staging(frame: &Frame<'_>) {
    release_upload_memory(&frame.shared.render.cells);
}

fn release_upload_memory(cells: &Cells) {
    let answer = support::release_uploads_now(&cells.upload_job_tx, &cells.gpu_lost, &cells.stage_release,
        support::RELEASE_BOUND);
    if !matches!(answer, support::ReleaseAnswer::Done(_)) {
        log_event(&format!("upload staging: asked to give everything back now, answer {answer:?}"));
    }
}

pub(crate) fn start_derive(
    tx: &std::sync::mpsc::SyncSender<Decoded>,
    film: &Film,
    frost_thumb: &Arc<AtomicBool>,
    frost_misses: &Arc<AtomicUsize>,
    async_blur: &Arc<AtomicBool>,
    generation: &Arc<AtomicU64>,
    fast: &FastTier,
    derive_rx: Receiver<support::DeriveJob>,
) {
    // ── v0.8.115: the DERIVE worker (DERIVE-DON'T-DECODE) ──
    // ONE thread, one job at a time, and it never decodes anything. It takes the master the detail
    // tier has just decoded and reduces it to the fast tier's own frame (`derive_fast_rgba`), builds
    // the same frosted-blur mip the pool builds (`support::fast_blur_mip`), and sends the result
    // down the SAME `Decoded` channel the pool sends on — so the frame is buffered, uploaded,
    // colour-managed on the GPU, cached and deposited into the RAM L2 by exactly the code that
    // handles a decoded one. Nothing downstream of this line knows the difference, which is the
    // property the whole path rests on.
    //
    // WHY A THREAD OF ITS OWN rather than in-line on the detail worker (MEASURED on this box, 48 MP
    // master): the reduction costs ~160 ms and the copy that gets it here costs ~52 ms. In-line, the
    // 160 ms lands BEFORE the colour transform and therefore before the sharp frame the user is
    // waiting on, and it extends the single detail worker's cycle by the same amount — on a browse
    // that is already asking for shots faster than the worker can serve them, that is the difference
    // between meeting the round's latency target and missing it. Here it costs the copy only.
    //
    // WHY NOT THE DECODE POOL: the pool's queue is the single most audited structure in this epic
    // (the cap, the marks, the pop hand-off), and a second job flavour in it would put every one of
    // those invariants back in play for a job that is not a decode and is not rationed.
    //
    // ── v0.8.172 (G4): A SECOND PRODUCER, AND THE ONE SENTENCE THAT HAD TO CHANGE WITH IT ────────
    //
    // The FAST POOL's one-decode arm now hands its master here too, so this thread produces the
    // scrub frame for both tiers' masters instead of one. Its CONTRACT with the detail tier is
    // untouched: the channel is still a rendezvous (capacity 0, so at most one ~186 MB copy is ever
    // alive), the detail worker still `try_send`s and still never blocks, and a refused detail derive
    // is still a skipped derive that self-heals.
    //
    // v0.8.173 (H10) — BUT ITS AVAILABILITY IS NOT UNTOUCHED, and v0.8.172's "duties untouched" read
    // as though it were. This thread does one job at a time. On a one-decode folder the fast pool is
    // feeding it up to `cap_eff` masters at ~30–60 ms of reduction each, so a detail-tier `try_send`
    // that used to meet an idle worker can now meet a busy one and be refused — that shot goes
    // without its banked scrub copy and a later scrub over it decodes normally.
    //
    // WHY IT IS ACCEPTED RATHER THAN QUEUED: the two are mostly exclusive by posture. The detail
    // derive exists because `derive_c_fast_frame` suppressed the fast decode, which is a COSTLY-lane
    // behaviour; a folder the hardware lane is SERVING is CHEAP, and on a CHEAP folder the tick does
    // not suppress, so there is nothing for the detail tier to ask for. Where they do overlap (the
    // transition, and a per-file WIC decline inside a serving folder) the cost is one unbanked scrub
    // frame, and it self-heals on the next ask. "Mostly" is a claim, so it is instrumented rather
    // than asserted: `support::note_derive_refused` counts every refusal and the `perf:` line prints
    // `dref=` when there are any.
    //
    // v0.8.115's note ended "One plain channel and one thread cannot touch the pump at all", and
    // that is no longer true — deliberately, for one case. A one-decode job's id WAS popped off the
    // pump, and the pool worker returned `true` (SENT) on the strength of a frame this thread has
    // promised to produce. If this thread then produces none — a panic in the resampler, or a folder
    // swap racing the hand-off — nobody clears `inflight`, and that id becomes permanently invisible
    // to the prefetch for the rest of the folder. So the two non-sending exits settle the marks
    // exactly as the pool worker's own `!matches!(res, Ok(true))` arm does. A DETAIL-tier job still
    // touches nothing: its id was never in the pump.
    {
        let tx = tx.clone();
        let frost_map = film.frost.clone();
        let frost_thumb = frost_thumb.clone();
        let frost_misses = frost_misses.clone();
        let async_blur = async_blur.clone();
        let generation = generation.clone();
        let pump_d = fast.pump.clone();
        std::thread::spawn(move || {
            while let Ok(job) = derive_rx.recv() {
                let id = job.id;
                let ticket = job.ticket.clone();
                let original_gen = job.gen;
                // v0.8.172 (G4): the three things the LOG needs that the produced frame cannot
                // answer, read before the job moves. `want`/`sup` are the scrub tier's own ask —
                // the near-stop frame is stamped at the MASTER's bucket, so reading them back off
                // the frame would print the master's number as the scrub tier's ask.
                let pumped = matches!(job.src, support::DeriveSource::OneDecode { .. });
                let (want, sup) = (job.dim, job.sup);
                // Same discipline as every other worker: a panic in the resampler on a pathological
                // buffer must not kill the thread (that would silently stop every later derive and
                // leave the browse with no scrub cache at all, with nothing in the log to say so).
                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> bool {
                    // The folder may have swapped while this job was being handed over. The tick's
                    // gen guard would drop the frame at the drain anyway; checking here just avoids
                    // paying the reduction for a frame nobody can use.
                    if ticket.destination(job.gen,id).is_none_or(|(gen,_)| generation.load(Ordering::Relaxed) != gen) {
                        return false;
                    }
                    // v0.8.116 (R4): the reduction, the mip and the STAMPS live in
                    // `support::derive_frame` — the frame's "indistinguishable from a decoded one"
                    // contract is the whole of this path, and inside this closure no test could reach
                    // it. The worker keeps what is genuinely its own: the gen guard above, the panic
                    // recovery around it, the log line, and the send.
                    let (frame, derive_ms) = support::derive_frame(
                        job,
                        &frost_map,
                        frost_thumb.load(Ordering::Relaxed),
                        &frost_misses,
                        async_blur.load(Ordering::Relaxed),
                    );
                    let (w, h) = (frame.w, frame.h);
                    // NOT `note_decode`, and NOT `fast_decodes`. No decode happened HERE. Feeding
                    // this span into the cost classification would be actively harmful: a ~160 ms
                    // sample filed as a "fast HEIC decode" is four times under FAST_COST_RELAX_MS, so
                    // a browse of derived frames would teach the posture that software HEVC is cheap
                    // and RELAX the runway that exists to contain it. (The one-decode arm's DECODE is
                    // classified where it happened, on the pool worker, before the hand-off.) The one
                    // instrument this path gets is the honest line below.
                    let (mw, mh) = support::l2_master_dims(&frame.l2).unwrap_or((w, h));
                    log_event(&match (pumped, derive_ms) {
                        // v0.8.172 (G7 ii): no reduction ran — the master IS the scrub frame. A
                        // different sentence, because printing the derive line with identical dims
                        // on both sides would claim a Lanczos pass that never happened.
                        (true, None) => support::one_decode_master_line(
                            id,
                            w,
                            h,
                            falcon_decode::fast_decode_target(want, sup),
                        ),
                        (true, Some(ms)) => support::one_decode_derive_line(id, w, h, ms, mw, mh),
                        (false, ms) => support::derive_detail_line(id, w, h, ms.unwrap_or(0)),
                    });
                    tx.send(frame).is_ok()
                }));
                if res.is_err() {
                    log_event(&format!(
                        "fast #{id} derive PANICKED — recovered, frame skipped (the shot simply has \
                         no scrub-tier copy banked; a scrub over it decodes normally)"
                    ));
                }
                // v0.8.172 (G4): the one-decode master's marks, settled here on every path that did
                // not send — because the pool worker has already told the drain a frame is coming.
                if pumped && !matches!(res, Ok(true)) {
                    let mut p = pump_d.0.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some((_,id)) = ticket.destination(original_gen,id) {
                        p.inflight.remove(&id);
                        p.costly_inflight.remove(&id);
                    } // in lockstep with `inflight`, always
                }
            }
        });
    }
}

pub(crate) fn detail_gamut_skip(oom: bool) -> DecodeError {
    if oom { DecodeError::Oom } else { DecodeError::Cancelled }
}

pub(crate) fn start_detail(
    det_tx: &Sender<Detail>,
    dims_res_tx: &Sender<tick::DimsAnswer>,
    shots: &Arc<Mutex<identity::LiveList>>,
    generation: &Arc<AtomicU64>,
    use_nvjpeg: &Arc<AtomicBool>,
    raw_mode: &Arc<AtomicBool>,
    meta: &meta::PerShotMeta,
    det_epoch: &Arc<AtomicU64>,
    det_busy: &Arc<AtomicBool>,
    det_cpu: &Arc<AtomicBool>,
    detail_dim_atomic: &Arc<AtomicU32>,
    output_gamut: &Arc<AtomicU32>,
    cur_atomic: &Arc<AtomicUsize>,
    compare_atomic: &Arc<AtomicBool>,
    detail_ahead_atomic: &Arc<AtomicUsize>,
    det_awaited: &Arc<AtomicI64>,
    yuv_enabled: &Arc<AtomicBool>,
    derive_tx: &std::sync::mpsc::SyncSender<support::DeriveJob>,
    scrub_dim_atomic: &Arc<AtomicU32>,
    fast_super: &Arc<AtomicBool>,
    film: &Film,
    nv: Option<NvjpegContext>,
    cores: usize,
    req_rx: Receiver<crate::photo_flight::SharpRequest>,
) {
    // ── full-res decode worker ──
    // RAW mode (+ the shot has a RAW): true CPU RAW develop. Else: nvJPEG (GPU) when
    // enabled+available, else CPU JPEG. This is the on-stop reference; scrubbing always
    // uses the fast JPG tier (RAW develop is far too slow per frame).
    {
        let det_tx = det_tx.clone();
        let dims_res_tx = dims_res_tx.clone();
        let shots = shots.clone();
        let generation = generation.clone();
        let use_nvjpeg = use_nvjpeg.clone();
        let raw_mode = raw_mode.clone();
        let file_gamuts = meta.file_gamuts.clone();
        let det_epoch = det_epoch.clone();
        let det_busy = det_busy.clone();
        // BRANCH NOTE (v0.8.99 merge): the detail worker already owns a `det_cpu` — the v0.9.1
        // `CpuDecoder` INSTANCE (below). The H4 flag is bound under a distinct name here so the
        // decoder does not shadow it inside the closure. Same Arc, same declaration site, same
        // tick-side `det_cpu_t` as the Windows trunk; only this local binding differs.
        let det_cpu_busy = det_cpu.clone(); // v0.8.99 (H4): "this job is a CPU-bound full decode" → the tick's window collapse
        let detail_dim_atomic = detail_dim_atomic.clone();
        let output_gamut = output_gamut.clone();
        let cur_atomic = cur_atomic.clone();
        let compare_atomic = compare_atomic.clone();
        let detail_ahead_atomic = detail_ahead_atomic.clone();
        // v1.0.0-rc (FIX 2026-09-07, round X2 / F4): the awaited-frame mirror, for this worker's
        // supersession signal — see the `watch_supersession` arming below.
        let det_awaited_w = det_awaited.clone();
        let yuv_enabled_w = yuv_enabled.clone();
        let orient_cache = meta.orient_cache.clone(); // F2b: JPG-side base cache (RAW side stays direct)
        // v0.8.115 (DERIVE-DON'T-DECODE): the derive worker's inbox + the two live fast-tier atomics
        // whose values a derived frame must be stamped with (the SAME two the pool worker reads at
        // decode start, so the drain's tier/bucket guards behave identically for both producers).
        let derive_tx = derive_tx.clone();
        let scrub_dim_atomic_d = scrub_dim_atomic.clone();
        let fast_super_d = fast_super.clone();
        let cloud_skipped_d = film.cloud_skipped.clone(); // the cloud-only round: the workers' notes
        std::thread::spawn(move || {
            // GPU RAW developer, created lazily on first RAW use (its own wgpu device;
            // safe to create now since CUDA/nvJPEG already initialised before any D3D12).
            let mut gpu_dev: Option<GpuDeveloper> = None;
            // v0.9.1 (P5): the finished-image decode seam — the pre-wgpu nvJPEG context wrapped as an
            // ImageDecoder (planar-YUV capable), plus the portable CPU fallback. Per-worker (&mut,
            // no sharing); `det_nv` is None when CUDA/nvJPEG is unavailable → CPU only.
            // v0.9.66: the latch is CLONED into the decoder — the worker keeps its own handle,
            // because v0.8.167's per-file `yuv_refused` veto is asked beside it at each job (the
            // decoder owns the SESSION half of the answer, this thread asks the FILE half).
            let mut det_nv: Option<NvJpegDecoder> =
                nv.map(|ctx| NvJpegDecoder::new(ctx, yuv_enabled_w.clone()));
            // v0.9.9 (P6): on macOS the accel slot is Image I/O (nvJPEG's Apple analogue). det_nv is
            // always None there (no CUDA), and the `use_nvjpeg` atomic doubles as the accel toggle
            // (seeded from accel_avail = true on Mac), so when `want_accel` is set the dispatch below
            // falls through det_nv's None arm to THIS decoder for JPEG/HEIC (else Unsupported → CPU).
            #[cfg(target_os = "macos")]
            let mut det_imageio = ImageIODecoder::new();
            // 2026-10-25 (round 3 step a): this worker's place in the priority registry. Its pool is
            // as wide as the machine, like the global pool its CPU decode and colour conversion
            // would otherwise use (`prep_priority`).
            let mut prep_worker = prep_priority::PREP.worker(cores);
            // One request per job (the tick only sends when idle, so no chase-drain).
            // v0.8.115: `derive` = the tick suppressed this shot's fast decode, so this master is
            // the ONLY source its scrub-tier frame will have.
            let mut next_input = Vec::new();
            while let Ok(crate::photo_flight::SharpRequest { deferred, place: requested, preview, local_only, ticket }) = {
                // Give the next frame an empty read buffer while browsing. Once the worker
                // settles, return its storage before sleeping for another request.
                if next_input.capacity() != 0 {
                    req_rx.recv_timeout(Duration::from_millis(SETTLE_MS)).or_else(|_| {
                        next_input = Vec::new();
                        req_rx.recv()
                    })
                } else {
                    req_rx.recv()
                }
            } {
                let mut input = std::mem::take(&mut next_input);
                // G2 cancelation: this SOLE worker head-of-line-blocked the landed shot behind a
                // stale neighbor decode (~140–500 ms). The decode call itself can't be interrupted,
                // but everything around it can: abandon the job (a) before starting and (b) after
                // decode but BEFORE the colour transform + send — skipping the ~30–80 ms transform
                // AND the ~12-tick banded upload a stale frame would steal from the landed shot.
                // "Jumped away" = the id fell outside the ±window of the live current (mirrors the
                // fast pool's DROP_DIST chase-latest). The radius is the LIVE (possibly
                // zoom-widened, v0.3.51) window — it must never be narrower than the prefetch
                // window or the outer prefetched frames would abandon-loop forever (since round 2b
                // its wider side, `support::detail_jump_radius`: Custom may keep more behind than
                // ahead). Never in compare: its halves sit at arbitrary distances from `current`.
                let (snap, shot_id, g, idx) = {
                    let s = shots.lock().unwrap_or_else(|e| e.into_inner());
                    let gen = generation.load(Ordering::Relaxed);
                    let Some((g, idx)) = ticket.destination(gen, requested).filter(|&(g,_)| g == gen) else {
                        det_busy.store(false, Ordering::Relaxed);
                        det_cpu_busy.store(false, Ordering::Relaxed);
                        continue;
                    };
                    (s.clone(), s.index().id_at(idx), g, idx)
                };
                let jumped_away = |at: &str| {
                    let Some((generation_now,idx,cur)) = ticket.worker_view(&shots,&cur_atomic,g,idx) else { return true };
                    if compare_atomic.load(Ordering::Relaxed) {
                        return false;
                    }
                    let cur = cur as i64;
                    let reach = detail_ahead_atomic.load(Ordering::Relaxed);
                    // A5: with the Review panel's pin on, "far" is counted along the pinned list
                    // (`review_pin::pinned_far`); nothing pinned: the folder's places, as before.
                    let far = review_pin::pinned_far(idx, cur as usize, reach, generation_now)
                        .unwrap_or((idx as i64 - cur).abs() > reach as i64);
                    if far {
                        log_event(&format!("full-res #{idx} skipped ({at}: current is {cur})"));
                    }
                    far
                };
                // Read the RAW-mode epoch BEFORE the mode itself: if the toggle fires
                // mid-job, the epoch we stamp is stale and the tick rejects the frame
                // (never accepts a wrong-mode develop; at worst re-decodes a correct one).
                // H7 (memory ordering): this is the ACCEPT-BY-STAMP read — the epoch we stamp onto the
                // frame guards the config the develop reads below (raw_mode, ddim, output_gamut). Load
                // it ACQUIRE so those config reads are ordered AFTER it, pairing with the develop-config
                // handlers' RELEASE bump (store config, THEN bump). Rule: accept-by-stamp ⇒ Release/Acquire;
                // the tick's compare-at-drain equality checks (dt.epoch != det_epoch_now) may stay Relaxed
                // (a stale value there only costs a re-decode, never a wrong-config accept). Mirrors the
                // falcon-color CUSTOM_GEN pattern.
                let det_ep = det_epoch.load(Ordering::Acquire);
                // (snapshot, generation) under one lock — see the fast worker (B1/B2).
                // The photo's id too, as the fast worker reads it: for what this job hands on.
                if jumped_away("pre-decode") {
                    let _ = det_tx.send(Detail {
                        ticket: ticket.clone(), id: idx, gen: g, epoch: det_ep, rgba: Vec::new(), w: 0, h: 0, ms: 0,
                        gpu: false, skipped: Some(DecodeError::Cancelled), yuv: None, base: 0,
                    });
                    det_busy.store(false, Ordering::Relaxed);
                    det_cpu_busy.store(false, Ordering::Relaxed); // v0.8.99 (H4): nothing in flight → no collapse
                    continue;
                }
                // ── 2026-10-28 (the cloud-only round, design 4): NOTHING AHEAD IS DOWNLOADED ────────
                // A neighbour nobody is looking at (the tick's `local_only`) reads its file only if it
                // is on this device (the RAW in RAW mode): one metadata call before the first read
                // below. Answered like `jumped_away`: skipped (re-requestable, no failure latch), this
                // worker free again, and noted so the tick passes over it this folder. The current
                // photo and the frame a blocked browse waits for are never refused.
                // R1 (Codex's review, 29 October): the job reads the RAW-mode switch ONCE, in this
                // check (`support::detail_job_mode`), and every read below takes that answer
                // (`job_raw_mode`), so a toggle mid-job can never check one file and open the other.
                // The RAW-mode epoch read above still discards the frame of a job that read the old mode.
                let job_raw_mode = if let Some(shot) = snap.get(idx) {
                    let explicit_now = ticket.worker_view(&shots,&cur_atomic,g,idx).is_some_and(|(_,place,cur)|
                        place == cur || det_awaited_w.load(Ordering::Relaxed) == place as i64);
                    match support::detail_job_mode(
                        &raw_mode, local_only, explicit_now, shot, falcon_decode::file_is_cloud_placeholder,
                    ) {
                        Ok(mode) => mode,
                        Err(file) => {
                            if support::note_cloud(&cloud_skipped_d, &generation, g, idx, file) {
                                log_event(&format!(
                                    "cloud: full-res #{idx} is only in the cloud — not prepared ahead, not downloaded (any more this folder are noted without a line)"
                                ));
                            }
                            let _ = det_tx.send(Detail {
                                ticket: ticket.clone(), id: idx, gen: g, epoch: det_ep, rgba: Vec::new(), w: 0, h: 0, ms: 0,
                                gpu: false, skipped: Some(DecodeError::Cancelled), yuv: None, base: 0,
                            });
                            det_busy.store(false, Ordering::Relaxed);
                            det_cpu_busy.store(false, Ordering::Relaxed);
                            continue;
                        }
                    }
                } else {
                    false // out of range (a folder swap): answered below, nothing is read
                };
                // 2026-10-25 (round 3 step a): a neighbour nobody asked for decodes with this thread
                // below normal priority, and its CPU decode and colour conversion run on this
                // worker's low pool. It owns thread-bound state (the GPU RAW developer, nvJPEG, the
                // HEIC supersession watch), so the thread itself never moves. Restored when the job
                // ends, a panic included.
                let prep = prep_worker.enter(prep_priority::Job::Frame(idx));
                // Decode under catch_unwind: a panic in a third-party RAW/JPEG codec on a crafted or
                // corrupt file must NOT kill this SOLE full-res worker (that would permanently freeze
                // all full-res / RAW-develop for the session — det_busy would stay true forever). On a
                // caught panic, send the w=0 failure marker so the tick records it (det_failed) and
                // stops re-requesting this shot — exactly like a normal decode Err.
                let decode_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if snap.get(idx).is_none() {
                    // Out-of-range (request raced a folder swap): still ANSWER — the tick's
                    // `det_sent` dedup latch clears only when a Detail for the id is dequeued,
                    // so a silent skip here would leave that id latched un-requestable. The
                    // stale gen makes the tick discard the marker before the det_failed insert
                    // The cancellation marker keeps this out of the failure latch too.
                    let _ = det_tx.send(Detail {
                        ticket: ticket.clone(), id: idx, gen: g, epoch: det_ep, rgba: Vec::new(), w: 0, h: 0, ms: 0,
                        gpu: false, skipped: Some(DecodeError::Cancelled), yuv: None, base: 0,
                    });
                }
                if let Some(shot) = snap.get(idx) {
                    let raw = job_raw_mode && shot.has_raw; // R1: the mode the cloud check used
                    // v0.8.0 (item a): THIS tier's RAW base orientation — raw-aware: in RAW mode it is
                    // the RAW's metadata orientation (rawler raw_metadata().exif.orientation — NOT the
                    // RawImage.orientation stub), else the finished image's EXIF. A RAW+JPG pair may in
                    // principle disagree; the frame displays under ITS OWN base. Read UNGATED (the tick's
                    // `compose` is the sole auto gate) so a live auto flip re-composes decode-free.
                    // F2b: the JPG side shares the per-shot cache; the RAW side stays a direct (rawler)
                    // read — a pair may disagree, so only the JPG/finished base is cached folder-wide.
                    let base = if raw {
                        note_orientation(read_orientation(shot, true))
                    } else {
                        cached_base_jpg(&orient_cache, idx, g, shot)
                    };
                    let ddim = detail_dim_atomic.load(Ordering::Relaxed); // full-res cap (ROI on=detail_cap, off=res_limit)
                    let priority = work_room::Priority::frame(idx == cur_atomic.load(Ordering::Relaxed),
                        !local_only || det_awaited_w.load(Ordering::Relaxed) == idx as i64);
                    let key = (g,idx,ddim,det_ep);
                    let mut job = if let Some(saved) = deferred.take(key) { saved } else if raw {
                        let plan = work_room::Plan::unknown();
                        let request = work_room::Request::new(work_room::Pool::Detail, plan.cost, priority, Arc::default(), None);
                        work_room::Pending { request, plan }
                    } else {
                        work_room::Pending::local(shot, falcon_decode::admission::Target::picture(ddim,
                            det_nv.is_some() && use_nvjpeg.load(Ordering::Relaxed)), work_room::Pool::Detail,
                            priority, Arc::default(), None)
                    };
                    job.request.set_priority(priority);
                    if !job.request.try_start(thumb_width::live()) {
                        deferred.park(key,job);
                        // Let the next demand pass. The normal detail tick owns the retry.
                        let _ = det_tx.send(Detail {
                            ticket: ticket.clone(), id: idx, gen: g, epoch: det_ep, rgba: Vec::new(), w: 0, h: 0,
                            ms: 0, gpu: false, skipped: Some(DecodeError::Cancelled), yuv: None, base: 0,
                        });
                        return;
                    }
                    job.request.follow(&ticket, priority);
                    let cancelled = job.request.stop();
                    let t = Instant::now();
                    let mut used_gpu = false;
                    // Logged so a hard GPU/driver crash leaves a "start" with no matching
                    // completion line below — pinpointing the full-res decode as the cause. v0.9.9 (P6):
                    // the Windows token stays byte-identical (`nvjpeg=<bool>`); macOS names the accel slot
                    // it will attempt (`engine=imageio|cpu`) — the START-line prediction; the completion
                    // line below reports the engine that ACTUALLY served.
                    // v0.8.99 (H4): the accel slot's two facts, hoisted so the START line and the
                    // starvation predicate below cannot drift apart. Windows: nvJPEG is present AND
                    // enabled, and the source is JPEG bytes. macOS: Image I/O is enabled, and the
                    // source is one of the kinds its accel slot serves (JPEG **or HEIC** — which is
                    // why a Mac HEIC detail decode is accelerated and must NOT collapse the window).
                    #[cfg(not(target_os = "macos"))]
                    let (accel_ready, accel_kind) =
                        (det_nv.is_some() && use_nvjpeg.load(Ordering::Relaxed), shot.is_jpeg_source());
                    #[cfg(target_os = "macos")]
                    let (accel_ready, accel_kind) = (
                        use_nvjpeg.load(Ordering::Relaxed),
                        matches!(shot.kind, SrcKind::Jpeg | SrcKind::Heic),
                    );
                    #[cfg(not(target_os = "macos"))]
                    log_event(&format!(
                        "full-res #{idx} decode start (raw={raw}, nvjpeg={})",
                        !raw && accel_ready && accel_kind
                    ));
                    #[cfg(target_os = "macos")]
                    log_event(&format!(
                        "full-res #{idx} decode start (raw={raw}, engine={})",
                        if !raw && accel_ready && accel_kind { "imageio" } else { "cpu" }
                    ));
                    // v0.8.99 (H4): publish, for the tick, whether THIS job is a CPU-bound full
                    // decode — the kind that must not be starved by the fast pool (cores − 2 workers). Set
                    // before the decode (the collapse has to hold while it runs) and cleared beside
                    // `det_busy` when the job ends. A no-op for an accel-served source by construction.
                    // v0.8.149 (F5) / v0.9.66: …and the HEIC arm of that question is answerable on
                    // BOTH lines now. An accelerated HEIC detail decode spends its time on the video
                    // engine and the compute queue, not on this core, so collapsing the whole
                    // pool's prefetch window to protect it gives up the browse's read-ahead for
                    // nothing. Windows asks `heic_fast_accelerated` — F1's per-FOLDER service answer,
                    // so this is true only while the lane is genuinely serving these photos, and a
                    // declining folder keeps H4's collapse. macOS has no such lane: Image I/O serves
                    // HEIC from the accel slot `accel_kind` already names, so the pair above IS the
                    // answer and no Windows-only question is asked on a Mac.
                    #[cfg(not(target_os = "macos"))]
                    let heic_hw = shot.kind == SrcKind::Heic && support::heic_fast_accelerated();
                    #[cfg(target_os = "macos")]
                    let heic_hw = shot.kind == SrcKind::Heic && accel_ready && accel_kind;
                    det_cpu_busy.store(
                        detail_decode_is_cpu_bound(raw, accel_ready, accel_kind, heic_hw),
                        Ordering::Relaxed,
                    );
                    // v0.8.99 (H2b): the CPU fallback's own decode/expand split, when it runs.
                    let mut cpu_split = (0u32, 0u32);
                    // v0.8.165 (WAVE 1): the two gamuts, read HERE rather than after the decode,
                    // because the GPU colour door below needs them BEFORE it decodes. Same two
                    // reads, same order, same values -- `dst` from the live atomic, `src` from
                    // `try_shot_source_gamut` (or sRGB for a RAW develop, which rawler outputs).
                    let dst = Gamut::from_i32(output_gamut.load(Ordering::Relaxed) as i32);
                    let src = if raw { Gamut::Srgb } else {
                        match falcon_decode::try_shot_source_gamut(shot) {
                            Ok(src) => src,
                            Err(e) => {
                                let reason = detail_gamut_skip(falcon_decode::is_oom(&e));
                                let _ = det_tx.send(Detail {
                                    ticket: ticket.clone(), id: idx, gen: g, epoch: det_ep, rgba: Vec::new(), w: 0, h: 0,
                                    ms: 0, gpu: false, skipped: Some(reason), yuv: None, base: 0,
                                });
                                return;
                            }
                        }
                    };
                    // The colour chip must not depend on an optional fast-tier upload.
                    // Publish the off-thread FILE probe; never overwrite it with RAW-developed sRGB.
                    if let (false, Some(shot_id)) = (raw, shot_id) { file_gamuts.note(g,shot_id,src); }

                    // ── v0.8.171 (HEIC SPEED PRIORITY): ARM THIS WORKER'S SIGNAL ────────────────
                    //
                    // It is `jumped_away`'s own test — the LIVE `detail_ahead_atomic` radius with
                    // the compare-mode exemption, the two things that make this tier's answer
                    // different from the fast pool's — minus the log line, because a mid-grid probe
                    // runs ~24 times per photograph and `jumped_away` is written to say something
                    // once. Armed ABOVE both doors (the managed one and the ordinary chain) so the
                    // answer cannot depend on which of them the file takes, and disarmed when the
                    // guard drops at the end of this job, panic included.
                    //
                    // v1.0.0-rc (FIX 2026-09-07, round X2 / F4): the test is
                    // `support::detail_decode_superseded` now — a pure predicate a row can reach,
                    // rather than a closure nobody could drive — and it carries two more terms, both
                    // naming work the app has already decided it wants instead of this one. AN
                    // EXPLICIT ASK IS WAITING: this worker is single-flight, so audit finder B's R3
                    // is a head-of-line wait of one whole decode (60–180 ms nvJPEG, up to 1 100 ms on
                    // a saturated HEIC lane) for a rotate, a develop flip or the frame a blocked
                    // browse is stopped on, and a neighbour at distance 1–3 is INSIDE the radius so
                    // the distance term never fired for it. THE DEVELOP CONFIG MOVED: the drain
                    // discards a frame whose stamped epoch is stale, so finishing the decode buys a
                    // photograph nobody will ever see. The rotate half of R3 is the residue this
                    // round does not close — there is no worker-side mirror of `RotState`, so a
                    // rotate mid-decode still costs one decode of the old orientation, dropped at
                    // the drain's own `turns` guard.
                    //
                    // ONLY THE HEIC HARDWARE LANE HEARS THIS. The CPU and nvJPEG lanes cannot abort
                    // mid-decode and keep R3's bound; off Windows `hwheic::watch_supersession` is a
                    // stub that ignores the predicate entirely (the closure still compiles and is
                    // still built on both trunks — no `cfg` arm is added or removed here).
                    let _watch = hwheic::watch_supersession(Box::new({
                        let cur = cur_atomic.clone();
                        let ahead = detail_ahead_atomic.clone();
                        let cmp = compare_atomic.clone();
                        let awaited = det_awaited_w.clone();
                        let epoch = det_epoch.clone();
                        let shots = shots.clone();
                        let ticket = ticket.clone();
                        move || {
                            let Some((g,idx,cur)) = ticket.worker_view(&shots,&cur,g,idx) else { return true };
                            let (reach, cmp) = (ahead.load(Ordering::Relaxed), cmp.load(Ordering::Relaxed));
                            let superseded = |reach: usize| {
                                support::detail_decode_superseded(
                                    idx,
                                    cur,
                                    reach,
                                    cmp,
                                    awaited.load(Ordering::Relaxed),
                                    epoch.load(Ordering::Relaxed) != det_ep,
                                )
                            };
                            // A5: with the Review panel's pin on, the distance term is the pinned
                            // list's; the other terms (the develop config, an explicit ask) stand.
                            match review_pin::pinned_far(idx, cur, reach, g) {
                                None => superseded(reach),
                                Some(far) => superseded(usize::MAX / 2) || (far && !cmp),
                            }
                        }
                    }));
                    // v0.8.165 (WAVE 1) -- THE GPU COLOUR DOOR, in the same position and the same
                    // shape as nvJPEG's YUV door below: tried first, and a `None` falls through to
                    // the byte-identical chain that ran before it existed (which still contains the
                    // hardware lane, through the hook, and then the WIC ladder).
                    //
                    // What it returns is a FINISHED frame: RGBA8 already converted into `dst` on
                    // the assembly GPU, inside the finish pass that was already cropping, rotating
                    // and resampling it. So this arm pays neither the RGB-to-RGBA expansion
                    // (`exp`, 50-76 ms at 48 MP) nor `falcon_color::transform_rgba` (`xform`,
                    // 110-240 ms) -- the two costs the 08-06 measurement pass attributed to HEIC
                    // and to nothing else.
                    //
                    // FAIL-SOFT, PER FILE: every refusal inside is a `None` (no capability, the
                    // lever off, a container the parser will not take, a mosaic past the assembly
                    // device's limits, a frame past the RENDERER's texture limit, a saturated pool,
                    // a driver error) and every `None` lands on the line below, which decodes the
                    // file the way v0.8.164 did.
                    //
                    // v0.8.167 (audit): "with nothing else changed. There is no latch here and
                    // nothing to unwind" was an OVER-CLAIM and is corrected. Two of those refusals
                    // are reached only AFTER the hardware has been spent, and they leave state
                    // behind on purpose: a post-work refusal is MEMOISED against (folder
                    // generation, path) so the next tier does not buy it again, and a `DeviceLost`
                    // or a failed assembly calls `lane_lost`, which stands the whole lane down for
                    // the session (v0.8.149's de-latch is what un-sets it). What IS true without
                    // qualification is the part this door needs: the CALLER is unaffected — the
                    // frame still arrives, by the path it would have taken had this door never
                    // existed.
                    //
                    // WHY IT IS GATED ON `heic_hw` (F1's per-FOLDER service answer) AND NOT ON THE
                    // FORMAT ALONE. A container parse-time refusal is deliberately NOT memoised
                    // (v0.8.157: "a file that cannot be parsed is re-parsed"), so on a folder of
                    // single-item HEICs — Windows, Android, Adobe: everything that is not a phone's
                    // own grid — asking this door per detail decode would buy an extra ~11 MB read
                    // and parse per shot to be told no. That is the E6 audit's regression class
                    // exactly, and the price of not asking is that the first two frames of a
                    // SERVING folder keep the v0.8.164 CPU tail until the folder has proved itself.
                    let mut heic_gpu_color = false;
                    // v1.0.0-rc TAIL 3 (verifier Y3): …AND the shot's kind is actually HEIC. The
                    // gate was `heic_hw && !raw`, so a proved hardware lane was asked to open a
                    // passenger's path — an AVIF or a codec-less HEIC riding with a RAW — which is
                    // neither the picture nor a format this lane exists for. It declines today (the
                    // lane checks its own brands), so this is a door closed rather than a bug
                    // fixed; there is no pure seam to drive it from, so it carries no row and
                    // §C.TAIL3 says why.
                    let heic_managed = if heic_hw && !raw && shot.kind == SrcKind::Heic {
                        shot.jpg.as_deref().map_or(support::ManagedAnswer::Declined, |p| {
                            hwheic::decode_full_managed(p, Some(ddim), src, dst)
                        })
                    } else {
                        support::ManagedAnswer::Declined
                    };
                    // v0.8.148 (E5): …and WHICH ENGINE served it. `Cpu` unless the HEIC hardware
                    // lane took the file, which is the only arm that can change it.
                    let mut cpu_route = DecodeRoute::Cpu;
                    // ── v0.8.171 / v0.8.172 (G2): DID THE LANE ABANDON THIS DECODE MID-GRID? ────
                    //
                    // Distinct from "it failed" (which latches `det_failed`) and from "it declined"
                    // (which falls to WIC): the shot simply has no frame, and it is immediately
                    // re-requestable.
                    //
                    // v0.8.171 could only hear that answer from the ORDINARY CHAIN, because the
                    // managed door flattened it into a decline and the door is tried FIRST. So on
                    // every gpu-colour folder — which is every serving folder on a capable box — an
                    // abort fell straight through into a SECOND walk of the router: a checkout that
                    // can block 5000 ms on exactly the saturation the setting relieves, then WIC's
                    // 6-9.8 s software HEVC decode of a photograph nobody is waiting for, then
                    // `note_hw_heic_route` booking the whole thing as a DECLINE — which can step a
                    // serving folder to Declining, re-arm the E6 flood protections and disarm this
                    // round's Wave-1 arm. The abort now arrives as itself and is answered here.
                    let managed_superseded =
                        matches!(heic_managed, support::ManagedAnswer::Superseded);
                    // …and the ORDINARY CHAIN can answer it too, through the hook (v0.8.171). One
                    // flag, two doors, one arm below that acts on it.
                    let mut superseded = managed_superseded;
                    let mut skipped = None;
                    let mut yuv_frame: Option<falcon_nvjpeg::YuvFrame> = None;
                    let mut source_size = None;
                    let decoded = if managed_superseded {
                        // NO chain, NO second route walk, NO checkout, NO WIC. The skip marker goes
                        // out below, past a ledger call that `support::detail_feeds_ledger` refuses.
                        None
                    } else if let support::ManagedAnswer::Served { rgba, w, h } = heic_managed {
                        // The hardware lane served it AND coloured it. `cpu_route` is Hardware for
                        // the same reason the hook's arm sets it: the engine label must name the
                        // decoder that produced the frame it is timing (the v0.8.99 H3a rule).
                        heic_gpu_color = true;
                        cpu_route = DecodeRoute::Hardware;
                        Some((rgba, w, h))
                    } else if raw {
                        // GPU develop for RGGB Bayer (~0.7 ms); fall back to CPU develop.
                        // 2026-10-25 (round 3 step a): rawler's parallel work, the read and the CPU
                        // develop, on the low pool; the GPU develop stays on this thread.
                        let mut out = None;
                        let sensor = prep.on_low_pool(|| extract_cfa(shot));
                        if let Ok(cfa) = sensor {
                            if cfa.rggb {
                                if gpu_dev.is_none() {
                                    gpu_dev = GpuDeveloper::new().ok();
                                    if let Some(d) = &gpu_dev {
                                        log_event(&format!("GPU RAW developer ready: {}", d.adapter_name()));
                                    }
                                }
                                if let Some(d) = &gpu_dev {
                                    if let Ok((rgb, w, h)) = d.develop(&cfa, ddim) {
                                        used_gpu = true;
                                        // GpuDeveloper scales the recommended crop, not the padded sensor.
                                        let size = (cfa.crop_w.max(1), cfa.crop_h.max(1));
                                        out = Some(try_downscale_rgb_to_rgba(rgb, w, h, ddim).map(|frame| (frame, size)));
                                    }
                                }
                            }
                        } else if let Err(error) = sensor {
                            if falcon_decode::is_oom(&error) { out = Some(Err(error)); }
                        }
                        match out.unwrap_or_else(|| prep.on_low_pool(|| falcon_decode::develop_raw_rgba_with_size(shot, ddim))) {
                            Ok((picture, size)) => {
                                source_size = Some(tick::PictureSize::Developed(size));
                                Some(picture)
                            }
                            Err(error) => {
                                if falcon_decode::is_oom(&error) {
                                    log_event(&format!("full-res #{idx} memory refusal — {error:#}"));
                                    skipped = Some(DecodeError::Oom);
                                }
                                None
                            }
                        }
                    } else {
                        // ── v0.9.66 (the round-7 sync): TWO HALVES, TWO OWNERS ──────────────
                        //
                        // The ACCELERATED half is this branch's ImageDecoder seam (v0.9.1 P5, PLAN
                        // §65): `use_nvjpeg` is decoder-INSTANCE selection, and the YUV-vs-RGBI
                        // choice plus the JPEG gate live inside `NvJpegDecoder` (Windows) /
                        // `ImageIODecoder` (macOS — JPEG on the media engine, and HEIC, which is why
                        // a Mac HEIC detail decode is accelerated).
                        //
                        // The regular CPU entry is `browse_frame_or_superseded(shot,
                        // ddim, true, Lane::Native)`. A card miss with open input uses the same JPEG
                        // reader and DCT stop directly. The regular entry owns the D3D11VA HEIC lane, the
                        // route label the completion line prints, the dec/exp split and the v0.8.171
                        // mid-grid ABORT all live, and routing the fallback through `CpuDecoder`
                        // instead would have quietly taken the detail tier off every one of them.
                        // A resolution the card declines can still fit a CPU JPEG stop.
                        // U2 (PLAN §39.3): planar YUV first — the fused GPU pass converts at upload
                        // (half the bytes, one fewer quantisation, no CPU transform or RGBA expand).
                        // Only when NO downscale is needed (source long ≤ ddim); a capped source
                        // takes the RGBI path inside the same call. The `yuv_enabled` session latch
                        // trips off if the fused pipeline ever fails to build, and it lives inside
                        // the decoder because it is a property of that pipeline.
                        //
                        // The upload veto only skips the planar layout. One input
                        // stays with this request through a viable CPU fallback.
                        let want_accel = use_nvjpeg.load(Ordering::Relaxed);
                        let yuv_ok = yuv_enabled_w.load(Ordering::Relaxed) && !support::yuv_refused(g, idx, support::YuvRequest::Detail(det_ep));
                        let mut source = None;
                        let px: Option<DecodedPixels> = if want_accel {
                            match det_nv.as_mut() {
                                Some(dec) => {
                                    let result = job.run(|| {
                                        let result = dec.request(&mut source, shot, std::mem::take(&mut input),
                                            CardRequest::Detail { target: ddim, yuv: yuv_ok },
                                            || cancelled.load(Ordering::Acquire) || det_epoch.load(Ordering::Relaxed) != det_ep || jumped_away("pre-decode"),
                                            || {});
                                        source_size = falcon_decode::admission::camera_dimensions().map(tick::PictureSize::Camera);
                                        result
                                    });
                                    match result {
                                        Ok(Some(pixels)) => {
                                            if shot.has_jpg {
                                                next_input = falcon_nvjpeg::reusable_input_storage(source.take().unwrap().into_storage());
                                            }
                                            Some(pixels)
                                        }
                                        Ok(None) => None,
                                        Err(e @ (DecodeError::Oom | DecodeError::Changed | DecodeError::Cancelled)) => {
                                            skipped = Some(e);
                                            None
                                        }
                                        // Device faults and potentially recoverable streams go to the CPU.
                                        Err(_) => None,
                                    }
                                }
                                None => {
                                    // macOS: the Image I/O hardware slot (nvJPEG's analogue).
                                    // Anything it will not take — PNG/WebP/GIF/JXL/BMP/TIFF, or a
                                    // decode miss — is `None` here and takes the CPU half below.
                                    #[cfg(target_os = "macos")]
                                    {
                                        match det_imageio.decode_scaled(shot, ddim) {
                                            Ok(pixels) => Some(pixels),
                                            Err(DecodeError::Oom) => { skipped = Some(DecodeError::Oom); None }
                                            Err(_) => None,
                                        }
                                    }
                                    #[cfg(not(target_os = "macos"))]
                                    {
                                        None
                                    }
                                }
                            }
                        } else {
                            None
                        };
                        let mut got = match px {
                            Some(DecodedPixels::PlanarYuv { y, cb, cr, w, h, cw, ch }) => {
                                yuv_frame = Some(falcon_nvjpeg::YuvFrame { y, cb, cr, w, h, cw, ch });
                                used_gpu = true;
                                Some((Vec::new(), w, h)) // dims carrier; the planes ride in `yuv`
                            }
                            // Both platform stops need a fallible finish at the exact cap.
                            Some(DecodedPixels::Rgb8 { data, w, h }) => {
                                used_gpu = true;
                                match try_downscale_rgb_to_rgba(data, w, h, ddim) {
                                    Ok(frame) => Some(frame),
                                    Err(e) => {
                                        if falcon_decode::is_oom(&e) {
                                            log_event(&format!("full-res #{idx} memory refusal — {e:#}"));
                                            skipped = Some(DecodeError::Oom);
                                        }
                                        None
                                    }
                                }
                            }
                            Some(DecodedPixels::Rgba8 { data, w, h }) => Some((data, w, h)), // (not produced here)
                            None => None,
                        };
                        if got.is_none() && skipped.is_none() && !used_gpu {
                            // v0.8.171: `Ok(None)` is the mid-grid ABORT, and it must not reach the
                            // failure arm below — `det_failed` is a latch that stops this shot ever
                            // being asked for again in this folder, and nothing is wrong with this
                            // file. It is recorded here and answered where the skip marker is sent.
                            // 2026-10-25 (round 3 step a): a file the shot calls non-HEIC runs its decode
                            // (`jpeg-decoder` and jxl-oxide split theirs across rayon) on the low pool; a
                            // HEIC stays here with the supersession watch. Open-time check (2 November): a
                            // HEIC named `.jpg` can reach the hardware lane from the low pool until its
                            // label corrects, off this watch, so it can't abort mid-grid. Harmless.
                            let cpu = || job.run(|| {
                                // A card miss can hand its open JPEG to the CPU. In that case
                                // the selected camera size came from the first read above.
                                if let Some(input) = source { return input.cpu_detail(ddim); }
                                let result = browse_frame_or_superseded(shot, ddim, true, Lane::Native);
                                source_size = falcon_decode::admission::camera_dimensions().map(tick::PictureSize::Camera);
                                result
                            });
                            let cpu = if shot.kind == SrcKind::Heic { cpu() } else { prep.on_low_pool(cpu) };
                            got = match cpu {
                                Ok(Some(f)) => {
                                    cpu_split = (f.dec_ms, f.exp_ms);
                                    cpu_route = f.route;
                                    Some((f.rgba, f.w, f.h))
                                }
                                Ok(None) => {
                                    superseded = true;
                                    None
                                }
                                Err(e) => {
                                    if falcon_decode::is_oom(&e) {
                                        log_event(&format!("full-res #{idx} memory refusal — {e:#}"));
                                        skipped = Some(DecodeError::Oom);
                                    }
                                    if e.downcast_ref::<DecodeError>() == Some(&DecodeError::Changed) {
                                        skipped = Some(DecodeError::Changed);
                                    }
                                    None
                                }
                            };
                        }
                        got
                    };
                    // v0.8.149 (F1): the DETAIL tier feeds the service ledger too, and it has to —
                    // it is the first HEIC decode of a folder open (the priming hold exists to make
                    // it so), and a promotion that could only be earned by the fast tier would
                    // arrive a whole folder-open later than the evidence did. `note_decode` is the
                    // fast/thumb tiers' seam and this tier has never been on it, so the call is
                    // direct. Only when a frame really came back: a failed decode routed nowhere.
                    // v0.8.172 (G12): the terms live in `support::detail_feeds_ledger`, which a row
                    // holds — an abort must move NOTHING here, and "it can't, because `decoded` is
                    // None" is a coincidence of today's control flow rather than a stated rule.
                    superseded |= cancelled.load(Ordering::Acquire);
                    if support::detail_feeds_ledger(shot.kind, decoded.is_some(), superseded) {
                        support::note_hw_heic_route(shot.kind, cpu_route);
                    }
                    // An ABORT answers with the G2 SKIP marker — the same shape the
                    // post-decode jump-away abandon uses, and for the same reason: it clears the
                    // tick's `det_sent` latch WITHOUT latching `det_failed`, so the shot is
                    // immediately re-requestable when the user comes back. The ledger above is NOT
                    // fed (an abort served nothing and declined nothing), which is what keeps the
                    // folder's promotion honest on a lane that is working perfectly.
                    if superseded || skipped.is_some() {
                        let _ = det_tx.send(Detail {
                            ticket: ticket.clone(), id: idx, gen: g, epoch: det_ep, rgba: Vec::new(), w: 0, h: 0,
                            ms: 0, gpu: false, skipped: skipped.or(Some(DecodeError::Cancelled)), yuv: None, base: 0,
                        });
                        // `det_busy` is cleared once, after this closure, on every path — nothing
                        // extra to do here beyond leaving.
                        return;
                    }
                    if let Some((mut rgba, w, h)) = decoded {
                        // G2 post-decode abandon: the decode couldn't be interrupted, but a frame
                        // the user jumped away from mid-decode is dropped HERE — before paying the
                        // colour transform and, crucially, before its banded upload would steal
                        // ~12 upload-turn ticks from the newly-landed shot.
                        #[cfg(test)]
                        crate::folder_opening::round245_detail_decoded(shot.jpg.as_deref());
                        if jumped_away("post-decode") {
                            let _ = det_tx.send(Detail {
                                ticket: ticket.clone(), id: idx, gen: g, epoch: det_ep, rgba: Vec::new(), w: 0, h: 0,
                                ms: 0, gpu: false, skipped: Some(DecodeError::Cancelled), yuv: None, base: 0,
                            });
                        } else {
                        // Colour-manage the on-stop frame: convert from the SOURCE gamut into the user's
                        // chosen OUTPUT gamut. A RAW develop is sRGB (rawler outputs sRGB); a JPG carries
                        // its ICC. We detect the source even when the output is sRGB, so a wide-gamut file
                        // is correctly gamut-mapped DOWN to sRGB. `transform_rgba` is a no-op when src==dst,
                        // so the common sRGB-JPG-on-sRGB-output case only pays the (OS-cached) ICC probe.
                        // (v0.8.165: `src`/`dst` are read above the decode now -- the GPU colour
                        // door needs them before it can ask for a managed finish.)
                        // v0.8.115 (DERIVE-DON'T-DECODE): hand the master to the derive worker
                        // BEFORE the colour transform runs, because the fast tier's contract is that
                        // the CPU only ever holds SOURCE-gamut pixels — the CM happens on the GPU at
                        // upload and the RAM L2 stores the untransformed bytes, so a later
                        // output-gamut switch re-converts from the original instead of chaining
                        // conversions. Deriving from the transformed buffer would have been free and
                        // would have put dst-baked pixels into a field documented to hold source
                        // ones: a frame a consumer CAN tell apart from a decoded one.
                        //
                        // THE FOUR GUARDS, each closing a way the derived frame could be a lie:
                        //   * `derive` — the tick suppressed this shot's fast decode. Without this
                        //     the derive would be duplicating work the pool is already doing.
                        //   * `!raw` — in RAW mode this tier develops the RAW while the fast tier is
                        //     ALWAYS the finished JPG. Different pictures; deriving one from the
                        //     other would put RAW-developed pixels in the JPG's cache slot. (RAW is
                        //     a Cheap lane, so `derive` is false there anyway — this is the second
                        //     lock on the same door.)
                        //   * `yuv_frame.is_none()` — the nvJPEG YUV payload leaves `rgba` EMPTY.
                        //   * the SIZE floor — a master smaller than the tier's own ask cannot
                        //     produce a frame of that size, and filing an undersized frame under the
                        //     `dim` want bucket is the one way this path could serve a soft frame as
                        //     a sharp one. `res_limit` can cap the detail decode, so this is a real
                        //     configuration, not a hypothetical.
                        // The cost on the critical path is the copy alone (~52 ms for a 48 MP
                        // master); the ~160 ms reduction happens on the derive thread, after this
                        // shot's own sharp frame has been sent.
                        // v0.8.165 (WAVE 1) ADDED A FIFTH GUARD, `!heic_gpu_color`, AND
                        // v0.8.167 (audit) TAKES IT BACK OFF. Its reasoning was that a GPU-coloured
                        // frame is baked into `dst`, so deriving from it would put output-gamut
                        // pixels into a field documented to hold source-gamut ones. True — and the
                        // conclusion did not follow. The field is not "source gamut" but "the gamut
                        // THESE PIXELS ARE IN", and every consumer of it compares it against the
                        // live output gamut rather than assuming it is a source: the upload's
                        // `d.gamut == dst` arm, the frost mip's `frost_mip_hit`, the backdrop's
                        // per-shot transform, the L2 echo. So the honest stamp for a derived
                        // managed frame is `dst` — ALREADY MANAGED — and every one of those
                        // consumers then does the right thing by its own existing rule.
                        //
                        // WHAT THE GUARD COST, and why it had to come off: this is a HEIC lane. On
                        // a capped lane the tick suppresses `c`'s fast decode precisely BECAUSE the
                        // detail worker will derive it (`derive_c_fast_frame`), so with the guard
                        // in place a gpu-colour folder banked NO scrub frame at all for every shot
                        // the user stopped on — and each scrub back over one of them paid a full
                        // software HEVC decode. The nvJPEG-YUV arm's `yuv_frame.is_none()` guard is
                        // NOT the same case: there `rgba` is genuinely empty, so there is nothing
                        // to derive from.
                        if support::derive_admits(preview.is_some(), raw, yuv_frame.is_some()) {
                            let d_dim = scrub_dim_atomic_d.load(Ordering::Relaxed);
                            let d_sup = fast_super_d.load(Ordering::Relaxed);
                            if w.max(h) >= falcon_decode::fast_decode_target(d_dim, d_sup) {
                                // `try_send` on a rendezvous channel: only when the derive worker is
                                // free. A refusal costs this shot its banked scrub frame and nothing
                                // else — never a wait here, never a second buffer alive.
                                // v0.8.167: the gamut THESE PIXELS ARE IN. For every other
                                // producer that is the file's source gamut (the copy is taken above
                                // `transform_rgba`, so the bytes are pre-transform); for a
                                // GPU-coloured HEIC master the assembly device already converted
                                // them into `dst`, and saying `src` here would make the upload
                                // convert an already-converted picture a SECOND time — a real,
                                // visible colour defect, and the one thing this restore must not
                                // ship. `dst` makes the upload's own `d.gamut == dst` no-op carry
                                // the frame untouched (`create_texture_rotated`: a plain staging
                                // write at turns 0, and at other turns a CM pass whose managed bit
                                // is literally `(src != dst) as u32` = 0, i.e. rotation only).
                                if heic_gpu_color {
                                    // …and the ONE consumer that wanted the FILE's answer rather
                                    // than the pixels' — the info panel's colour-space chip, which
                                    // reads the fast tier's stamp through `shot_gamut` — is given
                                    // it here, from the probe this worker already did. Without
                                    // this the chip would read `dst == dst` and tell the owner his
                                    // Display-P3 photograph is in his output profile and needs no
                                    // conversion, while the conversion is exactly what the
                                    // assembly pass just did.
                                    // The file gamut was published before decode, independently of derives.
                                }
                                // v0.8.173 (H10): a refusal is counted. It costs this shot its
                                // banked scrub copy and nothing else — but since v0.8.172 (G4) the
                                // fast pool feeds this same worker, so how OFTEN it refuses is a
                                // real question about a real contention, and `dref=` on the perf
                                // line is the cheapest possible answer to it.
                                if derive_tx
                                    .try_send(support::DeriveJob {
                                    ticket: preview.clone().unwrap_or_default(), id: idx,
                                    shot: shot_id,
                                    gen: g,
                                    rgba: rgba.clone(),
                                    w,
                                    h,
                                    dim: d_dim,
                                    sup: d_sup,
                                    gamut: support::derived_frame_gamut(heic_gpu_color, src, dst),
                                    // v0.8.168 (F1): the SAME term that chose the stamp, carried
                                    // as a fact rather than re-derived downstream — because the
                                    // stamp alone cannot be told apart from an ordinary
                                    // source-gamut frame that happens to differ from the live
                                    // output, and the two need opposite treatment the moment the
                                    // user changes his output gamut. See `fast_upload_admits`.
                                    managed: heic_gpu_color,
                                    base,
                                    // v0.8.172 (G4): this master is the DETAIL tier's own — that
                                    // tier publishes and caches it by its own path, so nothing is
                                    // banked from here and no pump mark is owed.
                                    src: support::DeriveSource::DetailMaster,
                                    })
                                    .is_err()
                                {
                                    support::note_derive_refused();
                                }
                            }
                        }
                        // U2: a YUV payload skips the CPU transform — the fused GPU pass does
                        // convert+gamut at upload in f32 with ONE final quantisation (rgba is
                        // empty then, so this is a no-op anyway; kept for the RGBA paths).
                        // v0.8.99 (H2b): the colour transform is timed on its own. It is the
                        // suspected H5 tax — iPhone HEIC is Display P3, the owner's output is
                        // Gamut::Custom, so this runs a per-pixel pass over the WHOLE 48 MP buffer
                        // while an sRGB JPEG on sRGB output no-ops and an nvJPEG-YUV frame skips it
                        // entirely. Without the split it was indistinguishable from decode cost.
                        // v0.8.165: ...and a GPU-coloured HEIC frame skips it for the same reason
                        // a YUV payload does -- the conversion has already happened, on the GPU,
                        // with the same arithmetic. `xform=0` on such a line is a FACT about where
                        // the work went, not a missing measurement.
                        let t_xf = Instant::now();
                        if yuv_frame.is_none() && !heic_gpu_color {
                            prep.on_low_pool(|| falcon_color::transform_rgba(&mut rgba, src, dst));
                        }
                        let xform_ms = t_xf.elapsed().as_millis() as u32;
                        let ms = t.elapsed().as_millis() as u32;
                        // v0.8.99 (H3a): the CPU arm names the REAL source format. It printed a
                        // hard-coded "JPG" for every non-nvJPEG source, so a HEIC — the one format
                        // this round is measuring — logged as a slow JPEG. `kind_tag` renders
                        // SrcKind::Jpeg as "JPG", so the JPEG/RAW/nvJPEG strings are byte-identical
                        // to v0.8.98; only the formats that were being misreported change.
                        // v0.8.148 (E5): "/ CPU" is no longer the only answer this arm can give. A
                        // HEIC served by rung 0 decoded on the GPU's video engine and assembled as
                        // compute; calling that "CPU" would repeat the v0.8.99 H3a defect — a line
                        // naming the wrong engine for the one format the round is measuring — in the
                        // other direction. Every other format prints the byte-identical v0.8.147
                        // string, because `Cpu` is the only route they have.
                        // v0.8.165 (WAVE 1): ...and WHICH COLOUR ARM served it. The A/B of the
                        // measurement pass that follows this wave has to be able to grep which arm
                        // produced a frame, and inferring it from `xform=0` would be inferring it
                        // from a number that is also 0 for an sRGB file on an sRGB output. The
                        // marker rides INSIDE the existing `(KIND)` parenthesis, so the byte-stable
                        // prefix through `full-res #N:` is untouched and every non-HEIC format
                        // prints the byte-identical v0.8.164 string.
                        let cpu_kind = match (cpu_route, heic_gpu_color) {
                            (DecodeRoute::Hardware, true) => {
                                format!("{} / D3D11VA gpu-color", kind_tag(shot.kind))
                            }
                            (DecodeRoute::Hardware, false) => {
                                format!("{} / D3D11VA cpu-color", kind_tag(shot.kind))
                            }
                            (DecodeRoute::Cpu, _) => format!("{} / CPU", kind_tag(shot.kind)),
                        };
                        let kind: &str = if raw {
                            if used_gpu { "RAW develop / GPU" } else { "RAW develop / CPU" }
                        } else if yuv_frame.is_some() {
                            "GPU/nvJPEG-YUV" // Windows-only: Mac's Image I/O yields no YUV (yields_yuv=false)
                        } else if used_gpu {
                            // v0.9.9 (P6): the accel slot that ACTUALLY served — nvJPEG (CUDA) on Windows,
                            // Image I/O (Apple media engine) on macOS. Windows string is byte-identical.
                            if cfg!(target_os = "macos") { "Image I/O" } else { "GPU/nvJPEG" }
                        } else {
                            &cpu_kind
                        };
                        // The prefix through "(KIND)" is BYTE-STABLE (boot-verify greps
                        // "full-res #0:"); the component split is appended after it.
                        let (dec_ms, exp_ms) = cpu_split;
                        log_event(&format!(
                            "full-res #{idx}: {w}×{h} in {ms} ms ({kind}) \
                             dec={} exp={exp_ms} xform={xform_ms}",
                            if dec_ms > 0 || exp_ms > 0 {
                                dec_ms
                            } else {
                                ms.saturating_sub(xform_ms) // the un-split arms: everything but the transform
                            }
                        ));
                        // The native crop or embedded JPEG header belongs to this exact decode,
                        // before the graphics cap. Follow the same photo across a kept re-sort.
                        if let Some(size) = source_size.filter(|_| det_epoch.load(Ordering::Acquire) == det_ep) {
                            if let Some((gen, place)) = ticket.destination(g, idx) {
                                let _ = dims_res_tx.send((place, gen, Some(size)));
                            }
                        }
                        let detail = Detail {
                            ticket: ticket.clone(), id: idx, gen: g, epoch: det_ep, rgba, w, h, ms, gpu: used_gpu,
                            skipped: None, yuv: yuv_frame.take().map(|f| (f, src)), base,
                        };
                        let _ = det_tx.send(detail);
                        }
                    } else {
                        // Decode failed (unsupported/corrupt JPEG — e.g. CMYK or arithmetic).
                        // Tell the tick with a w=0 marker so it records the failure and stops
                        // re-requesting this shot every tick (the 60 Hz "retry storm").
                        // M4: one honest line per detail-decode failure, WITH the filename (det_failed
                        // then latches the shot so this is not a per-frame line).
                        log_event(&format!("full-res #{idx} decode FAILED — {}", shot.name));
                        let _ = det_tx.send(Detail {
                            ticket: ticket.clone(), id: idx,
                            gen: g,
                            epoch: det_ep,
                            rgba: Vec::new(),
                            w: 0,
                            h: 0,
                            ms: 0,
                            gpu: false,
                            skipped: None,
                            yuv: None,
                            base: 0,
                        });
                    }
                }
                }));
                if decode_res.is_err() {
                    log_event(&format!("full-res #{idx} decode worker PANICKED — recovered, marked failed"));
                    let _ = det_tx.send(Detail {
                        ticket: ticket.clone(), id: idx, gen: g, epoch: det_ep, rgba: Vec::new(), w: 0, h: 0, ms: 0,
                        gpu: false, skipped: None, yuv: None, base: 0,
                    });
                }
                det_busy.store(false, Ordering::Relaxed); // ready for the next windowed job
                // v0.8.99 (H4): …and the fast prefetch window re-opens the next tick. Cleared on
                // EVERY exit path (success, skip, decode failure, recovered panic) — a latched
                // `true` would collapse the browse window for the rest of the session.
                det_cpu_busy.store(false, Ordering::Relaxed);
            }
        });
    }
}

#[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
#[allow(clippy::type_complexity)]
pub(crate) fn start_roi(
    shots: &Arc<Mutex<identity::LiveList>>,
    generation: &Arc<AtomicU64>,
    roi_res_tx: &std::sync::mpsc::SyncSender<RoiRes>,
    roi_yuv_res_tx: &std::sync::mpsc::SyncSender<RoiYuvRes>,
    roi_busy: &Arc<AtomicBool>,
    roi_decode_ms: &support::RoiDecodeMs,
    roi: &RoiZoom,
    output_gamut: &Arc<AtomicU32>,
    use_nvjpeg: &Arc<AtomicBool>,
    yuv_enabled: &Arc<AtomicBool>,
    nv_roi: Option<NvjpegContext>,
    roi_req_rx: Receiver<RoiReq>,
    #[cfg_attr(target_os = "macos", expect(unused_variables, reason = "only the Windows region worker sizes its pool by it"))]
    cores: usize,
) {
    // ── adaptive hi-res region worker ──
    // Decodes the source once to a CPU RGB buffer (cached for the current shot), then crops
    // the requested region down to a screen-sized tile — so zooming into a 60+ MP image needs
    // just one ~screen-sized texture, never the whole giant image. CPU buffer (~one image) is
    // RAM, not VRAM; the tile is the only thing uploaded.
    {
        let shots = shots.clone();
        let generation = generation.clone();
        let roi_res_tx = roi_res_tx.clone();
        let roi_yuv_res_tx = roi_yuv_res_tx.clone();
        let roi_busy = roi_busy.clone();
        let roi_decode_ms = roi_decode_ms.clone(); // fix round 2 (CS-77): the decode times it records
        let roi_failed = roi.failed.clone(); // v0.8.31 (§64): the ROI-tier (gen,idx) failure latch via RoiZoom (Arc → worker)
        let output_gamut = output_gamut.clone();
        let use_nvjpeg = use_nvjpeg.clone();
        let yuv_enabled_roi = yuv_enabled.clone();
        let sources = roi.sources.clone();
        let _ = sources.plane_switches.set((use_nvjpeg.clone(), yuv_enabled_roi.clone()));
        sources.accelerated.store(nv_roi.is_some() || cfg!(target_os = "macos"), Ordering::Relaxed);
        let nv_roi = nv_roi; // G7: the second nvJPEG context (created in main, pre-wgpu)
        std::thread::spawn(move || {
            use rayon::prelude::*;
            // v0.9.1 (P5): the ROI/zoom decode seam — the second nvJPEG context wrapped as an
            // ImageDecoder + the portable CPU fallback. Per-worker (&mut, no sharing). The YUV tile
            // route tries only planes. The RGB route may reuse its compressed input.
            let mut roi_nv: Option<NvJpegDecoder> =
                nv_roi.map(|ctx| NvJpegDecoder::new(ctx, yuv_enabled_roi.clone()));
            // v0.9.9 (P6): the macOS accel slot for the ROI RGB source route — Image I/O native RGB for
            // JPEG/HEIC, else Err(Unsupported) → the CPU `decode_full_rgb` below (which itself reaches
            // Image I/O for HEIC via decode_heic). No YUV route on Mac (yields_yuv = false).
            #[cfg(target_os = "macos")]
            let mut roi_imageio = ImageIODecoder::new();
            // A header miss only concerns this worker. Full-size RGB and native
            // planes share the source store's landing and receipt check.
            let mut src_dims = HashMap::new();
            let mut dims_generation = None;
            while let Ok(req) = roi_req_rx.recv() {
                #[cfg(test)]
                sources.probe.requests.fetch_add(1, Ordering::Relaxed);
                // Decode each requested shot's source ONCE (cached); crop the SAME rects from each.
                // A DCT-scaled preview doesn't help (JPEG decode is Huffman-bound). catch_unwind so a
                // panic on a crafted/corrupt source can't kill this sole worker (would disable zoom tiles).
                // Fix round 2 (`CS-77`): the time this request spent decoding sources (cached ones cost
                // nothing and add nothing), recorded below as its view's most recent decode.
                let mut decoded_ms: u64 = 0;
                let roi_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let protected = |key: &zoom_source::Key| req.crops.iter().any(|c| c.key.same_source(key));
                    for crop in &req.crops {
                        let key = &crop.key;
                        let (snap, g, id) = {
                            let list = shots.lock().unwrap_or_else(|e| e.into_inner());
                            let Some((g, id)) = key.destination() else { continue };
                            if generation.load(Ordering::Relaxed) != g { continue; }
                            (list.clone(), g, id)
                        };
                        if dims_generation != Some(g) { src_dims.clear(); dims_generation = Some(g); }
                        let mut timing = req.timing.map(crate::zoom_trace::TileTiming::worker);
                        // F9 (§5 defect #2 / #83): a shot whose full decode already failed this folder is
                        // skipped here — no whole-file re-read, no re-fail (the retry-storm guard). It
                        // clears on folder swap so a new folder's same index isn't shadowed.
                        if roi_failed.lock().unwrap_or_else(|e| e.into_inner()).contains(&(g, id)) {
                            continue;
                        }
                        // Per shot: develop the RAW only if RAW mode is on AND this shot actually has one
                        // (a JPG-only shot always uses the JPG, even in RAW mode — mirrors the detail tier).
                        if !crop.eligible(&sources, &req.rects) { continue; }
                        let start_room = sources.room();
                        let want_raw = key.raw;
                        let dst = key.dst;
                        let prof_gen = key.profile;
                        if !key.colour_matches(Gamut::from_i32(output_gamut.load(Ordering::Relaxed) as i32)) {
                            continue;
                        }
                        // This crop carries its photo's display turn. `req.rects` are
                        // DISPLAY-space while every source buffer below is UNROTATED, so inverse-
                        // rotate the rects into SOURCE space once here. A quarter-turn is rigid —
                        // the crop's pixel size (and so each rect's `out_long` budget and the YUV
                        // `fits` check) is preserved. Each snapped crop rect is re-expressed in
                        // display space on the way out; the upload pass rotates the PIXELS by the
                        // same turns, so tile geometry and tile pixels land in the same space.
                        let turns = crop.turns;
                        let mut src_rects = Vec::new();
                        if src_rects.try_reserve_exact(req.rects.len()).is_err() {
                            sources.no_room(key, zoom_source::Work::Crops, crop.crop_bytes(&req.rects), start_room);
                            continue;
                        }
                        src_rects.extend(req.rects
                            .iter()
                            .map(|&(u0, v0, u1, v1, out)| {
                                let (su0, sv0, su1, sv1) =
                                    display_rect_to_source(turns, u0, v0, u1, v1);
                                (su0, sv0, su1, sv1, out)
                            }));
                        // ── E4: the planar-YUV tile route (PLAN §E4-SPEC) — JPEG source + nvJPEG +
                        // the fused pipeline alive + EVERY rect fits at native res (YuvConvert has
                        // no downscale; a crop exceeding its out_long budget — pano under 100%, or
                        // a roi_max VRAM cap — stays on the RGBI path's Lanczos). Only a
                        // layout miss tries card RGB. A device fault goes straight to the CPU.
                        let mut card_input = None;
                        let mut skip_card_rgb = false;
                        let cancelled = || key.destination().is_none()
                            || !key.colour_matches(Gamut::from_i32(output_gamut.load(Ordering::Relaxed) as i32));
                        let full_refused = || sources.no_room(key, zoom_source::Work::Full, crop.full_bytes(), start_room);
                        let crops_refused = || sources.no_room(key, zoom_source::Work::Crops, crop.crop_bytes(&req.rects), start_room);
                        let yuv_served = (|| -> Option<()> {
                            if want_raw
                                || !use_nvjpeg.load(Ordering::Relaxed)
                                || !yuv_enabled_roi.load(Ordering::Relaxed)
                                // The zoom upload remembers an incompatible tile for the same
                                // reason the detail worker asks it — a tile the fused convert
                                // already refused would be re-requested by viewport coverage
                                // forever. Per FILE, never per session.
                                || support::yuv_refused(g, id, support::YuvRequest::Zoom)
                            {
                                return None;
                            }
                            let shot = snap.get(id)?;
                            if !shot.is_jpeg_source() {
                                return None;
                            }
                            roi_nv.as_ref()?;
                            // Probe the header on this worker only when neither the
                            // source store nor the current list's size memo can answer.
                            let cached = sources.planes(key);
                            let (w, h) = if let Some((frame, _)) = &cached {
                                (frame.w, frame.h)
                            } else if let Some(&dims) = src_dims.get(&id) { dims } else {
                                let dims = source_dimensions(shot)?;
                                src_dims.insert(id, dims);
                                dims
                            };
                            let fits = src_rects.iter().all(|&(u0, v0, u1, v1, out)| {
                                let cw = ((u1 - u0).clamp(0.0, 1.0) * w as f32).max(1.0);
                                let ch = ((v1 - v0).clamp(0.0, 1.0) * h as f32).max(1.0);
                                cw.max(ch) as u32 <= out
                            });
                            if !fits {
                                return None;
                            }
                            let (f, src) = if let Some(pair) = cached { pair } else {
                                let t = Instant::now();
                                if !sources.may_decode_planes(key) { return None; }
                                let Some(_grant) = work_room::native(&sources, work_room::Pool::Zoom, zoom_source::rgb_bytes((w,h)),
                                    work_room::Priority::Current) else { return Some(()) };
                                let frame = match roi_nv.as_mut()?.request(&mut card_input, shot, Vec::new(),
                                    CardRequest::Planes, cancelled, || {
                                        if let Some(stage) = &mut timing { stage.read_done = Some(Instant::now()); }
                                    }) {
                                    Ok(Some(DecodedPixels::PlanarYuv { y, cb, cr, w, h, cw, ch })) => {
                                        drop(card_input.take());
                                        falcon_nvjpeg::YuvFrame { y, cb, cr, w, h, cw, ch }
                                    }
                                    Err(DecodeError::Oom) => { full_refused(); return Some(()); }
                                    Err(DecodeError::Cancelled | DecodeError::Changed) => return Some(()),
                                    Err(DecodeError::Corrupt | DecodeError::Device) => {
                                        skip_card_rgb = true;
                                        return None;
                                    }
                                    _ => return None,
                                };
                                if let Some(stage) = &mut timing {
                                    stage.served = "cold-decode";
                                    stage.decode_done = Some(Instant::now());
                                }
                                #[cfg(test)]
                                folder_opening::round248_zoom_event(shot.jpg.as_deref(), folder_opening::ZoomEvent::Planes);
                                decoded_ms += t.elapsed().as_millis() as u64;
                                log_event(&format!(
                                    "roi full decode #{id} {}×{} (JPG via nvJPEG YUV) in {} ms",
                                    frame.w,
                                    frame.h,
                                    t.elapsed().as_millis()
                                ));
                                let Ok(src) = falcon_decode::try_shot_source_gamut(shot) else {
                                    sources.no_room(key, zoom_source::Work::Full, crop.full_bytes(), start_room);
                                    return Some(());
                                };
                                match sources.insert_planes(key, frame, src, protected) {
                                    Ok(Some(pair)) => pair,
                                    Ok(None) => return Some(()),
                                    Err(_) => { full_refused(); return Some(()); }
                                }
                            };
                            // Crop the requested rects' PLANES in parallel; the upload thread's
                            // fused pass converts each (src→dst on the GPU — the cached planes
                            // stay gamut-unconverted). meta.u0..v1 = the SNAPPED rect.
                            if let Some(stage) = &mut timing { stage.crop_start = Some(Instant::now()); }
                            let mut tiles = Vec::new();
                            if tiles.try_reserve_exact(src_rects.len()).is_err() {
                                crops_refused();
                                return Some(());
                            }
                            tiles.resize_with(src_rects.len(), || None);
                            let cropped = tiles.par_iter_mut().zip(&src_rects)
                                .try_for_each(|(slot, &(u0, v0, u1, v1, _out))| {
                                    let cut = || try_crop_region_yuv(
                                        &f.y, &f.cb, &f.cr, f.w, f.h, f.cw, f.ch, u0, v0, u1, v1,
                                    );
                                    #[cfg(test)]
                                    let cut = || sources.probe.crop(cut);
                                    *slot = cut()?.map(|c| {
                                        // v0.8.0: the SNAPPED source rect → display space (the
                                        // outward chroma snap stays a coverage superset there).
                                        let (du0, dv0, du1, dv1) =
                                            source_rect_to_display(turns, c.u0, c.v0, c.u1, c.v1);
                                        RoiYuvRes {
                                            meta: RoiRes {
                                                crop: crop.clone(), sampling: 1.0, timing: crate::zoom_trace::cropped(timing.as_deref()),
                                                id, gamut: dst, prof_gen, rgba: Vec::new(),
                                                w: c.w, h: c.h,
                                                u0: du0, v0: dv0, u1: du1, v1: dv1, source_dims: (f.w, f.h),
                                                turns,
                                            },
                                            planes: RoiYuvPlanes {
                                                y: c.y, cb: c.cb, cr: c.cr,
                                                w: c.w, h: c.h, cw: c.cw, ch: c.ch, src,
                                            },
                                        }
                                    });
                                    Ok(())
                                });
                            if let Err(error) = cropped {
                                if falcon_decode::is_oom(&error) { crops_refused(); }
                                return Some(());
                            }
                            for mut tile in tiles.into_iter().flatten() {
                                if let Some(t) = &mut tile.meta.timing { t.dispatched = Some(Instant::now()); }
                                let _ = roi_yuv_res_tx.send(tile);
                            }
                            Some(())
                        })();
                        if yuv_served.is_some() {
                            continue;
                        }
                        if key.destination().is_none() { continue; }
                        let mut cached = match sources.lookup(key.clone()) {
                            zoom_source::Lookup::Ready(pixels, served, stamps) => {
                                if let Some(t) = &mut timing {
                                    t.served = served;
                                    t.read_done = stamps.read;
                                    t.decode_done = stamps.decode;
                                    t.colour_done = stamps.colour;
                                }
                                Some(pixels)
                            }
                            zoom_source::Lookup::Moved | zoom_source::Lookup::NoRoom => continue,
                            zoom_source::Lookup::Cold => None,
                        };
                        if cached.is_some() { drop(card_input.take()); }
                        if cached.is_none() {
                            if let Some(shot) = snap.get(id) {
                                // Only a cold miss needs working room. A joined preparation
                                // owns its grant and lookup above never waits holding another.
                                let Some(grant) = work_room::native(&sources, work_room::Pool::Zoom, crop.full_bytes(),
                                    work_room::Priority::Current) else { continue };
                                key.follow(&grant);
                                let stop = grant.stop();
                                let t = Instant::now();
                                // RAW mode → develop to full-res RGB (correct colour/sharpening at 100%).
                                // A pair retains its finished-file fallback on a broken develop.
                                // A RAW-only camera preview belongs exclusively to Preview mode.
                                // G7: JPEG sources try nvJPEG FIRST (long_side=0 → native res on the
                                // hardware unit, ~tens of ms, zero CPU-pool contention) — the all-CPU
                                // `decode_full_rgb` (~0.5–1.5 s under fast-pool contention; the measured
                                // >3 s zoom-after-scrub) is now only the non-JPEG / no-CUDA fallback.
                                let mut via_gpu = false;
                                let cpu_decode = |timing: &mut Option<Box<crate::zoom_trace::TileTiming>>| {
                                    let observe = || {
                                        if let Some(stage) = timing { stage.read_done = Some(Instant::now()); }
                                    };
                                    let decode = || falcon_decode::admission::run(
                                        roll_thumbs::picture_path(shot).unwrap_or_else(|| std::path::Path::new("")),
                                        None,stop.clone(),|| falcon_decode::decode_full_rgb_observed(shot, observe));
                                    #[cfg(test)]
                                    let decode = || sources.probe.decode(false, || match sources.probe.room() {
                                        Some(bytes) => falcon_decode::admission::with_room(bytes as u64, decode),
                                        None => decode(),
                                    });
                                    decode()
                                };
                                let decoded = if want_raw {
                                    develop_raw_rgb_full(shot).or_else(|e| {
                                        if !shot.has_jpg || falcon_decode::is_oom(&e) { return Err(e); }
                                        log_event(&format!(
                                            "roi RAW develop #{id} failed ({e:?}) — falling back to JPG"
                                        ));
                                        cpu_decode(&mut timing)
                                    })
                                } else {
                                    // Native RGBI only here (the RGB source is cropped below).
                                    // A malformed stream gets the ordinary CPU recovery decision.
                                    let via = match roi_nv.as_mut().filter(|_| !skip_card_rgb && use_nvjpeg.load(Ordering::Relaxed)) {
                                        Some(dec) => match dec.request(&mut card_input, shot, Vec::new(), CardRequest::Rgb,
                                            cancelled, || {
                                                if let Some(stage) = &mut timing { stage.read_done = Some(Instant::now()); }
                                            }) {
                                            Ok(pixels) => pixels.and_then(DecodedPixels::into_rgb8),
                                            Err(DecodeError::Oom) => { full_refused(); continue; }
                                            Err(DecodeError::Cancelled | DecodeError::Changed) => continue,
                                            Err(_) => None,
                                        },
                                        None => None,
                                    };
                                    // macOS: no nvJPEG, so `via` is None above — try the Image I/O accel
                                    // decoder for JPEG/HEIC native RGB; Err(Unsupported) leaves it None →
                                    // the CPU `decode_full_rgb` below. Gated on the same accel toggle.
                                    #[cfg(target_os = "macos")]
                                    let via = if via.is_none() && use_nvjpeg.load(Ordering::Relaxed) {
                                        match roi_imageio.decode_full(shot) {
                                            Ok(pixels) => pixels.into_rgb8(),
                                            Err(DecodeError::Oom) => { full_refused(); continue; }
                                            Err(_) => None,
                                        }
                                    } else { via };
                                    match via {
                                        Some(v) => {
                                            drop(card_input.take());
                                            via_gpu = true;
                                            Ok(v)
                                        }
                                        None => match card_input.take() {
                                            Some(input) => input.cpu(None).map_err(Into::into),
                                            None => cpu_decode(&mut timing),
                                        },
                                    }
                                };
                                if stop.load(Ordering::Acquire) { continue; }
                                if let Ok((mut rgb, w, h)) = decoded {
                                    if let Some(stage) = &mut timing {
                                        stage.served = "cold-decode";
                                        stage.decode_done = Some(Instant::now());
                                    }
                                    // Colour-manage the zoom SOURCE once (every cached crop then inherits
                                    // it): source gamut → output gamut, matching the detail tier so a 100%
                                    // inspection shows the same correct colour. No-op when src==dst.
                                    let src = if want_raw { Gamut::Srgb } else {
                                        let Ok(src) = falcon_decode::try_shot_source_gamut(shot) else {
                                            sources.no_room(key, zoom_source::Work::Full, crop.full_bytes(), start_room);
                                            continue;
                                        };
                                        src
                                    };
                                    falcon_color::transform_rgb(&mut rgb, src, dst);
                                    if let Some(stage) = &mut timing { stage.colour_done = Some(Instant::now()); }
                                    #[cfg(test)]
                                    folder_opening::round248_zoom_event(shot.jpg.as_deref(), if via_gpu {
                                        folder_opening::ZoomEvent::CardRgb
                                    } else { folder_opening::ZoomEvent::Rgb });
                                    // v0.8.99 (H3a): the CPU arm names the REAL source format —
                                    // it printed a hard-coded "JPG" for every non-nvJPEG source,
                                    // so a HEIC zoom logged as a slow JPEG zoom. `kind_tag` renders
                                    // SrcKind::Jpeg as "JPG", so the JPEG strings are unchanged.
                                    let cpu_kind = format!("{} / CPU", kind_tag(shot.kind));
                                    decoded_ms += t.elapsed().as_millis() as u64;
                                    log_event(&format!(
                                        "roi full decode #{id} {w}×{h} ({}) in {} ms",
                                        if want_raw {
                                            "RAW develop"
                                        } else if via_gpu {
                                            "JPG via nvJPEG"
                                        } else {
                                            &cpu_kind
                                        },
                                        t.elapsed().as_millis()
                                    ));
                                    if key.colour_matches(Gamut::from_i32(output_gamut.load(Ordering::Relaxed) as i32)) {
                                        match sources.insert(key.clone(), (rgb, w, h), protected) {
                                            Ok(pixels) => cached = pixels,
                                            Err(_) => sources.no_room(key, zoom_source::Work::Full, zoom_source::rgb_bytes((w,h)), start_room),
                                        }
                                    }
                                } else if decoded.as_ref().is_err_and(|e| matches!(e.downcast_ref::<DecodeError>(),
                                    Some(DecodeError::Changed | DecodeError::Cancelled))) {
                                    continue;
                                } else if decoded.as_ref().is_err_and(falcon_decode::is_oom) {
                                    if let Err(e) = decoded { log_event(&format!("roi #{id} memory refusal — {e:#}")); }
                                    sources.no_room(key, zoom_source::Work::Full, crop.full_bytes(), start_room);
                                } else {
                                    // Memory refusals are handled above. A damaged source
                                    // still gets a folder-scoped failure mark and the
                                    // per-id skip at the loop top stops re-reading the whole file every
                                    // settle tick (the hot-loop DoS). Cleared on folder swap (apply_scan).
                                    log_event(&format!(
                                        "roi full decode #{id} failed — latched (#83/F9; clears on folder swap)"
                                    ));
                                    let mut failed = roi_failed.lock().unwrap_or_else(|e| e.into_inner());
                                    if let Some(at) = key.destination() { failed.insert(at); }
                                }
                            }
                        }
                        // Crop the requested rects (visible tile + neighbours) from this source IN
                        // PARALLEL, so dragging to a nearby area is instant (the tiles are cached).
                        if let Some(pixels) = cached {
                            #[cfg(test)]
                            folder_opening::round248_zoom_event(snap[id].jpg.as_deref(), folder_opening::ZoomEvent::Cropping);
                            let (rgb, w, h) = pixels.as_ref();
                            let (w, h) = (*w, *h);
                            if let Some(stage) = &mut timing { stage.crop_start = Some(Instant::now()); }
                            let mut tiles = Vec::new();
                            if tiles.try_reserve_exact(src_rects.len()).is_err() {
                                sources.no_room(key, zoom_source::Work::Crops, crop.crop_bytes(&req.rects), start_room);
                                continue;
                            }
                            tiles.resize_with(src_rects.len(), || None);
                            let cropped = tiles.par_iter_mut().zip(&src_rects)
                                .try_for_each(|(slot, &(u0, v0, u1, v1, out))| {
                                    let cut = || try_crop_region_norm(rgb, w, h, u0, v0, u1, v1, out);
                                    #[cfg(test)]
                                    let cut = || sources.probe.crop(cut);
                                    *slot = cut()?.map(
                                        |(rgba, ow, oh, cu0, cv0, cu1, cv1)| {
                                            // v0.8.0: clamped source rect → display space.
                                            let (du0, dv0, du1, dv1) =
                                                source_rect_to_display(turns, cu0, cv0, cu1, cv1);
                                            RoiRes {
                                                crop: crop.clone(),
                                                sampling: crate::roi::crop_sampling((cu0, cv0, cu1, cv1), (w, h), ow.max(oh)),
                                                timing: crate::zoom_trace::cropped(timing.as_deref()),
                                                id, gamut: dst, prof_gen, rgba, w: ow, h: oh,
                                                u0: du0, v0: dv0, u1: du1, v1: dv1, source_dims: (w, h),
                                                turns,
                                            }
                                        },
                                    );
                                    Ok(())
                                });
                            if let Err(error) = cropped {
                                if falcon_decode::is_oom(&error) {
                                    sources.no_room(key, zoom_source::Work::Crops, crop.crop_bytes(&req.rects), start_room);
                                }
                                continue;
                            }
                            for mut tile in tiles.into_iter().flatten() {
                                if let Some(t) = &mut tile.timing { t.dispatched = Some(Instant::now()); }
                                let _ = roi_res_tx.send(tile);
                            }
                        }
                    }
                }));
                if roi_res.is_err() {
                    log_event("ROI worker panicked — recovered, zoom tiles skipped");
                }
                if decoded_ms > 0 {
                    roi_decode_ms[usize::from(req.compare)].store(decoded_ms.min(u64::from(u32::MAX)) as u32, Ordering::Relaxed);
                }
                roi_busy.store(false, Ordering::Relaxed);
            }
        });
    }
}

pub(crate) fn start_dims(
    shots: &Arc<Mutex<identity::LiveList>>,
    generation: &Arc<AtomicU64>,
    dims_res_tx: &Sender<tick::DimsAnswer>,
    dims_req_rx: Receiver<(usize, u64)>,
) {
    {
        let shots = shots.clone();
        let generation = generation.clone();
        let dims_res_tx = dims_res_tx.clone();
        std::thread::spawn(move || {
            while let Ok((id, req_gen)) = dims_req_rx.recv() {
                let (snap, g) = {
                    let s = shots.lock().unwrap_or_else(|e| e.into_inner());
                    (s.clone(), generation.load(Ordering::Relaxed))
                };
                if g != req_gen {
                    continue;
                }
                let dims = snap.get(id).and_then(|shot| {
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| source_dimensions(shot)))
                        .unwrap_or(None)
                });
                // Lane Z (glass trial, 13 November 2026): A RAW-ONLY SHOT'S TRUE SIZE. The header probe
                // answers `None` for a shot whose picture is its RAW (RAW-only, or a passenger), so the
                // zoom chip had nothing to measure against and showed "—". Its RAW's developed size is
                // read from the metadata here (no develop), on this same thread, for the same request:
                // the probe's rules are this request's rules, so it reads only a photo on screen
                // (the settled current photo, the focused A/B half, the zoomed photo), never one prepared
                // ahead or scanned. `raw_picture_dimensions` answers `None` (opening nothing) for a
                // shot with a finished picture, so Preview mode on a pair still reads no RAW.
                let raw_dims = if dims.is_some() {
                    None
                } else {
                    snap.get(id).and_then(|shot| {
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            falcon_decode::raw_picture_dimensions(shot)
                        }))
                        .unwrap_or(None)
                    })
                };
                let size = dims.map(tick::PictureSize::Finished).or_else(|| raw_dims.map(tick::PictureSize::Developed));
                let _ = dims_res_tx.send((id, g, size));
            }
        });
    }
}

/// THE WORK BEFORE SLINT DRAWS A FRAME, IN ITS ORDER (Slint's `BeforeRendering`; LGLASS, 25 November 2026):
/// 1. `edge_switch`: the soft edge decides `stage-under-on` for this frame (`glass_trial::Glass::edge_switch`), so the
///    Library's roll is drawn for the reach (`under-top`) the window is laid out with;
/// 2. `roll`: the Library's roll draws its picture and writes what stands on it (`RollView::render`): the slice headings,
///    the cards' labels and the FLOATING HEADING's words and place (`roll-float`, `roll-float-on`);
/// 3. when the floating heading changed in that step, the change handlers its writes queued run now: Slint ran the
///    frame's handlers before this notifier, so without this run the heading's glass spot (`GlassSpot`, roll.slint) would
///    report its new rectangle only in the next frame, the glass would be planned for the old one, and the heading would
///    show its solid look for one frame at every change of slice. The run is Slint's own (`ChangeTracker`), with no
///    dependency taken for the frame's redraw (as Slint runs them before a frame);
/// 4. `plan`: the glass planner reads every host's report and writes the slots (`glass_trial::Glass::before_render`), so
///    each surface's `fits` holds in this frame;
/// 5. when the planner still changed the reach (the first frame after the new glass turns on, or the frame it stops),
///    the roll is drawn again for it, so its picture is never stretched to another reach for a frame.
///
/// The rows: `library_glass_tests::the_floating_headings_glass_fits_in_the_frame_its_slice_changes`.
pub(crate) fn before_drawing(app: &MainWindow, edge_switch: impl FnOnce(), mut roll: impl FnMut(), plan: impl FnOnce()) {
    edge_switch();
    let reach = app.get_under_top();
    let float = (app.get_roll_float(), app.get_roll_float_on());
    roll();
    if (app.get_roll_float(), app.get_roll_float_on()) != float {
        i_slint_core::properties::evaluate_no_tracking(i_slint_core::properties::ChangeTracker::run_change_handlers);
    }
    plan();
    if app.get_under_top() != reach {
        roll();
    }
}

pub(crate) struct NotifierCaptures {
    pub(crate) glass_renderer: window_glass::RendererBridge,
    pub(crate) roll_n: Rc<RefCell<roll_view::RollView>>,
    pub(crate) gpu_n: Rc<RefCell<Option<Gpu>>>,
    pub(crate) oom_n: Arc<AtomicBool>,
    pub(crate) gpu_lost_n: Arc<AtomicBool>,
    pub(crate) upload_gpu_tx_n: Rc<RefCell<Option<Sender<Gpu>>>>,
    pub(crate) memo_write_n: MemoWrite,
    #[cfg(windows)]
    pub(crate) aw_dwm: slint::Weak<MainWindow>,
    pub(crate) aw_frame: slint::Weak<MainWindow>,
    pub(crate) aw_gpu: slint::Weak<MainWindow>,
    pub(crate) boot_t_frame: Instant,
    pub(crate) pre_main_ms_frame: u64,
    pub(crate) setup_at: Cell<Option<Instant>>,
    pub(crate) first_frame_logged: Cell<bool>,
    pub(crate) first_photo_logged: Cell<bool>,
    pub(crate) film_frames: Rc<Film>,
    pub(crate) last_win_sf: Cell<f32>,
    pub(crate) present_frames_n: Rc<Cell<u32>>,
    pub(crate) frame_prof_on: bool,
    pub(crate) this_before: Cell<Option<Instant>>,
    pub(crate) gpu_memory_setup: gpu_memory::GpuMemory,
    #[cfg(windows)]
    pub(crate) report_shader_package: Cell<bool>,
    pub(crate) dbg_chrome_armed: bool,
}

// Keep the notifier’s original conversions and callback body.
pub(crate) fn install_notifier(app: &MainWindow, shared: &Shared, input: NotifierCaptures) -> Result<(), Box<dyn Error>> {
    let NotifierCaptures {
        glass_renderer,
        roll_n,
        gpu_n,
        oom_n,
        gpu_lost_n,
        upload_gpu_tx_n,
        memo_write_n,
        #[cfg(windows)]
        aw_dwm,
        aw_frame,
        aw_gpu,
        boot_t_frame,
        pre_main_ms_frame,
        setup_at,
        first_frame_logged,
        first_photo_logged,
        film_frames,
        last_win_sf,
        present_frames_n,
        frame_prof_on,
        this_before,
        gpu_memory_setup,
        #[cfg(windows)]
        report_shader_package,
        dbg_chrome_armed,
    } = input;
    // The owners' cells the notifier reads: the window chrome's settle record, folder opening's scan tags and
    // photo-presented notification, and the start screen's pinned folders.
    #[cfg(windows)]
    let cs_dwm = shared.window_chrome.chrome_settle.clone();
    let photo_presented_frame = shared.folder_opening.scans().photo_presented.clone();
    let scan_id_frame = shared.folder_opening.scans().scan_id.clone();
    let photo_open_id_frame = shared.folder_opening.scans().photo_open_id.clone();
    let pinned_frame = shared.pinned.clone();
    // A new Library size or first visit can request much more than one window
    // of textures. The draw reports its exact allocation before creating it.
    let window = shared.downgrade();
    roll_n.borrow_mut().before_graphics_allocation(Box::new(move |bytes, existing| {
        let Some(shared) = window.upgrade() else { return };
        let Some(local) = shared.render.local.get().filter(|l| l.bg_enabled) else { return };
        let cells = &shared.render.cells;
        let fast = &shared.thumbnails.fast;
        let photo_bytes = background_memory::cache_bytes(fast, &cells.detail);
        if photo_bytes == 0 { return; }
        let now = Instant::now();
        let free = available_graphics(cells, local.gpu_memory.latest(now), local.integrated.get().copied().unwrap_or(false),
            existing.saturating_add(photo_bytes));
        if local.background_t.borrow_mut().reserve_library(bytes, free) {
            let c = *shared.photos.current.borrow();
            let explicit = requested_photos(&shared, c, shared.photos.len.load(Ordering::Relaxed));
            let released = background_memory::release_to(0, &|i| i.abs_diff(c), &explicit,
                fast, &cells.detail, &shared.thumbnails.fast_gen);
            if released.bytes > 0 { release_upload_memory(cells); }
        }
    }));
    let zoom_window = shared.downgrade();
    let strip_frame = shared.clone();
    // LAG4: the work done ahead of a first use starts once a picture has reached the screen and the photo Falcon was
    // started with is shown, or there is none (`first_use::after_picture`).
    let open_in_flight = shared.folder_opening.scans().in_flight_probe();
    let first_use_ready: Rc<dyn Fn(&MainWindow) -> bool> = Rc::new(move |a: &MainWindow| {
        i_slint_renderer_femtovg::backdrop::presented_pictures() > 0 && crate::first_use::first_photo_settled(a, open_in_flight(a))
    });

    app.window().set_rendering_notifier(move |state, api| {
        // LAG4 (1 December 2026): what a first menu, panel or Library visit would make inside its picture is prepared
        // after the first photo is on screen (`first_use`; one thread-local read once the work has started).
        if let (slint::RenderingState::AfterRendering, slint::GraphicsAPI::WGPU29 { device, .. }) = (&state, api) {
            crate::first_use::after_picture(&aw_frame, device, &first_use_ready);
        }
        if matches!(state, slint::RenderingState::AfterRendering) {
            if support::diagnostic_logging_enabled() && crate::zoom_trace::active() {
                if let (Some(a), Some(w)) = (aw_frame.upgrade(), zoom_window.upgrade()) {
                    crate::zoom_trace::drawn(&a, &w);
                }
            }
            film_frames.note_presented();
            late_frames::draw("glass_after", || glass_renderer.after_render(&aw_frame));
            #[cfg(target_os = "macos")]
            if let Some(a) = aw_frame.upgrade() {
                if let Some(view) = mac_ns_view_of(a.window()) {
                    support::retry_metal_layer_colorspace(view, a.get_output_gamut());
                }
            }
        }
        // v0.8.150 (J2): ONE increment per frame Slint drew — the app's only honest frame counter.
        // FIRST in the notifier so nothing later in this closure can `return` past it.
        if matches!(state, slint::RenderingState::BeforeRendering) {
            present_frames_n.set(present_frames_n.get().saturating_add(1));
            // FALCON_DEBUG_FLOAT_DRAG: the frame's start, kept only while that switch's drag runs (one
            // relaxed load and a branch otherwise).
            float_drag_probe::note_frame();
        }
        // The picture's own time on the interface thread (`BeforeRendering` to `AfterRendering`: the hooks below and
        // Slint's drawing), for the recorder for late pictures and, armed, the frame profile's `draw`.
        match state {
            slint::RenderingState::BeforeRendering => {
                // Nothing with the instruments off (`late_frames::on`: one check).
                this_before.set(late_frames::render_begin());
            }
            slint::RenderingState::AfterRendering => {
                // The gap between two pictures is taken at the present's completion, which the frame trace reports
                // (`window_glass::RendererBridge::observe_present`). The trace runs only with Diagnostic logging on;
                // without it (the frame profile, a debug build's recorder) the picture is closed here, when its own
                // drawing has ended.
                let animating = || aw_frame.upgrade().is_some_and(|a| a.window().has_active_animations());
                if let Some(us) = late_frames::render_end(this_before.take(), animating) {
                    if frame_prof_on {
                        support::note_frame_draw(us);
                    }
                }
            }
            // A teardown/setup pair (a backend switch, a device loss) is not a dropped frame:
            // drop the anchor so the first frame after it does not book the outage as one gap.
            _ => {
                this_before.set(None);
                late_frames::forget_present();
            }
        }
        // boot: FIRST frame after RenderingSetup (one-shot, always-on, one line) — the window from
        // RenderingSetup to first paint is where wgpu compiles the renderer's shaders. `since process
        // create` ties it back to the killer line so the whole launch reads as one timeline.
        if matches!(state, slint::RenderingState::BeforeRendering) && !first_frame_logged.get() {
            if let Some(s) = setup_at.get() {
                first_frame_logged.set(true);
                log_event(&format!(
                    "boot: first frame {} ms after RenderingSetup ({} ms since process create)",
                    s.elapsed().as_millis(),
                    pre_main_ms_frame + boot_t_frame.elapsed().as_millis() as u64
                ));
            }
        }
        // A window's first paint can still be the scanning state. Report the first
        // completed render with a photo separately so faster chrome cannot hide a
        // slow requested image. No per-frame clock or log after that first photo.
        if matches!(state, slint::RenderingState::AfterRendering) && !first_photo_logged.get()
            && aw_frame.upgrade().is_some_and(|a| a.get_photo_ready())
        {
            first_photo_logged.set(true);
            log_event(&format!("boot: first photo rendered ({} ms since process create)",
                pre_main_ms_frame + boot_t_frame.elapsed().as_millis() as u64));
        }
        if matches!(state, slint::RenderingState::AfterRendering)
            && aw_frame.upgrade().is_some_and(|a| a.get_opening_photo() && (a.get_photo_ready() || a.get_cur_failed()))
        {
            let id = scan_id_frame.load(Ordering::Relaxed);
            let (seen, wake) = &*photo_presented_frame;
            let mut seen = seen.lock().unwrap_or_else(|e| e.into_inner());
            if *seen != id && photo_open_id_frame.load(Ordering::Relaxed) == id {
                *seen = id;
                let state = if aw_frame.upgrade().is_some_and(|a| a.get_photo_ready()) { "first photo presented" } else { "requested photo failed" };
                log_event(&format!("scan: request {id} {state}; continuing folder scan"));
                wake.notify_all();
            }
        }
        // v0.8.46 (Item 2): win-sf sync (see the Cell above).
        if matches!(state, slint::RenderingState::BeforeRendering) {
            if let Some(a) = aw_frame.upgrade() {
                let sf = a.window().scale_factor();
                if (sf - last_win_sf.get()).abs() > 1e-4 {
                    last_win_sf.set(sf);
                    a.set_win_sf(sf);
                }
                // Each hook below is timed under its own name (`late_frames::draw`): the slowest is the `perf:`
                // line's `worst_draw_step=` and the recorder for late pictures' `draw=`. (The tick an input woke from
                // rest has run before this hook, at the start of the draw: `frame_control::wake_at_draw`.)
                // A2b (finding 3): the line icons' drawings for this frame's scale, before it is drawn.
                late_frames::draw("device_scale", || sync_device_scale(&a));
                // The filmstrip's place and the tile slide's clock for this picture: the tick's curves at this
                // picture's own time (`filmstrip::before_picture`, `delete_recover::picture_tile_slide`), before the
                // glass planner reads where the tiles are. A glide or a slide that still runs asks for the next picture.
                late_frames::draw("strip", || {
                    let now = Instant::now();
                    if i_slint_core::properties::evaluate_no_tracking(|| {
                        let glide = strip_frame.strip_before_picture(&a, now);
                        crate::delete_recover::picture_tile_slide(&a, &strip_frame.thumbnails.film, now) || glide
                    }) {
                        i_slint_core::animations::animation_tick();
                    }
                });
                // The progress bars (the reading line's, the export card's): where each stands at this picture's time
                // (`bar_ease::before_picture`); one that still eases asks for the next picture.
                late_frames::draw("bars", || {
                    if i_slint_core::properties::evaluate_no_tracking(|| crate::bar_ease::before_picture(&a, Instant::now())) {
                        i_slint_core::animations::animation_tick();
                    }
                });
                // The front page of folder cards: laid out again for this frame's width and scroll place (one check
                // while no page is open).
                late_frames::draw("front_page", || crate::front_page_view::before_render(&a));
                // The start screen's pinned folders: laid out for this frame's width, and the cards in view reported
                // (one check while the screen is hidden).
                late_frames::draw("pinned", || {
                    if let Ok(mut pins) = pinned_frame.try_borrow_mut() {
                        pins.before_render(&a);
                    }
                });
                // The soft edge's switch, the Library's roll (its picture for this frame: one check and nothing else
                // while the Library is not mounted; it records and draws, never reads, decodes, uploads or waits), and
                // the glass planner, in the order `before_drawing` gives them.
                before_drawing(
                    &a,
                    || late_frames::draw("edge_switch", || glass_renderer.edge_switch(&a)),
                    || {
                        late_frames::draw("roll", || {
                            if let Ok(mut r) = roll_n.try_borrow_mut() {
                                if let slint::GraphicsAPI::WGPU29 { instance, device, queue, .. } = api {
                                    r.render(&a, Some((device, queue, instance)));
                                }
                            }
                        })
                    },
                    || late_frames::draw("glass_plan", || glass_renderer.before_render(&a)),
                );
            }
        }
        // v0.8.23 H-b evidence tap (FALCON_DEBUG_CHROME=1 only): at present time, compare the
        // winit window size against the Slint root's own idea of its size. A mismatch here =
        // the app is composing a frame for a stale geometry (property lag). NOTE the true
        // swapchain extent is NOT app-observable (Slint owns the surface configure) — this tap
        // covers the app-visible half of H-b only; logs ONLY on disagreement (silent when clean).
        if dbg_chrome_armed && matches!(state, slint::RenderingState::BeforeRendering) {
            if let Some(a) = aw_frame.upgrade() {
                let win = a.window().size();
                let sf = a.window().scale_factor();
                let rw = (a.get_dbg_logical_w() * sf).round() as u32;
                let rh = (a.get_dbg_logical_h() * sf).round() as u32;
                if rw.abs_diff(win.width) > 2 || rh.abs_diff(win.height) > 2 {
                    log_event(&format!(
                        "dbg-frame MISMATCH at present: winit={}x{} slint-root={rw}x{rh} (physical)",
                        win.width, win.height
                    ));
                }
            }
        }
        if let (
            slint::RenderingState::RenderingSetup,
            slint::GraphicsAPI::WGPU29 { instance, device, queue, .. },
        ) = (state, api)
        {
            log_event("wgpu device captured (RenderingSetup)");
            #[cfg(windows)]
            if report_shader_package.replace(false) && support::diagnostic_logging_enabled() {
                // The guard borrows this live device only for a read of its package status.
                if let Some(hal) = unsafe { device.as_hal::<wgpu::hal::api::Dx12>() } {
                    let status = hal.shipped_shader_status();
                    let present = if status.present { "yes" } else { "no" };
                    let refused = if status.refused == 0 && !matches!(status.reason, "absent" | "ok") {
                        "unknown".to_owned()
                    } else { status.refused.to_string() };
                    let producer = status.producer_version.map(|[a, b, c, d]| format!("{a}.{b}.{c}.{d}")).unwrap_or_default();
                    let load = status.load_time.map(|t| format!("{}us", t.as_micros())).unwrap_or_default();
                    log_event(&format!("boot: shipped shaders present={present} entries={} refused={refused} reason={} producer_version={producer} load={load}",
                        status.entries, status.reason));
                }
            }
            #[cfg(windows)]
            if support::diagnostic_logging_enabled() && std::env::var("FALCON_PACKAGE_SHADER_PROBE").as_deref() == Ok("photo") {
                glass_startup::photo_stages(device).expect("prepare packaging photo pipelines");
            }
            gpu_memory_setup.start(device);
            // v0.8.148 (E5): THE DEVICE-TOPOLOGY MEASUREMENT. Slint builds this device from
            // `WGPUSettings::default()` — wgpu's DEFAULT limits — and the HEIC assembly needs a
            // storage binding big enough for a whole mosaic (a 48 MP photo's is 198180864 B).
            // Publish the real figure so the probe's verdict quotes THIS machine rather than a spec.
            hwheic::note_render_storage_limit(device.limits().max_storage_buffer_binding_size);
            // v0.8.165 (WAVE 1, iGPU deliverable 2): and the renderer's own max texture dimension,
            // for the same reason and from the same authority. A GPU-coloured HEIC frame is handed
            // to `create_texture_rgba` at exactly the size the assembly produced it, with no CPU
            // stage in between that could resize it — so the hardware router must be able to ask
            // this device, BEFORE it spends a decoder session, whether the result would fit. This
            // box reports 32768; an Intel iGPU commonly reports 16384, and a constant would be
            // wrong on one of them.
            hwheic::note_render_max_texture(device.limits().max_texture_dimension_2d);
            // A3c (ruling 3): the zoom tile's grown cap never passes what this device holds.
            roi::RENDER_MAX_TEX.store(device.limits().max_texture_dimension_2d, Ordering::Relaxed);
            // v0.8.29 boot: adapter inventory. The notifier hands us instance/device/queue but NOT the
            // Adapter the device was built from (wgpu 29 exposes no device→adapter path), so we enumerate
            // the instance's adapters and log each. On a single-GPU box (the field case: Arc iGPU only) the
            // list IS the selected adapter; on a hybrid box it lists every candidate and the HighPerformance
            // pick (see the "power preference" line) is the discrete entry. The instance's own backend mask
            // (WGPU_BACKEND-restricted) already narrows the list. This is the shader-driver identity we need.
            setup_at.set(Some(std::time::Instant::now()));
            if let Some(list) = poll_once_ready(instance.enumerate_adapters(wgpu::Backends::all())) {
                log_event(&format!(
                    "boot: {} wgpu adapter(s) enumerated (selected one among them):",
                    list.len()
                ));
                for ad in &list {
                    let gi = ad.get_info();
                    log_event(&format!(
                        "boot: adapter '{}' backend={} driver='{} {}' type={:?}",
                        gi.name, gi.backend, gi.driver, gi.driver_info, gi.device_type
                    ));
                }
            } else {
                log_event("boot: adapter enumerate would block (unexpected off-WASM) — skipped");
            }
            // v0.8.39 + ITEM 2: name the SELECTED adapter — the inventory above lists every candidate but
            // never the pick. request_adapter on the ALREADY-created instance is cheap (no new driver init)
            // and applies the SAME power preference Slint used, so it resolves to Slint's chosen adapter. On
            // an organic boot this backend is MEMOIZED (persisted on the next settings save) so the next
            // launch constrains straight to it. The preference is recomputed locally (same deterministic
            // value from_env().unwrap_or(HighPerformance)) to avoid capturing it into the notifier.
            let sel_pref = wgpu::PowerPreference::from_env().unwrap_or_else(default_power_pref);
            match poll_once_ready(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: sel_pref,
                force_fallback_adapter: false,
                compatible_surface: None,
            })) {
                Some(Ok(sel)) => {
                    let gi = sel.get_info();
                    glass_trial::note_adapter(gi.clone()); // the glass trial's log names the adapter
                    let token = gi.backend.to_str();
                    log_event(&format!(
                        "boot: selected adapter '{}' backend={token} driver='{} {}'",
                        gi.name, gi.driver, gi.driver_info
                    ));
                    match memo_write_n {
                        MemoWrite::Full => {
                            // v0.8.43: PRESERVE the auto-tune timing table (auto_tune stashed it before the
                            // select) while stamping this boot's winning backend + adapter.
                            let mut m = gpu_memo_snapshot();
                            m.backend = token.to_string();
                            m.adapter = gi.name.clone();
                            set_gpu_memo(m);
                            log_event(&format!(
                                "boot: memoizing GPU backend={token} adapter='{}' — persists on the next settings save (WGPU_BACKEND=auto re-detects)",
                                gi.name
                            ));
                        }
                        MemoWrite::RefreshAdapter => {
                            let mut m = gpu_memo_snapshot();
                            if m.adapter != gi.name {
                                log_event(&format!(
                                    "boot: memo adapter-name refreshed '{}' → '{}'",
                                    m.adapter, gi.name
                                ));
                                m.adapter = gi.name.clone();
                                set_gpu_memo(m);
                            }
                        }
                        MemoWrite::Skip => {}
                    }
                    // v0.8.43: surface this boot's live backend + adapter + the measured timing table to the
                    // DEVELOPER card, regardless of the memo-write policy (env-forced/pinned boots show it too).
                    if let Some(a) = aw_gpu.upgrade() {
                        a.set_gpu_cur_backend(token.into());
                        a.set_gpu_cur_adapter(gi.name.as_str().into());
                        a.set_gpu_timings(gpu_memo_snapshot().timings.as_str().into());
                    }
                }
                Some(Err(e)) => log_event(&format!(
                    "boot: selected-adapter probe found no adapter ({e}) — memo unchanged this boot"
                )),
                None => log_event("boot: selected-adapter probe would block — memo unchanged this boot"),
            }
            // Route UNCAPTURED wgpu errors here instead of wgpu's default handler, which PANICS the
            // process. ALL texture uploads (fast/detail/ROI) run unguarded — no per-upload error
            // scope, because the scope needs a device poll that drains the whole GPU queue and froze
            // compare dual-scrub. Slint's renderer also allocates outside any scope. So an out-of-memory
            // error anywhere lands HERE, and what it leaves depends on which driver call ran out
            // (wgpu-core 29.0.3, `Device::handle_hal_error` and `handle_hal_error_with_nonfatal_oom`):
            // - creating a buffer, texture, sampler or query set: NOT fatal. That one object is invalid,
            //   the device lives, and the tick's step-1b recovery (flagged here) frees VRAM and shrinks
            //   the budgets so the app goes on;
            // - ANY other driver call (a submit, a map, a view, a bind group, a command encoder, the
            //   staging buffer of a `queue.write_*` or of a buffer made with contents, a fence wait):
            //   it LOSES THE WHOLE DEVICE. wgpu calls the device-lost callback below first, inside the
            //   failing call, and then delivers this error; the tick sees the latch and goes to the
            //   restart prompt without running the recovery, which would have nothing left to save.
            // The log line names the call and the object (`uncaptured_oom_line`), so a reader can tell
            // which of the two it was.
            let oom = oom_n.clone();
            let gpu_lost_uc = gpu_lost_n.clone(); // M1: silence the op-error storm once the device is lost
            let gpu_memory_uc = gpu_memory_setup.clone(); // the laptop log: DXGI's last reading, never waited for
            // 18 November 2026: the upload pool's out-of-memory refusals (silent until now) go to this log too.
            oom_watch::set_pool_note();
            // HAL diagnostic readers must not mistake a Vulkan probe/RAW device for this renderer.
            // SAFETY: inspect only the actual backend tag at setup; retain no HAL handle.
            #[cfg(windows)]
            hal_diag::note_render_backend(unsafe { device.as_hal::<wgpu::hal::api::Vulkan>() }.is_some());
            device.on_uncaptured_error(std::sync::Arc::new(move |e: wgpu::Error| match e {
                ref e @ wgpu::Error::OutOfMemory { .. } => {
                    // v0.8.174 (F1): raise the BENCHMARK's own latch BESIDE the tick's flag — never
                    // instead of it. The tick CONSUMES `vram_oom` by swap (`render_upload::step_vram_recovery`),
                    // so a probe loop reading the same cell would either miss the signal or steal the
                    // recovery's. This one is armed at the start of each run and read, never taken.
                    // It is also why the 08-07 laptop's loop ran to completion on error textures:
                    // the handler LOGGED and nothing else, and every reader of that log was a human.
                    support::bench_oom_signal();
                    // Only log the first OOM of a storm (reset by the tick) so the log isn't flooded.
                    // 18 November 2026: with the thread, the allocator's last sample (taken on the tick: this runs
                    // inside a wgpu call, so the device is not called here) and the system's commit. The laptop log
                    // (A2 to A4): then Falcon's own commit and handles, DXGI's, the Vulkan heaps' and the HEIC device's
                    // last samples with their ages (Windows), the graphics library's recorded refusal (`hal_diag`), and
                    // true words when the device-lost callback already fired inside this same failing call.
                    if !oom.swap(true, Ordering::Relaxed) {
                        let now = std::time::Instant::now();
                        let context = if support::diagnostic_logging_enabled() {
                            let mut s = oom_watch::oom_words(
                                &oom_watch::thread_label(),
                                oom_watch::last_sample().as_ref(),
                                now,
                                oom_watch::sys_memory(),
                                oom_watch::SAMPLES,
                            );
                            if cfg!(windows) {
                                s.push_str(&oom_watch::more_words(&oom_watch::More::now(gpu_memory_uc.last_any()), now));
                            }
                            oom_watch::push_part(&mut s, &hal_diag::refusal_words());
                            s
                        } else {
                            String::new()
                        };
                        log_event(&format!("{}{context}", uncaptured_oom_line(e, gpu_lost_uc.load(Ordering::Relaxed))));
                    }
                }
                // M1 (v0.8.73): a device loss (TDR) fails EVERY in-flight submit/create → a non-OOM error
                // per op per frame. Once the device-lost callback below has latched, the authoritative
                // "gpu: device lost" line is already logged — suppress the per-op storm. Pre-latch (a
                // `device.destroy()`, whose callback fires on the next poll) the first errors still log.
                e => {
                    if !gpu_lost_uc.load(Ordering::Relaxed) {
                        log_event(&format!("wgpu uncaptured error (non-OOM): {e}"));
                    }
                }
            }));
            // M1 (v0.8.73): device-loss survival. Install a device-lost callback on the SHARED device —
            // the ONE authoritative, one-shot signal the app can catch (the main-window surface present is
            // Slint's, not app-observable). A loss through a failing driver call fires it at once, inside that
            // call; a `device.destroy()` fires it on the next device.poll() (the upload thread polls
            // continuously). Latches `gpu_lost` + logs ONE line; the tick then halts the pumps + exits
            // to the restart prompt. Replaces any callback Slint installed — its FemtoVG renderer installs
            // none (it handles surface loss via get_current_texture), so this is safe. Not recoverable
            // in-process: Slint 1.17 owns this device (Automatic config) with no device re-setup path, so
            // full Tier-B recovery is architecturally blocked; SURVIVE is the honest tier.
            let gpu_lost_cb = gpu_lost_n.clone();
            // The new glass reads the same latch: the kept panel's flag log stops reading its buffers once the
            // device is lost (wgpu-core destroys a lost device's buffers; a read then panics).
            glass_backdrop::note_lost_latch(gpu_lost_n.clone());
            device.set_device_lost_callback(move |reason, msg| {
                // swap → the FIRST signal is actionable (device_lost_action); a repeat is swallowed
                // (no double-log / no second prompt). The wgpu callback is FnOnce, but a defensive
                // idempotent latch costs nothing and documents the contract.
                if matches!(device_lost_action(gpu_lost_cb.swap(true, Ordering::Relaxed)), DeviceLostAction::Latch) {
                    let r = match reason {
                        wgpu::DeviceLostReason::Destroyed => "destroyed",
                        _ => "driver reset / unknown",
                    };
                    let tail = if msg.is_empty() { String::new() } else { format!(" — {msg}") };
                    // 18 November 2026: the thread whose call lost it (the drawing thread or the upload thread).
                    log_event(&format!("gpu: device lost ({r}) — restart needed{tail} — thread {}", oom_watch::thread_label()));
                }
            });
            // M1 dev instrument (like the sim-VRAM control): FALCON_SIM_DEVICE_LOST=<ms> destroys the SHARED
            // device after <ms> to exercise the loss path end-to-end (the callback fires on the next poll).
            // A detached thread so it fires independent of the UI loop. Never armed in normal use.
            if let Ok(v) = std::env::var("FALCON_SIM_DEVICE_LOST") {
                let ms: u64 = v.trim().parse().unwrap_or(4000);
                let dev = device.clone();
                log_event(&format!(
                    "dev: FALCON_SIM_DEVICE_LOST armed — will destroy the shared wgpu device in {ms} ms (device-loss survival test)"
                ));
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                    log_event("dev: simulating device loss now — device.destroy()");
                    dev.destroy();
                    // The device-lost closure fires on the next maintain — poll now so the callback
                    // latches promptly (before Slint's next redraw can race the loop-exit path).
                    let _ = dev.poll(wgpu::PollType::Poll);
                });
            }
            *gpu_n.borrow_mut() = Some((device.clone(), queue.clone()));
            // U1: hand the upload THREAD its own (device, queue) clones — it blocks on this
            // channel until the renderer exists, then owns every frame/tile staging memcpy.
            if let Some(tx) = upload_gpu_tx_n.borrow_mut().take() {
                let _ = tx.send((device.clone(), queue.clone()));
            }
            // v0.8.20 (was the v0.8.10 ROUND backstop): DWM rounding OFF — the app's 16px arc is
            // the only rounding (see fn doc). Installed here because the winit window is
            // guaranteed alive once rendering is set up — and RenderingSetup re-fires if the
            // window/renderer is ever recreated, re-applying the attribute to the fresh HWND.
            // v0.8.23: apply the LIVE settle state, not a constant — if a renderer recreation
            // lands mid-transition the transient ROUND mask must survive it.
            #[cfg(windows)]
            if let Some(a) = aw_dwm.upgrade() {
                set_dwm_corner_pref(&a, cs_dwm.dwm_round.get());
            }
        }
    })?;
    Ok(())
}

pub(crate) struct UploadLane {
    pub(crate) upload_job_tx: std::sync::mpsc::SyncSender<UploadJob>,
    pub(crate) stage_release: Arc<AtomicBool>,
    pub(crate) stage_resident: Arc<AtomicU64>,
    pub(crate) stage_kept: Arc<AtomicU64>,
    pub(crate) upload_degraded: Arc<AtomicU32>,
    pub(crate) upload_focus: Arc<Mutex<Option<(u64, usize)>>>,
    pub(crate) upload_gpu_tx_slot: Rc<RefCell<Option<Sender<Gpu>>>>,
    pub(crate) upload_done_rx: Receiver<UploadDone>,
    pub(crate) yuv_enabled: Arc<AtomicBool>,
}

pub(crate) fn start_upload(actual_vram: u64, output_gamut: &Arc<AtomicU32>, async_blur: &Arc<AtomicBool>, detail_sched: &Arc<AtomicBool>, upload_zoom_sharp: &Arc<AtomicBool>, gpu_lost: &Arc<AtomicBool>, ram_l2: &Arc<AtomicBool>) -> UploadLane {
    // GPU fast-tier colour-transform pipeline (CM-1.1) — built lazily on first wide-gamut need.
    // U1 (PLAN §39.2): the upload thread — owns every frame/tile texture write (the ~1 ms/MB
    // staging memcpy that used to live inside the 16 ms tick, governed + banded). Bounded job
    // queue = backpressure; finished textures return via `upload_done_rx` (drained by the tick).
    // The CM (colour-managed) pipeline lives on the thread with the writes it transforms.
    let (upload_job_tx, upload_job_rx) = std::sync::mpsc::sync_channel::<UploadJob>(8);
    // Stage 4: see `support::StageLink` (the spawn below).
    let stage_release = Arc::new(AtomicBool::new(false));
    let stage_resident = Arc::new(AtomicU64::new(0));
    let stage_kept = Arc::new(AtomicU64::new(0)); // stage 5: the kept source textures' part of it (card memory)
    let (upload_done_tx, upload_done_rx) = channel::<UploadDone>();
    let (upload_gpu_tx, upload_gpu_rx) = channel::<Gpu>();
    // U2: trips OFF if the fused YUV pipeline ever fails to build — the detail worker then stops
    // producing YUV payloads (a re-request would otherwise loop back into the broken pipeline).
    let yuv_enabled = Arc::new(AtomicBool::new(true));
    // D4: degradation bits from the upload thread (YUV-pipeline fail / job panic) — the tick
    // drains them into the events centre so they're never silent.
    let upload_degraded = Arc::new(AtomicU32::new(0));
    // v1.0.6: the displayed photo's uploads go before neighbours' (see `pick_photo_upload`).
    let upload_focus = Arc::new(Mutex::new(None));
    spawn_upload_thread(
        upload_gpu_rx,
        upload_job_rx,
        upload_done_tx,
        output_gamut.clone(),
        yuv_enabled.clone(),
        upload_degraded.clone(),
        async_blur.clone(),
        detail_sched.clone(),      // v0.7.9 Lever 1: fast-lane priority on/off
        upload_zoom_sharp.clone(), // v0.7.9 Lever 1: zoom-sharp bypass → arrival order
        upload_focus.clone(),
        ram_l2.clone(),
        // Stage 4 (15 November 2026): the pooled staging's link to the app: the lost-device latch, the
        // "memory is being held back" flag the tick raises, the bytes it holds (for the memory line), and
        // the door through which the caches' textures are released on that thread.
        support::StageLink {
            lost: gpu_lost.clone(),
            release: stage_release.clone(),
            resident: stage_resident.clone(),
            kept: stage_kept.clone(),
            retired: support::retire_channel(),
            memory: actual_vram,
        },
    );
    let upload_gpu_tx_slot: Rc<RefCell<Option<Sender<Gpu>>>> =
        Rc::new(RefCell::new(Some(upload_gpu_tx)));
    UploadLane { upload_job_tx, stage_release, stage_resident, stage_kept, upload_degraded, upload_focus, upload_gpu_tx_slot, upload_done_rx, yuv_enabled }
}

type GifRequest = (usize, u64, PathBuf, u32);

pub(crate) fn start_gif() -> (GifLane, Sender<GifRequest>) {
    // ── Animated-GIF playback (formats batch F2) ─────────────────────────────────────────────────
    // The disposal-correct precompose (~tens of ms for a real clip) runs on a dedicated worker so the
    // 60 Hz tick never stalls; the tick pulls the ready frame store and cycles it (render_display::step_gif_advance
    // presents each frame via the CPU from_rgba8 stage path — GIFs are small, no nvJPEG/texture needed).
    //   gif_player   — the current shot's decoded frame store + playback cursor (None until it lands).
    //   gif_inflight — the (shot, folder-gen) whose decode is in flight (each GIF requested exactly once;
    //                  gen-tagged so a folder swap with a GIF at the same index re-requests immediately).
    // v0.8.56 (audit RED): the worker BAKES the store sRGB→output-gamut (render_display::bake_anim_frames — the
    // same falcon_color maths as the GPU create_texture_cm pass + the theme tokens) so the played frames
    // are colour-managed exactly like every other stage pixel. The request carries the gamut index; the
    // result carries (gamut, custom-profile-gen) so the tick can invalidate a stale-gamut store.
    let gif_player: Rc<RefCell<Option<crate::render_display::GifPlay>>> = Rc::new(RefCell::new(None));
    let gif_inflight: Rc<Cell<Option<(usize, u64)>>> = Rc::new(Cell::new(None));
    let (gif_req_tx, gif_req_rx) = std::sync::mpsc::channel::<(usize, u64, PathBuf, u32)>();
    let (gif_res_tx, gif_res_rx) =
        std::sync::mpsc::channel::<(usize, u64, u32, u64, crate::render_display::GifLoad)>();
    std::thread::Builder::new()
        .name("falcon-gif".into())
        .spawn(move || {
            while let Ok(mut job) = gif_req_rx.recv() {
                // M17 chase-latest: a burst of navigations across several GIFs queues one decode each
                // (the tick's inflight slot is single and always tracks the MOST RECENT request). Drain
                // the backlog and keep only the last, so the current GIF decodes FIRST instead of behind
                // a string of stale disposal-correct precomposes the tick would only drop. The dropped
                // jobs need no reply — their inflight marker was already superseded by the newer request
                // this loop keeps, whose result clears it (mirrors the fast pool's drop-stale behaviour).
                while let Ok(newer) = gif_req_rx.try_recv() {
                    job = newer;
                }
                let (idx, gen, path, dst_idx) = job;
                let dst = falcon_color::Gamut::from_i32(dst_idx as i32);
                // F3 discipline: snapshot the custom-profile generation BEFORE the bake reads the
                // profile LUT — if a profile reload races the bake, the gen moves and the tick's drain
                // check drops this store (re-requests fresh) rather than ever playing old-profile frames.
                let prof_gen = falcon_color::custom_profile_gen();
                // v0.8.183 (W5): a panic deep in a third-party codec on a crafted or truncated file
                // — the guard every other decode worker in this process carries (the fast pool, the
                // detail worker, the derive worker, the thumb pool, the ROI worker) and the ONE that
                // was missing here. Without it a single bad GIF kills this thread, every later
                // request Errs, `gif_inflight` never clears, and the tick's ACTIVE enumeration reads
                // `"gif-decode"` for the rest of the session. `Failed` is a state the drain already
                // installs and stops re-requesting from, so answering costs nothing.
                let decoded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    match falcon_decode::decode_gif_animation(&path) {
                        Ok(falcon_decode::GifPlayback::InMemory(mut a)) => {
                            crate::render_display::bake_anim_frames(&mut a.frames, dst);
                            crate::render_display::GifLoad::Ready { w: a.width, h: a.height, frames: a.frames }
                        }
                        Ok(falcon_decode::GifPlayback::Streamed { width, height, frames }) => {
                            crate::render_display::GifLoad::TooLarge { w: width, h: height, frames }
                        }
                        Err(_) => crate::render_display::GifLoad::Failed,
                    }
                }));
                let load = match decoded {
                    Ok(l) => l,
                    Err(_) => {
                        support::log_event(&format!(
                            "gif worker: decode PANICKED on {} — this GIF is marked failed (the \
                             worker lives, the lane stays open)",
                            path.display()
                        ));
                        crate::render_display::GifLoad::Failed
                    }
                };
                let _ = gif_res_tx.send((idx, gen, dst_idx, prof_gen, load));
            }
        })
        .expect("spawn falcon-gif worker");
    let gif_req_tx_t = gif_req_tx.clone();
    (GifLane { gif_player, gif_inflight, gif_req_tx: gif_req_tx_t, gif_res_rx }, gif_req_tx)
}

pub(crate) struct GifLane {
    gif_player: Rc<RefCell<Option<render_display::GifPlay>>>,
    gif_inflight: Rc<Cell<Option<(usize, u64)>>>,
    gif_req_tx: Sender<(usize, u64, PathBuf, u32)>,
    gif_res_rx: Receiver<(usize, u64, u32, u64, render_display::GifLoad)>,
}

pub(crate) fn halt_after_device_loss(frame: &Frame<'_>, now: Instant) -> bool {
        let local = frame.shared.render.local();
        let gpu_memory = &local.gpu_memory;
        let gpu_lost_handled = &local.gpu_lost_handled;
        let detail_t = &frame.shared.render.cells.detail;
        let gpu_lost_t = &frame.shared.render.cells.gpu_lost;
        let stage_resident_t = &frame.shared.render.cells.stage_resident;
        let fast_t = &frame.shared.thumbnails.fast;

        // M1 (v0.8.73): device-loss survival. Once the SHARED wgpu device is lost (TDR / driver reset /
        // eGPU unplug — latched by the device-lost callback), the renderer is dead and unrecoverable in
        // Slint's Automatic-owned model. Halt EVERY GPU pump (skip the whole tick — no per-frame op
        // storm) and request a clean loop exit ONCE; the post-run() code then flushes state (the cull
        // journal is CPU/disk — already safe) and shows the restart prompt. Guarded, so it fires once.
        if should_halt_gpu_pumps(gpu_lost_t.load(Ordering::Relaxed)) {
            if !gpu_lost_handled.get() {
                gpu_lost_handled.set(true);
                log_event("gpu: device lost — halting GPU work; exiting to restart prompt");
                // The laptop log (A5): what was held at the loss, once, from CPU-side numbers only (no device call,
                // nothing allocated on a device): the caches, the staging, the last samples with their ages, the census.
                if support::diagnostic_logging_enabled() {
                    log_event(&oom_watch::loss_words(
                        background_memory::cache_bytes(fast_t, detail_t),
                        fast_t.cache.borrow().len(),
                        detail_t.cache.borrow().len(),
                        stage_resident_t.load(Ordering::Relaxed),
                        support::retired_bytes(),
                        falcon_gpu::stage::fallbacks(),
                        oom_watch::last_sample().as_ref(),
                        &oom_watch::More::now(gpu_memory.last_any()),
                        &hal_diag::census_words(),
                        now,
                    ));
                }
                let _ = slint::quit_event_loop();
            }
            return true;
        }
        false
}

/// 9a) v0.7.7 stage 2: sample system memory pressure ~1/s and drive the L2 budget controller
/// (all decision logic lives PURE in l2.rs — this step is just probe + throttle + logging).
/// Transitions log exactly one line each; steady state logs nothing (the controller returns
/// `None` for every non-transition sample). On Windows the preparation hold uses this same probe,
/// including when the store is boot-disabled. Zoom preparation uses the raw sample on both
/// platforms. A failed probe preserves the pressure decisions and gives zoom preparation no room.
pub(crate) fn step_l2_pressure(
    now: Instant,
    c: usize,
    last_sample: &RefCell<Instant>,
    l2: &RefCell<L2Store>,
    // v0.8.181 (pre-merge review): the fast tier's gesture hold — the SAME `support::fast_hold_engaged`
    // term the park and the dispatch filter take, evaluated once per tick in the caller. While it is
    // engaged some of the RAM this controller sees missing is a bounded reservation the hold itself
    // made, so the one IRREVERSIBLE step is withheld and the reversible one is not. The controller
    // owns the rule (`L2Store::pressure_sample`); this step only carries the term.
    fast_hold: bool,
    // v1.0.0-rc (FIX 2026-09-07, round X1 / F2): the fast tier's explicit set, built once per tick
    // by the caller — a pressure shed is an eviction over a set that has an explicit subset, so it
    // asks what the deposit path and the VRAM cache ask. Carried, not decided, exactly like
    // `fast_hold` above.
    explicit: &support::ExplicitSet,
    #[cfg(windows)]
    film: &Film,
) {
    if now.duration_since(*last_sample.borrow()) < Duration::from_secs(1) {
        return;
    }
    *last_sample.borrow_mut() = now;
    // Read pending bytes first: the count falls only after a buffer has been freed, so memory
    // freed between the reads is not missed by the cache controller's estimate (`l2::free_soon`).
    // Zoom preparation uses only the RAM the system already reports available.
    let pending = crate::let_go::pending_bytes();
    let free_now = falcon_decode::avail_ram_bytes();
    let mut store = l2.borrow_mut();
    store.sampled_free_ram = free_now;
    if !cfg!(windows) && store.is_boot_disabled() {
        return; // permanently off this session (logged once at boot) — nothing to control
    }
    // The classic Mac pool leaves the RAM cache pressure valve off. Zoom preparation can still
    // use the sample when the processor handles JPEGs.
    #[cfg(target_os = "macos")]
    if crate::classic_pools() {
        return;
    }
    let Some(free_now) = free_now else {
        return;
    };
    let avail = crate::l2::free_soon(free_now, pending);
    let avail_mb = avail / (1024 * 1024);
    #[cfg(windows)]
    if store.sample_work_ahead(avail, free_now, || memory_pressure::resident_thumbnail_bytes(film)) {
        let state = if store.work_ahead_pressure().active { "paused" } else { "resumed" };
        let low_mb = l2::L2_LOW_WATER_MIN / (1024 * 1024);
        let resume_mb = (l2::L2_LOW_WATER_MIN + memory_pressure::WINDOWS_WORK_AHEAD_RESERVE) / (1024 * 1024);
        log_event(&format!("RAM pressure: Windows background preparation {state} (avail {avail_mb} MB, low {low_mb} MB, resume {resume_mb} MB)"));
    }
    let action = store.pressure_sample(avail, c, fast_hold, &|i| explicit.holds(i));
    let mb = |b: usize| b / (1024 * 1024);
    match action {
        PressureAction::None => {}
        PressureAction::Degrade { from, to } => log_event(&format!(
            "RAM pressure: L2 budget {} → {} MB (avail {} MB)",
            mb(from), mb(to), avail_mb
        )),
        PressureAction::Disable { from } => log_event(&format!(
            "RAM pressure: L2 disabled — {} MB budget would fall under the {} MB floor; cache cleared (avail {} MB)",
            mb(from), mb(crate::l2::L2_RUNTIME_FLOOR), avail_mb
        )),
        PressureAction::Restore { from, to } => log_event(&format!(
            "RAM pressure: L2 budget {} → {} MB restored (avail {} MB calm)",
            mb(from), mb(to), avail_mb
        )),
        PressureAction::Reenable { to } => log_event(&format!(
            "RAM pressure: L2 re-enabled at {} MB (avail {} MB calm)",
            mb(to), avail_mb
        )),
    }
}

/// 9b) perf diagnostics (~1.5 s): a prefetch THRASH shows as high steady `up` (fast-frame uploads/sec)
/// with `inflight` pinned near the window. Logged only when there's activity/slowness worth recording.
pub(crate) fn step_perf_log(
    c: usize,
    now: Instant,
    last_perf_log: &RefCell<Instant>,
    fast_uploads: &Cell<u32>,
    worst_tick_ms: &Cell<u32>,
    // v0.8.128 (SEL-LAG P3): the STEP that made `worst_tick_ms` worst — latched with it in the tick,
    // so a field report's `perf:` line names its own culprit instead of only its size.
    worst_tick_step: &Cell<&'static str>,
    pump: &(Mutex<Pump>, Condvar),
    cache: &RefCell<FastCache>,
    drain_buf: &RefCell<VecDeque<Decoded>>,
    // v0.8.150 (J2): the PHOTO rate (`photos=`) — distinct photographs shown per second. Renamed
    // from `fps=` because it never was one; see `update_photo_rate`.
    cur_fps: &Cell<u32>,
    // v0.8.150 (J2): frames Slint actually DREW since the last window, from the rendering notifier
    // (`frames=`). Drained here like `fast_uploads`.
    present_frames: &Cell<u32>,
    eff_win: &Cell<(usize, usize)>,
    // v0.8.111: the DECODE runway `step_prefetch_fast` published this tick (see `cwin=` below).
    pf_win: &Cell<(usize, usize)>,
    // v0.8.112 (R7): the costly-decode cap in force, for the `costly=N/CAP` field. `usize::MAX`
    // under the classic revert, where N is always 0 and the field never prints.
    costly_cap: usize,
    fast_budget: &Cell<u64>,
    backdrop_rebuilds: &Cell<u32>,
    fast_decodes: &AtomicUsize,
    // A3 (§61, frost-from-thumb): fast frames that MISSED the thumb-derived mip this window (fell back
    // to the per-frame downscale). Observability for the user's A/B feel-test — a warm map holds this
    // near 0; a persistently high value means the thumb pool isn't keeping the mips ahead of the scrub.
    frost_misses: &AtomicUsize,
    // v0.7.7 RAM L2 (stage 1): the acceptance-evidence channel — entries/MB parked + hits-served.
    l2: &RefCell<L2Store>,
    l2_hits: &Cell<u32>,
    cache_bar: impl FnOnce() -> Option<(browse_limits::MeterReading, f32, f32)>,
) {
    let dt = now.duration_since(*last_perf_log.borrow());
    if dt >= Duration::from_millis(1500) {
        let secs = dt.as_secs_f32().max(0.001);
        let up = fast_uploads.replace(0);
        let worst = worst_tick_ms.replace(0);
        let worst_step = worst_tick_step.replace(""); // v0.8.128 (P3): reset with the ms it names
        let dec = fast_decodes.swap(0, Ordering::Relaxed); // fast-tier decodes this window (scrub-perf)
        let bd = window_glass::take_backdrop_rebuilds(backdrop_rebuilds); // P5: frosted-backdrop rebuilds this window (scrub-gate check)
        let fr = present_frames.replace(0); // v0.8.150 (J2): frames DRAWN this window (rendering notifier)
        // v0.7.7: frames served from RAM (a decode skipped) this window. v0.8.170 widened WHOSE
        // frames: the full-res tier consults the same store now, so a browse of a serving HEIC
        // folder puts sharp-tier serves in here beside the scrub-tier ones. That is the honest
        // reading of the field name and of what the number is for — "how many decodes did RAM
        // save?" — and it is the only counter that moves for a RAM-served full-res, which is why
        // it must move: a silent one would make the arm invisible on the perf line.
        let l2h = l2_hits.replace(0);
        let fmiss = frost_misses.swap(0, Ordering::Relaxed); // A3: frost-map misses this window
        // v0.8.173 (H10): detail-tier derives the (now two-producer) derive worker was too busy to
        // take, this window. Taken unconditionally — the counter must not carry a silent window's
        // refusals into the next one's number — and printed only when non-zero, so a folder with no
        // contention prints the v0.8.172 line character for character.
        let dref = support::take_derive_refused();
        // The slowest draw hook of this window (`late_frames::draw`, the hooks of `install_notifier`), taken with
        // the window like `worst`.
        let (worst_draw_step, worst_draw_us) = late_frames::take_worst_draw();
        let (inflight, costly_n) = {
            let p = pump.0.lock().unwrap_or_else(|e| e.into_inner());
            // v0.8.112 (R7): the SAME quantity the budget is derived from — costly decodes in
            // flight, the displayed shot excluded — so the log can answer "was the cap in force?"
            // directly instead of leaving a reader to infer it from an undifferentiated `inflight`.
            // The owner's `inflight=16` line was equally consistent with a held cap (4 costly + 12
            // cheap) and a bypassed one; nothing on it separated the two.
            (p.running_count(), p.costly_count() - usize::from(p.costly_inflight.contains(&c)))
        };
        *last_perf_log.borrow_mut() = now;
        // `|| bd > 0` so a settle/theme-toggle rebuild in an otherwise-idle window is still logged — that
        // low-activity case is exactly when you want to confirm the scrub-gate rebuilt once on settle (P5).
        if up > 0 || worst > 16 || inflight > 0 || bd > 0 || dec > 0 || l2h > 0 || worst_draw_us >= late_frames::CALLBACK_SLOW_US {
            let cache_n = cache.borrow().len();
            let buf_n = drain_buf.borrow().len();
            let frame_mb = cache
                .borrow()
                .get(&c)
                .map(|e| (e.w as u64 * e.h as u64 * 4) / 1_000_000)
                .unwrap_or(0);
            let (l2_n, l2_mb) = {
                let l = l2.borrow();
                (l.len(), l.bytes() / 1_000_000)
            };
            // v0.8.111: `win=` keeps its exact historical meaning — the EFFECTIVE (capacity-clamped)
            // retention window — and a SECOND field appears only when the pool posture is holding
            // costly-format shots to a shorter DECODE runway. So a JPEG folder's line is
            // byte-identical to v0.8.110 (there is no costly format to narrow), and a HEIC folder's
            // says both numbers instead of implying the full window was decoded. Reading it:
            // `win=105+35 cwin=8+3` = "the cache keeps 105 ahead / 35 back; HEIC-class shots are
            // prefetched only 8 ahead / 3 back".
            let cwin = match pf_win.get() {
                w if w == eff_win.get() => String::new(),
                (a, b) => format!(" cwin={a}+{b}"),
            };
            // v0.8.112 (R7): lever 2's field. Printed whenever `cwin=` is — and ALSO whenever any
            // capped work is in flight, which is the case `cwin=` alone cannot cover: a RELAXED
            // class prints no `cwin` (the runway is full) while the cap still governs its
            // concurrency, and that is exactly the state the owner's flood log left unreadable. A
            // JPEG folder and every classic-revert run have neither, so their line is unchanged.
            //
            // READING IT (v0.8.114): N counts the costly decodes in flight with the DISPLAYED shot
            // excluded — the same quantity the budget is derived from — so the ceiling is
            // `support::costly_prefetch_ceiling(cap)`, i.e. cap + 1, not cap. The extra one is the
            // exempt admission: a shot enqueued as speculation is marked and counted, the user
            // navigates onto it and it stops being counted, the budget grants one more in its
            // place, and when the user steps off both count. `costly=5/4` on an 18-worker box is
            // that ceiling and not a broken cap. (A number ABOVE the ceiling means a browse is in
            // progress and the per-shot exempt admissions have not drained yet — the budget is 0
            // throughout, so nothing speculative is being added on top.) v0.8.112 could also print
            // NOTHING while several fast HEIC decodes ran, because the displayed shot's decode was
            // never marked at all; that hole is closed.
            let costly = if !cwin.is_empty() || costly_n > 0 {
                format!(" costly={costly_n}/{costly_cap}")
            } else {
                String::new()
            };
            // v0.8.128 (SEL-LAG P3): the worst tick's own step name, appended to the number it
            // explains. Conditional, so a window whose worst tick was unremarkable (or whose steps
            // were all too fast to have a winner) prints the historical line unchanged — and so the
            // field never sees `worst_step=` naming a step from a different window than the ms
            // beside it. Reading it: `worst_tick=102ms worst_step=blur` is a finished diagnosis.
            let mut wstep = if worst > 0 && !worst_step.is_empty() {
                format!(" worst_step={worst_step}")
            } else {
                String::new()
            };
            // The draw side: the slowest hook the window ran before or after Slint drew a picture, with its time.
            // From 1 ms, so a window whose hooks cost nothing prints the line as it always was.
            if worst_draw_us >= 1_000 {
                wstep.push_str(&format!(" worst_draw_step={worst_draw_step}:{:.1}ms", worst_draw_us as f32 / 1000.0));
            }
            // v0.8.150 (J2): `fps=` is GONE from this line, deliberately, and is not merely
            // renamed-in-place: it read as a frame rate for its whole life and a reader who skims
            // would carry the old meaning across a rename. `photos=` is what it always measured (a
            // distinct photograph reaching the stage), and `frames=` beside it is what it was read
            // as (frames Slint drew). During the 2026-08-05 stall the two say different things —
            // which is exactly the sentence the old single field could not form.
            // v0.8.173 (H10): the refused-derive field, conditional for the same reason `cwin=` and
            // `costly=` are — it answers a question only a one-decode folder can raise.
            let dref = if dref > 0 { format!(" dref={dref}") } else { String::new() };
            // The folder lists' waits (rows on screen, asked to started) and their slowest names answer, when this
            // window served any (`folder_facts::perf_fields`).
            let facts = crate::folder_facts::perf_fields();
            let bar = if support::diagnostic_logging_enabled() {
                cache_bar().map_or_else(|| " bar=hidden".to_owned(), |(reading, left, right)| {
                    let (a, target_a) = reading.before;
                    let (b, target_b) = reading.after;
                    format!(" bar={a}/{target_a}+{b}/{target_b} split={:.0}+{:.0}%",
                        left * 100.0, right * 100.0)
                })
            } else {
                String::new()
            };
            log_event(&format!(
                "perf: photos={} frames={:.0}/s dec={:.0}/s cache={} inflight={} buf={} frame={}MB up={:.0}/s bd={:.0}/s worst_tick={}ms{} win={}+{}{}{} budget={}MB l2={}/{}MB l2h={} fmiss={}{}{}{bar}",
                cur_fps.get(),
                fr as f32 / secs,
                dec as f32 / secs,
                cache_n,
                inflight,
                buf_n,
                frame_mb,
                up as f32 / secs,
                bd as f32 / secs,
                worst,
                wstep,
                eff_win.get().0, // the EFFECTIVE (capacity-clamped) window, not the boot number
                eff_win.get().1,
                cwin,
                costly,
                fast_budget.get() / 1_000_000,
                l2_n,
                l2_mb,
                l2h,
                fmiss,
                dref,
                facts,
            ));
        }
        // v0.8.157 (§1): the frame timer's window, on the SAME cadence as the `perf:` line above so
        // the two describe one window and a measurement pass can zip them by timestamp. Silent
        // unless `FALCON_FRAME_PROF=1` armed it (and silent in a window where nothing was drawn) —
        // see `support::frame_prof_report`. Deliberately OUTSIDE the activity gate that guards
        // `perf:`: a window with no decodes and no uploads is exactly the window in which "the app
        // was idle and STILL dropped frames" is the finding (FINDINGS §1's H3).
        if let Some(l) = support::frame_prof_report() {
            log_event(&l);
        }
        // v0.8.99 (H2a): report the browse lane's per-(tier, format) decode statistics on THIS
        // cadence too, not only on the 32-decode window and the folder swap. Without it a short
        // folder — the 5-shot HEIC testkit, or any boot-verify, which never swaps folders — closes
        // no window and reports nothing at all, which is the one case the HEIC round most needs to
        // read. `flush_decode_stats` is gated on a NON-EMPTY window, so an idle session (and every
        // window in which nothing decoded) stays silent: at most one line per active bucket per
        // 1.5 s, never one per decode.
        flush_decode_stats();
    }
}

#[cfg(test)]
#[path = "window_render_tests.rs"]
mod tests;

pub(crate) enum Step<'a> {
    Dims { gen_now: u64, pumps: &'a Pumps },
    Prepare { view: window_state::View<'a> },
    VramRecovery { view: window_state::View<'a>, now: Instant, stage_release_now: &'a dyn Fn() },
    UploadFast { view: window_state::View<'a>, gpu_ready: bool, holds: &'a FastHolds, pumps: &'a Pumps },
    UploadDetail {
        view: window_state::View<'a>,
        now: Instant,
        det_reach: usize,
        gpu_ready: bool,
        publish_gate: support::PublishGate,
        live_browse: bool,
        pumps: &'a Pumps,
    },
    UploadRoi { view: window_state::View<'a>, gpu_ready: bool, pumps: &'a Pumps },
    UploadDrain {
        view: window_state::View<'a>,
        now: Instant,
        limits: support::EfficiencyLimits,
        det_reach: usize,
        sharp_window: Option<render_prefetch::SharpWindow>,
        det_cache_cap: usize,
        det_retain_bytes: u64,
        publish_gate: support::PublishGate,
        pumps: &'a Pumps,
    },
    Awaited { scrub_block: Option<usize>, wheel_block: Option<usize> },
    PrefetchFast {
        view: window_state::View<'a>,
        cur_atomic_t: &'a AtomicUsize,
        cost_view: support::FastCostView,
        costly_cap: usize,
        cap_eff: &'a Cell<usize>,
        settings_throttle: bool,
        lane_cap: Option<usize>,
        split_ahead: f32,
        moving: bool,
        prime_hold: bool,
        prime_shuts_c: bool,
        interactive_busy: bool,
        derive_c: bool,
        c_serves: &'a Cell<bool>,
        holds: &'a FastHolds,
        thumbnail_startup_hold: bool,
        limits: support::EfficiencyLimits,
    },
    PrefetchDetail {
        view: window_state::View<'a>,
        now: Instant,
        thumbnail_startup_hold: bool,
        det_ahead: usize,
        det_behind: usize,
        wanted_cap: usize,
        zoom_sharp_disp: bool,
        costly_c: bool,
        derive_ask: bool,
        publish_gate: support::PublishGate,
    },
    RoiSingle { view: window_state::View<'a>, now: Instant, dims_req_tx_t: &'a Sender<(usize, u64)> },
    RoiCompare { view: window_state::View<'a>, now: Instant, dims_req_tx_t: &'a Sender<(usize, u64)> },
    GifRotations { view: window_state::View<'a> },
    Display { view: window_state::View<'a>, gif_active: bool },
    UploadNotices { now: Instant },
    CloudLanded { view: window_state::View<'a> },
    CloudRetry {
        view: window_state::View<'a>,
        now: Instant,
        strip_window: (i64, usize),
        thumb_keep: &'a [usize],
    },
    L2Pressure { view: window_state::View<'a>, now: Instant, holds: &'a FastHolds },
    PerfLog {
        view: window_state::View<'a>,
        now: Instant,
        cap_eff: &'a Cell<usize>,
        last_perf_log: &'a RefCell<Instant>,
        worst_tick_ms: &'a Cell<u32>,
        worst_tick_step: &'a Cell<&'static str>,
        fps_t: &'a Cell<u32>,
        pfr_t: &'a Cell<u32>,
        fast_decodes_t: &'a AtomicUsize,
        frost_misses_t: &'a AtomicUsize,
    },
    UploadFocus { gen_t: &'a AtomicU64 },
}

pub(crate) fn frame(frame: &Frame<'_>, step: Step<'_>) {
    match step {
        Step::Dims { gen_now, pumps } => drain_source_dims(frame, gen_now, pumps),
        Step::Prepare { view } => prepare(frame, view),
        Step::VramRecovery { view, now, stage_release_now } => vram_recovery(frame, view, now, stage_release_now),
        Step::UploadFast { view, gpu_ready, holds, pumps } => upload_fast(frame, view, gpu_ready, holds, pumps),
        Step::UploadDetail { view, now, det_reach, gpu_ready, publish_gate, live_browse, pumps } =>
            upload_detail(frame, view, now, det_reach, gpu_ready, publish_gate, live_browse, pumps),
        Step::UploadRoi { view, gpu_ready, pumps } => upload_roi(frame, view, gpu_ready, pumps),
        Step::UploadDrain {
            view, now, limits, det_reach, sharp_window, det_cache_cap, det_retain_bytes, publish_gate, pumps,
        } => upload_drain(
            frame, view, now, limits, det_reach, sharp_window.as_ref(), det_cache_cap, det_retain_bytes, publish_gate, pumps,
        ),
        Step::Awaited { scrub_block, wheel_block } => publish_awaited(frame, scrub_block, wheel_block),
        Step::PrefetchFast {
            view, cur_atomic_t, cost_view, costly_cap, cap_eff, settings_throttle, lane_cap, split_ahead, moving, prime_hold, prime_shuts_c, interactive_busy, derive_c, c_serves, holds, thumbnail_startup_hold, limits,
        } => prefetch_fast(
            frame, view, cur_atomic_t, cost_view, costly_cap, cap_eff, settings_throttle, lane_cap, split_ahead, moving, prime_hold, prime_shuts_c, interactive_busy, derive_c, c_serves, holds, thumbnail_startup_hold, limits,
        ),
        Step::PrefetchDetail {
            view, now, thumbnail_startup_hold, det_ahead, det_behind, wanted_cap, zoom_sharp_disp, costly_c, derive_ask, publish_gate,
        } => prefetch_detail(
            frame, view, now, thumbnail_startup_hold, det_ahead, det_behind, wanted_cap, zoom_sharp_disp, costly_c, derive_ask, publish_gate,
        ),
        Step::RoiSingle { view, now, dims_req_tx_t } => roi_single(frame, view, now, dims_req_tx_t),
        Step::RoiCompare { view, now, dims_req_tx_t } => roi_compare(frame, view, now, dims_req_tx_t),
        Step::GifRotations { view } => verified_gif_rotations(frame, view),
        Step::Display { view, gif_active } => display(frame, view, gif_active),
        Step::UploadNotices { now } => upload_notices(frame, now),
        Step::CloudLanded { view } => cloud_landed(frame, view),
        Step::CloudRetry { view, now, strip_window, thumb_keep } => cloud_retry(frame, view, now, strip_window, thumb_keep),
        Step::L2Pressure { view, now, holds } => l2_pressure(frame, view, now, holds),
        Step::PerfLog {
            view, now, cap_eff, last_perf_log, worst_tick_ms, worst_tick_step, fps_t, pfr_t, fast_decodes_t, frost_misses_t,
        } => perf_log(
            frame, view, now, cap_eff, last_perf_log, worst_tick_ms, worst_tick_step, fps_t, pfr_t, fast_decodes_t, frost_misses_t,
        ),
        Step::UploadFocus { gen_t } => upload_focus(frame, gen_t),
    }
}

pub(crate) fn drop_previous_zoom(
    app: &MainWindow,
    roi_region: &RefCell<Option<RegionState>>,
    roi_tiles: &RefCell<Vec<RoiTile>>,
) {
    if roi_region.borrow().is_some() {
        roi_region.borrow_mut().take();
        app.set_region_active(false);
    }
    roi_tiles.borrow_mut().clear();
}

pub(crate) fn record_source_dims(roi_oto: &RoiZoom, idx: usize, d: (u32, u32)) {
    roi_oto.src.borrow_mut().insert(idx, d);
}

pub(crate) fn advance_develop_epoch(detep_og: &AtomicU64) {
    detep_og.fetch_add(1, Ordering::Release);
}

pub(crate) fn reset_colour_presentation(
    roi_gam: &RoiZoom,
    shown_og: &RefCell<Option<support::ShownRec>>,
) {
    *roi_gam.region.borrow_mut() = None; // v0.8.31 (§64): overlay descriptor (lockstep w/ tiles, dropped in ddc)
    *shown_og.borrow_mut() = None; // force step_display to re-show the current frame once re-decoded
}

pub(crate) fn set_fast_decode_target(
    scrub_dim_atomic: &AtomicU32,
    fast_super_atomic: &AtomicBool,
    want: u32,
    want_super: bool,
) {
    scrub_dim_atomic.store(want, Ordering::Relaxed);
    fast_super_atomic.store(want_super, Ordering::Relaxed);
}

pub(crate) fn clear_fast_decode_tiers(cache: &RefCell<FastCache>, l2: &RefCell<L2Store>) {
    cache.borrow_mut().clear();
    l2.borrow_mut().clear();
}

pub(crate) fn mark_fast_decode_tiers_stale(cache: &RefCell<FastCache>, l2: &RefCell<L2Store>) {
    cache.borrow_mut().update_each(|e| { if e.rendition == crate::camera_view::Rendition::Main { e.dim = 0; } });
    l2.borrow_mut().mark_stale_tier();
}

/// LV5 chokepoint (§6.0): drop EVERY cache that holds DEVELOPED, output-gamut-dependent pixels. The
/// output-gamut / custom-ICC change handler funnels through here so a gamut or profile switch can NEVER
/// leave a stale-colour cache behind. Each entry is here because its pixels were colour-managed INTO the
/// old output gamut (or are a companion structure that must stay consistent with one that was):
///   • `cache`        — the fast scrub-tier VRAM textures. Colour-managed since CM-1.1 and keyed by id
///                      ONLY (no gamut tag), so a stale entry would re-show the old-gamut scrub colour
///                      and open a fast↔detail seam.
///   • `detail`       — v0.8.30 (§64): the detail (full-res) tier subsystem. Its DEVELOPED set — the
///                      full-res VRAM textures (`cache`, converted into the output gamut), their LRU
///                      companion (`order`), and the per-shot develop-failure latch (`failed`) — is
///                      dropped via `detail.clear_developed()` (the ONE definition of that set; see
///                      DetailTier). The in-flight upload slot (`uploading`) is deliberately NOT dropped
///                      here — only a folder swap clears it (the epoch bump rejects an in-flight lander).
///   • `roi`          — v0.8.31 (§64): the ROI/zoom tier subsystem. Its DEVELOPED store — the hi-res zoom
///                      tiles (`tiles`, each an output-gamut-converted source crop) — is dropped via
///                      `roi.clear_developed()` (the ONE definition of the ROI developed set; see RoiZoom).
///                      The overlay descriptor (`region`), the (gen,idx) failure latch (`failed`), and the
///                      source-dim memo (`src`) are deliberately NOT dropped here — they are folder-scoped,
///                      not gamut-scoped, so only a folder swap clears them (the gamut path re-crops the
///                      tiles under the new output while keeping the same source dims + failure marks).
///   • `l2`           — the v0.7.7 RAM L2 frame cache. It stores SOURCE-gamut pixels a FromRam re-upload
///                      COULD re-CM to the new output, but stage 1 clears per the §57 "custom-profile
///                      change → clear" policy (a later stage may keep-and-re-CM instead).
///                      v0.8.168 (F1): "source-gamut" is now "in the gamut the entry's own `gamut`
///                      field names", because a MANAGED derived frame (v0.8.167) deposits pixels
///                      already baked into the output. That is safe only because THIS handler
///                      empties the store on every output change, so a deposited entry's gamut is
///                      always the live one — and a frame whose bake went stale between the derive
///                      and the tick is dropped before it can be deposited at all
///                      (`support::fast_upload_admits`). If a later stage ever keeps-and-re-CMs
///                      instead of clearing, THAT is the stage which must re-read this line: a
///                      baked entry cannot be re-CM'd, only re-decoded.
///
/// v0.8.178 (W4 tail) — **AND WHY `step_upload_drain`'S CARRY IS DELIBERATELY *NOT* DROPPED HERE.**
/// A skeptic asked for it at this chokepoint alongside the `apply_scan` swap, on the reading that
/// this is where the in-flight upload marks are cleared. It is not: this function clears DEVELOPED
/// PIXELS and nothing else — `fast.uploading` and `detail.uploading` are untouched on every route
/// into it, exactly as `DetailTier::clear_developed`'s own doc says ("the develop-config handlers
/// bump `det_epoch` instead"). So a carried frame here still owns its own mark, that mark is still
/// what stops its tier sending another, and the next drain retires both together under the
/// `dst != cur_gamut` / epoch guards. Dropping the carry here without releasing those marks would
/// LEAK them — the id would be in no cache and no guard, permanently un-requestable. The invariant
/// is "the carry's marks and the tiers' marks are cleared by the same hand", and this hand clears
/// neither.
///
/// ── v0.8.185 (B2): …AND THE DEVELOP EPOCH IS PART OF THE SAME CONTRACT ──────────────────────
/// The present record (`support::ShownRec`) carries `det_epoch` as of v0.8.185 — that third term is
/// what lets `step_display` see that the pixels ON THE STAGE were developed under a config the user
/// has since changed, which is the one thing dropping caches cannot do. It only works if every
/// develop-config route bumps the epoch, so the census lives here, at the chokepoint a new route is
/// most likely to be added to. Verified 08-14, nothing missing:
///   • `on_set_raw`, `on_set_output_gamut`, `on_set_res_limit` (its ROI-off arm — the arm that moves
///     `detail_dim_atomic`), `on_set_roi_hi_res`, `on_set_sim_vram`, and BOTH rungs of the VRAM
///     ladder (`render_upload::step_vram_recovery`: the W3a OOM cap drop and the upward restore) bump it,
///     each AFTER its own config store — the H7 accept-by-stamp `Release` discipline.
///   • THIS function deliberately does NOT bump. Its two callers are `on_set_output_gamut` (which
///     bumps three lines above the call, and additionally nulls `shown` outright) and `apply_scan`
///     (a folder swap — not a develop-config change: it bumps `gen` and nulls `shown`). A bump in
///     here would double-bump the first and add a meaningless one to the second.
///   • So a THIRD caller of this function, or any new develop-config handler anywhere, owes the
///     bump: without it the stage can keep showing pixels developed under the old config with
///     nothing in the app able to notice.
///
/// !!! Any FUTURE cache that holds developed / output-gamut-dependent pixels MUST be added here. !!!
/// Adding L2 (v0.7.7) proved the hazard: a new colour-dependent cache slipped past the old hand-written
/// checklist in this handler. Extend THIS function — one place to get right — never the call site.
pub(crate) fn drop_developed_caches(
    cache: &RefCell<tick::FastCache>,
    detail: &DetailTier,
    roi: &RoiZoom,
    l2: &RefCell<L2Store>,
) {
    cache.borrow_mut().clear();
    detail.clear_developed(); // v0.8.30 (§64): {cache, order, failed} — the single-sourced developed set
    roi.clear_developed(); // v0.8.31 (§64): {tiles} — the single-sourced ROI developed set (region/failed/src stay)
    l2.borrow_mut().clear();
}

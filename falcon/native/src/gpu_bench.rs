//! The GPU memo and the speed benchmark: the remembered backend and its `WGPU_BACKEND` override, the backend probe and
//! the stale-memo check, the benchmark's runs, results, provenance and recommendation, and the notes on sharp zoom.
use super::*;

// ───────────────── v0.8.39: GPU backend memoization (pure decision core, unit-tested) ─────────────────
// FIELD EVIDENCE (Intel Arc 140V, 2026-07-12): the default all-backends enumeration initialises BOTH
// driver stacks and its DX12 path is pathologically slow there — default boot 5756 ms, WGPU_BACKEND=dx12
// 3985 ms, WGPU_BACKEND=vulkan 330 ms. Memoizing the organically-selected backend gives every machine its
// proven-fast path on every boot after the first. The precedence + memo policy is decided by these pure
// functions (main() owns the wgpu I/O + the Slint BackendSelector) so it can be unit-tested in isolation.

/// The memoized GPU pick. `build_settings` rebuilds the ENTIRE `Settings` each ~1 s, so the memo the
/// RenderingSetup notifier wrote must live somewhere the rebuild can't drop it — v0.8.41 holds it in the
/// single process-global `GPU_MEMO` below (seeded at boot, stamped onto every save by the choke point).
/// `backend` is the token that constrains the wgpu instance on the NEXT boot ("vulkan"/"dx12"/"gl"/
/// "metal"/"webgpu"; "" = none → organic); `adapter` is the informational adapter name (field log only).
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub(crate) struct GpuMemo {
    pub(crate) backend: String,
    pub(crate) adapter: String,
    // v0.8.43: the last auto-tune's per-backend init timing table ("vulkan=172ms dx12=2580ms"). Boot-scoped
    // like backend/adapter — auto_tune stashes it here before the Slint select, the notifier preserves it
    // while it stamps backend/adapter, and the choke point persists it. "" until the first auto-tune boot.
    pub(crate) timings: String,
}

/// v0.8.41: the SINGLE live source of the session's GPU memo. The RenderingSetup notifier writes it once
/// (the organic pick / adapter refresh) and the boot code seeds it; `save_settings` reads it to STAMP
/// every settings save, and `build_settings` reads it so the periodic dedup reflects a memo change. A
/// process-global rather than a threaded parameter is the whole point: it removes the boot-scoped field
/// from every caller's argument list, so no present-or-future save path can rebuild `Settings` and forget
/// the memo (the v0.8.39 leak class). UI-thread only in practice (notifier + tick + close); the `Mutex`
/// merely satisfies `static` (mirrors `SETTINGS_WARN`).
static GPU_MEMO: Mutex<GpuMemo> =
    Mutex::new(GpuMemo { backend: String::new(), adapter: String::new(), timings: String::new() });
/// Overwrite the live GPU memo — the notifier's organic pick / adapter refresh, and the boot seed.
pub(crate) fn set_gpu_memo(m: GpuMemo) {
    *GPU_MEMO.lock().unwrap_or_else(|e| e.into_inner()) = m;
}
/// Snapshot the live GPU memo (read at every settings save + build).
pub(crate) fn gpu_memo_snapshot() -> GpuMemo {
    GPU_MEMO.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

// ── v0.9.23 (one-pool round): the bench serial per-decode latency — the r×L floor's L input ──────
/// The §43 bench's SERIAL single-thread per-decode latency (ms) at the two scrub tiers. Persisted
/// WITH the bench record (same schema gate) because the macOS elastic-pool floor derives from it at
/// boot (`pool_gov::derive_floor` — floor = ceil(r × L), measured, never a constant). Lives as a
/// process-global on the GPU-memo pattern — NOT a Slint property — so `build_settings`' periodic
/// rebuild can't drop it and no ui.rs surface is touched: `drain_bench` writes it when a run lands,
/// boot seeds it from the loaded Settings (schema-gated, beside `restore_bench_ui`), and every save
/// stamps the snapshot. 0.0 = not measured (pre-v0.9.23 records) → the conservative floor.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct BenchLat {
    pub(crate) sub_ms: f32,
    pub(crate) super_ms: f32,
}
static BENCH_LAT: Mutex<BenchLat> = Mutex::new(BenchLat { sub_ms: 0.0, super_ms: 0.0 });
pub(crate) fn set_bench_lat(l: BenchLat) {
    *BENCH_LAT.lock().unwrap_or_else(|e| e.into_inner()) = l;
}
pub(crate) fn bench_lat_snapshot() -> BenchLat {
    *BENCH_LAT.lock().unwrap_or_else(|e| e.into_inner())
}

/// v0.9.60 (W2-5c): the bench run's PROVENANCE — the source format label and the pool width it
/// measured at — on the same live-source pattern as `BenchLat` directly above, and for the same
/// reason: `build_settings` rebuilds `Settings` from scratch on every periodic save, so anything
/// not readable at that moment gets dropped. `drain_bench` writes it when a run lands, boot seeds
/// it from the loaded record (`restore_bench_ui`), every save stamps the snapshot, and the macOS
/// result row composes from it. Empty/0 = a record that predates this wave — the row omits those
/// clauses (see `bench_provenance_tail`).
#[derive(Clone, Default, Debug, PartialEq)]
pub(crate) struct BenchProv {
    pub(crate) src_fmt: String,
    pub(crate) pool_w: u32,
}
static BENCH_PROV: Mutex<Option<BenchProv>> = Mutex::new(None);
pub(crate) fn set_bench_prov(p: BenchProv) {
    *BENCH_PROV.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
}
pub(crate) fn bench_prov_snapshot() -> BenchProv {
    BENCH_PROV.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}
/// 1.0.15: back to "no run recorded" (`clear_bench_result`, after a failed run).
pub(crate) fn clear_bench_prov() {
    *BENCH_PROV.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The parsed `WGPU_BACKEND` directive: unset, the `auto` reset word, or a concrete backend override.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BackendEnv {
    Unset,
    Auto,           // WGPU_BACKEND=auto — the user-facing reset: drop the memo + re-detect organically
    Forced(String), // WGPU_BACKEND=<name> — a one-off diagnostic override; NEVER repoints the memo
}

/// Normalise a raw `WGPU_BACKEND` value: trimmed, empty ⇒ Unset, case-insensitive "auto" ⇒ Auto.
pub(crate) fn parse_backend_env(raw: Option<&str>) -> BackendEnv {
    match raw.map(str::trim) {
        None | Some("") => BackendEnv::Unset,
        Some(v) if v.eq_ignore_ascii_case("auto") => BackendEnv::Auto,
        Some(v) => BackendEnv::Forced(v.to_string()),
    }
}

/// The boot backend-selection policy — pure of wgpu + I/O; the single source of the precedence rule
/// (env override > memo > organic). `memo` is the persisted backend token ("" / whitespace = none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BackendPlan {
    /// Constrain to this named backend from a diagnostic env override; NEVER write the memo.
    EnvForced(String),
    /// v0.8.43: constrain to the DEVELOPER card's persistent user pin (env unset). Distinct from Memoized:
    /// on success the memo is left ALONE (the pin is the active source, the memo stays dormant); on failure
    /// it re-tunes so a dead pin never bricks a boot.
    Pinned(String),
    /// Organic selection; on success WRITE the memo. v0.8.43: the organic action is now an AUTO-TUNE — probe
    /// each candidate backend's init cost and constrain to the fastest, rather than trusting wgpu's pick.
    /// `clear_memo` = an explicit reset (WGPU_BACKEND=auto, or an unrecognised memo token) so the stale memo
    /// is dropped up front.
    Organic { clear_memo: bool },
    /// Constrain to the memoized backend; on success refresh only the adapter name, on failure re-tune.
    Memoized(String),
}

/// The boot backend-selection policy — pure of wgpu + I/O; the single source of the precedence rule.
/// v0.8.43 WIDENED: env override > UI override (`over`) > memo > organic. `over`/`memo` are the persisted
/// tokens ("" / whitespace = none). Auto (env) is the total reset and outranks the override + memo.
pub(crate) fn plan_backend(env: &BackendEnv, over: &str, memo: &str) -> BackendPlan {
    match env {
        BackendEnv::Forced(name) => BackendPlan::EnvForced(name.clone()),
        BackendEnv::Auto => BackendPlan::Organic { clear_memo: true },
        BackendEnv::Unset if !over.trim().is_empty() => BackendPlan::Pinned(over.trim().to_string()),
        BackendEnv::Unset if !memo.trim().is_empty() => BackendPlan::Memoized(memo.trim().to_string()),
        BackendEnv::Unset => BackendPlan::Organic { clear_memo: false },
    }
}

/// What the RenderingSetup notifier does about the memo once the device is up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MemoWrite {
    Full,           // organic/auto success (incl. a memo fallback): write backend + adapter
    RefreshAdapter, // memoized success: keep the backend, refresh the adapter name only if it changed
    Skip,           // env-forced diagnostic: never touch the memo
}

/// Outcome of the first (plan-driven) `select()` attempt — pure. `retry_organic` = rebuild with ALL
/// backends and select again (the memo fallback), so a stale/dead memo can never brick a boot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SelectOutcome {
    pub(crate) retry_organic: bool,
    pub(crate) memo_write: MemoWrite,
}

pub(crate) fn select_outcome(plan: &BackendPlan, ok: bool) -> SelectOutcome {
    match (plan, ok) {
        // the memoized backend failed to bring up a device → re-tune (all backends) + re-memoize
        (BackendPlan::Memoized(_), false) => SelectOutcome { retry_organic: true, memo_write: MemoWrite::Full },
        (BackendPlan::Memoized(_), true) => SelectOutcome { retry_organic: false, memo_write: MemoWrite::RefreshAdapter },
        // v0.8.43: a dead UI pin re-tunes too (never brick); a working pin leaves the memo alone (Skip) — the
        // pin is the active source, so refreshing the memo's adapter onto a possibly-different backend would
        // corrupt it. The re-tune's own MemoWrite::Full then records the fallback winner as courtesy book-keeping.
        (BackendPlan::Pinned(_), false) => SelectOutcome { retry_organic: true, memo_write: MemoWrite::Full },
        (BackendPlan::Pinned(_), true) => SelectOutcome { retry_organic: false, memo_write: MemoWrite::Skip },
        (BackendPlan::Organic { .. }, _) => SelectOutcome { retry_organic: false, memo_write: MemoWrite::Full },
        (BackendPlan::EnvForced(_), _) => SelectOutcome { retry_organic: false, memo_write: MemoWrite::Skip },
    }
}

/// A backend token ("vulkan"/"dx12"/"gl"/"metal"/"webgpu"/"noop", plus wgpu's aliases "vk"/"d3d12"/…) →
/// the wgpu backend set, or None if unrecognised (a corrupt memo → the caller falls back to organic).
/// Delegates to wgpu's own comma-list parser so the vocabulary always matches `Backend::to_str()`, which
/// is exactly what we persist — the round-trip is asserted in gpu_bench_tests.rs.
pub(crate) fn backends_for_token(token: &str) -> Option<wgpu::Backends> {
    let b = wgpu::Backends::from_comma_list(token);
    (!b.is_empty()).then_some(b)
}

/// v0.9.21 (item 5): one-shot migration — is the persisted GPU memo a WINDOWS-era leftover on a
/// macOS boot? A settings.json carried over from the Windows build (or written by a pre-v0.9.21
/// Mac build whose auto-tune probed vulkan+dx12) memoizes backends that can never exist on macOS,
/// so the DEVELOPER card showed the stale "Measured: (vulkan: no adapter) (dx12: no adapter)"
/// forever. When this returns true the caller discards the memoized backend + adapter + timing
/// table at load, so the boot re-tunes organically (Metal) and the next save persists the real
/// measurement. Pure; unit-tested on every OS (the caller passes `cfg!(target_os = "macos")`).
pub(crate) fn stale_foreign_backend_memo(backend: &str, timings: &str, is_mac: bool) -> bool {
    if !is_mac {
        return false;
    }
    let b = backend.trim().to_ascii_lowercase();
    let t = timings.to_ascii_lowercase();
    matches!(b.as_str(), "vulkan" | "dx12" | "d3d12")
        || t.contains("vulkan")
        || t.contains("dx12")
        || t.contains("d3d12")
}

// ───────────────── v0.8.43: GPU backend AUTO-TUNE (pure selection core, unit-tested) ─────────────────
// The organic path no longer trusts wgpu's own pick: main() TIMES each candidate backend's cold init
// (instance + adapter + device) and hands the results here. FIELD MOTIVATION (Arc 140V): wgpu can
// organically land on the pathological DX12 stack (~2580ms) when Vulkan (~172ms) is right there — the memo
// then persists the slow pick. Auto-tune measures and keeps the fastest. These pure fns own the selection +
// formatting; the wgpu I/O lives in main::auto_tune_backend.

/// One candidate backend's cold-init probe result: the persisted token ("vulkan"/"dx12") and how long
/// instance+adapter+device creation took. `None` = the backend yielded no adapter, or device creation
/// failed → it is SKIPPED from the race (never picked, never memoized).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BackendProbe {
    pub(crate) token: String,
    pub(crate) millis: Option<u128>,
}

/// Pick the fastest successfully-probed backend (minimum init time). `None` when EVERY candidate failed
/// (no adapter / device error) → the caller falls back to an all-backends organic select so a boot is never
/// bricked. Ties resolve to the FIRST candidate in list order — `min_by_key` keeps the first of equal
/// minima — so the caller orders candidates by wgpu's own preference (Vulkan before DX12) and a tie goes to
/// Vulkan, matching the organic default.
pub(crate) fn pick_fastest_backend(probes: &[BackendProbe]) -> Option<String> {
    probes
        .iter()
        .filter_map(|p| p.millis.map(|m| (m, p.token.clone())))
        .min_by_key(|(m, _)| *m)
        .map(|(_, t)| t)
}

/// The compact per-backend timing table for the boot log + the DEVELOPER card + persistence, e.g.
/// `vulkan=172ms dx12=2580ms` (a skipped candidate renders `(gl: no adapter)`). Pure → unit-tested.
pub(crate) fn format_backend_timings(probes: &[BackendProbe]) -> String {
    probes
        .iter()
        .map(|p| match p.millis {
            Some(ms) => format!("{}={ms}ms", p.token),
            None => format!("({}: no adapter)", p.token),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// v0.8.43: the DEVELOPER GPU-backend Seg index (0 Auto / 1 Vulkan / 2 DX12) for a persisted override.
/// None (or any unrecognised pin) reads as Auto so a corrupt value can't strand the control off-range.
pub(crate) fn override_to_sel(over: &Option<String>) -> i32 {
    match over.as_deref().map(str::trim) {
        Some("vulkan") => 1,
        Some("dx12") => 2,
        _ => 0,
    }
}

/// v0.8.43: the persisted override for a DEVELOPER Seg index — the inverse of [`override_to_sel`]. Auto (0,
/// or any out-of-range index) clears the pin to None; the UI callback also clears the memo on Auto.
pub(crate) fn sel_to_override(sel: i32) -> Option<String> {
    match sel {
        1 => Some("vulkan".to_string()),
        2 => Some("dx12".to_string()),
        _ => None,
    }
}

// ── v0.8.174 (F1): THE BENCHMARK'S OWN OOM SIGNAL ───────────────────────────────────
// The 08-07 field failure ran its probe loop to COMPLETION on error textures, because nothing in
// this app could tell it not to: `create_texture` hands back an error texture on OOM (there is no
// `Result` to fail), native/ installs no error scope anywhere (a deliberate hot-path decision —
// main.rs ~15504), and the uncaptured handler only LOGS. The one existing signal cannot be
// borrowed for this: `vram_oom` is CONSUMED by the UI tick's `swap(false)` (`render_upload::step_vram_recovery`) to
// drive VRAM recovery, so whichever of the two readers reached it first would blind the other.
//
// So the benchmark carries its own, and it is a LATCH rather than a counter because the question
// every reader asks is a yes/no — "has THIS RUN seen an OOM?" — asked from several threads (the
// bench worker, the upload thread's two probe arms, the mixed stage's pool workers) many times per
// run. A count would answer "how many", which no reader has a use for, and would turn the one-line
// report below into a second question.
//
// L43 — WHAT UN-SETS IT: `bench_oom_arm()` at the start of every benchmark run, and NOTHING else.
// Between runs the latch has no live reader at all (both probe arms execute only for bench jobs,
// and each mixed stage joins its injector before returning), so a set latch costs nothing until
// the next Run press clears it. It is deliberately NOT cleared by the tick's VRAM recovery: an OOM
// raised by ordinary app traffic WHILE a benchmark runs disqualifies the numbers exactly as much
// as one the probe raised itself.
static BENCH_OOM: AtomicBool = AtomicBool::new(false);
/// Companion latch for the ONE log line — armed and cleared with `BENCH_OOM` itself.
static BENCH_OOM_REPORTED: AtomicBool = AtomicBool::new(false);

/// v0.8.174 (F1): clear the run's OOM latch. Called ONCE at the top of every benchmark run
/// (`on_run_benchmark`, before the worker spawns) — the only thing that un-sets it (L43).
///
/// v0.8.183 (W4): `BENCH_OOM` is the second thing that can quiet a detail-probe injector (the first
/// is its own stop flag), so clearing it while one still runs would un-set the only condition
/// holding a stray injection stream back. The caller in `on_run_benchmark` therefore asks
/// [`bench_injectors_live`] first — the belt behind [`BenchInjector`]'s lease, kept at the call site
/// so this latch's own L43 contract ("armed by every run, and nothing else") stays exactly as
/// written and its rows keep pinning it.
pub(crate) fn bench_oom_arm() {
    BENCH_OOM.store(false, Ordering::Relaxed);
    BENCH_OOM_REPORTED.store(false, Ordering::Relaxed);
}

/// v0.8.183 (W4) — how many detail-probe injector leases are alive right now. Zero between runs is
/// the invariant [`BenchInjector`] exists to make true; the falsifier row reads it.
#[must_use]
pub(crate) fn bench_injectors_live() -> usize {
    BENCH_INJECTORS.load(Ordering::Relaxed)
}

static BENCH_INJECTORS: AtomicUsize = AtomicUsize::new(0);

/// v0.8.183 (W4) — **THE BENCHMARK'S DETAIL-PROBE INJECTOR, AS A LEASE** (the v0.8.149 F2 `Lease`
/// pattern the HEIC session pool uses).
///
/// The mixed browse-load stage spawns a detached thread that `try_send`s a `BenchDetailProbe` every
/// 100 ms — one pre-allocated ~179 MB buffer, staged for real — onto `bench_upload_tx`, which is a
/// CLONE OF THE PRODUCTION UPLOAD CHANNEL. It was stopped by a `stop.store(true)` + `join()` pair
/// written as plain statements AFTER the `std::thread::scope(…)` block. `thread::scope` re-panics
/// after joining if any scoped worker unwound, so an unwind skips both lines and the injector runs
/// for the life of the process: **10 × ~179 MB ≈ 1.79 GB/s of staging on Slint's own render queue,
/// forever**, plus a permanent ~179 MB buffer. It also fills the 8-deep upload queue, which is what
/// turns the full-res tier's "upload deferred (queue full) — will re-request" arm into a
/// decode-and-discard loop: one orphan MANUFACTURES a second non-converging cycle.
///
/// The unwind is reachable: `fast_frame_rgba(shot, res, true)` inside the scoped closure is the one
/// decode call in this process without a `catch_unwind`, run over the user's own open folder (the
/// bench defaults to it; synthetic is opt-in). And the outer `catch_unwind` leaves the app looking
/// healthy, so the natural response is to press Run again — orphans STACK. `bench_oom_fired()`
/// cannot quiet them either, because `bench_oom_arm()` clears that latch at the top of every later
/// run.
///
/// A `Drop` guard makes the stop identical on every exit — normal return, `?`, or unwind — which is
/// the whole of the fix: the stage's own `stop`+`join` becomes the destructor, and there is no path
/// left that can skip it.
///
/// FALSIFIER (L28): delete the `Drop` impl (leaving the explicit stop, which is the shipped shape)
/// and `a_panicking_bench_stage_leaves_no_injector` reddens with a live lease after the unwind.
pub(crate) struct BenchInjector {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl BenchInjector {
    /// Spawn `body`, handing it the stop flag it must poll. The lease is counted from before the
    /// spawn, so a reader can never observe a running injector that no lease covers.
    pub(crate) fn spawn(body: impl FnOnce(Arc<AtomicBool>) + Send + 'static) -> BenchInjector {
        let stop = Arc::new(AtomicBool::new(false));
        let theirs = stop.clone();
        BENCH_INJECTORS.fetch_add(1, Ordering::Relaxed);
        let handle = std::thread::spawn(move || body(theirs));
        BenchInjector { stop, handle: Some(handle) }
    }

    /// Stop + join now, releasing the lease. Idempotent; `Drop` calls it.
    pub(crate) fn release(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
            BENCH_INJECTORS.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

impl Drop for BenchInjector {
    /// The whole of the fix: the stop happens on EVERY exit from the lease's scope, an unwind
    /// through `std::thread::scope` included — which is the one path the shipped `stop`+`join`
    /// statements could not be reached by.
    fn drop(&mut self) {
        self.release();
    }
}

/// v0.8.174 (F1): raise it. Called from the uncaptured-error handler's OOM arm, BESIDE the
/// `vram_oom` swap that the tick owns — never instead of it.
pub(crate) fn bench_oom_signal() {
    BENCH_OOM.store(true, Ordering::Relaxed);
}

/// v0.8.174 (F1): has this run seen an OOM? Read per probe iteration and per mixed-stage frame.
pub(crate) fn bench_oom_fired() -> bool {
    BENCH_OOM.load(Ordering::Relaxed)
}

/// v0.8.174 (F1): the abort's ONE log line, naming the stage that was measuring when the device
/// refused memory. Every later reader of the latch is silent — the run aborts as a whole, so five
/// remaining probes would otherwise write five lines about one event. Returns whether it logged
/// (the caller has nothing to do with that; it is what makes the dedup assertable).
pub(crate) fn bench_oom_report(stage: &str) -> bool {
    if !bench_oom_fired() || BENCH_OOM_REPORTED.swap(true, Ordering::Relaxed) {
        return false;
    }
    log_event(&format!(
        "benchmark: ABORTED at {stage} — the GPU reported OUT OF MEMORY. \
         This tier is reported as unsustainable (no number) and the run finishes with partial results."
    ));
    true
}

/// v0.8.174 (F0/F1): the upload probe's LOOP CONTROL, extracted so the abort is unit-assertable
/// (the staging itself is device memory and is not). Runs `stage` up to `n` times, re-reading the
/// run's OOM latch before each iteration, and answers `0.0` the moment it is set — which is
/// exactly the value `bench_upload_fps` turns into the existing NON-BINDING result (0 fps → the
/// tier falls back to its decode rate through `iso_sustained`/`browse_sustained`). The latch is
/// re-read once more after the loop, so an OOM raised by the FINAL iteration cannot leave a
/// number standing that was measured through it.
pub(crate) fn bench_probe_ms(n: usize, mut stage: impl FnMut()) -> f32 {
    let start = Instant::now();
    for _ in 0..n {
        if bench_oom_fired() {
            return 0.0;
        }
        stage();
    }
    if bench_oom_fired() {
        return 0.0;
    }
    start.elapsed().as_secs_f32() * 1000.0
}

/// v0.8.174: the probe's ms → fps conversion, lifted out of the bench worker's closure so the
/// non-binding shape has one definition. `ms <= 0.0` (a timed-out probe, a shut-down upload
/// thread, or an F1 abort) is 0 = NON-BINDING, which `iso_sustained` reads as "no upload number".
pub(crate) fn bench_upload_fps(count: usize, ms: f32) -> u32 {
    if ms > 0.0 {
        ((count as f32 / (ms / 1000.0)).round() as u32).clamp(1, 100_000)
    } else {
        0
    }
}

/// v0.8.174 (F2a): the long side a bench upload probe may ask this box for — the image's own long
/// side, clamped to the machine's real detail-upload ceiling (`detail_cap`: 8192 on a capable card,
/// screen base on a weak one). The MIXED stage's detail probe has done exactly this since v0.7.9
/// (main.rs ~8941) for exactly this reason; the FULL probe was the one ask still unbounded — the
/// laptop's 8216 px, 180 MB a frame, four frames deep, on a box whose whole budget is 4244 MB and
/// whose largest real upload is 17.5 MB. The `.max(1)` mirrors that site's ≥1 guard.
pub(crate) fn bench_probe_long(w: u32, detail_cap: u32) -> u32 {
    w.clamp(1, detail_cap.max(1))
}

/// v0.8.174 (F2b): how many frames one upload probe stages. The target is a CUMULATIVE byte count
/// — big enough that the timed window is stable multi-ms, small enough to stay inside what this
/// machine could hold if a frame ever failed to retire — so it is `min(800 MB, detail_budget)`:
/// 800 MB is the historic figure, and `budgets_for_vram`'s detail budget is the authority on what
/// this card can actually carry (a 4 GB shared-memory iGPU derives far less than 800 MB). The
/// 4..40 clamp keeps a tiny tier from spinning and a huge one from measuring a single frame.
pub(crate) fn bench_probe_count(mb_per_frame: f32, detail_budget: u64) -> usize {
    let target_mb = (detail_budget as f32 / 1_000_000.0).min(800.0);
    ((target_mb / mb_per_frame.max(1.0)).round() as usize).clamp(4, 40)
}

/// v0.8.174 (F2c): the Full tier's HONESTY caption. When [`bench_probe_long`] clamped the upload
/// probe below the benchmarked image's own long side, the Full number is a rate for a frame SMALLER
/// than the camera size named beside it — true of what the app does on this box, and a lie if the
/// reader is left to assume otherwise. Empty string = nothing to say (unclamped, or a legacy save
/// with no probe size recorded), and the two surfaces mount it only when it is non-empty.
pub(crate) fn bench_clamp_note(full_res: u32, probe_res: u32) -> slint::SharedString {
    if probe_res == 0 || probe_res >= full_res {
        return slint::SharedString::new();
    }
    tr_format!(
        "Full {full} px: the upload stage was measured at {probe} px — this machine's own detail-upload ceiling, and the largest frame Falcon ever stages here.",
        full = full_res,
        probe = probe_res
    )
    .into()
}

// ── §43 benchmark math (pure, unit-tested in gpu_bench_tests.rs) ────────────────────
/// §43: one benchmark run's results, worker thread → tick hop. The sender wraps it in an
/// `Option` — `None` means the folder emptied under the worker (clear the running flag,
/// don't mark benchmarked).
pub(crate) struct BenchResult {
    pub(crate) sub_res: u32,   // the subsample tier timed (px, image long side)
    pub(crate) super_res: u32, // the supersample tier timed
    pub(crate) full_res: u32,  // the target-MP native long side (its fps = the zoom rate)
    // v0.7.9 (§60, schema v3): the SUSTAINED per-tier rate the device-limit marker + zoom always-sharp
    // cap read. NO LONGER a uniform min(decode, upload): sub/super = the MIXED browse-sustained rate
    // (`browse_sustained()` — fast frames measured under 10/s detail-lane contention through the shipped
    // priority discipline, then clamped to the isolated ceiling); full = the isolated min
    // (`iso_sustained()`, no full-res browse to mix). B4's decode+upload breakdown below is retained for
    // the bench-text tail.
    pub(crate) sub_fps: u32,
    pub(crate) super_fps: u32,
    pub(crate) full_fps: u32,
    // B4 breakdown: the parallel decode pool's own rate (incl. the pool-side blur mip when
    // async_blur is on — the same per-frame work production pays) and the upload thread's staging
    // rate (measured through the REAL upload thread via UploadJob::BenchProbe). sustained = min.
    pub(crate) sub_decode: u32,
    pub(crate) super_decode: u32,
    pub(crate) full_decode: u32,
    pub(crate) sub_upload: u32,
    pub(crate) super_upload: u32,
    pub(crate) full_upload: u32,
    pub(crate) full_gpu: bool, // full-res timed on nvJPEG (false = the parallel-CPU fallback)
    // v0.9.23 (one-pool): SERIAL single-thread per-decode latency (ms) at each scrub tier
    // (1 warmup + median of 6) — the macOS elastic-pool floor's L input (floor = ceil(r × L)).
    // 0.0 = the pass produced no successful decode (degrades to the conservative floor).
    pub(crate) sub_lat_ms: f32,
    pub(crate) super_lat_ms: f32,
    // v0.8.82 (tester issue 9): PROVENANCE rides with the record — the welcome's Quick
    // benchmark forces a synthetic run without writing the user's "Benchmark with" seg, so
    // the result itself must say where it came from (drain_bench mirrors these into the
    // persisted properties; Fast View annotates when they contradict the seg).
    pub(crate) synthetic: bool, // true = generated target-MP frames, false = the open folder's photos
    pub(crate) synth_mp: i32,   // the target MP a synthetic run used (0 for folder runs)
    // v0.9.60 (W2-5c / ledger L31): the two facts the round-4 tester was never told — WHAT was
    // decoded and at WHAT CONCURRENCY. "162 ms" was a true measurement of a warm-cache JPEG at
    // pool width 10; his lane was cold external-SSD HEVC at width ≤8, and nothing on screen let
    // him see the difference. Empty/0 = not recorded (a pre-v0.9.60 restored record) → the
    // provenance line omits that clause rather than guessing.
    pub(crate) src_fmt: String, // "JPG" / "HEIC" / "mixed (JPG + HEIC)" / "RAW" — bench_format_label
    pub(crate) pool_w: u32,     // the parallel decode width the throughput runs measured at
    // v0.8.174 (F2c): the long side the FULL tier's upload probe actually staged — `full_res`
    // itself on a machine whose detail_cap carries it, this box's ceiling where it does not. It
    // rides with the record for the same reason `synthetic` does: the number is only honest
    // beside the frame size it was measured at, and `bench_clamp_note` is that sentence.
    pub(crate) full_probe_res: u32,
}

/// v0.8.82 (tester issue 9): the honest provenance caption Fast View shows when the
/// displayed result's source disagrees with the "Benchmark with" seg. Composed here
/// because slint! strings can't concatenate ints.
///
/// v0.8.119 (design-sweep Y64): BOTH directions. The caption only ever described
/// synthetic-result-under-a-folder-seg; the mirror case — flip the seg to "Target size",
/// type a bigger camera's MP and don't press Run — left a folder-sourced result sitting
/// under a "Target size · 61 MP" heading with nothing saying where the fps came from,
/// which is the same lie the other way round. The note is now written on EVERY run and
/// every restore; the two surfaces mount it only while the seg disagrees.
pub(crate) fn bench_provenance_note(synthetic: bool, mp: i32) -> slint::SharedString {
    if synthetic {
        tr_format!(
            "This result is from a generated {mp} MP target-size test, not the current folder.",
            mp = mp.max(1)
        )
        .into()
    } else {
        i18n::tr("This result is from the current folder's photos, not a generated target-size test.").into()
    }
}

// ── v0.9.60 (W2-5 / findings ISSUE 1 + ledger L31): THE BENCHMARK SAYS WHAT IT MEASURED ────────
//
// L31: "a benchmark must measure the lane it governs — or its consumers must carry the provenance
// and refuse to promise." Round 4 is the case study: a synthetic, warm-page-cache, JPEG run at
// pool width 10 produced 162 ms, and that number went on to size the pool floor, frost the
// scrub slider's unreachable stops, headline a one-tap "RECOMMENDED FOR THIS MACHINE" card, and
// caption the always-sharp mode — for a lane that measured 528 ms. Every divergence (format,
// storage, cache temperature, concurrency) was a reasonable simplification on its own, and they
// were all in the same direction.
//
// The answer here: SAY what was measured (`bench_format_label` + `bench_provenance_tail`, the Mac's
// result row). A result from generated test images sets the speed limits, the "Always sharp"
// caption and the zoomed pace as a result from the current folder does, on Windows and on a Mac
// alike (the owner, 7 December 2026: "3 should show the speed limit like windows"), and suggests
// starting settings the user applies with Apply.

/// The dominant SOURCE FORMAT of a bench run, for the provenance line. `None` = a RAW-only shot
/// (its finished image is the RAW's embedded preview, which has no standalone extension —
/// `Shot::finished_format`'s own contract), which the label calls "RAW".
///
/// A folder is named by ONE format when that format is at least 80% of the sample; otherwise the
/// label is honest about the mixture and names the top two, because "JPG" would be a lie about a
/// half-HEIC folder and the whole point of this line is not to be lied to about the lane.
/// Pure → unit-tested on any platform.
pub(crate) fn bench_format_label(formats: &[Option<String>]) -> String {
    if formats.is_empty() {
        return String::new(); // nothing sampled → claim nothing
    }
    let mut counts: Vec<(String, usize)> = Vec::new();
    for f in formats {
        let label = f.clone().unwrap_or_else(|| "RAW".to_string()).to_uppercase();
        match counts.iter_mut().find(|(l, _)| *l == label) {
            Some((_, n)) => *n += 1,
            None => counts.push((label, 1)),
        }
    }
    // Most common first; ties broken alphabetically so the label is deterministic.
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    if counts.len() == 1 || counts[0].1 * 100 >= formats.len() * 80 {
        counts[0].0.clone()
    } else {
        format!("mixed ({} + {})", counts[0].0, counts[1].0)
    }
}

/// The macOS tail on the benchmark result row: what was decoded, on which engine, at what width.
/// Empty on Windows by construction — the Windows row keeps its exact bytes, pinned by
/// `the_provenance_tail_is_macos_only_and_omits_what_it_does_not_know` (v0.9.61 / J6: v0.9.60 cited
/// `windows_bench_strings_unchanged`, a test that does not exist; a citation nobody can follow is
/// worse than none, because it reads as coverage). Empty on macOS too when the record carries no
/// provenance (a pre-v0.9.60 saved result): an omitted clause is honest, an invented one is not.
///
/// It says "warm cache" about the THROUGHPUT figures because they genuinely are — the bench warms
/// the file cache on purpose so the tiers stay comparable and the run repeatable (main.rs's
/// `run(sub_res)` warm-up). The serial LATENCY sample no longer is (W2-5b), which is the number
/// the pool floor derives from.
pub(crate) fn bench_provenance_tail(
    src_fmt: &str,
    full_gpu: bool,
    pool_w: u32,
    synthetic: bool,
    synth_mp: i32,
) -> String {
    bench_provenance_tail_for(
        cfg!(target_os = "macos"),
        src_fmt,
        full_gpu,
        pool_w,
        synthetic,
        synth_mp,
    )
}

/// v0.9.61 (J4): the same decision with the PLATFORM as an argument. A `cfg!` inside the fn makes
/// one of its two behaviours dead on whichever host runs the tests, so the "Windows is unchanged"
/// pin and the "macOS says what it measured" pin could never both execute in one run — each host
/// asserted half the contract and took the other half on trust. Parameterised, both arms run
/// everywhere; the shipping wrapper above supplies the real `cfg!`, so nothing about the product
/// behaviour moves.
pub(crate) fn bench_provenance_tail_for(
    is_mac: bool,
    src_fmt: &str,
    full_gpu: bool,
    pool_w: u32,
    synthetic: bool,
    synth_mp: i32,
) -> String {
    if !is_mac {
        return String::new();
    }
    // Language packs (round 2): the `"; "`-joined parts are whole messages, one per combination of
    // what is known (the source, then whether the pool width was recorded). The engine name, the
    // format and the numbers are values. The saved format label stays English (it is persisted);
    // only its "mixed (…)" wording is translated here, where it is shown.
    let engine = if full_gpu { "Image I/O" } else { "CPU" };
    let format = bench_src_fmt_shown(src_fmt);
    let width = pool_w;
    // v0.9.62 (B2.4 / D-Y2): a SYNTHETIC run's source label said "JPG source" — true about the
    // bytes and false about everything the reader takes from it. The generator writes JPEGs, so
    // `bench_format_label` honestly answers "JPG", and the row then read as though a folder of
    // the user's JPEGs had been measured. Name what it actually was — and KEEP the format,
    // because the JPEG fact is precisely WHY the run cannot speak for a HEIC lane.
    match (src_fmt.is_empty(), synthetic, synth_mp > 0, pool_w > 0) {
        (true, _, _, false) => String::new(), // nothing recorded (a pre-v0.9.60 record): say nothing
        (true, _, _, true) => tr_format!(" · full-res on {engine}; measured at pool width {width}", engine = engine, width = width),
        (false, true, true, false) => tr_format!(" · generated {mp} MP {format} test images, warm cache; full-res on {engine}", mp = synth_mp, format = format, engine = engine),
        (false, true, true, true) => tr_format!(" · generated {mp} MP {format} test images, warm cache; full-res on {engine}; measured at pool width {width}", mp = synth_mp, format = format, engine = engine, width = width),
        (false, true, false, false) => tr_format!(" · generated {format} test images, warm cache; full-res on {engine}", format = format, engine = engine),
        (false, true, false, true) => tr_format!(" · generated {format} test images, warm cache; full-res on {engine}; measured at pool width {width}", format = format, engine = engine, width = width),
        (false, false, _, false) => tr_format!(" · {format} source, warm cache; full-res on {engine}", format = format, engine = engine),
        (false, false, _, true) => tr_format!(" · {format} source, warm cache; full-res on {engine}; measured at pool width {width}", format = format, engine = engine, width = width),
    }
}

/// Language packs (round 2): the saved source-format label as SHOWN. `bench_format_label` writes
/// "JPG", "RAW" or "mixed (JPG + HEIC)" into the settings file, so the saved value stays English;
/// format names stay as they are, and only the "mixed (…)" wording is a message.
pub(crate) fn bench_src_fmt_shown(src_fmt: &str) -> String {
    match src_fmt.strip_prefix("mixed (").and_then(|s| s.strip_suffix(')')).and_then(|s| s.split_once(" + ")) {
        Some((first, second)) => tr_format!("mixed ({first} + {second})", first = first, second = second),
        None => src_fmt.to_string(),
    }
}

/// Shown only before a recommendation exists.
pub(crate) const BENCH_REC_HINT_PRE: &str = tr_noop!("shown after the run");

/// v0.9.60 (W2-5b): hold a file's data OUT of the unified buffer cache for as long as this guard
/// lives. `F_GLOBAL_NOCACHE` (fcntl 55) sets the flag on the VNODE, not on our descriptor, so the
/// reads that matter — Image I/O's, on its own fd, inside `fast_frame_rgba` — are covered too.
///
/// WHAT IT BUYS, EXACTLY (the honest limit, because this is an honesty item): pages already
/// resident when the flag goes on can still serve the FIRST read. What the flag guarantees is that
/// reads under it do not KEEP their pages, so every sample after the first re-reads from the
/// device. The caller takes a median of six with one warm-up discarded, so at most the discarded
/// sample can be page-cache-warm — the median is a real-read figure. Paired with the caller's
/// preference for shots the throughput runs never touched, the common case is cold throughout.
///
/// Restores the flag on drop (it is a property of the vnode, which outlives our descriptor) and
/// closes via `File`'s own Drop. Any failure degrades to "measured warm", which is exactly the
/// pre-v0.9.60 behaviour — never an error path for the user.
#[cfg(target_os = "macos")]
pub(crate) struct NoPageCache(std::fs::File);

#[cfg(target_os = "macos")]
impl Drop for NoPageCache {
    fn drop(&mut self) {
        use std::os::unix::io::AsRawFd;
        // SAFETY: the fd is owned by `self.0` and still open here; F_GLOBAL_NOCACHE takes an int.
        unsafe { fcntl_global_nocache(self.0.as_raw_fd(), 0) };
    }
}

#[cfg(target_os = "macos")]
#[link(name = "c")]
extern "C" {
    fn fcntl(fd: std::ffi::c_int, cmd: std::ffi::c_int, ...) -> std::ffi::c_int;
}

/// `fcntl(fd, F_GLOBAL_NOCACHE, on)` — 55 is `F_GLOBAL_NOCACHE` in xnu's `sys/fcntl.h`.
#[cfg(target_os = "macos")]
unsafe fn fcntl_global_nocache(fd: std::ffi::c_int, on: std::ffi::c_int) -> std::ffi::c_int {
    const F_GLOBAL_NOCACHE: std::ffi::c_int = 55;
    fcntl(fd, F_GLOBAL_NOCACHE, on)
}

/// Arm [`NoPageCache`] for a path. `None` when the file can't be opened or the flag is refused —
/// the caller simply measures what it would have measured before.
#[cfg(target_os = "macos")]
pub(crate) fn defeat_page_cache(path: &std::path::Path) -> Option<NoPageCache> {
    use std::os::unix::io::AsRawFd;
    let f = std::fs::File::open(path).ok()?;
    // SAFETY: `f` owns a live fd for the duration of this call and of the returned guard.
    if unsafe { fcntl_global_nocache(f.as_raw_fd(), 1) } < 0 {
        return None;
    }
    Some(NoPageCache(f))
}

/// Restore the persisted benchmark block onto the UI, schema-gated (B4) — v0.8.82:
/// extracted VERBATIM from the boot closure so the provenance round-trip is unit-testable
/// (`bench_provenance_roundtrip`: build_settings → serde → this). `screen` = the CURRENT
/// screen long side (the tiers re-derive against it; a monitor change shifts the
/// bracketing while the fps stay the best available estimate).
/// B4 gate: only restore a saved bench if its schema matches the CURRENT one. A pre-B4
/// save (bench_ver defaults to 0) held decode-only-era fps — optimistic, blind to blur +
/// upload — so it's DISCARDED: benchmarked stays false, the row shows "device not yet
/// tested", and the user re-benches once to get honest sustained numbers.
pub(crate) fn restore_bench_ui(app: &MainWindow, settings: &Settings, screen: u32) {
    if settings.bench_ver != crate::browse_limits::BENCH_SCHEMA_VER
        || (settings.bench_sub_fps <= 0
            && settings.bench_super_fps <= 0
            && settings.bench_fullres_fps <= 0)
    {
        return;
    }
    app.set_benchmarked(true);
    app.set_bench_w(settings.bench_w);
    app.set_bench_sub_fps(settings.bench_sub_fps);
    app.set_bench_super_fps(settings.bench_super_fps);
    app.set_bench_fullres_fps(settings.bench_fullres_fps);
    app.set_bench_full_gpu(settings.bench_full_gpu);
    // v0.9.23 (one-pool): seed the serial-latency live source from the SAME schema-gated record,
    // so the periodic save's stamp round-trips it (a schema-discarded record seeds nothing and the
    // stale latencies die with it, exactly like the fps above).
    set_bench_lat(BenchLat {
        sub_ms: settings.bench_sub_lat_ms,
        super_ms: settings.bench_super_lat_ms,
    });
    // v0.9.60 (W2-5c): the provenance seeds from the SAME schema-gated record, so the restored
    // result row can say what it measured — and so the next periodic save round-trips it instead
    // of dropping it (the reason both of these live outside Slint at all).
    set_bench_prov(BenchProv {
        src_fmt: settings.bench_src_fmt.clone(),
        pool_w: settings.bench_pool_w.max(0) as u32,
    });
    // v0.8.82 (tester issue 9): the provenance round-trips with the record — Fast View's
    // honest caption survives a restart (its mount also needs the note, composed here).
    app.set_bench_synthetic(settings.bench_synthetic);
    app.set_bench_synth_mp(settings.bench_synth_mp);
    // v0.8.119 (Y64): written for BOTH provenances — the mount gate is the seg disagreement now,
    // not the direction. (Reached only past the schema gate above, so "no benchmark yet" still
    // leaves the property at its "" default and neither surface mounts anything.)
    app.set_bench_synth_note(bench_provenance_note(
        settings.bench_synthetic,
        settings.bench_synth_mp,
    ));
    // v0.8.174 (F2c): the Full tier's clamp caption, rebuilt the same way from the same record —
    // the persisted probe size against the persisted benchmarked long side. A pre-v0.8.174 file has
    // no probe size (0) and composes nothing, which is the pre-round rendering exactly.
    app.set_bench_clamp_res(settings.bench_full_probe_res);
    app.set_bench_clamp_note(bench_clamp_note(
        settings.bench_w.max(0) as u32,
        settings.bench_full_probe_res.max(0) as u32,
    ));
    // Rebuild the tier labels from the REAL benchmarked long side (persisted as bench_w), so a
    // folder-mode run's labels survive a restart intact — its W was the folder's image size, not
    // the target MP (review finding). Fall back to the target MP for pre-bench_w saves. The
    // persisted fps are SUSTAINED (B4); the decode/upload breakdown isn't persisted, so the
    // restored row leads with sustained and omits the tail (a fresh run shows the full breakdown).
    let mp = settings.bench_target_mp.clamp(crate::BENCH_MP_MIN, crate::BENCH_MP_MAX);
    let w = if settings.bench_w > 0 { settings.bench_w as u32 } else { mp_to_long_side(mp) };
    let (sub_res, super_res) = bench_tiers(w, screen);
    // Language packs (round 2): the readout is one message; the provenance tail is its own ` · `
    // clause, separator included, appended as the copy results append theirs.
    app.set_bench_text(slint::format!(
        "{}{}",
        tr_format!(
            "Faster preview {sub_res}: {sub_fps}, Sharper preview {super_res}: {super_fps}, Full {full_res}: {full_fps} fps (browse-sustained)",
            sub_res = sub_res,
            sub_fps = settings.bench_sub_fps,
            super_res = super_res,
            super_fps = settings.bench_super_fps,
            full_res = w,
            full_fps = settings.bench_fullres_fps
        ),
        // v0.9.60 (W2-5c): the macOS provenance tail — "" on Windows by construction, and "" here
        // too for a record saved before this wave (it has no provenance to state).
        bench_provenance_tail(
            &settings.bench_src_fmt,
            settings.bench_full_gpu,
            settings.bench_pool_w.max(0) as u32,
            settings.bench_synthetic,
            settings.bench_synth_mp
        )
    ));
    app.set_zoom_sharp_note(zoom_sharp_note(settings.bench_fullres_fps, settings.bench_full_gpu));
    // v0.8.67 (D): the welcome card's recommendation — rebuilt from the restored bench
    // exactly like the tier labels above (same w, current screen), so an already-benched
    // machine shows a live card the moment the panel opens.
    // Generated results offer starting settings too; their source label is derived in the UI.
    publish_bench_rec(
        app,
        settings.bench_sub_fps,
        settings.bench_super_fps,
        w,
        screen,
    );
}

/// v0.8.123 (I3, owner-ruled 2026-07-28) — THE §43 CAPTION'S MISSING SENTENCE, from ONE producer.
///
/// Both of the "Always sharp" captions quote a RATE, and both of those rates are JPEG figures. The
/// benchmarked one is [`zoom_sharp_note`], built from `bench_fullres_fps` — the full-res benchmark,
/// which runs on the bench source (a JPEG or a synthetic frame) and on the nvJPEG path where one
/// exists. The unbenchmarked one is the popup's "Held to ~10 fps while zoomed" line, whose 10 is
/// `effective_scrub_fps`'s own JPEG-era floor. On a 48 MP HEIC the sustained full-res landing rate
/// is ~1.1 shots/s measured — an order of magnitude under either number — so a photographer who
/// turned this mode on and browsed a phone folder was told he had chosen ~14 fps and got one shot
/// per multi-second HEVC decode, with no line anywhere saying the figure did not apply to his files.
/// That is the ZOOMED half of the owner's 07-28 arrow-hold report, stated as a copy defect rather
/// than a pacing one: the mode did exactly what it promises, and the promise named the wrong lane.
/// The UNZOOMED half of that same report was a separate defect with its own fix — an unzoomed
/// key-hold ran one full unrationed costly decode per shot PASSED, closed as I2 (`costly_c` /
/// [`detail_tier_gated`]) — and nothing about the opt-in hold explains or excuses it.
///
/// ONE producer, EVERY arm: the speed panel's "Always sharp" hover text joins this sentence after
/// whichever arm holds (13 December 2026: the panel's explanations are their controls' hover texts,
/// no longer paragraphs), so it appears with the benched sentence and with the unbenched one alike and
/// cannot go stale against only one of them. It deliberately does NOT quote a number: the honest number is
/// per-file (a 12 MP HEIC and a 48 MP HEIC are a decade apart), and §43's own EWMA only learns the
/// live one after a few landings (see [`crate::navigation::DETAIL_FPS_MAX_GAP_S`], the I4 fix that lets it
/// learn such a lane at all).
///
/// v0.8.124 (R8) — CAPABILITY-GATED, AND SELF-CONTAINED. Two defects in the v0.8.123 sentence.
/// (1) It named HEIC as "a slow format" unconditionally, while the same binary's own cost model says
/// no format is costly where [`heic_fast_accelerated`] holds — `SrcKind::Heic if !heic_accelerated
/// => FastCost::Costly`, and the Mac trunk's own boot line says the costly-pool machinery is INERT
/// there because Image I/O decodes HEIC in hardware. So the sentence is emitted only where the HEIC
/// lane is software-decoded, exactly as the neighbouring [`zoom_sharp_note`] names its full-res
/// engine per-OS; on an accelerated lane it is ABSENT (empty string, and the speed panel's "Always sharp"
/// hover text adds it only where it is not empty) rather than softened into a tautology. (2) "which is well under this figure" was a pointer
/// across a paragraph break and a colour change to whichever of the two rate lines happened to be
/// rendered above it. The replacement names the format and states what the user will SEE, so it
/// reads correctly under the benched line and under the amber "~10 fps" line without pointing at
/// either, and makes no quantitative comparative claim at all.
///
/// v0.8.149 (F4) — IT ASKS THE ZOOM LANE NOW, NOT THE FAST LANE, and that was a real defect.
///
/// The caption is about ZOOMED STEPPING: "each zoomed step waits for the full frame". The predicate
/// it consulted, [`heic_fast_accelerated`], is about the FAST/detail browse lane, and after E5 those
/// two stopped being the same fact on Windows. E5's own DEVIATIONS paragraph says so outright: the
/// ROI/zoom full-decode path (`decode_full_rgb`) reaches `decode_source_rgb`'s HEIC arm, NOT
/// `decode_heic_lane`, so it never sees rung 0 and a 100 % inspection still pays a full WIC decode.
/// So on a box with the lane live, v0.8.148 DELETED a true warning: the caption went silent about a
/// zoom that is still exactly as slow as it was.
///
/// [`heic_zoom_accelerated`] is the honest predicate and today it is one `cfg!`. Where the zoom
/// lane IS hardware (macOS, whose Image I/O serves every tier) the caption stays absent, which is
/// the v0.8.124 behaviour the Mac trunk already has and the only case the R8 gate was ever right
/// about.
///
/// A side effect worth stating because it removes a whole class of bug: the property is published
/// ONCE, from the settings-apply path, and the boot probe lands a few hundred ms LATER on its own
/// thread — so a predicate that could change after boot needed a re-publish that was never written,
/// and the caption would have been whatever the pre-probe answer happened to be. A `cfg!` cannot
/// race. When routing the ROI path flips this, the re-publish becomes real work and this note is
/// where the next reader will find that out.
///
/// FALSIFIER (L28): change the sentence and the caption row's byte-identity assert reddens; make it
/// consult `heic_fast_accelerated` again and `the_always_sharp_caption_names_the_zoom_lane_not_the_browse_lane`
/// reddens; join it after only one arm of the "Always sharp" hover text and the every-arm rig row reddens.
pub(crate) fn zoom_sharp_slow_note() -> &'static str {
    zoom_sharp_slow_note_for(heic_zoom_accelerated())
}

/// The caption as a PURE function of the one fact it turns on, so a rig row can drive BOTH strings
/// to the real Slint property on either trunk instead of only the one this build happens to be.
pub(crate) fn zoom_sharp_slow_note_for(zoom_accelerated: bool) -> &'static str {
    if zoom_accelerated {
        // A hardware ZOOM lane: there is no slow step to warn about and the honest caption is the
        // one without this line.
        ""
    } else {
        i18n::tr("HEIC files step at their decode rate here — each zoomed step waits for the full frame.")
    }
}

/// v0.8.149 (F4): is the ZOOM/ROI full-decode lane hardware-accelerated for HEIC on this trunk?
///
/// Deliberately NOT [`heic_fast_accelerated`]. That one answers for the browse tiers the E5 charter
/// routed (fast + detail); this one answers for `decode_full_rgb` → `decode_source_rgb`, which E5
/// left unrouted on Windows and the E6 audit deferred (A8) to the wave that routes web-export and
/// ROI together. Until then the Windows answer is a flat false and it is true by construction, not
/// by hope: there is no call site anywhere that can put a HEIC zoom decode on the hardware lane.
///
/// ROUTING THE ROI PATH FLIPS THIS, and that is the whole maintenance instruction: when
/// `decode_source_rgb`'s HEIC arm gains rung 0, this becomes `heic_fast_accelerated()` (or whatever
/// per-folder service predicate that wave lands on) and the caption starts tracking the lane again.
/// Do not flip it before the call site exists — a caption that claims a fast zoom the app cannot
/// perform is the exact defect F4 was raised for, in the other direction.
#[inline]
pub(crate) fn heic_zoom_accelerated() -> bool {
    cfg!(target_os = "macos")
}

/// §43: the speed panel's Always-sharp expected-rate sentence — built HERE because slint! strings
/// can't interpolate (the Rust tokenizer owns the literal). The first sentence of the "Always sharp"
/// option's hover text while a benchmark may speak for this folder (13 December 2026: the panel's
/// explanations are their controls' hover texts, no longer paragraphs).
/// v0.8.123 (I3): the slow-format caveat is NOT appended here — the hover text joins it after a line
/// break, after every arm ([`zoom_sharp_slow_note`]).
pub(crate) fn zoom_sharp_note(full_fps: i32, gpu: bool) -> slint::SharedString {
    tr_format!(
        "Zoomed browsing shows only sharp full-res frames — no blur. It paces to your card's real decode+upload rate (benched ≈ {fps} fps on {engine} at this size), holding steady if a fast burst outruns it.",
        fps = full_fps.max(1),
        // v0.9.10 (Mac fix 3): name the full-res engine per-OS — the same token the bench log carries.
        // Windows string byte-identical ("on nvJPEG"), pinned by windows_strings_unchanged; macOS = the
        // Image I/O accel slot that actually times the Full tier.
        engine = if gpu {
            if cfg!(target_os = "macos") { "Image I/O" } else { "nvJPEG" }
        } else {
            "CPU"
        }
    )
    .into()
}

/// §43: image long side (px) for a target megapixel count, assuming a 3:2 frame —
/// `long = √(MP·10⁶·3/2)`. 45 MP → 8216 (the R5 II's 8192×5464 rounds through here).
pub(crate) fn mp_to_long_side(mp: i32) -> u32 {
    ((mp.max(1) as f64 * 1_000_000.0 * 3.0 / 2.0).sqrt().round()) as u32
}

/// §43: `(sub, super)` — the image's DCT tiers (`W, W/2, W/4, …`, the stops the fast decoder can
/// actually land on) BRACKETING the screen long side `s`, so the pick adapts to BOTH image and
/// screen: `super` = the smallest tier ≥ s (decode just above the screen → downsample, sharp);
/// `sub` = the tier below it (decode just below the screen → upscale at render, faster/softer).
/// `w ≤ s` → the source itself is the super tier (can't decode above native), sub = w/2.
/// Why screen-relative (the 2026-07-07 correction): W=8192 brackets a 3840 screen as 4096/2048,
/// but a 5120-wide 5K as 8192/4096 — a fixed W/2 would under-serve the 5K.
pub(crate) fn bench_tiers(w: u32, s: u32) -> (u32, u32) {
    let w = w.max(2);
    let n = ((w as f64 / s.max(1) as f64).log2().floor()).max(0.0) as u32;
    let sup = (w >> n.min(30)).max(2);
    (sup / 2, sup)
}

/// v0.7.6 (B4): the ISOLATED per-tier sustained rate = min(decode pool, upload stage). A 0 upload
/// (the probe was unavailable / non-binding) leaves the decode rate standing. Since v0.7.9 this is
/// the CEILING the browse-sustained number can't exceed (mixed contention can only slow a tier), and
/// the rate the Full tier still reports directly (it has no mixed stage — no full-res browse).
pub(crate) fn iso_sustained(decode: u32, upload: u32) -> u32 {
    if upload > 0 { decode.min(upload) } else { decode }
}

/// v0.7.9 (§60): the BROWSE-sustained per-tier rate the sub/super device-limit marker reports — the
/// MIXED-load measurement (the decode pool's fast frames flowing end-to-end while detail-sized uploads
/// contend through the shipped two-lane upload discipline). Clamped to `iso_sustained` so hardware /
/// measurement noise can never report a browse rate ABOVE the contention-free ceiling. A 0 `mixed`
/// (the probe was unavailable — upload thread gone mid-bench) is non-binding: it falls back to the
/// isolated ceiling exactly like a failed upload probe does.
pub(crate) fn browse_sustained(mixed: u32, decode: u32, upload: u32) -> u32 {
    let iso = iso_sustained(decode, upload);
    if mixed > 0 { mixed.min(iso) } else { iso }
}

/// 1.0.15 (audit 2026-10-17, finding 2): one of the benchmark's parallel decode runs — `frames`
/// attempts work-stolen across `workers` threads, `attempt(j)` answering whether attempt `j`
/// DECODED. Returns `(successes, seconds)`. The preview tiers and the CPU full-size fallback used to
/// divide the number of ATTEMPTS by the wall time, so a folder whose sampled photos all failed to
/// decode still reported a positive rate (and a recommendation built on it). A failed decode is not
/// a measured frame.
pub(crate) fn bench_pool_run(workers: usize, frames: usize, attempt: impl Fn(usize) -> bool + Sync) -> (usize, f32) {
    let counter = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let start = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..workers.max(1) {
            s.spawn(|| loop {
                let j = counter.fetch_add(1, Ordering::Relaxed);
                if j >= frames {
                    break;
                }
                if attempt(j) {
                    done.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    });
    (done.load(Ordering::Relaxed), start.elapsed().as_secs_f32().max(0.001))
}

/// The rate of a benchmark run from its SUCCESSFUL decodes: 0 when nothing decoded (not measured),
/// otherwise the long-standing 1..240 clamp. The one conversion every decode tier uses.
pub(crate) fn bench_rate(successes: usize, secs: f32) -> u32 {
    if successes == 0 {
        return 0;
    }
    ((successes as f32 / secs.max(0.001)).round() as u32).clamp(1, 240)
}

/// May a run's decode rates become a benchmark result? Only when every decode tier it measured
/// (Faster preview, Sharper preview, Full) decoded at least once. A tier with no successful decode
/// has no figure; letting the run through would show one anyway (the always-sharp caption floors
/// the full rate at 1) or recommend from nothing (`bench_recommendation` falls to its lowest stop
/// for a 0 rate). Full-size decoding reads the same source the zoom does — a RAW-only shot's
/// embedded preview included — so a folder whose previews decode but whose full size never does is
/// one Falcon cannot zoom either. A 0 UPLOAD probe is a different condition (unavailable, not
/// failed) and stays non-binding in `iso_sustained`/`browse_sustained`.
pub(crate) fn bench_decodes_usable(sub_decode: u32, super_decode: u32, full_decode: u32) -> bool {
    sub_decode > 0 && super_decode > 0 && full_decode > 0
}

// ── v0.8.67 (D): the welcome panel's RECOMMENDED card — bench → one-tap settings ────────────
/// The scrub-speed stops the speed popup's CustomSeg exposes (5 / 12 / 20 / 30 / Max=120). The
/// recommendation picks from EXACTLY these so "Apply" lands on a named stop, never a custom value.
pub(crate) const SCRUB_STOPS: [i32; 5] = [5, 12, 20, 30, 120];

/// Derive the welcome panel's recommendation from a benchmark result — the SAME guidance the
/// existing surfaces encode, made one-tap: the scrub slider's device-limit veil marks the
/// browse-sustained rate at the ACTIVE quality tier (`limit-frac` reads super_fps when
/// quality_super else sub_fps), and the user is expected to pick a stop at-or-below it. So:
///   • tier: SUPERSAMPLE (the sharper stop) when its sustained rate carries the 20 fps mid stop —
///     else fall back to SUBSAMPLE (the faster/softer stop), exactly the trade the Fast View copy
///     describes;
///   • scrub fps: the LARGEST named stop ≤ the chosen tier's sustained rate (floor 5; Max only
///     when the tier truly sustains 120).
/// Returns `(scrub_fps, quality_super, tier_res)` where `tier_res` = the chosen tier's decode long
/// side from [`bench_tiers`] (the same label the bench row shows). Pure; unit-tested.
pub(crate) fn bench_recommendation(sub_fps: i32, super_fps: i32, w: u32, screen: u32) -> (i32, bool, u32) {
    let want_super = super_fps >= 20;
    let fps_at_tier = if want_super { super_fps } else { sub_fps };
    let stop = SCRUB_STOPS
        .iter()
        .rev()
        .find(|&&s| fps_at_tier >= s)
        .copied()
        .unwrap_or(SCRUB_STOPS[0]);
    let (sub_res, super_res) = bench_tiers(w, screen);
    (stop, want_super, if want_super { super_res } else { sub_res })
}

/// The RECOMMENDED card's one-line text ("Scrub 20 fps · Supersample 2054" / "Scrub Max · …") —
/// built in Rust because slint! strings can't interpolate ints. "" is the card's placeholder state
/// (not yet benchmarked) — the caller only calls this with a real result.
pub(crate) fn bench_rec_text(sub_fps: i32, super_fps: i32, w: u32, screen: u32) -> slint::SharedString {
    let (fps, sup, res) = bench_recommendation(sub_fps, super_fps, w, screen);
    // Language packs (round 2): one whole message per speed and preview tier.
    let text = match (fps >= 120, sup) {
        (true, true) => tr_format!("Browse at maximum speed, sharper preview {res} px", res = res),
        (true, false) => tr_format!("Browse at maximum speed, faster preview {res} px", res = res),
        (false, true) => tr_format!("Browse at {fps} photos/s, sharper preview {res} px", fps = fps, res = res),
        (false, false) => tr_format!("Browse at {fps} photos/s, faster preview {res} px", fps = fps, res = res),
    };
    text.into()
}

/// v0.8.160 (B4/U11): publish the RECOMMENDATION — its sentence AND the two settings it names — in
/// one call, from the one pure derivation.
///
/// `bench-rec-applied` is a Slint binding over `(scrub-fps, quality-super)` against these two (and false while
/// `ultrafast` is on, when the recommendation is not what is in force), so
/// the card's label is a fact about the live settings rather than a latch someone has to remember
/// to clear. The fps is published EXACTLY as `on_apply_bench_rec` writes it (the same
/// `clamp(1, 120)`), because the binding is an equality: a recommendation published unclamped would
/// read "not applied" the instant it was applied.
///
/// Generated-image measurements suggest starting settings on either platform.
pub(crate) fn publish_bench_rec(
    app: &MainWindow,
    sub_fps: i32,
    super_fps: i32,
    w: u32,
    screen: u32,
) {
    app.set_bench_rec_text(bench_rec_text(sub_fps, super_fps, w, screen));
    app.set_bench_rec_hint(i18n::tr(BENCH_REC_HINT_PRE).into());
    let (fps, sup, _res) = bench_recommendation(sub_fps, super_fps, w, screen);
    app.set_bench_rec_fps(bench_rec_scrub_fps(fps));
    app.set_bench_rec_super(sup);
}

/// 1.0.15 (audit 2026-10-17, finding 3): a run that produced NO usable result clears the previous
/// one — the drain's `None` arm (an emptied folder, a failed image generation, a caught worker
/// panic, a sample with no successful decode). It used to clear only the running flags, so the
/// earlier run's rates, provenance and recommendation stayed live and were saved again, with
/// `benchmarked` still set: a recommendation from a result the failed rerun no longer stood behind.
///
/// Every property a successful drain (`browse_limits::drain_bench`) or a restore (`restore_bench_ui`) writes
/// returns to its fresh-window default, and both live memos are emptied, so the window is exactly a
/// never-benchmarked one: the next save writes `bench_ver = 0` with zeroed fields, which
/// `restore_bench_ui` discards. The user's own choices are NOT result data and stay as they are —
/// the browsing speed and preview quality (even when set by Apply), "Benchmark with" and the target
/// size. The readout text is the caller's.
pub(crate) fn clear_bench_result(app: &MainWindow) {
    app.set_benchmarked(false);
    app.set_bench_w(0);
    app.set_bench_sub_fps(0);
    app.set_bench_super_fps(0);
    app.set_bench_fullres_fps(0);
    app.set_bench_full_gpu(true); // the property's declared default
    app.set_bench_synthetic(false);
    app.set_bench_synth_mp(0);
    app.set_bench_synth_note("".into());
    app.set_bench_clamp_res(0);
    app.set_bench_clamp_note("".into());
    app.set_zoom_sharp_note("".into());
    app.set_bench_rec_text("".into());
    app.set_bench_rec_hint(i18n::tr(BENCH_REC_HINT_PRE).into());
    app.set_bench_rec_fps(0.0);
    app.set_bench_rec_super(false);
    set_bench_lat(BenchLat::default());
    clear_bench_prov();
}

/// 1.0.15 (review R1): a benchmark that ends with no usable result, by either route — the drain's
/// `None` arm (the run started and produced nothing) and Run benchmark pressed on Current folder with
/// no photos open (refused before it starts, in `on_run_benchmark`). Both clear the previous result
/// ([`clear_bench_result`]) and say why, so neither leaves an older run's rates and recommendation
/// live and saved.
pub(crate) fn show_bench_no_result(app: &MainWindow) {
    clear_bench_result(app);
    app.set_bench_text(i18n::tr("no photos to benchmark").into());
}

/// Apply the same recommendation shown by the welcome and Settings cards.
/// Kept separate from callback registration so the real action can run in headless tests.
pub(crate) fn apply_bench_rec(a: &MainWindow) {
    if !a.get_benchmarked() || a.get_bench_rec_text().is_empty() {
        return; // placeholder state — the Apply button is disabled too; defensive double-gate
    }
    // Applying starting settings is an explicit preference change. Synthetic results retain
    // their provenance and cannot enable the separate Mac runtime benchmark gates.
    let w = if a.get_bench_w() > 0 {
        a.get_bench_w() as u32
    } else {
        mp_to_long_side(a.get_bench_target_mp())
    };
    let (fps, sup, _res) =
        bench_recommendation(a.get_bench_sub_fps(), a.get_bench_super_fps(), w, screen_long());
    let f = bench_rec_scrub_fps(fps);
    a.set_scrub_fps(f);
    a.set_fps_text(fps_title(f));
    a.set_quality_super(if sup { 1 } else { 0 });
    // The pick is Faster or Sharper preview, so Apply turns Ultrafast off, as picking either in Fast View does.
    a.set_ultrafast(false);
    // v0.8.160 (B4/U11): no latch write. `bench-rec-applied` is a binding over the pair this
    // block just wrote against the pair the card recommends, so it turns true HERE and turns
    // false again the moment the reader moves either control — in both directions, with no
    // demotion edge for a future change to forget.
    log_event(&format!(
        "welcome: bench recommendation applied (scrub {fps} fps, {})",
        if sup { "supersample" } else { "subsample" }
    ));
}

/// The recommendation's scrub stop as the `scrub-fps` property actually holds it. ONE clamp, two
/// readers (the Apply callback writes it; `publish_bench_rec` publishes it for the comparison).
#[inline]
pub(crate) fn bench_rec_scrub_fps(stop: i32) -> f32 {
    (stop as f32).clamp(1.0, 120.0)
}

#[cfg(test)]
#[path = "gpu_bench_tests.rs"]
mod tests;

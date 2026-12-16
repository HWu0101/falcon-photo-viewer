//! v0.9.9 (P6): the TEMPORARY dev "posture benchmark" — a measurement instrument for the upcoming
//! battery/posture design. It grafts onto the §43 benchmark infrastructure (same synthetic frames,
//! same fast-tier decode the live pool uses) but is otherwise independent: LOG-ONLY output
//! (`posture-bench: …` lines in falcon.log) — it NEVER routes results through `drain_bench` / the §43
//! UI fields. It exists to turn the E-core-throughput / pool-width-scaling / Apple-media-engine
//! numbers (today estimates) into real measurements a non-dev Mac tester can produce.
//!
//! This module is the PURE core (plan builder + matrix runner + QoS binding + result types), unit-
//! tested headlessly. The orchestration (header line, synthetic frames, the Image I/O arm, the
//! per-line logging, the done line) lives in `browse_limits.rs` at the callback site, where `synth_bench_dir`,
//! `ImageIODecoder`, and the runtime atomics live. Removed once the posture design lands.

use falcon_decode::{fast_frame_rgba, Shot};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

/// The scheduling class a CPU-matrix cell runs its workers under. `Utility` is measured only on
/// macOS (E-core-affine QoS band); on Windows the plan builder never emits a `Utility` cell, so
/// this variant is inert there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PostureQos {
    /// The default scheduling class — the app's real decode-pool posture.
    Default,
    /// `QOS_CLASS_UTILITY` (macOS only) — nudges the worker onto the efficiency cores so the bench
    /// can measure E-core throughput vs the default P-core-preferred placement.
    Utility,
}

impl PostureQos {
    /// The log-line token (`qos=default` / `qos=utility`).
    pub(crate) fn tag(self) -> &'static str {
        match self {
            PostureQos::Default => "default",
            PostureQos::Utility => "utility",
        }
    }
}

/// One cell of the CPU throughput matrix: `width` decode-pool workers under scheduling class `qos`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct PostureCell {
    /// Worker-thread count for this cell.
    pub(crate) width: usize,
    /// The scheduling class the workers run under.
    pub(crate) qos: PostureQos,
}

/// The measured result of one cell. `err` is `Some` when the cell produced no successful decode (the
/// instrument logs a `FAILED` line for it and continues — it never aborts the run).
#[derive(Clone, Debug)]
pub(crate) struct PostureResult {
    pub(crate) width: usize,
    pub(crate) qos: PostureQos,
    /// Throughput = successfully-decoded frames ÷ wall-clock seconds.
    pub(crate) fps: f64,
    /// Mean per-frame decode time (ms) across every worker's successful decodes.
    pub(crate) avg_ms: f64,
    /// Median per-frame decode time (ms).
    pub(crate) med_ms: f64,
    /// Successfully-decoded frame count (equals the planned frame count when every decode succeeds).
    pub(crate) frames: usize,
    /// `Some(why)` when the cell decoded nothing — the orchestration logs a `FAILED` line.
    pub(crate) err: Option<String>,
}

/// Mean + median of a sample set (ms), sorting `samples` in place for the median. `(0.0, 0.0)` for an
/// empty set. Shared by the CPU matrix and the Image I/O latency arm.
pub(crate) fn avg_med(samples: &mut [f64]) -> (f64, f64) {
    if samples.is_empty() {
        return (0.0, 0.0);
    }
    let sum: f64 = samples.iter().sum();
    let avg = sum / samples.len() as f64;
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid = samples.len() / 2;
    let med = if samples.len().is_multiple_of(2) {
        (samples[mid - 1] + samples[mid]) / 2.0
    } else {
        samples[mid]
    };
    (avg, med)
}

/// Build the CPU throughput matrix plan. Widths {2, 3, 4, 6, 8, `full_pool_width`} — the last deduped
/// if it collides with a fixed width (the common case on an ≤10-logical-core machine, where the pool
/// caps at 8). `include_utility` (macOS only — the caller passes `cfg!(target_os = "macos")`) adds a
/// second `Utility`-QoS cell per width; on Windows the matrix is `Default`-only. Pure — unit-tested.
pub(crate) fn build_posture_plan(full_pool_width: usize, include_utility: bool) -> Vec<PostureCell> {
    let base = [2usize, 3, 4, 6, 8];
    let mut widths: Vec<usize> = base.to_vec();
    if !base.contains(&full_pool_width) {
        widths.push(full_pool_width);
    }
    let mut plan = Vec::with_capacity(widths.len() * if include_utility { 2 } else { 1 });
    for &w in &widths {
        plan.push(PostureCell { width: w, qos: PostureQos::Default });
        if include_utility {
            plan.push(PostureCell { width: w, qos: PostureQos::Utility });
        }
    }
    plan
}

/// macOS: pin the CURRENT thread to the `QOS_CLASS_UTILITY` band so its work is scheduled toward the
/// efficiency cores. Direct FFI (the libc crate carries no `pthread_set_qos_class_self_np` binding as
/// of 0.2.x — the same zero-new-deps direct-FFI route the v0.9.8 CoreGraphics ICC arm took).
/// `QOS_CLASS_UTILITY` = `0x11` per `<sys/qos.h>`; a relative priority of 0 = the band's default.
#[cfg(target_os = "macos")]
fn apply_utility_qos() {
    // `qos_class_t` is an unsigned enum (c_uint); the second arg is a signed relative priority.
    extern "C" {
        fn pthread_set_qos_class_self_np(
            qos_class: libc::c_uint,
            relative_priority: libc::c_int,
        ) -> libc::c_int;
    }
    const QOS_CLASS_UTILITY: libc::c_uint = 0x11;
    // Best-effort: a non-zero return (never observed for a valid band) just leaves the thread at its
    // default QoS — the cell still measures, it simply isn't E-core-nudged. Never a panic.
    unsafe {
        let _ = pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0);
    }
}

/// Run ONE matrix cell: spawn `width` scoped workers that pull the next frame index off a shared
/// atomic (the exact work-steal pool pattern the app's decode pool + the §43 bench use) and decode it
/// through the SAME fast-tier entry the live pool runs (`fast_frame_rgba(shot, stop, true)`). Each
/// worker records its successful decodes' per-frame ms; the cell's fps = total decoded ÷ wall-clock.
/// A worker panic is swallowed (`join().unwrap_or_default()` → no durations) so a cell can degrade to
/// `err` but never aborts the run.
fn run_cell(width: usize, qos: PostureQos, shots: &[Shot], stop: u32, frames: usize) -> PostureResult {
    let n = shots.len().max(1);
    let counter = AtomicUsize::new(0);
    let wall_start = Instant::now();
    let per: Vec<Vec<f64>> = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(width.max(1));
        for _ in 0..width.max(1) {
            let counter = &counter;
            handles.push(s.spawn(move || {
                // macOS Utility cell: nudge this worker to the E-cores before it decodes anything.
                #[cfg(target_os = "macos")]
                if matches!(qos, PostureQos::Utility) {
                    apply_utility_qos();
                }
                let mut durs: Vec<f64> = Vec::new();
                loop {
                    let j = counter.fetch_add(1, Ordering::Relaxed);
                    if j >= frames {
                        break;
                    }
                    if let Some(shot) = shots.get(j % n) {
                        let t = Instant::now();
                        if fast_frame_rgba(shot, stop, true).is_ok() {
                            durs.push(t.elapsed().as_secs_f64() * 1000.0);
                        }
                    }
                }
                durs
            }));
        }
        handles.into_iter().map(|h| h.join().unwrap_or_default()).collect()
    });
    let wall = wall_start.elapsed().as_secs_f64().max(0.001);
    let mut all: Vec<f64> = per.into_iter().flatten().collect();
    let decoded = all.len();
    if decoded == 0 {
        return PostureResult {
            width,
            qos,
            fps: 0.0,
            avg_ms: 0.0,
            med_ms: 0.0,
            frames: 0,
            err: Some("no frames decoded".to_string()),
        };
    }
    let (avg, med) = avg_med(&mut all);
    PostureResult { width, qos, fps: decoded as f64 / wall, avg_ms: avg, med_ms: med, frames: decoded, err: None }
}

/// Execute a matrix PLAN over `shots`, decoding each cell at `stop` (the sub-tier DCT stop). Per cell,
/// the frame count is `frames_override` when set, else `max(48, 6×width)` (the §43 pool-scaled rule,
/// so wide pools get enough frames for clean work-stealing). `on_cell` is invoked as EACH cell
/// completes (the orchestration logs a line there — progress visibility). Returns every cell's result.
/// Pure + UI-independent, so a headless unit test drives it with a tiny plan.
pub(crate) fn run_posture_matrix(
    plan: &[PostureCell],
    shots: &[Shot],
    stop: u32,
    frames_override: Option<usize>,
    mut on_cell: impl FnMut(&PostureResult),
) -> Vec<PostureResult> {
    let mut out = Vec::with_capacity(plan.len());
    for cell in plan {
        let frames = frames_override.unwrap_or((crate::browse_limits::BENCH_FRAMES_PER_WORKER * cell.width).max(48));
        let r = run_cell(cell.width, cell.qos, shots, stop, frames);
        on_cell(&r);
        out.push(r);
    }
    out
}

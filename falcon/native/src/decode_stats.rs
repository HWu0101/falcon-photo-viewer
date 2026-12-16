//! What is known about decoding: the per-format decode timings and their log lines, the frame gap and draw
//! histograms, the one-time HEIC probe, the hardware HEIC service ledger and its lines, the fast tier's cost per
//! format (`FastCost`, `fast_cost_view`), and the slow-decode throttle's two predicates (`detail_decode_is_cpu_bound`,
//! `collapse_fast_window`).
use super::*;

// ─────────── v0.8.99: decode instrumentation (H1/H2) + the slow-decode throttle (H4) ───────────
// The HEIC round's measurement problem, stated plainly: the browse lane logs nothing per format,
// the detail tier logs ONE number for decode+expand+colour, and the detail/ROI lines called a HEIC
// "JPG". So a >5 s zoom could be attributed to anything. These are the instruments; none of them
// changes what is decoded, only what is known about it.

/// A one-shot latch: `true` for the FIRST caller of a given flag, `false` for every caller after.
///
/// `swap` rather than load-then-store, so two decode workers reaching a probe in the same instant
/// cannot both win it. Pure over its argument (an owned `AtomicBool` in the test), which is the
/// whole point — the latching RULE is testable without the probe it gates.
pub(crate) fn claim_once(flag: &AtomicBool) -> bool {
    !flag.swap(true, Ordering::Relaxed)
}

/// The first HEIC/HEIF file in a landed scan, if any — the subject of the H1 capability probe.
///
/// Keyed on the PATH's extension, never on `SrcKind::Heic`: since v0.8.99 a codec-less Windows box
/// classifies HEIC as `Unsupported` at scan time (H3b), and those are exactly the machines whose
/// probe line ("codec=missing") is most worth having. Returns `None` for a HEIC-less folder, which
/// is how the probe stays entirely absent from every JPEG session.
pub(crate) fn first_heic_path(shots: &[Shot]) -> Option<PathBuf> {
    shots
        .iter()
        .filter_map(|s| s.jpg.as_ref())
        .find(|p| falcon_decode::is_heic_path(p))
        .cloned()
}

static HEIC_PROBED: AtomicBool = AtomicBool::new(false);

/// v0.8.99 (H1): fire the HEIC codec capability probe AT MOST ONCE per process, and only in a
/// folder that actually holds a HEIC. Called from both scan choke points (the boot scan and
/// apply_scan) — the latch makes the second call free.
///
/// Runs on its OWN throwaway thread and is never joined. Two reasons, both load-bearing: the probe
/// issues `CoInitializeEx(COINIT_MULTITHREADED)` and the boot scan runs on the MAIN thread, where
/// that would poison winit's later STA `OleInitialize` (the RPC_E_CHANGED_MODE trap `wic_heif_probe`
/// documents); and a scan must never wait on a diagnostic. The line therefore lands a beat after
/// "scanned N shots" — read the log, not the order.
///
/// The latch is claimed only AFTER a HEIC is found, so a JPEG folder opened first does not burn it.
pub(crate) fn probe_heic_once(shots: &[Shot]) {
    let Some(path) = first_heic_path(shots) else { return };
    if !claim_once(&HEIC_PROBED) {
        return;
    }
    std::thread::spawn(move || {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("?").to_string();
        log_event(&falcon_decode::heic_probe_line(&falcon_decode::probe_heic_codec(&path), &name));
    });
}

/// How many decodes a (tier, format) bucket collects before it reports. Small enough that a browse
/// through one screenful of a folder already yields a line; large enough that the pool's workers
/// (18 on 20 logical cores) on a JPEG folder cannot turn the log into per-decode spam (which is what
/// the round explicitly must not ship — a per-decode line from every worker IS the 60 Hz retry-storm
/// mistake in another costume).
const DECODE_STATS_EVERY: u64 = 32;
/// The reporting window's sample ring. `DECODE_STATS_EVERY` samples make the median; the cap is a
/// belt on the flush path, where a bucket may report with fewer.
const DECODE_STATS_RING: usize = 64;

/// One (tier, format) bucket of decode timings. `n` is CUMULATIVE for the session; `samples`/`max`
/// cover the CURRENT reporting window only and reset every time the bucket reports — a rolling
/// picture, so one pathological 48 MP frame does not pin `max` for the rest of the session.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct DecodeBucket {
    pub(crate) n: u64,
    samples: Vec<u32>,
    max: u32,
}

impl DecodeBucket {
    /// Record one decode. Returns `true` when this sample completes a reporting window — the caller
    /// then formats the line and calls `take_window`.
    pub(crate) fn record(&mut self, ms: u32) -> bool {
        self.n += 1;
        if self.samples.len() < DECODE_STATS_RING {
            self.samples.push(ms);
        }
        self.max = self.max.max(ms);
        self.n.is_multiple_of(DECODE_STATS_EVERY)
    }
    /// Has anything been recorded since the last report? (The folder-swap flush's gate — an
    /// untouched bucket must not emit a line full of zeroes.)
    pub(crate) fn pending(&self) -> bool {
        !self.samples.is_empty()
    }
    /// The line for the window just closed, and the window reset. `n` survives (cumulative).
    pub(crate) fn take_window(&mut self, tier: &str, fmt: &str) -> String {
        let line = format!(
            "decode-stats {tier} {fmt} n={} med={}ms max={}ms",
            self.n,
            median_ms(&self.samples),
            self.max
        );
        self.samples.clear();
        self.max = 0;
        line
    }
}

/// The median of a decode-time window. The MEDIAN, not the mean, deliberately: the browse lane's
/// cost distribution is bimodal (a cache-warm re-decode next to a cold 48 MP one) and a mean of the
/// two describes neither. Empty → 0 (the flush path can reach it; the line then says so honestly).
pub(crate) fn median_ms(samples: &[u32]) -> u32 {
    if samples.is_empty() {
        return 0;
    }
    let mut v = samples.to_vec();
    v.sort_unstable();
    v[v.len() / 2]
}

/// The process-wide bucket set, keyed `(tier, format-tag)`. A `Mutex` touched once per fast/thumb
/// decode: each of those costs milliseconds, so an uncontended lock is far below the noise floor.
static DECODE_STATS: Mutex<Option<BTreeMap<(&'static str, &'static str), DecodeBucket>>> =
    Mutex::new(None);

/// v0.8.148 (E5): the `decode-stats` bucket key for one decode — the format, and on HEIC the ROUTE
/// that produced it.
///
/// Every non-HEIC row is BYTE-IDENTICAL to v0.8.147 (`kind_tag` unchanged, no suffix), which is the
/// byte-pin: a JPEG folder's log cannot move. HEIC splits into two buckets because they are two
/// different measurements of two different engines, and averaging them would produce a median that
/// describes neither — which matters precisely because a per-file decline to WIC is DESIGNED
/// behaviour on this lane, so a real folder can genuinely produce both rows at once and a reader has
/// to be able to see that it did.
///
/// The tags are `&'static str` because the bucket map is keyed on one; there are exactly two HEIC
/// values and they are written out rather than formatted, so the key set stays bounded by
/// construction.
///
/// v0.8.149 (F3) — IT IS TIER-AWARE NOW, BECAUSE THE THUMB TIER HAS NO SECOND BUCKET.
///
/// v0.8.148 keyed on `(kind, route)` alone, and three separate sentences in that round then claimed
/// the thumb row was unchanged: the comment at the thumb worker's `note_decode` call, TESTING.md
/// §8g ("`decode-stats thumb HEIC` keeps its v0.8.147 key with no suffix"), and the commit body
/// ("`decode-stats thumb HEIC` keeps its unsuffixed key"). All three were FALSE. `hw_heic_lane_applies`
/// refuses `Lane::Thumb`, so every thumb HEIC decode carries `DecodeRoute::Cpu`, and `(Heic, Cpu)`
/// rendered `HEIC/wic` — so the shipped binary printed `decode-stats thumb HEIC/wic` and the
/// v0.8.147 key the round promised to hold was gone. A byte-pin nobody checked is not a byte-pin.
///
/// The split exists to separate TWO MEASUREMENTS OF TWO ENGINES. On the fast tier both engines can
/// really run, sometimes in the same folder, so the suffix earns its place. On the thumb tier only
/// one can, so the suffix is not a distinction — it is noise on a row whose whole value is that it
/// is comparable across every version of this app.
///
/// AND THE SUFFIX IS THE TRIPWIRE. `(Heic, Hardware)` still renders `HEIC/hw` on EVERY tier
/// including thumb, deliberately: that combination is unreachable while the tier policy holds, so a
/// `decode-stats thumb HEIC/hw` line in a field log is not a cosmetic surprise — it is the report
/// that the S1 embedded-preview door has been bypassed and a 256 px tile is costing an HEVC frame.
/// A tag function that folded thumb to `HEIC` unconditionally would have hidden exactly that.
///
/// v0.8.172 (B-Y12) — AND THE ONE-DECODE ARM GETS ITS OWN KEY, FOR THE REASON THE SPLIT ALREADY HAD.
///
/// A routed fast-tier ask decodes at the FULL-RES tier's target (2560 on the laptop) instead of at
/// the scrub want (2176). Same file, same tile grid, same engine — a bigger finish. Folded into
/// `HEIC/hw` it moves a median that a campaign reads as "what a scrub-tier hardware decode costs on
/// this box", and it moves it by an amount that depends on how many shots happened to route, which is
/// a property of the FOLDER rather than of the decoder. That is the same failure the `hw`/`wic` split
/// exists to prevent — "a median that describes neither" — so it takes the same remedy. `tier` stays
/// `"fast"`, deliberately: the sample is a fast-tier decode and must keep feeding the service ledger
/// and the per-format cost class, both of which gate on that string.
pub(crate) fn decode_stats_tag(
    tier: &'static str,
    kind: SrcKind,
    route: DecodeRoute,
    one_decode: bool,
) -> &'static str {
    match (kind, route) {
        (SrcKind::Heic, DecodeRoute::Hardware) if one_decode => "HEIC/hw-1dec",
        (SrcKind::Heic, DecodeRoute::Hardware) => "HEIC/hw",
        // The tier that is never routed keeps the v0.8.147 key. See the tripwire note above: this
        // arm is reached by `Cpu` ONLY, so it cannot hide a policy breach.
        (SrcKind::Heic, DecodeRoute::Cpu) if tier == "thumb" => falcon_decode::kind_tag(kind),
        (SrcKind::Heic, DecodeRoute::Cpu) => "HEIC/wic",
        _ => falcon_decode::kind_tag(kind),
    }
}

/// v0.8.99 (H2a): record one browse-lane decode. `tier` is `"fast"` or `"thumb"`.
///
/// v0.8.112 (R1c): `costly_regime` annotates the sample with the load it was measured under, so a
/// relax decision can discard the saturated ones. FAST tier only — the thumb tier passes 0 and it
/// is never read (the classifier ignores that tier entirely, below).
///
/// v0.8.114 (V3): it is the MAXIMUM costly concurrency the decode SAW, not the count at its start
/// — see [`costly_regime_max`] for why the start-only form annotated half of every saturated capful
/// as "unloaded".
///
/// v0.8.172 (B-Y12): `one_decode` says this sample is the one-decode arm's enlarged ask, so it lands
/// in its own bucket rather than shifting the scrub-tier median (see [`decode_stats_tag`]). It does
/// NOT change either gate below: the route still feeds the folder's service ledger and the timing
/// still feeds the per-format cost class, because the decode really happened and really cost this.
pub(crate) fn note_decode(
    tier: &'static str,
    kind: SrcKind,
    route: DecodeRoute,
    ms: u32,
    costly_regime: u32,
    one_decode: bool,
    // v0.8.196 fix tail (skeptic A, O4): the folder generation this decode was POPPED under. Read by
    // the latency fold ONLY — the `decode-stats` bucket and the cost classifier are cumulative
    // session statistics and deliberately keep counting across a swap.
    gen_at_pop: u64,
) {
    // v0.8.149 (F1): the ROUTE feeds the service ledger BEFORE the timing feeds the cost window, so
    // a promotion's fast-cost invalidation happens before this very sample is folded and the sample
    // is judged under the prior it was actually decoded under. The thumb tier is excluded for the
    // same reason it is excluded below AND a stronger one: it is never offered to the lane, so its
    // route is a constant and counting it would be counting the tier policy, not the service.
    if tier == "fast" {
        note_hw_heic_route(kind, route);
    }
    // v0.8.111: the FAST tier's timings also feed the pool posture's per-format cost class, so the
    // window narrowing and the `decode-stats` line are answers about the same decodes. The thumb
    // tier is deliberately excluded: its HEIC frames come through S1's embedded-preview door and
    // cost nothing like the scrub tier's, so they would describe the wrong lane.
    if tier == "fast" {
        note_fast_cost(kind, ms, costly_regime);
        // v0.8.196 (WAVE 2, §A): …and the efficiency posture's per-decode LATENCY estimate, folded
        // from the same sample for the same reason — the posture and the log must be answers about
        // the same decodes. v0.8.196 fix tail: per FORMAT and under the generation the decode was
        // POPPED with, so a mixed folder's blend and a swap's stragglers can no longer set a ceiling.
        note_fast_latency(kind, ms, gen_at_pop);
    }
    let mut g = DECODE_STATS.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(BTreeMap::new);
    let fmt = decode_stats_tag(tier, kind, route, one_decode);
    let b = map.entry((tier, fmt)).or_default();
    let line = b.record(ms).then(|| b.take_window(tier, fmt));
    drop(g); // never log under the stats lock — log_event takes its own
    if let Some(l) = line {
        log_event(&l);
    }
}

// ── v0.8.157 (§1): THE PRESENT-TO-PRESENT FRAME TIMER — `FALCON_FRAME_PROF=1` ───────────────────
//
// WHAT WAS MISSING, AND WHY TWO INVESTIGATIONS STOPPED AT THE SAME WALL. v0.8.150 (J2) shipped
// `frames=`, which COUNTS the frames Slint drew in a window. It cannot say how long one took. The
// tick has `worst_tick=`/`worst_step=`, and those bracket the tick callback ONLY — Slint's render,
// submit and present all happen outside it, which is why the 2026-08-06 scroll-jank investigation
// could measure an event loop running 111 ms late in a window whose `worst_tick` read 2 ms and could
// not attribute it. "The tick was fast, the timer was late" is the shape of that bug and NOTHING in
// the app could see the other side of it. This completes the 2026-08-05 round's FIX S3, of which J2
// shipped the counter half.
//
// WHAT IT MEASURES. The GAP between two presented pictures of the main window — the literal definition of a
// late or dropped frame, taken from the present's own completion time (the frame trace, through
// `late_frames::presented`; with Diagnostic logging off the trace does not run and the gap is taken between
// the ends of two pictures' drawing, `late_frames::render_end`) — and, beside it, the BeforeRendering→AfterRendering span, which is the
// app-visible cost of producing one frame. A window in which the gaps are long
// but the draws are short is a starved renderer; one in which both are long is an expensive frame.
// No other instrument in this codebase separates those two.
//
// READ IT HONESTLY (the same caveat `frames=` carries). Slint renders ON DEMAND. A genuinely idle
// app draws almost nothing, so its gaps are IDLENESS, not jank, and `n=` is on the line precisely so
// a reader can tell a 3-sample window from a 90-sample one. The number that means something is the
// gap distribution DURING an animation — a Settings-sheet scroll, a pill glide, a browse.
//
// COST WHEN UNSET: one relaxed atomic load and a branch for each fold. The armed check is a
// `OnceLock<bool>` behind [`frame_prof_armed`], read once per process like every other posture lever
// here. (The notifier's two clock reads per picture are the recorder's for late pictures,
// `late_frames.rs`, and are taken either way.)
//
// WHY ATOMICS AND NOT A `Cell`. The notifier and `step_perf_log` both run on the UI thread today, so
// a `Cell` would be sound — but the aggregate would then have to be threaded through the notifier's
// capture list and the tick's argument list, and a future backend that calls the notifier from a
// render thread would make it UB rather than merely wrong. Relaxed atomics in a static cost the same
// on this hot path (a fetch_add per frame) and cannot be mis-wired.

/// Armed by `FALCON_FRAME_PROF=1`. Read once per process — a profiler that could switch on mid-run
/// would produce a window whose denominator is not the window.
pub(crate) fn frame_prof_armed() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| frame_prof_from_env(std::env::var("FALCON_FRAME_PROF").ok().as_deref()))
}

/// The lever's PARSE, split out so it is testable without poisoning the `OnceLock` for every other
/// test in the binary (the `classic_posture_from_env` precedent). Exactly `"1"` arms it.
#[inline]
pub(crate) fn frame_prof_from_env(v: Option<&str>) -> bool {
    v == Some("1")
}

/// v0.8.160 (Y4) — **THE IDLE CUT: A PAUSE IS NOT A LATE FRAME.**
///
/// The app does not render continuously. An animation ends, the adaptive tick stands down, nobody
/// touches the mouse — and the next `BeforeRendering` arrives hundreds of milliseconds later. That
/// gap is not a dropped frame; it is the renderer having nothing to do, which is the posture round's
/// whole point. The late count took every one of them, and the 2026-08-06 measurement pass had to
/// HAND-EXCLUDE them before the number meant anything — an instrument whose reader must correct it
/// is not yet an instrument.
///
/// 250 ms is a deliberate order of magnitude above the worst gap a rendering app produces while it
/// is actually rendering (fifteen missed vsyncs at 62.5 Hz), so nothing a jank hunt cares about can
/// land above it. Samples at or above it are counted as `idle=` and enter NEITHER the late counter
/// NOR the gap histogram — a 500 ms pause in the p95 makes the percentile describe the pause rather
/// than the frames. `max=` still sees everything, so a genuinely enormous stall is never hidden:
/// it simply appears as `max=` plus an `idle=` tick rather than as a silent p95 spike.
pub(crate) const FRAME_IDLE_MS: u64 = 250;

/// 1 ms buckets. Index `i` holds gaps in `[i, i+1)` ms; the last bucket is everything at or above
/// `FRAME_HIST_BUCKETS - 1` ms and is reported as `>=` when a percentile lands in it. 128 ms of
/// resolution covers eight missed vsyncs, and `max` is tracked exactly beside it so the tail is
/// never lost to the overflow bucket.
const FRAME_HIST_BUCKETS: usize = 128;

/// The two distributions, as flat histograms + exact max + exact count. All Relaxed: every write is
/// an independent counter and the only reader is the drain, which tolerates a sample landing between
/// two of its loads (it would appear in the next window instead).
static FRAME_GAP_HIST: [AtomicU32; FRAME_HIST_BUCKETS] =
    [const { AtomicU32::new(0) }; FRAME_HIST_BUCKETS];
static FRAME_DRAW_HIST: [AtomicU32; FRAME_HIST_BUCKETS] =
    [const { AtomicU32::new(0) }; FRAME_HIST_BUCKETS];
static FRAME_GAP_MAX: AtomicU64 = AtomicU64::new(0);
static FRAME_DRAW_MAX: AtomicU64 = AtomicU64::new(0);
static FRAME_LATE: AtomicU32 = AtomicU32::new(0);
/// The late threshold (µs) the window's last gap was judged by, for the line's `late>…ms=` label.
static FRAME_LATE_US: AtomicU64 = AtomicU64::new(0);
/// v0.8.160 (Y4): gaps at or above [`FRAME_IDLE_MS`] — counted, never folded into the distribution.
static FRAME_IDLE: AtomicU32 = AtomicU32::new(0);

// ── v0.8.167: THE ARRIVAL SPLIT — which of these gaps was a PHOTO ARRIVING? ─────────────────────
//
// WHY IT EXISTS. Every publish investigation since 08-06 has run aground on the same ambiguity: a
// `gap p95` of 60 ms is a distribution over frames of very different kinds, and the one the user
// experiences as jank — the frame that first shows a new photograph, which must SAMPLE the texture
// that was just uploaded — is a handful of samples inside thousands of ordinary animation frames.
// WAVE 2 band-sliced the publish on the strength of a correlation between publish duration and
// gap p95, and the audit's verdict was that the arrival frame's data dependency made the split
// unmovable — a fact this instrument would have shown directly, in one line, before the code was
// written. So it is the permanent answer: `arr` is the distribution of the gaps that CONTAIN an
// arrival, beside `gap`, which is all of them.
//
// HOW A GAP IS TAGGED. `step_display` sets the flag in the same statement block that assigns the
// new `slint::Image` to the photo property; the NEXT `BeforeRendering` gap — the interval that ends
// at the frame which draws that image — takes it and clears it. One flag, consumed once: two
// assignments between two frames tag one gap, which is honest (that frame did carry an arrival)
// rather than double-counting.
//
// WHICH ASSIGNMENTS COUNT (v0.8.168, F2). Exactly one: the MAIN VIEWER presenting the shot's own
// decoded frame (`had_main`). The same block also presents the 256 px thumb STAND-IN and the
// failed-shot PLACEHOLDER, and v0.8.167 tagged those too — a defect in the one direction that
// matters, because a stand-in present happens on nearly every cold navigation, carries no publish
// inside its gap, and therefore pulled `arr`'s percentile DOWN toward "the arrivals are fine".
// Deliberately NOT tagged either: COMPARE mode's two halves (`set_photo_a` / `set_photo_b`) and the
// animated-GIF player's per-frame `set_photo`. Both are real texture assignments, but neither is
// the single-viewer publish this instrument was built to characterise, and a GIF assigns on nearly
// every frame — folding it in would make `arr` a measurement of GIF playback. **`arr` is
// main-viewer-only**, and a reader comparing `arr n=` against `frames=` should expect it to be a
// small number.
//
// ZERO-COST WHEN UNARMED: `note_frame_arrival` returns on the same `frame_prof_armed()` load the
// notifier already pays, and nothing else on the display path is touched.
static FRAME_ARR_PENDING: AtomicBool = AtomicBool::new(false);
static FRAME_ARR_HIST: [AtomicU32; FRAME_HIST_BUCKETS] =
    [const { AtomicU32::new(0) }; FRAME_HIST_BUCKETS];
static FRAME_ARR_MAX: AtomicU64 = AtomicU64::new(0);

/// v0.8.167: the tick assigned a new photo image — tag the next drawn frame's gap as an ARRIVAL.
///
/// Called from `step_display`'s present block, under its `had_main` arm — the one place the app
/// hands Slint a shot's own decoded frame. v0.8.168 (F2): under `had_main` specifically, because
/// that block's other two arms hand over a 256 px stand-in and an empty placeholder, and tagging
/// those diluted the distribution downward. See the module block above for the full list of
/// assignments that deliberately do not tag.
///
/// Idempotent within a frame (a second call before the next `BeforeRendering` re-sets an
/// already-set flag), and silent — no clock is read here.
pub(crate) fn note_frame_arrival() {
    if !frame_prof_armed() {
        return;
    }
    FRAME_ARR_PENDING.store(true, Ordering::Relaxed);
}

/// Fold one present-to-present gap (µs). Called by `late_frames::presented`, never with the profiler
/// unarmed. `late_us` is the late threshold in force: one and a half refresh periods of the screen the
/// window is on (`late_frames::late_threshold_us`), so one dropped picture counts at 120 Hz as at 60.
///
/// v0.8.160 (Y4): an IDLE gap takes the `idle=` counter and nothing else — see [`FRAME_IDLE_MS`].
/// `max=` is still updated from every sample, so the exact tail survives the cut.
/// Whether the late limit of the frame profile's open window (`before`, 0 = none yet) differs from this gap's.
pub(crate) fn frame_limit_changed(before: u64, now: u64) -> bool {
    before != 0 && before != now
}

pub(crate) fn note_frame_gap(us: u64, late_us: u64) {
    // One window's `late>` count is judged by one limit: when the screen's rate changes, the gaps counted so far are
    // written under their own limit and a new window starts with this gap.
    if frame_limit_changed(FRAME_LATE_US.load(Ordering::Relaxed), late_us) {
        if let Some(line) = frame_prof_report() {
            crate::log_event(&line);
        }
    }
    FRAME_GAP_MAX.fetch_max(us, Ordering::Relaxed);
    FRAME_LATE_US.store(late_us, Ordering::Relaxed);
    let (bucket, late, idle) = classify_frame_gap(us, late_us);
    // v0.8.167: …and whether this gap ended at a frame that showed a NEW PHOTO. Taken with `swap`
    // so one assignment tags exactly one gap. An ARRIVAL gap is folded into BOTH distributions:
    // `gap` stays the honest all-frames distribution every previous campaign compared against, and
    // `arr` is the subset — a reader wants "the tail is/is not the arrivals", which needs the two
    // to share a denominator's worth of meaning.
    let arrival = FRAME_ARR_PENDING.swap(false, Ordering::Relaxed);
    if arrival {
        FRAME_ARR_MAX.fetch_max(us, Ordering::Relaxed);
    }
    if let Some(b) = bucket {
        FRAME_GAP_HIST[b].fetch_add(1, Ordering::Relaxed);
        if arrival {
            FRAME_ARR_HIST[b].fetch_add(1, Ordering::Relaxed);
        }
    }
    if late {
        FRAME_LATE.fetch_add(1, Ordering::Relaxed);
    }
    if idle {
        FRAME_IDLE.fetch_add(1, Ordering::Relaxed);
    }
}

/// v0.8.160 (Y4): where one gap of `us` µs goes — `(histogram bucket, counts as late, counts as idle)`.
/// Late is a gap LONGER than `late_us`. Pure, so the two thresholds that decide whether `frameprof:` is
/// honest about idleness are falsifiable without the process-wide statics.
#[inline]
fn classify_frame_gap(us: u64, late_us: u64) -> (Option<usize>, bool, bool) {
    let ms = us / 1000;
    if ms >= FRAME_IDLE_MS {
        return (None, false, true);
    }
    (Some((ms as usize).min(FRAME_HIST_BUCKETS - 1)), us > late_us, false)
}

/// Fold one BeforeRendering→AfterRendering span (µs) — the app-visible cost of drawing one frame.
pub(crate) fn note_frame_draw(us: u64) {
    let ms = us / 1000;
    FRAME_DRAW_HIST[(ms as usize).min(FRAME_HIST_BUCKETS - 1)].fetch_add(1, Ordering::Relaxed);
    FRAME_DRAW_MAX.fetch_max(us, Ordering::Relaxed);
}

/// The percentile read of a 1 ms histogram: the LOWEST bucket at or below which `frac` of the
/// samples fall. Bucket lower edges, so an answer reads low by < 1 ms — deliberate, because a frame
/// timer that rounded up would print 17 for a clean 16 ms vsync cadence and invent a problem.
///
/// Pure, so the arithmetic that every `frameprof:` number rests on is falsifiable without a GPU, a
/// window, or the process-wide statics.
///
/// The rank is rounded up (`.ceil()`), not truncated. The two only separate when `n × frac` is
/// fractional — n = 3 is the smallest such case, where ceil ranks 2 (the true median) and truncate
/// ranks 1 (the minimum).
pub(crate) fn hist_percentile(counts: &[u32], frac: f64) -> usize {
    let n: u64 = counts.iter().map(|&c| u64::from(c)).sum();
    if n == 0 {
        return 0;
    }
    let want = ((n as f64) * frac).ceil().max(1.0) as u64;
    let mut seen = 0u64;
    for (i, &c) in counts.iter().enumerate() {
        seen += u64::from(c);
        if seen >= want {
            return i;
        }
    }
    counts.len().saturating_sub(1)
}

/// Drain one histogram into `(n, p50, p95)` in whole ms, zeroing it.
fn drain_hist(h: &[AtomicU32; FRAME_HIST_BUCKETS]) -> (u32, usize, usize) {
    let counts: Vec<u32> = h.iter().map(|b| b.swap(0, Ordering::Relaxed)).collect();
    let n: u32 = counts.iter().sum();
    if n == 0 {
        return (0, 0, 0);
    }
    (n, hist_percentile(&counts, 0.50), hist_percentile(&counts, 0.95))
}

/// v0.8.157 (§1): the window's `frameprof:` line, or `None` when the lever is off or nothing was
/// drawn. Emitted from [`crate::window_render::step_perf_log`] on the same ~1.5 s cadence as `perf:`, so the
/// two lines describe the same window and a measurement pass can zip them.
///
/// Zeroes the aggregate on the way out — the line is per WINDOW, exactly like `frames=`/`up=`.
pub(crate) fn frame_prof_report() -> Option<String> {
    if !frame_prof_armed() {
        return None;
    }
    let (n, gap_p50, gap_p95) = drain_hist(&FRAME_GAP_HIST);
    let (dn, draw_p50, draw_p95) = drain_hist(&FRAME_DRAW_HIST);
    let (an, _arr_p50, arr_p95) = drain_hist(&FRAME_ARR_HIST);
    let gap_max = FRAME_GAP_MAX.swap(0, Ordering::Relaxed);
    let draw_max = FRAME_DRAW_MAX.swap(0, Ordering::Relaxed);
    let arr_max = FRAME_ARR_MAX.swap(0, Ordering::Relaxed);
    let late = FRAME_LATE.swap(0, Ordering::Relaxed);
    let idle = FRAME_IDLE.swap(0, Ordering::Relaxed);
    frame_prof_line(
        (n, gap_p50, gap_p95),
        gap_max,
        (late, FRAME_LATE_US.load(Ordering::Relaxed)),
        idle,
        (dn, draw_p50, draw_p95),
        draw_max,
        (an, arr_p95, arr_max),
    )
}

/// v0.8.160 (Y10): the line itself, as a pure function of the drained aggregate — so the SILENCE
/// rule and the overflow marker are testable without arming the lever's `OnceLock`.
fn frame_prof_line(
    gap: (u32, usize, usize),
    gap_max: u64,
    // How many gaps were late, and the threshold (µs) they were judged by.
    (late, late_us): (u32, u64),
    idle: u32,
    draw: (u32, usize, usize),
    draw_max: u64,
    // v0.8.167: (n, p95 bucket, exact max µs) for the ARRIVAL subset — the gaps that ended at a
    // frame which showed a new photo. Printed only when the window contained one, so a window of
    // pure animation reads exactly as it did before this field existed.
    arr: (u32, usize, u64),
) -> Option<String> {
    let ((n, gap_p50, gap_p95), (dn, draw_p50, draw_p95)) = (gap, draw);
    if n == 0 && dn == 0 && idle == 0 {
        return None; // nothing was drawn this window — say nothing rather than print zeros
    }
    // `+` marks a percentile that landed in the overflow bucket: "127+ms" reads "at least 127", and
    // `max=` beside it is exact, so the tail is never lost to the histogram's ceiling.
    let edge = |b: usize| if b >= FRAME_HIST_BUCKETS - 1 { "+" } else { "" };
    let (an, arr_p95, arr_max) = arr;
    let arrivals = if an == 0 {
        String::new()
    } else {
        format!(
            "; arr p95={}{}ms max={:.1}ms n={}",
            arr_p95,
            edge(arr_p95),
            arr_max as f64 / 1000.0,
            an
        )
    };
    Some(format!(
        "frameprof: gap p50={}{}ms p95={}{}ms max={:.1}ms late>{:.1}ms={} idle>={}ms={} n={}; \
         draw p50={}{}ms p95={}{}ms max={:.1}ms n={}{}",
        gap_p50, edge(gap_p50), gap_p95, edge(gap_p95),
        gap_max as f64 / 1000.0, late_us as f64 / 1000.0, late, FRAME_IDLE_MS, idle, n,
        draw_p50, edge(draw_p50), draw_p95, edge(draw_p95),
        draw_max as f64 / 1000.0, dn,
        arrivals,
    ))
}

/// v0.8.99 (H2a): report every bucket with an unreported window and reset them. Called on a folder
/// swap AND on the tick's existing ~1.5 s `perf:` cadence, so a folder's browse-lane cost is
/// summarised even when it never reaches a full 32-decode window — the 5-shot HEIC testkit and
/// every boot-verify (which never swaps folders) are exactly that case.
///
/// Gated on a non-empty window per bucket, so an idle session emits nothing: the worst case is one
/// line per ACTIVE bucket per 1.5 s, which is a report, not the per-decode spam this round forbids.
pub(crate) fn flush_decode_stats() {
    crate::preview_timing::flush_workers();
    let lines: Vec<String> = {
        let mut g = DECODE_STATS.lock().unwrap_or_else(|e| e.into_inner());
        match g.as_mut() {
            None => Vec::new(),
            Some(map) => map
                .iter_mut()
                .filter(|(_, b)| b.pending())
                .map(|((tier, fmt), b)| b.take_window(tier, fmt))
                .collect(),
        }
    };
    for l in lines {
        log_event(&l);
    }
    // v0.8.149 (F9/B7): …and the hardware lane's SERVED/DECLINED split, on the same cadence and
    // next to the medians it explains. The E5 decline note is once per REASON per session, so a log
    // could say "this file declined the hardware lane (container)" and leave a reader unable to tell
    // one odd file from a folder the lane will not touch — which is exactly the difference F1's
    // posture turns on. Emitted only when a count has MOVED since the last flush, so an idle session
    // and a pure-JPEG folder stay silent.
    if let Some(l) = hw_service_report() {
        log_event(&l);
    }
    // v0.8.149 (F9/A10): the session pool's create/retire counters, for the same reason — a mixed
    // folder that churns geometries pays a `CreateVideoDecoder` per swap and nothing said so.
    if let Some(l) = crate::hwheic::session_churn_report() {
        log_event(&l);
    }
    // v0.8.101 (S1/S2): the decode lanes' ONCE-PER-SESSION notes ride the same cadence. falcon-decode
    // has no logger (it is a library the spikes link too), so it parks a line and this drains it —
    // which is also why "the S1 preview lane declined on this machine" is a fact in falcon.log and
    // not something a reader has to infer from timings.
    for l in falcon_decode::drain_decode_notes() {
        log_event(&l);
    }
}

/// v0.8.149 (F9/B7): the hardware lane's per-folder service split, or `None` when nothing has
/// changed since the last report. Bounded by construction — one line per ~1.5 s flush, and only
/// while HEIC decodes are actually landing.
fn hw_service_report() -> Option<String> {
    static LAST: Mutex<(u32, u32)> = Mutex::new((0, 0));
    let (state, served, declined) = {
        let g = HW_SERVICE.lock().unwrap_or_else(|e| e.into_inner());
        let l = g.as_ref()?;
        (l.state, l.served, l.declined)
    };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last == (served, declined) {
        return None;
    }
    *last = (served, declined);
    let posture = match state {
        HwService::Serving => "prior CHEAP (the lane is serving this folder)",
        HwService::Unproven => "prior COSTLY (unproven — the lane has not served this folder yet)",
        HwService::Declining => "prior COSTLY (latched — declines dominate this folder)",
    };
    Some(format!("heic lane: served {served}, declined {declined} this folder — {posture}"))
}

/// v0.8.99 (H4): is the detail tier's in-flight decode a NON-ACCELERATED, CPU-bound full decode —
/// the kind that has to compete with the whole fast pool for cores?
///
/// Decided from the same three facts the worker's own "decode start" line prints, and decided
/// BEFORE the decode (the collapse has to be in force while it runs, not after):
///   * `raw` — a RAW develop is out of scope for v0.8.99 and reads as accelerated. It has its own
///     GPU path, its own cost model, and no HEIC in it; widening the throttle to RAW would change
///     browse behaviour the round has not measured.
///   * `nvjpeg_ready && jpeg_source` — nvJPEG will serve this frame on the hardware unit, costing
///     the CPU pool nothing. THE byte-pin for pure-JPEG folders on this machine: false here, so the
///     predicate is a no-op and the window behaves exactly as it did in v0.8.98.
///   * v0.8.149 (F5) — `heic_hw`: an accelerated-lane HEIC. The SAME argument as the nvJPEG one,
///     one epic later. This decode's HEVC frames come off the GPU's video engine and its grid is
///     assembled as compute; the single detail worker spends the job waiting on a queue, not
///     holding a core. Collapsing the whole pool's prefetch window to protect a decode that is not
///     competing for cores is a pure loss — it is the browse's whole read-ahead, given up for
///     nothing — and E5 measured the decode it protects at 132-148 ms end to end against WIC's
///     651-994 ms, so there is not much left to protect either.
///
/// Everything else — a DECLINED or software HEIC, PNG, TIFF, WebP, GIF, BMP, JXL, and JPEG on a box
/// with no working nvJPEG — is `fast_frame_rgba` on the single detail worker: one thread, full
/// native frame, no shrink-on-load, while 18 pool workers decode the prefetch window around it.
///
/// If nvJPEG is attempted and then FAILS, the job falls back to CPU without re-deciding; that one
/// decode goes unprotected. Accepted: the alternative is re-reading the flag mid-job from the tick,
/// which trades a rare under-protection for a race. `heic_hw` carries the SAME bounded risk in the
/// same direction — ON WINDOWS, where it is bounded by F1: the caller passes
/// [`heic_fast_accelerated`], which is there only true while the lane is actually SERVING this
/// folder, so a single per-file decline costs one uncollapsed window and a folder of them takes
/// the collapse back within four files. ON MACOS that fn is cfg-TRUE with no lane and no service
/// premise, so the F1 bound does NOT exist there and every mac HEIC claims the exemption
/// unmeasured (pre-merge review F1-3, 08-12; behaviour held pending the September measurement).
#[expect(clippy::nonminimal_bool, reason = "the condition is written as the rule reads; the minimised form would regroup or reorder what is evaluated")]
pub(crate) fn detail_decode_is_cpu_bound(
    raw: bool,
    nvjpeg_ready: bool,
    jpeg_source: bool,
    heic_hw: bool,
) -> bool {
    !raw && !(nvjpeg_ready && jpeg_source) && !heic_hw
}

/// v0.8.99 (H4): does the fast prefetch window COLLAPSE to the current shot this tick?
///
/// G7 (v0.3.x) collapsed it while an ROI/zoom source decode was in flight, so the 2–18-thread pool
/// stopped competing for cores with the one decode the user is waiting on. The detail tier — which
/// serves every zoom at or below `detail_cap`, i.e. EVERY iPhone HEIC — had no such protection, and
/// the investigation measured the consequence: a single-threaded HEVC decode on one worker while 22
/// of 24 logical cores ran full HEVC decodes for the prefetch window. `detail_cpu_busy` closes that
/// hole (see `detail_decode_is_cpu_bound` for which decodes qualify).
///
/// `!moving` is unchanged and still governs BOTH sources: a decode left in flight when the user
/// takes off again belongs to a shot they are leaving, and the fast tier must win then. In-flight
/// pool jobs always finish; only new dispatch stops.
pub(crate) fn collapse_fast_window(roi_busy: bool, detail_cpu_busy: bool, moving: bool) -> bool {
    (roi_busy || detail_cpu_busy) && !moving
}

// ── v0.8.111: the HEIC POOL POSTURE ──────────────────────────────────────────────────────────
//
// THE MEASURED PROBLEM (the owner's real iPhone folder, v0.8.106 log, 2026-07-27): opening a big
// 48 MP-heavy HEIC folder took ~10 s to show the dragged-in photo sharp (`full-res #0: 9966ms,
// dec 9780`), zooms ran 4–11 s, and the first thumbnails queued ~15 s behind. The same decodes cost
// ~1.5–2 s uncontended. The cause is not the decoder: at folder open the prefetch window (105
// forward + 35 back) hands all 18 pool workers 8–14 s CPU HEVC decodes of photos the user has not
// looked at yet, and H4's window collapse — which cannot cancel an in-flight decode — arrives after
// the queue is already full.
//
// Three levers, all of them here as pure functions so the tick only EXECUTES the decisions:
//   1. FORMAT-AWARE WINDOW  — a COSTLY format prefetches over a short runway
//      ([`costly_prefetch_window`]) while cheap formats keep the full one. Per SHOT, so a mixed
//      folder narrows exactly the HEICs in it.
//   2. CONCURRENCY CAP      — costly PREFETCH decodes may hold only [`costly_prefetch_cap`] of the
//      pool, so interactive work always finds a free worker. The displayed shot is exempt.
//   3. OPEN PRIMING         — at folder open the window stays collapsed until the displayed shot's
//      detail decode is underway ([`open_prime_holds`]), so THAT decode starts first and H4's
//      collapse then holds it uncontended. Nearby photos (2 November): the window stays collapsed
//      only for HEIC, a RAW develop and the Mac ([`priming_shuts_window`]). Other formats keep it and
//      ration the asks to [`OPEN_LET_THROUGH`] each side instead.
//
// The whole posture reverts with `FALCON_CLASSIC_POSTURE=1` ([`classic_posture`]).
//
// ── v0.8.112: THE SEPARATION OF RUNWAY FROM CAP (the posture audit's load-bearing fix) ─────────
//
// v0.8.111 ran BOTH levers off one predicate — the live, measurement-updated cost class — so a
// single relaxing measurement dropped the runway AND the cap together and handed the pool straight
// back to the v0.8.110 flood. The owner's own folder is the trigger: it mixes 12/24/48 MP HEICs,
// the class is per FORMAT, and a run of small files can close a 16-sample window under
// [`FAST_COST_RELAX_MS`] — so his long jump into a 48 MP region ran UNCAPPED (inflight=16, the
// detail decode he was waiting on 7.4 s).
//
// The rule now, and it is structural rather than tuned:
//
//   * a MEASUREMENT may only widen the RUNWAY ([`FastCostView::costly`] — the live class);
//   * the CAP follows the LANE PRIOR alone ([`FastCostView::costly_by_prior`]) — software HEVC is
//     capped on Windows always, hardware Image I/O is uncapped on macOS always.
//
// So no classification outcome, no feedback loop and no mixed-resolution folder can put more than
// [`costly_prefetch_cap`] speculative HEVC decodes on the box. The relax/probation/regime machinery
// below is then a runway-depth question only — a comfort feature that cannot cost a user seconds.
//
// ── v0.8.114: ANOMALY-2's REAL MECHANISM, and a retraction ─────────────────────────────────────
//
// v0.8.112 closed the epic's headline anomaly — the owner's `perf: … inflight=16 … win=0+0` — with
// "most likely cheap-class (PNG/JPEG) prefetch with the cap holding perfectly". THAT ATTRIBUTION IS
// RETRACTED. It is falsified by the owner's own log: the whole session recorded `decode-stats fast
// PNG n=6 med=32ms`, six cheap decodes at ~30 ms, which cannot supply twelve concurrent anything,
// while eleven fast HEIC decodes completed inside one 1.5 s flush window at `med=7407ms` — which
// requires ~11 of them to have been concurrent. The cap, not the cheap class, was what gave way.
//
// THE ACTUAL MECHANISM is the DISPLAYED-SHOT EXEMPTION COMPOUNDING ACROSS A BROWSE. The exemption
// is correct for one tick and `c` MOVES. v0.8.112 refused to MARK the displayed shot
// (`if i != c && is_capped(i)`), so a decode dispatched while its shot was displayed never entered
// `costly_inflight` at all — the exemption was permanent rather than "while displayed", the
// previous `c`'s decode is never cancelled (the worker stale-checks only at job start), and each
// shot the user stepped through added one unrationed, uncounted multi-second HEVC decode on top of
// the four the cap governed. Reproduced live on the owner's box at v0.8.112: `inflight` climbing
// 7 → 12 → 15 with the enqueue window collapsed to `win=0+0` (so the tick could enqueue at most the
// single index `c`), fast HEIC medians 4849 → 6383 → 6760 ms against the 2620 ms the same folder
// measures drained, and the round's own new instrument printing `costly=4/4` or nothing at all.
// v0.8.114 marks on the LANE alone; the exemption now means what it was designed to mean.
//
// THE OTHER HALF OF THAT REJECTION STANDS, on better evidence than it was argued with: the runway
// relax never fired. It was argued against `decode-stats` medians, which are medians over ALL
// samples, while the relax reads the median of the UNSATURATED ones ([`fast_cost_window_decision`])
// — by construction the smaller statistic, and the audit's own regime data (610–790 ms drained vs
// 2400–3100 ms at four concurrent) puts the gap at several×. The DECISIVE evidence is direct: the
// smallest `decode-stats fast HEIC` median anywhere in the owner's log is 985 ms, four times the
// [`FAST_COST_RELAX_MS`] threshold, and no `pool posture: … runway` transition line appears in the
// log at all. (v0.8.112 also filed the regime annotation at POP, which biased samples toward
// "quiet"; [`costly_regime_max`] fixes that, so the statistic the code reads is now the one the
// argument is about.)

/// v0.8.111: what one source format costs the fast (scrub) tier per frame.
///
/// NOT a statement about CPU-vs-GPU: every fast-tier decode runs on the CPU pool. It is a statement
/// about MAGNITUDE — a 48 MP JPEG fast frame is tens of ms and a 48 MP HEIC frame is seconds, and a
/// 140-frame speculative window is harmless at the first cost and catastrophic at the second.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FastCost {
    /// The window may run its full length — the v0.8.110 posture, unchanged.
    Cheap,
    /// Seconds per frame: short runway + a bounded share of the pool.
    Costly,
}

// ── v0.8.149 (F1): THE SERVICE-AWARE HEIC PRIOR ────────────────────────────────────────────────
//
// THE MEASURED REGRESSION THIS EXISTS FOR (the E6 audit's one RED, finding B1). v0.8.148 set the
// HEIC prior from the boot CAPABILITY probe: `lane_live()` answers "this box HAS a D3D11VA HEVC
// lane", the prior went Cheap for the whole session on that alone, and the costly-format
// protections — the 8+3 runway, the 4-slot cap, the key-hold gate, derive-don't-decode — stood down
// for every HEIC the process would ever open. A folder the lane DECLINES then got the worst of both
// worlds: WIC's seconds-per-frame decode with the flood protections disarmed. That is not a corner
// case. Every single-item (non-grid) HEIC declines — Windows' own camera app, Android, Adobe's
// export — so an ORDINARY folder measured 4.3x worse on the fast median (13.2 s against 1.8-3.0 s)
// and 5.4-8.5x worse on the frame the user was looking at than the SAME BINARY with the lane
// switched off. The lane made the app slower by being present.
//
// THE FIX IS ONE WORD: the prior asks about SERVICE, not capability. "This box has the hardware" is
// not the question the pool posture needs answered; "are THESE photos coming off it" is. So:
//
//   * every folder starts COSTLY — the conservative answer, at the one moment the posture exists
//     for (folder open, when there is no evidence at all);
//   * two hardware-SERVED browse decodes in the folder PROMOTE it to Cheap;
//   * declines dominating DEMOTE it back, for the rest of that folder;
//   * the lane going away (device loss) takes it back to v0.8.147 for the rest of the session.
//
// WHY A ROUTE COUNT IS NOT A MEASUREMENT, and why this may touch the prior at all. R1's
// load-bearing rule is that no TIMING may lift the concurrency cap ([`FastCostView::costly_by_prior`]
// asks the prior alone), because a run of small files can close a fast window and hand the pool
// straight back to the flood. A route count is a different KIND of fact: it does not say "these
// decodes were quick", it says "these decodes did not happen on the CPU at all". The cap exists to
// bound how many CPU HEVC decodes may run at once, and a hardware-served decode is not one. The
// rule is untouched — nothing here reads a millisecond.
//
// WHY IT IS PER FOLDER AND NOT PER FILE. Per file would be ideal and is not available: the posture
// decides the prefetch window for shots that have not been decoded yet, so the only honest evidence
// is what the neighbours did. Per folder is the same grain [`reset_fast_cost`] already uses, and a
// folder is exactly the unit over which "these are phone photos" or "these are Windows exports"
// tends to be true.

/// Hardware-served browse decodes that promote a folder's HEIC prior to Cheap.
///
/// TWO, not one and not eight. One is a coin-flip on a mixed folder; eight would leave a real phone
/// folder browsing under flood posture for its first eight files, which is most of what a user sees
/// of a small album. Two is the smallest number that cannot be produced by a single fluke and it
/// lands, on the measured 100-file flood, inside the first ~2 files.
pub(crate) const HW_SERVICE_PROMOTE: u32 = 2;
/// With NOTHING yet served, this many declines is enough to say so out loud and stop waiting.
pub(crate) const HW_SERVICE_DECLINE_FLOOR: u32 = 4;
/// How many recent attempts the served-FRACTION rule looks at. Short on purpose: the rule has to be
/// able to catch a folder that turns (phone originals first, exports after) within a browse.
pub(crate) const HW_SERVICE_RECENT: u32 = 8;

/// v0.8.149 (F1): what the hardware lane is doing for THIS FOLDER — which is a different question
/// from whether the box has the lane at all ([`crate::hwheic::lane_live`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HwService {
    /// The start state of every folder, and the answer that keeps the flood protections armed. No
    /// hardware-served decode has landed here yet, so the prior is the v0.8.147 one.
    Unproven,
    /// [`HW_SERVICE_PROMOTE`] decodes have come off the video engine in this folder. HEIC's prior is
    /// Cheap and the costly machinery is inert for it — the E5 posture, now earned per folder.
    Serving,
    /// The lane is not serving this folder, said explicitly and LATCHED for the folder. Reached
    /// either from `Unproven` (it never served) or from `Serving` (it stopped). Latched because the
    /// alternative is flapping: a folder that alternates would otherwise re-promote on every second
    /// pair and hand the pool a different posture every few frames — the same reasoning as
    /// `FastCostSlot::relax_spent`, and the same per-folder reset clears it.
    Declining,
}

/// The service ledger's counters for the current folder. Bounded by construction: four integers,
/// no per-file state, nothing that grows with the folder.
struct HwServiceLedger {
    state: HwService,
    /// Hardware-served browse decodes in this folder.
    served: u32,
    /// …and declines (a file that fell soft to WIC for any reason, including a busy pool).
    declined: u32,
    /// The last [`HW_SERVICE_RECENT`] attempts as a bitmask, 1 = served, bit 0 = most recent.
    recent: u32,
    /// How many of those bits are real (saturates at [`HW_SERVICE_RECENT`]).
    recent_len: u32,
}

impl Default for HwServiceLedger {
    fn default() -> Self {
        HwServiceLedger { state: HwService::Unproven, served: 0, declined: 0, recent: 0, recent_len: 0 }
    }
}

static HW_SERVICE: Mutex<Option<HwServiceLedger>> = Mutex::new(None);

/// v0.8.149 (F1): do declines DOMINATE this folder? Pure, so both shapes are pinnable without a GPU.
///
/// Two shapes, because there are two ways a folder can be one the lane will not serve and they
/// arrive on different schedules:
///
///  * `served == 0 && declined >= 4` — the B1 folder. NOTHING has been served, so there is no
///    fraction to take yet, and four consecutive refusals is already a stronger statement than any
///    ratio over eight would be. This is what fires on a Windows/Android/Adobe HEIC folder.
///  * the served fraction of the last [`HW_SERVICE_RECENT`] attempts below 1/4 — the folder that
///    TURNS. A phone album with a tail of exported files promotes early and legitimately, and this
///    is what takes the posture back when the tail arrives.
///
/// `< 1/4` is written as `served * 4 < len` so there is no float and no rounding rule to argue
/// about: at a full window of 8 it means 0 or 1 served.
pub(crate) fn hw_service_declines_dominate(
    served: u32,
    declined: u32,
    recent_served: u32,
    recent_len: u32,
) -> bool {
    (served == 0 && declined >= HW_SERVICE_DECLINE_FLOOR)
        || (recent_len >= HW_SERVICE_RECENT && recent_served * 4 < recent_len)
}

/// v0.8.149 (F1): the whole state machine as a PURE function — `state` in, `state` out, given the
/// folder's counters. The impure wrapper below only owns the mutex, the logging and the fast-cost
/// invalidation, so every transition this lane can make is pinnable in a unit test.
///
/// Promotion is checked before demotion and the two cannot both be true in the same call: a
/// promotion is only ever reached on a SERVE (which cannot be the event that pushes declines over a
/// threshold), and `Declining` is terminal for the folder.
pub(crate) fn hw_service_step(
    state: HwService,
    served: u32,
    declined: u32,
    recent_served: u32,
    recent_len: u32,
) -> HwService {
    match state {
        HwService::Declining => HwService::Declining,
        HwService::Unproven if served >= HW_SERVICE_PROMOTE => HwService::Serving,
        s => {
            if hw_service_declines_dominate(served, declined, recent_served, recent_len) {
                HwService::Declining
            } else {
                s
            }
        }
    }
}

/// Is the hardware lane SERVING the current folder — the fact [`heic_fast_accelerated`] turns on.
pub(crate) fn hw_service_state() -> HwService {
    HW_SERVICE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|l| l.state)
        .unwrap_or(HwService::Unproven)
}

/// v0.8.149 (F1): record ONE browse decode's ROUTE against the current folder's service ledger, and
/// log + invalidate on a transition.
///
/// Called for the two tiers the lane is allowed to serve — the fast pool (through [`note_decode`])
/// and the detail worker — and, on the F2 unwind path, by the session lease's `Drop`. HEIC only:
/// no other format has a hardware lane on this trunk, and a JPEG's route can never be anything but
/// `Cpu`, so folding one in would be counting a constant.
///
/// Gated on [`crate::hwheic::lane_live`]: a box with no lane, `FALCON_HW_HEIC=0`, the kill switch
/// and every non-Windows build record nothing at all, so no log there can carry a sentence about a
/// lane that was never installed.
///
/// v0.8.151 (5.3(b), owner-ruled — R2's F13 option b): it is NOT gated on [`classic_posture`] any
/// more. The early return meant `hw_service_state()` could never leave `Unproven` under the classic
/// revert, so `heic_fast_accelerated()` was false, so `detail_decode_is_cpu_bound` was true, so
/// `collapse_fast_window` shut the whole prefetch window for a detail decode that was in fact
/// running on the GPU's video engine and holding no core. `FALCON_CLASSIC_POSTURE=1` is the lever
/// every posture measurement is compared against; a lever that also imposes a window collapse the
/// hardware lane never pays is not measuring only what it claims to revert. The LEDGER is therefore
/// fed under classic and only the POSTURE reverts — the bits it feeds change nothing else there,
/// because `fast_cost_view` still returns the inert view.
pub(crate) fn note_hw_heic_route(kind: SrcKind, route: DecodeRoute) {
    if kind != SrcKind::Heic || !crate::hwheic::lane_live() {
        return;
    }
    let served = route == DecodeRoute::Hardware;
    let transition = {
        let mut g = HW_SERVICE.lock().unwrap_or_else(|e| e.into_inner());
        let l = g.get_or_insert_with(HwServiceLedger::default);
        if served {
            l.served += 1;
        } else {
            l.declined += 1;
        }
        l.recent = ((l.recent << 1) | u32::from(served)) & ((1 << HW_SERVICE_RECENT) - 1);
        l.recent_len = (l.recent_len + 1).min(HW_SERVICE_RECENT);
        let was = l.state;
        let now = hw_service_step(was, l.served, l.declined, l.recent.count_ones(), l.recent_len);
        l.state = now;
        (was != now).then(|| (now, l.served, l.declined, l.recent.count_ones(), l.recent_len))
    };
    let Some((now, served_n, declined_n, recent_served, recent_len)) = transition else { return };
    // The window that closed under the OLD prior described a different engine. Drop it, exactly as a
    // folder swap does — see `reset_fast_cost_heic`. Never under the service lock.
    reset_fast_cost_heic();
    // v0.8.151 (5.3(b)): the ledger is fed under the classic revert (above) but the posture LINE is
    // not printed there. Nothing is actually reclassified in that mode — `fast_cost_view` returns
    // the inert view — so a `pool posture: HEIC reclassified …` sentence would contradict the
    // classic boot line, and "one posture statement per classic log" is the P6/P8 rule the whole
    // switch exists to keep readable.
    if !classic_posture() {
        log_event(&hw_service_line(now, served_n, declined_n, recent_served, recent_len));
    }
}

// ── v0.8.167: THE PER-FRAME YUV REFUSAL MEMO ────────────────────────────────────────────────────
//
// WHY IT EXISTS. `YuvConvert::convert` gained a device-limit pre-check in v0.8.165 and, with it, an
// `Err` — and both upload call sites answered that `Err` by storing `false` into `yuv_enabled`,
// which is the SESSION's arm for the whole fused YUV path. Every `Err` that call can produce is a
// statement about ONE FRAME (empty dims, dims past `max_texture_dimension_2d`, a plane shorter than
// its dims declare — the four `bail!`s in `convert`, and there is no fifth), so one 20000 px
// panorama in a folder of ordinary JPEGs threw the fused path away for every later frame that would
// have fitted, for the rest of the process. That is the L43 class: a favourable posture left on a
// one-way latch by a condition that was never session-wide.
//
// WHY A MEMO AND NOT SIMPLY "DO NOT LATCH". The refusal happens on the UPLOAD thread and the
// decision to produce a YUV payload happens in the DECODE worker: the upload answers `Failed`, the
// tick clears the in-flight marker, the shot is re-requested, and the worker — reading only
// `yuv_enabled` — hands back the identical planes. Removing the latch without this would replace a
// session-wide degradation with an unbounded re-decode loop on that one file. So the refusal is
// remembered against the FILE instead of against the session, and both producers ask.
//
// The list generation plus slot identifies the source version. The one fused
// uploader handles two different requests. A whole-frame rejection must not
// veto native zoom crops or survive a change of the detail resolution.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(crate) enum YuvRequest { Detail(u64), Zoom }

type YuvRefusals = (u64, std::collections::HashSet<(usize, YuvRequest)>);
static YUV_REFUSED: Mutex<Option<YuvRefusals>> = Mutex::new(None);

/// Remember that the fused convert refused shot `id`'s planes in folder generation `gen`.
pub(crate) fn note_yuv_refused(gen: u64, id: usize, request: YuvRequest) {
    let mut g = YUV_REFUSED.lock().unwrap_or_else(|e| e.into_inner());
    let entry = g.get_or_insert_with(|| (gen, std::collections::HashSet::new()));
    if entry.0 != gen {
        *entry = (gen, std::collections::HashSet::new());
    }
    entry.1.insert((id, request));
}

/// Did it? Asked by the detail worker and the ROI worker before they build a YUV payload, so a
/// refused file takes the RGBA path on the retry instead of re-offering planes this device will
/// refuse again.
pub(crate) fn yuv_refused(gen: u64, id: usize, request: YuvRequest) -> bool {
    let g = YUV_REFUSED.lock().unwrap_or_else(|e| e.into_inner());
    match g.as_ref() {
        Some((g_gen, set)) if *g_gen == gen => set.contains(&(id, request)),
        _ => false,
    }
}

/// The `pool posture:` line for one service transition — pure, so every sentence this state machine
/// can print is pinned by a test rather than read off a lucky log.
///
/// All three carry the `pool posture:` prefix, because that is what a reader greps for when a browse
/// looks quiet, and all three say what the posture IS now rather than only what changed.
pub(crate) fn hw_service_line(
    now: HwService,
    served: u32,
    declined: u32,
    recent_served: u32,
    recent_len: u32,
) -> String {
    match now {
        HwService::Serving => format!(
            "pool posture: HEIC reclassified CHEAP — the hardware lane SERVED {served} of this \
             folder's browse decodes ({declined} declined so far), so the costly-format machinery \
             (narrow prefetch window, the speculative-concurrency cap, the key-hold gate, \
             derive-don't-decode) is INERT for HEIC in THIS FOLDER, exactly as it is on the macOS \
             trunk. It re-arms on the next folder, and here too if the lane starts declining",
        ),
        HwService::Declining if served == 0 => format!(
            "pool posture: HEIC stays COSTLY — the hardware lane declined all {declined} of this \
             folder's HEIC browse decodes and has served none, so this folder browses exactly as \
             v0.8.147 did: narrow runway, capped concurrency, derive-don't-decode. The lane itself \
             is still live and the next folder starts fresh",
        ),
        HwService::Declining => format!(
            "pool posture: HEIC reclassified COSTLY — the hardware lane has stopped serving this \
             folder ({recent_served} of the last {recent_len} attempts served; {served} served and \
             {declined} declined in the folder), so the flood protections are back on for the rest \
             of it. A declined file decodes through WIC, and WIC is precisely what the costly \
             posture exists for",
        ),
        HwService::Unproven => format!(
            "pool posture: HEIC prior is UNPROVEN in this folder ({served} served, {declined} \
             declined) — the costly-format machinery stays armed until the lane serves \
             {HW_SERVICE_PROMOTE}",
        ),
    }
}

/// v0.8.151 (F1) — **THE DE-LATCH, AS ONE CALL.** Invalidate the HEIC fast-cost slot AND return the
/// sentence that promises it, so the invalidation and the promise can never separate again.
///
/// v0.8.149 shipped the promise without the invalidation, and the failure was structural rather
/// than an oversight: [`reset_fast_cost_heic`] is private to this module, and its ONE caller sits
/// inside [`note_hw_heic_route`], whose first line returns unless [`crate::hwheic::lane_live`] — so
/// after a loss the reset was UNREACHABLE for the session, not merely uncalled. Meanwhile the
/// fast-cost slot held `(known=heic, measured=0)` — what sixteen hardware-served decodes leave
/// behind — and [`FastCostView::costly`] reads that pair as "measured cheap", so the tick kept the
/// FULL 105+35 runway on a lane that was now software WIC, while this function's own line said the
/// narrow runway was "armed again for every folder". The first of the four protections it names was
/// the false one.
///
/// The self-heal was worse than the finding claimed: the recovery window is the 4-decode PROBATION
/// one AND it only closes Costly when the WIC median is ≥600 ms, so a folder of mild HEICs never
/// healed at all until the next folder swap.
///
/// Returning the line rather than logging it keeps the caller's ORDER intact: `lane_lost` sets its
/// latch first, so no thread can read a live lane after a reader has been told it is dead.
#[cfg(windows)]
pub(crate) fn hw_lane_lost(reason: &str) -> String {
    // The window that closed under the hardware prior was timing the video engine. It is now
    // evidence about an engine this session will never use again — exactly the case
    // `reset_fast_cost_heic` exists for, reached by a device that went away instead of by a
    // service transition.
    reset_fast_cost_heic();
    hw_lane_lost_line(reason)
}

/// v0.8.149 (F1) — THE DE-LATCH's posture line, and the one sentence the audit specified verbatim.
///
/// Emitted by [`crate::hwheic`] (through [`hw_lane_lost`], which is the only caller that should ever
/// use it outside a test) when the assembly device is lost mid-decode. The lane is dead for the
/// session from that instant, so this is the LAST thing the posture says about hardware HEIC:
/// everything after it is v0.8.147, protections and all.
///
/// v0.8.153 (skeptic A / Y10): this doc block belongs to THIS function. v0.8.151 wrote
/// [`hw_lane_lost`]'s header directly beneath it with no separator, so the whole thing attached to
/// that one and this function shipped undocumented while its documentation described a different
/// call.
#[cfg(windows)]
pub(crate) fn hw_lane_lost_line(reason: &str) -> String {
    format!(
        "pool posture: HEIC reclassified COSTLY (hardware lane lost: {reason}) — the lane is dead \
         for the rest of this session: no further file is offered to it, the prior returns to \
         software HEVC, and the flood protections (narrow runway, capped concurrency, key-hold \
         gate, derive-don't-decode) are armed again for every folder. This is v0.8.147, reached by \
         a device that went away rather than by a switch"
    )
}

/// v0.8.168 (F6) — **THE FULL-RES PUBLISH LINE, AS ONE FUNCTION, SO ITS GRAMMAR CAN BE PINNED.**
///
/// This line is the primary instrument of every publish campaign this project has run: the 08-06
/// measurement pass parsed it 14 times, the readback A/B parses it, and the boot-verify greps it.
/// Its exact shape is therefore load-bearing across releases, and it has already been changed twice
/// — v0.8.166 appended `, B bands` for the renderer-side banding, and v0.8.167's audit reverted
/// that wholesale, restoring cross-campaign comparability. Both moves were deliberate; neither was
/// held by anything except a reviewer's eye.
///
/// So the format lives here. The output
/// is byte-identical to the `format!` it replaces at the `UploadDone::Detail` drain — the whole
/// point is that it stays that way.
///
/// (There WAS a `support::publish_line` at v0.8.166 with a third `bands` argument. It died with the
/// code it described. This one is not that function: it takes what the line actually carries.)
#[must_use]
pub(crate) fn publish_line(id: usize, upload_ms: u128) -> String {
    format!("full-res #{id} published ({upload_ms} ms upload)")
}

/// v0.8.111: is HEIC decoded by HARDWARE on this platform?
///
/// This is the fact the classification turns on, and it is why the posture keys off the DECODE LANE
/// rather than the file extension: the same `.HEIC` file is seconds of software HEVC through the
/// Windows Store codec and a hardware-accelerated Image I/O decode on an Apple Silicon Mac. H4 already
/// counts the Mac's decode as accelerated (`macos-prototype` passes `SrcKind::Heic` as an
/// accel-served kind to [`detail_decode_is_cpu_bound`]); this keeps the fast tier's answer identical,
/// so the merge onto that trunk does not narrow a Mac browse that was never contended.
///
/// v0.8.148 (E5) — IT IS NO LONGER A `const fn`, AND THAT IS THE WHOLE RECLASSIFICATION FALLOUT.
///
/// The plan's E5 charter names it outright: "the measurement-based lane classifier will re-time HEIC
/// as cheap on capable HW — verify the posture machinery degrades gracefully to its JPEG-like posture
/// rather than fighting". The mechanism it would have fought with is precise and worth naming,
/// because it is not the runway. The RUNWAY can already be relaxed by a measurement — a fast HEIC
/// folder measures well under [`FAST_COST_RELAX_MS`] and [`fast_cost_step`] widens it. The CAP
/// cannot: [`FastCostView::costly_by_prior`] asks the PRIOR alone, deliberately, and "no measurement
/// can lift the cap" is the load-bearing R1 fix that stopped a mixed folder flooding the pool. So a
/// hardware lane left to the measurement path alone would have run at four concurrent decodes for
/// ever, on a lane whose whole point is that it is no longer expensive — and [`detail_tier_gated`]'s
/// `costly_c` and [`derive_c_fast_frame`]'s `capped`, which read the same prior, would have kept a
/// key-hold on the derive posture built for seconds-per-frame HEVC.
///
/// The graceful degradation is therefore to correct the PRIOR, which is exactly what this function
/// is: the prior is a statement about the decoder on this platform, and on a box with the D3D11VA
/// lane live that statement has genuinely changed. Everything downstream then reaches the Mac trunk's
/// existing shape — the one the plan's FIELD EVIDENCE section already records working ("no format
/// classifies costly") — with no new arm anywhere and no constant retuned.
///
/// v0.8.149 (F1) — IT IS NO LONGER A ONE-WAY LATCH, AND THAT WAS THE BUG.
///
/// v0.8.148 read [`crate::hwheic::lane_live`] alone and called that a corrected prior. It is not a
/// prior about the decoder, it is a prior about the BOX: "there is a D3D11VA HEVC lane here" says
/// nothing about whether the photos in front of the user can use it, and the E6 audit measured what
/// that costs on a folder the lane declines — WIC's cost with none of WIC's protections, 4.3x worse
/// on the fast median than the same binary with the lane switched off. The lane made the app slower
/// by existing.
///
/// So the prior now needs BOTH halves and the second one is per folder:
///
///   * the lane exists and is alive ([`crate::hwheic::lane_live`], false before the boot probe and
///     false forever after a device loss — see [`hw_lane_lost_line`]); AND
///   * the lane is SERVING this folder ([`HwService::Serving`], earned by
///     [`HW_SERVICE_PROMOTE`] hardware-served browse decodes and lost again when declines dominate).
///
/// Every folder therefore OPENS conservative — which is the moment the whole posture exists for —
/// and the transition it can make is still logged, still per folder, and now reversible in the safe
/// direction as well. macOS is unchanged and unconditional: Image I/O has no per-file decline, so
/// there is no service question to ask there.
pub(crate) fn heic_fast_accelerated() -> bool {
    cfg!(target_os = "macos")
        || (crate::hwheic::lane_live() && hw_service_state() == HwService::Serving)
}

/// v0.8.111: a format's STATIC cost class — what the posture assumes before a single frame of this
/// folder has been decoded. It has to exist: the flood happens at folder open, when there is no
/// measurement to consult yet.
///
/// Only a software-decoded HEIC is Costly. Everything else — JPEG, PNG, TIFF, WebP, JXL, BMP, GIF —
/// is Cheap, which is what byte-pins every non-HEIC browse to v0.8.110 (see [`fast_cost_step`]: a
/// measurement can never move a Cheap prior).
pub(crate) fn fast_cost_prior(kind: SrcKind, heic_accelerated: bool) -> FastCost {
    match kind {
        SrcKind::Heic if !heic_accelerated => FastCost::Costly,
        _ => FastCost::Cheap,
    }
}

// ── the live cost classification (process-wide, snapshot-per-tick) ───────────────────────────

/// One bit per `SrcKind`, so the whole classification is two relaxed atomic loads per tick instead
/// of a map lookup per window index. `Unsupported` gets a slot too — it is never prefetched, but a
/// hole in the numbering would be a trap for the next format added.
pub(super) fn cost_slot(kind: SrcKind) -> u32 {
    match kind {
        SrcKind::Jpeg => 0,
        SrcKind::Png => 1,
        SrcKind::Tiff => 2,
        SrcKind::Webp => 3,
        SrcKind::Heic => 4,
        SrcKind::Jxl => 5,
        SrcKind::Bmp => 6,
        SrcKind::Gif => 7,
        SrcKind::Unsupported => 8,
    }
}

/// Slots with a landed measurement, and — among those — the ones measurement says are Costly.
/// Written only by [`note_fast_cost`] (pool workers), read by the tick.
static FAST_COST_KNOWN: AtomicU32 = AtomicU32::new(0);
static FAST_COST_MEASURED: AtomicU32 = AtomicU32::new(0);
/// How many fast decodes of one format make a classification window. Smaller than the
/// `decode-stats` window (32) on purpose: the posture wants an answer sooner than the report does,
/// and 16 costly frames is already ~6 s of evidence.
pub(super) const FAST_COST_WINDOW: usize = 16;
/// v0.8.112 (R1b — PROBATION): a class that has been RELAXED is re-judged on a window this short,
/// so a wrong relax costs a few frames of deep queue rather than a full second window of them. The
/// relax itself still needs the full [`FAST_COST_WINDOW`] of evidence; only the way back is fast.
pub(super) const FAST_COST_PROBATION_WINDOW: usize = 4;
/// The open sample window per format slot: the samples (ms + the costly-inflight count each was
/// measured under — v0.8.112 R1c), that slot's live class, and whether this FOLDER has already
/// spent its one relax for the slot (R1b — no flapping; the whole map resets per folder, see
/// [`reset_fast_cost`]).
struct FastCostSlot {
    samples: Vec<(u32, u32)>,
    class: FastCost,
    relax_spent: bool,
}
static FAST_COST_SAMPLES: Mutex<Option<BTreeMap<u32, FastCostSlot>>> = Mutex::new(None);

/// v0.8.112 (R1a): forget every landed measurement. Called from the ONE folder-swap chokepoint
/// (`apply_scan`, beside `fast.on_folder_swap()`), so each folder is judged from the static prior
/// plus ITS OWN frames.
///
/// v0.8.111 left these three statics process-global with no reset anywhere, so a class learned in a
/// folder of 12 MP HEICs governed the OPEN of the next folder — precisely the moment the posture
/// exists for, and the moment there is no measurement worth consulting. (Since v0.8.112 the cap
/// follows the prior alone, so this can no longer be a flood; it is now what keeps the RUNWAY
/// honest, and it keeps the sample map bounded across a long session of swaps.)
pub(crate) fn reset_fast_cost() {
    FAST_COST_KNOWN.store(0, Ordering::Relaxed);
    FAST_COST_MEASURED.store(0, Ordering::Relaxed);
    *FAST_COST_SAMPLES.lock().unwrap_or_else(|e| e.into_inner()) = None;
    // v0.8.149 (F1): …and the SERVICE ledger, which is the same per-folder grain for the same
    // reason. A folder of phone originals must not hand its "the lane serves this" verdict to the
    // Windows-export folder opened after it — that is B1's regression re-entering through the back
    // door, and this line is the whole of "the prior starts COSTLY every folder".
    *HW_SERVICE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// v0.8.149 (F1/B9): forget the HEIC slot's landed MEASUREMENT alone, leaving every other format's
/// alone. Called on a service transition, because the window that closed under the old prior was
/// timing a DIFFERENT ENGINE — WIC's seconds beside the video engine's tens of ms — and a runway
/// judged on the wrong one is B9's "pre-probe window latches the narrow runway past the
/// reclassification", surviving in the other direction.
///
/// [`FastCostView::costly`] has a structural guard for the same hazard (a Cheap prior can never read
/// costly however the bits fell), so this is the second lock: the guard makes the WRONG answer
/// impossible, and this makes the STALE evidence gone.
fn reset_fast_cost_heic() {
    let bit = 1u32 << cost_slot(SrcKind::Heic);
    FAST_COST_KNOWN.fetch_and(!bit, Ordering::Relaxed);
    FAST_COST_MEASURED.fetch_and(!bit, Ordering::Relaxed);
    if let Some(map) = FAST_COST_SAMPLES.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        map.remove(&cost_slot(SrcKind::Heic));
    }
}

/// The tick's snapshot of the classification: taken once per `step_prefetch_fast` call and then
/// asked per window index, so the answer cannot change halfway through building one queue.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FastCostView {
    known: u32,
    measured: u32,
    heic_accelerated: bool,
    /// `FALCON_CLASSIC_POSTURE=1` → every format reads Cheap and the posture is inert.
    classic: bool,
}

impl FastCostView {
    #[cfg(target_os = "macos")]
    pub(crate) fn any_costly(&self) -> bool {
        [SrcKind::Jpeg, SrcKind::Png, SrcKind::Tiff, SrcKind::Webp, SrcKind::Heic,
            SrcKind::Jxl, SrcKind::Bmp, SrcKind::Gif].into_iter().any(|kind| self.costly(kind))
    }
    /// The all-Cheap view: the classic revert, and what every test that isn't about the posture uses.
    pub(crate) fn inert() -> FastCostView {
        FastCostView { known: 0, measured: 0, heic_accelerated: true, classic: true }
    }
    /// v0.8.112: a view with an EXPLICIT lane answer and explicit measurement bits, for tests. The
    /// integration tests drive the software-HEVC lane on BOTH trunks — otherwise the cap/runway rows
    /// would be silently inert on the Mac, where `heic_fast_accelerated()` is true.
    #[cfg(test)]
    pub(crate) fn for_test(known: u32, measured: u32, heic_accelerated: bool) -> FastCostView {
        FastCostView { known, measured, heic_accelerated, classic: false }
    }
    /// v0.8.112: the bit for one format, so a test can say "HEIC has a landed measurement" without
    /// touching the process-wide statics (which every other test in the binary shares).
    #[cfg(test)]
    pub(crate) fn bit_of(kind: SrcKind) -> u32 {
        1u32 << cost_slot(kind)
    }
    /// Is this format costly to decode on the fast tier RIGHT NOW — the measurement where one has
    /// landed, the static prior everywhere else (which is what protects the very first folder open,
    /// before any frame of it has been decoded)?
    ///
    /// v0.8.112: this is the RUNWAY class and nothing else. It may be relaxed by a measurement, so
    /// it must never be asked a question whose wrong answer costs concurrency — see
    /// [`FastCostView::costly_by_prior`] for the one the cap asks.
    ///
    /// v0.8.149 (B9) — THE ONE-WAY RULE IS NOW STRUCTURAL HERE TOO, not only at the fold.
    /// [`fast_cost_step`] has always refused to let a measurement TIGHTEN a Cheap prior, but it
    /// enforces that at the moment a window closes, against the prior AS IT WAS THEN. Until
    /// v0.8.148 the HEIC prior could not change inside a folder, so that was the same thing; F1
    /// makes it change (Unproven → Serving), and without this guard a window that closed Costly
    /// BEFORE the promotion would leave the measured bit set and keep the runway narrow on a lane
    /// the prior now calls cheap — the audit's B9, surviving its own fix. Asking the prior first
    /// costs one match and makes "a measurement may only relax" true of the READ as well as of the
    /// write.
    pub(crate) fn costly(&self, kind: SrcKind) -> bool {
        if self.classic {
            return false;
        }
        if fast_cost_prior(kind, self.heic_accelerated) == FastCost::Cheap && !adaptive_raster_cost(kind) {
            return false;
        }
        let bit = 1u32 << cost_slot(kind);
        if self.known & bit != 0 {
            self.measured & bit != 0
        } else {
            fast_cost_prior(kind, self.heic_accelerated) == FastCost::Costly
        }
    }
    /// v0.8.112 (R1 — THE LOAD-BEARING FIX): is this format costly by its LANE PRIOR alone?
    ///
    /// The concurrency cap asks THIS, never [`costly`]. The prior is a fact about the decoder on
    /// this platform — software HEVC through the Windows Store codec is seconds per 48 MP frame,
    /// Apple's Image I/O is not — and no timing window can change it. That is what bounds every
    /// feedback path, every mixed-resolution folder and every misclassification at
    /// [`costly_prefetch_cap`] concurrent decodes: the flood the owner logged (inflight=16 under a
    /// cap of 4) required a measurement to flip the cap's own predicate, and now nothing can.
    ///
    /// Still inert under the classic revert, so `FALCON_CLASSIC_POSTURE=1` is a byte-for-byte
    /// v0.8.110 restore.
    pub(crate) fn costly_by_prior(&self, kind: SrcKind) -> bool {
        if self.classic {
            return false;
        }
        fast_cost_prior(kind, self.heic_accelerated) == FastCost::Costly
    }
    /// v0.8.157 (§5): is the HEIC lane the reason this view calls HEIC cheap — i.e. is a HEIC decode
    /// on this folder SESSION-BOUND rather than CPU-bound?
    ///
    /// This is what `FALCON_HEIC_LANE_CAP` binds. When the lane is not serving, HEIC's prior is
    /// already `Costly` and the ordinary cap governs it; the lever's whole subject is the promoted
    /// folder, where nothing does.
    ///
    /// v0.8.160 (Y5) — PLATFORM NOTE, because the sentence above is a WINDOWS one. "Session-bound"
    /// describes the D3D11VA lane's three-session pool, and `heic_accelerated` is per-folder there
    /// (E6: the prior is set by whether the lane is actually SERVING this folder's files). On the
    /// macOS trunk HEIC is decoded by Image I/O, which is hardware-fast unconditionally and has no
    /// session pool at all — so on that trunk this predicate is true whenever the classic revert is
    /// off, and it is NOT a statement about a particular folder or a particular session budget.
    /// No behaviour changes here: the lever is a Windows measurement instrument, and the mac round
    /// should decide separately whether a concurrency cap means anything on that lane.
    #[inline]
    pub(crate) fn heic_is_lane_served(&self) -> bool {
        !self.classic && self.heic_accelerated
    }
}

/// Take the live classification (two relaxed loads). Returns the inert view under the classic revert.
pub(crate) fn fast_cost_view() -> FastCostView {
    if classic_posture() {
        return FastCostView::inert();
    }
    FastCostView {
        known: FAST_COST_KNOWN.load(Ordering::Relaxed),
        measured: FAST_COST_MEASURED.load(Ordering::Relaxed),
        heic_accelerated: heic_fast_accelerated(),
        classic: false,
    }
}

/// v0.8.111: record one FAST-tier decode against its format's cost classification. Called from
/// `note_decode` beside the `decode-stats` bucket, so the posture and the log read the same decodes.
///
/// A closed window folds through [`fast_cost_step`] and, on a CHANGE only, logs one line — a
/// transition is worth a log; a re-confirmation every 16 frames would be the per-decode spam this
/// codebase keeps not shipping.
///
/// v0.8.112 (R5): under `FALCON_CLASSIC_POSTURE=1` this returns IMMEDIATELY. The bits it writes are
/// unread in that mode (`fast_cost_view` returns the inert view), so the folding was pure waste —
/// and the transition line it could still emit shares the `pool posture:` prefix with the classic
/// boot line and would contradict it, on the one run whose entire purpose is to prove the revert.
/// One posture statement per classic log, by construction (the audit's P6/P8).
///
/// v0.8.112 (R1b/R1c): the window is regime-annotated and the class is on probation once relaxed —
/// see [`FAST_COST_QUIET_REGIME`] and [`FAST_COST_PROBATION_WINDOW`].
pub(crate) fn note_fast_cost(kind: SrcKind, ms: u32, costly_regime: u32) {
    if classic_posture() {
        return;
    }
    let prior = fast_cost_prior(kind, heic_fast_accelerated());
    let slot = cost_slot(kind);
    let bit = 1u32 << slot;
    let line = {
        let mut g = FAST_COST_SAMPLES.lock().unwrap_or_else(|e| e.into_inner());
        let map = g.get_or_insert_with(BTreeMap::new);
        let entry = map
            .entry(slot)
            .or_insert_with(|| FastCostSlot { samples: Vec::new(), class: prior, relax_spent: false });
        entry.samples.push((ms, costly_regime));
        // A RELAXED class is re-judged on a short probation window, so a wrong relax is undone in a
        // few frames rather than after a full second window of deep queueing.
        if entry.samples.len() < fast_cost_window_len(prior, entry.class) {
            None
        } else {
            // A relax needs UNLOADED evidence and this folder's one unspent relax; anything else is
            // `None` = "no relax may be considered", which the step function reads as "hold".
            let (med_all, relax) =
                fast_cost_window_decision(&entry.samples, entry.relax_spent);
            entry.samples.clear();
            let was = entry.class;
            let now = raster_cost_step(kind, prior, was, med_all, relax);
            if was == FastCost::Costly && now == FastCost::Cheap {
                entry.relax_spent = true; // one relax per folder per format — no flapping
            }
            entry.class = now;
            // Publish under the samples lock, which every writer holds, so two workers closing
            // windows for different formats cannot interleave a slot's two bits. A READER
            // (`fast_cost_view`) takes two independent relaxed loads and no lock, so it can still
            // observe KNOWN set a moment before MEASURED — a one-tick-stale runway for one format,
            // which is why the CAP is not derived from these bits at all.
            FAST_COST_KNOWN.fetch_or(bit, Ordering::Relaxed);
            if now == FastCost::Costly {
                FAST_COST_MEASURED.fetch_or(bit, Ordering::Relaxed);
            } else {
                FAST_COST_MEASURED.fetch_and(!bit, Ordering::Relaxed);
            }
            (was != now).then(|| {
                format!(
                    "pool posture: {} fast decodes measure {med_all}ms — runway {} (cap unchanged)",
                    falcon_decode::kind_tag(kind),
                    if now == FastCost::Costly { "NARROW (costly)" } else { "FULL (cheap)" }
                )
            })
        }
    };
    if let Some(l) = line {
        log_event(&l); // never log under the samples lock — log_event takes its own
    }
}

#[cfg(test)]
#[path = "decode_stats_tests.rs"]
mod tests;

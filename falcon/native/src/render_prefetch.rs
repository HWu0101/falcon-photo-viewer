//! Schedules prefetch for browsing previews and full-resolution detail. The frame timer calls
//! `step_prefetch_fast` and `step_prefetch_detail` to refill the two windows. Other features use
//! `momentum_split_ahead` and `zoomed_detail_ahead` to size those windows and `fast_peek` to read
//! a cached preview.
use crate::*;

/// A3 (E6, v0.3.67): the momentum-adaptive AHEAD-SHARE of the fast prefetch capacity. Tracks a
/// smoothed SIGNED scrub velocity (frames/sec; + = advancing index) and maps it through `tanh` to an
/// ahead-share in `[0.5-MAX_SKEW, 0.5+MAX_SKEW]` — 0.5 at rest (symmetric, so a reversal is hedged),
/// skewing toward the direction the user is ACTUALLY travelling AND scaling with speed. Replaces the
/// old fixed 3:1 forward bias, which starved backward scrubs.
///
/// v0.3.67 review fixes (three anti-churn guards — the first two are what actually prevent thrash):
///   • RELAX ON REST, NOT PER-STEP. The first cut decayed the velocity by time-since-last-*shot*, which
///     sawtoothed DOWN between steps even during a steady scrub → the share dithered across a bucket
///     boundary at ~2 fps → window flip → evict/re-request churn (the very thing A3 must prevent). We
///     now hold the smoothed velocity STEADY while `moving` (a constant-speed scrub = a constant EWMA)
///     and only decay it toward 0 once motion actually STOPS.
///   • A REAL DEADBAND. The committed share only moves when the continuous target clears it by
///     `DEADBAND` (> one bucket), so residual EWMA ripple can't flip it. (The old `>= 0.099` compared
///     two values already snapped to the 0.1 grid — a no-op.)
///   • SEEK + FOLDER-SWAP RESET. A jump (distant thumb click, or a folder swap where `vel_gen` differs)
///     is NOT scrub velocity — it resets the state to symmetric instead of injecting a bogus skew that
///     would starve one direction on arrival.
/// State (persist across ticks): `vel_gen` = the folder gen the state belongs to; `vel_c`/`vel_t` = the
/// last shot + when it changed; `scrub_vel` = the smoothed signed velocity; `split_committed` = the
/// deadband-held share.
pub(crate) fn momentum_split_ahead(
    now: Instant,
    c: usize,
    gen: u64,
    moving: bool,
    vel_gen: &Cell<u64>,
    vel_c: &Cell<usize>,
    vel_t: &Cell<Instant>,
    scrub_vel: &Cell<f32>,
    split_committed: &Cell<f32>,
) -> f32 {
    const MAX_V: f32 = 80.0; // clamp a single dt-spike (frames/sec) so a stall→jump can't dominate
    const JUMP_MAX: i64 = 12; // a > 12-shot move in one tick is a SEEK, not a scrub step
    const V_SCALE: f32 = 8.0; // ~3 held-key repeats/s → a strong bias
    const BASE_AHEAD: f32 = 0.67; // P2 (v0.7.5): 2:1 ahead:behind DEFAULT at rest (user rule)
    const DEADBAND: f32 = 0.12; // the committed share won't move until the target clears it by this
    const RELAX: f32 = 0.85; // per-tick decay toward BASE_AHEAD once motion has stopped (~0.2 s)
    // Folder swap → drop the previous folder's velocity + bias entirely (finding #2: a leftover skew
    // starved one direction on the new folder). Treated exactly like a fresh boot.
    if vel_gen.get() != gen {
        vel_gen.set(gen);
        vel_c.set(usize::MAX);
        scrub_vel.set(0.0);
        split_committed.set(BASE_AHEAD);
    }
    let prev = vel_c.get();
    if c != prev {
        if prev != usize::MAX {
            let step = c as i64 - prev as i64;
            if step.abs() <= JUMP_MAX {
                // EWMA 0.35/0.65 — responsive but not twitchy. Held STEADY between steps (no per-step
                // decay), so a constant scrub speed yields a constant share.
                let dt = now.duration_since(vel_t.get()).as_secs_f32().max(1.0 / 240.0);
                let inst = (step as f32 / dt).clamp(-MAX_V, MAX_V);
                scrub_vel.set(0.35 * inst + 0.65 * scrub_vel.get());
            } else {
                scrub_vel.set(0.0); // a seek (distant jump) — not a velocity
            }
        }
        vel_c.set(c);
        vel_t.set(now);
    }
    // Relax toward the resting bias ONLY when the user has actually stopped (past the scrub settle-tail)
    // — not between the steps of an active scrub. Once essentially stopped, settle EXACTLY to the 2:1
    // resting split (BASE_AHEAD): the deadband is an ACTIVE-scrub anti-dither guard and would otherwise
    // strand a mild residual bias one bucket from BASE_AHEAD.
    if !moving {
        scrub_vel.set(scrub_vel.get() * RELAX);
        if scrub_vel.get().abs() < 1.0 {
            split_committed.set(BASE_AHEAD);
        }
    }
    // P2 (v0.7.5): default 2:1 ahead unless the user is actually browsing BACKWARD. (Their falcon.log
    // showed a 31+30 symmetric rest split wasting half the runway.) The anchor at rest is BASE_AHEAD
    // (0.67 ≈ 2:1); forward speed skews it toward 0.85, backward toward 0.15 — the backward arm has the
    // longer throw so a reverse scrub actually flips the runway behind the cursor.
    let t = (scrub_vel.get() / V_SCALE).tanh();
    let target = if t >= 0.0 {
        BASE_AHEAD + (0.85 - BASE_AHEAD) * t // 0.67 -> 0.85 with forward speed
    } else {
        BASE_AHEAD + (BASE_AHEAD - 0.15) * t // 0.67 -> 0.15 when browsing backward
    };
    if (target - split_committed.get()).abs() >= DEADBAND {
        split_committed.set(((target * 10.0).round() / 10.0).clamp(0.15, 0.85));
    }
    split_committed.get()
}

/// F4 (v0.7.7 feel-test): classify a fast-prefetch candidate by its FastCache state alone — the DIM
/// gate AND the baked-TURNS gate, split into the two priority classes. `entry` is the resident frame
/// at that index, or `None` when nothing is cached there. Returns:
///   • `None`        — a resident entry already satisfies `want` (`dim_satisfies`) at the LIVE turns
///                     → NOT wanted; it's on screen and sharp enough. Pins the filter's contract: an
///                     equal-or-larger-bucket entry un-wants its index.
///   • `Some(false)` — FRESH-MISSING: no entry at all (or one baked for turns the shot no longer
///                     carries), so the stage shows nothing/blur there.
///   • `Some(true)`  — STALE-UPGRADE: an entry EXISTS (a soft stand-in kept across a scrub-dim GROW)
///                     but its bucket no longer satisfies `want`, so the pool must re-decode it.
/// The buffered / uploading / unsupported / failed exclusions are applied by the caller, unchanged.
///
/// v0.8.117 (F13): the TURNS test moved INSIDE. v0.8.116 passed `entry.dim` and left
/// `.filter(|e| e.turns == rot.effective(i))` written out at each of the two call sites — the want
/// list and `derive_ask`'s "already serving" reader — while claiming the classifier was "reused
/// rather than re-stated, so 'already serving' can never mean one thing here and another in the want
/// list". Half of it WAS re-stated, and a change to the turns rule (a tolerance, an auto-orient
/// interaction, a compare-half exception) would have diverged silently — the exact v0.8.114
/// hand-mirror class. One function now owns the whole predicate.
#[inline]
pub(crate) fn fast_want_class(entry: Option<&FastEntry>, want: u32, live_turns: u8) -> Option<bool> {
    match entry {
        // v0.8.0: an entry whose baked turns no longer match the live effective value reads as ABSENT
        // (fresh-missing priority) — it re-uploads through the normal path (FromRam when the RAM L2
        // holds the bytes: rotation-only, decode-free).
        Some(e) if e.turns != live_turns => Some(false),
        Some(e) if e.rendition.rough() => Some(true),
        Some(e) if dim_satisfies(e.dim, want) => None, // satisfied → not wanted
        Some(_) => Some(true),                        // stale entry on screen → upgrade
        None => Some(false),                          // nothing cached → fresh-missing
    }
}

/// v1.0.0-rc (queue item 31, §3.B.4) — **THE FAST TIER'S ONE NAMED READ-ONLY DOOR. THIS IS A CACHE
/// READ. IT DECODES NOTHING.**
///
/// `falcon_decode::browse_frame_rgba` and `browse_frame_or_superseded` READ NAMES LIKE CACHE
/// LOOKUPS AND ARE NOT: both open the file and decode, and "superseded" there means a hardware lane
/// abandoned a decode mid-grid, not a folder generation. They are the wrong doors for a hover, and
/// this function is the right one — a `HashMap::get` plus a refcount clone of a `slint::Image` that
/// is already a resident GPU texture, so a preview of a cached frame costs zero decodes, zero
/// uploads and zero new texture bytes (`the_preview_reuses_the_resident_texture` is the row).
///
/// THE TURNS TEST IS `fast_want_class`'S OWN, ASKED WITH THE ENTRY'S OWN BUCKET — not a sixth
/// open-coded copy of `e.turns == live_turns`, which is precisely what that function's doc warns
/// about (v0.8.116 left the test written out at two call sites and the two were free to drift).
/// `fast_want_class(Some(e), e.dim, live_turns)` answers `Some(false)` — FRESH-MISSING — for and
/// only for an entry baked at other turns, because `dim_satisfies(d, d)` is true for every bucket
/// THE CACHE CAN HOLD — `PREVIEW_CACHE_DIM` (0) is refused by `dim_satisfies` against every want and
/// the drain never admits it to the fast cache (v0.8.102 F9) — and `l2::dim_satisfies_boundary` pins
/// the equal case. So "the classifier calls it missing" IS "the card must not show it", and a
/// rotation rule that changes there changes here. [09-07, skeptic A Y10: "for every bucket" was
/// contradicted by this doc's own citation — `dim_satisfies(0, 0)` is FALSE, and such an entry
/// classifies `Some(true)`, not `Some(false)`, so the conclusion survives and the reason did not.]
///
/// FALSIFIER (L28): drop the classifier call and `a_stale_turns_entry_reads_as_absent` reddens with
/// the transposed frame it would have shown.
#[inline]
pub(crate) fn fast_peek(
    cache: &FastCache,
    idx: usize,
    live_turns: u8,
) -> Option<(slint::Image, u32, u32)> {
    let e = cache.get(&idx)?;
    if fast_want_class(Some(e), e.dim, live_turns) == Some(false) {
        return None; // baked for turns the shot no longer carries — ABSENT, never a rotated photo
    }
    Some((e.img.clone(), e.w, e.h))
}

/// F4: missing frames precede stale upgrades. Within each class, displayed frames go first.
/// Compare the fraction each speculative frame would fill on its side, rank / target, by
/// cross-multiplying. Equal fractions favor the larger side, then ahead when the sizes tie.
#[inline]
fn fast_prefetch_key(
    place: usize, here: usize, is_upgrade: bool, displayed: bool, rank: usize,
    (ahead, behind): (usize, usize),
) -> (bool, bool, usize, bool, bool, usize) {
    let distance = place.abs_diff(here);
    if displayed {
        return (is_upgrade, false, distance, false, place > here, 0);
    }
    let is_behind = place < here;
    let (side, other) = if is_behind { (behind, ahead) } else { (ahead, behind) };
    (is_upgrade, true, rank * other.max(1), side < other, is_behind, distance)
}

/// Refill the fast-tier preview window around `current` with one request per photo. Follow the cache
/// bar's pace unless a backward step or a click within the bar's behind half prioritizes previews
/// behind. Cap the window at what the cache can hold and throttle when the un-uploaded buffer piles up.
pub(crate) fn step_prefetch_fast(
    c: usize,
    len: usize,
    shots: &[Shot],
    cur_atomic: &AtomicUsize,
    drain_buf: &RefCell<VecDeque<Decoded>>,
    // v0.8.26 (§64): the fast-tier subsystem — this fn reads `fast.cache` (the un-want filter),
    // `fast.pump` (rebuilds the preview queue), `fast.failed` (the retry-storm skip), and
    // `fast.uploading` (the in-flight shadow). Was four separate &-params (cache, pump, fast_failed,
    // uploading_fast).
    fast: &FastTier,
    // v0.8.179 (W4 wave 2): the compare state, read for ONE thing — the dispatch hold below asks
    // `support::displayed_shot`, so both on-screen halves keep asking for their own frames while a
    // gesture holds the speculative window. Clamped inside that predicate with `len`.
    compare: &Cell<bool>,
    cmp_a_idx: &Cell<usize>,
    cmp_b_idx: &Cell<usize>,
    fast_budget: &Cell<u64>,
    prefetch_ahead: &Cell<usize>,
    prefetch_behind: &Cell<usize>,
    eff_win: &Cell<(usize, usize)>,
    // v0.8.111: the DECODE runway actually in force this tick — equal to `eff_win` unless a COSTLY
    // format is in the window, in which case it is the short costly runway. Published for the perf
    // line's `cwin=` field so the log states the posture instead of implying the full window ran.
    pf_win: &Cell<(usize, usize)>,
    // v0.8.114 (V4): the CACHE METER's denominator — how many frames each side of `c` this tick is
    // actually trying to prefetch, counted PER SHOT (`support::meter_attempted`). Separate from
    // `pf_win` on purpose: `pf_win` is a folder-grain POSTURE statement for the log's `cwin=` field
    // and one HEIC anywhere in the window sets it, which as a user-facing denominator made a mixed
    // folder's bar read full while a hundred forward frames were cold.
    meter_win: &Cell<(usize, usize)>,
    // v0.8.111: the live per-format cost classification (one snapshot for this whole call), and how
    // many costly PREFETCH decodes may hold the pool at once. `FastCostView::inert()` +
    // `usize::MAX` = the classic v0.8.110 behaviour, byte for byte.
    cost: support::FastCostView,
    // v0.8.157 (§4/§5): the SHIPPED costly-format cap (`support::costly_prefetch_cap(nworkers)`, or
    // `usize::MAX` under the classic revert).
    // v0.8.160 (P1/U3): the LEVER IS NO LONGER APPLIED AT THE CALL SITE. v0.8.157 passed
    // `admission_cap(costly_cap, lane_cap)` — one number, spent by the ONE budget counter, with no
    // knowledge of whether this folder is lane-served at all. `FALCON_HEIC_LANE_CAP=2` therefore
    // tightened (i) every HEIC folder the lane DECLINES, whose prior is already Costly and whose
    // governor is this shipped cap (the class E6 shipped to protect), and (ii) EVERY format's cap
    // while the Settings throttle had the sheet open. The number is now derived below from the SAME
    // `lane_bound_heic` term membership uses, and published through `cap_eff` so the instruments
    // quote the cap actually in force.
    costly_cap: usize,
    // v0.8.160 (P1/U3): the derived cap, written EVERY tick (including both early exits) for the
    // `costly=N/CAP` perf denominator and the settings-throttle posture line. An instrument that
    // names a cap must name the one that was spent.
    cap_eff: &Cell<usize>,
    // v0.8.157 (§4, owner ruling 1): the Settings sheet is open and the throttle is armed. While
    // true, EVERY format spends the concurrency budget above — the costly caps apply regardless of
    // format or lane prior. Nothing else changes: the retention window, the runway, the derive and
    // the displayed shot's exemption are all untouched, and the term is re-read every tick so a
    // close restores instantly with no hysteresis.
    settings_throttle: bool,
    // v0.8.157 (§5, owner ruling 2): `FALCON_HEIC_LANE_CAP=<n>`. `Some(n)` makes HEIC spend the
    // budget on a folder the hardware lane has promoted to CHEAP — the case in which nothing bounds
    // session-bound concurrency today. `None` (the default) is byte-for-byte v0.8.156.
    lane_cap: Option<usize>,
    split_ahead: f32, // A3: momentum-adaptive ahead-share of the capacity (0.5 = symmetric)
    preview_priority: &crate::navigation::PreviewPriority,
    // v0.7.7 RAM L2 (stage 1): a wanted frame still in the RAM keep-alive cache is served FROM RAM
    // (upload-only), never re-decoded. Needs the upload channel + output gamut for the FromRam job,
    // the current bucket for the get() dim rule, and `l2_hits` for the perf line.
    gen_now: u64,
    l2: &RefCell<L2Store>,
    ram_l2: bool,
    scrub_dim: u32,
    output_gamut: &AtomicU32,
    // v0.7.7 (§57 fix): the LIVE fast tier — a FromRam job stamps the current value so a tier flip
    // between this enqueue and the drain rejects the (now wrong-tier) frame. Same atomic the pool
    // worker reads (no second source of truth).
    fast_super: &AtomicBool,
    upload_tx: &std::sync::mpsc::SyncSender<UploadJob>,
    l2_hits: &Cell<u32>,
    throttle: bool,
    // v0.8.112 (R2): an ROI/zoom source decode or a CPU-bound detail decode is IN FLIGHT — a frame
    // the user is waiting on. The costly PREFETCH budget ducks to zero while it runs (see
    // `support::costly_prefetch_budget`). Deliberately carries no `!moving` term, unlike `throttle`.
    interactive_busy: bool,
    // v0.8.115 (DERIVE-DON'T-DECODE): the displayed shot's fast frame will be DERIVED from its
    // detail frame when that lands, so its fast-tier DECODE is not dispatched. Computed once per
    // tick at the call site from `support::derive_c_fast_frame` and handed to BOTH this step and
    // `step_prefetch_detail` (which forwards it on the request), so the suppression and the derive
    // that replaces it are the same decision rather than two that have to agree.
    derive_c: bool,
    // v0.8.117 (F12): the ONE boolean this step already computes about `c` — "the fast tier will serve
    // `c` without help" — published for `support::derive_ask`, which runs after this call and must not
    // recompute it. It folds EVERYTHING that un-wants an index here: the shared classifier (dim bucket
    // + baked turns), `buffered` (decoded, waiting in the drain), `uploading` (in flight on U1), and
    // the RAM-L2 serve, which uploads `c` FromRam on this same tick without touching the pool at all.
    // v0.8.116 read the VRAM cache alone, so the L2 route — `ram_l2` defaults ON, i.e. the shipping
    // path for a step BACK across a warm cache — answered "not served" and the detail worker paid a
    // ~52 ms master copy to produce a frame the drain then discarded as redundant.
    // NOT set on the empty-folder early exit below: the caller seeds it false, which is v0.8.116's
    // answer, so an unclassified tick still asks — never a silent skip.
    // v0.8.179 (wave-2 tail 2): that used to say "the TWO early exits (empty folder / drain
    // backpressure)". Backpressure is no longer an exit — it restricts the ask to the displayed set
    // and runs the rest of the step — so a backpressured tick now classifies `c` like any other,
    // which is the honest answer: `c` IS being dispatched on that tick.
    // DELIBERATELY NOT included: `failed` and `is_unsupported`. Those also drop `c` from the want list,
    // but they mean the fast tier CANNOT serve it, which is when a derive is the recovery — not when
    // it is redundant.
    c_serves: &Cell<bool>,
    // v0.8.0: composes the display turns for the FromRam jobs + the turns-aware want filter.
    rot: &RotState,
    // v0.8.179 (W4 wave 2): is the fast tier's hold in force this tick (`support::fast_hold_engaged`,
    // evaluated once at the call site)? DELIBERATELY NOT the same term as `settings_throttle` above
    // and deliberately not folded into it: that argument governs the COSTLY CONCURRENCY BUDGET (who
    // spends the costly ceiling — the sheet's ruling), and this one is a hold on the ASK. Two
    // mechanisms, two arguments.
    // Nearby photos (2 November): the call site now also holds on open-priming where priming rations
    // instead of shutting the window, so this is a wider input to the backpressure count below too. That
    // is harmless: frames parked under it are not counted, and at most `open_near` each side can ask.
    fast_hold: bool,
    // Nearby photos (2 November): how far from `c` an ask may pass the opening holds (per shot, never a
    // HEIC); 0 means no let-through. It rations at the ask, not the window, so retention, the runway and
    // the meter stay as they are. These photos are not displayed and not exempt: the cloud-only mark,
    // below-normal priority, the cap and the pause all still apply.
    open_near: usize,
    // v0.8.195 (EFFICIENCY MODE, consumers 3 + 5): the posture bit, evaluated ONCE per tick at the
    // call site. It does TWO things in this step and they are deliberately separate cuts:
    //   * consumer 3 — EVERY format reads costly, so every format spends the costly concurrency
    //     budget AND takes the costly runway. That is the same `is_capped` / `is_costly` pair the
    //     settings throttle already widens, not a parallel path.
    //   * consumer 5 — a STALE-UPGRADE ask (a frame kept across a scrub-dim grow) is not dispatched
    //     while the posture is engaged. The MARKING is untouched; only the ask is held.
    // A THIRD argument beside `settings_throttle` and `fast_hold` for the reason those two are
    // separate from each other: three mechanisms, three arguments, no composed bool that a later
    // reader has to un-compose.
    //
    // v0.8.196 (WAVE 2, §A): it is the whole `EfficiencyLimits` now, because two of this step's
    // three numbers are derived from measurement rather than fixed — the concurrency cap (the field
    // log's `costly=4/4` against `dec=3–7/s`) and the decode runway. `eff.engaged` is the same bit
    // the bool was, spelled once below so every use in this fn reads it from one place.
    eff: support::EfficiencyLimits,
    // 2026-10-28 (the cloud-only round): the workers' notes of files found only in the cloud. A noted
    // photo nobody is looking at is not queued (design 3); every queued photo but those on screen is
    // marked for the worker's own check (`Pump::local_only_q`).
    cloud: &support::CloudNotes,
) {
    let efficiency = eff.engaged;
    cur_atomic.store(c, Ordering::Relaxed);
    // v0.8.179 (W4 wave 2): the ON-SCREEN exemption, declared here because BOTH the backpressure
    // count and the dispatch hold below read it.
    //
    // [09-07 (b), D-V3: this said "the exemption, in the one spelling all the holding sites ask",
    // and the second half stopped being true when the hover preview's frame became explicit work at
    // the DRAIN. The dispatch hold below still asks `displayed` alone and needs nothing more, since
    // the hover's ask is a front-push that never enters this step's want list; the backpressure
    // count, which is a statement about the frames the UPLOAD step may still move, asks the wider
    // one below.]
    let displayed =
        |i: usize| support::displayed_shot(i, c, compare.get(), cmp_a_idx.get(), cmp_b_idx.get(), len);
    // v1.0.0-rc (FIX 2026-09-07 (b)): …and the WIDENED exemption, which is what
    // `fast_frame_parked` asks at BOTH of its sites. `hover_ask` is read ONCE per call, exactly as
    // the closure above reads its terms per call, so a pointer that changes its mind mid-tick
    // cannot make this step's count disagree with itself. See `support::fast_frame_exempt`.
    let hover_ask = fast.hover_ask.load(Ordering::Relaxed);
    let exempt = |i: usize| support::fast_frame_exempt(i, displayed(i), hover_ask);
    // ── v0.8.160 (P1/U3): THE CAP IN FORCE, DERIVED FROM THE TERM MEMBERSHIP USES. ───────────────
    // `lane_bound_heic` is the lever's whole subject: a folder the hardware lane is SERVING, where
    // HEIC's prior reads Cheap and nothing else bounds session-bound concurrency. Where it is false
    // the lever has no subject, so it may not move the number either — `filter` is that sentence.
    // `admission_cap` still enforces the one-way rule (tighten only). Computed here, above both
    // early exits, so `cap_eff` is never a stale folder's answer.
    let lane_bound_heic = lane_cap.is_some() && cost.heic_is_lane_served();
    // ── v0.8.196 (WAVE 2, §A): THE CONCURRENCY IN FORCE, DERIVED WHILE THE POSTURE IS ENGAGED. ──
    // The shipped `costly_prefetch_cap` is a fraction of the pool chosen for the 48 MP HEVC flood
    // (`(workers/4).clamp(2,6)` = 4 here) and it is the right number for a format whose decodes are
    // multi-second. It is the WRONG number for the posture: the field log shows it holding a JPEG
    // folder at 4 in flight and `dec=3–7/s` under a 20 fps clock. While engaged the number is
    // Little's law over the measured latency instead — 2 on a fast box (LESS than 4, a real cut),
    // 7 on the owner's laptop (more than 4, the field fix) — and it is derived per tick, so the
    // release edge hands the shipped cap straight back with nothing to stand down (L43).
    // `admission_cap`'s one-way lane rule is applied to it exactly as before.
    // v0.8.196 FIX TAIL (skeptic A, R1 — CONFIRMED): …AND IT MAY NEVER RAISE THE CAP ON A FOLDER
    // WHOSE FORMAT IS GENUINELY COSTLY. The round gave the RUNWAY that guard and gave this none, so a
    // declined-lane HEIC folder — or ANY folder's first ticks, which open COSTLY with the estimator
    // just reset — got 8 concurrent software HEVC decodes on a battery where the shipped cap is 4.
    // `support::efficiency_concurrency_cap` is the runway's own reconciliation, spelled once so the
    // two cannot drift; `admission_cap`'s one-way lane rule is applied to its answer exactly as
    // before. The term itself is folder-grain and is computed below with the window, so this closure
    // is what lets BOTH the empty-folder exit and the real path spend one expression.
    let cap_for = |any_genuinely_costly: bool| {
        support::admission_cap(
            support::efficiency_concurrency_cap(eff, costly_cap, any_genuinely_costly),
            lane_cap.filter(|_| lane_bound_heic),
        )
    };
    // V5: empty folder → nothing to prefetch. Without this the [lo..=hi] window still spans index 0
    // (hi clamps to len-1 = 0), queueing a doomed index-0 decode every tick that the pool discards.
    if len == 0 {
        // No shots, so nothing genuinely costly — and `cap_eff` must still be written on EVERY tick,
        // including this exit, because an instrument that names a cap must name the one in force.
        cap_eff.set(cap_for(false));
        // v0.8.112 (R7): both early exits re-state the runway as "nothing narrowed this tick",
        // instead of leaving whatever the last folder's window published. A stale `cwin=` could
        // otherwise survive into a folder — or a tick — it does not describe, which is the one thing
        // the field exists not to do.
        pf_win.set(eff_win.get());
        meter_win.set(eff_win.get()); // v0.8.114 (V4): …and the meter's denominator with it
        return;
    }
    // ── UPLOAD BACKPRESSURE: A HOLD ON SPECULATION, NOT ON THE USER'S OWN FRAME ──────────────────
    //
    // v0.8.179 (W4 wave 2): the test counts the frames the UPLOAD STEP MAY STILL MOVE, not every
    // frame in the buffer. While the fast hold is off those are the same number. While it is on they
    // are not — the hold parks speculative frames in `drain_buf` on purpose — so a plain `len()`
    // would read the hold as "the upload path is behind".
    //
    // v1.0.0-rc (FIX 2026-09-07 (b)): "may still move" is now TWO kinds of frame, and this count
    // asks the same `exempt` the drain's own picker asks, through the same `fast_frame_parked`. A
    // hovered tile's frame IS moved by the drain under the hold, so counting it as parked would be
    // this step disagreeing with the step it is measuring. Rowed by
    // `every_park_site_asks_the_hover_exemption`, a census because the disagreement would
    // live at the CALL SITES.
    //
    // v0.8.179 (wave-2 tail 2, verifier O-1): …and reading it that way was only HALF the problem.
    // This guard used to `return`, and a return here dispatches NOTHING — the displayed shot and its
    // compare halves included. The count fix closed that DURING the hold and it reopened at the
    // RELEASE EDGE: the tick a browse lifts the hold, every parked frame becomes countable at once,
    // the count clears 8 immediately, and the early exit then starved the user's own frame for as
    // long as the buffer took to drain at ≤2 uploads in flight — ~0.5–0.9 s of zero fast dispatch at
    // the START of the browse, which is the worst possible moment and is exactly the failure the
    // paragraph above says this wave exists to avoid.
    //
    // So backpressure no longer skips the step. It restricts `askable` to the DISPLAYED set (see the
    // filter below) and everything else runs: the speculative remainder is left out of the queue by
    // the same `clear_queue`-then-push-what-was-admitted path the early exit produced, so the
    // throttle on speculation is unchanged. What changed is that `c` and its on-screen halves are no
    // longer collateral. The two instrument fields keep the early exit's answers verbatim — see
    // where they are set below.
    let backpressured = drain_buf
        .borrow()
        .iter()
        .filter(|d| !fast_frame_parked(d, gen_now, fast_hold, exempt(d.id)))
        .count()
        >= 8;
    {
        let mut cache = fast.cache.borrow_mut(); // v0.8.26 (§64): local Ref guard, shadows below as before
        // Size the prefetch window off the LARGEST cached frame, not just the current one. A folder
        // with MIXED aspect ratios (square + wide) has varying frame sizes; estimating capacity off a
        // small current frame OVER-sizes the window, so it requests frames that don't fit → they're
        // cached then immediately evicted (farthest-from-c) → re-requested → a perpetual decode+upload
        // THRASH that runs even while PAUSED (observed on an iGPU: ~6 uploads/s idle, ~8 GB of churned
        // textures that — without the per-tick device.poll reclaim — climbed RAM without stopping).
        // Worst-case sizing guarantees every requested frame fits, so the window converges and idles.
        let frame_bytes = cache
            .values()
            .map(|e| (e.w as u64) * (e.h as u64) * 4)
            .max()
            .filter(|&b| b >= 1_000_000)
            .unwrap_or(22_000_000);
        let byte_cap = (fast_budget.get() / frame_bytes) as usize;
        // ── v0.8.183 (W1, AUDIT_2026-08-13 M1 — the round's R) ───────────────────────────────────
        // The sentence above ("worst-case sizing guarantees every requested frame fits") was FALSE
        // for the whole of this project's life, and the term that falsified it is older than the
        // eviction it breaks: `.max(12)` overrode the `saturating_sub(8)` capacity clamp whenever
        // `byte_cap <= 20`, so the window asked for 13 indices against a cache holding 5 and the
        // v0.3.56 ping-pong ran again — on an integrated GPU at 4K, AT BOOT, with no error state
        // anywhere, and on every card after one automatic post-OOM halving. `support::
        // fast_window_split` is where that number is decided now, with the split it feeds, because
        // the two cannot be reasoned about apart: the floor guards an `Ord::clamp` precondition,
        // and moving one without the other trades a churn for a panic.
        // G7 throttle: while an ROI/zoom source decode is in flight the background window
        // COLLAPSES to the current shot only, so the 2–16-thread pool stops competing for
        // cores with the foreground zoom decode (in-flight jobs finish; no new dispatch).
        // The window re-opens the tick the ROI worker goes idle.
        // A3 (v0.3.67): split the capacity by the momentum-adaptive ahead-share instead of a FIXED
        // 3:1 forward bias (direction- AND speed-blind — a backward scrub got ¼ the runway). eff_win
        // drives BOTH the enqueue window below AND the window-aware eviction in step_upload_drain, so
        // a full cache tracks the split; the hysteresis in momentum_split_ahead keeps the edges from
        // jittering (the eviction-churn guard stays intact). MIN_SIDE keeps a little runway both ways.
        //
        // v0.8.183 (W1): the capacity, the floor and the split are ONE decision and live in
        // `support::fast_window_split` — pa takes the momentum share, pb takes the REMAINDER (so an
        // ahead side clamped by max_side redirects its surplus to behind and the cache still fills),
        // and both are capped at max_side.
        let card_win = if throttle {
            (0, 0)
        } else {
            let max_side = prefetch_ahead.get().max(prefetch_behind.get()); // symmetric cap
            support::fast_window_split(byte_cap, FAST_CACHE_MAX, split_ahead, max_side)
        };
        // 2026-10-26 (round 2a): …then the kept window of the mode in effect, lead and trail in the
        // browsing direction (Balanced about 40 + 10, Power saver 24 + 6; Performance untouched). It
        // only ever narrows a side, so a small card's window stays its own.
        let (pa, pb) = support::mode_window(card_win, split_ahead, eff);
        // Publish the EFFECTIVE window for the perf line: the boot `win=105+35` number hid the
        // live capacity clamp during the 2026-07-06 lag forensics (at 39 MB frames the real
        // window was 52+17 — the log said otherwise and sent the hunt down a wrong path).
        eff_win.set((pa, pb));
        // A5 (16 November 2026): THE WINDOW LIES ALONG THE LANE (`review_pin::Lane`): the photos in the
        // order a person steps through them. With nothing pinned a place on the lane is the photo's
        // index (`here` is `c`, `window()` is `lo..=hi`), so everything below is what it was. With the
        // Review panel's pin on, `lo..=hi` are places along the pinned list and `window()` gives the
        // list's photos round the photo on screen, however far apart they are in the folder.
        let order = crate::review_pin::current();
        let lane = order.lane(c, len);
        let here = lane.here();
        let lo = here.saturating_sub(pb);
        let hi = (here + pa).min(lane.len().saturating_sub(1));
        let window = || (lo..=hi).map(|place| lane.photo(place));
        // v0.8.111 (the HEIC pool posture): `eff_win` above stays the RETENTION window — what the
        // cache keeps, what the meter draws, what the frost feeder covers — and is deliberately NOT
        // narrowed. Narrowing it would evict already-decoded HEIC frames, so a step backwards would
        // pay a multi-second decode for a frame the app had just thrown away. What narrows is the
        // DECODE runway below, and only for shots whose format is costly.
        // v0.8.196 (WAVE 2, §A): …and while the posture is engaged that window follows the RATE
        // rather than the format — 1.5 s of browsing ahead, 0.5 s behind, at the ceiling this box is
        // actually sustaining. `support::efficiency_runway_window` is where the two are reconciled,
        // and it can never widen a window that genuinely carries a costly format: the `any_genuine`
        // term below is the pre-round `is_costly` predicate's own right-hand side, asked over the
        // window once. (Folder-grain, like `pf_win`'s own `any()` directly below and for the same
        // reason: there is exactly ONE runway per tick — `admit_costly_prefetch` takes one `win`.)
        let genuinely_costly =
            |i: usize| shots.get(i).is_some_and(|s| cost.costly(s.kind));
        let any_genuine = eff.engaged && window().any(genuinely_costly);
        let costly_win = support::efficiency_runway_window(eff, (pa, pb), split_ahead, any_genuine);
        // 2026-10-26 (round 2a): the shots Performance ALSO caps — a costly prior, the Settings-open
        // throttle, a lane-served HEIC — spelled once here because `is_capped` below and the two
        // round-2a rules beside the cap and the pause read it. While a mode limits work, a window
        // holding one keeps Performance's cap as the ceiling and keeps the pause: a mode only takes
        // away (owner rule, 25 October).
        let base_capped = |i: usize| {
            shots.get(i).is_some_and(|s| {
                cost.costly_by_prior(s.kind)
                    || settings_throttle
                    || (lane_bound_heic && s.kind == SrcKind::Heic)
            })
        };
        let any_base = eff.engaged && window().any(base_capped);
        // …and the CAP takes the same term (v0.8.196 fix tail, skeptic A R1). Written here rather than
        // above the early exit because this is where the window — and therefore the membership the
        // term is about — first exists.
        let cap_now = cap_for(any_genuine || any_base);
        cap_eff.set(cap_now);
        // v0.8.112 (R1): TWO predicates, and the difference between them is the whole audit fix.
        //   `is_costly`  — the LIVE class. Narrows the runway. A measurement may relax it.
        //   `is_capped`  — the LANE PRIOR. Spends the concurrency budget. Nothing may relax it.
        // v0.8.111 asked one question for both, so one relaxing window dropped the runway AND the
        // cap and handed 18 workers back to multi-second HEVC decodes.
        // v0.8.195 (EFFICIENCY MODE, consumer 3): `|| efficiency` on BOTH predicates — and the
        // asymmetry with the settings throttle below is deliberate and is the whole of this cut.
        //
        // The sheet's ruling was "throttled, not stopped", so `settings_throttle` widens the CAP
        // (who spends the concurrency budget) and pointedly not the RUNWAY: collapsing a JPEG
        // folder's runway to 8+3 while a sheet is open is the STOP the owner refused, and
        // `the_settings_throttle_is_the_costly_cap_applied_to_every_format` pins that it does not.
        //
        // The battery posture's ruling is different. Here the runway IS the subject: the costly
        // window (8 ahead / 3 behind) is what a machine on battery should be banking, and taking
        // the depth is the cheapest real win in the lever inventory. So this term widens both, and
        // the sheet's term is left exactly where it was — two postures, two predicates, one
        // machinery (`costly_prefetch_window` + `admit_costly_prefetch` + the budget counter, all
        // unchanged). The RETENTION window (`eff_win`) is untouched by either, so nothing already
        // banked is evicted; only the DECODE runway narrows.
        //
        // ── v0.8.195 FIX TAIL (skeptic A, R1 — CONFIRMED): AND IT EXEMPTS THE DISPLAYED SET. ────
        //
        // THE DEFECT, and it violated the round's own binding scope rule ("never touches … the
        // compare halves"). `admit_costly_prefetch`'s only exemption is `i == c`, so an
        // efficiency-induced `is_costly` put the compare half that is NOT focused behind the 8/3
        // costly runway: browse the free half four steps forward and the pinned half is 5 BEHIND,
        // `prefetch_admits` refuses it, and it is refused fast admission on EVERY TICK for as long
        // as the posture is engaged — permanently, not transiently, because the runway is a distance
        // test and not a budget. Harm lands the moment that half's frame is missing or stale: a
        // same-tier grow (every maximize), a supersample tier flip, a rotate of the pinned half, a
        // rescan. Worse, consumer 5's OWN compare exemption 100 lines below was defeated downstream
        // by it — the far half entered `askable` and was then thrown away at admission, so the very
        // failure that cut exists to prevent happened anyway through a sibling cut.
        //
        // The fix is the one spelling, not a new predicate: `displayed` is `support::displayed_shot`
        // (declared at the top of this fn, the v0.8.178 six-site discipline). The posture rations
        // SPECULATION; a photograph on the screen is not speculation on any posture. GENUINE
        // format-costliness is untouched — a real HEIC still takes the costly runway and the costly
        // cap exactly as it did before this round, displayed or not, because that arm is the `||`
        // right-hand side and it never saw this term.
        let eff_spec = |i: usize| efficiency && !displayed(i);
        let is_costly = |i: usize| eff_spec(i) || shots.get(i).is_some_and(|s| cost.costly(s.kind));
        // v0.8.157 (§4 + §5): TWO more ways to be capped, and neither of them is a new mechanism.
        // Both widen the set of shots that SPEND the existing concurrency budget; the budget, the
        // admission, the mark, the count and the `costly=N/CAP` field are all the proven v0.8.114
        // code, unchanged. What is deliberately NOT widened is `is_costly` above — the RUNWAY. §4's
        // ruling is "throttled, not stopped", and §5's whole point is that E5 earned the wide CHEAP
        // runway with a held-key measurement (100 banked frames against 11); narrowing it here would
        // quietly take that back under a lever that says it caps concurrency.
        //
        // Neither term can reach `derive_c` / `costly_c` / `detail_tier_gated`: those read
        // `cost.costly_by_prior` at the CALL SITE, on the format alone. That is the line between
        // "how much speculation may run at once" (here) and "is the displayed shot's fast frame
        // derived instead of decoded" (a fact about the lane), and this wave does not cross it.
        // `lane_bound_heic` is computed at the top of this fn (v0.8.160, P1) — the SAME term now
        // decides both who spends the budget and how big the budget is.
        let is_capped = |i: usize| {
            // v0.8.195 fix tail (skeptic A, R1): the same exemption, on the same term — the cap is
            // the other half of what refused the far half, because `costly_prefetch_budget` returns
            // ZERO while an ROI/zoom or CPU-bound detail decode is in flight, and a universally
            // capped folder then stops every non-`c` dispatch for that decode's whole life.
            eff_spec(i) || base_capped(i)
        };
        // Published as a statement about the POSTURE in force, not about whether this particular
        // tick happened to skip something — otherwise a warm cache would make `cwin=` flicker.
        //
        // v0.8.179 (wave-2 tail 2): under BACKPRESSURE both fields keep the answers the old early
        // exit gave, verbatim, because both of its reasons still hold. `pf_win` reports whether the
        // COSTLY rule narrowed the runway, and backpressure is not that rule. `meter_win` is the
        // user-facing denominator, and v0.8.113/V4's ruling is that backpressure is a THROTTLE, not
        // a target change — the app is still trying to bank the same frames, it just cannot hand
        // them over this tick — so the meter measures against the retention window rather than
        // blinking. Only the DISPATCH changed in this tail; the instruments did not.
        if backpressured {
            pf_win.set(eff_win.get());
            meter_win.set(eff_win.get());
        } else {
            pf_win.set(if window().any(is_costly) { costly_win } else { (pa, pb) });
            // v0.8.114 (V4): the METER's denominator, counted per shot over the same classification
            // snapshot. `pf_win`'s folder-grain `any()` above is right for the log field and wrong
            // here — see `support::meter_attempted`.
            // A5: counted along the lane (its places and its length), each place judged by its photo.
            meter_win.set(support::meter_attempted((pa, pb), costly_win, here, lane.len(), |place| is_costly(lane.photo(place))));
        }
        let buffered: HashSet<usize> = drain_buf.borrow().iter().map(|d| d.id).collect();
        let uploading = fast.uploading.borrow(); // U1: in flight on the upload thread = in progress
        // Skip recognised-but-undecodable shots (AVIF/JXL/…): their fast decode always Err's, so nothing
        // ever enters `cache` for them — without this filter each stays permanently "wanted" and would be
        // re-queued + re-decoded every tick while in the window (a fast-tier retry storm; the full-res tier
        // has `det_failed` for this). `is_unsupported()` is static per shot, so no worker round-trip needed.
        let failed = fast.failed.lock().unwrap_or_else(|e| e.into_inner());
        let memory = fast.memory.lock().unwrap_or_else(|e| e.into_inner());
        let can_prepare = |i| {
            !shots.get(i).is_some_and(Shot::is_unsupported) && !failed.contains(&(gen_now, i))
                && !memory.contains(&(gen_now, i))
        };
        // 2026-10-26 (round 2a): …and the on-screen Compare halves the CARD's window covers. A mode's
        // narrower kept window must never drop one (they are always served, whatever the mode):
        // a half pinned nine photos back sits outside Power saver's 6 behind but inside the window
        // Performance would ask over. Halves beyond the card's window are the detail tier's, exactly
        // as in Performance. Empty in Performance, where the two windows are one.
        let outside_kept: Vec<usize> = if compare.get() && (pa, pb) != card_win {
            [cmp_a_idx.get(), cmp_b_idx.get()]
                .into_iter()
                .filter(|&i| i < len && lane.place(i).is_some_and(|at| !(lo..=hi).contains(&at) && at + card_win.1 >= here && at <= here + card_win.0))
                .collect()
        } else {
            Vec::new()
        };
        // A5: …and, pinned, an on-screen Compare half that is NOT on the lane. Compare opens on the photo
        // on screen and the folder's next photo, which is often not in the pinned list; with nothing
        // pinned that half lies inside the window and is asked for, so it is asked for here too when it
        // is as near in the folder as the card's window reaches. Empty with nothing pinned.
        let off_lane: Vec<usize> = if compare.get() && order.list().is_some() {
            let mut halves = vec![cmp_a_idx.get(), cmp_b_idx.get()];
            halves.dedup();
            halves.retain(|&i| i < len && lane.place(i).is_none() && i + card_win.1 >= c && i <= c + card_win.0);
            halves
        } else {
            Vec::new()
        };
        let available = support::meter_available((pa, pb), meter_win.get(), here, lane.len());
        let (ahead, behind) = available.unwrap_or_default();
        let noted = support::cloud_noted_in(cloud, gen_now, shots, support::ReadTier::Fast, window());
        let cached = |i| cache.contains_key(&i);
        let ahead_target = if noted.is_empty() {
            ahead
        } else {
            support::meter_side((1..=ahead).map(|k| lane.photo(here + k)), cached, &noted).0
        };
        let behind_target = if noted.is_empty() {
            behind
        } else {
            support::meter_side((1..=behind).map(|k| lane.photo(here - k)), cached, &noted).0
        };
        let in_decode_runway = |place, i| !is_costly(i) || support::prefetch_admits(place, here, costly_win);
        let behind_ready = || {
            // The target counts admitted places. Walk the full window to find those places,
            // then let unreadable previews and uncached cloud-only photos leave gaps.
            (lo..here).rev()
                .filter(|&place| in_decode_runway(place, lane.photo(place)))
                .take(behind)
                .map(|place| lane.photo(place))
                .all(|i| cached(i) || noted.contains(&i) || !can_prepare(i))
        };
        // A collapsed window has no reading, so a pause cannot use up the step's priority.
        if preview_priority.behind_first() && available.is_some() && behind_ready() {
            preview_priority.resume_bar_pace("behind ready");
        }
        let behind_first = preview_priority.behind_first();
        let targets = (ahead_target, behind_target);
        // Count nearest-first places on each side before filtering out cached and in-flight frames.
        // The rank stays put when the queue is rebuilt, so each side keeps its place in the order.
        // A frame outside the decode runway can still be served from RAM, at its place in the order.
        let mut ranks = [0; 2];
        let ranked_window = (here..=hi).chain((lo..here).rev()).map(|place| {
            let i = lane.photo(place);
            let side = &mut ranks[usize::from(place < here)];
            let rank = *side + 1;
            if place != here
                && in_decode_runway(place, i)
                && (!noted.contains(&i) || cached(i))
            {
                *side = rank;
            }
            (i, place, rank)
        });
        let extra_halves = outside_kept.into_iter().chain(off_lane)
            .map(|i| (i, lane.place(i).unwrap_or(here), 0));
        let mut camera_tags = Vec::new();
        let mut wanted: Vec<_> = ranked_window
            .chain(extra_halves)
            // The same ordered wanted list feeds RAM and the pool. "Behind first" is an order, not a
            // block (8 December 2026): while it is on, every photo ahead sorts after every photo
            // behind, so one photo behind that never becomes ready cannot hold the side ahead.
            // Displayed Compare halves can lie ahead and keep their own place in the order.
            .filter_map(|(i, place, rank)| {
                // Stage 3 dim-aware: a cached entry only UN-wants its index while its bucket
                // satisfies the current one (dim_satisfies). After a GROW the kept stale entries
                // fail this — they stay on stage as stand-ins while the pool re-decodes them; the
                // landing insert replaces them in place. The buffered/uploading latches stay
                // presence-only: they only shadow an index for the one in-flight frame's lifetime
                // (it lands, gets cached at its honest dim, and re-enters `wanted` next tick if
                // still stale — self-healing, never a wedge).
                //
                // F4: `fast_want_class` folds that dim gate AND the fresh-missing/stale-upgrade split
                // into one classification (None = satisfied → not wanted, tagging the rest).
                // In-flight, unsupported and failed previews are still excluded below.
                // v0.8.117 (F13): the baked-turns test lives inside the classifier now — the whole
                // predicate comes from one place, here and at the derive's reader.
                // v0.8.183 (W8): against the FINISHED image's base — this tier's own source, always
                // (the fast tier is the JPG even in RAW mode). Asking `effective` here meant that
                // the moment a RAW-mode full-res landed with a disagreeing RAW tag, every cached
                // fast frame for that shot read stale and re-decoded.
                let class = if shots.get(i).is_some_and(|s| crate::camera_view::eligible(s) && !(rot.raw_mode.get() && s.has_raw)) {
                    fast.camera.class(i, cache.get(&i), scrub_dim, rot.effective_from(i, false))
                } else { fast_want_class(cache.get(&i), scrub_dim, rot.effective_from(i, false)) };
                // A resize or a rest can change whether the very same texture is waiting
                // for replacement. The RAM store evicts that temporary class first; the preview cache does so
                // only inside the window (`render_upload::evict_fast_window_aware`).
                if let Some(e) = cache.get(&i) {
                    if let Some(source) = e.rendition.source().filter(|_| !e.rendition.rough()) {
                        if e.rendition.temporary() != class.is_some() {
                            let tag = if class.is_some() { crate::camera_view::Rendition::First { source } }
                                else { crate::camera_view::Rendition::Camera { source } };
                            camera_tags.push((i, tag));
                        }
                    }
                }
                let in_hand = buffered.contains(&i) || uploading.contains(&i);
                // v0.8.117 (F12): publish the answer for `c` BEFORE the `?` short-circuit below can
                // return — a satisfied entry exits the closure there, and that is precisely the case
                // the derive reader cares most about.
                if i == c {
                    c_serves.set(class.is_none() || in_hand);
                }
                let is_upgrade = class?;
                let ahead_waits = behind_first && place > here && !displayed(i);
                (!in_hand && can_prepare(i))
                    .then(|| ((ahead_waits, fast_prefetch_key(place, here, is_upgrade, displayed(i), rank, targets)), i))
            })
            .collect();
        drop(failed);
        drop(uploading);
        for (i, tag) in camera_tags {
            cache.update_at(i, |entry| entry.rendition = tag);
            l2.borrow_mut().retag_camera(i, tag);
        }
        // F4 priority: fresh-missing frames block DISPLAY, so they sort ahead of stale-
        // upgrades (already showing a soft stand-in) — upgrades only take LEFTOVER pool capacity. With
        // "behind first" on, this holds within each side: every photo behind sorts before every photo ahead
        // that is not on screen. The
        // pool queue below is rebuilt from this order every tick (`p.clear_queue()` then push in
        // order), so it preserves this priority among the admitted requests. When stopped, the
        // current shot's sharpness is owned by the detail tier, so a distance-0 upgrade needn't
        // outrank anything here. (Pre-F4: half the pool re-sharpened frames BEHIND a fast forward
        // browse right after a maximize → the measured 0→8→17→8 fps oscillation.)
        wanted.sort_by_key(|&(key, _)| key);
        // ── v0.8.195 (EFFICIENCY MODE, consumer 5): WHICH ASKS ARE THE GROW RE-DECODE ──────────
        //
        // A STALE-UPGRADE is an index whose cached frame still displays but whose decode bucket no
        // longer satisfies the live want — which, given a shrink keeps a strict quality superset and
        // a tier flip clears both caches outright, is precisely the post-GROW sweep
        // (`step_adaptive_res`'s "grow, stale kept for re-decode"). Those frames are already on
        // screen, image-fit upscaled and slightly soft; re-decoding the whole window to sharpen
        // them is the single most deferrable thing the fast tier does.
        //
        // CAPTURED HERE, SUPPRESSED AT THE ASK. The set is built off the classifier's own answer,
        // and the ask is filtered below beside the gesture hold and the upload backpressure — which
        // means the MARKING is untouched (`fast_want_class` still answers `Some(true)`, the entry
        // still reads stale, `pf-diag` below still reports what the prefetcher WANTS) and only the
        // DISPATCH is held. That shape is the whole L43 story for this cut: disengage and the very
        // next tick rebuilds the identical want set and re-sharpens through the ordinary path, with
        // no re-scan, no invalidation pass and no machinery to stand down. It is also why L45 does
        // not bite: nothing about the present/dedup records changes, because nothing was produced
        // and nothing was recorded.
        // (Round 2a: Power saver's cut, as it was Efficiency mode's; Balanced does not hold it.)
        let stale_upgrades: HashSet<usize> = if eff.quiet {
            wanted.iter().filter(|&&((_, (up, ..)), i)| up &&cache.get(&i).is_none_or(|e| e.rendition.source().is_none()))
                .map(|&(_, i)| i).collect()
        } else {
            HashSet::new()
        };
        let wanted: Vec<usize> = wanted.into_iter().map(|(_, i)| i).collect();
        // Churn forensics (FALCON_TICK_PROF only, ≤1 Hz): WHAT does the prefetcher still want?
        // A steady-state non-empty wanted-set = the perpetual decode loop — this names the ids.
        if !wanted.is_empty() && std::env::var_os("FALCON_TICK_PROF").is_some() {
            use std::sync::atomic::AtomicU64;
            static LAST_MS: AtomicU64 = AtomicU64::new(0);
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            if now_ms.saturating_sub(LAST_MS.load(Ordering::Relaxed)) >= 1000 {
                LAST_MS.store(now_ms, Ordering::Relaxed);
                let head: Vec<usize> = wanted.iter().take(6).copied().collect();
                log_event(&format!(
                    "pf-diag: wanted={} head={head:?} c={c} lo={lo} hi={hi} cache={} buf={} upl={}",
                    wanted.len(),
                    cache.len(),
                    buffered.len(),
                    fast.uploading.borrow().len(),
                ));
            }
        }
        // ── v0.8.179 (W4 wave 2): THE FAST TIER'S DISPATCH HOLD ─────────────────────────────────
        //
        // While `fast_hold` is in force — a stage drag, a stage zoom or a panel scroll that is the
        // newest thing the user did, and the tail of one they have not yet moved on from
        // (`support::fast_hold_engaged`) — no SPECULATIVE fast ask leaves this step. That is both
        // kinds of ask, on purpose: the pool decode below, and the RAM-L2 serve immediately after
        // this, which is not free either (it clones the resident's ~14–44 MB buffer ON THE TICK
        // THREAD, then stages it on the renderer's own queue). W3's `up=17–25/s` inside the parked
        // windows is exactly this pair, and a hold that stopped only the decodes would leave a warm
        // re-visited range refilling at full rate through the whole gesture.
        //
        // The hold leaves running workers alone. Each tick computes the windows, the meter and the
        // want list before this filter, so the log still reports the prefetcher's requests before
        // the hold is applied. On release the current tick's want list can dispatch again.
        //
        // The exemption is `support::fast_frame_exempt` — the stage's own shot, both on-screen
        // compare halves, AND the tile the hover preview is asking for — which is the SAME question
        // the two drain sites ask through `fast_frame_parked`. NOTE what that exemption can and
        // cannot mean HERE: the
        // want set is `lo..=hi` around `c`, so a compare half only has a subject at this site while
        // it falls inside the window — a half parked far outside it was never in `wanted` to begin
        // with, held or not. The PUBLISH exemption is the unconditional one (a frame in hand is a
        // frame in hand, wherever its index sits). See `support::fast_hold_engaged` for when the
        // hold is in force.
        //
        // v1.0.0-rc (FIX 2026-09-07, round X1 / F4): the hover term is UNREACHABLE at this site
        // today and it is spelled here anyway. The hover's ask is a front-push
        // (`support::pump_push_front`) that never enters this want list, so nothing about today's
        // behaviour changes — measured, not assumed: the suite is unmoved by this line. What it
        // buys is that the THREE sites of one park now ask ONE question. Round 31's record said the
        // 3 000 ms hold sat only on this want list and the 09-07 (b) field bug was that it also sat
        // at the DRAIN; leaving the two drains widened and this one narrow is the same divergence
        // one door along, waiting for the next explicit caller that reaches the pump through the
        // WINDOW rather than the front. `every_park_site_asks_the_hover_exemption` is the
        // census that freezes it.
        //
        // v0.8.179 (wave-2 tail 2): TWO reasons to hold a speculative ask, ONE exemption. The gesture
        // hold and the upload path's own backpressure are different mechanisms with different exits,
        // and they are OR-ed here rather than at either site, so neither of them can ever reach the
        // displayed set. That is the whole of verifier O-1's fix: backpressure used to be a `return`.
        // v0.8.195 (EFFICIENCY MODE, consumer 5): a THIRD reason to hold a speculative ask, OR-ed in
        // at the same place as the other two and behind the same single exemption — the displayed
        // shot and both on-screen compare halves re-sharpen after a grow whatever the posture says.
        // Three mechanisms, three exits, one `exempt` test, which is the discipline verifier O-1
        // established when backpressure stopped being a `return`.
        let askable: Vec<usize> = wanted
            .into_iter()
            .filter(|&i| {
                let is_exempt = exempt(i);
                // Nearby photos (2 November): loosens this hold only, and follows the live `c`. With
                // `open_near` 0 only `c` can pass, and `c` is already exempt, so the filter is as before.
                let let_through = lane.place(i).is_some_and(|at| at.abs_diff(here) <= open_near)
                    && shots.get(i).is_some_and(|s| s.kind != SrcKind::Heic);
                is_exempt
                    || !((support::fast_speculation_held(fast_hold, is_exempt) && !let_through)
                        || backpressured
                        || stale_upgrades.contains(&i))
            })
            .collect();
        // v0.7.7 RAM L2 (stage 1): serve any wanted frame that's still in the RAM keep-alive cache
        // FROM RAM (upload-only) instead of the decode pool, following the same preview order and
        // sharing the 2-in-flight upload budget with the pool path. A RAM-served idx is
        // NEVER queued for decode; if the budget is momentarily full it's just retried next tick
        // (still not decoded). Flag OFF → the whole window goes to the pool exactly as before. This
        // is where a backward pass over a visited range drops decode-pool work to ~0.
        let pool_wanted: Vec<usize> = if ram_l2 {
            let bucket = scrub_dim;
            let dst = Gamut::from_i32(output_gamut.load(Ordering::Relaxed) as i32);
            // §57 fix: stamp the CURRENT live tier onto every FromRam frame (L2 holds no tier tag —
            // a flip clears L2, so a served entry is live-tier now; the drain re-checks at land).
            let sup = fast_super.load(Ordering::Relaxed);
            let mut pool = Vec::with_capacity(askable.len());
            for i in askable {
                let hit = l2
                    .borrow()
                    .browsing_entry(i, bucket)
                    .filter(|e| cache.get(&i).is_none_or(|resident| {
                        if resident.rendition.rough() != e.rendition.rough() {
                            return resident.rendition.rough();
                        }
                        resident.turns != rot.effective_from(i, false)
                            || (e.rendition == crate::camera_view::Rendition::Main && resident.dim < e.dim)
                    }))
                    .map(|e| (e.rgba.clone(), e.w, e.h, e.blur.clone(), e.bw, e.bh, e.dim, e.gamut, e.rendition));
                match hit {
                    Some((rgba, w, h, blur, bw, bh, dim, gamut, rendition)) => {
                        // v0.8.117 (F12): `c` served FROM RAM is served — the frame exists, needs no
                        // decode, and is one upload slot away. Set even when the slot is momentarily
                        // full (the retry is next tick and still never decodes), because the question
                        // the derive asks is "does a frame have to be PRODUCED for c", not "has it
                        // landed yet".
                        if i == c {
                            c_serves.set(true);
                        }
                        // In RAM — never decode. Upload it if a slot is free (else retry next tick).
                        if fast.uploading.borrow().len() < MAX_FAST_INFLIGHT {
                            let job = UploadJob::FromRam {
                                ticket: fast.uploads.borrow_mut().issue(gen_now,i,crate::identity::live_id(i),shots[i].has_raw),
                                id: i, gen: gen_now, rgba, w, h, blur, bw, bh, dim, rendition,
                                // v0.8.0: composed at enqueue (L2 = unrotated). v0.8.183 (W8): from
                                // the finished image's base — an L2 resident IS a fast-tier frame.
                                turns: rot.effective_from(i, false),
                                sup, gamut, dst,
                            };
                            if upload_tx.try_send(job).is_ok() {
                                fast.uploading.borrow_mut().insert(i);
                                l2_hits.set(l2_hits.get() + 1);
                            }
                        }
                    }
                    None => pool.push(i), // not in RAM → the pool decodes it
                }
            }
            pool
        } else {
            askable
        };
        // 2026-10-28 (the cloud-only round, design 3): ON THE POOL PATH ONLY, after the RAM serve
        // (which reads no file): a photo whose preview file a worker found only in the cloud is not
        // queued again this folder, unless it is on screen (the current photo and the Compare halves
        // may download, owner answer 4). The want list, `c_serves` and the meter's count are untouched.
        // One short lock, empty at once in a local folder.
        let mut pool_wanted = pool_wanted;
        {
            let notes = cloud.lock().unwrap_or_else(|e| e.into_inner());
            if !notes.is_empty() {
                pool_wanted.retain(|&i| {
                    displayed(i)
                        || !shots.get(i).is_some_and(|s| support::cloud_noted(&notes, gen_now, i, s, support::ReadTier::Fast))
                });
            }
        }
        let (m, cv) = &*fast.pump; // v0.8.26 (§64): deref the Arc to the (Mutex, Condvar) tuple
        let mut p = m.lock().unwrap_or_else(|e| e.into_inner());
        // v0.8.111: the COSTLY-decode share of the pool, enforced HERE rather than in the workers.
        // The tick is the queue's single writer and the queue is rebuilt from scratch every tick, so
        // "enqueue at most (cap − already decoding)" IS a concurrency cap — with no worker changes
        // and no spin on a capped queue head. (`prime_jump` is the one other writer; it can only
        // ever front-push `c`, which this filter exempts at ADMISSION, and v0.8.114 gives that push
        // the same cost MARK this loop does, so it bypasses nothing.)
        //
        // v0.8.112 (R3): "already decoding" is now a FACT the pool keeps — `costly_inflight`, bumped
        // by the worker at pop — not a re-derivation from the live shot list. The old form asked
        // `shots.get(i)` about ids that may belong to the PREVIOUS folder: after a swap to a shorter
        // folder every survivor read as "not costly" and the new folder was handed a full budget on
        // top of them.
        //
        // v0.8.114 (THE RED): the displayed shot is excluded from the COUNT (here and on the perf
        // line) but NOT from the MARK. v0.8.112 filtered at the mark instead — `if i != c &&
        // is_capped(i)` below — which made the exemption PERMANENT rather than "while displayed":
        // the decode never entered `costly_inflight` at all, so it stayed invisible to the cap for
        // its whole multi-second life, long after the user had stepped off it. And `c` moves. Each
        // shot passed in a browse therefore added one unrationed, uncounted HEVC decode on top of
        // the four the cap governed — the owner's `inflight` climbing 7 → 12 → 15 with the enqueue
        // window collapsed to `win=0+0`, i.e. with at most the single index `c` enqueuable. Marking
        // on the LANE alone makes the exemption mean what it was designed to mean, and bounds the
        // steady state at `costly_prefetch_ceiling` (cap + the one exempt admission).
        //
        // v0.8.115 (DERIVE-DON'T-DECODE): …and the exempt admission is no longer PAID. Counting it
        // (v0.8.114) bounded the browse's backlog but left the cost: one ~2.4 s HEVC decode per shot
        // passed, which on this lane is the SAME full decode the detail tier is already running plus
        // a Lanczos reduction. When the detail path will serve the shot, `derive_c` is true and `c`
        // is not queued at all — the reduction is taken from the detail frame's own pixels when they
        // land (`spawn_derive_worker`), so one decode fills both tiers and the scrub cache still
        // gets its copy. `c` is still MARKED when it IS queued: the mark follows the lane, never the
        // dispatch decision.
        let mut ready = pool_wanted;
        ready.retain(|i| !p.inflight.contains(i));
        let inflight_costly = p.costly_count() - usize::from(p.costly_inflight.contains(&c));
        // 2026-10-26 (round 2a): the pause while the on-screen photo's full-resolution decode is
        // pending (`interactive_busy`) holds for everything Performance pauses for and for all of
        // Power saver (Efficiency mode's behaviour). Balanced's own rationing of a cheap window does
        // NOT pause: Balanced is the default, and holding every preview decode ahead while the user
        // steps through JPEGs would make the default browse worse than Performance's.
        let pause = interactive_busy && (!eff.engaged || eff.quiet || any_base);
        let budget = support::costly_prefetch_budget(cap_now, inflight_costly, pause);
        // v1.0.0-rc (FIX 2026-09-07, round X1 / F1): …and the DISPLAYED SET, which until this
        // round this admission could not be told about — it hand-spelled `i == c` and refused an
        // on-screen compare half as speculation on both of its arms. `displayed` is the closure
        // declared at the top of this fn (`support::displayed_shot`, the v0.8.178 six-site
        // discipline), the same term `eff_spec` above already carries; the three arms of `is_capped`
        // that are not `eff_spec` are the ones that reached this site without it.
        // A5: the ration measures its costly runway along the lane, so it is asked in places and
        // answers in places (with nothing pinned a place is the photo's index).
        let ready_at: Vec<usize> = ready.iter().filter_map(|&i| lane.place(i)).collect();
        let mut admitted = support::admit_costly_prefetch(
            &ready_at,
            here,
            |place| displayed(lane.photo(place)),
            |place| is_capped(lane.photo(place)),
            |place| is_costly(lane.photo(place)),
            support::CostlyRation { win: costly_win, budget, derive_c },
        )
        .into_iter()
        .map(|place| lane.photo(place))
        .peekable();
        // The off-lane Compare halves bypass the ration. Keep their place in the same order.
        let admitted = ready.into_iter().filter(|i| {
            lane.place(*i).is_none() || admitted.next_if_eq(i).is_some()
        });
        let mut times = crate::preview_timing::QueueTimes::take(&mut p);
        let mut deferred = std::mem::take(&mut p.deferred);
        p.clear_queue();
        for i in admitted {
            // Mark what the CAP is going to count, at the moment the tick decides it — the worker
            // then bumps the counter at pop without knowing anything about formats or shot lists.
            if is_capped(i) {
                p.costly_q.insert(i);
            }
            // The cloud-only round: nobody is looking at it, so its worker reads its file only if it
            // is on this device (`main.rs::run_fast_job_with`). The photos on screen may download.
            if !displayed(i) {
                p.local_only_q.insert(i);
            }
            p.queue.push_back(i);
        }
        // A separate first picture can be in transit while another worker
        // still owes us the proper size. Keep that subscription through upload.
        deferred.retain(|i,job| p.queue.contains(i) || ((buffered.contains(i)
            || fast.uploading.borrow().contains(i)) && (job.request.sharing_bands() || job.request.has_output())));
        p.deferred = deferred;
        fast.camera.schedule_queue(&p.queue, &p.inflight, &cache);
        if let Some(times) = times.as_mut() { times.rebuilt(&p.queue); }
        p.times = times;
        if !p.queue.is_empty() {
            cv.notify_all();
        }
    }
}

/// v0.3.51 zoomed detail-window: how many full-res frames AHEAD the widened (zoomed) window
/// spans — the VRAM detail budget's true capacity minus current + behind + one slack, clamped.
/// A window larger than the budget can hold would decode frames straight into eviction (the
/// floor-budget churn — see PLAN §39.0 finding A1), so this is capacity-honest, floor 1.
pub(crate) fn zoomed_detail_ahead(detail_budget: u64, est_frame_bytes: u64) -> usize {
    let frames = (detail_budget / est_frame_bytes.max(1)) as usize;
    frames.saturating_sub(3).clamp(1, DETAIL_AHEAD_ZOOM_MAX)
}

/// v0.7.9 (§60 Lever 2): fold one landing into the recent-landing-rate EWMA (landings/second),
/// called once per `c != pc` transition from the inter-landing `gap_s`. `gap_s` is floored at 1 ms
/// so two same-instant landings can't divide by zero. Smoothing `NAV_RATE_ALPHA` = 0.5 → within
/// ~3 landings the estimate is >87% converged to the current rhythm (and a run of long-gap landings
/// pulls it back below threshold within ~3), the spec's "steady state within ~3 landings".
pub(crate) fn nav_rate_update(prev: f32, gap_s: f32) -> f32 {
    let inst = 1.0 / gap_s.max(0.001);
    NAV_RATE_ALPHA * inst + (1.0 - NAV_RATE_ALPHA) * prev
}

/// v0.7.9 (§60 Lever 2): should the DETAIL neighbor burst (the ahead/behind window + compare's
/// `(b+1)` lookahead) fire this settle? It is deferred ONLY during an active browse rhythm — the
/// scrub → micro-pause → scrub cadence whose every ≥SETTLE_MS pause would otherwise fire c + 3-ahead
/// + 1-behind 179 MB decodes that collide with the next scrub burst. The burst fires when:
///   • `!detail_sched` — flag OFF: byte-identical to the pre-v0.7.9 settle-only rule; OR
///   • `zoom_sharp` — zoomed always-sharp browse is PACED by this tier (§43), so its window is the
///   display path and must never be starved; OR
///   • `nav_rate < rate_threshold` — a slow tap-tap-inspect rhythm (≥~0.5 s/landing) stays under 2/s;
///   a scrub/hold rhythm sits well over → deferred; OR
///   • `extended_still` — 2×SETTLE_MS of genuine stillness: deceleration precedes a real stop, so a
///   stop still lands pre-warmed even after the rhythm deferred the burst mid-scrub.
pub(crate) fn allow_detail_neighbors(
    detail_sched: bool,
    zoom_sharp: bool,
    nav_rate: f32,
    rate_threshold: f32,
    extended_still: bool,
) -> bool {
    !detail_sched || zoom_sharp || nav_rate < rate_threshold || extended_still
}

/// Full-size neighbours in the single photo view. Preparation follows travel and
/// the two halves of the bar stay in list order. Keep the same pinned order for
/// requests, retention and counting, including a current photo between two pins.
pub(crate) struct SharpWindow {
    order: crate::review_pin::Order,
    current: usize,
    len: usize,
    backwards: bool,
    pub(crate) earlier: usize,
    pub(crate) later: usize,
}

impl SharpWindow {
    pub(crate) fn new(current: usize, len: usize, dir: i32, lead: usize, trail: usize, room: usize) -> Self {
        let order = crate::review_pin::current();
        let lane = order.lane(current, len);
        let here = lane.here();
        let backwards = dir < 0;
        let (earlier, later) = if backwards { (lead, trail) } else { (trail, lead) };
        let mut earlier = earlier.min(here);
        let mut later = later.min(lane.len().saturating_sub(here + 1));
        if let Some(seam) = crate::library_open::seam() {
            let same_stretch = |at| (lane.photo(at) < seam) == (current < seam);
            earlier = (1..=earlier).take_while(|k| same_stretch(here - k)).count();
            later = (1..=later).take_while(|k| same_stretch(here + k)).count();
        }
        let (leading, trailing) = if backwards { (&mut earlier, &mut later) } else { (&mut later, &mut earlier) };
        *leading = (*leading).min(room);
        *trailing = (*trailing).min(room - *leading);
        Self { order, current, len, backwards, earlier, later }
    }

    pub(crate) fn lane(&self) -> crate::review_pin::Lane<'_> {
        self.order.lane(self.current, self.len)
    }

    fn neighbours(&self) -> impl Iterator<Item = usize> + '_ {
        let lane = self.lane();
        let here = lane.here();
        let (lead, trail) = if self.backwards { (self.earlier, self.later) } else { (self.later, self.earlier) };
        (1..=lead).map(move |k| if self.backwards { here - k } else { here + k })
            .chain((1..=trail).map(move |k| if self.backwards { here + k } else { here - k }))
            .map(move |at| lane.photo(at))
    }

    pub(crate) fn contains(&self, i: usize) -> bool {
        self.order.steps(self.current, i).is_some_and(|d| d >= -(self.earlier as i64) && d <= self.later as i64)
    }
}

/// 6b) full-res-first prefetch: keep a small window of full-res frames hot (current + `det_ahead`
/// in the nav direction + `det_behind` opposite, plus both compare halves) so stepping lands on an
/// already-decoded full-res frame. The single full-res worker takes the nearest uncached one.
/// G2: `wanted` is ordered c-first and `find` takes the FIRST unsatisfied entry, so a neighbor is
/// never dispatched while c itself still needs decoding — the head-of-line gate at the source. The
/// residual case (a neighbor already in flight when the user jumps) is handled by the worker's
/// jump-away abandon (pre-decode + post-decode checkpoints; `skipped` marker).
pub(crate) fn step_prefetch_detail(
    c: usize,
    len: usize,
    now: Instant,
    det_ahead: usize,
    det_behind: usize,
    // v0.8.182 (2026-08-13 owner report): the CEILING ON THE WANT LIST, computed once by the caller
    // from the same budget and frame estimate the window is sized
    // from. The window terms above say what the tier would LIKE; this says what the cache can
    // actually retire, and the truncate below is where those two are reconciled — see it for why a
    // single frame of disagreement is a livelock rather than a slow tier.
    wanted_cap: usize,
    zoom_sharp: bool, // §43: zoomed always-sharp browse — the prefetch must keep feeding mid-scrub
    costly_c: bool, // v0.8.123 (I2): `c`'s LANE PRIOR — the shared gate's fourth term
    scrubbing: &RefCell<bool>,
    film_dragging: &Cell<bool>,
    last_motion: &RefCell<Instant>,
    det_busy: &AtomicBool,
    nav_dir: &Cell<i32>,
    // v0.8.30 (§64): the detail-tier subsystem — this fn reads `detail.cache` (the un-want filter),
    // `detail.failed` (the retry-storm skip), and `detail.uploading` (the in-flight shadow). Was three
    // separate &-params (detail, det_failed, det_uploading).
    detail: &DetailTier,
    compare: &Cell<bool>,
    cmp_a_idx: &Cell<usize>,
    cmp_b_idx: &Cell<usize>,
    det_sent: &RefCell<HashSet<usize>>,
    // v0.8.115 (DERIVE-DON'T-DECODE): `(idx, derive)`. `derive` asks the detail worker to hand its
    // decoded master to the derive worker so the fast tier's frame for this shot is REDUCED from it
    // instead of decoded. It is only ever set for `c`, and only when the tick suppressed that same
    // shot's fast decode this tick (`derive_c`) — the two are one decision, made once, so a
    // suppressed decode can never fail to be replaced and a derive can never run alongside one.
    // 2026-10-28 (the cloud-only round): `(idx, derive, local_only)` — `local_only` = nobody is looking
    // at it (not `support::detail_frame_explicit`), so the worker reads its file only if it is on
    // this device.
    req_tx: &Sender<crate::photo_flight::SharpRequest>,
    // v0.8.115: the tick's suppression decision, forwarded (see `req_tx`). v0.8.116 (R5): it is the
    // NARROWED ask now — [`support::derive_ask`], the suppression MINUS the shots whose scrub frame is
    // already banked. The suppression itself is unchanged and still computed once (a shot whose fast
    // frame already serves is not in the prefetch's want list either, so the two agree by
    // construction); this is only about not paying the master copy for a frame nobody needs.
    derive_ask: bool,
    det_last_nav: &Cell<(usize, Instant, bool)>,
    // v0.7.9 (§60 Lever 2): the flag gating the velocity-scaled burst (OFF = old settle-only rule),
    // and the recent-landing-rate EWMA it consults (folded on each landing below).
    detail_sched: bool,
    det_nav_rate: &Cell<f32>,
    // RAM restore shares the normal detail lane and its single upload slot.
    gen_now: u64,
    // The FULL-RES tier's live target — the same atomic its worker reads per job, so what this step
    // accepts from RAM and what that worker would have decoded are one number, not two.
    ddim: u32,
    // The live RAM setting, including platform policy.
    l2_full_res: bool,
    l2: &RefCell<L2Store>,
    l2_hits: &Cell<u32>,
    output_gamut: &AtomicU32,
    // The develop-config token stamped onto the RAM-served frame, read here exactly as the worker
    // reads it — a gamut / res-limit / RAW-mode switch bumps it and the drain drops the frame.
    det_epoch: &AtomicU64,
    upload_tx: &std::sync::mpsc::SyncSender<UploadJob>,
    // v0.8.0: composes the RAM-served frame's display turns at enqueue (L2 bytes are unrotated).
    rot: &RotState,
    // ── v0.8.172 (G9): THE SETTINGS SHEET'S PUBLISH PACE, APPLIED AT ENQUEUE ────────────────────
    // A RAM serve stages ~19.7 MB on Slint's own queue exactly as a decoded full-res frame does — it
    // skips the DECODE, not the staging — and v0.8.170 routed it around `step_upload_detail`, which
    // is where that pace lives. So a browse with Settings open could stage one every tick, straight
    // past the live scroll-jank thread's own protection. These two are the same terms that step
    // reads; `support::full_res_publish_paced` is the one predicate both call, so they cannot drift.
    //
    // v0.8.176 (W2): RENAMED from `settings_throttle`, because it is no longer only the sheet. The
    // caller composes the answer and hands it down. (A parameter still called `settings_throttle`
    // while carrying a drag gesture is the name-vs-bytes class this ledger keeps re-learning.)
    //
    // v0.8.178 (W4): and it is `support::PublishGate` now — three values, because this step is where
    // BOTH of the round's holds land. `Park` holds the RAM serve at the publish gate below (the same
    // rule `step_upload_detail` applies to a decoded frame), and it also holds the DISPATCH: W3
    // measured the runway refill feeding 48 MP decodes to nvJPEG on the render GPU right through the
    // owner's zoom-drag, and no publish pace touches that at all.
    gate: support::PublishGate,
    last_publish: &Cell<Option<Instant>>,
    // v1.0.0-rc (FIX 2026-09-07, round X2 / F1): the index §43's advance gate is blocked on, or
    // `-1`. This step runs AFTER the two browse steps in the tick, so it reads THIS tick's answer.
    // It reaches both of the holds below: the RAM serve's publish gate and the dispatch hold — the
    // ask for the awaited frame must leave under `Park` too, or the browse would be stopped on a
    // frame nothing is allowed to go and get.
    det_awaited: &AtomicI64,
    // 2026-10-28 (the cloud-only round, design 3): the workers' notes, and what this tier reads for a
    // shot (the RAW in RAW mode). A noted neighbour is passed over; the photos on screen and the
    // frame a blocked browse waits for are not.
    shots: &[Shot],
    raw_mode: bool,
    cloud: &support::CloudNotes,
) {
    // v1.0.0-rc (round X2 / F1): one read per call — both holds below answer from one value.
    let awaited = det_awaited.load(Ordering::Relaxed);
    // The CURRENT shot's full-res is requested IMMEDIATELY on landing; only the NEIGHBOR prefetch
    // waits for SETTLE_MS of stillness. (v0.3.33 settle-gated the whole list to stop rapid
    // tap/wheel stepping firing a 45 MP decode per shot passed — the measured tick-meltdown — but
    // gating the current shot too added 150 ms to EVERY stop: the "full-res got slower" regression,
    // v0.3.34. One in-flight decode per landing is the pre-v0.3.33 cost and is fine; it's the
    // neighbor churn + the giant single-tick uploads that melted the loop, and both stay fixed.)
    //
    // v0.3.56 refinement — HELD-WHEEL suppression (the G7 lesson, detail-tier edition): arrow
    // holds set `scrubbing` and are gated above, but wheel-driven rapid navs never set it — so a
    // wheel HOLD fired one 45 MP decode per landing (user session 2026-07-06: 166 starts / 130
    // publishes in 31 s of scrubbing, each publish ~90 MB of staging on the shared upload thread,
    // starving the fast frames the scrub actually shows). Track the gap between landings: a
    // landing within SETTLE_MS of the previous one is part of a hold — its full-res waits for
    // the settle like the neighbors do. A tap from stillness keeps the v0.3.34 immediate fire.
    {
        let (pc, pt, _) = det_last_nav.get();
        if c != pc {
            detail.refused.borrow_mut().clear();
            let gap = now.duration_since(pt);
            let rapid = gap < Duration::from_millis(SETTLE_MS);
            det_last_nav.set((c, now, rapid));
            // v0.7.9 (Lever 2): fold this landing into the rate EWMA. ALWAYS updated (cheap; keeps
            // the A/B signal warm) — only the NEIGHBOR gate below consults it, and only when the flag
            // is on, so an OFF build stays byte-identical.
            det_nav_rate.set(nav_rate_update(det_nav_rate.get(), gap.as_secs_f32()));
        }
    }
    // §43 zoomed always-sharp: an active browse in this mode is PACED BY this tier (the scrub
    // clock is rate-capped to the full-res decode rate), so the scrub/settle gates that protect
    // the fast tier from 45 MP decode churn must NOT starve it — mid-hold, c + the zoomed window
    // stay wanted (c-first) and the single worker chases nearest-first at exactly the paced rate
    // (one decode per landing IS the budget; jump-away abandon still covers seeks).
    let scrubbing_now = *scrubbing.borrow();
    let dragging = film_dragging.get();
    let busy = det_busy.load(Ordering::Relaxed);
    let elapsed_ms = now.duration_since(*last_motion.borrow()).as_millis() as u64;
    // v0.8.123 (I2): this outer gate WAS a hand-mirrored copy of `detail_tier_gated`
    // (`(!scrubbing || zoom_sharp) && !dragging`). It reads the shared predicate now, so the tier's
    // standing gate and its own dispatch predicate below cannot say different things about the same
    // hold — the v0.8.114 one-predicate rule, applied to the last copy of it. On a cheap lane the
    // expression is byte-identical to what it replaced; on a costly key-hold it OPENS, which is what
    // lets `detail_c_dispatch` answer `AtSettle` (defer through the hold, dispatch at the stop)
    // instead of the tier never being consulted at all.
    if !support::detail_tier_gated(scrubbing_now, zoom_sharp, dragging, costly_c) && len > 0 && !busy {
        let settled = zoom_sharp || elapsed_ms >= SETTLE_MS;
        let dir = nav_dir.get() as i64;
        // v0.8.114 (V2): the borrows move ABOVE the want-list build so `c`'s absence can be asked
        // before it is pushed. The `find` below applies the identical four-way exclusion, so gating
        // the push on it changes no outcome — it just lets the ONE shared predicate
        // (`support::detail_c_dispatch`, which the tick's interactive duck also reads) own the
        // decision instead of a hand-mirrored copy of it.
        let dcache = detail.cache.borrow(); // v0.8.30 (§64): local Ref guard (was `let detail = detail.borrow()`)
        let failed = detail.failed.borrow();
        let refused = detail.refused.borrow();
        let epoch = det_epoch.load(Ordering::Relaxed);
        // A frame mid-upload (on the U1 thread) or decoded-but-still-queued (det_sent) is in
        // NEITHER the cache NOR det_busy — without skipping both, the idle worker re-decoded the
        // same shot 2–4× during its ~0.2 s upload window (v0.3.34 boot log: "#0 decode start" ×3).
        let pending_id = detail.uploading.get();
        let sent = det_sent.borrow();
        let c_absent = !dcache.contains_key(&c)
            && !failed.contains(&c) && !refused.contains_key(&(c, epoch))
            && Some(c) != pending_id
            && !sent.contains(&c);
        let mut wanted: Vec<usize> = Vec::with_capacity(det_ahead + det_behind + 1);
        if support::detail_c_dispatch(
            scrubbing_now,
            zoom_sharp,
            dragging,
            costly_c,
            busy,
            det_last_nav.get().2,
            elapsed_ms,
            c_absent,
        ) == support::DetailCDispatch::Now
        {
            wanted.push(c); // the on-screen frame first — immediate on a tap-from-stillness
        }
        if settled {
            // c-CLASS (unchanged): compare's two on-screen halves ARE displayed frames, so they
            // decode on every settle exactly like `c` — never part of the deferred neighbor burst.
            let cmp = compare.get();
            let b = cmp_b_idx.get().min(len - 1);
            if cmp {
                wanted.push(cmp_a_idx.get().min(len - 1));
                wanted.push(b);
            }
            // NEIGHBOR CLASS (v0.7.9 Lever 2): the ahead/behind window + compare's (b+1) LOOKAHEAD.
            // During a scrub rhythm a micro-pause DEFERS these — decoding ONLY c (and the on-screen
            // compare halves) — so their 179 MB uploads stop colliding with the next scrub burst; the
            // full window waits for 2×SETTLE_MS of genuine stillness (a real stop still lands
            // pre-warmed, since deceleration precedes it). zoom_sharp + flag-OFF bypass the deferral.
            let extended_still =
                now.duration_since(*last_motion.borrow()) >= Duration::from_millis(2 * SETTLE_MS);
            if allow_detail_neighbors(
                detail_sched, zoom_sharp, det_nav_rate.get(), NAV_RATE_THRESHOLD, extended_still,
            ) {
                // Both views follow the active list. The single view shares its target with the sharp bar.
                if cmp {
                    // Compare also protects both halves and cannot step across a two-stretch seam.
                    let order = crate::review_pin::current();
                    let on = |from: usize, steps: i64| crate::review_pin::next_photo(len, from, steps, order.list()).to;
                    wanted.push(on(b, 1));
                    wanted.extend((1..=det_ahead).map(|k| on(c, dir * k as i64)));
                    wanted.extend((1..=det_behind).map(|k| on(c, -dir * k as i64)));
                } else {
                    let window = SharpWindow::new(c, len, nav_dir.get(), det_ahead, det_behind, wanted_cap);
                    wanted.extend(window.neighbours());
                }
            }
        }
        // ── v0.8.182 (2026-08-13 owner report): THE LIST IS CAPPED WHERE IT IS BUILT ─────────────
        //
        // **THE INVARIANT: `wanted` ⊆ what the cache can hold, enforced HERE — so every future
        // wanted-list addition inherits it.** That is the whole reason the truncate sits at the end
        // of the build rather than inside any one of the pushes above: this list has grown four
        // times (compare's two halves, the `(b+1)` lookahead, the zoomed window, the idle-deepened
        // window) and each addition was reasoned about against the WINDOW, which the caller sizes,
        // and not against the CACHE, which the drain sizes. The 2026-08-13 owner report is what
        // that gap costs when the two disagree by a single frame: the drain's LRU evicts a
        // still-wanted frame on every insert, the `find` below re-asks it on the very next tick,
        // and the tier settles into a decode → publish → evict → re-ask cycle that never converges
        // — twelve 45 MP ids, ~9 publishes/s, ~1.6 GB/s of staging, for as long as the user stays
        // there. It is byte-for-byte the fast tier's v0.3.56 ping-pong, and that tier's comment has
        // carried the lesson since; this tier re-created it anyway, which is the argument for a
        // structural cap over a second careful reading.
        //
        // Truncation is SAFE HERE and would not be anywhere else, because the list is
        // PRIORITY-ORDERED: `c`, the two on-screen compare halves, the `(b+1)` lookahead, then the
        // ahead run nearest-first, then behind. What it sheds is exactly the least valuable
        // speculative tail. Above the `if settled` block it would miss the neighbour class it
        // exists for; below the `find` it would not bind at all.
        // v0.8.183 (W11): …and it counts PHOTOGRAPHS, not pushes. `c` and half A are one photograph
        // in the ordinary compare state and each gets its own push; `(b+1)` is usually inside the
        // ahead run; and the end-of-folder clamps collapse a whole tail onto one index. A cap of N
        // entries was therefore a cap of fewer than N frames — safe in the conservative direction,
        // but it silently shortened the runway the budget paid for and left the cap's arithmetic
        // un-checkable against the cache it is derived from. In place, first-occurrence-wins, so the
        // priority order this truncate depends on is untouched.
        let mut distinct = 0usize;
        for k in 0..wanted.len() {
            if !wanted[..distinct].contains(&wanted[k]) {
                wanted[distinct] = wanted[k];
                distinct += 1;
            }
        }
        wanted.truncate(distinct);
        wanted.truncate(wanted_cap.max(1)); // even a zero-neighbour zoom budget serves the displayed photo
        // The cloud-only round: one short lock over the find. A noted neighbour is moved past (not
        // latched, so a later download outside Falcon brings it back with its note); the explicit
        // set keeps its ask.
        let notes = cloud.lock().unwrap_or_else(|e| e.into_inner());
        let tier = support::ReadTier::Detail { raw_mode };
        let cloud_held = |i: usize| {
            !notes.is_empty()
                && !support::detail_frame_explicit(
                    i,
                    support::displayed_shot(i, c, compare.get(), cmp_a_idx.get(), cmp_b_idx.get(), len),
                    awaited,
                )
                && shots.get(i).is_some_and(|s| support::cloud_noted(&notes, gen_now, i, s, tier))
        };
        let next = wanted.iter().copied().find(|i| {
            !dcache.contains_key(i)
                && !failed.contains(i) && !refused.contains_key(&(*i, epoch))
                && Some(*i) != pending_id
                && !sent.contains(i)
                && !cloud_held(*i)
        });
        drop(notes);
        drop(sent);
        if next.is_none() { detail.deferred.clear(); }
        if let Some(next) = next {
            // The detail tier restores its own upload payload, including developed RAW. Only an
            // eligible HEIC master can serve across tiers, and only when the RAW partner is not requested.
            if l2_full_res {
                let epoch = det_epoch.load(Ordering::Relaxed);
                let turns = rot.effective(next);
                let store = l2.borrow();
                let developed = store.developed(next, epoch).filter(|frame| {
                    !matches!(frame.pixels.as_ref(), l2::DevelopedPixels::SourceYuv(..)) || !support::yuv_refused(gen_now, next, support::YuvRequest::Detail(epoch))
                });
                let hit = if let Some(frame) = developed {
                    Some((frame.w, frame.h, UploadJob::DevelopedFromRam {
                        ticket: Default::default(),
                        id: next, gen: gen_now, frame: frame.clone(), turns, started: Instant::now(),
                    }))
                } else if !raw_mode && support::heic_one_decode() {
                    store.get(next, ddim).filter(|e| {
                        l2::full_res_serves(e.master, e.epoch, e.dim, e.w.max(e.h), ddim, epoch)
                    }).map(|e| (e.w, e.h, UploadJob::DetailFromRam {
                        ticket: Default::default(),
                        id: next, gen: gen_now, epoch: e.epoch, rgba: e.rgba.clone(),
                        w: e.w, h: e.h, gamut: e.gamut,
                        dst: Gamut::from_i32(output_gamut.load(Ordering::Relaxed) as i32),
                        turns, started: Instant::now(),
                    }))
                } else {
                    None
                };
                drop(store);
                if let Some((w, h, mut job)) = hit {
                    // A full slot or a publish hold only delays the upload.
                    if pending_id.is_some() { return; }
                    let displayed =
                        support::displayed_shot(next, c, compare.get(), cmp_a_idx.get(), cmp_b_idx.get(), len);
                    if support::full_res_publish_held(
                        gate,
                        support::detail_frame_explicit(next, displayed, awaited),
                        last_publish.get().map(|prev| now.duration_since(prev)),
                    ) {
                        return;
                    }
                    match &mut job {
                        UploadJob::DetailFromRam { ticket,.. } | UploadJob::DevelopedFromRam { ticket,.. } => {
                            *ticket = detail.uploads.borrow_mut().issue(gen_now,next,crate::identity::live_id(next),shots[next].has_raw);
                        }
                        _ => unreachable!(),
                    }
                    let from_developed = matches!(job, UploadJob::DevelopedFromRam { .. });
                    if upload_tx.try_send(job).is_ok() {
                        detail.uploading.set(Some(next));
                        l2_hits.set(l2_hits.get() + 1);
                        // v0.8.172 (G9): stamp the pace's clock, exactly as `step_upload_detail`
                        // stamps EVERY publish including the displayed shot's. Without this a stream
                        // of RAM serves would never advance the clock the gate reads, so the gate
                        // would be armed against a browse it could never actually pace.
                        last_publish.set(Some(now));
                        if from_developed {
                            log_event(&format!("full-res #{next}: {w}×{h} restored from RAM (no decode)"));
                        } else {
                            log_event(&support::full_res_from_l2_line(next, w, h));
                        }
                    }
                    return;
                }
            }
            // ── v0.8.178 (W4): THE DISPATCH HOLD ────────────────────────────────────────────────
            //
            // W3's reason #3, and the one the publish pace could not reach: while the user drags or
            // zooms, this line keeps handing 48 MP decodes to nvJPEG ON THE RENDER GPU (measured:
            // inflight to 18, 60–180 ms of GPU each), and the owner's "first 1–5 s" window IS the
            // runway refill — smoothness returns exactly when `dec` reaches 0. Pacing the publish
            // slows how often a frame crosses to the upload thread; it does nothing about the GPU
            // time already committed upstream of it.
            //
            // So while the gate answers `Park`, a SPECULATIVE ask simply is not sent this tick. It is
            // not cancelled and nothing is remembered: `wanted` is rebuilt from scratch every tick,
            // so the identical ask leaves the moment the gate opens. The exemptions are the ones this
            // step already knows how to name — the displayed shot, and in compare both on-screen
            // halves, which decode on every settle exactly like `c`. `step_upload_roi` never comes
            // through here at all (zoomed-pan tiles ARE the displayed content), and the fast tier is
            // deliberately out of scope: fast frames are the browse currency.
            //
            // v0.8.178 (W4 TAIL): the exemption is `support::displayed_shot` at all four of the
            // DETAIL tier's holding sites — and, since v0.8.179, at the fast tier's two as well —
            // and it CLAMPS the compare indices exactly as the want-list build above does. A stale
            // half index after a folder that got shorter would otherwise name a frame the tier asks
            // for under one spelling and holds under another.
            //
            // v1.0.0-rc (FIX 2026-09-07, round X2 / F1): …and the exemption is
            // `support::detail_frame_explicit` at all four of them, because the FRAME A BLOCKED
            // ALWAYS-SHARP BROWSE IS WAITING FOR is explicit work that no on-screen test can see.
            // The ask has to leave under `Park` as much as the publish has to go out: a browse
            // stopped on a frame the app is not allowed to go and fetch is stopped for the whole
            // gesture, which is the B1 clamp with no upper bound at all.
            let displayed =
                support::displayed_shot(next, c, compare.get(), cmp_a_idx.get(), cmp_b_idx.get(), len);
            if support::speculative_dispatch_held(
                gate,
                support::detail_frame_explicit(next, displayed, awaited),
            ) {
                return;
            }
            let explicit = support::detail_frame_explicit(next, displayed, awaited);
            if !detail.deferred.ready((gen_now,next,ddim,epoch),work_room::Priority::frame(next == c,explicit)) {
                return;
            }
            det_busy.store(true, Ordering::Relaxed); // set busy BEFORE send (no lost-wakeup)
            det_sent.borrow_mut().insert(next);
            // v0.8.115: ask for the derive only for the DISPLAYED shot, and only when this tick's
            // `step_prefetch_fast` actually suppressed its decode. A neighbour (or a compare half)
            // still gets its own fast decode through the normal rationed path, so the derive can
            // never quietly become a second, unbudgeted producer of frames nobody asked for.
            // v0.8.116 (R5): `derive_ask` has already dropped the case where the scrub frame is
            // banked and serving — the detail worker's ~52 ms master copy is paid only when the
            // frame it produces is one the fast tier actually wants.
            //
            // v0.8.143 (B1): and if the sole detail worker has died, put BOTH of the above back.
            // Dequeue clears the matching `det_sent` mark. A list landing moves or clears it even
            // if the worker drops a revoked request without a reply. The worker clears `det_busy`
            // on every exit, including that drop. An unchecked failed send here latches this shot
            // un-requestable AND — since `det_busy` is a v0.8.142 ACTIVE term, and no worker will
            // ever run to clear it — pins the tick at FULL for the session.
            //
            // v0.8.178 (W4 tail): this comment used to say `det_busy` "clears only when one is
            // drained", which is not what the code does and is dangerous in the direction that
            // matters — a reader who believed it would conclude that the drain bound above can wedge
            // the detail tier by not draining, and would go and weaken the bound. The tick never
            // clears this flag at all.
            // The cloud-only round: the same explicit set the hold above asks, so a neighbour's file
            // is read only if it is on this device.
            let local_only = !support::detail_frame_explicit(next, displayed, awaited);
            let ticket = detail.requests.borrow_mut().issue(gen_now, next, crate::identity::live_id(next), shots[next].has_raw);
            let preview = (derive_ask && next == c).then(|| detail.previews.borrow_mut()
                .issue(gen_now,next,crate::identity::live_id(next),shots[next].has_raw));
            let request = crate::photo_flight::SharpRequest { deferred: detail.deferred.clone(), place: next, local_only, ticket, preview };
            send_or_rollback(req_tx, request, ReqLane::Detail, || {
                det_sent.borrow_mut().remove(&next);
                det_busy.store(false, Ordering::Relaxed);
            });
        }
    }
}

#[cfg(test)]
mod momentum_tests {
    use super::*;

    /// Drive `momentum_split_ahead` over `ticks` 16ms ticks, advancing the shot every `step_ms`
    /// (0 = never). Returns the committed ahead-share each tick.
    fn run(step_ms: u64, ticks: u64, moving: bool, gen: u64) -> Vec<f32> {
        let base = Instant::now();
        let vel_gen = Cell::new(u64::MAX);
        let vel_c = Cell::new(usize::MAX);
        let vel_t = Cell::new(base);
        let scrub_vel = Cell::new(0.0f32);
        let split = Cell::new(0.5f32);
        let mut c = 1000usize;
        let mut next = step_ms;
        let mut out = Vec::new();
        for i in 0..ticks {
            let ms = i * 16;
            if step_ms > 0 && ms >= next {
                c += 1;
                next += step_ms;
            }
            let now = base + Duration::from_millis(ms);
            out.push(momentum_split_ahead(
                now, c, gen, moving, &vel_gen, &vel_c, &vel_t, &scrub_vel, &split,
            ));
        }
        out
    }

    fn distinct(tail: &[f32]) -> std::collections::HashSet<i32> {
        tail.iter().map(|&f| (f * 1000.0).round() as i32).collect()
    }

    /// The v0.3.67 review case (P2-updated): a steady ~2 fps scrub must NOT dither the split bucket —
    /// the deadband keeps it pinned at the 2:1 rest default (a mild forward bias at 2 fps stays inside
    /// DEADBAND, so it never leaves BASE_AHEAD=0.67 until the scrub is brisk ~3+ fps).
    #[test]
    fn steady_moderate_scrub_does_not_dither() {
        let h = run(500, 200, true, 1); // 500ms/step = 2 fps
        let d = distinct(&h[150..]);
        assert_eq!(d.len(), 1, "2 fps scrub dithered the split: {d:?}");
        assert_eq!(*d.iter().next().unwrap(), 670, "2 fps holds the 2:1 default (0.67)");
    }

    /// A brisk forward scrub → a strong, STABLE forward share (biased and not dithering).
    #[test]
    fn fast_scrub_biases_forward_and_holds() {
        let h = run(80, 220, true, 1); // ~12 fps
        let d = distinct(&h[170..]);
        assert_eq!(d.len(), 1, "fast scrub dithered: {d:?}");
        assert!(*d.iter().next().unwrap() >= 700, "fast forward scrub biases ahead");
    }

    /// A folder swap (new gen) drops the previous folder's bias immediately → back to the 2:1 default.
    #[test]
    fn folder_swap_resets_to_default() {
        let base = Instant::now();
        let vel_gen = Cell::new(u64::MAX);
        let vel_c = Cell::new(usize::MAX);
        let vel_t = Cell::new(base);
        let scrub_vel = Cell::new(0.0f32);
        let split = Cell::new(0.5f32);
        let mut c = 500;
        for i in 0..120u64 {
            if i % 5 == 0 {
                c += 1;
            }
            let now = base + Duration::from_millis(i * 16);
            momentum_split_ahead(now, c, 1, true, &vel_gen, &vel_c, &vel_t, &scrub_vel, &split);
        }
        assert!(split.get() > 0.6, "forward-biased before swap: {}", split.get());
        let now = base + Duration::from_millis(120 * 16);
        let s = momentum_split_ahead(now, 3, 2, true, &vel_gen, &vel_c, &vel_t, &scrub_vel, &split);
        assert_eq!((s * 10.0).round() as i32, 7, "folder swap resets to the 2:1 default: {s}");
    }

    /// A single distant jump (thumb click, |Δc| > JUMP_MAX) is a seek, not velocity → holds the default.
    #[test]
    fn distant_jump_injects_no_velocity() {
        let base = Instant::now();
        let vel_gen = Cell::new(u64::MAX);
        let vel_c = Cell::new(usize::MAX);
        let vel_t = Cell::new(base);
        let scrub_vel = Cell::new(0.0f32);
        let split = Cell::new(0.5f32);
        momentum_split_ahead(base, 100, 1, true, &vel_gen, &vel_c, &vel_t, &scrub_vel, &split);
        let s = momentum_split_ahead(
            base + Duration::from_millis(16), 300, 1, true, &vel_gen, &vel_c, &vel_t, &scrub_vel,
            &split,
        );
        assert_eq!((s * 10.0).round() as i32, 7, "a distant jump holds the 2:1 default: {s}");
    }

    /// After a biased scrub STOPS (moving=false), the share relaxes back to the 2:1 rest default.
    #[test]
    fn stop_relaxes_to_default() {
        let base = Instant::now();
        let vel_gen = Cell::new(u64::MAX);
        let vel_c = Cell::new(usize::MAX);
        let vel_t = Cell::new(base);
        let scrub_vel = Cell::new(0.0f32);
        let split = Cell::new(0.5f32);
        let mut c = 500;
        for i in 0..120u64 {
            if i % 5 == 0 {
                c += 1;
            }
            let now = base + Duration::from_millis(i * 16);
            momentum_split_ahead(now, c, 1, true, &vel_gen, &vel_c, &vel_t, &scrub_vel, &split);
        }
        assert!(split.get() > 0.6, "biased before stop");
        // stop: no shot change, moving=false — decays to symmetric within ~1s.
        let mut last = split.get();
        for i in 120..200u64 {
            let now = base + Duration::from_millis(i * 16);
            last = momentum_split_ahead(now, c, 1, false, &vel_gen, &vel_c, &vel_t, &scrub_vel, &split);
        }
        assert_eq!((last * 10.0).round() as i32, 7, "stopped scrub relaxes to the 2:1 default: {last}");
    }
}

#[cfg(test)]
mod prefetch_priority_tests {
    use super::*;

    /// F4: a FRESH-MISSING frame (no cache entry — the stage shows blur there) must out-prioritise a
    /// STALE-UPGRADE (already displaying, merely soft), even when the upgrade is far nearer. This is
    /// the exact case that oscillated fps right after a first maximize.
    #[test]
    fn fresh_missing_outranks_upgrade_even_when_farther() {
        let c = 100;
        let missing_far = fast_prefetch_key(110, c, false, false, 10, (40, 10));
        let upgrade_near = fast_prefetch_key(101, c, true, false, 1, (40, 10));
        assert!(missing_far < upgrade_near, "fresh-missing@10 must sort before upgrade@1");
    }

    /// Within each class, aim for the nearest photo on each side. Break equal fractions by size.
    #[test]
    fn within_a_class_nearest_first() {
        let c = 100;
        let key = |i: usize, up| fast_prefetch_key(i, c, up, false, i.abs_diff(c), (40, 10));
        assert!(key(102, false) < key(110, false));
        assert!(key(101, true) < key(130, true));
        assert!(key(104, false) < key(99, false));
        assert!(key(99, false) < key(105, false));
    }

    /// Sorting a mixed set preserves the missing-frame priority as well as the cache-bar order.
    #[test]
    fn mixed_set_partitions_missing_then_upgrades() {
        let c = 50;
        let mut items = vec![(60usize, true), (48, false), (51, true), (55, false), (50, false)];
        items.sort_by_key(|&(i, up)| fast_prefetch_key(i, c, up, i == c, i.abs_diff(c), (40, 10)));
        let order: Vec<usize> = items.into_iter().map(|(i, _)| i).collect();
        assert_eq!(order, vec![50, 55, 48, 51, 60]);
    }

    /// The filter's contract, pinned via `fast_want_class`: an equal-or-larger-bucket resident entry
    /// UN-wants its index (None); a smaller-bucket resident is a stale-upgrade (Some(true)); no entry
    /// is fresh-missing (Some(false)). `dim` is the decode-bucket the entry was tagged with.
    ///
    /// v0.8.117 (F13): …and the BAKED TURNS, which the classifier owns now instead of leaving it to a
    /// `.filter()` copied at each call site. FALSIFIER (L28): drop the turns arm and the last row
    /// returns `None` — a frame baked for a rotation the shot no longer carries would read as serving,
    /// so the prefetch would stop wanting it and the stage would keep a wrongly-oriented stand-in.
    #[test]
    fn want_class_pins_the_dim_gate() {
        fn e(dim: u32, turns: u8) -> FastEntry {
            FastEntry {
                rendition: Default::default(),
                img: slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1)),
                w: 1,
                h: 1,
                blur: Arc::from(vec![0u8; 4].into_boxed_slice()),
                bw: 1,
                bh: 1,
                dim,
                turns,
            }
        }
        assert_eq!(fast_want_class(Some(&e(3840, 0)), 3840, 0), None); // equal bucket → satisfied, NOT wanted
        assert_eq!(fast_want_class(Some(&e(4096, 0)), 3840, 0), None); // larger bucket downsamples → NOT wanted
        assert_eq!(fast_want_class(Some(&e(2048, 0)), 3840, 0), Some(true)); // stale (pre-grow) → upgrade
        assert_eq!(fast_want_class(None, 3840, 0), Some(false)); // nothing cached → fresh-missing
        // TURNS: a satisfied bucket baked for the wrong rotation reads as ABSENT, not as serving.
        assert_eq!(fast_want_class(Some(&e(3840, 1)), 3840, 0), Some(false));
        assert_eq!(fast_want_class(Some(&e(3840, 2)), 3840, 2), None); // …matching turns serve normally
    }
}

/// v0.8.170 (ONE DECODE PER SHOT) — **THE FULL-RES TIER'S RAM SERVE, through the real step.**
///
/// The unit rows beside `hw_one_decode_want` pin the routing DECISION and the L2 hand-off; this one
/// pins the wiring between them, which is where a mechanism like this usually fails in practice:
/// the entry is deposited, the predicate says yes, and the tier asks the decoder anyway because the
/// consult sits behind a guard nobody re-read.
#[cfg(test)]
mod one_decode_detail_serve_tests {
    use crate::render_upload::step_upload_detail;
    use super::*;
    use crate::detail::DetailTier;
    use crate::l2::{L2Entry, L2Store};

    const FULL: u32 = 2560;

    /// v0.8.182 (2026-08-13 owner report): the want cap the step had BEFORE this round, spelled.
    /// Every row written before it passes this, so each one still measures its own subject.
    const UNCAPPED: usize = usize::MAX;

    struct Rig {
        detail: DetailTier,
        det_sent: RefCell<HashSet<usize>>,
        det_busy: AtomicBool,
        scrubbing: RefCell<bool>,
        dragging: Cell<bool>,
        last_motion: RefCell<Instant>,
        nav_dir: Cell<i32>,
        compare: Cell<bool>,
        cmp_a: Cell<usize>,
        cmp_b: Cell<usize>,
        det_last_nav: Cell<(usize, Instant, bool)>,
        det_nav_rate: Cell<f32>,
        l2: RefCell<L2Store>,
        hits: Cell<u32>,
        gamut: AtomicU32,
        det_epoch: AtomicU64,
        /// v0.8.172 (G9): the settings-sheet pace's clock, owned by the two publish sites.
        last_publish: Cell<Option<Instant>>,
        /// v1.0.0-rc (round X2 / F1): the awaited-frame mirror this rig hands the two steps. `-1`
        /// for every pre-existing row — with nothing awaited, `support::detail_frame_explicit` IS
        /// `support::displayed_shot`, so those rows stay byte-pins of the pre-round behaviour.
        det_awaited: AtomicI64,
        rot: RotState,
        req_tx: Sender<crate::photo_flight::SharpRequest>,
        req_rx: Receiver<crate::photo_flight::SharpRequest>,
        up_tx: std::sync::mpsc::SyncSender<UploadJob>,
        up_rx: std::sync::mpsc::Receiver<UploadJob>,
        // The cloud-only round: the 40-shot folder (JPEGs, so the detail tier's file is the
        // finished one in either mode) and the workers' notes.
        shots: Vec<Shot>,
        cloud: support::CloudNotes,
    }

    impl Rig {
        fn new() -> Rig {
            let (req_tx, req_rx) = channel();
            let (up_tx, up_rx) = std::sync::mpsc::sync_channel::<UploadJob>(8);
            // Long past the settle, and not mid-hold: the ordinary "the user stopped here" tick.
            let quiet = Instant::now() - Duration::from_millis(4 * SETTLE_MS);
            let rig = Rig {
                detail: DetailTier::new(),
                det_sent: RefCell::new(HashSet::new()),
                det_busy: AtomicBool::new(false),
                scrubbing: RefCell::new(false),
                dragging: Cell::new(false),
                last_motion: RefCell::new(quiet),
                nav_dir: Cell::new(1),
                compare: Cell::new(false),
                cmp_a: Cell::new(0),
                cmp_b: Cell::new(0),
                det_last_nav: Cell::new((7, quiet, false)),
                det_nav_rate: Cell::new(0.0),
                l2: RefCell::new(L2Store::new(2 * 1024 * 1024 * 1024, 32 * 1024 * 1024 * 1024)),
                hits: Cell::new(0),
                gamut: AtomicU32::new(Gamut::Srgb.to_i32() as u32),
                det_epoch: AtomicU64::new(9),
                last_publish: Cell::new(None),
                det_awaited: AtomicI64::new(-1),
                rot: RotState::new(true),
                req_tx,
                req_rx,
                up_tx,
                up_rx,
                shots: (0..40)
                    .map(|i| Shot {
                        id: i,
                        name: format!("IMG_{i:04}"),
                        has_raw: false,
                        has_jpg: true,
                        raw: None,
                        jpg: Some(std::path::PathBuf::from(format!("C:/f/IMG_{i:04}.JPG"))),
                        kind: SrcKind::Jpeg,
                        cloud_placeholder: false,
                        sniffed: None,
                    })
                    .collect(),
                cloud: Mutex::new(HashSet::new()),
            };
            rig.rot.note_base(7, 0);
            rig
        }

        /// v1.0.0-rc (round X2 / F1): §43's advance gate is blocked on `idx` (or nothing). This is
        /// the ONE thing a row has to say to make a frame the awaited one, and it is spelled here
        /// exactly as `main.rs` spells it — through `support::detail_awaited_mirror`, so a row
        /// cannot set a value the production writer could not produce.
        fn awaiting(&self, idx: Option<usize>) {
            self.det_awaited
                .store(support::detail_awaited_mirror(idx, None), Ordering::Relaxed);
        }

        /// Park a ONE-DECODE MASTER for shot 7 with the given bucket and pixel long side, at the
        /// rig's live develop epoch — the shape the drain deposits for a routed HEIC.
        fn resident(&self, dim: u32, pixel_long: u32) {
            self.resident_as(dim, pixel_long, true, self.det_epoch.load(Ordering::Relaxed));
        }

        /// v0.8.172 (G9): a master for ANY shot — the pace rows need one on a neighbour, because the
        /// displayed shot is exempt from the pace by design.
        fn resident_at(&self, idx: usize, dim: u32, pixel_long: u32) {
            let rgba: Arc<[u8]> = vec![0xA5u8; 64].into();
            let blur: Arc<[u8]> = vec![1u8; 16].into();
            self.l2.borrow_mut().insert(
                idx,
                L2Entry {
                    rendition: Default::default(),
                    rgba, w: pixel_long, h: pixel_long / 2, blur, bw: 4, bh: 2, dim,
                    gamut: Gamut::Srgb, master: true,
                    epoch: self.det_epoch.load(Ordering::Relaxed),
                },
                idx,
                &|_| false,
            );
        }

        /// v0.8.172 (G1): …and the general form, for the two things a size test cannot see.
        fn resident_as(&self, dim: u32, pixel_long: u32, master: bool, epoch: u64) {
            let rgba: Arc<[u8]> = vec![0xA5u8; 64].into();
            let blur: Arc<[u8]> = vec![1u8; 16].into();
            self.l2.borrow_mut().insert(
                7,
                L2Entry {
                    rendition: Default::default(),
                    rgba,
                    w: pixel_long,
                    h: pixel_long / 2,
                    blur,
                    bw: 4,
                    bh: 2,
                    dim,
                    gamut: Gamut::Srgb,
                    master,
                    epoch,
                },
                7,
                &|_| false,
            );
        }

        /// One tick of the REAL step, on a settled stop at shot 7 of a 40-shot folder.
        fn tick(&self, l2_full_res: bool) {
            self.tick_paced(l2_full_res, support::PublishGate::Full, None);
        }

        /// v0.8.182 (2026-08-13 owner report): one tick with the WINDOW and the WANT CAP driven —
        /// everything else is `tick_paced`'s settled stop. The rows above keep their (3, 1) window
        /// and [`UNCAPPED`], so they measure exactly what they measured before this round.
        fn tick_window(&self, ahead: usize, behind: usize, wanted_cap: usize) {
            step_prefetch_detail(
                7,
                40,
                Instant::now(),
                ahead,
                behind,
                wanted_cap,
                false,
                false,
                &self.scrubbing,
                &self.dragging,
                &self.last_motion,
                &self.det_busy,
                &self.nav_dir,
                &self.detail,
                &self.compare,
                &self.cmp_a,
                &self.cmp_b,
                &self.det_sent,
                &self.req_tx,
                false,
                &self.det_last_nav,
                false,
                &self.det_nav_rate,
                1,
                FULL,
                false,
                &self.l2,
                &self.hits,
                &self.gamut,
                &self.det_epoch,
                &self.up_tx,
                &self.rot,
                support::PublishGate::Full,
                &self.last_publish,
                &self.det_awaited,
                &self.shots,
                false,
                &self.cloud,
            );
        }

        /// v0.8.182: N ticks of the ask site with **every ask fed straight back as a cached frame**
        /// — which is the only shape the want list's reach is visible in, because the step asks for
        /// ONE id per tick (the `find` takes the first unsatisfied entry). The worker's marks are
        /// cleared between ticks exactly as the real worker clears them on every exit path.
        /// Returns the ids asked, in ask order.
        fn drain_asks(&self, ahead: usize, behind: usize, wanted_cap: usize, ticks: usize) -> Vec<usize> {
            let mut out = Vec::new();
            for _ in 0..ticks {
                self.tick_window(ahead, behind, wanted_cap);
                for id in self.asked_worker() {
                    out.push(id);
                    self.detail.cache.borrow_mut().insert(id, (slint::Image::default(), 1, 1));
                }
                self.det_sent.borrow_mut().clear();
                self.det_busy.store(false, Ordering::Relaxed);
            }
            out
        }

        /// v0.8.172 (G9): …and with the publish pace armed. `since` is how long ago the last
        /// full-res publish went out; `None` = never (the pace has no clock to read).
        ///
        /// v0.8.178 (W4): the arg is the three-valued gate now. `Full` is the old `false` (nothing
        /// paced), `Pace` the old `true` (the sheet's 250 ms rule) — and `Park` is the new state,
        /// which holds this step's DISPATCH as well as its publish.
        fn tick_paced(&self, l2_full_res: bool, gate: support::PublishGate, since: Option<Duration>) {
            self.tick_raw(l2_full_res, gate, since, false);
        }

        fn tick_raw(&self, l2_full_res: bool, gate: support::PublishGate, since: Option<Duration>, raw: bool) {
            let now = Instant::now();
            self.last_publish.set(since.map(|d| now - d));
            step_prefetch_detail(
                7,
                40,
                now,
                3,
                1,
                UNCAPPED, // v0.8.182: these rows predate the cap and must keep measuring their own subject
                false,
                false,
                &self.scrubbing,
                &self.dragging,
                &self.last_motion,
                &self.det_busy,
                &self.nav_dir,
                &self.detail,
                &self.compare,
                &self.cmp_a,
                &self.cmp_b,
                &self.det_sent,
                &self.req_tx,
                false,
                &self.det_last_nav,
                false,
                &self.det_nav_rate,
                1,
                FULL,
                l2_full_res,
                &self.l2,
                &self.hits,
                &self.gamut,
                &self.det_epoch,
                &self.up_tx,
                &self.rot,
                gate,
                &self.last_publish,
                &self.det_awaited,
                &self.shots,
                raw,
                &self.cloud,
            );
        }

        /// One landed full-res result, minimal but past every dequeue guard.
        fn detail_frame(&self, id: usize) -> Detail {
            Detail {
                ticket: Default::default(), id,
                gen: 1,
                epoch: self.det_epoch.load(Ordering::Relaxed),
                rgba: vec![0u8; 16],
                w: 2,
                h: 2,
                ms: 1,
                gpu: false,
                skipped: None,
                yuv: None,
                base: 0,
            }
        }

        /// v0.8.178 (W4 tail 2): N CONSECUTIVE ticks of the decoded-frame publish site with a
        /// PERSISTENT park cell and a persistent channel — which is what a head-of-line row needs,
        /// because the defect is not what happens when a frame is parked, it is what happens on
        /// every tick AFTER. Returns the ids staged per tick, plus whatever is still parked.
        ///
        /// The `uploading` slot is cleared between ticks: the real drain does exactly that, and
        /// without it the step's single-flight guard would return early on tick 2 and the rig would
        /// be measuring the guard instead of the gate.
        fn publish_queue(
            &self,
            parked_head: Option<usize>,
            queued: &[usize],
            gate: support::PublishGate,
            ticks: usize,
        ) -> (Vec<Vec<usize>>, Option<usize>) {
            let (det_tx, det_rx) = channel::<Detail>();
            for &id in queued {
                det_tx.send(self.detail_frame(id)).expect("the receiver is alive");
            }
            drop(det_tx);
            let parked: RefCell<Option<Detail>> =
                RefCell::new(parked_head.map(|id| self.detail_frame(id)));
            let mut per_tick: Vec<Vec<usize>> = Vec::new();
            for _ in 0..ticks {
                self.last_publish.set(Some(Instant::now()));
                step_upload_detail(
                    7, 40, 1, 3, &det_rx, &self.det_epoch, true, &self.detail, &self.compare,
                    &self.cmp_a, &self.cmp_b, &self.det_sent, &self.up_tx, &self.rot, gate,
                    &self.last_publish, &parked, false, self.det_awaited.load(Ordering::Relaxed), Instant::now(),
                );
                per_tick.push(
                    self.staged()
                        .into_iter()
                        .map(|j| match j {
                            UploadJob::Detail { dt, .. } => dt.id,
                            _ => usize::MAX,
                        })
                        .collect(),
                );
                self.detail.uploading.set(None); // the drain's job, done by hand
            }
            let still_parked = parked.borrow().as_ref().map(|d| d.id);
            (per_tick, still_parked)
        }

        /// v0.8.178 (W4 tail): one tick of the OTHER publish site — `step_upload_detail`, where a
        /// DECODED frame crosses to the upload thread. The RAM serve above is its twin; both ask
        /// `support::full_res_publish_held`, and until this tail only one of them knew about the
        /// compare halves. Returns (what was staged, whether the frame was HELD in the park).
        fn publish_decoded(
            &self,
            id: usize,
            gate: support::PublishGate,
            since: Option<Duration>,
        ) -> (Vec<UploadJob>, bool) {
            self.publish_decoded_to(id, gate, since, self.det_awaited.load(Ordering::Relaxed))
        }

        fn publish_decoded_to(&self, id: usize, gate: support::PublishGate, since: Option<Duration>,
            upload_target: i64) -> (Vec<UploadJob>, bool) {
            let (det_tx, det_rx) = channel::<Detail>();
            det_tx.send(self.detail_frame(id)).expect("the receiver is alive");
            drop(det_tx);
            self.last_publish.set(since.map(|d| Instant::now() - d));
            let parked: RefCell<Option<Detail>> = RefCell::new(None);
            step_upload_detail(
                7, 40, 1, 3, &det_rx, &self.det_epoch, true, &self.detail, &self.compare,
                &self.cmp_a, &self.cmp_b, &self.det_sent, &self.up_tx, &self.rot, gate,
                &self.last_publish, &parked, false, upload_target, Instant::now(),
            );
            let held = parked.borrow().is_some();
            (self.staged(), held)
        }

        /// v1.0.0-rc (FIX 2026-09-07, round X2 / R3): one tick of the decoded-frame publish site
        /// against an upload channel that is ALREADY FULL. Returns (what is parked, whether
        /// `det_sent` still marks the id as outstanding, how many jobs the channel holds).
        ///
        /// The channel is a `sync_channel(1)` pre-filled with a backdrop job — the shape
        /// `main.rs`'s `sync_channel::<UploadJob>(8)` reaches when the same tick's speculative
        /// fast uploads and ROI tiles have taken every slot ahead of the full-res frame.
        fn publish_into_full_queue(
            &self,
            id: usize,
            gate: support::PublishGate,
        ) -> (Option<usize>, bool, usize) {
            let (up_tx, up_rx) = std::sync::mpsc::sync_channel::<UploadJob>(1);
            up_tx
                .try_send(UploadJob::Backdrop { rgba: Vec::new(), w: 1, h: 1 })
                .expect("the one slot is free until this fills it");
            let (det_tx, det_rx) = channel::<Detail>();
            det_tx.send(self.detail_frame(id)).expect("the receiver is alive");
            drop(det_tx);
            let parked: RefCell<Option<Detail>> = RefCell::new(None);
            self.det_sent.borrow_mut().insert(id); // outstanding, exactly as the ask left it
            step_upload_detail(
                7, 40, 1, 3, &det_rx, &self.det_epoch, true, &self.detail, &self.compare,
                &self.cmp_a, &self.cmp_b, &self.det_sent, &up_tx, &self.rot, gate,
                &self.last_publish, &parked, false, self.det_awaited.load(Ordering::Relaxed), Instant::now(),
            );
            let still = parked.borrow().as_ref().map(|d| d.id);
            let marked = self.det_sent.borrow().contains(&id);
            (still, marked, up_rx.try_iter().count())
        }

        fn asked_worker(&self) -> Vec<usize> {
            self.req_rx.try_iter().map(|r| r.place).collect()
        }
        fn staged(&self) -> Vec<UploadJob> {
            self.up_rx.try_iter().collect()
        }
        /// The cloud-only round: the asks with their `local_only` flag.
        fn asked_local_only(&self) -> Vec<(usize, bool)> {
            self.req_rx.try_iter().map(|r| (r.place, r.local_only)).collect()
        }
        /// …and the worker's exit marks cleared, as it clears them on every exit path.
        fn worker_done(&self) {
            self.det_sent.borrow_mut().clear();
            self.det_busy.store(false, Ordering::Relaxed);
        }
    }

    /// 2026-10-28 (the cloud-only round, design 3–4) — **THE FRAMES AHEAD MOVE PAST A NOTED
    /// NEIGHBOUR, AND THE EXPLICIT SET IS STILL ASKED FOR.** At photo 7 (cached) with 8 noted as
    /// only in the cloud, the tier asks for 9, flagged for the worker's own check. The frame a blocked
    /// browse waits for (8, awaited) and an absent current photo are asked for though noted, unflagged
    /// (they may download). Nothing is latched, so a later download outside Falcon brings 8 back.
    ///
    /// FALSIFIER (L28): drop the `cloud_held` term from the find and 8 is asked for; drop its
    /// explicit exemption and the awaited row asks for 9; flag every ask and the explicit rows redden.
    #[test]
    fn frames_ahead_pass_a_noted_cloud_neighbour_and_ask_for_the_explicit_set() {
        let rig = Rig::new();
        rig.detail.cache.borrow_mut().insert(7, (slint::Image::default(), 1, 1));
        rig.cloud.lock().unwrap().insert((1, 8, support::CloudFile::Finished));
        rig.tick(false);
        assert_eq!(rig.asked_local_only(), vec![(9, true)], "the noted 8 is passed over; 9 is checked by its worker");
        rig.worker_done();
        rig.awaiting(Some(8));
        rig.tick(false);
        assert_eq!(rig.asked_local_only(), vec![(8, false)], "the awaited frame may download");
        rig.worker_done();
        rig.awaiting(None);
        rig.detail.cache.borrow_mut().remove(&7);
        rig.cloud.lock().unwrap().insert((1, 7, support::CloudFile::Finished));
        rig.tick(false);
        assert_eq!(rig.asked_local_only(), vec![(7, false)], "the current photo may download");
        assert!(rig.detail.failed.borrow().is_empty(), "nothing is latched");
    }

    /// **A FULL-RES FRAME ALREADY IN RAM IS NOT DECODED AGAIN** — and it does not consume the decode
    /// worker's own marks on its way past.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): delete the `l2_full_res && pending_id.is_none()` block from
    /// `step_prefetch_detail` and this row reads one worker request and no staged job.
    #[test]
    fn a_full_res_frame_already_in_ram_is_not_decoded_again() {
        let rig = Rig::new();
        rig.resident(FULL, FULL); // the one-decode master: bucket 2560, 2560 px of picture

        rig.tick(true);

        assert!(
            rig.asked_worker().is_empty(),
            "THE CLAIM: the video engine is not asked for a picture that is already in RAM"
        );
        let staged = rig.staged();
        assert_eq!(staged.len(), 1, "…exactly one upload was staged");
        match &staged[0] {
            UploadJob::DetailFromRam { id, gen, epoch, w, h, gamut, dst, turns, .. } => {
                assert_eq!(*id, 7);
                assert_eq!(*gen, 1, "the folder generation the caller handed in");
                assert_eq!(*epoch, 9, "…and the develop-config token, as the worker stamps it");
                assert_eq!((*w, *h), (FULL, FULL / 2), "the master's own dims");
                assert_eq!(
                    (*gamut, *dst),
                    (Gamut::Srgb, Gamut::Srgb),
                    "source gamut in, live output out — the CM pass decides between them"
                );
                assert_eq!(*turns, 0, "composed at enqueue — the L2 bytes are unrotated");
            }
            _ => panic!("a RAM-served full-res must be a DetailFromRam job"),
        }
        assert_eq!(rig.detail.uploading.get(), Some(7), "it holds the tier's single-flight slot");
        assert!(!rig.det_busy.load(Ordering::Relaxed), "…but never marks the DECODE worker busy");
        assert!(rig.det_sent.borrow().is_empty(), "…and never claims an outstanding decode");
        assert_eq!(rig.hits.get(), 1, "…and it counts as an L2 hit on the perf line, honestly");
    }

    #[test]
    fn parked_full_resolution_frame_waits_for_the_upload_slot_without_decoding() {
        let rig = Rig::new();
        rig.resident(FULL, FULL);
        rig.detail.uploading.set(Some(8));
        rig.tick(true);
        assert!(rig.asked_worker().is_empty(), "a RAM hit must wait for the upload slot");
        rig.detail.uploading.set(None);
        rig.tick(true);
        assert_eq!(rig.staged().len(), 1);
        assert!(rig.asked_worker().is_empty());
    }

    #[test]
    fn developed_ram_restores_both_detail_payloads_and_rejects_a_changed_develop_epoch() {
        let planes = falcon_nvjpeg::YuvFrame {
            y: vec![20, 30], cb: vec![90], cr: vec![120], w: 2, h: 1, cw: 1, ch: 1,
        };
        for pixels in [l2::DevelopedPixels::OutputRgba(vec![4; 8]), l2::DevelopedPixels::SourceYuv(planes, Gamut::DisplayP3)] {
            let rig = Rig::new();
            rig.resident(FULL, FULL);
            let pixels = Arc::new(pixels);
            rig.l2.borrow_mut().insert_developed(7, l2::DevelopedFrame {
                w: 2, h: 1, epoch: 9, pixels: pixels.clone(),
            }, 7, &|_| false);
            rig.tick_raw(true, support::PublishGate::Full, None, true);
            let jobs = rig.staged();
            assert!(matches!(jobs.as_slice(), [UploadJob::DevelopedFromRam { id: 7, frame, .. }]
                if (frame.epoch,frame.w,frame.h) == (9,2,1) && Arc::ptr_eq(&frame.pixels, &pixels)));
            assert!(rig.asked_worker().is_empty());
            rig.detail.uploading.set(None);
            rig.det_epoch.store(10, Ordering::Relaxed);
            rig.tick_raw(true, support::PublishGate::Full, None, true);
            assert_eq!(rig.asked_worker(), [7], "a changed RAW/output/size config needs its own detail");
            assert!(rig.staged().is_empty(), "a finished HEIC master cannot stand in for a developed RAW");
        }
    }

    /// …and with the arm off the tier is v0.8.169 exactly: the worker decodes, RAM or no RAM.
    ///
    /// FALSIFIER (L28): drop the `l2_full_res` term and this row stages a job instead of asking.
    #[test]
    fn the_lever_off_puts_the_decode_back() {
        let rig = Rig::new();
        rig.resident(FULL, FULL);

        rig.tick(false);

        assert_eq!(rig.asked_worker(), vec![7], "the worker is asked, exactly as it always was");
        assert!(rig.staged().is_empty(), "…and nothing is served from RAM");
        assert!(rig.det_busy.load(Ordering::Relaxed), "…with the worker's own marks set");
        assert_eq!(rig.hits.get(), 0);
    }

    /// **THE SUBSAMPLE TRAP, at the wiring.** A resident whose BUCKET satisfies the full-res ask but
    /// whose PIXELS do not is refused here, not just in the predicate — because a predicate nobody
    /// calls is a comment.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): drop the `pixel_long >= want` term from
    /// `l2::full_res_serves` and this row stages a 1440 px picture as the sharp frame.
    #[test]
    fn a_resident_whose_pixels_fall_short_is_left_to_the_decoder() {
        let rig = Rig::new();
        rig.resident(2880, 1440); // a SUBSAMPLE-tier scrub frame: bucket 2880, 1440 px of picture

        rig.tick(true);

        assert_eq!(rig.asked_worker(), vec![7], "the decoder is asked for what RAM cannot answer");
        assert!(rig.staged().is_empty(), "…and no soft picture is published as the sharp one");
        assert_eq!(rig.detail.uploading.get(), None);
    }

    /// …and an EMPTY store changes nothing at all: the tier asks its worker, as it has since v0.7.x.
    #[test]
    fn an_empty_ram_tier_is_the_shipped_path() {
        let rig = Rig::new();
        rig.tick(true);
        assert_eq!(rig.asked_worker(), vec![7]);
        assert!(rig.staged().is_empty());
    }

    /// **v0.8.172 (G1) — THE NON-MASTER TRAP, AT THE WIRING.** The predicate has its own row in
    /// `support`; this is the one that proves the STEP asks it, because a predicate nobody calls is a
    /// comment.
    ///
    /// Both residents below pass the size test perfectly — that is the whole point. One is an
    /// ordinary fast-tier frame (the JPG of a RAW+JPG pair, or a plain scrub frame on a maximized
    /// window where the routing gate is inert, or a WIC decode-at-scale HEIC on a declining folder:
    /// on those configurations they are literally the same size as a master). The other IS a master,
    /// but was parked under a develop config the app has since left.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): drop the `master` term from `l2::full_res_serves` and the
    /// first block stages a job instead of asking the decoder; drop the epoch term and the second
    /// block does.
    #[test]
    fn a_non_master_resident_is_left_to_the_decoder() {
        // (1) NOT A MASTER — right bucket, right pixels, wrong provenance.
        let rig = Rig::new();
        rig.resident_as(FULL, FULL, false, rig.det_epoch.load(Ordering::Relaxed));
        rig.tick(true);
        assert_eq!(
            rig.asked_worker(),
            vec![7],
            "THE FIX: the full-res tier decodes for itself rather than publishing the fast tier's \
             frame as its own"
        );
        assert!(rig.staged().is_empty(), "…and nothing is staged from RAM");
        assert_eq!(rig.hits.get(), 0, "…and it is not counted as an L2 hit either");

        // (2) A MASTER FROM ANOTHER DEVELOP CONFIG — the res-limit / hi-res / RAW / Simulate-VRAM
        //     class. `det_epoch` moved; these bytes were decoded for what the target used to be.
        let rig = Rig::new();
        let stale = rig.det_epoch.load(Ordering::Relaxed) - 1;
        rig.resident_as(FULL, FULL, true, stale);
        rig.tick(true);
        assert_eq!(rig.asked_worker(), vec![7], "a stale-epoch master is not the current picture");
        assert!(rig.staged().is_empty());
        // …and the entry is still THERE, serving the scrub tier: the invalidation is per-serve, not
        // a wipe, which is what lets the browse keep its warm scrub cache across a res-limit change.
        assert!(rig.l2.borrow().get(7, 2176).is_some(), "the scrub tier keeps the same resident");
    }

    /// **v0.8.172 (G9) — A RAM SERVE OBEYS THE SETTINGS SHEET'S PUBLISH PACE.**
    ///
    /// A `DetailFromRam` stages ~19.7 MB on Slint's own queue exactly as a decoded frame does, and
    /// v0.8.170 enqueued it from a step the v0.8.157 §4 pace never reached — so a browse with the
    /// sheet open could put one on that queue every tick, past the live scroll-jank thread's own
    /// protection.
    ///
    /// AND IT IS HELD, NOT RE-ROUTED, which is the half that could go wrong silently: falling through
    /// to the decoder would answer a 250 ms pacing delay by asking a saturated video engine for a
    /// picture already sitting in RAM.
    ///
    /// FALSIFIER (L28): delete the pace block and the held row stages a job; replace the `return`
    /// with a fall-through and the same row asks the worker for a decode.
    #[test]
    fn a_ram_served_full_res_obeys_the_settings_publish_pace() {
        // The rig's `c` is 7 and its want list leads with 7, so a serve here would be the DISPLAYED
        // shot — never paced. Put the resident on a NEIGHBOUR instead by parking `c`'s own frame in
        // the detail cache, which drops it from the want list and leaves shot 8 at the front.
        let rig = Rig::new();
        rig.detail.cache.borrow_mut().insert(7, (slint::Image::default(), 1, 1));
        rig.resident_at(8, FULL, FULL);

        // (a) SHEET OPEN, a publish 10 ms ago ⇒ HELD. Nothing staged, and — the load-bearing half —
        //     nothing asked of the decoder either.
        //     v0.8.178 (W4): `Pace` is the sheet's arm, byte-for-byte the old `throttle = true`.
        rig.tick_paced(true, support::PublishGate::Pace, Some(Duration::from_millis(10)));
        assert!(rig.staged().is_empty(), "the pace holds the serve");
        assert!(rig.asked_worker().is_empty(), "…and does NOT buy an engine decode instead");
        assert_eq!(rig.detail.uploading.get(), None, "…nor consume the tier's single-flight slot");

        // (b) THE SAME TICK once the window has passed ⇒ it serves.
        rig.tick_paced(true, support::PublishGate::Pace, Some(Duration::from_millis(
            support::SETTINGS_PUBLISH_PACE_MS + 1,
        )));
        assert_eq!(rig.staged().len(), 1, "past the window the frame publishes");
        assert_eq!(rig.detail.uploading.get(), Some(8));

        // (c) SHEET CLOSED ⇒ the pace has no subject at all, whatever the clock says.
        //     v0.8.178 (W4): `Full` is the old `throttle = false`.
        let rig = Rig::new();
        rig.detail.cache.borrow_mut().insert(7, (slint::Image::default(), 1, 1));
        rig.resident_at(8, FULL, FULL);
        rig.tick_paced(true, support::PublishGate::Full, Some(Duration::from_millis(0)));
        assert_eq!(rig.staged().len(), 1, "with the sheet closed nothing is ever paced");

        // (d) v0.8.178 (W4) — PARKED ⇒ held for as long as the hand is on the app, with no clock
        //     that can let it through. Same hold, same "not re-routed to the decoder", no timer.
        let rig = Rig::new();
        rig.detail.cache.borrow_mut().insert(7, (slint::Image::default(), 1, 1));
        rig.resident_at(8, FULL, FULL);
        rig.tick_paced(true, support::PublishGate::Park, Some(Duration::from_millis(10_000)));
        assert!(rig.staged().is_empty(), "a park holds the serve however old the publish clock is");
        assert!(rig.asked_worker().is_empty(), "…and still does not buy an engine decode instead");
        assert_eq!(rig.detail.uploading.get(), None);
    }

    /// **v0.8.178 (W4) — A PARKED GATE DISPATCHES NO NEW SPECULATIVE DETAIL ASK**, and the displayed
    /// shot's own ask leaves regardless. The predicate has its own rows in `support`; this is the one
    /// that proves the ASK SITE asks it, because a predicate nobody calls is a comment.
    ///
    /// W3's reason #3 — the runway refill kept feeding 48 MP decodes to nvJPEG **on the render GPU**
    /// through the owner's whole zoom-drag, which no publish pace could ever reach: by the time a
    /// frame arrives at a publish gate its GPU time has already been spent.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): delete the `speculative_dispatch_held` block from
    /// `step_prefetch_detail` and block (1) asks the worker for shot 8 under a park.
    #[test]
    fn a_parked_gate_dispatches_no_new_speculative_detail_ask() {
        // (1) PARK + a purely speculative want. `c`'s own frame is already in the cache, so the want
        //     list leads with the NEIGHBOUR — the class this hold exists for.
        let rig = Rig::new();
        rig.detail.cache.borrow_mut().insert(7, (slint::Image::default(), 1, 1));
        rig.tick_paced(false, support::PublishGate::Park, None);
        assert!(
            rig.asked_worker().is_empty(),
            "THE FIX: no 48 MP speculative decode is dispatched while the user's hand is on the app"
        );
        assert!(!rig.det_busy.load(Ordering::Relaxed), "…and the worker's marks are untouched");
        assert!(rig.det_sent.borrow().is_empty(), "…so the ask is re-askable the moment it opens");

        // (2) THE DISPLAYED SHOT IS EXEMPT. Same park, but `c` itself is what is missing.
        let rig = Rig::new();
        rig.tick_paced(false, support::PublishGate::Park, None);
        assert_eq!(
            rig.asked_worker(),
            vec![7],
            "THE INVARIANT: the photograph on the stage is never speculation and is never held"
        );

        // (3) …AND IN COMPARE, BOTH ON-SCREEN HALVES ARE THE DISPLAYED SHOT. `c` (7) is cached and
        //     pinned as half A; half B is shot 12, offscreen in browse terms but on screen here.
        let rig = Rig::new();
        rig.detail.cache.borrow_mut().insert(7, (slint::Image::default(), 1, 1));
        rig.compare.set(true);
        rig.cmp_a.set(7);
        rig.cmp_b.set(12);
        rig.tick_paced(false, support::PublishGate::Park, None);
        assert_eq!(rig.asked_worker(), vec![12], "an on-screen compare half decodes like `c` does");

        // (4) PACE DOES NOT HOLD DISPATCH — only `Park` does. A spin answers `Pace`, and starving its
        //     runway is exactly what v0.8.175's always-sharp wheel cannot survive.
        let rig = Rig::new();
        rig.detail.cache.borrow_mut().insert(7, (slint::Image::default(), 1, 1));
        rig.tick_paced(false, support::PublishGate::Pace, None);
        assert_eq!(rig.asked_worker(), vec![8], "a paced browse still refills its runway");

        // (5) …and with the gate wide open it is v0.8.177 exactly.
        let rig = Rig::new();
        rig.detail.cache.borrow_mut().insert(7, (slint::Image::default(), 1, 1));
        rig.tick_paced(false, support::PublishGate::Full, None);
        assert_eq!(rig.asked_worker(), vec![8]);
    }

    /// **v0.8.178 (W4 TAIL) — A PARK NEVER HOLDS AN ON-SCREEN COMPARE HALF, AT EITHER PUBLISH GATE.**
    ///
    /// W4's commit claimed both halves were exempt "on any path and in any state". They were exempt
    /// at the DISPATCH hold and at the drain bound; at the two PUBLISH gates the exemption was
    /// `det_sent.contains(&c)` and `next != c`, neither of which can name half B. So the sequence
    /// that bites is an ordinary one: enter compare, pan — the pan stamps the input clock, the gate
    /// answers `Park` — and half B's landed 48 MP frame sits in `parked_full` (or unserved in the
    /// L2) for the whole gesture, while the user is looking straight at the empty half.
    ///
    /// Both sites are here because they are two different spellings of the same rule and W4 proved
    /// they can drift.
    ///
    /// FALSIFIER (L28) — **BOTH ARMS RUN.** Restoring `step_upload_detail`'s pre-tail gate (the bare
    /// `c_outstanding`) reddens block (1):
    /// `THE FIX: an on-screen compare half is not speculation — left: 0 right: 1`.
    /// Restoring the RAM serve's pre-tail `next != c &&` reddens block (2):
    /// `THE FIX: the RAM serve does not hold an on-screen half — left: 0 right: 1`.
    /// Those are the shipped v0.8.178 spellings, so this row is red against the round it fixes.
    /// Dropping the `compare` term inside `displayed_shot` reddens both.
    #[test]
    fn a_park_never_holds_an_on_screen_compare_half() {
        // ── (1) THE DECODED-FRAME GATE (`step_upload_detail`) ────────────────────────────────────
        // Half B (shot 12) lands while the compare pan is parked. It is on the screen; it publishes.
        let rig = Rig::new();
        rig.compare.set(true);
        rig.cmp_a.set(7);
        rig.cmp_b.set(12);
        let (staged, held) = rig.publish_decoded(12, support::PublishGate::Park, Some(Duration::from_millis(0)));
        assert_eq!(staged.len(), 1, "THE FIX: an on-screen compare half is not speculation");
        assert!(!held, "…and nothing was parked");
        assert_eq!(rig.detail.uploading.get(), Some(12));

        // …AND A NON-HALF NEIGHBOUR STILL HOLDS, under the identical park. The exemption widened by
        // exactly the frames that are on the screen and by nothing else.
        let rig = Rig::new();
        let (staged, held) = rig.publish_decoded(8, support::PublishGate::Park, Some(Duration::from_millis(0)));
        assert!(staged.is_empty(), "a speculative neighbour is what the park exists to hold");
        assert!(held, "…and it is HELD, not dropped — v0.8.160 P4's park, unchanged");
        assert_eq!(rig.detail.uploading.get(), None);

        // ── (2) THE RAM-SERVE TWIN (`step_prefetch_detail`) ──────────────────────────────────────
        // Same story one tier over: `c` is cached so it leaves the want list, half B's master is
        // already in RAM, and a park must not sit on it.
        let rig = Rig::new();
        rig.detail.cache.borrow_mut().insert(7, (slint::Image::default(), 1, 1));
        rig.compare.set(true);
        rig.cmp_a.set(7);
        rig.cmp_b.set(12);
        rig.resident_at(12, FULL, FULL);
        rig.tick_paced(true, support::PublishGate::Park, Some(Duration::from_millis(10)));
        assert_eq!(rig.staged().len(), 1, "THE FIX: the RAM serve does not hold an on-screen half");
        assert_eq!(rig.detail.uploading.get(), Some(12));

        // …and the neighbour twin, for the same reason as above.
        let rig = Rig::new();
        rig.detail.cache.borrow_mut().insert(7, (slint::Image::default(), 1, 1));
        rig.resident_at(8, FULL, FULL);
        rig.tick_paced(true, support::PublishGate::Park, Some(Duration::from_millis(10)));
        assert!(rig.staged().is_empty(), "a speculative neighbour's RAM serve still waits");
        assert_eq!(rig.detail.uploading.get(), None);
    }

    /// **v0.8.181 (pre-merge review) — THE RAM SERVE'S `det_sent` TERM COULD ONLY EVER FIRE FOR THE
    /// WRONG FRAME.**
    ///
    /// This site's exemption was `displayed || det_sent.contains(&c)`. The second term is
    /// `step_upload_detail`'s whole-tick bypass — "the user is waiting on their own frame, so
    /// nothing is paced this tick" — and there it is load-bearing, because that step examines
    /// whatever landed and a head-of-line frame can be anybody's. Here it is not, and the site's own
    /// comment says why without drawing the conclusion: `next` is chosen by a `find` that skips
    /// everything in `det_sent`, so `c ∈ det_sent ⇒ next ≠ c`. The term is therefore false whenever
    /// it could have named the frame in hand, and true only when the frame in hand is somebody
    /// ELSE'S — a speculative neighbour, published mid-gesture on the strength of a decode that is
    /// not its own. Under a park that is a ~180 MB staging upload during the drag the park exists to
    /// protect.
    ///
    /// The whole-tick term at `step_upload_detail` is deliberately UNTOUCHED (the block above pins
    /// it); this is the one site where it names nothing it can help.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): restore `|| det_sent.borrow().contains(&c)` at the RAM
    /// serve and block (1) reads `left: 1 right: 0`.
    #[test]
    fn a_ram_serve_is_never_exempted_by_a_decode_that_is_not_its_own() {
        // ── (1) `c` (7) IS OUT AT THE DECODER, which is what puts shot 8 at the head of the want
        //        list in the first place — the `find` skips every id in `det_sent`. Shot 8's master
        //        is in RAM. It is not on the screen, and the hand is on the app.
        let rig = Rig::new();
        rig.det_sent.borrow_mut().insert(7);
        rig.resident_at(8, FULL, FULL);
        rig.tick_paced(true, support::PublishGate::Park, Some(Duration::from_millis(10)));
        assert_eq!(
            rig.staged().len(),
            0,
            "THE FIX: `c`'s outstanding decode is not a licence to publish a NEIGHBOUR mid-gesture"
        );
        assert_eq!(rig.detail.uploading.get(), None, "…nor to consume the single-flight slot");
        assert!(rig.asked_worker().is_empty(), "…and the park still dispatches nothing new");

        // ── (2) THE EXEMPTION THAT SURVIVES IS THE HONEST ONE. Same outstanding decode on `c`, but
        //        now the RAM-resident frame is an ON-SCREEN COMPARE HALF: `displayed_shot` names it
        //        and it publishes, exactly as v0.8.178's tail ruled.
        let rig = Rig::new();
        rig.det_sent.borrow_mut().insert(7);
        rig.compare.set(true);
        rig.cmp_a.set(7);
        rig.cmp_b.set(12);
        rig.resident_at(12, FULL, FULL);
        rig.tick_paced(true, support::PublishGate::Park, Some(Duration::from_millis(10)));
        assert_eq!(rig.staged().len(), 1, "an on-screen half is never speculation");
        assert_eq!(rig.detail.uploading.get(), Some(12));

        // ── (3) AND THE GATE OPEN IS UNCHANGED — this narrows a HOLD, never a serve.
        let rig = Rig::new();
        rig.det_sent.borrow_mut().insert(7);
        rig.resident_at(8, FULL, FULL);
        rig.tick_paced(true, support::PublishGate::Full, None);
        assert_eq!(rig.staged().len(), 1, "with nothing paced the neighbour's RAM serve goes out");
        assert_eq!(rig.detail.uploading.get(), Some(8));
    }

    /// **v0.8.178 (W4 TAIL 2) — A PARKED HEAD MUST NOT BLOCK A RE-ASKED COMPARE HALF.**
    ///
    /// The tail's exemption fix made a displayed frame publish when it is the frame `step_upload_detail`
    /// is LOOKING at. It cannot help when the frame is behind a parked one, and that ordering is
    /// reachable: rotate mid-gesture and the drain's `turns` guard drops the half's texture
    /// (`render_upload::step_upload_drain`), the half is re-dispatched (the dispatch hold exempts it), and its result
    /// lands in `det_rx` BEHIND a speculative frame the park already put in `parked`. The step takes
    /// the parked head first, re-parks it, and `break`s — so the half is never even examined, every
    /// tick, for the length of the gesture plus the park window.
    ///
    /// The bypass that exists for exactly this — `c_outstanding`, the whole-tick "the user is
    /// waiting on their own frame so nothing is paced this tick" term — was spelled `contains(&c)`
    /// and could not see a half. It asks `displayed_shot` over the whole outstanding set now, which
    /// is byte-identical outside compare (`displayed_shot(i, c, false, ..)` IS `i == c`).
    ///
    /// **WHAT THE FIX BUYS, STATED HONESTLY:** the step publishes ONE frame per tick and takes its
    /// queue in arrival order, so the half does not jump the parked head — the head is released, and
    /// the half lands on the NEXT tick. Bounded at one tick instead of unbounded. Making the half
    /// overtake would mean re-ordering the channel, which is a different change and is not this one.
    ///
    /// RED-FIRST — RUN. Against the tail's own bytes (`c_outstanding = det_sent.contains(&c)`) this
    /// row failed on its first assert:
    /// `THE FIX: an outstanding DISPLAYED frame lifts the pace for the whole tick, so the parked
    /// head is released instead of re-parked — left: [] right: [8]`.
    ///
    /// FALSIFIER (L28): put `det_sent.borrow().contains(&c)` back and tick 1 stages nothing, tick 2
    /// stages nothing, and shot 8 is still parked at the end.
    #[test]
    fn a_parked_head_does_not_block_a_re_asked_compare_half() {
        // Compare, halves 7 and 12. Shot 8 (pure speculation) is already parked; the half's own
        // re-asked decode is outstanding and its result is waiting in the channel behind it.
        let rig = Rig::new();
        rig.compare.set(true);
        rig.cmp_a.set(7);
        rig.cmp_b.set(12);
        rig.det_sent.borrow_mut().insert(12); // the re-ask, still outstanding

        let (per_tick, still_parked) =
            rig.publish_queue(Some(8), &[12], support::PublishGate::Park, 3);

        assert_eq!(
            per_tick[0],
            vec![8],
            "THE FIX: an outstanding DISPLAYED frame lifts the pace for the whole tick, so the \
             parked head is released instead of re-parked"
        );
        assert_eq!(
            per_tick[1],
            vec![12],
            "…and the half itself lands on the very next tick — bounded at one tick, not at the \
             length of the gesture"
        );
        assert_eq!(still_parked, None, "nothing is left holding the queue");

        // …AND THE BYPASS IS STILL THE DISPLAYED SET, NOT "ANY OUTSTANDING DECODE". A speculative
        // neighbour's outstanding ask must not lift the pace for the tick — that would be the park
        // switched off by the very speculation it exists to hold.
        let rig = Rig::new();
        rig.det_sent.borrow_mut().insert(9); // a neighbour, not on the screen
        let (per_tick, still_parked) =
            rig.publish_queue(Some(8), &[], support::PublishGate::Park, 2);
        assert!(per_tick[0].is_empty() && per_tick[1].is_empty(), "the park still holds");
        assert_eq!(still_parked, Some(8), "…and holds it, rather than dropping it");

        // OUTSIDE COMPARE THE TERM IS BYTE-IDENTICAL TO v0.8.157's: `c` outstanding lifts the tick,
        // and nothing else does.
        let rig = Rig::new();
        rig.det_sent.borrow_mut().insert(7);
        let (per_tick, _) = rig.publish_queue(Some(8), &[], support::PublishGate::Park, 1);
        assert_eq!(per_tick[0], vec![8], "c outstanding is the v0.8.157 whole-tick bypass, intact");
    }

    /// **v0.8.182 (2026-08-13 owner report) — THE WANT LIST NEVER OUTRUNS THE CACHE.**
    ///
    /// The owner's session in miniature. Compare, both halves pinned, and the window still at the
    /// idle-deepened width the S1 arm used to hand it. The list is priority-ordered —
    /// `c`, `a`, `b`, `(b+1)`, then the ahead run nearest-first, then behind — so truncation sheds
    /// exactly the least-valuable speculative tail, which is the property that makes a cap safe to
    /// apply at the list rather than at the ask.
    ///
    /// The rig feeds every ask back as a cached frame, so the `find` walks the list forward tick by
    /// tick — the same walk the real tier does, and the walk that ran off the end of the cache and
    /// into the LRU's teeth in the field. **THE CLAIM IS CONVERGENCE**: the walk STOPS, at a set the
    /// cache can hold, and stays stopped however many ticks pass.
    ///
    /// **WHY THE SIXTH ASK IS SHOT 10 AND NOT SHOT 9** — counted wrong at a glance, and it is the
    /// recycled slot [`support::detail_wanted_cap`]'s `-1` slack pays for, seen from the ask side.
    /// The cap counts ENTRIES. On tick 1 the list is `[7(c), 7(a), 12(b), 13, 8, 9]` — six entries,
    /// five distinct, because `c` and half A are the same photograph and each gets its own push.
    /// The moment `c` is cached it stops being pushed at all (`detail_c_dispatch` answers `No` on a
    /// present frame), the duplicate entry disappears, and one more neighbour fits under the same
    /// six. `c` is meanwhile resident and LRU-protected, so the tier's true residency is
    /// `wanted ∪ {c}` ≤ cap + 1 = the budget's frame count. That is the whole arithmetic of the
    /// slack, stated as a sequence.
    ///
    /// RED-FIRST — RUN. Without `wanted.truncate(wanted_cap)` this row reads
    /// `left: [7, 12, 13, 8, 9, 10, 11, 14, 15, 16, 17, 18] right: [7, 12, 13, 8, 9, 10]` — twelve
    /// asks in twelve ticks and still going, which is the decode → evict-a-wanted-frame → re-ask
    /// livelock with the eviction step left out of the rig.
    ///
    /// FALSIFIER (L28): move the truncate ABOVE the `if settled` block and the `(b+1)` + neighbour
    /// tail escapes it entirely; truncate AFTER the `find` and the cap stops binding at all.
    #[test]
    fn the_detail_want_list_is_capped_at_what_the_cache_can_hold() {
        let rig = Rig::new();
        rig.compare.set(true);
        rig.cmp_a.set(7);
        rig.cmp_b.set(12);

        let asked = rig.drain_asks(16, 2, 6, 12);
        assert_eq!(
            asked,
            vec![7, 12, 13, 8, 9, 10],
            "THE FIX: wanted ⊆ what the cache can hold — the speculative tail is SHED, not thrashed"
        );
        assert!(
            !asked.contains(&11),
            "…and the tier CONVERGES: six ticks of asks, then six ticks of nothing, on a window \
             that would have named twenty-two frames"
        );

        // …AND THE FLOOR HOLDS THE SCREEN. Same compare with the halves on two different shots, at
        // the cap-3 floor `support::detail_wanted_cap` refuses to go below: `c` and both halves are
        // asked for, because a cap that can leave a panel the user is looking at blank is a worse
        // failure than the churn it prevents. (Shot 13 is the `(b+1)` lookahead arriving in the
        // entry `c` vacates once it is cached — the same recycled slot as above.)
        let rig = Rig::new();
        rig.compare.set(true);
        rig.cmp_a.set(5);
        rig.cmp_b.set(12);
        assert_eq!(
            rig.drain_asks(16, 2, 3, 8),
            vec![7, 5, 12, 13],
            "the on-screen set survives the floor, and the window's tail does not"
        );
    }

    /// **v0.8.182 (2026-08-13 owner report) — THE CAP IS INERT WHERE THE APP WAS HEALTHY.**
    ///
    /// The single-view zoomed browse at the owner's own numbers: 3908 MB of budget, a ≈179 MB frame,
    /// so `support::detail_wanted_cap` answers 19 — and the window asks for exactly 19 entries
    /// (`c` + 16 ahead + 2 behind). The whole S2 claim is that this changes NOTHING there; a cap
    /// that quietly shortened a healthy runway would trade the owner's compare churn for a
    /// single-view stutter, which is the shape of fix this project keeps refusing.
    ///
    /// NOT RED-FIRST, and the reason is structural rather than an omission: this row asserts a
    /// NON-change, so there is no pre-fix state in which it fails — before S2 the parameter it is
    /// about does not exist. It is red against a WRONG cap, which is what its falsifier runs.
    ///
    /// FALSIFIER (L28, RUN): pass `cap - 2` and this row reads
    /// `left: [7, 8, …, 23, 6] right: [7, 8, …, 23, 6, 5]` — one id of runway silently gone, and on
    /// a 179 MB tier that id is a whole photograph the browse would have had sharp.
    ///
    /// **AND `cap - 1` DOES NOT REDDEN IT, which is a finding rather than a weak row.** Measured:
    /// an off-by-one in the slack term is absorbed exactly, because the entry `c` vacates when it
    /// caches gives the shed id its slot straight back (see [`support::detail_wanted_cap`]'s note on
    /// what the `-1` buys). The ask stream is therefore insensitive to ±1 here by construction —
    /// which is the same statement as "the slack is the recycled slot", arrived at from the
    /// falsifier side. `cap - 2` is the smallest error the stream can see.
    #[test]
    fn the_want_cap_changes_nothing_in_a_single_view_zoomed_browse() {
        let budget = 3908u64 * 1024 * 1024;
        let est_frame = 8192u64 * (8192 * 2 / 3) * 4; // the 3:2 frame at the 8192 decode cap
        let cap = support::detail_wanted_cap(budget, est_frame, 19, false);
        assert_eq!(cap, 19, "the healthy single-view window sits exactly AT its cap");

        let capped = Rig::new().drain_asks(16, 2, cap, 24);
        let uncapped = Rig::new().drain_asks(16, 2, UNCAPPED, 24);
        assert_eq!(capped, uncapped, "the ask stream is identical with and without the cap");
        assert_eq!(
            capped,
            vec![7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 6, 5],
            "…and it is the WHOLE window — c, sixteen ahead nearest-first, two behind"
        );
    }

    /// **v0.8.183 (W11) — THE CAP BINDS ON DISTINCT IDS, WHICH IS WHAT ITS NAME SAYS.**
    ///
    /// The v0.8.182 executor recorded this in passing and the audit gave it a slot: `wanted` can
    /// hold the same id twice. `c` and half A are ONE photograph in the ordinary compare state and
    /// each gets its own push; the `(b+1)` lookahead is usually inside the ahead run too; and the
    /// end-of-folder clamps (`clamp(0, len-1)`) collapse a whole tail onto one index. So a cap of
    /// twelve ENTRIES could be a cap of nine FRAMES — safe in the conservative direction (the tier
    /// never overruns its cache), but it silently shortens the runway the budget paid for, and it
    /// makes the cap's own arithmetic un-checkable against the cache it is derived from.
    ///
    /// Distinct-in-place, priority order preserved: the FIRST occurrence of each id survives, so
    /// `c` still outranks half A, and the shed tail is still the least valuable end.
    ///
    /// RED-FIRST — RUN. Without the distinct pass this row reads
    /// `left: [7, 12, 13, 8, 9, 10, 11, 14, 15, 16] right: [7, 12, 13, 8, 9, 10, 11, 14, 15, 16, 17, 18]`
    /// — a twelve-frame budget spending ten, because two of its entries were the same photograph
    /// asked twice.
    #[test]
    fn the_want_cap_counts_photographs_not_pushes() {
        // Compare with half A ON the current shot (the ordinary state: A is pinned, the browse walks
        // B) and a twelve-frame cap. The duplicate pair is `c`/`a` = 7, and `(b+1)` = 13 also sits
        // inside the ahead run.
        let rig = Rig::new();
        rig.compare.set(true);
        rig.cmp_a.set(7);
        rig.cmp_b.set(12);
        assert_eq!(
            rig.drain_asks(16, 2, 12, 24),
            vec![7, 12, 13, 8, 9, 10, 11, 14, 15, 16, 17, 18],
            "twelve frames of budget name twelve photographs"
        );

        // …AND IT IS STILL A CAP: the same window, uncapped, walks the whole 16-ahead run.
        let rig = Rig::new();
        rig.compare.set(true);
        rig.cmp_a.set(7);
        rig.cmp_b.set(12);
        let uncapped = rig.drain_asks(16, 2, UNCAPPED, 24);
        assert!(uncapped.len() > 12 && uncapped.starts_with(&[7, 12, 13, 8, 9]));
    }

    /// v1.0.0-rc (FIX 2026-09-07, round X2 / F1) — **THE FRAME A ZOOMED ALWAYS-SHARP BROWSE IS
    /// BLOCKED ON IS NOT SPECULATION.**
    ///
    /// R1, red-first. §43's advance gate refuses to step onto `next` until `detail.cache` holds it
    /// (`detail_ready`), and the ONLY things that fill that map are this step's publish and the RAM
    /// serve one function up. At this gate `next = c + 1` is not `support::displayed_shot`, and
    /// `tick_exempt` is false because `c`'s own full-res is cached BY CONSTRUCTION (the advance
    /// only landed on `c` because the cache held it), so `c` is never in `det_sent`. Under
    /// `PublishGate::Pace` — which a browse arms itself, `GateArm::Browse`'s 200 ms motion window —
    /// the browse therefore waited `SETTINGS_PUBLISH_PACE_MS` for its own frame, every landing.
    ///
    /// FALSIFIER (L28): drop the awaited term from the publish gate's exemption and leg (a) reads
    /// `the frame a zoomed always-sharp browse blocks on is never paced`.
    #[test]
    fn the_always_sharp_browse_is_never_paced_on_the_frame_it_blocks_on() {
        // (a) THE AWAITED FRAME. `c` = 7 is cached, `det_sent` is empty, the gate is `Pace` with the
        //     last publish 100 ms ago, and the browse's advance gate is blocked on 8.
        let rig = Rig::new();
        rig.detail.cache.borrow_mut().insert(7, (slint::Image::default(), 2, 2));
        rig.awaiting(Some(8));
        let (staged, held) =
            rig.publish_decoded(8, support::PublishGate::Pace, Some(Duration::from_millis(100)));
        assert!(!held, "the frame a zoomed always-sharp browse blocks on is never paced");
        assert_eq!(staged.len(), 1, "…it crosses to the upload thread on the tick it arrives");

        // (b) …AND SPECULATION IS STILL PACED. Identical tick, nothing awaited.
        let rig = Rig::new();
        rig.detail.cache.borrow_mut().insert(7, (slint::Image::default(), 2, 2));
        let (staged, held) =
            rig.publish_decoded(8, support::PublishGate::Pace, Some(Duration::from_millis(100)));
        assert!(held, "a speculative neighbour nobody is blocked on keeps the 250 ms pace");
        assert!(staged.is_empty(), "…and stages nothing this tick");
    }

    #[test]
    fn queued_sharp_input_uploads_its_next_decoded_frame_before_the_step_is_due() {
        let app = crate::test_rig::window(1000., 700.);
        app.set_zoom(2.);
        app.set_zoom_always_sharp(true);
        let now = Instant::now();
        let nav = crate::navigation::State::new(now, now, now, now, now);
        let ask = |id, live, at| {
            let rig = Rig::new();
            let target = nav.detail_upload_target(&app, at, 7, 40, live, -1);
            let (staged, _) = rig.publish_decoded_to(id, support::PublishGate::Pace, Some(Duration::ZERO), target);
            staged.len()
        };
        nav.wheel_accum.set(4);
        assert_eq!(ask(8, true, now), 1, "the wheel already requested this step");
        assert_eq!(ask(9, true, now), 0, "the farther neighbour retains its pace");
        assert_eq!(ask(8, false, now), 0, "other publish gates retain their pace");
        assert_eq!(ask(8, true, now + Duration::from_millis(HOLD_TIMEOUT_MS + 1)), 0);
        nav.wheel_accum.set(0);
        *nav.scrubbing.borrow_mut() = true;
        *nav.held_dir.borrow_mut() = -1;
        assert_eq!(ask(6, true, now), 1, "a held arrow requests the previous sharp photo");
        app.set_zoom_always_sharp(false);
        assert_eq!(ask(6, true, now), 0);
    }

    /// v1.0.0-rc (FIX 2026-09-07, round X2 / F2) — **A DECODED FULL-RES FRAME IS NEVER LOST TO A
    /// FULL UPLOAD QUEUE.**
    ///
    /// R3, red-first. `det_sent` was cleared at dequeue, so a dropped payload is not deferred: the
    /// worker DECODES THE SAME BYTES AGAIN — 60–180 ms of nvJPEG, 700–1 100 ms through a saturated
    /// HEIC lane, seconds for a RAW develop. The fast tier at the same tick puts its frame back
    /// (`a_fast_frame_is_never_lost_to_a_full_upload_queue`, the green control).
    ///
    /// FALSIFIER (L28): restore the `Err(_) => log_event(…)` arm and this row reads
    /// `left: None right: Some(7)`.
    #[test]
    fn a_full_res_frame_is_never_lost_to_a_full_upload_queue() {
        let rig = Rig::new();
        let (parked, marked, in_channel) =
            rig.publish_into_full_queue(7, support::PublishGate::Full);
        assert_eq!(parked, Some(7), "the decoded frame is PARKED, not dropped");
        assert!(marked, "…and it is still outstanding, so nothing re-requests a decode of it");
        assert_eq!(in_channel, 1, "…and only the job that filled the queue is in it");
        assert_eq!(
            rig.detail.uploading.get(),
            None,
            "the single-flight slot is free — the frame never crossed"
        );
    }
}

/// v0.8.112 (R10): THE CAP, DRIVEN THROUGH THE REAL ENQUEUE PATH.
///
/// v0.8.111's posture tests were all pure-function tests of `admit_costly_prefetch` and friends, and
/// every one of them stayed green while the ~4 lines in `step_prefetch_fast` that DERIVE the budget
/// carried the whole round's defects: the in-flight count re-derived from a shot list that had been
/// swapped underneath it (P5/P12), the missing interactive duck (P3), and the single predicate that
/// let one relaxing measurement drop the cap along with the runway (P1/P2). These tests drive the
/// function itself — a scripted shot list, a real `FastTier`, a pre-seeded pump — and assert on the
/// queue it actually builds.
#[cfg(test)]
mod pool_posture_enqueue_tests {
    use crate::render_upload::{FAST_RETENTION_TRIM_PER_TICK, step_cache_retention, step_upload_fast};
    use super::*;

    mod prefetch_pace;
    mod stall;
    mod step_back;

    fn heic(id: usize) -> Shot {
        Shot {
            id,
            name: format!("IMG_{id:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(format!("C:/f/IMG_{id:04}.HEIC"))),
            kind: SrcKind::Heic,
            cloud_placeholder: false,
            sniffed: None,
        }
    }
    fn jpeg(id: usize) -> Shot {
        Shot { kind: SrcKind::Jpeg, jpg: Some(std::path::PathBuf::from(format!("C:/f/{id}.jpg"))), ..heic(id) }
    }
    /// v0.8.179 (W4 wave 2): a decoded fast frame that passes every one of `step_upload_fast`'s
    /// guards — live generation, live tier, unmanaged sRGB, bucket 2048, nothing cached — so the ONLY
    /// thing that can stop it reaching the upload thread is the wave's own hold.
    fn fast_frame(id: usize, gen: u64) -> Decoded {
        Decoded {
            ticket: Default::default(), id, gen, rgba: vec![0u8; 4], w: 1, h: 1, blur: Vec::new(), bw: 0, bh: 0,
            gamut: Gamut::Srgb, dim: 2048, sup: false, base: 0, derived: false, managed: false,
            l2: support::L2Deposit::Frame,
        }
    }

    /// Everything `step_prefetch_fast` needs that is not part of a row's setup. The RAM L2 is OFF
    /// (`ram_l2=false`) unless a row turns it on (the rows of `stall.rs` do), so no upload job is sent and
    /// the L2/gamut/tier handles are inert carriers — the pool path is what these rows exercise.
    struct Rig {
        fast: FastTier,
        cur_atomic: AtomicUsize,
        drain_buf: RefCell<VecDeque<Decoded>>,
        budget: Cell<u64>,
        ahead: Cell<usize>,
        behind: Cell<usize>,
        eff_win: Cell<(usize, usize)>,
        pf_win: Cell<(usize, usize)>,
        meter_win: Cell<(usize, usize)>, // v0.8.114 (V4): the meter's per-shot denominator
        l2: RefCell<L2Store>,
        gamut: AtomicU32,
        sup: AtomicBool,
        tx: std::sync::mpsc::SyncSender<UploadJob>,
        _rx: std::sync::mpsc::Receiver<UploadJob>,
        hits: Cell<u32>,
        rot: RotState,
        // v0.8.117 (F12): the step's out-cell — "the fast tier will serve `c` without help".
        c_serves: Cell<bool>,
        // v0.8.160 (P1/U3): the step's OTHER out-cell — the admission cap it actually spent.
        cap_eff: Cell<usize>,
        // v0.8.179 (W4 wave 2): the compare state the dispatch hold's exemption reads. Off for every
        // pre-existing row, which is what makes those rows byte-pins of the pre-wave behaviour.
        compare: Cell<bool>,
        cmp_a: Cell<usize>,
        cmp_b: Cell<usize>,
        // Round 2b review R2: the momentum split the step is handed (0.67, the resting forward lean,
        // unless a row browses backward).
        split: Cell<f32>,
        preview_priority: crate::navigation::PreviewPriority,
        // The cloud-only round: the workers' notes of files found only in the cloud.
        cloud: support::CloudNotes,
        // Nearby photos (2 November): the let-through the step is handed. 0 for every other row.
        open_near: Cell<usize>,
    }

    impl Rig {
        fn new() -> Rig {
            let (tx, _rx) = std::sync::mpsc::sync_channel::<UploadJob>(64);
            Rig {
                fast: FastTier::new(),
                cur_atomic: AtomicUsize::new(0),
                drain_buf: RefCell::new(VecDeque::new()),
                // 150 × 22 MB: the byte budget is not what limits these rows — the posture is.
                budget: Cell::new(150 * 22_000_000),
                ahead: Cell::new(105),
                behind: Cell::new(35),
                eff_win: Cell::new((0, 0)),
                pf_win: Cell::new((0, 0)),
                meter_win: Cell::new((0, 0)),
                l2: RefCell::new(L2Store::new(0, 32_000_000_000)),
                gamut: AtomicU32::new(Gamut::Srgb.to_i32() as u32),
                sup: AtomicBool::new(false),
                tx,
                _rx,
                hits: Cell::new(0),
                rot: RotState::new(true),
                c_serves: Cell::new(false),
                cap_eff: Cell::new(0),
                compare: Cell::new(false),
                cmp_a: Cell::new(0),
                cmp_b: Cell::new(0),
                split: Cell::new(0.67),
                preview_priority: crate::navigation::PreviewPriority::default(),
                cloud: Mutex::new(HashSet::new()),
                open_near: Cell::new(0),
            }
        }

        /// One tick of the real prefetch step, with the v0.8.114 posture (`derive_c = false`).
        /// Every pre-existing row goes through here, so each is a byte-pin of the pre-derive
        /// enqueue: v0.8.115's parameter may not move one of them.
        fn tick(
            &self,
            c: usize,
            shots: &[Shot],
            cost: support::FastCostView,
            cap: usize,
            interactive_busy: bool,
        ) -> Vec<usize> {
            self.tick_derive(c, shots, cost, cap, interactive_busy, false)
        }

        /// …and the same tick with the DERIVE decision made explicit (v0.8.115).
        fn tick_derive(
            &self,
            c: usize,
            shots: &[Shot],
            cost: support::FastCostView,
            cap: usize,
            interactive_busy: bool,
            derive_c: bool,
        ) -> Vec<usize> {
            self.tick_posture(c, shots, cost, cap, interactive_busy, derive_c, false, None)
        }

        /// v0.8.157 (§4/§5): …and the same tick with the two NEW posture terms made explicit. Every
        /// pre-existing row above reaches it with `settings_throttle = false, lane_cap = None`, which
        /// is the wave's own claim about itself — the default changes nothing — stated as a
        /// compile-time fact rather than a sentence in a commit message.
        fn tick_posture(
            &self,
            c: usize,
            shots: &[Shot],
            cost: support::FastCostView,
            cap: usize,
            interactive_busy: bool,
            derive_c: bool,
            settings_throttle: bool,
            lane_cap: Option<usize>,
        ) -> Vec<usize> {
            self.tick_gate(
                c, shots, cost, cap, interactive_busy, derive_c, settings_throttle, lane_cap,
                false, false,
            )
        }

        /// v0.8.179 (W4 wave 2): …and the same tick with the FAST HOLD and the RAM-L2 arm made
        /// explicit. Every pre-existing row above reaches it through `tick_posture`, which passes
        /// `fast_hold = false` + `ram_l2 = false`.
        ///
        /// What that buys, stated honestly (it was called "a compile-time fact" and it is a weaker
        /// and more useful thing than that): the compiler pins that no caller of `tick`/`tick_derive`
        /// /`tick_posture` can choose a hold, so none of the ~20 pre-wave rows can be silently
        /// re-pointed at a held tick by a later edit. The byte-identity of an unheld tick is the
        /// RUNTIME consequence — those rows still pass, unchanged, and that is the evidence.
        fn tick_gate(
            &self,
            c: usize,
            shots: &[Shot],
            cost: support::FastCostView,
            cap: usize,
            interactive_busy: bool,
            derive_c: bool,
            settings_throttle: bool,
            lane_cap: Option<usize>,
            fast_hold: bool,
            ram_l2: bool,
        ) -> Vec<usize> {
            self.tick_eff(
                c, shots, cost, cap, interactive_busy, derive_c, settings_throttle, lane_cap,
                fast_hold, ram_l2, false,
            )
        }

        /// v0.8.195 (EFFICIENCY MODE): …and the same tick with the POSTURE made explicit. Every
        /// pre-existing row above reaches it through `tick_gate`, which passes `efficiency = false` —
        /// so the compiler pins that none of the ~20 pre-round rows can be silently re-pointed at an
        /// engaged tick by a later edit, and their staying green is the evidence that the posture's
        /// released state is byte-identical.
        fn tick_eff(
            &self,
            c: usize,
            shots: &[Shot],
            cost: support::FastCostView,
            cap: usize,
            interactive_busy: bool,
            derive_c: bool,
            settings_throttle: bool,
            lane_cap: Option<usize>,
            fast_hold: bool,
            ram_l2: bool,
            efficiency: bool,
        ) -> Vec<usize> {
            self.tick_mode_full(
                c, shots, cost, cap, interactive_busy, derive_c, settings_throttle, lane_cap,
                fast_hold, ram_l2,
                // v0.8.196 (WAVE 2): the bool becomes the whole derivation. Round 2a: `true` is
                // Power saver (Efficiency mode's arithmetic) on its DEFAULT arm on an 18-worker box —
                // the honest answer for a rig that has decoded nothing and benchmarked nothing: N=8,
                // ahead=12, behind=3, ceiling 12, the kept window 24 + 6. `false` is Performance.
                support::mode_limits(
                    if efficiency { support::MODE_POWER_SAVER } else { support::MODE_PERFORMANCE },
                    support::CustomLimits::BALANCED_COPY,
                    None, 18, 30.0, None, None, None,
                ),
            )
        }

        /// 2026-10-26 (round 2a): one tick in a given mode's limits, with the other terms at their
        /// defaults (no derive, no throttle, no lane cap, no hold, no RAM L2).
        fn tick_mode(
            &self,
            c: usize,
            shots: &[Shot],
            cost: support::FastCostView,
            cap: usize,
            interactive_busy: bool,
            limits: support::EfficiencyLimits,
        ) -> Vec<usize> {
            self.tick_mode_full(c, shots, cost, cap, interactive_busy, false, false, None, false, false, limits)
        }

        fn tick_mode_full(
            &self,
            c: usize,
            shots: &[Shot],
            cost: support::FastCostView,
            cap: usize,
            interactive_busy: bool,
            derive_c: bool,
            settings_throttle: bool,
            lane_cap: Option<usize>,
            fast_hold: bool,
            ram_l2: bool,
            limits: support::EfficiencyLimits,
        ) -> Vec<usize> {
            // v0.8.117 (F12): seeded false every tick, exactly as the production call site does —
            // the step only writes it when it actually classifies `c`.
            self.c_serves.set(false);
            step_prefetch_fast(
                c, shots.len(), shots, &self.cur_atomic, &self.drain_buf, &self.fast,
                &self.compare, &self.cmp_a, &self.cmp_b, &self.budget,
                &self.ahead, &self.behind, &self.eff_win, &self.pf_win, &self.meter_win, cost,
                // v0.8.160 (P1/U3): the SHIPPED cap and the lever, handed over separately exactly as
                // the production call site hands them over. v0.8.157's rig pre-composed them with
                // `admission_cap` — mirroring the defect, which is why ROW 14 could not see it.
                cap, &self.cap_eff, settings_throttle, lane_cap,
                self.split.get(), &self.preview_priority,
                1, &self.l2, ram_l2, 2048, &self.gamut, &self.sup, &self.tx, &self.hits,
                false, interactive_busy, derive_c, &self.c_serves, &self.rot, fast_hold,
                self.open_near.get(), limits, &self.cloud,
            );
            let p = self.fast.pump.0.lock().unwrap();
            p.queue.iter().copied().collect()
        }

        /// Simulate the pool popping everything it was handed (what the workers do), so the next
        /// tick sees the in-flight state a real one would.
        ///
        /// v0.8.114 (V9): through `support::pump_pop` — the SAME function the production pool
        /// worker calls (and, on `macos-prototype`, the elastic pool's `try_fast`). v0.8.112's rig
        /// re-implemented the hand-off, which is why ROW 1's stated falsifier did not bite: deleting
        /// the production bump left all six integration rows green.
        fn pop_all(&self) {
            let mut p = self.fast.pump.0.lock().unwrap();
            while support::pump_pop(&mut p).is_some() {}
        }

        /// v0.8.179 (W4 wave 2): one tick of `step_upload_fast` at the given gate, returning the ids
        /// that actually crossed to the upload thread. `uploading` is cleared first, exactly as the
        /// real drain does between ticks — without it the ≤2 in-flight guard would return early on
        /// tick 2 and the rig would be measuring that guard instead of the hold.
        fn publish_fast(
            &self,
            c: usize,
            gen_now: u64,
            rx: &Receiver<Decoded>,
            fast_hold: bool,
        ) -> Vec<usize> {
            self.fast.uploading.borrow_mut().clear();
            step_upload_fast(
                c, 40, gen_now, rx, &self.drain_buf, true, &self.fast, &self.compare, &self.cmp_a,
                &self.cmp_b, &self.gamut, &self.sup, &self.tx, &self.rot, fast_hold,
            );
            self._rx
                .try_iter()
                .map(|j| match j {
                    UploadJob::Fast { d, .. } => d.id,
                    UploadJob::FromRam { id, .. } => id,
                    _ => usize::MAX,
                })
                .collect()
        }

        /// What is still waiting in `drain_buf` — the buffer the publish hold parks frames IN.
        fn buffered_ids(&self) -> Vec<usize> {
            self.drain_buf.borrow().iter().map(|d| d.id).collect()
        }

        /// v0.8.179 (W4 wave 2): the RAM-L2 serves this tick sent, by id.
        fn served_from_ram(&self) -> Vec<usize> {
            self._rx
                .try_iter()
                .filter_map(|j| match j {
                    UploadJob::FromRam { id, .. } => Some(id),
                    _ => None,
                })
                .collect()
        }

        /// The `costly=N/CAP` field's numerator, computed exactly as `step_perf_log` computes it.
        fn costly_n(&self, c: usize) -> usize {
            let p = self.fast.pump.0.lock().unwrap();
            p.costly_count() - usize::from(p.costly_inflight.contains(&c))
        }
    }

    /// The software-HEVC lane, on BOTH trunks: `heic_accelerated=false` explicitly, so this suite is
    /// not silently inert on macOS (where the real view answers "hardware, never costly").
    fn costly_view() -> support::FastCostView {
        support::FastCostView::for_test(0, 0, false)
    }
    /// …and the RELAXED state: HEIC has a landed measurement saying "cheap" (the runway class), while
    /// its lane prior — the only thing the cap consults — is unchanged.
    fn relaxed_view() -> support::FastCostView {
        support::FastCostView::for_test(support::FastCostView::bit_of(SrcKind::Heic), 0, false)
    }

    #[test]
    fn camera_cache_prepares_both_sides_and_only_sharpens_the_displayed_photo_at_rest() {
        use crate::camera_view::Rendition;
        let rig = Rig::new();
        let shots: Vec<_> = (0..7).map(jpeg).collect();
        let source = (6000, 4000);
        let entry = |rendition| FastEntry {
            img: slint::Image::default(), w: 1620, h: 1080,
            blur: Arc::from([]), bw: 0, bh: 0, dim: 2048, turns: 0, rendition,
        };
        let tick = || rig.tick(3, &shots, relaxed_view(), 8, false);
        let queue = tick();
        assert!(queue.contains(&2) && queue.contains(&4));
        for i in 0..shots.len() {
            rig.fast.cache.borrow_mut().insert(i, entry(Rendition::Camera { source }));
        }
        rig.fast.camera.configure_for_test([Some(3), None], [3400, 2200], 2048, true, true, false);
        assert!(tick().is_empty());
        rig.fast.camera.configure_for_test([Some(3), None], [3400, 2200], 2048, true, true, true);
        assert_eq!(tick(), vec![3]);
        rig.fast.camera.configure_for_test([Some(3), None], [1500, 1000], 2048, true, true, true);
        assert!(tick().is_empty());

        // Three ordinary-cost renditions, just two slots. The distant full browsing picture
        // survives the temporary picture even when the temporary one is closer to the stage.
        let mut cache = FastCache::default();
        cache.insert(3, entry(Rendition::Camera { source }));
        cache.insert(4, entry(Rendition::First { source }));
        cache.insert(6, entry(Rendition::Main));
        let bytes = 2 * 1620 * 1080 * 4;
        crate::render_upload::evict_fast_window_aware(&mut cache, 3, (3, 3), bytes, 2, &|i| i == 3, usize::MAX);
        assert!(cache.contains_key(&3) && cache.contains_key(&6) && !cache.contains_key(&4));
    }

    /// 2026-10-26 (round 2a) — plan test 8 (L29): **POWER SAVER KEEPS 24 AHEAD AND 6 BEHIND — BELOW
    /// THE OLD 22 + 8 MINIMUM — AND THE SCHEDULER RUNS THERE**, tick after tick of a forward browse,
    /// every admission inside the kept window and inside the decode reach, a capful at a time.
    ///
    /// FALSIFIER (L28): drop `mode_window` from the step and the window reads the 95 + 47 a card this
    /// size keeps in Performance; bound the lead side regardless of direction and the backward row of
    /// `mode_window` reddens.
    #[test]
    fn power_saver_keeps_24_ahead_6_behind_and_the_scheduler_runs_there() {
        let shots: Vec<Shot> = (0..200).map(jpeg).collect();
        let cap = support::costly_prefetch_cap(18);
        let ps = support::mode_limits(support::MODE_POWER_SAVER, support::CustomLimits::BALANCED_COPY, None, 18, 30.0, None, None, None);
        let rig = Rig::new();
        let mut dispatched = HashSet::new();
        for c in 100..110usize {
            let q = rig.tick_mode(c, &shots, costly_view(), cap, false, ps);
            assert_eq!(rig.eff_win.get(), (24, 6), "c={c}: the kept window is 24 + 6, below the old 8 behind");
            assert!(q.contains(&c), "c={c}: the displayed photo is always served");
            assert!(q.len() <= ps.concurrency + 1, "c={c}: a capful at a time: {q:?}");
            for &i in q.iter().filter(|&&i| i != c) {
                assert!(i <= c + ps.ahead && i + ps.behind >= c, "c={c}: {i} is inside the decode reach");
                assert!(i <= c + 24 && i + 6 >= c, "c={c}: {i} is inside the kept window");
            }
            dispatched.extend(q.iter().copied());
            // The pool takes the capful and finishes it, so the next tick has a budget again.
            rig.pop_all();
            let mut p = rig.fast.pump.0.lock().unwrap();
            p.inflight.clear();
            p.costly_inflight.clear();
        }
        assert!(dispatched.len() > ps.concurrency + 1, "the scheduler kept running: {dispatched:?}");
        assert!(
            dispatched.iter().max().copied().unwrap_or(0) > 100 + ps.ahead,
            "…and its reach moved with the browse: {dispatched:?}"
        );
        // Browsing backward, the lead is behind (the split leans the other way).
        assert_eq!(support::mode_window((95, 47), 0.3, ps), (6, 24));
        // Performance through the same rig keeps the card's own window.
        let perf = Rig::new();
        let _ = perf.tick_mode(100, &shots, costly_view(), cap, false, support::EfficiencyLimits::RELEASED);
        assert_eq!(perf.eff_win.get(), (95, 47), "Turbo is untouched");
        // Balanced keeps about two seconds at its 20/s.
        let bal = Rig::new();
        let b = support::mode_limits(support::MODE_BALANCED, support::CustomLimits::BALANCED_COPY, None, 18, 30.0, None, None, None);
        let _ = bal.tick_mode(100, &shots, costly_view(), cap, false, b);
        assert_eq!(bal.eff_win.get(), (40, 10));
    }

    /// 2026-10-28 (the cloud-only round, design 3–4) — **NOTHING AHEAD IS DOWNLOADED, AND THE PHOTOS
    /// ON SCREEN STILL ARE.** A photo whose preview file a worker found only in the cloud is not
    /// queued again this folder; the current photo and the Compare halves are queued all the same
    /// (owner answer 4: they may download). Every queued photo but those is marked for the worker's
    /// own check, so a file freed up after the scan is caught there too. Another folder's note, and a
    /// note for a file the preview does not read, hold nothing back.
    ///
    /// FALSIFIER (L28): drop the notes filter in `step_prefetch_fast` and 101 is queued; drop the
    /// `displayed` exemption and the current photo is missing; skip the mark and the marked row reddens.
    #[test]
    fn previews_ahead_skip_a_noted_cloud_file_and_mark_the_rest() {
        let shots: Vec<Shot> = (0..200).map(jpeg).collect();
        let rig = Rig::new();
        for i in [100usize, 101, 102] {
            rig.cloud.lock().unwrap().insert((1, i, support::CloudFile::Finished));
        }
        rig.cloud.lock().unwrap().insert((0, 103, support::CloudFile::Finished)); // another folder's
        rig.cloud.lock().unwrap().insert((1, 104, support::CloudFile::Raw)); // not what a preview reads
        let tick = || rig.tick_mode(100, &shots, support::FastCostView::inert(), usize::MAX, false, support::EfficiencyLimits::RELEASED);
        let q = tick();
        assert!(q.contains(&100), "the current photo is asked for though noted: viewing may download");
        assert!(!q.contains(&101) && !q.contains(&102), "a noted photo ahead is not asked for again: {q:?}");
        assert!(q.contains(&99) && q.contains(&103) && q.contains(&104), "the rest of the window is");
        {
            let p = rig.fast.pump.0.lock().unwrap();
            assert!(!p.local_only_q.contains(&100), "the photo on screen is not marked");
            assert!(q.iter().filter(|&&i| i != 100).all(|i| p.local_only_q.contains(i)), "every other queued photo is");
        }
        // Compare: both halves are on screen, so a noted half is asked for, unmarked.
        rig.pop_all();
        {
            let mut p = rig.fast.pump.0.lock().unwrap();
            p.inflight.clear();
            p.costly_inflight.clear();
        }
        rig.compare.set(true);
        rig.cmp_a.set(100);
        rig.cmp_b.set(102);
        let q = tick();
        assert!(q.contains(&102), "a Compare half is a photo on screen: {q:?}");
        assert!(!q.contains(&101), "…its noted neighbour is not");
        assert!(!rig.fast.pump.0.lock().unwrap().local_only_q.contains(&102), "…and the half is unmarked");
    }

    /// Round 2b review R2 (Codex): **CUSTOM UNLIMITED PREPARES ITS WHOLE KEPT WINDOW IN EITHER
    /// DIRECTION.** 40 ahead and 10 behind, cheap JPEGs, nothing cached, an ample card. Browsing
    /// backward the kept window is 10 photos up and 40 down (60–110 at photo 100); forward it is
    /// 90–140. Each tick the pool takes the capful and finishes it (the frames enter the cache), so a
    /// range that excludes photos and a work cap that only delays them are told apart: every photo of
    /// the kept window is prepared in time, and none outside it.
    ///
    /// FALSIFIER (L28): drop the direction from `support::efficiency_runway_window` (the lead always on
    /// the increasing side) and 60–89 are never asked for browsing backward.
    #[test]
    fn custom_unlimited_prepares_its_kept_window_in_either_direction() {
        let app = crate::test_rig::boot(1400.0, 900.0);
        let shots: Vec<Shot> = (0..200).map(jpeg).collect();
        let cap = support::costly_prefetch_cap(18);
        let custom = support::CustomLimits {
            fps: support::CUSTOM_FPS_UNLIMITED,
            previews: (40, 10),
            ..support::CustomLimits::BALANCED_COPY
        };
        let un = support::mode_limits(support::MODE_CUSTOM, custom, None, 18, 30.0, None, None, None);
        assert!(un.engaged && !un.ceiling_fps.is_finite(), "Unlimited: {un:?}");
        let entry = || FastEntry {
            rendition: Default::default(),
            img: slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1)),
            w: 4,
            h: 3,
            blur: Arc::from(vec![0u8; 4].into_boxed_slice()),
            bw: 1,
            bh: 1,
            dim: 2048,
            turns: 0,
        };
        for (split, kept, lo, hi) in [(0.3f32, (10usize, 40usize), 60usize, 110usize), (0.67, (40, 10), 90, 140)] {
            let rig = Rig::new();
            rig.split.set(split);
            let mut prepared = HashSet::new();
            for _ in 0..40 {
                let q = rig.tick_mode(100, &shots, costly_view(), cap, false, un);
                assert_eq!(rig.eff_win.get(), kept, "split {split}: the kept window");
                rig.pop_all();
                {
                    let mut p = rig.fast.pump.0.lock().unwrap();
                    p.inflight.clear();
                    p.costly_inflight.clear();
                }
                for &i in &q {
                    rig.fast.cache.borrow_mut().insert(i, entry());
                    prepared.insert(i);
                }
            }
            let want: HashSet<usize> = (lo..=hi).collect();
            let mut missing: Vec<usize> = want.difference(&prepared).copied().collect();
            missing.sort_unstable();
            assert!(missing.is_empty(), "split {split}: never prepared: {missing:?}");
            assert!(prepared.is_subset(&want), "split {split}: nothing outside the kept window: {prepared:?}");
            let reading = crate::browse_limits::step_cache_meter(
                &app, 100, shots.len(), None, &rig.fast.cache, &RefCell::new(Default::default()),
                &rig.eff_win, &rig.meter_win, "", &Default::default(), &shots, &rig.cloud, 1, false,
            ).unwrap();
            assert_eq!((reading.before, reading.after), ((kept.1, kept.1), (kept.0, kept.0)));
            assert_eq!(app.get_cache_meter_tip().as_str(), format!("Cache: behind {0}/{0}, ahead {1}/{1}", kept.1, kept.0));
        }
    }

    /// 2026-10-26 (round 2a review R1): **A MODE CHANGE TRIMS A WARM PREVIEW CACHE WITHOUT WAITING FOR
    /// AN UPLOAD.** A Performance cache full of previews, a switch to Balanced or Power saver, and a
    /// settled browse whose window is already cached: no frame lands, so the insert's eviction never
    /// runs. The per-tick retention (`step_cache_retention`, at the end of `step_upload_drain`) brings
    /// the cache to the mode's count, keeps the window, and never takes the photo on screen, the far
    /// Compare half, the hovered Review tile or the awaited frame.
    ///
    /// The row drives `step_cache_retention` itself, tick by tick (its call at the end of the drain was a check of
    /// the source's text, removed in the clean-up's step 1.0).
    ///
    /// FALSIFIER (L28): see `step_cache_retention`; let it skip the mode's count (`keep`) and the "the cache is the
    /// mode's count" row reddens.
    #[test]
    fn a_mode_change_trims_a_warm_preview_cache_without_waiting_for_an_upload() {
        let entry = || FastEntry {
            rendition: Default::default(),
            img: slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1)),
            w: 4,
            h: 3,
            blur: Arc::from(vec![0u8; 4].into_boxed_slice()),
            bw: 1,
            bh: 1,
            dim: 2048,
            turns: 0,
        };
        let (c, len) = (100usize, 400usize);
        // A warm Performance cache around the photo on screen, plus the three photos no eviction may
        // take: the far Compare half (300), the hovered Review tile (5) and the awaited frame (250).
        let warm = || {
            let cache = RefCell::new(FastCache::new());
            for i in (41..=160).chain([5, 250, 300]) {
                cache.borrow_mut().insert(i, entry());
            }
            cache
        };
        let compare = Cell::new(true);
        let (cmp_a, cmp_b) = (Cell::new(c), Cell::new(300usize));
        let hover = Cell::new(Some(5usize));
        let awaited = 250i64;
        let detail = RefCell::new(DetailCache::new());
        let order = RefCell::new(crate::identity::ShotQueue::new());
        let fast_gen = Cell::new(0u64);
        let tick = |cache: &RefCell<FastCache>, win: (usize, usize), keep: usize| {
            step_cache_retention(
                c, len, &compare, &cmp_a, &cmp_b, &hover, awaited, cache, &Cell::new(win),
                &Cell::new(u64::MAX), keep, &fast_gen, &detail, &order, 6, u64::MAX, None,
            );
        };
        for mode in [support::MODE_BALANCED, support::MODE_POWER_SAVER] {
            let limits = support::mode_limits(mode, support::CustomLimits::BALANCED_COPY, None, 18, 30.0, None, None, None);
            let win = support::mode_window((95, 47), 0.75, limits);
            let keep = limits.keep_count().expect("a limited mode keeps a count");
            let cache = warm();
            assert_eq!(cache.borrow().len(), 123);
            // One tick releases a few; the following ticks finish the job and then settle.
            tick(&cache, win, keep);
            assert_eq!(cache.borrow().len(), 123 - FAST_RETENTION_TRIM_PER_TICK, "mode {mode}: a few a tick");
            for _ in 0..64 {
                tick(&cache, win, keep);
            }
            let cache = cache.borrow();
            assert_eq!(cache.len(), keep, "mode {mode}: the cache is the mode's count, window {win:?}");
            for i in [c, 300, 5, 250] {
                assert!(cache.contains_key(&i), "mode {mode}: {i} is protected");
            }
            for i in c - win.1..=c + win.0 {
                assert!(cache.contains_key(&i), "mode {mode}: {i} is inside the kept window and stays");
            }
        }
        // Performance keeps its own count limit: a warm cache under it loses nothing.
        let cache = warm();
        for _ in 0..8 {
            tick(&cache, (95, 47), 150);
        }
        assert_eq!(cache.borrow().len(), 123, "Turbo releases nothing");
    }

    /// 2026-10-26 (round 2a review R2): **THE SHARP-PHOTO CACHE KEEPS TO THE MODE'S ALLOWANCE, AND
    /// ASKS ONLY FOR WHAT CAN STAY.** Six 8000 × 8000 frames are 1.536 GB, within the six-entry count
    /// cap and an ordinary 4 GB card budget, but over Power saver's 1 GiB. While zoomed, the cache
    /// retains to the allowance (oldest first, the photo on screen always kept), the zoomed window and
    /// the want-list ceiling are sized from the same number, and the ordinary unzoomed 3 + 1 keeps
    /// the card's own budget.
    ///
    /// FALSIFIER (L28): see `step_cache_retention`; size `detail_wanted_cap` past the allowance and the
    /// want-list row reddens.
    #[test]
    fn the_sharp_photo_cache_keeps_to_the_mode_allowance_and_asks_only_for_what_can_stay() {
        let seed = |dims: &[(usize, u32, u32)]| {
            let detail = RefCell::new(DetailCache::new());
            let order = RefCell::new(crate::identity::ShotQueue::new());
            for &(i, w, h) in dims {
                let img = slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1));
                detail.borrow_mut().insert(i, (img, w, h));
                order.borrow_mut().push_back(i);
            }
            (detail, order)
        };
        let bytes = |d: &RefCell<DetailCache>| -> u64 {
            d.borrow().values().map(|(_, w, h)| *w as u64 * *h as u64 * 4).sum()
        };
        let kept = |o: &RefCell<crate::identity::ShotQueue>| o.borrow().places();
        let fast = RefCell::new(FastCache::new());
        let fast_gen = Cell::new(0u64);
        let run = |c: usize, cmp: Option<(usize, usize)>, d: &RefCell<DetailCache>, o: &RefCell<crate::identity::ShotQueue>, retain: u64| {
            let (a, b) = cmp.unwrap_or((c, c));
            step_cache_retention(
                c, 400, &Cell::new(cmp.is_some()), &Cell::new(a), &Cell::new(b), &Cell::new(None), -1, &fast,
                &Cell::new((3, 1)), &Cell::new(u64::MAX), 150, &fast_gen, d, o, 6, retain, None,
            );
        };
        let card = 4_000_000_000u64;
        let ps = support::mode_limits(support::MODE_POWER_SAVER, support::CustomLimits::BALANCED_COPY, None, 18, 30.0, None, None, None);
        let bal = support::mode_limits(support::MODE_BALANCED, support::CustomLimits::BALANCED_COPY, None, 18, 30.0, None, None, None);
        let ps_retain = card.min(ps.detail_bytes_max);
        // Codex's case: six 8000 × 8000 frames, the photo on screen (15) the newest.
        let six: Vec<(usize, u32, u32)> = (10..16).map(|i| (i, 8000, 8000)).collect();
        let (d, o) = seed(&six);
        assert_eq!(bytes(&d), 1_536_000_000);
        run(15, None, &d, &o, ps_retain);
        assert!(bytes(&d) <= ps.detail_bytes_max, "within Eco's allowance: {}", bytes(&d));
        assert_eq!(kept(&o), vec![12, 13, 14, 15], "the oldest go first; the photo on screen stays");
        // Mixed sizes: still within the allowance, the photo on screen kept.
        let (d, o) = seed(&[(20, 8000, 8000), (21, 6000, 4000), (22, 8192, 5464), (23, 8000, 8000), (24, 4000, 3000), (25, 8000, 8000)]);
        assert!(bytes(&d) > ps.detail_bytes_max);
        run(25, None, &d, &o, ps_retain);
        assert!(bytes(&d) <= ps.detail_bytes_max, "{}", bytes(&d));
        assert_eq!(kept(&o), vec![21, 22, 23, 24, 25], "one 8000 x 8000 goes, the rest fit");
        // Balanced's 2 GiB holds all six.
        let (d, o) = seed(&six);
        run(15, None, &d, &o, card.min(bal.detail_bytes_max));
        assert_eq!(kept(&o).len(), 6, "Balanced keeps them");
        // Unzoomed, the ordinary 3 + 1 keeps the card's own budget, as before round 2a.
        let (d, o) = seed(&six);
        run(15, None, &d, &o, card);
        assert_eq!(kept(&o).len(), 6, "the card budget, not the mode's allowance");
        // The one exception: the photos on screen stay even past the allowance.
        let (d, o) = seed(&[(50, 16000, 10000), (51, 16000, 10000), (52, 8000, 8000)]);
        run(50, Some((50, 51)), &d, &o, ps_retain);
        assert_eq!(kept(&o), vec![50, 51], "both Compare halves stay; the neighbour goes");
        // What the window asks for is what can stay: the zoomed window and the want-list ceiling come
        // from the same allowance.
        let est = 8000u64 * 8000 * 4;
        let wide = zoomed_detail_ahead(ps_retain, est);
        let (ahead, behind) = support::mode_detail_window(wide, if wide >= 4 { 2 } else { 1 }, ps);
        assert!((ahead + behind + 1) as u64 * est <= ps_retain, "{ahead} + {behind}");
        assert!(support::detail_wanted_cap(ps_retain, est, 6, false) as u64 * est <= ps_retain);
    }

    /// 2026-10-26 (round 2a): **BALANCED RATIONS A CHEAP FOLDER WITHOUT PAUSING; POWER SAVER STILL
    /// PAUSES; A FOLDER PERFORMANCE PAUSES FOR PAUSES IN BALANCED TOO, AND KEEPS ITS CAP.**
    ///
    /// The pause (`interactive_busy`: the on-screen photo's full-resolution decode is pending) zeroes
    /// the capped budget. Balanced caps every speculative frame to size its decodes to its speed, and
    /// Balanced is the default: pausing all of them while the user steps through JPEGs would make the
    /// default browse worse than Performance's. "Limits only take away" holds the other two rows.
    ///
    /// FALSIFIER (L28): drop the `!eff.quiet` / `any_base` terms from `pause` (pause every limited
    /// mode) and the first row reddens; drop `|| any_base` from the cap and the costly row admits
    /// Balanced's 14 instead of the shipped 4.
    #[test]
    fn balanced_rations_a_cheap_folder_without_pausing_and_power_saver_still_pauses() {
        let jpegs: Vec<Shot> = (0..200).map(jpeg).collect();
        let heics: Vec<Shot> = (0..200).map(heic).collect();
        let cap = support::costly_prefetch_cap(18);
        let at = |mode: u8, ms: f32| support::mode_limits(mode, support::CustomLimits::BALANCED_COPY, Some(ms), 18, 30.0, None, None, None);
        let bal = at(support::MODE_BALANCED, 100.0);
        let q = Rig::new().tick_mode(100, &jpegs, costly_view(), cap, true, bal);
        assert_eq!(q.len(), bal.concurrency + 1, "Balanced keeps preparing ahead while the full-res is pending: {q:?}");
        let q = Rig::new().tick_mode(100, &jpegs, costly_view(), cap, true, at(support::MODE_POWER_SAVER, 100.0));
        assert_eq!(q, vec![100], "Eco pauses, as Efficiency mode did");
        // A costly folder: Performance pauses, and so does Balanced.
        let q = Rig::new().tick_mode(100, &heics, costly_view(), cap, true, bal);
        assert_eq!(q, vec![100], "Balanced pauses wherever Turbo does");
        // …and never spends more than Performance's cap there, however slow the folder.
        let slow = at(support::MODE_BALANCED, 900.0);
        assert!(slow.concurrency > cap, "premise: Balanced's own number is above the shipped cap");
        let q = Rig::new().tick_mode(100, &heics, costly_view(), cap, false, slow);
        assert_eq!(q.len(), cap + 1, "the shipped costly cap stands: {q:?}");
        let perf = Rig::new().tick_mode(100, &heics, costly_view(), cap, false, support::EfficiencyLimits::RELEASED);
        assert_eq!(q.len(), perf.len(), "…exactly Turbo's");
        // …and the Settings-open throttle (which caps every format in Performance) keeps that cap too.
        let q = Rig::new().tick_mode_full(100, &jpegs, costly_view(), cap, false, false, true, None, false, false, slow);
        assert_eq!(q.len(), cap + 1, "Settings open: Turbo's cap, never Balanced's 14: {q:?}");
        let perf = Rig::new().tick_posture(100, &jpegs, costly_view(), cap, false, false, true, None);
        assert_eq!(q.len(), perf.len());
        // Balanced does NOT hold the stale-upgrade sweep (Power saver's cut).
        assert!(!bal.quiet);
    }

    /// ROW 1 — THE BUDGET HONOURS THE COUNTER, and the counter is a fact about the pool rather than a
    /// re-reading of the shot list.
    ///
    /// FALSIFIER (L28): restore v0.8.111's `p.inflight.iter().filter(|i| shots.get(i) is costly)` and
    /// the folder-swap row fails — the surviving decode sits past the new folder's end, `shots.get`
    /// returns None, and the new folder is handed the FULL cap on top of a decode that is still
    /// running. Drop the `costly_inflight` bump inside `support::pump_pop` — the ONE function the
    /// production pool worker, the mac elastic pool's `try_fast` and this rig's `pop_all` all call
    /// (v0.8.114, V9) — and the second-tick row fails: the cap would never see its own dispatches
    /// and would re-grant a full capful every tick.
    #[test]
    fn the_enqueue_budget_counts_what_the_pool_is_actually_decoding() {
        let shots: Vec<Shot> = (0..100).map(heic).collect();
        let rig = Rig::new();
        let cap = support::costly_prefetch_cap(18);

        // Cold: the displayed shot plus exactly the cap's worth of speculation.
        let q = rig.tick(50, &shots, costly_view(), cap, false);
        assert_eq!(q.len(), 1 + cap, "c + the 4-decode costly budget, not the 140-index window");
        assert!(q.contains(&50), "the displayed shot is always in");

        // Keep the popped workers alive through the list change.
        let workers: Vec<_> = {
            let mut pump = rig.fast.pump.0.lock().unwrap();
            std::iter::from_fn(|| pump.pop_request(0)).collect()
        };
        let q = rig.tick(50, &shots, costly_view(), cap, false);
        assert!(q.is_empty(), "cap spent by the in-flight decodes — no second batch on top");
        assert_eq!(rig.costly_n(50), cap, "…and the COUNT — the displayed shot excluded — is the cap");
        {
            let p = rig.fast.pump.0.lock().unwrap();
            assert_eq!(
                p.costly_inflight.len(),
                cap + 1,
                "v0.8.114: cap+1 decodes are genuinely on the box — the capful plus the displayed \
                 shot's own frame, which is now MARKED (it was invisible to the cap in v0.8.112)"
            );
            assert!(p.costly_inflight.contains(&50), "the displayed shot's decode is a costly decode");
        }

        // THE FOLDER SWAP (P5/P12): a much SHORTER folder, its indices unrelated to the ones still
        // decoding. They still spend costly seats while the old workers are running.
        rig.fast.pump.0.lock().unwrap().land_list(1, Default::default(), 50, None, 0, false, None);
        rig.fast.on_folder_swap();
        let short: Vec<Shot> = (0..6).map(heic).collect();
        let q = rig.tick(0, &short, costly_view(), cap, false);
        assert_eq!(
            q, vec![0],
            "the new folder gets its displayed shot and NOTHING speculative while the four old \
             speculative decodes and the former displayed photo still occupy workers"
        );
        drop(workers);
        assert_eq!(rig.fast.pump.0.lock().unwrap().costly_count(), 0);
    }

    /// ROW 2 — THE DISPLAYED SHOT, both ways: it is admitted whatever the budget says, and its own
    /// decode never consumes a speculative slot.
    ///
    /// FALSIFIER (L28): drop the `i != c` exemption in `admit_costly_prefetch` and the first row
    /// fails — the frame the user is looking at would queue behind speculation, which is the whole
    /// bug. Count `c` in the in-flight term and the second row fails: the exemption would be
    /// one-way, granting 3 speculative slots of a 4 cap while the user's own frame decoded.
    #[test]
    fn the_displayed_shot_is_exempt_at_enqueue_and_in_the_count() {
        let shots: Vec<Shot> = (0..100).map(heic).collect();
        let rig = Rig::new();
        let cap = support::costly_prefetch_cap(18);

        // Budget zero (an interactive decode is running): `c` still goes through.
        assert_eq!(rig.tick(50, &shots, costly_view(), cap, true), vec![50]);

        // Now put `c`'s own decode in flight, marked costly, and step to the same shot: the cap must
        // still offer its full share.
        rig.pop_all();
        {
            let mut p = rig.fast.pump.0.lock().unwrap();
            p.costly_inflight.insert(50); // as if 50 had been dispatched as prefetch, then displayed
        }
        let q = rig.tick(50, &shots, costly_view(), cap, false);
        assert_eq!(q.len(), cap, "the displayed shot's own decode does not eat the speculative share");
        assert!(!q.contains(&50), "…and 50 is not re-queued: it is already in flight");
    }

    /// ROW 3 (R2 — ANOMALY-1) — THE INTERACTIVE DUCK: while the user waits on a full-res or zoom
    /// decode, no new costly speculation starts, and cheap work is untouched.
    ///
    /// FALSIFIER (L28): drop `interactive_busy` from the budget and the HEIC row admits 4 more
    /// multi-second HEVC decodes alongside the decode the user is waiting on — the measured
    /// 2400–3100 ms against 610–790 ms drained. Duck the CHEAP candidates too and the JPEG row
    /// fails, which would be a browse regression on every folder this round is not about.
    #[test]
    fn a_decode_the_user_is_waiting_on_stops_new_costly_speculation() {
        let heics: Vec<Shot> = (0..100).map(heic).collect();
        let jpegs: Vec<Shot> = (0..100).map(jpeg).collect();
        let rig = Rig::new();
        let cap = support::costly_prefetch_cap(18);

        assert_eq!(
            rig.tick(50, &heics, costly_view(), cap, true),
            vec![50],
            "a costly folder hands the box to the decode the user is waiting on"
        );
        // The same tick without the duck is the contrast — 4 more decodes.
        assert_eq!(rig.tick(50, &heics, costly_view(), cap, false).len(), 1 + cap);

        // A JPEG folder is not on this circuit at all: same queue, ducked or not.
        let rig2 = Rig::new();
        let busy = rig2.tick(50, &jpegs, costly_view(), cap, true);
        let rig3 = Rig::new();
        let idle = rig3.tick(50, &jpegs, costly_view(), cap, false);
        assert_eq!(busy, idle, "cheap formats keep the full v0.8.110 behaviour in both states");
        assert!(busy.len() > 50, "…which is the whole window, not a rationed slice: {}", busy.len());
    }

    /// ROW 4 (R1) — THE JUMP, which is the shape of the owner's flood: a window TELEPORT into a
    /// region nothing has been decoded in, with the format's class RELAXED. The runway is wide (the
    /// measurement said these frames are quick) and the concurrency is still capped.
    ///
    /// FALSIFIER (L28): re-join the two predicates (pass the live class as the cap's question, i.e.
    /// v0.8.111) and the relaxed rows admit the whole window — `inflight=16` under a cap of 4, the
    /// owner's log, reproduced in one assertion.
    #[test]
    fn a_jump_into_a_relaxed_region_stays_capped() {
        let shots: Vec<Shot> = (0..200).map(heic).collect();
        let rig = Rig::new();
        let cap = support::costly_prefetch_cap(18);

        // Browsing at 30 with the class relaxed: capped, but free to queue from the whole window.
        let q = rig.tick(30, &shots, relaxed_view(), cap, false);
        assert_eq!(q.len(), 1 + cap, "RELAXED: the runway is full-width, the cap is not lifted");
        rig.pop_all();

        // …then jump 15 ahead. Everything around the target is cold; the cap is already spent by the
        // four decodes still running from before the jump, so only the target itself goes through.
        let q = rig.tick(45, &shots, relaxed_view(), cap, false);
        assert_eq!(q, vec![45], "the jump target, and nothing speculative on top of a spent cap");
        {
            // v0.8.114: the bound is the CEILING (cap + the one exempt admission), because the shot
            // the user jumped AWAY from was dispatched exempt and now counts. It is still a hard
            // bound — the budget below is 0, so nothing speculative rides on top of it.
            let ceiling = support::costly_prefetch_ceiling(cap);
            let costly_n = rig.costly_n(45);
            assert!(costly_n <= ceiling, "costly in flight never exceeds cap+1: {costly_n} > {ceiling}");
            assert_eq!(support::costly_prefetch_budget(cap, costly_n, false), 0);
        }

        // Once those land, the next batch is again exactly the cap — never a catch-up burst.
        {
            let mut p = rig.fast.pump.0.lock().unwrap();
            let ids: Vec<usize> = p.costly_inflight.iter().copied().collect();
            for i in ids {
                p.inflight.remove(&i);
                p.costly_inflight.remove(&i);
            }
        }
        let q = rig.tick(45, &shots, relaxed_view(), cap, false);
        assert_eq!(
            q.len(), 1 + cap,
            "the pool is refilled ONE capful at a time — a drained queue never buys a catch-up burst"
        );

        // AND THE RUNWAY DIFFERENCE IS REAL: under the COSTLY class the same jump could not reach
        // past c+8, so a relaxed folder does get the deeper queue the measurement bought it.
        let rig2 = Rig::new();
        let tight = rig2.tick(45, &shots, costly_view(), 99, false);
        assert!(
            tight.iter().all(|&i| i <= 45 + support::COSTLY_PREFETCH_AHEAD
                && i + support::COSTLY_PREFETCH_BEHIND >= 45),
            "COSTLY: every admitted index sits inside the 8+3 runway, cap or no cap"
        );
        let rig3 = Rig::new();
        let wide = rig3.tick(45, &shots, relaxed_view(), 99, false);
        assert!(
            wide.len() > tight.len(),
            "RELAXED: the runway really did widen — that is what a measurement may buy"
        );
    }

    /// ROW 5 — THE MIXED FOLDER, per shot: the HEICs are rationed by the cap while every JPEG in the
    /// same window flows, and the JPEGs are never marked as capped work.
    ///
    /// FALSIFIER (L28): apply the budget to cheap candidates and the JPEG row fails (a mixed folder
    /// would lose its cheap prefetch to the HEICs' ration). Mark cheap shots in `costly_q` and the
    /// pump's count starts charging JPEG decodes against the HEVC cap.
    #[test]
    fn a_mixed_folder_rations_only_its_costly_shots() {
        let shots: Vec<Shot> =
            (0..100).map(|i| if i % 2 == 0 { heic(i) } else { jpeg(i) }).collect();
        let rig = Rig::new();
        let cap = support::costly_prefetch_cap(18);
        let q = rig.tick(50, &shots, costly_view(), cap, false);

        let costly_admitted = q.iter().filter(|&&i| i != 50 && i % 2 == 0).count();
        assert_eq!(costly_admitted, cap, "exactly the cap's worth of HEICs");
        let cheap_in_window = q.iter().filter(|&&i| i % 2 == 1).count();
        assert!(cheap_in_window > 40, "every JPEG in the window still flows: {cheap_in_window}");
        {
            let p = rig.fast.pump.0.lock().unwrap();
            assert!(p.costly_q.iter().all(|&i| i % 2 == 0), "only HEICs are marked for the cap");
            assert_eq!(
                p.costly_q.len(),
                cap + 1,
                "v0.8.114: the cap's worth of speculation PLUS the displayed shot (50 is a HEIC). \
                 v0.8.112 marked on `i != c && is_capped(i)` and this read `cap` — which is the \
                 hole: the displayed shot's decode never entered the accounting at all, so it \
                 stayed invisible to the cap long after the user had stepped off it"
            );
            assert!(p.costly_q.contains(&50));
        }
    }

    /// ROW 7 (v0.8.114, THE RED) — A BROWSE, in which `c` MOVES. Every shot the user steps through
    /// starts a multi-second HEVC decode that outlives the step; those decodes must be COUNTED from
    /// the moment the user leaves them, so the speculative budget goes to zero and stays there
    /// instead of granting a fresh capful on top of a pool that is already full.
    ///
    /// This is the shape of the owner's log: `inflight` climbing 7 → 12 → 15 with the enqueue window
    /// collapsed to `win=0+0` and the field still printing `costly=4/4`.
    ///
    /// FALSIFIER (L28): restore v0.8.112's `if i != c && is_capped(i)` mark and this row fails
    /// twice over — the two shots left behind never enter `costly_inflight`, so the count at the
    /// third stop reads `cap` instead of `cap + 2` and the budget reads 4 instead of 0, i.e. four
    /// more speculative 48 MP HEVC decodes are handed to a box that is already running six.
    #[test]
    fn a_browse_counts_every_shot_it_leaves_behind() {
        let shots: Vec<Shot> = (0..200).map(heic).collect();
        let rig = Rig::new();
        let cap = support::costly_prefetch_cap(18);

        // Three cold stops, 20 apart so each target is outside the previous runway. Nothing
        // completes in between: a 48 MP HEVC decode outlives an arrow press several times over.
        let mut budget_at = Vec::new();
        for c in [50usize, 70, 90] {
            budget_at.push(support::costly_prefetch_budget(cap, rig.costly_n(c), false));
            let q = rig.tick(c, &shots, costly_view(), cap, false);
            assert!(q.contains(&c), "the shot the user is looking at is admitted at every stop");
            rig.pop_all(); // the workers take the jobs; none of them finish
        }
        assert_eq!(budget_at[0], cap, "cold pool: the whole costly share is on offer");
        assert_eq!(budget_at[1], 0, "…and it is spent — the first stop's capful is still decoding");
        assert_eq!(budget_at[2], 0, "…and the shot left behind at 70 keeps it spent");

        // The count grows by exactly ONE per shot passed — the exempt admission — and by nothing
        // else. That one is the frame the user was looking at; it is dead weight now, and it is
        // uncancellable, but it can no longer buy four more speculative decodes.
        assert_eq!(rig.costly_n(90), cap + 2, "the capful, plus the two shots the browse left behind");
        assert_eq!(
            support::costly_prefetch_budget(cap, rig.costly_n(90), false),
            0,
            "nothing speculative is added on top of a browse's own backlog"
        );
    }

    /// ROW 8 (v0.8.114, V7) — THE CAP+1 CEILING the `costly=N/CAP` field reports, pinned as a
    /// number. An operator reading `costly=5/4` on an 18-worker box is reading this, not a broken
    /// cap.
    ///
    /// FALSIFIER (L28): count the displayed shot in `inflight_costly` (drop the `i != c` filter at
    /// the budget site) and the middle step fails — the exemption would be one-way and the user's
    /// own frame would eat a speculative slot, which is the bug v0.8.111 shipped the exemption for.
    /// Make `costly_prefetch_ceiling` return the cap and the last row fails.
    #[test]
    fn the_costly_field_ceiling_is_the_cap_plus_the_one_exempt_admission() {
        let shots: Vec<Shot> = (0..200).map(heic).collect();
        let rig = Rig::new();
        let cap = support::costly_prefetch_cap(18);

        // A steady state: the displayed shot plus a full capful, all decoding.
        rig.tick(50, &shots, costly_view(), cap, false);
        rig.pop_all();
        assert_eq!(rig.costly_n(50), cap, "while 50 is displayed its own decode is not counted");

        // 50's frame lands. Now exactly the capful is decoding and the budget is spent.
        {
            let mut p = rig.fast.pump.0.lock().unwrap();
            p.inflight.remove(&50);
            p.costly_inflight.remove(&50);
        }
        assert_eq!(support::costly_prefetch_budget(cap, rig.costly_n(50), false), 0);

        // The user steps ONTO one of the speculative decodes. It stops being counted, so one more
        // slot opens — the exemption doing exactly what it was designed to do.
        assert_eq!(rig.costly_n(51), cap - 1);
        assert_eq!(support::costly_prefetch_budget(cap, rig.costly_n(51), false), 1);
        rig.tick(51, &shots, costly_view(), cap, false);
        rig.pop_all();
        assert_eq!(rig.costly_n(51), cap, "…and it is spent again");

        // Then the user steps OFF it. Everything counts, and THIS is the ceiling.
        assert_eq!(
            rig.costly_n(60),
            support::costly_prefetch_ceiling(cap),
            "cap + the one exempt admission — what `costly=5/4` on an 18-worker box means"
        );
        assert_eq!(support::costly_prefetch_budget(cap, rig.costly_n(60), false), 0);
    }

    /// v0.8.114 (V4) — THE METER'S DENOMINATOR, published by the real enqueue step: per SHOT, so a
    /// mixed folder is measured against every JPEG in the window plus the HEICs inside the runway.
    ///
    /// FALSIFIER (L28): publish `pf_win` into `meter_win` (v0.8.112's R6) and the mixed row
    /// collapses to the 8+3 runway — the bar reads ~100 % green with ~100 forward frames cold.
    #[test]
    fn the_meter_denominator_is_published_per_shot_by_the_real_step() {
        let heics: Vec<Shot> = (0..200).map(heic).collect();
        let mixed: Vec<Shot> =
            (0..200).map(|i| if i % 2 == 0 { heic(i) } else { jpeg(i) }).collect();
        let jpegs: Vec<Shot> = (0..200).map(jpeg).collect();
        let cap = support::costly_prefetch_cap(18);

        let rig = Rig::new();
        rig.tick(100, &heics, costly_view(), cap, false);
        assert_eq!(
            rig.meter_win.get(),
            support::costly_prefetch_window(rig.eff_win.get()),
            "a pure HEIC folder is measured against the runway — R6's rule, preserved"
        );

        let rig2 = Rig::new();
        rig2.tick(100, &jpegs, costly_view(), cap, false);
        assert_eq!(rig2.meter_win.get(), rig2.eff_win.get(), "a JPEG folder: the whole window");

        let rig3 = Rig::new();
        rig3.tick(100, &mixed, costly_view(), cap, false);
        let (ahead, behind) = rig3.meter_win.get();
        assert!(
            ahead > support::COSTLY_PREFETCH_AHEAD * 2,
            "the JPEGs in the window are being prefetched and are counted: ahead={ahead}"
        );
        assert!(ahead < rig3.eff_win.get().0, "…and the HEICs beyond the runway are not: {ahead}");
        assert!(behind > support::COSTLY_PREFETCH_BEHIND && behind < rig3.eff_win.get().1);
        // The pause rule is untouched: a collapsed window still means HOLD.
        assert_eq!(support::meter_available((0, 0), (0, 0), 100, 200), None);
    }

    /// R7 — `pf_win` is re-stated on the empty-folder exit AND under backpressure, so `cwin=` can
    /// never survive into a tick (or a folder) it does not describe.
    ///
    /// **v0.8.179 (wave-2 tail 2) — TWO ASSERTIONS IN BLOCK (b) FLIPPED, and the reason is verifier
    /// O-1, not a weakening.** Backpressure is no longer an early exit: it used to `return`, which
    /// dispatched nothing at all — including the displayed shot, which starved for ~0.5–0.9 s at the
    /// release edge of every gesture-held browse. It now restricts the ask to the displayed set and
    /// runs the rest of the step. So the tick that used to enqueue NOTHING enqueues exactly `c`, and
    /// `c`'s cost mark rides with it, which is v0.8.114's own rule (the mark follows the LANE, never
    /// the dispatch decision — a queued displayed shot has always been marked). **R7's actual claim
    /// — the field is never stale — is unchanged and still asserted on both rows**; what changed is
    /// the incidental sentence about what the exit dispatched, because the exit is gone.
    ///
    /// FALSIFIER (L28): remove either `pf_win.set(eff_win.get())` and the matching row fails — the
    /// perf line would go on advertising a narrowed runway through an empty folder or a backpressure
    /// stall in which no SPECULATION was enqueued at all.
    #[test]
    fn the_runway_field_is_never_left_stale_on_an_early_exit() {
        let shots: Vec<Shot> = (0..100).map(heic).collect();
        let rig = Rig::new();
        let cap = support::costly_prefetch_cap(18);
        rig.tick(50, &shots, costly_view(), cap, false);
        assert_ne!(rig.pf_win.get(), rig.eff_win.get(), "a HEIC window narrows the runway (cwin= prints)");

        // (a) the empty folder.
        rig.tick(0, &[], costly_view(), cap, false);
        assert_eq!(rig.pf_win.get(), rig.eff_win.get(), "empty folder: nothing narrowed, nothing claimed");

        // (b) the backpressure branch — 8+ frames waiting on the upload thread, so the tick clears
        //     the queue and enqueues no SPECULATION (v0.8.179: the displayed shot still asks).
        rig.tick(50, &shots, costly_view(), cap, false);
        assert_ne!(rig.pf_win.get(), rig.eff_win.get());
        for id in 0..8 {
            rig.drain_buf.borrow_mut().push_back(Decoded {
                ticket: Default::default(), id, gen: 1, rgba: Vec::new(), w: 1, h: 1, blur: Vec::new(), bw: 0, bh: 0,
                gamut: Gamut::Srgb, dim: 2048, sup: false, base: 0, derived: false, managed: false,
                l2: support::L2Deposit::Frame,
            });
        }
        let q = rig.tick(50, &shots, costly_view(), cap, false);
        assert_eq!(
            q,
            vec![50],
            "v0.8.179 (O-1): backpressure clears the SPECULATIVE queue — the displayed shot's own \
             ask is not collateral, because a `return` here starved it at every release edge"
        );
        assert_eq!(rig.pf_win.get(), rig.eff_win.get(), "…so it claims no narrowing either");
        {
            let p = rig.fast.pump.0.lock().unwrap();
            assert_eq!(
                p.costly_q.iter().copied().collect::<Vec<_>>(),
                vec![50],
                "the speculative cost marks go with the speculative queue; the displayed shot's own \
                 mark rides with its own dispatch, which is v0.8.114's rule — the mark follows the \
                 LANE, never the dispatch decision"
            );
        }
    }

    /// ROW 9 (v0.8.115, DERIVE-DON'T-DECODE) — A BROWSE, through the real enqueue step: not one
    /// fast decode is dispatched for any shot while it is displayed, and the pool never acquires a
    /// costly decode at all.
    ///
    /// This is the measured residual v0.8.114 closed the accounting on but kept paying. Its shape
    /// is the owner's step-through: `c` moves every ~590 ms, the budget is 0 throughout (the
    /// interactive duck holds through the stepping), and at v0.8.114 each step still dispatched one
    /// exempt ~2.4 s HEVC decode — ~4 accumulating, which is the whole of the 1338 ms p50 and the
    /// 3.4 s tail. Here the same browse hands the pool NOTHING.
    ///
    /// FALSIFIER (L28): revert `admit_costly_prefetch`'s `derive_c` skip (push `c` regardless) and
    /// this row fails at the first step — the queue would carry the displayed shot again, and
    /// `pop_all` would put a costly decode in flight for every shot the browse passes, exactly as
    /// the v0.8.114 baseline does two assertions further down.
    #[test]
    fn a_browse_that_derives_dispatches_no_fast_decode_for_the_shot_on_screen() {
        let shots: Vec<Shot> = (0..200).map(heic).collect();
        let rig = Rig::new();
        let cap = support::costly_prefetch_cap(18);

        // Twelve steps, budget 0 throughout — the browse's real state (the duck holds while the
        // detail tier is about to ask for `c`). Nothing completes in between: a 48 MP HEVC decode
        // outlives several arrow presses.
        for c in 50..62 {
            let q = rig.tick_derive(c, &shots, costly_view(), cap, true, true);
            assert!(q.is_empty(), "step to {c}: the pool is handed nothing at all");
            rig.pop_all();
        }
        {
            let p = rig.fast.pump.0.lock().unwrap();
            assert!(
                p.costly_inflight.is_empty(),
                "twelve shots browsed and NOT ONE costly decode reached the pool: {:?}",
                p.costly_inflight
            );
        }

        // THE CONTRAST, on an identical rig: v0.8.114's exempt admission put one multi-second
        // decode on the box per shot passed, and they outlive the browse.
        let base = Rig::new();
        for c in 50..62 {
            base.tick(c, &shots, costly_view(), cap, true);
            base.pop_all();
        }
        {
            let p = base.fast.pump.0.lock().unwrap();
            assert_eq!(
                p.costly_inflight.len(),
                12,
                "v0.8.114: one uncancellable HEVC decode per shot passed — the measured residual"
            );
        }

        // …and the derive does NOT starve speculation when the browse stops and the budget opens:
        // the neighbours are rationed exactly as before, only `c` is missing from the queue.
        let rig2 = Rig::new();
        let q = rig2.tick_derive(50, &shots, costly_view(), cap, false, true);
        assert_eq!(q.len(), cap, "the cap's worth of neighbours still goes out — c alone is absent");
        assert!(!q.contains(&50), "…and the displayed shot is the one that is not there");
    }

    /// ROW 10 (v0.8.115) — THE DERIVED FRAME SERVES. A frame the derive worker banked must satisfy
    /// a fast want exactly as a decoded one does, or the suppression would have traded one decode
    /// for a permanently-wanted index and the pool would re-request the shot every tick for ever.
    ///
    /// The stamp is what decides it: the derive files the frame under the tier's WANT bucket
    /// (`DeriveJob::dim`, read from `scrub_dim_atomic` exactly as the pool reads it at decode
    /// start), which is `dim_satisfies`' whole input. This row drives the REAL want-filter inside
    /// `step_prefetch_fast` rather than asserting on the predicate.
    ///
    /// It also pins the S1 QUARANTINE CONTRAST, which is the mistake this stamp could have made:
    /// a derived frame is NOT a preview — it is the master's own pixels reduced by the tier's own
    /// filter — so it must never carry `PREVIEW_CACHE_DIM`, and a frame that did would stay wanted
    /// for ever. Both stamps are exercised, so the row proves the difference rather than assuming it.
    ///
    /// FALSIFIER (L28): stamp the derived frame with `falcon_decode::PREVIEW_CACHE_DIM` (treat it as
    /// a preview, the tempting reading of "it wasn't decoded by this tier") and the first half
    /// fails — the index stays wanted and the pool re-requests it every tick, the retry storm the
    /// quarantine exists to cause for real previews.
    #[test]
    fn a_derived_frame_satisfies_a_fast_want_and_is_never_quarantined() {
        let shots: Vec<Shot> = (0..200).map(heic).collect();
        let rig = Rig::new();
        // A budget wide enough to admit the whole costly runway, so this row measures the WANT
        // FILTER and never the cap's ordered rationing (a stale-upgrade sorts behind every
        // fresh-missing index, so at cap=4 the quarantined entry would fall off the queue for a
        // reason that has nothing to do with the stamp).
        let cap = 99;
        let want = 2048u32; // the bucket the rig's `step_prefetch_fast` call asks for

        // Cold: 50 and its neighbours are wanted (the derive is on, so `c` itself is not queued).
        let q = rig.tick_derive(50, &shots, costly_view(), cap, false, true);
        assert!(!q.contains(&50));
        assert!(q.contains(&51), "the neighbour is wanted while nothing is cached");

        // Bank 51 exactly as the derive worker banks a frame: the WANT bucket, live turns.
        let blur: Arc<[u8]> = Arc::from(vec![0u8; 4]);
        let img = slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1));
        rig.fast.cache.borrow_mut().insert(
            51,
            FastEntry {
                rendition: Default::default(),
                img: img.clone(), w: 2176, h: 1632, blur: blur.clone(), bw: 1, bh: 1,
                dim: want, turns: rig.rot.effective(51),
            },
        );
        let q = rig.tick_derive(50, &shots, costly_view(), cap, false, true);
        assert!(
            !q.contains(&51),
            "the derived frame SERVES: its index is no longer wanted, so the pool never re-decodes it"
        );

        // THE CONTRAST: the same frame stamped as a PREVIEW is refused by `dim_satisfies` and stays
        // wanted for ever — which is correct for a 576 px camera preview and would be a permanent
        // retry storm for a derived frame.
        rig.fast.cache.borrow_mut().insert(
            52,
            FastEntry {
                rendition: Default::default(),
                img, w: 2176, h: 1632, blur, bw: 1, bh: 1,
                dim: falcon_decode::PREVIEW_CACHE_DIM, turns: rig.rot.effective(52),
            },
        );
        let q = rig.tick_derive(50, &shots, costly_view(), cap, false, true);
        assert!(
            q.contains(&52),
            "a PREVIEW-stamped frame does not serve — the quarantine still holds, and it is exactly \
             what a derived frame must NOT be stamped with"
        );
        assert!(dim_satisfies(want, want) && !dim_satisfies(falcon_decode::PREVIEW_CACHE_DIM, want));
    }

    /// ROW 12 (v0.8.117, F12/F13) — THE PREFETCH PUBLISHES WHETHER `c` NEEDS A FAST FRAME AT ALL,
    /// and `derive_ask` reads THAT rather than re-deriving a quarter of it.
    ///
    /// v0.8.116 asked `fast_want_class` over `fast.cache` at the derive site. The want list applies
    /// three MORE exclusions before a frame counts as not-needed — `buffered` (decoded, waiting in
    /// the drain), `uploading` (in flight on U1), and the RAM-L2 serve, which uploads `c` FromRam on
    /// the same tick without touching the pool. In each of those the frame is in hand or seconds
    /// away, yet the old reader answered "not served", the ask went out, and the detail worker paid
    /// a ~52 ms master copy plus a ~160 ms reduction to make a frame the drain then dropped as
    /// redundant — the "step BACK across a warm cache" case `derive_ask`'s own falsifier names, with
    /// `ram_l2` defaulting ON so it is the shipping path.
    ///
    /// FALSIFIER (L28): publish `class.is_none()` alone (drop the `in_hand` term) and the BUFFERED
    /// and UPLOADING rows fail. Publish it AFTER the `?` short-circuit instead of before and the
    /// SERVED row fails — a satisfied entry never reaches the rest of the closure, which is exactly
    /// the case the derive cares most about. Restore the turns `.filter()` at the call site instead
    /// of inside the classifier (v0.8.116's shape) and the WRONG-TURNS row still passes here while
    /// the two copies are free to drift — which is why `fast_want_class` owns the whole predicate.
    #[test]
    fn the_prefetch_publishes_whether_the_displayed_shot_still_needs_a_frame() {
        let shots: Vec<Shot> = (0..200).map(heic).collect();
        let cap = support::costly_prefetch_cap(18);
        let want = 2048u32; // the bucket the rig's `step_prefetch_fast` call asks for
        let blur: Arc<[u8]> = Arc::from(vec![0u8; 4]);
        let img = slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1));
        let frame = |dim: u32, turns: u8| FastEntry {
            rendition: Default::default(),
            img: img.clone(), w: 2176, h: 1632, blur: blur.clone(), bw: 1, bh: 1, dim, turns,
        };

        // (a) NOTHING CACHED — the derive is the whole point: ask for it.
        let rig = Rig::new();
        rig.tick_derive(50, &shots, costly_view(), cap, false, true);
        assert!(!rig.c_serves.get(), "no frame anywhere ⇒ the derive must produce one");

        // (b) A SATISFIED ENTRY — the v0.8.116 case, still right.
        rig.fast.cache.borrow_mut().insert(50, frame(want, rig.rot.effective(50)));
        rig.tick_derive(50, &shots, costly_view(), cap, false, true);
        assert!(rig.c_serves.get(), "a banked frame at the live bucket + turns serves");

        // (c) A STALE BUCKET — still wanted, so the derive still helps.
        rig.fast.cache.borrow_mut().insert(50, frame(1088, rig.rot.effective(50)));
        rig.tick_derive(50, &shots, costly_view(), cap, false, true);
        assert!(!rig.c_serves.get(), "a bucket-stale entry is still wanted — the derive replaces it");

        // (d) WRONG TURNS (F13) — a frame baked for a rotation the shot no longer carries reads as
        //     absent, and the classifier owns that half now instead of a call-site `.filter()`.
        rig.fast.cache.borrow_mut().insert(50, frame(want, rig.rot.effective(50).wrapping_add(1)));
        rig.tick_derive(50, &shots, costly_view(), cap, false, true);
        assert!(!rig.c_serves.get(), "a frame baked for the wrong turns does not serve");

        // (e) BUFFERED — decoded and waiting in the drain. Nothing needs producing.
        let rig = Rig::new();
        rig.drain_buf.borrow_mut().push_back(Decoded {
            ticket: Default::default(), id: 50, gen: 1, rgba: Vec::new(), w: 1, h: 1, blur: Vec::new(), bw: 0, bh: 0,
            gamut: Gamut::Srgb, dim: want, sup: false, base: 0, derived: false, managed: false,
            l2: support::L2Deposit::Frame,
        });
        rig.tick_derive(50, &shots, costly_view(), cap, false, true);
        assert!(rig.c_serves.get(), "a decoded frame waiting in the drain needs no derive");

        // (f) UPLOADING — in flight on U1, i.e. one hop from the cache.
        let rig = Rig::new();
        rig.fast.uploading.borrow_mut().insert(50);
        rig.tick_derive(50, &shots, costly_view(), cap, false, true);
        assert!(rig.c_serves.get(), "a frame staging on the upload thread needs no derive");

        // …and the ASK is the AND of the two decisions, so a cheap lane (no suppression) never asks
        // even when nothing is banked, and a served shot never asks even when it is suppressed.
        assert!(support::derive_ask(true, false));
        assert!(!support::derive_ask(true, true));
        assert!(!support::derive_ask(false, false));
    }

    /// ROW 11 (v0.8.115) — A DERIVED FRAME MUST NOT CLEAR THE PUMP'S MARKS. The drain clears
    /// `inflight` + `costly_inflight` for every `Decoded` it receives, because a decoded frame's id
    /// stays marked from the worker's pop until the drain sees it (the v0.3.56 churn fix). A derived
    /// frame was never popped — so if it cleared those marks it would un-count a REAL costly decode
    /// of the same shot that is still running (a free slot for the cap) and leave that id in no
    /// guard at all, so the next tick re-queues it.
    ///
    /// The collision is reachable, not theoretical: `prime_jump` front-pushes `c`'s decode on a
    /// jump and the detail tier then decodes and derives the same shot.
    ///
    /// FALSIFIER (L28): drop the `if !d.derived` guard in `step_upload_fast` and this row fails on
    /// both counts — the in-flight decode disappears from `inflight` and from the cap's count while
    /// it is still running.
    #[test]
    fn a_derived_frame_leaves_a_real_in_flight_decode_alone() {
        let rig = Rig::new();
        let (tx, rx) = std::sync::mpsc::channel::<Decoded>();
        // A REAL decode of shot 7 is in flight, marked costly — the prime_jump shape.
        {
            let mut p = rig.fast.pump.0.lock().unwrap();
            p.inflight.insert(7);
            p.costly_inflight.insert(7);
        }
        let frame = |derived: bool| Decoded {
            ticket: Default::default(), id: 7, gen: 1, rgba: vec![0u8; 4], w: 1, h: 1, blur: Vec::new(), bw: 0, bh: 0,
            gamut: Gamut::Srgb, dim: 2048, sup: false, base: 0, derived, managed: false, l2: support::L2Deposit::Frame,
        };

        // The DERIVED frame lands first (it usually does — the derive starts before the detail
        // transform, while the decode is still running).
        tx.send(frame(true)).unwrap();
        step_upload_fast(
            7, 40, 1, &rx, &rig.drain_buf, false, &rig.fast, &rig.compare, &rig.cmp_a, &rig.cmp_b,
            &rig.gamut, &rig.sup, &rig.tx, &rig.rot, false,
        );
        {
            let p = rig.fast.pump.0.lock().unwrap();
            assert!(p.inflight.contains(&7), "the real decode is STILL running — its marker stands");
            assert!(p.costly_inflight.contains(&7), "…and the cap still counts it");
        }
        assert_eq!(rig.drain_buf.borrow().len(), 1, "the derived frame is buffered like any other");

        // …and when the real decode's own frame arrives, it clears them exactly as before.
        tx.send(frame(false)).unwrap();
        step_upload_fast(
            7, 40, 1, &rx, &rig.drain_buf, false, &rig.fast, &rig.compare, &rig.cmp_a, &rig.cmp_b,
            &rig.gamut, &rig.sup, &rig.tx, &rig.rot, false,
        );
        {
            let p = rig.fast.pump.0.lock().unwrap();
            assert!(!p.inflight.contains(&7), "a DECODED frame still clears the marker");
            assert!(!p.costly_inflight.contains(&7), "…and the cap's count with it");
        }
    }

    /// v0.8.168 (F1) — **THE STALE-BAKE DROP, THROUGH THE REAL ENQUEUE STEP.** The pure decision is
    /// pinned in `publish_gate_tests.rs`'s `a_managed_frame_is_admitted_only_while_its_baked_gamut_is_live`; this row
    /// is the other half — that `step_upload_fast` actually asks it, against the LIVE output gamut,
    /// and that the drop costs the pipeline no bookkeeping.
    ///
    /// The scenario is the race verbatim: the frame was baked into sRGB, the user switched his
    /// output to Custom (which emptied both caches), and the frame arrives afterwards. Every other
    /// guard in this step passes it — same generation, same tier, nothing cached, nothing in flight
    /// — so if this one did not exist the frame would be sent with `dst = Custom`, converted from
    /// already-baked pixels, and deposited into L2 for the rest of the folder.
    ///
    /// FALSIFIER (L28): delete the `fast_upload_admits` term from `step_upload_fast` and the first
    /// two asserts redden (a job is enqueued and the id is marked uploading); drop the `managed`
    /// term from the predicate and the LAST assert reddens — the ordinary Display-P3-on-Custom
    /// photograph would stop reaching the screen at all.
    #[test]
    fn a_managed_frame_whose_output_gamut_moved_is_dropped_before_the_upload() {
        let rig = Rig::new();
        rig.gamut.store(Gamut::Custom.to_i32() as u32, Ordering::Relaxed); // the user has switched outputs
        let (tx, rx) = std::sync::mpsc::channel::<Decoded>();
        let frame = |managed: bool, gamut: Gamut| Decoded {
            ticket: Default::default(), id: 3, gen: 1, rgba: vec![0u8; 4], w: 1, h: 1, blur: Vec::new(), bw: 0, bh: 0,
            gamut, dim: 2048, sup: false, base: 0, derived: true, managed, l2: support::L2Deposit::Frame,
        };

        // (a) THE STALE BAKE: managed, baked into sRGB, the live output is Custom.
        tx.send(frame(true, Gamut::Srgb)).unwrap();
        step_upload_fast(
            3, 40, 1, &rx, &rig.drain_buf, true, &rig.fast, &rig.compare, &rig.cmp_a, &rig.cmp_b,
            &rig.gamut, &rig.sup, &rig.tx, &rig.rot, false,
        );
        assert!(
            rig._rx.try_recv().is_err(),
            "a managed frame baked into a gamut the user has left must never reach the upload \
             thread — the CM pass there would chain a second conversion over clipped pixels"
        );
        assert!(
            !rig.fast.uploading.borrow().contains(&3),
            "…and the drop takes no upload slot: `uploading` is written only on a successful send"
        );
        assert!(rig.drain_buf.borrow().is_empty(), "the frame is consumed, not left to retry forever");

        // (b) THE SYMMETRIC CASE, same live output: an ORDINARY Display-P3 photograph. It differs
        //     from `dst` too, and it MUST upload — the CM pass is exactly what it needs.
        tx.send(frame(false, Gamut::DisplayP3)).unwrap();
        step_upload_fast(
            3, 40, 1, &rx, &rig.drain_buf, true, &rig.fast, &rig.compare, &rig.cmp_a, &rig.cmp_b,
            &rig.gamut, &rig.sup, &rig.tx, &rig.rot, false,
        );
        match rig._rx.try_recv() {
            Ok(UploadJob::Fast { d, dst, .. }) => {
                assert_eq!(d.gamut, Gamut::DisplayP3, "the source stamp rides through untouched");
                assert_eq!(dst, Gamut::Custom, "…and the job carries the LIVE output gamut");
            }
            _ => panic!("the unmanaged source-gamut frame must still be enqueued for upload"),
        }
    }

    // ── v0.8.179 (W4 wave 2): THE FAST TIER'S PARK ──────────────────────────────────────────────
    //
    // W4 wave 1 parked the DETAIL tier and wrote down the condition for coming back: fast-tier
    // parking happens "ONLY if the re-measure still shows gesture-window drops". It does — the owner's
    // v0.8.178 feel test has the Review-panel scroll smooth and the zoom-drag still dropping, and
    // falcon.log shows why: inside the PARKED windows the detail dispatch is at 0 while this tier runs
    // at dec=15–26/s, up=17–25/s, refilling ~80 frames of `win=53+26` with ~44 MB supersample frames.
    // These SIX rows are the two holds, the exemptions, and the one companion change they needed.
    // WHEN the hold is in force is `support::fast_hold_engaged`'s own rows, not these: these take the
    // answer as a bool and pin what the two steps DO with it.

    /// **A HELD TICK PUBLISHES NO SPECULATIVE FAST FRAME — and holds it where it already was.**
    ///
    /// The hold is a hold, not a drop: a held frame is never SELECTED, so it stays in `drain_buf`
    /// and is published in full the tick the hold lifts. The frame's decode is already paid for and
    /// dropping it would trade a delay for a re-decode. That delay is the GESTURE'S DURATION plus its
    /// tail, re-armed by every event of the gesture — not a fixed window; the 900 ms constant is the
    /// per-event one.
    ///
    /// The second block is the anti-head-of-line row, and it is why the hold lives in the picker
    /// rather than after the pop: with a parked frame sitting in the buffer, the DISPLAYED shot's own
    /// frame must still be found and published on that same tick. Pop-then-put-back with a `break` —
    /// the obvious shape — would have left the user's own photograph behind a speculative neighbour
    /// for the whole gesture, which is exactly the defect wave 1's tail had to go back and fix at the
    /// detail tier.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): make `support::fast_speculation_held` answer `false`
    /// always — which IS v0.8.178, where this tier was out of scope by design — and the first two
    /// asserts redden (the speculative frame is staged and the buffer is empty).
    #[test]
    fn a_parked_gate_publishes_no_speculative_fast_frame() {
        let rig = Rig::new();
        let (tx, rx) = std::sync::mpsc::channel::<Decoded>();
        // The displayed shot's own frame AND a speculative neighbour, in the channel together.
        tx.send(fast_frame(9, 1)).expect("the receiver is alive");
        tx.send(fast_frame(7, 1)).expect("the receiver is alive");

        // HELD: 7 is on the screen and goes; 9 is speculation and waits IN THE BUFFER.
        assert_eq!(
            rig.publish_fast(7, 1, &rx, true),
            vec![7],
            "THE INVARIANT, and the anti-head-of-line row: the displayed shot's own fast frame is \
             published on the very tick a parked neighbour is sitting in the same buffer"
        );
        assert_eq!(rig.buffered_ids(), vec![9], "HELD, NOT DROPPED — the decode is already paid for");

        // …and it stays held for as long as the hand is on the app. No timer lets it through.
        assert!(rig.publish_fast(7, 1, &rx, true).is_empty());
        assert_eq!(rig.buffered_ids(), vec![9]);

        // THE HOLD LIFTS — the identical frame publishes, whole, with nothing re-decoded.
        assert_eq!(rig.publish_fast(7, 1, &rx, false), vec![9]);
        assert!(rig.buffered_ids().is_empty());
    }

    /// v1.0.0-rc (FIX 2026-09-07 (b), the owner's second field report) — **A HELD TICK PUBLISHES
    /// THE HOVER PREVIEW'S FRAME, AND PUBLISHES IT BEFORE THE SPECULATION.**
    ///
    /// The row above pins what the hold does to speculation. This one pins the frame that is NOT
    /// speculation. The hover preview asks for exactly one far tile, its frame decodes in ~100 ms,
    /// and before this fix it sat in `drain_buf` until the input clock aged past
    /// `support::INTERACT_PACE_TAIL_MS` = 3 000 ms — a clock the Review-panel scroll that reached
    /// the tile had itself stamped, so the feature's own route armed the hold that parked its own
    /// frame. The owner measured ~3 s per far tile and reported it.
    ///
    /// The ORDER is the second half (F2): a hover ask is the farthest frame in the buffer by
    /// definition, so the drain's nearest-first key ranked it behind every speculative frame there.
    /// Explicit work sorts first; the displayed shot, at distance 0, still leads it.
    ///
    /// FALSIFIER (L28), RED-FIRST — RUN: pass `displayed(d.id)` at `step_upload_fast`'s FILTER
    /// instead of `exempt(d.id)` and the first assert reads `left: [7] right: [7, 23]`, which is
    /// also the red this row was written against.
    ///
    /// AND THE MUTATION THIS ROW CANNOT REACH, stated because the first draft claimed it (ledger
    /// 09-07 (vii) — the wrong falsifier is the one that sounds right): dropping the `exempt` rank
    /// byte from the pick KEY leaves this row GREEN, measured, because under the hold the filter
    /// has already left only the two EXEMPT frames eligible and no ordering over two frames at
    /// distances 0 and 16 can put 23 first. The key's own row is
    /// `the_hover_previews_frame_is_uploaded_before_the_speculative_refill`, whose leg (a) runs
    /// with no hold at all so that the ordering is the only thing left to measure.
    #[test]
    fn a_parked_gate_publishes_the_hover_previews_frame() {
        let rig = Rig::new();
        let (tx, rx) = std::sync::mpsc::channel::<Decoded>();
        tx.send(fast_frame(7, 1)).expect("the receiver is alive"); // the displayed shot
        tx.send(fast_frame(9, 1)).expect("the receiver is alive"); // speculation
        tx.send(fast_frame(23, 1)).expect("the receiver is alive"); // THE HOVERED TILE
        rig.fast.hover_ask.store(23, Ordering::Relaxed);

        assert_eq!(
            rig.publish_fast(7, 1, &rx, true),
            vec![7, 23],
            "the hovered tile's frame is explicit work: it publishes under the hold, after the \
             displayed shot and before the speculative neighbour sitting in the same buffer"
        );
        assert_eq!(rig.buffered_ids(), vec![9], "…and the speculation is still HELD, not dropped");

        // THE POINTER LEAVES. `step_hover_preview` stores -1 from the same `want_req` that clears
        // `HoverTier::requested`, so a frame still buffered — and one arriving after it — is
        // ordinary speculation again, held like any other. Nobody is waiting for it.
        rig.fast.hover_ask.store(-1, Ordering::Relaxed);
        tx.send(fast_frame(31, 1)).expect("the receiver is alive");
        assert!(
            rig.publish_fast(7, 1, &rx, true).is_empty(),
            "a withdrawn ask is speculation again"
        );
        assert_eq!(rig.buffered_ids(), vec![9, 31], "…and both wait in the buffer");

        // THE HOLD LIFTS — the identical frames publish, with nothing re-decoded.
        assert_eq!(rig.publish_fast(7, 1, &rx, false), vec![9, 31]);
        assert!(rig.buffered_ids().is_empty());
    }

    /// v1.0.0-rc (FIX 2026-09-07 (b)) — **AND WITH NO HOLD AT ALL IT IS STILL UPLOADED BEFORE THE
    /// SPECULATIVE REFILL** — the second, smaller latency of the same shape.
    ///
    /// The drain moves at most `MAX_FAST_INFLIGHT` frames a tick and picks by distance from `c`. A
    /// hover ask is the FARTHEST frame in the buffer by definition, so while a jump's window is
    /// refilling — `support::fast_speculation_held`'s own numbers, ~80 frames at ~20/s, "the
    /// measured 4–6 s worst case" — the one frame a photographer is actually waiting for was
    /// uploaded last. Not the owner's three seconds (his log shows a quiet pool at the time), but
    /// explicit work queued behind speculation, which is the same defect one step earlier.
    ///
    /// FALSIFIER (L28), RED-FIRST — RUN: drop the `exempt(d.id)` term from the pick key and leg (a)
    /// reads `left: [8, 9]`.
    #[test]
    fn the_hover_previews_frame_is_uploaded_before_the_speculative_refill() {
        let rig = Rig::new();
        let (tx, rx) = std::sync::mpsc::channel::<Decoded>();
        for id in [8usize, 9, 10, 23] {
            tx.send(fast_frame(id, 1)).expect("the receiver is alive");
        }
        rig.fast.hover_ask.store(23, Ordering::Relaxed);

        // (a) NO HOLD, so every frame is eligible and the only question left is the ORDER.
        assert_eq!(
            rig.publish_fast(7, 1, &rx, false),
            vec![23, 8],
            "the explicit frame takes the first of the two slots, and the speculation keeps \
             nearest-first among itself"
        );

        // (b) …AND THE DISPLAYED SHOT STILL LEADS IT. Both are exempt, so the distance term — which
        //     is untouched — decides between them, and `c` sits at distance 0.
        let rig = Rig::new();
        let (tx, rx) = std::sync::mpsc::channel::<Decoded>();
        for id in [7usize, 8, 23] {
            tx.send(fast_frame(id, 1)).expect("the receiver is alive");
        }
        rig.fast.hover_ask.store(23, Ordering::Relaxed);
        assert_eq!(
            rig.publish_fast(7, 1, &rx, false),
            vec![7, 23],
            "the user's own photograph is never behind anything, hover included"
        );
    }

    /// v1.0.0-rc (FIX 2026-09-07, round X2 / R3's GREEN CONTROL) — **THE FAST TIER ALREADY DOES
    /// WHAT THE DETAIL TIER DID NOT.**
    ///
    /// The asymmetry is the subject of `a_full_res_frame_is_never_lost_to_a_full_upload_queue`
    /// (`one_decode_detail_serve_tests`), and a claim about an asymmetry needs BOTH halves driven:
    /// this one puts the frame back into `drain_buf` and retries next tick, with no decode lost.
    /// It is green before and after round X2 — that is what makes it the control.
    #[test]
    fn a_fast_frame_is_never_lost_to_a_full_upload_queue() {
        let rig = Rig::new();
        let (tx, rx_full) = std::sync::mpsc::sync_channel::<UploadJob>(1);
        tx.try_send(UploadJob::Backdrop { rgba: Vec::new(), w: 1, h: 1 })
            .expect("the one slot is free until this fills it");
        let (dtx, drx) = std::sync::mpsc::channel::<Decoded>();
        dtx.send(fast_frame(7, 1)).expect("the receiver is alive");
        drop(dtx);
        rig.fast.uploading.borrow_mut().clear();
        step_upload_fast(
            7, 40, 1, &drx, &rig.drain_buf, true, &rig.fast, &rig.compare, &rig.cmp_a, &rig.cmp_b,
            &rig.gamut, &rig.sup, &tx, &rig.rot, false,
        );
        assert_eq!(rig.buffered_ids(), vec![7], "put back for the next tick — no decode is lost");
        assert_eq!(
            rx_full.try_iter().count(),
            1,
            "…and the channel still holds only the job that filled it"
        );
    }

    /// **THE COMPARE HALVES PUBLISH TOO** — the exemption is `support::displayed_shot`, not `c`.
    ///
    /// A compare pan stamps the input clock, so the tier is held for the whole gesture. Half B is on
    /// the screen and is asked for on every settle exactly like `c`; wave 1's tail had to go back and
    /// fix precisely this at the detail tier, where two of four sites had hand-written the exemption
    /// as `!= c`. This tier is built with the one predicate from the start.
    ///
    /// **AND THIS EXEMPTION IS THE UNCONDITIONAL ONE.** A frame in hand is a frame in hand, wherever
    /// its index sits relative to `c` — which is NOT true of the dispatch-side exemption, whose want
    /// set is `lo..=hi` around `c` and therefore only has a subject for a half inside the window (see
    /// `a_parked_gate_dispatches_no_new_speculative_fast_ask`).
    ///
    /// FALSIFIER (L28): spell the exemption `id == c` here and half B's frame is held while the user
    /// is looking at it.
    #[test]
    fn a_parked_gate_publishes_both_on_screen_compare_halves() {
        let rig = Rig::new();
        rig.compare.set(true);
        rig.cmp_a.set(7);
        rig.cmp_b.set(12);
        let (tx, rx) = std::sync::mpsc::channel::<Decoded>();
        tx.send(fast_frame(20, 1)).expect("the receiver is alive"); // speculation
        tx.send(fast_frame(12, 1)).expect("the receiver is alive"); // half B — ON THE SCREEN

        assert_eq!(
            rig.publish_fast(7, 1, &rx, true),
            vec![12],
            "half B is the picture the user is looking at, and pacing never delays that"
        );
        assert_eq!(rig.buffered_ids(), vec![20], "…while the speculative frame waits");
    }

    /// **A STALE-GENERATION FRAME IS NOT HELD** — it is dropped exactly as it always was.
    ///
    /// Only a frame this tick would otherwise PUBLISH is worth holding. A frame from a folder the app
    /// has left publishes nothing and costs no upload slot, and holding it would keep its id in the
    /// prefetch's `buffered` shadow for the whole hold — i.e. stop the NEW folder's frame at that
    /// index from being asked for at all. Today a swap clears the whole buffer in one tick, and the
    /// hold must not change that.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): drop the `d.gen == gen_now` term from
    /// `tick::fast_frame_parked` and the stale frame is still in the buffer after the tick.
    #[test]
    fn a_parked_gate_does_not_carry_a_dead_folders_frames() {
        let rig = Rig::new();
        let (_tx, rx) = std::sync::mpsc::channel::<Decoded>();
        // Buffered under generation 1; the folder has since moved to 2 (the rx drain only ever
        // ADMITS live-generation frames, so a stale one can only be here from before the swap).
        rig.drain_buf.borrow_mut().push_back(fast_frame(9, 1));

        assert!(
            rig.publish_fast(7, 2, &rx, true).is_empty(),
            "nothing is published — the frame belongs to a folder that is gone"
        );
        assert!(
            rig.buffered_ids().is_empty(),
            "…and it is CONSUMED, not parked: a park that carried it would shadow index 9 in the \
             new folder's want set for the whole gesture"
        );
    }

    /// **A HELD TICK SENDS NO NEW SPECULATIVE FAST ASK**, of either kind, and the displayed set
    /// still asks.
    ///
    /// W3's reason #3 at this tier: the window refill is what the owner's zoom-drag is competing
    /// with, and it is ~80 frames deep after a big jump.
    ///
    /// **WHAT THE COMPARE BLOCK DOES AND DOES NOT CLAIM (skeptic A, Y-4).** The want set is
    /// `lo..=hi` around `c` and never names the halves, so the exemption at THIS site only has a
    /// subject while the half falls inside the window — index 140 against `c = 100` and a 95-ahead
    /// runway, which is why the row is built that way. A half parked far outside the window is not
    /// held here; it was never in `wanted` to begin with, and its frames come from an explicit ask.
    /// The PUBLISH exemption is the unconditional one
    /// (`a_parked_gate_publishes_both_on_screen_compare_halves`) — a frame in hand is a frame in
    /// hand, wherever its index sits.
    ///
    /// **THE BROWSE GUARD is the last block**, and it is what makes this tier's semantics different
    /// from the detail tier's: the hold is taken from the REAL ladder plus the real clocks, so the
    /// rows assert about the posture the app is actually in while the owner spins the wheel. Neither
    /// a live spin nor the tail BETWEEN two slow notches may hold one ask — a paced 80-frame window
    /// is ~20 s to refill. (A tail the GESTURE owns does hold, and that is
    /// `publish_gate_tests.rs`'s `the_fast_hold_survives_an_inspection_pause` row, not this one.)
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): make `support::fast_speculation_held` answer `false` always
    /// (v0.8.178) and the held blocks redden with the full 143-index window; drop the
    /// `input_is_newer` term from `fast_hold_engaged` and the slow-notch block reddens with a window
    /// of one.
    #[test]
    fn a_parked_gate_dispatches_no_new_speculative_fast_ask() {
        let shots: Vec<Shot> = (0..200).map(jpeg).collect();
        let cap = support::costly_prefetch_cap(18);
        let rig = Rig::new();
        let ms = |n: u64| Some(Duration::from_millis(n));
        // The hold, derived the way the tick derives it: one ladder, one recency rule.
        let hold = |m, i| {
            support::fast_hold_engaged(support::speculative_publish_arm(false, m, i, true), m, i)
        };

        // The unheld window, for the comparison every block below is against.
        let free = rig.tick(100, &shots, costly_view(), cap, false);
        assert!(free.len() > 100, "a cheap folder gets its whole window: {}", free.len());

        // HELD — the displayed shot and nothing else.
        let parked =
            rig.tick_gate(100, &shots, costly_view(), cap, false, false, false, None, true, false);
        assert_eq!(parked, vec![100], "the runway refill yields; the user's own frame does not");

        // …AND IN COMPARE, both halves, nearest-first as always — 140 being INSIDE the window is
        // what gives the exemption a subject here (see the doc above).
        rig.compare.set(true);
        rig.cmp_a.set(100);
        rig.cmp_b.set(140);
        let parked =
            rig.tick_gate(100, &shots, costly_view(), cap, false, false, false, None, true, false);
        assert_eq!(parked, vec![100, 140], "both on-screen halves keep asking for their own frames");
        rig.compare.set(false);

        // THE BROWSE GUARD, through the real ladder AND the real clocks. A live spin (motion 50 ms
        // ago, no input for 10 s): a spin that could not refill its runway would starve the frames
        // v0.8.175's always-sharp wheel is spinning through.
        assert!(!hold(ms(50), ms(10_000)), "the precondition of this block");
        let spinning = rig.tick_gate(
            100, &shots, costly_view(), cap, false, false, false, None, hold(ms(50), ms(10_000)), false,
        );
        assert_eq!(spinning, free, "A LIVE BROWSE KEEPS ITS WHOLE WINDOW — byte for byte v0.8.178");

        // …and so does the browse BETWEEN TWO SLOW WHEEL NOTCHES, which lands in `Tail` (motion past
        // the 200 ms window, a gesture's input residue still inside 3 s) with the MOTION newer. This
        // is the case the wave-2 tail had to keep free while it made the gesture's own tail hold.
        assert_eq!(
            support::speculative_publish_arm(false, ms(250), ms(1_500), true),
            support::GateArm::Tail,
            "the precondition of this block: it IS a tail"
        );
        assert!(!hold(ms(250), ms(1_500)), "…and the browse owns it");
        let slow_notch = rig.tick_gate(
            100, &shots, costly_view(), cap, false, false, false, None, hold(ms(250), ms(1_500)), false,
        );
        assert_eq!(slow_notch, free, "a paced 80-frame refill is ~20 s — an outage, not a throttle");
    }

    /// Nearby photos (2 November): **THE OPENING HOLDS LET TWO PHOTOS EACH SIDE THROUGH, AND NO HEIC.**
    /// The real step, held, asserting the pump queue and the cloud-only mark it writes. The distance
    /// follows the live `c`, each shot's format is judged on its own, and these asks are still
    /// speculation: they keep the cloud-only mark and the pause.
    ///
    /// FALSIFIERS (L28, run as NP-9 to NP-13): remove `&& !let_through` and the JPEG row reads [100];
    /// remove the `s.kind != SrcKind::Heic` test and the HEIC rows list HEIC ids; key the distance on a
    /// fixed index and the moved row reddens; leave let-through photos off the cloud-only mark and that
    /// assert reddens; let them past the pause and the Power saver row reddens.
    #[test]
    fn the_opening_holds_let_two_photos_each_side_through_and_no_heic() {
        let cap = support::costly_prefetch_cap(18);
        let shots: Vec<Shot> = (0..200).map(jpeg).collect();
        let rig = Rig::new();
        let held = |rig: &Rig, c: usize, shots: &[Shot]| {
            rig.tick_gate(c, shots, costly_view(), cap, false, false, false, None, true, false)
        };
        let sorted = |mut q: Vec<usize>| {
            q.sort_unstable();
            q
        };

        assert_eq!(held(&rig, 100, &shots), vec![100], "no let-through: only the current photo asks");

        rig.open_near.set(2);
        let near = held(&rig, 100, &shots);
        assert_eq!(near[0], 100, "the current photo still comes first");
        assert_eq!(sorted(near), vec![98, 99, 100, 101, 102], "two each side, nothing further out");
        {
            let p = rig.fast.pump.0.lock().unwrap();
            for i in [98, 99, 101, 102] {
                assert!(p.local_only_q.contains(&i), "{i} is not on screen, so it never downloads");
            }
            assert!(!p.local_only_q.contains(&100), "the photo on screen may");
        }

        let all_heic: Vec<Shot> = (0..200).map(heic).collect();
        assert_eq!(held(&rig, 100, &all_heic), vec![100], "a HEIC folder dispatches what it did before");

        let mut mixed = shots.clone();
        mixed[101] = heic(101);
        assert_eq!(sorted(held(&rig, 100, &mixed)), vec![98, 99, 100, 102], "a HEIC beside the photo stays held");

        assert_eq!(sorted(held(&rig, 120, &shots)), vec![118, 119, 120, 121, 122], "it follows the live photo");
        assert_eq!(sorted(held(&rig, 0, &shots)), vec![0, 1, 2], "the folder's edge");

        // Power saver pauses every preview that is not on screen while the on-screen photo's decode is
        // pending. The first tick is the premise: the same asks leave when nothing is pending.
        let saver = support::mode_limits(
            support::MODE_POWER_SAVER, support::CustomLimits::BALANCED_COPY, None, 18, 30.0, None, None, None,
        );
        let mode = |busy: bool| {
            rig.tick_mode_full(100, &shots, costly_view(), cap, busy, false, false, None, true, false, saver)
        };
        assert_eq!(sorted(mode(false)), vec![98, 99, 100, 101, 102], "the premise");
        assert_eq!(mode(true), vec![100], "the mode's pause still bites");
    }

    /// **…AND NO SPECULATIVE RAM SERVE EITHER.** The other half of the dispatch hold, and the reason
    /// it is applied to the want set rather than to the pool queue alone.
    ///
    /// A RAM-L2 serve skips the decoder, which is what makes it easy to think of as free. It is not:
    /// it clones the resident's buffer **on the tick thread** and then stages it on the renderer's own
    /// queue — the `up=17–25/s` half of what W3 measured inside the parked windows. A hold that
    /// stopped only the decodes would leave a re-visited range refilling at full rate through the
    /// whole gesture, which is the owner's "after a big panel jump" case exactly.
    ///
    /// The second assert is the one that would be a disaster to get wrong: a held index must not
    /// fall through to the POOL. Holding a RAM serve and answering it with a decode would buy back
    /// the exact cost this wave removes, at the worst possible moment.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): filter `pool_wanted` instead of the want set (i.e. hold the
    /// decodes only) and the first assert reddens — every resident in the window serves during the
    /// gesture.
    #[test]
    fn a_parked_gate_serves_no_speculative_frame_from_ram() {
        let shots: Vec<Shot> = (0..200).map(jpeg).collect();
        let cap = support::costly_prefetch_cap(18);
        let rig = Rig::new();
        // A store that is actually enabled (the rig's default is the boot-disabled one), holding the
        // displayed shot and two of its neighbours.
        *rig.l2.borrow_mut() = L2Store::new(2 * 1024 * 1024 * 1024, 32_000_000_000);
        for i in [100usize, 101, 102] {
            rig.l2.borrow_mut().insert(
                i,
                l2::L2Entry {
                    rendition: Default::default(),
                    rgba: std::sync::Arc::from(vec![0u8; 4].into_boxed_slice()),
                    w: 1, h: 1,
                    blur: std::sync::Arc::from(Vec::new().into_boxed_slice()),
                    bw: 0, bh: 0, dim: 2048, gamut: Gamut::Srgb, master: false, epoch: 0,
                },
                100,
                &|_| false,
            );
        }

        // PARKED: the displayed shot is served from RAM; its neighbours are not served AND not
        // decoded either.
        let queue = rig.tick_gate(
            100, &shots, costly_view(), cap, false, false, false, None,
            true, true,
        );
        assert_eq!(rig.served_from_ram(), vec![100], "only the picture on the screen is served");
        assert!(
            queue.is_empty(),
            "…and a HELD RAM serve does not become a DECODE: {queue:?} — answering a park with the \
             video engine would buy back the whole cost of the wave at the worst moment"
        );
        assert_eq!(rig.hits.get(), 1, "…and the L2 hit count is honest about what was served");

        // UNPARKED, the same store: the serves run at the upload budget's full rate (2 in flight),
        // which is what the park was holding.
        let rig2 = Rig::new();
        *rig2.l2.borrow_mut() = L2Store::new(2 * 1024 * 1024 * 1024, 32_000_000_000);
        for i in [100usize, 101, 102] {
            rig2.l2.borrow_mut().insert(
                i,
                l2::L2Entry {
                    rendition: Default::default(),
                    rgba: std::sync::Arc::from(vec![0u8; 4].into_boxed_slice()),
                    w: 1, h: 1,
                    blur: std::sync::Arc::from(Vec::new().into_boxed_slice()),
                    bw: 0, bh: 0, dim: 2048, gamut: Gamut::Srgb, master: false, epoch: 0,
                },
                100,
                &|_| false,
            );
        }
        rig2.tick_gate(
            100, &shots, costly_view(), cap, false, false, false, None,
            false, true,
        );
        assert_eq!(
            rig2.served_from_ram().len(),
            MAX_FAST_INFLIGHT,
            "unparked, the RAM serves fill the in-flight budget exactly as they did in v0.8.178"
        );
    }

    /// **A PARKED BUFFER IS NOT UPLOAD BACKPRESSURE** — the companion change, and the regression it
    /// exists to prevent.
    ///
    /// `step_prefetch_fast` takes an early exit when `drain_buf` has piled up, on the reasoning that
    /// the upload path cannot keep up. That exit dispatches **nothing at all** — the displayed shot's
    /// own fast frame included. The publish hold parks speculative frames in that very buffer, so a
    /// count of every frame in it would read the park's own hold as backpressure and take that exit
    /// for the whole gesture: this wave would have made the displayed shot WORSE than v0.8.178 while
    /// claiming to protect it. The guard counts the frames the upload step may still MOVE, which
    /// outside `Park` is every frame in the buffer, byte for byte as before.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): restore `drain_buf.borrow().len() >= 8` and the parked block
    /// reddens with an empty queue — no ask leaves at all, not even the user's own.
    ///
    /// v0.8.179 (wave-2 tail 2): the second block's expectation CHANGED — see
    /// `real_upload_backpressure_still_dispatches_the_users_own_frame`, which is that change's own
    /// row and carries the reason. The first block is untouched.
    #[test]
    fn a_parked_buffer_is_not_read_as_upload_backpressure() {
        let shots: Vec<Shot> = (0..200).map(jpeg).collect();
        let cap = support::costly_prefetch_cap(18);
        let rig = Rig::new();
        // Ten speculative frames parked by the publish hold — the shape of a big jump's landing
        // burst arriving after the gate has already closed.
        for i in 0..10usize {
            rig.drain_buf.borrow_mut().push_back(fast_frame(i, 1));
        }

        let parked = rig.tick_gate(
            100, &shots, costly_view(), cap, false, false, false, None,
            true, false,
        );
        assert_eq!(
            parked,
            vec![100],
            "THE REGRESSION GUARD: the displayed shot's own ask still leaves while ten parked frames \
             sit in the buffer"
        );

        // …and the REAL backpressure signal is untouched: unheld, the same buffer is the same pile-up
        // it always was, and the SPECULATIVE window still yields to it. What is no longer collateral
        // is `c` — see the row directly below, which owns that change.
        let backpressured = rig.tick_gate(
            100, &shots, costly_view(), cap, false, false, false, None,
            false, false,
        );
        assert_eq!(
            backpressured,
            vec![100],
            "the speculative window still yields to a real upload pile-up — and only it"
        );
    }

    /// **REAL UPLOAD BACKPRESSURE STILL DISPATCHES THE USER'S OWN FRAME** (verifier O-1) — the
    /// release edge, which is where the wave-2 companion change did not reach.
    ///
    /// The wave-2 tail made the backpressure COUNT ignore held frames, which stopped the guard
    /// firing *during* a hold. It reopened one tick later. When a browse lifts the hold, every parked
    /// frame becomes countable at once, so the count clears 8 immediately — and the guard was still a
    /// `return`, which dispatches NOTHING. `c` and its on-screen halves were starved for as long as
    /// the buffer took to drain at ≤2 uploads in flight: **~0.5–0.9 s of zero fast dispatch at the
    /// very start of the browse**, which is the worst moment there is and is precisely the failure
    /// the companion change was written to prevent.
    ///
    /// Backpressure is a hold on SPECULATION now, exactly like the gesture hold beside it, and the
    /// displayed set is exempt from both. The throttle itself is unchanged: the speculative remainder
    /// still never reaches the queue.
    ///
    /// RED-FIRST — RUN. Against the shipped `return` this row read `left: [] right: [100]`.
    ///
    /// FALSIFIER (L28): restore the `return` and every block here reddens with an empty queue.
    #[test]
    fn real_upload_backpressure_still_dispatches_the_users_own_frame() {
        let shots: Vec<Shot> = (0..200).map(jpeg).collect();
        let cap = support::costly_prefetch_cap(18);
        let rig = Rig::new();
        // THE RELEASE EDGE, verbatim: ten frames that were parked by the hold, and the hold has just
        // been lifted by a browse — so all ten are movable and the guard fires on the very tick the
        // user starts moving.
        for i in 0..10usize {
            rig.drain_buf.borrow_mut().push_back(fast_frame(i, 1));
        }
        let ms = |n: u64| Some(Duration::from_millis(n));
        let hold = |m, i| {
            support::fast_hold_engaged(support::speculative_publish_arm(false, m, i, true), m, i)
        };
        assert!(!hold(ms(10), ms(950)), "the precondition: a browse HAS lifted the hold");

        let q = rig.tick_gate(
            100, &shots, costly_view(), cap, false, false, false, None, hold(ms(10), ms(950)), false,
        );
        assert_eq!(
            q,
            vec![100],
            "THE FIX: the user's own frame is dispatched on the first tick of the browse, not after \
             the buffer has drained at two uploads a tick"
        );

        // …AND IN COMPARE, both on-screen halves come with it — backpressure exempts the displayed
        // SET, not just `c`, which is the same exemption every other holding site asks.
        rig.compare.set(true);
        rig.cmp_a.set(100);
        rig.cmp_b.set(140);
        let q = rig.tick_gate(
            100, &shots, costly_view(), cap, false, false, false, None, false, false,
        );
        assert_eq!(q, vec![100, 140], "the displayed set, nearest-first, as everywhere else");
        rig.compare.set(false);

        // …and the SPECULATIVE remainder is still held, which is what the guard is for. Ten frames
        // is a real pile-up and the 143-index window does not go out on top of it.
        assert!(
            rig.tick_gate(100, &shots, costly_view(), cap, false, false, false, None, false, false)
                .len()
                < 2,
            "the throttle on speculation is unchanged — only `c` stopped being collateral"
        );

        // …and with the buffer drained the whole window comes back, on the next tick, with no
        // hysteresis: the guard is a fact about the buffer and nothing latches.
        rig.drain_buf.borrow_mut().clear();
        assert!(
            rig.tick(100, &shots, costly_view(), cap, false).len() > 100,
            "no latch: the tick the pile-up clears, the runway is whole again"
        );
    }

    /// v0.8.195 (EFFICIENCY MODE, consumer 3) — **THE COSTLY RUNWAY *AND* CAP, FOR EVERY FORMAT**,
    /// through the real enqueue step, released instantly with nothing latched.
    ///
    /// The subject is a 200-shot JPEG folder — the format that cannot be rationed at all by the
    /// existing machinery (`costly_by_prior(Jpeg)` is false by construction and always will be) and
    /// the one a laptop is most likely to be browsing away from a wall socket. Engaged it takes BOTH
    /// cuts: the concurrency cap the settings throttle already applies, and the costly RUNWAY the
    /// settings throttle deliberately does not.
    ///
    /// **THE ASYMMETRY WITH THE SHEET IS THE POINT, and both halves of it are asserted.** The
    /// sheet's ruling was "throttled, not stopped", so `settings_throttle` leaves `pf_win == eff_win`
    /// and its own row (directly below) asserts exactly that. The battery posture's subject IS the
    /// depth: looking 105 frames ahead on a machine counting joules is the speculation this round
    /// exists to stop paying for. So this row asserts the runway DID narrow — the negation of the
    /// sheet row's assert, deliberately, so no later edit can merge the two terms without one of the
    /// two rows reddening.
    ///
    /// Nothing here is new machinery: `costly_prefetch_window`, `admit_costly_prefetch` and the
    /// budget counter are the proven v0.8.114 code, unchanged. What moved is who is a member.
    ///
    /// RED-FIRST — RUN. With `|| efficiency` dropped from `is_capped` the ENGAGED block reads
    /// `assertion `left == right` failed: engaged, every format spends the costly concurrency
    /// budget`; dropped from `is_costly` instead, the runway assert reads "the RUNWAY narrows too".
    ///
    /// ── v0.8.196 (WAVE 2, §A): THE TWO NUMBERS THIS ROW PINNED ARE NO LONGER CONSTANTS. ───────
    /// The membership rule is unchanged and is still what this row is about; what changed is WHICH
    /// cap and WHICH runway the members then spend. Engaged, both come from
    /// `support::mode_limits` (Power saver since round 2a) — here through the rig's `tick_eff`, which drives the DEFAULT
    /// arm on an 18-worker box (nothing decoded, nothing benchmarked: N=8, ahead=18, behind=6,
    /// ceiling 12), i.e. exactly what a freshly-launched laptop's first second runs. The row asserts
    /// against `support::mode_limits(...)` itself rather than against literals, so the wave's
    /// arithmetic and its wiring cannot drift apart without this reddening.
    ///
    /// FALSIFIER (L28): delete either `|| efficiency` term and the matching block reddens; latch the
    /// term (a `Cell` that survives the release) and the RELEASED block reddens, which is the L43
    /// half — re-plugging must give the whole runway back on the very next tick; hand
    /// `step_prefetch_fast` the SHIPPED `costly_cap` while engaged (i.e. revert the wave's cap seam)
    /// and the engaged length assert reddens with the v0.8.195 answer of 5.
    #[test]
    fn the_efficiency_posture_puts_every_format_on_the_costly_runway_and_cap() {
        let shots: Vec<Shot> = (0..200).map(jpeg).collect();
        let cap = support::costly_prefetch_cap(18);
        // The posture the rig's engaged tick derives — the SAME expression `tick_eff` hands the step.
        let lim = support::mode_limits(support::MODE_POWER_SAVER, support::CustomLimits::BALANCED_COPY, None, 18, 30.0, None, None, None);

        // RELEASED — v0.8.194, byte for byte: a JPEG folder banks its whole window at full depth.
        let rig = Rig::new();
        let open =
            rig.tick_gate(50, &shots, costly_view(), cap, false, false, false, None, false, false);
        assert!(open.len() > cap + 1, "a cheap folder normally banks its whole window ({})", open.len());
        assert_eq!(rig.pf_win.get(), rig.eff_win.get(), "…at the full runway");
        let released_win = rig.eff_win.get();

        // ENGAGED — the costly ceiling AND the costly runway, for a format with no costly prior.
        let rig = Rig::new();
        let held = rig
            .tick_eff(50, &shots, costly_view(), cap, false, false, false, None, false, false, true);
        assert_ne!(lim.concurrency, cap, "premise: the posture's cap is NOT the shipped costly one");
        assert_eq!(
            held.len(),
            lim.concurrency + 1,
            "engaged, every format spends the POSTURE's concurrency budget — the displayed shot plus \
             a capful of speculation, and no more"
        );
        assert!(held.contains(&50), "…and the displayed shot is never rationed, on any posture");
        assert!(!held.is_empty(), "THROTTLED, not stopped — the runway still fills");
        assert_eq!(
            rig.pf_win.get(),
            (lim.ahead, lim.behind),
            "the RUNWAY narrows too — 105 frames ahead is not a battery's speculation depth. This is \
             exactly the assert the SETTINGS-THROTTLE row asserts the negation of. v0.8.196: the \
             depth is 1.5 s / 0.5 s of browsing at the derived ceiling, not the fixed costly 8+3."
        );
        assert_ne!(rig.pf_win.get(), rig.eff_win.get(), "…and that is a real change, not a no-op");
        // v0.8.195 fix tail (skeptic B, O2 — behaviour KEPT, evidence added). The SAME `is_costly`
        // feeds the user-facing cache meter's denominator, so engaging narrows what the bar is
        // measured against. That is RULED HONEST — V4's own question is "is the app keeping up with
        // what it is TRYING to prefetch?", and under the posture the app really is trying for less,
        // which is also why this correctly diverges from `settings_throttle` (a throttle, not a
        // target change). It is asserted here rather than left implicit because the bar visibly
        // JUMPS at every engage/release edge, this is the first posture ever to move that
        // denominator, and it is now on the owner's veto list.
        assert_eq!(
            rig.meter_win.get(),
            (lim.ahead, lim.behind),
            "the meter measures against what the app is trying for, which is the POSTURE's runway now"
        );
        // Round 2a: Power saver keeps its own 24 + 6 (owner ruling), and no narrower — the DECODE
        // runway inside it is narrower still.
        assert_eq!(
            rig.eff_win.get(),
            support::mode_window(released_win, 0.67, lim),
            "the RETENTION window is Power saver's kept window and no narrower: evicting what it holds \
             would make a step backwards pay for a frame the app just threw away"
        );
        assert_eq!(rig.eff_win.get(), (24, 6));

        // RELEASED AGAIN on the same rig, with the capful still in flight: the whole window is back
        // on the very next tick. No hysteresis, no latch — re-plugging is one tick, as L43 requires.
        rig.pop_all();
        let back =
            rig.tick_gate(50, &shots, costly_view(), cap, false, false, false, None, false, false);
        assert!(back.len() > cap + 1, "released restores the full window immediately ({})", back.len());
        assert_eq!(rig.pf_win.get(), rig.eff_win.get(), "…and the full runway with it");
        assert_eq!(
            rig.meter_win.get(),
            rig.eff_win.get(),
            "…and the meter's denominator comes back on the same tick — the jump is symmetric and \
             nothing latches (skeptic B, O2)"
        );
    }

    /// v0.8.196 FIX TAIL (skeptic A, R1 — CONFIRMED, the round's headline defect) — **THE POSTURE
    /// NEVER RAISES THE SPECULATIVE CAP ON A GENUINELY COSTLY FOLDER.**
    ///
    /// v0.8.196 gave the RUNWAY a genuine-costliness guard and gave the CAP none, so on a folder of
    /// 48 MP HEIC that the D3D11VA lane declines — the field log names the class: *"every single-item
    /// (non-grid) HEIC declines this lane"* — or on ANY folder's first ticks (each opens COSTLY, and
    /// `reset_fast_latency` has just run, so the conservative `Default` arm returns `n_max` outright)
    /// the posture whose whole scope is *"cut speculative work"* took the cap from 4 to 8 on the
    /// owner's box and to 31 on a 64-worker one. `admission_cap` only tightens against the LANE cap
    /// and only on a lane-SERVED folder, so nothing else bounded it.
    ///
    /// And it is harm, not merely a bigger number: `costly_prefetch_cap`'s own standing caveat
    /// measures the same 48 MP class at 610–790 ms with the queue drained against 2400–3100 ms
    /// alongside four capped decodes. Eight is worse than four, that latency folds straight back into
    /// `note_fast_latency`, `sustainable` falls further under the floor and `N` stays pinned at the
    /// share — a self-reinforcing state, on battery, on the weakest hardware.
    ///
    /// **THE FIXTURE IS THE POINT.** Every engaged enqueue row in this module drives `jpeg` shots
    /// under `costly_view()`, i.e. nothing genuinely costly is ever in an engaged rig window — which
    /// is exactly why the three re-baselined rows above could pin the widening as correct. This one
    /// drives HEIC under the STATIC PRIOR (the declined / not-yet-proven lane), which is the state.
    ///
    /// RED-FIRST — RUN. Against the shipped `efficiency_concurrency_cap` without its
    /// `any_genuinely_costly` arm this reads `a genuinely costly folder keeps the shipped cap, on any
    /// posture: left: 9 / right: 5`.
    ///
    /// FALSIFIER (L28): drop the `.min(costly_cap)` and this reddens; apply the clamp to a CHEAP
    /// folder too and `the_efficiency_posture_puts_every_format_on_the_costly_runway_and_cap` reddens
    /// — the field case is a JPEG laptop and the clamp must not touch it.
    #[test]
    fn the_posture_never_raises_the_cap_on_a_genuinely_costly_folder() {
        let heics: Vec<Shot> = (0..200).map(heic).collect();
        let jpegs: Vec<Shot> = (0..200).map(jpeg).collect();
        let cap = support::costly_prefetch_cap(18);
        let lim = support::mode_limits(support::MODE_POWER_SAVER, support::CustomLimits::BALANCED_COPY, None, 18, 30.0, None, None, None);
        assert!(lim.concurrency > cap, "premise: the posture wants MORE than the shipped cap");

        // ENGAGED on a genuinely costly folder: the shipped cap stands.
        let rig = Rig::new();
        let q = rig
            .tick_eff(50, &heics, costly_view(), cap, false, false, false, None, false, false, true);
        assert_eq!(
            q.len(),
            cap + 1,
            "a genuinely costly folder keeps the shipped cap, on any posture: {q:?}"
        );
        assert_eq!(rig.cap_eff.get(), cap, "…and the instrument names the cap actually spent");

        // ENGAGED on a CHEAP folder: the posture's own, derived cap — the field case, untouched.
        let rig = Rig::new();
        let q = rig
            .tick_eff(50, &jpegs, costly_view(), cap, false, false, false, None, false, false, true);
        assert_eq!(q.len(), lim.concurrency + 1, "the cheap folder still gets the derived cap: {q:?}");
        assert_eq!(rig.cap_eff.get(), lim.concurrency);

        // RELEASED on the costly folder: byte-identical to v0.8.194, which is the control.
        let rig = Rig::new();
        let q = rig
            .tick_gate(50, &heics, costly_view(), cap, false, false, false, None, false, false);
        assert_eq!(q.len(), cap + 1, "released, the shipped cap is the only one there ever was");
        assert_eq!(rig.cap_eff.get(), cap);

        // …and the pure fn's own table, so the rule is readable without a rig.
        assert_eq!(support::efficiency_concurrency_cap(lim, cap, true), cap, "clamped");
        assert_eq!(support::efficiency_concurrency_cap(lim, cap, false), lim.concurrency, "free");
        assert_eq!(
            support::efficiency_concurrency_cap(support::EfficiencyLimits::RELEASED, cap, false),
            cap,
            "released is the shipped cap whatever the folder holds"
        );
    }

    /// v0.8.195 FIX TAIL (skeptic A, R1 — CONFIRMED) — **THE POSTURE NEVER RATIONS A COMPARE HALF,
    /// AT ANY DISTANCE.**
    ///
    /// The spec's binding scope rule is *"it must NEVER touch … the compare halves"*, and the round
    /// claimed that exemption was inherited. For consumer 3 it was not: `admit_costly_prefetch`
    /// exempts `i == c` and nothing else, so an efficiency-induced `is_costly` put the UNFOCUSED
    /// half behind the 8-ahead / 3-behind costly runway. Four browse steps on the free half is
    /// enough — the pinned half is then 5 behind, `prefetch_admits` refuses it, and the refusal is a
    /// DISTANCE test, so it never lifts while the posture is engaged.
    ///
    /// **BOTH SIDES AND BOTH PREDICATES.** Backward at 9 (past the 3-behind edge) and forward at 12
    /// (past the 8-ahead edge), which is where the bite actually starts on each side; and the row
    /// spends the whole concurrency budget on nearer speculation FIRST, so a half that got in only
    /// because the budget happened to have room would not prove anything. It gets in because it is
    /// exempt.
    ///
    /// The `c` row is the control: genuine format-costliness is untouched by the fix, so this says
    /// nothing about a real HEIC folder, which still takes the costly runway displayed or not.
    ///
    /// RED-FIRST — RUN. Against the shipped `|i| efficiency || …` both halves vanish:
    /// `the pinned half 9 BEHIND the focused one must still be asked for: [50, 49, 51, 48, 52]`.
    ///
    /// FALSIFIER (L28): drop `!displayed(i)` from `eff_spec` and both blocks redden; move the
    /// exemption into `admit_costly_prefetch` instead and the pre-existing costly-format rows
    /// (`ROW 13`, `ROW 14`) change meaning, which is why it is spelled here.
    #[test]
    fn the_efficiency_posture_never_rations_a_far_compare_half() {
        let shots: Vec<Shot> = (0..200).map(jpeg).collect();
        let cap = support::costly_prefetch_cap(18);

        // ── (1) BACKWARD, 9 behind — six past the costly runway's 3-behind edge.
        let rig = Rig::new();
        rig.compare.set(true);
        rig.cmp_a.set(41);
        rig.cmp_b.set(50);
        let q = rig
            .tick_eff(50, &shots, costly_view(), cap, false, false, false, None, false, false, true);
        assert!(
            q.contains(&41),
            "the pinned half 9 BEHIND the focused one must still be asked for: {q:?}"
        );
        assert!(q.contains(&50), "…and so must the focused one: {q:?}");
        // …and the budget really was spent before it got there, so this is the EXEMPTION and not
        // luck: a capful of ordinary speculation is in the queue beside the two halves.
        // v0.8.196: the capful is the POSTURE's derived one now, not the shipped costly cap.
        let ncap = support::mode_limits(support::MODE_POWER_SAVER, support::CustomLimits::BALANCED_COPY, None, 18, 30.0, None, None, None).concurrency;
        assert_eq!(
            q.len(),
            ncap + 2,
            "the focused half (which IS `c` here), the pinned half nine behind it, and a full \
             capful of rationed speculation ({ncap}) — and nothing else: {q:?}"
        );

        // ── (2) FORWARD, 12 ahead — four past the 8-ahead edge.
        let rig = Rig::new();
        rig.compare.set(true);
        rig.cmp_a.set(50);
        rig.cmp_b.set(62);
        let q = rig
            .tick_eff(50, &shots, costly_view(), cap, false, false, false, None, false, false, true);
        assert!(q.contains(&62), "the half 12 AHEAD is exempt on the same terms: {q:?}");
        assert!(q.contains(&50), "{q:?}");

        // ── (3) THE CONTROL: with the posture RELEASED the identical folder is unrationed, so the
        //        row cannot pass by accident.
        let rig = Rig::new();
        rig.compare.set(true);
        rig.cmp_a.set(41);
        rig.cmp_b.set(50);
        let q =
            rig.tick_gate(50, &shots, costly_view(), cap, false, false, false, None, false, false);
        assert!(q.len() > ncap + 2, "released, the whole window goes out ({})", q.len());
        assert!(q.contains(&41) && q.contains(&50));
    }

    /// v0.8.195 FIX TAIL (skeptic A, O2 — CONFIRMED) — **UNDER `FALCON_CLASSIC_POSTURE=1` THE
    /// NARROWING THAT IS STILL IN FORCE IS THE EFFICIENCY ONE, AND THE BOOT LINE SAYS SO.**
    ///
    /// Classic posture hands this step the INERT cost view and `usize::MAX` as the cap — that is
    /// exactly what `main` composes when the switch is set. Both of the classic boot line's clauses
    /// ("full prefetch window for every format, no costly-decode pool cap") are therefore true of
    /// everything the switch owns, and FALSE the moment the efficiency posture engages, which on the
    /// shipped default is any laptop on battery. The RULING keeps efficiency ungated on that switch;
    /// the line has to stop over-claiming instead.
    ///
    /// RED-FIRST — RUN. With the exception clause removed from `classic_posture_boot_line` the
    /// string assert reads "the classic revert's own line must name the posture it does not revert".
    ///
    /// FALSIFIER (L28): AND `posture_live` into `is_costly` (i.e. gate efficiency on the classic
    /// switch after all) and the behavioural half reddens — which is the other branch of the ruling,
    /// and this row is what would have to be re-decided to take it.
    #[test]
    fn classic_posture_does_not_revert_the_efficiency_narrowing_and_the_line_says_so() {
        let shots: Vec<Shot> = (0..200).map(jpeg).collect();
        // What `main` hands the step under FALCON_CLASSIC_POSTURE=1.
        let classic_cap = usize::MAX;
        let classic_view = support::FastCostView::inert();

        // The switch alone: the full window, exactly as its own line promises.
        let rig = Rig::new();
        let plain = rig
            .tick_gate(50, &shots, classic_view, classic_cap, false, false, false, None, false, false);
        assert!(plain.len() > 100, "classic posture alone banks the whole window ({})", plain.len());
        assert_eq!(rig.pf_win.get(), rig.eff_win.get(), "…at the full runway");

        // The switch WITH the posture engaged: the runway narrows anyway.
        let rig = Rig::new();
        let engaged = rig
            .tick_eff(50, &shots, classic_view, classic_cap, false, false, false, None, false, false, true);
        assert_eq!(
            rig.pf_win.get(),
            {
                let l = support::mode_limits(support::MODE_POWER_SAVER, support::CustomLimits::BALANCED_COPY, None, 18, 30.0, None, None, None);
                (l.ahead, l.behind)
            },
            "the narrowing in force under the classic switch is the EFFICIENCY one — and v0.8.196's \
             rate-derived depth, not v0.8.195's fixed costly window"
        );
        assert!(
            engaged.len() < plain.len(),
            "…and it really takes work away ({} vs {})",
            engaged.len(),
            plain.len()
        );
        assert!(engaged.contains(&50), "the displayed shot is exempt on every posture: {engaged:?}");

        // …and the boot line the owner would read while bisecting names the exception.
        let line = support::classic_posture_boot_line();
        assert!(
            line.contains("THE MODE CONTROL") && line.contains("does NOT revert"),
            "the classic revert's own line must name the posture it does not revert: {line}"
        );
    }

    /// v0.8.195 (EFFICIENCY MODE, consumer 5) — **THE GROW RE-DECODE SWEEP IS NOT DISPATCHED, AND
    /// THE STALENESS IS STILL MARKED.**
    ///
    /// The fixture is the maximize case exactly: a small folder whose every frame is cached at the
    /// PRE-GROW bucket (1024) against the step's live want (2048) — which is what
    /// `step_adaptive_res` leaves behind on a same-tier grow. Those frames keep DISPLAYING, image-fit
    /// upscaled and slightly soft, while the dim-aware filter marks them for re-decode in place. A
    /// folder small enough that EVERY index is one of them is deliberate: it isolates this cut from
    /// consumer 3's rationing, which would otherwise be spending the same budget in the same queue.
    ///
    /// **THE SHAPE IS THE WHOLE FINDING.** What is suppressed is the DISPATCH, never the MARK — the
    /// classifier still answers `Some(true)` for every one of those indices (block 1 asks it
    /// directly), so releasing the posture re-sharpens through the ordinary want path with nothing
    /// to invalidate and no machinery to stand down. Suppressing the mark instead would have needed
    /// a second mechanism to un-suppress it, which is the L43 class this round is written to avoid;
    /// it is also why L45 does not bite here, since nothing was produced and no dedup record moved.
    ///
    /// The displayed set is exempt — the same `support::displayed_shot` spelling the gesture hold
    /// and the upload backpressure ask, OR-ed at one site behind one exemption.
    ///
    /// RED-FIRST — RUN. With `stale_upgrades.contains(&i)` dropped from the `askable` filter,
    /// block 2 reads `the grow sweep is HELD — nothing but the displayed shot may leave: [5, 4, 6,
    /// 3, 7, 2, 8, 1, 9, 0, 10, 11]`.
    ///
    /// FALSIFIER (L28): drop the suppression term and block 2 reddens; suppress the MARK instead
    /// (answer `None` from `fast_want_class` under the posture) and block 1 reddens AND block 3's
    /// re-sharpen reddens, because there would be nothing left to want.
    #[test]
    fn the_efficiency_posture_holds_the_grow_re_decode_and_still_marks_it_stale() {
        let shots: Vec<Shot> = (0..12).map(jpeg).collect();
        let cap = support::costly_prefetch_cap(18);
        let stale = || FastEntry {
            rendition: Default::default(),
            img: slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1)),
            w: 1,
            h: 1,
            blur: Arc::from(vec![0u8; 4].into_boxed_slice()),
            bw: 1,
            bh: 1,
            dim: 1024, // the PRE-GROW bucket; the step runs at want 2048
            turns: 0,
        };
        let rig = Rig::new();
        for i in 0..12usize {
            rig.fast.cache.borrow_mut().insert(i, stale());
        }

        // ── (1) THE MARK IS UNTOUCHED. The classifier the want list is built from, asked directly.
        for i in 0..12usize {
            assert_eq!(
                fast_want_class(rig.fast.cache.borrow().get(&i), 2048, 0),
                Some(true),
                "index {i} must still READ stale — the posture holds the ask, never the mark"
            );
        }

        // ── (2) ENGAGED: the sweep is not dispatched, and the displayed shot still is.
        let q = rig
            .tick_eff(5, &shots, costly_view(), cap, false, false, false, None, false, false, true);
        assert_eq!(
            q,
            vec![5],
            "the grow sweep is HELD — nothing but the displayed shot may leave: {q:?}"
        );

        // ── (2b) Round 2a: the hold is Power saver's alone. BALANCED re-sharpens the grown window
        //        through the ordinary path (its own concurrency, its own runway).
        let brig = Rig::new();
        for i in 0..12usize {
            brig.fast.cache.borrow_mut().insert(i, stale());
        }
        let balanced = support::mode_limits(support::MODE_BALANCED, support::CustomLimits::BALANCED_COPY, None, 18, 30.0, None, None, None);
        let bq = brig.tick_mode(5, &shots, costly_view(), cap, false, balanced);
        assert!(bq.len() > 1, "Balanced does not hold the sweep — only Eco does: {bq:?}");

        // …and in COMPARE both on-screen halves come with it, the same exemption every other holding
        // site asks. (Half B is a photograph the user is LOOKING AT; a soft one is not acceptable
        // there for the same reason it is not acceptable on the stage.)
        // v0.8.195 fix tail (skeptic A, R1): the halves are FIVE apart and the far one is BEHIND —
        // past the costly runway's 3-behind edge, which is where the first cut refused it. Fixtured
        // 3 apart, this block sat inside the runway and could never exercise the defect it claimed
        // to cover; see `the_efficiency_posture_never_rations_a_far_compare_half` for the dedicated
        // row on both edges.
        rig.compare.set(true);
        rig.cmp_a.set(0);
        rig.cmp_b.set(5);
        let q = rig
            .tick_eff(5, &shots, costly_view(), cap, false, false, false, None, false, false, true);
        assert_eq!(
            q,
            vec![5, 0],
            "the displayed SET, nearest-first — including a half FIVE behind, which the costly \
             runway would otherwise refuse for as long as the posture is engaged"
        );
        rig.compare.set(false);
        rig.cmp_a.set(0);
        rig.cmp_b.set(0);

        // ── (3) RELEASED: the identical want set goes out on the very next tick, with no
        //        invalidation pass and nothing to stand down. That is the L43 half of the shape.
        let q =
            rig.tick_gate(5, &shots, costly_view(), cap, false, false, false, None, false, false);
        assert_eq!(q.len(), 12, "released, the whole sweep goes out again: {q:?}");
        for i in 0..12usize {
            assert!(q.contains(&i), "released re-sharpens index {i} through the ordinary path: {q:?}");
        }
    }

    /// ROW 13 (v0.8.157, §4 — owner ruling 1) — THE SETTINGS-OPEN THROTTLE RATIONS A **JPEG** FOLDER,
    /// through the real enqueue step, and gives the whole window straight back when the sheet closes.
    ///
    /// This is the ruling's shape as a measurement: *"loading ahead should not be stopped, but
    /// throttled so that there is enough performance headroom for settings panel to scroll
    /// smoothly."* A JPEG folder is the case that could not be rationed AT ALL before this wave —
    /// `costly_by_prior(Jpeg)` is false by construction and always will be — and it is exactly the
    /// folder the owner scrolls Settings over most. The rationing is the PROVEN v0.8.114 machinery:
    /// no new counter, no new queue, no second throttle. What the throttle changes is who spends it.
    ///
    /// FALSIFIER (L28): delete the `|| settings_throttle` term from `step_prefetch_fast`'s
    /// `is_capped` and the THROTTLED row reddens (a JPEG folder would hand the pool its whole
    /// 105-frame window while the sheet is open, which is v0.8.156). Latch the term instead of
    /// re-reading it (a `Cell` that survives the close) and the RELEASED row reddens — the ruling
    /// requires an instant restore with no hysteresis.
    #[test]
    fn the_settings_throttle_rations_a_cheap_folder_and_releases_instantly() {
        let shots: Vec<Shot> = (0..200).map(jpeg).collect();
        let cap = support::costly_prefetch_cap(18);

        // SHEET CLOSED — v0.8.156, byte for byte: a JPEG folder is unrationed.
        let rig = Rig::new();
        let open = rig.tick_posture(50, &shots, costly_view(), cap, false, false, false, None);
        assert!(
            open.len() > cap + 1,
            "a cheap folder normally banks its whole window ({} frames)",
            open.len()
        );

        // SHEET OPEN — the costly ceiling, for a format that has no costly prior at all.
        let rig = Rig::new();
        let throttled = rig.tick_posture(50, &shots, costly_view(), cap, false, false, true, None);
        assert_eq!(
            throttled.len(),
            cap + 1,
            "throttled to the costly ceiling: the displayed shot plus a capful of speculation"
        );
        assert!(throttled.contains(&50), "…and the displayed shot is never rationed");
        assert!(!throttled.is_empty(), "THROTTLED, not stopped — the ruling's own word");

        // …and the runway is NOT narrowed with it: what fell is concurrency, not how far ahead the
        // app is willing to look. (`cwin=` would print on a JPEG folder if this were wrong.)
        assert_eq!(
            rig.pf_win.get(),
            rig.eff_win.get(),
            "the throttle caps concurrency; it must not quietly collapse the runway to 8+3"
        );

        // CLOSED AGAIN on the same rig, with the capful still in flight: the gate itself is open on
        // the very next tick. What remains is only the in-flight work draining under the marks it
        // was admitted with — which is not hysteresis, it is arithmetic (in-flight decodes cannot be
        // recalled; `costly_prefetch_budget`'s standing note says so).
        rig.pop_all();
        let released = rig.tick_posture(50, &shots, costly_view(), cap, false, false, false, None);
        assert!(
            released.len() > cap + 1,
            "closing the sheet restores the full window immediately ({} frames)",
            released.len()
        );
    }

    /// ROW 14 (v0.8.157, §5 — owner ruling 2) — THE LANE CAP LEVER BINDS A **PROMOTED** HEIC FOLDER,
    /// AND ONLY WHEN IT IS SET.
    ///
    /// The folder this is about is the one the 2026-08-06 investigation measured: the hardware lane
    /// serves it, so `heic_fast_accelerated()` is true, so HEIC's prior is Cheap, so the cap governs
    /// NOTHING — and eighteen workers queue on a three-session decoder (96–97 checkout waits per
    /// run, worst 4963 ms against a 5000 ms soft-fail cliff). The lever re-arms the cap for exactly
    /// that folder without touching the wide CHEAP runway E5 earned.
    ///
    /// THE DEFAULT IS THE FIRST ASSERTION, and it is the wave's whole promise: unset changes nothing.
    ///
    /// v0.8.160 (P1/U3) — THE `not_served` ROW USED `Some(4)` AND COULD NOT REDDEN. `cap` here is
    /// `costly_prefetch_cap(18)` = 4, so `admission_cap(4, Some(4))` is 4 whether or not the lever
    /// is scoped to the lane: the row asserted `cap + 1` and got `cap + 1` from the defect too. It
    /// asks for `Some(2)` now — a number the shipped cap does NOT already equal — so the arithmetic
    /// the finding is about is visible in the assertion.
    ///
    /// FALSIFIER (L28): drop the `cost.heic_is_lane_served()` term (from the membership guard OR
    /// from the cap number `step_prefetch_fast` derives) and the lever also binds a folder the lane
    /// DECLINES — where HEIC's prior is already Costly and the ordinary cap governs it — so
    /// `FALCON_HEIC_LANE_CAP=2` silently halves the shipped cap on a WIC folder: the `not_served`
    /// row reddens with 3 admissions where 5 are owed. Drop the `lane_cap.is_some()` term and the
    /// ARMED/UNARMED rows become the same run, i.e. the A/B this lever exists for stops existing.
    #[test]
    fn the_lane_cap_lever_binds_a_promoted_heic_folder_only_when_it_is_set() {
        let shots: Vec<Shot> = (0..200).map(heic).collect();
        let cap = support::costly_prefetch_cap(18);
        // The PROMOTED folder: the lane is serving, so the prior reads Cheap and nothing is capped.
        let served = support::FastCostView::for_test(0, 0, true);
        assert!(!served.costly_by_prior(SrcKind::Heic), "the premise: a promoted folder is uncapped");

        // UNSET — today's behaviour, and this build's default.
        let rig = Rig::new();
        let today = rig.tick_posture(50, &shots, served, cap, false, false, false, None);
        assert!(
            today.len() > cap + 1,
            "unset: the whole window goes to the pool, exactly as v0.8.156 ({} frames)",
            today.len()
        );

        // ARMED at the suggested measurement value (MAX_SESSIONS + 1 = 4).
        let rig = Rig::new();
        let capped = rig.tick_posture(50, &shots, served, cap, false, false, false, Some(4));
        assert_eq!(capped.len(), 5, "4 speculative decodes + the displayed shot's own — the +1 shape");
        assert!(capped.contains(&50), "the shot on screen is exempt at admission, as always");
        // The RUNWAY is untouched: E5's wide CHEAP window is what banks 100 held-key frames.
        assert_eq!(
            rig.pf_win.get(),
            rig.eff_win.get(),
            "the lever caps session-bound concurrency; the CHEAP runway is E5's and stays"
        );

        // A NOT-SERVED folder (the lane declines every file — Windows/Android/Adobe exports): its
        // prior is already Costly, the ordinary cap governs it, and the lever must not narrow that.
        let rig = Rig::new();
        let not_served = rig.tick_posture(50, &shots, costly_view(), cap, false, false, false, Some(2));
        assert_eq!(
            not_served.len(),
            cap + 1,
            "a declining folder is governed by the shipped costly cap, not by the lane lever — \
             neither its MEMBERSHIP nor its NUMBER"
        );

        // …and the SETTINGS THROTTLE on that same declining folder spends the SHIPPED cap too. The
        // throttle widens WHO spends the budget; the lane lever must not shrink the budget itself
        // under a folder it does not govern (defect (ii): every format's cap tightened while the
        // sheet was open, on a lane that had declined every file).
        let rig = Rig::new();
        let sheet_open = rig.tick_posture(50, &shots, costly_view(), cap, false, false, true, Some(2));
        assert_eq!(
            sheet_open.len(),
            cap + 1,
            "the Settings throttle spends the SHIPPED costly cap on a declining folder, not the \
             lane lever's number"
        );
    }
}

//! How far ahead the fast and detail tiers prepare, and how fast: the fast tier's cost window and the costly-prefetch
//! ration, the cache meter, derive frames, the detail tier's pace and dispatch, the wheel and held-key notes, the tick's cadence
//! constants, and a few frame-loop predicates (activity, the OOM frame cap, a failed upload's latch).
use super::*;

/// Full-raster CPU formats may be cheap on one machine and costly on another.
/// JPEG's scaled decoder and HEIC's existing lane policy retain their own rules.
pub(crate) fn adaptive_raster_cost(kind: SrcKind) -> bool {
    matches!(kind, SrcKind::Png | SrcKind::Tiff | SrcKind::Webp | SrcKind::Jxl | SrcKind::Bmp | SrcKind::Gif)
}

pub(crate) fn raster_cost_step(kind: SrcKind, prior: FastCost, current: FastCost, median: u32, relax: Option<u32>) -> FastCost {
    fast_cost_step(if adaptive_raster_cost(kind) { FastCost::Costly } else { prior }, current, median, relax)
}

/// A closed measurement window whose median is BELOW this relaxes a Costly format's RUNWAY to the
/// full window — a 12 MP HEIC master decodes fast enough that a deep window costs about what a JPEG
/// folder's does. v0.8.112: the runway ONLY. The cap is not on this circuit at all (see the header),
/// so the worst a wrong answer here can buy is a deeper queue at the same 4-way concurrency.
pub(crate) const FAST_COST_RELAX_MS: u32 = 250;
/// …and a median at/above this tightens it back. The gap between the two is the level hysteresis
/// (the l2/pool_gov idiom). v0.8.111 argued the gap alone made the loop stable; it did not, because
/// the decision changed the measurement by more than the band (the audit's P2). What makes it stable
/// now is that the measurement no longer changes the concurrency, plus the probation + one-relax
/// rules in [`note_fast_cost`].
pub(crate) const FAST_COST_TIGHTEN_MS: u32 = 600;

/// v0.8.112 (R1c): a sample that ran with MORE than this many costly decodes in flight (itself
/// included) is SATURATED — it describes the pool under load, not the format. Relax decisions
/// discard those; a tighten reads the whole window, because "slow while the pool is busy" is exactly
/// the condition a narrow runway exists to fix.
///
/// v0.8.114 (V3): "ran with" is now literal — see [`costly_regime_max`]. Under v0.8.112's
/// START-ONLY annotation the four jobs of one capful popped serially under the pump mutex and
/// recorded regimes 1, 2, 3, 4, so half of every saturated capful was filed as unloaded and two
/// ordinary capfuls always supplied the [`FAST_COST_MIN_QUIET`] quorum. The quorum gated nothing at
/// cap = 4 and the "unloaded median" was computed from fully contended timings.
pub(crate) const FAST_COST_QUIET_REGIME: u32 = 2;
/// …and how many quiet samples a closed window must hold before a relax may be considered at all.
/// Fewer than this and the window simply has no unloaded evidence, so the class holds.
pub(crate) const FAST_COST_MIN_QUIET: usize = 4;

/// v0.8.114 (V3): the regime annotation a finished fast decode carries — the MAXIMUM costly
/// concurrency it was ever exposed to, not the count at the instant it was popped.
///
/// `at_pop` is what [`pump_pop`] returned when the worker took the job (itself included);
/// `at_finish` is `costly_inflight.len()` re-read the moment the decode returned, before this id is
/// cleared — so it too counts itself. The max of the two is what
/// [`fast_cost_window_decision`] filters on.
///
/// WHY THE MAX AND NOT THE START: workers pop SERIALLY under the pump mutex, so one capful of four
/// records 1, 2, 3, 4 at pop while all four then run concurrently for essentially their whole
/// duration. Taking the max lifts the first two to the concurrency they actually experienced, which
/// is what makes [`FAST_COST_QUIET_REGIME`] mean what its doc says. It is still a two-point sample
/// of a continuous quantity — a decode that starts alone, is joined by three others halfway and is
/// finished before they are can still under-report — but that is a conservative direction for the
/// only decision it feeds (a relax), and it costs one uncontended lock per decode instead of
/// polling.
pub(crate) fn costly_regime_max(at_pop: u32, at_finish: usize) -> u32 {
    at_pop.max(at_finish as u32)
}

/// v0.8.112 (R1c): reduce one closed sample window to what [`fast_cost_step`] needs — the median of
/// EVERYTHING (what a tighten is judged on: the user's real experience of this folder) and, when the
/// window earns one, the median of the UNSATURATED samples (what a relax is judged on).
///
/// `relax_spent` is this folder's one-relax latch (R1b): once a format has been relaxed here, no
/// further relax is offered until the next folder swap resets the map, so a class cannot flap.
/// Returns `None` for the relax median when the window is too loaded to speak or the latch is spent.
pub(crate) fn fast_cost_window_decision(
    samples: &[(u32, u32)],
    relax_spent: bool,
) -> (u32, Option<u32>) {
    let all: Vec<u32> = samples.iter().map(|&(ms, _)| ms).collect();
    let quiet: Vec<u32> = samples
        .iter()
        .filter(|&&(_, regime)| regime <= FAST_COST_QUIET_REGIME)
        .map(|&(ms, _)| ms)
        .collect();
    let relax =
        (!relax_spent && quiet.len() >= FAST_COST_MIN_QUIET).then(|| median_ms(&quiet));
    (median_ms(&all), relax)
}

/// v0.8.112 (R1b — PROBATION): how many samples close the window for a slot in state `cur` under
/// `prior`. A class that has been RELAXED is re-judged on [`FAST_COST_PROBATION_WINDOW`] frames
/// instead of the full [`FAST_COST_WINDOW`], so a wrong relax costs a few frames of deep queue
/// rather than a second full window of them. Everything else — including every Cheap-prior format,
/// which can never transition at all — keeps the full window.
pub(crate) fn fast_cost_window_len(prior: FastCost, cur: FastCost) -> usize {
    if prior == FastCost::Costly && cur == FastCost::Cheap {
        FAST_COST_PROBATION_WINDOW
    } else {
        FAST_COST_WINDOW
    }
}

/// v0.8.111: fold one closed measurement window into a format's live cost class (v0.8.112: the
/// RUNWAY class — the cap follows [`fast_cost_prior`] alone and never reaches this function).
///
/// `prior` is the static class, `cur` the live one, `med_all` the median of every sample in the
/// window just closed (the same statistic the `decode-stats` line reports, and the median for the
/// same reason: the browse lane's cost distribution is bimodal). `relax` is the median of the
/// UNSATURATED samples — `None` when the window held too few of them ([`FAST_COST_MIN_QUIET`]) or
/// when this folder has already spent its one relax for the format, and `None` therefore means
/// "no relax may be considered this window", never "relax to something".
///
/// THE ONE-WAY RULE: a measurement may only RELAX the prior, never tighten it. A Cheap prior stays
/// Cheap whatever the numbers say. This is deliberate and conservative — under 18-way contention a
/// 48 MP JPEG's fast decode can measure in the hundreds of ms, and letting that narrow the JPEG
/// window would be exactly the behaviour change this round promised not to make. The cost is that a
/// genuinely slow non-HEIC format (a huge LZW TIFF, say) gets no protection this round; that is a
/// prior to add with its own measurement, not a threshold to loosen.
pub(crate) fn fast_cost_step(
    prior: FastCost,
    cur: FastCost,
    med_all: u32,
    relax: Option<u32>,
) -> FastCost {
    if prior == FastCost::Cheap {
        return FastCost::Cheap; // measurement can never TIGHTEN — the JPEG byte-pin, structurally
    }
    match cur {
        FastCost::Costly => match relax {
            Some(quiet) if quiet < FAST_COST_RELAX_MS => FastCost::Cheap,
            _ => FastCost::Costly,
        },
        FastCost::Cheap if med_all >= FAST_COST_TIGHTEN_MS => FastCost::Costly,
        other => other,
    }
}

/// The forward runway a COSTLY format prefetches over.
///
/// v0.8.112 re-derives the sizing from the POST-CAP measurement rather than the uncontended one
/// v0.8.111 quoted (the audit's P11): with [`costly_prefetch_cap`] workers on it, a 48 MP HEVC
/// frame measures 2.5–3.1 s, so 8 frames over 4 workers is ~6 s of pool work, not the ~3 s the old
/// note claimed. 8 is kept anyway, and the reason is now stated honestly: it is ~6 s of runway that
/// a browse at human speed stays ahead of, and — the property that actually matters — it is
/// SHALLOW enough that the queue drains within a couple of frames of the user stopping, which is
/// what leaves the box free for the zoom or thumbnail that follows. (105 forward at that cost is the
/// ~15 s backlog the owner measured.) The depth is a comfort knob; the concurrency cap is the
/// safety property, and they are now independent (see the header).
pub(crate) const COSTLY_PREFETCH_AHEAD: usize = 8;
/// …and the backward one. Asymmetric for the same reason the full window is (browse runs forward),
/// and short because a backward step over a visited shot is usually served from the RAM L2 with no
/// decode at all — which the posture leaves at the FULL window on purpose.
pub(crate) const COSTLY_PREFETCH_BEHIND: usize = 3;

/// v0.8.111: the DECODE runway for a costly format, given the tick's capacity-clamped window.
///
/// `.min(full)` on both sides is load-bearing: a window already squeezed by the byte budget (or
/// collapsed to (0,0) by G7/H4) must never be WIDENED by the costly rule. The posture can only ever
/// take runway away.
pub(crate) fn costly_prefetch_window(full: (usize, usize)) -> (usize, usize) {
    (COSTLY_PREFETCH_AHEAD.min(full.0), COSTLY_PREFETCH_BEHIND.min(full.1))
}

/// v0.8.114 (V4): the meter's per-DIRECTION denominator, counted PER SHOT — how many frames each
/// side of `c` the prefetcher is TARGETING this tick.
///
/// A frame is being attempted if it is cheap (the full retention window applies to it) OR it is
/// costly and sits inside the costly runway. That is exactly `admit_costly_prefetch`'s runway rule,
/// asked per index instead of per folder.
///
/// **v0.8.179 (W4 wave-2 tail): IT IS THE INTENT, NOT THE DISPATCH, AND THAT IS DELIBERATE.** The
/// sentence above used to read "ACTUALLY trying to bank this tick", which stopped being true when
/// the fast tier gained a hold: while `fast_hold` is in force the step targets the same window and
/// sends nothing. `step_prefetch_fast` computes this denominator BEFORE that hold (and the meter
/// reads exactly this value, through `meter_available`), so a held tick keeps measuring against the
/// window the app intends to bank. Reducing it under the hold would make the bar read ~100 % full
/// for a window that is stone cold — permanently GREEN for behaving correctly, which is R6's
/// dishonesty class inverted and is exactly what the paragraph below was written to remove. A
/// deliberate hold is not a cold cache and it is not a smaller target; it is the same target,
/// later. (The PAUSE case is different and is handled a level up: `meter_available` returns `None`
/// for the (0,0) window and the bar HOLDS its last reading — see `meter_win`'s own doc.)
///
/// WHY NOT `pf_win`: `pf_win` is deliberately folder-grain — `(lo..=hi).any(is_costly)` — because it
/// is a statement about the POSTURE for a log field, and flickering it per tick would make `cwin=`
/// unreadable. v0.8.112's R6 promoted it into this user-facing denominator, so ONE HEIC anywhere
/// within ±105 shots collapsed a JPEG folder's bar to an 8+3 denominator: the eight nearest frames
/// warm in milliseconds and the bar reads ~100 % green with ~100 forward frames stone cold. That is
/// the same dishonesty R6 was written to remove, inverted (permanently green for being cold instead
/// of permanently red for behaving correctly). The mixed JPEG-exports-beside-HEIC-originals folder
/// is the ordinary iPhone-import shape this whole posture is about, so it is not a corner case.
///
/// Cost is ≤ `full.0 + full.1` classifier calls per tick (~140 worst case, each a slice index + a
/// match) — the meter itself already does that many `HashMap` probes.
pub(crate) fn meter_attempted<F: FnMut(usize) -> bool>(
    full: (usize, usize),
    win: (usize, usize),
    c: usize,
    len: usize,
    mut costly: F,
) -> (usize, usize) {
    let ahead = (1..=full.0.min(len.saturating_sub(1).saturating_sub(c)))
        .filter(|&k| !costly(c + k) || prefetch_admits(c + k, c, win))
        .count();
    let behind = (1..=full.1.min(c))
        .filter(|&k| !costly(c - k) || prefetch_admits(c - k, c, win))
        .count();
    (ahead, behind)
}

/// v0.8.113: THE CACHE METER'S DENOMINATOR — how many frames each side of `c` the meter counts
/// against, or `None` when this tick describes a **pause** rather than a target.
///
/// The meter answers exactly one question: *how full is the cache against the STEADY prefetch
/// target?* The target is what the prefetcher is trying to bank — [`meter_attempted`]'s per-shot
/// count — clamped by the retention window (`eff_win`) it can never exceed and by how many frames
/// the folder actually has in each direction.
///
/// **A PAUSE IS NOT A TARGET CHANGE.** The window legitimately collapses to `(0, 0)` for the
/// duration of a pause: G7/H4's window collapse while a decode the user is waiting on holds the
/// pool ([`collapse_fast_window`]), the v0.8.112 interactive duck's sibling states, and the
/// folder-open priming hold ([`open_prime_holds`]). Those say "enqueue NOTHING this tick", which is
/// a statement about the posture and not about what the app is trying to bank. Fed to the meter as
/// a denominator they produce 0/0 — a reading with no meaning, which draws as two zero-width halves
/// whose `if` mount-gates in `ui/main_window.slint` then UNMOUNT, i.e. the indicator vanishing and
/// flashing back on every settle of an ordinary HEIC browse (owner report + screenshot, 2026-07-28:
/// "Cache: behind 0/0, ahead 0/0").
///
/// `None` therefore means HOLD: the meter writes nothing at all and keeps its last steady reading,
/// numerator and denominator alike. That is also the honest report — while the window is collapsed
/// the prefetcher enqueues nothing, so the reading genuinely is not moving.
///
/// THE RULED CONSEQUENCE (v0.8.113, ratified v0.8.114): a FOLDER SWAP arms the priming hold, which
/// collapses the window before the new folder's first frame is banked — so for that hold (bounded
/// by [`OPEN_PRIME_MAX_MS`], ~500 ms) the meter shows the OLD folder's last steady reading. It is
/// stale-but-plausible rather than blank. That is the ruled behaviour and not an oversight: the
/// alternative is the 0/0 unmount this function exists to stop, and it self-corrects on the first
/// tick the new folder's window opens.
///
/// Nearby photos (2 November): that consequence now applies only where priming still shuts the window
/// ([`priming_shuts_window`]: HEIC, a RAW develop, the Mac). On other formats the window stays real
/// through the hold, so the meter reads the new folder (0 of N) straight after a landing. That reading
/// is honest, and it cannot be the 0/0 unmount, because the window is not `(0, 0)`.
pub(crate) fn meter_available(
    eff: (usize, usize),
    attempted: (usize, usize),
    c: usize,
    len: usize,
) -> Option<(usize, usize)> {
    // What the app is TRYING to bank, then the retention window it can never exceed, then the
    // folder's own edges. (`attempted` is already computed against both; the clamps are belt-and-
    // braces and keep this readable as "the target …and the window …and the folder".)
    let ahead = attempted.0.min(eff.0).min(len.saturating_sub(1).saturating_sub(c));
    let behind = attempted.1.min(eff.1).min(c);
    // With len ≥ 2 (the meter's own precondition) at least one direction has a neighbour, so BOTH
    // being zero can only mean a collapsed window — never a folder edge, never a 1-shot folder.
    ((ahead, behind) != (0, 0)).then_some((ahead, behind))
}

/// (Available, cached) for one side of the bar. A known cloud-only photo counts if cached.
pub(crate) fn meter_side(
    photos: impl Iterator<Item = usize>,
    cached: impl Fn(usize) -> bool,
    noted: &HashSet<usize>,
) -> (usize, usize) {
    let (mut available, mut have) = (0, 0);
    for i in photos {
        let ready = cached(i);
        if ready || !noted.contains(&i) {
            available += 1;
            have += usize::from(ready);
        }
    }
    (available, have)
}

/// v0.8.115: THE frosted-blur mip a fast-tier frame ships with — one function, so the decode pool
/// and the derive worker cannot produce differently-sourced blurs for the same tier.
///
/// The body is byte-for-byte the block the pool worker has run since A3 (§61), lifted verbatim:
///   * `async_blur` OFF → empty, and the serial upload thread rebuilds it (the old W2 path);
///   * `frost_thumb` ON → try the shared thumb-derived 160 px mip FIRST, accepted only when its
///     SOURCE DESCRIPTION matches this frame's ([`crate::tick::frost_mip_hit`], v0.8.106 W5), so
///     `FastEntry.blur` is in `shot_gamut[idx]` BY CONSTRUCTION whichever producer built it;
///   * a miss bumps `fmiss` and builds from the frame itself, which is right by construction.
///
/// It matters MORE for the derive than for the pool: the mip is what the frosted backdrop is
/// composited from, and a derived frame whose blur came from somewhere else would be a frame a
/// consumer CAN tell apart from a decoded one — which is the one property the derive path must not
/// break. (The read is also cheap here: the derived frame is ~14 MB, not the pool's ~186 MB master,
/// so a miss costs ~10 ms rather than ~30.)
pub(crate) fn fast_blur_mip(
    rgba: &[u8],
    w: u32,
    h: u32,
    // The photo's id, read by the worker with the list under the list's lock: the parked mip is
    // the one kept for THIS photo. `None` (no such photo in the list the job read) is a miss.
    shot: Option<crate::identity::ShotId>,
    gamut: Gamut,
    frost_map: &crate::tick::FrostMap,
    frost_thumb: bool,
    frost_misses: &AtomicUsize,
    async_blur: bool,
) -> (Vec<u8>, u32, u32) {
    if !async_blur {
        return (Vec::new(), 0, 0);
    }
    let from_thumb = if frost_thumb {
        let parked = shot.and_then(|id| frost_map.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned());
        let hit = crate::tick::frost_mip_hit(parked, gamut);
        if hit.is_none() {
            frost_misses.fetch_add(1, Ordering::Relaxed);
        }
        hit
    } else {
        None
    };
    match from_thumb {
        // `Decoded::blur` is Vec<u8>, so this copies the small mip out of the Arc (~0.05 ms) —
        // negligible vs the whole-frame read it replaces.
        Some((mip, mw, mh)) => (mip.to_vec(), mw, mh),
        None => falcon_decode::downscale_frost_rgba(rgba, w, h, BLUR_DIM),
    }
}

/// v0.8.116 (R4): THE DERIVE, as one function — a [`DeriveJob`] in, the [`Decoded`] frame the fast
/// tier banks out, plus the reduction's own span in ms for the log line.
///
/// It was the body of the derive worker's closure in `main`, where nothing could reach it: the frame's
/// STAMPS are the whole contract of this path (`Decoded` is documented as "everything else about the
/// frame is IDENTICAL to a decoded one by construction — `gamut`, `dim`, `sup`, `base` and the pixels
/// are stamped exactly as the pool stamps them"), and a claim that strong with no test in front of it
/// is a claim one careless edit can silently break. Lifted here, a row can hold every stamp — which is
/// the L28 gap the v0.8.115 close recorded against itself.
///
/// The stamps that are not simply the job's own fields are the ones worth naming: `dim` and `sup` are
/// the fast tier's live WANT bucket and sampling mode as they were when the detail worker created the
/// job (the same two values the pool worker reads at decode START, so a mid-flight tier flip drops this
/// frame at the drain exactly like a decoded one), and `derived` is TRUE — the one bookkeeping
/// difference, which stops the drain clearing pump marks this id never owned.
///
/// The blur mip goes through [`fast_blur_mip`], the same function the pool worker uses, so a derived
/// frame's frosted backdrop comes from the same place a decoded one's does. Deliberately built from the
/// DERIVED frame, never the master: that is what the pool does with its own frame, and it is a ~14 MB
/// read here instead of ~186 MB.
///
/// v0.8.168 (F5) — WITH ONE EXCEPTION, AND IT IS AN ACCOUNTING ONE. `fast_blur_mip`'s reuse probe
/// asks [`crate::tick::frost_mip_hit`] whether the THUMB tier's parked mip may serve this frame's
/// blur, and that predicate requires the two to agree about what their pixels are. A MANAGED derive
/// is stamped in the OUTPUT gamut while every thumb mip is stamped in the file's own — so the probe
/// can only ever miss, and every miss bumps `frost_misses`, whose documented meaning is a divergent
/// class "measured EMPTY on the testkit" (see `frost_mip_hit`). One phone folder browsed on a
/// gpu-colour box would have printed `fmiss=` in the hundreds and sent the next reader hunting a
/// colour-space divergence that does not exist. So the probe is SKIPPED for a managed derive rather
/// than allowed to fail: the mip is downscaled from the derived frame, which is what the miss
/// produces anyway, and the counter keeps meaning what it says.
/// v0.8.172 (G4) — AND IT IS ONE FUNCTION AGAIN. v0.8.170 split a `derive_frame_from` out of this so
/// the fast pool could reduce from a buffer it was holding; with the reduction back on this thread
/// where v0.8.115 measured it belonging, the split has no second caller and the two producers are
/// once more distinguished by DATA ([`DeriveSource`]) rather than by a second entry point.
///
/// # v0.8.172 (G7 ii) — THE ARM THAT DOES NOT REDUCE AT ALL
///
/// [`master_serves_scrub`] asks the reduction's own near-stop question BEFORE running it, and when
/// the answer is "this would be a verbatim copy" the master is handed on AS the scrub frame — moved,
/// not copied, stamped at the master's own bucket, and flagged [`L2Deposit::FrameIsMaster`] so one
/// buffer serves both tiers and the RAM deposit is still the full-res tier's own frame. `derive_ms`
/// is then `None`, which is what stops the log printing identical dims as though a reduction ran.
/// v0.8.173 (H10) — **THE REFUSED DETAIL DERIVES, COUNTED**, because G4 gave the derive worker a
/// second producer and told the field nothing about the contention that creates.
///
/// The channel is a rendezvous (capacity 0) and the detail tier `try_send`s: a refusal costs that
/// shot its banked scrub copy and nothing else. That was ~free while the worker's only job was the
/// detail tier's own masters, which arrive one at a time from one worker. On a ONE-DECODE folder the
/// fast pool is also feeding it — up to `cap_eff` masters at once, each taking ~30–60 ms to reduce —
/// so the detail tier's `try_send` now meets a busy worker where it used to meet an idle one.
///
/// It self-heals and it is bounded (the posture is mostly exclusive: a folder the lane is SERVING is
/// CHEAP, and `derive_c_fast_frame` — the tick suppression that makes a detail derive necessary at
/// all — is a COSTLY-posture behaviour), but "mostly" is a claim, and the honest way to hold a claim
/// like that is one number in the field log rather than a paragraph. Swapped out per `perf:` window,
/// exactly like `fmiss=`, and printed only when it is non-zero so an ordinary folder's line is
/// byte-identical to v0.8.172's.
static DERIVE_REFUSED: AtomicUsize = AtomicUsize::new(0);

/// The detail tier's derive hand-off was refused (the worker was busy). One increment, no log.
#[inline]
pub(crate) fn note_derive_refused() {
    DERIVE_REFUSED.fetch_add(1, Ordering::Relaxed);
}

/// Take this window's count for the `perf:` line, resetting it — the `fmiss=` discipline exactly.
#[inline]
pub(crate) fn take_derive_refused() -> usize {
    DERIVE_REFUSED.swap(0, Ordering::Relaxed)
}

pub(crate) fn derive_frame(
    job: DeriveJob,
    frost_map: &crate::tick::FrostMap,
    frost_thumb: bool,
    frost_misses: &AtomicUsize,
    async_blur: bool,
) -> (Decoded, Option<u32>) {
    let DeriveJob { ticket, id, shot, gen, rgba: master, w: src_w, h: src_h, dim, sup, gamut, managed, base, src } =
        job;
    // WHICH producer, as the four facts the pixels cannot carry: the pump bookkeeping, the L2
    // deposit, the bucket a non-reduced frame must be stamped at, and (v0.8.173 H5) the develop
    // config the decode was admitted under.
    let one_decode = match src {
        DeriveSource::DetailMaster => None,
        DeriveSource::OneDecode { dim, epoch } => Some((dim, epoch)),
    };
    let one_decode_dim = one_decode.map(|(dim, _)| dim);
    // v0.8.172 (G7 ii): the near-stop arm — no reduction and no second buffer, so two of the three
    // whole-frame copies go (the upload thread's `Vec`→`Arc` remains; H9 b). Only reachable
    // for a one-decode master (the detail tier's master is a NATIVE frame, orders of magnitude past
    // any scrub ask, so its `near_stop_skip_resize` is false by arithmetic).
    if let Some((mdim, mepoch)) = one_decode {
        if master_serves_scrub(src_w.max(src_h), dim, sup) {
            let (blur, bw, bh) = fast_blur_mip(
                &master, src_w, src_h, shot, gamut, frost_map, frost_thumb && !managed, frost_misses,
                async_blur,
            );
            return (
                Decoded {
                    ticket, id,
                    gen,
                    rgba: master,
                    w: src_w,
                    h: src_h,
                    blur,
                    bw,
                    bh,
                    gamut,
                    // THE MASTER'S bucket, not the scrub want: these bytes really were decoded for
                    // `mdim`, and saying so is what lets the ONE deposit satisfy both tiers'
                    // `dim_satisfies` and keeps a later GROW past `mdim` re-decoding honestly.
                    dim: mdim,
                    sup,
                    base,
                    derived: false, // popped off the pump by the fast worker — the drain settles it
                    managed,
                    l2: L2Deposit::FrameIsMaster { epoch: mepoch },
                },
                None,
            );
        }
    }
    let t = Instant::now();
    let (rgba, w, h) = falcon_decode::derive_fast_rgba(&master, src_w, src_h, dim, sup);
    let derive_ms = t.elapsed().as_millis() as u32;
    // v0.8.168 (F5): `!managed` is the probe bypass — see this function's doc. It reads as a
    // second term on the flag rather than as a branch because that is exactly what it is: "may this
    // frame reuse a thumb mip at all", answered before the reuse is attempted and counted.
    let (blur, bw, bh) = fast_blur_mip(
        &rgba, w, h, shot, gamut, frost_map, frost_thumb && !managed, frost_misses, async_blur,
    );
    (
        Decoded {
            ticket, id,
            gen,
            rgba,
            w,
            h,
            blur,
            bw,
            bh,
            gamut, // the gamut these pixels are in (v0.8.167: `dst` if pre-managed)
            dim,   // the WANT bucket, stamped exactly as the pool stamps it
            sup,
            base,
            // THE one difference for the DETAIL tier's derive, and it is bookkeeping only: its id was
            // never popped off the pump, so the drain must not clear pump marks that belong to a real
            // decode of the same shot. The one-decode arm's master WAS popped and says so.
            // See `Decoded::derived`.
            derived: one_decode_dim.is_none(),
            // v0.8.168 (F1): and the bake identity rides with the pixels it describes — `gamut`
            // above is an OUTPUT gamut when this is true, which is the fact `fast_upload_admits`
            // needs and nothing else in the frame can express.
            managed,
            // v0.8.170 + G4: the master this frame was reduced from becomes the RAM resident, under
            // ITS bucket — the one that satisfies both tiers. `Vec`→`Arc` is one memcpy and it
            // happens HERE, on this one thread, which is half of what G4 moved off the 18-way pool.
            l2: match one_decode {
                Some((mdim, mepoch)) => L2Deposit::Master(MasterFrame {
                    rgba: master.into(),
                    w: src_w,
                    h: src_h,
                    dim: mdim,
                    epoch: mepoch,
                }),
                None => L2Deposit::Frame,
            },
        },
        Some(derive_ms),
    )
}

/// Does index `i` sit inside the runway `win` around `c`? Distance 0 (the displayed shot) is always
/// inside — even at a collapsed (0,0), which is how the G7/H4 collapse has always meant "c only".
pub(crate) fn prefetch_admits(i: usize, c: usize, win: (usize, usize)) -> bool {
    let d = i as i64 - c as i64;
    if d >= 0 {
        d <= win.0 as i64
    } else {
        -d <= win.1 as i64
    }
}

/// v1.0.0-rc (FIX 2026-09-07, round X1) — **THE THREE TERMS OF THE COSTLY RATION, AS ONE
/// ARGUMENT.**
///
/// They were three separate parameters of [`admit_costly_prefetch`] until this round gave that
/// function its `explicit` predicate. Eight arguments trip `clippy::too_many_arguments` (the
/// default threshold is 7 and this workspace has no `clippy.toml`), and the round's gate forbids a
/// new `#[allow]`, so the three terms that describe THE RATION — rather than the candidates it
/// judges — travel together. **DEVIATION FROM THE SPEC'S LITERAL SIGNATURE, and the whole of it:**
/// no behaviour rides on the grouping; every field is read exactly where its parameter was read,
/// and the round's rows drive the same table they drove before.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CostlyRation {
    /// The costly runway from [`costly_prefetch_window`].
    pub(crate) win: (usize, usize),
    /// [`costly_prefetch_budget`]'s answer for this tick.
    pub(crate) budget: usize,
    /// v0.8.115 (DERIVE-DON'T-DECODE): the displayed shot's fast frame will be DERIVED from its
    /// detail frame when that lands ([`derive_c_fast_frame`]), so its decode is not dispatched at
    /// all. This is the ONE case in which `c` does not go through — and it is not a rationing
    /// decision: it is the observation that on this lane the fast decode IS the detail decode plus a
    /// reduction, so dispatching it buys a second full HEVC decode of a frame the app is already
    /// producing. `false` restores v0.8.114 exactly (and is what every cheap lane, every scrub, and
    /// `FALCON_CLASSIC_POSTURE=1` pass). It keys on `i == c` and on nothing else — see the
    /// `explicit` bullet below.
    pub(crate) derive_c: bool,
}

/// v0.8.111: filter an ordered prefetch candidate list down to what may be handed to the
/// decode pool THIS tick. The whole of levers 1+2 as one pure decision, so the tick executes it and
/// a test can falsify it.
///
///   * `c` — the displayed shot. EXEMPT from both the runway and the budget: it is the frame the
///     user is looking at, not speculation, and it is precisely what must never queue behind the
///     prefetch. (It also happens to sit at distance 0, which `prefetch_admits` passes; being
///     explicit keeps the exemption a stated rule rather than an emergent one.)
///
///     v0.8.114 (the RED): the exemption is ADMISSION ONLY. The caller marks the shot in
///     `costly_q` on its LANE alone — `if is_capped(i)`, with no `i != c` term — so the decode it
///     starts is entered into `costly_inflight` like any other and the count sites' `i != c`
///     filters make the exemption mean what it was designed to mean: **not counted WHILE
///     displayed**. v0.8.112 filtered at the MARK instead, so a shot dispatched as `c` was invisible
///     to the cap for its entire multi-second decode — and `c` MOVES. Every shot a user stepped
///     through added one unrationed, uncounted HEVC decode on top of the four the cap governed
///     (the owner's `inflight=16` with `win=0+0`; see the module header's ANOMALY-2 entry).
///
///     v0.8.115 (DERIVE-DON'T-DECODE): counting that exempt admission bounded it; it did not make
///     it worth paying. On a capped lane the fast decode IS the detail decode plus a Lanczos, so
///     when the detail path will serve the shot the decode is not dispatched AT ALL and the fast
///     frame is derived from the detail frame's pixels when they land — see `derive_c` below and
///     [`derive_c_fast_frame`]. That is the only case in which `c` is not admitted.
///   * `capped` — v0.8.112: does this shot's LANE PRIOR make it costly? This, and only this, spends
///     the budget. It is deliberately NOT the live class: a measurement must never be able to lift
///     the concurrency cap (the header's rule).
///   * `narrowed` — is this shot COSTLY right now (prior, or the measurement where one has landed)?
///     Only these are confined to the runway. A relaxed HEIC therefore prefetches over the full
///     window while still spending the cap — deeper queue, same concurrency.
///   * `explicit` — v1.0.0-rc (FIX 2026-09-07, round X1): **THE REST OF THE DISPLAYED SET.** The
///     caller's own [`displayed_shot`] closure, so an on-screen COMPARE HALF is exempt from the
///     runway and the budget for the same reason `c` is: it is a photograph the user is looking at.
///     Until this round the exemption was the hand-spelled `i == c` above and nothing else, so a
///     costly half B more than `win.0` ahead of `c` was refused on the runway arm on EVERY tick for
///     as long as it was not the focused half (unbounded), and any costly half B was refused for as
///     long as `interactive_busy` held the budget at zero — [`costly_prefetch_budget`]'s own
///     measured pair for the 8064×6048 (48 MP) class, 610–790 ms with the queue drained and
///     2 400–3 100 ms contended, re-armed by the compare pan or zoom that wanted the half in the
///     first place. This site
///     was the one arm of the caller's four-arm `is_capped` that did not carry the exemption its
///     three siblings carry (`eff_spec`, v0.8.195's fix tail). Note what the exemption does NOT
///     reach: `derive_c` still keys on `i == c` alone, because "one decode serves both tiers"
///     is a fact about the DISPLAYED shot's own detail decode — half B has its own detail frame
///     and needs its own fast frame.
///   * `ration.win` — the costly runway from [`costly_prefetch_window`]. Cheap candidates ignore it
///     and keep the full window the caller already selected them with.
///   * `ration.budget` — [`costly_prefetch_budget`]: the cap minus what the pool is already
///     decoding, or zero while the user is waiting on an interactive decode. Zero means the costly
///     share is spent; the cheap candidates behind it still go through, which is what keeps a mixed
///     folder's JPEGs flowing while its HEICs are rationed.
///
/// `narrowed(i)` always implies `capped(i)` in production (a Cheap prior can never be measured into
/// a Costly class — [`fast_cost_step`]'s one-way rule), but the function does not rely on that.
///
/// Order is preserved, including the caller's missing-frame priority and cache-bar pacing.
///
/// FALSIFIER (L28): drop the `explicit(i)` arm and
/// `the_compare_half_is_not_rationed_as_speculation` reddens at
/// `a compare half is on the screen: it is never rationed as speculation, got [100]`.
pub(crate) fn admit_costly_prefetch<E: Fn(usize) -> bool, F: Fn(usize) -> bool, G: Fn(usize) -> bool>(
    candidates: &[usize],
    c: usize,
    explicit: E,
    capped: F,
    narrowed: G,
    ration: CostlyRation,
) -> Vec<usize> {
    let CostlyRation { win, budget, derive_c } = ration;
    let mut left = budget;
    let mut out = Vec::with_capacity(candidates.len());
    for &i in candidates {
        if i == c {
            if derive_c {
                continue; // one decode serves both tiers — see `derive_c_fast_frame`
            }
            out.push(i); // the displayed shot: never speculation, never rationed
            continue;
        }
        if explicit(i) {
            // v1.0.0-rc (FIX 2026-09-07, round X1): …and so is the OTHER on-screen compare half.
            // Never rationed, never narrowed — and never derived, because the derive is `c`'s.
            out.push(i);
            continue;
        }
        if narrowed(i) && !prefetch_admits(i, c, win) {
            continue;
        }
        if capped(i) {
            if left == 0 {
                continue;
            }
            left -= 1;
        }
        out.push(i);
    }
    out
}

/// v0.8.112 (R2 — ANOMALY-1, the interactive duck): how many costly PREFETCH decodes this tick may
/// hand to the pool.
///
/// `interactive_busy` is an ROI/zoom source decode or a CPU-bound detail decode IN FLIGHT — a frame
/// the user is waiting on right now. While one runs the speculative budget is ZERO.
///
/// WHY, and why it is not the same lever as H4's window collapse: the cap bounds pool SLOTS, and
/// the Store HEVC codec is internally multi-threaded, so 4 costly workers take far more than 4/18
/// of the machine. The owner's measured pair says how much — the same 8064×6048 class costs
/// 610–790 ms with the fast queue drained and 2400–3100 ms alongside four capped costly decodes.
/// Four "free workers" are worth nothing to a decode that has no CPU. Deliberately WITHOUT H4's
/// `!moving` term: that term exists because an ROI decode left in flight when the user takes off
/// again belongs to a shot they are leaving and the fast tier must win then — but this gate rations
/// only SPECULATION and leaves `c` exempt, so a scrub keeps its own frames either way. In-flight
/// costly jobs cannot be cancelled; this stops NEW ones, which is what bounds the overlap.
///
/// TWO MEASURED RESIDUALS, both bounded by one batch of decodes and both left undosed on purpose
/// (v0.8.112, 100-file synthetic, 18-worker box):
///   * THE STOP. The capful in flight at the instant the user stops cannot be recalled, so the
///     first full-res after a browse settles still pays it: 1439–1738 ms against the 795–967 ms the
///     same shots cost with the queue drained. Only a lower resting cap would shrink it, and that
///     would serialise the browse the cap exists to keep parallel.
///   * THE GAP. `step_prefetch_fast` runs BEFORE `step_prefetch_detail` in the tick, so between two
///     consecutive detail decodes there is one tick in which nothing is in flight and nothing is
///     imminent for the DISPLAYED shot — a fresh capful goes out and slows the detail tier's next
///     decode (measured: one ~2.6 s decode per drained cycle).
///
///     v0.8.114 (V2): THE GAP was the whole of the owner's step-through alternation, and it is
///     closed. Its cause was that v0.8.112's imminent clause required `elapsed >= SETTLE_MS`, so on
///     the ~16 ms tick between "the previous full-res finished" and "the tier asks for the next
///     one" a user who had just pressed an arrow read as not-imminent and a capful went out; the
///     next full-res then measured 2500–3200 ms against the 810–910 ms of the cycles where the
///     queue happened to be drained (owner log, 2026-07-28: #3 3212 / #4 851 / #5 2852 / #7 811 /
///     #8 817 / #24 2493 / #25 910 / #26 2831). [`detail_c_dispatch`] now answers "will the tier
///     ask?" instead of "is the tier asking on THIS tick?", so the duck holds through the stepping
///     itself. The residual is THE STOP above, plus the exempt per-shot admission
///     ([`costly_prefetch_cap`]'s CAP+1 note).
pub(crate) fn costly_prefetch_budget(cap: usize, inflight_costly: usize, interactive_busy: bool) -> usize {
    if interactive_busy {
        return 0;
    }
    cap.saturating_sub(inflight_costly)
}

/// v0.8.114 (V2 + V13): does the DETAIL tier dispatch the displayed shot — and if not this tick,
/// will it? ONE predicate, TWO callers, structurally incapable of drifting:
///
///   * [`crate::render_prefetch::step_prefetch_detail`] pushes `c` onto its want list iff this returns
///     [`DetailCDispatch::Now`] — byte-for-byte the v0.8.113 gate;
///   * the tick's `interactive_busy` line ducks the costly prefetch budget to zero iff this returns
///     anything but [`DetailCDispatch::No`] — i.e. `Now` **or** `AtSettle`.
///
/// v0.8.112 hand-mirrored the tier's gate in the tick and the mirror was wrong in three ways at
/// once (the commit claimed it "mirrors `step_prefetch_detail`'s own gate exactly"): it missed the
/// TAP-FROM-STILLNESS route (a tap after a pause makes the tier fire IMMEDIATELY — the v0.3.34
/// rule — while `now - last_motion ≈ 0` made the mirror say not-imminent), it missed ZOOM_SHARP
/// entirely (§43 browse bypasses both the scrub gate and the settle gate, and that mode's clock is
/// PACED by this tier), and it held the budget at zero through the ~0.2 s upload hop of every
/// landing, when the tier will not ask at all.
///
/// THE BROWSE-AWARE ARM (`AtSettle`) is the one that matters for the owner's measurement. While a
/// user is actively stepping, `rapid` is true and the tier defers `c` to the settle — but it WILL
/// ask, on the same shot, as soon as the stepping pauses for [`crate::SETTLE_MS`]. Treating that as
/// "not imminent" is what let a fresh capful of multi-second HEVC decodes go out in the middle of
/// a browse, which is exactly what the browse could not afford. The tier's own gate is unchanged:
/// `AtSettle` never makes it dispatch early.
///
/// `absent` is the tier's FULL absence test for `c` — not in `detail.cache`, not in `detail.failed`,
/// not the id on the upload hop, not already in `det_sent`. The last two are what release the hold
/// when the tier genuinely will not ask (V13).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DetailCDispatch {
    /// A gate refuses, or the frame is already here / already on its way. The tier will not ask.
    No,
    /// The tier is holding `c` for the settle (a rapid nav) and will ask when it arrives.
    AtSettle,
    /// The tier pushes `c` onto its want list THIS tick.
    Now,
}

/// v0.8.124 (R4): §43's rate ceiling — no landing may claim more than 120 fps. v0.7.5's number.
pub(crate) const DETAIL_FPS_CEIL: f32 = 120.0;

/// v0.8.124 (R4/R5): the SLOWEST sustained rate §43 will pace to — stated as the reciprocal of the
/// producer's own acceptance window so the consumer ([`crate::navigation::effective_scrub_fps`]) and the
/// producer ([`detail_fps_fold`]) cannot drift apart. That drift is exactly what R5 repaired: the
/// consumer carried a bare `> 1.0` sentinel from the JPEG era and silently threw away every
/// sub-1 fps rate the I4 window had just been widened to learn, falling back to a benched JPEG
/// figure on the one lane the widening was for. 3.0 s is the slowest production interval the fold
/// accepts, so 1/3 fps is the slowest number it can ever hold.
pub(crate) const DETAIL_FPS_MIN: f32 = 1.0 / crate::navigation::DETAIL_FPS_MAX_GAP_S;

/// v0.8.124 (R4): how much faster the cap PROBES when the lane met it without ever being waited on.
///
/// A landing the browse did not have to wait for proves only a LOWER bound (the lane is at least as
/// fast as the cap); nothing at the pacing site can say how much faster. So the cap creeps up and
/// the next genuinely blocked landing pulls it back — additive-increase / multiplicative-decrease,
/// self-limiting on a truly slow lane, and the only thing standing between a HEIC-learned cap and a
/// whole folder of JPEGs browsed at ~1 fps. 1.25 recovers a 1.1 fps cap to >10 fps in ten steps.
pub(crate) const DETAIL_FPS_PROBE_UP: f32 = 1.25;

/// v0.8.124 (R4) — WHAT ONE §43 STEP IS EVIDENCE OF. Produced by [`DetailPace::on_step`] at the
/// advance itself, never by subtracting two landing timestamps (see [`detail_fps_fold`] for why
/// that subtraction is the estimator reading its own output back).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum DetailPaceSample {
    /// The browse stepped onto a shot whose full-res arrived INSIDE this step's own window.
    /// `secs` is the production interval — from the previous §43 step (the moment the pipeline was
    /// first asked to have this frame ready) to the landing. `held` says whether the advance
    /// actually BLOCKED on `detail_ready` waiting for it, i.e. whether the DECODE was the binding
    /// constraint for this landing rather than the pacer or the user's own browse speed.
    Produced { secs: f32, held: bool },
    /// The frame was already cached before this step's window even opened: the pre-decode bank is
    /// AHEAD of the browse, so the lane is faster than anything measurable here.
    BankAhead,
}

/// v0.8.124 (R4) — THE §43 PACE PROBE: the small amount of state that lets a landing say whether
/// the DECODE was the binding constraint for it.
///
/// Three facts, written from two places. The full-res drain records every landing
/// ([`DetailPace::note_landing`]); the two §43 advance sites record a blocked advance
/// ([`DetailPace::note_hold`]) and consume the probe when they actually step
/// ([`DetailPace::on_step`]). Nothing else touches it, and a folder swap clears it — with `Option`
/// fields, so "no previous step" and "no landing yet" are REPRESENTABLE rather than being faked
/// with `Instant::now()` at construction (the v0.8.123 seed, which made a process's first browse
/// measure boot-to-first-landing and a new folder's first browse measure the folder OPEN).
#[derive(Default)]
pub(crate) struct DetailPace {
    /// When the §43 browse last STEPPED — the start of the current frame's production window.
    stepped_at: Option<Instant>,
    /// The most recent full-res publish: (shot index, when it landed).
    last_land: Option<(usize, Instant)>,
    /// Did the advance BLOCK on `detail_ready` since the last step?
    held: bool,
    /// v0.8.127 (F3): the cap last WRITTEN to the log. `None` = this folder has said nothing yet.
    /// It lives here, beside the rest of the per-folder pace state, so `on_folder_swap` resets the
    /// log's "once per folder" promise in the same breath as the measurement it reports.
    logged_fps: Option<f32>,
    /// v0.8.127 (F3): has this folder's FIRST §43 hold been logged?
    logged_hold: bool,
}

impl DetailPace {
    /// A folder swap: no previous step, no previous landing, nothing held. Called beside the
    /// `detail_fps` zeroing so the rate and the clock it is measured against reset together.
    pub(crate) fn on_folder_swap(&mut self) {
        *self = Self::default();
    }

    /// The full-res drain published `idx` at `at`.
    pub(crate) fn note_landing(&mut self, idx: usize, at: Instant) {
        self.last_land = Some((idx, at));
    }

    /// A §43 advance refused to step because `detail_ready` said no — the lane is the constraint.
    pub(crate) fn note_hold(&mut self) {
        self.held = true;
    }

    pub(crate) fn was_held(&self) -> bool {
        self.held
    }

    /// The §43 browse is stepping onto `next` at `now`. Returns what this step is evidence of, or
    /// `None` for the first step after a swap (which only ARMS the clock — there is no window to
    /// measure yet, so nothing is folded).
    pub(crate) fn on_step(&mut self, next: usize, now: Instant) -> Option<DetailPaceSample> {
        let held = std::mem::replace(&mut self.held, false);
        let prev = self.stepped_at.replace(now)?;
        match self.last_land {
            // The shot we are stepping onto IS the most recent landing, and it landed inside this
            // window: its production interval is measurable.
            Some((i, t)) if i == next && t > prev => {
                Some(DetailPaceSample::Produced { secs: t.duration_since(prev).as_secs_f32(), held })
            }
            // It landed before this window opened (or a later shot has landed since) — the bank is
            // ahead of the browse.
            _ => Some(DetailPaceSample::BankAhead),
        }
    }

    /// v0.8.127 (F3) — THE §43 PACING LINE: what cap the browse is being held to, and the step
    /// interval that cap produces.
    ///
    /// The §43 freeze the owner hit was invisible from the outside: a zoomed always-sharp browse
    /// simply stopped moving, and nothing in the log said the pacer had computed a 1067 ms interval
    /// from a 0.937 fps measured cap. One number and its reciprocal, written where they are decided,
    /// turn that from a bisect into a read.
    ///
    /// It is a LIFECYCLE line, not a per-tick one, and the gate is here rather than at the two call
    /// sites so both can call it unconditionally: at most one line per folder for the first §43
    /// pacing decision, one for the first §43 HOLD (the moment the cap starts costing the user a
    /// frame), and one per >20% move of the cap after that. A steady browse is silent.
    ///
    /// FALSIFIER (L28): delete the `moved` term and a cap that slides from 10 fps to 1 fps mid-folder
    /// logs nothing after its first line; delete `logged_hold` and the first hold is silent whenever
    /// the cap has not moved (the freeze's own signature — a cap that is stuck IS unchanging); drop
    /// the `logged_fps` write and the change gate re-fires every tick.
    pub(crate) fn note_pace(&mut self, fps: f32, interval_ms: u64, at_hold: bool) {
        let first = self.logged_fps.is_none();
        let first_hold = at_hold && !self.logged_hold;
        let moved = self.logged_fps.is_some_and(|p| (fps - p).abs() > 0.2 * p.abs().max(1e-6));
        if !(first || first_hold || moved) {
            return;
        }
        self.logged_fps = Some(fps);
        if at_hold {
            self.logged_hold = true;
        }
        log_event(&format!("§43 pacing: cap {fps:.3} fps -> interval {interval_ms} ms"));
    }
}

/// v0.8.175 (U15) — THE WHEEL'S TWO LINES. The wheel advance logged NOTHING before this round,
/// which is precisely why the owner's stuck zoomed wheel had to be found by READING
/// `navigation::step_wheel_advance` rather than by reading his log: a clean log (70 ms decodes, fmiss 0,
/// worst_tick 19 ms) and a browse that would not move.
///
/// (1) THE ESCAPE HATCH FIRED: a notch that v0.8.174 would have eaten advanced on the proxy
/// instead, and its full-res is on the way. Per-event and deliberately so — the events are bounded
/// by the SOLE-pending notches (a live spin banks rather than escaping), each one is the exception
/// the owner's ruling carved out, and a RUN of them is the honest signal that a folder's full-res
/// prefetch is not keeping up with the browse.
pub(crate) fn wheel_escape_line(id: usize) -> String {
    format!("wheel: sharp-miss escape — advanced #{id} with proxy (detail in flight)")
}

/// v1.0 MERGE TAIL [A-R1] — **DOES A HELD NAV KEY OWN NAVIGATION ON THIS PLATFORM?**
///
/// The rule is the mac branch's v0.9.8 fix (a trackpad's resting-finger and momentum scroll fight a
/// held arrow over `current`), and BOTH parents scoped it to macOS — the branch by `#[cfg]` at the
/// call site, the trunk by not having it at all. The merge's first cut made the ladder row in
/// [`crate::navigation::wheel_step_decision`] unconditional and argued it was unreachable on Windows "by
/// input physics". **That argument was false.** `on_navigate_step` accumulates on any non-zero
/// scroll delta with no held-key term, `wheel-nav-dir` applies no notch quantisation, and a banked
/// notch stays banked for up to ~8 ticks — so a held arrow plus ONE mouse notch (or a precision
/// touchpad's continuous stream, standard on the laptop class v0.8.196 was built for) reaches the
/// row on Windows every time, and trunk applied that notch.
///
/// So the SCOPE comes back, and it comes back HERE rather than inside the decision: the decision fn
/// stays pure and platform-free, its table drives both values of `held`, and no `cfg!()` appears in
/// any expression. Two arms, one literal each — the `PLATFORM` table's own idiom. Windows is
/// byte-identical to trunk `c1ff8f8`: `held_dir != 0 && HELD_KEY_OWNS_NAV` is a compile-time
/// `false` there, so the row cannot be entered.
#[cfg(target_os = "macos")]
pub(crate) const HELD_KEY_OWNS_NAV: bool = true;
/// See the macOS arm. Off macOS this is `false` and the wheel keeps trunk's behaviour exactly: a
/// notch banked during a held arrow is APPLIED.
#[cfg(not(target_os = "macos"))]
pub(crate) const HELD_KEY_OWNS_NAV: bool = false;

/// v1.0 MERGE TAIL [A-R2] — **WHICH ROUTE DISCARDED THE NOTCH.** The cause is DATA now, carried out
/// of the decision by the value the decision returns, because the merge gave `DropExcess` a second
/// producer and the single hard-coded sentence below went on naming the first one (L30).
///
/// The always-sharp hold (§43) is deliberately absent: v0.8.175 made it structurally unable to
/// reach `DropExcess`, and that is the invariant this whole family exists to hold. If it ever comes
/// back it gets a variant here, and the compiler demands a sentence for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WheelDrop {
    /// A nav key is DOWN and owns `current` on this platform (see [`HELD_KEY_OWNS_NAV`]).
    Held,
    /// C7's opt-in "Scrub waits for loaded photos" bar refused, and the wheel then went quiet.
    WaitBar,
}

/// (2) A BANKED NOTCH WAS DISCARDED AND IT WAS NOT EXCESS — the line the v0.8.175 invariant says
/// should be unreachable. TWO routes reach it now (see [`WheelDrop`]) and the line NAMES the one
/// that fired, instead of asserting a cause the code did not test. §43 — the zoomed always-sharp
/// hold, the machine that ate the owner's notches — can still reach neither, so this line appearing
/// with the wait bar off and no key held is a real defect report.
pub(crate) fn wheel_notch_dropped_line(id: usize, why: WheelDrop) -> String {
    match why {
        WheelDrop::Held => format!(
            "wheel: notch dropped — #{id} was banked while a nav key is held, and on this platform \
             the held key owns navigation (said once per hold; the wheel resumes on release)"
        ),
        WheelDrop::WaitBar => format!(
            "wheel: notch dropped — #{id} had nothing to show and the wheel went quiet (the opt-in \
             wait-for-loaded-photos bar, not the zoomed always-sharp hold)"
        ),
    }
}

/// v1.0 MERGE TAIL [A-R2, the rate half] — **THE HELD ROUTE SPEAKS ONCE PER HOLD, NOT PER TICK.**
///
/// On the platform the rule targets, the gesture it targets refills the bank between ticks: a
/// MacBook trackpad's resting finger during a held arrow leaves `pending == 1` most ticks, so a
/// per-event line would write thousands of rows into the one log the tester is asked to send back.
/// The branch's upstream zeroing was silent and the trunk's own v0.8.196 discipline is a quieted
/// log, so the honest middle is: say it once, when the hold starts eating notches, and again only
/// after the key has come up.
static WHEEL_HOLD_SAID: AtomicBool = AtomicBool::new(false);

/// Re-arm the latch on release. Called once per tick from `step_wheel_advance` **above** its early
/// return, so a hold that ends while the bank happens to be empty still re-arms.
pub(crate) fn note_wheel_hold(held: bool) {
    if !held {
        WHEEL_HOLD_SAID.store(false, Ordering::Relaxed);
    }
}

/// True for the FIRST held-route drop of a gesture and false for every one after it.
pub(crate) fn wheel_hold_first_drop() -> bool {
    !WHEEL_HOLD_SAID.swap(true, Ordering::Relaxed)
}

/// v0.8.123 (I4) — §43's SUSTAINED-RATE EWMA FOLD, extracted so its acceptance window is testable.
///
/// v0.8.124 (R4, the v0.8.123 audit) — IT NO LONGER FOLDS THE INTER-LANDING GAP, BECAUSE THE PACER
/// OWNS THAT GAP. This EWMA feeds `effective_scrub_fps`, which THROTTLES the browse: while the cap
/// binds, the interval between two landings IS ≈1/ema by construction, so `0.25*inst + 0.75*ema`
/// with `inst <= ema` made the estimator monotone non-increasing for the whole of a paced browse —
/// it was reading its own output back. v0.8.122's 0.5 s window hid that by rejecting every HEIC
/// landing outright; I4 widened it to 3.0 s, which is what CLOSED the loop: a cap parked at ~1.1
/// fps could then only ever move down, and a folder that started on HEIC stayed throttled over its
/// JPEGs for the rest of the session.
///
/// So the sample is the PRODUCTION interval now, measured at the §43 advance itself
/// ([`DetailPace`]): how long the frame the browse stepped onto took to arrive, counted from the
/// previous §43 step — the moment the pipeline was first asked for it. That is pacer-independent in
/// the direction that matters: a JPEG landing reads ~80 ms and a 48 MP HEVC landing reads ~900 ms,
/// whatever the cap happens to say.
///
/// THE TWO DIRECTIONS, and why each one has to exist:
///   * DOWN — [`DetailPaceSample::Produced`] with `held`: the advance actually BLOCKED on
///     `detail_ready` waiting for this frame, so the decode was the binding constraint. That is
///     lane truth, and it is the only thing allowed to lower the cap.
///   * UP — the same variant WITHOUT `held` but faster than the current estimate (the frame beat
///     the pacer, so the lane is measurably quicker than we thought), and
///     [`DetailPaceSample::BankAhead`], where the frame was cached before the window even opened
///     and the cap probes up by [`DETAIL_FPS_PROBE_UP`] for the next blocked landing to pull back.
///
/// A NOT-HELD sample may never LOWER the ema — that is precisely the echo, and the user's own
/// browse speed is its commonest source: at the shipped "5" stop every frame is ready ~180 ms early
/// and its production window still reads 200 ms, which would drag a 50 fps lane down to 5.
///
/// The window ([`crate::navigation::DETAIL_FPS_MAX_GAP_S`]) is KEPT and now bounds the PRODUCTION
/// interval: a frame that took over 3.0 s to arrive was not two frames of one browse (a folder
/// open, a first drag-in, an idle dwell mid-hold). The 0.25/0.75 weighting and the 120 fps clamp
/// ([`DETAIL_FPS_CEIL`]) are v0.7.5's, unchanged.
///
/// FALSIFIER (L28): drop the `!held` guard and the ECHO row reddens (a slow user-paced browse
/// ratchets a fast lane down); make the `BankAhead` arm return `None` and the RECOVERY rows redden
/// (a HEIC-learned cap never climbs back over a JPEG stretch); narrow
/// [`crate::navigation::DETAIL_FPS_MAX_GAP_S`] back to 0.5 and the HEIC rows redden; drop the
/// `secs > 0.0` floor and the same-instant row reddens; change the 0.25/0.75 weights and the
/// smoothing row reddens.
#[inline]
pub(crate) fn detail_fps_fold(ema: f32, sample: DetailPaceSample) -> Option<f32> {
    match sample {
        DetailPaceSample::Produced { secs, held } => {
            if secs <= 0.0 || secs > crate::navigation::DETAIL_FPS_MAX_GAP_S {
                return None;
            }
            let inst = (1.0 / secs).min(DETAIL_FPS_CEIL);
            // v0.8.127 (F2) — AND A SEED MUST COME FROM A WINDOW SOMEBODY BLOCKED ON.
            //
            // The `!held` guard below protects an ESTABLISHED cap from the echo and says nothing
            // about the first sample, which is taken at FULL WEIGHT (`ema <= 0.0` => `inst`). So one
            // un-blocked window set the whole folder's cap — and the widest windows this pacer ever
            // sees are exactly the ones nobody waited through: a dwell on a photograph mid-hold, or a
            // step the C7 THUMB gate held while the full-res lane sat idle (that gate does not call
            // `note_hold`, deliberately — R6c — so its wait is invisible here and reads as the user
            // being slow). A 2 s dwell seeded 0.5 fps, `effective_scrub_fps` turned that into a
            // 2000 ms step interval, and the freeze fixed in the same version made it permanent.
            //
            // Unmeasured therefore stays unmeasured: the bench/10 fps fallback holds the browse until
            // a landing the browse genuinely WAITED for arrives, which is the only thing that was ever
            // lane truth. The cost of refusing a seed is one fallback-paced stretch; the cost of
            // taking a wrong one is the whole folder.
            if ema <= 0.0 && !held {
                return None;
            }
            if ema > 0.0 && inst < ema && !held {
                // The browse never waited for this frame, so a slower-than-cap window says nothing
                // about the lane — it is the pacer's (or the user's) interval echoing back.
                return None;
            }
            Some(if ema <= 0.0 { inst } else { 0.25 * inst + 0.75 * ema })
        }
        DetailPaceSample::BankAhead => {
            if ema <= 0.0 {
                return None; // nothing measured yet; a probe is not a seed
            }
            Some((ema * DETAIL_FPS_PROBE_UP).min(DETAIL_FPS_CEIL))
        }
    }
}

/// v0.8.115: the detail tier's two STANDING gates — the ones that are about the browse's MODE
/// rather than about timing or about what happens to be cached. A key-hold scrub on a CHEAP lane
/// means the fast tier owns the stage (unless §43 zoomed-always-sharp, which is PACED by this tier
/// and therefore IS the display path); a filmstrip drag means the same.
///
/// It is extracted because v0.8.115 needs a SECOND question answered from it — "is the detail tier
/// the display path for `c` at all?" ([`derive_c_fast_frame`]) — and that question is emphatically
/// NOT [`detail_c_dispatch`] `!= No`: the dispatch predicate also answers `No` for `det_busy` and
/// for "already here or on its way", both of which are true for most of the life of a browse step.
/// A suppression keyed on the dispatch answer would therefore switch itself off one tick after the
/// detail request went out and re-admit exactly the decode it exists to prevent. Two questions, one
/// gate, no hand-mirrored copy — the v0.8.114 rule.
///
/// v0.8.123 (I2, the owner's 07-28 arrow-hold report) — THE KEY-HOLD ARM IS LANE-AWARE NOW.
/// `scrubbing` was the ONE term that made an arrow-key hold and a wheel hold different browses, and
/// on a COSTLY lane the difference was the whole defect. A wheel hold sets no `scrubbing`, so it
/// reads as an ordinary browse: the gate is open, [`derive_c_fast_frame`] suppresses the displayed
/// shot's fast decode, thumbnails serve the hold and the settle shot gets the machine (the v0.8.118
/// R-2 flip, measured). A KEY hold set `scrubbing`, closed the gate, and therefore ran the exact
/// pathology that flip removed — one full unrationed HEVC decode per shot PASSED, each costing MORE
/// than the sharp frame it stands in for (the "no power-of-two stop covers a 2176 px ask from a
/// 6048x8064 master" line) and most of them landing after the user has already gone by.
///
/// So the key-hold arm now asks about the LANE as well: `costly_c` is the shot's LANE PRIOR
/// ([`FastCostView::costly_by_prior`]) — never the live measured class, exactly as
/// [`derive_c_fast_frame`]'s own `capped` term is, so no measurement can change which decodes are
/// dispatched and `FALCON_CLASSIC_POSTURE=1` reverts this with the rest of the posture.
///
/// WHAT DOES NOT MOVE. On a CHEAP lane (`costly_c` false — JPEG and everything else the cost view
/// calls cheap) this is byte-identical to v0.8.122: a cheap fast decode really is the display path
/// during a hold, lands inside it, and was never the problem. The filmstrip-drag arm is untouched.
/// v0.8.124 (R6): that byte-identity is a per-SHOT statement, not a per-FOLDER one — read the
/// mixed-folder limitation at the end of this block before quoting it for a whole browse.
/// §43's `zoom_sharp` term is untouched (that mode is PACED by the detail tier, so the tier is the
/// display path whatever the lane says) — what v0.8.123 changes about §43 lives in
/// [`crate::navigation::zoom_sharp_active`], which decides whether the mode is engaged at all.
///
/// THE RIPPLE, stated because this gate has three readers: [`detail_c_dispatch`] answers `AtSettle`
/// instead of `No` for a costly key-hold, which is the same answer it already gives a wheel hold.
/// [`fast_tier_is_display`] answers false, which is what switches the derive suppression ON. Those
/// three moving together is the point: they are one gate.
///
/// v0.8.124 (R7) — THE INVARIANT, RESTATED IN GAP TERMS. v0.8.123 wrote that "nothing is dispatched
/// DURING the hold (the tier's own settle gate)"; that is true only while `rapid_nav` is, and the
/// settle gate is a GAP test, so the honest invariant is: LANDINGS CLOSER THAN [`SETTLE_MS`] NEVER
/// DISPATCH. At the shipped "5" browse-speed stop a held key lands every 200 ms, `rapid_nav` is
/// FALSE on every landing, and [`detail_c_dispatch`] answers `Now` — by design. A shot the user is
/// holding on for ≥ SETTLE_MS is paced browsing and SHOULD sharpen, and it cannot stack: the detail
/// tier is single-flight (`det_busy` answers `No` for every landing while a master is in flight),
/// the neighbour burst is separately gated on `settled` (which a live hold restamps away), and the
/// interactive duck fires on `Now` exactly as it fires on `AtSettle`. The predicate is deliberately
/// NOT changed for this: `!rapid_nav` is simultaneously the tap-from-stillness arm (v0.3.34) and the
/// slow-hold arm, and after I2 removed `scrubbing` from the costly gate nothing is left to tell them
/// apart — deferring the slow hold would re-add 150 ms to every arrow TAP. The predicate table pins
/// BOTH costly arms now.
///
/// MEASUREMENT ATTRIBUTION, because the arm a table measured is part of the table. The 18/4 → 4/4
/// numbers quoted above came from `FALCON_AUTOSCRUB` — the only committed probe that sets
/// `scrubbing` true, and therefore the only one that can reach this arm at all (`FALCON_DEBUG_STEP`
/// sets it FALSE by design: it is the arrow-TAP path). It ran at the default 30 fps scrub speed, so
/// `rapid_nav` was true throughout and the table describes the RAPID arm only. The slow arm has no
/// measurement and needs none — one paced master decode per landing, serialised. TESTING.md §8f
/// carries the invocation so the table is re-measurable from the tree.
///
/// v0.8.124 (R6) — THE LIMITATION THIS GATE CARRIES, on the record until the prefetch-derive round.
/// `costly_c` is the DISPLAYED shot's lane and nothing else, while the prefetch frontier leads `c`
/// by a window. In a MIXED folder that has two bounded consequences, neither of them a regression:
///   * On a CHEAP displayed shot mid-hold the gate is TRUE, so [`detail_c_dispatch`] answers `No`,
///     `detail_imminent` drops out of `interactive_busy`, and [`costly_prefetch_budget`] returns
///     `cap - inflight_costly` instead of 0 — costly NEIGHBOURS can be admitted speculatively. Not
///     "one shot's worth": every cheap tick tops the pool back up TO `cap`, so it is a capful
///     sustained across the cheap stretch of the hold. It cannot COMPOUND — `costly_prefetch_cap`
///     is `(workers/4).clamp(2,6)` (4 on an 18-worker box), the budget is `cap - inflight` so the
///     aggregate can never exceed `cap`, and a cheap `c` adds no exempt costly admission of its own.
///   * Crossing INTO a costly stretch, the batch already dispatched is uncancellable and rides one
///     step past the boundary onto the settle shot's own detail decode — the STANDING CAVEAT's
///     measured 2400-3100 ms vs 610-790 ms class, bounded by that one batch.
///     So the mixed folder is strictly no worse than v0.8.122 (which held the budget open for the whole
///     key-hold on EVERY lane) and strictly worse than the homogeneous-folder headline. Making the gate
///     ask about the WINDOW's lanes rather than only `c`'s is a structural change and belongs to the
///     coming prefetch-derive round; this round states the bound rather than guessing at it.
#[inline]
pub(crate) fn detail_tier_gated(
    scrubbing: bool,
    zoom_sharp: bool,
    film_dragging: bool,
    costly_c: bool,
) -> bool {
    (scrubbing && !zoom_sharp && !costly_c) || film_dragging
}

/// v0.8.116 (R2, owner default): is the FAST tier the display path right now — the question the derive
/// suppression actually needs?
///
/// [`detail_tier_gated`] answers it for the two STANDING modes (a key-hold scrub, a filmstrip drag).
/// A WHEEL-hold is the third, and it was missing: wheel navigation never sets `scrubbing`, so a wheel
/// browse read as an ordinary one — yet the detail tier treats it exactly like a hold. Its own
/// [`detail_c_dispatch`] answers `AtSettle` for a rapid nav, i.e. "not now, at the settle", so during
/// the hold there is no master to derive from and the fast frame IS what the user sees. Suppressing the
/// fast decode there left a wheel browse serving thumb stand-ins while the identical browse driven from
/// the arrow keys served frames — one gesture, two behaviours.
///
/// It is a SEPARATE function rather than a fourth term inside [`detail_tier_gated`] for one hard
/// reason: that gate is also `detail_c_dispatch`'s first clause, and folding a rapid nav into it would
/// collapse the tier's `AtSettle` answer into `No` — the exact change that row's own falsifier calls
/// out ("collapse `AtSettle` into `No` and the RAPID row fails"), because the interactive duck fires on
/// `AtSettle` and would stop ducking through the browse it was built for. Two questions, one shared
/// root, no hand-mirrored copy.
///
/// v0.8.118 — THE R-2 FLIP (owner default, and the measurement that drove it). The WHEEL-HOLD ARM
/// IS RETIRED: this answers the v0.8.115 shape again — exactly [`detail_tier_gated`] — so during a
/// rapid hold the fast tier is NOT the display path and the derive suppression stays ON.
///
/// WHY, in numbers. F11 asked for the measurement nothing in v0.8.116 had run, and it was run: a
/// 30-landing 80 ms wheel browse of the 100-file 48 MP HEIC flood (spacing under [`crate::SETTLE_MS`],
/// so `rapid` is true throughout) held a COSTLY peak of 17-18 against a cap of 4 and an inflight peak
/// of 18 — against 4/4 and 4 on the same browse paced at 600 ms — and its settle shot's full-res paid
/// 5.5-6.8 s where the paced browse pays 0.9 s. The mechanism is this arm: with it in, the DISPLAYED
/// shot is EXEMPT at admission on every landing, so a 12.8 shots/s browse dispatches one
/// uncancellable multi-second HEVC decode PER SHOT PASSED. The marking machinery bounds that (all of
/// them are counted, so the speculative budget is 0 throughout) but it cannot cancel them, so the
/// settle shot's own detail decode shared an 18-worker pool with ~17 dead-weight decodes. What the
/// arm bought for that was mostly a warm cache for a step BACK rather than frames during the hold:
/// at ~0.6-2.4 s each, most of those decodes land after the user has already passed the shot.
///
/// So the posture is v0.8.115's: during a rapid hold thumbnails serve, nothing is dispatched for a
/// shot the user is passing, and the settle shot gets the machine.
///
/// WHAT IS KEPT, deliberately: the F5 settle clause and its stale-bit fix stay wired exactly as
/// v0.8.117 built them, and the arm is GATED OFF rather than deleted. R-2 was a vetoable owner
/// default and this is the evidence that vetoed it — not a finding that the mechanism was wrong —
/// so a re-flip is one token, and both sides of it are pinned in the test module.
///
/// v0.8.117 (F5) — THE SETTLE CLAUSE, which v0.8.116 left off. `rapid_nav` is a LATCHED bit: it is
/// written only on a LANDING (`if c != pc` in `step_prefetch_detail`), so on its own it never decays.
/// Without a settle term this answered "the fast tier is the display path" for the whole DWELL after a
/// wheel browse ended — i.e. at the exact moment the detail tier had taken over — which switched the
/// v0.8.115 derive suppression OFF and made the displayed shot pay BOTH a full costly fast decode and
/// its detail decode: the double 48 MP HEVC decode this epic exists to remove, on the shot the user is
/// waiting on. It also re-opened the asymmetry R2 was written to close (an arrow-HOLD settle clears
/// `scrubbing` and got the derive; a WHEEL settle did not).
///
/// `settled` is [`detail_c_dispatch`]'s own EXPRESSION and CONSTANT, verbatim — but NOT its input,
/// and v0.8.117's "the two answers cannot disagree" overstated that (v0.8.118, V3). The two are fed
/// from different CLOCK EPOCHS off one monotonic `now` and one `Instant` type, so there is no clock
/// drift, but there is a different zero: this one is given `now − det_last_nav.1` (the recorded
/// LANDING), while `detail_c_dispatch` is given `now − last_motion` (the last INPUT) at both of its
/// call sites. Input that restamps motion without changing `c` is the clean case — motion fresh, nav
/// old. A landing implies a stamped motion, so `elapsed_nav <= elapsed_motion` and the disagreement
/// window is ONE TICK wide; and it lands on the SAFE side, because [`derive_c_fast_frame`] also
/// requires [`det_frame_coming`], so a prematurely "settled" answer cannot over-suppress. The
/// agreement row in the test module feeds ONE ms to both, so it pins the shared expression, not the
/// call sites.
///
/// THE STALE-READ HALF, closed by the same clause: the tick reads `det_last_nav` BEFORE
/// `step_prefetch_detail` updates it, so the bit it sees belongs to the PREVIOUS landing. Pass the
/// elapsed time measured from that SAME recorded landing (`now − det_last_nav.1`, which is what the
/// call site does) and a stale `true` is self-correcting: a tap from stillness has a large gap since
/// the last recorded landing, so `settled` is true and the latched bit cannot speak for it. Inside a
/// genuine hold the landings are < SETTLE_MS apart and the answer stays true, which is the point.
#[inline]
pub(crate) fn fast_tier_is_display(
    scrubbing: bool,
    zoom_sharp: bool,
    film_dragging: bool,
    costly_c: bool, // v0.8.123 (I2): the shared gate's lane term — see `detail_tier_gated`
    rapid_nav: bool,
    elapsed_since_nav_ms: u64,
) -> bool {
    // v0.8.118 (THE R-2 FLIP, owner default — see the doc above for the numbers): the wheel-hold arm
    // is OFF. Everything it needs stays wired — the latched bit, the landing epoch, the shared settle
    // boundary — so restoring R-2 is this one token, and the test module pins BOTH sides of it.
    const R2_RAPID_HOLD_IS_DISPLAY: bool = false;
    // v0.8.117 (F5): `detail_c_dispatch`'s clause, verbatim (epochs differ — the doc's V3 note).
    let settled = zoom_sharp || elapsed_since_nav_ms >= SETTLE_MS;
    // zoom_sharp keeps its meaning from the shared root: in the §43 zoomed-always-sharp mode the DETAIL
    // tier is the display path and is PACED by the browse, rapid nav or not.
    detail_tier_gated(scrubbing, zoom_sharp, film_dragging, costly_c)
        || (R2_RAPID_HOLD_IS_DISPLAY && rapid_nav && !zoom_sharp && !settled)
}

/// v0.8.116 (R1): will the detail tier produce a master for `c` that a fast frame can be DERIVED from?
///
/// The v0.8.115 suppression deliberately carried no term about the detail tier's own state, on the
/// grounds that every such term is TIMING and would re-admit the decode one tick after the request went
/// out. That is true of `det_busy` and of the settle clock. It is NOT true of "the master is already
/// here": a cached master is not a phase of a request, it is the end of one — the tier will never decode
/// that shot again, so no derive can ever fire for it and the suppression became permanent. Reachable in
/// one step: browse back onto a shot whose master is still cached while its fast frame has been evicted.
/// Its fast frame then never materialises, the scrub cache keeps a hole, and the frosted backdrop (which
/// composites the FAST tier's mip) holds the PREVIOUS shot's blur open-endedly behind every glass panel.
///
/// The two in-flight terms are what keep this from being the timing term the round refused. From the
/// request to the cache insert the id is covered continuously — `det_sent` (decoded-or-queued), then
/// `uploading` (staging on U1), then `cache` — so the answer stays TRUE across the whole of a browse
/// step and flips exactly once, when the tier is genuinely finished with the shot. By then the derived
/// frame is in the fast pipeline, where the prefetch's own buffered/uploading exclusions cover it.
#[inline]
pub(crate) fn det_frame_coming(det_cached_c: bool, det_sent_c: bool, det_uploading_c: bool) -> bool {
    !det_cached_c || det_sent_c || det_uploading_c
}

/// v0.8.115 (DERIVE-DON'T-DECODE): may the displayed shot's fast-tier DECODE be suppressed, and its
/// fast frame DERIVED from the detail frame when that lands instead?
///
/// THE MEASUREMENT THIS ANSWERS. With the v0.8.114 cap and duck provably holding (budget 0 through a
/// whole browse), arrow-stepping a 48 MP HEIC folder still ran p50 1338 ms with a tail to 3.4 s, and
/// the remaining contention was the EXEMPT ADMISSION itself: one costly fast decode per shot passed,
/// each ~2.4 s, ~4 accumulating at 1.7 steps/s. On this lane that decode is not a cheap proxy — the
/// log says why: "heic S2: no power-of-two stop covers a 2176 px ask from a 6048x8064 master — full
/// decode + Lanczos". It is the SAME full decode the detail tier is running beside it, plus a
/// reduction. It costs MORE than the sharp frame it stands in for and usually lands after the user
/// has stepped past the shot. So it is not rationed harder; it is not dispatched at all, and the
/// reduction is taken from the detail frame's own pixels when they land.
///
/// THE THREE TERMS:
///   * `capped` — the shot's LANE PRIOR says costly ([`FastCostView::costly_by_prior`]), never the
///     live measured class. JPEG and every other cheap lane is byte-identical to v0.8.114: a cheap
///     fast decode is genuinely cheaper than a reduction of a 48 MP buffer, and nothing about that
///     lane was ever the problem. This term is also what makes `FALCON_CLASSIC_POSTURE=1` revert
///     the whole thing for free — the classic view answers "cheap" for every format.
///   * `tier_gated` — [`detail_tier_gated`]. During a key-hold SCRUB or a filmstrip DRAG the detail
///     tier does not run and the fast frame IS the display, so the ask continues exactly as today.
///     This is what keeps scrubbing and film-dragging from being starved, and it is also the
///     self-healing path: any shot whose derive did not happen gets a normal decode the moment the
///     user scrubs over it.
///     v0.8.124 (R7/N33) — THE LANE SPLIT I2 INTRODUCED, which this bullet predates. Both
///     properties above hold on a CHEAP lane only. On a COSTLY lane
///     `detail_tier_gated(scrubbing = true, …, costly_c = true)` is now FALSE, so a key-hold takes
///     the WHEEL's posture: the fast decode IS suppressed, thumbnails carry the hold, and scrubbing
///     over a shot no longer forces a normal decode. The self-healing path there is the settle
///     dispatch (`AtSettle` → `Now`) plus [`det_frame_coming`] — not the scrub. Do not reason from
///     "a scrub repairs a missing fast frame" on a HEIC lane.
///   * `det_failed_c` — the detail tier has latched a failure for this shot, so no frame is coming
///     and there will be nothing to derive from. Without this term a shot whose full-res decode
///     fails would lose BOTH tiers and show a thumb stand-in for ever.
///   * `det_frame_coming` — v0.8.116 (R1), [`det_frame_coming`]. The tier must actually be going to
///     produce a master. A shot whose master is ALREADY CACHED will never be decoded again, so no
///     derive can fire for it and the suppression would be permanent — the fast frame never
///     materialises and the frosted backdrop keeps the previous shot's blur. See that function for
///     why it is not the timing term the note below refuses.
///
/// Deliberately NOT a term: `det_busy`, `det_sent`, the upload hop, or whether the detail frame is
/// already cached. Those are all TIMING, and the suppression has to hold across the whole of a
/// browse step or it re-admits the decode it just refused (see [`detail_tier_gated`]'s note). A
/// shot whose detail frame is already cached needs no fast decode either: the fitted stage view
/// presents the DETAIL frame whenever one exists and the user is not scrubbing (`step_display`'s
/// `want_full`), so suppressing here costs the user nothing on screen — what it costs is the scrub
/// cache's copy, and that is precisely what the derive puts back.
#[inline]
pub(crate) fn derive_c_fast_frame(
    capped: bool,
    tier_gated: bool,
    det_failed_c: bool,
    det_frame_coming: bool,
) -> bool {
    capped && !tier_gated && !det_failed_c && det_frame_coming
}

/// v0.8.116 (R5): does the tick ASK the detail worker to derive `c`'s fast frame on this landing?
///
/// [`derive_c_fast_frame`] answers "should the fast DECODE be suppressed", and it is deliberately
/// blind to what is already cached — the suppression has to hold across a whole browse step. The ASK
/// is a different question with a different cost: it makes the detail worker take a ~52 ms copy of a
/// 48 MP master before it can send the sharp frame, on the critical path of the frame the user is
/// waiting on. Paying that to produce a scrub frame the fast tier already HAS is pure loss.
///
/// `c_fast_serves` is the fast prefetch's own answer about `c`, PUBLISHED BY THE PREFETCH ITSELF
/// (`step_prefetch_fast`'s `c_serves` out-cell) rather than recomputed here. A bucket-stale entry or a
/// rotation the frame was not baked for does NOT count as served: those are exactly the entries the
/// prefetch still wants replaced.
///
/// v0.8.117 (F12/F13) — WHY IT IS PUBLISHED AND NOT RE-DERIVED. v0.8.116 called
/// [`crate::render_prefetch::fast_want_class`] a second time over `fast.cache`, which is only ONE of the four
/// things that make a frame not-needed. The want list also excludes `buffered` (decoded, sitting in
/// the drain buffer) and `uploading` (in flight on U1), and the RAM-L2 arm uploads `c` FromRam on the
/// SAME tick without touching the pool at all — and `ram_l2` defaults ON, so that is the SHIPPING
/// path. In all three the frame is in hand or seconds away, yet the old reader said "not served", the
/// ask went out, and the detail worker paid the ~52 ms master copy plus the ~160 ms reduction to
/// produce a frame the drain then discarded as redundant — precisely the "step BACK across a warm
/// cache" case this predicate's own falsifier names. One producer, one boolean, no second copy.
///
/// Suppression is unaffected: a shot whose fast frame serves is not in the want list either, so there
/// is nothing to suppress and the two answers cannot disagree about anything visible.
#[inline]
pub(crate) fn derive_ask(derive_c: bool, c_fast_serves: bool) -> bool {
    derive_c && !c_fast_serves
}

pub(crate) fn detail_c_dispatch(
    scrubbing: bool,
    zoom_sharp: bool,
    film_dragging: bool,
    costly_c: bool, // v0.8.123 (I2): the shared gate's lane term — see `detail_tier_gated`
    det_busy: bool,
    rapid_nav: bool,
    elapsed_since_nav_ms: u64,
    absent: bool,
) -> DetailCDispatch {
    // The tier's own three hard gates (`render_prefetch::step_prefetch_detail`): a key-hold scrub (unless
    // §43 zoomed-always-sharp, which is PACED by this tier), a filmstrip drag, or the single detail
    // worker already busy. Plus: nothing to ask for. v0.8.115: the first two come from the shared
    // `detail_tier_gated`, which the derive suppression also reads.
    if detail_tier_gated(scrubbing, zoom_sharp, film_dragging, costly_c) || det_busy || !absent {
        return DetailCDispatch::No;
    }
    // `settled` mirrors the tier exactly: zoom-sharp bypasses the settle, everything else waits out
    // SETTLE_MS of stillness. A tap FROM stillness (`!rapid_nav`) fires immediately — v0.3.34.
    let settled = zoom_sharp || elapsed_since_nav_ms >= SETTLE_MS;
    if !rapid_nav || settled {
        DetailCDispatch::Now
    } else {
        DetailCDispatch::AtSettle
    }
}

/// v0.8.182 (2026-08-13 owner report) — **MAY THE DETAIL TIER DEEPEN ITS WINDOW TO THE BUDGET'S
/// CAPACITY?** E3's idle-deepen arm, extracted from the tick closure so its terms are a table one
/// row of assertions can walk rather than a four-line `&&` nobody can call.
///
/// **THE TERM THIS ROUND ADDS IS `compare`, AND IT IS THE HEAD OF THE OWNER'S CHURN.** `zoomed` is
/// computed as `!compare && zoom > 1.001` — compare has always been excluded from it, deliberately,
/// because the ROI/hi-res path it gates is single-view only. But idle-deepen gates on `!zoomed`, so
/// the exclusion INVERTED here: in compare the arm read "not zoomed" as true and 700 ms of stillness
/// widened the window to the budget's full capacity (`det_ahead = 16, det_behind = 2` on the owner's
/// 3908 MB budget). Compare then adds three pins of its own — `cmp_a`, `cmp_b` and the `(b+1)`
/// lookahead — which [`crate::render_prefetch::zoomed_detail_ahead`]'s `-3` reserve does not count, so the want
/// list ran ~22 entries against a 19-frame count cap. One frame of deficit is a
/// decode → evict-a-still-wanted-frame → re-ask livelock, and the owner's field log caught it
/// running: the same twelve ids, ~9 publishes/s, ~1.6 GB/s of staging, for the 24 s until he quit.
///
/// **AND THE BANK WAS WORTH NOTHING THERE ANYWAY.** A deep speculative neighbourhood pays for itself
/// when the user is stepping through a burst; in compare the browse advances the UNPINNED half by
/// ±1 against two shots held side by side. Widening that window buys a bank nobody walks.
///
/// The other four terms are byte-for-byte the shipped expression — no motion (`scrubbing`, a
/// filmstrip drag), not zoomed (that mode has its own always-widened window), and
/// [`crate::IDLE_DEEPEN_MS`] of stillness, which the caller computes off `last_motion` exactly as it
/// did before.
///
/// **v0.8.195 (EFFICIENCY MODE, consumer 1) — THE SIXTH TERM.** The efficiency posture withholds
/// the WIDENED window; the ordinary `(DETAIL_AHEAD, DETAIL_BEHIND)` = (3, 1) window is untouched, so
/// this is a cut to SPECULATION and to nothing else. It is the highest-value single edit in the
/// whole lever inventory: idle-deepen is the app's largest unconditioned speculative-work source,
/// and it fires exactly when the user has stopped — i.e. when a battery has the least to gain from
/// decoding photographs nobody has asked for.
///
/// **NOTHING ALREADY BANKED IS TORN DOWN**, and that is a property of the call site rather than a
/// promise made here: `det_cache_cap` is sized off the budget CAPACITY, not off this window
/// (`main.rs`), so narrowing the window evicts nothing. Engaging the posture therefore costs zero
/// work; disengaging it simply lets the next tick widen again. That is L43 with no machinery at all.
///
/// FALSIFIER (L28, RED-FIRST — RUN): drop the `!compare` term and
/// `compare_never_deepens_the_detail_window` reddens on its first compare row. Drop the
/// `!efficiency` term and `the_efficiency_posture_withholds_the_idle_deepened_window` reddens on
/// its first row.
///
/// **2026-10-25 (graphics-memory sharing, round 1) — THE SEVENTH TERM.** While the background release
/// holds (`background_memory`), the widened window would refill exactly what the release is giving
/// back. The caller also restarts the stillness interval when the user comes back, so the fill waits
/// its usual pause after a return. FALSIFIER: drop `!background` and
/// `the_background_release_withholds_the_idle_deepened_window` reddens.
#[inline]
#[must_use]
pub(crate) fn idle_deepen_allowed(
    zoomed: bool,
    compare: bool,
    scrubbing: bool,
    film_dragging: bool,
    still_long_enough: bool,
    efficiency: bool,
    background: bool,
) -> bool {
    !background && !efficiency && !compare && !zoomed && !scrubbing && !film_dragging && still_long_enough
}

/// v0.8.182 (2026-08-13 owner report) — **HOW MANY FULL-RES FRAMES THE WANT LIST MAY NAME.**
///
/// The number of frames the tier can actually RETIRE: the byte budget's frame count, minus one for
/// est-drift slack, never above the count cap. **The wanted list must never exceed this: one frame
/// of deficit is a decode → evict-a-wanted-frame → re-ask livelock**, because the publish drain's
/// LRU protects only the displayed set and the asker's `find` re-asks whatever it evicted on the
/// very next tick. That is byte-for-byte the fast tier's v0.3.56 ping-pong — "insert/evict/re-decode
/// PING-PONG that never converged" — and the 2026-08-13 owner log is the detail tier's edition of it,
/// which is the whole reason this number exists as a function instead of as a hope.
///
/// **WHAT THE `-1` ACTUALLY BUYS, because "slack" undersells it.** `c` leaves the want list the
/// moment it is cached ([`detail_c_dispatch`] answers `No` on a present frame) while staying
/// resident and LRU-protected, so the tier's true residency is `wanted ∪ {c}` — cap + 1, which is
/// exactly the frame count. The subtraction is that identity, not a fudge factor. (The cap counts
/// ENTRIES, and the list can hold the same id twice — `c` and half A are one photograph in the
/// ordinary compare state, each with its own push — so the distinct set is `≤ cap` always and the
/// vacated duplicate is what lets one more neighbour in once `c` caches.)
///
/// **THE FLOOR IS THE ON-SCREEN SET, and it is deliberately not the count cap's floor.** One frame
/// in single view, three in compare (`c` plus both halves). A budget too small to hold the screen is
/// already in trouble and the LRU's own `protected` list is what keeps the picture alive there; this
/// cap must never be the thing that stops the tier asking for a photograph the user is looking at.
///
/// **WHERE IT BINDS.** On the owner's box, single-view zoomed: budget/est_frame ≈ 22 frames, −1 = 21,
/// min 19 = **19** against a want list of exactly 19 — inert, which is the point (it must not change
/// behaviour where the app was healthy). It binds on the compare arm this round narrows, and on
/// floor-budget / post-OOM boxes, where an 8-frame budget caps at 7 and the `(b+1)` + behind tail is
/// SHED instead of thrashed.
///
/// FALSIFIER (L28): return the frame count without the `saturating_sub(1)` and a budget whose last
/// frame is the one being decoded evicts a wanted one on arrival; drop the `.min(det_cache_cap)` and
/// the COUNT cap becomes the deficit instead of the byte cap.
#[inline]
#[must_use]
pub(crate) fn detail_wanted_cap(
    detail_budget: u64,
    est_frame: u64,
    det_cache_cap: usize,
    compare: bool,
) -> usize {
    ((detail_budget / est_frame.max(1)) as usize)
        .saturating_sub(1)
        .min(det_cache_cap)
        .max(if compare { 3 } else { 1 }) // the on-screen set survives any floor
}


// ══════════════════════════════════════════════════════════════════════════════════════════════
// v0.8.183 — THE CONVERGENCE WAVE (AUDIT_2026-08-13 §5, items W1–W11)
//
// The class, stated once: a component keeps re-issuing work because the system's own response to
// that work re-creates the condition that issues it. Every helper below is the one number, or the
// one predicate, that a non-converging arm was missing — extracted so the ARGUMENT is a row rather
// than a paragraph, in the shape v0.8.182 used for `detail_wanted_cap`.
// ══════════════════════════════════════════════════════════════════════════════════════════════

/// v0.8.183 (W1) — **THE FAST WINDOW, SIZED BY WHAT THE CACHE CAN RETIRE.**
///
/// The window this returns is `pa + pb + 1` indices (`lo..=hi` around `c`), and the cache it must
/// live inside holds `byte_cap` frames — the budget divided by the LARGEST cached frame, which is
/// the worst-case sizing the eviction's own comment says the tier depends on. Those two numbers
/// disagreed for the whole of this project's life:
///
/// ```text
/// let cap = byte_cap.min(FAST_CACHE_MAX).saturating_sub(8).max(12);   // ← v0.3.12
/// ```
///
/// The `saturating_sub(8)` IS the capacity clamp, eight frames of slack so "every requested frame
/// fits, so the window converges and idles". **`.max(12)` then throws it away whenever
/// `byte_cap ≤ 20`**: the window asks for 13 indices against a cache that holds 5, the drain's
/// window-aware LRU scores all 13 `outside = 0` and evicts a still-wanted one on every insert, and
/// `fast_want_class` re-wants it on the next tick. That is byte-for-byte the v0.3.56 ping-pong the
/// eviction above it was written to cure ("idle pool pinned at 20–60 dec/s forever; at 39 MB frames
/// the destroy firehose behind the idle VRAM OOMs") — re-entered through a floor constant OLDER
/// than the cure.
///
/// **WHO IS IN IT.** `budgets_for_vram` subtracts a flat ≥1 GB VRAM reserve and takes 35 %, so an
/// integrated GPU (which reports `max(dedicated, shared/4)`) lands at `fast ≈ 266 MB` — with a 4K
/// panel's 44.7 MB supersampled frames that is `byte_cap = 5` **at boot, with no error state at
/// all**. Every other card reaches it through the automatic post-OOM halving (`fast_budget /= 2`),
/// and that arm is self-amplifying: the churn IS a texture create/destroy firehose, so it feeds the
/// OOM that halves the budget that widens the deficit, down to `FAST_BUDGET_MIN` — the point of
/// MAXIMUM deficit.
///
/// **THE FIX IS A FLOOR THAT CANNOT EXCEED THE CAPACITY.** The comfort floor stays (12 frames of
/// runway on any box that can afford them); it is then clamped under `byte_cap − 1`, so the window
/// is at worst exactly the cache and at best has the old eight frames of slack. On a healthy box —
/// `byte_cap ≥ 21` — the `.min` never binds and this function is byte-identical to the shipped
/// expression, which is the inertness the wave requires.
///
/// **AND THE `Ord::clamp` TRAP, WHICH IS WHY THE FLOOR COULD NOT SIMPLY BE DELETED.** The split
/// below is `a0.clamp(MIN_SIDE, cap - MIN_SIDE)`, and `Ord::clamp` PANICS when `min > max` — i.e.
/// for any `cap < 2·MIN_SIDE`. `.max(12)` was the only thing guaranteeing that precondition, so a
/// naive removal turns a churn into a crash. Both skeptics flagged it independently. The small-cap
/// arm below collapses the split explicitly instead: it hands the ahead side its share of whatever
/// there is and gives the remainder to behind, which is what the clamp was approximating anyway.
///
/// FALSIFIER (L28): drop the `.min(byte_cap - 1)` and the 266 MB iGPU row asks 13 against 5; drop
/// the small-cap arm and the `cap ∈ {0..5}` rows panic inside `Ord::clamp`; move the `.max(12)` and
/// the owner's healthy row stops being byte-identical.
#[must_use]
pub(crate) fn fast_window_split(
    byte_cap: usize,
    cache_max: usize,
    split_ahead: f32,
    max_side: usize,
) -> (usize, usize) {
    /// A little runway both ways, so the split cannot starve one side to nothing.
    const MIN_SIDE: usize = 3;
    // The comfort floor, then the capacity ceiling: `byte_cap - 1` indices of window leave the
    // budget's last frame free, so an arrival never has to evict something the window still wants.
    let cap = byte_cap
        .min(cache_max)
        .saturating_sub(8)
        .max(12)
        .min(byte_cap.saturating_sub(1));
    let a0 = ((cap as f32 * split_ahead).round() as usize).min(cap);
    let a0 = if cap < MIN_SIDE * 2 {
        a0 // the clamp's own precondition fails here — collapse it rather than panic
    } else {
        a0.clamp(MIN_SIDE, cap - MIN_SIDE)
    };
    let pa = a0.min(max_side);
    (pa, (cap - pa).min(max_side))
}

/// v0.8.183 (W2) — **IS THIS FULL-RES LANDING PRODUCTION EVIDENCE?**
///
/// `detail_fps` is the app's estimate of how fast this folder's full-res tier can PRODUCE frames,
/// and it is not an observation — it IS the §43 browse clock (`effective_scrub_fps`). So the only
/// samples allowed into it are ones that measure a decode.
///
/// v0.8.172 (G11) established the rule for the RAM serve: a `DetailFromRam` publish paid no decode,
/// so folding it in would teach the estimator that a saturated video engine had become fast. This
/// adds the second way a landing can fail to be a measurement, and it is the v0.8.124 R4 lesson one
/// hop over: **the landing was withheld by the publish gate**. Under `PublishGate::Pace` a
/// non-exempt full-res publish is held while `since_last_publish < SETTINGS_PUBLISH_PACE_MS`
/// (250 ms) — a hard 4-publishes/second ceiling on the very tier §43 displays from. The blocked
/// advance calls `note_hold()`, so the sample carries `held: true`, which is the ONE class
/// `detail_fps_fold` accepts as permission to LOWER the cap; and a pace-delayed window is `held` **by
/// construction**, so v0.8.127's seed guard (`ema <= 0 && !held ⇒ None`) cannot see it either. The
/// folder's first §43 hold could therefore seed the whole folder's cap at the PACER's own period,
/// ≈3.4 fps, and every later paced landing re-banked it. R4 stopped the estimator reading its own
/// output back; it did not stop it reading a different controller's throttle back.
///
/// **`last_land` SEMANTICS ARE G11/H12's, EXACTLY.** The skip is not "this landing is not recorded",
/// it is "this landing is not a PRODUCTION measurement" — `note_landing` is not called at all, so
/// `last_land` keeps the previous decoded landing and the next §43 step reads `BankAhead` and probes
/// the cap gently UP. That is the true reading of a browse whose frames are arriving on a timer
/// rather than on a decoder.
///
/// FALSIFIER (L28): return `!from_ram` (the shipped rule) and the paced-landing row reddens — the
/// EWMA banks the 250 ms gate as the lane's speed; return `false` for a free decoded landing and
/// the lane can never be learned at all.
#[inline]
#[must_use]
pub(crate) fn landing_is_production_evidence(from_ram: bool, paced: bool) -> bool {
    !from_ram && !paced
}

/// v0.8.183 (W3a) — **THE OOM LADDER'S SIZE RUNG, IN BOTH HI-RES CONFIGURATIONS.**
///
/// Returns the per-frame decode bound this OOM lap should install, or `None` when the lap has no
/// size rung to spend (super-sampling was this lap's rung, or the bound is already at the base).
///
/// **THE ARM THAT WAS MISSING.** `step_vram_recovery`'s shrink vector is {fast budget, detail
/// budget, ROI super-sampling, ROI max} — every one of them a bound on a CACHE or a TILE. The
/// quantity that actually refused to allocate is a SINGLE FRAME's staging (`create_texture_cm`
/// stages two textures, so the peak is 2× the frame). The only number that bounds that is
/// `detail_dim_atomic`, and it was written only inside a gate that ends `&& app.get_roi_hi_res()`.
/// With Adaptive Hi-Res OFF — a shipped, persisted, opt-out toggle — `detail_dim_atomic` is the
/// user's manual Resolution limit (default **16384**, i.e. a 715 MB frame, 1.43 GB with the CM
/// pass), the gate is false forever, and the ladder has no rung that can make the frame fit:
/// halve → clear → re-decode the same oversized frame → OOM, for as long as the user stays there.
/// `DETAIL_BUDGET_MIN`'s own comment says it is "~one full-res frame", so the budget floor cannot
/// rescue it.
///
/// **THE RULE, STATED ONCE:** every OOM lap must lower at least one number that bounds a single
/// frame, or the ladder has no rung left. So the gate reads the LIVE per-frame bound — the adaptive
/// cap when Hi-Res owns it, the manual limit when the user does — and the caller lowers whichever
/// one it is. The toggle governs the ADAPTIVE path; it was never a licence for the emergency path to
/// have no answer, and an OOM loop is dishonest to that setting in a way the override is not.
///
/// **SESSION-SCOPED BY CONSTRUCTION.** `detail_dim_atomic` is memory; the user's `res_limit` in
/// settings.json is untouched, so a restart restores it, and moving the Resolution limit control
/// re-asserts it immediately. The caller logs a line that names both the override and the setting it
/// overrides — this is the one mover of that atomic a reader cannot predict.
///
/// FALSIFIER (L28): restore the `&& hi_res` term and the Hi-Res-OFF row answers `None` — the lap
/// that OOM'd changes nothing about the frame that OOM'd; drop the `!was_super_sampling` term and
/// the first OOM on a high-tier card spends two rungs at once.
#[inline]
#[must_use]
pub(crate) fn oom_frame_cap_rung(
    hi_res: bool,
    was_super_sampling: bool,
    adaptive_cap: u32,
    manual_dim: u32,
    roi_base: u32,
) -> Option<u32> {
    let live = if hi_res { adaptive_cap } else { manual_dim };
    (!was_super_sampling && live > roi_base).then_some(roi_base)
}

/// v0.8.183 (W3b) — **THE VRAM RESTORE'S FAILURE MEMORY** (the `l2.rs` two-band pattern).
///
/// The upward recovery has exactly ONE degrade step (halve) and exactly ONE restore target, and
/// nothing remembered that the target had just OOM'd — so on a card whose target tier genuinely does
/// not fit (a busy 8 GB card with another GPU app resident, a driver that reports
/// `DedicatedVideoMemory` optimistically), the controller re-probed the SAME failing level every
/// 60 s forever. Each lap clears the detail cache, the ROI tiles and the zoom region: up to ~3 GB of
/// re-decode and a visible zoom drop, on a minute's period, on the one box that has just proved it
/// has nothing to spare. The code's own defence — "one re-probe per cooldown, never a tight
/// oscillation" — is about FREQUENCY, and frequency was never the claim.
///
/// `l2.rs` was built against this exact failure and says so: a LEVEL band chosen to strictly exceed
/// the largest degrade step, a TIME band of four calm samples, and single-step restores. The VRAM
/// controller had the time band and neither of the others. There is only one level here to
/// remember, so the memory is a strike count and the band it earns: each restore that is followed
/// by an OOM inside its own band doubles the OOM-free time the next restore must clear
/// (60 s → 2 → 4 → 8 → 16 min, capped). A box that restores successfully never accumulates a strike
/// and is byte-identical to the shipped controller.
///
/// FALSIFIER (L28): make `band_secs` return `base` unconditionally and the second lap re-probes the
/// level that just OOM'd at 60 s; drop `note_oom`'s `since_restore` term and an OOM from ordinary
/// pressure on a box that never restored is blamed on a restore that never happened.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct VramRestoreMemory {
    /// Restores followed by an OOM inside their own band. Capped — the band is a delay, not a ban.
    strikes: u32,
}

impl VramRestoreMemory {
    /// Strikes are capped at four: the band is a delay, not a ban, and 16× the cooldown is already
    /// longer than most sessions.
    const MAX_STRIKES: u32 = 4;

    /// The OOM-free band a restore must clear before it may re-probe the target level.
    #[must_use]
    pub(crate) fn band_secs(self, base: u64) -> u64 {
        base.saturating_mul(1u64 << self.strikes.min(Self::MAX_STRIKES))
    }
    /// An OOM arrived. `since_restore` is how long ago the last restore to target was (`None` = this
    /// session has never restored, so no restore can be blamed for it). An OOM INSIDE the band the
    /// last restore had earned is that restore's failure; one after it is ordinary pressure, and the
    /// band must not grow on the strength of it.
    pub(crate) fn note_oom(&mut self, since_restore: Option<Duration>, base: u64) {
        let band = self.band_secs(base);
        if since_restore.is_some_and(|d| d.as_secs() < band) {
            self.strikes = self.strikes.saturating_add(1).min(Self::MAX_STRIKES);
        }
    }
    /// How many restores this session has been punished for — for the log line only.
    #[must_use]
    pub(crate) fn strikes(self) -> u32 {
        self.strikes
    }
}

/// v0.8.183 (W6) — **DOES THIS PAYLOAD MATCH THE DIMENSIONS IT DECLARES?**
///
/// `wgpu::util::create_texture_with_data` slices `&data[offset..offset + w·h·block]`, so a payload
/// shorter than `w·h·4` is an unconditional slice PANIC on the upload thread. The thumb drain has
/// checked exactly this since v0.8.0 (`w == 0 || h == 0 || rgba.len() != w*h*4`); the two heavy
/// tiers, whose payloads are the ~45 MB and ~180 MB ones, checked nothing. This is that check, in
/// one place, so the three sites cannot drift.
///
/// It is a BELT, and the honest statement of its reach is that no producer in the tree is known to
/// emit a short buffer today — every one allocates `w*h*4`. What makes it worth three lines is the
/// recovery on the other side: an upload-thread panic answered `UploadDone::Failed`, which cleared
/// the in-flight marks and latched NOTHING, so a payload-dependent panic is asked again on the very
/// next tick, forever. This declines the frame instead of panicking it, and [`upload_failed_latches`]
/// makes the panic that does get through converge.
///
/// FALSIFIER (L28): drop the length term and the short-payload row reddens (that is the shipped
/// state of both heavy tiers); drop the zero-dims terms and a `0×0` marker is offered to the GPU.
#[inline]
#[must_use]
pub(crate) fn payload_fits_dims(len: usize, w: u32, h: u32) -> bool {
    w != 0 && h != 0 && len == (w as usize) * (h as usize) * 4
}

/// v0.8.183 (W6) — **WHAT A FAILED UPLOAD LATCHES.** Returns the (fast, detail) ids this failure
/// must record in their tiers' `failed` sets, so they are asked once rather than forever.
///
/// The upload thread wraps every job in `catch_unwind` and answers
/// `UploadDone::Failed { fast_id, detail_id, backdrop }` on a panic, logging "frame skipped
/// (re-requestable)" — and meaning it. The drain's arm cleared `uploading_fast` / `det_uploading`
/// and inserted into no failure set, and the asker's `find` skips only cached / failed / uploading /
/// sent, so the id was back in `wanted` on the next tick: decode → stage → same bytes, same dims,
/// same code path → panic. **This project has already paid for this exact shape once**: v0.8.157 §2
/// fixed it one hop upstream in the fast pool, with a measured storm of "487 attempts in 26 s on one
/// file", because a file that panics a codec panics it every time.
///
/// The discriminator is `fatal`: a PANIC is a property of the frame and must latch; the two ordinary
/// `Failed` answers (the fused-YUV per-frame refusal, and a CM pipeline that could not be built) are
/// per-frame declines that carry their own memo and steer the retry onto the RGBA path, so they must
/// stay re-requestable exactly as they are. The latched id joins the same `(gen, idx)` discipline
/// and the same enumerated un-set set as every decode-side latch: folder swap, the user's "try this
/// photo again" tap, the cloud sweep.
///
/// FALSIFIER (L28): return `(None, None)` unconditionally (the shipped arm) and the panic row
/// reddens; latch on `!fatal` too and the YUV refusal's own RGBA fallback is latched away.
#[inline]
#[must_use]
pub(crate) fn upload_failed_latches(
    fatal: bool,
    fast_id: Option<usize>,
    detail_id: Option<usize>,
) -> (Option<usize>, Option<usize>) {
    if fatal {
        (fast_id, detail_id)
    } else {
        (None, None)
    }
}

/// v0.8.183 (W9) — **HOW MANY UNPINNED THUMBS SURVIVE THIS EVICTION.**
///
/// `THUMB_CACHE_MAX` (400) is the only bound on `film.thumbs`, and the pinned set — the open
/// Selection panel's viewport AND, since it was added later, the folder-grid dock's whole live
/// window — is exempt from it with no accounting. The shipped arithmetic is
/// `keep = |unpinned| − (|cached| − cap)`, which is exactly `keep = cap − |pinned ∩ cached|`: when
/// the pins alone reach the cap, **`keep` saturates to 0 and every unpinned key is removed on any
/// tick a thumb landed**. `drain_thumbs` bumps `thumb_gen` on every current-folder landing — the very
/// key the strip / Selection / grid rebuilds watch — so the rebuild re-lists the tiles it just lost,
/// `need_thumb` re-requests them, and the strip parks on its "…" placeholder while the pool
/// re-decodes: the exact symptom `pinned` was introduced to cure, one level up.
///
/// The trigger is a ≥5K display with the dock dragged toward its ⅓-width cap (13 columns × ~37 live
/// rows ≈ 481 pins). A 4K box is healthy at 243 pins (`keep = 157`), and the honest precondition is
/// "≥400 CACHED PINNED tiles" — the filmstrip's ~30 and the frost window's ≤143 are unpinned and
/// contribute nothing to it.
///
/// **THE RULE:** the cap governs the UNPINNED population, which is the population it can actually
/// evict. The ceiling therefore becomes `THUMB_CACHE_MAX + |pinned|` rather than `THUMB_CACHE_MAX`,
/// and that is the honest price: the pins are, by construction, tiles the user is looking at, and
/// they are bounded by one dock viewport. What it buys is that an unpinned tile the user is looking
/// at is never evicted to make room for a pinned tile they are not.
///
/// FALSIFIER (L28): restore `|unpinned| − (|cached| − cap)` and the 5K row reddens with `keep == 0`;
/// drop the `.min(cap)` and the cap stops binding at all.
#[inline]
#[must_use]
pub(crate) fn thumb_keep_unpinned(cached: usize, pinned_cached: usize, cap: usize) -> usize {
    cached.saturating_sub(pinned_cached).min(cap)
}

/// v0.8.111: how many COSTLY fast-tier PREFETCH decodes may occupy the pool at once.
///
/// A quarter of the pool, floored at 2 and capped at 6: on the owner's 18-worker box that is 4, so
/// 14 workers stay free for the displayed shot's own fast frame, a zoom's detail decode, and the
/// thumbnail feed — the three things the flood was burying. The floor keeps a small box from
/// serialising its browse; the ceiling keeps a hypothetical 64-core box from re-creating the flood.
///
/// The cap governs SPECULATIVE work only. The displayed shot is exempt (see `step_prefetch_fast`),
/// so the frame the user is actually looking at is never queued behind the budget.
///
/// THE CAP+1 CEILING (v0.8.114 — say this before reading a `costly=N/CAP` field): because the
/// displayed shot is exempt at ADMISSION, one decode beyond the cap can be in flight. A shot
/// enqueued as speculation is marked and counted; the user then navigates ONTO it, the count sites
/// exclude it for as long as it is displayed, the budget grants one more in its place — and when
/// the user steps off, both count again. So the steady ceiling the instrument reports is
/// `cap + 1`, never `cap`, and `costly=5/4` on an 18-worker box is the ceiling, not a broken cap.
/// It is a real extra concurrent decode and it is deliberate: the one it buys is the frame the user
/// is looking at. `costly_prefetch_ceiling` states it as a number and a test row pins it.
///
/// v0.8.123 (I5a): and the OTHER direction, which the paragraph above narrated only one half of.
/// It reads as speculation-then-arrival — an id enters the pool MARKED, is un-counted while it is
/// displayed, and counts again when the user steps off. The reverse route reaches the same ceiling
/// from the other side and is the commoner one during a browse: the displayed shot is EXEMPT AT
/// ADMISSION, so an id can enter the pool UNMARKED and uncounted, and the moment the user steps off
/// it the count sites stop excluding it — it starts counting mid-decode, on top of a budget that
/// was granted while it was invisible. Neither direction is a leak (both are counted for the whole
/// of the time they are not the displayed shot, which is what holds the speculative budget at 0
/// through a browse); both are why a `costly=N/CAP` field with N > CAP is the instrument being
/// honest about an exemption, not a cap that failed. The ACTIVE-BROWSE paragraph below is this
/// direction repeated per shot passed.
///
/// UNDER AN ACTIVE BROWSE the exempt admission is per SHOT PASSED, so the pool can hold more than
/// `cap + 1` costly decodes for as long as their decodes outlive the steps: each new `c` is admitted
/// unrationed and the ones behind it are still running. What v0.8.114 fixes is that they are all
/// COUNTED from the moment the user steps off them, so the budget is 0 for the whole of that browse
/// and NO speculation is added on top; the browse-aware duck ([`detail_c_dispatch`]) then holds the
/// budget at zero through the stepping itself. The residual — one dead-weight decode per shot
/// passed, uncancellable — is bounded by the browse and is measured in the v0.8.114 round report.
///
/// THE STANDING CAVEAT (v0.8.112, from the audit's P3/P11 — read this before re-tuning anything
/// here): this cap bounds pool SLOTS, not CPU. The Windows Store HEVC codec is INTERNALLY
/// multi-threaded, so N costly workers cost materially more than N/pool of the box — measured, the
/// same 48 MP class runs 610–790 ms with the queue drained and 2400–3100 ms alongside four capped
/// decodes, i.e. ~3–4× while the cap was in force the whole time. "14 workers stay free" is true
/// and is not the same statement as "the box is 78% free". Two consequences the code now carries:
/// the interactive duck ([`costly_prefetch_budget`]) rather than a lower resting cap, because
/// in-flight jobs cannot be cancelled and a resting cap of 1 would starve the browse; and the
/// residual contention when a detail decode starts INSIDE an already-dispatched batch, which is a
/// known, undosed transient bounded by one batch of decodes.
pub(crate) fn costly_prefetch_cap(workers: usize) -> usize {
    (workers / 4).clamp(2, 6)
}

/// v0.8.114: the steady-state ceiling on costly decodes in flight — the cap plus the ONE exempt
/// admission (the displayed shot's own frame). See [`costly_prefetch_cap`]'s CAP+1 note; this
/// exists so the boot line, the `costly=` field's doc and the test row all quote one number.
///
/// `cfg_attr`: the boot line that quotes it is the Windows/Linux posture line (the macOS
/// line states the cap is INERT on that trunk and deliberately quotes no tuning), so on a
/// Mac build the only callers are the test rows — which every trunk runs.
pub(crate) fn costly_prefetch_ceiling(cap: usize) -> usize {
    cap.saturating_add(1)
}

// ── v0.8.142 (THE POSTURE ROUND, T1): THE ADAPTIVE TICK ─────────────────────────────────────────
//
// The process has exactly ONE repeating timer (`frame_control.rs` — the 16 ms tick), it was started
// unconditionally at window setup, and nothing ever gated it on folder, idle, visibility or input:
// 62.5 wake-ups a second, forever, for the life of the process. On Windows that is a measured
// 0.55 pp of one core doing nothing (POSTURE_INVESTIGATION_2026-08-04 §2b: a ~90 µs/tick floor).
// On macOS it is the whole anomaly, because THERE every wake is also a redraw: the tester's three
// idle states show wake-ups FLAT at the tick rate (65/69/74) while energy swings 20× on opening a
// folder — the folder is the amplifier, the tick supplies the wakes.
//
// So the tick gets two postures. FULL is the shipped 16 ms, byte-identical, and is what runs
// whenever anything at all is live. IDLE is the deep rate, and it is reachable only when the tick
// can prove that nothing is: no gesture, no animation, no decode in flight, no operation running,
// and no countdown pending (see the ACTIVE enumeration at the tick's tail).
//
/// FULL: the shipped tick period. 62.5 Hz. NOT a tuning knob — every pacing, settle and countdown
/// constant in the app was measured against it, and [`TICK_HYSTERESIS_MS`] exists to guarantee they
/// only ever run on this clock.
pub(crate) const TICK_FULL_MS: u64 = 16;

/// IDLE: the deep-idle tick period — 8 Hz, a 7.8× cut in wake-ups.
///
/// DERIVED, not picked. Two bounds meet here:
///
/// * FROM ABOVE — it must stay STRICTLY UNDER the app's own smallest human-scale quiet window,
///   `SETTLE_MS` (150 ms, `main.rs`). Every gate-class window the tick samples is at least that
///   wide, so an idle period shorter than it can never step OVER a window entirely: the worst case
///   is one late sample inside the window, never a missed one. 125 ms clears 150 ms with margin and
///   still divides the 1 s housekeeping cadence evenly (8 idle ticks = 1 s).
/// * FROM BELOW — nothing needs better. Input latency is NOT bounded by this number at all: the
///   winit event filter restarts the timer at FULL *before* the event is handled, so the first tick
///   after a keypress is ≤ [`TICK_FULL_MS`] away whether the app has been idle for 200 ms or an
///   hour. What the idle period does bound is the handful of things that arrive WITHOUT a window
///   event — a display-topology flag, a device-loss latch, a worker notification landing more than
///   [`TICK_HYSTERESIS_MS`] after the last input — and none of those is perceptible at 125 ms.
///
/// The spec's range was 100–250 ms with "err toward 250 only if nothing needs better". 250 ms is
/// ABOVE `SETTLE_MS` and would break the from-above bound, so this stops at 125.
pub(crate) const TICK_IDLE_MS: u64 = 125;

/// How long after the last activity the tick keeps FULL before it may drop to [`TICK_IDLE_MS`].
///
/// This is the load-bearing constant of the whole design, and it is sized by a proof rather than a
/// feel. Several of the tick's cadences are counted in TICKS, not milliseconds — the ~1 s settings
/// save is `save_ctr >= 60`, the post-edit quiescence flush is `QUIESCE_TICKS = 15`, the panic
/// surface is 30. A tick-counted cadence on a slower clock silently stretches. The hysteresis is
/// therefore held LONGER THAN THE LONGEST OF THEM **THAT HAS NO ACTIVE TERM OF ITS OWN** at full
/// rate ([`TICK_LONGEST_COUNTED_CADENCE_MS`] = 60 × 16 ms = 960 ms) — longer counters exist (the
/// three immersive reveal lingers, the ~900-tick flush backstop) but each either carries its own
/// ACTIVE term or is a declared idle stretch; the hysteresis covers the ones that would otherwise
/// be silent — so
/// (v0.8.155, D2: the toast linger used to head that list of exceptions and no longer belongs to it
/// at all — `toast_left` is WALL-CLOCK MILLISECONDS now and the toast has left the ACTIVE set, so
/// it is neither tick-counted nor holding the clock.)
/// any such counter an event set running completes on the 16 ms clock before the tick may idle. 2000 ms is that bound with
/// better than 2× margin, and it is also comfortably past the longest ELAPSED-time gate the tick
/// hangs off `last_motion` (`IDLE_DEEPEN_MS` = 700 ms).
pub(crate) const TICK_HYSTERESIS_MS: u64 = 2000;

/// The longest single-cycle TICK-COUNTED cadence WITHOUT AN ACTIVE TERM OF ITS OWN, expressed in
/// milliseconds at FULL rate: `step_persistence`'s `save_ctr >= 60`. (Longer counters exist — the
/// immersive reveal lingers, the flush backstop ~900 ticks — but those hold their own ACTIVE terms
/// and the backstop is a declared idle stretch; this bound covers the silent ones. v0.8.155, D2:
/// the toast is no longer one of them — its counter is milliseconds of wall clock.)
/// [`TICK_HYSTERESIS_MS`] must exceed it — asserted in [`posture_tests`], because the argument
/// that no event-triggered write is ever stranded on the idle clock is exactly this inequality.
///
/// Test-only on purpose: it is a STATED BOUND, not a runtime input. Its only job
/// is to make the inequality checkable by a test instead of by a reader trusting a comment.
#[cfg(test)]
pub(crate) const TICK_LONGEST_COUNTED_CADENCE_MS: u64 = 60 * TICK_FULL_MS;

/// THE POSTURE DECISION. Pure, so the rule is one line and one test row rather than a condition
/// buried in a 1400-line closure.
///
/// `active` is the exhaustive "is anything live" answer the tick computes from its own duties;
/// `since_activity_ms` is the gap since the last window event or navigation. FULL wins on either,
/// so the hysteresis is a floor under the enumeration, never a substitute for it: a duty the
/// enumeration misses is still covered for 2 s after whatever started it.
pub(crate) fn tick_wants_full(active: bool, since_activity_ms: u64) -> bool {
    active || since_activity_ms < TICK_HYSTERESIS_MS
}

/// Did the filmstrip actually MOVE this tick? The strip is chased by the tick itself (a frame-rate-
/// independent alpha in `filmstrip::step_filmstrip`), so a glide is an ANIMATION this timer is the clock for —
/// idling under it would turn a 200 ms slide into a visible 8 Hz stutter.
///
/// MEASURED (pos before the step vs pos after), not predicted from `pos` and its destination, and
/// that distinction was a real bug caught by the first falsifier run. `filmstrip::step_filmstrip` CLAMPS the
/// position so the visible window never runs past either end of the folder, so on shot #0 of an
/// 18-shot folder the strip rests at cell 3.5 while `c` is 0 — a "distance to `c`" test reads 3.5
/// cells of travel forever and the tick can never idle at all. What the posture actually needs to
/// know is whether the animation is still moving pixels, and only the step can answer that.
///
/// The epsilon is well under the step's own 0.02-cell snap-to-done threshold, so the final snapping
/// tick still counts as movement and the tick after it does not.
pub(crate) fn film_glided(before: f32, after: f32) -> bool {
    (after - before).abs() >= 0.001
}

/// Does this winit window event count as ACTIVITY for the tick posture?
///
/// A DENY-list of exactly one variant, and the exclusion is the point. `RedrawRequested` is not
/// user activity, and on macOS it is believed to fire on essentially every event-loop wake (§4 of
/// the investigation) — so admitting it would make the idle posture unreachable on the ONE platform
/// this round exists for, in the most silent way possible: the app would look fixed on Windows and
/// be unchanged on the Mac. Everything else that reaches a window — key, pointer, wheel, gesture,
/// touch, focus, drop, resize, move, scale, theme, occlusion, close — is a real thing happening to
/// the window and deserves the full clock.
pub(crate) fn winit_event_is_activity(is_redraw_requested: bool) -> bool {
    !is_redraw_requested
}

/// v0.8.157 (§2) / v0.8.160 (Y10) — **DOES THIS FAST-TIER PANIC LATCH THE SHOT, AND SAY SO?**
///
/// Two terms, and the audit's open question was about the first: the GENERATION GUARD. A worker that
/// panicked on a shot from a folder the app has already left must not write into the LIVE folder's
/// failure set — `(gen, idx)` from a dead folder is a shot that no longer exists, and latching it
/// would refuse a decode nobody has asked for while the honest line said a live shot had failed.
/// The second is the once-per-shot rule: `HashSet::insert` answers "this is new", which is why a
/// flood of 487 retries produces ONE line and not 487.
///
/// Extracted so both are differential rather than inline in a `catch_unwind` arm no test can reach.
///
/// FALSIFIER (L28): drop the `live_gen == gen_at_pop` term and the stale-generation row reddens —
/// it would return true and the dead folder's index would be in the live set. Replace `insert` with
/// a `contains`-then-`insert` that always answers true and the repeat row reddens.
pub(crate) fn latch_fast_panic(
    failed: &mut HashSet<(u64, usize)>,
    live_gen: u64,
    gen_at_pop: u64,
    idx: usize,
) -> bool {
    live_gen == gen_at_pop && failed.insert((gen_at_pop, idx))
}


#[cfg(test)]
#[path = "fast_prefetch_tests.rs"]
mod tests;

//! Owns the browsing-preview and full-resolution uploads, the drain that publishes every finished texture, cache
//! retention and eviction, and GPU memory recovery. The zoom tiles' uploads are in `roi.rs` and the backdrop's in
//! `window_glass.rs`.
//! The window tick calls `step_upload_fast`, `step_upload_detail`, `step_upload_drain` and `step_vram_recovery`.
//! Folder swaps use `release_upload` and window glass supplies the drain with a `BackdropSink`.
use crate::cloud_sweep::heal_thumb_failure;
use crate::roi::{best_single_tile, roi_budget, stage_draw_area, visible_fraction};

use crate::*;

/// The full-resolution payload of one `UploadDone::Detail` while the drain decides whether to keep it in the RAM cache.
/// Whatever is not taken (a folder left, a jump away, a turn, a failed import, the RAM cache off) is handed to the
/// background freeing thread when this goes out of scope, so 100 to 180 MB are never freed on the interface tick (the
/// review of f271dc54; before e109ed44 these pixels were freed on the upload thread).
struct DevelopedLeftover(Option<crate::l2::DevelopedFrame>);
impl Drop for DevelopedLeftover {
    fn drop(&mut self) {
        if let Some(frame) = self.0.take() { frame.let_go(); }
    }
}

/// 2) feed finished fast frames to the UPLOAD THREAD (U1), nearest-first. Drains the decode channel
///    into `drain_buf` (so prefetch sees them as in-progress), then sends ≤2 in-flight jobs — the pure
///    staging memcpy (~0.03–0.05 ms/MB since the B1 blur-mip split; the old ~1 ms/MB figure included
///    the whole-frame blur downscale) happens on the upload thread now, so the old
///    one-per-alternating-tick governor is gone. `uploading_fast` marks ids between send and drain (prefetch + scrub-readiness
///    treat them as in-progress). Cache insert + eviction happen in `step_upload_drain`.
///
/// v0.8.179 (W4 wave 2): …and while the gate answers `Park` a SPECULATIVE frame is not sent at all —
/// it is left in `drain_buf` where it already was. See the hold at the selection below.
pub(crate) fn step_upload_fast(
    c: usize,
    // v0.8.179 (W4 wave 2): the folder length, read for ONE thing — the publish hold below asks
    // `support::displayed_shot`, and that predicate clamps the compare halves with it (a stale half
    // index after a folder that got shorter would otherwise name no frame at all).
    len: usize,
    gen_now: u64,
    rx: &Receiver<Decoded>,
    drain_buf: &RefCell<VecDeque<Decoded>>,
    gpu_ready: bool,
    // v0.8.26 (§64): the fast-tier subsystem — this fn reads `fast.pump` (drain inflight),
    // `fast.cache` (dim-aware dedupe), and `fast.uploading` (the ≤2 in-flight slots). Was three
    // separate &-params (cache, uploading_fast, pump).
    fast: &FastTier,
    // v0.8.179 (W4 wave 2): the compare state, for the exemption and nothing else — both on-screen
    // halves publish in every gate state, exactly as they do at the detail tier's four sites.
    compare: &Cell<bool>,
    cmp_a_idx: &Cell<usize>,
    cmp_b_idx: &Cell<usize>,
    output_gamut: &AtomicU32,
    // v0.7.7 (§57 fix): the LIVE fast-tier SAMPLING MODE — a buffered frame decoded at the OLD tier
    // (a lander after a Sub/Super flip) is dropped before it wastes an upload slot; the drain guards
    // the same thing for frames already sent. Same atomic the pool worker reads.
    fast_super: &AtomicBool,
    upload_tx: &std::sync::mpsc::SyncSender<UploadJob>,
    // v0.8.0: caches each frame's worker-read base + composes its display turns at enqueue.
    rot: &RotState,
    // v0.8.179 (W4 wave 2): is the fast tier's hold in force this tick? One evaluation per tick at
    // the call site (`support::fast_hold_engaged`), because this tier has no PACED posture — a paced
    // 80-frame window is a ~20 s outage, not a throttle — so its answer is held-or-free rather than
    // the detail tier's three-valued gate. L42: the param is the term, so it is named for the term.
    fast_hold: bool,
) {
    {
        let mut buf = drain_buf.borrow_mut();
        let mut p = fast.pump.0.lock().unwrap_or_else(|e| e.into_inner());
        // Every frame put in this buffer belongs to the same list. Re-key it once per landing.
        if buf.front().is_some_and(|d| d.gen != gen_now) {
            buf.retain_mut(|d| {
                let Some(at) = d.ticket.publish(d.gen, d.id, gen_now, c) else { return false };
                d.id = at;
                d.gen = gen_now;
                true
            });
        }
        while let Ok(mut d) = rx.try_recv() {
            // v0.3.56 churn fix: a SENT frame's id stays in `inflight` from worker-pop until THIS
            // drain observes it (the worker only self-clears when it sends nothing). Before, the
            // worker cleared inflight right after tx.send — while the frame sat in the channel it
            // was in NEITHER cache, drain_buf, uploading_fast, nor inflight, so the per-tick
            // prefetch re-queued it for another decode. That loop was SELF-FEEDING (more decodes →
            // more finishes landing in the prefetch-visible gap → more re-queues): the measured
            // perpetual 20–60 dec/s pool churn at idle, and — at 39 MB frames — the VRAM-garbage
            // firehose behind the idle OOMs. Cleared for EVERY drained frame, stale-gen included.
            //
            // v0.8.115: …for every DECODED frame. A DERIVED frame (`d.derived`) never entered
            // either set — no worker popped it — so clearing on its arrival would clear the marks
            // of a REAL decode of the same id that is still running: the cap would lose a costly
            // decode it is counting AND the id would sit in no guard at all, so the next tick
            // re-queues it. That is exactly the self-feeding churn this marker exists to prevent,
            // and the collision is reachable — `prime_jump` front-pushes `c`'s decode on a jump and
            // the detail tier then derives the same shot. The frame itself is buffered and uploaded
            // like any other; only the pump bookkeeping is skipped, because it was never the pump's.
            // An intermediate frame shares the decode receipt. The worker
            // continues and its terminal reply (or cancellation) clears it.
            if !d.derived && !d.l2.rendition().rough() {
                if let Some((_,at)) = d.ticket.destination(d.gen,d.id).filter(|(g,_)| *g == gen_now) {
                    p.inflight.remove(&at);
                    p.costly_inflight.remove(&at);
                }
            }
            if let Some(at) = d.ticket.publish(d.gen,d.id,gen_now,c) {
                d.id = at;
                d.gen = gen_now;
                if !d.ticket.preview_serves(d.l2.rendition(),(d.w,d.h),rot.compose(d.base,at),d.dim) { continue; }
                // v0.8.0: the coordinator's per-(gen, idx) base cache. v0.8.183 (W8): the FINISHED
                // image's slot — "the fast tier is ALWAYS the JPG (even in RAW mode)".
                rot.note_base_from(d.id, d.base, false);
                buf.push_back(d);
            }
        }
    }
    if !gpu_ready {
        return; // the upload thread has no device yet — keep frames buffered
    }
    let dst = Gamut::from_i32(output_gamut.load(Ordering::Relaxed) as i32);
    let cur_super = fast_super.load(Ordering::Relaxed); // §57 fix: live tier for the early-drop below
    // ── v0.8.179 (W4 wave 2): THE FAST TIER'S PUBLISH HOLD ──────────────────────────────────────
    //
    // WHY THIS SITE AT ALL. W4 wave 1 parked the DETAIL tier and the owner's re-measure says the
    // Review-panel scroll is fixed and the zoom-drag is not: inside the PARKED windows falcon.log has
    // the detail dispatch at 0 and this tier still running dec=15–26/s, up=17–25/s — the ~44 MB
    // 3840 px supersample frames refilling the `win=53+26` browse window after a big jump. ~80 frames
    // at ~20/s IS the measured 4–6 s worst case, and every one of them stages on the renderer's own
    // queue while the hand drags.
    //
    // WHAT THE HOLD IS. Not a drop and not a new buffer: a held frame is simply never SELECTED, so it
    // stays in `drain_buf` exactly where it already was. That is why the hold lives in the picker
    // rather than after the pop — pop-then-put-back would either reorder the buffer or, with a
    // `break`, let one parked frame stand in front of the displayed shot's own frame for the whole
    // gesture, which is the head-of-line failure the detail tier's tail had to go back and fix.
    // Nearest-first is preserved among the frames that may move, and it is recomputed every tick.
    //
    // WHAT IS EXEMPT. `support::fast_frame_exempt`: the shot on the stage and, in compare, BOTH
    // on-screen halves — `support::displayed_shot`, unconditionally, whatever the hold says — and,
    // since the 2026-09-07 (b) fix, the tile the hover preview is asking for. See
    // `support::fast_hold_engaged` for when the hold is in force and why a live browse is never in
    // it, and `support::fast_frame_exempt` for why an explicit ask cannot be left to it: the hold
    // runs for the 3 000 ms input tail, and the panel scroll that REACHES a far tile is what stamps
    // that clock.
    //
    // `hover_ask` is read ONCE for the whole call, beside the closure's other per-call terms, so
    // every frame in this buffer is judged against one answer. The drain runs BEFORE
    // `step_hover_preview` in the tick, so it reads the previous tick's ask — never late (a frame
    // cannot land before its own ask was made) and never stale by more than one tick (the ask is
    // re-stated every tick while the card is unfilled). STATED ON THE SOURCE, NOT ROWED: the
    // evidence is the ORDER of the two calls in `frame_control.rs`'s tick, and no headless seam drives it —
    // `a_parked_gate_publishes_the_hover_previews_frame` sets the mirror by hand, exactly as the
    // 09-07 (a) fix's publish-before-announce paragraph says of its own ordering.
    let displayed =
        |id: usize| support::displayed_shot(id, c, compare.get(), cmp_a_idx.get(), cmp_b_idx.get(), len);
    let hover_ask = fast.hover_ask.load(Ordering::Relaxed);
    let exempt = |id: usize| support::fast_frame_exempt(id, displayed(id), hover_ask);
    let order = crate::review_pin::current(); // A5: "nearest" below is along the lane
    while fast.uploading.borrow().len() < MAX_FAST_INFLIGHT {
        // G4 nearest-first, UNDER EXPLICIT-WORK-FIRST (FIX 2026-09-07 (b)): pop the exempt frame
        // if there is one — the displayed shot, an on-screen compare half, or the tile the hover
        // preview is asking for — and among equals the frame CLOSEST to the current shot, not
        // FIFO: after a jump the wanted proxy was consistently uploaded LAST (behind the whole
        // old-window backlog). O(n) over a bounded buffer.
        //
        // The rank byte is what the distance term cannot express. A hover ask is the FARTHEST frame
        // in the buffer by definition, so a pure distance key ranked the one frame a photographer is
        // waiting for behind every speculative frame of a refilling window — at ≤2 uploads a tick
        // over the tens of frames the bound below describes. The displayed shot is exempt AND at
        // distance 0, so it still leads; nothing about the ordering among speculation changes.
        // Rowed by `the_hover_previews_frame_is_uploaded_before_the_speculative_refill`.
        //
        // v0.8.179 (wave-2 tail 2): the bound used to be written "≤ ~16 by backpressure" and that
        // stopped being true when the hold started parking frames here. The honest bound is the
        // pre-hold backlog plus the ≤18 decodes that were already in flight when the hold engaged
        // (dispatch stops, so nothing new joins them) — order tens of frames, and see logic.md for
        // what that is in bytes. Still small enough that an O(n) scan is not worth replacing.
        let d_opt = {
            let mut buf = drain_buf.borrow_mut();
            buf.iter()
                .enumerate()
                // The proper frame can follow its first picture in this very
                // drain. Keep it buffered while the earlier upload owns the slot.
                .filter(|(_, d)| !fast.uploading.borrow().contains(&d.id))
                .filter(|(_, d)| !fast_frame_parked(d, gen_now, fast_hold, exempt(d.id)))
                .min_by_key(|(_, d)| {
                    // A5: nearest along the lane (the folder's places with nothing pinned).
                    (if exempt(d.id) { 0u8 } else { 1u8 }, order.distance(c, d.id))
                })
                .map(|(i, _)| i)
                .and_then(|i| buf.remove(i))
        };
        let Some(mut d) = d_opt else { break };
        // Stage 3 dim-aware dedupe: only skip a decoded frame when the cache already holds this
        // id at a bucket AT LEAST as good (equal = the plain duplicate-decode race, unchanged).
        // With keep-on-grow the stale old-bucket entry stays cached, so a presence-only check
        // here would drop every grow re-decode on the floor. A rough
        // picture never displaces an existing entry, regardless of size.
        // v0.8.0: the frame uploads with its OWN base composed against the live delta/auto state —
        // the payload's base always wins over the cached one (a RAW+JPG pair may in principle
        // disagree; each tier displays what it decoded). Computed BEFORE the move into the job.
        let turns = rot.compose(d.base, d.id);
        if d.ticket.publish(d.gen,d.id,gen_now,c) != Some(d.id)
            || !d.ticket.preview_serves(d.l2.rendition(), (d.w,d.h), turns,d.dim)
            || (d.sup != cur_super && d.l2.rendition() == crate::camera_view::Rendition::Main) // §57 fix: old-tier lander after a Sub/Super flip — drop before it wastes an upload slot (the drain guards sent frames too)
            // v0.8.168 (F1): …and a MANAGED derived frame whose baked gamut is no longer the live
            // output. This is the ONE stale-lander class no guard downstream can catch, because
            // every one of them asks about the upload and this frame's fault is in its BAKE. `dst`
            // is this tick's read of the same atomic the gamut-switch handler writes, and it is
            // the VERY value handed to the job below — so a frame that survives here is uploaded
            // against the gamut it was baked into, and any switch after this point is caught by
            // the drain's own `dst != cur_gamut` guard, exactly as before. Dropping it
            // here — rather than inside the upload thread's own `d.gamut == dst` fork, which is
            // the same comparison one channel hop and one ~14 MB move later — also costs no new
            // bookkeeping: `uploading_fast` is inserted only on a successful send, and the pump's
            // marks were settled in the drain loop above (a derived frame never held any).
            // See `support::fast_upload_admits` for why an UNMANAGED mismatch must still upload.
            || !support::fast_upload_admits(d.managed, d.gamut, dst)
            || fast.cache.borrow().get(&d.id).is_some_and(|e| d.l2.rendition().rough()
                || (e.rendition == d.l2.rendition() && dim_satisfies(e.dim, d.dim) && e.turns == turns))
        {
            continue; // stale folder, wrong tier, stale bake, already better-cached, or already in flight → skip
        }
        let id = d.id;
        let parent = std::mem::take(&mut d.ticket);
        let Some(upload) = fast.uploads.borrow_mut().upload(&parent,gen_now,id,false) else { continue };
        d.ticket = upload;
        match upload_tx.try_send(UploadJob::Fast { d, dst, turns }) {
            Ok(_) => {
                fast.uploading.borrow_mut().insert(id);
            }
            Err(std::sync::mpsc::TrySendError::Full(UploadJob::Fast { mut d, .. })) => {
                d.ticket = parent;
                drain_buf.borrow_mut().push_front(d); // put it back; retry next tick
                break;
            }
            Err(_) => break, // thread gone (shutdown)
        }
    }
}

/// Wrap a finished GPU texture into a `slint::Image`, logging any failure to falcon.log via the same
/// file logger the other tick steps use (C10 — was 3× copy-pasted `eprintln!`). Returns the same
/// `Result` shape so the `let Ok(img) = … else` / `if let Ok(img) = …` matches stay unchanged.
fn import_texture(texture: support::Landed) -> Result<slint::Image, ()> {
    #[cfg(test)]
    let mut texture = texture;
    #[cfg(test)]
    if let Some((w,h,pixels)) = texture.take_pixels() {
        return Ok(slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&pixels,w,h)));
    }
    slint::Image::try_from(texture.take()).map_err(|e| log_event(&format!("texture import failed: {e:?}")))
}

/// v0.8.128 (SEL-LAG P1): everything the drain needs to PUBLISH a backdrop that came back from the
/// upload thread. Bundled rather than added as five more loose parameters to a function that already
/// carries thirty — and bundled by REFERENCE, so it costs nothing and stays a view of tick state.
///
/// THE PUBLISH CONTRACT, which is the whole reason [`BackdropKey::pending`] exists:
/// `step_blur_backdrop` must NOT stamp `shown` when it submits, because a job can be dropped
/// (channel full) or die in a panic, and a key stamped for a texture that never arrives wedges the
/// frosted glass until one of the four invalidators happens to fire. So the composed key is parked
/// in `pending` at submit and only becomes `shown` here, when the pixels it describes exist.
pub(crate) struct BackdropSink<'a> {
    pub(crate) app: &'a MainWindow,
    /// The shown/pending key pair — see [`BackdropKey`] for why they are one object.
    pub(crate) key: &'a RefCell<BackdropKey>,
    /// Is a backdrop job in flight? One at a time: a second would only ever supersede the first.
    pub(crate) inflight: &'a Cell<bool>,
    /// P5 observability — the `bd=` field of the `perf:` line.
    pub(crate) rebuilds: &'a Cell<u32>,
}

/// Release the mark only if this upload's ticket still owns it.
pub(crate) fn release_upload(done: &UploadDone, gen: u64, fast: &RefCell<HashSet<usize>>, detail: &Cell<Option<usize>>) {
    match done.owner(gen) {
        Some((true, place)) => { fast.borrow_mut().remove(&place); }
        Some((false, place)) if detail.get() == Some(place) => detail.set(None),
        _ => {}
    }
}

/// 2b) drain the upload thread's finished textures (U1): wrap into `slint::Image` (cheap), insert
/// into the right cache, run that cache's eviction — the exact logic the three upload steps used to
/// run inline, minus the per-tick staging cost. Validation is re-checked here (gen/epoch/jump/gamut)
/// because the world may have moved while the texture was in flight.
pub(crate) fn step_upload_drain(
    c: usize,
    // v0.8.178 (W4 tail): the folder length, read for ONE thing — `support::displayed_shot` clamps
    // the compare halves' indices with it, so this step's exemption is spelled identically to the
    // want-list build that asked for the frames (see the bound below).
    len: usize,
    gen_now: u64,
    det_epoch: &AtomicU64,
    cur_gamut: Gamut,
    // v0.7.7 (§57 fix): the LIVE fast tier, read at the call site next to `cur_gamut` (a pre-loaded
    // value, same as gamut). A fast frame whose decode-time tier ≠ this is a lander from before a
    // Sub/Super flip and is dropped — kept out of BOTH the VRAM FastCache and the RAM L2.
    cur_super: bool,
    done_rx: &Receiver<UploadDone>,
    // fast
    cache: &RefCell<FastCache>,
    fast_budget: &Cell<u64>,
    fast_uploads: &Cell<u32>,
    // ── v0.8.187 (Y1): THE FAST TIER'S MONOTONIC ARRIVAL COUNTER ─────────────────────────────────
    // `thumb_gen`'s twin, for the tier that had no such counter. The three tile feeds (filmstrip,
    // grid dock, Review grid) show a cached FAST frame as the stopgap when a thumbnail has not
    // landed yet (`lookup_thumb`), and two of them keyed that on `cache.len()` — a COUNT standing
    // for a SET. Once the fast cache is at its byte budget or `FAST_CACHE_MAX` every insert is
    // paired with an eviction, so the length is CONSTANT while its membership churns: a frame
    // landing for a visible tile moved no key and the tile kept its "no picture yet" state until
    // something unrelated fired. Bumped on the ONE production insert below, so a landing always
    // moves it and an eviction never does — which is also why it can be read by the Review grid,
    // whose own key note rejected `cache.len()` for churning on every tick of a scrub.
    // v0.8.187 note: `fast_uploads` beside it is NOT this counter — it is drained to 0 by the perf
    // line every window (`fast_uploads.replace(0)`), i.e. non-monotonic by design.
    fast_gen: &Cell<u64>,
    shot_gamut: &RefCell<crate::meta::ShotGamuts>,
    uploading_fast: &RefCell<HashSet<usize>>,
    // v0.8.183 (W6): the two tiers' failure latches, read for ONE thing — a FATAL `UploadDone::Failed`
    // (a caught panic, or a payload that does not match its dims) records the id here so it is asked
    // once. Same `(gen, idx)` keying and the same enumerated un-setters as the decode side's.
    fast_failed: &Mutex<HashSet<(u64, usize)>>,
    det_failed: &RefCell<HashSet<usize>>,
    eff_win: &Cell<(usize, usize)>, // the live fast window — the eviction must respect its shape
    // 2026-10-26 (round 2a): the fast cache's count limit in the mode in effect — `FAST_CACHE_MAX`
    // in Performance, the kept window plus the never-evicted photos in Balanced and Power saver
    // (`support::EfficiencyLimits::keep_count`), so the previews a mode keeps ready are what it keeps.
    fast_keep_max: usize,
    // 2026-10-26 (round 2a re-check R3): whether that count limit is a MODE's (Balanced, Power saver).
    // Then every preview this step releases — at an arrival or in the retention below — is counted in
    // the step's return, so the panels that are not refreshing let go of it too
    // (`background_memory::release_after_trim`). Performance (false) keeps its pre-2a behaviour.
    fast_keep_is_mode: bool,
    // v1.0.0-rc (queue item 31): `fast.hover_pin` — the Review tile under the pointer, exempt from
    // the eviction below for as long as its card is on screen. See `FastTier::hover_pin`.
    hover_pin: &Cell<Option<usize>>,
    // v0.7.7 RAM L2: deposit every fast upload's source bytes here (flag-gated); anchor the
    // symmetric eviction on `c`. Stage 3: the deposit is tagged with the FRAME's decode-time
    // bucket (`dim` in UploadDone::Fast), so the drain needs no live-bucket input at all.
    l2: &RefCell<L2Store>,
    ram_l2: bool,
    // detail
    det_reach: usize,
    sharp_window: Option<&render_prefetch::SharpWindow>,
    det_cache_cap: usize, // E3: count-cap follows the BUDGET CAPACITY (stable), not the live window,
    // so idle-deepened frames survive a resume instead of being evicted when the window narrows.
    detail: &RefCell<DetailCache>,
    order: &RefCell<crate::identity::ShotQueue>,
    // 2026-10-26 (round 2a review R2): the bytes the full-resolution cache may RETAIN — the card's
    // detail budget, or, while the mode's sharp-photo allowance sizes the window (zoomed, or settled
    // and widening), the smaller of the two. Read by the landing's eviction and the per-tick retention,
    // so what stays agrees with what the window asked for.
    det_retain_bytes: u64,
    last_detail_ms: &Cell<u32>,
    last_detail_gpu: &Cell<bool>,
    det_uploading: &Cell<Option<usize>>,
    // §43: the pace probe records WHEN each full-res landed, so the two advance sites can fold the
    // production interval for the frame the browse actually stepped onto (v0.8.124 R4). The EWMA
    // itself (`detail_fps`) is written there, not here — this tier only reports what it published.
    detail_pace: &impl crate::browse_limits::PaceEvents,
    now: Instant,
    compare: &Cell<bool>,
    cmp_a_idx: &Cell<usize>,
    cmp_b_idx: &Cell<usize>,
    // roi
    roi_tiles: &RefCell<Vec<RoiTile>>,
    roi_region: &RefCell<Option<RegionState>>,
    roi_detail_budget: u64,
    // v0.8.0: the live rotation state — landers whose baked turns no longer match are dropped
    // (manual rotate / auto flip mid-flight), exactly like the dst/sup guards.
    rot: &RotState,
    // v0.8.122 (M7): the film tier, read ONLY at the detail-success landing (`heal_thumb_failure`)
    // — a full decode that succeeded proves the file is readable, so a thumb that lost a scan-time
    // AV/OneDrive race stops wearing a permanent broken mark. 2026-10-28 (the cloud-only round): and
    // at both landings of a photo on screen, which are queued in `film.cloud_landed` for
    // `step_cloud_landed_with`'s re-check (viewing may have just downloaded it). Nothing else.
    film: &Film,
    // v0.8.128 (SEL-LAG P1): where a finished frosted-backdrop canvas is published. See
    // [`BackdropSink`] for why the key is promoted HERE and not at submit time.
    bd: &BackdropSink,
    // ── v0.8.178 (W4): THE DRAIN BOUND ──────────────────────────────────────────────────────────
    // W3 measured THIS STEP as the worst of the tick in 19 of 25 `perf:` lines, at 8–32 ms: it wraps,
    // cache-inserts, evicts and pays a ~45 MB L2 deposit per frame, several frames per tick. While
    // the gate answers `Park` it takes at most ONE non-displayed finished frame per tick and carries
    // the rest (see `support::drain_admits_heavy`).
    gate: support::PublishGate,
    // …and where the carried ones wait. Owned by this step alone: filled at the bound below, emptied
    // at the head of the very next drain, in arrival order. Bounded by construction — a carried
    // frame keeps its in-flight mark (`uploading_fast` / `det_uploading`), which is exactly what
    // stops its tier sending another, so this can hold at most the frames already in flight.
    parked_done: &RefCell<Vec<UploadDone>>,
    // v1.0.0-rc (FIX 2026-09-07, round X2 / F1): the index §43's advance gate is blocked on, or
    // `-1`. Read ONCE at the top of this step and threaded into BOTH of the things here that decide
    // by "is this explicit" — the heavy bound and the two evictions' `support::ExplicitSet`. Written
    // by `frame_control.rs` after the two browse steps, so this step reads the PREVIOUS tick's answer, which
    // is never late: a frame cannot land before the gate that waits for it has blocked, and the
    // block is re-evaluated on every tick of the browse. Same shape and the same `-1` sentinel as
    // `FastTier::hover_ask`, one tier down.
    det_awaited: &AtomicI64,
    roi_limits: (u32, f32),
) -> usize {
    // H7: compare-at-drain snapshot — used only for an EQUALITY check against the lander's stamp
    // (a mismatch just re-decodes). Relaxed is sound here; the accept-by-stamp Acquire/Release pairing
    // lives on the worker read + the develop-config bumps.
    let det_epoch_now = det_epoch.load(Ordering::Relaxed);
    // v1.0.0-rc (round X2 / F1): one read, one value for the whole step — the bound and the two
    // evictions must not answer from two different loads of the same mirror.
    let awaited = det_awaited.load(Ordering::Relaxed);
    // v0.8.178 (W4): last tick's carried frames come FIRST, so the bound never re-orders a tier's
    // landings; then the channel, exactly as before.
    let mut carried = parked_done.borrow_mut().drain(..).collect::<Vec<_>>().into_iter();
    let mut carry_out: Vec<UploadDone> = Vec::new();
    let mut heavy_drained = 0usize;
    // 2026-10-26 (round 2a re-check R3): previews the mode's limits released at an arrival this tick.
    let mut mode_released = 0usize;
    loop {
        let mut done = match carried.next() {
            Some(d) => d,
            None => match done_rx.try_recv() {
                Ok(d) => d,
                Err(_) => break,
            },
        };
        // v0.8.178 (W4): the bound, asked BEFORE the arm consumes the lander. Only the two HEAVY
        // classes are subject to it — a `Fast` or `Detail` landing is what pays the wrap + insert +
        // evict + L2 deposit. ROI tiles, the frosted backdrop and the failure markers fall straight
        // through to their arms on every tick whatever the gate says: an ROI tile IS the picture the
        // user is dragging, and a marker is bookkeeping, not bytes.
        if !done.relocate(gen_now,c) {
            release_upload(&done,gen_now,uploading_fast,det_uploading);
            continue;
        }
        let heavy = match &done {
            UploadDone::Fast { id, .. } | UploadDone::Detail { id, .. } => Some(*id),
            _ => None,
        };
        if let Some(id) = heavy {
            // v0.8.178 (W4 tail): `support::displayed_shot` — the one spelling, clamped like the
            // want-list build that asked for these frames in the first place.
            // v1.0.0-rc (round X2 / F1): …inside `support::detail_frame_explicit`, so the frame a
            // blocked always-sharp browse is waiting for is admitted here too and does not count
            // against the bound. This is what closes the 09-07 (b) residue the FB record left open
            // at this exact line: under `Park` an explicit frame could wait up to three ticks
            // (48 ms) behind speculative landers, because the bound asked the narrow predicate
            // while the two drain sites one tier down had already been widened.
            let explicit = support::detail_frame_explicit(
                id,
                support::displayed_shot(id, c, compare.get(), cmp_a_idx.get(), cmp_b_idx.get(), len),
                awaited,
            );
            if !support::drain_admits_heavy(gate, explicit, heavy_drained) {
                // HELD, NOT DROPPED — and held with its in-flight mark still set (that mark is
                // cleared inside the arm below, which this frame has not reached), so the prefetch
                // still sees it as in progress and nothing re-decodes it. Next tick takes it first.
                carry_out.push(done);
                continue;
            }
            if !explicit {
                heavy_drained += 1;
            }
        }
        match done {
            UploadDone::Fast { ticket: _, id, gen, w, h, blur, bw, bh, dim, sup, gamut, dst, prof_gen, turns, texture, rgba, l2: l2_dep } => {
                uploading_fast.borrow_mut().remove(&id);
                if gen != gen_now {
                    continue; // stale folder — the texture + Arcs just drop
                }
                if dst != cur_gamut {
                    continue; // output gamut switched mid-flight — a stale conversion must not
                              // enter the cache (a hit would keep showing it); re-decodes fresh
                }
                if dst == Gamut::Custom && prof_gen != falcon_color::custom_profile_gen() {
                    continue; // F3 (§5 defect #5): a Custom→Custom profile reload happened while this
                              // frame was in flight — the texture was CM-converted under the OLD profile
                              // but `dst==Custom` (data-less) passed the check above. `drop_developed_caches`
                              // cleared the cache; this in-flight lander would re-fill it with old-profile
                              // colours. Drop it (marker already cleared above) → re-decodes/re-uploads
                              // under the live profile next tick, exactly like the stale-gamut/turns guards.
                }
                if sup != cur_super && l2_dep.rendition() == crate::camera_view::Rendition::Main {
                    continue; // §57 fix: the fast TIER flipped (Sub↔Super) while this frame was in
                              // flight — it was decoded at the OLD tier and lands AFTER tier_flip
                              // cleared both caches. Drop it EXACTLY like the stale-gamut lander
                              // above: `uploading_fast` was already cleared (drain-removes-before-
                              // all-drops), the texture + Arcs drop here, and the index re-enters
                              // `wanted` next tick → re-decoded at the live tier (self-heals). Both
                              // tiers share one `dim` bucket, so this tag — not `dim` — discriminates.
                }
                if turns != rot.effective_from(id, false) {
                    continue; // v0.8.0: the display turns moved while this frame was in flight — the
                              // baked rotation is stale. Drop like a stale gamut: the marker was
                              // already cleared above, so the index re-enters `wanted` next tick and
                              // re-uploads at the live turns (FromRam/rotation-only when L2 holds it).
                              // v0.8.183 (W8): measured against THIS tier's own source. It asked the
                              // shared map, which the full-res tier also wrote — so on a RAW+JPG pair
                              // whose tags disagree this dropped a perfectly good frame, with its
                              // in-flight mark already cleared, i.e. straight back into `wanted`.
                }
                if dim == falcon_decode::PREVIEW_CACHE_DIM {
                    continue; // v0.8.102 (F9): the PREVIEW QUARANTINE, made true by construction. A
                              // frame lifted from a file's embedded preview is stamped
                              // `PREVIEW_CACHE_DIM` (= 0, outside the scrub-dim bucket alphabet), and
                              // `dim_satisfies` refuses it — but only at want-satisfaction and at
                              // `L2Store::get`. Both are READ paths, so before this line a preview
                              // lander was still INSERTED into the fast cache (which step_display
                              // filters on `turns` alone → it would present full-stage) and still
                              // DEPOSITED into L2 as an entry `get` can never return, i.e. dead bytes
                              // against the budget. Rejecting the stamp here — beside the gen/gamut/
                              // profile/tier/turns rejects, all of them the same "this lander no
                              // longer belongs in this tier" shape — is what makes "a preview-sourced
                              // frame can never be SERVED as a scrub frame" a property of the code
                              // rather than a sentence in three doc comments. Unreachable today (only
                              // `Lane::Thumb` produces `EmbeddedPreview`, and thumbs live in `Film`,
                              // which has no dim bucket) and free: a live fast want is clamped to
                              // SCRUB_DIM_MIN..adapt_max, so a legitimate lander is never 0, and a
                              // FromRam echo's dim came out of `get`, which already refused 0.
                }
                let rendition = l2_dep.rendition();
                if rendition.rough() && (cache.borrow().contains_key(&id)
                    || l2.borrow().browsing_entry(id, 0).is_some_and(|old| !old.rendition.rough())) {
                    continue;
                }
                let Ok(img) = import_texture(texture) else {
                    continue;
                };
                fast_uploads.set(fast_uploads.get() + 1); // perf: count uploads (thrash → churn)
                shot_gamut.borrow_mut().insert(id, gamut); // V2: cache the off-thread gamut probe
                // v0.7.7 (RAM L2): decide the deposit BEFORE the VRAM insert consumes `blur`.
                // Stage 3 dim-aware gate: deposit when the slot is empty OR holds a SMALLER-bucket
                // frame (the grow re-decode replaces the stale entry; bytes adjust in insert()).
                // A FromRam re-upload echoes its own entry's dim → equal → no-op, never byte churn;
                // an old-bucket frame that raced a grow deposits only if it beats what's stored.
                // v0.8.170 (ONE DECODE PER SHOT): the bucket the DEPOSIT is judged by is the
                // master's when this frame carries one — the whole point of carrying it. The master
                // was decoded for the FULL-RES tier's target, so its bucket is the larger of the two
                // and it satisfies both tiers by `dim_satisfies`; the scrub frame's own bucket
                // satisfies only the scrub tier. Depositing the master therefore serves the full-res
                // tier from RAM with no engine decode AND keeps the scrub tier exactly as well
                // served as it was, with no new rule in `L2Store`: the stage-3 gate below is the one
                // that has always been there, asked about a bigger number.
                //
                // v0.8.172 (G7 i): the VRAM insert below is NOT untouched in the near-stop window —
                // there the scrub frame IS the master and this cache holds up to ~26 % more bytes per
                // entry. Accepted: the budget is bytes, summed over the live cache and evicted
                // window-outward on the very next lines, so a bigger frame means a shallower cache
                // rather than an overrun. See `support::MasterFrame`'s own note.
                let l2_dim = support::l2_resident_bucket(&l2_dep, dim);
                // v0.8.172 (G1): …and WHETHER this deposit is the FULL-RES tier's own frame. Read
                // here, beside the bucket, from the same value — because the drain has no other way
                // to tell a one-decode master from an ordinary resident of the same size, gamut,
                // bucket and tier, and `l2::full_res_serves` refuses everything that cannot say so.
                let l2_master = support::l2_deposit_is_master(&l2_dep);
                // v0.8.173 (H5): …and WHICH develop-config token the resident is stamped with, which
                // for a master is the one its pool worker read when the decode was ADMITTED, not
                // this drain's live read. §4's "AT DEPOSIT" wording left a real window open — a
                // master decoded under one res-limit and landing after the user moved it would have
                // been stamped current and served above the new limit. See `l2_deposit_epoch`.
                let l2_epoch = support::l2_deposit_epoch(&l2_dep, det_epoch_now);
                let deposit = ram_l2 && (l2.borrow().deposit_wanted(id, l2_dim)
                    || l2.borrow().get(id, 0).is_some_and(|old| old.rendition != rendition));
                let l2_blur = if deposit { Some(blur.clone()) } else { None }; // Arc clone (pointer)
                let mut cache = cache.borrow_mut();
                // Stage 3: HashMap::insert REPLACES a stale same-id entry in place — its Image
                // (texture) drops here and the byte re-sum below accounts the new size; the stage
                // presents the replacement via step_display's dims_changed/key checks next tick.
                // v0.8.0: the texture was rotated at upload → the entry carries the ORIENTED dims
                // (display/aspect/byte-sum all read these); the L2 deposit below keeps the UNROTATED
                // `w`/`h` its bytes actually have. Same pixel count either way.
                //
                // v1.0.0-rc (FIX 2026-09-07, round X1 / F2): THE EXPLICIT SET, BUILT ONCE FOR BOTH
                // EVICTIONS OF THIS ARM. The VRAM cache's window-aware LRU below has asked it since
                // round 31; the RAM L2 deposit at the bottom of the arm asked NOTHING, so it took
                // the farthest entry from `c` — which IS the explicit far frame, by definition,
                // since being far is why it was fetched. Two evictions over one set, one predicate:
                // `support::ExplicitSet::holds`, constructed here rather than at either site so the
                // seven terms cannot drift apart (`the_two_evictions_ask_one_protection`).
                // v1.0.0-rc (round X2 / F1): the SEVENTH term is the awaited frame. The RAM resident
                // at `awaited` is what `step_prefetch_detail`'s RAM serve publishes into
                // `detail.cache`, which is the map the blocked advance gate reads — so evicting it
                // turns a 15–40 ms RAM serve into a whole full-res decode of the frame the browse is
                // stopped for. `set_ex` shadows nothing: the local below is the drain's own
                // per-frame explicit answer for the BOUND, and this is the eviction's SET.
                let set_ex = support::ExplicitSet::new(
                    c, compare.get(), cmp_a_idx.get(), cmp_b_idx.get(), len, hover_pin.get(),
                    awaited,
                );
                let protected = |i: usize| set_ex.holds(i);
                let (dw, dh) = if turns & 1 == 1 { (h, w) } else { (w, h) };
                cache.insert(id, FastEntry { rendition, img, w: dw, h: dh, blur, bw, bh, dim, turns });
                // v0.8.187 (Y1): the ONE production insert into the fast VRAM cache, so this is the
                // one place the arrival counter moves. A REPLACEMENT of the same id counts too (the
                // pixels changed — a grow re-decode, a re-orientation), which is exactly what a tile
                // showing that frame needs to hear.
                fast_gen.set(fast_gen.get().wrapping_add(1));
                // The cloud-only round (design 6): a photo on screen just landed, so viewing may have
                // downloaded it — `step_cloud_landed_with` re-checks its notes and tag this tick.
                if support::displayed_shot(id, c, compare.get(), cmp_a_idx.get(), cmp_b_idx.get(), len) {
                    film.cloud_landed.borrow_mut().push(id);
                }
                // The byte budget and the mode's count limit, window-aware, never a protected photo
                // (`evict_fast_window_aware`, the same body the per-tick retention below runs). In a
                // mode its releases are counted (re-check R3): on a mode-change tick this arrival can
                // do the whole reduction before the retention runs, which then finds nothing to do.
                // v1.0.0-rc (round X1 / F2): `protected` is built above the cache insert, because
                // the RAM L2 deposit at the end of this arm asks the SAME closure.
                mode_released += evict_at_arrival(&mut cache, c, eff_win.get(), fast_budget.get(), fast_keep_max, &protected, fast_keep_is_mode);
                // v0.7.7 (RAM L2): park the SOURCE bytes in RAM so this frame never re-decodes.
                // `rgba` moves in (zero copy); the blur Arc was cloned above. Anchor the symmetric
                // eviction on the current shot `c`; tag the frame's OWN decode-time bucket (`dim`)
                // so B3's shrink-keep + the stage-3 grow-replace rules stay honest even for frames
                // that raced a bucket flip. When off / already-satisfied, `l2_blur` is None and
                // `rgba` (with the unused blur clone) drops here — the byte-identical path.
                if let Some(l2_blur) = l2_blur {
                    // v0.8.170: the MASTER's bytes when there is one, the frame's own otherwise.
                    // Both are UNROTATED and both are in the file's own gamut — the master came off
                    // the same pool, on the same lane, through the same `Lane::Fast` door, and the
                    // pool colour-manages nothing — so the L2 contract ("L2 stores SOURCE-gamut
                    // pixels", main.rs) reads identically for either. The blur mip is the scrub
                    // frame's, deliberately: it is a 160 px BLUR SOURCE, its provenance is invisible
                    // by construction, and building a second one from the master would be a
                    // whole-frame read for a picture nobody will look at sharp.
                    let (rgba, w, h, dim) = support::l2_resident(l2_dep, rgba, w, h, dim);
                    l2.borrow_mut().insert(
                        id,
                        L2Entry {
                            rendition, rgba, w, h, blur: l2_blur, bw, bh, dim, gamut,
                            // v0.8.172 (G1): the two fields the full-res tier's consult reads,
                            // stamped for every deposit (master or not) so a later change to what
                            // "full-res" means can invalidate RAM serves without clearing a store
                            // the SCRUB tier is still being served from.
                            //
                            // v0.8.173 (H5): and the epoch is the DECODE's, carried here by the
                            // deposit itself — the drain's own read survives only for the ordinary
                            // frame, whose epoch nothing ever consults.
                            master: l2_master,
                            epoch: l2_epoch,
                        },
                        c,
                        // v1.0.0-rc (FIX 2026-09-07, round X1 / F2): the same closure the VRAM
                        // eviction above asks — one `protected`, built once at the top of this
                        // arm. Without it this deposit evicted the frame it had just made.
                        &protected,
                    );
                }
            }
            UploadDone::Detail { ticket: _, id, gen, epoch, w, h, ms, gpu, turns, texture, started, from_ram, paced, retained } => {
                // A full-resolution payload this arm does not keep (a folder left, a jump away, a turn, a failed
                // import, the RAM cache off) goes to the background freeing thread, never freed here.
                let mut retained = DevelopedLeftover(retained);
                if det_uploading.get() == Some(id) { det_uploading.set(None); }
                // v0.8.22: two orthogonal staleness tokens, checked together. `gen` (folder identity —
                // apply_scan bumps it on every folder swap) rejects a frame from a folder we've left;
                // `epoch` (det_epoch, the develop-CONFIG token — bumped on any output-gamut / res-limit /
                // RAW-mode / adaptive-cap change) rejects a frame developed under settings since changed.
                if gen != gen_now || epoch != det_epoch_now {
                    continue; // folder/develop-config moved on while uploading (B6)
                }
                // G2 (UI side): jumped away while the texture was in flight → drop, re-requestable
                // (det_sent was already cleared at dequeue). Never in compare.
                // Round 2b (review A1): the window's wider side, as the worker's own check.
                // A5: in steps along the lane (the folder's places with nothing pinned).
                if !compare.get() && crate::review_pin::current().steps(c, id).is_none_or(|d| d.abs() > det_reach as i64) {
                    continue;
                }
                if turns != rot.effective(id) {
                    continue; // v0.8.0: rotated mid-flight — drop; the detail tier re-requests
                              // through its normal path (det_uploading was cleared above).
                }
                // v0.8.168 (F6): the format lives in `support::publish_line`, which a row holds —
                // this line is parsed by every publish campaign and has already been changed and
                // reverted once. Byte-identical to the `format!` that stood here.
                log_event(&support::publish_line(id, started.elapsed().as_millis()));
                if let Ok(img) = import_texture(texture) {
                    // §43 + P1 (v0.7.5) — WHERE THE SUSTAINED-RATE MEASUREMENT USED TO BE MADE, and
                    // why it is only RECORDED here now (v0.8.124, R4). The EWMA used to fold the gap
                    // since the previous landing. But the cap it feeds (`effective_scrub_fps`)
                    // throttles the browse, and the browse is what pulls landings through, so while
                    // the cap binds that gap IS 1/ema by construction: `0.25*inst + 0.75*ema` with
                    // `inst <= ema` is monotone non-increasing, and the estimator was reading its own
                    // output back. v0.8.122's 0.5 s window hid it by rejecting every HEIC landing
                    // outright; v0.8.123 (I4) widened the window to 3.0 s so that lane could be
                    // learned at all — and that is exactly what CLOSED the loop, so a cap parked at
                    // ~1.1 fps could then only ever move down and a folder that opened on HEIC stayed
                    // throttled over its JPEGs for the session.
                    //
                    // So this tier now states one fact and draws no conclusion from it: shot `id`'s
                    // full-res was published at `now`. The §43 advance sites turn that into a rate,
                    // because only they know whether the browse actually WAITED for it — see
                    // `support::DetailPace` and `support::detail_fps_fold`.
                    // v0.8.172 (G11): …EXCEPT for a RAM serve, which is not production evidence. This
                    // probe's samples become `detail_fps` at the §43 advance sites, and that number
                    // is the app's estimate of how fast this folder's full-res tier can PRODUCE
                    // frames — it throttles the browse. A `DetailFromRam` publish paid no decode at
                    // all (the master was decoded once, for the scrub tier, some seconds earlier), so
                    // folding it in would teach the estimator that a saturated video engine had
                    // become fast and then pace the browse against a rate nothing can sustain.
                    //
                    // v0.8.173 (H12): the skip is not "this landing is not recorded", it is "this
                    // landing is not a PRODUCTION measurement". `last_land` keeps the previous
                    // decoded landing, so the next §43 step reads `BankAhead` and probes the cap
                    // gently UP — which is the true reading of a browse the RAM bank is ahead of.
                    //
                    // v0.8.183 (W2): …and the SECOND way a landing can fail to be a measurement,
                    // which is the v0.8.124 R4 lesson one hop over. R4 stopped this estimator
                    // reading its OWN output back; it did not stop it reading a different
                    // controller's throttle back, and since v0.8.176/178 there is one sitting
                    // directly in the measured interval. `PublishGate::Pace` holds a non-exempt
                    // full-res publish for 250 ms — a hard 4/second ceiling on the very tier §43
                    // displays from — and the frame a zoomed always-sharp browse blocks on is never
                    // exempt (`c`'s own full-res is cached by construction, so `c ∉ det_sent`, and
                    // `next ≠ c`). [D-V3, v1.0.0-rc round X2, 2026-09-07: that last clause was TRUE
                    // when it was written and is FALSE now, and it is corrected here rather than
                    // deleted, because it is the sentence that named the cause. The awaited frame IS
                    // exempt at both publish sites since round X2 — `support::detail_frame_explicit`
                    // over `support::detail_awaited_mirror` — so a §43 landing is no longer paced
                    // and the seed this guard defends against no longer arrives through the pace.
                    // What is kept, and what this `if` is still for, is the OTHER producer of a
                    // `paced` mark: a frame held on an earlier tick for a reason that is not the
                    // browse's (an ordinary speculative neighbour that came back through `parked`,
                    // and, since F2, a frame that met a full upload queue) reports an interval that
                    // is not the decoder's either. The guard is unchanged in bytes.] The blocked
                    // advance calls `note_hold()`, so the sample carries `held: true`, which is the
                    // one class allowed to LOWER the cap — and a pace-delayed window is `held` by
                    // construction, so v0.8.127's seed guard cannot refuse it either. One folder's
                    // first §43 hold could therefore seed the whole folder at ≈3.4 fps on a lane
                    // that sustains seven.
                    if support::landing_is_production_evidence(from_ram, paced) {
                        detail_pace.borrow_mut().note_landing(id, now);
                    }
                    // v0.8.0: oriented dims — the texture was rotated at upload.
                    let (dw, dh) = if turns & 1 == 1 { (h, w) } else { (w, h) };
                    detail.borrow_mut().insert(id, (img, dw, dh));
                    if let Some(frame) = retained.0.take_if(|_| ram_l2) {
                        let explicit = support::ExplicitSet::new(c, compare.get(), cmp_a_idx.get(), cmp_b_idx.get(),
                            len, hover_pin.get(), awaited);
                        l2.borrow_mut().insert_developed(id, frame, c, &|i| explicit.holds(i));
                    }
                    // v0.8.122 (M7): a GENUINE success landing — past every staleness guard, the
                    // texture imported, the frame in the cache. That is proof this file reads, so
                    // any thumb-failure latch it is wearing was a transient (AV / OneDrive) race
                    // and the strip may ask again. One index, no other state touched.
                    if heal_thumb_failure(id, &film.failed, &film.pending) {
                        log_event(&format!(
                            "thumb self-heal: #{id} decoded full-res, clearing its thumb-failure latch"
                        ));
                    }
                    // The cloud-only round (design 6): …and the same landing re-checks a photo on
                    // screen's cloud notes and tag (`step_cloud_landed_with`).
                    if support::displayed_shot(id, c, compare.get(), cmp_a_idx.get(), cmp_b_idx.get(), len) {
                        film.cloud_landed.borrow_mut().push(id);
                    }
                    let mut order = order.borrow_mut();
                    order.retain(|&x| x != id);
                    order.push_back(id);
                    // v0.8.178 (W4 tail 2): the eviction's own "on the screen" list, and it is the
                    // SAME predicate the publish gates and the drain bound ask — clamped. It was a
                    // hand-written unclamped copy, so after a rescan that shortens the folder the
                    // LIVE half (`cmp_b_idx.min(len - 1)`) was not protected and the LRU could evict
                    // the texture the user is looking at, while the tier that asked for it under the
                    // clamped spelling immediately re-requested a 48 MP decode of it.
                    let protected =
                        |i: usize| support::displayed_shot(i, c, compare.get(), cmp_a_idx.get(), cmp_b_idx.get(), len);
                    // E3: the count cap follows the budget CAPACITY (passed in — stable across
                    // idle↔motion), so idle-deepened frames aren't evicted the moment the prefetch
                    // window narrows on resume; the byte budget stays the real VRAM guard.
                    // 2026-10-26 (round 2a review R2): the byte budget is what the cache may RETAIN in
                    // the mode in effect (`det_retain_bytes`), not the card's whole budget — the same
                    // allowance the zoomed and settled windows are sized from.
                    evict_detail_lru(detail, &mut order, det_cache_cap, det_retain_bytes, &protected, sharp_window);
                }
                last_detail_ms.set(ms);
                last_detail_gpu.set(gpu);
            }
            UploadDone::Roi { r, texture } => {
                let displayed = if compare.get() {
                    [cmp_a_idx.get(), cmp_b_idx.get()].map(|i| i.min(len.saturating_sub(1)))
                } else { [c; 2] };
                let Some(at) = r.crop.place(bd.app, gen_now, cur_gamut, rot, displayed, compare.get(), roi_limits)
                    else { continue };
                let Ok(img) = import_texture(texture) else {
                    continue;
                };
                let bytes = r.w as u64 * r.h as u64 * 4;
                let Some(shot) = crate::identity::live_id(at) else { continue };
                let mut tiles = roi_tiles.borrow_mut();
                // At deep zoom even the next tile can be less than 0.004 of the photo
                // away. Do not let its upload replace the tile under the viewport.
                let eps = if compare.get() { ROI_EPS } else { f32::EPSILON };
                let same_rect = |t: &RoiTile| t.id == shot && t.turns == r.turns
                    && (t.u0 - r.u0).abs() < eps && (t.v0 - r.v0).abs() < eps
                    && (t.u1 - r.u1).abs() < eps && (t.v1 - r.v1).abs() < eps;
                let format = crate::roi::TileFormat { raw: r.crop.key.raw, sampling: r.sampling, source_dims: r.source_dims,
                    colour: support::cm_bake_key_of(r.gamut.to_i32(), r.prof_gen) };
                if tiles.iter().any(|t| same_rect(t) && t.format.raw == format.raw
                    && t.format.colour == format.colour && t.format.sampling > format.sampling) { continue; }
                tiles.retain(|t| !same_rect(t));
                tiles.push(RoiTile {
                    format,
                    timing: r.timing.map(|mut t| { t.landed = Some(Instant::now()); t }),
                    id: shot, u0: r.u0, v0: r.v0, u1: r.u1, v1: r.v1,
                    src_long: r.source_dims.0.max(r.source_dims.1), img, bytes, turns: r.turns,
                });
                evict_roi_tiles(
                    &mut tiles, roi_region, roi_detail_budget, compare, cmp_a_idx, cmp_b_idx, len, bytes,
                    bd.app, c, rot,
                );
            }
            // v0.8.128 (SEL-LAG P1): the frosted backdrop's canvas came back staged. The Image wrap
            // is the cheap half that has to be on this thread; the 31.1 ms create+write already
            // happened on the upload thread. The key is promoted from `pending` HERE, so a job that
            // was dropped or panicked leaves the gate OPEN and the next tick simply rebuilds.
            UploadDone::Backdrop { texture, region } => {
                bd.inflight.set(false);
                let mut k = bd.key.borrow_mut();
                if !k.lands(bd.app.get_glass_on()) {
                    // Glass trial, closing step: composed before a pause (`BackdropKey::lands`); the texture
                    // drops here and nothing is promoted (`pending` is already None).
                } else if let Ok(img) = import_texture(texture) {
                    if let Some(r) = region {
                        bd.app.set_menu_blur_x(r.x); bd.app.set_menu_blur_y(r.y);
                        bd.app.set_menu_blur_w(r.w); bd.app.set_menu_blur_h(r.h);
                        bd.app.set_menu_backdrop(img);
                        bd.app.set_menu_blur_ready(k.pending.is_some());
                    } else { bd.app.set_blur_backdrop(img); }
                    // Promote. `take()` matters: an invalidator that fired while this canvas was in
                    // flight already cleared `pending`, so this promotes None and the next tick
                    // rebuilds — which is exactly the 180°-rotate case `BackdropKey` documents.
                    k.shown = k.pending.take();
                    bd.rebuilds.set(bd.rebuilds.get() + 1); // P5: observability for the scrub-gate
                } else {
                    // The import failed (a device loss mid-flight). Drop the parked key too, or the
                    // gate would be closed against a backdrop that was never published.
                    k.pending = None;
                }
            }
            UploadDone::Failed { ticket: _, fast_id, detail_id, backdrop, fatal } => {
                if let Some(id) = fast_id {
                    uploading_fast.borrow_mut().remove(&id);
                }
                if detail_id.is_some() && detail_id == det_uploading.get() {
                    det_uploading.set(None);
                }
                // v0.8.183 (W6): …and a FATAL failure is recorded, so the id is asked once rather
                // than forever. Clearing the marks without latching is the class-B drop this round
                // hunts: the asker's `find` skips only cached / failed / uploading / sent, so the
                // id was back in `wanted` on the very next tick and a payload-dependent panic
                // repeated with the same bytes down the same code path. The keys and the un-set set
                // are the decode side's own — `(gen, idx)` for the fast tier, the folder-scoped set
                // for the detail tier, cleared by a folder swap, the user's retry tap, or the cloud
                // sweep.
                let (latch_fast, latch_detail) =
                    support::upload_failed_latches(fatal, fast_id, detail_id);
                if let Some(id) = latch_fast {
                    fast_failed.lock().unwrap_or_else(|p| p.into_inner()).insert((gen_now, id));
                }
                if let Some(id) = latch_detail {
                    det_failed.borrow_mut().insert(id);
                }
                if backdrop {
                    // Clear BOTH, or the frosted glass wedges at whatever it last showed: the latch
                    // would keep the submit gate shut and the parked key would keep the rebuild gate
                    // shut. Next tick re-composes from scratch.
                    bd.inflight.set(false);
                    bd.key.borrow_mut().pending = None;
                }
            }
            // B4: a benchmark upload probe finished. Its ms already went back to the benchmark
            // worker via the job's private reply channel — nothing to publish here.
            UploadDone::BenchProbe => {}
        }
    }
    // v0.8.178 (W4): whatever the bound held goes back, in arrival order, for the next tick's head.
    // A plain assignment, not an append: `carried` was drained empty at the top, so anything still
    // owed is in `carry_out` already.
    *parked_done.borrow_mut() = carry_out;
    // 2026-10-26 (round 2a review R1, R2): …and both caches keep to the mode in effect on a tick with
    // no landing at all. A mode change narrows them over a cache that is already warm, and no insert
    // would ever revisit it. Returns every preview the mode's limits released this tick, at an arrival
    // or here, so the tick can have the panels that are not refreshing let go of them too (re-check R3,
    // `background_memory::release_after_trim`).
    let trimmed = step_cache_retention(
        c, len, compare, cmp_a_idx, cmp_b_idx, hover_pin, awaited, cache, eff_win, fast_budget,
        fast_keep_max, fast_gen, detail, order, det_cache_cap, det_retain_bytes, sharp_window,
    );
    mode_released + trimmed
}

/// Evict oldest first under the request step's allowance. In the single view, the tile that
/// covers a pan can land before the overlay switches to it, so give it first claim on the cache.
fn evict_roi_tiles(
    tiles: &mut Vec<RoiTile>,
    roi_region: &RefCell<Option<RegionState>>,
    roi_detail_budget: u64,
    compare: &Cell<bool>,
    cmp_a_idx: &Cell<usize>,
    cmp_b_idx: &Cell<usize>,
    len: usize,
    bytes: u64,
    app: &MainWindow,
    current: usize,
    rot: &RotState,
) {
    let mut total: u64 = tiles.iter().map(|t| t.bytes).sum();
    let budget = roi_budget(roi_detail_budget, ROI_BUDGET_GROWTH.with(Cell::get));
    if total <= budget || tiles.len() <= 1 {
        return;
    }

    let needed = if !compare.get() && app.get_photo_view_shown() && app.get_roi_hi_res() {
        visible_fraction(app.get_img_x(), app.get_img_y(), app.get_img_w(), app.get_img_h(), stage_draw_area(app))
            .and_then(|view| best_single_tile(tiles, crate::identity::live_id(current), rot.effective(current), view))
            .and_then(|chosen| tiles.iter().position(|tile| std::ptr::eq(tile, chosen)))
    } else {
        None
    };
    // The published overlay may still hold the previous tile. Keep it if it fits alongside
    // the one the view needs, with only the existing single-tile exception for an oversized crop.
    let room_for_shown = needed.map(|i| budget.saturating_sub(tiles[i].bytes));
    let reduced = roi_detail_budget < ROI_TILE_BYTES;
    let compare_ids = (reduced && compare.get() && len > 0).then(|| [
        crate::identity::live_id(cmp_a_idx.get().min(len - 1)),
        crate::identity::live_id(cmp_b_idx.get().min(len - 1)),
    ]);
    let roi_region = roi_region.borrow();
    let mut i = 0;
    let mut original_index = 0;
    while total > budget && tiles.len() > 1 && i < tiles.len() {
        let shown = matches!(roi_region.as_ref(), Some(rg)
            if crate::identity::live_id(rg.id) == Some(tiles[i].id)
            && room_for_shown.is_none_or(|room| rg.src_long == tiles[i].src_long && tiles[i].bytes <= room)
            && (rg.u0 - tiles[i].u0).abs() < 1e-4 && (rg.v0 - tiles[i].v0).abs() < 1e-4
            && (rg.u1 - tiles[i].u1).abs() < 1e-4 && (rg.v1 - tiles[i].v1).abs() < 1e-4);
        // Compare requests one visible tile per half. Keep both arrivals even when
        // their combined size exceeds the allowance; older crops still evict normally.
        let newest_for_half = compare_ids.is_some_and(|ids| ids.contains(&Some(tiles[i].id))
            && tiles[i + 1..].iter().all(|later| later.id != tiles[i].id));
        let oversized_arrival = needed.is_none() && reduced && i + 1 == tiles.len() && bytes > budget;
        if needed == Some(original_index) || shown || newest_for_half || oversized_arrival {
            i += 1;
        } else {
            total -= tiles.remove(i).bytes;
        }
        original_index += 1;
    }
}

/// 2026-10-26 (round 2a review R1): how many previews one tick's retention may release. A mode change
/// from a warm Performance cache can owe a hundred evictions at once (150 → Balanced's 55 or Power
/// saver's 35); spread over a few ticks they cost nothing a frame can see.
pub(crate) const FAST_RETENTION_TRIM_PER_TICK: usize = 8;

/// 2026-10-26 (round 2a review R1, R2): **RETENTION WITHOUT AN UPLOAD.** The two evictions used to
/// run only where a frame lands, so a limit that narrowed over an already warm cache — the mode's
/// kept window after a switch to Balanced or Power saver, the mode's sharp-photo allowance on the
/// first zoomed tick — released nothing until something new arrived, which in a settled browse is
/// never. Called once per tick at the end of `step_upload_drain`, after every landing, with the same
/// protections as the landings' own evictions: the fast tier's `support::ExplicitSet` (the photo on
/// screen, both Compare halves, the hovered Review tile, the awaited frame) and the detail tier's
/// `support::displayed_shot`.
///
/// The fast trim fires on the COUNT limit only (the byte budget has always been enforced at the
/// insert) and releases at most `FAST_RETENTION_TRIM_PER_TICK` previews a tick. The detail trim runs
/// the landing's own LRU against `det_retain_bytes` and `det_cache_cap`.
///
/// **A RELEASED PREVIEW IS ALSO LET GO BY THE PANELS** (re-check R3). The grid, the filmstrip and the
/// Review panel show a cached preview as the stopgap while a thumbnail is out (`lookup_thumb`), and
/// each row holds its own handle to that texture. So a trim that released anything bumps `fast_gen`
/// once, the key every refreshing tile feed rebuilds on (as the X4 sweep and `release_to` do), and
/// returns the count, which the tick hands to `background_memory::release_after_trim` for the
/// panels that cannot rebuild: a closed Review panel and a grid hidden by immersive mode.
///
/// FALSIFIER (L28): return before the fast trim and
/// `a_mode_change_trims_a_warm_preview_cache_without_waiting_for_an_upload` keeps all 123 previews;
/// pass the card budget instead of `det_retain_bytes` to the detail trim and
/// `the_sharp_photo_cache_keeps_to_the_mode_allowance_and_asks_only_for_what_can_stay` keeps 1.5 GB
/// in Power saver.
pub(crate) fn step_cache_retention(
    c: usize,
    len: usize,
    compare: &Cell<bool>,
    cmp_a_idx: &Cell<usize>,
    cmp_b_idx: &Cell<usize>,
    hover_pin: &Cell<Option<usize>>,
    awaited: i64,
    cache: &RefCell<FastCache>,
    eff_win: &Cell<(usize, usize)>,
    fast_budget: &Cell<u64>,
    fast_keep_max: usize,
    fast_gen: &Cell<u64>,
    detail: &RefCell<DetailCache>,
    order: &RefCell<crate::identity::ShotQueue>,
    det_cache_cap: usize,
    det_retain_bytes: u64,
    sharp_window: Option<&render_prefetch::SharpWindow>,
) -> usize {
    let released = {
        let mut cache = cache.borrow_mut();
        if cache.len() > fast_keep_max {
            let set_ex = support::ExplicitSet::new(
                c, compare.get(), cmp_a_idx.get(), cmp_b_idx.get(), len, hover_pin.get(),
                awaited,
            );
            evict_fast_window_aware(
                &mut cache, c, eff_win.get(), fast_budget.get(), fast_keep_max, &|i: usize| set_ex.holds(i),
                FAST_RETENTION_TRIM_PER_TICK,
            )
        } else {
            0
        }
    };
    // Once for the sweep, not once per eviction (the X4 rule).
    if released > 0 {
        fast_gen.set(fast_gen.get().wrapping_add(1));
    }
    let mut order = order.borrow_mut();
    evict_detail_lru(detail, &mut order, det_cache_cap, det_retain_bytes, &|i: usize| {
        support::displayed_shot(i, c, compare.get(), cmp_a_idx.get(), cmp_b_idx.get(), len)
    }, sharp_window);
    released
}

/// 2026-10-26 (round 2a re-check R3): **THE ARRIVAL'S EVICTION, AND HOW MANY OF ITS RELEASES ARE THE
/// MODE'S.** The arrival in `step_upload_drain` (`UploadDone::Fast`) evicts to the byte budget and the
/// count limit through `evict_fast_window_aware`. Under a mode's count limit (`keep_is_mode`) every
/// preview it releases is the mode's to report — on the tick the mode changes, this arrival can take
/// the cache all the way down before `step_cache_retention` runs, which then reports nothing — so the
/// count is returned for the drain's total. In Performance it releases the same previews and reports
/// none, as before round 2a.
///
/// FALSIFIER (L28): return 0 here and
/// `a_mode_trim_is_let_go_by_open_feeds_and_hidden_panels`'s arrival row keeps the hidden rows.
pub(crate) fn evict_at_arrival(
    cache: &mut FastCache,
    c: usize,
    win: (usize, usize),
    budget: u64,
    keep_max: usize,
    protected: &dyn Fn(usize) -> bool,
    keep_is_mode: bool,
) -> usize {
    let released = evict_fast_window_aware(cache, c, win, budget, keep_max, protected, usize::MAX);
    if keep_is_mode {
        released
    } else {
        0
    }
}

/// **THE FAST CACHE'S WINDOW-AWARE EVICTION** — one body for its two callers, the insert in
/// `step_upload_drain` (`UploadDone::Fast`) and the per-tick `step_cache_retention`. Evicts until the
/// cache is within both the byte `budget` and the count limit `keep_max`, never a `protected` photo,
/// at most `max_evictions` at a time. Returns how many it released.
///
/// Evict WINDOW-AWARE (v0.3.56 churn root-cause), never the on-screen frame. The old key — raw
/// |i − c| — deadlocked against the ASYMMETRIC prefetch window (105 ahead / 35 behind): after a scrub,
/// the stale behind-trail at distance 36–105 was numerically CLOSER than the still-wanted far-ahead
/// edge at 76–105, so a full cache evicted the frame just inserted for the window edge instead of the
/// trail → insert/evict/re-decode PING-PONG that never converged (measured: idle pool pinned at 20–60
/// dec/s forever; at 39 MB frames the destroy firehose behind the idle VRAM OOMs; pf-diag showed
/// wanted stuck at the ahead edge for 10+ s). Rank instead by how far OUTSIDE the effective window a
/// frame sits (inside = 0), tie-broken by raw distance — the trail drains first and the window
/// converges to a stable, idle cache. Inside the window a temporary camera picture goes before an
/// ordinary preview; outside it, temporary or not makes no difference.
///
/// v0.8.183 (W1 rider, AUDIT_2026-08-13 Y1): the on-screen exemption is `support::displayed_shot`,
/// the ninth site to use the one spelling — this LRU was still asking `i != c`, which in compare
/// protects only the FOCUSED half. `outside_then_dist` scores the other half maximally outside the
/// window (`c` tracks the focused one, so its twin can sit hundreds of indices away), making it the
/// FIRST thing evicted the moment the byte budget binds — and nothing re-asks it, because this tier's
/// want set is `lo..=hi` around `c` and `displayed()` there is an exemption from the hold, never an
/// addition. It self-heals today only because `step_compare_feed` prefers the DETAIL frame, which is
/// a property of another tier rather than of this one.
/// v1.0.0-rc (queue item 31, §3.C.2): …OR the Review tile the pointer is resting on. Its frame was
/// fetched BECAUSE it is outside the window, so `outside_then_dist` scores it maximally evictable and
/// the very next over-budget insert would take it back — the fetch/evict ping-pong this key exists to
/// prevent, arriving through a new door. ONE spelling of the whole exemption, at the callers, beside
/// `displayed_shot`; `fast.hover_pin` is `None` whenever nothing is shown, so the frame is ordinary
/// again the moment the pointer moves.
pub(crate) fn evict_fast_window_aware(
    cache: &mut FastCache,
    c: usize,
    (pa, pb): (usize, usize),
    budget: u64,
    keep_max: usize,
    protected: &dyn Fn(usize) -> bool,
    max_evictions: usize,
) -> usize {
    let mut bytes: u64 = cache.values().map(|e| e.w as u64 * e.h as u64 * 4).sum();
    if bytes <= budget && cache.len() <= keep_max {
        return 0;
    }
    // A5: outside the window ALONG THE LANE. With nothing pinned the steps from `c` are the folder's
    // places (`i - c`), as before. With the Review panel's pin on they are counted along the pinned
    // list, so the list's photos round the photo on screen are kept however far apart they are in the
    // folder, and a photo that is not on the list (no step reaches it) goes before any that is.
    let order = crate::review_pin::current();
    let outside_then_dist = |i: usize| -> (usize, usize) {
        let Some(steps) = order.steps(c, i) else {
            return (crate::review_pin::FAR, crate::review_pin::FAR.saturating_add(i.abs_diff(c)));
        };
        let (dist, allow) = if steps >= 0 { (steps as usize, pa) } else { (steps.unsigned_abs() as usize, pb) };
        (dist.saturating_sub(allow), dist)
    };
    // The order of release (8 December 2026, the stall after a step back): first every photo OUTSIDE
    // the window, farthest outside first, temporary or not; then the photos inside it, a temporary
    // camera picture first, then farthest first. So a picture that has just arrived inside the window
    // is never released to keep a stale one outside it. Ranking temporary pictures first everywhere
    // released a camera picture that arrived inside the window at once while the cache sat at its
    // count limit, and the RAM store served it again every tick.
    let release_rank = |i: usize| {
        let (outside, dist) = outside_then_dist(i);
        (outside > 0, outside == 0 && cache[&i].rendition.temporary(), outside, dist)
    };
    let mut idxs: Vec<usize> = cache.keys().collect();
    idxs.sort_by_key(|&i| std::cmp::Reverse(release_rank(i)));
    let mut evicted = 0;
    for i in idxs {
        if (bytes <= budget && cache.len() <= keep_max) || evicted >= max_evictions {
            break;
        }
        if !protected(i) {
            if let Some(e) = cache.remove(&i) {
                bytes = bytes.saturating_sub(e.w as u64 * e.h as u64 * 4);
                evicted += 1;
            }
        }
    }
    evicted
}

/// **THE FULL-RESOLUTION CACHE'S LRU EVICTION** — one body for the landing in `step_upload_drain`
/// (`UploadDone::Detail`) and the per-tick `step_cache_retention`. While zoomed, release the oldest
/// outside the target window first. Otherwise release oldest first, until the cache is
/// within the count cap `cap` and the byte `budget`; a `protected` (on-screen) frame is rotated to the
/// back instead, and when only protected frames remain the loop stops, so the photo the user is
/// looking at survives any budget.
pub(crate) fn evict_detail_lru(
    detail: &RefCell<DetailCache>,
    order: &mut crate::identity::ShotQueue,
    cap: usize,
    budget: u64,
    protected: &dyn Fn(usize) -> bool,
    sharp_window: Option<&render_prefetch::SharpWindow>,
) {
    let detail_bytes =
        || -> u64 { detail.borrow().values().map(|(_, w, h)| *w as u64 * *h as u64 * 4).sum() };
    while order.len() > cap || detail_bytes() > budget {
        if let Some(window) = sharp_window {
            if let Some(victim) = order.remove_first_matching(|i| !window.contains(i) && !protected(i)) {
                detail.borrow_mut().remove(&victim);
                continue;
            }
        }
        // The queue holds photos in the order they arrived; "is it on screen" is asked of each
        // photo's place in the list on screen.
        let n_protected = order.count_places(protected);
        if order.len() <= n_protected {
            break; // nothing evictable left (only on-screen frames remain)
        }
        match order.front() {
            Some(front) if protected(front) => order.rotate_front_to_back(),
            Some(front) => {
                order.pop_front();
                detail.borrow_mut().remove(&front);
            }
            None => break,
        }
    }
}

/// 3) hand ONE dequeue-validated full-res frame to the UPLOAD THREAD (U1). All the dequeue guards
///    (gen/epoch, skipped-marker, failed-latch, jump-away, duplicate) stay HERE; the 179 MB staging
///    memcpy that used to need 16 MB row-banding + turn alternation happens on the upload thread.
///    Publish (Image wrap + cache insert + eviction) happens in `step_upload_drain`, which re-checks
///    staleness at landing. `det_uploading` marks the in-flight id so the prefetch doesn't re-request.
pub(crate) fn step_upload_detail(
    c: usize,
    // v0.8.178 (W4 tail): the folder length + the two compare halves, read for ONE thing — this
    // step's publish gate asks `support::displayed_shot`, the same clamped spelling the tier's own
    // want-list build and the drain's bound ask (see the gate below).
    len: usize,
    gen_now: u64,
    // Round 2b (review A1): the jump-away radius, `support::detail_jump_radius` of the window.
    det_reach: usize,
    det_rx: &Receiver<Detail>,
    det_epoch: &AtomicU64,
    gpu_ready: bool,
    // v0.8.30 (§64): the detail-tier subsystem — this fn reads `detail.cache` (the on-screen dedupe),
    // `detail.failed` (the w=0 decode-failure latch), and `detail.uploading` (the single in-flight slot).
    // Was three separate &-params (detail, det_failed, det_uploading).
    detail: &DetailTier,
    compare: &Cell<bool>,
    cmp_a_idx: &Cell<usize>,
    cmp_b_idx: &Cell<usize>,
    det_sent: &RefCell<HashSet<usize>>,
    upload_tx: &std::sync::mpsc::SyncSender<UploadJob>,
    // v0.8.0: caches the detail tier's base (raw-aware) + composes its display turns at send.
    rot: &RotState,
    // v0.8.157 (§4, owner ruling 1): the Settings sheet is open and the throttle is armed.
    // v0.8.176 (W2): …OR the user interacted recently. One composed answer from the caller.
    // v0.8.178 (W4): …and that answer has THREE values now, not two — `Full` / `Pace` / `Park`. The
    // bool could not say "hold this frame outright", which is what the owner's two reported gestures
    // need (see `publish_gate::speculative_publish_arm`). L42: the param is the gate, so it is named for
    // the gate.
    gate: support::PublishGate,
    // …and when the last full-res publish went out. `None` = never. Stamped by this step alone.
    last_publish: &Cell<Option<Instant>>,
    // v0.8.160 (P4/U5): the ONE frame held back by the pace, if any. Owned by this step alone: it
    // is filled at the publish gate and emptied by the next tick's re-validation.
    parked: &RefCell<Option<Detail>>,
    // v0.8.183 (W8): the develop mode, read for ONE thing — which slot this tier's base orientation
    // belongs in. In RAW mode the worker read the RAW's own metadata; the finished image's tag is a
    // different fact about a different file, and the thumb/fast tiers own that one.
    raw_mode: bool,
    // The decoded copy requested by the active sharp browse, or the frame already blocking advance.
    awaited: i64,
    now: Instant,
) {
    // H7: compare-at-drain snapshot (equality check only) — Relaxed is sound; see step_upload_fast.
    let det_epoch_now = det_epoch.load(Ordering::Relaxed);
    if !gpu_ready || detail.uploading.get().is_some() {
        return; // no device yet, or a frame is already in flight (single-flight, like the worker)
    }
    // ── v0.8.157 (§4): PACE THE SPECULATIVE PUBLISHES WHILE THE SETTINGS SHEET IS OPEN ──────────
    //
    // A publish is where a decoded master crosses to the U1 upload thread, which stages it on
    // **Slint's own Device+Queue** (captured at `RenderingSetup`) — ~195 MB for a 48 MP HEIC. That
    // is the renderer's own queue, and the Settings scroll is trying to present from it.
    // `SETTINGS_PUBLISH_PACE_MS` caps those to ~4 a second while the sheet is open.
    //
    // v0.8.167 (audit): the old sentence ended "plus a second ~195 MB allocation and a full-screen
    // pass for a rotated one", which described the pre-v0.8.165 world. The second texture belongs
    // to `create_texture_cm`, and a hardware-lane HEIC no longer reaches it: its colour is applied
    // on the ASSEMBLY device inside the finish pass, and its EXIF quarter-turn is consumed there
    // too (`decoder_consumed_turns_at`), so it arrives display-ready at `turns == 0` and takes the
    // plain staging write. A manual rotate still buys the pass — the pacing argument is unchanged
    // either way, because one 195 MB copy on the renderer's queue is already the thing being paced.
    //
    // THE DISPLAYED SHOT IS NEVER PACED. `det_sent` holds `c` from the request until its result is
    // dequeued, so "the user is waiting on their own frame" is a fact this step can read without
    // touching the channel — and while it is true the drain runs unthrottled. Only a window in which
    // nothing is outstanding for `c` can be paced, and everything drained in it is speculation by
    // construction.
    //
    // NOTHING IS DISCARDED. The frames stay in `det_rx` and land on a later tick — the same
    // park-in-the-channel the single-flight guard directly above has always done. That matters: the
    // decode is already paid for, and dropping it would trade a 250 ms delay for a re-decode.
    //
    // L43 — WHAT UN-SETS IT: closing the Settings sheet (the term is re-read every tick), or
    // `FALCON_SETTINGS_THROTTLE=0`. There is no latch, no timer and no hysteresis; a close on the
    // very next tick publishes on that tick.
    //
    // ── v0.8.160 (P4/U5): THE PACE GATES THE PUBLISH, NOT THE DRAIN. ────────────────────────────
    // v0.8.157 put this test above the loop as a `return`, which also deferred everything the loop
    // does that is NOT a publish: `det_sent` bookkeeping (an id stays "outstanding" for up to
    // 250 ms after its result is in hand) and the `w == 0` FAILURE MARKER (a shot the pipeline has
    // given up on keeps being asked for). Those are now drained on every tick. The publish decision
    // itself is unchanged, and so is "nothing is discarded": a frame that reaches the gate is
    // PARKED whole — with its id put back into `det_sent`, so the prefetch cannot re-request a
    // decode that is sitting in this hand — and re-validated from the top of the loop next tick.
    // (Scope note: the 250 ms constant and the backlog design are the escalated engineering round's,
    // not this wave's.)
    // v0.8.172 (G9): the three terms live in `support::full_res_publish_paced` now, because the RAM
    // serve in `step_prefetch_detail` has to ask the SAME question and a second hand-written copy of
    // a pacing rule is a pacing rule with two answers.
    //
    // ── v0.8.178 (W4): …AND THE PACE HAS A THIRD STATE, WHICH USES THIS SAME MACHINERY ───────────
    // `Park` is `Pace` with an infinite constant: the frame is held at exactly this gate, by exactly
    // the `parked` + `det_sent` mechanism P4 built for the 250 ms case ("held, not dropped"), and
    // re-validated from the top of this loop next tick. Nothing below changed shape — what changed is
    // that the answer can now be "not this tick, and not on a timer either: when the hand comes off
    // the app".
    //
    // ── v0.8.178 (W4 TAIL): AND THE EXEMPTION IS PER-FRAME, BECAUSE COMPARE HAS TWO OF THEM ──────
    // The WHOLE-TICK term is v0.8.157's and it is read ONCE, above the loop, exactly as it always
    // has been — it is a fact about what the user is waiting on, not about the frame in hand, and it
    // must be read BEFORE the loop's own `det_sent.remove(&dt.id)` can make it false for that very
    // frame. What it cannot say is COMPARE: half B is on the screen, is asked for on every settle
    // like `c`, and is exempt from the dispatch hold in `render_prefetch::step_prefetch_detail` — but it is not `c`, so
    // nothing here exempted it and a compare pan (which stamps the input clock ⇒ `Park`) left its
    // landed 48 MP frame sitting in `parked` for the whole gesture. `support::displayed_shot` is the
    // one spelling all four holding sites ask now, and it is OR-ed in per frame, so it feeds the
    // `Pace` arm and the `Park` arm alike.
    //
    // ── v0.8.178 (W4 TAIL 2): …AND THE WHOLE-TICK BYPASS IS SYMMETRIC WITH IT ────────────────────
    // A per-frame exemption only helps the frame the step is LOOKING at, and a displayed frame can
    // arrive BEHIND a parked one: rotate mid-gesture, the drain's `turns` guard drops the half's
    // texture, the half is re-dispatched (exempt at the ask site) and its result queues behind the
    // speculative frame already in `parked`. Each tick the step takes that head, re-parks it and
    // `break`s — so the half is never examined at all, for the gesture plus the park window. The
    // bypass that exists for exactly this case (v0.8.157: "while the user is waiting on their own
    // frame nothing is paced THIS TICK", which is also what stops the parked head blocking `c`'s own
    // frame in the channel) was spelled `contains(&c)` and could not see a half. It asks the same
    // `displayed_shot` over the whole outstanding set now.
    //
    // BYTE-IDENTICAL OUTSIDE COMPARE: with `compare` false, `displayed_shot(i, c, false, ..)` IS
    // `i == c`, so `any(..)` over `det_sent` is `det_sent.contains(&c)` and nothing moves. And it is
    // deliberately the DISPLAYED set, not "any outstanding decode" — a speculative neighbour's ask
    // lifting the pace for the tick would be the park switched off by the speculation it holds.
    let tick_exempt = det_sent.borrow().iter().any(|&i| {
        support::displayed_shot(i, c, compare.get(), cmp_a_idx.get(), cmp_b_idx.get(), len)
    });
    let mut carried = parked.borrow_mut().take();
    loop {
        // v0.8.183 (W2): THE MARK IS THE PARK. `parked` is filled at exactly TWO places now — the
        // `held` branch below, and (v1.0.0-rc, round X2 / F2) the full-upload-queue arm at the very
        // bottom, which does the identical bookkeeping — so a frame arriving from `carried` is
        // precisely a frame this step withheld on an earlier tick. It rides to the drain as
        // `UploadJob::Detail { paced }` and keeps that landing out of `detail_fps`: the interval it
        // would report is not the DECODER's, whichever of the two held it — the pace's 250 ms, or a
        // tick of upload-thread backpressure — and a §43 browse blocked on it would otherwise bank
        // that period as the lane's speed. [D-V3, round X2: this line said "exactly one place"; F2
        // added the second and the sentence is corrected rather than left standing beside its
        // disproof. `the_detail_park_is_filled_at_exactly_two_places` is the census that counts
        // them.]
        let (mut dt, paced) = match carried.take() {
            Some(d) => (d, true),
            None => match det_rx.try_recv() {
                Ok(d) => (d, false),
                Err(_) => break,
            },
        };
        if let Some((_,at)) = dt.ticket.destination(dt.gen,dt.id).filter(|(g,_)| *g == gen_now) {
            det_sent.borrow_mut().remove(&at);
        }
        let Some(at) = dt.ticket.publish(dt.gen,dt.id,gen_now,c) else { continue };
        dt.id = at;
        dt.gen = gen_now;
        if dt.epoch != det_epoch_now {
            continue; // detail from a folder we left, or a stale RAW-develop mode (B6)
        }
        // A cancellation can run again. A memory miss or changed input waits for
        // a new visit or rendition. Only a real failure sets the broken-file latch.
        if dt.skipped.is_some() || dt.w == 0 || dt.h == 0 {
            if let Some(reason @ (falcon_decode::DecodeError::Oom | falcon_decode::DecodeError::Changed)) = dt.skipped {
                detail.refused.borrow_mut().insert((dt.id, dt.epoch), reason);
            }
            if support::detail_marks_failure(dt.w, dt.h, dt.skipped.is_some()) {
                detail.failed.borrow_mut().insert(dt.id); // decode failed — stop retrying it
            }
            continue;
        }
        // G2 (UI side): a DECODED result the user jumped away from is discarded before it can
        // occupy the upload slot — else the landed shot's own detail queues behind a string of
        // stale publishes. Same distance rule as the worker; re-requestable.
        // A5: in steps along the lane (the folder's places with nothing pinned).
        if !compare.get() && crate::review_pin::current().steps(c, dt.id).is_none_or(|d| d.abs() > det_reach as i64) {
            continue;
        }
        if detail.cache.borrow().contains_key(&dt.id) {
            continue; // duplicate decode (raced the upload window) — already on screen
        }
        // v1.0.0-rc (FIX 2026-09-07, round X2 / F1): the per-frame exemption is
        // `support::detail_frame_explicit` — the on-screen set OR the frame a blocked always-sharp
        // browse is waiting for. `tick_exempt` (the whole-tick "the user is waiting on their own
        // frame" bypass) is unchanged and cannot reach this case by construction: the browse only
        // landed on `c` because `c`'s full-res was already cached, so `c` is never in `det_sent`
        // when the gate is blocked on `c ± 1`. WHICH LEAVES ONE RESIDUE, recorded with its number
        // rather than closed (the narrow verifier of round X2, 09-08, Y2 — its headless probe drove
        // it): this loop takes `carried` FIRST, re-parks a held SPECULATIVE head, and `break`s, so
        // the awaited frame behind that head in `det_rx` is not reached this tick and the per-frame
        // exemption below is never asked about it. The first landing after a pause therefore still
        // pays up to the pace's REMAINING window — ≤ 250 ms under `Pace`, the rest of the gesture
        // under `Park` — ONCE, and only when a neighbour was paced and parked during the pause
        // (inside the 200 ms motion window or the 3 000 ms zoom tail); every landing after it is
        // unpaced. Closing it is a `continue` past a held head (or `tick_exempt` widened to the
        // awaited frame) — a small fix of its own, queued, not slipped into a documentation tail.
        let held = support::full_res_publish_held(
            gate,
            tick_exempt
                || support::detail_frame_explicit(
                    dt.id,
                    support::displayed_shot(
                        dt.id, c, compare.get(), cmp_a_idx.get(), cmp_b_idx.get(), len,
                    ),
                    awaited,
                ),
            last_publish.get().map(|prev| now.duration_since(prev)),
        );
        if held {
            // v0.8.160 (P4): this one WOULD publish, so it waits — held, not dropped, and still
            // marked outstanding so nothing re-decodes it while it waits.
            det_sent.borrow_mut().insert(dt.id);
            *parked.borrow_mut() = Some(dt);
            break;
        }
        let id = dt.id;
        // v0.8.0: this tier's OWN base (raw-aware — in RAW mode it is the RAW's metadata
        // orientation) composed against the live delta/auto state at send time.
        // v0.8.183 (W8): …and it is recorded in the RAW's own slot when that is what it read, so it
        // can no longer overwrite the finished image's base that the thumb and fast tiers measure
        // THEIR frames against. `raw_mode` alone decides the slot: for a shot with no RAW the two
        // values are the same number, so a per-shot probe would buy nothing.
        rot.note_base_from(dt.id, dt.base, raw_mode);
        let turns = rot.compose(dt.base, dt.id);
        let parent = std::mem::take(&mut dt.ticket);
        let Some(upload) = detail.uploads.borrow_mut().upload(&parent,gen_now,id,raw_mode) else { continue };
        dt.ticket = upload;
        match upload_tx.try_send(UploadJob::Detail { dt, started: Instant::now(), turns, paced }) {
            Ok(_) => {
                detail.uploading.set(Some(id));
                // v0.8.157 (§4): stamp EVERY publish, the displayed shot's included. The pace is a
                // bound on how often the renderer's queue takes a ~195 MB staging while the sheet is
                // open; a publish the user asked for loads it exactly as much as a speculative one.
                // What the exemption above buys is that `c`'s frame is never DELAYED — not that it
                // is invisible to the clock.
                last_publish.set(Some(now));
            }
            // ── v1.0.0-rc (FIX 2026-09-07, round X2 / F2): A FULL QUEUE PARKS THE FRAME ─────────
            //
            // This arm used to bind `Err(_)` and DROP it. `TrySendError` owns the job, so the
            // payload — the decoded full-res frame, which this tier's own notes size at ~179 MB of
            // staging memcpy and ~195 MB for a 48 MP HEIC — went with it, and `det_sent` had been
            // cleared for this id at dequeue three dozen lines above, so "will re-request" meant the
            // WORKER DECODES THE SAME BYTES AGAIN: 60–180 ms on nvJPEG, 700–1 100 ms through a
            // saturated D3D11VA HEIC lane, seconds for a RAW develop. It was not self-limiting
            // either — each retry meets the same queue, which the SAME TICK's speculation filled
            // (`step_upload_fast` sends up to `MAX_FAST_INFLIGHT` = 2 and `step_upload_roi` up to
            // `MAX_ROI_SENDS` = 2 into a `sync_channel::<UploadJob>(8)`, both around this step).
            //
            // The bookkeeping is EXACTLY the `held` arm's, four dozen lines above, because the state
            // is exactly the same one: a decoded frame in hand that could not go out this tick. The
            // next tick takes it from `carried` at the head of this loop and retries. The log line
            // is gone rather than corrected: a bounded one-tick retry is not an event, and the fast
            // tier — which has always put its frame back at this seam — prints nothing.
            Err(std::sync::mpsc::TrySendError::Full(UploadJob::Detail { mut dt, .. })) => {
                dt.ticket = parent;
                det_sent.borrow_mut().insert(dt.id);
                *parked.borrow_mut() = Some(dt);
            }
            // The upload thread is gone (shutdown). Nothing to park it for; the fast tier breaks
            // here too.
            Err(_) => {}
        }
        break;
    }
}

/// 1b) VRAM-pressure recovery. The uncaptured-error handler flagged an OOM that slipped past the guarded
/// uploads (which would otherwise PANIC the process). Free VRAM hard + shrink budgets so the next uploads
/// fit, drop the full-decode cap back to the screen-size base + re-engage tiling, then poll the device.
///
/// v0.8.173 (H6) — AND IT IS THE FOURTH MOVER OF `detail_dim_atomic`, so it re-states the one-decode
/// line like the other three. v0.8.172 (G3) moved that line to where its own number is true and had
/// the hi-res toggle, the res-limit field and Simulate VRAM re-emit it; this step writes the same
/// atomic twice (the degrade's base drop and the restore) and said nothing. It is also the ONE mover
/// that fires with no user action at all — on precisely the memory-pressured boxes the line is read
/// for — so a log that goes quiet here leaves a reader believing an arm that has silently engaged or
/// gone inert.
pub(crate) fn step_vram_recovery(
    app: &MainWindow,
    c: usize,
    now: Instant,
    roi_base: u32,
    // v0.8.173 (H6): the fast tier's own ceiling — the other half of the one-decode line's size
    // clause, fixed at boot and passed rather than re-derived (L42).
    adapt_max: u32,
    vram_oom: &AtomicBool,
    vram_target: &Cell<VramTier>,
    last_oom: &Cell<Instant>,
    fast_budget: &Cell<u64>,
    detail_budget: &Cell<u64>,
    detail_cap: &Cell<u32>,
    detail_dim_atomic: &AtomicU32,
    det_epoch: &AtomicU64,
    roi_ss: &Cell<f32>,
    roi_max: &Cell<u32>,
    detail: &RefCell<DetailCache>,
    order: &RefCell<crate::identity::ShotQueue>,
    // Release a previous failure only when the requested size changes.
    // v0.8.187 (X6) — CLEARED INSIDE THE GATES THAT ACTUALLY MOVE THE NUMBER, not beside them.
    // NEITHER rung writes `ddim` unconditionally: the degrade writes it only under
    // `if let Some(rung) = drop_cap` (the "8K base kept" arm moves nothing), and the restore only
    // under `if app.get_roi_hi_res()` (with the toggle off, the session override the degrade
    // installed is still the number in force). Clearing outside those gates would re-arm the very
    // oversized decode that provoked the OOM, on the lap meant to relieve it.
    //
    // THE CENSUS, stated exactly: `detail_dim_atomic` has SIX store sites — boot, the hi-res
    // toggle, the res-limit handler, Simulate VRAM, and these two rungs. Each one drops the
    // full-res failure latch WHEN IT MOVES THE NUMBER; the three handlers that route through
    // `DetailTier::clear_developed` always did. What is deliberately NOT claimed is the converse:
    // a rung can run without moving `ddim` (the two gates above), and on those laps the latch
    // stays, because nothing about the decode target changed.
    det_failed: &RefCell<HashSet<usize>>,
    // v0.8.187 (X4): the fast tier's ARRIVAL counter. This step evicts the fast cache wholesale on
    // the degrade rung, and the three tile feeds key on it now (a `len` term used to carry that
    // edge for free). See the bump beside the retain below.
    fast_gen: &Cell<u64>,
    roi_tiles: &RefCell<Vec<RoiTile>>,
    roi_region: &RefCell<Option<RegionState>>,
    cache: &RefCell<FastCache>,
    drain_buf: &RefCell<VecDeque<Decoded>>,
    pump: &(Mutex<Pump>, Condvar),
    gpu_store: &RefCell<Option<Gpu>>,
    // Stage 5 (15 November 2026): "release everything on the upload thread now, and come back when it is
    // done" (`support::release_uploads_now`, bounded). Since stage 4 the evictions below only hand their
    // textures to the upload thread, and the staging pool and kept source textures live there too, so
    // without this the poll further down ran before any of it was gone and the next upload could meet
    // the same full card.
    release_uploads: &dyn Fn(),
    det_uploading: &Cell<Option<usize>>,
    // ── v0.8.178 (W4 tail): THE UPLOAD DRAIN'S CARRY, AND THE FAST TIER'S MARKS ─────────────────
    // This step is the OTHER hand that clears an in-flight upload mark (`det_uploading` below), so
    // it drops the carry too, releasing through `release_upload` only the marks each carried ticket still owns. Left
    // alone, a carried Detail frame's arm clears the slot of the job `step_upload_detail` sends
    // LATER THIS SAME TICK — two ~195 MB stagings in flight at once, on the one box in the fleet
    // that has just proved it has no VRAM to spare. The dropped textures are also VRAM freed, which
    // is what this whole step is for.
    uploading_fast: &RefCell<HashSet<usize>>,
    parked_done: &RefCell<Vec<UploadDone>>,
    // ── v0.8.183 (W3b): THE RESTORE'S FAILURE MEMORY ────────────────────────────────────────────
    // `last_restore` = when this session last climbed back to the target tier (`None` = never), and
    // `restore_mem` is what it earned. Together they are the LEVEL band `l2.rs` has and this
    // controller did not: one degrade step, one restore target and no record that the target had
    // just OOM'd meant a card whose tier does not fit re-probed the same failing level every 60 s,
    // clearing the detail cache and every ROI tile each lap.
    last_restore: &Cell<Option<Instant>>,
    restore_mem: &Cell<support::VramRestoreMemory>,
) {
    if vram_oom.swap(false, Ordering::Relaxed) {
        last_oom.set(now); // start the upward-recovery cooldown from this OOM
        let old_fast = fast_budget.get();
        let old_detail = detail_budget.get();
        let old_cap = detail_cap.get();
        let old_ss = roi_ss.get();
        fast_budget.set((old_fast / 2).max(FAST_BUDGET_MIN));
        detail_budget.set((old_detail / 2).max(DETAIL_BUDGET_MIN));
        // STAGED recovery. The SUPER-SAMPLED zoom tiles (up to ~268 MB each on the high tier) are what
        // actually OOMs a big card — long before its affordable 8 K base is the problem. So:
        //   (1) ALWAYS stop super-sampling first (the real culprit) + shrink budgets + clear caches.
        //   (2) Drop the 8 K base cap to screen-size as soon as super-sampling is CONFIRMED off and we
        //       still OOM. On a CAPABLE (non-high) card super-sampling is already off, so this fires on
        //       the FIRST OOM (no more thrash-to-floor first — #5); on a HIGH card the first OOM turns
        //       super-sampling off and the *second* drops the cap. Either way the base falls back to
        //       screen-size + ROI tiling. Upward recovery (below) later climbs back when pressure clears.
        let was_super_sampling = old_ss > 1.0;
        roi_ss.set(1.0);
        roi_max.set(ROI_MAX_DIM);
        // ── v0.8.183 (W3a): THE LADDER'S SIZE RUNG, IN BOTH HI-RES CONFIGURATIONS ────────────────
        // Everything this step shrinks above bounds a CACHE or a TILE. The quantity that actually
        // refused to allocate is a SINGLE FRAME's staging, and the only number that bounds it is
        // `detail_dim_atomic` — which was written only inside a gate ending `&& get_roi_hi_res()`.
        // With that opt-out toggle OFF the atomic is the user's manual Resolution limit (default
        // 16384 ⇒ a 715 MB frame, 1.43 GB through the CM pass), the gate was false forever, and the
        // lap changed nothing about the frame that had just failed: halve → clear → re-decode the
        // same oversized frame → OOM, for as long as the user stayed there. The toggle governs the
        // ADAPTIVE path; the emergency path must always have a rung, and an OOM loop is dishonest
        // to that setting in a way a session-scoped override is not.
        let hi_res = app.get_roi_hi_res();
        let old_ddim = detail_dim_atomic.load(Ordering::Relaxed);
        let drop_cap =
            support::oom_frame_cap_rung(hi_res, was_super_sampling, old_cap, old_ddim, roi_base);
        if let Some(rung) = drop_cap {
            if hi_res {
                detail_cap.set(rung);
            }
            detail_dim_atomic.store(rung, Ordering::Relaxed);
            // v0.8.187 (X6): INSIDE the rung, because "the cap just moved" is only true here.
            // `drop_cap == None` is the "8K base kept" arm -- nothing about the decode target
            // changed, so a shot that failed at this size will fail at it again, and clearing the
            // latch outside this gate would re-arm the very oversized decode that provoked the OOM
            // on the lap that is supposed to be relieving it. See the `det_failed` param note.
            det_failed.borrow_mut().clear();
            det_epoch.fetch_add(1, Ordering::Release); // H7: bump AFTER the dim.store above (accept-by-stamp ⇒ Release); rejects the in-flight decode at the now-invalid cap
            if !hi_res {
                // The one line that names the override AND the setting it overrides. Session-scoped
                // by construction: this is an atomic, the user's `res_limit` in settings.json is
                // untouched, so a restart restores it — and moving the Resolution limit control
                // re-asserts it immediately (`on_set_res_limit` writes the same atomic).
                log_event(&format!(
                    "VRAM OOM: full-res decodes capped at {rung} px for THIS SESSION — Adaptive \
                     Hi-Res is OFF, so the manual Resolution limit ({old_ddim} px) is what sized \
                     the frame the device refused; the saved setting is unchanged and a restart \
                     (or moving the slider) restores it"
                ));
            }
            // v0.8.173 (H6): the full-res target just fell, with no user action, so the one-decode
            // arm's size gate may have just ADMITTED on a box where it was inert. Say so, with the
            // live numbers — this is the mover a reader is least able to predict.
            log_event(&support::heic_one_decode_line(
                support::heic_one_decode(), rung, adapt_max,
            ));
        }
        // v0.8.183 (W3b): was this OOM the last restore's doing? If it landed inside the band that
        // restore had earned, the target tier does not fit this card right now and the next probe
        // of it waits longer. An OOM with no restore behind it, or one well after the band, is
        // ordinary pressure and moves nothing.
        {
            let mut mem = restore_mem.get();
            let before = mem.strikes();
            mem.note_oom(last_restore.get().map(|t| now.duration_since(t)), VRAM_RECOVERY_COOLDOWN_S);
            restore_mem.set(mem);
            if mem.strikes() != before {
                log_event(&format!(
                    "VRAM recovery: the restored target tier OOM'd again — the next re-probe waits \
                     {} s (strike {})",
                    mem.band_secs(VRAM_RECOVERY_COOLDOWN_S),
                    mem.strikes()
                ));
            }
        }
        detail.borrow_mut().clear();
        order.borrow_mut().clear();
        // U1: a frame mid-upload on the upload thread can't be recalled — clear the marker so the
        // prefetch can move on; its texture lands post-recovery and the halved byte budget evicts
        // it if it no longer fits (bounded: one frame).
        det_uploading.set(None);
        // v0.8.178 (W4 tail): …and the drain's carry with it, marks released by the same hand — see
        // this step's own param note and `release_upload`.
        let generation = pump.0.lock().unwrap_or_else(|e| e.into_inner()).list.0;
        for done in parked_done.borrow_mut().drain(..) {
            release_upload(&done,generation,uploading_fast,det_uploading);
        }
        roi_tiles.borrow_mut().clear();
        roi_region.borrow_mut().take();
        app.set_region_active(false);
        cache.borrow_mut().retain(|&k, _| (k as i64 - c as i64).abs() <= 6);
        // v0.8.187 (X4): the fast cache's MEMBERSHIP just changed by a wholesale eviction, and the
        // three tile feeds key on `fast_gen` now. `cache.len()` used to carry this edge for free (a
        // retain that drops entries moves the length); the arrival counter does not, because it
        // counts landings. Without this the strip, the grid dock and the Review grid would keep
        // rendering the textures this line just released -- on the one box that has run out of
        // VRAM, which is where a stale reference to a dropped frame is least affordable. Bumped
        // here rather than inside `retain` so it fires once for the sweep, not once per eviction.
        fast_gen.set(fast_gen.get().wrapping_add(1));
        drain_buf.borrow_mut().clear();
        // don't immediately refill what we just freed. v0.8.114 (V4-yellow): via `clear_queue`, so
        // the queue's cost marks go with it — this was the one clear site v0.8.112 missed, and a
        // `prime_jump` front-push landing before the next tick could consume a stale mark.
        pump.0.lock().unwrap_or_else(|e| e.into_inner()).clear_queue();
        // Stage 5: the textures just evicted, the carried uploads just dropped, the staging pool and the
        // kept source textures are let go on the upload thread NOW, and this step waits for its answer
        // (bounded) before the poll that reclaims them.
        release_uploads();
        if let Some(gpu) = gpu_store.borrow().as_ref() {
            let _ = gpu.0.poll(wgpu::PollType::wait_indefinitely());
        }
        log_event(&format!(
            "VRAM OOM recovery: fast {}→{} MB, detail {}→{} MB, super-sample {}, detail_cap {}→{} ({})",
            old_fast / 1_000_000,
            fast_budget.get() / 1_000_000,
            old_detail / 1_000_000,
            detail_budget.get() / 1_000_000,
            if was_super_sampling { "ON→off" } else { "off" },
            old_cap,
            detail_cap.get(),
            match (drop_cap, hi_res) {
                (Some(_), true) => "base drop",
                // v0.8.183 (W3a): the arm the ladder used to have no answer for — say which number
                // moved, since with Hi-Res off it is not `detail_cap`.
                (Some(_), false) => "manual res-limit overridden (session)",
                (None, _) => "8K base kept",
            },
        ));
    } else {
        // UPWARD recovery (#4 — the recovery used to be a ONE-WAY ratchet: a single transient OOM
        // permanently degraded budgets/super-sampling/cap for the rest of the session). Once the GPU
        // has been OOM-free for VRAM_RECOVERY_COOLDOWN_S, climb back to the TARGET tier (startup, or the
        // dev-simulated one). If the restore immediately re-OOMs, the branch above re-degrades AND resets
        // last_oom, so the worst case on a genuinely-contended card is one re-probe per cooldown — never
        // a tight oscillation. The restore is a no-op (and free) whenever we're already at target.
        let tgt = vram_target.get();
        let degraded = fast_budget.get() < tgt.fast
            || detail_budget.get() < tgt.detail
            || detail_cap.get() < tgt.detail_cap
            || roi_ss.get() < tgt.ss
            || roi_max.get() < tgt.roi_max;
        // v0.8.183 (W3b): the band is the cooldown TIMES what the last restores earned. On a card
        // whose target tier fits, no restore is ever followed by an OOM, `strikes` stays 0 and this
        // is byte-identical to the shipped 60 s. On one whose tier does not fit, each failed probe
        // doubles the wait (60 s → 2 → 4 → 8 → 16 min, capped) instead of clearing the detail cache
        // and every ROI tile once a minute for the session — the `l2.rs` level band, in the one
        // shape a single-target controller can have it.
        let band = restore_mem.get().band_secs(VRAM_RECOVERY_COOLDOWN_S);
        if degraded && now.duration_since(last_oom.get()) >= Duration::from_secs(band) {
            let raised_cap = detail_cap.get() < tgt.detail_cap;
            fast_budget.set(tgt.fast);
            detail_budget.set(tgt.detail);
            roi_ss.set(tgt.ss);
            roi_max.set(tgt.roi_max);
            detail_cap.set(tgt.detail_cap);
            if app.get_roi_hi_res() {
                detail_dim_atomic.store(tgt.detail_cap, Ordering::Relaxed);
                // v0.8.187 (X6): INSIDE the guard that actually writes `ddim`. With Adaptive Hi-Res
                // OFF this restore moves budgets and tile caps but NOT the full-res decode target,
                // so a shot whose full-res decode failed at that target has been given no new
                // reason to succeed -- and the session-scoped override the degrade installed is the
                // number still in force. Clearing outside the guard would re-attempt a decode the
                // box has already refused, at the same size, with no cap change behind it.
                det_failed.borrow_mut().clear();
                // v0.8.173 (H6): the other write of the same atomic — the climb back — and the same
                // obligation. A restore can take the arm from ADMITS to inert (the target grows past
                // `adapt_max`), which is exactly the transition a reader would otherwise attribute
                // to the arm being broken.
                log_event(&support::heic_one_decode_line(
                    support::heic_one_decode(), tgt.detail_cap, adapt_max,
                ));
            }
            // Re-decode at the (possibly higher) cap + re-fetch any super-sampled tiles. One re-decode
            // after a ≥60 s stable period is imperceptible; bump the epoch so stale-cap decodes drop.
            det_epoch.fetch_add(1, Ordering::Release); // H7: bump AFTER the dim.store above (accept-by-stamp ⇒ Release)
            detail.borrow_mut().clear();
            order.borrow_mut().clear();
            roi_tiles.borrow_mut().clear();
            roi_region.borrow_mut().take();
            app.set_region_active(false);
            last_oom.set(now); // guard against re-restoring next tick if somehow still flagged degraded
            last_restore.set(Some(now)); // v0.8.183 (W3b): what the next OOM is measured against
            log_event(&format!(
                "VRAM recovery: {} s OOM-free → restored target tier (fast {} / detail {} MB, detail_cap {}, ss {:.0}, roi_max {}){}",
                band,
                tgt.fast / 1_000_000,
                tgt.detail / 1_000_000,
                tgt.detail_cap,
                tgt.ss,
                tgt.roi_max,
                if raised_cap { " [cap raised]" } else { "" },
            ));
        }
    }
}

#[cfg(test)]
mod roi_landing_tests {
    use super::*;

    fn pan_and_land_neighbour(width: u32, height: u32, expected_centres: &[f32]) {
        let app = crate::test_rig::boot(width as f32, height as f32);
        app.set_immersive(true);
        app.set_img_aspect(16.0 / 9.0);
        app.set_photo_ready(true);
        let source_width = 10_000.0;
        app.set_zoom(source_width / app.get_stage_w());
        app.set_pan_x(-0.2 * source_width);
        let viewport = crate::roi::visible_fraction(app.get_img_x(), app.get_img_y(), app.get_img_w(),
            app.get_img_h(), crate::roi::stage_draw_area(&app)).unwrap();
        assert!(((viewport.2 - viewport.0) * source_width - width as f32).abs() < 0.1);
        assert!(((viewport.3 - viewport.1) * app.get_img_h() - height as f32).abs() < 0.1);

        let new_centre = 0.70;
        let viewport_width = width as f32 / source_width;
        let old_centre = new_centre - 0.5 * viewport_width;
        let neighbour_centre = new_centre - viewport_width;
        let half_w = viewport_width * ROI_MARGIN / 2.0;
        let half_h = (viewport.3 - viewport.1) * ROI_MARGIN / 2.0;
        let bytes = u64::from((width as f32 * ROI_MARGIN) as u32)
            * u64::from((height as f32 * ROI_MARGIN) as u32) * 4;
        let make_tile = |centre| RoiTile {
            format: Default::default(), timing: None, id: crate::identity::live_id(0).unwrap(), turns: 0,
            u0: centre - half_w, v0: 0.5 - half_h, u1: centre + half_w, v1: 0.5 + half_h,
            src_long: source_width as u32, bytes,
            // Generated pixels stand in for the uploaded image; the cache counts the real crop size.
            img: slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1)),
        };
        let old = make_tile(old_centre);
        let shown = RefCell::new(Some(RegionState {
            id: 0, u0: old.u0, v0: old.v0, u1: old.u1, v1: old.v1, src_long: old.src_long,
        }));
        let visible = make_tile(new_centre);
        let neighbour = make_tile(neighbour_centre);
        let tier = budgets_for_vram(2_000_000_000, width);
        let budget = roi_budget(tier.detail, 1.0);
        assert_eq!(budget, 180_000_000);
        assert!(2 * bytes <= budget * 9 / 10, "the request can send both new crops");
        let mut tiles = vec![old, visible];
        let rot = RotState::new(true);
        let trim = |tiles: &mut Vec<RoiTile>| {
            evict_roi_tiles(tiles, &shown, tier.detail, &Cell::new(false), &Cell::new(0), &Cell::new(0), 1, bytes,
                &app, 0, &rot);
        };
        trim(&mut tiles);
        assert_eq!(tiles.len(), 2, "the visible crop survives its own landing");
        tiles.push(neighbour);
        trim(&mut tiles);

        assert!(tiles.iter().any(|t| (t.u0 + half_w - new_centre).abs() < 1e-5),
            "the neighbour evicted the crop covering the panned viewport");
        assert!(tiles.iter().map(|t| t.bytes).sum::<u64>() <= budget);
        assert_eq!(tiles.len(), expected_centres.len());
        for (tile, centre) in tiles.iter().zip(expected_centres) {
            assert!((tile.u0 + half_w - centre).abs() < 1e-5);
        }
    }

    /// Falsifier: protect only the published overlay until the selection step runs.
    #[test]
    fn roi_landing_keeps_the_visible_4k_crop_when_the_neighbour_arrives() {
        pan_and_land_neighbour(3840, 2160, &[0.508, 0.70]);
    }

    #[test]
    fn roi_landing_keeps_all_three_1440p_crops_when_they_fit() {
        pan_and_land_neighbour(2560, 1440, &[0.572, 0.70, 0.444]);
    }
}

#[cfg(test)]
mod leftover_tests {
    use super::DevelopedLeftover;
    use crate::l2::{DevelopedFrame, DevelopedPixels};
    use std::sync::Arc;

    /// A FULL-RESOLUTION PAYLOAD THE DRAIN DOES NOT KEEP IS FREED ON THE BACKGROUND THREAD (the review of f271dc54): the
    /// leftover of a dropped `UploadDone::Detail` (a jump away, a turn, a folder left) goes to the freeing queue, and its
    /// pixels live until that queue runs; a payload the drain takes is not handed over.
    /// FALSIFIER: `DevelopedLeftover` without its `Drop` (the pixels are freed at once, here).
    #[test]
    fn a_dropped_detail_payload_waits_for_the_background_drop() {
        let pixels = Arc::new(DevelopedPixels::OutputRgba(vec![1; 100]));
        let weak = Arc::downgrade(&pixels);
        let freeing = crate::let_go::hold();
        drop(DevelopedLeftover(Some(DevelopedFrame { epoch: 7, w: 5, h: 5, pixels })));
        assert_eq!(freeing.packages(), 1, "the leftover went to the freeing queue");
        assert_eq!(weak.strong_count(), 1, "its pixels wait there");
        assert!(freeing.free_next());
        assert_eq!(weak.strong_count(), 0);

        let pixels = Arc::new(DevelopedPixels::OutputRgba(vec![1; 100]));
        let mut kept = DevelopedLeftover(Some(DevelopedFrame { epoch: 7, w: 5, h: 5, pixels }));
        let taken = kept.0.take_if(|_| true);
        drop(kept);
        assert!(taken.is_some());
        assert_eq!(freeing.packages(), 0, "a payload the drain keeps is not handed over");
    }
}

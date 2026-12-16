//! What the per-frame steps share; none of the steps lives here. Each step is in its feature's file (`navigation.rs`,
//! `comparison.rs`, `folder_grid.rs`, `render_prefetch.rs`, `render_upload.rs`, `render_display.rs`, `roi.rs`,
//! `window_glass.rs`, `cloud_sweep.rs` and the others), and the timer calls them through `frame_control.rs`.
//!
//! Held here: the render caches' entry and map types (`FastEntry` and `FastCache`, `DetailCache`, `FrostMap` with
//! `frost_mip_hit` and `park_frost_mip`, and the thumbnails' `ThumbEntry`, `ThumbCache`, `ThumbDrop` and
//! `ThumbPixels`); the frosted backdrop's rebuild key (`BlurKey`, `BackdropKey`); `MAX_FAST_INFLIGHT`; the
//! source-dimension drain (`DimsAnswer`, `drain_dims`); the worker request lanes (`ReqLane`, `send_or_rollback`, with
//! their tests); `fast_frame_parked`; `now_after`; and the zoom tiles' budget growth (`ROI_BUDGET_GROWTH`). Four
//! names that more than three other files read through `tick::` are re-exported from their owners below.
use crate::*;

// The names below are read through `tick::` (or the crate root's glob of this file) by more than three product
// files other than their owners; every other name a feature owns is read under the owner's own path.
pub(crate) use crate::folder_grid::GRID_ROW_PITCH;
pub(crate) use crate::operation_notices::{retire_row_offer, NotifEntry};
pub(crate) use crate::render_display::AnimatedGifs;

// Shared tuple shapes for the two VRAM texture caches (used in the extracted tick-step
// signatures so they don't each spell the full HashMap value type). §26-G refactor.
// v0.7.7: the frosted-blur mip is `Arc<[u8]>` (was `Vec<u8>`) so the VRAM cache tuple and the RAM
// L2 entry share ONE allocation — the fast-frame handoff copies no bytes. `&[u8]` consumers (the
// backdrop builder) slice through it unchanged.
// Stage 3: field 6 is the frame's WANT bucket (`Decoded::dim` — decode-time, not the pixel long
// side): a bucket GROW now KEEPS stale entries displaying while `dim_satisfies` re-marks them
// wanted for the pool, and the landing re-decode replaces them in place (no clear-flash).
// v0.8.0: field 7 is the display TURNS baked into the texture at upload (fields 1/2 = the ORIENTED
// dims). The prefetch want-filter and the upload-skip check key on it, so an entry whose turns no
// longer match the live effective value re-uploads (FromRam when L2 holds it) instead of being
// served stale — the "markers key on turns" rule.
/// One fast-tier VRAM cache entry. Was an 8-tuple through v0.8.21 (read by `.6`/`.7` + underscore-counted
/// destructures); v0.8.22 named the fields — semantics UNCHANGED, see the field notes above: `img` = the
/// uploaded ORIENTED texture; `w`/`h` its oriented dims (fields 1/2); `blur`/`bw`/`bh` the shared frosted-
/// blur mip + its dims (field 3 is the v0.7.7 `Arc<[u8]>`); `dim` the decode-time WANT bucket (field 6);
/// `turns` the display turns baked in at upload (field 7).
#[derive(Clone)]
pub(crate) struct FastEntry {
    pub(crate) rendition: crate::camera_view::Rendition,
    pub(crate) img: slint::Image,
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) blur: Arc<[u8]>,
    pub(crate) bw: u32,
    pub(crate) bh: u32,
    pub(crate) dim: u32,
    pub(crate) turns: u8,
}
// Stage 4 (15 November 2026): a `TexMap`, so every way an entry leaves the cache releases its texture on
// the upload thread (`support::TexMap`). It reads like the `HashMap` it holds.
pub(crate) type FastCache = support::TexMap<FastEntry>;
impl support::Cached for FastEntry {
    fn image(&self) -> &slint::Image {
        &self.img
    }
}
/// A3 (§61 decode-pool round, frost-from-thumb): the shared thumb-derived 160 px (BLUR_DIM) frosted-
/// blur mip map. CROSS-THREAD CONTRACT (all touches are a SHORT Mutex critical section — an insert /
/// get+clone / remove, never held across a decode):
///   • THUMBNAIL pool workers INSERT: after a 256 px thumb decode they also downscale it to the mip
///     (trivial on the small buffer) and park it here, gen-rechecked so a post-swap lander can't seed
///     the new folder's same-index frost. The map is written UNCONDITIONALLY (the `frost_thumb` flag
///     gates only the READ), so a live flag flip finds a warm map. FLAG-OFF COST IS DELIBERATE: with
///     `frost_thumb` OFF the map is still written (warm for a live flip) — ~40 MB worst-case + a per-
///     thumb downscale on the thumb pool — accepted vs the 16–32 GB directive.
///   • FAST DECODE pool workers READ (when `frost_thumb` is on): a hit clones the mip Arc and SKIPS the
///     ~44.8 MB per-frame `downscale_rgba` (the ~20 % pool tax); a miss builds from the frame (cold-
///     start correct) and bumps the `fmiss` counter.
///   • The UI TICK EVICTS (mirrored 1:1 with the thumb_cache eviction in `drain_thumbs`, so the map
///     can never outgrow THUMB_CACHE_MAX ⇒ ~40 MB) and CLEARS on folder swap (`apply_scan`).
///     v0.8.105 (W2): that mirror is a statement about `thumb_cache`'s KEYS, and v0.8.104's gamut
///     sweep briefly falsified it by clearing that map wholesale while keeping this one — every
///     orphaned mip was then unreachable from an eviction loop that iterates thumb keys (~40 MB
///     stranded per switch, repeatable). The sweep no longer clears `thumbs`, AND `drain_thumbs`
///     carries its own cap check over `frost`'s own keys, so the bound now holds independently of
///     the other map's membership rather than because of it.
/// Value = (mip RGBA `Arc<[u8]>`, bw, bh, the mip's OWN SOURCE GAMUT); the mip is a BLUR SOURCE only,
/// never shown sharp, so the thumbnail's lower source fidelity is fully masked by the heavy frost
/// blur (§57).
///
/// v0.8.106 (Round-A final check): the 4th field is the fix for a provenance hole W5 opened. The mip
/// is built from the THUMB tier's bytes, and `Lane::Thumb` is the one lane that may serve a HEIC tile
/// through the container's EMBEDDED PREVIEW door — an item with its own `colr`, which W5 taught the
/// sharp tile to honour via [`falcon_decode::frame_source_gamut`]. The mip inherited that door's
/// pixels but nothing recorded their description, so the backdrop compositor had to assume the
/// MASTER's (`shot_gamut`) and could be wrong for exactly that class. The producer now stamps
/// [`falcon_decode::frame_source_gamut`] onto the mip, and the FAST pool — the map's only value
/// reader — treats a mip whose description differs from the frame's as a MISS ([`frost_mip_hit`]),
/// so `FastEntry.blur` is in `shot_gamut[idx]` BY CONSTRUCTION whichever producer built it, and
/// nothing downstream (Decoded / UploadDone / L2Entry / FastEntry) has to carry a second gamut.
///
/// Keyed by the photo's id (`identity::ShotId`). The thumbnail workers park a mip under the id they
/// read with the list (under the list's lock, with the generation), and the fast pool looks it up
/// by the id its own job read the same way; the interface thread reads by place
/// (`identity::AtPlace`). So a mip can never be read as another photo's, in whatever order the
/// list is, and a landing carries a mip by keeping it.
pub(crate) type FrostMap = Arc<Mutex<HashMap<crate::identity::ShotId, (Arc<[u8]>, u32, u32, falcon_color::Gamut)>>>;

/// v0.8.106 (Round-A final check): may the mip parked for this shot serve THIS frame's blur?
///
/// Only if the two agree about what their pixels ARE. The frost mip comes from the THUMB tier, whose
/// `Lane::Thumb` may serve a HEIC through the container's embedded-preview door — an item carrying
/// its own `colr` (W5). The FAST tier is always the master image. When those descriptions differ the
/// parked bytes are a different colour space from the frame the backdrop sits behind, and the
/// backdrop compositor has exactly one gamut per shot to convert with (`shot_gamut`, the fast probe).
///
/// The answer is REJECT, not convert. Converting the mip into the frame's gamut would work, but it is
/// an 8-bit → 8-bit hop: measured up to 9 LSB of re-quantisation in the darkest channel of a
/// saturated colour on a narrow→wide→narrow trip. Rejecting costs one `downscale_rgba` from the frame
/// (~29.5 ms in the pool, the pre-A3 cost) and makes the backdrop LITERALLY the same pixels as the
/// tile — the strongest form of "can never disagree", and the fmiss counter already reports it.
/// The divergent class measured EMPTY on the testkit (all five iPhone HEICs agree, pinned by
/// `tests/heic.rs::the_embedded_preview_declares_the_masters_colour_space`), so the expected cost
/// today is zero; the point is that it stays correct if a file ever does diverge.
///
/// FALSIFIER (L28): delete the gamut comparison (return the parked mip whenever present) and
/// `frost_mip_hit_rejects_a_mip_from_another_colour_space` fails on the mismatch row while the
/// match and absent rows still pass.
pub(crate) fn frost_mip_hit(
    parked: Option<(Arc<[u8]>, u32, u32, falcon_color::Gamut)>,
    frame_gamut: falcon_color::Gamut,
) -> Option<(Arc<[u8]>, u32, u32)> {
    parked.filter(|(.., g)| *g == frame_gamut).map(|(m, w, h, _)| (m, w, h))
}

/// Park one thumbnail-derived blur source, only for the folder still open: `still_open` is asked
/// UNDER the map's lock. `apply_scan` moves the generation before `Film::on_folder_swap` clears this
/// map under the same lock, so an old folder's source either lands before that clear (and goes with
/// it) or is refused here; it can never be left behind for a later landing to find (round 2b
/// review P1). The same rule as the `cloud_skipped` insert. Returns whether it parked.
///
/// `shot` is the photo's id, read by the worker with the list, under the list's lock.
///
/// FALSIFIER: ask `still_open` before taking the lock (the old shape) and
/// `the_blur_source_is_parked_only_while_its_folder_is_open_asked_under_the_lock` fails.
pub(crate) fn park_frost_mip(
    frost: &FrostMap,
    still_open: impl FnOnce() -> bool,
    shot: crate::identity::ShotId,
    mip: (Arc<[u8]>, u32, u32, falcon_color::Gamut),
) -> bool {
    let mut map = frost.lock().unwrap_or_else(|e| e.into_inner());
    if !still_open() {
        return false;
    }
    map.insert(shot, mip);
    true
}
/// Visible content identity/geometry (including mip arrivals and both kinds of scroll),
/// plus the output gamut and Custom profile generation. Theme appearance is fixed.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct BlurKey {
    pub(crate) scene: u64,
    pub(crate) cm: u64,
}

/// v0.8.128 (SEL-LAG P1): the frosted backdrop's rebuild state, now that its upload is ASYNC.
///
/// `shown` is what the displayed backdrop was built for — the historical `blur_key`. `pending` is
/// the key of a canvas currently in flight on the U1 upload thread, parked at submit and promoted
/// into `shown` only when the staged texture actually lands (a job can be refused by a full channel
/// or die in a panic, and a key stamped for pixels that never arrive would wedge the frosted glass).
///
/// THEY LIVE IN ONE STRUCT ON PURPOSE. Four sites invalidate the backdrop — a geometry change
/// (`step_adaptive_res`), a manual rotate, an auto-orient flip, and the output-gamut chokepoint —
/// and every one of them must drop the IN-FLIGHT key as well as the shown one. The reason is a real
/// and narrow bug: `BlurKey` carries the displayed image's dims, so a 90° rotate changes it and
/// re-triggers naturally, but a 180° rotate does NOT — same dims, same key. With two independent
/// cells, a 180° rotate during the ~2–3 frame upload window would let the pre-rotation canvas land,
/// promote its still-matching key into `shown`, and leave the frosted glass showing the un-rotated
/// photograph until some unrelated invalidator happened to fire. Behind one `RefCell` with
/// [`BackdropKey::invalidate`] as the only clearing verb, that mistake cannot be made at a call
/// site: you cannot forget the half you cannot reach separately.
#[derive(Default)]
pub(crate) struct BackdropKey {
    pub(crate) shown: Option<BlurKey>,
    pub(crate) pending: Option<BlurKey>,
}

impl BackdropKey {
    /// The composed canvas is no longer valid — for what is on screen OR for what is in flight.
    /// Replaces the bare `*blur_key.borrow_mut() = None` every invalidator used to write.
    pub(crate) fn invalidate(&mut self) {
        self.shown = None;
        self.pending = None;
    }
    /// Is a canvas for `k` already displayed, or already on its way? Either way there is nothing to
    /// submit — this is the rebuild gate, and having it here keeps "already covered" one idea.
    pub(crate) fn covers(&self, k: &BlurKey) -> bool {
        self.shown.as_ref() == Some(k) || self.pending.as_ref() == Some(k)
    }
    /// Glass trial, closing step: is a canvas landing now to be shown? With legacy blur, always (today: a canvas
    /// invalidated in flight shows until its rebuild lands). With the new glass the compositor pauses while nothing
    /// shows its frost, and the pause invalidates ([`blur_backdrop_wanted`]): a canvas that lands with no
    /// `pending` key was composed for an older scene, so it is dropped and the next open tick composes the
    /// current one. A surface that falls back never shows a picture of an older scene.
    pub(crate) fn lands(&self, glass_on: bool) -> bool {
        !glass_on || self.pending.is_some()
    }
}

pub(crate) type DetailCache = support::TexMap<(slint::Image, u32, u32)>;
impl support::Cached for (slint::Image, u32, u32) {
    fn image(&self) -> &slint::Image {
        &self.0
    }
}

/// Max fast-tier uploads in flight on the serial upload thread at once. Shared by the decode-pool
/// path (`step_upload_fast`) and the v0.7.7 RAM-L2 path (`step_prefetch_fast`) so RAM hits and pool
/// uploads compete for the SAME two slots — the serial thread's real throughput ceiling.
pub(crate) const MAX_FAST_INFLIGHT: usize = 2;

// ── The source-dimension drain ──────────────────────────────────────────────────────────────
// The dims worker's channel has one named consumer, run each tick. It is cheap: it drains the
// channel into the size caches, and an answer from a superseded folder (generation mismatch) is
// dropped so it never touches the new folder's state. The other workers' drains live with their
// features (the upload drain in `render_upload.rs`, the thumbnails' in `folder_grid.rs`).

/// The dims worker's answer: `(idx, gen, the finished file's header dims, the RAW's developed dims)`.
/// The last is filled only for a shot whose picture is its RAW (RAW-only, or a passenger), where the
/// header probe has nothing to read (`falcon_decode::raw_picture_dimensions`). Both are UNORIENTED.
pub(crate) type DimsAnswer = (usize, u64, Option<(u32, u32)>, Option<(u32, u32)>);

/// 0d) source-dimension probes (off-thread, E) → ROI source-size cache (first zoom won't block).
/// Lane Z (glass trial, 13 November 2026): …and a RAW-only shot's developed size → `raw_src`, a memo
/// of its own that only the zoom chips read. It is deliberately NOT `roi_src`: the ROI tile path,
/// the aspect re-anchor and both 1:1 actions read `roi_src` as "this shot has a finished file of
/// this size", and a RAW-only shot's tiles need the leak-safe develop sizes `step_roi` documents.
pub(crate) fn drain_dims(
    rx: &Receiver<DimsAnswer>,
    gen_now: u64,
    roi_src: &RefCell<crate::roi::SourceDims>,
    raw_src: &RefCell<HashMap<usize, (u32, u32)>>,
) {
    while let Ok((id, gen, dims, raw_dims)) = rx.try_recv() {
        if gen == gen_now {
            if let Some(d) = dims {
                roi_src.borrow_mut().insert(id, d);
            }
            if let Some(d) = raw_dims {
                raw_src.borrow_mut().insert(id, d);
            }
        }
    }
}

/// A cached filmstrip/Selection thumbnail: the image, plus the CM DESTINATION its pixels were baked
/// for ([`support::cm_bake_key`]).
///
/// v0.8.105 (W2/W4): the key is what lets a gamut switch stop BLANKING the primary culling view.
/// v0.8.104 evicted the whole cache on every switch, so every visible tile fell to the "…" invalid
/// placeholder and had to be re-decoded at 208 ms (JPEG) / 304–434 ms (HEIC) each — on the action the
/// codebase itself calls "the app's heaviest single action" — and the sweep's wholesale clear also
/// orphaned the frost mips it left behind (their only bound is `drain_thumbs` mirroring thumb-cache
/// evictions 1:1, and an orphan is unreachable from that loop). Storing the key instead means
/// [`lookup_thumb`] can keep SHOWING a tile it knows is stale while re-requesting it, `drain_thumbs`
/// overwrites it when the correctly-baked tile lands, and the map's KEYS survive the switch — so the
/// 1:1 mirror holds by construction again. The honest UX trade: for the second or two the re-decode
/// takes, the strip shows the OLD gamut's colours instead of nothing.
pub(crate) type ThumbEntry = (slint::Image, u64);

/// The thumbnails that are in RAM: each photo's, kept under the photo's id, read by the place the
/// photo has in the list on screen (`identity::ByShot`). A re-sort or a delete moves none of them.
pub(crate) type ThumbCache = crate::identity::ByShot<ThumbEntry>;

/// What a thumbnail worker hands the UI thread:
/// `(shot index, folder generation, RGBA bytes, w, h, EXIF base turns, applied turns, CM bake key)`.
/// A `w == 0` payload is the ALWAYS-ANSWER failure marker (it frees the request slot).
///
/// v0.8.104 (Round-A C2) added the trailing key: thumbs are colour-managed on the worker now, so the
/// drain needs to know WHICH output gamut the bytes were baked for. See [`drain_thumbs`].
pub(crate) type ThumbDrop = (usize, u64, ThumbPixels, u32, u32, u8, u8, u64);

pub(crate) enum ThumbPixels {
    Shared(crate::shared_thumb::Display),
    Bytes(Vec<u8>),
}
impl From<Vec<u8>> for ThumbPixels {
    fn from(bytes: Vec<u8>) -> Self { Self::Bytes(bytes) }
}
impl std::ops::Deref for ThumbPixels {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self { Self::Shared(display) => display.pixels.as_bytes(), Self::Bytes(bytes) => bytes }
    }
}
impl std::fmt::Debug for ThumbPixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThumbPixels").field("bytes", &self.len()).finish()
    }
}

// ── v0.8.143 (B1): THE UNCHECKED-SEND LATCH, AND ITS ROLLBACK ───────────────────────────────────
// The detail request (`render_prefetch.rs`) and the thumbnail requests (`folder_grid.rs`) in the per-frame steps
// INSERT into an "already asked for this one" latch (`det_sent`, `film.pending`, `thumb_pending`) and then send the request on a channel with `let _ =`. Those
// latches clear only when a RESULT for the id is dequeued, so a send that never arrives latches the
// id for the rest of the session: the shot is never re-requested and never re-requestable.
//
// A DEAD WORKER IS THE WAY IT HAPPENS, and it is a hazard the worker's own code names. The sole
// detail worker's loop prologue — the `(snap, generation)` clone under the shots lock and the
// `jumped_away` closure (main.rs, just above the `catch_unwind` comment that says a panic there
// "would permanently freeze all full-res / RAW-develop for the session") — runs OUTSIDE the
// `catch_unwind` that guards the decode. A panic there ends the thread, drops `req_rx`, and every
// later `req_tx.send` returns Err.
//
// POST-v0.8.142 THE COST GREW A SECOND HEAD. At the detail site `det_busy` is stored TRUE *before*
// the send (deliberately — no lost wakeup) and cleared only when a Detail is drained. If the send
// fails it is never cleared, and `det_busy` is one of the tick's ACTIVE terms: the tick would then
// name work-in-flight forever, the idle posture this release shipped would be gone for the session,
// and nothing in the default log would say so.
//
// So: send, and if the send fails put back exactly what the send was going to pay for. The lane
// says it died ONCE — a per-tick repeat of the same line would bury the log it belongs in.

/// The two request lanes the rollback guards. Each carries its own once-latch so a dead detail
/// worker and a dead thumb pool are two separate pieces of news, said once each.
#[derive(Clone, Copy)]
pub(crate) enum ReqLane {
    /// The SOLE full-res/detail worker (`req_tx` → main.rs's `req_rx` loop).
    Detail,
    /// The shared thumbnail pool (`thumb_req`) — strip, Selection feeder, grid dock, frost feeder.
    Thumb,
    /// v0.8.183 (W5): the ROI/zoom-tile worker. Its latch is `roi_busy`, stored TRUE before the send
    /// exactly as `det_busy` is, and read by the tick's ACTIVE enumeration as `"roi-worker"`.
    Roi,
    /// v0.8.183 (W5): the GIF decode worker. Its latch is `gif_inflight`, set after the send and
    /// cleared ONLY by a matching result — no folder-swap clear, nothing else touches it — and read
    /// by the tick's ACTIVE enumeration as `"gif-decode"`.
    Gif,
}

impl ReqLane {
    fn said(self) -> &'static AtomicBool {
        static DETAIL_SAID: AtomicBool = AtomicBool::new(false);
        static THUMB_SAID: AtomicBool = AtomicBool::new(false);
        static ROI_SAID: AtomicBool = AtomicBool::new(false);
        static GIF_SAID: AtomicBool = AtomicBool::new(false);
        match self {
            ReqLane::Detail => &DETAIL_SAID,
            ReqLane::Thumb => &THUMB_SAID,
            ReqLane::Roi => &ROI_SAID,
            ReqLane::Gif => &GIF_SAID,
        }
    }
    fn name(self) -> &'static str {
        match self {
            ReqLane::Detail => "detail",
            ReqLane::Thumb => "thumbnail",
            ReqLane::Roi => "zoom-tile",
            ReqLane::Gif => "GIF",
        }
    }
}

/// The once-per-worker-death gate, as its own predicate so it can be tested without emitting a log
/// line: TRUE the first time it sees a latch, FALSE ever after. `swap` rather than load+store —
/// two tick steps can hit the same dead lane in the same tick.
fn first_word(said: &AtomicBool) -> bool {
    !said.swap(true, Ordering::Relaxed)
}

/// Send a worker request, and on failure run `rollback` — which must undo, exactly, the bookkeeping
/// the caller did on the assumption the send would land (the pending/sent insert, and at the detail
/// site the `det_busy` store). Returns whether the request went out.
///
/// The Err arm is reachable ONLY when the receiving worker is gone: every one of these channels is
/// unbounded, so a live receiver cannot refuse. That is why the failure is worth a log line and why
/// one line is enough.
pub(crate) fn send_or_rollback<T>(
    tx: &Sender<T>,
    msg: T,
    lane: ReqLane,
    rollback: impl FnOnce(),
) -> bool {
    if tx.send(msg).is_ok() {
        return true;
    }
    rollback();
    if first_word(lane.said()) {
        log_event(&format!(
            "{} worker gone — request dropped (rolled back; this lane is done for the session)",
            lane.name()
        ));
    }
    false
}

#[cfg(test)]
mod b1_send_rollback_tests {
    use super::{first_word, send_or_rollback, ReqLane};
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// v0.8.143 (B1): A DROPPED RECEIVER GIVES THE REQUEST BACK.
    ///
    /// This is the seam the five call sites were built on, exercised against a REAL dead channel —
    /// drop the receiver and the sender's Err arm is the same one a panicked worker produces, since
    /// a dead worker is precisely a dropped receiver. What the arm must do is put back exactly what
    /// the caller spent on the assumption the send would land, and the second row uses the DETAIL
    /// site's own two-part shape (the `det_sent` remove AND the `det_busy` clear), because that
    /// second half is what pins the v0.8.142 tick at FULL for the session if it is missed.
    ///
    /// FALSIFIER: delete the `rollback()` call from `send_or_rollback` and both dead-lane rows
    /// redden — the id stays latched pending and `det_busy` stays true, which is the shipped bug.
    /// Return `true` from the Err arm and the `is_err` rows redden.
    #[test]
    fn a_dropped_receiver_rolls_the_request_back() {
        // The lanes' once-latches are consumed FIRST — which pins the gate (see the row below) and
        // keeps this test from appending a worker-death line to the real falcon.log.
        assert!(first_word(ReqLane::Thumb.said()), "the thumb lane's one word is unspoken");
        assert!(first_word(ReqLane::Detail.said()), "…and so is the detail lane's");

        // ── the LIVE lane: the request goes out and nothing is rolled back ──
        let (tx, rx) = std::sync::mpsc::channel::<(usize, u64, u8)>();
        let mut pending: HashSet<usize> = HashSet::new();
        pending.insert(7);
        let sent = send_or_rollback(&tx, (7, 1, 0), ReqLane::Thumb, || {
            pending.remove(&7);
        });
        assert!(sent, "a live receiver takes the request");
        assert!(pending.contains(&7), "…and the pending latch STAYS — the worker will clear it");
        assert_eq!(rx.recv().unwrap(), (7, 1, 0), "the worker got the request it was sent");

        // ── the DEAD lane (thumb shape): pending insert rolled back ──
        drop(rx);
        pending.insert(9);
        let sent = send_or_rollback(&tx, (9, 1, 0), ReqLane::Thumb, || {
            pending.remove(&9);
        });
        assert!(!sent, "a dropped receiver is a dead worker");
        assert!(!pending.contains(&9), "the id is NOT left latched pending for the session");
        assert!(pending.contains(&7), "…and the rollback touches only its own id");

        // ── the DEAD lane (detail shape): BOTH halves rolled back ──
        let (dtx, drx) = std::sync::mpsc::channel::<(usize, bool)>();
        drop(drx);
        let mut det_sent: HashSet<usize> = HashSet::new();
        let det_busy = AtomicBool::new(false);
        det_busy.store(true, Ordering::Relaxed); // set busy BEFORE the send, as the site does
        det_sent.insert(3);
        let sent = send_or_rollback(&dtx, (3, false), ReqLane::Detail, || {
            det_sent.remove(&3);
            det_busy.store(false, Ordering::Relaxed);
        });
        assert!(!sent);
        assert!(det_sent.is_empty(), "the shot stays re-requestable");
        assert!(
            !det_busy.load(Ordering::Relaxed),
            "…and det_busy is cleared — a stuck-true one is a v0.8.142 ACTIVE term, so the tick \
             would name work in flight forever and never reach the idle posture again"
        );
    }

    /// The once-per-worker-death gate, as pure logic: true the first time, false ever after. A
    /// per-tick repeat of the same line would bury the log it belongs in.
    ///
    /// FALSIFIER: implement it as `load` + `store` and this row still passes single-threaded — the
    /// `swap` is for two tick steps hitting the same dead lane; drop the negation and it inverts.
    #[test]
    fn the_worker_death_line_is_said_once() {
        let said = AtomicBool::new(false);
        assert!(first_word(&said), "the first sight of a dead lane is news");
        assert!(!first_word(&said), "the second is not");
        assert!(!first_word(&said), "and neither is any later one");
    }
}

/// v0.8.179 (W4 wave 2) — **IS THIS BUFFERED FAST FRAME HELD BY THE PARK THIS TICK?**
///
/// Asked by the two steps that both look at `drain_buf`: `step_upload_fast`, which must not POP a
/// held frame (leaving it in the buffer is the whole hold — see that step), and
/// `step_prefetch_fast`, whose upload-backpressure count must not mistake a parked buffer for a
/// busy upload path. One predicate, because those two answers have to agree exactly: if the
/// prefetch counted held frames as backpressure it would take its early exit for the whole park
/// window, and that exit dispatches NOTHING — including the displayed shot's own fast frame, which
/// every other line of this wave exists to keep free.
///
/// **THE GENERATION TERM.** Only a frame this tick would otherwise PUBLISH is worth holding. A
/// frame from a folder the app has left publishes nothing — `step_upload_fast` drops it at the top
/// of its loop, at no upload-slot cost, which is why a folder swap clears them all in a single tick
/// today — and holding it would keep its id in the prefetch's `buffered` shadow for the whole park
/// window, i.e. stop the NEW folder's frame at that index from being asked for. The park must slow
/// speculation down, not carry a dead folder's ids across a swap.
///
/// The other ways `step_upload_fast` drops a frame (an old-tier lander after a Sub/Super flip, a
/// stale bake, a better-cached id, an id already in flight) are deliberately NOT replicated here:
/// each is within one folder, each shadows an id whose frame is literally in hand, and each
/// self-heals the tick the gate opens. Only the generation crosses a folder boundary.
///
/// **THE FOURTH PARAMETER IS `exempt`, NOT `displayed`** (FIX 2026-09-07 (b)). It was
/// `support::displayed_shot` alone until the owner measured a hover preview waiting three seconds
/// for a frame that had decoded in a tenth of one: a hovered Review tile is far from `c` by
/// definition, so it is never `displayed`, and both of this predicate's callers therefore called
/// its frame speculation. Both now pass `support::fast_frame_exempt` — the displayed set OR the
/// hover preview's live ask — and the L42 rule applies to the name: the parameter is the term, so
/// it is named for the term it now carries. `every_park_site_asks_the_hover_exemption` is the census
/// that keeps the two callers spelling it identically.
#[inline]
pub(crate) fn fast_frame_parked(d: &Decoded, gen_now: u64, fast_hold: bool, exempt: bool) -> bool {
    d.gen == gen_now && support::fast_speculation_held(fast_hold, exempt)
}

/// v0.8.150 (J1): has `at` fallen at least `d` behind the present?
///
/// A named helper rather than an inline `elapsed()` compare so the rate-limit reads the same way at
/// every future call site: TRUE means "long enough ago — go".
pub(crate) fn now_after(at: Instant, d: Duration) -> bool {
    at.elapsed() >= d
}

thread_local! {
    /// A3c (ruling 3): the zoomed tiles' memory budget's growth this tick (the request steps set it; the upload's
    /// eviction reads it, so tiles asked for under the grown budget are not evicted by the old one). 1 = today's.
    pub(crate) static ROI_BUDGET_GROWTH: Cell<f32> = const { Cell::new(1.0) };
}

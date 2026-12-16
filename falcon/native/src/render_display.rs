//! Presents still photos on the stage and advances animated GIF playback.
//! The timer calls `step_gif_advance` and `step_display`.
//!
//! # Readable by others
//! `GifLoad` and `GifPlay` carry the worker reply and playback state, `bake_anim_frames`
//! prepares frames, and `AnimatedGifs` records playback verdicts.
use crate::folder_grid::standin_thumb;
use crate::navigation::zoom_sharp_active;
use crate::*;

// ─────────────────────────── animated GIF playback (formats batch F2) ───────────────────────────
// A GIF is the ONE finished-image source we ANIMATE. The decode (disposal-correct precompose) runs on
// the falcon-gif worker; the tick pulls the ready frame store into a `GifPlay` and cycles it here in
// `step_gif_advance`, presenting each frame via the CPU `from_rgba8` stage path (no nvJPEG / no texture
// upload — GIFs are small). When it owns the stage it returns `true`, and `step_display` no-ops for the
// tick. Deliberately format-generic in shape (an APNG / animated-AVIF path could feed the same `GifPlay`
// off `AnimFrame`s) without hardcoding GIF into the type.
//
// COLOUR MANAGEMENT (v0.8.56, audit RED): every other stage pixel is converted sRGB→output-gamut (the
// fast/detail tiers' GPU `create_texture_cm` pass), so the animated frames must be too — otherwise the
// whole playback dwell renders un-managed on a non-sRGB output, with a visible colour POP at the
// still→animated hand-off. The store is CPU-BAKED once per frame on the falcon-gif worker at install
// time (`bake_anim_frames` → `falcon_color::transform_rgba`, the same matrix + faithful-TRC/inverse-LUT
// maths as the GPU pass and the theme tokens), which keeps the present path untouched and the cost off
// the tick. The store is therefore OUTPUT-GAMUT-BAKED: it carries the (gamut, custom-profile-gen) it was
// baked under, and `anim_store_current` invalidates it on a gamut switch / profile reload mid-playback
// (the tile-gen guard pattern) so a stale-gamut store is dropped + re-requested, never presented.

/// The falcon-gif worker's reply for one decode request.
pub(crate) enum GifLoad {
    /// Precomposed in RAM — the frames (already BAKED to the requested output gamut) + logical size.
    Ready { w: u32, h: u32, frames: Vec<falcon_decode::AnimFrame> },
    /// Over the precompose cap — the viewer shows the static first frame + an honest note (streaming
    /// playback is implemented in falcon-decode's `GifStream` but not wired into the viewer this round).
    TooLarge { w: u32, h: u32, frames: usize },
    /// Decode failed — fall back to the normal static/failed path.
    Failed,
}

/// CPU-bake a decoded animation store from sRGB into the output gamut — the SAME
/// `falcon_color::transform_rgba` maths (gamut matrix + faithful TRC / custom inverse-LUT) the photo
/// pipeline's GPU pass and the theme tokens ride, run ONCE per frame on the falcon-gif worker (never on
/// the tick). A GIF is an sRGB-palette source, so src is always `Srgb`; a no-op when dst is `Srgb`.
/// Alpha is untouched (the frames are opaque). Pinned by the tipgeom rig tests against `transform_rgb8`.
pub(crate) fn bake_anim_frames(frames: &mut [falcon_decode::AnimFrame], dst: falcon_color::Gamut) {
    for f in frames.iter_mut() {
        falcon_color::transform_rgba(&mut f.rgba, falcon_color::Gamut::Srgb, dst);
    }
}

/// THE one install/staleness predicate for a baked animation store: it must belong to THIS shot, THIS
/// folder generation, and be baked for THIS output gamut — and, when that gamut is Custom, THIS
/// custom-profile generation (a profile reload re-bakes; the F3 discipline). Shared by the drain-side
/// install check and the per-tick stale teardown so the two can never disagree; pure so the rig test
/// pins it (incl. the v0.8.56 YELLOW-3 fix: `gen` is part of the key, so a folder swap with a GIF at
/// the SAME index re-requests immediately instead of stalling behind the stale in-flight result).
pub(crate) fn anim_store_current(
    idx: usize,
    gen: u64,
    dst: u32,
    prof_gen: u64,
    c: usize,
    gen_now: u64,
    cur_dst: u32,
    cur_prof_gen: u64,
) -> bool {
    idx == c
        && gen == gen_now
        && dst == cur_dst
        && (falcon_color::Gamut::from_i32(dst as i32) != falcon_color::Gamut::Custom
            || prof_gen == cur_prof_gen)
}

/// ── v0.8.187 (W6, owner ruling D25): WHICH SHOTS THIS LANE HAS PROVED ANIMATED ──────────────────
///
/// The owner ruled an HONEST REFUSAL for rotation on animated GIFs (the lane has no rotation code
/// at all, while the filmstrip tile, the EXIF dims and the web export all turn — so a rotate looked
/// applied everywhere except on the picture itself). A refusal needs a PREDICATE, and the predicate
/// must be the lane's own datum: `GifPlay::animated` is `frames.len() >= 2`, i.e. the real answer.
/// It must never be "the format is GIF" — a STILL, single-frame GIF rotates today and must keep
/// rotating (ledger L42: the name is not the bytes).
///
/// So the answer is REMEMBERED as the lane learns it. Only the CURRENT shot has a player, but both
/// context menus can target another index, and the memo makes every shot the reader has actually
/// visited answerable. FOLDER-SCOPED by the same generation discipline the player itself uses
/// (`anim_store_current`): a read under another generation answers `false`, and the first write of
/// a new generation replaces the set — so it cannot outlive the folder that taught it, and no
/// `apply_scan` line is owed (this store is declared long after that chokepoint).
///
/// WHAT IT DOES NOT COVER, STATED: a shot whose GIF has never been decoded in this folder is not in
/// the set, so its menu rows stay LIT. That is why the refusal also lives at the dispatch
/// chokepoint (`on_rotate_shot`), where it SPEAKS rather than greys — the L21/L26 rule for this
/// round is "grey or speak, never a silent no-op", and the chokepoint is what makes the second half
/// total. A scan-time frame-count probe for every GIF in a folder is the alternative, and it is a
/// per-file container walk on the scan for a refusal the reader meets at most once.
///
/// v1.0.0-rc (FIX 2026-09-07, round X2 / F5) — **AND ITS "NOBODY HAS LOOKED" RECORD CARRIES A
/// WRITTEN SENTINEL.** `#[derive(Default)]` gave `gen = 0`, and the live folder generation ALSO
/// starts at 0 (`main.rs`), so a default record claimed to be the current folder's record. It was
/// harmless only because both sets are empty at birth and "in neither set" already answers `None`
/// — SAFE BY PAYLOAD, NOT BY SENTINEL, which is the `HoverPub` shape one record over: there the
/// derived 0 made every card hide log a hover of shot #0 that never happened. `u64::MAX` is the
/// spelling `HalfFrame` already uses for exactly this, and it cannot collide with a live
/// generation.
pub(crate) struct AnimatedGifs {
    gen: u64,
    animated: HashSet<usize>,
    /// v0.8.187 (X1): the OTHER half of the verdict. Without it the store has two states where the
    /// question has three, and "not in the set" meant both "still" and "nobody has looked" — which
    /// is exactly the gap the on-demand probe closes.
    still: HashSet<usize>,
    /// v0.8.187 (X2): indices whose ANIMATED verdict arrived JUST NOW, drained once by the tick.
    /// A queue rather than a callback because the consequence is a UI act (clear a frozen rotation
    /// delta, then say so) and this struct is decode-tier state with no business speaking.
    proven_animated: Vec<usize>,
    /// The verdicts of the Library's tiles (the roll and the Review panel over it), which have no place in the photo
    /// view's list: by the photo's folder and its name, learnt by the same bounded probe at the same chokepoint
    /// (`main.rs`, `rotate_verdict`) and read the same way (`verdict_named`: three states; `is_named`: the menus'
    /// greying predicate, proven animated only). Not scoped to a folder generation: a folder and a name are the photo
    /// for as long as the window lives.
    named: HashMap<crate::identity::FolderIx, HashMap<String, bool>>,
}

impl Default for AnimatedGifs {
    fn default() -> Self {
        Self {
            gen: u64::MAX,
            animated: HashSet::new(),
            still: HashSet::new(),
            proven_animated: Vec::new(),
            named: HashMap::new(),
        }
    }
}

impl AnimatedGifs {
    fn reset_if_new(&mut self, gen: u64) {
        if self.gen != gen {
            self.gen = gen;
            self.animated.clear();
            self.still.clear();
            self.proven_animated.clear();
        }
    }

    /// Record the verdict for `idx` in folder generation `gen`. Idempotent: a re-note of a verdict
    /// already held enqueues nothing, so the X2 consequence fires ONCE per index per folder.
    pub(crate) fn note(&mut self, gen: u64, idx: usize, animated: bool) {
        self.reset_if_new(gen);
        if animated {
            self.still.remove(&idx);
            if self.animated.insert(idx) {
                self.proven_animated.push(idx);
            }
        } else {
            self.animated.remove(&idx);
            self.still.insert(idx);
        }
    }

    /// The THREE-STATE answer: `Some(true)` animated, `Some(false)` still, `None` nobody has
    /// looked. The chokepoint turns `None` into a real answer with a bounded probe; the menus
    /// deliberately do not (see `is`).
    pub(crate) fn verdict(&self, gen: u64, idx: usize) -> Option<bool> {
        if self.gen != gen {
            return None;
        }
        if self.animated.contains(&idx) {
            Some(true)
        } else if self.still.contains(&idx) {
            Some(false)
        } else {
            None
        }
    }

    /// PROVEN animated — the menus' greying predicate. An unproven row stays LIT on purpose: the
    /// menu is populated on a right-click and must not do file I/O per row, and the chokepoint
    /// behind it now answers truly for every press. Greying on an unknown would be a refusal the
    /// app has not earned.
    pub(crate) fn is(&self, gen: u64, idx: usize) -> bool {
        matches!(self.verdict(gen, idx), Some(true))
    }

    /// v0.8.187 (X2): take the indices whose ANIMATED verdict has just arrived. Empties the queue.
    pub(crate) fn take_proven_animated(&mut self, gen: u64) -> Vec<usize> {
        if self.gen != gen {
            return Vec::new();
        }
        std::mem::take(&mut self.proven_animated)
    }

    /// A Library tile's THREE-STATE answer, by its photo's folder and name (`None`: nobody has looked).
    pub(crate) fn verdict_named(&self, folder: crate::identity::FolderIx, name: &str) -> Option<bool> {
        self.named.get(&folder)?.get(name).copied()
    }

    /// Record a Library tile's verdict.
    pub(crate) fn note_named(&mut self, folder: crate::identity::FolderIx, name: &str, animated: bool) {
        self.named.entry(folder).or_default().insert(name.to_owned(), animated);
    }

    /// PROVEN animated, for a Library tile: the Library menus' greying predicate, as [`AnimatedGifs::is`] is the
    /// photo view's.
    pub(crate) fn is_named(&self, folder: crate::identity::FolderIx, name: &str) -> bool {
        self.verdict_named(folder, name) == Some(true)
    }
}

/// The current shot's decoded GIF frame store + playback cursor. Lives in an `Rc<RefCell<Option<..>>>`;
/// dropped the moment navigation leaves the shot (frees the frame store — the teardown hook).
pub(crate) struct GifPlay {
    idx: usize, // the shot index this player belongs to
    gen: u64,   // folder generation (a rescan invalidates it)
    dst: u32,   // output-gamut index the store is BAKED for (a switch invalidates it)
    prof_gen: u64, // custom-profile generation the bake read (Custom only; a reload invalidates it)
    w: u32,
    h: u32,
    frames: Vec<falcon_decode::AnimFrame>,
    /// Each frame's picture, made the first time the frame is shown ([`GifPlay::picture`]).
    pictures: Vec<Option<slint::Image>>,
    cur: usize,
    accum_ms: f64,
    last: Instant,
    presented: bool, // has `cur` been pushed to the stage yet?
    animated: bool,  // ≥ 2 frames — only then do we own the stage
    total_frames: usize,
    too_large: bool,
}

impl GifPlay {
    fn from_load(idx: usize, gen: u64, dst: u32, prof_gen: u64, load: GifLoad, now: Instant) -> Self {
        match load {
            GifLoad::Ready { w, h, frames } => {
                let total = frames.len();
                GifPlay {
                    idx, gen, dst, prof_gen, w, h, frames, pictures: vec![None; total], cur: 0, accum_ms: 0.0, last: now,
                    presented: false, animated: total >= 2, total_frames: total, too_large: false,
                }
            }
            GifLoad::TooLarge { w, h, frames } => GifPlay {
                idx, gen, dst, prof_gen, w, h, frames: Vec::new(), pictures: Vec::new(), cur: 0, accum_ms: 0.0, last: now,
                presented: false, animated: false, total_frames: frames, too_large: true,
            },
            GifLoad::Failed => GifPlay {
                idx, gen, dst, prof_gen, w: 0, h: 0, frames: Vec::new(), pictures: Vec::new(), cur: 0, accum_ms: 0.0, last: now,
                presented: false, animated: false, total_frames: 0, too_large: false,
            },
        }
    }

    /// The current frame's picture. It is made the first time the frame is shown, and the frame's pixels move into
    /// it (a frame is in memory once); every later loop shows the same picture, so the renderer finds the texture it
    /// keeps for it (the vendored renderer's `picture_cache.rs`) instead of uploading the frame again.
    fn picture(&mut self) -> slint::Image {
        let (w, h, cur) = (self.w, self.h, self.cur);
        let frame = &mut self.frames[cur];
        self.pictures[cur].get_or_insert_with(|| image_from_rgba(&std::mem::take(&mut frame.rgba), w, h)).clone()
    }

    /// The honest panel line for this GIF.
    fn anim_info(&self) -> String {
        // Language packs (round 2): counted messages whose two English forms are the same, so
        // English keeps "frames" at any count while a pack can pluralise.
        if self.too_large {
            tr_plural!(self.total_frames, "GIF, {n} frames (too large to animate)", "GIF, {n} frames (too large to animate)")
        } else if self.animated {
            tr_plural!(self.total_frames, "Animated GIF, {n} frames", "Animated GIF, {n} frames")
        } else {
            "GIF".to_string()
        }
    }

    /// Advance the cursor by real elapsed time, honouring each frame's (already-clamped) delay. A frame
    /// change clears `presented` so the next present pushes the new frame. Bounded catch-up: a huge dt
    /// (app backgrounded) never spins — it drops to a single step.
    fn advance(&mut self, now: Instant) {
        let dt = now.saturating_duration_since(self.last).as_secs_f64() * 1000.0;
        self.last = now;
        if self.frames.len() <= 1 {
            return;
        }
        self.accum_ms += dt;
        let mut guard = 0usize;
        loop {
            let d = (self.frames[self.cur].delay_ms.max(10)) as f64;
            if self.accum_ms < d {
                break;
            }
            self.accum_ms -= d;
            self.cur = (self.cur + 1) % self.frames.len();
            self.presented = false;
            guard += 1;
            if guard > self.frames.len() {
                self.accum_ms = 0.0; // a pathological dt — resync instead of spinning
                break;
            }
        }
    }
}

/// Build a Slint image from a packed RGBA8 buffer (the CPU stage path for a GIF frame).
fn image_from_rgba(rgba: &[u8], w: u32, h: u32) -> slint::Image {
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(w, h);
    buf.make_mut_bytes().copy_from_slice(rgba);
    slint::Image::from_rgba8(buf)
}

/// Drive animated-GIF playback. Returns `true` when it OWNS the stage this tick (a single-view, ≥2-frame
/// GIF with a ready player) — the caller then skips `step_display`'s present. Frozen (no advance) while
/// zoomed so ROI reflects the shown frame; in compare it yields to the normal static-first-frame path.
/// The one-time decode + the sRGB→output-gamut bake run on the falcon-gif worker (never on the tick);
/// `cur_dst` is the live output-gamut index — a store baked for anything else is stale (v0.8.56 RED fix).
pub(crate) fn step_gif_advance(
    app: &MainWindow,
    c: usize,
    gen_now: u64,
    cur_dst: u32,
    now: Instant,
    shots: &[Shot],
    player: &RefCell<Option<GifPlay>>,
    inflight: &Cell<Option<(usize, u64)>>, // (shot, folder gen) — the YELLOW-3 fix: gen-tagged
    req_tx: &std::sync::mpsc::Sender<(usize, u64, std::path::PathBuf, u32)>,
    res_rx: &std::sync::mpsc::Receiver<(usize, u64, u32, u64, GifLoad)>,
    compare: bool,
    zoomed: bool,
    shown: &RefCell<Option<support::ShownRec>>,
    shown_dims: &RefCell<(u32, u32)>,
    shown_standin: &Cell<bool>,
    photo_count: &Cell<u64>,
    // v0.8.187 (W6): where this lane records what only it can know — that shot `c` really is an
    // ANIMATED GIF (>= 2 frames). Read by both context menus' Rotate rows, by the rotate dispatch's
    // refusal and by the hi-res zoom gate. See [`AnimatedGifs`].
    animated: &RefCell<AnimatedGifs>,
    // v0.8.185 (B1): the develop-config epoch, stamped into the present record like every other
    // present (see `support::ShownRec`). A GIF is not develop-config dependent — its bake is keyed
    // on the output gamut through `anim_store_current`, which drops the player on a switch — so the
    // stamp is here for ONE reason: the record has one shape, written by one kind of statement, so
    // `step_display` can never read a record this path wrote and mistake a stale epoch for a live one.
    det_epoch: &AtomicU64,
) -> bool {
    // The profile generation the CURRENT bake must have read (Custom output only; cheap atomic load).
    let cur_prof_gen = falcon_color::custom_profile_gen();
    // 1) Drain any completed decodes. A result for the CURRENT shot+folder, baked for the CURRENT
    //    gamut(+profile), installs the player; a stale one (navigated away / rescanned / gamut switched
    //    mid-flight) is dropped — the request step below then re-requests with the fresh gamut. Either
    //    way its in-flight marker clears, keyed (idx, gen) so only the matching request is released.
    while let Ok((idx, gen, dst, prof_gen, load)) = res_rx.try_recv() {
        if inflight.get() == Some((idx, gen)) {
            inflight.set(None);
        }
        if anim_store_current(idx, gen, dst, prof_gen, c, gen_now, cur_dst, cur_prof_gen) {
            *player.borrow_mut() = Some(GifPlay::from_load(idx, gen, dst, prof_gen, load, now));
        }
    }
    // 2) Teardown: drop a player left behind by navigation / a rescan / an output-gamut switch or a
    //    custom-profile reload mid-playback (frees the frame store; a re-request re-bakes fresh).
    let stale = player.borrow().as_ref().is_some_and(|p| {
        !anim_store_current(p.idx, p.gen, p.dst, p.prof_gen, c, gen_now, cur_dst, cur_prof_gen)
    });
    if stale {
        *player.borrow_mut() = None;
    }
    let is_gif = shots.get(c).is_some_and(|s| s.kind == SrcKind::Gif);
    if !is_gif {
        app.set_anim_info(slint::SharedString::default());
        return false;
    }
    // 3) No player yet → request the decode once (single view only) and let the normal tiers show the
    //    (colour-managed) static first frame meanwhile. The in-flight key is (c, gen_now): a folder swap
    //    with a GIF at the same index mismatches on gen and re-requests IMMEDIATELY (YELLOW 3); a gamut
    //    switch mid-flight waits for the old result to drain (rejected above → marker clears → re-request
    //    next tick with the fresh gamut) so duplicates stay bounded.
    if player.borrow().is_none() {
        if !compare && inflight.get() != Some((c, gen_now)) {
            if let Some(p) = shots.get(c).and_then(|s| s.jpg.clone()) {
                // v0.8.183 (W5): the latch goes in FIRST and comes back out if the send did not
                // land, the v0.8.143 (B1) shape. `inflight` is cleared only by a matching result, so
                // a dead worker left it Some for the session — and `frame_control.rs`'s posture enumeration
                // reads it as `"gif-decode"`, i.e. the tick would name work in flight forever and
                // never reach the idle posture again: 62.5 wake-ups/s instead of 8, for the rest of
                // the session, with GIF playback silently dead and no honest line anywhere.
                inflight.set(Some((c, gen_now)));
                send_or_rollback(req_tx, (c, gen_now, p, cur_dst), ReqLane::Gif, || {
                    inflight.set(None);
                });
            }
        }
        app.set_anim_info("GIF".into());
        return false;
    }
    // 4) Have the player. Publish the panel line; a non-animated / too-large / compare case yields the
    //    stage to the normal static path (but keeps the player so we don't re-request).
    let mut pl = player.borrow_mut();
    let p = pl.as_mut().expect("player present");
    app.set_anim_info(p.anim_info().into());
    // ── v0.8.187 (W6): RECORD THE LANE'S OWN ANSWER, ABOVE THE COMPARE YIELD ─────────────────────
    // Deliberately above the `!p.animated || compare` return: `animated` is a property of the FILE,
    // not of the mode the viewer happens to be in, and the two context menus can be opened from
    // compare. `p.animated` is the datum — never `kind == Gif`, which would refuse a still GIF the
    // app rotates correctly today (L42).
    //
    // v0.8.187 (X1): BOTH verdicts are filed now, not only the animated one. The lane is the
    // authority — it has the decoded frame store in hand — so a `still` answer recorded here is
    // what stops the chokepoint's probe ever running for a shot the reader has actually viewed.
    animated.borrow_mut().note(gen_now, c, p.animated);
    if !p.animated || compare {
        return false;
    }
    // 5) Single-view animated GIF → own the stage. Advance unless frozen (zoomed → ROI shows this frame).
    if zoomed {
        p.last = now; // freeze: consume elapsed time without advancing
    } else {
        p.advance(now);
    }
    if !p.presented {
        let prev_idx = shown.borrow().as_ref().map(|(i, _, _)| *i);
        app.set_photo(p.picture());
        *shown.borrow_mut() = Some((c, true, det_epoch.load(Ordering::Relaxed)));
        *shown_dims.borrow_mut() = (p.w, p.h);
        shown_standin.set(false);
        p.presented = true;
        if prev_idx != Some(c) {
            photo_count.set(photo_count.get() + 1);
            let aspect = p.w as f32 / p.h.max(1) as f32;
            place_photo(app, (p.w, p.h), PhotoShape::source(aspect), true, None, None, zoomed && prev_idx.is_some());
        }
    }
    // 6) A playing GIF is real, decoded content: it's ready, not loading, not stale/unsupported/failed.
    app.set_cur_unsupported(false);
    app.set_cur_failed(false);
    if !app.get_photo_ready() {
        app.set_photo_ready(true);
    }
    if app.get_cur_loading() {
        app.set_cur_loading(false);
    }
    if app.get_stage_stale() {
        app.set_stage_stale(false);
    }
    true
}

fn failure_note(is_cloud: bool, is_heic: bool, quick: Option<bool>, sharp: Option<bool>) -> String {
    if is_cloud {
        // v0.9.3 (§66): the cloud provider is named from the platform table (Windows="OneDrive",
        // pinned byte-identical). v0.9.4: the composition is the pure `cloud_not_downloaded_text`
        // helper so `windows_strings_unchanged` pins THIS production string, not a re-typed copy.
        // The other two branches carry no OS-specific token.
        crate::platform::cloud_not_downloaded_text()
    } else if (quick.is_some() || sharp.is_some()) && quick != Some(false) && sharp != Some(false) {
        i18n::tr("This photo needs more memory than is free right now").to_string()
    } else if is_heic {
        // v0.9.9: per-OS — Windows names the installable extension, macOS (Image I/O built in)
        // reads it as a corrupt/unsupported-variant file. Pinned by windows_strings_unchanged.
        crate::platform::heic_decode_failed_text()
    } else {
        i18n::tr("Couldn't decode this file — it may be corrupt or unreadable").to_string()
    }
}


/// 7) display: prefer full-res whenever it's cached and we're not fast-scrubbing (full-res-first); a
///    held scrub stays on the fast tier (no full/fast flicker). Re-shows when the fast frame's resolution
///    changed under us (adaptive re-decode). On a NEW photo: bump fps, reset zoom (single view), sync cull UI.
pub(crate) fn step_display(
    app: &MainWindow,
    camera: &crate::camera_view::CameraViews,
    c: usize,
    gen_now: u64, // F4: fast_failed is (gen, idx)-keyed
    shots: &[Shot],
    scrubbing: &RefCell<bool>,
    detail: &RefCell<DetailCache>,
    cache: &RefCell<FastCache>,
    shown: &RefCell<Option<support::ShownRec>>,
    shown_dims: &RefCell<(u32, u32)>,
    shown_standin: &Cell<bool>,
    photo_count: &Cell<u64>,
    thumb_cache: &RefCell<ThumbCache>,
    fast_failed: &Mutex<HashSet<(u64, usize)>>, // F4: (gen, idx)-keyed like thumb_failed
    det_failed: &RefCell<HashSet<usize>>,
    memory: (bool, bool), // quick and sharp memory refusals (the sharp one is of this visit; the quick one stays until the photo list is rebuilt, by another folder or a re-sort, or Retry)
    cloud_tagged: &RefCell<HashSet<usize>>, // v0.8.24 (D2): live cloud-placeholder set → the "not downloaded" wording
    pan_carry: &Cell<Option<PanCarry>>,
    gif_active: bool, // formats batch F2: the animated-GIF path owns the stage this tick → no-op
    // v0.8.91 (H3): the live rotation state — the present path drops a fast frame whose baked
    // turns no longer match (mirrors the drains' `turns != rot.effective(id)` guard), so a
    // stale-oriented frame can never present NOR set img-aspect from transposed dims.
    rot: &RotState,
    // v0.8.185 (B1): the DEVELOP-CONFIG epoch (`det_epoch`) — the third term of the present record
    // and the reason a RAW/JPG flip under the §43 zoomed hold now reaches the stage at all. Read
    // Relaxed, like every other tick-side read of this atomic (`step_upload_drain`,
    // `step_prefetch_detail`): the six handlers that bump it are UI-thread callbacks, i.e. THIS
    // thread — the Release/Acquire pair exists for the decode WORKERS, and has nothing to order here.
    det_epoch: &AtomicU64,
    // R6 (Delete round): the photo a delete's take-out landed on, which doesn't hold for sharp.
    preview_landing: &RefCell<Option<String>>,
    source_aspect: impl Fn(usize, &Shot) -> Option<f32>,
) {
    // The animated-GIF path (step_gif_advance) owns the stage + its signals this tick; don't fight it.
    if gif_active {
        return;
    }
    // A recognised-but-undecodable source (AVIF/JXL/…) never produces a decoded frame, so the stage
    // shows a placeholder instead. Flag it every tick (Slint dedups the setter) so the badge tracks nav.
    let unsupported = shots.get(c).is_some_and(|s| s.is_unsupported());
    app.set_cur_unsupported(unsupported);
    if unsupported {
        // Name the actual format in the placeholder ("HEIC is currently unsupported") rather than a
        // generic notice — built here since the slint! macro has no string interpolation.
        let fmt = shots.get(c).and_then(|s| s.finished_format()).unwrap_or_default();
        let note = if fmt.is_empty() {
            i18n::tr("This format is currently unsupported").to_string()
        } else {
            tr_format!("{format} is currently unsupported", format = fmt)
        };
        app.set_cur_unsupported_note(note.into());
    }
    // §43 zoomed "Always sharp": in the single view, present ONLY the sharp detail tier — even
    // mid-scrub (the rate-cap in step_scrub_advance paces the browse to the decode rate) — and
    // while c's detail hasn't landed, HOLD the last sharp frame on stage instead of falling back
    // to the blurry fast proxy / thumb stand-in (the blur flash this mode exists to remove).
    // Failed/unsupported shots still present their placeholder below, so a bad file can't wedge
    // the hold; unzoomed (or compare, which has its own detail path) is exactly the old behavior.
    //
    // v0.8.123 (I3, OWNER-RULED 2026-07-28) — THIS HOLD IS THE OPT-IN, AND ITS OPT-OUT SHIPS. The
    // owner's ruling on the zoomed arrow-hold stall was "same as mouse wheel, but make the
    // always-sharp idea toggleable in settings". Both halves already exist as the browse-speed
    // popup's "When zoomed" control: DEFAULT Speed = the wheel grammar (`zoom_sharp` false here, so
    // the cached fast frame presents and detail sharpens after the landing), opt-in "Always sharp" =
    // this block. The ZOOMED half of the stall he reported is this hold doing exactly what it
    // promises on a lane whose full-res costs seconds — he had the opt-in on. The UNZOOMED half was
    // a SEPARATE defect and is not excused by the opt-in: an unzoomed key-hold set `scrubbing`, shut
    // the detail tier's gate, and ran one full unrationed costly decode per shot PASSED — fixed as
    // I2 (`costly_c` / `support::detail_tier_gated`). Nothing about the hold changes in v0.8.123;
    // what changes is that the mode now SAYS so on slow formats (`support::zoom_sharp_slow_note`)
    // and that its rate cap can finally measure such a lane instead of rejecting every landing as a
    // stall (I4, `DETAIL_FPS_MAX_GAP_S`).
    //
    // R6 (Delete round; owner chose A): the landing after a delete doesn't hold: the preview shows at
    // once and sharpens in place. The hold stays for arrows.
    let epoch_now = det_epoch.load(Ordering::Relaxed);
    let zoom_sharp = zoom_sharp_active(app);
    let want_full = (!*scrubbing.borrow() || zoom_sharp) && detail.borrow().contains_key(&c);
    let cache = cache.borrow();
    let fast = cache.get(&c).filter(|entry| entry.turns == rot.effective_from(c, false));
    let finished = shots.get(c).is_some_and(|shot| {
        shot.has_jpg && !(shot.has_raw && app.get_raw_mode())
    });
    let camera_frame = fast.filter(|_| !want_full && finished).and_then(|_| camera.stage(c, &cache));
    let final_camera = app.get_zoom() <= 1.0
        && camera_frame.as_ref().is_some_and(|(_, final_picture)| *final_picture);
    let on_landing = support::on_preview_landing(preview_landing, shots.get(c).map(|s| s.name.as_str()));
    let hold_sharp = zoom_sharp && !want_full && !on_landing;
    let key = (c, want_full, epoch_now);
    let main = if final_camera {
        camera_frame.as_ref().map(|(img, _)| {
            let size = img.size();
            (img.clone(), size.width, size.height)
        })
    } else if want_full {
        // (H3 note, CORRECTED v0.8.183 — W8) DetailCache carries no baked-turns field: its inserts
        // are drain-guarded (`turns != rot.effective(id)` drops the lander) and every rotation
        // mutation evicts the shot synchronously (rotate_invalidate/_all, same UI thread), so an
        // entry here is live-turns by construction — there is nothing to re-check.
        //
        // **THAT WAS FALSE UNTIL v0.8.183, and the counter-example is an ordinary RAW+JPG folder.**
        // `rot.base` was ONE map written by three drains from two sources of truth: the thumb and
        // fast drains wrote the finished image's EXIF, the detail drain in RAW mode wrote the RAW's
        // own metadata orientation. A cross-tier `note_base` is a mutation of `effective` that
        // evicts NOTHING — so once a thumb landing re-wrote the base under an entry cached at the
        // RAW's turns, this cache held a full-res frame baked at an orientation `effective` no
        // longer agreed with, it presented from here unfiltered (the fast branch below DOES filter),
        // and no path ever re-checked it: a wrong-orientation photograph on the stage with nothing
        // to correct it. W8 gave each source its own slot, so the only writer of the base this
        // entry was baked at is the tier that baked it, and a develop-mode flip goes through
        // `det_epoch` + `clear_developed` — which is what makes the sentence above true rather than
        // merely intended.
        detail.borrow().get(&c).map(|(i, w, h)| (i.clone(), *w, *h))
    } else if hold_sharp {
        None // hold: keep the previous sharp frame; c presents when its detail lands
    } else {
        // v0.8.91 (H3): mirror the fast prefetch want-filter (see the step_upload_fast wanted
        // scan) — an entry whose baked turns no longer match the live effective value reads as
        // ABSENT here, exactly like the drains drop a stale-turns lander. It neither presents
        // nor sets img-aspect (a transposed w/h would poison the aspect + the carry decision);
        // the want-filter already re-decodes/re-uploads it, so this self-heals within a tick.
        fast.filter(|entry| entry.rendition.source().is_none())
            .map(|e| (e.img.clone(), e.w, e.h))
    };
    // N3: a SUPPORTED shot whose decode actually FAILED at runtime (corrupt / HEIC no OS codec) — NOT
    // the `is_unsupported` static case. Signalled once a tier has latched a failure AND neither tier
    // holds a frame; without this the stage/name/badges froze on the PREVIOUS shot while cull keys
    // targeted this index. (No frame during normal loading → not yet in either latch → no false card.)
    drop(cache);
    // A real error on either tier takes precedence over a memory miss.
    let reason = |failed: bool, oom: bool| if failed { Some(false) } else { oom.then_some(true) };
    let quick = reason(fast_failed.lock().unwrap_or_else(|p| p.into_inner()).contains(&(gen_now, c)), memory.0);
    let sharp = reason(det_failed.borrow().contains(&c), memory.1);
    let failed = !unsupported && main.is_none() && (quick.is_some() || sharp.is_some());
    app.set_cur_failed(failed);
    // v0.8.44 (G9): which failure FAMILY — a cloud placeholder awaiting download renders the CALM
    // card variant (neutral cloud glyph/border, no manual-retry line; the auto-retry sweep is
    // already running). Always set — false whenever not failed — so a stale flag can't calm a
    // genuine decode failure on the next shot.
    let is_cloud = failed && cloud_tagged.borrow().contains(&c);
    app.set_cur_cloud(is_cloud);
    if failed {
        // v0.8.24 (D2): a cloud (OneDrive) placeholder that failed to decode = the file isn't downloaded
        // (offline / sync paused), NOT a corrupt file — say the truth, and note the auto-retry sweep
        // (step_cloud_retry) so a permanent-looking dead-end reads as a transient, self-healing state.
        let is_heic = shots.get(c).is_some_and(|s| matches!(s.kind, SrcKind::Heic));
        app.set_cur_failed_note(failure_note(is_cloud, is_heic, quick, sharp).into());
    }
    // v0.8.185 (B1): the once-per-landing latch shared by the placeholder arm and the stand-in's
    // own gate — "the stage does not already hold c's NON-frame under the current develop config".
    // ONE derivation with two readers, because they ask one question (the two hand-written copies
    // this replaces were the same expression twice).
    let standin_slot_free = *shown.borrow() != Some((c, false, epoch_now));
    // Present a decoded frame, OR — for an undecodable/failed source with no frame — a cleared stage +
    // the placeholder (presented once per landing; keyed (c,false,epoch) so it doesn't re-run every tick).
    let placeholder_wanted = (unsupported || failed) && main.is_none();
    // G1 instant stand-in: a supported shot with NO decoded frame yet presents its RAM 256px
    // thumbnail immediately (the filmstrip almost always decoded it) — the stage is never a
    // stale previous shot wearing the new shot's label. Keyed (c,false,epoch) + real thumb dims, so
    // the real fast frame still presents via dims_changed and detail via key-change; the
    // `shown_standin` flag keeps `photo-ready` false (a thumb can't be focus-checked).
    let accepts_standin = !unsupported && !failed && !hold_sharp && main.is_none();
    let camera_standin = camera_frame.as_ref().filter(|(img, _)| {
        accepts_standin && (standin_slot_free || !crate::soft_edge_wire::Picture::same(&app.get_photo(), img))
    });
    let standin = if let Some((img, _)) = camera_standin {
        Some(img.clone())
    } else if accepts_standin && standin_slot_free {
        // (H3 note) the thumb cache carries no turns field either: thumbs are CPU-rotated at
        // decode, their drain drops a stale-orientation lander (`applied != rot.compose`), and
        // rotation mutations evict the shot's thumb synchronously — live-turns by construction.
        //
        // v0.8.106 (Round-A final check): …but it DOES carry a CM bake key — see `standin_thumb`.
        standin_thumb(&thumb_cache.borrow(), c, support::cm_bake_key(app.get_output_gamut()))
    } else {
        None // §43 hold_sharp: a 256px thumb is the opposite of "always sharp" — hold instead
    };
    let main_some = main.is_some();
    // The `shown_standin` term is the fix for a same-dims stand-in→real transition: when the
    // source's long side ≤ THUMB_DIM the 256px thumb stand-in and the real fast frame have
    // IDENTICAL dims, so neither `!same_key` (key stays (c,false,epoch)) nor `dims_changed` fires and
    // the real frame would never present — leaving photo-ready stuck false (zoom/pan/1:1 dead)
    // over a stand-in. Presenting whenever the on-stage pixels are a stand-in and a real frame
    // now exists clears shown_standin (had_main=true) and is a no-op re-present in the common
    // >256px case (dims_changed already covers it).
    // v0.8.185 (B1): those four arms are now ONE pure predicate — `support::present_decision`,
    // whose key carries the DEVELOP EPOCH the two-term key could not (the owner's zoomed RAW/JPG
    // flip). Its doc-comment is this gate's; the note above stays for the history it explains.
    // Read out of the cells first: the gate is pure, and nothing may hold a borrow into the body.
    let shown_now = *shown.borrow();
    let shown_dims_now = *shown_dims.borrow();
    let main_dims = main.as_ref().map(|(_, w, h)| (*w, *h));
    let decision = support::present_decision(
        shown_now,
        shown_dims_now,
        shown_standin.get() && !final_camera,
        key,
        main_dims,
        placeholder_wanted,
        standin.is_some(),
        standin_slot_free,
    );
    let camera_changed = final_camera && main.as_ref().is_some_and(|(img, _, _)| !crate::soft_edge_wire::Picture::same(&app.get_photo(), img));
    if decision.presents() || camera_changed {
        let prev_idx = shown.borrow().as_ref().map(|(i, _, _)| *i);
        let had_main = main.is_some();
        let (img, w, h) = main.or_else(|| {
            standin.as_ref().map(|t| {
                let sz = t.size();
                (t.clone(), sz.width, sz.height)
            })
        })
        .unwrap_or_else(|| (slint::Image::default(), 0, 0));
        app.set_photo(img);
        // v0.8.167: THE ARRIVAL TAG. This is the one statement in the app that puts a new picture
        // on the stage, so the next frame Slint draws is the one that must sample that texture —
        // the frame a user calls "the photo appearing", and the only one whose gap a publish can
        // possibly be inside. `frameprof:` reports its distribution separately (`arr p95=… n=…`),
        // which is the permanent answer to "is the tail the arrivals or the animation?" that the
        // 08-06 campaign had to infer from a correlation. Zero-cost with the profiler unarmed.
        //
        // v0.8.168 (F2) — AND ONLY FOR A REAL FRAME. The block above admits three kinds of present,
        // and the tag was taking all three: the 256 px THUMB STAND-IN (`standin.is_some()`, which
        // fires on very nearly every cold navigation and has no publish anywhere inside its gap —
        // it is a ~200 KB texture that was already resident) and the failed-shot PLACEHOLDER
        // (`slint::Image::default()`, no texture at all). Both are cheap frames, and folding cheap
        // frames into `arr` moves its percentile DOWN — toward "the arrivals are fine", which is
        // precisely the wrong reading for the instrument that exists to find the publish tail.
        //
        // v0.8.185 (W3) — AND THERE IS NOW A THIRD CHEAP PRESENT, WHICH THIS ROUND CREATED. B1's
        // epoch term buys the fast branch one redundant re-present per epoch bump at fit: the SAME
        // cached texture, re-handed to Slint because the develop config moved under it. No decode, no
        // staging, no publish in its gap — and the three controls that provoke it (Resolution limit,
        // Adaptive Hi-Res, Simulate VRAM) are precisely the ones a mid-run A/B campaign moves, so
        // `had_main` alone would have quietly diluted `arr` exactly while it was being read. That is
        // why the discriminator is no longer a local bool: `support::present_decision` returns
        // `Present::Arrival` / `Present::Untagged` and owns all three exclusions in one place, with
        // the reachability argument that makes the third one exact (every epoch bump empties the
        // detail cache, so a redundant re-present is always FAST-branch — the detail branch's
        // new-epoch landing is a genuine 45 MP publish and stays tagged). `had_main` remains what it
        // always was, for the record write and the stand-in latch below.
        if decision.is_arrival() {
            support::note_frame_arrival();
        }
        *shown.borrow_mut() = Some(if had_main { key } else { (c, false, epoch_now) });
        *shown_dims.borrow_mut() = (w, h);
        // Keep the camera's provenance even when it finishes the fit. An equal-sized
        // browsing frame still owes a present when it replaces the camera's picture.
        shown_standin.set(!had_main || final_camera);
        if prev_idx != Some(c) {
            photo_count.set(photo_count.get() + 1); // a distinct photo was shown → nav/scrub fps
        }
        let distinct = prev_idx != Some(c);
        let first_pixels = distinct || shown_dims_now == (0, 0);
        let zoomed = app.get_zoom() > 1.0 && !app.get_compare();
        // A held key or wheel can advance after bookkeeping. Capture the outgoing picture
        // while its geometry is live, including a header that arrived while it was on screen.
        let navigating = zoomed && distinct && prev_idx.is_some();
        let carry = pan_carry.take().filter(|_| zoomed);
        let known = |idx| shots.get(idx).and_then(|shot| source_aspect(idx, shot));
        if w == 0 || h == 0 {
            pan_carry.set(carry.or_else(|| navigating.then(|| PanCarry::capture(app))));
            if let Some(aspect) = prev_idx.filter(|_| navigating && shown_dims_now.0 > 0).and_then(known) {
                app.set_zoom_source_aspect(aspect);
                app.set_zoom_source_error(0.0);
            }
        } else {
            let source = known(c);
            let sample = if !want_full && shots.get(c).is_some_and(|shot| shot.has_raw) && app.get_raw_mode() {
                PhotoSample::FinishedPreviewOfRaw
            } else if had_main && !final_camera {
                PhotoSample::Resized
            } else {
                PhotoSample::Thumbnail
            };
            let shape = PhotoShape::from_frame((w, h), sample, source);
            let outgoing = if navigating && shown_dims_now.0 > 0 && source != Some(app.get_view_aspect()) {
                prev_idx.and_then(known)
            } else { None };
            let same_config = shown_now.is_some_and(|(_, _, old_epoch)| old_epoch == epoch_now);
            place_photo(app, (w, h), shape, first_pixels, carry, outgoing,
                navigating || (zoomed && !first_pixels && same_config));
        }
    }
    // G1 (P0) the shared signals, recomputed AFTER the present decision each tick:
    //  photo-ready = the stage holds c's own REAL frame (fast or detail — zoom-on-stop over the
    //                proxy stays live; a thumb stand-in / placeholder / stale frame does not).
    //  cur-loading = a supported shot still decoding (drives the "Loading…" pill).
    //  stage-stale = nothing of c is on stage at all — the previous shot's pixels are visible
    //                (drives the dim scrim; the Rust cull gate checks the same shown-index).
    let shown_idx = shown.borrow().as_ref().map(|(i, _, _)| *i);
    let ready = main_some && shown_idx == Some(c) && (final_camera || !shown_standin.get());
    let loading = !unsupported && !failed && !main_some && shots.get(c).is_some();
    if app.get_photo_ready() != ready {
        app.set_photo_ready(ready);
    }
    if app.get_cur_loading() != loading {
        app.set_cur_loading(loading);
    }
    // §43: the hold is INTENTIONAL staleness — the previous sharp frame stands in by design at
    // up to ~12 fps, so the stale dim-scrim (which would strobe at that rate) is suppressed; the
    // "Loading…" pill (cur-loading) still reports honestly, and the G1 cull gate still protects
    // rating (photo-ready stays false until c's own sharp frame is up).
    let stale = loading && shown_idx != Some(c) && !hold_sharp;
    if app.get_stage_stale() != stale {
        app.set_stage_stale(stale);
    }
}

/// Choose the photo rectangle before Slint draws the landing. Fit retains its first texture's
/// box. In a zoomed browse every resolution fills the same source-coordinate rectangle.
fn place_photo(app: &MainWindow, dims: (u32, u32), incoming: PhotoShape, first: bool,
    carry: Option<PanCarry>, outgoing: Option<f32>, keep_view: bool) {
    let frame = dims.0 as f32 / dims.1 as f32;
    let previous = carry.map(|old| old.aspect).or_else(|| keep_view.then(|| app.get_view_aspect()));
    let (aspect, shape) = if incoming.error == 0.0 && previous == Some(incoming.aspect) {
        (incoming.aspect, incoming)
    } else if let Some(rectangle) = previous {
        let evidence = outgoing.map(PhotoShape::source).unwrap_or_else(|| PhotoShape {
            aspect: app.get_zoom_source_aspect(), error: app.get_zoom_source_error(),
        });
        evidence.place(rectangle, incoming)
    } else { (incoming.aspect, incoming) };
    let carry = carry.or_else(|| (keep_view && previous != Some(aspect)).then(|| PanCarry::capture(app)));
    if first { app.set_img_aspect(frame); }
    if previous != Some(aspect) || app.get_zoom_aspect() <= 0.0 { app.set_zoom_aspect(aspect); }
    app.set_zoom_source_aspect(shape.aspect);
    app.set_zoom_source_error(shape.error);
    if (!first && carry.is_none()) || app.get_compare() { return; }

    let (iw, ih) = (app.get_img_w(), app.get_img_h());
    let (sw, sh) = (app.get_stage_w(), app.get_stage_h());
    let (px, py) = if let Some(old) = carry {
        let (mut px, mut py) = support::carry_pan(old, aspect, iw, ih);
        support::clamp_pan(&mut px, &mut py, iw, ih, sw, sh);
        (px, py)
    } else {
        support::pan_after_rotation(app.get_pan_x(), app.get_pan_y(), iw, ih, sw, sh)
    };
    if px != app.get_pan_x() { app.set_pan_x(px); }
    if py != app.get_pan_y() { app.set_pan_y(py); }
}

#[cfg(test)]
#[path = "render_display_gif_picture_tests.rs"]
mod gif_picture_tests;

#[cfg(test)]
mod animated_gifs_tests {
    use super::AnimatedGifs;

    #[test]
    fn round272_first_picture_failure() {
        use crate::{i18n, render_display::failure_note};
        let memory = Some(falcon_decode::is_oom(&falcon_decode::DecodeError::Oom.into()));
        let other = Some(false);
        let ordinary = "Couldn't decode this file — it may be corrupt or unreadable";
        i18n::use_english();
        for (quick, sharp) in [(other, None), (None, other), (other, memory), (memory, other)] {
            assert_eq!(failure_note(false, false, quick, sharp), ordinary);
            assert_eq!(failure_note(false, true, quick, sharp), crate::platform::heic_decode_failed_text());
        }
        for (quick, sharp) in [(memory, None), (None, memory), (memory, memory)] {
            i18n::use_english();
            assert_eq!(failure_note(true, true, quick, sharp), crate::platform::cloud_not_downloaded_text());
            for heic in [true, false] {
                i18n::use_english();
                assert_eq!(
                    failure_note(false, heic, quick, sharp),
                    "This photo needs more memory than is free right now"
                );
                i18n::use_test_pack(
                    "zh-CN",
                    "none",
                    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/translations/zh-CN.json")),
                );
                assert_eq!(failure_note(false, heic, quick, sharp), "当前可用内存不足，无法打开这张照片");
            }
        }
        i18n::use_english();
    }

    /// v0.8.187 (W6, owner ruling D25) — **THE REFUSAL'S PREDICATE IS THE LANE'S DATUM, AND IT IS
    /// FOLDER-SCOPED.**
    ///
    /// Two properties, and the first is the one ledger L42 is about: this record answers "the lane
    /// proved >= 2 frames", never "the file is a GIF". A STILL, single-frame GIF rotates correctly
    /// today — every tier decodes it as an ordinary picture — and greying its Rotate rows would be a
    /// refusal of something that works. The store cannot express the wrong answer because only
    /// `step_gif_advance`'s `if p.animated` arm writes it; what a test can hold is that an id nobody
    /// noted is not in the set, and that the folder bound really bounds it.
    ///
    /// FALSIFIER (L28): drop the `self.gen != gen` reset in `note` and the folder rows redden — a
    /// GIF at index 3 in one folder would refuse rotation for whatever lands at index 3 in the next.
    #[test]
    fn the_animated_record_answers_only_for_what_the_lane_proved_in_this_folder() {
        let mut a = AnimatedGifs::default();
        // v0.8.187 (X1): THE THIRD STATE. "not animated" and "nobody has looked" are different
        // answers, and collapsing them is what let a silent wrong rotation through: the chokepoint
        // read `is()` as "safe to rotate" for every GIF the playback lane had not reached.
        assert_eq!(a.verdict(1, 7), None, "nobody has looked — which is NOT the same as 'still'");
        assert!(!a.is(1, 7), "…and the menus, which grey only on a proof, leave the row lit");
        a.note(1, 7, true);
        assert_eq!(a.verdict(1, 7), Some(true));
        assert!(a.is(1, 7), "…and the lane's own >= 2-frame answer is remembered");
        a.note(1, 9, false);
        assert_eq!(a.verdict(1, 9), Some(false), "a STILL verdict is filed too — it stops the probe");
        assert!(!a.is(1, 9), "…and a still GIF's rows stay live: it rotates correctly today (L42)");
        assert_eq!(a.verdict(1, 8), None, "one file's answer is not the folder's");

        // v0.8.187 (X2): the drain fires ONCE per index, on the transition into ANIMATED only.
        assert_eq!(a.take_proven_animated(1), vec![7], "the animated verdict was newly proven");
        assert!(a.take_proven_animated(1).is_empty(), "…and it drains");
        a.note(1, 7, true);
        assert!(a.take_proven_animated(1).is_empty(), "a re-note of a held verdict enqueues nothing");
        a.note(1, 11, true);
        assert_eq!(a.take_proven_animated(1), vec![11], "…but a new one does");

        // The FOLDER bound: a new generation is a new set of indices, so every answer is void.
        assert_eq!(a.verdict(2, 7), None, "a read under another generation knows nothing");
        assert!(a.take_proven_animated(2).is_empty(), "…and drains nothing");
        a.note(2, 4, true);
        assert!(a.is(2, 4));
        assert_eq!(a.verdict(2, 7), None, "…and the first write of a new generation cleared the old");
        assert_eq!(a.take_proven_animated(2), vec![4]);
    }

}

//! What the decode, region and thumbnail workers hand to the tick, and the small decisions made on it: the decoded
//! frames (`Decoded`, `Detail`, `MasterFrame`, `L2Deposit`), the derive jobs, the region (ROI) requests and tiles, the
//! thumbnail queue and the full-res `Pump` (`pump_pop`, `pump_push_front`). Also the HEIC one-decode latch, the
//! cloud-file read gates (`read_file`, `CloudNotes`), the pan carried across a rotation or a photo change, and
//! `present_decision`, which says what the stage shows.
use super::*;

/// v0.8.170 (ONE DECODE PER SHOT) — the FULL-RES frame a fast-tier decode produced on its way to the
/// scrub frame, riding to the RAM L2 instead of being thrown away.
///
/// THE TWO-DECODE SHAPE THIS REPLACES, measured on the owner's laptop (08-06, `falcon.log.1`): the
/// browse ran ~125 fast-tier HEIC decodes at 2176 px AND ~60 full-res ones at 2560 px, and both are
/// the IDENTICAL 48 MP tile-grid decode — the same ~190 tiles through the same one video engine,
/// differing only in the size the finish pass resamples to. On an iGPU whose engine is already
/// saturated (330–550 ms quiet, 700–1100 ms under 4–5 concurrent asks) the second one is the whole
/// difference between a browse that keeps up and one that does not.
///
/// So on a folder the hardware lane is SERVING, the fast pool asks for the LARGER of the two tier
/// targets, the scrub frame is REDUCED from that master ([`falcon_decode::derive_fast_rgba`], the
/// v0.8.115 path), and the master itself travels here: through the upload thread untouched, into
/// [`crate::l2::L2Store`] at the drain, where the full-res tier finds it with no engine decode at all.
///
/// WHY THE MASTER AND NOT THE SCRUB FRAME GOES INTO L2. One shot has one L2 slot, and the slot's
/// `dim` is the WANT the bytes were decoded FOR. The master's want (2560) satisfies both tiers by
/// `l2::dim_satisfies`; the scrub frame's (2176) satisfies only its own. Depositing the master
/// therefore serves BOTH.
///
/// v0.8.172 (A-Y3) — AND THERE IS NO SECOND DEPOSIT TO REFUSE. v0.8.170's doc ended that sentence
/// with "…and the derived frame's own deposit is refused by the existing `deposit_wanted` rule",
/// which describes a deposit that cannot happen: the scrub frame and its master are ONE `Decoded`
/// and therefore ONE drain arm, which chooses between them exactly once ([`l2_resident`]). The
/// `deposit_wanted` rule the sentence invoked is real and does real work — it is what stops a LATER,
/// smaller-bucket arrival for the same shot displacing the master — but it is not a rule about this
/// frame, and reading the old sentence would send someone hunting a second deposit site that has
/// never existed.
///
/// WHAT THESE PIXELS ARE: packed RGBA8, UNROTATED, in the FILE'S OWN gamut — exactly what
/// `Decoded::rgba` is and exactly what the L2 contract (main.rs's "L2 stores SOURCE-gamut pixels")
/// requires. The fast pool never colour-manages, on any lane, so `Decoded::managed` is false for
/// every frame that can carry one of these and the v0.8.168 F1 bake-identity question does not arise.
///
/// # v0.8.172 (G7 i) — WHAT THIS COSTS THE FAST VRAM CACHE, WHICH v0.8.170 SAID WAS "UNTOUCHED"
///
/// That claim held for the FIRST upload of the ordinary arm and only for it: the scrub frame is
/// reduced to the tier's own ask, so the texture cached for it is exactly the size it was in
/// v0.8.169, and the growth is in L2 alone (laptop: 14.2 → 19.7 MB per resident; on the SUBSAMPLE
/// tier, ~3.5 → 19.7 MB — see TESTING.md §8g). v0.8.172 stated it that broadly, and it is too broad
/// in two places:
///
///   * THE NEAR-STOP WINDOW ([`master_serves_scrub`]): there the scrub frame IS the master, so the
///     fast VRAM cache holds a 2560-px texture where it held a 2276–2559-px one — up to ~26 % more
///     bytes per cached frame, from the very first upload.
///   * v0.8.173 (H9 a) — **EVERY RAM-SERVED REVISIT, ON BOTH ARMS.** The L2 resident IS the master
///     ([`l2_resident`] deposits it, which is the whole point), and the fast tier's `FromRam`
///     re-upload stages `L2Entry`'s own `w`/`h`. So the moment a frame is evicted from VRAM and
///     re-uploaded from RAM — a direction flip, a backward pass, exactly the traffic the L2 exists
///     for — the cached texture is the MASTER's size, not the scrub ask's: **+38 %** of the bytes on
///     the supersample tier (2560² against 2176²) and **5.5×** on the subsample tier (2560² against
///     1088²). The scrub frame that was reduced for the first upload is not what comes back.
///
/// ACCEPTED, and the reason is the same for all three: the budget is BYTES rather than frames.
/// `step_upload_drain` sums `w * h * 4` over the live cache and evicts window-outward until it fits,
/// and the prefetch runway is sized off the same measured frame size — so a larger frame simply means
/// a shallower cache and a shorter runway, arrived at by the mechanism that already exists, with no
/// budget overrun at any point. What it is NOT is invisible: it is the reason the near-stop window's
/// own log line names both sizes, and the reason TESTING.md §8g no longer says the cache is
/// untouched.
pub(crate) struct MasterFrame {
    /// Already `Arc` at the producer, so the hand-off through the upload thread and into `L2Entry`
    /// is a pointer move — never a memcpy of the ~19.7 MB frame.
    pub(crate) rgba: Arc<[u8]>,
    pub(crate) w: u32,
    pub(crate) h: u32,
    /// The WANT bucket these pixels were decoded FOR — the one-decode target, which is ≥ the scrub
    /// want by construction ([`hw_one_decode_want`]). Stamped onto the `L2Entry`, never onto the
    /// scrub frame beside it: the scrub frame's pixels are smaller and must keep saying so, or a
    /// later GROW would be answered with a soft frame.
    pub(crate) dim: u32,
    /// v0.8.173 (H5): the develop-config token (`det_epoch`) that was live when this decode was
    /// ADMITTED, stamped onto the `L2Entry` in place of the drain's own read. See
    /// [`l2_deposit_epoch`] for why the deposit-time read was a race rather than a stamp.
    pub(crate) epoch: u64,
}

/// v0.8.172 (G1 + G7 ii) — **WHAT THE RAM L2 SHOULD PARK FOR THIS FRAME**, as one three-valued fact
/// carried by the frame itself rather than as an `Option` the drain has to interpret.
///
/// v0.8.170 carried `Option<MasterFrame>`, which could express only two of the three cases and had no
/// way at all to say the third. G1 needs the drain to stamp `L2Entry::master` — "these bytes are the
/// FULL-RES tier's own frame, not merely a resident whose size happens to reach it" — and G7(ii)
/// creates a case where the master and the scrub frame are the SAME BUFFER, so there is no
/// `MasterFrame` beside the frame to stamp from. An `Option` would have had to answer `None` there
/// and the arm would have gone quietly dead in exactly the window it was added for.
pub(crate) enum L2Deposit {
    Browse {
        rendition: crate::camera_view::Rendition,
        // Keep the shared ordinary thumbnail alive until its worker can take the source.
        _handoff: Option<(crate::thumb_budget::Permit<'static>, Option<Arc<crate::shared_thumb::Photo>>)>,
    },
    /// An ordinary fast-tier frame: its own bytes, its own bucket, and NOT the full-res tier's frame.
    /// Every producer that is not the one-decode arm — the pool's ordinary decode, the v0.8.115
    /// derive from a detail master, every non-HEIC format, every folder the lane is not serving, and
    /// the `FromRam` re-upload echo.
    Frame,
    /// v0.8.170: the one-decode MASTER rides beside a genuinely smaller scrub frame. The drain
    /// deposits THESE bytes, under the master's own (larger) bucket, flagged `master`.
    Master(MasterFrame),
    /// v0.8.172 (G7 ii): the scrub frame IS the master. In the near-stop window (a scrub want inside
    /// 8/9 of the one-decode target — 2276–2559 against 2560) the reduction `derive_fast_rgba` would
    /// run is a VERBATIM COPY, so the derive is skipped entirely and the master serves both tiers as
    /// one buffer. The frame's own `dim` is then the MASTER's bucket, because that is the want these
    /// bytes really were decoded for, and the deposit is flagged `master` like any other.
    ///
    /// v0.8.173 (H5): it carries the decode's own `det_epoch` for the same reason [`MasterFrame`]
    /// does — there is no second buffer here, but there is still a develop config these bytes were
    /// decoded under, and it is not necessarily the one live when they arrive.
    FrameIsMaster { epoch: u64 },
}

impl L2Deposit {
    pub(crate) fn rendition(&self) -> crate::camera_view::Rendition {
        match self {
            Self::Browse { rendition, .. } => *rendition,
            _ => crate::camera_view::Rendition::Main,
        }
    }
}


pub(crate) struct Decoded {
    pub(crate) ticket: crate::photo_flight::Ticket,
    pub(crate) id: usize,
    pub(crate) gen: u64, // folder generation — the tick drops frames from a superseded folder
    pub(crate) rgba: Vec<u8>,
    pub(crate) w: u32,
    pub(crate) h: u32,
    // B1 (v0.7.6): the 160 px frosted-glass blur copy. W2 (v0.3.57) had moved it to the SERIAL
    // upload thread ("it has `rgba` anyway"), but browse_cost proved that `downscale_rgba` reads
    // the whole 39 MB frame (29.5 ms @3840) and — being serial — THROTTLED the whole pipeline
    // (up 13 f/s vs pool 21 f/s at maximized 4K). Under the `async_blur` flag (default ON) the
    // PARALLEL decode pool produces it here again, work-stolen across the workers, so the upload
    // thread only stages. Empty when the flag is OFF (upload thread recomputes it). COST (measured,
    // pool_bakeoff 2026-07-10): the full-frame downscale is ~12% of a single decode's time, but ~20%
    // at the POOL — DRAM-amplified ~1.7× under 16-way contention. (A3's frost-from-thumb sidesteps
    // this entirely on a map hit — the mip comes from the already-decoded 256 px thumb, not the frame.)
    // Rides back via UploadDone::Fast → FastCache field 3.
    pub(crate) blur: Vec<u8>,
    pub(crate) bw: u32,
    pub(crate) bh: u32,
    pub(crate) gamut: Gamut, // source gamut of the fast (JPG) frame — for the GPU colour-managed upload (CM-1.1)
    // v0.7.7 (stage 3): the scrub WANT bucket this frame was decoded FOR — stamped from
    // `scrub_dim_atomic` at decode START (the same load `fast_frame_rgba` sizes by), so it rides
    // with the frame through the upload into the FastCache entry + L2 deposit. Tagging at the
    // SOURCE (not at drain time) is what makes a grow transition coherent: a frame decoded before
    // the flip lands honestly tagged with the OLD bucket and the dim-aware wanted filter re-decodes
    // it, instead of a drain-time tag laundering it as new-bucket (a soft frame served as sharp).
    pub(crate) dim: u32,
    // v0.7.7 (§57 fix): the fast TIER (Subsample=false / Supersample=true) this frame was decoded AT
    // — stamped from `fast_super` at decode START (the same load `fast_frame_rgba` sizes by), so it
    // rides with the frame into the FastCache entry + L2 deposit. Both tiers share ONE `dim` want
    // bucket, so `dim` alone can't tell them apart — this is the only tier discriminator through the
    // pipeline. Compared against LIVE state at the drain, deliberately NOT an epoch: a frame decoded
    // before a rapid double-flip (Sub→Super→Sub) that lands after it is still valid for the
    // once-again-live tier and is kept; an epoch would over-drop it.
    pub(crate) sup: bool,
    // v0.8.0 rotation: the EXIF base orientation of THE SOURCE THIS FRAME DECODED (clockwise
    // quarter-turns 0..3, mirroring dropped), read worker-side (the file is already open there).
    // The tick caches it per (gen, idx) on drain and composes the DISPLAY turns
    // (`effective = (auto_orient ? base : 0) + manual delta, mod 4`) at upload-enqueue time —
    // the cached RGBA itself stays UNROTATED (rotation is a GPU UV transform at upload).
    pub(crate) base: u8,
    /// v0.8.115 (DERIVE-DON'T-DECODE): this frame was DERIVED from the detail tier's already-decoded
    /// master ([`crate::spawn_derive_worker`]) rather than popped off the pump and decoded.
    ///
    /// It changes exactly ONE thing, and it is not cosmetic. `step_upload_fast`'s drain clears
    /// `inflight` + `costly_inflight` for every `Decoded` it receives, because a pool-decoded frame's
    /// id stays marked from the worker's pop until the drain observes it (the v0.3.56 churn fix). A
    /// derived frame never entered either set — nobody popped it — so clearing on its arrival would
    /// (a) un-count a REAL costly decode of the same id that is still running, handing the cap a free
    /// slot, and (b) leave that id in no guard at all, so the next tick re-queues it: the
    /// self-feeding churn the marker exists to prevent. Reachable, not theoretical: `prime_jump`
    /// front-pushes `c`'s decode on a jump, and the detail tier then decodes and derives the same
    /// shot. Everything else about the frame is IDENTICAL to a decoded one by construction —
    /// `gamut`, `dim`, `sup`, `base` and the pixels are stamped exactly as the pool stamps them.
    pub(crate) derived: bool,
    /// v0.8.168 (F1): this frame was derived from a master the GPU-COLOUR door had already baked
    /// into the OUTPUT gamut — so `gamut` above is not the file's space but the output the assembly
    /// device converted into, and the conversion is IRREVERSIBLE (clipping and quantisation both
    /// happened on the way in).
    ///
    /// It is the one stamp that is NOT "identical to a decoded one": every pool-decoded frame is
    /// `false`, because the pool only ever holds pre-transform pixels. It exists because a bake
    /// identity is the only thing that can tell the two "gamut != dst" cases apart:
    ///
    ///   * an UNMANAGED frame with `gamut != dst` is an ordinary source-gamut photograph and the
    ///     upload's CM pass is exactly right for it;
    ///   * a MANAGED frame with `gamut != dst` is a frame baked into a gamut THE USER HAS SINCE
    ///     LEFT, and converting it would chain a second transform over already-clipped pixels.
    ///
    /// WHAT UN-SETS IT (L43): nothing, and nothing needs to — it is a fact about the pixels in this
    /// value, and the value is consumed once. It travels no further than
    /// [`crate::render_upload::step_upload_fast`]'s admission ([`fast_upload_admits`]), which either drops
    /// the frame or sends it on a job whose `dst` EQUALS the `dst` this flag was tested against; the
    /// drain's own `dst != cur_gamut` guard covers every later switch. So neither `UploadDone` nor
    /// `L2Entry` carries it, deliberately: there is no question left for them to ask.
    pub(crate) managed: bool,
    /// v0.8.170 (ONE DECODE PER SHOT) / v0.8.172 (G1, G7 ii): what the RAM L2 should park for this
    /// frame — see [`L2Deposit`]. `Frame` for every producer but the one-decode arm, which is what
    /// keeps this a per-file routing change rather than a new pipeline.
    ///
    /// It changes exactly two things downstream, both at the drain: WHICH bytes are deposited (the
    /// master's, when there is a separate one) and WHETHER the entry is flagged as the full-res
    /// tier's own frame. Everything else — the VRAM cache insert, the gen/gamut/tier/turns guards,
    /// the blur mip — is untouched, because the scrub frame beside it IS an ordinary scrub frame.
    ///
    /// WHAT UN-SETS IT (L43): nothing, and nothing needs to. It is a fact about one value, consumed
    /// exactly once — read at the drain for the flag and moved into the L2 entry, or dropped with
    /// the frame at any of the staleness guards ahead of it. It never enters a cache, a memo or a
    /// latch.
    pub(crate) l2: L2Deposit,
}

pub(crate) struct Detail {
    pub(crate) ticket: crate::photo_flight::Ticket,
    pub(crate) id: usize,
    pub(crate) gen: u64,
    pub(crate) epoch: u64, // RAW-develop-mode epoch — the tick drops details decoded in a stale mode
    pub(crate) rgba: Vec<u8>,
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) ms: u32,
    pub(crate) gpu: bool,
    // Every skip releases the sent mark. A resource refusal also holds this
    // rendition until a new request, without marking the file broken.
    pub(crate) skipped: Option<falcon_decode::DecodeError>,
    // U2 (PLAN §39.3): planar-YUV payload + its SOURCE gamut. When Some, `rgba` is empty and the
    // upload thread runs the fused BT.601+gamut GPU pass (falcon-gpu::YuvConvert) — half the
    // upload bytes and one fewer 8-bit quantisation than the RGBA path. None = the RGBA path
    // (CPU fallback, RAW develop, or a source that needed downscaling).
    pub(crate) yuv: Option<(falcon_nvjpeg::YuvFrame, Gamut)>,
    // v0.8.0 rotation: the EXIF base orientation of the source THIS tier decoded (raw-aware: in RAW
    // mode this is the RAW's metadata orientation via rawler, else the finished JPG/TIFF EXIF).
    pub(crate) base: u8,
}

/// v0.8.115 (DERIVE-DON'T-DECODE): one fast-tier frame to be DERIVED from pixels that already exist.
///
/// The detail worker has just decoded a shot's master. On a capped lane the tick suppressed that
/// shot's fast-tier decode ([`derive_c_fast_frame`]), so this job is what fills the scrub cache
/// instead: a Lanczos reduction of the master to the fast tier's own target, no decode of any kind.
///
/// WHY THE PIXELS ARE PRE-TRANSFORM. The fast tier's contract is that the CPU only ever holds
/// SOURCE-gamut pixels — the colour-manage happens on the GPU at upload, and the RAM L2 stores the
/// source-gamut bytes so a later output-gamut switch re-converts from the original rather than
/// chaining conversions. The detail tier, by contrast, colour-manages on the CPU. So the derive is
/// handed a copy taken BEFORE `transform_rgba` runs (~52 ms for a 48 MP master on the owner's box)
/// and the detail path's own in-place transform stays byte-identical. Deriving from the transformed
/// buffer would have been free, and would have put output-gamut-baked pixels into L2 under a field
/// documented to hold source-gamut ones — a frame that is no longer indistinguishable from a decoded
/// one, which is the property this whole path rests on.
///
/// v0.8.167 — THE ONE EXCEPTION, AND WHY IT IS NOT ONE. A hardware-lane HEIC master decoded through
/// the v0.8.165 GPU-colour door is ALREADY in the output gamut before the detail worker sees it:
/// there is no pre-transform copy to take, because the transform happened on the assembly device.
/// Such a job is stamped `gamut = dst` and the frame it produces is therefore ALREADY MANAGED —
/// which every consumer of `Decoded::gamut` handles by its own existing rule, because all of them
/// compare that field against the live output gamut instead of assuming it names a source: the
/// upload takes its `d.gamut == dst` arm (no CM pass), `frost_mip_hit` refuses a source-gamut thumb
/// mip so the blur is downscaled from these very pixels, the backdrop's transform becomes an
/// identity, and the L2 echo compares equal. The invariant is unchanged when stated correctly: this
/// field names THE GAMUT THE PIXELS ARE IN, and it is `src` for every producer that has not
/// converted them.
///
/// THE COPY IS THE PRICE OF NOT DELAYING THE SHARP FRAME. Deriving in-line on the detail worker
/// would cost ~160 ms before the transform and therefore before the frame the user is waiting on;
/// the copy costs ~52 ms and moves the reduction onto a thread of its own.
///
/// # v0.8.172 (G4) — IT HAS TWO PRODUCERS NOW, AND THAT IS THE WHOLE OF THE FIX
///
/// v0.8.170 put the one-decode arm's reduction ON THE FAST POOL: eighteen workers each running a
/// whole-frame Lanczos and a whole-frame `Vec`→`Arc` memcpy, against this codebase's own measured
/// rule that a per-frame full-frame read in the pool costs ~1.7× its single-thread share
/// (`pool_bakeoff` 2026-07-10, quoted at the pool worker). And it shipped BOTH frames in one
/// `Decoded` — 33.9 MB per in-flight value across a 16-deep channel, a drain buffer and eighteen
/// workers, i.e. +500–800 MB of peak on a flood, on precisely the weak boxes this round targets.
///
/// So the pool ships the MASTER ONLY and this worker produces the scrub frame, exactly as it has for
/// the detail tier since v0.8.115. The pair then travels one hop, on one thread, at the rate one
/// thread can produce it — which is the backpressure the 16-deep `Decoded` channel could not supply
/// on its own. [`DeriveSource`] is the only thing the two producers differ in.
pub(crate) struct DeriveJob {
    pub(crate) ticket: crate::photo_flight::Ticket,
    pub(crate) id: usize,
    /// The photo's id, read with the list (and `gen`) under the list's lock by the worker that
    /// made this job: the derive finds the photo's parked blur source by it.
    pub(crate) shot: Option<crate::identity::ShotId>,
    pub(crate) gen: u64,
    /// The master's pixels, SOURCE gamut, RGBA8, unrotated. For the DETAIL tier that is a copy taken
    /// before its colour transform; for the FAST pool's one-decode arm it is the decoded buffer
    /// itself, MOVED (the pool owns it and nothing else will read it).
    pub(crate) rgba: Vec<u8>,
    pub(crate) w: u32,
    pub(crate) h: u32,
    /// The fast tier's want bucket + sampling mode, read from the live atomics when the job was
    /// created — the same two values the pool worker reads at decode START, so the frame is stamped
    /// exactly as a decoded one and a mid-flight tier flip drops it at the drain.
    pub(crate) dim: u32,
    pub(crate) sup: bool,
    /// The gamut these pixels ARE IN — `shot_source_gamut`'s answer for an ordinary master (the
    /// same probe the pool worker stamps), and the OUTPUT gamut for a master the GPU-colour door
    /// already converted (v0.8.167; see the type's doc). Never a promise about the file: for the
    /// managed case the file's own space is published separately, by
    /// `meta::FileGamuts`, for the one consumer that wants it.
    pub(crate) gamut: Gamut,
    /// v0.8.168 (F1): was that master the GPU-colour door's, i.e. is `gamut` above an OUTPUT gamut
    /// the assembly device baked in rather than the file's own space? Rides through to
    /// [`Decoded::managed`], which is where the whole reason for carrying it is written down.
    pub(crate) managed: bool,
    /// The shot's EXIF base orientation, as the detail worker read it. Non-RAW only (the derive
    /// never runs in RAW mode — see the worker), so this is `cached_base_jpg`: byte-for-byte the
    /// value the fast pool would have stamped, which is what keeps the two tiers' orientation
    /// consistent for a derived frame.
    pub(crate) base: u8,
    /// v0.8.172 (G4): WHICH producer handed this over — the only thing the two differ in.
    pub(crate) src: DeriveSource,
}

/// v0.8.172 (G4) — **WHERE A [`DeriveJob`]'s MASTER CAME FROM**, which decides the two things the
/// produced frame must say about itself that the pixels cannot.
pub(crate) enum DeriveSource {
    /// v0.8.115: the FULL-RES tier's own master, copied out before its colour transform. This id was
    /// never popped off the decode pump (`derived: true`, so the drain does not clear marks that
    /// belong to a real decode of the same shot), and the master is the detail tier's — it publishes
    /// and caches it by its own path, so nothing here banks it (`L2Deposit::Frame`).
    DetailMaster,
    /// v0.8.172 (G4): the FAST POOL's one-decode master. This id WAS popped off the pump
    /// (`derived: false`), and these very pixels become the RAM L2 resident — under `dim`, the WANT
    /// the decode was routed to, which is the full-res tier's own target.
    OneDecode {
        /// The master's want bucket (`hw_one_decode_want`'s answer, through `FrameSource::cache_dim`).
        dim: u32,
        /// v0.8.173 (H5): the `det_epoch` live when the POOL WORKER admitted this decode — the
        /// develop config these bytes really were produced for. It travels with them to the deposit
        /// instead of being re-read there; see [`l2_deposit_epoch`].
        epoch: u64,
    },
}

/// v0.8.167 — **MAY THE DETAIL WORKER DERIVE THIS SHOT'S FAST FRAME?** The three-term guard, as
/// one pure decision, because v0.8.165 added a FOURTH term and the 08-06 audit took it back off:
/// the terms belong somewhere a row can hold them.
///
///   * `derive` — the tick suppressed this shot's fast decode (`derive_c_fast_frame`), so nothing
///     else is producing the frame. Without this the derive duplicates the pool's work.
///   * `raw` — in RAW mode this tier develops the RAW while the fast tier is ALWAYS the finished
///     JPG. Different pictures.
///   * `yuv_payload` — an nvJPEG YUV master leaves `rgba` EMPTY. There is nothing to derive FROM.
///
/// AND NOT "the master was colour-managed on the GPU". That was v0.8.165's fifth guard and it cost
/// the HEIC lane its whole reason for deriving: a gpu-colour folder banked no scrub frame for any
/// shot the user stopped on, and every scrub back paid a full software HEVC decode. A managed
/// master is derivable — see [`derived_frame_gamut`] for the one thing that must change with it.
///
/// (The size floor stays at the call site: it reads the live tier atomics, which this cannot.)
#[inline]
#[must_use]
pub(crate) fn derive_admits(derive: bool, raw: bool, yuv_payload: bool) -> bool {
    derive && !raw && !yuv_payload
}

/// v0.8.167 — **WHICH GAMUT A DERIVED FAST FRAME'S PIXELS ARE IN**, which is the whole safety of
/// deriving from a managed master.
///
/// `managed` = the detail master came back from the GPU-colour door, already converted into the
/// output gamut on the assembly device. Then the derived frame is in `dst` too — a Lanczos
/// reduction does not change a picture's colour space — and stamping it `src` would tell the upload
/// thread to convert an already-converted picture a second time (`d.gamut != dst` ⇒ the CM pass).
/// Stamping `dst` puts it on the upload's `d.gamut == dst` arm, which is a plain staging write at
/// turns 0 and a managed-bit-zero rotation pass otherwise: the pixels reach the screen untouched.
#[inline]
#[must_use]
pub(crate) fn derived_frame_gamut(managed: bool, src: Gamut, dst: Gamut) -> Gamut {
    if managed {
        dst
    } else {
        src
    }
}

/// v0.8.168 (F1) — **MAY THIS FAST FRAME BE UPLOADED AT ALL?** The one question the managed stamp
/// created, answered where the live output gamut is known.
///
/// THE RACE, in order. The detail worker bakes a HEIC master into the output gamut on the assembly
/// device and hands the derive worker a copy; [`derived_frame_gamut`] honestly stamps the derived
/// frame `dst`. The user then changes the output gamut — `on_set_output_gamut` runs
/// `drop_developed_caches`, which empties the fast cache and the RAM L2 — and only afterwards does
/// the derived frame reach the tick. Every guard downstream then PASSES it, because each of them
/// asks about the UPLOAD rather than about the bake: the job's `dst` is the new gamut (read at
/// enqueue), so the drain's `dst != cur_gamut` compares equal; the folder generation never moved;
/// the tier and turns are live. What actually happens is that the upload takes its `d.gamut != dst`
/// arm and CHAINS a second conversion over pixels the first one already clipped and quantised —
/// and the result is then deposited into L2, where `L2Store::get` answers for that shot for the
/// rest of the folder. Baked-in wrong colour, from one keystroke, permanently.
///
/// So: a MANAGED frame is admitted only while the gamut it was baked into is still the live one.
/// `managed && frame != dst` is unrecoverable and the frame is dropped; the shot re-enters `wanted`
/// next tick and is decoded fresh under the new output, which is the same self-heal every other
/// stale-lander guard in this pipeline relies on.
///
/// AND THE SYMMETRIC CASE MUST KEEP WORKING, which is why this is not simply "`gamut != dst` ⇒
/// drop": an UNMANAGED frame with `frame != dst` is an ordinary Display-P3 photograph on a Custom
/// output — the single commonest frame in the owner's own folders — and the upload's CM pass is
/// exactly what it needs. Only the bake identity separates the two, and only the producer knows it.
///
/// (v0.8.165 closed this by accident: its fifth derive guard meant a managed master was never
/// derived from at all, so no frame could carry a baked gamut. v0.8.167 restored the derive — for
/// good reasons — and re-opened it.)
#[inline]
#[must_use]
pub(crate) fn fast_upload_admits(managed: bool, frame: Gamut, dst: Gamut) -> bool {
    !managed || frame == dst
}

/// v0.8.170 (ONE DECODE PER SHOT) — **HOW BIG SHOULD THIS FAST-TIER ASK DECODE?** The whole routing
/// decision, as one pure function, at the hardware lane's door.
///
/// `Some(t)` = decode this file ONCE at `t` (the full-res tier's own target), reduce the scrub frame
/// from it, and park the master in the RAM L2 so the full-res tier never asks the video engine for
/// the same picture a second time. `None` = the two-decode shape, byte-for-byte v0.8.169.
///
/// # The four terms, and why each one is there
///
/// * `lane` — this file will decode on the HARDWARE lane. It is `heic_fast_accelerated()`, the
///   v0.8.149 F1 per-FOLDER service answer (the lane is alive AND has served this folder's browse
///   decodes), AND'd with the format. NOT `hwheic::lane_live()` alone: that is a fact about the BOX,
///   and the E6 audit measured what routing on it costs — on a folder of single-item HEICs, which is
///   Windows' own camera app, Android and Adobe's export, every file DECLINES the lane and takes
///   WIC. Asking WIC for a bigger frame than the tier needs would be that audit's regression class
///   written again, so a declining folder never reaches this function's `Some`.
///
/// * `raw` — v0.8.173 (H3): **THE ARM IS OFF IN RAW MODE, ON BOTH SIDES OF IT.** The fast tier is
///   ALWAYS the finished image (JPG or HEIC); the full-res tier develops the RAW beside it. Those
///   are two different pictures of the same shot, so a master banked here can never be served
///   there — and the CONSUMER has said exactly that since v0.8.172, where `!raw` is the belt on the
///   RAW+HEIC branch of the RAM consult. Without the same term HERE the producer went on paying for
///   what the consumer had already refused: an enlarged engine decode and a ~19.7 MB resident, per
///   shot, for a serve that cannot happen. One fact, stated at both ends, which is all the fix is.
///
/// * `detail > scrub` — there is a SECOND, LARGER decode to remove. When the full-res target is at
///   or below the scrub want (a weak card whose `detail_cap` is the screen base, on a maximized
///   window) the ordinary fast decode ALREADY produces bytes that satisfy the full-res ask, and the
///   L2 consult on the detail side serves them with no routing change at all. Answering `Some` there
///   would ask for a frame the same size twice over and call it an improvement.
///
/// * `detail <= adapt_max` — and this is the term the arithmetic forced. `adapt_max` is the fast
///   tier's OWN ceiling (`screen_long().min(4096).max(SCRUB_DIM_MAX)`, so 2880–4096): every scrub
///   want is clamped into it, and the fast pool's workers, its VRAM budget and the L2's byte
///   budget were all sized for frames inside it. `detail_dim_atomic` is NOT bounded that way — on a
///   capable card it is `DETAIL_CAP_FULL` (8192), which on a 6048×8064 iPhone master means a NATIVE
///   decode: a 195 MB frame, against the 19.7 MB the laptop's 2560 target produces. Eighteen pool
///   workers each holding one of those, and an L2 whose entries are ten times their designed size,
///   is not a routing change; it is a different program. So the arm engages exactly where the
///   full-res target is a size the FAST tier could itself have been asked for, which on the laptop
///   this round is aimed at (`detail_cap 2560`, `adapt_max 2880`) it is, and on the dev box
///   (`detail_cap 8192`) it is not.
///
/// # The fidelity clause this function IS
///
/// The answer, when it is `Some`, is STRICTLY GREATER than the scrub want — so the reduction that
/// follows is always a DOWNSAMPLE and never an upscale. `fast_decode_target(scrub, sup) <= scrub <
/// t` for both sampling tiers (supersample is `scrub`, subsample is `scrub / 2`), which is the
/// property `derive_fast_rgba` needs from its caller and the one thing a wrong answer here could
/// break silently. `the_one_decode_master_is_never_smaller_than_the_scrub_ask` holds it.
#[inline]
#[must_use]
pub(crate) fn hw_one_decode_want(
    lane: bool,
    raw: bool,
    scrub: u32,
    detail: u32,
    adapt_max: u32,
) -> Option<u32> {
    (lane && !raw && detail > scrub && detail <= adapt_max).then_some(detail)
}

/// v0.8.170 — the ONE-DECODE arm's revert lever. `FALCON_HEIC_ONE_DECODE=0` puts the two-decode
/// shape back wholesale: [`hw_one_decode_want`] is never consulted, nothing carries a
/// [`MasterFrame`], and the full-res tier's L2 consult is off, so every path is v0.8.169's.
///
/// Read once per process (`OnceLock`), like `classic_heic` and for the same two reasons: a decode
/// lane must not change its mind mid-session, and an env read per decode is a syscall on the hot
/// path. The boot line states the live arm, so a field log answers "which shape ran?" without anyone
/// having to guess (U15).
pub(crate) fn heic_one_decode() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| heic_one_decode_from_env(std::env::var("FALCON_HEIC_ONE_DECODE").ok().as_deref()))
}

/// The lever's PARSE, split out so it is testable without touching the process environment (the
/// `OnceLock` above would poison every later test in the same binary). Exactly `"0"` disarms:
/// anything else — unset, `"1"`, a typo — is the shipped default, which is ON.
#[inline]
#[must_use]
pub(crate) fn heic_one_decode_from_env(v: Option<&str>) -> bool {
    v != Some("0")
}

/// v0.8.173 (H1) — **THE ARM'S SESSION LATCH**, and the silent storm it exists to stop.
///
/// The pool worker's one-decode arm returns `SENT` on the strength of a frame the DERIVE WORKER has
/// promised to produce. v0.8.172 answered a refused hand-off with `Ok(false)`: the marks were
/// cleared, the id went straight back into `wanted`, the tick re-queued it, and eighteen workers
/// re-decoded it AT THE ENLARGED TARGET — forever, with nothing in the log to say why. The send can
/// only fail one way (the receiver is gone), so the failure is not per-file and not transient: it is
/// the arm's producer being dead, and every later routed ask will meet the same wall.
///
/// So the arm stands down for the session and says so once. Everything falls back to the v0.8.169
/// two-decode shape — which is precisely what `FALCON_HEIC_ONE_DECODE=0` selects, so the fallback is
/// a path that ships rather than a path invented for this failure.
static ONE_DECODE_OFF: AtomicBool = AtomicBool::new(false);

/// The production latch, handed to [`hand_off_master`] so the rig can pass its OWN — a process-wide
/// static flipped inside a unit row would disable the arm for every other row in the binary.
#[inline]
pub(crate) fn one_decode_latch() -> &'static AtomicBool {
    &ONE_DECODE_OFF
}

/// v0.8.173 (H1) — **THE ARM AS THE POOL ASKS IT**: the lever AND the latch, per job.
///
/// [`heic_one_decode`] is the LEVER alone and stays that way — it is a process-lifetime `OnceLock`
/// and the boot line quotes it. This is the live answer the PRODUCER must use, and it is read per
/// job rather than captured at the pool's spawn, because a latch that eighteen workers each copied
/// once at boot would not reach any of them.
///
/// The CONSUMER (the full-res tier's RAM consult) deliberately keeps asking the lever alone: masters
/// already banked are still masters, still flagged, still epoch-stamped, and serving them costs no
/// engine decode. The latch is about not PRODUCING more of them.
#[inline]
#[must_use]
pub(crate) fn heic_one_decode_live() -> bool {
    one_decode_live(heic_one_decode(), ONE_DECODE_OFF.load(Ordering::Relaxed))
}

/// The composition itself, pure — so a row can assert it without flipping a process-wide static
/// that every other row in the binary shares (the `heic_speed_priority` hermeticity lesson, B-Y13).
#[inline]
#[must_use]
pub(crate) fn one_decode_live(lever: bool, latched: bool) -> bool {
    lever && !latched
}

/// v0.8.173 (H1): what became of a one-decode master handed to the derive worker.
pub(crate) enum MasterHandOff {
    /// The derive worker took it — a frame WILL be sent for this id, so the pool worker counts the
    /// job as SENT and the drain settles its pump marks.
    Sent,
    /// The derive thread is gone. The arm is now latched off for the session; `Some(line)` exactly
    /// once, for the call that did the latching, so a storm is one line and not eighteen a tick.
    DeriveGone(Option<String>),
}

/// v0.8.173 (H1) — **THE HAND-OFF, WITH ITS FAILURE ARM ATTACHED**, so the rig drives the same code
/// the pool does.
///
/// Generic over the payload for exactly one reason: the row's falsifier is a KILLED RECEIVER, and a
/// killed receiver of `DeriveJob`s would need a `DeriveJob` (a multi-MB frame and eight stamps) to
/// prove a property that is entirely about the channel. With `T` free the rig sends a `u32` down a
/// `sync_channel(0)` whose receiver has been dropped and asks this function what happened.
///
/// FALSIFIER (L28, RED-FIRST): drop the `swap` (answer `DeriveGone(None)` always, i.e. v0.8.172's
/// `send(job).is_ok()`) and `a_dead_derive_thread_stands_the_one_decode_arm_down_once_and_loudly`
/// reddens on the latch AND on the line.
pub(crate) fn hand_off_master<T>(
    tx: &std::sync::mpsc::SyncSender<T>,
    job: T,
    id: usize,
    latch: &AtomicBool,
) -> MasterHandOff {
    if tx.send(job).is_ok() {
        return MasterHandOff::Sent;
    }
    MasterHandOff::DeriveGone((!latch.swap(true, Ordering::Relaxed)).then(|| one_decode_dead_line(id)))
}

/// The latch's one line. It names the cause, the shape it falls back to, and — L43 — what un-sets
/// it, which is nothing at all short of restarting the app.
pub(crate) fn one_decode_dead_line(id: usize) -> String {
    format!(
        "heic one-decode: STOOD DOWN for this session — the derive worker's receiver is gone, so the \
         master for #{id} has nothing to reduce it to a scrub frame. Every later HEIC ask now takes \
         the v0.8.169 TWO-DECODE shape (each tier decodes its own frame), which is exactly what \
         FALCON_HEIC_ONE_DECODE=0 selects. WHAT UN-SETS IT: nothing but a restart. It is a latch \
         deliberately — the send fails only when the thread is gone, which is not a per-file fault, \
         and the alternative is eighteen workers re-decoding at the ENLARGED target forever with \
         nothing in the log to say so."
    )
}

/// v0.8.170: the boot line that states the arm and names the lever (U15 — a posture the log does not
/// state is a posture nobody can measure). Printed once, beside the other posture sentences.
pub(crate) fn heic_one_decode_line(on: bool, ddim: u32, adapt_max: u32) -> String {
    if !on {
        return "heic one-decode: OFF (FALCON_HEIC_ONE_DECODE=0) — each tier decodes its own frame, \
                which is v0.8.169's shape exactly: on a serving HEIC folder that is two identical \
                tile-grid decodes per shot, one at the scrub target and one at the full-res target."
            .to_string();
    }
    // The SIZE half of the gate, answered with THIS box's own two numbers rather than described in
    // the abstract — because on a capable card the answer is "inert", and a reader who cannot see
    // why would reasonably conclude the arm was broken. `hw_one_decode_want` is the code; this is
    // the same arithmetic said out loud, at the boot where both numbers are first known.
    let size = if ddim > adapt_max {
        format!(
            "ON THIS BOX IT IS CURRENTLY INERT FOR THAT REASON: the full-res target is {ddim} and \
             the fast tier's ceiling is {adapt_max}, so a routed ask would be a NATIVE decode \
             (~195 MB a frame at 48 MP) on eighteen prefetch workers rather than a scrub frame with \
             a bigger number on it. Lower the full-res target inside {adapt_max} — Settings → \
             Developer → Simulate VRAM, which re-derives detail_cap — and the arm engages"
        )
    } else {
        format!(
            "on this box the full-res target is {ddim} against the fast tier's ceiling {adapt_max}, \
             so the size gate ADMITS and the arm engages as soon as a folder proves the lane is \
             serving it"
        )
    };
    format!(
        "heic one-decode: ON — on a folder the hardware lane is SERVING, a scrub-tier ask decodes \
         ONCE at the full-res tier's own target and the scrub frame is REDUCED from that master \
         (the v0.8.115 derive, always a downsample); the master parks in the RAM L2 in the file's \
         own gamut, and the full-res tier then lands FROM RAM with no second trip to the video \
         engine. It is inert on every folder the lane declines, on every non-HEIC format, and \
         wherever the full-res target is larger than the fast tier's own ceiling — {size}. \
         FALCON_HEIC_ONE_DECODE=0 reverts to the v0.8.169 two-decode shape."
    )
}

/// v0.8.170 — **WHICH BUCKET THE RAM DEPOSIT IS JUDGED BY**, asked BEFORE the bytes move.
///
/// The drain has to decide `deposit_wanted` while it still holds both the frame and its master, and
/// then — several lines later, past the VRAM insert and its eviction — actually move one of them
/// into the entry. Two expressions, two chances to disagree, and a disagreement here is silent: a
/// master deposited under the scrub frame's smaller bucket would never satisfy the full-res tier, so
/// the arm would look like it was working while every shot still paid its second engine decode.
/// One function for the question, one for the move, and a row that pins them to each other.
#[inline]
#[must_use]
pub(crate) fn l2_resident_bucket(dep: &L2Deposit, frame_dim: u32) -> u32 {
    match dep {
        L2Deposit::Master(m) => m.dim,
        // v0.8.172 (G7 ii): `FrameIsMaster` answers the FRAME's bucket deliberately — in that arm the
        // frame's `dim` IS the master's, stamped by the producer, because there is only one buffer
        // and only one want it was decoded for.
        L2Deposit::Browse { .. } | L2Deposit::Frame | L2Deposit::FrameIsMaster { .. } => frame_dim,
    }
}

/// v0.8.173 (H5) — **WHICH `det_epoch` THE RESIDENT IS STAMPED WITH**, and it is the DECODE's rather
/// than the drain's.
///
/// §4's G1 ruling said "the `det_epoch` AT DEPOSIT", and that wording carried the residual the fix
/// tail closes. The token exists to answer "was this frame developed under the config that is live
/// now?", and a value read at the DEPOSIT cannot answer it: a master admitted under `res_limit`
/// 2560, decoded for 330–1100 ms, and landing after the user drags the limit to 1600 would be
/// stamped with the NEW token and then pass `full_res_serves`' `epoch == det_epoch_now` — serving
/// the sharp tier a frame above the limit its owner had just chosen. The window is the whole decode
/// plus the derive plus the upload, which on this round's own numbers is most of a second.
///
/// So the two MASTER arms carry the token their pool worker read at admission, and this function is
/// where the drain stops having an opinion. `Frame` keeps the drain's live read: an ordinary scrub
/// frame's epoch is never consulted by anything (`full_res_serves` refuses it on the `master` term
/// first), and stamping it with a value nobody reads is cheaper than making the field an `Option`
/// that every reader would have to unwrap.
///
/// FALSIFIER (L28): answer `live` for the master arms — v0.8.172's line exactly — and
/// `a_master_is_stamped_with_the_epoch_it_was_decoded_under` reddens on the mid-flight bump.
#[inline]
#[must_use]
pub(crate) fn l2_deposit_epoch(dep: &L2Deposit, live: u64) -> u64 {
    match dep {
        L2Deposit::Master(m) => m.epoch,
        L2Deposit::FrameIsMaster { epoch } => *epoch,
        L2Deposit::Browse { .. } | L2Deposit::Frame => live,
    }
}

/// v0.8.172 (G1) — **IS THIS DEPOSIT THE FULL-RES TIER'S OWN FRAME?** The one writer of
/// [`crate::l2::L2Entry::master`], and the term [`crate::l2::full_res_serves`] leans on hardest.
///
/// True exactly for the two one-decode arms and for nothing else. It cannot be derived at the drain
/// from anything the drain can see — a master and an ordinary scrub frame on a maximized laptop
/// window are the same size, the same gamut, the same bucket and the same tier — which is why the
/// producer states it and the frame carries it.
///
/// FALSIFIER (L28): answer `true` unconditionally and
/// `a_non_master_resident_is_never_served_as_the_sharp_frame` reddens on every row.
#[inline]
#[must_use]
pub(crate) fn l2_deposit_is_master(dep: &L2Deposit) -> bool {
    matches!(dep, L2Deposit::Master(_) | L2Deposit::FrameIsMaster { .. })
}

/// v0.8.172 (G4): the MASTER's own dims, when the deposit carries a separate one — for the derive
/// worker's log line, which states both sizes so a reader can see the reduction that happened.
/// `None` in the two arms where the frame's own dims already ARE the master's (or where there is no
/// master at all), so the caller has nothing to invent.
#[inline]
#[must_use]
pub(crate) fn l2_master_dims(dep: &L2Deposit) -> Option<(u32, u32)> {
    match dep {
        L2Deposit::Master(m) => Some((m.w, m.h)),
        L2Deposit::Browse { .. } | L2Deposit::Frame | L2Deposit::FrameIsMaster { .. } => None,
    }
}

/// v0.8.170 — **WHICH BYTES BECOME THE RAM RESIDENT**, and it must agree with
/// [`l2_resident_bucket`] about which frame it chose. Returns `(bytes, w, h, dim)` for the
/// `L2Entry`: the MASTER when the one-decode arm produced one, the scrub frame itself otherwise.
///
/// Both are `Arc`, so either arm is a pointer move; both are UNROTATED and in the file's own gamut,
/// so the entry's contract reads identically for either.
#[inline]
#[must_use]
pub(crate) fn l2_resident(
    dep: L2Deposit,
    rgba: Arc<[u8]>,
    w: u32,
    h: u32,
    dim: u32,
) -> (Arc<[u8]>, u32, u32, u32) {
    match dep {
        L2Deposit::Master(m) => (m.rgba, m.w, m.h, m.dim),
        L2Deposit::Browse { .. } | L2Deposit::Frame | L2Deposit::FrameIsMaster { .. } => (rgba, w, h, dim),
    }
}

/// v0.8.172 (G7 ii) — **MAY THE ONE-DECODE MASTER BE SERVED AS THE SCRUB FRAME, UNREDUCED?**
///
/// The near-stop window, stated as the predicate that produces it rather than as a number range. The
/// reduction the derive would run is [`falcon_decode::derive_fast_rgba`], and its FIRST act is to ask
/// [`falcon_decode::near_stop_skip_resize`] whether the source is already close enough to the ask
/// that shrinking it costs more than the bytes it saves. When that answers yes the "derive" is a
/// `rgba.to_vec()` — a verbatim ~19.7 MB copy — and the frame it produces is pixel-for-pixel the
/// master it came from. Two buffers, two full memcpys (the copy here and the `Vec`→`Arc` at the
/// upload thread), and a log line printing identical dims on both sides as if a reduction had run.
///
/// With the one-decode target at 2560 that window is a scrub want of 2276–2559 on the supersample
/// tier (`2560 <= want + want/8`), which is an ordinary maximized-window configuration and not a
/// corner: the laptop this round is aimed at sits at 2176, one step below it.
///
/// So: ask the derive's own question, and when the answer is "no reduction", skip the derive and let
/// the master BE the scrub frame. One buffer, and the frame is stamped at the master's own bucket —
/// which is honest, because that is genuinely the want these bytes were decoded for, and it is what
/// lets the same single deposit serve both tiers.
///
/// v0.8.173 (H9 b) — **TWO OF THE THREE COPIES, NOT ALL OF THEM.** v0.8.172 said "one buffer, no
/// copy", and the third one is still there: the upload thread wraps the frame's `Vec` into an
/// `Arc<[u8]>` before `create_texture` so the tick can park it in L2 with no further copy, and that
/// wrap is a memcpy of the whole ~19.7 MB frame on every fast frame this app has ever produced. What
/// this arm removes is the two that were specific to it — `derive_fast_rgba`'s `rgba.to_vec()` and
/// the second `Vec`→`Arc` that the extra buffer would have needed. The remaining one is a property
/// of the fast tier's staging contract, not of this window.
///
/// FALSIFIER (L28, RED-FIRST): return `false` unconditionally and
/// `the_near_stop_master_is_the_scrub_frame_itself` reddens on the copy it re-introduces; return
/// `true` unconditionally and the same row's reduction half reddens (a 2176 want would be served a
/// 2560 frame under a 2560 bucket, i.e. the fast tier silently upgraded behind the user's setting).
#[inline]
#[must_use]
pub(crate) fn master_serves_scrub(master_long: u32, want: u32, sup: bool) -> bool {
    falcon_decode::near_stop_skip_resize(
        master_long,
        falcon_decode::fast_decode_target(want, sup),
    )
}

/// v0.8.170: the full-res tier's line when the frame came out of the RAM L2 instead of a decoder.
///
/// It matches the grammar of the derive worker's own line — "(no decode — one decode served both
/// tiers)" — deliberately, because it is the same claim about the same master seen from the other
/// tier. It carries no `in N ms (ENGINE)` clause, which is the point: a measurement pass counts
/// engine decodes per shot off exactly that clause, and this frame did not have one.
pub(crate) fn full_res_from_l2_line(id: usize, w: u32, h: u32) -> String {
    format!(
        "full-res #{id}: {w}×{h} from the RAM L2 (no decode — one decode served both tiers)"
    )
}

/// v0.8.115: the DETAIL tier's derive line. Byte-identical to the string the worker inlined.
pub(crate) fn derive_detail_line(id: usize, w: u32, h: u32, ms: u32) -> String {
    format!(
        "fast #{id} derived from the full-res frame: {w}x{h} in {ms} ms \
         (no decode — one decode served both tiers)"
    )
}

/// v0.8.170 + v0.8.172 (G4): the ONE-DECODE arm's derive line, now emitted from the derive worker
/// (the reduction moved there). Same claim, same grammar as [`derive_detail_line`] — the two are the
/// same sentence about the same master seen from its two producers — plus the master's own dims,
/// because the ABSENCE of a second `full-res #N: … in NNN ms (ENGINE)` line for this id is how a
/// measurement pass counts engine decodes per shot.
pub(crate) fn one_decode_derive_line(
    id: usize,
    w: u32,
    h: u32,
    ms: u32,
    mw: u32,
    mh: u32,
) -> String {
    format!(
        "fast #{id} derived from its own full-res decode: {w}x{h} in {ms} ms \
         (no decode — one decode served both tiers; the {mw}x{mh} master is banked for the \
         full-res tier)"
    )
}

/// v0.8.172 (G7 ii): the near-stop arm's line, and it is a DIFFERENT sentence on purpose.
///
/// Here no reduction ran at all. Printing [`one_decode_derive_line`] with the master's dims on both
/// sides — "derived … 2560x1920 … the 2560x1920 master" — would tell a reader a Lanczos pass
/// produced a frame the same size as its source, which is the one thing that never happens on this
/// path and would send them hunting a resampler bug. It says what actually occurred: one buffer, no
/// copy, both tiers.
pub(crate) fn one_decode_master_line(
    id: usize,
    w: u32,
    h: u32,
    target: u32,
) -> String {
    format!(
        "fast #{id} IS its own full-res decode: the {w}x{h} master serves the scrub tier unreduced \
         (the scrub ask is {target}; a reduction from {} would copy the frame, not shrink it) and \
         is banked for the full-res tier — one buffer, no derive",
        w.max(h)
    )
}

/// v0.8.172 (G9) — **MAY A FULL-RES FRAME BE PUBLISHED ON THIS TICK, OR IS THE SETTINGS SHEET'S PACE
/// HOLDING IT?** The v0.8.157 §4 rule, lifted out of `step_upload_detail` so the RAM-serve path
/// cannot answer it differently.
///
/// A publish is where a full-res frame crosses to the U1 upload thread, which stages it on SLINT'S
/// OWN Device+Queue — the queue the Settings scroll is trying to present from. That is true of a
/// ~19.7 MB `DetailFromRam` serve exactly as it is of a decoded frame: the serve skips the DECODE,
/// not the staging, and v0.8.170 routed it around this gate entirely, so a browse with Settings open
/// could stage one every tick. `SETTINGS_PUBLISH_PACE_MS` caps them to ~4 a second.
///
/// `c_outstanding` is "the user is waiting on their OWN frame" (`det_sent` holds `c` from request to
/// dequeue). While it is true nothing is paced, because everything published in that window is the
/// frame the person is looking at rather than speculation — and at the RAM-serve site the same
/// exemption is spelled the other way round, by never pacing `next == c`, since a RAM serve is
/// answered without a request ever having been sent.
///
/// L43 — WHAT UN-SETS IT: closing the sheet, or `FALCON_SETTINGS_THROTTLE=0`. No latch, no timer, no
/// hysteresis: every term is re-read each tick.
#[inline]
#[must_use]
pub(crate) fn full_res_publish_paced(
    throttle: bool,
    c_outstanding: bool,
    since_last_publish: Option<std::time::Duration>,
) -> bool {
    throttle
        && !c_outstanding
        && since_last_publish
            .is_some_and(|d| d.as_millis() < u128::from(SETTINGS_PUBLISH_PACE_MS))
}

/// v0.8.172 (G2) — **WHAT THE DETAIL TIER'S GPU-COLOUR DOOR ANSWERED.** Three values, because the
/// lane has three outcomes and this door had been flattening one of them.
pub(crate) enum ManagedAnswer {
    /// A finished frame: RGBA8 already converted into the output gamut on the assembly device.
    #[cfg_attr(not(any(windows, test)), expect(dead_code, reason = "read only on Windows; the tests build it on every host"))]
    Served { rgba: Vec<u8>, w: u32, h: u32 },
    /// This file cannot take the door. The caller falls through to the ordinary chain, which still
    /// contains the hardware lane (through the hook) and then the WIC ladder.
    Declined,
    /// v0.8.172 (G2): the decode was ABANDONED mid-grid because the browse moved on. NOT a decline:
    /// the caller must send its skip marker and stop, with no second route walk.
    #[cfg_attr(not(any(windows, test)), expect(dead_code, reason = "read only on Windows; the tests build it on every host"))]
    Superseded,
}

/// v0.8.172 (G2) — **THE COLLAPSE THAT WAS THE ROUND'S SECOND R-DEFECT, WRITTEN AS ONE FUNCTION SO A
/// ROW CAN HOLD IT.**
///
/// v0.8.171's managed door mapped `HwHeicAnswer::Declined | HwHeicAnswer::Superseded => None` and
/// argued that the caller's fall-through would meet the same signal again through the hook. It does
/// not, and the price of the argument was measured in the round's own evidence base: the fall-through
/// is a SECOND walk of `route()`, whose step (5) is a `checkout` that blocks up to `HW_WAIT_MS`
/// (5000 ms) on exactly the session saturation the setting exists to relieve; whose busy-decline then
/// hands the file to WIC's software HEVC decoder (6–9.8 s per frame, measured on the 08-06 laptop);
/// and whose answer is booked by `note_hw_heic_route` as a DECLINE — which can step a serving folder
/// to Declining, re-arm the E6 flood protections and disarm this round's Wave-1 arm entirely. All of
/// that for a photograph the app had already decided nobody was waiting for.
///
/// FALSIFIER (L28, RED-FIRST): map `Superseded` to `ManagedAnswer::Declined` — which is exactly
/// v0.8.171's line — and `the_managed_door_answers_an_abort_as_an_abort` reddens.
#[cfg(any(windows, test))]
pub(crate) fn managed_answer(a: falcon_decode::HwHeicAnswer) -> ManagedAnswer {
    match a {
        falcon_decode::HwHeicAnswer::Served { rgb, w, h } => {
            // The `rgb` field carries RGBA on the managed contract — the door's own `FinishOut`
            // chose the pixel format, and the hook's field name is the SOURCE contract's.
            ManagedAnswer::Served { rgba: rgb, w, h }
        }
        falcon_decode::HwHeicAnswer::Declined => ManagedAnswer::Declined,
        falcon_decode::HwHeicAnswer::Superseded => ManagedAnswer::Superseded,
    }
}

/// v0.8.172 (G12) — **DOES THIS FULL-RES OUTCOME FEED THE FOLDER'S SERVED/DECLINED LEDGER?**
///
/// The ledger (`note_hw_heic_route`) is what PROMOTES a folder to the hardware lane and what DEMOTES
/// it back, and a demotion re-arms the E6 flood protections and disarms the one-decode arm. So the
/// question of what may enter it is a posture decision, not bookkeeping, and it gets a predicate.
///
/// An ABORT enters nothing. It served no frame and it declined no file: the app stopped a decode of
/// its own accord, and the session went back to the pool clean. Counting it either way would teach a
/// folder something untrue about a lane that is working perfectly. The `!superseded` term is
/// redundant against `decoded_some` today — an abort produces no frame — and it is written anyway,
/// because it is the term the ROW is about and a later refactor that gives the abort a placeholder
/// frame must fail here rather than quietly poison a posture.
///
/// FALSIFIER (L28): drop `!superseded` and `an_abort_moves_no_ledger_no_memo_and_no_latch` reddens.
#[inline]
#[must_use]
pub(crate) fn detail_feeds_ledger(kind: SrcKind, decoded_some: bool, superseded: bool) -> bool {
    kind == SrcKind::Heic && decoded_some && !superseded
}

/// v0.8.173 (H11) — **DOES THIS EMPTY FULL-RES RESULT LATCH `det_failed`?** The other half of what
/// an abort must not move, and until now it was carried by the ORDER of two `continue`s in the
/// detail drain rather than by anything a test could ask.
///
/// `det_failed` stops a shot ever being asked for again in this folder (until a folder swap, an
/// explicit retry tap or the cloud-placeholder sweep). That is right for a decode that FAILED —
/// corrupt bytes, an unsupported bitstream — and wrong for the two results that carry no frame
/// because the app changed its mind: the G2 jump-away abandon and v0.8.171's mid-grid abort. Both
/// arrive as `w == 0` WITH the skip marker set, and both leave the shot immediately re-requestable.
///
/// FALSIFIER (L28): drop the `!skipped` term and `an_abort_moves_no_ledger_no_memo_and_no_latch`
/// reddens — every superseded decode would exile its own photograph from the sharp tier.
#[inline]
#[must_use]
pub(crate) fn detail_marks_failure(w: u32, h: u32, skipped: bool) -> bool {
    !skipped && (w == 0 || h == 0)
}

/// v1.0.0-rc (FIX 2026-09-07, round X1 / F3) — **ONE THUMBNAIL REQUEST, AND WHETHER ANYBODY IS
/// LOOKING AT IT.**
///
/// The tuple `(idx, gen, delta)` this replaces carried no answer to that question, and the thumb
/// pipeline had nowhere to put one: ONE unbounded FIFO (`main.rs`'s `thumb_req` channel), one
/// shared receiver, every worker taking jobs in arrival order. Three producers feed it —
/// `filmstrip::step_filmstrip`'s visible window, `review_selection::step_selection`'s visible Review tiles and
/// `folder_grid::step_folder_grid`'s visible dock cells are all PICTURES ON THE SCREEN; `folder_grid::step_frost_feed`
/// is pure speculation (160 px blur mips so a LATER fast decode skips its ~20 % downscale) — and
/// the speculative one runs FIRST in the tick (`frame_control.rs`'s `frost_feed` step, ahead of `film`,
/// `sel` and `grid`).
///
/// So after a folder open or a jump, up to `FROST_FEED_PENDING_MAX` = 32 speculative mip jobs sat
/// in front of the tiles the user was looking at: 32 ÷ W workers × the owner's measured
/// `decode-stats thumb PNG med=66–86 ms` ≈ **600 ms at four workers, 1 200 ms at two**, against a
/// visible tile's own budget of a couple of hundred. The 32/48 pending partition bounds ADMISSION,
/// never ORDER, which is why no existing thumb row could see it — they all assert membership.
///
/// `explicit` is written at the send site, by the step that knows: it is the difference between a
/// blur source and a photograph somebody is looking at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ThumbReq {
    pub(crate) idx: usize,
    /// The folder generation the request was made under — the worker drops a stale one.
    pub(crate) gen: u64,
    /// v0.8.0: the shot's MANUAL rotation delta; the worker composes the thumbnail with it.
    pub(crate) delta: u8,
    /// Is a tile showing this shot on the screen right now?
    pub(crate) explicit: bool,
    /// Upgrade an existing queued job only; never start another decode if it has left the queue.
    pub(crate) promote_only: bool,
    /// Remove this shot's queued work and signal the running decoder. The interface
    /// already released the pending slot in `folder_grid::step_retire_thumbs`.
    pub(crate) retire: bool,
    // 2026-10-28 (the cloud-only round): no request kind may download. Round 2b's `local_only` (the
    // whole folder's request only, cleared when a tile promoted it) is gone: the worker checks EVERY
    // job's file just before the read (`main.rs::run_thumb_job_with`), so no lane can opt back in.
}
impl ThumbReq {
    pub(crate) fn same_job(&self, other: &Self) -> bool {
        (self.gen, self.idx, self.delta) == (other.gen, other.idx, other.delta)
    }

    /// A tile the user is looking at — the strip's window, the Review panel's visible tiles, the
    /// folder dock's visible cells.
    pub(crate) fn explicit(idx: usize, gen: u64, delta: u8) -> ThumbReq {
        ThumbReq { idx, gen, delta, explicit: true, promote_only: false, retire: false }
    }
    /// The frost feeder's mip coverage and the whole folder's preparation: nobody is waiting for it.
    pub(crate) fn speculative(idx: usize, gen: u64, delta: u8) -> ThumbReq {
        ThumbReq { idx, gen, delta, explicit: false, promote_only: false, retire: false }
    }

    pub(crate) fn promote(idx: usize, gen: u64, delta: u8) -> ThumbReq {
        ThumbReq { idx, gen, delta, explicit: true, promote_only: true, retire: false }
    }

    /// The tile scrolled out of every visible window before its decode started.
    pub(crate) fn retire(idx: usize, gen: u64) -> ThumbReq {
        ThumbReq { idx, gen, delta: 0, explicit: false, promote_only: false, retire: true }
    }
}

/// 2026-10-27 (round 2b, owner: "do the check") — **IS EITHER OF THIS SHOT'S FILES ONLY IN THE CLOUD
/// NOW?** The folder scan's rule (either file of a pair; `falcon_decode`'s scan tags a pair the same
/// way), asked again through `probe` (in production `falcon_decode::file_is_cloud_placeholder`,
/// metadata only: it never downloads). Since the cloud-only round (28 October) the workers ask about
/// [`read_file`]'s one file instead; this either-file answer decides only whether the scan's tag
/// (`meta.cloud_tagged`, `Shot::cloud_placeholder`) may be dropped (`cloud_sweep::step_cloud_landed_with`).
#[must_use]
pub(crate) fn shot_is_cloud_only(shot: &Shot, probe: impl Fn(&std::path::Path) -> bool) -> bool {
    shot.raw.as_deref().is_some_and(&probe) || shot.jpg.as_deref().is_some_and(&probe)
}

/// 2026-10-28 (the cloud-only round, owner: "stop the downloads") — **WHICH OF A PHOTO'S TWO FILES A
/// READ TAKES.** `Finished` is `shot.jpg` (the JPEG, PNG, TIFF, HEIC… beside a RAW, or alone); `Raw`
/// is `shot.raw`. A RAW+JPEG pair can have one on this device and the other only in the cloud (in
/// JPEG mode, viewing downloads only the JPEG), so a note says which (owner answer 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CloudFile {
    Finished,
    Raw,
}

/// …and the kind of work reading it: a thumbnail, a browse preview (the fast tier) or a
/// full-resolution frame (the detail tier, which develops the RAW in RAW mode).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadTier {
    Thumb,
    Fast,
    Detail { raw_mode: bool },
}

/// The files found only in the cloud just before a read, `(generation, photo, file)`: written by the
/// three workers ([`note_cloud`]), read by every producer that would ask for that file again
/// ([`cloud_noted`], [`cloud_noted_in`]). It is `Film::cloud_skipped`, cleared on a folder swap; a
/// file that is on this device again leaves it (`cloud_sweep::step_cloud_landed_with`,
/// `cloud_sweep::step_cloud_retry_with`).
pub(crate) type CloudNotes = Mutex<HashSet<(u64, usize, CloudFile)>>;

/// **THE FILE `tier` READS FOR `shot`**, mirroring the decoders' own choice: the finished file when
/// the shot has one that is its picture (`has_jpg`; a passenger is not), else the RAW (its embedded
/// preview); and in RAW mode the detail tier develops the RAW. Thumbnails and browse previews always
/// read the finished file of a pair (`falcon_decode::jpeg_source`, `read_orientation(shot, false)`,
/// `shot_source_gamut`), so a pair whose RAW alone is in the cloud still shows its picture. `None`
/// = nothing is read (an undecodable sole source).
///
/// FALSIFIER (L28): return the RAW for a pair and `read_file_follows_the_decoders_choice` reddens.
#[must_use]
pub(crate) fn read_file(shot: &Shot, tier: ReadTier) -> Option<(CloudFile, &std::path::Path)> {
    if matches!(tier, ReadTier::Detail { raw_mode: true }) && shot.has_raw {
        return shot.raw.as_deref().map(|p| (CloudFile::Raw, p));
    }
    if shot.has_jpg {
        shot.jpg.as_deref().map(|p| (CloudFile::Finished, p))
    } else {
        shot.raw.as_deref().map(|p| (CloudFile::Raw, p))
    }
}

/// A worker found `(idx, file)` only in the cloud just before reading it: note it for the folder
/// still open. Asked under the lock, round 2b's rule: a swap moves the generation before
/// `Film::on_folder_swap` clears this set under the same lock, so an old folder's find never lands in
/// the new folder's set. Returns whether it is the folder's FIRST note (one log line per folder).
pub(crate) fn note_cloud(notes: &CloudNotes, generation: &AtomicU64, gen: u64, idx: usize, file: CloudFile) -> bool {
    let mut s = notes.lock().unwrap_or_else(|e| e.into_inner());
    generation.load(Ordering::Relaxed) == gen && s.insert((gen, idx, file)) && s.len() == 1
}

/// Has the file `tier` reads for `shot` (photo `idx`) been found only in the cloud this folder?
#[must_use]
pub(crate) fn cloud_noted(notes: &HashSet<(u64, usize, CloudFile)>, gen: u64, idx: usize, shot: &Shot, tier: ReadTier) -> bool {
    !notes.is_empty() && read_file(shot, tier).is_some_and(|(f, _)| notes.contains(&(gen, idx, f)))
}

/// [`cloud_noted`] for a window of photos, under ONE short lock (`folder_grid::failed_thumbs_in`'s
/// discipline); empty at once when nothing is noted, so a local folder pays one uncontended lock.
pub(crate) fn cloud_noted_in(
    notes: &CloudNotes, gen: u64, shots: &[Shot], tier: ReadTier, idxs: impl Iterator<Item = usize>,
) -> HashSet<usize> {
    let n = notes.lock().unwrap_or_else(|e| e.into_inner());
    if n.is_empty() {
        return HashSet::new();
    }
    idxs.filter(|&i| shots.get(i).is_some_and(|s| cloud_noted(&n, gen, i, s, tier))).collect()
}

/// **IS THIS PREVIEW OR FULL-RESOLUTION READ REFUSED?** The one rule the fast and detail workers
/// share (design 4). Only work nobody is looking at is refused (`local_only`, set by the tick for
/// anything but the photos on screen), never the current photo (`explicit_now`: the tick's answer
/// can be a pop old), and only when the file this tier reads is online-only (`probe`, metadata
/// only). Returns the file to note.
///
/// FALSIFIER (L28): drop either exemption and `the_refusal_rule_spares_what_is_on_screen` reddens.
#[must_use]
pub(crate) fn speculative_read_refused(
    local_only: bool, explicit_now: bool, shot: &Shot, tier: ReadTier, probe: impl Fn(&std::path::Path) -> bool,
) -> Option<CloudFile> {
    if !local_only || explicit_now {
        return None;
    }
    read_file(shot, tier).filter(|(_, p)| probe(p)).map(|(f, _)| f)
}

/// Fix round 2 (11 November 2026, `CS-13`) — **THE WHITE-BALANCE READING NEVER OPENS AN ONLINE-ONLY
/// RAW THAT THE VIEW DOES NOT READ.** The info panel's colour temperature comes from the RAW. In
/// Preview (JPEG) mode the stage reads a pair's JPEG, so opening its online-only RAW for the reading
/// would download a file viewing never asked for (logic.md, "Each kind of work is judged by the file it
/// reads"). `raw_viewed` (RAW mode, or a photo with no finished picture) is decided by the tick when it
/// asks; `probe` is metadata only. In RAW mode, or for a RAW on this device, the RAW is read as before.
///
/// FALSIFIER (L28): drop the `raw_viewed` exemption and `the_white_balance_reading_skips_only_a_cloud_raw_the_view_does_not_read`
/// reddens on the RAW-mode row; drop the probe and it reddens on the Preview-mode row.
#[must_use]
pub(crate) fn wb_read_refused(raw_viewed: bool, raw: &std::path::Path, probe: impl Fn(&std::path::Path) -> bool) -> bool {
    !raw_viewed && probe(raw)
}

/// What the white-balance worker answers: the reading (`None` when the RAW carries no usable white
/// balance, cached like any reading), or that it opened nothing because the RAW is only in the cloud
/// and the view does not read it ([`wb_read_refused`]; never cached, so RAW mode can ask again).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WbAnswer {
    Kelvin(Option<u32>),
    CloudOnly,
}

/// R1 (Codex's review, 29 October 2026) — **ONE FULL-RESOLUTION JOB, ONE READ OF THE RAW-MODE
/// SWITCH.** The detail worker reads the switch here, once, and both the cloud check and the job's
/// reads (orientation, development, the finished-file decode) take the answer. Read twice, an
/// Image-to-RAW toggle landing between the two would pass a pair's local JPEG and then open its
/// online-only RAW. A job that read the old mode still has its frame discarded by the RAW-mode epoch
/// the worker read before this, so a toggle costs at worst a re-decode, never a download.
/// `Ok(mode)` = go on in `mode`; `Err(file)` = refused, note `file`.
///
/// FALSIFIER (L28): read the switch again for the `Ok` and
/// `a_raw_mode_toggle_mid_job_never_changes_the_file_read` reddens.
pub(crate) fn detail_job_mode(
    raw_mode: &AtomicBool, local_only: bool, explicit_now: bool, shot: &Shot, probe: impl Fn(&std::path::Path) -> bool,
) -> Result<bool, CloudFile> {
    let mode = raw_mode.load(Ordering::Relaxed);
    match speculative_read_refused(local_only, explicit_now, shot, ReadTier::Detail { raw_mode: mode }, probe) {
        Some(file) => Err(file),
        None => Ok(mode),
    }
}

/// Both pool shapes sort requests by visibility, preserving arrival order within each class.
/// The Mac elastic workers drain the channel when they look for work. The fixed pool uses
/// the same lanes behind a condition variable, so its foreground worker can wait for a tile
/// while the ordinary workers are busy preparing the folder.
#[cfg(any(test, target_os = "macos"))]
pub(crate) struct ThumbQueue {
    rx: Receiver<ThumbReq>,
    lanes: ThumbLanes,
}

#[derive(Default)]
pub(crate) struct ThumbLanes {
    /// Tiles on the screen, in arrival order.
    explicit: VecDeque<ThumbReq>,
    /// The frost feeder's mip coverage, in arrival order.
    speculative: VecDeque<ThumbReq>,
    deferred: VecDeque<(ThumbReq, Arc<crate::work_room::Tile>)>,
    active: Vec<(ThumbReq, std::sync::Weak<crate::work_room::Tile>)>,
}
impl ThumbLanes {
    pub(crate) fn park(&mut self, r: ThumbReq) {
        if r.explicit && !r.promote_only {
            // With one usable slot an arriving visible request gets the next boundary.
            // A cooperative decoder can yield once. Opaque decodes finish their unit.
            for (_, link) in &self.active {
                if let Some(tile) = link.upgrade() {
                    if tile.width.load(Ordering::Relaxed) == 1 && tile.running_heavy.load(Ordering::Acquire)
                        && !tile.yielded.swap(true, Ordering::AcqRel) {
                        tile.stop.store(true, Ordering::Release);
                    }
                }
            }
        }
        if r.retire || r.promote_only {
            for (job, link) in &self.active {
                if let Some(tile) = link.upgrade() {
                    if r.retire && (job.gen, job.idx) == (r.gen, r.idx) {
                        tile.retired.store(true, Ordering::Release);
                        tile.stop.store(true, Ordering::Release);
                    } else if job.same_job(&r) {
                        tile.visible.store(true, Ordering::Release);
                    }
                }
            }
        }
        if r.retire {
            // Channel order means this removes only requests sent before the retirement; a later
            // re-request of the same tile arrives after it and is kept.
            let stale = |q: &ThumbReq| (q.gen, q.idx) == (r.gen, r.idx);
            self.explicit.retain(|q| !stale(q));
            self.speculative.retain(|q| !stale(q));
            self.deferred.retain(|(q,_)| !stale(q));
            return; // like a promotion, it never becomes a job of its own
        }
        if r.promote_only {
            if let Some(i) = self.speculative.iter().position(|q| q.same_job(&r)) {
                if let Some(mut job) = self.speculative.remove(i) {
                    job.explicit = true;
                    self.explicit.push_back(job);
                }
            }
            return; // already running, completed, or explicit: no duplicate
        }
        if r.explicit {
            self.explicit.push_back(r);
        } else {
            self.speculative.push_back(r);
        }
    }
    pub(crate) fn defer(&mut self, req: ThumbReq, tile: Arc<crate::work_room::Tile>) {
        if !tile.retired.load(Ordering::Acquire) { self.deferred.push_back((req, tile)); }
    }
    pub(crate) fn claim(&mut self, req: ThumbReq) -> Arc<crate::work_room::Tile> {
        if let Some(i) = self.deferred.iter().position(|(q,_)| q.same_job(&req)) {
            let tile = self.deferred.remove(i).unwrap().1;
            tile.dispatched.store(true, Ordering::Release);
            return tile;
        }
        let tile = crate::work_room::Tile::new(req.explicit);
        self.active.retain(|(_,t)| t.strong_count() != 0);
        self.active.push((req,Arc::downgrade(&tile)));
        tile
    }
    pub(crate) fn pop(&mut self, visible_only: bool) -> Option<ThumbReq> {
        // The extra dispatcher may already be handing the fresh tile to the
        // single-slot lane. Its absence from the inbox doesn't mean it ran.
        let fresh = !self.explicit.is_empty() || (!self.deferred.is_empty() && self.active.iter()
            .filter_map(|(_,w)| w.upgrade()).any(|t| t.dispatched.load(Ordering::Acquire)
                && t.visible.load(Ordering::Acquire) && !t.yielded.load(Ordering::Acquire)));
        let waiting = |visible| self.deferred.iter().find_map(|(req, tile)| {
            (tile.visible.load(Ordering::Acquire) == visible && !(fresh && tile.yielded.load(Ordering::Acquire)) && tile.ready())
                .then_some(ThumbReq { explicit: visible, ..*req })
        });
        waiting(true).or_else(|| self.explicit.pop_front()).or_else(|| {
            if visible_only { None } else { waiting(false).or_else(|| self.speculative.pop_front()) }
        })
    }
}

#[cfg(any(test, target_os = "macos"))]
impl ThumbQueue {
    pub(crate) fn new(rx: Receiver<ThumbReq>) -> ThumbQueue {
        ThumbQueue { rx, lanes: ThumbLanes::default() }
    }

    /// Unrestricted dequeue for the channel and promotion tests.
    #[cfg(test)]
    pub(crate) fn try_take(&mut self) -> Option<ThumbReq> {
        self.try_take_for(false)
    }

    /// The elastic pool can reserve a slot for visible tiles while work ahead is narrowed.
    #[cfg(target_os = "macos")]
    pub(crate) fn claim(&mut self, req: ThumbReq) -> Arc<crate::work_room::Tile> { self.lanes.claim(req) }
    #[cfg(target_os = "macos")]
    pub(crate) fn defer(&mut self, req: ThumbReq, tile: Arc<crate::work_room::Tile>) { self.lanes.defer(req,tile); }
    pub(crate) fn try_take_for(&mut self, visible_only: bool) -> Option<ThumbReq> {
        while let Ok(req) = self.rx.try_recv() { self.lanes.park(req); }
        self.lanes.pop(visible_only)
    }
    /// Blocking version for the channel and promotion handover tests.
    #[cfg(test)]
    pub(crate) fn take_via(
        &mut self, look: impl FnMut(&mut ThumbQueue) -> Option<ThumbReq>,
    ) -> Result<ThumbReq, std::sync::mpsc::RecvError> {
        self.take_with_idle_hook(look, || {})
    }

    // The hook makes the receive-after-empty race deterministic in the regression
    // test. The production empty closure optimizes away; waiting still uses recv.
    #[cfg(test)]
    fn take_with_idle_hook(
        &mut self, mut look: impl FnMut(&mut ThumbQueue) -> Option<ThumbReq>, mut before_wait: impl FnMut(),
    ) -> Result<ThumbReq, std::sync::mpsc::RecvError> {
        loop {
            if let Some(r) = look(self) { return Ok(r); }
            before_wait();
            let first = self.rx.recv()?;
            self.lanes.park(first);
            // A promotion of in-flight/completed work may intentionally add no
            // job. Wait again instead of treating that wakeup as a decode request.
        }
    }
}

/// Shared prefetch job state: a queue paced by the cache bar's two sides + the set currently decoding.
pub(crate) struct Pump {
    pub(crate) claims: crate::photo_flight::Claims,
    pub(crate) list: (u64, Arc<crate::identity::ShotIndex>),
    pub(crate) retired: Vec<(crate::photo_flight::Ticket,bool)>,
    pub(crate) times: Option<crate::preview_timing::QueueTimes>,
    pub(crate) queue: VecDeque<usize>,
    pub(crate) inflight: HashSet<usize>,
    /// v0.8.112 (R3): the ids the TICK admitted as CAPPED-CLASS work this enqueue. Written only by
    /// the tick (which rebuilds `queue` and this set together), read-and-removed by the worker at
    /// pop. It is the hand-off that lets the worker bump `costly_inflight` without re-deriving a
    /// cost class from a shot list that may already have been replaced under it.
    pub(crate) costly_q: HashSet<usize>,
    /// Costly decodes with a place in the active list, classified at pop from `costly_q`.
    /// A landing moves a compatible selected decode and retires the other running tickets.
    /// `costly_count` counts retired costly tickets while workers still hold them, without
    /// looking up their old places in the new list.
    pub(crate) costly_inflight: HashSet<usize>,
    /// 2026-10-28 (the cloud-only round): the queued ids NOBODY IS LOOKING AT — the tick's admission
    /// marks every id but the photos on screen (`support::displayed_shot`), the hover ask is marked
    /// too (`pump_push_front(.., true)`), `prime_jump`'s jump target is not. Moved to the job at
    /// [`pump_pop`], cleared with the queue. The worker reads only an unmarked job's file when it is
    /// online-only (`main.rs::run_fast_job_with`, [`speculative_read_refused`]).
    pub(crate) local_only_q: HashSet<usize>,
    /// Checked requests waiting for working room, by place in this generation.
    pub(crate) deferred: HashMap<usize, (crate::work_room::Pending, crate::PreviewDemand)>,
}

impl Pump {
    pub(crate) fn costly_count(&self) -> usize {
        self.costly_inflight.len() + self.retired.iter().filter(|(ticket,costly)| *costly && ticket.held_elsewhere()).count()
    }

    pub(crate) fn running_count(&self) -> usize {
        self.inflight.len() + self.retired.iter().filter(|(ticket,_)| ticket.held_elsewhere()).count()
    }

    pub(crate) fn land_list(&mut self, gen: u64, index: Arc<crate::identity::ShotIndex>, previous_place: usize,
        selected: Option<(crate::identity::ShotId,bool)>, start: usize, keep_fast: bool, flight_camera: Option<crate::camera_view::LandingPolicy>) {
        // A superseded worker may still occupy a costly seat. Its old place is immediately free.
        self.retired.retain(|(ticket,_)| ticket.held_elsewhere());
        let retiring: Vec<_> = self.inflight.iter().filter_map(|place| {
            Some((*place,(self.claims.ticket_at(*place)?,self.costly_inflight.contains(place))))
        }).collect();
        let running = self.claims.land(gen, previous_place, selected, start, keep_fast, flight_camera)
            && self.inflight.contains(&previous_place);
        let costly = self.costly_inflight.contains(&previous_place);
        let queued = keep_fast && self.queue.contains(&previous_place);
        let capped = self.costly_q.contains(&previous_place);
        let local_only = self.local_only_q.contains(&previous_place);
        self.clear_queue();
        self.inflight.clear();
        self.costly_inflight.clear();
        if running {
            self.inflight.insert(start);
            if costly { self.costly_inflight.insert(start); }
        } else if queued {
            pump_push_front(self, start, capped, local_only);
        }
        self.retired.extend(retiring.into_iter().filter(|(i,_)| !running || *i != previous_place).map(|(_,ticket)| ticket));
        self.list = (gen, index);
    }

    pub(crate) fn pop_request(&mut self, position: usize) -> Option<(usize, u32, bool, crate::photo_flight::Ticket)> {
        self.retired.retain(|(ticket,_)| ticket.held_elsewhere());
        let (place, cost, local_only) = pump_pop_at(self, position)?;
        let ticket = self.claims.issue(self.list.0, place, self.list.1.id_at(place), true);
        Some((place, cost, local_only, ticket))
    }

    /// Cost and cloud admission marks belong to this queue build.
    pub(crate) fn clear_queue(&mut self) {
        self.times = None;
        self.queue.clear();
        self.costly_q.clear();
        self.local_only_q.clear();
        self.deferred.clear();
    }
}

/// v0.8.114 (V9): THE pop hand-off, in one place. A worker takes the queue's head, marks it
/// in flight, and moves the tick's cost mark from "queued" to "decoding" — no format lookup, so
/// nothing here can go stale against a shot list that was swapped under it. Returns the index and
/// the COSTLY concurrency at this instant (itself included) — the sample's regime annotation, and
/// whether nobody is looking at it (the cloud-only round's mark, [`Pump::local_only_q`]).
///
/// WHY IT IS A FUNCTION: v0.8.112 wrote this body once in the pool worker and once again in the
/// test rig, and the rig's copy made ROW 1's stated falsifier ("drop the `costly_inflight` bump at
/// the worker's pop and the second-tick row fails") vacuous — deleting the production bump left
/// every integration row green. With one function and three callers (the fixed pool, the mac
/// elastic pool's `try_fast`, and `Rig::pop_all`) the falsifier bites on all three shapes at once.
#[cfg(test)]
pub(crate) fn pump_pop(p: &mut Pump) -> Option<(usize, u32, bool)> {
    pump_pop_at(p, 0)
}

/// Keep cost and cloud bookkeeping identical when an explicit request passes waiting work ahead.
pub(crate) fn pump_pop_at(p: &mut Pump, position: usize) -> Option<(usize, u32, bool)> {
    let i = p.queue.remove(position)?;
    p.inflight.insert(i);
    if p.costly_q.remove(&i) {
        p.costly_inflight.insert(i);
    }
    let local_only = p.local_only_q.remove(&i);
    Some((i, p.costly_count() as u32, local_only))
}

/// Adaptive hi-res region request: decode shot `id` once (cached), then crop these
/// NORMALISED rects `(u0,v0,u1,v1, out_long)` — the visible tile + its neighbours — in
/// PARALLEL, so dragging to a nearby area is instant (the tiles are already cached).
pub(crate) struct RoiReq {
    pub(crate) timing: Option<crate::zoom_trace::RequestTiming>,
    pub(crate) crops: Vec<crate::roi::Crop>,
    pub(crate) rects: Vec<(f32, f32, f32, f32, u32)>,
    // Fix round 2 (`CS-77`): asked by Compare (`step_roi_compare`), so the worker records the time of
    // its decodes as Compare's, not the single view's (`RoiDecodeMs`).
    pub(crate) compare: bool,
}

/// Fix round 2 (`CS-77`): each view's most recent completed zoom decode, in ms (index 0 the single
/// view, 1 Compare; 0 = none yet this session). Written by the zoom worker after a request that really
/// decoded a source (a cached source does not count), read by the tick for `roi::zoom_stillness`.
pub(crate) type RoiDecodeMs = Arc<[AtomicU32; 2]>;
/// One decoded region tile and its clamped display rectangle. Keep the actual
/// unturned crop source dimensions through upload, including a RAW fallback.
pub(crate) struct RoiRes {
    pub(crate) crop: crate::roi::Crop,
    pub(crate) sampling: f32, // output pixels per native crop pixel, at most one
    pub(crate) timing: Option<Box<crate::zoom_trace::TileTiming>>,
    pub(crate) id: usize,
    pub(crate) gamut: Gamut, // the output gamut this tile was colour-converted to (the tick drops stale-gamut tiles)
    /// F3 (CODEBASE_REVIEW_2026-07 §5 defect #5): the custom-profile content generation this tile was
    /// colour-converted under — the profile generation in the request's key (`zoom_source::Key::profile`), taken on
    /// the interface thread when the crop was asked for; 0 unless the output is Custom. `Gamut::Custom`
    /// is data-less, so a Custom→Custom profile reload (re-run monitor auto-detect after a Settings
    /// change) can't be told apart by `gamut` alone; the tick drops a tile whose gen no longer matches
    /// live, so an old-profile tile that survived `drop_developed_caches` in flight can't re-enter the
    /// cache. (The YUV path converts fresh at upload, so a mismatch there merely re-crops — self-healing.)
    pub(crate) prof_gen: u64,
    pub(crate) rgba: Vec<u8>,
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) u0: f32,
    pub(crate) v0: f32,
    pub(crate) u1: f32,
    pub(crate) v1: f32,
    pub(crate) source_dims: (u32, u32),
    // v0.8.0 rotation: the display turns this tile was requested under (echoed from RoiReq). The
    // upload thread rotates the tile pixels by this via the shader UV transform; the drain drops the
    // tile when it no longer matches the live effective turns (like a stale gamut). u0..v1 above are
    // DISPLAY-space (already re-expressed by the worker).
    pub(crate) turns: u8,
}
/// E4: a cropped-YUV zoom tile on its way to the upload thread's fused GPU convert. `meta`
/// is a normal [`RoiRes`] with an EMPTY `rgba` (w/h = the crop's luma dims; u0..v1 = the
/// SNAPPED rect crop_region_yuv returned); `planes` feed [`falcon_gpu::YuvConvert`] with
/// `src` = the shot's SOURCE gamut (the convert runs src→meta.gamut on the GPU, so the
/// worker's cached YUV stays gamut-unconverted). Both tile flavours land as UploadDone::Roi.
pub(crate) struct RoiYuvRes {
    pub(crate) planes: RoiYuvPlanes,
    pub(crate) meta: RoiRes,
}
pub(crate) struct RoiYuvPlanes {
    pub(crate) y: Vec<u8>,
    pub(crate) cb: Vec<u8>,
    pub(crate) cr: Vec<u8>,
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) cw: u32,
    pub(crate) ch: u32,
    pub(crate) src: Gamut,
}
/// A cached hi-res tile (the overlay picks the best one covering the viewport each frame).
#[derive(Clone)]
pub(crate) struct RoiTile {
    pub(crate) format: crate::roi::TileFormat,
    pub(crate) timing: Option<Box<crate::zoom_trace::TileTiming>>,
    /// The photo this tile is a piece of, by the photo's id: a tile follows its photo through any
    /// change of the list's order, and is never drawn for another photo. Code that asks "is this a
    /// tile of the photo at place `c`" resolves the place once (`identity::live_id(c)`) and
    /// compares ids.
    pub(crate) id: crate::identity::ShotId,
    pub(crate) u0: f32,
    pub(crate) v0: f32,
    pub(crate) u1: f32,
    pub(crate) v1: f32,
    pub(crate) src_long: u32,
    pub(crate) img: slint::Image,
    pub(crate) bytes: u64,
    // v0.8.0 rotation: the display turns baked into this tile's texture (+ its display-space rect).
    // Select/coverage only trust tiles whose turns match the live effective value, so a manual
    // rotate (1b) can never show a stale-orientation tile.
    pub(crate) turns: u8,
}
/// Stage 4 (15 November 2026): a zoom tile that is dropped hands its texture to the upload thread first
/// (`retire`), as the photo caches' entries do, so the interface thread's drop is not the one that frees it.
impl Drop for RoiTile {
    fn drop(&mut self) {
        retire(&self.img);
    }
}
/// The tile currently shown — to avoid re-setting the overlay texture every frame.
pub(crate) struct RegionState {
    pub(crate) id: usize,
    pub(crate) u0: f32,
    pub(crate) v0: f32,
    pub(crate) u1: f32,
    pub(crate) v1: f32,
    pub(crate) src_long: u32,
}

pub(crate) fn clamp_pan(px: &mut f32, py: &mut f32, w: f32, h: f32, sw: f32, sh: f32) {
    let mx = ((w - sw) / 2.0).max(0.0);
    let my = ((h - sh) / 2.0).max(0.0);
    *px = px.clamp(-mx, mx);
    *py = py.clamp(-my, my);
}

/// Bound the live offset after a rotation or a landing with unchanged inspection geometry.
/// A centered photo stays centered when a quarter turn swaps its width and height.
pub(crate) fn pan_after_rotation(
    px: f32,
    py: f32,
    new_img_w: f32,
    new_img_h: f32,
    sw: f32,
    sh: f32,
) -> (f32, f32) {
    let (mut x, mut y) = (px, py);
    clamp_pan(&mut x, &mut y, new_img_w, new_img_h, sw, sh);
    (x, y)
}

/// The live stage offset in logical pixels, and its fraction of the displayed photo on each axis.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PanCarry {
    pub(crate) px: f32,
    pub(crate) py: f32,
    /// px / img_w_old (|fx| < 0.5 by construction: |pan| ≤ mx < img_w/2). 0 when img_w_old = 0.
    pub(crate) fx: f32,
    /// py / img_h_old (same bounds).
    pub(crate) fy: f32,
    /// Shape of the rectangle the person was inspecting, including a provisional preview.
    pub(crate) aspect: f32,
}

impl PanCarry {
    pub(crate) fn capture(app: &MainWindow) -> Self {
        let (px, py) = (app.get_pan_x(), app.get_pan_y());
        let (w, h) = (app.get_img_w(), app.get_img_h());
        Self { px, py, fx: if w > 0.0 { px / w } else { 0.0 },
            fy: if h > 0.0 { py / h } else { 0.0 }, aspect: app.get_view_aspect() }
    }
}

/// The existing boundary between carrying logical pixels and proportional offsets across shapes.
pub(crate) const CARRY_ASPECT_EPS: f32 = 0.015;

/// An oriented source aspect, or the range consistent with a sampled picture. A thumbnail
/// can contain a camera preview accepted within 2%; an ordinary downsize rounds to texels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct PhotoShape {
    pub(crate) aspect: f32,
    pub(crate) error: f32,
}

pub(crate) enum PhotoSample {
    Resized,
    Thumbnail,
    /// The finished picture (or embedded rendition) of a RAW that has yet to develop.
    FinishedPreviewOfRaw,
}

impl PhotoShape {
    pub(crate) fn source(aspect: f32) -> Self { Self { aspect, error: 0.0 } }

    pub(crate) fn from_frame((w, h): (u32, u32), sample: PhotoSample, source: Option<f32>) -> Self {
        if let Some(aspect) = source { return Self::source(aspect); }
        let aspect = w as f32 / h.max(1) as f32;
        let sampling = 1.0 / w.min(h).max(1) as f32;
        let error = match sample {
            PhotoSample::Resized => aspect * sampling,
            PhotoSample::Thumbnail => aspect * (sampling + 1.0 / 49.0),
            // A sibling JPEG can have an entirely different crop. Its dimensions say
            // nothing about the RAW, even when the JPEG itself was decoded perfectly.
            PhotoSample::FinishedPreviewOfRaw => f32::INFINITY,
        };
        Self { aspect, error }
    }

    /// Keep the visible rectangle while both measurements can describe the same source.
    /// Carry the tighter evidence forward so a run of previews cannot widen the interval.
    pub(crate) fn place(self, rectangle: f32, incoming: Self) -> (f32, Self) {
        if rectangle <= 0.0 || self.aspect <= 0.0
            || (self.aspect - incoming.aspect).abs() > self.error + incoming.error {
            return (incoming.aspect, incoming);
        }
        (rectangle, if incoming.error < self.error { incoming } else { self })
    }
}

/// A matching shape keeps the stage offset. A different shape uses the same fraction
/// of the displayed photo. The caller clamps against the destination's own bounds.
pub(crate) fn carry_pan(c: PanCarry, new_aspect: f32, new_img_w: f32, new_img_h: f32) -> (f32, f32) {
    let same = c.aspect > 0.0
        && new_aspect > 0.0
        && ((new_aspect - c.aspect) / c.aspect).abs() <= CARRY_ASPECT_EPS;
    if same {
        (c.px, c.py)
    } else {
        (c.fx * new_img_w, c.fy * new_img_h)
    }
}

/// Keep a fit-stage tile's top-left corner fixed when its source aspect refines the fitted
/// box. The centered origin changes by half the dimension difference on each axis. Zoomed
/// tiles and base textures already share their registered box and never need this adjustment.
pub(crate) fn reanchor_pan(
    pan_x: f32,
    pan_y: f32,
    old_img_w: f32,
    old_img_h: f32,
    new_img_w: f32,
    new_img_h: f32,
) -> (f32, f32) {
    (pan_x + (new_img_w - old_img_w) / 2.0, pan_y + (new_img_h - old_img_h) / 2.0)
}

/// v0.8.185 (B1) — **WHAT IS ON THE STAGE**: the shot index, the TIER that produced the pixels
/// (`true` = the full-res detail tier; `false` = the fast proxy, a thumb stand-in or a placeholder),
/// and the DEVELOP-CONFIG EPOCH (`det_epoch`) that was live when they were presented.
///
/// **THE THIRD TERM IS v0.8.185's FIX**, from the owner's 08-14 report: *"when zoomed in, switching
/// between JPG and RAW does not have any effect, while it works fine when not zoomed in"*.
/// `on_set_raw` invalidates every CACHE (the epoch bump, `clear_developed`, the ROI tiles + overlay)
/// and this record was the one thing it could not invalidate, because the record did not carry the
/// develop config. At zoom with "Always sharp" ON the §43 hold suppresses every intermediate present
/// while the detail cache is empty, so the new-mode frame arrived at a gate whose key `(c, true)`
/// had not changed and whose dims had not changed either (a CR3's develop and its own JPG are both
/// 8192x5464 on the owner's R5, and both are under `DETAIL_CAP_FULL`) — and `set_photo` never ran.
/// Not a delay: a LATCH. It survived further flips and the zoom out, and only a shot change, a
/// rotate (`rotate_invalidate` nulls this record — its comment has named the class since v0.8.0) or
/// a folder swap broke it. At FIT the same defect merely never showed, by accident: the fast tier
/// reads no develop config, so it presents `(c, false)` and the key alternates on its own.
///
/// **WHY THE EPOCH IS AN EXACT KEY, not an approximation.** The detail drain rejects every landing
/// whose `epoch != det_epoch_now` (`render_upload.rs`, `UploadDone::Detail`), so every frame IN the detail
/// cache was developed under the CURRENT epoch by construction. "The epoch live at present time" is
/// therefore the presented frame's OWN develop epoch, not a proxy for it.
pub(crate) type ShownRec = (usize, bool, u64);

/// v0.8.185 (B1) — **DOES THE STAGE NEED A NEW `set_photo` THIS TICK?** `step_display`'s present
/// gate, extracted whole from the thirty-parameter step that owns the caches, so the record it reads
/// ([`ShownRec`]) — and above all its new epoch term — can be reasoned about and tested on its own.
///
/// The four ways a present is owed, in the order the expression asks them:
///   1. **`!same_key`** — a different SHOT, a different TIER, or (v0.8.185) a different DEVELOP
///      EPOCH. The third is the RAW/JPG flip under the zoomed hold: same shot, same tier, same dims,
///      a different photograph.
///   2. **`dims_changed`** — the same key at new dims (a bucket grow re-uploading the fast frame);
///      the one same-key present that has always fired.
///   3. **`shown_standin && main_some`** — the stand-in -> real transition at IDENTICAL dims (a
///      source whose long side is <= `THUMB_DIM`), which neither of the first two can see; without
///      it `photo-ready` stays false over a stand-in and zoom/pan/1:1 are dead.
///   4. the **placeholder** (an unsupported/failed source with no frame at all) and the **stand-in**
///      itself, each recorded as `(c, false, epoch)` so it presents once per landing, not per tick.
///
/// The first three are conjoined with `main_some`: with no real frame there is nothing to present,
/// and the §43 always-sharp HOLD rests on exactly that — a mode flip empties the detail cache, so
/// `main == None` and the previous sharp pixels stay on the stage until the new-mode frame lands.
/// The epoch term changes WHEN that landing presents, never whether the hold holds.
///
/// `standin_slot_free` is `shown != Some((c, false, epoch))`, derived ONCE at the call site and
/// shared by the placeholder arm here and the stand-in's own gate there — they ask the same
/// question ("does the stage already hold c's non-frame under this develop config?"), and two
/// hand-written copies of one question is how they drift.
///
/// **AND WHETHER THAT PRESENT IS A FRAME ARRIVAL** (v0.8.185 W3) — see [`Present`]. The gate answers
/// both because only the gate holds the terms that separate them, and a second predicate somewhere
/// else would be the fourth copy of a question this round already de-duplicated twice.
///
/// FALSIFIER (L28): each row of `the_present_gate_sees_a_develop_config_change` (the present half)
/// and `the_arrival_tag_excludes_the_epoch_only_fast_re_present` (the tag half) names the exact edit
/// that reddens it; the round's red-first runs were the epoch row — key compared as
/// `(shown.0, shown.1) == (key.0, key.1)`, i.e. the pre-v0.8.185 two-term key — and the W3 row.
#[inline]
#[must_use]
#[expect(clippy::nonminimal_bool, reason = "the condition is written as the rule reads; the minimised form would regroup or reorder what is evaluated")]
pub(crate) fn present_decision(
    shown: Option<ShownRec>,
    shown_dims: (u32, u32),
    shown_standin: bool,
    key: ShownRec,
    // `Some(dims)` <=> a real decoded frame for `c` exists this tick (the detail cache's, or the
    // fast tier's under the want-filter) — the step's `main`, reduced to what the gate reads.
    main_dims: Option<(u32, u32)>,
    // `(unsupported || failed) && main.is_none()` — the placeholder's own precondition, without the
    // once-per-landing latch, which is `standin_slot_free` below.
    placeholder_wanted: bool,
    standin_some: bool,
    standin_slot_free: bool,
) -> Present {
    let same_key = shown == Some(key);
    let main_some = main_dims.is_some();
    let dims_changed = same_key && main_dims.is_some_and(|d| d != shown_dims);
    let presents = ((!same_key || dims_changed || (shown_standin && main_some)) && main_some)
        || (placeholder_wanted && standin_slot_free)
        || standin_some;
    if !presents {
        return Present::No;
    }
    // v0.8.168 (F2), unchanged and now expressed here: a 256 px thumb STAND-IN and the failed-shot
    // PLACEHOLDER are not arrivals. Both are cheap frames with no publish anywhere inside their gap,
    // and folding cheap frames into `arr` moves its percentile DOWN — toward "the arrivals are
    // fine", which is precisely the wrong reading for the instrument that exists to find the tail.
    if !main_some {
        return Present::Untagged;
    }
    // ── v0.8.185 (W3): THE THIRD EXCLUSION, AND WHY IT IS EXACT ─────────────────────────────────
    // B1 gave the fast branch one redundant re-present per epoch bump at fit: the same cached
    // texture, re-handed to Slint because the epoch moved under it. That is not a photograph
    // appearing — nothing was decoded, nothing was staged, there is no publish in its gap — and the
    // controls that provoke it (Resolution limit, Adaptive Hi-Res, Simulate VRAM) are exactly the
    // ones a mid-run A/B campaign moves, so leaving it in would pollute `arr` precisely when it is
    // being read.
    //
    // The discrimination is EXACT rather than heuristic, on three facts:
    //   1. every `det_epoch` bump site empties the detail cache in the same statement group
    //      (`clear_developed()` / `detail.clear()`), so the FIRST present after a bump is always the
    //      fast branch — `want_full` needs a cached full-res frame, and there is none;
    //   2. the fast tier is epoch-invariant on every axis but the output gamut, and the gamut route
    //      nulls `shown` outright, so there `shown == None`, this test is false, and the present is
    //      tagged (it is a genuine re-upload in the new gamut);
    //   3. therefore a DETAIL-branch present under a new epoch cannot be redundant — it is the
    //      new-config frame landing, which is the RAW-flip fix's own case and a genuine publish-tail
    //      sample. `!key.1` is what keeps it tagged.
    // `!shown_standin` is the fourth term for the same reason: pixels that were never the real frame
    // cannot be "the same pixels again", so a stand-in → real transition stays an arrival even when
    // the dims coincide and the epoch moved.
    let epoch_only_fast_repeat = !key.1
        && !shown_standin
        && main_dims == Some(shown_dims)
        && shown.is_some_and(|(i, tier, ep)| (i, tier) == (key.0, key.1) && ep != key.2);
    if epoch_only_fast_repeat {
        Present::Untagged
    } else {
        Present::Arrival
    }
}

/// v0.8.185 (W3) — the [`present_decision`] answer: whether to put pixels on the stage, and whether
/// that present is a FRAME ARRIVAL for the `arr` instrument (`support::note_frame_arrival`).
///
/// The two questions travel together because the terms that separate them — the tier, the stand-in
/// latch, the epoch — are the gate's own, and because `arr`'s exclusion contract had already been
/// stated twice in prose (v0.8.167, v0.8.168 F2) and broken once by a change made elsewhere.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Present {
    /// Nothing to do: the stage already holds the right pixels under the current develop config.
    No,
    /// Present, but do NOT tag it — a stand-in, a placeholder, or the fast tier's redundant
    /// epoch-only re-present of pixels that are already on the stage.
    Untagged,
    /// Present, and tag it: this is the shot's own decoded frame reaching the stage.
    Arrival,
}

impl Present {
    /// Does the stage need `set_photo` this tick?
    #[inline]
    #[must_use]
    pub(crate) fn presents(self) -> bool {
        !matches!(self, Present::No)
    }
    /// …and does that present belong in the arrival instrument?
    #[inline]
    #[must_use]
    pub(crate) fn is_arrival(self) -> bool {
        matches!(self, Present::Arrival)
    }
}

/// v0.8.123 (I5b) — THE PUMP'S FRONT-PUSH, in one place, exactly like [`pump_pop`] is.
///
/// `prime_jump` (main.rs) is the tick's ONLY co-writer of the fast pump's queue: a discontinuous
/// jump front-pushes its target so the decode starts this instant rather than next tick. Its guard
/// tested `queue.front() != Some(idx)` — the FRONT alone — so a target already sitting MID-queue
/// (the ordinary case: the tick rebuilds the prefetch window every tick, and a filmstrip click
/// usually lands inside it) was enqueued a SECOND time. `pump_pop` moves the cost mark out of
/// `costly_q` on the first pop, so the duplicate popped with no `costly_inflight` entry: a second
/// full, uncancellable, multi-second HEVC decode of the same shot that the concurrency cap could
/// not see for its whole life. Bounded and rare, but uncounted — and "uncounted" is the one
/// property the v0.8.112/114 accounting exists to guarantee.
///
/// Remove-then-push-front states the intent in one line ("this id, at the head, exactly once") and
/// keeps the jump's priority, which a bare skip-if-present would have thrown away. `inflight` is
/// still the hard skip: a decode already running cannot be re-prioritised, only duplicated.
/// Returns whether the queue was touched (the caller notifies a worker only then).
///
/// FALSIFIER (L28): put back `queue.front() != Some(idx)` and the mid-queue row reddens with two
/// copies of the id; drop the `retain` and the same row reddens; drop the `inflight` guard and the
/// already-decoding row reddens.
///
/// `local_only` (the cloud-only round): nobody is looking at this photo yet — the hover preview's ask
/// (owner answer 5: a cloud-only Review tile downloads nothing). `prime_jump`'s target is the photo
/// now on screen and passes `false`; an earlier mark for the same id is replaced.
pub(crate) fn pump_push_front(p: &mut Pump, idx: usize, capped: bool, local_only: bool) -> bool {
    if p.inflight.contains(&idx) {
        return false;
    }
    p.times = crate::preview_timing::QueueTimes::take(p).map(|mut times| {times.front(idx); times});
    p.queue.retain(|&x| x != idx);
    p.queue.push_front(idx);
    if capped {
        p.costly_q.insert(idx);
    }
    if local_only {
        p.local_only_q.insert(idx);
    } else {
        p.local_only_q.remove(&idx);
    }
    true
}

#[cfg(test)]
#[path = "frame_payloads_tests.rs"]
mod tests;

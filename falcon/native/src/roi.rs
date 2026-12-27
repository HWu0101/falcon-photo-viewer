//! v0.8.31 (architecture round 3, PLAN §64): the ROI / ZOOM-TIER subsystem. ONE struct owning the
//! scattered adaptive-hi-res (zoomed-region) decode-tier state so its clearing happens BY CONSTRUCTION —
//! the same two-path pattern [`crate::DetailTier`] established in round 2 — instead of the hand-maintained
//! checklists in `apply_scan` + `drop_developed_caches` + the develop-config handlers that history keeps
//! proving fragile (the §61 `frost_map` miss; the v0.8.13→15 delete-identity episode). `main()` used to
//! clone FOUR separate ROI handles into the tick closure and thread them through the `step_roi_*`
//! signatures; they now live here and one `Rc<RoiZoom>` clones in.
//!
//! The interface shares the failure latch and the two full RGB sources with the zoom workers.
//! The interface owns the tiles, displayed region and source dimensions.
//!
//!   • `tiles`  — the decoded hi-res zoom tiles (current viewport + pre-loaded neighbours), each an
//!                output-gamut-converted SOURCE crop, LRU by bytes. A landing can park compatible
//!                tiles in `kept_tiles` until the tick restores them. Both sets are UI-thread-only.
//!   • `region` — the overlay descriptor ([`RegionState`]) for the tiles currently shown (which shot +
//!                normalised rect they cover, so the overlay texture isn't re-set every frame). Cleared in
//!                LOCKSTEP with `tiles` at every site (the overlay is meaningless without its tiles) but it
//!                is NOT a colour cache, so it was never inside `drop_developed_caches` — it is a
//!                swap-EXTRA here + a direct field at the develop-config handlers. UI-thread-only (was
//!                `roi_region`).
//!   • `failed` — the worker marks a broken, unsupported or over-cap source at (generation, index).
//!                Its folder, RAW and explicit retry resets keep their usual scope. A memory refusal
//!                belongs to the source receipt and is handled by `Sources`.
//!   • `src`, `raw_src`, `camera_src` — unoriented finished-file, developed RAW and embedded JPEG
//!                dimensions. All are folder-scoped. Only the first two measure a zoom percentage.
//!
//! DELIBERATELY OUT (shared with other consumers, not folder-swap-cleared, channel/atomic plumbing, or not
//! a UI-thread handle at all — see the round-3 report):
//!   `roi_busy` (the one-region-decode-in-flight `AtomicBool` tick↔worker handshake — the single worker clears it
//!   after finishing or discarding its request; NOT swap-cleared — direct parity with round-2's `det_busy`),
//!   `roi_max` / `roi_ss` / `roi_base` (the zoom-tile cap / super-sample factor / decode floor — VRAM-
//!   budget TIER state co-managed with `fast_budget`/`detail_budget`/`detail_cap` inside the `VramTier`
//!   value-struct + rewritten by the OOM-recovery / dev sim-VRAM control — parity with the budgets both
//!   prior rounds parked), the ROI request/result CHANNELS (`roi_req_tx`, `roi_res_rx`, `roi_yuv_res_rx` —
//!   plumbing, parity with the `Detail`/`Decoded` channels FastTier/DetailTier excluded), the zoom/pan
//!   GESTURE + motion state (`last_view` motion-detect, `roi_settle` settle timer, `pan_carry` zoom-
//!   persistence, `pan_at_press` press anchor — DISPLAY/INPUT state read by non-ROI-tier steps, e.g.
//!   `step_display` consumes `pan_carry`; none is a swap/develop-cleared cache). The zoom source store owns the RGB and JPEG plane buffers. The worker owns its header memo.
use crate::*;

/// Each photo's unoriented source size, under the photo's id (`identity::ByShot`: read by the place
/// the photo has in the list on screen).
pub(crate) type SourceDims = crate::identity::ByShot<(u32, u32)>;

/// Geometry fixed by an accepted 1:1 click. A geometry or photo change before dispatch restores
/// the ordinary settle rule, even if no input callback caused that change.
#[derive(Clone, Copy, PartialEq)]
struct ClickView {
    generation: u64,
    indices: [usize; 2],
    turns: [u8; 2],
    compare: bool,
    raw: bool,
    zoom: f32,
    scale: f32,
    rects: [Option<DrawArea>; 2],
}
impl ClickView {
    fn read(app: &MainWindow, generation: u64, indices: [usize; 2], rot: &RotState) -> Option<Self> {
        if !app.get_photo_view_shown() || app.get_inspection_blocked() || app.get_zoom() <= 1.0 {
            return None;
        }
        let compare = app.get_compare();
        let rects = if compare {
            if app.get_cmp_loading_a() || app.get_cmp_loading_b()
                || app.get_cmp_a_idx() != indices[0] as i32 || app.get_cmp_b_idx() != indices[1] as i32
                || app.get_photo_a().size().width == 0 || app.get_photo_b().size().width == 0 {
                return None;
            }
            let (a, b) = compare_draw_areas(app, app.get_cmp_hw(), app.get_cmp_hh());
            [Some(visible_fraction(app.get_cmp_a_x(), app.get_cmp_a_y(), app.get_cmp_a_w(), app.get_cmp_a_h(), a)?),
             Some(visible_fraction(app.get_cmp_b_x(), app.get_cmp_b_y(), app.get_cmp_b_w(), app.get_cmp_b_h(), b)?)]
        } else {
            if !app.get_photo_ready() { return None; }
            [Some(visible_fraction(app.get_img_x(), app.get_img_y(), app.get_img_w(), app.get_img_h(), stage_draw_area(app))?), None]
        };
        Some(Self { generation, indices, turns: indices.map(|i| rot.effective(i)), compare, raw: app.get_raw_mode(),
            zoom: app.get_zoom(), scale: app.window().scale_factor(), rects })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TileFormat {
    pub(crate) raw: bool,
    pub(crate) colour: u64,
    pub(crate) source_dims: (u32, u32),
    pub(crate) sampling: f32,
}

#[cfg(test)]
impl Default for TileFormat {
    fn default() -> Self {
        Self { raw: false, colour: support::cm_bake_key(Gamut::Srgb.to_i32()), source_dims: (1, 1), sampling: 1.0 }
    }
}

/// A crop can be smaller than its source even though the source was decoded
/// at full size. Compare sample densities across differently sized rectangles.
pub(crate) fn crop_sampling(rect: DrawArea, dims: (u32, u32), output: u32) -> f32 {
    let native = ((rect.2 - rect.0) * dims.0 as f32).max((rect.3 - rect.1) * dims.1 as f32).round();
    (output as f32 / native.max(1.0)).min(1.0)
}

/// A paired RAW can fall back to a differently sized finished image. Measure
/// the new rectangle in the same pixels as the worker measured the cached crop,
/// allowing one pixel for rounding.
fn enough_detail(tile: &RoiTile, rect: DrawArea, out: u32, source_long: u32) -> bool {
    let (w, h) = tile.format.source_dims;
    let dims = if tile.turns & 1 == 0 { (w, h) } else { (h, w) };
    (tile.format.raw || tile.src_long >= source_long)
        && tile.format.sampling + 0.00001 >= crop_sampling(rect, dims, out.saturating_sub(1))
}

/// The destination and output settings a finished crop must still match. Its own
/// photo rectangle stays valid through a pan, a zoom or movement of the other half.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct CropView {
    half: Option<usize>,
    scale: f32,
    limits: (u32, f32),
}

impl CropView {
    fn read(app: &MainWindow, half: Option<usize>, limits: (u32, f32)) -> Self {
        Self { half, scale: app.window().scale_factor(), limits }
    }
}

#[derive(Clone)]
pub(crate) struct Crop {
    pub(crate) key: zoom_source::Key,
    pub(crate) turns: u8,
    pub(crate) view: CropView,
    dims: (u32, u32),
    has_raw: bool,
}

impl Crop {
    #[cfg(test)]
    pub(crate) fn worker_test(key: zoom_source::Key) -> Self {
        Self { key, turns: 0, has_raw: false, dims: (1, 1),
            view: CropView { half: None, scale: 1., limits: (8192, 1.) } }
    }

    fn requested(roi: &RoiZoom, app: &MainWindow, place: usize, gen: u64, raw_mode: bool,
        has_raw: bool, dims: (u32, u32), turns: u8, half: Option<usize>, limits: (u32, f32)) -> Self {
        let key = roi.sources.key(place, gen, raw_mode && has_raw, Gamut::from_i32(app.get_output_gamut()),
            falcon_color::custom_profile_gen());
        Self { key, turns, has_raw, dims, view: CropView::read(app, half, limits) }
    }

    pub(crate) fn full_bytes(&self) -> u64 { zoom_source::rgb_bytes(self.dims) }

    pub(crate) fn crop_bytes(&self, rects: &[(f32, f32, f32, f32, u32)]) -> u64 {
        rects.iter().fold(0u64, |total, &(u0, v0, u1, v1, out)| {
            let rect = display_rect_to_source(self.turns, u0, v0, u1, v1);
            total.saturating_add(falcon_decode::crop_work_bytes(self.dims.0, self.dims.1, rect, out)
                .unwrap_or(usize::MAX) as u64)
        })
    }

    pub(crate) fn eligible(&self, sources: &zoom_source::Sources, rects: &[(f32, f32, f32, f32, u32)]) -> bool {
        sources.eligible(&self.key, || self.crop_bytes(rects), |w, h| rects.iter().all(|&(u0,v0,u1,v1,out)| {
            let (u0,v0,u1,v1) = display_rect_to_source(self.turns, u0, v0, u1, v1);
            ((u1-u0).clamp(0.,1.) * w as f32).max((v1-v0).clamp(0.,1.) * h as f32).max(1.) as u32 <= out
        }))
    }

    pub(crate) fn place(&self, app: &MainWindow, gen: u64, dst: Gamut, rot: &RotState,
        displayed: [usize; 2], compare: bool, limits: (u32, f32)) -> Option<usize> {
        let (g, id) = self.key.destination()?;
        (g == gen && self.key.colour_matches(dst) && self.turns == rot.effective(id)
            && self.key.raw == (self.has_raw && rot.raw_mode.get()) && app.get_roi_hi_res()
            && app.get_photo_view_shown() && compare == self.view.half.is_some()
            && displayed[self.view.half.unwrap_or(0)] == id
            && self.view == CropView::read(app, self.view.half, limits)).then_some(id)
    }
}

pub(crate) struct RoiZoom {
    fixed_click: Cell<Option<(Instant, ClickView)>>,
    pub(crate) zoom_anchor: Cell<Option<inspection::ZoomAnchor>>,
    pub(crate) sources: Arc<zoom_source::Sources>,
    pub(crate) tiles: RefCell<Vec<RoiTile>>,
    pub(crate) region: RefCell<Option<RegionState>>,
    pub(crate) failed: Arc<Mutex<HashSet<(u64, usize)>>>,
    pub(crate) src: RefCell<SourceDims>,
    /// Only the JPEG actually read from a RAW with no usable finished sibling.
    /// A Library thumbnail or the size of the sensor cannot supply this value.
    pub(crate) camera_src: RefCell<SourceDims>,
    /// Unoriented developed sizes from RAW-only metadata or an actual RAW
    /// develop, before the detail cap. A finished header remains separate in `src`.
    pub(crate) raw_src: RefCell<HashMap<usize, (u32, u32)>>,
    /// Keeping the view on a sort change: the tiles of a kept view, waiting for the next tick's
    /// `step_bookkeeping` to finish its clear (a swap resets `last_seen`, so that tick clears `tiles`).
    /// The tick moves them into `tiles` right after it.
    pub(crate) kept_tiles: RefCell<Vec<RoiTile>>,
}

impl RoiZoom {
    /// The gate and both memory estimates need the same unrotated dimensions.
    /// Only a pair can use the finished-file fallback while its develop is pending.
    pub(crate) fn tile_dimensions(&self, index: usize, shot: Option<&Shot>, raw_mode: bool) -> Option<(u32, u32)> {
        let finished = || self.src.borrow().get(&index).copied();
        let dims = match shot {
            Some(s) if raw_mode && s.has_raw => self.raw_src.borrow().get(&index).copied()
                .or_else(|| if s.has_jpg { finished() } else { None }),
            Some(s) if !s.has_jpg && s.has_raw => self.camera_src.borrow().get(&index).copied(),
            _ => finished(),
        };
        dims.filter(|&(w, h)| w > 0 && h > 0)
    }

    /// A RAW-only photo's capped base can still reach native resolution across
    /// the view. Check the texture actually shown, not another cached neighbour.
    pub(crate) fn native_raw_tile(&self, app: &MainWindow, index: usize, turns: u8, half: Option<usize>) -> bool {
        if !app.get_roi_hi_res() || app.get_compare() != half.is_some() { return false; }
        let halves = || compare_draw_areas(app, app.get_cmp_hw(), app.get_cmp_hh());
        let (image, view) = match half {
            None if app.get_region_active() => (app.get_region_photo(),
                visible_fraction(app.get_img_x(), app.get_img_y(), app.get_img_w(), app.get_img_h(), stage_draw_area(app))),
            Some(0) if app.get_region_a_active() => (app.get_region_photo_a(),
                visible_fraction(app.get_cmp_a_x(), app.get_cmp_a_y(), app.get_cmp_a_w(), app.get_cmp_a_h(), halves().0)),
            Some(1) if app.get_region_b_active() => (app.get_region_photo_b(),
                visible_fraction(app.get_cmp_b_x(), app.get_cmp_b_y(), app.get_cmp_b_w(), app.get_cmp_b_h(), halves().1)),
            _ => return false,
        };
        let Some(view) = view else { return false };
        let Some(shot) = identity::live_id(index) else { return false };
        let Some(&(w, h)) = self.raw_src.borrow().get(&index) else { return false };
        let raw = app.get_raw_mode();
        self.tiles.borrow().iter().any(|tile| {
            let (tw, th) = tile.format.source_dims;
            tile.id == shot && tile.turns == turns && tile.format.raw == raw
                && tile.format.sampling >= 1.0 && single_tile_covers(tile, view)
                && navigation::frame_carries_source(tw, w) && navigation::frame_carries_source(th, h)
                && crate::soft_edge_wire::Picture::same(&tile.img, &image)
        })
    }

    fn retain_display_tiles(&self, app: &MainWindow, raw_mode: bool, shots: &[Shot]) {
        let colour = support::cm_bake_key(app.get_output_gamut());
        self.tiles.borrow_mut().retain(|tile| {
            tile.format.colour == colour && tile.format.raw == (raw_mode &&
                identity::live_position(tile.id).and_then(|at| shots.get(at)).is_some_and(|s| s.has_raw))
        });
    }

    pub(crate) fn clear_click(&self) { self.fixed_click.set(None); }

    pub(crate) fn remember_click(&self, app: &MainWindow, at: Instant, generation: u64, ids: [usize; 2], rot: &RotState) {
        if app.get_zoom() > 1.0 { self.sources.zoom_gesture(ids); }
        let source = self.src.borrow();
        let known = ids.iter().all(|id| source.get(id).is_some_and(|&(w, h)| w > 0 && h > 0));
        let view = if known { ClickView::read(app, generation, ids, rot) } else { None };
        self.fixed_click.set(view.map(|view| (at, view)));
    }

    fn click_for_view(&self, app: &MainWindow, generation: u64, ids: [usize; 2], rot: &RotState,
        photo_moved: Instant) -> Option<Instant> {
        let (at, fixed) = self.fixed_click.get()?;
        if zoom_source::settled(at.saturating_duration_since(photo_moved), None)
            && ClickView::read(app, generation, ids, rot) == Some(fixed) {
            Some(at)
        } else {
            self.clear_click();
            None
        }
    }

    /// The dimensions of the picture being inspected, in display orientation. A paired
    /// JPEG's header describes only that JPEG; a RAW develop may have a different crop.
    pub(crate) fn picture_aspect(&self, idx: usize, shot: &Shot, rot: &RotState, raw_mode: bool) -> Option<f32> {
        let raw = raw_mode && shot.has_raw;
        let dims = if raw {
            self.raw_src.borrow().get(&idx).copied()
        } else if !shot.has_jpg {
            self.camera_src.borrow().get(&idx).copied()
        } else {
            self.src.borrow().get(&idx).copied()
        }?;
        Self::oriented_aspect(dims, rot.effective_from(idx, raw))
    }

    pub(crate) fn browse_aspect(&self, idx: usize, shot: &Shot, rot: &RotState, raw_mode: bool,
        film: &Film, detail: (&RefCell<DetailCache>, u32)) -> Option<f32> {
        self.picture_aspect(idx, shot, rot, raw_mode).or_else(|| {
            if !shot.has_jpg || raw_mode && shot.has_raw { return None; }
            let dims = film.thumb_sources.borrow().get(&idx)?.source_dims?;
            Self::oriented_aspect(dims, rot.effective_from(idx, false))
        }).or_else(|| {
            // As in the zoom readout, a finished or developed detail frame below the cap
            // has the actual source dimensions. Cache entries are already oriented.
            if !(shot.has_jpg || (raw_mode && shot.has_raw)) { return None; }
            let cache = detail.0.borrow();
            let (_, w, h) = cache.get(&idx)?;
            (*w > 0 && *h > 0 && (*w).max(*h) < detail.1).then(|| *w as f32 / *h as f32)
        })
    }

    fn oriented_aspect((w, h): (u32, u32), turns: u8) -> Option<f32> {
        if w == 0 || h == 0 { return None; }
        Some(if turns & 1 == 0 { w as f32 / h as f32 } else { h as f32 / w as f32 })
    }

    pub(crate) fn new() -> RoiZoom {
        RoiZoom {
            fixed_click: Cell::new(None),
            zoom_anchor: Cell::new(None),
            sources: Arc::default(),
            tiles: RefCell::new(Vec::new()),
            region: RefCell::new(None),
            failed: Arc::new(Mutex::new(HashSet::new())),
            src: RefCell::new(SourceDims::new()),
            camera_src: RefCell::new(SourceDims::new()),
            raw_src: RefCell::new(HashMap::new()),
            kept_tiles: RefCell::new(Vec::new()),
        }
    }

    /// Clear live colour-managed tiles and those awaiting restoration after a landing.
    /// A gamut, RAW mode or size change can invalidate both sets. Callers manage the
    /// overlay separately. Gamut changes must preserve failures and source dimensions.
    pub(crate) fn clear_developed(&self) {
        self.kept_tiles.borrow_mut().clear();
        self.tiles.borrow_mut().clear();
    }

    /// Folder-swap clearing, BY CONSTRUCTION. Absorbs the ROI-tier entries `apply_scan` used to run as
    /// scattered hand-written lines: the developed tiles via [`clear_developed`](Self::clear_developed)
    /// PLUS the three swap-EXTRAs — the overlay descriptor (`region`), the (gen,idx) failure latch
    /// (`failed`), and the source-dim memo (`src`) — which the gamut/develop-config paths deliberately
    /// leave alone. Called from the ONE `apply_scan` swap chokepoint.
    ///
    /// SEMANTICS preserved EXACTLY (the round-3 contract — a skeptic should check these):
    ///   • `tiles` — on the SWAP path this is cleared TWICE: once by `drop_developed_caches` (which the
    ///     swap still routes through, so the GAMUT path also drops it) and once here via `clear_developed`.
    ///     That double-clear is a DELIBERATE, harmless no-op: the second `clear()` runs on an already-empty
    ///     Vec, and NO reader/writer runs between the two on the UI thread (the intervening `apply_scan`
    ///     lines — fast/detail `on_folder_swap`, then this — touch only OTHER per-tier stores; the ROI
    ///     worker replies on channels and never writes `tiles`; no tick step runs mid-`apply_scan`). It
    ///     STAYS in `drop_developed_caches` because a GAMUT/ICC change — a different call site that never
    ///     reaches this method — must also drop these colour-managed crops (LV5 §6.0). Mirrors the
    ///     FastTier/DetailTier `cache` double-clear exactly.
    ///   • `region` / `failed` / `src` — cleared to empty here (was the standalone `roi_region.take()`,
    ///     `roi_failed…clear()`, `roi_src…clear()` lines in `apply_scan`). All three are folder-scoped:
    ///     the old overlay/latch/dims are meaningless once every index is re-keyed. `clear_developed` does
    ///     NOT touch them, so on the swap path each is cleared exactly ONCE (only `tiles` double-clears).
    ///     This ABSORBS the three scattered `apply_scan` lines — provably inert to move up, nothing between
    ///     reads/writes them and no tick step runs mid-`apply_scan` (same argument as round-2's
    ///     `det_uploading.set(None)`).
    ///   • ORDER among the four is irrelevant: they are independent stores and no reader runs between them
    ///     on the UI thread at the swap chokepoint.
    pub(crate) fn on_folder_swap(&self) {
        self.clear_click();
        self.zoom_anchor.set(None);
        // The source receipts moved under the list lock, before this UI reset.
        self.clear_developed();
        self.region.borrow_mut().take();
        self.failed.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.src.borrow_mut().clear();
        self.camera_src.borrow_mut().clear();
        self.raw_src.borrow_mut().clear(); // lane Z: re-keyed with every other index

    }
}

/// 3b) adaptive hi-res tiles → upload into the LRU tile cache (accept the single-view shot AND both
/// compare halves — else the non-active half's overlay never satisfies has_full and step-6d re-requests
/// forever). Replaces a same-rect lower-res tile; LRU-evicts (oldest first) under the tile VRAM budget.
pub(crate) fn step_upload_roi(
    c: usize,
    // v0.8.178 (W4 tail 2): the folder length, read for ONE thing — `support::displayed_shot` clamps
    // the compare halves' indices with it, so this step's "still wanted" test is spelled identically
    // to the exemption at every holding site (four in the detail tier, two in the fast tier since
    // v0.8.179 — eight sites in all counting this one and the LRU protect [1.0.0-rc, 2026-09-07 (b):
    // NINE at `e814035`, across six steps — the `Park` bound in `step_upload_drain` asks it too.
    // Re-count `support::displayed_shot(` in the product steps across `roi.rs`, `render_prefetch.rs`
    // and `render_upload.rs` before repeating the number (code lines only); the line had carried
    // a stale count for six rounds]; see `valid` below).
    len: usize,
    gen_now: u64,
    cur_gamut: Gamut,
    roi_res_rx: &Receiver<RoiRes>,
    roi_yuv_res_rx: &Receiver<RoiYuvRes>,
    gpu_ready: bool,
    compare: &Cell<bool>,
    cmp_a_idx: &Cell<usize>,
    cmp_b_idx: &Cell<usize>,
    upload_tx: &std::sync::mpsc::SyncSender<UploadJob>,
    rot: &RotState,
    app: &MainWindow,
    limits: (u32, f32),
) {
    if !gpu_ready {
        return;
    }
    // BOUNDED, non-blocking: the ROI worker sends a whole batch (visible tile + 8 neighbours)
    // at once; feed ≤2 to the upload thread per tick (the drain inserts them as they finish).
    // The budget is SHARED across both tile flavours (a request produces one flavour or the
    // other, never both, so this doesn't starve either channel).
    const MAX_ROI_SENDS: usize = 2;
    let mut n = 0;
    let displayed = if compare.get() {
        [cmp_a_idx.get(), cmp_b_idx.get()].map(|i| i.min(len.saturating_sub(1)))
    } else { [c; 2] };
    let valid = |r: &mut RoiRes| {
        let Some(id) = r.crop.place(app, gen_now, cur_gamut, rot, displayed, compare.get(), limits)
            else { return false };
        r.id = id;
        true
    };
    while n < MAX_ROI_SENDS {
        let Ok(mut r) = roi_res_rx.try_recv() else { break };
        if !valid(&mut r) {
            continue; // stale tile — drained free, doesn't hit the cap
        }
        if let Some(t) = &mut r.timing { t.queued = Some(Instant::now()); }
        if upload_tx.try_send(UploadJob::Roi(r)).is_err() {
            // v0.8.151 (YELLOW-10): the upload queue is full, so this tile is DROPPED — not
            // deferred, not re-queued. That is fine and bounded (`step_roi_single` re-requests the
            // rects that stay uncovered), but the house rule is fall soft AND SAY SO, and this
            // was the one landing path in the tick that fell soft in silence — unlike its sibling
            // `render_upload::step_upload_detail`, which logs every deferred full-res. (The comment it replaces asked
            // itself a question and answered it mid-sentence — "…via the worker's channel? no:" —
            // which is the same unresolved-thought-left-in-shipped-code class.)
            //
            // Rate-limited to ~1 Hz with a COUNT, because a zoom-pan drops tiles in bursts: a
            // batch is nine tiles, the tick feeds two, and the queue is eight deep. A per-drop line
            // would log at the tick's 60 Hz, and a line every frame buries the log it belongs in.
            note_roi_drop();
            break;
        }
        n += 1;
    }
    // E4: cropped-YUV tiles take the same validated hop into the upload thread's fused convert.
    while n < MAX_ROI_SENDS {
        let Ok(mut r) = roi_yuv_res_rx.try_recv() else { break };
        if !valid(&mut r.meta) {
            continue;
        }
        if let Some(t) = &mut r.meta.timing { t.queued = Some(Instant::now()); }
        if upload_tx.try_send(UploadJob::RoiYuv(r)).is_err() {
            note_roi_drop(); // dropped — re-requested by viewport coverage, same as the RGB flavour
            break;
        }
        n += 1;
    }
}

/// v0.8.151 (YELLOW-10): count one dropped ROI tile and say so at most once a second.
///
/// The count is the whole point of the throttle: "3 tiles dropped in the last second" is a browse
/// that is fine, and "180" is an upload thread that is not keeping up — a distinction a single
/// throttled line with no number cannot make. Silent when nothing has been dropped since the last
/// line, so a healthy session's log gains nothing at all.
fn note_roi_drop() {
    static DROPPED: AtomicU64 = AtomicU64::new(0);
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let n = DROPPED.fetch_add(1, Ordering::Relaxed) + 1;
    let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let due = g.is_none_or(|at| now_after(at, Duration::from_millis(1000)));
    if !due {
        return;
    }
    *g = Some(Instant::now());
    drop(g);
    DROPPED.store(0, Ordering::Relaxed);
    log_event(&format!(
        "roi: {n} hi-res tile(s) dropped — the upload queue was full; step_roi_single re-requests \
         whatever stays uncovered (bounded, no retry storm)"
    ));
}

/// ROI crop floor: even a tiny selection resolves to at least this long side, so the hi-res tile is
/// always usable. Was a bare `256` literal duplicated in both ROI steppers (v0.8.22 named it).
const ROI_MIN_LONG: u32 = 256;

/// The ROI tile's output long side: the on-screen region's long side super-sampled by `ss`, capped at
/// the tier's `roi_max`, floored at [`ROI_MIN_LONG`]. Shared verbatim by step_roi_single + step_roi_compare.
fn roi_out_long(region_long: f32, ss: f32, roi_max: u32) -> u32 {
    ((region_long * ss) as u32).min(roi_max).max(ROI_MIN_LONG)
}

/// A3c (PLAN-A3 section 8, ruling 3): THE ZOOMED PHOTO AS SHARP INSIDE THE VIEWING AREA AS BEFORE THE SOFT EDGE.
/// With the stage under the bars the zoomed tile covers the part of the photo drawn in the window, not only the part
/// in the viewing area, so under the same caps it would hold fewer of the photo's pixels per screen pixel and fewer
/// neighbours would be prepared ahead. `under_growth` gives, for the part `drawn` (fractions of the photo, `iw` x
/// `ih` on screen) against the part `viewed` in the viewing area: how much longer its long side is (the tile size
/// cap grows by this, which keeps the pixels per screen pixel exactly as before when the cap binds) and how much
/// larger its area (on tiers with the full allowance the tile budget grows by this to keep the number of prepared
/// neighbours). The ruling says
/// the area ratio for both: for the long-side cap the area ratio would make the tile sharper than before and spend
/// more memory, so the cap takes the long-side ratio (the report says so). Both are 1 when nothing differs.
pub(crate) fn under_growth(drawn: (f32, f32, f32, f32), viewed: Option<(f32, f32, f32, f32)>, iw: f32, ih: f32) -> (f32, f32) {
    let Some(v) = viewed else { return (1.0, 1.0) };
    let (dw, dh) = ((drawn.2 - drawn.0) * iw, (drawn.3 - drawn.1) * ih);
    let (vw, vh) = ((v.2 - v.0) * iw, (v.3 - v.1) * ih);
    if !(vw > 0.0 && vh > 0.0 && dw > 0.0 && dh > 0.0) {
        return (1.0, 1.0);
    }
    ((dw.max(dh) / vw.max(vh)).max(1.0), ((dw * dh) / (vw * vh)).max(1.0))
}

/// Neighbour tiles share the same hardware headroom as the full-detail store. Tiers that
/// already afford the full allowance also keep the growth for drawing under the bars.
pub(crate) fn roi_budget(detail_budget: u64, area_growth: f32) -> u64 {
    if detail_budget < ROI_TILE_BYTES {
        detail_budget
    } else if area_growth <= 1.0 {
        ROI_TILE_BYTES
    } else {
        (ROI_TILE_BYTES as f64 * f64::from(area_growth)) as u64
    }
}

/// A3c (ruling 3): the zoom tile's size cap with the growth of [`under_growth`] (today's at 1), never past what the
/// renderer's device holds.
pub(crate) fn roi_cap(roi_max: u32, long_growth: f32) -> u32 {
    if long_growth <= 1.0 {
        return roi_max;
    }
    let limit = match RENDER_MAX_TEX.load(Ordering::Relaxed) {
        0 => roi_max.max(8192),
        l => l,
    };
    ((roi_max as f32 * long_growth).ceil() as u32).min(limit).max(roi_max)
}

/// A3c: the renderer's own `max_texture_dimension_2d` (published at rendering setup; 0 = not yet).
pub(crate) static RENDER_MAX_TEX: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A3b: a rectangle `(x0, y0, x1, y1)` the photo is drawn in (`stage_draw_area`, `compare_draw_areas`).
pub(crate) type DrawArea = (f32, f32, f32, f32);

/// A3b: the rectangle, in the stage's own coordinates `(x0, y0, x1, y1)`, that the photo is DRAWN in. The viewing
/// area `(0, 0, stage-w, stage-h)` as before; with the stage under the bars (`stage-under`), the window's part: up to
/// the window's top under the title bar, left to the window's edge under the grid dock, down under the filmstrip's
/// band (the stage's right edge is the window's already).
pub(crate) fn stage_draw_area(app: &MainWindow) -> DrawArea {
    let (w, h) = (app.get_stage_w(), app.get_stage_h());
    if !app.get_stage_under() {
        return (0.0, 0.0, w, h);
    }
    (-app.get_under_left(), -app.get_under_top(), w, h + app.get_under_bottom())
}

/// A3b: Compare's two halves' drawn rectangles, each in its own half's coordinates (`hw` x `hh` its box): the box as
/// before; with the stage under the bars, carried on under the title bar and the filmstrip's band, and for A left
/// under the grid dock (`cmpa-under` / `cmpb-under` in the window; B's right edge is the window's).
pub(crate) fn compare_draw_areas(app: &MainWindow, hw: f32, hh: f32) -> (DrawArea, DrawArea) {
    if !app.get_stage_under() {
        return ((0.0, 0.0, hw, hh), (0.0, 0.0, hw, hh));
    }
    let (top, bottom) = (-app.get_under_top(), hh + app.get_under_bottom());
    ((-app.get_under_left(), top, hw, bottom), (0.0, top, hw, bottom))
}

/// The part of a picture drawn at `(ix, iy)`, `iw` x `ih`, that falls inside `area` (`x0, y0, x1, y1`), as fractions
/// of the picture `(u0, v0, u1, v1)`; `None` when they do not meet. What the zoomed region tile is prepared for.
pub(crate) fn visible_fraction(ix: f32, iy: f32, iw: f32, ih: f32, area: DrawArea) -> Option<(f32, f32, f32, f32)> {
    let (x0, y0, x1, y1) = area;
    let (vl, vt) = (ix.max(x0), iy.max(y0));
    let (vr, vb) = ((ix + iw).min(x1), (iy + ih).min(y1));
    if !(vr > vl && vb > vt) {
        return None;
    }
    Some((
        ((vl - ix) / iw).clamp(0.0, 1.0),
        ((vt - iy) / ih).clamp(0.0, 1.0),
        ((vr - ix) / iw).clamp(0.0, 1.0),
        ((vb - iy) / ih).clamp(0.0, 1.0),
    ))
}

/// Fix round 2 (11 November 2026, `CS-77`) — **ON A SLOW DECODER, A ZOOM-PIECE DECODE STARTS ONLY FOR A
/// PHOTO YOU HAVE STOPPED ON.** A zoom piece needs the whole source decoded (0.5-1.5 s on a laptop CPU,
/// seconds in RAW mode; tens of ms with nvJPEG), one at a time, with no way to stop one. The view's own
/// settle (`roi_settle`, 70 ms after a zoom or pan) never moved when the PHOTO changed, so a wheel step
/// or an arrow tap while zoomed met a view "settled" long ago and started that whole decode for the
/// photo being passed, and the photo stopped on waited behind it. Now, on a slow decoder, the decode
/// also waits for stillness since the last move to another photo (`last_motion`, stamped by
/// `step_bookkeeping` on every change of photo and by the held key and both wheels; panning and
/// zooming never stamp it, so re-cropping a photo already stopped on keeps its 70 ms). Single view and
/// Compare (`step_roi_compare`) ask the same question, each with its own last decode time.
///
/// HOW LONG ([`zoom_stillness`], the main session's rule of 11 November, final): `clamp((D - 300 ms) / 2,
/// 0, 150 ms)` for the view's most recent completed zoom decode D, and no wait before one has completed
/// this session. A wait W costs every single step after a pause W (the decode would have started at
/// once), and it only pays when it outlasts the gap between steps (wheel notches and arrow taps are
/// roughly 80-300 ms apart) AND the decode it then skips is slow: a shorter wait just starts each
/// passed photo's decode later. So up to a 300 ms decode there is no wait at all (exactly the
/// behaviour before this round), from 600 ms the full 150 ms (the full-detail decode's wait,
/// `SETTLE_MS`), a ramp between with no cliff; a single step costs at most 150 ms and a quarter of D.
/// The 16 ms tick needs no correction here: below 300 ms the wait is zero, and above it the tick
/// rounds a wait up by less than one tick, inside the quarter-of-D bound (the simulation's asserts).
///
/// A 1:1 click with a fixed rectangle on the stopped photo can dispatch on the first tick
/// under [`zoom_dispatch`]. Wheel and pan continue through this ordinary view-settle gate.
///
/// FALSIFIER (L28): drop the `last_motion` term and the slow quick-run rows of
/// `a_zoom_decode_starts_only_for_the_photo_stopped_on` decode the photo passed; wait on a fast decoder
/// (a fixed 150 ms, or half of D) and its at-most-300-ms rows stop equalling before.
pub(crate) fn zoom_decode_due(now: Instant, view_settled_at: Instant, last_motion: Instant, last_decode_ms: u32) -> bool {
    now.duration_since(view_settled_at) >= Duration::from_millis(ROI_SETTLE_MS)
        && now.duration_since(last_motion) >= zoom_stillness(last_decode_ms)
}

/// Even a fixed click must meet the photo-change deadline. Record its timestamp only when
/// dispatch actually beats the ordinary view deadline.
fn zoom_dispatch(now: Instant, view: Instant, moved: Instant, previous_ms: u32, click: Option<Instant>) -> (bool, Option<Instant>) {
    if zoom_decode_due(now, view, moved, previous_ms) { return (true, None); }
    let skipped = click.filter(|_| now.saturating_duration_since(moved) >= zoom_stillness(previous_ms));
    (skipped.is_some(), skipped)
}

/// The stillness a zoom decode waits for after a move to another photo: `clamp((D - 300 ms) / 2, 0,
/// 150 ms)` for the view's most recent completed zoom decode D; none while no zoom decode has completed
/// this session (`0`): the first decode starts at once, as it always did, and tells us D.
pub(crate) fn zoom_stillness(last_decode_ms: u32) -> Duration {
    Duration::from_millis((u64::from(last_decode_ms).saturating_sub(300) / 2).min(SETTLE_MS))
}


/// 6c) adaptive hi-res (zoomed region) for the SINGLE view, with a neighbour-tile cache. When zoomed
/// past the screen-sized base, the overlay shows a full-res TILE of the visible area: each frame pick the
/// best CACHED tile covering the viewport; on settle, if none covers it, request the tile + 8 neighbours.
pub(crate) fn step_roi_single(
    app: &MainWindow,
    c: usize,
    len: usize,
    now: Instant,
    gen_now: u64,
    scrubbing: &RefCell<bool>,
    compare: &Cell<bool>,
    last_view: &Cell<(f32, f32, f32)>,
    roi_settle: &RefCell<Instant>,
    last_motion: &RefCell<Instant>, // fix round 2 (CS-77): the photo-change stillness clock
    last_decode_ms: u32, // …and this view's most recent completed zoom decode, ms (0 = none yet)
    // The selected source dimensions, tile cache, overlay and per-photo failure latch.
    roi: &RoiZoom,
    dims_requested: &RefCell<HashSet<usize>>,
    dims_req_tx: &Sender<(usize, u64)>,
    roi_busy: &AtomicBool,
    roi_req_tx: &Sender<RoiReq>,
    detail_cap: &Cell<u32>,
    roi_max: &Cell<u32>,
    detail_budget: u64,
    roi_ss: &Cell<f32>,
    raw_mode: bool,
    // v0.8.187 (W6 iii): the GIF lane's animated record — the overlay gates OFF over one. See the
    // scan helper's own note for why frame 0 over frame N is the defect being closed.
    animated: &RefCell<AnimatedGifs>,
    rot: &RotState,
    shots: &[Shot],
) {
    // C11 flatten: the scan computes `keep` (are we in zoom territory?) via early-return gates; the
    // overlay-hide below runs on EVERY `false`, exactly as the old nested-if fall-through did (keep
    // stayed false whenever any gate was skipped). Zero logic change — pure re-nesting + extraction.
    // v0.8.31 (§64): the scan-helper keeps its individual &-params (a mixed consumer, FastTier/DetailTier
    // parity); pass `&roi.<field>` (the (gen,idx) latch `&roi.failed` Deref-coerces &Arc<Mutex> → &Mutex).
    let keep = roi_single_scan(
        app, c, len, now, gen_now, scrubbing, compare, last_view, roi_settle, last_motion, last_decode_ms, roi,
        dims_requested, dims_req_tx, &roi.tiles, &roi.region, roi_busy, &roi.failed, roi_req_tx, detail_cap,
        roi_max, detail_budget, roi_ss, raw_mode, animated, rot, shots,
    );
    if !keep && app.get_region_active() {
        // zoomed back out / ROI off / scrubbing → hide the overlay (tiles stay cached
        // until the shot changes, so re-zooming is instant).
        app.set_region_active(false);
        roi.region.borrow_mut().take();
    }
}

/// ROI scan body (C11 flatten of step_roi_single): returns whether we're in zoom territory (→ the
/// caller keeps the overlay shown). Each `return false` is one level of the old nested `if` chain,
/// inverted in place with NO reordering of the side effects (roi_settle bump, dims request, img-aspect
/// anchor) that preceded each gate; `true` is returned only after every gate passes (was `keep = true`).
#[expect(clippy::neg_cmp_op_on_partial_ord, reason = "the negated comparison is also true for NaN; the plain one would not be")]
#[expect(clippy::nonminimal_bool, reason = "the condition is written as the rule reads; the minimised form would regroup or reorder what is evaluated")]
fn roi_single_scan(
    app: &MainWindow,
    c: usize,
    len: usize,
    now: Instant,
    gen_now: u64,
    scrubbing: &RefCell<bool>,
    compare: &Cell<bool>,
    last_view: &Cell<(f32, f32, f32)>,
    roi_settle: &RefCell<Instant>,
    last_motion: &RefCell<Instant>, // fix round 2 (CS-77)
    last_decode_ms: u32,
    roi: &RoiZoom,
    dims_requested: &RefCell<HashSet<usize>>,
    dims_req_tx: &Sender<(usize, u64)>,
    roi_tiles: &RefCell<Vec<RoiTile>>,
    roi_region: &RefCell<Option<RegionState>>,
    roi_busy: &AtomicBool,
    roi_failed: &Mutex<HashSet<(u64, usize)>>, // F9: the ROI-tier failure latch
    roi_req_tx: &Sender<RoiReq>,
    detail_cap: &Cell<u32>,
    roi_max: &Cell<u32>,
    detail_budget: u64,
    roi_ss: &Cell<f32>,
    raw_mode: bool,
    animated: &RefCell<AnimatedGifs>, // v0.8.187 (W6 iii)
    // v0.8.0: the live display turns for `c` — the aspect anchor swaps for odd turns, tile
    // select/coverage only trust matching-turns tiles, and the request carries the turns so the
    // worker can inverse-rotate the display rects into source space.
    rot: &RotState,
    shots: &[Shot],
) -> bool {
    // Compare checks each half separately.
    if !(app.get_roi_hi_res() && len > 0 && !*scrubbing.borrow() && !compare.get()) {
        return false;
    }
    // ── v0.8.187 (W6 iii): NOT OVER AN ANIMATED GIF ──────────────────────────────────────────────
    // The ROI worker crops from `decode_gif_first_frame_rgb` — FRAME 0, always — while the stage is
    // showing whatever frame the player has reached. Zooming past `detail_cap` (reachable on a box
    // whose cap is small, e.g. a screen-size cap after the VRAM ladder degrades) therefore painted
    // a sharp overlay of the FIRST frame on top of a stage holding frame N: two different pictures
    // of the same photograph, one over the other. Frame-aware ROI tiles are the real answer and are
    // not this round's; refusing the overlay is honest and leaves the (soft, but CORRECT) base
    // texture on screen, which is what a zoomed animated GIF shows on every other box already.
    if animated.borrow().is(gen_now, c) {
        return false;
    }
    let zoom = app.get_zoom();
    let view = (zoom, app.get_pan_x(), app.get_pan_y());
    let lv = last_view.get();
    if (view.0 - lv.0).abs() > 0.001 || (view.1 - lv.1).abs() > 0.5 || (view.2 - lv.2).abs() > 0.5 {
        last_view.set(view);
        *roi_settle.borrow_mut() = now;
    }
    let sf = app.window().scale_factor();
    let mut img_w = app.get_img_w();
    let mut img_h = app.get_img_h();
    // #16) gate on the displayed LONG side, not width — the base texture is decoded to detail_cap on
    // the source's long side, so a zoomed PORTRAIT (long side = height) needs a tile once its HEIGHT
    // exceeds the cap; width-only left portraits stuck on the blurry base (landscape long side = width,
    // so this is unchanged there).
    if !(img_w.max(img_h) * sf > detail_cap.get() as f32) {
        return false;
    }
    // The header worker and detail decoder report their own sources off-thread.
    // Keep the base picture while waiting for the selected source's measurement.
    let src = roi.tile_dimensions(c, shots.get(c), raw_mode);
    if src.is_none() && dims_requested.borrow_mut().insert(c) {
        let _ = dims_req_tx.send((c, gen_now));
    }
    let Some((sw0, sh0)) = src else {
        return false;
    };
    if crate::zoom_trace::active() { crate::zoom_trace::dimensions(c, now); }
    let full_src_long = sw0.max(sh0);
    if !(full_src_long > detail_cap.get()) {
        return false;
    }
    // Registered zoom tiles and the base texture share the photo rectangle. A header
    // arriving after navigation must never move that rectangle (including during a sharp hold).
    // A fit-stage tile still uses the source shape and the existing top-left compensation.
    let eff = rot.effective(c);
    let (dw0, dh0) = if eff & 1 == 1 { (sh0, sw0) } else { (sw0, sh0) };
    let src_aspect = dw0 as f32 / dh0.max(1) as f32;
    if app.get_at_fit() && (app.get_img_aspect() - src_aspect).abs() > 1e-4 {
        let (ow, oh) = (img_w, img_h); // displayed dims under the OLD aspect (read above)
        app.set_img_aspect(src_aspect);
        let (nw, nh) = (app.get_img_w(), app.get_img_h()); // pull-lazy: NEW-aspect dims
        let (mut px, mut py) =
            crate::support::reanchor_pan(app.get_pan_x(), app.get_pan_y(), ow, oh, nw, nh);
        crate::support::clamp_pan(&mut px, &mut py, nw, nh, app.get_stage_w(), app.get_stage_h());
        app.set_pan_x(px);
        app.set_pan_y(py);
        last_view.set((zoom, px, py));
        img_w = nw;
        img_h = nh;
    }
    // A3b: the part of the photo that is DRAWN, which with the stage under the bars is the window's part (under the
    // title bar, the filmstrip's band and the grid dock too), so that part is sharp when the soft edge shows it.
    let Some((nu0, nv0, nu1, nv1)) =
        visible_fraction(app.get_img_x(), app.get_img_y(), img_w, img_h, stage_draw_area(app))
    else {
        return false;
    };
    roi.retain_display_tiles(app, raw_mode, shots);
    let has_raw = shots.get(c).is_some_and(|s| s.has_raw);
    // in ROI territory — keep showing a tile (the caller keeps the overlay shown on `true`)
    roi_single_select(app, c, eff, roi_tiles, roi_region, nu0, nu1, nv0, nv1);
    // A3c (ruling 3): with the soft edge on, the cap and the budget grow with the drawn part against the viewed part.
    let (grow_long, grow_area) = if app.get_stage_under() {
        let viewed = visible_fraction(app.get_img_x(), app.get_img_y(), img_w, img_h, (0.0, 0.0, app.get_stage_w(), app.get_stage_h()));
        under_growth((nu0, nv0, nu1, nv1), viewed, img_w, img_h)
    } else {
        (1.0, 1.0)
    };
    ROI_BUDGET_GROWTH.with(|g| g.set(grow_area));
    roi_single_request(
        app, has_raw, roi_max.get(), c, eff, now, gen_now, roi, roi.click_for_view(app, gen_now, [c, c], rot, *last_motion.borrow()),
        roi_tiles, roi_settle, last_motion, last_decode_ms, roi_busy, roi_failed, roi_req_tx,
        roi_cap(roi_max.get(), grow_long), roi_budget(detail_budget, grow_area), roi_ss, raw_mode, nu0, nu1, nv0, nv1, img_w, img_h, sf, (sw0, sh0),
    );
    true
}

/// Select the best cached tile for the current viewport and show it as the region overlay.
fn roi_single_select(
    app: &MainWindow,
    c: usize,
    eff: u8, // v0.8.0: only tiles baked at the live turns are trustworthy (rects + pixels agree)
    roi_tiles: &RefCell<Vec<RoiTile>>,
    roi_region: &RefCell<Option<RegionState>>,
    nu0: f32,
    nu1: f32,
    nv0: f32,
    nv1: f32,
) {
    let chosen = {
        let tiles = roi_tiles.borrow();
        best_single_tile(&tiles, crate::identity::live_id(c), eff, (nu0, nv0, nu1, nv1))
            .map(|t| (t.u0, t.v0, t.u1, t.v1, t.src_long, t.img.clone()))
    };
    if let Some((tu0, tv0, tu1, tv1, tsl, img)) = chosen {
        let same = matches!(&*roi_region.borrow(), Some(rg)
            if rg.id == c && (rg.u0 - tu0).abs() < 1e-4 && (rg.v0 - tv0).abs() < 1e-4
            && (rg.u1 - tu1).abs() < 1e-4 && (rg.v1 - tv1).abs() < 1e-4 && rg.src_long == tsl);
        if !same || app.get_region_photo() != img || !app.get_region_active() {
            app.set_region_photo(img);
            app.set_region_u0(tu0);
            app.set_region_v0(tv0);
            app.set_region_u1(tu1);
            app.set_region_v1(tv1);
            app.set_region_active(true);
            *roi_region.borrow_mut() = Some(RegionState {
                id: c, u0: tu0, v0: tv0, u1: tu1, v1: tv1, src_long: tsl,
            });
        }
    } else if app.get_region_active() {
        app.set_region_active(false);
        roi_region.borrow_mut().take();
    }
}

/// A fixed fraction of a large photo can be hundreds of screen pixels at 1600%.
/// Inside the photo the extra 20% on each side of the crop already absorbs small
/// pans. At the photo boundary the cropper truncates origin and extent separately
/// and can stop one source pixel short. Asking for that crop again cannot help.
pub(crate) fn single_tile_covers(t: &RoiTile, (u0, v0, u1, v1): DrawArea) -> bool {
    let (w, h) = t.format.source_dims;
    let (w, h) = if t.turns & 1 == 0 { (w, h) } else { (h, w) };
    let dx = (1.0 / w as f32).min(ROI_EPS);
    let dy = (1.0 / h as f32).min(ROI_EPS);
    t.u0 <= u0.max(dx) + f32::EPSILON && t.u1 >= u1.min(1.0 - dx) - f32::EPSILON
        && t.v0 <= v0.max(dy) + f32::EPSILON && t.v1 >= v1.min(1.0 - dy) - f32::EPSILON
}

/// Prefer the sharpest tile covering the view, then the sharpest one at its centre so part of the
/// photo stays sharp when crossing a tile boundary. Eviction makes the same choice before the overlay updates.
pub(crate) fn best_single_tile(
    tiles: &[RoiTile],
    shot: Option<crate::identity::ShotId>,
    turns: u8,
    (u0, v0, u1, v1): DrawArea,
) -> Option<&RoiTile> {
    let cx = (u0 + u1) * 0.5;
    let cy = (v0 + v1) * 0.5;
    let covers = |t: &RoiTile| {
        Some(t.id) == shot && t.turns == turns && single_tile_covers(t, (u0, v0, u1, v1))
    };
    let center_in = |t: &RoiTile| {
        Some(t.id) == shot && t.turns == turns && t.u0 <= cx && t.u1 >= cx && t.v0 <= cy && t.v1 >= cy
    };
    tiles.iter().filter(|t| covers(t)).max_by(|a, b| a.src_long.cmp(&b.src_long).then_with(|| a.format.sampling.total_cmp(&b.format.sampling)))
        .or_else(|| tiles.iter().filter(|t| center_in(t)).max_by(|a, b| a.src_long.cmp(&b.src_long).then_with(|| a.format.sampling.total_cmp(&b.format.sampling))))
}

/// Request the viewport tile and up to eight neighbours when no full-res tile already covers it.
fn roi_single_request(
    app: &MainWindow,
    has_raw: bool,
    base_max: u32,
    c: usize,
    eff: u8, // v0.8.0: the display turns this request is made under (rides into RoiReq)
    now: Instant,
    gen_now: u64,
    roi: &RoiZoom,
    fixed_click: Option<Instant>,
    roi_tiles: &RefCell<Vec<RoiTile>>,
    roi_settle: &RefCell<Instant>,
    last_motion: &RefCell<Instant>, // fix round 2 (CS-77)
    last_decode_ms: u32,
    roi_busy: &AtomicBool,
    roi_failed: &Mutex<HashSet<(u64, usize)>>, // F9: skip a shot whose full decode already failed
    roi_req_tx: &Sender<RoiReq>,
    roi_max: u32,     // A3c (ruling 3): the tier's cap, grown while the soft edge is on (`roi_cap`)
    tile_budget: u64, // graphics tier and drawn area (`roi_budget`)
    roi_ss: &Cell<f32>,
    raw_mode: bool,
    nu0: f32,
    nu1: f32,
    nv0: f32,
    nv1: f32,
    img_w: f32,
    img_h: f32,
    sf: f32,
    dims: (u32, u32),
) {
    // The photo at place `c`, by its id: a tile is its photo's.
    let here = crate::identity::live_id(c);
    let (cu, cv) = ((nu0 + nu1) * 0.5, (nv0 + nv1) * 0.5);
    let (vw, vh) = (nu1 - nu0, nv1 - nv0);
    let (hw, hh) = (vw * 0.5 * ROI_MARGIN, vh * 0.5 * ROI_MARGIN);
    let region_long = (2.0 * hw * img_w).max(2.0 * hh * img_h) * sf;
    let out_long = roi_out_long(region_long, roi_ss.get(), roi_max);
    let mk = |cx: f32, cy: f32| (
        (cx - hw).clamp(0.0, 1.0), (cy - hh).clamp(0.0, 1.0),
        (cx + hw).clamp(0.0, 1.0), (cy + hh).clamp(0.0, 1.0), out_long);
    let (u0, v0, u1, v1, _) = mk(cu, cv);
    let covers = |t: &RoiTile, view, crop| {
        Some(t.id) == here && t.turns == eff && single_tile_covers(t, view)
            && enough_detail(t, crop, out_long, dims.0.max(dims.1))
    };
    let has_full_cover = roi_tiles.borrow().iter().any(|t| covers(t, (nu0, nv0, nu1, nv1), (u0, v0, u1, v1)));
    let view_at = *roi_settle.borrow();
    let moved = *last_motion.borrow();
    let (settled, skipped) = zoom_dispatch(now, view_at, moved, last_decode_ms, fixed_click);
    // F9 (§5 defect #2 / #83): a shot whose full decode already failed this folder stops being
    // requested — no whole-file re-read + re-fail every settle tick. Mirrors the fast/thumb/detail
    // dispatch-side failed-set checks; cleared on folder swap.
    let failed = roi_failed.lock().unwrap_or_else(|e| e.into_inner()).contains(&(gen_now, c));
    if has_full_cover { roi.clear_click(); }
    if !has_full_cover && !failed { roi.sources.want_regions(&[c], gen_now, raw_mode); }
    if !has_full_cover && settled && !roi_busy.load(Ordering::Relaxed) && !failed {
        let mut rects = vec![mk(cu, cv)]; // visible tile first
        // 8 neighbours (incl. diagonals) so a drag in any direction lands on a
        // pre-loaded tile; all cropped in parallel from the cached RGB.
        for (dx, dy) in [
            (-vw, 0.0), (vw, 0.0), (0.0, -vh), (0.0, vh),
            (-vw, -vh), (vw, -vh), (-vw, vh), (vw, vh),
        ] {
            let (ncx, ncy) = (cu + dx, cv + dy);
            if ncx > -0.05 && ncx < 1.05 && ncy > -0.05 && ncy < 1.05 {
                rects.push(mk(ncx, ncy));
            }
        }
        // drop rects already covered by a full-res tile (at the live turns — a stale-turns tile
        // doesn't count as coverage)
        {
            let tiles = roi_tiles.borrow();
            rects.retain(|&(u0, v0, u1, v1, _)| {
                let crop = (u0, v0, u1, v1);
                !tiles.iter().any(|t| covers(t, crop, crop))
            });
        }
        // Limit the batch to 90% of the budget, with room for rounding. A reduced allowance
        // can be too small for the visible rect alone, so keep that first rect regardless.
        let mut cum: u64 = 0;
        let mut first = true;
        rects.retain(|&(u0, v0, u1, v1, ol)| {
            let rw = ((u1 - u0) * img_w).max(1.0);
            let rh = ((v1 - v0) * img_h).max(1.0);
            let short_frac = (rw.min(rh) / rw.max(rh)).min(1.0);
            cum += (ol as u64) * ((ol as f32 * short_frac) as u64 + 1) * 4;
            (tile_budget < ROI_TILE_BYTES && std::mem::take(&mut first)) || cum <= tile_budget * 9 / 10
        });
        if !rects.is_empty() {
            let crop = Crop::requested(roi, app, c, gen_now, raw_mode, has_raw, dims, eff, None,
                (base_max, roi_ss.get()));
            if !crop.eligible(&roi.sources, &rects) { return; }
            roi.clear_click();
            roi_busy.store(true, Ordering::Relaxed);
            // v0.8.0: rects are DISPLAY-space; the worker inverse-rotates per id (turns parallel
            // to ids) into source space, crops the unrotated source, and answers display-space.
            // v0.8.183 (W5): `roi_busy` is cleared only by the worker, and the tick's posture
            // enumeration reads it as `"roi-worker"` — so an unchecked send pins the tick at FULL
            // for the session. Same rollback shape as the detail and thumb lanes.
            send_or_rollback(
                roi_req_tx,
                RoiReq {
                    timing: crate::zoom_trace::request(view_at, moved, last_decode_ms, skipped),
                    crops: vec![crop],
                    rects, compare: false,
                },
                ReqLane::Roi,
                || roi_busy.store(false, Ordering::Relaxed),
            );
        }
    }
}

/// 6d) compare ROI: hi-res region tiles for BOTH halves. Each half fits in its OWN aspect (shared zoom
/// FACTOR, fraction-linked pan), so the visible rect is computed PER HALF. SELECTION + overlay are
/// per-half; the decode REQUEST sends ONE union rect to ids=[a,b] (visible-only, ≤2 tiles → leak-safe).
pub(crate) fn step_roi_compare(
    app: &MainWindow,
    len: usize,
    now: Instant,
    gen_now: u64,
    scrubbing: &RefCell<bool>,
    compare: &Cell<bool>,
    last_view: &Cell<(f32, f32, f32)>,
    roi_settle: &RefCell<Instant>,
    last_motion: &RefCell<Instant>, // fix round 2 (CS-77): the same stillness as the single view
    last_decode_ms: u32, // …from Compare's own most recent completed zoom decode (0 = none yet)
    cmp_a_idx: &Cell<usize>,
    cmp_b_idx: &Cell<usize>,
    roi: &RoiZoom,
    dims_requested: &RefCell<HashSet<usize>>,
    dims_req_tx: &Sender<(usize, u64)>,
    roi_busy: &AtomicBool,
    roi_req_tx: &Sender<RoiReq>,
    detail_cap: &Cell<u32>,
    roi_max: &Cell<u32>,
    roi_ss: &Cell<f32>,
    raw_mode: bool,
    rot: &RotState,
    shots: &[Shot],
) {
    let roi_tiles = &roi.tiles;
    let mut showed_a = false;
    let mut showed_b = false;
    if app.get_roi_hi_res() && len > 0 && !*scrubbing.borrow() && compare.get() {
        roi.retain_display_tiles(app, raw_mode, shots);
        let zoom = app.get_zoom();
        // #7 focused-half pan: the shared pan is a FRACTION (−1..1); each half applies it to its OWN
        // max pan (below), so whichever half is focused can pan to its edges. Settle-detect on the
        // fraction with a fraction-scale threshold (was a 0.5-px threshold on the old pixel pan).
        let fx = app.get_cmp_pan_fx();
        let fy = app.get_cmp_pan_fy();
        let view = (zoom, fx, fy);
        let lv = last_view.get();
        if (view.0 - lv.0).abs() > 0.001 || (view.1 - lv.1).abs() > 0.002 || (view.2 - lv.2).abs() > 0.002 {
            last_view.set(view);
            *roi_settle.borrow_mut() = now;
        }
        let sf = app.window().scale_factor();
        let cap = detail_cap.get();
        let hw = ((app.get_stage_w() - 2.0) / 2.0).max(1.0);
        let hh = app.get_stage_h().max(1.0);
        // per-half displayed geometry (mirrors the cmp Slint block): fit by the half's aspect × zoom
        let geom = |asp: f32| -> (f32, f32, f32, f32) { // → (iw, ih, max-pan-x, max-pan-y)
            if asp <= 0.0 {
                return (0.0, 0.0, 0.0, 0.0);
            }
            let wb = (hw / hh) < asp;
            let bw = if wb { hw } else { hh * asp };
            let bh = if wb { hw / asp } else { hh };
            let (iw, ih) = (bw * zoom, bh * zoom);
            (iw, ih, ((iw - hw) / 2.0).max(0.0), ((ih - hh) / 2.0).max(0.0))
        };
        let (iwa, iha, mpxa, mpya) = geom(app.get_cmp_display_aspect_a());
        let (iwb, ihb, mpxb, mpyb) = geom(app.get_cmp_display_aspect_b());
        // each half applies the shared pan FRACTION to its own max pan (matches the Slint cmp.pa*/pb*).
        let (pax, pay) = (fx * mpxa, fy * mpya);
        let (pbx, pby) = (fx * mpxb, fy * mpyb);
        // the visible normalised rect of a half (the part of the source shown in the half-box)
        // A3b: the part DRAWN, which with the stage under the bars carries on past the half's box under the title bar
        // and the filmstrip's band, and for A left under the grid dock (`cmpa-under`, `cmpb-under` in the window).
        let (a_area, b_area) = compare_draw_areas(app, hw, hh);
        let visrect = |iw: f32, ih: f32, px: f32, py: f32, area: DrawArea| -> Option<(f32, f32, f32, f32)> {
            if iw <= 0.0 || ih <= 0.0 {
                return None;
            }
            visible_fraction((hw - iw) / 2.0 + px, (hh - ih) / 2.0 + py, iw, ih, area)
        };
        let a = cmp_a_idx.get().min(len - 1);
        let b = cmp_b_idx.get().min(len - 1);
        // One half can be a RAW-only preview while the other is a finished image.
        // Missing dimensions never delay a measured half or trigger a read on the tick.
        let dimensions = |id: usize| {
            if let Some(dims) = roi.tile_dimensions(id, shots.get(id), raw_mode) {
                if crate::zoom_trace::active() { crate::zoom_trace::dimensions(id, now); }
                return Some(dims);
            }
            if dims_requested.borrow_mut().insert(id) {
                let _ = dims_req_tx.send((id, gen_now));
            }
            None
        };
        // v0.8.0: each half's live display turns — tile trust + the request are per half.
        let (effa, effb) = (rot.effective(a), rot.effective(b));
        // best CACHED tile for `id` covering rect `r` (else the highest-res under r's centre)
        let pick = |id: usize, eff: u8, r: (f32, f32, f32, f32)| -> Option<(f32, f32, f32, f32, slint::Image)> {
            let (ru0, rv0, ru1, rv1) = r;
            let (cx, cy) = ((ru0 + ru1) * 0.5, (rv0 + rv1) * 0.5);
            let shot = crate::identity::live_id(id); // the photo at place `id`: a tile is its photo's
            let tiles = roi_tiles.borrow();
            tiles
                .iter()
                .filter(|t| {
                    Some(t.id) == shot
                        && t.turns == eff
                        && t.u0 <= ru0 + ROI_EPS && t.u1 >= ru1 - ROI_EPS
                        && t.v0 <= rv0 + ROI_EPS && t.v1 >= rv1 - ROI_EPS
                })
                .max_by(|a, b| a.src_long.cmp(&b.src_long).then_with(|| a.format.sampling.total_cmp(&b.format.sampling)))
                .or_else(|| {
                    tiles
                        .iter()
                        .filter(|t| {
                            Some(t.id) == shot && t.turns == eff
                                && t.u0 <= cx && t.u1 >= cx && t.v0 <= cy && t.v1 >= cy
                        })
                        .max_by(|a, b| a.src_long.cmp(&b.src_long).then_with(|| a.format.sampling.total_cmp(&b.format.sampling)))
                })
                .map(|t| (t.u0, t.v0, t.u1, t.v1, t.img.clone()))
        };
        let covered = |id, eff, long, viewport: DrawArea, (rect, out, _): (DrawArea, u32, f32)| {
            let (ru0, rv0, ru1, rv1) = viewport;
            let shot = crate::identity::live_id(id);
            let tiles = roi_tiles.borrow();
            tiles.iter().any(|t| {
                Some(t.id) == shot
                    && t.turns == eff
                    && enough_detail(t, rect, out, long)
                    && t.u0 <= ru0 + ROI_EPS && t.u1 >= ru1 - ROI_EPS
                    && t.v0 <= rv0 + ROI_EPS && t.v1 >= rv1 - ROI_EPS
            })
        };
        let [a_dims, b_dims] = [a, b].map(dimensions);
        let [a_long, b_long] = [a_dims, b_dims].map(|dims| dims.map_or(0, |(w, h)| w.max(h)));
        // a half needs a tile only when it's magnified past the base cap AND its source exceeds it —
        // gate on the displayed LONG side (max of w,h) so zoomed PORTRAIT halves aren't stuck blurry (#16).
        let recta = if iwa.max(iha) * sf > cap as f32 && a_long > cap { visrect(iwa, iha, pax, pay, a_area) } else { None };
        let rectb = if iwb.max(ihb) * sf > cap as f32 && b_long > cap { visrect(iwb, ihb, pbx, pby, b_area) } else { None };
        if let Some(r) = recta {
            if let Some((u0, v0, u1, v1, img)) = pick(a, effa, r) {
                app.set_region_photo_a(img);
                app.set_region_a_u0(u0);
                app.set_region_a_v0(v0);
                app.set_region_a_u1(u1);
                app.set_region_a_v1(v1);
                app.set_region_a_active(true);
                showed_a = true;
            }
        }
        if let Some(r) = rectb {
            if let Some((u0, v0, u1, v1, img)) = pick(b, effb, r) {
                app.set_region_photo_b(img);
                app.set_region_b_u0(u0);
                app.set_region_b_v0(v0);
                app.set_region_b_u1(u1);
                app.set_region_b_v1(v1);
                app.set_region_b_active(true);
                showed_b = true;
            }
        }
        // REQUEST (on settle): for each half lacking a full-res tile over ITS rect, take that rect;
        // send ONE union rect (covering both) to ids=[a,b]. Each source decodes once; each half then
        // has a covering tile. Check both coverage and sampling before requesting a sharper crop.
        let target = |a_needs: bool, b_needs: bool| {
            let need = [recta.filter(|_| a_needs), rectb.filter(|_| b_needs)];
            // union of the needed rects, expanded by ROI_MARGIN around its centre
            let u0 = need.iter().flatten().map(|r| r.0).fold(1.0f32, f32::min);
            let v0 = need.iter().flatten().map(|r| r.1).fold(1.0f32, f32::min);
            let u1 = need.iter().flatten().map(|r| r.2).fold(0.0f32, f32::max);
            let v1 = need.iter().flatten().map(|r| r.3).fold(0.0f32, f32::max);
            let (cx, cy) = ((u0 + u1) * 0.5, (v0 + v1) * 0.5);
            let hwr = (u1 - u0) * 0.5 * ROI_MARGIN;
            let hhr = (v1 - v0) * 0.5 * ROI_MARGIN;
            let ru = (
                (cx - hwr).clamp(0.0, 1.0),
                (cy - hhr).clamp(0.0, 1.0),
                (cx + hwr).clamp(0.0, 1.0),
                (cy + hhr).clamp(0.0, 1.0),
            );
            // size the union tile so it resolves fully in whichever NEEDING half displays it largest
            // (so both halves stay sharp); super-sample on high VRAM; cap at the tier's roi_max.
            let (span_u, span_v) = (ru.2 - ru.0, ru.3 - ru.1);
            let mut region_long = 0.0f32;
            if a_needs {
                region_long = region_long.max((span_u * iwa).max(span_v * iha) * sf);
            }
            if b_needs {
                region_long = region_long.max((span_u * iwb).max(span_v * ihb) * sf);
            }
            // A3c (ruling 3): the cap grows with each needing half's drawn part against its viewed part.
            let mut grow = (1.0f32, 1.0f32);
            if app.get_stage_under() {
                let mut half = |needs: bool, r: Option<(f32, f32, f32, f32)>, iw: f32, ih: f32, px: f32, py: f32| {
                    if let (true, Some(r)) = (needs, r) {
                        let g = under_growth(r, visrect(iw, ih, px, py, (0.0, 0.0, hw, hh)), iw, ih);
                        grow = (grow.0.max(g.0), grow.1.max(g.1));
                    }
                };
                half(a_needs, recta, iwa, iha, pax, pay);
                half(b_needs, rectb, iwb, ihb, pbx, pby);
            }
            let out_long = roi_out_long(region_long, roi_ss.get(), roi_cap(roi_max.get(), grow.0));
            (ru, out_long, grow.1)
        };
        let mut a_needs = recta.is_some_and(|r| !covered(a, effa, a_long, r, target(true, false)));
        let mut b_needs = rectb.is_some_and(|r| !covered(b, effb, b_long, r, target(false, true)));
        if let (true, true, Some(ra), Some(rb)) = (a_needs, b_needs, recta, rectb) {
            // A Compare request cuts the union at one size. A completed union
            // already delivers all the samples that repeating that request would.
            let union = target(true, true);
            if covered(a, effa, a_long, ra, union) && covered(b, effb, b_long, rb, union) {
                (a_needs, b_needs) = (false, false);
            }
        }
        // Fix round 2 (`CS-77`): wheel-browsing a zoomed Compare moves a half to another photo; the
        // whole-source decode waits until that half has stopped, as in the single view.
        let view_at = *roi_settle.borrow();
        let moved = *last_motion.borrow();
        let fixed_click = roi.click_for_view(app, gen_now, [a, b], rot, moved);
        let (settled, skipped) = zoom_dispatch(now, view_at, moved, last_decode_ms, fixed_click);
        if !a_needs && !b_needs { roi.clear_click(); }
        match (a_needs, b_needs) {
            (true, true) => roi.sources.want_regions(&[a, b], gen_now, raw_mode),
            (true, false) => roi.sources.want_regions(&[a], gen_now, raw_mode),
            (false, true) => roi.sources.want_regions(&[b], gen_now, raw_mode),
            _ => {}
        }
        if (a_needs || b_needs) && settled && !roi_busy.load(Ordering::Relaxed) {
            let request = |need_a: bool, need_b: bool, include_both: bool| {
                let (ru, out, growth) = target(need_a, need_b);
                let rects = vec![(ru.0, ru.1, ru.2, ru.3, out)];
                let mut crops = Vec::new();
                for (half, i, turns, needed, dims, visible) in [
                    (0, a, effa, need_a, a_dims, recta), (1, b, effb, need_b, b_dims, rectb)
                ] {
                    if (needed || include_both && visible.is_some()) && !(half == 1 && a == b && !crops.is_empty()) {
                        crops.push(Crop::requested(roi, app, i, gen_now, raw_mode,
                            shots.get(i).is_some_and(|s| s.has_raw), dims?, turns, Some(half),
                            (roi_max.get(), roi_ss.get())));
                    }
                }
                crops.iter().all(|c| c.eligible(&roi.sources, &rects)).then_some((crops, rects, growth))
            };
            // Keep the normal shared crop when it fits. A waiting half may still be served
            // by itself, at its own smaller size, when the union would repeat a memory failure.
            let batch = request(a_needs, b_needs, true)
                .or_else(|| a_needs.then(|| request(true, false, false)).flatten())
                .or_else(|| b_needs.then(|| request(false, true, false)).flatten());
            if let Some((crops, rects, growth)) = batch {
                ROI_BUDGET_GROWTH.with(|g| g.set(growth));
                roi.clear_click();
                roi_busy.store(true, Ordering::Relaxed);
                send_or_rollback(
                    roi_req_tx,
                    RoiReq { timing: crate::zoom_trace::request(view_at, moved, last_decode_ms, skipped), crops, rects, compare: true },
                    ReqLane::Roi,
                    || roi_busy.store(false, Ordering::Relaxed),
                );
            }
        }
    }
    // hide a half's overlay whenever it didn't show a tile this tick — never leave a stale tile up.
    if !showed_a && app.get_region_a_active() {
        app.set_region_a_active(false);
    }
    if !showed_b && app.get_region_b_active() {
        app.set_region_b_active(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Falsifier: the old fixed 420 MB exceeds the detail allowance of the simulated small tiers.
    #[test]
    fn round149_zoom_tile_allowance_follows_the_reported_graphics_tier() {
        let budget_for = |vram| {
            let tier = budgets_for_vram(vram, 3840);
            (tier, roi_budget(tier.detail, 1.0))
        };
        // 4 GB discrete; 8 GB of shared RAM on an integrated GPU counts as 2 GB.
        for reported in [4_000_000_000, 2_000_000_000] {
            let (tier, tiles) = budget_for(reported);
            assert!(tiles <= tier.detail && tiles < 420_000_000,
                "{reported} bytes: zoom tiles ({tiles}) must fit beside the tier's fast and detail stores");
            assert_eq!(roi_budget(tier.detail, 1.5), tiles, "drawing under the bars keeps the reduced allowance");
        }
        let (tier, tiles) = budget_for(16_000_000_000);
        assert_eq!(tiles, 420_000_000, "large cards keep the previous allowance");
        assert_eq!(roi_budget(tier.detail, 1.5), 630_000_000, "large cards keep the previous area growth");
    }

    /// A 1×1 placeholder frame — the same no-backend `slint::Image` construction the
    /// `rotate_invalidate_tests` (and fast.rs / detail.rs) use, so a `RoiTile` can be built under
    /// `cargo test` (no event loop).
    fn img() -> slint::Image {
        slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1))
    }

    #[test]
    fn single_tile_rounding_at_the_photo_edge_does_not_restart_the_same_crop() {
        let mut tile = RoiTile {
            format: TileFormat { source_dims: (9504, 6336), ..Default::default() }, timing: None,
            id: crate::identity::live_id(0).unwrap(), turns: 1, src_long: 9504, img: img(), bytes: 4,
            u0: 1. / 6336., v0: 0.98, u1: 0.02, v1: 9503. / 9504.,
        };
        let corner = (0., 0.99, 0.01, 1.);
        assert!(single_tile_covers(&tile, corner), "one source pixel after a quarter turn");
        tile.v1 = 9502. / 9504.;
        assert!(!single_tile_covers(&tile, corner), "two pixels are not crop rounding");
        tile.v1 = 9503. / 9504.;
        tile.u1 = 0.01 - 1. / 6336.;
        assert!(!single_tile_covers(&tile, corner), "an interior gap must always refill");
    }

    #[test]
    fn single_pan_refills_a_partial_tile_once_and_keeps_small_pans_cached() {
        let app = crate::test_rig::boot(1440., 900.);
        let shot = crate::identity::live_id(0).unwrap();
        let dims = (9504, 6336);
        for scale in [16., 1.] {
            let roi = RoiZoom::new();
            roi.src.borrow_mut().insert(0, dims);
            let (tx, rx) = std::sync::mpsc::channel();
            let still = RefCell::new(Instant::now());
            let now = *still.borrow() + Duration::from_secs(1);
            let (w, h) = (dims.0 as f32 * scale, dims.1 as f32 * scale);
            let view = |dx: f32, dy: f32| {
                visible_fraction(720. - 0.5 * w - dx, 450. - 0.5 * h - dy, w, h, (0., 0., 1440., 900.)).unwrap()
            };
            let request = |(u0, v0, u1, v1): DrawArea| {
                roi_single_request(&app, false, 4096, 0, 0, now, 1, &roi, None, &roi.tiles, &still, &still,
                    0, &AtomicBool::new(false), &roi.failed, &tx, 4096, 420_000_000, &Cell::new(1.), false,
                    u0, u1, v0, v1, w, h, 1., dims);
                rx.try_recv().ok()
            };
            let tile = |(u0, v0, u1, v1, _)| RoiTile {
                format: TileFormat { source_dims: dims, ..Default::default() }, timing: None,
                id: shot, u0, v0, u1, v1, src_long: dims.0, img: img(), bytes: 4, turns: 0,
            };
            let initial = request(view(0., 0.)).unwrap();
            roi.tiles.borrow_mut().extend(initial.rects.into_iter().map(tile));
            assert!(request(view(180., -120.)).is_none(), "inside the 20% margin");
            assert!(request(view(1440., 0.)).is_none(), "a preloaded neighbour covers the view");
            // At 1600% the old 0.004 tolerance hid both the 216 px gap in the view
            // and the 504 px shift of the requested crop. Neither may suppress a refill.
            let panned = view(504., 0.);
            let refill = request(panned).expect("pan beyond the margin");
            assert!((1..=9).contains(&refill.rects.len()));
            // A late partial tile with equal sampling must not beat the complete tile.
            roi.tiles.borrow_mut().insert(0, tile(refill.rects[0]));
            let tiles = roi.tiles.borrow();
            let picked = best_single_tile(&tiles, Some(shot), 0, panned).unwrap();
            assert!(picked.u0 <= panned.0 && picked.u1 >= panned.2);
            assert!(request(panned).is_none());
            assert!(request(view(520., -50.)).is_none());
        }
    }

    /// Populate EVERY owned store to a known non-empty state (used by both clearing tests).
    fn populate(r: &RoiZoom) {
        r.tiles.borrow_mut().push(RoiTile { format: Default::default(), timing: None,
            id: crate::identity::live_id(7).expect("a photo at place 7"),
            u0: 0.0,
            v0: 0.0,
            u1: 1.0,
            v1: 1.0,
            src_long: 8192,
            img: img(),
            bytes: 4,
            turns: 0,
        });
        *r.region.borrow_mut() =
            Some(RegionState { id: 7, u0: 0.0, v0: 0.0, u1: 1.0, v1: 1.0, src_long: 8192 });
        r.failed.lock().unwrap().insert((3, 7));
        r.src.borrow_mut().insert(7, (8192, 5464));
        r.camera_src.borrow_mut().insert(8, (1600, 1067));
        r.raw_src.borrow_mut().insert(8, (6024, 4024));
    }

    /// The direct swap-clear test (the round-1 review's "cheap first target", ROI edition): populate every
    /// owned store, call `on_folder_swap`, assert each is empty — INCLUDING the overlay,
    /// failure latch and source sizes that `clear_developed` alone leaves alone. Before this round the only
    /// proof that a folder swap clears the ROI tier was a live boot; now it is a unit test that can't rot.
    #[test]
    fn roi_zoom_swap_clears_everything() {
        let r = RoiZoom::new();
        populate(&r);

        r.on_folder_swap();

        assert!(r.tiles.borrow().is_empty(), "ROI zoom tiles cleared on swap");
        assert!(r.region.borrow().is_none(), "ROI overlay descriptor cleared on swap");
        assert!(r.failed.lock().unwrap().is_empty(), "(gen,idx) ROI failure latch cleared on swap");
        assert!(r.src.borrow().is_empty(), "ROI source-dim memo cleared on swap");
        assert!(r.camera_src.borrow().is_empty(), "the old folder's camera dimensions cannot survive");
        // Lane Z: an index from the old folder must not size a RAW-only shot of the new one.
        assert!(r.raw_src.borrow().is_empty(), "RAW developed-size memo cleared on swap");
    }

    /// The TWO-PATH distinction, pinned: `clear_developed` (the gamut/ICC + develop-config path) drops
    /// the live and pending tiles and must LEAVE `region`, `failed`, and `src` untouched. This is
    /// the load-bearing invariant — `drop_developed_caches` calls `clear_developed`, so if a future edit
    /// folded `failed`/`src` into it, every gamut/ICC switch would wrongly drop the ROI failure latch and
    /// the source-dim memo (folder-scoped state re-probed for no reason, and a doomed source retried), and
    /// this test would fail. (`region` is cleared alongside `tiles` at the develop-config CALL SITES, but
    /// NOT by this method — so a caller that wants the tiles gone without disturbing the overlay could,
    /// though today none does; the test documents the method's own contract.)
    ///
    /// ── v0.8.187 (W3): THE ROW THAT SHAPED THIS ROUND'S FIX ──────────────────────────────────────
    /// The audit found `roi.failed` missing from BOTH user-facing re-arm hands — `on_set_raw` (whose
    /// sibling clear of `detail.failed` carries the rationale "a shot that failed as JPG may develop
    /// fine as RAW", which is about the SOURCE and applies identically here) and `on_retry_detail`
    /// ("try this photo again", which cleared every sibling latch but this one). The obvious fix is
    /// to fold `failed` into `clear_developed`, and it is WRONG: `drop_developed_caches` calls this
    /// method, so a gamut/ICC switch — which changes no source and can prove nothing about a decode
    /// failure — would drop a folder-scoped latch on every colour change. This row is what stops
    /// that, so the two clears landed at the CALL SITES instead and this row stayed green.
    #[test]
    fn clear_developed_clears_only_the_tiles() {
        let r = RoiZoom::new();
        populate(&r);

        r.clear_developed();

        assert!(r.tiles.borrow().is_empty(), "clear_developed drops the ROI zoom tiles");
        assert!(!r.camera_src.borrow().is_empty(), "a mode change does not change the embedded picture");
        assert!(
            r.region.borrow().is_some(),
            "clear_developed MUST preserve the overlay descriptor (a swap-extra, cleared at call sites)"
        );
        assert!(
            !r.failed.lock().unwrap().is_empty(),
            "clear_developed MUST preserve the ROI failure latch (folder-scoped; only a swap clears it)"
        );
        assert!(
            !r.src.borrow().is_empty(),
            "clear_developed MUST preserve the source-dim memo (folder-scoped; only a swap clears it)"
        );
        assert!(
            !r.raw_src.borrow().is_empty(),
            "clear_developed MUST preserve the RAW developed-size memo (a colour change resizes nothing)"
        );
    }

}

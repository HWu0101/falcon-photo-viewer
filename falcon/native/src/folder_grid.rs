//! The folder grid, hover preview, and thumbnail request scheduling.
//! The shared thumbnail service keeps the original worker queues and caches.
//! Readable by others: startup binds the grid model, Escape uses `Shared::dismiss_hover_preview`,
//! and the platform pinch gesture reads the stage cursor. Filmstrip calls the grid
//! recenter command through Shared. The mixed viewport detector reads and writes
//! the grid memo through Shared, and memory trimming calls its release command.
//! The timer also uses the pure grid-refill and thumbnail-keep helpers.
//! The filmstrip and the Review panel build their tiles with `make_film_item`, `lookup_thumb`,
//! `failed_thumbs_in` and `feed_visible_thumb` (the Review panel over the Library uses `make_film_item`,
//! Compare uses `feed_visible_thumb`, the Review panel `thumb_needs_bake`); the grid geometry
//! (`GRID_CELL_H`, `GRID_COL_PITCH`, `GRID_PAD`, `GRID_ROW_PITCH`, `grid_cols_for_width`) is read
//! by the landing's slide and blue edge, photo opening and the camera benchmark. The display
//! step uses `standin_thumb`, the colour switch `regamut_invalidate_thumbs`, Delete, the slide
//! and the render `grid_refills`, background memory `release_unrefreshed_grid`, and the camera
//! benchmark `drain_thumbs` and `step_folder_grid`.
use crate::render_prefetch::fast_peek;

use crate::*;
use crate::background_memory::GRID_KEY_UNBUILT;

pub(crate) struct State {
    pub(crate) hover: Rc<HoverTier>,
    pub(crate) stage_cursor: Rc<Cell<(f32, f32)>>,
    recenter_grid: Rc<dyn Fn()>,
    pub(crate) grid_model: Rc<slint::VecModel<FilmItem>>,
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    last_grid_key: Cell<(i64, usize, usize, u64, u64, u64, u64, u64, (i64, i64))>,
    last_grid_view: Rc<Cell<(bool, u64)>>,
    grid_vp_prog: Cell<Option<support::PanelMemo>>,
    local: Local,
}

struct Local {
    last_grid_c: Cell<usize>,
    thumb_scope_seen: Cell<support::ThumbScope>,
    whole_folder_cursor: Cell<(u64, usize, usize, u64, usize)>,
}

impl State {
    pub(crate) fn new() -> Self {
        // v1.0.0-rc (queue item 31): the Review panel's hover preview owns a clock, a publish record and
        // two once-per-change log latches. One handle rather than five loose `Cell`s in this function;
        // nothing in it is shared with a worker, so it is a plain `Rc` like the other UI-thread tiers.
        let hover = Rc::new(HoverTier::new());
        // v0.9.12 (C2/M11): the last stage-local cursor position (logical px), fed by the stage TouchArea's
        // hover reports. The macOS pinch-gesture arm reads it to anchor zoom at the cursor (winit's
        // PinchGesture carries no position). Cheap Cell store; nothing on Windows reads it.
        // v0.9.13 (C2 audit YELLOW fix): seeded with the sentinel (-1.0, -1.0), not (0.0, 0.0) — a real
        // hover report is always a non-negative stage-local coordinate (`self.mouse-x`/`mouse-y` off a
        // TouchArea), so a negative pair is unambiguous "never hovered". (0.0, 0.0) used to double as BOTH
        // "no hover yet" and "hovering the top-left corner", so the first pinch of a trackpad-only session
        // (one that never moved the mouse over the stage first) anchored zoom at the top-left instead of a
        // sane default. The macOS PinchGesture arm in main checks for the sentinel and falls back to the
        // stage CENTER.
        let stage_cursor: std::rc::Rc<std::cell::Cell<(f32, f32)>> = std::rc::Rc::new(std::cell::Cell::new((-1.0, -1.0)));
        // The grid frame and the strip's recenter callback share the grid's tracker.
        let last_grid_view: Rc<Cell<(bool, u64)>> = Rc::new(Cell::new((false, u64::MAX)));
        let recenter_grid: Rc<dyn Fn()> = {
            let lgv_rc = last_grid_view.clone();
            Rc::new(move || {
                lgv_rc.set((false, lgv_rc.get().1));
            })
        };
        // v0.8.50 (G1): the folder-grid dock's live window model + its refill key / recenter tracker
        // (see step_folder_grid — the filmstrip window pattern rotated 90°).
        let grid_model = Rc::new(slint::VecModel::<FilmItem>::default());
        #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
        let last_grid_key: Cell<(i64, usize, usize, u64, u64, u64, u64, u64, (i64, i64))> = // v0.8.129: + select_gen; v0.8.187 (Y1): slot 3 = fast_gen; round 2b: + the rows on screen
            Cell::new(background_memory::GRID_KEY_UNBUILT);
        let last_grid_c: Cell<usize> = Cell::new(usize::MAX); // v0.8.52 (owner fix 3): follow-recenter memo
        // The grid and Review row model each remember programmatic scrolls until their
        // mirrored viewport catches up, so the input clock only advances for a user scroll.
        let grid_vp_prog: Cell<Option<support::PanelMemo>> = Cell::new(None);
        // The scope the tile feeds last asked under, and where the whole-folder feeder last stopped.
        let thumb_scope_seen = Cell::new(support::ThumbScope::Nearby);
        let whole_folder_cursor: Cell<(u64, usize, usize, u64, usize)> = Cell::new((u64::MAX, 0, 0, 0, 0));
        Self {
            hover, stage_cursor, recenter_grid, grid_model, last_grid_key, last_grid_view, grid_vp_prog,
            local: Local { last_grid_c, thumb_scope_seen, whole_folder_cursor },
        }
    }
}

impl Shared {
    pub(crate) fn dismiss_hover_preview(&self) {
        self.folder_grid.hover.esc.set(true);
    }

    pub(crate) fn recenter_grid(&self) {
        (self.folder_grid.recenter_grid)();
    }

    pub(crate) fn grid_viewport_memo(&self) -> Option<support::PanelMemo> {
        self.folder_grid.grid_vp_prog.get()
    }

    pub(crate) fn set_grid_viewport_memo(&self, memo: Option<support::PanelMemo>) {
        self.folder_grid.grid_vp_prog.set(memo);
    }

    pub(crate) fn release_grid_model(&self, refreshes: bool) {
        release_unrefreshed_grid(refreshes, &self.folder_grid.grid_model, &self.folder_grid.last_grid_key);
    }
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    let sc = shared.folder_grid.stage_cursor.clone();
    app.on_stage_hover(move |x, y| sc.set((x, y)));
}

pub(crate) enum Step<'a> {
    Drain {
        view: window_state::View<'a>, thumb_res_rx: &'a Receiver<ThumbDrop>,
        strip_anchor: usize, cap: usize,
    },
    Scope { defer_thumbs: bool, limits: support::EfficiencyLimits },
    Frost {
        view: window_state::View<'a>, eff_win: &'a Cell<(usize, usize)>,
        frost_feeding: bool, thumbnail_startup_hold: bool, defer_thumbs: bool,
    },
    Hover { view: window_state::View<'a>, now: Instant },
    Publish {
        view: window_state::View<'a>, kept_scroll: &'a Option<photo_open::KeptScroll>,
        limits: support::EfficiencyLimits,
    },
    Retire { gen_now: u64, strip_window: (i64, usize), thumb_keep: &'a [usize; 3] },
    WholeFolder { view: window_state::View<'a>, strip_anchor: usize, limits: support::EfficiencyLimits },
}

pub(crate) fn frame(frame: &Frame<'_>, step: Step<'_>) {
    match step {
        Step::Drain { view, thumb_res_rx, strip_anchor, cap } =>
            drain_arrivals(frame, view, thumb_res_rx, strip_anchor, cap),
        Step::Scope { defer_thumbs, limits } => update_scope(frame, defer_thumbs, limits),
        Step::Frost { view, eff_win, frost_feeding, thumbnail_startup_hold, defer_thumbs } =>
            frost(frame, view, eff_win, frost_feeding, thumbnail_startup_hold, defer_thumbs),
        Step::Hover { view, now } => hover_preview(frame, view, now),
        Step::Publish { view, kept_scroll, limits } => publish_grid(frame, view, kept_scroll, limits),
        Step::Retire { gen_now, strip_window, thumb_keep } => retire(frame, gen_now, strip_window, thumb_keep),
        Step::WholeFolder { view, strip_anchor, limits } => whole_folder(frame, view, strip_anchor, limits),
    }
}

fn drain_arrivals(
    frame: &Frame<'_>, view: window_state::View<'_>, thumb_res_rx: &Receiver<ThumbDrop>,
    strip_anchor: usize, cap: usize,
) {
    let app = frame.app;
    let c = view.current;
    let gen_now = view.generation;
    let film_t = &frame.shared.thumbnails.film;
    let thumb_gen_t = &frame.shared.thumbnails.thumb_gen;
    let rot_t = &frame.shared.photos.rot;

    drain_thumbs(
        thumb_res_rx,
        film_t,
        rot_t,
        thumb_gen_t,
        gen_now,
        // v0.8.104 (Round-A C2): the live CM destination — a thumb baked for a different output
        // gamut (a switch landed mid-decode) is dropped and re-requested, like a stale rotation.
        support::cm_bake_key(app.get_output_gamut()),
        c,
        strip_anchor,
        cap,
    ); // v0.8.32 (§64): &Film
}

fn update_scope(frame: &Frame<'_>, defer_thumbs: bool, limits: support::EfficiencyLimits) {
    let film_t = &frame.shared.thumbnails.film;
    let thumb_gen_t = &frame.shared.thumbnails.thumb_gen;
    let thumb_scope_seen = &frame.shared.folder_grid.local.thumb_scope_seen;

    if film_t.defer_requests.replace(defer_thumbs) != defer_thumbs {
        // Model signatures must revisit unmet requests when this hold releases.
        thumb_gen_t.set(thumb_gen_t.get().wrapping_add(1));
    }
    // Round 2b: …and so must a change of the thumbnails the mode prepares (Visible only ↔ nearby).
    if thumb_scope_seen.replace(limits.thumbs) != limits.thumbs {
        thumb_gen_t.set(thumb_gen_t.get().wrapping_add(1));
    }
}

fn frost(
    frame: &Frame<'_>, view: window_state::View<'_>, eff_win: &Cell<(usize, usize)>,
    frost_feeding: bool, thumbnail_startup_hold: bool, defer_thumbs: bool,
) {
    let c = view.current;
    let len = view.len;
    let gen_now = view.generation;
    let shots_now = view.shots;
    let film_t = &frame.shared.thumbnails.film;
    let thumb_req_t = &frame.shared.thumbnails.request;
    let rot_t = &frame.shared.photos.rot;

    if frost_feeding && !thumbnail_startup_hold && !defer_thumbs {
        step_frost_feed(
            c, len, shots_now, eff_win, film_t, // v0.8.32 (§64): &Film (thumbs/pending/frost/failed)
            thumb_req_t, gen_now, rot_t,
        );
    } else if !frost_feeding {
        // Round 2b review R1: the thumbnail and frost evictions spare the feeder's window, so with
        // no feeder there is none to spare (a held or deferred feeder keeps its last one).
        film_t.frost_window.set((1, 0));
    }
}

fn hover_preview(frame: &Frame<'_>, view: window_state::View<'_>, now: Instant) {
    let app = frame.app;
    let gen_now = view.generation;
    let shots_now = view.shots;
    let hover_t = &frame.shared.folder_grid.hover; // v1.0.0-rc (item 31): the hover preview's clock + publish record
    let fast_t = &frame.shared.thumbnails.fast;
    let film_t = &frame.shared.thumbnails.film;
    let rot_t = &frame.shared.photos.rot;

    step_hover_preview(
        app, hover_t, fast_t, film_t, shots_now, rot_t, gen_now, now,
    );
}

fn publish_grid(
    frame: &Frame<'_>, view: window_state::View<'_>, kept_scroll: &Option<photo_open::KeptScroll>,
    limits: support::EfficiencyLimits,
) {
    let app = frame.app;
    let c = view.current;
    let len = view.len;
    let gen_now = view.generation;
    let shots_now = view.shots;
    let folders_t = &frame.shared.photos.folders;
    let fast_t = &frame.shared.thumbnails.fast;
    let film_t = &frame.shared.thumbnails.film;
    let thumb_gen_t = &frame.shared.thumbnails.thumb_gen;
    let thumb_req_t = &frame.shared.thumbnails.request;
    let fast_gen_t = &frame.shared.thumbnails.fast_gen;
    let review_t = &*frame.shared.photos.review;
    let sel_gen_t = &frame.shared.review_selection.sel_gen;
    let select_t = &frame.shared.review_selection.select_set; // the tile feed reads the selection
    let select_gen_t = &frame.shared.review_selection.select_gen; // and its own invalidation slot, in each of the three tile surfaces' keys
    let grid = &frame.shared.folder_grid;
    let last_grid_key = &grid.last_grid_key;
    let last_grid_view = &grid.last_grid_view;
    let last_grid_c = &grid.local.last_grid_c;
    let grid_vp_prog = &grid.grid_vp_prog;
    let grid_model = &grid.grid_model;
    let film_model = &frame.shared.filmstrip.film_model;
    let rot_t = &frame.shared.photos.rot;

    if let Some(kept) = kept_scroll {
        hold_grid_on_landing(app, kept, gen_now, len, film_t.grid_buttons.get(), last_grid_view, last_grid_c, grid_vp_prog);
    }
    step_folder_grid(
        app, c, len, gen_now, shots_now, &folders_t.row().tile_plan.borrow(), &fast_t.cache, film_t,
        thumb_gen_t, thumb_req_t, fast_gen_t, review_t, review_t, sel_gen_t, select_t, select_gen_t,
        last_grid_key, last_grid_view, last_grid_c,
        // v0.8.178 (W4 tail): where this step declares the scroll it wrote itself, so the
        // panel-scroll detector at the head of the tick does not read it as the user's.
        grid_vp_prog,
        grid_model, rot_t, limits.thumbs,
    );
    film_t.observe_models(film_model, grid_model, app.get_grid_open());
}

fn retire(frame: &Frame<'_>, gen_now: u64, strip_window: (i64, usize), thumb_keep: &[usize; 3]) {
    let thumb_req_t = &frame.shared.thumbnails.request;
    let film_t = &frame.shared.thumbnails.film;
    let thumb_gen_t = &frame.shared.thumbnails.thumb_gen;

    step_retire_thumbs(thumb_req_t, film_t, strip_window, thumb_keep, gen_now, thumb_gen_t);
}

fn whole_folder(
    frame: &Frame<'_>, view: window_state::View<'_>, strip_anchor: usize, limits: support::EfficiencyLimits,
) {
    let c = view.current;
    let len = view.len;
    let gen_now = view.generation;
    let shots_now = view.shots;
    let meta_t = &frame.shared.photos.meta;
    let film_t = &frame.shared.thumbnails.film;
    let thumb_req_t = &frame.shared.thumbnails.request;
    let rot_t = &frame.shared.photos.rot;
    let whole_folder_cursor = &frame.shared.folder_grid.local.whole_folder_cursor;

    let anchors: Vec<usize> =
        [Some(c), Some(strip_anchor), film_t.grid_anchor.get()].into_iter().flatten().collect();
    let radius = whole_folder_radius(len, &anchors, limits.thumbs_max);
    step_whole_folder_thumbs(
        c, len, shots_now, &meta_t.cloud_tagged.borrow(), film_t, thumb_req_t, gen_now, rot_t,
        radius, whole_folder_cursor, whole_folder_share(crate::thumb_width::seat_width_now()),
    );
}

/// 3c) decoded thumbnails → small CPU images in the RAM thumb cache (off the VRAM budget).
/// Caps the cache by evicting farthest from the VIEWPORT so a long folder can't grow it forever.
/// A4 (E6, v0.3.67): the anchor is the NEARER of the stage shot `c` and the FILMSTRIP's visible
/// centre `strip_anchor` (= the smoothed `film_pos`). When the strip auto-follows, the two coincide
/// and this is the old farthest-from-`c` rule; but when the user DRAGS the strip scrollbar far from
/// `c`, the thumbs they're actually looking at are near `strip_anchor` and were being evicted as
/// "far from c" → reload-churn while scrolling. Protecting both viewports fixes that. (The full-
/// screen Selection GRID scroll is still `c`-anchored — a separate, larger plumbing job, A4b.)
/// v0.7.7 (F1): also bumps `thumb_gen` for EVERY landing of the current folder — a decoded thumb OR
/// a failure/malformed marker (w==0). The filmstrip/Selection rebuild keys watch that generation
/// instead of the cache SIZE: on a >THUMB_CACHE_MAX folder the cache pins at the cap (insert+evict
/// leaves len unchanged), so a size-keyed rebuild stopped firing for newly-decoded cells and they
/// stuck on "…" placeholders; a failure marker also frees a pending slot, so the rebuild must re-run
/// to enqueue the next needed cell past the THUMB_PENDING_MAX backlog cap.
/// A3 (§61, frost-from-thumb): also MIRRORS every thumb_cache eviction into `frost_map` (the thumb-
/// derived frost mips, keyed by the same shot index the thumb workers insert under), so the map's
/// size tracks the thumb cache and can never outgrow THUMB_CACHE_MAX (bar the folder-swap residual race,
/// which can make the map transiently exceed THUMB_CACHE_MAX by that same worker count, ~+0.4 MB, until
/// the next swap-clear). v0.8.105 (W2): the mirror is now BACKED by a cap check over `frost`'s own
/// keys, run whenever something landed — the mirror alone only bounds mips whose index is in the
/// thumb cache, and v0.8.104's gamut sweep produced ~400 that were not. The map itself is written by the
/// thumb workers and read by the fast decode pool; here — the ONLY UI-thread touch besides the folder-
/// swap clear — it is locked only while entries are actually being evicted (never on a no-op tick).
/// v0.8.42 (Selection demand-loading): entries in `film.pinned` — the open Selection panel's visible
/// tiles, fed by review_selection::step_selection — are EXEMPT from eviction; the evictions shift to the farthest
/// UNPINNED keys and the cap still holds exactly (|pinned| ≪ cap). Empty pin set ⇒ the old path verbatim.
/// v0.8.104 (Round-A C2): `cm_now` is the LIVE CM destination identity ([`support::cm_bake_key`]).
/// Thumbs are baked into the output gamut on the worker thread now, so a lander carrying a stale key
/// (its decode was in flight across an output-gamut switch or a Custom-profile reload) is DROPPED
/// exactly like a stale-rotation lander — pending is already freed and `thumb_gen` already bumped, so
/// the cell re-enters `need_thumb` and re-requests with the live gamut.
/// v0.8.105 (W2/W4): the accepted lander is STORED WITH that key ([`ThumbEntry`]). The invariant is
/// unchanged — nothing enters this cache baked for anything but the live destination — but an entry
/// now says which destination that was, so when the destination MOVES under it, `lookup_thumb` can
/// keep showing it while it re-bakes instead of the sweep emptying the strip.
pub(crate) fn drain_thumbs(
    rx: &Receiver<ThumbDrop>,
    // v0.8.32 (§64): the film/thumbnail-tier subsystem — this drain reads `film.thumbs` (the cache it fills
    // + LRU-evicts), `film.pending` (frees the landed request slot), and `film.frost` (evicts frost mips in
    // lockstep with the cache). Was three separate &-params (thumb_cache, thumb_pending, frost_map).
    film: &Film,
    rot: &RotState,
    thumb_gen: &Cell<u64>,
    gen_now: u64,
    cm_now: u64,
    c: usize,
    strip_anchor: usize,
    // The mode's `EfficiencyLimits::thumbs_max`, reduced to the nearby allowance (400) while
    // the RAM pressure hold is active. Windows can restore part of the allowance as room returns.
    // Pinned thumbnails remain protected below.
    // The frost-mip map keeps its own 400 below whatever this is: the fast tier reads a mip only for
    // the preview window, which is never wider than that. A mip trimmed from a thumbnail still cached
    // is noted in `film.mipless`, so the frost feeder makes it again when the window reaches it
    // (review C-01); every loss of a thumbnail bumps `film.losses` for the whole-folder cursor (C-02).
    cap: usize,
) {
    // v0.8.32 (§64): rebind the three Film fields this fn uses to the locals its body already references, so
    // not one logic line below changes (pure state-move extraction). `&film.frost` is `&FrostMap` verbatim.
    let thumb_cache = &film.thumbs;
    let thumb_pending = &film.pending;
    let frost_map = &film.frost;
    let mut tc = thumb_cache.borrow_mut();
    let mut tp = thumb_pending.borrow_mut();
    let mut ml = film.mipless.borrow_mut();
    let mut lost = false;
    // v0.8.105 (W2): did anything land this tick? The frost belt below only needs to run when the
    // map can have GROWN, and it grows only when a worker inserts a mip — which every worker does
    // immediately before sending the payload this loop receives. Keeps the "never lock on a no-op
    // tick" promise the FrostMap contract makes.
    let mut landed = false;
    while let Ok((idx, g, rgba, w, h, base, applied, cm)) = rx.try_recv() {
        landed = true;
        if g != gen_now {
            continue; // stale folder — nothing visible changes, so DON'T bump the arrival gen
        }
        // A stale result does not own a current generation's same-index request.
        tp.remove(&idx);
        ml.remove(&idx); // a trimmed mip comes back with its thumbnail's decode (round 2b, C-01)
        // A landing of the CURRENT folder must trigger a rebuild even when the cache is pinned at
        // THUMB_CACHE_MAX (insert+evict below leaves len unchanged), and a failure marker (w==0)
        // frees a pending slot so the rebuild re-runs past the pending cap. Bump for BOTH.
        thumb_gen.set(thumb_gen.get() + 1);
        if w == 0 || h == 0 || rgba.len() != (w as usize * h as usize * 4) {
            continue; // failure/malformed marker: pending already freed, gen already bumped
        }
        // v0.8.0: cache the worker-read base orientation (any tier's drain may be the first to
        // learn a shot's base — thumbs usually are, since the filmstrip decodes ahead of the stage).
        // v0.8.183 (W8): through the mode-aware setter, as the FINISHED image's — which is what this
        // tier always decodes, in either develop mode.
        rot.note_base_from(idx, base, false);
        // Thumbs are the ONE rotation-baked CPU payload (rotated at decode; everything larger
        // rotates in the GPU pass at upload). If the manual delta / auto flag moved while this
        // thumb was in flight, its baked rotation is stale: drop it — pending was already freed
        // and the gen bumped, so the cell re-enters need_thumb and re-requests with live turns.
        if applied != rot.compose(base, idx) {
            lost = true;
            continue;
        }
        // v0.8.104 (Round-A C2): …and the same rule for COLOUR. The worker baked these bytes into the
        // output gamut it snapshotted; if the user switched gamut (or reloaded a Custom profile) while
        // this decode was in flight, the payload is in the wrong space and must not enter the cache —
        // a wrongly-managed tile would sit in the strip until eviction, which is precisely the
        // side-by-side mismatch this round exists to remove. Same drop discipline as the rotation
        // guard above: pending is freed and the gen is bumped, so the cell re-requests.
        if cm != cm_now {
            lost = true;
            continue;
        }
        let buf = match rgba {
            ThumbPixels::Shared(display) => {
                film.thumb_sources.borrow_mut().insert(idx, display.photo);
                display.pixels
            }
            ThumbPixels::Bytes(bytes) => {
                let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(w, h);
                buf.make_mut_bytes().copy_from_slice(&bytes);
                buf
            }
        };
        // v0.8.105 (W2/W4): the entry carries the destination it was baked for. `cm == cm_now` here
        // (the guard above), so this is the live key — and it is what makes a later switch able to
        // show this tile as knowingly-stale instead of throwing it away. An `insert` on an occupied
        // slot OVERWRITES, which is exactly the "the correct bake lands and replaces the stale one"
        // half of the rule.
        tc.insert(idx, (slint::Image::from_rgba8(buf), cm));
    }
    // Distance to the nearest viewport (stage `c`, the strip's visible centre, or the middle of the
    // open grid dock) — the eviction rule for BOTH maps below. Without the grid term, a dock scrolled
    // far from `c` lost the rows the user had just left first, and returning to them re-decoded
    // every tile. Grid closed ⇒ `None` ⇒ the two-anchor rule unchanged.
    let grid = film.grid_anchor.get();
    let dist = |i: usize| {
        let near = (i as i64 - c as i64).abs().min((i as i64 - strip_anchor as i64).abs());
        grid.map_or(near, |g| near.min((i as i64 - g as i64).abs()))
    };
    // Round 2b review R1 (Codex): …and the preview window the frost feeder asks within
    // (`film.frost_window`) ranks before any distance in both branches below. With the anchors far
    // apart the nearest `cap` can leave out that window's far end; the feeder asks for those
    // thumbnails again for their blur sources, each landing was evicted again, and nothing settled.
    // The window is at most `FAST_CACHE_MAX` + 1 photos, inside every cap (400 or more), so this
    // changes which thumbnails stay, not how many.
    let frost_win = film.frost_window.get();
    let outside_window = |i: usize| i < frost_win.0 || i > frost_win.1;
    if tc.len() > cap {
        // v0.8.42 (Selection demand-loading): tiles in the OPEN Selection panel's live viewport are
        // PINNED (`film.pinned`, fed wholesale each tick by review_selection::step_selection) and exempt from eviction —
        // this exact farthest-from-anchor rule used to evict the panel's visible thumbs the moment the
        // user browsed far from their picks on a >THUMB_CACHE_MAX folder (they fell back to the "…"
        // placeholder and churned re-request/evict forever). `pinned` is EMPTY whenever the panel is
        // closed (review_selection::step_selection clears it; folder swap clears it via Film::on_folder_swap), and the
        // empty branch below is the pre-v0.8.42 eviction byte-for-byte — panel closed ⇒ the strip's
        // behaviour is untouched.
        let pin = film.pinned.borrow();
        if pin.is_empty() {
            // v0.8.22: PARTIAL selection, not a full sort. select_nth_unstable_by_key partitions the keys so
            // [0, cap) are the THUMB_CACHE_MAX NEAREST (smallest dist) and [cap..] are the farthest — exactly
            // the entries to evict. SAME eviction choice as the old sort-then-drop-front: every evicted entry
            // has dist >= every retained entry's, and the boundary tie-break was ALREADY arbitrary (HashMap
            // key order feeding a stable sort), so an unstable partition changes nothing observable — at O(n)
            // instead of O(n log n). len > THUMB_CACHE_MAX here, so the pivot index is always in range.
            let mut idxs: Vec<usize> = tc.keys().collect();
            idxs.select_nth_unstable_by_key(cap, |&i| (outside_window(i), dist(i)));
            // A3: mirror the removals into the frost-mip map (lock ONCE, only while actually evicting).
            let mut fm = frost_map.lock().unwrap_or_else(|e| e.into_inner());
            for &i in &idxs[cap..] {
                tc.remove(&i);
                film.thumb_sources.borrow_mut().remove(&i);
                fm.remove_at(i); // keep the frost map bounded to the same keys as the thumb cache
                ml.remove(&i);
            }
            lost = true;
        } else {
            // Same partial-selection idea over the UNPINNED keys only — and since v0.8.183 (W9) the
            // cap governs THAT population, which is the one it can actually evict.
            //
            // The paragraph that used to stand here said "the cache still lands EXACTLY at
            // THUMB_CACHE_MAX whenever |pinned| < cap — always in practice: the pin set is one panel
            // viewport (+margin), ~30–40 tiles vs the 400 cap". That was true of the SELECTION panel
            // it was written for, and the folder-grid dock — added later, pinning its whole live
            // window (13 cols × ~37 rows ≈ 481 tiles at 5K with the dock dragged to its ⅓-width cap)
            // — falsifies it. The old arithmetic is exactly `keep = cap − |pinned ∩ cached|`, so at
            // that point `keep` saturated to ZERO and EVERY unpinned key went on any tick a thumb
            // landed, while `thumb_gen` (bumped by that same landing) made the strip / Selection /
            // grid rebuild re-list them immediately: re-request → decode → evict → re-list, the
            // "…" placeholder the pin set was introduced to cure, one level up. The old "degenerate
            // guard … self-heals as pins move" note was an argument about a TRANSIENT overshoot; a
            // structurally-over-cap pin set is not transient.
            //
            // The honest price is the ceiling: `THUMB_CACHE_MAX + |pinned|` rather than
            // `THUMB_CACHE_MAX`, bounded by one dock viewport. What it buys is that an unpinned tile
            // the user IS looking at is never evicted to make room for a pinned one they are not.
            let mut idxs: Vec<usize> = tc.keys().filter(|i| !pin.contains(i)).collect();
            let keep = support::thumb_keep_unpinned(tc.len(), tc.len() - idxs.len(), cap);
            if keep < idxs.len() {
                // partition: [0, keep) = the nearest survivors, [keep..] = the farthest → evicted.
                idxs.select_nth_unstable_by_key(keep, |&i| (outside_window(i), dist(i)));
                // A3: mirror the removals into the frost-mip map (lock ONCE, only while actually
                // evicting — which since W9 is a real condition rather than always-true here).
                let mut fm = frost_map.lock().unwrap_or_else(|e| e.into_inner());
                for &i in &idxs[keep..] {
                    tc.remove(&i);
                film.thumb_sources.borrow_mut().remove(&i);
                    fm.remove_at(i); // keep the frost map bounded to the same keys as the thumb cache
                    ml.remove(&i);
                }
                lost = true;
            }
        }
    }
    // ── v0.8.105 (W2): frost's OWN cap — the belt behind the 1:1 mirror's braces ──
    // The mirror above is the map's bound, and it is sound only while every `frost` key is also a
    // `thumbs` key (the loops iterate `tc`). Two things can break that: the documented folder-swap
    // residual race (a worker inserting just after `apply_scan`'s clear), and any future sweep that
    // empties one map and not the other — which is exactly what v0.8.104's `regamut_invalidate_thumbs`
    // did, stranding up to a cap's worth of mips (~40 MB) per gamut switch, unevictable until the
    // next folder swap. W2 removed that clear; this makes the bound hold WHATEVER a future caller
    // does, with the same farthest-from-anchor rule (pins are not exempt here: a frost miss costs the
    // fast tier one `downscale_rgba`, never a blank tile).
    // Round 2b (re-check T1): never inside the window the frost feeder last asked within
    // (`film.frost_window`, at most a few hundred photos). With the anchors far apart the nearest 400
    // can leave out the far end of that window, and the feeder would make those mips again and the
    // belt trim them again on every tick.
    if landed {
        let mut fm = frost_map.lock().unwrap_or_else(|e| e.into_inner());
        if fm.len() > THUMB_CACHE_MAX {
            let (wlo, whi) = film.frost_window.get();
            let mut idxs: Vec<usize> = fm.places().into_iter().filter(|&i| i < wlo || i > whi).collect();
            let keep = THUMB_CACHE_MAX.saturating_sub(fm.len() - idxs.len());
            if keep < idxs.len() {
                idxs.select_nth_unstable_by_key(keep, |&i| dist(i));
            }
            for &i in idxs.get(keep..).unwrap_or_default() {
                fm.remove_at(i);
                // Round 2b (review C-01): the thumbnail cache may keep far more than this, and only a
                // thumbnail decode makes a mip, so a mip trimmed from a cached thumbnail is noted; the
                // frost feeder asks for that thumbnail again when the preview window reaches it.
                if tc.contains_key(&i) {
                    ml.insert(i);
                }
            }
        }
    }
    // Round 2b (review C-02): the cache lost thumbnails (evicted, or a landing dropped for its turns
    // or colour), so the whole-folder feeder scans again from the current photo.
    if lost {
        film.losses.set(film.losses.get().wrapping_add(1));
    }
}

/// 6-frost) frost-feed thumb-coverage. The frost map (thumb-derived 160 px mips the fast pool reads to
/// SKIP the ~20 % per-frame `downscale_rgba` tax) is populated ONLY as a side effect of the
/// strip/Selection thumb requests, which cover their ~30 VISIBLE cells. The fast prefetch window spans
/// the whole `eff_win` (tens of shots each side), so a first-visit fast fill outruns the thumbs → the
/// map MISSES → the pool eats the mip tax anyway (the user's `fmiss=17–39` per window). This feeder
/// proactively requests thumbs for the fast window so the pool HITS the mip on first visit.
///
/// EVIDENCE — live-scrub 2026-07-11: sustained-browse fmiss 17–39/window → ~0; cold-fill misses remain
/// (4-worker thumb pool vs 18-worker fast pool race, accepted); bench unaffected by design (bench
/// bypasses the frost map).
///
/// PRIORITY DISCIPLINE (the hazard the design guards): the visible strip/Selection fill `thumb_pending`
/// to THUMB_PENDING_MAX (48). This feeder may enqueue ONLY while `thumb_pending.len() <
/// FROST_FEED_PENDING_MAX` (32), so ≥ THUMB_PENDING_MAX−FROST_FEED_PENDING_MAX (=16) slots always
/// stay free for a strip/Selection request the same tick — the feeder can never starve the visible
/// path. Feeder requests join `thumb_pending` + honour the (gen,idx) failed-latch EXACTLY like strip
/// requests (same channel, same worker, same blacklist), so a permanently-broken file is asked once
/// per folder and the shared thumb_cache means a feeder thumb ALSO satisfies the strip for free.
///
/// SELF-THROTTLE: called every tick, but the budget check is FIRST — once the feeder's 32-slot share
/// is spent it returns before scanning the window OR locking `frost_map`, so it does real work only on
/// ticks where a thumb LANDED and freed a slot. The feed rate self-limits to the thumb-pool drain
/// rate, not 60 Hz — no explicit timer needed. The caller gates this behind the live `frost_thumb`
/// flag (OFF ⇒ the pool never reads the map ⇒ feeding is pointless).
pub(crate) fn step_frost_feed(
    c: usize,
    len: usize,
    shots: &[Shot],
    eff_win: &Cell<(usize, usize)>,
    // v0.8.32 (§64): the film/thumbnail-tier subsystem — this feeder reads `film.pending` (the budget gate +
    // dedup), `film.thumbs` (the cheap RefCell pre-filter), `film.failed` (the (gen,idx) short-lock skip),
    // and `film.frost` (the final short-lock "no mip yet" filter). Was four separate &-params (thumb_cache,
    // thumb_pending, frost_map, thumb_failed). The H5 pre-filter-then-short-lock discipline is UNCHANGED.
    film: &Film,
    thumb_req: &Sender<support::ThumbReq>, // v0.8.0: (idx, gen, manual delta, explicit) — worker composes
    gen_now: u64,
    rot: &RotState, // v0.8.0: the delta each fed thumb request carries
) {
    // v0.8.32 (§64): rebind the four Film fields this fn uses to the exact locals its body already
    // references, so not one logic line of the H5 (v0.8.22) pre-filter-then-short-lock pattern below
    // changes. `&film.failed` deref-coerces &Arc<Mutex> → &Mutex (matches the old param type);
    // `&film.frost` is `&FrostMap` verbatim.
    let thumb_cache = &film.thumbs;
    let thumb_pending = &film.pending;
    let frost_map = &film.frost;
    let thumb_failed: &Mutex<HashSet<(u64, usize)>> = &film.failed;
    if len == 0 {
        return;
    }
    // Mirror step_prefetch_fast's EFFECTIVE (capacity-clamped) window — the exact indices the fast
    // pool will decode this tick (it published `eff_win` just above). No point feeding frost for shots
    // outside the pool's window. (0,0) during a zoom/ROI throttle ⇒ just [c..=c] ⇒ effectively idle.
    let (pa, pb) = eff_win.get();
    let lo = c.saturating_sub(pb);
    let hi = (c + pa).min(len - 1);
    // Round 2b (re-check T1): published for `drain_thumbs`' belt, which spares this window's mips —
    // except while the window is collapsed to the photo on screen (a sharp decode on the processor,
    // or a zoomed region), when the belt keeps sparing the last open one (its re-check P-1).
    if (pa, pb) != (0, 0) {
        film.frost_window.set((lo, hi));
    }
    let mut tp = thumb_pending.borrow_mut();
    // BUDGET PARTITION + self-throttle: bail before any scan once the feeder's share is spent. This
    // is what reserves ≥16 slots for the strip (which fills to THUMB_PENDING_MAX independently) and
    // what limits the feed rate to the thumb-pool drain rate (see fn doc).
    if tp.len() >= FROST_FEED_PENDING_MAX {
        return;
    }
    // Cheap pre-filter (no frost lock): window indices missing from the thumb cache AND not already
    // pending AND not permanently-failed/unsupported — byte-for-byte the strip/pool exclusion set. In
    // warm steady state this is empty ⇒ we return before ever locking `frost_map` (read by the pool on
    // every decode job).
    let tc = thumb_cache.borrow();
    let ml = film.mipless.borrow();
    // v0.8.22: cheap RefCell/slice pre-filter FIRST — no cross-thread lock. Window indices missing from
    // the thumb cache, not already pending, not statically unsupported. In warm steady state this is
    // empty, so we return WITHOUT ever locking `thumb_failed` (contended by the thumb-pool workers).
    // Round 2b (review C-01): …or cached with the mip `drain_thumbs`' belt trimmed (`film.mipless`):
    // the thumbnail cache may keep the whole folder while the frost map keeps 400, and only a
    // thumbnail decode makes a mip.
    let mut cand: Vec<usize> = (lo..=hi)
        .filter(|&i| {
            (!tc.contains_key(&i) || ml.contains(&i))
                && !tp.contains(&i)
                && !shots.get(i).is_some_and(|s| s.is_unsupported())
        })
        .collect();
    drop(tc);
    drop(ml);
    if cand.is_empty() {
        return;
    }
    // NOW consult the (cross-thread) failed latch ONCE, briefly, over ONLY the survivors — drop the
    // permanently-failed (gen, idx). AND-of-predicates: conjunct order can't change the set, so `cand` is
    // identical to the pre-v0.8.22 single-pass filter; the lock is just held far shorter (survivors, not
    // the whole window). `retain` preserves the ascending-index order the sort below relies on.
    {
        let tfail = thumb_failed.lock().unwrap_or_else(|e| e.into_inner());
        cand.retain(|&i| !tfail.contains(&(gen_now, i)));
    }
    // 2026-10-28 (the cloud-only round): …and the workers' notes of thumbnail files found only in the
    // cloud, the same way: nothing here may download, and a noted file would be asked for again on
    // every landing.
    {
        let notes = film.cloud_skipped.lock().unwrap_or_else(|e| e.into_inner());
        if !notes.is_empty() {
            cand.retain(|&i| !shots.get(i).is_some_and(|s| support::cloud_noted(&notes, gen_now, i, s, support::ReadTier::Thumb)));
        }
    }
    if cand.is_empty() {
        return;
    }
    // Centre-out from c (the pool decodes nearest-first, so the visible neighbourhood's frost lands
    // first). A feeder thumb for a visible cell also fills the strip via the shared thumb_cache.
    cand.sort_by_key(|&i| (i as i64 - c as i64).abs());
    // Consult `frost_map` ONCE, briefly: keep only indices with no mip yet, capped at the remaining
    // feeder budget. Held only for these `contains` checks — never across the sends below.
    let budget = FROST_FEED_PENDING_MAX - tp.len();
    let to_send: Vec<usize> = {
        let fm = frost_map.lock().unwrap_or_else(|e| e.into_inner());
        let mut ml = film.mipless.borrow_mut();
        cand.into_iter()
            .filter(|i| {
                // A noted index whose mip is back (its landing was dropped after the worker parked
                // the mip) leaves the set here, so the warm path stays free of this lock.
                let has = fm.contains_at(*i);
                if has {
                    ml.remove(i);
                }
                !has
            })
            .take(budget)
            .collect()
    };
    for idx in to_send {
        if tp.len() >= FROST_FEED_PENDING_MAX {
            break; // belt: budget already bounds to_send, but keep the hard cap explicit
        }
        if tp.insert(idx) {
            // v0.8.143 (B1): a dead thumb pool must not latch this index pending forever.
            // v1.0.0-rc (FIX 2026-09-07, round X1 / F3): THE ONE SPECULATIVE PRODUCER on this
            // queue. A frost mip is a BLUR SOURCE for a decode that has not happened yet; the
            // three other producers are tiles a photographer is looking at. This step still runs
            // FIRST in the tick and still claims its 32-slot share of `thumb_pending` — what it no
            // longer does is get its jobs decoded first.
            send_or_rollback(
                thumb_req,
                support::ThumbReq::speculative(idx, gen_now, rot.delta_of(idx)),
                ReqLane::Thumb,
                || {
                    tp.remove(&idx);
                },
            );
        }
    }
}

/// The radius around the current photo whose thumbnails the cache can keep at `cap`: the largest `r`
/// for which every photo within `r` of an anchor — the current photo, the filmstrip's centre and the
/// grid's middle, the three `drain_thumbs` keeps nearest — numbers at most `cap`. Inside it the
/// eviction (nearest `cap` kept) never drops a thumbnail the feeder asked for, so feeding cannot
/// churn (L29). `cap ≥ len` is the whole folder.
#[must_use]
pub(crate) fn whole_folder_radius(len: usize, anchors: &[usize], cap: usize) -> usize {
    if len == 0 || anchors.is_empty() {
        return 0;
    }
    let covered = |r: usize| -> usize {
        let mut iv: Vec<(usize, usize)> =
            anchors.iter().map(|&a| (a.min(len - 1).saturating_sub(r), a.min(len - 1).saturating_add(r).min(len - 1))).collect();
        iv.sort_unstable();
        let (mut n, mut end) = (0usize, None::<usize>);
        for (lo, hi) in iv {
            match end {
                Some(e) if lo <= e => {
                    if hi > e {
                        n += hi - e;
                        end = Some(hi);
                    }
                }
                _ => {
                    n += hi - lo + 1;
                    end = Some(hi);
                }
            }
        }
        n
    };
    if covered(len) <= cap {
        return len;
    }
    // The largest r with covered(r) <= cap; covered is monotone in r.
    let (mut lo, mut hi) = (0usize, len);
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        if covered(mid) <= cap {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

/// 6-whole) 2026-10-27 (round 2b, owner answer 5) — **THE WHOLE FOLDER'S THUMBNAILS.** Where the mode
/// prepares the whole folder (Performance, Balanced, Custom's choice), this asks for the rest of the
/// folder's thumbnails after the visible and nearby ones: nearest the current photo first, out to
/// [`whole_folder_radius`] (the whole folder when the cap allows it), skipping what is cached,
/// pending, unsupported or permanently failed, and **never a cloud-only file** (`cloud`, the folder
/// scan's placeholder tags with hydrated files dropped — AGENTS.md's cloud rule: batch work never
/// downloads). A file made online-only since the scan is not tagged, so the worker checks the file is
/// still on this device just before reading it (every thumbnail job, since the cloud-only round), and
/// notes one that is not in `film.cloud_skipped`, which this asks for no more (owner, 27 October: "do
/// the check").
///
/// It runs only when the caller says nothing else is asked for (settled, no decode awaited, no open
/// hold, not in the background — see the call in the tick), within its own share of the queue
/// (`share`, from [`whole_folder_share`]), as speculative requests. `cursor` is where the last scan stopped,
/// `(generation, c, radius, losses, distance)`: everything nearer was cached, pending or skipped then,
/// so a warm folder costs one comparison a tick. Moving the current photo starts again from it, and so
/// does any loss in the cache since (`film.losses`: an eviction, say after a mode or scope round trip
/// shrank the cache, or a retired or dropped request; round 2b review C-02).
///
/// FALSIFIER (L28): drop the `cloud` term and the cloud row of
/// `the_thumbnail_scope_reaches_every_feeder` reddens with a placeholder asked for; ask past the
/// radius and its cap row reddens with a request the eviction would drop; drop the `skipped` term or
/// send a plain speculative request and its online-only rows redden.
pub(crate) fn step_whole_folder_thumbs(
    c: usize,
    len: usize,
    shots: &[Shot],
    cloud: &HashSet<usize>,
    film: &Film,
    thumb_req: &Sender<support::ThumbReq>,
    gen_now: u64,
    rot: &RotState,
    radius: usize,
    cursor: &Cell<(u64, usize, usize, u64, usize)>,
    share: usize,
) {
    if len == 0 {
        return;
    }
    let mut tp = film.pending.borrow_mut();
    if tp.len() >= share {
        return;
    }
    let (g, cc, r, lost, mut d) = cursor.get();
    let losses = film.losses.get();
    if (g, cc, r, lost) != (gen_now, c, radius, losses) {
        d = 0;
    }
    let budget = share - tp.len();
    let mut cand: Vec<usize> = Vec::with_capacity(budget);
    {
        let tc = film.thumbs.borrow();
        // The (cross-thread) failure latch is asked last and one index at a time, so a warm folder,
        // whose every index stops at the cache test, never takes the lock the thumb workers write.
        let failed = |i: usize| film.failed.lock().unwrap_or_else(|e| e.into_inner()).contains(&(gen_now, i));
        // …and so is the workers' note of the files found online-only since the scan (the file a
        // thumbnail reads, since the cloud-only round).
        let skipped = |i: usize| {
            shots.get(i).is_some_and(|s| {
                let n = film.cloud_skipped.lock().unwrap_or_else(|e| e.into_inner());
                support::cloud_noted(&n, gen_now, i, s, support::ReadTier::Thumb)
            })
        };
        let wanted = |i: usize| {
            i < len
                && !tc.contains_key(&i)
                && !tp.contains(&i)
                && !cloud.contains(&i)
                && !shots.get(i).is_some_and(|s| s.is_unsupported())
                && !failed(i)
                && !skipped(i)
        };
        'scan: while d <= radius {
            for i in [c.checked_sub(d), (d > 0).then(|| c.saturating_add(d))].into_iter().flatten() {
                if wanted(i) && !cand.contains(&i) {
                    cand.push(i);
                    if cand.len() >= budget {
                        break 'scan;
                    }
                }
            }
            d += 1;
        }
    }
    cursor.set((gen_now, c, radius, losses, d));
    for idx in cand {
        if tp.insert(idx) {
            send_or_rollback(
                thumb_req,
                support::ThumbReq::speculative(idx, gen_now, rot.delta_of(idx)),
                ReqLane::Thumb,
                || {
                    tp.remove(&idx);
                },
            );
        }
    }
}

/// The whole-folder pass waits for both ordinary browse settling and the optional app-wide quiet interval.
pub(crate) fn whole_folder_settled(hands: crate::hands_clock::State, since_browse: std::time::Duration) -> bool {
    !hands.active() && since_browse >= std::time::Duration::from_millis(crate::IDLE_DEEPEN_MS)
}

/// Is the photo view still (the tick's test for the width of its thumbnails, `thumb_width::set_moving`)? Not while a
/// key scrub runs or the filmstrip is dragged, and only [`crate::IDLE_DEEPEN_MS`] after the person's last continuous
/// gesture (`since_gesture`, `thumb_width::GESTURES`: the wheel and held-key browse, a grid or Review panel scroll, a
/// stage drag or zoom). A folder opening or a click that changes the photo is no gesture (the main session's answer of
/// 28 November 2026: the first screen filling is the case the wider lane was asked for).
pub(crate) fn photo_view_settled(scrubbing: bool, strip_dragged: bool, since_gesture: std::time::Duration) -> bool {
    !scrubbing && !strip_dragged && since_gesture >= std::time::Duration::from_millis(crate::IDLE_DEEPEN_MS)
}

/// Retire thumbnail requests whose tiles have scrolled out of every visible window before their
/// decode started, so the newly visible rows are not queued behind rows the user has left.
///
/// Runs after the three visible producers each tick. A tile is on screen when it is in the
/// filmstrip's model window (`strip`: first index, count), in `film.pinned` (the Review panel's
/// and the grid dock's live windows, margins included) or next to a photo in `keep`
/// ([`thumb_keep_around`]: the stage stand-in and "Never browse onto a blank photo" read those).
/// Only a pending request that was once on screen is retired, so the blur feeder's own requests
/// are left alone. The pending slot is released here and `thumb_gen` bumped, so the key-gated grid
/// and filmstrip refill admits the new rows on the next tick; the queue then drops the job
/// (`ThumbLanes::park`). An unwanted expensive decode stops at its next cooperative
/// boundary. Returns how many were retired.
///
/// FALSIFIER: return before the retirement loop and
/// `a_grid_scroll_serves_the_new_rows_before_the_rows_it_left` retires nothing.
pub(crate) fn step_retire_thumbs(
    tx: &Sender<support::ThumbReq>,
    film: &Film,
    strip: (i64, usize),
    keep: &[usize],
    gen_now: u64,
    thumb_gen: &Cell<u64>,
) -> usize {
    let mut tp = film.pending.borrow_mut();
    if film.sources.feed_changed() { thumb_gen.set(thumb_gen.get().wrapping_add(1)); }
    let mut seen = film.visible_pending.borrow_mut();
    seen.retain(|i| tp.contains(i));
    if tp.is_empty() {
        return 0;
    }
    let pin = film.pinned.borrow();
    let (s0, sn) = strip;
    let on_screen = |i: usize| {
        pin.contains(&i)
            || (i as i64 >= s0 && (i as i64) < s0 + sn as i64)
            || keep.iter().any(|&k| i.abs_diff(k) <= 1)
    };
    let mut gone = Vec::new();
    for &i in tp.iter() {
        if on_screen(i) {
            seen.insert(i);
        } else if seen.contains(&i) {
            gone.push(i);
        }
    }
    for &i in &gone {
        tp.remove(&i);
        seen.remove(&i);
        let _ = tx.send(support::ThumbReq::retire(i, gen_now));
    }
    if !gone.is_empty() {
        thumb_gen.set(thumb_gen.get().wrapping_add(1));
        film.losses.set(film.losses.get().wrapping_add(1)); // round 2b (C-02): holes the whole folder refills
    }
    gone.len()
}

/// The photos whose neighbours' thumbnails are read off screen: the current photo and, in Compare,
/// both halves. A Compare wheel step with "Never browse onto a blank photo" waits for each
/// unpinned half's next photo (`step_compare_browse_advance` → `scrub_wait_ready`), and the far
/// half is often outside every visible window.
///
/// FALSIFIER: return `[c; 3]` in Compare and
/// `a_compare_halfs_next_photo_survives_a_grid_scroll` retires the far half's next photo.
pub(crate) fn thumb_keep_around(c: usize, compare: Option<(usize, usize)>) -> [usize; 3] {
    match compare {
        Some((a, b)) => [c, a, b],
        None => [c; 3],
    }
}

/// v1.0.0-rc (queue item 31) — **THE HOVER PREVIEW'S OWN STATE**, in one struct rather than seven
/// loose `Cell`s in `main.rs`. Wrapped in an `Rc<HoverTier>` on the UI thread; nothing here is
/// shared with a worker.
pub(crate) struct HoverTier {
    /// The pure state machine's carry. Moved only by `support::hover_preview_step`.
    pub(crate) state: Cell<support::HoverState>,
    /// Esc set this for one tick (the `EscRoute::HidePreview` handler in `main.rs`); the step
    /// consumes it and clears it, so a press that arrives between two ticks is spent exactly once.
    pub(crate) esc: Cell<bool>,
    /// What is currently on the properties, so the step can republish only on a real change: the
    /// folder generation, the shot, its baked turns, whether the picture is the FAST frame or the
    /// thumbnail, whether a decode is genuinely in flight, and the published box. Ledger L45 — a
    /// presentation record is not a cache, so it carries the generation in its own key.
    pub(crate) published: Cell<HoverPub>,
    /// The last value of the Settings switch this step observed, for the one-line-per-flip log.
    /// `None` before the first observation, so a boot does not log a flip that never happened.
    pub(crate) switch_seen: Cell<Option<bool>>,
    /// The last window size the "no room" line named (h7: once per window size, never per tick).
    pub(crate) room_logged: Cell<Option<(i32, i32)>>,
    /// The ONE index this feature has asked the fast pump for, or `None`. A new rest SUPERSEDES the
    /// old ask — the old index is dropped from the pump's queue if it has not been popped yet —
    /// so "at most one hover decode in flight" is a property of this step rather than an accident
    /// of `step_prefetch_fast` rebuilding the queue every tick.
    pub(crate) requested: Cell<Option<usize>>,
    /// The `Instant` the first hover tick saw, so the pure step can measure in plain milliseconds.
    /// An epoch of its own rather than a threaded boot instant: `Instant` has no absolute zero, and
    /// the only thing the rest and the linger need is a monotonic origin that outlives them.
    pub(crate) epoch: Cell<Option<Instant>>,
    /// The index the "no picture yet" line last named, or `None` — the SHOW line's own
    /// once-per-shown-index discipline, keyed the same way, so a rest that finds neither a fast frame
    /// nor a baked thumbnail says so ONCE and never once a tick (h8; skeptic B Y7, 09-07).
    pub(crate) no_picture_logged: Cell<Option<usize>>,
}

impl HoverTier {
    pub(crate) fn new() -> HoverTier {
        HoverTier {
            state: Cell::new(support::HoverState::default()),
            esc: Cell::new(false),
            published: Cell::new(HoverPub::default()),
            switch_seen: Cell::new(None),
            room_logged: Cell::new(None),
            requested: Cell::new(None),
            epoch: Cell::new(None),
            no_picture_logged: Cell::new(None),
        }
    }
}

/// What the hover preview has published. `idx == -1` is "nothing", the same sentinel the Slint side
/// pushes. Compared as a whole each tick: equal means the properties already say this, so the step
/// SKIPS THE SETS and the log arm, and writes nothing.
///
/// SAY EXACTLY WHAT IS SKIPPED [09-07, skeptic A Y6 — my first wording said "clones no
/// `slint::Image`, computes no box", and both are false]: `fast_peek`'s refcount clone and the box
/// arithmetic (`hover_box`'s `sqrt` plus two `snap_dev`s) are computed BEFORE this comparison, so
/// they run whenever a card is SHOWN — every tick, not every change. Measured rather than
/// reasoned about: 648 ns per tick in debug against the closed-panel early return's 147 ns — 20 000
/// calls per path, in skeptic A's TEMPORARY measurement row `sk_measure_the_two_per_tick_paths`,
/// which is not in this tree and is reported in that round document's §A.3. 648 ns is 0.004 % of a
/// 16 ms tick.
/// That is why the clone stays where it is: moving it behind the compare would make `fast_peek`
/// return two things to save four thousandths of a per cent.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct HoverPub {
    pub(crate) gen: u64,
    pub(crate) idx: i64,
    pub(crate) turns: u8,
    pub(crate) fast: bool,
    pub(crate) camera: bool,
    pub(crate) loading: bool,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

/// **WRITTEN, NOT DERIVED, BECAUSE THE SENTINEL IS −1 AND A DERIVED DEFAULT IS ZERO** (FIX
/// 2026-09-07 (b), found in the owner's log while the round above it was being diagnosed).
///
/// The doc above has named −1 since this record was minted, and the publish's log guard
/// (`rec.idx >= 0 && rec.idx != was_idx`, below) was written for that value. But `#[derive(Default)]`
/// gives each field ITS OWN type's default, which for `i64` is 0 — so the "nothing shown" record
/// published `idx: 0`, and the guard was live for the one value it exists to reject. Every card HIDE
/// from a shot other than #0 therefore passed it, fell into the `else` arm (no fast entry, nothing
/// in flight) and logged `hover-preview: #0 thumb, no fast entry` for a hover that never happened —
/// FIVE of those lines are in the owner's 09-07 log (`falcon-39576.log` at 782018, 785835, 790416,
/// 790629 and 794390; re-counted at the log rather than carried, which is how the fifth was found),
/// one of them in the same millisecond as `#353 no picture yet` — while a real rest on shot 0
/// straight after a hide logged nothing at all,
/// because 0 == 0. A hover defect is log-silent and these lines are the whole diagnosis (h8), so an
/// instrument that reports a hover that did not happen is worse than silence.
///
/// Every OTHER field keeps exactly the value the derive gave it, so `== HoverPub::default()` means
/// what it always meant: R-J2's property is untouched (`a_closed_panel_never_starts_the_hover_clock`
/// is its row), and the `_ =>` arm below still spells "nothing shown" as this default rather than as
/// the default wearing this folder's generation.
///
/// FALSIFIER (L28), RED-FIRST — RUN: put `Default` back in the derive above and
/// `the_nothing_record_carries_the_minus_one_sentinel` reads `left: 0 right: -1`.
impl Default for HoverPub {
    fn default() -> Self {
        Self { gen: 0, idx: -1, turns: 0, fast: false, camera: false, loading: false, w: 0.0, h: 0.0 }
    }
}

/// v1.0.0-rc (queue item 31, sheet 2.5) — **REST THE POINTER ON A REVIEW TILE AND SEE THE
/// PHOTOGRAPH LARGER, BESIDE THE PANEL.**
///
/// Slint owns the hover surface (the tile's `hot` OR and the pushed index), the mount and the
/// clamp; this step owns the CLOCK, the cache read, the geometry and the publish — the house rule
/// ("Rust owns the clock — the Slint `Timer` element's `restart()` silently no-ops on a
/// never-started timer, so no UI-side timers", `main_window.slint`) with the one part Slint cannot
/// do at all: reading a cache.
///
/// It runs AFTER `review_selection::step_selection` on purpose. A filter change that alters the row count makes that
/// step call `set_vec`, destroying the hovered tile's TouchArea; it clears the pushed index in the
/// same breath, so by the time this step reads the index the destroyed tile is already gone from it
/// (ledger L22, and the row `a_reset_tile_set_cannot_strand_the_hover`).
///
/// THE GATE IS READ, NEVER RE-COMPOSED: `hover-preview-live` is the ONE Slint expression
/// `hover-to-preview && sel-open && !immersive && !popup-open && !compare`, and `popup-open` is
/// itself the app's one "a popup owns the pointer" predicate. Re-typing those five terms here is
/// the L26/L27 class this codebase has paid for three times.
///
/// EARLY RETURN, `step_float_exif`'s shape: with nothing hovered and nothing shown there are four
/// `Cell` touches and four property gets (~150 ns in debug) and a return — no `HashMap::get`, no
/// borrow, no publish. [09-07, skeptic B Y11: this said "a single `Cell` read" and the sentence
/// twenty-five lines below said "two", and the path is neither.]
pub(crate) fn step_hover_preview(
    app: &MainWindow,
    hover: &HoverTier,
    fast: &FastTier,
    film: &Film,
    shots: &[Shot],
    rot: &RotState,
    gen_now: u64,
    now: Instant,
) {
    let live = app.get_hover_preview_live();
    // ── THE SWITCH'S OWN LINE (h8). A hover defect is LOG-SILENT — the 09-01 mac hover-flash left no
    // line at all, "and that silence is the diagnosis" — so the two things a reader needs first are
    // whether the feature is on and what it decided. Once per flip, never at boot.
    let on = app.get_hover_to_preview();
    if hover.switch_seen.get() != Some(on) {
        if hover.switch_seen.get().is_some() {
            log_event(if on { "hover-preview: ON" } else { "hover-preview: OFF" });
        }
        hover.switch_seen.set(Some(on));
    }

    let prev = hover.state.get();
    let idx_raw = app.get_sel_hover_idx();
    let hovered = if idx_raw >= 0 { Some(idx_raw as usize) } else { None };
    // The press and Esc are ONE input to the pure step: both mean "hide it, and keep it hidden until
    // the pointer moves on". The press arrives as a Slint bool the tile sets from `jta`'s own down
    // arm and this step consumes; Esc arrives through `EscRoute::HidePreview`.
    let pressed = app.get_sel_hover_press();
    if pressed {
        app.set_sel_hover_press(false);
    }
    let esc = hover.esc.replace(false);

    // `step_float_exif`'s first line, and the state this app is in nearly all of the time: nothing
    // hovered, nothing carried, nothing published → four `Cell` touches and four property gets
    // (~150 ns in debug) and a return. A gate that has
    // just gone false does NOT take this exit, because the state it left behind is not the default
    // one; that is what makes the exit safe rather than merely cheap.
    if hovered.is_none()
        && prev == support::HoverState::default()
        && hover.published.get() == HoverPub::default()
    {
        return;
    }

    // The tick's single `Instant`, as the milliseconds the pure step measures in.
    let epoch = match hover.epoch.get() {
        Some(t) => t,
        None => {
            hover.epoch.set(Some(now));
            now
        }
    };
    let now_ms = now.saturating_duration_since(epoch).as_millis() as u64;
    let next = support::hover_preview_step(
        &prev,
        support::HoverInput {
            hovered,
            live,
            pressed_or_esc: pressed || esc,
            instant: app.get_hover_preview_instant(),
        },
        now_ms,
    );
    hover.state.set(next);

    // ── THE ROOM (h7). Below the floor the card does not appear at all — no half-measure over the
    // panel — and the log says so once per window size, because on screen this state is silent.
    let phys = app.window().size();
    let logical = phys.to_logical(app.window().scale_factor());
    let (win_w, win_h) = (logical.width, logical.height);
    let room = support::hover_has_room(win_w);
    app.set_sel_preview_room(room);
    if live && next.shown.is_some() && !room {
        let key = (win_w.round() as i32, win_h.round() as i32);
        if hover.room_logged.get() != Some(key) {
            hover.room_logged.set(Some(key));
            log_event(&format!(
                "hover-preview: no room (W {} → {} px beside the panel)",
                key.0,
                support::hover_room(win_w).round() as i32
            ));
        }
    }

    // ── THE PICTURE. The fast tier's frame if one is cached at the live turns; the 256 px thumbnail
    // otherwise; nothing at all when even that has not been baked yet, in which case there is no
    // preview to show (the tile itself is still drawing its "···" placeholder).
    let shown = next.shown.filter(|_| live && room);
    fast.camera.hover_request(shown, app);
    let cm_now = support::cm_bake_key(app.get_output_gamut());
    let picture = shown.and_then(|i| {
        let live_turns = rot.effective_from(i, false);
        let cache = fast.cache.borrow();
        let hit = fast_peek(&cache, i, live_turns);
        if let Some((img, final_picture)) = hit.as_ref().and_then(|_| fast.camera.hover(i, &cache)) {
            let size = img.size();
            return Some((img, size.width, size.height, final_picture, live_turns, true));
        }
        match hit.filter(|_| cache.get(&i).is_some_and(|entry| {
            entry.rendition.source().is_none()
        })) {
            Some((img, w, h)) => Some((img, w, h, true, live_turns, false)),
            None => standin_thumb(&film.thumbs.borrow(), i, cm_now).map(|img| {
                let s = img.size();
                (img, s.width, s.height, false, live_turns, false)
            }),
        }
    });

    // ── THE NO-PICTURE STATE (h8, sheet 3.1j). A rest past its rest, on a live gate, with room —
    // and NEITHER a fast frame NOR a baked thumbnail. The card does not appear, and before this line
    // nothing said why: the record falls to `HoverPub::default()`, so the show arm below (guarded by
    // `rec.idx >= 0`) emits nothing. That is the exact class h8 exists for — "a hover defect is
    // LOG-SILENT, and that silence is the diagnosis" — and it is reachable in ordinary use: during an
    // output-gamut re-bake `standin_thumb` returns `None` for a second or two while the TILE beside it
    // deliberately keeps drawing the old bake, so hovering does nothing at all.
    //
    // KEYED LIKE THE SHOW LINE, on the SHOWN index, and compared whole exactly as `published` is:
    // one line when the state becomes this shot, none while it persists, and the key is released the
    // moment a picture arrives or the rest moves — so a returning pointer earns a fresh line the same
    // way a returning card does. Never per tick (skeptic B Y7, 09-07; the row is
    // `a_hover_with_no_picture_says_so_once_and_never_once_a_tick`).
    let no_pic = shown.filter(|_| picture.is_none());
    if no_pic != hover.no_picture_logged.get() {
        hover.no_picture_logged.set(no_pic);
        if let Some(i) = no_pic {
            log_event(&format!("hover-preview: #{i} no picture yet"));
        }
    }

    // ── THE MISS: ONE fast-tier request, through the door the displayed shot already uses.
    //
    // Sheet 2.5g, answered (b) + (i): a hover on a tile outside the ~50–80 frame prefetch window
    // finds nothing and, under a strict "never a fresh decode" rule, would find nothing FOREVER —
    // the "Loading…" would be a lie. The rest requests the next frame through the browsing queue.
    // A finished JPEG can start before the thumbnail arrives and finish at the stored camera size.
    //
    // It is `support::pump_push_front`, `prime_jump`'s own spelling, and it is RE-STATED every tick
    // while the card is unfilled rather than pushed once. That is not churn, it is this queue's
    // contract: `step_prefetch_fast` rebuilds the pump's queue from scratch on EVERY tick
    // (`p.clear_queue()` then push in window order), so a single push survives only if a worker
    // happens to pop it first. `pump_push_front` is remove-then-push-front and REFUSES an index
    // already in flight, so re-stating adds nothing: AT MOST ONE HOVER ASK IS QUEUED, and a new rest
    // changes which index it is. [09-07, skeptic A Y11: this said "at most one hover decode exists
    // at a time", which is not literally true. A decode a worker has already POPPED is `inflight`,
    // cannot be un-asked by this step, and runs to completion beside the new rest's own — two
    // hover-originated decodes live at once for that window, and the old one's frame is simply
    // cached, which is what §0(b) already said happens. ONE EXCEPTION, and it arrived with the
    // 2026-09-07 fix: a HEIC on the D3D11VA lane under `support::heic_speed_priority()` carries a
    // supersession watch that reads the mirror stored below LIVE, so withdrawing the ask aborts
    // that decode mid-grid — it does not run to completion and it caches nothing
    // (`hwheic::watch_supersession`, and the `Ok(None)` arm in `run_fast_job` that latches no
    // failure and lets the id go back to being wanted). Driven, not argued, by
    // `a_worker_that_pops_the_hover_ask_between_two_ticks_leaves_it_running` — which pins the
    // PUMP's bookkeeping and nothing else: it pops by hand through `support::pump_pop` and reads
    // the queue and `inflight`, never a decode's completion, so the exception above is stated on
    // the source and is not rowed.] Under the Efficiency
    // posture the request still goes —
    // 2.5g sub-choice (i), the owner's: the posture holds SPECULATION (`eff_spec` in
    // `step_prefetch_fast` is `efficiency && !displayed(i)`), and a third of a second of a
    // photographer's attention is not speculation. This path does not pass through that filter at
    // all, exactly as `prime_jump`'s front-push does not.
    //
    // AND THE FRAME IS EXPLICIT WORK ALL THE WAY TO THE CARD (FIX 2026-09-07 (b), the owner's
    // second field report on this feature). The filters are NAMED here rather than summarised as
    // "it lands like any other", because that summary is what cost two field bugs in one day: the
    // WORKER that pops this ask exempts it from the chase-latest radius
    // (`support::fast_job_stale`), and the upload DRAIN exempts it from the fast tier's gesture
    // hold and lifts it above the speculative refill in the pick order
    // (`support::fast_frame_exempt`) — both through the `fast.hover_ask` mirror stored below.
    // Without the second, the frame decoded in ~100 ms and then waited in `step_upload_fast`'s
    // `drain_buf` for the 3 000 ms input tail that the Review-panel scroll which reached the tile
    // had itself stamped: the owner measured ~3 s per far tile. Rows:
    // `a_parked_gate_publishes_the_hover_previews_frame` and
    // `the_hover_previews_frame_is_uploaded_before_the_speculative_refill`.
    //
    // A FAILED decode is asked ONCE: the `(gen, idx)` latch is the fast tier's own retry-storm
    // guard, and a hover that re-asked every tick for a corrupt file would be the storm it exists
    // to prevent. The card then simply keeps the thumbnail, with no word (Nielsen H9: nothing shows a
    // wrong picture rather than a smaller one).
    let want_req: Option<usize> = shown.filter(|&i| {
        let needs_preview = match picture.as_ref() {
            Some(picture) => !picture.3,
            None => shots.get(i).is_some_and(crate::camera_view::eligible) && fast.camera.can_probe_hover(gen_now, i),
        };
        if needs_preview {
            let failed = fast
                .failed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&(gen_now, i));
            // 2026-10-28 (the cloud-only round, owner answer 5): a file found only in the cloud is not
            // asked for either: the card keeps what is in hand, downloads nothing and never says
            // "Loading…". A first ask for one is refused by the worker (the ask is marked
            // `local_only` below), which notes it, so the next tick lands here.
            let cloud = shots.get(i).is_some_and(|s| {
                let n = film.cloud_skipped.lock().unwrap_or_else(|e| e.into_inner());
                support::cloud_noted(&n, gen_now, i, s, support::ReadTier::Fast)
            });
            !failed && !cloud
        } else {
            false
        }
    });
    let prev_req = hover.requested.get();
    let mut in_flight = false;
    // ── THE CROSS-THREAD MIRROR (FIX 2026-09-07, the owner's field report). `hover.requested`,
    // set below, is a `Cell` on the UI thread, and the ask has to be readable BY THE DECODE POOL:
    // a worker drops any job further than `support::DROP_DIST` from the current photo, and a hover
    // ask is far by definition, so before this fix the pool popped this very index and discarded
    // it on every tick while the card said "Loading…". `support::fast_job_stale` carries the
    // reading of it and the whole account of the bug.
    //
    // Derived from the same `want_req` as the `Cell` below (L28 — one value, one writer), so the
    // exemption's lifecycle IS `requested`'s BY DERIVATION and not by a second rule: every arm
    // above that makes `want_req` `None` withdraws it — the frame landing (`fast_peek` hits →
    // `picture.3` is true), a new rest, the gate going false, and the `(gen, idx)` failure latch,
    // whose row is `a_failed_hover_decode_falls_back_to_the_thumbnail_without_retry`. The first
    // three, plus the folder swap that `FastTier::on_folder_swap` clears directly (the L43
    // index-into-the-outgoing-folder reason), are driven by
    // `the_hover_ask_is_mirrored_where_the_fast_workers_can_read_it`.
    //
    // PUBLISH BEFORE ANNOUNCE — which is why the store is HERE and not beside the `Cell` below
    // (2026-09-07 micro-tail, the narrow verifier's Y2). The block under it queues the ask and
    // `notify_one()`s a worker while holding the pump mutex; that worker wakes, takes the mutex
    // the instant this thread releases it, pops the index, and reads THIS ATOMIC at
    // `run_fast_job`'s pre-decode test — the `ctx.hover_ask.load` whose value is the argument
    // `support::fast_job_stale` judges. Announcing first left a window in which that worker read
    // the OLD mirror and discarded the very job just queued — the field bug's own shape, arrived
    // at as a race. Its cost was bounded at ONE tick by the property this fix already rests on
    // (the ask is re-stated every tick, so the next pop reads the new value), and it was reasoned
    // rather than raced: the UI thread's side is a `Cell` write and an atomic store against the
    // worker's mutex acquire, pop and load, so it would have won almost always. But the ordering
    // was inverted, and the value is derived from the same `want_req` at either position, so the
    // correct order is free. NO ROW DRIVES THIS AND NONE CAN FROM HERE: it is a two-thread
    // scheduler race with no headless seam —
    // `the_hover_ask_is_mirrored_where_the_fast_workers_can_read_it` reads the atomic after the
    // step returns and `the_fast_worker_decodes_a_far_job_when_it_is_the_hover_ask` sets it by
    // hand — so the guarantee is BY CONSTRUCTION, the order of these two statements, and this
    // paragraph is the evidence for it.
    fast.camera.set_hover_probe(want_req.filter(|_| picture.is_none()));
    fast.hover_ask.store(want_req.map_or(-1, |i| i as i64), Ordering::Relaxed);
    if want_req.is_some() || prev_req.is_some() {
        let (m, cv) = &*fast.pump;
        let mut p = m.lock().unwrap_or_else(|e| e.into_inner());
        if prev_req != want_req {
            if let Some(old) = prev_req {
                // THE SUPERSEDE. Only a QUEUED ask can be withdrawn HERE: a decode a worker has
                // already popped is `inflight`, this step cannot un-ask it, and the frame it
                // produces is simply cached like any other — with the one lane's exception THE
                // MISS states above (`hwheic`'s supersession watch, which reads the mirror live and
                // aborts a HEIC mid-grid). `costly_q` follows the queue, exactly as
                // `Pump::clear_queue` pairs them, or the cost accounting would count a job that
                // will never be popped.
                p.queue.retain(|&x| x != old);
                p.costly_q.remove(&old);
                p.local_only_q.remove(&old);
            }
        }
        if let Some(i) = want_req {
            let capped = support::fast_cost_view()
                .costly_by_prior(shots.get(i).map_or(SrcKind::Jpeg, |s| s.kind));
            // The cloud-only round: nobody is looking at a hovered photo yet, so its worker reads the
            // file only if it is on this device (`support::Pump::local_only_q`).
            if !fast.awaiting_upload(i, gen_now) && support::pump_push_front(&mut p, i, capped, true) {
                fast.camera.schedule(i, fast.cache.borrow().contains_key(&i));
                cv.notify_one();
            }
            in_flight = p.inflight.contains(&i) || p.queue.contains(&i);
        }
    }
    hover.requested.set(want_req);
    if let Some(i) = want_req {
        // A frame already decoded and waiting on the upload thread is coming too — the word
        // "Loading…" is about the picture, not about which worker happens to hold it.
        in_flight = in_flight || fast.awaiting_upload(i, gen_now);
    }

    // ── THE EVICTION PIN. One writer, and it follows the PUBLISHED card rather than the state
    // machine's `shown`: the two differ exactly when there is no picture to show — a folder swap
    // that emptied both tiers under a pointer that has not moved — and pinning an index whose card
    // is NOT on screen would hold a frame out of the eviction for a reason the user cannot see.
    // Found by `the_preview_clears_on_a_folder_swap`, which read `Some(0)` here (ledger L43).
    fast.hover_pin.set(shown.filter(|_| picture.is_some()));

    // ── THE PUBLISH. Keyed on (gen, idx, turns, tier, loading, box) — a presentation record carries
    // its own generation, or a folder swap leaves a picture on the window root that no cache clear
    // can reach (ledger L45, `step_compare_feed`'s shape).
    let (aspect, pw, ph, is_fast, turns, from_camera) = match picture.as_ref() {
        Some((_, w, h, f, t, camera)) => (*w as f32 / (*h).max(1) as f32, *w, *h, *f, *t, *camera),
        None => (0.0, 0, 0, false, 0, false),
    };
    let sf = app.get_win_sf();
    // The card is the photo box (the photo's own shape, on whole device px) plus the rim on every side
    // (13 November: before, the CARD took the photo's shape and the photo box inside it did not).
    let (bw, bh) = if picture.is_some() {
        support::hover_card(win_w, win_h, aspect, sf).card
    } else {
        (0.0, 0.0)
    };
    // NOTHING SHOWN IS THE **DEFAULT** RECORD, not "the default record wearing this folder's
    // generation" — otherwise the record would differ from `HoverPub::default()` on every folder but
    // the first, and THE EARLY RETURN ABOVE WOULD BE UNREACHABLE for the whole life of that folder.
    //
    // WHAT THAT ACTUALLY COST, RE-READ AND MEASURED [09-07, skeptic A Y4 — this comment first said
    // the pre-fix code "republished three properties every tick, for ever" and that the comparison
    // "never settled", and both were overstated]: `hover.published.set(rec)` sits INSIDE
    // `if rec != hover.published.get()` twenty lines below, so the record settled after ONE publish
    // per generation. The durable cost is the other half of the same sentence and is the true one —
    // the whole body of this step ran on every tick of a CLOSED Review panel: 648 ns against the
    // early return's 147 ns in debug, 4.4×, on the state the app is in nearly all of the time
    // (skeptic A's §A.3; the row that measured it was temporary and is not in this tree). The
    // fix was unpinned when it shipped and is pinned now by
    // `a_closed_panel_never_starts_the_hover_clock`, which reads the epoch's still-unset cell after
    // forty closed-panel ticks under a generation that is not the first.
    let rec = match (picture.is_some(), shown) {
        (true, Some(i)) => HoverPub {
            gen: gen_now,
            idx: i as i64,
            turns,
            fast: is_fast,
            camera: from_camera,
            loading: in_flight,
            w: bw,
            h: bh,
        },
        _ => HoverPub::default(),
    };
    if rec != hover.published.get() {
        let was_idx = hover.published.get().idx;
        hover.published.set(rec);
        match picture {
            Some((img, ..)) => {
                app.set_sel_preview_img(img);
                app.set_sel_preview_w(bw);
                app.set_sel_preview_h(bh);
                app.set_sel_preview_loading(in_flight);
                app.set_sel_preview_shown(true);
            }
            None => {
                app.set_sel_preview_img(slint::Image::default());
                app.set_sel_preview_loading(false);
                app.set_sel_preview_shown(false);
            }
        }
        // ── ONE LINE PER SHOWN PREVIEW (h8), and one only: the arm is chosen when the card first
        // names a shot, so a swap in place is a new show and a frame ARRIVING for the shot already
        // on screen is not. `note_decode_once`'s once-per-key discipline is the model — this is a
        // hover, and a line per tick or per frame would bury the log it belongs in.
        if rec.idx >= 0 && rec.idx != was_idx {
            if from_camera {
                log_event(&format!("hover-preview: #{} camera {}×{}", rec.idx, pw, ph));
            } else if is_fast {
                log_event(&format!("hover-preview: #{} fast {}×{}", rec.idx, pw, ph));
            } else if in_flight {
                log_event(&format!("hover-preview: #{} thumb, fast requested", rec.idx));
            } else {
                log_event(&format!("hover-preview: #{} thumb, no fast entry", rec.idx));
            }
        }
    }
}

/// R3: the grid keeps its scroll through a landing that keeps the order, by the same tile (clamped).
/// Runs just before `step_folder_grid`. Marking this generation settled takes the place of that step's
/// recentre. The tile is the photo on screen's if its row is in view, because that tile keeps its row
/// and may step sideways (columns come from `index mod cols`), and otherwise the first tile in view.
/// A new photo then goes through the step's existing follow, which recentres only if it's off screen:
/// `last_grid_c` is cleared for it, since the next photo often takes the deleted one's number.
/// Nothing to do on an opening edge, or after a landing earlier in this tick: those recentre.
pub(crate) fn hold_grid_on_landing(
    app: &MainWindow,
    kept: &photo_open::KeptScroll,
    gen_now: u64,
    len: usize,
    buttons: GridButtons,
    last_grid_view: &Cell<(bool, u64)>,
    last_grid_c: &Cell<usize>,
    grid_vp_prog: &Cell<Option<support::PanelMemo>>,
) {
    let (was_open, was_gen) = last_grid_view.get();
    let view_h = app.get_grid_vp_h();
    // A list of two Compare halves' stretches (`library_open::seam`) shows one of them: the step recentres on the photo.
    if !was_open || was_gen != kept.gen_before || !app.get_grid_open() || len == 0 || view_h <= 0.0
        || crate::library_open::seam().is_some() {
        return;
    }
    last_grid_view.set((true, gen_now));
    last_grid_c.set(if kept.same_photo && last_grid_c.get() == kept.anchor { kept.landing } else { usize::MAX });
    let cols = sync_grid_width(app);
    // Hold the landing in the last drawn layout. The grid step applies any change in the
    // folder buttons once, after the hold, even when the names arrive during a delete.
    let edges = photo_open::pending_edges(app);
    let before = if kept.leading_before { cols } else { 0 };
    let after = if edges.0 { cols } else { 0 };
    let scroll = (-app.get_grid_vp_y()).max(0.0);
    let row_at = |y: f32| ((y - buttons.before - GRID_PAD) / GRID_ROW_PITCH).floor().max(0.0) as usize;
    let in_view = row_at(scroll)..=row_at(scroll + view_h);
    let held = if in_view.contains(&((kept.anchor + before) / cols)) {
        kept.anchor
    } else {
        (*in_view.start() * cols).saturating_sub(before)
    };
    let row_was = (held + before) / cols;
    let row_now = (kept.nearest_stayed(held) + after) / cols;
    let vrows = len.div_ceil(cols) + usize::from(edges.0) + usize::from(edges.1);
    let max_scroll = (buttons.height(vrows) - view_h).max(0.0);
    let target = (scroll + (row_now as f32 - row_was as f32) * GRID_ROW_PITCH).clamp(0.0, max_scroll);
    if (target - scroll).abs() > 0.01 {
        app.set_grid_vp_y(-target);
        // OURS, not the user's: see `step_folder_grid`'s `grid_vp_prog`.
        grid_vp_prog.set(Some(support::PanelMemo::new(-target)));
    }
}

/// Whether `step_folder_grid` reaches its key-gated refill: its three early returns, in order —
/// immersive mode (the dock is unmounted but keeps its open setting), closed or empty, and the
/// mount tick before the dock's layout solves. A grid that does not refill keeps whatever images
/// its rows hold, so the background release empties it instead (Codex review R1, 25 October). The
/// drag-to-compare guard is not a term: a drag's grid is open on screen and refills on the drop.
/// `tipgeom_tests::strip_grid::a_grid_hidden_by_immersive_mode_lets_go_of_released_previews` drives the step
/// through each state and checks the two agree.
pub(crate) fn grid_refills(app: &MainWindow, len: usize) -> bool {
    !app.get_immersive() && app.get_grid_open() && len > 0 && app.get_grid_vp_h() > 0.0
}

/// The grid dock's rectangle in the window, in app px (x, y, width, height): at the stage row's left edge, under the
/// title bar's slot (`content-top`), as wide as the dock and as tall as its viewing area. `None` while the dock is not
/// on screen (immersive mode, closed, or not laid out yet).
pub(crate) fn grid_dock_area(app: &MainWindow) -> Option<(f32, f32, f32, f32)> {
    let shown = !app.get_immersive() && app.get_grid_open() && app.get_grid_vp_h() > 0.0;
    shown.then(|| (0.0, app.get_content_top(), app.get_grid_dock_w(), app.get_grid_vp_h()))
}

/// 8c) v0.8.50 (G1): the folder-grid dock — window math + key-gated refill + demand loading.
/// Runs AFTER review_selection::step_selection: both feeders contribute to `film.pinned` each tick — the Selection
/// step REPLACES the set wholesale (or clears it when closed, its v0.8.42 contract, untouched)
/// and the grid then EXTENDS it, so the union survives and drain_thumbs can't evict either
/// panel's visible tiles. Order = the sorted shots vec verbatim (the v0.8.49 sort layer): the
/// grid renders shots[0..len) row-chunked; a re-sort rides apply_scan → generation bump → the
/// gen_now key component rebuilds the window and the open-edge/swap recenter re-lands on `c`.
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
pub(crate) fn step_folder_grid(
    app: &MainWindow,
    c: usize,
    len: usize,
    gen_now: u64,
    shots: &[Shot],
    plan: &falcon_decode::TileNumberPlan, // v0.8.85: the folder-aware number-chip plan → make_film_item
    cache: &RefCell<FastCache>,
    film: &Film,
    thumb_gen: &Cell<u64>,
    thumb_req: &Sender<support::ThumbReq>, // (idx, gen, manual delta, explicit) — the shared thumb pool
    // v0.8.187 (Y1): the fast tier's monotonic ARRIVAL generation (the `thumb_gen` twin). The
    // tile feed serves a cached FAST frame as its stopgap, so a landing changes what this surface
    // should show; a length key could not see one once the cache was full. See `step_upload_drain`.
    fast_gen: &Cell<u64>,
    ratings: &dyn crate::review_store::Values<i32>,
    marks: &dyn crate::review_store::Values<u8>,
    sel_gen: &Cell<u64>,
    select: &RefCell<support::SelectSet>, // v0.8.129 (W1-1): see step_filmstrip's note
    select_gen: &Cell<u64>,
    last_grid_key: &Cell<(i64, usize, usize, u64, u64, u64, u64, u64, (i64, i64))>, // v0.8.187 (Y1): slot 3 is `fast_gen` now; round 2b: slot 8, see the key
    last_grid_view: &Cell<(bool, u64)>, // (was-open, folder gen) — drives the open-edge/swap recenter
    last_grid_c: &Cell<usize>, // v0.8.52 (owner fix 3): the follow-recenter's current-shot memo
    // ── v0.8.178 (W4 tail): WHERE THIS STEP DECLARES A SCROLL IT WROTE ITSELF ────────────────────
    // Both recenters below write `grid-vp-y`, which is the SAME mirror the tick's panel-scroll
    // detector reads to stamp the input clock — so on the next tick the app read its own write as a
    // user panel scroll and parked the browse that caused it. This cell carries the value written,
    // and `support::panel_scroll_stamped` treats a mirror that came to rest on exactly that value as
    // ours. A real scroll lands on a DIFFERENT offset and still stamps, which is why this is an
    // expected-value memo and not a "skip the next comparison" flag. v1.0.0-rc (FIX 2026-09-07,
    // round X1 / F5): the memo carries its own age now — see `support::panel_scroll_memo_step`. This
    // dock writes `grid-vp-y` itself, so its memo has always matched on the very next tick and never
    // spends that budget; it is one rule for both panels, not two.
    grid_vp_prog: &Cell<Option<support::PanelMemo>>,
    grid_model: &slint::VecModel<FilmItem>,
    rot: &RotState,
    // 2026-10-27 (round 2b): the mode's thumbnails. "Visible only" asks for the rows on screen; the
    // window keeps its margin rows, so a scroll never shows a missing row.
    scope: support::ThumbScope,
) {
    // Immersive hides the dock but must RESTORE it as-was on exit (the owner rule): return
    // without touching was-open or the scroll mirror — grid-vp-y persists through the unmount
    // (the <=> alias stores on root), so exit re-lands exactly where the user left.
    if app.get_immersive() {
        // The hidden dock stops steering thumbnail eviction; the first tick after exit re-sets it.
        film.grid_anchor.set(None);
        return;
    }
    let open = app.get_grid_open() && len > 0;
    if !open {
        // Remember closed (a manual re-open recentres on the current shot — v0.8.62 owner
        // RULING, behaviour shipped since v0.8.50: every closed tick re-arms this cell, so the
        // open edge below fires on ANY session re-open route — edge pill, SectionChip, path
        // click all flip the one grid-open bool this step reads; boot recenters on the resume
        // shot through the same cell's (false, MAX) init. Never restore a stale scroll: "stale
        // scroll = stale context". Rig: grid_dock_reopen_recenters_on_current_shot). The pin
        // set needs no explicit clear — review_selection::step_selection's wholesale replace/clear owns the
        // residue.
        last_grid_view.set((false, last_grid_view.get().1));
        film.grid_anchor.set(None);
        return;
    }
    let cols = sync_grid_width(app);
    let edges = photo_open::pending_edges(app);
    let leading = if edges.0 { cols } else { 0 };
    // What the grid shows: the whole list, or the stretch of the Compare half on screen (`library_open::shown_span`),
    // its rows counted from that stretch's first photo (`lo`, of `shown_len` photos).
    let shown = crate::library_open::shown_span(c, len);
    let (lo, shown_len) = (shown.start, shown.len());
    let buttons = GridButtons::read(app);
    let rows = shown_len.div_ceil(cols) + usize::from(edges.0) + usize::from(edges.1);
    let virtual_h = buttons.height(rows);
    let vrows = rows as i64;
    let was_scroll = -app.get_grid_vp_y();
    app.set_grid_virtual_h(virtual_h);
    let view_h = app.get_grid_vp_h();
    if view_h <= 0.0 {
        return; // the mount tick, before the dock layout solves
    }
    // Open-edge / folder-swap (incl. re-sort) recenter: land the CURRENT shot's row mid-viewport.
    // v0.8.52 (owner fix 2): "Scroll to current" pokes this same path — filmstrip's on_film_recenter resets
    // was-open to false (the shared Rc cell), so the next tick recenters exactly like a re-open.
    // v0.8.62 (owner ruling): this open-edge recenter IS the ruled re-open behaviour — pinned by
    // the rig (grid_dock_reopen_recenters_on_current_shot); manual scrolls keep never recentring
    // (the else-if below fires only on a CURRENT-SHOT change whose row is offscreen).
    // Delete round, R3: a landing that keeps the order has already marked this generation settled
    // (`hold_grid_on_landing`), so only an open edge, a re-sort or a folder change reach this.
    let (was_open, was_gen) = last_grid_view.get();
    let was_buttons = film.grid_buttons.replace(buttons);
    let buttons_changed = buttons != was_buttons && was_open && was_gen == gen_now;
    let max_scroll = (virtual_h - view_h).max(0.);
    // At the top expose Previous. Else keep the same photo in place, respecting the new
    // scroll limit even when only Next disappears.
    if buttons_changed && was_scroll > 0. {
        let target = (was_scroll + buttons.before - was_buttons.before).clamp(0., max_scroll);
        if target != was_scroll {
            app.set_grid_vp_y(-target);
            grid_vp_prog.set(Some(support::PanelMemo::new(-target)));
        }
    }
    if !was_open || was_gen != gen_now {
        last_grid_view.set((true, gen_now));
        last_grid_c.set(c); // the follow-recenter below must not double-fire on this tick
        let row = ((c - lo + leading) / cols) as f32;
        let target = (buttons.before + GRID_PAD + row * GRID_ROW_PITCH - (view_h - GRID_CELL_H) / 2.0).clamp(0.0, max_scroll);
        app.set_grid_vp_y(-target);
        // v0.8.178 (W4 tail): OURS, not the user's — see the param
        grid_vp_prog.set(Some(support::PanelMemo::new(-target)));
    } else if last_grid_c.get() != c {
        // v0.8.52 (owner fix 3): FOLLOW a current-shot CHANGE whose row is offscreen (arrow browse,
        // the new grid Up/Down row-jumps, Home/End, sel-jump) — recenter through the same math.
        // Manual grid scrolling never moves `c`, so free-scroll browsing is untouched; an ONSCREEN
        // change (e.g. clicking a visible tile) scrolls nothing.
        last_grid_c.set(c);
        let row = ((c - lo + leading) / cols) as i64;
        let scroll_now = buttons.row_scroll(app);
        let r0 = (((scroll_now - GRID_PAD) / GRID_ROW_PITCH).floor() as i64).clamp(0, vrows - 1);
        let r1 = (((scroll_now + view_h - GRID_PAD) / GRID_ROW_PITCH).floor() as i64).clamp(0, vrows - 1);
        if row < r0 || row > r1 {
            let target = (buttons.before + GRID_PAD + row as f32 * GRID_ROW_PITCH - (view_h - GRID_CELL_H) / 2.0)
                .clamp(0.0, max_scroll);
            app.set_grid_vp_y(-target);
            // v0.8.178 (W4 tail): OURS — the browse's own recenter
            grid_vp_prog.set(Some(support::PanelMemo::new(-target)));
        }
    }
    // All virtualisation, placement and thumbnail demand below use row-relative coordinates.
    let scroll = buttons.row_scroll(app);
    let (base, live) = grid_window_drawn(scroll, view_h, app.get_under_top(), app.get_under_bottom(), vrows);
    let count = live as usize * cols;
    app.set_grid_win_y(buttons.before + GRID_PAD + base as f32 * GRID_ROW_PITCH);
    // Delete round (R42): a landing's slide, placed from the scroll this step has just settled on (R3's
    // hold has run before it), once per landing.
    // A Compare half's stretch alone: a landing there moves its tiles without a slide.
    let cells = if shown_len == len { base as usize * cols..base as usize * cols + count } else { 0..0 };
    film.slide.borrow_mut().place_grid(scroll, cols, leading, cells, len, view_h);
    // The eviction anchor for the rows the user is looking at (see `Film::grid_anchor`).
    let mid_row = (((scroll + view_h / 2.0 - GRID_PAD) / GRID_ROW_PITCH).floor() as i64).clamp(0, vrows - 1) as usize;
    film.grid_anchor.set(Some((mid_row * cols + cols / 2).saturating_sub(leading).min(shown_len - 1) + lo));

    // PIN the live window every tick (visible + margin rows): membership = "on or near the
    // user's eye in the dock" — exempt from drain_thumbs' farthest-from-anchor eviction.
    // EXTEND (not replace): review_selection::step_selection ran first and owns the wholesale semantics.
    {
        let first = (base as usize * cols).saturating_sub(leading).min(shown_len) + lo;
        let end = (base as usize * cols + count).saturating_sub(leading).min(shown_len) + lo;
        film.pinned.borrow_mut().extend(first..end);
    }

    // Key-gated refill — scroll (base), resize (count/cols), scrub art (fast_gen), cull edits
    // (sel_gen), thumb arrivals (thumb_gen), swap/re-sort (gen_now). Idle ticks are free. The
    // current-shot highlight is NOT keyed: GridThumb reads the reactive cur-idx property, so nav
    // costs nothing here. Never refill mid drag-to-compare: a window that moves or changes size
    // removes rows, and the grabbed tile could be one of them (the sel panel's !sel-dragging guard,
    // reused; key stays dirty → the deferred refill lands on the first tick after the drop).
    // v0.8.187 (Y1): the fast tier's monotonic ARRIVAL generation, replacing `cache.borrow().len()`
    // — see `step_upload_drain`'s `fast_gen` param and the filmstrip's twin note. The comment two
    // lines up still names "scrub art (cache_len)"; the quantity is the same, the key term is not.
    let fgen = fast_gen.get();
    let sgv = sel_gen.get();
    let tgen = thumb_gen.get();
    // Round 2b (re-check V-01): under "Visible only" the key also holds the first and last rows on
    // screen, unclamped — `base` stops at the folder's two ends, and `count` stops growing once the
    // window holds the whole folder, so without them a scroll there, or a taller dock over a small
    // folder (re-check Q-01), brought rows on screen that were never asked for. In the middle of a
    // large folder they move exactly when `base` does.
    // A3c (PLAN-A3 section 8, ruling 5): with the soft edge on, the rows under the title bar and the filmstrip's band
    // are on screen (blurred) and are asked for like any row in view; off, both reaches are 0 and the band is today's.
    let (seen_from, seen_h) = (scroll - app.get_under_top(), view_h + app.get_under_top() + app.get_under_bottom());
    let on_screen = if scope == support::ThumbScope::VisibleOnly {
        (
            ((seen_from - GRID_PAD) / GRID_ROW_PITCH).floor() as i64,
            ((seen_from + seen_h - GRID_PAD) / GRID_ROW_PITCH).floor() as i64,
        )
    } else {
        (0, 0)
    };
    // The first cell of the window, counted from the list's first photo (so a Compare half's stretch has its own).
    let first_cell = (base as usize * cols + lo) as i64 - leading as i64;
    let key = (first_cell, count, cols, fgen, sgv, tgen, gen_now, select_gen.get(), on_screen);
    let mut refresh_hover = buttons_changed;
    if !app.get_sel_dragging() && last_grid_key.get() != key {
        let was_key = last_grid_key.replace(key);
        let sel = select.borrow(); // v0.8.129 (W1-1)
        let cache = cache.borrow();
        let tc = film.thumbs.borrow();
        let cm_now = support::cm_bake_key(app.get_output_gamut()); // v0.8.105 (W2/W4)
        let rv = ratings.read();
        let mv = marks.read();
        let mut need_thumb: Vec<usize> = Vec::new();
        // v0.8.120 (design-sweep Y48): the dock's window, one short lock — dropped before the
        // request loop below takes `film.failed` again.
        let failed_now = failed_thumbs_in(
            &film.failed,
            gen_now,
            (0..count).filter_map(|slot| (base as usize * cols + slot).checked_sub(leading)).filter(|i| *i < shown_len).map(|i| i + lo),
        );
        // The cloud-only round: the thumbnail files found only in the cloud, as the filmstrip asks.
        let cloud_now = support::cloud_noted_in(
            &film.cloud_skipped,
            gen_now,
            shots,
            support::ReadTier::Thumb,
            (0..count).filter_map(|slot| (base as usize * cols + slot).checked_sub(leading)).filter(|i| *i < shown_len).map(|i| i + lo),
        );
        let slide = film.slide.borrow();
        let items: Vec<FilmItem> = (0..count)
            .map(|slot| {
                let row_index = base as usize * cols + slot;
                let index = row_index as i64 - leading as i64;
                if index < 0 || index >= shown_len as i64 {
                    return photo_open::pending_tile(index, len, edges);
                }
                let idx = index as usize + lo;
                let shot = &shots[idx];
                let (thumb, valid) = lookup_thumb(&tc, &cache, idx, &mut need_thumb, cm_now);
                let mk = mv.get(idx).copied().unwrap_or(0);
                let mut item = make_film_item(shot, idx, c, thumb, valid, rv.get(idx).copied().unwrap_or(0), mk, rot.delta_of(idx), plan, failed_now.contains(&idx), sel.contains(idx), cloud_now.contains(&idx));
                (item.slide_x, item.slide_y, item.arriving) = slide.grid_tile(idx); // R42: by photo, at every rebuild
                item
            })
            .collect();
        drop(slide);
        drop(cache);
        drop(tc);
        drop(sel);
        // A tile belongs to its photo (`tile_rows.rs`): the window moves by whole rows of tiles at its ends, and a
        // tile that stays is written only when what it shows changed. `was`: the model's first cell while it has these
        // columns and this list (another column count gives every cell another place, and a landing, whose list has
        // another generation, another photo: a row that would take another photo then gets a new tile; the key before
        // the first build, whose row is the least there is, shares no cell with any window).
        let was = (was_key.2 == cols && was_key.6 == gen_now && was_key.0 != i64::MIN).then_some(was_key.0);
        let moved = crate::tile_rows::move_window(crate::tile_rows::List::Grid, grid_model, was, first_cell, items);
        // A landing (a delete, a recover, a re-sort) gave tiles to photos under a pointer that may rest on one: it
        // takes its hover look in the first picture, as a tile written in place kept it (`tile_rows::hover_new_tiles`).
        // Not for another column count, where every tile was made again before `tile_rows.rs` too.
        refresh_hover |= moved.remade > 0 && was_key.6 != gen_now;
        // Demand-load through the existing pool, CENTRE-OUT from the viewport middle (the eye
        // lands mid-dock first), inside the grid's pending share (GRID_FEED_PENDING_MAX — after
        // the strip's reserve and the Selection feeder; see the const's budget note).
        let centre = scroll + view_h / 2.0;
        need_thumb.sort_by_key(|&i| {
            (GRID_PAD + ((i - lo + leading) / cols) as f32 * GRID_ROW_PITCH + GRID_CELL_H / 2.0 - centre).abs() as i64
        });
        // "Visible only" (round 2b): the rows on screen and the part-row each side that can scroll on
        // screen before this window is rebuilt — its key moves once per row pitch of scroll or of
        // dock height, at the folder's ends too (`on_screen`; review C-03, re-check V-01 and Q-01).
        if scope == support::ThumbScope::VisibleOnly {
            need_thumb.retain(|&i| {
                let top = GRID_PAD + ((i - lo + leading) / cols) as f32 * GRID_ROW_PITCH;
                top + GRID_CELL_H > seen_from - GRID_ROW_PITCH && top < seen_from + seen_h + GRID_ROW_PITCH
            });
        }
        let mut tp = film.pending.borrow_mut();
        let limit = film.sources.visible_limit(&tp, gen_now, GRID_FEED_PENDING_MAX);
        let tfail = film.failed.lock().unwrap_or_else(|e| e.into_inner());
        for idx in need_thumb {
            if !tfail.contains(&(gen_now, idx)) && !cloud_now.contains(&idx) && !film.defer_requests.get() {
                feed_visible_thumb(thumb_req, &mut tp, idx, gen_now, rot.delta_of(idx), limit);
            }
        }
    }
    // A newly visible button can be under a resting pointer without changing the photo model.
    if refresh_hover {
        if let Some(area) = grid_dock_area(app) {
            crate::tile_rows::hover_new_tiles(app.window(), area);
        }
    }
}

#[allow(clippy::type_complexity)]
pub(crate) fn release_unrefreshed_grid(grid_refreshes: bool,
    grid_model: &slint::VecModel<FilmItem>, last_grid_key: &Cell<(i64, usize, usize, u64, u64, u64, u64, u64, (i64, i64))>) {
    use slint::Model;
    if !grid_refreshes && grid_model.row_count() > 0 {
        grid_model.set_vec(Vec::new());
        last_grid_key.set(GRID_KEY_UNBUILT);
    }
}

/// The whole-folder feeder's share of the thumbnail queue: it asks only while fewer than this many
/// thumbnails are pending. Its jobs are speculative, so they run below normal priority behind every
/// tile a photographer is looking at (round 3a), and the tiles on screen fill the queue up to
/// `THUMB_PENDING_MAX` (48).
///
/// THE SHARE IS THE WIDTH the speed setting gives the ordinary thumbnail workers (`thumb_width`), so
/// the pass keeps them all at work (27 November 2026, the owner on the PNG thumbnail report: "build 1,
/// 2 and 3"; the main session's answer the same night: the share follows the width). Never below
/// [`WHOLE_FOLDER_PENDING_FLOOR`] (the share before the pool followed the speed setting), and always
/// below the frost feeder's [`FROST_FEED_PENDING_MAX`], so the frost feeder keeps a slot of its own
/// and the strip keeps the 16 the frost reservation leaves it. On a machine whose width is above that
/// (more than 32 logical cores at Performance), the pass makes 31 at once: a bound of the queue's
/// partition, not of the machine.
pub(crate) fn whole_folder_share(width: usize) -> usize {
    width.clamp(WHOLE_FOLDER_PENDING_FLOOR, FROST_FEED_PENDING_MAX - 1)
}

/// The whole-folder share's floor ([`whole_folder_share`]).
pub(crate) const WHOLE_FOLDER_PENDING_FLOOR: usize = 8;

/// Does tile `idx` need a (re-)bake for the live CM destination — i.e. is it missing from the cache,
/// or present but baked for a different one? v0.8.105 (W2/W4): the request paths that go through
/// [`lookup_thumb`] get this for free (it catalogues stale entries into `need_thumb`), but the
/// Selection PANEL's demand feeder is its own request path with its own containment test — and a
/// bare `contains_key` would leave the panel's tiles showing the previous gamut's colours forever,
/// since its grid rebuild deliberately drops the catalogue.
pub(crate) fn thumb_needs_bake(tc: &ThumbCache, idx: usize, cm_now: u64) -> bool {
    tc.get(&idx).is_none_or(|(_, cm)| *cm != cm_now)
}

/// v0.8.106 (Round-A final check): the STAGE's G1 instant stand-in tile — `idx`'s cached thumbnail,
/// but only when it is baked for the LIVE CM destination.
///
/// Two consumers of the thumb cache, two deliberately different answers about a stale-baked tile.
/// [`lookup_thumb`] SHOWS one: a 256 px filmstrip / Selection tile in the previous gamut's colours is
/// recognisably the right photograph, which is what culling needs, and the alternative (v0.8.104's)
/// was blanking the app's primary view for seconds. The STAGE cannot take that trade. Before W2 let
/// thumbs survive a gamut switch, `step_display`'s stand-in could only ever fire on a fresh tile;
/// afterwards it fires on stale ones too, and there it would REPLACE a held sharp frame with a 256 px
/// thumb upscaled to full stage size, wearing the old gamut, with `photo-ready` false — so zoom, 1:1
/// and the cull gates go briefly dead. That is strictly worse than the pre-W2 behaviour at the same
/// instant, which was to hold the sharp frame under the stale scrim. So: stale ⇒ no stand-in, hold.
/// The correct bake lands within a tick or two (`drain_thumbs` overwrites in place) and the ordinary
/// path presents it. A MISSING tile also reads as "needs bake" — the pre-existing `None`, unchanged.
///
/// FALSIFIER (L28): drop the [`thumb_needs_bake`] gate (i.e. return the tile whenever it is cached)
/// and row (7) of `thumb_drain_tests::drain_drops_a_thumb_baked_for_another_gamut_and_a_switch_
/// re_bakes_without_blanking` fails on the stale tile while the live-baked and missing rows still
/// pass — which is exactly the asymmetry the bug had.
pub(crate) fn standin_thumb(
    tc: &ThumbCache,
    idx: usize,
    cm_now: u64,
) -> Option<slint::Image> {
    if thumb_needs_bake(tc, idx, cm_now) {
        return None;
    }
    tc.get(&idx).map(|(img, _)| img.clone())
}

/// Thumbnail for a tile (filmstrip / Selection): the persistent RAM thumbnail if decoded, else the
/// fast-scrub frame as a stopgap (queuing a thumbnail decode via `need_thumb`), else a blank+invalid.
/// Shared by filmstrip::step_filmstrip + review_selection::step_selection so the fallback rule stays identical.
///
/// v0.8.105 (W2/W4): a cached tile whose bake key is no longer the live one is STILL SHOWN — and
/// re-requested in the same breath. The alternative, shipped in v0.8.104, was to empty the cache on
/// every output-gamut switch, which blanked every tile in the filmstrip AND the Selection grid to
/// the "…" placeholder and re-decoded the lot (208 ms JPEG / 304–434 ms HEIC per tile) while the
/// user waited, in the app's primary culling view. Showing the previous gamut's colours for the
/// second or two the re-bake takes is the smaller error by a wide margin: the tile is recognisably
/// the right photograph, which is what culling needs, and it is replaced the moment the correct bake
/// lands (`drain_thumbs` overwrites in place).
pub(crate) fn feed_visible_thumb(
    tx: &Sender<support::ThumbReq>, pending: &mut HashSet<usize>,
    idx: usize, gen: u64, delta: u8, limit: usize,
) {
    if pending.contains(&idx) {
        send_or_rollback(tx, support::ThumbReq::promote(idx, gen, delta), ReqLane::Thumb, || {});
        // 2026-10-25 (round 3 step a): the queue's promotion cannot reach a job that has already
        // left the queue; this raises that one to normal priority, or has it start at normal if
        // its worker has not registered it yet (`prep_priority`).
        prep_priority::PREP.promote_thumb(idx, gen, delta);
    } else if pending.len() < limit && pending.insert(idx) {
        send_or_rollback(tx, support::ThumbReq::explicit(idx, gen, delta), ReqLane::Thumb, || { pending.remove(&idx); });
    }
}

pub(crate) fn lookup_thumb(
    tc: &ThumbCache,
    cache: &FastCache,
    idx: usize,
    need_thumb: &mut Vec<usize>,
    cm_now: u64, // the LIVE CM destination — an entry baked for another one is stale-but-showable
) -> (slint::Image, bool) {
    match tc.get(&idx) {
        Some((img, cm)) => {
            if *cm != cm_now {
                need_thumb.push(idx); // re-bake it; keep showing this one until that lands
            }
            (img.clone(), true)
        }
        None => {
            need_thumb.push(idx);
            match cache.get(&idx) {
                Some(e) => (e.img.clone(), true),
                None => (slint::Image::default(), false),
            }
        }
    }
}

/// Build the Slint `FilmItem` for tile `idx` (shared by the filmstrip + Selection grid). `c` = the
/// current shot, `mk` = the shot's mark bits, `rating` its rating (the caller passes the value it
/// already has). Keeps the two identical struct literals in one place.
pub(crate) fn make_film_item(
    shot: &Shot,
    idx: usize,
    c: usize,
    thumb: slint::Image,
    valid: bool,
    rating: i32,
    mk: u8,
    rot_delta: u8, // v0.8.0: manual quarter-turn delta (0..3) → the SelTile rotation badge
    plan: &falcon_decode::TileNumberPlan, // v0.8.85: the folder-aware number-chip plan
    // v0.8.120 (design-sweep Y48): this shot's THUMBNAIL decode failed this folder generation
    // (`film.failed`). Passed in rather than looked up here so the three callers each take the
    // lock ONCE for their whole window instead of once per tile.
    failed: bool,
    // v0.8.129 (W1-1): this shot is in the transient SelectSet. Passed in for the same reason as
    // `failed` — the caller answers it once per window from a set it already borrowed. THIS FN IS
    // THE ONLY PRODUCTION WRITER of FilmItem.selected, so the filmstrip, the grid dock and the
    // Review panel cannot disagree about what is selected.
    selected: bool,
    // 2026-10-28 (the cloud-only round, owner answer 1): this shot's thumbnail file was found only in
    // the cloud this folder (`film.cloud_skipped`). Passed in for the same reason as `failed`.
    cloud: bool,
) -> FilmItem {
    FilmItem {
        pending: false,
        divider_before: false,
        divider_name: slint::SharedString::default(),
        folder: slint::SharedString::default(), // the Review panel sets it: over the Library (`roll_review.rs`), and in the photo view over a list of several folders (`review_selection.rs`, the owner's 3B)
        thumb,
        // v0.8.57 (owner rider): tile_number_label = frame_number + the never-empty fallback
        // (first-5 + "…" for digitless stems) — ONE source, so the filmstrip/grid/Selection
        // tiles inherit it uniformly (a digitless export rendered a BLANK chip). v0.8.85: the
        // folder-aware plan picks the column that actually VARIES across neighbours (e.g.
        // `10001_v1_2048` shows 10001/10002/…, not the constant 2048); a stem with no plan entry
        // falls back byte-identically to the folder-blind tile_number_label.
        number: falcon_decode::tile_number_label_planned(&shot.seq_stem(), plan).into(),
        name: shot.name.as_str().into(),
        badge: shot.badge_label().into(),
        current: idx == c,
        valid,
        unsupported: shot.is_unsupported(),
        rating,
        flag: mk & MARK_FLAG != 0,
        reject: mk & MARK_REJECT != 0,
        idx: idx as i32,
        rot: (rot_delta & 3) as i32,
        // v0.8.120 (Y48): a VALID tile is never "failed" on screen — a later retry that lands wins
        // over a stale latch entry, so the surfaces read one fact, not two.
        failed: failed && !valid,
        selected, // v0.8.129 (W1-1)
        // The cloud-only round: a landed picture (Falcon's thumbnail, or the stage's frame standing
        // in) always wins, and a real failure keeps its broken-image mark.
        cloud: cloud && !valid && !failed,
        // Delete round (R42): no slide here. The strip and the grid put a slide's offsets on after this.
        slide_x: 0.0,
        slide_y: 0.0,
        arriving: false,
    }
}

/// v0.8.120 (design-sweep Y48): the per-window snapshot of the thumbnail-failure latch. Takes the
/// lock once and answers for the whole tile window, so a rebuild of ~30 cells is one short lock
/// rather than 30. Keys are `(generation, idx)` — a folder swap bumps the generation, so a stale
/// entry can never mark a NEW folder's tile (the same construction the request path relies on).
pub(crate) fn failed_thumbs_in(
    failed: &Mutex<HashSet<(u64, usize)>>,
    gen_now: u64,
    idxs: impl Iterator<Item = usize>,
) -> HashSet<usize> {
    let f = failed.lock().unwrap_or_else(|e| e.into_inner());
    idxs.filter(|i| f.contains(&(gen_now, *i))).collect()
}

// ─────────────────────────────────────────────────────────────────────────────
// v0.8.50 (G1, the grid batch): the folder-grid dock engine — filmstrip::step_filmstrip's
// audited window pattern rotated 90°. The dock's Flickable viewport is the
// VIRTUAL total height; only a small live window of GridThumbs exists, positioned
// by ONE grid-win-y property and reused via set_row_data. Mechanism proven by the
// G0 spike (branch spike-gridvirt, release-measured: 176k-px viewport, 6000
// virtual shots, 0 coverage failures across full-range 600 px/tick sweeps,
// resets=1, avg step ~80µs, idle <1µs).
// ─────────────────────────────────────────────────────────────────────────────

/// Grid tile geometry — the FILMSTRIP pitch (120px thumb + 8px gap), stacked at 80px + 8px rows.
pub(crate) const GRID_CELL_W: f32 = 120.0;
pub(crate) const GRID_CELL_H: f32 = 80.0;
pub(crate) const GRID_GAP: f32 = 8.0;
pub(crate) const GRID_COL_PITCH: f32 = GRID_CELL_W + GRID_GAP; // 128 — mirrors the .slint x math
pub(crate) const GRID_ROW_PITCH: f32 = GRID_CELL_H + GRID_GAP; // 88 — mirrors the .slint y math
pub(crate) const GRID_PAD: f32 = 8.0; // dock inner padding (top + sides)

/// Buttons reserve pixels outside the regular rows. Only unfinished photo batches occupy
/// extra cells. The slide and recovered-photo marker use the same coordinates as the grid.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct GridButtons {
    before: f32,
    after: f32,
}

impl GridButtons {
    fn read(app: &MainWindow) -> Self {
        let pitch = app.get_grid_folder_pitch();
        Self {
            before: if app.get_previous_folder() { pitch } else { 0. },
            after: if app.get_next_folder() { pitch } else { 0. },
        }
    }

    fn height(self, rows: usize) -> f32 {
        GRID_PAD + self.before + rows as f32 * GRID_ROW_PITCH + self.after
    }

    pub(crate) fn row_scroll(self, app: &MainWindow) -> f32 {
        (-app.get_grid_vp_y()).max(0.) - self.before
    }
}

/// Rows of live-window margin above/below the visible span — rendered, pinned AND requested
/// (the Review panel's `review_rows::MARGIN_ROWS` discipline: decode lead for wheel-speed scrolling, ±1-row mapping slack).
pub(crate) const GRID_MARGIN_ROWS: i64 = 2;

/// Columns that fit the LIVE dock width (never hardcoded — the G2 splitter varies the width):
/// usable = width − 2·pad; a column costs CELL_W plus a GAP between columns ⇒
/// cols = ⌊(usable + gap) / col-pitch⌋, floored at 1. The default 392px dock ⇒ exactly 3.
pub(crate) fn grid_cols_for_width(dock_w: f32) -> usize {
    ((((dock_w - 2.0 * GRID_PAD + GRID_GAP) / GRID_COL_PITCH).floor() as i64).max(1)) as usize
}

/// Whole columns, at least two. Three may use up to 40% of the logical window;
/// wider grids retain the one-third cap. A fit never changes the user's preferred width.
/// The splitter's Slint expression mirrors this rule for immediate drag feedback.
pub(crate) fn grid_snap_width(desired_w: f32, win_w: f32) -> f32 {
    let three_col_min_window = (3.0 * GRID_COL_PITCH + GRID_PAD) / 0.4;
    let cap = (((win_w / 3.0 - GRID_PAD) / GRID_COL_PITCH).floor() as i64)
        .max(if win_w >= three_col_min_window { 3 } else { 2 });
    let cols = (((desired_w - GRID_PAD) / GRID_COL_PITCH).round() as i64).clamp(2, cap);
    cols as f32 * GRID_COL_PITCH + GRID_PAD
}

/// Fit the dock and publish its column count before laying out the rows.
pub(crate) fn sync_grid_width(app: &MainWindow) -> usize {
    // Read root.width, like the splitter: dock + stage can disagree while mounting or resizing.
    // Re-fit from the preference every time, so a temporary reduction is reversible.
    let win_w = app.get_grid_window_w();
    let dock_w = app.get_grid_dock_w();
    let snapped = grid_snap_width(app.get_grid_preferred_w(), win_w);
    if (snapped - dock_w).abs() > 0.5 {
        app.set_grid_dock_w(snapped);
    }
    let cols = grid_cols_for_width(snapped);
    app.set_grid_cols(cols as i32);
    cols
}

/// The live-row window for a scroll position: (base row, live row count). `live` covers the
/// viewport plus GRID_MARGIN_ROWS each side (min 2, never more rows than exist); `base` clamps
/// so the window stays inside [0, vrows). Pure → unit-tested (top edge, bottom edge, coverage).
pub(crate) fn grid_window(scroll: f32, view_h: f32, vrows: i64, margin: i64) -> (i64, i64) {
    let vrows = vrows.max(1);
    let live = ((view_h / GRID_ROW_PITCH).ceil() as i64 + 1 + 2 * margin).max(2).min(vrows);
    let base = (((scroll - GRID_PAD) / GRID_ROW_PITCH).floor() as i64 - margin).clamp(0, (vrows - live).max(0));
    (base, live)
}

/// A3e (RULINGS-A3 row 8): the live-row window counted from what is DRAWN. With the soft edge on, the dock's rows
/// also show under the title bar (`under_top`) and under the filmstrip's band (`under_bottom`), so the drawn span is
/// the viewport plus those two reaches, and the margin of [`GRID_MARGIN_ROWS`] lies beyond it; off, both are 0 and the
/// window is today's [`grid_window`] exactly.
pub(crate) fn grid_window_drawn(scroll: f32, view_h: f32, under_top: f32, under_bottom: f32, vrows: i64) -> (i64, i64) {
    grid_window(scroll - under_top, view_h + under_top + under_bottom, vrows, GRID_MARGIN_ROWS)
}

/// v0.8.104 (Round-A C2): the OUTPUT-GAMUT sweep for the thumbnail tier — the film-tier twin of
/// `drop_developed_caches`, which by design touches only fast/detail/roi/l2.
///
/// Thumbs used to be exempt because they were colour-UNMANAGED: the filmstrip and the Selection grid
/// blitted source-gamut bytes straight to the screen while the stage two inches away was correctly
/// converted, permanently, in the app's primary culling view. Now that the worker bakes them into the
/// output gamut, every cached thumb is gamut-DEPENDENT and has to be re-baked on a switch.
///
/// v0.8.105 (W2/W4) CHANGES HOW. v0.8.104 cleared the cache wholesale, which cost two things it did
/// not measure:
///   * **the view.** `lookup_thumb`'s only fallback is the fast cache, which `drop_developed_caches`
///     empties on the very same line — so every tile in the strip AND the Selection grid fell to the
///     invalid "…" placeholder and re-decoded at 208 ms (JPEG) / 304–434 ms (HEIC) apiece, plus a
///     fresh `shot_source_gamut` file probe each, on the app's heaviest single action.
///   * **the frost bound.** `frost` is deliberately NOT cleared (the mip is derived from the
///     UNTRANSFORMED decode — parity with the fast tier's own `downscale_rgba` of source-gamut
///     pixels — so it is gamut-independent, and re-clearing it would force the ~29.5 ms whole-frame
///     downscale back onto the next fast decode for no colour benefit). But its ONLY bound is
///     `drain_thumbs` mirroring thumb-cache evictions 1:1, and that loop iterates `thumbs`' keys —
///     so every mip whose index did not re-enter the cache became unevictable: up to ~40 MB stranded
///     per switch, repeatable.
///     So the sweep no longer touches `thumbs`. The cached tiles keep their bake keys, `lookup_thumb`
///     SHOWS them while re-requesting (a couple of seconds of the previous gamut's colours instead of a
///     blank strip — the honest trade), `drain_thumbs` overwrites each one as its correct bake lands,
///     and the map's keys survive, so the 1:1 mirror is intact by construction. What must still happen
///     here: drop the in-flight dedup set so every visible cell may be re-requested at once, and bump
///     the arrival generation so the strip/grid rebuild keys fire and ASK.
///
/// v0.8.106 (Round-A final check) — WHO MAY SHOW A STALE-BAKED TILE, since thumbs now survive this
/// sweep. Two consumers, two answers, and they are deliberately different:
///   * the FILMSTRIP + Selection GRID (`lookup_thumb`) SHOW it. A 256 px culling tile in the
///     previous gamut's colours is recognisably the right photograph, which is what culling needs,
///     and the alternative is blanking the primary view for seconds.
///   * the STAGE stand-in (`step_display`'s G1 path) DOES NOT. There the tile would be upscaled to
///     full stage size and would REPLACE a held sharp frame, with `photo-ready` false (zoom / 1:1 /
///     cull gates briefly dead) — a worse stage than the pre-W2 behaviour, which held the sharp
///     frame under the stale scrim. It is gated on [`thumb_needs_bake`]: stale ⇒ no stand-in.
///     The invariant to preserve if this sweep ever changes again: anything that presents a cached
///     thumbnail AT STAGE SIZE must consult the bake key; tile-sized consumers need not.
pub(crate) fn regamut_invalidate_thumbs(
    thumb_pending: &RefCell<HashSet<usize>>,
    thumb_gen: &Cell<u64>,
) {
    thumb_pending.borrow_mut().clear();
    thumb_gen.set(thumb_gen.get().wrapping_add(1));
}

#[cfg(test)]
#[path = "folder_grid_tests.rs"]
mod tests;

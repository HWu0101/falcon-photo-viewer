//! The window's frosted backdrop, fullscreen line ink and glass trial lifecycle.
//!
//! `State` owns the backdrop cells, the late trial handle and the frame caches.
//! `wire` boots the trial and delegates its callbacks at the original startup site.
//! `frame` runs the backdrop, line ink and trial steps in the timer. `RendererBridge`
//! runs the glass work at the render notifier and surface-present observer sites.
//!
//! Readable by others: `backdrop_key` supplies the handle for the early folder and
//! rotation resets and adaptive resolution. Use `invalidate_backdrop` for writes, or
//! `Shared::invalidate_glass_backdrop`, which passes this state's own key.
//! `backdrop_sink` supplies the render drain's publish inputs. `backdrop_inflight`
//! is the timer's liveness check. `rebuilds` supplies the performance log's counter,
//! which `take_backdrop_rebuilds` reads and resets on the log cadence. The Library's roll
//! (`roll_view.rs`) frosts its tiles through `OwnMips`, `OwnPicture`, `Behind` and `BehindTile`,
//! and `frost_mip_for_display` makes a shown photo's frost source for the backdrop builder
//! (`backdrop.rs`) and the fullscreen line (`glass_line.rs`).
use crate::review_rows::{SEL_COL_GAP, SEL_GRID_PAD_TOP, SEL_GRID_PAD_X, SEL_ROW_GAP};

use crate::*;
use std::cell::OnceCell;

pub(crate) struct State {
    blur_key: Rc<RefCell<tick::BackdropKey>>,
    // v0.8.128 (P1): the async backdrop's in-flight latch.
    bd_inflight: Rc<Cell<bool>>,
    backdrop_rebuilds: Rc<Cell<u32>>,
    trial: OnceCell<Rc<RefCell<glass_trial::Glass>>>,
    local: OnceCell<Local>,
}

struct Local {
    blur_split_at: Cell<Instant>,
    line_ink_t: RefCell<glass_line::LineInk>,
    /// What the Library draws behind a surface of the old frost (`fill_behind`), refilled in place each frame.
    behind: RefCell<Behind>,
}

impl State {
    pub(crate) fn new() -> Self {
        let blur_key = Rc::new(RefCell::new(tick::BackdropKey::default()));
        // v0.8.128 (SEL-LAG P1): the frosted backdrop's upload is ASYNC now (it goes through the U1
        // upload thread like every other texture), so the rebuild gate needs two more pieces of state:
        // `bd_inflight` = one canvas at a time, and `bd_pending` = the key of the canvas in flight,
        // promoted into `blur_key` only when the staged texture actually lands. See
        // `render_upload::BackdropSink` for why the key may not be stamped at submit time.
        let bd_inflight = Rc::new(Cell::new(false));
        // Frosted-backdrop rebuilds since the last perf log — P5 observability for the scrub-gate (P1).
        let backdrop_rebuilds = Rc::new(Cell::new(0u32));
        Self { blur_key, bd_inflight, backdrop_rebuilds, trial: OnceCell::new(), local: OnceCell::new() }
    }

    pub(crate) fn seed_frame(&self, blur_split_at: Cell<Instant>) {
        let line_ink_t = RefCell::new(glass_line::LineInk::default()); // glass trial, brief 6: CHECK's ink
        assert!(self
            .local
            .set(Local { blur_split_at, line_ink_t, behind: RefCell::default() })
            .is_ok());
    }

    pub(crate) fn backdrop_key(&self) -> &Rc<RefCell<tick::BackdropKey>> {
        &self.blur_key
    }

    pub(crate) fn backdrop_inflight(&self) -> bool {
        self.bd_inflight.get()
    }

    pub(crate) fn rebuilds(&self) -> &Cell<u32> {
        &self.backdrop_rebuilds
    }

    pub(crate) fn backdrop_sink<'a>(&'a self, app: &'a MainWindow) -> render_upload::BackdropSink<'a> {
        let bk_t = &self.blur_key;
        let bd_inflight_t = &self.bd_inflight;
        let backdrop_rebuilds_t = &self.backdrop_rebuilds;
        render_upload::BackdropSink {
            app,
            key: bk_t,
            inflight: bd_inflight_t,
            rebuilds: backdrop_rebuilds_t,
        }
    }
}

impl Shared {
    pub(crate) fn invalidate_glass_backdrop(&self) {
        invalidate_backdrop(self.glass.backdrop_key());
    }
}

pub(crate) fn invalidate_backdrop(blur_key: &RefCell<tick::BackdropKey>) {
    blur_key.borrow_mut().invalidate();
}

pub(crate) fn take_backdrop_rebuilds(backdrop_rebuilds: &Cell<u32>) -> u32 {
    backdrop_rebuilds.replace(0)
}

pub(crate) fn wire(
    app: &MainWindow,
    shared: &Shared,
    judge_input_at: Rc<Cell<Option<Instant>>>,
) -> Rc<RefCell<glass_trial::Glass>> {
    // Glass trial (Settings → DEVELOPER): its values, rows and callbacks; nothing on the GPU until the
    // switch is on and a panel needs its glass.
    let glass_t = glass_trial::Glass::boot(app);
    #[cfg(windows)]
    scroll_trace::install(app, glass_t.clone(), shared.thumbnails.film.strip_drawn.clone());
    // The judge reads actual input to this window at frame start. Focus, resize and bare pointer motion
    // also wake the tick; a change of photo moves the browsing clock. Neither identifies this input.
    glass_t.borrow_mut().set_input_clock(judge_input_at);
    assert!(shared.glass.trial.set(glass_t.clone()).is_ok());
    glass_t
}

pub(crate) struct RendererBridge {
    glass_n: Rc<RefCell<glass_trial::Glass>>,
    gpu_glass: Rc<RefCell<Option<Gpu>>>,
}

impl RendererBridge {
    pub(crate) fn capture(shared: &Shared) -> Self {
        let glass_t = shared.glass.trial.get().unwrap();
        let glass_n = glass_t.clone();
        let gpu_glass = shared.render.cells.gpu_store.clone();
        Self { glass_n, gpu_glass }
    }

    pub(crate) fn observe_present(&self, app: &MainWindow, boot_t: Instant, pre_main_ms: u64) {
        let glass_n = &self.glass_n;
        // Frame diagnostics complete after the actual surface present, with weak owners.
        let (frame_app, frame_glass) = (app.as_weak(), Rc::downgrade(glass_n));
        let startup_presents = RefCell::new(glass_startup::Presents::new(i_slint_renderer_femtovg::frame_trace::interval()));
        i_slint_renderer_femtovg::frame_trace::set_observer(move |frame| {
            let Some(app) = frame_app.upgrade() else { return };
            if i_slint_renderer_femtovg::frame_trace::key(app.window()) != frame.window { return; }
            // The recorder for late pictures and the frame profile's gap: this picture's real present time, and
            // when it was first asked for.
            if let Some(at) = frame.presented_at.filter(|_| frame.presented) {
                crate::zoom_trace::presented(frame.id, at);
                late_frames::presented(late_frames::Presented {
                    at, wanted_at: frame.requested_at, animating: app.window().has_active_animations(),
                });
            }
            // The actual present time is already recorded before any diagnostic logging.
            let full = frame_glass.upgrade().and_then(|g| g.try_borrow().ok().and_then(|g| g.full_glass_frame()));
            for line in startup_presents.borrow_mut().observe(frame, full, boot_t, pre_main_ms, i_slint_renderer_femtovg::frame_trace::interval()) {
                log_event(&line);
            }
            #[cfg(windows)]
            scroll_trace::frame(&app.as_weak(), frame);
            if let Some(glass) = frame_glass.upgrade() {
                if let Ok(mut glass) = glass.try_borrow_mut() {
                    if frame.presented && frame.presented_at.is_some() && full == Some(frame.id) { glass.startup_presented(); }
                    glass.completed_frame(frame);
                }
            }
        });
    }

    /// LGLASS: the soft edge's switch for this frame, before the Library's roll reads the reach (`window_render::
    /// before_drawing`); nothing while the glass trial is off.
    pub(crate) fn edge_switch(&self, a: &MainWindow) {
        if let Ok(g) = self.glass_n.try_borrow() {
            if g.values.on {
                g.edge_switch(a);
            }
        }
    }

    pub(crate) fn before_render(&self, a: &MainWindow) {
        let glass_n = &self.glass_n;
        let gpu_glass = &self.gpu_glass;
        // Glass trial, stage 5b: the window's rounded corners as the renderer's erase while the new glass
        // is chosen (one property read a frame; with legacy blur `winroot` clips them as before).
        glass_trial::window_corners(a);
        // Glass trial: draw the panels' glass when something it depends on changed (a bool
        // check and nothing else while the switch is off).
        if let Ok(mut g) = glass_n.try_borrow_mut() {
            if g.values.on {
                let dq = gpu_glass.borrow().clone();
                g.before_render(a, dq);
            }
        }
    }

    pub(crate) fn after_render(&self, aw_frame: &slint::Weak<MainWindow>) {
        let glass_n = &self.glass_n;
        // Glass trial (while its switch is on): the backdrop's frame end and, only while Diagnostic logging is on (the
        // timestamp ring exists only then), the frame's end timestamp and its read-back.
        if let (Ok(mut g), Some(a)) = (glass_n.try_borrow_mut(), aw_frame.upgrade()) {
            g.after_render(&a);
        }
    }
}

pub(crate) enum Step {
    Backdrop { current: usize },
    LineInk { current: usize },
    Trial { now: Instant },
}

pub(crate) fn frame(frame: &Frame<'_>, step: Step) {
    match step {
        Step::Backdrop { current } => submit_backdrop(frame, current),
        Step::LineInk { current } => line_ink(frame, current),
        Step::Trial { now } => trial_tick(frame, now),
    }
}

fn submit_backdrop(frame: &Frame<'_>, c: usize) {
    let app = frame.app;
    let shared = frame.shared;
    let scr_t = &shared.navigation.scrubbing;
    let film_dragging_t = &shared.filmstrip.film_dragging;
    let compare_t = &shared.comparison.compare;
    let cmp_a_idx_t = &shared.comparison.cmp_a_idx;
    let cmp_b_idx_t = &shared.comparison.cmp_b_idx;
    let gpu_t = &shared.render.cells.gpu_store;
    let fast_t = &shared.thumbnails.fast;
    let bk_t = &shared.glass.blur_key;
    let upload_job_tx = &shared.render.cells.upload_job_tx;
    let bd_inflight_t = &shared.glass.bd_inflight;
    let rot_t = &shared.photos.rot; // v0.8.0: the tick's rotation-state handle
    let meta_t = &shared.photos.meta;
    let film_t = &shared.thumbnails.film;
    let frost_thumb_t = &shared.render.cells.frost_thumb;
    let blur_split_at = &shared.glass.local.get().unwrap().blur_split_at;
    let busy = *scr_t.borrow() || film_dragging_t.get();
    // The old frost over the Library: what the roll draws behind its surface, as data (`fill_behind`; empty, at the cost
    // of a few property reads, whenever no such surface shows there with legacy blur).
    let mut behind = shared.glass.local.get().unwrap().behind.borrow_mut();
    fill_behind(app, &shared.library.roll, busy, &mut behind);
    // 8-backdrop) frosted backdrop (see `step_blur_backdrop`) — serves ONLY the hover-glass floating
    // panels' idle frost since W2 (the glass mode is retired); the blur_key check inside makes
    // it a no-op except when the stage actually changed, and the scrub-gate (`busy`) freezes it
    // during a scrub/strip-drag — a stale frost behind the gray tint is imperceptible.
    step_blur_backdrop(
        app,
        c,
        busy,
        compare_t.get(),
        cmp_a_idx_t.get(),
        cmp_b_idx_t.get(),
        gpu_t,
        &fast_t.cache,
        bk_t,
        // v0.8.128 (SEL-LAG P1): the submit side. `backdrop_rebuilds` moved to the DRAIN — it
        // counts backdrops PUBLISHED, and a submit is not yet a publish.
        upload_job_tx,
        bd_inflight_t,
        rot_t,
        &meta_t.shot_gamut, // v0.8.105 (W1): per-shot source gamut memo → the backdrop's transform
        &film_t.frost, // v0.8.116 (R1): the parked thumb mips — the fallback when a shot has no fast frame
        frost_thumb_t.load(Ordering::Relaxed), // v0.8.117 (RULED): …and the dev toggle that governs them
        &behind, // what the Library draws behind (above); empty in the photo view
        blur_split_at, // v0.8.150 (J1): the `blurprof:` split line's ≤1 Hz rate limiter
    );
}

/// THE OLD FROST OVER THE LIBRARY (legacy blur): `behind` gets what the roll draws behind a surface of the old frost
/// (`RollView::frost_behind`), for `step_blur_backdrop`, only while such a surface SHOWS over the Library with
/// legacy blur: a menu that owns the frost (`menu_backdrop_active`: a roll tile's or a Review tile's menu, the Sort
/// menus; with its crop, `frost_region`, only the tiles that cross it) or Settings' Language list (the whole
/// canvas). Not on `blur-sampler-mounted` alone: the photo view's panels left open stay mounted, and unseen, over the
/// Library, and the roll's tiles in the blur key would then compose and upload a frost nobody sees at every step of a
/// scroll. Otherwise `behind` stays empty, and a frame pays these few property reads; with the new glass, always.
pub(crate) fn fill_behind(app: &MainWindow, roll: &RefCell<roll_view::RollView>, busy: bool, behind: &mut Behind) {
    behind.clear();
    if busy || !app.get_library_mounted() || app.get_glass_on() {
        return;
    }
    let menu = menu_backdrop_active(app);
    if !menu && !app.get_language_menu_open() {
        return;
    }
    let canvas = crate::backdrop::Rect::new(0., 0., app.get_stage_w() + app.get_stage_x(), app.get_stage_h() + app.get_film_band());
    let Some(region) = frost_region(app, menu, canvas) else { return }; // the menu's layout is not there yet
    if let Ok(mut roll) = roll.try_borrow_mut() {
        roll.frost_behind(app, region, behind);
    }
}

fn line_ink(frame: &Frame<'_>, c: usize) {
    let app = frame.app;
    let shared = frame.shared;
    let fast_t = &shared.thumbnails.fast;
    let film_t = &shared.thumbnails.film;
    let meta_t = &shared.photos.meta;
    let rot_t = &shared.photos.rot;
    let line_ink_t = &shared.glass.local.get().unwrap().line_ink_t;
    // Glass trial, brief 6: the fullscreen line's CHECK ink (FLIP-EACH). After the display step (the
    // photo) and the selection step (`cur-in-selection`), so both land in the frame they change.
    glass_line::step_line_ink(app, c, &fast_t.cache, &film_t.frost, &meta_t.shot_gamut, rot_t, line_ink_t);
}

fn trial_tick(frame: &Frame<'_>, now: Instant) {
    let app = frame.app;
    let glass_tick = frame.shared.glass.trial.get().unwrap();
    // 9b-bis) the glass trial's performance window (its own log; nothing while the switch is off).
    if let Ok(mut g) = glass_tick.try_borrow_mut() {
        g.on_tick(app, now);
    }
}

/// The speed mode in use this tick (`browse_limits::frame_verdict`'s mode in effect), handed to the glass: while nothing
/// is picked by hand on the Glass quality switch its level follows the mode (`glass_trial::Glass::follow_mode`).
pub(crate) fn follow_mode(frame: &Frame<'_>, mode: u8) {
    if let Some(mut glass) = frame.shared.glass.trial.get().and_then(|glass| glass.try_borrow_mut().ok()) {
        glass.follow_mode(frame.app, mode);
    }
}

pub(crate) fn governor_summary(glass_end: &RefCell<glass_trial::Glass>) {
    // The frame-rate judge's summary (only while Diagnostic logging is on).
    if let Ok(g) = glass_end.try_borrow() {
        g.governor_summary();
    }
}

/// 8-backdrop) frosted backdrop: rebuild the blurred stage mini-render when the shot or image geometry
/// (resize / zoom / pan) changes, bucketed to ~8 px so a drag doesn't re-upload every frame. Skipped
/// while `busy` (an active scrub / filmstrip drag).
/// The busy-skip is the v0.3.19 fix for the v0.3.18 regression: re-enabling the blur in the default
/// opaque theme (for the hover-glass panels) meant the shot index `c` — part of the key, UNQUANTIZED —
/// changed every frame during a scrub, so `stage_blur` + the upload ran per frame, competing with
/// fast-tier decode uploads on a shared-bus iGPU. The hover-glass panels are translucent idle-glass
/// during a scrub, so a frozen (last-settled) backdrop is imperceptible; the key-check rebuilds ONCE on
/// settle. (Pan/zoom is already softened by the 8 px geometry buckets, so it isn't gated on `busy`.)
///
/// ── v0.8.128 (SEL-LAG P1): THIS STEP NO LONGER UPLOADS ──────────────────────────────────────────
/// It was the last tick-side `upload_texture` in the app, and the 07-29 diagnosis measured what that
/// cost: ticks of 34–102 ms, of which the 22 KB canvas compose was 0.7 ms and the texture create +
/// write was 31.1 ms — not because 22 KB is expensive, but because a create behind a SATURATED wgpu
/// queue waits on the queue. That is why clicking a Selection tile made the panel scroll badly: the
/// rebuild landed inside the post-click upload burst and had to queue behind it, on the UI thread.
///
/// Now the step COMPOSES (it must — the canvas reads the fast cache, the frost map, the shot-gamut
/// memo and the rotation state, all UI-thread-owned) and hands the finished bytes to the U1 upload
/// thread as [`support::UploadJob::Backdrop`]. The publish happens in `step_upload_drain` when the
/// staged texture comes back. FALSIFIER for the whole change: this function must contain no call to
/// `upload_texture` — and since `step_blur_backdrop` was its ONLY caller in the tree, the fn itself
/// is now dead and deleted, so the falsifier is enforced by the compiler rather than by review.
///
/// ── v0.8.128 (SEL-LAG P1 RIDER): AND IT ONLY RUNS WHEN SOMETHING SAMPLES IT ──────────────────────
/// `blur-backdrop` is passed to every `GlassPanel` in the app but SAMPLED by a minority of them:
/// the panel's blurred `Image` is `visible: root.glassy`, and `glassy == hover-glass`, so each
/// panel that leaves that flag at its default never reads a pixel of it. The Selection panel — the
/// very surface in the lag report — is one of those. `blur-sampler-mounted` (main_window.slint) is
/// the OR of the real mount gates (seven since v0.8.163, which made the compare control bar and its
/// pin labels glass), composed from the SAME named properties the `if` blocks use so it cannot
/// drift from them, and this step is gated on it.
///
/// When the gate is shut the key is CLEARED, not kept. Keeping it would re-create the v0.8.120 (Y70)
/// stale-frost bug in a new place: browse twenty shots with every panel closed, open the EXIF panel,
/// and a matching key would suppress the rebuild and fade in a card carrying the backdrop of a shot
/// from twenty photographs ago. Clearing costs one `Option` write per tick and means the first tick
/// after a sampler mounts always rebuilds. The cost of that honesty is ~2–3 frames of the previous
/// backdrop while the async upload lands — under a panel that is itself fading in over `anim-med`.
pub(crate) fn step_blur_backdrop(
    app: &MainWindow,
    c: usize,
    busy: bool,
    compare: bool,
    cmp_a: usize,
    cmp_b: usize,
    gpu_store: &RefCell<Option<Gpu>>,
    cache: &RefCell<FastCache>,
    blur_key: &RefCell<BackdropKey>,
    // v0.8.128 (P1): the submit side of the async publish — the job channel plus the in-flight
    // latch `step_upload_drain` clears. `rebuilds` is bumped THERE now (on the publish), not here.
    upload_tx: &std::sync::mpsc::SyncSender<UploadJob>,
    bd_inflight: &Cell<bool>,
    rot: &RotState, // v0.8.0: the cached frost mips are unrotated — rotate at composite time
    // v0.8.105 (W1): the per-shot SOURCE gamut cache the fast-upload drain fills (`shot_gamut`), so
    // the backdrop can convert each mip from the space it is actually in — WITHOUT the tick doing
    // file I/O to learn it (the probe runs on the decode pool; this is the memo of its answer).
    shot_gamut: &RefCell<crate::meta::ShotGamuts>,
    // v0.8.116 (R1): the thumb tier's parked frost mips — the FALLBACK source when a shot has no fast
    // frame at all, and the visible thumbnails. Snapshot with a nonblocking lock.
    frost: &FrostMap,
    // v0.8.117 (RULED): the live DEVELOPER `frost_thumb` flag. OFF ⇒ the fallback above is not taken
    // either, so "no thumb-derived frost" still means everywhere.
    frost_thumb: bool,
    // What the shown view draws behind, from the caller as data (`window_glass::fill_behind`: the Library's ground and
    // tiles while a surface of this frost shows over the Library with legacy blur; empty otherwise), for
    // `backdrop_layers`.
    behind: &Behind,
    // v0.8.150 (J1): the SPLIT-LINE rate limiter — the last instant a `blurprof:` line was emitted.
    // Owned by main so this fn stays state-free; see `BlurSplit` for what the line says and why it
    // exists at all.
    split_at: &Cell<Instant>,
) {
    use crate::backdrop::Rect;
    use std::hash::{Hash, Hasher};
    if busy {
        return;
    }
    let t0 = Instant::now();
    let mut sp = BlurSplit::default();
    if !blur_backdrop_wanted(app, blur_key) {
        return;
    }
    sp.mount_us = t0.elapsed().as_micros() as u32;
    let (sw, sh, sx, fh) = (
        app.get_stage_w(),
        app.get_stage_h(),
        app.get_stage_x(),
        app.get_film_band(),
    );
    let (width, height) = (sw + sx, sh + fh);
    if sw <= 0. || sh <= 0. || width <= 0. || height <= 0. {
        return;
    }
    let stage = Rect::new(sx, 0., sw, sh);
    let menu_open = menu_backdrop_active(app);
    let Some(region) = frost_region(app, menu_open, Rect::new(0., 0., width, height)) else { return };

    let dst = falcon_color::Gamut::from_i32(app.get_output_gamut());
    let Some(layers) = backdrop_layers(
        app,
        c,
        compare,
        cmp_a,
        cmp_b,
        cache,
        shot_gamut,
        rot,
        frost,
        frost_thumb,
        behind,
    ) else {
        return;
    };
    let mut fingerprint = std::collections::hash_map::DefaultHasher::new();
    for v in [width, height, sx, sh, fh] {
        v.to_bits().hash(&mut fingerprint);
    }
    menu_open.hash(&mut fingerprint);
    if let Some(r) = region { for v in [r.x,r.y,r.w,r.h] { v.to_bits().hash(&mut fingerprint); } }
    for l in &layers {
        if region.is_none_or(|r| l.rect.intersection(l.clip).intersection(r).visible()) {
            l.fingerprint(&mut fingerprint);
        }
    }
    let gkey = BlurKey {
        cm: support::cm_bake_key(app.get_output_gamut()),
        scene: fingerprint.finish(),
    };
    sp.props_us = t0.elapsed().as_micros() as u32 - sp.mount_us;
    if blur_key.borrow().covers(&gkey) || bd_inflight.get() || gpu_store.borrow().is_none() {
        return;
    }
    let compose_at = Instant::now();
    let layer_count = layers.len();
    let job = if let Some(region) = region {
        UploadJob::MenuBackdrop { layers, stage, region, dst, chrome: frost_chrome(dst) }
    } else {
        let (rgba,w,h) = crate::backdrop::compose(&layers, stage, width, height, dst, frost_chrome(dst));
        UploadJob::Backdrop { rgba, w, h }
    };
    sp.compose_us = compose_at.elapsed().as_micros() as u32;
    let send_at = Instant::now();
    if upload_tx.try_send(job).is_ok()
    {
        bd_inflight.set(true);
        blur_key.borrow_mut().pending = Some(gkey);
    }
    sp.send_us = send_at.elapsed().as_micros() as u32;
    sp.total_us = t0.elapsed().as_micros() as u32;
    // Opt-in engineering trace; no per-frame logging or environment reads in normal use.
    static TRACE_GLASS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *TRACE_GLASS.get_or_init(|| std::env::var_os("FALCON_TRACE_GLASS").is_some()) {
        log_event(&format!(
            "glass: menu={menu_open} layers={} grid_w={sx:.0} film_h={fh:.0} snapshot_us={} compose_us={} total_us={}",
            layer_count, sp.props_us, sp.compose_us, sp.total_us,
        ));
    }
    if sp.total_us >= BLUR_SPLIT_LOG_MS * 1000
        && now_after(split_at.get(), Duration::from_millis(1000))
    {
        split_at.set(Instant::now());
        log_event(&sp.line());
    }
}

/// Where the old frost is composed this tick, in its frame (the window's app px less `content-top`): while a menu that
/// owns the crop is open (`menu_open`, [`menu_backdrop_active`]; unless the menu probe's legacy capture asks for the whole
/// canvas), the menu's rectangle and 48 px round it within `canvas` (the menu's crop, `backdrop::compose_menu`);
/// otherwise `Some(None)`, the whole canvas. `None` while the open menu has no layout yet: wait for Slint's, never guess
/// its height. `window_glass::fill_behind` asks it too, so the Library's tiles it hands in are the crop's.
pub(crate) fn frost_region(app: &MainWindow, menu_open: bool, canvas: crate::backdrop::Rect) -> Option<Option<crate::backdrop::Rect>> {
    use crate::backdrop::Rect;
    if !menu_open || crate::menu_probe::legacy() {
        return Some(None);
    }
    let rect = Rect::new(app.get_context_menu_x(), app.get_context_menu_y(), app.get_context_menu_w(), app.get_context_menu_h());
    if !rect.visible() {
        return None;
    }
    Some(Some(Rect::new(rect.x - 48., rect.y - 48., rect.w + 96., rect.h + 96.).intersection(canvas)))
}

/// The legacy compositor's gate (`blur-sampler-mounted`: a surface that reads the frost is shown, and with
/// the new glass chosen one of them is drawn without its glass, or Settings is open). Shut, the key is cleared as
/// before (see [`step_blur_backdrop`]). Glass trial, closing step: with the new glass chosen a shut gate is a PAUSE,
/// and the paused frost is forgotten too: the full canvas and the menu crop are emptied and the crop is no
/// longer ready, so a surface that falls back later shows no frost until the current one lands (2 to 3
/// ticks), never one of an older scene. With legacy blur the pictures stay, exactly as before.
pub(crate) fn blur_backdrop_wanted(app: &MainWindow, blur_key: &RefCell<BackdropKey>) -> bool {
    if app.get_blur_sampler_mounted() {
        return true;
    }
    invalidate_backdrop(blur_key);
    if app.get_glass_on() {
        // Each written only when it holds something, so a paused tick marks nothing dirty.
        if app.get_blur_backdrop().size().width > 0 {
            app.set_blur_backdrop(slint::Image::default());
        }
        if app.get_menu_backdrop().size().width > 0 {
            app.set_menu_backdrop(slint::Image::default());
        }
        if app.get_menu_blur_ready() {
            app.set_menu_blur_ready(false);
        }
    }
    false
}

/// The layer id of a picture that is the tile's own (a Review tile over the Library, a tile of the Library's roll), not a
/// photo of the open folder's: the frost's caches are never asked for it.
const OWN_PICTURE: usize = usize::MAX - 1;

/// A tile's own picture as the frost's source, kept while it is the tile's: the picture, pinned so its pixels' address
/// names it, and its frost-sized copy. The same picture gives the same copy, so a resting menu's blur key stays the same
/// and nothing is composed again; a new picture gives a new copy.
struct OwnMip {
    _pin: OwnPin,
    mip: crate::backdrop::Mip,
}

/// What pins a tile's own picture: a Review tile's pixels over the Library (its `slint::Image`'s buffer), or the roll's
/// retained copy of the picture a tile of the Library shows (`roll_thumbs::kept::Image`, from `RollView::frost_behind`).
enum OwnPin {
    Pixels(slint::SharedPixelBuffer<slint::Rgba8Pixel>),
    Kept(Arc<crate::roll_thumbs::kept::Image>),
}

/// A tile's own picture, CPU pixels in the output colour, as its owner hands it to [`OwnMips::mip`].
pub(crate) enum OwnPicture<'a> {
    /// A Review tile's picture over the Library (the roll's panel picture, already turned).
    Image(&'a slint::Image),
    /// The roll's retained copy of the picture a tile of the Library shows (`Picture::visible_pixels`).
    Kept(&'a Arc<crate::roll_thumbs::kept::Image>),
}

/// The frost-sized copies of tiles' own pictures, by the pinned picture's address and size: only the last snapshot's
/// are kept (`OWN_MIPS` for the Review panel's tiles over the Library; the roll keeps its own in its session, dropped
/// with it). A lookup is one hash, whatever the number of tiles (the roll can show some hundreds).
#[derive(Default)]
pub(crate) struct OwnMips {
    kept: HashMap<(usize, u32, u32), OwnMip>,
    used: HashMap<(usize, u32, u32), OwnMip>,
}

thread_local! {
    static OWN_MIPS: RefCell<OwnMips> = RefCell::new(OwnMips::default());
}

impl OwnMips {
    /// A snapshot starts: the copies of the last one are the ones it may keep.
    pub(crate) fn begin(&mut self) {
        self.kept = std::mem::take(&mut self.used);
    }
    /// The snapshot ends: only the copies it asked for stay.
    pub(crate) fn end(&mut self) {
        self.kept.clear();
    }
    /// The frost's source for a tile's own picture (CPU pixels in the output colour `out`): the copy kept from the last
    /// snapshot when it is the same picture, else a box-filtered copy at most [`crate::backdrop::OWN_MIP_SIDE`] px on its longest side.
    /// None while the tile has no picture of its own (its well is drawn, as a tile whose picture is not there yet).
    pub(crate) fn mip(&mut self, picture: OwnPicture<'_>, out: falcon_color::Gamut) -> Option<crate::backdrop::Mip> {
        let (name, pin) = match picture {
            OwnPicture::Image(image) => {
                let pixels = image.to_rgba8()?;
                ((pixels.as_bytes().as_ptr() as usize, pixels.width(), pixels.height()), OwnPin::Pixels(pixels))
            }
            OwnPicture::Kept(image) => ((Arc::as_ptr(image) as usize, image.width, image.height), OwnPin::Kept(image.clone())),
        };
        let (_, w, h) = name;
        if w == 0 || h == 0 {
            return None;
        }
        if let Some(o) = self.used.get(&name) {
            return Some(o.mip.clone());
        }
        let own = match self.kept.remove(&name) {
            Some(o) => o,
            None => {
                let mip = match &pin {
                    OwnPin::Pixels(pixels) => crate::backdrop::frost_copy(pixels.as_bytes(), w, h, out),
                    // A display or panel buffer is read where it is; packed pixels are unpacked once, for this copy.
                    OwnPin::Kept(image) => match image.shared_buffer() {
                        Some(buffer) => crate::backdrop::frost_copy(buffer.as_bytes(), w, h, out),
                        None => crate::backdrop::frost_copy(&image.rgba(), w, h, out),
                    },
                }?;
                OwnMip { _pin: pin, mip }
            }
        };
        let mip = own.mip.clone();
        self.used.insert(name, own);
        Some(mip)
    }
}

/// A one-pixel picture of a theme colour (straight RGBA, sRGB), kept while the colour stays: the blur key hashes a
/// picture's address, so a new one at every snapshot would compose the frost again at every frame.
fn solid_mip(rgba: [u8; 4]) -> crate::backdrop::Mip {
    /// The colour and its one pixel.
    type Solid = ([u8; 4], Arc<[u8]>);
    thread_local! {
        static SOLID: RefCell<Option<Solid>> = const { RefCell::new(None) };
    }
    SOLID.with(|s| {
        let mut s = s.borrow_mut();
        let pixel = match s.as_ref() {
            Some((c, p)) if *c == rgba => p.clone(),
            _ => s.insert((rgba, Arc::from(rgba))).1.clone(),
        };
        (pixel, 1, 1, falcon_color::Gamut::Srgb)
    })
}

/// WHAT THE SHOWN VIEW DRAWS BEHIND THE OLD FROST'S SURFACES, handed to [`step_blur_backdrop`] by its caller as data and
/// laid by [`backdrop_layers`] over the Library only: `window_glass::fill_behind` fills it from the roll's session
/// (`RollView::frost_behind`) while a surface of the old frost shows over the Library with legacy blur, and leaves it
/// empty otherwise; the photo view's layers are read in `backdrop_layers` itself. Rectangles in the frost's frame (the
/// window's app px less `content-top`).
#[derive(Default)]
pub(crate) struct Behind {
    /// The view's ground: where it lies and its colour (straight RGBA, sRGB: the theme's).
    pub(crate) ground: Option<(crate::backdrop::Rect, [u8; 4])>,
    /// Its tiles, in draw order.
    pub(crate) tiles: Vec<BehindTile>,
}

/// One tile of a [`Behind`].
pub(crate) struct BehindTile {
    /// The tile's cell (a card: its picture, or its part of a year card).
    pub(crate) rect: crate::backdrop::Rect,
    /// What of it shows: the view's own element (and a year card's part).
    pub(crate) clip: crate::backdrop::Rect,
    /// Its frost-sized picture ([`OwnMips::mip`]); `None`: not there yet (the frost draws the tile's well).
    pub(crate) picture: Option<crate::backdrop::Mip>,
    /// A card's cover, which covers its rectangle; otherwise a tile's picture, contained in its cell.
    pub(crate) card: bool,
}

impl Behind {
    /// Empty again, keeping its room for the next fill.
    pub(crate) fn clear(&mut self) {
        self.ground = None;
        self.tiles.clear();
    }
}

/// Snapshot only visible cells from the virtualized UI models. Exposed to the headless
/// geometry rig so actual scroll origins, shot IDs and late arrivals are regression-tested.
/// Over the Library the view's own layers come from `behind` (the caller's data, [`Behind`]); it is read nowhere else.
pub(crate) fn backdrop_layers(
    app: &MainWindow,
    c: usize,
    compare: bool,
    cmp_a: usize,
    cmp_b: usize,
    cache: &RefCell<FastCache>,
    shot_gamut: &RefCell<crate::meta::ShotGamuts>,
    rot: &RotState,
    frost: &FrostMap,
    frost_thumb: bool,
    behind: &Behind,
) -> Option<Vec<crate::backdrop::Layer>> {
    use crate::backdrop::{Layer, Rect};
    let (sw, sh, sx, fh) = (
        app.get_stage_w(),
        app.get_stage_h(),
        app.get_stage_x(),
        app.get_film_band(),
    );
    let width = sw + sx;
    let stage = Rect::new(sx, 0., sw, sh);
    let mut layers = Vec::new();
    let cache = cache.borrow();
    let sg = shot_gamut.borrow();
    // While the Library is shown the photo view stands down (`photo-view-shown`): its photo, its Compare halves, the grid
    // dock's tiles and the filmstrip are not drawn, so none of them is behind a menu there. What the Library draws in
    // their place comes from the caller as data (`behind`: `window_glass::fill_behind`, the roll's session read only while
    // a surface of this frost shows over the Library): its ground, then its tiles in draw order, each laid as this frost
    // lays every tile (a tile's picture contained in its cell over the tile's well, a card's cover covering its card; a
    // picture not there yet leaves the well). The Review panel and its tiles follow, as in the photo view.
    let library = app.get_library_mounted();
    if library {
        if let Some((rect, rgba)) = behind.ground {
            layers.push(Layer { id: usize::MAX, rect, clip: rect, mip: Some(solid_mip(rgba)), turns: 0, contain: false, cover: false, ready: true });
        }
        for t in &behind.tiles {
            layers.push(Layer { id: OWN_PICTURE, rect: t.rect, clip: t.clip, ready: t.picture.is_some(), mip: t.picture.clone(),
                turns: 0, contain: !t.card, cover: t.card });
        }
    } else if compare {
        let hw = (sw - 2.) / 2.;
        for (idx, aspect, offset) in [
            (cmp_a, app.get_cmp_display_aspect_a(), 0.),
            (cmp_b, app.get_cmp_display_aspect_b(), hw + 2.),
        ] {
            let ar = aspect.max(0.01);
            let (bw, bh) = if hw / sh < ar {
                (hw, hw / ar)
            } else {
                (sh * ar, sh)
            };
            let zoom = app.get_zoom().max(0.01);
            let (w, h) = (bw * zoom, bh * zoom);
            let x = sx + offset + (hw - w) / 2. + app.get_cmp_pan_fx() * ((w - hw) / 2.).max(0.);
            let y = (sh - h) / 2. + app.get_cmp_pan_fy() * ((h - sh) / 2.).max(0.);
            layers.push(Layer {
                id: idx,
                rect: Rect::new(x, y, w, h),
                clip: Rect::new(sx + offset, 0., hw, sh),
                mip: None,
                turns: rot.effective_from(idx, false),
                contain: false, cover: false,
                ready: true,
            });
        }
    } else {
        layers.push(Layer {
            id: c,
            rect: Rect::new(
                sx + app.get_img_x(),
                app.get_img_y(),
                app.get_img_w(),
                app.get_img_h(),
            ),
            clip: stage,
            mip: None,
            turns: rot.effective_from(c, false),
            contain: false, cover: false,
            ready: true,
        });
    }
    let tile = |layers: &mut Vec<Layer>, item: FilmItem, rect: Rect, clip: Rect| {
        if item.idx < 0 || item.badge.is_empty() || !rect.intersection(clip).visible() {
            return;
        }
        let id = item.idx as usize;
        layers.push(Layer {
            id,
            rect,
            clip,
            contain: true, cover: false,
            turns: rot.effective_from(id, false),
            mip: None,
            ready: item.valid && frost_thumb,
        });
    };
    if sx > 0. && !library {
        let model = app.get_grid_items();
        let cols = app.get_grid_cols().max(1) as usize;
        let y = app.get_grid_win_y() + app.get_grid_vp_y();
        let grid = Rect::new(0.0, 0.0, sx, sh);
        let first = (((grid.y - y) / 88.).floor().max(0.) as usize)
            .saturating_mul(cols)
            .min(model.row_count());
        let end = (((grid.y + grid.h - y) / 88.).ceil().max(0.) as usize)
            .saturating_mul(cols)
            .min(model.row_count());
        for i in first..end {
            if let Some(item) = model.row_data(i) {
                tile(
                    &mut layers,
                    item,
                    Rect::new(
                        8. + (i % cols) as f32 * 128.,
                        y + (i / cols) as f32 * 88.,
                        120.,
                        80.,
                    ),
                    grid,
                );
            }
        }
    }
    if fh > 0. && !library {
        let model = app.get_film();
        let x = app.get_film_offset_px();
        let first = ((-x / 128.).floor().max(0.) as usize).min(model.row_count());
        let end = (((width - x) / 128.).ceil().max(0.) as usize).min(model.row_count());
        for i in first..end {
            if let Some(item) = model.row_data(i) {
                tile(
                    &mut layers,
                    item,
                    Rect::new(x + i as f32 * 128., sh + 11., 120., 80.),
                    Rect::new(0., sh, width, fh),
                );
            }
        }
    }
    // Review is an opaque panel above the stage/grid. Its thumbnails use COVER,
    // unlike the filmstrip/grid dock's CONTAIN. Only visible image boxes are added.
    if app.get_sel_open() && !app.get_immersive() && (app.get_ctx_open() || app.get_sel_ctx_open()) {
        let panel = Rect::new(app.get_review_backdrop_x(),app.get_review_backdrop_y(),
            app.get_review_backdrop_w(),app.get_review_backdrop_h());
        if panel.visible() {
            static BACKGROUND: std::sync::OnceLock<Arc<[u8]>> = std::sync::OnceLock::new();
            layers.push(Layer { id: usize::MAX, rect: panel, clip: panel,
                mip: Some((BACKGROUND.get_or_init(|| Arc::from([23u8,23,23,255])).clone(),1,1,falcon_color::Gamut::Srgb)),
                turns:0, contain:false, cover:false, ready:true });
            let viewport=Rect::new(app.get_review_grid_x(),app.get_review_grid_y(),app.get_review_grid_w(),app.get_review_grid_h());
            if viewport.visible() {
                // The shown view's list (`rv-rows`: the photo view's or the Library's), its window of real rows
                // (`review_rows.rs`) at the scroller's place in that view, laid out as the panel's grid lays it out: the
                // grid's top padding, the spacer that stands for the rows above with the grid's gap after it, then each
                // real row, a folder's first row lower by its line's room (`rv-line-extra`, the Library's Folder view).
                let (model, pad_top, extra) = (app.get_rv_rows(), app.get_rv_pad_top(), app.get_rv_line_extra());
                let vp_y = if library { app.get_lib_sel_vp_y() } else { app.get_sel_vp_y() };
                let out = falcon_color::Gamut::from_i32(app.get_output_gamut());
                let tile_w=(viewport.w-2.*SEL_GRID_PAD_X-SEL_COL_GAP)/2.;
                let image_h=tile_w*2./3.;
                let tile_h=image_h+4.+20.;
                // `SelTile`'s picture box as drawn (the corner audit's finding 6): its place in the column moved to the
                // nearest whole real pixel in the window (`Theme.on-px`; this frame's y is the window's less
                // `content-top`), its height to the nearest real pixel.
                let (sf, top) = (app.window().scale_factor(), app.get_content_top());
                let on_px = |v: f32| (v * sf).round() / sf;
                let drawn_h = on_px(image_h);
                let mut row_y = viewport.y + vp_y + SEL_GRID_PAD_TOP + if pad_top > 0. { pad_top + SEL_ROW_GAP } else { 0. };
                let mut own = OWN_MIPS.with(|m| std::mem::take(&mut *m.borrow_mut()));
                own.begin();
                for k in 0..model.row_count() {
                    let Some(row) = model.row_data(k) else { continue };
                    if row.a.divider_before { row_y += extra; }
                    let y = row_y;
                    row_y += tile_h + SEL_ROW_GAP;
                    if y + tile_h <= viewport.y || y >= viewport.y + viewport.h { continue; }
                    for (col,item) in std::iter::once((0,row.a)).chain(row.has_b.then_some((1,row.b))) {
                        if item.idx<0 || item.badge.is_empty() { continue; }
                        let rect = Rect::new(on_px(viewport.x+SEL_GRID_PAD_X+col as f32*(tile_w+SEL_COL_GAP)), on_px(y+top)-top, tile_w, drawn_h);
                        let clip = viewport.intersection(panel);
                        if library {
                            // Over the Library a tile's `idx` is its place in the panel's list, not a photo: its picture is
                            // its own (the roll's panel picture, already turned and in the output colour).
                            let mip = own.mip(OwnPicture::Image(&item.thumb), out);
                            layers.push(Layer { id: OWN_PICTURE, rect, clip, ready: mip.is_some(), mip, turns: 0, contain: false, cover: true });
                        } else {
                            layers.push(Layer { id:item.idx as usize, rect, clip, mip:None, turns:rot.effective_from(item.idx as usize,false),
                                contain:false, cover:true, ready:item.valid && frost_thumb });
                        }
                    }
                }
                own.end();
                OWN_MIPS.with(|m| *m.borrow_mut() = own);
            }
        }
    }
    // Only the bounded cache lookups hold this lock. Slint property/model reads above
    // can re-evaluate bindings and must never delay thumbnail workers under the mutex.
    let parked = match frost.try_lock() {
        Ok(m) => m,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return None,
    };
    let fast_mip = |id| cache.get(&id).map(|e| (
        e.blur.clone(), e.bw, e.bh,
        sg.get(&id).copied().unwrap_or(falcon_color::Gamut::Srgb),
    ));
    for layer in &mut layers {
        if !layer.ready || layer.mip.is_some() {
            continue;
        }
        let fast_mip = || fast_mip(layer.id);
        layer.mip = if layer.contain || layer.cover {
            parked.get_at(layer.id).cloned().or_else(fast_mip)
        } else {
            fast_mip().or_else(|| frost_thumb.then(|| parked.get_at(layer.id).cloned()).flatten())
        };
    }
    Some(layers)
}

/// v0.8.150 (J1) — **WHERE THE FROSTED BACKDROP'S 100 ms ACTUALLY GOES.**
///
/// The 2026-08-05 settings-jank investigation measured `tickprof: total=102ms blur=101.0ms` — the
/// whole tick inside one step — and then had to stop, because the step's own arithmetic says its work
/// is ~1–2 ms (a 92 KB canvas, a ~20 k-iteration compose, a radius-5 box blur over 23 k px). A
/// measured 100 ms against a computed 1 ms is a BLOCK, and the investigation named three candidates
/// it could not separate from outside the binary:
///
///   1. **the frost mutex** (`lock_us`) — the step's only cross-thread blocking primitive, reached
///      only on a fast-cache miss, which is exactly what a loaded pool produces;
///   2. **process-wide allocator / address-space pressure** (`compose_us`) — 18 decode workers
///      churning ~350 MB per 48 MP photo through `VirtualAlloc`/`VirtualFree`, which serialise on the
///      per-process address-space lock; this is the candidate that also explains why `up_roi`,
///      `up_fast` and `persist+notif` stall in the same logs;
///   3. **Slint property re-evaluation** (`props_us`) — ~14 `app.get_*()` reads landing immediately
///      after `step_display` dirtied the binding graph.
///
/// Each candidate owns a field, so the line is a verdict rather than a hint. `rest` is the
/// unattributed remainder (the `imgs` borrow-collect, the `want`/`srcs` Vec builds, the key-cover
/// compare) and is expected to be ~0: a large `rest` would mean the split itself is wrong, which is
/// worth knowing too.
#[derive(Default)]
pub(crate) struct BlurSplit {
    /// `app.get_blur_sampler_mounted()` — one computed Slint property (the OR of the mount gates).
    pub(crate) mount_us: u32,
    /// The ~14 `app.get_*()` reads + the `BlurKey` arithmetic. The ONLY lap that also runs on a
    /// key-matched tick (the common case), so a stall here is a stall on every tick, not per rebuild.
    pub(crate) props_us: u32,
    /// `backdrop_mip_src` for every image in the canvas — the fast-cache lookup AND, on a miss, the
    /// frost map. Includes `lock_us`.
    pub(crate) pick_us: u32,
    /// The frost mutex's ACQUISITION WAIT ONLY, summed over the picks. Candidate 1's number.
    pub(crate) lock_us: u32,
    /// `falcon_decode::rotate_rgba` over the ≤160 px mips (0 for the `turns == 0` borrow).
    pub(crate) rot_us: u32,
    /// `frost_mip_for_display` — the per-source gamut transform (0 on the `src == dst` early-out).
    pub(crate) cm_us: u32,
    /// `stage_blur` — the canvas allocation, the compose scatter and `box_blur`. Candidate 2's number.
    pub(crate) compose_us: u32,
    /// The bounded `try_send` onto the U1 upload channel. Non-blocking by construction (v0.8.128 P1),
    /// so a non-zero figure here would be a defect, not a cost.
    pub(crate) send_us: u32,
    /// Function entry to function exit.
    pub(crate) total_us: u32,
}

impl BlurSplit {
    /// The log line. Milliseconds with one decimal throughout, so the reader never has to convert
    /// between two units mid-line, and `rest` is derived rather than stored (it cannot drift).
    pub(crate) fn line(&self) -> String {
        let ms = |us: u32| us as f32 / 1000.0;
        let parts = self.mount_us
            + self.props_us
            + self.pick_us
            + self.rot_us
            + self.cm_us
            + self.compose_us
            + self.send_us;
        format!(
            "blurprof: step={:.1}ms mount={:.1} props={:.1} pick={:.1} (lock={:.1}) rot={:.1} cm={:.1} compose={:.1} send={:.1} rest={:.1}",
            ms(self.total_us),
            ms(self.mount_us),
            ms(self.props_us),
            ms(self.pick_us),
            ms(self.lock_us),
            ms(self.rot_us),
            ms(self.cm_us),
            ms(self.compose_us),
            ms(self.send_us),
            ms(self.total_us.saturating_sub(parts)),
        )
    }
}

/// v0.8.150 (J1): the `blurprof:` threshold, in ms. 20 ms is "this step alone missed the 16 ms tick
/// budget with room to spare" — comfortably above the ~1–2 ms a healthy rebuild costs and far below
/// the 50–110 ms class the investigation measured, so a quiet log means the class is gone.
pub(crate) const BLUR_SPLIT_LOG_MS: u32 = 20;

/// v0.8.105 (W1): the frosted backdrop's CHROME constant, in the output gamut.
///
/// The canvas `stage_blur` builds is not all photo: the filmstrip band under the stage is filled with
/// the strip's own background (`#171717` — Theme.base's design value) so a panel dipping past the
/// photo reads as blurred filmstrip rather than a void. That is a Theme token, and every Theme token
/// is transformed sRGB→output by `apply_theme_transform`, so this one must be too or the frost's
/// chrome band would disagree with the chrome it sits under. (The canvas's other constant is pure
/// black, which every matrix+TRC maps to itself — nothing to do there.)
pub(crate) fn frost_chrome(dst: falcon_color::Gamut) -> [u8; 3] {
    falcon_color::transform_rgb8([0x17, 0x17, 0x17], falcon_color::Gamut::Srgb, dst)
}

/// v0.8.105 (W1): one frost mip, converted from ITS OWN source gamut into the output gamut.
///
/// Per source, not per canvas: compare composites two shots that may be in different source gamuts,
/// and the box blur then bleeds chrome into photo pixels, so a canvas-wide transform would be wrong
/// for one half AND would drag chrome through a photo gamut. Borrowed in, borrowed out when there is
/// nothing to do (`src == dst`, the sRGB-on-sRGB default) — the copy only happens when the pixels
/// actually change.
///
/// # v0.8.150 (J4) — THIS ONE LINE WAS THE SETTINGS-PANEL JANK
///
/// On an sRGB output this function is free and always was. On a NON-sRGB one — Adobe RGB, P3, or the
/// owner's Custom-ICC Dell, i.e. his everyday configuration — it calls `falcon_color::transform_rgba`,
/// and until v0.8.150 that function put EVERY buffer, at every size, onto the process-wide rayon
/// pool. The buffer here is a ≤160 px mip: 19 k pixels, ~76 KB, ~0.1 ms of arithmetic. The pool it
/// was dispatched into is the same one eighteen decode workers use to convert 48 MP frames.
///
/// The v0.8.150 split timers caught it in the act, on the paced 320×48 MP browse:
///
/// ```text
/// blurprof: step=109.3ms mount=0.0 props=0.0 pick=0.0 (lock=0.0) rot=0.0 cm=108.6 compose=0.7 send=0.0 rest=0.0
/// ```
///
/// `cm=108.6` is this call. `compose=0.7` is `stage_blur` — the investigation's arithmetic, confirmed
/// to the tenth of a millisecond — and `lock=0.0` and `props=0.0` are its other two candidates,
/// falsified by their own numbers. The fix is [`falcon_color::PAR_MIN_PX`]: a transform this small
/// runs on the calling thread, where its 0.1 ms cannot queue behind anyone.
pub(crate) fn frost_mip_for_display(
    mip: std::borrow::Cow<'_, [u8]>,
    src: falcon_color::Gamut,
    dst: falcon_color::Gamut,
) -> std::borrow::Cow<'_, [u8]> {
    if src == dst {
        return mip;
    }
    let mut owned = mip.into_owned();
    falcon_color::transform_rgba(&mut owned, src, dst);
    std::borrow::Cow::Owned(owned)
}

// Keep the cropped menu scheduler's actual predicate directly testable with the UI.
pub(crate) fn menu_backdrop_active(app: &MainWindow) -> bool {
    app.get_ctx_open()
        || app.get_sel_ctx_open()
        || app.get_sort_open()
        // The title bar's folder row's two menus own the crop as the Sort menu does.
        || app.get_row_menu_open()
        || app.get_row_list_open()
}

#[cfg(test)]
#[path = "glass_layout_tests.rs"]
mod glass_layout_tests; // the glass trial's layout lane: the fullscreen line, menus' rows, Compare's gaps, the EXIF list
#[cfg(test)]
#[path = "glass_wire_tests.rs"]
pub(crate) mod glass_wire_tests; // the glass trial's stages 5b to 5d: the surfaces wired to the real backdrop

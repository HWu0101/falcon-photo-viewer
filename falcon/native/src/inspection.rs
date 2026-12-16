//! Current-photo inspection is independent of background collection discovery.
//! Kept separate so real pointer events can exercise the production handlers in tests.
//! Every callback here refuses only while `inspection-blocked` holds (a dialog or the welcome
//! guide). The unfinished-boundary wait `modal-open` adds does not apply, and a menu owns the pointer through its own
//! overlay, so the Fit key and the Mac menu rows keep working while a menu is open, as before.
//! A Zoom 1:1 pressed in the Library that still waits for its photo's picture (`roll_open::own_zoom`) is dropped only by
//! a zoom of the person's own that Falcon carries out (the owner, 13 December 2026: "14A"): a wheel notch or a pinch
//! that changes the zoom (`zoom-at`), a click on the photo, a 1:1 chip or the Zoom 1:1 row that zooms to 1:1 or back to
//! Fit (`photo-clicked`), and always Z and every Zoom to Fit row past the dialogs' gate (`pan-reset`), also at Fit and
//! before the picture has arrived. A zoom refused because the picture has not arrived, or a notch the range swallows,
//! leaves it waiting.
use crate::*;

/// Position within the picture actually drawn under the pointer. At Fit a rounded
/// preview box can contain a slightly narrower texture; at zoom all tiers fill the box.
fn point_in_photo(app: &MainWindow, cx: f32, cy: f32) -> (f32, f32) {
    let size = app.get_photo().size();
    let [x, y, w, h] = crate::soft_edge_wire::photo_rect(app.get_photo_registered(),
        [app.get_img_x(), app.get_img_y(), app.get_img_w(), app.get_img_h()], (size.width, size.height));
    (if w > 0.0 { (cx - x) / w } else { 0.5 }, if h > 0.0 { (cy - y) / h } else { 0.5 })
}

pub(crate) fn wire(
    app: &MainWindow,
    pan_at_press: &Rc<RefCell<(f32, f32)>>,
    last_input: &Rc<Cell<Instant>>,
    shown_dims: &Rc<RefCell<(u32, u32)>>,
    roi: &Rc<RoiZoom>,
    meta: &Rc<crate::meta::PerShotMeta>,
    dims_req_tx: &std::sync::mpsc::Sender<(usize, u64)>,
    generation: &Arc<AtomicU64>,
    current: &Rc<RefCell<usize>>,
    rot: &Rc<RotState>,
) {
    // ── pan / zoom ──
    // G1: single-view zoom/pan/1:1 are inert while `photo-ready` is false — the stage is showing
    // a thumb stand-in, a placeholder, or (scrim-dimmed) stale pixels, none of which can be
    // meaningfully focus-checked; interacting with them was the "still-interactable stale shot"
    // bug. Compare is exempt (these callbacks are only wired from single-view markup anyway).
    let awz = app.as_weak();
    let pap = pan_at_press.clone();
    let photo_gate = app.as_weak();
    let roi_press = roi.clone();
    app.on_pan_start(move || {
        if photo_gate.upgrade().is_some_and(|a| a.get_inspection_blocked()) { return; }
        if let Some(a) = awz.upgrade() {
            if !a.get_compare() && !a.get_photo_ready() {
                return;
            }
            roi_press.clear_click();
            *pap.borrow_mut() = (a.get_pan_x(), a.get_pan_y());
        }
    });
    let awz = app.as_weak();
    let pap = pan_at_press.clone();
    // v0.8.176 (W2): the stage DRAG — the owner's second report ("click→zoom→drag, frames drop for the
    // first ~1-5 s"). It is the single highest-rate input surface in the app and it stamped no clock
    // at all, so the publish pace could not see the one gesture whose whole value is smoothness.
    let roi_pan = roi.clone();
    let li_pan = last_input.clone();
    let photo_gate = app.as_weak();
    app.on_pan_move(move |dx, dy| {
        if photo_gate.upgrade().is_some_and(|a| a.get_inspection_blocked()) { return; }
        if let Some(a) = awz.upgrade() {
            if !a.get_compare() && !a.get_photo_ready() {
                return;
            }
            li_pan.set(Instant::now());
            crate::thumb_width::gesture(Instant::now()); // a stage drag is a gesture (`thumb_width::GestureClock`)
            let (sw, sh) = (a.get_stage_w(), a.get_stage_h());
            let z = a.get_zoom();
            let (w, h) = (a.get_base_w() * z, a.get_base_h() * z);
            let (sx, sy) = *pap.borrow();
            let (mut px, mut py) = (sx + dx, sy + dy);
            clamp_pan(&mut px, &mut py, w, h, sw, sh);
            if (px, py) != (a.get_pan_x(), a.get_pan_y()) {
                roi_pan.clear_click();
                crate::zoom_trace::moved(li_pan.get());
            }
            a.set_pan_x(px);
            a.set_pan_y(py);
        }
    });
    // v0.8.182 (2026-08-13 owner report): THE COMPARE DRAG, which stamped nothing at all — "in A/B
    // compare mode and zoomed in (on both images), the dragging experience is not smooth". Unlike
    // the stage drag above, the compare pan never crosses into Rust: the markup writes
    // `cmp-pan-fx/fy` straight into both halves' transforms and the only Rust-side writes are the
    // programmatic resets. So `last_input` stayed stale for the whole gesture, the publish arm never
    // answered `Park`, the fast hold never engaged, and the speculative tiers ran at FULL rate
    // exactly while the user dragged. (The owner's log carries it as an absence: not one "PARKED by
    // a STAGE/PANEL GESTURE" line in the entire compare section.) Same clock and same one-line shape
    // as `on_pan_move`; `last_motion` is deliberately NOT stamped — a pan is input, not browse, and
    // stamping the browse clock would hold back the sharp frame of the photograph being dragged.
    //
    // 15 November 2026 (the drag-smoothness round): THE SAME GAP A THIRD TIME, AND THE CLASS CLOSED. The
    // owner: "the glass panels like the floating exif panel (opened from context menu) may drop frames when
    // dragging right after scrolled past a few photos and stopped." That drag also lives in the markup and
    // reached Rust once, at its release, so the burst of photos prepared ahead ran at full rate under it.
    // The Compare drag's own callback (`cmp-pan-input`) is now the one entry every markup gesture calls:
    // the `Gesture` global's `input` (ui/theme.slint). Its callers are the floating EXIF panel's drag, the
    // EXIF list's scroll in both hosts, the shared scroll bar, the Compare drag and wheel zoom,
    // drag-to-compare, the grid's divider and the notifications list. It stamps the publish clock and the optional clock for preparation ahead. `drag_gate_tests::every_pointer_arm_tells_the_publish_gate_or_says_why_not`
    // fails for a pointer arm in the markup that neither calls it nor is listed with a reason.
    let li_gesture = last_input.clone();
    app.global::<ui::Gesture>().on_input(move || {
        let now = Instant::now();
        li_gesture.set(now);
        crate::hands_clock::touch(now);
    });
    let roi_compare_pan = roi.clone();
    app.on_compare_pan_motion(move || {
        roi_compare_pan.clear_click();
        crate::zoom_trace::moved(Instant::now());
    });
    let aw_cmp = app.as_weak();
    let roi_compare_zoom = roi.clone();
    app.on_compare_zoom_input(move |wheel| {
        roi_compare_zoom.clear_click();
        if let Some(a) = aw_cmp.upgrade() {
            if wheel { roi_compare_zoom.sources.zoom_gesture([a.get_cmp_a_idx() as usize, a.get_cmp_b_idx() as usize]); }
            crate::zoom_trace::input(&a, 0, wheel, Instant::now());
        }
    });
    let roi_zoom = roi.clone();
    let current_zoom = current.clone();
    let awz = app.as_weak();
    let li_zoom = last_input.clone();
    let photo_gate = app.as_weak();
    app.on_zoom_at(move |cx, cy, delta| {
        if photo_gate.upgrade().is_some_and(|a| a.get_inspection_blocked()) { return; }
        // v0.8.127: a ZERO delta is not a zoom-out. `step` below is a two-arm ternary, so the tilt
        // events that now reach here with `wheel-zoom-delta` = 0 would otherwise shrink the
        // photograph — which is precisely the bug the mapping exists to remove.
        if delta == 0.0 {
            return;
        }
        if let Some(a) = awz.upgrade() {
            if !a.get_compare() && !a.get_photo_ready() {
                return; // G1: no zoom over a stand-in/stale frame
            }
            let (sw, sh) = (a.get_stage_w(), a.get_stage_h());
            let (bw, bh) = (a.get_inspect_base_w(), a.get_inspect_base_h());
            let z0 = a.get_zoom();
            // Wheel up (positive delta-y here) zooms in. `None` = the clamp swallowed the notch.
            let Some(z1) = support::zoom_notch_target(z0, delta, MAX_ZOOM) else {
                return;
            };
            // The notch changes the zoom: a Zoom 1:1 pressed in the Library and still waiting yields to it. A notch
            // refused above (no picture yet, or swallowed by the range) leaves it waiting (the owner, 13 December
            // 2026: "14A", only a zoom Falcon carries out drops it).
            crate::roll_open::own_zoom();
            // v0.8.176 (W2): the zoom half of the owner's "click→zoom→drag". A zoom notch reaches
            // here rather than the wheel-nav path, so it stamped nothing either.
            //
            // v0.8.179 (W4 wave-2 tail, skeptic A Y-2): …and it stamps BELOW the clamp now. Above
            // it, a notch at zoom == 1.0 or MAX_ZOOM — which does nothing the user can see — armed
            // the whole interaction posture anyway: the fast tier held, the detail tier parked and
            // the drain took one frame a tick, all for a gesture the app had just discarded. A user
            // at the ends of the range spins the wheel exactly like a user in the middle of it.
            li_zoom.set(Instant::now());
            roi_zoom.clear_click();
            if z1 > 1.0 {
                let places = if a.get_compare() { [a.get_cmp_a_idx() as usize, a.get_cmp_b_idx() as usize] }
                    else { [*current_zoom.borrow(); 2] };
                roi_zoom.sources.zoom_gesture(places);
            }
            crate::zoom_trace::input(&a, *current_zoom.borrow(), true, li_zoom.get());
            crate::thumb_width::gesture(Instant::now()); // a stage zoom is a gesture (`thumb_width::GestureClock`)
            let (fx, fy) = point_in_photo(&a, cx, cy);
            let (w1, h1) = (bw * z1, bh * z1);
            let (mut px, mut py) = (cx - fx * w1 - (sw - w1) / 2.0, cy - fy * h1 - (sh - h1) / 2.0);
            if z1 <= 1.0 {
                px = 0.0;
                py = 0.0;
            } else {
                clamp_pan(&mut px, &mut py, w1, h1, sw, sh);
            }
            a.set_zoom(z1);
            a.set_pan_x(px);
            a.set_pan_y(py);
        }
    });
    let awz = app.as_weak();
    let photo_gate = app.as_weak();
    let roi_reset = roi.clone();
    let current_reset = current.clone();
    app.on_pan_reset(move || {
        if photo_gate.upgrade().is_some_and(|a| a.get_inspection_blocked()) { return; }
        // Z and every Zoom to Fit row always drop a waiting Zoom 1:1 pressed in the Library, also at Fit and before the
        // picture has arrived (the owner's answer "14A", 13 December 2026, chose the way that reads "Z and Zoom to Fit
        // always count, even when the photo is already fitted"). A Fit leaves the zoom where it was, so
        // `roll_open::photo_shown` could not read it.
        crate::roll_open::own_zoom();
        if let Some(a) = awz.upgrade() {
            roi_reset.clear_click();
            if a.get_zoom() != 1.0 { crate::zoom_trace::input(&a, *current_reset.borrow(), false, Instant::now()); }
            a.set_zoom(1.0);
            a.set_pan_x(0.0);
            a.set_pan_y(0.0);
            a.set_cmp_pan_fx(0.0);
            a.set_cmp_pan_fy(0.0);
        }
    });
    // Single click on the photo: toggle 1:1 (one native image pixel ≈ one physical screen
    // pixel) at the click point; click again (any zoom) returns to fit. The 1:1 zoom factor
    // = native_px / (fit_logical_width × scale_factor); the shown-texture dims give the
    // native size (full-res when settled — which it is whenever you can click).
    let awz = app.as_weak();
    let sd_click = shown_dims.clone();
    let roi_click = roi.clone(); // v0.8.31 (§64): roi_src source-dim memo via RoiZoom
    let meta_click = meta.clone(); // v0.9.4 (§66/P4a): dims_requested via PerShotMeta
    let dims_req_click = dims_req_tx.clone();
    let generation_click = generation.clone();
    let li_click = last_input.clone();
    let cur_click = current.clone();
    let rot_click = rot.clone(); // v0.8.0: roi_src is UNORIENTED — swap w/h for odd effective turns
    let trace = std::env::var_os("FALCON_TRACE_INSPECTION").is_some();
    let photo_gate = app.as_weak();
    app.on_photo_clicked(move |cx, cy| {
        if photo_gate.upgrade().is_some_and(|a| a.get_inspection_blocked()) { return; }
        let Some(a) = awz.upgrade() else { return };
        if !a.get_compare() && !a.get_photo_ready() {
            return; // G1: 1:1 over a stand-in/stale frame is meaningless
        }
        li_click.set(Instant::now());
        roi_click.clear_click();
        // A click carried out (back to Fit here, or to 1:1 below) drops a Zoom 1:1 pressed in the Library and still
        // waiting, so it is never done a second time on top of the person's own; a click refused (no picture yet, or
        // nothing to zoom into) leaves it waiting (the owner, 13 December 2026: "14A").
        if (a.get_zoom() - 1.0).abs() > 0.01 {
            crate::roll_open::own_zoom();
            crate::zoom_trace::input(&a, *cur_click.borrow(), false, li_click.get());
            a.set_zoom(1.0);
            a.set_pan_x(0.0);
            a.set_pan_y(0.0);
            return;
        }
        // 1:1 = one SOURCE pixel ≈ one screen pixel. Use the source long-side (cached header probe),
        // NOT the displayed texture (ROI/detail_cap caps that below source) — else "1:1" on a
        // >detail_cap image only zooms partway. The ROI overlay then fills the zoomed region sharply.
        // G7: on a cache miss there is NO synchronous header read here any more (it blocked the UI
        // thread — a hitch on every cold 1:1 click, worse on slow/locked I/O). Fire the async dims
        // worker (deduped; settle usually pre-filled it anyway) and zoom NOW from the shown
        // texture's width: exact for sources ≤ detail_cap, a slight undershoot beyond — corrected
        // as soon as the dims land (the ROI tile then sharpens to true 1:1 regardless).
        let nw = {
            let ci = *cur_click.borrow();
            // v0.8.0: `roi_src` holds the file's UNORIENTED header dims, but `base_w`/zoom are
            // display-space (oriented) — for an odd-turns shot the displayed WIDTH maps to the
            // source HEIGHT, so pick the ORIENTED source width (mirrors `step_zoom_pct`). The
            // `shown_dims` fallback is already oriented (the presented texture's size).
            let eff = rot_click.effective(ci);
            let cached = roi_click
                .src
                .borrow()
                .get(&ci)
                .map(|&(w, h)| if eff & 1 == 1 { h } else { w })
                .filter(|&w| w > 0);
            if cached.is_none() && meta_click.dims_requested.borrow_mut().insert(ci) {
                let _ = dims_req_click.send((ci, generation_click.load(Ordering::Relaxed)));
            }
            cached.unwrap_or_else(|| sd_click.borrow().0)
        };
        let bw = a.get_inspect_base_w();
        let sf = a.window().scale_factor();
        if bw <= 0.0 || nw == 0 || sf <= 0.0 {
            return;
        }
        let z1 = (nw as f32 / (bw * sf)).clamp(1.0, MAX_ZOOM);
        if (z1 - 1.0).abs() < 0.01 {
            return; // image already fits at (near) native res — nothing to zoom into
        }
        let (sw, sh) = (a.get_stage_w(), a.get_stage_h());
        let bh = a.get_inspect_base_h();
        let (fx, fy) = point_in_photo(&a, cx, cy);
        let (w1, h1) = (bw * z1, bh * z1);
        let (mut px, mut py) = (cx - fx * w1 - (sw - w1) / 2.0, cy - fy * h1 - (sh - h1) / 2.0);
        clamp_pan(&mut px, &mut py, w1, h1, sw, sh);
        crate::roll_open::own_zoom();
        crate::zoom_trace::input(&a, *cur_click.borrow(), false, li_click.get());
        a.set_zoom(z1);
        a.set_pan_x(px);
        a.set_pan_y(py);
        if !a.get_compare() {
            let index = *cur_click.borrow();
            roi_click.remember_click(&a, li_click.get(), generation_click.load(Ordering::Relaxed), [index, index], &rot_click);
        }
        if trace { log_event(&format!("inspection: click accepted opening={} ready={} zoom={z1:.3}",
            a.get_opening_photo(), a.get_photo_ready())); }
    });

}

/// One Slint wheel line is 60 logical pixels. High-resolution devices can send parts of a line.
const WHEEL_NOTCH_PX: f64 = 60.0;

/// Where a trackpad pinch's steps went ([`pinch`]): the photo's zoom at that point of the stage, the Library's tiles at
/// that point of the roll, or nowhere (the wheel would not reach the roll there).
#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Pinched {
    Photo(f32, f32),
    Tiles(f32, f32),
    Refused,
}

/// The line the log gets for a pinch of `steps` that went to `went` (`frame_control.rs`'s `PinchGesture` arm): the
/// photo view's line as it always read, the Library's its own.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn pinch_log(steps: i32, went: Pinched) -> String {
    match went {
        Pinched::Photo(cx, cy) => format!("pinch-zoom (macOS): {steps} step(s) at ({cx:.0},{cy:.0})"),
        Pinched::Tiles(x, y) => format!("pinch (macOS): {steps} step(s) on the Library's tile size at ({x:.0},{y:.0})"),
        Pinched::Refused => format!("pinch (macOS): {steps} step(s) refused: Ctrl with the wheel would not reach the Library's roll there"),
    }
}

#[cfg(any(target_os = "macos", test))]
thread_local! {
    /// The roll's answer to a pinch's probe ([`roll_pinch_point`]): the point the wheel reached it at.
    static PROBED: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
}

/// THE TRACKPAD PINCH (macOS: `frame_control.rs`'s `PinchGesture` arm turns the magnification into `steps`, each one
/// wheel notch, positive while the fingers move apart): the twin of Ctrl with the wheel in each view, with nothing new
/// decided.
/// - The photo view: each step is one `zoom-at` at the stage's pointer (`stage_cursor`; the sentinel (-1, -1), a stage
///   never hovered this session, is the stage's centre), Ctrl with the wheel's anchor, clamp and detail path, 1 in and
///   -1 out.
/// - The Library: each step is one notch of Ctrl with the wheel there, through its door (`roll-size-wheel`): a wheel
///   step of [`WHEEL_NOTCH_PX`], positive for the fingers apart (the wheel's direction that zooms the photo view in makes
///   the tiles larger: `PhotoColumns::step`), at the point where a still wheel event sent at the pointer reaches the
///   roll ([`roll_pinch_point`]), the same anchor as Ctrl with the wheel; where that event does not reach the roll,
///   the size stays; with no place of the pointer known, the middle of the roll's view is used unless a dialog is
///   up ([`roll_pinch_point`]). It never reaches the photo's zoom.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn pinch(app: &MainWindow, steps: i32, stage_cursor: (f32, f32)) -> Pinched {
    let dir = if steps > 0 { 1.0 } else { -1.0 };
    if app.get_library_mounted() {
        let Some((x, y)) = roll_pinch_point(app) else { return Pinched::Refused };
        for _ in 0..steps.abs() {
            app.invoke_roll_size_wheel((dir * WHEEL_NOTCH_PX) as f32, x, y);
        }
        return Pinched::Tiles(x, y);
    }
    let (cx, cy) = if stage_cursor.0 < 0.0 || stage_cursor.1 < 0.0 {
        (app.get_stage_w() / 2.0, app.get_stage_h() / 2.0)
    } else {
        stage_cursor
    };
    for _ in 0..steps.abs() {
        app.invoke_zoom_at(cx, cy, dir as f32); // the EXACT ctrl+wheel anchor/clamp/detail path
    }
    Pinched::Photo(cx, cy)
}

/// WHERE CTRL WITH THE WHEEL WOULD CHANGE THE TILE SIZE NOW, for a pinch (the pinch carries no point of its own): a still
/// wheel event (no step) goes through the window's own input at the pointer's place in the window (`tile_rows`'s note of
/// winit's own pointer events), with `roll-pinch-probe` on; if it reaches the roll's pointer layer, as a wheel there
/// would, the layer hands its point to the size door (`roll.slint`), which keeps it here ([`wire_roll_size`]). Whatever
/// takes that still event first (a panel, a menu, a dialog's layer; its own wheel handler receives it, with no step)
/// or no roll under the pointer: `None`, refused. With no place of the pointer in the window known at all (no pointer event yet), the middle of the roll's view,
/// unless a dialog is up (its layer takes the wheel over the whole window). The main session's decision, 7 December
/// 2026: the middle only where the place is not known.
#[cfg(any(target_os = "macos", test))]
fn roll_pinch_point(app: &MainWindow) -> Option<(f32, f32)> {
    let Some(position) = crate::tile_rows::pointer_in(app.window()) else {
        return (!app.get_modal_open()).then(|| (app.get_roll_view_w() / 2.0, app.get_roll_view_h() / 2.0));
    };
    PROBED.with(|p| p.set(None));
    app.set_roll_pinch_probe(true);
    app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: 0.0 });
    app.set_roll_pinch_probe(false);
    PROBED.with(Cell::take)
}

/// The remembered target and the value displayed by the existing size switch can differ.
/// Keep them per window. A preset written by the switch becomes the new target.
#[derive(Default)]
pub(crate) struct RollSize {
    target: Cell<f32>,
    published: Cell<Option<f32>>,
    viewport: Cell<Option<crate::roll_layout::Viewport>>,
}
impl RollSize {
    pub(crate) fn target(&self, app: &MainWindow) -> f32 {
        let visible = app.get_roll_tile_w();
        if self.published.get() == Some(visible) { self.target.get() } else { visible }
    }
    pub(crate) fn viewport(app: &MainWindow) -> crate::roll_layout::Viewport {
        crate::roll_layout::Viewport {
            width: f64::from(app.get_roll_view_w()),
            scale: f64::from(app.window().scale_factor()),
            bar_inset: if app.get_roll_bar_on_edge() { crate::roll_layout::BAR_INSET_EDGE } else { crate::roll_layout::BAR_INSET },
        }
    }
    fn publish(&self, app: &MainWindow, view: crate::roll_layout::Viewport, target: f32,
        columns: &crate::roll_layout::PhotoColumns) {
        let visible = columns.switch_value(f64::from(target)) as f32;
        self.target.set(target);
        self.viewport.set(Some(view));
        self.published.set(Some(visible));
        if app.get_roll_tile_w() != visible { app.set_roll_tile_w(visible); }
    }
    pub(crate) fn sync(&self, app: &MainWindow, view: crate::roll_layout::Viewport) -> f32 {
        let target = self.target(app);
        if view.width > 0. && (self.viewport.get() != Some(view) || self.published.get() != Some(app.get_roll_tile_w())) {
            self.publish(app, view, target, &view.photo_columns());
        }
        target
    }
    pub(crate) fn remembered_settings(&self, app: &MainWindow, mut settings: support::Settings) -> support::Settings {
        settings.roll_tile_w = self.target(app);
        settings
    }
}

pub(crate) fn wire_roll_size(app: &MainWindow, last_input: &Rc<Cell<Instant>>, sizes: Rc<RollSize>,
    anchor: impl Fn(&MainWindow, f32, f32) + 'static) {
    let weak = app.as_weak();
    let li_size = last_input.clone();
    let carry = Cell::new(None);
    app.on_roll_size_wheel(move |delta, x, y| {
        let Some(app) = weak.upgrade() else { return };
        // A pinch's probe reached the roll (`roll_pinch_point`): its point is kept, nothing changes.
        #[cfg(any(target_os = "macos", test))]
        if app.get_roll_pinch_probe() {
            PROBED.with(|p| p.set(Some((x, y))));
            return;
        }
        let view = RollSize::viewport(&app);
        if delta == 0. || view.width <= 0. { return; }
        let target = sizes.target(&app);
        let remainder = match carry.get() {
            Some((old_view, old_target, px)) if old_view == view && old_target == target && f64::signum(px) == f64::from(delta).signum() => px,
            _ => 0.,
        };
        let px = remainder + f64::from(delta);
        let steps = (px / WHEEL_NOTCH_PX).trunc() as i32;
        if steps != 0 {
            let columns = view.photo_columns();
            if let Some(next) = columns.step(f64::from(target), steps) {
                li_size.set(Instant::now());
                anchor(&app, x, y);
                sizes.publish(&app, view, next as f32, &columns);
            }
        }
        carry.set(Some((view, sizes.target(&app), px % WHEEL_NOTCH_PX)));
    });
}

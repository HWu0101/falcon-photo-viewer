//! Current-photo inspection is independent of background collection discovery.
//! Kept separate so real pointer events can exercise the production handlers in tests.
//! Every callback here refuses only while `inspection-blocked` holds (a dialog or the welcome
//! guide). The unfinished-boundary wait `modal-open` adds does not apply, and a menu owns the pointer through its own
//! overlay, so the Fit key and the Mac menu rows keep working while a menu is open, as before.
//! A Zoom 1:1 pressed in the Library that still waits for its photo's picture (`roll_open::own_zoom`) is dropped only by
//! a zoom of the person's own that Falcon carries out (the owner, 13 December 2026: "14A"): a wheel notch or a pinch
//! that changes the zoom (`zoom-at`), a click on the photo or the Zoom 1:1 row that zooms to 1:1 or back to
//! Fit (`photo-clicked`), and always Z and every Zoom to Fit row past the dialogs' gate (`pan-reset`), also at Fit and
//! before the picture has arrived. A zoom refused because the picture has not arrived, or a notch the range swallows,
//! leaves it waiting. The panel and navigator use the same handlers for Fit and explicit zoom choices.
use crate::*;

/// Position within the picture actually drawn under the pointer. At Fit a rounded
/// preview box can contain a slightly narrower texture; at zoom all tiers fill the box.
fn point_in_photo(app: &MainWindow, cx: f32, cy: f32) -> (f32, f32) {
    let size = app.get_photo().size();
    let [x, y, w, h] = crate::soft_edge_wire::photo_rect(app.get_photo_registered(),
        [app.get_img_x(), app.get_img_y(), app.get_img_w(), app.get_img_h()], (size.width, size.height));
    (if w > 0.0 { (cx - x) / w } else { 0.5 }, if h > 0.0 { (cy - y) / h } else { 0.5 })
}

const ABSOLUTE: i32 = 4;
const MAX_PCT: f32 = 1600.0;

/// A pointer belongs to one photo until its source size arrives. The centre of
/// an inspected view travels between photos. Keep the last *placed* rectangle:
/// Slint has already resized the base by the time reflow runs, and a provisional
/// preview may already have clamped away one of the pan axes.
#[derive(Clone, Copy)]
pub(crate) enum ZoomAnchor {
    Pointer {
        photo: usize,
        turns: u8,
        raw: bool,
        // None for the navigator: aim for the centre even if the stage
        // resizes while the source dimensions are still on their way.
        stage: Option<(f32, f32)>,
        fraction: (f32, f32),
    },
    Centre { pan: (f32, f32), size: (f32, f32) },
}

impl ZoomAnchor {
    fn capture(app: &MainWindow, index: usize, rot: &RotState, x: f32, y: f32) -> Self {
        Self::Pointer {
            photo: index, turns: rot.effective(index), raw: app.get_raw_mode(),
            stage: Some((x, y)), fraction: point_in_photo(app, x, y),
        }
    }

    fn centre(app: &MainWindow) -> Self {
        Self::Centre { pan: (app.get_pan_x(), app.get_pan_y()), size: (app.get_img_w(), app.get_img_h()) }
    }
}

/// Reset the single-photo request as well as the scale shared with Compare.
pub(crate) fn reset(app: &MainWindow) {
    app.set_zoom_mode(0);
    app.set_zoom_request_pct(0.0);
    app.set_zoom(1.0);
    if !app.get_compare() && app.get_zoom_fit_pct() > 0.0 {
        app.set_zoom_pct(app.get_zoom_fit_pct().round() as i32);
    }
    app.set_pan_x(0.0);
    app.set_pan_y(0.0);
}

fn place(app: &MainWindow, z: f32, anchor: ZoomAnchor) {
    if z <= 0.0 || !z.is_finite() { return; }
    if app.get_zoom() != z { app.set_zoom(z); }
    let (sw, sh) = (app.get_stage_w(), app.get_stage_h());
    let (w, h) = (app.get_img_w(), app.get_img_h());
    let (mut px, mut py) = match anchor {
        ZoomAnchor::Pointer { stage, fraction, .. } => {
            let (x, y) = stage.unwrap_or((sw / 2.0, sh / 2.0));
            (x - fraction.0 * w - (sw - w) / 2.0, y - fraction.1 * h - (sh - h) / 2.0)
        }
        ZoomAnchor::Centre { pan, size } => {
            // Keep the exact offset when only the surrounding stage changed.
            let carry = |p, old, new| if old > 0.0 && old != new { p * (new / old) } else { p };
            (carry(pan.0, size.0, w), carry(pan.1, size.1, h))
        }
    };
    clamp_pan(&mut px, &mut py, w, h, sw, sh);
    if px != app.get_pan_x() { app.set_pan_x(px); }
    if py != app.get_pan_y() { app.set_pan_y(py); }
    let fit = app.get_zoom_fit_pct();
    if fit > 0.0 && !app.get_compare() {
        let pct = (fit * z).round() as i32;
        if app.get_zoom_pct() != pct { app.set_zoom_pct(pct); }
    }
}

fn scale_for(app: &MainWindow, mode: i32, pct: f32, fit: f32) -> Option<f32> {
    let (bw, bh) = (app.get_inspect_base_w(), app.get_inspect_base_h());
    if bw <= 0.0 || bh <= 0.0 { return None; }
    let width = app.get_stage_w() / bw;
    let height = app.get_stage_h() / bh;
    match mode {
        1 => Some(width),
        2 => Some(height),
        3 => Some(width.max(height)),
        ABSOLUTE if fit > 0.0 => Some(pct / fit),
        _ => None,
    }
}

/// Re-evaluate the choice on the same tick that presents a photo or learns
/// its source dimensions. Never resize the outgoing photo during a sharp hold.
pub(crate) fn reflow(app: &MainWindow, roi: &RoiZoom, index: usize, rot: &RotState) {
    let mode = app.get_zoom_mode();
    if app.get_compare() || mode == 0 {
        roi.zoom_anchor.set(None);
        return;
    }
    if let Some(ZoomAnchor::Pointer { photo, turns, raw, .. }) = roi.zoom_anchor.get() {
        if photo != index || turns != rot.effective(index) || raw != app.get_raw_mode() {
            roi.zoom_anchor.set(None);
        }
    }
    if !app.get_photo_ready() { return; }
    let fit = app.get_zoom_fit_pct();
    let mut pct = app.get_zoom_request_pct();
    if mode == ABSOLUTE && fit > 0.0 && pct == 0.0 {
        // A navigator click doubled Fit before the header arrived. If Fit
        // itself reaches the limit, capping the step would shrink the photo.
        if fit >= MAX_PCT && app.get_zoom() == 2.0
            && matches!(roi.zoom_anchor.get(), Some(ZoomAnchor::Pointer { stage: None, .. })) {
            reset(app);
            roi.zoom_anchor.set(None);
            return;
        }
        // Wheel steps and navigator clicks made before measurement were relative
        // to the displayed rectangle. Now express them in source pixels.
        pct = (app.get_zoom() * fit).clamp(1.0, MAX_PCT);
        app.set_zoom_request_pct(pct);
    }
    if let Some(z) = scale_for(app, mode, pct, fit) {
        let anchor = roi.zoom_anchor.get().unwrap_or_else(|| ZoomAnchor::centre(app));
        place(app, z, anchor);
        roi.zoom_anchor.set(Some(ZoomAnchor::centre(app)));
    }
}

/// For direct input between presentations the frame's measured fit is preferred.
/// A cached header also works before the first measurement. An unverified preview
/// can give an immediate provisional size but cannot establish a source percentage.
fn input_fit(app: &MainWindow, roi: &RoiZoom, index: usize, rot: &RotState, shown: (u32, u32)) -> (f32, bool) {
    if app.get_zoom_fit_pct() > 0.0 { return (app.get_zoom_fit_pct(), true); }
    let dims = if app.get_cur_has_raw() && (app.get_raw_mode() || !app.get_cur_has_finished()) {
        roi.raw_src.borrow().get(&index).copied()
    } else {
        roi.src.borrow().get(&index).copied()
    };
    let width = dims.map(|(w, h)| if rot.effective(index) & 1 == 1 { h } else { w }).filter(|&w| w > 0);
    let nw = width.unwrap_or(shown.0);
    let fit = if nw > 0 { app.get_inspect_base_w() * app.window().scale_factor() * 100.0 / nw as f32 } else { 0.0 };
    (fit, width.is_some())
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
    let drag = Rc::new(Cell::new((0., 0., 0., 0.)));
    let drag_start = drag.clone();
    app.on_pan_start(move || {
        if photo_gate.upgrade().is_some_and(|a| a.get_inspection_blocked()) { return; }
        if let Some(a) = awz.upgrade() {
            if !a.get_compare() && !a.get_photo_ready() {
                return;
            }
            roi_press.clear_click();
            *pap.borrow_mut() = (a.get_pan_x(), a.get_pan_y());
            drag_start.set((a.get_pan_x(), a.get_pan_y(), 0., 0.));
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
            // The event carries travel since press. If the source arrived
            // mid-drag, continue from the newly placed photo on this move.
            let (last_x, last_y, last_dx, last_dy) = drag.get();
            if (last_x, last_y) != (a.get_pan_x(), a.get_pan_y()) {
                *pap.borrow_mut() = (a.get_pan_x() - last_dx, a.get_pan_y() - last_dy);
            }
            let (sx, sy) = *pap.borrow();
            let (mut px, mut py) = (sx + dx, sy + dy);
            clamp_pan(&mut px, &mut py, w, h, sw, sh);
            if (px, py) != (a.get_pan_x(), a.get_pan_y()) {
                roi_pan.clear_click();
                crate::zoom_trace::moved(li_pan.get());
                if !a.get_compare() && a.get_zoom_mode() != 0 {
                    roi_pan.zoom_anchor.set(Some(ZoomAnchor::Centre { pan: (px, py), size: (w, h) }));
                }
            }
            a.set_pan_x(px);
            a.set_pan_y(py);
            drag.set((px, py, dx, dy));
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
    let sd_zoom = shown_dims.clone();
    let rot_zoom = rot.clone();
    app.on_zoom_at(move |cx, cy, delta| {
        let Some(a) = awz.upgrade() else { return };
        if a.get_inspection_blocked() || delta == 0.0 || (!a.get_compare() && !a.get_photo_ready()) {
            return;
        }
        let index = *current_zoom.borrow();
        let z0 = a.get_zoom();
        // A Mac pinch also comes here in Compare. It keeps Compare's existing
        // relative range. Single-photo wheel and pinch share the absolute range.
        let (z1, pct, pending) = if a.get_compare() {
            let Some(z) = support::zoom_notch_target(z0, delta, MAX_ZOOM) else { return };
            (z, 0.0, false)
        } else {
            let (fit, measured) = input_fit(&a, &roi_zoom, index, &rot_zoom, *sd_zoom.borrow());
            if fit <= 0.0 { return; }
            let request = a.get_zoom_request_pct();
            // When only a preview is known its size cannot decide whether a
            // notch is legal. Keep stepping relative to Fit until measurement.
            let fit = if measured { fit } else { 100.0 };
            let old = if request > 0.0 { request } else { z0 * fit };
            // A fitting choice can itself lie beyond either end of the free range.
            if (delta > 0.0 && old >= MAX_PCT) || (delta < 0.0 && old <= 1.0) { return; }
            let Some(pct) = support::zoom_notch_target(old, delta, MAX_PCT) else { return };
            // Never divide an absolute request by the preview's Fit. Apply
            // the same (possibly clipped) step to the rectangle on screen.
            let pending = !measured && request > 0.0;
            let z = if pending { z0 * (pct / request) } else { pct / fit };
            (z, if measured || pending { pct } else { 0.0 }, pending)
        };
        // Only a notch actually carried out supersedes a pending Library 1:1
        // and holds off background publication while the person is zooming.
        crate::roll_open::own_zoom();
        li_zoom.set(Instant::now());
        roi_zoom.clear_click();
        roi_zoom.zoom_anchor.set(None);
        if z1 > 1.0 {
            let places = if a.get_compare() { [a.get_cmp_a_idx() as usize, a.get_cmp_b_idx() as usize] }
                else { [index; 2] };
            roi_zoom.sources.zoom_gesture(places);
        }
        crate::zoom_trace::input(&a, index, true, li_zoom.get());
        crate::thumb_width::gesture(li_zoom.get());
        let anchor = ZoomAnchor::capture(&a, index, &rot_zoom, cx, cy);
        if !a.get_compare() {
            if !pending && (z1 - 1.0).abs() < 0.000001 {
                reset(&a);
                return;
            }
            a.set_zoom_mode(ABSOLUTE);
            a.set_zoom_request_pct(pct);
        }
        place(&a, z1, anchor);
        if !a.get_compare() {
            roi_zoom.zoom_anchor.set(Some(if pending { anchor } else { ZoomAnchor::centre(&a) }));
        }
    });
    let awz = app.as_weak();
    let roi_reset = roi.clone();
    let current_reset = current.clone();
    app.on_pan_reset(move || {
        let Some(a) = awz.upgrade() else { return };
        if a.get_inspection_blocked() { return; }
        // Z and Zoom to Fit always drop a waiting Library 1:1, even at Fit
        // or before the picture arrives (owner answer 14A, 13 December 2026).
        crate::roll_open::own_zoom();
        roi_reset.clear_click();
        roi_reset.zoom_anchor.set(None);
        if !a.get_at_fit() { crate::zoom_trace::input(&a, *current_reset.borrow(), false, Instant::now()); }
        reset(&a);
        a.set_cmp_pan_fx(0.0);
        a.set_cmp_pan_fy(0.0);
    });

    // Panel choices and both click targets use one native-pixel calculation.
    // A click alone can bypass the ordinary short wait before a sharp tile.
    enum Target {
        Panel,
        Photo(f32, f32),
        Navigator(f32, f32),
    }
    let sd = shown_dims.clone();
    let roi = roi.clone();
    let meta = meta.clone();
    let dims_req = dims_req_tx.clone();
    let generation = generation.clone();
    let li = last_input.clone();
    let current = current.clone();
    let rot = rot.clone();
    let trace = std::env::var_os("FALCON_TRACE_INSPECTION").is_some();
    let select = Rc::new(move |a: &MainWindow, mode: i32, pct: i32, target: Target| {
        if a.get_compare() || a.get_inspection_blocked() { return; }
        if mode == 0 {
            a.invoke_pan_reset();
            return;
        }
        if !a.get_photo_ready() { return; }
        let index = *current.borrow();
        let (fit, measured) = input_fit(a, &roi, index, &rot, *sd.borrow());
        let centre = (a.get_stage_w() / 2.0, a.get_stage_h() / 2.0);
        let (pct, z, anchor) = if let Target::Navigator(u, v) = target {
            if a.get_photo_popup_open() || !a.get_navigator_mounted() || a.get_zoom() > 1.0 { return; }
            // Double the actual scale, not the rounded readout. While waiting
            // for the header keep a relative step, just as for a wheel notch.
            let old = if measured { fit * a.get_zoom() } else { a.get_zoom_request_pct() };
            if old >= MAX_PCT { return; }
            let (pct, z) = if old > 0.0 {
                let pct = (2.0 * old).clamp(1.0, MAX_PCT);
                (pct, a.get_zoom() * (pct / old))
            } else {
                (0.0, a.get_zoom() * 2.0)
            };
            let anchor = ZoomAnchor::Pointer {
                photo: index, turns: rot.effective(index), raw: a.get_raw_mode(),
                stage: None, fraction: (u, v),
            };
            (pct, z, anchor)
        } else {
            let pct = if mode == ABSOLUTE { pct.clamp(1, MAX_PCT as i32) as f32 } else { 0.0 };
            let Some(z) = scale_for(a, mode, pct, fit) else { return };
            let (cx, cy) = if let Target::Photo(x, y) = target { (x, y) } else { centre };
            (pct, z, ZoomAnchor::capture(a, index, &rot, cx, cy))
        };
        let gen_now = generation.load(Ordering::Relaxed);
        let pending = mode == ABSOLUTE && !measured;
        if pending && meta.dims_requested.borrow_mut().insert(index) {
            let _ = dims_req.send((index, gen_now));
        }
        li.set(Instant::now());
        roi.clear_click();
        crate::roll_open::own_zoom();
        crate::zoom_trace::input(a, index, false, li.get());
        a.set_zoom_mode(mode);
        a.set_zoom_request_pct(pct);
        place(a, z, anchor);
        roi.zoom_anchor.set(Some(if pending { anchor } else { ZoomAnchor::centre(a) }));
        if !matches!(target, Target::Panel) {
            roi.remember_click(a, li.get(), gen_now, [index; 2], &rot);
            if trace { log_event(&format!("inspection: click accepted opening={} ready={} zoom={z:.3}",
                a.get_opening_photo(), a.get_photo_ready())); }
        } else if z > 1.0 {
            roi.sources.zoom_gesture([index; 2]);
        }
    });
    let awz = app.as_weak();
    let choose = select.clone();
    app.on_choose_zoom(move |mode, pct| {
        if let Some(a) = awz.upgrade() { choose(&a, mode, pct, Target::Panel); }
    });
    let awz = app.as_weak();
    let navigate = select.clone();
    app.on_navigator_zoom(move |u, v| {
        if let Some(a) = awz.upgrade() { navigate(&a, ABSOLUTE, 0, Target::Navigator(u, v)); }
    });
    let awz = app.as_weak();
    app.on_photo_clicked(move |cx, cy| {
        let Some(a) = awz.upgrade() else { return };
        if !a.get_photo_ready() { return; }
        select(&a, if a.get_at_fit() { ABSOLUTE } else { 0 }, 100, Target::Photo(cx, cy));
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

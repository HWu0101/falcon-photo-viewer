//! Correlate a zoom with the first presented frame that actually covers its requested view.
//! Work stamps ride with each tile through both upload lanes. The interface only owns one
//! gesture. A wheel burst keeps its first input and the frame of its last effective notch.
use super::*;
use crate::identity::ShotId;
use crate::roi::{compare_draw_areas, stage_draw_area, visible_fraction};
use crate::soft_edge_wire::Picture;

#[derive(Clone, Copy)]
pub(crate) struct RequestTiming {
    view_due: Instant,
    click_skipped_settle: bool,
    photo_due: Instant,
    sent: Instant,
}

impl RequestTiming {
    fn new(view: Instant, photo: Instant, previous_ms: u32, skipped_click: Option<Instant>) -> Self {
        Self {
            view_due: skipped_click.unwrap_or(view + Duration::from_millis(ROI_SETTLE_MS)),
            click_skipped_settle: skipped_click.is_some(),
            photo_due: photo + roi::zoom_stillness(previous_ms),
            sent: Instant::now(),
        }
    }

    fn write_fields(&self, line: &mut String, worker: Instant, ms: impl Fn(Instant) -> f64) {
        use std::fmt::Write;
        let skipped = if self.click_skipped_settle { "yes" } else { "no" };
        // A gate that was already open at input costs zero.
        let _ = write!(line, " click_skipped_settle={skipped} view_due_at_ms={:.1} photo_due_at_ms={:.1} worker_free_dispatch_at_ms={:.1} worker_start_at_ms={:.1}",
            ms(self.view_due).max(0.), ms(self.photo_due).max(0.), ms(self.sent), ms(worker));
    }
}

pub(crate) fn request(view: Instant, photo: Instant, previous_ms: u32, skipped_click: Option<Instant>) -> Option<RequestTiming> {
    support::diagnostic_logging_enabled().then(|| RequestTiming::new(view, photo, previous_ms, skipped_click))
}

#[derive(Clone)]
pub(crate) struct TileTiming {
    request: RequestTiming,
    worker: Instant,
    pub(crate) served: &'static str,
    pub(crate) read_done: Option<Instant>,
    pub(crate) decode_done: Option<Instant>,
    pub(crate) colour_done: Option<Instant>,
    pub(crate) crop_start: Option<Instant>,
    crop_done: Option<Instant>,
    pub(crate) dispatched: Option<Instant>,
    pub(crate) queued: Option<Instant>,
    pub(crate) upload_start: Option<Instant>,
    pub(crate) upload_submit: Option<Instant>,
    pub(crate) landed: Option<Instant>,
}

impl TileTiming {
    pub(crate) fn worker(request: RequestTiming) -> Box<Self> {
        Box::new(Self {
            request,
            worker: Instant::now(),
            served: "cached-source",
            read_done: None,
            decode_done: None,
            colour_done: None,
            crop_start: None,
            crop_done: None,
            dispatched: None,
            queued: None,
            upload_start: None,
            upload_submit: None,
            landed: None,
        })
    }
}

pub(crate) fn cropped(source: Option<&TileTiming>) -> Option<Box<TileTiming>> {
    source.cloned().map(|mut timing| {
        timing.crop_done = Some(Instant::now());
        Box::new(timing)
    })
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum View {
    Single,
    A,
    B,
}
impl View {
    fn target(app: &MainWindow, current: usize) -> Option<(Self, usize)> {
        if !app.get_compare() {
            return Some((Self::Single, current));
        }
        if app.get_cmp_focus() == 1 {
            Some((Self::B, app.get_cmp_b_idx().try_into().ok()?))
        } else {
            Some((Self::A, app.get_cmp_a_idx().try_into().ok()?))
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::A => "compare-a",
            Self::B => "compare-b",
        }
    }
}

struct Gesture {
    serial: u64,
    index: usize,
    shot: ShotId,
    view: View,
    input: Instant,
    last: Instant,
    wheel: bool,
    motion: Instant,
    dims_seen: Option<Instant>,
    drawing: Option<(u64, Evidence)>,
    first: Option<(Instant, Evidence)>,
}

struct Evidence {
    hit: &'static str,
    tile: Option<Box<TileTiming>>,
}

thread_local! {
    static NEXT: Cell<u64> = const { Cell::new(0) };
    static GESTURE: RefCell<Option<Gesture>> = const { RefCell::new(None) };
}

pub(crate) fn active() -> bool {
    GESTURE.with_borrow(Option::is_some)
}
pub(crate) fn cancel() {
    GESTURE.with_borrow_mut(|g| *g = None);
}

pub(crate) fn input(app: &MainWindow, current: usize, wheel: bool, now: Instant) {
    if !support::diagnostic_logging_enabled() {
        return;
    }
    let Some((view, index)) = View::target(app, current) else {
        cancel();
        return;
    };
    let Some(shot) = identity::live_id(index) else {
        cancel();
        return;
    };
    GESTURE.with_borrow_mut(|slot| {
        if let Some(g) = slot.as_mut() {
            if wheel
                && g.wheel
                && g.shot == shot
                && g.view == view
                && now.saturating_duration_since(g.last) < Duration::from_millis(ROI_SETTLE_MS)
            {
                g.last = now;
                g.motion = now;
                g.drawing = None;
                g.first = None;
                return;
            }
            publish(g);
        }
        let serial = NEXT.with(|n| {
            n.set(n.get().wrapping_add(1));
            n.get()
        });
        *slot = Some(Gesture {
            serial,
            index,
            shot,
            view,
            input: now,
            last: now,
            motion: now,
            wheel,
            dims_seen: None,
            drawing: None,
            first: None,
        });
    });
}

pub(crate) fn moved(at: Instant) {
    GESTURE.with_borrow_mut(|slot| {
        if let Some(g) = slot.as_mut().filter(|g| g.first.is_none()) {
            g.motion = at;
            g.drawing = None;
        }
    });
}

pub(crate) fn dimensions(index: usize, at: Instant) {
    GESTURE.with_borrow_mut(|g| {
        if let Some(g) = g.as_mut().filter(|g| g.index == index) {
            g.dims_seen.get_or_insert(at);
        }
    });
}

/// Only a texture covering the entire visible part at the source tier qualifies. A partial
/// centre tile is good for panning and is deliberately still displayed by the normal picker.
fn covers(tile: &RoiTile, view: View, rect: roi::DrawArea, source: u32) -> bool {
    if tile.src_long < source { return false; }
    if view == View::Single { return roi::single_tile_covers(tile, rect); }
    tile.u0 <= rect.0 + ROI_EPS && tile.v0 <= rect.1 + ROI_EPS
        && tile.u1 >= rect.2 - ROI_EPS && tile.v1 >= rect.3 - ROI_EPS
}

fn evidence(g: &Gesture, app: &MainWindow, w: &window_state::WindowState) -> Option<Evidence> {
    let cells = &w.render.cells;
    let source = cells
        .roi
        .src
        .borrow()
        .get(&g.index)
        .copied()
        .or_else(|| cells.roi.raw_src.borrow().get(&g.index).copied())
        .map(|(a, b)| a.max(b));
    if g.view != View::Single {
        let half = if g.view == View::B {
            w.comparison.cmp_half_b.get()
        } else {
            w.comparison.cmp_half_a.get()
        };
        if half.idx != g.index as i64 || half.gen != w.folder_opening.generation().load(Ordering::Relaxed) {
            return None;
        }
    }
    let half_areas = || compare_draw_areas(app, app.get_cmp_hw(), app.get_cmp_hh());
    let (base, overlay, x, y, width, height, area) = match g.view {
        View::Single if app.get_photo_ready() => (
            app.get_photo(),
            app.get_region_active().then(|| app.get_region_photo()),
            app.get_img_x(),
            app.get_img_y(),
            app.get_img_w(),
            app.get_img_h(),
            stage_draw_area(app),
        ),
        View::A if !app.get_cmp_loading_a() => (
            app.get_photo_a(),
            app.get_region_a_active().then(|| app.get_region_photo_a()),
            app.get_cmp_a_x(),
            app.get_cmp_a_y(),
            app.get_cmp_a_w(),
            app.get_cmp_a_h(),
            half_areas().0,
        ),
        View::B if !app.get_cmp_loading_b() => (
            app.get_photo_b(),
            app.get_region_b_active().then(|| app.get_region_photo_b()),
            app.get_cmp_b_x(),
            app.get_cmp_b_y(),
            app.get_cmp_b_w(),
            app.get_cmp_b_h(),
            half_areas().1,
        ),
        _ => return None,
    };
    let rect = visible_fraction(x, y, width, height, area)?;
    if let (Some(overlay), Some(source)) = (overlay, source) {
        let drawn = Picture(overlay);
        let tiles = cells.roi.tiles.borrow();
        if let Some(tile) = tiles.iter().find(|t| {
            t.id == g.shot
                && covers(t, g.view, rect, source)
                && t.turns == w.photos.rot.effective(g.index)
                && Picture(t.img.clone()) == drawn
        }) {
            let timing = tile
                .timing
                .as_ref()
                .filter(|t| t.landed.is_some_and(|at| at >= g.input))
                .cloned();
            return Some(Evidence {
                hit: timing.as_ref().map_or("cached-tile", |t| t.served),
                tile: timing,
            });
        }
    }
    // A zoom within the base texture needs no tile. Compare this frame's actual pixel count
    // with the display size, limited by the file's native size when that is known.
    let size = base.size();
    let needed = (width.max(height) * app.window().scale_factor())
        .round()
        .min(source.unwrap_or(u32::MAX) as f32);
    (needed > 0.0 && size.width.max(size.height) as f32 >= needed).then_some(Evidence {
        hit: "base-image",
        tile: None,
    })
}

pub(crate) fn drawn(app: &MainWindow, w: &window_state::WindowState) {
    let Some(frame) = i_slint_renderer_femtovg::frame_trace::current_frame() else {
        return;
    };
    GESTURE.with_borrow_mut(|slot| {
        let Some(g) = slot.as_mut() else { return };
        if !app.get_photo_view_shown()
            || View::target(app, *w.photos.current.borrow()) != Some((g.view, g.index))
            || identity::live_id(g.index) != Some(g.shot)
        {
            publish(g);
            *slot = None;
            return;
        }
        if g.first.is_some() {
            return;
        }
        if g.dims_seen.is_none() && w.render.cells.roi.src.borrow().get(&g.index).is_some() {
            g.dims_seen = Some(Instant::now());
        }
        g.drawing = evidence(g, app, w).map(|e| (frame, e));
    });
}

pub(crate) fn presented(frame: u64, at: Instant) {
    GESTURE.with_borrow_mut(|slot| {
        let Some(g) = slot.as_mut() else { return };
        if g.drawing.as_ref().is_none_or(|(f, _)| *f != frame) {
            return;
        }
        let Some((_, e)) = g.drawing.take() else { return };
        g.first = Some((at, e));
        let quiet = g.last + Duration::from_millis(ROI_SETTLE_MS);
        if g.wheel && at < quiet {
            // A later notch before the existing settle interval ends supersedes this view.
            // Keep the actual present timestamp, even if there is no subsequent frame.
            let (serial, last) = (g.serial, g.last);
            slint::Timer::single_shot(quiet.saturating_duration_since(Instant::now()), move || {
                GESTURE.with_borrow_mut(|slot| {
                    if let Some(g) = slot.as_mut().filter(|g| g.serial == serial && g.last == last) {
                        publish(g);
                        *slot = None;
                    }
                });
            });
        } else {
            publish(g);
            *slot = None;
        }
    });
}

fn publish(g: &mut Gesture) {
    let Some((at, e)) = g.first.take() else { return };
    if !support::diagnostic_logging_enabled() {
        return;
    }
    use std::fmt::Write;
    let ms = |t: Instant| -> f64 {
        if t >= g.input {
            (t - g.input).as_secs_f64() * 1000.0
        } else {
            -(g.input - t).as_secs_f64() * 1000.0
        }
    };
    let mut line = format!(
        "zoom-first-sharp gesture={} id={} view={} hit={} last_input_at_ms={:.1} last_motion_at_ms={:.1}",
        g.serial,
        g.index,
        g.view.name(),
        e.hit,
        ms(g.last),
        ms(g.motion)
    );
    if let Some(t) = g.dims_seen {
        let _ = write!(line, " dims_seen_at_ms={:.1}", ms(t));
    }
    if let Some(t) = e.tile {
        t.request.write_fields(&mut line, t.worker, ms);
        // Work started before input (for example, a joined preparation) can have a negative timestamp.
        for (name, value) in [
            ("file_read_done", t.read_done),
            ("decode_done", t.decode_done),
            ("colour_done", t.colour_done),
            ("crop_start", t.crop_start),
            ("crop_done", t.crop_done),
            ("crop_batch_sent", t.dispatched),
            ("upload_queued", t.queued),
            ("upload_start", t.upload_start),
            ("upload_submit", t.upload_submit),
            ("tile_landed", t.landed),
        ] {
            if let Some(value) = value {
                let _ = write!(line, " {name}_at_ms={:.1}", ms(value));
            }
        }
    } else {
        line.push_str(" click_skipped_settle=no");
    }
    let _ = write!(line, " presented_at_ms={:.1} total_ms={:.1}", ms(at), ms(at));
    log_event(&line);
}


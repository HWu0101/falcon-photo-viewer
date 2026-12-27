// ─────────────────────────────────────────────────────────────────────────────
// v0.8.45 (Fix 2): headless tooltip-geometry rig — the G11 shared-tooltip hosts
// report their centre-x to the Tip global from `changed has-hover`; the window-root
// tiplayer centres on it. The user field report (v0.8.44): settings aligned, the
// misalignment GREW rightward, compare A/B "very far away" — a coordinate-space
// smell. This rig instantiates the REAL MainWindow under the testing platform
// (no event loop, no GPU), dispatches synthetic pointer moves at each wired
// title-bar button's centre, flushes the change handlers, and asserts the
// reported cx == the button's true window-space centre. It measures the exact
// expression the live app runs, so it discriminates "reporting-expression bug"
// from "environment (DPI/backend) bug".
//
// Convention note: main.rs's test module is deliberately UI-free; this module is
// the deliberate exception — UI geometry can only be measured on the UI.
// ─────────────────────────────────────────────────────────────────────────────
use slint::ComponentHandle;

use crate::identity::AtPlace; // the units read and fill a per-photo map that workers share by place

use crate::confirm_dialog::ConfirmKind;
use crate::test_rig::{ask_confirm, click_button as click, confirm_step, hover, key};
use crate::ui;

/// This file's window: 1200 x 800 with motion ON (its rows step the animations with the mocked clock).
pub(super) fn boot() -> ui::MainWindow {
    crate::test_rig::boot_moving(1200.0, 800.0)
}

slint::slint! {
    import { BriefCellMetrics } from "../tests/fixtures/brief_cell_metrics.slint";
    import { GlassPanelProbe } from "../tests/fixtures/glass_panel_probe.slint";
    import { GlassRowProbe } from "../tests/fixtures/glass_row_probe.slint";
    import { IconInkProbe } from "../tests/fixtures/icon_ink_probe.slint";
    export { BriefCellMetrics, GlassPanelProbe, GlassRowProbe, IconInkProbe }
}

#[path = "zoom_spot_tests.rs"]
mod zoom_spot;
#[path = "info_hover_glass_tests.rs"]
mod info_hover_glass;

// The rows, one child file a surface (`tipgeom_<surface>_tests.rs`); each reaches this file's helpers through
// `use super::*;`.
#[path = "tipgeom_display_tests.rs"]
mod display;
#[path = "tipgeom_events_toasts_tests.rs"]
mod events_toasts;
#[path = "tipgeom_export_dialogs_tests.rs"]
mod export_dialogs;
#[path = "tipgeom_glass_tests.rs"]
mod glass;
#[path = "tipgeom_info_develop_tests.rs"]
mod info_develop;
#[path = "tipgeom_keys_compare_tests.rs"]
mod keys_compare;
#[path = "tipgeom_menus_tests.rs"]
mod menus;
#[path = "tipgeom_review_tests.rs"]
mod review;
#[path = "tipgeom_settings_tests.rs"]
mod settings;
#[path = "tipgeom_stage_tests.rs"]
mod stage;
#[path = "tipgeom_strip_grid_tests.rs"]
mod strip_grid;
#[path = "tipgeom_theme_pixels_tests.rs"]
mod theme_pixels;
#[path = "tipgeom_title_bar_tests.rs"]
mod title_bar;

/// Language packs (round 2, batch 5): the info panel's settle step on a real MainWindow — the rig
/// `expand_after_collapsed_navigation_renders_blank_not_the_previous_shot` and
/// `colour_chip_blanks_until_the_gamut_probe_lands` drive, packed so a test can fill the EXIF cache
/// and settle on a shot. Every tick is a settled one; the request channels' receivers stay alive.
struct ExifPanelRig {
    last_motion: std::cell::RefCell<std::time::Instant>,
    now: std::time::Instant,
    last_mounted: std::cell::Cell<bool>,
    exif_built: std::cell::Cell<Option<(usize, bool, u32)>>,
    cs_built: std::cell::Cell<Option<crate::meta::ColorChipSignature>>,
    exif_cache: std::cell::RefCell<std::collections::HashMap<usize, Vec<(String, String)>>>,
    exif_requested: std::cell::RefCell<std::collections::HashSet<usize>>,
    exif_retry: std::cell::RefCell<std::collections::HashMap<usize, crate::photo_details::ExifRetry>>,
    exif_tx: std::sync::mpsc::Sender<(usize, u64, u8)>,
    _exif_rx: std::sync::mpsc::Receiver<(usize, u64, u8)>,
    roi_src: std::cell::RefCell<crate::roi::SourceDims>,
    dims_requested: std::cell::RefCell<std::collections::HashSet<usize>>,
    dims_tx: std::sync::mpsc::Sender<(usize, u64)>,
    _dims_rx: std::sync::mpsc::Receiver<(usize, u64)>,
    wb_cache: std::cell::RefCell<std::collections::HashMap<usize, Option<u32>>>,
    wb_requested: std::cell::RefCell<std::collections::HashSet<usize>>,
    wb_tx: std::sync::mpsc::Sender<(usize, u64, std::path::PathBuf, bool)>,
    _wb_rx: std::sync::mpsc::Receiver<(usize, u64, std::path::PathBuf, bool)>,
    exif_model: std::rc::Rc<slint::VecModel<ui::ExifRow>>,
    output_gamut: std::sync::atomic::AtomicU32,
    shot_gamut: std::cell::RefCell<crate::meta::ShotGamuts>,
    rot: crate::RotState,
    file_gamuts: crate::meta::FileGamuts,
}

impl ExifPanelRig {
    fn new(app: &ui::MainWindow) -> Self {
        let (exif_tx, _exif_rx) = std::sync::mpsc::channel();
        let (dims_tx, _dims_rx) = std::sync::mpsc::channel();
        let (wb_tx, _wb_rx) = std::sync::mpsc::channel();
        let last_motion = std::time::Instant::now();
        let rig = ExifPanelRig {
            last_motion: std::cell::RefCell::new(last_motion),
            now: last_motion + std::time::Duration::from_secs(1), // settled (>= SETTLE_MS)
            last_mounted: std::cell::Cell::new(true),
            exif_built: std::cell::Cell::new(None),
            cs_built: std::cell::Cell::new(None),
            exif_cache: Default::default(),
            exif_requested: Default::default(),
            exif_retry: Default::default(),
            exif_tx,
            _exif_rx,
            roi_src: Default::default(),
            dims_requested: Default::default(),
            dims_tx,
            _dims_rx,
            wb_cache: Default::default(),
            wb_requested: Default::default(),
            wb_tx,
            _wb_rx,
            exif_model: std::rc::Rc::new(slint::VecModel::default()),
            output_gamut: std::sync::atomic::AtomicU32::new(0),
            shot_gamut: Default::default(),
            rot: crate::RotState::new(true),
            file_gamuts: crate::meta::FileGamuts::default(),
        };
        app.set_exif_rows(rig.exif_model.clone().into());
        rig
    }

    /// Settle on shot `c` and rebuild the panel from the cache (as a landed parse does).
    fn settle(&self, app: &ui::MainWindow, c: usize) {
        self.exif_built.set(None);
        crate::photo_details::step_settle_exif(
            app, c, self.now, true, 1, &[], &self.last_motion, &self.last_mounted, &self.exif_built,
            &self.cs_built, &self.exif_cache, &self.exif_requested, &self.exif_retry, &self.exif_tx,
            &self.roi_src, &self.dims_requested, &self.dims_tx, &self.wb_cache, &self.wb_requested,
            &self.wb_tx, &self.exif_model, &self.output_gamut, &self.shot_gamut, &self.rot,
            &self.file_gamuts,
        );
    }

    /// The expanded list as published: (drawn label, value) per row.
    fn rows(&self) -> Vec<(String, String)> {
        use slint::Model;
        self.exif_model.iter().map(|r| (r.k.to_string(), r.v.to_string())).collect()
    }
}

fn exif_pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// The parts of `apply_scan` a kept view and a kept scroll pass through, in its order, around a real
/// list change. `kept_tiles_return_after_the_clear` and `a_landings_scroll_is_read_first_and_held_beside_its_steps`
/// pin that order in the app, whose closures no rig can reach.
pub(super) struct LandingRig {
    fast: crate::FastTier,
    detail: crate::DetailTier,
    pub(super) film: crate::Film,
    pub(super) roi: crate::RoiZoom,
    rot: crate::RotState,
    meta: crate::meta::PerShotMeta,
    l2: std::cell::RefCell<crate::L2Store>,
    undo: std::cell::RefCell<crate::UndoRedo>,
    pub(super) view: crate::view::ViewReset,
    del_pending: std::cell::RefCell<crate::DelPending>,
    pub(super) halves: (std::cell::Cell<usize>, std::cell::Cell<usize>),
    pub(super) current: std::cell::RefCell<usize>,
    pub(super) folder_gen: std::cell::Cell<u64>,
    /// R46: the file half of the history, for what the person brought back (`brought_back`).
    history: std::cell::RefCell<crate::support::FileHistory>,
}

impl LandingRig {
    pub(super) fn new(current: usize) -> Self {
        use std::cell::{Cell, RefCell};
        Self {
            fast: crate::FastTier::new(),
            detail: crate::DetailTier::new(),
            film: crate::Film::new(),
            roi: crate::RoiZoom::new(),
            rot: crate::RotState::new(true),
            meta: crate::meta::PerShotMeta::new(200),
            l2: RefCell::new(crate::L2Store::new(1 << 30, 16 << 30)),
            undo: RefCell::new(crate::UndoRedo::default()),
            view: crate::view::ViewReset::for_test(),
            del_pending: RefCell::new(None),
            halves: (Cell::new(0), Cell::new(0)),
            current: RefCell::new(current),
            folder_gen: Cell::new(1),
            history: RefCell::new(Default::default()),
        }
    }

    /// Compare as `apply_scan` reads it.
    pub(super) fn pair(&self, app: &ui::MainWindow) -> Option<crate::support::ComparePair> {
        self.view.compare.get().then(|| crate::support::ComparePair { a: self.halves.0.get(), b: self.halves.1.get(), focus: app.get_cmp_focus() })
    }

    /// One landing from `old` to `new`, on `start`. The tiles are what's in `roi.tiles` then.
    pub(super) fn land(&self, app: &ui::MainWindow, old: &[crate::Shot], new: &[crate::Shot], start: usize, tiles: &[crate::RoiTile]) -> Option<crate::photo_open::KeptScroll> {
        self.land_settled(app, old, new, start, crate::photo_open::compare_landing(old, new, self.pair(app), &[]), tiles)
    }

    /// The same, with what the landing has already worked out for Compare.
    pub(super) fn land_settled(&self, app: &ui::MainWindow, old: &[crate::Shot], new: &[crate::Shot], start: usize, compare: crate::photo_open::CompareLanding, tiles: &[crate::RoiTile]) -> Option<crate::photo_open::KeptScroll> {
        let t0 = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000);
        let stamps = |list: &[crate::Shot]| -> crate::support::ListingStamps {
            list.iter().map(|s| (s.jpg.clone().unwrap(), (4u64, t0))).collect()
        };
        self.land_listed(app, (old, &stamps(old)), (new, &stamps(new)), start, compare, tiles)
    }

    /// The same, with each list's stamps as a real listing read them: the refresh on coming back.
    fn land_listed(&self, app: &ui::MainWindow, old: (&[crate::Shot], &crate::support::ListingStamps), new: (&[crate::Shot], &crate::support::ListingStamps), start: usize, compare: crate::photo_open::CompareLanding, tiles: &[crate::RoiTile]) -> Option<crate::photo_open::KeptScroll> {
        let ((old, old_stamps), (new, new_stamps)) = (old, new);
        let before = self.folder_gen.get();
        let caches = (&self.fast, &self.detail, &self.film, &self.roi);
        let carry = crate::photo_open::RescanCarry::take((old, new), &mut crate::identity::test_live(old.len()), (old_stamps, new_stamps), start, caches, &self.l2, &self.rot, &self.undo, (&self.meta, before));
        let kept_view = carry.keep_view(app.get_zoom(), (app.get_pan_x(), app.get_pan_y()), *self.current.borrow(), compare, tiles);
        let kept_scroll = carry.keep_scroll(*self.current.borrow(), before, crate::photo_open::pending_edges(app).0, self.view.free_scroll());
        // Commit 11: where the tiles are on screen, read as `apply_scan` reads it, beside the scroll.
        let slide_from = kept_scroll.as_ref().map(|kept| {
            let (strip, grid) = crate::tile_slide::seen(app, old.len(), &self.film, self.view.film_pos.get());
            crate::tile_slide::SlideFrom::read(kept.identity(), new.len(), strip, grid, &self.film.slide.borrow())
        });
        self.folder_gen.set(before + 1);
        self.roi.on_folder_swap();
        *self.current.borrow_mut() = start;
        self.view.reset_for_swap(start);
        crate::reset_transient_ui(app, &self.del_pending, false);
        carry.restore(caches, &self.l2, &self.rot, &self.undo, (&self.meta, before + 1));
        if let Some(kept) = kept_view {
            kept.restore(app, &self.view.compare, (&self.halves.0, &self.halves.1), &self.roi);
        }
        if let Some(strip) = kept_scroll.as_ref().and_then(|kept| kept.strip) {
            self.view.restore_free_scroll(strip);
        }
        // R46: the blue edge, as `apply_scan` hands it what the person brought back, on the settled stage.
        let brought = std::mem::take(&mut self.history.borrow_mut().brought_back);
        let stage = crate::blue_edge::Stage { current: *self.current.borrow(), halves: self.view.compare.get().then(|| (self.halves.0.get(), self.halves.1.get())) };
        self.film.edge.borrow_mut().landed(kept_scroll.as_ref().map(|kept| kept.identity()), &brought, new, stage);
        self.film.slide.borrow_mut().landed(slide_from);
        kept_scroll
    }

    /// The next tick's first step, as an arrow's step runs it.
    pub(super) fn bookkeeping(&self, app: &ui::MainWindow, shots: &[crate::Shot]) -> usize {
        use std::cell::RefCell;
        let c = crate::navigation::step_bookkeeping(
            app, std::time::Instant::now(), &self.current, &self.view.last_seen, &RefCell::new(std::time::Instant::now()),
            &self.roi.region, &self.roi.tiles, shots, &RefCell::new(vec![0; shots.len()]), &RefCell::new(vec![0; shots.len()]),
            &self.view.compare, &self.view.pan_carry,
        );
        self.roi.tiles.borrow_mut().append(&mut self.roi.kept_tiles.borrow_mut());
        c
    }
}

pub(super) fn landing_photos(names: &[&str]) -> Vec<crate::Shot> {
    names.iter().map(|n| landing_photo(n)).collect()
}

fn landing_photo(name: &str) -> crate::Shot {
    crate::Shot { id: 0, name: name.into(), raw: None, jpg: Some(std::path::PathBuf::from(format!("{name}.jpg"))),
        kind: crate::SrcKind::Jpeg, has_raw: false, has_jpg: true, cloud_placeholder: false, sniffed: None }
}

/// HWU_0000 to HWU_{n-1}, as a folder is named.
pub(super) fn numbered_photos(n: usize) -> Vec<crate::Shot> {
    (0..n).map(|i| landing_photo(&format!("HWU_{i:04}"))).collect()
}

pub(super) fn without(list: &[crate::Shot], gone: &[&str]) -> Vec<crate::Shot> {
    list.iter().filter(|s| !gone.contains(&s.name.as_str())).cloned().collect()
}

pub(super) fn landing_tile(id: usize) -> crate::RoiTile {
    crate::RoiTile { format: Default::default(), timing: None, id: crate::identity::live_id(id).expect("a photo at this place"), u0: 0.0, v0: 0.0, u1: 1.0, v1: 1.0, src_long: 8192, img: slint::Image::default(), bytes: 4, turns: 0 }
}

/// The shape of `background_memory::GRID_KEY_UNBUILT`.
type GridKey = (i64, usize, usize, u64, u64, u64, u64, u64, (i64, i64));

/// v0.8.98 (v0.8.97-audit C1/C6/C7/C11): the per-folder recorder's initial
/// `(info-min, raw-min, info-view)` triple matches the window. Every body that moves BOTH floating panels now takes one and reseeds it, so the write is
/// invisible to that recorder (`photo_details::reseed_panel_min_seen`) — a global preference click and a
/// recovery are not per-folder arrangements. Tests that are not about the memory just need one to
/// exist and pass it exactly as main.rs does; `panels_writes_are_invisible_to_the_folder_recorder`
/// is the one that reads it back.
pub(super) fn panel_seen() -> std::rc::Rc<std::cell::Cell<(bool, bool, i32)>> {
    std::rc::Rc::new(std::cell::Cell::new((false, false, crate::support::INFO_VIEW_SIMPLE)))
}

/// v1.0.0-rc (queue item 30, §1.D): the toast handles for a wheel row that is NOT about the toast.
/// `step_wheel_advance` can SPEAK now, so every driver has to hand it somewhere to speak; these
/// cells are the caller's and are never read back. The row that DOES read them is
/// `a_dropped_wheel_notch_says_so_on_screen_once_every_second_and_a_half`.
type QuietToast =
    (std::cell::Cell<bool>, std::cell::Cell<i32>, std::cell::Cell<Option<std::time::Instant>>);
fn quiet_wheel_toast() -> QuietToast {
    (std::cell::Cell::new(false), std::cell::Cell::new(0), std::cell::Cell::new(None))
}

/// Synthetic WHEEL notch (v0.8.123, I1b): the ONE gesture that scrolls the Selection grid — its
/// Flickable is `interactive: false`, so drag-scrolling is off by design and the wheel is the only
/// scroller. It is also the gesture that used to SEVER the viewport mirror, which is why the rig
/// needs to be able to produce it rather than to write the mirror by hand.
fn wheel(app: &ui::MainWindow, x: f32, y: f32, dy: f32) {
    app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled {
        position: slint::LogicalPosition::new(x, y),
        delta_x: 0.0,
        delta_y: dy,
    });
    i_slint_core::properties::ChangeTracker::run_change_handlers();
}

/// The v0.8.17 opaque flatten `round(bg + (fg−bg)·a/255)` — the test-side twin of
/// apply_theme_transform's `flat` closure.
fn flatten(bg: [u8; 3], fg: [u8; 3], a: u8) -> [u8; 3] {
    let ch = |b: u8, f: u8| (b as f32 + (f as f32 - b as f32) * a as f32 / 255.0).round() as u8;
    [ch(bg[0], fg[0]), ch(bg[1], fg[1]), ch(bg[2], fg[2])]
}

/// Synthetic horizontal DRAG: press at the first point, glide through the rest, release at the last
/// (handlers flushed once at the end, as `click` does). Each `Moved` is dispatched separately so a
/// drag-select control sees every cell it crosses — which is the whole point of the tests below.
///
/// v0.8.96: `probe(i)` runs immediately after the `Moved` onto `pts[i]` and NEVER after the release,
/// so a test can see whether a control writes DURING the gesture or only at its end — the one
/// distinction commit-on-release exists to make. `drag` is the probe-free alias over this same body.
fn drag_probed(app: &ui::MainWindow, pts: &[(f32, f32)], mut probe: impl FnMut(usize)) {
    use i_slint_core::input::MouseEvent;
    use i_slint_core::lengths::LogicalPoint;
    let w = i_slint_core::window::WindowInner::from_pub(app.window());
    let (x0, y0) = pts[0];
    w.process_mouse_input(MouseEvent::Pressed {
        position: LogicalPoint::new(x0, y0),
        button: i_slint_core::items::PointerEventButton::Left,
        click_count: 1,
        touch_finger_id: 0,
    });
    // A Flickable filters presses with `DelayForwarding(100ms)` — it holds the press back to see
    // whether the gesture is a scroll flick. Synthetic events all land at t=0, so without advancing
    // the mock clock the press would never reach the control inside the Settings sheet and the drag
    // would be silently inert. A human drag always crosses that window; so does this one now.
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(120));
    for (i, &(x, y)) in pts[1..].iter().enumerate() {
        w.process_mouse_input(MouseEvent::Moved { position: LogicalPoint::new(x, y), touch_finger_id: 0 });
        probe(i + 1);
    }
    let &(xn, yn) = pts.last().unwrap();
    w.process_mouse_input(MouseEvent::Released {
        position: LogicalPoint::new(xn, yn),
        button: i_slint_core::items::PointerEventButton::Left,
        click_count: 1,
        touch_finger_id: 0,
    });
    i_slint_core::properties::ChangeTracker::run_change_handlers();
}

fn drag(app: &ui::MainWindow, pts: &[(f32, f32)]) {
    drag_probed(app, pts, |_| {});
}

#[cfg(test)]
fn ident(key: &str, name: &str) -> crate::support::DisplayIdent {
    crate::support::DisplayIdent { key: key.into(), name: name.into(), weak: false }
}

#[cfg(test)]
fn entry(gamut: i32, path: &str, name: &str) -> crate::support::DisplayColor {
    crate::support::DisplayColor {
        gamut,
        icc_path: path.to_string(),
        name: name.to_string(),
        weak: false,
        // v0.8.110: no stored per-unit id — the pre-v0.8.110 shape, which must install normally.
        // The CONTRADICTED shape has its own row (`a_saved_setting_never_installs_on_a_different_panel`).
        auto_srgb: false,
        icc_description: String::new(),
        unit_id: None,
    }
}


// ────────────────────────────────────────────────────────────────────
// v0.8.123 — THE OWNER-BUG ROUND (the 07-28 field report: "the Selection panel is
// always empty", and the tiles that go dark under it).
// ────────────────────────────────────────────────────────────────────

/// A Selection grid of `n` rows, as the tick chunks it (2 tiles per row) — enough content that the
/// panel's Flickable really can scroll.
fn sel_rows(n: usize) -> slint::ModelRc<ui::SelTileRow> {
    let rows: Vec<ui::SelTileRow> = (0..n)
        .map(|i| ui::SelTileRow {
            a: ui::FilmItem { idx: (i * 2) as i32, name: slint::format!("A{i}.HEIC"), valid: true, ..Default::default() },
            b: ui::FilmItem { idx: (i * 2 + 1) as i32, name: slint::format!("B{i}.HEIC"), valid: true, ..Default::default() },
            has_b: true,
        })
        .collect();
    slint::ModelRc::new(slint::VecModel::from(rows))
}

// ─────────────────────────────────────────────────────────────────────────────
// v0.8.126 (Round C fix wave) — THE THREE COMPARE STEPS, DRIVEN FOR REAL.
//
// audit N30: not one of `step_compare_feed` / `step_compare_zoom` /
// `step_compare_retarget` was exercised by any row in the v0.8.125 batch — every named test
// hand-SET the state production computes. Invert one character in the feed's loading publish and
// the READY half wore the scrim while the waiting half stayed clean, with 461 tests and 12
// falsifiers green. These rows drive the real steps over plain Cells/RefCells and assert what the
// code WRITES (ledger L28).
// ─────────────────────────────────────────────────────────────────────────────

/// The fixtures the three step rows share.
pub(super) struct CmpRig {
    pub(super) shots: Vec<falcon_decode::Shot>,
    pub(super) detail: std::cell::RefCell<crate::tick::DetailCache>,
    pub(super) fast: std::cell::RefCell<crate::tick::FastCache>,
    pub(super) ratings: std::cell::RefCell<Vec<i32>>,
    pub(super) marks: std::cell::RefCell<Vec<u8>>,
    pub(super) half_a: std::cell::Cell<crate::comparison::HalfFrame>,
    pub(super) half_b: std::cell::Cell<crate::comparison::HalfFrame>,
    pub(super) a_idx: std::cell::Cell<usize>,
    pub(super) b_idx: std::cell::Cell<usize>,
    pub(super) compare: std::cell::Cell<bool>,
    /// v1.0.0-rc (round X2 / F3): the two tiers' failure latches, in the shapes their own tiers keep
    /// them — the detail tier's folder-scoped bare index and the fast tier's `(gen, idx)` pair.
    /// Empty for every pre-existing row, which is what makes those rows byte-pins of the pre-round
    /// behaviour: with nothing failed, `half_says_loading` IS `!half_ready`.
    pub(super) det_failed: std::cell::RefCell<std::collections::HashSet<usize>>,
    pub(super) fast_failed: std::sync::Mutex<std::collections::HashSet<(u64, usize)>>,
}

pub(super) fn cmp_rig(n: usize) -> CmpRig {
    CmpRig {
        shots: (0..n)
            .map(|i| falcon_decode::Shot {
                id: i,
                name: format!("IMG_{i:04}"),
                has_raw: false,
                has_jpg: true,
                raw: None,
                jpg: Some(std::path::PathBuf::from("C:/f/a.jpg")),
                kind: falcon_decode::SrcKind::Jpeg,
                cloud_placeholder: false,
                sniffed: None,
            })
            .collect(),
        detail: std::cell::RefCell::new(Default::default()),
        fast: std::cell::RefCell::new(Default::default()),
        ratings: std::cell::RefCell::new(vec![0; n]),
        marks: std::cell::RefCell::new(vec![0; n]),
        half_a: std::cell::Cell::new(crate::comparison::HalfFrame::default()),
        half_b: std::cell::Cell::new(crate::comparison::HalfFrame::default()),
        a_idx: std::cell::Cell::new(0),
        b_idx: std::cell::Cell::new(1),
        compare: std::cell::Cell::new(true),
        det_failed: std::cell::RefCell::new(std::collections::HashSet::new()),
        fast_failed: std::sync::Mutex::new(std::collections::HashSet::new()),
    }
}

pub(super) fn frame(w: u32, h: u32) -> (slint::Image, u32, u32) {
    (slint::Image::from_rgba8(slint::SharedPixelBuffer::new(w, h)), w, h)
}

// SHIM until `review_selection_tests.rs` is mounted from `review_selection.rs`: its rows use this file's selection
// rig (`sel_rig` and its feed of photos), which is not a window rig and so did not move into `test_rig.rs`.
include!("review_selection_tests.rs");

// -----------------------------------------------------------------------------
// v0.8.133 - THE VISUAL WAVE. The owner's feel test produced five findings; these
// rows are the measurable half of each fix. Grouped here because they share one
// premise: a selection's chrome is a PROMISE about what a control would do, so
// every row below asks either "does the promise fit on the screen" or "is the
// promise the same as the write".
// -----------------------------------------------------------------------------

/// A Selection grid whose tiles carry real marks - the fixture the glow/band rows need.
fn sel_rows_marked(n: usize, reject: bool, selected: bool) -> slint::ModelRc<ui::SelTileRow> {
    let mk = |i: usize| ui::FilmItem {
        idx: i as i32,
        name: slint::format!("P{i}.HEIC"),
        badge: "HEIC".into(),
        valid: true,
        reject,
        selected,
        ..Default::default()
    };
    let rows: Vec<ui::SelTileRow> =
        (0..n).map(|i| ui::SelTileRow { a: mk(i * 2), b: mk(i * 2 + 1), has_b: true }).collect();
    slint::ModelRc::new(slint::VecModel::from(rows))
}

/// Mount the Review panel with `n` rows of tiles and let the layout settle.
fn review_panel(app: &ui::MainWindow, rows: slint::ModelRc<ui::SelTileRow>) {
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_sel_open(true);
    crate::review_rows_tests::show_whole_list(app, rows);
    hover(app, 700.0, 400.0);
}

// ─────────────────────────────────────────────────────────────────────────────
// v0.8.188 (L46 — THE MOUNT-CHAIN PARITY BATTERY). The owner's report: the
// filmstrip section chip's icon looks wrong when the window is maximized and
// right when it is restored. The cause was NOT the renderer, the clip path, the
// winit maximize clamp or layout rounding — it was a snapped mount hanging off an
// UNSNAPPED parent. The title-bar HUD row centred itself with
// `max(0px, (parent.width - self.width) / 2)` over a text-measured preferred
// width, so its x cycled through quarter/half logical pixels with the window width
// (period 4), and its members sat at y = 9 (a 26px chip centred in a 44px bar), so
// every perfectly even-snapped glyph offset inside them arrived on a HALF device
// row at the owner's 150%. These rows pin the whole chain, in device terms, at
// four window widths including a maximized-class one. Each row names the edit that
// reddens it.
//
// THE FOUR WIDTHS ARE THE POINT: 1440 / 1441 / 1442 pick up three consecutive
// phases of the pre-fix x cycle (measured before the fix: 546.5 / 547.0 / 547.5)
// and 2560 is the owner's maximized panel. A one-width test could not have seen
// this bug at all.
// ─────────────────────────────────────────────────────────────────────────────

/// The four widths every row in this battery sweeps, and the owner's scale.
const MOUNT_CHAIN_WIDTHS: [f32; 4] = [1440.0, 1441.0, 1442.0, 2560.0];


const OWNER_SF: f32 = 1.5;

/// A populated title bar: both section chips and all three count chips mounted.
fn boot_titlebar() -> ui::MainWindow {
    let app = boot();
    app.set_count_all(65);
    app.set_count_picks(2);
    app.set_count_rejects(5);
    app.set_path_text(r"D:\Photos\2026\HWU_7809.CR3".into());
    app.set_hud_pos("9/65".into());
    app.set_hud_pos_widest_a("00/65".into());
    app.set_hud_pos_widest_b("88/65".into());
    app
}

/// The one element with this id, or a named failure — every lookup in this battery is
/// meant to be unique, and a silent second instance would make the assertions meaningless.
fn one(app: &ui::MainWindow, id: &str) -> i_slint_backend_testing::ElementHandle {
    let mut it = crate::test_rig::find(app, id).into_iter();
    let h = it.next().unwrap_or_else(|| panic!("{id} is not mounted"));
    assert!(it.next().is_none(), "{id} must be unique in the tree");
    h
}

/// The zh-CN text of an English string, from the shipped pack (the English itself while untranslated).
fn zh(english: &str) -> String {
    let pack: serde_json::Value =
        serde_json::from_str(include_str!("../translations/zh-CN.json")).expect("the zh-CN pack parses");
    pack.get(english).and_then(|v| v.as_str()).unwrap_or(english).to_string()
}

// ── 2026-10-29 (the jump lists round) — THE SETTINGS SECTION LIST. ─────────────────────────────

type SjRect = (f32, f32, f32, f32);

/// Settings open on a 960×720 window, which scrolls, with motion off so the panel stands still.
/// Returns the scroll bar's band (`MiniVBar::barta`) and the panel (`setbox`, at the panel's 0,0).
fn sj_settings() -> (ui::MainWindow, SjRect, SjRect) {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(960., 720.));
    app.set_motion_ui(false);
    app.set_welcome_open(false);
    app.set_grid_open(false);
    app.set_sel_open(false);
    app.set_settings_open(true);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(300));
    hover(&app, 800., 400.);
    let rect = |id: &str| {
        let e = E::find_by_element_id(&app, id).next().unwrap_or_else(|| panic!("{id}"));
        (e.absolute_position().x, e.absolute_position().y, e.size().width, e.size().height)
    };
    let (band, panel) = (rect("MiniVBar::barta"), rect("MainWindow::setbox"));
    (app, band, panel)
}

/// Rest the pointer at (x, y) for `ms` on Slint's clock (the list's timings are `animate` delays).
fn sj_rest(app: &ui::MainWindow, x: f32, y: f32, ms: u64) {
    hover(app, x, y);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
    hover(app, x, y);
}

/// The open section list's rect, if it is mounted.
fn sj_list(app: &ui::MainWindow) -> Option<SjRect> {
    let e = i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "SectionJump").next()?;
    Some((e.absolute_position().x, e.absolute_position().y, e.size().width, e.size().height))
}

// ── Delete round, commit 11: the movement (R41 to R43) ─────────────────────────────────────────────────────

/// Commit 11: landings as the tick runs them, on the window, 16 ms a frame. `apply_scan`'s part is
/// `LandingRig::land`, which reads where the tiles were beside the view and the scroll, as `apply_scan` does;
/// then each frame runs the real strip step, R3's hold, the real grid step and the slide's clock
/// (`delete_recover::step_tile_slide`), in the tick's order. The strip's cells are the landing rig's `ViewReset`, the
/// ones `apply_scan` resets, and the models are the window's, so the slint draws them.
pub(super) struct SlideRig {
    pub(super) app: ui::MainWindow,
    pub(super) land: LandingRig,
    list: std::cell::RefCell<Vec<crate::Shot>>,
    /// The number chips' plan for the list, as the folder's row keeps it (`FolderRow::tile_plan`), made again at a landing.
    plan: std::cell::RefCell<falcon_decode::TileNumberPlan>,
    cache: std::cell::RefCell<crate::tick::FastCache>,
    thumb_gen: std::cell::Cell<u64>,
    thumb_req: std::sync::mpsc::Sender<crate::support::ThumbReq>,
    _thumb_rx: std::sync::mpsc::Receiver<crate::support::ThumbReq>,
    fast_gen: std::cell::Cell<u64>,
    ratings: std::cell::RefCell<Vec<i32>>,
    marks: std::cell::RefCell<Vec<u8>>,
    sel_gen: std::cell::Cell<u64>,
    select: std::cell::RefCell<crate::support::SelectSet>,
    select_gen: std::cell::Cell<u64>,
    film_last_tick: std::cell::Cell<std::time::Instant>,
    film_clamp: std::cell::Cell<(f32, f32)>,
    strip: std::rc::Rc<slint::VecModel<ui::FilmItem>>,
    last_grid_key: std::cell::Cell<GridKey>,
    last_grid_view: std::cell::Cell<(bool, u64)>,
    last_grid_c: std::cell::Cell<usize>,
    grid_vp_prog: std::cell::Cell<Option<crate::support::PanelMemo>>,
    grid: std::rc::Rc<slint::VecModel<ui::FilmItem>>,
    pub(super) now: std::cell::Cell<std::time::Instant>,
    /// The tick's `last_input`: a stage drag, a zoom, a panel scroll.
    input: std::cell::Cell<std::time::Instant>,
    /// A held arrow, a scrub, a strip drag or banked wheel notches, as the tick reads them.
    gesture: std::cell::Cell<bool>,
    /// What the posture read last frame.
    live: std::cell::Cell<bool>,
}

/// Where a photo's tile is drawn: its left edge (the strip: in the strip; the grid: in the dock), its top
/// (the grid's, in the viewport; the strip's is fixed), and how opaque.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drawn {
    x: f32,
    y: f32,
    opacity: f32,
}

/// Every photo drawn on the strip, then on the grid, and where.
type AllDrawn = (Vec<(String, Drawn)>, Vec<(String, Drawn)>);

impl SlideRig {
    pub(super) fn new(list: Vec<crate::Shot>, on: &str, grid: bool, motion: bool) -> Self {
        use std::cell::{Cell, RefCell};
        let app = boot();
        app.set_motion_ui(motion);
        let at = list.iter().position(|s| s.name == on).expect("the photo is in the list");
        let (thumb_req, _thumb_rx) = std::sync::mpsc::channel();
        let t0 = std::time::Instant::now();
        let n = list.len();
        let rig = Self {
            app,
            land: LandingRig::new(at),
            plan: RefCell::new(crate::support::plan_from_shots(&list)),
            list: RefCell::new(list),
            cache: RefCell::new(crate::tick::FastCache::new()),
            thumb_gen: Cell::new(0),
            thumb_req,
            _thumb_rx,
            fast_gen: Cell::new(0),
            ratings: RefCell::new(vec![0; n + 64]),
            marks: RefCell::new(vec![0; n + 64]),
            sel_gen: Cell::new(0),
            select: RefCell::new(crate::support::SelectSet::default()),
            select_gen: Cell::new(0),
            film_last_tick: Cell::new(t0),
            film_clamp: Cell::new((0.0, 0.0)),
            strip: std::rc::Rc::new(slint::VecModel::default()),
            last_grid_key: Cell::new(crate::background_memory::GRID_KEY_UNBUILT),
            last_grid_view: Cell::new((false, u64::MAX)),
            last_grid_c: Cell::new(usize::MAX),
            grid_vp_prog: Cell::new(None),
            grid: std::rc::Rc::new(slint::VecModel::default()),
            now: Cell::new(t0),
            input: Cell::new(t0),
            gesture: Cell::new(false),
            live: Cell::new(false),
        };
        rig.land.view.film_pos.set(at as f32);
        rig.land.view.film_target.set(at as f32);
        rig.app.set_film(rig.strip.clone().into());
        rig.app.set_grid_items(rig.grid.clone().into());
        if grid {
            rig.app.set_grid_open(true);
            hover(&rig.app, 600.0, 300.0);
            if rig.app.get_grid_vp_h() <= 0.0 {
                rig.app.set_grid_vp_h(654.0);
            }
        }
        rig.frame(None);
        rig.frame(None);
        rig
    }

    /// One tick's strip, grid and clock, 16 ms after the last.
    fn frame(&self, kept: Option<&crate::photo_open::KeptScroll>) {
        let now = self.now.get() + std::time::Duration::from_millis(16);
        self.now.set(now);
        let list = self.list.borrow();
        let c = *self.land.current.borrow();
        let generation = self.land.folder_gen.get();
        let plan = self.plan.borrow();
        let v = &self.land.view;
        crate::filmstrip::step_filmstrip(
            &self.app, c, list.len(), now, &self.film_last_tick, generation, &list, &plan, &self.cache, &self.land.film,
            &self.thumb_gen, &self.thumb_req, &self.fast_gen, &self.ratings, &self.marks, &self.sel_gen, &self.select,
            &self.select_gen, &v.film_pos, &v.film_base, &v.film_dragging, &v.film_follow, &v.film_target,
            &self.film_clamp, &v.last_film_key, &self.strip, &self.land.rot, crate::support::ThumbScope::Nearby,
        );
        if let Some(kept) = kept {
            crate::folder_grid::hold_grid_on_landing(&self.app, kept, generation, list.len(), self.land.film.grid_buttons.get(), &self.last_grid_view, &self.last_grid_c, &self.grid_vp_prog);
        }
        crate::folder_grid::step_folder_grid(
            &self.app, c, list.len(), generation, &list, &plan, &self.cache, &self.land.film, &self.thumb_gen, &self.thumb_req,
            &self.fast_gen, &self.ratings, &self.marks, &self.sel_gen, &self.select, &self.select_gen, &self.last_grid_key,
            &self.last_grid_view, &self.last_grid_c, &self.grid_vp_prog, &self.grid, &self.land.rot, crate::support::ThumbScope::Nearby,
        );
        let watch = crate::tile_slide::Watch {
            current: c, follow: v.film_follow.get(), target: v.film_target.get(),
            cols: self.app.get_grid_cols(), strip_w: self.app.get_strip_w(), input: self.input.get(),
        };
        self.live.set(crate::delete_recover::step_tile_slide(&self.app, &self.land.film, now, self.gesture.get(), watch));
        // The picture drawn after this tick: the strip's offset and the slide's clock reach the window in it.
        crate::test_rig::strip_picture(&self.app, &self.land.film, &v.film_pos, &v.film_dragging, &v.film_base, now);
        // R46: the blue edge, after the slide's clock, as the tick runs it.
        let stage = crate::blue_edge::Stage { current: c, halves: v.compare.get().then(|| (self.land.halves.0.get(), self.land.halves.1.get())) };
        crate::delete_recover::step_blue_edge(&self.app, &self.land.film, now, stage, v.film_pos.get(), list.len());
    }

    /// A landing on `new`, on photo `on`, and the tick that follows it.
    pub(super) fn land(&self, new: Vec<crate::Shot>, on: &str) {
        let start = new.iter().position(|s| s.name == on).expect("it lands on a photo in the list");
        *self.plan.borrow_mut() = crate::support::plan_from_shots(&new);
        let old = self.list.replace(new);
        let kept = self.land.land(&self.app, &old, &self.list.borrow(), start, &[]);
        self.frame(kept.as_ref());
    }

    /// A landing on `new` as a real listing read it, settled by photo on `start`, and the tick that follows it:
    /// the refresh on coming back. `stamps` are the list on screen's and the listing's. The zoom tiles are what
    /// the overlay holds, as `apply_scan` reads them.
    fn land_listing(&self, new: Vec<crate::Shot>, start: usize, compare: crate::photo_open::CompareLanding, stamps: (&crate::support::ListingStamps, &crate::support::ListingStamps)) {
        *self.plan.borrow_mut() = crate::support::plan_from_shots(&new);
        let old = self.list.replace(new);
        let tiles = self.land.roi.tiles.borrow().clone();
        let kept = self.land.land_listed(&self.app, (&old, stamps.0), (&self.list.borrow(), stamps.1), start, compare, &tiles);
        self.frame(kept.as_ref());
    }

    /// Frames until the slide is over, and how many.
    fn settle(&self) -> usize {
        let mut frames = 0;
        while self.live.get() {
            self.frame(None);
            frames += 1;
            assert!(frames < 60, "a slide ends");
        }
        frames
    }

    /// The window's own `slid`: the offset scaled by the clock and snapped to device pixels.
    fn slid(&self, offset: f32) -> f32 {
        let sf = self.app.get_win_sf().max(0.5);
        (offset * self.app.get_tile_slide_k() * sf).round() / sf
    }

    fn fade(&self, row: &ui::FilmItem) -> f32 {
        if row.arriving { 1.0 - self.app.get_tile_fade_k() } else { 1.0 }
    }

    fn slot(model: &slint::VecModel<ui::FilmItem>, name: &str) -> Option<(usize, ui::FilmItem)> {
        use slint::Model;
        (0..model.row_count()).find_map(|i| model.row_data(i).filter(|t| t.name == name).map(|t| (i, t)))
    }

    /// Where photo `name`'s strip tile is drawn now.
    fn on_strip(&self, name: &str) -> Option<Drawn> {
        let (slot, row) = Self::slot(&self.strip, name)?;
        Some(Drawn { x: self.app.get_film_offset_px() + slot as f32 * 128.0 + self.slid(row.slide_x), y: 0.0, opacity: self.fade(&row) })
    }

    /// …where a plain update puts it: its place in the strip's layout.
    fn strip_home(&self, name: &str) -> Option<f32> {
        let (slot, _) = Self::slot(&self.strip, name)?;
        Some(self.app.get_film_offset_px() + slot as f32 * 128.0)
    }

    /// Where photo `name`'s grid tile is drawn now.
    fn on_grid(&self, name: &str) -> Option<Drawn> {
        let (slot, row) = Self::slot(&self.grid, name)?;
        let cols = self.app.get_grid_cols() as usize;
        Some(Drawn {
            x: 8.0 + (slot % cols) as f32 * 128.0 + self.slid(row.slide_x),
            y: self.app.get_grid_win_y() + (slot / cols) as f32 * 88.0 + self.app.get_grid_vp_y() + self.slid(row.slide_y),
            opacity: self.fade(&row),
        })
    }

    fn grid_home(&self, name: &str) -> Option<(f32, f32)> {
        let (slot, _) = Self::slot(&self.grid, name)?;
        let cols = self.app.get_grid_cols() as usize;
        Some((8.0 + (slot % cols) as f32 * 128.0, self.app.get_grid_win_y() + (slot / cols) as f32 * 88.0 + self.app.get_grid_vp_y()))
    }

    /// Every photo on the strip and the grid, and where it's drawn.
    fn drawn(&self) -> AllDrawn {
        use slint::Model;
        let names = |m: &slint::VecModel<ui::FilmItem>| m.iter().filter(|t| !t.name.is_empty()).map(|t| t.name.to_string()).collect::<Vec<_>>();
        (
            names(&self.strip).into_iter().filter_map(|n| self.on_strip(&n).map(|d| (n, d))).collect(),
            names(&self.grid).into_iter().filter_map(|n| self.on_grid(&n).map(|d| (n, d))).collect(),
        )
    }

    /// The layout alone, which a plain update leaves: the strip's offset, the grid's scroll and window, and
    /// each row's photo.
    fn layout(&self) -> (f32, f32, f32, Vec<String>, Vec<String>) {
        use slint::Model;
        (
            self.app.get_film_offset_px(), self.app.get_grid_vp_y(), self.app.get_grid_win_y(),
            self.strip.iter().map(|t| t.name.to_string()).collect(), self.grid.iter().map(|t| t.name.to_string()).collect(),
        )
    }
}

// ── Delete round, R46: the blue edge ───────────────────────────────────────────────────────────────────────────────

/// R46: an Undo move's job on a disk that brings back every pair it's told, so nothing here touches a disk.
struct EdgeDisk;
impl crate::file_queue::FileIo for EdgeDisk {
    fn undo_moves(&self, pairs: &[(std::path::PathBuf, std::path::PathBuf)], _tracking: &mut crate::support::MoveTracking,
            _lost: &mut std::collections::HashMap<std::path::PathBuf, String>) -> (usize, usize, usize, usize) {
        (pairs.len(), 0, 0, 0)
    }
}

impl SlideRig {
    /// A job's report folded as the tick folds it (`file_queue::fold_file_done`), into the landing rig's history.
    fn fold(&self, done: crate::file_queue::FileDone) {
        let (pending, named, reread) = (Default::default(), Default::default(), Default::default());
        let to = crate::file_queue::FoldTo { history: &self.land.history, pending: &pending, landing_name: &named, reread: &reread };
        crate::file_queue::fold_file_done(done, &to, self.now.get());
    }

    /// The photo on screen, by name.
    fn on(&self) -> String {
        self.list.borrow()[*self.land.current.borrow()].name.clone()
    }

    /// The list now with `photos` of `all` back in their places.
    fn with_back(&self, photos: &[&str], all: &[crate::Shot]) -> Vec<crate::Shot> {
        let list = self.list.borrow();
        all.iter().filter(|s| photos.contains(&s.name.as_str()) || list.iter().any(|l| l.name == s.name)).cloned().collect()
    }

    /// Move rejected of `photos`: the photo on screen stays, and its reread lands without them.
    fn move_out(&self, photos: &[&str]) {
        let on = self.on();
        let left = without(&self.list.borrow(), photos);
        self.land(left, &on);
    }

    /// Undo move of `photos` (R1: it never moves you): the real job on `EdgeDisk`, its report folded, then the
    /// reread's landing with them back, on the photo on screen.
    fn undo_move_back(&self, photos: &[&str], all: &[crate::Shot]) {
        let pairs = photos.iter().map(|p| {
            let file = std::path::PathBuf::from(format!("{p}.jpg"));
            (file.clone(), std::path::PathBuf::from("Rejected").join(file))
        }).collect();
        let job = crate::file_queue::FileJob::UndoMove { tracking: Default::default(), seq: 1, dir: "folder".into(), pairs, subject: String::new() };
        self.fold(crate::file_queue::run_job(job, &EdgeDisk));
        let on = self.on();
        self.land(self.with_back(photos, all), &on);
    }

    /// A clean Recover of `photos` (Ctrl+Z, a row, a line or the card): its report folded, then the reread's
    /// landing on `lands_on` (R2: the photo it brought back, unless the person had moved on).
    fn recover_back(&self, photos: &[&str], all: &[crate::Shot], lands_on: &str) {
        let files: Vec<std::path::PathBuf> = photos.iter().map(|p| std::path::PathBuf::from(format!("{p}.jpg"))).collect();
        let waited = crate::file_queue::Waited { seq: 1, pressed: self.now.get(), text: String::new() };
        self.fold(crate::file_queue::FileDone::Recover {
            seq: 1, dir: "folder".into(), recovered: files.len(), files, failed: 0, msg: Some("Recovered".into()), nav_at_press: 0, seats: Vec::new(), waited,
        });
        self.land(self.with_back(photos, all), lands_on);
    }

    /// `ms` of frames, 16 ms each.
    fn wait(&self, ms: u64) {
        for _ in 0..ms.div_ceil(16) {
            self.frame(None);
        }
    }

    /// The four sides as the window has them, by photo: left, right, top, bottom.
    pub(super) fn sides(&self) -> [Option<String>; 4] {
        let list = self.list.borrow();
        let name = |i: i32| usize::try_from(i).ok().map(|i| list[i].name.clone());
        [name(self.app.get_blue_edge_left()), name(self.app.get_blue_edge_right()), name(self.app.get_blue_edge_top()), name(self.app.get_blue_edge_bottom())]
    }

    /// Whether `photo`'s grid tile shows at least half of itself (the edge's own test of "on screen").
    fn grid_shows(&self, photo: &str) -> bool {
        self.grid_home(photo).is_some_and(|(_, y)| y + 40.0 >= 0.0 && y + 40.0 <= self.app.get_grid_vp_h())
    }
}


// ── IC13, CL3, CL6 (the owner, 14 November 2026): the icon greys, one switched-off level, the empty star ──

fn rgba(c: slint::Color) -> (u8, u8, u8, u8) {
    (c.red(), c.green(), c.blue(), c.alpha())
}

fn brush_rgba(b: slint::Brush) -> (u8, u8, u8, u8) {
    rgba(b.color())
}

/// (x, y, w, h) of an element, in window app px.
fn divider_rect(e: &i_slint_backend_testing::ElementHandle) -> (f32, f32, f32, f32) {
    let (p, s) = (e.absolute_position(), e.size());
    (p.x, p.y, s.width, s.height)
}

/// The tiles' layout boxes and the slide wrappers inside them, left to right.
fn divider_tiles(app: &ui::MainWindow, id: &str) -> Vec<(f32, f32, f32, f32)> {
    let mut t: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_id(app, id).map(|e| divider_rect(&e)).collect();
    t.sort_by(|a, b| a.0.total_cmp(&b.0));
    t
}

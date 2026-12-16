//! The Review panel's rows, in the photo view as over the Library (the clean-up's step 1.7, part A, 23 November 2026).
//! The owner, on the fourteenth test build: "in test build 14 scrolling through the review panel drops frames/lags
//! badly. it was a massive png folder with 1000+ picks".
//!
//! THE PHOTO VIEW'S RIG ([`PhotoRig`]): the real window under Slint's testing backend, the Review panel open on a
//! generated folder, and each tick the photo view's own frame work in the timer's order (`review_selection::test_frame`:
//! a landing's hold, the pin's steps and the producer `step_selection`) followed by what Slint does at the start of
//! every frame. The wheel is the real event at a point over the list. No photo of anyone's: the folder is a list of
//! generated names and the pictures are made here.
//!
//! FOR THE RIGS THAT RUN NO PRODUCER ([`show_whole_list`], [`show_jump_entries`]): a rig that hands the window a list
//! by hand gives it what the producer would, through the writer's own publication.

use crate::test_rig::{boot, flush, frame};
use crate::review_rows::{Lay, Source, Window, MARGIN_ROWS, SEL_COL_GAP, SEL_GRID_PAD_BOT, SEL_GRID_PAD_TOP, SEL_GRID_PAD_X, SEL_GRID_W, SEL_ROW_GAP, SEL_ROW_PITCH, SEL_TILE_H};
use crate::ui;
use i_slint_backend_testing::ElementHandle as E;
use slint::{ComponentHandle, Model};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Instant;

/// A RIG THAT RUNS NO PRODUCER hands the window a WHOLE list as the photo view's rows (a few rows, every one real):
/// the model, and with it what the producer publishes beside it (`review_rows::Source::Folder`): the list's row count
/// and height, the first real row (0) and no spacers, and how many photos the list holds. Without these the panel
/// shows its empty state and its scroller has no extent: the row count and the height are the list's, not the model's.
pub(crate) fn show_whole_list(app: &ui::MainWindow, rows: slint::ModelRc<ui::SelTileRow>) {
    let n = rows.row_count();
    let photos = 2 * n - usize::from(n > 0 && !rows.row_data(n - 1).is_some_and(|r| r.has_b));
    app.set_sel_rows(rows);
    Source::Folder.publish_list(app, &Lay::one_run(photos));
    Source::Folder.publish_window(app, &Window::default());
    app.set_review_jump_photos(photos as i32);
}

/// The same for the jump list of such a rig: each entry's tiles (`review-jump-tiles`, one row an entry) for the rows
/// the rig published as `review-jump-rows`, taken from the list it handed over with [`show_whole_list`].
pub(crate) fn show_jump_entries(app: &ui::MainWindow) {
    let rows = app.get_sel_rows();
    let tiles: Vec<ui::SelTileRow> = app.get_review_jump_rows().iter().filter_map(|r| rows.row_data(r as usize)).collect();
    app.set_review_jump_tiles(slint::ModelRc::new(slint::VecModel::from(tiles)));
}

/// The photo view's Review panel over a generated folder, driven by the frame work the timer calls.
struct PhotoRig {
    app: ui::MainWindow,
    shots: Vec<crate::Shot>,
    plan: falcon_decode::TileNumberPlan,
    ratings: RefCell<Vec<i32>>,
    marks: RefCell<Vec<u8>>,
    filter_mode: Cell<i32>,
    sel_gen: Cell<u64>,
    select: RefCell<crate::support::SelectSet>,
    select_gen: Cell<u64>,
    fast: RefCell<crate::tick::FastCache>,
    fast_gen: Cell<u64>,
    film: crate::Film,
    thumb_gen: Cell<u64>,
    thumb_req: std::sync::mpsc::Sender<crate::support::ThumbReq>,
    _asked: std::sync::mpsc::Receiver<crate::support::ThumbReq>,
    key: Cell<(u64, i32, u64, u64, u64, u64)>,
    count: Cell<(u64, u64, u64, u64)>,
    out: Cell<(u64, u64, u64, i32, i32, i32, i32)>,
    rated: Cell<(i32, u64)>,
    log: Cell<(i32, i32, usize, usize, usize, i32, u64)>,
    view: Cell<(bool, u64)>,
    prog: Cell<Option<crate::support::PanelMemo>>,
    model: Rc<slint::VecModel<ui::SelTileRow>>,
    rot: crate::RotState,
    cloud: RefCell<HashSet<usize>>,
    memo: RefCell<crate::review_selection::SelCache>,
    chip_left: Cell<i32>,
    pin: crate::review_pin::Shown,
    /// The photo on screen, and the folder's counter.
    current: Cell<usize>,
    generation: Cell<u64>,
}

impl PhotoRig {
    /// A folder in which `marked` photos carry a star (four of every five; the fifth is untouched and so not on
    /// the Reviewed list), the panel open on the Reviewed tab, the window 1200 x 800.
    fn open(marked: usize) -> Self {
        Self::open_on(marked, boot(1200.0, 800.0))
    }
    /// [`Self::open`] on a window booted by the row (a drawn one, `test_rig::boot_drawn`), 1200 x 800.
    fn open_on(marked: usize, app: ui::MainWindow) -> Self {
        let len = marked + marked / 4;
        let shots: Vec<crate::Shot> = (0..len)
            .map(|i| crate::Shot {
                id: i,
                name: format!("GEN_{i:05}"),
                has_raw: false,
                has_jpg: true,
                raw: None,
                jpg: Some(std::path::PathBuf::from(format!("C:/rig/GEN_{i:05}.jpg"))),
                kind: crate::SrcKind::Jpeg,
                cloud_placeholder: false,
                sniffed: None,
            })
            .collect();
        app.set_sel_rating_filter(-1);
        app.set_sel_open(true);
        let model = Rc::new(slint::VecModel::default());
        app.set_sel_rows(model.clone().into());
        let (thumb_req, asked) = std::sync::mpsc::channel();
        let rig = Self {
            plan: crate::support::plan_from_shots(&shots),
            ratings: RefCell::new((0..len).map(|i| i32::from(i % 5 != 4)).collect()),
            marks: RefCell::new(vec![0; len]),
            shots,
            app,
            filter_mode: Cell::new(0),
            sel_gen: Cell::new(7),
            select: RefCell::default(),
            select_gen: Cell::new(0),
            fast: RefCell::new(crate::tick::FastCache::new()),
            fast_gen: Cell::new(0),
            film: crate::Film::new(),
            thumb_gen: Cell::new(0),
            thumb_req,
            _asked: asked,
            key: Cell::new(crate::background_memory::SEL_KEY_UNBUILT),
            count: Cell::new((u64::MAX, u64::MAX, u64::MAX, u64::MAX)),
            out: Cell::new((u64::MAX, u64::MAX, u64::MAX, i32::MIN, i32::MIN, i32::MIN, i32::MIN)),
            rated: Cell::new((0, 0)),
            log: Cell::new((i32::MIN, i32::MIN, usize::MAX, usize::MAX, usize::MAX, i32::MIN, u64::MAX)),
            view: Cell::new((false, u64::MAX)),
            prog: Cell::new(None),
            model,
            rot: crate::RotState::new(false),
            cloud: RefCell::default(),
            memo: RefCell::default(),
            chip_left: Cell::new(0),
            pin: crate::review_pin::Shown::default(),
            current: Cell::new(0),
            generation: Cell::new(1),
        };
        frame(&rig.app);
        rig.ticks(3);
        rig
    }
    /// The panel's whole frame work in the timer's order (`review_selection::frame_on`, the production timer's own
    /// call on this rig's stores): a landing's hold when `kept` is one, the pin's steps, the producer, and the window
    /// of rows placed again for a scroll asked after it.
    fn frame_work(&self, kept: Option<&crate::photo_open::KeptScroll>) {
        crate::review_selection::test_frame(
            &self.app, self.current.get(), self.shots.len(), self.generation.get(), &self.shots, &self.plan, &self.ratings, &self.marks,
            &self.filter_mode, &self.sel_gen, &self.select, &self.select_gen, &self.fast, &self.fast_gen, &self.film, &self.thumb_gen,
            &self.thumb_req, &self.key, &self.count, &self.out, &self.rated, &self.log, &self.view, &self.prog, &self.model, &self.rot,
            &self.cloud, &self.memo,
            &|_: &std::path::Path, _: &HashSet<std::ffi::OsString>| crate::support::CopyCountListing::default(),
            kept, &self.chip_left, &self.pin,
        );
    }
    /// The producer alone (the measure times it apart from the rest).
    fn step(&self) {
        crate::review_selection::test_step_selection(
            &self.app, self.current.get(), self.shots.len(), self.generation.get(), &self.shots, &self.plan, &self.ratings, &self.marks,
            &self.filter_mode, &self.sel_gen, &self.select, &self.select_gen, &self.fast, &self.fast_gen, &self.film, &self.thumb_gen,
            &self.thumb_req, &self.key, &self.count, &self.out, &self.rated, &self.log, &self.view, &self.prog, &self.model, &self.rot,
            &self.cloud, &self.memo,
            &|_: &std::path::Path, _: &HashSet<std::ffi::OsString>| crate::support::CopyCountListing::default(),
        );
    }
    /// One tick of the timer and the start of the frame after it: the panel's frame work, then Slint's own work before
    /// a frame is drawn (every `if` and `for` made, the `changed` handlers run until they settle).
    fn tick(&self) {
        self.frame_work(None);
        flush();
        frame(&self.app);
    }
    fn ticks(&self, n: usize) {
        for _ in 0..n {
            self.tick();
        }
    }
    /// A real wheel event at the middle of the panel's list.
    fn wheel(&self, dy: f32) {
        let a = &self.app;
        let at = (a.get_review_grid_x() + a.get_review_grid_w() / 2.0, a.get_content_top() + a.get_review_grid_y() + a.get_review_grid_h() / 2.0);
        a.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(at.0, at.1),
            delta_x: 0.0,
            delta_y: dy,
        });
        flush();
    }
    /// How many `SelTile` elements exist in the window, in view or not.
    fn tiles_built(&self) -> usize {
        self.tile_items().len()
    }
    /// The window's `SelTile` elements in the model's order ([`tile_items`]).
    fn tile_items(&self) -> Vec<i_slint_core::item_tree::ItemRc> {
        tile_items(&self.app)
    }
    /// The left button pressed (`down`) or released at a point of the window (a real event; the `changed` handlers run
    /// after it).
    fn button(&self, x: f32, y: f32, down: bool) {
        let (position, button) = (slint::LogicalPosition::new(x, y), slint::platform::PointerEventButton::Left);
        self.app.window().dispatch_event(if down {
            slint::platform::WindowEvent::PointerPressed { position, button }
        } else {
            slint::platform::WindowEvent::PointerReleased { position, button }
        });
        flush();
    }
    /// The tiles in the scroller's view, with their geometry read (the list's layout is solved for it).
    fn tiles_laid_out(&self) -> usize {
        E::find_by_element_type_name(&self.app, "SelTile").filter(|e| e.size().width > 1.0).count()
    }
    /// How many photos the panel lists (the Reviewed tab: every photo with a star).
    fn listed(&self) -> usize {
        self.ratings.borrow().iter().filter(|&&r| r >= 1).count()
    }
    /// A picture lands for photo `i`, as the thumbnail drain leaves it: in the cache, the arrival counter moved.
    fn land(&self, i: usize, seed: u8) {
        let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(6, 4);
        buf.make_mut_slice().fill(slint::Rgba8Pixel { r: seed, g: 90, b: 140, a: 255 });
        let cm = crate::support::cm_bake_key(self.app.get_output_gamut());
        self.film.thumbs.borrow_mut().insert(i, (slint::Image::from_rgba8(buf), cm));
        self.thumb_gen.set(self.thumb_gen.get() + 1);
    }
    /// The pointer moves to a point of the window (a real move event; the `changed` handlers run after it).
    fn pointer(&self, x: f32, y: f32) {
        self.app.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
        flush();
    }
    /// The centre of the `k`-th tile whose centre the scroller's view shows (in the list's order), in window
    /// coordinates.
    fn tile_centre(&self, k: usize) -> (f32, f32) {
        frame(&self.app);
        let top = self.app.get_content_top() + self.app.get_review_grid_y();
        let bottom = top + self.app.get_sel_vp_h();
        let mut shown: Vec<(f32, f32)> = E::find_by_element_type_name(&self.app, "SelTile")
            .filter(|e| e.size().width > 1.0)
            .map(|e| { let (p, s) = (e.absolute_position(), e.size()); (p.x + s.width / 2.0, p.y + s.height / 2.0) })
            .filter(|c| c.1 > top + 10.0 && c.1 < bottom - 10.0)
            .collect();
        shown.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));
        shown[k]
    }
    /// The pointer comes to rest on the `k`-th tile in view, from off the panel (so its arrival is a real one), and
    /// the photo it shows is the hovered one.
    fn rest_on_tile(&self, k: usize) -> i32 {
        self.pointer(5.0, 5.0);
        let (x, y) = self.tile_centre(k);
        self.pointer(x, y);
        self.app.get_sel_hover_idx()
    }
}

/// How many rows a view `view_h` px high can need at most: the rows it cuts and the two rows of margin kept ready
/// above and below it (`review_rows::MARGIN_ROWS`).
fn rows_a_view_needs(view_h: f32) -> usize {
    (view_h / SEL_ROW_PITCH).ceil() as usize + 1 + 2 * MARGIN_ROWS
}

// ── WHERE THE ROWS STAND (`Lay`): the writer's geometry, for both sources ─────────────────────────────────────────

/// TEST-SIDE ORACLES: the arithmetic of a list in ONE RUN, written out from the pitch alone, as the photo view's panel
/// had it before both producers shared `Lay` (`sel_visible_rows` with its margin, `sel_recenter_vp_y`,
/// `sel_reveal_vp_y`). `Lay` answers these numbers for every list without a line.
mod one_run {
    use super::{MARGIN_ROWS, SEL_GRID_PAD_BOT, SEL_GRID_PAD_TOP, SEL_ROW_GAP, SEL_ROW_PITCH, SEL_TILE_H};
    /// The first and the last row a view needs (the rows it cuts, the margin each side, kept inside the list).
    pub(super) fn visible_rows(scroll: f32, view_h: f32, rows: usize) -> (usize, usize) {
        let r0 = (scroll / SEL_ROW_PITCH).floor() as i64 - MARGIN_ROWS as i64;
        let r1 = ((scroll + view_h) / SEL_ROW_PITCH).ceil() as i64 - 1 + MARGIN_ROWS as i64;
        let last = rows as i64 - 1;
        (r0.clamp(0, last) as usize, r1.clamp(0, last) as usize)
    }
    /// How far a list of `rows > 0` rows scrolls: spelled out from the grid's four values, not as rows × pitch.
    pub(super) fn max_scroll(view_h: f32, rows: usize) -> f32 {
        (SEL_GRID_PAD_TOP + rows as f32 * SEL_TILE_H + (rows - 1) as f32 * SEL_ROW_GAP + SEL_GRID_PAD_BOT - view_h).max(0.0)
    }
    pub(super) fn recenter(row: usize, view_h: f32, rows: usize) -> f32 {
        -(SEL_GRID_PAD_TOP + row as f32 * SEL_ROW_PITCH - (view_h - SEL_TILE_H) / 2.0).clamp(0.0, max_scroll(view_h, rows))
    }
    pub(super) fn reveal(row: usize, vp_y: f32, view_h: f32, rows: usize) -> Option<f32> {
        let scroll = (-vp_y).max(0.0);
        let top = row as f32 * SEL_ROW_PITCH;
        let bottom = top + SEL_ROW_PITCH;
        let target = if top < scroll {
            top
        } else if bottom > scroll + view_h {
            bottom - view_h
        } else {
            return None;
        };
        let target = target.clamp(0.0, max_scroll(view_h, rows));
        ((target - scroll).abs() > 0.01).then_some(-target)
    }
}

/// WHICH ROWS ARE REAL FOR A SCROLL AND A VIEW'S HEIGHT (`Lay::window`, the photo view's list: one run). A 446 px view
/// at the top of a long list cuts rows 0 to 2 (the pitch is 183.33) and keeps two more below: rows 0 to 4. Scrolled
/// 1000 px it cuts rows 5 to 7 and keeps 3 to 9. No rows: none. Before the view's height is known (the first tick
/// after the panel opens) the list's first rows are real, so the opening frame has tiles; the demand-loading of
/// pictures asks for nothing until the height is known (`step_selection` checks it itself).
///
/// FALSIFIER: in `Lay::window`, drop `MARGIN_ROWS` from `first` (the top row a wheel step is about to show is not
/// ready) or answer `(0, self.rows)` (every row real).
#[test]
fn the_window_is_the_rows_the_view_cuts_and_two_more_each_side() {
    let lay = Lay::one_run(200);
    assert_eq!(lay.rows(), 100);
    assert_eq!(lay.window(0.0, 446.0), (0, 5), "at the top: rows 0 to 4 (the margin above row 0 is the list's start)");
    assert_eq!(lay.window(1000.0, 446.0), (3, 7), "scrolled 1000 px: rows 3 to 9");
    let end = lay.max_scroll(446.0);
    assert_eq!(lay.window(end, 446.0), (95, 5), "at the list's end: rows 95 to 99");
    // A scroll past the end (the scroller gives none): still rows of the list, its last.
    let (first, count) = lay.window(1.0e6, 446.0);
    assert!(count >= 1 && first + count == 100, "past the end: the last rows ({first}, {count})");
    assert_eq!(Lay::one_run(0).window(0.0, 446.0), (0, 0), "no rows: none");
    assert_eq!(lay.window(0.0, 0.0), (0, 8), "the height not known yet: the first rows");
    assert_eq!(Lay::one_run(5).window(0.0, 0.0), (0, 3), "the height not known yet, a short list: all of it");
}

/// THE OPENING SCROLL PUTS THE CURRENT PHOTO'S ROW IN THE MIDDLE OF THE VIEW (`Lay::recenter`; the owner's ruling for
/// the grid dock, 18 July 2026, which the panel follows: "Dock re-open → RECENTER on the current shot (not
/// restore-last-scroll)"), and stays inside the list's ends.
///
/// FALSIFIER, per assert: drop the `(view_h - SEL_TILE_H) / 2` term and the middle row lands at the view's top; drop
/// the clamp's low end and the first row asks for a scroll above the list; drop its high end and the last row leaves
/// empty space under the final tiles; drop `max_scroll`'s `.max(0.0)` and a list shorter than the view scrolls.
#[test]
fn the_opening_scroll_centres_the_row_and_stays_inside_the_list() {
    let (view_h, rows) = (446.0f32, 100usize);
    let lay = Lay::one_run(2 * rows);
    assert!(lay.recenter(0, view_h).abs() < 1e-3, "the first row: the list is at its top already");
    let vp_y = lay.recenter(50, view_h);
    let centre_in_view = SEL_GRID_PAD_TOP + 50.0 * SEL_ROW_PITCH + vp_y + SEL_TILE_H / 2.0; // vp_y is negative
    assert!((centre_in_view - view_h / 2.0).abs() < 1e-2, "a middle row: its centre on the view's, got {centre_in_view}");
    let max_scroll = rows as f32 * SEL_ROW_PITCH - view_h;
    assert!((lay.recenter(rows - 1, view_h) + max_scroll).abs() < 1e-2, "the last row: the list's end");
    assert!(Lay::one_run(4).recenter(1, 900.0).abs() < 1e-3, "a list shorter than the view: nothing to scroll");
    assert_eq!(Lay::one_run(0).recenter(0, view_h), 0.0, "no rows");
}

/// THE SCROLL THAT JUST SHOWS A ROW (`Lay::reveal`, the pin's follow): nothing for a row in view; a row cut by the
/// bottom edge comes up until its share of the list ends at the view's bottom; a row above the view comes down until
/// its share starts at the view's top. A 400 px view over 10 rows; row r's share runs from r × pitch to (r + 1) × pitch.
///
/// FALSIFIER: in `Lay::reveal`, answer `Some(self.recenter(row, view_h))` (the opening rule: the row in the middle): a
/// row in view scrolls.
#[test]
fn the_scroll_that_just_shows_a_row_moves_no_further_than_needed() {
    let view = 400.0f32;
    let lay = Lay::one_run(20);
    assert_eq!(lay.reveal(0, 0.0, view), None, "in view: nothing");
    assert_eq!(lay.reveal(1, 0.0, view), None, "wholly in view: nothing");
    let down = lay.reveal(2, 0.0, view).expect("row 2 is cut by the bottom edge");
    assert!((down + (3.0 * SEL_ROW_PITCH - view)).abs() < 0.01, "from below: its bottom at the view's bottom, no further: {down}");
    let up = lay.reveal(1, -(3.0 * SEL_ROW_PITCH), view).expect("row 1 is above the view");
    assert!((up + SEL_ROW_PITCH).abs() < 0.01, "from above: its top at the view's top: {up}");
    let last = lay.reveal(9, 0.0, view).unwrap();
    assert!((last + (10.0 * SEL_ROW_PITCH - view)).abs() < 0.01, "the last row: the end of the scroll");
    assert_eq!(Lay::one_run(0).reveal(3, 0.0, view), None, "no rows");
    assert_eq!(lay.reveal(3, 0.0, 0.0), None, "the view's height not known yet");
}

/// THE ROW GEOMETRY OF BOTH SOURCES ([`Lay`]). Without a line (the photo view's list; the Library's Timeline, a list of
/// one folder) every number is the one-run arithmetic ([`one_run`]: the rows a view needs at every scroll the panel can
/// reach, the opening scroll, the scroll that just shows a row, the content's height): the photo view's panel and the
/// Library's scroll alike. With lines (the Library's Folder view), a row that starts a folder stands a rule and its
/// room lower: 12 px, the 1 px rule, 12 px between two folders' tiles (ruling Q4a C), the rule 12 px under the row
/// above; the room is one number (8.5: the rule in the middle of the gap that is there anyway, the rows at their equal
/// pitch; 18: its own 18 px above and below).
///
/// FALSIFIER (run red first): `review_rows.rs`, `Lay::tile_top`: drop the `group_of_row × extra` term (a row under a
/// line stands where the equal pitch puts it: 18 px under the row above, for 25).
#[test]
fn the_row_geometry_is_one_run_s_without_lines_and_keeps_a_rule_s_room_with_them() {
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    for len in [1usize, 2, 3, 17, 240] {
        let rows = len.div_ceil(2);
        // A list in one run, as each source makes it: the photo view's, and the Library's with a line's room it never uses.
        for lay in [Lay::one_run(len), Lay::new(len, &[0], 12.0)] {
            assert_eq!((lay.len(), lay.rows()), (len, rows));
            assert!(near(lay.content_h(), rows as f32 * SEL_ROW_PITCH), "{len}: the content is rows × pitch");
            for view_h in [446.0f32, 1009.0] {
                // (Every scroll the panel can reach: the scroller's extent is the list's own height.)
                let reach = (lay.content_h() - view_h).max(0.0);
                assert!(near(lay.max_scroll(view_h), one_run::max_scroll(view_h, rows)), "{len}: how far the list scrolls in {view_h}");
                for step in 0..80 {
                    let scroll = (step as f32 * 77.7).min(reach);
                    let (a, b) = one_run::visible_rows(scroll, view_h, rows);
                    assert_eq!(lay.window(scroll, view_h), (a, b - a + 1), "{len} photos, scrolled {scroll} in {view_h}");
                }
                for row in 0..rows {
                    assert!(near(lay.recenter(row, view_h), one_run::recenter(row, view_h, rows)), "{len}: the opening scroll of row {row}");
                    for vp_y in [0.0f32, -300.0, -5000.0] {
                        let (mine, theirs) = (lay.reveal(row, vp_y, view_h), one_run::reveal(row, vp_y, view_h, rows));
                        assert!(mine.is_some() == theirs.is_some() && near(mine.unwrap_or(0.0), theirs.unwrap_or(0.0)), "{len}: showing row {row} from {vp_y}: {mine:?} for {theirs:?}");
                    }
                }
            }
            assert_eq!((0..rows).filter(|&r| lay.line(r)).count(), 0);
            assert_eq!((0..rows).map(|r| lay.places(r).1).sum::<usize>(), len, "{len}: every photo has its tile");
        }
    }
    assert_eq!(Lay::new(0, &[], 12.0).window(0.0, 446.0), (0, 0));
    // Seven photos of three folders: [0 1] [2] | [3] | [4 5] [6].
    let lay = Lay::new(7, &[0, 3, 4], 12.0);
    assert_eq!(lay.rows(), 5);
    assert_eq!((0..5).map(|r| lay.places(r)).collect::<Vec<_>>(), vec![(0, 2), (2, 1), (3, 1), (4, 2), (6, 1)]);
    assert_eq!((0..7).map(|p| lay.row_of(p)).collect::<Vec<_>>(), vec![(0, 0), (0, 1), (1, 0), (2, 0), (3, 0), (3, 1), (4, 0)]);
    assert_eq!((0..5).map(|r| lay.line(r)).collect::<Vec<_>>(), vec![false, false, true, true, false]);
    for row in [2usize, 3] {
        let above = lay.tile_top(row - 1) + SEL_TILE_H;
        assert!(near(lay.tile_top(row) - above, 25.0), "row {row}: 12 px, the rule, 12 px: {}", lay.tile_top(row) - above);
        assert!(near(lay.line_y(row) - above, 12.0) && near(lay.tile_top(row) - lay.line_y(row), 13.0), "row {row}: the rule stands 12 px under the row above");
    }
    assert!(near(lay.tile_top(4) - lay.tile_top(3), SEL_ROW_PITCH), "inside a folder the pitch is one run's");
    assert!(near(lay.content_h(), 5.0 * SEL_ROW_PITCH + 2.0 * 7.0), "two lines add their 7 px each: {}", lay.content_h());
    assert_eq!(lay.window(0.0, 2000.0), (0, 5));
    // The room is one number.
    let (middle, wide) = (Lay::new(7, &[0, 3, 4], 8.5), Lay::new(7, &[0, 3, 4], 18.0));
    assert!(near(middle.tile_top(2) - middle.tile_top(1), SEL_ROW_PITCH) && near(middle.line_y(2) - (middle.tile_top(1) + SEL_TILE_H), 8.5), "8.5: in the gap that is there");
    assert!(near(wide.tile_top(2) - (wide.tile_top(1) + SEL_TILE_H), 37.0) && near(wide.line_y(2) - (wide.tile_top(1) + SEL_TILE_H), 18.0), "18: its own room");
}

/// THE WRITER'S GEOMETRY IS WHAT THE PANEL LAYS OUT. `review_rows.rs` restates the grid's numbers of
/// `main_window.slint` and `SelTile` (`SEL_*`) and `Lay` places every row by them; here they are compared with the
/// layout Slint solves. The photo view's panel on 1300 marked photos (650 rows), in both looks, at the list's top, in
/// its middle and at its end (the wheel):
/// - the grid (`gridcol`) is the list's height, `Lay::content_h` (the scroller's extent), and the scroller is
///   `SEL_GRID_W` wide;
/// - every real tile, the margin's too, stands where `Lay` puts it: its row's `Lay::tile_top` under the scroller's top
///   and its scroll (`content-top + review-grid-y + sel-vp-y`), its column after the grid's side padding and gutter;
///   and it is one tile's size (212 px wide, `SEL_TILE_H` high).
///
/// Vertically within an eighth of a logical pixel: the layout adds each row's height and gap in single precision from
/// the spacer above the real rows down, and `Lay` multiplies; near the list's end (about 119000 px) one unit in the
/// last place is 1/128 px, and the window's rows make about twenty additions, each rounding by at most half a unit
/// (measured: 1/128 px at most, in the middle and at the end). A layout of the whole list (650 rows added one by one)
/// stands up to 0.45 px from this place at its end: not allowed here.
///
/// FALSIFIERS (run red first): restate one of the panel's numbers wrongly in `review_rows.rs`: `SEL_GRID_PAD_TOP` 7 to
/// 8 (every row a pixel low: the top reddens); the spacer above the real rows a pixel taller (in `Lay::spacers`,
/// `- SEL_ROW_GAP` to `- SEL_ROW_GAP + 1.0`: the top stays green, the middle reddens); the side padding 9 to 10 and the
/// gutter 18 to 16, so a tile keeps its 212 px and its height (`SEL_GRID_PAD_X`, `SEL_COL_GAP`): each column's place
/// reddens.
#[test]
fn the_writers_geometry_is_what_the_panel_lays_out() {
    let tile_w = (SEL_GRID_W - 2.0 * SEL_GRID_PAD_X - SEL_COL_GAP) / 2.0;
    for glass in [false, true] {
        let look = if glass { "the new glass" } else { "legacy blur" };
        let rig = PhotoRig::open(1300);
        rig.app.set_glass_on(glass);
        rig.ticks(2);
        let lay = Lay::one_run(rig.listed());
        let check = |at: &str| {
            let a = &rig.app;
            let grid = crate::test_rig::find(a, "MainWindow::selwrap / ReviewPanel::gridcol").into_iter().next().expect("the panel's grid");
            let grid_h = grid.size().height;
            assert!((grid_h - lay.content_h()).abs() < 0.125, "{look}, {at}: the grid is {grid_h} high, the list {}", lay.content_h());
            assert!((a.get_review_grid_w() - SEL_GRID_W).abs() < 0.01, "{look}, {at}: the scroller is {} wide, SEL_GRID_W {SEL_GRID_W}", a.get_review_grid_w());
            let first = a.get_sel_first_row() as usize;
            let tiles: Vec<(usize, usize)> = rig.model.iter().enumerate()
                .flat_map(|(i, r)| std::iter::once((first + i, 0)).chain(r.has_b.then_some((first + i, 1))))
                .collect();
            let items = rig.tile_items();
            assert_eq!(items.len(), tiles.len(), "{look}, {at}: precondition: the walk finds the model's tiles");
            // The scrolled content's top in the window, in double precision: the oracle adds no rounding of its own.
            let content = f64::from(a.get_content_top() + a.get_review_grid_y()) + f64::from(a.get_sel_vp_y());
            let mut worst = 0.0f64;
            for (item, &(row, col)) in items.iter().zip(&tiles) {
                // (`map_to_window` takes a point in the item's parent's frame: its own origin is `geometry().origin`.)
                let g = item.geometry();
                let p = item.map_to_window(g.origin);
                let (x, y) = (a.get_review_grid_x() + SEL_GRID_PAD_X + col as f32 * (tile_w + SEL_COL_GAP), content + f64::from(lay.tile_top(row)));
                let dy = (f64::from(p.y) - y).abs();
                worst = worst.max(dy);
                assert!(dy < 0.125, "{look}, {at}: row {row} stands at {} for {y} ({dy} px off)", p.y);
                assert!((p.x - x).abs() < 0.01, "{look}, {at}: row {row}, column {col} stands at x {} for {x}", p.x);
                assert!(
                    (g.size.width - tile_w).abs() < 0.01 && (g.size.height - SEL_TILE_H).abs() < 0.01,
                    "{look}, {at}: row {row}, column {col} is {} x {} for {tile_w} x {SEL_TILE_H}", g.size.width, g.size.height
                );
            }
            println!(
                "{look}, {at}: rows {first} to {}, scrolled {}: at most {worst:.4} px from Lay::tile_top; the grid {grid_h} for {}",
                first + rig.model.row_count() - 1, a.get_sel_vp_y(), lay.content_h()
            );
        };
        assert!(rig.app.get_sel_vp_y().abs() < 0.01, "{look}: precondition: the list's top: {}", rig.app.get_sel_vp_y());
        check("the top");
        rig.wheel(-(lay.content_h() / 2.0));
        rig.ticks(2);
        assert!(rig.app.get_sel_first_row() > 0 && rig.app.get_sel_vp_y() < -50_000.0, "{look}: precondition: the list's middle: {}", rig.app.get_sel_vp_y());
        check("the middle");
        rig.wheel(-1.0e6);
        rig.ticks(2);
        assert_eq!(rig.app.get_sel_first_row() as usize + rig.model.row_count(), lay.rows(), "{look}: precondition: the list's end, its last row real");
        check("the end");
        rig.app.set_sel_open(false);
    }
}

/// THE CONTRACT (the clean-up's step 1.7, part A): **the number of tiles that exist depends on the panel's view, not
/// on the list's length.** The photo view's panel on 100 and on 1300 marked photos, the same window: the same number
/// of `SelTile` elements exists for both, no more than the rows the view can need (two tiles a row); and it stays so
/// with the long list scrolled by the wheel into its middle and to its end.
///
/// FALSIFIER (this row was red before the photo view's rows became a window: 100 and 1300 tiles): in
/// `review_rows.rs`, `Lay::window`, answer `(0, self.rows)` (every row real).
#[test]
fn the_tiles_that_exist_follow_the_panels_view_not_the_lists_length() {
    let short = PhotoRig::open(100);
    let long = PhotoRig::open(1300);
    assert_eq!((short.listed(), long.listed()), (100, 1300), "precondition: the two lists");
    let view_h = long.app.get_sel_vp_h();
    assert!(view_h > 300.0 && (short.app.get_sel_vp_h() - view_h).abs() < 0.01, "precondition: the same view, with a height: {view_h}");
    let most = 2 * rows_a_view_needs(view_h);
    let (few, many) = (short.tiles_built(), long.tiles_built());
    assert!(few > 0 && few <= most && many <= most, "a view {view_h} px high needs at most {most} tiles: {few} exist for 100 photos, {many} for 1300");
    assert_eq!(few, many, "the same view over 100 and over 1300 photos builds the same number of tiles");
    // Scrolled into the middle and to the end by the wheel: still the view's tiles only.
    long.wheel(-300.0 * SEL_ROW_PITCH);
    long.ticks(2);
    assert!(long.app.get_sel_vp_y() < -50_000.0, "precondition: the wheel scrolled the list into its middle: {}", long.app.get_sel_vp_y());
    let middle = long.tiles_built();
    assert!(middle > 0 && middle <= most, "in the list's middle {middle} tiles exist, at most {most} wanted");
    assert!(long.tiles_laid_out() >= 4, "the view shows tiles there: {}", long.tiles_laid_out());
    long.wheel(-1.0e6);
    long.ticks(2);
    let end = long.tiles_built();
    assert!(end > 0 && end <= most, "at the list's end {end} tiles exist, at most {most} wanted");
    assert!(long.tiles_laid_out() >= 4, "the view shows tiles at the end: {}", long.tiles_laid_out());
    short.app.set_sel_open(false);
    long.app.set_sel_open(false);
}

/// THE MEASURE (ignored; `--ignored --nocapture`, the lines `CL17A-MEASURE`): the photo view's panel on 100 and on
/// 1300 marked photos. What exists, and what one tick costs in this rig: the producer alone; the producer and Slint's
/// start-of-frame work after a real wheel event; the same after a picture landed for a tile in view. WHAT THIS RIG
/// COVERS: the producer's Rust, the making of the elements the model asks for and the `changed` handlers. WHAT IT
/// CANNOT COVER: the layout and the drawing (the testing backend draws nothing and solves a layout only where a test
/// reads a geometry): that time is the picture lane's (`platform-tests/stage_look_review.rs`, `FALCON_LOOK_REVIEW_COST=1`).
/// The test build compiles the app's own code and the interface crate unoptimised, so every time here is longer than
/// the shipped app's; the two list sizes side by side are what the measure is for.
#[test]
#[ignore]
fn measure_the_photo_views_panel_on_100_and_1300_marked_photos() {
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
    let stat = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        (v[v.len() / 2], v[v.len() - 1])
    };
    for marked in [100usize, 1300] {
        let t = Instant::now();
        let rig = PhotoRig::open(marked);
        let open = ms(t);
        let built = rig.tiles_built();
        // The producer alone, nothing changed.
        let t = Instant::now();
        for _ in 0..500 {
            rig.step();
        }
        let idle = ms(t) / 500.0 * 1e3;
        // A real wheel event and the tick after it, forty times.
        let mut wheel = Vec::new();
        let mut wheel_step = Vec::new();
        for _ in 0..40 {
            rig.wheel(-120.0);
            let t = Instant::now();
            rig.step();
            wheel_step.push(ms(t));
            flush();
            frame(&rig.app);
            wheel.push(ms(t));
        }
        let scrolled = rig.app.get_sel_vp_y();
        // A picture lands for a photo whose tile is in view, thirty times (another picture each time).
        let row = (-scrolled / SEL_ROW_PITCH).floor() as usize + 1;
        let photo = (0..rig.shots.len()).filter(|i| i % 5 != 4).nth(2 * row).expect("a listed photo in view");
        let mut land = Vec::new();
        let mut land_step = Vec::new();
        for k in 0..30u8 {
            rig.land(photo, k);
            let t = Instant::now();
            rig.step();
            land_step.push(ms(t));
            flush();
            frame(&rig.app);
            land.push(ms(t));
        }
        let (w, ws, l, ls) = (stat(wheel), stat(wheel_step), stat(land), stat(land_step));
        println!(
            "CL17A-MEASURE {marked} marked photos of {} ({} rows): {built} SelTile elements exist, {} rows in the model; \
             opening the panel (three ticks) {open:.1} ms; the producer alone, nothing changed {idle:.1} microseconds a tick; \
             a tick after a wheel event, median (worst): the producer {:.3} ({:.3}) ms, with Slint's start of frame \
             {:.3} ({:.3}) ms; a tick after a picture landed: the producer {:.3} ({:.3}) ms, with Slint's start of frame \
             {:.3} ({:.3}) ms; the list stands at {scrolled:.0} px",
            rig.shots.len(), marked.div_ceil(2), rig.model.row_count(), ws.0, ws.1, w.0, w.1, ls.0, ls.1, l.0, l.1,
        );
        rig.app.set_sel_open(false);
    }
}

// ── WHAT A PERSON HAS IN HAND STAYS THROUGH A CHANGE OF THE WINDOW (the brief's point 4) ──────────────────────────

/// A RESET TILE SET CANNOT STRAND THE HOVER, IN THE TICK THAT DESTROYS ITS TILE (ledger L22: "a destroyed TouchArea
/// never fires `changed has-hover`"; `tipgeom_tests::review::a_reset_tile_set_cannot_strand_the_hover` measures that hazard
/// in Slint). The photo view's panel on 100 marked photos, the pointer resting on a tile (a real move), and the
/// frame work the timer runs: (1) two photos leave the list (their stars taken off), so the list has a row fewer and
/// the window is set whole: every tile is made anew, the hovered one too; (2) a scroll asked for by Rust (the channel
/// of the opening recentre, a landing's hold and the pin's follow) takes the hovered tile's row out of the window.
/// Each time the hovered index is -1 when the panel's frame work ends, before anything of Slint's has run: the
/// hover preview reads it later in the same tick (`step_hover_preview`), and no Slint-side observer could clear it.
///
/// FALSIFIERS (run red first): (1) drop `app.set_sel_hover_idx(-1);` from `step_selection`'s arm for a list of
/// another row count (`review_selection.rs`); (2) drop the clear under `if window.removed` in `place_window`.
#[test]
fn a_reset_tile_set_clears_the_hover_in_the_tick_that_destroys_its_tile() {
    let rig = PhotoRig::open(100);
    let hovered = rig.rest_on_tile(0);
    assert!(hovered >= 0, "premise: the pointer rests on the first tile: {hovered}");
    // (1) The last two photos of the list lose their stars: 98 photos, 49 rows for 50.
    let rows = rig.app.get_sel_row_count();
    let gone: Vec<usize> = (0..rig.shots.len()).rev().filter(|&i| rig.ratings.borrow()[i] >= 1).take(2).collect();
    for &i in &gone {
        rig.ratings.borrow_mut()[i] = 0;
    }
    rig.sel_gen.set(rig.sel_gen.get() + 1);
    rig.frame_work(None);
    assert_eq!(rig.app.get_sel_row_count(), rows - 1, "premise: the list has a row fewer");
    assert_eq!(rig.app.get_sel_hover_idx(), -1, "(1) the step that made every tile anew cleared the hovered photo in that tick");
    flush();
    frame(&rig.app);
    // (2) A tile hovered again; a scroll asked for by Rust, twenty rows down: the hovered tile's row leaves the window.
    let hovered = rig.rest_on_tile(1);
    assert!(hovered >= 0, "premise: the pointer rests on a tile again: {hovered}");
    Source::Folder.scroll_to(&rig.app, -(20.0 * SEL_ROW_PITCH));
    rig.frame_work(None);
    assert!(rig.app.get_sel_first_row() > 10, "premise: the window was placed for the asked scroll: first row {}", rig.app.get_sel_first_row());
    assert_eq!(rig.app.get_sel_hover_idx(), -1, "(2) the write that took the hovered tile out of the window cleared it in that tick");
    rig.app.set_sel_open(false);
}

/// A TILE THAT STAYS IN THE WINDOW KEEPS ITS ELEMENTS THROUGH A SCROLL (the brief's point 4: the window moves by its
/// ends, so what a person has in hand on a tile is not made anew by a scroll). The photo view's panel on 1300 marked
/// photos, scrolled into the middle of the list, and the timer's frame work each tick:
/// - (1) a real wheel scroll of a row and a half moves the window by its ends: every tile of a row that stays is the
///   SAME element before and after (its `SelTile` item; the pointer's hover lives in it), the rows that left are gone;
/// - (2) a press held on a tile in view through a scroll asked for by Rust (the channel of a landing's hold and the
///   pin's follow): the release is that tile's click (`sel-jump` with its photo);
/// - (3) a drag to Compare in flight through a scroll of ten rows asked for by Rust (the wheel does not reach the
///   scroller while a tile holds the pointer): the drag still follows the pointer and the drop on
///   Compare's A half sends the dragged photo there (`sel-to-compare`): the tile was held in the window
///   (`review_rows::Kept::Hold`), and after the drop the window is the view's again.
///
/// FALSIFIERS (run red first): set the window whole at every write (`review_rows.rs`, `Rows::write`: `let whole =
/// self.sigs.len() != model.row_count();` to `let whole = true;`): legs (1) and (2) redden; write a held window as any
/// other (`if kept == Kept::Hold && !whole` to `if false && kept == Kept::Hold && !whole`): leg (3) reddens.
#[test]
fn a_tile_that_stays_in_the_window_keeps_its_elements_through_a_scroll() {
    let rig = PhotoRig::open(1300);
    let view_h = rig.app.get_sel_vp_h();
    rig.wheel(-(300.0 * SEL_ROW_PITCH));
    rig.ticks(2);
    let first = |rig: &PhotoRig| rig.app.get_sel_first_row() as usize;
    // (1) A wheel scroll of a row and a half.
    let (f0, before) = (first(&rig), rig.tile_items());
    assert_eq!(before.len(), rig.model.iter().map(|r| 1 + usize::from(r.has_b)).sum::<usize>(), "precondition: the walk finds the model's tiles");
    rig.wheel(-(1.5 * SEL_ROW_PITCH));
    rig.ticks(2);
    let (f1, after) = (first(&rig), rig.tile_items());
    assert!(f1 > f0, "precondition: the window moved by its ends ({f0} to {f1})");
    let stay = f1..(f0 + before.len() / 2).min(f1 + after.len() / 2);
    assert!(stay.len() >= 3, "precondition: rows stay in the window: {stay:?}");
    for r in stay {
        for col in 0..2 {
            assert!(before[2 * (r - f0) + col] == after[2 * (r - f1) + col], "row {r}, tile {col}: the same element before and after the scroll");
        }
    }
    for r in f0..f1 {
        assert!(!after.contains(&before[2 * (r - f0)]), "row {r} left the window: its tiles are gone");
    }
    // (2) A press held on a tile in view through a scroll of one row asked for by Rust.
    let jumped = Rc::new(Cell::new(-1));
    let j = jumped.clone();
    rig.app.on_sel_jump(move |i| j.set(i));
    let photo = rig.rest_on_tile(0);
    assert!(photo >= 0, "precondition: the pointer rests on a tile: {photo}");
    let (x, y) = rig.tile_centre(0);
    rig.button(x, y, true);
    let f2 = first(&rig);
    Source::Folder.scroll_to(&rig.app, rig.app.get_sel_vp_y() - SEL_ROW_PITCH);
    rig.ticks(2);
    assert!(first(&rig) > f2, "precondition: the window moved under the held press ({f2} to {})", first(&rig));
    rig.button(x, y, false);
    assert_eq!(jumped.get(), photo, "(2) the release is the pressed tile's click");
    // (3) A drag to Compare in flight through a scroll of ten rows.
    let sent = Rc::new(Cell::new((-1, -1)));
    let s = sent.clone();
    rig.app.on_sel_to_compare(move |i, zone| s.set((i, zone)));
    let photo = rig.rest_on_tile(0);
    let (x, y) = rig.tile_centre(0);
    rig.button(x, y, true);
    rig.pointer(x + 20.0, y + 20.0);
    assert!(rig.app.get_sel_dragging() && rig.app.get_sel_drag_idx() == photo, "precondition: a drag to Compare of photo {photo}");
    rig.tick();
    let vp = rig.app.get_sel_vp_y();
    let at = rig.model.iter().flat_map(|r| std::iter::once(r.a.idx).chain(r.has_b.then_some(r.b.idx))).position(|i| i == photo).expect("the dragged tile is real");
    let dragged = rig.tile_items()[at].clone();
    // While a tile holds the pointer Slint gives it every pointer event, the wheel's too: under a drag (and a held
    // press) the list scrolls only by a request of Rust's (a landing's hold, a folder's recentre, the pin's follow).
    rig.wheel(-(10.0 * SEL_ROW_PITCH));
    assert_eq!(rig.app.get_sel_vp_y(), vp, "the wheel does not scroll the list under a drag");
    Source::Folder.scroll_to(&rig.app, vp - 10.0 * SEL_ROW_PITCH);
    rig.ticks(2);
    assert!(rig.app.get_sel_vp_y() < vp - 9.0 * SEL_ROW_PITCH, "precondition: the list scrolled ten rows under the drag");
    assert!(rig.tile_items().contains(&dragged), "(3) the dragged tile is the same element after the scroll: held in the window");
    let w = rig.app.window().size().to_logical(rig.app.window().scale_factor());
    let a = (w.width - rig.app.get_stage_w() / 2.0 - 14.0 - 92.0, rig.app.get_content_top() + rig.app.get_stage_h() / 2.0);
    rig.pointer(a.0, a.1);
    let at = (rig.app.get_sel_drag_x(), rig.app.get_sel_drag_y());
    assert!((at.0 - a.0).abs() < 0.01 && (at.1 - a.1).abs() < 0.01, "(3) the drag follows the pointer after the scroll: {at:?} for {a:?}");
    assert_eq!(rig.app.get_sel_drag_zone(), 0, "(3) over Compare's A half");
    rig.button(a.0, a.1, false);
    assert_eq!(sent.get(), (photo, 0), "(3) the drop sends the dragged photo to A");
    assert!(!rig.app.get_sel_dragging(), "(3) the drag ended");
    rig.ticks(2);
    let built = rig.tiles_built();
    assert!(built <= 2 * rows_a_view_needs(view_h), "after the drop the window is the view's again: {built} tiles");
    rig.app.set_sel_open(false);
}

/// A TILE THAT LEAVES THE WINDOW AND COMES BACK SHOWS ITS PICTURE IN THAT SAME FRAME while the thumbnail cache holds
/// it (the brief's point 4). The photo view's panel on 1300 marked photos: pictures land for the ten photos of the
/// list's first five rows; the wheel takes those rows far out of the window and brings them back; in the first frame
/// after the wheel event (the timer's frame work, then Slint's start of frame) each of the ten tiles shows its picture
/// from the cache, and none of them is asked for again.
///
/// WHAT THE CACHE'S BOUND MEANS (reported, not changed): the thumbnail cache keeps `THUMB_CACHE_MAX` = 400 pictures
/// (`main.rs`; the whole folder when the folder is prepared), evicting the farthest from the photo on screen and never
/// a tile the open panel pins (the window's rows). A tile that comes back after its picture was evicted shows its
/// placeholder until the panel's demand-loading has it decoded again, exactly as at the job's base, where the row
/// was rewritten with the placeholder on the first pass after the eviction.
///
/// FALSIFIER (run red first): place the window only on a pass that makes the list (`step_selection`: `if open {` above
/// `place_window(app, view, feed, plan, kept, None)` to `if open && dirty {`).
#[test]
fn a_tile_that_leaves_the_window_and_comes_back_shows_its_picture_in_that_same_frame() {
    let rig = PhotoRig::open(1300);
    let photos: Vec<usize> = (0..rig.shots.len()).filter(|i| i % 5 != 4).take(10).collect();
    for (k, &i) in photos.iter().enumerate() {
        rig.land(i, k as u8);
    }
    rig.ticks(2);
    let shown = |rig: &PhotoRig| -> usize {
        rig.model.iter().flat_map(|r| [r.a, r.b]).filter(|t| photos.contains(&(t.idx as usize)) && t.valid && t.thumb.size().width == 6).count()
    };
    assert_eq!(shown(&rig), 10, "precondition: the first five rows show their pictures");
    rig.wheel(-(100.0 * SEL_ROW_PITCH));
    rig.ticks(2);
    assert!(rig.app.get_sel_first_row() > 10 && shown(&rig) == 0, "precondition: those rows left the window");
    let _ = rig._asked.try_iter().count();
    rig.wheel(1.0e6);
    rig.tick();
    assert_eq!(rig.app.get_sel_first_row(), 0, "the wheel brought the list back to its top");
    assert_eq!(shown(&rig), 10, "each of the ten tiles shows its picture in the first frame after the wheel event");
    let asked: Vec<usize> = rig._asked.try_iter().map(|r| r.idx).collect();
    assert!(photos.iter().all(|i| !asked.contains(i)), "none of them is asked for again: {asked:?}");
    rig.app.set_sel_open(false);
}

/// WHERE THE SCROLL LANDS AFTER EACH NAMED ACTION is where the job's base put it, on the list's arithmetic (the
/// brief's point 4). The photo view's panel on 1300 marked photos (650 rows), the timer's frame work each tick:
/// - opening the panel on a photo deep in the list, and a folder change under the open panel: the photo's row in
///   the middle of the view by the base's own arithmetic ([`one_run::recenter`]: `sel_recenter_vp_y` at
///   the job's base), with a laid-out tile centred in the view and that photo in it;
/// - a rating (the list keeps its photos), a mark that takes a photo above the view off the list, a filter chip
///   whose list still reaches the view: no scroll is asked for, the scroller keeps its place to the pixel, and its
///   places show the list's photos (one place later after the photo taken off above it);
/// - the scroll bar dragged past its end and past its start: the list's end, `-(rows × pitch − view)`, and 0 (the
///   bar maps onto the scroller's extent, the list's height `sel-content-h`); the jump list reads the same extent
///   over the row count (`jr-row-h`): exactly one pitch a row.
///
/// The pin's keys land by `Lay::reveal`, the base's `sel_reveal_vp_y` to a hundredth of a pixel for every row
/// (`the_row_geometry_is_one_run_s_without_lines_and_keeps_a_rule_s_room_with_them`), run through the real keys in
/// `review_pin_tests.rs` (`the_panel_scrolls_just_enough_to_show_the_stepped_to_tile`).
///
/// AT THE JOB'S BASE the scroller's extent was the laid-out grid's height, which added 650 row heights one by one in
/// single precision and stood 0.45 px taller than rows × pitch (the picture lane at cb9b6b63: "the end at
/// -118618.12 (650 rows less the view: -118617.67)"). A landing that reads the extent (the list's end by the wheel or
/// the bar, a jump near the end) now stands up to that part of a pixel higher: `QUESTION-CL17C.md`.
///
/// FALSIFIERS (run red first): give the scroller the built rows' height (`review_rows.rs`, `Lay::content_h`:
/// `self.tile_top(self.rows - 1) + SEL_TILE_H` to `self.tile_top(self.rows.min(8) - 1) + SEL_TILE_H`): the bar's
/// leg reddens; drop the `- (view_h - SEL_TILE_H) / 2.0` term of `Lay::recenter`: the opening leg reddens.
#[test]
fn the_scroll_lands_where_the_list_s_arithmetic_puts_it_after_each_named_action() {
    let rig = PhotoRig::open(1300);
    let view_h = rig.app.get_sel_vp_h();
    let listed: Vec<usize> = (0..rig.shots.len()).filter(|i| i % 5 != 4).collect();
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    let first = |rig: &PhotoRig| rig.app.get_sel_first_row() as usize;
    let photo_at = |rig: &PhotoRig, place: usize| -> i32 {
        let row = rig.model.row_data(place / 2 - first(rig)).expect("a real row");
        if place.is_multiple_of(2) { row.a.idx } else { row.b.idx }
    };
    // A laid-out tile whose centre is the view's centre.
    let centred = |rig: &PhotoRig| {
        frame(&rig.app);
        let mid = rig.app.get_content_top() + rig.app.get_review_grid_y() + view_h / 2.0;
        E::find_by_element_type_name(&rig.app, "SelTile").filter(|e| e.size().width > 1.0)
            .any(|e| (e.absolute_position().y + e.size().height / 2.0 - mid).abs() < 0.5)
    };
    // OPENING the panel on the photo at list place 800 (row 400).
    rig.current.set(listed[800]);
    rig.app.set_sel_open(false);
    rig.ticks(2);
    // (The app draws the opened panel before its timer's next tick: the scroller exists when the recentre asks.)
    rig.app.set_sel_open(true);
    frame(&rig.app);
    flush();
    rig.ticks(3);
    let want = one_run::recenter(400, view_h, 650);
    assert!(near(rig.app.get_sel_vp_y(), want), "opening: row 400 in the middle: {} for {want}", rig.app.get_sel_vp_y());
    assert!(centred(&rig) && photo_at(&rig, 800) == listed[800] as i32, "opening: the photo's tile is centred in the view");
    // A FOLDER CHANGE under the open panel, scrolled away first: the same recentre.
    rig.wheel(-(30.0 * SEL_ROW_PITCH));
    rig.ticks(2);
    rig.generation.set(rig.generation.get() + 1);
    rig.ticks(3);
    assert!(near(rig.app.get_sel_vp_y(), want), "a folder change: row 400 in the middle again: {}", rig.app.get_sel_vp_y());
    // A RATING in place: nothing moves.
    let (vp, f) = (rig.app.get_sel_vp_y(), first(&rig));
    let places: Vec<i32> = (2 * f..2 * f + 8).map(|p| photo_at(&rig, p)).collect();
    rig.ratings.borrow_mut()[listed[2 * f + 3]] = 4;
    rig.sel_gen.set(rig.sel_gen.get() + 1);
    rig.ticks(2);
    assert!(rig.app.get_sel_vp_y() == vp && first(&rig) == f, "a rating: the scroller keeps its place");
    assert_eq!((2 * f..2 * f + 8).map(|p| photo_at(&rig, p)).collect::<Vec<_>>(), places, "a rating: the same photos in the same places");
    // A MARK THAT TAKES A PHOTO ABOVE THE VIEW OFF THE LIST (its star off: untouched, so not Reviewed).
    rig.ratings.borrow_mut()[listed[100]] = 0;
    rig.sel_gen.set(rig.sel_gen.get() + 1);
    rig.ticks(2);
    assert!(rig.app.get_sel_vp_y() == vp && first(&rig) == f, "a mark above the view: the scroller keeps its place");
    assert_eq!((2 * f..2 * f + 7).map(|p| photo_at(&rig, p)).collect::<Vec<_>>(), places[1..].to_vec(), "a mark above the view: each place shows the photo one place later");
    // A FILTER CHIP whose list still reaches the view: every second listed photo flagged, then the Picks chip.
    for (k, &i) in listed.iter().enumerate() {
        if k % 2 == 0 {
            rig.marks.borrow_mut()[i] = crate::support::MARK_FLAG;
        }
    }
    rig.sel_gen.set(rig.sel_gen.get() + 1);
    rig.wheel(1.0e6);
    rig.ticks(2);
    rig.wheel(-(100.0 * SEL_ROW_PITCH + 61.0));
    rig.ticks(2);
    let (vp, f) = (rig.app.get_sel_vp_y(), first(&rig));
    assert!(f > 90 && f < 110, "precondition: the view stands near row 100: first row {f}");
    rig.filter_mode.set(1);
    rig.sel_gen.set(rig.sel_gen.get() + 1);
    rig.app.set_filter_mode(1);
    rig.ticks(2);
    assert_eq!(rig.app.get_sel_row_count(), 325, "precondition: the Picks list, 650 photos");
    assert!(rig.app.get_sel_vp_y() == vp && first(&rig) == f, "a filter chip: the scroller keeps its place");
    rig.filter_mode.set(0);
    rig.sel_gen.set(rig.sel_gen.get() + 1);
    rig.app.set_filter_mode(0);
    rig.ticks(2);
    // THE SCROLL BAR dragged past its end, then past its start.
    let rows = rig.app.get_sel_row_count() as f32;
    let bar = E::find_by_element_type_name(&rig.app, "MiniVBar").next().expect("the scroll bar");
    let (p, s) = (bar.absolute_position(), bar.size());
    let x = p.x + s.width / 2.0;
    rig.pointer(x, p.y + s.height / 2.0);
    rig.button(x, p.y + s.height / 2.0, true);
    rig.pointer(x, p.y + s.height + 60.0);
    rig.ticks(2);
    let end = -(rows * SEL_ROW_PITCH - view_h);
    assert!(near(rig.app.get_sel_vp_y(), end), "the bar at its end: the list's end {end}: {}", rig.app.get_sel_vp_y());
    rig.pointer(x, p.y - 60.0);
    rig.ticks(2);
    assert_eq!(rig.app.get_sel_vp_y(), 0.0, "the bar at its start: the list's start");
    rig.button(x, p.y - 60.0, false);
    // THE JUMP LIST's row height: the scroller's extent over the row count.
    assert!(near(rig.app.get_sel_content_h() / rows, SEL_ROW_PITCH), "the jump list's row height is one pitch: {}", rig.app.get_sel_content_h() / rows);
    rig.app.set_sel_open(false);
}

/// EVERY COUNT THE PANEL AND ITS BUTTONS SHOW IS THE LIST'S, AND THE JUMP LIST'S ENTRIES ARE THE LIST'S ROWS ANYWHERE
/// IN IT (the brief's point 4). The photo view's panel on 1300 marked photos with the jump list's twelve entries: the
/// row count the empty state, the jump list's arithmetic and the menu read (`sel-row-count`: 650), the photo count
/// beside the jump list (`review-jump-photos`: 1300), the counts of the chips (`count-reviewed`, `count-rated`: 1300
/// each); each entry's tiles (`review-jump-tiles`) are its sampled row's own photos, fed by list place, though most of
/// the rows are far outside the window; with an empty list the row count is 0 (the empty state).
///
/// FALSIFIER (run red first): feed the entries from the window's rows only (`place_window`: `.filter(|&r| r <
/// lay.rows())` to `.filter(|&r| r < lay.rows() && r >= want.0 && r < want.0 + want.1)`).
#[test]
fn every_count_is_the_list_s_and_the_jump_list_s_entries_are_its_rows_anywhere_in_it() {
    let rig = PhotoRig::open(1300);
    rig.app.set_review_jump_n(12);
    rig.ticks(2);
    let listed: Vec<usize> = (0..rig.shots.len()).filter(|i| i % 5 != 4).collect();
    assert_eq!((rig.app.get_sel_row_count(), rig.app.get_review_jump_photos()), (650, 1300), "the row count and the photo count");
    assert_eq!((rig.app.get_count_reviewed(), rig.app.get_count_rated()), (1300, 1300), "the chips' counts");
    let picks: Vec<usize> = rig.app.get_review_jump_rows().iter().map(|r| r as usize).collect();
    assert_eq!(picks, crate::support::jump_rows(650, 12), "the entries are the sampler's rows");
    let tiles = rig.app.get_review_jump_tiles();
    assert_eq!(tiles.row_count(), 12, "one row of tiles an entry");
    let (f, n) = (rig.app.get_sel_first_row() as usize, rig.model.row_count());
    assert!(picks.iter().filter(|&&r| r < f || r >= f + n).count() >= 10, "precondition: most entries are outside the window");
    for (k, &r) in picks.iter().enumerate() {
        let t = tiles.row_data(k).expect("the entry's tiles");
        assert_eq!((t.a.idx, t.b.idx), (listed[2 * r] as i32, listed[2 * r + 1] as i32), "entry {k}: row {r}'s own photos");
    }
    // An empty list: the Picks chip with nothing flagged.
    rig.filter_mode.set(1);
    rig.sel_gen.set(rig.sel_gen.get() + 1);
    rig.app.set_filter_mode(1);
    rig.ticks(2);
    assert_eq!((rig.app.get_sel_row_count(), rig.app.get_review_jump_photos(), rig.model.row_count()), (0, 0, 0), "an empty list: no rows (the empty state)");
    rig.app.set_sel_open(false);
}

/// THE MENU'S BACKDROP SAMPLES THE TILES THE PANEL DRAWS, ANYWHERE IN A LONG LIST (`window_glass::backdrop_layers`: the
/// picture a context menu blurs while the Review panel is open). The photo view's panel on 1300 marked photos, the
/// tile menu open, at the list's top, a few rows down (the window's first real row past 0) and in its middle: each
/// picture box the backdrop samples stands on the drawn tile of that same photo (its top-left on the tile's, its width
/// the tile's), and every tile the scroller's view shows is sampled. The model holds the window of real rows, so its
/// row `k` is the list's row `sel-first-row + k`.
///
/// FALSIFIER (run red first): in `backdrop_layers`, read the model by the list's row again (`row_index-first_real` to
/// `row_index`, the bounds `.max(first_real)` and `first_real+model.row_count()` back to none and `model.row_count()`):
/// a few rows down the pictures stand two rows off their tiles, in the middle none is sampled.
#[test]
fn the_menu_backdrop_samples_the_tiles_the_panel_draws_anywhere_in_a_long_list() {
    let rig = PhotoRig::open(1300);
    let a = &rig.app;
    let (cache, gamut, frost) = (RefCell::new(crate::tick::FastCache::new()), RefCell::new(crate::meta::ShotGamuts::new()), crate::tick::FrostMap::default());
    let check = |at: &str| {
        // The tiles the panel draws: each real tile's photo (the model's order) and its rectangle in the window.
        let photos: Vec<i32> = rig.model.iter().flat_map(|r| std::iter::once(r.a.idx).chain(r.has_b.then_some(r.b.idx))).collect();
        let tiles: Vec<(i32, f32, f32, f32, f32)> = rig.tile_items().iter().zip(&photos).map(|(item, &photo)| {
            // (`map_to_window` takes a point in the item's parent's frame: its own origin is `geometry().origin`.)
            let g = item.geometry();
            let p = item.map_to_window(g.origin);
            (photo, p.x, p.y, g.size.width, g.size.height)
        }).collect();
        assert_eq!(tiles.len(), photos.len(), "{at}: precondition: the walk finds the model's tiles");
        crate::photo_menu::show(a, true);
        let layers = crate::window_glass::backdrop_layers(a, 0, false, 0, 0, &cache, &gamut, &rig.rot, &frost, true, &crate::window_glass::Behind::default()).expect("the backdrop's layers");
        a.set_sel_ctx_open(false);
        // The backdrop's rectangles are the window's less `content-top`.
        let top = a.get_content_top();
        let sampled: Vec<(usize, f32, f32, f32)> = layers.iter().filter(|l| l.cover).map(|l| (l.id, l.rect.x, l.rect.y + top, l.rect.w)).collect();
        for &(id, x, y, w) in &sampled {
            let tile = tiles.iter().find(|t| t.0 == id as i32).unwrap_or_else(|| panic!("{at}: photo {id}'s picture is sampled, but no real tile shows it"));
            assert!(
                (x - tile.1).abs() < 1.0 && (y - tile.2).abs() < 1.0 && (w - tile.3).abs() < 0.01,
                "{at}: photo {id}'s picture box ({x}, {y}, {w}) stands on its tile ({}, {}, {})", tile.1, tile.2, tile.3
            );
        }
        let (view_top, view_h) = (top + a.get_review_grid_y(), a.get_sel_vp_h());
        let shown: Vec<i32> = tiles.iter().filter(|t| t.2 < view_top + view_h && t.2 + t.4 > view_top).map(|t| t.0).collect();
        assert!(shown.len() >= 4, "{at}: precondition: the view shows tiles: {shown:?}");
        for photo in &shown {
            assert!(sampled.iter().any(|s| s.0 as i32 == *photo), "{at}: photo {photo}'s tile is in view and not sampled ({} sampled)", sampled.len());
        }
    };
    check("the top");
    rig.wheel(-(4.0 * SEL_ROW_PITCH));
    rig.ticks(2);
    assert!(a.get_sel_first_row() > 0, "precondition: a few rows down the window starts past row 0: {}", a.get_sel_first_row());
    check("a few rows down");
    rig.wheel(-(Lay::one_run(rig.listed()).content_h() / 2.0));
    rig.ticks(2);
    assert!(a.get_sel_vp_y() < -50_000.0, "precondition: the list's middle: {}", a.get_sel_vp_y());
    check("the middle");
    a.set_sel_open(false);
}

// ── ONE TEST SET FOR THE WRITER (the brief's point 5, the plan's rule 5: "one behaviour, one test set") ─────────────

/// A SOURCE OF THE PANEL'S LIST, driven through its real producer: the photo view's ([`PhotoRig`]) and the Library's
/// (`roll_review_tests.rs`, `LibraryList`, on the roll's rig). The writer's contract is stated ONCE against this
/// ([`contract_the_window`], [`contract_a_row_that_stays`], [`contract_only_a_changed_row`],
/// [`contract_the_list_shrinks_under_the_view`]) and each source's row runs all four.
pub(crate) trait ListRig {
    fn app(&self) -> &ui::MainWindow;
    /// The list's layout as the source must make it, written out by the test (not read from the producer).
    fn lay(&self) -> Lay;
    /// The panel's scroller as the source's producer reads it: its place (`viewport-y`) and its height.
    fn view(&self) -> (f32, f32);
    /// The source's published family of window properties, with the model's row count.
    fn family(&self) -> Family;
    /// Each real tile's place in the list, in the model's order.
    fn real_places(&self) -> Vec<usize>;
    /// A real wheel event over the panel's tiles, then the frames after it.
    fn scroll_by(&self, dy: f32);
    /// How many rows that stayed in the window were written again, in all.
    fn writes(&self) -> usize;
    /// The photo at a list place gets a mark its tile shows (it stays on the list), then the frames after it.
    fn change(&self, place: usize);
    /// Two photos leave the list (one row fewer), then the frames after it.
    fn shrink(&self);
}

/// A source's window as the panel reads it: the first real row, the model's rows, the two spacers, the list's height
/// (the scroller's extent) and its row count.
#[derive(Debug)]
pub(crate) struct Family {
    pub(crate) first: usize,
    pub(crate) real: usize,
    pub(crate) pad_top: f32,
    pub(crate) pad_bot: f32,
    pub(crate) content_h: f32,
    pub(crate) rows: usize,
}

/// The window's `SelTile` elements in the model's order, each as its item (a walk of the window's whole element tree:
/// the testing backend's own search answers only elements in view). A tile keeps its item for as long as it is not
/// made anew.
pub(crate) fn tile_items(app: &ui::MainWindow) -> Vec<i_slint_core::item_tree::ItemRc> {
    fn walk(item: &i_slint_core::item_tree::ItemRc, out: &mut Vec<i_slint_core::item_tree::ItemRc>) {
        let elements = item.element_count().unwrap_or(0);
        if (0..elements).any(|k| item.element_type_names_and_ids(k).is_some_and(|v| v.iter().any(|(ty, _)| ty.as_str() == "SelTile"))) {
            out.push(item.clone());
        }
        let mut child = item.first_child();
        while let Some(c) = child {
            walk(&c, out);
            child = c.next_sibling();
        }
    }
    frame(app);
    let root = i_slint_core::window::WindowInner::from_pub(app.window()).window_item_rc().expect("the window's root item");
    let mut out = Vec::new();
    walk(&root, &mut out);
    out
}

/// (1) WHICH ROWS ARE REAL, THE SPACERS AND THE LIST'S HEIGHT. At the list's top, in its middle and at its end (the
/// wheel): the model holds exactly the rows `Lay::window` gives for the scroller's place and height; each real tile is
/// the list's at its place; the spacers with the real rows (each with its gap, a folder's first row with its line's
/// room) make the list's whole height, `Lay::content_h`, the scroller's extent; at the end the last photo is real and
/// no spacer stands under it.
pub(crate) fn contract_the_window(rig: &dyn ListRig) {
    let lay = rig.lay();
    let check = |at: &str| {
        let ((vp, vh), f) = (rig.view(), rig.family());
        assert_eq!(f.rows, lay.rows(), "{at}: the row count");
        assert!((f.content_h - lay.content_h()).abs() < 0.01, "{at}: the list's height {} for {}", f.content_h, lay.content_h());
        assert_eq!((f.first, f.real), lay.window(-vp, vh), "{at}: the real rows are the window of the view at {vp}");
        let (p0, (pl, nl)) = (lay.places(f.first).0, lay.places(f.first + f.real - 1));
        assert_eq!(rig.real_places(), (p0..pl + nl).collect::<Vec<_>>(), "{at}: each real tile is the list's at its place");
        let start = lay.tile_top(f.first) - if lay.line(f.first) { lay.extra() } else { 0.0 };
        let gap = |on: bool| if on { SEL_ROW_GAP } else { 0.0 };
        let whole = SEL_GRID_PAD_TOP + f.pad_top + gap(f.first > 0) + (lay.tile_top(f.first + f.real - 1) + SEL_TILE_H - start)
            + gap(f.first + f.real < lay.rows()) + f.pad_bot + SEL_GRID_PAD_BOT;
        assert!((whole - f.content_h).abs() < 0.01, "{at}: the spacers and the real rows make the whole height: {whole} for {}", f.content_h);
    };
    check("the top");
    rig.scroll_by(-(lay.content_h() / 2.0));
    check("the middle");
    rig.scroll_by(-1.0e6);
    check("the end");
    let f = rig.family();
    assert_eq!((f.first + f.real, f.pad_bot), (lay.rows(), 0.0), "the end: the last row is real and nothing stands under it");
}

/// (2) A ROW THAT STAYS IS NOT REBUILT: three wheel steps of a row each, from a third into the list, move the window
/// by its ends; no row that stayed is written again and each staying tile is the same element (its `SelTile` item).
pub(crate) fn contract_a_row_that_stays(rig: &dyn ListRig) {
    rig.scroll_by(-(rig.lay().content_h() / 3.0));
    let (f0, places0, items0, w0) = (rig.family().first, rig.real_places(), tile_items(rig.app()), rig.writes());
    assert_eq!(places0.len(), items0.len(), "precondition: the walk finds the model's tiles");
    for _ in 0..3 {
        rig.scroll_by(-(SEL_ROW_PITCH + 1.0));
    }
    let (f1, places1, items1) = (rig.family().first, rig.real_places(), tile_items(rig.app()));
    assert!(f1 > f0, "precondition: the window moved ({f0} to {f1})");
    assert_eq!(rig.writes(), w0, "no row that stayed was written again");
    let stayed: Vec<usize> = places1.iter().copied().filter(|p| places0.contains(p)).collect();
    assert!(stayed.len() >= 4, "precondition: tiles stayed: {stayed:?}");
    for p in stayed {
        let (a, b) = (places0.iter().position(|&q| q == p).unwrap(), places1.iter().position(|&q| q == p).unwrap());
        assert!(items0[a] == items1[b], "place {p}: the same element before and after");
    }
}

/// (3) ONLY A CHANGED TILE'S ROW IS WRITTEN AGAIN: a mark on the photo of a tile in the window's middle writes one row
/// again, the window stays, and every tile keeps its element (a row written in place keeps its tiles).
pub(crate) fn contract_only_a_changed_row(rig: &dyn ListRig) {
    let (places0, items0, w0) = (rig.real_places(), tile_items(rig.app()), rig.writes());
    rig.change(places0[places0.len() / 2]);
    assert_eq!(rig.writes(), w0 + 1, "one row was written again");
    assert_eq!(rig.real_places(), places0, "the window stayed");
    let items1 = tile_items(rig.app());
    assert!(items0.len() == items1.len() && items0.iter().zip(&items1).all(|(a, b)| a == b), "every tile kept its element");
}

/// (4) THE LIST SHRINKS UNDER A VIEW AT ITS END: two photos leave it (one row fewer); the view stands inside the
/// shorter list and its rows are the window of that view. (Slint's scroller keeps its place inside an extent that
/// shrinks, so neither source asks for a scroll here: the Library's clamp of its held scroll, `review_frame`, can be
/// dropped and this stays green.)
pub(crate) fn contract_the_list_shrinks_under_the_view(rig: &dyn ListRig) {
    rig.scroll_by(-1.0e6);
    let rows = rig.family().rows;
    rig.shrink();
    let (lay, (vp, vh), f) = (rig.lay(), rig.view(), rig.family());
    assert_eq!(f.rows, rows - 1, "precondition: one row fewer");
    assert!(-vp <= lay.max_scroll(vh) + 0.01 && vp <= 0.0, "the view stands inside the shorter list: {vp} (its end {})", -lay.max_scroll(vh));
    assert_eq!((f.first, f.real), lay.window(-vp, vh), "its rows are the window of the view");
}

/// One of the writer's contracts, run on a source.
pub(crate) type Contract = fn(&dyn ListRig);

/// The four contracts, for a source's row.
pub(crate) const CONTRACTS: [(&str, Contract); 4] = [
    ("the window", contract_the_window),
    ("a row that stays", contract_a_row_that_stays),
    ("only a changed row", contract_only_a_changed_row),
    ("the list shrinks", contract_the_list_shrinks_under_the_view),
];

impl ListRig for PhotoRig {
    fn app(&self) -> &ui::MainWindow {
        &self.app
    }
    fn lay(&self) -> Lay {
        Lay::one_run(self.listed())
    }
    fn view(&self) -> (f32, f32) {
        Source::Folder.view(&self.app)
    }
    fn family(&self) -> Family {
        let a = &self.app;
        Family {
            first: a.get_sel_first_row() as usize, real: self.model.row_count(), pad_top: a.get_sel_pad_top(),
            pad_bot: a.get_sel_pad_bot(), content_h: a.get_sel_content_h(), rows: a.get_sel_row_count() as usize,
        }
    }
    fn real_places(&self) -> Vec<usize> {
        let listed: Vec<usize> = (0..self.shots.len()).filter(|&i| self.ratings.borrow()[i] >= 1).collect();
        self.model.iter()
            .flat_map(|r| std::iter::once(r.a.idx).chain(r.has_b.then_some(r.b.idx)))
            .map(|i| listed.binary_search(&(i as usize)).expect("a listed photo"))
            .collect()
    }
    fn scroll_by(&self, dy: f32) {
        self.wheel(dy);
        self.ticks(2);
    }
    fn writes(&self) -> usize {
        self.memo.borrow().writes()
    }
    fn change(&self, place: usize) {
        let i = (0..self.shots.len()).filter(|&i| self.ratings.borrow()[i] >= 1).nth(place).expect("a listed photo");
        self.ratings.borrow_mut()[i] = 3;
        self.sel_gen.set(self.sel_gen.get() + 1);
        self.ticks(2);
    }
    fn shrink(&self) {
        let gone: Vec<usize> = (0..self.shots.len()).filter(|&i| self.ratings.borrow()[i] >= 1).take(2).collect();
        for i in gone {
            self.ratings.borrow_mut()[i] = 0;
        }
        self.sel_gen.set(self.sel_gen.get() + 1);
        self.ticks(2);
    }
}

/// THE WRITER'S CONTRACT ON THE PHOTO VIEW'S LIST (the one test set, above; the Library's row is
/// `roll_review_tests.rs`, `the_writer_s_contract_holds_for_the_library_s_list`): 240 marked photos (120 rows), each
/// contract on a fresh panel.
///
/// FALSIFIERS (run red first; each reddens this row and the Library's): `Lay::window` answers `(0, self.rows)`
/// (contract 1); `Rows::write` sets the window whole at every write (`let whole = self.sigs.len() !=
/// model.row_count();` to `let whole = true;`: contract 2); `Rows::write` writes every row that stayed (`if *was !=
/// now` to `if true`: contract 3).
#[test]
fn the_writer_s_contract_holds_for_the_photo_view_s_list() {
    for (name, contract) in CONTRACTS {
        let rig = PhotoRig::open(240);
        println!("the photo view's list: {name}");
        contract(&rig);
        rig.app.set_sel_open(false);
    }
}

/// The panel's first picture when it opens (the lag round, item 2): on this file's photo-view rig.
#[path = "review_open_tests.rs"]
mod review_open_tests;

/// The panel's first picture when its key opens it after a rest, drawn by the app's renderer (Codex review 121).
#[path = "review_wake_tests.rs"]
mod review_wake_tests;

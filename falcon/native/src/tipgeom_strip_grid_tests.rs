// The tipgeom rig's rows for one surface. The filmstrip and the grid dock: tiles, scrolling, badges, cloud tiles, tile
// slides, the blue edge, the film divider. A child of `tipgeom_tests.rs`, which holds `boot()`, the fixtures and the
// helpers more than one surface shares. The one import is `use super::*;`: an explicit `use crate::test_rig::...` would
// swap the parent's `click`, `frame` and `wheel` for test_rig's different functions of the same names.
use super::*;

/// `step_folder_grid` and everything it reads, for rows that land a changing list on a real grid.
struct GridRig {
    cache: std::cell::RefCell<crate::tick::FastCache>,
    film: crate::Film,
    thumb_gen: std::cell::Cell<u64>,
    thumb_req: std::sync::mpsc::Sender<crate::support::ThumbReq>,
    _thumb_rx: std::sync::mpsc::Receiver<crate::support::ThumbReq>,
    fast_gen: std::cell::Cell<u64>,
    ratings: std::cell::RefCell<Vec<i32>>,
    marks: std::cell::RefCell<Vec<u8>>,
    sel_gen: std::cell::Cell<u64>,
    select: std::cell::RefCell<crate::support::SelectSet>,
    select_gen: std::cell::Cell<u64>,
    last_grid_key: std::cell::Cell<GridKey>,
    last_grid_view: std::cell::Cell<(bool, u64)>,
    last_grid_c: std::cell::Cell<usize>,
    grid_vp_prog: std::cell::Cell<Option<crate::support::PanelMemo>>,
    grid_model: slint::VecModel<ui::FilmItem>,
    rot: crate::RotState,
}

impl GridRig {
    /// The dock open and laid out, its first tick run.
    fn open(app: &ui::MainWindow, list: &[crate::Shot], c: usize, generation: u64) -> Self {
        use std::cell::{Cell, RefCell};
        let (thumb_req, _thumb_rx) = std::sync::mpsc::channel();
        let rig = Self {
            cache: RefCell::new(crate::tick::FastCache::new()),
            film: crate::Film::new(),
            thumb_gen: Cell::new(0),
            thumb_req,
            _thumb_rx,
            fast_gen: Cell::new(0),
            ratings: RefCell::new(vec![0; 200]),
            marks: RefCell::new(vec![0; 200]),
            sel_gen: Cell::new(0),
            select: RefCell::new(crate::support::SelectSet::default()),
            select_gen: Cell::new(0),
            last_grid_key: Cell::new(crate::background_memory::GRID_KEY_UNBUILT),
            last_grid_view: Cell::new((false, u64::MAX)),
            last_grid_c: Cell::new(usize::MAX),
            grid_vp_prog: Cell::new(None),
            grid_model: slint::VecModel::default(),
            rot: crate::RotState::new(false),
        };
        app.set_grid_open(true);
        hover(app, 600.0, 300.0);
        if app.get_grid_vp_h() <= 0.0 {
            app.set_grid_vp_h(654.0);
        }
        rig.step(app, list, c, generation);
        assert_eq!(app.get_grid_cols(), 3, "the rows below count three columns");
        rig
    }

    fn step(&self, app: &ui::MainWindow, list: &[crate::Shot], c: usize, generation: u64) {
        let plan = crate::support::plan_from_shots(list);
        crate::folder_grid::step_folder_grid(
            app, c, list.len(), generation, list, &plan, &self.cache, &self.film, &self.thumb_gen, &self.thumb_req,
            &self.fast_gen, &self.ratings, &self.marks, &self.sel_gen, &self.select, &self.select_gen, &self.last_grid_key,
            &self.last_grid_view, &self.last_grid_c, &self.grid_vp_prog, &self.grid_model, &self.rot, crate::support::ThumbScope::Nearby,
        );
    }

    /// The tick after a landing, in the tick's order.
    fn landed(&self, app: &ui::MainWindow, kept: Option<&crate::photo_open::KeptScroll>, list: &[crate::Shot], c: usize, generation: u64) {
        self.grid_vp_prog.set(None);
        if let Some(kept) = kept {
            crate::folder_grid::hold_grid_on_landing(app, kept, generation, list.len(), self.film.grid_buttons.get(), &self.last_grid_view, &self.last_grid_c, &self.grid_vp_prog);
        }
        self.step(app, list, c, generation);
    }

    /// Where a named tile is on screen, from the rows the grid really built.
    fn tile_y(&self, app: &ui::MainWindow, name: &str) -> Option<f32> {
        use slint::Model;
        let slot = (0..self.grid_model.row_count()).find(|&i| self.grid_model.row_data(i).is_some_and(|t| t.name == name))?;
        Some(app.get_grid_win_y() + (slot / app.get_grid_cols() as usize) as f32 * crate::tick::GRID_ROW_PITCH + app.get_grid_vp_y())
    }

    /// The same tile's column.
    fn tile_col(&self, app: &ui::MainWindow, name: &str) -> Option<usize> {
        use slint::Model;
        let slot = (0..self.grid_model.row_count()).find(|&i| self.grid_model.row_data(i).is_some_and(|t| t.name == name))?;
        Some(slot % app.get_grid_cols() as usize)
    }
}

/// R3, from the challenge: "scrolled grid, delete five, viewport still shows the same neighbouring tile".
/// On a photo in the first row, scrolled far down, tidying tiles there. Five right-click deletes, then
/// tiles leaving above the view, the first tile in view itself, and the end of the list (clamped). The
/// current photo never moves and the grid never goes back to it.
///
/// FALSIFIER (L28): in `hold_grid_on_landing`, drop `last_grid_view.set((true, gen_now));`: the first
/// delete recentres on HWU_0001. Drop the row shift: HWU_0036 leaves its place when photos above it go.
/// Drop the `grid_vp_prog` write: the app reads its own write as a scroll. Drop the `.clamp`: the end of
/// the list scrolls past its last row.
#[test]
fn scrolled_grid_keeps_the_same_tile_through_five_deletes() {
    use crate::folder_grid::{GRID_PAD, GRID_ROW_PITCH};
    let app = boot();
    let mut list = numbered_photos(120);
    let rig = LandingRig::new(1);
    let grid = GridRig::open(&app, &list, 1, rig.folder_gen.get());
    // Five pixels into row 12, so the first row in view is cut a little, as a real scroll leaves it.
    let scrolled = -(GRID_PAD + 12.0 * GRID_ROW_PITCH + 5.0);
    app.set_grid_vp_y(scrolled);
    grid.step(&app, &list, 1, rig.folder_gen.get());
    let place = grid.tile_y(&app, "HWU_0036").expect("the first tile in view");
    let at_place = |name: &str| grid.tile_y(&app, name).is_some_and(|y| (y - place).abs() < 0.01);
    let land = |list: &[crate::Shot], gone: &[&str]| {
        let new = without(list, gone);
        let start = crate::support::land_by_photo(list, *rig.current.borrow(), &new, &[]);
        let kept = rig.land(&app, list, &new, start, &[]);
        assert!(kept.as_ref().is_some_and(|k| k.same_photo), "{gone:?}: the order held, on the same photo");
        grid.landed(&app, kept.as_ref(), &new, start, rig.folder_gen.get());
        assert_eq!(new[start].name, "HWU_0001", "{gone:?}: still on the person's photo");
        new
    };
    for deleted in ["HWU_0038", "HWU_0043", "HWU_0037", "HWU_0040", "HWU_0041"] {
        list = land(&list, &[deleted]);
        assert_eq!(app.get_grid_vp_y(), scrolled, "{deleted}: the grid stays where it was scrolled");
        assert!(at_place("HWU_0036"), "{deleted}: the same neighbouring tile");
        assert_eq!(grid.grid_vp_prog.get(), None, "{deleted}: nothing written");
        // A tick on its own doesn't take it back either.
        grid.step(&app, &list, 1, rig.folder_gen.get());
        assert_eq!(app.get_grid_vp_y(), scrolled, "{deleted}: a steady tick");
    }
    // Two tiles above the view leave, in one selection: HWU_0036 goes up a row, so the scroll follows it.
    list = land(&list, &["HWU_0010", "HWU_0011"]);
    let moved = scrolled + GRID_ROW_PITCH;
    assert_eq!(app.get_grid_vp_y(), moved, "by the tile, not by the number");
    assert!(at_place("HWU_0036"), "the tile holds its place");
    let memo = grid.grid_vp_prog.get().map(|m| m.target);
    assert_eq!(memo, Some(moved), "the step declares the row-hold write");
    assert!(!crate::support::panel_scroll_stamped(scrolled, moved, memo), "it isn't the person's scroll");
    // The first tile in view is the one that goes: the one after it takes its place, nothing scrolls.
    assert!(grid.tile_col(&app, "HWU_0036") == Some(1), "HWU_0035 is the first tile in view now");
    list = land(&list, &["HWU_0035"]);
    assert_eq!(app.get_grid_vp_y(), moved, "the first tile in view left");
    assert!(at_place("HWU_0036"));
    assert_eq!(grid.tile_col(&app, "HWU_0036"), Some(0));
    // At the end of the list, a row going away clamps the scroll to the new last row.
    let cols = 3;
    let bottom = |len: usize, view_h: f32| (GRID_PAD + len.div_ceil(cols) as f32 * GRID_ROW_PITCH - view_h).max(0.0);
    app.set_grid_vp_y(-bottom(list.len(), app.get_grid_vp_h()));
    grid.step(&app, &list, 1, rig.folder_gen.get());
    while list.len() % cols != 1 {
        let last = list.last().unwrap().name.clone();
        list = land(&list, &[last.as_str()]);
    }
    let last = list.last().unwrap().name.clone();
    list = land(&list, &[last.as_str()]);
    assert_eq!(-app.get_grid_vp_y(), bottom(list.len(), app.get_grid_vp_h()), "clamped to the new last row");
    assert_eq!(grid.grid_vp_prog.get().map(|m| m.target), Some(app.get_grid_vp_y()));
    app.set_grid_open(false);
}

/// The grid's half of R41: "the current tile holds; in the grid it keeps its row and may step sideways".
/// With the person's own photo in view, and photos before it moved out by Move rejected, it stays at the
/// same height through each one, whether they left from above the view or from inside it.
///
/// FALSIFIER (L28): in `hold_grid_on_landing`, always hold the first tile in view: HWU_0030 leaves its
/// row when HWU_0004 leaves. Drop the row shift: it goes up a row when HWU_0003 leaves.
#[test]
fn the_photo_on_screens_tile_keeps_its_row_when_photos_before_it_leave() {
    let app = boot();
    let mut list = numbered_photos(60);
    let rig = LandingRig::new(30);
    let grid = GridRig::open(&app, &list, 30, rig.folder_gen.get());
    let place = grid.tile_y(&app, "HWU_0030").expect("recentred on it when the dock opened");
    assert_eq!(grid.tile_col(&app, "HWU_0030"), Some(0));
    for (moved, column) in [("HWU_0003", 2), ("HWU_0004", 1), ("HWU_0005", 0), ("HWU_0029", 2)] {
        let new = without(&list, &[moved]);
        let start = crate::support::land_by_photo(&list, *rig.current.borrow(), &new, &[]);
        let kept = rig.land(&app, &list, &new, start, &[]);
        grid.landed(&app, kept.as_ref(), &new, start, rig.folder_gen.get());
        assert_eq!(new[start].name, "HWU_0030", "{moved}: on the same photo");
        assert!(grid.tile_y(&app, "HWU_0030").is_some_and(|y| (y - place).abs() < 0.01), "{moved}: its row stays");
        assert_eq!(grid.tile_col(&app, "HWU_0030"), Some(column), "{moved}: it may step sideways");
        list = new;
    }
    app.set_grid_open(false);
}

/// R3: "when the photo changes, the existing recentre only if off-screen branch applies". A Del on the
/// photo on screen, whose next photo takes its number: in view, nothing scrolls, three times. Scrolled away, the grid
/// goes to it, as an arrow does.
///
/// FALSIFIER (L28): in `hold_grid_on_landing`, set `last_grid_c` to the landing whatever the photo: the
/// number didn't change, so the follow doesn't run and the grid stays away from the photo on screen.
#[test]
fn a_landing_on_another_photo_recentres_the_grid_only_if_it_is_off_screen() {
    use crate::folder_grid::{GRID_CELL_H, GRID_PAD, GRID_ROW_PITCH};
    let app = boot();
    let mut list = numbered_photos(60);
    let rig = LandingRig::new(30);
    let grid = GridRig::open(&app, &list, 30, rig.folder_gen.get());
    let opened_at = app.get_grid_vp_y();
    for (deleted, next) in [("HWU_0030", "HWU_0031"), ("HWU_0031", "HWU_0032"), ("HWU_0032", "HWU_0033")] {
        let new = without(&list, &[deleted]);
        let start = crate::support::land_by_photo(&list, *rig.current.borrow(), &new, &[]);
        let kept = rig.land(&app, &list, &new, start, &[]);
        assert!(!kept.as_ref().unwrap().same_photo);
        grid.landed(&app, kept.as_ref(), &new, start, rig.folder_gen.get());
        assert_eq!(new[start].name, next);
        assert_eq!(app.get_grid_vp_y(), opened_at, "{deleted}: {next} is in view, so nothing scrolls");
        list = new;
    }
    // The person scrolled to the top, then Del on the photo on screen, far below.
    app.set_grid_vp_y(0.0);
    grid.step(&app, &list, 30, rig.folder_gen.get());
    let new = without(&list, &["HWU_0033"]);
    let start = crate::support::land_by_photo(&list, *rig.current.borrow(), &new, &[]);
    let kept = rig.land(&app, &list, &new, start, &[]);
    grid.landed(&app, kept.as_ref(), &new, start, rig.folder_gen.get());
    assert_eq!(new[start].name, "HWU_0034");
    let view_h = app.get_grid_vp_h();
    let max_scroll = (GRID_PAD + new.len().div_ceil(3) as f32 * GRID_ROW_PITCH - view_h).max(0.0);
    let centred = (GRID_PAD + 10.0 * GRID_ROW_PITCH - (view_h - GRID_CELL_H) / 2.0).clamp(0.0, max_scroll);
    assert_eq!(app.get_grid_vp_y(), -centred, "off screen, so the follow recentres on it");
    assert_eq!(grid.grid_vp_prog.get().map(|m| m.target), Some(-centred));
    app.set_grid_open(false);
}

/// R3: "a re-sort keeps its recentre", with a free-scrolled grid. A landing after a re-sort in the same
/// tick also takes today's recentre, finding the grid not settled on its generation: rare, and it loses
/// nothing. (Two landings that both keep the order read as one: the row below.)
///
/// FALSIFIER (L28): remove the `is_sorted` line in `RescanCarry::keep_scroll`: the reversed list keeps
/// the scroll. Remove `was_gen != kept.gen_before` from `hold_grid_on_landing`: the second landing holds.
#[test]
fn a_re_sort_keeps_its_recentre() {
    use crate::folder_grid::{GRID_CELL_H, GRID_PAD, GRID_ROW_PITCH};
    let app = boot();
    let list = numbered_photos(60);
    let rig = LandingRig::new(30);
    let grid = GridRig::open(&app, &list, 30, rig.folder_gen.get());
    let view_h = app.get_grid_vp_h();
    let centre_on = |row: usize| -(GRID_PAD + row as f32 * GRID_ROW_PITCH - (view_h - GRID_CELL_H) / 2.0).clamp(0.0, (GRID_PAD + 20.0 * GRID_ROW_PITCH - view_h).max(0.0));
    app.set_grid_vp_y(0.0);
    grid.step(&app, &list, 30, rig.folder_gen.get());
    // Newest first: the photo on screen stays HWU_0030, in another place.
    let reversed: Vec<crate::Shot> = list.iter().rev().cloned().collect();
    let start = reversed.iter().position(|s| s.name == "HWU_0030").unwrap();
    let kept = rig.land(&app, &list, &reversed, start, &[]);
    assert!(kept.is_none(), "the order changed");
    grid.landed(&app, kept.as_ref(), &reversed, start, rig.folder_gen.get());
    assert_eq!(app.get_grid_vp_y(), centre_on(start / 3), "recentred on the photo on screen");
    // A re-sort, and a landing behind it in the one tick: the second finds the grid not settled on its
    // generation, as the first kept no scroll. The person's tile is in view, near the top, so nothing but
    // the recentre would move the grid to the middle.
    app.set_grid_vp_y(-(GRID_PAD + 9.0 * GRID_ROW_PITCH));
    grid.step(&app, &reversed, start, rig.folder_gen.get());
    let forwards: Vec<crate::Shot> = reversed.iter().rev().cloned().collect();
    let on = forwards.iter().position(|s| s.name == "HWU_0030").unwrap();
    let first = rig.land(&app, &reversed, &forwards, on, &[]);
    assert!(first.is_none(), "the order changed");
    let twice = without(&forwards, &["HWU_0001"]);
    let on = twice.iter().position(|s| s.name == "HWU_0030").unwrap();
    let second = rig.land(&app, &forwards, &twice, on, &[]);
    assert!(second.is_some(), "the order held");
    let kept = crate::photo_open::KeptScroll::after(first, second);
    grid.landed(&app, kept.as_ref(), &twice, on, rig.folder_gen.get());
    assert_eq!(app.get_grid_vp_y(), centre_on(on / 3), "today's recentre");
    app.set_grid_open(false);
}

/// A delete's take-out and a job's reread landing in one tick: the grid holds its tile, at the same
/// height, as it would through either alone, also when photos leave above the view and one arrives. The
/// Review panel the same. This used to be left to the recentre, while the two couldn't land together.
///
/// FALSIFIER (L28): in `apply_scan`, set the slot from the second landing alone, or in
/// `KeptScroll::after` keep the second's `gen_before`: the first row recentres. Keep the second's map: the
/// tile that holds is the wrong one. (`two_landings_in_one_tick_read_as_one_for_the_scroll` has the rest.)
#[test]
fn a_take_out_and_a_reread_in_one_tick_keep_the_scroll() {
    use crate::folder_grid::{GRID_PAD, GRID_ROW_PITCH};
    let app = boot();
    let list = numbered_photos(120);
    let rig = LandingRig::new(1);
    let grid = GridRig::open(&app, &list, 1, rig.folder_gen.get());
    let scrolled = -(GRID_PAD + 12.0 * GRID_ROW_PITCH + 5.0);
    app.set_grid_vp_y(scrolled);
    grid.step(&app, &list, 1, rig.folder_gen.get());
    let place = grid.tile_y(&app, "HWU_0036").expect("the first tile in view");
    // Two landings, and the tick after them. `first_gone` is the take-out, `second_gone` the reread's.
    let two = |list: &[crate::Shot], first_gone: &[&str], second_gone: &[&str]| {
        let after_first = without(list, first_gone);
        let start = crate::support::land_by_photo(list, *rig.current.borrow(), &after_first, &[]);
        let first = rig.land(&app, list, &after_first, start, &[]);
        let after_second = without(&after_first, second_gone);
        let start = crate::support::land_by_photo(&after_first, *rig.current.borrow(), &after_second, &[]);
        let second = rig.land(&app, &after_first, &after_second, start, &[]);
        let kept = crate::photo_open::KeptScroll::after(first, second);
        assert!(kept.as_ref().is_some_and(|k| k.same_photo), "{first_gone:?}: the order held, on the same photo");
        grid.landed(&app, kept.as_ref(), &after_second, start, rig.folder_gen.get());
        assert_eq!(after_second[start].name, "HWU_0001", "{first_gone:?}: still on the person's photo");
        after_second
    };
    // A tile in view, then a tile in view: nothing scrolls, and the same tile stays.
    let list = two(&list, &["HWU_0038"], &["HWU_0043"]);
    assert_eq!(app.get_grid_vp_y(), scrolled, "the grid stays where it was scrolled");
    assert!(grid.tile_y(&app, "HWU_0036").is_some_and(|y| (y - place).abs() < 0.01), "the same tile");
    // Six above the view, a row's worth in each landing, so the scroll follows the tile by two rows.
    let list = two(&list, &["HWU_0010", "HWU_0011", "HWU_0012"], &["HWU_0013", "HWU_0014", "HWU_0015"]);
    let moved = scrolled + 2.0 * GRID_ROW_PITCH;
    assert_eq!(app.get_grid_vp_y(), moved, "by the tile, through both maps");
    assert!(grid.tile_y(&app, "HWU_0036").is_some_and(|y| (y - place).abs() < 0.01), "the same tile");
    assert_eq!(grid.grid_vp_prog.get().map(|m| m.target), Some(moved), "and it declares the write");
    // Twice over: the next tick on its own, then another pair.
    grid.step(&app, &list, 1, rig.folder_gen.get());
    let _list = two(&list, &["HWU_0039"], &["HWU_0041"]);
    assert_eq!(app.get_grid_vp_y(), moved);
    assert!(grid.tile_y(&app, "HWU_0036").is_some_and(|y| (y - place).abs() < 0.01), "the same tile");
    app.set_grid_open(false);
}

/// R3: a free-scrolled strip stays put through a landing that keeps the photo on screen and the order,
/// and goes back to following when the photo changes or the order does, as it does today.
///
/// FALSIFIER (L28): in `RescanCarry::keep_scroll`, drop the `.filter(|_| same_photo)`: the new photo's landing
/// leaves the strip scrolled away. Drop `film_follow.set(false)` from `restore_free_scroll`: the strip chases the
/// photo again. Keep it on a re-sort by removing the `is_sorted` line: the last row.
#[test]
fn a_free_scrolled_strip_stays_through_a_landing_that_keeps_the_photo() {
    let app = boot();
    let mut list = numbered_photos(60);
    let rig = LandingRig::new(30);
    let free = |rig: &LandingRig| { rig.view.film_follow.set(false); rig.view.film_pos.set(5.5); rig.view.film_target.set(5.0); };
    free(&rig);
    for deleted in ["HWU_0007", "HWU_0003", "HWU_0006"] {
        let new = without(&list, &[deleted]);
        let start = crate::support::land_by_photo(&list, *rig.current.borrow(), &new, &[]);
        rig.land(&app, &list, &new, start, &[]);
        assert_eq!(new[start].name, "HWU_0030", "{deleted}: on the same photo");
        assert!(!rig.view.film_follow.get(), "{deleted}: the strip doesn't follow");
        assert_eq!((rig.view.film_pos.get(), rig.view.film_target.get()), (5.5, 5.0), "{deleted}: it stays where it was scrolled");
        list = new;
    }
    // Del on the photo on screen: the strip follows the next one, as an arrow does.
    let new = without(&list, &["HWU_0030"]);
    let start = crate::support::land_by_photo(&list, *rig.current.borrow(), &new, &[]);
    rig.land(&app, &list, &new, start, &[]);
    assert_eq!(new[start].name, "HWU_0031");
    assert!(rig.view.film_follow.get());
    assert_eq!(rig.view.film_target.get(), start as f32);
    // A strip that was following stays following, and on the landing.
    let list = new;
    let new = without(&list, &["HWU_0001"]);
    let start = crate::support::land_by_photo(&list, *rig.current.borrow(), &new, &[]);
    rig.land(&app, &list, &new, start, &[]);
    assert!(rig.view.film_follow.get());
    assert_eq!(rig.view.film_pos.get(), start as f32, "the current tile stays centred");
    // A re-sort recentres.
    free(&rig);
    let reversed: Vec<crate::Shot> = new.iter().rev().cloned().collect();
    let start = reversed.iter().position(|s| s.name == "HWU_0031").unwrap();
    rig.land(&app, &new, &reversed, start, &[]);
    assert!(rig.view.film_follow.get(), "a re-sort follows the photo");
    assert_eq!(rig.view.film_pos.get(), start as f32);
}

// ─────────────────────────────────────────────────────────────────────────────
// v0.8.50 (G1): the folder-grid dock — rig geometry. The dock is honest layout
// ([grid dock | stage] in the stage row), so the split, the immersive mount-cull
// and the restore contract are all measurable through stage-w / the mirrors on
// the REAL MainWindow, and the GridThumb tiles' Math.mod/Math.floor positioning
// is probed element-by-element.
// ─────────────────────────────────────────────────────────────────────────────

/// The dock/stage split + the immersive round-trip: opening the grid docks 392px
/// on the left (stage yields exactly that); immersive unmounts the dock (stage
/// back to full) WITHOUT clearing grid-open or the scroll mirror; exit restores
/// the split and the scroll; closing the grid restores the full stage.
#[test]
fn grid_dock_splits_stage_and_restores() {
    let app = boot();
    hover(&app, 600.0, 300.0);
    assert_eq!(app.get_stage_w(), 1200.0, "grid closed: stage = full window width");
    app.set_grid_open(true);
    hover(&app, 600.0, 300.0);
    assert_eq!(app.get_stage_w(), 1200.0 - 392.0, "grid open: stage yields the dock width");
    // arm a scroll position (a real virtual height first, so nothing clamps it away)
    app.set_grid_virtual_h(10000.0);
    app.set_grid_vp_y(-500.0);
    app.set_immersive(true);
    hover(&app, 600.0, 300.0);
    assert_eq!(app.get_stage_w(), 1200.0, "immersive: the dock unmounts, stage full");
    assert!(app.get_grid_open(), "immersive must not clear grid-open");
    app.set_immersive(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(app.get_stage_w(), 1200.0 - 392.0, "immersive exit: the dock restores");
    assert_eq!(app.get_grid_vp_y(), -500.0, "the scroll mirror survives the round-trip");
    app.set_grid_open(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(app.get_stage_w(), 1200.0, "grid closed again: stage full");
}

/// GridThumb tiles land on the filmstrip pitch inside the dock — x = pad + col·128,
/// y = title-bar 44 + win-y + row·88, at the 120×80 filmstrip cell — the .slint
/// Math.mod / Math.floor positioning probed on real instances (7 items = a 3+3+1
/// window, so both a full row and the partial tail are covered).
#[test]
fn grid_thumbs_position_on_the_grid_pitch() {
    let app = boot();
    app.set_grid_open(true);
    app.set_grid_cols(3);
    app.set_grid_win_y(8.0);
    let items: Vec<ui::FilmItem> = (0..7)
        .map(|i| ui::FilmItem {
            badge: slint::format!("JPG"),
            number: slint::format!("{i}"),
            idx: i,
            ..Default::default()
        })
        .collect();
    app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(items)));
    hover(&app, 600.0, 300.0); // force an item-tree/layout pass
    let mut got: Vec<(f32, f32, f32, f32)> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "GridThumb")
            .map(|t| {
                let p = t.absolute_position();
                let s = t.size();
                (p.x, p.y, s.width, s.height)
            })
            .collect();
    assert_eq!(got.len(), 7, "one GridThumb per model item");
    got.sort_by(|a, b| (a.1, a.0).partial_cmp(&(b.1, b.0)).unwrap());
    for (i, (x, y, w, h)) in got.iter().enumerate() {
        let want_x = 8.0 + (i % 3) as f32 * 128.0;
        let want_y = 44.0 + 8.0 + (i / 3) as f32 * 88.0;
        assert!((x - want_x).abs() < 0.5, "tile {i}: x {x} != {want_x} (column pitch broken)");
        assert!((y - want_y).abs() < 0.5, "tile {i}: y {y} != {want_y} (row pitch broken)");
        assert!(
            (w - 120.0).abs() < 0.5 && (h - 80.0).abs() < 0.5,
            "tile {i}: {w}x{h} != the 120x80 filmstrip cell"
        );
    }
    app.set_grid_open(false);
}

/// v0.8.50 (G2): the bottom edge-pill reveal, end-to-end. With the strip hidden the
/// STAGE owns the bottom proximity zone; entering it reveals the pill (motion off ⇒
/// the reveal snaps — the rig runs no animation ticks) and a click on the pill shows
/// the filmstrip again. The FIRST click (pointer previously far away) must fall
/// through — the pill's TouchArea is hit-gated on the reveal, and a press that
/// itself triggers the reveal still lands on the stage (the grab was taken before
/// the pill enabled), so a dormant pill can never swallow a stage click.
#[test]
fn bottom_edge_pill_reveals_and_toggles_filmstrip() {
    let app = boot();
    app.set_motion_ui(false);
    app.set_film_visible(false);
    hover(&app, 600.0, 300.0); // pointer far away — everything dormant
    click(&app, 600.0, 774.0, i_slint_core::items::PointerEventButton::Left);
    assert!(!app.get_film_visible(), "a dormant pill must not receive the click that reveals it");
    hover(&app, 600.0, 795.0); // approach the bottom edge (stage zone, strip hidden)
    click(&app, 600.0, 774.0, i_slint_core::items::PointerEventButton::Left);
    assert!(app.get_film_visible(), "the revealed pill's click shows the filmstrip");
}

/// v0.8.51 (hotfix; coords re-anchored for the v0.8.52 boundary placement): the immersive
/// round-trip must CLEAR the edge-reveal source flags. Repro of the audited defect: rest
/// the pointer in the strip's TOP band (the boundary proximity zone) → enter immersive
/// (the strip mount-culls mid-hover, so its TA can never fire `changed has-hover`) → exit.
/// Without the `changed immersive` resets, film-edge-hot strands true and the
/// hide-filmstrip pill sits permanently revealed + enabled at the strip's top boundary —
/// the click below would then land on the pill and flip film-visible. With the fix the
/// flag clears on the edge, the layer is input-dead, and the press routes to the stage
/// instead (hit-testing walks front-to-back BEFORE the stage TA's filter re-arms the
/// zone, so this click cleanly discriminates the two worlds).
#[test]
fn immersive_roundtrip_clears_stranded_edge_reveal() {
    let app = boot();
    app.set_motion_ui(false); // the reveal snaps (no animation ticks in the rig)
    hover(&app, 600.0, 715.0); // strip TOP band (window 800 → strip y 698..800; band ≤ 698+30)
    app.set_immersive(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers(); // each edge must fire its handler
    app.set_immersive(false);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    click(&app, 600.0, 680.0, i_slint_core::items::PointerEventButton::Left); // the hide pill's boundary anchor
    assert!(
        app.get_film_visible(),
        "immersive round-trip left the hide-filmstrip pill armed (stranded edge-reveal flag)"
    );
}

/// v0.8.52 (owner fix 1) anchored the HIDE pills on their SECTION's boundary. A3d (PLAN-A3 section 10,
/// ruling 1; BB1 B): THE HIDE HANDLES ARE GONE, so the same pointer and clicks now leave the sections
/// shown: with the strip VISIBLE, the stage's bottom band (the strip/stage boundary flank) brings no
/// pill and a click where the hide pill sat does not collapse the strip; with the dock OPEN, the stage
/// flank of the dock boundary brings no pill and a click there does not close the dock.
/// FALSIFIER: give the stage's zones their section-visible half-depth band back (and the overlays their
/// hide mode): the click collapses the strip.
#[test]
fn hide_pills_are_gone_from_the_section_boundaries() {
    let app = boot();
    app.set_motion_ui(false);
    // ── bottom (hide-filmstrip): strip y 698..800 → boundary 698; band 668..698; pill 666..694
    hover(&app, 600.0, 690.0); // the stage flank of the boundary zone
    click(&app, 600.0, 680.0, i_slint_core::items::PointerEventButton::Left);
    assert!(app.get_film_visible(), "A3d: no hide pill comes up at the strip's boundary, so the strip stays");
    hover(&app, 600.0, 300.0);
    assert_eq!(app.get_stage_h(), 800.0 - 44.0 - 102.0, "the stage keeps its height beside the strip");
    // ── left (hide-grid): dock 392 → boundary x 392; band 392..422 (the splitter owns 392..397);
    //    ledge y 44 h 654 → pill y 329..413, x 396..426 → centre (411, 371). The x span was 396..424
    //    until the v0.8.139 hotfix took this pill's cross axis 28 → 30 (it grows RIGHTWARD — its x
    //    is the literal 4px inset, not a width-derived centring), so the click below still lands
    //    inside; 410 is 1px left of the new centre and 14px clear of either edge.
    app.set_grid_open(true);
    hover(&app, 600.0, 300.0); // settle away first
    hover(&app, 410.0, 400.0); // the stage flank of the dock boundary
    click(&app, 410.0, 371.0, i_slint_core::items::PointerEventButton::Left);
    assert!(app.get_grid_open(), "A3d: no hide pill comes up at the dock's boundary, so the dock stays");
    hover(&app, 600.0, 300.0);
    assert!(app.get_stage_w() < 1200.0, "the stage stays beside the dock");
}

/// v0.8.50 (G2): the grid splitter, end-to-end — drag the 5px lane on the stage's
/// left edge and the dock SNAPS to whole columns: left past the 2-column point →
/// exactly 264 (2 cols); far right → capped at ⌊1200/3⌋-fitting 3 columns = 392.
#[test]
fn grid_splitter_drags_snap_to_whole_columns() {
    use i_slint_core::input::MouseEvent;
    use i_slint_core::items::PointerEventButton;
    use i_slint_core::lengths::LogicalPoint;
    let app = boot();
    app.set_grid_open(true);
    hover(&app, 600.0, 300.0);
    assert_eq!(app.get_grid_dock_w(), 392.0, "the persisted default = 3 columns");
    let drag = |from: (f32, f32), to: (f32, f32)| {
        let w = i_slint_core::window::WindowInner::from_pub(app.window());
        w.process_mouse_input(MouseEvent::Pressed {
            position: LogicalPoint::new(from.0, from.1),
            button: PointerEventButton::Left,
            click_count: 1,
            touch_finger_id: 0,
        });
        w.process_mouse_input(MouseEvent::Moved {
            position: LogicalPoint::new(to.0, to.1),
            touch_finger_id: 0,
        });
        w.process_mouse_input(MouseEvent::Released {
            position: LogicalPoint::new(to.0, to.1),
            button: PointerEventButton::Left,
            click_count: 1,
            touch_finger_id: 0,
        });
        i_slint_core::properties::ChangeTracker::run_change_handlers();
    };
    // the splitter lane = stage x 0..5 = window x 392..397 while the dock is 392
    drag((394.0, 400.0), (300.0, 400.0));
    assert_eq!(app.get_grid_dock_w(), 264.0, "drag left snaps to exactly 2 columns");
    assert_eq!(crate::folder_grid::sync_grid_width(&app), 2, "a deliberate two-column choice survives fitting");
    assert_eq!(app.get_grid_preferred_w(), 264.0);
    drag((266.0, 400.0), (900.0, 400.0));
    assert_eq!(app.get_grid_dock_w(), 392.0, "drag right caps at 3 columns (the 1200/3 cap)");
    app.window().set_size(slint::LogicalSize::new(1100.0, 800.0));
    hover(&app, 0.0, 0.0);
    drag((394.0, 400.0), (300.0, 400.0));
    assert_eq!(app.get_grid_dock_w(), 264.0);
    drag((266.0, 400.0), (900.0, 400.0));
    assert_eq!(app.get_grid_dock_w(), 392.0, "drag can select three at 1100px too");
    assert_eq!(crate::folder_grid::sync_grid_width(&app), 3, "the tick and splitter use the same cap");
    assert_eq!(app.get_grid_preferred_w(), 392.0);

    app.set_grid_open(false);
}

// ── v1.0 MERGE [A-4] / owner default L3: THREE ROWS RETIRED WITH THE LEAF THEY PINNED. ────
// `the_battery_leaf_mounts_only_on_mac_and_only_on_battery`,
// `the_battery_leaf_is_inside_the_right_reservation` and (further down)
// `battery_leaf_unmount_clears_its_stranded_tip` measured the branch's BOOT-LATCHED battery-saver
// leaf, its 24 px right-group cell and that cell's `right-reserve` term. The owner ruled ONE leaf
// for the title bar and the trunk's LIVE efficiency posture is the mechanism, so the element, the
// property, the reservation term and the L22 unmount observer are all gone — there is nothing left
// for these rows to falsify. The leaf that survives is measured by
// `the_efficiency_leaf_lives_inside_the_meters_own_62px_footprint` and
// `the_efficiency_leaf_shortens_the_meter_track_and_never_the_cell`, which sweep four widths and
// pin both postures; `mac_band_width_survives_the_meter_move` still pins the 110 px right
// reservation the 24 px term used to grow.


// ─────────────────────────────────────────────────────────────────────────────
// v0.8.62 (owner rulings, 2026-07-18): (1) the grid dock's OPEN transition
// recenters on the CURRENT shot — never a stale scroll ("stale scroll = stale
// context") — while a MANUAL scroll keeps NEVER being recentred away (the
// v0.8.52 rule, pinned); (2) the compare A/B drop zones centre on the VISIBLE
// STAGE, not the window. Test 1 drives the REAL tick step (folder_grid::
// step_folder_grid) over the rig MainWindow — the transition lives in Rust, so
// only the tick can prove it; test 2 measures the mounted DropZone elements.
// ─────────────────────────────────────────────────────────────────────────────

/// v0.8.62 (owner ruling 1): a session re-open of the grid dock recenters the
/// current shot's row mid-viewport — the SAME open-edge recenter v0.8.52's
/// "Scroll to current" pokes (the shared was-open cell re-armed by every closed
/// tick), so every open route (edge pill, SectionChip, path click — all flip the
/// one grid-open bool the step reads) takes it. Sequence proven here: first open
/// recenters; a manual scroll (wheel / mini seek bar write the vp-y mirror
/// directly) survives a steady tick untouched; close → re-open recenters again
/// instead of restoring that stale scroll; the next steady tick holds (no
/// oscillation). Immersive's restore-as-was contract is separate and untouched
/// (grid_dock_splits_stage_and_restores pins it).
#[test]
fn grid_dock_reopen_recenters_on_current_shot() {
    use crate::folder_grid::{step_folder_grid, GRID_CELL_H, GRID_PAD, GRID_ROW_PITCH};
    use crate::tick::FastCache;
    use std::cell::{Cell, RefCell};

    let app = boot();
    // 60 one-file JPEG shots — enough rows (20 at 3 cols) that centring row 10 needs real scroll.
    let shots: Vec<crate::Shot> = (0..60)
        .map(|i| crate::Shot {
            id: i,
            name: format!("HWU_{i:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(format!("C:/rig/HWU_{i:04}.jpg"))),
            kind: crate::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let cache = RefCell::new(FastCache::new());
    let film = crate::Film::new();
    let thumb_gen = Cell::new(0u64);
    let (thumb_req, _thumb_rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>(); // rx held: sends stay Ok
    let ratings = RefCell::new(vec![0i32; 60]);
    let marks = RefCell::new(vec![0u8; 60]);
    let sel_gen = Cell::new(0u64);
    // v0.8.129 (W1-1): the selection + its own generation slot in the dock's rebuild key.
    let select = RefCell::new(crate::support::SelectSet::default());
    let select_gen = Cell::new(0u64);
    let last_grid_key = Cell::new((
        i64::MIN,
        usize::MAX,
        0usize,
        0u64, // v0.8.187 (Y1): the fast tier's ARRIVAL generation, not its length
        u64::MAX,
        u64::MAX,
        u64::MAX,
        u64::MAX,
        (i64::MIN, i64::MIN), // round 2b: the rows on screen under Visible only
    ));
    let last_grid_view: Cell<(bool, u64)> = Cell::new((false, u64::MAX)); // the shared recenter cell, boot state
    let last_grid_c: Cell<usize> = Cell::new(usize::MAX);
    let grid_model = slint::VecModel::<ui::FilmItem>::default();
    let rot = crate::RotState::new(false);
    let plan = crate::support::plan_from_shots(&shots); // v0.8.85: the number-chip plan (unused by geometry)
    // v0.8.178 (W4 tail): where the step declares a scroll it wrote itself (see the rows at the end
    // of this test — the tick's panel-scroll detector must not read a recenter as a user scroll).
    let grid_vp_prog: Cell<Option<crate::support::PanelMemo>> = Cell::new(None);
    let fast_gen = Cell::new(0u64); // v0.8.187 (Y1)
    let step = |c: usize| {
        step_folder_grid(
            &app, c, 60, 1, &shots, &plan, &cache, &film, &thumb_gen, &thumb_req, &fast_gen, &ratings, &marks,
            &sel_gen, &select, &select_gen, &last_grid_key, &last_grid_view, &last_grid_c,
            &grid_vp_prog, &grid_model, &rot, crate::support::ThumbScope::Nearby,
        )
    };

    app.set_grid_open(true);
    hover(&app, 600.0, 300.0); // solve the docked layout (stage 808 → the 392 width snap is a no-op)
    if app.get_grid_vp_h() <= 0.0 {
        // the Flickable's init normally mirrors its height here; arrange the 1200×800 value
        // (800 − 44 bar − 102 strip) if the rig's mount didn't run it.
        app.set_grid_vp_h(654.0);
    }
    let vh = app.get_grid_vp_h();
    // current shot 30 @ 3 cols → row 10; 20 rows → the step's own centring math, clamped
    let virtual_h = GRID_PAD + 20.0 * GRID_ROW_PITCH;
    let want = -(GRID_PAD + 10.0 * GRID_ROW_PITCH - (vh - GRID_CELL_H) / 2.0)
        .clamp(0.0, (virtual_h - vh).max(0.0));
    step(30);
    assert!(
        (app.get_grid_vp_y() - want).abs() < 0.5,
        "the OPEN transition must recenter on the current shot (want {want}, got {})",
        app.get_grid_vp_y()
    );
    // The thumbnail cache's grid anchor is the shot in the middle of the viewport: row 10's
    // middle column here. FALSIFIER: drop the write in `step_folder_grid` and these read None.
    assert_eq!(film.grid_anchor.get(), Some(31));
    // manual scroll to the top → a steady tick must NOT recentre it away (the v0.8.52 rule)
    app.set_grid_vp_y(0.0);
    step(30);
    let top_mid_row = ((vh / 2.0 - GRID_PAD) / GRID_ROW_PITCH).floor() as usize;
    assert_eq!(film.grid_anchor.get(), Some(top_mid_row * 3 + 1), "the anchor follows a manual scroll");
    assert_eq!(
        app.get_grid_vp_y(),
        0.0,
        "a steady tick recentred away a manual scroll (the never-on-manual-scroll rule broke)"
    );
    // Immersive hides the dock: its eviction anchor clears, and the scroll it is restored to is
    // untouched. FALSIFIER: drop the clear in `step_folder_grid`'s immersive branch and the first
    // assertion reads the old anchor.
    app.set_immersive(true);
    hover(&app, 600.0, 300.0);
    step(30);
    assert_eq!(film.grid_anchor.get(), None, "a hidden dock anchors nothing");
    app.set_immersive(false);
    hover(&app, 600.0, 300.0);
    if app.get_grid_vp_h() <= 0.0 {
        app.set_grid_vp_h(vh); // the remounted Flickable's mirror, as arranged above
    }
    step(30);
    assert_eq!(app.get_grid_vp_y(), 0.0, "exit restores the dock where the user left it");
    assert_eq!(film.grid_anchor.get(), Some(top_mid_row * 3 + 1), "and anchors those rows again");
    // close (the closed tick re-arms the shared cell) → re-open = the ruling's moment
    app.set_grid_open(false);
    hover(&app, 600.0, 300.0);
    step(30);
    assert_eq!(film.grid_anchor.get(), None, "a closed dock anchors nothing");
    app.set_grid_open(true);
    hover(&app, 600.0, 300.0);
    step(30);
    assert!(
        (app.get_grid_vp_y() - want).abs() < 0.5,
        "a session RE-open must recenter on the current shot, not restore the stale scroll \
         (want {want}, got {})",
        app.get_grid_vp_y()
    );
    // and the very next steady tick holds it (the recenter is edge-triggered, not a loop)
    step(30);
    assert!(
        (app.get_grid_vp_y() - want).abs() < 0.5,
        "the recenter re-fired on a steady tick (oscillation)"
    );

    // ── v0.8.178 (W4 tail): THE FOLLOW-RECENTER IS NOT A USER PANEL SCROLL ───────────────────────
    // The tick stamps its INPUT clock from a change in this very `grid-vp-y` mirror, because a real
    // panel scroll reaches Rust no other way — and this step writes that mirror itself whenever a
    // browse moves the current shot's row offscreen. So a wheel browse with the dock open read its
    // own recenter as a gesture one tick later and parked its own runway. The step declares what it
    // wrote; `support::panel_scroll_stamped` is the detector's half of the same fact.
    grid_vp_prog.set(None);
    let before = app.get_grid_vp_y();
    step(59); // row 19 — well below the rows visible from row 10's centring, so the follow fires
    let after = app.get_grid_vp_y();
    assert!(
        (after - before).abs() > 0.01,
        "the follow-recenter must actually have moved the mirror for this row to mean anything"
    );
    let prog = grid_vp_prog.get().map(|m| m.target);
    assert_eq!(prog, Some(after), "the step declares the value it wrote");
    assert!(
        !crate::support::panel_scroll_stamped(before, after, prog),
        "THE FIX: a browse's own follow-recenter is not a user panel scroll and must not stamp the \
         input clock"
    );
    // …AND A REAL SCROLL LANDING IN THE SAME TICK STILL STAMPS — which is exactly why the memo is
    // an EXPECTED VALUE and not a one-shot "skip the next comparison" flag: the user's scroll comes
    // to rest somewhere the recenter did not ask for.
    assert!(
        crate::support::panel_scroll_stamped(before, after - 120.0, prog),
        "a real user scroll in the same tick as a recenter must still stamp the input clock"
    );
    // …and a tick that recentred nothing owes nothing: every change in the mirror is the user's.
    grid_vp_prog.set(None);
    step(59);
    assert_eq!(grid_vp_prog.get(), None, "a steady tick declares no write of its own");
    assert!(
        crate::support::panel_scroll_stamped(after, after - 120.0, None),
        "with nothing programmatic owed, a moved mirror is a user scroll"
    );

    app.set_grid_open(false);
}

/// 2026-10-25 (graphics-memory sharing, Codex review R1): immersive mode hides the grid but keeps
/// its open setting, and the grid step returns before its refill, so a released preview's texture
/// stayed alive in the rows that showed it as a stopgap. `folder_grid::grid_refills` is the step's own
/// condition: this drives the REAL `step_folder_grid` through each state and checks the two agree,
/// then walks the release over a hidden grid and the rebuild after immersive mode ends.
///
/// FALSIFIERS: drop the immersive term from `grid_refills` → the agreement and the "lets go"
/// asserts redden; have `release_unrefreshed_models` skip the grid → "lets go" reddens; leave the
/// grid's key as it was → the rebuild assert reddens.
#[test]
fn a_grid_hidden_by_immersive_mode_lets_go_of_released_previews() {
    use crate::background_memory::{test_release_unrefreshed_models as release_unrefreshed_models, GRID_KEY_UNBUILT, SEL_KEY_UNBUILT};
    use crate::folder_grid::{grid_refills, step_folder_grid};
    use crate::tick::{FastCache, FastEntry};
    use slint::Model;
    use std::cell::{Cell, RefCell};

    let app = boot();
    let shots: Vec<crate::Shot> = (0..60)
        .map(|i| crate::Shot {
            id: i,
            name: format!("HWU_{i:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(format!("C:/rig/HWU_{i:04}.jpg"))),
            kind: crate::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    // Previews for every photo and no thumbnails yet: every tile shows its preview as the stopgap.
    let cache = RefCell::new(FastCache::new());
    for id in 0..60 {
        cache.borrow_mut().insert(id, FastEntry {
            rendition: Default::default(),
            img: slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1)),
            w: 1, h: 1, blur: std::sync::Arc::from([0u8; 4]), bw: 1, bh: 1, dim: 1, turns: 0,
        });
    }
    let film = crate::Film::new();
    let thumb_gen = Cell::new(0u64);
    let (thumb_req, _thumb_rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
    let ratings = RefCell::new(vec![0i32; 60]);
    let marks = RefCell::new(vec![0u8; 60]);
    let sel_gen = Cell::new(0u64);
    let select = RefCell::new(crate::support::SelectSet::default());
    let select_gen = Cell::new(0u64);
    let last_grid_key = Cell::new(GRID_KEY_UNBUILT);
    let last_grid_view: Cell<(bool, u64)> = Cell::new((false, u64::MAX));
    let last_grid_c: Cell<usize> = Cell::new(usize::MAX);
    let grid_model = slint::VecModel::<ui::FilmItem>::default();
    let sel_model = slint::VecModel::<ui::SelTileRow>::default();
    let last_sel_key = Cell::new(SEL_KEY_UNBUILT);
    let rot = crate::RotState::new(false);
    let plan = crate::support::plan_from_shots(&shots);
    let grid_vp_prog: Cell<Option<crate::support::PanelMemo>> = Cell::new(None);
    let fast_gen = Cell::new(0u64);
    let step = || {
        step_folder_grid(
            &app, 30, 60, 1, &shots, &plan, &cache, &film, &thumb_gen, &thumb_req, &fast_gen, &ratings, &marks,
            &sel_gen, &select, &select_gen, &last_grid_key, &last_grid_view, &last_grid_c,
            &grid_vp_prog, &grid_model, &rot, crate::support::ThumbScope::Nearby,
        )
    };
    // Did this tick's step reach its refill? (The refill writes a key; boot's never comes back.)
    let refilled = || {
        let kept = last_grid_key.get();
        last_grid_key.set(GRID_KEY_UNBUILT);
        step();
        let ran = last_grid_key.get() != GRID_KEY_UNBUILT;
        if !ran {
            last_grid_key.set(kept);
        }
        ran
    };
    let lay_out = |app: &ui::MainWindow| {
        hover(app, 600.0, 300.0);
        if app.get_grid_vp_h() <= 0.0 {
            app.set_grid_vp_h(654.0); // the Flickable's mirror, as in the recenter rig above
        }
    };

    app.set_grid_open(true);
    lay_out(&app);
    assert!(grid_refills(&app, 60) && refilled(), "an open grid on screen refills");
    let valid = |m: &slint::VecModel<ui::FilmItem>| m.iter().filter(|t| t.valid).count();
    assert!(valid(&grid_model) > 0, "the rows show previews as their stopgap");
    let vh = app.get_grid_vp_h();
    app.set_grid_vp_h(0.0);
    assert!(!grid_refills(&app, 60) && !refilled(), "the mount tick before layout does not refill");
    app.set_grid_vp_h(vh);
    assert!(grid_refills(&app, 60) && refilled());

    // Immersive mode: the open setting stays, the step returns before its refill.
    app.set_immersive(true);
    lay_out(&app);
    assert!(app.get_grid_open());
    assert!(!grid_refills(&app, 60) && !refilled(), "a grid hidden by immersive mode does not refill");
    // A release takes every preview and moves the tile feed's key, as `release_to` does; the hidden
    // grid cannot follow, so its rows still hold the released textures.
    cache.borrow_mut().clear();
    fast_gen.set(fast_gen.get() + 1);
    step();
    assert!(valid(&grid_model) > 0, "the hidden grid's rows still hold released previews");
    release_unrefreshed_models(app.get_sel_open(), &sel_model, &last_sel_key, grid_refills(&app, 60),
        &grid_model, &last_grid_key);
    assert_eq!(grid_model.row_count(), 0, "a grid that cannot refill lets go of its rows");
    assert_eq!(last_grid_key.get(), GRID_KEY_UNBUILT);

    // Leaving immersive mode rebuilds the grid, now without the released previews.
    app.set_immersive(false);
    lay_out(&app);
    assert!(grid_refills(&app, 60));
    step();
    assert!(grid_model.row_count() > 0, "the grid rebuilds when it can refill again");
    assert_eq!(valid(&grid_model), 0, "and none of its tiles holds a released preview");

    // A closed grid does not refill either (checked last: closing re-arms the recenter).
    app.set_grid_open(false);
    lay_out(&app);
    assert!(!grid_refills(&app, 60) && !refilled(), "a closed grid does not refill");
}

/// 2026-10-26 (round 2a re-check R3): **A MODE'S PREVIEW TRIM IS LET GO BY EVERY PANEL, NOT ONLY BY
/// THE CACHE.** The grid, the filmstrip and the Review panel show a cached preview as the stopgap
/// while a thumbnail is out (`folder_grid::lookup_thumb`), and each row holds its own handle to it. This
/// drives the production mode-retention wiring of a tick (`render_upload::step_cache_retention`, the drain's
/// last statement, then `background_memory::release_after_trim`, `window_render.rs`'s next call) over the REAL
/// `step_folder_grid`: (1) an open grid hears the trim through `fast_gen` and rebuilds without the
/// released previews; (2) a closed Review panel and a grid hidden by immersive mode let go of their
/// rows; (3) leaving immersive mode rebuilds without them; (4) a tick that released nothing leaves
/// even a hidden panel alone; (5) second re-check: on a mode-change tick an ARRIVAL does the
/// reduction first (`render_upload::evict_at_arrival`, the arm's production call), retention then reports
/// nothing, and the hidden panels still let go, because the drain's total counts both.
///
/// FALSIFIERS: drop the `fast_gen` bump in `step_cache_retention` and (1) reddens; make
/// `release_after_trim` do nothing and (2) reddens; make `evict_at_arrival` report 0 and (5) reddens.
#[test]
fn a_mode_trim_is_let_go_by_open_feeds_and_hidden_panels() {
    use crate::background_memory::{test_release_after_trim as release_after_trim, GRID_KEY_UNBUILT, SEL_KEY_UNBUILT};
    use crate::folder_grid::{grid_refills, step_folder_grid};
    use crate::render_upload::{evict_at_arrival, step_cache_retention};
    use crate::tick::{DetailCache, FastCache, FastEntry};
    use slint::Model;
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;

    let app = boot();
    let (c, len) = (30usize, 60usize);
    let shots: Vec<crate::Shot> = (0..len)
        .map(|i| crate::Shot {
            id: i,
            name: format!("HWU_{i:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(format!("C:/rig/HWU_{i:04}.jpg"))),
            kind: crate::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    // A warm Performance cache: a preview for every photo and no thumbnails yet, so every tile shows
    // its preview as the stopgap.
    let cache = RefCell::new(FastCache::new());
    let warm = || {
        let mut cache = cache.borrow_mut();
        cache.clear();
        for id in 0..len {
            cache.insert(id, FastEntry {
                rendition: Default::default(),
                img: slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1)),
                w: 1, h: 1, blur: std::sync::Arc::from([0u8; 4]), bw: 1, bh: 1, dim: 1, turns: 0,
            });
        }
    };
    warm();
    let film = crate::Film::new();
    let thumb_gen = Cell::new(0u64);
    let (thumb_req, _thumb_rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
    let ratings = RefCell::new(vec![0i32; len]);
    let marks = RefCell::new(vec![0u8; len]);
    let sel_gen = Cell::new(0u64);
    let select = RefCell::new(crate::support::SelectSet::default());
    let select_gen = Cell::new(0u64);
    let last_grid_key = Cell::new(GRID_KEY_UNBUILT);
    let last_grid_view: Cell<(bool, u64)> = Cell::new((false, u64::MAX));
    let last_grid_c: Cell<usize> = Cell::new(usize::MAX);
    let grid_model = slint::VecModel::<ui::FilmItem>::default();
    let sel_model = slint::VecModel::<ui::SelTileRow>::default();
    let last_sel_key = Cell::new(SEL_KEY_UNBUILT);
    let rot = crate::RotState::new(false);
    let plan = crate::support::plan_from_shots(&shots);
    let grid_vp_prog: Cell<Option<crate::support::PanelMemo>> = Cell::new(None);
    let fast_gen = Cell::new(0u64);
    let step = || {
        step_folder_grid(
            &app, c, len, 1, &shots, &plan, &cache, &film, &thumb_gen, &thumb_req, &fast_gen, &ratings, &marks,
            &sel_gen, &select, &select_gen, &last_grid_key, &last_grid_view, &last_grid_c,
            &grid_vp_prog, &grid_model, &rot, crate::support::ThumbScope::Nearby,
        )
    };
    let lay_out = || {
        hover(&app, 600.0, 300.0);
        app.set_grid_vp_h(3000.0); // tall enough that the grid's rows cover the whole folder
    };
    // Power saver after Performance: 35 kept, the window around the photo on screen.
    let ps = crate::support::mode_limits(crate::support::MODE_POWER_SAVER, crate::support::CustomLimits::BALANCED_COPY, None, 18, 30.0, None, None, None);
    let win = crate::support::mode_window((95, 47), 0.75, ps);
    let keep = ps.keep_count().expect("Eco keeps a count");
    let detail = RefCell::new(DetailCache::new());
    let order = RefCell::new(crate::identity::ShotQueue::new());
    let (no_cmp, half_a, half_b, hover_pin) = (Cell::new(false), Cell::new(c), Cell::new(c), Cell::new(None));
    // One tick of the production mode-retention wiring: the drain's last statement, then main.rs's.
    let mode_tick = || {
        let n = step_cache_retention(
            c, len, &no_cmp, &half_a, &half_b, &hover_pin, -1, &cache, &Cell::new(win), &Cell::new(u64::MAX),
            keep, &fast_gen, &detail, &order, 6, u64::MAX, None,
        );
        release_after_trim(n, app.get_sel_open(), &sel_model, &last_sel_key, grid_refills(&app, len),
            &grid_model, &last_grid_key);
        n
    };
    let shown = |m: &slint::VecModel<ui::FilmItem>| -> HashSet<usize> {
        m.iter().filter(|t| t.valid).map(|t| t.idx as usize).collect()
    };
    let gone = || -> HashSet<usize> { (0..len).filter(|i| !cache.borrow().contains_key(i)).collect() };

    // ── (1) An OPEN grid hears the trim and rebuilds without the released previews.
    app.set_grid_open(true);
    lay_out();
    assert!(grid_refills(&app, len));
    step();
    let before = shown(&grid_model);
    assert!(!before.is_empty(), "the rows show previews as their stopgap");
    let gen0 = fast_gen.get();
    let released: usize = (0..16).map(|_| mode_tick()).sum();
    assert_eq!((released, cache.borrow().len()), (len - keep, keep), "the cache is Eco's count");
    assert_ne!(fast_gen.get(), gen0, "the trim notifies the tile feeds");
    let gone1 = gone();
    assert!(!before.is_disjoint(&gone1), "the grid was showing released previews: {before:?} / {gone1:?}");
    assert!(grid_model.row_count() > 0, "an open grid is refreshing, so it rebuilds its own rows");
    step();
    let after = shown(&grid_model);
    assert!(!after.is_empty() && after.is_disjoint(&gone1), "the open grid rebuilt without them: {after:?}");

    // ── (2) A CLOSED Review panel and a grid HIDDEN by immersive mode let go of their rows.
    warm();
    fast_gen.set(fast_gen.get() + 1); // the re-warm is a run of arrivals, each of which moves it
    step();
    let tiles: Vec<ui::FilmItem> = grid_model.iter().filter(|t| t.valid).collect();
    assert!(tiles.len() > keep, "the stopgaps are back for the whole folder");
    // The Review panel showed the same stopgaps while it was open; then it was closed.
    let rows: Vec<ui::SelTileRow> = tiles
        .chunks(2)
        .map(|p| ui::SelTileRow { a: p[0].clone(), b: p.get(1).cloned().unwrap_or_default(), has_b: p.len() == 2 })
        .collect();
    sel_model.set_vec(rows);
    last_sel_key.set((1, 2, 3, 4, 5, 6));
    assert!(!app.get_sel_open());
    app.set_immersive(true);
    lay_out();
    assert!(app.get_grid_open() && !grid_refills(&app, len), "immersive mode hides the grid");
    // (4) first: a tick that released nothing leaves even a hidden panel alone.
    release_after_trim(0, app.get_sel_open(), &sel_model, &last_sel_key, grid_refills(&app, len), &grid_model,
        &last_grid_key);
    assert!(grid_model.row_count() > 0 && sel_model.row_count() > 0, "only a trim lets go");
    let released: usize = (0..16).map(|_| mode_tick()).sum();
    assert_eq!(released, len - keep);
    assert_eq!(grid_model.row_count(), 0, "the hidden grid lets go of its rows");
    assert_eq!(last_grid_key.get(), GRID_KEY_UNBUILT);
    assert_eq!(sel_model.row_count(), 0, "the closed Review panel lets go of its rows");
    assert_eq!(last_sel_key.get(), SEL_KEY_UNBUILT);

    // ── (3) Leaving immersive mode rebuilds the grid, without the released previews.
    let gone2 = gone();
    app.set_immersive(false);
    lay_out();
    assert!(grid_refills(&app, len));
    step();
    let rebuilt = shown(&grid_model);
    assert!(!rebuilt.is_empty() && rebuilt.is_disjoint(&gone2), "rebuilt without them: {rebuilt:?}");

    // ── (5) The mode changes on a tick an ARRIVAL lands: the arrival does the reduction, retention
    //        then finds the cache already small and reports nothing, and the hidden panels must still
    //        let go. Performance → Balanced, 59 previews warm and the 60th arriving.
    warm();
    cache.borrow_mut().remove(&59);
    fast_gen.set(fast_gen.get() + 1);
    step(); // the grid, open and on screen, shows the stopgaps again
    let tiles: Vec<ui::FilmItem> = grid_model.iter().filter(|t| t.valid).collect();
    let rows: Vec<ui::SelTileRow> = tiles
        .chunks(2)
        .map(|p| ui::SelTileRow { a: p[0].clone(), b: p.get(1).cloned().unwrap_or_default(), has_b: p.len() == 2 })
        .collect();
    sel_model.set_vec(rows);
    last_sel_key.set((1, 2, 3, 4, 5, 6));
    app.set_immersive(true);
    lay_out();
    assert!(!grid_refills(&app, len) && grid_model.row_count() > 0 && sel_model.row_count() > 0);
    let bal = crate::support::mode_limits(crate::support::MODE_BALANCED, crate::support::CustomLimits::BALANCED_COPY, None, 18, 30.0, None, None, None);
    let bwin = crate::support::mode_window((95, 47), 0.75, bal);
    let bkeep = bal.keep_count().expect("Balanced keeps a count");
    let protect = |i: usize| i == c;
    // The arrival arm: insert, then its eviction (the production call), counted because the limit is
    // the mode's.
    let at_arrival = {
        let mut cache = cache.borrow_mut();
        cache.insert(59, FastEntry {
            rendition: Default::default(),
            img: slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1)),
            w: 1, h: 1, blur: std::sync::Arc::from([0u8; 4]), bw: 1, bh: 1, dim: 1, turns: 0,
        });
        evict_at_arrival(&mut cache, c, bwin, u64::MAX, bkeep, &protect, true)
    };
    assert_eq!((at_arrival, cache.borrow().len()), (len - bkeep, bkeep), "the arrival did the whole reduction");
    // …then the drain's last statement, which finds nothing left to do.
    let trimmed = step_cache_retention(
        c, len, &no_cmp, &half_a, &half_b, &hover_pin, -1, &cache, &Cell::new(bwin), &Cell::new(u64::MAX),
        bkeep, &fast_gen, &detail, &order, 6, u64::MAX, None,
    );
    assert_eq!(trimmed, 0, "retention alone would report nothing");
    // The drain returns both (`mode_released + trimmed`); main.rs hands that on.
    release_after_trim(at_arrival + trimmed, app.get_sel_open(), &sel_model, &last_sel_key, grid_refills(&app, len),
        &grid_model, &last_grid_key);
    assert_eq!(grid_model.row_count(), 0, "the hidden grid lets go of what the arrival released");
    assert_eq!(sel_model.row_count(), 0, "…and so does the closed Review panel");
    assert_eq!((last_grid_key.get(), last_sel_key.get()), (GRID_KEY_UNBUILT, SEL_KEY_UNBUILT));
    // Performance releases the same previews at an arrival and reports none, as before round 2a.
    {
        let mut cache = cache.borrow_mut();
        cache.insert(0, FastEntry {
            rendition: Default::default(),
            img: slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1)),
            w: 1, h: 1, blur: std::sync::Arc::from([0u8; 4]), bw: 1, bh: 1, dim: 1, turns: 0,
        });
        assert_eq!(evict_at_arrival(&mut cache, c, bwin, u64::MAX, bkeep, &protect, false), 0);
        assert_eq!(cache.len(), bkeep, "…though it still evicted to the limit");
    }
    app.set_immersive(false);
    app.set_grid_open(false);
}

/// Round 2c review P1: **ON THE MAC, A PRESSURE SHED IS LET GO BY THE HIDDEN PANELS TOO.** With Falcon in
/// front and memory low, the Mac's hold sheds every preview outside the requested photos
/// (`memory_pressure::shed`). A closed Review panel or a grid hidden by immersive mode can't rebuild,
/// and its rows still hold the stand-ins `folder_grid::lookup_thumb` gave them, so the shed's count goes to
/// the panel step a mode's trim uses (`background_memory::release_after_trim`). This drives the Mac
/// tick's wiring (the shed, then that call) over the REAL `step_folder_grid`: (1) the hidden grid and
/// the closed Review panel let go, and the caches keep exactly the requested photos; (2) a held tick
/// that shed nothing leaves them alone; (3) panels that are refreshing keep their rows, and the open
/// grid rebuilds showing only the requested photos.
///
/// FALSIFIERS: make `shed` return 0 and (1) reddens; ungate `release_after_trim` and (2) reddens;
/// empty the Review panel while it refreshes and (3) reddens.
#[test]
fn a_pressure_shed_is_let_go_by_hidden_panels_and_keeps_the_requested_photos() {
    use crate::background_memory::{test_release_after_trim as release_after_trim, GRID_KEY_UNBUILT, SEL_KEY_UNBUILT};
    use crate::folder_grid::{grid_refills, step_folder_grid};
    use crate::tick::FastEntry;
    use slint::Model;
    use std::cell::{Cell, RefCell};
    use std::collections::{HashSet, VecDeque};

    let app = boot();
    let (c, len) = (30usize, 60usize);
    let shots: Vec<crate::Shot> = (0..len)
        .map(|i| crate::Shot {
            id: i,
            name: format!("HWU_{i:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(format!("C:/rig/HWU_{i:04}.jpg"))),
            kind: crate::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    // A warm cache: a preview for every photo and no thumbnails yet, so every tile shows its preview
    // as the stopgap; a few full-resolution frames too.
    let fast = crate::FastTier::new();
    let detail = crate::DetailTier::new();
    let px = || slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1));
    let warm = || {
        let mut cache = fast.cache.borrow_mut();
        cache.clear();
        for id in 0..len {
            cache.insert(id, FastEntry {
                rendition: Default::default(),
                img: px(), w: 1, h: 1, blur: std::sync::Arc::from([0u8; 4]), bw: 1, bh: 1, dim: 1, turns: 0,
            });
        }
        let (mut full, mut order) = (detail.cache.borrow_mut(), detail.order.borrow_mut());
        full.clear();
        order.clear();
        for id in [12usize, 20, 30, 40] {
            full.insert(id, (px(), 1, 1));
            order.push_back(id);
        }
    };
    warm();
    let film = crate::Film::new();
    let thumb_gen = Cell::new(0u64);
    let (thumb_req, _thumb_rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
    let ratings = RefCell::new(vec![0i32; len]);
    let marks = RefCell::new(vec![0u8; len]);
    let sel_gen = Cell::new(0u64);
    let select = RefCell::new(crate::support::SelectSet::default());
    let select_gen = Cell::new(0u64);
    let last_grid_key = Cell::new(GRID_KEY_UNBUILT);
    let last_grid_view: Cell<(bool, u64)> = Cell::new((false, u64::MAX));
    let last_grid_c: Cell<usize> = Cell::new(usize::MAX);
    let grid_model = slint::VecModel::<ui::FilmItem>::default();
    let sel_model = slint::VecModel::<ui::SelTileRow>::default();
    let last_sel_key = Cell::new(SEL_KEY_UNBUILT);
    let rot = crate::RotState::new(false);
    let plan = crate::support::plan_from_shots(&shots);
    let grid_vp_prog: Cell<Option<crate::support::PanelMemo>> = Cell::new(None);
    let fast_gen = Cell::new(0u64);
    let step = || {
        step_folder_grid(
            &app, c, len, 1, &shots, &plan, &fast.cache, &film, &thumb_gen, &thumb_req, &fast_gen, &ratings,
            &marks, &sel_gen, &select, &select_gen, &last_grid_key, &last_grid_view, &last_grid_c,
            &grid_vp_prog, &grid_model, &rot, crate::support::ThumbScope::Nearby,
        )
    };
    let lay_out = || {
        hover(&app, 600.0, 300.0);
        app.set_grid_vp_h(3000.0); // tall enough that the grid's rows cover the whole folder
    };
    // The requested photos: the one on screen (30), the hovered Review tile (12), the awaited frame (31).
    let explicit = crate::support::ExplicitSet::new(c, false, c, c, len, Some(12), 31);
    let requested: HashSet<usize> = [12usize, 30, 31].into_iter().collect();
    // One held tick of the Mac wiring: the shed, then main.rs's next call.
    let pressure_tick = || {
        let n = crate::memory_pressure::shed(&explicit, &fast, &detail, &fast_gen, &RefCell::new(VecDeque::new()),
            &RefCell::new(None), &RefCell::new(HashSet::new()), &RefCell::new(Vec::new()));
        release_after_trim(n, app.get_sel_open(), &sel_model, &last_sel_key, grid_refills(&app, len),
            &grid_model, &last_grid_key);
        n
    };
    let shown = |m: &slint::VecModel<ui::FilmItem>| -> HashSet<usize> {
        m.iter().filter(|t| t.valid).map(|t| t.idx as usize).collect()
    };
    let review_rows = |tiles: &[ui::FilmItem]| -> Vec<ui::SelTileRow> {
        tiles
            .chunks(2)
            .map(|p| ui::SelTileRow { a: p[0].clone(), b: p.get(1).cloned().unwrap_or_default(), has_b: p.len() == 2 })
            .collect()
    };
    let sel_built = (1, 2, 3, 4, 5, 6);

    // ── (1) A CLOSED Review panel and a grid HIDDEN by immersive mode let go of their rows.
    app.set_grid_open(true);
    lay_out();
    step();
    let tiles: Vec<ui::FilmItem> = grid_model.iter().filter(|t| t.valid).collect();
    assert!(tiles.len() > requested.len(), "the rows show previews as their stopgap");
    sel_model.set_vec(review_rows(&tiles)); // shown while it was open; then it was closed
    last_sel_key.set(sel_built);
    assert!(!app.get_sel_open());
    app.set_immersive(true);
    lay_out();
    assert!(app.get_grid_open() && !grid_refills(&app, len), "immersive mode hides the grid");
    let gen0 = fast_gen.get();
    assert_eq!(pressure_tick(), len - requested.len(), "the shed reports the previews it removed");
    let kept: HashSet<usize> = fast.cache.borrow().keys().collect();
    assert_eq!(kept, requested, "the preview cache keeps exactly the requested photos");
    assert!(detail.cache.borrow().keys().all(|id| requested.contains(&id)), "…and so does the full-resolution cache");
    assert_ne!(fast_gen.get(), gen0, "the refreshing feeds hear the shed");
    assert_eq!(grid_model.row_count(), 0, "the hidden grid lets go of its rows");
    assert_eq!(last_grid_key.get(), GRID_KEY_UNBUILT);
    assert_eq!(sel_model.row_count(), 0, "the closed Review panel lets go of its rows");
    assert_eq!(last_sel_key.get(), SEL_KEY_UNBUILT);

    // ── (2) A held tick that shed nothing leaves even a hidden panel alone.
    grid_model.set_vec(tiles.clone());
    sel_model.set_vec(review_rows(&tiles));
    last_sel_key.set(sel_built);
    assert_eq!(pressure_tick(), 0, "nothing left to shed");
    assert!(grid_model.row_count() > 0 && sel_model.row_count() > 0, "only a shed that removed previews lets go");

    // ── (3) Panels that are refreshing keep their rows; the open grid rebuilds with only the
    //        requested photos.
    warm();
    fast_gen.set(fast_gen.get() + 1); // the re-warm is a run of arrivals, each of which moves it
    app.set_immersive(false);
    lay_out();
    assert!(grid_refills(&app, len));
    step();
    assert!(shown(&grid_model).len() > requested.len(), "the stopgaps are back for the whole folder");
    app.set_sel_open(true);
    sel_model.set_vec(review_rows(&tiles));
    last_sel_key.set(sel_built);
    assert!(pressure_tick() > 0);
    assert!(grid_model.row_count() > 0, "an open grid is refreshing, so it rebuilds its own rows");
    assert!(sel_model.row_count() > 0 && last_sel_key.get() == sel_built, "an open Review panel keeps its rows");
    step();
    assert_eq!(shown(&grid_model), requested, "the open grid rebuilt showing only the requested photos");
    app.set_sel_open(false);
    app.set_grid_open(false);
}

/// v0.8.135 (W7) — **A HIDDEN GRID BADGE IS NOT A LIVE BUTTON.**
///
/// The dock's two corner toggles were mounted on the UNION of both marks plus hover, against their
/// own comment: flag a photograph and its REJECT badge appeared beside it at rest. Fixing the
/// condition per badge is half the change; the other half is that the reveal moved from `visible:`
/// to an opacity fade, and an invisible TouchArea is still a live one. A bare opacity swap would
/// leave two 18px buttons in every unhovered tile's top corner eating the first click, eating the
/// press that starts a drag-to-compare, and latching the tile hot. `enabled` passes input THROUGH
/// (the filmstrip's `hit` idiom), which is what gives back exactly what `visible: false` provided.
///
/// FALSIFIER (L28): drop `enabled:` from `fta` and row 1 reddens (the corner steals the jump); put
/// the union expression back on either badge and the per-badge row reddens.
#[test]
fn a_hidden_grid_badge_passes_its_corner_click_through_to_the_tile() {
    use i_slint_core::items::PointerEventButton;
    use std::cell::Cell;
    use std::rc::Rc;
    let app = boot();
    app.set_grid_open(true);
    app.set_grid_cols(3);
    app.set_grid_win_y(8.0);
    let items: Vec<ui::FilmItem> = (0..3)
        .map(|i| ui::FilmItem {
            badge: slint::format!("JPG"),
            number: slint::format!("{i}"),
            idx: i,
            flag: i == 0, // tile 0 is FLAGGED: its flag badge shows at rest, its reject badge must not
            ..Default::default()
        })
        .collect();
    app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(items)));
    hover(&app, 600.0, 300.0); // pointer far from the dock — no tile is hot
    let jumps = Rc::new(Cell::new(0i32));
    let flags = Rc::new(Cell::new(0i32));
    let rejects = Rc::new(Cell::new(0i32));
    {
        let j = jumps.clone();
        app.on_grid_photo_clicked(move |_| j.set(j.get() + 1));
    }
    {
        let f = flags.clone();
        app.on_sel_toggle_flag(move |_, _| f.set(f.get() + 1));
    }
    {
        let r = rejects.clone();
        app.on_sel_toggle_reject(move |_, _| r.set(r.get() + 1));
    }
    // Tile 1 is UNMARKED, so both its badges are hidden while the pointer is elsewhere.
    let rta: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "GridThumb::rta")
        .filter(|e| e.size().width > 1.0)
        .collect();
    assert!(rta.len() >= 2, "the dock mounts its tiles' reject toggles");
    let target = &rta[1];
    let (tp, ts) = (target.absolute_position(), target.size());
    let (cx, cy) = (tp.x + ts.width / 2.0, tp.y + ts.height / 2.0);
    // (1) HIDDEN → the corner belongs to the tile, exactly as it did under `visible: false`.
    click(&app, cx, cy, PointerEventButton::Left);
    assert_eq!(rejects.get(), 0, "an invisible badge must not answer a click");
    assert_eq!(jumps.get(), 1, "…the click reached the tile underneath it");
    // (2) HOVERED → the badge is shown, enabled, and takes the click.
    hover(&app, cx, cy);
    hover(&app, cx, cy); // the first move lights `hot` via jta; the second lets `rta` claim the hover
    click(&app, cx, cy, PointerEventButton::Left);
    assert_eq!(rejects.get(), 1, "a shown badge toggles");
    assert_eq!(jumps.get(), 1, "…and does not also jump");
    assert_eq!(flags.get(), 0, "the flag badge beside it was never involved");
    app.set_grid_open(false);
}

/// v0.8.137 (W1, OWNER'S FOURTH FEEL-TEST) — **THE TOP-RIGHT CORNER IS NEVER EMPTY.**
///
/// His screenshot, two tiles side by side: 7782 (flagged, unhovered) drew its flag badge one slot IN
/// from the corner with the corner itself blank; 7783 (rejected) looked right, because reject
/// already owned the corner. v0.8.135 gave each badge its own visibility condition and stopped
/// there — the flag badge's `x` was still hard-pinned at `width - 18*2 - 4 - 4`, a position that
/// only means anything while the reject badge is standing beside it.
///
/// The fix is one idea applied twice: SLOTS ARE ASSIGNED BY WHAT IS VISIBLE. The rightmost visible
/// badge takes the corner, and the digit chip offsets by the COUNT of visible badges rather than by
/// a three-arm ladder that assumed flag-implies-two. This row walks all four visibility states and
/// pins the arithmetic in each, because the defect was invisible in three of them.
///
/// FALSIFIER (L28), measured:
///  - Restore the flag badge's unconditional `x: parent.width - 18px*2 - 4px - 4px` and the
///    flag-only state's corner assert reddens by exactly one slot pitch (22px) — the owner's bug,
///    reproduced as a number.
///  - Restore the digit's `flag-vis ? two-slots : (reject-vis ? one-slot : none)` ladder and the
///    FLAG-ONLY digit assert reddens by 22px: the digit would reserve room for a badge pair while
///    one badge is showing, leaving the gap this row exists to forbid.
///  - Change `slot-pitch` on either reader alone and the mid-row-gap assert reddens.
#[test]
fn a_lone_grid_badge_takes_the_corner_and_the_digit_counts_what_is_showing() {
    let app = boot();
    app.set_grid_open(true);
    app.set_grid_cols(3);
    app.set_grid_win_y(8.0);
    // ONE tile, driven through the four states in turn. The dock windows its columns, so a
    // four-tiles-side-by-side fixture silently drops the fourth and would assert three states while
    // claiming four — the state is put on the model instead, where nothing can window it away.
    let state = |flag: bool, reject: bool| ui::FilmItem {
        badge: slint::format!("JPG"),
        number: slint::format!("0"),
        idx: 0,
        flag,
        reject,
        rating: 3, // a digit chip in every state, so its x is readable in all four
        ..Default::default()
    };
    // Read through the badges' TouchAreas (`fta` / `rta` fill their badge exactly), the v0.8.135
    // row's own idiom. UNHOVERED throughout, so `hot` is false and each badge shows for its own mark.
    let one = |id: &str| -> (f32, f32) {
        let e = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id)
            .find(|e| e.size().width > 1.0)
            .unwrap_or_else(|| panic!("{id} is mounted"));
        (e.absolute_position().x, e.size().width)
    };
    let put = |flag: bool, reject: bool| {
        app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(vec![state(flag, reject)])));
        hover(&app, 600.0, 500.0); // far from the dock — nothing is hot
    };

    // THE PITCH and THE CORNER, read from the shipped geometry rather than typed. The both-marks
    // state is the one where the two badges are simultaneously placed, so the distance between them
    // IS the pitch every assert below is expressed in.
    put(true, true);
    let (flag_both, _) = one("GridThumb::fta");
    let (corner, badge_w) = one("GridThumb::rta");
    let pitch = corner - flag_both;
    assert!((pitch - 22.0).abs() < 0.51, "the slot pitch is the 18px badge + its 4px gap (got {pitch})");

    // Reject NEVER moves: it owns the corner in every state it appears in, which is why the owner
    // saw nothing wrong with tile 7783. That is the invariant the flag badge now matches.
    put(false, true);
    assert!(
        (one("GridThumb::rta").0 - corner).abs() < 0.51,
        "the reject badge moved between states ({} vs {corner})",
        one("GridThumb::rta").0
    );

    // ── THE BUG, AS A NUMBER. Flag alone => the CORNER, not the left slot. ─────────────────────
    put(true, false);
    let flag_alone = one("GridThumb::fta").0;
    assert!(
        (flag_alone - corner).abs() < 0.51,
        "a lone flag badge must take the corner slot ({corner}) — it is at {flag_alone}, i.e. {} px \
         in, which is exactly the empty corner the owner photographed",
        corner - flag_alone
    );
    // …and with reject beside it, flag steps left by one pitch (the pair's old, correct look).
    assert!(
        (flag_both - (corner - pitch)).abs() < 0.51,
        "with both badges showing, flag sits one slot left of the corner (want {}, got {flag_both})",
        corner - pitch
    );

    // ── THE DIGIT COUNTS WHAT IS SHOWING, in all four states, with NO mid-row gap. ─────────────
    // Expressed against the tile's own right inset — which is the corner badge's right edge,
    // `corner + badge_w` — stepped left by one pitch per VISIBLE badge. That is the property the eye
    // reads: a ladder that over-reserves still passes a plain width check and fails this one.
    let inset_right = corner + badge_w;
    for (flag, reject, want_n) in [(false, false, 0.0f32), (true, false, 1.0), (false, true, 1.0), (true, true, 2.0)] {
        put(flag, reject);
        let (cx, cw) = one("GridThumb::ratechip");
        let want_right = inset_right - want_n * pitch;
        assert!(
            (cx + cw - want_right).abs() < 0.51,
            "flag={flag} reject={reject}: {want_n} badge(s) showing, so the digit's right edge must \
             be {want_right} (got {}) — a gap or an overlap here is the three-arm ladder's \
             flag-implies-two assumption failing",
            cx + cw
        );
    }
    app.set_grid_open(false);
}

/// v1.0.0-rc (item 37, R5) — **THE DOCK GRID'S BAR SEEKS EXACTLY AS ITS INLINE COPY DID.**
///
/// The migration's whole risk is that forty lines of arithmetic changed meaning on the way into a
/// component. So this row drives a real left press into the migrated band at a DELIBERATELY
/// ASYMMETRIC point — a quarter down, where the thumb's own height is a term and no symmetry can
/// hide a sign or an offset error — and compares `grid-vp-y` against the retired inline block's
/// formula, `−clamp((mouse-y − padt − thumbh/2) / (trackh − thumbh), 0, 1) × (virtual − viewport)`,
/// evaluated here in Rust from the band's MEASURED rect and the dock's own two mirrors.
///
/// The rest of the dock's behaviour is pinned where it always was: `grid_dock_splits_stage_and_restores`,
/// `grid_thumbs_position_on_the_grid_pitch` and `grid_dock_reopen_recenters_on_current_shot` are
/// unchanged by this round and stay green.
///
/// TWO CONTENT RATIOS, because one of them would leave a term of the formula unreached. At 3
/// viewports of content the proportional thumb is 212.66667 px and the `max(28px, …)` floor is
/// inert; at 40 viewports it is 15.95 px and the FLOOR is what the arithmetic uses (both figures are
/// the ones this row's own failure message prints). A row that measured only the
/// first would go green with the floor deleted, which is the 09-07 ledger's "falsifier sentence
/// that names a mutation the row does not reach".
///
/// FALSIFIER (L28), IN the harness and RUN: change the component's `padt` from 8 px to 12 px and
/// this row reddens (the same mutation reddens the Review panel's ASYMMETRIC leg (2b) — one edit to
/// one component moving two hosts is the whole point of the migration; it leaves that panel's
/// MIDDLE leg green, for the algebraic reason written in that row's doc); drop the `max(28px, …)`
/// floor from `thumbh` and the 40-viewport leg reddens while the 3-viewport leg stays green.
#[test]
fn the_dock_grids_migrated_bar_seeks_exactly_as_its_inline_copy_did() {
    let app = boot();
    app.set_grid_open(true);
    hover(&app, 600.0, 300.0);
    let vp = app.get_grid_vp_h();
    assert!(vp > 100.0, "premise: the dock Flickable mirrored its own height (got {vp})");

    let mut floor_reached = false;
    for ratio in [3.0f32, 40.0] {
        let virt = ratio * vp;
        app.set_grid_virtual_h(virt);
        app.set_grid_vp_y(0.0);
        hover(&app, 600.0, 300.0);

        let bars: Vec<_> =
            i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "MiniVBar")
                .collect();
        assert_eq!(bars.len(), 1, "the dock grid's bar is mounted, and the Review panel is closed");
        let (bp, bs) = (bars[0].absolute_position(), bars[0].size());
        assert!((bs.width - 8.0).abs() < 1e-3, "the dock band is 8 px wide, got {}", bs.width);
        assert!(
            (bp.x - (392.0 - 8.0)).abs() < 0.5,
            "the band sits in the dock's own 8 px right pad (dock 392 wide), got x {}",
            bp.x
        );

        // The retired inline block's arithmetic, by hand, for these inputs.
        let padt = 8.0f32;
        let trackh = bs.height - 2.0 * padt;
        let proportional = trackh * (vp / virt.max(1.0));
        let thumbh = 28.0f32.max(proportional);
        if proportional < 28.0 {
            floor_reached = true;
        }
        let press_y = bp.y + bs.height * 0.25; // asymmetric on purpose
        let frac =
            (((press_y - bp.y) - padt - thumbh / 2.0) / (trackh - thumbh).max(1.0)).clamp(0.0, 1.0);
        let want = -frac * (virt - vp);
        assert!(
            want < -1.0 && want > -(virt - vp) + 1.0,
            "premise: at ratio {ratio} the expected seek is strictly inside the travel (got {want})"
        );

        click(&app, bp.x + bs.width / 2.0, press_y, i_slint_core::items::PointerEventButton::Left);
        assert!(
            (app.get_grid_vp_y() - want).abs() < 0.5,
            "ratio {ratio}: the migrated bar must write the mirror the inline block wrote: want \
             {want}, got {} (band y {} h {}, padt {padt}, trackh {trackh}, proportional \
             {proportional}, thumbh {thumbh}, viewport {vp}, virtual {virt})",
            app.get_grid_vp_y(),
            bp.y,
            bs.height
        );
    }
    assert!(floor_reached, "neither ratio drove the thumb below its 28 px floor — the floor is unreached");
    app.set_grid_open(false);
}

// Queue entry 6 (changed on purpose; owner, 2 November 2026: "always allow and remove the setting"):
// while the folder loads, the grid's and the Review list's flag and reject badges work (they were
// greyed and swallowed the click under View only), a badge click is still not a jump, plain browsing
// works, and compare drags and multi-selection still wait. A real dialog greys the badges again.
// Falsifier: put the opening term back into `modal-open`; let a badge click jump; allow a refused
// compare drag to create/drop its overlay; let `sel-affordance-live` ignore the opening.
#[test]
fn refinement_unavailable_thumbnail_actions_do_not_swallow_plain_browsing() {
    use std::{cell::Cell,rc::Rc};
    use i_slint_core::items::PointerEventButton;
    for review in [false,true] {
        let app=boot_titlebar(); app.set_motion_ui(false); app.set_empty_state(false);
        app.set_opening_photo(true); app.set_photo_ready(true);
        app.set_info_open(false); app.set_raw_open(false); app.set_film_visible(false);
        app.set_count_all(21); app.set_cur_idx(10);
        let item=ui::FilmItem { idx:0,name:"Test photo".into(),badge:"JPG".into(),
            valid:true,flag:true,reject:true,..Default::default() };
        if review {
            app.set_grid_open(false);
            review_panel(&app,slint::ModelRc::new(slint::VecModel::from(vec![ui::SelTileRow {
                a:item,has_b:false,..Default::default()
            }])));
        } else {
            app.set_grid_open(true); app.set_grid_cols(3); app.set_grid_virtual_h(88.);
            app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(vec![item])));
        }
        let edits=Rc::new(Cell::new(0)); let jumps=Rc::new(Cell::new(0)); let drops=Rc::new(Cell::new(0));
        let e=edits.clone(); app.on_sel_toggle_flag(move |_,_|e.set(e.get()+1));
        let e=edits.clone(); app.on_sel_toggle_reject(move |_,_|e.set(e.get()+1));
        let e=edits.clone(); app.on_sel_set_rating(move |_,_,_|e.set(e.get()+1));
        let j=jumps.clone(); app.on_sel_jump(move |_|j.set(j.get()+1));
        let j=jumps.clone(); app.on_grid_photo_clicked(move |_|j.set(j.get()+1));
        let d=drops.clone(); app.on_sel_to_compare(move |_,_|d.set(d.get()+1));
        hover(&app,800.,500.);
        let ids=if review {["SelTile::fbta","SelTile::rbta"]} else {["GridThumb::fta","GridThumb::rta"]};
        for pass in 1..=2 {
            for id in ids { one(&app,id).mock_single_click(PointerEventButton::Left); }
            assert_eq!(edits.get(),2*pass,"the badges work while the folder loads, review={review}, pass {pass}");
        }
        assert_eq!(jumps.get(),0,"a badge click is not a thumbnail jump");
        let tile=one(&app,if review {"SelTile::jta"} else {"GridThumb::jta"});
        tile.mock_single_click(PointerEventButton::Left);
        assert_eq!(jumps.get(),1,"plain browsing remains active, review={review}");
        tile.mock_drag(slint::LogicalPosition::new(850.,350.),PointerEventButton::Left);
        assert_eq!(drops.get(),0,"no unavailable compare action offered during discovery");
        assert!(!app.get_sel_dragging());
        assert!(!app.get_sel_affordance_live(),"early edits do not promise unavailable multi-selection");
        ask_confirm(&app, ConfirmKind::CopyPicks);
        for id in ids { one(&app,id).mock_single_click(PointerEventButton::Left); }
        assert_eq!(edits.get(),4,"a real dialog still greys the badges and swallows the click");
        app.set_confirm_kind(0);
    }
}


/// A temporary narrow window must not replace the user's splitter preference on disk.
/// Falsifiers: save the fitted width instead of the preference, or fit the previous live
/// width on resize; the saved-value or grow-back assertion fails respectively.
#[test]
fn grid_preference_survives_resize_and_restart() {
    let save = |app: &ui::MainWindow| {
        crate::support::build_settings(
            app, true, true, &std::collections::HashMap::new(), "", "", &[], &[],
            "name.asc", &[], &[], &std::collections::BTreeMap::new(), false,
            crate::support::INFO_VIEW_STANDARD,
        )
    };
    let fit = |app: &ui::MainWindow, width| {
        app.window().set_size(slint::LogicalSize::new(width, 800.0));
        hover(app, 0.0, 0.0);
        crate::folder_grid::sync_grid_width(app)
    };
    // Existing settings keep their meaning, including a deliberately selected two-column dock.
    for scale in [1.0, 1.25, 1.5, 2.0] {
        for preferred in [264.0, 392.0, 648.0] {
            let app = boot();
            app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
            app.set_grid_open(true);
            let legacy: crate::support::Settings = serde_json::from_str(
                &format!("{{\"grid_dock_w\":{preferred}}}")
            ).unwrap();
            crate::support::restore_grid_width(&app, legacy.grid_dock_w);
            fit(&app, 2560.0);
            assert_eq!(app.get_grid_dock_w(), preferred);
            let usual_cols = if preferred == 264.0 { 2 } else { 3 };
            assert_eq!(fit(&app, 1100.0), usual_cols);
            assert_eq!(fit(&app, 980.0), usual_cols, "logical 40% boundary is independent of display scaling");
            assert_eq!(fit(&app, 979.0), 2);
            assert_eq!(fit(&app, 960.0), 2);
            assert_eq!(app.get_grid_dock_w(), 264.0);
            let saved = save(&app);
            assert_eq!(saved.grid_dock_w, preferred, "narrow-window fit must not become the saved choice");
            let restored: crate::support::Settings = serde_json::from_str(
                &serde_json::to_string(&saved).unwrap()
            ).unwrap();
            let restarted = boot();
            restarted.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
            restarted.set_grid_open(true);
            crate::support::restore_grid_width(&restarted, restored.grid_dock_w);
            assert_eq!(fit(&restarted, 768.0), 2, "restart narrow still fits the window");
            fit(&restarted, 2560.0);
            assert_eq!(restarted.get_grid_dock_w(), preferred, "restart retains the chosen width");
            fit(&app, 2560.0);
            assert_eq!(app.get_grid_dock_w(), preferred, "same-session enlargement restores the choice");
        }
    }
}

/// 2026-10-27 (round 2b) — plan test 4, the tile feeds' half: **"VISIBLE ONLY" ASKS FOR THE TILES ON
/// SCREEN AND NO MORE, WHERE "VISIBLE AND NEARBY" ALSO ASKS FOR THE MARGIN; AND THE TICK GATES THE
/// BLUR FEEDER AND THE WHOLE-FOLDER FEEDER ON THE MODE'S THUMBNAILS.** The strip and the grid are the
/// real steps over the rig window; the gates are a census (they need the whole tick).
///
/// FALSIFIER (L28): drop the `VisibleOnly` filter from `step_filmstrip` (or `step_folder_grid`) and
/// its row reddens with the margin's requests; drop the scope term from the frost feeder's gate, or
/// the scope or a pause term (the Mac memory hold included) from the whole-folder call, and the
/// census reddens.
/// 2026-10-28 (the cloud-only round, owner answers 1–2; plan "Tests", Part 1) — **TILES ON SCREEN
/// WHOSE FILES ARE ONLY IN THE CLOUD SETTLE WITH THE CLOUD MARK, AND NOTHING READS THEM.** The real
/// filmstrip, grid dock and Review panel steps ask; the real thumbnail worker answers (every file is
/// only in the cloud, through its probe); the real drain lands the answers; then each step is run
/// again. Each window asks once and never again, nothing is latched as a failure (a read that was
/// tried would latch: the files do not exist), and every tile without a picture carries `cloud`.
///
/// FALSIFIER (L28): drop a feeder's notes term and its later passes ask again (the Review panel's
/// feeder at tick rate); hardcode `cloud: false` in `make_film_item` and the rows read no cloud; drop
/// the worker's check and the failure latch fills.
#[test]
fn on_screen_cloud_tiles_settle_with_the_cloud_mark_and_are_never_read() {
    use crate::support::ThumbScope;
    use crate::folder_grid::{drain_thumbs, step_folder_grid};
    use crate::review_selection::test_step_selection as step_selection;
    use crate::tick::{FastCache, ThumbDrop};
    use slint::Model;
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;
    let app = boot();
    hover(&app, 600.0, 300.0);
    let n = 400usize;
    let shots: Vec<crate::Shot> = (0..n)
        .map(|i| crate::Shot {
            id: i,
            name: format!("IMG_{i:04}.JPG"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(format!("C:/rig/IMG_{i:04}.jpg"))),
            kind: crate::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let plan = crate::support::plan_from_shots(&shots);
    let rot = crate::RotState::new(false);
    let cm = crate::support::cm_bake_key(app.get_output_gamut());
    // The real worker, sharing the film's latch and notes, every file only in the cloud. Returns how
    // many requests it answered.
    let serve = |film: &crate::Film, rx: &std::sync::mpsc::Receiver<crate::support::ThumbReq>, thumb_gen: &Cell<u64>| {
        let (res_tx, res_rx) = std::sync::mpsc::channel::<ThumbDrop>();
        let ctx = crate::ThumbWorkerCtx {
            shots: Arc::new(Mutex::new(crate::identity::LiveList::unlanded(shots.clone()))),
            generation: Arc::new(AtomicU64::new(0)),
            sources: film.sources.clone(),
            thumb_res_tx: res_tx,
            output_gamut: Arc::new(AtomicU32::new(0)),
            thumb_failed: film.failed.clone(),
            frost_map: film.frost.clone(),
            auto_orient: Arc::new(AtomicBool::new(true)),
            orient_cache: Arc::new(Mutex::new(crate::OrientCache::new())),
            cloud_skipped: film.cloud_skipped.clone(),
        };
        let reqs: Vec<crate::support::ThumbReq> = rx.try_iter().collect();
        for r in &reqs {
            crate::run_thumb_job_with(&ctx, *r, |_: &std::path::Path| true);
        }
        drop(ctx);
        drain_thumbs(&res_rx, film, &rot, thumb_gen, 0, cm, 200, 200, 400);
        reqs.len()
    };
    let settled = |rows: Vec<ui::FilmItem>, what: &str| {
        let blank: Vec<&ui::FilmItem> = rows.iter().filter(|r| !r.name.is_empty() && !r.pending).collect();
        assert!(!blank.is_empty(), "{what}: premise, tiles on screen");
        assert!(blank.iter().all(|r| r.cloud && !r.valid && !r.failed), "{what}: every tile carries the cloud mark");
    };

    // ── THE FILMSTRIP, on photo 200.
    {
        let film = crate::Film::new();
        let (tx, rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
        let cache = RefCell::new(FastCache::default());
        let ratings = RefCell::new(vec![0i32; n]);
        let marks = RefCell::new(vec![0u8; n]);
        let film_model = slint::VecModel::<ui::FilmItem>::default();
        let now = Instant::now();
        let (last_tick, pos, base) = (Cell::new(now), Cell::new(200.0f32), Cell::new(0i64));
        let (dragging, follow, target) = (Cell::new(true), Cell::new(false), Cell::new(200.0f32));
        let (thumb_gen, sel_gen, select_gen, fast_gen) = (Cell::new(0u64), Cell::new(0u64), Cell::new(0u64), Cell::new(0u64));
        let select = RefCell::new(crate::support::SelectSet::default());
        let last_key = RefCell::new((0i64, 0u64, 0usize, 0usize, 0u64, 0u64, 0u64));
        let film_clamp = Cell::new((0.0f32, f32::MAX));
        let asked: Vec<usize> = (0..5)
            .map(|_| {
                crate::filmstrip::step_filmstrip(
                    &app, 200, n, now, &last_tick, 0, &shots, &plan, &cache, &film, &thumb_gen, &tx, &fast_gen,
                    &ratings, &marks, &sel_gen, &select, &select_gen, &pos, &base, &dragging, &follow,
                    &target, &film_clamp, &last_key, &film_model, &rot, ThumbScope::Nearby,
                );
                serve(&film, &rx, &thumb_gen)
            })
            .collect();
        assert!(asked[0] > 0 && asked[1..].iter().all(|&k| k == 0), "the strip asks once, then never: {asked:?}");
        assert!(film.failed.lock().unwrap().is_empty(), "the strip: nothing was read");
        settled(film_model.iter().collect(), "the strip");
    }

    // ── THE GRID DOCK, over the first photos.
    {
        app.set_grid_open(true);
        hover(&app, 600.0, 300.0);
        if app.get_grid_vp_h() <= 0.0 {
            app.set_grid_vp_h(654.0);
        }
        app.set_grid_vp_y(0.0);
        let film = crate::Film::new();
        let (tx, rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
        let cache = RefCell::new(FastCache::new());
        let ratings = RefCell::new(vec![0i32; n]);
        let marks = RefCell::new(vec![0u8; n]);
        let (thumb_gen, sel_gen, select_gen, fast_gen) = (Cell::new(0u64), Cell::new(0u64), Cell::new(0u64), Cell::new(0u64));
        let select = RefCell::new(crate::support::SelectSet::default());
        let last_grid_key = Cell::new(crate::background_memory::GRID_KEY_UNBUILT);
        let last_grid_view: Cell<(bool, u64)> = Cell::new((false, u64::MAX));
        let last_grid_c: Cell<usize> = Cell::new(usize::MAX);
        let grid_model = slint::VecModel::<ui::FilmItem>::default();
        let grid_vp_prog: Cell<Option<crate::support::PanelMemo>> = Cell::new(None);
        let asked: Vec<usize> = (0..5)
            .map(|_| {
                step_folder_grid(
                    &app, 0, n, 0, &shots, &plan, &cache, &film, &thumb_gen, &tx, &fast_gen, &ratings, &marks,
                    &sel_gen, &select, &select_gen, &last_grid_key, &last_grid_view, &last_grid_c,
                    &grid_vp_prog, &grid_model, &rot, ThumbScope::Nearby,
                );
                serve(&film, &rx, &thumb_gen)
            })
            .collect();
        assert!(asked[0] > 0 && asked[1..].iter().all(|&k| k == 0), "the dock asks once, then never: {asked:?}");
        assert!(film.failed.lock().unwrap().is_empty(), "the dock: nothing was read");
        settled(grid_model.iter().collect(), "the dock");
        app.set_grid_open(false);
    }

    // ── THE REVIEW PANEL, whose feeder runs on every tick (the worst case for a re-ask loop).
    {
        app.set_sel_open(true);
        app.set_sel_rating_filter(-1);
        app.set_sel_vp_y(0.0);
        app.set_sel_vp_h(600.0);
        let m = 12usize;
        let film = crate::Film::new();
        let (tx, rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
        let cache = RefCell::new(FastCache::new());
        let ratings = RefCell::new(vec![0i32; m]);
        let marks = RefCell::new(vec![crate::MARK_FLAG; m]); // reviewed, so in the panel
        let filter_mode = Cell::new(0i32);
        let (thumb_gen, fast_gen) = (Cell::new(0u64), Cell::new(0u64));
        let sel_gen = Cell::new(7u64);
        let select = RefCell::new(crate::support::SelectSet::default());
        let select_gen = Cell::new(0u64);
        let last_sel_key = Cell::new((u64::MAX, i32::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX));
        let last_count_key = Cell::new((u64::MAX, u64::MAX, u64::MAX, u64::MAX));
        let last_out_key = Cell::new((u64::MAX, u64::MAX, u64::MAX, i32::MIN, i32::MIN, i32::MIN, i32::MIN));
        let sel_rated_sig = Cell::new((0i32, 0u64));
        let last_sel_log = Cell::new((i32::MIN, i32::MIN, usize::MAX, usize::MAX, usize::MAX, i32::MIN, u64::MAX));
        let last_sel_view = Cell::new((false, u64::MAX));
        let sel_vp_prog: Cell<Option<crate::support::PanelMemo>> = Cell::new(None);
        let sel_model = slint::VecModel::<ui::SelTileRow>::default();
        let tagged: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
        let memo = RefCell::new(crate::review_selection::SelCache::default()); // the step's memory, kept across ticks as the window keeps it
        let asked: Vec<usize> = (0..5)
            .map(|_| {
                step_selection(
                    &app, 0, m, 0, &shots[..m], &plan, &ratings, &marks, &filter_mode, &sel_gen, &select,
                    &select_gen, &cache, &fast_gen, &film, &thumb_gen, &tx, &last_sel_key, &last_count_key,
                    &last_out_key, &sel_rated_sig, &last_sel_log, &last_sel_view, &sel_vp_prog, &sel_model,
                    &rot, &tagged, &memo, &|_: &std::path::Path, _: &std::collections::HashSet<std::ffi::OsString>| crate::support::CopyCountListing::default(),
                );
                serve(&film, &rx, &thumb_gen)
            })
            .collect();
        assert!(asked[0] > 0 && asked[1..].iter().all(|&k| k == 0), "the panel asks once, then never: {asked:?}");
        assert!(film.failed.lock().unwrap().is_empty(), "the panel: nothing was read");
        let rows: Vec<ui::FilmItem> = sel_model.iter().flat_map(|r| [r.a, r.b]).collect();
        settled(rows, "the panel");
        app.set_sel_open(false);
    }
}

/// 2026-10-28 (the cloud-only round, owner answer 1) — **THE CLOUD MARK IS THE MAIN VIEW'S CLOUD
/// OUTLINE, ALONE ON THE TILE, IN THE BROKEN-IMAGE MARK'S PLACE AND GREY.** On all three tile
/// surfaces: a cloud tile with no picture draws one `CloudGlyph` (22 px in the filmstrip and the
/// dock, 30 px in the Review panel, `Theme.text-mute`) and no loading dots; a landed picture draws
/// neither; a failed tile keeps its broken-image mark.
///
/// FALSIFIER (L28): drop `&& !root.cloud` from a dots condition and that surface draws both; drop a
/// surface's glyph and its count reddens.
#[test]
fn a_cloud_tile_draws_the_cloud_outline_and_no_dots() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    let row = |i: i32, valid: bool, cloud: bool, failed: bool| ui::FilmItem {
        name: format!("IMG_{i:04}").into(),
        number: format!("{i}").into(),
        badge: "JPG".into(),
        idx: i,
        valid,
        cloud,
        failed,
        thumb: if valid { slint::Image::from_rgba8(slint::SharedPixelBuffer::new(4, 4)) } else { slint::Image::default() },
        ..Default::default()
    };
    // One cloud tile, one landed tile flagged cloud (make_film_item never sends that, but the markup
    // must not draw over a picture), one failed tile, on each surface.
    let three = || vec![row(0, false, true, false), row(1, true, true, false), row(2, false, false, true)];
    app.set_film(std::rc::Rc::new(slint::VecModel::from(three())).into());
    app.set_grid_open(true);
    app.set_grid_items(std::rc::Rc::new(slint::VecModel::from(three())).into());
    review_panel(&app, std::rc::Rc::new(slint::VecModel::from(vec![
        ui::SelTileRow { a: row(0, false, true, false), b: row(1, true, true, false), has_b: true },
        ui::SelTileRow { a: row(2, false, false, true), b: ui::FilmItem::default(), has_b: false },
    ])).into());
    hover(&app, 600.0, 300.0);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    let clouds: Vec<(f32, String)> = E::find_by_element_type_name(&app, "CloudGlyph")
        .filter(|e| e.size().width > 1.0 && e.size().width < 33.0) // the tiles', not the stage card's 34 px
        .map(|e| (e.size().width, format!("{:?}", e.absolute_position())))
        .collect();
    let sizes: Vec<f32> = { let mut s: Vec<f32> = clouds.iter().map(|c| c.0).collect(); s.sort_by(f32::total_cmp); s };
    assert_eq!(sizes, vec![22.0, 22.0, 30.0], "one cloud per surface, at the broken-image mark's size: {clouds:?}");
    let broken = E::find_by_element_type_name(&app, "UnsupportedGlyph").filter(|e| e.size().width > 1.0).count();
    assert_eq!(broken, 3, "a failed tile keeps its broken-image mark on each surface");
    let dots = E::find_by_accessible_label(&app, "···").filter(|e| e.size().width > 1.0).count();
    assert_eq!(dots, 0, "no loading dots under a cloud, a picture or a failure");
    app.set_grid_open(false);
    app.set_sel_open(false);
}

#[test]
fn visible_only_asks_only_for_the_tiles_on_screen() {
    use crate::support::ThumbScope;
    use std::cell::{Cell, RefCell};
    use std::time::Instant;
    use crate::folder_grid::{step_folder_grid, GRID_CELL_H, GRID_PAD, GRID_ROW_PITCH};
    use crate::tick::FastCache;
    let app = boot();
    hover(&app, 600.0, 300.0);
    let n = 400usize;
    let shots: Vec<crate::Shot> = (0..n)
        .map(|i| crate::Shot {
            id: i,
            name: format!("IMG_{i:04}.JPG"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(format!("C:/rig/IMG_{i:04}.jpg"))),
            kind: crate::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let plan = crate::support::plan_from_shots(&shots);
    let rot = crate::RotState::new(false);
    // ── THE STRIP, held (a drag) at each position in turn, on photo 200; what each call asked for.
    let strip_at = |scope: ThumbScope, at: &[f32]| -> Vec<Vec<usize>> {
        let film = crate::Film::new();
        let (tx, rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
        let cache = RefCell::new(FastCache::default());
        let ratings = RefCell::new(vec![0i32; n]);
        let marks = RefCell::new(vec![0u8; n]);
        let film_model = slint::VecModel::<ui::FilmItem>::default();
        let now = Instant::now();
        let (last_tick, pos, base) = (Cell::new(now), Cell::new(at[0]), Cell::new(0i64));
        let (dragging, follow, target) = (Cell::new(true), Cell::new(false), Cell::new(at[0]));
        let (thumb_gen, sel_gen, select_gen, fast_gen) = (Cell::new(0u64), Cell::new(0u64), Cell::new(0u64), Cell::new(0u64));
        let select = RefCell::new(crate::support::SelectSet::default());
        let last_key = RefCell::new((0i64, 0u64, 0usize, 0usize, 0u64, 0u64, 0u64));
        let film_clamp = Cell::new((0.0f32, f32::MAX));
        at.iter()
            .map(|&p| {
                pos.set(p);
                crate::filmstrip::step_filmstrip(
                    &app, 200, n, now, &last_tick, 0, &shots, &plan, &cache, &film, &thumb_gen, &tx, &fast_gen,
                    &ratings, &marks, &sel_gen, &select, &select_gen, &pos, &base, &dragging, &follow,
                    &target, &film_clamp, &last_key, &film_model, &rot, scope,
                );
                std::iter::from_fn(|| rx.try_recv().ok().map(|r| r.idx)).collect()
            })
            .collect()
    };
    let strip = |scope: ThumbScope| strip_at(scope, &[200.0]).remove(0);
    let vis_half = app.get_strip_w() / (2.0 * 128.0);
    let on_screen = |i: usize, p: f32| (i as f32 - p).abs() <= vis_half + 0.5;
    // What can come on screen before the model is rebuilt: one cell further each side (its key moves
    // with round(pos)).
    let reach = |i: usize| (i as f32 - 200.0).abs() <= vis_half + 1.5;
    let near = strip(ThumbScope::Nearby);
    let vis = strip(ThumbScope::VisibleOnly);
    assert!(!vis.is_empty() && vis.iter().all(|&i| reach(i)), "only the cells on screen, and one each side: {vis:?}");
    assert!((0..n).filter(|&i| on_screen(i, 200.0)).all(|i| vis.contains(&i)), "every cell on screen: {vis:?}");
    assert!(near.iter().any(|&i| !reach(i)), "Nearby also asks for the margin: {near:?}");
    assert_eq!(near.iter().filter(|&&i| reach(i)).count(), vis.len(), "…and the same cells on screen");
    // BETWEEN REBUILDS (review C-03): a move within one cell does not rebuild the model, so asks for
    // nothing; a cell it brings on screen was asked for at the rebuild.
    let (p0, p1) = (199.51f32, 200.49f32);
    let held = strip_at(ThumbScope::VisibleOnly, &[p0, p1]);
    assert!(held[1].is_empty(), "no rebuild within the cell: {:?}", held[1]);
    assert!((0..n).any(|i| on_screen(i, p1) && !on_screen(i, p0)), "the move brings a cell on screen");
    assert!((0..n).filter(|&i| on_screen(i, p1)).all(|i| held[0].contains(&i)),
        "…which was asked for at the rebuild: {:?}", held[0]);
    // ── THE GRID, open over the first `len` photos, then at each (scroll, dock height) in turn.
    let grid_at = |scope: ThumbScope, len: usize, steps: &[(f32, f32)]| -> Vec<Vec<usize>> {
        let film = crate::Film::new();
        let (tx, rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
        let cache = RefCell::new(FastCache::new());
        let ratings = RefCell::new(vec![0i32; n]);
        let marks = RefCell::new(vec![0u8; n]);
        let (thumb_gen, sel_gen, select_gen, fast_gen) = (Cell::new(0u64), Cell::new(0u64), Cell::new(0u64), Cell::new(0u64));
        let select = RefCell::new(crate::support::SelectSet::default());
        let last_grid_key = Cell::new(crate::background_memory::GRID_KEY_UNBUILT);
        let last_grid_view: Cell<(bool, u64)> = Cell::new((false, u64::MAX)); // a first open: recenters on 0
        let last_grid_c: Cell<usize> = Cell::new(usize::MAX);
        let grid_model = slint::VecModel::<ui::FilmItem>::default();
        let grid_vp_prog: Cell<Option<crate::support::PanelMemo>> = Cell::new(None);
        steps
            .iter()
            .enumerate()
            .map(|(k, &(s, h))| {
                if k > 0 {
                    app.set_grid_vp_y(-s); // the first call opens the dock, which recenters on photo 0
                }
                app.set_grid_vp_h(h);
                step_folder_grid(
                    &app, 0, len, 1, &shots[..len], &plan, &cache, &film, &thumb_gen, &tx, &fast_gen, &ratings, &marks,
                    &sel_gen, &select, &select_gen, &last_grid_key, &last_grid_view, &last_grid_c,
                    &grid_vp_prog, &grid_model, &rot, scope,
                );
                let asked: Vec<usize> = std::iter::from_fn(|| rx.try_recv().ok().map(|r| r.idx)).collect();
                film.pending.borrow_mut().clear(); // served, so the dock's share never binds
                asked
            })
            .collect()
    };
    let grid = |scope: ThumbScope| grid_at(scope, n, &[(0.0, app.get_grid_vp_h())]).remove(0);
    app.set_grid_open(true);
    hover(&app, 600.0, 300.0);
    if app.get_grid_vp_h() <= 0.0 {
        app.set_grid_vp_h(654.0);
    }
    app.set_grid_vp_y(0.0);
    let vh = app.get_grid_vp_h();
    let gnear = grid(ThumbScope::Nearby);
    let cols = app.get_grid_cols().max(1) as usize; // the dock's own, written by the step
    let row_at = |i: usize, s: f32| {
        let top = GRID_PAD + (i / cols) as f32 * GRID_ROW_PITCH;
        top + GRID_CELL_H > s && top < s + vh
    };
    // What can scroll on screen before the window is rebuilt: a row pitch further each side.
    let row_reach = |i: usize| {
        let top = GRID_PAD + (i / cols) as f32 * GRID_ROW_PITCH;
        top + GRID_CELL_H > -GRID_ROW_PITCH && top < vh + GRID_ROW_PITCH
    };
    let gvis = grid(ThumbScope::VisibleOnly);
    assert!(!gvis.is_empty(), "the rows on screen are asked for");
    assert!(gvis.iter().all(|&i| row_reach(i)), "only the rows on screen, and a pitch each side: {gvis:?}");
    assert!(gnear.iter().any(|&i| !row_reach(i)), "Nearby also asks for the margin rows: {gnear:?}");
    // BETWEEN REBUILDS (review C-03 and its re-check V-01): walk the dock a few px at a time down
    // from the top, where the window's first row is held at 0 for about three pitches, and up from
    // the bottom, where it is held again. Every tile on screen at each scroll has been asked for by
    // then, and a scroll within a row pitch asks for nothing new.
    let bottom = GRID_PAD + n.div_ceil(cols) as f32 * GRID_ROW_PITCH - vh;
    let walks: [Vec<f32>; 2] = [
        (0..100).map(|k| k as f32 * 7.0).collect(),
        std::iter::once(0.0).chain((0..60).map(|k| bottom - k as f32 * 7.0)).collect(),
    ];
    for scrolls in &walks {
        let steps: Vec<(f32, f32)> = scrolls.iter().map(|&s| (s, vh)).collect();
        let asked_at = grid_at(ThumbScope::VisibleOnly, n, &steps);
        let mut asked = std::collections::HashSet::new();
        for (k, &s) in scrolls.iter().enumerate() {
            asked.extend(asked_at[k].iter().copied());
            let missing: Vec<usize> = (0..n).filter(|&i| row_at(i, s) && !asked.contains(&i)).collect();
            assert!(missing.is_empty(), "at scroll {s} px, tiles on screen never asked for: {missing:?} ({cols} columns)");
        }
        assert!(asked_at.iter().skip(1).any(Vec::is_empty), "a scroll within a row pitch asks for nothing new");
    }
    // …and over a folder the window holds whole (11 rows), a taller dock asks for the rows it brings
    // on screen (re-check Q-01).
    let small = 11 * cols;
    let tall = vh + 250.0;
    let grown = grid_at(ThumbScope::VisibleOnly, small, &[(0.0, vh), (0.0, tall)]);
    let shown_at = |i: usize, h: f32| GRID_PAD + (i / cols) as f32 * GRID_ROW_PITCH < h;
    assert!((0..small).any(|i| shown_at(i, tall) && !grown[0].contains(&i)), "premise: the taller dock shows rows not asked for yet");
    assert!((0..small).filter(|&i| shown_at(i, tall)).all(|i| grown[0].contains(&i) || grown[1].contains(&i)),
        "…and asks for them: {:?} then {:?}", grown[0], grown[1]);
    app.set_grid_vp_h(vh);
    // A3c (PLAN-A3 section 8, ruling 5): with the soft edge on, the rows the title bar's and the filmstrip's bands show
    // (blurred) are on screen too, and are asked for like any row in view; with it off, the rows above as before.
    // FALSIFIER (L28): leave `under-top` / `under-bottom` out of `seen_from` / `seen_h` in `step_folder_grid`.
    app.set_stage_under_on(true);
    let (above, below) = (app.get_under_top(), app.get_under_bottom());
    assert!(above > 0.0 && below > 0.0, "premise: the grid's rows reach under both bars");
    // A scroll that puts a row's top 95 px below the dock's foot: past the pitch of margin asked for anyway (88 px),
    // within the filmstrip's band (102 px).
    let s = GRID_PAD + 30.0 * GRID_ROW_PITCH - vh - 95.0;
    assert!(below > 95.0 && GRID_ROW_PITCH < 95.0, "premise: that row is under the filmstrip's band only");
    let edge_on = grid_at(ThumbScope::VisibleOnly, n, &[(0.0, vh), (s, vh)]);
    let under_only = |i: usize| {
        let top = GRID_PAD + (i / cols) as f32 * GRID_ROW_PITCH;
        let seen = top + GRID_CELL_H > s - above && top < s + vh + below;
        seen && !row_at(i, s)
    };
    assert!((0..n).any(under_only), "premise: some rows are on screen only under a bar");
    assert!((0..n).filter(|&i| under_only(i)).all(|i| edge_on[1].contains(&i) || edge_on[0].contains(&i)),
        "edge on: the rows under the bars are asked for: {:?}", edge_on[1]);
    app.set_stage_under_on(false);
}
/// Where a photo's tile is at home on a surface, if it's in that surface's rows.
type Home<'a> = &'a dyn Fn(&str) -> Option<(f32, f32)>;
/// Something the person does mid-slide, done to the rig.
type Input<'a> = &'a dyn Fn(&SlideRig);

/// Every photo that's drawn both before and at the landing's first frame is where it was, to the pixel,
/// unless it was further than two cells (or rows) from its new place, when it starts two from home. A photo
/// that arrived is drawn clear. Its name in the message.
fn assert_nothing_jumped(what: &str, before: &AllDrawn, rig: &SlideRig) {
    let after = rig.drawn();
    let strip_home = |n: &str| rig.strip_home(n).map(|x| (x, 0.0));
    let grid_home = |n: &str| rig.grid_home(n);
    let homes: [Home; 2] = [&strip_home, &grid_home];
    for ((surface, then, now), home) in [("strip", &before.0, &after.0), ("grid", &before.1, &after.1)].into_iter().zip(homes) {
        for (name, d) in now {
            match then.iter().find(|(n, _)| n == name) {
                None if d.opacity == 0.0 => {}
                None => {
                    // Not drawn before: it came from off the edge, or it arrived. An arrival is clear.
                    let row = if surface == "strip" { SlideRig::slot(&rig.strip, name) } else { SlideRig::slot(&rig.grid, name) };
                    assert!(!row.unwrap().1.arriving, "{what}: {surface} {name} arrived and isn't clear");
                }
                Some((_, was)) => {
                    let (hx, hy) = home(name).unwrap();
                    let cap = |from: f32, to: f32, cell: f32| to + (from - to).clamp(-2.0 * cell, 2.0 * cell);
                    let expect = (cap(was.x, hx, 128.0), if surface == "grid" { cap(was.y, hy, 88.0) } else { 0.0 });
                    assert_eq!((d.x, d.y), expect, "{what}: {surface} {name} is drawn where it was (or two cells from home)");
                    assert_eq!(d.opacity, 1.0, "{what}: {surface} {name} stayed, so it doesn't fade");
                }
            }
        }
    }
}

/// R41, R42 (owner: "#9 do not move but the filmstrip and grid should update with an animation"; look A,
/// for Undo move, Move rejected, Del and Recover). Final positions equal a plain update's: at a landing's
/// first frame the strip's place, the grid's scroll and every row are exactly what the same landing leaves
/// with "Interface motion" off, and when the slide ends every tile is drawn there. Nothing jumps at the
/// landing: each photo starts where it was drawn. On HWU_0041: Move rejected of HWU_0040 and Undo move,
/// twice (L53), the second time with HWU_0038 too, then of five and of eleven (capped, in the grid by
/// rows too); then Del three times on the photo on screen, and Ctrl+Z.
///
/// On 41 after Undo move: 41 holds, 40 fades in directly to its left, 39 steps a cell left; in the grid 41
/// keeps its row and steps sideways. Del: the next photo slides into the middle from a cell right, and the
/// photos before it hold. Ctrl+Z: the photo back fades in at the middle and the one after slides a cell right.
///
/// FALSIFIER (L28): read where a tile was at the new place (`pos` for `pos_was` in `place_strip`): the Move
/// rejected rows. Drop the cap in `place_strip`, or the grid's down the rows: the five and eleven rows. Read the
/// grid's old place at the new scroll: the five row. Leave the strip's or the grid's rows without their offsets:
/// the first rows. "Interface motion" off still slides: the plain rig slides.
#[test]
fn a_slide_ends_where_a_plain_update_puts_every_tile() {
    let all = numbered_photos(80);
    let rig = SlideRig::new(all.clone(), "HWU_0041", true, true);
    let plain = SlideRig::new(all.clone(), "HWU_0041", true, false);
    let name = |i: usize| format!("HWU_{i:04}");
    let steps: Vec<(&str, Vec<crate::Shot>, String)> = vec![
        ("Move rejected of 40", without(&all, &["HWU_0040"]), name(41)),
        ("Undo move", all.clone(), name(41)),
        ("Move rejected of 38 and 40", without(&all, &["HWU_0038", "HWU_0040"]), name(41)),
        ("Undo move again", all.clone(), name(41)),
        ("Move rejected of 36 to 40", without(&all, &["HWU_0036", "HWU_0037", "HWU_0038", "HWU_0039", "HWU_0040"]), name(41)),
        ("Undo move of five", all.clone(), name(41)),
        ("Move rejected of 30 to 40", (0..80).filter(|i| !(30..=40).contains(i)).map(|i| all[i].clone()).collect(), name(41)),
        ("Undo move of eleven", all.clone(), name(41)),
        ("Del on 41", without(&all, &["HWU_0041"]), name(42)),
        ("Del on 42", without(&all, &["HWU_0041", "HWU_0042"]), name(43)),
        ("Del on 43", without(&all, &["HWU_0041", "HWU_0042", "HWU_0043"]), name(44)),
        ("Ctrl+Z brings 43 back", without(&all, &["HWU_0041", "HWU_0042"]), name(43)),
    ];
    for (what, new, on) in steps {
        let before = rig.drawn();
        let held = (rig.on_strip(&on), rig.on_grid(&on));
        rig.land(new.clone(), &on);
        plain.land(new, &on);
        assert!(rig.live.get(), "{what}: it slides");
        assert!(!plain.live.get(), "{what}: with motion off it doesn't");
        assert_eq!(rig.layout(), plain.layout(), "{what}: the first frame's layout is a plain update's");
        assert_nothing_jumped(what, &before, &rig);
        match what {
            "Undo move" | "Undo move again" => {
                let mid = rig.strip_home(&name(41)).unwrap();
                assert_eq!(rig.on_strip(&name(41)).map(|d| d.x), held.0.map(|d| d.x), "{what}: 41 holds");
                assert_eq!(rig.strip_home(&name(40)), Some(mid - 128.0), "{what}: 40 comes back directly to its left");
                assert_eq!(rig.on_strip(&name(40)).map(|d| d.opacity), Some(0.0), "{what}: and fades in");
                assert_eq!(rig.on_strip(&name(39)).map(|d| d.x), Some(mid - 128.0), "{what}: 39 starts where it was");
                assert_eq!(rig.strip_home(&name(39)), Some(mid - 256.0), "{what}: and steps a cell left");
                let (g41, h41) = (rig.on_grid(&name(41)).unwrap(), rig.grid_home(&name(41)).unwrap());
                assert_eq!(g41.y, held.1.unwrap().y, "{what}: in the grid 41 keeps its row");
                assert_eq!(h41.1, held.1.unwrap().y, "{what}: and its row stays put when the slide ends");
            }
            "Del on 41" | "Del on 42" | "Del on 43" => {
                let mid = rig.strip_home(&on).unwrap();
                assert_eq!(rig.on_strip(&on).map(|d| d.x), Some(mid + 128.0), "{what}: {on} starts a cell right");
                assert_eq!(rig.on_strip(&name(40)).map(|d| d.x), rig.strip_home(&name(40)), "{what}: the photos before it hold");
            }
            "Ctrl+Z brings 43 back" => {
                let mid = rig.strip_home(&name(43)).unwrap();
                assert_eq!(rig.on_strip(&name(43)).map(|d| d.opacity), Some(0.0), "{what}: 43 fades in at the middle");
                assert_eq!(rig.on_strip(&name(44)).map(|d| (d.x, d.opacity)), Some((mid, 1.0)), "{what}: 44 starts at the middle");
                assert_eq!(rig.strip_home(&name(44)), Some(mid + 128.0), "{what}: and slides a cell right");
            }
            _ => {}
        }
        let frames = rig.settle();
        assert!(frames > 0, "{what}: frames of it");
        assert_eq!(rig.layout(), plain.layout(), "{what}: the layout never moved");
        assert_eq!(rig.drawn(), plain.drawn(), "{what}: and every tile ends where a plain update put it");
        for (n, d) in rig.drawn().0 {
            assert_eq!(Some(d.x), rig.strip_home(&n), "{what}: {n} is home");
        }
    }
}

/// R42: "the slide is a paint offset decaying to exactly 0, one write at the end", in about 0.2 s on the
/// strip's chase curve (R41), and the posture holds the full rate while it runs (R43: "A posture term so it
/// can't run at 8 Hz"). Del on HWU_0041, 42 and 43, a beat apart: each next photo comes in from a cell right,
/// a little nearer each frame, and the window's clock reaches exactly 0 in 12 to 14 frames (the grid's
/// row-end tiles travel two cells, which sets the end).
///
/// FALSIFIER (L28): drop the `END_PX` end in `TileSlide::step`: it never ends. Write the clock only while it's
/// above 0: the window keeps the last fraction. Return `false` from `step_tile_slide`: the posture term fails.
/// Use `CHASE` 0.5: it ends in 8 frames.
#[test]
fn a_slides_offsets_decay_to_exactly_zero() {
    let list = numbered_photos(80);
    let rig = SlideRig::new(list.clone(), "HWU_0041", true, true);
    let mut gone = Vec::new();
    for (deleted, next) in [("HWU_0041", "HWU_0042"), ("HWU_0042", "HWU_0043"), ("HWU_0043", "HWU_0044")] {
        gone.push(deleted);
        rig.land(without(&list, &gone), next);
        let home = rig.strip_home(next).unwrap();
        let mut left = rig.on_strip(next).unwrap().x - home;
        assert_eq!(left, 128.0, "{next} starts a cell right");
        assert_eq!((rig.app.get_tile_slide_k(), rig.app.get_tile_fade_k()), (1.0, 1.0), "{next}: the clock starts at 1");
        let mut frames = 0;
        while rig.live.get() {
            rig.frame(None);
            frames += 1;
            let now = rig.on_strip(next).unwrap().x - home;
            assert!(now <= left && now >= 0.0, "{next}: nearer each frame ({left} then {now})");
            left = now;
            assert!(frames < 30);
        }
        // The grid's tiles at the row ends travel two cells (capped), so this runs to two cells' end.
        assert!((12..=14).contains(&frames), "{next}: about 0.2 s at 16 ms a frame, {frames} frames");
        assert_eq!((rig.app.get_tile_slide_k(), rig.app.get_tile_fade_k()), (0.0, 0.0), "{next}: exactly 0, written");
        assert_eq!(rig.on_strip(next).unwrap().x, home, "{next} is home");
        rig.frame(None);
        assert!(!rig.live.get(), "and the posture lets go");
    }
}

/// R43: "Any input ends it at once (k = 0)", and the normal glide takes over. Undo move on HWU_0041 after
/// moving HWU_0040, then one frame, then each of: an arrow (the photo on screen changes), a wheel on the
/// strip (its free target), a scroll of the grid or a stage drag (the input clock), a held arrow starting
/// (the gesture terms). Each ends it on the next frame, with every tile at its new place. A second Undo move
/// mid-slide carries on from where the tiles are drawn: nothing jumps.
///
/// FALSIFIER (L28): compare only `current` in `TileSlide::step`'s watch: the wheel and scroll rows. Ignore
/// `hold` once a slide runs: the held-arrow row. Read the running slide's offsets as 0 in `SlideFrom::read`, or
/// leave the running slide's tables on at `landed`: the second Undo move jumps.
#[test]
fn an_arrow_ends_a_slide_at_once() {
    let all = numbered_photos(80);
    let away = without(&all, &["HWU_0040"]);
    let ends: [(&str, Input); 4] = [
        ("an arrow", &|rig| *rig.land.current.borrow_mut() += 1),
        ("a wheel on the strip", &|rig| { rig.land.view.film_follow.set(false); rig.land.view.film_target.set(rig.land.view.film_pos.get() + 3.0); }),
        ("a grid scroll", &|rig| rig.input.set(rig.now.get())),
        ("a held arrow", &|rig| rig.gesture.set(true)),
    ];
    for (what, input) in ends {
        let rig = SlideRig::new(away.clone(), "HWU_0041", true, true);
        rig.land(all.clone(), "HWU_0041");
        rig.frame(None);
        assert!(rig.live.get() && rig.app.get_tile_slide_k() < 1.0, "{what}: premise, mid-slide");
        input(&rig);
        rig.frame(None);
        assert!(!rig.live.get(), "{what} ends it");
        assert_eq!(rig.app.get_tile_slide_k(), 0.0, "{what}: at once");
        for (n, d) in rig.drawn().0 {
            assert_eq!(Some(d.x), rig.strip_home(&n), "{what}: {n} at its new place");
        }
    }
    // A second Undo move mid-slide: the tiles carry on from where they're drawn.
    let rig = SlideRig::new(without(&all, &["HWU_0038", "HWU_0040"]), "HWU_0041", true, true);
    rig.land(without(&all, &["HWU_0038"]), "HWU_0041");
    rig.frame(None);
    rig.frame(None);
    let before = rig.drawn();
    assert!(rig.live.get(), "premise: the first is still sliding");
    rig.land(all.clone(), "HWU_0041");
    assert_nothing_jumped("a second Undo move", &before, &rig);
    assert_eq!(rig.on_strip("HWU_0040").map(|d| d.opacity), Some(1.0), "40's fade finishes at once");
    assert_eq!(rig.on_strip("HWU_0038").map(|d| d.opacity), Some(0.0), "38 fades in");
}

/// TWO DELETES WITHIN ONE SLIDE, THE POINTER RESTING ON THE GRID: once the tiles are home, the tile under the pointer
/// wears the hover look, and no other tile does.
///
/// The pointer rests on a grid tile. A photo before it is deleted, and one frame later, while the tiles still slide,
/// another. Each landing makes the tiles new under the still pointer and hands the pointer to Slint again
/// (`tile_rows::hover_new_tiles`); at the second, the window still holds the first slide's clock while the rows hold
/// the second slide's offsets, so Slint finds the tiles part-way and the pointer over no tile. The picture that puts
/// the tiles home hands the pointer over once more.
///
/// FALSIFIER (seen red): in `delete_recover::picture_tile_slide` drop the hand-over at the clock's last write (0): no
/// tile wears the hover look once the tiles are home (`(0.0, [])`).
#[test]
fn two_deletes_within_one_slide_leave_the_hover_look_on_the_tile_under_the_resting_pointer() {
    use slint::Model;
    let all = numbered_photos(80);
    let rig = SlideRig::new(all.clone(), "HWU_0041", true, true);
    let photo = |name: &str| rig.grid.iter().find(|t| t.name == name).expect("the photo is in the grid's window").idx;
    let at = crate::tile_window_tests::tile_middle(&rig.app, &rig.grid, photo("HWU_0047"));
    crate::tile_window_tests::rest_pointer(&rig.app, at);
    assert_eq!(crate::tile_window_tests::hover_under(&rig.app, &rig.grid, at).1, 1.0, "premise: the tile under the pointer shows its hover look");
    rig.land(without(&all, &["HWU_0045"]), "HWU_0041");
    rig.frame(None);
    assert!(rig.live.get() && rig.app.get_tile_slide_k() > 0.2, "premise: mid-slide (clock {})", rig.app.get_tile_slide_k());
    rig.land(without(&all, &["HWU_0044", "HWU_0045"]), "HWU_0041");
    rig.settle();
    rig.frame(None);
    assert_eq!(rig.app.get_tile_slide_k(), 0.0, "premise: the tiles are home");
    let (under, shown) = crate::tile_window_tests::hover_under(&rig.app, &rig.grid, at);
    let hovered = crate::tile_window_tests::hovered_tiles(&rig.app, &rig.grid);
    crate::tile_rows::note_pointer(None);
    assert_eq!((shown, hovered), (1.0, vec![under]), "the tile under the pointer (photo {under}) wears the hover look, and only it");
}

/// A LANDING DURING A GLIDE STARTS ITS SLIDE FROM WHERE THE TILES ARE DRAWN. An arrow step, and 8 ms after its first
/// tick a picture (a 120 Hz screen draws between two ticks), which has the strip ahead of the tick's place. Then a
/// photo further on leaves, the landing's tick: in the landing's first picture every tile that stayed is drawn where
/// that last picture had it, to the pixel the two roundings allow (the row's offset and the slide's offset each
/// stand on a whole pixel).
///
/// FALSIFIER (seen red): in `tile_slide::seen` give the strip the tick's place (`film_pos`) and not the place drawn:
/// every tile starts as far back as the picture was ahead of the tick.
#[test]
fn a_landing_during_a_glide_starts_its_slide_from_where_the_tiles_are_drawn() {
    let all = numbered_photos(80);
    let rig = SlideRig::new(all.clone(), "HWU_0041", false, true);
    *rig.land.current.borrow_mut() += 1;
    rig.frame(None);
    let v = &rig.land.view;
    let ticked = v.film_pos.get();
    crate::test_rig::strip_picture(&rig.app, &rig.land.film, &v.film_pos, &v.film_dragging, &v.film_base, rig.now.get() + std::time::Duration::from_millis(8));
    let drawn = rig.land.film.strip_drawn.get().unwrap();
    assert!((drawn - ticked) * 128.0 > 8.0, "premise: the picture is ahead of the tick, by {} px", (drawn - ticked) * 128.0);
    let before = rig.drawn();
    rig.land(without(&all, &["HWU_0045"]), "HWU_0042");
    assert!(rig.live.get(), "premise: the tiles after HWU_0045 slide");
    let after = rig.drawn();
    let mut stayed = 0;
    for (name, d) in &after.0 {
        let Some((_, was)) = before.0.iter().find(|(n, _)| n == name) else { continue };
        let home = rig.strip_home(name).unwrap();
        let expect = home + (was.x - home).clamp(-256.0, 256.0);
        assert!((d.x - expect).abs() <= 1.0, "{name} is drawn where it was: {} then, {} now (two cells from home at most: {expect})", was.x, d.x);
        stayed += 1;
    }
    assert!(stayed > 8, "premise: the tiles in view stayed ({stayed})");
}

/// R42: "Offsets by photo, re-applied on every rebuild", because a thumbnail landing writes its photo's row again.
/// Mid-slide after an Undo move on HWU_0041, HWU_0039's thumbnail lands (the strip and the grid rebuild their
/// rows): every tile is drawn where it was a moment before the rebuild would have left it, and the rebuild
/// did happen (39 has its picture).
///
/// FALSIFIER (L28): don't put `strip_tile` on the strip's rows: the "39 is still on its way" row. Don't put
/// `grid_tile` on the grid's: the grid row (the twin is changed the same way, so the comparison alone can't).
#[test]
fn a_thumbnail_landing_mid_slide_moves_no_tile() {
    let all = numbered_photos(80);
    let rig = SlideRig::new(without(&all, &["HWU_0040"]), "HWU_0041", true, true);
    let plain = SlideRig::new(without(&all, &["HWU_0040"]), "HWU_0041", true, true);
    for r in [&rig, &plain] {
        r.land(all.clone(), "HWU_0041");
        r.frame(None);
        r.frame(None);
    }
    assert!(rig.live.get() && rig.on_strip("HWU_0039").unwrap().x != rig.strip_home("HWU_0039").unwrap(), "premise: 39 is sliding");
    // 39's thumbnail lands, in this rig only.
    let picture = slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(6, 4));
    rig.land.film.thumbs.borrow_mut().insert(39, (picture, crate::support::cm_bake_key(rig.app.get_output_gamut())));
    rig.thumb_gen.set(rig.thumb_gen.get() + 1);
    rig.frame(None);
    plain.frame(None);
    assert!(SlideRig::slot(&rig.strip, "HWU_0039").unwrap().1.valid, "premise: the strip's rows were rebuilt");
    assert!(SlideRig::slot(&rig.grid, "HWU_0039").unwrap().1.valid, "premise: so were the grid's");
    assert!(rig.live.get());
    assert_eq!(rig.drawn(), plain.drawn(), "every tile carries on as if no thumbnail had landed");
    let moving = rig.on_strip("HWU_0039").unwrap().x - rig.strip_home("HWU_0039").unwrap();
    assert!(moving > 0.0, "39 is still on its way");
    let in_grid = rig.on_grid("HWU_0041").map(|d| (d.x, d.y)) != rig.grid_home("HWU_0041");
    assert!(in_grid, "and 41 is still on its way in the grid");
}

/// R43: "Skip when nothing in view changes, during held arrow, scrub, strip drag, banked wheel notches and
/// sel_dragging, and when motion-ui is off", and R41 "Sort changes keep the snap". Each is the same Undo move
/// on HWU_0041: no frame of slide, the clock stays 0, and every tile is drawn at its new place at once. A
/// Move rejected of a photo far off the strip with the grid closed changes nothing in view: no slide.
///
/// FALSIFIER (L28): drop `!app.get_motion_ui()` from `step_tile_slide`'s hold: the first row. Drop `hold` at
/// the start in `TileSlide::step`: the gesture and drag rows. Start whatever was placed (drop `shows`): the
/// last row. The sort row's guard (the read only with a kept scroll) is `apply_scan`'s, pinned by
/// `the_slide_is_read_at_the_landing_and_clocked_after_the_grid`; this rig reads the same way.
#[test]
fn no_slide_with_interface_motion_off_a_gesture_or_a_re_sort() {
    let all = numbered_photos(80);
    let away = without(&all, &["HWU_0040"]);
    let snaps = |what: &str, rig: &SlideRig| {
        assert!(!rig.live.get(), "{what}: no slide");
        assert_eq!(rig.app.get_tile_slide_k(), 0.0, "{what}: the clock stays 0");
        let (strip, grid) = rig.drawn();
        assert!(!strip.is_empty(), "premise: the strip is drawn");
        for (n, d) in strip {
            assert_eq!((Some(d.x), d.opacity), (rig.strip_home(&n), 1.0), "{what}: {n} at its new place, clear");
        }
        for (n, d) in grid {
            assert_eq!((Some((d.x, d.y)), d.opacity), (rig.grid_home(&n), 1.0), "{what}: grid {n} at its new place, clear");
        }
    };
    let rig = SlideRig::new(away.clone(), "HWU_0041", true, false);
    rig.land(all.clone(), "HWU_0041");
    snaps("Interface motion off", &rig);
    let rig = SlideRig::new(away.clone(), "HWU_0041", true, true);
    rig.gesture.set(true);
    rig.land(all.clone(), "HWU_0041");
    snaps("a held arrow", &rig);
    let rig = SlideRig::new(away.clone(), "HWU_0041", true, true);
    rig.app.set_sel_dragging(true);
    rig.land(all.clone(), "HWU_0041");
    snaps("a drag from the grid", &rig);
    rig.app.set_sel_dragging(false);
    let rig = SlideRig::new(all.clone(), "HWU_0041", true, true);
    let reversed: Vec<crate::Shot> = all.iter().rev().cloned().collect();
    rig.land(reversed, "HWU_0041");
    snaps("a re-sort", &rig);
    let rig = SlideRig::new(all.clone(), "HWU_0060", false, true);
    rig.land(without(&all, &["HWU_0002"]), "HWU_0060");
    snaps("a photo far off the strip", &rig);
    assert_eq!(rig.list.borrow().len(), 79, "premise: it did land");
}

/// R42, R43, in the slint: every tile is drawn where its row and the clock say, in the real window. At an
/// Undo move's first frame on HWU_0041, the strip's thumbs (`FilmThumb::content`, inside the slide's wrapper)
/// and the grid's tiles (`GridThumb::content`) are where the rows' places plus `slid(offset)` put them, all
/// by one origin; that isn't where the rows' places alone are (39 is a cell right of its place, 41 holds);
/// and when the slide ends, they are at the places alone. Matched as sets of what's on screen: the finder skips
/// a tile its clip hides entirely (so its nth element isn't the model's nth row), and an arriving tile and a
/// sliding one can share a place at the first frame.
///
/// FALSIFIER (L28): bind `x` of `slide` to 0 in `FilmThumb`: the strip row. Drop `root.slid(item.slide-x)`
/// from the grid's `x`: the grid row. Drop the clock from `slid`: the end rows.
#[test]
fn a_sliding_tile_is_drawn_where_its_row_says() {
    use i_slint_backend_testing::ElementHandle as E;
    use slint::Model;
    let all = numbered_photos(80);
    let rig = SlideRig::new(without(&all, &["HWU_0040"]), "HWU_0041", true, true);
    rig.land(all, "HWU_0041");
    let sorted = |mut v: Vec<(f32, f32)>| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v
    };
    let drawn = |id: &str| sorted(E::find_by_element_id(&rig.app, id).map(|e| (e.absolute_position().y, e.absolute_position().x)).collect());
    // Where the rows put each tile, with the slide (`moving`) or without it.
    let strip_w = rig.app.get_strip_w();
    let strip_rows = |moving: bool| sorted(rig.strip.iter().enumerate().map(|(slot, t)| {
        (0.0, rig.app.get_film_offset_px() + slot as f32 * 128.0 + if moving { rig.slid(t.slide_x) } else { 0.0 })
    }).filter(|&(_, x)| x + 120.0 > 0.0 && x < strip_w).collect());
    let grid_rows = |moving: bool| {
        let cols = rig.app.get_grid_cols() as usize;
        sorted(rig.grid.iter().enumerate().map(|(slot, t)| {
            let (sx, sy) = if moving { (rig.slid(t.slide_x), rig.slid(t.slide_y)) } else { (0.0, 0.0) };
            (rig.app.get_grid_win_y() + (slot / cols) as f32 * 88.0 + rig.app.get_grid_vp_y() + sy, 8.0 + (slot % cols) as f32 * 128.0 + sx)
        }).filter(|&(y, _)| y + 80.0 > 0.0 && y < rig.app.get_grid_vp_h()).collect())
    };
    // One origin carries every row's place onto the window.
    let by_one_origin = |drawn: &[(f32, f32)], rows: &[(f32, f32)]| {
        drawn.len() == rows.len() && !rows.is_empty() && {
            let o = (drawn[0].0 - rows[0].0, drawn[0].1 - rows[0].1);
            drawn.iter().zip(rows).all(|(d, r)| (d.0 - r.0 - o.0).abs() < 0.01 && (d.1 - r.1 - o.1).abs() < 0.01)
        }
    };
    let (strip, grid) = (drawn("FilmThumb::content"), drawn("GridThumb::content"));
    assert!(by_one_origin(&strip, &strip_rows(true)), "the strip's thumbs are drawn where their rows say:\n{strip:?}\n{:?}", strip_rows(true));
    assert!(!by_one_origin(&strip, &strip_rows(false)), "premise: some are off their places");
    assert_eq!(rig.on_strip("HWU_0039").map(|d| d.x), rig.strip_home("HWU_0039").map(|x| x + 128.0), "39 a cell right of its place");
    assert_eq!(rig.on_strip("HWU_0041").map(|d| d.x), rig.strip_home("HWU_0041"), "41 holds");
    assert!(by_one_origin(&grid, &grid_rows(true)), "the grid's tiles are drawn where their rows say");
    assert!(!by_one_origin(&grid, &grid_rows(false)), "premise: some are off their places");
    rig.settle();
    let (strip, grid) = (drawn("FilmThumb::content"), drawn("GridThumb::content"));
    assert!(by_one_origin(&strip, &strip_rows(false)), "the strip's at their places at the end");
    assert!(by_one_origin(&grid, &grid_rows(false)), "the grid's too");

    // A3c (PLAN-A3 section 8, ruling 4): the same with the soft edge on, where the grid's rows are drawn under the
    // title bar and the filmstrip's band too: the rows expected are those the DRAWN band shows (from `under-top` above
    // the dock to `under-bottom` below it), every other assert as above.
    // FALSIFIER (L28, run): in the dock, the Flickable's height without `root.under-top` (the rows under the filmstrip's band
    // are cut): the edge-on grid row.
    let all = numbered_photos(80);
    let rig = SlideRig::new(without(&all, &["HWU_0040"]), "HWU_0041", true, true);
    rig.app.set_stage_under_on(true);
    rig.land(all, "HWU_0041");
    assert!(rig.app.get_stage_under() && rig.app.get_under_top() > 0.0, "premise: the stage is under the bars");
    let drawn = |id: &str| sorted(E::find_by_element_id(&rig.app, id).map(|e| (e.absolute_position().y, e.absolute_position().x)).collect());
    let strip_rows = |moving: bool| sorted(rig.strip.iter().enumerate().map(|(slot, t)| {
        (0.0, rig.app.get_film_offset_px() + slot as f32 * 128.0 + if moving { rig.slid(t.slide_x) } else { 0.0 })
    }).filter(|&(_, x)| x + 120.0 > 0.0 && x < strip_w).collect());
    let grid_rows = |moving: bool| {
        let cols = rig.app.get_grid_cols() as usize;
        let (above, below) = (rig.app.get_under_top(), rig.app.get_under_bottom());
        sorted(rig.grid.iter().enumerate().map(|(slot, t)| {
            let (sx, sy) = if moving { (rig.slid(t.slide_x), rig.slid(t.slide_y)) } else { (0.0, 0.0) };
            (rig.app.get_grid_win_y() + (slot / cols) as f32 * 88.0 + rig.app.get_grid_vp_y() + sy, 8.0 + (slot % cols) as f32 * 128.0 + sx)
        }).filter(|&(y, _)| y + 80.0 > -above && y < rig.app.get_grid_vp_h() + below).collect())
    };
    let (strip, grid) = (drawn("FilmThumb::content"), drawn("GridThumb::content"));
    assert!(by_one_origin(&strip, &strip_rows(true)), "edge on: the strip's thumbs are drawn where their rows say");
    assert!(!by_one_origin(&strip, &strip_rows(false)), "edge on, premise: some are off their places");
    assert!(by_one_origin(&grid, &grid_rows(true)), "edge on: the grid's tiles are drawn where their rows say, under the bars too:\n{grid:?}\n{:?}", grid_rows(true));
    assert!(!by_one_origin(&grid, &grid_rows(false)), "edge on, premise: some are off their places");
    rig.settle();
    let (strip, grid) = (drawn("FilmThumb::content"), drawn("GridThumb::content"));
    assert!(by_one_origin(&strip, &strip_rows(false)), "edge on: the strip's at their places at the end");
    assert!(by_one_origin(&grid, &grid_rows(false)), "edge on: the grid's too");
}

/// R43: "Measure the longest tick during a slide against a normal glide", at 16,000 photos (the owner's
/// "performance first"). The rows are the tick's own steps for the strip and the grid and the slide's clock,
/// in a debug build, so the times are an upper bound on the release build's; the drawing isn't measured (no
/// renderer here). Five photos before HWU_8000 moved, then Undo move: the landing's own extra (reading where
/// the tiles were, `SlideFrom::read`), the landing tick's steps, and the slide's frames, against an arrow's
/// glide on the same strip and grid. The numbers are printed for the record; the bounds are loose on purpose.
///
/// FALSIFIER (L28): build the slide's reading per tile with a pass over the whole list (O(n) per tile in
/// `SlideFrom::read`): the read's bound.
#[test]
fn the_slide_costs_no_more_than_a_glide_at_16000_photos() {
    let all = numbered_photos(16_000);
    let moved: Vec<String> = (7990..7995).map(|i| format!("HWU_{i:04}")).collect();
    let moved: Vec<&str> = moved.iter().map(String::as_str).collect();
    let rig = SlideRig::new(without(&all, &moved), "HWU_8000", true, true);
    // The read alone, as apply_scan does it at this size.
    let identity = crate::photo_open::identity_map(&rig.list.borrow(), &all);
    let t = std::time::Instant::now();
    let from = crate::tile_slide::SlideFrom::read(&identity, all.len(), Some(8000.0), None, &rig.land.film.slide.borrow());
    let read = t.elapsed();
    drop(from);
    // The landing tick: apply_scan's part, then the steps and the clock.
    let old = rig.list.replace(all.clone());
    let kept = rig.land.land(&rig.app, &old, &rig.list.borrow(), all.iter().position(|s| s.name == "HWU_8000").unwrap(), &[]);
    let t = std::time::Instant::now();
    rig.frame(kept.as_ref());
    let landing_steps = t.elapsed();
    assert!(rig.live.get(), "premise: it slides");
    let mut slide_worst = std::time::Duration::ZERO;
    let mut frames = 0;
    while rig.live.get() {
        let t = std::time::Instant::now();
        rig.frame(None);
        slide_worst = slide_worst.max(t.elapsed());
        frames += 1;
    }
    // An arrow's glide on the same strip and grid: the photo on screen moves on by one.
    *rig.land.current.borrow_mut() += 1;
    let mut glide_worst = std::time::Duration::ZERO;
    for _ in 0..frames.max(12) {
        let t = std::time::Instant::now();
        rig.frame(None);
        glide_worst = glide_worst.max(t.elapsed());
    }
    eprintln!(
        "slide cost at 16,000 photos (debug build): read {:.3} ms, landing tick's steps {:.3} ms, slide frame worst {:.3} ms over {frames} frames, glide frame worst {:.3} ms",
        read.as_secs_f64() * 1e3, landing_steps.as_secs_f64() * 1e3, slide_worst.as_secs_f64() * 1e3, glide_worst.as_secs_f64() * 1e3,
    );
    // Wall-clock bounds are judged on the developer PC only (Windows), where these numbers are the record.
    // The Mac build runs on a shared 3-core machine beside other tests, where one frame's worst time is the
    // scheduler's doing; there the run still happens and prints.
    if cfg!(windows) {
        assert!(read < std::time::Duration::from_millis(20), "the read is one pass: {read:?}");
        assert!(slide_worst <= glide_worst.max(std::time::Duration::from_millis(2)) * 3, "a slide's frame costs no more than a glide's: {slide_worst:?} against {glide_worst:?}");
    }
}

/// The blue edge's moment, and one frame past it.
const PAST_THE_MOMENT: u64 = crate::blue_edge::MOMENT.as_millis() as u64;

/// `[left, right, top, bottom]` by photo name, for the asserts.
fn edges(sides: [Option<&str>; 4]) -> [Option<String>; 4] {
    sides.map(|s| s.map(str::to_string))
}

/// An edge that isn't lit.
const DARK: Option<&str> = None;

/// R46. The owner: "if the user already scrolled past the recovered image and it is off the visible filmstrip, the
/// edge of the filmstrip (left or right depending on where it is) should lit up in a blue gradient", and "the grid
/// do get the blue edge (top/bottom instead of left/right as that's how it scrolls)". On HWU_0060 of 100, the strip
/// showing HWU_0056 to HWU_0064 and the grid (three columns) HWU_0051 to HWU_0071, Undo move brings photos back
/// while the person stays (R1). Each surface judges for itself:
/// - 40 back: the strip's left and the grid's top, both going to 40.
/// - 52: the strip's left only, as the grid shows it. 68: the strip's right only.
/// - 75: the strip's right and the grid's bottom.
/// - 58: nothing, since both show it.
/// - 40, 52, 58, 68 and 75 together: each side goes to the nearest photo on its side, 52 and 68 on the strip, 40 and
///   75 on the grid.
///
/// Each twice (L53), the moment let pass between. The grid's tiles slide (commit 11) in the same frames as its edge
/// lights, a cell sideways under an edge that only covers the dock's top 48 px.
///
/// FALSIFIER (L28): swap the strip's two sides (`sides[0]`, `sides[1]`): the 40 row. Judge the grid by the strip's
/// place: the 52 and 68 rows. Take the farthest photo on a side (`found.next()` for `Before`): the together row.
/// The fold forgets the Undo move's photos: every row. Light a photo in view: the 58 row.
#[test]
fn the_blue_edge_lights_the_side_each_photo_came_back_on() {
    let all = numbered_photos(100);
    let rig = SlideRig::new(all.clone(), "HWU_0060", true, true);
    let rounds: [(&[&str], [Option<&str>; 4]); 6] = [
        (&["HWU_0040"], [Some("HWU_0040"), DARK, Some("HWU_0040"), DARK]),
        (&["HWU_0052"], [Some("HWU_0052"), DARK, DARK, DARK]),
        (&["HWU_0068"], [DARK, Some("HWU_0068"), DARK, DARK]),
        (&["HWU_0075"], [DARK, Some("HWU_0075"), DARK, Some("HWU_0075")]),
        (&["HWU_0058"], [DARK; 4]),
        (&["HWU_0040", "HWU_0052", "HWU_0058", "HWU_0068", "HWU_0075"], [Some("HWU_0052"), Some("HWU_0068"), Some("HWU_0040"), Some("HWU_0075")]),
    ];
    for (photos, want) in rounds {
        for _ in 0..2 {
            rig.move_out(photos);
            rig.wait(PAST_THE_MOMENT);
            assert_eq!(rig.sides(), [None, None, None, None], "premise: nothing lit before {photos:?} come back");
            rig.undo_move_back(photos, &all);
            assert_eq!(rig.on(), "HWU_0060", "Undo move never moves you");
            // The premises the rows rest on: what each surface shows.
            assert!(rig.strip_home("HWU_0056").is_some_and(|x| x >= 0.0) && rig.strip_home("HWU_0064").is_some_and(|x| x + 120.0 <= rig.app.get_strip_w()));
            for (photo, shows) in [("HWU_0052", true), ("HWU_0068", true), ("HWU_0058", true), ("HWU_0040", false), ("HWU_0075", false)] {
                assert_eq!(rig.grid_shows(photo), shows, "premise: the grid shows {photo}: {shows}");
            }
            assert_eq!(rig.sides(), edges(want), "{photos:?} back on 60");
            if photos == ["HWU_0040"] {
                assert!(rig.live.get(), "the grid's tiles slide in the frames the edge lights");
            }
        }
    }
}

/// R46: "clicking on the gradient should take them to that image immediately". In the real window: HWU_0040 and
/// HWU_0075 back on HWU_0060, so all four edges are lit. A click on each goes to its photo through `sel-jump`, the
/// grid tile's own click (the strip follows a jump there, and in Compare the focused half takes it), and never to the
/// strip's own click on the tile beneath. Each edge is 48 px deep at its surface's edge, the strip's full height and
/// the dock's full width. Once the moment has passed it isn't mounted, and a click there is the strip's own again.
///
/// FALSIFIER (L28): call `film-clicked` from the left edge: its row. Swap the grid's two targets: their rows. Mount an
/// edge whether or not it's lit (`if true`): the unlit row. Leave the edge's click enabled while it fades: the fading
/// row. Declare the strip's edges before the strip-wide area: the left row.
#[test]
fn a_click_on_a_lit_blue_edge_goes_to_its_photo() {
    use i_slint_backend_testing::ElementHandle as E;
    use i_slint_core::items::PointerEventButton::Left;
    let all = numbered_photos(100);
    let rig = SlideRig::new(without(&all, &["HWU_0040", "HWU_0075"]), "HWU_0060", true, true);
    let jumps = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let strip_clicks = std::rc::Rc::new(std::cell::Cell::new(0));
    { let j = jumps.clone(); rig.app.on_sel_jump(move |idx| j.borrow_mut().push(idx)); }
    { let c = strip_clicks.clone(); rig.app.on_film_clicked(move |_, _| c.set(c.get() + 1)); }
    rig.undo_move_back(&["HWU_0040", "HWU_0075"], &all);
    assert_eq!(rig.sides(), edges([Some("HWU_0040"), Some("HWU_0075"), Some("HWU_0040"), Some("HWU_0075")]));
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(250));
    let place = |photo: &str| all.iter().position(|s| s.name == photo).unwrap() as i32;
    let depth = rig.app.get_blue_edge_depth();
    let win = rig.app.window().size().to_logical(rig.app.window().scale_factor());
    let box_of = |id: &str| {
        let found: Vec<_> = E::find_by_element_id(&rig.app, id).collect();
        assert_eq!(found.len(), 1, "{id} is mounted while it's lit");
        let (p, s) = (found[0].absolute_position(), found[0].size());
        (p.x, p.y, s.width, s.height)
    };
    let dock = E::find_by_element_id(&rig.app, "MainWindow::griddock").next().expect("the grid's dock");
    let (dp, ds) = (dock.absolute_position(), dock.size());
    for (id, want, (x, y, w, h)) in [
        ("MainWindow::edgeleft", place("HWU_0040"), (0.0, win.height - 102.0, depth, 102.0)),
        ("MainWindow::edgeright", place("HWU_0075"), (win.width - depth, win.height - 102.0, depth, 102.0)),
        ("MainWindow::edgetop", place("HWU_0040"), (dp.x, dp.y, ds.width, depth)),
        ("MainWindow::edgebottom", place("HWU_0075"), (dp.x, dp.y + ds.height - depth, ds.width, depth)),
    ] {
        assert_eq!(box_of(id), (x, y, w, h), "{id}: where it's drawn");
        jumps.borrow_mut().clear();
        click(&rig.app, x + w / 2.0, y + h / 2.0, Left);
        assert_eq!(*jumps.borrow(), [want], "{id}: the click goes to its photo");
        assert_eq!(strip_clicks.get(), 0, "{id}: not to the tile beneath");
    }
    // The pointer goes back to the photo and the moment passes. While it fades it has let go of the click, which is
    // the strip's own again.
    hover(&rig.app, 800.0, 300.0);
    assert!(!rig.app.get_blue_edge_hot(), "the pointer left the edges");
    rig.wait(PAST_THE_MOMENT);
    assert_eq!(rig.sides(), [None, None, None, None]);
    assert_eq!(E::find_by_element_id(&rig.app, "MainWindow::edgeleft").count(), 1, "premise: still fading out");
    jumps.borrow_mut().clear();
    click(&rig.app, depth / 2.0, win.height - 51.0, Left);
    assert_eq!((jumps.borrow().len(), strip_clicks.get()), (0, 1), "a fading edge passes the click to the strip");
    // Then nothing is mounted.
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(250));
    for id in ["MainWindow::edgeleft", "MainWindow::edgeright", "MainWindow::edgetop", "MainWindow::edgebottom"] {
        assert_eq!(E::find_by_element_id(&rig.app, id).count(), 0, "{id} isn't mounted when it isn't lit");
    }
    click(&rig.app, depth / 2.0, win.height - 51.0, Left);
    assert_eq!((jumps.borrow().len(), strip_clicks.get()), (0, 2), "the strip's own click on the tile there");
}

/// R46: the edge is for a photo that came back where the person can't see it. One that lands where it can be seen
/// lights nothing, and so does one the landing goes to. On HWU_0060: Undo move of HWU_0058, in both views, lights
/// nothing. Ctrl+Z of HWU_0040 that lands on it (R2: the person hadn't moved on) lights nothing either; the same
/// Ctrl+Z after the person moved on to 60 lights the strip's left and the grid's top. Twice (L53).
///
/// FALSIFIER (L28): light a photo in view (seen counts as `Before`): the 58 row. Dropping `stage.shows` from the
/// landing isn't seen here, as a photo on the stage is at the strip's middle and judged seen at once; the Culling row
/// `a_ctrl_z_after_moving_on_points_the_strip_edge_at_the_photo` catches it (the term matters in Compare, for a photo
/// that goes back into the half without the focus while the strip follows the other).
#[test]
fn a_returned_photo_that_lands_in_view_or_on_the_stage_lights_no_blue_edge() {
    use i_slint_backend_testing::ElementHandle as E;
    let all = numbered_photos(100);
    let rig = SlideRig::new(all.clone(), "HWU_0060", true, true);
    for _ in 0..2 {
        rig.move_out(&["HWU_0058"]);
        rig.undo_move_back(&["HWU_0058"], &all);
        rig.wait(250);
        assert_eq!(rig.sides(), [None, None, None, None], "58 shows on both");
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(250));
        assert_eq!(E::find_by_element_id(&rig.app, "MainWindow::edgeleft").count(), 0, "nothing mounted");
        // Del on 40 (it was on screen), and Ctrl+Z straight away: it lands on 40.
        rig.land(without(&all, &["HWU_0040"]), "HWU_0041");
        rig.recover_back(&["HWU_0040"], &all, "HWU_0040");
        assert_eq!((rig.on().as_str(), rig.sides()), ("HWU_0040", [None, None, None, None]), "the stage shows it");
        // Del again, the person goes on to 60, then Ctrl+Z: they stay, and the edges point at it.
        rig.land(without(&all, &["HWU_0040"]), "HWU_0041");
        rig.land(without(&all, &["HWU_0040"]), "HWU_0060");
        rig.wait(500); // the strip and the grid follow the person to 60
        rig.recover_back(&["HWU_0040"], &all, "HWU_0060");
        assert_eq!(rig.sides(), edges([Some("HWU_0040"), DARK, Some("HWU_0040"), DARK]));
        rig.wait(PAST_THE_MOMENT);
    }
}

/// R46: "the cue goes as soon as it has nothing left to say". HWU_0040 and HWU_0045 back on HWU_0060, the grid open:
/// - the person scrolls the strip left: once 45 shows, the left edge goes to 40; once 40 shows, it goes. The grid,
///   which hasn't moved, still points at 45 and then, scrolled up to show it, at 40, then goes;
/// - back again, and an arrow to 61: everything goes at once (they moved on);
/// - back again and left alone: lit for its moment (3 s), then gone; with the pointer on it, it waits for the pointer
///   to leave;
/// - back while the events panel is open: nothing lights until it closes, then the edge has its whole moment.
///
/// FALSIFIER (L28): never mark a photo seen (`Where::of` never answers `Seen`): the scroll rows. Ignore the stage
/// (`self.stage != Some(stage)` dropped): the arrow row. No moment (`MOMENT` never reached): the time row. Ignore the
/// pointer: the hover row. Light under the panel: the panel row.
#[test]
fn the_blue_edge_goes_once_it_has_nothing_left_to_say() {
    let all = numbered_photos(100);
    let back = ["HWU_0040", "HWU_0045"];
    let rig = SlideRig::new(without(&all, &back), "HWU_0060", true, true);
    let v = &rig.land.view;
    rig.undo_move_back(&back, &all);
    assert_eq!(rig.sides(), edges([Some("HWU_0045"), DARK, Some("HWU_0045"), DARK]), "the nearest on each side");
    v.film_follow.set(false);
    v.film_target.set(49.0);
    rig.wait(400);
    assert_eq!(rig.sides(), edges([Some("HWU_0040"), DARK, Some("HWU_0045"), DARK]), "45 shows on the strip: its left goes to 40");
    v.film_target.set(43.0);
    rig.wait(400);
    assert_eq!(rig.sides(), edges([DARK, DARK, Some("HWU_0045"), DARK]), "40 shows too: the strip has nothing left to say");
    let row_top = |photo: usize| 8.0 + (photo / rig.app.get_grid_cols() as usize) as f32 * 88.0;
    rig.app.set_grid_vp_y(-(row_top(45) - 100.0));
    rig.frame(None);
    assert_eq!(rig.sides(), edges([DARK, DARK, Some("HWU_0040"), DARK]), "the grid shows 45: its top goes to 40");
    rig.app.set_grid_vp_y(-(row_top(40) - 100.0));
    rig.frame(None);
    assert_eq!(rig.sides(), [None, None, None, None], "and then 40");

    // Back again; the person moves on.
    v.film_follow.set(true);
    rig.move_out(&back);
    rig.wait(PAST_THE_MOMENT);
    rig.undo_move_back(&back, &all);
    assert_eq!(rig.sides()[0].as_deref(), Some("HWU_0045"));
    *rig.land.current.borrow_mut() += 1;
    rig.frame(None);
    assert_eq!(rig.sides(), [None, None, None, None], "an arrow ends it at once");
    *rig.land.current.borrow_mut() -= 1;

    // Left alone: its moment, then gone. The pointer on it holds it.
    for hover in [false, true] {
        rig.move_out(&back);
        rig.wait(PAST_THE_MOMENT);
        rig.undo_move_back(&back, &all);
        rig.app.set_blue_edge_hot(hover);
        rig.wait(PAST_THE_MOMENT - 200);
        assert_eq!(rig.sides()[0].as_deref(), Some("HWU_0045"), "still lit just before its moment ends");
        rig.wait(400);
        assert_eq!(rig.sides()[0].is_some(), hover, "after it, only the pointer keeps it (hover: {hover})");
        rig.app.set_blue_edge_hot(false);
        rig.frame(None);
        assert_eq!(rig.sides(), [None, None, None, None], "the pointer leaves, and it goes");
    }

    // The events panel open as it lands: nothing until it closes, and then the whole moment.
    rig.move_out(&back);
    rig.wait(PAST_THE_MOMENT);
    rig.app.set_notif_open(true);
    rig.undo_move_back(&back, &all);
    assert_eq!(rig.sides(), [None, None, None, None], "nothing lights under the panel, from its first frame");
    rig.wait(PAST_THE_MOMENT + 500);
    assert_eq!(rig.sides(), [None, None, None, None], "nothing lights under the panel");
    rig.app.set_notif_open(false);
    rig.frame(None);
    assert_eq!(rig.sides()[0].as_deref(), Some("HWU_0045"), "lit when it closes");
    rig.wait(PAST_THE_MOMENT - 200);
    assert_eq!(rig.sides()[0].as_deref(), Some("HWU_0045"), "for its whole moment");
    rig.wait(400);
    assert_eq!(rig.sides(), [None, None, None, None]);
}

/// R46: a person with "Interface motion" off still gets the cue (the setting turns motion off, not information). The
/// edge is there in full in the frame it lights, with no fade, lasts the same moment, and is gone in one frame. With
/// motion on, the same edge fades in over the edge pills' 0.2 s.
///
/// FALSIFIER (L28): read the reveal with motion off too (`edge-l: self.edge-l-reveal`): the motion-off row. Take
/// motion off as "no cue" (`!motion-ui` in the mount): the same row.
#[test]
fn interface_motion_off_still_shows_the_blue_edge() {
    use i_slint_backend_testing::ElementHandle as E;
    let all = numbered_photos(100);
    for motion in [false, true] {
        let rig = SlideRig::new(without(&all, &["HWU_0040"]), "HWU_0060", true, motion);
        rig.undo_move_back(&["HWU_0040"], &all);
        assert_eq!(rig.sides(), edges([Some("HWU_0040"), DARK, Some("HWU_0040"), DARK]), "motion {motion}: lit");
        let shown = |id: &str| E::find_by_element_id(&rig.app, id).count();
        assert_eq!(shown("MainWindow::edgeleft"), usize::from(!motion), "motion {motion}: shown in full at once only with motion off");
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(100));
        assert_eq!(shown("MainWindow::edgeleft"), 1, "motion {motion}: and with it on, on its way in");
        rig.wait(PAST_THE_MOMENT - 200);
        assert_eq!(rig.sides()[0].as_deref(), Some("HWU_0040"), "motion {motion}: the same moment");
        rig.wait(400);
        assert_eq!(rig.sides(), [None, None, None, None]);
        assert_eq!(shown("MainWindow::edgeleft"), usize::from(motion), "motion {motion}: gone at once only with motion off");
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(250));
        assert_eq!(shown("MainWindow::edgeleft"), 0, "motion {motion}: and with it on, faded out");
    }
}

/// R46: a re-sort or another folder clears it. Lit for HWU_0040 on HWU_0060: a re-sort lands (the order reversed),
/// and the edge goes at once; lit again, a landing that keeps nothing (another folder: `apply_scan` hands `None`)
/// clears it too. A landing that keeps the order (a photo saved beside the others arrives) only carries it through:
/// still pointing at 40, at its new place.
///
/// FALSIFIER (L28): a landing that keeps nothing keeps the edge (`kept` of `None` returns without `end`): the re-sort
/// row. A landing forgets what's lit (`photos.clear()` at every landing): the carry row.
#[test]
fn a_re_sort_or_another_folder_clears_the_blue_edge() {
    let all = numbered_photos(100);
    let rig = SlideRig::new(without(&all, &["HWU_0040"]), "HWU_0060", true, true);
    rig.undo_move_back(&["HWU_0040"], &all);
    assert_eq!(rig.sides()[0].as_deref(), Some("HWU_0040"));
    // A photo another program saved arrives before 40: the edge carries through, to 40 at its new place.
    let mut more = all.clone();
    more.insert(10, landing_photo("HWU_0009b"));
    rig.land(more.clone(), "HWU_0060");
    assert_eq!(rig.sides()[0].as_deref(), Some("HWU_0040"), "carried through a landing that keeps the order");
    let mut reversed = more.clone();
    reversed.reverse();
    rig.land(reversed, "HWU_0060");
    assert_eq!(rig.sides(), [None, None, None, None], "a re-sort clears it");
    // Lit again, then another folder.
    let rig = SlideRig::new(without(&all, &["HWU_0040"]), "HWU_0060", true, true);
    rig.undo_move_back(&["HWU_0040"], &all);
    assert_eq!(rig.sides()[0].as_deref(), Some("HWU_0040"));
    let stage = crate::blue_edge::Stage { current: 60, halves: None };
    rig.land.film.edge.borrow_mut().landed(None, &[], &all, stage);
    rig.frame(None);
    assert_eq!(rig.sides(), [None, None, None, None], "another folder clears it");
}

/// R46: "The edge is for a photo the person brought back." A photo another program saved (the refresh on coming back
/// will bring these) arrives at a reread: it fades in (commit 11), and no edge points at it, far off the strip or
/// not. Then a Ctrl+Z after moving on brings HWU_0040 back, and only 40 lights. The only source is
/// `FileHistory::brought_back`, which only a Recover's or an Undo move's report fills
/// (`the_blue_edge_is_read_at_the_landing_and_judged_after_the_grid` pins that nothing else writes it).
///
/// FALSIFIER (L28): light every photo a landing adds (the arrivals of the landing's map in place of `brought`):
/// the first row.
#[test]
fn a_photo_nobody_brought_back_lights_no_blue_edge() {
    let all = numbered_photos(100);
    for saved in ["HWU_0030", "HWU_0090", "HWU_0059"] {
        let rig = SlideRig::new(without(&all, &[saved, "HWU_0040"]), "HWU_0060", true, true);
        let with_saved = rig.with_back(&[saved], &all);
        rig.land(with_saved, "HWU_0060");
        rig.wait(100);
        assert_eq!(rig.sides(), [None, None, None, None], "{saved}, saved by another program, lights nothing");
        rig.recover_back(&["HWU_0040"], &all, "HWU_0060");
        assert_eq!(rig.sides(), edges([Some("HWU_0040"), DARK, Some("HWU_0040"), DARK]), "40, brought back, lights");
    }
}

// ── B3 (18 November 2026): the filmstrip's folder divider (Figma card 1105:377, option C). A tile whose
// `divider-before` is true has, in the gap before it, a 1 px line as tall as the tile (its left edge 4 px left of the
// tile's) and the folder's name just above the tile (its box 12 px high, its left edge 1 px right of the tile's, its
// top 14 px above the tile's top), one line, at most 115 px wide. Both follow the tile's slide and fade. The line is
// `FilmDivider` inside the strip; the name is `FilmDividerName` in the strip's name band `fsnames`.

/// The divider rig: three tiles at `offset`, the middle one (index 1) after a divider named `name`, its slide `slide`.
fn divider_rig(offset: f32, name: &str, slide: f32) -> ui::MainWindow {
    let app = boot();
    app.set_empty_state(false);
    app.set_immersive(false);
    app.set_film_visible(true);
    let row = |id: i32, divider: bool| ui::FilmItem {
        idx: id,
        badge: "JPG".into(),
        divider_before: divider,
        divider_name: if divider { name.into() } else { slint::SharedString::default() },
        slide_x: if divider { slide } else { 0.0 },
        ..Default::default()
    };
    app.set_film(slint::ModelRc::new(slint::VecModel::from(vec![row(0, false), row(1, true), row(2, false)])));
    app.set_tile_slide_k(1.0);
    app.set_film_offset_px(offset);
    app
}

/// FALSIFIER: draw no divider (remove the `FilmDivider` and `FilmDividerName` repeaters from `main_window.slint`): no
/// line and no name are found. Point 7 (one device column at 100 %): drop `Theme.on-px` from the line's `x` in
/// `FilmDivider` and the line at a fractional strip offset is not on a whole pixel.
#[test]
fn the_film_divider_stands_in_the_gap_before_its_tile_with_the_folders_name_above() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = divider_rig(100.0, "EOS R5 II", 0.0);
    let tiles = divider_tiles(&app, "FilmThumb::slide");
    assert_eq!(tiles.len(), 3, "three tiles drawn");
    let (tx, ty, _, th) = tiles[1];
    assert_eq!(th, 80.0, "a tile is 80 px high");
    let line = E::find_by_element_id(&app, "FilmDivider::line").next().expect("the divider's line is drawn");
    assert_eq!(divider_rect(&line), (tx - 4.0, ty, 1.0, th), "the line: 1 px wide, as tall as the tile, 4 px left of it");
    let name = E::find_by_element_id(&app, "FilmDividerName::name").next().expect("the divider's name is drawn");
    assert_eq!(name.accessible_label().unwrap_or_default().as_str(), "EOS R5 II");
    let (nx, ny, nw, nh) = divider_rect(&name);
    assert_eq!((nx, ny, nh), (tx + 1.0, ty - 14.0, 12.0), "the name's box: 1 px right of the tile, its top 14 px above, 12 px high");
    assert!(nw > 0.0 && nw < 115.0, "a short name's box hugs it ({nw})");
    // Point 7: at a fractional strip offset the line still covers one whole device column at 100 %.
    app.set_film_offset_px(100.3);
    let tx = divider_tiles(&app, "FilmThumb::slide")[1].0;
    let lx = divider_rect(&E::find_by_element_id(&app, "FilmDivider::line").next().unwrap()).0;
    assert!(lx.fract() == 0.0 && (lx - (tx - 4.0)).abs() <= 0.5, "the line on a whole pixel next to its tile: {lx} for the tile at {tx}");
}

/// FALSIFIER: draw the divider for every tile (`FilmDivider`'s `shown` bound to `true` in `main_window.slint`): the two
/// tiles without the flag get a line and a name too.
#[test]
fn a_film_tile_without_the_divider_flag_has_no_line_and_no_name() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = divider_rig(100.0, "EOS R5 II", 0.0);
    assert_eq!(divider_tiles(&app, "FilmThumb::slide").len(), 3);
    assert_eq!(E::find_by_element_id(&app, "FilmDivider::line").count(), 1, "one line: only the flagged tile's");
    assert_eq!(E::find_by_element_id(&app, "FilmDividerName::name").count(), 1, "one name: only the flagged tile's");
}

/// FALSIFIER: drop the name's width limit (`width: min(self.preferred-width, 115px)` -> `self.preferred-width` in
/// `FilmDividerName`): a long name's box runs past 115 px.
#[test]
fn a_long_film_divider_name_is_at_most_115_px_wide_and_elided() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = divider_rig(100.0, "A folder name far too long to fit in the strip's gap", 0.0);
    let name = E::find_by_element_id(&app, "FilmDividerName::name").next().expect("the divider's name is drawn");
    assert_eq!(divider_rect(&name).2, 115.0, "a long name's box is 115 px wide");
}

/// FALSIFIER: place the divider from the layout's start without the slide (drop `+ root.slid(item.slide-x)` from the
/// `FilmDivider`'s and the `FilmDividerName`'s `x` in `main_window.slint`): the line and the name stay where the tile was.
#[test]
fn the_film_divider_follows_its_tiles_slide() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = divider_rig(100.0, "EOS R5 II", 40.0);
    let boxes = divider_tiles(&app, "FilmThumb::slide");
    let slots: Vec<f32> = boxes.iter().map(|b| b.0).collect();
    assert_eq!(slots[1], 100.0 + 128.0 + 40.0, "the tile's picture slid 40 px");
    let line = divider_rect(&E::find_by_element_id(&app, "FilmDivider::line").next().expect("the line"));
    let name = divider_rect(&E::find_by_element_id(&app, "FilmDividerName::name").next().expect("the name"));
    assert_eq!((line.0, name.0), (slots[1] - 4.0, slots[1] + 1.0), "the line and the name slide with the tile");
}

/// The main session's ruling on the strip's clip (ANSWER-B3-film-divider.md): the name's box starts 3 px above the
/// strip, so it is drawn whole, once, in its own clipped band `fsnames` (3 px above the strip down to the tiles' top),
/// which follows the strip's place, width and opacity. The rig checks the band's box and that the name's box lies
/// inside it.
/// FALSIFIER: start `fsnames` at the strip's top instead of 3 px above it: "the band: the strip's x and width, 3 px
/// above it down to the tiles' top".
#[test]
fn the_film_divider_name_is_drawn_whole_in_its_own_band_above_the_strip() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = divider_rig(100.0, "EOS R5 II", 0.0);
    let one = |id: &str| divider_rect(&E::find_by_element_id(&app, id).next().unwrap_or_else(|| panic!("{id} is mounted")));
    let (strip, band, name) = (one("MainWindow::fsinner"), one("MainWindow::fsnames"), one("FilmDividerName::name"));
    let tile = divider_tiles(&app, "FilmThumb::slide")[1];
    assert_eq!((band.0, band.1, band.2, band.3), (strip.0, strip.1 - 3.0, strip.2, tile.1 - (strip.1 - 3.0)), "the band: the strip's x and width, 3 px above it down to the tiles' top");
    assert!(name.1 < strip.1, "the name's top lies above the strip's top ({} < {})", name.1, strip.1);
    assert!(name.1 >= band.1 && name.1 + name.3 <= band.1 + band.3, "the name's box lies wholly inside the band");
}

/// B2 (Codex review 61): IN LEGACY BLUR THE FILMSTRIP'S FOLDER DIVIDER AND ITS NAME STAND WHERE THEY STOOD AT `39ac9a8f`
/// AT EVERY SCALE: the line's top 11 px under the strip's top (`film-tile-top`), the name band 3 px above the strip's
/// top, 14 px high. Only the thumbnails keep the approved whole-pixel standing (`fsinner.tile-y`). At 150 % in an 800 px
/// high window the strip's top is at 698 and the tiles' design top (709) is half a real pixel, so the thumbnails move to
/// 709.33 while, in legacy blur, the line stays at 709 and the band at 695. With the new glass the line and the band
/// follow the thumbnails, as before.
///
/// FALSIFIER (run red before the fix): main_window.slint: the `FilmDivider` repeater's `y: fsinner.tile-y` and
/// `fsnames`'s `y: fsinner.y + fsinner.tile-y - 14px` in both looks (the line and the band move with the thumbnails).
#[test]
fn in_legacy_blur_the_film_divider_and_its_name_keep_their_place_at_a_fractional_scale() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = divider_rig(100.0, "EOS R5 II", 0.0);
    app.set_win_sf(1.5);
    app.global::<ui::Theme>().set_device_scale(1.5);
    hover(&app, 600.0, 300.0);
    let one = |id: &str| divider_rect(&E::find_by_element_id(&app, id).next().unwrap_or_else(|| panic!("{id} is mounted")));
    let places = || (one("MainWindow::fsinner"), divider_tiles(&app, "FilmThumb::slide")[1], one("FilmDivider::line"),
        one("MainWindow::fsnames"), one("FilmDividerName::name"));
    assert!(!app.get_glass_on(), "legacy blur");
    let (strip, tile, line, band, name) = places();
    // The case is the fractional one: the design top is half a real pixel, the thumbnail stands on a whole one.
    assert_eq!(((strip.1 + 11.0) * 1.5).fract(), 0.5, "the tiles' design top is half a real pixel (strip top {})", strip.1);
    assert!((tile.1 * 1.5 - (tile.1 * 1.5).round()).abs() < 0.001 && (tile.1 - (strip.1 + 11.0)).abs() > 0.3,
        "the thumbnail keeps its whole-pixel standing: {} for a design top of {}", tile.1, strip.1 + 11.0);
    assert_eq!((line.1, line.3), (strip.1 + 11.0, 80.0), "legacy blur: the line's top 11 px under the strip's top, as at 39ac9a8f");
    assert_eq!((band.1, band.3), (strip.1 - 3.0, 14.0), "legacy blur: the name band 3 px above the strip's top, 14 px high");
    assert_eq!(name.1, strip.1 - 3.0, "legacy blur: the name's top with it");
    // The new glass: the line and the band follow the thumbnails' whole-pixel top.
    app.set_glass_on(true);
    hover(&app, 600.0, 301.0);
    let (_, tile, line, band, name) = places();
    assert!((line.1 - tile.1).abs() < 0.001 && (band.1 - (tile.1 - 14.0)).abs() < 0.001 && (name.1 - band.1).abs() < 0.001,
        "the new glass: line {} and band {} follow the thumbnail's top {}", line.1, band.1, tile.1);
    app.set_glass_on(false);
}

/// COMPARE OF TWO PHOTOS FAR APART, WAY 2 (the owner, 3 December 2026: "way 2 as recommended for now"): the photo view's
/// list holds the two halves' own stretches, places 0 to 19 around A and 20 to 39 around B (`library_open::seam` 20).
/// The filmstrip and the grid show only the stretch of the half on screen and end there, as any stretch ends: on A
/// (place 10) the strip, scrolled as far on as it goes, stops at A's stretch's end and builds no tile of B's, and the
/// grid's rows hold A's stretch alone; on B (Tab: place 30) only B's stretch. The strip's scroll bar spans the stretch.
///
/// FALSIFIER (run red once): `library_open::shown_span` giving the whole list (`None => 0..len` for every case): the
/// strip runs on into B's stretch and the grid holds its tiles.
#[test]
fn a_far_compare_shows_only_the_stretch_of_the_half_on_screen() {
    use slint::Model;
    use std::cell::{Cell, RefCell};
    use std::time::Instant;
    let app = boot();
    let list = numbered_photos(40);
    crate::library_open::install_context(true, std::sync::Arc::new(list.clone()),
        std::sync::Arc::new(crate::identity::ShotIndex::first(40)));
    crate::library_open::set_seam(Some(20));
    let names = |model: &slint::VecModel<ui::FilmItem>| -> Vec<usize> {
        (0..model.row_count()).filter_map(|i| model.row_data(i))
            .filter_map(|t| t.name.strip_prefix("HWU_").and_then(|n| n.parse().ok())).collect()
    };
    // The strip, scrolled freely toward the other half as far as it goes.
    let strip = |c: usize, toward: f32| {
        let plan = crate::support::plan_from_shots(&list);
        let film = crate::film::Film::new();
        let (tx, _rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
        let cache = RefCell::new(crate::tick::FastCache::default());
        let (ratings, marks) = (RefCell::new(vec![0i32; 40]), RefCell::new(vec![0u8; 40]));
        let rot = crate::support::RotState::new(false);
        let model = slint::VecModel::<ui::FilmItem>::default();
        let now = Instant::now();
        let (last_tick, pos, base) = (Cell::new(now), Cell::new(c as f32), Cell::new(0i64));
        let (dragging, follow, target) = (Cell::new(false), Cell::new(false), Cell::new(toward));
        let (thumb_gen, sel_gen, select_gen, fast_gen) = (Cell::new(0u64), Cell::new(0u64), Cell::new(0u64), Cell::new(0u64));
        let select = RefCell::new(crate::support::SelectSet::default());
        let last_key = RefCell::new((i64::MIN, 0u64, 0usize, 0usize, 0u64, 0u64, 0u64));
        let clamp = Cell::new((0.0f32, f32::MAX));
        for k in 1..200u64 {
            crate::filmstrip::step_filmstrip(
                &app, c, 40, now + std::time::Duration::from_millis(16 * k), &last_tick, 0, &list, &plan, &cache, &film, &thumb_gen, &tx, &fast_gen,
                &ratings, &marks, &sel_gen, &select, &select_gen, &pos, &base, &dragging, &follow,
                &target, &clamp, &last_key, &model, &rot, crate::support::ThumbScope::Nearby,
            );
        }
        let vis_half = app.get_strip_w() / 256.0;
        (names(&model), clamp.get(), pos.get(), vis_half, app.get_film_vis_frac())
    };
    let (tiles, (lo, hi), pos, vis_half, vis) = strip(10, 39.0);
    assert!(tiles.iter().all(|&i| i < 20), "on A the strip builds A's stretch only: {tiles:?}");
    assert!(tiles.contains(&19), "it reaches the stretch's end: {tiles:?}");
    assert!((hi - (20.0 - vis_half)).abs() < 0.01 && (pos - hi).abs() < 0.01, "its far end is the stretch's ({lo}, {hi}, at {pos})");
    assert!((vis - (2.0 * vis_half / 20.0).min(1.0)).abs() < 1e-4, "the scroll bar spans the stretch ({vis})");
    let (tiles, (lo, _), pos, vis_half, _) = strip(30, 0.0);
    assert!(tiles.iter().all(|&i| i >= 20), "on B, B's stretch only: {tiles:?}");
    assert!((lo - (20.0 + vis_half - 1.0)).abs() < 0.01 && (pos - lo).abs() < 0.01, "its near end is B's stretch's start ({lo}, at {pos})");
    // The grid: three columns of 20 photos, seven rows, A's alone; then B's alone.
    let generation = 7;
    let grid = GridRig::open(&app, &list, 10, generation);
    let rows = 20usize.div_ceil(3) as f32;
    assert!((app.get_grid_virtual_h() - (crate::folder_grid::GRID_PAD + rows * crate::tick::GRID_ROW_PITCH)).abs() < 0.01,
        "the grid's rows are A's stretch's");
    let held = names(&grid.grid_model);
    assert!(held.iter().all(|&i| i < 20) && held.contains(&0) && held.contains(&19), "on A the grid holds A's stretch: {held:?}");
    grid.step(&app, &list, 30, generation);
    let held = names(&grid.grid_model);
    assert!(held.iter().all(|&i| i >= 20) && held.contains(&30), "on B the grid holds B's stretch: {held:?}");
    crate::library_open::install_context(false, std::sync::Arc::new(Vec::new()), std::sync::Arc::new(crate::identity::ShotIndex::default()));
}

/// Without compensating for late names, the photo a user has scrolled to
/// moves down when the Previous folder button arrives.
#[test]
fn sibling_controls_keep_scrolled_grid_in_place_as_names_arrive() {
    let app = boot();
    let list = numbered_photos(120);
    let grid = GridRig::open(&app, &list, 1, 4);
    app.set_grid_vp_y(-1069.);
    grid.step(&app, &list, 1, 4);
    let y = grid.tile_y(&app, "HWU_0036").unwrap();
    let height = app.get_grid_virtual_h();
    app.set_next_folder(true);
    for offer in [true, false] {
        app.set_previous_folder(offer);
        grid.step(&app, &list, 1, 4);
        assert_eq!(grid.tile_y(&app, "HWU_0036"), Some(y));
        let before = if offer { 40. } else { 0. };
        assert_eq!(app.get_grid_vp_y(), -1069. - before);
        assert_eq!(app.get_grid_virtual_h(), height + before + 40.);
    }
    grid.step(&app, &list, 119, 4);
    assert_eq!(app.get_grid_vp_y(), app.get_grid_vp_h() - height - 40.);
    app.set_next_folder(false);
    grid.step(&app, &list, 119, 4);
    assert_eq!(app.get_grid_vp_y(), app.get_grid_vp_h() - height);
}

#[test]
fn sibling_controls_recheck_hover_and_keep_the_same_photo_during_delete_and_undo() {
    use crate::tile_window_tests::{hovered_tiles, rest_pointer, tile_middle};
    let all = numbered_photos(120);
    let rig = SlideRig::new(all.clone(), "HWU_0001", true, true);
    let app = &rig.app;
    let (x, y) = tile_middle(app, &rig.grid, 1);
    rest_pointer(app, (x, y - 24.));
    assert_eq!(hovered_tiles(app, &rig.grid), vec![1]);
    app.set_previous_folder(true);
    app.set_next_folder(true);
    rig.frame(None);
    assert_eq!(app.get_grid_vp_y(), 0.);
    crate::test_rig::frame(app);
    // Allow the old tile's normal 120 ms hover release to finish.
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(150));
    assert!(hovered_tiles(app, &rig.grid).is_empty(), "Previous is under the pointer now");
    crate::tile_rows::note_pointer(None);

    // Five pixels into row 12, with both folder buttons present.
    app.set_grid_vp_y(-1109.);
    rig.frame(None);
    let before = rig.drawn();
    // Remove a full row above the grid and one visible photo so the grid actually slides.
    rig.land(without(&all, &["HWU_0020", "HWU_0021", "HWU_0022", "HWU_0040"]), "HWU_0001");
    assert!(rig.live.get());
    assert_nothing_jumped("delete", &before, &rig);
    rig.settle();
    assert_eq!(rig.grid_home("HWU_0036").unwrap().1, -5.);
    let before = rig.drawn();
    rig.land(all, "HWU_0001");
    assert!(rig.live.get());
    assert_nothing_jumped("undo", &before, &rig);
    rig.settle();
    assert_eq!(rig.grid_home("HWU_0036").unwrap().1, -5.);
}

#[test]
fn sibling_controls_leave_the_photo_rows_and_loading_rows_intact() {
    use slint::Model;
    let app = boot();
    let list = numbered_photos(6);
    app.set_previous_folder(true);
    app.set_next_folder(true);
    let grid = GridRig::open(&app, &list, 0, 4);
    assert_eq!(grid.tile_y(&app, "HWU_0000"), Some(48.));
    assert_eq!(grid.grid_model.row_count(), 6);
    assert_eq!(app.get_grid_virtual_h(), 8. + 2. * 88. + 2. * 40.);
    app.set_previous_folder(false);
    app.set_next_folder(false);
    app.set_opening_photo(true);
    app.set_opening_before(true);
    app.set_opening_after(true);
    grid.step(&app, &list, 0, 5);
    assert_eq!(grid.tile_y(&app, "HWU_0000"), Some(96.));
    assert_eq!(grid.grid_model.row_count(), 12);
    assert_eq!(app.get_grid_virtual_h(), 8. + 4. * 88.);
    for i in [0, 1, 2, 9, 10, 11] { assert!(grid.grid_model.row_data(i).unwrap().pending); }
}

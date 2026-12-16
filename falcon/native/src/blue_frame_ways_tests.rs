//! THE CURRENT PHOTO'S BLUE FRAME, TWO WAYS (Settings, DEVELOPER, "Filmstrip: blue frame on a step" and "Grid: blue
//! frame on a step"; a trial for the owner, 1 December 2026: "keep both the fade and instant under a dev mode switch,
//! fade on by default and let me decide when the test build comes out").
//!
//! "Fade" is the tile's own 120 ms fade, once, on the photo whose state changed (`tile_window_tests.rs`, the parent of
//! this file, whose lists these rows use). "At once" shows and removes the current photo's blue frame with no fade.
//!
//! How a row reads a frame without a renderer: on the glass side a tile mounts its frame's own box (`frameover`) only
//! while the frame's colour is not clear, and that box stands one pixel inside the tile only while the colour is opaque
//! (`FilmThumb.under`, `fading`, `frameover.inset`; the same in `GridThumb`). So "no box" is no frame, "a box as large
//! as the tile" is a frame part-way through its fade, and "a box one pixel inside" is the frame at full strength.
use super::*;
use i_slint_backend_testing::ElementHandle as E;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Frame {
    None,
    Part,
    Full,
}

/// The frame of every tile of `kind` (`"FilmThumb"`, `"GridThumb"`) that is whole on screen, by its photo, in the
/// photos' order. A tile is known by the number it shows (its badge's text is the row's `number`): the rig finds only
/// what is in view, so a tile's place among those found says nothing about its row. A tile cut by the list's edge, its
/// number out of view, is left out, and must carry no frame (the rows keep the current photo well inside).
pub(super) fn frames(app: &ui::MainWindow, kind: &str, model: &slint::VecModel<ui::FilmItem>) -> Vec<(i32, Frame)> {
    crate::test_rig::frame(app);
    let photo_of: std::collections::HashMap<String, i32> = model.iter().map(|t| (t.number.to_string(), t.idx)).collect();
    assert_eq!(photo_of.len(), model.row_count(), "{kind}: every row shows its own number");
    let mut found: Vec<(i32, Frame)> = E::find_by_element_type_name(app, kind)
        .filter_map(|tile| {
            let photo = tile
                .query_descendants()
                .match_type_name("Text")
                .find_all()
                .iter()
                .find_map(|t| t.accessible_label().and_then(|l| photo_of.get(l.as_str()).copied()));
            let (t, boxes) = (crate::test_rig::rect(&tile), tile.query_descendants().match_id(format!("{kind}::frameover")).find_all());
            assert!(boxes.len() <= 1, "{kind}: one frame box at most");
            let frame = match boxes.first().map(crate::test_rig::rect) {
                None => Frame::None,
                Some(b) if b.2 < t.2 - 0.5 => Frame::Full,
                Some(_) => Frame::Part,
            };
            assert!(photo.is_some() || frame == Frame::None, "{kind}: a tile cut by the edge carries a frame");
            photo.map(|photo| (photo, frame))
        })
        .collect();
    assert!(found.len() >= 9, "{kind}: the tiles in view were found ({})", found.len());
    found.sort_by_key(|(photo, _)| *photo);
    found
}

/// The photos that carry any frame, with it.
pub(super) fn framed(app: &ui::MainWindow, kind: &str, model: &slint::VecModel<ui::FilmItem>) -> Vec<(i32, Frame)> {
    frames(app, kind, model).into_iter().filter(|(_, f)| *f != Frame::None).collect()
}

pub(super) fn pass(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

/// A list on the glass side, on photo 200 of 400 with no mark and nothing chosen, settled: the strip, or the grid dock.
fn settled(grid: bool) -> Lists {
    let l = Lists::new(OWNER.0, OWNER.1, 400, 200);
    l.app.set_stage_under_on(true);
    assert!(l.app.get_stage_under(), "the tiles are on the glass side");
    if grid {
        l.app.set_grid_open(true);
        crate::test_rig::hover(&l.app, OWNER.0 * 0.6, OWNER.1 * 0.4);
        if l.app.get_grid_vp_h() <= 0.0 {
            l.app.set_grid_vp_h(OWNER.1 - 44.0 - 102.0);
        }
    }
    for _ in 0..2 {
        l.tick(grid);
    }
    crate::test_rig::frame(&l.app);
    pass(400);
    l
}

impl Lists {
    /// One tick of the list, and for the strip the picture drawn right after it.
    fn tick(&self, grid: bool) {
        if grid {
            self.grid_tick();
        } else {
            self.strip_frame();
        }
    }

    /// A step to the next photo, and the first tick and picture after it. No time has passed for a fade.
    fn step(&self, grid: bool) -> i32 {
        self.c.set(self.c.get() + 1);
        self.app.set_cur_idx(self.c.get() as i32);
        self.tick(grid);
        self.c.get() as i32
    }

    fn frames_now(&self, grid: bool) -> Vec<(i32, Frame)> {
        if grid { framed(&self.app, "GridThumb", &self.grid) } else { framed(&self.app, "FilmThumb", &self.strip) }
    }
}

fn set_way(l: &Lists, grid: bool, way: i32) {
    if grid {
        l.app.set_grid_frame_way(way);
    } else {
        l.app.set_strip_frame_way(way);
    }
}

/// "AT ONCE": AFTER ONE STEP THE NEW PHOTO'S BLUE FRAME IS AT FULL STRENGTH IN THE FIRST PICTURE AND THE OLD PHOTO'S IS
/// GONE; WHILE AN ARROW KEY IS HELD IT IS FULL IN EVERY PICTURE, WITH NOTHING BEHIND. In the filmstrip and in the grid
/// dock, each by its own row of Settings (a row of this file for each).
///
/// And "Fade", the default, in the same lists, so the reading itself is proven: the first picture after a step still
/// has the old photo's frame whole and none on the new photo, a sixtieth of a second later both are part-way, and after
/// the fade's 120 ms the new one is whole and the old one gone.
///
/// A held key: a step every second tick (32 ms), the default speed's rhythm (`navigation.rs`, `step_scrub_advance`).
///
/// FALSIFIERS (each seen red): `frame-at-once: false` at the strip's tiles in main_window.slint (the filmstrip's row
/// reddens at "the first picture": the old photo's frame, whole, and none on the new); the same at the grid's tiles
/// (the grid's row); `root.frame-fade` for `root.frame-base` in `GridThumb.frame-c` (the old photo's frame fades
/// behind the new one's: the grid's "first picture" shows two). And the first form of the two ways, seen red by this
/// row's own first run: one fading colour that left "current" out only while the row said "At once", under a `?:`.
/// Its fade from blue did not run while the blue frame hid it, and ran late, on the old photo, at the first step after
/// the row was flipped.
#[test]
fn at_once_the_filmstrips_blue_frame_is_whole_on_the_new_photo_in_the_first_picture_and_gone_from_the_old() {
    at_once(false);
}

/// The same in the grid dock, by its own row of Settings.
#[test]
fn at_once_the_grids_blue_frame_is_whole_on_the_new_photo_in_the_first_picture_and_gone_from_the_old() {
    at_once(true);
}

fn at_once(grid: bool) {
    let what = if grid { "grid" } else { "filmstrip" };
    let l = settled(grid);
    assert_eq!(l.app.get_strip_frame_way(), 0, "a fresh window: Fade");
    assert_eq!(l.app.get_grid_frame_way(), 0, "a fresh window: Fade");
    assert_eq!(l.frames_now(grid), [(200, Frame::Full)], "{what}: at rest, the current photo's frame and no other");

    // Fade: the tile's own fade, once.
    let now = l.step(grid);
    assert_eq!(l.frames_now(grid), [(200, Frame::Full)], "{what}, Fade: the first picture, nothing has faded yet");
    pass(16);
    l.tick(grid);
    assert_eq!(l.frames_now(grid), [(200, Frame::Part), (now, Frame::Part)], "{what}, Fade: both part-way at 16 ms");
    for _ in 0..10 {
        pass(16);
        l.tick(grid);
    }
    assert_eq!(l.frames_now(grid), [(now, Frame::Full)], "{what}, Fade: over after 120 ms");

    // At once: one step.
    set_way(&l, grid, 1);
    assert_eq!(l.frames_now(grid), [(now, Frame::Full)], "{what}: the row changes nothing at rest");
    let now = l.step(grid);
    assert_eq!(l.frames_now(grid), [(now, Frame::Full)], "{what}, At once: the first picture");
    for picture in 0..12 {
        pass(16);
        l.tick(grid);
        assert_eq!(l.frames_now(grid), [(now, Frame::Full)], "{what}, At once: picture {picture} of the glide");
    }

    // At once: a held key.
    for held in 0..12 {
        let now = l.step(grid);
        assert_eq!(l.frames_now(grid), [(now, Frame::Full)], "{what}, At once, held step {held}: the step's picture");
        pass(16);
        l.tick(grid);
        assert_eq!(l.frames_now(grid), [(now, Frame::Full)], "{what}, At once, held step {held}: the picture between");
        pass(16);
    }
}

/// THE TWO ROWS ARE READ LIVE, AND EACH RULES ITS OWN LIST: a row flipped while the app runs shows at once, in the
/// middle of a fade too, and the next step is drawn its way; flipped back, the next step fades again. The filmstrip's
/// row leaves the grid's frame alone and the grid's row the filmstrip's.
///
/// FALSIFIERS (each seen red): `root.grid-frame-way == 1` at the strip's tiles in main_window.slint (the filmstrip
/// follows the grid's row: "its own row says Fade"); `frame-at-once: false` at the strip's tiles, and at the grid's
/// (the flip shows nothing: "At once, from this picture on").
#[test]
fn the_filmstrips_blue_frame_row_is_read_live_and_rules_only_the_filmstrip() {
    read_live(false);
}

/// The same for the grid dock's row.
#[test]
fn the_grids_blue_frame_row_is_read_live_and_rules_only_the_grid() {
    read_live(true);
}

fn read_live(grid: bool) {
    let what = if grid { "grid" } else { "filmstrip" };
    let l = settled(grid);
    // The other list's row does nothing here.
    set_way(&l, !grid, 1);
    let now = l.step(grid);
    assert_eq!(l.frames_now(grid), [(now - 1, Frame::Full)], "{what}: its own row says Fade");
    pass(16);
    l.tick(grid);
    assert_eq!(l.frames_now(grid), [(now - 1, Frame::Part), (now, Frame::Part)], "{what}: fading");
    // Flipped in the middle of the fade.
    set_way(&l, grid, 1);
    assert_eq!(l.frames_now(grid), [(now, Frame::Full)], "{what}: At once, from this picture on");
    let now = l.step(grid);
    assert_eq!(l.frames_now(grid), [(now, Frame::Full)], "{what}: the next step, at once");
    // And back.
    pass(400);
    set_way(&l, grid, 0);
    pass(400);
    assert_eq!(l.frames_now(grid), [(now, Frame::Full)], "{what}: Fade again, at rest");
    let now = l.step(grid);
    assert_eq!(l.frames_now(grid), [(now - 1, Frame::Full)], "{what}: Fade again, the first picture");
    pass(16);
    l.tick(grid);
    assert_eq!(l.frames_now(grid), [(now - 1, Frame::Part), (now, Frame::Part)], "{what}: Fade again, fading");
}

/// THE TWO ROWS ARE SAVED WITH THE SETTINGS AND START ON "FADE": a settings file without the keys and a new install
/// read Fade; both values load and save; a value out of range reads Fade.
///
/// FALSIFIERS (each seen red): `strip_frame_way: 1` in `impl Default for Settings` ("a file without the keys");
/// `else { 1 }` for the grid's row in `apply_library_settings` ("out of range").
#[test]
fn the_blue_frames_rows_are_saved_and_start_on_fade() {
    let old: crate::support::Settings = serde_json::from_str("{}").unwrap();
    assert_eq!((old.strip_frame_way, old.grid_frame_way), (0, 0), "a file without the keys: Fade");
    let fresh = crate::support::Settings::default();
    assert_eq!((fresh.strip_frame_way, fresh.grid_frame_way), (0, 0), "a new install: Fade");
    for (strip, grid) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let saved = serde_json::to_string(&crate::support::Settings { strip_frame_way: strip, grid_frame_way: grid, ..old.clone() }).unwrap();
        let back: crate::support::Settings = serde_json::from_str(&saved).unwrap();
        let app = crate::test_rig::boot(1200.0, 800.0);
        crate::apply_library_settings(&app, &back);
        assert_eq!((app.get_strip_frame_way(), app.get_grid_frame_way()), (strip, grid), "the values load");
        let again = crate::support::build_settings(
            &app, true, true, &std::collections::HashMap::new(), "", "", &[], &[], "name.asc", &[], &[], &std::collections::BTreeMap::new(), false, crate::support::INFO_VIEW_STANDARD,
        );
        assert_eq!((again.strip_frame_way, again.grid_frame_way), (strip, grid), "and are saved from the window");
    }
    for bad in [2, -1] {
        let app = crate::test_rig::boot(1200.0, 800.0);
        crate::apply_library_settings(&app, &crate::support::Settings { strip_frame_way: bad, grid_frame_way: bad, ..old.clone() });
        assert_eq!((app.get_strip_frame_way(), app.get_grid_frame_way()), (0, 0), "{bad} is out of range: Fade");
    }
}

//! THE REVIEW PANEL'S TILE, WIRED ONCE (the clean-up's step 1.7, part B (b), 23 November 2026): every tile of the
//! panel's list is a `ReviewTile` (`ui/review_tile.slint`) that reports each act as one `TileEvent`, and the window's
//! `review-tile-event` decides it, for the photo view's panel and for the panel over the Library. These rows drive
//! the real tiles with the pointer and read what each act did to the window: the property written or the callback
//! invoked, with its arguments, on the row's FIRST tile and on its SECOND (each mount).
//!
//! WHAT OTHER ROWS ALREADY HOLD (not written twice here):
//! - photo view, hover and the press flag: `tipgeom_review_tests.rs` `a_review_tile_reports_hover_from_every_surface_it_owns`,
//!   `leaving_tile_a_for_tile_b_never_clears_b`, `a_press_on_a_tile_raises_the_flag_and_cannot_re_arm_until_the_pointer_leaves`;
//! - photo view, the flag badge (`sel-toggle-flag(idx, false)`): `a_review_tiles_badges_are_single_photo_whatever_is_selected`;
//! - photo view, a drag to Compare tells the publish gate: `drag_gate_tests.rs` `a_drag_to_compare_tells_the_gate_while_it_is_live`;
//! - over the Library, a plain click and a double click: `roll_review_tests.rs`
//!   `one_click_on_a_panel_tile_goes_to_its_photo_in_the_roll_and_a_double_click_opens_it`; Ctrl and Shift clicks,
//!   the stars and the two badges: `ctrl_and_shift_clicks_and_the_stars_and_badges_of_a_panel_tile_act_on_its_photo`;
//!   the menu that opens: `a_right_press_on_a_panel_tile_opens_the_review_tile_s_menu_which_stays_open_and_acts_on_its_photo`;
//!   the hovered tile and the press that hides its preview: `the_large_preview_shows_under_a_resting_pointer_over_the_library_and_goes_with_it`.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_core::items::PointerEventButton;
use slint::platform::Key;
use slint::{ComponentHandle, SharedPixelBuffer};

use crate::review_rows::{Lay, Source, Window};
use crate::test_rig::{boot, click, click_button, flush, hover, mid, press, rect, release, E};
use crate::ui;

/// One act's calls against the mount's: a difference is written to `faults`.
fn want(faults: &mut Vec<String>, what: &str, got: Vec<String>, exp: Vec<String>) {
    if got != exp {
        faults.push(format!("{what}: {got:?}, expected {exp:?}"));
    }
}

/// A modifier key held down (`true`) or let go: the pointer's next events carry it.
fn hold(app: &ui::MainWindow, key: Key, down: bool) {
    let text: slint::SharedString = key.into();
    app.window().dispatch_event(if down { slint::platform::WindowEvent::KeyPressed { text } } else { slint::platform::WindowEvent::KeyReleased { text } });
}

/// The size of a picture, (width, height).
fn size(i: &slint::Image) -> (u32, u32) {
    let s = i.size();
    (s.width, s.height)
}

/// A picture of its own size, so a test can tell which tile's picture a drag carries.
fn thumb(w: u32, h: u32) -> slint::Image {
    slint::Image::from_rgba8(SharedPixelBuffer::new(w, h))
}

/// One row of two tiles: photo `a` (rating 0, an 8 x 6 picture) and photo `b` (rating 3, a 12 x 8 picture).
fn two_tiles(a: i32, b: i32) -> ui::SelTileRow {
    let item = |idx: i32, rating: i32, t: slint::Image| ui::FilmItem {
        idx,
        rating,
        thumb: t,
        name: "Generated".into(),
        badge: "JPG".into(),
        valid: true,
        ..Default::default()
    };
    ui::SelTileRow { a: item(a, 0, thumb(8, 6)), b: item(b, 3, thumb(12, 8)), has_b: true }
}

/// The window with the Review panel open on one row, in the photo view (`lib` false) or over the Library.
fn panel(lib: bool, row: ui::SelTileRow) -> ui::MainWindow {
    let app = boot(1400.0, 900.0);
    app.set_immersive(false);
    app.set_compare(false);
    app.set_empty_state(false);
    let rows = slint::ModelRc::new(slint::VecModel::from(vec![row]));
    if lib {
        app.set_library_view(true);
        app.set_lib_sel_rows(rows);
        Source::Library.publish_list(&app, &Lay::one_run(2));
        Source::Library.publish_window(&app, &Window::default());
    } else {
        app.set_sel_rows(rows);
        Source::Folder.publish_list(&app, &Lay::one_run(2));
        Source::Folder.publish_window(&app, &Window::default());
    }
    app.set_sel_open(true);
    flush();
    hover(&app, 1300.0, 850.0);
    assert_eq!(app.get_rv_lib(), lib, "the panel stands where the row wants it");
    app
}

/// The panel's two tiles' parts named `part` (`SelTile::jta`, `SelTile::rbta`, ...), first tile first.
fn parts(app: &ui::MainWindow, part: &str) -> Vec<E> {
    let mut v: Vec<E> = E::find_by_element_id(app, part).filter(|e| e.size().width > 1.0).collect();
    v.sort_by(|p, q| p.absolute_position().x.total_cmp(&q.absolute_position().x));
    assert_eq!(v.len(), 2, "the row's two tiles each have one `{part}`");
    v
}

/// The `k`th star (1 to 5) of tile `t` (0 or 1).
fn star(app: &ui::MainWindow, t: usize, k: usize) -> E {
    parts(app, &format!("SelTile::st{k}")).swap_remove(t)
}

/// Everything the tile's acts can invoke on the window, in the order it was invoked.
#[derive(Default)]
struct Calls(Rc<RefCell<Vec<String>>>);

impl Calls {
    fn on(app: &ui::MainWindow) -> Self {
        let log: Rc<RefCell<Vec<String>>> = Rc::default();
        macro_rules! rec {
            ($set:ident, |$($a:ident),*| $fmt:literal) => {{
                let l = log.clone();
                app.$set(move |$($a),*| l.borrow_mut().push(format!($fmt, $($a),*)));
            }};
        }
        rec!(on_sel_jump, |i| "sel-jump({})");
        rec!(on_sel_gesture, |i, k, p| "sel-gesture({}, {}, {})");
        rec!(on_sel_set_rating, |i, v, m| "sel-set-rating({}, {}, {})");
        rec!(on_sel_toggle_flag, |i, m| "sel-toggle-flag({}, {})");
        rec!(on_sel_toggle_reject, |i, m| "sel-toggle-reject({}, {})");
        // The two populates take the open point too (the site hands it with the target): the record names the target.
        { let l = log.clone(); app.on_ctx_populate(move |i, _x, _y| l.borrow_mut().push(format!("ctx-populate({i})"))); }
        { let l = log.clone(); app.on_review_menu_populate(move |i, _x, _y| l.borrow_mut().push(format!("review-menu-populate({i})"))); }
        rec!(on_sel_to_compare, |i, z| "sel-to-compare({}, {})");
        rec!(on_review_lib_jump, |i| "review-lib-jump({})");
        rec!(on_review_lib_gesture, |i, c, s| "review-lib-gesture({}, {}, {})");
        rec!(on_review_lib_open, |i| "review-lib-open({})");
        rec!(on_review_lib_mark, |i, m| "review-lib-mark({}, {})");
        Calls(log)
    }
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.borrow_mut())
    }
}

/// A clean left click on tile `t`'s picture with the modifiers held, and what it invoked.
fn click_tile(app: &ui::MainWindow, calls: &Calls, t: usize, ctrl: bool, shift: bool) -> Vec<String> {
    let (x, y) = mid(rect(&parts(app, "SelTile::jta")[t]));
    hover(app, x, y);
    if ctrl { hold(app, Key::Control, true); }
    if shift { hold(app, Key::Shift, true); }
    click(app, x, y);
    if shift { hold(app, Key::Shift, false); }
    if ctrl { hold(app, Key::Control, false); }
    // A later click must not make a double click of this one.
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1500));
    calls.take()
}

/// THE PHOTO VIEW'S PANEL: each act of each of the row's two tiles does what its mount's body did.
///  - a plain click jumps to the tile's photo (`sel-jump(idx)`); a Ctrl click and a Shift click are the selection's
///    gestures over the panel's own feed (`sel-gesture(idx, kind, true)`, the kind `sel-gesture-kind` gives);
///  - a double click is two clicks, and nothing opens (`review-lib-open` is the Library's only);
///  - a star rates the tile's photo, single-photo (`sel-set-rating(idx, v, false)`), and the tile's own star again
///    clears it (`v` becomes 0 when it is the tile's rating);
///  - the reject badge rejects the tile's photo, single-photo (`sel-toggle-reject(idx, false)`);
///  - the right press fills the Review tile's menu for the tile's photo (`review-menu-populate(idx)`, the photo view's
///    populate as the Review tile's menu's) and opens it at the pointer
///    (`sel-ctx-idx`, `sel-ctx-x`, `sel-ctx-y`, `sel-ctx-open`), and no Library callback runs;
///  - a drag carries the tile's photo and its picture (`sel-drag-idx`, `sel-drag-thumb`), follows the pointer
///    (`sel-drag-x`, `sel-drag-y`, `sel-drag-zone` from `drop-zone-at`: 1 over half B's drop zone) and, let go there, sends
///    the photo to Compare (`sel-to-compare(idx, 1)`), then ends (`sel-dragging` false, `sel-drag-zone` -1).
///
/// FALSIFIERS (run red first, all at once in one build; each named by its own assert): in `review-tile-event`,
/// (1) the click arm's `true` (the panel's own feed) as `false`; (2) the rate arm's `e.rating == e.value ? 0 : e.value`
/// as `e.value`; (3) the reject arm calls `sel-toggle-flag`; (4) the menu arm writes `sel-ctx-x = e.y`; (5) the
/// drag-start arm leaves out `root.sel-drag-thumb = e.thumb;`; (6) the drag-end arm sends `e.idx` (0 for this act)
/// in place of `root.sel-drag-idx`; (7) `ReviewTile`'s `opened` reports `TileAct.click`; (8) (run `cl16a-red2`) the menu arm's
/// photo-view branch calls `ctx-populate`, the photo menu's populate, as at `572a6593`.
#[test]
fn every_act_of_both_tiles_in_the_photo_view_s_panel_does_what_its_mount_did() {
    let app = panel(false, two_tiles(4, 9));
    let calls = Calls::on(&app);
    let mut faults: Vec<String> = Vec::new();
    for (t, idx, rating) in [(0usize, 4, 0), (1, 9, 3)] {
        // The clicks.
        want(&mut faults, &format!("tile {t}: a plain click"), click_tile(&app, &calls, t, false, false), vec![format!("sel-jump({idx})")]);
        for (ctrl, shift) in [(true, false), (false, true)] {
            let kind = app.invoke_sel_gesture_kind(ctrl, shift);
            assert!(kind >= 0, "Ctrl {ctrl} / Shift {shift} is a gesture in this state");
            want(&mut faults, &format!("tile {t}: Ctrl {ctrl} / Shift {shift} click"), click_tile(&app, &calls, t, ctrl, shift),
                vec![format!("sel-gesture({idx}, {kind}, true)")]);
        }
        // The double click: its two clicks, nothing opened.
        let (x, y) = mid(rect(&parts(&app, "SelTile::jta")[t]));
        click(&app, x, y);
        click(&app, x, y);
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1500));
        want(&mut faults, &format!("tile {t}: a double click"), calls.take(), vec![format!("sel-jump({idx})"), format!("sel-jump({idx})")]);
        // The stars: another star rates, the tile's own clears.
        let other = if rating == 0 { 4 } else { 2 };
        star(&app, t, other).mock_single_click(PointerEventButton::Left);
        flush();
        want(&mut faults, &format!("tile {t}: star {other}"), calls.take(), vec![format!("sel-set-rating({idx}, {other}, false)")]);
        if rating > 0 {
            star(&app, t, rating as usize).mock_single_click(PointerEventButton::Left);
            flush();
            want(&mut faults, &format!("tile {t}: its own star {rating}"), calls.take(), vec![format!("sel-set-rating({idx}, 0, false)")]);
        }
        // The reject badge.
        parts(&app, "SelTile::rbta")[t].mock_single_click(PointerEventButton::Left);
        flush();
        want(&mut faults, &format!("tile {t}: the reject badge"), calls.take(), vec![format!("sel-toggle-reject({idx}, false)")]);
        // The right press.
        app.set_sel_ctx_open(false);
        let (mx, my) = (x - 13.0, y + 7.0);
        hover(&app, mx, my);
        click_button(&app, mx, my, PointerEventButton::Right);
        want(&mut faults, &format!("tile {t}: the right press"), calls.take(), vec![format!("review-menu-populate({idx})")]);
        let menu = (app.get_sel_ctx_idx(), app.get_sel_ctx_x(), app.get_sel_ctx_y(), app.get_sel_ctx_open());
        if menu != (idx, mx, my, true) {
            faults.push(format!("tile {t}: the menu stands at {menu:?}, expected {:?}", (idx, mx, my, true)));
        }
        app.set_sel_ctx_open(false);
        flush();
        // The drag to Compare.
        hover(&app, x, y);
        press(&app, x, y);
        hover(&app, x + 20.0, y);
        let started = (app.get_sel_dragging(), app.get_sel_drag_idx(), size(&app.get_sel_drag_thumb()));
        let pic = if t == 0 { (8, 6) } else { (12, 8) };
        if started != (true, idx, pic) {
            faults.push(format!("tile {t}: the drag started as {started:?}, expected {:?}", (true, idx, pic)));
        }
        // Over Compare's half B, the drop zone the drag draws (`DropZone`, the second from the left).
        let mut zones: Vec<_> = E::find_by_element_type_name(&app, "DropZone").map(|e| rect(&e)).filter(|r| r.2 > 1.0).collect();
        zones.sort_by(|p, q| p.0.total_cmp(&q.0));
        assert_eq!(zones.len(), 2, "the live drag draws Compare's two drop zones");
        let (sx, sy) = mid(zones[1]);
        hover(&app, sx, sy);
        let zone = app.get_sel_drag_zone();
        if (app.get_sel_drag_x(), app.get_sel_drag_y()) != (sx, sy) || zone != 1 {
            faults.push(format!("tile {t}: the drag stands at {:?} over zone {zone}, expected {:?} over 1", (app.get_sel_drag_x(), app.get_sel_drag_y()), (sx, sy)));
        }
        release(&app, sx, sy);
        want(&mut faults, &format!("tile {t}: the drag let go"), calls.take(), vec![format!("sel-to-compare({idx}, {zone})")]);
        if app.get_sel_dragging() || app.get_sel_drag_zone() != -1 {
            faults.push(format!("tile {t}: the drag did not end ({}, zone {})", app.get_sel_dragging(), app.get_sel_drag_zone()));
        }
        hover(&app, 1300.0, 850.0);
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1500));
        calls.take();
    }
    assert!(faults.is_empty(), "{} act(s) differ from their mount's body:\n{}", faults.len(), faults.join("\n"));
}

/// OVER THE LIBRARY: the acts no other row holds, on both tiles.
///  - the hover and the press write the Library's own hovered tile (`lib-sel-hover-idx`, `lib-sel-hover-cy`,
///    `lib-sel-hover-press`) and never the photo view's (`sel-hover-idx`, `sel-hover-press`);
///  - the right press asks the Library (`review-lib-menu(idx)`): when it answers false, no menu opens and nothing
///    else runs; when it answers true, the menu opens at the pointer for the tile's place and neither of the photo
///    view's populates (`ctx-populate`, `review-menu-populate`) runs;
///  - a drag to Compare waits for its switch (`review-lib-compare-drag`): off, a drag starts nothing; on, it carries
///    the tile's place and picture, and it ends when let go.
///
/// FALSIFIERS (run red first, with the photo view's in the same build): in `review-tile-event`, (8) the hover arm's
/// Library branch without its `return;` (the photo view's hover is written too); (9) the menu arm's `return;` left out
/// (a refused menu opens); (10) the drag-start arm's gate without `|| root.review-lib-compare-drag`.
#[test]
fn over_the_library_the_hover_the_menu_s_answer_and_the_drag_s_switch_hold_for_both_tiles() {
    let app = panel(true, two_tiles(0, 1));
    let calls = Calls::on(&app);
    let answer = Rc::new(RefCell::new((false, Vec::<i32>::new())));
    {
        let a = answer.clone();
        app.on_review_lib_menu(move |i, _x, _y| {
            a.borrow_mut().1.push(i);
            a.borrow().0
        });
    }
    let mut faults: Vec<String> = Vec::new();
    for (t, idx) in [(0usize, 0), (1, 1)] {
        let tiles = parts(&app, "SelTile::jta");
        let (x, y) = mid(rect(&tiles[t]));
        // The hover and the press.
        hover(&app, x, y);
        let hov = (app.get_lib_sel_hover_idx(), app.get_sel_hover_idx());
        if hov != (idx, -1) || (app.get_lib_sel_hover_cy() - y).abs() > 1.0 {
            faults.push(format!("tile {t}: hovered as (lib, photo view) {hov:?} at {}, expected {:?} at {y}", app.get_lib_sel_hover_cy(), (idx, -1)));
        }
        app.set_lib_sel_hover_press(false);
        press(&app, x, y);
        release(&app, x, y);
        if !app.get_lib_sel_hover_press() || app.get_sel_hover_press() {
            faults.push(format!("tile {t}: the press raised (lib, photo view) {:?}", (app.get_lib_sel_hover_press(), app.get_sel_hover_press())));
        }
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1500));
        calls.take();
        // The right press, refused and then answered.
        for open in [false, true] {
            *answer.borrow_mut() = (open, Vec::new());
            app.set_sel_ctx_open(false);
            app.set_sel_ctx_idx(-7);
            let (mx, my) = (x + 11.0, y - 5.0);
            hover(&app, mx, my);
            click_button(&app, mx, my, PointerEventButton::Right);
            let asked = answer.borrow().1.clone();
            let menu = (app.get_sel_ctx_idx(), app.get_sel_ctx_x(), app.get_sel_ctx_y(), app.get_sel_ctx_open());
            let exp = if open { (idx, mx, my, true) } else { (-7, menu.1, menu.2, false) };
            if asked != vec![idx] || menu != exp {
                faults.push(format!("tile {t}: the menu answered {open}: asked {asked:?}, stands {menu:?}, expected {exp:?}"));
            }
            let got = calls.take();
            if !got.is_empty() {
                faults.push(format!("tile {t}: the menu answered {open} also ran {got:?}"));
            }
            app.set_sel_ctx_open(false);
            flush();
        }
        // The drag to Compare: off, then on.
        for on in [false, true] {
            app.set_review_lib_compare_drag(on);
            hover(&app, x, y);
            press(&app, x, y);
            hover(&app, x + 20.0, y);
            let started = (app.get_sel_dragging(), app.get_sel_drag_idx(), size(&app.get_sel_drag_thumb()));
            let pic = if t == 0 { (8, 6) } else { (12, 8) };
            let ok = if on { started == (true, idx, pic) } else { !started.0 };
            if !ok {
                faults.push(format!("tile {t}: the switch {on}: the drag started as {started:?}"));
            }
            release(&app, x + 20.0, y);
            if app.get_sel_dragging() || app.get_sel_drag_zone() != -1 {
                faults.push(format!("tile {t}: the switch {on}: the drag did not end"));
            }
            app.set_sel_drag_idx(-1);
            hover(&app, 1300.0, 850.0);
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1500));
            calls.take();
        }
        app.set_review_lib_compare_drag(false);
    }
    assert!(faults.is_empty(), "{} act(s) differ from their mount's body:\n{}", faults.len(), faults.join("\n"));
}

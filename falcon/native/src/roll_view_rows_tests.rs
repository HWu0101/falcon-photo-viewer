//! THE ROWS OF THE VIEW OF ONE PHOTO WHILE THE LIBRARY IS SHOWN (the owner, 7 December 2026, of the rows held there:
//! "A (compare simply takes the user to photo view's compare)", way A being "each of the others belongs to the view of
//! one photo, so choosing it opens the outlined photo in that view and does it there"): `roll_view_rows.rs` (which
//! photo, the press, the title bar's button), `roll_open.rs` (`open_for_row`, `at_landing`, `photo_shown`),
//! `view_rows.rs` (the photo view's own rows), `photo_menu.rs` and `photo_menu_core.rs` (the Library's menu rows),
//! `menubar_model::library_route` and `roll_menubar.rs` (the Mac's menu bar). On the roll menus' rig (real generated
//! folders, a real right press, a real click on a row found by its words, the engine recording the ranks it is asked).
//! The landing is called here as `folder_opening.rs` calls it (`landed` with the click's ticket, the landing's resets,
//! `reset_transient_ui`: a fresh list closes Compare and is at Fit, then `at_landing` with the landed list's keys), and
//! the photo view's tick as `frame_control.rs` calls it after its display step (`photo_shown`), with the photo's
//! readiness set by the row: the app's own landing and tick are not run. The photo view's callbacks these rows end in
//! are replaced by stand-ins that record each call (and whether the Library was still shown then); `toggle-compare`'s
//! stand-in switches `compare` as its handler does. The zoom rows of the person's own run on the app's own zoom handlers
//! (`inspection::wire`, with the photo's display geometry `photo-clicked` needs): the row of a Fit of the person's own
//! records `photo-clicked` again; the rows of a click, of Zoom 1:1 chosen again and of the 1:1 done when the picture
//! shows keep the real one and read the zoom it leaves. The Mac's menu bar is pressed as its pump does
//! (`menu_bar_command`; no menu is open in these rows) and read as the tick reads it (`menu_bar_target`, with the
//! window's Compare as `frame_control.rs` takes it); its native menu is not run. Each row names the edit that makes it
//! fail.
use super::*;
use super::menu_rows::menu_rig;
use crate::{
    library_open::Ticket,
    menubar_model::{self as mm, MenuSnapshot},
    roll_view::{menu_bar_command, menu_bar_target},
};

/// The click's landing (not `moving`).
const CLICK: Ticket = Ticket { session: 1, request: 1, moving: false };
/// The landed list's generation.
const GENERATION: u64 = 7;

pub(super) type Log = Rc<RefCell<Vec<String>>>;

/// The photo view's rows these rows end in, recorded: each call with its arguments and whether the Library was shown
/// then. `toggle-compare` switches `compare` as its handler does; Photo Grid and Filmstrip are their properties.
pub(super) fn record(rig: &Rig) -> Log {
    let log = Log::default();
    macro_rules! rec {
        ($set:ident, $name:literal, ($($a:ident),*)) => {{
            let (l, aw) = (log.clone(), rig.app.as_weak());
            rig.app.$set(move |$($a),*| {
                let app = aw.upgrade().expect("the window");
                l.borrow_mut().push(format!("{}{:?}{}", $name, ($($a,)*), if app.get_library_view() { " in the Library" } else { "" }));
            });
        }};
    }
    rec!(on_pan_reset, "pan-reset", ());
    rec!(on_photo_clicked, "photo-clicked", (x, y));
    rec!(on_compare_one_to_one, "compare-one-to-one", ());
    rec!(on_toggle_info_panel, "toggle-info-panel", ());
    rec!(on_toggle_fullscreen, "toggle-fullscreen", ());
    rec!(on_float_exif_open, "float-exif-open", (i, x, y));
    let (l, aw) = (log.clone(), rig.app.as_weak());
    rig.app.on_toggle_compare(move || {
        let app = aw.upgrade().expect("the window");
        app.set_compare(!app.get_compare());
        l.borrow_mut().push(format!("toggle-compare{}", if app.get_library_view() { " in the Library" } else { "" }));
    });
    log
}

pub(super) fn take(log: &Log) -> Vec<String> {
    log.borrow_mut().drain(..).collect()
}

/// The engine's asks since the last look.
pub(super) fn asked(rig: &Rig) -> Vec<usize> {
    rig.asked.borrow_mut().drain(..).collect()
}

/// The landing of the open asked last, as `folder_opening.rs` makes it: the switch, the landing's resets, then the end
/// of the landing over a list of `keys`.
pub(super) fn land(rig: &Rig, keys: &[PhotoKey]) {
    roll_open::landed(&rig.app.as_weak(), CLICK);
    flush();
    crate::reset_transient_ui(&rig.app, &RefCell::new(None), false);
    roll_open::at_landing(&rig.app, keys, GENERATION);
    flush();
}

/// Back to the Library, as a person comes back.
fn back(rig: &Rig) {
    library(&rig.app, true);
    rig.frame();
}

/// The bar as the tick builds it now: the app's reading of the Library over a photo view with a photo at Fit, and the
/// photo view's Compare read from the window, as `frame_control.rs` reads it (`compare: app.get_compare()`).
fn bar(rig: &Rig) -> MenuSnapshot {
    MenuSnapshot { library: menu_bar_target(&rig.app, &rig.view), has_photo: true, count: 5, at_fit: true,
        compare: rig.app.get_compare(), ..Default::default() }
}

/// A press of the bar's row `tag` as the macOS pump does with no menu open.
fn press(rig: &Rig, tag: i32) {
    let command = mm::library_route(tag, Some(&bar(rig)));
    assert!(menu_bar_command(&rig.app, &rig.view, &rig.notices, command, false), "tag {tag}: the Library's own arm");
    flush();
}

/// The six rows of the Mac's menu bar, with what the photo view's own row does.
const BAR_ROWS: [(i32, &str); 6] = [
    (mm::TAG_ZOOM_FIT, "pan-reset()"),
    (mm::TAG_INFO_PANEL, "toggle-info-panel()"),
    (mm::TAG_COMPARE, "toggle-compare"),
    (mm::TAG_GRID, "grid"),
    (mm::TAG_FILM, "film"),
    (mm::TAG_ZOOM_11, "photo-clicked"),
];

/// What a row did beside the recorders: Photo Grid and Filmstrip switch their properties.
fn switched(rig: &Rig, grid: bool, film: bool) -> Vec<String> {
    let mut out = Vec::new();
    if rig.app.get_grid_open() != grid { out.push("grid".to_string()); }
    if rig.app.get_film_visible() != film { out.push("film".to_string()); }
    out
}

/// THE MAC'S MENU BAR: with the Library shown and other photos chosen, Compare A|B, Photo Grid and Filmstrip are lit (Zoom
/// to Fit and the info panel row are switched off in the Library: `roll_libcompare_tests.rs`); a press opens the OUTLINED photo (not a chosen one, not the photo view's last photo),
/// does nothing before the landing, and at the landing does the photo view's own row once, with the Library no longer
/// shown; the chosen photos stay chosen. Compare A|B with the photo view's Compare already on before the press: the row
/// has no check mark in the Library (the bar read with the window's Compare on, as the tick reads it), and after the
/// press Compare is on (the landing closed it; the row switched it on).
///
/// FALSIFIERS (run red first): `roll_view_rows.rs`, `row_photo`: the first chosen photo before the outlined one;
/// `menubar_model.rs`, the Compare row's check mark: `s.compare` alone (checked while the Library is shown).
#[test]
fn each_bar_row_opens_the_outlined_photo_and_is_done_there_once() {
    let rig = menu_rig(&["a", "b"], 4);
    let log = record(&rig);
    let keys = rig.shown().order.photos.to_vec();
    let (c1, c2, r) = (rig.rank_of("a", 0), rig.rank_of("b", 2), rig.rank_of("a", 3));
    rig.click_with(c1, true, false);
    rig.click_with(c2, true, false);
    rig.outline(r);
    let chosen = rig.chosen();
    assert_eq!(chosen.len(), 2);
    for (tag, did) in BAR_ROWS.into_iter().filter(|(t, _)| ![mm::TAG_ZOOM_11, mm::TAG_ZOOM_FIT, mm::TAG_INFO_PANEL].contains(t)) {
        back(&rig);
        rig.outline(r);
        if tag == mm::TAG_COMPARE {
            rig.app.set_compare(true); // the photo view's Compare on before the press
        }
        let s = bar(&rig);
        assert!(mm::enabled_for(tag, &s), "tag {tag} is lit in the Library");
        let words = mm::top_menus(&s).into_iter().flat_map(|(_, items)| items).find(|i| i.tag == tag).expect("the row");
        if tag == mm::TAG_COMPARE {
            assert!(!words.checked, "Compare A|B has no check mark while the Library is shown");
        }
        let (grid, film) = (rig.app.get_grid_open(), rig.app.get_film_visible());
        press(&rig, tag);
        assert_eq!(asked(&rig), [r], "tag {tag}: the outlined photo is opened");
        assert!(take(&log).is_empty() && switched(&rig, grid, film).is_empty(), "tag {tag}: nothing is done before the landing");
        assert!(rig.app.get_library_view(), "tag {tag}: the Library stays until the list lands");
        land(&rig, &keys);
        assert!(!rig.app.get_library_view(), "tag {tag}: the landing shows the photo view");
        let mut done = take(&log);
        done.extend(switched(&rig, grid, film));
        assert_eq!(done, [did], "tag {tag}: the photo view's own row, once, in the photo view");
        if tag == mm::TAG_COMPARE {
            assert!(rig.app.get_compare(), "Compare is on after the press");
        }
        assert_eq!(rig.chosen(), chosen, "tag {tag}: the chosen photos stay chosen");
    }
}

/// ZOOM 1:1 measures the photo's own picture: pressed in the Library it opens the outlined photo, does nothing at the
/// landing, and once the photo view shows that photo's own picture (the tick's `photo_shown` after the display step) it
/// zooms to 1:1 at the stage's centre, once. The wait ends with nothing done when the Library is shown again, another
/// photo is shown, or the person zoomed first.
///
/// FALSIFIER (run red first): `roll_open.rs`, `at_landing`: Zoom 1:1 done at the landing (photo-clicked before the
/// picture).
#[test]
fn zoom_one_to_one_waits_for_the_photo_s_own_picture() {
    let rig = menu_rig(&["a", "b"], 4);
    let log = record(&rig);
    let keys = rig.shown().order.photos.to_vec();
    let r = rig.rank_of("b", 1);
    // The photo view's stage, as it is once the photo view is shown.
    let centre = || format!("photo-clicked{:?}", (rig.app.get_stage_w() / 2.0, rig.app.get_stage_h() / 2.0));
    let zoom_at = |place: usize| {
        back(&rig);
        rig.outline(place);
        assert!(mm::enabled_for(mm::TAG_ZOOM_11, &bar(&rig)), "Zoom 1:1 is lit in the Library");
        rig.app.set_photo_ready(false);
        press(&rig, mm::TAG_ZOOM_11);
        assert_eq!(asked(&rig), [place]);
        land(&rig, &keys);
        assert!(take(&log).is_empty(), "nothing at the landing: the photo's picture is not there yet");
    };
    zoom_at(r);
    roll_open::photo_shown(&rig.app, r, GENERATION);
    assert!(take(&log).is_empty(), "still waiting while the picture is not ready");
    rig.app.set_photo_ready(true);
    roll_open::photo_shown(&rig.app, r, GENERATION);
    assert_eq!(take(&log), [centre()], "1:1 at the stage's centre once the photo's picture shows");
    roll_open::photo_shown(&rig.app, r, GENERATION);
    assert!(take(&log).is_empty(), "once");
    // The Library shown again before the picture: nothing, then or later.
    zoom_at(r);
    library(&rig.app, true);
    roll_open::photo_shown(&rig.app, r, GENERATION);
    library(&rig.app, false);
    rig.app.set_photo_ready(true);
    roll_open::photo_shown(&rig.app, r, GENERATION);
    assert!(take(&log).is_empty(), "the Library shown again ends the wait");
    // Another photo shown (the person stepped on).
    zoom_at(r);
    roll_open::photo_shown(&rig.app, r + 1, GENERATION);
    rig.app.set_photo_ready(true);
    roll_open::photo_shown(&rig.app, r, GENERATION);
    assert!(take(&log).is_empty(), "another photo shown ends the wait");
    // The person zoomed first.
    zoom_at(r);
    rig.app.set_zoom(2.0);
    rig.app.set_photo_ready(true);
    roll_open::photo_shown(&rig.app, r, GENERATION);
    assert!(take(&log).is_empty(), "a zoom of the person's own ends the wait");
}

/// Zoom 1:1 pressed on the Mac's menu bar with the Library shown and the photo at `place` outlined, landed, and waiting
/// for the photo's own picture (nothing done yet).
fn zoom_waiting(rig: &Rig, log: &Log, keys: &[PhotoKey], place: usize) {
    back(rig);
    rig.outline(place);
    rig.app.set_photo_ready(false);
    press(rig, mm::TAG_ZOOM_11);
    assert_eq!(asked(rig), [place]);
    land(rig, keys);
    roll_open::photo_shown(&rig.app, place, GENERATION);
    assert!(take(log).is_empty(), "waiting for the photo's own picture");
}

/// The app's own zoom handlers (`inspection::wire`: `zoom-at`, `pan-reset`, `photo-clicked`) in place of the recorders,
/// with the photo's display geometry `photo-clicked` needs to zoom to 1:1: a shown picture 1600 x 1067 pixels and its
/// shape (`zoom-aspect`, from which the window works out the photo's fitted width, `inspect-base-w`), so that 1:1 is a
/// real zoom past Fit. The returned channel end receives the handler's ask for the photo's size and is kept alive.
fn zoom_handlers(rig: &Rig) -> std::sync::mpsc::Receiver<(usize, u64)> {
    let (tx, rx) = std::sync::mpsc::channel();
    crate::inspection::wire(&rig.app, &Rc::default(), &Rc::new(Cell::new(std::time::Instant::now())), &Rc::new(RefCell::new((1600, 1067))),
        &Rc::new(crate::RoiZoom::new()), &Rc::new(crate::meta::PerShotMeta::new(8)), &tx,
        &Arc::new(std::sync::atomic::AtomicU64::new(1)), &Rc::new(RefCell::new(0)), &Rc::new(crate::RotState::new(true)));
    rig.app.set_zoom_aspect(1600.0 / 1067.0);
    rx
}

/// ZOOM 1:1 YIELDS TO A FIT OF THE PERSON'S OWN (the brief ROWOPEN2, item 1; the owner, 13 December 2026, "14A": Z and
/// Zoom to Fit always count): while Zoom 1:1 pressed in the Library waits for the photo's own picture, a zoom to Fit of
/// the person's own drops it, though the picture has not arrived and Fit leaves the zoom where it was: the callback the
/// Z key and the photo view's Zoom to Fit rows call (`pan-reset`: `keyboard.rs`'s "zoom" arm, the photo menu's row, the
/// Mac's View menu through `view_rows::act`), on the app's own handler (`inspection::wire`). The picture then shows and
/// nothing is zoomed. (A wheel notch refused before the picture leaves the wait since "14A":
/// [`zoom_one_to_one_waits_through_a_zoom_falcon_refuses_before_the_picture`].)
///
/// FALSIFIER (run red first): `inspection.rs`, `pan-reset`: without its `roll_open::own_zoom()` (the Fit leaves the 1:1
/// waiting, and it is done when the picture shows).
#[test]
fn zoom_one_to_one_is_dropped_by_a_fit_of_the_person_s_own_while_it_waits() {
    let rig = menu_rig(&["a", "b"], 4);
    let log = record(&rig);
    // The app's own zoom handlers, with only `photo-clicked` (what Zoom 1:1 ends in) recorded again.
    let _sizes = zoom_handlers(&rig);
    let l = log.clone();
    rig.app.on_photo_clicked(move |x, y| l.borrow_mut().push(format!("photo-clicked{:?}", (x, y))));
    let keys = rig.shown().order.photos.to_vec();
    let r = rig.rank_of("b", 1);
    let fits: [(&str, &dyn Fn()); 2] = [
        ("the Z key's callback", &|| rig.app.invoke_pan_reset()),
        ("the Mac's Zoom to Fit in the photo view", &|| crate::view_rows::act(&rig.app, crate::view_rows::ViewRow::ZoomFit, -1)),
    ];
    for (what, zoom) in fits {
        zoom_waiting(&rig, &log, &keys, r);
        zoom();
        flush();
        assert!((rig.app.get_zoom() - 1.0).abs() <= 0.01, "{what}: the photo is still at Fit");
        rig.app.set_photo_ready(true);
        roll_open::photo_shown(&rig.app, r, GENERATION);
        roll_open::photo_shown(&rig.app, r, GENERATION);
        assert!(take(&log).is_empty(), "{what}: a zoom of the person's own drops the waiting Zoom 1:1");
    }
}

/// Whether the photo view stands at Fit.
fn at_fit(rig: &Rig) -> bool {
    (rig.app.get_zoom() - 1.0).abs() <= 0.01
}

/// The waiting Zoom 1:1 done now, as the tick does it once the picture shows: the photo zoomed past Fit by the app's own
/// `photo-clicked` at the stage's centre (the pan that centre gives: none), once (a second tick leaves the zoom as it is,
/// where a second click would go back to Fit).
fn done_once_at_the_centre(rig: &Rig, place: usize, what: &str) {
    roll_open::photo_shown(&rig.app, place, GENERATION);
    let zoom = rig.app.get_zoom();
    assert!(zoom > 1.01, "{what}: the waiting 1:1 is done once the picture shows (zoom {zoom})");
    assert!(rig.app.get_pan_x().abs() <= 0.5 && rig.app.get_pan_y().abs() <= 0.5,
        "{what}: at the stage's centre (pan {} {})", rig.app.get_pan_x(), rig.app.get_pan_y());
    roll_open::photo_shown(&rig.app, place, GENERATION);
    assert_eq!(rig.app.get_zoom(), zoom, "{what}: once");
}

/// ZOOM 1:1 WAITS THROUGH A ZOOM FALCON REFUSES (the owner, 13 December 2026, question 14, answer "14A": "Only a zoom
/// that Falcon carries out cancels the 1:1 ...; a refused one changes nothing, and choosing Zoom 1:1 again keeps it", the
/// words of the way they chose): while Zoom 1:1 pressed in the Library waits and the photo's picture has not arrived, a
/// wheel notch (`zoom-at`), a click on the photo and the Zoom 1:1 row chosen again in the photo view (`photo-clicked`,
/// the row through `view_rows::act`), each on the app's own handler, are refused: the photo stays at Fit and the 1:1
/// waits, and is done once, at the stage's centre, when the picture shows.
///
/// RED on the unchanged code: `inspection.rs` called `roll_open::own_zoom()` in `zoom-at` and `photo-clicked` before
/// their `photo-ready` check, so each refused zoom dropped the wait and nothing was zoomed when the picture showed.
#[test]
fn zoom_one_to_one_waits_through_a_zoom_falcon_refuses_before_the_picture() {
    let rig = menu_rig(&["a", "b"], 4);
    let log = record(&rig);
    let _sizes = zoom_handlers(&rig);
    let keys = rig.shown().order.photos.to_vec();
    let r = rig.rank_of("b", 1);
    let (cx, cy) = (rig.app.get_stage_w() / 3.0, rig.app.get_stage_h() / 3.0);
    let refused: [(&str, &dyn Fn()); 3] = [
        ("a wheel notch", &|| rig.app.invoke_zoom_at(cx, cy, 1.0)),
        ("a click on the photo", &|| rig.app.invoke_photo_clicked(cx, cy)),
        ("Zoom 1:1 chosen again", &|| crate::view_rows::act(&rig.app, crate::view_rows::ViewRow::ZoomOne, -1)),
    ];
    for (what, zoom) in refused {
        zoom_waiting(&rig, &log, &keys, r);
        zoom();
        flush();
        assert!(at_fit(&rig), "{what}: refused, the photo stays at Fit");
        roll_open::photo_shown(&rig.app, r, GENERATION);
        assert!(at_fit(&rig), "{what}: still waiting while the picture is not ready");
        rig.app.set_photo_ready(true);
        done_once_at_the_centre(&rig, r, what);
    }
}

/// A WHEEL NOTCH THE RANGE SWALLOWS (the main session's reading of "14A", 13 December 2026: a notch outwards at Fit
/// changes nothing, so it is not a zoom Falcon carries out): with the picture there and Zoom 1:1 pressed in the Library
/// still waiting (before the tick), a notch outwards at Fit leaves the photo at Fit and the 1:1 waiting, and the tick
/// does it once, at the stage's centre.
///
/// RED on the unchanged code: `zoom-at` called `roll_open::own_zoom()` before `zoom_notch_target`, so the swallowed
/// notch dropped the wait.
#[test]
fn zoom_one_to_one_waits_through_a_wheel_notch_the_range_swallows() {
    let rig = menu_rig(&["a", "b"], 4);
    let log = record(&rig);
    let _sizes = zoom_handlers(&rig);
    let keys = rig.shown().order.photos.to_vec();
    let r = rig.rank_of("b", 1);
    zoom_waiting(&rig, &log, &keys, r);
    rig.app.set_photo_ready(true);
    rig.app.invoke_zoom_at(rig.app.get_stage_w() / 3.0, rig.app.get_stage_h() / 3.0, -1.0);
    flush();
    assert!(at_fit(&rig), "a notch outwards at Fit changes nothing");
    done_once_at_the_centre(&rig, r, "a notch outwards at Fit");
}

/// A zoom of the person's own that Falcon carries out and that ends back at Fit (`there`, then `back`), on the app's own
/// handlers, with the picture there and Zoom 1:1 pressed in the Library still waiting (before the tick): it ends the
/// wait, so nothing is zoomed when the tick comes, nor at the next.
fn there_and_back_ends_the_wait(what: &str, there: impl Fn(&Rig, f32, f32), back: impl Fn(&Rig, f32, f32)) {
    let rig = menu_rig(&["a", "b"], 4);
    let log = record(&rig);
    let _sizes = zoom_handlers(&rig);
    let keys = rig.shown().order.photos.to_vec();
    let r = rig.rank_of("b", 1);
    let (cx, cy) = (rig.app.get_stage_w() / 3.0, rig.app.get_stage_h() / 3.0);
    zoom_waiting(&rig, &log, &keys, r);
    rig.app.set_photo_ready(true);
    there(&rig, cx, cy);
    flush();
    assert!(!at_fit(&rig), "{what}: the first zoom is carried out");
    back(&rig, cx, cy);
    flush();
    assert!(at_fit(&rig), "{what}: back at Fit before the tick");
    roll_open::photo_shown(&rig.app, r, GENERATION);
    roll_open::photo_shown(&rig.app, r, GENERATION);
    assert!(at_fit(&rig), "{what}: the wait has ended, nothing is zoomed when the tick comes");
}

/// A CLICK FALCON CARRIES OUT ENDS THE WAIT, ALSO WHEN A SECOND CLICK HAS TAKEN THE PHOTO BACK TO FIT BEFORE THE TICK
/// (the owner, 13 December 2026, "14A"): with the picture there and Zoom 1:1 pressed in the Library still waiting, a
/// click on the photo zooms to 1:1 and a second click goes back to Fit (`photo-clicked`, the app's own handler); the
/// wait has ended, and the 1:1 is never done on top of the person's own. (Not red on the unchanged code, where each
/// click dropped the wait before the handler decided.)
///
/// FALSIFIER (run red first): `inspection.rs`, `photo-clicked`: without both its `roll_open::own_zoom()` calls (the one
/// back to Fit and the one to 1:1; either alone ends the wait here).
#[test]
fn zoom_one_to_one_is_dropped_by_a_click_falcon_carries_out_that_ends_at_fit() {
    let click = |rig: &Rig, x: f32, y: f32| rig.app.invoke_photo_clicked(x, y);
    there_and_back_ends_the_wait("a click to 1:1 and a click back", click, click);
}

/// A WHEEL NOTCH FALCON CARRIES OUT ENDS THE WAIT, ALSO WHEN A NOTCH BACK OUT HAS TAKEN THE PHOTO BACK TO FIT BEFORE THE
/// TICK (the owner, 13 December 2026, "14A"): with the picture there and Zoom 1:1 pressed in the Library still waiting,
/// a wheel notch in and a notch back out (`zoom-at`, the app's own handler) end the wait. (Not red on the unchanged
/// code, where each notch dropped the wait before the handler decided.)
///
/// FALSIFIER (run red first): `inspection.rs`, `zoom-at`: without its `roll_open::own_zoom()`.
#[test]
fn zoom_one_to_one_is_dropped_by_a_wheel_zoom_falcon_carries_out_that_ends_at_fit() {
    there_and_back_ends_the_wait("a wheel notch in and a notch out",
        |rig: &Rig, x: f32, y: f32| rig.app.invoke_zoom_at(x, y, 1.0), |rig: &Rig, x: f32, y: f32| rig.app.invoke_zoom_at(x, y, -1.0));
}

/// ZOOM 1:1 AND A DIALOG (the brief ROWOPEN2, item 1; the main session's decision, 8 December 2026): a dialog that comes
/// up while Zoom 1:1 waits does not drop it silently. The photo's picture shows under the dialog and nothing is zoomed
/// (the zoom rows do nothing under a dialog); once the dialog has closed, with the person still on that photo and not
/// zoomed, the 1:1 is done, once.
///
/// FALSIFIER (run red first): `roll_open.rs`, `photo_shown`: without its `inspection-blocked` wait (the wait is used up
/// under the dialog, whose gate refuses the zoom, and nothing is done after it closes).
#[test]
fn zoom_one_to_one_is_done_after_a_dialog_that_came_up_while_it_waited() {
    let rig = menu_rig(&["a", "b"], 4);
    let log = record(&rig);
    let keys = rig.shown().order.photos.to_vec();
    let r = rig.rank_of("a", 2);
    let centre = || format!("photo-clicked{:?}", (rig.app.get_stage_w() / 2.0, rig.app.get_stage_h() / 2.0));
    zoom_waiting(&rig, &log, &keys, r);
    crate::test_rig::ask_confirm(&rig.app, crate::confirm_dialog::ConfirmKind::CopyPicks);
    assert!(rig.app.get_inspection_blocked(), "a dialog is up");
    rig.app.set_photo_ready(true);
    roll_open::photo_shown(&rig.app, r, GENERATION);
    roll_open::photo_shown(&rig.app, r, GENERATION);
    assert!(take(&log).is_empty(), "nothing under the dialog");
    rig.app.set_confirm_kind(0);
    flush();
    assert!(!rig.app.get_inspection_blocked(), "the dialog closed");
    roll_open::photo_shown(&rig.app, r, GENERATION);
    assert_eq!(take(&log), [centre()], "1:1 at the stage's centre once the dialog has closed");
    roll_open::photo_shown(&rig.app, r, GENERATION);
    assert!(take(&log).is_empty(), "once");
}

/// THE LIBRARY'S RIGHT-CLICK MENU: Immersive and View EXIF are lit (Zoom to fit and the info panel row are greyed in the
/// Library: `roll_libcompare_tests.rs`); a row opens the
/// RIGHT-CLICKED photo (not the outlined one, not a chosen one), nothing before the landing, the photo view's own row once
/// at it; View EXIF opens the panel for that photo, by its place in the landed list (a list starting further on puts it
/// at another place), at the right press's point of the window, as the photo view's row places it. The chosen photos
/// stay chosen.
///
/// FALSIFIER (run red first): `photo_menu_core.rs`, `view`: View EXIF `!f.plural && f.roll.is_none()` (dimmed over the
/// Library).
#[test]
fn each_menu_row_opens_the_right_clicked_photo_and_is_done_there_once() {
    let rig = menu_rig(&["a", "b"], 4);
    let log = record(&rig);
    let keys = rig.shown().order.photos.to_vec();
    let (c1, c2, o, r) = (rig.rank_of("a", 0), rig.rank_of("b", 3), rig.rank_of("a", 1), rig.rank_of("b", 1));
    rig.click_with(c1, true, false);
    rig.click_with(c2, true, false);
    let chosen = rig.chosen();
    let at = rig.middle(r);
    let rows = [("Immersive (fullscreen)", "toggle-fullscreen()".to_string()),
        ("View EXIF", format!("float-exif-open{:?}", ((r - 2) as i32, at.0, at.1)))];
    for (words, did) in rows {
        back(&rig);
        rig.outline(o);
        rig.menu_on(r);
        assert!(rig.app.get_ctx_open(), "{words}: the menu opened");
        assert!(rig.row_enabled(words), "{words} is lit over the Library");
        rig.press_row(words);
        assert_eq!(asked(&rig), [r], "{words}: the right-clicked photo is opened");
        assert!(take(&log).is_empty(), "{words}: nothing before the landing");
        land(&rig, &keys[2..]);
        assert_eq!(take(&log), [did], "{words}: the photo view's own row, once, in the photo view");
        assert_eq!(rig.chosen(), chosen, "{words}: the chosen photos stay chosen");
    }
}

/// VIEW EXIF ON ONE OF SEVERAL CHOSEN PHOTOS (the brief ROWOPEN2, item 2): a right press on a roll tile whose photo is one
/// of three chosen photos opens the counted menu; its View EXIF is lit and opens the RIGHT-CLICKED photo (not the first
/// chosen, not the outlined one), and at the landing the photo view's own row opens the floating EXIF panel for that
/// photo, by its place in the landed list, at the right press's point of the window. The chosen photos stay chosen. (The
/// photo view's own counted menu keeps View EXIF dark: `in_the_photo_view_view_exif_stays_dark_on_a_counted_menu`.)
///
/// FALSIFIER (run red first): `photo_menu_core.rs`, `view`: View EXIF `!f.plural || roll.is_none()` (dark on the counted
/// menu over the Library).
#[test]
fn view_exif_opens_the_right_clicked_photo_among_several_chosen() {
    let rig = menu_rig(&["a", "b"], 4);
    let log = record(&rig);
    let keys = rig.shown().order.photos.to_vec();
    let (c1, r, c3, o) = (rig.rank_of("a", 0), rig.rank_of("b", 1), rig.rank_of("b", 3), rig.rank_of("a", 2));
    for c in [c1, r, c3] {
        rig.click_with(c, true, false);
    }
    let chosen = rig.chosen();
    assert_eq!(chosen.len(), 3);
    rig.outline(o);
    let at = rig.middle(r);
    rig.menu_on(r);
    assert!(rig.app.get_ctx_open() && crate::photo_menu::facts(&rig.app).plural, "the counted menu opened on a chosen photo");
    assert!(rig.row_enabled("View EXIF"), "View EXIF is lit on one of several chosen photos");
    rig.press_row("View EXIF");
    assert_eq!(asked(&rig), [r], "the right-clicked photo is opened");
    assert!(take(&log).is_empty(), "nothing before the landing");
    land(&rig, &keys[1..]);
    assert_eq!(take(&log), [format!("float-exif-open{:?}", ((r - 1) as i32, at.0, at.1))], "the photo's EXIF panel at the right press's point");
    assert_eq!(rig.chosen(), chosen, "the chosen photos stay chosen");
}

/// THE PHOTO VIEW'S OWN RULE STAYS: in the photo view's menu over several selected photos (the counted menu), View EXIF
/// is dark, as before (and on the photo view's Review tile menu).
///
/// FALSIFIER (run red first): `photo_menu_core.rs`, `view`: View EXIF `!f.plural || roll.is_none()` (lit on the photo
/// view's counted menu).
#[test]
fn in_the_photo_view_view_exif_stays_dark_on_a_counted_menu() {
    use crate::photo_menu::{self as pm, Row, Source};
    let app = crate::test_rig::boot(1200.0, 800.0);
    let lit = |source: Source, plural: bool| {
        let mut f = pm::MenuFacts::at_rest(&app);
        f.plural = plural;
        pm::view(Row::ViewExif, source, &f, &app.get_menu_live()).enabled
    };
    for source in [Source::PhotoView, Source::ReviewTile] {
        assert!(lit(source, false), "{source:?}: one photo: lit");
        assert!(!lit(source, true), "{source:?}: the counted menu: dark");
    }
}

/// THE CHOSEN PHOTOS ON MONTHS AND YEARS (the brief ROWOPEN2, item 3; the main session's decision, 8 December 2026): with
/// Months shown and the Review panel closed (no tile to outline, and the Library's selection keys do not reach the
/// choice there), photos chosen earlier on the tiles light the Mac's menu bar rows (but Zoom to Fit and the info panel
/// row, switched off in the Library) and the title bar's Compare button, and a press of either opens the FIRST chosen
/// photo in the shown order (chosen out of order). With none chosen Compare stays lit (it opens the first photo on
/// screen: `roll_libcompare_tests.rs`) and the other rows are dark.
///
/// FALSIFIER (run red first): `roll_view_rows.rs`, `row_photos` and `row_photo`: the choice only as the keys see it
/// again (`choice::Asker::of_keys(app).sees(snapshot)`: dark on Months).
#[test]
fn on_months_with_the_review_panel_closed_the_rows_open_the_first_chosen_photo() {
    let rig = menu_rig(&["a", "b"], 4);
    crate::roll_view::wire_view_rows(&rig.app, &rig.view);
    let _log = record(&rig);
    let lit = |rig: &Rig| BAR_ROWS.map(|(t, _)| mm::enabled_for(t, &bar(rig)));
    let (late, early) = (rig.rank_of("b", 2), rig.rank_of("a", 1));
    rig.click_with(late, true, false);
    rig.click_with(early, true, false);
    rig.app.invoke_roll_pick_timeline(true);
    rig.app.invoke_roll_pick_level(2);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !rig.view.borrow().shown_snapshot().is_some_and(|s| s.cards()) {
        rig.frame();
        assert!(std::time::Instant::now() < end, "Months never showed");
    }
    rig.frame();
    assert!(!rig.app.get_sel_open(), "the Review panel is closed");
    let first = rig.chosen().first().copied().expect("the chosen photos are kept on Months");
    assert_eq!(rig.chosen().len(), 2);
    assert_eq!(lit(&rig), [false, false, true, true, true, true], "photos chosen: the menu bar's rows are lit on Months");
    assert!(rig.app.get_library_compare_on(), "and the title bar's Compare button");
    press(&rig, mm::TAG_COMPARE);
    assert_eq!(asked(&rig), [first], "the menu bar's Compare A|B opens the first chosen photo");
    press(&rig, mm::TAG_GRID);
    assert_eq!(asked(&rig), [first], "the menu bar's Photo Grid opens the first chosen photo");
    let at = compare_button(&rig, |t| t.starts_with("Compare A/B"));
    assert_eq!(rig.app.global::<ui::Tip>().get_text().as_str(), "Compare A/B", "a photo to open");
    click(&rig.app, at);
    assert_eq!(asked(&rig), [first], "the title bar's Compare opens the first chosen photo");
    assert_eq!(rig.chosen().len(), 2, "the chosen photos stay chosen");
    // None chosen: Compare A|B stays lit, the others are dark.
    rig.view.borrow_mut().session.as_mut().unwrap().choice.clear();
    rig.frame();
    assert_eq!(lit(&rig), [false, false, true, false, false, false], "nothing outlined and nothing chosen: Compare lit");
    assert!(rig.app.get_library_compare_on(), "the title bar's Compare button too");
    press(&rig, mm::TAG_GRID);
    assert!(asked(&rig).is_empty(), "Photo Grid opens nothing");
}

/// WHICH PHOTO, AND WHEN LIT: with nothing outlined and nothing chosen Zoom 1:1, Photo Grid and Filmstrip are dark and a
/// press opens nothing (Compare A|B is lit and opens the first photo on screen: `roll_libcompare_tests.rs`); with nothing
/// outlined and photos chosen they open the first chosen photo in the roll's order (chosen out of order); a dialog or a
/// field typed in darkens them; in immersive they are lit as out of it (Photo Grid and Filmstrip leave full screen and
/// show theirs at the landing: `roll_libfull_tests.rs`); Zoom to Fit and the info panel row are dark throughout
/// (switched off in the Library); at the end of the roll Compare A|B opens the last photo.
///
/// FALSIFIER (run red first): `roll_view_rows.rs`, `row_photos`: `outlined || true` (lit with nothing to open).
#[test]
fn the_rows_are_lit_exactly_when_there_is_a_photo_to_open() {
    let rig = menu_rig(&["a", "b"], 4);
    let _log = record(&rig);
    let lit = |rig: &Rig| BAR_ROWS.map(|(t, _)| mm::enabled_for(t, &bar(rig)));
    let n = rig.shown().order.photos.len();
    // Nothing outlined, nothing chosen (the window's tick writes the title bar's button).
    let no_outline = || {
        rig.view.borrow_mut().session.as_mut().unwrap().current = Current::Aimed;
        rig.frame();
        assert_eq!(rig.view.borrow().session.as_ref().unwrap().current, Current::Aimed, "no photo outlined");
    };
    no_outline();
    assert_eq!(lit(&rig), [false, false, true, false, false, false], "nothing to open but for Compare: dark");
    assert!(rig.app.get_library_compare_on(), "the title bar's Compare button is lit");
    for (t, _) in BAR_ROWS.into_iter().filter(|(t, _)| *t != mm::TAG_COMPARE) {
        menu_bar_command(&rig.app, &rig.view, &rig.notices, mm::library_route(t, Some(&bar(&rig))), false);
    }
    assert!(asked(&rig).is_empty(), "nothing opens");
    // Nothing outlined, two chosen out of order: the first in the roll's order.
    let (late, early) = (rig.rank_of("b", 2), rig.rank_of("a", 2));
    rig.click_with(late, true, false);
    rig.click_with(early, true, false);
    no_outline();
    assert_eq!(lit(&rig), [false, false, true, true, true, true], "photos chosen: lit");
    assert!(rig.app.get_library_compare_on());
    press(&rig, mm::TAG_COMPARE);
    assert_eq!(asked(&rig), [early.min(late)], "the first chosen photo in the roll's order");
    // A dialog, a field typed in.
    crate::test_rig::ask_confirm(&rig.app, crate::confirm_dialog::ConfirmKind::CopyPicks);
    assert_eq!(lit(&rig), [false; 6], "a dialog: dark");
    rig.app.set_confirm_kind(0);
    flush();
    rig.app.set_folders_find_typing(true);
    assert_eq!(lit(&rig), [false; 6], "a field typed in: dark");
    rig.app.set_folders_find_typing(false);
    // Immersive: lit as out of it (the info panel row stays switched off in the Library).
    rig.app.set_immersive(true);
    assert_eq!(lit(&rig), [false, false, true, true, true, true], "immersive");
    rig.app.set_immersive(false);
    // The end of the roll.
    rig.outline(n - 1);
    press(&rig, mm::TAG_COMPARE);
    assert_eq!(asked(&rig), [n - 1], "Compare A|B opens the last photo");
}

/// A LIBRARY OF ONE PHOTO: Compare A|B is dark on the Mac's menu bar and on the title bar (whose tooltip says it needs two
/// photos), and neither press opens anything; Zoom 1:1, Photo Grid and Filmstrip are lit (Zoom to Fit and the info panel
/// row are switched off in the Library).
///
/// FALSIFIER (run red first): `roll_menubar.rs`, `open_acts`: `photos >= 1` for Compare (the bar's row lit with one
/// photo).
#[test]
fn with_one_photo_compare_is_dark_and_opens_nothing() {
    let one = menu_rig(&["a"], 1);
    crate::roll_view::wire_view_rows(&one.app, &one.view);
    one.outline(0);
    one.frame();
    let lit = BAR_ROWS.map(|(t, _)| mm::enabled_for(t, &bar(&one)));
    assert_eq!(lit, [false, false, false, true, true, true], "one photo: Compare A|B dark");
    assert!(!one.app.get_library_compare_on(), "the title bar's Compare button dark");
    press(&one, mm::TAG_COMPARE);
    assert!(asked(&one).is_empty(), "Compare A|B opens nothing with one photo");
    let m = compare_button(&one, |t| t.starts_with("Compare A/B"));
    assert_eq!(one.app.global::<ui::Tip>().get_text().as_str(), "Compare A/B — needs 2 photos");
    click(&one.app, m);
    assert!(asked(&one).is_empty(), "the button opens nothing with one photo");
}

/// The title bar's Compare button on the window's own bar, found by the tooltip it says under the pointer.
fn compare_button(rig: &Rig, says: impl Fn(&str) -> bool) -> (f32, f32) {
    for e in E::find_by_element_type_name(&rig.app, "IconBtn") {
        let (p, s) = (e.absolute_position(), e.size());
        if p.y >= 44.0 || s.width <= 0.0 { continue; }
        let m = (p.x + s.width / 2.0, p.y + s.height / 2.0);
        mouse(&rig.app, m.0, m.1, None);
        if says(rig.app.global::<ui::Tip>().get_text().as_str()) { return m; }
    }
    panic!("no Compare button in the title bar")
}

/// A PHOTO THAT CANNOT BE OPENED: the engine refuses the open; the person is told what a click on its tile tells them
/// (the log's line, nothing on screen), nothing is done, and nothing waits: a later click's landing does nothing but
/// switch.
///
/// FALSIFIER (run red first): `roll_open.rs`, `accept_open`: `Ok(false)` taken as `Ok(true)` (`ASKED` and `PENDING` set:
/// the next landing switches and does the refused press's row).
#[test]
fn a_photo_that_cannot_be_opened_leaves_nothing_waiting() {
    let rig = menu_rig(&["a", "b"], 4);
    let log = record(&rig);
    let keys = rig.shown().order.photos.to_vec();
    let answer = Rc::new(Cell::new(false));
    let (a, asked_c) = (answer.clone(), rig.asked.clone());
    roll_open::wire(&rig.app, &rig.view, Box::new(move |_, rank| { asked_c.borrow_mut().push(rank); Ok(a.get()) }));
    roll_open::SAID.with(|s| s.borrow_mut().clear());
    rig.outline(2);
    press(&rig, mm::TAG_COMPARE);
    assert_eq!(asked(&rig), [2]);
    assert_eq!(roll_open::SAID.with(|s| s.borrow().clone()), ["library: a click on a tile was not opened: the opening engine refused it"],
        "the click's own line");
    assert!(rig.app.get_library_view(), "the Library stays");
    land(&rig, &keys);
    assert!(take(&log).is_empty() && rig.app.get_library_view(), "a landing that comes now switches nothing and does nothing");
    answer.set(true);
    rig.click_with(5, false, false);
    assert_eq!(asked(&rig), [5]);
    land(&rig, &keys);
    assert!(take(&log).is_empty(), "the refused press left nothing for a later landing");
}

/// THE TITLE BAR'S COMPARE BUTTON, on the window's own bar and on the Mac's own bar (`MacToolbarWindow`, fed by the
/// window's `toolbar-state`, its press handed to `toolbar-action` by a stand-in for the AppKit bridge): with the Library
/// shown and a photo to open it says "Compare A/B" and a press opens the outlined photo. The window's own bar's press is
/// landed: Compare is switched on there (by the recording stand-in of `toggle-compare`); the Mac's bar's press is not
/// landed (it carries the same row through the same `toolbar-action`).
///
/// FALSIFIER (run red first): `main_window.slint`, `toolbar-action`: the Library's `compare` arm back to `{ return; }`.
#[test]
fn the_title_bar_s_compare_button_opens_the_photo_in_compare() {
    use i_slint_core::{input::MouseEvent, items::PointerEventButton, lengths::LogicalPoint};
    let rig = menu_rig(&["a", "b"], 4);
    crate::roll_view::wire_view_rows(&rig.app, &rig.view);
    let log = record(&rig);
    let keys = rig.shown().order.photos.to_vec();
    rig.outline(3);
    rig.frame();
    let at = compare_button(&rig, |t| t.starts_with("Compare A/B"));
    assert_eq!(rig.app.global::<ui::Tip>().get_text().as_str(), "Compare A/B", "a photo to open");
    click(&rig.app, at);
    assert_eq!(asked(&rig), [3], "the window's own bar: the outlined photo is opened");
    land(&rig, &keys);
    assert_eq!(take(&log), ["toggle-compare"], "Compare on at the landing");
    // The Mac's own bar.
    back(&rig);
    rig.outline(4);
    rig.frame();
    let mac = ui::MacToolbarWindow::new().expect("the Mac toolbar window");
    mac.window().set_size(slint::LogicalSize::new(1440.0, 44.0));
    mac.set_host_width(1440.0);
    mac.set_host_height(44.0);
    mac.set_state(rig.app.get_toolbar_state());
    let aw = rig.app.as_weak();
    mac.on_action(move |a, x, y| aw.unwrap().invoke_toolbar_action(a, x, y));
    flush();
    let w = i_slint_core::window::WindowInner::from_pub(mac.window());
    let mut pressed = false;
    for e in E::find_by_element_type_name(&mac, "IconBtn") {
        let (p, s) = (e.absolute_position(), e.size());
        if s.width <= 0.0 { continue; }
        let position = LogicalPoint::new(p.x + s.width / 2.0, p.y + s.height / 2.0);
        w.process_mouse_input(MouseEvent::Moved { position, touch_finger_id: 0 });
        flush();
        if mac.get_tip_text() == "Compare A/B" {
            let button = PointerEventButton::Left;
            w.process_mouse_input(MouseEvent::Pressed { position, button, click_count: 1, touch_finger_id: 0 });
            w.process_mouse_input(MouseEvent::Released { position, button, click_count: 1, touch_finger_id: 0 });
            flush();
            pressed = true;
            break;
        }
    }
    assert!(pressed, "the Mac's bar has the Compare button, saying Compare A/B");
    assert_eq!(asked(&rig), [4], "the Mac's own bar: the outlined photo is opened");
}

/// THE PHOTO VIEW IS UNCHANGED: with the photo view shown every one of the six rows takes its ordinary arm (the Library's
/// command is not run), lit by the photo view's own rule (Zoom 1:1 and Zoom to Fit as the zoom says, the others by the
/// photo), and Compare A|B carries the photo view's check mark.
///
/// FALSIFIER (run red first): `roll_menubar.rs`, `menu_bar_command`: without its first line (the Library's arm runs with
/// the photo view shown).
#[test]
fn in_the_photo_view_the_rows_are_the_photo_view_s() {
    let rig = menu_rig(&["a", "b"], 4);
    library(&rig.app, false);
    for (t, _) in BAR_ROWS {
        assert!(!menu_bar_command(&rig.app, &rig.view, &rig.notices, mm::library_route(t, Some(&bar(&rig))), false), "tag {t}: the ordinary arm");
    }
    assert!(asked(&rig).is_empty());
    let photo = MenuSnapshot { has_photo: true, count: 5, at_fit: true, compare: true, ..Default::default() };
    let lit = BAR_ROWS.map(|(t, _)| mm::enabled_for(t, &photo));
    assert_eq!(lit, [true, true, true, true, true, true], "the photo view's own rule (Compare: both zoom rows live)");
    let single = MenuSnapshot { compare: false, ..photo.clone() };
    assert_eq!(BAR_ROWS.map(|(t, _)| mm::enabled_for(t, &single)), [false, true, true, true, true, true], "at Fit: Zoom to Fit dark");
    let compare = mm::top_menus(&photo).into_iter().flat_map(|(_, items)| items).find(|i| i.tag == mm::TAG_COMPARE).expect("the row");
    assert!(compare.checked, "the photo view's Compare is checked");
}

// Compare A|B from the Library with nothing outlined or chosen, its key there, and Zoom to Fit and the info panel row
// switched off there (the owner, 13 December 2026), on this rig.
#[path = "roll_libcompare_tests.rs"]
mod libcompare;

// In Falcon's full screen: the Library's Photo Grid and Filmstrip rows, its "Exit immersive" row and a photo dropped on
// the window, and the photo view's own info panel, Photo Grid and Filmstrip rows (the owner, 13 December 2026), on this
// rig.
#[path = "roll_libfull_tests.rs"]
mod libfull;

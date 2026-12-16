//! While the Library is shown, the photo view's own parts are not shown and take no input (17 November 2026; brief
//! `memory_archive/rounds/2026-11-15_library_build/BRIEF-B3-library-alone.md`). "The Library is shown" is the window's
//! `library-mounted`; its opposite, `photo-view-shown`, is the ONE property joined into the gates of the photo view's
//! parts (main_window.slint, beside `library-mounted`), and `RollStage` has ONE pointer layer over the roll.
//!
//! Rig tests (Slint's testing backend, no window, no GPU), on the helpers of `library_titlebar_tests.rs` (this file is
//! its child module, so `main.rs` is not touched). What a person SEES is proved by the frames of
//! `platform-tests/stage_look_alone.rs` (`FALCON_LOOK_ALONE=1`): the rig draws nothing.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::ElementHandle as E;
use slint::platform::{Key, WindowEvent};
use slint::ComponentHandle;

use super::{all, boot, by_id, click, flush, hover, mid};
use crate::confirm_dialog::ConfirmKind;
use crate::test_rig::{ask_confirm, key, mouse};
use crate::ui;

type Log = Rc<RefCell<Vec<&'static str>>>;

/// Every callback by which a pointer or a key reaches the photo view's Rust side, written to one log by name.
fn listen(app: &ui::MainWindow) -> Log {
    let log: Log = Rc::default();
    macro_rules! on {
        ($($set:ident($($a:tt),*) => $name:literal;)*) => {$(
            let l = log.clone();
            app.$set(move |$($a),*| l.borrow_mut().push($name));
        )*};
    }
    on! {
        on_photo_clicked(_, _) => "photo-clicked";
        on_pan_start() => "pan-start";
        on_pan_move(_, _) => "pan-move";
        on_zoom_at(_, _, _) => "zoom-at";
        on_stage_hover(_, _) => "stage-hover";
        on_ctx_populate(_, _, _) => "ctx-populate";
        on_review_menu_populate(_, _, _) => "review-menu-populate";
        on_film_clicked(_, _) => "film-clicked";
        on_film_drag_start() => "film-drag-start";
        on_film_scroll(_) => "film-scroll";
        on_navigate(_) => "navigate";
        on_navigate_step(_) => "navigate-step";
        on_sel_jump(_) => "sel-jump";
        on_grid_photo_clicked(_) => "grid-photo-clicked";
        on_sel_gesture(_, _, _) => "sel-gesture";
        on_key_typed(_, _) => "key-typed";
        on_toggle_fullscreen() => "toggle-fullscreen";
        on_delete_key() => "delete-key";
        on_undo() => "undo";
        on_redo() => "redo";
        on_copy_shortcut() => "copy-shortcut";
        on_toggle_hud() => "toggle-hud";
        on_select_all_displayed() => "select-all-displayed";
        on_clear_selection() => "clear-selection";
        on_escape_pressed() => "escape-pressed";
        on_toggle_sel_panel() => "toggle-sel-panel";
        on_toggle_compare() => "toggle-compare";
        on_compare_set_active(_) => "compare-set-active";
        on_compare_toggle_pin(_) => "compare-toggle-pin";
    }
    log
}

/// The photo view left "full": the filmstrip shown, the grid dock open, the Review panel open, the info card open,
/// zoomed in and panned, on the eighth photo.
fn full(app: &ui::MainWindow) {
    app.set_photo_ready(true);
    app.set_cur_idx(7);
    app.set_film_visible(true);
    app.set_grid_open(true);
    app.set_info_open(true);
    app.set_sel_open(true);
    app.set_zoom(2.5);
    app.set_pan_x(31.0);
    app.set_pan_y(-17.0);
    flush();
}

/// What the row "nothing is closed or reset" reads: the photo view's state the window holds.
fn state(app: &ui::MainWindow) -> String {
    format!(
        "photo {} zoom {} pan {},{} film {} grid {} dock {} review {} info {} compare {} full screen {} menus {}{}{} tip {:?}",
        app.get_cur_idx(),
        app.get_zoom(),
        app.get_pan_x(),
        app.get_pan_y(),
        app.get_film_visible(),
        app.get_grid_open(),
        app.get_grid_dock_w(),
        app.get_sel_open(),
        app.get_info_open(),
        app.get_compare(),
        app.get_immersive(),
        app.get_ctx_open(),
        app.get_sel_ctx_open(),
        app.get_sort_open(),
        app.global::<ui::Tip>().get_text(),
    )
}

fn library(app: &ui::MainWindow, on: bool) {
    app.set_library_view(on);
    flush();
}

fn looks(app: &ui::MainWindow, glass: bool) {
    app.set_glass_on(glass);
    app.set_stage_under_on(glass);
    app.set_title_bar_way(0); // "Today", what the rows on this helper test (no longer the default since 27 November 2026)
    flush();
}

fn button(app: &ui::MainWindow, x: f32, y: f32, button: i_slint_core::items::PointerEventButton, down: bool) {
    use i_slint_core::input::MouseEvent;
    let position = i_slint_core::lengths::LogicalPoint::new(x, y);
    mouse(
        app,
        if down {
            MouseEvent::Pressed { position, button, click_count: 1, touch_finger_id: 0 }
        } else {
            MouseEvent::Released { position, button, click_count: 1, touch_finger_id: 0 }
        },
    );
}

/// Clicks, a double click, a right click, a drag and pointer moves over a grid of points of the viewing row (the
/// window below the title bar: the stage, the grid dock and its divider, the filmstrip's place, both edges).
fn sweep(app: &ui::MainWindow) {
    use i_slint_core::items::PointerEventButton::{Left, Right};
    let size = app.window().size().to_logical(1.0);
    let (mut y, top) = (size.height - 3.0, 47.0);
    while y > top {
        let mut x = 3.0;
        while x < size.width {
            hover(app, x, y);
            click(app, x, y);
            click(app, x, y); // the second of a double click
            button(app, x, y, Right, true);
            button(app, x, y, Right, false);
            button(app, x, y, Left, true);
            hover(app, x + 23.0, y - 11.0);
            hover(app, x + 41.0, y - 19.0);
            button(app, x + 41.0, y - 19.0, Left, false);
            x += 79.0;
        }
        y -= 53.0;
    }
    hover(app, size.width / 2.0, 300.0); // at rest in the middle of the viewing row
}

fn chord(app: &ui::MainWindow, mods: &[Key], text: &str) {
    for &m in mods {
        app.window().dispatch_event(WindowEvent::KeyPressed { text: m.into() });
    }
    key(app, text);
    for &m in mods.iter().rev() {
        app.window().dispatch_event(WindowEvent::KeyReleased { text: m.into() });
    }
    flush();
}

/// Every key of the photo view: next and previous, first and last, the grid's rows, the marks and ratings, rotate,
/// zoom, Compare and its two keys, the Review and info keys, delete, full screen, the developer overlay, undo, redo,
/// copy, select all, deselect, and a bare Escape and Enter.
fn photo_keys(app: &ui::MainWindow) {
    for k in [Key::RightArrow, Key::LeftArrow, Key::Home, Key::End, Key::UpArrow, Key::DownArrow, Key::Tab, Key::Delete, Key::Backspace, Key::F11, Key::F12, Key::Escape, Key::Return] {
        key(app, k);
    }
    for k in ["1", "2", "3", "4", "5", "0", "p", "x", "u", "r", "l", "z", "c", "s", "i", "f", "n", " "] {
        key(app, k);
    }
    chord(app, &[Key::Control], "z");
    chord(app, &[Key::Control, Key::Shift], "z");
    chord(app, &[Key::Control], "y");
    chord(app, &[Key::Control], "c");
    chord(app, &[Key::Control], "a");
    chord(app, &[Key::Control], "d");
}

fn mounted(app: &ui::MainWindow, id: &str) -> usize {
    E::find_by_element_id(app, &format!("MainWindow::{id}")).count()
}

/// THE LIBRARY TAKES NO POINTER INPUT FOR THE PHOTO VIEW. In the photo view the sweep reaches the photo (a click, a
/// drag, the right click's menu, the pointer's place), which shows that the sweep is one that can; in the Library, over
/// the same window in the same "full" state, nothing of the photo view hears it: no callback, no menu, no tooltip, no
/// state changed (the dock's width included: its divider lies in the sweep). Both looks.
///
/// FALSIFIERS: drop `visible: root.photo-view-shown;` from `stage` AND `rollpointer` from `RollStage` (roll.slint): the
/// photo under the roll hears the clicks (either alone holds it: see the row below for the layer's own); drop
/// `&& root.photo-view-shown` from `film-drawn`: the filmstrip takes its clicks; drop it from the Review panel's
/// `visible`: a click in the panel.
#[test]
fn the_library_takes_no_pointer_input_for_the_photo_view() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        full(&app);
        app.set_sel_open(false); // the panel covers the stage's left: without it the sweep reaches more of the photo
        flush();
        let log = listen(&app);
        sweep(&app);
        let heard = log.borrow().clone();
        for want in ["photo-clicked", "pan-start", "ctx-populate", "stage-hover"] {
            assert!(heard.contains(&want), "glass {glass}: in the photo view the sweep reaches `{want}` ({heard:?})");
        }

        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        full(&app);
        let log = listen(&app);
        library(&app, true);
        let before = state(&app);
        sweep(&app);
        assert_eq!(*log.borrow(), Vec::<&str>::new(), "glass {glass}: in the Library nothing of the photo view hears the pointer");
        assert_eq!(state(&app), before, "glass {glass}: nothing of the photo view's state moved");
    }
}

/// THE ROLL'S OWN POINTER LAYER, AND THE WHEEL THROUGH IT. `rollpointer` covers the whole roll (the later jobs give it
/// the roll's hover and click), and a wheel step over the roll still moves the roll's scroller by exactly that step.
///
/// FALSIFIERS (roll.slint): remove `rollpointer` (not mounted); end its `scroll-event` with a plain `accept` (it
/// stands above `rollflick`, so the scroller does not move).
#[test]
fn the_roll_has_one_pointer_layer_and_the_wheel_still_scrolls_it() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        full(&app);
        library(&app, true);
        app.set_roll_band_h(5000.0);
        flush();
        let roll = by_id(&app, "MainWindow::rollstage");
        let layer = by_id(&app, "RollStage::rollpointer");
        assert_eq!(layer, roll, "glass {glass}: the layer is the roll's whole rectangle");
        let (x, y) = mid(roll);
        hover(&app, x, y);
        mouse(
            &app,
            i_slint_core::input::MouseEvent::Wheel {
                position: i_slint_core::lengths::LogicalPoint::new(x, y),
                delta_x: 0.0,
                delta_y: -120.0,
                phase: i_slint_core::input::TouchPhase::Cancelled,
            },
        );
        assert_eq!(app.get_roll_band_y(), -120.0, "glass {glass}: the wheel moves the roll");
    }
}

/// THE PHOTO VIEW'S KEYS DO NOTHING IN THE LIBRARY, AND THE KEYS THAT ARE NOT THE PHOTO'S STAY. In the photo view the
/// keys reach Rust (the same list, so the list is one that can). In the Library none does but the full view's three
/// (F11 and the configured full-view key, both in the list, reach the window's one full-view action; the row below
/// has them), and no state moves. What
/// stays: Escape closes the title bar's open menu or panel (the Sort menu, Settings) and nothing else; in Settings a
/// key being captured for a shortcut goes to Rust, and Escape cancels the capture there; Enter answers a dialog.
///
/// Stage 5 (part A): the keys bound to the five mark actions, and Ctrl+Z / Ctrl+Y, are the Library's too now; and R and
/// Shift+R (the brief LTURN, 24 November 2026), which turn the roll's photos; and Compare A|B's key C (the owner, 13
/// December 2026: "16 only C works the other 2 are disabled for now"), while Z and I still do nothing there.
///
/// FALSIFIERS (main_window.slint, `keys`): remove the arm `root.library-mounted && !root.library-key-stays(e)`: the
/// photo view's keys reach Rust; forward every key in the Library's `key-typed` line (`library-mark-key` dropped); call `root.escape-pressed()` in the Library as in the photo view: a bare Escape
/// reaches Rust (where it clears the selection and closes a floating info card).
#[test]
fn the_photo_view_s_keys_do_nothing_in_the_library() {
    let app = boot(1200.0, 800.0);
    full(&app);
    let log = listen(&app);
    photo_keys(&app);
    let heard = log.borrow().clone();
    for want in ["navigate", "sel-jump", "key-typed", "delete-key", "toggle-fullscreen", "toggle-hud", "escape-pressed", "undo", "redo", "copy-shortcut", "select-all-displayed", "clear-selection"] {
        assert!(heard.contains(&want), "in the photo view the keys reach `{want}` ({heard:?})");
    }

    let app = boot(1200.0, 800.0);
    full(&app);
    let log = listen(&app);
    library(&app, true);
    let before = state(&app);
    photo_keys(&app);
    // Stage 5 (part A, 22 November 2026; P5): the nine keys bound to the mark actions reach `key-typed` (where Rust
    // marks the roll), and Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z reach Undo and Redo; every other photo view key does nothing.
    let mut want = vec!["toggle-fullscreen"];
    // The nine mark keys, R (the brief LTURN: it turns the roll's photos), Compare's key C and the Review panel's key (the
    // interface part 2).
    want.extend(["key-typed"; 12]);
    want.extend(["toggle-fullscreen", "undo", "redo", "redo"]);
    assert_eq!(log.take(), want, "F11 and the full-view shortcut reach the shared window action; the mark keys and Undo, Redo");
    assert_eq!(state(&app), before, "no key moved the photo view's state");

    // The keys that stay.
    app.set_sort_open(true);
    key(&app, Key::Escape);
    assert!(!app.get_sort_open(), "Escape closes the Sort menu");
    app.set_settings_open(true);
    flush();
    key(&app, Key::Escape);
    assert!(!app.get_settings_open(), "Escape closes Settings");
    assert_eq!(*log.borrow(), Vec::<&str>::new(), "and neither went to the photo view's Escape");
    assert_eq!(state(&app), before);
    app.set_settings_open(true);
    app.set_capture_armed(true);
    flush();
    key(&app, "q");
    assert_eq!(*log.borrow(), vec!["key-typed"], "a key being captured for a shortcut goes to Rust");
    key(&app, Key::Escape);
    assert_eq!(*log.borrow(), vec!["key-typed", "escape-pressed"], "Escape cancels the capture in Rust");
    assert!(app.get_settings_open(), "and Settings stays for the next Escape");
    app.set_capture_armed(false);
    app.set_settings_open(false);
    ask_confirm(&app, ConfirmKind::EmptyRejected);
    flush();
    key(&app, Key::Return);
    assert_eq!(app.get_confirm_kind(), 0, "Enter answers a dialog");
    assert_eq!(state(&app), before);
}

/// COMING BACK: Library, the whole sweep and every key there, then Photo: the photo view's state is the one it was
/// left in, and its parts are mounted again where they were (the filmstrip, the dock, the Review panel).
///
/// FALSIFIER: close the Review panel on the way in (`root.sel-open = false;` in the `library` arm of
/// `toolbar-action`), or gate the dock's `if` instead of its `visible` so the stage's width changes under the roll.
#[test]
fn coming_back_the_photo_view_is_as_it_was_left() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        full(&app);
        let _log = listen(&app);
        let parts = |app: &ui::MainWindow| ["stage", "fsinner", "griddock", "selwrap"].map(|id| by_id(app, &format!("MainWindow::{id}")));
        library(&app, false); // the photo view
        let (before, placed, stage_w) = (state(&app), parts(&app), app.get_stage_w());
        let s = all(&app, "SectionChip")[2];
        click(&app, mid(s).0, mid(s).1);
        assert!(app.get_library_mounted(), "glass {glass}: the Library button");
        hover(&app, 600.0, 300.0);
        assert_eq!(state(&app), before, "glass {glass}: entering the Library closes and resets nothing");
        assert_eq!(app.get_stage_w(), stage_w, "glass {glass}: the stage keeps its width under the roll");
        sweep(&app);
        photo_keys(&app);
        let t = all(&app, "ViewSwitch")[0];
        click(&app, t.0 + t.2 * 0.25, t.1 + t.3 / 2.0);
        assert!(!app.get_library_mounted(), "glass {glass}: the switch's Photo half");
        hover(&app, 600.0, 300.0);
        assert_eq!(state(&app), before, "glass {glass}: the photo view is as it was left");
        assert_eq!(parts(&app), placed, "glass {glass}: its parts are where they were");
    }
}

/// THE TITLE BAR IN THE LIBRARY. Since stage 5, the interface part 2 (22 November 2026), the Review panel works over the
/// Library: a click on Review toggles its panel there and a click on a count chip opens the panel over the roll. A/B
/// Compare in the Library opens a photo in the photo view's Compare (`roll_view_rows.rs`, its rows); this rig has no
/// roll, so there is no photo to open: the button is dark and a click on it toggles nothing (what a press with a photo
/// to open does is `roll_view_rows_tests.rs`'s). Each button is found by the tooltip it says under the pointer, so the
/// tooltips are shown to stay. Settings and Open answer as before. Back in the photo view Review and Compare answer
/// again, and a count chip opens the Review panel again.
///
/// FALSIFIERS: drop the Library's `compare` line from `toolbar-action` (main_window.slint) together with the
/// `root.compare-in-library ?` branch of Compare's `enabled` (toolbar.slint): Compare toggles in the Library; add
/// `if root.library-mounted && action == "review" { return; }` to `toolbar-action`: Review does nothing in the Library.
#[test]
fn in_the_library_review_opens_its_panel_and_compare_with_no_photo_to_open_toggles_nothing() {
    let app = boot(1440.0, 900.0);
    let log = listen(&app);
    library(&app, true);
    let tip = || app.global::<ui::Tip>().get_text().to_string();
    // A title-bar button by the tooltip it says under the pointer (so the tooltips are shown to stay).
    let find = |kind: &str, says: &str| -> (f32, f32) {
        for r in all(&app, kind).into_iter().filter(|r| r.1 < 44.0 && r.2 > 0.0) {
            hover(&app, mid(r).0, mid(r).1);
            if tip() == says {
                return mid(r);
            }
        }
        panic!("no {kind} in the title bar says `{says}`")
    };
    let review = find("IconBtn", "Review");
    let compare = find("IconBtn", "Compare A/B");
    let (picks, rejects) = count_chips(&app);
    for (x, y) in [review, compare, mid(picks), mid(rejects)] {
        click(&app, x, y);
    }
    // Stage 5, the interface part 2 (22 November 2026): the Review panel works over the Library, so the Review button
    // reaches its toggle and a count chip opens the panel there; A/B Compare has no photo to open here.
    assert_eq!(*log.borrow(), vec!["toggle-sel-panel"], "Review toggles its panel in the Library; Compare does nothing");
    assert!(app.get_sel_open(), "and a count chip opens the Review panel over the roll");
    app.set_sel_open(false);
    assert!(app.get_library_mounted());
    let (sx, sy) = find("IconBtn", "Settings");
    click(&app, sx, sy);
    assert!(app.get_settings_open(), "Settings answers in the Library");
    click(&app, sx, sy);
    assert!(!app.get_settings_open());
    let (ox, oy) = find("IconBtn", "Folders panel");
    click(&app, ox, oy);
    assert!(app.get_folders_panel_open(), "the folder icon answers in the Library");
    click(&app, ox, oy);
    assert!(!app.get_folders_panel_open());
    library(&app, false);
    hover(&app, 700.0, 300.0);
    log.borrow_mut().clear(); // (the pointer's place on the photo, which the photo view hears again)
    click(&app, review.0, review.1);
    click(&app, compare.0, compare.1);
    assert_eq!(*log.borrow(), vec!["toggle-sel-panel", "toggle-compare"], "both answer again in the photo view");
    let picks = find("HudChip", "Picks — open Review"); // (the row is laid out again around the three section buttons)
    click(&app, picks.0, picks.1);
    assert!(app.get_sel_open(), "and a count chip opens the Review panel again");
}

/// The title bar's two count chips, Picks and Rejects: the last two `HudChip`s of the row, left to right.
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
fn count_chips(app: &ui::MainWindow) -> ((f32, f32, f32, f32), (f32, f32, f32, f32)) {
    let mut chips: Vec<_> = all(app, "HudChip").into_iter().filter(|r| r.1 < 44.0 && r.2 > 0.0).collect();
    chips.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!(chips.len() >= 3, "the counter and the two count chips: {chips:?}");
    (chips[chips.len() - 2], chips[chips.len() - 1])
}

/// THE TWO COUNT CHIPS TAKE NO POINTER IN THE LIBRARY (19 November 2026; brief `BRIEF-B3-kind-fixes.md` item 5). Their
/// kind is a count chip that is switched off; the reference is the same two chips under a dialog (`hit: !root.immersive
/// && !root.modal-blocking`, toolbar.slint: "the dead state is VISIBLE rather than discovered by clicking"). In the
/// photo view the pointer over each brings its tooltip; in the Library, where they are at 35 % and a click opens
/// nothing, the pointer over them brings none (no hover, so no hand pointer and no tooltip), and a click opens nothing.
/// Both looks.
///
/// FALSIFIER (toolbar.slint): drop `&& !root.library-view` from the picks chip's `hit` (its tooltip in the Library; run
/// red at BASE).
#[test]
fn the_count_chips_take_no_pointer_in_the_library() {
    for glass in [false, true] {
        let app = boot(1440.0, 900.0);
        looks(&app, glass);
        let tip = || app.global::<ui::Tip>().get_text().to_string();
        let says = |r: (f32, f32, f32, f32)| {
            hover(&app, 700.0, 300.0);
            app.global::<ui::Tip>().set_text("".into());
            hover(&app, mid(r).0, mid(r).1);
            tip()
        };
        library(&app, false);
        let (picks, rejects) = count_chips(&app);
        assert_eq!((says(picks), says(rejects)), ("Picks — open Review".into(), "Rejects — open Review".into()), "glass {glass}: their tooltips in the photo view");
        library(&app, true);
        let (picks, rejects) = count_chips(&app);
        // Stage 5, the interface part 2: the chips take the pointer in the Library too (they open the panel over it).
        assert_eq!((says(picks), says(rejects)), ("Picks — open Review".into(), "Rejects — open Review".into()), "glass {glass}: the same tooltips in the Library");
        for r in [picks, rejects] {
            click(&app, mid(r).0, mid(r).1);
        }
        assert!(app.get_sel_open() && app.get_library_mounted(), "glass {glass}: a click opens the Review panel over the Library");
        app.set_sel_open(false);
    }
}

/// "SCROLL TO CURRENT" IS GREYED IN THE LIBRARY (19 November 2026; brief `BRIEF-B3-kind-fixes.md` item 4). Its kind is a
/// menu command that moves a surface, and the reference is the row's own rule (main_window.slint, the comment above
/// it): "With neither on screen the row is greyed: lit, it would move nothing observable." In the Library the
/// filmstrip and the grid dock are not drawn while their settings stay on, so the row is greyed there with either or
/// both of them on; back in the photo view it is lit again.
///
/// FALSIFIER (main_window.slint): drop `root.photo-view-shown && ` from the row's `enabled` (lit in the Library; run red
/// at BASE).
#[test]
fn scroll_to_current_is_greyed_in_the_library() {
    let lit = |app: &ui::MainWindow| {
        app.set_sort_open(true);
        hover(app, 700.0, 300.0);
        let e = E::find_by_element_type_name(app, "MenuItem")
            .find(|e| e.accessible_label().is_some_and(|l| l == "Scroll to current"))
            .expect("the row Scroll to current");
        let on = e.accessible_enabled().expect("MenuItem publishes accessible-enabled");
        app.set_sort_open(false);
        flush();
        on
    };
    for (film, grid) in [(true, false), (false, true), (true, true)] {
        let app = boot(1440.0, 900.0);
        app.set_film_visible(film);
        app.set_grid_open(grid);
        library(&app, false);
        assert!(lit(&app), "film {film}, grid {grid}: lit in the photo view");
        library(&app, true);
        assert!(!lit(&app), "film {film}, grid {grid}: greyed in the Library");
        library(&app, false);
        assert!(lit(&app), "film {film}, grid {grid}: lit again in the photo view");
    }
}

/// F11, AND ON THE MAC CONTROL-COMMAND-F, TOGGLE THE FULL VIEW IN THE LIBRARY (19 November 2026; brief
/// `BRIEF-B3-kind-fixes.md` item 6). The kind is the full-view command; the reference is the two arms of the window's
/// key ladder (main_window.slint, `keys`), each gated by `!root.modal-open-fs`. In the Library each reaches the
/// window's full-view action once, Control-Command-F only where the window has the Mac's own controls
/// (`native-window-controls`), as in the photo view; with a dialog open (Settings, one of `modal-open-fs`'s terms)
/// neither does. F12 stays the photo view's.
///
/// FALSIFIERS (main_window.slint, `keys`, the Library's arm): drop its `Key.F11` line (nothing in the Library; run red
/// at BASE); drop `if (!root.modal-open-fs)` from it (the full view under Settings); drop
/// `root.native-window-controls &&` from its Control-Command-F line (the chord on Windows).
#[test]
fn f11_and_control_command_f_toggle_the_full_view_in_the_library() {
    let app = boot(1200.0, 800.0);
    let log = listen(&app);
    library(&app, true);
    key(&app, Key::F11);
    assert_eq!(log.take(), vec!["toggle-fullscreen"], "F11 in the Library");
    chord(&app, &[Key::Control, Key::Meta], "f");
    assert_eq!(log.take(), Vec::<&str>::new(), "Control-Command-F is not a Windows key");
    app.set_native_window_controls(true);
    flush();
    chord(&app, &[Key::Control, Key::Meta], "f");
    assert_eq!(log.take(), vec!["toggle-fullscreen"], "Control-Command-F with the Mac's own window controls");
    key(&app, Key::F12);
    assert_eq!(log.take(), Vec::<&str>::new(), "F12 stays the photo view's");
    app.set_settings_open(true);
    flush();
    assert!(app.get_modal_open_fs());
    key(&app, Key::F11);
    chord(&app, &[Key::Control, Key::Meta], "f");
    assert_eq!(log.take(), Vec::<&str>::new(), "neither under a dialog");
}

/// THE ROLL REACHES THE VIEWING ROW'S LOWER EDGE with the filmstrip left shown (no room is kept for it), in both looks,
/// and the filmstrip is back under the stage in the photo view.
///
/// FALSIFIER: drop `&& root.photo-view-shown` from `film-drawn` (main_window.slint): the roll ends 102 px above the
/// window's lower edge.
#[test]
fn the_roll_reaches_the_window_s_lower_edge() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        full(&app);
        assert_eq!(mounted(&app, "fsinner"), 1, "glass {glass}: the filmstrip is shown in the photo view");
        library(&app, true);
        let r = by_id(&app, "MainWindow::rollstage");
        assert_eq!((r.0, r.1 + r.3, r.2), (0.0, 800.0, 1200.0), "glass {glass}: the roll to the window's lower edge, the whole width");
        assert_eq!(mounted(&app, "fsinner"), 0, "glass {glass}: no filmstrip over the roll");
        assert_eq!(app.get_film_band(), 0.0, "glass {glass}: and no band kept for it");
        library(&app, false);
        assert_eq!(mounted(&app, "fsinner"), 1, "glass {glass}: the filmstrip again in the photo view");
        assert_eq!(app.get_film_band(), 102.0);
    }
}

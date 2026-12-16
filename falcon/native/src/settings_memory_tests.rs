//! SETTINGS REOPENS WHERE IT WAS LEFT, WITH ITS FOLDS, WHILE FALCON RUNS (fix round, job 3, 24 November 2026; brief
//! `memory_archive/rounds/2026-11-15_library_build/BRIEF-FX-3-settings-reopens-where-it-was-left.md`). The owner (24
//! November 2026): "I found it annoying to need to scroll down every time when I opened settings to find the dev
//! section, so a location and expand state memory could be helpful [...] so that I can resume at the last location in
//! settings after I left it [...] and such memory clears when falcon is closed".
//!
//! Rig tests (Slint's testing backend, no window on screen, no GPU) on `test_rig`. The window keeps where Settings was
//! left (`settings-left-k`, `settings-left-off` in `ui/main_window.slint`): the section whose caption stood at the
//! view's top, as the section list reads it, and how far the view's top stood from that caption. Each open with no
//! card asked for lands there through `setflick`'s binding; the three developer folds are the window's own properties,
//! no longer closed on open. The first DRAWN frame is proved by the look lane
//! (`platform-tests/stage_look_setmemory.rs`, `FALCON_LOOK_SETMEMORY=<folder>`): the rig draws nothing.
//!
//! FALSIFIERS (each run red, 24 November 2026):
//! - the job's base, where every open starts at the top: every row fails at its first reopen (e.g. "the first pass
//!   after reopening stands where it was left: 0 vs -4117").
//! - a raw pixel offset (`place-off: -self.viewport-y`, the binding `clamp(-(self.left-off), …)`): "the same card
//!   stands at the same place" in `a_section_that_grows_above_the_place_while_settings_is_closed_moves_nothing_under_it`,
//!   and only there.
//! - the three folds closed again in the open arm of `changed settings-open`: "the Advanced fold is still open, Legacy
//!   still closed" here, and the two restated fold rows of `tipgeom_settings_tests.rs`.

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use crate::test_rig::{boot, by_id, click, hover, rect_of, wheel};
use crate::ui;

const W: f32 = 1200.0;
const H: f32 = 720.0;

/// Rest the pointer away from the panel for half a second on Slint's clock (a glide lands).
fn settle(app: &ui::MainWindow) {
    hover(app, 900.0, 300.0);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(500));
    hover(app, 900.0, 300.0);
}

/// Settings' scroll: the column's top less the scroll area's (0 at the top, negative further down).
fn scroll(app: &ui::MainWindow) -> f32 {
    by_id(app, "MainWindow::body").1 - by_id(app, "MainWindow::setflick").1
}

/// The column's height (it changes when a fold opens or a section comes).
fn column(app: &ui::MainWindow) -> f32 {
    by_id(app, "MainWindow::body").3
}

/// An element's top from the scroll area's top (None: not mounted, or clipped out of the view).
fn top(app: &ui::MainWindow, id: &str) -> Option<f32> {
    Some(rect_of(app, &format!("MainWindow::{id}"))?.1 - by_id(app, "MainWindow::setflick").1)
}

/// One wheel event of `dy` over Settings' column, then the glide lands.
fn roll(app: &ui::MainWindow, dy: f32) {
    let f = by_id(app, "MainWindow::setflick");
    wheel(app, f.0 + f.2 / 2.0, f.1 + f.3 / 2.0, dy);
    settle(app);
}

/// The wheel down until `id` stands in the upper third of the view.
fn roll_to(app: &ui::MainWindow, id: &str) {
    let h = by_id(app, "MainWindow::setflick").3;
    for _ in 0..120 {
        if top(app, id).is_some_and(|t| t >= 0.0 && t < h / 3.0) {
            return;
        }
        roll(app, -120.0);
    }
    panic!("the wheel never brought {id} to the top of Settings");
}

/// The wheel to the end of Settings (until it stops moving).
fn roll_to_end(app: &ui::MainWindow) {
    for _ in 0..200 {
        let was = scroll(app);
        roll(app, -600.0);
        if (scroll(app) - was).abs() < 0.01 {
            return;
        }
    }
    panic!("Settings never reached its end");
}

fn close(app: &ui::MainWindow) {
    app.set_settings_open(false);
    settle(app);
    assert!(rect_of(app, "MainWindow::setflick").is_none(), "Settings is closed: its panel is unmounted");
}

/// Settings opened with no card asked for, and ONE pass of the rig with no time elapsed: what its first frame shows.
fn reopen(app: &ui::MainWindow) {
    app.set_settings_open(true);
    hover(app, 900.0, 300.0);
}

/// The settings record as the app saves it (`build_settings` off the window).
fn saved(app: &ui::MainWindow) -> String {
    let s = crate::support::build_settings(
        app,
        true,
        true,
        &std::collections::HashMap::new(),
        "",
        "",
        &[],
        &[],
        "name.asc",
        &[],
        &[],
        &std::collections::BTreeMap::new(),
        false,
        crate::support::INFO_VIEW_STANDARD,
    );
    serde_json::to_string(&s).expect("the record")
}

/// Scroll, fold, close, reopen: the first pass already stands where Settings was left, the fold still open, and it
/// stays; the person's own wheel moves it again and the next reopen comes back THERE; at the top it opens at the top;
/// nothing of it is saved; a new window (a fresh start of Falcon) opens at the top with its folds closed.
#[test]
fn settings_reopens_where_it_was_left_with_its_folds_while_falcon_runs() {
    let app = boot(W, H);
    let record = saved(&app);
    app.set_settings_open(true);
    settle(&app);
    assert_eq!(scroll(&app), 0.0, "premise: the first open of a window is at the top");

    // ── The person opens Advanced and wheels down to it, a little past a caption.
    app.set_dev_advanced_open(true);
    settle(&app);
    roll_to(&app, "devadvancedhead");
    roll(&app, -37.0);
    let (left, head, tall) = (scroll(&app), top(&app, "devadvancedhead").expect("the Advanced header"), column(&app));
    assert!(left < -1000.0, "premise: DEVELOPER is far down Settings ({left})");

    // ── Closed and opened again: the first pass stands where it was left, the fold open with its rows.
    close(&app);
    reopen(&app);
    assert!((scroll(&app) - left).abs() <= 0.5, "the first pass after reopening stands where it was left: {} vs {left}", scroll(&app));
    let h = top(&app, "devadvancedhead");
    assert!(h.is_some_and(|h| (h - head).abs() <= 0.5), "…with the Advanced header where it was: {h:?} vs {head}");
    assert!(app.get_dev_advanced_open() && !app.get_dev_legacy_open(), "the Advanced fold is still open, Legacy still closed");
    assert!((column(&app) - tall).abs() <= 0.5, "…and the Advanced rows are mounted (the column as tall as it was left): {} vs {tall}", column(&app));
    settle(&app);
    assert!((scroll(&app) - left).abs() <= 0.5, "…and it stays there: {} vs {left}", scroll(&app));

    // ── The person's own wheel takes over, and the next reopen comes back to the new place.
    roll(&app, 240.0);
    let moved = scroll(&app);
    assert!(moved > left + 20.0, "a wheel after reopening moves Settings: {moved} vs {left}");
    close(&app);
    reopen(&app);
    assert!((scroll(&app) - moved).abs() <= 0.5, "the next reopen stands at the new place: {} vs {moved}", scroll(&app));

    // ── Folds the person closes stay closed; left at the top, it opens at the top.
    app.set_dev_advanced_open(false);
    for _ in 0..200 {
        if scroll(&app) >= 0.0 {
            break;
        }
        roll(&app, 600.0);
    }
    assert_eq!(scroll(&app), 0.0, "premise: back at the top");
    close(&app);
    reopen(&app);
    assert_eq!(scroll(&app), 0.0, "left at the top, it opens at the top");
    assert!(!app.get_dev_advanced_open(), "a fold closed by the person stays closed");

    // ── Nothing of it is saved: the record is the one before any of it.
    assert_eq!(saved(&app), record, "where Settings was left and its folds are not in the saved settings");
    app.set_settings_open(false);
    drop(app);

    // ── A new window (a fresh start of Falcon): at the top, every fold closed.
    let fresh = boot(W, H);
    fresh.set_settings_open(true);
    hover(&fresh, 900.0, 300.0);
    assert_eq!(scroll(&fresh), 0.0, "a new window opens Settings at the top");
    assert!(!fresh.get_dev_advanced_open() && !fresh.get_dev_legacy_open() && !fresh.get_dev_glass_open(), "…with every fold closed");
    fresh.set_settings_open(false);
}

/// The place is a section and a distance into it, not a pixel offset: while Settings is closed, sections above the
/// place grow (PERFORMANCE's Custom card appears, the mode switched to Custom); on reopening the same card stands at the same place in the view.
#[test]
fn a_section_that_grows_above_the_place_while_settings_is_closed_moves_nothing_under_it() {
    let app = boot(W, H);
    app.set_mode(0);
    app.set_settings_open(true);
    settle(&app);
    roll_to(&app, "devadvancedhead");
    roll(&app, -21.0);
    let (left, head, tall) = (scroll(&app), top(&app, "devadvancedhead").expect("the Advanced header"), column(&app));
    close(&app);
    app.set_mode(3);
    reopen(&app);
    assert!(column(&app) > tall + 100.0, "premise: the column grew above the place: {} vs {tall}", column(&app));
    let h = top(&app, "devadvancedhead");
    assert!(h.is_some_and(|h| (h - head).abs() <= 0.5), "the same card stands at the same place: {h:?} vs {head}");
    assert!(scroll(&app) < left - 100.0, "…the column moved by what came above it: {} vs {left}", scroll(&app));
    settle(&app);
    let h = top(&app, "devadvancedhead");
    assert!(h.is_some_and(|h| (h - head).abs() <= 0.5), "…and it stays there once everything is laid out: {h:?} vs {head}");
    app.set_settings_open(false);
}

/// The place left is kept inside the scroll's range: left at the end of Settings, then the window made taller while it
/// is closed, it opens at the new end with nothing overscrolled; made tall enough to show the whole column, at the top.
#[test]
fn a_place_past_the_end_of_a_taller_window_opens_at_its_end() {
    let app = boot(W, H);
    app.set_settings_open(true);
    settle(&app);
    roll_to_end(&app);
    close(&app);
    app.window().set_size(slint::LogicalSize::new(W, 1400.0));
    reopen(&app);
    let (f, b) = (by_id(&app, "MainWindow::setflick"), by_id(&app, "MainWindow::body"));
    assert!(b.1 <= f.1 + 0.5 && b.1 + b.3 >= f.1 + f.3 - 0.5, "inside the range: no space above the column or under it ({b:?} in {f:?})");
    let end = scroll(&app);
    roll_to_end(&app);
    assert!((scroll(&app) - end).abs() <= 0.5, "…at the new end, where the person's own wheel stops: {end} vs {}", scroll(&app));
    close(&app);
    app.window().set_size(slint::LogicalSize::new(W, 9000.0));
    reopen(&app);
    assert_eq!(scroll(&app), 0.0, "a window that shows the whole column shows it from the top");
    app.set_settings_open(false);
}

/// A way in that asks for a card wins over the place left: the guide's Custom link opens Settings at the Mode card.
/// That landing is then what is on screen, so it is the place left (the main session for the owner, 24 November 2026,
/// `ANSWER-FX3.md`: "Where Settings was left is whatever was on screen when it closed, including a link's landing at
/// the Mode card"); after the person's wheel, the wheel's place is.
#[test]
fn the_guides_link_lands_at_the_mode_card_over_the_place_left_and_is_kept_as_one() {
    let app = boot(W, H);
    app.set_mode(3);
    app.set_settings_open(true);
    settle(&app);
    roll_to(&app, "devadvancedhead");
    let left = scroll(&app);
    close(&app);
    app.set_welcome_open(true);
    settle(&app);
    let link = E::find_by_element_id(&app, "MainWindow::wccustomlink").next().expect("the guide's Custom link");
    let (lp, ls) = (link.absolute_position(), link.size());
    click(&app, lp.x + 20.0, lp.y + ls.height / 2.0);
    hover(&app, 900.0, 300.0);
    assert!(!app.get_welcome_open() && app.get_settings_open(), "the link opens Settings");
    let m = top(&app, "modecard");
    assert!(m.is_some_and(|m| m.abs() <= 1.0), "the Mode card is at the top, not the place left ({left}): {m:?}");
    settle(&app);
    let m = top(&app, "modecard");
    assert!(m.is_some_and(|m| m.abs() <= 1.0), "…and stays there: {m:?}");
    // Closed without a scroll: the landing's place is where Settings was left, so the next open with no card asked for
    // (the toolbar's button) comes back to the Mode card.
    close(&app);
    reopen(&app);
    let m = top(&app, "modecard");
    assert!(m.is_some_and(|m| m.abs() <= 1.0), "closed on the link's landing, the next open stands at the Mode card: {m:?}");
    // The person's wheel takes over from the landing; that place is the one the next open comes back to.
    roll(&app, 120.0);
    let moved = scroll(&app);
    assert!(top(&app, "modecard").is_some_and(|m| m > 20.0), "a wheel after the landing moves Settings");
    close(&app);
    reopen(&app);
    assert!((scroll(&app) - moved).abs() <= 0.5, "the next open with no card asked for stands where the wheel left it: {} vs {moved}", scroll(&app));
    app.set_settings_open(false);
}

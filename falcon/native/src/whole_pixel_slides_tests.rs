//! THE REVIEW PANEL, THE TOAST AND THE EXPORT SHEET SLIDE IN WHOLE SCREEN PIXELS (the owner, 1 December 2026:
//! "build the \"the panel could move in whole screen pixels instead\""; the lag round, item 3). Each enters with a fade
//! and an 8 px slide over 200 ms. The slide's offset is rounded to whole screen pixels and the resting place is left
//! exactly as it was, so the surface steps by whole screen pixels from the place it rests at and no resting place
//! moves at any scale (the Opus review of 2 December: the renderer resamples a cached layer only while its place
//! within a screen pixel changes, `FALCON-CHANGES.md` R5). The window's `win-sf` is set as the app's "before
//! rendering" hook sets it (the rig's scale alone leaves it at 1).

use crate::test_rig::{boot_photo_scaled, find, flush, frame, rect};
use crate::ui;
use std::time::Duration;

/// The surface's place and width in the window, as drawn now.
fn place(app: &ui::MainWindow, id: &str) -> (f32, f32, f32) {
    let found = find(app, id);
    assert_eq!(found.len(), 1, "{id} is mounted");
    let r = rect(&found[0]);
    (r.0, r.1, r.2)
}

/// THE THREE SURFACES SLIDE IN WHOLE SCREEN PIXELS FROM PLACES THAT DO NOT MOVE. At the scales 1.0, 1.25, 1.5 and 2.0,
/// in a window of an odd width (so a centred or right-aligned place falls on a part of a pixel):
/// - with motion off each stands at its resting place as before this round: the Review panel at x 3, the toast 3 px
///   from the right edge, the export sheet centred across, exactly (no rounding of the place itself);
/// - opened with motion on, the clock stepped 16 ms at a time to the end of its 200 ms: every place it stands at is
///   its resting place less a whole number of screen pixels, straight above it; it starts 8 px above, ends at its
///   resting place, moves down only and through several places.
///
/// The Review panel and the export sheet are built only while open, and in this testing window their reveals do not
/// run (Slint works out `sel-reveal` and `export-reveal` first when the surface is built, already at 1, and later keeps
/// the first change's start time while nothing reads them): for those two every picture of the opening stands at the
/// resting place; the slide's own pictures at 125 % and 150 % are the lane's (`FALCON_LOOK_LAG13_SLIDE=1`: layers
/// drawn resampled and drawn again after the stop, counted).
///
/// FALSIFIER (seen red, "the slide's offset on a part of a screen pixel"): each offset unrounded, as before this round
/// (`review_panel.slint` `selpanel`: `y: root.content-top + 3px - (1.0 - root.eff) * 8px;`; the toast's
/// `y: root.content-top + 3px - (1.0 - self.eff-reveal) * 8px;`; the export sheet's `y: (...) - (1.0 - root.export-eff)
/// * 8px;`).
#[test]
fn the_review_panel_the_toast_and_the_export_sheet_slide_in_whole_screen_pixels_from_places_that_do_not_move() {
    type Open = fn(&ui::MainWindow, bool);
    const W: f32 = 1281.0;
    let surfaces: [(&str, &str, bool, Open); 3] = [
        ("the Review panel", "MainWindow::selwrap / ReviewPanel::selpanel", false, |a, on| a.set_sel_open(on)),
        ("the toast", "MainWindow::toastcard", true, |a, on| {
            a.set_toast_text("Copied 12 photos".into());
            a.set_toast_show(on)
        }),
        ("the export sheet", "MainWindow::dlgexp", false, |a, on| a.set_export_open(on)),
    ];
    for scale in [1.0f32, 1.25, 1.5, 2.0] {
        for (name, id, slides, open) in surfaces {
            let boot = || {
                let app = boot_photo_scaled(W, 801.0, scale);
                app.set_win_sf(scale);
                app
            };
            // Its resting place: motion off, opened, at once; across, exactly as before this round.
            let still = boot();
            open(&still, true);
            flush();
            frame(&still);
            let (rx, ry, rw) = place(&still, id);
            let want_x = match name {
                "the Review panel" => 3.0,
                "the toast" => W - rw - 3.0,
                _ => (W - rw) / 2.0,
            };
            assert!((rx - want_x).abs() < 1e-3, "at {scale}: {name} rests at x {want_x} as before, not {rx}");
            // The opening with motion on.
            let app = boot();
            app.set_motion_ui(true);
            open(&app, true);
            flush();
            frame(&app);
            let at = |app: &ui::MainWindow| {
                let (x, y, _) = place(app, id);
                (x, y)
            };
            let mut seen = vec![at(&app)];
            for _ in 0..16 {
                i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
                flush();
                seen.push(at(&app));
            }
            for (x, y) in &seen {
                let off = (ry - y) * scale;
                assert!((off - off.round()).abs() < 2e-3, "at {scale}: {name}: the slide's offset on a part of a screen pixel ({x}, {y}; rests at {ry}): {seen:?}");
                assert!((*x - rx).abs() < 1e-3, "at {scale}: {name} slides straight down: {seen:?}");
            }
            let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3;
            if !slides {
                assert!(seen.iter().all(|p| near(*p, (rx, ry))), "at {scale}: {name} stands at its resting place ({rx}, {ry}): {seen:?}");
                continue;
            }
            assert!(near(seen[0], (rx, ry - 8.0)), "at {scale}: {name}'s slide starts 8 px above its resting place ({rx}, {ry}): {seen:?}");
            assert!(near(*seen.last().unwrap(), (rx, ry)), "at {scale}: {name}'s slide ends at its resting place ({rx}, {ry}): {seen:?}");
            assert!(seen.windows(2).all(|w| w[1].1 >= w[0].1 - 1e-3), "at {scale}: {name} moves down only: {seen:?}");
            let places = seen.iter().map(|p| (p.1 * scale * 8.0).round() as i32).collect::<std::collections::HashSet<_>>().len();
            assert!(places >= 5, "at {scale}: {name} glides through several places, not a jump ({places}): {seen:?}");
        }
    }
}

//! The size switch on the Library's bottom bar (17 November 2026; brief
//! `memory_archive/rounds/2026-11-15_library_build/BRIEF-B3-sizeswitch.md`, values `SPEC-B3-step6bc.md` section 9 with
//! ruling 7, and the main session's rulings of the same day on the icons' pixels and the tooltip above the bar). Only
//! while the Library is shown: the bar's second control, three steps (Small, Medium, Large) that set ONE window value,
//! the tile's width in px (`roll-tile-w`: 94, 190 or 357), saved with the settings. The roll's own change of size is
//! the engine's job and not tested here.
//!
//! Rig tests (Slint's testing backend, no window, no GPU), on the helpers of `library_titlebar_tests.rs` (this file is
//! its child module, so `main.rs` is not touched). `Theme.device-scale` is set to each scale, so the layout is the one
//! that scale produces, in app px. The rig draws nothing: the rows read the tokens' values from `Theme`; that no line
//! is drawn on the track or in the icons is a rule of `slint_rules_tests.rs`.

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use super::{all, boot, by_id, click, flush, hover, mid, rect, whole, R, SCALES};
use crate::ui;

fn looks(app: &ui::MainWindow, glass: bool) {
    app.set_glass_on(glass);
    app.set_stage_under_on(glass);
    flush();
}

/// The Library, then a visit of the whole tree (the roll's stage is made on the first visit).
fn library(app: &ui::MainWindow, on: bool) {
    app.set_library_view(on);
    flush();
    let _ = E::find_by_element_type_name(app, "Image").count();
    flush();
}

fn mounted(app: &ui::MainWindow, id: &str) -> usize {
    E::find_by_element_id(app, id).count()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 2e-3
}

/// Every glide and fade lands, and the tooltip's wait passes.
fn wait(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
    flush();
}

fn width(app: &ui::MainWindow, w: f32) {
    app.set_roll_tile_w(w);
    flush();
    wait(300);
}

const PRESETS: [f32; 3] = [94.0, 190.0, 357.0];
/// The steps' left edges and centres in the track at 100 % (at every scale: `super::size_step_x`).
const STEP_X: [f32; 3] = [3.0, 42.0, 81.0];
const STEP_MID: [f32; 3] = [21.0, 60.0, 99.0];

/// Whether an icon that stands `off` real pixels from its step's centre (at `centre`, real pixels, in the window) is
/// where its rule puts it: on the whole real pixel nearest the centre (`Theme.on-px`), so exactly on it where the
/// icon's size (`size`, real pixels) lets it start on a whole pixel, else half a real pixel off it.
fn on_nearest(centre: f32, size: f32, off: f32) -> bool {
    let left = centre - size / 2.0;
    if (left - left.round()).abs() < 0.01 { off.abs() < 2e-3 } else { (off.abs() - 0.5).abs() < 2e-3 }
}
const ICONS: [&str; 3] = ["SizeSwitch::small", "SizeSwitch::medium", "SizeSwitch::large"];
const WORDS: [&str; 3] = ["Small", "Medium", "Large"];

fn track(app: &ui::MainWindow) -> R {
    by_id(app, "LibraryBottomBar::sizeswitch")
}

/// The chosen step's rectangle and its opacity.
fn step(app: &ui::MainWindow) -> (R, f32) {
    let e = E::find_by_element_id(app, "SizeSwitch::step").next().expect("the chosen step's element");
    (rect(&e), e.computed_opacity())
}

/// The cells of icon `i`: every `SizeGlyph::cell` inside that icon's rectangle.
fn cells(app: &ui::MainWindow, i: usize) -> Vec<R> {
    let icon = by_id(app, ICONS[i]);
    E::find_by_element_id(app, "SizeGlyph::cell")
        .map(|e| rect(&e))
        .filter(|c| c.0 > icon.0 - 0.01 && c.0 + c.2 < icon.0 + icon.2 + 0.01)
        .collect()
}

fn snapshot(app: &ui::MainWindow) -> crate::support::Settings {
    crate::support::build_settings(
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
    )
}

fn stored(json: &str) -> f32 {
    crate::support::normalize_loaded_settings(serde_json::from_str::<crate::support::Settings>(json).unwrap()).roll_tile_w
}

/// THE BAR WITH ITS CONTROLS. 335 x 46 at 100 % (6 + 34 + 8 + 153 + 8 + 120 + 6, the Up button first since 2 December
/// 2026; at the other scales the padding, the Up button's side, the Folder | Timeline switch's width (`library_bottombar_tests.rs`) and the size switch's in whole real pixels:
/// `BAR_PAD_PX`, `size_w`), still centred in the roll's width on a whole real pixel, its lower edge 18 px above the
/// window's; the size switch is 120 x 34 at 100 % (`size_w` x `track_h` at every scale), 8 px after the Folder |
/// Timeline switch. Both looks, the five scales, an even and an odd window.
///
/// FALSIFIERS (library_bar.slint): remove `sizeswitch` from `LibraryBottomBar`'s `row` (165 wide, not mounted);
/// `spacing: 6px` in `row` (the gap); `width: 124px` in `SizeSwitch`; mount `sizeswitch` outside `row` (not 8 px after);
/// `padding: 6px` in `row` (at 125 % 7.5 real pixels).
#[test]
fn the_bar_is_its_padding_and_two_controls_centred_and_the_size_switch_stands_8_px_after_the_first_switch() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        app.set_library_view(false);
        flush();
        assert_eq!(all(&app, "SizeSwitch").len(), 0, "glass {glass}, the photo view: no size switch");
        library(&app, true);
        for (si, s) in SCALES.into_iter().enumerate() {
            let (pad, sw, th) = (super::bar_pad(si), super::size_w(si), super::track_h(si));
            for (w, h) in [(1200.0f32, 800.0f32), (1203.0, 801.0)] {
                let at = format!("glass {glass}, {s}, {w} x {h}");
                app.global::<ui::Theme>().set_device_scale(s);
                app.window().set_size(slint::LogicalSize::new(w, h));
                hover(&app, 100.0, 300.0);
                let (bar, roll) = (by_id(&app, "RollStage::bottombar"), by_id(&app, "MainWindow::rollstage"));
                let (first, size) = (by_id(&app, "LibraryBottomBar::viewswitch"), track(&app));
                assert_eq!(all(&app, "SizeSwitch").len(), 1, "{at}: one size switch");
                assert!(near(bar.2, super::up_w(si) + 8.0 + first.2 + 8.0 + sw + 2.0 * pad) && near(bar.3, th + 2.0 * pad), "{at}: the bar is its padding and its three controls ({bar:?})");
                if s == 1.0 {
                    assert!(near(bar.2, 335.0), "{at}: the bar is 335 x 46 ({bar:?})");
                }
                assert!(near(size.2, sw) && near(size.3, th), "{at}: the size switch is {sw} x {th} ({size:?})");
                if s == 1.0 {
                    assert!(near(size.2, 120.0) && near(size.3, 34.0), "{at}: 120 x 34 at 100 % ({size:?})");
                }
                assert!(near(size.0 - (first.0 + first.2), 8.0) && near(size.1, first.1), "{at}: 8 px after the first switch, on its line ({first:?}, {size:?})");
                assert!(near(first.0 - bar.0, pad + super::up_w(si) + 8.0) && near(bar.0 + bar.2 - size.0 - size.2, pad) && near(size.1 - bar.1, pad), "{at}: the padding, {} real px, the Up button and 8 px before the switch ({bar:?})", super::BAR_PAD_PX[si]);
                let half = 0.5 / s + 2e-3;
                assert!((bar.0 - (roll.0 + (roll.2 - bar.2) / 2.0)).abs() <= half, "{at}: centred in the roll's width ({bar:?} in {roll:?})");
                assert!((bar.1 + bar.3 - (h - 18.0)).abs() <= half, "{at}: the lower edge 18 px above the window's ({bar:?})");
                assert!(whole(bar.0, s) && whole(bar.1, s), "{at}: the bar starts on a whole real pixel ({bar:?})");
            }
        }
    }
}

/// THE SWITCH'S GEOMETRY, ITS ICONS ON THE PIXEL GRID, ITS TOKENS. Both looks, the five scales, each preset chosen:
/// the track 120 x 34 and the chosen step 36 x 28 at x 3, 42 or 81 and y 3 at 100 %; at every scale the track three
/// steps and four distances, ONE distance across and down (the main session for the owner, 19 November 2026: "ONE
/// distance, the same whole number of real pixels on all five sides"), all in whole real pixels (`SIZE_STEP_PX`,
/// `BAR_GAP_PX`, `BAR_TRACK_H_PX`), the step fully shown. At 100, 150 and 200 % each icon stands on the whole real
/// pixel nearest its step's centre (21, 60, 99 by 17 at 100 %): exactly on it where the icon's size allows, else half a
/// real pixel off (at 150 % Small and Large across: 19 and 21 real pixels wide on a step's centre that is a whole
/// pixel), and every rectangle of every icon lies on
/// whole real pixels and is the table's size (real pixels: tile, gap across; tile, gap down):
/// Small 4,1 / 2,2 then 5,2 / 3,3 then 6,4 / 4,4; Medium 6,2 / 4,2 then 9,2 / 6,3 then 12,4 / 8,4; Large 14 x 10,
/// 21 x 15, 28 x 20. The icons at 125 and 175 % are the row after this one's. The tokens of its look keep their values
/// (the track `Theme.dark-glass` and `Theme.well`, the chosen step `Theme.accent`, the icons `Theme.text` and
/// `Theme.text-dim`, the wash `Theme.hover`, corner 8). No line on or inside the track in either look (the owner, 19
/// November 2026: "I did not ask for a rim, so removed it") and none in the icons is the rule
/// `the_bottom_bars_switches_draw_no_line_on_their_tracks` (slint_rules_tests.rs).
///
/// FALSIFIERS (library_bar.slint, `SizeSwitch`): `+ 1px` on `pitch` (the steps' places); `Math.round(38px` in `step-w`;
/// `y: 2px` on `step`; `y: 3px` on `step` (at 125 % 3.75 real pixels down against 4 across);
/// `root.step-w - w` for `(root.step-w - w) / 2` in `icon-x` (not centred). (glyphs.slint, `SizeGlyph`): `Theme.icon-step == 0 ? 3px` in
/// `cw` with `? 2px` in `gx` (Small as drawn at 100 %: its columns on half pixels); drop the `Theme.icon-step == 2`
/// arm of `gx` for Medium (21 wide at 150 %: half pixels); `gy: 3px`.
#[test]
fn the_steps_and_the_icons_are_where_the_table_says_at_every_scale_in_both_looks() {
    // (tile w, gap x, tile h, gap y) in real pixels at 100, 150, 200 %
    let table: [[(f32, f32, f32, f32); 3]; 3] = [
        [(4.0, 1.0, 2.0, 2.0), (5.0, 2.0, 3.0, 3.0), (6.0, 4.0, 4.0, 4.0)],
        [(6.0, 2.0, 4.0, 2.0), (9.0, 2.0, 6.0, 3.0), (12.0, 4.0, 8.0, 4.0)],
        [(14.0, 0.0, 10.0, 0.0), (21.0, 0.0, 15.0, 0.0), (28.0, 0.0, 20.0, 0.0)],
    ];
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        library(&app, true);
        for (si, s) in SCALES.into_iter().enumerate() {
            app.global::<ui::Theme>().set_device_scale(s);
            hover(&app, 100.0, 300.0);
            let (gap, stw) = (super::BAR_GAP_PX[si] / s, super::SIZE_STEP_PX[si] / s);
            for (chosen, w) in PRESETS.iter().enumerate() {
                let at = format!("glass {glass}, {s}, {} chosen", WORDS[chosen]);
                width(&app, *w);
                let tr = track(&app);
                assert!(near(tr.2, super::size_w(si)) && near(tr.3, super::track_h(si)) && whole(tr.2, s) && whole(tr.3, s), "{at}: the track ({tr:?})");
                if s == 1.0 {
                    assert!(near(tr.2, 120.0) && near(tr.3, 34.0), "{at}: 120 x 34 at 100 % ({tr:?})");
                }
                let (st, shown) = step(&app);
                assert!(near(st.2, stw) && near(st.3, super::cell_h(si)) && whole(st.2, s) && whole(st.3, s), "{at}: the chosen step is a step ({st:?})");
                let sx = super::size_step_x(si, chosen);
                assert!(near(st.0 - tr.0, sx) && near(st.1 - tr.1, gap), "{at}: the chosen step at x {sx} and one distance down ({st:?} in {tr:?})");
                if s == 1.0 {
                    assert!(near(sx, STEP_X[chosen]) && near(gap, 3.0), "{at}: at x {} and y 3 at 100 %", STEP_X[chosen]);
                }
                assert_eq!(shown, 1.0, "{at}: the chosen step is fully shown");
                assert_eq!(mounted(&app, "SizeSwitch::wash"), 0, "{at}: no wash at rest");
                let Some(k) = [1.0f32, 1.5, 2.0].iter().position(|g| *g == s) else { continue };
                for i in 0..3 {
                    let at = format!("{at}, the {} icon", WORDS[i]);
                    let icon = by_id(&app, ICONS[i]);
                    let (cx, cy) = mid(icon);
                    let (mx, my) = (tr.0 + super::size_step_x(si, i) + stw / 2.0, tr.1 + super::track_h(si) / 2.0);
                    let (dx, dy) = ((cx - mx) * s, (cy - my) * s);
                    assert!(on_nearest(mx * s, icon.2 * s, dx) && on_nearest(my * s, icon.3 * s, dy), "{at}: on the whole real pixel nearest its step's centre (off by {dx}, {dy} real pixels; {icon:?} in {tr:?})");
                    if s == 1.0 {
                        assert!(dx.abs() < 2e-3 && dy.abs() < 2e-3 && near(mx - tr.0, STEP_MID[i]) && near(my - tr.1, 17.0), "{at}: exactly centred at 100 %");
                    }
                    let n = 3 - i;
                    let c = cells(&app, i);
                    assert_eq!(c.len(), n * n, "{at}: {} rectangles", n * n);
                    let t = table[i][k];
                    let (tw, gx, th, gy) = (t.0 / s, t.1 / s, t.2 / s, t.3 / s);
                    for (k, r) in c.iter().enumerate() {
                        let (col, row) = ((k % n) as f32, (k / n) as f32);
                        assert!(near(r.2, tw) && near(r.3, th), "{at}: rectangle {k} is {tw} x {th} app px ({r:?})");
                        assert!(near(r.0 - icon.0, col * (tw + gx)) && near(r.1 - icon.1, row * (th + gy)), "{at}: rectangle {k} at its column and row ({r:?} in {icon:?})");
                        assert!(whole(r.0, s) && whole(r.1, s) && whole(r.0 + r.2, s) && whole(r.1 + r.3, s), "{at}: rectangle {k} on whole real pixels ({r:?})");
                    }
                    let nf = n as f32;
                    assert!(near(icon.2, nf * tw + (nf - 1.0) * gx) && near(icon.3, nf * th + (nf - 1.0) * gy), "{at}: the icon is its rectangles' whole size ({icon:?})");
                }
            }
        }
    }
    // the tokens' values
    let app = boot(1200.0, 800.0);
    let t = app.global::<ui::Theme>();
    let c = slint::Color::from_argb_u8;
    assert_eq!(t.get_dark_glass(), c(0x8c, 0, 0, 0), "black 55 %");
    assert_eq!(t.get_well(), c(255, 0x0a, 0x0a, 0x0a), "the solid well");
    assert_eq!(t.get_accent(), c(255, 0x3f, 0x8c, 0xff), "the accent");
    assert_eq!(t.get_text(), c(255, 0xf7, 0xf7, 0xf7), "the chosen step's icon");
    assert_eq!(t.get_text_dim(), c(255, 0xcc, 0xcc, 0xcc), "the other icons");
    assert_eq!(t.get_hover(), c(0x26, 255, 255, 255), "the hover wash");
    assert_eq!(t.get_radius_ctrl(), 8.0, "corner 8");
}

/// THE ICONS AT 125 AND 175 % ARE ON WHOLE REAL PIXELS TOO (19 November 2026; brief `BRIEF-B3-kind-fixes.md` item 7).
/// Their kind is a view symbol, and the reference is `FilmViewGlyph` and `GridViewGlyph` (glyphs.slint): one drawing per
/// `Theme.icon-step`, squares and gaps on whole real pixels at every scale. At both scales every rectangle of every
/// icon is whole real pixels and starts on one, with the table's sizes (real pixels: tile, gap across; tile, gap down;
/// the whole icon): 125 % Small 4,2 / 3,2 (16 x 13), Medium 7,3 / 5,3 (17 x 13), Large 17 x 13; 175 % Small 5,4 / 4,3
/// (23 x 18), Medium 11,3 / 7,4 (25 x 18), Large 25 x 18. The steps stand on whole real pixels (the bar's padding is
/// whole real pixels, `BAR_PAD_PX`); each icon stands on the whole real pixel nearest to its step's centre: exactly on
/// it where its size allows, else half a real pixel off (at 125 % Small across, 16 real pixels on a 45 px step, and
/// every icon down, 13 on a 42 px track; at 175 % every icon down, 18 on a 59 px track). Both looks, each preset
/// chosen.
///
/// FALSIFIERS (glyphs.slint, `SizeGlyph`): drop the `Theme.icon-step == 1` arms (the drawn sizes in app px, on quarter
/// pixels; run red at BASE); (library_bar.slint, `SizeSwitch`) `x: 3px + (root.step-w - self.width) / 2;` on `small`
/// (centred without the whole pixel: its columns on parts of a pixel).
#[test]
fn the_icons_at_125_and_175_are_on_whole_real_pixels() {
    // (tile w, gap x, tile h, gap y) in real pixels, Small, Medium, Large; at 125 % and at 175 %
    let table: [[(f32, f32, f32, f32); 2]; 3] = [
        [(4.0, 2.0, 3.0, 2.0), (5.0, 4.0, 4.0, 3.0)],
        [(7.0, 3.0, 5.0, 3.0), (11.0, 3.0, 7.0, 4.0)],
        [(17.0, 0.0, 13.0, 0.0), (25.0, 0.0, 18.0, 0.0)],
    ];
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        library(&app, true);
        for (k, (si, s)) in [(1usize, 1.25f32), (3, 1.75)].into_iter().enumerate() {
            app.global::<ui::Theme>().set_device_scale(s);
            hover(&app, 100.0, 300.0);
            for (chosen, w) in PRESETS.iter().enumerate() {
                width(&app, *w);
                let tr = track(&app);
                for i in 0..3 {
                    let at = format!("glass {glass}, {s}, {} chosen, the {} icon", WORDS[chosen], WORDS[i]);
                    let icon = by_id(&app, ICONS[i]);
                    let (n, t) = (3 - i, table[i][k]);
                    let (tw, gx, th, gy) = (t.0 / s, t.1 / s, t.2 / s, t.3 / s);
                    let nf = n as f32;
                    assert!(near(icon.2, nf * tw + (nf - 1.0) * gx) && near(icon.3, nf * th + (nf - 1.0) * gy), "{at}: the icon is the table's {} x {} real pixels ({icon:?})", (icon.2 * s).round(), (icon.3 * s).round());
                    assert!(whole(icon.0, s) && whole(icon.1, s), "{at}: it starts on a whole real pixel ({icon:?})");
                    let (cx, cy) = mid(icon);
                    let (mx, my) = (tr.0 + super::size_step_x(si, i) + super::SIZE_STEP_PX[si] / s / 2.0, tr.1 + super::track_h(si) / 2.0);
                    let (dx, dy) = ((cx - mx) * s, (cy - my) * s);
                    assert!(on_nearest(mx * s, icon.2 * s, dx) && on_nearest(my * s, icon.3 * s, dy), "{at}: on the whole real pixel nearest its step's centre (off by {dx}, {dy} real pixels)");
                    let c = cells(&app, i);
                    assert_eq!(c.len(), n * n, "{at}: {} rectangles", n * n);
                    for (j, r) in c.iter().enumerate() {
                        let (col, row) = ((j % n) as f32, (j / n) as f32);
                        assert!(near(r.2, tw) && near(r.3, th), "{at}: rectangle {j} is {} x {} real pixels ({r:?})", t.0, t.2);
                        assert!(near(r.0 - icon.0, col * (tw + gx)) && near(r.1 - icon.1, row * (th + gy)), "{at}: rectangle {j} at its column and row ({r:?} in {icon:?})");
                        assert!(whole(r.0, s) && whole(r.1, s) && whole(r.0 + r.2, s) && whole(r.1 + r.3, s), "{at}: rectangle {j} on whole real pixels ({r:?})");
                    }
                }
            }
        }
    }
}

/// A PICK. A click on a step sets `roll-tile-w` to 94, 190 or 357 and lights that step; the pointer over a step that
/// is not chosen brings the wash on that step's shape, over the chosen one none; a sideways drag picks the step under
/// the finger. Medium is the start.
///
/// FALSIFIERS (library_bar.slint): `picked(w) => { }` on `sizeswitch` (nothing set); `i == 0 ? 96px` in `SizeSwitch`'s
/// `pick`; `root.hov != root.sel` dropped from `wash`'s condition (a wash on the chosen step); drop `root.pick(...)`
/// from `moved`. (roll.slint / main_window.slint): drop either `tile-w <=>` line (the window's value does not move).
#[test]
fn a_pick_sets_the_tiles_width_and_lights_its_step() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        library(&app, true);
        hover(&app, 100.0, 300.0);
        assert_eq!(app.get_roll_tile_w(), 190.0, "glass {glass}: Medium is the start");
        let tr = track(&app);
        let at_step = |i: usize| (tr.0 + STEP_MID[i], tr.1 + 17.0);
        for i in [2usize, 0, 1, 2] {
            let (x, y) = at_step(i);
            hover(&app, x, y);
            let wash = by_id(&app, "SizeSwitch::wash");
            assert!(near(wash.0 - tr.0, STEP_X[i]) && near(wash.1 - tr.1, 3.0) && near(wash.2, 36.0) && near(wash.3, 28.0), "glass {glass}: the wash on step {i}'s shape ({wash:?})");
            click(&app, x, y);
            wait(300);
            assert_eq!(app.get_roll_tile_w(), PRESETS[i], "glass {glass}: a click on {} sets the width", WORDS[i]);
            let (st, shown) = step(&app);
            assert!(near(st.0 - tr.0, STEP_X[i]) && shown == 1.0, "glass {glass}: {} is lit ({st:?}, {shown})", WORDS[i]);
            assert_eq!(mounted(&app, "SizeSwitch::wash"), 0, "glass {glass}: no wash on the chosen step");
        }
        // a sideways drag from Large to Small
        {
            use i_slint_core::input::MouseEvent;
            use i_slint_core::items::PointerEventButton;
            use i_slint_core::lengths::LogicalPoint;
            let w = i_slint_core::window::WindowInner::from_pub(app.window());
            let (x0, y) = at_step(2);
            let (x1, _) = at_step(0);
            let button = PointerEventButton::Left;
            w.process_mouse_input(MouseEvent::Pressed { position: LogicalPoint::new(x0, y), button, click_count: 1, touch_finger_id: 0 });
            w.process_mouse_input(MouseEvent::Moved { position: LogicalPoint::new((x0 + x1) / 2.0, y), touch_finger_id: 0 });
            flush();
            assert_eq!(app.get_roll_tile_w(), 190.0, "glass {glass}: the drag passes Medium");
            w.process_mouse_input(MouseEvent::Moved { position: LogicalPoint::new(x1, y), touch_finger_id: 0 });
            w.process_mouse_input(MouseEvent::Released { position: LogicalPoint::new(x1, y), button, click_count: 1, touch_finger_id: 0 });
            flush();
            assert_eq!(app.get_roll_tile_w(), 94.0, "glass {glass}: the drag ends on Small");
        }
    }
}

#[test]
fn settings_migrate_the_old_medium_library_preset() {
    assert_eq!(stored(r#"{"roll_tile_w":154}"#), 190.);
    assert_eq!(stored(r#"{"roll_tile_w":154,"roll_tile_presets_v2":true}"#), 154.);
}

#[test]
fn settings_migrate_the_old_large_library_preset() {
    assert_eq!(stored(r#"{"roll_tile_w":260}"#), 357.);
    assert_eq!(stored(r#"{"roll_tile_w":260,"roll_tile_presets_v2":true}"#), 260.);
}

#[test]
fn settings_keep_library_widths_beyond_large() {
    assert_eq!(stored(r#"{"roll_tile_w":630}"#), 630.);
}

#[test]
fn settings_read_out_of_range_library_widths_as_medium() {
    assert_eq!(stored(r#"{"roll_tile_w":5000}"#), 190.);
}

/// THE VALUE IS REMEMBERED. A saved preset lights its step at startup, including an older file's Large.
/// A missing or out-of-range width starts at Medium, and a saved custom width is kept.
///
/// FALSIFIERS (settings_file.rs): drop `roll_tile_w: app.get_roll_tile_w(),` from `build_settings` for `..` of a default
/// (the pick is not saved); `roll_tile_w: 94.0` in `impl Default for Settings`; drop the range line from
/// `normalize_loaded_settings`.
#[test]
fn the_width_is_saved_with_the_settings_and_read_back_at_the_start() {
    let app = boot(1200.0, 800.0);
    library(&app, true);
    hover(&app, 100.0, 300.0);
    assert_eq!(snapshot(&app).roll_tile_w, 190.0, "the start is saved as Medium");
    let tr = track(&app);
    click(&app, tr.0 + STEP_MID[2], tr.1 + 17.0);
    assert_eq!(snapshot(&app).roll_tile_w, 357.0, "a pick of Large is in the record that is saved");
    let saved = serde_json::to_string(&snapshot(&app)).unwrap();
    assert_eq!(stored(&saved), 357.0, "and it reads back");
    assert_eq!(stored("{}"), 190.0, "an older file has no key: Medium");
    assert_eq!(stored(r#"{"roll_tile_w":20}"#), 190.0, "20 is read as Medium");
    assert_eq!(stored(r#"{"roll_tile_w":5000}"#), 190.0, "5000 is read as Medium");
    assert_eq!(stored(r#"{"roll_tile_w":200}"#), 200.0, "a custom width inside the range is kept");
    assert_eq!((stored(r#"{"roll_tile_w":94}"#), stored(r#"{"roll_tile_w":4096}"#)), (94.0, 4096.0), "the range's two ends");
    // Apply the loaded value as main.rs does before showing the Library.
    for (json, lit, x) in [
        (r#"{"roll_tile_w":260}"#, 357.0f32, STEP_X[2]),
        (r#"{"roll_tile_w":154}"#, 190.0, STEP_X[1]),
        (r#"{"roll_tile_w":20}"#, 190.0, STEP_X[1]),
        (r#"{"roll_tile_w":5000}"#, 190.0, STEP_X[1]),
    ] {
        let app = boot(1200.0, 800.0);
        app.set_roll_tile_w(stored(json));
        library(&app, true);
        hover(&app, 100.0, 300.0);
        wait(300);
        let (st, shown) = step(&app);
        assert_eq!(app.get_roll_tile_w(), lit, "{json}: the window's value");
        assert!(near(st.0 - track(&app).0, x) && shown == 1.0, "{json}: its step is chosen at the start ({st:?}, {shown})");
    }
}

/// NO STEP LIT. A width that is none of the three (200, 95 and 259, as Ctrl + wheel can leave it): the chosen step is
/// not drawn (its opacity is 0); the pointer over every step brings the wash; a pick sets its preset and lights its
/// step again, fully shown, at its place.
///
/// FALSIFIERS (library_bar.slint, `SizeSwitch`): `: 1;` for `: -1;` at the end of `sel` (Medium stays lit);
/// `opacity: 1;` on `step`.
#[test]
fn a_width_that_is_no_preset_lights_no_step_and_a_pick_lights_again() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        library(&app, true);
        hover(&app, 100.0, 300.0);
        for custom in [200.0f32, 95.0, 259.0] {
            width(&app, custom);
            let tr = track(&app);
            assert_eq!(step(&app).1, 0.0, "glass {glass}, {custom}: no chosen step is drawn");
            for i in 0..3 {
                hover(&app, tr.0 + STEP_MID[i], tr.1 + 17.0);
                let wash = by_id(&app, "SizeSwitch::wash");
                assert!(near(wash.0 - tr.0, STEP_X[i]), "glass {glass}, {custom}: every step takes the wash ({wash:?})");
            }
            for i in [0usize, 2] {
                width(&app, custom);
                click(&app, tr.0 + STEP_MID[i], tr.1 + 17.0);
                wait(300);
                let (st, shown) = step(&app);
                assert_eq!(app.get_roll_tile_w(), PRESETS[i], "glass {glass}, {custom}: a pick sets its preset");
                assert!(near(st.0 - tr.0, STEP_X[i]) && shown == 1.0, "glass {glass}, {custom}: and lights its step ({st:?}, {shown})");
            }
        }
    }
}

/// THE TOOLTIPS. `Small`, `Medium`, `Large` through the app's shared tooltip, each centred on its step and standing
/// ABOVE the bar: its lower edge 3 px above the bar's top edge. Both looks. When the pointer leaves, the shared
/// tooltip is as it was for every other host: a title-bar tip stands at y 47 and a positioned host's tip has its top
/// edge on its `cy` (or 3 px inside the window's lower edge), exactly as before this switch existed; and `Tip.above`
/// is cleared in the tooltip itself whenever the text is cleared, whoever set it. Leaving the Library with the pointer
/// on the switch takes its tooltip away.
///
/// FALSIFIERS: (library_bar.slint) `tip-foot: root.absolute-position.y - 10px` on `sizeswitch` (the gap); drop
/// `Tip.above = true;` (the tooltip under its line, clamped at the window's edge); `+ root.hov * 40px` in `Tip.cx`
/// (off its step); `"Big"` for `"Large"`. (main_window.slint) drop the `changed shown-text` line of `tiplayer` (a
/// stale `above` lifts the next host's tip); `Tip.above ? Tip.cy - self.height - 3px` (3 px more); drop the
/// `changed library-mounted` handler (the tip stays after the Library is left).
#[test]
fn the_three_tooltips_stand_above_the_bar_and_every_other_tooltip_is_as_before() {
    let tip_rect = |app: &ui::MainWindow| (app.get_tip_x(), app.get_tip_y(), app.get_tip_w(), app.get_tip_h());
    let tip_shown = |app: &ui::MainWindow| E::find_by_element_id(app, "MainWindow::tiplayer").next().map_or(0.0, |e| e.computed_opacity());
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        let tip = app.global::<ui::Tip>();
        // every other host, before: a title-bar tip and a positioned tip (the values `BASE` gives)
        let others = |when: &str| {
            tip.set_cy(0.0);
            tip.set_cx(600.0);
            tip.set_text("A title-bar tip".into());
            flush();
            wait(1000);
            let t = tip_rect(&app);
            assert!(near(t.1, 47.0) && near(t.0 + t.2 / 2.0, 600.0), "glass {glass}, {when}: a title-bar tip stands at y 47, centred on its cx ({t:?})");
            tip.set_cy(300.0);
            flush();
            let t = tip_rect(&app);
            assert!(near(t.1, 300.0), "glass {glass}, {when}: a positioned tip's top edge is its cy ({t:?})");
            tip.set_cy(790.0);
            flush();
            let t = tip_rect(&app);
            assert!(near(t.1, 800.0 - t.3 - 3.0), "glass {glass}, {when}: a positioned tip low in the window is clamped 3 px inside ({t:?})");
            tip.set_text("".into());
            tip.set_cy(0.0);
            flush();
            assert!(!tip.get_above(), "glass {glass}, {when}: no host is left standing above");
        };
        others("before");
        library(&app, true);
        hover(&app, 100.0, 300.0);
        let (bar, tr) = (by_id(&app, "RollStage::bottombar"), track(&app));
        for i in [0usize, 1, 2, 1] {
            hover(&app, tr.0 + STEP_MID[i], tr.1 + 17.0);
            wait(1000);
            let t = tip_rect(&app);
            assert_eq!(tip.get_text(), WORDS[i], "glass {glass}: the word of step {i}");
            assert_eq!(tip_shown(&app), 1.0, "glass {glass}: the tooltip shows after its wait");
            assert!((t.0 + t.2 / 2.0 - (tr.0 + STEP_MID[i])).abs() < 0.01, "glass {glass}, {}: centred on its step ({t:?} in {tr:?})", WORDS[i]);
            assert!(near(t.1 + t.3, bar.1 - 3.0), "glass {glass}, {}: its lower edge 3 px above the bar's top ({t:?}, {bar:?})", WORDS[i]);
        }
        // the pointer leaves: the channel is as it was
        hover(&app, 100.0, 300.0);
        assert_eq!((tip.get_text().as_str(), tip.get_cy(), tip.get_above()), ("", 0.0, false), "glass {glass}: the tip, its line and `above` are cleared when the pointer leaves");
        others("after the switch's tip");
        // a stale `above` cannot outlive its text, whoever set it
        tip.set_above(true);
        tip.set_text("x".into());
        flush();
        tip.set_text("".into());
        flush();
        assert!(!tip.get_above(), "glass {glass}: the tooltip itself clears `above` with the text");
        others("after a host that did not reset `above`");
        // leaving the Library under the pointer
        hover(&app, tr.0 + STEP_MID[0], tr.1 + 17.0);
        assert_eq!(tip.get_text(), "Small");
        library(&app, false);
        assert_eq!((tip.get_text().as_str(), tip.get_cy(), tip.get_above()), ("", 0.0, false), "glass {glass}: the tip goes with the Library");
        others("after the Library is left");
    }
}

/// THE POINTER AND THE WHEEL. A click on the size switch does not reach the roll (the view and the roll's place are
/// unchanged; only the width is set), and the wheel over it still scrolls the roll.
///
/// FALSIFIER (library_bar.slint): give `SizeSwitch`'s `ta` a `scroll-event(e) => { accept }` (the roll does not move).
#[test]
fn the_wheel_over_the_size_switch_moves_the_roll_and_a_click_on_it_does_not_reach_it() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        library(&app, true);
        app.set_roll_band_h(5000.0);
        hover(&app, 100.0, 300.0);
        let tr = track(&app);
        let bar = by_id(&app, "RollStage::bottombar");
        assert!(tr.0 >= bar.0 && tr.0 + tr.2 <= bar.0 + bar.2 && by_id(&app, "LibraryBottomBar::guard") == bar, "glass {glass}: the switch lies inside the bar's guard");
        let before = (app.get_library_view(), app.get_roll_band_y());
        for m in STEP_MID {
            click(&app, tr.0 + m, tr.1 + 17.0);
        }
        click(&app, tr.0 + 40.5, tr.1 + 1.0); // between two steps, on the track's edge
        assert_eq!((app.get_library_view(), app.get_roll_band_y()), before, "glass {glass}: a click on the switch changes nothing of the roll");
        let (x, y) = (tr.0 + STEP_MID[1], tr.1 + 17.0);
        hover(&app, x, y);
        i_slint_core::window::WindowInner::from_pub(app.window()).process_mouse_input(i_slint_core::input::MouseEvent::Wheel {
            position: i_slint_core::lengths::LogicalPoint::new(x, y),
            delta_x: 0.0,
            delta_y: -120.0,
            phase: i_slint_core::input::TouchPhase::Cancelled,
        });
        flush();
        assert_eq!(app.get_roll_band_y(), -120.0, "glass {glass}: the wheel over the size switch moves the roll");
    }
}

//! The Library's bottom bar in Timeline (19 November 2026; brief
//! `memory_archive/rounds/2026-11-15_library_build/BRIEF-B4-step6-drawing.md`, values `SPEC-B4-step6-drawings.md` sections
//! 1 to 3, the boundary of `CODEX-TIMELINE-VIEW-WIRING-42.md`): the Folder | Timeline switch shows the side the window
//! asks for and a pick goes to the window (`roll-timeline`, `roll-pick-timeline`); while Timeline is asked for, the levels
//! (Years, Months, Days, All photos: `roll-timeline-level`, `roll-levels-ready`, `roll-pick-level`) stand 8 px after the
//! switch and the bar grows; on Months and Years the size switch is not shown; above the bar the note "Putting the dates
//! in order…" (`roll-putting-dates-in-order`) and the quiet reading line (`roll-date-progress-on`, its two texts).
//!
//! Rig tests (Slint's testing backend, no window, no GPU), on the helpers of `library_titlebar_tests.rs` (this file is
//! its child module, so `main.rs` is not touched). No Rust handler is wired: each row sets the window's properties as
//! Rust would and records what the drawing calls. `Theme.device-scale` is set to each scale, so the layout is the one
//! that scale produces, in app px. The rig draws nothing: what only the markup can hold (the reading line's surface is
//! `SolidPanel`'s, no line on the levels' track) is in `slint_rules_tests.rs`; the note's and the line's glass with the
//! new glass, and their solid look without it, are `library_glass_tests.rs`'s.

use std::{cell::RefCell, rc::Rc, time::Duration};

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use super::{boot, by_id, click, flush, hover, whole, R, SCALES};
use crate::ui;

fn looks(app: &ui::MainWindow, glass: bool) {
    app.set_glass_on(glass);
    app.set_stage_under_on(glass);
    flush();
}

/// The Library, then a visit of the whole tree (the roll's stage is made on the first visit).
fn library(app: &ui::MainWindow) {
    app.set_library_view(true);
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

/// Every glide and fade of that length lands.
fn wait(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
    flush();
}

/// Reads the moving values (the chosen cell's place, the note's and the line's opacity) so that each change starts its
/// animation now, then lets `ms` pass.
fn settle(app: &ui::MainWindow, ms: u64) {
    for id in ["LevelSwitch::chosen", "FolderTimelineSwitch::side", "RollStage::datenote", "RollStage::dateline"] {
        if let Some(e) = E::find_by_element_id(app, id).next() {
            let _ = (e.absolute_position(), e.computed_opacity());
        }
    }
    wait(ms);
}

/// The opacity `id` is drawn with: 0 while it is not visible (an element with `visible: false` is not found).
fn opacity(app: &ui::MainWindow, id: &str) -> f32 {
    E::find_by_element_id(app, id).next().map_or(0.0, |e| e.computed_opacity())
}

/// A sideways drag of the left button through `points`, released on the last.
fn drag(app: &ui::MainWindow, points: &[(f32, f32)]) {
    use i_slint_core::input::MouseEvent;
    use i_slint_core::items::PointerEventButton;
    use i_slint_core::lengths::LogicalPoint;
    let w = i_slint_core::window::WindowInner::from_pub(app.window());
    let button = PointerEventButton::Left;
    let (x0, y0) = points[0];
    hover(app, x0, y0);
    w.process_mouse_input(MouseEvent::Pressed { position: LogicalPoint::new(x0, y0), button, click_count: 1, touch_finger_id: 0 });
    for (x, y) in &points[1..] {
        w.process_mouse_input(MouseEvent::Moved { position: LogicalPoint::new(*x, *y), touch_finger_id: 0 });
        flush();
    }
    let (x1, y1) = *points.last().unwrap();
    w.process_mouse_input(MouseEvent::Released { position: LogicalPoint::new(x1, y1), button, click_count: 1, touch_finger_id: 0 });
    flush();
}

/// The Folder | Timeline switch's track width in real pixels per scale of `SCALES` (`library_bottombar_tests.rs`).
const SWITCH_PX: [f32; 5] = [153.0, 192.0, 231.0, 267.0, 306.0];

/// THE LEVELS IN REAL PIXELS, per scale of `SCALES` (100, 125, 150, 175, 200 %), by `FolderTimelineSwitch`'s rule: a
/// cell is the whole number nearest to the drawn 82.25 px (at 200 % 164.5 rounds up), the one distance the whole number
/// that keeps the track (four cells and five distances) nearest its drawn 344 px; the track follows.
const LGAP_PX: [f32; 5] = [3.0, 4.0, 5.0, 5.0, 6.0];
const LCELL_PX: [f32; 5] = [82.0, 103.0, 123.0, 144.0, 165.0];

/// The distance, the cell's width and the track's width at scale `i` of `SCALES`, in app px.
fn lgeo(i: usize) -> (f32, f32, f32) {
    let s = SCALES[i];
    (LGAP_PX[i] / s, LCELL_PX[i] / s, (4.0 * LCELL_PX[i] + 5.0 * LGAP_PX[i]) / s)
}

const WORDS: [&str; 4] = ["LevelSwitch::years-word", "LevelSwitch::months-word", "LevelSwitch::days-word", "LevelSwitch::all-word"];

/// Falsifier: put back an untranslated default on the bar or any of the four level captions.
#[test]
fn chinese_timeline_switch_and_levels_use_the_bundled_pack() {
    let app = boot(1280.0, 800.0);
    slint::select_bundled_translation("zh-CN").unwrap();
    library(&app);
    app.set_roll_timeline(true);
    flush();
    for (id, expected) in ["FolderTimelineSwitch::folder-word", "FolderTimelineSwitch::timeline-word"]
        .into_iter().chain(WORDS).zip(["文件夹", "时间线", "年", "月", "日", "所有照片"])
    {
        let label = E::find_by_element_id(&app, id).next().unwrap().accessible_label().unwrap();
        assert_eq!(label.as_str(), expected, "{id}");
    }
    slint::select_bundled_translation("en").unwrap();
}

/// The middle of cell `c` (0 Years to 3 All photos) of the levels' track `t` at scale `i`.
fn cell_mid(t: R, i: usize, c: usize) -> (f32, f32) {
    let (gap, cell, _) = lgeo(i);
    (t.0 + gap + c as f32 * (cell + gap) + cell / 2.0, t.1 + super::track_h(i) / 2.0)
}

/// Records each call of a callback.
fn recorder<T: 'static>() -> (Rc<RefCell<Vec<T>>>, impl Fn(T) + 'static) {
    let v = Rc::new(RefCell::new(Vec::new()));
    let w = v.clone();
    (v, move |x| w.borrow_mut().push(x))
}

/// THE SWITCH SHOWS THE SIDE ASKED FOR, AND A PICK GOES TO THE WINDOW. Timeline is no longer held: the pointer over it
/// brings the wash; a click on it calls `roll-pick-timeline(true)`, and the chosen side stays on Folder until the window
/// asks for Timeline (`roll-timeline`, which Rust sets), then stands on Timeline; a click on Folder calls it with false;
/// a sideways drag from Folder onto Timeline calls it with true. Both looks.
///
/// FALSIFIERS (library_bar.slint): `in property <bool> timeline-held: true;` in `FolderTimelineSwitch` (the old hold:
/// no wash, no call); `picked(t) => { }` on `viewswitch` (no call); `timeline: false;` on `viewswitch` (the side the
/// window asks for is not shown). (main_window.slint) drop `timeline: root.roll-timeline;` from `rollstage`.
#[test]
fn the_switch_shows_the_side_asked_for_and_a_pick_goes_to_the_window() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        let (picks, rec) = recorder::<bool>();
        app.on_roll_pick_timeline(rec);
        library(&app);
        hover(&app, 100.0, 300.0);
        let sides = |app: &ui::MainWindow| {
            let sw = by_id(app, "LibraryBottomBar::viewswitch");
            (sw, (sw.0 + 39.0, sw.1 + 17.0), (sw.0 + 114.0, sw.1 + 17.0))
        };
        let (sw, _, timeline) = sides(&app);
        hover(&app, timeline.0, timeline.1);
        assert_eq!(mounted(&app, "FolderTimelineSwitch::wash"), 1, "glass {glass}: the wash over Timeline, which can be chosen");
        click(&app, timeline.0, timeline.1);
        assert_eq!(*picks.borrow(), vec![true], "glass {glass}: a click on Timeline asks the window for it");
        settle(&app, 400);
        let side = by_id(&app, "FolderTimelineSwitch::side");
        assert!(near(side.0 - sw.0, 3.0), "glass {glass}: the side shown is the window's (still Folder) ({side:?})");
        app.set_roll_timeline(true);
        flush();
        settle(&app, 400);
        let (sw, folder, _) = sides(&app);
        let side = by_id(&app, "FolderTimelineSwitch::side");
        assert!(near(side.0 - sw.0, 78.0), "glass {glass}: the window asks for Timeline: the side stands on it ({side:?} in {sw:?})");
        click(&app, folder.0, folder.1);
        assert_eq!(*picks.borrow(), vec![true, false], "glass {glass}: a click on Folder asks for Folder");
        app.set_roll_timeline(false);
        flush();
        settle(&app, 400);
        let (_, folder, timeline) = sides(&app);
        drag(&app, &[folder, ((folder.0 + timeline.0) / 2.0 + 10.0, folder.1), timeline]);
        assert_eq!(*picks.borrow(), vec![true, false, true], "glass {glass}: a sideways drag onto Timeline asks for it");
    }
}

/// THE LEVELS: FOUR EQUAL CELLS, ONE DISTANCE, WHOLE REAL PIXELS. In Timeline, both looks, the five scales: the track
/// is four cells and five distances (`LGAP_PX`, `LCELL_PX`), 34 high (`BAR_TRACK_H_PX` in real pixels); the chosen
/// cell, on the level the window asks for (`roll-timeline-level`: 3 Years, 2 Months, 1 Days, 0 All photos, left to
/// right), is a cell, 28 high at 100 %, one distance from the track's top and bottom (the main session for the owner,
/// 19 November 2026: "ONE distance, the same whole number of real pixels on all five sides"); the four places it takes
/// leave the five distances across (the track's left edge to the first cell,
/// between the cells, the last cell to the right edge) each one distance in whole real pixels; each word is centred on
/// its cell within 0.01 px, on the track's middle line. (Every level is made ready here, `roll-levels-ready` 4, which
/// only a row sets, so the chosen cell can stand on each.) No line on or inside the track's edge in either look (the
/// owner, 19 November 2026: "I did not ask for a rim, so removed it") is the rule
/// `the_bottom_bars_switches_draw_no_line_on_their_tracks` (slint_rules_tests.rs).
///
/// FALSIFIERS (library_bar.slint, `LevelSwitch`): `root.gap + i * root.cell-w` in `cell-x` (a middle gap of 0);
/// `/ 4px` for `/ 5px` in `gap` (not the nearest); `82px` for `82.25px` in `cell-w` (at 125 % 102.5: half pixels);
/// `3 - root.level` read as `root.level` in `sel` (the chosen cell on the mirror place); `y: 2px` on `chosen`;
/// `x: root.cell-x(2)` on `months-word`; `y: 3px` on `chosen` (at 125 % 3.75 real pixels down against 4 across).
#[test]
fn the_levels_are_four_equal_cells_one_distance_apart_in_whole_real_pixels() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        library(&app);
        app.set_roll_timeline(true);
        app.set_roll_levels_ready(4);
        flush();
        for (i, s) in SCALES.into_iter().enumerate() {
            let (gap, cellw, trackw) = lgeo(i);
            app.global::<ui::Theme>().set_device_scale(s);
            hover(&app, 100.0, 300.0);
            let mut cells = [(0.0f32, 0.0f32, 0.0f32, 0.0f32); 4];
            for level in 0..4 {
                let at = format!("glass {glass}, {s}, level {level}");
                app.set_roll_timeline_level(level);
                flush();
                settle(&app, 400);
                let t = by_id(&app, "LibraryBottomBar::levels");
                assert!(near(t.2, trackw) && near(t.3, super::track_h(i)) && whole(t.2, s) && whole(t.3, s), "{at}: the track, four cells and five distances ({t:?})");
                let c = by_id(&app, "LevelSwitch::chosen");
                assert!(near(c.2, cellw) && near(c.3, super::cell_h(i)) && whole(c.2, s) && whole(c.3, s), "{at}: the chosen cell is a cell ({c:?})");
                assert!(near(c.1 - t.1, gap) && near(t.1 + t.3 - c.1 - c.3, gap), "{at}: one distance from the track's top and bottom ({c:?} in {t:?})");
                cells[3 - level as usize] = (c.0 - t.0, c.1, c.2, c.3);
                for (k, id) in WORDS.iter().enumerate() {
                    let w = by_id(&app, id);
                    let (cx, cy) = cell_mid(t, i, k);
                    assert!((w.0 + w.2 / 2.0 - cx).abs() < 0.01 && (w.1 + w.3 / 2.0 - cy).abs() < 0.01, "{at}: {id} centred on its cell ({w:?}, {cx}, {cy})");
                    assert!(w.2 > 10.0 && w.2 < cellw, "{at}: {id} inside its cell ({w:?})");
                }
            }
            let at = format!("glass {glass}, {s}");
            let across = [
                cells[0].0,
                cells[1].0 - (cells[0].0 + cells[0].2),
                cells[2].0 - (cells[1].0 + cells[1].2),
                cells[3].0 - (cells[2].0 + cells[2].2),
                trackw - (cells[3].0 + cells[3].2),
            ];
            for d in across {
                assert!(near(d, gap) && whole(d, s), "{at}: the five distances across are one, {} real px ({across:?})", LGAP_PX[i]);
            }
            if s == 1.0 {
                assert!(near(trackw, 343.0), "{at}: 343 px at 100 % (the drawn 344 with whole cells)");
            }
        }
    }
}

/// A HELD LEVEL. With the window's `roll-levels-ready` at 2 (Days and All photos have layouts), Years and Months are
/// held: the pointer over either brings no wash, a click on either and a sideways drag onto them call nothing; a ready
/// level takes the wash and a click on it calls `roll-pick-level` with its level, a drag onto another ready one with
/// that one's. Raised to 4 (a row only), Years takes the wash and a click calls 3. Both looks.
///
/// FALSIFIERS (library_bar.slint, `LevelSwitch`): `return true;` in `can` (`roll-levels-ready` ignored: a wash over
/// Years, a call of 3); drop `if (root.can(i))` from `pick` (a click on Years calls 3); drop `&& root.can(root.hov)` from
/// the wash's condition (a wash over Years). (roll.slint) `levels-ready: 4;` on `bottombar`.
#[test]
fn a_held_level_takes_no_wash_and_picks_nothing_and_a_ready_level_picks() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        let (picks, rec) = recorder::<i32>();
        app.on_roll_pick_level(rec);
        library(&app);
        app.set_roll_timeline(true);
        flush();
        hover(&app, 100.0, 300.0);
        settle(&app, 400);
        assert_eq!(app.get_roll_levels_ready(), 2, "the window's default: two levels ready");
        let t = by_id(&app, "LibraryBottomBar::levels");
        let at = |c: usize| cell_mid(t, 0, c);
        for c in [0usize, 1] {
            hover(&app, at(c).0, at(c).1);
            assert_eq!(mounted(&app, "LevelSwitch::wash"), 0, "glass {glass}: no wash over held cell {c}");
            click(&app, at(c).0, at(c).1);
        }
        drag(&app, &[at(2), at(1), at(0)]);
        assert!(picks.borrow().is_empty(), "glass {glass}: a held level picks nothing, by a click or a drag ({:?})", picks.borrow());
        hover(&app, at(2).0, at(2).1);
        assert_eq!(mounted(&app, "LevelSwitch::wash"), 1, "glass {glass}: the wash over Days, which is ready");
        click(&app, at(2).0, at(2).1);
        assert_eq!(*picks.borrow(), vec![1], "glass {glass}: a click on Days calls 1");
        app.set_roll_timeline_level(1);
        flush();
        settle(&app, 400);
        drag(&app, &[at(2), at(3)]);
        assert_eq!(*picks.borrow(), vec![1, 0], "glass {glass}: a drag onto All photos calls 0");
        app.set_roll_levels_ready(4);
        flush();
        hover(&app, at(0).0, at(0).1);
        assert_eq!(mounted(&app, "LevelSwitch::wash"), 1, "glass {glass}: ready, Years takes the wash");
        click(&app, at(0).0, at(0).1);
        assert_eq!(*picks.borrow(), vec![1, 0, 3], "glass {glass}: ready, a click on Years calls 3");
    }
}

/// THE BAR'S WIDTH, IN EACH STATE. Both looks, the five scales, an even and an odd window. Folder: the padding + the Up
/// button + 8 + the switch + 8 + the size switch + the padding, no levels (335 at 100 %; the padding and the size switch in whole real
/// pixels, `BAR_PAD_PX` and `size_w`; the bar's height the padding twice and `BAR_TRACK_H_PX`). Timeline with Days or All photos: the levels 8 px after the
/// switch and the size switch 8 px after the levels (686 at 100 %). Timeline with Months or Years (which only a row can
/// set today): no size switch (558 at 100 %). Each time the bar is centred in the roll's width within half a real pixel,
/// starts on a whole real pixel and keeps its lower edge 18 px above the window's. The width changes at once: each state
/// is measured with no time passed since the change (the bar has no rule of its own for a change of its contents: its
/// width is its row's).
///
/// FALSIFIERS (library_bar.slint, `LibraryBottomBar`): `if true : sizeswitch` (the size switch on Months);
/// `if root.timeline || true : levels` (the levels in Folder); `spacing: 6px` in `row`; (roll.slint) drop `Theme.on-px`
/// from `bararea`'s `x` (half a pixel in the odd window at 100 %).
#[test]
fn the_bar_grows_by_the_levels_in_timeline_and_loses_the_size_switch_on_months_and_years() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        library(&app);
        app.set_roll_levels_ready(4);
        for (i, s) in SCALES.into_iter().enumerate() {
            let (sw, lv) = (SWITCH_PX[i] / s, lgeo(i).2);
            let (pad, zw, bh) = (super::bar_pad(i), super::size_w(i), super::track_h(i) + 2.0 * super::bar_pad(i));
            for (w, h) in [(1200.0f32, 800.0f32), (1203.0, 801.0)] {
                app.global::<ui::Theme>().set_device_scale(s);
                app.window().set_size(slint::LogicalSize::new(w, h));
                for (state, timeline, level) in [("Folder", false, 0), ("Days", true, 1), ("All photos", true, 0), ("Months", true, 2), ("Years", true, 3)] {
                    let at = format!("glass {glass}, {s}, {w} x {h}, {state}");
                    app.set_roll_timeline(timeline);
                    app.set_roll_timeline_level(level);
                    flush();
                    hover(&app, 100.0, 300.0);
                    let (bar, roll) = (by_id(&app, "RollStage::bottombar"), by_id(&app, "MainWindow::rollstage"));
                    let first = by_id(&app, "LibraryBottomBar::viewswitch");
                    let size_shown = mounted(&app, "LibraryBottomBar::sizeswitch") == 1;
                    let levels_shown = mounted(&app, "LibraryBottomBar::levels") == 1;
                    let up = super::up_w(i) + 8.0; // the Up button first (drift item 2)
                    let want = match state {
                        "Folder" => up + sw + 8.0 + zw + 2.0 * pad,
                        "Days" | "All photos" => up + sw + 8.0 + lv + 8.0 + zw + 2.0 * pad,
                        _ => up + sw + 8.0 + lv + 2.0 * pad,
                    };
                    assert_eq!(levels_shown, timeline, "{at}: the levels only in Timeline");
                    assert_eq!(size_shown, state != "Months" && state != "Years", "{at}: the size switch hidden only on Months and Years");
                    assert!(near(bar.2, want) && near(bar.3, bh), "{at}: the bar is {want} x {bh} ({bar:?})");
                    if s == 1.0 {
                        let px = match state { "Folder" => 335.0, "Days" | "All photos" => 686.0, _ => 558.0 };
                        assert!(near(bar.2, px), "{at}: {px} px at 100 % ({bar:?})");
                    }
                    if levels_shown {
                        let l = by_id(&app, "LibraryBottomBar::levels");
                        assert!(near(l.0 - (first.0 + first.2), 8.0) && near(l.1, first.1), "{at}: the levels 8 px after the switch ({first:?}, {l:?})");
                        if size_shown {
                            let z = by_id(&app, "LibraryBottomBar::sizeswitch");
                            assert!(near(z.0 - (l.0 + l.2), 8.0), "{at}: the size switch 8 px after the levels ({l:?}, {z:?})");
                        }
                    }
                    let half = 0.5 / s + 2e-3;
                    assert!((bar.0 - (roll.0 + (roll.2 - bar.2) / 2.0)).abs() <= half, "{at}: centred in the roll's width ({bar:?} in {roll:?})");
                    assert!((bar.1 + bar.3 - (h - 18.0)).abs() <= half, "{at}: the lower edge 18 px above the window's ({bar:?})");
                    assert!(whole(bar.0, s) && whole(bar.1, s), "{at}: the bar starts on a whole real pixel ({bar:?})");
                }
            }
        }
    }
}

const LINE: &str = "Reading dates: 18400 of about 240000 · a few minutes";
const CLOUD: &str = "38 only in the cloud stay on their file date";

/// THE NOTE. Not due: not shown. Due (`roll-putting-dates-in-order`): it appears as the app's tooltip does, after the
/// tooltip's wait (600 ms) and its 90 ms fade, the same with "Interface motion" on or off; it goes at once. Its box is
/// its words and the tooltip's padding (16 across, 8 down), centred across on the bar within half a real pixel, its
/// lower edge 8 px above the bar's top (its top on a whole real pixel). The five scales, both looks.
///
/// FALSIFIERS (library_bar.slint, `DatesNote`): `delay: 0ms` (it shows before the tooltip's wait); `- 8px` read as
/// `- 3px` in roll.slint's `datenote` (its place). (main_window.slint) drop
/// `putting-dates: root.roll-putting-dates-in-order;` (never shown).
#[test]
fn the_note_shows_as_a_tooltip_does_8_px_above_the_bar_centred() {
    for glass in [false, true] {
        for motion in [false, true] {
            let app = boot(1200.0, 800.0);
            looks(&app, glass);
            app.set_motion_ui(motion);
            library(&app);
            app.set_roll_timeline(true);
            flush();
            hover(&app, 100.0, 300.0);
            wait(1000);
            let at = format!("glass {glass}, motion {motion}");
            assert_eq!(opacity(&app, "RollStage::datenote"), 0.0, "{at}: not due, not shown");
            app.set_roll_putting_dates_in_order(true);
            flush();
            settle(&app, 300);
            assert_eq!(opacity(&app, "RollStage::datenote"), 0.0, "{at}: during the tooltip's wait, not yet");
            wait(400);
            assert_eq!(opacity(&app, "RollStage::datenote"), 1.0, "{at}: after the wait and the fade, shown");
            for s in SCALES {
                app.global::<ui::Theme>().set_device_scale(s);
                hover(&app, 100.0, 300.0);
                let (n, bar, words) = (by_id(&app, "RollStage::datenote"), by_id(&app, "RollStage::bottombar"), by_id(&app, "DatesNote::notetext"));
                let at = format!("{at}, {s}");
                let half = 0.5 / s + 2e-3;
                assert!(near(n.2, words.2 + 16.0) && near(n.3, words.3 + 8.0), "{at}: its words and the tooltip's padding ({n:?}, {words:?})");
                assert!(near(words.0 - n.0, 8.0) && near(words.1 - n.1, 4.0), "{at}: the words 8 px in and 4 px down ({words:?} in {n:?})");
                assert!((n.0 + n.2 / 2.0 - (bar.0 + bar.2 / 2.0)).abs() <= half, "{at}: centred across on the bar ({n:?}, {bar:?})");
                assert!((n.1 + n.3 - (bar.1 - 8.0)).abs() <= half && whole(n.1, s), "{at}: its lower edge 8 px above the bar's top ({n:?}, {bar:?})");
            }
            app.set_roll_putting_dates_in_order(false);
            flush();
            assert_eq!(opacity(&app, "RollStage::datenote"), 0.0, "{at}: it goes at once");
        }
    }
}

/// THE READING LINE. Not due: not shown. Due (`roll-date-progress-on`): 30 px high, its lower edge 6 px above the bar's
/// top, centred across on the bar within half a real pixel (its top on a whole real pixel); the dot 8 x 8, 14 px from
/// the left, centred down; the text 30 px from the left (the dot, then 8 px) and 12 px before the right edge; with the
/// second text (`roll-date-cloud-text` not empty) that text 12 px after the first and 12 px before the right edge. It
/// fades as the floating label does: with "Interface motion" on in `Theme.anim-fast` (half shown halfway), off at once.
/// The five scales, both looks. That its surface is `SolidPanel`'s (no fill or shadow of its own, as `FloatHeading`'s)
/// is the rule `the_librarys_floating_surfaces_are_solid_panel` (slint_rules_tests.rs).
///
/// FALSIFIERS (library_bar.slint, `ReadingLine`): `x: 28px` on `progress`; `+ 12px` dropped at the end of `width`;
/// `height: 32px`; drop `root.shown-cloud != "" ?` (the second text's room with no text). (roll.slint) `- 8px` for
/// `- 6px` on `dateline`'s `y`.
#[test]
fn the_reading_line_is_6_px_above_the_bar_centred_its_dot_and_texts_in_place() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        library(&app);
        app.set_roll_timeline(true);
        flush();
        hover(&app, 100.0, 300.0);
        assert_eq!(opacity(&app, "RollStage::dateline"), 0.0, "glass {glass}: not due, not shown");
        app.set_roll_date_progress_text(LINE.into());
        app.set_roll_date_progress_on(true);
        flush();
        assert_eq!(opacity(&app, "RollStage::dateline"), 1.0, "glass {glass}: due, shown at once with Interface motion off");
        for s in SCALES {
            app.global::<ui::Theme>().set_device_scale(s);
            for cloud in ["", CLOUD] {
                let at = format!("glass {glass}, {s}, cloud {:?}", cloud);
                app.set_roll_date_cloud_text(cloud.into());
                flush();
                hover(&app, 100.0, 300.0);
                let (l, bar) = (by_id(&app, "RollStage::dateline"), by_id(&app, "RollStage::bottombar"));
                let (dot, p) = (by_id(&app, "ReadingLine::dot"), by_id(&app, "ReadingLine::progress"));
                let half = 0.5 / s + 2e-3;
                assert!(near(l.3, 30.0), "{at}: 30 px high ({l:?})");
                assert!((l.0 + l.2 / 2.0 - (bar.0 + bar.2 / 2.0)).abs() <= half, "{at}: centred across on the bar ({l:?}, {bar:?})");
                assert!((l.1 + l.3 - (bar.1 - 6.0)).abs() <= half && whole(l.1, s), "{at}: its lower edge 6 px above the bar's top ({l:?}, {bar:?})");
                assert!(near(dot.2, 8.0) && near(dot.3, 8.0) && near(dot.0 - l.0, 14.0) && near(dot.1 - l.1, 11.0), "{at}: the dot 8 x 8, 14 px in, centred down ({dot:?} in {l:?})");
                assert!(near(p.0 - l.0, 30.0), "{at}: the text 30 px from the left ({p:?} in {l:?})");
                let right = if cloud.is_empty() {
                    p
                } else {
                    let c = by_id(&app, "ReadingLine::cloudtext");
                    assert!(near(c.0 - (p.0 + p.2), 12.0), "{at}: the second text 12 px after the first ({p:?}, {c:?})");
                    c
                };
                assert!(near(l.0 + l.2 - (right.0 + right.2), 12.0), "{at}: 12 px before the right edge ({right:?} in {l:?})");
            }
        }
        app.set_roll_date_progress_on(false);
        app.set_roll_date_progress_text("".into());
        app.set_roll_date_cloud_text("".into());
        flush();
        assert_eq!(opacity(&app, "RollStage::dateline"), 0.0, "glass {glass}: off, gone at once with Interface motion off");
        // with Interface motion on: the floating label's fade (its opacity read once at rest, so the fade starts from it)
        app.set_motion_ui(true);
        flush();
        settle(&app, 500);
        assert_eq!(opacity(&app, "RollStage::dateline"), 0.0, "glass {glass}: at rest, off");
        app.set_roll_date_progress_text(LINE.into());
        app.set_roll_date_progress_on(true);
        flush();
        settle(&app, 50);
        let mid = opacity(&app, "RollStage::dateline");
        assert!(mid > 0.2 && mid < 0.8, "glass {glass}: halfway through its fade ({mid})");
        wait(200);
        assert_eq!(opacity(&app, "RollStage::dateline"), 1.0, "glass {glass}: shown after the fade");
    }
}

/// BOTH AT ONCE, AND NEITHER TAKES THE POINTER. With the note and the line both due, the note stands above the line,
/// 6 px between them (within half a real pixel), both centred on the bar. A click on the note's middle and on the
/// line's middle each reaches the roll under them (`roll-tile-pointer`, a press and a release each). Both looks, the
/// five scales.
///
/// FALSIFIERS: (roll.slint) `bararea.y - 8px` alone in `datenote`'s `y` (the note on the line); (library_bar.slint) a
/// `TouchArea {}` in `DatesNote` or in `ReadingLine` (the click stops there).
#[test]
fn both_at_once_the_note_stands_6_px_above_the_line_and_neither_takes_the_pointer() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        let (presses, rec) = recorder::<bool>();
        app.on_roll_tile_pointer(move |down, _, _, _| rec(down));
        library(&app);
        app.set_roll_timeline(true);
        app.set_roll_putting_dates_in_order(true);
        app.set_roll_date_progress_text(LINE.into());
        app.set_roll_date_cloud_text(CLOUD.into());
        app.set_roll_date_progress_on(true);
        flush();
        hover(&app, 100.0, 300.0);
        settle(&app, 1000);
        for s in SCALES {
            app.global::<ui::Theme>().set_device_scale(s);
            hover(&app, 100.0, 300.0);
            let at = format!("glass {glass}, {s}");
            let (n, l, bar) = (by_id(&app, "RollStage::datenote"), by_id(&app, "RollStage::dateline"), by_id(&app, "RollStage::bottombar"));
            let half = 0.5 / s + 2e-3;
            assert_eq!((opacity(&app, "RollStage::datenote"), opacity(&app, "RollStage::dateline")), (1.0, 1.0), "{at}: both shown");
            assert!((n.1 + n.3 - (l.1 - 6.0)).abs() <= half, "{at}: the note 6 px above the line ({n:?}, {l:?})");
            for b in [n, l] {
                assert!((b.0 + b.2 / 2.0 - (bar.0 + bar.2 / 2.0)).abs() <= half, "{at}: centred on the bar ({b:?}, {bar:?})");
            }
        }
        app.global::<ui::Theme>().set_device_scale(1.0);
        hover(&app, 100.0, 300.0);
        for id in ["RollStage::datenote", "RollStage::dateline"] {
            let b = by_id(&app, id);
            presses.borrow_mut().clear();
            click(&app, b.0 + b.2 / 2.0, b.1 + b.3 / 2.0);
            assert_eq!(*presses.borrow(), vec![true, false], "glass {glass}: a click on {id} reaches the roll under it");
        }
    }
}

/// IN THE FULL VIEW THEY FOLLOW THE BAR. With both due, entering the full view hides the bar, and the note and the line
/// with it; a movement of the pointer brings the bar back, and both with it. "Interface motion" off, so each is an end
/// state. Both looks.
///
/// FALSIFIERS (roll.slint): `follow: 1;` for `follow: root.bar-eff;` on `datenote`, and on `dateline` (each still shown
/// with the bar hidden).
#[test]
fn in_the_full_view_the_note_and_the_line_hide_and_come_back_with_the_bar() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        library(&app);
        app.set_roll_timeline(true);
        app.set_roll_putting_dates_in_order(true);
        app.set_roll_date_progress_text(LINE.into());
        app.set_roll_date_progress_on(true);
        flush();
        hover(&app, 100.0, 300.0);
        settle(&app, 1000);
        let shown = |app: &ui::MainWindow| {
            (opacity(app, "RollStage::bottombar"), opacity(app, "RollStage::datenote"), opacity(app, "RollStage::dateline"))
        };
        assert_eq!(shown(&app), (1.0, 1.0, 1.0), "glass {glass}: in the window, all three shown");
        app.set_immersive(true);
        flush();
        assert_eq!(shown(&app), (0.0, 0.0, 0.0), "glass {glass}: entering the full view hides the bar, the note and the line");
        hover(&app, 300.0, 300.0);
        hover(&app, 310.0, 300.0);
        assert_eq!(shown(&app), (1.0, 1.0, 1.0), "glass {glass}: a movement brings all three back");
    }
}

/// The last hover state the roll reported (`roll-hover-changed`), after the pointer moves to the middle of `id`.
fn hover_on_middle_of(app: &ui::MainWindow, id: &str, last: &Rc<RefCell<Vec<bool>>>) -> bool {
    let b = by_id(app, id);
    let (x, y) = (b.0 + b.2 / 2.0, b.1 + b.3 / 2.0);
    hover(app, x - 1.0, y);
    hover(app, x, y);
    *last.borrow().last().expect("the roll reported its hover")
}

/// THE TILE UNDER THE READING LINE SHOWS NO HOVER, as the tile under the floating label (the main session's answer of
/// 19 November 2026, Q2 A: the kind's reference). With the line shown and the pointer on its middle the roll reports
/// no hover (`roll-hover-changed(false, ..)`, so no frame, no badges, no path tooltip there); the line off, the same
/// stationary pointer gets the tile's hover back. Both looks.
///
/// FALSIFIER (roll.slint): drop the `dateline` term from `hover-on`.
#[test]
fn the_tile_under_the_reading_line_shows_no_hover() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        let (last, rec) = recorder::<bool>();
        app.on_roll_hover_changed(move |on, _, _| rec(on));
        library(&app);
        app.set_roll_timeline(true);
        app.set_roll_date_progress_text(LINE.into());
        app.set_roll_date_progress_on(true);
        flush();
        hover(&app, 100.0, 300.0);
        assert!(*last.borrow().last().unwrap(), "glass {glass}: the pointer over a tile hovers it");
        assert!(!hover_on_middle_of(&app, "RollStage::dateline", &last), "glass {glass}: no hover under the reading line");
        app.set_roll_date_progress_on(false);
        app.set_roll_date_progress_text("".into());
        flush();
        assert!(*last.borrow().last().unwrap(), "glass {glass}: the line gone, the stationary pointer hovers the tile again");
    }
}

/// THE TILE UNDER THE NOTE SHOWS NO HOVER, as under the floating label (the main session's answer, Q2 A). With the
/// note shown (after its wait) and the pointer on its middle the roll reports no hover; the note gone, the same
/// stationary pointer gets the tile's hover back. Both looks.
///
/// FALSIFIER (roll.slint): drop the `datenote` term from `hover-on`.
#[test]
fn the_tile_under_the_note_shows_no_hover() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        let (last, rec) = recorder::<bool>();
        app.on_roll_hover_changed(move |on, _, _| rec(on));
        library(&app);
        app.set_roll_timeline(true);
        app.set_roll_putting_dates_in_order(true);
        flush();
        hover(&app, 100.0, 300.0);
        settle(&app, 1000);
        assert_eq!(opacity(&app, "RollStage::datenote"), 1.0, "glass {glass}: the note shows");
        assert!(!hover_on_middle_of(&app, "RollStage::datenote", &last), "glass {glass}: no hover under the note");
        app.set_roll_putting_dates_in_order(false);
        flush();
        assert!(*last.borrow().last().unwrap(), "glass {glass}: the note gone, the stationary pointer hovers the tile again");
    }
}

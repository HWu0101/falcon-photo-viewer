//! THE LIBRARY'S BOTTOM BAR IN NARROW WINDOWS (30 November 2026; brief
//! `memory_archive/rounds/2026-11-15_library_build/BRIEF-BAR-the-librarys-bottom-bar-in-narrow-windows-and-the-soft-top-edge.md`;
//! the owner, 14 November 2026: 'for narrow screens "Version 3 (a small bar of their own, above)"', and LB52, 15 November:
//! the date levels stand beside the rest of the bar while they fit, and above it, in a small bar of their own, when they
//! do not). In Timeline, while the one-row bar at the level asked for (with the size switch at Days and All photos,
//! without it at Months and Years; drift item 10, 2 December 2026) would be wider than the roll, the levels leave the
//! main bar and stand in a bar of their own, centred, 8 px above it: the same bar component with the levels alone (`levelsbar`, roll.slint), the same glass as a row of its own
//! in the glass registry (`library-levels`), its darkness eased in its own slot. The note and the reading line stand
//! above it; the roll keeps 54 px more after its last row while it shows (`roll_view::end_pad`).
//!
//! Rig tests (Slint's testing backend, no window, no GPU), a child module of `library_titlebar_tests.rs` on its helpers.
//! `Theme.device-scale` is set to each scale, so the layout is the one that scale produces, in app px. Each row names the
//! edit that makes it fail.

use std::{cell::RefCell, rc::Rc, time::Duration};

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use super::{bar_pad, boot, by_id, flush, hover, size_w, track_h, up_w, whole, R, SCALES};
use crate::glass_backdrop::Surface;
use crate::glass_registry::{self, GlassId, Pick};
use crate::ui;

const MAIN: &str = "RollStage::bottombar";
const UPPER: &str = "RollStage::levelsbar";

/// The seg sliders' one distance and cells in real pixels per scale of `SCALES` (the rule of `SegGeom`,
/// library_bar.slint): the distance; the Folder | Timeline switch's side; the levels' cell.
const GAP_PX: [f32; 5] = [3.0, 4.0, 5.0, 5.0, 6.0];
const SIDE_PX: [f32; 5] = [72.0, 90.0, 108.0, 126.0, 144.0];
const CELL_PX: [f32; 5] = [82.0, 103.0, 123.0, 144.0, 165.0];

fn switch_w(i: usize) -> f32 {
    (2.0 * SIDE_PX[i] + 3.0 * GAP_PX[i]) / SCALES[i]
}
fn levels_w(i: usize) -> f32 {
    (4.0 * CELL_PX[i] + 5.0 * GAP_PX[i]) / SCALES[i]
}
/// The bar in one row in Timeline: its padding, the Up button, the switch, the levels and, with Days and All photos (not
/// `months`: Months and Years hide it), the size switch, 8 px between them (686 and 558 px at 100 %).
fn one_row_w(i: usize, months: bool) -> f32 {
    2.0 * bar_pad(i) + up_w(i) + 8.0 + switch_w(i) + 8.0 + levels_w(i) + if months { 0.0 } else { 8.0 + size_w(i) }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 2e-3
}

fn looks(app: &ui::MainWindow, glass: bool) {
    app.set_glass_on(glass);
    app.set_stage_under_on(glass);
    flush();
}

/// The Library in Timeline at `level`, then a visit of the whole tree (the roll's stage is made on the first visit).
fn timeline(app: &ui::MainWindow, level: i32) {
    app.set_library_view(true);
    app.set_roll_levels_ready(4);
    app.set_roll_timeline(true);
    app.set_roll_timeline_level(level);
    flush();
    let _ = E::find_by_element_type_name(app, "Image").count();
    flush();
}

fn sized(app: &ui::MainWindow, w: f32) {
    app.window().set_size(slint::LogicalSize::new(w, 800.0));
    flush();
    let _ = E::find_by_element_type_name(app, "Image").count();
    flush();
}

fn mounted(app: &ui::MainWindow, id: &str) -> usize {
    E::find_by_element_id(app, id).count()
}

/// The levels' track, wherever it stands.
fn levels(app: &ui::MainWindow) -> R {
    let all: Vec<E> = E::find_by_element_id(app, "LibraryBottomBar::levels").collect();
    assert_eq!(all.len(), 1, "the levels stand in one place");
    super::rect(&all[0])
}

fn inside(a: R, b: R) -> bool {
    a.0 >= b.0 - 1e-3 && a.1 >= b.1 - 1e-3 && a.0 + a.2 <= b.0 + b.2 + 1e-3 && a.1 + a.3 <= b.1 + b.3 + 1e-3
}

/// A PERSON NARROWS THE WINDOW IN THE TIMELINE (drift item 10, 2 December 2026; the owner's LB52: "the levels beside
/// the buttons while they fit, above when not"): in a window as wide as the one-row bar at the level shown (padding
/// included: the bar's own margins as built; with Days the size switch is in it, with Months it is hidden, so Months
/// needs 128 px less at 100 %), the levels stand in the main bar after the switch, the main bar is that one row, no
/// upper bar is mounted and its glass spot reports no size, and the window tells Rust the levels do not stand above.
/// One real pixel narrower, they stand above; as wide again, they come back: the change follows the width at once,
/// decided by the very widths the bar's controls take (`SegGeom` and the Up button's side). Both looks, the five scales.
///
/// FALSIFIERS: `>=` for `>` in roll.slint's `levels-above` (the levels go above at the exact width); `+ root.space`
/// dropped once from `timeline-row-w` (library_bar.slint: the decision 8 px off the bar's width); the level's test
/// dropped from `timeline-row-w` (the widest row decides at Months too, test build 25's rule: at Months' own width the
/// levels stand above although they fit; seen red at BASE).
#[test]
fn the_levels_stay_in_the_bar_while_it_fits_and_go_above_one_real_pixel_narrower() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        for (level, months) in [(1, false), (2, true)] {
            timeline(&app, level);
            for (i, s) in SCALES.into_iter().enumerate() {
                app.global::<ui::Theme>().set_device_scale(s);
                // The window's width in whole real pixels, as a window has it.
                let w = (one_row_w(i, months) * s).round() / s;
                let at = format!("glass {glass}, level {level}, {s}, {w} px wide");
                if s == 1.0 {
                    let want = if months { 558.0 } else { 686.0 };
                    assert!(near(w, want), "{at}: the one-row bar at 100 % is {want} px");
                }
                // The window is at least 560 px wide (main_window.slint, `min-width`): Months' one row fits in every
                // window at 100, 175 and 200 % (558, 558.29 and 560 px), so its edge is crossed only at 125 and 150 %.
                if w - 1.0 / s < 560.0 {
                    continue;
                }
                for _ in 0..2 {
                    sized(&app, w);
                    let roll = by_id(&app, "MainWindow::rollstage");
                    assert!(near(roll.2, w), "{at}: the roll is the window's width ({roll:?})");
                    let bar = by_id(&app, MAIN);
                    assert!(near(bar.2, w) && near(bar.3, track_h(i) + 2.0 * bar_pad(i)), "{at}: one row ({bar:?})");
                    assert!(inside(levels(&app), bar), "{at}: the levels in the main bar");
                    assert_eq!(mounted(&app, UPPER), 0, "{at}: no upper bar");
                    assert_eq!(glass_registry::report(&app, GlassId::LibraryLevels).rect.w, 0.0, "{at}: its spot reports no size");
                    assert!(!app.get_roll_levels_above(), "{at}: Rust is told the levels are in the bar");
                    sized(&app, w - 1.0 / s);
                    assert_eq!(mounted(&app, UPPER), 1, "{at}: one real pixel narrower, the upper bar");
                    assert!(inside(levels(&app), by_id(&app, UPPER)), "{at}: the levels in it");
                    assert!(app.get_roll_levels_above(), "{at}: Rust is told");
                }
            }
        }
    }
}

/// THE UPPER BAR: in a window too narrow for the one row (the smallest, 560 px; and half a 1080p screen at 150 %, 640
/// px), the levels stand alone in a bar of their own: its padding all round (6 px, in whole real pixels), the levels'
/// track at the padding's distance from its top and left, as high as the main bar, centred across on the roll on a
/// whole real pixel, its lower edge 8 px above the main bar's top. The main bar keeps the Up button, the switch and the
/// size switch, still centred, its lower edge where it was. With Months (the size switch hidden) the levels come back
/// into the main bar wherever its one row fits there (558 px at 100 %: a 560 px window at 100, 175 and 200 %), and stay
/// above where it does not (drift item 10: LB52 "the levels beside the buttons while they fit, above when not").
/// Folder: one bar, as before. Both looks, the five scales.
///
/// FALSIFIERS: `- 10px` for `- 8px` in `levelsarea`'s `y` (roll.slint); drop `Theme.on-px` from its `x` (half a pixel
/// off in the odd window); the level's test dropped from `timeline-row-w` (Months keeps the levels above in a 560 px
/// window at 100 %).
#[test]
fn in_a_narrow_window_the_levels_stand_alone_8_px_above_the_main_bar_centred() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        timeline(&app, 1);
        for (i, s) in SCALES.into_iter().enumerate() {
            app.global::<ui::Theme>().set_device_scale(s);
            for w in [560.0f32, 561.0, 640.0] {
                let at = format!("glass {glass}, {s}, {w} px wide");
                app.set_roll_timeline_level(1);
                sized(&app, w);
                let (roll, bar, up, lv) = (by_id(&app, "MainWindow::rollstage"), by_id(&app, MAIN), by_id(&app, UPPER), levels(&app));
                let (pad, h) = (bar_pad(i), track_h(i) + 2.0 * bar_pad(i));
                assert!(near(up.2, levels_w(i) + 2.0 * pad) && near(up.3, h), "{at}: the upper bar is its padding and the levels ({up:?})");
                assert!(near(lv.0 - up.0, pad) && near(lv.1 - up.1, pad), "{at}: the levels at the padding ({lv:?} in {up:?})");
                assert!(near(bar.2, 2.0 * pad + up_w(i) + 8.0 + switch_w(i) + 8.0 + size_w(i)) && near(bar.3, h), "{at}: the main bar keeps the Up button, the switch and the size switch ({bar:?})");
                let half = 0.5 / s + 2e-3;
                for (b, what) in [(up, "the upper bar"), (bar, "the main bar")] {
                    assert!((b.0 - (roll.0 + (roll.2 - b.2) / 2.0)).abs() <= half, "{at}: {what} centred ({b:?})");
                    assert!(whole(b.0, s) && whole(b.1, s), "{at}: {what} on a whole real pixel ({b:?})");
                }
                assert!((bar.1 + bar.3 - (800.0 - 18.0)).abs() <= half, "{at}: the main bar's lower edge 18 px above the window's");
                assert!(near(bar.1 - (up.1 + up.3), 8.0), "{at}: 8 px between the two bars ({up:?}, {bar:?})");
                app.set_roll_timeline_level(2);
                flush();
                let fits = (one_row_w(i, true) * s).round() <= (w * s).round();
                assert_eq!(mounted(&app, UPPER), usize::from(!fits), "{at}: Months, the levels above only where the row does not fit");
                if fits {
                    assert!(near(by_id(&app, MAIN).2, one_row_w(i, true)) && inside(levels(&app), by_id(&app, MAIN)), "{at}: Months, one row");
                } else {
                    assert!(near(by_id(&app, MAIN).2, 2.0 * pad + up_w(i) + 8.0 + switch_w(i)), "{at}: Months, the main bar holds the Up button and the switch");
                }
            }
        }
        app.set_roll_timeline(false);
        flush();
        assert_eq!(mounted(&app, UPPER), 0, "glass {glass}: Folder, one bar");
        assert_eq!(mounted(&app, "LibraryBottomBar::levels"), 0, "glass {glass}: Folder, no levels");
    }
}

/// THE NOTE AND THE READING LINE STAND ABOVE THE UPPER BAR while it shows: the line's lower edge 6 px above its top, the
/// note 6 px above the line; the note alone 8 px above it (as each stands on the main bar in a wide window).
///
/// FALSIFIER: `bararea.y` for `root.bars-top` in `dateline`'s `y` (roll.slint: the line over the upper bar).
#[test]
fn the_note_and_the_reading_line_stand_above_the_upper_bar() {
    for glass in [false, true] {
        let app = boot(560.0, 800.0);
        looks(&app, glass);
        timeline(&app, 0);
        app.set_roll_date_progress_text("Reading dates: 18400 of about 240000".into());
        app.set_roll_date_progress_on(true);
        app.set_roll_putting_dates_in_order(true);
        flush();
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(800));
        flush();
        let (up, line, note) = (by_id(&app, UPPER), by_id(&app, "RollStage::dateline"), by_id(&app, "RollStage::datenote"));
        assert!(near(up.1 - (line.1 + line.3), 6.0), "glass {glass}: the line 6 px above the upper bar ({line:?}, {up:?})");
        assert!(near(line.1 - (note.1 + note.3), 6.0), "glass {glass}: the note 6 px above the line");
        app.set_roll_date_progress_on(false);
        flush();
        let note = by_id(&app, "RollStage::datenote");
        assert!(near(up.1 - (note.1 + note.3), 8.0), "glass {glass}: the note alone 8 px above the upper bar ({note:?})");
    }
}

/// THE UPPER BAR'S GLASS IS THE MAIN BAR'S, AS A ROW OF ITS OWN: in the glass registry right after the bar, its surface
/// `LibraryLevels` the corner pills' glass with the thin rim as the bar's, the bar's gate, corner (the panels' 12),
/// held look under the pointer and solid fallback, mounted while the Library is; its darkness eases in a slot of its
/// own (its id's number), never the bar's. In the narrow window with the new glass its spot reports exactly the upper
/// bar's rectangle, its picture is mounted, and the scene plans it there at the panels' corner; with legacy blur no
/// picture.
///
/// FALSIFIERS: the row with `radius: Radius::Small`; `Surface::LibraryLevels => GlassId::LibraryBar` in `ease::slot_of`.
#[test]
fn the_upper_bar_is_the_bars_glass_as_a_row_of_its_own_eased_in_its_own_slot() {
    let (bar, up) = (glass_registry::row(GlassId::LibraryBar), glass_registry::row(GlassId::LibraryLevels));
    assert_eq!(GlassId::LibraryLevels.index(), GlassId::LibraryBar.index() + 1, "painted right after the bar");
    assert!(matches!(up.surface, Pick::One(Surface::LibraryLevels)), "its own surface");
    let (a, b) = (Surface::LibraryBar, Surface::LibraryLevels);
    assert_eq!((b.kind(), b.material(), b.thin()), (a.kind(), a.material(), a.thin()), "the bar's glass");
    assert_eq!((up.gate, up.radius, up.hover, up.fallback, up.dark_under_mac_bar), (bar.gate, bar.radius, bar.hover, bar.fallback, bar.dark_under_mac_bar), "the bar's row");
    assert!(up.big.is_none() && up.extra.is_none(), "nothing beyond its shape");
    assert!(b.eases(), "its darkness eases");
    let (sa, sb) = (crate::glass_backdrop::ease::slot_of(a), crate::glass_backdrop::ease::slot_of(b));
    assert_eq!(sb, Some(GlassId::LibraryLevels.index() as u16), "its own slot");
    assert_ne!(sa, sb, "never the bar's");
    for glass in [false, true] {
        let app = boot(560.0, 800.0);
        looks(&app, glass);
        assert!(!(up.mounted)(&app), "glass {glass}: not mounted outside the Library");
        timeline(&app, 1);
        assert!((up.mounted)(&app), "glass {glass}: mounted with the Library");
        let u = by_id(&app, UPPER);
        let r = glass_registry::report(&app, GlassId::LibraryLevels).rect;
        assert_eq!((r.x, r.y, r.w, r.h), u, "glass {glass}: it reports where the upper bar is drawn");
        assert_eq!(mounted(&app, "RollStage::glasslevels"), usize::from(glass), "glass {glass}: its picture only with the new glass");
        if glass {
            let s = crate::glass_trial::d_scene(&app).into_iter().find(|s| s.surf == Surface::LibraryLevels).expect("in the scene");
            assert_eq!((s.rect, s.radius), ([u.0, u.1, u.2, u.3], app.global::<ui::Theme>().get_radius()), "planned at the upper bar, the panels' corner");
        }
    }
}

/// THE POINTER ON THE UPPER BAR IS ON THE BAR: no tile under it shows its hover and a click on a level there picks it,
/// as on the main bar. (In the full view the pointer resting on it keeps the bars shown past the wait:
/// `roll_full_view_tests.rs`, `full_view_the_pointer_on_the_upper_bar_keeps_the_bars`.)
///
/// FALSIFIER: `live: false` on `levelsbar` (roll.slint: the upper bar takes no pointer, the click picks nothing).
#[test]
fn the_pointer_on_the_upper_bar_is_the_bars() {
    let app = boot(560.0, 800.0);
    timeline(&app, 0);
    let hovered = Rc::new(RefCell::new(Vec::new()));
    let h = hovered.clone();
    app.on_roll_hover_changed(move |on, _, _| h.borrow_mut().push(on));
    let picked = Rc::new(RefCell::new(Vec::new()));
    let p = picked.clone();
    app.on_roll_pick_level(move |l| p.borrow_mut().push(l));
    let up = by_id(&app, UPPER);
    hover(&app, 100.0, 300.0);
    assert_eq!(hovered.borrow().last(), Some(&true), "over the roll a tile may show its hover");
    hover(&app, up.0 + 3.0, up.1 + 3.0);
    assert_eq!(hovered.borrow().last(), Some(&false), "over the upper bar's padding no tile shows its hover");
    let lv = levels(&app);
    super::click(&app, lv.0 + lv.2 * 5.0 / 8.0, lv.1 + lv.3 / 2.0);
    assert_eq!(picked.borrow().last(), Some(&1), "a click on Days in the upper bar picks Days");
}


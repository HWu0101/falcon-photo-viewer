//! The Library's bottom bar with the Folder | Timeline switch (17 November 2026; brief
//! `memory_archive/rounds/2026-11-15_library_build/BRIEF-B3-bottombar.md`, values `SPEC-B3-step6bc.md` sections 7 and 8
//! with rulings 3 and 15 and item 8 of "The main session can settle"). Only while the Library is shown
//! (`library-mounted`): a small bar floats over the roll's lower edge, centred, with the switch in it (Folder chosen
//! at the start), and the roll keeps 82 px after its last row so that row can be scrolled clear of the bar. The switch
//! in Timeline, the levels, the note and the reading line are `library_timeline_bar_tests.rs`'s.
//!
//! Rig tests (Slint's testing backend, no window, no GPU), on the helpers of `library_titlebar_tests.rs` (this file is
//! its child module, so `main.rs` is not touched). `Theme.device-scale` is set to each scale, so the layout is the one
//! that scale produces, in app px. The rig draws nothing: the rows read the tokens' values from `Theme`, and the bar
//! alone in a window of its own (`fx`) reads which colour fills each of its rectangles. What only the markup can hold
//! (the bar's surface is `SolidPanel`'s, no line on a switch's track) is in `slint_rules_tests.rs`; its glass with the
//! new glass, and its solid look without it, are `library_glass_tests.rs`'s.

use std::{
    collections::{BTreeMap, HashSet},
    io,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use falcon_decode::{
    walk::{Lister, RootFacts},
    FolderScan, Shot, SrcKind, SubDir, WalkListing,
};
use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use super::{all, boot, by_id, click, flush, hover, whole, R, SCALES};
use crate::{
    roll_layout::RollLayout,
    roll_model::{Progress, RollModel},
    roll_view::{app_walk_config, RollView, TOP_PAD},
    ui,
};

fn looks(app: &ui::MainWindow, glass: bool) {
    app.set_glass_on(glass);
    app.set_stage_under_on(glass);
    flush();
}

/// The view, then a visit of the whole tree (a conditional element, the roll's stage, is made on the first visit)
/// and what its `init` writes.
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

/// THE SWITCH'S EQUAL GAPS IN REAL PIXELS, per scale of `SCALES` (100, 125, 150, 175, 200 %): the one distance from the
/// track's edge to a side and between the two sides (the nearest whole number to 3 px that keeps the track nearest its
/// 153 px; at 150 % 4 and 5 are equally near and 5 is taken), and a side's width (the nearest whole number to 72 px).
const GAP_PX: [f32; 5] = [3.0, 4.0, 5.0, 5.0, 6.0];
const SIDE_PX: [f32; 5] = [72.0, 90.0, 108.0, 126.0, 144.0];

/// The gap, the side's width and the track's width at scale `i` of `SCALES`, in app px.
fn geo(i: usize) -> (f32, f32, f32) {
    let s = SCALES[i];
    (GAP_PX[i] / s, SIDE_PX[i] / s, (2.0 * SIDE_PX[i] + 3.0 * GAP_PX[i]) / s)
}

/// THE BAR. Mounted only while the Library is shown; as high and as wide as its padding (6 px, in whole real pixels:
/// `BAR_PAD_PX`) and its three controls, the Up button first (34 px high, in whole real pixels: `BAR_TRACK_H_PX`), 8 px
/// between them (335 x 46 px at 100 %; at the other scales the Up button's, the switch's and the size switch's widths
/// in whole real pixels; the size switch's own rows are in `library_sizeswitch_tests.rs`);
/// centred in the roll's width with its lower edge 18 px above the window's lower edge, which the roll reaches. Its
/// place is on whole real pixels (`Theme.on-px`, the app's rule for where a host sits), so it is the drawn place to
/// within half a real pixel; its size is the drawn size. Both looks; 100, 125, 150, 175 and 200 %; an even and an
/// odd window. The tokens of its solid surface (legacy blur, and any frame its glass is not drawn) keep their values:
/// `Theme.base`, the hairline's `Theme.border-strong` (white 8 %), `Theme.shadow-control` (black 55 %) and the corner
/// `Theme.radius` (12). That the surface is `SolidPanel`'s is the rule `the_librarys_floating_surfaces_are_solid_panel`
/// (slint_rules_tests.rs); its glass is `library_glass_tests.rs`'s.
///
/// FALSIFIERS: `width: 150px; height: 34px;` in `FolderTimelineSwitch` (the old width: the bar 290 px); `padding: 8px` in
/// `LibraryBottomBar` (297 x 50); `padding: 6px` there (at 125 % 7.5 real pixels, not `BAR_PAD_PX`); `width: 448px`
/// (not its contents); `- 20px` for `- 18px` in
/// roll.slint (the lower edge); drop `Theme.on-px` from the bar's `x` (half a pixel in the odd window at 100 %).
#[test]
fn the_bar_floats_only_in_the_library_centred_18_px_above_the_windows_lower_edge() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        // the photo view
        app.set_library_view(false);
        flush();
        assert_eq!(all(&app, "LibraryBottomBar").len(), 0, "glass {glass}, the photo view: no bar");
        library(&app, true);
        for (i, s) in SCALES.into_iter().enumerate() {
            let track = geo(i).2;
            for (w, h) in [(1200.0f32, 800.0f32), (1203.0, 801.0)] {
                let at = format!("glass {glass}, {s}, {w} x {h}");
                app.global::<ui::Theme>().set_device_scale(s);
                app.window().set_size(slint::LogicalSize::new(w, h));
                hover(&app, 100.0, 300.0);
                let bars = all(&app, "LibraryBottomBar");
                assert_eq!(bars.len(), 1, "{at}: one bar while the Library is shown");
                let (bar, roll) = (bars[0], by_id(&app, "MainWindow::rollstage"));
                let sw = by_id(&app, "LibraryBottomBar::viewswitch");
                assert!(near(roll.1 + roll.3, h), "{at}: the roll reaches the window's lower edge ({roll:?})");
                let (pad, th) = (super::bar_pad(i), super::track_h(i));
                assert!(near(sw.2, track) && near(sw.3, th), "{at}: the first control is {track} x {th} ({sw:?})");
                let up = by_id(&app, "LibraryBottomBar::upbutton");
                assert!(near(bar.2, super::up_w(i) + 8.0 + track + 8.0 + super::size_w(i) + 2.0 * pad) && near(bar.3, th + 2.0 * pad), "{at}: the bar is its padding and its three controls ({bar:?})");
                if s == 1.0 {
                    assert!(near(bar.2, 335.0), "{at}: 335 x 46 ({bar:?})");
                }
                assert!(near(up.0 - bar.0, pad) && near(up.1 - bar.1, pad), "{at}: the Up button first, at the padding, {} real px ({bar:?}, {up:?})", super::BAR_PAD_PX[i]);
                assert!(near(sw.0 - (up.0 + up.2), 8.0) && near(sw.1, up.1), "{at}: the switch 8 px after it ({up:?}, {sw:?})");
                let half = 0.5 / s + 2e-3;
                assert!((bar.0 - (roll.0 + (roll.2 - bar.2) / 2.0)).abs() <= half, "{at}: centred in the roll's width ({bar:?} in {roll:?})");
                assert!((bar.1 + bar.3 - (h - 18.0)).abs() <= half, "{at}: the lower edge 18 px above the window's ({bar:?})");
                assert!(whole(bar.0, s) && whole(bar.1, s), "{at}: the bar starts on a whole real pixel ({bar:?})");
            }
        }
        // leaving the Library takes the bar with it
        library(&app, false);
        assert_eq!(all(&app, "LibraryBottomBar").len(), 0, "glass {glass}: back in the photo view, no bar");
    }
    // the surface's tokens
    let app = boot(1200.0, 800.0);
    let t = app.global::<ui::Theme>();
    let c = slint::Color::from_argb_u8;
    assert_eq!(t.get_base(), c(255, 0x17, 0x17, 0x17), "the base surface");
    assert_eq!(t.get_border_strong(), c(0x14, 255, 255, 255), "white 8 %");
    assert_eq!(t.get_shadow_control(), c(0x8c, 0, 0, 0), "black 55 %");
    assert_eq!(t.get_radius(), 12.0, "corner 12");
}

/// THE SWITCH'S GEOMETRY AND TOKENS. `Seg`'s equal gaps (the owner, 19 November 2026: "the spacing in all gaps are
/// equal", "yes for Folder | Timeline switch"): at 100 % the track is 3 + 72 + 3 + 72 + 3 = 153 x 34; the chosen side
/// (Folder) is 72 x 28, one gap from the track's left, top and bottom (the main session for the owner, 19 November
/// 2026: "ONE distance, the same whole number of real pixels on all five sides"); each word is centred on its side, 39
/// and 114 px from the track's left (the middle of the chosen side in each of its two places), within 0.01 px. In REAL
/// pixels at each scale (`GAP_PX`, `SIDE_PX`, `BAR_TRACK_H_PX`): the gap, the side's width and the track's width and
/// height are whole real pixels, the track two sides and three gaps across, a side and two gaps down. Both looks, the
/// five scales. (The chosen side's place on Timeline and
/// the wash: `with_timeline_free_the_chosen_side_and_the_wash_stand_one_equal_gap_apart`.)
/// The tokens of its look keep their values: the track `Theme.dark-glass` (new glass) and `Theme.well` (legacy blur),
/// the chosen side `Theme.accent`, the words `Theme.text` chosen and `Theme.text-dim` not, the wash `Theme.hover`, the
/// corner `Theme.radius-ctrl` (8) and the words' `Theme.font-md` (12). Which of them fills the track, the chosen side
/// and the wash in each look is read in the bar alone (the row named above). NO line on or inside the track's edge in
/// either look, as `Seg`'s track (the owner, 19 November 2026: "I did not ask for a rim, so removed it"), is the rule
/// `the_bottom_bars_switches_draw_no_line_on_their_tracks` (slint_rules_tests.rs).
///
/// FALSIFIERS (library_bar.slint, `FolderTimelineSwitch`): `width: 150px; height: 34px;` (the old track);
/// `Math.round(70.5px * ...` in `side-w` (the chosen side's width); `y: 2px` on `side`; `y: 3px` on `side` (at 125 % 3.75
/// real pixels down against 4 across); `x: 3px + root.side-w + (root.side-w
/// - self.width) / 2` on `timeline-word` (the old 111 px); `x: 3px + (root.side-w - self.width) / 2` on `folder-word` (at
/// 125 % the gap is 3.2 px: 0.2 px away); `/ 2px` for `/ 3px` in `gap` (not the nearest: the track 3 px wide off).
#[test]
fn the_switch_has_equal_gaps_in_whole_real_pixels_folder_chosen_and_each_word_centred_on_its_side() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        library(&app, true);
        for (i, s) in SCALES.into_iter().enumerate() {
            let (gap, sidew, track) = geo(i);
            let at = format!("glass {glass}, {s}");
            app.global::<ui::Theme>().set_device_scale(s);
            hover(&app, 100.0, 300.0);
            // the chosen side glides to its place at the new scale (`animate x`): let the glide land
            i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(400));
            flush();
            let sw = by_id(&app, "LibraryBottomBar::viewswitch");
            let side = by_id(&app, "FolderTimelineSwitch::side");
            let (fw, tw) = (by_id(&app, "FolderTimelineSwitch::folder-word"), by_id(&app, "FolderTimelineSwitch::timeline-word"));
            let (th, ch) = (super::track_h(i), super::cell_h(i));
            assert!(near(sw.2, track) && near(sw.3, th), "{at}: the track, two sides and three gaps ({sw:?})");
            assert!(near(side.2, sidew) && near(side.3, ch), "{at}: the chosen side is a side, {sidew} x {ch} ({side:?})");
            assert!(near(side.0 - sw.0, gap) && near(side.1 - sw.1, gap) && near(sw.1 + sw.3 - side.1 - side.3, gap), "{at}: one gap from the left, the top and the bottom ({side:?} in {sw:?})");
            assert!(whole(side.0 - sw.0, s) && whole(side.2, s) && whole(sw.2, s) && whole(sw.3, s) && whole(side.3, s), "{at}: the gap, the side and the track in whole real pixels ({side:?} in {sw:?})");
            let off = |w: R, x: f32| (w.0 + w.2 / 2.0 - sw.0 - x).abs();
            let (fx, tx) = (gap + sidew / 2.0, 2.0 * gap + 1.5 * sidew);
            assert!(off(fw, fx) < 0.01 && off(tw, tx) < 0.01, "{at}: each word centred on its side, {fx} and {tx} ({fw:?}, {tw:?} in {sw:?})");
            if s == 1.0 {
                assert!(near(fx, 39.0) && near(tx, 114.0) && near(track, 153.0), "{at}: 39 and 114 on a 153 px track");
            }
            assert!(near(fw.1 + fw.3 / 2.0, sw.1 + th / 2.0) && near(tw.1 + tw.3 / 2.0, sw.1 + th / 2.0), "{at}: the words on the track's middle line ({fw:?}, {tw:?})");
            assert!(fw.2 > 20.0 && fw.2 < 72.0 && tw.2 > 30.0 && tw.2 < 72.0, "{at}: each word inside its side ({fw:?}, {tw:?})");
            assert_eq!(mounted(&app, "FolderTimelineSwitch::wash"), 0, "{at}: no wash at rest");
        }
    }
    let app = boot(1200.0, 800.0);
    let t = app.global::<ui::Theme>();
    let c = slint::Color::from_argb_u8;
    assert_eq!(t.get_dark_glass(), c(0x8c, 0, 0, 0), "black 55 %");
    assert_eq!(t.get_well(), c(255, 0x0a, 0x0a, 0x0a), "the solid well");
    assert_eq!(t.get_accent(), c(255, 0x3f, 0x8c, 0xff), "the accent");
    assert_eq!(t.get_text(), c(255, 0xf7, 0xf7, 0xf7), "the chosen word");
    assert_eq!(t.get_text_dim(), c(255, 0xcc, 0xcc, 0xcc), "the other word");
    assert_eq!(t.get_hover(), c(0x26, 255, 255, 255), "the hover wash");
    assert_eq!((t.get_radius_ctrl(), t.get_font_md()), (8.0, 12.0), "corner 8, 12 px words");
}

/// THE BAR TAKES THE POINTER OVER ITSELF. `guard`, a `TouchArea`, is the bar's whole rectangle, and a click on the
/// bar's padding or on either side of the switch changes neither the view nor the roll's place. The wheel is not the
/// guard's: over the bar it still moves the roll.
///
/// FALSIFIERS: remove `guard` from `LibraryBottomBar` (not mounted); give `guard` a `scroll-event` that accepts (the
/// roll does not move).
#[test]
fn the_bar_takes_the_pointer_over_itself_and_the_wheel_still_moves_the_roll() {
    for glass in [false, true] {
        let app = boot(1200.0, 800.0);
        looks(&app, glass);
        library(&app, true);
        app.set_roll_band_h(5000.0);
        hover(&app, 100.0, 300.0);
        let bar = by_id(&app, "RollStage::bottombar");
        assert_eq!(by_id(&app, "LibraryBottomBar::guard"), bar, "glass {glass}: the guard is the bar's whole rectangle");
        // a click on the bar's padding and on each side changes nothing
        let before = (app.get_library_view(), app.get_roll_band_y());
        click(&app, bar.0 + 3.0, bar.1 + 3.0);
        click(&app, bar.0 + 40.0, bar.1 + 23.0);
        click(&app, bar.0 + 120.0, bar.1 + 23.0);
        assert_eq!((app.get_library_view(), app.get_roll_band_y()), before, "glass {glass}: a click on the bar changes nothing");
        let (x, y) = (bar.0 + 3.0, bar.1 + 3.0);
        hover(&app, x, y);
        i_slint_core::window::WindowInner::from_pub(app.window()).process_mouse_input(i_slint_core::input::MouseEvent::Wheel {
            position: i_slint_core::lengths::LogicalPoint::new(x, y),
            delta_x: 0.0,
            delta_y: -120.0,
            phase: i_slint_core::input::TouchPhase::Cancelled,
        });
        flush();
        assert_eq!(app.get_roll_band_y(), -120.0, "glass {glass}: the wheel over the bar moves the roll");
    }
}

/// A generated tree: `R` with one shoot of `per` photos.
struct Tree {
    per: usize,
}
impl Lister for Tree {
    fn root(&self, _: &Path) -> RootFacts {
        RootFacts::default()
    }
    fn list(&self, path: &Path, _: &[&str], _: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        let top = path.components().count() == 1;
        Ok(WalkListing {
            scan: FolderScan {
                shots: (0..if top { 0 } else { self.per })
                    .map(|i| Shot {
                        id: i,
                        name: format!("p{i:06}"),
                        has_raw: false,
                        has_jpg: true,
                        raw: None,
                        jpg: Some(path.join(format!("p{i:06}.jpg"))),
                        kind: SrcKind::Jpeg,
                        cloud_placeholder: false,
                        sniffed: None,
                    })
                    .collect(),
                appledouble: 0,
                metadata: BTreeMap::new(),
                enumerate_ms: 0,
                headers_ms: 0,
                finish_ms: 0,
                header_reads: 0,
                readers: 1,
                changed_sources: HashSet::new(),
            },
            subdirs: if top { vec![SubDir { name: "a".into(), link: false, attrs: 0, st_flags: 0, dev: None }] } else { Vec::new() },
            markers: vec![false],
        })
    }
}

/// THE ROLL'S END. The roll keeps 82 px (18 + the bar's 46 + 18) after its last row: scrolled to its end, the last
/// row's lower edge stands 18 px above the bar's top, and the scroller's band and the scroll bar's range are the
/// roll with that room in it. Both looks.
///
/// FALSIFIER (roll_view.rs): drop `+ END_PAD` where `frame` forms `total` (the band is 82 px shorter and the last
/// row ends at the window's lower edge, under the bar); `END_PAD = 64.0` (the row touches the bar's top).
#[test]
fn at_the_rolls_end_the_last_row_stands_18_px_above_the_bar() {
    const PHOTOS: usize = 400;
    for glass in [false, true] {
        let app = boot(1600.0, 1000.0);
        looks(&app, glass);
        let tree = Arc::new(Tree { per: PHOTOS });
        let mut view = RollView::with(&app, Box::new(move |root, width, size| RollModel::start(tree.clone(), root, app_walk_config(), width, size)), None);
        library(&app, true);
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            view.frame(&app, Some(Path::new("R")));
            if view.snapshot().is_some_and(|s| s.order.photos.len() == PHOTOS && s.progress == Progress::Finished) {
                break;
            }
            assert!(Instant::now() < end, "the roll never reached {PHOTOS} photos");
            std::thread::yield_now();
        }
        app.invoke_roll_seek(1.0);
        view.frame(&app, Some(Path::new("R")));
        flush();
        view.frame(&app, Some(Path::new("R")));
        flush();
        let snap = view.snapshot().expect("a snapshot").clone();
        let (pos, visible) = (view.pos(&app), f64::from(app.get_roll_view_h()));
        let total = TOP_PAD + snap.layout.height() + 82.0;
        assert!(total > visible + 82.0, "glass {glass}: the roll is taller than the view");
        let last = snap.layout.tile_rect(PHOTOS - 1).expect("the last tile");
        assert_eq!(last.y + last.h, snap.layout.height(), "glass {glass}: the layout ends with its last row");
        assert_eq!(f64::from(app.get_roll_band_h()), total, "glass {glass}: the scroller's band is the roll with its end's room");
        assert_eq!(pos, total - visible, "glass {glass}: the end of the scroll");
        assert_eq!(app.get_roll_bar_frac(), 1.0, "glass {glass}: the scroll bar at its end");
        assert_eq!(app.get_roll_bar_vis(), (visible / total) as f32, "glass {glass}: the scroll bar's range is the roll with its end's room");
        let (roll, bar) = (by_id(&app, "MainWindow::rollstage"), by_id(&app, "RollStage::bottombar"));
        // the last row's lower edge and the bar's top, both from the roll's top
        let (row_end, bar_top) = (TOP_PAD + last.y + last.h - pos, f64::from(bar.1 - roll.1));
        assert!((bar_top - row_end - 18.0).abs() < 1e-3, "glass {glass}: the last row ends 18 px above the bar (row {row_end}, bar {bar_top})");
    }
}

/// The bar alone in a window of its own, its side set by the row (`timeline`, the window's `roll-timeline` in the app).
/// This window carries no element debug info, so the rows below read its rectangles from the item tree (`fills`).
mod fx {
    slint::slint! {
        import { Theme } from "../ui/theme.slint";
        import { LibraryBottomBar } from "../ui/library_bar.slint";
        export { Theme }
        export component BarAlone inherits Window {
            width: 400px; height: 100px;
            in property <bool> glass: false;
            in-out property <bool> timeline: false;
            bar := LibraryBottomBar { x: 20px; y: 20px; new-glass: root.glass; timeline: root.timeline; }
        }
    }
}

/// Every rectangle drawn in `win` with a fill of its own: its colour and its box in the window.
fn fills(win: &slint::Window) -> Vec<(slint::Color, R)> {
    use i_slint_core::item_tree::ItemRc;
    use i_slint_core::items::{BasicBorderRectangle, BorderRectangle, Rectangle};
    use std::ops::ControlFlow;
    let root = ItemRc::new_root(i_slint_core::window::WindowInner::from_pub(win).component());
    let mut out = Vec::new();
    root.visit_descendants(|it| {
        let fill = it
            .downcast::<BorderRectangle>()
            .map(|r| r.as_pin_ref().background())
            .or_else(|| it.downcast::<BasicBorderRectangle>().map(|r| r.as_pin_ref().background()))
            .or_else(|| it.downcast::<Rectangle>().map(|r| r.as_pin_ref().background()));
        if let Some(b) = fill {
            let g = it.geometry();
            let p = it.map_to_window(g.origin);
            out.push((b.color(), (p.x, p.y, g.width(), g.height())));
        }
        ControlFlow::<()>::Continue(())
    });
    out
}

/// THE CHOSEN SIDE AND THE WASH ARE A SIDE'S RECTANGLE, ONE EQUAL GAP APART. In the bar alone, both looks, the five
/// scales: with Folder chosen the chosen side stands one gap from the track's
/// left and the pointer on Timeline's side brings the hover wash there, on a side's rectangle: one gap from the chosen
/// side and one from the track's right edge; with Timeline chosen the chosen side stands one gap from the track's right
/// edge and the pointer on Folder's side brings the wash one gap from the track's left and one from the chosen side.
/// The three distances across, the two sides (chosen side and wash) and the track are whole real pixels, as
/// `GAP_PX` and `SIDE_PX`; the track's height and a side's height as `BAR_TRACK_H_PX` less two gaps.
///
/// FALSIFIERS (library_bar.slint, `FolderTimelineSwitch`): `x: 3px + root.sel * root.side-w;` on `side` (the right
/// place at x 75: touching the left one, 6 px from the right edge); `x: 3px + root.hov * root.side-w;` on `wash` (the
/// wash at the old place).
#[test]
fn with_timeline_free_the_chosen_side_and_the_wash_stand_one_equal_gap_apart() {
    let _ = boot(1200.0, 800.0); // the testing backend
    for glass in [false, true] {
        for (i, s) in SCALES.into_iter().enumerate() {
            let (gap, sidew, trackw) = geo(i);
            for timeline in [false, true] {
                let at = format!("glass {glass}, {s}, {} chosen", if timeline { "Timeline" } else { "Folder" });
                let ui = fx::BarAlone::new().expect("the bar alone");
                ui.global::<fx::Theme>().set_device_scale(s);
                ui.set_glass(glass);
                ui.set_timeline(timeline);
                ui.window().set_size(slint::LogicalSize::new(400.0, 100.0));
                flush();
                i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(400)); // any glide lands
                flush();
                let t = ui.global::<fx::Theme>();
                let (accent, wash_c) = (t.get_accent(), t.get_hover());
                let track_c = if glass { t.get_dark_glass() } else { t.get_well() };
                let f = fills(ui.window());
                // wider than the size switch's step (36 px) and, for the track, than its track (120 px)
                // only the switch's own rectangles (in Timeline the levels stand after it, with a track and a chosen cell)
                let one = |c: slint::Color, what: &str, f: &[(slint::Color, R)]| -> R {
                    let min = if what == "track" { 140.0 } else { 50.0 };
                    // the switch stands after the Up button and 8 px (drift item 2)
                    let end = 20.0 + super::bar_pad(i) + super::up_w(i) + 8.0 + trackw + 0.01;
                    let v: Vec<R> = f.iter().filter(|(k, r)| *k == c && r.2 > min && r.0 + r.2 <= end).map(|(_, r)| *r).collect();
                    assert_eq!(v.len(), 1, "{at}: one {what} ({f:?})");
                    v[0]
                };
                let track = one(track_c, "track", &f);
                let side = one(accent, "chosen side", &f);
                let (th, ch) = (super::track_h(i), super::cell_h(i));
                assert!(near(track.2, trackw) && near(track.3, th) && whole(track.2, s), "{at}: the track ({track:?})");
                assert!(near(side.2, sidew) && near(side.3, ch) && whole(side.2, s), "{at}: the chosen side is a side ({side:?})");
                assert!(near(side.1 - track.1, gap), "{at}: one gap from the track's top ({side:?} in {track:?})");
                let (sx, other) = if timeline { (2.0 * gap + sidew, gap) } else { (gap, 2.0 * gap + sidew) };
                assert!(near(side.0 - track.0, sx), "{at}: the chosen side at {sx} ({side:?} in {track:?})");
                // the pointer on the other side's middle
                let (x, y) = (track.0 + other + sidew / 2.0, track.1 + th / 2.0);
                {
                    use i_slint_core::input::MouseEvent;
                    use i_slint_core::lengths::LogicalPoint;
                    i_slint_core::window::WindowInner::from_pub(ui.window())
                        .process_mouse_input(MouseEvent::Moved { position: LogicalPoint::new(x, y), touch_finger_id: 0 });
                    flush();
                }
                let f = fills(ui.window());
                let wash = one(wash_c, "wash", &f);
                assert!(near(wash.2, side.2) && near(wash.3, side.3) && near(wash.1, side.1), "{at}: the wash is a side's rectangle ({wash:?}, {side:?})");
                let (l, r) = if timeline { (wash, side) } else { (side, wash) };
                let across = [l.0 - track.0, r.0 - (l.0 + l.2), track.0 + track.2 - (r.0 + r.2)];
                for d in across {
                    assert!(near(d, gap) && whole(d, s), "{at}: the three distances across are one gap, {} real px ({across:?})", GAP_PX[i]);
                }
            }
        }
    }
}

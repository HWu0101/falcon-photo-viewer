//! The title bar's way between the photo view and the Library (17 November 2026; brief
//! `memory_archive/rounds/2026-11-15_library_build/BRIEF-B3-titlebar-way.md`, values `SPEC-B3-step6bc.md` section 1 and
//! its rulings 1, 2, 5 and 14). In the photo view a third section button, Library, after filmstrip and grid; in the Library the `ViewSwitch` (Photo | Library) in the
//! three's place. Rig tests (Slint's testing backend, no window, no GPU); `Theme.device-scale` is set to each scale, so
//! the layout is the one that scale produces, in app px.

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use crate::test_rig::{all, boot_title_row as boot, by_id, even, flush, hover, mid, point_click as click, rect, whole, R};
use crate::ui;

/// The scales the owner's Windows offers.
const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];

/// THE LIBRARY'S BOTTOM BAR IN WHOLE REAL PIXELS, per scale of `SCALES` (B4, 19 November 2026; the main session for the
/// owner: "ONE distance, the same whole number of real pixels on all five sides"): the bar's padding (the nearest whole
/// number to 6 px), its three sliders' track height (34 px, rounded down where it is not whole) and their one distance
/// across and down (the nearest whole number to 3 px that keeps each track nearest its drawn width).
const BAR_PAD_PX: [f32; 5] = [6.0, 8.0, 9.0, 11.0, 12.0];
const BAR_TRACK_H_PX: [f32; 5] = [34.0, 42.0, 51.0, 59.0, 68.0];
const BAR_GAP_PX: [f32; 5] = [3.0, 4.0, 5.0, 5.0, 6.0];
/// The size switch's step (the nearest whole number to 36 px); its track is three steps and four distances.
const SIZE_STEP_PX: [f32; 5] = [36.0, 45.0, 54.0, 63.0, 72.0];

/// In app px at scale `i` of `SCALES`: the bar's padding, its sliders' track height, a cell's height (the track less
/// the one distance above and below), the size switch's width and the left edge of its step `k`.
fn bar_pad(i: usize) -> f32 {
    BAR_PAD_PX[i] / SCALES[i]
}
fn track_h(i: usize) -> f32 {
    BAR_TRACK_H_PX[i] / SCALES[i]
}
fn cell_h(i: usize) -> f32 {
    (BAR_TRACK_H_PX[i] - 2.0 * BAR_GAP_PX[i]) / SCALES[i]
}
/// The Up button (drift item 2, 2 December 2026): a square as high as the bar's tracks.
fn up_w(i: usize) -> f32 {
    track_h(i)
}
fn size_w(i: usize) -> f32 {
    (3.0 * SIZE_STEP_PX[i] + 4.0 * BAR_GAP_PX[i]) / SCALES[i]
}
fn size_step_x(i: usize, k: usize) -> f32 {
    (BAR_GAP_PX[i] + k as f32 * (SIZE_STEP_PX[i] + BAR_GAP_PX[i])) / SCALES[i]
}

/// `len` app px in the real pixels `Theme.view-px` gives the hosts of the Photo | Library icons: an odd number at 150 %
/// (the next odd one up), else `even`'s (the Library button's width).
fn view(len: f32, s: f32) -> f32 {
    if (1.375..1.625).contains(&s) {
        even(len - 1.0 / s, s) + 1.0 / s
    } else {
        even(len, s)
    }
}

/// The room of Back and Forward in the centre group (`hudclip.nav-room`, toolbar.slint): the pair's two squares
/// (`even` of 26 px) and the row's gap (6 px as glass, 8 in legacy blur), the nearest whole real pixels at `s`
/// (`Theme.line-px`): 58 px as glass and 60 in legacy blur at 100 %.
pub(super) fn nav_room(glass: bool, s: f32) -> f32 {
    let gap = if glass { 6.0 } else { 8.0 };
    ((2.0 * even(26.0, s) + gap) * s).round().max(1.0) / s
}

/// The window is `band + 466` px wide: the title bar's centre band (`hudclip`) is the window less the 286 and 180 px
/// its left and right groups keep (Windows; toolbar.slint).
fn set_band(app: &ui::MainWindow, band: f32) {
    app.window().set_size(slint::LogicalSize::new(band + 466.0, 800.0));
    hover(app, 100.0, 300.0);
}

/// WHERE IT STANDS. In both looks, the photo view: three section buttons in one row, the third the Library button, as far after grid as grid is after filmstrip, of their
/// height and 38 px wide in both looks (its neighbours 26 px as glass), its icon the Library icon; a click on it shows
/// the Library. The Library: no section button is mounted and the switch is, 74 px wide, first in the row (left of
/// every count chip), at the row's top and of the row's height; a click on its Photo side shows the photo view and the
/// three are back; a click on its Library side changes nothing.
///
/// FALSIFIERS (toolbar.slint unless said): drop `&& !root.library-view` from the filmstrip button's `if` (run red: a
/// section button beside the switch); mount the switch after the path's piece: not first in the row; drop the
/// "library" or the "photo-view" arm of `toolbar-action` (main_window.slint): the click changes nothing.
#[test]
fn the_way_stands_where_the_three_stood() {
    for glass in [false, true] {
        let app = boot(1440.0, 900.0);
        app.set_stage_under_on(glass);
        app.set_title_bar_way(0); // "Today", what this row tests (no longer the default since 27 November 2026)
        // the photo view
        hover(&app, 100.0, 300.0);
        assert!(!app.get_library_view(), "the photo view at the start");
        let chips = all(&app, "SectionChip");
        assert_eq!(chips.len(), 3, "glass {glass}, Photo: filmstrip, grid, Library");
        assert_eq!(all(&app, "ViewSwitch").len(), 0, "glass {glass}, Photo: no switch");
        let (f, g, l) = (chips[0], chips[1], chips[2]);
        assert!((g.0 - f.0 - (l.0 - g.0)).abs() < 1e-3 && l.0 > g.0, "glass {glass}: the Library button at x {} after grid at {} and filmstrip at {}", l.0, g.0, f.0);
        assert!((l.1 - g.1).abs() < 1e-3 && (l.3 - g.3).abs() < 1e-3, "glass {glass}: the Library button {l:?} beside grid {g:?}");
        assert!((l.2 - 38.0).abs() < 1e-3 && (g.2 - if glass { 26.0 } else { 34.0 }).abs() < 1e-3, "glass {glass}: the Library button is {} wide and grid {}", l.2, g.2);
        let icons = all(&app, "LibraryViewGlyph");
        assert_eq!(icons.len(), 1, "glass {glass}: one Library icon, the button's");
        let (d, c) = (mid(icons[0]), mid(l));
        assert!((d.0 - c.0).abs() < 0.01 && (d.1 - c.1).abs() < 0.01, "glass {glass}: the Library icon's centre {d:?} on its button's {c:?}");
        // a click on the Library button
        click(&app, c.0, c.1);
        assert!(app.get_library_view(), "glass {glass}: a click on the Library button shows the Library");
        hover(&app, 100.0, 300.0);
        assert_eq!(all(&app, "SectionChip").len(), 0, "glass {glass}, Library: the three buttons are not mounted");
        let sw = all(&app, "ViewSwitch");
        assert_eq!(sw.len(), 1, "glass {glass}, Library: the switch");
        let sw = sw[0];
        assert!((sw.2 - 74.0).abs() < 1e-3, "glass {glass}: the switch is {} wide, not 2 + 34 + 2 + 34 + 2", sw.2);
        let counts = all(&app, "HudChip");
        assert_eq!(counts.len(), 3, "glass {glass}, Library: the count chips stay (hiding them is a later job)");
        assert!(counts.iter().all(|k| sw.0 + sw.2 < k.0), "glass {glass}: the switch {sw:?} is first in the row, before {counts:?}");
        assert!((sw.1 - f.1).abs() < 1e-3 && (sw.3 - f.3).abs() < 1e-3, "glass {glass}: the switch {sw:?} at the row's top and height, as the buttons were ({f:?})");
        // its Library side: nothing changes; its Photo side: back to the photo view
        click(&app, sw.0 + sw.2 * 0.75, sw.1 + sw.3 / 2.0);
        assert!(app.get_library_view(), "glass {glass}: a click on the chosen side changes nothing");
        click(&app, sw.0 + sw.2 * 0.25, sw.1 + sw.3 / 2.0);
        assert!(!app.get_library_view(), "glass {glass}: a click on the Photo side shows the photo view");
        hover(&app, 100.0, 300.0);
        assert_eq!((all(&app, "SectionChip").len(), all(&app, "ViewSwitch").len()), (3, 0), "glass {glass}: the three are back");
    }
}

/// THE SWITCH IS `Seg`'S GEOMETRY AT ITS OWN SIZE, AT EVERY SCALE, IN BOTH LOOKS (the owner, 19 November 2026: "the
/// spacing in all gaps are equal ... it is simply a recolor/resize of the normal 2-element seg slider, and 40 for its
/// height"). In real pixels per scale (100, 125, 150, 175, 200 %): the distance from the track's edge to a cell, on all
/// four sides, and the gap between the two cells are ONE whole number (2, 3, 3, 3, 4); the two cells are equal (34 x 22,
/// 42 x 28, 51 x 34, 60 x 40, 68 x 44: even across, odd at 150 %); the track is 74 x 26, 93 x 34, 111 x 40, 129 x 46,
/// 148 x 52 (its height the row's, `even-px`), on a whole real pixel. The thumb (Library chosen) is the Library cell's
/// rectangle and, with the pointer on the Photo cell, the hover wash is the Photo cell's. Each icon's box is centred
/// across in its cell (0.01 px) and down in the track, except at 150 %, where it stands half a real pixel above the
/// middle (`Theme.view-y`), so its centre lies on a whole real pixel at 100, 125, 175 and 200 % and on the middle of one
/// at 150 %, each way.
///
/// FALSIFIERS (library_bar.slint unless said; each run red): today's 2 px inset in halves (the thumb and the wash at
/// `root.sel * root.width / 2 + 2px`, `root.width / 2 - 4px` wide), with the track's `height: Theme.view-px(26px);` and
/// `view-cell: 38px;` (main_window.slint): "the track is 82 x 26 real px"; the gap between the cells written `2px` (the
/// thumb at `root.gap + root.sel * (root.cell + 2px)`): at 125 % "across [3, 2.5, 3.5]"; the Photo icon centred in the
/// old half (`x: (root.width / 2 - self.width) / 2;`): at 100 % its centre 596.5 against the cell's 597.
#[test]
fn the_switch_is_seg_s_geometry_at_every_scale() {
    let gap = [2.0f32, 3.0, 3.0, 3.0, 4.0];
    let cell = [(34.0f32, 22.0f32), (42.0, 28.0), (51.0, 34.0), (60.0, 40.0), (68.0, 44.0)];
    let track = [(74.0f32, 26.0f32), (93.0, 34.0), (111.0, 40.0), (129.0, 46.0), (148.0, 52.0)];
    for glass in [false, true] {
        for (si, s) in SCALES.into_iter().enumerate() {
            let app = boot(1440.0, 900.0);
            app.global::<ui::Theme>().set_device_scale(s);
            app.set_stage_under_on(glass);
            app.set_title_bar_way(0); // "Today", what this row tests (no longer the default since 27 November 2026)
            app.set_library_view(true);
            hover(&app, 100.0, 300.0);
            let at = format!("glass {glass} at {s}");
            let t = all(&app, "ViewSwitch");
            assert_eq!(t.len(), 1, "{at}: the switch");
            let t = t[0];
            let real = |v: f32| v * s;
            assert!((real(t.2) - track[si].0).abs() < 2e-3 && (real(t.3) - track[si].1).abs() < 2e-3, "{at}: the track is {} x {} real px, not {:?}", real(t.2), real(t.3), track[si]);
            assert!(whole(t.0, s) && whole(t.1, s), "{at}: the track at real ({}, {})", real(t.0), real(t.1));
            // the pointer on the Photo cell, which is not chosen: the wash shows there
            let wash = by_id(&app, "ViewSwitch::wash");
            hover(&app, mid(wash).0, mid(wash).1);
            let (wash, thumb) = (by_id(&app, "ViewSwitch::wash"), by_id(&app, "ViewSwitch::thumb"));
            assert!(thumb.0 > wash.0, "{at}: the thumb {thumb:?} on the Library cell, right of the wash {wash:?}");
            let across = [wash.0 - t.0, thumb.0 - (wash.0 + wash.2), t.0 + t.2 - (thumb.0 + thumb.2)];
            let down = [wash.1 - t.1, t.1 + t.3 - (wash.1 + wash.3), thumb.1 - t.1, t.1 + t.3 - (thumb.1 + thumb.3)];
            for d in across.iter().chain(&down) {
                assert!((real(*d) - gap[si]).abs() < 2e-3, "{at}: across {:?} and down {:?} real px, each not {}", across.map(real), down.map(real), gap[si]);
            }
            for (what, r) in [("the wash (Photo cell)", wash), ("the thumb (Library cell)", thumb)] {
                assert!((real(r.2) - cell[si].0).abs() < 2e-3 && (real(r.3) - cell[si].1).abs() < 2e-3, "{at}: {what} is {} x {} real px, not {:?}", real(r.2), real(r.3), cell[si]);
            }
            let k = if s == 1.5 { 0.5 / s } else { 0.0 };
            for (ty, size, host) in [("PhotoViewGlyph", 18.0, wash), ("LibraryViewGlyph", 22.0, thumb)] {
                let i = all(&app, ty);
                assert_eq!(i.len(), 1, "{at}: one {ty}");
                assert!((i[0].2 - size).abs() < 1e-3 && (i[0].3 - size).abs() < 1e-3, "{at}: the {ty}'s box is {} x {}", i[0].2, i[0].3);
                let d = mid(i[0]);
                assert!((d.0 - mid(host).0).abs() < 0.01, "{at}: the {ty}'s centre {d:?} across is not its cell's {:?}", mid(host));
                assert!((d.1 - (mid(t).1 - k)).abs() < 0.01, "{at}: the {ty}'s centre {d:?} down, the track's middle {}", mid(t).1);
                assert!(whole(d.0 - k, s) && whole(d.1 - k, s), "{at}: the {ty}'s centre at real ({}, {})", real(d.0), real(d.1));
            }
        }
    }
}

/// THE LIBRARY BUTTON IS THE ROW'S HEIGHT, AND ITS ICON, AT EVERY SCALE, IN BOTH LOOKS: the button is `view-px(38)`
/// wide (the owner, 17 November 2026: "widen the button ... be consistent with what the photo|library switch's sizing
/// is"; odd real pixels at 150 % only) and `even-px(26)` high, the row's height (40 real pixels at 150 %; the owner, 19
/// November 2026: "40 for its height"), its top and bottom level with grid's; the icon's 22 px box is centred across
/// (0.01 px) and down, except at 150 %, where the room above it is one real pixel less than the room below; its centre
/// is a whole real pixel (at 150 % the middle of one).
/// FALSIFIERS (each run red): the Library button's mount `height: Theme.view-px(26px);` (toolbar.slint): at 150 % "the
/// button is 38 x 26" (39 real pixels); `Theme.view-y` without its half pixel (`(host - box) / 2`, theme.slint): at
/// 150 % 3.5 real px above the icon's box and 3.5 below.
#[test]
fn the_library_button_is_the_row_s_height_at_every_scale() {
    for glass in [false, true] {
        for s in SCALES {
            let app = boot(1440.0, 900.0);
            app.global::<ui::Theme>().set_device_scale(s);
            app.set_stage_under_on(glass);
            app.set_title_bar_way(0); // "Today", what this row tests (no longer the default since 27 November 2026)
            hover(&app, 100.0, 300.0);
            let at = format!("glass {glass} at {s}");
            let chips = all(&app, "SectionChip");
            assert_eq!(chips.len(), 3, "{at}");
            let (g, l) = (chips[1], chips[2]);
            assert!((l.2 - view(38.0, s)).abs() < 1e-3 && (l.3 - even(26.0, s)).abs() < 1e-3, "{at}: the button is {} x {}", l.2, l.3);
            assert!((l.1 - g.1).abs() < 1e-3 && (l.1 + l.3 - (g.1 + g.3)).abs() < 1e-3, "{at}: the button's top and bottom {l:?}, grid's {g:?}");
            assert!(whole(l.0, s) && whole(l.1, s), "{at}: the button at ({}, {})", l.0, l.1);
            if s == 1.5 {
                assert!(((l.3 * s) - 40.0).abs() < 2e-3, "{at}: 40 real pixels tall, not {}", l.3 * s);
            }
            let i = all(&app, "LibraryViewGlyph");
            assert_eq!(i.len(), 1);
            let i = i[0];
            let (above, below) = ((i.1 - l.1) * s, (l.1 + l.3 - (i.1 + i.3)) * s);
            let want = if s == 1.5 { 1.0 } else { 0.0 };
            assert!((below - above - want).abs() < 2e-3, "{at}: the icon's box has {above} real px above and {below} below");
            let (d, c) = (mid(i), mid(l));
            assert!((d.0 - c.0).abs() < 0.01, "{at}: the icon's centre {d:?} across, the button's {c:?}");
            let k = if s == 1.5 { 0.5 / s } else { 0.0 };
            assert!(whole(d.0 - k, s) && whole(d.1 - k, s), "{at}: the icon's centre at real ({}, {})", d.0 * s, d.1 * s);
        }
    }
}

/// THE THREE TOOLTIPS (SPEC 1.1): the Library button says `Show library view`; the switch's Photo cell `Back to photo
/// view`, centred under that cell; its Library cell `Library view`, centred under that one; leaving the switch
/// clears its tip, and so does the click that leaves the Library (the switch is unmounted by it and could not clear
/// it later).
///
/// FALSIFIERS: change a word of one of the three strings (toolbar.slint); swap `photo-tip` and `library-tip` at the
/// switch's mount (run red); drop the clear in `ViewSwitch.pick` (library_bar.slint): the
/// tip `Back to photo view` stays up in the photo view; drop the last `else if` of `changed hov`: it stays after the
/// pointer leaves.
#[test]
fn the_three_tooltips_say_their_words() {
    for glass in [false, true] {
        let app = boot(1440.0, 900.0);
        app.set_stage_under_on(glass);
        app.set_title_bar_way(0); // "Today", what this row tests (no longer the default since 27 November 2026)
        hover(&app, 100.0, 300.0);
        let tip = || app.global::<ui::Tip>().get_text().to_string();
        let l = all(&app, "SectionChip")[2];
        hover(&app, mid(l).0, mid(l).1);
        assert_eq!(tip(), "Show library view", "glass {glass}: the Library button's tip");
        assert!((app.global::<ui::Tip>().get_cx() - mid(l).0).abs() < 1e-3, "glass {glass}: under the button's middle");
        click(&app, mid(l).0, mid(l).1);
        assert!(app.get_library_view());
        // (the row is centred again without the button, so another member may now lie under the pointer and say its own)
        assert_ne!(tip(), "Show library view", "glass {glass}: the click clears the button's tip");
        hover(&app, 100.0, 300.0);
        let t = all(&app, "ViewSwitch")[0];
        let y = t.1 + t.3 / 2.0;
        hover(&app, t.0 + t.2 * 0.25, y);
        assert_eq!(tip(), "Back to photo view", "glass {glass}: the Photo cell's tip");
        let (photo, library) = (mid(by_id(&app, "ViewSwitch::wash")).0, mid(by_id(&app, "ViewSwitch::thumb")).0);
        assert!((app.global::<ui::Tip>().get_cx() - photo).abs() < 1e-3, "glass {glass}: under the Photo cell's middle");
        hover(&app, t.0 + t.2 * 0.75, y);
        assert_eq!(tip(), "Library view", "glass {glass}: the Library cell's tip");
        assert!((app.global::<ui::Tip>().get_cx() - library).abs() < 1e-3, "glass {glass}: under the Library cell's middle");
        hover(&app, 100.0, 300.0);
        assert_eq!(tip(), "", "glass {glass}: leaving the switch clears its tip");
        hover(&app, t.0 + t.2 * 0.25, y);
        assert_eq!(tip(), "Back to photo view");
        click(&app, t.0 + t.2 * 0.25, y);
        assert!(!app.get_library_view());
        assert_ne!(tip(), "Back to photo view", "glass {glass}: the click back to the photo view clears the tip");
    }
}

/// THE NARROW WINDOW'S STEPS. The Library button is one more member of the group (38 + 8 px), so every seam is 46 px
/// later than with the two buttons alone, and Back and Forward (always in the group, 2 December 2026) add their room
/// (`nav_room`: 58 px as glass, 60 in legacy blur) to every seam: the count chips to 430 + it (the path's least 60 px
/// beside them: they leave before the path, 6 December 2026), the buttons to 122 + it,
/// and the THREE leave together at a band under 122 px + it (never two of them, never the Library button alone); in the Library the switch
/// leaves on that same seam, as the three do; a tip of the button or the switch that is up when they leave is
/// cleared, and another control's tip is not.
///
/// FALSIFIERS (toolbar.slint): `property <length> lib-room: 0px;` (run red: three buttons in a band of 76 px, wider
/// than it); drop `+ self.lib-room` from `ctrl-show` alone: the same; drop `hudclip.ctrl-show` from the switch's or the
/// Library button's `if`: it stays in a band with no room; drop the new line of `changed ctrl-show`: the tip stays up.
#[test]
fn the_button_and_the_switch_leave_with_their_neighbours() {
    for glass in [false, true] {
        let app = boot(1440.0, 900.0);
        app.set_stage_under_on(glass);
        app.set_title_bar_way(0); // "Today", what this row tests (no longer the default since 27 November 2026)
        let n = |ty: &str| all(&app, ty).len();
        let nav = nav_room(glass, 1.0);
        // the photo view
        for (band, chips, counts) in [(430.0, 3, 3), (429.0, 3, 0), (122.0, 3, 0), (121.0, 0, 0), (76.0, 0, 0)] {
            let band = if band > 76.0 { band + nav } else { band };
            set_band(&app, band);
            assert_eq!((n("SectionChip"), n("HudChip"), n("ViewSwitch")), (chips, counts, 0), "glass {glass}, Photo, band {band}");
            if chips == 3 {
                let c = all(&app, "SectionChip");
                let clip = by_id(&app, "MainToolbar::hudclip");
                assert!(c[0].0 >= clip.0 - 1e-3 && c[2].0 + c[2].2 <= clip.0 + clip.2 + 1e-3, "glass {glass}, band {band}: the three {c:?} inside the band {clip:?}");
            }
        }
        // the Library
        app.set_library_view(true);
        for (band, sw, counts) in [(430.0, 1, 3), (429.0, 1, 0), (122.0, 1, 0), (121.0, 0, 0)] {
            let band = band + nav;
            set_band(&app, band);
            assert_eq!((n("SectionChip"), n("HudChip"), n("ViewSwitch")), (0, counts, sw), "glass {glass}, Library, band {band}");
        }
        // a tip that is up when they leave
        for (view, tip) in [(false, "Show library view"), (true, "Back to photo view"), (true, "Library view"), (true, "Settings")] {
            app.set_library_view(view);
            set_band(&app, 400.0);
            app.global::<ui::Tip>().set_text(tip.into());
            set_band(&app, 100.0);
            assert_eq!(app.global::<ui::Tip>().get_text(), if tip == "Settings" { "Settings" } else { "" }, "glass {glass}: '{tip}' after the seam");
        }
    }
}

/// THE SWITCH FADES IN ON ITS SEAM AS ITS NEIGHBOURS DO (19 November 2026; brief `BRIEF-B3-kind-fixes.md` item 2). Its
/// kind is a control of the title bar's centre group that shows and hides on the `ctrl-show` seam; the reference is
/// the section buttons' mounts (`opacity: hudclip.ctrl-eff`, toolbar.slint). The switch's opacity is `view-eff`, made
/// by the reference's rule from `ctrl-show` and "Interface motion" without its photo-count term, and step for step it is the section buttons' opacity under the same steps: a band under the seam (gone), past it,
/// 50 and 300 ms later with motion on, then under and past it with motion off (whole at once). It does not wait for a
/// folder's photos (it is the way back to the photo view): with none it is still whole. Both looks.
/// As measured here, the section buttons themselves come back WHOLE at once when the band grows past the seam with
/// motion on: their fade value is not read while they are unmounted, so it has no other value to fade from. The
/// switch does exactly the same.
///
/// FALSIFIER (toolbar.slint): `opacity: hudclip.ctrl-eff;` on the `ViewSwitch` (0 in an empty folder: "with no photos
/// the switch still comes to 1").
#[test]
fn the_switch_fades_in_on_its_seam_with_interface_motion() {
    let tick = |ms: u64| {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
        flush();
    };
    let steps = |app: &ui::MainWindow, kind: &str| -> Vec<Option<f32>> {
        let seen = || E::find_by_element_type_name(app, kind).next().map(|e| e.computed_opacity());
        let mut got = Vec::new();
        app.set_motion_ui(true);
        set_band(app, 100.0);
        got.push(seen());
        set_band(app, 400.0);
        got.push(seen());
        tick(50);
        got.push(seen());
        tick(300);
        got.push(seen());
        app.set_motion_ui(false);
        set_band(app, 100.0);
        got.push(seen());
        set_band(app, 400.0);
        got.push(seen());
        got
    };
    for glass in [false, true] {
        for photos in [40, 0] {
            let at = format!("glass {glass}, {photos} photos");
            let app = boot(1440.0, 900.0);
            app.set_stage_under_on(glass);
            app.set_title_bar_way(0); // "Today", what this row tests (no longer the default since 27 November 2026)
            app.set_count_all(photos);
            app.set_library_view(true);
            flush();
            let switch = steps(&app, "ViewSwitch");
            let app = boot(1440.0, 900.0);
            app.set_stage_under_on(glass);
            app.set_title_bar_way(0); // "Today", what this row tests (no longer the default since 27 November 2026)
            flush();
            let buttons = steps(&app, "SectionChip");
            println!("FADE {at}: the switch {switch:?}, the section buttons (40 photos) {buttons:?}");
            if photos > 0 {
                assert_eq!(switch, buttons, "{at}: the switch's opacity is the section buttons' at every step");
            } else {
                assert_eq!(switch[3], Some(1.0), "{at}: with no photos the switch still comes to 1");
            }
            assert_eq!((switch[0], switch[4], switch[5]), (None, None, Some(1.0)), "{at}: gone under the seam; whole at once with motion off");
        }
    }
}

// 17 November 2026: while the Library is shown, the photo view's parts are not shown and take no input (a child module
// here, on this file's rig helpers).
#[path = "library_alone_tests.rs"]
mod library_alone_tests;

// 22 November 2026: the title bar's right part two ways, the row of folders and its presses, the M3 icons' flag (a child
// module here, on this file's rig helpers).
#[path = "title_bar_ways_tests.rs"]
mod title_bar_ways_tests;

// 17 November 2026: the Library's bottom bar with the Folder | Timeline switch (a child module here, on this file's
// rig helpers).
#[path = "library_bottombar_tests.rs"]
mod library_bottombar_tests;

// 17 November 2026: the size switch on the Library's bottom bar (a child module here, on this file's rig helpers).
#[path = "library_sizeswitch_tests.rs"]
mod library_sizeswitch_tests;

// 19 November 2026: the bottom bar in Timeline: the live switch, the levels, the note and the reading line (a child
// module here, on this file's rig helpers).
#[path = "library_timeline_bar_tests.rs"]
mod library_timeline_bar_tests;

// 30 November 2026: the bottom bar in a narrow window, the levels in a bar of their own above it (a child module here, on
// this file's rig helpers).
#[path = "library_narrow_bar_tests.rs"]
mod library_narrow_bar_tests;

// 17 November 2026: Ctrl + wheel changes the tile size in the Library (a child module here, on this file's rig helpers).
#[path = "library_ctrlwheel_tests.rs"]
mod library_ctrlwheel_tests;

// 17 November 2026: the Settings sheet's LIBRARY section and its one switch (a child module here, on this file's rig
// helpers).
#[path = "library_settings_tests.rs"]
mod library_settings_tests;

// 19 November 2026: the Library's scroll bar clear of the window's resize zone (a child module here, on this file's rig
// helpers).
#[path = "library_rollbar_tests.rs"]
mod library_rollbar_tests;

/// THE NUMBERS LIVE IN ONE PLACE EACH (18 and 19 November 2026; briefs `BRIEF-B3-switch-picks-library-dots.md` and
/// `BRIEF-B3-switch-seg-scrollbar.md`): a cell's width is the window's `view-cell` (main_window.slint), 34 px; the photo
/// view's Library button's width is its own, `lib-width` (toolbar.slint), 38 px, and its room in the title bar
/// (`lib-room`) is that + 8 px. At cells of 30, 34 and 38 px and every scale: the switch is two cells of
/// `Theme.view-near-px(view-cell)` and three gaps, the button stays `view-px(38)` wide, and a band 1 px narrower than
/// 76 + 46 + Back and Forward's room (`nav_room` at that scale) holds none of the three section buttons, a band of
/// exactly that holds all three. The rig checks the
/// switch's cell against the nearest whole real pixels (as `Theme.view-near-px` makes it, with the parity
/// `Theme.view-odd` decides) and the button against `view-px` (rounded up).
///
/// FALSIFIER: `view-cell: 38px;` (main_window.slint; run red: "the cell is 34 px").
#[test]
fn the_cell_s_width_lives_in_one_place() {
    assert!((boot(1440.0, 900.0).get_view_cell() - 34.0).abs() < 1e-3, "the cell is 34 px");
    // `ViewSwitch.gap` as the rig reads it: the whole real pixels that keep the track nearest 2 cells + 3 x 2 px
    let near = |len: f32, s: f32| -> f32 {
        let odd = if (1.375..1.625).contains(&s) { 1.0 } else { 0.0 };
        (((len * s - odd) / 2.0).round() * 2.0 + odd) / s
    };
    for w in [30.0f32, 34.0, 38.0] {
        for s in SCALES {
            let app = boot(1440.0, 900.0);
            app.global::<ui::Theme>().set_device_scale(s);
            app.set_view_cell(w);
            hover(&app, 100.0, 300.0);
            let at = format!("cell {w} at {s}");
            let chips = all(&app, "SectionChip");
            assert_eq!(chips.len(), 3, "{at}");
            assert!((chips[2].2 - view(38.0, s)).abs() < 1e-3, "{at}: the Library button is {} wide", chips[2].2);
            let room = 76.0 + 38.0 + 8.0 + nav_room(app.get_stage_under_on(), s);
            set_band(&app, room - 1.0);
            assert_eq!(all(&app, "SectionChip").len(), 0, "{at}: a band 1 px short of the room holds no section button");
            set_band(&app, room + 1e-3); // a thousandth over: the window's size round trip loses a float's last bit at 150 %
            assert_eq!(all(&app, "SectionChip").len(), 3, "{at}: a band of exactly the room holds the three");
            app.set_library_view(true);
            hover(&app, 100.0, 300.0);
            let t = all(&app, "ViewSwitch");
            assert_eq!(t.len(), 1, "{at}");
            let c = near(w, s);
            let g = ((2.0 * w + 6.0 - 2.0 * c) * s / 3.0).round() / s;
            assert!((t[0].2 - (2.0 * c + 3.0 * g)).abs() < 1e-3, "{at}: the switch is {} wide, not {}", t[0].2, 2.0 * c + 3.0 * g);
            assert!((by_id(&app, "ViewSwitch::thumb").2 - c).abs() < 1e-3, "{at}: a cell is {} wide, not {c}", by_id(&app, "ViewSwitch::thumb").2);
        }
    }
}

//! THE LIBRARY'S GLASS OVER THE MOVING ROLL (LGLASS, 25 November 2026; brief
//! `memory_archive/rounds/2026-11-15_library_build/BRIEF-LGLASS-the-librarys-glass-over-the-moving-roll.md`). The four
//! surfaces that float over the Library's roll (the bottom bar, the floating heading, the reading line and the note
//! "Putting the dates in order…") are rows of the real backdrop's glass registry (`glass_registry.rs`): the corner pills'
//! glass at each surface's own corner, hosted in `RollStage` (roll.slint). Their look without their glass (legacy blur,
//! or a frame whose glass is not drawn) is today's, value for value. The title bar's shade below the bar (C2) lies over
//! the roll's tiles and under the four. The floating heading's place, which Rust writes while the frame is being
//! prepared, reaches the glass in that same frame (`window_render::before_drawing`). Their darkness eases (the owner: "It
//! eases: it darkens quickly and clears slowly."): the host's part, `glass_backdrop::ease`.
//!
//! Rig rows (Slint's testing backend, no window, no GPU) and table rows. Each row names the edit that makes it fail.

use i_slint_core::item_tree::ItemRc;
use slint::ComponentHandle;

use crate::glass_backdrop::{Kind, Material, Surface};
use crate::glass_registry::{self, Fallback, Gate, GlassId, Hover, Pick, Radius};
use crate::glass_wire_tests::items_with_id;
use crate::test_rig::{boot, find, flush, frame, rect, R};
use crate::ui;

/// The four rows, in paint order: their id, surface, corner, the surface as drawn, its spot and its picture.
const FOUR: [(GlassId, Surface, Radius, &str, &str, &str); 4] = [
    (GlassId::LibraryHeading, Surface::LibraryHeading, Radius::Ctrl, "RollStage::floathead", "RollStage::headspot", "RollStage::glasshead"),
    (GlassId::LibraryLine, Surface::LibraryLine, Radius::Ctrl, "RollStage::dateline", "RollStage::linespot", "RollStage::glassline"),
    (GlassId::LibraryNote, Surface::LibraryNote, Radius::Small, "RollStage::datenote", "RollStage::datesspot", "RollStage::glassdates"),
    (GlassId::LibraryBar, Surface::LibraryBar, Radius::Panel, "RollStage::bottombar", "RollStage::barspot", "RollStage::glassbar"),
];

/// A window in either look, the Library shown, with the four surfaces up: the floating heading at a place Rust would
/// give it, the reading line and the note due (the note after the tooltip's wait and fade).
fn library(glass: bool) -> ui::MainWindow {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(glass);
    app.set_stage_under_on(glass);
    app.set_library_view(true);
    flush();
    frame(&app);
    float(&app, "2026-10-24 Harbour", "412 photos");
    app.set_roll_timeline(true);
    app.set_roll_date_progress_text("Reading dates: 18400 of about 240000 · a few minutes".into());
    app.set_roll_date_progress_on(true);
    app.set_roll_putting_dates_in_order(true);
    flush();
    wait(800);
    frame(&app);
    flush();
    app
}

/// The floating heading as Rust hands it over (`roll_headings::show_float`): its words at a fixed place, shown.
fn float(app: &ui::MainWindow, name: &str, detail: &str) {
    let s = app.window().scale_factor();
    app.set_roll_float(ui::RollFloat { name: name.into(), detail: detail.into(), x: (16.0 * s) as i32, y: ((app.get_under_top() + 8.0) * s).round() as i32, w: (1360.0 * s) as i32 });
    app.set_roll_float_on(true);
}

fn wait(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
    flush();
}

/// The slot `BeforeRendering` writes for a host whose glass is planned at exactly the rectangle it reported.
fn slot_for(r: &ui::GlassRect) -> ui::GlassSlot {
    ui::GlassSlot { on: true, fx: r.x, fy: r.y, fw: r.w, fh: r.h, clip_w: 64, clip_h: 64, w: r.w, h: r.h, ..Default::default() }
}

/// The planner's part this row needs, as `glass_trial::frame_backdrop` does it: every one of the four planned at the
/// rectangle its host reported (read from the registry's reports, as `glass_registry::Frame` reads them).
fn plan(app: &ui::MainWindow) {
    for (id, ..) in FOUR {
        let r = glass_registry::report(app, id).rect;
        glass_registry::set_slot(app, id, if r.w > 0.0 { slot_for(&r) } else { ui::GlassSlot::default() });
    }
}

fn one(app: &ui::MainWindow, id: &str) -> R {
    let f = find(app, id);
    assert_eq!(f.len(), 1, "{id}: mounted once");
    rect(&f[0])
}

fn opacity(app: &ui::MainWindow, id: &str) -> f32 {
    find(app, id).first().map_or(0.0, |e| e.computed_opacity())
}

/// What is drawn exactly at `r` (window px): each rectangle's fill, its border's width and colour, and each drop shadow's
/// colour, as a render reads them.
#[derive(Debug, Default, PartialEq)]
struct Look {
    fills: Vec<slint::Color>,
    borders: Vec<(f32, slint::Color)>,
    shadows: Vec<slint::Color>,
}

fn look_at(app: &ui::MainWindow, r: R) -> Look {
    use i_slint_core::items::{BasicBorderRectangle, BorderRectangle, BoxShadow, Rectangle};
    fn walk(item: &ItemRc, out: &mut Vec<ItemRc>) {
        out.push(item.clone());
        let mut c = item.first_child();
        while let Some(ch) = c {
            walk(&ch, out);
            c = ch.next_sibling();
        }
    }
    frame(app);
    let root = i_slint_core::window::WindowInner::from_pub(app.window()).window_item_rc().expect("the window's root item");
    let mut all = Vec::new();
    walk(&root, &mut all);
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    let mut out = Look::default();
    for it in all {
        let g = it.geometry();
        let p = it.map_to_window(g.origin);
        if !(near(p.x, r.0) && near(p.y, r.1) && near(g.width(), r.2) && near(g.height(), r.3)) {
            continue;
        }
        if let Some(x) = it.downcast::<BorderRectangle>() {
            let x = x.as_pin_ref();
            out.fills.push(x.background().color());
            out.borders.push((x.border_width().get(), x.border_color().color()));
        } else if let Some(x) = it.downcast::<BasicBorderRectangle>() {
            let x = x.as_pin_ref();
            out.fills.push(x.background().color());
            out.borders.push((x.border_width().get(), x.border_color().color()));
        } else if let Some(x) = it.downcast::<Rectangle>() {
            out.fills.push(x.as_pin_ref().background().color());
        } else if let Some(x) = it.downcast::<BoxShadow>() {
            out.shadows.push(x.as_pin_ref().color());
        }
    }
    out
}

/// THE FOUR ROWS: the floating heading, the reading line, the note and the bar, in that paint order, after the colour
/// space's second note and before Settings; each the corner pills' glass (a small panel: `Material::Pills` with the thin
/// rim), at its own corner (the heading and the line `Theme.radius-ctrl`, 8; the note the tooltips' `Theme.radius-sm`,
/// 6; the bar the panels' `Theme.radius`, 12), the new glass alone as its gate, held at the look under the pointer
/// (LGLASS2: `lglass2_tests`), today's solid look without its glass, mounted while the Library is (`library-mounted`).
/// The scene gives each at its corner.
///
/// FALSIFIERS (each seen red): the bar's row with `radius: Radius::Small`; `Radius::Ctrl` read as `get_radius_sm` in
/// `glass_registry::Frame::spot`.
#[test]
fn the_four_rows_are_the_corner_pills_glass_at_their_own_corners() {
    let ids: Vec<GlassId> = GlassId::ALL.to_vec();
    let at = |id: GlassId| ids.iter().position(|i| *i == id).expect("an id");
    assert_eq!(at(GlassId::NoteFs) + 1, at(GlassId::ZoomControls));
    assert_eq!(at(GlassId::ZoomControls) + 1, at(GlassId::ZoomNavigator));
    assert_eq!(
        [at(GlassId::ZoomNavigator) + 1, at(GlassId::LibraryHeading), at(GlassId::LibraryLine), at(GlassId::LibraryNote), at(GlassId::LibraryBar), at(GlassId::Settings) - 2],
        [at(GlassId::LibraryHeading), at(GlassId::LibraryHeading), at(GlassId::LibraryHeading) + 1, at(GlassId::LibraryHeading) + 2, at(GlassId::LibraryHeading) + 3, at(GlassId::LibraryBar)],
        "the paint order: after the zoom navigator, heading, line, note, bar, then the upper bar (library_narrow_bar_tests.rs) and Settings"
    );
    assert_eq!(at(GlassId::Jump) + 1, at(GlassId::RollJump), "Library jump list over Review");
    for (id, surface, radius, ..) in FOUR {
        let row = glass_registry::row(id);
        assert!(matches!(row.surface, Pick::One(s) if s == surface), "{id:?}: its surface");
        assert_eq!((surface.kind(), surface.material(), surface.thin()), (Kind::Small, Material::Pills, true), "{id:?}: the corner pills' glass, thin rim");
        assert_eq!((row.gate, row.radius, row.hover, row.fallback), (Gate::Glass, radius, Hover::Fixed(1.0), Fallback::Solid), "{id:?}: gate, corner, pointer, fallback");
        assert!(!row.dark_under_mac_bar && row.big.is_none() && row.extra.is_none(), "{id:?}: nothing beyond its shape");
    }
    let off = boot(1400.0, 900.0);
    assert!(FOUR.iter().all(|(id, ..)| !(glass_registry::row(*id).mounted)(&off)), "the Library not shown: none mounted");
    let app = library(true);
    assert!(FOUR.iter().all(|(id, ..)| (glass_registry::row(*id).mounted)(&app)), "the Library shown: all four mounted");
    let theme = app.global::<ui::Theme>();
    let scene = crate::glass_trial::d_scene(&app);
    for (id, surface, radius, drawn, ..) in FOUR {
        let s = scene.iter().find(|s| s.surf == surface).unwrap_or_else(|| panic!("{id:?}: in the scene ({scene:?})"));
        let want = match radius {
            Radius::Ctrl => theme.get_radius_ctrl(),
            Radius::Small => theme.get_radius_sm(),
            _ => theme.get_radius(),
        };
        assert_eq!(s.radius, want, "{id:?}: its corner");
        let d = one(&app, drawn);
        assert_eq!(s.rect, [d.0, d.1, d.2, d.3], "{id:?}: planned where it is drawn");
    }
    assert_eq!((theme.get_radius_ctrl(), theme.get_radius_sm(), theme.get_radius()), (8.0, 6.0, 12.0), "the three corners' values");
}

/// EACH SURFACE REPORTS FROM A SPOT INSIDE IT AND DRAWS ITS GLASS FROM A PICTURE BESIDE IT: in `RollStage`, the spot a
/// child at the surface's own rectangle; the picture mounted only with the new glass, never inside the surface (so
/// outside its fading layer), painted just before it (the heading's in the headings' layer, the bar's in the bar's area;
/// the line's and the note's before the bar's area, so neither reads another's glass); with legacy blur no picture.
///
/// FALSIFIERS (each seen red): `if true : glassbar := GlassPicture` (a picture in legacy blur); the note's picture moved
/// after `datenote` in roll.slint.
#[test]
fn each_surface_reports_from_a_spot_inside_it_and_draws_from_a_picture_just_before_it() {
    for glass in [false, true] {
        let app = library(glass);
        let mut order = Vec::new();
        for (id, _, _, drawn, spot, pic) in FOUR {
            let d = one(&app, drawn);
            assert_eq!(one(&app, spot), d, "glass {glass}, {id:?}: its spot fills it");
            let r = glass_registry::report(&app, id).rect;
            assert_eq!((r.x, r.y, r.w, r.h), d, "glass {glass}, {id:?}: it reports where it is drawn");
            let pics = items_with_id(&app, pic);
            if !glass {
                assert!(pics.is_empty(), "legacy blur, {id:?}: no picture");
                continue;
            }
            assert_eq!(pics.len(), 1, "{id:?}: one picture");
            let surface = items_with_id(&app, drawn);
            assert_eq!(surface.len(), 1, "{id:?}: one surface");
            let mut up = pics[0].parent_item(i_slint_core::item_tree::ParentItemTraversalMode::FindAllParents);
            while let Some(p) = up {
                assert!(p != surface[0], "{id:?}: its picture is not inside the surface");
                up = p.parent_item(i_slint_core::item_tree::ParentItemTraversalMode::FindAllParents);
            }
            order.push((pics[0].clone(), surface[0].clone()));
        }
        if glass {
            let mut all = Vec::new();
            fn walk(item: &ItemRc, out: &mut Vec<ItemRc>) {
                out.push(item.clone());
                let mut c = item.first_child();
                while let Some(ch) = c {
                    walk(&ch, out);
                    c = ch.next_sibling();
                }
            }
            walk(&i_slint_core::window::WindowInner::from_pub(app.window()).window_item_rc().expect("the root"), &mut all);
            let at = |i: &ItemRc| all.iter().position(|a| a == i).expect("in the tree");
            let pics: Vec<usize> = order.iter().map(|(p, _)| at(p)).collect();
            assert!(pics.windows(2).all(|w| w[0] < w[1]), "the pictures in the table's order: {pics:?}");
            for (k, (p, s)) in order.iter().enumerate() {
                assert!(at(p) < at(s), "{:?}: its picture paints before it", FOUR[k].0);
            }
            // The line's and the note's pictures before the bar's surface and its picture: neither reads the bar's glass.
            assert!(pics[1] < pics[3] && pics[2] < pics[3], "the line's and the note's pictures before the bar's");
        }
    }
}

/// WITHOUT ITS GLASS EACH SURFACE IS TODAY'S, VALUE FOR VALUE; WITH IT, NO FILL, NO SHADOW AND NO HAIRLINE: with legacy
/// blur, and in the new glass while its slot is not planned for it, the heading, the line and the bar are the solid
/// panel (`Theme.base`, the `Theme.shadow-control` shadow) with the 1 px `Theme.border-strong` hairline, the note the
/// tooltip's `Theme.badge-bg` with no line; with its slot (`fits`) each has no fill, no shadow and no line of its own
/// (the glass draws its own), and its picture shows at the surface's own opacity.
///
/// FALSIFIERS (each seen red): `border-width: 1px;` left on `FloatHeading` (a line on the glass); the bar's `glass:
/// root.glass;` without its spot's `fits` (no solid look in a frame without its glass).
#[test]
fn without_its_glass_each_surface_is_todays_and_with_it_has_no_fill_shadow_or_line() {
    for glass in [false, true] {
        let app = library(glass);
        let t = app.global::<ui::Theme>();
        let solid = |id: GlassId| -> Look {
            match id {
                GlassId::LibraryNote => Look { fills: vec![t.get_badge_bg()], borders: vec![(0.0, t.get_no_line())], shadows: vec![] },
                _ => Look { fills: vec![t.get_base()], borders: vec![(1.0, t.get_border_strong())], shadows: vec![t.get_shadow_control()] },
            }
        };
        for (id, _, _, drawn, _, pic) in FOUR {
            let d = one(&app, drawn);
            let mut seen = look_at(&app, d);
            seen.shadows.retain(|c| c.alpha() > 0);
            let mut want = solid(id);
            if id == GlassId::LibraryNote {
                // The note is a plain rectangle: no border is written, so its line is Slint's own default.
                want.borders = seen.borders.clone();
                assert!(seen.borders.iter().all(|b| b.0 == 0.0), "{id:?}: no line ({seen:?})");
            }
            assert_eq!(seen, want, "glass {glass}, no slot, {id:?}: today's look");
            assert_eq!(opacity(&app, pic), 0.0, "glass {glass}, no slot, {id:?}: no glass drawn");
        }
        if !glass {
            continue;
        }
        plan(&app);
        for (id, _, _, drawn, _, pic) in FOUR {
            let d = one(&app, drawn);
            let seen = look_at(&app, d);
            assert!(seen.fills.iter().all(|c| c.alpha() == 0), "{id:?} on its glass: no fill ({seen:?})");
            assert!(seen.shadows.iter().all(|c| c.alpha() == 0), "{id:?} on its glass: no shadow ({seen:?})");
            assert!(seen.borders.iter().all(|b| b.0 == 0.0), "{id:?} on its glass: no line ({seen:?})");
            assert_eq!(opacity(&app, pic), opacity(&app, drawn), "{id:?} on its glass: its picture at its own opacity");
            assert!(opacity(&app, pic) > 0.99, "{id:?}: shown");
        }
    }
}

/// THE TITLE BAR'S SHADE BELOW THE BAR OVER THE ROLL: the C2 overlay (`edge-c2-canvas`, slot `edge-c2`) is mounted in
/// the headings' layer after the cards' label rows and before the floating heading's picture, so it lies over the tiles,
/// the hovered tile, the slice headings and the card labels and under the five surfaces and the scroll bar; it takes the
/// slot's whole width at the slot's place (in the Library the roll is the window's width: no cut at `c2-sx`) and the
/// chrome's fade as its opacity; it is there only while the stage is under the bars and the slot is on (never with
/// legacy blur, never in the full view).
///
/// FALSIFIER (seen red): the overlay mounted after `floathead` (over the heading: "under RollStage::glasshead").
#[test]
fn the_shade_below_the_bar_lies_over_the_tiles_and_under_the_five_surfaces() {
    let shade = "RollStage::c2shade";
    let slot = |app: &ui::MainWindow| ui::GlassSlot { on: true, x: 0.0, y: app.get_content_top(), w: 1400.0, h: 59.0, clip_x: 0, clip_y: 0, clip_w: 1400, clip_h: 59, ..Default::default() };
    let legacy = library(false);
    legacy.set_edge_c2(slot(&legacy));
    flush();
    assert!(items_with_id(&legacy, shade).is_empty(), "legacy blur: no shade");
    let app = library(true);
    app.set_edge_c2(ui::GlassSlot { on: false, ..slot(&app) });
    flush();
    assert!(items_with_id(&app, shade).is_empty(), "the slot off: no shade");
    app.set_edge_c2(slot(&app));
    app.set_roll_scrolled(true); // at rest the shade is not shown (LB7 C: the row below)
    flush();
    let found = items_with_id(&app, shade);
    assert_eq!(found.len(), 1, "the slot on: one shade");
    assert_eq!(one(&app, shade), (0.0, app.get_content_top(), 1400.0, 59.0), "the slot's whole width at its place");
    assert_eq!(opacity(&app, shade), 1.0, "the chrome shown: whole");
    // Its place among the roll's layers, in paint order.
    let mut all = Vec::new();
    fn walk(item: &ItemRc, out: &mut Vec<ItemRc>) {
        out.push(item.clone());
        let mut c = item.first_child();
        while let Some(ch) = c {
            walk(&ch, out);
            c = ch.next_sibling();
        }
    }
    walk(&i_slint_core::window::WindowInner::from_pub(app.window()).window_item_rc().expect("the root"), &mut all);
    let at = |id: &str| -> usize {
        let f = items_with_id(&app, id);
        assert!(!f.is_empty(), "{id}: mounted");
        all.iter().position(|a| *a == f[0]).expect("in the tree")
    };
    let s = at(shade);
    assert!(at("RollStage::headlayer") < s && at("RollStage::rollimage") < s && at("RollStage::hoverlayer") < s, "over the tiles and the hovered tile");
    for under in ["RollStage::glasshead", "RollStage::floathead", "RollStage::glassline", "RollStage::glassdates", "RollStage::glassbar", "RollStage::bottombar"] {
        assert!(s < at(under), "under {under}");
    }
    // The full view: the chrome hidden, the stage no longer under the bars.
    app.set_immersive(true);
    flush();
    wait(1000);
    assert!(items_with_id(&app, shade).is_empty() || opacity(&app, shade) == 0.0, "the full view: no shade");
}

/// THE FLOATING HEADING'S GLASS FITS IN THE FRAME ITS SLICE CHANGES. Rust writes the heading's words and place while the
/// frame is being prepared (`RollView::render`, from `BeforeRendering`), after Slint has run the frame's change handlers,
/// so its spot has not reported the new rectangle when the glass is planned unless the frame's work runs in the order
/// `window_render::before_drawing` gives it: the roll first, then the change handlers its writes queued (the spot's
/// report), then the planner. Here the roll's step writes another slice's words (a wider box, as `show_float` writes
/// them when the slice changes) and the planner plans what the hosts reported: in that frame the heading has its glass.
///
/// FALSIFIER (seen red): `before_drawing` calling `plan()` before `roll()` (the order before this job: "planned for
/// this frame's box, not the last frame's").
#[test]
fn the_floating_headings_glass_fits_in_the_frame_its_slice_changes() {
    let app = library(true);
    plan(&app);
    let pic = "RollStage::glasshead";
    assert_eq!(opacity(&app, pic), 1.0, "premise: the heading on its glass");
    let before = one(&app, "RollStage::floathead");
    crate::window_render::before_drawing(
        &app,
        || {},
        || float(&app, "2026-10-25 A much longer name of the next slice", "1288 photos"),
        || plan(&app),
    );
    let now = one(&app, "RollStage::floathead");
    assert!(now.2 > before.2 + 10.0, "premise: the next slice's box is wider ({before:?} to {now:?})");
    let slot = glass_registry::slot(&app, GlassId::LibraryHeading);
    assert_eq!((slot.fx, slot.fy, slot.fw, slot.fh), now, "planned for this frame's box, not the last frame's");
    assert_eq!(opacity(&app, pic), 1.0, "in the frame the slice changes: on its glass");
    let seen = look_at(&app, now);
    assert!(seen.fills.iter().all(|c| c.alpha() == 0), "and no solid fill in that frame ({seen:?})");
}

/// THE EASE'S STEPS: only the Library's five surfaces ease, each in its own slot (its host's number in the registry); a
/// frame's steps are `1 - exp(-dt / tau)` for the time since the surface was last drawn, at most 50 ms, so the curve is
/// the same at any frame rate: the darkening reaches within 5 % of its target in 0.2 s, the clearing in 0.6 s.
///
/// FALSIFIER (seen red): `dt.min(STEP_MAX)` dropped from `ease::steps` (a frame after an idle jumps: "after an idle,
/// one 50 ms step").
#[test]
fn the_ease_steps_follow_the_time_since_the_last_draw_up_to_50_ms() {
    use crate::glass_backdrop::ease::{self, steps, STEP_MAX, TAU_CLEAR, TAU_DARK};
    use std::time::Duration;
    let surfaces = [Surface::LibraryHeading, Surface::LibraryLine, Surface::LibraryNote, Surface::LibraryBar];
    for (s, (id, ..)) in surfaces.iter().zip(FOUR) {
        assert!(s.eases(), "{s:?} eases");
        assert_eq!(ease::slot_of(*s), Some(id.index() as u16), "{s:?}: its host's number is its slot");
    }
    for s in [Surface::Tip, Surface::RightPill, Surface::Settings, Surface::PhotoMenu, Surface::CompareBar] {
        assert!(!s.eases() && ease::slot_of(s).is_none(), "{s:?} takes its darkness at once, as before");
    }
    assert_eq!(STEP_MAX, Duration::from_millis(50));
    let k = |dt: f32, tau: Duration| 1.0 - (-dt / tau.as_secs_f32()).exp();
    for ms in [1u64, 8, 16, 33, 50] {
        let (d, c) = steps(Duration::from_millis(ms));
        let dt = ms as f32 / 1000.0;
        assert!((d - k(dt, TAU_DARK)).abs() < 1e-6 && (c - k(dt, TAU_CLEAR)).abs() < 1e-6, "{ms} ms: {d}, {c}");
        assert!(d > c, "{ms} ms: it darkens faster than it clears");
    }
    assert_eq!(steps(Duration::from_secs(3)), steps(STEP_MAX), "after an idle, one 50 ms step");
    // Within 5 % of the target: 0.2 s of darkening, 0.6 s of clearing (in 50 ms steps).
    let left = |k: f32, n: i32| (1.0 - k).powi(n);
    let (d, c) = steps(STEP_MAX);
    assert!(left(d, 4) <= 0.05 && left(d, 3) > 0.05, "darkening: within 5 % in 0.2 s ({})", left(d, 4));
    assert!(left(c, 12) <= 0.05 && left(c, 11) > 0.05, "clearing: within 5 % in 0.6 s ({})", left(c, 12));
}

/// A SURFACE TAKES ITS TARGET AT ONCE ON ITS FIRST FRAME, AFTER A FRAME IT WAS NOT DRAWN IN AND AFTER THE SCALE CHANGED:
/// otherwise it eases by the steps of the time since its last draw. Its slot is its own.
///
/// FALSIFIER (seen red): `d.frame + 1 != self.frame` read as `false` in `Ease::request` (a surface that comes back
/// eases from where it was long ago: "back after a frame without it: at once").
#[test]
fn a_surface_snaps_on_its_first_frame_after_a_gap_or_a_change_of_scale() {
    use crate::glass_backdrop::ease::{steps, Ease};
    use std::time::{Duration, Instant};
    let mut e = Ease::default();
    let t0 = Instant::now();
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    e.begin();
    let first = e.request(Surface::LibraryBar, at(0), 1.5).expect("the bar eases");
    assert!(first.snap && first.slot == GlassId::LibraryBar.index() as u16, "its first frame: at once ({first:?})");
    assert!(e.request(Surface::Settings, at(0), 1.5).is_none(), "Settings: no request");
    e.drawn(first.slot, at(0), 1.5);
    e.begin();
    let next = e.request(Surface::LibraryBar, at(16), 1.5).expect("eases");
    assert!(!next.snap && (next.k_dark, next.k_clear) == steps(Duration::from_millis(16)), "the next frame: 16 ms of steps ({next:?})");
    e.drawn(next.slot, at(16), 1.5);
    e.begin(); // a frame it is not drawn in (hidden, faded out, or fallen back)
    e.begin();
    let back = e.request(Surface::LibraryBar, at(900), 1.5).expect("eases");
    assert!(back.snap, "back after a frame without it: at once ({back:?})");
    e.drawn(back.slot, at(900), 1.5);
    e.begin();
    let scaled = e.request(Surface::LibraryBar, at(916), 2.0).expect("eases");
    assert!(scaled.snap, "the window's scale changed: at once ({scaled:?})");
    let other = e.request(Surface::LibraryHeading, at(916), 2.0).expect("eases");
    assert!(other.snap && other.slot != scaled.slot, "another surface: its own slot, its own first frame");
}

/// THE HOST READS THE ENGINE'S DARKNESS BACK AND STOPS ASKING FOR FRAMES ONCE IT IS SETTLED (on a real device; skipped
/// with a line when there is none): the bar's glass (the corner pills' adaptive glass, the app's own materials) drawn
/// frame after frame, 16 ms apart, as the hook draws it: over a near-white picture it takes its darkness at once (first
/// frame: nothing moving); over a dark picture it clears, the read residual above the snap and the host asking for
/// frames until it lands; back over the near-white picture it darkens again, in fewer than half the frames it took to
/// clear; once landed nothing asks and no read is left in flight.
///
/// FALSIFIER (seen red): `read_after` copying nothing (`return` at its start: the host never sees the darkness move,
/// "both eased over several frames (1, 1)").
#[test]
fn the_host_reads_the_darkness_back_and_stops_asking_once_it_settled() {
    use crate::glass_backdrop::ease::Ease;
    use std::time::{Duration, Instant};
    let Some(mut bench) = EaseBench::new() else { return };
    let mut e = Ease::default();
    let t0 = Instant::now();
    let mut n = 0u64;
    // One frame as the hook draws the bar: its request, its draw, its residual read back; then the tick's collect.
    let mut frame_once = |bench: &mut EaseBench, e: &mut Ease| -> (bool, bool) {
        let now = t0 + Duration::from_millis(16 * n);
        n += 1;
        bench.draw(e, now);
        bench.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        (e.collect(&bench.device, true), e.easing())
    };
    bench.fill(244);
    assert_eq!(frame_once(&mut bench, &mut e), (false, false), "its first frame over the near-white picture: at once, nothing moving");
    assert_eq!(frame_once(&mut bench, &mut e), (false, false), "the same picture: nothing moving");
    bench.fill(20);
    let mut clear = 0;
    loop {
        let (asked, easing) = frame_once(&mut bench, &mut e);
        clear += 1;
        assert_eq!(asked, easing, "a read taken asks for a frame exactly while the darkness moves");
        if !easing {
            break;
        }
        assert!(clear < 200, "the clearing lands");
    }
    bench.fill(244);
    let mut dark = 0;
    loop {
        let (_, easing) = frame_once(&mut bench, &mut e);
        dark += 1;
        if !easing {
            break;
        }
        assert!(dark < 200, "the darkening lands");
    }
    println!("LGLASS ease: cleared in {clear} frames of 16 ms, darkened in {dark}");
    assert!(clear > 10 && dark > 3, "both eased over several frames ({clear}, {dark})");
    assert!(dark * 2 < clear, "it darkens quickly and clears slowly ({dark} frames against {clear})");
    assert_eq!(frame_once(&mut bench, &mut e), (false, false), "settled: nothing asks");
    assert_eq!(e.reads_in_flight(), 0, "settled: no read left in flight");
}


/// The bar's glass on a real device, drawn as the hook draws it (the corner pills' adaptive glass, the app's own
/// materials) over a flat grey picture: the bench of the ease's rows. `None` (with a line) when there is no GPU.
struct EaseBench {
    device: wgpu::Device,
    queue: wgpu::Queue,
    gr: falcon_gpu::glass::GlassRenderer,
    frame: wgpu::Texture,
    shape: falcon_gpu::glass::GlassShape,
    p: falcon_gpu::glass::GlassParams,
    size: (u32, u32),
}
use slint::wgpu_29::wgpu;
impl EaseBench {
    const SCALE: f32 = 1.0;
    fn new() -> Option<Self> {
        use crate::glass_trial::{self, TrialValues};
        use falcon_gpu::glass::{self, GlassKit, GlassRenderer, GlassShape};
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
            eprintln!("no GPU adapter: skipped");
            return None;
        };
        let limits = falcon_gpu::app_device_limits(&adapter.limits());
        let Ok((device, queue)) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: limits, ..Default::default() })) else {
            eprintln!("no GPU device: skipped");
            return None;
        };
        let m = glass_trial::materials_for(&TrialValues::default(), Self::SCALE, glass::GLASS_TINT);
        let mut p = m.of(Surface::LibraryBar.material());
        p.rims[0] = m.pill_rim;
        assert!(p.adaptive(), "premise: the trial's start rows give the adaptive darkened glass");
        let (fw, fh) = (480u32, 200u32);
        let shape = GlassShape { x: 60.0, y: 60.0, w: 300.0, h: 46.0, radius: 12.0 };
        let kit = GlassKit::new(&device);
        let mut gr = GlassRenderer::with_kit(kit, 1024, 512).expect("renderer");
        gr.set_atlas_size(1024, 512);
        let format = wgpu::TextureFormat::Rgba8Unorm;
        gr.prepare(&p);
        gr.prepare_backdrop(format);
        gr.prepare_backdrop_binds(&p);
        let frame = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lglass-ease-frame"),
            size: wgpu::Extent3d { width: fw, height: fh, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        Some(Self { device, queue, gr, frame, shape, p, size: (fw, fh) })
    }
    /// What lies under the glass: the whole picture at grey `v`.
    fn fill(&self, v: u8) {
        let (fw, fh) = self.size;
        let px: Vec<u8> = (0..fw * fh).flat_map(|_| [v, v, v, 255]).collect();
        self.queue.write_texture(self.frame.as_image_copy(), &px, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(fw * 4), rows_per_image: None }, wgpu::Extent3d { width: fw, height: fh, depth_or_array_layers: 1 });
    }
    /// One frame of the bar as the hook draws it at `now`: its request, its draw, its residual read back, submitted.
    fn draw(&mut self, e: &mut crate::glass_backdrop::ease::Ease, now: std::time::Instant) {
        e.begin();
        self.p.ease[0] = e.request(Surface::LibraryBar, now, Self::SCALE);
        let slot = self.p.ease[0].expect("the bar eases").slot;
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.gr.encode_backdrop(&self.queue, &mut enc, &self.frame, &self.shape, [0, 0], &self.p, None).expect("the bar's glass");
        e.drawn(slot, now, Self::SCALE);
        e.read_after(&self.device, &mut enc, self.gr.ease_resid_texture());
        self.queue.submit([enc.finish()]);
        e.end();
    }
}

// IDLEDRAW (27 November 2026): the ease asks for the frames while a read that may show a new movement is on its way.
#[path = "library_glass_ease_wait_tests.rs"]
mod ease_wait;

// LGLASS2 (26 November 2026): the four held at the look under the pointer; the menus' glass trial.
#[path = "lglass2_tests.rs"]
mod lglass2_tests;
// LGLASS3 (26 November 2026): the menus' frosted glass (5 px, 5 : 1), the switch's third step and its default.
#[path = "lglass3_tests.rs"]
mod lglass3_tests;

/// THE SOFT TOP EDGE ONLY WHILE SCROLLED (LB7 C, 30 November 2026; brief `BRIEF-BAR-the-librarys-bottom-bar-in-narrow-
/// windows-and-the-soft-top-edge.md`; the owner, 14 November 2026: "the blur is needed only if it ends on another element
/// on screen", accepted with "default for the rest" on 15 November). In the Library with the roll at its very top (the
/// window's `roll-scrolled` false) the title bar's band of the soft edge (`edgeband`) and the shade below the bar
/// (`c2shade`) are not shown; once the roll is scrolled they show at the chrome's fade, and not again at the top. They
/// fade over `Theme.anim-med` (200 ms, ease-out: the Library bar's own fade in the full view), at once with "Interface
/// motion" off. In the photo view the band is whole whatever the flag says (entering the Library: the next row). With
/// legacy blur there is no band and no shade (the old look draws neither).
///
/// FALSIFIERS (main_window.slint): `opacity: root.chrome-eff;` on `edgeband` (the band at rest); `c2-fade:
/// root.chrome-eff;` (the shade at rest); `!root.library-mounted ? 1.0 :` dropped from `roll-edge` (the photo view's band
/// gone); `easing: linear` on `roll-edge-k`.
#[test]
fn the_soft_top_edge_shows_only_while_the_roll_is_scrolled() {
    use crate::roll_view::{edge_from_place, edge_parked};
    let (band, shade) = EDGE;
    let both = |app: &ui::MainWindow| (opacity(app, band), opacity(app, shade));
    let legacy = library(false);
    edge_slots(&legacy);
    assert!(items_with_id(&legacy, band).is_empty() && items_with_id(&legacy, shade).is_empty(), "legacy blur: no band, no shade");
    let app = library(true);
    edge_slots(&app);
    assert_eq!(items_with_id(&app, band).len(), 1, "the band is mounted");
    edge_from_place(&app, false);
    flush();
    assert_eq!(both(&app), (0.0, 0.0), "at rest: neither shows");
    edge_from_place(&app, true);
    flush();
    assert_eq!(both(&app), (1.0, 1.0), "scrolled, motion off: both, at once");
    edge_from_place(&app, false);
    flush();
    assert_eq!(both(&app), (0.0, 0.0), "back at the top: neither");
    app.set_library_view(false);
    flush();
    edge_parked(&app);
    assert_eq!(opacity(&app, band), 1.0, "the photo view: the band whole, whatever the flag");
    // With motion: the fade.
    app.set_motion_ui(true);
    app.set_library_view(true);
    flush();
    frame(&app);
    edge_from_place(&app, false);
    frame(&app);
    assert_eq!(both(&app), (0.0, 0.0), "back in the Library at rest: none, at once");
    edge_from_place(&app, true);
    let _ = both(&app); // starts the fade now
    wait(100);
    let (b, s) = both(&app);
    assert!(b > 0.6 && b < 1.0 && (b - s).abs() < 1e-4, "half way through the 200 ms: past half (ease-out), the two together ({b}, {s})");
    wait(150);
    assert_eq!(both(&app), (1.0, 1.0), "after 200 ms: whole");
}

/// The title bar's band of the soft edge and the shade below the bar, as the rows above find them.
const EDGE: (&str, &str) = ("MainWindow::edgeband", "RollStage::c2shade");

/// Both soft edge slots on, as the soft edge's wire plans them under the title bar.
fn edge_slots(app: &ui::MainWindow) {
    let s = ui::GlassSlot { on: true, x: 0.0, y: app.get_content_top(), w: 1400.0, h: 59.0, clip_x: 0, clip_y: 0, clip_w: 1400, clip_h: 59, ..Default::default() };
    app.set_edge_top(s.clone());
    app.set_edge_c2(s);
    flush();
}

/// ENTERING THE LIBRARY NEVER FADES THE SOFT TOP EDGE (the review of 30 November 2026). The roll is placed at the photo
/// the photo view shows only in the Library's first frame, while the flag may still be the last visit's. Entered at a
/// photo far down with the flag left false (the Library last seen at its top): the edge is whole in the draw before that
/// frame and in every draw after it, never less. Entered at the top with the flag left true: none, at once, in that
/// frame. The roll's own move to its top after that still fades. With motion on, as the person has it.
///
/// FALSIFIERS (main_window.slint): `duration: Theme.anim-med;` on `roll-edge-k` (no snap: the edge dips and fades back
/// in); `root.roll-edge-snap ||` dropped from `roll-edge` (the draw before the first frame shows the last visit's none).
#[test]
fn entering_the_library_never_fades_the_soft_top_edge() {
    use crate::roll_view::{edge_from_place, edge_parked};
    let (band, shade) = EDGE;
    let both = |app: &ui::MainWindow| (opacity(app, band), opacity(app, shade));
    let app = library(true);
    edge_slots(&app);
    app.set_motion_ui(true);
    let away = |app: &ui::MainWindow| {
        app.set_library_view(false);
        flush();
        edge_parked(app);
        frame(app);
        assert_eq!(opacity(app, band), 1.0, "the photo view: the band whole");
    };
    // The Library at its top: no edge.
    edge_from_place(&app, false);
    frame(&app);
    wait(250);
    assert_eq!(both(&app), (0.0, 0.0), "the Library at its top");
    // The photo view, then back at a photo far down.
    away(&app);
    app.set_library_view(true);
    flush();
    frame(&app);
    assert_eq!(both(&app), (1.0, 1.0), "before the roll's first frame: the photo view's whole edge");
    edge_from_place(&app, true);
    for step in 0..15 {
        frame(&app);
        assert_eq!(both(&app), (1.0, 1.0), "entered far down, {} ms on: whole, never less", step * 20);
        wait(20);
    }
    // The roll's own move to its top still fades.
    edge_from_place(&app, false);
    let _ = both(&app); // starts the fade now
    wait(100);
    let (b, _) = both(&app);
    assert!(b > 0.0 && b < 0.5, "scrolled to the top: fading out ({b})");
    wait(150);
    assert_eq!(both(&app), (0.0, 0.0), "at the top: none");
    // Scrolled again, the photo view, then back at the top photo (the flag left true).
    edge_from_place(&app, true);
    let _ = both(&app);
    wait(250);
    assert_eq!(both(&app), (1.0, 1.0), "scrolled: whole");
    away(&app);
    app.set_library_view(true);
    flush();
    frame(&app);
    edge_from_place(&app, false);
    frame(&app);
    assert_eq!(both(&app), (0.0, 0.0), "entered at the top: none, at once");
}

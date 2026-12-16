//! B4 (19 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-B4-soft-edge-at-fit-and-panel-gap.md`,
//! part 1): THE FLOATING SURFACES AT THE STAGE'S BOTTOM CORNERS STAND AS FAR ABOVE THE FILMSTRIP'S THUMBNAILS AS FROM THE
//! SIDE, with the new glass's soft edge on and the strip shown; with the strip off, in legacy blur and with the soft edge
//! off they stand where they stood (18 px above the stage's bottom). The owner: "the floating panels like exif and
//! raw/jpg need to move down a little so it has same distance to the left/right edge and the filmstrip below it (no
//! change for cases when filmstrip is off)". Headless (Slint's testing backend, no window, no GPU); the pictures are
//! `platform-tests/stage_look_b4edge.rs`'s. Each test names the edit that makes it fail. Every row measures the
//! window's own elements only, so the rows run unchanged on the commit before the change (the red run).

use std::rc::Rc;

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use crate::test_rig::{boot, rect};
use crate::ui;

/// What Slint does at the start of a frame: every `if` and `for` made, the `changed` handlers run.
fn frame(app: &ui::MainWindow) {
    i_slint_core::window::WindowInner::from_pub(app.window()).ensure_tree_instantiated();
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    i_slint_core::window::WindowInner::from_pub(app.window()).ensure_tree_instantiated();
}

fn one(app: &ui::MainWindow, id: &str) -> (f32, f32, f32, f32) {
    let mut it = E::find_by_element_id(app, id);
    let h = it.next().unwrap_or_else(|| panic!("{id} is not mounted"));
    assert!(it.next().is_none(), "{id} must be unique");
    rect(&h)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// A folder of photos to the window: a photo, a filmstrip of three tiles.
fn folder(app: &ui::MainWindow) {
    app.set_empty_state(false);
    app.set_count_all(3);
    app.set_cur_idx(1);
    app.set_photo_ready(true);
    let items: Vec<ui::FilmItem> =
        (0..3).map(|i| ui::FilmItem { number: (i + 1).to_string().into(), badge: "JPG".into(), current: i == 1, valid: true, idx: i, ..Default::default() }).collect();
    app.set_film(Rc::new(slint::VecModel::from(items)).into());
    app.set_film_offset_px(200.0);
    app.set_cur_has_finished(true);
    app.set_cur_finished_format("JPG".into());
    app.set_cur_has_raw(true);
}

/// The look the window is in: the new glass with its soft edge on, the new glass with the edge off (its fallback, the
/// Mac, fullscreen), or legacy blur.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    SoftEdge,
    GlassNoEdge,
    Legacy,
}

fn set_look(app: &ui::MainWindow, look: Look, film: bool) {
    app.set_glass_on(look != Look::Legacy);
    app.set_stage_under_on(look == Look::SoftEdge);
    app.set_film_visible(film);
    frame(app);
}

/// The top of an ordinary thumbnail's picture (window logical px), when the strip is drawn: the first tile's box less the
/// slot of its identity frame (`Theme.border-identity-w`; clear on every tile but the current one), inside which the
/// picture is clipped.
fn thumb_top(app: &ui::MainWindow) -> Option<f32> {
    let slot = app.global::<ui::Theme>().get_border_identity_w();
    E::find_by_element_type_name(app, "FilmThumb").map(|e| rect(&e).1 + slot).next()
}

/// Every member of the kind (a floating surface at the stage's bottom corner, and what takes its place from one), in
/// the layout that mounts it: its element, the side it stands on, and how to mount it.
const MEMBERS: [(&str, &str, bool); 6] = [
    // (element, side, the Pills layout)
    ("MainWindow::rawpanel", "left", false),
    ("MainWindow::magstub", "left", false),
    ("MainWindow::exifpanel", "right", false),
    ("MainWindow::infostub", "right", false),
    ("MainWindow::glpill", "left", true),
    ("MainWindow::grpill", "right", true),
];

fn mount(app: &ui::MainWindow, id: &str, pills: bool) {
    app.set_glass_pills(pills);
    app.set_raw_open(false);
    app.set_info_open(false);
    match id {
        "MainWindow::rawpanel" | "MainWindow::glpill" => {
            app.set_raw_open(true);
            app.set_raw_min(false);
        }
        "MainWindow::magstub" => {
            app.set_raw_open(true);
            app.set_raw_min(true);
        }
        "MainWindow::exifpanel" => {
            app.set_info_open(true);
            app.set_info_min(false);
            app.set_info_view(1);
        }
        "MainWindow::infostub" => {
            app.set_info_open(true);
            app.set_info_min(true);
        }
        "MainWindow::grpill" => {
            app.set_info_open(true);
            app.set_info_min(false);
            app.set_info_view(0);
        }
        _ => unreachable!(),
    }
    frame(app);
}

/// EVERY CORNER SURFACE, IN EVERY LOOK: with the soft edge on and the filmstrip shown, 5 px above the stage's bottom, so
/// its distance down to the top of an ordinary thumbnail's picture (the tile's box 11 px into the strip, the picture 2 px
/// inside it) is its distance to the side (18 px; 16 px to the current tile's frame); with the strip hidden, with
/// the soft edge off and in legacy blur, 18 px above the stage's bottom, as before (the pills exist only with the new
/// glass, so their third state is the new glass with the edge off).
///
/// FALSIFIER: put `18px` back in any member's `y` (or the left pill's `Theme.on-px` term), take `film-tile-top` or the frame
/// slot out of `float-drop`, or move the thumbnails off `film-tile-top`, and the first state fails; drop `float-lowered`'s
/// `film-band` term and the strip-off state fails; drop its `stage-under` term and the edge-off and legacy states fail.
#[test]
fn every_corner_surface_stands_as_far_above_the_thumbnails_as_from_the_side() {
    let app = boot(1440.0, 900.0);
    folder(&app);
    for (id, side, pills) in MEMBERS {
        let looks: &[Look] = if pills { &[Look::SoftEdge, Look::GlassNoEdge] } else { &[Look::SoftEdge, Look::GlassNoEdge, Look::Legacy] };
        for &look in looks {
            for film in [true, false] {
                set_look(&app, look, film);
                mount(&app, id, pills);
                let stage = one(&app, "MainWindow::stage");
                let m = one(&app, id);
                let below = stage.1 + stage.3 - (m.1 + m.3);
                let beside = if side == "left" { m.0 - stage.0 } else { stage.0 + stage.2 - (m.0 + m.2) };
                let key = format!("{id} {look:?} film {film}");
                assert!(near(beside, 18.0), "{key}: {beside} px from the side, want 18");
                if look == Look::SoftEdge && film {
                    assert!(near(below, 5.0), "{key}: {below} px above the stage's bottom, want 5 (18 less the thumbnails' 11 and their 2 px frame slot)");
                    let t = thumb_top(&app).expect("the strip's thumbnails");
                    assert!(near(t - (m.1 + m.3), beside), "{key}: {} px down to the thumbnails, {beside} to the side", t - (m.1 + m.3));
                } else {
                    assert!(near(below, 18.0), "{key}: {below} px above the stage's bottom, want 18 as before");
                }
            }
        }
    }
}

/// WHAT TAKES ITS PLACE FROM A CORNER SURFACE MOVES WITH IT: the colour-space note stays 6 px above the RAW panel and
/// above the left pill, and the right pill's selection glow stays on the pill's middle, in every look.
///
/// FALSIFIER: put the note's `24px` back (or `18px` in the glow's `y`), and the lowered state fails.
#[test]
fn the_note_and_the_glow_move_with_their_surfaces() {
    let app = boot(1440.0, 900.0);
    folder(&app);
    for look in [Look::SoftEdge, Look::GlassNoEdge, Look::Legacy] {
        for film in [true, false] {
            set_look(&app, look, film);
            for (id, pills) in [("MainWindow::rawpanel", false), ("MainWindow::glpill", true)] {
                if pills && look == Look::Legacy {
                    continue;
                }
                mount(&app, id, pills);
                app.set_cs_hover(true);
                frame(&app);
                let m = one(&app, id);
                let note = one(&app, "MainWindow::csnote");
                assert!(near(m.1 - (note.1 + note.3), 6.0), "{look:?} film {film}: the note {} px above {id}, want 6", m.1 - (note.1 + note.3));
                app.set_cs_hover(false);
            }
            if look != Look::Legacy {
                mount(&app, "MainWindow::grpill", true);
                let stage = one(&app, "MainWindow::stage");
                let p = one(&app, "MainWindow::grpill");
                let g = app.get_glass_light_rpill();
                let mid = stage.1 + g.y + g.h / 2.0;
                assert!(near(mid, p.1 + p.3 / 2.0), "{look:?} film {film}: the glow's middle {mid}, the pill's {}", p.1 + p.3 / 2.0);
            }
        }
    }
}

/// THE STAGE'S CLIP REACHES THE LOWERED SURFACES' SHADOW: while they stand lowered, `stageclip` reaches 17 px below the
/// stage (the glass shadow's reach, 3 sigma of its 12 px blur plus its 4 px drop, less their 5 px), so no shadow is cut
/// where the stage ends; otherwise it is the stage's own rectangle, as before. Everything inside lies in `stagebox`, the
/// stage's own rectangle in every state, so no place, size or input area moves.
///
/// FALSIFIER: leave `stageclip` at the stage's height (no `float-room`) and the lowered state fails; give it the room in
/// every state and the others fail; size `stagebox` with `stageclip`'s height and its check fails.
#[test]
fn the_stage_clip_reaches_the_lowered_surfaces_shadow() {
    let app = boot(1440.0, 900.0);
    folder(&app);
    for look in [Look::SoftEdge, Look::GlassNoEdge, Look::Legacy] {
        for film in [true, false] {
            set_look(&app, look, film);
            mount(&app, "MainWindow::exifpanel", false);
            let stage = one(&app, "MainWindow::stage");
            let clip = one(&app, "MainWindow::stageclip");
            let inner = one(&app, "MainWindow::stagebox");
            let room = if look == Look::SoftEdge && film { 17.0 } else { 0.0 };
            assert!(near(clip.1, stage.1) && near(clip.3, stage.3 + room), "{look:?} film {film}: the clip {clip:?}, the stage {stage:?}, want {room} px more");
            assert!(near(inner.0, stage.0) && near(inner.1, stage.1) && near(inner.2, stage.2) && near(inner.3, stage.3), "{look:?} film {film}: stagebox {inner:?} is the stage {stage:?}");
        }
    }
}

/// ON WHOLE REAL PIXELS: at every scale the owner's Windows offers, the left pill (placed on whole real pixels by its own
/// rule, `Theme.on-px`) stands on a whole real pixel, and its two distances, to the stage's side and down to the top of an
/// ordinary thumbnail's picture, are equal in real pixels or differ by the one pixel its own rounding gives (printed,
/// `FLOAT-GAP`).
///
/// FALSIFIER: take `Theme.on-px` off the pill's `y`, and a fractional scale fails.
#[test]
fn the_left_pill_keeps_whole_pixels_and_its_two_distances() {
    let app = boot(1440.0, 900.0);
    folder(&app);
    set_look(&app, Look::SoftEdge, true);
    mount(&app, "MainWindow::glpill", true);
    for s in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
        app.global::<ui::Theme>().set_device_scale(s);
        frame(&app);
        let (stage, p) = (one(&app, "MainWindow::stage"), one(&app, "MainWindow::glpill"));
        let t = thumb_top(&app).expect("the strip's thumbnails");
        let whole = |v: f32| ((v * s) - (v * s).round()).abs() < 0.01;
        assert!(whole(p.0) && whole(p.1) && whole(p.1 + p.3), "{s}: the pill at {p:?} is not on whole real pixels");
        let (side, down) = ((p.0 - stage.0) * s, (t - (p.1 + p.3)) * s);
        println!("FLOAT-GAP {:.0} %: side {side:.2} real px, down to the thumbnails {down:.2} real px", s * 100.0);
        assert!((side - down).abs() <= 1.01, "{s}: side {side} and down {down} real px differ by more than one pixel");
    }
}

// The corner stub (`CornerStub`, ui/panels.slint; the clean-up's step 1.4 (f)): its rows, in the child module below.
#[path = "corner_stub_tests.rs"]
mod corner_stub_tests;

// The panel title row (`PanelHeader`, ui/panels.slint; the clean-up's step 1.4 (g)): its declared options, in the child
// module below.
#[path = "panel_header_tests.rs"]
mod panel_header_tests;

//! THE GLASS REGISTRY, STEP 1.3 JOB C (23 November 2026; `glass_registry.rs`, `glass_trial::scene_panels`): the photo-fed
//! engine's seven panels report through the registry (its four own hosts by `SceneHost`), its slots are planned for those
//! very reports, and a floating EXIF panel's host follows its row. Rig rows (Slint's testing backend, no window, no GPU).
//! Each row names the edit that makes it fail.

use slint::{ComponentHandle, Model};

use crate::glass_registry::{self, GlassId, SceneHost};
use crate::glass_trial::{self, Panel, PANELS};
use crate::glass_wire_tests::{open_info, panels, scene_slot};
use crate::test_rig::{boot, find, flush, frame, hover, mid, rect};
use crate::ui;

fn constant(app: &ui::MainWindow, h: SceneHost) -> i32 {
    let g = app.global::<ui::GlassIds>();
    match h {
        SceneHost::Raw => g.get_raw(),
        SceneHost::MagStub => g.get_mag_stub(),
        SceneHost::Cull => g.get_cull(),
        SceneHost::LeftPill => g.get_left_pill(),
    }
}

/// THE PHOTO-FED ENGINE'S OWN HOSTS' CONSTANTS ARE THEIR NUMBERS IN RUST: each one's row in the reports, after the table's.
///
/// FALSIFIER (run): swap `Raw` and `MagStub` in the declaration of `SceneHost`.
#[test]
fn each_photo_fed_hosts_constant_is_its_row_in_rust() {
    let app = crate::test_rig::bare();
    for h in SceneHost::ALL {
        assert_eq!(constant(&app, h), h.index() as i32, "{h:?}: `GlassIds.{}`", h.name());
        assert!(h.index() >= GlassId::ALL.len() && h.index() < glass_registry::REPORTS, "{h:?}: a row after the table's");
    }
}

/// The element each of `PANELS` is drawn as.
fn element(p: Panel) -> &'static str {
    match p {
        Panel::Info => "MainWindow::exifpanel",
        Panel::Raw => "MainWindow::rawpanel",
        Panel::Mag => "MainWindow::magstub",
        Panel::InfoStub => "MainWindow::infostub",
        Panel::Cull => "MainWindow::cullcard",
        Panel::LeftPill => "MainWindow::glpill",
        Panel::RightPill => "MainWindow::grpill",
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// A window in one of the photo-fed engine's states: Today's layout with the develop and info panels, or both stubs (the
/// pointer on the "i"); the pills; full screen with the cull card (which mounts only without the new glass: the
/// full-screen line replaces it).
fn photo_fed(state: &str) -> ui::MainWindow {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_under(2);
    app.set_raw_open(true);
    app.set_cur_has_finished(true);
    app.set_cur_finished_format("JPG".into());
    app.set_cur_has_raw(true);
    match state {
        "panels" => {
            app.set_glass_pills(false);
            app.set_raw_min(false);
            open_info(&app, 1, 8);
        }
        "stubs" => {
            app.set_glass_pills(false);
            app.set_raw_min(true);
            open_info(&app, 1, 8);
            app.set_info_min(true);
            frame(&app);
            let at = mid(rect(&find(&app, "MainWindow::infostub")[0]));
            hover(&app, at.0, at.1);
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(400));
        }
        "pills" => {
            app.set_glass_pills(true);
            app.set_raw_min(false);
            app.set_info_open(true);
            app.set_info_min(true);
        }
        _ => {
            app.set_glass_on(false);
            app.set_immersive(true);
            app.set_chip_revealed(true);
        }
    }
    flush();
    frame(&app);
    app
}

/// THE PHOTO-FED ENGINE READS EACH PANEL'S REPORT, IN THE STAGE: in every state that mounts them, each of the seven
/// panels it plans is at the rectangle it is drawn at (its stage place: the report less the stage's place), with the
/// hover amount its host pushes, and its slot says it is drawn for the report itself (window px).
///
/// FALSIFIER (run): read the magnifier stub from the develop panel's row (`PANEL_REPORTS`: `SceneHost::Raw` for `Mag`).
#[test]
fn the_photo_fed_engine_reads_each_panels_report_in_the_stage() {
    let mut seen = Vec::new();
    for state in ["panels", "stubs", "pills", "cull"] {
        let app = photo_fed(state);
        let origin = [app.get_stage_x(), app.get_content_top()];
        let (planned, hovers, reported) = glass_trial::scene_panels(&app, origin);
        assert!(!planned.is_empty(), "{state}: premise: panels mounted");
        for ((p, r), ((_, h), (_, w))) in planned.iter().zip(hovers.iter().zip(reported.iter())) {
            let e = find(&app, element(*p));
            let d = rect(e.first().unwrap_or_else(|| panic!("{state}: {p:?} drawn")));
            assert!(near(w.x, d.0) && near(w.y, d.1) && near(w.w, d.2) && near(w.h, d.3), "{state}: {p:?} reported {w:?}, drawn {d:?}");
            assert!(near(r.x + origin[0], d.0) && near(r.y + origin[1], d.1) && near(r.w, d.2) && near(r.h, d.3), "{state}: {p:?} planned {r:?} in the stage");
            let row = glass_trial::PANEL_REPORTS[PANELS.iter().position(|q| q == p).expect("a panel")];
            assert_eq!(*h, glass_registry::reports(&app, [row])[0].hover, "{state}: {p:?}'s hover amount");
            seen.push(*p);
        }
    }
    for p in PANELS {
        assert!(seen.contains(&p), "{p:?}: mounted in one of the states");
    }
}

/// A PHOTO-FED PANEL'S GLASS FOLLOWS ITS SLOT IN THE SAME FRAME, DRAWN FOR ITS REPORT: after the frame's start (the
/// reports pushed) a slot planned for the panel's report gives it its glass at the very next read, with no change handler
/// run in between (its picture from the engine's canvas shows); a slot for its stage rectangle (the old space) or another
/// rectangle gives none.
///
/// FALSIFIER (run): make `GlassSpot.scene-fits` a value a change handler copies (`changed scene-slot => { ... }`): the
/// glass comes a frame late.
#[test]
fn a_photo_fed_panels_glass_follows_its_slot_in_the_same_frame() {
    let app = photo_fed("panels");
    let row = GlassId::Info.index();
    // The panel's picture shows only while the panel is in its glass state (`visible: exifpanel.glass`); read with no
    // frame run (`test_rig::find` runs none).
    let shown = || !find(&app, "MainWindow::glassinfo").is_empty();
    assert!(!shown(), "premise: no slot, no glass");
    let slot = scene_slot(&app, row);
    let stage = crate::glass_wire_tests::stage_rect(&app, row);
    app.set_glass_info(ui::GlassSlot { fx: stage.x, fy: stage.y, ..slot.clone() });
    assert!(!shown(), "a slot for its stage rectangle: no glass");
    app.set_glass_info(ui::GlassSlot { fw: slot.fw + 1.0, ..slot.clone() });
    assert!(!shown(), "a slot for another rectangle: no glass");
    app.set_glass_info(slot);
    assert!(shown(), "its slot: its glass at the next read, no handler run");
}

/// A FLOATING EXIF PANEL'S HOST FOLLOWS ITS ROW: when a panel below others closes, the ones above move down a row of the
/// `for` without moving on screen, and each reports into its new row's id in that frame (`GlassSpot`'s `changed id`).
///
/// FALSIFIER (run): drop `GlassSpot`'s `changed id` handler.
#[test]
fn a_floating_panels_host_reports_into_its_new_row() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    let list = panels(&app, &[(200.0, 120.0), (600.0, 160.0), (200.0, 480.0)]);
    frame(&app);
    list.remove(0);
    frame(&app);
    assert_eq!(app.get_float_exif().row_count(), 2);
    let drawn: Vec<_> = find(&app, "MainWindow::fxp").iter().map(rect).collect();
    for (k, id) in [GlassId::FloatExif0, GlassId::FloatExif1].into_iter().enumerate() {
        let r = glass_registry::report(&app, id).rect;
        let d = drawn[k];
        assert!(near(r.x, d.0) && near(r.y, d.1) && near(r.w, d.2) && near(r.h, d.3), "{id:?}: reported {r:?}, drawn {d:?}");
    }
}

/// A HOST BUILT BEFORE THE REGISTRY'S LISTS REPORTS ONCE THEY ARE MADE: the window builds the hosts open from its start
/// inside `MainWindow::new`, before `glass_registry::init` makes the lists, so their first push is dropped; making the
/// lists makes every spot push again (`GlassReg.made`), so a host whose rectangle never changes afterwards (a window that
/// opens at the size it was built for) still reports, for both engines.
///
/// FALSIFIER (run): drop `GlassSpot`'s `changed made` handler: the info panel's row stays empty.
#[test]
fn a_host_built_before_the_lists_reports_once_they_are_made() {
    crate::test_rig::backend();
    let app = ui::MainWindow::new().expect("MainWindow under the testing backend");
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    app.set_motion_ui(false);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_pills(false);
    app.set_info_open(true);
    app.set_info_min(false);
    frame(&app);
    let at = rect(find(&app, "MainWindow::exifpanel").first().expect("premise: the info panel is built"));
    glass_registry::init(&app);
    frame(&app);
    let r = glass_registry::report(&app, GlassId::Info).rect;
    assert!(near(r.x, at.0) && near(r.y, at.1) && near(r.w, at.2) && near(r.h, at.3), "reported {r:?}, drawn {at:?}");
}

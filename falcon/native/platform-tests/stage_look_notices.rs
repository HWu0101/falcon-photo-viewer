//! THE END-OF-FOLDER NOTICE AND THE "DRIVE DISCONNECTED" NOTIFICATION: THE OWNER'S SHEET'S FRAMES
//! (`FALCON_LOOK_NOTICES=<folder>`, 30 November 2026). It checks nothing. At 150 % in a 4K window, the real window drawn
//! offscreen over a photo (the photo view): the settings card with its pill "Open Settings", the "Drive
//! disconnected" card, and the bell's list open showing that notification's row, each in the new glass and in legacy
//! blur. Added 6 December 2026 (the brief NOTICES3): the bell's list during a close that waits for the Library's saves,
//! its row with "Close anyway" (`close-*`), and the progress card of a running export (`export-*`) beside the same card
//! fed by Copy picks (`copy-*`: no phase line, no Cancel). The cards are drawn by the window itself (dark glass 55 in
//! the new glass, no glass of the canvas), so for them only `<shot>-open` and `<shot>.txt` (the card's rectangle).
//!
//! `FALCON_LOOK_NOTICES_PHOTO=<folder>` holds `photo.rgba` + `photo.txt` ("w h"): the photo shown (one of the approved
//! test photos). The words are the app's (the settings notice; `operation_notices::present` for a drive at `E:\`),
//! written here as they read: the lane does not compile those files.
//!
//! THE GLASS IS DRAWN BY THE PYTHON REAL GLASS, so for each shot in the new glass the lane writes `<shot>-open` (the
//! surface's contents on glass that shows nothing: its slot fits and reads a clear part of the canvas; the list's rows'
//! flag `BigGlass.ev` on), `<shot>-closed` (the same frame without the surface: what its glass reads), `<shot>-black` and
//! `<shot>-white` (the same contents over an all-black and an all-white photo, from which each content pixel's colour
//! and coverage follow exactly), and `<shot>.txt`: the frame's size, the scale, the surface's rectangle and corner, then
//! for the list its row's block (rectangle and corner) and the list's view, in real pixels. In legacy blur only
//! `<shot>-open` and `<shot>.txt`.

use super::*;
use falcon_ui::{BigGlass, GlassSlot, NotifRow};
use glass_registry::GlassId;
use i_slint_backend_testing::ElementHandle as E;
use slint::{ModelRc, VecModel};
use std::path::Path;

const SCALE: f32 = 1.5;
const K4: (u32, u32) = (3840, 2160);
const SETTINGS_WORDS: &str = "Your auto-detected monitor profile isn't available — showing sRGB for now. Falcon will try it again next launch.";
const DRIVE_WORDS: &str = "Drive disconnected: E:";
/// `library_notices::close_words` for one folder still saving.
const CLOSE_WORDS: &str = "Saving marks… Close again to close now";

/// What the shot shows.
#[derive(Clone, Copy, PartialEq)]
enum What {
    SettingsCard,
    DriveCard,
    List,
    /// The bell's list with the waiting close's row and its "Close anyway".
    CloseList,
    /// The progress card of a running export, 17 of 40.
    ExportCard,
    /// The same card while Copy picks runs, 17 of 40.
    CopyCard,
}

impl What {
    fn list(self) -> bool {
        matches!(self, What::List | What::CloseList)
    }
    fn card(self) -> bool {
        matches!(self, What::ExportCard | What::CopyCard)
    }
}

fn save(out: &Path, name: &str, px: &[u8]) {
    std::fs::write(out.join(format!("{name}.rgba")), px).expect("a frame");
}

/// The surfaces' slots: each shown one fits its rectangle and reads a clear corner of the canvas (its glass shows
/// nothing; the Python real glass draws it).
fn slots(r: &Rig) {
    for id in [GlassId::Toast, GlassId::Events] {
        let g = glass_registry::report(&r.ui, id).rect;
        let s = if g.w > 0.0 && g.h > 0.0 {
            GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 0, clip_y: 0, clip_w: 4, clip_h: 4, x: g.x, y: g.y, w: g.w, h: g.h, gen: 0 }
        } else {
            GlassSlot::default()
        };
        glass_registry::set_slot(&r.ui, id, s);
    }
}

/// Five frames a minute apart (every animation ends), the slots set before each; the last.
fn frames(gpu: &Gpu, r: &Rig) -> Vec<u8> {
    let mut px = Vec::new();
    for _ in 0..5 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        slots(r);
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        px = read_rgba(gpu, &r.target);
    }
    px
}

/// The photo: the picture a person sees, or an all-`v` ground for the mattes.
fn ground(r: &Rig, photo: Option<&Image>, v: u8) {
    match photo {
        Some(p) => {
            let s = p.size();
            r.ui.set_photo(p.clone());
            r.ui.set_img_aspect(s.width as f32 / s.height as f32);
            r.ui.set_zoom(1.0);
        }
        None => {
            let px: Vec<u8> = (0..64 * 64).flat_map(|_| [v, v, v, 255]).collect();
            r.ui.set_photo(Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&px, 64, 64)));
            r.ui.set_img_aspect(1.0);
            r.ui.set_zoom(8.0);
        }
    }
}

/// Show (or take away) the shot's surface as the app does: the card raised by its writer's properties, or the bell's
/// list opened with the notification's row in it.
fn show(r: &Rig, what: What, on: bool) {
    let ui = &r.ui;
    match what {
        What::SettingsCard | What::DriveCard => {
            ui.set_toast_text(if what == What::SettingsCard { SETTINGS_WORDS } else { DRIVE_WORDS }.into());
            ui.set_toast_kind(0);
            ui.set_toast_settings(what == What::SettingsCard);
            ui.set_toast_show(on);
        }
        What::List | What::CloseList => {
            let close = what == What::CloseList;
            let row = NotifRow {
                text: if close { CLOSE_WORDS } else { DRIVE_WORDS }.into(), kind: 0, when: "just now".into(), seq: -1, jump_to: -1,
                close_anyway: close, ..Default::default()
            };
            ui.set_notif_model(ModelRc::new(VecModel::from(vec![row])));
            ui.set_notif_open(on);
        }
        What::ExportCard | What::CopyCard => {
            // As `transfers::publish_progress_card` writes them mid-run (the bar's eased value at rest on the count; Copy
            // picks names the file in hand, as Export does).
            let copying = what == What::CopyCard;
            ui.set_web_progress_run_title(if copying { "Copying 40 picks" } else { "Exporting 40 picks" }.into());
            ui.set_export_copying(copying);
            ui.set_export_total(40);
            ui.set_export_done(17);
            ui.set_export_bar_done(17.0);
            ui.set_export_filename(if copying { "p000017.dng" } else { "p000017.jpg" }.into());
            ui.set_export_phase(if copying { "" } else { "Encoding…" }.into());
            ui.set_export_running(on);
        }
    }
}

fn shoot(gpu: &Gpu, out: &Path, name: &str, photo: &Image, what: What, glass: bool) {
    let r = rig(gpu, SCALE, K4);
    let ui = &r.ui;
    ui.global::<BigGlass>().set_blocks(ModelRc::new(VecModel::from(vec![falcon_ui::GlassRect::default(); 293])));
    ui.set_motion_ui(false);
    ui.set_glass_on(glass);
    ui.set_glass_big(glass);
    ui.set_glass_under(2);
    ui.set_stage_under_on(false);
    ui.set_film_visible(false);
    ui.set_welcome_open(false);
    ui.set_info_open(false);
    ui.set_dev_hud(false); // the developers' F12 readout: never on a person's screen
    ui.global::<BigGlass>().set_ev(glass);
    ground(&r, Some(photo), 0);
    show(&r, what, true);
    // The pointer rests in the middle of the photo, away from every button (no hover look on any of them).
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(1280.0, 800.0) });
    let _ = frames(gpu, &r);
    save(out, &format!("{name}-open"), &frames(gpu, &r));
    let theme = ui.global::<Theme>();
    let size = r.target.size();
    let (id, radius) = if what.list() { (GlassId::Events, theme.get_radius()) } else { (GlassId::Toast, theme.get_radius()) };
    let g = if what.card() {
        let card = E::find_by_element_id(ui, "MainWindow::expprog").next().expect("the progress card");
        let (p, s) = (card.absolute_position(), card.size());
        falcon_ui::GlassRect { x: p.x, y: p.y, w: s.width, h: s.height }
    } else {
        glass_registry::report(ui, id).rect
    };
    let mut text = format!("{} {} {SCALE} {} {} {} {} {}", size.width, size.height, g.x * SCALE, g.y * SCALE, g.w * SCALE, g.h * SCALE, radius * SCALE);
    if what.list() {
        let row = E::find_by_element_id(ui, "MainWindow::nrowcard").next().expect("the notification's row");
        let (p, s) = (row.absolute_position(), row.size());
        let v = ui.global::<BigGlass>().get_ev_view();
        text += &format!(
            " {} {} {} {} {} {} {} {} {}",
            p.x * SCALE,
            p.y * SCALE,
            s.width * SCALE,
            s.height * SCALE,
            theme.get_radius_sm() * SCALE,
            v.x * SCALE,
            v.y * SCALE,
            v.w * SCALE,
            v.h * SCALE
        );
    }
    std::fs::write(out.join(format!("{name}.txt")), text + "\n").expect("the places");
    if glass && !what.card() {
        for (tone, v) in [("black", 0u8), ("white", 255u8)] {
            ground(&r, None, v);
            save(out, &format!("{name}-{tone}"), &frames(gpu, &r));
        }
        ground(&r, Some(photo), 0);
        show(&r, what, false);
        save(out, &format!("{name}-closed"), &frames(gpu, &r));
    }
    println!("NOTICES: {name}: {} x {}, the surface at {} {} {} x {}", size.width, size.height, g.x, g.y, g.w, g.h);
    r.ui.hide().ok();
}

pub fn run(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("the frames' folder");
    let data = std::path::PathBuf::from(std::env::var_os("FALCON_LOOK_NOTICES_PHOTO").expect("FALCON_LOOK_NOTICES_PHOTO: the photo's folder"));
    let t = std::fs::read_to_string(data.join("photo.txt")).expect("the photo's size");
    let v: Vec<u32> = t.split_whitespace().map(|x| x.parse().expect("a size")).collect();
    let photo = Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&std::fs::read(data.join("photo.rgba")).expect("the photo"), v[0], v[1]));
    for (glass, look) in [(true, "glass"), (false, "legacy")] {
        shoot(gpu, out, &format!("settings-{look}"), &photo, What::SettingsCard, glass);
        shoot(gpu, out, &format!("drive-{look}"), &photo, What::DriveCard, glass);
        shoot(gpu, out, &format!("list-{look}"), &photo, What::List, glass);
        shoot(gpu, out, &format!("close-{look}"), &photo, What::CloseList, glass);
        shoot(gpu, out, &format!("export-{look}"), &photo, What::ExportCard, glass);
        shoot(gpu, out, &format!("copy-{look}"), &photo, What::CopyCard, glass);
    }
    println!("NOTICES: frames written to {}", out.display());
}

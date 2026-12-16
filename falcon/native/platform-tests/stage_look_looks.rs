//! The clean-up's step 1.1 (23 November 2026; the look is chosen in one place, `Theme.new-glass`): THE TWO LOOKS ON THE
//! SURFACES NO OTHER LANE DRAWS IN BOTH (`FALCON_LOOK_LOOKS=<folder>`). The REAL main window drawn offscreen by the
//! patched renderer at 150 %, 1200 x 900 app px, generated pictures only. No glass is planned here (that is
//! `glass_trial.rs`, the app's), so with the new glass chosen every surface is drawn in the look it has BEFORE its glass
//! is drawn: the new glass's spacing with legacy blur's inks, a real state of the app (the frame a surface opens in).
//!
//! 1. THE SET (pictures; compared with another build's by `cmp`): every list-like menu (the photo menu, the Review
//!    tile's, Sort, Language, Open), every dialog and the three big panels (Settings, the Review panel, the
//!    notifications panel), each open alone, in legacy blur (`legacy-<name>.rgba`) and with the new glass chosen
//!    (`chosen-<name>.rgba`); whole frames, raw RGBA, 1800 x 1350. The two delete dialogs also at 100 %
//!    (`legacy-pdel-100.rgba` and so on, 1200 x 900): their card and buttons on a whole scale beside the fractional one.
//!    The states of the dialogs on the dialog shell (`modal_host.slint`) that the set does not draw (`SHELL_STATES`: the
//!    confirmation in each of its nine kinds, the update prompt with one button, the export sheet with its buttons
//!    switched on, the welcome at 100 %), each in legacy blur, with the new glass chosen and with the new glass and the
//!    dialog's own `BigGlass` flag on (`flag-<state>.rgba`: its words and buttons on its glass).
//! 2. A SURFACE'S INKS FOLLOW ITS OWN GLASS ONLY (checked, and `own-<surface>.rgba` written). Each of the 13 surfaces
//!    whose words change on its glass (Settings, the Review panel, the notifications panel and the ten dialogs), open
//!    with the new glass chosen: with ITS flag of `BigGlass` on (as Rust sets it in the frame its glass is drawn) the
//!    frame differs from the frame with no flag (the About dialog's does not: its words are its card's own); with every OTHER surface's flag on and its own off, the frame is the
//!    frame with no flag, byte for byte.
//!    FALSIFIER (run red): main_window.slint, the rotation reminder's words reading another surface's flag
//!    (`Theme.on-mute(BigGlass.cf)` for `BigGlass.rot`): "rot: another surface's flag changed its frame".
//! 3. THE LOOK ARRIVES IN ONE FRAME (checked, and the first frames written). A window in legacy blur with the photo
//!    menu open, settled; the frame's timers, animations and change handlers run (`update_timers_and_animations`, as
//!    the event loop runs them before a redraw) and THEN the look is switched (the latest a write can come: from an
//!    event delivered before the redraw or from the `BeforeRendering` notifier, after which no change handler runs
//!    before the picture); ONE frame is drawn (`switch-to-chosen-first.rgba`). Before it is drawn `Theme` already
//!    answers for the new look (the view icons' drawings), and in it every row of the menu has the new glass's height
//!    (26, the separators 6, the name row 30) and the menu's body padding is the new glass's (2 px): nothing of the
//!    look waits for a change handler. The frame the window settles to is the frame of a window that had the new glass
//!    from its start. The same back to legacy blur (30, 7, 32; 3 px; `switch-to-legacy-first.rgba`), and for a dialog
//!    (the confirmation) with its `BigGlass` flag switched with the look (`switch-cf-first.rgba`).
//!    FALSIFIER (run red, on step 1.1's base): the look handed to `Theme` by a change handler (main_window.slint:
//!    `changed glass-on => { Theme.view-m3 = root.glass-on; }`, which the base had for the view icons; the same for
//!    `Theme.new-glass` in place of the two-way binding): "`Theme` waits for a change handler".
//!    PRINTED ONLY (not this step's): how far that first frame differs from the first frame of a window whose handlers
//!    ran AFTER the switch, and where. Parts of a menu and of a dialog that follow their own geometry through a change
//!    handler (the strip a menu grows or shrinks by, a dialog's pieces) are a frame behind in it, before and after
//!    step 1.1 alike; the first frames written here are compared with another build's byte for byte.
//! 4. THE WINDOW'S FIRST FRAME HAS THE LOOK RUST GAVE IT (checked): a window made, the new glass set before anything
//!    is drawn or run, the photo menu open: with no timer or handler run, `Theme` already answers for the new glass
//!    (the view icons' drawings) and the menu's rows in the very first frame are the new glass's.

use super::*;
use falcon_ui::BigGlass;
use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

const SCALE: f32 = 1.5;
const PHYS: (u32, u32) = (1800, 1350);

const MENUS: [&str; 4] = ["menu-photo", "menu-review", "menu-sort", "menu-language"];
const DIALOGS: [&str; 11] = ["cf", "rot", "exp-list", "exp-editor", "wel", "asc", "upd", "font", "pdel", "ddel", "abt"];
const PANELS: [&str; 3] = ["panel-set", "panel-sel", "panel-ev"];
/// The dialogs' states the set does not draw, each with the `BigGlass` flag of its dialog (see `open_shell_state`).
const SHELL_STATES: [(&str, &str); 13] = [
    ("cf-k1-on", "cf"),
    ("cf-k2", "cf"),
    ("cf-k3", "cf"),
    ("cf-k4", "cf"),
    ("cf-k5", "cf"),
    ("cf-k6", "cf"),
    ("cf-k7", "cf"),
    ("cf-k8", "cf"),
    ("cf-k9", "cf"),
    ("upd-zip", "upd"),
    ("exp-list-on", "exp"),
    ("exp-editor-on", "exp"),
    ("wel-100", "wel"),
];
/// The 13 surfaces with inks of their own (their `BigGlass` flag's name) and the state that shows each.
const SURFACES: [(&str, &str); 13] = [
    ("set", "panel-set"),
    ("sel", "panel-sel"),
    ("ev", "panel-ev"),
    ("cf", "cf"),
    ("rot", "rot"),
    ("exp", "exp-list"),
    ("wel", "wel"),
    ("asc", "asc"),
    ("upd", "upd"),
    ("font", "font"),
    ("pdel", "pdel"),
    ("ddel", "ddel"),
    ("abt", "abt"),
];

/// A window with a folder of photos, nothing open, in the given look, before its first frame.
fn window(gpu: &Gpu, new_glass: bool) -> Rig {
    window_at(gpu, new_glass, SCALE, PHYS)
}

/// [`window`] at another scale and size.
pub(super) fn window_at(gpu: &Gpu, new_glass: bool, scale: f32, phys: (u32, u32)) -> Rig {
    let r = rig(gpu, scale, phys);
    let ui = &r.ui;
    ui.global::<BigGlass>().set_blocks(slint::ModelRc::new(slint::VecModel::from(vec![falcon_ui::GlassRect::default(); 292])));
    ui.set_stage_under_on(false);
    ui.set_glass_on(new_glass);
    ui.set_glass_big(true);
    ui.set_glass_under(2);
    ui.set_welcome_open(false);
    ui.set_info_open(false);
    ui.set_img_aspect(1.5);
    ui.set_zoom(1.0);
    ui.set_native_toolbar_inset(38.0);
    // What the menus and the panels show.
    crate::photo_menu::set_facts(ui, |m| {
        m.header = "sample_0042.jpg".into();
        m.has_finished = true;
        m.has_raw = true;
        m.copy_fmt_label = "Copy JPG".into();
    });
    ui.set_reveal_verb("Reveal in File Explorer".into());
    crate::photo_menu::set_facts(ui, |m| m.flag = true);
    let names: Vec<slint::SharedString> = ["System default", "English", "Deutsch", "Fran\u{e7}ais"].iter().map(|n| (*n).into()).collect();
    ui.set_language_options(slint::ModelRc::new(slint::VecModel::from(names)));
    let presets: Vec<slint::SharedString> = (0..3).map(|i| format!("Preset {i}").into()).collect();
    ui.set_wm_preset_names(slint::ModelRc::new(slint::VecModel::from(presets.clone())));
    ui.set_wm_preset_tips(slint::ModelRc::new(slint::VecModel::from(presets)));
    ui.set_wm_preset_briefs(slint::ModelRc::new(slint::VecModel::from(vec![falcon_ui::PresetBrief::default(); 3])));
    ui.set_file_assoc_visible(true);
    let copy: Vec<falcon_ui::CopyPrefRow> = (0..4).map(|i| falcon_ui::CopyPrefRow { label: format!("Option {i}").into(), enabled: true, ..Default::default() }).collect();
    ui.set_copy_pref_model(slint::ModelRc::new(slint::VecModel::from(copy)));
    let notifs: Vec<falcon_ui::NotifRow> = (0..4).map(|i| falcon_ui::NotifRow { text: format!("Row {i}").into(), when: "just now".into(), seq: -1, jump_to: -1, ..Default::default() }).collect();
    ui.set_notif_model(slint::ModelRc::new(slint::VecModel::from(notifs)));
    r
}

/// Opens one menu, dialog or big panel (the names of `MENUS`, `DIALOGS` and `PANELS`).
pub(super) fn open(ui: &MainWindow, what: &str) {
    match what {
        "menu-photo" => {
            ui.set_ctx_x(480.0);
            ui.set_ctx_y(60.0);
            crate::photo_menu::show(ui, false);
        }
        "menu-review" => {
            ui.set_sel_ctx_x(480.0);
            ui.set_sel_ctx_y(60.0);
            crate::photo_menu::show(ui, true);
        }
        "menu-sort" => ui.set_sort_open(true),
        "menu-language" => {
            ui.set_settings_open(true);
            ui.set_language_menu_open(true);
        }
        "panel-set" => ui.set_settings_open(true),
        "panel-sel" => ui.set_sel_open(true),
        "panel-ev" => ui.set_notif_open(true),
        "cf" => {
            ui.set_out_reject_count(3);
            ask_confirm(ui, confirm_dialog::ConfirmKind::CopyPicks);
        }
        "rot" => ui.set_rot_reminder_open(true),
        "exp-list" => {
            ui.set_export_mode(0);
            ui.set_export_open(true);
        }
        "exp-editor" => {
            ui.set_export_mode(1);
            ui.set_wm_type(2);
            ui.set_export_open(true);
        }
        "wel" => ui.set_welcome_open(true),
        "asc" => ui.set_assoc_prompt_open(true),
        "upd" => ui.set_update_prompt_open(true),
        "font" => ui.set_wm_font_open(true),
        "pdel" => ui.set_wm_del_confirm(0),
        "ddel" => ui.set_display_del_confirm(true),
        "abt" => ui.set_about_open(true),
        _ => unreachable!("{what}"),
    }
}

/// Opens one of `SHELL_STATES`: the confirmation in kind N (`cf-kN`; kind 1 with something to copy, so its primary is
/// switched on), the update prompt inside the zip (Not now alone), the export sheet's list with a preset ticked and
/// photos to export (Export switched on) and its editor with a name (Save preset switched on), the welcome.
fn open_shell_state(ui: &MainWindow, what: &str) {
    match what {
        "cf-k1-on" => {
            ui.set_out_reject_count(3);
            ui.set_count_out_col1(12);
            ask_confirm(ui, confirm_dialog::ConfirmKind::CopyPicks);
        }
        "cf-k2" => {
            ui.set_count_rejects(12);
            ask_confirm(ui, confirm_dialog::ConfirmKind::MoveRejects);
        }
        "cf-k3" => {
            ui.set_count_bin(7);
            ask_confirm(ui, confirm_dialog::ConfirmKind::EmptyRejected);
        }
        "cf-k4" | "cf-k5" => {
            ui.set_count_rotated(5);
            ask_confirm(ui, if what == "cf-k4" { confirm_dialog::ConfirmKind::DiscardRotations } else { confirm_dialog::ConfirmKind::ApplyRotations });
        }
        "cf-k6" => {
            let told = confirm_state();
            let t = told.told();
            told.tell_delete(t.delete_title, "A generated photo and its RAW go to the Recycle Bin.", t.delete_confirm_label);
            ask_confirm(ui, confirm_dialog::ConfirmKind::Delete);
        }
        "cf-k7" => {
            ui.set_count_rated(9);
            ask_confirm(ui, confirm_dialog::ConfirmKind::WriteSidecars);
        }
        "cf-k8" => {
            confirm_state().tell_collide(4, "files already exist");
            ask_confirm(ui, confirm_dialog::ConfirmKind::ExportCollide);
        }
        "cf-k9" => {
            confirm_state().tell_cloud(6);
            ask_confirm(ui, confirm_dialog::ConfirmKind::ExportCloud);
        }
        "upd-zip" => {
            ui.set_update_version("2.0.0".into());
            ui.set_update_prompt_zip(true);
            ui.set_update_prompt_open(true);
        }
        "exp-list-on" => {
            ui.set_export_mode(0);
            ui.set_sel_preset(0);
            ui.set_count_out_col1(12);
            ui.set_export_open(true);
        }
        "exp-editor-on" => {
            ui.set_export_mode(1);
            ui.set_wm_type(2);
            ui.set_wm_preset_name("Mine".into());
            ui.set_wm_name_ok(true);
            ui.set_export_open(true);
        }
        "wel-100" => ui.set_welcome_open(true),
        _ => unreachable!("{what}"),
    }
}

fn flag(ui: &MainWindow, surface: &str, on: bool) {
    let bg = ui.global::<BigGlass>();
    match surface {
        "set" => bg.set_set(on),
        "sel" => bg.set_sel(on),
        "ev" => bg.set_ev(on),
        "cf" => bg.set_cf(on),
        "rot" => bg.set_rot(on),
        "exp" => bg.set_exp(on),
        "wel" => bg.set_wel(on),
        "asc" => bg.set_asc(on),
        "upd" => bg.set_upd(on),
        "font" => bg.set_font(on),
        "pdel" => bg.set_pdel(on),
        "ddel" => bg.set_ddel(on),
        "abt" => bg.set_abt(on),
        _ => unreachable!("{surface}"),
    }
}

/// The picture as it stands, with nothing run before it.
fn render(gpu: &Gpu, r: &Rig) -> Vec<u8> {
    r.adapter.renderer.render_to_texture(&r.target).expect("render");
    read_rgba(gpu, &r.target)
}

/// What the event loop runs before a redraw, one frame of the production timer (16 ms) on.
fn tick() {
    CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
    slint::platform::update_timers_and_animations();
}

/// Frames a minute apart until every animation has ended; the last one.
fn settle(gpu: &Gpu, r: &Rig) -> Vec<u8> {
    let mut px = Vec::new();
    for _ in 0..3 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        px = render(gpu, r);
    }
    px
}

/// A window in the given look with `what` open, the pointer away from it, settled.
fn shown(gpu: &Gpu, new_glass: bool, what: &str) -> (Rig, Vec<u8>) {
    shown_at(gpu, new_glass, what, SCALE, PHYS)
}

/// [`shown`] at another scale and size.
fn shown_at(gpu: &Gpu, new_glass: bool, what: &str, scale: f32, phys: (u32, u32)) -> (Rig, Vec<u8>) {
    let r = window_at(gpu, new_glass, scale, phys);
    open(&r.ui, what);
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(60.0, 860.0) });
    let px = settle(gpu, &r);
    (r, px)
}

fn differing(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(x, y)| x != y).count()
}

/// Where two frames differ: the rectangles (app px: x, y, width, height) that hold the differing pixels, one for each
/// run of rows that has any, for a failure's line.
fn where_differing(a: &[u8], b: &[u8]) -> String {
    let (w, h) = (PHYS.0 as usize, PHYS.1 as usize);
    let mut out: Vec<[usize; 4]> = vec![];
    let mut open: Option<[usize; 4]> = None;
    for y in 0..h {
        let row = (0..w).filter(|x| a[(y * w + x) * 4..(y * w + x) * 4 + 4] != b[(y * w + x) * 4..(y * w + x) * 4 + 4]);
        let (mut x0, mut x1) = (usize::MAX, 0);
        for x in row {
            x0 = x0.min(x);
            x1 = x1.max(x);
        }
        if x0 == usize::MAX {
            out.extend(open.take());
        } else {
            let r = open.get_or_insert([x0, y, x1, y]);
            *r = [r[0].min(x0), r[1], r[2].max(x1), y];
        }
    }
    out.extend(open);
    let px = |v: usize| v as f32 / SCALE;
    out.iter().map(|r| format!("({:.0}, {:.0}, {:.0} x {:.0})", px(r[0]), px(r[1]), px(r[2] - r[0] + 1), px(r[3] - r[1] + 1))).collect::<Vec<_>>().join(" ")
}

/// The photo menu's rows as they lie now: every `MenuItem`'s, `MenuSep`'s and `MenuHeader`'s height, and the distance
/// from the menu's top edge to its first row (the body's padding), app px.
fn menu_rows(ui: &MainWindow) -> (Vec<f32>, Vec<f32>, Vec<f32>, f32) {
    let heights = |kind: &str| -> Vec<f32> { E::find_by_element_type_name(ui, kind).map(|e| e.size().height).filter(|h| *h > 0.0).collect() };
    let top = E::find_by_element_type_name(ui, "MenuHeader").map(|e| e.absolute_position().y).fold(f32::MAX, f32::min);
    (heights("MenuItem"), heights("MenuSep"), heights("MenuHeader"), top - super::glass_registry::report(ui, super::glass_registry::GlassId::PhotoMenu).rect.y)
}

/// The rows of a look: (a row, a separator, the name row, the body's padding).
fn want_rows(new_glass: bool) -> (f32, f32, f32, f32) {
    if new_glass { (26.0, 6.0, 30.0, 2.0) } else { (30.0, 7.0, 32.0, 3.0) }
}

fn check_rows(ui: &MainWindow, new_glass: bool, tag: &str, failures: &mut Vec<String>) {
    let (items, seps, heads, pad) = menu_rows(ui);
    let (wi, ws, wh, wp) = want_rows(new_glass);
    let all = |v: &[f32], w: f32| !v.is_empty() && v.iter().all(|h| (h - w).abs() < 0.01);
    if !all(&items, wi) || !all(&seps, ws) || !all(&heads, wh) || (pad - wp).abs() > 0.01 {
        failures.push(format!("{tag}: the menu's rows are not the look's ({wi}, {ws}, {wh}; padding {wp}): rows {items:?}, separators {seps:?}, the name row {heads:?}, padding {pad}"));
    }
}

pub fn run(gpu: &Gpu, out: &Path) -> Vec<String> {
    std::fs::create_dir_all(out).expect("out");
    let mut failures = vec![];
    let write = |name: &str, px: &[u8]| std::fs::write(out.join(format!("{name}.rgba")), px).expect("a frame");
    // 1. The set.
    let mut photo_menu: [Vec<u8>; 2] = [Vec::new(), Vec::new()];
    let mut confirm: [Vec<u8>; 2] = [Vec::new(), Vec::new()];
    for (k, look) in ["legacy", "chosen"].into_iter().enumerate() {
        for what in MENUS.iter().chain(DIALOGS.iter()).chain(PANELS.iter()) {
            let (r, px) = shown(gpu, k == 1, what);
            assert_eq!(px.len(), (PHYS.0 * PHYS.1 * 4) as usize);
            write(&format!("{look}-{what}"), &px);
            if *what == "menu-photo" {
                check_rows(&r.ui, k == 1, &format!("{look}, settled"), &mut failures);
                photo_menu[k] = px;
            } else if *what == "cf" {
                confirm[k] = px;
            }
            r.ui.hide().ok();
        }
        println!("LOOKS {look}: {} frames written", MENUS.len() + DIALOGS.len() + PANELS.len());
        // The two delete dialogs (forget a display, delete a preset) at 100 % as well (1200 x 900 real px): with the set's
        // 150 % their card and buttons on a whole and on a fractional scale.
        for what in ["pdel", "ddel"] {
            let (r, px) = shown_at(gpu, k == 1, what, 1.0, (1200, 900));
            assert_eq!(px.len(), 1200 * 900 * 4);
            write(&format!("{look}-{what}-100"), &px);
            r.ui.hide().ok();
        }
    }
    // The dialogs' states the set does not draw: both looks, and the new glass with the dialog's own flag on.
    for (what, surface) in SHELL_STATES {
        let (scale, phys) = if what == "wel-100" { (1.0, (1200, 900)) } else { (SCALE, PHYS) };
        for (k, look) in ["legacy", "chosen"].into_iter().enumerate() {
            let r = window_at(gpu, k == 1, scale, phys);
            open_shell_state(&r.ui, what);
            r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(60.0, 860.0) });
            let px = settle(gpu, &r);
            assert_eq!(px.len(), (phys.0 * phys.1 * 4) as usize);
            write(&format!("{look}-{what}"), &px);
            if k == 1 {
                flag(&r.ui, surface, true);
                write(&format!("flag-{what}"), &settle(gpu, &r));
            }
            r.ui.hide().ok();
        }
    }
    println!("LOOKS the dialogs' further states: {} frames written", SHELL_STATES.len() * 3);
    // 2. A surface's inks follow its own glass only.
    for (surface, what) in SURFACES {
        let (r, base) = shown(gpu, true, what);
        flag(&r.ui, surface, true);
        let own = settle(gpu, &r);
        write(&format!("own-{surface}"), &own);
        flag(&r.ui, surface, false);
        for (other, _) in SURFACES.iter().filter(|(s, _)| *s != surface) {
            flag(&r.ui, other, true);
        }
        let others = settle(gpu, &r);
        let (n_own, n_others) = (differing(&own, &base), differing(&others, &base));
        println!("LOOKS own {surface}: its own flag changes {n_own} pixels, the other twelve together {n_others}");
        // (The About dialog's words are its card's own; its flag changes its buttons under the pointer only.)
        if n_own == 0 && surface != "abt" {
            failures.push(format!("{surface}: its own flag changed nothing in its frame"));
        }
        if n_others != 0 {
            failures.push(format!("{surface}: another surface's flag changed its frame ({n_others} pixels)"));
        }
        r.ui.hide().ok();
    }
    // 3. The look arrives whole, in one frame: the photo menu open, both ways.
    for to_new in [true, false] {
        let tag = if to_new { "legacy blur to the new glass" } else { "the new glass to legacy blur" };
        // The handlers run, then the look is switched, then the frame.
        let (r, _) = shown(gpu, !to_new, "menu-photo");
        tick();
        r.ui.set_glass_on(to_new);
        let m3 = r.ui.global::<Theme>().get_view_m3();
        let after_handlers = render(gpu, &r);
        check_rows(&r.ui, to_new, &format!("{tag}, the first frame"), &mut failures);
        let settled = settle(gpu, &r);
        r.ui.hide().ok();
        // The look is switched, then the handlers run, then the frame.
        let (r, _) = shown(gpu, !to_new, "menu-photo");
        r.ui.set_glass_on(to_new);
        tick();
        let before_handlers = render(gpu, &r);
        r.ui.hide().ok();
        let (late, from_start) = (differing(&after_handlers, &before_handlers), differing(&settled, &photo_menu[usize::from(to_new)]));
        println!("LOOKS switch, {tag}: the first frame with the handlers run before the switch differs from the one with them run after it in {late} pixels (the view icons' flag in it: {m3}); the settled frame from a window that began in that look in {from_start}");
        write(if to_new { "switch-to-chosen-first" } else { "switch-to-legacy-first" }, &after_handlers);
        if late != 0 {
            println!("LOOKS switch, {tag}: (not the look's) a frame behind through a change handler at {}", where_differing(&after_handlers, &before_handlers));
        }
        if m3 != to_new {
            failures.push(format!("{tag}: before the first frame after the switch `Theme` waits for a change handler (the view icons' flag is {m3})"));
        }
        if from_start != 0 {
            failures.push(format!("{tag}: the settled frame is not the frame of a window that began in that look ({from_start} pixels)"));
        }
    }
    // ...and a dialog with its glass's flag switched with the look.
    {
        let (r, _) = shown(gpu, false, "cf");
        tick();
        r.ui.set_glass_on(true);
        flag(&r.ui, "cf", true);
        let after_handlers = render(gpu, &r);
        let settled = settle(gpu, &r);
        r.ui.hide().ok();
        let (r, _) = shown(gpu, false, "cf");
        r.ui.set_glass_on(true);
        flag(&r.ui, "cf", true);
        tick();
        let before_handlers = render(gpu, &r);
        r.ui.hide().ok();
        let late = differing(&after_handlers, &before_handlers);
        let (from_legacy, from_chosen) = (differing(&settled, &confirm[0]), differing(&settled, &confirm[1]));
        println!("LOOKS switch, the confirmation with its flag: the two first frames differ in {late} pixels (the settled one from legacy blur's in {from_legacy}, from the new glass's without the flag in {from_chosen})");
        write("switch-cf-first", &after_handlers);
        if late != 0 {
            println!("LOOKS switch, the confirmation: (not the look's) a frame behind through a change handler at {}", where_differing(&after_handlers, &before_handlers));
        }
        if from_legacy == 0 || from_chosen == 0 {
            failures.push("the confirmation: the switch with its flag changed nothing".to_string());
        }
    }
    // 4. The window's first frame has the look Rust gave it.
    {
        let r = window(gpu, true);
        let m3 = r.ui.global::<Theme>().get_view_m3();
        open(&r.ui, "menu-photo");
        let _ = render(gpu, &r);
        check_rows(&r.ui, true, "a new window's first frame", &mut failures);
        println!("LOOKS first frame: with nothing run, the view icons' flag is {m3}");
        if !m3 {
            failures.push("a new window's first frame: `Theme` does not answer for the look Rust gave it (the view icons' flag is off)".to_string());
        }
        r.ui.hide().ok();
    }
    failures
}

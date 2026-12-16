//! THE FOLDERS PANEL: THE OWNER'S SHEET'S FRAMES (`FALCON_LOOK_FOLDERS=<folder>`, 29 November 2026). It checks nothing.
//! At 150 %, the real window drawn offscreen over a photo: the panel at rest in a 4K window, after one press on its
//! reveal button and after two, the pointer on a folder beside the open one and on the open folder's own row, its
//! switch live (a list opened from the Library), the panel at rest in legacy blur, and the panel at rest in the smallest
//! window (half of a 1080p screen); and, where the dump has it, the open folder folded by its chevron in both looks.
//!
//! THE ROWS are the app's own: `FALCON_LOOK_FOLDERS_ROWS=<folder>` holds what the real folder facts service gave the
//! real panel for generated folders (`rows-<set>.txt` and each thumbnail, written by
//! `folders_panel::tests::dump_the_panel_for_the_sheet`) and `photo.rgba` + `photo.txt` ("w h"): the photo shown.
//!
//! THE PANEL'S GLASS AND ITS BLOCK are drawn by the Python real glass, so for each shot with the new glass the lane
//! writes `<shot>-open` (the panel's contents on glass that shows nothing: its slot fits and reads nothing, its block's
//! flag on), `<shot>-closed` (the same frame without the panel: what its glass reads), `<shot>-black` and
//! `<shot>-white` (the same contents over an all-black and an all-white photo, from which each content pixel's colour
//! and coverage follow exactly), and `<shot>.txt`: the frame's size, the scale, the panel's rectangle and corner, the
//! tree's block's rectangle and corner, and the top of the content, in real pixels. In legacy blur only `<shot>-open`.

use super::*;
use falcon_ui::{BigGlass, FolderLine, FolderMark, GlassSlot, TreeLine};
use glass_registry::GlassId;
use i_slint_backend_testing::ElementHandle as E;
use slint::{ModelRc, VecModel};
use std::path::Path;

const SCALE: f32 = 1.5;

/// The rows the panel made (`rows-<set>.txt`) and the tree's height.
pub(super) fn rows(dir: &Path, set: &str) -> (Vec<TreeLine>, f32) {
    let text = std::fs::read_to_string(dir.join(format!("rows-{set}.txt"))).expect("the dumped rows");
    let mut out = Vec::new();
    let mut content_h = 0.0;
    for ln in text.lines() {
        let f: Vec<&str> = ln.split('\t').collect();
        let n = |k: usize| f[k].parse::<f32>().expect("a number");
        let i = |k: usize| f[k].parse::<i32>().expect("a whole number");
        let b = |k: usize| f[k] == "1";
        // The columns a later dump added (the fold, the folders icon, pinned, the arrow shown only under the pointer): "0" where an older dump has none.
        let b_or = |k: usize| f.get(k).is_some_and(|v| *v == "1");
        match f[0] {
            "H" => content_h = n(1),
            "R" => {
                let marks: Vec<FolderMark> = f[21]
                    .split(',')
                    .filter(|m| !m.is_empty())
                    .map(|m| {
                        let (at, reject) = m.split_once(':').expect("a mark");
                        FolderMark { at: at.parse().expect("a place"), reject: reject == "1" }
                    })
                    .collect();
                let (w, h) = (f[24].parse::<u32>().expect("a width"), f[25].parse::<u32>().expect("a height"));
                let thumb = if w > 0 {
                    let px = std::fs::read(dir.join(format!("{set}-{}.rgba", out.len()))).expect("a thumbnail");
                    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&px, w, h))
                } else {
                    Image::default()
                };
                out.push(TreeLine {
                    shape: i(1),
                    y: n(2),
                    h: n(3),
                    chevron_x: n(4),
                    thumb_x: n(5),
                    name_x: n(6),
                    wash_x: n(7),
                    count: f[8].into(),
                    marks_known: b(9),
                    folded: b_or(26),
                    pinned: b_or(28),
                    arrow_pointed: b_or(29),
                    words: f[10].into(),
                    line: FolderLine {
                        name: f[11].into(),
                        path: format!("D:\\Photos\\{}", f[11]).into(),
                        open: b(12),
                        readable: b(13),
                        counted: b(14),
                        photos: i(15),
                        folders: i(16),
                        kind: i(17),
                        own: i(18),
                        picks: i(19),
                        rejects: i(20),
                        marks: ModelRc::new(VecModel::from(marks)),
                        cloud: b(22),
                        thumb_valid: b(23),
                        thumb,
                        only_folders: b_or(27),
                    },
                    // This fixture draws rows without handling a folder click.
                    ..Default::default()
                });
            }
            _ => {}
        }
    }
    (out, content_h)
}

pub(super) fn save(out: &Path, name: &str, px: &[u8]) {
    std::fs::write(out.join(format!("{name}.rgba")), px).expect("a frame");
}

/// The panel's slot: its exact rectangle, reading a 4 x 4 part of a canvas that holds nothing (the glass shows nothing).
pub(super) fn slot(r: &Rig) {
    let g = glass_registry::report(&r.ui, GlassId::FoldersPanel).rect;
    let s = if g.w > 0.0 && g.h > 0.0 {
        GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 0, clip_y: 0, clip_w: 4, clip_h: 4, x: g.x, y: g.y, w: g.w, h: g.h, gen: 0 }
    } else {
        GlassSlot::default()
    };
    glass_registry::set_slot(&r.ui, GlassId::FoldersPanel, s);
}

/// Five frames a minute apart (every animation ends), the slot set before each; the last.
pub(super) fn frames(gpu: &Gpu, r: &Rig) -> Vec<u8> {
    let mut px = Vec::new();
    for _ in 0..5 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        slot(r);
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        px = read_rgba(gpu, &r.target);
    }
    px
}

pub(super) fn point(r: &Rig, x: f32, y: f32) {
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
}

/// The photo: the picture a person sees, or an all-`v` ground for the mattes.
pub(super) fn ground(r: &Rig, photo: Option<&Image>, v: u8) {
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

/// One shot: the window's real size, the rows, the look, the switch live or not, the row under the pointer ("" none).
#[allow(clippy::too_many_arguments)]
fn shoot(gpu: &Gpu, out: &Path, name: &str, phys: (u32, u32), photo: &Image, set: &(Vec<TreeLine>, f32), glass: bool, live: bool, hover: &str) {
    let r = rig(gpu, SCALE, phys);
    let ui = &r.ui;
    ui.global::<BigGlass>().set_blocks(ModelRc::new(VecModel::from(vec![falcon_ui::GlassRect::default(); 293])));
    ui.set_motion_ui(false);
    ui.set_glass_on(glass);
    ui.set_glass_big(glass);
    ui.set_glass_under(2);
    ui.set_stage_under_on(false);
    ui.set_film_visible(false);
    ui.set_welcome_open(false);
    // The info panel closed: the rig opens it, and the sheet is about the Folders panel.
    ui.set_info_open(false);
    // The switch live: a list opened from the Library, merged (as the panel's rig test makes it).
    if live {
        ui.set_library_list(true);
        ui.set_list_counter(falcon_ui::LibraryCounter { order: 2, text: "1/40".into(), widest_a: "00/40".into(), widest_b: "88/40".into() });
    }
    ground(&r, Some(photo), 0);
    ui.set_folders_panel_rows(ModelRc::new(VecModel::from(set.0.clone())));
    ui.set_folders_panel_content_h(set.1);
    ui.set_folders_panel_open(true);
    ui.global::<BigGlass>().set_fp(glass);
    r.adapter.window.dispatch_event(WindowEvent::PointerExited);
    let _ = frames(gpu, &r);
    if !hover.is_empty() {
        let row = set.0.iter().find(|t| t.line.name == hover && t.shape != 3).expect("the row under the pointer");
        point(&r, 3.0 + 250.0, ui.get_content_top() + 3.0 + 68.0 + row.y + row.h / 2.0);
    }
    save(out, &format!("{name}-open"), &frames(gpu, &r));
    let g = glass_registry::report(ui, GlassId::FoldersPanel).rect;
    let blk = E::find_by_element_id(ui, "FoldersPanel::fpblock").next().expect("the tree's block");
    let (bp, bs) = (blk.absolute_position(), blk.size());
    let theme = ui.global::<Theme>();
    let size = r.target.size();
    std::fs::write(
        out.join(format!("{name}.txt")),
        format!(
            "{} {} {SCALE} {} {} {} {} {} {} {} {} {} {} {}\n",
            size.width,
            size.height,
            g.x * SCALE,
            g.y * SCALE,
            g.w * SCALE,
            g.h * SCALE,
            theme.get_radius() * SCALE,
            bp.x * SCALE,
            bp.y * SCALE,
            bs.width * SCALE,
            bs.height * SCALE,
            theme.get_radius_ctrl() * SCALE,
            ui.get_content_top() * SCALE,
        ),
    )
    .expect("the places");
    if glass {
        for (tone, v) in [("black", 0u8), ("white", 255u8)] {
            ground(&r, None, v);
            save(out, &format!("{name}-{tone}"), &frames(gpu, &r));
        }
        ground(&r, Some(photo), 0);
        ui.set_folders_panel_open(false);
        r.adapter.window.dispatch_event(WindowEvent::PointerExited);
        save(out, &format!("{name}-closed"), &frames(gpu, &r));
    }
    println!("FOLDERS: {name}: {} x {}, the panel at {} {} {} x {}", size.width, size.height, g.x, g.y, g.w, g.h);
    r.ui.hide().ok();
}

pub fn run(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("the frames' folder");
    let data = std::path::PathBuf::from(std::env::var_os("FALCON_LOOK_FOLDERS_ROWS").expect("FALCON_LOOK_FOLDERS_ROWS: the dumped rows' folder"));
    let t = std::fs::read_to_string(data.join("photo.txt")).expect("the photo's size");
    let v: Vec<u32> = t.split_whitespace().map(|x| x.parse().expect("a size")).collect();
    let photo = Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&std::fs::read(data.join("photo.rgba")).expect("the photo"), v[0], v[1]));
    let (rest, one, two) = (rows(&data, "rest"), rows(&data, "one"), rows(&data, "two"));
    let open = rest.0.iter().find(|t| t.line.open).expect("the open row").line.name.to_string();
    let beside = rest.0.iter().find(|t| !t.line.open && t.shape == 1).expect("a folder beside the open one").line.name.to_string();
    let k4 = (3840, 2160);
    shoot(gpu, out, "rest", k4, &photo, &rest, true, false, "");
    shoot(gpu, out, "one", k4, &photo, &one, true, false, "");
    shoot(gpu, out, "two", k4, &photo, &two, true, false, "");
    // The open folder folded by its chevron (fix21), where the dump has it.
    if data.join("rows-folded.txt").exists() {
        let folded = rows(&data, "folded");
        shoot(gpu, out, "folded", k4, &photo, &folded, true, false, "");
        shoot(gpu, out, "folded-legacy", k4, &photo, &folded, false, false, "");
    }
    shoot(gpu, out, "hover", k4, &photo, &rest, true, false, &beside);
    shoot(gpu, out, "hover-open", k4, &photo, &rest, true, false, &open);
    shoot(gpu, out, "live", k4, &photo, &rest, true, true, "");
    shoot(gpu, out, "legacy", k4, &photo, &rest, false, false, "");
    shoot(gpu, out, "small", (960, 1080), &photo, &rest, true, false, "");
    println!("FOLDERS: frames written to {}", out.display());
}

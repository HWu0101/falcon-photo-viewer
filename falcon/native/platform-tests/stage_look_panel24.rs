//! THE FOLDERS PANEL: WHAT A FOLD COSTS A FRAME (`FALCON_LOOK_PANEL24_COST=<folder>`, 1 December 2026; the owner: "the
//! folding/expanding animations in the folder panel does not feel smooth it feels like there's a strange chunkiness or
//! lag"). It checks nothing. The real window drawn offscreen on the graphics card at the owner's size (4K at 150 %),
//! the Folders panel open over a photo, with the rows the REAL panel held before and after a fold of the open folder
//! on a tree of the owner's shape (`rows-unfolded.txt`, `rows-folded.txt` and their thumbnails in the folder, written
//! by `folders_panel::tests::smooth::measure_a_fold_on_the_owners_shape`).
//!
//! THE FOLD IS DONE TO THE WINDOW AS THE PANEL DOES IT: where the two sets have the same number of rows (the panel's
//! slots: one for each row near the view), only the rows that differ are written, each in its place; where they do
//! not (a panel that holds every row of the tree), the whole list is replaced. Timed: the frame after the fold, the
//! frame after the unfold and a frame in which nothing changed, each from the write of the rows to the graphics card's
//! end of the frame (the device polled to idle), in both looks.

use super::*;
use falcon_ui::{BigGlass, TreeLine};
use slint::{Model, ModelRc, VecModel};
use std::path::Path;
use std::time::Instant;

const SCALE: f32 = 1.5;

/// The rows' lines of a dump (one a row, in the model's order): two rows draw the same when their lines are equal.
fn row_lines(dir: &Path, set: &str) -> Vec<String> {
    let text = std::fs::read_to_string(dir.join(format!("rows-{set}.txt"))).expect("the dumped rows");
    text.lines().filter(|l| l.starts_with("R\t")).map(str::to_owned).collect()
}

fn frame_ms(gpu: &Gpu, r: &Rig, change: impl FnOnce()) -> f64 {
    CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
    slint::platform::update_timers_and_animations();
    stage_look_folders::slot(r);
    let t0 = Instant::now();
    change();
    r.adapter.renderer.render_to_texture(&r.target).expect("render");
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    t0.elapsed().as_secs_f64() * 1e3
}

pub fn run(gpu: &Gpu, data: &Path) {
    let sets = [stage_look_folders::rows(data, "unfolded"), stage_look_folders::rows(data, "folded")];
    let lines = [row_lines(data, "unfolded"), row_lines(data, "folded")];
    let slots = sets[0].0.len() == sets[1].0.len();
    let differing = if slots { lines[0].iter().zip(&lines[1]).filter(|(a, b)| a != b).count() } else { 0 };
    println!(
        "PANEL24-COST: the window holds {} rows unfolded and {} folded: {}",
        sets[0].0.len(),
        sets[1].0.len(),
        if slots { format!("a fold writes the {differing} rows that differ") } else { "a fold replaces the whole list".to_owned() }
    );
    for glass in [true, false] {
        let r = rig(gpu, SCALE, (3840, 2160));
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
        let model = std::rc::Rc::new(VecModel::from(sets[0].0.clone()));
        ui.set_folders_panel_rows(ModelRc::from(model.clone()));
        ui.set_folders_panel_content_h(sets[0].1);
        ui.set_folders_panel_open(true);
        ui.global::<BigGlass>().set_fp(glass);
        r.adapter.window.dispatch_event(WindowEvent::PointerExited);
        let _ = stage_look_folders::frames(gpu, &r);
        // The open folder's row in view, as the panel brings it (the tree's view is the list under the search field).
        let view_h = ui.get_folders_panel_view_h();
        if let Some(open) = sets[0].0.iter().find(|t| t.line.open) {
            ui.set_folders_panel_scroll(-(open.y - (view_h - open.h) / 2.0).min(sets[0].1 - view_h).max(0.0));
        }
        let _ = stage_look_folders::frames(gpu, &r);
        let mut still: Vec<f64> = (0..12).map(|_| frame_ms(gpu, &r, || {})).collect();
        still.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let (mut fold, mut unfold, mut after) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..4 {
            for to in [1usize, 0] {
                let ms = frame_ms(gpu, &r, || {
                    if slots {
                        for (i, line) in sets[to].0.iter().enumerate() {
                            if lines[0][i] != lines[1][i] {
                                model.set_row_data(i, line.clone());
                            }
                        }
                    } else {
                        model.set_vec(sets[to].0.clone());
                    }
                    ui.set_folders_panel_content_h(sets[to].1);
                });
                if to == 1 { fold.push(ms) } else { unfold.push(ms) }
                after.push(frame_ms(gpu, &r, || {}));
            }
        }
        let list = |v: &[f64]| v.iter().map(|t| format!("{t:.2}")).collect::<Vec<_>>().join(" ");
        println!(
            "PANEL24-COST 3840x2160@1.5, {}: a frame with nothing changed {:.2} ms (median of 12, the worst {:.2}); the frame after a fold, ms: {}; after an unfold: {}; the frame after those: {}",
            if glass { "the new glass" } else { "legacy blur" },
            still[still.len() / 2],
            still[still.len() - 1],
            list(&fold),
            list(&unfold),
            list(&after),
        );
        r.ui.hide().ok();
    }
}

// ---------------------------------------------------------------------------------------------------------------
// THE SHEET'S FRAMES (`FALCON_LOOK_PANEL24_SHEET=<folder>`, with `FALCON_LOOK_PANEL24_ROWS=<the dumps' folder>` and
// `FALCON_LOOK_PANEL24_SCENES=before|after`). It checks nothing. The real window at 4K, 150 %, drawn offscreen over a
// photo, the Folders panel open with the rows the real panel made for generated folders
// (`folders_panel::tests::dump_the_panel_for_the_sheet`: sets `rest` and `tail`;
// `folders_panel::tests::arrows::dump_the_arrows_for_the_sheet`: set `arrows`). Each shot writes the frames the Python
// real glass needs, as `stage_look_goto.rs` names them (`<shot>-open`, `-closed`, `-black`, `-white`, `<shot>.txt`).
// `before` holds only what the commit before this work can draw (the pinned list with the pointer on a pinned row, the
// open row's two view buttons in the photo view and in the Library); `after` the same and the arrows.

/// What a shot sets up besides the rows.
#[derive(Clone, Copy, PartialEq)]
enum View {
    /// The photo view on the open folder's photos.
    Photo,
    /// The Library.
    Library,
}

/// One shot: the tree's rows, the pinned list under them (or none), which view shows, and the pointer's place in the
/// panel (x from the panel's left edge, y from the tree's top) or none.
#[allow(clippy::too_many_arguments)]
fn sheet_shot(gpu: &Gpu, out: &Path, name: &str, photo: &Image, tree: &(Vec<TreeLine>, f32), found: Option<&stage_look_goto::Find>, view: View, glass: bool, pointer: Option<(f32, f32)>) {
    use glass_registry::GlassId;
    use i_slint_backend_testing::ElementHandle as E;
    let r = rig(gpu, SCALE, (3840, 2160));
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
    stage_look_folders::ground(&r, Some(photo), 0);
    ui.set_count_all(285);
    ui.set_folders_panel_rows(ModelRc::new(VecModel::from(tree.0.clone())));
    ui.set_folders_panel_content_h(tree.1);
    if let Some(f) = found {
        ui.set_folders_find_view(f.view);
        ui.set_folders_find_rows(ModelRc::new(VecModel::from(f.rows.clone())));
        ui.set_folders_find_content_h(f.content_h);
        ui.set_folders_find_lit(f.lit);
        ui.set_folders_find_text(f.text.as_str().into());
    }
    if view == View::Library {
        ui.set_library_view(true);
    }
    ui.set_folders_panel_open(true);
    ui.global::<BigGlass>().set_fp(glass);
    r.adapter.window.dispatch_event(WindowEvent::PointerExited);
    let _ = stage_look_folders::frames(gpu, &r);
    if let Some((x, y)) = pointer {
        stage_look_folders::point(&r, 3.0 + x, ui.get_content_top() + 3.0 + 68.0 + 48.0 + y);
    }
    stage_look_folders::save(out, &format!("{name}-open"), &stage_look_folders::frames(gpu, &r));
    let g = glass_registry::report(ui, GlassId::FoldersPanel).rect;
    let place = |id: &str| {
        let e = E::find_by_element_id(ui, id).next().unwrap_or_else(|| panic!("{id}"));
        let (p, s) = (e.absolute_position(), e.size());
        (p.x * SCALE, p.y * SCALE, s.width * SCALE, s.height * SCALE)
    };
    let blk = place("FoldersPanel::fpblock");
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
            blk.0,
            blk.1,
            blk.2,
            blk.3,
            theme.get_radius_ctrl() * SCALE,
            ui.get_content_top() * SCALE,
        ),
    )
    .expect("the places");
    if glass {
        for (tone, v) in [("black", 0u8), ("white", 255u8)] {
            stage_look_folders::ground(&r, None, v);
            stage_look_folders::save(out, &format!("{name}-{tone}"), &stage_look_folders::frames(gpu, &r));
        }
        stage_look_folders::ground(&r, Some(photo), 0);
        ui.set_folders_panel_open(false);
        r.adapter.window.dispatch_event(WindowEvent::PointerExited);
        stage_look_folders::save(out, &format!("{name}-closed"), &stage_look_folders::frames(gpu, &r));
    }
    println!("PANEL24-SHEET: {name}: {} x {}, the panel at {} {} {} x {}", size.width, size.height, g.x, g.y, g.w, g.h);
    r.ui.hide().ok();
}

/// The rows as the commit before drew a folder with no photo of its own inside the open folder: a name-only row, 32
/// px, its name where the thumbnail stands now; the rows under it move up by the difference.
fn name_only_before(set: &(Vec<TreeLine>, f32)) -> (Vec<TreeLine>, f32) {
    let open_x = set.0.iter().find(|t| t.line.open).map_or(0.0, |t| t.thumb_x);
    let mut order: Vec<usize> = (0..set.0.len()).collect();
    order.sort_by(|a, b| set.0[*a].y.total_cmp(&set.0[*b].y));
    let mut rows = set.0.clone();
    let mut up = 0.0;
    for i in order {
        let t = &mut rows[i];
        t.y -= up;
        if t.shape == 1 && !t.line.open && !t.line.thumb_valid && t.line.photos == 0 && t.thumb_x > open_x {
            up += t.h - 32.0;
            t.shape = 0;
            t.h = 32.0;
            t.name_x = t.thumb_x;
            t.thumb_x = -1.0;
            t.chevron_x = -1.0;
        }
    }
    (rows, set.1 - up)
}

pub fn sheet(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("the frames' folder");
    let data = std::path::PathBuf::from(std::env::var_os("FALCON_LOOK_PANEL24_ROWS").expect("FALCON_LOOK_PANEL24_ROWS: the dumped rows' folder"));
    let after = std::env::var_os("FALCON_LOOK_PANEL24_SCENES").is_some_and(|v| v == "after");
    let t = std::fs::read_to_string(data.join("photo.txt")).expect("the photo's size");
    let v: Vec<u32> = t.split_whitespace().map(|x| x.parse().expect("a size")).collect();
    let photo = Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&std::fs::read(data.join("photo.rgba")).expect("the photo"), v[0], v[1]));
    let (tree, tail) = (stage_look_folders::rows(&data, "tail"), stage_look_goto::find(&data, "tail"));
    let pinned = tail.rows.iter().find(|f| f.shape == 0).expect("a pinned folder's row");
    let on_pinned = Some((250.0, pinned.y + pinned.h / 2.0));
    sheet_shot(gpu, out, "pin", &photo, &tree, Some(&tail), View::Photo, true, on_pinned);
    sheet_shot(gpu, out, "pin-legacy", &photo, &tree, Some(&tail), View::Photo, false, on_pinned);
    sheet_shot(gpu, out, "photo", &photo, &tree, Some(&tail), View::Photo, true, None);
    sheet_shot(gpu, out, "library", &photo, &tree, Some(&tail), View::Library, true, None);
    if after {
        let arrows = stage_look_folders::rows(&data, "arrows");
        let folded = arrows.0.iter().find(|t| t.line.name == "102CANON").expect("the folded folder beside");
        let y = folded.y + folded.h / 2.0;
        sheet_shot(gpu, out, "arrows", &photo, &arrows, None, View::Photo, true, None);
        sheet_shot(gpu, out, "arrows-row", &photo, &arrows, None, View::Photo, true, Some((folded.name_x + 60.0, y)));
        sheet_shot(gpu, out, "arrows-on", &photo, &arrows, None, View::Photo, true, Some((folded.chevron_x + 7.0, y)));
        sheet_shot(gpu, out, "arrows-legacy", &photo, &arrows, None, View::Photo, false, Some((folded.chevron_x + 7.0, y)));
        sheet_shot(gpu, out, "nophoto-before", &photo, &name_only_before(&arrows), None, View::Photo, true, None);
    }
    println!("PANEL24-SHEET: frames written to {}", out.display());
}

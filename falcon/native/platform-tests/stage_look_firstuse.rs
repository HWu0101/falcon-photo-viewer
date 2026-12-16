//! LAG4 (1 December 2026; the owner's report of a lag when "opening the folder dropdown the first time"): WHAT THE DRAWING
//! LIBRARY MAKES IN A SURFACE'S FIRST PICTURE (`FALCON_LOOK_FIRSTUSE=legacy` or `=glass`). The REAL main window drawn
//! offscreen by the patched renderer in a 4K window at 150 % (the owner's size), generated pictures only, ONE window and
//! so one renderer for the whole run, as a session has. Each surface is opened once, in turn: every list-like menu, the
//! title bar's folder menu, each big panel, a hovered thumbnail and button (their shadows), the Library, a front page of
//! folder cards, the export sheet and the other dialogs. For each it prints, for the surface's FIRST picture, for the
//! pictures of its opening motion after it, and for its closing: the pipelines the renderer compiled inside those
//! pictures (FemtoVG compiles a pipeline the first time a kind of draw is met, `vendor/femtovg/FALCON-CHANGES.md`), the
//! time those compiles took, and the first picture's time on the drawing thread. At the end: every key compiled, in order.
//!
//! `FALCON_LOOK_FIRSTUSE_WARM=1`: the app's list of pipelines (`src/first_use/keys.rs`, the one `first_use` prepares
//! once the first photo is on screen) is prepared after the window's first picture and waited for, as a
//! session left alone for a moment has it; then the same walk. THE ROW: after it, no picture of any surface compiles a
//! pipeline (the run fails naming the surface and the key: a new kind of draw in the interface needs its key in that
//! list). Its falsifier, seen red: `FALCON_LOOK_FIRSTUSE_SKIP=<n>` leaves the list's `n`th key out.
//! `FALCON_LOOK_FIRSTUSE_WARM=late`: the job is made and NOT run, as when the person is faster than the worker: the
//! walk's pictures all come and compile what they need themselves, each key leaving the job's list; then the job runs.
//! THE ROW: every key was compiled once (by a picture or by the job, never by both; a picture that compiles a key
//! which is not on the list fails it too), and Settings opened again after
//! the job draws the picture it drew before it. Its falsifier, seen red: `warm.rs` `Shared::claim` leaving a key a
//! draw compiled on the job's list.
//!
//! No glass is planned here (that is `glass_trial.rs`, the app's): with the new glass chosen a surface is drawn in the
//! look it has before its glass is drawn, and its glass picture is an ordinary image to the drawing library.

use super::*;
use i_slint_renderer_femtovg::femtovg::renderer::WGPURenderer;
#[path = "../src/first_use/keys.rs"]
mod first_use_keys;
use slint::{ModelRc, VecModel};
use std::time::Instant;

const SCALE: f32 = 1.5;
const PHYS: (u32, u32) = (3840, 2160);

/// What the renderer has compiled inside pictures so far: (pipelines, nanoseconds).
fn compiled() -> (u64, u64) {
    (WGPURenderer::pipelines_compiled(), WGPURenderer::pipeline_compile_nanos())
}

/// One picture: (pipelines compiled in it, their time in ms, the picture's time on the drawing thread in ms).
fn shot(r: &Rig) -> (u64, f64, f64) {
    let (n0, t0) = compiled();
    let started = Instant::now();
    r.adapter.renderer.render_to_texture(&r.target).expect("render");
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let (n1, t1) = compiled();
    (n1 - n0, (t1 - t0) as f64 / 1e6, ms)
}

/// What the event loop runs before a redraw, one frame of the production timer (16 ms) on.
fn tick() {
    CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
    slint::platform::update_timers_and_animations();
}

/// The pictures of a motion after its first: 40 frames 16 ms apart (640 ms: longer than any opening or closing), then
/// one a minute later (everything at rest). Returns (pipelines, their ms, the slowest picture's ms).
fn motion(r: &Rig) -> (u64, f64, f64) {
    let mut sum = (0, 0.0, 0.0f64);
    for k in 0..41 {
        if k == 40 {
            CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
            slint::platform::update_timers_and_animations();
        } else {
            tick();
        }
        let (n, c, ms) = shot(r);
        sum = (sum.0 + n, sum.1 + c, sum.2.max(ms));
    }
    sum
}

fn point(r: &Rig, x: f32, y: f32) {
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
}

/// The Folders panel's rows: a parent, the open folder and three beside it (what the panel draws for each kind of row).
fn tree_rows() -> (Vec<falcon_ui::TreeLine>, f32) {
    let names = ["2026", "2026-10-24 Harbour", "2026-10-25 Hills", "2026-10-31 Market", "2026-11-02 Coast"];
    let rows: Vec<falcon_ui::TreeLine> = names
        .iter()
        .enumerate()
        .map(|(n, name)| falcon_ui::TreeLine {
            line: falcon_ui::FolderLine {
                name: (*name).into(),
                path: format!("D:\\Photos\\{name}").into(),
                open: n == 1,
                readable: true,
                counted: true,
                photos: 120 + n as i32,
                kind: 3,
                thumb: super::picture(96, 64, 40 + n as u32),
                thumb_valid: true,
                ..Default::default()
            },
            shape: if n == 0 { 0 } else { 1 },
            y: n as f32 * 44.0,
            h: 44.0,
            chevron_x: 6.0,
            thumb_x: 26.0,
            name_x: 80.0,
            count: format!("{}", 120 + n).into(),
            marks_known: true,
            ..Default::default()
        })
        .collect();
    let h = rows.len() as f32 * 44.0;
    (rows, h)
}

/// A year's front page: twelve cards.
fn front_cards() -> Vec<falcon_ui::FrontCard> {
    (0..12)
        .map(|n| falcon_ui::FrontCard {
            line: falcon_ui::FolderLine { name: format!("2026-10-{:02} Day", n + 1).into(), readable: true, counted: true, photos: 200 + n, kind: 3, ..Default::default() },
            at: falcon_ui::FrontRect { x: (n % 4) as f32 * 300.0, y: (n / 4) as f32 * 260.0, w: 280.0, h: 240.0 },
            look: 0,
            count: format!("{} photos", 200 + n).into(),
            covers: ModelRc::new(VecModel::from(vec![falcon_ui::FrontCover {
                at: falcon_ui::FrontRect { x: 0.0, y: 0.0, w: 280.0, h: 180.0 },
                state: 1,
                picture: super::picture(280, 180, 70 + n as u32),
            }])),
            bar_y: 200.0,
            button_y: 210.0,
            ..Default::default()
        })
        .collect()
}

/// (name, open, close): one surface opened once and closed again.
type Surface = (&'static str, Box<dyn Fn(&Rig)>, Box<dyn Fn(&Rig)>);

fn surfaces(gpu: &Gpu) -> Vec<Surface> {
    let s = |name: &'static str, open: Box<dyn Fn(&Rig)>, close: Box<dyn Fn(&Rig)>| (name, open, close);
    let looks = |name: &'static str, close: fn(&MainWindow)| -> Surface {
        s(name, Box::new(move |r| stage_look_looks::open(&r.ui, name)), Box::new(move |r| close(&r.ui)))
    };
    let roll_tex = {
        let px: Vec<u8> = (0..1024u32 * 512).flat_map(|i| [(i % 251) as u8, (i % 127) as u8, 90, 255]).collect();
        let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("firstuse roll picture"),
            size: wgpu::Extent3d { width: 1024, height: 512, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        gpu.queue.write_texture(tex.as_image_copy(), &px, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(1024 * 4), rows_per_image: None }, wgpu::Extent3d { width: 1024, height: 512, depth_or_array_layers: 1 });
        tex
    };
    vec![
        // The pointer over things that lift or light: a filmstrip thumbnail, a title bar button, a grid thumbnail.
        s("hover a filmstrip thumbnail", Box::new(|r| { let h = r.ui.window().size().height as f32 / SCALE; point(r, PHYS.0 as f32 / SCALE / 2.0, h - 60.0) }), Box::new(|r| r.adapter.window.dispatch_event(WindowEvent::PointerExited))),
        s("hover a title bar button", Box::new(|r| point(r, PHYS.0 as f32 / SCALE - 200.0, 20.0)), Box::new(|r| r.adapter.window.dispatch_event(WindowEvent::PointerExited))),
        s("the grid dock", Box::new(|r| r.ui.set_grid_open(true)), Box::new(|_| {})),
        s("hover a grid thumbnail", Box::new(|r| point(r, 80.0, 200.0)), Box::new(|r| { r.adapter.window.dispatch_event(WindowEvent::PointerExited); r.ui.set_grid_open(false) })),
        s("the EXIF panel", Box::new(|r| r.ui.set_info_open(true)), Box::new(|r| r.ui.set_info_open(false))),
        looks("menu-photo", |ui| crate::photo_menu::set_open(ui, false, false)),
        looks("menu-review", |ui| crate::photo_menu::set_open(ui, true, false)),
        looks("menu-sort", |ui| ui.set_sort_open(false)),
        s("the title bar's folder menu", Box::new(|r| r.ui.set_row_menu_open(true)), Box::new(|r| r.ui.set_row_menu_open(false))),
        looks("panel-set", |_| {}),
        s("menu-language (Settings open)", Box::new(|r| r.ui.set_language_menu_open(true)), Box::new(|r| { r.ui.set_language_menu_open(false); r.ui.set_settings_open(false) })),
        looks("panel-sel", |ui| ui.set_sel_open(false)),
        looks("panel-ev", |ui| ui.set_notif_open(false)),
        s(
            "the Folders panel",
            Box::new(|r| {
                let (rows, h) = tree_rows();
                r.ui.set_folders_panel_rows(ModelRc::new(VecModel::from(rows)));
                r.ui.set_folders_panel_content_h(h);
                r.ui.set_folders_panel_open(true);
            }),
            Box::new(|r| r.ui.set_folders_panel_open(false)),
        ),
        looks("exp-list", |ui| ui.set_export_open(false)),
        looks("exp-editor", |ui| ui.set_export_open(false)),
        looks("font", |ui| ui.set_wm_font_open(false)),
        looks("cf", |ui| ui.set_confirm_kind(0)),
        looks("rot", |ui| ui.set_rot_reminder_open(false)),
        looks("wel", |ui| ui.set_welcome_open(false)),
        looks("abt", |ui| ui.set_about_open(false)),
        s(
            "the Library",
            Box::new(move |r| {
                r.ui.set_library_view(true);
                r.ui.set_roll_levels_ready(4);
                r.ui.set_roll_picture(Image::try_from(roll_tex.clone()).expect("the Library's texture"));
            }),
            Box::new(|_| {}),
        ),
        s("the Library's Timeline", Box::new(|r| { r.ui.set_roll_timeline(true); r.ui.set_roll_timeline_level(1) }), Box::new(|r| { r.ui.set_roll_timeline(false); r.ui.set_library_view(false) })),
        s(
            "a front page of folder cards",
            Box::new(|r| {
                r.ui.set_empty_state(true);
                r.ui.set_count_all(0);
                r.ui.set_film_visible(false);
                r.ui.set_front_page_folder("D:\\Photos\\2026".into());
                r.ui.set_front_page_name("2026".into());
                r.ui.set_front_detail("12 folders".into());
                r.ui.set_front_content_h(3.0 * 260.0);
                r.ui.set_front_grid_x(40.0);
                r.ui.set_front_grid_w(1200.0);
                r.ui.set_front_cards(ModelRc::new(VecModel::from(front_cards())));
            }),
            Box::new(|r| {
                r.ui.set_front_page_folder("".into());
                r.ui.set_empty_state(false);
                r.ui.set_count_all(60);
                r.ui.set_film_visible(true);
            }),
        ),
    ]
}

pub fn run(gpu: &Gpu, look: &str) -> Vec<String> {
    let glass = match look {
        "glass" => true,
        "legacy" => false,
        _ => panic!("FALCON_LOOK_FIRSTUSE is `legacy` or `glass`"),
    };
    let mut failures = Vec::new();
    let warm = std::env::var("FALCON_LOOK_FIRSTUSE_WARM").ok();
    let r = stage_look_looks::window_at(gpu, glass, SCALE, PHYS);
    let (n, c, ms) = shot(&r);
    println!("FIRSTUSE {look} | the window's first picture | first: pipelines={n} compile_ms={c:.2} picture_ms={ms:.2}");
    // The app's list, prepared after the first picture (`first_use::after_picture`), here on this thread.
    let mut late = None;
    if let Some(mode) = warm.as_deref() {
        let skip: Option<usize> = std::env::var("FALCON_LOOK_FIRSTUSE_SKIP").ok().map(|n| n.parse().expect("FALCON_LOOK_FIRSTUSE_SKIP is a number"));
        let keys: Vec<_> = first_use_keys::PIPELINES.iter().enumerate().filter(|(i, _)| Some(*i) != skip).map(|(_, k)| *k).collect();
        let job = i_slint_renderer_femtovg::backdrop::warm_pipelines(r.ui.window(), &keys).expect("the window drew a picture and the list holds keys it has not compiled");
        let left = job.left();
        match mode {
            "1" => {
                let started = Instant::now();
                job.run();
                println!(
                    "FIRSTUSE {look} | the list prepared | {left} of {} keys were not compiled by the first picture; prepared in {:.2} ms off the pictures ({} pipelines, {:.2} ms of compiling)",
                    keys.len(),
                    started.elapsed().as_secs_f64() * 1000.0,
                    WGPURenderer::pipelines_prepared(),
                    WGPURenderer::pipeline_prepare_nanos() as f64 / 1e6,
                );
            }
            "late" => late = Some((job, left, WGPURenderer::pipelines_compiled())),
            _ => panic!("FALCON_LOOK_FIRSTUSE_WARM is `1` or `late`"),
        }
    }
    let prepared = warm.as_deref() == Some("1");
    let (n, c, ms) = motion(&r);
    println!("FIRSTUSE {look} | the window at rest | pipelines={n} compile_ms={c:.2} slowest_picture_ms={ms:.2}");
    let mut seen = WGPURenderer::pipelines_compiled_keys(0).len();
    if prepared && n != 0 {
        failures.push(format!("{look}: the window at rest compiled {n} pipelines after the list was prepared"));
    }
    let mut settings = None;
    for (name, open, close) in surfaces(gpu) {
        open(&r);
        tick();
        let first = shot(&r);
        let opening = motion(&r);
        if name == "panel-set" {
            settings = Some(read_rgba(gpu, &r.target));
        }
        close(&r);
        tick();
        let closing_first = shot(&r);
        let closing = motion(&r);
        println!(
            "FIRSTUSE {look} | {name} | first: pipelines={} compile_ms={:.2} picture_ms={:.2} | opening after it: pipelines={} compile_ms={:.2} slowest_picture_ms={:.2} | closing: pipelines={} compile_ms={:.2} slowest_picture_ms={:.2}",
            first.0,
            first.1,
            first.2,
            opening.0,
            opening.1,
            opening.2,
            closing_first.0 + closing.0,
            closing_first.1 + closing.1,
            closing_first.2.max(closing.2),
        );
        let keys = WGPURenderer::pipelines_compiled_keys(seen);
        for k in &keys {
            println!("FIRSTUSE {look} |   key: {k}");
        }
        seen += keys.len();
        if prepared {
            for k in &keys {
                failures.push(format!("{look}: {name} compiled a pipeline inside a picture after the list was prepared (its key is missing from `src/first_use/keys.rs`): {k}"));
            }
        }
    }
    // The person was faster than the worker: every picture above came and compiled what it needed. Now the job runs.
    if let Some((job, at_start, compiled_then)) = late {
        let by_pictures = WGPURenderer::pipelines_compiled() - compiled_then;
        let left = job.left();
        job.run();
        let (by_job, raced) = (WGPURenderer::pipelines_prepared(), WGPURenderer::pipelines_raced());
        println!("FIRSTUSE {look} | late | the job listed {at_start} keys; the pictures compiled {by_pictures} themselves; {left} were left for the job, which compiled {by_job}; compiled by both {raced}");
        if by_pictures == 0 {
            failures.push(format!("{look}: late: no picture compiled a key of the list (the walk shows nothing)"));
        }
        if by_pictures + by_job != at_start as u64 || left as u64 != by_job || raced != 0 {
            failures.push(format!("{look}: late: {at_start} keys listed, {by_pictures} compiled by pictures and {by_job} by the job ({left} left on its list, {raced} by both): a key was compiled twice or not at all, or a picture compiled a key that is not on the list (the keys are printed under their surfaces: a new one goes into `src/first_use/keys.rs`)"));
        }
        // Settings again, with every pipeline now in the cache (the job's and the pictures'): the same picture.
        let (_, open, close) = surfaces(gpu).into_iter().find(|s| s.0 == "panel-set").expect("Settings is in the walk");
        open(&r);
        tick();
        let first = shot(&r);
        let opening = motion(&r);
        if first.0 + opening.0 != 0 {
            failures.push(format!("{look}: late: Settings compiled {} pipelines after the job had run", first.0 + opening.0));
        }
        if settings.as_ref() != Some(&read_rgba(gpu, &r.target)) {
            failures.push(format!("{look}: late: Settings opened after the job is not the picture it was when it compiled its own pipelines"));
        }
        close(&r);
        tick();
        shot(&r);
        motion(&r);
    }
    let all = WGPURenderer::pipelines_compiled_keys(0);
    println!("FIRSTUSE {look} | total: {} pipelines compiled inside pictures, {:.2} ms", all.len(), WGPURenderer::pipeline_compile_nanos() as f64 / 1e6);
    for k in &all {
        println!("FIRSTUSE-KEY {look} | {k}");
    }
    r.ui.hide().ok();
    failures
}

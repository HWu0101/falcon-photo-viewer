//! B4 (19 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-B4-step6-drawing.md`): the Library in
//! Timeline, pictures only (`FALCON_LOOK_TIMELINE=<folder>`). The REAL main window drawn offscreen by the patched renderer
//! with the Library shown: a roll picture of generated photos drawn by the roll's own GPU pass with the app's badge page
//! (`roll_badges.rs`), laid out as two days of Days with their headings (placed as Rust places them: whole real pixels of
//! the picture), one tile on its file date (the "File date" mark) and one only in the cloud (the empty tile with the
//! cloud glyph). Frames, each with the bottom bar in Timeline:
//! - `days`: Days chosen, with the headings; `all`: All photos chosen, no headings; `folder`: Folder, as before;
//! - `ready`: the pointer on Days (All photos chosen); `held`: the pointer on Months (held);
//! - `note`: the note "Putting the dates in order…"; `note-tip`: the same with the pointer on the size switch's Medium
//!   step, so the app's own tooltip stands beside it; `line`: the reading line; `line-cloud`: with its second text;
//!   `both`: the note and the line together.
//!   The new glass at 100 % and 150 %, legacy blur at 100 %. The rig's clock moves a minute between draws, so each frame
//!   is an end state (the note's tooltip wait has passed). Each frame is written to the folder as raw RGBA
//!   (`<name>.rgba`, with `<name>.size`: the device width and height, then in device pixels x, y, w, h each: the bar, the
//!   levels (zeros when not shown), the note, the reading line, the tiles' place of the second day's first row) for the
//!   main session to look at; it checks nothing. Generated pictures only.

use super::stage_look_edge::EdgeRun;
use super::*;
use falcon_gpu::roll::{Instance, RollRenderer, Style, Tier};
use falcon_gpu::roll_pages::{PageStore, PhotoKey};
use falcon_ui::RollHead;
use i_slint_backend_testing::ElementHandle as E;
use slint::{ModelRc, VecModel};
use std::path::Path;

#[path = "../src/roll_badges.rs"]
mod production;

const COLS: usize = 7;
/// Tiles in each of the two days (the second runs under the bar, so the note and the line stand over tiles).
const DAY: [usize; 2] = [14, 35];
const LINE: &str = "Reading dates: 18400 of about 240000 · a few minutes";
const CLOUD: &str = "38 only in the cloud stay on their file date";

fn device_box(e: Option<E>, scale: f32) -> [f32; 4] {
    e.map_or([0.0; 4], |e| {
        let (p, s) = (e.absolute_position(), e.size());
        [(p.x * scale).round(), (p.y * scale).round(), (s.width * scale).round(), (s.height * scale).round()]
    })
}

fn sheet(gpu: &Gpu, look: &str, scale: f32, glass: bool, folder: &Path) {
    let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
    let r = rig(gpu, scale, phys);
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    if glass {
        edge.attach(&r.ui);
    }
    r.ui.set_motion_ui(false);
    r.ui.set_library_view(true);
    let state = State { name: "timeline", film: false, ..BASE };
    let _ = r.draw_with(gpu, &state, glass.then_some((&edge, true)));
    let image = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the Library's picture");
    let size = image.size();
    let device = [(size.width * scale).round() as u32, (size.height * scale).round() as u32];
    let reach = r.ui.get_under_top();
    let glyphs = production::make(&r.ui, &gpu.instance, &gpu.device, &gpu.queue, scale, production::Palette::theme(&r.ui))
        .expect("the app's badge page");
    let mut pass = RollRenderer::new(&gpu.device);
    let n = DAY[0] + DAY[1];
    let mut store = PageStore::new(&gpu.device, Tier::Medium, n as u32).expect("picture pages");
    let keys: Vec<_> = (0..n as u32).map(|i| (PhotoKey { folder: 0, row: i }, u64::from(i))).collect();
    store.slots.set_view(&keys);
    let (cw, ch, pitch_x, pitch_y) = (154.0f32, 102.0f32, 162.0f32, 110.0f32);
    // Picture coordinates (app px from the picture's top, which is `reach` above the roll's): each day a 24 px
    // heading line, then its rows; 16 px before the next day's heading.
    let head1 = reach + 8.0;
    let rows1 = DAY[0].div_ceil(COLS) as f32;
    let head2 = head1 + 24.0 + rows1 * pitch_y - 8.0 + 16.0;
    let place = |i: usize| {
        let (k, top) = if i < DAY[0] { (i, head1) } else { (i - DAY[0], head2) };
        (12.0 + (k % COLS) as f32 * pitch_x, top + 24.0 + (k / COLS) as f32 * pitch_y)
    };
    // The second day's third tile is on its file date, its fifth only in the cloud.
    let (file_date, cloud_only) = (DAY[0] + 2, DAY[0] + 4);
    let mut instances = Vec::new();
    #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
    for i in 0..n {
        let (x, y) = place(i);
        let cell = [(x * scale).round(), (y * scale).round(), (cw * scale).round(), (ch * scale).round()];
        if i == cloud_only {
            instances.push(Instance { cell, date_state: 2, tier: Tier::Medium as u32, ..Default::default() });
            continue;
        }
        let reservation = store.slots.reserve(keys[i].0, keys[i].1).expect("picture slot");
        let photo = super::picture(128, 85, i as u32 + 70).to_rgba8().expect("generated photo");
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: store.texture(),
                mip_level: 0,
                origin: store.spec.origin(reservation.index),
                aspect: wgpu::TextureAspect::All,
            },
            photo.as_bytes(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(128 * 4), rows_per_image: Some(85) },
            wgpu::Extent3d { width: 128, height: 85, depth_or_array_layers: 1 },
        );
        instances.push(Instance {
            cell,
            photo: [0.0, 0.0, cell[2], cell[3]],
            uv: store.image_uv(reservation, [128, 85]).expect("photo UV"),
            layer: store.spec.origin(reservation.index).z,
            state: 2,
            date_state: u32::from(i == file_date),
            tier: Tier::Medium as u32,
            ..Default::default()
        });
    }
    let pages = pass.bind_pages_with_glyphs(store.view(), &glyphs);
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    let style = Style {
        scale,
        cell_fill: if glass { [0.0, 0.0, 0.0, 0.32] } else { [20.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0, 1.0] },
        ..Style::default()
    };
    let target = pass
        .encode(&gpu.queue, &mut enc, device, style, &instances, [None, Some(&pages), None, None])
        .expect("the roll's picture")
        .clone();
    gpu.queue.submit([enc.finish()]);
    r.ui.set_roll_picture(Image::try_from(target).expect("the Library's texture"));
    // The day headings, as `roll_headings::place` hands them over: the tiles' left edge and width, the tops, in real
    // pixels of the picture; the name only for the day still being read, the detail for the settled one.
    let heads = |on: bool| {
        if !on {
            r.ui.set_roll_heads(ModelRc::default());
            r.ui.set_roll_head_tops(ModelRc::default());
            return;
        }
        let (x, w) = ((12.0 * scale).round() as i32, ((COLS as f32 * pitch_x - 8.0) * scale).round() as i32);
        r.ui.set_roll_heads(ModelRc::new(VecModel::from(vec![
            RollHead { name: "Saturday 24 October".into(), detail: "Harbour · 14 photos · 06:12 – 18:31".into(), x, w, ..Default::default() },
            RollHead { name: "Sunday 25 October".into(), detail: "".into(), x, w, ..Default::default() },
        ])));
        r.ui.set_roll_head_tops(ModelRc::new(VecModel::from(vec![(head1 * scale).round() as i32, (head2 * scale).round() as i32])));
    };
    let rest = |x: f32, y: f32| r.ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
    let bar_place = || {
        let b = E::find_by_element_id(&r.ui, "RollStage::bottombar").next().expect("the bar");
        (b.absolute_position(), b.size())
    };
    let level_mid = |c: usize| {
        let t = E::find_by_element_id(&r.ui, "LibraryBottomBar::levels").next().expect("the levels");
        let (p, s) = (t.absolute_position(), t.size());
        (p.x + s.width * (2.0 * c as f32 + 1.0) / 8.0, p.y + s.height / 2.0)
    };
    let frame = |name: &str| {
        let pixels = if glass {
            let _ = r.draw_with(gpu, &state, Some((&edge, true)));
            super::stage_look_c2::settle(gpu, &r, &edge)
        } else {
            r.draw(gpu, &state)
        };
        let by = |id: &str| device_box(E::find_by_element_id(&r.ui, id).next(), scale);
        let (x, y) = place(DAY[0]);
        let row = [(x * scale).round(), ((y - reach) * scale).round() + by("MainWindow::rollstage")[1], ((COLS as f32 * pitch_x - 8.0) * scale).round(), (ch * scale).round()];
        let name = format!("{name}-{look}");
        std::fs::write(folder.join(format!("{name}.rgba")), &pixels).expect("a frame");
        let mut size = format!("{} {}", phys.0, phys.1);
        let levels = if E::find_by_element_id(&r.ui, "LibraryBottomBar::levels").next().is_some() { by("LibraryBottomBar::levels") } else { [0.0; 4] };
        for v in by("RollStage::bottombar").iter().chain(levels.iter()).chain(by("RollStage::datenote").iter()).chain(by("RollStage::dateline").iter()).chain(row.iter()) {
            size += &format!(" {v}");
        }
        std::fs::write(folder.join(format!("{name}.size")), size).expect("its size");
        println!("TIMELINE {name}: bar {:?}, levels {levels:?}", by("RollStage::bottombar"));
    };
    // The pointer rests on the bar's padding (its top left corner, beside no control): no tile is hovered.
    let pad = || {
        let (p, _) = bar_place();
        rest(p.x + 3.0, p.y + 3.0);
    };
    r.ui.set_roll_timeline(true);
    r.ui.set_roll_timeline_level(1);
    heads(true);
    pad();
    frame("days");
    heads(false);
    r.ui.set_roll_timeline_level(0);
    pad();
    frame("all");
    let (x, y) = level_mid(2);
    rest(x, y);
    frame("ready");
    let (x, y) = level_mid(1);
    rest(x, y);
    frame("held");
    pad();
    r.ui.set_roll_putting_dates_in_order(true);
    frame("note");
    // The note beside a real tooltip: the pointer on the size switch's Medium step.
    let z = E::find_by_element_id(&r.ui, "LibraryBottomBar::sizeswitch").next().expect("the size switch");
    let (zp, zs) = (z.absolute_position(), z.size());
    rest(zp.x + zs.width / 2.0, zp.y + zs.height / 2.0);
    frame("note-tip");
    pad();
    r.ui.set_roll_putting_dates_in_order(false);
    r.ui.set_roll_date_progress_text(LINE.into());
    r.ui.set_roll_date_progress_on(true);
    frame("line");
    r.ui.set_roll_date_cloud_text(CLOUD.into());
    frame("line-cloud");
    r.ui.set_roll_putting_dates_in_order(true);
    frame("both");
    r.ui.set_roll_putting_dates_in_order(false);
    r.ui.set_roll_date_progress_on(false);
    r.ui.set_roll_date_progress_text("".into());
    r.ui.set_roll_date_cloud_text("".into());
    r.ui.set_roll_timeline(false);
    pad();
    frame("folder");
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
}

pub fn run(gpu: &Gpu, folder: &Path) {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    for (look, scale, glass) in
        [("new-glass-100", 1.0f32, true), ("new-glass-150", 1.5, true), ("legacy-blur-100", 1.0, false)]
    {
        sheet(gpu, look, scale, glass, folder);
    }
}

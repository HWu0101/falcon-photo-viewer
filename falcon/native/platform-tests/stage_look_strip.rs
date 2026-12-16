//! NOTHING OF THE EARLIER PHOTO IN AN EMPTY FOLDER, IN PICTURES (22 November 2026; the owner: "when I clicked on a
//! folder a level higher there's this weird leftover strip of image near the top bar"; `FALCON_LOOK_STRIP=<folder>`,
//! it draws nothing else). The REAL main window drawn offscreen by the patched renderer, the soft edge by the app's
//! wiring and the title bar's grouped glass as `stage_look_tbways.rs` plans it. A near-white generated picture is
//! showing (at fit, and zoomed 1.6 so that it lies under the bar too); then the folder that is opened holds no photo of
//! its own: `count-all` 0 and `empty-state`, the window's `photo` STILL the earlier picture (Rust does not clear it),
//! the row of names emptied as `title_row::set_crumbs(&[])` leaves it. Frames follow at the production timer's 16 ms
//! (a second of them: the bars' tone eases from the photo's to the ground's over its 200 ms), then the settled one.
//!
//! What it checks, against the frame of a window that never held a photo and stands in the same empty folder: from the
//! bar's lower edge down the settled frame is byte for byte that frame (the rows down to the band's reach into the
//! stage, `edge-in-top`, show the ground's ramp only: no strip), and in the bar's own rows no pixel is further than
//! `BAR_TONE` levels from it (nothing of a zoomed photo under the bar: the near-white photo stands 200 levels off). The
//! bar's rows are not compared exactly because the bar's tone itself differs by up to 8 levels between two windows of
//! this lane that stand in the same empty folder (seen between two windows that never held a photo too; its cause was
//! not looked for). In the three steps of "Title bar" at 100 % and 150 %; legacy blur byte for byte, whole. It writes each state (`<name>.rgba`, with `<name>.txt`: the size, the bar's lower
//! edge and the band's reach in real px) and prints, for each of the first frames, how many pixels still differ.
//! Generated pictures only.
//!
//! FALSIFIER (run): main_window.slint, `property <bool> photo-gone: false;` (the stage's photo mounted in the empty
//! folder, as before the fix): every case of the new glass fails, 243 levels off in the rows down to the band's reach.

use super::stage_look_tbways::{setup, Bg, Lane};
use super::*;
use std::path::Path;

/// The folder that is opened holds no photo of its own, as every route leaves the window (`set_empty_state(true)`; the
/// row of names emptied, the piece back on the folder's one-line path).
fn empty_folder(ui: &MainWindow) {
    ui.set_count_all(0);
    ui.set_empty_state(true);
    ui.set_tb_crumbs(slint::ModelRc::new(slint::VecModel::from(Vec::<falcon_ui::TbCrumb>::new())));
    ui.set_tb_row(slint::ModelRc::new(slint::VecModel::from(Vec::<falcon_ui::TbItem>::new())));
    ui.set_tb_row_active(false);
    ui.set_path_text("D:\\Pictures".into());
}

/// One frame of a window with no hook (legacy blur), `ms` after the last.
fn plain(gpu: &Gpu, r: &Rig, ms: u64) -> Vec<u8> {
    CLOCK.with(|c| c.set(c.get() + Duration::from_millis(ms)));
    slint::platform::update_timers_and_animations();
    r.adapter.renderer.render_to_texture(&r.target).expect("render");
    read_rgba(gpu, &r.target)
}

/// The bar's own rows may differ this many levels between two windows in the same empty folder (see the head).
const BAR_TONE: u8 = 12;

/// Pixels that differ between two frames from row `from` down, the largest difference of a channel, and the first and
/// last row holding one.
fn differ_from(a: &[u8], b: &[u8], w: u32, from: u32) -> (usize, u8, u32, u32) {
    let skip = (from * w * 4) as usize;
    let (n, max, y0, y1) = differ(&a[skip.min(a.len())..], &b[skip.min(b.len())..], w);
    (n, max, if n == 0 { 0 } else { y0 + from }, if n == 0 { 0 } else { y1 + from })
}

/// Pixels that differ between two frames, the largest difference of a channel, and the first and last row holding one.
fn differ(a: &[u8], b: &[u8], w: u32) -> (usize, u8, u32, u32) {
    let (mut n, mut max, mut y0, mut y1) = (0usize, 0u8, u32::MAX, 0u32);
    for (i, (p, q)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate() {
        let d = p.iter().zip(q).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
        if d > 0 {
            n += 1;
            max = max.max(d);
            let y = i as u32 / w;
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
    }
    (n, max, if n == 0 { 0 } else { y0 }, y1)
}

fn save(out: &Path, name: &str, px: &[u8], r: &Rig, scale: f32) {
    std::fs::write(out.join(format!("{name}.rgba")), px).expect("the frame");
    let size = r.target.size();
    let (bar, reach) = (r.ui.get_content_top() * scale, r.ui.get_edge_in_top() * scale);
    std::fs::write(out.join(format!("{name}.txt")), format!("size {} {}\nbar {bar}\nreach {reach}\n", size.width, size.height)).expect("its places");
}

/// `FALCON_LOOK_STRIP=<folder>`: the cases above; gives the checks that failed.
pub fn run(gpu: &Gpu, out: &Path) -> Vec<String> {
    std::fs::create_dir_all(out).expect("FALCON_LOOK_STRIP");
    let mut failures = vec![];
    for scale in [1.0f32, 1.5] {
        let pct = (scale * 100.0).round() as u32;
        for (bg, zoom) in [(Bg::None, "fit"), (Bg::Bright, "zoomed")] {
            // The new glass, the three steps of "Title bar".
            for way in [0, 1, 2] {
                let name = format!("{pct}-{}-{zoom}", ["today", "a", "b"][way as usize]);
                // The window that never held a photo, in the empty folder.
                let reference = {
                    let r = setup(gpu, scale, false, bg);
                    let lane = Lane::new(gpu, &r, scale);
                    r.ui.set_title_bar_way(way);
                    r.ui.set_photo(Image::default());
                    empty_folder(&r.ui);
                    let _ = lane.draw(gpu, &r);
                    let px = lane.draw(gpu, &r);
                    save(out, &format!("{name}-ref"), &px, &r, scale);
                    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
                    px
                };
                let r = setup(gpu, scale, false, bg);
                let lane = Lane::new(gpu, &r, scale);
                r.ui.set_title_bar_way(way);
                let _ = lane.draw(gpu, &r);
                let px = lane.draw(gpu, &r);
                save(out, &format!("{name}-0-photo"), &px, &r, scale);
                empty_folder(&r.ui);
                let w = r.target.width();
                for k in 0..4 {
                    let px = lane.step(gpu, &r, 16);
                    let (n, max, y0, y1) = differ(&px, &reference, w);
                    println!("stage_look: STRIP {name}, frame {k} after the folder emptied: {n} pixels differ from the window that never held a photo (largest {max}, rows {y0} to {y1})");
                    if k == 0 {
                        save(out, &format!("{name}-1-first"), &px, &r, scale);
                    }
                }
                // The bars' tone eases from the photo's to the ground's (`TONE_EASE`, at most `TONE_STEP_MAX` a frame): a
                // second of frames, as the app asks for them until the tone has arrived.
                for _ in 0..60 {
                    let _ = lane.step(gpu, &r, 16);
                }
                let px = lane.draw(gpu, &r);
                save(out, &format!("{name}-2-empty"), &px, &r, scale);
                let (n, max, y0, y1) = differ(&px, &reference, w);
                println!(
                    "stage_look: STRIP {name}, settled: {n} pixels differ (largest {max}, rows {y0} to {y1}); the bar's lower edge at row {}, the band's reach {} rows",
                    r.ui.get_content_top() * scale,
                    r.ui.get_edge_in_top() * scale
                );
                let bar = (r.ui.get_content_top() * scale).floor() as u32;
                let (below, bmax, b0, b1) = differ_from(&px, &reference, w, bar);
                if below > 0 {
                    failures.push(format!("{name}: under the bar the settled empty folder differs from a window that never held a photo ({below} pixels, largest {bmax}, rows {b0} to {b1})"));
                }
                if max > BAR_TONE {
                    failures.push(format!("{name}: in the bar's rows the settled empty folder is {max} levels from a window that never held a photo ({n} pixels, rows {y0} to {y1})"));
                }
                i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
            }
            // Legacy blur.
            let name = format!("{pct}-legacy-{zoom}");
            let legacy = |photo: bool| {
                let r = setup(gpu, scale, false, bg);
                r.ui.set_glass_on(false);
                r.ui.set_stage_under_on(false);
                if !photo {
                    r.ui.set_photo(Image::default());
                }
                r
            };
            let reference = {
                let r = legacy(false);
                empty_folder(&r.ui);
                for _ in 0..4 {
                    let _ = plain(gpu, &r, 60_000);
                }
                let px = plain(gpu, &r, 60_000);
                save(out, &format!("{name}-ref"), &px, &r, scale);
                px
            };
            let r = legacy(true);
            for _ in 0..4 {
                let _ = plain(gpu, &r, 60_000);
            }
            let px = plain(gpu, &r, 60_000);
            save(out, &format!("{name}-0-photo"), &px, &r, scale);
            empty_folder(&r.ui);
            let w = r.target.width();
            for k in 0..4 {
                let px = plain(gpu, &r, 16);
                let (n, max, y0, y1) = differ(&px, &reference, w);
                println!("stage_look: STRIP {name}, frame {k} after the folder emptied: {n} pixels differ (largest {max}, rows {y0} to {y1})");
            }
            let px = plain(gpu, &r, 60_000);
            save(out, &format!("{name}-2-empty"), &px, &r, scale);
            let (n, max, y0, y1) = differ(&px, &reference, w);
            println!("stage_look: STRIP {name}, settled: {n} pixels differ (largest {max}, rows {y0} to {y1})");
            if n > 0 {
                failures.push(format!("{name}: the settled empty folder differs from a window that never held a photo ({n} pixels, largest {max}, rows {y0} to {y1})"));
            }
        }
    }
    failures
}

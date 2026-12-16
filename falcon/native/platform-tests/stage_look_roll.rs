//! The Library's roll in the frame (PLAN-B3 D6; step 6, first part continued; 17 November 2026): the REAL main window
//! with the Library shown, drawn offscreen by the patched renderer at 150 %
//! (`FALCON_LOOK_EDGE=1`, the extra check "roll"). The roll's picture is the engine's own pass (`falcon_gpu::roll`) over
//! generated cells of two flat colours, laid out by this file (the app's layout lives in `falcon-native`, which this
//! crate cannot use): what is proven here is where the window puts that picture, not which tiles are in it.
//! - With the new glass and the soft edge on, the picture reaches under the title bar, a tile in the viewing row has
//!   the pass's own pixels, and the title bar's band is drawn OVER the picture: under the bar, the gaps between the
//!   tiles (clear in the picture) carry the tiles' colour, because the band blurs what the frame holds beneath it.
//! - With legacy blur the picture starts under the title bar's lower edge: the bar's own pixels are byte for byte
//!   those of the same frame without a picture, and the first row's tile stands right under the bar.
//!
//! FALSIFIER: move `rollstage` after both band images in `main_window.slint`: the band-compositing assertion fails.

use super::stage_look_edge::EdgeRun;
use super::*;
use falcon_gpu::roll::{Instance, RollRenderer, Style, Tier};
use falcon_gpu::roll_pages::{PageStore, PhotoKey};
use i_slint_backend_testing::ElementHandle as E;

const TILE: [[u8; 4]; 2] = [[236, 196, 64, 255], [64, 180, 236, 255]];
/// The generated cells, in logical pixels: Medium tiles, the roll's 4 px gap, from the picture's top left.
const CELL: (f64, f64, f64) = (154.0, 102.0, 4.0);

/// The pass's picture for a `size` of device pixels: cells of two flat colours over the whole of it.
fn picture(gpu: &Gpu, size: [u32; 2], scale: f64, fill: [f32; 4]) -> wgpu::Texture {
    let (cw, ch) = ((CELL.0 * scale).round() as u32, (CELL.1 * scale).round() as u32);
    let pitch = ((CELL.0 + CELL.2) * scale, (CELL.1 + CELL.2) * scale);
    let (cols, rows) = ((f64::from(size[0]) / pitch.0).ceil() as u32, (f64::from(size[1]) / pitch.1).ceil() as u32);
    let mut store = PageStore::new(&gpu.device, Tier::Medium, cols * rows).expect("pages");
    let view: Vec<_> = (0..cols * rows).map(|n| (PhotoKey { folder: 0, row: n }, u64::from(n))).collect();
    store.slots.set_view(&view);
    let mut instances = Vec::new();
    for n in 0..cols * rows {
        let r = store.slots.reserve(PhotoKey { folder: 0, row: n }, u64::from(n)).expect("a cell");
        let colour = TILE[((n % cols + n / cols) % 2) as usize];
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: store.texture(), mip_level: 0, origin: store.spec.origin(r.index), aspect: wgpu::TextureAspect::All },
            &colour.repeat((cw * ch) as usize),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(cw * 4), rows_per_image: Some(ch) },
            wgpu::Extent3d { width: cw, height: ch, depth_or_array_layers: 1 },
        );
        instances.push(Instance {
            cell: [(CELL.2 * scale + f64::from(n % cols) * pitch.0) as f32, (f64::from(n / cols) * pitch.1) as f32, cw as f32, ch as f32],
            photo: [0.0, 0.0, cw as f32, ch as f32],
            uv: store.image_uv(r, [cw, ch]).expect("the cell's picture"),
            layer: store.spec.origin(r.index).z,
            state: 2,
            tier: Tier::Medium as u32,
            ..Default::default()
        });
    }
    let mut pass = RollRenderer::new(&gpu.device);
    let pages = pass.bind_pages(store.view());
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    let texture = pass
        .encode(&gpu.queue, &mut enc, size, Style { scale: scale as f32, cell_fill: fill, ..Style::default() }, &instances, [None, Some(&pages), None, None])
        .expect("the roll's pass")
        .clone();
    gpu.queue.submit([enc.finish()]);
    texture
}

fn rect(ui: &MainWindow, id: &str) -> Option<(f64, f64, f64, f64)> {
    E::find_by_element_id(ui, id).next().map(|e| {
        let (p, s) = (e.absolute_position(), e.size());
        (f64::from(p.x), f64::from(p.y), f64::from(s.width), f64::from(s.height))
    })
}

pub fn run(gpu: &Gpu, edge: &EdgeRun) -> Vec<String> {
    let mut failures = vec![];
    let (scale, phys) = (1.5f32, (1800u32, 1200u32));
    let s = f64::from(scale);
    let at = |px: &[u8], x: f64, y: f64| -> [i32; 4] {
        let i = (((y * s) as usize).min(phys.1 as usize - 1) * phys.0 as usize + ((x * s) as usize).min(phys.0 as usize - 1)) * 4;
        [i32::from(px[i]), i32::from(px[i + 1]), i32::from(px[i + 2]), i32::from(px[i + 3])]
    };
    let far = |a: [i32; 4], b: [i32; 4]| (0..3).map(|c| (a[c] - b[c]).abs()).max().unwrap();
    let tile = |n: usize| TILE[n].map(i32::from);
    let st = State { name: "roll", zoom: 1.0, film: false, ..BASE };
    let mount = |ui: &MainWindow| {
        ui.set_photo(super::stage_look_c2::near_white());
        ui.set_library_view(true);
    };
    let give = |ui: &MainWindow| -> Option<(f64, f64, f64, f64)> {
        let image = rect(ui, "RollStage::rollimage")?;
        ui.set_roll_picture(Image::try_from(picture(gpu, [(image.2 * s).round() as u32, (image.3 * s).round() as u32], s, if ui.get_glass_on() { [0.0,0.0,0.0,0.32] } else { [20.0/255.0,20.0/255.0,20.0/255.0,1.0] })).expect("the window takes the roll's picture"));
        Some(image)
    };

    // The new glass with the soft edge on.
    {
        let r = rig(gpu, scale, phys);
        edge.attach(&r.ui);
        mount(&r.ui);
        let _ = r.draw_with(gpu, &st, Some((edge, true)));
        let bar = f64::from(r.ui.get_content_top());
        let bare = super::stage_look_c2::settle(gpu, &r, edge);
        match (give(&r.ui), rect(&r.ui, "MainWindow::rollstage")) {
            (Some(image), Some(stage)) if r.ui.get_stage_under() && bar > 0.0 => {
                let _ = r.draw_with(gpu, &st, Some((edge, true)));
                let px = super::stage_look_c2::settle(gpu, &r, edge);
                save("roll-new-glass", &px, phys);
                if image.1 != 0.0 || (image.3 - (stage.3 + bar)).abs() > 0.01 {
                    failures.push(format!("roll: the picture does not reach under the bar: the picture {image:?}, the viewing row {stage:?}, the bar {bar}"));
                }
                // The second row of cells lies wholly in the viewing row: its first tile's middle is the pass's pixel.
                let (x0, y1) = (CELL.2 + CELL.0 / 2.0, CELL.1 + CELL.2 + CELL.1 / 2.0);
                let got = at(&px, x0, y1);
                if y1 - CELL.1 / 2.0 < bar || far(got, tile(1)) > 2 {
                    failures.push(format!("roll: a tile in the viewing row is not the pass's own pixels: {got:?} for {:?}", tile(1)));
                }
                // Under the bar: the gaps between the first row's tiles are clear in the picture. The band, drawn over the
                // picture, blurs the tiles into them; a picture drawn over the band would leave them as with no picture.
                let gaps: Vec<i32> = (1..=6).map(|i| f64::from(i) * (CELL.0 + CELL.2) + CELL.2 / 2.0).map(|x| far(at(&px, x, bar / 2.0), at(&bare, x, bar / 2.0))).collect();
                if gaps.iter().filter(|&&d| d >= 8).count() < 4 {
                    failures.push(format!("roll: the band does not read the roll: under the bar the gaps differ from the frame with no picture by {gaps:?} of 255"));
                }
                println!("ROLL glass: the picture {image:?}; the gaps under the bar differ from the bare frame by {gaps:?}");
            }
            other => failures.push(format!("roll: the Library is not mounted on the soft edge: {other:?}, stage-under {}", r.ui.get_stage_under())),
        }
        r.ui.hide().ok();
    }
    // Legacy blur: a window of its own, on which nothing of the new glass was ever set.
    {
        let r = rig(gpu, scale, phys);
        mount(&r.ui);
        let bare = r.draw(gpu, &st);
        let bar = f64::from(r.ui.get_content_top());
        match (give(&r.ui), rect(&r.ui, "MainWindow::rollstage")) {
            (Some(image), Some(stage)) if !r.ui.get_glass_on() && bar > 0.0 => {
                let px = r.draw(gpu, &st);
                save("roll-legacy-blur", &px, phys);
                if image != stage || stage.1 != bar {
                    failures.push(format!("roll: legacy blur: the picture is not the viewing row: the picture {image:?}, the viewing row {stage:?}, the bar {bar}"));
                }
                let rows = (bar * s).floor() as usize * phys.0 as usize * 4;
                if px[..rows] != bare[..rows] {
                    failures.push("roll: legacy blur: the title bar's pixels changed with the roll's picture".into());
                }
                let got = at(&px, CELL.2 + CELL.0 / 2.0, bar + CELL.1 / 2.0);
                if far(got, tile(0)) > 2 {
                    failures.push(format!("roll: legacy blur: the first row does not start under the bar: {got:?} for {:?}", tile(0)));
                }
                println!("ROLL legacy blur: the picture {image:?}, the bar {bar}");
            }
            other => failures.push(format!("roll: the Library is not mounted in legacy blur: {other:?}")),
        }
        r.ui.hide().ok();
    }
    failures
}


fn save(name: &str, rgba: &[u8], size: (u32,u32)) {
    if let Some(folder)=std::env::var_os("FALCON_LOOK_ROLL_OUT") {
        let folder=std::path::PathBuf::from(folder);std::fs::create_dir_all(&folder).expect("roll evidence folder");
        std::fs::write(folder.join(format!("{name}.rgba")),rgba).expect("roll evidence pixels");
        std::fs::write(folder.join(format!("{name}.size")),format!("{} {}",size.0,size.1)).expect("roll evidence size");
    }
}

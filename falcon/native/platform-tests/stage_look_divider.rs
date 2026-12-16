//! B3 (18 November 2026): the filmstrip's folder divider, pictures only (`FALCON_LOOK_DIVIDER=<folder>`). The REAL main
//! window drawn offscreen by the patched renderer with one tile of the strip after a divider named `EOS R5 II`: the
//! new glass with the soft edge on at 100 % and 150 %, and legacy blur at 100 %. Each frame is written to the folder as
//! raw RGBA (`<name>.rgba`, with `<name>.size`: the device width and height, and the strip's top in device rows) for
//! the main session to look at; it checks nothing. Generated pictures only.

use super::stage_look_edge::EdgeRun;
use super::*;
use slint::Model;

/// The rig's strip with the sixth tile after a divider named `EOS R5 II`.
fn with_divider(ui: &MainWindow) {
    let film = ui.get_film();
    let rows: Vec<FilmItem> = (0..film.row_count())
        .map(|i| {
            let mut r = film.row_data(i).expect("a tile");
            if i == 5 {
                r.divider_before = true;
                r.divider_name = "EOS R5 II".into();
            }
            r
        })
        .collect();
    ui.set_film(slint::ModelRc::new(slint::VecModel::from(rows)));
}

fn write(folder: &std::path::Path, name: &str, px: &[u8], phys: (u32, u32), strip_top: f32, scale: f32) {
    std::fs::write(folder.join(format!("{name}.rgba")), px).expect("a divider frame");
    std::fs::write(folder.join(format!("{name}.size")), format!("{} {} {}", phys.0, phys.1, strip_top * scale)).expect("its size");
}

pub fn run(gpu: &Gpu, edge: &EdgeRun, folder: &std::path::Path) {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    let st = State { name: "divider", ..BASE };
    for (name, scale, glass) in [("divider-new-glass-100", 1.0f32, true), ("divider-new-glass-150", 1.5, true), ("divider-legacy-blur-100", 1.0, false)] {
        let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
        let r = rig(gpu, scale, phys);
        with_divider(&r.ui);
        let px = if glass {
            edge.attach(&r.ui);
            let _ = r.draw_with(gpu, &st, Some((edge, true)));
            super::stage_look_c2::settle(gpu, &r, edge)
        } else {
            r.draw(gpu, &st)
        };
        let strip_top = phys.1 as f32 / scale - 102.0;
        write(folder, name, &px, phys, strip_top, scale);
        println!("DIVIDER {name}: stage-under {}, glass-on {}, strip top {strip_top}", r.ui.get_stage_under(), r.ui.get_glass_on());
        r.ui.hide().ok();
    }
}

/// ANYPAIR (3 December 2026): Compare of two chosen photos further apart than one loaded stretch, pictures only for the
/// owner's question (`FALCON_LOOK_ANYPAIR=<folder>`). The REAL main window at 3840 x 2160, 150 %, drawn by the title
/// bar's lanes (`stage_look_tbways::Lane`: the new glass, and legacy blur through `Lane::legacy`), in A/B Compare with
/// the grid dock open, the filmstrip and the grid scrolled away from both halves: "today" (two photos within one
/// stretch: the photos run on in order, 2001 to 2025); "seam" (the two halves' stretches one after the other: 2001 to
/// 2012, then 9871 on, a folder divider before 9871 where the folder changes); "end" (the strip and the grid hold only
/// the stretch of the half you are on: they end after 2012). Each frame `<name>.rgba` with `<name>.size` as `run`
/// writes them. Generated pictures only; it checks nothing.
pub fn anypair(gpu: &Gpu, folder: &std::path::Path) {
    use super::stage_look_tbways::{setup_at, Bg, Lane};
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    let item = |n: usize, divider: bool| FilmItem {
        thumb: picture(120, 80, 100 + n as u32),
        number: n.to_string().into(),
        badge: "JPG".into(),
        valid: true,
        idx: n as i32,
        rating: (n % 6) as i32,
        flag: n % 7 == 3,
        divider_before: divider,
        divider_name: if divider { "Harbour walk".into() } else { Default::default() },
        ..Default::default()
    };
    let today: Vec<usize> = (2001..=2025).collect();
    let seam: Vec<usize> = (2001..=2012).chain(9871..=9883).collect();
    let end: Vec<usize> = (1988..=2012).collect();
    let (scale, phys) = (1.5f32, (3840u32, 2160u32));
    let logical_w = phys.0 as f32 / scale;
    for (way, numbers, centre) in [("today", &today, 12usize), ("seam", &seam, 12), ("end", &end, 15)] {
        for glass in [true, false] {
            let name = format!("anypair-{way}-{}", if glass { "new-glass" } else { "legacy-blur" });
            let r = setup_at(gpu, scale, phys, false, Bg::None);
            let lane = if glass { Lane::new(gpu, &r, scale) } else { Lane::legacy(gpu, &r, scale) };
            let ui = &r.ui;
            ui.set_compare(true);
            ui.set_photo_a(picture(1500, 1000, 3));
            ui.set_photo_b(picture(1000, 1500, 4));
            ui.set_grid_open(true);
            let strip: Vec<FilmItem> = numbers.iter().map(|&n| item(n, way == "seam" && n == 9871)).collect();
            ui.set_film(slint::ModelRc::new(slint::VecModel::from(strip)));
            // The strip's centre at cell `centre`; at "end" the last tile stands as far right as the strip lets it.
            ui.set_film_offset_px(logical_w / 2.0 - centre as f32 * 128.0 - 60.0);
            // The grid: three columns, from the top of what the list holds (at "end" its last rows).
            let grid: Vec<FilmItem> = numbers.iter().map(|&n| item(n, false)).collect();
            ui.set_grid_items(slint::ModelRc::new(slint::VecModel::from(grid)));
            ui.set_grid_virtual_h(numbers.len().div_ceil(3) as f32 * 88.0 + 8.0);
            let _ = lane.draw(gpu, &r);
            let px = lane.draw(gpu, &r);
            let strip_top = phys.1 as f32 / scale - 102.0;
            write(folder, &name, &px, phys, strip_top, scale);
            println!("ANYPAIR {name}: glass-on {}", ui.get_glass_on());
            i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
            ui.hide().ok();
        }
    }
}

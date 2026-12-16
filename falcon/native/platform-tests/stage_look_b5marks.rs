//! B5 (22 November 2026): marking in the Library, pictures and measurements (`FALCON_LOOK_B5MARKS=<folder>`). The
//! REAL main window drawn offscreen by the patched renderer, twice per state: (1) the Library with a roll of nine
//! generated photos (the roll's own GPU pass), its fifth tile hovered, whose marks the hover overlay draws (the pass
//! leaves them out, as `Picture::draw` does), and the first four tiles at rest carrying no mark, a flag, a reject and
//! three stars in their instances; this lane binds no badge page (the pass's glyph slot is empty), so those rest badges
//! are NOT drawn here and its evidence is the hover overlay only (the rest badges are drawn by the choosing lane,
//! `FALCON_LOOK_B5PICK`, and checked by the rest-badge row); (2) THE REFERENCE: the photo view with its grid dock open, its first tile hovered by the pointer
//! with the same mark, the next three at rest with the same three marks. States: the hovered tile with no mark, a
//! flag, a reject, three stars; the new glass and legacy blur; 100 % and 150 %. Each frame is written as raw RGBA
//! (`<name>.rgba`, `<name>.size`: device width, height, then the hovered cell's x, y, w, h in device pixels), and for
//! the flag and the reject the set badge's place in the hovered cell is MEASURED in real pixels through its straight
//! parts (the row through the badge's middle and the column through its middle, never a rounded corner) and printed
//! for both, `B5MARKS <name>: <badge> right <px> top <px> width <px>`. Generated pictures only; it checks nothing.

use super::stage_look_edge::EdgeRun;
use super::*;
use falcon_gpu::roll::{Instance, RollRenderer, Style, Tier};
use falcon_gpu::roll_pages::{PageStore, PhotoKey};
use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

#[derive(Clone, Copy, PartialEq)]
enum Mark {
    None,
    Flag,
    Reject,
    Stars,
}
impl Mark {
    fn bits(self) -> u32 {
        match self { Mark::None => 0, Mark::Flag => 8, Mark::Reject => 16, Mark::Stars => 3 }
    }
    fn word(self) -> &'static str {
        match self { Mark::None => "none", Mark::Flag => "flag", Mark::Reject => "reject", Mark::Stars => "stars" }
    }
}

/// The set badge's place in the cell `c` (device px) of `px` (`w` wide): the run of `ink` on the row through the
/// badge's middle (4 + 9 app px down) and on the column through that run's middle. `None`: no such run.
fn measure(px: &[u8], w: u32, c: [u32; 4], scale: f32, ink: slint::Color) -> Option<(u32, u32, u32)> {
    let near = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        let p = &px[i..i + 4];
        p[0].abs_diff(ink.red()) <= 3 && p[1].abs_diff(ink.green()) <= 3 && p[2].abs_diff(ink.blue()) <= 3
    };
    let row = c[1] + (13.0 * scale).round() as u32;
    let xs: Vec<u32> = (c[0]..c[0] + c[2]).filter(|&x| near(x, row)).collect();
    let (left, right) = (*xs.first()?, *xs.last()?);
    let mid = (left + right) / 2;
    let top = (c[1]..c[1] + c[3]).find(|&y| near(mid, y))?;
    Some((c[0] + c[2] - 1 - right, top - c[1], right - left + 1))
}

fn write(folder: &Path, name: &str, px: &[u8], phys: (u32, u32), c: [u32; 4]) {
    std::fs::write(folder.join(format!("{name}.rgba")), px).expect("a frame");
    std::fs::write(folder.join(format!("{name}.size")), format!("{} {} {} {} {} {}", phys.0, phys.1, c[0], c[1], c[2], c[3])).expect("its size");
}

fn say(r: &Rig, name: &str, mark: Mark, px: &[u8], phys: (u32, u32), c: [u32; 4], scale: f32) {
    let theme = r.ui.global::<Theme>();
    let ink = match mark { Mark::Flag => theme.get_accent(), Mark::Reject => theme.get_danger(), _ => return };
    match measure(px, phys.0, c, scale, ink) {
        Some((right, top, width)) => println!("B5MARKS {name}: {} right {right} top {top} width {width}", mark.word()),
        None => println!("B5MARKS {name}: {} NOT FOUND", mark.word()),
    }
}

fn roll(gpu: &Gpu, name: &str, scale: f32, glass: bool, mark: Mark, folder: &Path) {
    let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
    let r = rig(gpu, scale, phys);
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    if glass {
        edge.attach(&r.ui);
    }
    r.ui.set_library_view(true);
    let state = State { name: "b5roll", film: false, ..BASE };
    let _ = r.draw_with(gpu, &state, glass.then_some((&edge, true)));
    let image = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the Library's picture");
    let (at, size) = (image.absolute_position(), image.size());
    let device = [(size.width * scale).round() as u32, (size.height * scale).round() as u32];
    let mut pass = RollRenderer::new(&gpu.device);
    let mut store = PageStore::new(&gpu.device, Tier::Medium, 9).expect("picture pages");
    let keys: Vec<_> = (0..9).map(|n| (PhotoKey { folder: 0, row: n }, u64::from(n))).collect();
    store.slots.set_view(&keys);
    let (cw, ch) = (154.0f32, 102.0f32);
    let place = |n: usize| (24.0 + (n % 3) as f32 * (cw + 8.0), 60.0 + (n / 3) as f32 * (ch + 8.0));
    let rest = [Mark::None, Mark::Flag, Mark::Reject, Mark::Stars];
    let mut instances = Vec::new();
    for n in 0..9usize {
        let reservation = store.slots.reserve(keys[n].0, keys[n].1).expect("picture slot");
        let photo = super::picture(128, 85, n as u32 + 50).to_rgba8().expect("generated photo");
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: store.texture(), mip_level: 0, origin: store.spec.origin(reservation.index), aspect: wgpu::TextureAspect::All },
            photo.as_bytes(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(128 * 4), rows_per_image: Some(85) },
            wgpu::Extent3d { width: 128, height: 85, depth_or_array_layers: 1 },
        );
        let (x, y) = place(n);
        instances.push(Instance {
            cell: [(x * scale).round(), (y * scale).round(), (cw * scale).round(), (ch * scale).round()],
            photo: [0.0, 0.0, (cw * scale).round(), (ch * scale).round()],
            uv: store.image_uv(reservation, [128, 85]).expect("photo UV"),
            layer: store.spec.origin(reservation.index).z,
            state: 2,
            // The hovered tile (the fifth) has its marks left out, as `Picture::draw` leaves them to the overlay.
            marks: if n < 4 { rest[n].bits() } else { 0 },
            outline_opacity: 0.0,
            tier: Tier::Medium as u32,
            ..Default::default()
        });
    }
    let pages = pass.bind_pages(store.view());
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    let style = Style {
        scale,
        cell_fill: if glass { [0.0, 0.0, 0.0, 0.32] } else { [20.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0, 1.0] },
        ..Style::default()
    };
    let target = pass.encode(&gpu.queue, &mut enc, device, style, &instances, [None, Some(&pages), None, None]).expect("the roll's picture").clone();
    gpu.queue.submit([enc.finish()]);
    r.ui.set_roll_picture(Image::try_from(target).expect("the Library's texture"));
    let (x, y) = place(4);
    let c = [(x * scale).round(), (y * scale).round(), (cw * scale).round(), (ch * scale).round()];
    r.ui.set_roll_hover_x(at.x + c[0] / scale);
    r.ui.set_roll_hover_y(at.y + c[1] / scale);
    r.ui.set_roll_hover_w(c[2] / scale);
    r.ui.set_roll_hover_h(c[3] / scale);
    r.ui.set_roll_hover_format("JPG".into());
    r.ui.set_roll_hover_name("p000004.jpg".into());
    r.ui.set_roll_hover_short_name("000004".into());
    r.ui.set_roll_hover_flag(mark == Mark::Flag);
    r.ui.set_roll_hover_reject(mark == Mark::Reject);
    r.ui.set_roll_hover_rating(if mark == Mark::Stars { 3 } else { 0 });
    r.ui.set_roll_hover_on(true);
    let pixels = if glass {
        let _ = r.draw_with(gpu, &state, Some((&edge, true)));
        super::stage_look_c2::settle(gpu, &r, &edge)
    } else {
        r.draw(gpu, &state)
    };
    let cell = [((at.x * scale).round() + c[0]) as u32, ((at.y * scale).round() + c[1]) as u32, c[2] as u32, c[3] as u32];
    write(folder, name, &pixels, phys, cell);
    say(&r, name, mark, &pixels, phys, cell, scale);
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
}

fn grid(gpu: &Gpu, name: &str, scale: f32, glass: bool, mark: Mark, folder: &Path) {
    let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
    let r = rig(gpu, scale, phys);
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    if glass {
        edge.attach(&r.ui);
    }
    let marks = [mark, Mark::Flag, Mark::Reject, Mark::Stars];
    let items: Vec<FilmItem> = (0..12usize).map(|i| {
        let m = marks.get(i).copied().unwrap_or(Mark::None);
        FilmItem {
            thumb: picture(120, 80, 100 + i as u32), number: (i + 1).to_string().into(), badge: "JPG".into(),
            valid: true, idx: i as i32, current: false, rating: if m == Mark::Stars { 3 } else { 0 },
            flag: m == Mark::Flag, reject: m == Mark::Reject, ..Default::default()
        }
    }).collect();
    r.ui.set_cur_idx(11);
    r.ui.set_grid_items(slint::ModelRc::new(slint::VecModel::from(items)));
    let state = State { name: "b5grid", grid: true, film: false, ..BASE };
    let _ = r.draw_with(gpu, &state, glass.then_some((&edge, true)));
    let tile = E::find_by_element_type_name(&r.ui, "GridThumb").next().expect("a grid tile");
    let (at, size) = (tile.absolute_position(), tile.size());
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height - 20.0) });
    let pixels = if glass {
        let _ = r.draw_with(gpu, &state, Some((&edge, true)));
        super::stage_look_c2::settle(gpu, &r, &edge)
    } else {
        r.draw(gpu, &state)
    };
    let cell = [(at.x * scale).round() as u32, (at.y * scale).round() as u32, (size.width * scale).round() as u32, (size.height * scale).round() as u32];
    write(folder, name, &pixels, phys, cell);
    say(&r, name, mark, &pixels, phys, cell, scale);
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
}

pub fn run(gpu: &Gpu, folder: &Path) {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    for (look, glass) in [("new-glass", true), ("legacy-blur", false)] {
        for (pct, scale) in [("100", 1.0f32), ("150", 1.5)] {
            for mark in [Mark::None, Mark::Flag, Mark::Reject, Mark::Stars] {
                roll(gpu, &format!("roll-{}-{look}-{pct}", mark.word()), scale, glass, mark, folder);
                grid(gpu, &format!("grid-{}-{look}-{pct}", mark.word()), scale, glass, mark, folder);
            }
        }
    }
}

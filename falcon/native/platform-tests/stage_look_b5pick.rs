//! B5, the second job (22 November 2026): choosing tiles in the Library (part A) and the rejected tile's frame (part
//! C), pictures for measuring (`FALCON_LOOK_B5PICK=<folder>`). The REAL main window drawn offscreen by the patched
//! renderer, twice per state: (1) the Library with a roll of nine generated photos in a 3 by 3 block with the roll's
//! own 4 px gaps, drawn by the roll's own GPU pass, its middle tile (the fifth) the SUBJECT, its band and glow set as
//! `roll_frames::look` sets them from the reference's tokens (read here from `Theme`), the hover overlay over it when
//! the state is hovered; (2) THE REFERENCE: the photo view with its grid dock open, a grid tile in the same state.
//! States: chosen at rest, chosen and hovered, Ctrl held over an unchosen hovered tile (the ghost), chosen and the
//! current photo, chosen and rejected; part C: rejected at rest, rejected and hovered. The new glass and legacy blur;
//! 100 % and 150 %. Each frame is raw RGBA (`<name>.rgba`, `<name>.size`: device width, height, then the subject's cell
//! x, y, w, h in device pixels); `b5pick.py` crops and measures them. Generated pictures only; it checks nothing.

use super::stage_look_edge::EdgeRun;
use super::*;
use falcon_gpu::roll::{halo_margin, Instance, RollRenderer, Style, Tier, HALO};
use falcon_gpu::roll_pages::{PageStore, PhotoKey};
use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

// The app's own badge page (`roll_badges::make`), as the badges lane draws it: a roll picture bound without it has no
// badge atlas, and a tile's marks at rest draw nothing.
#[path = "../src/roll_badges.rs"]
mod production;

#[derive(Clone, Copy, PartialEq)]
pub enum Pick {
    Chosen,
    ChosenHover,
    Ghost,
    ChosenCurrent,
    ChosenRejected,
    Rejected,
    RejectedHover,
}
impl Pick {
    fn word(self) -> &'static str {
        match self {
            Pick::Chosen => "chosen", Pick::ChosenHover => "chosen-hover", Pick::Ghost => "ghost",
            Pick::ChosenCurrent => "chosen-current", Pick::ChosenRejected => "chosen-rejected",
            Pick::Rejected => "rejected", Pick::RejectedHover => "rejected-hover",
        }
    }
    fn hovered(self) -> bool {
        matches!(self, Pick::ChosenHover | Pick::Ghost | Pick::RejectedHover)
    }
    fn chosen(self) -> bool {
        matches!(self, Pick::Chosen | Pick::ChosenHover | Pick::ChosenCurrent | Pick::ChosenRejected)
    }
    fn rejected(self) -> bool {
        matches!(self, Pick::ChosenRejected | Pick::Rejected | Pick::RejectedHover)
    }
}

fn write(folder: &Path, name: &str, px: &[u8], phys: (u32, u32), c: [u32; 4]) {
    std::fs::write(folder.join(format!("{name}.rgba")), px).expect("a frame");
    std::fs::write(folder.join(format!("{name}.size")), format!("{} {} {} {} {} {}", phys.0, phys.1, c[0], c[1], c[2], c[3])).expect("its size");
}

fn rgba(c: slint::Color) -> [f32; 4] {
    [c.red(), c.green(), c.blue(), c.alpha()].map(|v| f32::from(v) / 255.0)
}

/// `c` laid over the opaque or see-through `ground` (straight alpha in, straight alpha out): the band's colour as the
/// reference shows it over its tile's ground (`TileFrame.over`, or the slot fill on the glass side).
fn over(c: [f32; 4], ground: [f32; 4]) -> [f32; 4] {
    let a = c[3] + ground[3] * (1.0 - c[3]);
    if a <= 0.0 { return [0.0; 4]; }
    let ch = |n: usize| (c[n] * c[3] + ground[n] * ground[3] * (1.0 - c[3])) / a;
    [ch(0), ch(1), ch(2), a]
}

/// The subject's band and glow, as `roll_frames::look` (and part C's reject arm) sets them.
fn band(r: &Rig, pick: Pick, glass: bool) -> ([f32; 4], [f32; 4]) {
    let t = r.ui.global::<Theme>();
    if pick.chosen() || pick == Pick::Ghost {
        let hi = pick == Pick::ChosenHover;
        let w = if hi { t.get_border_select_hi_w() } else { t.get_border_select_w() };
        let glow = f32::from(if hi { t.get_glow_select_hi() } else { t.get_glow_select() }.alpha()) / 255.0;
        return (rgba(t.get_border_select()), [w, 1.0, glow, 0.0]);
    }
    if pick.rejected() {
        let ground = if glass { rgba(t.get_tile_side()) } else { rgba(t.get_block()) };
        return (over(rgba(t.get_danger_soft()), ground), [t.get_border_identity_w(), 1.0, 0.0, 0.0]);
    }
    ([0.0; 4], [0.0; 4])
}

fn roll(gpu: &Gpu, name: &str, scale: f32, glass: bool, pick: Pick, folder: &Path) {
    let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
    let r = rig(gpu, scale, phys);
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    if glass {
        edge.attach(&r.ui);
    }
    r.ui.set_library_view(true);
    let state = State { name: "b5pick-roll", film: false, ..BASE };
    let _ = r.draw_with(gpu, &state, glass.then_some((&edge, true)));
    let image = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the Library's picture");
    let (at, size) = (image.absolute_position(), image.size());
    let device = [(size.width * scale).round() as u32, (size.height * scale).round() as u32];
    let mut pass = RollRenderer::new(&gpu.device);
    let mut store = PageStore::new(&gpu.device, Tier::Medium, 9).expect("picture pages");
    let keys: Vec<_> = (0..9).map(|n| (PhotoKey { folder: 0, row: n }, u64::from(n))).collect();
    store.slots.set_view(&keys);
    // The roll's tile at its medium size, its 4 px gaps (`roll_layout::GAP`).
    let (cw, ch, gap) = (154.0f32, 102.0f32, 4.0f32);
    let place = |n: usize| (24.0 + (n % 3) as f32 * (cw + gap), 60.0 + (n / 3) as f32 * (ch + gap));
    let (band_c, band_e) = band(&r, pick, glass);
    let mut instances = Vec::new();
    #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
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
        let subject = n == 4;
        let mut i = Instance {
            cell: [(x * scale).round(), (y * scale).round(), (cw * scale).round(), (ch * scale).round()],
            photo: [0.0, 0.0, (cw * scale).round(), (ch * scale).round()],
            uv: store.image_uv(reservation, [128, 85]).expect("photo UV"),
            layer: store.spec.origin(reservation.index).z,
            state: 2,
            // The subject's marks go to the overlay while it is hovered; at rest a rejected subject wears its badge.
            marks: if subject && pick.rejected() && !pick.hovered() { 16 } else { 0 },
            outline_opacity: 0.0,
            tier: Tier::Medium as u32,
            ..Default::default()
        };
        if subject {
            i.band = band_c;
            i.edge = band_e;
        }
        instances.push(i);
    }
    let halos: Vec<Instance> = instances.iter().filter(|i| i.edge[2] > 0.0)
        .map(|i| Instance { kind: HALO, edge: [i.edge[0], i.edge[1], i.edge[2], halo_margin(scale)], ..*i }).collect();
    let all: Vec<Instance> = halos.into_iter().chain(instances).collect();
    let glyphs = production::make(&r.ui, &gpu.instance, &gpu.device, &gpu.queue, scale, production::Palette::theme(&r.ui))
        .expect("the app's badge page");
    let pages = pass.bind_pages_with_glyphs(store.view(), &glyphs);
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    let style = Style {
        scale,
        cell_fill: if glass { [0.0, 0.0, 0.0, 0.32] } else { [20.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0, 1.0] },
        ..Style::default()
    };
    let target = pass.encode(&gpu.queue, &mut enc, device, style, &all, [None, Some(&pages), None, None]).expect("the roll's picture").clone();
    gpu.queue.submit([enc.finish()]);
    r.ui.set_roll_picture(Image::try_from(target).expect("the Library's texture"));
    let (x, y) = place(4);
    let c = [(x * scale).round(), (y * scale).round(), (cw * scale).round(), (ch * scale).round()];
    if pick.hovered() {
        r.ui.set_roll_hover_x(at.x + c[0] / scale);
        r.ui.set_roll_hover_y(at.y + c[1] / scale);
        r.ui.set_roll_hover_w(c[2] / scale);
        r.ui.set_roll_hover_h(c[3] / scale);
        r.ui.set_roll_hover_format("JPG".into());
        r.ui.set_roll_hover_name("p000004.jpg".into());
        r.ui.set_roll_hover_short_name("000004".into());
        r.ui.set_roll_hover_reject(pick.rejected());
        r.ui.set_roll_hover_chosen(pick.chosen());
        r.ui.set_ctrl_held(pick == Pick::Ghost);
        r.ui.set_roll_hover_on(true);
    }
    let pixels = if glass {
        let _ = r.draw_with(gpu, &state, Some((&edge, true)));
        super::stage_look_c2::settle(gpu, &r, &edge)
    } else {
        r.draw(gpu, &state)
    };
    let cell = [((at.x * scale).round() + c[0]) as u32, ((at.y * scale).round() + c[1]) as u32, c[2] as u32, c[3] as u32];
    write(folder, name, &pixels, phys, cell);
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
}

fn grid(gpu: &Gpu, name: &str, scale: f32, glass: bool, pick: Pick, folder: &Path) {
    let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
    let r = rig(gpu, scale, phys);
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    if glass {
        edge.attach(&r.ui);
    }
    // The subject is the grid's sixth tile (its middle row, between two neighbours).
    let subject = 5usize;
    let items: Vec<FilmItem> = (0..12usize).map(|i| FilmItem {
        thumb: picture(120, 80, 100 + i as u32), number: (i + 1).to_string().into(), badge: "JPG".into(),
        valid: true, idx: i as i32, current: false,
        selected: i == subject && pick.chosen(),
        reject: i == subject && pick.rejected(),
        ..Default::default()
    }).collect();
    r.ui.set_cur_idx(if pick == Pick::ChosenCurrent { subject as i32 } else { 11 });
    r.ui.set_grid_items(slint::ModelRc::new(slint::VecModel::from(items)));
    r.ui.set_ctrl_held(pick == Pick::Ghost);
    let state = State { name: "b5pick-grid", grid: true, film: false, ..BASE };
    let _ = r.draw_with(gpu, &state, glass.then_some((&edge, true)));
    let tile = E::find_by_element_type_name(&r.ui, "GridThumb").nth(subject).expect("the subject tile");
    let (at, size) = (tile.absolute_position(), tile.size());
    let point = if pick.hovered() {
        slint::LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height - 20.0)
    } else {
        slint::LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height + 300.0)
    };
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: point });
    let pixels = if glass {
        let _ = r.draw_with(gpu, &state, Some((&edge, true)));
        super::stage_look_c2::settle(gpu, &r, &edge)
    } else {
        r.draw(gpu, &state)
    };
    let cell = [(at.x * scale).round() as u32, (at.y * scale).round() as u32, (size.width * scale).round() as u32, (size.height * scale).round() as u32];
    write(folder, name, &pixels, phys, cell);
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
}

pub fn run(gpu: &Gpu, folder: &Path, picks: &[Pick]) {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    for (look, glass) in [("new-glass", true), ("legacy-blur", false)] {
        for (pct, scale) in [("100", 1.0f32), ("150", 1.5)] {
            for &pick in picks {
                roll(gpu, &format!("roll-{}-{look}-{pct}", pick.word()), scale, glass, pick, folder);
                grid(gpu, &format!("grid-{}-{look}-{pct}", pick.word()), scale, glass, pick, folder);
            }
        }
    }
}

/// Part A's states.
pub const PART_A: &[Pick] = &[Pick::Chosen, Pick::ChosenHover, Pick::Ghost, Pick::ChosenCurrent, Pick::ChosenRejected];
/// Part C's states.
pub const PART_C: &[Pick] = &[Pick::Rejected, Pick::RejectedHover];

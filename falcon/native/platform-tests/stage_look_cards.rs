//! B4 step 7b (19 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-B4-step7b-card-labels.md`): the
//! timeline's cards with their label rows and the pointer on a card, pictures only (`FALCON_LOOK_CARDS=<folder>`). The
//! REAL main window drawn offscreen by the patched renderer with the Library shown in Timeline: a roll picture of
//! generated photos drawn by the roll's own GPU pass as month cards (one cover each, one card only in the cloud) or year
//! cards (three covers each), placed as `roll_layout`'s `card_rows` places them in a 1200 px window, with the cards and
//! the year heading handed over as `roll_headings` hands them (whole real pixels of the picture). Frames:
//! - `months`, `years`: the details shown; `months-empty`, `years-empty`: the dates still being read (no details);
//! - `months-hover`, `years-hover`: the pointer on a card; `months-hover-current`, `years-hover-current`: on the card
//!   that holds the current photo (its blue line);
//! - `months-longest`: the longest words Rust makes on the narrowest card ("September", "300,000 photos · only in the
//!   cloud").
//!   The new glass at 100 % and 150 %, legacy blur at 100 %. Each frame is written to the folder as raw RGBA
//!   (`<name>.rgba`, with `<name>.size`: the device width and height, then in device pixels x, y, w, h each: the shown
//!   card's picture, its label row, its name, its detail; then 1 or 0: the bottom bar's size switch is in the window) for
//!   the main session to look at; it checks nothing. Generated pictures only.

use super::stage_look_edge::EdgeRun;
use super::*;
use falcon_gpu::roll::{cover_uv, year_card_parts, Instance, RollRenderer, Style, Tier, MONTH_CARD, YEAR_CARD};
use falcon_gpu::roll_pages::{PageStore, PhotoKey};
use falcon_ui::{RollCard, RollHead};
use i_slint_backend_testing::ElementHandle as E;
use slint::{Model, ModelRc, VecModel};
use std::path::Path;

#[path = "../src/roll_badges.rs"]
mod production;

/// `roll_layout`'s card sizes and row pitches, and the cards' left edge in a 1200 px window (two Months columns, one
/// Years column, centred).
const MONTH: (f32, f32, f32) = (388.0, 258.0, 322.0);
const YEAR: (f32, f32, f32) = (784.0, 396.0, 434.0);
const LEFT: f32 = 208.0;
const ACROSS: f32 = 396.0;
const PHOTO: (u32, u32) = (256, 170);

fn device_box(e: Option<E>, scale: f32) -> [f32; 4] {
    e.map_or([0.0; 4], |e| {
        let (p, s) = (e.absolute_position(), e.size());
        [(p.x * scale).round(), (p.y * scale).round(), (s.width * scale).round(), (s.height * scale).round()]
    })
}

struct Card {
    name: &'static str,
    detail: &'static str,
    cloud: bool,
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
    let state = State { name: "cards", film: false, ..BASE };
    let _ = r.draw_with(gpu, &state, glass.then_some((&edge, true)));
    let image = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the Library's picture");
    let size = image.size();
    let device = [(size.width * scale).round() as u32, (size.height * scale).round() as u32];
    let reach = r.ui.get_under_top();
    let glyphs = production::make(&r.ui, &gpu.instance, &gpu.device, &gpu.queue, scale, production::Palette::theme(&r.ui))
        .expect("the app's badge page");
    let mut pass = RollRenderer::new(&gpu.device);
    let mut store = PageStore::new(&gpu.device, Tier::Medium, 16).expect("picture pages");
    let keys: Vec<_> = (0..16u32).map(|i| (PhotoKey { folder: 0, row: i }, u64::from(i))).collect();
    store.slots.set_view(&keys);
    // Sixteen generated covers in the store, by key.
    let mut covers = Vec::new();
    for (i, key) in keys.iter().enumerate() {
        let reservation = store.slots.reserve(key.0, key.1).expect("picture slot");
        let photo = super::picture(PHOTO.0, PHOTO.1, i as u32 + 140).to_rgba8().expect("generated photo");
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: store.texture(),
                mip_level: 0,
                origin: store.spec.origin(reservation.index),
                aspect: wgpu::TextureAspect::All,
            },
            photo.as_bytes(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(PHOTO.0 * 4), rows_per_image: Some(PHOTO.1) },
            wgpu::Extent3d { width: PHOTO.0, height: PHOTO.1, depth_or_array_layers: 1 },
        );
        covers.push((store.image_uv(reservation, [PHOTO.0, PHOTO.1]).expect("photo UV"), store.spec.origin(reservation.index).z));
    }
    let pages = pass.bind_pages_with_glyphs(store.view(), &glyphs);
    let style = Style {
        scale,
        cell_fill: if glass { [0.0, 0.0, 0.0, 0.32] } else { [20.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0, 1.0] },
        ..Style::default()
    };
    // Picture coordinates (app px from the picture's top, which is `reach` above the roll's): Months, the year's 24 px
    // heading and 26 px, then the cards; Years, the cards from the top.
    let head = reach + 8.0;
    let rect = |year: bool, k: usize| -> [f32; 4] {
        let (w, h, pitch) = if year { YEAR } else { MONTH };
        let (x, y) = if year { (LEFT, head + k as f32 * pitch) } else { (LEFT + (k % 2) as f32 * ACROSS, head + 50.0 + (k / 2) as f32 * pitch) };
        let (l, t) = ((x * scale).round(), (y * scale).round());
        [l, t, ((x + w) * scale).round() - l, ((y + h) * scale).round() - t]
    };
    // One state of the roll: the cards' pictures (the current one with its blue line), the cards and the heading.
    let mut show = |year: bool, cards: &[Card], current: Option<usize>, details: bool| {
        let mut instances = Vec::new();
        let mut next = 0;
        for (k, c) in cards.iter().enumerate() {
            let cell = rect(year, k);
            let whole = [0.0, 0.0, cell[2], cell[3]];
            let on = current == Some(k);
            let base = Instance {
                cell,
                kind: if year { YEAR_CARD } else { MONTH_CARD },
                current: u32::from(on),
                outline_opacity: if on { 1.0 } else { 0.0 },
                tier: Tier::Medium as u32,
                ..Default::default()
            };
            if c.cloud {
                instances.push(Instance { photo: whole, clip: whole, date_state: 2, ..base });
                continue;
            }
            let parts = year_card_parts([cell[2], cell[3]], scale);
            for part in parts.iter().take(if year { 3 } else { 1 }) {
                let (photo, clip) = if year { (part.photo, part.clip) } else { (whole, whole) };
                let (uv, layer) = covers[next % covers.len()];
                next += 1;
                instances.push(Instance { photo, clip, uv: cover_uv(uv, [PHOTO.0, PHOTO.1], [photo[2], photo[3]]), layer, state: 2, ..base });
            }
        }
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        let target = pass
            .encode(&gpu.queue, &mut enc, device, style, &instances, [None, Some(&pages), None, None])
            .expect("the roll's picture")
            .clone();
        gpu.queue.submit([enc.finish()]);
        r.ui.set_roll_picture(Image::try_from(target).expect("the Library's texture"));
        let model: Vec<RollCard> = cards
            .iter()
            .enumerate()
            .map(|(k, c)| {
                let p = rect(year, k);
                RollCard {
                    x: p[0] / scale, y: p[1] / scale, w: p[2] / scale, h: p[3] / scale,
                    name: c.name.into(), detail: if details { c.detail } else { "" }.into(), year,
                }
            })
            .collect();
        r.ui.set_roll_cards(ModelRc::new(VecModel::from(model)));
        if year {
            r.ui.set_roll_heads(ModelRc::default());
            r.ui.set_roll_head_tops(ModelRc::default());
        } else {
            let (x, w) = ((LEFT * scale).round() as i32, (((LEFT + ACROSS + MONTH.0) * scale).round() - (LEFT * scale).round()) as i32);
            r.ui.set_roll_heads(ModelRc::new(VecModel::from(vec![RollHead { name: "2026".into(), detail: if details { "4305 photos" } else { "" }.into(), x, w, ..Default::default() }])));
            r.ui.set_roll_head_tops(ModelRc::new(VecModel::from(vec![(head * scale).round() as i32])));
        }
        r.ui.set_roll_timeline(true);
        r.ui.set_roll_timeline_level(if year { 3 } else { 2 });
    };
    // The pointer on card `k` (or off every card), as `roll_hover.rs` hands it over: the card's rectangle in window px,
    // empty words.
    let hover = |year: bool, k: Option<usize>, current: bool| {
        let stage = E::find_by_element_id(&r.ui, "MainWindow::rollstage").next().expect("the roll").absolute_position();
        if let Some(k) = k {
            let p = rect(year, k);
            r.ui.set_roll_hover_x(stage.x + p[0] / scale);
            r.ui.set_roll_hover_y(stage.y + p[1] / scale - reach);
            r.ui.set_roll_hover_w(p[2] / scale);
            r.ui.set_roll_hover_h(p[3] / scale);
            r.ui.set_roll_hover_format("".into());
            r.ui.set_roll_hover_name("".into());
            r.ui.set_roll_hover_short_name("".into());
            r.ui.set_roll_hover_path("".into());
        }
        r.ui.set_roll_hover_current(current);
        r.ui.set_roll_hover_card(k.is_some());
        r.ui.set_roll_hover_on(k.is_some());
    };
    let frame = |name: &str, label: usize| {
        let pixels = if glass {
            let _ = r.draw_with(gpu, &state, Some((&edge, true)));
            super::stage_look_c2::settle(gpu, &r, &edge)
        } else {
            r.draw(gpu, &state)
        };
        let nth = |id: &str| device_box(E::find_by_element_id(&r.ui, id).nth(label), scale);
        let stage = device_box(E::find_by_element_id(&r.ui, "RollStage::rollimage").next(), scale);
        let card = r.ui.get_roll_cards().row_data(label).expect("the card");
        let card = [stage[0] + (card.x * scale).round(), stage[1] + (card.y * scale).round(), (card.w * scale).round(), (card.h * scale).round()];
        let switch = u32::from(E::find_by_element_id(&r.ui, "LibraryBottomBar::sizeswitch").next().is_some_and(|e| e.computed_opacity() > 0.0 && e.size().width > 0.0));
        let name = format!("{name}-{look}");
        std::fs::write(folder.join(format!("{name}.rgba")), &pixels).expect("a frame");
        let mut size = format!("{} {}", phys.0, phys.1);
        for v in card.iter().chain(nth("RollStage::cardlabel").iter()).chain(nth("CardLabel::cardname").iter()).chain(nth("CardLabel::carddetail").iter()) {
            size += &format!(" {v}");
        }
        size += &format!(" {switch}");
        std::fs::write(folder.join(format!("{name}.size")), size).expect("its size");
        println!("CARDS {name}: card {card:?}, row {:?}, name {:?}, detail {:?}, size switch shown {switch}",
            nth("RollStage::cardlabel"), nth("CardLabel::cardname"), nth("CardLabel::carddetail"));
    };
    // The pointer rests off the cards, the bar and every control (the roll's lower right corner); the four levels are
    // ready, as `RollView::wire_timeline` sets them.
    r.ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(1150.0, 790.0) });
    r.ui.set_roll_levels_ready(4);
    let months = [
        Card { name: "September", detail: "412 photos", cloud: false },
        Card { name: "October", detail: "86 photos (only in the cloud)", cloud: true },
        Card { name: "November", detail: "3806 photos", cloud: false },
        Card { name: "December", detail: "1 photo", cloud: false },
    ];
    let years = [
        Card { name: "2026", detail: "4305 photos", cloud: false },
        Card { name: "2025", detail: "12840 photos", cloud: false },
    ];
    show(false, &months, Some(2), true);
    hover(false, None, false);
    frame("months", 1);
    show(false, &months, Some(2), false);
    frame("months-empty", 0);
    show(false, &months, Some(2), true);
    hover(false, Some(0), false);
    frame("months-hover", 0);
    hover(false, Some(2), true);
    frame("months-hover-current", 2);
    hover(false, None, false);
    let longest = [Card { name: "September", detail: "300000 photos (only in the cloud)", cloud: false }];
    show(false, &longest, None, true);
    frame("months-longest", 0);
    show(true, &years, Some(1), true);
    frame("years", 0);
    show(true, &years, Some(1), false);
    frame("years-empty", 0);
    show(true, &years, Some(1), true);
    hover(true, Some(0), false);
    frame("years-hover", 0);
    show(true, &years, Some(0), true);
    hover(true, Some(0), true);
    frame("years-hover-current", 0);
    hover(true, None, false);
    r.ui.set_roll_timeline(false);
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

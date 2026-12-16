//! THE FRONT PAGE OF FOLDER CARDS: THE OWNER'S SHEET'S FRAMES (`FALCON_LOOK_FRONTPAGE=<folder>`, 29 November 2026). It
//! checks nothing. At 150 %, the real window drawn offscreen: a year's front page in a 4K window ("Glass pills"); an
//! event's page with the Back button in "Glass pills", "Dark pills", "Today" and in legacy blur (where the pointer rests
//! on it and its tooltip shows: the old look's own tooltip, no new glass); the year's page in 1200 and 960 px windows;
//! the year's page as it fills in (its cards by name only first, and a page part counted, when the dump caught one);
//! and the page's pair of buttons in its shorter forms: under a long folder name in the 960 px window ("Open in" and
//! the icon), and with a heading narrower than any window of the app gives (the icons alone).
//!
//! THE CARDS are the app's own: `FALCON_LOOK_FRONTPAGE_DATA=<folder>` holds what the real folder facts service gave the
//! real page wiring for a generated year (`page-<set>.txt` and each cover's picture, written by
//! `front_page_wiring_tests::dump_the_page_for_the_sheet`).
//!
//! THE BAR'S GLASS is the app's shader on the graphics card (`stage_look_tbways::Lane`, planned in the window's hook). The
//! page has no glass. Each frame `<name>.rgba` has `<name>.txt`: the frame's size, the scale, and the page's top left
//! in real pixels.

use super::stage_look_tbways::{setup_at, Bg, Lane};
use super::*;
use crate::title_row::{self, Crumb};
use falcon_ui::{FolderLine, FolderMark, FrontBlock, FrontCard, FrontCell, FrontCover, FrontRect, TbGlass, TbPiece};
use i_slint_backend_testing::ElementHandle as E;
use slint::{ModelRc, VecModel};
use std::path::Path;

const SCALE: f32 = 1.5;

fn rect(s: &str) -> FrontRect {
    let v: Vec<f32> = s.split(' ').map(|x| x.parse().expect("a number")).collect();
    FrontRect { x: v[0], y: v[1], w: v[2], h: v[3] }
}

/// The page the wiring made (`page-<set>.txt`).
pub(super) struct Page {
    name: String,
    detail: String,
    content_h: f32,
    grid_x: f32,
    grid_w: f32,
    pub(super) cards: Vec<FrontCard>,
}

fn page(dir: &Path, set: &str) -> Page {
    parse(dir, set, &std::fs::read_to_string(dir.join(format!("page-{set}.txt"))).expect("the dumped page"))
}

/// The cards of a dump (`C` a card, `S` each cover slot, its picture in `<set>-<card>-<slot>.rgba` beside it, `B` each
/// block, with its cloud when the dump carries one), and the page's own line (`P`); other lines are skipped (the start
/// screen's dump, `stage_look_pins.rs`, adds its own).
pub(super) fn parse(dir: &Path, set: &str, text: &str) -> Page {
    let mut p = Page { name: String::new(), detail: String::new(), content_h: 0.0, grid_x: 0.0, grid_w: 0.0, cards: Vec::new() };
    let mut covers: Vec<FrontCover> = Vec::new();
    let mut blocks: Vec<FrontBlock> = Vec::new();
    let flush = |p: &mut Page, covers: &mut Vec<FrontCover>, blocks: &mut Vec<FrontBlock>| {
        if let Some(c) = p.cards.last_mut() {
            c.covers = ModelRc::new(VecModel::from(std::mem::take(covers)));
            c.blocks = ModelRc::new(VecModel::from(std::mem::take(blocks)));
        }
    };
    for ln in text.lines() {
        let f: Vec<&str> = ln.split('\t').collect();
        let n = |k: usize| f[k].parse::<f32>().expect("a number");
        let i = |k: usize| f[k].parse::<i32>().expect("a whole number");
        match f[0] {
            "P" => {
                p.name = f[1].into();
                p.detail = f[2].into();
                p.content_h = n(3);
                p.grid_x = n(4);
                p.grid_w = n(5);
            }
            "C" => {
                flush(&mut p, &mut covers, &mut blocks);
                let marks: Vec<FolderMark> = f[7]
                    .split(',')
                    .filter(|m| !m.is_empty())
                    .map(|m| {
                        let (at, reject) = m.split_once(':').expect("a mark");
                        FolderMark { at: at.parse().expect("a place"), reject: reject == "1" }
                    })
                    .collect();
                p.cards.push(FrontCard {
                    line: FolderLine {
                        name: f[1].into(),
                        path: format!("D:\\Photos\\2026\\{}", f[1]).into(),
                        readable: true,
                        counted: true,
                        photos: i(10),
                        marks: ModelRc::new(VecModel::from(marks)),
                        picks: i(8),
                        rejects: i(9),
                        ..Default::default()
                    },
                    look: i(2),
                    count: f[3].into(),
                    at: rect(f[4]),
                    bar_y: n(5),
                    button_y: n(6),
                    ..Default::default()
                });
            }
            "S" => {
                let (w, h) = (f[3].parse::<u32>().expect("a width"), f[4].parse::<u32>().expect("a height"));
                let picture = if w > 0 {
                    let (c, s) = (p.cards.len() - 1, covers.len());
                    let px = std::fs::read(dir.join(format!("{set}-{c}-{s}.rgba"))).expect("a cover's picture");
                    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&px, w, h))
                } else {
                    Image::default()
                };
                covers.push(FrontCover { state: i(1), at: rect(f[2]), picture });
            }
            "B" => {
                let cells: Vec<FrontCell> = f[10]
                    .split(';')
                    .filter(|c| !c.is_empty())
                    .map(|c| {
                        let (r, k) = c.split_once(':').expect("a cell");
                        FrontCell { at: rect(r), kind: k.parse().expect("a kind") }
                    })
                    .collect();
                blocks.push(FrontBlock {
                    name: f[1].into(),
                    path: "".into(),
                    kind: i(2),
                    plus: i(3),
                    at: rect(f[4]),
                    glyph: rect(f[5]),
                    more: i(6),
                    more_at: rect(f[7]),
                    more_size: n(8),
                    chev: rect(f[9]),
                    cloud: f.get(11).map(|c| rect(c)).unwrap_or_default(),
                    cells: ModelRc::new(VecModel::from(cells)),
                });
            }
            _ => {}
        }
    }
    flush(&mut p, &mut covers, &mut blocks);
    p
}

/// The row's names for a folder (its parts after the drive `D:`).
fn crumbs(parts: &[&str]) -> Vec<Crumb> {
    let mut path = String::from("D:\\");
    let mut v = vec![Crumb { text: "D:".into(), path: path.clone(), file: false }];
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            path.push('\\');
        }
        path.push_str(p);
        v.push(Crumb { text: (*p).into(), path: path.clone(), file: false });
    }
    v
}

/// Five frames a minute apart (every animation ends), the row decided before each; the last.
pub(super) fn frames(gpu: &Gpu, r: &Rig, lane: &Lane, edge_on: bool) -> Vec<u8> {
    let mut px = Vec::new();
    for _ in 0..5 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        title_row::tick(&r.ui, None, None);
        lane.before_edge(&r.ui, edge_on);
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        lane.after_edge();
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let _ = lane.edge.edge.borrow_mut().collect(true);
        px = read_rgba(gpu, &r.target);
    }
    px
}

pub(super) fn point(r: &Rig, x: f32, y: f32) {
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
}

/// One window on a front page: its size (app px), the bar's way, the look (`glass`: the new glass; else legacy blur),
/// the folder's parts after the drive, the page, and the Back button's folder ("" none).
fn shoot(gpu: &Gpu, out: &Path, name: &str, logical: (u32, u32), way: i32, glass: bool, parts: &[&str], p: &Page, back: &str, hover_back: bool) {
    let phys = ((logical.0 as f32 * SCALE) as u32, (logical.1 as f32 * SCALE) as u32);
    let r = setup_at(gpu, SCALE, phys, false, Bg::None);
    r.ui.global::<TbGlass>().set_pieces(ModelRc::new(VecModel::from(vec![TbPiece::default(); 9])));
    let lane = Lane::new(gpu, &r, SCALE);
    lane.plan_in_hook(&r.ui);
    r.ui.set_glass_on(glass);
    r.ui.set_stage_under_on(glass);
    r.ui.set_title_bar_way(way);
    r.ui.set_welcome_open(false);
    r.ui.set_empty_state(true);
    r.ui.set_count_all(0);
    r.ui.set_film_visible(false);
    r.ui.set_path_text(format!("D:\\{}", parts.join("\\")).into());
    title_row::wire(&r.ui);
    title_row::set_crumbs(&r.ui, &crumbs(parts));
    r.ui.set_front_page_folder(format!("D:\\{}", parts.join("\\")).into());
    r.ui.set_front_page_name(p.name.as_str().into());
    r.ui.set_nav_back_on(!back.is_empty());
    r.ui.set_nav_back_label(back.into());
    r.ui.set_front_detail(p.detail.as_str().into());
    r.ui.set_front_content_h(p.content_h);
    r.ui.set_front_grid_x(p.grid_x);
    r.ui.set_front_grid_w(p.grid_w);
    r.ui.set_front_cards(ModelRc::new(VecModel::from(p.cards.clone())));
    r.ui.set_front_scroll_y(0.0);
    r.adapter.window.dispatch_event(WindowEvent::PointerExited);
    let _ = frames(gpu, &r, &lane, glass);
    if hover_back {
        let e = E::find_by_element_id(&r.ui, "MainToolbar::navpair").next().expect("Back and Forward");
        let (pos, size) = (e.absolute_position(), e.size());
        point(&r, pos.x + size.width / 4.0, pos.y + size.height / 2.0);
    }
    let px = frames(gpu, &r, &lane, glass);
    std::fs::write(out.join(format!("{name}.rgba")), &px).expect("a frame");
    let size = r.target.size();
    let (px0, py0) = (r.ui.get_front_view_x() * SCALE, r.ui.get_front_view_y() * SCALE);
    let back_at = E::find_by_element_id(&r.ui, "MainToolbar::navpair")
        .next()
        .map(|e| format!(" {} {} {} {}", e.absolute_position().x * SCALE, e.absolute_position().y * SCALE, e.size().width * SCALE, e.size().height * SCALE))
        .unwrap_or_default();
    std::fs::write(out.join(format!("{name}.txt")), format!("{} {} {SCALE} {px0} {py0}{back_at}\n", size.width, size.height)).expect("its place");
    println!("FRONTPAGE: {name}: {} x {}, the page at {px0} {py0}", size.width, size.height);
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
}

pub fn run(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("the frames' folder");
    let data = std::path::PathBuf::from(std::env::var_os("FALCON_LOOK_FRONTPAGE_DATA").expect("FALCON_LOOK_FRONTPAGE_DATA: the dumped page's folder"));
    let year = ["Photos", "2026"];
    let wide = page(&data, "year-2560");
    shoot(gpu, out, "year-4k", (2560, 1440), 1, true, &year, &wide, "", false);
    // The page as it fills in (written only when the dump caught it).
    for set in ["year-names", "year-mid"] {
        if data.join(format!("page-{set}.txt")).exists() {
            shoot(gpu, out, set, (2560, 1440), 1, true, &year, &page(&data, set), "", false);
        }
    }
    let event = page(&data, "event");
    let ev = ["Photos", "2026", "2026-02-11 Islands"];
    shoot(gpu, out, "event-glass", (1600, 1000), 1, true, &ev, &event, "2026", false);
    shoot(gpu, out, "event-dark", (1600, 1000), 2, true, &ev, &event, "2026", false);
    shoot(gpu, out, "event-legacy-tip", (1600, 1000), 0, false, &ev, &event, "2026", true);
    shoot(gpu, out, "event-today", (1600, 1000), 0, true, &ev, &event, "2026", false);
    shoot(gpu, out, "year-1200", (1200, 800), 1, true, &year, &page(&data, "year-1200"), "", false);
    shoot(gpu, out, "year-960", (960, 800), 1, true, &year, &page(&data, "year-960"), "", false);
    let mut long = page(&data, "year-960");
    long.name = "2026 Lighthouse coast and the islands, every camera".into();
    shoot(gpu, out, "year-960-long", (960, 800), 1, true, &year, &long, "", false);
    long.grid_w = 200.0;
    shoot(gpu, out, "year-960-narrow", (960, 800), 1, true, &year, &long, "", false);
    println!("FRONTPAGE: frames written to {}", out.display());
}

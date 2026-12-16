//! THE PINNED FOLDERS ON THE START SCREEN: THE OWNER'S SHEET'S FRAMES (`FALCON_LOOK_PINS=<folder>`, 29 November 2026).
//! It checks nothing. At 150 %, the real window drawn offscreen: three pins and the "+" in a 4K window (the new glass's
//! "Glass pills", and legacy blur); nine pins at 1600 x 1000 and in the smallest window; the card under the pointer
//! (on its cover, and on its × with the tooltip "Unpin", in legacy blur as the front page's sheet shows a tooltip); one
//! pin away; no pins (both looks); a pinned card with a block whose photos are all only in the cloud, and the same
//! block on a front page card; the title bar's folder menu with its pin row in both states.
//!
//! THE CARDS are the app's own: `FALCON_LOOK_PINS_DATA=<folder>` holds what the real folder facts service gave the
//! real start screen state for generated folders (`pins-<set>.txt`: the rows' height, the "+"'s place and its dashes,
//! then each card's place and the card as drawn; each cover's picture beside it; `cloud.txt`), written by
//! `pinned_folders::screen::start_screen_tests::dump_the_pins_for_the_sheet`.
//!
//! THE BAR'S GLASS is the app's shader on the graphics card (`stage_look_tbways::Lane`); the start screen has no glass.
//! THE MENU'S GLASS is the Python real glass's, from the frames `stage_look_rowmenu`'s `Shot::menu` writes. Each start
//! screen frame `<name>.rgba` has `<name>.txt`: the frame's size and the scale, then one line a part in real pixels
//! (`card <i>`, `plus`, `tip`).

use super::stage_look_frontpage::{frames, parse, point};
use super::stage_look_tbways::{setup_at, Bg, Lane};
use super::*;
use crate::title_row;
use falcon_ui::{FrontCard, FrontRect, PinnedFolderCard, TbGlass, TbPiece};
use glass_registry::GlassId;
use i_slint_backend_testing::ElementHandle as E;
use slint::{ModelRc, VecModel};
use std::path::Path;

const SCALE: f32 = 1.5;

fn rect(s: &str) -> FrontRect {
    let v: Vec<f32> = s.split(' ').map(|x| x.parse().expect("a number")).collect();
    FrontRect { x: v[0], y: v[1], w: v[2], h: v[3] }
}

/// The start screen as the dump laid it out: the cards (each with its path), their places, the "+" and the rows' height.
pub(super) struct Pins {
    cards: Vec<PinnedFolderCard>,
    places: Vec<FrontRect>,
    plus: FrontRect,
    dashes: String,
    rows_h: f32,
}

pub(super) fn pins(dir: &Path, set: &str, file: &str) -> Pins {
    let text = std::fs::read_to_string(dir.join(file)).expect("the dumped start screen");
    let drawn: Vec<FrontCard> = parse(dir, set, &text).cards;
    let mut p = Pins { cards: Vec::new(), places: Vec::new(), plus: FrontRect::default(), dashes: String::new(), rows_h: 0.0 };
    let mut paths = Vec::new();
    for ln in text.lines() {
        let f: Vec<&str> = ln.split('\t').collect();
        match f[0] {
            "Q" => {
                p.rows_h = f[1].parse().expect("a height");
                p.plus = rect(f[2]);
                p.dashes = f[3].into();
            }
            "L" => {
                p.places.push(rect(f[1]));
                paths.push(f[2].to_string());
            }
            _ => {}
        }
    }
    for (card, path) in drawn.into_iter().zip(paths) {
        p.cards.push(PinnedFolderCard { name: card.line.name.clone(), path: path.into(), card, ..Default::default() });
    }
    p
}

/// A start screen window `logical` app px (the new glass's "Glass pills" when `glass`, else legacy blur) showing `p`.
pub(super) fn window(gpu: &Gpu, logical: (u32, u32), glass: bool, p: &Pins) -> (Rig, Lane) {
    window_at(gpu, logical, SCALE, glass, p)
}

/// [`window`] at `scale`.
fn window_at(gpu: &Gpu, logical: (u32, u32), scale: f32, glass: bool, p: &Pins) -> (Rig, Lane) {
    let phys = ((logical.0 as f32 * scale) as u32, (logical.1 as f32 * scale) as u32);
    let r = setup_at(gpu, scale, phys, false, Bg::None);
    r.ui.global::<TbGlass>().set_pieces(ModelRc::new(VecModel::from(vec![TbPiece::default(); 9])));
    // Legacy blur's frames through the legacy lane (`Lane::new` sets the new glass before every frame).
    let lane = if glass { Lane::new(gpu, &r, scale) } else { Lane::legacy(gpu, &r, scale) };
    lane.plan_in_hook(&r.ui);
    r.ui.set_glass_on(glass);
    r.ui.set_stage_under_on(glass);
    r.ui.set_title_bar_way(if glass { 1 } else { 0 });
    r.ui.set_welcome_open(false);
    r.ui.set_empty_state(true);
    r.ui.set_count_all(0);
    r.ui.set_film_visible(false);
    r.ui.set_path_text("".into());
    title_row::wire(&r.ui);
    // No folder open: the title bar's folder row is empty (the lane's row is shared on the thread).
    title_row::set_crumbs(&r.ui, &[]);
    r.ui.set_front_page_folder("".into());
    r.ui.set_start_screen_shown(true);
    r.ui.set_pinned_folder_cards(ModelRc::new(VecModel::from(p.cards.clone())));
    r.ui.set_pinned_card_places(ModelRc::new(VecModel::from(p.places.clone())));
    r.ui.set_pinned_plus_at(p.plus.clone());
    r.ui.set_pinned_plus_dashes(p.dashes.as_str().into());
    r.ui.set_pinned_rows_h(p.rows_h);
    r.ui.set_pinned_scroll_y(0.0);
    r.adapter.window.dispatch_event(WindowEvent::PointerExited);
    (r, lane)
}

/// A part's place in real pixels.
fn part(e: &E) -> String {
    let (p, s) = (e.absolute_position(), e.size());
    format!("{} {} {} {}", p.x * SCALE, p.y * SCALE, s.width * SCALE, s.height * SCALE)
}

/// The frame as it stands, written with its parts' places.
fn save(gpu: &Gpu, out: &Path, name: &str, r: &Rig, lane: &Lane, glass: bool) {
    let px = frames(gpu, r, lane, glass);
    std::fs::write(out.join(format!("{name}.rgba")), &px).expect("a frame");
    let size = r.target.size();
    let mut text = format!("{} {} {SCALE}\n", size.width, size.height);
    for (i, e) in E::find_by_element_id(&r.ui, "StartScreen::card").enumerate() {
        text += &format!("card {i} {}\n", part(&e));
    }
    for e in E::find_by_element_id(&r.ui, "StartScreen::plus") {
        text += &format!("plus {}\n", part(&e));
    }
    for e in E::find_by_element_id(&r.ui, "FrontPage::card") {
        text += &format!("front {}\n", part(&e));
    }
    for e in E::find_by_element_id(&r.ui, "MainWindow::tiplayer") {
        text += &format!("tip {}\n", part(&e));
    }
    std::fs::write(out.join(format!("{name}.txt")), text).expect("its parts");
    println!("PINS: {name}: {} x {}", size.width, size.height);
}

pub(super) fn end(r: Rig) {
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
}

fn shoot(gpu: &Gpu, out: &Path, name: &str, logical: (u32, u32), glass: bool, p: &Pins) {
    let (r, lane) = window(gpu, logical, glass, p);
    save(gpu, out, name, &r, &lane, glass);
    end(r);
}

/// The first card (a folder of photos), for the pointer's two places on it: its cover and its ×.
fn first_card(r: &Rig) -> (f32, f32, f32, f32) {
    let e = E::find_by_element_id(&r.ui, "StartScreen::card").next().expect("a first card");
    let (p, s) = (e.absolute_position(), e.size());
    (p.x, p.y, s.width, s.height)
}

/// THE PHOTO VIEW'S "COULDN'T READ THIS FOLDER" (GONEFOLDER, 6 December 2026; written beside the Library's own view
/// by `stage_look_bar`'s `FALCON_LOOK_BAR_GONE` run): the start screen headed "Couldn't read this folder", no pins, a
/// `logical` window at `scale` in the look `glass`, with its plain folder as before (`photo-before-<tag>`) and with the
/// folder with an x (`photo-after-<tag>`). Each `<name>.txt`: the frame's size and scale, then the folder's and the
/// heading's places in real pixels (`folder`, `words`, as the Library's shots name them, and a 0 for no corner).
pub(super) fn unreadable(gpu: &Gpu, out: &Path, tag: &str, logical: (u32, u32), scale: f32, glass: bool) {
    let none = Pins { cards: Vec::new(), places: Vec::new(), plus: FrontRect::default(), dashes: String::new(), rows_h: 0.0 };
    for (when, x) in [("before", false), ("after", true)] {
        let (r, lane) = window_at(gpu, logical, scale, glass, &none);
        // An open whose listing failed: a folder is open (the start screen's pins are not shown), its message
        // "Couldn't read this folder" (landing_navigation.rs `set_empty_stage_text`).
        r.ui.set_start_screen_shown(false);
        r.ui.set_empty_text("Couldn't read this folder".into());
        r.ui.set_empty_unreadable(x);
        let name = format!("photo-{when}-{tag}");
        let px = frames(gpu, &r, &lane, glass);
        std::fs::write(out.join(format!("{name}.rgba")), &px).expect("a frame");
        let size = r.target.size();
        let mut text = format!("{} {} {scale}
", size.width, size.height);
        for (id, part) in [("StartScreen::plainfolder", "folder"), ("StartScreen::gonefolder", "folder"), ("StartScreen::heading", "words")] {
            for e in E::find_by_element_id(&r.ui, id) {
                let (p, z) = (e.absolute_position(), e.size());
                text += &format!("{part} {} {} {} {} 0
", p.x * scale, p.y * scale, z.width * scale, z.height * scale);
            }
        }
        std::fs::write(out.join(format!("{name}.txt")), text).expect("its parts");
        println!("PINS: {name}: {} x {}", size.width, size.height);
        end(r);
    }
}

pub fn run(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("the frames' folder");
    let data = std::path::PathBuf::from(std::env::var_os("FALCON_LOOK_PINS_DATA").expect("FALCON_LOOK_PINS_DATA: the dumped start screen's folder"));
    let three = pins(&data, "three", "pins-three.txt");
    shoot(gpu, out, "three-4k", (2560, 1440), true, &three);
    shoot(gpu, out, "three-4k-legacy", (2560, 1440), false, &three);
    shoot(gpu, out, "nine-1600", (1600, 1000), true, &pins(&data, "nine-1600", "pins-nine-1600.txt"));
    let small = pins(&data, "nine-small", "pins-nine-small.txt");
    shoot(gpu, out, "nine-small", (640, 360), true, &small);
    {
        // Scrolled down to the rows (the wheel's place, set as the scroll area's).
        let (r, lane) = window(gpu, (640, 360), true, &small);
        let _ = frames(gpu, &r, &lane, true);
        r.ui.set_pinned_scroll_y(-(r.ui.get_pinned_rows_y() - 24.0));
        save(gpu, out, "nine-small-scrolled", &r, &lane, true);
        end(r);
    }
    shoot(gpu, out, "away", (1600, 1000), true, &pins(&data, "away", "pins-away.txt"));
    let none = pins(&data, "none", "pins-none.txt");
    shoot(gpu, out, "none", (1600, 1000), true, &none);
    shoot(gpu, out, "none-legacy", (1600, 1000), false, &none);
    // The card under the pointer: on its cover; on its × (the tooltip, legacy blur).
    for (name, glass, on_x) in [("hover-cover", true, false), ("hover-x-legacy", false, true)] {
        let (r, lane) = window(gpu, (2560, 1440), glass, &three);
        let _ = frames(gpu, &r, &lane, glass);
        let (x, y, w, _) = first_card(&r);
        if on_x {
            point(&r, x + w - 15.0 + 11.0, y - 7.0 + 11.0);
        } else {
            point(&r, x + w / 2.0, y + 70.0);
        }
        save(gpu, out, name, &r, &lane, glass);
        end(r);
    }
    // The block's cloud: on a pinned card, and the same block on a front page card.
    let cloud = pins(&data, "cloud", "cloud.txt");
    let pinned = cloud.cards[0].clone();
    let w = 1600.0_f32;
    let row_w = pinned.card.at.w + 18.0 + pinned.card.at.w / 3.0;
    let x0 = ((w - row_w) / 2.0).floor();
    let one = Pins {
        cards: vec![pinned.clone()],
        places: vec![FrontRect { x: x0, y: 0.0, w: pinned.card.at.w, h: pinned.card.at.h }],
        plus: FrontRect { x: (x0 + pinned.card.at.w + 18.0).floor(), y: 0.0, w: pinned.card.at.w / 3.0, h: 212.0 * 2.0 / 3.0 },
        dashes: three.dashes.clone(),
        rows_h: pinned.card.at.h,
    };
    shoot(gpu, out, "cloud-pin", (1600, 1000), true, &one);
    {
        let (r, lane) = window(gpu, (1600, 1000), true, &one);
        let mut front = cloud.cards[1].card.clone();
        let fx = ((w - front.at.w) / 2.0).floor();
        front.at = FrontRect { x: fx, y: 100.0, w: front.at.w, h: front.at.h };
        r.ui.set_path_text("D:\\Photos\\2026".into());
        r.ui.set_front_page_folder("D:\\Photos\\2026".into());
        r.ui.set_front_page_name("2026".into());
        r.ui.set_front_detail("1 folder".into());
        r.ui.set_front_content_h(100.0 + front.at.h + 64.0);
        r.ui.set_front_grid_x(fx);
        r.ui.set_front_grid_w(front.at.w);
        r.ui.set_front_cards(ModelRc::new(VecModel::from(vec![front])));
        r.ui.set_front_scroll_y(0.0);
        save(gpu, out, "cloud-front", &r, &lane, true);
        end(r);
    }
    // The title bar's folder menu: its pin row while the folder is not pinned, and while it is.
    let photo = super::stage_look_c2::pic(1500, 1000, &super::stage_look_c2::white);
    let names = super::stage_look_rowmenu::crumbs(&["Pictures", "2026-01-04 Harbour"], Some("IMG_1017.JPG"));
    for (pinned, name) in [(false, "menu-pin"), (true, "menu-unpin")] {
        let s = super::stage_look_rowmenu::window(gpu, (1200, 800), 1, false, &names, &photo);
        let (x, y) = super::stage_look_rowmenu::chevron(&s.r);
        super::stage_look_rowmenu::click(&s.r, x, y);
        // Opening the menu asks Rust again; its answer.
        s.r.ui.set_row_menu_pin_known(true);
        s.r.ui.set_row_menu_pinned(pinned);
        s.menu(out, name, GlassId::RowMenu);
        s.end();
    }
    println!("PINS: frames written to {}", out.display());
}

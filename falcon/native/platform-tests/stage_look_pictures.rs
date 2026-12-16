//! THE LAG ROUND'S PICTURE COUNTS (`FALCON_LOOK_PICTURES=1`, 1 December 2026). It checks nothing and writes no frame: it
//! prints, for five things a person does, how many textures the frame after it made for run-time pictures and their
//! bytes (the vendored renderer's `pictures_created` / `pictures_created_bytes`), how many it took from the card instead
//! (`pictures_shared`), and what is alive and kept on the card afterwards. Each is played twice in the REAL main window
//! drawn offscreen at the owner's size (3840 x 2160 at 150 %): upstream's way, a texture for each element
//! (`set_shared_pictures(false)`: the renderer as it was before the shared pictures), then the shared way.
//!
//! The pictures are generated, of the app's sizes (a thumbnail 256 x 170, a card's cover 480 x 320); the rows are made
//! here, written the way the app's own code writes them (named at each scene), at the owner's counts (82 folders beside
//! each other; a year's front page of 100 cards):
//! - a cold folder's 48 thumbnails landing at once with the grid open (`folder_grid::drain_thumbs`, the strip's and
//!   the grid's rows written with the one image `lookup_thumb` gives both);
//! - one filmstrip step (`filmstrip.rs`: every slot is written with its neighbour's photo), and the step back;
//! - one fold in the Folders panel's tree (`folders_panel.rs`, `refresh`: another set of rows is `set_vec` of all);
//! - the title bar's folder menu opened a second time;
//! - a front page scrolled by one row of cards (`front_page_view.rs`: the held cards are `set_vec` when the first
//!   changes), and scrolled back.

use super::stage_look_rowmenu as rowmenu;
use super::*;
use falcon_ui::{BigGlass, FolderLine, FrontCard, FrontCover, FrontRect, TreeLine};
use i_slint_renderer_femtovg::{
    pictures_created, pictures_created_bytes, pictures_kept_bytes, pictures_live_bytes, pictures_shared, set_shared_pictures,
};
use slint::{Model, ModelRc, VecModel};

const SCALE: f32 = 1.5;
const K4: (u32, u32) = (3840, 2160);

/// What one step cost: textures made, their bytes, textures taken from the card.
struct Cost(u64, u64, u64);

fn counted(f: impl FnOnce()) -> Cost {
    let (c, b, s) = (pictures_created(), pictures_created_bytes(), pictures_shared());
    f();
    Cost(pictures_created() - c, pictures_created_bytes() - b, pictures_shared() - s)
}

fn say(way: &str, what: &str, c: &Cost, alive0: u64) {
    println!(
        "PICTURES {way}: {what}: {} textures made ({} KiB), {} taken from the card; alive since the scene began {} KiB; kept {} KiB",
        c.0,
        c.1 / 1024,
        c.2,
        (pictures_live_bytes() as i64 - alive0 as i64) / 1024,
        pictures_kept_bytes() / 1024
    );
}

/// `n` frames 16 ms apart, as the app draws them.
fn frames(r: &Rig, n: usize) {
    for _ in 0..n {
        CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
        slint::platform::update_timers_and_animations();
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
    }
}

fn thumbs(n: usize, seed: u32) -> Vec<Image> {
    (0..n).map(|i| picture(256, 170, seed + i as u32)).collect()
}

fn tile(idx: usize, thumb: Option<&Image>) -> FilmItem {
    FilmItem {
        thumb: thumb.cloned().unwrap_or_default(),
        number: (idx + 1).to_string().into(),
        badge: "JPG".into(),
        current: idx == 4,
        valid: thumb.is_some(),
        idx: idx as i32,
        ..Default::default()
    }
}

/// The grid open over a cold folder: no thumbnail yet; then 48 land in one tick and both lists' rows are written.
fn landing(gpu: &Gpu, way: &str) {
    let r = rig(gpu, SCALE, K4);
    let photos = thumbs(60, 1000);
    let film = Rc::new(VecModel::from((0..24).map(|i| tile(i, None)).collect::<Vec<_>>()));
    let grid = Rc::new(VecModel::from((0..60).map(|i| tile(i, None)).collect::<Vec<_>>()));
    r.ui.set_film(ModelRc::from(film.clone()));
    r.ui.set_grid_items(ModelRc::from(grid.clone()));
    let _ = r.draw(gpu, &State { name: "grid", grid: true, ..BASE });
    // From here on "alive" is the thumbnails alone (the window's own photo is on the card already).
    let alive0 = pictures_live_bytes();
    let c = counted(|| {
        for (i, photo) in photos.iter().enumerate().take(48) {
            grid.set_row_data(i, tile(i, Some(photo)));
            if i < film.row_count() {
                film.set_row_data(i, tile(i, Some(photo)));
            }
        }
        frames(&r, 2);
    });
    say(way, "48 thumbnails of a cold folder land with the grid open (the strip shows 24 of them too)", &c, alive0);
    r.ui.hide().ok();
}

/// The photo view's filmstrip of 24 tiles steps by one photo, and back.
fn strip_step(gpu: &Gpu, way: &str) {
    let r = rig(gpu, SCALE, K4);
    let photos = thumbs(26, 2000);
    let film = Rc::new(VecModel::from((0..24).map(|i| tile(i, Some(&photos[i]))).collect::<Vec<_>>()));
    r.ui.set_film(ModelRc::from(film.clone()));
    r.ui.set_grid_items(ModelRc::new(VecModel::from(Vec::<FilmItem>::new())));
    let _ = r.draw(gpu, &State { name: "fit", ..BASE });
    // From here on "alive" is what the steps add to the first frame's pictures.
    let alive0 = pictures_live_bytes();
    for (what, first) in [("one filmstrip step (24 tiles, one photo enters)", 1), ("the step back", 0)] {
        let c = counted(|| {
            for k in 0..film.row_count() {
                film.set_row_data(k, tile(first + k, Some(&photos[first + k])));
            }
            frames(&r, 2);
        });
        say(way, what, &c, alive0);
    }
    r.ui.hide().ok();
}

fn folder(i: usize, thumb: &Image, open: bool) -> FolderLine {
    FolderLine {
        name: format!("2026-{:02}-{:02} Event {i}", 1 + i % 12, 1 + i % 28).into(),
        path: format!("D:\\Photos\\2026\\Event {i}").into(),
        open,
        readable: true,
        counted: true,
        photos: 300 + i as i32,
        thumb_valid: true,
        thumb: thumb.clone(),
        ..Default::default()
    }
}

/// The Folders panel over a photo, 82 folders with photos beside each other; one fold takes three rows out, and the
/// app writes the tree's rows whole (`set_vec`).
fn tree_fold(gpu: &Gpu, way: &str) {
    let r = rig(gpu, SCALE, K4);
    let ui = &r.ui;
    let photos = thumbs(82, 3000);
    let line = |i: usize, y: f32| TreeLine {
        shape: 1,
        y,
        h: 54.0,
        chevron_x: -1.0,
        thumb_x: 30.0,
        name_x: 88.0,
        wash_x: 6.0,
        count: (300 + i).to_string().into(),
        line: folder(i, &photos[i], i == 4),
        ..Default::default()
    };
    let all: Vec<TreeLine> = (0..82).map(|i| line(i, 5.0 + i as f32 * 54.0)).collect();
    let rows = Rc::new(VecModel::from(all));
    ui.global::<BigGlass>().set_blocks(ModelRc::new(VecModel::from(vec![falcon_ui::GlassRect::default(); 293])));
    ui.set_motion_ui(false);
    ui.set_film_visible(false);
    ui.set_welcome_open(false);
    ui.set_info_open(false);
    frames(&r, 2);
    let alive0 = pictures_live_bytes();
    ui.set_folders_panel_rows(ModelRc::from(rows.clone()));
    ui.set_folders_panel_content_h(10.0 + 82.0 * 54.0);
    ui.set_folders_panel_open(true);
    let c = counted(|| frames(&r, 3));
    say(way, "the Folders panel opens on 82 folders", &c, alive0);
    let c = counted(|| {
        let folded: Vec<TreeLine> = (0..82).filter(|i| !(5..8).contains(i)).enumerate().map(|(k, i)| line(i, 5.0 + k as f32 * 54.0)).collect();
        rows.set_vec(folded);
        ui.set_folders_panel_content_h(10.0 + 79.0 * 54.0);
        frames(&r, 2);
    });
    say(way, "one fold in the Folders panel's tree", &c, alive0);
    let c = counted(|| {
        ui.set_folders_panel_open(false);
        frames(&r, 3);
        ui.set_folders_panel_open(true);
        frames(&r, 3);
    });
    say(way, "the Folders panel closed and opened again", &c, alive0);
    r.ui.hide().ok();
}

/// The title bar's folder menu over a photo, a parent of 82 folders: opened, closed, opened again.
fn folder_menu(gpu: &Gpu, way: &str) {
    let photos = thumbs(82, 4000);
    let rows: Vec<FolderLine> = (0..82).map(|i| folder(i, &photos[i], i == 4)).collect();
    let name = rows[4].name.to_string();
    let s = rowmenu::window(gpu, (2560, 1440), 1, false, &rowmenu::crumbs(&["Photos", "2026", &name], Some("IMG_1017.JPG")), &picture(1500, 1000, 1));
    s.r.ui.set_row_menu_rows(ModelRc::new(VecModel::from(rows)));
    s.r.ui.set_row_menu_open_at(4);
    let _ = s.frames(true);
    let alive0 = pictures_live_bytes();
    let (x, y) = rowmenu::chevron(&s.r);
    for what in ["the folder menu's first open (82 folders)", "the folder menu's second open"] {
        let c = counted(|| {
            rowmenu::click(&s.r, x, y);
            let _ = s.frames(true);
        });
        say(way, what, &c, alive0);
        if !s.r.ui.get_row_menu_open() {
            println!("PICTURES {way}: THE MENU DID NOT OPEN: the line above counted nothing");
        }
        s.r.ui.set_row_menu_open(false);
        let _ = s.frames(true);
    }
    s.end();
}

/// A year's front page of 100 cards, three covers a card, five cards a row at this width; the app holds the cards within
/// one view above and two below the view and writes the held cards whole when the first one changes.
fn front_page(gpu: &Gpu, way: &str) {
    let r = rig(gpu, SCALE, K4);
    let ui = &r.ui;
    let (cols, card_w, col_gap, cover_h, pitch) = (5usize, 480.0f32, 12.0f32, 212.0f32, 290.0 + 36.0);
    let grid_w = cols as f32 * card_w + (cols - 1) as f32 * col_gap;
    let grid_x = ((2560.0 - grid_w) / 2.0).floor();
    let third = |k: usize| FrontRect { x: k as f32 * (card_w + 4.0) / 3.0, y: 0.0, w: (card_w - 8.0) / 3.0, h: cover_h };
    let cards: Vec<FrontCard> = (0..100)
        .map(|i| FrontCard {
            line: folder(i, &Image::default(), false),
            look: 1,
            count: format!("{} photos", 300 + i).into(),
            at: FrontRect { x: grid_x + (i % cols) as f32 * (card_w + col_gap), y: 100.0 + (i / cols) as f32 * pitch, w: card_w, h: 290.0 },
            bar_y: 246.0,
            button_y: -1.0,
            covers: ModelRc::new(VecModel::from((0..3).map(|k| FrontCover { state: 1, at: third(k), picture: picture(480, 320, 5000 + (i * 3 + k) as u32) }).collect::<Vec<_>>())),
            ..Default::default()
        })
        .collect();
    let view_h = 1440.0 - 100.0;
    let held = |scroll: f32| -> Vec<FrontCard> { cards.iter().filter(|c| c.at.y + c.at.h >= scroll - view_h && c.at.y <= scroll + 2.0 * view_h).cloned().collect() };
    let model = Rc::new(VecModel::from(held(0.0)));
    ui.set_welcome_open(false);
    ui.set_empty_state(true);
    ui.set_count_all(0);
    ui.set_film_visible(false);
    ui.set_front_page_folder("D:\\Photos\\2026".into());
    ui.set_front_page_name("2026".into());
    ui.set_front_content_h(100.0 + 20.0 * pitch + 64.0);
    ui.set_front_grid_x(grid_x);
    ui.set_front_grid_w(grid_w);
    ui.set_front_cards(ModelRc::from(model.clone()));
    let c = counted(|| frames(&r, 2));
    let alive0 = pictures_live_bytes() - c.1;
    say(way, "a year's front page of 100 cards first shown", &c, alive0);
    let scroll_to = |scroll: f32, what: &str| {
        let c = counted(|| {
            ui.set_front_scroll_y(-scroll);
            model.set_vec(held(scroll));
            frames(&r, 2);
        });
        say(way, what, &c, alive0);
    };
    scroll_to(4.0 * pitch, "the front page scrolled to its fifth row");
    // one row on: the first held card changes, so the app writes every held card again
    scroll_to(5.0 * pitch, "the front page scrolled by one row of cards");
    scroll_to(4.0 * pitch, "the front page scrolled back by that row");
    r.ui.hide().ok();
}

pub fn run(gpu: &Gpu) {
    for (shared, way) in [(false, "BEFORE (a texture for each element)"), (true, "AFTER (shared and kept)")] {
        set_shared_pictures(shared);
        landing(gpu, way);
        strip_step(gpu, way);
        tree_fold(gpu, way);
        folder_menu(gpu, way);
        front_page(gpu, way);
    }
    set_shared_pictures(true);
}

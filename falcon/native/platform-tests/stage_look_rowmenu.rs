//! THE TITLE BAR'S FOLDER ROW: THE OWNER'S SHEET'S FRAMES (`FALCON_LOOK_ROWMENU=<folder>`). It checks nothing. At
//! 150 %, in both pill ways ("Glass pills", "Dark pills"), the real window drawn offscreen at the owner's size (a 4K
//! screen at 150 %: 2560 x 1440): the row at rest; the pointer on a middle folder's name and on its "›"; that "›"
//! pressed, its menu open (a year folder's 82 folders, the next folder of the path marked and in view); the "›" after
//! the open folder's parent pressed (the folders beside the open folder with the action rows under them); the last
//! "›" pressed (the folders inside the open folder); the row at rest over an open folder that holds no folders (its
//! own arrow all the same); and in a 960 px window the row at rest and the list behind "…".
//!
//! THE ROWS are the app's own: `FALCON_LOOK_ROWMENU_ROWS=<folder>` holds what the real folder facts service gave the
//! real wiring for generated folders (`rows-short.txt`, `rows-long.txt` and each row's picture, written by
//! `row_menu_wiring_tests::dump_the_rows_for_the_sheet`), and optionally `photo.rgba` + `photo.txt` ("w h"): the
//! picture shown in the photo view (without it the lane's generated one).
//!
//! THE BAR'S GLASS is the app's shader on the graphics card (`stage_look_tbways::Lane`, planned in the window's hook).
//! A MENU'S GLASS is drawn by the Python real glass, so for each menu the lane writes: `<shot>-open` (the frame with
//! the menu's contents on glass that shows nothing: its slot fits, and reads a clear part of the canvas),
//! `<shot>-closed` (the same frame without the menu: what its glass reads below the bar), `<shot>-black` and
//! `<shot>-white` (the same contents over an all-black and an all-white ground with the soft edge off, from which each
//! content pixel's colour and coverage follow exactly), and `<shot>.txt`: the frame's size, the scale and the menu's
//! rectangle and corner in real pixels.

use super::stage_look_tbways::{setup_at, Bg, Lane};
use super::*;
use crate::title_row::{self, Crumb};
use falcon_ui::{FolderLine, FolderMark, GlassSlot};
use glass_registry::GlassId;
use i_slint_backend_testing::ElementHandle as E;
use slint::platform::PointerEventButton;
use slint::Model;
use std::path::Path;

const SCALE: f32 = 1.5;

/// The rows the wiring made (`rows-<set>.txt`: the open folder's place, then one line a row) and the open row's name.
pub(super) fn rows(dir: &Path, set: &str) -> (Vec<FolderLine>, i32, String) {
    let text = std::fs::read_to_string(dir.join(format!("rows-{set}.txt"))).expect("the dumped rows");
    let mut lines = text.lines();
    let open_at: i32 = lines.next().expect("the open folder's place").trim().parse().expect("a place");
    let mut out = Vec::new();
    for (i, ln) in lines.enumerate() {
        let f: Vec<&str> = ln.split('\t').collect();
        let n = |k: usize| f[k].parse::<i32>().expect("a number");
        let marks: Vec<FolderMark> = f[13]
            .split(',')
            .filter(|m| !m.is_empty())
            .map(|m| {
                let (at, reject) = m.split_once(':').expect("a mark");
                FolderMark { at: at.parse().expect("a place"), reject: reject == "1" }
            })
            .collect();
        let (tw, th) = (n(10) as u32, n(11) as u32);
        let thumb = if tw > 0 {
            let px = std::fs::read(dir.join(format!("{set}-{i}.rgba"))).expect("a row's picture");
            Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(&px, tw, th))
        } else {
            Image::default()
        };
        out.push(FolderLine {
            name: f[0].into(),
            path: format!("D:\\{set}\\{}", f[0]).into(),
            open: f[1] == "1",
            readable: f[2] == "1",
            counted: f[3] == "1",
            photos: n(4),
            folders: n(5),
            kind: n(6),
            own: n(7),
            picks: n(8),
            rejects: n(9),
            marks: slint::ModelRc::new(slint::VecModel::from(marks)),
            thumb,
            thumb_valid: tw > 0,
            cloud: f[12] == "1",
            // The folders icon's fact (`only_folders`) is not in this dump: false.
            ..Default::default()
        });
    }
    let name = out.iter().find(|l| l.open).map(|l| l.name.to_string()).expect("the open folder's row");
    (out, open_at, name)
}

/// The row's names for a photo in `dir` (its parts after the drive `D:`).
pub(super) fn crumbs(parts: &[&str], file: Option<&str>) -> Vec<Crumb> {
    let mut path = String::from("D:\\");
    let mut v = vec![Crumb { text: "D:".into(), path: path.clone(), file: false }];
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            path.push('\\');
        }
        path.push_str(p);
        v.push(Crumb { text: (*p).into(), path: path.clone(), file: false });
    }
    if let Some(f) = file {
        v.push(Crumb { text: f.into(), path: format!("{path}\\{f}"), file: true });
    }
    v
}

/// The two menus' slots for this frame: each open menu's slot fits its panel and reads a clear corner of the canvas
/// (the glass shows nothing; the Python real glass draws it).
pub(super) fn slots(r: &Rig, ids: &[GlassId]) {
    for &id in ids {
        let g = glass_registry::report(&r.ui, id).rect;
        let slot = if g.w > 0.0 && g.h > 0.0 {
            GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 2040, clip_y: 504, clip_w: 4, clip_h: 4, x: g.x, y: g.y, w: g.w, h: g.h, gen: 0 }
        } else {
            GlassSlot::default()
        };
        glass_registry::set_slot(&r.ui, id, slot);
    }
}

/// Five frames a minute apart (every animation ends), the row decided (the Library on `lib`, standing at a photo of
/// `outlined`) and the menus' slots set before each; the last.
#[allow(clippy::too_many_arguments)]
fn frames(gpu: &Gpu, r: &Rig, lane: &Lane, lib: Option<&Path>, outlined: Option<&Path>, edge_on: bool, ids: &[GlassId]) -> Vec<u8> {
    let mut px = Vec::new();
    for _ in 0..5 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        title_row::tick(&r.ui, lib, outlined);
        slots(r, ids);
        lane.edge.before(&r.ui, edge_on);
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        lane.edge.after();
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let _ = lane.edge.edge.borrow_mut().collect(true);
        px = read_rgba(gpu, &r.target);
    }
    px
}

fn point(r: &Rig, x: f32, y: f32) {
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
}

pub(super) fn click(r: &Rig, x: f32, y: f32) {
    let position = slint::LogicalPosition::new(x, y);
    point(r, x, y);
    r.adapter.window.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
    r.adapter.window.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
}

/// The centre of the shown row item at the model's place `k` (the items in the bar, left to right).
fn item_centre(r: &Rig, pick: impl Fn(&falcon_ui::TbItem) -> bool) -> (f32, f32) {
    let mut items: Vec<[f32; 4]> = E::find_by_element_type_name(&r.ui, "TbRowItem")
        .map(|e| {
            let (p, s) = (e.absolute_position(), e.size());
            [p.x, p.y, s.width, s.height]
        })
        .filter(|i| i[3] > 0.0 && i[1] < 44.0)
        .collect();
    items.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
    let shown = r.ui.get_tb_row();
    let k = (0..shown.row_count()).find(|&k| shown.row_data(k).is_some_and(|it| pick(&it))).expect("the row's item");
    let i = items.get(k).expect("the item is drawn");
    // 4 px into its name (after the name stand its "›" and the room before the next name)
    (i[0] + 4.0, i[1] + i[3] / 2.0)
}

/// The centre of the "›" (the arrow) after the name of the row's item `pick` chooses: its part begins 4 px after the
/// name and is 16 px wide (`TbRow`).
pub(super) fn arrow_of(r: &Rig, pick: impl Fn(&falcon_ui::TbItem) -> bool) -> (f32, f32) {
    let mut names: Vec<[f32; 4]> = E::find_by_element_id(&r.ui, "TbRowItem::txt")
        .map(|e| {
            let (p, s) = (e.absolute_position(), e.size());
            [p.x, p.y, s.width, s.height]
        })
        .filter(|i| i[3] > 0.0 && i[1] > 1.0 && i[1] < 44.0)
        .collect();
    names.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
    let shown = r.ui.get_tb_row();
    let k = (0..shown.row_count()).find(|&k| shown.row_data(k).is_some_and(|it| pick(&it))).expect("the row's item");
    let n = names.get(k).expect("the item's name is drawn");
    let row = r.ui.global::<falcon_ui::TbRow>();
    (n[0] + n[2] + row.get_name_after() + row.get_arrow_w() / 2.0, n[1] + n[3] / 2.0)
}

/// The arrow of the open folder's parent (its menu: the folders beside the open folder, then the action rows), or the
/// open folder's own where the parent is not in the row, its centre.
pub(super) fn chevron(r: &Rig) -> (f32, f32) {
    let shown: Vec<falcon_ui::TbItem> = r.ui.get_tb_row().iter().collect();
    let a = shown.iter().position(|it| it.active).expect("the open folder in the row");
    let k = if a > 0 && shown[a - 1].kind == 0 { a - 1 } else { a };
    let path = shown[k].path.clone();
    arrow_of(r, |it| it.path == path)
}

fn save(out: &Path, name: &str, px: &[u8]) {
    std::fs::write(out.join(format!("{name}.rgba")), px).expect("a frame");
}

/// What is under the menus in a view: the picture a person sees, or an all-`v` ground for the mattes.
pub(super) struct Ground<'a> {
    gpu: &'a Gpu,
    photo: Image,
    roll: Option<(u32, u32)>,
}

impl Ground<'_> {
    pub(super) fn flat(&self, r: &Rig, v: u8) {
        if let Some((w, h)) = self.roll {
            let tex = super::stage_look_lglass::roll_picture(self.gpu, w, h, 0, SCALE, None);
            let px: Vec<u8> = (0..w * h).flat_map(|_| [v, v, v, 255]).collect();
            self.gpu.queue.write_texture(tex.as_image_copy(), &px, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None }, wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
            r.ui.set_roll_picture(Image::try_from(tex).expect("a flat roll"));
        } else {
            let px: Vec<u8> = (0..64 * 64).flat_map(|_| [v, v, v, 255]).collect();
            r.ui.set_photo(Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(&px, 64, 64)));
            r.ui.set_img_aspect(1.0);
            r.ui.set_zoom(8.0);
            r.ui.set_film_visible(false);
        }
    }

    pub(super) fn real(&self, r: &Rig) {
        if let Some((w, h)) = self.roll {
            r.ui.set_roll_picture(Image::try_from(super::stage_look_lglass::roll_picture(self.gpu, w, h, 0, SCALE, None)).expect("the roll's picture"));
        } else {
            let s = self.photo.size();
            r.ui.set_photo(self.photo.clone());
            r.ui.set_img_aspect(s.width as f32 / s.height as f32);
            r.ui.set_zoom(1.6);
            r.ui.set_film_visible(true);
        }
    }
}

/// One window: the view, the way, the row's names, the ground.
pub(super) struct Shot<'a> {
    pub(super) r: Rig,
    pub(super) lane: Lane,
    pub(super) ground: Ground<'a>,
    lib: Option<std::path::PathBuf>,
    /// In the Library, the folder of the photo it stands at (the row runs to it); the Library's own folder unless set.
    pub(super) outlined: Option<std::path::PathBuf>,
    /// The surfaces whose glass the Python real glass draws (their slots show nothing): the row's two menus; another
    /// lane's own (the Sort menu and the tooltip, `stage_look_overview.rs`).
    pub(super) ids: &'static [GlassId],
}

const ROW_MENUS: &[GlassId] = &[GlassId::RowMenu, GlassId::RowList];

pub(super) fn window<'a>(gpu: &'a Gpu, logical: (u32, u32), way: i32, library: bool, names: &[Crumb], photo: &Image) -> Shot<'a> {
    let phys = ((logical.0 as f32 * SCALE) as u32, (logical.1 as f32 * SCALE) as u32);
    let r = setup_at(gpu, SCALE, phys, library, Bg::Bright);
    let lane = Lane::new(gpu, &r, SCALE);
    lane.plan_in_hook(&r.ui);
    r.ui.set_title_bar_way(way);
    r.ui.set_welcome_open(false);
    title_row::wire(&r.ui);
    let lib = library.then(|| std::path::PathBuf::from(names.last().expect("a folder").path.as_str()));
    if library {
        super::stage_look_lglass::library(&r, false);
        r.ui.set_roll_float_on(false);
    } else {
        title_row::set_crumbs(&r.ui, names);
    }
    let mut ground = Ground { gpu, photo: photo.clone(), roll: None };
    r.adapter.window.dispatch_event(WindowEvent::PointerExited);
    let _ = frames(gpu, &r, &lane, lib.as_deref(), lib.as_deref(), true, ROW_MENUS);
    if library {
        let e = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the roll's picture");
        ground.roll = Some((e.size().width.round() as u32, e.size().height.round() as u32));
    }
    ground.real(&r);
    Shot { r, lane, ground, outlined: lib.clone(), lib, ids: ROW_MENUS }
}

impl Shot<'_> {
    pub(super) fn frames(&self, edge_on: bool) -> Vec<u8> {
        frames(self.ground.gpu, &self.r, &self.lane, self.lib.as_deref(), self.outlined.as_deref(), edge_on, self.ids)
    }

    /// The open menu `id`: its four frames and its place.
    pub(super) fn menu(&self, out: &Path, name: &str, id: GlassId) {
        let r = &self.r;
        save(out, &format!("{name}-open"), &self.frames(true));
        let g = glass_registry::report(&r.ui, id).rect;
        let size = r.target.size();
        let radius = r.ui.global::<Theme>().get_radius();
        std::fs::write(
            out.join(format!("{name}.txt")),
            format!("{} {} {SCALE} {} {} {} {} {}\n", size.width, size.height, g.x * SCALE, g.y * SCALE, g.w * SCALE, g.h * SCALE, radius * SCALE),
        )
        .expect("the place");
        for (tone, v) in [("black", 0u8), ("white", 255u8)] {
            self.ground.flat(r, v);
            save(out, &format!("{name}-{tone}"), &self.frames(false));
        }
        self.ground.real(r);
        r.ui.set_row_menu_open(false);
        r.ui.set_row_list_open(false);
        r.adapter.window.dispatch_event(WindowEvent::PointerExited);
        save(out, &format!("{name}-closed"), &self.frames(true));
        println!("ROWMENU: {name}: the menu at {} {} {} x {}", g.x, g.y, g.w, g.h);
    }

    pub(super) fn end(self) {
        self.r.ui.hide().ok();
        i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    }
}

pub fn run(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("the frames' folder");
    let data = std::path::PathBuf::from(std::env::var_os("FALCON_LOOK_ROWMENU_ROWS").expect("FALCON_LOOK_ROWMENU_ROWS: the dumped rows' folder"));
    let (short, short_at, short_name) = rows(&data, "short");
    let (long, long_at, long_name) = rows(&data, "long");
    let photo = match std::fs::read_to_string(data.join("photo.txt")) {
        Ok(t) => {
            let v: Vec<u32> = t.split_whitespace().map(|x| x.parse().expect("a size")).collect();
            Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(&std::fs::read(data.join("photo.rgba")).expect("the photo"), v[0], v[1]))
        }
        Err(_) => super::stage_look_c2::pic(1500, 1000, &super::stage_look_c2::white),
    };
    let set = |r: &Rig, rows: &[FolderLine], at: i32| {
        r.ui.set_row_menu_rows(slint::ModelRc::new(slint::VecModel::from(rows.to_vec())));
        r.ui.set_row_menu_open_at(at);
    };
    // The folders inside the open folder: two of the dumped rows under a camera's folder names, none marked.
    let inside: Vec<FolderLine> = long
        .iter()
        .take(2)
        .zip(["100CANON", "101CANON"])
        .map(|(l, name)| FolderLine { name: name.into(), path: format!("D:\\inside\\{name}").into(), open: false, ..l.clone() })
        .collect();
    let file = Some("IMG_1017.JPG");
    for (way, tag) in [(1, "glass"), (2, "dark")] {
        // The photo view at the owner's size: D: › Photos › 2026 › <an event> › <the open folder> › the file's name.
        let names = crumbs(&["Photos", "2026", &long_name, &short_name], file);
        let s = window(gpu, (2560, 1440), way, false, &names, &photo);
        save(out, &format!("{tag}-rest"), &s.frames(true));
        // The pointer on a middle folder's name, then on its "›".
        let (ax, ay) = arrow_of(&s.r, |it| it.text == "2026");
        point(&s.r, ax - 24.0, ay);
        save(out, &format!("{tag}-name"), &s.frames(true));
        point(&s.r, ax, ay);
        save(out, &format!("{tag}-arrow"), &s.frames(true));
        // That "›" pressed: the folders inside "2026".
        set(&s.r, &long, long_at);
        click(&s.r, ax, ay);
        s.menu(out, &format!("{tag}-menu-middle"), GlassId::RowMenu);
        // The "›" after the open folder's parent: the folders beside the open folder, then the action rows.
        set(&s.r, &short, short_at);
        let (x, y) = chevron(&s.r);
        click(&s.r, x, y);
        s.r.ui.set_row_menu_pin_known(true);
        s.menu(out, &format!("{tag}-menu-parent"), GlassId::RowMenu);
        // The same menu over a long list (82 folders): the list scrolls, the action rows stay at the menu's bottom.
        set(&s.r, &long, long_at);
        let (x, y) = chevron(&s.r);
        click(&s.r, x, y);
        s.r.ui.set_row_menu_pin_known(true);
        s.menu(out, &format!("{tag}-menu-parent-long"), GlassId::RowMenu);
        // The last "›": the folders inside the open folder.
        set(&s.r, &inside, -1);
        let (x, y) = arrow_of(&s.r, |it| it.active);
        click(&s.r, x, y);
        s.menu(out, &format!("{tag}-menu-last"), GlassId::RowMenu);
        s.end();
        // The open folder holds no folders: at rest, and the pointer on its name.
        let s = window(gpu, (2560, 1440), way, false, &names, &photo);
        save(out, &format!("{tag}-rest-leaf"), &s.frames(true));
        let (x, y) = item_centre(&s.r, |it| it.active);
        point(&s.r, x, y);
        save(out, &format!("{tag}-name-leaf"), &s.frames(true));
        s.end();
        // A 960 px window: the row at rest, and the list behind "…".
        let names = crumbs(&["Photos", "Shoots", "2026-10-24 Harbour", "EOS R5 II", "100CANON"], file);
        let s = window(gpu, (960, 640), way, false, &names, &photo);
        save(out, &format!("{tag}-rest-960"), &s.frames(true));
        let (x, y) = item_centre(&s.r, |it| it.kind == 1);
        click(&s.r, x, y);
        s.menu(out, &format!("{tag}-list-960"), GlassId::RowList);
        s.end();
    }
    println!("ROWMENU: frames written to {}", out.display());
}

/// One frame of [`arrows`]: the real frame `<name>.rgba` and `<name>.txt` (its size, the scale, then `item x y w h` for
/// each of the row's items, in real pixels); then the same over an all-black ground, where each "›" (a folder's arrow,
/// or the plain one after a "…") must be the colour of its name: with Glass pills (`way` 1) `Theme.text`; with Dark
/// pills `Theme.text` on the folder `lit` names (the pointer on it) and `Theme.text-dim` on the others. Whether all are.
fn arrows_shot(s: &Shot, out: &Path, name: &str, way: i32, lit: Option<&str>) -> bool {
    let r = &s.r;
    save(out, name, &s.frames(true));
    let size = r.target.size();
    let mut items: Vec<E> = E::find_by_element_type_name(&r.ui, "TbRowItem").filter(|e| e.size().height > 0.0 && e.absolute_position().y < 44.0).collect();
    items.sort_by(|a, b| a.absolute_position().x.partial_cmp(&b.absolute_position().x).unwrap());
    let mut text = format!("{} {} {SCALE}\n", size.width, size.height);
    for e in &items {
        let (p, z) = (e.absolute_position(), e.size());
        text += &format!("item {} {} {} {}\n", p.x * SCALE, p.y * SCALE, z.width * SCALE, z.height * SCALE);
    }
    std::fs::write(out.join(format!("{name}.txt")), text).expect("the places");
    s.ground.flat(r, 0);
    let px = s.frames(true);
    s.ground.real(r);
    let theme = r.ui.global::<Theme>();
    let shown: Vec<falcon_ui::TbItem> = r.ui.get_tb_row().iter().collect();
    let mut marks: Vec<E> = E::find_by_element_id(&r.ui, "TbRowItem::arrow").filter(|e| e.size().height > 0.0 && e.absolute_position().y < 44.0).collect();
    marks.sort_by(|a, b| a.absolute_position().x.partial_cmp(&b.absolute_position().x).unwrap());
    let with_mark: Vec<&falcon_ui::TbItem> = shown.iter().filter(|it| !it.file && (it.arrow || it.kind == 1)).collect();
    assert_eq!(marks.len(), with_mark.len(), "ROWARROWS {name}: a \"›\" for each folder and \"…\"");
    let mut ok = true;
    for (m, it) in marks.iter().zip(with_mark) {
        let (mp, mz) = (m.absolute_position(), m.size());
        let glyph: Vec<E> = E::find_by_element_type_name(&r.ui, "ChevronGlyph")
            .filter(|g| {
                let (p, z) = (g.absolute_position(), g.size());
                let (x, y) = (p.x + z.width / 2.0, p.y + z.height / 2.0);
                x > mp.x && x < mp.x + mz.width && y > mp.y && y < mp.y + mz.height
            })
            .collect();
        let want = if way == 1 || lit == Some(it.text.as_str()) { theme.get_text() } else { theme.get_text_dim() };
        ok &= super::stage_look_goto::check_inks(&format!("{name}: the \"›\" after \"{}\"", it.text), &px, size.width, &glyph, want);
    }
    ok
}

/// THE TITLE BAR'S FOLDER ROW, ITS ARROWS: THE OWNER'S SHEET'S FRAMES AND THE ARROWS' COLOUR
/// (`FALCON_LOOK_ROWARROWS=<folder>`, 2 December 2026; with `FALCON_LOOK_ROWARROWS_PHOTO=<folder>` holding `photo.rgba`
/// and `photo.txt`, "w h", the photo shown, else a generated one). At 150 % in a 4K window, in both pill ways: the photo
/// view's row "D: › Photos › 2026 › 2026-07-05 Hill walk › Coast walk › IMG_1017.JPG" at rest, with the pointer on the
/// name "2026" and on its "›"; and the Library on "2026" standing at a photo of "Coast walk", a folder below the
/// Library's own (the row runs to it, its "›" last), at rest and with the pointer on that last "›". A person looks at
/// each "›": it is the Back and Forward buttons' arrow (the owner, 2 December 2026: "reuse the arrow icons you just
/// created for the back and forward buttons") and the colour of the name before it ("Match the name"). Each frame is
/// checked over an all-black ground (`arrows_shot`): the brightest real pixel of every "›" is its name's colour. Fails
/// naming each difference (`DIFFERS`).
///
/// FALSIFIER (toolbar.slint, `TbRowItem`'s `ChevronGlyph`): `tint: txt.color;` → `tint: root.live && root.lit ? white
/// : Theme.text-mute;` (test build 25's colours) → "DIFFERS".
pub fn arrows(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("the frames' folder");
    let photo = match std::env::var_os("FALCON_LOOK_ROWARROWS_PHOTO").map(std::path::PathBuf::from) {
        Some(d) => {
            let t = std::fs::read_to_string(d.join("photo.txt")).expect("the photo's size");
            let v: Vec<u32> = t.split_whitespace().map(|x| x.parse().expect("a size")).collect();
            Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(&std::fs::read(d.join("photo.rgba")).expect("the photo"), v[0], v[1]))
        }
        None => super::stage_look_c2::pic(1500, 1000, &super::stage_look_c2::white),
    };
    let names = crumbs(&["Photos", "2026", "2026-07-05 Hill walk", "Coast walk"], Some("IMG_1017.JPG"));
    let mut ok = true;
    for (way, tag) in [(1, "glass"), (2, "dark")] {
        let s = window(gpu, (2560, 1440), way, false, &names, &photo);
        ok &= arrows_shot(&s, out, &format!("{tag}-rest"), way, None);
        let (ax, ay) = arrow_of(&s.r, |it| it.text == "2026");
        point(&s.r, ax - 24.0, ay);
        ok &= arrows_shot(&s, out, &format!("{tag}-name"), way, Some("2026"));
        point(&s.r, ax, ay);
        ok &= arrows_shot(&s, out, &format!("{tag}-arrow"), way, Some("2026"));
        s.end();
        // The Library on "2026", standing at a photo of "Coast walk".
        let mut s = window(gpu, (2560, 1440), way, true, &names[..3], &photo);
        s.outlined = Some(std::path::PathBuf::from(names[4].path.as_str()));
        ok &= arrows_shot(&s, out, &format!("{tag}-lib-rest"), way, None);
        let (ax, ay) = arrow_of(&s.r, |it| it.text == "Coast walk");
        point(&s.r, ax, ay);
        ok &= arrows_shot(&s, out, &format!("{tag}-lib-arrow"), way, Some("Coast walk"));
        let shown: Vec<falcon_ui::TbItem> = s.r.ui.get_tb_row().iter().collect();
        println!("ROWARROWS: {tag}, the Library: {:?}", shown.iter().map(|i| (i.text.to_string(), i.arrow)).collect::<Vec<_>>());
        s.end();
    }
    assert!(ok, "ROWARROWS: a \"›\" is not its name's colour (DIFFERS above)");
    println!("ROWARROWS: frames written to {}, every \"›\" its name's colour", out.display());
}

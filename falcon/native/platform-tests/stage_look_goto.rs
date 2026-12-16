//! "GO TO FOLDER": THE OWNER'S SHEET'S FRAMES (`FALCON_LOOK_GOTO=<folder>`, 30 November 2026). It checks nothing; [`inks`]
//! (`FALCON_LOOK_GOTO_INKS=1`) checks the colours of the panel's icons and of the start screen's "+".
//! At 150 % in a 4K window, the real window drawn offscreen over a photo: the Folders panel with its search field at
//! rest above the tree; the field typed in with the pinned list; the folders found with the keyboard's row and the
//! button "Search folders next to …"; "No folder named …"; a whole path typed; a long name under a long path with the
//! rows that cannot be opened; the same in legacy blur where it differs; the title bar's folder menu with its row "Go
//! to folder…"; the start screen (for the panel over it, which the sheet lays on with the real glass); and, where
//! the panel's dump has its set `tail`, the tree with the pinned list under it in both looks, and with the pointer on
//! a folder's row (its pin button shows) and on the open folder's row.
//!
//! THE ROWS are the app's own: `FALCON_LOOK_GOTO_ROWS=<folder>` holds what the real search gave the real panel for
//! generated folders (`find-<set>.txt` and each thumbnail, written by
//! `folders_panel::find::tests::dump_the_search_for_the_sheet`), the tree's rows at rest (`rows-rest.txt`, written by
//! `folders_panel::tests::dump_the_panel_for_the_sheet`) and `photo.rgba` + `photo.txt`.
//! `FALCON_LOOK_GOTO_PINS=<folder>` holds the start screen's cards (`pins-three.txt`, written by
//! `start_screen_tests::dump_the_pins_for_the_sheet`); without it the start screen's frame is left out.
//!
//! THE PANEL'S GLASS AND ITS BLOCK are drawn by the Python real glass, from the frames `stage_look_folders.rs` names
//! (`<shot>-open`, `-closed`, `-black`, `-white` and `<shot>.txt`, which here ends with the field's rectangle).

use super::stage_look_folders::{frames, ground, rows, save, slot};
use super::*;
use falcon_ui::{BigGlass, FindLine, FolderLine, FolderMark, TreeLine};
use glass_registry::GlassId;
use i_slint_backend_testing::ElementHandle as E;
use slint::{ModelRc, VecModel};
use std::path::Path;

const SCALE: f32 = 1.5;

/// What the search showed (`find-<set>.txt`).
pub(super) struct Find {
    pub(super) view: i32,
    pub(super) content_h: f32,
    pub(super) lit: i32,
    pub(super) text: String,
    pub(super) rows: Vec<FindLine>,
}

pub(super) fn find(dir: &Path, set: &str) -> Find {
    let text = std::fs::read_to_string(dir.join(format!("find-{set}.txt"))).expect("the dumped search");
    let mut out = Find { view: 0, content_h: 0.0, lit: -1, text: String::new(), rows: Vec::new() };
    for ln in text.lines() {
        let f: Vec<&str> = ln.split('\t').collect();
        let n = |k: usize| f[k].parse::<f32>().expect("a number");
        let i = |k: usize| f[k].parse::<i32>().expect("a whole number");
        let b = |k: usize| f[k] == "1";
        match f[0] {
            "S" => {
                out.view = i(1);
                out.content_h = n(2);
                out.lit = i(3);
                out.text = f[4].into();
            }
            "F" => {
                let marks: Vec<FolderMark> = f[19]
                    .split(',')
                    .filter(|m| !m.is_empty())
                    .map(|m| {
                        let (at, reject) = m.split_once(':').expect("a mark");
                        FolderMark { at: at.parse().expect("a place"), reject: reject == "1" }
                    })
                    .collect();
                let (w, h) = (f[22].parse::<u32>().expect("a width"), f[23].parse::<u32>().expect("a height"));
                let thumb = if w > 0 {
                    let px = std::fs::read(dir.join(format!("find-{set}-{}.rgba", out.rows.len()))).expect("a thumbnail");
                    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&px, w, h))
                } else {
                    Image::default()
                };
                out.rows.push(FindLine {
                    shape: i(1),
                    index: i(2),
                    y: n(3),
                    h: n(4),
                    before: f[5].into(),
                    hit: f[6].into(),
                    after: f[7].into(),
                    parent: f[8].into(),
                    count: f[9].into(),
                    away: b(10),
                    bar: b(11),
                    words: f[12].into(),
                    // Whether the folder is pinned: a later column, false where an older dump has none.
                    pinned: f.get(25).is_some_and(|v| *v == "1"),
                    line: FolderLine {
                        name: f[13].into(),
                        path: format!("D:\\Photos\\{}", f[13]).into(),
                        open: b(14),
                        readable: b(15),
                        own: i(16),
                        picks: i(17),
                        rejects: i(18),
                        marks: ModelRc::new(VecModel::from(marks)),
                        cloud: b(20),
                        thumb_valid: b(21),
                        thumb,
                        // The folders icon's fact: a later column (fix21), false where an older dump has none.
                        only_folders: f.get(24).is_some_and(|v| *v == "1"),
                        ..Default::default()
                    },
                });
            }
            _ => {}
        }
    }
    out
}

/// How the field stands in a shot.
#[derive(Clone, Copy, PartialEq)]
enum Field {
    /// At rest (holding the set's text, if it has one).
    Rest,
    /// Typed in: the caret shows.
    Typing,
}

/// One shot: the look, the tree's rows, what the search shows (None: the tree) and the field's state.
#[allow(clippy::too_many_arguments)]
fn shoot(gpu: &Gpu, out: &Path, name: &str, photo: &Image, tree: &(Vec<TreeLine>, f32), found: Option<&Find>, field: Field, glass: bool) {
    shoot_at(gpu, out, name, photo, tree, found, field, glass, None);
}

/// The window of a shot, a 4K window at 150 % with the Folders panel open over `photo` (None: an all-black one): the
/// tree's rows, what the search shows (None: the tree), the field's state and the look; every animation ended.
fn open(gpu: &Gpu, photo: Option<&Image>, tree: &(Vec<TreeLine>, f32), found: Option<&Find>, field: Field, glass: bool) -> Rig {
    let r = rig(gpu, SCALE, (3840, 2160));
    let ui = &r.ui;
    ui.global::<BigGlass>().set_blocks(ModelRc::new(VecModel::from(vec![falcon_ui::GlassRect::default(); 293])));
    ui.set_motion_ui(false);
    ui.set_glass_on(glass);
    ui.set_glass_big(glass);
    ui.set_glass_under(2);
    ui.set_stage_under_on(false);
    ui.set_film_visible(false);
    ui.set_welcome_open(false);
    ui.set_info_open(false);
    ground(&r, photo, 0);
    ui.set_folders_panel_rows(ModelRc::new(VecModel::from(tree.0.clone())));
    ui.set_folders_panel_content_h(tree.1);
    if let Some(f) = found {
        ui.set_folders_find_view(f.view);
        ui.set_folders_find_rows(ModelRc::new(VecModel::from(f.rows.clone())));
        ui.set_folders_find_content_h(f.content_h);
        ui.set_folders_find_lit(f.lit);
        ui.set_folders_find_text(f.text.as_str().into());
    }
    ui.set_folders_panel_open(true);
    ui.global::<BigGlass>().set_fp(glass);
    if field == Field::Typing {
        ui.set_folders_find_ask(true);
    }
    r.adapter.window.dispatch_event(WindowEvent::PointerExited);
    let _ = frames(gpu, &r);
    r
}

/// A shot with the open folder's list holding photos (its two view buttons live) and, with `hover`, the pointer on
/// the tree row of that name.
#[allow(clippy::too_many_arguments)]
fn shoot_at(gpu: &Gpu, out: &Path, name: &str, photo: &Image, tree: &(Vec<TreeLine>, f32), found: Option<&Find>, field: Field, glass: bool, hover: Option<&str>) {
    let r = open(gpu, Some(photo), tree, found, field, glass);
    let ui = &r.ui;
    if let Some(row) = hover {
        ui.set_count_all(285);
        if let Some(row) = tree.0.iter().find(|t| t.line.name == row && t.shape != 3) {
            super::stage_look_folders::point(&r, 3.0 + 250.0, ui.get_content_top() + 3.0 + 68.0 + 48.0 + row.y + row.h / 2.0);
        }
    }
    // The caret blinks: a frame with the caret lit (half a second further where the last one fell on its dark half).
    let lit = |r: &Rig| {
        let mut px = frames(gpu, r);
        for _ in 0..4 {
            if field != Field::Typing || E::find_by_element_id(&r.ui, "TextField::caret").next().is_some() {
                break;
            }
            CLOCK.with(|c| c.set(c.get() + Duration::from_millis(500)));
            slint::platform::update_timers_and_animations();
            slot(r);
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            px = read_rgba(gpu, &r.target);
        }
        px
    };
    save(out, &format!("{name}-open"), &lit(&r));
    let g = glass_registry::report(ui, GlassId::FoldersPanel).rect;
    let place = |id: &str| {
        let e = E::find_by_element_id(ui, id).next().unwrap_or_else(|| panic!("{id}"));
        let (p, s) = (e.absolute_position(), e.size());
        (p.x * SCALE, p.y * SCALE, s.width * SCALE, s.height * SCALE)
    };
    let (blk, fld) = (place("FoldersPanel::fpblock"), place("FoldersPanel::fpfield"));
    let theme = ui.global::<Theme>();
    let size = r.target.size();
    std::fs::write(
        out.join(format!("{name}.txt")),
        format!(
            "{} {} {SCALE} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}\n",
            size.width,
            size.height,
            g.x * SCALE,
            g.y * SCALE,
            g.w * SCALE,
            g.h * SCALE,
            theme.get_radius() * SCALE,
            blk.0,
            blk.1,
            blk.2,
            blk.3,
            theme.get_radius_ctrl() * SCALE,
            ui.get_content_top() * SCALE,
            fld.0,
            fld.1,
            fld.2,
            fld.3,
        ),
    )
    .expect("the places");
    if glass {
        for (tone, v) in [("black", 0u8), ("white", 255u8)] {
            ground(&r, None, v);
            save(out, &format!("{name}-{tone}"), &lit(&r));
        }
        ground(&r, Some(photo), 0);
        ui.set_folders_panel_open(false);
        r.adapter.window.dispatch_event(WindowEvent::PointerExited);
        save(out, &format!("{name}-closed"), &frames(gpu, &r));
    }
    println!("GOTO: {name}: {} x {}, typing {}", size.width, size.height, ui.get_folders_find_typing());
    r.ui.hide().ok();
}

pub fn run(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("the frames' folder");
    let data = std::path::PathBuf::from(std::env::var_os("FALCON_LOOK_GOTO_ROWS").expect("FALCON_LOOK_GOTO_ROWS: the dumped rows' folder"));
    let t = std::fs::read_to_string(data.join("photo.txt")).expect("the photo's size");
    let v: Vec<u32> = t.split_whitespace().map(|x| x.parse().expect("a size")).collect();
    let photo = Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&std::fs::read(data.join("photo.rgba")).expect("the photo"), v[0], v[1]));
    let tree = rows(&data, "rest");
    let (pinned, results, nothing, path, odd) = (find(&data, "pinned"), find(&data, "results"), find(&data, "nothing"), find(&data, "path"), find(&data, "odd"));
    for (glass, tail) in [(true, ""), (false, "-legacy")] {
        shoot(gpu, out, &format!("rest{tail}"), &photo, &tree, None, Field::Rest, glass);
        shoot(gpu, out, &format!("pinned{tail}"), &photo, &tree, Some(&pinned), Field::Typing, glass);
        shoot(gpu, out, &format!("results{tail}"), &photo, &tree, Some(&results), Field::Typing, glass);
        shoot(gpu, out, &format!("odd{tail}"), &photo, &tree, Some(&odd), Field::Typing, glass);
    }
    shoot(gpu, out, "nothing", &photo, &tree, Some(&nothing), Field::Typing, true);
    shoot(gpu, out, "path", &photo, &tree, Some(&path), Field::Typing, true);
    // At rest and holding text: the cancel button, no caret, no keyboard's row.
    shoot(gpu, out, "held", &photo, &tree, Some(&find(&data, "held")), Field::Rest, true);

    // The pinned list under the tree (the panel's dump, set `tail`), and the pin button under the pointer.
    if data.join("find-tail.txt").exists() {
        let (tree, tail) = (rows(&data, "tail"), find(&data, "tail"));
        let open = tree.0.iter().find(|t| t.line.open).expect("the open row").line.name.to_string();
        let beside = tree.0.iter().find(|t| !t.line.open && !t.pinned && t.shape == 1).expect("a folder beside the open one").line.name.to_string();
        shoot_at(gpu, out, "tail", &photo, &tree, Some(&tail), Field::Rest, true, Some(""));
        shoot_at(gpu, out, "tail-legacy", &photo, &tree, Some(&tail), Field::Rest, false, Some(""));
        shoot_at(gpu, out, "tail-hover", &photo, &tree, Some(&tail), Field::Rest, true, Some(&beside));
        shoot_at(gpu, out, "tail-open", &photo, &tree, Some(&tail), Field::Rest, true, Some(&open));
    }

    // The title bar's folder menu with its row "Go to folder…" (the row menu's lane and frames).
    let names = super::stage_look_rowmenu::crumbs(&["Photos", "2026-10-24 Harbour"], Some("IMG_1017.JPG"));
    // (The title bar of legacy blur has no folder menu: the menu exists in the new glass's title bars only.)
    {
        let (way, name) = (1, "menu");
        let s = super::stage_look_rowmenu::window(gpu, (1200, 800), way, false, &names, &photo);
        let (x, y) = super::stage_look_rowmenu::chevron(&s.r);
        super::stage_look_rowmenu::click(&s.r, x, y);
        s.r.ui.set_row_menu_pin_known(true);
        s.menu(out, name, GlassId::RowMenu);
        s.end();
    }

    // The start screen: its own frame without the panel, and the panel's drawing for it (the pinned folders at rest,
    // as the panel shows them with no folder open), which the sheet lays over that frame on the real glass.
    if let Some(pd) = std::env::var_os("FALCON_LOOK_GOTO_PINS").map(std::path::PathBuf::from) {
        let start = find(&data, "start");
        shoot(gpu, out, "start", &photo, &(Vec::new(), 0.0), Some(&start), Field::Rest, true);
        let three = super::stage_look_pins::pins(&pd, "three", "pins-three.txt");
        let (r, lane) = super::stage_look_pins::window(gpu, (2560, 1440), true, &three);
        let px = super::stage_look_frontpage::frames(gpu, &r, &lane, true);
        save(out, "start-screen", &px);
        super::stage_look_pins::end(r);
    }
    println!("GOTO: frames written to {}", out.display());
}

/// The brightest real pixel of the frame `px` (`w` real pixels wide) inside the logical rectangle of `e`: an icon drawn
/// over a darker ground has, where its line covers a pixel whole, its ink exactly.
pub(super) fn brightest(px: &[u8], w: u32, e: &E) -> [u8; 3] {
    let (p, s) = (e.absolute_position(), e.size());
    let (x0, y0) = ((p.x * SCALE).floor() as u32, (p.y * SCALE).floor() as u32);
    let (x1, y1) = (((p.x + s.width) * SCALE).ceil() as u32, ((p.y + s.height) * SCALE).ceil() as u32);
    let mut best = [0u8; 3];
    for y in y0..y1 {
        for x in x0..x1.min(w) {
            let i = ((y * w + x) * 4) as usize;
            let c = [px[i], px[i + 1], px[i + 2]];
            if c.iter().map(|&v| u32::from(v)).sum::<u32>() > best.iter().map(|&v| u32::from(v)).sum::<u32>() {
                best = c;
            }
        }
    }
    best
}

/// Whether the ink `got` is the colour `want` (within 2 of each channel, the drawing library's rounding).
pub(super) fn ink_is(got: [u8; 3], want: slint::Color) -> bool {
    [want.red(), want.green(), want.blue()].iter().zip(got).all(|(&a, b)| a.abs_diff(b) <= 2)
}

/// One check: the brightest pixel of each element in `els` is `want`; prints the result, and `DIFFERS` where not.
pub(super) fn check_inks(what: &str, px: &[u8], w: u32, els: &[E], want: slint::Color) -> bool {
    assert!(!els.is_empty(), "INKS {what}: nothing of it is drawn");
    let mut ok = true;
    for e in els {
        let got = brightest(px, w, e);
        let fine = ink_is(got, want);
        ok &= fine;
        println!(
            "INKS {what}: #{:02x}{:02x}{:02x}, the token #{:02x}{:02x}{:02x}{}",
            got[0],
            got[1],
            got[2],
            want.red(),
            want.green(),
            want.blue(),
            if fine { "" } else { "  DIFFERS" }
        );
    }
    ok
}

/// THE ICON GREY OF THE FOLDERS PANEL'S AND THE START SCREEN'S ICONS (`FALCON_LOOK_GOTO_INKS=1`, with
/// `FALCON_LOOK_GOTO_ROWS` and `FALCON_LOOK_GOTO_PINS`; 2 December 2026, the owner's decision of 14 November, "#e8e8e8
/// on solid surfaces, #f7f7f7 on glass and the soft edge", "All of them"). A person opens the Folders panel (its tree
/// with one of Falcon's own folders, the search field at rest, then holding words) and the start screen with its "+";
/// each icon is drawn over an all-black photo and its brightest real pixel read. With the new glass: Falcon's own
/// folders' icons, the fold arrows, the search field's magnifying glass and its × are `Theme.icon-glass` on the panel's
/// glass; the "+" is `Theme.icon` (the start screen has no glass). In legacy blur each keeps its grey: `text-mute`, the
/// fold arrows and the "+" `text-dim`. Fails naming each difference (`DIFFERS`).
///
/// FALSIFIER (folders_panel.slint, `arrowglyph`'s `tint`): back to `Theme.text-dim` → "the fold arrows, the new glass:
/// ... DIFFERS".
pub fn inks(gpu: &Gpu) {
    let data = std::path::PathBuf::from(std::env::var_os("FALCON_LOOK_GOTO_ROWS").expect("FALCON_LOOK_GOTO_ROWS: the dumped rows' folder"));
    let pd = std::path::PathBuf::from(std::env::var_os("FALCON_LOOK_GOTO_PINS").expect("FALCON_LOOK_GOTO_PINS: the dumped start screen"));
    let mut tree = rows(&data, "rest");
    // One of Falcon's own folders (Picks) under the tree's last row, where the dump has none.
    if !tree.0.iter().any(|t| t.shape == 2) {
        let mut picks = tree.0.iter().find(|t| t.shape == 1 && !t.line.open).expect("a folder's row").clone();
        picks.shape = 2;
        picks.line.own = 1;
        picks.line.name = "Picks".into();
        picks.chevron_x = -1.0;
        picks.y = tree.1;
        tree.1 += picks.h;
        tree.0.push(picks);
    }
    // The field at rest holding words (the dump's `held` set, with words of its own where the dump kept none).
    let mut held = find(&data, "held");
    if held.text.is_empty() {
        held.text = "Har".into();
    }
    let mut ok = true;
    for glass in [true, false] {
        let look = if glass { "the new glass" } else { "legacy blur" };
        let r = open(gpu, None, &tree, None, Field::Rest, glass);
        let (ui, w) = (&r.ui, r.target.size().width);
        let theme = ui.global::<Theme>();
        let px = frames(gpu, &r);
        let field = E::find_by_element_id(ui, "FoldersPanel::fpfield").next().expect("the search field");
        let (fp, fs) = (field.absolute_position(), field.size());
        let in_field = |e: &E| {
            let p = e.absolute_position();
            p.x >= fp.x && p.y >= fp.y && p.x < fp.x + fs.width && p.y < fp.y + fs.height
        };
        let menu: Vec<E> = E::find_by_element_type_name(ui, "MenuGlyph").collect();
        let (lens, own): (Vec<E>, Vec<E>) = menu.into_iter().partition(|e| in_field(e));
        let arrows: Vec<E> = E::find_by_element_id(ui, "FolderTreeRow::arrowglyph").collect();
        let (on, mute, dim) = (if glass { theme.get_icon_glass() } else { theme.get_text_mute() }, theme.get_text_mute(), theme.get_text_dim());
        ok &= check_inks(&format!("Falcon's own folders' icons, {look}"), &px, w, &own, if glass { on } else { mute });
        ok &= check_inks(&format!("the fold arrows, {look}"), &px, w, &arrows, if glass { on } else { dim });
        ok &= check_inks(&format!("the search field's magnifying glass, {look}"), &px, w, &lens, if glass { on } else { mute });
        r.ui.hide().ok();
        let r = open(gpu, None, &tree, Some(&held), Field::Rest, glass);
        let (ui, w) = (&r.ui, r.target.size().width);
        let px = frames(gpu, &r);
        let cancel = E::find_by_element_id(ui, "FoldersPanel::cancelbtn").next().expect("the field's ×");
        let (cp, cs) = (cancel.absolute_position(), cancel.size());
        let cross: Vec<E> = E::find_by_element_type_name(ui, "CloseGlyph")
            .filter(|e| {
                let p = e.absolute_position();
                p.x >= cp.x && p.y >= cp.y && p.x < cp.x + cs.width && p.y < cp.y + cs.height
            })
            .collect();
        ok &= check_inks(&format!("the search field's ×, {look}"), &px, w, &cross, if glass { on } else { mute });
        r.ui.hide().ok();
        let three = super::stage_look_pins::pins(&pd, "three", "pins-three.txt");
        let (r, lane) = super::stage_look_pins::window(gpu, (2560, 1440), glass, &three);
        let px = super::stage_look_frontpage::frames(gpu, &r, &lane, glass);
        let plus: Vec<E> = E::find_by_element_id(&r.ui, "StartScreen::plusicon").collect();
        let want = if glass { r.ui.global::<Theme>().get_icon() } else { dim };
        ok &= check_inks(&format!("the start screen's \"+\", {look}"), &px, r.target.size().width, &plus, want);
        super::stage_look_pins::end(r);
    }
    assert!(ok, "INKS: an icon is not in its colour (DIFFERS above)");
    println!("INKS: every icon in its colour");
}

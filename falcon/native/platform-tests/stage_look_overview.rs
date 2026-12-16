//! THE SORT MENU'S FOLDER OVERVIEW: THE OWNER'S SHEET'S FRAMES (`FALCON_LOOK_OVERVIEW=<folder>`, 30 November 2026). It
//! checks nothing. At 150 %, the real window drawn offscreen with the Sort menu open under the counter: the photo
//! view with three folders (line at rest, under the pointer with its tooltip, held and dragged), one folder, 82
//! folders of mixed sizes and the Merged order (one bar); the Library with three folders. Each in the new glass and in
//! legacy blur.
//!
//! THE BARS are laid out, thinned and named by the app's own code (`sort_overview/row.rs`, the file the app's
//! `Panel::give` calls), with the window's own text measure; the folders are generated (names, counts, marks). The
//! lane has no overview data behind the window, so a drag moves the line to the pointer's place itself.
//! `FALCON_LOOK_OVERVIEW_DATA=<folder>` may hold `photo.rgba` + `photo.txt` ("w h"): the picture of the photo view.
//!
//! THE NEW GLASS: the title bar's glass is the app's shader (`stage_look_tbways::Lane`); the menu's and the tooltip's
//! glass are drawn by the Python real glass, so for each shot the lane writes what `stage_look_rowmenu.rs` writes for
//! a menu (`-open`, `-closed`, `-black`, `-white`, all with the tooltip hidden) and, where a tooltip shows,
//! `-tipblack` and `-tipwhite` (the same mattes with it), and `<shot>.txt`: the frame's size, the scale, the menu's
//! rectangle and corner, the tooltip's (zeros when none) and the overview's rectangle, in real pixels.
//!
//! LEGACY BLUR: the app draws everything itself. The menu's frost is the app's crop (the menu's box and 48 px round
//! it, at half size, the app's own Gaussian blur at 14 px) and the tooltip's the whole content's (192 px across, the
//! app's box blur), both made here from the frame as it stands without the menu. One frame a shot (`<shot>.rgba`) and
//! `<shot>.txt` as above.

use super::overview_row::{self as row, Folder};
use super::stage_look_rowmenu::{crumbs, window, Shot};
use super::stage_look_tbways::{setup_at, Bg};
use super::*;
use falcon_ui::{LibraryCounter, Tip};
use glass_registry::GlassId;
use i_slint_backend_testing::ElementHandle as E;
use slint::platform::PointerEventButton;
use std::path::Path;

const SCALE: f32 = 1.5;
const LOGICAL: (u32, u32) = (1200, 800);

/// One list the counter counts: its heading, its folders (name, photos, marks), the counter's order (0 one folder,
/// 1 "Folder by folder", 2 "Merged") and the photo on screen (bar, place in it).
struct Case {
    heading: String,
    folders: Vec<(String, usize, Marks)>,
    order: i32,
    at: (usize, usize),
}

/// A folder's marked photos: the place in the folder, whether a reject.
type Marks = Vec<(usize, bool)>;

/// Generated marks: about one photo in `every` is marked, a third of them rejects.
fn marks(photos: usize, every: usize, seed: u32) -> Marks {
    let mut s = seed.wrapping_mul(2654435761).wrapping_add(12345);
    let mut next = || {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        (s >> 8) as usize
    };
    let mut out = Marks::new();
    for i in 0..photos {
        if next() % every == 0 {
            out.push((i, next() % 3 == 0));
        }
    }
    out
}

fn three(order: i32) -> Case {
    let folders = vec![
        ("100CANON".to_string(), 400, marks(400, 14, 1)),
        ("101CANON".to_string(), 400, marks(400, 18, 2)),
        ("iPhone".to_string(), 64, marks(64, 20, 3)),
    ];
    if order == 2 {
        // Merged: the photos of all folders in one order, one bar.
        return Case { heading: "2026-10-24 Harbour".into(), folders: vec![("2026-10-24 Harbour".into(), 864, marks(864, 16, 4))], order, at: (0, 575) };
    }
    Case { heading: "2026-10-24 Harbour".into(), folders, order, at: (1, 175) }
}

fn one() -> Case {
    Case { heading: "100CANON".into(), folders: vec![("100CANON".into(), 400, marks(400, 14, 1))], order: 0, at: (0, 175) }
}

fn many() -> Case {
    const WORDS: [&str; 8] = ["Harbour", "Garden", "Ridge walk", "Market", "Ferry", "Studio", "Birthday", "Night sky"];
    const SIZES: [usize; 9] = [3, 4800, 40, 700, 12, 1800, 260, 95, 1100];
    let folders = (0..82)
        .map(|i| {
            let photos = SIZES[(i * 5 + i / 9) % 9];
            (format!("2026-{:02}-{:02} {}", 1 + i * 12 / 82, 1 + (i * 7) % 28, WORDS[(i * 3) % 8]), photos, marks(photos, 90, 10 + i as u32))
        })
        .collect();
    Case { heading: "2026".into(), folders, order: 1, at: (33, 60) }
}

/// The counter, the open Sort menu and the overview's lists for `case`. Returns each bar's place and photos.
fn give(r: &Rig, case: &Case, library: bool, draw: &dyn Fn()) -> Vec<((f32, f32), usize)> {
    let total: usize = case.folders.iter().map(|f| f.1).sum();
    let rank: usize = case.folders[..case.at.0].iter().map(|f| f.1).sum::<usize>() + case.at.1 + 1;
    let digits = total.to_string().len();
    let counter = LibraryCounter {
        order: case.order,
        text: format!("{rank}/{total}").into(),
        widest_a: format!("{}/{total}", "0".repeat(digits)).into(),
        widest_b: format!("{}/{total}", "8".repeat(digits)).into(),
    };
    // The lanes' window holds a counter text of its own (`setup_at`): the list's here.
    r.ui.set_hud_pos(counter.text.clone());
    r.ui.set_hud_pos_widest_a(counter.widest_a.clone());
    r.ui.set_hud_pos_widest_b(counter.widest_b.clone());
    if library {
        r.ui.set_roll_counter(counter);
    } else {
        r.ui.set_library_list(true);
        r.ui.set_list_counter(counter);
    }
    draw();
    // The menu hangs under the counter as the counter's click hangs it.
    let x = E::find_by_element_type_name(&r.ui, "HudChip").next().expect("the counter").absolute_position().x;
    r.ui.invoke_toolbar_action("sort".into(), x, 44.0);
    draw();
    let folders: Vec<Folder> = case.folders.iter().map(|f| Folder { name: &f.0, photos: f.1, marks: &f.2 }).collect();
    let bars = row::write(&r.ui, &case.heading, total, &folders, r.ui.get_sort_overview_room(), SCALE, |words| title_row::measure(&r.ui, words));
    row::write_line(&r.ui, Some((case.at.0, case.at.1, case.folders[case.at.0].1)));
    let placed: Vec<((f32, f32), usize)> = bars.into_iter().zip(case.folders.iter().map(|f| f.1)).collect();
    // No overview data stands behind this window: the line goes where the pointer asks.
    let (weak, seen) = (r.ui.as_weak(), placed.clone());
    r.ui.on_sort_overview_seek(move |x, _| {
        let Some(ui) = weak.upgrade() else { return };
        let bars: Vec<(f32, f32)> = seen.iter().map(|b| b.0).collect();
        if let Some((bar, along)) = row::under(&bars, x) {
            let photos = seen[bar].1;
            row::write_line(&ui, Some((bar, ((along * photos as f32) as usize).min(photos - 1), photos)));
        }
    });
    draw();
    placed
}

/// What the pointer does in a shot.
#[derive(Clone, Copy, PartialEq)]
enum Hand {
    Away,
    OnLine,
    /// Pressed on the line and dragged this far to the right, still held.
    Dragged(f32),
}

fn line_centre(r: &Rig) -> (f32, f32) {
    let e = E::find_by_element_id(&r.ui, "FolderOverview::line").next().expect("the overview's line");
    let (p, s) = (e.absolute_position(), e.size());
    (p.x + s.width / 2.0, p.y + s.height / 2.0)
}

fn hand(r: &Rig, hand: Hand, draw: &dyn Fn()) {
    let w = &r.adapter.window;
    match hand {
        Hand::Away => w.dispatch_event(WindowEvent::PointerExited),
        Hand::OnLine | Hand::Dragged(_) => {
            let (x, y) = line_centre(r);
            let position = slint::LogicalPosition::new(x, y);
            w.dispatch_event(WindowEvent::PointerMoved { position });
            draw();
            if let Hand::Dragged(by) = hand {
                w.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
                draw();
                for step in 1..=4 {
                    w.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x + by * step as f32 / 4.0, y) });
                }
            }
        }
    }
    draw();
}

/// The pointer let go and away, the menu closed.
fn close(r: &Rig) {
    r.ui.set_sort_open(false);
    let position = slint::LogicalPosition::new(4.0, 400.0);
    r.adapter.window.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
    r.adapter.window.dispatch_event(WindowEvent::PointerExited);
}

fn save(out: &Path, name: &str, px: &[u8]) {
    std::fs::write(out.join(format!("{name}.rgba")), px).expect("a frame");
}

fn overview_box(r: &Rig) -> [f32; 4] {
    let o = E::find_by_element_type_name(&r.ui, "FolderOverview").next().expect("the overview");
    [o.absolute_position().x, o.absolute_position().y, o.size().width, o.size().height]
}

fn place(out: &Path, name: &str, r: &Rig, menu: [f32; 4], tip: [f32; 4], overview: [f32; 4]) {
    let size = r.target.size();
    let theme = r.ui.global::<Theme>();
    let (m, t) = (menu.map(|v| v * SCALE), tip.map(|v| v * SCALE));
    let o = overview.map(|v| v * SCALE);
    std::fs::write(
        out.join(format!("{name}.txt")),
        format!(
            "{} {} {SCALE} {} {} {} {} {} {} {} {} {} {} {} {} {} {}\n",
            size.width, size.height, m[0], m[1], m[2], m[3], theme.get_radius() * SCALE, t[0], t[1], t[2], t[3], theme.get_radius_sm() * SCALE, o[0], o[1], o[2], o[3]
        ),
    )
    .expect("the place");
    println!("OVERVIEW: {name}: the menu at {menu:?}, the tooltip at {tip:?}");
}

fn menu_box(r: &Rig) -> [f32; 4] {
    let e = E::find_by_element_id(&r.ui, "MainWindow::sortmenu")
        .next()
        .and_then(|m| m.query_descendants().match_id("MenuPanel::panel").find_first())
        .expect("the Sort menu's panel");
    let (p, s) = (e.absolute_position(), e.size());
    [p.x, p.y, s.width, s.height]
}

fn tip_box(r: &Rig) -> [f32; 4] {
    let g = glass_registry::report(&r.ui, GlassId::Tip).rect;
    [g.x, g.y, g.w, g.h]
}

/// One shot in the new glass: the frames for the Python real glass (see the head of this file).
fn glass_shot(s: &Shot, out: &Path, name: &str, case: &Case, library: bool, what: Hand) {
    let r = &s.r;
    let draw = || {
        let _ = s.frames(true);
    };
    give(r, case, library, &draw);
    hand(r, what, &draw);
    // The tooltip, if one shows: taken down for the menu's own frames, put back for its mattes.
    let tip = r.ui.global::<Tip>();
    let (words, now) = (tip.get_text(), tip.get_now());
    tip.set_text("".into());
    save(out, &format!("{name}-open"), &s.frames(true));
    let (menu, overview) = (menu_box(r), overview_box(r));
    for (tone, v) in [("black", 0u8), ("white", 255u8)] {
        s.ground.flat(r, v);
        save(out, &format!("{name}-{tone}"), &s.frames(false));
    }
    let mut tip_at = [0.0; 4];
    if !words.is_empty() {
        tip.set_text(words);
        tip.set_now(now);
        save(out, &format!("{name}-tipwhite"), &s.frames(false));
        tip_at = tip_box(r);
        s.ground.flat(r, 0);
        save(out, &format!("{name}-tipblack"), &s.frames(false));
    }
    s.ground.real(r);
    close(r);
    save(out, &format!("{name}-closed"), &s.frames(true));
    place(out, name, r, menu, tip_at, overview);
}

/// The legacy look's window: the photo view over `photo`, or the Library.
struct Old {
    r: Rig,
    lib: Option<std::path::PathBuf>,
}

impl Old {
    fn new(gpu: &Gpu, library: bool, names: &[title_row::Crumb], photo: &Image) -> Old {
        let phys = ((LOGICAL.0 as f32 * SCALE) as u32, (LOGICAL.1 as f32 * SCALE) as u32);
        let r = setup_at(gpu, SCALE, phys, library, Bg::Bright);
        r.ui.set_glass_on(false);
        r.ui.set_stage_under_on(false);
        r.ui.set_welcome_open(false);
        title_row::wire(&r.ui);
        let lib = library.then(|| std::path::PathBuf::from(names.last().expect("a folder").path.as_str()));
        let old = Old { r, lib };
        let r = &old.r;
        if library {
            super::stage_look_lglass::library(r, false);
            r.ui.set_roll_float_on(false);
            let _ = old.frame(gpu);
            let e = E::find_by_element_id(&r.ui, "RollStage::rollimage").next().expect("the roll's picture");
            let (w, h) = (e.size().width.round() as u32, e.size().height.round() as u32);
            r.ui.set_roll_picture(Image::try_from(super::stage_look_lglass::roll_picture(gpu, w, h, 0, SCALE, None)).expect("the roll's picture"));
        } else {
            title_row::set_crumbs(&r.ui, names);
            let s = photo.size();
            r.ui.set_photo(photo.clone());
            r.ui.set_img_aspect(s.width as f32 / s.height as f32);
            r.ui.set_zoom(1.6);
            r.ui.set_film_visible(true);
        }
        r.adapter.window.dispatch_event(WindowEvent::PointerExited);
        old
    }

    /// Three frames a minute apart (every animation ends, a waiting tooltip shows); the last.
    fn frame(&self, gpu: &Gpu) -> Vec<u8> {
        let r = &self.r;
        let mut px = Vec::new();
        for _ in 0..3 {
            CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
            slint::platform::update_timers_and_animations();
            title_row::tick(&r.ui, self.lib.as_deref(), self.lib.as_deref());
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            px = read_rgba(gpu, &r.target);
        }
        px
    }

    /// The old frost as the app makes it, from `behind` (the frame without the menu): the whole content's picture
    /// (192 px across, box blur) and the menu's crop (its box and 48 px round it, half size, Gaussian 14 px).
    fn frost(&self, behind: &[u8]) {
        let r = &self.r;
        let size = r.target.size();
        let top = r.ui.get_content_top();
        let (cw, ch) = (LOGICAL.0 as f32, LOGICAL.1 as f32 - top);
        // The frame's pixel under a place of the content (app px), nearest.
        let sample = |x: f32, y: f32| -> [u8; 4] {
            let (px, py) = (((x * SCALE) as u32).min(size.width - 1), (((y + top) * SCALE) as u32).min(size.height - 1));
            let p = ((py * size.width + px) * 4) as usize;
            [behind[p], behind[p + 1], behind[p + 2], 255]
        };
        let picture = |x0: f32, y0: f32, w: f32, h: f32, scale: f32| -> (Vec<u8>, u32, u32) {
            let (pw, ph) = ((w * scale).round().max(1.0) as u32, (h * scale).round().max(1.0) as u32);
            let mut buf = Vec::with_capacity((pw * ph * 4) as usize);
            for y in 0..ph {
                for x in 0..pw {
                    buf.extend_from_slice(&sample(x0 + (x as f32 + 0.5) / scale, y0 + (y as f32 + 0.5) / scale));
                }
            }
            (buf, pw, ph)
        };
        let image = |buf: &[u8], w: u32, h: u32| Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(buf, w, h));
        // `backdrop::compose`.
        let old_scale = (192.0 / cw.max(ch)).min(1.0);
        let scale = old_scale.min(256.0 / cw.max(ch));
        let (mut buf, w, h) = picture(0.0, 0.0, cw, ch, scale);
        glass_blur::box_blur(&mut buf, w, h, (5.0 * scale / old_scale).round().max(1.0) as i32);
        r.ui.set_blur_backdrop(image(&buf, w, h));
        // `window_glass::frost_region` and `backdrop::compose_menu`.
        let (mx, my, mw, mh) = (r.ui.get_context_menu_x(), r.ui.get_context_menu_y(), r.ui.get_context_menu_w(), r.ui.get_context_menu_h());
        let (x0, y0) = ((mx - 48.0).max(0.0), (my - 48.0).max(0.0));
        let (x1, y1) = ((mx + mw + 48.0).min(cw), (my + mh + 48.0).min(ch));
        let scale = 0.5f32.min(512.0 / (x1 - x0).max(y1 - y0).max(1.0));
        let (mut buf, w, h) = picture(x0, y0, x1 - x0, y1 - y0, scale);
        glass_blur::gaussian_blur(&mut buf, w, h, 14.0 * scale);
        r.ui.set_menu_backdrop(image(&buf, w, h));
        r.ui.set_menu_blur_x(x0);
        r.ui.set_menu_blur_y(y0);
        r.ui.set_menu_blur_w(x1 - x0);
        r.ui.set_menu_blur_h(y1 - y0);
        r.ui.set_menu_blur_ready(true);
    }

    fn shot(&self, gpu: &Gpu, out: &Path, name: &str, case: &Case, library: bool, what: Hand) {
        let r = &self.r;
        let behind = self.frame(gpu);
        let draw = || {
            let _ = self.frame(gpu);
        };
        give(r, case, library, &draw);
        self.frost(&behind);
        hand(r, what, &draw);
        save(out, name, &self.frame(gpu));
        let tip = if r.ui.global::<Tip>().get_text().is_empty() { [0.0; 4] } else { tip_box(r) };
        place(out, name, r, menu_box(r), tip, overview_box(r));
        close(r);
        r.ui.set_menu_blur_ready(false);
        draw();
    }

    fn end(self) {
        self.r.ui.hide().ok();
    }
}

pub fn run(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("the frames' folder");
    let photo = std::env::var_os("FALCON_LOOK_OVERVIEW_DATA")
        .map(std::path::PathBuf::from)
        .and_then(|d| {
            let t = std::fs::read_to_string(d.join("photo.txt")).ok()?;
            let v: Vec<u32> = t.split_whitespace().map(|x| x.parse().expect("a size")).collect();
            Some(Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(&std::fs::read(d.join("photo.rgba")).expect("the photo"), v[0], v[1])))
        })
        .unwrap_or_else(|| super::stage_look_c2::pic(1500, 1000, &super::stage_look_c2::white));
    let file = Some("IMG_1017.JPG");
    // (shot, the list, the Library?, the pointer)
    let shots: Vec<(&str, Case, bool, Hand)> = vec![
        ("three-rest", three(1), false, Hand::Away),
        ("three-hover", three(1), false, Hand::OnLine),
        ("three-held", three(1), false, Hand::Dragged(46.0)),
        ("one", one(), false, Hand::Away),
        ("many", many(), false, Hand::Away),
        ("merged", three(2), false, Hand::Away),
        ("library", three(1), true, Hand::Away),
    ];
    let names = |library: bool| crumbs(&["Pictures", "2026-10-24 Harbour"], if library { None } else { file });
    for (name, case, library, what) in &shots {
        // The new glass ("Glass pills", the default way of the title bar).
        let mut s = window(gpu, LOGICAL, 1, *library, &names(*library), &photo);
        s.ids = &[GlassId::SortMenu, GlassId::Tip];
        glass_shot(&s, out, &format!("glass-{name}"), case, *library, *what);
        s.end();
        // Legacy blur.
        let old = Old::new(gpu, *library, &names(*library), &photo);
        old.shot(gpu, out, &format!("legacy-{name}"), case, *library, *what);
        old.end();
    }
    println!("OVERVIEW: frames written to {}", out.display());
}

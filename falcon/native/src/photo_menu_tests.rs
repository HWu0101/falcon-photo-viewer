//! THE PHOTO MENU'S ROWS AGAINST THE TWO MENUS AS THE WINDOW DRAWS THEM (the clean-up's step 1.6 (a)). For each source
//! and each state that changes a row, the menu is opened through its real open site; its drawn rows are read top to
//! bottom (the header, the separators, the rating row, each `MenuItem`'s words, key and availability) and compared with
//! `photo_menu::view` over the door's facts and the window's own `menu-live`; then each live term is flipped WITH THE
//! MENU OPEN and the rows are compared again without reopening. The Library's two sources run the same comparison on
//! the roll's rig (`photo_menu_library_tests.rs`, a child of `roll_review_tests.rs`, where that rig lives).
//!
//! Also here: the door (the open folder's populate writes, fact for fact, what it wrote at BASE `572a6593`: a copy of
//! BASE's body, kept in this file, runs on the same fixture; `photo-menu-rev` steps at each open; the source each of the
//! photo view's five sites hands the door) and the callback (`photo-menu-view` answers `view` with the door's facts).
//!
//! PROVED FROM THE DRAWN ELEMENTS: the number of rows and their order, where the separators fall, the header's words
//! and whether it can be clicked, each item's words, key and availability. PROVED ONLY BY EVALUATING THE SAME FACTS
//! (the markup's expressions over the window's own properties, `extras`): bold, checked, the icons and their on states,
//! the rating row's label, weight, armed pill and the rating its stars show. The pictures of step (c) prove those drawn.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use i_slint_core::items::PointerEventButton;
use slint::{ComponentHandle, Model, SharedString};

use super::{opened, rows, view, MenuFacts, Row, Source};
use crate::clipboard::OpenFolder;
use crate::test_rig::{boot, click_button, find, flush, frame, hover, mid, rect, E};
use crate::ui;

// ── THE ENGINE (the Library's rows use it too) ────────────────────────────────────────────────────────────────────

/// One row as the window draws it, or as Rust says it: what the rig can read off an element.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Drawn {
    Header { text: String, clickable: bool },
    Separator,
    Rating,
    Item { text: String, key: String, enabled: bool },
}

/// Whether the source opens the Review tile's menu (else the photo menu).
pub(crate) fn review_menu(source: Source) -> bool {
    matches!(source, Source::ReviewTile | Source::LibraryReviewTile)
}

/// The open menu's rows as the window draws them, top to bottom.
pub(crate) fn drawn(app: &ui::MainWindow, review: bool) -> Vec<Drawn> {
    frame(app);
    let host = if review { "MainWindow::sctxmenu / MenuPanel::panel" } else { "MainWindow::ctxmenu / MenuPanel::panel" };
    let panel = find(app, host).first().map(rect).unwrap_or_else(|| panic!("the menu {host} is open"));
    let inside = |e: &E| {
        let (x, y) = mid(rect(e));
        x > panel.0 && x < panel.0 + panel.2 && y > panel.1 && y < panel.1 + panel.3
    };
    let mut rows: Vec<(f32, Drawn)> = Vec::new();
    let header_text = E::find_by_element_id(app, "MenuHeader::htxt").find(|e| inside(e))
        .and_then(|e| e.accessible_label()).map(|s| s.to_string()).unwrap_or_default();
    for e in E::find_by_element_type_name(app, "MenuHeader").filter(|e| inside(e)) {
        let clickable = e.accessible_enabled().unwrap_or(false);
        rows.push((rect(&e).1, Drawn::Header { text: header_text.clone(), clickable }));
    }
    for e in E::find_by_element_type_name(app, "MenuSep").filter(|e| inside(e)) {
        rows.push((rect(&e).1, Drawn::Separator));
    }
    for e in find(app, if review { "MainWindow::sctxmenu / PhotoMenuRow::stars" } else { "MainWindow::ctxmenu / PhotoMenuRow::stars" }).into_iter().filter(|e| inside(e)) {
        rows.push((rect(&e).1, Drawn::Rating));
    }
    for e in E::find_by_element_type_name(app, "MenuItem").filter(|e| inside(e)) {
        rows.push((rect(&e).1, Drawn::Item {
            text: e.accessible_label().map(|s| s.to_string()).unwrap_or_default(),
            key: e.accessible_description().map(|s| s.to_string()).unwrap_or_default(),
            enabled: e.accessible_enabled().unwrap_or(true),
        }));
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, d)| d).collect()
}

/// The rows Rust says the menu draws: the source's rows in order, each as [`view`] shows it.
pub(crate) fn expected(source: Source, facts: &MenuFacts, live: &ui::MenuLive) -> Vec<Drawn> {
    rows(source)
        .map(|row| (row, view(row, source, facts, live)))
        .filter(|(_, v)| v.shown)
        .map(|(row, v)| match row {
            Row::Header => Drawn::Header { text: v.text.to_string(), clickable: v.enabled },
            Row::Separator => Drawn::Separator,
            Row::Rating => Drawn::Rating,
            _ => Drawn::Item { text: v.text.to_string(), key: v.shortcut.to_string(), enabled: v.enabled },
        })
        .collect()
}

/// THE COMPARISON of the open menu with Rust's rows, each difference written to `faults` under `label`: the drawn rows
/// against [`expected`] (the door's source and facts, the window's `menu-live`), the callback against [`view`], and
/// the fields the rig cannot read against the markup's expressions over the window's properties ([`extras`]).
pub(crate) fn compare(app: &ui::MainWindow, label: &str, faults: &mut Vec<String>) {
    flush();
    let Some((source, facts)) = opened(app) else {
        faults.push(format!("{label}: the door kept no menu"));
        return;
    };
    let live = app.get_menu_live();
    if review_menu(source) != app.get_sel_ctx_open() || review_menu(source) == app.get_ctx_open() {
        faults.push(format!("{label}: the door recorded {source:?}, the window opened the {} menu",
            if app.get_sel_ctx_open() { "Review tile's" } else { "photo" }));
        return;
    }
    let want = expected(source, &facts, &live);
    let got = drawn(app, review_menu(source));
    if want.len() != got.len() {
        let at = want.iter().zip(&got).position(|(w, g)| w != g).unwrap_or(want.len().min(got.len()));
        faults.push(format!(
            "{label} ({source:?}): {} rows drawn, {} said; first difference at row {at}: drawn {:?}, said {:?}",
            got.len(), want.len(), got.get(at), want.get(at)
        ));
    } else {
        for (at, (w, g)) in want.iter().zip(&got).enumerate().filter(|(_, (w, g))| w != g) {
            faults.push(format!("{label} ({source:?}): row {at}: drawn {g:?}, said {w:?}"));
        }
    }
    for row in Row::ALL {
        let answer = app.invoke_photo_menu_view(review_menu(source), row as i32, live.clone());
        if answer != view(row, source, &facts, &live) {
            faults.push(format!("{label}: the callback's {row:?} is not the view's"));
        }
    }
    extras(app, source, &facts, &live, label, faults);
}

/// The fields no element tells the rig, against the BASE markup's own expressions: over the door's facts where BASE's
/// read a fact's property (the facts left the window's root in step (c)), over the window's properties where it read
/// one (BASE's derived `ctx-armed`, `ctx-uniform`, `ctx-count` and `ctx-rate-armed`, written out here as BASE's
/// markup declared them: the roll's over the Library, else `bulk-actions-armed`, `bulk-uniform-rating`, `count-selected`).
fn extras(app: &ui::MainWindow, source: Source, facts: &MenuFacts, live: &ui::MenuLive, label: &str, faults: &mut Vec<String>) {
    let plural = facts.plural;
    let roll = facts.roll.as_ref();
    let ctx_armed = roll.map_or_else(|| app.get_bulk_actions_armed(), |r| r.armed);
    let ctx_uniform = roll.map_or_else(|| app.get_bulk_uniform_rating(), |r| r.uniform);
    let ctx_count = roll.map_or_else(|| app.get_count_selected(), |r| r.count);
    for row in rows(source) {
        let v = view(row, source, facts, live);
        if !v.shown {
            continue;
        }
        // (bold, checked, icon, icon-on, danger-on) as the markup binds them
        let markup = match row {
            Row::Header | Row::Separator => continue,
            Row::Rating => {
                let rate_armed = ctx_armed && facts.tile_selected;
                let stars = if rate_armed { ctx_uniform } else { facts.rating };
                let pill = rate_armed && !plural;
                let said = (v.text.to_string(), v.bold, v.pill, v.stars, v.icon);
                let window = (facts.rate_label.to_string(), plural, pill, stars, 21);
                if said != window {
                    faults.push(format!("{label}: the rating row (label, weight 700, pill, stars, icon) said {said:?}, window {window:?}"));
                }
                continue;
            }
            Row::Flag => (plural, !plural && facts.flag, 3, !plural && facts.flag, false),
            Row::Reject => (plural, !plural && facts.reject, 4, false, !plural && facts.reject),
            Row::Unmark => (plural, false, 5, false, false),
            Row::DeleteSelected => (false, false, 20, false, false),
            Row::Undo => (false, false, 6, false, false),
            Row::Redo => (false, false, 7, false, false),
            Row::Select => (false, false, 8, false, false),
            Row::SelectAll => (false, false, 9, false, false),
            Row::ClearSelection => (ctx_count > 0, false, 10, false, false),
            Row::SelectNew => (false, false, 11, false, false),
            Row::CompareA => (false, false, 12, false, false),
            Row::CompareB => (false, false, 13, false, false),
            Row::CopyFinished => (plural, false, 14, false, false),
            Row::CopyRaw => (plural, false, 15, false, false),
            Row::CopyBoth => (plural, false, 16, false, false),
            Row::ZoomToFit => (false, false, 22, false, false),
            Row::RotateRight => (plural, false, 1, false, false),
            Row::RotateLeft => (plural, false, 2, false, false),
            Row::InfoPanel => (false, false, 23, false, false),
            Row::Immersive => (false, false, 17, false, false),
            Row::ViewExif => (false, false, 18, false, false),
            Row::Reveal => (plural, false, 19, false, false),
            Row::DeleteThis => (false, false, 20, false, false),
            Row::OpenInPhotoView => (false, false, 24, false, false),
            Row::CopyPath => (false, false, 27, false, false),
        };
        let said = (v.bold, v.checked, v.icon, v.icon_on, v.danger_on);
        if said != markup {
            faults.push(format!("{label}: {row:?} (bold, checked, icon, icon-on, danger-on) said {said:?}, markup {markup:?}"));
        }
    }
}

/// The window's keys as the app publishes them at boot (the default key map), and the reveal verb.
pub(crate) fn keys_as_the_app(app: &ui::MainWindow) {
    let map: std::collections::HashMap<String, String> = crate::ACTIONS.iter().map(|(a, _, d)| (a.to_string(), d.to_string())).collect();
    crate::support::refresh_menu_shortcuts(app, &map);
    app.set_reveal_verb(crate::i18n::tr(crate::platform::PLATFORM.reveal_verb).into()); // `main.rs` sets it at boot
}

/// One live term flipped with the menu open: its name, and the flip, which returns the step that puts it back.
pub(crate) type Flip = (&'static str, fn(&ui::MainWindow) -> Box<dyn Fn(&ui::MainWindow)>);

/// Every live term a row follows, each flipped from the case's value to another.
pub(crate) fn live_flips() -> [Flip; 17] {
    [
        ("can-cull-undo", |a| { let was = a.get_can_cull_undo(); a.set_can_cull_undo(!was); Box::new(move |a| a.set_can_cull_undo(was)) }),
        ("can-cull-redo", |a| { let was = a.get_can_cull_redo(); a.set_can_cull_redo(!was); Box::new(move |a| a.set_can_cull_redo(was)) }),
        ("cull-undo-label", |a| {
            let was = a.get_cull_undo_label();
            a.set_cull_undo_label(if was == "Undo move" { "Undo" } else { "Undo move" }.into());
            Box::new(move |a| a.set_cull_undo_label(was.clone()))
        }),
        ("count-all", |a| { let was = a.get_count_all(); a.set_count_all(if was >= 2 { 1 } else { 9 }); Box::new(move |a| a.set_count_all(was)) }),
        ("count-selected", |a| { let was = a.get_count_selected(); a.set_count_selected(if was > 0 { 0 } else { 2 }); Box::new(move |a| a.set_count_selected(was)) }),
        ("bulk-uniform-rating", |a| { let was = a.get_bulk_uniform_rating(); a.set_bulk_uniform_rating(if was == 4 { -1 } else { 4 }); Box::new(move |a| a.set_bulk_uniform_rating(was)) }),
        ("sel-open", |a| { let was = a.get_sel_open(); a.set_sel_open(!was); Box::new(move |a| a.set_sel_open(was)) }),
        ("sel-row-count", |a| { let was = a.get_sel_row_count(); a.set_sel_row_count(if was > 0 { 0 } else { 3 }); Box::new(move |a| a.set_sel_row_count(was)) }),
        ("lib-sel-row-count", |a| { let was = a.get_lib_sel_row_count(); a.set_lib_sel_row_count(if was > 0 { 0 } else { 3 }); Box::new(move |a| a.set_lib_sel_row_count(was)) }),
        ("immersive", |a| { let was = a.get_immersive(); a.set_immersive(!was); Box::new(move |a| a.set_immersive(was)) }),
        ("compare", |a| { let was = a.get_compare(); a.set_compare(!was); Box::new(move |a| a.set_compare(was)) }),
        ("capture-armed", |a| { let was = a.get_capture_armed(); a.set_capture_armed(!was); Box::new(move |a| a.set_capture_armed(was)) }),
        ("zoom (at-fit)", |a| { let was = a.get_zoom(); a.set_zoom(if was > 1.0 { 1.0 } else { 2.0 }); Box::new(move |a| a.set_zoom(was)) }),
        ("info-open", |a| { let was = a.get_info_open(); a.set_info_open(!was); Box::new(move |a| a.set_info_open(was)) }),
        ("info-min (info-cmd-title)", |a| { let was = a.get_info_min(); a.set_info_min(!was); Box::new(move |a| a.set_info_min(was)) }),
        ("opening-photo", |a| { let was = a.get_opening_photo(); a.set_opening_photo(!was); Box::new(move |a| a.set_opening_photo(was)) }),
        ("about-open (modal-open)", |a| { let was = a.get_about_open(); a.set_about_open(!was); Box::new(move |a| a.set_about_open(was)) }),
    ]
}

/// Every live term a row follows, flipped one at a time with the menu open (each from the case's value to another,
/// then back), the rows compared after each flip.
pub(crate) fn flip_every_live_term(app: &ui::MainWindow, label: &str, faults: &mut Vec<String>) {
    let rev = app.get_photo_menu_rev();
    for (name, flip) in live_flips() {
        let back = flip(app);
        compare(app, &format!("{label}, {name} flipped with the menu open"), faults);
        back(app);
    }
    compare(app, &format!("{label}, every term back"), faults);
    if app.get_photo_menu_rev() != rev {
        faults.push(format!("{label}: a live term reopened the menu"));
    }
}

// ── THE OPEN FOLDER: a generated fixture, read by the real populate ───────────────────────────────────────────────

const GEN: u64 = 7;

/// The cells the open folder's populate reads, over eight generated photos: 0 a JPG; 1 a RAW only, flagged, rated 3;
/// 2 a RAW + JPG, rejected, rated 5; 3 a JPG online only (a delete asks); 4 an animated GIF; 5 a JPG flagged and
/// rated 1; 6 and 7 JPGs (7 rated 2).
pub(crate) struct Folder {
    current: RefCell<usize>,
    shots: Mutex<crate::identity::LiveList>,
    folders: Rc<crate::folder_table::FolderTable>,
    review: crate::review_store::ReviewStore,
    select_set: RefCell<crate::support::SelectSet>,
    cur_dir: RefCell<String>,
    gif_animated: RefCell<crate::tick::AnimatedGifs>,
    generation: AtomicU64,
}

impl Folder {
    pub(crate) fn new() -> Rc<Folder> {
        let shot = |id: usize, raw: bool, jpg: bool, cloud: bool, gif: bool| falcon_decode::Shot {
            id,
            name: format!("p{id:04}"),
            has_raw: raw,
            has_jpg: jpg,
            raw: raw.then(|| PathBuf::from(format!("X:/generated/p{id:04}.nef"))),
            jpg: jpg.then(|| PathBuf::from(format!("X:/generated/p{id:04}.{}", if gif { "gif" } else { "jpg" }))),
            kind: if gif { falcon_decode::SrcKind::Gif } else { falcon_decode::SrcKind::Jpeg },
            cloud_placeholder: cloud,
            sniffed: None,
        };
        let shots = vec![
            shot(0, false, true, false, false),
            shot(1, true, false, false, false),
            shot(2, true, true, false, false),
            shot(3, false, true, true, false),
            shot(4, false, true, false, true),
            shot(5, false, true, false, false),
            shot(6, false, true, false, false),
            shot(7, false, true, false, false),
        ];
        let n = shots.len();
        let folders = Rc::new(crate::folder_table::FolderTable::new());
        folders.land_open("X:/generated", false);
        let review = crate::review_store::ReviewStore::new(folders.clone());
        review.install(Arc::new(crate::identity::ShotIndex::first(n)), vec![0, 3, 5, 0, 0, 1, 0, 2],
            vec![0, crate::MARK_FLAG, crate::MARK_REJECT, 0, 0, crate::MARK_FLAG, 0, 0]);
        let gif_animated = RefCell::new(crate::tick::AnimatedGifs::default());
        gif_animated.borrow_mut().note(GEN, 4, true);
        Rc::new(Folder {
            current: RefCell::new(0),
            shots: Mutex::new(crate::identity::LiveList::new(Arc::new(shots), Arc::new(crate::identity::ShotIndex::first(n)))),
            folders,
            review,
            select_set: RefCell::new(crate::support::SelectSet::default()),
            cur_dir: RefCell::new(String::new()),
            gif_animated,
            generation: AtomicU64::new(GEN),
        })
    }

    pub(crate) fn cells(&self) -> OpenFolder<'_> {
        OpenFolder {
            current: &self.current,
            shots: &self.shots,
            review: &self.review,
            select_set: &self.select_set,
            folders: &self.folders,
            cur_dir: &self.cur_dir,
            gif_animated: &self.gif_animated,
            generation: &self.generation,
        }
    }

    /// The selection, and the two window terms the tick's sweep publishes from it (`count-selected`,
    /// `bulk-uniform-rating`), as the app has them.
    fn select(&self, app: &ui::MainWindow, picks: &[usize]) {
        let mut set = self.select_set.borrow_mut();
        *set = crate::support::SelectSet::default();
        for &i in picks {
            set.toggle(i);
        }
        app.set_count_selected(picks.len() as i32);
        let ratings = self.review.ratings();
        app.set_bulk_uniform_rating(crate::support::uniform_rating(picks, &ratings[..]).unwrap_or(-1));
    }
}

/// The open folder's two populate callbacks as `clipboard::wire` registers them (the populate itself; the serial and
/// the stamp are the app's), over the fixture.
pub(crate) fn wire_populate(app: &ui::MainWindow, folder: &Rc<Folder>) {
    let (aw, f) = (app.as_weak(), folder.clone());
    app.on_ctx_populate(move |idx, x, y| {
        if let Some(a) = aw.upgrade() {
            crate::clipboard::populate(&a, idx, (x, y), Source::PhotoView, &f.cells());
        }
    });
    let (aw, f) = (app.as_weak(), folder.clone());
    app.on_review_menu_populate(move |idx, x, y| {
        if let Some(a) = aw.upgrade() {
            crate::clipboard::populate(&a, idx, (x, y), Source::ReviewTile, &f.cells());
        }
    });
}

/// The photo view's five open sites.
#[derive(Clone, Copy, Debug)]
enum Site {
    /// A right press on the stage (the photo shown: `current`).
    Stage,
    /// A right press on a filmstrip thumb.
    Film(i32),
    /// A right press on a grid tile.
    Grid(i32),
    /// A right press on Compare's half A (`cmp-a-idx`).
    CompareA(i32),
    /// A right press on a tile of the Review panel.
    ReviewTile(i32),
}

const W: f32 = 1280.0;
const H: f32 = 1400.0;

fn tiles(n: i32) -> Vec<ui::FilmItem> {
    (0..n).map(|i| ui::FilmItem { idx: i, badge: "JPG".into(), name: "Generated".into(), valid: true, ..Default::default() }).collect()
}

/// Closes both menus and opens one through the site: each site's markup calls the populate the app wires.
fn open_at(app: &ui::MainWindow, folder: &Folder, site: Site) {
    app.set_ctx_open(false);
    app.set_sel_ctx_open(false);
    app.set_grid_open(false);
    flush();
    match site {
        Site::Stage => {
            hover(app, 640.0, 500.0);
            click_button(app, 640.0, 500.0, PointerEventButton::Right);
        }
        Site::Film(k) => {
            app.set_film(slint::ModelRc::new(slint::VecModel::from(tiles(8))));
            app.set_film_offset_px(0.0);
            frame(app);
            let strip = rect(&E::find_by_element_id(app, "MainWindow::ta").next().expect("the filmstrip's touch area"));
            let (x, y) = (strip.0 + 128.0 * k as f32 + 60.0, strip.1 + strip.3 * 0.6);
            hover(app, x, y);
            click_button(app, x, y, PointerEventButton::Right);
        }
        Site::Grid(k) => {
            app.set_grid_open(true);
            app.set_grid_cols(2);
            app.set_grid_dock_w(264.0);
            app.set_grid_virtual_h(2000.0);
            app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(tiles(8))));
            frame(app);
            hover(app, 640.0, 500.0);
            let mut tile: Vec<E> = E::find_by_element_type_name(app, "GridThumb").collect();
            tile.sort_by(|p, q| {
                let (a, b) = (rect(p), rect(q));
                a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0))
            });
            let (x, y) = mid(rect(&tile[k as usize]));
            hover(app, x, y);
            click_button(app, x, y, PointerEventButton::Right);
        }
        Site::CompareA(a) => {
            app.set_cmp_a_idx(a);
            app.set_cmp_b_idx(if a == 6 { 7 } else { 6 });
            app.set_compare(true);
            flush();
            hover(app, 640.0, 500.0);
            frame(app);
            let cta = rect(&E::find_by_element_id(app, "MainWindow::cta").next().expect("Compare's touch area"));
            let (x, y) = (cta.0 + cta.2 * 0.25, cta.1 + cta.3 * 0.5);
            hover(app, x, y);
            click_button(app, x, y, PointerEventButton::Right);
        }
        Site::ReviewTile(i) => {
            let item = |idx: i32| ui::FilmItem { idx, name: "Generated".into(), badge: "JPG".into(), valid: true, ..Default::default() };
            app.set_sel_rows(slint::ModelRc::new(slint::VecModel::from(vec![ui::SelTileRow { a: item(i), b: item(if i == 6 { 7 } else { 6 }), has_b: true }])));
            crate::review_rows::Source::Folder.publish_list(app, &crate::review_rows::Lay::one_run(2));
            crate::review_rows::Source::Folder.publish_window(app, &crate::review_rows::Window::default());
            app.set_sel_open(true);
            flush();
            hover(app, W - 20.0, H - 20.0);
            let mut tile: Vec<E> = E::find_by_element_id(app, "SelTile::jta").filter(|e| e.size().width > 1.0).collect();
            tile.sort_by(|p, q| p.absolute_position().x.total_cmp(&q.absolute_position().x));
            let (x, y) = mid(rect(&tile[0]));
            hover(app, x, y);
            click_button(app, x, y, PointerEventButton::Right);
        }
    }
    let _ = folder;
    flush();
}

/// The window and the fixture a case starts from: the photo view showing photo 0 of the eight, nothing selected,
/// nothing to undo, the copy keys' order as Settings starts (finished image, RAW, both).
fn start(app: &ui::MainWindow, folder: &Folder) {
    app.set_ctx_open(false);
    app.set_sel_ctx_open(false);
    for (set, on) in [
        (ui::MainWindow::set_compare as fn(&ui::MainWindow, bool), false),
        (ui::MainWindow::set_immersive, false),
        (ui::MainWindow::set_sel_open, false),
        (ui::MainWindow::set_capture_armed, false),
        (ui::MainWindow::set_can_cull_undo, false),
        (ui::MainWindow::set_can_cull_redo, false),
        (ui::MainWindow::set_opening_photo, false),
        (ui::MainWindow::set_about_open, false),
        (ui::MainWindow::set_info_open, true),
        (ui::MainWindow::set_info_min, false),
        (ui::MainWindow::set_grid_open, false),
    ] {
        set(app, on);
    }
    app.set_cull_undo_label("Undo".into());
    app.set_zoom(1.0);
    app.set_count_all(8);
    app.set_sel_row_count(0);
    app.set_lib_sel_row_count(0);
    prefs(app, &[0, 1, 2]);
    *folder.current.borrow_mut() = 0;
    folder.select(app, &[]);
    folder.folders.row().drive_asks.set(false);
    *folder.folders.row().export_manifest.borrow_mut() = None;
    flush();
}

/// The copy keys' order in Settings (the window's `copy-pref-model`): 0 the finished image, 1 RAW, 2 both.
fn prefs(app: &ui::MainWindow, order: &[i32]) {
    let rows: Vec<ui::CopyPrefRow> = order.iter().map(|&mode| ui::CopyPrefRow { mode, label: SharedString::new(), enabled: true }).collect();
    app.set_copy_pref_model(slint::ModelRc::new(slint::VecModel::from(rows)));
}

/// One state of the open folder's menus: what it sets, and the site it opens through.
type Case = (&'static str, Site, fn(&ui::MainWindow, &Folder));

fn photo_view_cases() -> Vec<Case> {
    vec![
        ("one photo, a JPG", Site::Stage, |_, _| {}),
        ("one photo, a RAW only, flagged and rated (filmstrip)", Site::Film(1), |_, _| {}),
        ("one photo, a RAW + JPG, rejected (grid)", Site::Grid(2), |_, _| {}),
        ("an online-only photo: the delete asks", Site::Film(3), |_, _| {}),
        ("the drive asks before a delete", Site::Stage, |_, f| f.folders.row().drive_asks.set(true)),
        ("an animated GIF: rotate blocked", Site::Film(4), |_, _| {}),
        ("the copy keys' order RAW first, on a RAW + JPG", Site::Film(2), |a, _| prefs(a, &[1, 0, 2])),
        ("the copy keys' order both first, on a RAW + JPG", Site::Film(2), |a, _| prefs(a, &[2, 1, 0])),
        ("the copy keys' order both first, on a JPG", Site::Stage, |a, _| prefs(a, &[2, 1, 0])),
        ("a selection of one, the photo in it", Site::Stage, |a, f| f.select(a, &[0])),
        ("a selection of three, the photo in it (counted)", Site::Film(5), |a, f| f.select(a, &[2, 5, 7])),
        ("a selection of three, the photo not in it", Site::Film(6), |a, f| f.select(a, &[2, 5, 7])),
        ("a counted selection of RAW and JPG, keys both first", Site::Film(2), |a, f| { prefs(a, &[2, 1, 0]); f.select(a, &[1, 2, 3]) }),
        ("a counted selection with an online-only photo", Site::Film(3), |a, f| f.select(a, &[0, 3])),
        ("Compare, the photo in a selection", Site::CompareA(5), |a, f| f.select(a, &[2, 5])),
        ("immersive", Site::Stage, |a, _| a.set_immersive(true)),
        ("immersive, a counted selection", Site::Stage, |a, f| { a.set_immersive(true); f.select(a, &[0, 1]) }),
        ("the Review panel open with rows", Site::Stage, |a, _| { a.set_sel_open(true); a.set_sel_row_count(2) }),
        ("the Review panel open, no rows", Site::Stage, |a, _| a.set_sel_open(true)),
        ("something to undo and to redo", Site::Stage, |a, _| { a.set_can_cull_undo(true); a.set_can_cull_redo(true) }),
        ("a move to undo", Site::Stage, |a, _| { a.set_can_cull_undo(true); a.set_cull_undo_label("Undo move".into()) }),
        ("an export record", Site::Stage, |_, f| *f.folders.row().export_manifest.borrow_mut() = Some(Default::default())),
        ("an export record, Compare", Site::CompareA(0), |_, f| *f.folders.row().export_manifest.borrow_mut() = Some(Default::default())),
        ("capture armed", Site::Stage, |a, _| a.set_capture_armed(true)),
        ("zoomed in", Site::Stage, |a, _| a.set_zoom(2.0)),
        ("the info panel closed", Site::Stage, |a, _| a.set_info_open(false)),
        ("one photo in the folder", Site::Stage, |a, _| a.set_count_all(1)),
        ("a Review tile, one photo", Site::ReviewTile(1), |a, _| { a.set_sel_row_count(1) }),
        ("a Review tile, a selection of one, the photo in it", Site::ReviewTile(5), |a, f| { a.set_sel_row_count(1); f.select(a, &[5]) }),
        ("a Review tile, counted", Site::ReviewTile(5), |a, f| { a.set_sel_row_count(1); f.select(a, &[2, 5, 7]) }),
        ("a Review tile, counted, an online-only photo", Site::ReviewTile(3), |a, f| { a.set_sel_row_count(1); f.select(a, &[3, 6]) }),
        ("a Review tile, the photo not in the selection", Site::ReviewTile(6), |a, f| { a.set_sel_row_count(1); f.select(a, &[2, 5]) }),
        ("a Review tile, a RAW + JPG, keys RAW first", Site::ReviewTile(2), |a, _| { a.set_sel_row_count(1); prefs(a, &[1, 0, 2]) }),
        ("a Review tile, an animated GIF", Site::ReviewTile(4), |a, _| a.set_sel_row_count(1)),
    ]
}

/// THE TABLE for the open folder's menus: each case opened through its site, compared, and every live term flipped
/// with the menu open. A case whose state should give a counted menu is checked to have given one, so the table
/// cannot pass on single menus alone. `language` runs once the window is made (Slint's selector needs it).
fn the_open_folders_table(language: fn()) -> Vec<String> {
    let app = boot(W, H);
    language();
    super::wire(&app);
    keys_as_the_app(&app);
    let folder = Folder::new();
    wire_populate(&app, &folder);
    let mut faults = Vec::new();
    let mut plural_seen = 0;
    for (name, site, set) in photo_view_cases() {
        start(&app, &folder);
        set(&app, &folder);
        flush();
        open_at(&app, &folder, site);
        let want_review = matches!(site, Site::ReviewTile(_));
        if (app.get_ctx_open(), app.get_sel_ctx_open()) != (!want_review, want_review) {
            faults.push(format!("{name}: the site did not open its menu"));
            continue;
        }
        plural_seen += usize::from(super::facts(&app).plural);
        compare(&app, name, &mut faults);
        flip_every_live_term(&app, name, &mut faults);
    }
    assert!(plural_seen >= 4, "the table opens counted menus ({plural_seen})");
    faults
}

/// THE EQUIVALENCE ROWS, the open folder's sources (the photo view's stage, a filmstrip thumb, a grid tile, a Compare
/// half; a Review tile), in English. The Library's: `photo_menu_library_tests.rs`.
///
/// FALSIFIERS (run red first, `cl16a-red2`, all in one build, each named by its own fault): swap Compare A and B in
/// `REVIEW_ORDER` (the Review tiles' rows differ at row 2); `PHOTO_VIEW.flag_key_only_while_armed: false` (the counted,
/// unarmed photo menu's "Flag 3" row shows its key); the stale live term `at-fit: false` in `menu-live`
/// (`main_window.slint`: "zoom (at-fit) flipped" differs).
#[test]
fn both_menus_draw_the_rows_rust_says_in_every_state_of_the_open_folder() {
    let faults = the_open_folders_table(|| {});
    assert!(faults.is_empty(), "{} difference(s):\n{}", faults.len(), faults.join("\n"));
}

/// The same table in the pseudo-language, with BOTH selectors set (Slint's bundled translation for the markup's words,
/// the app's packs for Rust's): a word Rust takes from another pack entry than the markup's `@tr` differs here.
#[cfg(falcon_pseudo_language)]
#[test]
fn both_menus_draw_the_rows_rust_says_in_the_pseudo_language() {
    let faults = the_open_folders_table(|| {
        slint::select_bundled_translation("xx-TEST").expect("every non-release build bundles xx-TEST");
        crate::i18n::use_pseudo_language();
    });
    crate::i18n::use_english();
    assert!(faults.is_empty(), "{} difference(s):\n{}", faults.len(), faults.join("\n"));
}

// ── THE DOOR ──────────────────────────────────────────────────────────────────────────────────────────────────────

/// BASE'S WINDOW AS THE BASE COPIES WRITE IT (the facts left the window's root in step (c)): the window's own
/// properties are read through (`Deref`), and every fact property BASE's populates wrote is kept here by its BASE name,
/// as text, in one order ([`BaseWindow::facts`]). The copies' statements stay as BASE wrote them (`a.set_ctx_flag(..)`).
pub(crate) struct BaseWindow<'a> {
    app: &'a ui::MainWindow,
    facts: RefCell<Vec<(&'static str, String)>>,
}

macro_rules! base_facts {
    ($($set:ident: $name:literal: $t:ty,)*) => {
        /// Every fact property BASE's populates wrote, in the order the comparison reads them.
        pub(crate) const FACT_NAMES: [&str; 36] = [$($name),*];
        impl BaseWindow<'_> {
            $(pub(crate) fn $set(&self, v: $t) { self.put($name, v.to_string()) })*
        }
    };
}

base_facts! {
    set_ctx_roll: "ctx-roll": bool,
    set_ctx_idx: "ctx-idx": i32,
    set_ctx_target: "ctx-target": i32,
    set_ctx_rotate_blocked: "ctx-rotate-blocked": bool,
    set_ctx_rating: "ctx-rating": i32,
    set_ctx_flag: "ctx-flag": bool,
    set_ctx_reject: "ctx-reject": bool,
    set_ctx_has_finished: "ctx-has-finished": bool,
    set_ctx_has_raw: "ctx-has-raw": bool,
    set_ctx_copy_fmt_label: "ctx-copy-fmt-label": SharedString,
    set_ctx_rank_mode: "ctx-rank-mode": i32,
    set_ctx_clear_sel_label: "ctx-clear-sel-label": SharedString,
    set_ctx_bulk_flag_label: "ctx-bulk-flag-label": SharedString,
    set_ctx_bulk_reject_label: "ctx-bulk-reject-label": SharedString,
    set_ctx_bulk_unmark_label: "ctx-bulk-unmark-label": SharedString,
    set_ctx_bulk_copy_fin_label: "ctx-bulk-copy-fin-label": SharedString,
    set_ctx_bulk_copy_raw_label: "ctx-bulk-copy-raw-label": SharedString,
    set_ctx_bulk_copy_both_label: "ctx-bulk-copy-both-label": SharedString,
    set_ctx_bulk_copy_fin_on: "ctx-bulk-copy-fin-on": bool,
    set_ctx_bulk_copy_raw_on: "ctx-bulk-copy-raw-on": bool,
    set_ctx_bulk_copy_both_on: "ctx-bulk-copy-both-on": bool,
    set_ctx_bulk_delete_label: "ctx-bulk-delete-label": SharedString,
    set_delete_asks: "delete-asks": bool,
    set_ctx_bulk_rot_cw_label: "ctx-bulk-rot-cw-label": SharedString,
    set_ctx_bulk_rot_ccw_label: "ctx-bulk-rot-ccw-label": SharedString,
    set_ctx_reveal_label: "ctx-reveal-label": SharedString,
    set_ctx_has_manifest: "ctx-has-manifest": bool,
    set_ctx_sel_new_label: "ctx-sel-new-label": SharedString,
    set_ctx_tile_selected: "ctx-tile-selected": bool,
    set_ctx_header: "ctx-header": SharedString,
    set_ctx_plural: "ctx-plural": bool,
    set_ctx_rate_label: "ctx-rate-label": SharedString,
    set_ctx_roll_armed: "ctx-roll-armed": bool,
    set_ctx_roll_count: "ctx-roll-count": i32,
    set_ctx_roll_uniform: "ctx-roll-uniform": i32,
    set_ctx_roll_choose: "ctx-roll-choose": bool,
}

impl<'a> BaseWindow<'a> {
    /// Every fact unwritten (an empty text) over this window.
    pub(crate) fn new(app: &'a ui::MainWindow) -> Self {
        BaseWindow { app, facts: RefCell::new(FACT_NAMES.iter().map(|n| (*n, String::new())).collect()) }
    }
    fn put(&self, name: &'static str, v: String) {
        if let Some(slot) = self.facts.borrow_mut().iter_mut().find(|(n, _)| *n == name) {
            slot.1 = v;
        }
    }
    /// Every fact as BASE's populate left it, by name, in [`FACT_NAMES`]' order.
    pub(crate) fn facts(&self) -> Vec<(&'static str, String)> {
        self.facts.borrow().clone()
    }
}

impl std::ops::Deref for BaseWindow<'_> {
    type Target = ui::MainWindow;
    fn deref(&self) -> &ui::MainWindow {
        self.app
    }
}

/// THE DOOR'S FACTS under BASE's names, in [`FACT_NAMES`]' order (the comparison's other side): the facts the door keeps
/// for the open menu. The open folder's facts carry no roll ([`MenuFacts::roll`] `None`), so the roll's four read as
/// BASE's open folder populate left them: as `marked`.
pub(crate) fn door_facts(app: &ui::MainWindow, marked: &[(&'static str, String)]) -> Vec<(&'static str, String)> {
    let f = opened(app).map(|(_, f)| f).expect("the door kept the open menu");
    let unwritten = |name: &str| marked.iter().find(|(n, _)| *n == name).map(|(_, v)| v.clone()).unwrap_or_default();
    vec![
        ("ctx-roll", f.roll.is_some().to_string()),
        ("ctx-idx", f.idx.to_string()),
        ("ctx-target", f.target.to_string()),
        ("ctx-rotate-blocked", f.rotate_blocked.to_string()),
        ("ctx-rating", f.rating.to_string()),
        ("ctx-flag", f.flag.to_string()),
        ("ctx-reject", f.reject.to_string()),
        ("ctx-has-finished", f.has_finished.to_string()),
        ("ctx-has-raw", f.has_raw.to_string()),
        ("ctx-copy-fmt-label", f.copy_fmt_label.to_string()),
        ("ctx-rank-mode", f.rank_mode.to_string()),
        ("ctx-clear-sel-label", f.clear_sel_label.to_string()),
        ("ctx-bulk-flag-label", f.bulk_flag_label.to_string()),
        ("ctx-bulk-reject-label", f.bulk_reject_label.to_string()),
        ("ctx-bulk-unmark-label", f.bulk_unmark_label.to_string()),
        ("ctx-bulk-copy-fin-label", f.bulk_copy_fin_label.to_string()),
        ("ctx-bulk-copy-raw-label", f.bulk_copy_raw_label.to_string()),
        ("ctx-bulk-copy-both-label", f.bulk_copy_both_label.to_string()),
        ("ctx-bulk-copy-fin-on", f.bulk_copy_fin_on.to_string()),
        ("ctx-bulk-copy-raw-on", f.bulk_copy_raw_on.to_string()),
        ("ctx-bulk-copy-both-on", f.bulk_copy_both_on.to_string()),
        ("ctx-bulk-delete-label", f.bulk_delete_label.to_string()),
        ("delete-asks", f.delete_asks.to_string()),
        ("ctx-bulk-rot-cw-label", f.bulk_rot_cw_label.to_string()),
        ("ctx-bulk-rot-ccw-label", f.bulk_rot_ccw_label.to_string()),
        ("ctx-reveal-label", f.reveal_label.to_string()),
        ("ctx-has-manifest", f.has_manifest.map_or_else(|| unwritten("ctx-has-manifest"), |b| b.to_string())),
        ("ctx-sel-new-label", f.sel_new_label.to_string()),
        ("ctx-tile-selected", f.tile_selected.to_string()),
        ("ctx-header", f.header.to_string()),
        ("ctx-plural", f.plural.to_string()),
        ("ctx-rate-label", f.rate_label.to_string()),
        ("ctx-roll-armed", f.roll.as_ref().map_or_else(|| unwritten("ctx-roll-armed"), |r| r.armed.to_string())),
        ("ctx-roll-count", f.roll.as_ref().map_or_else(|| unwritten("ctx-roll-count"), |r| r.count.to_string())),
        ("ctx-roll-uniform", f.roll.as_ref().map_or_else(|| unwritten("ctx-roll-uniform"), |r| r.uniform.to_string())),
        ("ctx-roll-choose", f.roll.as_ref().map_or_else(|| unwritten("ctx-roll-choose"), |r| r.choose.to_string())),
    ]
}

/// Every fact property set to a value no populate writes (`on`: the booleans' polarity), so a fact a populate does
/// not write shows as the mark.
pub(crate) fn mark_every_fact(app: &BaseWindow<'_>, on: bool) {
    let m: SharedString = "∅".into();
    app.set_ctx_roll(on);
    app.set_ctx_idx(-77);
    app.set_ctx_target(-77);
    app.set_ctx_rotate_blocked(on);
    app.set_ctx_rating(-77);
    app.set_ctx_flag(on);
    app.set_ctx_reject(on);
    app.set_ctx_has_finished(on);
    app.set_ctx_has_raw(on);
    app.set_ctx_copy_fmt_label(m.clone());
    app.set_ctx_rank_mode(-77);
    app.set_ctx_clear_sel_label(m.clone());
    app.set_ctx_bulk_flag_label(m.clone());
    app.set_ctx_bulk_reject_label(m.clone());
    app.set_ctx_bulk_unmark_label(m.clone());
    app.set_ctx_bulk_copy_fin_label(m.clone());
    app.set_ctx_bulk_copy_raw_label(m.clone());
    app.set_ctx_bulk_copy_both_label(m.clone());
    app.set_ctx_bulk_copy_fin_on(on);
    app.set_ctx_bulk_copy_raw_on(on);
    app.set_ctx_bulk_copy_both_on(on);
    app.set_ctx_bulk_delete_label(m.clone());
    app.set_delete_asks(on);
    app.set_ctx_bulk_rot_cw_label(m.clone());
    app.set_ctx_bulk_rot_ccw_label(m.clone());
    app.set_ctx_reveal_label(m.clone());
    app.set_ctx_has_manifest(on);
    app.set_ctx_sel_new_label(m.clone());
    app.set_ctx_tile_selected(on);
    app.set_ctx_header(m.clone());
    app.set_ctx_plural(on);
    app.set_ctx_rate_label(m.clone());
    app.set_ctx_roll_armed(on);
    app.set_ctx_roll_count(-77);
    app.set_ctx_roll_uniform(-77);
    app.set_ctx_roll_choose(on);
}

/// THE DOOR, FACT FOR FACT: from the same marked window (`marked`), BASE's populate (`base`) and today's (`head`) leave
/// the same value in every fact BASE wrote; each fact BASE left as it stood (`base_left`) is still the mark after BASE,
/// and after today's is the value the door states for it (`stated`) or, unstated, still the mark.
pub(crate) fn same_writes(label: &str, marked: &[(&'static str, String)], base: &[(&'static str, String)], head: &[(&'static str, String)],
    base_left: &[&str], stated: &[(&str, String)], faults: &mut Vec<String>) {
    for ((m, b), h) in marked.iter().zip(base).zip(head) {
        let name = m.0;
        if base_left.contains(&name) {
            if b.1 != m.1 {
                faults.push(format!("{label}: BASE wrote {name} ({}), listed as left", b.1));
            }
            match stated.iter().find(|(n, _)| *n == name) {
                Some((_, want)) if &h.1 != want => faults.push(format!("{label}: {name} is stated as {want}, the door wrote {}", h.1)),
                None if h.1 != m.1 => faults.push(format!("{label}: {name} was left at BASE and is written now ({})", h.1)),
                _ => {}
            }
        } else if b.1 != h.1 {
            faults.push(format!("{label}: {name}: BASE wrote {}, the door {}", b.1, h.1));
        }
    }
}

/// THE OPEN FOLDER'S POPULATE AT BASE (`572a6593`, `clipboard.rs` `on_ctx_populate`), its statements as they were (the
/// comments left out; the serial and the stamp, which are not the window's, left out), the cells read from the
/// fixture. The reference the door's rows compare with; it changes only if BASE does.
fn base_populate(a: &BaseWindow<'_>, idx: i32, c: &OpenFolder<'_>) {
    use std::path::Path;
    use std::sync::atomic::Ordering;
    let (cur_ctx, shots_ctx, rev_ctx, sel_ctx_set, folders_ctx, cur_dir_ctx, anim_ctx, gen_ctx) =
        (c.current, c.shots, c.review, c.select_set, c.folders, c.cur_dir, c.gif_animated, c.generation);
    let copy_prefs_snapshot = |a: &ui::MainWindow| -> Vec<(u8, bool)> {
        let m = a.get_copy_pref_model();
        (0..m.row_count()).filter_map(|i| m.row_data(i)).map(|r| (r.mode as u8, r.enabled)).collect()
    };
    use crate::support;
    use crate::{MARK_FLAG, MARK_REJECT};
    use falcon_decode::Shot;
    a.set_ctx_roll(false);
    let t = if idx < 0 { *cur_ctx.borrow() } else { idx as usize };
    a.set_ctx_idx(t as i32);
    a.set_ctx_rotate_blocked(anim_ctx.borrow().is(gen_ctx.load(Ordering::Relaxed), t));
    a.set_ctx_rating(rev_ctx.ratings().get(t).copied().unwrap_or(0));
    let mk_now = rev_ctx.marks().get(t).copied().unwrap_or(0);
    a.set_ctx_flag(mk_now & MARK_FLAG != 0);
    a.set_ctx_reject(mk_now & MARK_REJECT != 0);
    let snap = shots_ctx.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let f = support::ctx_populate_fields(snap.get(t), &copy_prefs_snapshot(a));
    a.set_ctx_has_finished(f.has_finished);
    a.set_ctx_has_raw(f.has_raw);
    a.set_ctx_copy_fmt_label(f.copy_fmt_label.as_str().into());
    a.set_ctx_rank_mode(f.rank_mode);
    let n_sel = sel_ctx_set.borrow().len();
    a.set_ctx_clear_sel_label(support::clear_selection_label(n_sel).into());
    let sel_idxs = support::bulk_targets(&sel_ctx_set.borrow());
    let (flag_sets, rej_sets) = {
        let mv = rev_ctx.marks();
        (
            support::bulk_mark_sets(&sel_idxs, &mv, MARK_FLAG),
            support::bulk_mark_sets(&sel_idxs, &mv, MARK_REJECT),
        )
    };
    a.set_ctx_bulk_flag_label(support::bulk_btn_label("Flag", "Unflag", n_sel, flag_sets).into());
    a.set_ctx_bulk_reject_label(support::bulk_btn_label("Reject", "Un-reject", n_sel, rej_sets).into());
    a.set_ctx_bulk_unmark_label(support::bulk_unmark_label(n_sel).into());
    let picked: Vec<&Shot> = sel_idxs.iter().filter_map(|&i| snap.get(i)).collect();
    let rows = support::bulk_copy_rows(&picked);
    a.set_ctx_bulk_copy_fin_label(rows.fin_label.as_str().into());
    a.set_ctx_bulk_copy_raw_label(rows.raw_label.as_str().into());
    a.set_ctx_bulk_copy_both_label(rows.both_label.as_str().into());
    a.set_ctx_bulk_copy_fin_on(rows.fin_on);
    a.set_ctx_bulk_copy_raw_on(rows.raw_on);
    a.set_ctx_bulk_copy_both_on(rows.both_on);
    let agg_rank_mode = support::ranked_copy_mode(
        &copy_prefs_snapshot(a),
        picked.iter().any(|s| s.jpg.is_some()),
        picked.iter().any(|s| s.has_raw && s.raw.is_some()),
    )
    .map(|m| m as i32)
    .unwrap_or(-1);
    let on_screen_ctx = *cur_ctx.borrow();
    let bulk_cloud = sel_idxs.iter().filter_map(|&i| snap.get(i)).any(|s| s.cloud_placeholder);
    a.set_ctx_bulk_delete_label(support::bulk_delete_label(n_sel, support::delete_label_asks(folders_ctx.row().drive_asks.get(), bulk_cloud) || !sel_idxs.contains(&on_screen_ctx)).into());
    a.set_delete_asks(support::delete_label_asks(folders_ctx.row().drive_asks.get(), snap.get(t).is_some_and(|s| s.cloud_placeholder)));
    a.set_ctx_bulk_rot_cw_label(support::bulk_rotate_label(n_sel, true).into());
    a.set_ctx_bulk_rot_ccw_label(support::bulk_rotate_label(n_sel, false).into());
    a.set_ctx_reveal_label(support::reveal_label(n_sel).into());
    let has_manifest = folders_ctx.row().export_manifest.borrow().is_some();
    a.set_ctx_has_manifest(has_manifest);
    let state = if has_manifest {
        support::ManifestState::Ok
    } else {
        let d = cur_dir_ctx.borrow().clone();
        if !d.is_empty() && Path::new(&d).join(support::EXPORT_MANIFEST_FILE).exists() {
            support::ManifestState::Unreadable
        } else {
            support::ManifestState::Absent
        }
    };
    a.set_ctx_sel_new_label(support::select_new_edited_label(state).into());
    let tile_selected = sel_ctx_set.borrow().contains(t);
    a.set_ctx_tile_selected(tile_selected);
    let bulk_scoped = n_sel > 0 && !a.get_compare() && !a.get_immersive() && tile_selected;
    let tname = snap.get(t).map(|s| s.name.as_str()).unwrap_or("");
    a.set_ctx_header(support::ctx_menu_header(n_sel, bulk_scoped, tname).into());
    let plural = bulk_scoped && n_sel > 1;
    a.set_ctx_plural(plural);
    a.set_ctx_rate_label(support::ctx_rate_label(plural, n_sel).into());
    if plural {
        a.set_ctx_rank_mode(agg_rank_mode);
    }
}

/// THE DOOR'S ROWS, the open folder: for each state, BASE's populate and today's (`clipboard::populate`, through the
/// door) run on the same fixture and window, from every fact marked twice (both polarities); today's writes BASE's value
/// to each of the 31 facts BASE wrote, and states `ctx-target` (BASE's populate left it to the sites: the photo menu's
/// four sites write the populate's own index first, the Review tile's site wrote nothing) and leaves the Library's
/// four selection facts as BASE did (BASE's fifth, whether the chosen photos lie in one folder, served only the counted
/// Reveal's dimming, which the owner ended on 7 December 2026, and is no fact of the door's any more). `photo-menu-rev` steps once per open; the door keeps the source and the facts.
///
/// FALSIFIER (run red first, `cl16a-red2`): in `clipboard::populate`, `bulk_unmark_label:
/// support::bulk_unmark_label(n_sel + 1)` ("ctx-bulk-unmark-label: BASE wrote ...").
#[test]
fn the_open_folders_populate_writes_through_the_door_what_it_wrote_at_base() {
    let app = boot(W, H);
    super::wire(&app);
    keys_as_the_app(&app);
    let folder = Folder::new();
    let mut faults = Vec::new();
    let roll_four = ["ctx-roll-armed", "ctx-roll-count", "ctx-roll-uniform", "ctx-roll-choose"];
    type DoorCase = (&'static str, i32, &'static [usize], fn(&ui::MainWindow, &Folder));
    let cases: [DoorCase; 9] = [
        ("the stage, one JPG", -1, &[], |_, _| {}),
        ("a RAW only, flagged", 1, &[], |_, _| {}),
        ("a RAW + JPG, rejected, keys RAW first", 2, &[], |a, _| prefs(a, &[1, 0, 2])),
        ("an online-only photo, the drive asks", 3, &[], |_, f| f.folders.row().drive_asks.set(true)),
        ("an animated GIF", 4, &[], |_, _| {}),
        ("counted, the photo in it, keys both first", 5, &[1, 2, 5], |a, _| prefs(a, &[2, 1, 0])),
        ("a selection, the photo not in it", 6, &[2, 5], |_, _| {}),
        ("counted under Compare (not counted)", 5, &[2, 5], |a, _| a.set_compare(true)),
        ("an export record", 0, &[0], |_, f| *f.folders.row().export_manifest.borrow_mut() = Some(Default::default())),
    ];
    for (name, idx, picks, set) in cases {
        start(&app, &folder);
        folder.select(&app, picks);
        set(&app, &folder);
        for on in [false, true] {
            let base_window = BaseWindow::new(&app);
            mark_every_fact(&base_window, on);
            let marked = base_window.facts();
            base_populate(&base_window, idx, &folder.cells());
            let base = base_window.facts();
            let rev = app.get_photo_menu_rev();
            let t = crate::clipboard::populate(&app, idx, (app.get_ctx_x(), app.get_ctx_y()), Source::PhotoView, &folder.cells());
            let head = door_facts(&app, &marked);
            same_writes(&format!("{name} (marks {on})"), &marked, &base, &head, &[&["ctx-target"][..], &roll_four].concat(),
                &[("ctx-target", idx.to_string())], &mut faults);
            if app.get_photo_menu_rev() != rev.wrapping_add(1) {
                faults.push(format!("{name}: the door did not step photo-menu-rev once"));
            }
            match opened(&app) {
                Some((Source::PhotoView, f)) if f.idx == t as i32 && f.target == idx && f.roll.is_none() => {}
                other => faults.push(format!("{name}: the door kept {:?}", other.map(|(s, f)| (s, f.idx, f.target))) ),
            }
        }
    }
    assert!(faults.is_empty(), "{} difference(s):\n{}", faults.len(), faults.join("\n"));
}

/// THE SOURCE EACH SITE HANDS THE DOOR, the photo view's five (the Library's two: `photo_menu_library_tests.rs`): the
/// stage, a filmstrip thumb, a grid tile and a Compare half open the photo menu as `Source::PhotoView`; a Review tile
/// opens the Review tile's menu as `Source::ReviewTile`; each open steps `photo-menu-rev` once and refills the row model
/// with the rows the menu shows ([`model_faults`]: the source's rows, "Delete N photos…" left out while single; a counted
/// open from a filmstrip thumb and from a Review tile runs the counted arm).
///
/// FALSIFIER (run red first, `cl16a-red2`): the Review tile's site in `review-tile-event` calls `ctx-populate` as at BASE
/// ("a Review tile: the door recorded PhotoView").
#[test]
fn each_open_site_of_the_photo_view_hands_the_door_its_source() {
    let app = boot(W, H);
    super::wire(&app);
    keys_as_the_app(&app);
    let folder = Folder::new();
    wire_populate(&app, &folder);
    let mut faults = Vec::new();
    let mut counted = 0;
    for (name, site, want, picks) in [
        ("the stage", Site::Stage, Source::PhotoView, &[][..]),
        ("a filmstrip thumb", Site::Film(2), Source::PhotoView, &[]),
        ("a filmstrip thumb, counted", Site::Film(5), Source::PhotoView, &[2, 5, 7]),
        ("a grid tile", Site::Grid(3), Source::PhotoView, &[]),
        ("a Compare half", Site::CompareA(1), Source::PhotoView, &[]),
        ("a Review tile", Site::ReviewTile(5), Source::ReviewTile, &[]),
        ("a Review tile, counted", Site::ReviewTile(5), Source::ReviewTile, &[2, 5, 7]),
    ] {
        start(&app, &folder);
        folder.select(&app, picks);
        let rev = app.get_photo_menu_rev();
        open_at(&app, &folder, site);
        match opened(&app) {
            Some((source, _)) if source == want => {}
            other => faults.push(format!("{name}: the door recorded {:?}, not {want:?}", other.map(|o| o.0))),
        }
        if app.get_photo_menu_rev() != rev.wrapping_add(1) {
            faults.push(format!("{name}: photo-menu-rev stepped from {rev} to {}", app.get_photo_menu_rev()));
        }
        counted += usize::from(opened(&app).is_some_and(|(_, f)| f.plural));
        model_faults(&app, name, want, &mut faults);
    }
    assert_eq!(counted, 2, "the two counted opens are counted");
    assert!(faults.is_empty(), "{} difference(s):\n{}", faults.len(), faults.join("\n"));
}

/// The row model against the source's rows (the main session's answer to Q1): the door publishes the rows the open menu
/// SHOWS, `shown_rows`, which are the source's whole list (`rows`) in its order with only "Delete N photos…" left out
/// while the menu is single, and the whole list while it is counted.
pub(crate) fn model_faults(app: &ui::MainWindow, name: &str, want: Source, faults: &mut Vec<String>) {
    let Some((_, facts)) = opened(app) else {
        faults.push(format!("{name}: the door kept no menu"));
        return;
    };
    let model = if want.review_menu() { app.get_review_menu_rows() } else { app.get_photo_menu_rows() };
    let in_model: Vec<i32> = (0..model.row_count()).filter_map(|i| model.row_data(i)).map(|d| d.row).collect();
    let shown: Vec<i32> = super::shown_rows(want, &facts).map(|r| r as i32).collect();
    if in_model != shown {
        faults.push(format!("{name}: the row model holds {in_model:?}, the rows the menu shows are {shown:?}"));
    }
    let whole: Vec<i32> = rows(want).map(|r| r as i32).collect();
    let left_out_while_single: Vec<i32> = whole.iter().copied().filter(|r| facts.plural || *r != Row::DeleteSelected as i32).collect();
    if shown != left_out_while_single {
        faults.push(format!("{name} (counted {}): the rows shown {shown:?} are not the source's {whole:?} with only Delete N photos left out while single",
            facts.plural));
    }
}

// The rows' clicks and the menu's commands, recorded (the clean-up's step 1.6 (b)): a child here for this file's engine.
#[path = "photo_menu_act_tests.rs"]
pub(crate) mod act;
// The one photo menu drawn from the rows Rust publishes (the clean-up's step 1.6 (c)): a child here for this file's
// engine.
#[path = "photo_menu_component_tests.rs"]
pub(crate) mod component;
// "Copy path" over the open folder (30 November 2026): a child here for this file's fixture and open sites.
#[path = "photo_menu_copy_path_tests.rs"]
mod copy_path;
// The info panel, Photo Grid and Filmstrip rows in the photo view's own full screen (13 December 2026): a child here for
// this file's fixture and open sites.
#[path = "photo_menu_full_screen_tests.rs"]
mod full_screen;

//! The title bar's right part two ways (22 November 2026; Settings, DEVELOPER, "Title bar", for the owner to compare;
//! brief `BRIEF-TB-title-bar-two-ways.md`, answer `ANSWER-TB.md`), the row of folders and its presses, and the M3 view
//! icons' flag. Rig tests (Slint's testing backend, no window, no GPU), on the helpers of `library_titlebar_tests.rs`
//! (this file is its child module). What a person SEES (the glass, the colours, the icons' pixels) is proved by the look
//! lane's frames (`platform-tests/stage_look_tbways.rs`, `FALCON_LOOK_TBWAYS=1`): the rig draws nothing.

use std::cell::RefCell;
use std::rc::Rc;

use slint::{ComponentHandle, Model};

use super::{all, boot, click, flush, hover, set_band};
use crate::title_row::{self, Crumb};
use crate::ui;

type R = (f32, f32, f32, f32);

fn right_click(app: &ui::MainWindow, x: f32, y: f32) {
    use i_slint_core::input::MouseEvent;
    use i_slint_core::items::PointerEventButton;
    use i_slint_core::lengths::LogicalPoint;
    hover(app, x, y);
    let w = i_slint_core::window::WindowInner::from_pub(app.window());
    let position = LogicalPoint::new(x, y);
    let button = PointerEventButton::Right;
    w.process_mouse_input(MouseEvent::Pressed { position, button, click_count: 1, touch_finger_id: 0 });
    w.process_mouse_input(MouseEvent::Released { position, button, click_count: 1, touch_finger_id: 0 });
    flush();
}

/// A window on the new glass's bar (the soft edge beneath it), every member of the row mounted, the glass slots made.
fn glass_app(way: i32) -> ui::MainWindow {
    let app = boot(1440.0, 900.0);
    crate::glass_trial::init_tb_glass(&app);
    app.set_glass_on(true);
    app.set_stage_under_on(true);
    app.set_title_bar_way(way);
    hover(&app, 100.0, 300.0);
    app
}

/// The shapes of the bar's grouped glass surface as the window published them (`GlassRow.pieces`, the list
/// `glass_backdrop::ShapeRow::from_pieces` plans): the list is in slot order, and a slot takes part while it has an area
/// and is not faded out. (slot, rectangle).
fn planned(app: &ui::MainWindow) -> Vec<(u8, R)> {
    shapes(app).into_iter().map(|(i, p)| (i, (p.rect.x, p.rect.y, p.rect.w, p.rect.h))).collect()
}

/// The published shapes that take part, with their slot.
fn shapes(app: &ui::MainWindow) -> Vec<(u8, ui::GlassPiece)> {
    let list = app.global::<ui::GlassRow>().get_pieces();
    list.iter().enumerate().filter(|(_, p)| p.rect.w > 0.0 && p.rect.h > 0.0 && p.fade > 0.0).map(|(i, p)| (i as u8, p)).collect()
}

fn near(a: R, b: R) -> bool {
    (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01 && (a.2 - b.2).abs() < 0.01 && (a.3 - b.3).abs() < 0.01
}

/// THE PIECES OF EACH WAY, as shapes of the bar's one grouped glass surface. "Today": its list is empty (no surface is
/// planned). Way A ("Glass pills"), photo view: eight shapes, exactly the three view buttons, "where am I", the three
/// numbers and Back and Forward (one piece, slot 8), each at its own rectangle; the four that carry words or a number are measured on their text's rows (the
/// glass's 24 px across, the line box's height, centred on the text), the icon buttons (Back and Forward too) by the glass's usual square; no
/// piece has a resting tint. Way B ("Dark pills"): no glass piece at all, with the filmstrip, the grid and Settings lit
/// (the owner, 24 November 2026: "for the dark pills mode the small buttons are confirmed to be flat similar to the old
/// design before the new file path"); its "where am I" is a dark fill at the window's level. Legacy blur (the bar
/// solid): nothing, in either way.
///
/// FALSIFIERS: `property <int> way: root.tb-way;` (toolbar.slint, not gated on `root.glass`): the solid bar plans pieces;
/// drop `(hudclip.counts-mount ? 96 : 0)` from `tb-live`: way A loses picks and rejects; `shown: root.way != 0` on
/// `SectionChip`'s `tbglass` (hud.slint) with `tb-live`'s bits 1 and 2 set in way B too: way B plans the view buttons'
/// glass; drop `measure-height:` from `HudChip`'s `tbglass`: the counter has no text window.
#[test]
fn each_way_plans_exactly_its_own_glass_pieces() {
    // Today
    let app = glass_app(0);
    assert_eq!(app.global::<ui::TbGlass>().get_live(), 0, "Today: no piece is mounted");
    assert!(planned(&app).is_empty(), "Today: no glass is planned");
    assert_eq!(app.global::<ui::GlassRow>().get_pieces().row_count(), 0, "Today: the grouped surface's list is empty");
    // Way A, photo view
    let app = glass_app(1);
    let p = planned(&app);
    let slots: Vec<u8> = p.iter().map(|(i, _)| *i).collect();
    assert_eq!(slots, vec![0, 1, 2, 3, 4, 5, 6, 8], "way A: the three view buttons, the path's piece, the three numbers and Back and Forward");
    for r in all(&app, "SectionChip") {
        assert!(p.iter().any(|(_, q)| near(*q, r)), "way A: a glass piece at the view button {r:?}");
    }
    for r in all(&app, "HudChip") {
        assert!(p.iter().any(|(_, q)| near(*q, r)), "way A: a glass piece at the number {r:?}");
    }
    for (i, s) in shapes(&app) {
        // slots 3 to 6 carry words or a number; 0 to 2 and Back and Forward's piece (slot 8) are icon buttons
        if (3..=6).contains(&i) {
            assert_eq!(s.measure_width, falcon_gpu::glass::ADAPT_WINDOW, "way A, slot {i}: the glass's 24 px across");
            assert!(s.measure_height > 12.0 && s.measure_height < s.rect.h, "way A, slot {i}: the text's line box ({})", s.measure_height);
            assert!((s.measure_center_y - s.rect.h / 2.0).abs() < 1.0, "way A, slot {i}: centred on the text ({})", s.measure_center_y);
        } else {
            assert_eq!(s.measure_height, 0.0, "way A, slot {i}: an icon button keeps the usual measure");
        }
        assert_eq!(s.tint.alpha(), 0, "way A, slot {i}: no resting tint");
    }
    // Way B, the filmstrip, the grid and Settings lit, the row with its active folder
    let app = glass_app(2);
    app.set_film_visible(true);
    app.set_grid_open(true);
    app.set_settings_open(true);
    row(&app, &coast(), None);
    assert!(planned(&app).is_empty(), "way B: no glass piece, lit or not: {:?}", planned(&app));
    // Way B's "where am I": its dark fill is drawn by the window just under the bar, not by the piece. FALSIFIER:
    // `root.way == 2 ? Theme.dark-glass` back in the path piece's background and `shown: root.way == 1` on its `tbglass`
    // (toolbar.slint): no fill piece.
    let tb = app.global::<ui::TbGlass>();
    let fill = tb.get_pieces().row_data(3).expect("slot 3");
    assert!(tb.get_live() & 8 != 0 && !fill.glass && fill.w > 0.0, "way B: the path's dark fill is a window-level fill piece");
    assert_eq!(fill.fill, app.global::<ui::Theme>().get_dark_glass(), "way B: the fill is dark glass 55");
    assert_eq!(tb.get_live(), 8, "way B: the path's fill is the only piece mounted in the photo view");
    // Legacy blur: the bar is solid
    for way in [1, 2] {
        let app = glass_app(way);
        app.set_stage_under_on(false);
        app.set_settings_open(true);
        hover(&app, 100.0, 300.0);
        assert!(planned(&app).is_empty(), "way {way} on a solid bar: no piece");
    }
}

/// The Library, both ways: way A's switch track is a glass piece (slot 7, the switch's own) and the Library's picks keep
/// their piece, lit; way B has no glass piece, and the track's dark glass 55 is a fill piece at the window's level (slot 7)
/// at the switch's rectangle.
///
/// FALSIFIERS: drop `(hudclip.switch-mount ? 128 : 0)` from way A's `tb-live` (toolbar.slint): way A's switch has no
/// glass; the same from way B's: the track has no fill.
#[test]
fn the_library_s_switch_takes_its_way() {
    let app = glass_app(1);
    app.set_library_view(true);
    hover(&app, 100.0, 300.0);
    let sw = all(&app, "ViewSwitch")[0];
    let p = planned(&app);
    assert!(p.iter().any(|(i, r)| *i == 7 && near(*r, sw)), "way A: the switch's track is a glass piece ({p:?})");
    let tb = app.global::<ui::TbGlass>();
    let picks = tb.get_pieces().row_data(5).expect("slot 5");
    // Stage 5, the interface part 2: the count chips are lit in the Library (they open the Review panel over it).
    assert!((picks.fade - 1.0).abs() < 1e-4, "way A, the Library: picks are lit, as in the photo view ({})", picks.fade);
    let app = glass_app(2);
    app.set_library_view(true);
    hover(&app, 100.0, 300.0);
    let sw = all(&app, "ViewSwitch")[0];
    assert!(planned(&app).is_empty(), "way B, the Library: no glass piece ({:?})", planned(&app));
    let tb = app.global::<ui::TbGlass>();
    let track = tb.get_pieces().row_data(7).expect("slot 7");
    assert!(tb.get_live() & 128 != 0 && !track.glass, "way B: the switch's track is a fill piece");
    assert!(near((track.x, track.y, track.w, track.h), sw), "way B: the fill is the switch's track ({track:?} against {sw:?})");
    assert_eq!(track.fill, app.global::<ui::Theme>().get_dark_glass(), "way B: the track is dark glass 55");
}

fn coast() -> Vec<Crumb> {
    let c = |t: &str, p: &str, f: bool| Crumb { text: t.into(), path: p.into(), file: f };
    vec![
        c("D:", "D:\\", false),
        c("Pictures", "D:\\Pictures", false),
        c("Coast walk", "D:\\Pictures\\Coast walk", false),
        c("IMG_1017.JPG", "D:\\Pictures\\Coast walk\\IMG_1017.JPG", true),
    ]
}

/// [`coast`] in the platform's own form, for the rows whose folders reach code that takes a path apart: the Library's
/// `title_row::tick` keeps a folder only under the Library's (`Path::starts_with`) and names it by `title_row::crumbs`
/// (its components); "Show in library view" asks `Path::is_absolute`. On Windows [`coast`] itself; on the Mac, where a
/// backslash is part of a name and "D:\" is no root, the same names from the folder "/D" (its first name "D": `crumbs`
/// gives a Unix root no name of its own).
fn coast_here() -> Vec<Crumb> {
    if cfg!(windows) {
        return coast();
    }
    let c = |t: &str, p: &str, f: bool| Crumb { text: t.into(), path: p.into(), file: f };
    vec![
        c("D", "/D", false),
        c("Pictures", "/D/Pictures", false),
        c("Coast walk", "/D/Pictures/Coast walk", false),
        c("IMG_1017.JPG", "/D/Pictures/Coast walk/IMG_1017.JPG", true),
    ]
}

/// The drive's name and its path, the folder "Pictures" and the folder "Coast walk", as [`coast_here`] has them.
const DRIVE: (&str, &str) = if cfg!(windows) { ("D:", "D:\\") } else { ("D", "/D") };
const PICTURES: &str = if cfg!(windows) { "D:\\Pictures" } else { "/D/Pictures" };
const COAST_WALK: &str = if cfg!(windows) { "D:\\Pictures\\Coast walk" } else { "/D/Pictures/Coast walk" };

/// What one frame shows of the row of folders: each item as shown (its kind, words, whether it is the active one, its
/// room), the items' rectangles, the piece "where am I" and its neighbours.
#[derive(Debug, PartialEq)]
struct Shown {
    row: Vec<(i32, String, bool, f32)>,
    items: Vec<R>,
    piece: R,
    others: Vec<R>,
}

fn shown(app: &ui::MainWindow) -> Shown {
    Shown {
        row: app.get_tb_row().iter().map(|i| (i.kind, i.text.to_string(), i.active, i.room)).collect(),
        items: items(app),
        piece: piece3(app),
        others: others(app),
    }
}

/// Publishes the row in the APP'S order and checks that the first frame already draws the settled row. The app's tick
/// publishes the photo's names (`title_row::set_crumbs`, from `navigation::step_bookkeeping`) and decides the row later
/// in the same tick (`title_row::tick`, from `library_bridge::frame_title`), with nothing between them; then the frame
/// draws (here the pointer move: it instantiates the tree and runs the handlers, as a frame's start does). The row two
/// ticks and frames later must be what the first frame showed (the owner, 24 November 2026: "it seems like there's a
/// frame of the file path at full length then one at the shortened length"), so every row test built on this guards it.
fn row(app: &ui::MainWindow, list: &[Crumb], library: Option<&std::path::Path>) {
    // what the row showed before is drawn first
    hover(app, 100.0, 300.0);
    title_row::set_crumbs(app, list);
    title_row::tick(app, library, None);
    hover(app, 100.0, 300.0);
    let first = shown(app);
    for _ in 0..2 {
        title_row::tick(app, library, None);
        hover(app, 100.0, 300.0);
    }
    let settled = shown(app);
    assert_eq!(first, settled, "the first frame after the names are published draws the settled row");
}

/// The row's items as shown (the hidden measuring row has no height).
fn items(app: &ui::MainWindow) -> Vec<R> {
    let mut v: Vec<R> = all(app, "TbRowItem").into_iter().filter(|r| r.3 > 0.0).collect();
    v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    v
}

type Log = Rc<RefCell<Vec<(i32, String)>>>;

fn listen(app: &ui::MainWindow) -> Log {
    let log: Log = Rc::default();
    let l = log.clone();
    app.on_title_crumb(move |k, p| l.borrow_mut().push((k, p.to_string())));
    let l = log.clone();
    app.on_title_ancestor(move |p| l.borrow_mut().push((4, p.to_string())));
    let l = log.clone();
    app.on_copy_path(move || l.borrow_mut().push((9, String::new())));
    log
}

/// THE ROW AND ITS PRESSES (the owner, 22 November 2026: "2, but right click on it can copy the path until the clicked
/// folder level"), both ways, the photo view: the row is the drive, the folders and the file's name, the photo's folder
/// the active one. A left click on a higher folder opens its photos at the current one; on the
/// active folder it does nothing; on the file's name it copies the full path (today's `copy-path`). A right click on a
/// folder's name copies that folder's path (`title-crumb` 1); on the file's name the full path. Under a dialog nothing
/// opens. The tooltip on a higher folder is its path and "Show all in photo view"; on the active folder its path alone.
///
/// FALSIFIERS: drop the `tb-hot-kind == 1` arm of `pathta.clicked` (toolbar.slint): the active folder copies the path;
/// `root.crumb(0, …)` for the right click: a right click opens; drop `!root.modal-blocking` from the window's `crumb`
/// handler (main_window.slint): a click under a dialog opens; `list.iter().position(|c| c.file).and_then(|f| f.checked_sub(1))`
/// → `Some(0)` (title_row.rs): the drive is the active one.
#[test]
fn a_folder_s_name_opens_it_and_a_right_click_copies_its_path() {
    for way in [1, 2] {
        let app = glass_app(way);
        let log = listen(&app);
        row(&app, &coast(), None);
        let r = app.get_tb_row();
        assert_eq!(r.row_count(), 4, "way {way}: the drive, two folders and the file's name");
        let active: Vec<usize> = (0..4).filter(|&i| r.row_data(i).unwrap().active).collect();
        assert_eq!(active, vec![2], "way {way}: the photo's folder is the active one");
        let it = items(&app);
        assert_eq!(it.len(), 4, "way {way}: four items shown");
        let y = it[1].1 + it[1].3 / 2.0;
        // 3 px into each name (an item begins with its name; a folder's "›" stands after it)
        let pictures = (it[1].0 + 3.0, y);
        let active_pt = (it[2].0 + 3.0, y);
        let file = (it[3].0 + 3.0, y);
        hover(&app, pictures.0, pictures.1);
        assert_eq!(app.global::<ui::Tip>().get_text().as_str(), "D:\\Pictures\nShow all in photo view", "way {way}: the folder's tooltip");
        hover(&app, active_pt.0, active_pt.1);
        assert_eq!(app.global::<ui::Tip>().get_text().as_str(), "D:\\Pictures\\Coast walk", "way {way}: the active folder's tooltip");
        click(&app, pictures.0, pictures.1);
        click(&app, active_pt.0, active_pt.1);
        click(&app, file.0, file.1);
        right_click(&app, pictures.0, pictures.1);
        right_click(&app, file.0, file.1);
        assert_eq!(
            *log.borrow(),
            vec![(4, "D:\\Pictures".to_string()), (9, String::new()), (1, "D:\\Pictures".to_string()), (9, String::new())],
            "way {way}: open, nothing, copy the path; copy the folder's path, copy the path"
        );
        log.borrow_mut().clear();
        app.set_about_open(true); // a dialog: `modal-blocking`
        hover(&app, 100.0, 300.0);
        click(&app, pictures.0, pictures.1);
        right_click(&app, pictures.0, pictures.1);
        assert!(log.borrow().iter().all(|(k, _)| *k == 9), "way {way}: under a dialog no folder opens or is copied ({:?})", log.borrow());
    }
}

/// The Library, both ways (P5): the row ends at the outlined photo's folder (no file's name), the folder the Library is
/// open on is the active one, and a click on a name above it opens that one.
///
/// FALSIFIERS: drop the `list.pop()` in `title_row::tick`: the file's name shows in the Library; compare the Library's
/// folder with `c.text` instead of `c.path`: no active folder.
#[test]
fn the_library_s_row_ends_at_the_folder_and_its_open_folder_is_active() {
    for way in [1, 2] {
        let app = glass_app(way);
        app.set_library_view(true);
        let log = listen(&app);
        row(&app, &coast_here(), Some(std::path::Path::new(PICTURES)));
        let r = app.get_tb_row();
        let texts: Vec<String> = r.iter().map(|i| i.text.to_string()).collect();
        assert_eq!(texts, vec![DRIVE.0, "Pictures", "Coast walk"], "way {way}: no file's name in the Library");
        assert!(r.row_data(1).unwrap().active, "way {way}: the Library's folder is the active one");
        let it = items(&app);
        let y = it[0].1 + it[0].3 / 2.0;
        click(&app, it[0].0 + 3.0, y);
        assert_eq!(*log.borrow(), vec![(0, DRIVE.1.to_string())], "way {way}: the drive's name opens the drive");
    }
}

/// A NARROW BAR (P3): the names older than the active folder leave first and a "…" stands first; the active folder and
/// the file's name stay.
///
/// FALSIFIER: in `title_row::items`, `(a + 1..last).chain(0..a)`: the folder after the active one leaves first.
#[test]
fn a_narrow_bar_drops_the_oldest_names_first() {
    let app = glass_app(1);
    let mut list = coast();
    list.insert(1, Crumb { text: "Shoots and other things".into(), path: "D:\\Shoots".into(), file: false });
    set_band(&app, 560.0);
    row(&app, &list, None);
    let r = app.get_tb_row();
    let kinds: Vec<(i32, String, bool)> = r.iter().map(|i| (i.kind, i.text.to_string(), i.active)).collect();
    assert_eq!(kinds.first().map(|k| k.0), Some(1), "a \"…\" stands first: {kinds:?}");
    assert!(kinds.iter().any(|k| k.2), "the active folder stays: {kinds:?}");
    assert_eq!(kinds.last().map(|k| k.1.as_str()), Some("IMG_1017.JPG"), "the file's name stays: {kinds:?}");
    assert!(!kinds.iter().any(|k| k.1 == "D:"), "the drive left first: {kinds:?}");
}

/// THE SWITCH: a fresh install and an older settings file read "Glass pills" (the owner, 27 November 2026: "glass pills
/// should now be the default"), and so does a window no settings were applied to; the three values load and save (a saved
/// "Today" stays "Today"); a value out of range reads "Glass pills"; in the open Settings sheet (the new glass and the
/// Developer fold "Customize new glass UI" open, where the card stands) the card's `Seg` says the three steps, each once,
/// left to right: "Today", "Glass pills", "Dark pills".
///
/// FALSIFIERS: `title_bar_way: 0` in `impl Default for Settings`; `title-bar-way: 0` on the window (main_window.slint);
/// `else { 0 }` or no range check in `apply_library_settings`;
/// `opts: ["Today", "Dark pills", "Glass pills"];` on `titlebarwayseg` (main_window.slint): the steps out of order.
#[test]
fn the_title_bar_row_has_three_steps_and_is_remembered() {
    let old: crate::support::Settings = serde_json::from_str("{}").unwrap();
    assert_eq!(old.title_bar_way, 1, "an older file: Glass pills");
    assert_eq!(crate::support::Settings::default().title_bar_way, 1, "a fresh install: Glass pills");
    assert_eq!(boot(1200.0, 800.0).get_title_bar_way(), 1, "the window's own start: Glass pills");
    for v in 0..3 {
        let saved = serde_json::to_string(&crate::support::Settings { title_bar_way: v, ..old.clone() }).unwrap();
        let back: crate::support::Settings = serde_json::from_str(&saved).unwrap();
        assert_eq!(back.title_bar_way, v);
        let app = boot(1200.0, 800.0);
        crate::apply_library_settings(&app, &back);
        assert_eq!(app.get_title_bar_way(), v, "value {v} loads");
    }
    let app = boot(1200.0, 800.0);
    crate::apply_library_settings(&app, &crate::support::Settings { title_bar_way: 7, ..old.clone() });
    assert_eq!(app.get_title_bar_way(), 1, "out of range: Glass pills");
    // The Settings card, in the open sheet (the new glass, its developer fold open, the window tall so the whole body is
    // laid out): each word once inside its `Seg`, and their order across.
    let app = boot(1200.0, 9000.0);
    app.set_welcome_open(false);
    app.set_glass_on(true);
    app.set_settings_open(true);
    app.set_dev_glass_open(true);
    flush();
    hover(&app, 800.0, 400.0);
    let seg = super::by_id(&app, "MainWindow::titlebarwayseg");
    let inside = |r: super::R| r.2 > 0.0 && r.0 >= seg.0 - 0.5 && r.0 + r.2 <= seg.0 + seg.2 + 0.5 && r.1 >= seg.1 - 0.5 && r.1 + r.3 <= seg.1 + seg.3 + 0.5;
    let xs: Vec<f32> = ["Today", "Glass pills", "Dark pills"]
        .into_iter()
        .map(|word| {
            let at: Vec<super::R> = i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, word).map(|e| super::rect(&e)).filter(|r| inside(*r)).collect();
            assert_eq!(at.len(), 1, "the card's `Seg` ({seg:?}) says `{word}` once: {at:?}");
            at[0].0
        })
        .collect();
    assert!(xs.windows(2).all(|p| p[0] < p[1]), "the three steps in that order, left to right: {xs:?}");
}

/// PART D'S FLAG: the view icons take M3's drawings exactly while the Look is the new glass (`Theme.view-m3` follows
/// the look, `Theme.new-glass`, which the window names `glass-on`; both ways round).
///
/// FALSIFIER: `out property <bool> view-m3: false;` (theme.slint).
#[test]
fn the_view_icons_follow_the_look() {
    let app = boot(1200.0, 800.0);
    assert!(!app.global::<ui::Theme>().get_view_m3(), "legacy blur: today's icons");
    app.set_glass_on(true);
    flush();
    assert!(app.global::<ui::Theme>().get_view_m3(), "the new glass: M3");
    app.set_glass_on(false);
    flush();
    assert!(!app.global::<ui::Theme>().get_view_m3(), "back to legacy blur: today's icons");
}

/// The piece "where am I" as the window pushed it (slot 3 of the bar's pieces: way A's glass, way B's dark fill).
fn piece3(app: &ui::MainWindow) -> R {
    let p = app.global::<ui::TbGlass>().get_pieces().row_data(3).expect("slot 3");
    (p.x, p.y, p.w, p.h)
}

/// Every piece of the bar's centre group beside "where am I" (the view buttons and the numbers), left to right.
fn others(app: &ui::MainWindow) -> Vec<R> {
    let mut v: Vec<R> = all(app, "SectionChip").into_iter().chain(all(app, "HudChip")).collect();
    v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    v
}

fn photo(name: &str) -> Vec<Crumb> {
    let mut list = coast();
    list[3] = Crumb { text: name.into(), path: format!("D:\\Pictures\\Coast walk\\{name}"), file: true };
    list
}

/// THE PIECE HOLDS ITS ROW WITH NO FREE ROOM BEYOND ITS TIER (the owner, 22 November 2026: "there's a lot of redundant
/// spacing on the left and right end of the new file path bar, remove it", and "why not just make the component length
/// into several fixed tiers so that only the text inside moves most of the time"), both ways: the piece is the row of
/// names plus the counter's 10 px at each end and its 4 px to spare, rounded up to the next whole 16 px (the owner's pick of
/// 22 November 2026; 24 px before it); the names stand
/// centred in it; its neighbours stand right beside it at the row's 6 px, and the group is centred on the band.
///
/// FALSIFIERS (toolbar.slint): `hudclip.row-on ? self.path-tier : …` for the piece's width: today's 72 px steps over
/// the whole path; `row-step: 72px`: up to 36 px of free room at each end; `alignment: start` on `tbrowlay`: the names
/// stand at the left end.
#[test]
fn the_piece_is_its_row_s_tier_and_its_neighbours_stand_beside_it() {
    for way in [1, 2] {
        let app = glass_app(way);
        row(&app, &coast(), None);
        let p = piece3(&app);
        let it = items(&app);
        assert_eq!(it.len(), 4, "way {way}: four items");
        let (l, r) = (it[0].0, it[3].0 + it[3].2);
        let need = r - l + 2.0 * 10.0 + 4.0;
        assert!((p.2 / 16.0 - (p.2 / 16.0).round()).abs() < 1e-3, "way {way}: the piece {p:?} is a whole number of 16 px steps");
        assert!(p.2 >= need - 0.01 && p.2 < need + 16.0, "way {way}: the piece {p:?} is the next tier over its need {need}");
        assert!(((l + r) / 2.0 - (p.0 + p.2 / 2.0)).abs() <= 0.51, "way {way}: the names are centred in the piece");
        let o = others(&app);
        assert_eq!(o.len(), 6, "way {way}: three view buttons and three numbers");
        assert!((o[2].0 + o[2].2 + 6.0 - p.0).abs() < 0.01, "way {way}: the Library button ends 6 px before the piece ({:?}, {p:?})", o[2]);
        assert!((p.0 + p.2 + 6.0 - o[3].0).abs() < 0.01, "way {way}: the counter starts 6 px after the piece ({p:?}, {:?})", o[3]);
        // The group starts at Back and Forward (first in it, 2 December 2026) and ends at the last number.
        let pair = super::by_id(&app, "MainToolbar::navpair");
        assert!(pair.0 + pair.2 < o[0].0, "way {way}: Back and Forward stand before the view buttons ({pair:?}, {:?})", o[0]);
        let band = 286.0 + (1440.0 - 466.0) / 2.0;
        let mid = (pair.0 + o[5].0 + o[5].2) / 2.0;
        assert!((mid - band).abs() <= 1.01, "way {way}: the group is centred on the band ({mid} against {band})");
    }
}

/// NOTHING MOVES WHILE A FOLDER OF SAME-PATTERN NAMES IS BROWSED, AND A TIER NEVER FLAPS, both ways. The file's name
/// takes the room of its pattern: Rust publishes the name with every digit as "8" and as "0" (`title_row::template`),
/// measures the three (`title_row::measure`) and the widest is the name's room (the item's `room`), so "IMG_1017.JPG" and
/// "IMG_1111.JPG" have one room and every piece of the bar stands where it stood. (The rig's font gives every character
/// one width, so the room's equality across digits is drawn with the real font by the look lane; here: the pattern is
/// published, the room is the measured widest, and the pieces are still.) A longer name steps the piece by whole tiers
/// and its neighbours by half of that; a name that changes back gives the same tier again, and over several frames on
/// one name the piece's width never changes (the tier is a function of the names alone).
///
/// FALSIFIERS: `ta: "".into()` and `tb: "".into()` for the file in `title_row::publish`: no pattern is
/// published; drop the `room[k] = widths[i]` loop in `title_row::tick`: the file's item has no room; bind the piece's
/// tier to its own width (`row-need: … + parent.width * 0`) and Slint reports a binding loop (the flap's cause).
#[test]
fn browsing_one_pattern_moves_nothing_and_a_tier_never_flaps() {
    for way in [1, 2] {
        let app = glass_app(way);
        row(&app, &photo("IMG_1017.JPG"), None);
        let c = app.get_tb_crumbs().row_data(3).unwrap();
        assert_eq!((c.ta.as_str(), c.tb.as_str()), ("IMG_8888.JPG", "IMG_0000.JPG"), "way {way}: the file's two patterns");
        assert_eq!(app.get_tb_crumbs().row_data(2).unwrap().ta.as_str(), "", "way {way}: a folder has no pattern");
        let w = ["IMG_1017.JPG", "IMG_8888.JPG", "IMG_0000.JPG"].map(|s| title_row::measure(&app, s)).into_iter().fold(0.0, f32::max);
        let file = app.get_tb_row().row_data(3).unwrap();
        assert!(file.file && file.room == w && w > 0.0, "way {way}: the file's room is the measured widest ({} against {w})", file.room);
        let before = (others(&app), piece3(&app), items(&app));
        row(&app, &photo("IMG_1111.JPG"), None);
        assert_eq!(app.get_tb_row().row_data(3).unwrap().text.as_str(), "IMG_1111.JPG", "way {way}: the next photo's name");
        assert_eq!((others(&app), piece3(&app), items(&app)), before, "way {way}: a step to the next photo moves nothing");
        // A longer name: whole tiers, the neighbours by half the difference (within the row's even grid).
        row(&app, &photo("IMG_1017-Pano-edit-2.JPG"), None);
        let (o, p) = (others(&app), piece3(&app));
        let grew = p.2 - before.1.2;
        assert!(grew >= 16.0 && (grew / 16.0 - (grew / 16.0).round()).abs() < 1e-3, "way {way}: the piece grew by whole tiers of 16 px ({grew})");
        assert!((before.0[0].0 - o[0].0 - grew / 2.0).abs() <= 1.01, "way {way}: the left neighbours moved by half ({} to {})", before.0[0].0, o[0].0);
        assert!((o[5].0 - before.0[5].0 - grew / 2.0).abs() <= 1.01, "way {way}: the right neighbours moved by half");
        // An arrow-key run across a tier's border, back and forth: one name, one tier, on every frame.
        let mut seen: std::collections::HashMap<usize, f32> = std::collections::HashMap::new();
        let mut tiers = std::collections::BTreeSet::new();
        for n in [0usize, 1, 2, 3, 4, 3, 2, 1, 0, 4, 0, 2, 4, 1, 3] {
            let name = format!("IMG_1017{}.JPG", "a".repeat(n));
            row(&app, &photo(&name), None);
            let w0 = piece3(&app).2;
            for _ in 0..4 {
                title_row::tick(&app, None, None);
                hover(&app, 100.0, 300.0);
                assert_eq!(piece3(&app).2, w0, "way {way}: \"{name}\" keeps its tier from frame to frame");
            }
            assert_eq!(*seen.entry(n).or_insert(w0), w0, "way {way}: \"{name}\" has the tier it had before");
            tiers.insert(w0 as i32);
        }
        assert!(tiers.len() >= 2, "way {way}: the run crossed a tier's border ({tiers:?})");
    }
}

/// THE LIMIT AND THE NARROWEST BAR, both ways: a long folder name is shown cut with "…" (`title_row::NAME_LIMIT`) while its
/// path, its tooltip and its click keep the full path; the file's name is never cut by the limit. Beside the counter
/// alone (a 520 px band) the file's name is whole and the open folder is in the "…" (too little is left for it: message
/// 874 of 6 December 2026). At a bar so narrow that the counter has left too (Codex's review D3; a 440 px band), the
/// open folder stays in the "…" (message 876, "B"), the file's name keeps drawable room and the row stays inside its
/// piece. Where the active folder's name is cut beside the file's (beside the counter), it ends before the file's name.
///
/// FALSIFIERS: drop `limit_name` from `set_crumbs` (title_row.rs): the long name is shown whole; `name-w:
/// txt.preferred-width` in `TbRowItem` (toolbar.slint, no `it.room`): the active folder keeps its whole width and the
/// file gets none.
#[test]
fn a_long_folder_name_is_cut_and_the_file_keeps_room_at_the_narrowest_bar() {
    let long = "A very long folder name that goes on and on";
    let file = "IMG_1017_a_long_file_name_kept_whole.JPG";
    let c = |t: &str, p: &str, f: bool| Crumb { text: t.into(), path: p.into(), file: f };
    let list = vec![
        c("D:", "D:\\", false),
        c("Pictures", "D:\\Pictures", false),
        c(long, &format!("D:\\Pictures\\{long}"), false),
        c(file, &format!("D:\\Pictures\\{long}\\{file}"), true),
    ];
    for way in [1, 2] {
        let app = glass_app(way);
        // A bar whose row holds the whole path: the band of 1440 px before Back and Forward, and their room.
        set_band(&app, 1440.0 - 466.0 + super::nav_room(true, 1.0));
        let log = listen(&app);
        row(&app, &list, None);
        let r = app.get_tb_row();
        let a = r.row_data(2).unwrap();
        assert_eq!(a.text.as_str(), title_row::limit_name(long), "way {way}: the long name is cut");
        assert!(a.text.as_str().ends_with('…') && a.text.chars().count() == 25, "way {way}: 24 characters and the \"…\"");
        assert_eq!(a.path.as_str(), format!("D:\\Pictures\\{long}"), "way {way}: its path is whole");
        assert_eq!(r.row_data(3).unwrap().text.as_str(), file, "way {way}: the file's name is not cut by the limit");
        let it = items(&app);
        let y = it[1].1 + it[1].3 / 2.0;
        hover(&app, it[1].0 + 3.0, y);
        click(&app, it[1].0 + 3.0, y);
        assert_eq!(*log.borrow(), vec![(4, "D:\\Pictures".to_string())], "way {way}: a click opens the full path");
        // Beside the counter alone (the owner, 6 December 2026, message 874: "A with the fault corrected") the file's
        // name keeps its whole room and the open folder's name takes what is left, into the "…" once that is less than
        // its first letter and its "…": the band of before Back and Forward, 520 px, and their room, 58 px as glass.
        set_band(&app, 520.0 + super::nav_room(true, 1.0));
        row(&app, &list, None);
        assert_eq!(all(&app, "HudChip").len(), 1, "way {way}: the counter alone at the 520 px band");
        let r = app.get_tb_row();
        let names: Vec<(i32, bool)> = r.iter().map(|i| (i.kind, i.active)).collect();
        assert_eq!(names, vec![(1, false), (0, false)], "way {way}: beside the counter the \"…\" and the file");
        let f = r.row_data(1).unwrap();
        assert!(f.file && f.room >= title_row::measure(&app, file) - 0.01, "way {way}: beside the counter the file's name is whole ({f:?})");
        // The narrowest bar, where the counter has left too (the band of before Back and Forward, 440 px, and their
        // room): the open folder stays in the "…" (the owner, 6 December 2026, message 876: "B"), and the file's name
        // keeps drawable room inside the piece.
        set_band(&app, 440.0 + super::nav_room(true, 1.0));
        row(&app, &list, None);
        assert!(all(&app, "HudChip").is_empty(), "way {way}: no number at the 440 px band");
        let r = app.get_tb_row();
        let names: Vec<(i32, bool)> = r.iter().map(|i| (i.kind, i.active)).collect();
        assert_eq!(names, vec![(1, false), (0, false)], "way {way}: the \"…\" and the file, the open folder in the \"…\"");
        let it = items(&app);
        let p = piece3(&app);
        let file_room = it[1].2;
        assert!(file_room >= 20.0, "way {way}: the file's name keeps drawable room ({file_room} px; items {it:?})");
        assert!(it[1].0 + it[1].2 <= p.0 + p.2 + 0.5 && it[0].0 >= p.0 - 0.5, "way {way}: the row stays inside its piece {p:?}");
        // Where the active folder's name is cut beside the file's (beside the counter alone, the first band narrowing
        // from 900 px at which it is cut), it ends before the file's name.
        let cut_at = (520..=900u32).rev().find(|&b| {
            set_band(&app, b as f32 + super::nav_room(true, 1.0));
            row(&app, &list, None);
            app.get_tb_row().iter().any(|i| i.active && i.room > 0.0)
        });
        let b = cut_at.unwrap_or_else(|| panic!("way {way}: no band from 900 to 520 px shows the active folder's name cut"));
        assert_eq!(all(&app, "HudChip").len(), 1, "way {way}: the counter alone at the {b} px band");
        let it = items(&app);
        let mut t: Vec<R> = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "TbRowItem::txt")
            .map(|e| super::rect(&e))
            .filter(|r| r.3 > 0.0)
            .collect();
        t.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        assert_eq!(t.len(), 3, "way {way}, {b} px band: the \"…\", the active folder's name and the file's ({t:?})");
        assert!(t[1].0 + t[1].2 <= it[2].0 + 0.5, "way {way}, {b} px band: the active folder's name ends before the file's name ({:?})", t[1]);
    }
}

/// A photo in a deep folder (the drive, five folders, the file), as `title_row::crumbs` gives it: too long for the row
/// whole at the owner's smallest window, so its older names leave and a "…" stands first.
fn deep() -> Vec<Crumb> {
    let c = |t: &str, p: &str, f: bool| Crumb { text: t.into(), path: p.into(), file: f };
    let dir = r"D:\Photos\Shoots\2026-10-24 Harbour\EOS R5 II\100CANON";
    vec![
        c("D:", "D:\\", false),
        c("Photos", r"D:\Photos", false),
        c("Shoots", r"D:\Photos\Shoots", false),
        c("2026-10-24 Harbour", r"D:\Photos\Shoots\2026-10-24 Harbour", false),
        c("EOS R5 II", r"D:\Photos\Shoots\2026-10-24 Harbour\EOS R5 II", false),
        c("100CANON", dir, false),
        c("IMG_1017.JPG", &format!(r"{dir}\IMG_1017.JPG"), true),
    ]
}

/// The deep photo's folder in the platform's own form, for the one-line path (`support::hud_path_tiers` joins with the
/// platform's separator and reads a backslash as part of a name on the Mac): Windows from the drive "D:\", the Mac from
/// "/D", the same names below. And the whole path as the one-line piece shows it (`hud_dir`'s drive or root, "…", the
/// last two folders, the file's name), the same number of letters on both.
#[cfg(windows)]
const DEEP_DIR: &str = r"D:\Photos\Shoots\2026-10-24 Harbour\EOS R5 II\100CANON";
#[cfg(windows)]
const DEEP_LINE: &str = r"D:\…\EOS R5 II\100CANON\IMG_1017.JPG";
#[cfg(not(windows))]
const DEEP_DIR: &str = "/D/Photos/Shoots/2026-10-24 Harbour/EOS R5 II/100CANON";
#[cfg(not(windows))]
const DEEP_LINE: &str = "/D/…/EOS R5 II/100CANON/IMG_1017.JPG";

/// A window in legacy blur (the bar solid: today's one-line path, no row), the bar's numbers of a folder of 40.
fn legacy_app() -> ui::MainWindow {
    let app = boot(1440.0, 900.0);
    app.set_glass_on(false);
    app.set_stage_under_on(false);
    hover(&app, 100.0, 300.0);
    app
}

/// The one-line path of the photo `file` in `dir` as the app publishes it (`navigation`: its three tiers together with the
/// row's names).
fn one_line(app: &ui::MainWindow, dir: &str, file: &str) {
    let (full, mid, folder) = crate::support::hud_path_tiers(std::path::Path::new(dir), file);
    app.set_path_text(full.as_str().into());
    app.set_path_mid(mid.as_str().into());
    app.set_path_dir(folder.as_str().into());
    title_row::set_crumbs(app, &title_row::crumbs(std::path::Path::new(dir), Some(file)));
    title_row::tick(app, None, None);
    hover(app, 100.0, 300.0);
}

/// The one-line path's words as drawn (`pathtxt`), "" while the path is not in the bar.
fn line_words(app: &ui::MainWindow) -> String {
    i_slint_backend_testing::ElementHandle::find_by_element_id(app, "MainToolbar::pathtxt")
        .find_map(|e| e.accessible_label())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// AT THE OWNER'S SMALLEST WINDOW (half of a 1080p screen: 960 px at 100 %) THE THREE NUMBERS LEAVE THE BAR AND THE PATH
/// KEEPS ITS FOLDERS (the owner, 6 December 2026, message 856: "8 the 3 numbers"). With Back and Forward in the bar, the
/// path's piece had 66 px there beside the numbers, and its row gave up the open folder's name, then the "…": the
/// photo's name stood alone, cut. Now the numbers leave first and the path takes their room. Ways A and B, the photo
/// view: the row starts with the "…" and holds the open folder ("100CANON", the active one) and the photo's name last,
/// each name drawn at its own width (none cut), the row inside its piece and the piece inside the bar's centre band, and
/// the picks and the rejects are not in the bar (since message 871 the counter may stay: at most one number). The
/// Library (no photo's name; the Library open on that folder): the "…" and the folder last. Legacy
/// blur (today's one-line path): no picks or rejects, and the whole path ("D:\…\EOS R5 II\100CANON\IMG_1017.JPG", its
/// FULL tier) with no number or, beside the counter alone, its middle form ("…\IMG_1017.JPG").
/// And from 960 to 1600 px in ways A and B: wherever the numbers are in the bar, no name of the row is cut (the numbers
/// leave before the row shortens a name); at 1600 px they are in the bar.
///
/// FALSIFIER (title_row.rs `decide`): `nums_fit` as "nothing gone to `narrowest`" (names cut to their first letter
/// allowed beside the numbers): the sweep finds the numbers beside a cut name.
///
/// FALSIFIERS (toolbar.slint, `hudclip`): `property <bool> chips-show: self.cap-nums >= 60px;` (the numbers stay while
/// the piece has its least room, as before): the row is the photo's name alone and the legacy path its middle tier
/// "…\IMG_1017.JPG"; `pill-cap`'s arm `self.cap-free` → `self.cap-nums`: the path keeps the numbers' room unused.
#[test]
fn at_the_smallest_window_the_numbers_leave_and_the_path_keeps_its_folders() {
    // The Library's folder in the platform's own form (`title_row::tick` names it by its components).
    let dir = DEEP_DIR;
    for way in [1, 2] {
        for library in [false, true] {
            let what = format!("way {way}, Library {library}");
            let app = glass_app(way);
            app.window().set_size(slint::LogicalSize::new(960.0, 800.0));
            hover(&app, 100.0, 300.0);
            let list = deep();
            if library {
                app.set_library_view(true);
                hover(&app, 100.0, 300.0);
                row(&app, &list[..6], Some(std::path::Path::new(dir)));
            } else {
                row(&app, &list, None);
            }
            let shown: Vec<(i32, String, bool, f32)> = app.get_tb_row().iter().map(|i| (i.kind, i.text.to_string(), i.active, i.room)).collect();
            let names: Vec<&str> = shown.iter().map(|s| s.1.as_str()).collect();
            let last = if library { "100CANON" } else { "IMG_1017.JPG" };
            assert!(
                names.first() == Some(&"…") && names.contains(&"100CANON") && names.last() == Some(&last),
                "{what}: the \"…\", the open folder and the photo's name ({names:?})"
            );
            assert!(shown.iter().any(|s| s.1 == "100CANON" && s.2), "{what}: the open folder is the active one ({shown:?})");
            for s in &shown {
                let own = if s.0 == 1 { title_row::measure(&app, "…") } else { title_row::measure_at(&app, &s.1, if s.2 { app.global::<ui::TbRow>().get_active_weight() } else { 0 }) };
                assert!(s.3 == 0.0 || s.3 >= own - 0.01, "{what}: \"{}\" has its own width ({} against {own})", s.1, s.3);
            }
            assert!(all(&app, "HudChip").len() <= 1, "{what}: no picks or rejects in the bar ({:?})", all(&app, "HudChip"));
            let (p, it, band) = (piece3(&app), items(&app), super::by_id(&app, "MainToolbar::hudclip"));
            assert!(it.iter().all(|i| i.0 >= p.0 - 0.5 && i.0 + i.2 <= p.0 + p.2 + 0.5), "{what}: the row {it:?} inside its piece {p:?}");
            assert!(p.0 >= band.0 - 0.01 && p.0 + p.2 <= band.0 + band.2 + 0.01, "{what}: the piece {p:?} inside the band {band:?}");
        }
    }
    // From 960 to 1600 px: wherever the numbers are in the bar, no name of the row is cut (each at its own width or more).
    for way in [1, 2] {
        let app = glass_app(way);
        let bold = app.global::<ui::TbRow>().get_active_weight();
        let mut shown_at = Vec::new();
        for w in (960..=1600).step_by(4) {
            app.window().set_size(slint::LogicalSize::new(w as f32, 800.0));
            hover(&app, 100.0, 300.0);
            row(&app, &deep(), None);
            if all(&app, "HudChip").is_empty() {
                continue;
            }
            shown_at.push(w);
            for i in app.get_tb_row().iter() {
                let own = if i.kind == 1 { title_row::measure(&app, "…") } else { title_row::measure_at(&app, &i.text, if i.active { bold } else { 0 }) };
                assert!(i.room == 0.0 || i.room >= own - 0.01, "way {way}, {w} px: the numbers stand beside \"{}\" cut to {} of {own} px", i.text, i.room);
            }
        }
        assert!(shown_at.contains(&1600), "way {way}: the numbers are in the bar at 1600 px");
    }
    let app = legacy_app();
    app.window().set_size(slint::LogicalSize::new(960.0, 800.0));
    hover(&app, 100.0, 300.0);
    one_line(&app, DEEP_DIR, "IMG_1017.JPG");
    let counter = all(&app, "HudChip").len();
    assert!(counter <= 1, "legacy blur: no picks or rejects in the bar ({:?})", all(&app, "HudChip"));
    // Since message 871 the counter stays beside the middle form ("…" and the photo's name); without it, the whole path.
    let mid = crate::support::hud_path_tiers(std::path::Path::new(DEEP_DIR), "IMG_1017.JPG").1;
    assert_eq!(line_words(&app), if counter == 1 { mid.as_str() } else { DEEP_LINE }, "legacy blur: the middle form beside the counter, else the whole path");
}

/// AT A WIDE WINDOW THE BAR IS AS BEFORE (the owner's pick changes only when the numbers leave): at 1440 and 1200 px,
/// legacy blur and ways A and B, the three numbers are in the bar, every name of the deep path's row that fitted before
/// still shows, and the path's room is the room it had before: the band less 324 px, the Library button's room and Back
/// and Forward's (`TbRow.avail`; the numbers here have four digits at most).
#[test]
fn at_a_wide_window_the_bar_is_as_before() {
    for width in [1440.0f32, 1200.0] {
        for way in [0, 1, 2] {
            let what = format!("{width} px, way {way}");
            let app = if way == 0 { legacy_app() } else { glass_app(way) };
            app.window().set_size(slint::LogicalSize::new(width, 800.0));
            hover(&app, 100.0, 300.0);
            one_line(&app, DEEP_DIR, "IMG_1017.JPG");
            if way != 0 {
                row(&app, &deep(), None);
            }
            assert_eq!(all(&app, "HudChip").len(), 3, "{what}: the three numbers");
            let room = width - 466.0 - 324.0 - 46.0 - super::nav_room(way != 0, 1.0);
            let avail = app.global::<ui::TbRow>().get_avail();
            assert!((avail - room).abs() < 0.01, "{what}: the path's room {avail} is the room it had ({room})");
            if way == 0 {
                assert_eq!(line_words(&app), DEEP_LINE, "{what}: the whole path");
            } else {
                let names: Vec<String> = app.get_tb_row().iter().map(|i| i.text.to_string()).collect();
                assert!(names.ends_with(&["100CANON".to_string(), "IMG_1017.JPG".to_string()]), "{what}: the row ({names:?})");
            }
        }
    }
}

/// NO NUMBER IS EVER SHOWN CUT, AND NONE IS HIDDEN FOR ANOTHER (review 138, finding 8: "Five-digit counts at a 960 px
/// window": the bar kept a fixed 244 px for the three numbers, and a position such as "10234/12000" with picks and
/// rejects of 10000 or more needs more, so the last number was cut by the band's edge). Legacy blur and ways A and B, the
/// photo view, with five-digit numbers, the window from 960 to 1600 px in steps of 2 px: the numbers are all three in
/// the bar, the counter alone (since message 871 it stays after the picks and the rejects), or none, and each one shown
/// lies whole inside the bar's centre band, as does the path's piece; at 1600 px they are shown.
///
/// FALSIFIER (toolbar.slint, `hudclip`): `property <length> nums-room: 244px - self.ctl-over;` (the fixed room): the
/// rejects chip runs past the band's edge at the widths where the numbers are shown narrowest.
#[test]
fn five_digit_numbers_show_whole_or_not_at_all() {
    let dir = DEEP_DIR;
    for way in [0, 1, 2] {
        let app = if way == 0 { legacy_app() } else { glass_app(way) };
        app.set_count_all(12000);
        app.set_count_picks(10421);
        app.set_count_rejects(11873);
        app.set_hud_pos("10234/12000".into());
        app.set_hud_pos_widest_a("88888/88888".into());
        app.set_hud_pos_widest_b("00000/00000".into());
        let mut shown_at = Vec::new();
        for w in (960..=1600).step_by(2) {
            let what = format!("way {way}, {w} px");
            app.window().set_size(slint::LogicalSize::new(w as f32, 800.0));
            hover(&app, 100.0, 300.0);
            one_line(&app, dir, "IMG_1017.JPG");
            if way != 0 {
                row(&app, &deep(), None);
            }
            let band = super::by_id(&app, "MainToolbar::hudclip");
            let inside = |r: R| r.0 >= band.0 - 0.01 && r.0 + r.2 <= band.0 + band.2 + 0.01;
            let nums = all(&app, "HudChip");
            assert!(nums.len() != 2, "{what}: all three numbers, the counter alone, or none ({nums:?})");
            assert!(nums.iter().all(|n| inside(*n)), "{what}: a number is cut by the band {band:?} ({nums:?})");
            if way != 0 && app.get_tb_row().row_count() > 0 {
                let p = piece3(&app);
                assert!(inside(p), "{what}: the path's piece {p:?} inside the band {band:?}");
            }
            if !nums.is_empty() {
                shown_at.push(w);
            }
        }
        assert!(shown_at.contains(&1600), "way {way}: the numbers are in the bar at 1600 px ({shown_at:?})");
        println!("way {way}: five-digit numbers shown from {:?} px", shown_at.first());
    }
}

/// A PRESS ON ONE HALF OF BACK AND FORWARD RELEASED ON THE OTHER RUNS NOTHING (review 138, finding 7: "A press on one half
/// released on the other"). The pair is one pointer area, and its click ran the half under the release. Now a half runs
/// only when the release is on the half that was pressed, as the folder path's names do. Legacy blur and the new glass,
/// both halves usable: a press on Back released on Forward goes nowhere, nor the other way; a press on Back taken to
/// Forward and back to Back, released there, goes back once; a plain click on each half goes its way once.
///
/// FALSIFIER (hud.slint, `NavPair`): `if (root.hot-on)` alone in `clicked` (the half under the release decides, as
/// before): the press on Back released on Forward goes forward.
#[test]
fn a_press_on_one_half_of_back_and_forward_released_on_the_other_runs_nothing() {
    use i_slint_core::items::PointerEventButton::Left;
    for glass in [false, true] {
        let app = if glass { glass_app(1) } else { legacy_app() };
        app.set_nav_back_on(true);
        app.set_nav_forward_on(true);
        hover(&app, 100.0, 300.0);
        let went: Rc<RefCell<Vec<&'static str>>> = Rc::default();
        app.on_nav_back({ let w = went.clone(); move || w.borrow_mut().push("back") });
        app.on_nav_forward({ let w = went.clone(); move || w.borrow_mut().push("forward") });
        let pair = super::by_id(&app, "MainToolbar::navpair");
        let y = pair.1 + pair.3 / 2.0;
        let (back, forward) = ((pair.0 + pair.2 * 0.25, y), (pair.0 + pair.2 * 0.75, y));
        press_slide_release(&app, Left, back, forward);
        assert!(went.borrow().is_empty(), "glass {glass}: pressed on Back, released on Forward ({:?})", went.borrow());
        press_slide_release(&app, Left, forward, back);
        assert!(went.borrow().is_empty(), "glass {glass}: pressed on Forward, released on Back ({:?})", went.borrow());
        // pressed on Back, taken over Forward and back, released on Back
        hover(&app, back.0, back.1);
        {
            use i_slint_core::input::MouseEvent;
            use i_slint_core::lengths::LogicalPoint;
            let w = i_slint_core::window::WindowInner::from_pub(app.window());
            w.process_mouse_input(MouseEvent::Pressed { position: LogicalPoint::new(back.0, back.1), button: Left, click_count: 1, touch_finger_id: 0 });
            flush();
            hover(&app, forward.0, forward.1);
            hover(&app, back.0, back.1);
            w.process_mouse_input(MouseEvent::Released { position: LogicalPoint::new(back.0, back.1), button: Left, click_count: 1, touch_finger_id: 0 });
            flush();
        }
        assert_eq!(*went.borrow(), vec!["back"], "glass {glass}: pressed on Back, over Forward and back, released on Back");
        went.borrow_mut().clear();
        hover(&app, back.0, back.1);
        click(&app, back.0, back.1);
        hover(&app, forward.0, forward.1);
        click(&app, forward.0, forward.1);
        assert_eq!(*went.borrow(), vec!["back", "forward"], "glass {glass}: a plain click on each half goes its way");
    }
}

/// ONE FRAME AS THE WINDOW MAKES IT, in its order: time moves on (`ms`), the event loop's turn runs the change handlers,
/// then the hook before rendering arms the row's slot for the list as published (`glass_trial::frame_backdrop`: the
/// slot on with `gen` = the published revision; off when the row has no piece, `set_d_slots`). What is read after it is
/// what that frame draws: the next change handlers run only after the frame is on screen.
fn frame(app: &ui::MainWindow, ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
    flush();
    let row = app.global::<ui::GlassRow>();
    if shapes(app).is_empty() {
        if row.get_slot().on {
            row.set_slot(ui::GlassSlot::default());
        }
    } else {
        row.set_slot(ui::GlassSlot { on: true, r#gen: row.get_revision(), ..Default::default() });
    }
}

/// A real pointer move, with no turn of the event loop after it (the next `frame` runs it).
fn point(app: &ui::MainWindow, x: f32, y: f32) {
    use i_slint_core::input::MouseEvent;
    use i_slint_core::lengths::LogicalPoint;
    i_slint_core::window::WindowInner::from_pub(app.window())
        .process_mouse_input(MouseEvent::Moved { position: LogicalPoint::new(x, y), touch_finger_id: 0 });
}

/// The bar's pieces a pointer can rest on: the view buttons or the switch, "where am I", the numbers, and the left
/// group's Settings button.
fn rests(app: &ui::MainWindow) -> Vec<(String, R)> {
    let mut v: Vec<(String, R)> = Vec::new();
    for (ty, name) in [("SectionChip", "view button"), ("ViewSwitch", "switch"), ("HudChip", "number")] {
        for (k, r) in all(app, ty).into_iter().enumerate() {
            v.push((format!("{name} {k}"), r));
        }
    }
    v.push(("where am I".into(), piece3(app)));
    let mut bar: Vec<R> = all(app, "IconBtn").into_iter().filter(|r| r.1 == 0.0 && r.3 == 44.0).collect();
    bar.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    v.push(("Settings".into(), bar[0]));
    v
}

/// NO PIECE OF THE BAR FLICKERS UNDER THE POINTER (the owner, 22 November 2026: "Also this photo|library switch flickers
/// when hovering on it"), way A (way B has no glass piece), the photo view and the Library, every piece of the bar. A piece's look under the
/// pointer eases over 120 ms, and every step of it publishes the row's list again (a new revision). On each of those
/// frames the hook arms the slot for that revision before the frame is drawn, so the glass IS drawn: the hosts must not
/// draw their flat fallback over it (the switch's track its dark fill, a pill its `bar-piece`). So on EVERY frame, moving
/// or resting, `TbGlass.ready` (what every host's `ok` reads) says what the row's
/// marker says at that moment; and once the look has landed, consecutive frames are equal: the list is not published
/// again while the pointer rests.
///
/// FALSIFIER: feed `TbGlass.ready` from the marker through `init` and `changed ready` handlers (main_window.slint, as
/// it was): the handler that takes the fallback away runs one frame late, so the fallback lies over the glass for as
/// long as the piece changes, and one frame more.
#[test]
fn no_piece_of_the_bar_flickers_under_the_pointer() {
    for (way, library) in [(1, false), (1, true)] {
        let app = glass_app(way);
        app.set_film_visible(true);
        app.set_grid_open(true);
        app.set_library_view(library);
        row(&app, &coast_here(), library.then(|| std::path::Path::new(PICTURES)));
        let tb = app.global::<ui::TbGlass>();
        let glass = app.global::<ui::GlassRow>();
        let drawn = |what: &str| {
            let marker = glass.get_slot().on && glass.get_slot().r#gen == glass.get_revision() && glass.get_pieces().row_count() > 0;
            assert!(marker, "way {way}, library {library}, {what}: the row's glass is armed for this frame");
            assert!(tb.get_ready(), "way {way}, library {library}, {what}: a host draws its flat fallback over the drawn glass");
        };
        point(&app, 100.0, 300.0);
        for k in 0..4 {
            frame(&app, 16);
            if k > 0 {
                drawn("at rest");
            }
        }
        for (name, r) in rests(&app) {
            for (stage, (x, y)) in [("the pointer comes", (r.0 + r.2 * 0.75, r.1 + r.3 / 2.0)), ("the pointer leaves", (100.0, 300.0))] {
                point(&app, x, y);
                // The look eases for 120 ms; the tooltip comes later: 70 frames cover both.
                for k in 0..70 {
                    frame(&app, 16);
                    drawn(&format!("{name}, {stage}, frame {k}"));
                }
                let (rev, list) = (glass.get_revision(), shapes(&app));
                for k in 0..5 {
                    frame(&app, 16);
                    drawn(&format!("{name}, {stage}, resting frame {k}"));
                    assert_eq!(glass.get_revision(), rev, "way {way}, library {library}, {name}, {stage}: the list is published again while nothing changes");
                    assert!(shapes(&app) == list, "way {way}, library {library}, {name}, {stage}: resting frames are equal");
                }
            }
        }
    }
}

/// What a person sees of the bar's centre group: every view button, the switch, "where am I" and the numbers at their
/// rectangles, and the bar's glass pieces as published (slot, rectangle), in the order drawn.
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
fn bar_of(app: &ui::MainWindow) -> (Vec<R>, Vec<R>, Vec<(u8, R)>, i32) {
    (others(app), all(app, "ViewSwitch"), planned(app), app.global::<ui::TbGlass>().get_live())
}

/// THE BAR COMES BACK AS IT WAS (the owner, 22 November 2026: "the top bar filmstrip/grid/library gets connected once
/// went back from library view"): Photo -> Library -> Photo by real clicks (the Library button, then the switch's Photo
/// half), frame after frame; the view buttons, the numbers, and every glass piece of the bar (which button it lies
/// under, its rectangle) are what they were before the trip; and the other direction (Library -> Photo -> Library). In
/// the three steps of "Title bar" on the new glass and in legacy blur.
///
/// FALSIFIER: `tb-slot: 0;` on the `ViewSwitch` in toolbar.slint with `tb-live`'s bit 1 also set by
/// `hudclip.switch-mount` (the switch sharing the filmstrip button's slot): after the trip slot 0 holds the switch's 74 px
/// rectangle under the filmstrip button.
#[test]
fn the_bar_is_the_same_after_a_trip_to_the_library_and_back() {
    for (way, glass) in [(0, true), (1, true), (2, true), (0, false), (2, false)] {
        let app = glass_app(way);
        if !glass {
            app.set_stage_under_on(false);
            app.set_glass_on(false);
        }
        app.set_film_visible(true);
        app.set_grid_open(true);
        row(&app, &coast(), None);
        point(&app, 100.0, 300.0);
        for _ in 0..6 {
            frame(&app, 16);
        }
        let photo_view = bar_of(&app);
        assert_eq!(photo_view.0.len(), 6, "way {way}, glass {glass}: three view buttons and three numbers");
        if way != 0 && glass {
            // every glass piece of a view button lies exactly under its button
            for (slot, r) in &photo_view.2 {
                if matches!(*slot, 0..=2) {
                    assert!(photo_view.0.iter().any(|c| near(*c, *r)), "way {way}: piece {slot} at {r:?} lies under a view button {:?}", photo_view.0);
                }
            }
        }
        let trip = |to_library: bool| {
            let target = if to_library {
                photo_view.0[2] // the Library button
            } else {
                let s = all(&app, "ViewSwitch")[0];
                (s.0, s.1, s.2 / 2.0, s.3) // the switch's Photo half
            };
            let (x, y) = (target.0 + target.2 / 2.0, target.1 + target.3 / 2.0);
            point(&app, x, y);
            frame(&app, 16);
            click(&app, x, y);
            for _ in 0..40 {
                frame(&app, 16);
            }
            // the pointer goes away, as a person's does before they look at the bar
            point(&app, 100.0, 300.0);
            for _ in 0..40 {
                frame(&app, 16);
            }
        };
        trip(true);
        assert!(app.get_library_mounted(), "way {way}, glass {glass}: the Library is shown");
        let library = bar_of(&app);
        assert_eq!(library.1.len(), 1, "way {way}, glass {glass}: the switch stands in the Library");
        trip(false);
        assert!(!app.get_library_mounted(), "way {way}, glass {glass}: the photo view is back");
        let back = bar_of(&app);
        assert!(back == photo_view, "way {way}, glass {glass}: the bar after the trip\n{back:?}\nis not the bar before it\n{photo_view:?}");
        trip(true);
        let again = bar_of(&app);
        assert!(again == library, "way {way}, glass {glass}: the Library's bar after Library -> Photo -> Library\n{again:?}\nis not what it was\n{library:?}");
    }
}

/// IN THE LIBRARY THE PHOTO | LIBRARY SWITCH STANDS FIRST IN THE ROW AND THE ROW IS CENTRED, in every way of "Title
/// bar" and in legacy blur (the owner's pick of 22 November 2026 for "Glass pills" and "Dark pills"; for "Today" and
/// legacy blur, 24 November 2026: "yes"). A real click on the photo view's Library button, frame after frame: in the
/// Library the switch stands at the button's top and of its height, first in the row after Back and Forward (which
/// stand first in both views since 2 December 2026, one gap before it), one gap (6 px as glass, 8 px in
/// legacy blur) before the path piece, and the row (from Back and Forward to the last number) is centred on the band. A real click on the switch's Photo half: the
/// three view buttons stand exactly where they stood.
///
/// FALSIFIERS (toolbar.slint): BASE `05366157` (`switch-stays: root.way == 0`): in "Today" and legacy blur the switch
/// stands at the end of the three view buttons' room, the row not centred; `padding-left: 48px` on the switch's
/// `VerticalLayout`: the switch is not first (the row's centre moves 24 px).
#[test]
fn in_the_library_the_switch_stands_first_and_the_row_is_centred() {
    for (way, glass) in [(0, true), (1, true), (2, true), (0, false), (1, false)] {
        let app = glass_app(way);
        if !glass {
            app.set_stage_under_on(false);
            app.set_glass_on(false);
        }
        app.set_film_visible(true);
        row(&app, &coast_here(), None);
        point(&app, 100.0, 300.0);
        for _ in 0..6 {
            frame(&app, 16);
        }
        let mut buttons = all(&app, "SectionChip");
        buttons.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        assert_eq!(buttons.len(), 3, "way {way}, glass {glass}: filmstrip, grid, Library");
        let numbers_before = all(&app, "HudChip");
        let lib = buttons[2];
        let (x, y) = (lib.0 + lib.2 / 2.0, lib.1 + lib.3 / 2.0);
        point(&app, x, y);
        frame(&app, 16);
        click(&app, x, y);
        // The Library's frames: its row follows the Library's folder (the app's tick), no file's name.
        for _ in 0..40 {
            title_row::tick(&app, Some(std::path::Path::new(PICTURES)), None);
            frame(&app, 16);
        }
        assert!(app.get_library_mounted(), "way {way}, glass {glass}: the Library is shown");
        assert!(all(&app, "SectionChip").is_empty(), "way {way}, glass {glass}: no view button in the Library");
        let sw = all(&app, "ViewSwitch")[0];
        assert!((sw.1 - lib.1).abs() < 0.01 && (sw.3 - lib.3).abs() < 0.01, "way {way}, glass {glass}: at the button's top, of its height");
        // The path piece's left edge: its words stand 14 px in from it as glass, on it in legacy blur (`pathtxt`).
        let words = crate::glass_wire_tests::items_with_id(&app, "MainToolbar::pathtxt");
        assert_eq!(words.len(), 1, "way {way}, glass {glass}: one path piece");
        let piece_x = words[0].map_to_window(words[0].geometry().origin).x - if glass { 14.0 } else { 0.0 };
        let mut numbers = all(&app, "HudChip");
        numbers.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let gap = if glass { 6.0 } else { 8.0 };
        assert!((sw.0 + sw.2 + gap - piece_x).abs() < 0.01, "way {way}, glass {glass}: the switch {sw:?} stands first, {gap} px before the path piece (at {piece_x})");
        let last = numbers[numbers.len() - 1];
        // Back and Forward stand first in the group (2 December 2026), the switch right after them.
        let pair = super::by_id(&app, "MainToolbar::navpair");
        assert!(pair.0 + pair.2 < sw.0 && sw.0 - (pair.0 + pair.2) <= gap + 0.01, "way {way}, glass {glass}: Back and Forward {pair:?} stand first, the switch {sw:?} one gap after them");
        let band = 286.0 + (1440.0 - 466.0) / 2.0;
        let mid = (pair.0 + last.0 + last.2) / 2.0;
        assert!((mid - band).abs() <= 1.01, "way {way}, glass {glass}: the Library's row is centred on the band ({mid} against {band})");
        if way != 0 && glass {
            let numbers = all(&app, "HudChip");
            assert!(numbers[0].0 < numbers_before[0].0 - 20.0, "way {way}: the Library's row is narrower (no file's name), the numbers moved left ({} from {})", numbers[0].0, numbers_before[0].0);
        }
        // The way back: the Photo half.
        let (px, py) = (sw.0 + sw.2 / 4.0, sw.1 + sw.3 / 2.0);
        point(&app, px, py);
        frame(&app, 16);
        click(&app, px, py);
        for _ in 0..40 {
            title_row::tick(&app, None, None);
            frame(&app, 16);
        }
        assert!(!app.get_library_mounted(), "way {way}, glass {glass}: the photo view is back");
        let mut back = all(&app, "SectionChip");
        back.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        assert!(back == buttons, "way {way}, glass {glass}: the three view buttons stand where they stood ({back:?} against {buttons:?})");
    }
}

/// NOTHING OF THE EARLIER PHOTO IS DRAWN IN AN EMPTY FOLDER (the owner, 22 November 2026: "when I clicked on a folder a
/// level higher there's this weird leftover strip of image near the top bar"). Every way into a folder with no photo
/// of its own ends in the same state (a click on a higher folder's name, the folder panel, opening a folder, the last
/// photo deleted or moved: `set_empty_state(new_len == 0)` in main.rs), and in it the window's `photo` still holds the
/// earlier picture. The stage's photo and its region tile are then not mounted at all, in the three steps of "Title
/// bar" on the new glass and in legacy blur, so no part of them can show where the empty state's cover does not lie
/// (in the new glass: the strip just under the bar, where the cover starts below the band's reach, and under the bar
/// itself for a zoomed photo). While a scan is pending the earlier folder stays visible under its scrim, as before.
///
/// FALSIFIER: `if !root.compare : stagephoto := Image {` (main_window.slint, no `!stage.photo-gone`): the earlier photo
/// is mounted in the empty folder.
#[test]
fn an_empty_folder_draws_nothing_of_the_earlier_photo() {
    use i_slint_backend_testing::ElementHandle;
    for (way, glass) in [(0, true), (1, true), (2, true), (0, false)] {
        let app = glass_app(way);
        if !glass {
            app.set_stage_under_on(false);
            app.set_glass_on(false);
        }
        let mounted = |id: &str| ElementHandle::find_by_element_id(&app, id).count();
        app.set_region_active(true);
        for _ in 0..3 {
            frame(&app, 16);
        }
        assert_eq!((mounted("MainWindow::stagephoto"), mounted("MainWindow::stageregion")), (1, 1), "way {way}, glass {glass}: a photo and its region tile are showing");
        // The folder that is opened holds no photo of its own.
        app.set_count_all(0);
        app.set_empty_state(true);
        for k in 0..4 {
            frame(&app, 16);
            assert_eq!(
                (mounted("MainWindow::stagephoto"), mounted("MainWindow::stageregion")),
                (0, 0),
                "way {way}, glass {glass}, frame {k}: the earlier photo is still drawn in the empty folder"
            );
        }
        // A scan pending over it: the earlier folder shows under the scrim, as before.
        app.set_scanning(true);
        frame(&app, 16);
        assert_eq!(mounted("MainWindow::stagephoto"), 1, "way {way}, glass {glass}: during a scan the earlier photo stays under the scrim");
        app.set_scanning(false);
        frame(&app, 16);
        assert_eq!(mounted("MainWindow::stagephoto"), 0, "way {way}, glass {glass}: the scan ended in the empty folder");
        // A folder with photos again.
        app.set_count_all(40);
        app.set_empty_state(false);
        frame(&app, 16);
        assert_eq!(mounted("MainWindow::stagephoto"), 1, "way {way}, glass {glass}: a photo shows again");
    }
}

/// THE LIBRARY'S ROW FOLLOWS THE OUTLINED PHOTO (review 61, D1; `ANSWER-TB.md`, P5), both ways. The photo view parked a
/// photo in "Coast walk"; the Library is open on "D:\Pictures" and the outline goes to a tile of another folder inside
/// it ("Harbour\Day 2") without opening it: the row is that folder's names from the drive, the Library's folder the
/// active one, and a right click on its last name copies THAT folder's path. With no outlined photo yet (the roll has
/// not arrived) the row stays on the parked photo's folder; back in the photo view it is the parked photo's row again,
/// its file's name last. An outlined folder outside the Library's folder is not followed.
///
/// FALSIFIER: `title_row::tick`, `let dir = photo_dir...` without the `outlined` arm (the row follows the parked photo,
/// as before): the row stays "D: › Pictures › Coast walk".
#[test]
fn the_library_s_row_follows_the_outlined_photo() {
    use std::path::Path;
    let texts = |app: &ui::MainWindow| app.get_tb_row().iter().map(|i| i.text.to_string()).collect::<Vec<_>>();
    let settle = |app: &ui::MainWindow, outlined: Option<&Path>| {
        for _ in 0..3 {
            title_row::tick(app, Some(Path::new(PICTURES)), outlined);
            hover(app, 100.0, 300.0);
        }
    };
    // The outlined folders in the platform's own form, as `coast_here`.
    let day2 = if cfg!(windows) { "D:\\Pictures\\Harbour\\Day 2" } else { "/D/Pictures/Harbour/Day 2" };
    let elsewhere = if cfg!(windows) { "E:\\Elsewhere" } else { "/E/Elsewhere" };
    for way in [1, 2] {
        let app = glass_app(way);
        let log = listen(&app);
        row(&app, &coast_here(), None);
        assert_eq!(texts(&app), vec![DRIVE.0, "Pictures", "Coast walk", "IMG_1017.JPG"], "way {way}: the photo view's row");
        app.set_library_view(true);
        hover(&app, 100.0, 300.0);
        // The roll has not arrived: no photo has the outline.
        settle(&app, None);
        assert_eq!(texts(&app), vec![DRIVE.0, "Pictures", "Coast walk"], "way {way}: no outline yet, the parked photo's folder");
        // The outline moves to a tile of another folder; nothing is opened.
        settle(&app, Some(Path::new(day2)));
        assert_eq!(texts(&app), vec![DRIVE.0, "Pictures", "Harbour", "Day 2"], "way {way}: the outlined photo's folder");
        let r = app.get_tb_row();
        let active: Vec<usize> = (0..r.row_count()).filter(|&i| r.row_data(i).unwrap().active).collect();
        assert_eq!(active, vec![1], "way {way}: the Library's folder is the active one");
        let it = items(&app);
        assert_eq!(it.len(), 4, "way {way}: four names shown");
        right_click(&app, it[3].0 + 3.0, it[3].1 + it[3].3 / 2.0);
        assert_eq!(*log.borrow(), vec![(1, day2.to_string())], "way {way}: the copied path is the outlined photo's folder");
        // The outline in the Library's own folder; then a folder that is not inside it (never followed).
        settle(&app, Some(Path::new(PICTURES)));
        assert_eq!(texts(&app), vec![DRIVE.0, "Pictures"], "way {way}: a loose photo of the Library's own folder");
        settle(&app, Some(Path::new(elsewhere)));
        assert_eq!(texts(&app), vec![DRIVE.0, "Pictures", "Coast walk"], "way {way}: a folder outside the Library's is not followed");
        // Back in the photo view: the parked photo's row, whole.
        settle(&app, Some(Path::new(day2)));
        app.set_library_view(false);
        hover(&app, 100.0, 300.0);
        for _ in 0..3 {
            title_row::tick(&app, Some(Path::new(PICTURES)), Some(Path::new(day2)));
            hover(&app, 100.0, 300.0);
        }
        assert_eq!(texts(&app), vec![DRIVE.0, "Pictures", "Coast walk", "IMG_1017.JPG"], "way {way}: the photo view's row again");
    }
}

/// One button's press at `from`, the pointer taken to `to` with the button held, and its release there (real pointer
/// events, the change handlers run after each as a turn of the loop does).
fn press_slide_release(app: &ui::MainWindow, button: i_slint_core::items::PointerEventButton, from: (f32, f32), to: (f32, f32)) {
    use i_slint_core::input::MouseEvent;
    use i_slint_core::lengths::LogicalPoint;
    hover(app, from.0, from.1);
    let w = i_slint_core::window::WindowInner::from_pub(app.window());
    w.process_mouse_input(MouseEvent::Pressed { position: LogicalPoint::new(from.0, from.1), button, click_count: 1, touch_finger_id: 0 });
    flush();
    // The way there in steps, as a hand moves.
    for k in 1..=4 {
        let t = k as f32 / 4.0;
        hover(app, from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
    }
    w.process_mouse_input(MouseEvent::Released { position: LogicalPoint::new(to.0, to.1), button, click_count: 1, touch_finger_id: 0 });
    flush();
}

/// THE NAME AND THE BUTTON ARE THOSE OF THE PRESS (review 61, D4: "A press on one folder can open a different folder on
/// release"). All the names share one pointer area, so the row's click and right click act only when the release is on
/// the name the press was on and the pointer has not been dragged between them (more than `drag-slack`, 4 px, from the
/// press point): a press on "Pictures" released on "D:" opens nothing and copies nothing, with either button; nor does a
/// press dragged 10 px inside one name; nor a press on the file's name released on a folder's. A plain click, and one
/// with a 2 px wobble of the hand, still opens the folder; a plain right click still copies its path. Both ways.
///
/// FALSIFIER: toolbar.slint, `pathta`: `property <bool> press-same: true;` (the name under the release decides, as
/// before): a press on "Pictures" released on "D:" opens the drive.
#[test]
fn a_press_on_one_name_released_on_another_or_after_a_drag_does_nothing() {
    use i_slint_core::items::PointerEventButton::{Left, Right};
    for way in [1, 2] {
        let app = glass_app(way);
        let log = listen(&app);
        row(&app, &coast(), None);
        let it = items(&app);
        assert_eq!(it.len(), 4, "way {way}: four items shown");
        let y = it[1].1 + it[1].3 / 2.0;
        let drive = (it[0].0 + 3.0, y);
        let pictures = (it[1].0 + 3.0, y);
        let file = (it[3].0 + 3.0, y);
        for button in [Left, Right] {
            press_slide_release(&app, button, pictures, drive);
            assert!(log.borrow().is_empty(), "way {way}, {button:?}: pressed on Pictures, released on the drive ({:?})", log.borrow());
            press_slide_release(&app, button, drive, pictures);
            assert!(log.borrow().is_empty(), "way {way}, {button:?}: pressed on the drive, released on Pictures ({:?})", log.borrow());
            press_slide_release(&app, button, pictures, (pictures.0 - 10.0, y));
            assert!(log.borrow().is_empty(), "way {way}, {button:?}: dragged 10 px inside one name ({:?})", log.borrow());
            press_slide_release(&app, button, file, pictures);
            assert!(log.borrow().is_empty(), "way {way}, {button:?}: pressed on the file's name, released on Pictures ({:?})", log.borrow());
            press_slide_release(&app, button, pictures, file);
            assert!(log.borrow().is_empty(), "way {way}, {button:?}: pressed on Pictures, released on the file's name ({:?})", log.borrow());
        }
        // The hand's wobble is not a drag, and a plain press and release act as before.
        press_slide_release(&app, Left, pictures, (pictures.0 - 2.0, y + 1.0));
        press_slide_release(&app, Right, pictures, (pictures.0 - 2.0, y + 1.0));
        click(&app, pictures.0, pictures.1);
        right_click(&app, pictures.0, pictures.1);
        click(&app, file.0, file.1);
        assert_eq!(
            *log.borrow(),
            vec![(4, "D:\\Pictures".to_string()), (1, "D:\\Pictures".to_string()), (4, "D:\\Pictures".to_string()), (1, "D:\\Pictures".to_string()), (9, String::new())],
            "way {way}: a 2 px wobble and a plain click open the folder, the right button copies its path, the file's name the full path"
        );
    }
}

/// IN THE LIBRARY THE ROW STAYS LIVE OVER A FOLDER WITH NO PHOTO OF ITS OWN (review 61, D2), both ways. The Library is
/// open on a folder that holds only folders (the photo view's list is empty: `empty-state`), its row names that folder
/// from the drive: a click on a higher name still opens that folder and a right click copies its path, as over any
/// other folder of the Library. A click beside the names copies nothing (there is no photo whose path it could be).
/// In the PHOTO VIEW the piece over an empty folder stays dead, as before.
///
/// FALSIFIER: toolbar.slint, `pathta`: `enabled: !root.immersive && !root.empty-state;` (as before): no click reaches
/// the row in the Library.
#[test]
fn the_library_s_row_stays_live_over_a_folder_with_no_photo_of_its_own() {
    use std::path::Path;
    for way in [1, 2] {
        let app = glass_app(way);
        let log = listen(&app);
        app.set_library_view(true);
        // The folder holds only folders: no photo is named, the photo view's list is empty.
        title_row::set_crumbs(&app, &[]);
        app.set_count_all(0);
        app.set_empty_state(true);
        hover(&app, 100.0, 300.0);
        for _ in 0..3 {
            // The Library's folder in the platform's own form, as `coast_here`.
            title_row::tick(&app, Some(Path::new(if cfg!(windows) { "D:\\Pictures\\Trips" } else { "/D/Pictures/Trips" })), None);
            hover(&app, 100.0, 300.0);
        }
        let texts: Vec<String> = app.get_tb_row().iter().map(|i| i.text.to_string()).collect();
        assert_eq!(texts, vec![DRIVE.0, "Pictures", "Trips"], "way {way}: the row names the Library's folder");
        let it = items(&app);
        assert_eq!(it.len(), 3, "way {way}: three names shown");
        let y = it[1].1 + it[1].3 / 2.0;
        click(&app, it[1].0 + 3.0, y);
        right_click(&app, it[0].0 + 3.0, y);
        assert_eq!(*log.borrow(), vec![(0, PICTURES.to_string()), (1, DRIVE.1.to_string())], "way {way}: a higher name opens, a right click copies");
        log.borrow_mut().clear();
        // Beside the names (the piece's own end room): nothing to copy.
        let p = piece3(&app);
        click(&app, p.0 + 3.0, y);
        assert!(log.borrow().is_empty(), "way {way}: no photo's path to copy in an empty folder ({:?})", log.borrow());
        // The photo view over the same empty folder: the piece is dead, as before.
        app.set_library_view(false);
        hover(&app, 100.0, 300.0);
        for _ in 0..3 {
            title_row::tick(&app, None, None);
            hover(&app, 100.0, 300.0);
        }
        let p = piece3(&app);
        click(&app, p.0 + p.2 / 2.0, p.1 + p.3 / 2.0);
        right_click(&app, p.0 + p.2 / 2.0, p.1 + p.3 / 2.0);
        assert!(log.borrow().is_empty(), "way {way}: the photo view's piece over an empty folder does nothing ({:?})", log.borrow());
    }
}

// The owner's picks of 22 and 24 November 2026 for the two ways (the fix round's job 2), read from the drawn window.
#[path = "title_bar_picks_tests.rs"]
mod title_bar_picks_tests;

// 24 November 2026: no frame draws the row of folders before it is decided (a child module here, on this file's helpers).
#[path = "title_row_flash_tests.rs"]
mod title_row_flash_tests;

// 24 November 2026: the active folder's name is measured and cut at the SemiBold it is drawn in (a child module here).
#[path = "title_row_bold_tests.rs"]
mod title_row_bold_tests;

// The row's arrows, their menus and the list behind its "…".
#[path = "title_row_menu_tests.rs"]
mod title_row_menu_tests;

// The folder step's shared parts, `MarksBar` and `FolderRow`, drawn in the row's menu from fixture lines.
#[path = "folder_parts_tests.rs"]
mod folder_parts_tests;

// The folder menu's rows from the folder facts service, on temporary folders of generated files.
#[path = "row_menu_wiring_tests.rs"]
mod row_menu_wiring_tests;

// 6 December 2026: the photo counter stays longer in a narrow bar, and no number beside a cut folder path.
#[path = "title_counter_tests.rs"]
mod title_counter_tests;

// lag12 (2 December 2026): the row's widths and its tick, measured (run by name; it checks nothing).
#[path = "title_row_lag12_tests.rs"]
mod title_row_lag12_tests;

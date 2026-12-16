//! MACEDGE (7 December 2026): THE MAIN WINDOW AS A MAC WITH ITS TITLE BAR INSIDE IT (`is-mac` and `native-window-controls`
//! true, `mac-experiment-host` false), against the same window as Windows has it, in the new glass and in legacy blur, in
//! the photo view, in the Library and on a front page. The owner (7 December 2026): "the mac must have consistent looks
//! to the windows version, and the title bar is not an exception". Each row first states what the window as Windows has
//! it shows, concretely (so nothing passes because both sides are off), then asks the same of the Mac's window, apart
//! from what `native-window-controls` itself changes there (the room left clear for the system's three window buttons,
//! the preload meter beside the bell, the middle group centred on the window: the owner kept these, "keep 1&2"). The
//! window under the Mac's separate title bar (`mac-experiment-host` true) mounts no bar of its own and has no soft edge,
//! as before.
//!
//! The soft edge is turned on by its own condition, never by a row: each window is drawn by the app's renderer
//! (`test_rig::boot_drawn`) on a frame the glass's backdrop can read (`Drawn::readable`), and the glass runs at the
//! start of each picture as the app runs it (`glass_trial::Glass::before_render` from the window's rendering notifier),
//! so `stage-under-on` is what `Glass::edge_condition` decided (`frame_edge` writes it). Nothing here holds only on
//! Windows: the Mac's cloud run (`mac-proto.yml`) runs these rows too, so a platform term that came back between the
//! soft edge and the window would fail there. What the glass looks like is not asked here (the look lanes'); a panel's,
//! a menu's or a list's material is not asked at all.

use std::cell::RefCell;
use std::rc::Rc;

use slint::{ComponentHandle, Model};

use crate::glass_backdrop::Surface;
use crate::glass_trial::{Glass, TrialValues};
use crate::test_rig::{all, boot_drawn, click, count, find, flush, flush_tree, hover, mid, point_click, Drawn, R};
use crate::title_row::{self, Crumb};
use crate::ui;

/// How the window is hosted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Host {
    /// The window as Windows has it (the window's own defaults).
    Windows,
    /// A Mac whose title bar is inside the window: the same `MainToolbar`, the system's three buttons over its left end.
    MacInside,
    /// A Mac with its title bar in a separate window (`mac-experiment-host`).
    MacSeparate,
}

impl Host {
    /// What the app sets at its start on each (main.rs: `set_native_window_controls`, `set_titlebar_leading_inset`,
    /// `set_is_mac` on macOS; `set_mac_experiment_host` from the build's choice of bar).
    fn set(self, app: &ui::MainWindow) {
        let mac = self != Host::Windows;
        app.set_native_window_controls(mac);
        app.set_titlebar_leading_inset(if mac { 80.0 } else { 0.0 });
        app.set_is_mac(mac);
        app.set_mac_experiment_host(self == Host::MacSeparate);
    }
}

/// A window drawn by the app's renderer with the glass wired to its pictures as the app wires it.
struct Win {
    app: ui::MainWindow,
    drawn: Rc<Drawn>,
    /// Held here only: the notifier holds a weak handle, so the glass (and its backdrop's hook) goes with this window.
    _glass: Rc<RefCell<Glass>>,
}

impl Win {
    /// `host`'s window, 1440 x 900, a folder of 60 photos with a photo shown and the title bar's numbers, the Look
    /// setting on the new glass (`new_glass`) or legacy blur; one picture drawn.
    fn open(host: Host, new_glass: bool) -> Win {
        let (app, drawn) = boot_drawn(1440.0, 900.0);
        host.set(&app);
        crate::glass_trial::init_tb_glass(&app);
        title_row::wire(&app);
        crate::test_rig::folder(&app, 60);
        crate::test_rig::title_row(&app);
        app.set_photo_ready(true);
        let glass = Glass::with_values(&app, TrialValues { on: new_glass, ..Default::default() }, None, None);
        let (weak_app, weak_glass) = (app.as_weak(), Rc::downgrade(&glass));
        app.window()
            .set_rendering_notifier(move |state, api| {
                let (Some(app), Some(glass)) = (weak_app.upgrade(), weak_glass.upgrade()) else { return };
                match (state, api) {
                    (slint::RenderingState::BeforeRendering, slint::GraphicsAPI::WGPU29 { device, queue, .. }) => {
                        glass.borrow_mut().before_render(&app, Some((device.clone(), queue.clone())));
                    }
                    (slint::RenderingState::AfterRendering, _) => glass.borrow_mut().after_render(&app),
                    _ => {}
                }
            })
            .expect("the window's rendering notifier");
        drawn.readable();
        let w = Win { app, drawn, _glass: glass };
        w.picture();
        w
    }

    /// One picture, then every element of the window made.
    fn picture(&self) {
        self.drawn.draw();
        flush_tree();
    }
}

/// The photo view with the filmstrip shown and the grid open (three columns).
fn photo_view(app: &ui::MainWindow) {
    app.set_library_view(false);
    app.set_front_page_folder("".into());
    crate::test_rig::folder(app, 60);
    app.set_film_visible(true);
    app.set_grid_cols(3);
    app.set_grid_dock_w(128.0 * 3.0 + 8.0);
    app.set_grid_open(true);
}

/// The Library, its photo counter's order folder by folder.
fn library(app: &ui::MainWindow) {
    app.set_front_page_folder("".into());
    app.set_roll_counter(ui::LibraryCounter { order: 1, text: "5/40".into(), widest_a: "00/40".into(), widest_b: "88/40".into() });
    app.set_library_view(true);
}

/// A front page of folder cards (no folder's photos loaded).
fn front_page(app: &ui::MainWindow) {
    app.set_library_view(false);
    app.set_empty_state(true);
    app.set_count_all(0);
    app.set_front_page_folder("D:/2026/Coast".into());
    app.set_front_page_name("Coast".into());
}

/// The bar's own `MainToolbar` is mounted in the window.
fn bar_mounted(app: &ui::MainWindow) -> bool {
    count(app, "MainToolbar::hudclip") == 1
}

/// The slots of the bar's grouped glass surface that take part this frame (`GlassRow.pieces`: an area and not faded out).
fn planned(app: &ui::MainWindow) -> Vec<usize> {
    let list = app.global::<ui::GlassRow>().get_pieces();
    list.iter().enumerate().filter(|(_, p)| p.rect.w > 0.0 && p.rect.h > 0.0 && p.fade > 0.0).map(|(i, _)| i).collect()
}

/// The bar's elements of a kind, shown (an area) and inside the bar.
fn in_bar(app: &ui::MainWindow, kind: &str) -> Vec<R> {
    let h = app.get_titlebar_h();
    all(app, kind).into_iter().filter(|r| r.2 > 0.0 && r.3 > 0.0 && r.1 < h).collect()
}

/// EVERYTHING THAT FOLLOWS FROM THE SOFT EDGE IN THE PHOTO VIEW (the filmstrip shown, the grid open), on (`on`) or off:
/// the picture's reach under the three bars, the floating surfaces lowered toward the filmstrip, the bars' and the dock's
/// old dividers, the title bar's band, and the title bar's own glass (its bottom rule, its glass pieces in "Glass pills").
/// The show handles are asked by `handles_follow` (they show only with their section hidden).
fn photo_view_follows(app: &ui::MainWindow, on: bool, what: &str) {
    let (top, band, side) = (app.get_content_top(), app.get_film_band(), app.get_stage_x());
    assert!(band > 0.0 && side > 0.0, "{what}: premise, the filmstrip's band and the dock ({band}, {side})");
    let reach = (app.get_under_top(), app.get_under_bottom(), app.get_under_left());
    let want = if on { (top, band, side) } else { (0.0, 0.0, 0.0) };
    assert_eq!(reach, want, "{what}: the picture's reach under the title bar, the filmstrip's band and the dock");
    assert_eq!(app.get_float_lowered(), on, "{what}: the floating surfaces lowered toward the filmstrip");
    let off = usize::from(!on);
    assert_eq!(count(app, "MainWindow::fsrule"), off, "{what}: the filmstrip's top rule");
    assert_eq!(count(app, "MainWindow::dockdiv"), off, "{what}: the dock's divider");
    assert_eq!(count(app, "MainWindow::edgeband"), usize::from(on), "{what}: the title bar's band");
    assert_eq!(count(app, "MainToolbar::barrule"), usize::from(!on && bar_mounted(app)), "{what}: the title bar's bottom rule");
    let slots = planned(app);
    if on {
        assert!([0, 1, 2, 3].iter().all(|s| slots.contains(s)), "{what}: \"Glass pills\": the three view buttons and the path are glass ({slots:?})");
    } else {
        assert!(slots.is_empty(), "{what}: the bar solid, no glass piece ({slots:?})");
    }
}

/// THE SHOW HANDLES IN THE PHOTO VIEW, on (`on`) or off: with the filmstrip hidden and the pointer in the stage's bottom
/// zone the bottom handle shows, and with the grid closed and the pointer in the left zone the left one; with the soft
/// edge on each is dark glass (its hover wash mounted) and has no black gradient behind it, with it off the gradient and
/// the solid face. The filmstrip and the grid are shown again after.
fn handles_follow(w: &Win, on: bool, what: &str) {
    let app = &w.app;
    let (on_n, off_n) = (usize::from(on), usize::from(!on));
    app.set_film_visible(false);
    app.set_grid_open(false);
    w.picture();
    hover(app, 500.0, 880.0);
    w.picture();
    assert!(app.get_show_edge_bottom(), "{what}: premise, the bottom show handle shows");
    assert_eq!(count(app, "MainWindow::bscrim"), off_n, "{what}: the bottom show handle's gradient");
    assert_eq!(find(app, "MainWindow::bpill / EdgePillBottom::wash").len(), on_n, "{what}: the bottom show handle is dark glass");
    hover(app, 20.0, 300.0);
    w.picture();
    assert!(app.get_show_edge_side(), "{what}: premise, the left show handle shows");
    assert_eq!(count(app, "MainWindow::lscrim"), off_n, "{what}: the left show handle's gradient");
    assert_eq!(find(app, "MainWindow::lpill / EdgePillLeft::wash").len(), on_n, "{what}: the left show handle is dark glass");
    hover(app, 700.0, 400.0);
    photo_view(app);
    w.picture();
}

/// ITEM 1: THE SOFT EDGE'S OWN CONDITION TURNS IT ON INSIDE THE WINDOW ON WINDOWS AND ON A MAC WHOSE TITLE BAR IS INSIDE
/// IT, AND NEVER UNDER THE MAC'S SEPARATE BAR. With the new glass, drawn on a readable frame: Windows' window has the edge
/// on (`stage-under-on` written by `Glass::edge_condition`'s own updater) in the photo view, in the Library (the roll
/// reaches under the title bar) and on a front page, with everything that follows from it; the Mac's window with its
/// bar inside has exactly the same. Under the separate bar: no bar of its own in the window and no edge, in each view.
/// With legacy blur: no edge on any, and everything that follows is as it was.
///
/// FALSIFIER (run): `edge_condition` with `&& !app.get_is_mac()` added (the Mac's `cfg!(windows)` term as this computer
/// can show it): "the Mac with its bar inside: the edge's own condition" fails. A `cfg!(windows)` back in the condition
/// fails the same line on the Mac's cloud run.
#[test]
fn the_edge_s_own_condition_turns_it_on_inside_the_window_and_never_under_the_separate_bar() {
    for host in [Host::Windows, Host::MacInside, Host::MacSeparate] {
        let on = host != Host::MacSeparate;
        let w = Win::open(host, true);
        let app = &w.app;
        assert_eq!(bar_mounted(app), on, "{host:?}: the window mounts its own bar");
        photo_view(app);
        w.picture();
        let what = format!("{host:?}, new glass, the photo view");
        assert_eq!(app.get_stage_under_on(), on, "{what}: the edge's own condition");
        assert_eq!(app.get_stage_under(), on, "{what}: the window draws under its bars");
        photo_view_follows(app, on, &what);
        if on {
            handles_follow(&w, true, &what);
        }
        library(app);
        w.picture();
        let what = format!("{host:?}, new glass, the Library");
        assert!(app.get_library_mounted(), "{what}: premise");
        assert_eq!((app.get_stage_under_on(), app.get_stage_under()), (on, on), "{what}: the edge");
        assert_eq!(app.get_under_top(), if on { app.get_content_top() } else { 0.0 }, "{what}: the roll reaches under the title bar");
        assert!(!on || app.get_content_top() == 44.0, "{what}: under a 44 px bar ({})", app.get_content_top());
        assert_eq!(count(app, "MainToolbar::barrule"), usize::from(!on && bar_mounted(app)), "{what}: the title bar's bottom rule");
        front_page(app);
        w.picture();
        let what = format!("{host:?}, new glass, a front page");
        assert!(app.get_front_page_open(), "{what}: premise");
        assert_eq!((app.get_stage_under_on(), app.get_stage_under()), (on, on), "{what}: the edge");
        assert_eq!(count(app, "MainToolbar::barrule"), usize::from(!on && bar_mounted(app)), "{what}: the title bar's bottom rule");
        drop(w);
        // Legacy blur: no edge, every follower as it was.
        let w = Win::open(host, false);
        let app = &w.app;
        photo_view(app);
        w.picture();
        let what = format!("{host:?}, legacy blur, the photo view");
        assert_eq!((app.get_stage_under_on(), app.get_stage_under()), (false, false), "{what}: no edge");
        if on {
            photo_view_follows(app, false, &what);
            handles_follow(&w, false, &what);
        } else {
            assert!(!bar_mounted(app), "{what}: no bar of its own");
        }
    }
}

fn crumb(t: &str, p: &str, f: bool) -> Crumb {
    Crumb { text: t.into(), path: p.into(), file: f }
}

/// D: › Pictures › Coast walk › IMG_1017.JPG (the photo view's row: no path is taken apart).
fn coast() -> Vec<Crumb> {
    vec![
        crumb("D:", "D:\\", false),
        crumb("Pictures", "D:\\Pictures", false),
        crumb("Coast walk", "D:\\Pictures\\Coast walk", false),
        crumb("IMG_1017.JPG", "D:\\Pictures\\Coast walk\\IMG_1017.JPG", true),
    ]
}

/// Eight levels and a file, too long for the row whole in a narrow window.
fn deep() -> Vec<Crumb> {
    let mut out = vec![crumb("D:", "D:\\", false)];
    let mut path = String::from("D:");
    for n in ["Photos", "Archive", "2026", "Lake", "Canon", "Card 2", "100CANON"] {
        path = format!("{path}\\{n}");
        out.push(crumb(n, &path, false));
    }
    out.push(crumb("IMG_1017.JPG", &format!("{path}\\IMG_1017.JPG"), true));
    out
}

/// The row's shown parts of one id (the hidden measuring row's lie at the bar's top with no height), left to right.
fn parts(app: &ui::MainWindow, id: &str) -> Vec<R> {
    let mut v: Vec<R> = find(app, id).iter().map(crate::test_rig::rect).filter(|r| r.1 > 1.0 && r.3 > 0.0).collect();
    v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    v
}

/// The row's names published and settled, as the app's tick does.
fn show_row(w: &Win, list: &[Crumb]) {
    title_row::set_crumbs(&w.app, list);
    for _ in 0..3 {
        title_row::tick(&w.app, None, None);
        hover(&w.app, 100.0, 300.0);
        w.picture();
    }
}

/// ITEM 1, THE BAR'S GLASS: SETTINGS, DEVELOPER, "TITLE BAR" AND THE ROW OF FOLDER NAMES, as on Windows. With the new
/// glass, the photo view: "Today" plans no glass piece and mounts none; "Glass pills" plans the three view buttons and the
/// path as glass; "Dark pills" plans no glass piece and draws the path's dark fill at the window's level. In "Glass pills"
/// the row of folder names stands in the path's place (D:, Pictures, Coast walk and the file's name, a "›" after each
/// folder); a click on a folder's "›" opens its menu; in a narrow window a deep folder's row starts with a "…" whose click
/// opens the list of the folders that left. Windows' window shows each; the Mac's window with its bar inside shows the
/// same, step for step. With legacy blur neither has a glass piece or the row (the one-line path).
///
/// FALSIFIER (run): the soft edge's falsifier above fails this row at "MacInside: premise, the soft edge on by its own
/// condition" (the bar's glass and the row hang on the edge). Between "Title bar" and the bar nothing reads a platform, so
/// no other red is possible here; this row pins that it stays so on the Mac's cloud run.
#[test]
fn the_title_bar_s_steps_and_its_row_of_folders_are_windows_on_the_mac_s_inside_bar() {
    let mut seen: Vec<Vec<Vec<usize>>> = Vec::new();
    for host in [Host::Windows, Host::MacInside] {
        let w = Win::open(host, true);
        let app = &w.app;
        photo_view(app);
        w.picture();
        assert!(app.get_stage_under(), "{host:?}: premise, the soft edge on by its own condition");
        let mut ways = Vec::new();
        for way in 0..3 {
            app.set_title_bar_way(way);
            hover(app, 100.0, 300.0);
            w.picture();
            let (slots, live) = (planned(app), app.global::<ui::TbGlass>().get_live());
            let what = format!("{host:?}, \"Title bar\" step {way}");
            match way {
                0 => assert!(slots.is_empty() && live == 0, "{what}: \"Today\", no piece ({slots:?}, {live})"),
                1 => assert!([0, 1, 2, 3].iter().all(|s| slots.contains(s)), "{what}: \"Glass pills\", the view buttons and the path ({slots:?})"),
                _ => {
                    assert!(slots.is_empty(), "{what}: \"Dark pills\", no glass piece ({slots:?})");
                    let fill = app.global::<ui::TbGlass>().get_pieces().row_data(3).expect("slot 3");
                    assert!(live & 8 != 0 && !fill.glass && fill.w > 0.0, "{what}: \"Dark pills\", the path's dark fill at the window's level");
                }
            }
            ways.push(slots);
        }
        seen.push(ways);
        // The row of folder names, "Glass pills".
        app.set_title_bar_way(1);
        show_row(&w, &coast());
        let names = parts(app, "TbRowItem::txt");
        assert_eq!(names.len(), 4, "{host:?}: the row's four names ({names:?})");
        let arrows = parts(app, "TbRowItem::arrow");
        assert_eq!(arrows.len(), 3, "{host:?}: a \"›\" after each folder ({arrows:?})");
        // Pictures' "›" (where `title_row_menu_tests::arrow_pt` presses: 12 px past the name), the pointer moved there
        // first as a hand does (the row knows which part is under the pointer from its moves).
        let (x, y) = (names[1].0 + names[1].2 + 12.0, names[1].1 + names[1].3 / 2.0);
        point_click(app, x, y);
        assert!(app.get_row_menu_open(), "{host:?}: a folder's \"›\" opens its menu");
        flush_tree();
        assert_eq!(find(app, "MainWindow::rowmenu / MenuPanel::panel").len(), 1, "{host:?}: the menu is mounted");
        app.set_row_menu_open(false);
        flush();
        app.window().set_size(slint::LogicalSize::new(1100.0, 800.0));
        show_row(&w, &deep());
        let rows: Vec<ui::TbItem> = app.get_tb_row().iter().collect();
        let dots = rows.iter().position(|i| i.kind == 1).unwrap_or_else(|| panic!("{host:?}: a \"…\" in a narrow window"));
        let (x, y) = mid(parts(app, "TbRowItem::txt")[dots]);
        point_click(app, x, y);
        assert!(app.get_row_list_open(), "{host:?}: the \"…\" opens the list of the folders that left");
        assert!(app.get_row_list_rows().row_count() >= 2, "{host:?}: the list has the folders that left");
        app.set_row_list_open(false);
        flush();
        drop(w);
        // Legacy blur: no glass piece, no row.
        let w = Win::open(host, false);
        let app = &w.app;
        photo_view(app);
        app.set_title_bar_way(1);
        show_row(&w, &coast());
        assert!(planned(app).is_empty(), "{host:?}, legacy blur: no glass piece");
        assert!(parts(app, "TbRowItem::txt").is_empty(), "{host:?}, legacy blur: no row of folder names");
    }
    assert_eq!(seen[1], seen[0], "the Mac's inside bar plans the pieces Windows' bar plans, step for step");
}

/// The title bar's button whose tooltip under the pointer is `says` (its centre).
fn bar_button(app: &ui::MainWindow, says: &str) -> R {
    for r in in_bar(app, "IconBtn") {
        let (x, y) = mid(r);
        hover(app, x, y);
        if app.global::<ui::Tip>().get_text() == says {
            hover(app, 700.0, 400.0);
            return r;
        }
    }
    panic!("no title bar button says `{says}`")
}

/// ITEM 2: THE BAR'S OTHER PIECES, as on Windows, in both looks. Windows' window: in the photo view the Filmstrip, Grid and
/// Library buttons and no Photo | Library switch, and A/B Compare answers a click; in the Library the switch and none of
/// the three, Compare dimmed (a click does nothing) and the photo counter's order icon; on a front page the switch and
/// none of the three; the bar 44 px high with Compare in a 40 px cell; entering fullscreen with interface motion the bar
/// stays while it fades, then goes; with the new glass a bar button's tooltip is on the real backdrop, on the title bar's
/// 47 px line. The Mac's window with its bar inside: each the same.
///
/// No red possible here for the pieces themselves: they are the main window's own `MainToolbar`, which reads no platform
/// term but `native-window-controls` (its left room, the meter's place, the middle group's centre, not asked here). The
/// soft edge's falsifier above fails the row's first new-glass line ("MacInside, new glass: the soft edge by its own
/// condition").
#[test]
fn the_bar_s_other_pieces_are_windows_on_the_mac_s_inside_bar_in_both_looks() {
    for host in [Host::Windows, Host::MacInside] {
        for new_glass in [true, false] {
            let what = format!("{host:?}, {}", if new_glass { "new glass" } else { "legacy blur" });
            let w = Win::open(host, new_glass);
            let app = &w.app;
            let log: Rc<RefCell<Vec<String>>> = Rc::default();
            app.on_toolbar_action({
                let l = log.clone();
                move |a, _, _| l.borrow_mut().push(a.to_string())
            });
            // The photo view.
            photo_view(app);
            w.picture();
            assert!(bar_mounted(app), "{what}: the window mounts its bar");
            assert_eq!(app.get_stage_under(), new_glass, "{what}: the soft edge by its own condition");
            assert_eq!(in_bar(app, "SectionChip").len(), 3, "{what}, the photo view: the Filmstrip, Grid and Library buttons");
            assert_eq!(in_bar(app, "ViewSwitch").len(), 0, "{what}, the photo view: no Photo | Library switch");
            let bar = in_bar(app, "MainToolbar");
            assert!(bar.len() == 1 && bar[0].3 == 44.0, "{what}: the bar 44 px high ({bar:?})");
            let compare = bar_button(app, "Compare A/B");
            assert_eq!((compare.2, compare.3), (40.0, 44.0), "{what}: Compare in a 40 px cell of the 44 px bar");
            click(app, mid(compare).0, mid(compare).1);
            assert_eq!(*log.borrow(), vec!["compare".to_string()], "{what}, the photo view: Compare answers");
            log.borrow_mut().clear();
            // The tooltip on the real backdrop (the new glass), on the title bar's line.
            let (x, y) = mid(compare);
            hover(app, x, y);
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(800));
            flush();
            let tip = crate::glass_wire_tests::scene(app).iter().any(|s| s.surf == Surface::Tip);
            assert_eq!(tip, new_glass, "{what}: a bar button's tooltip is on the real backdrop with the new glass only");
            assert_eq!(app.get_tip_y(), 47.0, "{what}: the tooltip on the title bar's 47 px line");
            hover(app, 700.0, 400.0);
            // The Library.
            library(app);
            w.picture();
            assert_eq!(in_bar(app, "ViewSwitch").len(), 1, "{what}, the Library: the Photo | Library switch");
            assert_eq!(in_bar(app, "SectionChip").len(), 0, "{what}, the Library: none of the three view buttons");
            assert_eq!(in_bar(app, "OrderLanesGlyph").len(), 1, "{what}, the Library: the photo counter's order icon");
            let compare = bar_button(app, "Compare A/B");
            click(app, mid(compare).0, mid(compare).1);
            assert!(log.borrow().is_empty(), "{what}, the Library: Compare dimmed, a click does nothing ({:?})", log.borrow());
            // A front page.
            front_page(app);
            w.picture();
            assert_eq!(in_bar(app, "ViewSwitch").len(), 1, "{what}, a front page: the Photo | Library switch");
            assert_eq!(in_bar(app, "SectionChip").len(), 0, "{what}, a front page: none of the three view buttons");
            // Into fullscreen with interface motion: the bar fades, then goes.
            photo_view(app);
            app.set_empty_state(false);
            // A picture after each step, as the app's window draws every frame: the fade starts from the bar as drawn.
            app.set_motion_ui(true);
            w.picture();
            app.set_immersive(true);
            w.picture();
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(40));
            flush();
            let eff = app.get_toolbar_state().chrome_eff;
            assert!(bar_mounted(app) && eff > 0.0 && eff < 1.0, "{what}: entering fullscreen the bar stays while it fades ({eff})");
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(2000));
            flush_tree();
            assert!(!bar_mounted(app), "{what}: then goes");
        }
    }
}

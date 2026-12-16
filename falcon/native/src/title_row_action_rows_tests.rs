//! THE ACTION ROWS STAND AT THE BOTTOM OF EVERY FOLDER MENU OF THE TITLE BAR (the owner, 2 December 2026, on their
//! marked picture of a higher folder's menu running into the window's bottom edge: "the menu items should ALWAYS stay
//! there no matter how long the folder list is"). Every folder's menu, at every level, ends with the same six rows
//! ("Go to folder…", "Folders panel", "Copy path", the pin row, "Show all in photo view", "Show in library view") fixed under a separator,
//! acting on THE MENU'S OWN FOLDER (the owner, 2 December 2026, asked which folder: "the folder where the menu is opened
//! from"). A child module of `title_row_menu_tests.rs` (its rig): the window's `rowmenu` with rows written by hand,
//! opened by the real press on each arrow; the pin row with the real pins (`pinned_folders::screen`, a pins file of
//! its own) and "Show in library view" with the app's own wiring (`folder_opening::wire_front`).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::platform::WindowEvent;

use super::*;

const ACTIONS: [&str; 6] = ["Go to folder…", "Folders panel", "Copy path", "Pin this folder to start screen", "Show all in photo view", "Show in library view"];

/// "D: › Photos › 2026 › Event › IMG_0001.JPG": four folders, "Event" open, each with its "›".
fn four_levels(app: &ui::MainWindow) -> Vec<Crumb> {
    let list = vec![
        c("D:", "D:\\", false),
        c("Photos", "D:\\Photos", false),
        c("2026", "D:\\Photos\\2026", false),
        c("Event", "D:\\Photos\\2026\\Event", false),
        c("IMG_0001.JPG", "D:\\Photos\\2026\\Event\\IMG_0001.JPG", true),
    ];
    row(app, &list, None);
    assert_eq!(app.get_tb_row().iter().filter(|i| i.arrow).count(), 4, "four folders, four arrows");
    list
}

/// [`four_levels`] in the platform's own form, for the rows whose folders reach code that takes a path apart ("Show in
/// library view" asks `Path::is_absolute`; the Library's `title_row::tick` keeps a folder only under the Library's, by
/// `Path::starts_with`, and names it by its components): on Windows [`four_levels`] itself; on the Mac, where a
/// backslash is part of a name and "D:\" is no root, the same names from the folder "/D".
fn four_levels_here(app: &ui::MainWindow) -> Vec<Crumb> {
    if cfg!(windows) {
        return four_levels(app);
    }
    let list = vec![
        c("D", "/D", false),
        c("Photos", "/D/Photos", false),
        c("2026", "/D/Photos/2026", false),
        c("Event", "/D/Photos/2026/Event", false),
        c("IMG_0001.JPG", "/D/Photos/2026/Event/IMG_0001.JPG", true),
    ];
    row(app, &list, None);
    assert_eq!(app.get_tb_row().iter().filter(|i| i.arrow).count(), 4, "four folders, four arrows");
    list
}

/// `n` folders inside `folder`, none marked.
fn inside(folder: &str, n: usize) -> Vec<ui::FolderLine> {
    (0..n).map(|i| line(&format!("F{i:02}"), &format!("{folder}\\F{i:02}"), false)).collect()
}

/// The six action rows of the open menu, in their order.
fn actions(app: &ui::MainWindow) -> Vec<R> {
    ACTIONS.iter().map(|l| rect(&labelled(app, "rowmenu", l))).collect()
}

/// EVERY FOLDER'S MENU ENDS WITH THE SIX ACTION ROWS, HOWEVER LONG ITS LIST. At each of the four levels, with 3 and
/// with 82 folders in the list: the six rows in their order under one separator, inside the menu and inside the
/// window, the last at the menu's bottom; with 82, the list scrolled by the wheel to its end leaves them where they
/// were and its last folder stands above the separator (the list never runs under them).
///
/// FALSIFIER (main_window.slint, seen red): the menu's `footer` only in the open folder's parent's menu
/// (`footer: !root.row-menu-open || !root.row-menu-parent ? self.no-rows : self.foot-rows;`).
#[test]
fn every_folders_menu_ends_with_the_six_action_rows_however_long_its_list() {
    let app = glass_app(1);
    let list = four_levels(&app);
    let win_h = app.window().size().height as f32 / app.window().scale_factor();
    for (k, folder) in list.iter().enumerate().take(4) {
        for n in [3, 82] {
            let what = format!("the menu of \"{}\" with {n} folders", folder.text);
            app.set_row_menu_rows(slint::ModelRc::new(slint::VecModel::from(inside(&folder.path, n))));
            let p = arrow_pt(&app, k);
            click(&app, p.0, p.1);
            assert!(app.get_row_menu_open() && app.get_row_menu_path().as_str() == folder.path, "{what}: open");
            let m = panel(&app, "rowmenu");
            let a = actions(&app);
            assert!(a.windows(2).all(|w| w[0].1 < w[1].1), "{what}: the six rows in their order ({a:?})");
            assert!(a.iter().all(|r| r.1 >= m.1 && r.1 + r.3 <= m.1 + m.3 + 0.01), "{what}: inside the menu ({m:?}, {a:?})");
            assert!(m.1 + m.3 <= win_h + 0.01, "{what}: the menu inside the window ({m:?}, {win_h})");
            let last = *a.last().unwrap();
            assert!(m.1 + m.3 - (last.1 + last.3) < 8.0, "{what}: the last action row at the menu's bottom ({m:?}, {last:?})");
            let seps = find(&app, "MainWindow::rowmenu / MenuSep::sepline");
            assert_eq!(seps.len(), 1, "{what}: one separator");
            let sep = rect(&seps[0]);
            assert!(sep.1 < a[0].1, "{what}: the separator above the action rows");
            if n == 82 {
                let at = slint::LogicalPosition::new(m.0 + m.2 / 2.0, m.1 + 200.0);
                for _ in 0..12 {
                    app.window().dispatch_event(WindowEvent::PointerScrolled { position: at, delta_x: 0.0, delta_y: -2000.0 });
                    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(300));
                    frame(&app);
                    flush();
                }
                assert_eq!(actions(&app), a, "{what}: scrolled to its end, the action rows stay where they were");
                let rows: Vec<R> = find(&app, "MainWindow::rowmenu / MenuPanel::panel")
                    .iter()
                    .flat_map(|e| e.query_descendants().match_type_name("FolderRow").find_all())
                    .map(|e| rect(&e))
                    .collect();
                let bottom = rows.iter().map(|r| r.1 + r.3).fold(f32::MIN, f32::max);
                assert!(bottom <= sep.1 + 0.01 && bottom > sep.1 - 50.0, "{what}: at the end, the last folder stands just above the separator ({bottom}, {sep:?})");
            }
            click(&app, p.0, p.1);
            assert!(!app.get_row_menu_open(), "{what}: closed again");
        }
    }
}

/// The menu of the row's item `k`, opened by the real press on its arrow.
fn press(app: &ui::MainWindow, k: usize) {
    let p = arrow_pt(app, k);
    click(app, p.0, p.1);
    assert!(app.get_row_menu_open(), "the menu of item {k}: open");
    frame(app);
    flush();
}

/// The action row `label` of the open menu, clicked.
fn act(app: &ui::MainWindow, label: &str) {
    labelled(app, "rowmenu", label).mock_single_click(PointerEventButton::Left);
    flush();
}

/// "COPY PATH" COPIES THE MENU'S FOLDER'S PATH, in every folder's menu: "D:" and "Photos" (higher folders), "2026" (the
/// open folder's parent) and "Event" (the open folder itself, where both readings were the same): each copies its own
/// folder's path through a right click's way (`title-crumb` 1: its "Path copied" message) and closes the menu.
///
/// FALSIFIER (main_window.slint, seen red): the "Copy path" arm copies the open folder (`root.title-crumb(1,
/// root.tb-crumbs[root.tb-crumbs.length - 2].path);`).
#[test]
fn copy_path_in_every_folders_menu_copies_that_folders_path() {
    let app = glass_app(1);
    let log = listen(&app);
    let list = four_levels(&app);
    for (k, folder) in list.iter().enumerate().take(4) {
        app.set_row_menu_rows(slint::ModelRc::new(slint::VecModel::from(inside(&folder.path, 3))));
        press(&app, k);
        log.borrow_mut().clear();
        act(&app, "Copy path");
        assert_eq!(*log.borrow(), vec![(1, folder.path.clone())], "the menu of \"{}\": its own path", folder.text);
        assert!(!app.get_row_menu_open(), "the menu of \"{}\": closed", folder.text);
    }
}

/// A pins file of its own (removed at the end) with the real pins behind the window (`pinned_folders::screen::wire`).
struct Pins {
    dir: PathBuf,
    state: Rc<RefCell<crate::pinned_folders::screen::State>>,
    facts: crate::folder_facts::FolderFacts,
}

impl Pins {
    fn new(app: &ui::MainWindow, tag: &str, pinned: &[&str]) -> Self {
        let dir = std::env::temp_dir().join(format!("falcon-actrows-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::pinned_folders::Store::for_file(dir.join("pins.json"));
        for p in pinned {
            store.pin(PathBuf::from(p)).recv_timeout(Duration::from_secs(10)).unwrap();
        }
        let state = Rc::new(RefCell::new(crate::pinned_folders::screen::State::new(Some(store))));
        crate::pinned_folders::screen::wire(app, &state, Rc::new(|_| {}));
        Self { dir, state, facts: crate::folder_facts::FolderFacts::for_test() }
    }

    /// Ticks until the pins have answered.
    fn settle(&self, app: &ui::MainWindow) {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            self.state.borrow_mut().tick(app, &self.facts, false, None);
            if !self.state.borrow().pending() {
                break;
            }
            assert!(Instant::now() < until, "the pins did not answer");
            std::thread::sleep(Duration::from_millis(1));
        }
        flush();
    }
}

impl Drop for Pins {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The pin row's words and whether it is available.
fn pin_row(app: &ui::MainWindow) -> (String, Option<bool>) {
    for words in ["Pin this folder to start screen", "Unpin this folder from start screen"] {
        let found = find(app, "MainWindow::rowmenu / MenuPanel::panel").iter().any(|p| {
            p.query_descendants().match_predicate(move |e| e.accessible_label().as_deref() == Some(words)).find_first().is_some()
        });
        if found {
            return (words.to_string(), labelled(app, "rowmenu", words).accessible_enabled());
        }
    }
    panic!("no pin row in the menu");
}

/// THE PIN ROW READS, PINS AND UNPINS THE MENU'S FOLDER, with the real pins ("Photos" pinned, the open folder "Event"
/// not). In the menu of "Photos" (a higher folder) it reads "Unpin this folder from start screen" in the press's own
/// picture, greyed until the pins are read again, then live, and unpins "Photos"; in the menu of "2026" (the open
/// folder's parent) and of "D:" it reads "Pin this folder to start screen" and pins that folder; in the menu of "Event"
/// (the open folder) it reads "Pin" too. After each, the pins file holds what the rows said.
///
/// FALSIFIER (pinned_folders/screen.rs, seen red): `menu_folder` answers the row's active folder (the open folder:
/// `app.get_tb_row().iter().find(|i| i.active)`), so every menu reads the open folder's state.
#[test]
fn the_pin_row_reads_pins_and_unpins_the_menus_folder() {
    let app = glass_app(1);
    let list = four_levels(&app);
    let pins = Pins::new(&app, "pin", &["D:\\Photos"]);
    // the pins are read at the first opening of a menu
    press(&app, 3);
    pins.settle(&app);
    app.set_row_menu_open(false);
    flush();
    let stored = |pins: &Pins| crate::pinned_folders::Store::for_file(pins.dir.join("pins.json")).list().recv_timeout(Duration::from_secs(10)).unwrap();
    for (k, want, after) in [
        (1, "Unpin this folder from start screen", vec![]),
        (2, "Pin this folder to start screen", vec!["D:\\Photos\\2026"]),
        (3, "Pin this folder to start screen", vec!["D:\\Photos\\2026", "D:\\Photos\\2026\\Event"]),
        (0, "Pin this folder to start screen", vec!["D:\\Photos\\2026", "D:\\Photos\\2026\\Event", "D:\\"]),
    ] {
        let what = format!("the menu of \"{}\"", list[k].text);
        app.set_row_menu_rows(slint::ModelRc::new(slint::VecModel::from(inside(&list[k].path, 3))));
        press(&app, k);
        assert_eq!(pin_row(&app), (want.to_string(), Some(false)), "{what}: in the press's own picture, its folder's words, greyed");
        pins.settle(&app);
        assert_eq!(pin_row(&app), (want.to_string(), Some(true)), "{what}: the pins read again: live");
        act(&app, want);
        assert!(!app.get_row_menu_open(), "{what}: closed");
        pins.settle(&app);
        let have: Vec<PathBuf> = stored(&pins);
        assert_eq!(have, after.iter().map(PathBuf::from).collect::<Vec<_>>(), "{what}: the pins file after the row");
    }
}

/// The app's own wiring of "Show in library view" (`folder_opening::wire_front`) with "Event" open: what it asks to open
/// the ordinary way.
fn library_wired(app: &ui::MainWindow, open: &str) -> Rc<RefCell<Vec<String>>> {
    let memory = crate::folder_opening::FolderMemory::new(&crate::support::Settings::default(), "", 0);
    *memory.open_folder.borrow_mut() = Some(PathBuf::from(open));
    let opened: Rc<RefCell<Vec<String>>> = Rc::default();
    crate::folder_opening::wire_front(app, &memory, {
        let o = opened.clone();
        Rc::new(move |p, _| o.borrow_mut().push(p.to_string_lossy().into_owned()))
    });
    opened
}

/// "SHOW IN LIBRARY VIEW" OPENS THE LIBRARY ON THE MENU'S FOLDER. In the photo view with "Event" open (an ordinary
/// list): in the menus of "D:", "Photos" and "2026" nothing is opened and the Library shows on that folder while the
/// photo view keeps "Event" (`roll_open::show_above`; its roll stands at the photo shown, rows in
/// `roll_open_above_tests.rs`); in the menu of "Event" nothing is opened anew and the Library shows on it (the title
/// bar's Library button, which stands at the photo shown). In the Library on "2026", with "Event" in the row below it:
/// the menu of "Event" opens "Event" in the Library; the menu of "Photos" opens "Photos".
///
/// FALSIFIERS (folder_opening.rs, seen red): the handler shows the Library on the open folder whichever menu it is
/// (`app.on_row_menu_library(move |path| { … pair(false) … })` for every folder); a higher folder opened the ordinary
/// way (`onto(&a, target)` for it).
#[test]
fn show_in_library_view_opens_the_library_on_the_menus_folder() {
    let app = glass_app(1);
    app.set_count_all(40);
    let list = four_levels_here(&app);
    let opened = library_wired(&app, &list[3].path);
    for k in 0..4 {
        let what = format!("the menu of \"{}\"", list[k].text);
        app.set_row_menu_rows(slint::ModelRc::new(slint::VecModel::from(inside(&list[k].path, 3))));
        press(&app, k);
        opened.borrow_mut().clear();
        act(&app, "Show in library view");
        assert!(app.get_library_view() && !app.get_row_menu_open(), "{what}: the Library shows and the menu closed");
        assert!(opened.borrow().is_empty(), "{what}: no folder opened for it");
        assert_eq!(crate::roll_open::above_live(), k < 3, "{what}: the Library on the higher folder over the photo view's list");
        app.set_library_view(false);
        row(&app, &list, None);
    }
    // In the Library on "2026": the row runs to "Event" (the parked photo's folder), "2026" the active one.
    app.set_library_view(true);
    row(&app, &list[..4], Some(Path::new(&list[2].path)));
    for k in [3, 1] {
        let what = format!("in the Library, the menu of \"{}\"", list[k].text);
        press(&app, k);
        opened.borrow_mut().clear();
        act(&app, "Show in library view");
        assert!(app.get_library_view() && !app.get_row_menu_open(), "{what}: the Library still shows, the menu closed");
        assert_eq!(*opened.borrow(), vec![list[k].path.clone()], "{what}: that folder opened in the Library");
    }
}

/// "SHOW IN LIBRARY VIEW" IS GREYED ONLY WHERE THE LIBRARY CANNOT SHOW THE MENU'S FOLDER. The photo view of a folder
/// with photos: live in all four menus. The open folder with no photo of its own (and no front page): greyed in its own
/// menu, live in the three above it (each holds a folder). The Library on "2026": greyed in the menu of "2026" (it shows
/// that folder already), live in those of "D:", "Photos" and "Event".
///
/// FALSIFIER (main_window.slint, seen red): the row greyed by the open folder's rule in every menu (`enabled:
/// root.open-library-live`).
#[test]
fn show_in_library_view_is_greyed_only_where_the_library_cannot_show_the_menus_folder() {
    let app = glass_app(1);
    let list = four_levels_here(&app);
    let live = |app: &ui::MainWindow, k: usize| {
        app.set_row_menu_rows(slint::ModelRc::new(slint::VecModel::from(inside(&list[k].path, 3))));
        press(app, k);
        let on = labelled(app, "rowmenu", "Show in library view").accessible_enabled();
        app.set_row_menu_open(false);
        flush();
        on
    };
    app.set_count_all(40);
    assert_eq!((0..4).map(|k| live(&app, k)).collect::<Vec<_>>(), [Some(true); 4], "a folder with photos");
    app.set_count_all(0);
    assert_eq!((0..4).map(|k| live(&app, k)).collect::<Vec<_>>(), [Some(true), Some(true), Some(true), Some(false)], "an open folder with no photo");
    app.set_count_all(40);
    app.set_library_view(true);
    row(&app, &list[..4], Some(Path::new(&list[2].path)));
    assert_eq!((0..4).map(|k| live(&app, k)).collect::<Vec<_>>(), [Some(true), Some(true), Some(false), Some(true)], "the Library on \"2026\"");
}

/// Each press uses the menu's own folder, including an ancestor over a folder with no photos.
#[test]
fn photo_action_uses_the_menus_path_and_the_panels_gate() {
    let app = glass_app(1);
    let list = four_levels_here(&app);
    let paths = Rc::new(RefCell::new(Vec::new()));
    app.on_row_menu_photo({ let paths = paths.clone(); move |p| paths.borrow_mut().push(p.to_string()) });
    for (count, library, page) in [(40, false, false), (0, false, false), (0, true, false), (0, false, true)] {
        app.set_count_all(count);
        app.set_library_view(library);
        app.set_front_page_folder(if page { list[3].path.as_str().into() } else { "".into() });
        app.set_empty_state(page);
        row(&app, &list, library.then(|| Path::new(&list[2].path)));
        assert_eq!(app.get_front_page_open(), page);
        for (k, folder) in list.iter().take(4).enumerate() {
            press(&app, k);
            let live = k != 3 || count > 0 || library || page;
            assert_eq!(labelled(&app, "rowmenu", ACTIONS[4]).accessible_enabled(), Some(live));
            act(&app, ACTIONS[4]);
            assert_eq!(app.get_row_menu_open(), !live);
            assert_eq!(paths.take(), if live { vec![folder.path.clone()] } else { vec![] });
            app.set_row_menu_open(false);
            flush();
        }
    }
}

#[test]
fn the_two_view_actions_have_their_own_glyph_in_the_same_chip() {
    let app = glass_app(1);
    four_levels(&app);
    press(&app, 3);
    for (label, glyph) in [(ACTIONS[4], "PhotoViewGlyph"), (ACTIONS[5], "LibraryViewGlyph")] {
        let item = labelled(&app, "rowmenu", label);
        let chips = item.query_descendants().match_type_name("Chip").find_all();
        assert_eq!(chips.len(), 1);
        let chip = rect(&chips[0]);
        assert_eq!((chip.2, chip.3), (26., 18.));
        let icons = chips[0].query_descendants().match_type_name(glyph).find_all();
        assert_eq!(icons.len(), 1);
        let icon = rect(&icons[0]);
        assert!(near(icon.0 + icon.2 / 2., chip.0 + 13.) && near(icon.1 + icon.3 / 2., chip.1 + 9.));
    }
}

fn name_at(app: &ui::MainWindow, k: usize) -> (f32, f32) {
    crate::test_rig::mid(parts(app, "TbRowItem::txt")[k])
}

fn name_events(app: &ui::MainWindow) -> super::super::Log {
    let log = listen(app);
    let calls = log.clone();
    app.on_row_menu_photo(move |p| calls.borrow_mut().push((2, p.to_string())));
    let calls = log.clone();
    app.on_maximize_requested(move || calls.borrow_mut().push((3, String::new())));
    log
}

#[test]
fn only_a_double_left_click_on_the_active_name_asks_for_its_photos() {
    for way in [1, 2] {
        for library in [false, true] {
            let app = glass_app(way);
            let list = four_levels_here(&app);
            let log = name_events(&app);
            let k = if library { 2 } else { 3 };
            app.set_library_view(library);
            row(&app, &list, library.then(|| Path::new(&list[k].path)));
            let (x, y) = name_at(&app, k);
            click(&app, x, y);
            assert!(log.borrow().is_empty());
            click(&app, x, y);
            assert_eq!(log.take(), [(2, list[k].path.clone())]);
            right_click(&app, x, y);
            right_click(&app, x, y);
            assert_eq!(log.take(), [(1, list[k].path.clone()), (1, list[k].path.clone())]);
            // Above the names, still on the bar.
            click(&app, x, 1.);
            click(&app, x, 1.);
            assert_eq!(log.take(), [(3, String::new())]);
        }
    }
}

#[test]
fn a_greyed_photo_action_still_takes_the_names_right_click_and_blocks_maximise() {
    let app = glass_app(1);
    let list = four_levels_here(&app);
    let log = name_events(&app);
    app.set_count_all(0);
    app.set_empty_state(true);
    let (x, y) = name_at(&app, 3);
    click(&app, x, y);
    click(&app, x, y);
    assert!(log.borrow().is_empty());
    right_click(&app, x, y);
    assert_eq!(log.take(), [(1, list[3].path.clone())]);
}

#[test]
fn opening_another_folder_cannot_start_an_active_name_double_click() {
    for rebuild in [false, true] {
        let app = glass_app(1);
        let list = four_levels_here(&app);
        let log = name_events(&app);
        app.set_library_view(true);
        row(&app, &list, Some(Path::new(&list[3].path)));
        let (x, y) = name_at(&app, 2);
        click(&app, x, y);
        if rebuild {
            // The Library moves up one folder with the same photo outlined. No pointer exit.
            title_row::tick(&app, Some(Path::new(&list[2].path)), Some(Path::new(&list[3].path)));
            frame(&app);
            flush();
            assert!(app.get_tb_row().row_data(2).unwrap().active);
            assert!((name_at(&app, 2).0 - x).abs() < 5.);
        }
        click(&app, x, y);
        assert_eq!(log.take(), [(0, list[2].path.clone())], "rebuilt: {rebuild}");
    }
}

#[test]
fn dismissing_a_menu_cannot_start_an_active_name_double_click() {
    let app = glass_app(1);
    four_levels(&app);
    let log = name_events(&app);
    press(&app, 2);
    let (x, y) = name_at(&app, 3);
    click(&app, x, y);
    assert!(!app.get_row_menu_open());
    click(&app, x, y);
    assert!(log.borrow().is_empty());
}

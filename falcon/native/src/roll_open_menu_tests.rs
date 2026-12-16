//! Title bar folder actions through the real walk, opening worker and accepted window.
//! The stage is seeded with a generated picture. Each tick checks its image and view gates,
//! and each accepted window is checked against the source file and rank it would present.
use super::*;
use crate::test_rig::{find, mid, point_click, rect};
use slint::Model;

struct Scene {
    app: ui::MainWindow,
    view: Rc<RefCell<RollView>>,
    real: Rc<Real>,
    memory: FolderMemory,
    folder: PathBuf,
    picture: slint::Image,
    place: Rc<Cell<usize>>,
    reads: Rc<RefCell<Vec<PathBuf>>>,
}

impl Scene {
    fn new(tree: &Arc<Deep>, folder: PathBuf) -> Self {
        let app = boot(1920., 900.);
        app.set_roll_merge_by_time(false); // Separate groups make the expected ranks explicit.
        let (view, real, memory) = real_rig(&app, tree);
        memory.land(&folder, true, false, None);
        let picture = slint::Image::from_rgb8(slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(32, 24));
        app.set_photo(picture.clone());
        let place = Rc::new(Cell::new(2));
        let reads = Rc::new(RefCell::new(Vec::new()));
        let orders = reads.clone();
        roll_open::READER.with(|r| *r.borrow_mut() = Some(Box::new(move |p| {
            orders.borrow_mut().push(p.to_owned());
            Err(io::ErrorKind::NotFound.into())
        })));
        crate::folder_opening::wire_front_with_photo(&app, &memory, Rc::new(|_, _| panic!("ordinary open")), {
            let (folder, place) = (folder.clone(), place.clone());
            move || {
                let (at, now) = (place.get(), place.clone());
                let name = format!("p{at:06}");
                let shot = Shot { id: at, jpg: Some(folder.join(format!("{name}.jpg"))), name, has_jpg: true,
                    raw: None, has_raw: false, kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None };
                roll_open::Stay::new(&shot, move || now.get() == at)
            }
        });
        Self { app, view, real, memory, folder, picture, place, reads }
    }

    fn press(&self, target: &Path, double: bool) {
        let a = &self.app;
        crate::glass_trial::init_tb_glass(a);
        a.set_glass_on(true);
        a.set_stage_under_on(true);
        a.set_title_bar_way(1);
        crate::test_rig::title_row(a);
        crate::test_rig::hover(a, 100., 300.);
        crate::title_row::set_crumbs(a, &crate::title_row::crumbs(&self.folder, Some("p000002.jpg")));
        for _ in 0..3 {
            crate::title_row::tick(a, Some(&self.folder), None);
            flush();
        }
        let k = a.get_tb_row().iter().position(|i| Path::new(i.path.as_str()) == target).expect("folder in the row");
        let mut names: Vec<_> = find(a, "TbRowItem::txt").iter().map(rect).filter(|r| r.1 > 1. && r.3 > 0.).collect();
        names.sort_by(|a, b| a.0.total_cmp(&b.0));
        let name = names[k];
        let (x, y) = mid(name);
        if double {
            assert!(a.get_tb_row().row_data(k).unwrap().active);
            point_click(a, x, y);
            point_click(a, x, y);
        } else {
            point_click(a, name.0 + name.2 + 12., y);
            flush();
            assert!(a.get_row_menu_open());
            let item = find(a, "MainWindow::rowmenu / MenuPanel::panel").into_iter()
                .flat_map(|p| p.query_descendants().match_type_name("MenuItem").find_all())
                .find(|e| e.accessible_label().as_deref() == Some("Show all in photo view")).unwrap();
            let (x, y) = mid(rect(&item));
            point_click(a, x, y);
            assert!(!a.get_row_menu_open());
        }
        flush();
    }

    fn stage(&self) {
        no_library(&self.app, "while connecting");
        assert!(!self.app.get_front_page_open() && !self.app.get_empty_state() && self.app.get_photo_ready());
        assert!(crate::soft_edge_wire::Picture::same(&self.picture, &self.app.get_photo()));
    }

    fn tick(&self) {
        app_tick(&self.app, &self.view, &self.real, Some(&self.folder));
    }

    fn settle(&self) {
        let end = Instant::now() + Duration::from_secs(30);
        self.stage();
        while roll_open::pending() {
            self.tick();
            self.stage();
            assert!(Instant::now() < end, "request did not end");
            std::thread::yield_now();
        }
    }

    fn landed(&self, expected: &Path, rank: usize, total: usize) {
        let opening = self.real.opening.borrow();
        let key = self.real.current.get().expect("an accepted landing");
        let list = opening.held_list().unwrap();
        let node = &list.folders[&key.folder];
        let shot = node.record.shot(&node.path, key.row as usize);
        assert_eq!(shot.jpg.as_deref(), Some(expected));
        let position = opening.position(key).unwrap();
        assert_eq!((position.rank, position.total), (rank, total));
        assert_eq!(self.real.window.borrow()[rank], key);
    }
}

fn tree() -> Arc<Deep> {
    Deep::with(&root(), 4, &[("", true, &["event"], false), ("event", true, &["day"], false),
        ("event/day", true, &[], false)], None)
}

fn stay_and_repeat(double: bool) {
    let s = Scene::new(&tree(), root());
    s.press(&root(), double);
    assert!(roll_open::staying());
    assert!(s.reads.borrow().is_empty(), "open folder's current order");
    s.settle();
    s.landed(&root().join("p000002.jpg"), 2, 12);
    let installed = s.real.opening.borrow().installed_session();
    s.press(&root(), double);
    assert!(!roll_open::pending());
    s.stage();
    assert_eq!(s.real.opening.borrow().installed_session(), installed);
    assert_eq!(s.real.landings.get(), 1);
    s.landed(&root().join("p000002.jpg"), 2, 12);
    // The Folders panel's button on that same list still returns to the beginning.
    s.app.invoke_show_all_in_photo_view();
    assert!(!roll_open::staying());
    s.settle();
    s.landed(&root().join("p000000.jpg"), 0, 12);
}

#[test]
fn menu_stays_on_the_open_folders_photo() { stay_and_repeat(false); }

#[test]
fn double_click_stays_on_the_open_folders_photo() { stay_and_repeat(true); }

fn connect_then_narrow(double: bool) {
    let event = root().join("event");
    let photo = event.join("p000002.jpg");
    let s = Scene::new(&tree(), event.clone());
    s.press(&root(), false);
    assert!(roll_open::staying());
    s.settle();
    s.landed(&photo, 6, 12);
    s.press(&root(), false);
    assert!(!roll_open::pending());
    s.press(&event, double);
    assert!(roll_open::staying());
    s.settle();
    assert_eq!(s.reads.take(), [root(), event]);
    assert_eq!(s.real.landings.get(), 2);
    s.landed(&photo, 2, 8);
}

#[test]
fn the_parent_menu_keeps_the_photo_and_the_own_menu_narrows_around_it() { connect_then_narrow(false); }

#[test]
fn the_parent_menu_keeps_the_photo_and_the_double_click_narrows_around_it() { connect_then_narrow(true); }

#[test]
fn a_leaf_keeps_its_ordinary_list() {
    let day = root().join("event").join("day");
    let s = Scene::new(&tree(), day.clone());
    for double in [false, true] {
        s.press(&day, double);
        assert!(roll_open::staying());
        s.settle();
        assert_eq!(s.real.landings.get(), 0);
        assert_eq!(s.place.get(), 2);
        assert!(!s.real.opening.borrow().active());
    }
}

#[test]
fn a_folder_whose_inner_folders_hold_no_photos_keeps_its_ordinary_list() {
    let t = Deep::with(&root(), 4, &[("", true, &["event"], false), ("event", true, &["empty", "notes"], false),
        ("event/empty", false, &[], false), ("event/notes", false, &["deeper"], false),
        ("event/notes/deeper", false, &[], false)], None);
    let event = root().join("event");
    let s = Scene::new(&t, event.clone());
    for double in [false, true] {
        s.press(&event, double);
        assert!(roll_open::staying());
        s.settle();
        assert_eq!(s.real.landings.get(), 0);
        assert_eq!(s.place.get(), 2);
        assert!(!s.real.opening.borrow().active());
    }
}

#[test]
fn ambiguity_falls_back_to_first_only_after_the_walk() {
    let t = Deep::with(&root(), 4, &[("", true, &["Event", "event"], false),
        ("Event", true, &[], false), ("event", true, &[], false)], None);
    let s = Scene::new(&t, root().join("EVENT"));
    s.press(&root(), false);
    assert!(roll_open::staying());
    s.settle();
    s.landed(&root().join("p000000.jpg"), 0, 12);
}

#[test]
fn stepping_away_before_a_match_or_fallback_cancels_the_open() {
    for folder in ["a", "absent"] {
        let t = Deep::new(&root(), 4, true);
        let s = Scene::new(&t, root().join(folder));
        s.press(&root(), false);
        assert!(roll_open::staying());
        s.tick();
        s.place.set(3);
        t.open();
        s.settle();
        assert_eq!(s.real.landings.get(), 0);
        assert_eq!(s.place.get(), 3);
    }
}

#[test]
fn a_late_move_keeps_the_installed_parent_and_its_navigation() {
    let s = Scene::new(&tree(), root().join("event"));
    s.press(&root(), false);
    assert!(roll_open::staying());
    s.settle();
    s.real.paused.set(true);
    s.press(&s.folder, true);
    let end = Instant::now() + Duration::from_secs(30);
    while !roll_open::stay_prepared() {
        s.tick();
        assert!(Instant::now() < end);
    }
    let next = s.real.window.borrow()[7];
    s.real.current.set(Some(next));
    s.place.set(3);
    s.real.paused.set(false);
    s.settle();
    assert_eq!(s.real.landings.get(), 1);
    s.landed(&s.folder.join("p000003.jpg"), 7, 12);
}

#[test]
fn front_page_and_library_actions_open_the_first_photo() {
    for (page, other, double) in [(true, false, false), (true, true, false), (false, false, false),
        (false, false, true), (false, true, false)] {
        let folder = if other { root().join("event") } else { root() };
        let s = Scene::new(&tree(), folder.clone());
        if page {
            front_page(&s.app, &s.memory, &folder);
        } else {
            library(&s.app, true);
            s.tick();
        }
        s.press(&root(), double);
        assert!(roll_open::pending() && !roll_open::staying());
        let end = Instant::now() + Duration::from_secs(30);
        while s.real.landings.get() == 0 {
            if page { no_library(&s.app, "before first"); }
            else {
                assert!(s.app.get_library_mounted(), "keep the existing Library until landing");
                assert_eq!(s.view.borrow().folder().as_deref(), Some(folder.as_path()));
            }
            s.tick();
            assert!(Instant::now() < end);
        }
        no_library(&s.app, "at landing");
        // The first photo can land while later folders are still being listed.
        s.landed(&root().join("p000000.jpg"), 0, s.real.total());
        while roll_open::pending() {
            s.tick();
            no_library(&s.app, "while the rest joins");
            assert!(Instant::now() < end);
        }
        assert_eq!(s.reads.borrow().len(), usize::from(other));
        s.landed(&root().join("p000000.jpg"), 0, 12);
    }
}

#[test]
fn while_narrowing_a_new_press_or_the_library_wins() {
    for show_library in [false, true] {
        let s = Scene::new(&tree(), root().join("event"));
        s.press(&root(), false);
        s.settle();
        s.landed(&s.folder.join("p000002.jpg"), 6, 12);
        s.press(&s.folder, false);
        assert!(roll_open::staying());
        s.tick();
        if show_library { library(&s.app, true); } else { s.press(&root(), false); }
        s.tick();
        assert!(!roll_open::pending());
        assert_eq!(s.real.landings.get(), 1);
        assert_eq!(s.app.get_library_mounted(), show_library);
        s.landed(&s.folder.join("p000002.jpg"), 6, 12);
    }
}

#[test]
fn the_menu_above_a_connected_list_uses_that_higher_folders_order() {
    let event = root().join("event");
    let day = event.join("day");
    let s = Scene::new(&tree(), day.clone());
    s.press(&event, false);
    assert!(roll_open::staying());
    s.settle();
    s.landed(&day.join("p000002.jpg"), 6, 8);
    s.press(&root(), false);
    assert!(roll_open::staying());
    s.settle();
    assert_eq!(s.reads.take(), [event, root()]);
    s.landed(&day.join("p000002.jpg"), 10, 12);
}

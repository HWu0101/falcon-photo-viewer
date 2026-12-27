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
    scans: crate::folder_opening::Scans,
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
        let scans = crate::folder_opening::Scans::new(false);
        crate::folder_opening::wire_front_with_photo(&app, &memory, Rc::new(|_, _| panic!("ordinary open")), &scans, {
            let (folder, place) = (folder.clone(), place.clone());
            move || {
                let (at, now) = (place.get(), place.clone());
                let name = format!("p{at:06}");
                let shot = Shot { id: at, jpg: Some(folder.join(format!("{name}.jpg"))), name, has_jpg: true,
                    raw: None, has_raw: false, kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None };
                roll_open::Stay::new(&shot, move || now.get() == at)
            }
        });
        Self { app, view, real, memory, folder, picture, place, scans, reads }
    }

    fn name(&self, target: &Path) -> (usize, crate::test_rig::R) {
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
        (k, names[k])
    }

    fn click_name(&self, target: &Path) {
        let (x, y) = mid(self.name(target).1);
        point_click(&self.app, x, y);
        flush();
        assert!(roll_open::staying());
    }

    fn press(&self, target: &Path, double: bool) {
        let a = &self.app;
        let (k, name) = self.name(target);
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

/// Observe a visit as the title bar does. The same filename occurs at every depth.
fn observe(s: &Scene, scope: Option<&Path>, photo: &Path) {
    use crate::folder_opening::front_nav::{look_at_window, photo_side, place_now};
    let open = photo.parent();
    let library = scope.or(open);
    let place = place_now(&s.app, open, library, scope.is_some(), Some(photo));
    let under = photo_side(&s.app, open, library, scope.is_some(), Some(photo));
    look_at_window(&s.app, &s.memory.front, false, place, under);
}

#[test]
fn combined_history_distinguishes_the_same_root_and_photo_and_restores_each_depth() {
    let event = root().join("event");
    let photo = event.join("p000002.jpg");
    let s = Scene::new(&tree(), event.clone());
    observe(&s, None, &photo);
    s.app.invoke_row_menu_photo(event.to_string_lossy().as_ref().into());
    s.settle();
    s.landed(&photo, 2, 8);
    observe(&s, Some(&event), &photo);
    assert!(s.app.get_nav_back_on(), "the same folder now includes the day beneath it");
    s.app.invoke_row_menu_photo(root().to_string_lossy().as_ref().into());
    s.settle();
    s.landed(&photo, 6, 12);
    observe(&s, Some(&root()), &photo);
    s.app.invoke_nav_back();
    observe(&s, Some(&root()), &photo);
    assert!(!s.app.get_nav_forward_on(), "the previous list remains visible while preparing");
    s.settle();
    s.landed(&photo, 2, 8);
    observe(&s, Some(&event), &photo);
    assert!(s.app.get_nav_forward_on() && s.app.get_nav_back_on());
    s.app.invoke_nav_forward();
    s.settle();
    s.landed(&photo, 6, 12);
    observe(&s, Some(&root()), &photo);
    assert!(!s.app.get_nav_forward_on());
}

#[test]
fn combined_history_ordinary_back_then_forward_rebuilds_the_wider_list() {
    let event = root().join("event");
    let photo = event.join("p000002.jpg");
    let s = Scene::new(&tree(), event.clone());
    observe(&s, None, &photo);
    s.app.invoke_row_menu_photo(root().to_string_lossy().as_ref().into());
    s.settle();
    s.landed(&photo, 6, 12);
    observe(&s, Some(&root()), &photo);
    let request = Rc::new(RefCell::new(None));
    crate::folder_opening::wire_front(&s.app, &s.memory, {
        let request = request.clone();
        Rc::new(move |path, trip| *request.borrow_mut() = Some((path, trip.unwrap())))
    });
    s.app.invoke_nav_back();
    let (path, trip) = request.take().expect("Back opens just the photo's own folder");
    assert_eq!(path, photo);
    s.memory.front.borrow_mut().resolved(1, trip);
    crate::library_open::close();
    crate::library_open::install_context(false, Default::default(), Default::default());
    s.memory.front.borrow_mut().land(1, false);
    observe(&s, None, &photo);
    assert!(s.app.get_nav_forward_on() && !s.app.get_nav_back_on());
    s.app.invoke_nav_forward();
    assert!(request.borrow().is_none());
    s.settle();
    assert_eq!(s.real.landings.get(), 2);
    s.landed(&photo, 6, 12);
    observe(&s, Some(&root()), &photo);
    assert!(!s.app.get_nav_forward_on() && s.app.get_nav_back_on());
}

#[test]
fn combined_history_from_a_different_library_opens_the_exact_saved_file() {
    let event = root().join("event");
    let photo = event.join("day/p000002.jpg");
    let s = Scene::new(&tree(), event.clone());
    observe(&s, Some(&root()), &photo);
    library(&s.app, true);
    s.tick();
    observe(&s, None, &event.join("p000002.jpg"));
    s.app.invoke_nav_back();
    let end = Instant::now() + Duration::from_secs(30);
    while roll_open::pending() {
        assert!(s.app.get_library_mounted(), "the Library stays visible until the correct list arrives");
        s.tick();
        assert!(Instant::now() < end);
    }
    s.landed(&photo, 10, 12);
    assert!(!s.app.get_library_mounted());
    observe(&s, Some(&root()), &photo);
    assert!(s.app.get_nav_forward_on());
}

#[test]
fn combined_history_each_sibling_keeps_its_own_nested_photo() {
    let (left, right) = (root().join("left"), root().join("right"));
    let tree = Deep::with(&root(), 4, &[("", false, &["left", "right"], false),
        ("left", true, &["day"], false), ("left/day", true, &[], false),
        ("right", true, &["day"], false), ("right/day", true, &[], false)], None);
    let s = Scene::new(&tree, right.join("day"));
    let photo = |dir: &Path| dir.join("day/p000002.jpg");
    observe(&s, Some(&left), &photo(&left));
    observe(&s, Some(&right), &photo(&right));
    for (forward, target) in [(false, &left), (true, &right)] {
        if forward { s.app.invoke_nav_forward(); } else { s.app.invoke_nav_back(); }
        s.settle();
        s.landed(&photo(target), 6, 8);
        observe(&s, Some(target), &photo(target));
        assert_eq!(s.app.get_nav_forward_on(), !forward);
    }
}

#[test]
fn combined_history_waits_for_the_partial_folder_before_changing_lists() {
    let event = root().join("event");
    let photo = event.join("p000002.jpg");
    let s = Scene::new(&tree(), event.clone());
    observe(&s, Some(&root()), &photo);
    observe(&s, None, &photo);
    s.app.set_opening_photo(true);
    s.app.invoke_nav_back();
    s.tick();
    assert!(s.reads.borrow().is_empty());
    s.app.set_opening_photo(false);
    s.settle();
    s.landed(&photo, 6, 12);
    observe(&s, Some(&root()), &photo);
    assert!(s.app.get_nav_forward_on());
}

#[test]
fn combined_history_movement_cancels_the_open_even_if_the_file_is_missing() {
    for file in ["p000002.jpg", "absent.jpg"] {
        let event = root().join("event");
        let s = Scene::new(&tree(), event.clone());
        observe(&s, Some(&root()), &event.join("day").join(file));
        observe(&s, None, &event.join("p000002.jpg"));
        s.app.invoke_nav_back();
        assert!(roll_open::staying());
        s.place.set(3);
        s.settle();
        assert_eq!(s.real.landings.get(), 0);
        observe(&s, None, &event.join("p000003.jpg"));
        assert!(s.app.get_nav_back_on() && !s.app.get_nav_forward_on());
    }
}

#[test]
fn combined_history_missing_file_opens_the_visited_root_and_moves_past_it() {
    use crate::folder_opening::front_nav::{self, Place};
    use crate::roll_view::choice;
    for gone in [false, true] {
        let s = Scene::new(&tree(), root());
        let request = Rc::new(RefCell::new(None));
        crate::folder_opening::wire_front(&s.app, &s.memory, {
            let request = request.clone();
            Rc::new(move |path, trip| {
                assert!(!roll_open::staying(), "the old request has released its borrow");
                *request.borrow_mut() = Some((path, trip.unwrap()));
            })
        });
        choice::set_voice(choice::Voice {
            say: Box::new(|a, text, _| a.set_toast_text(text.into())),
            ask: Box::new(|_, _| panic!("unexpected question")),
        });
        let before = root().join("event/p000001.jpg");
        let current = root().join("p000002.jpg");
        observe(&s, None, &before);
        observe(&s, Some(&root()), &root().join("event/day/absent.jpg"));
        observe(&s, None, &current);
        s.app.invoke_nav_back();
        s.settle();
        let (path, trip) = request.take().expect("the visit's folder opens normally");
        assert_eq!(path, root());
        assert_eq!(trip.folder, Some(root()));
        assert_eq!(s.app.get_toast_text(), "The previous photo is no longer available.");
        assert_eq!(s.real.landings.get(), 0, "no substitute combined photo");
        s.memory.front.borrow_mut().resolved(7, trip);
        observe(&s, None, &current);
        assert!(!s.app.get_nav_forward_on(), "the old list is still shown");
        s.memory.front.borrow_mut().land(7, false);
        let expected = if gone {
            s.memory.land(&root(), false, false, None);
            s.app.set_empty_state(true);
            front_nav::look_at_window(&s.app, &s.memory.front, false, None, None);
            Place::photo(&root(), None)
        } else {
            observe(&s, None, &current);
            Place::photo(&root(), Some(&current))
        };
        assert_eq!(s.memory.front.borrow().history.here(), Some(&expected));
        assert!(s.app.get_nav_back_on() && s.app.get_nav_forward_on());
        s.app.invoke_nav_forward();
        assert_eq!(request.take().unwrap().0, current);
        s.app.invoke_nav_back();
        assert_eq!(request.take().unwrap().0, before);
    }
}

#[test]
fn ancestor_names_widen_twice_around_the_same_file() {
    let event = root().join("event");
    let day = event.join("day");
    let photo = day.join("p000002.jpg");
    for mac in [false, true] {
        let s = Scene::new(&tree(), day.clone());
        if mac {
            s.app.set_native_window_controls(true);
            s.app.set_titlebar_leading_inset(80.);
            s.app.set_is_mac(true);
        }
        s.click_name(&event);
        s.settle();
        s.landed(&photo, 6, 8);
        s.click_name(&root());
        s.settle();
        s.landed(&photo, 10, 12);
        assert_eq!(s.reads.take(), [event.clone(), root()]);
    }
}

#[test]
fn ancestor_name_never_substitutes_the_first_photo() {
    let s = Scene::new(&tree(), root().join("absent"));
    use crate::roll_view::choice;
    choice::set_voice(choice::Voice {
        say: Box::new(|a, text, _| a.set_toast_text(text.into())),
        ask: Box::new(|_, _| panic!("unexpected question")),
    });
    s.click_name(&root());
    s.settle();
    assert_eq!(s.real.landings.get(), 0);
    assert_eq!(s.app.get_toast_text(), "This photo isn’t in the parent folder’s list.");
}

#[test]
fn ancestor_name_waits_for_discovery_before_starting_the_parent_walk() {
    let day = root().join("event/day");
    let s = Scene::new(&tree(), day.clone());
    s.app.set_scanning(true);
    s.click_name(&root());
    roll_open::poll_stay(&s.app, &s.real.opening, true);
    roll_open::first_tick(&s.app, &s.view.borrow(), true, Some(&day));
    s.app.set_scanning(false);
    s.app.set_opening_photo(true);
    for _ in 0..5 {
        s.tick();
        s.stage();
        assert!(roll_open::staying());
        assert!(s.reads.borrow().is_empty());
        assert!(roll_open::unshown_folder(false).is_none());
    }
    s.app.set_opening_photo(false);
    s.settle();
    s.landed(&day.join("p000002.jpg"), 10, 12);
    assert_eq!(s.reads.take(), [root()]);
}

#[test]
fn ancestor_name_during_discovery_yields_to_a_photo_or_view_change() {
    for change_view in [false, true] {
        let s = Scene::new(&tree(), root().join("event"));
        s.app.set_opening_photo(true);
        s.click_name(&root());
        if change_view { library(&s.app, true); } else { s.place.set(3); }
        s.tick();
        s.app.set_opening_photo(false);
        assert!(!roll_open::staying());
        assert!(s.reads.borrow().is_empty());
        assert_eq!(s.real.landings.get(), 0);
    }
}

#[test]
fn ancestor_name_does_not_survive_another_open_of_the_same_file() {
    let s = Scene::new(&tree(), root().join("event"));
    s.app.set_opening_photo(true);
    s.click_name(&root());
    s.scans.scan_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    s.app.set_opening_photo(false);
    s.settle();
    assert!(s.reads.borrow().is_empty());
    assert_eq!(s.real.landings.get(), 0);
}

#[test]
fn ancestor_name_yields_to_a_photo_change() {
    let t = Deep::new(&root(), 4, true);
    let s = Scene::new(&t, root().join("a"));
    s.click_name(&root());
    s.tick();
    s.place.set(3);
    t.open();
    s.settle();
    assert_eq!(s.real.landings.get(), 0);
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

/// Using Show all's ordinary first-photo fallback makes Previous land at rank 0.
#[test]
fn sibling_controls_land_at_opposite_ends_across_nested_folders() {
    for previous in [true, false] {
        let s = Scene::new(&tree(), root().with_file_name("another"));
        let stay = roll_open::Stay::new(&Shot { id: 0, jpg: Some(s.folder.join("p000002.jpg")),
            name: "p000002".into(), has_jpg: true, raw: None, has_raw: false, kind: SrcKind::Jpeg,
            cloud_placeholder: false, sniffed: None }, || true).unwrap();
        let stay = stay.at_sibling(previous, || panic!("not empty"));
        roll_open::ask_target(root(), Some(s.folder.clone()), Some(stay), Vec::new(), 0, false);
        s.settle();
        if previous {
            s.landed(&root().join("event/day/p000003.jpg"), 11, 12);
        } else {
            s.landed(&root().join("p000000.jpg"), 0, 12);
        }
    }
}

/// An empty sibling must not become a new empty view or substitute a farther sibling.
#[test]
fn sibling_controls_leave_an_empty_neighbour_in_place() {
    let t = Deep::with(&root(), 4, &[("", false, &[], false)], None);
    let s = Scene::new(&t, root().with_file_name("another"));
    let empty = Rc::new(Cell::new(false));
    let signal = empty.clone();
    let stay = roll_open::Stay::new(&Shot { id: 0, jpg: Some(s.folder.join("p000002.jpg")),
        name: "p000002".into(), has_jpg: true, raw: None, has_raw: false, kind: SrcKind::Jpeg,
        cloud_placeholder: false, sniffed: None }, || true).unwrap();
    roll_open::ask_target(root(), Some(s.folder.clone()), Some(stay.at_sibling(false, move || signal.set(true))),
        Vec::new(), 0, false);
    s.settle();
    assert!(empty.get());
    assert_eq!(s.real.landings.get(), 0);
}

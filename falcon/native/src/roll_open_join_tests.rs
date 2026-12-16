//! Publications and exits of a photo list opened before its walk ended.
use super::*;

fn early_group(per: usize) -> (ui::MainWindow, Rc<RefCell<RollView>>, Rc<Real>, Arc<Deep>, PathBuf) {
    let app = boot(1600.0, 900.0);
    app.set_roll_merge_by_time(false);
    let root = root();
    // The root's own photos are known before its one child's listing.
    let tree = Deep::with(&root, per, &[("", true, &["later"], false), ("later", true, &[], false)], Some("later"));
    let (view, real, memory) = real_rig(&app, &tree);
    let navigation = real.clone();
    app.on_navigate(move |direction| {
        let keys = navigation.window.borrow();
        let from = keys.iter().position(|&p| Some(p) == navigation.current.get()).unwrap();
        let step = crate::review_pin::next_photo(keys.len(), from, i64::from(direction), None);
        navigation.current.set(Some(keys[step.to]));
        navigation.opening.borrow_mut().navigate(keys[step.to]);
    });
    memory.land(&root, true, false, None);
    app.invoke_show_all_in_photo_view();
    app_ticks_until(&app, &view, &real, Some(&root), "first group landed", || real.current.get().is_some());
    assert_eq!(real.total(), per);
    (app, view, real, tree, root)
}

fn right(app: &ui::MainWindow, real: &Real) -> PhotoKey {
    crate::test_rig::key(app, slint::platform::Key::RightArrow);
    real.current.get().unwrap()
}

#[test]
fn a_terminal_publication_with_the_same_photos_reaches_the_engine_without_a_landing() {
    let (app, view, real, tree, root) = early_group(1);
    // Hold the walker's actual Finished at the boundary between listing and model publication.
    crate::roll_model::HOLD_WALK_END.set(true);
    tree.open();
    app_ticks_until(&app, &view, &real, Some(&root), "all members installed while walking", ||
        real.total() == 2 && crate::roll_model::HELD_WALK_END.get().is_some());
    let before = real.opening.borrow().held_list().unwrap();
    assert_eq!(before.progress, Progress::Walking);
    let landings = real.landings.get();
    view.borrow().session.as_ref().unwrap().model.release_walk_end();
    app_ticks_until(&app, &view, &real, Some(&root), "progress publication", ||
        latest(&view).is_some_and(|s| s.progress == Progress::Finished));
    let last = latest(&view).unwrap();
    assert!(Arc::ptr_eq(&last.order.photos, &before.order.photos));
    let end = Instant::now() + Duration::from_secs(2);
    while roll_open::pending() && Instant::now() < end { app_tick(&app, &view, &real, Some(&root)); }
    assert_eq!(real.opening.borrow().held_list().unwrap().progress, Progress::Finished);
    assert_eq!(real.landings.get(), landings, "progress alone does not replace the window");
    assert!(!roll_open::pending());
}

#[test]
fn a_single_right_step_reaches_the_folder_added_after_one_installed_photo() {
    let (app, view, real, tree, root) = early_group(1);
    tree.open();
    app_ticks_until(&app, &view, &real, Some(&root), "counter grew", || real.total() == 2);
    let next = right(&app, &real);
    assert_eq!(place(&latest(&view).unwrap(), next), ("later".into(), 0));
}

#[test]
fn a_right_step_before_polling_a_growing_window_keeps_the_chosen_photo() {
    let (app, view, real, tree, root) = early_group(2);
    tree.open();
    // Advance the roll only. Queue the worker hand-over, step, then poll it in this frame.
    ticks_until(&app, &view, Some(&root), "later group delivered", ||
        latest(&view).is_some_and(|s| s.progress == Progress::Finished));
    let old = real.current.get().unwrap();
    view.borrow_mut().follow_parked_order(&app, &mut real.opening.borrow_mut(), old);
    let selected = right(&app, &real);
    assert_ne!(selected, old);
    app_ticks_until(&app, &view, &real, Some(&root), "larger window accepted", || real.total() == 4);
    assert_eq!(real.current.get(), Some(selected));
    let next = right(&app, &real);
    assert_eq!(place(&latest(&view).unwrap(), next), ("later".into(), 0));
}

#[test]
fn a_library_visit_during_the_walk_keeps_the_photo_list_following() {
    let (app, view, real, tree, root) = early_group(1);
    let first = real.current.get();
    app.invoke_toolbar_action("library".into(), 0., 0.);
    app_tick(&app, &view, &real, Some(&root));
    assert!(app.get_library_mounted());
    tree.open();
    let end = Instant::now() + Duration::from_secs(10);
    while !view.borrow().shown_snapshot().is_some_and(|s| s.progress == Progress::Finished && s.order.photos.len() == 2) {
        app_tick(&app, &view, &real, Some(&root));
        assert!(Instant::now() < end);
    }
    app.invoke_show_photo_view();
    let end = Instant::now() + Duration::from_secs(2);
    while (real.total() < 2 || roll_open::pending()) && Instant::now() < end {
        app_tick(&app, &view, &real, Some(&root));
    }
    assert_eq!(real.total(), 2);
    assert_eq!(real.current.get(), first);
    assert_eq!(place(&latest(&view).unwrap(), right(&app, &real)), ("later".into(), 0));
    assert!(!roll_open::pending());
}

#[test]
fn leaving_a_joining_list_releases_its_tick_reason() {
    // Each case starts with a landed list whose child cannot have arrived.
    for exit in 0..3 {
        let (app, view, real, tree, root) = early_group(1);
        assert!(roll_open::pending());
        match exit {
            0 => crate::library_open::close(), // explicit ordinary open closes the session
            1 => {
                // A fresh tile open, even at the same path, owns a new engine session.
                let snapshot = latest(&view).unwrap();
                assert!(crate::library_open::open_at_rank(snapshot, 0).unwrap());
            }
            _ => {
                // A fresh walk with exactly the old spelling has different row identities.
                view.borrow_mut().leave(&app);
                app_tick(&app, &view, &real, Some(&root));
            }
        }
        let end = Instant::now() + Duration::from_secs(2);
        while roll_open::pending() && Instant::now() < end { app_tick(&app, &view, &real, Some(&root)); }
        assert!(!roll_open::pending(), "the abandoned list still requests full rate for exit {exit}");
        tree.open();
    }
}

#[test]
fn a_filter_that_removes_the_current_photo_releases_its_tick_without_moving_it() {
    let app = boot(1600.0, 900.0);
    app.set_roll_merge_by_time(false);
    let root = root();
    let tree = Deep::with(&root, 2, &[("", false, &["hidden", "later"], false),
        ("hidden", true, &[], false), ("later", false, &["b"], false), ("later/b", true, &[], false)], Some("later/b"));
    let (view, real, memory) = real_rig(&app, &tree);
    front_page(&app, &memory, &root);
    app.invoke_show_all_in_photo_view();
    app_ticks_until(&app, &view, &real, Some(&root), "hidden folder landed", || real.current.get().is_some());
    let shown = real.current.get().unwrap();
    assert_eq!(place(&latest(&view).unwrap(), shown).0, "hidden");
    app.set_roll_hide_helpers(true);
    tree.open();
    let end = Instant::now() + Duration::from_secs(3);
    while roll_open::pending() && Instant::now() < end { app_tick(&app, &view, &real, Some(&root)); }
    assert!(!roll_open::pending());
    assert_eq!(real.current.get(), Some(shown));
}

#[test]
fn explicitly_showing_the_library_cancels_an_undecided_unshown_open() {
    let app = boot(1600.0, 900.0);
    app.set_roll_folder_sort_method(SortMethod::Taken.as_i32());
    let root = root();
    let tree = Deep::new(&root, 2, true);
    let (view, real, memory) = real_rig(&app, &tree);
    front_page(&app, &memory, &root);
    app.invoke_show_all_in_photo_view();
    app_tick(&app, &view, &real, Some(&root));
    assert!(roll_open::pending());
    app.invoke_toolbar_action("library".into(), 0., 0.);
    app_tick(&app, &view, &real, Some(&root));
    assert!(!roll_open::pending());
    assert!(app.get_library_mounted() && !real.opening.borrow().active());
    tree.open();
}

//! Review 103, findings 1 and 7: the decision uses the displayed cut and waits only for facts that can change rank zero.
//! The Folders panel's row invokes `show-all-in-photo-view`; the real opening engine takes its request.

use super::*;
use crate::roll_model::{FolderOrderMethod, PlacementFolder};

fn shown_until(
    app: &ui::MainWindow,
    view: &Rc<RefCell<RollView>>,
    real: &Real,
    root: &Path,
    ready: impl Fn(&RollSnapshot) -> bool,
) -> Arc<RollSnapshot> {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        app_tick(app, view, real, Some(root));
        if let Some(snap) = view.borrow().shown_snapshot().filter(|s| ready(s)) {
            return snap;
        }
        assert!(Instant::now() < end, "the requested list never showed");
        std::thread::yield_now();
    }
}

fn finish_timeline_open(
    app: &ui::MainWindow,
    view: &Rc<RefCell<RollView>>,
    real: &Real,
    root: &Path,
    expected: PhotoKey,
) {
    assert!(
        real.opening.borrow().active() || real.landings.get() != 0,
        "a settled Timeline must ask the engine to open rank zero"
    );
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        app_tick(app, view, real, Some(root));
        assert_eq!(
            app.get_library_mounted(),
            real.landings.get() == 0,
            "the Library stays up until the first photo lands"
        );
        if real.landings.get() != 0 && !roll_open::pending() {
            break;
        }
        assert!(Instant::now() < end, "the Timeline open never finished");
        std::thread::yield_now();
    }
    for _ in 0..4 {
        app_tick(app, view, real, Some(root));
        no_library(app, "after the Timeline open");
    }
    assert_eq!(real.current.get(), Some(expected));
    assert_eq!(real.landings.get(), 1);
    assert!(!roll_open::pending());
}

/// Falsifier: look for rank zero in a Folder slice before checking the displayed cut.
#[test]
fn show_all_from_every_settled_timeline_level_opens_its_first_photo_once() {
    for (level, cut) in [
        TimelineLevel::AllPhotos,
        TimelineLevel::Days,
        TimelineLevel::Months,
        TimelineLevel::Years,
    ].into_iter().enumerate() {
        for method in [SortMethod::Taken, SortMethod::Modified, SortMethod::Created] {
            for descending in [false, true] {
                let app = boot(1600.0, 900.0);
                let root = root();
                let tree = Deep::with(&root, 2, &[
                    ("", true, &["a"], false),
                    ("a", true, &[], false),
                ], None);
                let (view, real, memory) = real_rig(&app, &tree);
                memory.land(&root, true, false, None);
                RollView::wire_timeline(&app, &view);
                library(&app, true);
                app.set_roll_timeline_sort_method(method.as_i32());
                app.set_roll_timeline_sort_desc(descending);
                app.invoke_roll_pick_timeline(true);
                app.invoke_roll_pick_level(level as i32);

                let correct_order = |s: &RollSnapshot| {
                    s.cut == Cut::Timeline(cut)
                        && s.progress == Progress::Finished
                        && s.order.photos.len() == 4
                        && s.order.timeline.as_ref().is_some_and(|index| index.sort() == (method, descending))
                };
                let walked = shown_until(&app, &view, &real, &root, correct_order);
                if method == SortMethod::Taken {
                    date_all(&view, &walked, "a");
                    let placements = walked.folders.keys().copied()
                        .map(|folder| PlacementFolder { folder, ..Default::default() }).collect();
                    view.borrow().session.as_ref().unwrap().model.placements(placements);
                }
                let settled = shown_until(&app, &view, &real, &root,
                    |s| correct_order(s) && s.date_progress.complete);
                assert!(settled.order.slices.is_empty());

                app.invoke_show_all_in_photo_view();
                app_tick(&app, &view, &real, Some(&root));
                finish_timeline_open(&app, &view, &real, &root, settled.order.photos[0]);
            }
        }
    }
}

/// Falsifiers: treat the end of the walk as the whole decision, or require a Folder slice in a Timeline.
#[test]
fn show_all_from_cold_timeline_waits_for_the_late_date_that_puts_a_new_photo_first() {
    let app = boot(1600.0, 900.0);
    let root = root();
    let tree = Deep::with(&root, 2, &[("", true, &[], false)], None);
    let (view, real, memory) = real_rig(&app, &tree);
    memory.land(&root, true, false, None);
    RollView::wire_timeline(&app, &view);
    library(&app, true);
    app.set_roll_timeline_sort_method(SortMethod::Taken.as_i32());
    app.invoke_roll_pick_timeline(true);
    app.invoke_roll_pick_level(1);
    let is_days = |s: &RollSnapshot| {
        s.cut == Cut::Timeline(TimelineLevel::Days)
            && s.progress == Progress::Finished
            && s.order.photos.len() == 2
    };
    let walked = shown_until(&app, &view, &real, &root, is_days);
    let (provisional, late) = (walked.order.photos[0], walked.order.photos[1]);
    {
        let held = view.borrow();
        let model = &held.session.as_ref().unwrap().model;
        model.dates(vec![(provisional, DateSlot::Known(1_700_000_000), 1)]);
        model.placements(vec![PlacementFolder {
            folder: late.folder,
            estimates: vec![(late.row, 1_800_000_000, false)],
            ..Default::default()
        }]);
    }
    let incomplete = shown_until(&app, &view, &real, &root,
        |s| is_days(s) && s.date_progress.unread == 1 && s.order.photos[0] == provisional);
    assert!(!incomplete.date_progress.complete);

    app.invoke_show_all_in_photo_view();
    for _ in 0..4 {
        app_tick(&app, &view, &real, Some(&root));
        assert!(app.get_library_mounted() && roll_open::pending());
        assert!(!real.opening.borrow().active());
    }
    view.borrow().session.as_ref().unwrap().model.dates(vec![(late, DateSlot::Known(1_600_000_000), 1)]);
    let settled = shown_until(&app, &view, &real, &root, |s| is_days(s) && s.date_progress.complete);
    assert_eq!(settled.order.photos[0], late);
    finish_timeline_open(&app, &view, &real, &root, late);
}

/// Falsifier: require every capture date after terminal progress, including in later runs.
#[test]
fn root_by_name_opens_while_child_dates_still_settle_both_folder_orders() {
    for (order, descending, earliest) in [
        (FolderOrderMethod::Earliest, false, "b"),
        (FolderOrderMethod::Latest, true, "a"),
    ] {
        let app = boot(1600.0, 900.0);
        let root = root();
        let tree = Deep::with(&root, 2, &[
            ("", true, &["a", "b"], false),
            ("a", true, &[], false),
            ("b", true, &[], false),
        ], None);
        let (view, real, memory) = real_rig(&app, &tree);
        memory.land(&root, true, false, None);
        app.set_roll_folder_sort_method(SortMethod::Name.as_i32());
        app.set_roll_merge_by_time(false);
        app.set_roll_folder_order_method(order.as_i32());
        app.set_roll_folder_order_desc(descending);
        library(&app, true);

        let walked = shown_until(&app, &view, &real, &root, |s| {
            s.progress == Progress::Finished
                && s.cut == Cut::Folder
                && s.order.photos.len() == 6
                && s.folder_order.method == order
                && s.folder_order.descending == descending
        });
        let root_dates = walked.order.photos.iter().filter(|p| p.folder == 0)
            .map(|&p| (p, DateSlot::Known(1_700_000_000 + i64::from(p.row)), 1)).collect();
        view.borrow().session.as_ref().unwrap().model.dates(root_dates);
        let cold = shown_until(&app, &view, &real, &root,
            |s| s.progress == Progress::Finished && s.date_progress.unread == 4);
        let first = cold.order.photos[0];
        assert_eq!((first.folder, first.row), (0, 0));
        assert!(!cold.order.slices.iter().find(|slice| slice.ranks.contains(&0)).unwrap().merged);

        app.invoke_show_all_in_photo_view();
        app_tick(&app, &view, &real, Some(&root));
        assert!(real.opening.borrow().active(), "unread child dates cannot change the root's first name");
        let end = Instant::now() + Duration::from_secs(20);
        while real.landings.get() == 0 {
            app_tick(&app, &view, &real, Some(&root));
            assert!(Instant::now() < end, "the root photo never landed");
            std::thread::yield_now();
        }
        no_library(&app, "after the root photo lands");
        assert_eq!(real.current.get(), Some(first));
        assert!(roll_open::pending(), "the final order still needs the child dates");
        assert_eq!(crate::library_open::held_list().unwrap().date_progress.unread, 4);

        date_all(&view, &cold, earliest);
        app_ticks_until(&app, &view, &real, Some(&root), "the rest of the date-ordered list joined", || {
            !roll_open::pending()
        });
        let held = crate::library_open::held_list().unwrap();
        assert!(held.list_final());
        assert_eq!(held.order.photos[0], first);
        assert_eq!(place(&held, held.order.photos[2]).0, "b");
        assert_eq!(real.current.get(), Some(first));
        assert_eq!(real.total(), 6);
    }
}

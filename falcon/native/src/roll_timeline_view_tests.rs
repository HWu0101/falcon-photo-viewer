use super::*;
use std::cell::RefCell;

#[test]
fn timeline_file_sort_hides_the_active_date_line_and_a_return_restores_it() {
    use crate::support::SortMethod;
    let app = boot(1000.0, 700.0);
    let tree = Tree::new(vec![0.to_string()], 10, None);
    let (view, _) = open::wired(&app, &tree, 1);
    RollView::wire_timeline(&app, &view);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 10, true);
    let counts = crate::roll_thumbs::DateWork { active: true, reads: 1 };
    view.borrow_mut().session.as_mut().unwrap().dates.accept(counts, Instant::now());
    app.invoke_roll_pick_timeline(true);
    for method in [SortMethod::Taken, SortMethod::Modified, SortMethod::Created, SortMethod::Taken] {
        app.set_roll_timeline_sort_method(method.as_i32());
        await_shown(&app, &view, |s| s.order.timeline.as_ref().is_some_and(|index| index.sort().0 == method));
        assert_eq!(app.get_roll_date_progress_on(), method == SortMethod::Taken);
        assert_eq!(app.get_roll_date_progress_text().is_empty(), method != SortMethod::Taken);
        assert_eq!(app.get_roll_folder_sort_method(), SortMethod::Name.as_i32());
    }
}

fn await_shown(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, ready: impl Fn(&RollSnapshot) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        view.borrow_mut().frame(app, Some(Path::new("R")));
        if view.borrow().session.as_ref().and_then(|s| s.shown.as_deref()).is_some_and(&ready) { return; }
        assert!(Instant::now() < end, "the requested picture never arrived");
        std::thread::yield_now();
    }
}

fn rows(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>) -> Vec<PhotoKey> {
    let snap = open::shown(view);
    let top = view.borrow().pos(app) - TOP_PAD;
    snap.layout.rows_in(top..top + f64::from(app.get_roll_view_h())).into_iter()
        .flat_map(|row| snap.order.photos[row.ranks].to_vec()).collect()
}

/// Falsifiers: take the latest worker cut unconditionally, overwrite the held photo during an
/// intermediate frame, restore by rank, accept an out-of-range level, or send Enter to Folder's order.
#[test]
fn timeline_picks_hold_the_displayed_photo_across_publication_and_back() {
    let app = boot(1000.0, 700.0);
    let tree = Tree::new(vec!["a".into(), "b".into()], 250, None);
    let (view, opened) = open::wired(&app, &tree, 1);
    RollView::wire_timeline(&app, &view);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 500, true);
    let snap = open::shown(&view);
    // Each folder contains alternating days, so a switch actually changes rows and ranks.
    let dates = snap.order.photos.iter().enumerate().map(|(i, &p)|
        (p, DateSlot::Known((i % 2 * 86_400 + i) as i64), 0)).collect();
    view.borrow().session.as_ref().unwrap().model.dates(dates);
    await_shown(&app, &view, |s| s.revision > snap.revision && s.folders.values().all(|n|
        (0..n.record.len()).all(|i| n.record.date(i) != DateSlot::Unread)));
    app.invoke_roll_seek(0.48);
    view.borrow_mut().frame(&app, Some(Path::new("R")));
    let folder_rows = rows(&app, &view);
    let (photo, offset) = first_in_view(&app, &mut view.borrow_mut());
    let pos = view.borrow().pos(&app);
    let folder = open::shown(&view);
    app.invoke_roll_pick_timeline(true);
    assert!(app.get_roll_timeline());
    assert_eq!(open::shown(&view).cut, Cut::Folder, "the old picture is still displayed");
    app.invoke_roll_pick_timeline(false);
    await_shown(&app, &view, |s| s.revision > folder.revision && s.cut == Cut::Folder);
    assert_eq!(rows(&app, &view), folder_rows);
    app.invoke_roll_pick_timeline(true);
    await_shown(&app, &view, |s| s.cut == Cut::Timeline(TimelineLevel::AllPhotos));
    assert_ne!(rows(&app, &view), folder_rows);
    assert_eq!(held_offset(&app, &mut view.borrow_mut(), photo), offset);
    app.invoke_roll_pick_level(1);
    await_shown(&app, &view, |s| s.cut == Cut::Timeline(TimelineLevel::Days));
    assert_eq!(held_offset(&app, &mut view.borrow_mut(), photo), offset);
    for unavailable in [-1, 4] {
        app.invoke_roll_pick_level(unavailable);
        assert_eq!(app.get_roll_timeline_level(), 1);
        assert_eq!(view.borrow().session.as_ref().unwrap().requested, Cut::Timeline(TimelineLevel::Days));
    }
    app.invoke_roll_pick_timeline(false);
    await_shown(&app, &view, |s| s.cut == Cut::Folder);
    assert_eq!(view.borrow().pos(&app), pos);
    assert_eq!(rows(&app, &view), folder_rows);
    assert_eq!(held_offset(&app, &mut view.borrow_mut(), photo), offset);

    app.invoke_roll_pick_timeline(true);
    await_shown(&app, &view, |s| s.cut == Cut::Timeline(TimelineLevel::Days));
    let days = open::shown(&view);
    let second_day = days.order.timeline.as_ref().unwrap().days.groups[1].ranks.start;
    view.borrow_mut().session.as_mut().unwrap().current = Current::Photo(days.order.photos[second_day - 1]);
    for (key, rank) in [(1, second_day), (0, second_day - 1), (1, second_day)] {
        app.invoke_roll_key(key);
        assert_eq!(view.borrow().session.as_ref().unwrap().current.rank(&days), Some(rank));
    }
    app.invoke_roll_key(6);
    assert_eq!(opened.borrow().len(), 1);
    let opened = opened.borrow();
    assert!(Arc::ptr_eq(&opened[0].0, &days));
    assert_eq!(opened[0].1, second_day);
}

#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
fn cards_fixture(width: f32) -> (ui::MainWindow, Rc<RefCell<RollView>>, Rc<RefCell<Vec<(Arc<RollSnapshot>, usize)>>>) {
    let app = boot(width, 800.0);
    let (view, opened) = open::wired(&app, &Tree::new(vec!["a".into()], 108, None), 1);
    RollView::wire_timeline(&app, &view);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 108, true);
    let snap = open::shown(&view);
    let dates = snap.order.photos.iter().enumerate().map(|(i, &p)| {
        let year = 2024 + i / 36;
        let month = i / 3 % 12 + 1;
        let second = i % 3;
        (p, DateSlot::Known(crate::support::exif_datetime_epoch(&format!("{year}:{month:02}:01 00:00:{second:02}")).unwrap()), 0)
    }).collect();
    let mut marks = std::collections::BTreeMap::<u32, Vec<(u32, u8)>>::new();
    for (i, &p) in snap.order.photos.iter().enumerate() {
        marks.entry(p.folder).or_default().push((p.row, if i % 3 == 2 { 8 } else { 0 }));
    }
    {
        let roll = view.borrow();
        let model = &roll.session.as_ref().unwrap().model;
        model.dates(dates);
        for (folder, rows) in marks { model.marks(folder, rows); }
    }
    await_shown(&app, &view, |s| s.revision > snap.revision && s.folders.values().all(|n|
        (0..n.record.len()).all(|i| n.record.date(i) != DateSlot::Unread)));
    app.invoke_roll_pick_timeline(true);
    await_shown(&app, &view, |s| s.cut == Cut::Timeline(TimelineLevel::AllPhotos));
    (app, view, opened)
}

/// Falsifiers: step by photo ranks, ignore the seam at a year boundary, pick a
/// chronological photo instead of a cover, or use the photo count for Home/End.
#[test]
fn timeline_card_keys_cross_rows_year_headings_and_ends() {
    let (app, view, _) = cards_fixture(1280.0);
    assert_eq!(app.get_roll_levels_ready(), 4);
    for (level, cases) in [
        (2, vec![(0, 0, 0), (0, 2, 0), (0, 1, 1), (2, 1, 3), (3, 0, 2),
            (9, 3, 12), (10, 3, 13), (11, 3, 14), (12, 2, 9), (13, 2, 10),
            (14, 2, 11), (35, 3, 35), (35, 1, 35), (20, 4, 0), (0, 5, 35)]),
        (3, vec![(0, 0, 0), (0, 2, 0), (0, 1, 1), (0, 3, 2), (1, 2, 1), (2, 2, 0),
            (2, 3, 2), (2, 1, 2), (2, 4, 0), (0, 5, 2)]),
    ] {
        app.invoke_roll_pick_level(level);
        await_shown(&app, &view, |s| s.cut == Cut::Timeline(if level == 2 { TimelineLevel::Months } else { TimelineLevel::Years }));
        let snap = open::shown(&view);
        for (from, key, to) in cases {
            let start = snap.photo_for_item(from).unwrap();
            view.borrow_mut().session.as_mut().unwrap().current = Current::Photo(start);
            app.invoke_roll_key(key);
            let photo = view.borrow().session.as_ref().unwrap().current.photo(&snap).unwrap();
            assert_eq!(snap.item_for(photo), Some(to), "level{level}, item{from}, key{key}");
            if from != to { assert_eq!(photo, snap.card_groups().unwrap().groups[to].covers[0]); }
        }
    }
}

/// Falsifiers: let a card reach the photo opener, use its cover as the drill
/// anchor, keep the old offset, or treat release on another card as a click.
#[test]
fn timeline_card_click_and_enter_go_down_at_the_first_photo() {
    let (app, view, opened) = cards_fixture(1920.0);
    app.invoke_roll_pick_level(3);
    await_shown(&app, &view, |s| s.cut == Cut::Timeline(TimelineLevel::Years));
    let years = open::shown(&view);
    let card = years.layout.tile_rect(1).unwrap();
    let y = card.y + TOP_PAD - view.borrow().pos(&app) + 2.0;
    app.invoke_roll_tile_pointer(true, (card.x + 2.0) as f32, y as f32, true);
    app.invoke_roll_tile_pointer(false, (card.x - 2.0) as f32, y as f32, true);
    assert_eq!(app.get_roll_timeline_level(), 3);
    app.invoke_roll_tile_pointer(true, (card.x + 2.0) as f32, y as f32, true);
    // Its first photo changes while the pointer is held: it is still the same year card.
    let old_first = years.photo_for_item(1).unwrap();
    {
        let roll = view.borrow();
        let model = &roll.session.as_ref().unwrap().model;
        model.dates(vec![(old_first,
            DateSlot::Known(crate::support::exif_datetime_epoch("2025:01:01 00:00:03").unwrap()), 0)]);
        // A cut transition releases changed dates into the order, without replacing
        // the displayed Years picture by another level while the pointer is held.
        model.cut(Cut::Timeline(TimelineLevel::AllPhotos));
        model.cut(years.cut);
    }
    await_shown(&app, &view, |s| s.cut == years.cut && s.revision > years.revision
        && s.photo_for_item(1) != Some(old_first));
    let first = open::shown(&view).photo_for_item(1).unwrap();
    // The previously displayed card also wins over a Folder request not yet displayed.
    app.invoke_roll_pick_timeline(false);
    assert!(!app.get_roll_timeline());
    app.invoke_roll_tile_pointer(false, (card.x + 2.0) as f32, y as f32, true);
    assert!(app.get_roll_timeline());
    assert_eq!(app.get_roll_timeline_level(), 2);
    assert!(opened.borrow().is_empty());
    await_shown(&app, &view, |s| s.cut == Cut::Timeline(TimelineLevel::Months));
    let months = open::shown(&view);
    assert_eq!(view.borrow().session.as_ref().unwrap().anchor.unwrap().photo, first);
    assert_eq!(months.photo_rect(first).unwrap().y + TOP_PAD - view.borrow().pos(&app), 0.0);
    let month = months.item_for(first).unwrap() + 1;
    let group = &months.card_groups().unwrap().groups[month];
    assert_ne!(group.covers[0], months.photo_for_item(month).unwrap());
    view.borrow_mut().session.as_mut().unwrap().current = Current::Photo(group.covers[0]);
    let first = months.photo_for_item(month).unwrap();
    app.invoke_roll_key(6);
    assert_eq!(app.get_roll_timeline_level(), 1);
    await_shown(&app, &view, |s| s.cut == Cut::Timeline(TimelineLevel::Days));
    let days = open::shown(&view);
    assert_eq!(view.borrow().session.as_ref().unwrap().anchor.unwrap().photo, first);
    assert_eq!(days.photo_rect(first).unwrap().y + TOP_PAD - view.borrow().pos(&app), 0.0);
    assert!(opened.borrow().is_empty());
}

/// Falsifiers: replace a retained photo with its cover/first photo on entering a
/// card, discard its offset at a clamped intermediate level, or retain it after
/// the person has scrolled its card out of view.
#[test]
fn timeline_card_switches_keep_the_photo_and_scrolling_replaces_it() {
    let (app, view, _) = cards_fixture(1280.0);
    let all = open::shown(&view);
    let photo = all.order.photos[55];
    let rect = all.photo_rect(photo).unwrap();
    {
        let mut roll = view.borrow_mut();
        let total = TOP_PAD + all.layout.height() + END_PAD;
        let y = roll.scroll.place(rect.y + TOP_PAD - 123.0, total, f64::from(app.get_roll_view_h()));
        app.set_roll_band_y(y);
        roll.session.as_mut().unwrap().current = Current::Photo(photo);
    }
    view.borrow_mut().frame(&app, Some(Path::new("R")));
    for level in [2, 3, 2, 0] {
        app.invoke_roll_pick_level(level);
        let cut = Cut::Timeline(match level { 2 => TimelineLevel::Months, 3 => TimelineLevel::Years, _ => TimelineLevel::AllPhotos });
        await_shown(&app, &view, |s| s.cut == cut);
        assert_eq!(view.borrow().session.as_ref().unwrap().anchor.unwrap().photo, photo);
    }
    assert_eq!(all.photo_rect(photo).unwrap().y + TOP_PAD - view.borrow().pos(&app), 123.0);
    app.invoke_roll_pick_level(2);
    await_shown(&app, &view, |s| s.cut == Cut::Timeline(TimelineLevel::Months));
    app.invoke_roll_seek(1.0);
    view.borrow_mut().frame(&app, Some(Path::new("R")));
    let snap = open::shown(&view);
    let anchor = view.borrow().session.as_ref().unwrap().anchor.unwrap();
    assert_ne!(anchor.photo, photo);
    assert_eq!(Some(anchor.photo), snap.photo_for_item(snap.item_for(anchor.photo).unwrap()));
}

/// Falsifier: initialize the requested side from the first Folder publication instead of the pick.
#[test]
fn timeline_picks_before_first_snapshot_survive_and_a_later_folder_pick_wins() {
    for timeline in [true, false] {
        let app = boot(1000.0, 700.0);
        let view = Rc::new(RefCell::new(view_over(&app, &Tree::new(vec!["a".into()], 20, None))));
        RollView::wire_timeline(&app, &view);
        library(&app, true);
        app.invoke_roll_pick_timeline(true);
        app.invoke_roll_pick_level(1);
        if !timeline { app.invoke_roll_pick_timeline(false); }
        let expected = if timeline { Cut::Timeline(TimelineLevel::Days) } else { Cut::Folder };
        await_shown(&app, &view, |s| s.cut == expected && s.order.photos.len() == 20);
        assert_eq!(app.get_roll_timeline(), timeline);
        view.borrow_mut().leave(&app);
        assert!(!app.get_roll_timeline());
        assert_eq!(app.get_roll_timeline_level(), 1);
    }
}

/// Falsifier: drop the pointer coordinates or let the first tile replace the pointed anchor.
#[test]
fn timeline_wheel_resize_holds_the_pointed_photos_screen_offset() {
    let app = boot(1000.0, 700.0);
    let view = Rc::new(RefCell::new(view_over(&app, &Tree::new(vec!["a".into()], 800, None))));
    let roll = view.clone();
    crate::inspection::wire_roll_size(&app, &Rc::new(Cell::new(Instant::now())), view.borrow().sizes.clone(), move |app, x, y| {
        roll.borrow_mut().hold_photo(app, Some((x.into(), y.into())));
    });
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 800, true);
    app.invoke_roll_seek(0.45);
    view.borrow_mut().frame(&app, Some(Path::new("R")));
    let snap = open::shown(&view);
    let top = view.borrow().pos(&app) - TOP_PAD;
    let row = snap.layout.rows_in(top..top + 600.0)[3].clone();
    let rank = row.ranks.end - 1;
    let photo = snap.order.photos[rank];
    let tile = snap.layout.tile_rect(rank).unwrap();
    let x = tile.x + tile.w * 0.5;
    let y = tile.y + tile.h * 0.5;
    let (wx, wy) = open::in_window(&app, &view, x, y);
    open::mouse(&app, wx, wy, None);
    open::hold(&app, slint::platform::Key::Control, true);
    use i_slint_core::{input::{MouseEvent, TouchPhase}, lengths::LogicalPoint};
    i_slint_core::window::WindowInner::from_pub(app.window()).process_mouse_input(MouseEvent::Wheel {
        position: LogicalPoint::new(wx, wy), delta_x: 0.0, delta_y: 120.0, phase: TouchPhase::Cancelled,
    });
    open::hold(&app, slint::platform::Key::Control, false);
    await_shown(&app, &view, |s| s.layout.tile_rect(rank).unwrap().w != tile.w);
    assert_eq!(view.borrow().session.as_ref().unwrap().anchor.unwrap().photo, photo);
    let offset = held_offset(&app, &mut view.borrow_mut(), photo);
    // The repositioned scroll band is a Slint f32 length.
    assert!((offset - (tile.y - top)).abs() < 1.0 / 128.0, "the pointed photo stayed at {offset}");
}

/// The top edge of element `id` below the roll's top edge (app px).
fn top_in_roll(app: &ui::MainWindow, id: &str) -> f64 {
    let at = |id: &str| E::find_by_element_id(app, id).next().unwrap_or_else(|| panic!("{id} is shown")).absolute_position().y;
    f64::from(at(id) - at("MainWindow::rollstage"))
}

/// Frames until the window is `w` wide, the levels stand where that width puts them and the roll's band holds the shown
/// layout with its room after the last row.
fn resized(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, w: f32, above: bool) {
    app.window().set_size(slint::LogicalSize::new(w, 800.0));
    flush();
    let room = END_PAD + if above { LEVELS_REACH } else { 0.0 };
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        view.borrow_mut().frame(app, Some(Path::new("R")));
        flush();
        let snap = open::shown(view);
        let total = TOP_PAD + snap.layout.height() + room;
        if app.get_roll_levels_above() == above && f64::from(app.get_roll_band_h()) == total && f64::from(app.get_roll_view_w()) == f64::from(w) {
            return;
        }
        assert!(Instant::now() < end, "{w} px: never settled");
        std::thread::yield_now();
    }
}

/// THE ROLL'S END WHILE THE LEVELS STAND ABOVE (30 November 2026, library_narrow_bar_tests.rs; the main session for the
/// owner: "while the levels stand above, the roll's room after its last row grows by the upper bar's height plus its gap
/// (54 px), so the last row ends 18 px above the upper bar"). In a 560 px window in Timeline the roll keeps 82 + 54 px
/// after its last row: scrolled to its end, the last row's lower edge stands 18 px above the upper bar's top; in a wide
/// window 82 px, 18 px above the bar, as before. A resize across the boundary in the middle of the roll keeps the first
/// photo in view where it was: the room changes, the roll does not jump.
///
/// FALSIFIER (roll_view.rs): `END_PAD` for `end_pad(app)` where `frame` forms `total` (the last row under the upper bar).
#[test]
fn timeline_at_the_rolls_end_the_last_row_stands_18_px_above_the_upper_bar() {
    let (app, view, _) = cards_fixture(560.0);
    for (w, above) in [(560.0f32, true), (1280.0, false), (560.0, true)] {
        resized(&app, &view, w, above);
        app.invoke_roll_seek(1.0);
        for _ in 0..2 {
            view.borrow_mut().frame(&app, Some(Path::new("R")));
            flush();
        }
        let snap = open::shown(&view);
        let (pos, visible) = (view.borrow().pos(&app), f64::from(app.get_roll_view_h()));
        let total = TOP_PAD + snap.layout.height() + END_PAD + if above { LEVELS_REACH } else { 0.0 };
        assert!(total > visible + 136.0, "{w} px: the roll is taller than the view");
        assert_eq!(pos, total - visible, "{w} px: the end of the scroll");
        let row_end = TOP_PAD + snap.layout.height() - pos;
        let bar_top = top_in_roll(&app, if above { "RollStage::levelsbar" } else { "RollStage::bottombar" });
        assert!((bar_top - row_end - 18.0).abs() < 1e-3, "{w} px: the last row ends 18 px above the {} bar (row {row_end}, bar {bar_top})", if above { "upper" } else { "main" });
    }
    // The middle of the roll: across the boundary and back, the first photo in view stays where it was.
    app.invoke_roll_seek(0.4);
    view.borrow_mut().frame(&app, Some(Path::new("R")));
    flush();
    view.borrow_mut().frame(&app, Some(Path::new("R")));
    for (w, above) in [(700.0f32, false), (560.0, true)] {
        let (photo, y) = super::first_in_view(&app, &mut view.borrow_mut());
        resized(&app, &view, w, above);
        let y2 = super::held_offset(&app, &mut view.borrow_mut(), photo);
        assert!((y2 - y).abs() < 0.5, "{w} px: the photo first in view stays where it was ({y} then {y2})");
    }
}

/// END IN THE NARROW ROLL (library_narrow_bar_tests.rs): pressed at the roll's top in a 560 px window in Timeline, the
/// outline goes to the last photo and the roll moves just enough to show it wholly above the upper bar (the roll's room
/// after its last row, `roll_view::end_pad`), which is the end of the scroll.
///
/// FALSIFIER (roll_view.rs, `moved_to`): `END_PAD` for `end` in its call of `roll_keys::just_enough` (End stops 54 px
/// short, the last row under the upper bar).
#[test]
fn timeline_end_in_a_narrow_window_shows_the_last_row_above_the_upper_bar() {
    let (app, view, _) = cards_fixture(560.0);
    resized(&app, &view, 560.0, true);
    app.invoke_roll_seek(0.0);
    view.borrow_mut().frame(&app, Some(Path::new("R")));
    flush();
    app.invoke_roll_key(5);
    view.borrow_mut().frame(&app, Some(Path::new("R")));
    flush();
    let snap = open::shown(&view);
    let total = TOP_PAD + snap.layout.height() + END_PAD + LEVELS_REACH;
    assert_eq!(view.borrow().pos(&app), total - f64::from(app.get_roll_view_h()), "End: the last row 18 px above the upper bar");
}

/// THE FLAG OF THE SOFT TOP EDGE (LB7 C; library_glass_tests.rs, `the_soft_top_edge_shows_only_while_the_roll_is_scrolled`):
/// Rust raises the window's `roll-scrolled` from the roll's place in each frame, true while the roll stands below its very
/// top (its position above 0), false at the top.
///
/// FALSIFIER (roll_view.rs): `pos > 1.0` for `pos > 0.0` (a scroll of less than a pixel left without the edge).
#[test]
fn timeline_the_soft_edges_flag_follows_the_rolls_place() {
    let (app, view, _) = cards_fixture(1280.0);
    let at = |f: f32| {
        app.invoke_roll_seek(f);
        view.borrow_mut().frame(&app, Some(Path::new("R")));
        flush();
        view.borrow_mut().frame(&app, Some(Path::new("R")));
        flush();
        app.get_roll_scrolled()
    };
    assert!(!at(0.0), "at the top: false");
    assert!(at(0.5), "in the middle: true");
    let total = TOP_PAD + open::shown(&view).layout.height() + END_PAD;
    let span = (total - f64::from(app.get_roll_view_h())) as f32;
    assert!(at(0.5 / span), "half a pixel down: true");
    assert!(!at(0.0), "back at the top: false");
}

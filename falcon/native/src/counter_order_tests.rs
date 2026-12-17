use super::*;
use crate::{counter_order, library_open, roll_model::MergeLayer, support};
use std::{cell::RefCell, rc::Rc};

/// A part of the Sort menu's shell (`MenuPanel`, menu_panel.slint: `panel`, `body`, `flick`, ...), in the window; None
/// while the menu is closed.
fn sort_part(app: &ui::MainWindow, part: &str) -> Option<(f32, f32, f32, f32)> {
    crate::test_rig::find(app, &format!("MainWindow::sortmenu / MenuPanel::{part}")).first().map(crate::test_rig::rect)
}

/// Falsifier: Count folders in the tree instead of folders with visible photos.
#[test]
fn counter_order_b_walk_adds_a_second_photo_folder() {
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["a".into(), "b".into()], 12, Some("b"));
    let mut view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &mut view, 12, false);
    assert_eq!(app.get_order_in_use(), 0);
    tree.open();
    until(&app, &mut view, 24, true);
    assert_eq!(app.get_order_in_use(), 2);
}

/// Falsifier: Skip the counter update when a key moves the outline.
#[test]
fn counter_order_c_roll_numbers_follow_the_outline() {
    let app = boot(1280.0, 800.0);
    let mut view = view_over(&app, &Tree::new(vec!["a".into()], 22, None));
    library(&app, true);
    until(&app, &mut view, 22, true);
    assert_eq!(app.get_hud_pos().as_str(), "1/22");
    view.key(&app, roll_keys::Key::End);
    assert_eq!(app.get_hud_pos().as_str(), "22/22");
}

/// Falsifier: Anchor the first visible tile when the merge layer changes.
#[test]
fn counter_order_e_roll_switch_holds_the_outlined_tile() {
    let app = boot(1280.0, 520.0);
    app.set_roll_folder_sort_method(support::SortMethod::Taken.as_i32());
    let view = Rc::new(RefCell::new(view_over(
        &app,
        &Tree::new(vec!["a".into(), "b".into()], 240, None),
    )));
    counter_order::wire(&app, &view, || None);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 480, true);
    let mut v = view.borrow_mut();
    let first = v.session.as_ref().unwrap().shown.clone().unwrap();
    v.session.as_ref().unwrap().model.dates(
        first
            .order
            .photos
            .iter()
            .map(|&key| (key, DateSlot::Known(-i64::from(key.row)), 0))
            .collect(),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        v.frame(&app, Some(Path::new("R")));
        if v.session
            .as_ref()
            .unwrap()
            .shown
            .as_ref()
            .unwrap()
            .order
            .photos[0]
            .row
            == 239
        {
            break;
        }
        assert!(Instant::now() < deadline);
    }
    for _ in 0..72 {
        v.key(&app, roll_keys::Key::Right);
    }
    let s = v.session.as_ref().unwrap();
    let photo = s.current.photo(s.shown.as_ref().unwrap()).unwrap();
    let before = held_offset(&app, &mut v, photo);
    drop(v);
    app.invoke_pick_library_order(1);
    assert!(!app.get_roll_merge_by_time(), "the roll takes the pick");
    let mut v = view.borrow_mut();
    loop {
        v.frame(&app, Some(Path::new("R")));
        if app.get_order_in_use() == 1 {
            break;
        }
        assert!(Instant::now() < deadline);
    }
    let s = v.session.as_ref().unwrap();
    let snap = s.shown.as_ref().unwrap();
    assert_eq!(snap.merge_layer, MergeLayer(None));
    assert_eq!(s.current.photo(snap), Some(photo));
    assert!((held_offset(&app, &mut v, photo) - before).abs() < 0.01);
}

#[test]
fn picking_a_new_photo_order_holds_the_outlined_photo_in_view() {
    let app = boot(1280.0, 520.0);
    library(&app, true);
    let mut view = view_over(&app, &Tree::new(vec![1.to_string()], 280, None));
    until(&app, &mut view, 280, false);
    for _ in 0..75 { view.key(&app, roll_keys::Key::Right); }
    let session = view.session.as_ref().unwrap();
    let before = session.shown.as_ref().unwrap();
    let photo = session.current.photo(before).unwrap();
    let before_rank = before.order.ranks[&photo];
    let offset = held_offset(&app, &mut view, photo);
    app.set_roll_folder_sort_desc(true);
    view.sort_photos(&app, (support::SortMethod::Name, true), false);
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        view.frame(&app, Some(Path::new("R")));
        let s = view.session.as_ref().unwrap();
        let shown = s.shown.as_ref().unwrap();
        if shown.folder_sort.1 {
            assert_ne!(shown.order.ranks[&photo], before_rank);
            assert_eq!(s.current.photo(shown), Some(photo));
            assert!((held_offset(&app, &mut view, photo) - offset).abs() < 0.01);
            break;
        }
        assert!(Instant::now() < end);
    }
}

fn four_folders_by_capture(per: usize) -> (ui::MainWindow, RollView, Arc<RollSnapshot>) {
    use crate::roll_model::{FolderOrder, FolderOrderMethod};
    let app = boot(1280.0, 520.0);
    library(&app, true);
    let mut view = view_over(&app, &Tree::new((1..=4).map(|i| i.to_string()).collect(), per, None));
    until(&app, &mut view, 4 * per, true);
    app.set_roll_folder_order_method(1);
    let order = FolderOrder { method: FolderOrderMethod::Earliest, descending: false };
    view.sort_folders(&app, order, true).unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
    view.frame(&app, Some(Path::new("R")));
    let first = view.session.as_ref().unwrap().shown.clone().unwrap();
    assert_eq!(first.folder_order, order);
    assert_eq!(first.folder_sort, (support::SortMethod::Name, false));
    assert_eq!(first.order.photos.len(), per * 4);
    (app, view, first)
}

/// Give the two middle siblings opposite capture dates. A distinct first visible
/// sibling will stay put while the outlined photo's group moves by a whole folder.
fn finish_four_folder_dates(view: &RollView, snapshot: &RollSnapshot, per: usize) {
    let model = &view.session.as_ref().unwrap().model;
    model.dates(snapshot.order.photos.iter().enumerate().map(|(rank, &key)| {
        (key, DateSlot::Known([10, 30, 20, 40][rank / per]), 147)
    }).collect());
    model.placements(snapshot.folders.keys().map(|&folder| crate::roll_model::PlacementFolder {
        folder, ..Default::default()
    }).collect());
}

/// Wait for the model to publish the order without ticking the window.
fn published_four_folder_dates(view: &RollView, snapshot: &RollSnapshot, per: usize) -> Arc<RollSnapshot> {
    finish_four_folder_dates(view, snapshot, per);
    view.session.as_ref().unwrap().model.share_order().recv().unwrap()
}

/// Falsifier: anchor the first visible tile when folder dates finish, even though
/// the outline is in a different sibling and that sibling moves.
#[test]
fn settled_sibling_dates_hold_the_outlined_tile_within_the_view() {
    let per = 100;
    let (app, mut view, original) = four_folders_by_capture(per);
    let photo = original.order.photos[per];
    for _ in 0..per { view.key(&app, roll_keys::Key::Right); }
    assert_eq!(view.session.as_ref().unwrap().current.photo(&original), Some(photo));
    let offset = held_offset(&app, &mut view, photo);
    assert_ne!(first_in_view(&app, &mut view).0.folder, photo.folder);
    // This case lets the window tick on the old order before the model receives the dates.
    view.frame(&app, Some(Path::new("R")));
    published_four_folder_dates(&view, &original, per);
    view.frame(&app, Some(Path::new("R")));
    let s = view.session.as_ref().unwrap();
    let shown = s.shown.as_ref().unwrap();
    assert_eq!(shown.order.ranks[&photo], 2 * per, "the two middle siblings trade places");
    assert_eq!(s.current.photo(shown), Some(photo));
    assert!((held_offset(&app, &mut view, photo) - offset).abs() < 0.01);
}

fn check_dates_published_before_tick(app: &ui::MainWindow, view: &mut RollView,
    original: &RollSnapshot, per: usize, rank: usize) {
    let photo = original.order.photos[rank];
    assert_eq!(view.session.as_ref().unwrap().current.photo(original), Some(photo));
    let offset = held_offset(app, view, photo);
    assert_ne!(first_in_view(app, view).0.folder, photo.folder);
    let published = published_four_folder_dates(view, original, per);
    assert_eq!(published.order.ranks[&photo], rank + per, "the two middle siblings trade places");
    view.frame(app, Some(Path::new("R")));

    let session = view.session.as_ref().unwrap();
    let shown = session.shown.as_ref().unwrap();
    assert_eq!(shown.order.ranks[&photo], rank + per);
    assert_eq!(session.current.photo(shown), Some(photo));
    let after = held_offset(app, view, photo);
    assert!((after - offset).abs() < 0.01, "outline offset was {offset}, now {after}");
}

#[test]
fn sibling_dates_published_before_tick_hold_the_outline_after_a_scrolling_key() {
    let per = 100;
    let (app, mut view, original) = four_folders_by_capture(per);
    for _ in 1..per { view.key(&app, roll_keys::Key::Right); }
    let before = view.pos(&app);
    view.key(&app, roll_keys::Key::Right);
    assert!(view.pos(&app) > before, "the last key scrolls to the second sibling");

    check_dates_published_before_tick(&app, &mut view, &original, per, per);
}

#[test]
fn sibling_dates_published_before_tick_hold_the_outline_after_a_key_within_view() {
    let per = 100;
    let (app, mut view, original) = four_folders_by_capture(per);
    for _ in 0..per { view.key(&app, roll_keys::Key::Right); }
    let before = view.pos(&app);
    assert!(before > 0.0, "earlier keys scrolled the roll");
    view.key(&app, roll_keys::Key::Right);
    assert_eq!(view.pos(&app), before, "the last key moves only the outline");

    check_dates_published_before_tick(&app, &mut view, &original, per, per + 1);
}

/// Falsifiers: follow new folder dates only for a date-sorted photo list, or
/// rebuild the retained list's siblings using the default when reversing them.
#[test]
fn retained_name_sorted_photos_follow_settled_and_reversed_siblings() {
    use crate::roll_model::{FolderOrder, FolderOrderMethod};
    let per = 3;
    let (app, mut view, original) = four_folders_by_capture(per);
    let current = original.order.photos[per];
    let mut opening = library_open::OpenSession::for_counter_test();
    opening.open_at_photo(original.clone(), current).unwrap();
    let accept = |opening: &mut library_open::OpenSession, ready: &library_open::ReadyWindow, groups: [usize; 4]| {
        let expected: Vec<_> = groups.iter().flat_map(|&i| original.order.photos[i*per..(i+1)*per].iter().copied()).collect();
        assert_eq!(ready.prepared.keys, expected);
        assert_eq!(ready.prepared.keys[ready.start], current);
        let ids = crate::identity::ShotIndex::first(expected.len()).owned_each(ready.prepared.owners.clone());
        assert!(opening.accepted(ready, &ids));
        assert_eq!(opening.photo(ids.id_at(ready.start).unwrap()), Some(current));
    };
    library(&app, false);
    view.frame(&app, Some(Path::new("R")));
    for (step, expected) in [[0, 1, 2, 3], [0, 2, 1, 3], [3, 1, 2, 0]].into_iter().enumerate() {
        if step == 1 { finish_four_folder_dates(&view, &original, per); }
        if step == 2 {
            let reversed = FolderOrder { method: FolderOrderMethod::Earliest, descending: true };
            opening.prefer_folder_order(reversed);
            opening.switch_order(original.merge_layer, current, None);
        }
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if step == 1 { view.follow_parked_order(&app, &mut opening, current); }
            if let Some(ready) = opening.poll(Some(current)) {
                accept(&mut opening, &ready, expected);
                break;
            }
            assert!(Instant::now() < end, "the retained worker publishes the requested sibling order");
            std::thread::yield_now();
        }
    }
}

/// Falsifier: Send order changes to the photo list only while the roll is on screen.
#[test]
fn counter_order_f_both_views_switch_the_roll_and_list() {
    let app = boot(1280.0, 800.0);
    let view = Rc::new(RefCell::new(view_over(
        &app,
        &Tree::new(vec!["a".into(), "b".into()], 12, None),
    )));
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 24, true);
    let snap = view
        .borrow()
        .session
        .as_ref()
        .unwrap()
        .shown
        .clone()
        .unwrap();
    let open = Rc::new(RefCell::new(library_open::OpenSession::for_counter_test()));
    library_open::bind(&open);
    open.borrow_mut().open_at_rank(snap.clone(), 7).unwrap();
    let photo = snap.order.photos[7];
    let land = || {
        let end = Instant::now() + Duration::from_secs(5);
        let ready = loop {
            if let Some(r) = open.borrow_mut().poll(Some(photo)) {
                break r;
            }
            assert!(Instant::now() < end, "the new photo list lands");
            std::thread::yield_now();
        };
        let ids = Arc::new(
            crate::identity::ShotIndex::first(ready.prepared.keys.len())
                .owned_each(ready.prepared.owners.clone()),
        );
        let id = ids.id_at(ready.start).unwrap();
        assert!(open.borrow_mut().accepted(&ready, &ids));
        library_open::install_context(true, Arc::new(ready.prepared.shots), ids);
        app.set_library_list(true);
        counter_order::publish_list(&app, Some(id));
        id
    };
    let id = Rc::new(Cell::new(land()));
    let current = id.clone();
    counter_order::wire(&app, &view, move || Some(current.get()));
    for (in_roll, pick) in [(true, 1), (false, 2)] {
        library(&app, in_roll);
        app.invoke_pick_library_order(pick);
        assert_eq!(app.get_roll_merge_by_time(), pick == 2);
        id.set(land());
        library(&app, false);
        assert_eq!(app.get_order_in_use(), pick, "the list follows");
        library(&app, true);
        let end = Instant::now() + Duration::from_secs(5);
        while app.get_order_in_use() != pick {
            view.borrow_mut().frame(&app, Some(Path::new("R")));
            assert!(Instant::now() < end, "the roll follows");
        }
    }
    library_open::install_context(false, Default::default(), Default::default());
}

/// Falsifier: Omit the saved field or make an absent field select folder by folder.
#[test]
fn counter_order_g_settings_save_load_and_missing_field() {
    let app = boot(1280.0, 800.0);
    for (input, merged, level) in [("{}", true, 0), (r#"{"roll_merge_by_time":false,"roll_timeline_level":1}"#, false, 1),
        (r#"{"roll_timeline_level":2}"#, true, 2), (r#"{"roll_timeline_level":3}"#, true, 3),
        (r#"{"roll_timeline_level":4}"#, true, 0)] {
        let settings = serde_json::from_str(input).unwrap();
        crate::apply_library_settings(&app, &settings);
        assert_eq!(app.get_roll_merge_by_time(), merged);
        assert_eq!(app.get_roll_timeline_level(), level);
        assert!(!app.get_roll_timeline());
        let record = support::build_settings(
            &app,
            true,
            true,
            &Default::default(),
            "",
            "",
            &[],
            &[],
            "name.asc",
            &[],
            &[],
            &Default::default(),
            false,
            support::INFO_VIEW_STANDARD,
        );
        let disk =
            std::env::temp_dir().join(format!("falcon-counter-order-{}", std::process::id()));
        static SAVES: support::SettingsSaves = support::SettingsSaves::new();
        support::save_settings_with(&SAVES, None, Some(&disk), &record, &Default::default());
        let file = disk.join("settings.json");
        let bytes = std::fs::read(&file).unwrap();
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(disk).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["roll_merge_by_time"], merged);
        assert_eq!(json["roll_timeline_level"], level);
        assert!(json.get("roll_timeline").is_none());
        crate::apply_library_settings(&app, &serde_json::from_slice(&bytes).unwrap());
        assert_eq!(app.get_roll_merge_by_time(), merged);
        assert_eq!(app.get_roll_timeline_level(), level);
        assert!(!app.get_roll_timeline());
    }
}

/// Picks made while browsing a child use the top folder's normal settings or review file.
#[test]
fn library_sort_saves_only_the_top_folder_and_the_photo_view_reads_it_back() {
    let dir = std::env::temp_dir().join(format!("falcon-sort-memory-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join(support::SELECTION_FILE);
    let spelling = dir.to_string_lossy();
    let table = crate::folder_table::FolderTable::new();
    let child = table.land_open("sort-memory-child", false);
    child.attrs.borrow_mut().sort = Some("size.asc".into());
    let mut memory = vec![(child.spelling.clone(), "size.asc".into())];
    let spec = support::encode_sort_spec(support::SortMethod::Modified, true);
    counter_order::remember_root(&dir, spec, 10, false, &table, &mut memory, |_, _| panic!("clean folder write"));
    assert_eq!(support::resolve_sort_spec(None, &memory, &spelling, 10), (support::SortMethod::Modified, true));
    assert!(!file.exists());
    std::fs::write(&file, br#"{"photos":{"1":{"rating":4}}}"#).unwrap();
    counter_order::remember_root(&dir, "created.desc".into(), 10, true, &table, &mut memory,
        |_, bytes| std::fs::write(&file, bytes));
    let saved = support::parse_selection(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(saved.photos.values().next().unwrap().rating, 4);
    assert_eq!(support::resolve_sort_spec(saved.sort.as_deref(), &memory, &spelling, 10), (support::SortMethod::Created, true));
    assert_eq!(child.attrs.borrow().sort.as_deref(), Some("size.asc"));
    assert_eq!(support::resolve_sort_spec(None, &memory, &child.spelling, 10), (support::SortMethod::Size, false));
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

/// Queue entry 6 (moved here from `review_actions_never_wait_for_the_folder_and_folder_actions_still_do`, which read
/// `counter_order.rs` as text): A SORT PICK WAITS WHILE THE FOLDER OPENS OR TURNS ARE BEING APPLIED. Both callbacks
/// go through `wire_sort`'s one gate; with neither, the pick lands.
///
/// FALSIFIER (run `cl10e-red1`): drop `app.get_opening_photo() ||` from `wire_sort`'s gate: "the pick waits".
#[test]
fn a_sort_pick_waits_while_the_folder_opens_or_turns_are_applied() {
    let app = boot(1280.0, 800.0);
    let picks = Rc::new(RefCell::new(Vec::new()));
    let received = picks.clone();
    counter_order::wire_sort(&app, Rc::new(move |method, desc| received.borrow_mut().push((method.as_i32(), desc))));
    for (opening, applying) in [(true, false), (false, true)] {
        app.set_opening_photo(opening);
        app.set_applying_rotations(applying);
        app.invoke_sort_pick(1);
        app.invoke_sort_dir_pick(true);
        assert!(picks.borrow().is_empty(), "opening {opening}, turns being applied {applying}: the pick waits");
    }
    app.set_applying_rotations(false);
    app.invoke_sort_pick(1);
    assert_eq!(picks.borrow().len(), 1, "with neither, the pick lands");
}

/// The same callbacks serve the roll, its retained list and the ordinary photo view.
#[test]
fn counter_order_h_timeline_and_its_list_accept_only_dates_and_both_directions() {
    let app = boot(1280.0, 800.0);
    let picks = Rc::new(RefCell::new(Vec::new()));
    let received = picks.clone();
    counter_order::wire_sort(&app, Rc::new(move |method, desc| received.borrow_mut().push((method.as_i32(), desc))));
    app.set_roll_timeline_sort_method(3);
    app.set_roll_timeline_sort_desc(true);
    app.set_roll_folder_sort_method(4);
    for (roll, list, timeline) in [(false, false, false), (true, false, false), (true, false, true),
        (false, true, false), (false, true, true)] {
        app.set_library_list(list);
        library(&app, roll);
        app.set_roll_timeline(roll && timeline);
        app.set_list_timeline(list && timeline);
        picks.borrow_mut().clear();
        for method in 0..7 { app.invoke_sort_pick(method); }
        app.invoke_sort_dir_pick(false);
        app.invoke_sort_dir_pick(true);
        let shown = if timeline { 3 } else if roll || list { 4 } else { 0 };
        let methods = if timeline { 1..4 } else { 0..7 };
        let expected: Vec<_> = methods.map(|m| (m, timeline)).chain([(shown, false), (shown, true)]).collect();
        assert_eq!(*picks.borrow(), expected);
        assert_eq!(app.get_shown_sort_method(), shown);
    }
}

// B3 (18 November 2026): the counter shows the order in use as an icon, and the Sort menu has the order's two rows at
// its top (BRIEF-B3-counter-order-drawing). The photo view of a Library list.

/// The photo view of a Library list whose counter has `order` (0 one folder, 1 folder by folder, 2 merged).
fn order_counter(app: &ui::MainWindow, order: i32) {
    app.set_library_view(false);
    app.set_library_list(true);
    app.set_list_counter(ui::LibraryCounter {
        order,
        text: "123/4567".into(),
        widest_a: "0000/4567".into(),
        widest_b: "8888/4567".into(),
    });
    flush();
}
/// A box in window logical px: x, y, width, height.
type Bx = (f32, f32, f32, f32);
fn boxed(e: &E) -> Bx {
    let (p, s) = (e.absolute_position(), e.size());
    (p.x, p.y, s.width, s.height)
}
fn all(app: &ui::MainWindow, type_name: &str) -> Vec<(f32, f32, f32, f32)> {
    E::find_by_element_type_name(app, type_name).map(|e| boxed(&e)).collect()
}
fn row(app: &ui::MainWindow, label: &str) -> Option<(f32, f32, f32, f32)> {
    E::find_by_accessible_label(app, label).next().map(|e| boxed(&e))
}
/// The counter chip (the first `HudChip` of the title bar) and its number's frame.
fn counter(app: &ui::MainWindow) -> (Bx, Bx) {
    let chip = E::find_by_element_type_name(app, "HudChip").next().expect("the counter chip");
    let number = E::find_by_element_id(app, "HudChip::hudlabel").next().expect("the counter's number");
    (boxed(&chip), boxed(&number))
}
const ORDER_GLYPHS: [&str; 2] = ["OrderLanesGlyph", "OrderMergedGlyph"];

/// Falsifiers: no icon after the number (nothing found); the icon inside the number's frame (its x is not 7 px after
/// the frame, or the frame shrinks); the wrong glyph for the order (1 draws the merged one).
#[test]
fn counter_order_j_the_chip_shows_the_order_icon_after_the_number() {
    let app = boot(1280.0, 800.0);
    order_counter(&app, 0);
    let (chip0, number0) = counter(&app);
    for order in [1, 2] {
        order_counter(&app, order);
        assert_eq!(app.get_order_in_use(), order);
        let (chip, number) = counter(&app);
        let want = ORDER_GLYPHS[order as usize - 1];
        let other = ORDER_GLYPHS[2 - order as usize];
        let icons = all(&app, want);
        assert_eq!(icons.len(), 1, "order {order}: one {want} on the chip");
        assert!(all(&app, other).is_empty(), "order {order}: no {other}");
        let icon = icons[0];
        assert!((chip.2 - chip0.2 - 21.0).abs() < 0.01, "order {order}: the chip is 21 px wider ({} against {})", chip.2, chip0.2);
        assert!((number.0 - chip.0 - (number0.0 - chip0.0)).abs() < 0.01, "order {order}: the number's frame keeps its place in the chip");
        assert!((number.2 - number0.2).abs() < 0.01, "order {order}: the number's frame keeps its width");
        assert!((icon.0 - (number.0 + number.2 + 7.0)).abs() < 0.01, "order {order}: the icon 7 px after the number's frame");
        assert!((icon.2 - 14.0).abs() < 0.01 && (icon.3 - 14.0).abs() < 0.01, "order {order}: the icon is 14 x 14");
        assert!((icon.0 + 14.0 - (chip.0 + chip.2) - (number0.0 + number0.2 - (chip0.0 + chip0.2))).abs() < 0.01, "order {order}: then the chip's own right padding");
        assert!(((icon.1 + 7.0) - (chip.1 + chip.3 / 2.0)).abs() <= 0.5, "order {order}: the icon centred in the chip's height");
    }
}

/// Falsifier: the group shown whatever the order (its rows' `if` dropped). The menu's box and its first row's place
/// were rewritten on purpose with the folder overview (30 November 2026): the counter counts a list here, so the menu
/// is 400 wide and the overview (82 px, one bar) and its rule (13 px) stand above "Scroll to current".
#[test]
fn counter_order_k_with_the_order_0_the_chip_and_the_sort_menu_are_as_before() {
    let app = boot(1280.0, 800.0);
    let chip_w = |app: &ui::MainWindow| E::find_by_element_type_name(app, "HudChip").next().expect("the counter chip").size().width;
    order_counter(&app, 0);
    let w0 = chip_w(&app);
    // An ordinary folder with the same numbers: the chip as it has always been drawn.
    app.set_library_list(false);
    app.set_ordinary_hud_pos("123/4567".into());
    app.set_ordinary_hud_widest_a("0000/4567".into());
    app.set_ordinary_hud_widest_b("8888/4567".into());
    flush();
    let w = chip_w(&app);
    assert!((w - w0).abs() < 0.01, "the order 0 chip is the ordinary chip ({w0} against {w})");
    order_counter(&app, 0);
    app.set_sort_open(true);
    flush();
    for g in ORDER_GLYPHS {
        assert!(all(&app, g).is_empty(), "no {g} with the order 0");
    }
    assert!(row(&app, "Folder by folder").is_none() && row(&app, "Merged").is_none(), "no order rows with the order 0");
    let panel = sort_part(&app, "panel").expect("the Sort menu");
    let first = row(&app, "Scroll to current").expect("the first row");
    println!("order 0 sort menu {panel:?}, first row {first:?}, glass-on {}", app.get_glass_on());
    // Legacy blur in this rig: x 8, under the bar's 44 + 3, 400 wide with the overview,
    // 3 + (82 + 3 + 7 + 3) + 10 x 30 + 2 x 7 + 11 x 3 + 3.
    assert_eq!(panel, (8.0, 47.0, 400.0, 448.0), "the Sort menu's box: the overview and its rule above the rows");
    assert_eq!(first, (8.0, 145.0, 400.0, 30.0), "its first row under the overview and its rule");
}

/// Falsifier: the two order rows below the first row: "the two rows above Scroll to current".
#[test]
fn counter_order_l_the_sort_menu_opens_with_the_order_rows_and_a_rule() {
    let app = boot(1280.0, 800.0);
    for order in [1, 2] {
        order_counter(&app, order);
        app.set_sort_open(true);
        flush();
        let lanes = row(&app, "Folder by folder").expect("the row Folder by folder");
        let merged = row(&app, "Merged").expect("the row Merged");
        let first = row(&app, "Scroll to current").expect("the row Scroll to current");
        assert!(lanes.1 < merged.1 && merged.1 < first.1, "order {order}: the two rows above Scroll to current");
        let rule: Vec<_> = all(&app, "MenuSep").into_iter().filter(|s| s.1 >= merged.1 + merged.3 && s.1 + s.3 <= first.1).collect();
        // The group's rule, the folder overview, the overview's rule (rewritten on purpose with the overview).
        assert_eq!(rule.len(), 2, "order {order}: the group's rule and the overview's between the group and Scroll to current");
        let overview = all(&app, "FolderOverview");
        assert_eq!(overview.len(), 1, "order {order}: one folder overview");
        assert!(rule[0].1 + rule[0].3 <= overview[0].1 && overview[0].1 + overview[0].3 <= rule[1].1, "order {order}: the overview between the two rules");
        let panel = sort_part(&app, "panel").expect("the Sort menu");
        for (glyph, at) in [("OrderLanesGlyph", lanes), ("OrderMergedGlyph", merged)] {
            // In the menu only (the chip above it carries the order's own).
            let found: Vec<_> = all(&app, glyph).into_iter().filter(|g| g.1 >= panel.1).collect();
            assert_eq!(found.len(), 1, "order {order}: one {glyph} in the menu");
            let g = found[0];
            assert!((g.0 - (at.0 + 13.0)).abs() < 0.01 && (g.2 - 14.0).abs() < 0.01, "order {order}: {glyph} 14 px at x 13 of its row");
            assert!(((g.1 + 7.0) - (at.1 + at.3 / 2.0)).abs() <= 0.5, "order {order}: {glyph} centred in its row");
        }
        app.set_sort_open(false);
        flush();
    }
}

/// Falsifier: the numbers swapped (Folder by folder calls `pick-library-order(2)`).
#[test]
fn counter_order_m_a_click_on_an_order_row_picks_that_order() {
    use i_slint_core::items::PointerEventButton;
    let app = boot(1280.0, 800.0);
    let picks = Rc::new(RefCell::new(Vec::new()));
    let seen = picks.clone();
    app.on_pick_library_order(move |p| seen.borrow_mut().push(p));
    order_counter(&app, 1);
    for label in ["Folder by folder", "Merged"] {
        app.set_sort_open(true);
        flush();
        E::find_by_accessible_label(&app, label).next().unwrap_or_else(|| panic!("the row {label}")).mock_single_click(PointerEventButton::Left);
        flush();
        assert!(!app.get_sort_open(), "a pick closes the menu, as a Sort row's pick does");
    }
    assert_eq!(*picks.borrow(), vec![1, 2]);
}

#[test]
fn folder_menu_rows_pick_one_setting_only_in_a_multifolder_folder_view() {
    use i_slint_core::items::PointerEventButton;
    let app = boot(1280.0, 800.0);
    let view = Rc::new(RefCell::new(view_over(&app, &Tree::new(Vec::new(), 0, None))));
    counter_order::wire(&app, &view, || None);
    library(&app, true);
    app.set_roll_counter(crate::ui::LibraryCounter { order: 1, ..Default::default() });
    for (label, method, desc) in [
        ("Folders by latest photo", 2, false), ("Folders descending", 2, true),
        ("Folders by earliest photo", 1, true), ("Folders by name", 0, true),
        ("Folders ascending", 0, false),
    ] {
        app.set_sort_open(true);
        flush();
        E::find_by_accessible_label(&app, label).next().expect("folder setting row")
            .mock_single_click(PointerEventButton::Left);
        flush();
        assert!(!app.get_sort_open());
        assert_eq!((app.get_roll_folder_order_method(), app.get_roll_folder_order_desc()), (method, desc));
    }
    app.set_sort_open(true);
    app.set_roll_timeline(true);
    flush();
    assert!(row(&app, "Folders by name").is_none());
    app.set_roll_timeline(false);
    app.set_roll_counter(Default::default());
    flush();
    assert!(row(&app, "Folders by name").is_none());
    order_counter(&app, 2);
    assert!(row(&app, "Merged").is_some() && row(&app, "Folders by name").is_none());
    app.set_library_list(false);
    flush();
    assert!(row(&app, "Folders by name").is_none());
}

/// Falsifier: leave any folder order row in English or remove its translation binding.
#[test]
fn chinese_folder_sort_menu_distinguishes_folder_and_photo_order() {
    let app = boot(1280.0, 800.0);
    slint::select_bundled_translation("zh-CN").unwrap();
    library(&app, true);
    app.set_roll_counter(crate::ui::LibraryCounter { order: 1, ..Default::default() });
    app.set_sort_open(true);
    flush();
    for label in [
        "逐个文件夹", "合并显示", "文件夹按名称排序", "文件夹按最早照片日期排序",
        "文件夹按最新照片日期排序", "文件夹升序", "文件夹降序", "升序", "降序",
    ] {
        assert!(row(&app, label).is_some(), "missing menu item {label}");
    }
    slint::select_bundled_translation("en").unwrap();
}

/// A PERSON OPENS THE SORT MENU IN THE LIBRARY'S FOLDER VIEW OVER SEVERAL FOLDERS (drift item 9, 2 December 2026; the
/// owner, 18 November 2026, menu A1: the order "as a group of its own at the top", a rule, then the Sort menu's rows):
/// its first two rows are "Folder by folder" and "Merged", above every other row, "Scroll to current" among them; then,
/// as in the photo view's list, "Scroll to current" and its rule, then the folders' own choices.
///
/// FALSIFIER (main_window.slint, the Sort menu): "Scroll to current" and its rule put back above the order group while
/// `folder-order-shown` (test build 25's order): the first row is "Scroll to current" (seen red at BASE).
#[test]
fn in_the_librarys_folder_view_the_sort_menu_opens_with_the_order_choices() {
    let app = boot(1280.0, 800.0);
    let view = Rc::new(RefCell::new(view_over(&app, &Tree::new(Vec::new(), 0, None))));
    counter_order::wire(&app, &view, || None);
    library(&app, true);
    app.set_roll_counter(crate::ui::LibraryCounter { order: 1, ..Default::default() });
    app.set_sort_open(true);
    flush();
    assert!(app.get_folder_order_shown(), "premise: the Library's Folder view over several folders");
    let rows: Vec<(String, f32)> = E::find_by_element_type_name(&app, "MenuItem")
        .filter_map(|e| e.accessible_label().map(|l| (l.to_string(), e.absolute_position().y)))
        .collect();
    let mut sorted = rows.clone();
    sorted.sort_by(|a, b| a.1.total_cmp(&b.1));
    let names: Vec<&str> = sorted.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(&names[..4], &["Folder by folder", "Merged", "Scroll to current", "Folders by name"], "the menu's rows from the top: {names:?}");
    let (merged, scroll) = (row(&app, "Merged").unwrap(), row(&app, "Scroll to current").unwrap());
    let rules = all(&app, "MenuSep").into_iter().filter(|s| s.1 >= merged.1 + merged.3 && s.1 + s.3 <= scroll.1).count();
    assert!(rules >= 1, "a rule after the order group");
    assert!(all(&app, "MenuSep").into_iter().all(|s| s.1 > merged.1), "no rule above the order group");
}

/// Runs green at BASE (no group there, the menu fits); run red with its own edit. Falsifier: the height cap removed
/// (the `dropdown` placement's height `body.preferred-height` in `MenuPanel`): the menu with the group runs off the bottom
/// of the window.
#[test]
fn counter_order_n_at_the_minimum_height_the_menu_stays_in_the_window_and_scrolls() {
    let app = boot(1280.0, 400.0);
    order_counter(&app, 1);
    app.set_sort_open(true);
    flush();
    let panel = sort_part(&app, "panel").expect("the Sort menu");
    assert!(panel.1 + panel.3 <= 400.0 + 0.01, "the menu's bottom inside the window ({panel:?})");
    // The menu's body (its rows; a row clipped by the menu is not found by its label, so the body is measured).
    let body = sort_part(&app, "body").expect("the menu's rows");
    println!("min height: panel {panel:?}, rows {body:?}");
    if body.1 + body.3 > panel.1 + panel.3 + 0.01 {
        use i_slint_core::{input::MouseEvent, lengths::LogicalPoint};
        let at = LogicalPoint::new(panel.0 + panel.2 / 2.0, panel.1 + panel.3 / 2.0);
        // The pointer comes over the menu first, as a hand's would.
        i_slint_core::window::WindowInner::from_pub(app.window()).process_mouse_input(MouseEvent::Moved { position: at, touch_finger_id: 0 });
        flush();
        let flick = sort_part(&app, "flick").expect("the menu's scroll body");
        println!("min height: the scroll body {flick:?}");
        for _ in 0..10 {
            i_slint_core::window::WindowInner::from_pub(app.window()).process_mouse_input(MouseEvent::Wheel {
                position: at,
                delta_x: 0.0,
                delta_y: -60.0,
                phase: i_slint_core::input::TouchPhase::Moved,
            });
            i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(400)); // the notch's glide lands
            flush();
        }
    }
    let body = sort_part(&app, "body").expect("the menu's rows");
    assert!(body.1 + body.3 <= panel.1 + panel.3 + 0.01, "the rows' end reached by scrolling ({body:?} in {panel:?})");
    let last = row(&app, "Descending").expect("the last row, in view after scrolling");
    assert!(last.1 + last.3 <= panel.1 + panel.3 + 0.01, "the last row reached by scrolling ({last:?} in {panel:?})");
}

/// The main session's answer A: the title bar's seams and the path's reservation make the counter's 21 px of room while
/// the order shows, so at the narrowest width of each tier every member of the centre group lies inside the band; with
/// order 0 the icon takes no room. The photo view of a Library list, every count at 9999, a long path (the budget
/// row's widest realistic cluster). Falsifier: `order-room` 0 (the group runs past the band with the order 1 or 2).
#[test]
fn counter_order_p_the_title_bar_makes_room_for_the_order_icon() {
    let app = boot(1600.0, 800.0);
    app.set_count_all(9999);
    app.set_count_picks(9999);
    app.set_count_rejects(9999);
    app.set_path_text(r"D:\…\2026Shoot\101CANON\HWU_7809.CR3".into());
    for order in [0, 1, 2] {
        app.set_library_view(false);
        app.set_library_list(true);
        app.set_list_counter(ui::LibraryCounter {
            order,
            text: "8888/9999".into(),
            widest_a: "0000/9999".into(),
            widest_b: "8888/9999".into(),
        });
        let room = if order == 0 { 0.0 } else { 21.0 };
        // Windows margins: the band is the window less 286 and 180; the Library button's room 46, Back and Forward's 60 (two 26 px squares and the 8 px gap).
        // With Inter the three numbers, controls and minimum path need 395 px, before the fixed rooms.
        // The path alone with the controls needs 60 + 84 regardless of the font.
        for (seam, pill) in [(395.0f32, false), (144.0, true)] {
            for (less, shown) in [(0.0f32, true), (1.0, false)] {
                app.window().set_size(slint::LogicalSize::new(466.0 + seam + 46.0 + 60.0 + room - less, 800.0));
                flush();
                let band = rect(&app, "MainToolbar::hudclip").expect("the centre band");
                let pills = E::find_by_element_id(&app, "MainToolbar::pathtxt").count();
                let chips = all(&app, "HudChip");
                let tier = if pill { pills == 1 } else { chips.len() == 3 };
                assert_eq!(tier, shown, "order {order}: the tier of seam {seam} shown at band {} ({} px less)", band.2, less);
                if !shown {
                    continue;
                }
                let mut members = chips;
                members.extend(all(&app, "SectionChip"));
                members.extend(E::find_by_element_id(&app, "MainToolbar::pathtxt").map(|e| boxed(&e)));
                for m in &members {
                    assert!(
                        m.0 >= band.0 - 0.01 && m.0 + m.2 <= band.0 + band.2 + 0.01,
                        "order {order}, seam {seam}: a member {m:?} lies outside the band {band:?}"
                    );
                }
            }
        }
    }
}

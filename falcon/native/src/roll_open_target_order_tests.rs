//! Compare both buttons through the roll, the tile callback and the photo opening engine.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button { Card, Heading, Panel, MemberPanel }

fn click_first(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, shown: &RollSnapshot) {
    let tile = shown.layout.tile_rect(0).unwrap();
    let x = (tile.x + tile.w / 2.) as f32;
    let y = (tile.y + tile.h / 2. + TOP_PAD - view.borrow().pos(app)) as f32;
    app.invoke_roll_tile_pointer(true, x, y, true);
    app.invoke_roll_tile_pointer(false, x, y, true);
}

#[derive(Debug, PartialEq, Eq)]
struct ResultOrder {
    first: PathBuf,
    photos: Vec<PathBuf>,
    sort: (SortMethod, bool),
    menu: (i32, bool),
    roll_menu: (i32, bool),
    journal: bool,
    layer: crate::roll_model::MergeLayer,
    folders: crate::roll_model::FolderOrder,
}

fn run(button: Button, photo: bool, dates: bool, parent: &Path) -> ResultOrder {
    let app = boot(1600., 900.);
    app.set_sort_cap_custom(20);
    app.set_roll_merge_by_time(false);
    app.set_roll_folder_order_desc(true);
    let target = parent.join("event");
    let target_has_photos = button != Button::Heading;
    let count = if target_has_photos { 6 } else { 4 };
    let tree = Deep::with(parent, 2, &[("", false, &["event"], false),
        ("event", target_has_photos, &["alpha", "zulu"], false),
        ("event/alpha", true, &[], false), ("event/zulu", true, &[], false)], None);
    let (view, real, memory) = real_rig(&app, &tree);
    let target_open = matches!(button, Button::Heading | Button::Panel);
    // A current-folder pick is live even when it differs from its saved settings.
    app.set_roll_folder_sort_desc(target_open);
    app.set_sort_desc(target_open);
    let mru = if dates || target_open { "name.asc" } else { "name.desc" };
    memory.sort_lru.borrow_mut().push((target.display().to_string(), mru.to_string()));

    if !photo {
        // The ordinary target-open callback supplies the same review load, precedence and menu as
        // folder_opening's worker and apply_scan. The walker and opening engine below are real.
        let (w, m) = (app.as_weak(), memory.clone());
        crate::folder_opening::wire_front(&app, &memory, Rc::new(move |dir, _| {
            let app = w.upgrade().unwrap();
            let state = crate::support::review_data_state(&dir);
            let (_, _, attrs, _, _) = crate::support::load_selection_through_ledger(state, &dir, &Mutex::new(None));
            let cap = crate::support::eff_resume_cap(app.get_sort_cap_custom(), app.get_sort_cap_tier());
            let (method, desc) = crate::support::resolve_sort_spec(attrs.sort.as_deref(),
                &m.sort_lru.borrow(), &dir.display().to_string(), cap as usize);
            app.set_roll_folder_sort_method(method.as_i32());
            app.set_roll_folder_sort_desc(desc);
            app.set_sort_method(method.as_i32());
            app.set_sort_desc(desc);
            app.set_roll_root_has_journal(crate::support::review_data_present(state, &dir));
            crate::library_open::close();
            crate::library_open::install_context(false, Default::default(), Default::default());
            m.land(&dir, true, false, None);
        }));
    }

    match button {
        Button::Card => front_page(&app, &memory, parent),
        Button::Heading => front_page(&app, &memory, &target),
        Button::Panel => memory.land(&target, true, false, None),
        Button::MemberPanel => {
            // A photo in event is on screen while the kept Library list belongs to its parent.
            memory.land(parent, false, true, None);
            library(&app, true);
            let end = Instant::now() + Duration::from_secs(60);
            loop {
                app_tick(&app, &view, &real, Some(parent));
                if let Some(s) = view.borrow().shown_snapshot().filter(|s| s.list_final() && s.order.photos.len() == count) {
                    assert_eq!(s.folders[&s.order.photos[0].folder].path.as_path(), target);
                    click_first(&app, &view, &s);
                    break;
                }
                assert!(Instant::now() < end, "parent's roll never settled");
                std::thread::yield_now();
            }
            while real.landings.get() == 0 {
                app_tick(&app, &view, &real, Some(parent));
                assert!(Instant::now() < end, "parent's first tile never landed");
            }
            library(&app, false);
            memory.land(&target, true, false, None);
        }
    }

    let previous = real.landings.get();
    match (button, photo) {
        (Button::Card, true) => app.invoke_front_photo(target.to_string_lossy().as_ref().into()),
        (Button::Card, false) => app.invoke_front_library(target.to_string_lossy().as_ref().into()),
        (Button::Heading, false) => app.invoke_front_show_all(),
        (_, false) => app.invoke_show_all_in_library(),
        (_, true) => app.invoke_show_all_in_photo_view(),
    }
    let mut clicked = false;
    let mut dated = false;
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let open = memory.open_folder.borrow().clone();
        app_tick(&app, &view, &real, open.as_deref());
        if photo { no_library(&app, "while opening the target"); }
        let snapshot = latest(&view);
        if let Some(s) = snapshot.filter(|s| s.folders.get(&0).is_some_and(|n| n.path.as_path() == target)
            && s.progress == Progress::Finished && s.order.photos.len() == count) {
            if photo && real.landings.get() > previous {
                assert_eq!(real.opening.borrow().held_list().unwrap().folder_sort,
                    if dates { (SortMethod::Taken, false) } else { (SortMethod::Name, true) },
                    "the opened photo's list used the wrong folder's sort");
            }
            if dates && !dated && s.folder_sort == (SortMethod::Taken, false) {
                assert!(real.opening.borrow().held_list().is_none(), "opened before the child's first date was known");
                assert_eq!(s.folder_sort, (SortMethod::Taken, false), "the target journal wins over the settings entry");
                date_all(&view, &s, "event");
                dated = true;
            }
            if !photo && !clicked {
                let shown = view.borrow().shown_snapshot();
                if let Some(shown) = shown.filter(|s| s.list_final() && s.order.photos.len() == count &&
                    s.folder_sort == (if dates { (SortMethod::Taken, false) } else { (SortMethod::Name, true) }) &&
                    (!dates || s.date_progress.unread == 0) && s.folder_order.descending) {
                    click_first(&app, &view, &shown);
                    clicked = true;
                }
            }
        }
        if real.landings.get() > previous && real.opening.borrow().held_list().is_some_and(|s|
            s.list_final() && s.order.photos.len() == count && s.folders[&0].path.as_path() == target) { break; }
        assert!(Instant::now() < end, "{button:?}: target did not land (photo button {photo})");
        std::thread::yield_now();
    }
    let s = real.opening.borrow().held_list().unwrap();
    let filename = |key: PhotoKey| {
        let node = &s.folders[&key.folder];
        node.path.join(format!("{}.jpg", node.record.name(key.row as usize)))
    };
    ResultOrder {
        first: filename(real.current.get().unwrap()), photos: s.order.photos.iter().copied().map(filename).collect(),
        sort: s.folder_sort, menu: (app.get_sort_method(), app.get_sort_desc()),
        roll_menu: (app.get_roll_folder_sort_method(), app.get_roll_folder_sort_desc()), journal: app.get_roll_root_has_journal(),
        layer: s.merge_layer, folders: s.folder_order,
    }
}

fn compare(button: Button, dates: bool) {
    let parent = std::env::temp_dir().join(format!("falcon-104-target-{}-{button:?}-{dates}", std::process::id()));
    let target = parent.join("event");
    std::fs::create_dir_all(&target).unwrap();
    if dates { std::fs::write(target.join(crate::support::SELECTION_FILE), br#"{"sort":"taken.asc"}"#).unwrap(); }
    let library = run(button, false, dates, &parent);
    assert_eq!(library.sort, if dates { (SortMethod::Taken, false) } else { (SortMethod::Name, true) });
    assert_eq!(library.first, library.photos[0], "the Library button followed by its first tile");
    assert!(library.first.file_name().unwrap().to_string_lossy().starts_with("p000001"));
    let photo = run(button, true, dates, &parent);
    assert_eq!(photo, library, "same first file, entire order and window settings");
    if dates { std::fs::remove_file(target.join(crate::support::SELECTION_FILE)).unwrap(); }
    std::fs::remove_dir(&target).unwrap();
    std::fs::remove_dir(parent).unwrap();
}

#[test]
fn card_uses_target_remembered_name_order() { compare(Button::Card, false); }
#[test]
fn card_waits_for_target_remembered_capture_order() { compare(Button::Card, true); }
#[test]
fn heading_uses_its_front_pages_live_order() { compare(Button::Heading, false); }
#[test]
fn panel_uses_its_open_folders_live_order() { compare(Button::Panel, false); }
#[test]
fn panel_over_a_library_member_uses_the_members_remembered_order() { compare(Button::MemberPanel, false); }

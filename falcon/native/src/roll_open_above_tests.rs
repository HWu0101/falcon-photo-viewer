//! "SHOW IN LIBRARY VIEW" IN THE TITLE BAR MENU OF A FOLDER ABOVE THE OPEN ONE, WHILE THE PHOTO VIEW HOLDS AN ORDINARY
//! LIST (`roll_open::show_above`, `library_above`, `end_above`; `roll_stand::Shown::Within`; the owner, 2 December 2026,
//! way B: "at the photo you were looking at"): the Library shows that folder at once and stands at the photo shown,
//! nothing is opened, and the photo view keeps its folder.
//!
//! A child module of `roll_open_unshown_tests.rs` (its tree, its rig and its tick, which runs the roll's frame as
//! `library_bridge::frame_title` does). The press is the window's own callback as `folder_opening::wire_front` wires it
//! (`row-menu-library`); the rig fails the row at any ordinary folder open. The tree: "2026" is the root `R`, "Event
//! 02" is `R/b/y` (held until `open()`), the photo shown is its `p000100`. Each row names the edit that makes it fail.

use super::*;
use crate::{roll_stand::{self, POINT_SEARCHES}, Shot};

const PER: usize = 400;
const PHOTO: &str = "p000100";

/// The photo view's open folder `open` and its photo `name` there, as the main loop tells the roll
/// (`library_bridge::wire`: `roll_stand::shown` of the current photo of an ordinary list, or of the Library's).
fn photo_view(view: &Rc<RefCell<RollView>>, memory: &FolderMemory, open: &Path, name: &str) {
    memory.land(open, true, false, None);
    let shot = Shot { id: 0, name: name.to_owned(), has_raw: false, has_jpg: true, raw: None,
        jpg: Some(open.join(format!("{name}.jpg"))), kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None };
    view.borrow_mut().photo_shown(Box::new(move || roll_stand::shown(crate::library_open::library_installed(), None, Some(&shot))));
}

/// "Show in library view" in the menu of `folder`.
fn press(app: &ui::MainWindow, folder: &Path) {
    app.invoke_row_menu_library(folder.to_string_lossy().as_ref().into());
    flush();
}

/// What the roll's target names: `Some(None)` not found yet, `Some(Some(key))` found, `None` no photo target.
fn target(view: &Rc<RefCell<RollView>>) -> Option<Option<PhotoKey>> {
    view.borrow().session.as_ref().and_then(|s| s.target.photo())
}

fn shown_revision(view: &Rc<RefCell<RollView>>) -> Option<u64> {
    view.borrow().session.as_ref().and_then(|s| s.shown.as_ref().map(|shown| shown.revision))
}

/// The photo `name` of the folder `folder` in the roll's shown snapshot.
fn key_of(view: &Rc<RefCell<RollView>>, folder: &Path, name: &str) -> PhotoKey {
    let v = view.borrow();
    let snap = v.session.as_ref().and_then(|s| s.shown.clone()).expect("a shown snapshot");
    let node = snap.folders.values().find(|n| *n.path == *folder).expect("the folder in the roll");
    let row = (0..node.record.len()).find(|&row| node.record.name(row) == name).expect("the photo in its folder");
    PhotoKey { folder: node.ix, row: row as u32 }
}

/// How far the middle of `key`'s tile is from the middle of the roll's uncovered part (`roll_stand`'s "stands at").
fn off_centre(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, key: PhotoKey) -> f64 {
    let v = view.borrow();
    let snap = v.session.as_ref().and_then(|s| s.shown.clone()).expect("a shown snapshot");
    let tile = snap.photo_rect(key).expect("the photo's tile");
    let middle = tile.y + TOP_PAD - v.pos(app) + tile.h / 2.0;
    middle - (f64::from(app.get_roll_view_h()) - BAR_REACH) / 2.0
}

/// The press on "2026" with a photo of "Event 02" shown, ticked until the roll on "2026" stands at that photo (the
/// held folder let go once the others are in). Returns the roll, the memory, the tree, "2026", "Event 02" and the
/// photo's key, and the passes of the search counted from the press to the photo found.
struct Pressed {
    view: Rc<RefCell<RollView>>,
    memory: FolderMemory,
    tree: Arc<Deep>,
    r: PathBuf,
    o: PathBuf,
}

fn pressed_and_found(app: &ui::MainWindow, view: Rc<RefCell<RollView>>, memory: FolderMemory, tree: Arc<Deep>) -> (Pressed, PhotoKey) {
    let r = root();
    let o = r.join("b").join("y");
    photo_view(&view, &memory, &o, PHOTO);
    POINT_SEARCHES.with(|n| n.set(0));
    press(app, &r);
    assert!(app.get_library_view(), "the Library shows at once");
    assert_eq!(memory.open_folder.borrow().as_deref(), Some(o.as_path()), "the photo view keeps its folder");
    // Until "Event 02" has arrived: the roll on "2026" at its top, the photo not found, the search once per new snapshot.
    let mut revisions = HashSet::new();
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        tick(app, &view, Some(&o));
        revisions.extend(shown_revision(&view));
        if view.borrow().shown_snapshot().is_some_and(|s| s.order.photos.len() == 2 * PER) { break; }
        assert!(Instant::now() < end, "the roll on \"2026\" never held its first folders");
    }
    for _ in 0..40 {
        tick(app, &view, Some(&o));
        revisions.extend(shown_revision(&view));
    }
    assert_eq!(view.borrow().folder().as_deref(), Some(r.as_path()), "the Library is on the menu's folder");
    assert_eq!(target(&view), Some(None), "the roll's target is the photo shown, not found while its folder is not in");
    assert_eq!(view.borrow().pos(app), 0.0, "the roll at its top until then");
    let searches = POINT_SEARCHES.with(Cell::get);
    assert!(searches >= 1 && searches <= revisions.len() + 1,
        "the search runs once per new snapshot until found, never per frame: {searches} passes, {} snapshots", revisions.len());
    // "Event 02" arrives: the roll goes to the photo, its row centred in the uncovered part.
    tree.open();
    let end = Instant::now() + Duration::from_secs(60);
    while !matches!(target(&view), Some(Some(_))) || view.borrow().shown_snapshot().is_none_or(|s| s.progress != Progress::Finished) {
        tick(app, &view, Some(&o));
        assert!(Instant::now() < end, "the photo never found");
    }
    let key = key_of(&view, &o, PHOTO);
    assert_eq!(target(&view), Some(Some(key)), "the roll's target is the photo shown, in \"Event 02\"");
    let off = off_centre(app, &view, key);
    assert!(off.abs() < 0.5, "the roll stands at the photo: its row centred in the uncovered part (off by {off})");
    // Found: no pass after it, whatever comes (more frames, a new snapshot of another width).
    let found = POINT_SEARCHES.with(Cell::get);
    let revision = shown_revision(&view);
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    flush();
    let end = Instant::now() + Duration::from_secs(20);
    while shown_revision(&view) == revision {
        tick(app, &view, Some(&o));
        assert!(Instant::now() < end, "no new snapshot after the resize");
    }
    for _ in 0..20 { tick(app, &view, Some(&o)); }
    assert_eq!(POINT_SEARCHES.with(Cell::get), found, "no search after the photo is found");
    (Pressed { view, memory, tree, r, o }, key)
}

/// A roll on "2026" told, as it is entered, the photo shown in "Event 02" by its folder and name (what the main loop says
/// while the Library stands on a folder above the photo view's: `roll_stand::shown`), with no press: the search alone.
fn within_view(app: &ui::MainWindow) -> (Rc<RefCell<RollView>>, Arc<Deep>, PathBuf, PathBuf) {
    let (r, tree) = (root(), Deep::new(&root(), PER, true));
    let o = r.join("b").join("y");
    let view = within_at(app, &tree, o.clone(), listed(&o, &format!("{PHOTO}.jpg")));
    (view, tree, r, o)
}

/// A roll over `tree` told, as it is entered, the photo `PHOTO` in the folder `at`, listed with `sources`.
fn within_at(app: &ui::MainWindow, tree: &Arc<Deep>, at: PathBuf, sources: roll_stand::Sources) -> Rc<RefCell<RollView>> {
    let (view, _, _) = rig_with(app, tree, Box::new(|_, _| panic!("a photo opened")));
    view.borrow_mut().photo_shown(Box::new(move || Some(roll_stand::Shown::Within(at.clone(), PHOTO.to_owned(), sources.clone()))));
    POINT_SEARCHES.with(|n| n.set(0));
    library(app, true);
    view
}

/// The source files of a photo listed as the one file `file` in `folder`.
fn listed(folder: &Path, file: &str) -> roll_stand::Sources {
    roll_stand::Sources::of(&Shot { id: 0, name: PHOTO.to_owned(), has_raw: false, has_jpg: true, raw: None,
        jpg: Some(folder.join(file)), kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None })
}

/// Frames of the roll on `r` until it holds `photos` photos, then `more` frames; the snapshots it showed.
fn frames_until(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, r: &Path, photos: usize, more: usize) -> HashSet<u64> {
    let mut revisions = HashSet::new();
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let _ = view.borrow_mut().frame(app, Some(r));
        flush();
        revisions.extend(shown_revision(view));
        if view.borrow().shown_snapshot().is_some_and(|s| s.order.photos.len() == photos) { break; }
        assert!(Instant::now() < end, "the roll never held {photos} photos");
    }
    for _ in 0..more {
        let _ = view.borrow_mut().frame(app, Some(r));
        flush();
        revisions.extend(shown_revision(view));
    }
    revisions
}

/// A title path or Folders panel click while the Library is already showing the browsed
/// photo. The parent's own photos and another shoot with the same names arrive first.
#[test]
fn library_parent_crumb_keeps_the_browsed_photo_unless_the_person_moves() {
    for move_away in [false, true] {
        let app = boot(1600.0, 900.0);
        let parent = root();
        let child = parent.join("y");
        let tree = Deep::with(&parent, PER, &[("", true, &["x", "y"], false),
            ("x", true, &[], false), ("y", true, &[], false)], Some("y"));
        tree.open();
        let (view, _, memory) = rig(&app, &tree);
        photo_view(&view, &memory, &child, PHOTO);
        library(&app, true);
        until_finished(&app, &view, &child);
        assert_eq!(view.borrow().outlined_rank(), Some(100));

        *tree.gate.0.lock().unwrap() = false;
        let (send, recv) = std::sync::mpsc::channel();
        crate::library_bridge::wire_title_crumb(&app, move |path| send.send(path).unwrap(), &view,
            || panic!("use the Library outline"), |_, _| {});
        app.invoke_title_crumb(0, parent.to_string_lossy().as_ref().into());
        let opened = recv.try_recv().unwrap();
        assert_eq!(opened, parent);
        // The ordinary open has replaced the photo view's list by the time the new roll starts.
        photo_view(&view, &memory, &opened, "p000000");
        frames_until(&app, &view, &opened, 2 * PER, 2);
        assert_eq!(view.borrow().outlined_rank(), None, "neither the parent nor x owns the browsed photo");
        let other = view.borrow().shown_snapshot().unwrap().order.photos[5];
        if move_away { view.borrow_mut().overview_move(&app, 5); }
        tree.open();
        until_finished(&app, &view, &opened);
        let wanted = if move_away { other } else { key_of(&view, &child, PHOTO) };
        let snapshot = view.borrow().shown_snapshot().unwrap();
        assert_eq!(view.borrow().outlined_rank(), Some(snapshot.order.ranks[&wanted]));
        if !move_away { assert!(off_centre(&app, &view, wanted).abs() < 0.5); }
        assert!(app.get_library_mounted());
        library(&app, false);
        let _ = view.borrow_mut().frame(&app, None);
    }
}

/// A combined Library's last name is the photo's own folder, below the active root.
#[test]
fn library_parent_crumb_opens_the_outlined_photos_own_folder_from_a_wider_list() {
    let app = boot(1600.0, 900.0);
    let parent = root();
    let child = parent.join("b").join("y");
    let tree = Deep::new(&parent, PER, false);
    let view = within_at(&app, &tree, child.clone(), listed(&child, &format!("{PHOTO}.jpg")));
    until_finished(&app, &view, &parent);
    assert_eq!(target(&view), Some(Some(key_of(&view, &child, PHOTO))));

    let (send, recv) = std::sync::mpsc::channel();
    crate::library_bridge::wire_title_crumb(&app, move |path| send.send(path).unwrap(), &view,
        || panic!("use the Library outline"), |_, _| {});
    app.invoke_title_crumb(0, child.to_string_lossy().as_ref().into());
    let opened = recv.try_recv().unwrap();
    assert_eq!(opened, child);
    // The photo itself was opened in this folder. The normal resolver has
    // finished, but an explicit reopen keeps the old roll visible until its
    // worker sends the new listing. Exercise frame_title's post-frame cleanup.
    let mut pending = crate::support::PendingReopen::default();
    pending.start(17, None);
    let now = Instant::now();
    assert!(!pending.holds_crumb(18, now), "a superseding request cancels the old target");
    assert!(!pending.holds_crumb(17, now + Duration::from_secs(31)), "a failed reload expires");
    for _ in 0..2 {
        tick(&app, &view, Some(&parent));
        view.borrow_mut().settle_crumb(false, || pending.holds_crumb(17, now));
    }
    assert_eq!(pending.take_landing(17), Some(None));
    tick(&app, &view, Some(&opened));
    view.borrow_mut().settle_crumb(false, || pending.holds_crumb(17, now));
    frames_until(&app, &view, &opened, PER, 2);
    assert_eq!(view.borrow().outlined_rank(), Some(100));
    assert!(off_centre(&app, &view, key_of(&view, &child, PHOTO)).abs() < 0.5);
    library(&app, false);
    let _ = view.borrow_mut().frame(&app, None);
}

/// (b) THE ROLL STANDS AT THE PHOTO ONCE ITS FOLDER IS IN THE SNAPSHOT, AND STAYS AT THE TOP UNTIL THEN: the photo of
/// "Event 02" (a folder inside "2026", the roll's) is found by its folder and name when "Event 02" arrives, and the
/// roll stands there, its row centred; no search runs after that, also at a new snapshot.
///
/// FALSIFIER: `roll_stand.rs` `rank`: the search limited to the roll's own folder (`photo_in` asked only for the
/// root's path): the photo is never found, the roll stays at its top.
#[test]
fn the_photo_in_a_folder_inside_the_roll_is_found_once_that_folder_arrives() {
    let app = boot(1600.0, 900.0);
    let (view, tree, r, o) = within_view(&app);
    frames_until(&app, &view, &r, 2 * PER, 10);
    assert_eq!((target(&view), view.borrow().pos(&app)), (Some(None), 0.0), "not found while \"Event 02\" is not in: the top");
    tree.open();
    let end = Instant::now() + Duration::from_secs(60);
    while !matches!(target(&view), Some(Some(_))) || view.borrow().shown_snapshot().is_none_or(|s| s.progress != Progress::Finished) {
        let _ = view.borrow_mut().frame(&app, Some(&r));
        flush();
        assert!(Instant::now() < end, "the photo never found");
    }
    let key = key_of(&view, &o, PHOTO);
    assert_eq!(target(&view), Some(Some(key)));
    let off = off_centre(&app, &view, key);
    assert!(off.abs() < 0.5, "the roll stands at the photo (off by {off})");
    let (found, revision) = (POINT_SEARCHES.with(Cell::get), shown_revision(&view));
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    flush();
    let end = Instant::now() + Duration::from_secs(20);
    while shown_revision(&view) == revision {
        let _ = view.borrow_mut().frame(&app, Some(&r));
        flush();
        assert!(Instant::now() < end, "no new snapshot after the resize");
    }
    assert_eq!(POINT_SEARCHES.with(Cell::get), found, "no search after the photo is found");
    library(&app, false);
    let _ = view.borrow_mut().frame(&app, None);
}

/// THE SEARCH RUNS ONCE PER NEW SNAPSHOT WHILE THE FOLDER IS NOT IN, NEVER PER FRAME: sixty frames with "Event 02"
/// held make no more passes than the snapshots the roll showed (and one).
///
/// FALSIFIER: `roll_view.rs` `frame`: the stand asked at every frame (`if fresh || .. || shifted` → `|| true`).
#[test]
fn while_the_folder_is_not_in_the_search_runs_once_per_new_snapshot_not_per_frame() {
    let app = boot(1600.0, 900.0);
    let (view, tree, r, _) = within_view(&app);
    let revisions = frames_until(&app, &view, &r, 2 * PER, 60);
    let searches = POINT_SEARCHES.with(Cell::get);
    assert!(searches >= 1 && searches <= revisions.len() + 1, "{searches} passes for {} snapshots", revisions.len());
    tree.open();
    library(&app, false);
    let _ = view.borrow_mut().frame(&app, None);
}

/// (a) AND (b): THE PRESS IN A HIGHER FOLDER'S MENU WHILE A PHOTO SHOWS. The Library shows "2026" at once; no folder is
/// opened the ordinary way (the rig fails the row at one) and the photo view's open folder stays "Event 02"; the roll's
/// target is the photo shown; the roll stays at its top while "Event 02" has not arrived, the search running once per
/// new snapshot and not per frame; once it arrives the roll stands at the photo (its row centred), and no search runs
/// after that.
///
/// FALSIFIER: `folder_opening.rs` `on_row_menu_library`: the higher folder's press back to `onto(&a, target)` (a
/// folder opened the ordinary way). (The search's own breaks are the two rows above.)
#[test]
fn a_higher_folders_show_in_library_view_stands_at_the_photo_shown_and_opens_nothing() {
    let app = boot(1600.0, 900.0);
    let tree = Deep::new(&root(), PER, true);
    let (view, memory, _) = rig_with(&app, &tree, Box::new(|_, _| panic!("a photo opened")));
    let (p, _) = pressed_and_found(&app, view, memory, tree);
    assert!(roll_open::above_live());
    assert_eq!(p.memory.open_folder.borrow().as_deref(), Some(p.o.as_path()), "the photo view still on \"Event 02\"");
}

/// (c): BACK TO THE PHOTO VIEW, AND THE LIBRARY HALF AGAIN. The Photo half: nothing opens, the photo view's folder is
/// still "Event 02", the roll on "2026" is kept (parked) and the photo shown is still found by its folder. The Library
/// half: the same roll on "2026" (its walk not run again), still at the photo. Then the open folder's own buttons
/// (the Folders panel's "Show all in library", and "Show in library view" in the menu of "Event 02") end it: the
/// Library on "Event 02", at the photo shown, with the photo view's own order again; "2026" had its own remembered
/// order.
///
/// FALSIFIERS: `roll_open.rs` `end_above` not called in `folder_opening.rs` `pair` (the Library stays on "2026");
/// `library_above` not giving the roll the folder's order (the Library on "2026" in "Event 02"'s order); `end_above`
/// not giving it back (the Library on "Event 02" in "2026"'s order).
#[test]
fn back_to_the_photo_view_and_again_keeps_the_library_on_the_higher_folder_until_the_open_folders_own_button() {
    let app = boot(1600.0, 900.0);
    app.set_sort_cap_custom(20);
    let tree = Deep::new(&root(), PER, true);
    let (view, memory, _) = rig_with(&app, &tree, Box::new(|_, _| panic!("a photo opened")));
    // "2026" remembers its own order; the photo view (and so the roll) has "Event 02"'s.
    memory.sort_lru.borrow_mut().push((root().display().to_string(), "name.desc".to_string()));
    app.set_sort_desc(false);
    app.set_roll_folder_sort_desc(false);
    let (p, key) = pressed_and_found(&app, view, memory, tree);
    let (view, o, r) = (&p.view, p.o.as_path(), p.r.as_path());
    assert!(app.get_roll_folder_sort_desc() && !app.get_sort_desc(), "the Library on \"2026\" in its own order; the photo view keeps its own");
    // The Photo half.
    library(&app, false);
    for _ in 0..3 { tick(&app, view, Some(o)); }
    assert_eq!(p.memory.open_folder.borrow().as_deref(), Some(o), "the photo view still on \"Event 02\"");
    assert_eq!(view.borrow().folder().as_deref(), Some(r), "the roll on \"2026\" kept while the photo view shows");
    assert!(roll_open::above_live());
    // The Library half again: the same roll, at the same photo.
    let lists = p.tree.lists.load(Ordering::SeqCst);
    library(&app, true);
    for _ in 0..3 { tick(&app, view, Some(o)); }
    assert_eq!(view.borrow().folder().as_deref(), Some(r), "the Library on \"2026\" again");
    assert_eq!(p.tree.lists.load(Ordering::SeqCst), lists, "its walk not run again");
    assert_eq!(target(view), Some(Some(key)));
    let off = off_centre(&app, view, key);
    assert!(off.abs() < 0.5, "still at the photo (off by {off})");
    // The Folders panel's "Show all in library" over the photo view: the Library on "Event 02", at the photo.
    for own in ["Show all in library", "the menu of \"Event 02\""] {
        library(&app, false);
        tick(&app, view, Some(o));
        if own == "Show all in library" { app.invoke_show_all_in_library(); } else { press(&app, o); }
        assert!(app.get_library_view(), "{own}: the Library shows");
        assert!(!roll_open::above_live(), "{own}: the Library on \"2026\" ended");
        let end = Instant::now() + Duration::from_secs(60);
        while !(view.borrow().folder().as_deref() == Some(o) && matches!(target(view), Some(Some(_)))) {
            tick(&app, view, Some(o));
            assert!(Instant::now() < end, "{own}: the Library never stood on \"Event 02\" at the photo");
        }
        assert!(!app.get_roll_folder_sort_desc(), "{own}: the roll has the photo view's order again");
        let key = key_of(view, o, PHOTO);
        assert_eq!(target(view), Some(Some(key)), "{own}: at the photo shown");
        // "2026" again, for the next button.
        library(&app, false);
        tick(&app, view, Some(o));
        press(&app, r);
        let end = Instant::now() + Duration::from_secs(60);
        while view.borrow().folder().as_deref() != Some(r) {
            tick(&app, view, Some(o));
            assert!(Instant::now() < end, "\"2026\" again");
        }
    }
}

/// (e) BACK TWICE AFTER THE HIGHER FOLDER'S LIBRARY (Codex review 140, finding 1). With a photo of "Event 02" shown,
/// the person opens the Library (the switch's Library half: the Library on "Event 02"), goes back to the photo (the
/// Photo half), then "Show in library view" in the menu of "2026" (the Library on "2026", nothing opened). Back: the
/// photo again. Back again: the Library on "EVENT 02", as it was left, not on "2026" (the Library above has ended), and
/// nothing is opened the ordinary way (the rig fails the row at one); the chain stands at that place, Forward still
/// lit. Forward twice: the photo, then the Library on "2026" again, the chain at its end. Back and Forward are the
/// window's own (`folder_opening::wire_nav`); the chain looks at the window after each tick as `frame_title` does.
///
/// FALSIFIER: `folder_opening.rs` `wire_nav`: `same` as the folders' equality alone (without
/// `roll_open::switch_library`): the second Back takes the switch's Library half, which shows "2026" again.
#[test]
fn back_twice_after_a_higher_folders_library_shows_the_open_folders_library_and_forward_the_higher_ones() {
    use crate::folder_opening::front_nav::{look_at_window, photo_side, place_now, Place};
    let app = boot(1600.0, 900.0);
    let tree = Deep::new(&root(), PER, false);
    let (view, memory, _) = rig_with(&app, &tree, Box::new(|_, _| panic!("a photo opened")));
    // The title bar's switch, both halves, as `main.rs` answers them.
    let w = app.as_weak();
    app.on_toolbar_action(move |action, _, _| {
        if let Some(a) = w.upgrade() {
            match action.as_str() { "library" => a.set_library_view(true), "photo-view" => a.set_library_view(false), _ => {} }
        }
    });
    let (r, o) = (root(), root().join("b").join("y"));
    let shown = o.join(format!("{PHOTO}.jpg"));
    photo_view(&view, &memory, &o, PHOTO);
    // A tick, then the chain's look at the window (`library_bridge::frame_title`'s order).
    let step = || {
        tick(&app, &view, Some(&o));
        let installed = crate::library_open::library_installed();
        let above = roll_open::library_above(&app, Some(&o), installed);
        let kept = view.borrow().folder();
        let library = library_folder(Some(&o), installed, kept.as_deref(), above.as_ref().map(|(f, _)| &**f));
        look_at_window(&app, &memory.front, false, place_now(&app, Some(&o), library, installed, Some(&shown)),
            photo_side(&app, Some(&o), library, installed, Some(&shown)));
    };
    let until_on = |folder: &Path, what: &str| {
        let end = Instant::now() + Duration::from_secs(60);
        while view.borrow().folder().as_deref() != Some(folder) {
            step();
            assert!(Instant::now() < end, "never: {what}");
        }
        for _ in 0..3 { step(); }
    };
    let here = || memory.front.borrow().history.here().cloned();
    let photo = Place::photo(&o, Some(&shown));
    step();
    assert_eq!(here(), Some(photo.clone()));
    app.invoke_toolbar_action("library".into(), 0., 0.);
    until_on(&o, "the Library on \"Event 02\"");
    assert_eq!(here(), Some(Place::library(&o, false, 0)));
    app.invoke_toolbar_action("photo-view".into(), 0., 0.);
    step();
    assert_eq!(here(), Some(photo.clone()));
    press(&app, &r);
    until_on(&r, "the Library on \"2026\"");
    assert!(roll_open::above_live());
    assert_eq!(here(), Some(Place::library(&r, false, 0)));
    // Back: the photo.
    app.invoke_nav_back();
    flush();
    step();
    assert!(!app.get_library_view(), "the first Back shows the photo view");
    assert_eq!(here(), Some(photo.clone()));
    // Back again: the Library on "Event 02".
    app.invoke_nav_back();
    flush();
    assert!(app.get_library_view(), "the second Back shows the Library");
    assert!(!roll_open::above_live(), "the second Back ends the Library on \"2026\"");
    until_on(&o, "the second Back's Library on \"Event 02\"");
    assert_eq!(memory.open_folder.borrow().as_deref(), Some(o.as_path()), "nothing opened: the photo view still on \"Event 02\"");
    assert_eq!(here(), Some(Place::library(&o, false, 0)), "the chain stands at the Library on \"Event 02\"");
    assert!(memory.front.borrow().history.can_forward(), "Forward is still lit");
    // Forward twice: the photo, then the Library on "2026".
    app.invoke_nav_forward();
    flush();
    step();
    assert!(!app.get_library_view(), "the first Forward shows the photo view");
    assert_eq!(here(), Some(photo));
    app.invoke_nav_forward();
    flush();
    assert!(app.get_library_view() && roll_open::above_live(), "the second Forward shows the Library on \"2026\" again");
    until_on(&r, "the second Forward's Library on \"2026\"");
    assert_eq!(here(), Some(Place::library(&r, false, 0)));
    assert!(!memory.front.borrow().history.can_forward(), "the chain at its end");
    library(&app, false);
    let _ = view.borrow_mut().frame(&app, None);
}

/// (d): A PHOTO OPENED FROM THAT LIBRARY LANDS AS TODAY, through the click's own way into the real opening engine: the
/// photo view gets the Library's list of "2026" (every photo of it), at that photo, and switches to the photo view; the
/// Library on "2026" over the ordinary list is over (the photo view's list is the Library's now), and the Library is
/// still on "2026" (its roll's folder, as for any list the Library opened).
///
/// FALSIFIER: `roll_open.rs` `library_above`: the state kept when the photo view's list is the Library's (`!library_list
/// &&` dropped): it still says the Library is above the ordinary list.
#[test]
fn a_photo_opened_from_that_library_lands_as_from_any_library() {
    let app = boot(1600.0, 900.0);
    let opening = Rc::new(RefCell::new(OpenSession::for_counter_test()));
    crate::library_open::bind(&opening);
    crate::library_open::install_context(false, Default::default(), Default::default());
    let tree = Deep::new(&root(), PER, true);
    let (view, memory, open) = rig_with(&app, &tree, Box::new(crate::library_open::open_at_rank));
    let real = Rc::new(Real { opening, current: Cell::new(None), window: RefCell::default(), landings: Cell::new(0), paused: Cell::new(false) });
    let (p, _) = pressed_and_found(&app, view, memory, tree);
    let (view, o, r) = (&p.view, p.o.as_path(), p.r.as_path());
    let shown = view.borrow().shown_snapshot().unwrap().clone();
    let other = key_of(view, &r.join("a"), "p000007");
    open(shown.clone(), shown.order.ranks[&other]);
    let end = Instant::now() + Duration::from_secs(60);
    while real.landings.get() == 0 {
        app_tick(&app, view, &real, Some(o));
        assert!(Instant::now() < end, "the open never landed");
    }
    app_tick(&app, view, &real, Some(o));
    assert!(!app.get_library_view(), "the photo view shows");
    assert_eq!(real.current.get(), Some(other), "at the photo opened");
    assert_eq!(real.total(), 3 * PER, "the Library's list of \"2026\": every photo of it");
    assert!(!roll_open::above_live(), "the photo view's list is the Library's now");
    assert_eq!(view.borrow().folder().as_deref(), Some(r), "the Library's roll still on \"2026\"");
    crate::library_open::install_context(false, Default::default(), Default::default());
}

/// What the order reader of the rows below does with each read (`roll_open::READER`, in place of the worker).
#[derive(Clone, Copy)]
enum Worker {
    /// Its reply waits: the row keeps the sender (in [`Replies`]) and answers when it likes, or never.
    Stalls,
    /// It ends without a reply.
    EndsSilent,
    /// It cannot be started.
    CannotStart,
}

/// The reads of a stalled reader, in order: the folder read and the sender of its reply.
type Replies = Rc<RefCell<Vec<(PathBuf, std::sync::mpsc::Sender<((SortMethod, bool), bool)>)>>>;

fn reader(worker: &Rc<Cell<Worker>>) -> Replies {
    let (replies, worker) = (Replies::default(), worker.clone());
    let r = replies.clone();
    roll_open::READER.with(|x| *x.borrow_mut() = Some(Box::new(move |dir| {
        let (send, receive) = std::sync::mpsc::channel();
        match worker.get() {
            Worker::Stalls => r.borrow_mut().push((dir.to_owned(), send)),
            Worker::EndsSilent => drop(send),
            Worker::CannotStart => return Err(io::ErrorKind::OutOfMemory.into()),
        }
        Ok(receive)
    })));
    replies
}

fn wait(wait: Option<Duration>) {
    roll_open::ORDER_WAIT.with(|w| w.set(wait));
}

/// Back to a higher folder's Timeline while its saved order is still being read must leave Forward to the photo.
#[test]
fn history_182_back_to_a_higher_timeline_with_a_late_order_keeps_forward() {
    use crate::folder_opening::front_nav::{look_at_window, photo_side, place_now, Place};

    let app = boot(1600., 900.);
    let (view, memory, parent, child) = order_rig(&app);
    let replies = reader(&Rc::new(Cell::new(Worker::Stalls)));
    wait(Some(Duration::from_secs(3600)));
    RollView::wire_timeline(&app, &view);
    let w = app.as_weak();
    app.on_toolbar_action(move |action, _, _| {
        if let Some(app) = w.upgrade() {
            match action.as_str() {
                "library" => app.set_library_view(true),
                "photo-view" => app.set_library_view(false),
                _ => {}
            }
        }
    });
    let file = child.join(format!("{PHOTO}.jpg"));
    let step = || {
        tick(&app, &view, Some(&child));
        let kept = view.borrow().folder();
        let above = roll_open::library_above(&app, Some(&child), false);
        let library = library_folder(Some(&child), false, kept.as_deref(), above.as_ref().map(|(f, _)| &**f));
        look_at_window(&app, &memory.front, false, place_now(&app, Some(&child), library, false, Some(&file)),
            photo_side(&app, Some(&child), library, false, Some(&file)));
    };
    let answer = || {
        let (folder, reply) = replies.borrow_mut().pop().expect("the parent's order was requested");
        assert_eq!(folder, parent);
        reply.send(((SortMethod::Name, true), true)).unwrap();
    };
    let here = || memory.front.borrow().history.here().cloned();
    let timeline = Place::library(&parent, true, 0);
    let photo = Place::photo(&child, Some(&file));
    press(&app, &parent);
    answer();
    step();
    app.invoke_roll_pick_timeline(true);
    app.invoke_roll_pick_level(0);
    step();
    assert_eq!(here(), Some(timeline.clone()));
    // A child photo is opened the ordinary way. That open ends the parent override and shows Photo View.
    roll_open::end_above(&app);
    library(&app, false);
    step();
    assert_eq!(here(), Some(photo.clone()));

    app.invoke_nav_back();
    for _ in 0..3 { step(); }
    assert!(app.get_library_mounted() && !app.get_roll_timeline(), "the order reply is still held");
    assert_eq!(here(), Some(photo.clone()), "the provisional Folder view has not completed this trip");
    answer();
    step();
    assert_eq!(here(), Some(timeline));
    assert!(app.get_nav_forward_on(), "returning to Timeline cut Forward to the photo");
    app.invoke_nav_forward();
    step();
    assert_eq!(here(), Some(photo));
    assert!(!app.get_library_mounted());
    roll_open::end_above(&app);
    roll_open::READER.with(|reader| *reader.borrow_mut() = None);
    wait(None);
}

/// The roll's order and review data flag, as the window's settings give them to it.
fn roll_order(app: &ui::MainWindow) -> (SortMethod, bool, bool) {
    (SortMethod::from_i32(app.get_roll_folder_sort_method()), app.get_roll_folder_sort_desc(), app.get_roll_root_has_journal())
}

/// A photo of "Event 02" shown, "Event 02"'s order in the roll (by name, up, with review data), and "2026" remembered
/// by name, down, in the remembered list (its order without the disk). No folder of the tree is held.
fn order_rig(app: &ui::MainWindow) -> (Rc<RefCell<RollView>>, FolderMemory, PathBuf, PathBuf) {
    app.set_sort_cap_custom(20);
    let tree = Deep::new(&root(), PER, false);
    let (view, memory, _) = rig_with(app, &tree, Box::new(|_, _| panic!("a photo opened")));
    memory.sort_lru.borrow_mut().push((root().display().to_string(), "name.desc".to_string()));
    app.set_sort_desc(false);
    app.set_roll_folder_sort_method(SortMethod::Name.as_i32());
    app.set_roll_folder_sort_desc(false);
    app.set_roll_root_has_journal(true);
    let (r, o) = (root(), root().join("b").join("y"));
    photo_view(&view, &memory, &o, PHOTO);
    (view, memory, r, o)
}

/// Ticks until the roll on `r` shows a snapshot.
fn until_shown(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, r: &Path, o: &Path, what: &str) {
    let end = Instant::now() + Duration::from_secs(60);
    while !(view.borrow().folder().as_deref() == Some(r) && view.borrow().shown_snapshot().is_some()) {
        tick(app, view, Some(o));
        assert!(Instant::now() < end, "{what}: the roll on \"2026\" never started");
    }
}

/// FIX124 F1: A FOLDER'S ORDER THAT DOES NOT COME DOES NOT LEAVE THE LIBRARY EMPTY. While the reply may come the roll
/// waits (the healthy case: the folder's own order arrives before the roll starts); once the wait is over (the rows'
/// bound) the roll on "2026" starts with "2026"'s order without the disk (the remembered list: by name, down) and an
/// unread folder's review data flag (none). The reply that comes after that changes nothing.
///
/// FALSIFIER: `roll_open.rs` `OrderRead::poll`: the bound's arm never answers (the roll never starts).
#[test]
fn a_folders_order_that_never_comes_starts_the_roll_with_its_fallback_and_a_late_one_changes_nothing() {
    let app = boot(1600.0, 900.0);
    let (view, _memory, r, o) = order_rig(&app);
    let replies = reader(&Rc::new(Cell::new(Worker::Stalls)));
    wait(Some(Duration::from_secs(3600)));
    press(&app, &r);
    for _ in 0..20 { tick(&app, &view, Some(&o)); }
    assert!(view.borrow().folder().is_none(), "the roll waits while the folder's order may still come");
    assert_eq!(roll_order(&app), (SortMethod::Name, false, true), "the open folder's order meanwhile");
    wait(Some(Duration::ZERO));
    tick(&app, &view, Some(&o));
    assert_eq!(roll_order(&app), (SortMethod::Name, true, false), "\"2026\"'s order without the disk, and no review data");
    until_shown(&app, &view, &r, &o, "after the wait");
    let (dir, send) = replies.borrow_mut().pop().expect("the folder was read");
    assert_eq!(dir, r, "the read was of \"2026\"");
    let _ = send.send(((SortMethod::Taken, false), true)); // the read was dropped at the fallback: nobody takes it
    for _ in 0..10 { tick(&app, &view, Some(&o)); }
    assert_eq!(roll_order(&app), (SortMethod::Name, true, false), "the late reply changes nothing");
    roll_open::READER.with(|x| *x.borrow_mut() = None);
    wait(None);
}

/// FIX124 F1: A SORT THE PERSON PICKED IN THAT LIBRARY WHILE THE ORDER WAS READ STAYS. The pick (as the Library's
/// sort pick makes it: `roll_open::sort_picked`, then the roll's settings) is not replaced by the folder's order that
/// comes after it; the review data flag is the folder's.
///
/// FALSIFIER: `roll_open.rs` `library_above`: the order applied whatever the pick (`if !live.picked` dropped).
#[test]
fn a_sort_picked_while_the_folders_order_is_read_stays() {
    let app = boot(1600.0, 900.0);
    let (view, _memory, r, o) = order_rig(&app);
    let replies = reader(&Rc::new(Cell::new(Worker::Stalls)));
    wait(Some(Duration::from_secs(3600)));
    press(&app, &r);
    for _ in 0..5 { tick(&app, &view, Some(&o)); }
    roll_open::sort_picked();
    app.set_roll_folder_sort_method(SortMethod::Size.as_i32());
    app.set_roll_folder_sort_desc(true);
    let (_, send) = replies.borrow_mut().pop().expect("the folder was read");
    send.send(((SortMethod::Taken, false), true)).expect("the reply");
    until_shown(&app, &view, &r, &o, "after the reply");
    assert_eq!(roll_order(&app), (SortMethod::Size, true, true), "the person's pick stays; the folder's review data flag");
    roll_open::READER.with(|x| *x.borrow_mut() = None);
    wait(None);
}

/// FIX124 F1: A WORKER THAT ENDS WITHOUT A REPLY, OR CANNOT BE STARTED, GIVES THAT FOLDER'S FALLBACK, never the order
/// and flag left from another folder: "Event" (`R/b`, a folder above the open one too) is shown first and its own order
/// comes (by date taken, up, with review data); then "2026"'s read fails each way, and the roll on "2026" starts at once
/// with "2026"'s order without the disk (by name, down) and no review data.
///
/// FALSIFIER: `roll_open.rs` `OrderRead::poll`: no answer when the worker ended or could not start (the
/// `Disconnected` arm and the `receive: None` arm return `None`): the roll on "2026" never starts.
#[test]
fn a_worker_that_ends_without_a_reply_or_cannot_start_gives_that_folders_fallback() {
    let app = boot(1600.0, 900.0);
    let (view, _memory, r, o) = order_rig(&app);
    let b = r.join("b");
    for kind in [Worker::EndsSilent, Worker::CannotStart] {
        let worker = Rc::new(Cell::new(Worker::Stalls));
        let replies = reader(&worker);
        wait(Some(Duration::from_secs(3600)));
        library(&app, false);
        tick(&app, &view, Some(&o));
        press(&app, &b);
        tick(&app, &view, Some(&o));
        let (_, send) = replies.borrow_mut().pop().expect("\"Event\" was read");
        send.send(((SortMethod::Taken, false), true)).expect("the reply");
        until_shown(&app, &view, &b, &o, "\"Event\"");
        assert_eq!(roll_order(&app), (SortMethod::Taken, false, true), "\"Event\"'s own order");
        worker.set(kind);
        library(&app, false);
        tick(&app, &view, Some(&o));
        press(&app, &r);
        tick(&app, &view, Some(&o));
        assert_eq!(roll_order(&app), (SortMethod::Name, true, false), "\"2026\"'s fallback, not \"Event\"'s order");
        until_shown(&app, &view, &r, &o, "the failed read");
    }
    roll_open::READER.with(|x| *x.borrow_mut() = None);
    wait(None);
}

/// FIX124 F1: THE SAME HIGHER FOLDER PRESSED AGAIN WHILE ITS READ IS STALLED READS IT AGAIN: the second press starts a
/// fresh read, and its reply gives the roll the folder's own order (the first read's dead receiver is not kept).
///
/// FALSIFIER: `roll_open.rs` `show_above`: the same folder returns at once whatever its read (`&& since.is_none()`
/// dropped): no second read, the roll never starts.
#[test]
fn the_same_folder_pressed_again_while_its_read_is_stalled_reads_it_again() {
    let app = boot(1600.0, 900.0);
    let (view, _memory, r, o) = order_rig(&app);
    let replies = reader(&Rc::new(Cell::new(Worker::Stalls)));
    wait(Some(Duration::from_secs(3600)));
    press(&app, &r);
    for _ in 0..5 { tick(&app, &view, Some(&o)); }
    library(&app, false);
    tick(&app, &view, Some(&o));
    press(&app, &r);
    assert_eq!(replies.borrow().len(), 2, "the second press read the folder again");
    let (_, send) = replies.borrow_mut().pop().expect("the second read");
    send.send(((SortMethod::Taken, true), true)).expect("the reply");
    until_shown(&app, &view, &r, &o, "the second read's reply");
    assert_eq!(roll_order(&app), (SortMethod::Taken, true, true), "\"2026\"'s own order, from the second read");
    roll_open::READER.with(|x| *x.borrow_mut() = None);
    wait(None);
}

/// Frames of the roll on `r` until its walk is over, then a few more.
fn until_finished(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, r: &Path) {
    let end = Instant::now() + Duration::from_secs(60);
    while view.borrow().shown_snapshot().is_none_or(|s| s.progress != Progress::Finished) {
        let _ = view.borrow_mut().frame(app, Some(r));
        flush();
        assert!(Instant::now() < end, "the walk never ended");
    }
    for _ in 0..5 {
        let _ = view.borrow_mut().frame(app, Some(r));
        flush();
    }
}

/// FIX124 F2 (a): TWO FOLDERS WHOSE NAMES DIFFER ONLY BY LETTER CASE, EACH WITH A PHOTO OF THE SAME NAME: the roll
/// stands at the photo in the folder of the photo's exact path ("b/y"), also when the other ("b/Y", the same folder by
/// Windows's comparison of names) arrives first: while "b/y" has not arrived the roll is at its top, the photo not
/// found.
///
/// FALSIFIER: `roll_stand.rs` `photo_within`: a folder that matches only by `row_menu::same_folder` taken while the
/// walk runs (its `Walking` arm removed): the roll stands at "b/Y"'s photo while "b/y" is on its way (on Windows).
#[test]
fn of_two_folders_differing_only_by_case_the_roll_stands_in_the_exact_one_even_when_the_other_comes_first() {
    let app = boot(1600.0, 900.0);
    let r = root();
    let tree = Deep::with(&r, PER, &[("", false, &["a", "b"], false), ("a", true, &[], false), ("b", false, &["Y", "y"], false),
        ("b/Y", true, &[], false), ("b/y", true, &[], false)], Some("b/y"));
    let o = r.join("b").join("y");
    let view = within_at(&app, &tree, o.clone(), listed(&o, &format!("{PHOTO}.jpg")));
    frames_until(&app, &view, &r, 2 * PER, 10);
    assert!(view.borrow().shown_snapshot().is_some_and(|s| s.folders.values().any(|n| *n.path == r.join("b").join("Y"))),
        "\"b/Y\" arrived first");
    assert_eq!((target(&view), view.borrow().pos(&app)), (Some(None), 0.0), "not found while \"b/y\" is on its way: the top");
    tree.open();
    until_finished(&app, &view, &r);
    let key = key_of(&view, &o, PHOTO);
    assert_eq!(target(&view), Some(Some(key)), "the photo of \"b/y\", the exact folder");
    library(&app, false);
    let _ = view.borrow_mut().frame(&app, None);
}

/// FIX124 F2 (a): A FOLDER THAT MATCHES THE PHOTO'S ONLY BY ANOTHER SPELLING OF ITS PATH (letter case, on Windows) IS
/// TAKEN ONLY ONCE THE WALK IS OVER: the photo shown is in "b/Y" as the photo view spells it, the walk lists it as
/// "b/y"; while another folder ("a") is still on its way, the roll is at its top; once the walk is over it stands
/// there.
///
/// FALSIFIER: `roll_stand.rs` `photo_within`: another spelling taken while the walk runs (its `Walking` arm removed:
/// found before "a" arrives).
#[cfg(windows)]
#[test]
fn a_folder_matching_only_by_another_spelling_is_taken_once_the_walk_is_over() {
    let app = boot(1600.0, 900.0);
    let r = root();
    let tree = Deep::with(&r, PER, &[("", false, &["a", "b"], false), ("a", true, &[], false), ("b", false, &["y"], false),
        ("b/y", true, &[], false)], Some("a"));
    let spelled = r.join("b").join("Y");
    let view = within_at(&app, &tree, spelled.clone(), listed(&spelled, &format!("{PHOTO}.jpg")));
    frames_until(&app, &view, &r, PER, 10);
    assert_eq!((target(&view), view.borrow().pos(&app)), (Some(None), 0.0), "not taken while the walk runs: the top");
    tree.open();
    until_finished(&app, &view, &r);
    let key = key_of(&view, &r.join("b").join("y"), PHOTO);
    assert_eq!(target(&view), Some(Some(key)), "taken once the walk is over");
}

/// FIX124 F2 (b): A ROW THAT SHARES THE PHOTO'S NAME BUT NOT ITS FILE IS NOT THE PHOTO: the photo view listed its photo
/// "p000100" as the file "p000100.tif.png" (another listing's name for it); the roll's "p000100" in that folder is
/// "p000100.jpg". The photo stays unresolved: the roll at its top, no photo target, also once the walk is over.
///
/// FALSIFIER: `roll_stand.rs` `photo_within`: the row found by name taken without `Sources::prove`.
#[test]
fn a_row_that_shares_the_photos_name_but_not_its_file_is_not_stood_at() {
    let app = boot(1600.0, 900.0);
    let (r, tree) = (root(), Deep::new(&root(), PER, false));
    let o = r.join("b").join("y");
    let view = within_at(&app, &tree, o.clone(), listed(&o, &format!("{PHOTO}.tif.png")));
    until_finished(&app, &view, &r);
    assert_eq!((target(&view), view.borrow().pos(&app)), (None, 0.0), "unresolved: no photo target, the roll at its top");
    // The photo view, then the Library again: the photo is asked for anew with the whole roll in, and still not stood at.
    library(&app, false);
    let _ = view.borrow_mut().frame(&app, Some(&r));
    library(&app, true);
    until_finished(&app, &view, &r);
    assert_eq!((target(&view), view.borrow().pos(&app)), (None, 0.0), "asked again with every folder in: still unresolved");
    library(&app, false);
    let _ = view.borrow_mut().frame(&app, None);
}

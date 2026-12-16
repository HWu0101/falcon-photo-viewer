//! The two required findings of the review of Export from the Library (the brief LIBEXPORTFIX, 27 November 2026): a
//! result that arrives while the Library is not shown leaves the parked roll alone, and a recount belongs to its press.
//! A child module of `library_export_tests.rs` (its rig over real JPEG files, `Win` and `picked`). Each row names the
//! edit that makes it fail.
//!
//! The same session's new listing is counted again and asked again as before: the row
//! `a_list_that_changed_under_the_question_is_counted_again_and_asked_again` (`library_export_tests.rs`) is that case.
use super::*;
use crate::library_saving::LibraryMark;

/// The roll's tick with `root` as the folder the Library must show, then the export's step (as `Win::until` ticks at
/// the rig's own folder).
fn tick_at(rig: &Rig, win: &Win, root: &Path) {
    rig.view.borrow_mut().frame(&rig.app, Some(root));
    flush();
    win.with(rig, le::step);
    rig.app.set_sel_busy(win.busy.load(Ordering::SeqCst));
    flush();
}

/// [`tick_at`] until `done`, at most 30 seconds.
fn until_at(rig: &Rig, win: &Win, root: &Path, what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        tick_at(rig, win, root);
        if done() { return; }
        assert!(Instant::now() < end, "never: {what} (the run stands at {})", win.state.stage_name());
        std::thread::yield_now();
    }
}

/// The roll's frames alone (no export step) with `root` as the folder to show, until its walk of `photos` photos has
/// finished.
fn roll_until_at(rig: &Rig, root: &Path, photos: usize) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        rig.view.borrow_mut().frame(&rig.app, Some(root));
        flush();
        if rig.view.borrow_mut().snapshot().is_some_and(|s| s.order.photos.len() == photos && s.progress == Progress::Finished)
            && rig.view.borrow().shown_snapshot().is_some_and(|s| s.order.photos.len() == photos) {
            return;
        }
        assert!(Instant::now() < end, "never: the roll of {} with {photos} photos", root.display());
        std::thread::yield_now();
    }
}

/// The photo of `shoot`'s row `row` chosen in the shown roll (added to the choice).
fn choose(rig: &Rig, shoot: &str, row: u32) {
    let mut view = rig.view.borrow_mut();
    let s = view.session.as_mut().unwrap();
    let shown = s.shown.clone().unwrap();
    s.choice.sync(&shown);
    s.choice.toggle(&shown, shown.order.photos[rig_rank(&shown, shoot, row)]);
}

/// A photo as (its folder's last part, its row).
type Named = (String, u32);

/// The shown roll's chosen photos and the outlined one.
fn choice_and_outline(rig: &Rig) -> (Vec<Named>, Option<Named>) {
    let view = rig.view.borrow();
    let s = view.session.as_ref().unwrap();
    let shown = s.shown.as_ref().unwrap();
    let name = |key: PhotoKey| (folder_name(&shown.folders[&key.folder].path), key.row);
    let chosen = shown.order.photos.iter().copied().filter(|&key| s.choice.contains(shown, key)).map(name).collect();
    (chosen, s.current.photo(shown).map(name))
}

fn folder_name(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

/// The Library opened on folder a of a rig of four photos a folder (a new roll: its photos lie directly in its top
/// folder), and a/3 picked there with the key; the Picks list made. The folder a.
fn library_on_a_with_a3_picked(rig: &Rig, win: &Win) -> PathBuf {
    let a = rig.tree.root.join("a");
    until_at(rig, win, &a, "a's roll", || {
        rig.view.borrow().folder().is_some_and(|f| &*f == a.as_path())
            && rig.view.borrow().shown_snapshot().is_some_and(|s| s.order.photos.len() == 4 && s.progress == Progress::Finished)
    });
    let rank = rig.rank_of("a", 3);
    rig.outline(rank);
    let end = Instant::now() + Duration::from_secs(10);
    while rig.bits(rank) & 8 == 0 {
        rig.key("p");
        tick_at(rig, win, &a);
        tick_at(rig, win, &a);
        assert!(Instant::now() < end, "never: a/3 picked in a's roll");
    }
    until_at(rig, win, &a, "a's Picks list", || rig.app.get_lib_count_out_col1() >= 1);
    a
}

/// A RESULT WHILE THE PHOTO VIEW IS SHOWN LEAVES THE PARKED ROLL ALONE; THE WALK IS MADE ONCE BACK IN THE LIBRARY: the
/// person presses Export, then opens a photo (the photo view on the Library's list of both folders, the roll parked
/// behind it); the result arrives there: the files are written, the parked roll's session is kept (no walk) and the
/// photo view's star still applies (its binder finds the photo in the parked roll's listing). Back in the Library on the
/// same folder, the wanted walk is made at the first step, once.
///
/// FALSIFIERS (run red): `library_export.rs`, `take_in_new_files`: the branch for a Library not shown removed (the walk
/// is made whatever is shown: the parked session ends and the star does nothing: `fx1`); `step`: `take_in_wanted` not
/// called (the walk is never made back in the Library: `fx2`).
#[test]
fn a_result_while_the_photo_view_is_shown_keeps_the_parked_roll_and_the_walk_is_made_once_back_in_the_library() {
    let (rig, win) = picked_over(disk_rig(&["a", "b"], 3, &["a", "b"]), &[("a", 0), ("b", 1)]);
    rig.app.set_lib_export_dest(1);
    let photo = Photo::over(&rig);
    let sessions = rig.view.borrow().cancelled;
    win.with(&rig, le::go);
    // A photo opened: the photo view is shown, the roll parked.
    library(&rig.app, false);
    win.until(&rig, "the result", |w| w.line().is_some());
    assert!(rig.export_dir("a").join("p000000.jpg").is_file() && rig.export_dir("b").join("p000001.jpg").is_file());
    assert_eq!(rig.view.borrow().cancelled, sessions, "the parked roll's session kept: no walk while the photo view is shown");
    assert_eq!(win.state.walk_wanted().as_deref(), Some(rig.tree.root.as_path()), "the walk only remembered, with its folder");
    let notices = RefCell::new(Vec::new());
    let pos = photo.position("b", "p000002");
    let marked = crate::roll_view::photo_view_mark(&rig.app, &photo.list, &photo.store, &[pos], &[LibraryMark::Rating(3)], "Rating", false, &notices);
    assert!(marked.is_some(), "the photo view's star applies");
    assert_eq!(photo.store.rating_at(pos), 3, "and the photo view shows it");
    for _ in 0..3 {
        rig.frame();
        win.with(&rig, le::step);
    }
    assert_eq!(rig.view.borrow().cancelled, sessions, "still no walk while the photo view is shown");
    // Back in the Library on the same folder: the walk at the first step.
    library(&rig.app, true);
    rig.frame();
    win.with(&rig, le::step);
    assert_eq!(rig.view.borrow().cancelled, sessions + 1, "the wanted walk made at the first step with the Library shown");
    assert_eq!(win.state.walk_wanted(), None);
    rig.until(10);
    for _ in 0..3 {
        rig.frame();
        win.with(&rig, le::step);
    }
    assert_eq!(rig.view.borrow().cancelled, sessions + 1, "once");
}

/// A WANTED WALK IS DROPPED ON ANOTHER FOLDER, AND THAT FOLDER'S ROLL IS UNTOUCHED: the result arrives while the photo
/// view is shown (the walk only wanted); the person then opens folder a the ordinary way (the parked roll ends) and goes
/// to the Library: a roll of a, with its own outline and choice. At the export's step (here after the roll of a is
/// already shown: the rows tick the roll alone until then, so the step meets a shown roll of another folder) the wanted
/// walk is dropped: no walk of a's roll, its choice and outline as they were, never the old roll's (whose outline and
/// choice were in folder a too, so they could be found again there by folder and name).
///
/// FALSIFIER (run red, `fx3`): `library_export.rs`, `take_in_wanted`: the folder check removed (a's roll is walked
/// again).
#[test]
fn a_wanted_walk_is_dropped_when_the_library_shows_another_folder_and_that_roll_is_untouched() {
    let (rig, win) = picked_over(disk_rig(&["a", "b"], 6, &["a", "b"]), &[("a", 0), ("b", 1)]);
    rig.app.set_lib_export_dest(1);
    rig.outline(rig.rank_of("a", 4));
    choose(&rig, "a", 5);
    let photo = Photo::over(&rig);
    win.with(&rig, le::go);
    library(&rig.app, false);
    win.until(&rig, "the result", |w| w.line().is_some());
    drop(photo);
    let a = rig.tree.root.join("a");
    // Folder a opened the ordinary way while the photo view is shown: the parked roll ends.
    rig.view.borrow_mut().frame(&rig.app, Some(&a));
    assert!(rig.view.borrow().session.is_none(), "the parked roll ended");
    library(&rig.app, true);
    roll_until_at(&rig, &a, 8);
    rig.outline(rig.rank_of("a", 1));
    choose(&rig, "a", 2);
    let sessions = rig.view.borrow().cancelled;
    let before = choice_and_outline(&rig);
    assert_eq!(before, (vec![("a".to_owned(), 2)], Some(("a".to_owned(), 1))));
    tick_at(&rig, &win, &a);
    assert_eq!(win.state.walk_wanted(), None, "the wanted walk let go");
    for _ in 0..3 {
        tick_at(&rig, &win, &a);
    }
    assert_eq!(rig.view.borrow().cancelled, sessions, "no walk of the other folder's roll");
    assert_eq!(choice_and_outline(&rig), before, "its choice and outline untouched");
}

/// A FRESH WALK'S PLACE, OUTLINE AND CHOICE NEVER REACH A ROLL OF ANOTHER FOLDER: the result arrives with the Library
/// shown and the walk is made (the session ends, what it carries waits for the new session); before the next roll frame
/// the person opens folder a, so the new session is of a: what was carried is dropped (the old roll's outline and
/// choice, in folder a, are not found again there).
///
/// FALSIFIER (run red, `fx4`): `roll_again.rs`, `take_again`: the folder check removed (the old choice comes back in a's
/// roll).
#[test]
fn a_fresh_walk_s_place_outline_and_choice_never_reach_a_roll_of_another_folder() {
    let (rig, win) = picked_over(disk_rig(&["a", "b"], 6, &["a", "b"]), &[("a", 0), ("b", 1)]);
    rig.app.set_lib_export_dest(1);
    rig.outline(rig.rank_of("a", 4));
    choose(&rig, "a", 5);
    let sessions = rig.view.borrow().cancelled;
    win.with(&rig, le::go);
    win.until(&rig, "the result", |w| w.line().is_some());
    assert_eq!(rig.view.borrow().cancelled, sessions + 1, "the walk made (the Library shown)");
    let a = rig.tree.root.join("a");
    roll_until_at(&rig, &a, 8);
    for _ in 0..3 {
        tick_at(&rig, &win, &a);
    }
    let (chosen, outlined) = choice_and_outline(&rig);
    assert!(chosen.is_empty(), "the old roll's choice not chosen in a's roll ({chosen:?})");
    assert_ne!(outlined, Some(("a".to_owned(), 4)), "the old roll's outline not found again in a's roll");
}

/// THE LIBRARY'S FOLDER CHANGED DURING THE COUNT: with the collision question open over folder a and b's picks, the
/// person opens the Library on folder a (another session) and picks a photo there; their answer's count is refused as
/// changed, and the run is DROPPED: nothing of the other folder's is written, nothing asked, the stage idle; a later
/// press over the new Library works.
///
/// FALSIFIER (run red, `fx5`): `library_export.rs`, `Over::differs`: the session not compared (the recount takes a's
/// list and exports or asks about it).
#[test]
fn a_folder_changed_during_the_count_exports_nothing_of_the_other_folder_and_a_later_press_works() {
    let (rig, win) = picked(&["a", "b"], 4, &[("a", 0), ("b", 1)]);
    rig.app.set_lib_export_dest(1);
    rig.exported(&[("a", 0), ("b", 1)]);
    win.with(&rig, le::go);
    win.until(&rig, "the collision question", |_| rig.app.get_confirm_kind() == 8);
    // The Library opened on folder a while the question waits for its answer (the dialog itself put away for the keys),
    // and a photo picked there.
    rig.app.set_confirm_kind(0);
    let a = library_on_a_with_a3_picked(&rig, &win);
    win.with(&rig, |w| le::answered(w, 2));
    until_at(&rig, &win, &a, "the run's end", || win.state.stage_name() == "idle");
    assert_eq!(rig.app.get_confirm_kind(), 0, "nothing asked about the other folder");
    assert!(win.line().is_none(), "no result: nothing exported ({:?})", win.line());
    assert!(!rig.export_dir("a").join("p000003.jpg").exists(), "nothing of the other folder's written");
    assert!(!win.busy.load(Ordering::SeqCst));
    // A later press over the Library of a works.
    win.with(&rig, le::go);
    until_at(&rig, &win, &a, "the later press's question or result", || win.line().is_some() || rig.app.get_confirm_kind() == 8);
    if rig.app.get_confirm_kind() == 8 {
        rig.app.set_confirm_kind(0);
        win.with(&rig, |w| le::answered(w, 2));
        until_at(&rig, &win, &a, "the later press's result", || win.line().is_some());
    }
    assert!(rig.export_dir("a").join("p000003.jpg").is_file(), "the later press exported a's pick");
}

/// THE TAB CHANGED AND A NEW LISTING ARRIVED: with the collision question open over the Picks tab, the person opens
/// Reviewed and the roll's listing changes (the Timeline); their answer's count is refused as changed, and the run is
/// DROPPED (not counted again over the Reviewed list under the picks' words): nothing asked again, the stage idle.
///
/// FALSIFIER (run red, `fx6`): `library_export.rs`, `Over::differs`: the tab not compared (the recount asks again).
#[test]
fn a_tab_changed_with_a_new_listing_drops_the_run() {
    let (rig, win) = picked(&["a", "b"], 2, &[("a", 0), ("b", 1)]);
    rig.app.set_lib_export_dest(1);
    rig.exported(&[("a", 0), ("b", 1)]);
    win.with(&rig, le::go);
    win.until(&rig, "the question", |_| rig.app.get_confirm_kind() == 8);
    rig.app.set_filter_mode(0);
    // The roll goes to the Timeline (dates first, as the list-changed row does it): a new listing.
    RollView::wire_timeline(&rig.app, &rig.view);
    let snap = rig.shown();
    let dates = snap.order.photos.iter().enumerate()
        .map(|(i, &p)| (p, DateSlot::Known(1_700_000_000 + i as i64 * 86_400), 0)).collect();
    rig.view.borrow().session.as_ref().unwrap().model.dates(dates);
    let end = Instant::now() + Duration::from_secs(20);
    while !rig.view.borrow().shown_snapshot().is_some_and(|s| s.folders.values().all(|n| (0..n.record.len()).all(|i| n.record.date(i) != DateSlot::Unread))) {
        rig.frame();
        assert!(Instant::now() < end, "never: the dates");
    }
    rig.app.invoke_roll_pick_timeline(true);
    let end = Instant::now() + Duration::from_secs(20);
    while !rig.view.borrow().shown_snapshot().is_some_and(|s| s.cut == crate::roll_model::Cut::Timeline(crate::roll_model::TimelineLevel::AllPhotos)) {
        rig.frame();
        assert!(Instant::now() < end, "never: the Timeline");
    }
    rig.app.set_confirm_kind(0);
    win.with(&rig, |w| le::answered(w, 2));
    win.until(&rig, "the run's end", |w| w.state.stage_name() == "idle");
    assert_eq!(rig.app.get_confirm_kind(), 0, "not asked again");
    assert!(win.line().is_none(), "nothing exported ({:?})", win.line());
}

/// WITH ONE PLACE, THE ONE EXPORT FOLDER'S WORDS (the review's optional 8, the owner, 27 November 2026: "the new
/// wording's fine"): a Library whose photos all lie directly in its top folder has one place, which both choices of
/// the switch name; the files-already-there question names that folder's export folder with the one export folder's sentence (never "the
/// export folders of the photos' own folders"), and the result notice is the one export folder's.
///
/// FALSIFIER (run red, `fx7`): `library_export.rs`, `Run::one`: only the switch's one export folder (`split && Root`).
#[test]
fn with_one_place_the_question_and_the_notice_use_the_one_export_folder_s_words() {
    let (rig, win) = picked(&["a", "b"], 4, &[("a", 0)]);
    let a = library_on_a_with_a3_picked(&rig, &win);
    assert!(!rig.app.get_lib_export_split(), "every photo directly in the top folder: one place");
    rig.exported(&[("a", 3)]);
    win.with(&rig, le::go);
    until_at(&rig, &win, &a, "the collision question", || rig.app.get_confirm_kind() == 8);
    // (a/0's pick may or may not have come into a's roll: the count of the set is not this row's.)
    let title = crate::test_rig::confirm_state().published().title.to_string();
    assert!(title.ends_with("would write already exists in the export folder in a"), "the one export folder's sentence ({title})");
    rig.app.set_confirm_kind(0);
    win.with(&rig, |w| le::answered(w, 2));
    until_at(&rig, &win, &a, "the result", || win.line().is_some());
    let line = win.line().unwrap();
    assert!(line.starts_with("Exported ") && line.contains(" into one export folder in a"), "the one export folder's notice ({line})");
    assert_eq!(win.origin().unwrap(), a.display().to_string(), "Show: a's export folder");
}

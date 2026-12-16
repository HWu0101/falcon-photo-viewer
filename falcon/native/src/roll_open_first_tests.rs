//! "SHOW ALL IN PHOTO VIEW" PRESSED WHILE THE LIBRARY SHOWS (the Folders panel's open row over it) OPENS THE LIST'S
//! FIRST PHOTO (`roll_open.rs`, `ask_first` / `first_tick` / `first_open`; the owner, 1 December 2026: "add a photos
//! view button to view them all connected together"). A child module of `roll_view_tests.rs`: its window, its generated
//! tree and its helpers; the engine is the recording one of `roll_open_tests.rs`. The presses where the Library is not
//! shown are `roll_open_unshown_tests.rs`'s.

use super::open::{shown, wired};
use super::*;

use crate::roll_open;
use std::cell::RefCell;

/// One tick as `library_bridge::frame_title` runs it: the roll's frame, then the ask's two steps.
fn tick(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>) {
    view.borrow_mut().frame(app, Some(Path::new("R")));
    roll_open::first_tick(app, &view.borrow(), false, Some(Path::new("R")));
    roll_open::first_open();
    flush();
}

/// THE FIRST PHOTO OPENS ONCE IT IS DECIDED, THROUGH THE CLICK'S OWN WAY IN: asked while one folder of three is still
/// held back and not yet found (the Library folder's folders are not all known, so one could still sort first), nothing
/// opens (80 photos are shown); once it is found and read, the engine is asked once for rank 0 of the shown list, and
/// not again. (When the request ends after the landing: `roll_open_unshown_tests.rs`, with the real engine.)
///
/// FALSIFIER (first_photo.rs `read_before`, seen red): a folder above the first group with folders not yet found
/// counted as decided (`(true, false) => true`): the engine is asked while the third folder is held.
#[test]
fn show_all_in_photo_view_opens_the_first_photo_once_it_is_decided() {
    let app = boot(1600.0, 800.0);
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 40, Some("c"));
    let (view, asked) = wired(&app, &tree, 1);
    library(&app, true);
    roll_open::ask_first(None);
    until(&app, &mut view.borrow_mut(), 80, false);
    for _ in 0..5 {
        tick(&app, &view);
    }
    assert!(asked.borrow().is_empty() && roll_open::first_asked(), "nothing opens while a folder may still sort first");
    tree.open();
    until(&app, &mut view.borrow_mut(), 120, true);
    tick(&app, &view);
    let snap = shown(&view);
    let calls: Vec<usize> = asked.borrow().iter().map(|(s, rank)| { assert!(Arc::ptr_eq(s, &snap)); *rank }).collect();
    assert_eq!(calls, [0], "the list's first photo, once");
    tick(&app, &view);
    assert_eq!(asked.borrow().len(), 1, "and it is not asked again");
}

/// THE LIBRARY LEFT BEFORE THE LIST WAS WHOLE: the ask ends and nothing opens, also when the Library is shown again.
///
/// FALSIFIER (roll_open.rs `first_tick`, seen red): the `!app.get_library_mounted()` arm returns without ending the
/// ask.
#[test]
fn leaving_the_library_ends_the_ask() {
    let app = boot(1600.0, 800.0);
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 40, Some("c"));
    let (view, asked) = wired(&app, &tree, 1);
    library(&app, true);
    roll_open::ask_first(None);
    until(&app, &mut view.borrow_mut(), 80, false);
    library(&app, false);
    tick(&app, &view);
    assert!(!roll_open::first_asked(), "the ask ended with the Library");
    library(&app, true);
    tree.open();
    until(&app, &mut view.borrow_mut(), 120, true);
    tick(&app, &view);
    assert!(asked.borrow().is_empty(), "nothing opens");
}

/// THE ASK BELONGS TO ITS FOLDER (review B, R1): asked on folder R while R's walk goes on, then the person opens folder
/// S in the Library (the roll follows the open folder). When S's list is whole, nothing opens: the ask ended when the
/// Library left R, and it is not taken by S.
///
/// FALSIFIER (roll_open.rs `first_tick`, seen red): the ask's folder compared as always the same
/// (`(Some(folder), Some(at)) => true`): S's first photo opens.
#[test]
fn another_folder_opened_in_the_library_ends_the_ask() {
    let app = boot(1600.0, 800.0);
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 40, Some("c"));
    let (view, asked) = wired(&app, &tree, 1);
    library(&app, true);
    roll_open::ask_first(None);
    until(&app, &mut view.borrow_mut(), 80, false);
    tick(&app, &view);
    assert!(roll_open::first_asked(), "R's walk goes on: the ask waits");
    tree.open();
    let other = Path::new("S");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        view.borrow_mut().frame(&app, Some(other));
        roll_open::first_tick(&app, &view.borrow(), false, Some(other));
        roll_open::first_open();
        flush();
        let on_other = view.borrow().folder().is_some_and(|f| f.as_ref() == other);
        let whole = on_other
            && view.borrow_mut().snapshot().is_some_and(|s| s.order.photos.len() == 120 && s.progress == Progress::Finished);
        if whole { break; }
        assert!(std::time::Instant::now() < end, "S's list never became whole");
        std::thread::yield_now();
    }
    for _ in 0..3 {
        view.borrow_mut().frame(&app, Some(other));
        roll_open::first_tick(&app, &view.borrow(), false, Some(other));
        roll_open::first_open();
        flush();
    }
    assert!(asked.borrow().is_empty(), "nothing opens on the other folder");
    assert!(!roll_open::first_asked(), "the ask is over");
}

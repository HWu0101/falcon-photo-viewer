//! FALCON'S FULL SCREEN OVER THE LIBRARY (the owner, 13 December 2026): question 9, answer B, "Open the photo, leave full
//! screen, and show the panel, grid or filmstrip (one already shown stays shown)", with question 31, answer A (the info
//! panel row stays greyed in the Library, its full screen included), so here for Photo Grid and Filmstrip; question 10,
//! "yes": "leaving full screen is simply leaving full screen, nobody asked for changing the view"; question 12, answer B:
//! "For a photo, show the photo view with it and stay in full screen". `roll_menubar.rs` (`open_acts`), `view_rows.rs`
//! (`act`, `leave_full_screen`), `photo_menu.rs` (`act`, the Immersive row over the Library), `roll_stand.rs`
//! (`drop_resolved`). A child of `roll_view_rows_tests.rs`, on its rig and helpers (`menu_rig`, `record`, `land`, `back`,
//! `bar`, `press`). Falcon's full screen is entered and left here by stand-ins of `toggle-fullscreen` and `exit-immersive`
//! that switch `immersive` as their handlers do (`window_chrome.rs`; the window's geometry, the handlers' own, is not run)
//! and record each call. The photo view's own full screen: `photo_menu_full_screen_tests.rs`. Each row names the edit
//! that makes it fail.
use super::*;

/// `toggle-fullscreen` and `exit-immersive` as their handlers end, each call recorded in `log` (after [`record`], whose
/// `toggle-fullscreen` recorder this replaces).
fn full_screen(rig: &Rig, log: &Log) {
    let (l, aw) = (log.clone(), rig.app.as_weak());
    rig.app.on_toggle_fullscreen(move || {
        let app = aw.upgrade().expect("the window");
        app.set_immersive(!app.get_immersive());
        l.borrow_mut().push("toggle-fullscreen".into());
    });
    let (l, aw) = (log.clone(), rig.app.as_weak());
    rig.app.on_exit_immersive(move || {
        let app = aw.upgrade().expect("the window");
        app.set_immersive(false);
        l.borrow_mut().push("exit-immersive".into());
        true
    });
}

/// PHOTO GRID AND FILMSTRIP IN THE LIBRARY'S FULL SCREEN (the Mac's View menu, the only place with these rows): lit with
/// a photo to open; a press opens the outlined photo, does nothing before the landing, and at the landing leaves full
/// screen and shows the grid or the filmstrip, also when it was already switched on (it stays on). The info panel row
/// stays dark there (`roll_libcompare_tests.rs`).
///
/// FALSIFIERS (run red first): `roll_menubar.rs`, `open_acts`: Photo Grid and Filmstrip behind `!app.get_immersive()`
/// again (dark); `view_rows.rs`, `act`: Photo Grid's `full ||` taken out (a grid already on is switched off).
#[test]
fn in_the_library_s_full_screen_photo_grid_and_filmstrip_open_the_photo_leave_it_and_show_theirs() {
    let rig = menu_rig(&["a", "b"], 4);
    let log = record(&rig);
    full_screen(&rig, &log);
    let keys = rig.shown().order.photos.to_vec();
    let r = rig.rank_of("b", 2);
    let shows = |rig: &Rig, tag: i32| if tag == mm::TAG_GRID { rig.app.get_grid_open() } else { rig.app.get_film_visible() };
    for (tag, before) in [(mm::TAG_GRID, false), (mm::TAG_GRID, true), (mm::TAG_FILM, false), (mm::TAG_FILM, true)] {
        back(&rig);
        if tag == mm::TAG_GRID { rig.app.set_grid_open(before) } else { rig.app.set_film_visible(before) }
        rig.app.set_immersive(true);
        rig.outline(r);
        let s = bar(&rig);
        assert!(mm::enabled_for(tag, &s), "tag {tag} (shown {before}): lit in the Library's full screen");
        assert!(!mm::enabled_for(mm::TAG_INFO_PANEL, &s), "the info panel row stays dark in the Library");
        press(&rig, tag);
        assert_eq!(asked(&rig), [r], "tag {tag} (shown {before}): the outlined photo is opened");
        assert!(take(&log).is_empty() && rig.app.get_immersive(), "tag {tag}: nothing before the landing");
        land(&rig, &keys);
        assert!(!rig.app.get_library_view(), "tag {tag} (shown {before}): the photo view is shown");
        assert!(!rig.app.get_immersive(), "tag {tag} (shown {before}): full screen is left");
        assert_eq!(take(&log), ["exit-immersive"], "tag {tag} (shown {before}): left once, the way Escape leaves it");
        assert!(shows(&rig, tag), "tag {tag} (shown {before}): shown after the press");
    }
}

/// "EXIT IMMERSIVE" OVER THE LIBRARY IN FULL SCREEN: the right-click menu's row leaves full screen and nothing else (the
/// Library stays shown, the outline and the chosen photos as they were, no photo opened, nothing left to do at a
/// landing). Out of full screen the row is as built: it opens the right-clicked photo and enters full screen there.
///
/// FALSIFIER (run red first): `photo_menu.rs`, `act`: the `(Row::Immersive, true) if live.immersive` arm taken out (the
/// row opens the right-clicked photo).
#[test]
fn exit_immersive_over_the_library_only_leaves_full_screen() {
    let rig = menu_rig(&["a", "b"], 4);
    let log = record(&rig);
    full_screen(&rig, &log);
    let keys = rig.shown().order.photos.to_vec();
    let (c1, c2, o, r) = (rig.rank_of("a", 0), rig.rank_of("b", 3), rig.rank_of("a", 1), rig.rank_of("b", 1));
    rig.click_with(c1, true, false);
    rig.click_with(c2, true, false);
    rig.outline(o);
    rig.app.set_immersive(true);
    rig.frame();
    rig.menu_on(r);
    assert!(rig.app.get_ctx_open(), "the menu opened in the full screen");
    let (outline, chosen) = (rig.current(), rig.chosen());
    assert!(rig.row_enabled("Exit immersive"), "the row is lit");
    rig.press_row("Exit immersive");
    assert_eq!(take(&log), ["toggle-fullscreen"], "full screen is left, as F leaves it");
    assert!(!rig.app.get_immersive(), "full screen is off");
    assert!(rig.app.get_library_view() && rig.app.get_library_mounted(), "the Library is still shown");
    assert!(asked(&rig).is_empty(), "no photo is opened");
    assert_eq!((rig.current(), rig.chosen()), (outline, chosen), "the outline and the chosen photos as they were");
    roll_open::at_landing(&rig.app, &keys, GENERATION);
    assert!(take(&log).is_empty(), "nothing waits for a landing");
    // Out of full screen: as built.
    rig.frame();
    rig.menu_on(r);
    rig.press_row("Immersive (fullscreen)");
    assert_eq!(asked(&rig), [r], "out of full screen the row opens the right-clicked photo");
    land(&rig, &keys);
    assert_eq!(take(&log), ["toggle-fullscreen"], "…and enters full screen there");
    assert!(rig.app.get_immersive() && !rig.app.get_library_view());
}

/// A FILE DROPPED ON THE WINDOW WHILE THE LIBRARY IS IN FULL SCREEN: a photo shows the photo view and full screen stays;
/// a file that is not a photo leaves the Library shown in full screen, as before (the switch's Photo half does nothing
/// there), and its drop is spent; a folder as before (the Library stays, its roll has the top). Outside full screen a
/// photo is as before: the photo view is shown.
///
/// FALSIFIER (run red first): `roll_stand.rs`, `drop_resolved`: `file && from_finder` alone for `show-photo-view` (the
/// Library stays for a photo in full screen); and `photo()` taken out of its condition (a file that is not a photo shows
/// the photo view).
#[test]
fn a_photo_dropped_in_the_library_s_full_screen_shows_the_photo_view_and_full_screen_stays() {
    let app = boot(1280.0, 800.0);
    let weak = app.as_weak();
    let dir = Path::new("R/a");
    let drop = |file: &Path, is_file: bool| {
        roll_stand::dropped(&weak, file);
        flush();
        assert_eq!(mounted(&app), 1, "{file:?}: the Library is shown until the app takes the open");
        roll_stand::drop_resolved(&weak, file, if is_file { dir } else { file }, is_file);
        flush();
    };
    for name in ["p000007.jpg", "p000008.NEF", "p000009.heic"] {
        library(&app, true);
        app.set_immersive(true);
        drop(&dir.join(name), true);
        assert_eq!((mounted(&app), app.get_library_view(), app.get_immersive()), (0, false, true),
            "{name}: the photo view is shown, full screen stays");
    }
    // A file that is not a photo: the Library stays, in full screen.
    library(&app, true);
    app.set_immersive(true);
    let notes = dir.join("notes.txt");
    drop(&notes, true);
    assert_eq!((mounted(&app), app.get_library_view(), app.get_immersive()), (1, true, true), "not a photo: as before");
    roll_stand::drop_resolved(&weak, &notes, dir, true);
    flush();
    assert_eq!(mounted(&app), 1, "its drop is spent");
    // A folder: as before.
    drop(dir, false);
    assert_eq!((mounted(&app), app.get_immersive()), (1, true), "a folder: the Library stays");
    assert!(roll_stand::take_top(dir), "…and its roll has the top");
    // Outside full screen, a photo: as before.
    app.set_immersive(false);
    drop(&dir.join("p000007.jpg"), true);
    assert_eq!((mounted(&app), app.get_library_view(), app.get_immersive()), (0, false, false), "outside full screen: as before");
}

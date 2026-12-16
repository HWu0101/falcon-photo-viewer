//! THE FOLDERS PANEL KEEPS ITS THUMBNAILS, IN THE WINDOW (the owner, 1 December 2026: "the folder panel thumbnails
//! clears immediately when scrolls past it and rebuild again when scrolled back up, which means frequent loading from
//! black which is annoying"). The real wheel through the window, the real folder facts service, generated folders
//! (more than the service's keep of 128 holds). Rig tests (no window, no GPU). The helpers are the panel tests' own
//! (`folders_panel_tests.rs`).

use std::path::PathBuf;

use super::tests::{lines, png, until, Scratch};
use super::*;
use crate::test_rig::{boot_photo, flush, frame, wheel};

/// The rows in view (by the scroll place the window holds) that have the thumbnail's shape, by name, with whether
/// each draws a picture.
fn in_view(app: &ui::MainWindow) -> Vec<(String, bool)> {
    let (scroll, view_h) = (-app.get_folders_panel_scroll(), app.get_folders_panel_view_h());
    lines(app)
        .iter()
        .filter(|r| r.shape == Shape::Photos as i32 && r.y + r.h > scroll && r.y < scroll + view_h)
        .map(|r| (r.line.name.to_string(), r.line.thumb_valid))
        .collect()
}

/// SCROLLED AWAY AND BACK WITH THE WHEEL: 200 folders beside the open one, each with a photo. The first rows show
/// their pictures; the wheel takes the tree to its end (every folder is read meanwhile, far more than the service
/// keeps); the wheel brings it back. In the FIRST frame after that the rows in view draw their pictures, and coming
/// back starts no cover job.
///
/// FALSIFIER (folder_tree/feeder.rs `detail`, seen red): the row gets the service's weak link in place of the
/// store's (`Slot::from_cover(Cover::Picture(pixels), result.kept, false, …)`): "coming back started a cover job"
/// fails.
#[test]
fn the_wheel_away_and_back_shows_the_rows_pictures_in_the_first_frame() {
    let scratch = Scratch::new();
    let days: Vec<PathBuf> = (0..200)
        .map(|i| {
            let day = scratch.0.join("year").join(format!("day{i:03}"));
            std::fs::create_dir_all(&day).unwrap();
            png(&day.join("photo.png"), [30, 60, 90]);
            day
        })
        .collect();
    let open = days[0].clone();
    let app = boot_photo(1600.0, 700.0);
    app.set_motion_ui(false);
    app.set_folders_panel_open(true);
    flush();
    let facts = FolderFacts::for_test();
    // The window holds only the rows near the view: the tree's height says all 200 folders are in it.
    until(&app, &facts, &open, "the tree at rest", |_| app.get_folders_panel_content_h() > 200.0 * PHOTO_PITCH && !pending());
    let first = in_view(&app);
    assert!(first.len() >= 5 && first.iter().all(|(_, pictured)| *pictured), "the first rows draw their pictures: {first:?}");
    // The pointer over the tree: the panel at x 3, its list 68 + 48 px under the panel's top.
    let (x, y) = (250.0, app.get_content_top() + 3.0 + 68.0 + 48.0 + 100.0);
    let end = app.get_folders_panel_content_h() - app.get_folders_panel_view_h();
    for _ in 0..40 {
        wheel(&app, x, y, -400.0);
    }
    assert!(-app.get_folders_panel_scroll() >= end - 1.0, "the wheel reached the tree's end");
    until(&app, &facts, &open, "the end read", |_| !pending());
    let jobs = facts.cover_job_count();
    for _ in 0..40 {
        wheel(&app, x, y, 400.0);
    }
    assert_eq!(app.get_folders_panel_scroll(), 0.0, "the wheel came back to the top");
    // One step of the tick and one frame: what the person sees first.
    tick(&app, &facts, Some(&open));
    frame(&app);
    flush();
    assert_eq!(in_view(&app), first, "the first frame back: the same rows, each with its picture");
    // And in every frame after it: no row goes back to the empty well while the tree settles.
    until(&app, &facts, &open, "back at the top", |_| {
        assert_eq!(in_view(&app), first, "a row lost its picture after coming back");
        !pending()
    });
    assert_eq!(facts.cover_job_count(), jobs, "coming back started a cover job");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// THE PANEL CLOSED AND SHOWN AGAIN: the rows that had pictures draw them in the first frame (the tree is made again;
/// its thumbnails were kept).
///
/// FALSIFIER (folder_tree.rs `Row::kept`, seen red): the row is made without the store's picture (`Self::new(path)`).
#[test]
fn the_panel_shown_again_draws_its_kept_pictures_in_the_first_frame() {
    let scratch = Scratch::new();
    let days: Vec<PathBuf> = (0..4)
        .map(|i| {
            let day = scratch.0.join("year").join(format!("day{i}"));
            std::fs::create_dir_all(&day).unwrap();
            png(&day.join("photo.png"), [30, 60, 90]);
            day
        })
        .collect();
    let open = days[0].clone();
    let app = boot_photo(1600.0, 700.0);
    app.set_motion_ui(false);
    app.set_folders_panel_open(true);
    flush();
    let facts = FolderFacts::for_test();
    until(&app, &facts, &open, "the tree at rest", |r| r.iter().filter(|l| l.line.thumb_valid).count() == 4 && !pending());
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
    assert!(lines(&app).is_empty(), "the panel is closed");
    app.set_folders_panel_open(true);
    flush();
    tick(&app, &facts, Some(&open));
    frame(&app);
    flush();
    // Before anything is read again only the open folder's row is in the tree (the names beside it have not arrived).
    let rows = lines(&app);
    let own = rows.iter().find(|l| l.line.open).expect("the open folder's row");
    assert!(own.line.thumb_valid, "the open folder's row draws its kept picture in the first frame");
    until(&app, &facts, &open, "the tree again", |r| r.iter().filter(|l| l.line.thumb_valid).count() == 4 && !pending());
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

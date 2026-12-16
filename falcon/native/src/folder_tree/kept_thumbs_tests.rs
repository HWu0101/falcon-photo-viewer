//! A TREE ROW KEEPS ITS THUMBNAIL (the owner, 1 December 2026: "the folder panel thumbnails clears immediately when
//! scrolls past it and rebuild again when scrolled back up ... keep them until one closes falcon or opens a completely
//! different folder list"). The folder facts service lets a folder's picture go when its cover budget is full; the
//! row that leaves and returns gives it a budget that holds no picture at all, so only the panel's store has one.
use super::{cover_jobs, png, reader, service, service_with_cover_budget, Scratch};
use crate::folder_tree::{Feeder, Kind, Slot};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

fn settle(f: &mut Feeder) {
    let end = Instant::now() + Duration::from_secs(60);
    while f.pending() {
        assert!(Instant::now() < end, "folder tree did not settle");
        f.tick();
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn pictured(f: &Feeder, path: &Path) -> bool {
    f.model().iter().any(|r| {
        r.kind != Kind::Button && r.path == path && matches!(&r.cover, Some(Slot::Picture(p)) if p.pixels().is_some())
    })
}

fn days(scratch: &Scratch, n: usize) -> Vec<PathBuf> {
    (0..n)
        .map(|i| {
            let day = scratch.0.join("year").join(format!("day{i:03}"));
            fs::create_dir_all(&day).unwrap();
            png(&day.join("photo.png"), [20, 40, (i % 200) as u8]);
            day
        })
        .collect()
}

/// 200 folders beside the open one (the service keeps no picture): the first rows are shown, the view goes to the last rows
/// and every folder is listed meanwhile, then the view comes back. The first rows have their pictures at once, and
/// coming back starts no cover job and lists no folder.
///
/// FALSIFIER (folder_tree/feeder.rs `detail`, seen red): the row gets the service's weak link in place of the
/// store's (`Slot::from_cover(Cover::Picture(pixels), result.kept, false, …)`, the state before this fix): "the first
/// rows at once" fails.
#[test]
fn rows_that_leave_the_view_and_return_show_their_picture_at_once_and_start_no_cover_job() {
    let scratch = Scratch::new();
    let days = days(&scratch, 200);
    let (service, _keep) = service_with_cover_budget(reader(), 16);
    let mut tree = Feeder::open(&service, scratch.0.clone(), days[0].clone());
    tree.set_on_screen(&days[..10]);
    settle(&mut tree);
    assert!(days[..10].iter().all(|d| pictured(&tree, d)), "the first rows have their pictures");
    tree.set_on_screen(&days[190..]);
    settle(&mut tree);
    let (jobs, listings) = (cover_jobs(&service), service.listing_count());
    tree.set_on_screen(&days[..10]);
    assert!(days[..10].iter().all(|d| pictured(&tree, d)), "the first rows at once, before any tick");
    settle(&mut tree);
    assert!(days[..10].iter().all(|d| pictured(&tree, d)));
    assert_eq!((cover_jobs(&service), service.listing_count()), (jobs, listings), "coming back started work");
}

/// THE PANEL SHOWN AGAIN: a new feeder for the same tree gives its rows the kept thumbnails before anything is read
/// (the open folder's own row: it has the thumbnail's shape from the start).
///
/// FALSIFIER (folder_tree.rs `Row::kept`, seen red): the row is made without the store's picture (`Self::new(path)`).
#[test]
fn a_tree_made_again_has_its_kept_thumbnails_before_any_read() {
    let scratch = Scratch::new();
    let days = days(&scratch, 3);
    let service = service();
    let mut tree = Feeder::open(&service, scratch.0.clone(), days[0].clone());
    tree.set_on_screen(&days);
    settle(&mut tree);
    assert!(pictured(&tree, &days[0]));
    drop(tree);
    let tree = Feeder::open(&service, scratch.0.clone(), days[0].clone());
    assert!(pictured(&tree, &days[0]), "the open folder's row, before the first tick");
}

/// A FOLDER WHOSE PHOTO CHANGED: the row keeps the old picture until the new one is ready (never the empty well), and
/// then shows the new one.
///
/// FALSIFIER (folder_tree/feeder.rs `detail`, seen red): a fresh count clears the row's picture (`row.cover = None`
/// in `Fact::Counts`): "never without a picture" fails.
#[test]
fn a_changed_folder_keeps_its_old_picture_until_the_new_one_is_ready() {
    let scratch = Scratch::new();
    let days = days(&scratch, 2);
    let service = service();
    let mut tree = Feeder::open(&service, scratch.0.clone(), days[0].clone());
    tree.set_on_screen(&days);
    settle(&mut tree);
    let first = |f: &Feeder| match &f.model().iter().find(|r| r.path == days[1]).unwrap().cover {
        Some(Slot::Picture(p)) => p.pixels().map(|px| px.as_bytes()[..3].to_vec()),
        _ => None,
    };
    assert_eq!(first(&tree), Some(vec![20, 40, 1]));
    fs::remove_file(days[1].join("photo.png")).unwrap();
    png(&days[1].join("other.png"), [200, 100, 50]);
    // Another folder of the tree is opened: the folders beside it are checked again.
    tree.set_open(days[1].clone());
    let end = Instant::now() + Duration::from_secs(60);
    while first(&tree) != Some(vec![200, 100, 50]) {
        assert!(first(&tree).is_some(), "never without a picture");
        assert!(Instant::now() < end, "the new picture did not arrive");
        tree.tick();
        std::thread::sleep(Duration::from_millis(1));
    }
}

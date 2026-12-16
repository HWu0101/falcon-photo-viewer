use super::{activity, names_activity, png, request, service, Scratch};
use crate::{
    folder_facts::{Fact, Job, Own, Purpose},
    folder_tree::{Feeder, Kind, PhotoKind, Row, Slot},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

// Type-check the panel's access to the existing window service without constructing a window.
const _: fn(&crate::window_state::Shared, PathBuf, PathBuf) -> Feeder =
    |window, top, open| Feeder::open(&window.folder_facts, top, open);

fn until(f: &mut Feeder, done: impl Fn(&Feeder) -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done(f) {
        assert!(Instant::now() < end, "folder tree did not settle");
        f.tick();
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn row<'a>(f: &'a Feeder, path: &Path) -> &'a Row {
    f.model().iter().find(|r| r.kind != Kind::Button && r.path == path).unwrap()
}

#[test]
fn names_only_finishes_and_only_the_requested_detail_is_listed() {
    let scratch = Scratch::new();
    for name in ["day2", "day10"] {
        fs::create_dir(scratch.0.join(name)).unwrap();
    }
    let service = service();
    let mut names = service.names_only(request(&scratch.0.join("day2"), Purpose::Beside));
    names_activity(&service);
    let answers = names.drain();
    let Fact::Names(rows) = &answers[0].fact else { panic!() };
    assert_eq!(rows.len(), 2);
    assert!(!names.pending());
    assert_eq!(activity(&service).1, 1);
    let mut ticket = service.inside_listed(rows[1..].into(), false);
    super::wait(&mut ticket, |f| matches!(f, Fact::Counts { folder, .. } if folder == &rows[1].path));
    assert_eq!(activity(&service).1, 2);
}

#[cfg(windows)]
#[test]
fn photos_all_online_only_reaches_a_counted_tree_row() {
    let scratch = Scratch::new();
    let open = scratch.0.join("day");
    fs::create_dir(&open).unwrap();
    super::offline_file(&open.join("photo.jpg"));
    let service = service();
    let mut tree = Feeder::open(&service, scratch.0.clone(), open.clone());
    until(&mut tree, |f| !f.pending());
    let row = row(&tree, &open);
    assert_eq!((row.counted, row.cloud, row.photos_all_online_only), (true, false, true));
}

#[test]
fn sibling_names_precede_counts_and_open_children_include_own_folders() {
    let scratch = Scratch::new();
    let open = scratch.0.join("camera").join("day10");
    let sibling = open.with_file_name("day2");
    fs::create_dir_all(&sibling).unwrap();
    for name in ["Picks", "Rejected", "Sent"] {
        let child = open.join(name);
        fs::create_dir_all(&child).unwrap();
        png(&child.join("p.png"), [10, 20, 30]);
    }
    fs::write(open.join("Sent").join(crate::support::EXPORT_MANIFEST_FILE), []).unwrap();
    fs::write(open.join(crate::support::SELECTION_FILE), br#"{"photos":{"shot":{"flag":true}}}"#).unwrap();
    png(&open.join("shot.png"), [11, 22, 33]);
    let service = service();
    let mut f = Feeder::open(&service, scratch.0.clone(), open.clone());
    assert!(f.pending());
    names_activity(&service);
    assert!(f.tick());
    assert!(f.model().iter().any(|r| r.path == sibling));
    assert!(f.model().iter().all(|r| !r.counted));
    assert_eq!(activity(&service).1, 2, "only Beside and Inside names may be listed");
    f.set_on_screen(std::slice::from_ref(&open));
    until(&mut f, |f| !f.pending());
    let shown = row(&f, &open);
    assert_eq!(
        (shown.open, shown.photos, shown.folders, shown.kind_of_photos),
        (true, 1, 3, PhotoKind::Finished)
    );
    assert_eq!(shown.marks.as_ref().unwrap().picks, 1);
    assert!(
        matches!(&shown.cover, Some(Slot::Picture(p)) if p.pixels().unwrap().as_bytes()[..4] == [11, 22, 33, 255])
    );
    for (name, own) in [("Picks", Own::Picks), ("Rejected", Own::Rejected), ("Sent", Own::Export)] {
        let child = row(&f, &open.join(name));
        assert_eq!((child.own, child.kind, child.counted, child.photos), (own, Kind::OwnFolder, true, 1));
        assert!(child.cover.is_none());
    }
    assert!(!f.tick());
}

#[test]
fn viewport_precedes_offscreen_siblings() {
    let scratch = Scratch::new();
    for i in 0..12 {
        fs::create_dir(scratch.0.join(format!("day{i}"))).unwrap();
    }
    let open = scratch.0.join("day0");
    let shown = scratch.0.join("day10");
    let service = service();
    let mut f = Feeder::open(&service, scratch.0.clone(), open);
    names_activity(&service);
    f.tick();
    f.set_on_screen(std::slice::from_ref(&shown));
    until(&mut f, |f| row(f, &shown).counted);
    assert!(f.model().iter().all(|r| r.path == shown || !r.counted));
}

#[test]
fn a_visible_revealed_peer_precedes_new_background_listings() {
    let scratch = Scratch::new();
    let camera = scratch.0.join("camera");
    let peer = scratch.0.join("phone");
    for i in 0..12 {
        fs::create_dir_all(camera.join(format!("day{i}"))).unwrap();
    }
    fs::create_dir(&peer).unwrap();
    let open = camera.join("day0");
    let service = service();
    let (release, held) = mpsc::channel();
    service
        .jobs
        .send(Job::Inspect(Box::new(move || {
            let _ = held.recv();
        })))
        .unwrap();
    let mut tree = Feeder::open(&service, scratch.0.clone(), open.clone());
    tree.reveal_next();
    tree.set_on_screen(std::slice::from_ref(&open));
    // Wait for all three names replies. The first tick applies them; only the next
    // can queue the open folder's details while it is still on screen.
    names_activity(&service);
    tree.tick();
    tree.tick();
    tree.set_on_screen(std::slice::from_ref(&peer));
    tree.tick();
    release.send(()).unwrap();
    assert_eq!(
        activity(&service).1 - names_activity(&service),
        2,
        "only the already admitted open folder and the newly visible peer may be listed"
    );
    tree.tick();
    assert!(row(&tree, &open).counted && row(&tree, &peer).counted);
}

/// Drawing the holder shifts Day. Skipping its names answer loses the newly revealed peer.
#[test]
fn reveal_lists_only_visible_peers_and_neighbour_navigation_reuses_counts() {
    let scratch = Scratch::new();
    let day = scratch.0.join("Day");
    let camera = day.join("camera");
    let open = camera.join("day2");
    let next = camera.join("day10");
    let peer = day.join("phone");
    let other = day.join("tablet");
    let another_day = scratch.0.join("Other day");
    for path in [&open, &next, &peer, &other, &another_day] {
        fs::create_dir_all(path).unwrap();
    }
    png(&next.join("photo.png"), [10, 20, 30]);
    png(&another_day.join("photo.png"), [20, 30, 40]);
    fs::write(another_day.join(crate::support::SELECTION_FILE), br#"{"photos":{"photo":{"flag":true}}}"#)
        .unwrap();
    let service = service();
    let mut f = Feeder::open(&service, day.clone(), open.clone());
    until(&mut f, |f| !f.pending());
    let before = activity(&service).1;
    f.reveal_next();
    until(&mut f, |f| !f.pending());
    assert_eq!(activity(&service).1, before + 1, "only the common parent may be enumerated");
    assert!(!row(&f, &peer).counted && !row(&f, &other).counted);
    assert!(!row(&f, &peer).expanded);
    f.set_on_screen(std::slice::from_ref(&peer));
    until(&mut f, |f| !f.pending());
    assert!(row(&f, &peer).counted && row(&f, &peer).cover.is_none());
    assert_eq!(activity(&service).1, before + 2);
    f.set_open(next.clone());
    assert!(row(&f, &next).open && row(&f, &next).counted && row(&f, &next).photos == 1);
    assert!(row(&f, &open).counted && row(&f, &peer).counted);
    assert_eq!(f.model().last().unwrap().path, day);
    until(&mut f, |f| !f.pending());
    assert_eq!(activity(&service).1, before + 2, "the neighbour and its peers were already read");

    let before = names_activity(&service);
    f.reveal_next();
    until(&mut f, |f| !f.pending());
    assert_eq!(row(&f, &day).level, 0);
    assert_eq!(row(&f, &another_day).level, 0);
    assert!(f.model().iter().all(|r| r.kind == Kind::Button || r.path != scratch.0));
    let button = f.model().last().unwrap();
    assert_eq!(
        (button.kind, button.level, button.outside, &button.path),
        (Kind::Button, 0, true, &scratch.0)
    );
    assert_eq!(names_activity(&service), before + 1, "only the newly revealed group needs names");
    assert!(!row(&f, &another_day).counted);
    f.set_on_screen(std::slice::from_ref(&another_day));
    until(&mut f, |f| !f.pending());
    let shown = row(&f, &another_day);
    assert!(shown.counted && shown.photos == 1);
    assert_eq!(shown.marks.as_ref().map(|m| m.picks), Some(1));
    f.set_open(open);
    assert!(row(&f, &another_day).counted && row(&f, &another_day).level == 0);
}

#[test]
fn dropping_panel_cancels_admitted_detail_work() {
    let scratch = Scratch::new();
    let open = scratch.0.join("current");
    for i in 0..8 {
        fs::create_dir_all(open.join(format!("child{i}"))).unwrap();
    }
    let service = service();
    let mut f = Feeder::open(&service, scratch.0.clone(), open);
    names_activity(&service);
    f.tick();
    let before = activity(&service).1;
    let (release, held) = mpsc::channel();
    service
        .jobs
        .send(Job::Inspect(Box::new(move || {
            let _ = held.recv();
        })))
        .unwrap();
    f.tick();
    drop(f);
    release.send(()).unwrap();
    assert_eq!(activity(&service).1, before);
}

#[cfg(windows)]
#[test]
fn cloud_folder_is_named_on_both_surfaces_without_a_listing() {
    use windows::{
        core::HSTRING,
        Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_OFFLINE},
    };
    let scratch = Scratch::new();
    let open = scratch.0.join("day");
    let sibling = scratch.0.join("remote");
    let child = open.join("remote child");
    for path in [&sibling, &child] {
        fs::create_dir_all(path).unwrap();
        // The existing generated-placeholder seam, applied to directories. No cloud account is involved.
        unsafe { SetFileAttributesW(&HSTRING::from(path.as_os_str()), FILE_ATTRIBUTE_OFFLINE) }.unwrap();
    }
    // Simulate the preceding explicit open with the same OFFLINE bit, then the provider
    // making that folder local. Neither child nor sibling has been opened.
    use falcon_decode::walk::guard_entries_under;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
    unsafe { SetFileAttributesW(&HSTRING::from(open.as_os_str()), FILE_ATTRIBUTE_OFFLINE) }.unwrap();
    let catalogue = falcon_decode::FolderCatalogue::read_cloud_open(falcon_decode::dir_class::Platform::HERE, &open, || false).unwrap().unwrap();
    assert_eq!(catalogue.subdirs().len(), 1);
    unsafe { SetFileAttributesW(&HSTRING::from(open.as_os_str()), FILE_ATTRIBUTE_NORMAL) }.unwrap();
    assert_eq!(guard_entries_under(&scratch.0), 1);
    let service = service();
    let mut tree = Feeder::open(&service, scratch.0.clone(), open.clone());
    names_activity(&service);
    tree.set_on_screen(&[sibling.clone(), child.clone()]);
    until(&mut tree, |f| !f.pending());
    for path in [&sibling, &child] {
        tree.toggle_fold(path);
        let row = row(&tree, path);
        assert!(row.cloud && !row.readable && !row.counted && row.cover.is_none() && !row.expanded);
        assert!(!tree.pending(), "no unfold was queued");
    }
    assert_eq!(activity(&service).1, 3, "two Names enumerations and the local open folder");
    let mut page = crate::front_page::Feeder::open(&service, scratch.0.clone());
    let end = Instant::now() + Duration::from_secs(30);
    while page.pending() {
        page.tick();
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(1));
    }
    let remote = page.model().cards.iter().find(|c| c.path == sibling).unwrap();
    assert!(remote.cloud && !remote.readable && !remote.counted);
    let block = &page.model().cards.iter().find(|c| c.path == open).unwrap().blocks[0];
    assert_eq!(block.path, child);
    assert!(block.cloud && !block.counted);
    assert_eq!(activity(&service).1, 3);
    // The local folder above gets its own cover jobs. Isolate the cloud rows so a job
    // for either can never hide in that total.
    let only_cloud = super::service();
    for path in [&sibling, &child] {
        let mut req = request(path, Purpose::One);
        req.covers = 3;
        let mut ticket = only_cloud.request(req);
        let facts = super::wait(&mut ticket, |_| true);
        assert!(matches!(facts.as_slice(), [Fact::Names(rows)] if rows.len() == 1 && rows[0].cloud && !rows[0].readable));
        assert!(!ticket.pending());
    }
    assert_eq!(activity(&only_cloud).1, 0, "neither count listed a cloud folder");
    assert_eq!(super::cover_jobs(&only_cloud), 0, "no cloud folder supplied a cover");
    assert_eq!(guard_entries_under(&scratch.0), 1, "no tree, count or cover entered the guard");
}

#[test]
fn switching_refreshes_the_open_row_and_names_without_relisting_the_year() {
    let scratch = Scratch::new();
    // More rows than the service's 128-folder keep.
    for i in 0..140 {
        fs::create_dir(scratch.0.join(format!("day{i}"))).unwrap();
    }
    let next = scratch.0.join("day1");
    let new = scratch.0.join("later");
    let early = scratch.0.join("day2");
    png(&early.join("old.png"), [7, 8, 9]);
    let service = service();
    let mut tree = Feeder::open(&service, scratch.0.clone(), scratch.0.join("day0"));
    until(&mut tree, |f| !f.pending());
    let details = || activity(&service).1 - names_activity(&service);
    let before = details();
    png(&next.join("new.png"), [22, 33, 44]);
    fs::create_dir(&new).unwrap();
    tree.set_open(next.clone());
    assert!(row(&tree, &next).counted);
    until(&mut tree, |f| !f.pending());
    assert_eq!(row(&tree, &next).photos, 1);
    assert!(row(&tree, &new).counted);
    assert_eq!(details(), before + 2, "only the changed open folder and the new sibling");
    // The keep has dropped the early folder; its row holds its picture itself.
    let kept = |tree: &Feeder| matches!(&row(tree, &early).cover, Some(Slot::Picture(p))
        if p.pixels().is_some_and(|pixels| pixels.as_bytes()[..4] == [7, 8, 9, 255]));
    assert!(kept(&tree));
    tree.set_on_screen(std::slice::from_ref(&early));
    until(&mut tree, |f| !f.pending());
    assert!(kept(&tree));
    assert_eq!(details(), before + 2, "a sibling that returns to the view is not listed again");
}

#[test]
fn switching_neighbours_between_upper_counts_and_marks_keeps_the_marks() {
    use crate::{folder_facts::FolderFacts, review_peek};
    use std::cell::RefCell;
    thread_local! { static HOLD: RefCell<Option<mpsc::Receiver<()>>> = const { RefCell::new(None) }; }
    fn peek(path: &Path) -> review_peek::ReviewPeek {
        HOLD.with(|hold| {
            if let Some(gate) = hold.take() {
                let _ = gate.recv();
            }
        });
        review_peek::review_peek(path)
    }
    let scratch = Scratch::new();
    let open = scratch.0.join("camera").join("day2");
    let next = open.with_file_name("day10");
    let peer = scratch.0.join("phone");
    for path in [&open, &next, &peer] {
        fs::create_dir_all(path).unwrap();
    }
    png(&peer.join("shot.png"), [22, 33, 44]);
    fs::write(peer.join(crate::support::SELECTION_FILE), br#"{"photos":{"shot":{"flag":true}}}"#).unwrap();
    let service = FolderFacts::with_readers(super::reader(), peek);
    let mut tree = Feeder::open(&service, scratch.0.clone(), open);
    until(&mut tree, |f| !f.pending());
    tree.reveal_next();
    until(&mut tree, |f| !f.pending());
    let (release, gate) = mpsc::channel();
    service
        .jobs
        .send(Job::Inspect(Box::new(move || {
            HOLD.with(|hold| {
                hold.replace(Some(gate));
            })
        })))
        .unwrap();
    tree.set_on_screen(std::slice::from_ref(&peer));
    until(&mut tree, |f| row(f, &peer).counted);
    tree.set_open(next);
    release.send(()).unwrap();
    until(&mut tree, |f| !f.pending());
    assert_eq!(row(&tree, &peer).marks.as_ref().map(|m| m.picks), Some(1));
}

#[test]
fn build21_visible_child_and_revealed_rows_get_their_own_covers() {
    let scratch = Scratch::new();
    let open = scratch.0.join("year").join("shoot");
    let child = open.join("camera");
    let peer = scratch.0.join("other year");
    for folder in [&child, &peer] {
        fs::create_dir_all(folder).unwrap();
        png(&folder.join("photo.png"), [8, 55, 77]);
    }
    let service = service();
    let mut tree = Feeder::open(&service, scratch.0.clone(), open);
    tree.set_on_screen(std::slice::from_ref(&child));
    until(&mut tree, |f| !f.pending());
    let has_cover = |r: &Row| matches!(&r.cover, Some(Slot::Picture(p)) if p.pixels().is_some());
    assert!(row(&tree, &child).counted && has_cover(row(&tree, &child)));
    tree.reveal_next();
    tree.set_on_screen(std::slice::from_ref(&peer));
    until(&mut tree, |f| !f.pending());
    assert!(row(&tree, &peer).counted && has_cover(row(&tree, &peer)));
}

#[test]
fn build21_scrolling_back_after_changing_levels_restores_a_siblings_cover() {
    let scratch = Scratch::new();
    let open = scratch.0.join("year").join("day");
    let child = open.join("camera");
    let peer = open.with_file_name("peer");
    for folder in [&child, &peer] { fs::create_dir_all(folder).unwrap(); }
    png(&peer.join("photo.png"), [12, 34, 56]);
    let (service, _) = super::service_with_cover_budget(super::reader(), 0);
    let mut tree = Feeder::open(&service, scratch.0.clone(), open);
    tree.set_on_screen(std::slice::from_ref(&peer));
    until(&mut tree, |f| !f.pending());
    assert!(matches!(&row(&tree, &peer).cover, Some(Slot::Picture(p)) if p.pixels().is_some()));
    tree.set_on_screen(&[]);
    tree.set_open(child);
    until(&mut tree, |f| !f.pending());
    tree.set_on_screen(std::slice::from_ref(&peer));
    until(&mut tree, |f| !f.pending());
    assert!(matches!(&row(&tree, &peer).cover, Some(Slot::Picture(p)) if p.pixels().is_some()));
}

#[test]
fn build21_returning_to_a_row_retries_an_unreadable_photo() {
    let scratch = Scratch::new();
    let open = scratch.0.join("day");
    fs::create_dir(&open).unwrap();
    let path = open.join("photo.png");
    fs::write(&path, b"incomplete").unwrap();
    let service = service();
    let mut tree = Feeder::open(&service, scratch.0.clone(), open.clone());
    tree.set_on_screen(std::slice::from_ref(&open));
    until(&mut tree, |f| !f.pending());
    assert!(matches!(row(&tree, &open).cover, Some(Slot::Failed)));
    tree.set_on_screen(&[]);
    png(&path, [11, 22, 33]);
    tree.set_on_screen(std::slice::from_ref(&open));
    until(&mut tree, |f| !f.pending());
    assert!(matches!(&row(&tree, &open).cover, Some(Slot::Picture(p))
        if p.pixels().is_some_and(|px| px.as_bytes()[..4] == [11, 22, 33, 255])));
}

#[test]
fn build21_a_fresh_child_count_replaces_an_old_empty_cover() {
    let scratch = Scratch::new();
    let parent = scratch.0.join("year");
    let open = parent.join("day");
    let peer = parent.join("import");
    for path in [&open, &peer] { fs::create_dir_all(path).unwrap(); }
    let service = service();
    let mut tree = Feeder::open(&service, scratch.0.clone(), open);
    tree.set_on_screen(std::slice::from_ref(&peer));
    until(&mut tree, |f| !f.pending());
    assert!(matches!(row(&tree, &peer).cover, Some(Slot::NoPhoto)));
    png(&peer.join("photo.png"), [81, 82, 83]);
    tree.set_open(parent);
    until(&mut tree, |f| !f.pending());
    let imported = row(&tree, &peer);
    assert_eq!(imported.photos, 1);
    assert!(matches!(&imported.cover, Some(Slot::Picture(p))
        if p.pixels().is_some_and(|px| px.as_bytes()[..4] == [81, 82, 83, 255])));
}

#[test]
fn review101_forty_visible_children_fill_the_eight_job_window_and_cancel_on_scroll() {
    use crate::folder_facts::{covers, FolderFacts, COVER_WINDOW};
    let scratch = Scratch::new();
    let open = scratch.0.join("year");
    let days: Vec<_> = (0..80).map(|i| open.join(format!("day{i:02}"))).collect();
    for day in &days {
        fs::create_dir_all(day).unwrap();
        png(&day.join("photo.png"), [15, 25, 35]);
    }
    let mut reader = super::reader();
    let (release, held) = mpsc::channel();
    let held = std::sync::Mutex::new(Some(held));
    reader.cloud = std::sync::Arc::new(move |_| {
        if let Some(held) = held.lock().unwrap().take() { let _ = held.recv(); }
        false
    });
    let (log, starts) = mpsc::channel();
    reader.slot_started = Some(log);
    let service = FolderFacts::with_readers(reader, crate::review_peek::review_peek);
    let submitted = || {
        let (send, recv) = mpsc::channel();
        service.jobs.send(Job::Inspect(Box::new(move || send.send(covers::SUBMITTED.get()).unwrap()))).unwrap();
        recv.recv_timeout(Duration::from_secs(10)).unwrap()
    };
    let mut tree = Feeder::open(&service, scratch.0.clone(), open);
    until(&mut tree, |f| !f.pending());
    let before = submitted();
    let listed = activity(&service).1;
    let _ = starts.try_iter().count();
    let reversed: Vec<_> = days[..40].iter().rev().cloned().collect();
    tree.set_on_screen(&reversed);
    for _ in 0..16 { tree.tick(); activity(&service); }
    let active = submitted() - before;
    assert_eq!(active, COVER_WINDOW, "visible children only admitted {active} jobs");
    assert_eq!(starts.recv_timeout(Duration::from_secs(10)).unwrap().0, days[0]);
    tree.set_on_screen(&days[4..44]);
    for _ in 0..4 { tree.tick(); activity(&service); }
    assert_eq!(submitted() - before, COVER_WINDOW, "a parked cancellation released a credit early");
    tree.set_on_screen(&days[40..]);
    release.send(()).unwrap();
    until(&mut tree, |f| !f.pending());
    let started: Vec<_> = starts.try_iter().map(|(folder, _, _)| folder).collect();
    assert_eq!(started, days[40..], "departed, duplicate or out-of-order cover");
    assert!(days[40..].iter().all(|p| matches!(&row(&tree, p).cover, Some(Slot::Picture(pic)) if pic.pixels().is_some())));
    assert_eq!(activity(&service).1, listed, "visible covers must reuse the counts listing");
}

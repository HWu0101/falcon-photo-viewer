use super::{activity, names_activity, png, reader, request, service, service_with_cover_budget, Scratch};
use crate::{
    folder_facts::{Cover, CoverSize, Fact, FolderFacts, Job, Own, Purpose},
    front_page::{Feeder, Kind, Slot},
};
use std::{
    fs,
    path::Path,
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

fn until(feeder: &mut Feeder, done: impl Fn(&Feeder) -> bool) {
    let limit = Instant::now() + Duration::from_secs(30);
    while !done(feeder) {
        feeder.tick();
        assert!(Instant::now() < limit, "front page did not finish");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn three_events_fold_real_counts_marks_covers_blocks_and_cells() {
    let scratch = Scratch::new();
    let event = scratch.0.join("event2");
    let mixed = scratch.0.join("event10");
    for path in [event.join("set2"), event.join("set10"), mixed.join("Picks"), scratch.0.join("empty")] {
        fs::create_dir_all(path).unwrap();
    }
    for i in 1..=6 {
        let child = event.join("set2").join(format!("part{i}"));
        fs::create_dir(&child).unwrap();
        match i {
            1 => fs::write(child.join("a.dng"), []).unwrap(),
            2 => png(&child.join("a.png"), [0, 0, 0]),
            3 => {
                fs::write(child.join("a.dng"), []).unwrap();
                png(&child.join("b.png"), [0, 0, 0]);
            }
            _ => {}
        }
    }
    png(&mixed.join("shot2.png"), [0, 19, 0]);
    png(&mixed.join("shot10.png"), [40, 0, 0]);
    fs::write(
        mixed.join(crate::support::SELECTION_FILE),
        br#"{"photos":{"shot2":{"flag":true},"shot10":{"reject":true}}}"#,
    )
    .unwrap();
    let service = service();
    let mut feeder = Feeder::open(&service, scratch.0.clone());
    assert!(feeder.pending());
    until(&mut feeder, |f| !f.pending());
    let page = feeder.model();
    assert_eq!(page.folder, scratch.0);
    assert_eq!((page.cards.len(), page.folders, page.own_folders), (3, 3, 0));
    let [empty, folders, mixed] = page.cards.as_slice() else { panic!() };
    assert_eq!(empty.kind, Kind::NothingViewable);
    assert_eq!(folders.name, "event2");
    assert_eq!((folders.kind, folders.folders), (Kind::OnlyFolders, 2));
    let [cells, plain] = folders.blocks.as_slice() else { panic!() };
    assert_eq!(
        (&cells.name, cells.photos, cells.folders, cells.kind),
        (&String::from("set2"), 0, 6, Kind::OnlyFolders)
    );
    assert_eq!((cells.cells.as_slice(), cells.more), ([Kind::Raw, Kind::Finished, Kind::Both].as_slice(), 3));
    assert_eq!((plain.name.as_str(), plain.kind), ("set10", Kind::NothingViewable));
    assert_eq!((mixed.photos, mixed.folders, mixed.blocks[0].own), (2, 1, Own::Picks));
    assert_eq!(mixed.blocks[0].kind, Kind::NothingViewable);
    let marks = mixed.marks.as_ref().unwrap();
    assert_eq!((marks.picks, marks.rejects, marks.positions[1].at), (1, 1, 0.5));
    let [Some(Slot::Picture(first)), Some(Slot::Picture(second)), Some(Slot::NoPhoto)] = &mixed.covers else {
        panic!()
    };
    assert_eq!(&first.pixels().unwrap().as_bytes()[..4], &[0, 19, 0, 255]);
    assert_eq!(&second.pixels().unwrap().as_bytes()[..4], &[40, 0, 0, 255]);
    assert_eq!(activity(&service).1, 1 + 3 + 3 + 3, "only drawn cells may be listed");
    assert!(!feeder.tick());
}

#[cfg(windows)]
#[test]
fn photos_all_online_only_reaches_the_front_page_block_and_pinned_card() {
    let scratch = Scratch::new();
    let card = scratch.0.join("event");
    let block = card.join("day");
    fs::create_dir_all(&block).unwrap();
    for folder in [&card, &block] {
        super::offline_file(&folder.join("photo.jpg"));
    }
    let service = service();
    let mut page = Feeder::open(&service, scratch.0.clone());
    let mut pins = Feeder::pinned(&service, vec![card]);
    until(&mut page, |f| !f.pending());
    until(&mut pins, |f| !f.pending());
    let card = &page.model().cards[0];
    let block = &card.blocks[0];
    let pin = &pins.model().cards[0];
    assert_eq!(
        [(card.cloud, card.photos_all_online_only), (block.cloud, block.photos_all_online_only),
         (pin.cloud, pin.photos_all_online_only)],
        [(false, true); 3]
    );
}

#[test]
fn six_visible_cards_finish_before_background_listings() {
    let scratch = Scratch::new();
    for i in 0..200 {
        fs::create_dir_all(scratch.0.join(format!("day{i}")).join("block").join("cell")).unwrap();
    }
    let service = service();
    let mut feeder = Feeder::open(&service, scratch.0.clone());
    let visible: Vec<_> = (100..106).rev().map(|i| scratch.0.join(format!("day{i}"))).collect();
    feeder.set_on_screen(&visible);
    // Inspect before each next tick so we see what the actual workers were asked, even if
    // an off-screen listing is already done but its model update has not been drained.
    until(&mut feeder, |f| {
        let complete = |p| {
            f.model().cards.iter().find(|c| &c.path == p).is_some_and(|c| {
                c.blocks.first().is_some_and(|b| b.cells == [Kind::NothingViewable])
                    && c.covers.iter().all(Option::is_some)
                    && c.marks.is_some()
            })
        };
        if visible.iter().all(complete) {
            return true;
        }
        assert!(activity(&service).1 <= 1 + 3 * visible.len(), "work escaped the viewport");
        assert!(f.model().cards.iter().all(|c| visible.contains(&c.path) || !c.counted));
        false
    });
    assert!(feeder.pending(), "background cards are still due");
    until(&mut feeder, |f| {
        f.model().cards[0].blocks.first().is_some_and(|b| b.cells == [Kind::NothingViewable])
    });
}

#[test]
fn scrolling_admits_the_new_cards_without_another_names_answer() {
    let scratch = Scratch::new();
    for i in 0..12 {
        fs::create_dir(scratch.0.join(format!("day{i}"))).unwrap();
    }
    let service = service();
    let mut feeder = Feeder::open(&service, scratch.0.clone());
    names_activity(&service);
    assert!(feeder.tick());
    // The first three are admitted in one batch. Change the viewport before draining them.
    feeder.set_on_screen(&[scratch.0.join("day9"), scratch.0.join("day8"), scratch.0.join("day7")]);
    feeder.tick();
    activity(&service);
    feeder.set_on_screen(&[scratch.0.join("day11")]);
    until(&mut feeder, |f| f.model().cards[11].counted);
    assert!(feeder.model().cards[7..10].iter().all(|c| c.counted));
    assert!(feeder.model().cards[..7].iter().all(|c| !c.counted));
    assert_eq!(names_activity(&service), 1);
}

#[test]
fn reprioritise_keeps_ticket_and_names_and_moves_only_unstarted_rows() {
    let scratch = Scratch::new();
    for i in 0..12 {
        fs::create_dir(scratch.0.join(format!("day{i}"))).unwrap();
    }
    let service = service();
    let mut ticket = service.request(request(&scratch.0, Purpose::Inside));
    let id = ticket.id();
    names_activity(&service);
    assert!(matches!(&ticket.drain()[0].fact, Fact::Names(_)));
    activity(&service);
    let first = scratch.0.join("day10");
    ticket.reprioritise(&[first.clone(), scratch.0.join("unknown"), first, scratch.0.join("day8")]);
    let mut order = Vec::new();
    while ticket.pending() {
        activity(&service);
        for ans in ticket.drain() {
            assert_eq!(ans.ticket, id);
            assert!(!matches!(ans.fact, Fact::Names(_)), "duplicate Names");
            if let Fact::Counts { folder, .. } = ans.fact {
                order.push(folder);
            }
        }
    }
    assert_eq!(order, [0, 1, 2, 10, 8, 3, 4, 5, 6, 7, 9, 11].map(|i| scratch.0.join(format!("day{i}"))));
}

#[test]
fn dropping_a_page_retires_its_queued_listings() {
    let scratch = Scratch::new();
    for i in 0..8 {
        fs::create_dir(scratch.0.join(format!("day{i}"))).unwrap();
    }
    let service = service();
    let mut feeder = Feeder::open(&service, scratch.0.clone());
    names_activity(&service);
    assert!(feeder.tick());
    let (release, held) = mpsc::channel();
    service
        .jobs
        .send(Job::Inspect(Box::new(move || {
            let _ = held.recv();
        })))
        .unwrap();
    feeder.tick();
    drop(feeder);
    release.send(()).unwrap();
    assert_eq!(activity(&service).1, 1, "retired page listed its children");
}

fn wide_png(path: &Path, width: u32) {
    let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), width, 40);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header().unwrap().write_image_data(&[15, 80, 0].repeat(width as usize * 40)).unwrap();
}

#[test]
fn a_card_out_of_view_on_a_page_of_many_folders_keeps_its_picture() {
    // The store of facts held 128 folders: on a page of 132 the first card's picture was let go and decoded again
    // when the card came back into view. It has no limit of folders now (pictures have a limit in bytes; the next
    // row). Falsifier: in `keep::Keep::store`, forget the folder used longest ago once 128 are held.
    let scratch = Scratch::new();
    for i in 0..132 {
        let folder = scratch.0.join(format!("day{i}"));
        fs::create_dir(&folder).unwrap();
        png(&folder.join("a.png"), [20, 10, 0]);
    }
    let reader = reader();
    let sources = reader.sources.clone();
    let (service, _keep) = service_with_cover_budget(reader, 64 << 20);
    let mut feeder = Feeder::open(&service, scratch.0.clone());
    until(&mut feeder, |f| !f.pending());
    let has_pixels =
        |f: &Feeder| matches!(&f.model().cards[0].covers[0], Some(Slot::Picture(p)) if p.pixels().is_some());
    assert!(has_pixels(&feeder), "the first card's picture was let go");
    let (listed, decoded) = (activity(&service).1, sources.reads());
    feeder.set_on_screen(&[scratch.0.join("day0")]);
    until(&mut feeder, |f| !f.pending());
    assert!(has_pixels(&feeder));
    assert_eq!((activity(&service).1, sources.reads()), (listed, decoded), "the card back in view was read again");
}

#[test]
fn a_picture_evicted_by_bytes_decodes_again_without_a_listing() {
    // Falsifier: drop the resolved cover offers instead of saving them for a follow-up.
    let scratch = Scratch::new();
    let first = scratch.0.join("day0");
    for folder in [&first, &scratch.0.join("day1")] {
        fs::create_dir(folder).unwrap();
        png(&folder.join("a.png"), [20, 10, 0]);
        fs::write(folder.join(crate::support::SELECTION_FILE), br#"{"rotations":{"a":1}}"#).unwrap();
    }
    let reader = reader();
    let sources = reader.sources.clone();
    let (service, keep) = service_with_cover_budget(reader, 16);
    let mut feeder = Feeder::open(&service, scratch.0.clone());
    until(&mut feeder, |f| !f.pending());
    let has_pixels =
        |f: &Feeder| matches!(&f.model().cards[0].covers[0], Some(Slot::Picture(p)) if p.pixels().is_some());
    assert!(!has_pixels(&feeder));
    assert_eq!(keep.kept_cover_bytes(), 16);
    assert_eq!((activity(&service).1, sources.reads()), (3, 2));
    feeder.set_on_screen(&[first]);
    assert!(feeder.pending(), "the seen cover needs restoring");
    until(&mut feeder, has_pixels);
    assert_eq!((activity(&service).1, sources.reads()), (3, 3));
    assert_eq!(feeder.model().cards[0].photos, 1);
}

#[test]
fn a_scroll_can_start_visible_counts_while_old_covers_are_parked() {
    let scratch = Scratch::new();
    for i in 0..10 {
        let folder = scratch.0.join(format!("day{i}"));
        fs::create_dir(&folder).unwrap();
        png(&folder.join("a.png"), [20, 10, 0]);
    }
    let (release, hold) = mpsc::channel();
    let hold = Mutex::new(Some(hold));
    let mut reader = reader();
    reader.cloud = Arc::new(move |_| {
        if let Some(hold) = hold.lock().unwrap().take() {
            let _ = hold.recv();
        }
        false
    });
    let service = FolderFacts::with_readers(reader, crate::review_peek::review_peek);
    let mut feeder = Feeder::open(&service, scratch.0.clone());
    until(&mut feeder, |f| f.model().cards.get(2).is_some_and(|c| c.counted));
    feeder.set_on_screen(&[scratch.0.join("day9")]);
    for _ in 0..4 {
        feeder.tick();
        activity(&service);
    }
    assert!(feeder.model().cards[9].counted, "old covers blocked new visible metadata");
    release.send(()).unwrap();
}

#[test]
fn only_visible_local_slots_get_a_second_cover_after_all_first_slots_arrive() {
    let scratch = Scratch::new();
    let shown = scratch.0.join("shown");
    let other = scratch.0.join("other");
    fs::create_dir(&shown).unwrap();
    fs::create_dir(&other).unwrap();
    let cloud = shown.join("a.png");
    let held_path = shown.join("c.png");
    wide_png(&cloud, 900);
    wide_png(&shown.join("b.png"), 900);
    wide_png(&held_path, 900);
    wide_png(&other.join("a.png"), 900);
    let (release, hold) = mpsc::channel();
    let hold = Mutex::new(Some(hold));
    let mut reader = reader();
    reader.cloud = Arc::new(move |path| {
        if path == held_path {
            if let Some(hold) = hold.lock().unwrap().take() {
                let _ = hold.recv();
            }
        }
        path == cloud
    });
    let (send, starts) = mpsc::channel();
    reader.slot_started = Some(send);
    let service = FolderFacts::with_readers(reader, crate::review_peek::review_peek);
    let mut feeder = Feeder::open(&service, scratch.0.clone());
    feeder.set_on_screen(std::slice::from_ref(&shown));
    until(&mut feeder, |f| f.model().cards.get(1).is_some_and(|c| c.covers[1].is_some()));
    std::thread::sleep(Duration::from_millis(1010));
    feeder.tick();
    let cover = &feeder.model().cards[1].covers;
    assert!(matches!(&cover[0], Some(Slot::CloudOnly)));
    assert!(
        matches!(&cover[1], Some(Slot::Picture(p)) if p.pixels().is_some_and(|pixels| pixels.width() == 256))
    );
    assert!(cover[2].is_none());
    assert!(starts.try_iter().all(|(_, _, size)| size == CoverSize::Thumbnail));
    release.send(()).unwrap();
    until(&mut feeder, |f| !f.pending());
    let [other_card, shown_card] = feeder.model().cards.as_slice() else { panic!() };
    assert!(
        matches!(&other_card.covers[0], Some(Slot::Picture(p)) if p.pixels().is_some_and(|pixels| pixels.width() == 256))
    );
    assert!(matches!(&shown_card.covers[0], Some(Slot::CloudOnly)));
    assert!(shown_card.covers[1..].iter().all(
        |c| matches!(c, Some(Slot::Picture(p)) if p.pixels().is_some_and(|pixels| pixels.width() == 480))
    ));
    let sharp: Vec<_> = starts.try_iter().filter(|s| s.2 == CoverSize::Card).map(|s| (s.0, s.1)).collect();
    assert_eq!(sharp, [(shown.clone(), 1), (shown, 2)]);
    assert_eq!(activity(&service).1, 3, "refinement listed a folder again");
}

#[test]
fn leaving_the_view_cancels_a_sharper_cover_before_its_worker_starts() {
    let scratch = Scratch::new();
    let shown = scratch.0.join("shown");
    fs::create_dir(&shown).unwrap();
    wide_png(&shown.join("shot.png"), 900);
    let mut reader = reader();
    let (send, starts) = mpsc::channel();
    reader.slot_started = Some(send);
    let service = FolderFacts::with_readers(reader, crate::review_peek::review_peek);
    let mut feeder = Feeder::open(&service, scratch.0.clone());
    until(&mut feeder, |f| !f.pending());
    feeder.set_on_screen(std::slice::from_ref(&shown));
    assert!(feeder.pending());
    let (release, hold) = mpsc::channel();
    service
        .jobs
        .send(Job::Inspect(Box::new(move || {
            let _ = hold.recv();
        })))
        .unwrap();
    std::thread::sleep(Duration::from_millis(1010));
    feeder.tick();
    feeder.set_on_screen(&[]);
    release.send(()).unwrap();
    activity(&service);
    until(&mut feeder, |f| !f.pending());
    assert!(
        matches!(&feeder.model().cards[0].covers[0], Some(Slot::Picture(p)) if p.pixels().is_some_and(|pixels| pixels.width() == 256))
    );
    assert!(starts.try_iter().all(|s| s.2 == CoverSize::Thumbnail));
    // Returning to the page row still permits a fresh request.
    feeder.set_on_screen(&[shown]);
    until(&mut feeder, |f| !f.pending());
    assert!(
        matches!(&feeder.model().cards[0].covers[0], Some(Slot::Picture(p)) if p.pixels().is_some_and(|pixels| pixels.width() == 480))
    );
}

#[test]
fn a_new_cover_size_replaces_the_same_cached_slot() {
    // Falsifier: accept a kept cover only at the exact requested size.
    let scratch = Scratch::new();
    wide_png(&scratch.0.join("shot.png"), 540);
    let (service, keep) = service_with_cover_budget(reader(), 1024 * 1024);
    let mut sharp = None;
    for (size, width) in [(CoverSize::default(), 256), (CoverSize::Card, 480), (CoverSize::Thumbnail, 480)] {
        let mut req = request(&scratch.0, Purpose::One);
        req.covers = 1;
        req.cover_size = size;
        let mut ticket = service.request(req);
        let facts = super::wait(&mut ticket, |f| matches!(f, Fact::Cover { .. }));
        let got = facts
            .iter()
            .find_map(|f| match f {
                Fact::Cover { slot: 0, result: Cover::Picture(p), .. } => Some(p),
                _ => None,
            })
            .unwrap();
        assert_eq!(got.width(), width, "{size:?}");
        assert_eq!(keep.kept_cover_bytes(), got.as_bytes().len(), "only one size can be kept");
        if size == CoverSize::Card {
            sharp = Some(got.clone());
        } else if let Some(pixels) = &sharp {
            assert_eq!(got.as_bytes().as_ptr(), pixels.as_bytes().as_ptr(), "reuse the sharp buffer");
        }
    }
    assert_eq!(activity(&service).1, 1);
}

#[test]
fn pinned_cards_keep_pin_order_and_front_page_facts() {
    let scratch = Scratch::new();
    let paths = ["Zebra", "Picks", "Album"].map(|n| scratch.0.join(n));
    for (i, folder) in paths.iter().enumerate() {
        fs::create_dir(folder).unwrap();
        for k in 1..=3 {
            png(&folder.join(format!("photo{k}.png")), [20 + i as u8, k, 60]);
        }
        fs::write(folder.join(crate::support::SELECTION_FILE),
            br#"{"photos":{"photo2":{"flag":true},"photo3":{"reject":true}}}"#).unwrap();
    }
    fs::create_dir(paths[2].join("Day")).unwrap();
    // The saved spelling is also the key for all subsequent facts.
    #[cfg(windows)]
    let paths = [paths[0].clone(), scratch.0.join("pIcKS"), paths[2].clone()];
    let service = service();
    let mut feeder = Feeder::pinned(&service, paths.to_vec());
    feeder.set_on_screen(&paths[2..]);
    until(&mut feeder, |f| {
        if f.model().cards.get(2).is_some_and(|c| c.blocks.first().is_some_and(|b| b.counted)) {
            return true;
        }
        assert!(f.model().cards.iter().take(2).all(|c| !c.counted));
        false
    });
    until(&mut feeder, |f| !f.pending());
    assert_eq!(feeder.model().cards.len(), 3);
    for (i, card) in feeder.model().cards.iter().enumerate() {
        assert_eq!(card.path, paths[i]);
        assert!(card.availability_known && card.available() && card.counted);
        assert_eq!((card.photos, card.kind), (3, Kind::Finished));
        let marks = card.marks.as_ref().unwrap();
        assert_eq!((marks.picks, marks.rejects, marks.positions.len()), (1, 1, 2));
        for (j, cover) in card.covers.iter().enumerate() {
            let Some(Slot::Picture(picture)) = cover else { panic!("missing cover") };
            assert_eq!(&picture.pixels().unwrap().as_bytes()[..4], &[20 + i as u8, j as u8 + 1, 60, 255]);
        }
    }
    assert_eq!(feeder.model().cards[1].own, Own::Picks);
    assert_eq!(feeder.model().cards[1].name, "Picks");
    assert_eq!(activity(&service).1, 4, "one listing per pin plus the one block");
}

#[test]
fn pinned_missing_folder_keeps_its_unavailable_card() {
    let scratch = Scratch::new();
    let missing = scratch.0.join("Disconnected");
    let service = service();
    let mut feeder = Feeder::pinned(&service, vec![missing.clone()]);
    until(&mut feeder, |f| !f.pending());
    let [card] = feeder.model().cards.as_slice() else { panic!("pin disappeared") };
    assert_eq!(card.path, missing);
    assert!(card.availability_known && !card.readable && !card.counted);
    assert_eq!(activity(&service).1, 0);
}

#[test]
fn pinned_slow_probe_leaves_details_and_other_pins_free() {
    let scratch = Scratch::new();
    let paths = ["Held", "Second", "Third"].map(|n| scratch.0.join(n));
    let other = scratch.0.join("Other");
    let event = other.join("Event");
    for path in paths.iter().chain([&event]) {
        fs::create_dir_all(path).unwrap();
        png(&path.join("photo.png"), [20, 30, 40]);
    }
    let (started, waiting) = mpsc::channel();
    let (release, fence) = mpsc::channel();
    let fence = Mutex::new(fence);
    let held = paths[0].clone();
    let service = FolderFacts::for_test_with_pin_probe(move |path, cancelled| {
        if path == held {
            started.send(()).unwrap();
            let _ = fence.lock().unwrap().recv();
        }
        crate::folder_facts::listing::one(path, cancelled)
    });
    let mut pins = Feeder::pinned(&service, paths.to_vec());
    // Only the held card is visible. It normally has first claim on detail work.
    pins.set_on_screen(&paths[..1]);
    let begin = Instant::now();
    loop {
        pins.tick();
        if waiting.try_recv().is_ok() {
            break;
        }
        assert!(begin.elapsed() < Duration::from_secs(5), "the first pin never entered its probe");
        std::thread::sleep(Duration::from_millis(1));
    }
    // Falsifier: run the exact-entry check as part of the shared detail job.
    let mut page = Feeder::open(&service, other);
    let mut beside = service.request(request(&event, Purpose::Beside));
    let mut beside_counted = false;
    let deadline = Instant::now() + Duration::from_secs(10);
    while page.pending() || beside.pending() {
        page.tick();
        beside_counted |= beside.drain().iter().any(|answer| {
            matches!(&answer.fact, Fact::Counts { folder, counts } if *folder == event && counts.photos == 1)
        });
        assert!(Instant::now() < deadline, "front-page detail or Beside waited behind the held probe");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(beside_counted);
    assert_eq!(page.model().cards[0].photos, 1);
    assert!(matches!(&page.model().cards[0].covers[0], Some(Slot::Picture(_))));

    let complete = |card: &crate::front_page::Card| {
        card.available() && card.counted && card.photos == 1 && matches!(&card.covers[0], Some(Slot::Picture(_)))
    };
    // Falsifier: a single serial probe lane, or an unknown visible pin that still blocks off-screen listings.
    until(&mut pins, |pins| pins.model().cards[1..].iter().all(complete));
    assert!(!pins.model().cards[0].availability_known);
    release.send(()).unwrap();
    until(&mut pins, |pins| !pins.pending());
    assert!(pins.model().cards.iter().all(complete), "the original late answer still fills its own card");
}

#[test]
fn pinned_drop_retires_a_held_probe_and_its_queue() {
    let scratch = Scratch::new();
    let paths = ["Held", "Queued"].map(|n| scratch.0.join(n));
    for path in &paths {
        fs::create_dir_all(path).unwrap();
    }
    let (started, waiting) = mpsc::channel();
    let (release, fence) = mpsc::channel();
    let (finished, observed) = mpsc::channel();
    let fence = Mutex::new(fence);
    let held = paths[0].clone();
    let service = FolderFacts::for_test_with_pin_probe(move |path, cancelled| {
        started.send(path.to_owned()).unwrap();
        if path == held {
            let _ = fence.lock().unwrap().recv();
            finished.send(cancelled()).unwrap();
        }
        crate::folder_facts::listing::one(path, cancelled)
    });
    let mut pins = Feeder::pinned(&service, paths.to_vec());
    pins.tick();
    pins.tick();
    assert_eq!(waiting.recv_timeout(Duration::from_secs(5)).unwrap(), paths[0]);
    // Falsifier: keep the availability batch live when dropping the feeder.
    drop(pins);
    release.send(()).unwrap();
    assert!(observed.recv_timeout(Duration::from_secs(5)).unwrap());
    assert_eq!(activity(&service).1, 0);

    // Fence the probe queue with a fresh batch. The retired second path never starts.
    let fresh = scratch.0.join("Fresh");
    fs::create_dir(&fresh).unwrap();
    let mut pins = Feeder::pinned(&service, vec![fresh.clone()]);
    until(&mut pins, |pins| !pins.pending());
    assert_eq!(waiting.try_iter().collect::<Vec<_>>(), [fresh]);
    assert_eq!(activity(&service).1, 1);
}

#[cfg(windows)]
#[test]
fn pinned_cloud_folder_is_never_listed() {
    use windows::{core::HSTRING, Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_OFFLINE}};
    let scratch = Scratch::new();
    let remote = scratch.0.join("Remote");
    fs::create_dir(&remote).unwrap();
    unsafe { SetFileAttributesW(&HSTRING::from(remote.as_os_str()), FILE_ATTRIBUTE_OFFLINE) }.unwrap();
    let service = service();
    let mut feeder = Feeder::pinned(&service, vec![remote]);
    until(&mut feeder, |f| !f.pending());
    let card = &feeder.model().cards[0];
    assert!(card.cloud && card.availability_known && !card.readable && !card.counted);
    assert_eq!(activity(&service).1, 0);
}

#[test]
fn pinned_dropping_the_feeder_cancels_unstarted_listings() {
    let scratch = Scratch::new();
    let paths: Vec<_> = (0..8).map(|i| scratch.0.join(format!("folder{i}"))).collect();
    for path in &paths { fs::create_dir(path).unwrap(); }
    let service = service();
    let mut feeder = Feeder::pinned(&service, paths);
    assert!(feeder.tick()); // deliver names; no work admitted yet
    let (release, held) = mpsc::channel();
    service.jobs.send(Job::Inspect(Box::new(move || { let _ = held.recv(); }))).unwrap();
    feeder.tick();
    drop(feeder);
    release.send(()).unwrap();
    assert_eq!(activity(&service).1, 0);
}

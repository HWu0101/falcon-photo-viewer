//! The Library keeps its folder and its roll while the photo view is shown (`roll_view.rs`: `library_folder`, the
//! parked session in `frame`, `render`'s check). A child module of `roll_view_tests.rs`: its window, its generated tree
//! and its helpers; the click and the made-up engine are `roll_open_tests.rs`'s. Each row names the edit that makes
//! it fail.

use super::*;
use crate::{library_open::Ticket, roll_open};

/// One tick as `main.rs` runs it: `open` is the folder the photo view has open, `library_list` whether its list is
/// one the Library opened.
fn tick(app: &ui::MainWindow, view: &mut RollView, open: Option<&Path>, library_list: bool) {
    let kept = view.folder();
    view.frame(app, library_folder(open, library_list, kept.as_deref(), None));
}
fn shown(view: &RollView) -> Arc<RollSnapshot> {
    view.session.as_ref().and_then(|s| s.shown.clone()).expect("a shown snapshot")
}
fn r() -> &'static Path {
    Path::new("R")
}

/// Drive one generated tile decode at a time after the Photo switch. With two unencoded batches
/// a third cannot stage. Falsifier: keep submitting it while parked and the upload count reaches
/// three before the Library has drawn either batch. On return the held pixels must still land.
#[test]
fn cache_fill_parked_library_leaves_the_upload_lane_free_when_both_batches_wait_for_a_draw() {
    let Some(gpu) = require_gpu() else { return };
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["generated".into()], 60, None);
    let up = uploader(&gpu.0);
    let submissions = Arc::new(AtomicUsize::new(0));
    let count = submissions.clone();
    let door = up.door.clone();
    let (done, completed) = std::sync::mpsc::channel();
    let (feed, tokens) = std::sync::mpsc::channel();
    let tokens = Arc::new(Mutex::new(tokens));
    let mut rig = real_gear(&up);
    rig.upload = Arc::new(move |work| {
        count.fetch_add(1, Ordering::SeqCst);
        let done = done.clone();
        door(Box::new(move |device, stager| {
            work(device, stager);
            let _ = done.send(());
        }))
    });
    rig.service = Arc::new(move |_, output, colour| {
        let tokens = tokens.clone();
        ThumbService::with(DriveScheduler::new(VolumeKind::InternalSsd, 1, 1), output, colour,
            Arc::new(|_, _| falcon_decode::head::HeadFacts { stored_dims: Some((24, 16)), ..Default::default() }),
            Arc::new(|_| false), Arc::new(move |_, emit| {
                if tokens.lock().unwrap().recv_timeout(Duration::from_secs(15)).is_ok() {
                    emit(State::Sharp, flat(SHARP, 24, 16));
                }
                Ok(())
            }), Arc::new(|_| crate::review_peek::ReviewPeek::Absent))
    });
    let mut view = view_with(&app, &tree, Some(rig), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, 60, true);
    draw(&app, &mut view, &gpu);
    library(&app, false);
    tick(&app, &mut view, Some(r()), false);
    let picture = view.picture().unwrap();
    for n in 1..=2 {
        feed.send(()).unwrap();
        // Flight has sent Back::Done before the next tile is decoded.
        completed.recv_timeout(Duration::from_secs(10)).expect("tile staged");
        assert_eq!(picture.measure(Default::default()).counts["prepared_batches"], n);
    }
    feed.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let counts = picture.measure(Default::default()).counts;
        if counts["waiting_pixels"] != 0 || submissions.load(Ordering::SeqCst) > 2 { break; }
        assert!(Instant::now() < deadline, "third tile never reached staging");
        std::thread::yield_now();
    }
    // Measurement is answered at the start of a worker turn. Cross that turn's admission
    // before checking how many jobs reached the shared upload lane.
    picture.measure(Default::default());
    assert_eq!(submissions.load(Ordering::SeqCst), 2, "a parked roll cannot encode a third batch");
    drop(feed);
    library(&app, true);
    draw_until(&app, &mut view, &gpu, "three retained tiles land on return", |v| {
        states(v).iter().filter(|&&state| state != 0).count() >= 3
    });
}
/// One shoot of 120 photos: one slice, so no later re-order of slices can move the roll or bring another snapshot
/// once the walk has ended (with several shoots a re-order may still arrive after `until`, and the first tile in view
/// keeps its place through it: the position changes).
fn one_shoot(app: &ui::MainWindow) -> (Arc<Tree>, RollView) {
    let tree = Tree::new(vec!["a".into()], 120, None);
    let view = view_over(app, &tree);
    (tree, view)
}

/// LIBRARY, PHOTO VIEW, LIBRARY (by the switch; the photo view's list ordinary, the same folder): the same session.
/// The snapshot shown is the same `Arc` at the first frame back, the roll stands where it stood, the lister was not
/// called again, no session was ended; and while the Library is not mounted no frame's work is done.
///
/// FALSIFIERS (`roll_view.rs`, `frame`): end the session whenever the Library is not mounted (`self.leave(app)` with
/// no condition, the rule before 17 November 2026): a session is counted as ended, the lister is called again and the
/// roll is back at its top; move `FRAMES` above the `library-mounted` check: frames are counted while parked.
#[test]
fn roll_park_library_photo_view_library_is_the_same_roll() {
    let app = boot(1280.0, 800.0);
    let (tree, mut view) = one_shoot(&app);
    library(&app, true);
    until(&app, &mut view, 120, true);
    wheel(&app, -300.0, i_slint_core::input::TouchPhase::Cancelled);
    tick(&app, &mut view, Some(r()), false);
    flush();
    assert_eq!(view.pos(&app), 300.0);
    let (snap, lists, frames) = (shown(&view), tree.lists.load(Ordering::SeqCst), FRAMES.with(Cell::get));
    library(&app, false);
    for _ in 0..50 {
        tick(&app, &mut view, Some(r()), false);
    }
    flush();
    assert_eq!(mounted(&app), 0);
    assert_eq!(FRAMES.with(Cell::get), frames, "no frame's work while the Library is not mounted");
    assert_eq!((view.session.is_some(), view.cancelled), (true, 0), "the roll is parked, not ended");
    library(&app, true);
    tick(&app, &mut view, Some(r()), false);
    assert!(Arc::ptr_eq(&shown(&view), &snap), "the first frame back shows the same snapshot");
    flush();
    for _ in 0..3 {
        tick(&app, &mut view, Some(r()), false);
        flush();
    }
    assert!(Arc::ptr_eq(&shown(&view), &snap), "and goes on showing it");
    assert_eq!(view.pos(&app), 300.0, "the roll stands where it stood");
    assert_eq!((tree.lists.load(Ordering::SeqCst), view.cancelled), (lists, 0), "the walk was not started again, no session ended");
    assert_eq!(FRAMES.with(Cell::get), frames + 4, "and the frames' work goes on");
    library(&app, false);
    view.frame(&app, None);
}

#[test]
fn handoff_148_library_entry_jump_adds_no_scroll_travel() {
    let app = boot(1280.0, 800.0);
    let (_tree, mut view) = one_shoot(&app);
    library(&app, true);
    until(&app, &mut view, 120, true);
    let snapshot = shown(&view);
    let rank = snapshot.order.photos.len() - 1;
    let photo = snapshot.order.photos[rank];
    view.photo_shown(Box::new(move || Some(crate::roll_stand::Shown::Library(Some(
        crate::library_open::ReturnPoint { snapshot: snapshot.clone(), photo, rank },
    )))));
    library(&app, false);
    tick(&app, &mut view, Some(r()), false);
    library(&app, true);
    let before = view.scroll_travel();
    tick(&app, &mut view, Some(r()), false);
    assert!(view.pos(&app) > 0.0, "the returning photo moved the roll");
    assert_eq!(view.scroll_travel(), before, "falsifier: use the viewport position as scroll travel");
    wheel(&app, 300.0, i_slint_core::input::TouchPhase::Cancelled);
    tick(&app, &mut view, Some(r()), false);
    flush();
    assert!(view.scroll_travel() > before, "actual wheel scrolling adds travel");
    let after_wheel = view.scroll_travel();
    app.invoke_roll_seek(0.5);
    tick(&app, &mut view, Some(r()), false);
    assert!(view.scroll_travel() > after_wheel, "the scrollbar adds travel");
    let after_seek = view.scroll_travel();
    app.invoke_roll_seek_top();
    tick(&app, &mut view, Some(r()), false);
    assert_eq!(view.pos(&app), 0.0);
    assert_eq!(view.scroll_travel(), after_seek, "a programmatic seek adds no travel");
}

/// AFTER A CLICK'S LANDING the photo view names the photo's own folder (a SUBFOLDER of the Library's) and its list
/// is the Library's: the roll stays the roll of the Library's folder, parked; coming back it is the same session, not
/// a new one for the subfolder.
///
/// FALSIFIERS: in `library_folder` answer `open` whatever the list is: coming back,
/// the session for `R` is ended and a new one walks `R/a`; in `frame`, end a parked session whose folder is not
/// `open` before the rule is asked (hand `open` in place of the rule's answer in `tick`, as `main.rs` did).
#[test]
fn roll_park_after_a_clicks_landing_the_roll_is_still_the_librarys_folder() {
    let app = boot(1440.0, 900.0);
    let tree = Tree::new(vec!["a".into()], 120, None); // one slice: see `one_shoot`
    let (view, asked) = open::wired(&app, &tree, 1);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 120, true);
    wheel(&app, -40.0, i_slint_core::input::TouchPhase::Cancelled);
    tick(&app, &mut view.borrow_mut(), Some(r()), false);
    flush();
    let snap = open::shown(&view);
    let (pos, lists) = (view.borrow().pos(&app), tree.lists.load(Ordering::SeqCst));
    assert_eq!(pos, 40.0);
    let t = snap.layout.tile_rect(3).unwrap();
    open::click(&app, open::in_window(&app, &view, t.x + t.w / 2.0, t.y + t.h / 2.0));
    assert_eq!(asked.borrow().len(), 1, "the engine was asked");
    roll_open::landed(&app.as_weak(), Ticket { session: 1, request: 1, moving: false });
    flush();
    assert!(!app.get_library_mounted(), "the click's landing shows the photo view");
    // The photo view now has the photo's own folder open, and its list is the Library's.
    let sub = r().join("a");
    for _ in 0..20 {
        tick(&app, &mut view.borrow_mut(), Some(&sub), true);
    }
    assert_eq!((view.borrow().session.is_some(), view.borrow().cancelled), (true, 0), "parked under the subfolder's photo");
    library(&app, true);
    for _ in 0..3 {
        tick(&app, &mut view.borrow_mut(), Some(&sub), true);
        flush();
    }
    assert_eq!(view.borrow().folder().as_deref(), Some(r()), "the roll is the Library's own folder's, not the subfolder's");
    assert!(Arc::ptr_eq(&open::shown(&view), &snap), "the same snapshot");
    assert_eq!(view.borrow().pos(&app), pos, "the same position");
    assert_eq!((tree.lists.load(Ordering::SeqCst), view.borrow().cancelled), (lists, 0), "no new walk, no session ended");
    library(&app, false);
    view.borrow_mut().frame(&app, None);
}

/// WHEN THE ROLL ENDS: no folder open; the photo view's ordinary list is of ANOTHER folder: a parked roll ends AT ONCE (it cannot be come back to, so nothing of it is
/// held while the person browses elsewhere), and the Library mounted over that folder starts a new session that
/// walks it. It does NOT end for an ordinary list of the same folder.
///
/// FALSIFIERS (`frame`'s parked check): drop `Some(&*s.root) != open` (no folder open, and another folder's ordinary list, end nothing while parked). In
/// `library_folder` answer the roll's folder for an ordinary list too (the Library mounted over folder `Q` goes on
/// showing `R`).
#[test]
fn roll_park_the_roll_ends_with_no_folder_or_another_folder() {
    let app = boot(1280.0, 800.0);
    let (tree, mut view) = one_shoot(&app);
    let q = Path::new("Q");
    // no folder open while it is parked
    library(&app, true);
    until(&app, &mut view, 120, true);
    library(&app, false);
    tick(&app, &mut view, Some(r()), false);
    assert_eq!((view.session.is_some(), view.cancelled), (true, 0), "parked");
    tick(&app, &mut view, None, false);
    assert_eq!((view.session.is_some(), view.cancelled), (false, 1), "no folder open");
    assert_eq!(app.get_roll_walk_state(), 0, "and what the session's end gives back is given back");
    // an ordinary list of the same folder: the roll goes on
    library(&app, true);
    until(&app, &mut view, 120, true);
    let (snap, lists) = (shown(&view), tree.lists.load(Ordering::SeqCst));
    library(&app, false);
    for _ in 0..5 {
        tick(&app, &mut view, Some(r()), false);
    }
    library(&app, true);
    tick(&app, &mut view, Some(r()), false);
    assert!(Arc::ptr_eq(&shown(&view), &snap) && view.cancelled == 1, "an ordinary list of the same folder ends nothing");
    // an ordinary list of another folder: the parked roll ends at once; the Library mounted starts one for that folder
    library(&app, false);
    for _ in 0..5 {
        tick(&app, &mut view, Some(q), false);
    }
    assert_eq!((view.folder().as_deref(), view.cancelled, tree.lists.load(Ordering::SeqCst)), (None, 2, lists), "another folder's ordinary list: the parked roll ended at once");
    library(&app, true);
    tick(&app, &mut view, Some(q), false);
    assert_eq!((view.folder().as_deref(), view.cancelled), (Some(q), 2), "the Library mounted: a new roll for that folder");
    let end = Instant::now() + Duration::from_secs(10);
    while tree.lists.load(Ordering::SeqCst) == lists {
        assert!(Instant::now() < end, "the new session's walk never listed a folder");
        std::thread::yield_now();
    }
    library(&app, false);
    view.frame(&app, None);
}

/// A WALK STILL RUNNING WHEN THE ROLL IS PARKED is not cancelled, and goes on to its end after coming back: every
/// photo once (400 shoots of 10, one shoot's listing held until the roll is parked).
///
/// FALSIFIER: call `s.model.cancel()` when the Library is not mounted (in `frame`'s parked branch): the held shoot's
/// photos never come (the wait for 4,000 runs out).
#[test]
fn roll_park_a_running_walk_goes_on_to_its_end_after_coming_back() {
    let app = boot(1600.0, 1000.0);
    let names: Vec<String> = (0..400).map(|i| format!("s{i:04}")).collect();
    let tree = Tree::new(names, 10, Some("s0200"));
    let mut view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &mut view, 3990, false); // every shoot but the held one, whose listing still stands
    let frames = FRAMES.with(Cell::get);
    library(&app, false);
    tick(&app, &mut view, Some(r()), false);
    tree.open();
    std::thread::sleep(Duration::from_millis(120));
    for _ in 0..20 {
        tick(&app, &mut view, Some(r()), false);
    }
    assert_eq!((FRAMES.with(Cell::get), view.cancelled), (frames, 0), "parked: nothing is installed, nothing ended");
    assert_eq!(shown(&view).order.photos.len(), 3990, "what is shown is what was shown");
    library(&app, true);
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        tick(&app, &mut view, Some(r()), false);
        if view.snapshot().is_some_and(|s| s.order.photos.len() == 4000 && s.progress == Progress::Finished) {
            break;
        }
        assert!(Instant::now() < end, "the walk parked while running never reached its end");
        std::thread::yield_now();
    }
    let snap = view.snapshot().unwrap().clone();
    assert_eq!(snap.order.photos.iter().collect::<HashSet<_>>().len(), 4000, "every photo once");
    assert_eq!((tree.lists.load(Ordering::SeqCst), view.cancelled), (401, 0), "each folder listed once: the walk was not started again");
    library(&app, false);
    view.frame(&app, None);
}

/// THE RULE ALONE: which folder the Library must show, from the folder the photo view has open, whether the photo
/// view's list is one the Library opened, the roll's own folder, and the folder above the open one that a title bar
/// folder menu showed the Library on (`roll_open::library_above`).
///
/// FALSIFIER: any other answer in `library_folder` (answer `open` always: the rows with the Library's list red; answer
/// the roll's folder always: the ordinary rows red; drop the `None` arm: a roll with no folder open is kept; drop the
/// `above` arm: the rows with a folder above red).
#[test]
fn roll_park_the_rule_alone() {
    let (r, q, sub) = (Path::new("R"), Path::new("Q"), Path::new("R/a"));
    #[rustfmt::skip]
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    let table: [(Option<&Path>, bool, Option<&Path>, Option<&Path>, Option<&Path>); 17] = [
        // no folder open: nothing to show, whatever else
        (None,      false, None,    None,    None),
        (None,      true,  None,    None,    None),
        (None,      false, Some(r), None,    None),
        (None,      true,  Some(r), None,    None),
        (None,      false, Some(r), Some(r), None),
        // no roll: the photo view's folder
        (Some(r),   false, None,    None,    Some(r)),
        (Some(r),   true,  None,    None,    Some(r)),
        (Some(sub), true,  None,    None,    Some(sub)),
        // a roll and the Library's list: the roll's folder stays
        (Some(sub), true,  Some(r), None,    Some(r)),
        (Some(q),   true,  Some(r), None,    Some(r)),
        (Some(sub), true,  Some(q), Some(r), Some(q)),
        // a roll and an ordinary list: the photo view's folder
        (Some(r),   false, Some(r), None,    Some(r)),
        (Some(sub), false, Some(r), None,    Some(sub)),
        (Some(q),   false, Some(r), None,    Some(q)),
        // an ordinary list and a folder above it shown in the Library: that folder, with or without a roll
        (Some(sub), false, None,    Some(r), Some(r)),
        (Some(sub), false, Some(r), Some(r), Some(r)),
        (Some(sub), false, Some(sub), Some(r), Some(r)),
    ];
    for (open, library_list, roll, above, answer) in table {
        assert_eq!(library_folder(open, library_list, roll, above), answer, "open {open:?}, the Library's list {library_list}, the roll's folder {roll:?}, above {above:?}");
    }
}

/// THE PICTURE OF A PARKED ROLL is kept and not worked on: while the Library is not mounted `render` draws nothing
/// and asks the thumbnail service nothing, the service and every stored tile stay; back in the Library the first
/// frame is complete (every tile sharp) and no tile is asked again. Once release is due the hidden graphics
/// allocations fall in steps; RAM expiry protects the current and explicitly requested photos.
///
/// FALSIFIERS: drop the `library-mounted` check from `render` (the picture's work grows while parked); end the
/// picture when the roll is parked (`p.end(..)` in `frame`'s parked branch: a second service is made and every tile
/// in view is read again).
#[test]
fn roll_park_a_parked_rolls_picture_is_kept_and_no_tile_is_asked_again() {
    let Some(gpu) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let app = boot(1600.0, 1000.0);
    let tree = Tree::new(vec!["a".into()], 3000, None);
    let (readers, up) = (Readers::new(0), uploader(&gpu.0));
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    let allocations = Rc::new(std::cell::RefCell::new(Vec::new()));
    let observed = allocations.clone();
    view.before_graphics_allocation(Box::new(move |new, live| observed.borrow_mut().push((new, live))));
    library(&app, true);
    until(&app, &mut view, 3000, true);
    view.render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
    let picture = view.picture().unwrap();
    let image = picture.target().unwrap();
    let output_bytes = u64::from(image.width()) * u64::from(image.height()) * 4;
    assert!(picture.page_bytes() > 0);
    assert_eq!(allocations.borrow()[0].0, picture.page_bytes() + output_bytes,
        "first-draw headroom includes the actual new arrays and output texture");
    let count = allocations.borrow().len();
    view.render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
    assert_eq!(allocations.borrow().len(), count, "existing allocations need no notice");
    let sharp = |v: &RollView| {
        let s = states(v);
        !s.is_empty() && s.iter().all(|s| *s == 2)
    };
    draw_until(&app, &mut view, &gpu, "every tile in the picture is sharp", |v| sharp(v));
    // The thumbnail jobs asked (the tiles in the picture and those around it), the services made and dropped. (The
    // heads' reads are not counted here: the dates of the slice go on being read after the tiles are sharp.)
    let seen = |readers: &Readers| (readers.sizes.lock().unwrap().len(), readers.made.load(Ordering::Acquire), readers.dropped.load(Ordering::Acquire));
    // Until the service is quiet: no new job for 300 ms of frames.
    let (mut last, mut since) = (seen(&readers), Instant::now());
    draw_until(&app, &mut view, &gpu, "the thumbnail service is quiet", |_| {
        let now = seen(&readers);
        if now != last {
            (last, since) = (now, Instant::now());
        }
        since.elapsed() > Duration::from_millis(300)
    });
    let (before, work) = (seen(&readers), PICTURE_WORK.with(Cell::get));
    assert_eq!((before.1, before.2), (1, 0), "one service");
    library(&app, false);
    for _ in 0..30 {
        tick(&app, &mut view, Some(r()), false);
        view.render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
    }
    assert_eq!(PICTURE_WORK.with(Cell::get), work, "nothing is drawn while the roll is parked");
    assert_eq!(seen(&readers), before, "nothing is asked, the service stays");
    assert!(view.picture().is_some() && app.get_roll_picture().size().width > 0, "the picture is kept");
    let snapshot = shown(&view);
    let point = |s: &Arc<RollSnapshot>, rank: usize| crate::roll_stand::Shown::Library(Some(crate::library_open::ReturnPoint {
        snapshot: s.clone(), photo: s.order.photos[rank], rank,
    }));
    let at = snapshot.clone();
    view.photo_shown(Box::new(move || Some(point(&at, 0))));
    let before_ranks = view.picture().unwrap().landed_ranks(&snapshot);
    let (graphics, ram) = view.parked_bytes();
    let output = view.picture().unwrap().target().unwrap();
    let pages = graphics - u64::from(output.width()) * u64::from(output.height()) * 4;
    let middle = pages / 3;
    view.release_parked(&app, &gpu.0, &gpu.1, middle, usize::MAX, u64::MAX, &[]);
    let (smaller, retained) = view.parked_bytes();
    assert!(view.rebuild_bytes() >= smaller && view.rebuild_bytes() <= pages, "return reserves the uncompacted arrays");
    assert!(smaller > 0 && smaller <= middle, "the intermediate step shrinks an actual allocation");
    let nearer = view.picture().unwrap().landed_ranks(&snapshot);
    assert!(nearer.last() < before_ranks.difference(&nearer).next(), "every released tile was farther than the survivors");
    assert_eq!(retained, ram, "card compaction leaves the RAM copies");
    view.release_parked(&app, &gpu.0, &gpu.1, 0, usize::MAX, 0, &[]);
    assert_eq!(view.parked_bytes(), (0, ram));
    assert_eq!(app.get_roll_picture().size().width, 0, "an expired parked Library releases its display texture");
    library(&app, true);
    tick(&app, &mut view, Some(r()), false);
    view.render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
    assert!(sharp(&view), "the first frame back is complete");
    assert_eq!(view.rebuild_bytes(), 0, "the returning draw has provisioned its arrays");
    // Photo list positions 0, 1, 2 are deliberately in a different order to the roll.
    // Position 0 is on screen in the Library, 1 is far away, and 2 was the last requested photo.
    let place = view.visible_place(&app).unwrap();
    let ranks_in_roll = [place.rank, snapshot.order.photos.len() - 1, place.rank + 1];
    let distance = |position: usize| {
        let key = snapshot.order.photos[ranks_in_roll[position]];
        let node = &snapshot.folders[&key.folder];
        let shot = node.record.shot(&node.path, key.row as usize);
        view.cache_rank(&place, node.record.folder, &shot).unwrap().abs_diff(place.rank)
    };
    let _ids = crate::identity::test_ids(3);
    let mut store = crate::L2Store::new(crate::l2::L2_BOOT_FLOOR, 16 << 30);
    for i in 0..3 {
        store.insert_developed(i, crate::l2::DevelopedFrame { w: 1, h: 1, epoch: 0,
            pixels: Arc::new(crate::l2::DevelopedPixels::OutputRgba(vec![0; 4])) }, 2, &|i| i == 2);
    }
    store.trim_parked(8, &distance, &|i| i == 2);
    assert!(store.developed(1, 0).is_none(), "the hidden photo farthest from the Library place expires first");
    assert!(store.developed(0, 0).is_some() && store.developed(2, 0).is_some());

    for _ in 0..10 {
        tick(&app, &mut view, Some(r()), false);
        view.render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
    }
    assert_eq!(seen(&readers), before, "no tile is asked again, no second service");
    app.invoke_roll_seek(0.4);
    tick(&app, &mut view, Some(r()), false);
    assert!(view.pos(&app) > 2.0 * f64::from(app.get_roll_view_h()),
        "the viewport left behind is far from the returning photo");
    library(&app, false);
    tick(&app, &mut view, Some(r()), false);
    let ranks = |v: &RollView| v.picture().unwrap().kept.lock().unwrap().retained_ranks(&snapshot);
    let all = ranks(&view);
    let last = *all.last().unwrap();
    let requested = [point(&snapshot, last)];
    let height = f64::from(app.get_roll_view_h());
    let near = |rank| snapshot.layout.tile_rect(rank).is_some_and(|r| r.y < 2.0 * height - TOP_PAD);
    let protected: std::collections::BTreeSet<_> = all.iter().copied().filter(|&rank| near(rank)).collect();
    assert!(protected.len() > 1 && all.len() > protected.len());
    // Like the live tick, retry if the parked worker held the retained-store lock.
    let expire_until = |view: &mut RollView, graphics, ram, requested: &[crate::roll_stand::Shown],
        what: &str, done: &dyn Fn(&std::collections::BTreeSet<usize>) -> bool| {
        draw_until(&app, view, &gpu, what, |v| {
            v.release_parked(&app, &gpu.0, &gpu.1, graphics, ram, 0, requested);
            done(&ranks(v))
        });
    };
    expire_until(&mut view, u64::MAX, ram / 2, &requested, "the parked store expires distant copies",
        &|kept| kept.len() < all.len());
    let partial = ranks(&view);
    assert!(partial.contains(&0) && partial.contains(&last));
    assert!(partial.iter().copied().filter(|&r| r != last).max() < all.difference(&partial).next().copied());
    let expiry = |mode, integrated| {
        use crate::background_memory::{Background, ParkedSample, Policy};
        let at = Instant::now();
        let mut b = Background::new();
        let sample = ParkedSample { library_shown: false, position: 0.0, graphics: 0, ram,
            ram_room: 2 << 30, usable_vram: if integrated { 2_000_000_000 } else { crate::VRAM_USABLE_HIGH },
            integrated, pressure: 0.0, exhausted: false };
        b.step_view(at, mode, Policy::BALANCED, sample);
        b.step_view(at + Duration::from_secs(120), mode, Policy::BALANCED,
            ParkedSample { position: 240.0, pressure: 1.0, ..sample }).ram.unwrap()
    };
    let eco = expiry(crate::support::MODE_POWER_SAVER, false);
    assert_eq!(eco, 0);
    let eco_kept = protected.iter().copied().chain([last]).collect();
    expire_until(&mut view, u64::MAX, eco, &requested,
        "Eco keeps the returning screen, its neighboring screen and the requested tile",
        &|kept| *kept == eco_kept);
    let small_integrated = expiry(crate::support::MODE_BALANCED, true);
    assert_eq!(small_integrated, ram / 128, "small graphics tier and small RAM room each use a quarter");
    expire_until(&mut view, 0, small_integrated, &[],
        "the small integrated tier keeps both screens and drops the tile no longer requested",
        &|kept| *kept == protected);
    assert_eq!(view.parked_bytes().0, 0, "the next frame must restore its visible tiles from RAM");
    let reads_before = readers.read().len();
    library(&app, true);
    tick(&app, &mut view, Some(r()), false);
    view.render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
    assert!(sharp(&view), "return after RAM expiry restores the visible tiles in the first frame");
    let visible = snapshot.layout.rows_in(-TOP_PAD..height - TOP_PAD);
    let read = readers.read();
    assert!(
        read[reads_before..].iter().all(|&row| !visible.iter().any(|r| r.ranks.contains(&row))),
        "no reads for the returning screen",
    );
    library(&app, false);
    view.frame(&app, None);
}

/// The accepted folder feeds both views, including a crumb open while the Library is mounted.
#[test]
fn roll_park_front_page_follows_the_landing_and_keeps_the_library() {
    use crate::folder_opening::{finish_open, FolderMemory};
    use slint::Model;
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let temp = std::env::temp_dir().join(format!("falcon-front-{}-{nonce}", std::process::id()));
    let root = temp.join("2026");
    let shoot = root.join("event");
    std::fs::create_dir_all(&shoot).unwrap();
    std::fs::write(shoot.join("one.jpg"), []).unwrap();

    let app = boot(1280.0, 800.0);
    let memory = FolderMemory::new(&crate::support::Settings::default(), "", 0);
    assert!(memory.open_folder.borrow().is_none());
    memory.land(&shoot, true, false, None);
    let (send, recv) = std::sync::mpsc::channel();
    let roll = std::rc::Rc::new(std::cell::RefCell::new(RollView::with(&app, Box::new(|root, width, size| {
        RollModel::start(Arc::new(falcon_decode::walk::DiskLister), root, app_walk_config(), width, size)
    }), None)));
    crate::library_bridge::wire_title_crumb(&app, move |path| send.send(path).unwrap(), &roll, || None, |_, _| {});
    library(&app, true);
    app.invoke_title_crumb(0, root.to_string_lossy().as_ref().into());
    let asked = recv.try_recv().unwrap();
    assert_eq!(asked, root);
    assert_eq!(memory.open_folder.borrow().as_deref(), Some(shoot.as_path()));
    let (scan, page) = std::thread::spawn(move || {
        finish_open(falcon_decode::FolderCatalogue::read(&asked, || false).unwrap(), || false).unwrap()
    }).join().unwrap();
    assert!(page && scan.shots.is_empty());
    memory.land(&root, false, page, None);
    crate::folder_opening::publish_landing(&app, &root, page);
    app.set_empty_state(true);
    assert!(!app.get_front_page_open(), "Library stays mounted while the page is parked");
    assert_eq!(memory.cur_dir.borrow().as_str(), shoot.to_string_lossy());
    assert!(app.get_library_mounted());
    assert_eq!(memory.open_folder.borrow().as_deref(), Some(root.as_path()));
    let mut view = roll.borrow_mut();
    let timeout = Instant::now() + Duration::from_secs(30);
    loop {
        tick(&app, &mut view, memory.open_folder.borrow().as_deref(), false);
        if view.snapshot().is_some_and(|s| s.progress == Progress::Finished && s.order.photos.len() == 1) { break; }
        assert!(Instant::now() < timeout, "the accepted root never showed its descendant");
        std::thread::yield_now();
    }
    assert_eq!(view.folder().as_deref(), Some(root.as_path()));
    crate::title_row::tick(&app, Some(&root), Some(&shoot));
    assert_eq!(Path::new(app.get_tb_crumbs().iter().last().unwrap().path.as_str()), shoot);
    app.invoke_toolbar_action("photo-view".into(), 0.0, 0.0);
    crate::title_row::tick(&app, memory.open_folder.borrow().as_deref(), None);
    assert!(!app.get_library_mounted());
    assert!(app.get_front_page_open() && app.get_empty_state());
    let expected = crate::title_row::crumbs(&root, None);
    let published: Vec<_> = app.get_tb_crumbs().iter().map(|c| c.path.to_string()).collect();
    assert_eq!(published, expected.iter().map(|c| c.path.as_str()).collect::<Vec<_>>());
    assert!(app.get_tb_row().iter().any(|c| c.active && Path::new(c.path.as_str()) == root));
    assert_eq!(app.get_front_page_name(), "2026");
    assert_eq!(Path::new(app.get_front_page_folder().as_str()), root);
    crate::folder_opening::wire_front(&app, &memory, Rc::new(|_, _| panic!("Show all reopened the folder")));
    app.invoke_front_show_all();
    assert!(app.get_library_mounted() && !app.get_front_page_open());
    assert_eq!(crate::title_row::photo_crumbs(), crate::title_row::crumbs(&root, None));
    memory.land(&temp, false, false, None);
    assert!(memory.open_folder.borrow().is_none(), "No photos retires the roll root");
    view.leave(&app);
    drop(view);
    std::fs::remove_dir_all(temp).unwrap();
}

/// BACK TO ANOTHER FOLDER'S LIBRARY BRINGS BACK ITS TIMELINE LEVEL (Codex review 138, finding 6). In the Library on `R`
/// the person picks Timeline, Years; opens `Q` while the Library stays shown (the roll on `R` ends, and its end puts the
/// window's choice back to Folder); presses Back (the window's own wiring, `folder_opening::wire_front`): `R` is opened,
/// and the roll that starts on it is in Timeline, Years again, asked of its order worker; the chain keeps that place
/// (Timeline, Years), not Folder.
///
/// FALSIFIER (roll_view.rs `frame`): drop the `apply_cut_for` after a session's start (the Library on `R` comes back
/// in Folder, and the chain's place takes Folder).
#[test]
fn roll_park_back_to_another_folders_library_brings_back_its_timeline_level() {
    use crate::folder_opening::front_nav::{look_at_window, photo_side, place_now, Place};
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["a".into()], 12, None);
    let mut view = view_over(&app, &tree);
    let memory = crate::folder_opening::FolderMemory::new(&crate::Settings::default(), "", 0);
    let opened: std::rc::Rc<std::cell::RefCell<Vec<PathBuf>>> = Default::default();
    crate::folder_opening::wire_front(&app, &memory, {
        let o = opened.clone();
        std::rc::Rc::new(move |path, _| o.borrow_mut().push(path))
    });
    let look = |open: &Path| {
        look_at_window(&app, &memory.front, false, place_now(&app, Some(open), Some(open), false, None), photo_side(&app, Some(open), Some(open), false, None));
    };
    let q = Path::new("Q");
    library(&app, true);
    tick(&app, &mut view, Some(r()), false);
    app.set_roll_timeline(true);
    app.set_roll_timeline_level(3);
    tick(&app, &mut view, Some(r()), false);
    look(r());
    // `Q` opened while the Library stays shown.
    tick(&app, &mut view, Some(q), false);
    look(q);
    assert!(!app.get_roll_timeline(), "the roll on R ended: the window's choice is Folder");
    app.invoke_nav_back();
    assert_eq!(*opened.borrow(), vec![r().to_path_buf()], "Back opens R");
    tick(&app, &mut view, Some(r()), false);
    assert_eq!(view.folder().as_deref(), Some(r()), "a roll on R");
    assert!(app.get_roll_timeline() && app.get_roll_timeline_level() == 3, "Back brings R's Library back in Timeline, Years");
    assert!(view.session.as_ref().is_some_and(|s| s.requested == Cut::Timeline(TimelineLevel::Years)), "asked of its order worker");
    look(r());
    assert_eq!(memory.front.borrow().history.here(), Some(&Place::library(r(), true, 3)), "the chain keeps Timeline, Years");
    library(&app, false);
    view.frame(&app, None);
}

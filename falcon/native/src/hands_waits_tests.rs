//! THE READS A PERSON WAITS ON ARE NOT WORK AHEAD, WITH HANDS ON THE APP (`hands_clock.rs`, on by default since
//! 2 December 2026; the owner: "what the user is currently interacting always comes first"). For 0.7 s after a press,
//! wheel, key or drag, the Library's drive keeps the reads nothing on screen waits for to the moving width
//! (`read_scheduler.rs`, `next_read`). Two things a person waits for were read by such reads (Codex review 127); while
//! the person waits they are marked awaited (`ReadScheduler::await_where`) and start at full width.
//!
//! A child module of `roll_open_unshown_tests.rs` (its tree, rig and tick; the second row uses `roll_view_tests.rs`'s
//! readers, uploader and graphics device). The clock is injected (`hands_clock::injected`): the drive's admissions are
//! counted on a copy of its queue with the moving width already busy with work ahead
//! (`DriveScheduler::admitted_with_ahead_busy`), while the drive's one reader is held on a read so the others wait.
//! Each row names the edit that makes it fail; both were seen red in one run.
use super::*;
use crate::hands_clock::injected;

/// One read held until [`Held::release`] (the first one `hold` is asked about), so the drive's one reader is busy and
/// the other reads wait in its queue; and the drive the worker made.
struct Held {
    drive: Mutex<Option<DriveScheduler>>,
    first: AtomicBool,
    entered: AtomicBool,
    open: (Mutex<bool>, Condvar),
}
impl Held {
    fn new() -> Arc<Self> {
        Arc::new(Self { drive: Mutex::new(None), first: AtomicBool::new(true), entered: AtomicBool::new(false),
            open: (Mutex::new(false), Condvar::new()) })
    }
    /// The first call holds its read (twenty seconds at most); the others go on.
    fn hold(&self) {
        if !self.first.swap(false, Ordering::SeqCst) { return; }
        self.entered.store(true, Ordering::SeqCst);
        let end = Instant::now() + Duration::from_secs(20);
        let mut open = self.open.0.lock().unwrap();
        while !*open && Instant::now() < end {
            open = self.open.1.wait_timeout(open, Duration::from_millis(10)).unwrap().0;
        }
    }
    fn release(&self) {
        *self.open.0.lock().unwrap() = true;
        self.open.1.notify_all();
    }
}

/// The roll's picture with no tile drawn (the unshown Library's), on a drive that seeks (its queue goes folder by
/// folder: a read's place is its folder) with one reader; its first head read is held.
fn held_gear(held: &Arc<Held>) -> Gear {
    let h = held.clone();
    Gear {
        upload: Arc::new(Err), colour: Box::new(|| (Gamut::Srgb, 0)), wake: Arc::new(|| {}), stops: None,
        service: Arc::new(move |session, output, key| {
            let drive = session.scheduler_with(|| DriveScheduler::new(VolumeKind::SpinningDisk, 1, 1));
            *h.drive.lock().unwrap() = Some(drive.clone());
            let head = h.clone();
            ThumbService::with(drive, output, key, Arc::new(move |_, _| {
                head.hold();
                falcon_decode::head::HeadFacts { date: falcon_decode::head::DateState::KnownAbsent, ..Default::default() }
            }), Arc::new(|_| false), Arc::new(|_, _| Ok(())), Arc::new(|_| crate::review_peek::ReviewPeek::Absent))
        }),
    }
}

/// "SHOW ALL IN PHOTO VIEW" ON A FOLDER BY DATE TAKEN WITH ITS DATES NOT READ, HANDS ON THE APP: the photo view opens
/// once the first group's dates are read (`RollSnapshot::first_photo_decided`), and the Library stays unshown, so its
/// worker reads every date as `Rest`. While the person waits, the first group's (`a`'s) date reads start at full width
/// with hands on the app, and the other folders' (`b/x`, `b/y`) stay narrowed; with the rule off every read starts.
///
/// FALSIFIER (seen red): `roll_open.rs` `first_tick`: the picture told that no ask waits (`roll.await_first(false)`):
/// none of `a`'s reads starts with hands on.
#[test]
fn show_all_by_date_taken_reads_the_first_groups_dates_at_full_width_with_hands_on_the_app() {
    check_first_group(false);
}

/// Falsifier: admit unrelated folders beside the first group, or park the walk or dates it needs.
#[test]
fn parked_library_show_all_keeps_only_the_first_groups_unread_dates_wide() {
    check_first_group(true);
}

fn check_first_group(parked: bool) {
    let app = boot(1600.0, 900.0);
    app.set_roll_folder_sort_method(SortMethod::Taken.as_i32());
    let r = root();
    let tree = Deep::new(&r, 30, false);
    let held = Held::new();
    let (view, memory, _) = rig_geared(&app, &tree, Box::new(|_, _| Ok(true)), Some(held_gear(&held)));
    front_page(&app, &memory, &r);
    app.invoke_show_all_in_photo_view();
    let mut a = u64::MAX;
    let mut off = Vec::new();
    ticks_until(&app, &view, Some(&r), "every date read queued behind the held one", || {
        let Some(list) = latest(&view).filter(|l| l.progress == Progress::Finished && l.order.photos.len() == 90) else { return false };
        let Some(drive) = held.drive.lock().unwrap().clone() else { return false };
        a = u64::from(list.folders.values().find(|n| n.path.ends_with("a")).unwrap().ix);
        off = drive.admitted_with_ahead_busy(injected(false));
        held.entered.load(Ordering::SeqCst) && off.iter().filter(|(f, _)| *f != a).count() >= 60
    });
    let on = held.drive.lock().unwrap().clone().unwrap().admitted_with_ahead_busy(injected(true));
    let others = off.iter().filter(|(f, _)| *f != a).count();
    assert!(on.len() >= 29, "a's date reads start with hands on: {} of them", on.len());
    assert!(on.iter().all(|&(f, awaited)| f == a && awaited), "only a's reads start with hands on: {on:?}");
    assert!(off.len() >= on.len() + others, "with the rule off every queued read starts");
    assert!(latest(&view).unwrap().order.slices.iter().find(|s| s.ranks.contains(&0)).is_some_and(|s| !s.dates_settled),
        "the first photo still waits");
    if parked {
        let drive = held.drive.lock().unwrap().clone().unwrap();
        view.borrow().update_photo_waits(&app);
        let view = view.borrow();
        view.session.as_ref().unwrap().picture.as_ref().unwrap().test_facts(Default::default());
        let admitted = drive.admissions(injected(false), false);
        let slots = drive.listing_slots();
        for _ in 0..4 { assert!(slots.try_start(), "the walk feeding Show all keeps its four listing slots"); }
        for _ in 0..4 { slots.finish(); }
        held.release();
        assert_eq!(admitted, on, "only the first group may start with the Library parked");
    }
    held.release();
}

/// A drawn Library with unread heads from its last visible slice and the rest of the folder.
fn with_parked_dates(gpu: Gpu, check: impl FnOnce(&ui::MainWindow, &mut RollView, &DriveScheduler)) {
    let app = boot(1280.0, 800.0);
    let held = Held::new();
    let tree = Tree::new(vec!["a".into()], 400, None);
    let mut view = view_with(&app, &tree, Some(held_gear(&held)), CellSize::SMALL);
    library(&app, true);
    frames(&app, &mut view, &gpu, "unread dates queued for the last visible slice", || {
        held.drive.lock().unwrap().as_ref().is_some_and(|d| d.queued_classes().iter()
            .filter(|&&c| c == crate::read_scheduler::ReadClass::Date).count() >= 30)
    });
    library(&app, false);
    view.frame(&app, Some(Path::new("R")));
    let drive = held.drive.lock().unwrap().clone().unwrap();
    check(&app, &mut view, &drive);
    held.release();
}

/// Publish the real meter reading for a two-photo list with one neighbour.
fn set_photo_window(app: &ui::MainWindow, full: bool) {
    let fast = crate::fast::FastTier::new();
    let detail = crate::detail::DetailTier::new();
    if full {
        fast.cache.borrow_mut().insert(1, crate::tick::FastEntry {
            rendition: Default::default(),
            img: slint::Image::from_rgba8(slint::SharedPixelBuffer::new(1, 1)), w: 1, h: 1,
            blur: Arc::from([0; 4]), bw: 1, bh: 1, dim: 1, turns: 0,
        });
    }
    let target = Cell::new((1, 0));
    crate::browse_limits::step_cache_meter(app, 0, 2, None, &fast, &detail.cache,
        &target, &target, "", &Default::default(), &[], &Default::default(), 0, false, &crate::RotState::new(true));
    assert_eq!(app.get_cache_frac_after(), if full { 1.0 } else { 0.0 });
}

fn photo_admissions(app: &ui::MainWindow, view: &RollView, drive: &DriveScheduler, filling: bool) -> usize {
    set_photo_window(app, !filling);
    view.update_photo_waits(app);
    view.session.as_ref().unwrap().picture.as_ref().unwrap().test_facts(Default::default());
    drive.admissions(injected(false), false).len()
}

/// Falsifier: let a last-screen tile, a quiet listing or an unawaited date start while parked.
#[test]
fn parked_library_stops_its_reads_and_quiet_listings_but_finishes_a_listing_probe() {
    let Some(gpu) = require_gpu() else { return };
    with_parked_dates(gpu, |app, view, drive| {
        let slots = drive.listing_slots();
        // An already admitted listing must still be able to deliver its cache probe.
        assert!(slots.try_start());
        assert_eq!(photo_admissions(app, view, drive, true), 0);
        assert!(!slots.try_start());
        let (done, _rx) = std::sync::mpsc::channel();
        use crate::read_scheduler::{ReadClass, ReadScheduler};
        let mut cache = ReadScheduler::on(drive.clone(), |_: &u32| (), |_| false, done.clone());
        cache.walk_cache = true;
        cache.submit(0, ReadClass::Date, 42, 0, vec![]);
        assert_eq!(drive.admissions(injected(false), false), [(42, false)]);
        slots.finish();
        assert!(drive.admissions(injected(false), false).is_empty());
        let reads = ReadScheduler::on(drive.clone(), |_: &u32| (), |_| false, done);
        for (i, class) in [ReadClass::Clicked, ReadClass::Hover, ReadClass::PanelTile, ReadClass::Tile, ReadClass::Rest].into_iter().enumerate() {
            reads.submit(i as u32, class, i as u32, 0, vec![]);
        }
        reads.await_where(Some(Arc::new(|&i| i == 4)));
        assert_eq!(drive.admissions(injected(true), false), [(0, false), (1, false), (2, false), (4, true)]);
    });
}

/// Falsifier: resume on a full photo cache, or wait for worker feedback before admitting on return.
#[test]
fn parked_library_stays_paused_with_full_cache_and_resumes_on_remount() {
    let Some(gpu) = require_gpu() else { return };
    with_parked_dates(gpu, |app, view, drive| {
        let filling = photo_admissions(app, view, drive, true);
        let full = photo_admissions(app, view, drive, false);
        let quiet_listing = drive.listing_slots().try_start();
        if quiet_listing { drive.listing_slots().finish(); }
        // The next worker event must wait for this store. Remount must wake the
        // drive even while the picture worker cannot process its visibility event.
        let picture = view.session.as_mut().unwrap().picture.as_mut().unwrap();
        let store = picture.kept.clone();
        let _hold_worker = store.lock().unwrap();
        picture.set_budget(1);
        library(app, true);
        view.frame(app, Some(Path::new("R")));
        view.update_photo_waits(app);
        let mounted = drive.admissions(injected(false), false).len();
        assert_eq!((filling, full, quiet_listing), (0, 0, false));
        assert!(mounted >= 30, "mounted: {mounted} reads have their usual width");
        assert!(drive.listing_slots().try_start());
        drive.listing_slots().finish();
    });
}

/// Falsifier: keep the parked rating list's pending count scope behind its unread first tiles.
/// Hold the sole reader on a head. The last screen only asked for visible badges; the other
/// folders' first review pages must become runnable as soon as the photo list needs its stars.
#[test]
fn parked_library_rating_counts_start_before_its_last_screen_tiles_finish() {
    let Some(gpu) = require_gpu() else { return };
    let app = boot(1280.0, 800.0);
    let held = Held::new();
    let tree = Tree::new(["a", "b", "c"].map(String::from).to_vec(), 300, None);
    let mut view = view_with(&app, &tree, Some(held_gear(&held)), CellSize::SMALL);
    library(&app, true);
    until(&app, &mut view, 900, true);
    frames(&app, &mut view, &gpu, "a last-screen tile's head held", || held.entered.load(Ordering::SeqCst));
    // The rating order publishes before another draw. The engine opens that list while the
    // picture worker still has its previous screen's tile demand and pending count scope.
    app.set_roll_folder_sort_method(SortMethod::Rating.as_i32());
    let end = Instant::now() + Duration::from_secs(10);
    let snapshot = loop {
        view.frame(&app, Some(Path::new("R")));
        if let Some(list) = view.shown_snapshot().filter(|list| list.folder_sort.0 == SortMethod::Rating) { break list; }
        assert!(Instant::now() < end, "the rating order never published");
        std::thread::yield_now();
    };
    let engine = Rc::new(RefCell::new(OpenSession::for_counter_test()));
    crate::library_open::bind(&engine);
    assert!(engine.borrow_mut().open_at_rank(snapshot.clone(), 0).unwrap());
    library(&app, false);
    view.frame(&app, Some(Path::new("R")));
    view.update_photo_waits(&app);
    let picture = view.session.as_ref().unwrap().picture.as_ref().unwrap();
    for _ in 0..2 { picture.test_facts(Default::default()); }
    let drive = held.drive.lock().unwrap().clone().unwrap();
    let admitted = drive.admitted_with_ahead_busy(injected(true));
    let offscreen: Vec<_> = ["b", "c"].into_iter().map(|name| {
        let ix = snapshot.folders.values().find(|node| node.path.ends_with(name)).unwrap().ix;
        (u64::from(ix), true)
    }).collect();
    assert!(offscreen.iter().all(|count| admitted.contains(count)),
        "the offscreen folders' awaited rating counts did not start: {admitted:?}");
    // The photo list follows the parked Library, so its folder search goes on while the photo view shows (the owner,
    // 3 December 2026, message 794: "2 the other way"). FALSIFIER: `update_photo_waits` without `follows` in
    // `waits.walk` (the listing is refused).
    let slots = drive.listing_slots();
    assert!(slots.try_start(), "a following photo list keeps its folder search going");
    slots.finish();

    // The two consumers mark the same first review pages independently. End the list's
    // subscription while the panel still awaits them, then release the panel's mark.
    view.await_count(true);
    engine.borrow_mut().close();
    view.update_photo_waits(&app);
    picture.test_facts(Default::default());
    let quiet = drive.listing_slots().try_start();
    if quiet { drive.listing_slots().finish(); }
    assert!(!quiet, "with no photo list following it, the parked Library's folder search pauses");
    let panel = drive.admissions(injected(true), false);
    view.await_count(false);
    picture.test_facts(Default::default());
    assert!(offscreen.iter().all(|count| panel.contains(count)));
    assert!(drive.admissions(injected(false), false).is_empty());
    held.release();
}

struct ParkedNameList {
    app: ui::MainWindow,
    view: Rc<RefCell<RollView>>,
    real: Real,
    tree: Arc<Deep>,
    drive: DriveScheduler,
    starts: Arc<AtomicUsize>,
}
impl ParkedNameList {
    fn new(walking: bool) -> Self {
        let app = boot(1280.0, 800.0);
        app.set_roll_folder_sort_method(SortMethod::Name.as_i32());
        app.set_roll_folder_order_method(crate::roll_model::FolderOrderMethod::Name.as_i32());
        app.set_roll_merge_by_time(false);
        let root = PathBuf::from("R");
        let tree = Deep::with(&root, 1, &[("", false, &["a", "b", "hidden"], false),
            ("a", true, &[], false), ("b", true, &[], false), ("hidden", true, &[], false)], walking.then_some("a"));
        let (view, _, _) = rig_with(&app, &tree, Box::new(crate::library_open::open_at_rank));
        let opening = Rc::new(RefCell::new(OpenSession::for_counter_test()));
        crate::library_open::bind(&opening);
        crate::library_open::install_context(false, Default::default(), Default::default());
        let real = Real { opening, current: Cell::new(None), window: RefCell::default(),
            landings: Cell::new(0), paused: Cell::new(false) };
        library(&app, true);
        until(&app, &mut view.borrow_mut(), if walking { 2 } else { 3 }, !walking);
        let shown = view.borrow().shown_snapshot().unwrap();
        assert_eq!(shown.progress, if walking { Progress::Walking } else { Progress::Finished });
        let rank = shown.order.photos.iter().position(|&key| place(&shown, key).0 == "b").unwrap();
        let session_drive = crate::read_scheduler::SessionDrive::new(root);
        let drive = session_drive.scheduler_with(|| DriveScheduler::new(VolumeKind::SpinningDisk, 1, 1));
        let starts = Arc::new(AtomicUsize::new(0));
        let started = starts.clone();
        let gear = Gear {
            upload: Arc::new(Err), colour: Box::new(|| (Gamut::Srgb, 0)), wake: Arc::new(|| {}), stops: None,
            service: Arc::new(move |session, output, key| {
                let (head, tile, stars) = (started.clone(), started.clone(), started.clone());
                ThumbService::with(session.scheduler(), output, key, Arc::new(move |_, _| {
                    head.fetch_add(1, Ordering::SeqCst);
                    Default::default()
                }), Arc::new(|_| false), Arc::new(move |_, _| {
                    tile.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                }), Arc::new(move |_| {
                    stars.fetch_add(1, Ordering::SeqCst);
                    crate::review_peek::ReviewPeek::Absent
                }))
            }),
        };
        view.borrow_mut().session.as_mut().unwrap().picture = Some(Picture::unshown(session_drive, &gear).unwrap());
        assert!(real.opening.borrow_mut().open_at_rank(shown, rank).unwrap());
        library(&app, false);
        let fixture = Self { app, view, real, tree, drive, starts };
        fixture.until("the clicked photo lands", || fixture.real.current.get().is_some());
        fixture
    }

    fn tick(&self) {
        app_tick(&self.app, &self.view, &self.real, Some(&self.tree.root));
        let view = self.view.borrow();
        view.update_photo_waits(&self.app);
        view.picture().unwrap().test_facts(Default::default());
        no_library(&self.app, "while the clicked photo is open");
    }

    fn until(&self, what: &str, mut done: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            self.tick();
            if done() { return; }
            assert!(Instant::now() < end, "never: {what}");
            std::thread::yield_now();
        }
    }

    fn with_waiting_reads(&self, check: impl FnOnce()) {
        use crate::read_scheduler::{ReadClass, ReadScheduler};
        let (done, _rx) = std::sync::mpsc::channel();
        let count = self.starts.clone();
        let reads = ReadScheduler::on(self.drive.clone(), move |_: &u32| {
            count.fetch_add(1, Ordering::SeqCst);
        }, |_| false, done);
        for (id, class) in [ReadClass::Tile, ReadClass::Date, ReadClass::Rest].into_iter().enumerate() {
            reads.submit(id as u32, class, id as u32, 0, vec![]);
        }
        assert_eq!(self.drive.queued_classes().len(), 3);
        check();
        assert!(self.drive.admissions(injected(false), false).is_empty());
        assert_eq!(self.starts.load(Ordering::SeqCst), 0, "no Library thumbnail, date or star read starts");
    }
}

/// Falsifier: return from `follow_parked_order` for all entry-based sorts, or admit unrelated Library reads.
#[test]
fn parked_name_list_grows_around_the_clicked_photo() {
    let fixture = ParkedNameList::new(true);
    let current = fixture.real.current.get();
    assert_eq!(fixture.real.total(), 2);
    let slots = fixture.drive.listing_slots();
    assert!(slots.try_start(), "the parked Library can keep finding folders");
    slots.finish();
    fixture.with_waiting_reads(|| {
        fixture.tree.open();
        fixture.until("the open list grows to three photos", || fixture.real.total() == 3);
        assert_eq!(fixture.real.current.get(), current);
        let list = fixture.real.opening.borrow().held_list().unwrap();
        let places: Vec<_> = fixture.real.window.borrow().iter().map(|&key| place(&list, key).0).collect();
        assert_eq!(places, ["a", "b", "hidden"], "the new neighbour is in the arrow keys' window");
    });
}

/// Falsifier: keep following same-walk changes to an entry-based order after discovery has ended.
#[test]
fn parked_name_list_stops_following_when_the_search_ends() {
    for walking in [false, true] {
        let fixture = ParkedNameList::new(walking);
        fixture.with_waiting_reads(|| {
            fixture.tree.open();
            fixture.until("the photo view holds the finished list", || {
                fixture.real.opening.borrow().held_list().is_some_and(|list| list.progress == Progress::Finished)
            });
            assert_eq!(fixture.real.total(), 3);
            let held = fixture.real.opening.borrow().held_list().unwrap();
            // A later publication from this same walk really changes the order. It must stay in the Library.
            let reply = {
                let view = fixture.view.borrow();
                let model = &view.session.as_ref().unwrap().model;
                model.filter(true);
                model.share_order()
            };
            let later = reply.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(held.same_walk(&later));
            assert_eq!(later.order.photos.len(), 2);
            for _ in 0..4 { fixture.tick(); }
            assert!(fixture.view.borrow().session.as_ref().unwrap().model.current_snapshot().unwrap().revision < later.revision);
            assert!(Arc::ptr_eq(&held, &fixture.real.opening.borrow().held_list().unwrap()));
            assert_eq!(fixture.real.total(), 3);
        });
    }
}

/// THE REVIEW PANEL OPEN OVER A LIBRARY STILL COUNTING, HANDS ON THE APP: Apply rotations stays faded while the count is
/// `Counting` (`library_rotations::panel_wait`), and the count waits on each offscreen folder's first read of its
/// review data (`Rest`). Five folders of 300 photos in the Library's folder: `a` fills the screen (its read is the
/// visible badge's, already at full width); the Library's own folder and `b` to `e` are counted, one of those reads is
/// held, four wait. With the panel open those four start at full width with hands on the app; with it closed they
/// stay narrowed (the held read keeps the drive's one reader, so nothing has been read meanwhile); with the rule off
/// every queued read starts.
///
/// THE FOLDERS ARRIVE IN THEIR LISTED ORDER HERE. The walk lists sibling folders on a pool of threads
/// (`falcon_decode::walk`, `limits::POOL`, four at once) and hands each over as its listing ends, so `b` can arrive
/// before `a`. Then `b` fills the first screen, its badge read (the first read queued, not ending in `a`) is the one
/// held, the drive's one reader is kept by a read that is no count read, and no count read is ever queued (seen: 0
/// awaited, the screen's 63 tile reads waiting behind it). This row therefore lists one folder at a time
/// (`pool: 1`: the queue's order, `a` first), and waits for the state it then asserts: a count read held AND the
/// other four queued as awaited (the worker queues the five one after another while the reader already takes the
/// first).
///
/// FALSIFIER (seen red): `library_rotations.rs` `panel_wait`: the roll told that the panel waits on nothing
/// (`view.await_count(false)`): no count read starts with hands on.
#[test]
fn the_review_panel_open_over_a_library_still_counting_reads_the_count_at_full_width_with_hands_on_the_app() {
    let Some(gpu) = require_gpu() else { return };
    let app = boot(1280.0, 800.0);
    let up = uploader(&gpu.0);
    let readers = Readers::new(0);
    let held = Held::new();
    let h = held.clone();
    let peek = Arc::new(move |path: &Path| {
        if !path.ends_with("a") { h.hold(); }
        crate::review_peek::ReviewPeek::Absent
    });
    let tree = Tree::new(["a", "b", "c", "d", "e"].map(String::from).to_vec(), 300, None);
    let mut view = view_listing_in_order(&app, &tree, gear_with_peek(&readers, &up, peek));
    library(&app, true);
    app.set_sel_open(true);
    let admitted = |hands| readers.drive.lock().unwrap().as_ref().map(|d| d.admitted_with_ahead_busy(hands)).unwrap_or_default();
    let awaited = |hands| admitted(hands).iter().filter(|(_, awaited)| *awaited).count();
    frames(&app, &mut view, &gpu, "a count read held and the count's other four reads queued as awaited",
        || held.entered.load(Ordering::SeqCst) && awaited(injected(true)) == 4);
    assert_eq!(view.shown_snapshot().unwrap().review_counts.state, crate::roll_model::CountState::Counting);
    assert_eq!(awaited(injected(true)), 4, "the panel open: the count's four waiting reads start with hands on");
    app.set_sel_open(false);
    frames(&app, &mut view, &gpu, "the panel closed, said to the worker", || awaited(injected(true)) == 0);
    assert!(!held.first.load(Ordering::SeqCst) && !*held.open.0.lock().unwrap(), "the count read still held");
    let on = admitted(injected(true)).len();
    let queued = readers.drive.lock().unwrap().as_ref().unwrap().queued_classes().len();
    assert!(on + 4 <= queued, "the panel closed: the count's reads stay narrowed ({on} of {queued} start)");
    assert!(admitted(injected(false)).len() >= queued, "with the rule off every queued read starts");
    held.release();
}

/// The roll over `tree` with Small tiles, its walk listing ONE folder at a time, so the folders arrive in the order
/// their parent listed them (the app's walk lists four at once and takes them as they end).
fn view_listing_in_order(app: &ui::MainWindow, tree: &Arc<Tree>, gear: Gear) -> RollView {
    let t = tree.clone();
    app.set_roll_tile_w(CellSize::SMALL.width as f32);
    RollView::with(app, Box::new(move |root, width, size| {
        let mut config = app_walk_config();
        config.limits.pool = 1;
        RollModel::start(t.clone(), root, config, width, size)
    }), Some(gear))
}

/// Frames as the app runs them, each with the Review panel's step over the Library (`library_rotations::panel_wait`),
/// until `done` (sixty seconds at most).
fn frames(app: &ui::MainWindow, view: &mut RollView, gpu: &Gpu, what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        draw(app, view, gpu);
        crate::library_rotations::panel_wait(app, view);
        if done() { return; }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::yield_now();
    }
}

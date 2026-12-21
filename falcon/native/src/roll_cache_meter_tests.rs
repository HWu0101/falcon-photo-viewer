//! LIBCACHE (4 December 2026): IN THE LIBRARY, THE CACHE BAR COUNTS THE LIBRARY'S OWN THUMBNAILS. The owner, with a
//! picture of the bar's tooltip taken in the Library ("Cache: behind 47/47, ahead 67/95"): "the cache indicator should
//! always show the current cache - in photo view it is fine, but it currently still shows photo view cache in library,
//! which should be corrected to cache status of the library." Nothing fed the bar from the Library, so it kept the photo
//! view's counts. While the Library is shown, the bar now counts the pictures the Library keeps above the screen (left
//! half) and below it (right half), each ready when its picture at the size it asked for is in the graphics pages
//! (`Picture::cache_meter`), through the photo view's own publishing path (`browse_limits::publish_cache_meter`).
//!
//! Each row drives the real roll, picture worker, pages and window (this file's rig), and the bar's two feeds as the
//! tick runs them (`browse_limits::frame_cache_meter`): the Library's (`library_cache_meter`, false while the photo view
//! is shown) and otherwise the photo view's (`step_cache_meter`). The first two rows go through the tick's own choice
//! between them (`feed_cache_meter`); the last two call the two feeds in its order themselves, so that in the one red
//! run falsifier A (in that choice) leaves them to their own falsifiers.
//!
//! FALSIFIERS (applied together in one run, each row red for its own):
//! - A, `browse_limits::feed_cache_meter`: always run the photo view's feed (nothing feeds the bar from the Library, as
//!   before 4 December): the first row reads the photo view's "Cache: behind 3/3, ahead 3/3" in the Library.
//! - B, `Picture::cache_meter`: count a picture that has landed as ready whatever its state: the held tile's small first
//!   picture is counted.
//! - C, `browse_limits::publish_cache_meter`: leave the feed out of the dedup key: with readings of the same fills and
//!   split, back in the photo view the tooltip keeps the Library's words.
//! - D, `browse_limits::library_cache_meter`: publish a window with nothing above and nothing below instead of hiding:
//!   the bar shows over a list that fits on the screen.
//!
//! Codex review 151 added two (their red run apart, on 0373e000):
//! - E, `MeterWindow::of` and `Picture::cache_meter`: count every request of the window's pass, including one whose
//!   slot a later request took (`filled`): the first and third rows never fill ("39/40").
//! - F, `publish_cache_meter`: leave the Library's exact counts out of the dedup key: the tooltip row keeps 40/40.
use super::*;
use crate::roll_picture::LibraryMeter;
use std::cell::{Cell, RefCell};

type Last = crate::browse_limits::MeterLast;
fn fresh() -> Last {
    Last::default()
}

/// The photo view's feed as the tick gives it: the 501st of 1000 photos, with (prepared, available) browsing previews
/// behind it and ahead of it, the prepared ones nearest to it.
fn photo_view(app: &ui::MainWindow, last: &Last, behind: (usize, usize), ahead: (usize, usize)) {
    photo_view_with(app, last, behind, ahead, "");
}
/// [`photo_view`] with the Eco leaf's sentence `leaf`.
fn photo_view_with(app: &ui::MainWindow, last: &Last, behind: (usize, usize), ahead: (usize, usize), leaf: &str) {
    let img = slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1));
    let blur: Arc<[u8]> = Arc::from(vec![0u8; 4]);
    let fast = crate::FastTier::new();
    for i in 500 - behind.0..=500 + ahead.0 {
        fast.cache.borrow_mut().insert(i, crate::tick::FastEntry {
            rendition: Default::default(),
            img: img.clone(), w: 2, h: 1, blur: blur.clone(), bw: 1, bh: 1, dim: 2048, turns: 0,
        });
    }
    let detail: RefCell<crate::tick::DetailCache> = RefCell::new(Default::default());
    let win = Cell::new((ahead.1, behind.1));
    crate::browse_limits::step_cache_meter(app, 500, 1000, None, &fast, &detail, &win, &win, leaf, last, &[],
        &Default::default(), 0, false, &crate::RotState::new(true));
}
/// The photo view's tick over a list of `len` photos with no prefetch window (`support::meter_available`'s pause: the
/// first ticks of a list, before its first reading), with the Eco leaf's sentence `leaf`.
fn photo_view_no_window(app: &ui::MainWindow, last: &Last, len: usize, leaf: &str) {
    let (fast, detail) = (crate::FastTier::new(), RefCell::new(Default::default()));
    let win = Cell::new((0, 0));
    crate::browse_limits::step_cache_meter(app, 0, len, None, &fast, &detail, &win, &win, leaf, last, &[],
        &Default::default(), 0, false, &crate::RotState::new(true));
}
/// The photo view with three previews behind and three ahead, all prepared: "Cache: behind 3/3, ahead 3/3".
const PHOTO: LibraryMeter = LibraryMeter { above: (3, 3), below: (3, 3), drawn: (0, 0) };

/// One tick of the bar as the tick runs it (`frame_cache_meter` through `feed_cache_meter`); `photo` is the photo
/// view's reading (behind as `above`, ahead as `below`).
fn tick(app: &ui::MainWindow, view: &RollView, last: &Last, photo: LibraryMeter) {
    crate::browse_limits::feed_cache_meter(app, || view.cache_meter(), || photo_view(app, last, photo.above, photo.below), "", last);
}
/// The two feeds in `feed_cache_meter`'s order, called here (the last two rows: see the module's top).
fn feeds(app: &ui::MainWindow, view: &RollView, last: &Last, photo: LibraryMeter) {
    if !crate::browse_limits::library_cache_meter(app, || view.cache_meter(), "", last) {
        photo_view(app, last, photo.above, photo.below);
    }
}

/// The bar as the person sees it: whether it shows, and its tooltip.
fn bar(app: &ui::MainWindow) -> (bool, String) {
    (app.get_cache_meter_show(), app.get_cache_meter_tip().to_string())
}
/// Whether the title bar draws the Eco leaf (`CacheMeter::leafglyph`), once the window has run its handlers.
fn leaf_shown(app: &ui::MainWindow) -> bool {
    flush();
    E::find_by_element_id(app, "CacheMeter::leafglyph").count() == 1
}
/// The Library's tooltip for a count.
fn library_tip(m: LibraryMeter) -> String {
    format!("Cache: above {}/{}, below {}/{}", m.above.0, m.above.1, m.below.0, m.below.1)
}

/// A roll of `photos` photos at its middle, in a 1280 x 800 window, before any frame is drawn. `lanes`: the readers'
/// width (one reads one picture at a time; the window's 120 pictures take long that way on a busy machine).
fn library_at_middle(gpu: &Gpu, photos: usize, lanes: usize) -> (ui::MainWindow, RollView, ReaderOwner, Uploader) {
    let app = boot(1280., 800.);
    let tree = Tree::new(vec!["Event".into()], photos, None);
    let (readers, up) = (Readers::new(0), uploader(&gpu.0));
    readers.width.store(lanes, Ordering::Release);
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, photos, true);
    app.invoke_roll_seek(0.5);
    view.frame(&app, Some(Path::new("R")));
    flush();
    (app, view, readers, up)
}

/// The Library's window as the layout gives it: the tiles in the picture (the rows in view and those under the title
/// bar's band) and `SCREEN_COPIES` screens' worth of tiles centred on them. Returns the screen's ranks and how many of
/// the window's ranks lie above and below it.
fn expected_window(app: &ui::MainWindow, view: &mut RollView) -> (std::ops::Range<usize>, usize, usize) {
    let ranks = in_picture_now(app, view);
    let screen = ranks[0]..ranks[ranks.len() - 1] + 1;
    let total = view.snapshot().unwrap().item_count();
    let window = crate::roll_thumbs::window(total, &screen, screen.len() * falcon_gpu::roll_pages::SCREEN_COPIES as usize);
    let above = window.iter().filter(|&&r| r < screen.start).count();
    let below = window.iter().filter(|&&r| r >= screen.end).count();
    (screen, above, below)
}

/// Frames until the Library's count meets `done` (a minute at most, for a busy machine); a row that never gets there
/// says the last count.
fn wait_meter(app: &ui::MainWindow, view: &mut RollView, gpu: &Gpu, what: &str, mut done: impl FnMut(&RollView, LibraryMeter) -> bool) -> LibraryMeter {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        draw(app, view, gpu);
        let m = view.cache_meter();
        if let Some(m) = m.filter(|&m| done(view, m)) {
            return m;
        }
        assert!(Instant::now() < end, "never: {what} (the Library's count: {m:?})");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Frames until every picture the Library keeps above and below the screen is ready; returns its count, checked
/// against the window the layout gives (pictures on each side, none outside it).
///
/// FALSIFIER E (Codex review 151, finding 2), `MeterWindow::of` and `Picture::cache_meter`: count every request of the
/// window's pass, including one whose slot a later request of the same pass took: that picture never lands, and the
/// bar never fills ("39/40" above in the first and third rows).
fn filled(app: &ui::MainWindow, view: &mut RollView, gpu: &Gpu) -> LibraryMeter {
    let (screen, above, below) = expected_window(app, view);
    let m = wait_meter(app, view, gpu, "every picture the Library keeps is ready", |_, m| m.above.1 > 0 && m.below.1 > 0
        && m.above.0 == m.above.1 && m.below.0 == m.below.1);
    assert!((1..=above).contains(&m.above.1) && (1..=below).contains(&m.below.1),
        "the Library keeps pictures of its window on both sides of the screen {screen:?}: {m:?} of {above} above and {below} below");
    m
}

/// THE OWNER'S CASE: the photo view's previews all prepared, then the Library: the bar's halves and its tooltip count
/// the Library's thumbnails above and below the screen.
///
/// FALSIFIER A: nothing feeds the bar from the Library: the tooltip stays "Cache: behind 3/3, ahead 3/3".
#[test]
fn in_the_library_the_bar_counts_the_librarys_thumbnails_above_and_below_the_screen() {
    let Some(gpu) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let (app, mut view, _readers, _up) = library_at_middle(&gpu, 600, 4);
    let last = fresh();
    library(&app, false);
    tick(&app, &view, &last, PHOTO);
    assert_eq!(bar(&app), (true, "Cache: behind 3/3, ahead 3/3".to_owned()), "the photo view's reading first");
    library(&app, true);
    let m = filled(&app, &mut view, &gpu);
    tick(&app, &view, &last, PHOTO);
    assert_eq!(bar(&app), (true, library_tip(m)), "the Library's own thumbnails");
    let fill = |side: (usize, usize)| side.0 as f32 / side.1 as f32;
    assert_eq!((app.get_cache_frac_before(), app.get_cache_frac_after()), (fill(m.above), fill(m.below)), "each half's fill");
    let share = m.above.1 as f32 / (m.above.1 + m.below.1) as f32;
    assert!((app.get_cache_len_before() - share).abs() < 1e-6, "the left half's share is the count above's: {} against {share}",
        app.get_cache_len_before());
}

/// A tile showing only its small first picture is not ready; it is once its sharper picture is in the pages.
///
/// FALSIFIER B: a landed picture counts as ready whatever its state: the held tile counts while it is soft.
#[test]
fn a_tile_showing_its_small_first_picture_is_not_ready_until_its_sharp_one_lands() {
    let Some(gpu) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    // Four lanes: the rest are read while one read is held.
    let (app, mut view, readers, _up) = library_at_middle(&gpu, 600, 4);
    let (screen, _, _) = expected_window(&app, &mut view);
    // The first tile below the screen is held at its small first picture.
    let held = view.snapshot().unwrap().order.photos[screen.end];
    readers.soft_rows.lock().unwrap().insert(held.row as usize);
    let m = wait_meter(&app, &mut view, &gpu, "the held tile shows its soft picture and the rest below are ready", |v, m| {
        v.picture().and_then(|p| p.landed_state(held)) == Some(State::Soft) && m.below.1 > 0 && m.below.0 + 1 >= m.below.1
    });
    let b = m.below.1;
    assert_eq!(m.below, (b - 1, b), "the soft tile is not counted ready");
    let last = fresh();
    tick(&app, &view, &last, PHOTO);
    assert_eq!(bar(&app), (true, library_tip(m)));
    readers.soft_rows.lock().unwrap().clear();
    readers.gate.1.notify_all();
    let m = wait_meter(&app, &mut view, &gpu, "the held tile's sharp picture lands", |v, m| {
        v.picture().and_then(|p| p.landed_state(held)) == Some(State::Sharp) && m.below == (b, b)
    });
    tick(&app, &view, &last, PHOTO);
    assert_eq!(bar(&app), (true, library_tip(m)), "ready once its sharp picture is in the pages");
}

/// Back in the photo view the bar shows the photo view's counts on the first tick, and back in the Library the
/// Library's on the first tick, here with readings of the same fills and the same split.
///
/// FALSIFIER C: the dedup key leaves out which view fed the bar: the first tick back in the photo view keeps the
/// Library's words.
#[test]
fn switching_views_shows_the_shown_views_counts_on_the_first_tick() {
    let Some(gpu) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let (app, mut view, _readers, _up) = library_at_middle(&gpu, 600, 4);
    let m = filled(&app, &mut view, &gpu);
    // The photo view's previews: behind as the Library's above, ahead as its below, as many prepared. No frame is
    // drawn between the ticks, so the Library's count stands.
    let photo_tip = format!("Cache: behind {}/{}, ahead {}/{}", m.above.0, m.above.1, m.below.0, m.below.1);
    let last = fresh();
    feeds(&app, &view, &last, m);
    assert_eq!(bar(&app), (true, library_tip(m)), "the Library");
    for (on, tip, what) in [(false, &photo_tip, "back in the photo view"), (true, &library_tip(m), "back in the Library"),
        (false, &photo_tip, "the photo view again"), (true, &library_tip(m), "the Library again")] {
        library(&app, on);
        feeds(&app, &view, &last, m);
        assert_eq!(bar(&app), (true, tip.clone()), "{what}, at the first tick");
    }
}

/// THE TOOLTIP FOLLOWS THE COUNTS (Codex review 151, finding 1): a Library reading with the same fills and the same
/// split as the last one but other numbers (the window made shorter, its pictures all ready before and after) renews
/// the tooltip.
///
/// FALSIFIER F, `browse_limits::publish_cache_meter`: leave the Library's exact counts out of the dedup key: the
/// tooltip keeps "Cache: above 40/40, below 40/40".
#[test]
fn the_librarys_tooltip_follows_its_counts_when_the_fills_and_split_stay() {
    let app = boot(1280., 800.);
    library(&app, true);
    let last = fresh();
    for m in [LibraryMeter { above: (40, 40), below: (40, 40), drawn: (0, 0) }, LibraryMeter { above: (25, 25), below: (25, 25), drawn: (0, 0) }] {
        assert!(crate::browse_limits::library_cache_meter(&app, || Some(m), "", &last), "the Library feeds the bar");
        assert_eq!(bar(&app), (true, library_tip(m)));
    }
}

/// A list that fits on the screen has nothing above and nothing below: the bar hides in the Library.
///
/// FALSIFIER D: the empty window is published (0/0 both sides) and the bar shows.
#[test]
fn a_list_that_fits_on_the_screen_hides_the_bar() {
    let Some(gpu) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let app = boot(1280., 800.);
    let tree = Tree::new(vec!["Event".into()], 6, None);
    let (readers, up) = (Readers::new(0), uploader(&gpu.0));
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    let last = fresh();
    feeds(&app, &view, &last, PHOTO);
    assert!(bar(&app).0, "the photo view's bar shows first");
    library(&app, true);
    until(&app, &mut view, 6, true);
    draw_until(&app, &mut view, &gpu, "the six tiles show their pictures", |v| {
        let s = states(v);
        s.len() == 6 && s.iter().all(|&s| s == 2)
    });
    assert_eq!(view.cache_meter().map(|m| (m.above, m.below)), Some(((0, 0), (0, 0))), "nothing above, nothing below");
    feeds(&app, &view, &last, PHOTO);
    assert!(!bar(&app).0, "the bar hides over a list that fits on the screen");
}

/// 7B (the owner, message 830, 5 December 2026: the Eco leaf stays on its own when the cache bar hides): where the bar
/// hides over a photo list (a Library list that fits on the screen, one photo in the photo view) the leaf stays and its
/// tooltip is the leaf's sentence alone; a reading shows the bar with the sentence in front, as before. With no photo
/// open: `with_no_photo_open_the_eco_leaf_shows_with_its_sentence`.
///
/// FALSIFIER (run `libfix-red`, 5 December 2026, red): `hide_cache_meter` only hiding the bar (no leaf, no sentence): "a
/// Library list that fits: the bar hides, the leaf stays with its sentence".
#[test]
fn where_the_bar_hides_over_photos_the_eco_leaf_keeps_its_place_and_its_sentence() {
    let app = boot(1280., 800.);
    app.set_efficiency_leaf(true);
    let leaf = "Eco is on: browsing at 12 fps";
    let last = fresh();
    library(&app, true);
    let shown = LibraryMeter { above: (5, 5), below: (2, 5), drawn: (10, 40) };
    assert!(crate::browse_limits::library_cache_meter(&app, || Some(shown), leaf, &last));
    assert_eq!(bar(&app), (true, format!("{leaf} · {}", library_tip(shown))), "a reading: the bar, the sentence in front");
    assert!(crate::browse_limits::library_cache_meter(&app, || Some(LibraryMeter::default()), leaf, &last));
    assert_eq!((bar(&app), leaf_shown(&app)), ((false, leaf.to_owned()), true),
        "a Library list that fits: the bar hides, the leaf stays with its sentence");
    library(&app, false);
    app.set_cache_meter_tip(String::new().into());
    photo_view_no_window(&app, &last, 1, leaf);
    assert_eq!((bar(&app), leaf_shown(&app)), ((false, leaf.to_owned()), true),
        "one photo in the photo view: the bar hides, the leaf stays with its sentence");
}

/// The owner, message 852, 6 December 2026: "the leaf always shows when eco is on, regardless of photo open or not".
/// With Eco on and no photo open (nothing opened yet, the front page, an empty folder; an empty Library:
/// `an_empty_library_shows_the_eco_leaf`) the bar hides and the leaf shows where it stands over photos, its tooltip the
/// leaf's sentence alone.
///
/// FALSIFIER (run `ecoleaf-red` on 1f3a7b2f, red): the leaf with the bar alone over one or more photos: "nothing opened:
/// the leaf with its sentence" (left: ((false, ""), false)).
#[test]
fn with_no_photo_open_the_eco_leaf_shows_with_its_sentence() {
    let app = crate::test_rig::boot(1280., 800.);
    app.set_empty_state(true);
    app.set_efficiency_leaf(true);
    let leaf = "Eco is on: browsing at 12 fps";
    let last = fresh();
    photo_view_no_window(&app, &last, 0, leaf);
    assert_eq!((bar(&app), leaf_shown(&app)), ((false, leaf.to_owned()), true), "nothing opened: the leaf with its sentence");
    app.set_front_page_folder("Event".into());
    assert!(app.get_front_page_open(), "the front page shows");
    app.set_cache_meter_tip(String::new().into());
    photo_view_no_window(&app, &last, 0, leaf);
    assert_eq!((bar(&app), leaf_shown(&app)), ((false, leaf.to_owned()), true), "the front page: the leaf with its sentence");
    app.set_front_page_folder("".into());
    // A folder of photos with a reading, then an empty folder.
    crate::test_rig::folder(&app, 1000);
    photo_view_with(&app, &last, (3, 3), (3, 3), leaf);
    assert!(bar(&app).0 && leaf_shown(&app), "a folder of photos: the bar with the leaf");
    crate::test_rig::folder(&app, 0);
    photo_view_no_window(&app, &last, 0, leaf);
    assert_eq!((bar(&app), leaf_shown(&app)), ((false, leaf.to_owned()), true),
        "an empty folder: the bar hides, the leaf stays with its sentence");
}

/// Eco off: no view shows the leaf (no photo open, one photo, a list before its first reading, the bar's reading, an
/// empty Library, a Library list that fits on the screen).
#[test]
fn with_eco_off_no_view_shows_the_leaf() {
    let app = boot(1280., 800.);
    app.set_efficiency_leaf(false);
    let last = fresh();
    for (what, len) in [("no photo open", 0), ("one photo", 1), ("no reading yet", 1000)] {
        photo_view_no_window(&app, &last, len, "");
        assert!(!bar(&app).0 && !leaf_shown(&app), "{what}: no bar, no leaf");
    }
    photo_view(&app, &last, (3, 3), (3, 3));
    assert!(bar(&app).0 && !leaf_shown(&app), "the bar's reading: the bar without the leaf");
    library(&app, true);
    assert!(crate::browse_limits::library_cache_meter(&app, || None, "", &last));
    assert!(!bar(&app).0 && !leaf_shown(&app), "an empty Library: no bar, no leaf");
    assert!(crate::browse_limits::library_cache_meter(&app, || Some(LibraryMeter::default()), "", &last));
    assert!(!bar(&app).0 && !leaf_shown(&app), "a Library list that fits: no bar, no leaf");
}

/// The cache bar's diagnostic line (the owner, message 827): one line when the view or one of its four counts changes
/// (the view, where the reading was taken, the four counts), never per frame. Where: the Library's screen ranks, the
/// photo view's current slot (Codex review 169: not "drawn ranks", which it is not).
///
/// FALSIFIER (run `libfix-red`, 5 December 2026, red): no line at publication (250c6a9f: none at all): left `[]`.
#[test]
fn the_bar_says_one_diagnostic_line_when_its_numbers_change_never_per_frame() {
    let app = boot(1280., 800.);
    library(&app, true);
    let last = fresh();
    crate::browse_limits::METER_LINES.with(|l| l.borrow_mut().clear());
    let first = LibraryMeter { above: (40, 60), below: (90, 120), drawn: (120, 156) };
    for _ in 0..5 {
        crate::browse_limits::library_cache_meter(&app, || Some(first), "", &last);
    }
    let second = LibraryMeter { above: (60, 60), below: (90, 120), drawn: (120, 156) };
    crate::browse_limits::library_cache_meter(&app, || Some(second), "", &last);
    let lines = crate::browse_limits::METER_LINES.with(|l| l.borrow().clone());
    assert_eq!(lines, [
        "cache bar: Library, drawn ranks 120..156, above 40/60, below 90/120",
        "cache bar: Library, drawn ranks 120..156, above 60/60, below 90/120",
    ], "one line per change of the published numbers, none for the four ticks between");
    library(&app, false);
    crate::browse_limits::METER_LINES.with(|l| l.borrow_mut().clear());
    photo_view(&app, &last, (3, 3), (3, 3));
    photo_view(&app, &last, (3, 3), (3, 3));
    let lines = crate::browse_limits::METER_LINES.with(|l| l.borrow().clone());
    assert_eq!(lines, ["cache bar: photo view, current slot 500, behind 3/3, ahead 3/3"]);
}

/// Codex review 169: the first photo-view open of a list of photos, before its first reading (a pause: no window yet),
/// shows the Eco leaf alone with its sentence; and where the bar already hid over the photo view's own reading (a list
/// of one photo), the next list's first ticks give the leaf its new sentence.
///
/// FALSIFIER (run `libfix-bar-red` on b43ec2d6, red): `hold_cache_meter` hiding only when the last reading is the other
/// view's (a bar never published counts as the photo view's): "the first open, no reading yet: the leaf alone with its
/// sentence" (left: ((false, ""), false)).
#[test]
fn the_first_photo_view_open_shows_the_leaf_alone_before_its_first_reading() {
    let app = boot(1280., 800.);
    app.set_efficiency_leaf(true);
    let last = fresh();
    let leaf = "Eco is on: browsing at 12 fps";
    photo_view_no_window(&app, &last, 1000, leaf);
    assert_eq!((bar(&app), leaf_shown(&app)), ((false, leaf.to_owned()), true),
        "the first open, no reading yet: the leaf alone with its sentence");
    let later = "Eco is on: browsing at 8 fps";
    photo_view_with(&app, &last, (3, 3), (3, 3), leaf);
    assert!(bar(&app).0, "a reading: the bar shows");
    photo_view_no_window(&app, &last, 1, leaf);
    photo_view_no_window(&app, &last, 1000, later);
    assert_eq!((bar(&app), leaf_shown(&app)), ((false, later.to_owned()), true),
        "the bar hidden over the photo view's own reading: the next list's first ticks say the new sentence");
}

/// The owner, message 852, 6 December 2026 ("the leaf always shows when eco is on, regardless of photo open or not"):
/// an empty Library (a list of no photos, no reading) shows the Eco leaf with its sentence while Eco is on, whether the
/// bar was hidden or showed the photo view's reading before.
///
/// FALSIFIER (run `ecoleaf-red` on 1f3a7b2f, red): the leaf with the bar alone over one or more photos: "an empty
/// Library, no reading: the leaf with its sentence" (left: ((false, ""), false)).
#[test]
fn an_empty_library_shows_the_eco_leaf() {
    let app = boot(1280., 800.);
    app.set_efficiency_leaf(true);
    let leaf = "Eco is on: browsing at 12 fps";
    let mut view = view_over(&app, &Tree::new(vec!["Event".into()], 0, None));
    library(&app, true);
    until(&app, &mut view, 0, true);
    let last = fresh();
    // The two feeds in `feed_cache_meter`'s order, with the leaf's sentence.
    let feeds = || {
        if !crate::browse_limits::library_cache_meter(&app, || view.cache_meter(), leaf, &last) {
            photo_view_with(&app, &last, PHOTO.above, PHOTO.below, leaf);
        }
    };
    feeds();
    assert_eq!((bar(&app), leaf_shown(&app)), ((false, leaf.to_owned()), true), "an empty Library, no reading: the leaf with its sentence");
    library(&app, false);
    feeds();
    assert!(bar(&app).0, "the photo view's reading");
    library(&app, true);
    feeds();
    assert_eq!((bar(&app), leaf_shown(&app)), ((false, leaf.to_owned()), true),
        "an empty Library after the photo view's reading: the bar hides, the leaf stays with its sentence");
}

/// Codex review 169: the diagnostic line follows the four counts, not what the bar shows: all ready at 3 of 3 on each
/// side and then at 4 of 4 (the same fills and split) is a count change, and it says one line.
///
/// FALSIFIER (run `libfix-bar-red` on b43ec2d6, red): the line written at each publication, keyed on the bar's fills,
/// split and sentence: "the count change says its line" (left: 1).
#[test]
fn a_count_change_says_one_line_when_the_bar_looks_the_same() {
    let app = boot(1280., 800.);
    let last = fresh();
    let said = || crate::browse_limits::METER_LINES.with(|l| l.borrow().clone());
    crate::browse_limits::METER_LINES.with(|l| l.borrow_mut().clear());
    photo_view(&app, &last, (3, 3), (3, 3));
    photo_view(&app, &last, (4, 4), (4, 4));
    let lines = said();
    assert_eq!(lines.len(), 2, "the count change says its line: {lines:?}");
    assert!(lines[1].ends_with("behind 4/4, ahead 4/4"), "the new counts: {lines:?}");
}

/// Codex review 169: a new sentence of the Eco leaf with the same four counts renews the tooltip and says no line.
///
/// FALSIFIER (run `libfix-bar-red` on b43ec2d6, red): the line written at each publication, keyed on the bar's fills,
/// split and sentence: "a new sentence with the same counts says no line" (left: 2).
#[test]
fn a_new_leaf_sentence_with_the_same_counts_says_no_line() {
    let app = boot(1280., 800.);
    let last = fresh();
    crate::browse_limits::METER_LINES.with(|l| l.borrow_mut().clear());
    photo_view_with(&app, &last, (3, 3), (1, 3), "Eco is on: browsing at 12 fps");
    photo_view_with(&app, &last, (3, 3), (1, 3), "Eco is on: browsing at 8 fps");
    assert_eq!(bar(&app).1, "Eco is on: browsing at 8 fps · Cache: behind 3/3, ahead 1/3", "the tooltip says the new sentence");
    let lines = crate::browse_limits::METER_LINES.with(|l| l.borrow().clone());
    assert_eq!(lines.len(), 1, "a new sentence with the same counts says no line: {lines:?}");
}

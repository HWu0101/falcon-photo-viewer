//! Rig rows for the Library's roll in the window (PLAN-B3 section 6, step 6, the first part): the real `MainWindow`
//! under Slint's testing backend (no window; picture rows use a headless GPU), the real `RollModel` over generated trees.
//! Correctness rows use injected listers and name their falsifier; ignored measurement children use real SSD files.
use super::*;
use crate::{head_service::PhotoKey, library_record::DateSlot, ui};
use falcon_decode::{
    walk::{Lister, RootFacts},
    FolderScan, Shot, SrcKind, SubDir, WalkListing,
};
use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;
use std::{
    collections::{BTreeMap, HashSet},
    io,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Condvar, Mutex,
    },
    time::{Duration, Instant},
};

#[path = "roll_fresh_tests.rs"]
mod fresh;
// 17 November 2026: the Settings option that leaves helper folders and system files out (a child module here, on
// this file's window, tree and helpers).
#[path = "roll_view_filter_tests.rs"]
mod filter;
#[path = "roll_helper_notice_tests.rs"]
mod helper_notice_tests;
// 17 November 2026: the opening engine's events are taken every tick and a held write is said once (`roll_events.rs`), on this file's window and helpers.
#[path = "roll_events_tests.rs"]
mod events;
// 17 November 2026: one click on a tile opens that photo (`roll_open.rs`), on this file's window, tree and helpers.
#[path = "roll_open_tests.rs"]
mod open;
// 1 December 2026: "Show all in photo view" opens the whole list's first photo, on this file's window and tree.
#[path = "roll_open_first_tests.rs"]
mod open_first;
// 1 December 2026, after test build 23: "Show all in photo view" never shows the Library and opens at the list's real
// first photo as soon as it is decided, on this file's window and helpers.
#[path = "roll_open_unshown_tests.rs"]
mod open_unshown;
// 17 November 2026: the roll is kept while the photo view is shown (parked), on this file's window, tree and helpers.
#[path = "roll_park_tests.rs"]
mod park;
#[path = "roll_kept_dates_tests.rs"]
mod kept_dates;
#[path = "roll_kept_measurements.rs"]
mod measurements;
#[path = "roll_kept_latency.rs"]
mod latency;
#[path = "roll_photo_byte_tests.rs"]
mod photo_bytes;
#[path = "roll_kept_thumbnail_tests.rs"]
mod kept_thumbnails;
#[path = "roll_panel_tests.rs"]
mod review_pictures;
#[path = "roll_session_benchmark.rs"]
mod session_benchmark;
#[path = "roll_camera_benchmark.rs"]
mod camera_benchmark;
// 17 November 2026: where the roll stands and that it holds that place (`roll_stand.rs`), on this file's window, tree and helpers.
#[path = "roll_stand_tests.rs"]
mod stand;
// 18 November 2026: the Library's current photo and its keys (`roll_keys.rs`).
#[path = "counter_order_tests.rs"]
mod counter_rows;
#[path = "roll_keys_tests.rs"]
mod keys;
#[path = "roll_marks_tests.rs"]
mod marks_rows; // stage 5: marking in the roll
#[path = "roll_choice_tests.rs"]
mod choice_rows; // stage 5, the second job: choosing several tiles
// 19 November 2026: the bottom bar in the full view, and the floating heading there.
#[path = "roll_full_view_tests.rs"]
mod full_view;
#[path = "roll_date_progress_tests.rs"]
mod date_progress;
// IDLEDRAW (27 November 2026): a settled roll asks for no frame while Slint's clock runs.
#[path = "roll_idle_draw_tests.rs"]
mod idle_draw;
#[path = "roll_new_glow_tests.rs"]
mod new_glow; // the blue glow on new photos

// The test owns its window. Keeping it alive until thread-local teardown can hang Slint cleanup.
use crate::test_rig::{boot_photo as boot, flush_tree as flush};

fn rect(app: &ui::MainWindow, id: &str) -> Option<(f32, f32, f32, f32)> {
    E::find_by_element_id(app, id).next().map(|e| {
        let (p, s) = (e.absolute_position(), e.size());
        (p.x, p.y, s.width, s.height)
    })
}
fn mounted(app: &ui::MainWindow) -> usize {
    E::find_by_element_id(app, "MainWindow::rollstage").count()
}
fn wheel(app: &ui::MainWindow, dy: f32, phase: i_slint_core::input::TouchPhase) {
    use i_slint_core::{input::MouseEvent, lengths::LogicalPoint};
    let (w, h) = (app.window().size().to_logical(1.0).width, app.window().size().to_logical(1.0).height);
    i_slint_core::window::WindowInner::from_pub(app.window()).process_mouse_input(MouseEvent::Wheel {
        position: LogicalPoint::new(w / 2.0, h / 2.0),
        delta_x: 0.0,
        delta_y: dy,
        phase,
    });
    flush();
}

/// A generated tree: `R` with the named shoots, `per` photos each. One shoot can be held back until `open()`.
struct Tree {
    shoots: Vec<String>,
    per: usize,
    lists: AtomicUsize,
    held: Option<String>,
    gate: (Mutex<bool>, Condvar),
}
impl Tree {
    fn new(shoots: Vec<String>, per: usize, held: Option<&str>) -> Arc<Self> {
        Arc::new(Self { shoots, per, lists: AtomicUsize::new(0), held: held.map(str::to_owned), gate: (Mutex::new(false), Condvar::new()) })
    }
    fn open(&self) {
        *self.gate.0.lock().unwrap() = true;
        self.gate.1.notify_all();
    }
}
impl Lister for Tree {
    fn root(&self, _: &Path) -> RootFacts {
        RootFacts::default()
    }
    fn list(&self, path: &Path, _: &[&str], cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        self.lists.fetch_add(1, Ordering::SeqCst);
        let top = path.components().count() == 1;
        if !top && self.held.as_deref() == path.file_name().and_then(|n| n.to_str()) {
            let mut open = self.gate.0.lock().unwrap();
            while !*open {
                if cancelled() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                open = self.gate.1.wait_timeout(open, Duration::from_millis(5)).unwrap().0;
            }
        }
        let shots = if top { 0 } else { self.per };
        Ok(WalkListing {
            scan: FolderScan {
                shots: (0..shots)
                    .map(|i| Shot {
                        id: i,
                        name: format!("p{i:06}"),
                        has_raw: false,
                        has_jpg: true,
                        raw: None,
                        jpg: Some(path.join(format!("p{i:06}.jpg"))),
                        kind: SrcKind::Jpeg,
                        cloud_placeholder: false,
                        sniffed: None,
                    })
                    .collect(),
                appledouble: 0,
                metadata: BTreeMap::new(),
                enumerate_ms: 0,
                headers_ms: 0,
                finish_ms: 0,
                header_reads: 0,
                readers: 1,
                changed_sources: HashSet::new(),
            },
            subdirs: if top {
                self.shoots.iter().map(|n| SubDir { name: n.as_str().into(), link: false, attrs: 0, st_flags: 0, dev: None }).collect()
            } else {
                Vec::new()
            },
            markers: vec![false],
        })
    }
}
fn view_over(app: &ui::MainWindow, tree: &Arc<Tree>) -> RollView {
    let t = tree.clone();
    RollView::with(app, Box::new(move |root, width, size| RollModel::start(t.clone(), root, app_walk_config(), width, size)), None)
}
fn library(app: &ui::MainWindow, on: bool) {
    app.set_library_view(on);
    flush();
}
/// Frames until the roll holds `photos` photos (sixty seconds at most).
fn until(app: &ui::MainWindow, view: &mut RollView, photos: usize, finished: bool) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        view.frame(app, Some(Path::new("R")));
        if view.snapshot().is_some_and(|s| s.order.photos.len() == photos && (!finished || s.progress == Progress::Finished)) {
            view.frame(app, Some(Path::new("R")));
            flush();
            return;
        }
        assert!(Instant::now() < end, "the roll never reached {photos} photos");
        std::thread::yield_now();
    }
}
fn first_in_view(app: &ui::MainWindow, view: &mut RollView) -> (PhotoKey, f64) {
    let (pos, h) = (view.pos(app), f64::from(app.get_roll_view_h()));
    let a = anchor_at(&view.snapshot().unwrap().clone(), pos, h).expect("a tile in view");
    (a.photo, a.offset)
}

/// Where `photo`'s row stands from the view's top (a re-order or other columns may put another photo first in its row).
fn held_offset(app: &ui::MainWindow, view: &mut RollView, photo: PhotoKey) -> f64 {
    let pos = view.pos(app);
    let snap = view.snapshot().unwrap().clone();
    snap.layout.tile_rect(snap.order.ranks[&photo]).unwrap().y - (pos - TOP_PAD)
}

/// D1: the Library is mounted only while the view is Library, and while it is not mounted the roll's frame does no work
/// and starts no walk.
///
/// FALSIFIER: drop the `library-mounted` check at the top of `frame` (frames are counted and the lister is called in
/// the photo view).
#[test]
fn the_library_is_mounted_only_while_the_view_is_library() {
    let app = boot(1600.0, 1000.0);
    let tree = Tree::new(vec!["a".into()], 30, None);
    let mut view = view_over(&app, &tree);
    assert!(!app.get_library_view(), "Photo at the start");
    flush();
    assert_eq!(mounted(&app), 0, "nothing of the Library in the photo view");
    for _ in 0..100 {
        view.frame(&app, Some(Path::new("R")));
    }
    assert_eq!((FRAMES.with(Cell::get), tree.lists.load(Ordering::SeqCst)), (0, 0), "no work while it is not mounted");
    app.set_library_view(true);
    flush();
    assert_eq!(mounted(&app), 1);
    until(&app, &mut view, 30, true);
    assert!(FRAMES.with(Cell::get) > 0);
    app.set_library_view(false);
    flush();
    assert_eq!(mounted(&app), 0, "the photo view again: unmounted");
}

/// D6: the roll lies over the viewing row; its picture reaches under the title bar with the soft edge on and starts
/// under the bar's lower edge with legacy blur. (That it is drawn before the soft edge's band images is seen in the
/// offscreen frames; the rig has no drawing order.)
///
/// FALSIFIER: give `rollimage` `y: 0` (the soft-edge row reds: it starts at the bar's lower edge), or `reach-top:
/// root.content-top` unconditionally (the legacy row reds).
#[test]
fn the_rolls_picture_is_under_the_band_images_and_starts_under_the_bar_in_legacy_blur() {
    let app = boot(1600.0, 1000.0);
    library(&app, true);
    let bar = app.get_content_top();
    assert!(bar > 0.0);
    let stage = rect(&app, "MainWindow::rollstage").unwrap();
    let image = rect(&app, "RollStage::rollimage").unwrap();
    assert_eq!((stage.0, stage.1, stage.2), (0.0, bar, 1600.0), "the viewing row, the window's width");
    assert_eq!(image, stage, "legacy blur: the picture starts under the title bar's lower edge");
    app.set_stage_under_on(true);
    flush();
    let image = rect(&app, "RollStage::rollimage").unwrap();
    assert_eq!((image.1, image.3), (0.0, stage.3 + bar), "the soft edge: the picture reaches under the bar");
}

/// D1 and D2: switching to Library and back leaves the photo view as it was and keeps the roll (parked: its session
/// stays, its walk is not cancelled); the app having no folder open ends it and cancels the walk (a lister that
/// counts); another open folder replaces the session.
///
/// FALSIFIER: drop `s.model.cancel()` and the session's drop from `leave` (keep the session: the lister goes on
/// being called and the session remains); in `frame`, end the session whenever the Library is not mounted (the
/// roll is gone after the switch back).
#[test]
fn leaving_the_library_keeps_the_roll_and_the_photo_view_is_as_it_was_and_no_folder_cancels_the_walk() {
    let app = boot(1600.0, 1000.0);
    app.set_grid_cols(2);
    app.set_grid_dock_w(264.0);
    app.set_grid_open(true);
    flush();
    let photo_view = |app: &ui::MainWindow| {
        (rect(app, "MainWindow::stage"), app.get_grid_open(), app.get_grid_vp_y(), app.get_photo_ready(), app.get_img_x(), app.get_img_y(), app.get_img_w(), app.get_img_h())
    };
    let before = photo_view(&app);
    let names: Vec<String> = (0..400).map(|i| format!("s{i:04}")).collect();
    let tree = Tree::new(names, 10, Some("s0200"));
    let mut view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &mut view, 3990, false); // every shoot but the held one, whose listing still stands
    library(&app, false);
    view.frame(&app, Some(Path::new("R")));
    assert_eq!(photo_view(&app), before, "the photo view is as it was");
    assert!(view.session.is_some() && view.cancelled == 0, "leaving keeps the roll and its walk");
    view.frame(&app, None);
    assert_eq!(view.cancelled, 1);
    assert!(view.session.is_none(), "no folder open releases the cancelled walk and its session");
    std::thread::sleep(Duration::from_millis(60));
    let lists = tree.lists.load(Ordering::SeqCst);
    tree.open();
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(tree.lists.load(Ordering::SeqCst), lists, "a cancelled walk lists no more folders");
    // Another folder: the old session is ended and a new one started.
    library(&app, true);
    view.frame(&app, Some(Path::new("R")));
    view.frame(&app, Some(Path::new("Q")));
    assert_eq!(view.cancelled, 2);
}

/// D5: the position is an `f64` end to end. Past 17.8 million px a wheel step of 0.25 px moves the roll by 0.25 px,
/// and a re-base in the middle of a wheel animation keeps the motion.
///
/// FALSIFIER: make the band the whole roll (`BAND` = 1e9: at 17.8 million px the 0.25 px step is lost in single
/// precision); or let `rebase` move the base and return `None` (the position jumps by the base's move).
#[test]
fn a_quarter_pixel_wheel_step_moves_the_roll_past_seventeen_million_pixels() {
    use i_slint_core::input::TouchPhase;
    let app = boot(200.0, 800.0);
    app.set_roll_tile_w(CellSize::LARGE.width as f32); // one column, 300,000 rows
    let names: Vec<String> = (0..2000).map(|i| format!("s{i:04}")).collect();
    let tree = Tree::new(names, 150, None);
    let mut view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &mut view, 300_000, true);
    let (total, h) = (TOP_PAD + view.snapshot().unwrap().layout.height() + END_PAD, f64::from(app.get_roll_view_h()));
    assert!(total > 30_000_000.0);
    app.invoke_roll_seek((17_800_000.0 / (total - h)) as f32);
    view.frame(&app, Some(Path::new("R")));
    flush();
    let p0 = view.pos(&app);
    assert!((p0 - 17_800_000.0).abs() < 4.0, "{p0}");
    for step in 1..=8 {
        wheel(&app, -0.25, TouchPhase::Cancelled);
        view.frame(&app, Some(Path::new("R")));
        assert_eq!(view.pos(&app), p0 + 0.25 * f64::from(step), "a 0.25 px step, exact");
    }
    // To the band's far end, then an animated wheel step across the re-base line.
    let p1 = view.pos(&app);
    wheel(&app, -24_100.0, TouchPhase::Cancelled);
    let base = view.scroll.base;
    assert!((view.pos(&app) - (p1 + 24_100.0)).abs() < 1.0 / 128.0, "to the band's far end, within the band's single-precision step: {}", view.pos(&app) - p1);
    wheel(&app, -400.0, TouchPhase::Moved);
    let mut rebased = false;
    for _ in 0..60 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
        let before = view.pos(&app);
        view.frame(&app, Some(Path::new("R")));
        let after = view.pos(&app);
        assert!((after - before).abs() < 0.01, "a frame never moves the roll itself: {before} to {after}");
        rebased |= view.scroll.base != base;
    }
    assert!(rebased, "the step crossed the re-base line");
    assert!((view.pos(&app) - (p1 + 24_500.0)).abs() < 0.05, "the wheel's motion is kept: {}", view.pos(&app) - p1);
}

/// D5 and D2: a layout change keeps the first tile in view where it is: records arriving above the view, dates
/// arriving (a slice's one re-order), the window's width.
///
/// FALSIFIER: drop `pos = p` after `pos_for` in `frame` (the position is kept as pixels: the first tile in view is
/// another photo once the shoot above arrives).
#[test]
fn a_layout_change_keeps_the_first_tile_in_view_where_it_is() {
    let app = boot(1600.0, 1000.0);
    app.set_roll_folder_sort_method(crate::support::SortMethod::Taken.as_i32());
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 400, Some("a"));
    let mut view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &mut view, 800, false);
    app.invoke_roll_seek(0.7);
    view.frame(&app, Some(Path::new("R")));
    let (pos, held) = (view.pos(&app), first_in_view(&app, &mut view));
    let snap = view.snapshot().unwrap().clone();
    let c = snap.order.slices.iter().find(|s| s.name.as_ref() == "c").unwrap().clone();
    assert!(c.ranks.contains(&snap.order.ranks[&held.0]), "the view stands in the last shoot");
    // Records arriving above the view.
    tree.open();
    until(&app, &mut view, 1200, true);
    // The same photo at the same distance from the top, within the band's single-precision step (1/128 px): the
    // place in the band is another number once the shoot above has arrived.
    let now = first_in_view(&app, &mut view);
    assert!(now.0 == held.0 && (now.1 - held.1).abs() < 1.0 / 128.0, "the first tile in view was {held:?} and is {now:?}");
    assert!(view.pos(&app) > pos + 4000.0, "the shoot above pushed the roll down by its height");
    // Dates arriving: the shoot above is re-ordered once (its dates run backwards); the anchor's own shoot too.
    for slice in ["b", "c"] {
        let snap = view.snapshot().unwrap().clone();
        let s = snap.order.slices.iter().find(|s| s.name.as_ref() == slice).unwrap();
        let folder = s.folders[0];
        let builds = snap.order_builds;
        view.session.as_ref().unwrap().model.dates((0..400).map(|row| (PhotoKey { folder, row }, DateSlot::Known(1_700_000_000 - i64::from(row)), 128)).collect());
        let end = Instant::now() + Duration::from_secs(20);
        while view.snapshot().unwrap().order_builds == builds {
            view.frame(&app, Some(Path::new("R")));
            assert!(Instant::now() < end);
            std::thread::yield_now();
        }
        view.frame(&app, Some(Path::new("R")));
        let now = held_offset(&app, &mut view, held.0);
        assert!((now - held.1).abs() < 1.0 / 128.0, "after the dates of {slice}: {now}, was {}", held.1);
    }
    // The window's width: other columns, the same first photo at the same distance from the top.
    let held = first_in_view(&app, &mut view); // the first tile in view now (the re-order put another photo there)
    app.window().set_size(slint::LogicalSize::new(1100.0, 1000.0));
    flush();
    let revision = view.snapshot().unwrap().revision;
    let end = Instant::now() + Duration::from_secs(20);
    while view.snapshot().unwrap().revision == revision {
        view.frame(&app, Some(Path::new("R")));
        assert!(Instant::now() < end);
        std::thread::yield_now();
    }
    view.frame(&app, Some(Path::new("R")));
    // Within the band's single-precision step (1/128 px): the place in the band is another number at the new width.
    let now = held_offset(&app, &mut view, held.0);
    assert!((now - held.1).abs() < 1.0 / 64.0, "the same photo at the same distance from the view's top: {now} against {}", held.1);
}

/// The interface thread's work per frame does not grow with the roll's size: once a roll stands, a frame of
/// scrolling touches the same number of photos and slices at 1,000 photos and at 300,000.
///
/// With the picture on (a device at hand), the drawing callback's work is per tile IN THE PICTURE: each frame builds
/// exactly the instances of the rows the layout gives for the picture's range, at 1,000 photos and at 300,000.
///
/// FALSIFIER: scan and count all slice states on the interface in every frame instead of reading the worker's
/// summary: the larger roll's frames do more. For the picture: in
/// `Picture::draw`, build the instances from every photo of the order (`for rank in 0..snapshot.order.photos.len()`
/// in place of the rows' ranks): the larger roll's frames build 300,000.
#[test]
fn a_frames_work_does_not_grow_with_the_roll() {
    let gpu = device();
    let work = |shoots: usize, per: usize| {
        let app = boot(1600.0, 1000.0);
        let tree = Tree::new((0..shoots).map(|i| format!("s{i:04}")).collect(), per, None);
        let readers = Readers::new(0);
        let up = gpu.as_ref().map(|g| uploader(&g.0));
        let mut view = view_with(&app, &tree, up.as_ref().map(|u| gear(&readers, u)), CellSize::MEDIUM);
        library(&app, true);
        until(&app, &mut view, shoots * per, true);
        app.invoke_roll_seek(0.5);
        view.frame(&app, Some(Path::new("R")));
        let before = (FRAME_WORK.with(Cell::get), PICTURE_WORK.with(Cell::get));
        let mut in_picture = 0;
        for _ in 0..100 {
            wheel(&app, -30.0, i_slint_core::input::TouchPhase::Cancelled);
            view.frame(&app, Some(Path::new("R")));
            if let Some(g) = &gpu {
                view.render(&app, Some((&g.0, &g.1, &g.2)));
                in_picture += in_picture_now(&app, &mut view).len();
            }
        }
        library(&app, false);
        view.frame(&app, None);
        (FRAME_WORK.with(Cell::get) - before.0, PICTURE_WORK.with(Cell::get) - before.1, in_picture)
    };
    let (small, large) = (work(10, 100), work(2000, 150));
    assert_eq!(small.0, 100, "one anchor a frame");
    assert_eq!(large.0, small.0);
    if gpu.is_none() {
        eprintln!("skip (the picture's half): no GPU adapter");
        return;
    }
    assert!(small.2 > 5000 && large.2 > 5000, "the picture holds tiles in every frame: {small:?} {large:?}");
    assert_eq!((small.1, large.1), (small.2, large.2), "an instance per tile in the picture, at both sizes");
    assert!(large.1 < 2 * small.1, "bounded by the view, not by the roll: {small:?} {large:?}");
}

/// A walk that stops is carried, never lost or shown as empty: the window's state says what the walk came to.
///
/// FALSIFIER: map `Progress::Finished` to 0 in `walk_state` (the window never learns the walk ended).
#[test]
fn the_walks_end_reaches_the_window() {
    let app = boot(1600.0, 1000.0);
    let tree = Tree::new(vec!["a".into()], 12, None);
    let mut view = view_over(&app, &tree);
    library(&app, true);
    view.frame(&app, Some(Path::new("R")));
    assert_eq!(app.get_roll_walk_state(), 0);
    until(&app, &mut view, 12, true);
    assert_eq!((app.get_roll_walk_state(), app.get_roll_failed_folders()), (1, 0));
    assert_eq!((walk_state(Progress::StoppedNotAnswering), walk_state(Progress::Walking)), (2, 0));
}

/// The setting that once switched the Library on (Settings, DEVELOPER, "Library (in progress)", removed on
/// 29 November 2026): a settings file that still holds it loads, and a save does not write it again.
///
/// FALSIFIER: put `#[serde(deny_unknown_fields)]` on `Settings` (the old file no longer loads).
#[test]
fn an_old_settings_file_with_the_library_switch_loads_and_the_switch_is_not_saved() {
    use crate::support::Settings;
    let old: Settings = serde_json::from_str(r#"{"library_in_progress":true,"roll_bar_on_edge":true}"#).unwrap();
    assert!(old.roll_bar_on_edge, "the rest of the file is read");
    assert!(!serde_json::to_string(&old).unwrap().contains("library_in_progress"), "and the old key is not written");
}

// ───────────────────────── The picture's rows (step 6, first part continued) ─────────────────────────
// A real device (headless, the app's own limits), the real pass, pages and staging; readers that count, wait or
// panic in place of the disk; the rows' own upload thread with its own `Stager`. No window, no photo of anyone's.
use crate::{
    read_scheduler::DriveScheduler,
    roll_layout::CellSize,
    roll_picture::{Gear, UploadDoor, UploadWork, PICTURE_WORK},
    roll_thumbs::{State, ThumbService},
    support::volume::VolumeKind,
};
use falcon_color::Gamut;
use falcon_decode::roll_thumb::Frame;
use std::sync::atomic::{AtomicBool, AtomicU64};

#[path = "roll_badge_tests.rs"]
mod badges;
#[path = "roll_first_use_tests.rs"]
mod first_use;
#[path = "roll_card_picture_tests.rs"]
mod card_pictures;
// 23 November 2026: the old frost over the Library takes the roll's picture (`window_glass::fill_behind`,
// `RollView::frost_behind`), on this file's window, tree, GPU and readers.
#[path = "library_frost_tests.rs"]
mod library_frost;
// 2 December 2026: the tile diagnostic counts what the person sees, on this file's window, tree, GPU and readers.
#[path = "roll_tile_diagnostic_tests.rs"]
mod tile_diagnostic;
// 4 December 2026: in the Library the cache bar counts the Library's own thumbnails, on this file's window, tree, GPU and
// readers.
#[path = "roll_cache_meter_tests.rs"]
mod cache_meter;
#[path = "roll_return_tests.rs"]
mod roll_return;

struct Gpu(wgpu::Device, wgpu::Queue, wgpu::Instance);

fn device() -> Option<Gpu> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: falcon_gpu::app_device_limits(&adapter.limits()), ..Default::default() })).ok().map(|(d,q)| Gpu(d,q,instance))
}

#[track_caller]
fn require_gpu() -> Option<Gpu> {
    use std::io::Write;
    let gpu = device();
    if gpu.is_none() {
        assert!(std::env::var_os("CI").is_some(), "no offscreen GPU adapter on this machine");
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("offscreen GPU test");
        // Write directly so a successful skip is visible under the normal test runner.
        let _ = writeln!(std::io::stderr(), "{name}: skip: no GPU adapter (CI)");
    }
    gpu
}

/// The pixel at (`x`, `y`) of `tex`.
fn pixel(gpu: &Gpu, tex: &wgpu::Texture, x: u32, y: u32) -> [u8; 4] {
    pixels(gpu, tex, x, y, 1, 1)[0]
}

/// Read a rectangular patch of the imported picture in one transfer.
fn pixels(gpu: &Gpu, tex: &wgpu::Texture, x: u32, y: u32, width: u32, height: u32) -> Vec<[u8; 4]> {
    let pitch = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buf = gpu.0.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(pitch) * u64::from(height), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let mut enc = gpu.0.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d { x, y, z: 0 }, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pitch), rows_per_image: None } },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
    gpu.1.submit([enc.finish()]);
    let (tx,rx)=std::sync::mpsc::channel();
    buf.slice(..).map_async(wgpu::MapMode::Read, move |r| { let _=tx.send(r); });
    let until=Instant::now()+Duration::from_secs(10);
    loop {
        gpu.0.poll(wgpu::PollType::Poll).expect("poll");
        if let Ok(result)=rx.try_recv() {result.expect("map");break;}
        assert!(Instant::now()<until,"bounded pixel readback");
        std::thread::sleep(Duration::from_millis(1));
    }
    let m = buf.slice(..).get_mapped_range();
    m.chunks_exact(pitch as usize)
        .flat_map(|row| row[..width as usize * 4].chunks_exact(4).map(|rgba| rgba.try_into().unwrap()))
        .collect()
}

/// Owned test uploader. A panic releases its hold and joins it within a deadline.
struct Uploader {
    door: UploadDoor,
    hold: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    done: std::sync::mpsc::Receiver<()>,
    thread: Option<std::thread::JoinHandle<()>>,
    stops: Arc<Mutex<Vec<crate::roll_picture::Stop>>>,
}
impl Drop for Uploader {
    fn drop(&mut self) {
        let stops=self.stops.lock().unwrap().clone();for stop in &stops {stop.stop();}
        self.stop.store(true,Ordering::Release);self.hold.store(false,Ordering::Release);
        if self.done.recv_timeout(Duration::from_secs(3)).is_ok() {
            if let Some(thread)=self.thread.take(){let _=thread.join();}
        } else { eprintln!("test uploader did not stop within its deadline"); }
        let end=Instant::now()+Duration::from_secs(3);
        while stops.iter().any(|s|!s.ended()) && Instant::now()<end {std::thread::sleep(Duration::from_millis(1));}
        if stops.iter().any(|s|!s.ended()) {eprintln!("test real-service worker did not stop within its deadline");}
    }
}
fn uploader(device: &wgpu::Device) -> Uploader {
    let (tx,rx)=std::sync::mpsc::channel::<UploadWork>();let (finished,done)=std::sync::mpsc::channel();
    let hold=Arc::new(AtomicBool::new(false));let stop=Arc::new(AtomicBool::new(false));
    let (d,h,ended)=(device.clone(),hold.clone(),stop.clone());
    let thread=std::thread::spawn(move || {
        let mut stager=falcon_gpu::stage::Stager::new(false,8<<30,Arc::new(AtomicBool::new(false)));
        while !ended.load(Ordering::Acquire) {
            match rx.recv_timeout(Duration::from_millis(5)) {
                Ok(work)=>{
                    while h.load(Ordering::Acquire) && !ended.load(Ordering::Acquire) {std::thread::sleep(Duration::from_millis(1));}
                    if ended.load(Ordering::Acquire) {break;}
                    work(&d,&mut stager);
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)=>{},
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected)=>break,
            }
            let _=d.poll(wgpu::PollType::Poll);
        }
        let _=finished.send(());
    });
    Uploader {door:Arc::new(move |w|tx.send(w).map_err(|e|e.0)),hold,stop,done,thread:Some(thread),stops:Arc::new(Mutex::new(Vec::new()))}
}

const SOFT: [u8; 4] = [200, 40, 40, 255];
const SHARP: [u8; 4] = [40, 60, 200, 255];
fn flat(colour: [u8; 4], w: u32, h: u32) -> Frame {
    Frame { rgba: colour.repeat((w * h) as usize), w, h, gamut: Gamut::Srgb }
}
/// Real service fixtures: injected file reads and decode frames, never a substitute allocator/service.
struct Readers {
    cloud: usize,
    cloud_attempts: AtomicUsize,
    read: Mutex<Vec<usize>>,
    sizes: Mutex<Vec<[u32; 2]>>,
    head_hold: (Mutex<Option<usize>>, Condvar),
    folders: Mutex<Vec<String>>,
    slow_ms: AtomicU64,
    softs: AtomicUsize,
    sharp: AtomicBool,
    /// Photos (by row) held at their soft first picture while `sharp` is on for the rest.
    soft_rows: Mutex<HashSet<usize>>,
    dropped: AtomicUsize,
    made: AtomicUsize,
    stop: AtomicBool,
    gate: (Mutex<()>,Condvar),
    gate_blocks: AtomicUsize,
    gate_active: AtomicBool,
    width: AtomicUsize,
    drive: Mutex<Option<DriveScheduler>>,
    stops: Arc<Mutex<Vec<crate::roll_picture::Stop>>>,
}
struct ReaderOwner(Arc<Readers>);
impl std::ops::Deref for ReaderOwner {type Target=Arc<Readers>;fn deref(&self)->&Self::Target{&self.0}}
impl Drop for ReaderOwner {
    fn drop(&mut self) {
        let stops=self.stops.lock().unwrap().clone();for stop in &stops {stop.stop();}
        self.stop.store(true,Ordering::Release);self.gate.1.notify_all();self.drive.lock().unwrap().take();
        *self.head_hold.0.lock().unwrap()=None;self.head_hold.1.notify_all();
        let end=Instant::now()+Duration::from_secs(3);
        while Instant::now()<end && (stops.iter().any(|s|!s.ended()) || self.dropped.load(Ordering::Acquire)<self.made.load(Ordering::Acquire)) {
            std::thread::sleep(Duration::from_millis(1));
        }
        if stops.iter().any(|s|!s.ended()) {eprintln!("test picture worker did not stop within its deadline");}
    }
}
struct ReaderLife(Arc<Readers>);
impl Drop for ReaderLife {fn drop(&mut self){self.0.dropped.fetch_add(1,Ordering::Release);self.0.gate.1.notify_all();}}
impl Readers {
    #[expect(clippy::new_ret_no_self, reason = "a test fixture whose new returns the window it builds")]
    fn new(cloud: usize) -> ReaderOwner {
        ReaderOwner(Arc::new(Self {cloud,cloud_attempts:AtomicUsize::new(0),read:Mutex::new(Vec::new()),sizes:Mutex::new(Vec::new()),head_hold:(Mutex::new(None),Condvar::new()),folders:Mutex::new(Vec::new()),slow_ms:AtomicU64::new(0),
            softs:AtomicUsize::new(0),sharp:AtomicBool::new(true),soft_rows:Mutex::new(HashSet::new()),dropped:AtomicUsize::new(0),made:AtomicUsize::new(0),
            stop:AtomicBool::new(false),gate:(Mutex::new(()),Condvar::new()),gate_blocks:AtomicUsize::new(0),gate_active:AtomicBool::new(false),
            width:AtomicUsize::new(1),drive:Mutex::new(None),stops:Arc::new(Mutex::new(Vec::new()))}))
    }
    fn read(&self)->Vec<usize>{self.read.lock().unwrap().clone()}
    fn pause(&self, duration:Duration) {
        let _=self.gate.1.wait_timeout_while(self.gate.0.lock().unwrap(),duration,|_|!self.stop.load(Ordering::Acquire)).unwrap();
    }
}
fn row_of(path:&Path)->usize {path.file_stem().unwrap().to_str().unwrap().trim_start_matches('p').parse().unwrap()}
fn gear(readers: &Arc<Readers>, up: &Uploader) -> Gear {
    gear_with_peek(readers, up, Arc::new(|_| crate::review_peek::ReviewPeek::Absent))
}
fn gear_with_peek(readers: &Arc<Readers>, up: &Uploader, peek: Arc<dyn Fn(&Path) -> crate::review_peek::ReviewPeek + Send + Sync>) -> Gear {
    let r=readers.clone();
    Gear {upload:up.door.clone(),colour:Box::new(||(Gamut::Srgb,0)),wake:Arc::new(||{}),stops:Some(readers.stops.clone()),
        service:Arc::new(move |_,output,key| {
            let width=r.width.load(Ordering::Acquire).max(1);
            let drive=DriveScheduler::new(VolumeKind::InternalSsd,width,width);
            *r.drive.lock().unwrap()=Some(drive.clone());r.made.fetch_add(1,Ordering::Release);
            let life=Arc::new(ReaderLife(r.clone()));
            let (head,decode,gate)=(life.clone(),life.clone(),r.clone());
            ThumbService::with(drive,output,key,Arc::new(move |path,_|{
                let r=&head.0;let row=row_of(path);
                if r.cloud!=0 && row.is_multiple_of(r.cloud) {r.cloud_attempts.fetch_add(1,Ordering::SeqCst);}
                assert!(r.cloud==0 || !row.is_multiple_of(r.cloud),"cloud-only head was opened");
                let count={let mut read=r.read.lock().unwrap();read.push(row);read.len()};
                r.folders.lock().unwrap().push(path.parent().unwrap().file_name().unwrap().to_string_lossy().into_owned());
                let (hold,timeout)=r.head_hold.1.wait_timeout_while(r.head_hold.0.lock().unwrap(),Duration::from_secs(10),|after|after.is_some_and(|n|count>=n)).unwrap();
                let released=hold.is_none();drop(hold);
                assert!(!timeout.timed_out() || released,"test head hold was not released within its deadline");
                falcon_decode::head::HeadFacts {date:falcon_decode::head::DateState::KnownAbsent,orientation:Some(1),stored_dims:Some((6000,4000)),..Default::default()}
            }),Arc::new(move |path|{
                let cloud=path.extension().is_some() && gate.cloud!=0 && row_of(path).is_multiple_of(gate.cloud);
                if cloud && std::thread::current().name()==Some("falcon-roll-thumbs") && gate.slow_ms.load(Ordering::Acquire)>0 {
                    gate.gate_blocks.fetch_add(1,Ordering::Release);gate.gate_active.store(true,Ordering::Release);
                    gate.pause(Duration::from_millis(gate.slow_ms.load(Ordering::Acquire)));
                    gate.gate_active.store(false,Ordering::Release);
                }
                cloud
            }),Arc::new(move |job,emit|{
                let r=&decode.0;
                r.sizes.lock().unwrap().push(job.class_size());
                if r.cloud!=0 && (job.key.row as usize).is_multiple_of(r.cloud) {r.cloud_attempts.fetch_add(1,Ordering::SeqCst);}
                assert!(r.cloud==0 || !(job.key.row as usize).is_multiple_of(r.cloud),"cloud-only picture was opened");
                if !emit(State::Soft,flat(SOFT,30,20)){return Ok(());}
                r.softs.fetch_add(1,Ordering::Release);
                while (!r.sharp.load(Ordering::Acquire) || r.soft_rows.lock().unwrap().contains(&(job.key.row as usize))) && !r.stop.load(Ordering::Acquire) {
                    let _=r.gate.1.wait_timeout(r.gate.0.lock().unwrap(),Duration::from_millis(2)).unwrap();
                }
                if !r.stop.load(Ordering::Acquire){
                    let side = job.class_size()[0];
                    emit(State::Sharp,flat(SHARP,side,(f64::from(side)*2.0/3.0).round() as u32));
                }
                Ok(())
            }),peek.clone())
        })}
}
/// The engine's own service with the real readers, on one scheduler (the rows' trees are not on any disk).
fn real_gear(up: &Uploader) -> Gear {
    Gear {
        stops: Some(up.stops.clone()),
        upload: up.door.clone(),
        service: Arc::new(|_, output, colour_key| ThumbService::new(DriveScheduler::new(VolumeKind::InternalSsd, 2, 2), output, colour_key)),
        colour: Box::new(|| (Gamut::Srgb, 0)),
        wake: Arc::new(|| {}),
    }
}
fn view_with(app: &ui::MainWindow, tree: &Arc<Tree>, gear: Option<Gear>, size: CellSize) -> RollView {
    let t = tree.clone();
    app.set_roll_tile_w(size.width as f32);
    RollView::with(app, Box::new(move |root, width, size| RollModel::start(t.clone(), root, app_walk_config(), width, size)), gear)
}
/// One tick and one frame of the window, as the app runs them.
fn draw(app: &ui::MainWindow, view: &mut RollView, gpu: &Gpu) {
    view.frame(app, Some(Path::new("R")));
    view.render(app, Some((&gpu.0, &gpu.1, &gpu.2)));
}
fn draw_until(app: &ui::MainWindow, view: &mut RollView, gpu: &Gpu, what: &str, mut done: impl FnMut(&mut RollView) -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        draw(app, view, gpu);
        if done(view) {
            return;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}
/// The ranks of the tiles in the picture now, by the layout: the rows in view and the rows the picture reaches over
/// above the viewing row (under the title bar's band).
fn in_picture_now(app: &ui::MainWindow, view: &mut RollView) -> Vec<usize> {
    let (pos, h, reach) = (view.pos(app), f64::from(app.get_roll_view_h()), f64::from(app.get_under_top()));
    let snap = view.snapshot().unwrap().clone();
    snap.layout.rows_in(pos - TOP_PAD - reach..pos - TOP_PAD + h).into_iter().flat_map(|r| r.ranks).collect()
}
fn states(view: &RollView) -> Vec<u32> {
    view.picture().map(|p| p.states().1).unwrap_or_default()
}

/// D6 and D12: the tiles asked for are the tiles in the picture: the rows in view and, with the soft edge on, the rows
/// under the title bar's band, as ONE range of ranks; and the roll's end (here: no folder open) drops the service, which cancels what
/// is still asked (the eighth read is held until the picture worker has ended).
///
/// FALSIFIER: in `Picture::draw`, start the rows' range at the viewing row (`rows_in(top + v.reach..`): the range
/// asked lacks the rows under the band. Alternatively omit Stop in Picture::drop: the service survives the roll's end
/// until the fixture's independent cleanup handle ends it.
#[test]
fn the_tiles_asked_are_the_tiles_in_the_picture_and_leaving_cancels_them() {
    let Some(gpu) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let app = boot(1600.0, 1000.0);
    app.set_stage_under_on(true);
    let tree = Tree::new(vec!["a".into()], 3000, None);
    let (readers, up) = (Readers::new(0), uploader(&gpu.0));
    *readers.head_hold.0.lock().unwrap()=Some(8);

    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, 3000, true);
    app.invoke_roll_seek(0.5);
    view.frame(&app, Some(Path::new("R")));
    flush();
    // A place where a row lies under the band and not in the viewing row.
    let (bar, h) = (f64::from(app.get_under_top()), f64::from(app.get_roll_view_h()));
    assert!(bar > 0.0, "the soft edge is on: the picture reaches under the bar");
    let in_view = |app: &ui::MainWindow, view: &mut RollView| {
        let pos = view.pos(app);
        let snap = view.snapshot().unwrap().clone();
        snap.layout.rows_in(pos - TOP_PAD..pos - TOP_PAD + h).into_iter().flat_map(|r| r.ranks).collect::<Vec<_>>()
    };
    for _ in 0..12 {
        if in_picture_now(&app, &mut view).len() > in_view(&app, &mut view).len() {
            break;
        }
        wheel(&app, -20.0, i_slint_core::input::TouchPhase::Cancelled);
        view.frame(&app, Some(Path::new("R")));
    }
    let (picture, viewing) = (in_picture_now(&app, &mut view), in_view(&app, &mut view));
    assert!(picture.len() > viewing.len(), "a row under the band: {} against {}", picture.len(), viewing.len());
    assert!(readers.read().is_empty(), "nothing is read before a frame is drawn");
    draw_until(&app, &mut view, &gpu, "visible heads start in order", |_| readers.read().len() >= 8);
    let asked = view.picture().unwrap().states().0;
    let centre=asked.start+(asked.len()-1)/2;
    let mut ordered:Vec<_>=asked.clone().collect();ordered.sort_by_key(|rank|(rank.abs_diff(centre),*rank));
    let snap=view.snapshot().unwrap().clone();
    assert_eq!(&readers.read()[..8],&ordered[..8].iter().map(|r|snap.order.photos[*r].row as usize).collect::<Vec<_>>(),"real head requests are visible-first and centre-out");
    assert_eq!(asked, picture[0]..picture[picture.len() - 1] + 1, "the ranks asked are the picture's: the rows under the band and the rows in view");
    assert_eq!(states(&view).len(), picture.len(), "and those are the tiles drawn");
    // Keep the single drive reader on its eighth head: work is pending even if drawing is slow.
    // The roll's end only signals Stop. Wait for the worker's completion, not an assumed cleanup delay,
    // before releasing the in-flight read; cancellation must already have removed queued work.
    assert_eq!(readers.read().len(),8,"the held read keeps the remaining requests pending");
    let stop=readers.stops.lock().unwrap()[0].clone();
    library(&app, false);
    view.frame(&app, None);
    let end=Instant::now()+Duration::from_secs(3);
    while !stop.ended() && Instant::now()<end {std::thread::sleep(Duration::from_millis(1));}
    assert!(stop.ended(),"the roll's end ends the picture worker while its read is still held");
    *readers.head_hold.0.lock().unwrap()=None;readers.head_hold.1.notify_all();
    let end=Instant::now()+Duration::from_secs(3);
    while readers.dropped.load(Ordering::Acquire)==0 && Instant::now()<end {std::thread::sleep(Duration::from_millis(1));}
    assert_eq!(readers.dropped.load(Ordering::Acquire),1,"the cancelled service releases every reader");
    assert_eq!(readers.read().len(),8,"no queued request starts after the held read finishes");
    assert_eq!(app.get_roll_picture().size().width, 0, "the window holds no picture of a roll that is not shown");
}

/// The cloud rule, this module's side: a photo the service answers as online-only (an answer with no frame: nothing
/// was opened) stays an empty tile while the others fill.
///
/// FALSIFIER: initialize an empty tile's Instance with state 2: online-only tiles are drawn sharp.
/// The real service's gate is exercised here too: both injected readers count cloud attempts BEFORE panicking.
/// Additional falsifier: return false from the injected cloud gate. Failed cloud tiles remain empty, but the
/// attempt assertion fails; a caught reader panic cannot stand in for proving that the reader was never entered.
#[test]
fn an_online_only_photo_stays_an_empty_tile() {
    let Some(gpu) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let app = boot(1600.0, 1000.0);
    let tree = Tree::new(vec!["a".into()], 30, None);
    let (readers, up) = (Readers::new(3), uploader(&gpu.0));
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, 30, true);
    let filled = |s: &[u32]| s.len() == 30 && s.iter().enumerate().all(|(i, &state)| state == if i % 3 == 0 { 0 } else { 2 });
    draw_until(&app, &mut view, &gpu, "every photo that is on the disk is sharp", |v| filled(&states(v)));
    for _ in 0..50 {
        draw(&app, &mut view, &gpu);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(filled(&states(&view)), "the online-only tiles stay empty: {:?}", states(&view));
    assert!(readers.read().iter().all(|n| n % 3 != 0), "the real service never opened an online-only photo");
    assert_eq!(readers.cloud_attempts.load(Ordering::SeqCst),0,"neither cloud reader was entered, including caught failures");
}

/// The engine's own service on this module's worker, with the real readers and the real cloud gate: the rows' tree is
/// on no disk, so every head read fails, and a photo that cannot be read stays an empty tile; nothing panics, nothing
/// waits, and the session ends cleanly.
///
/// FALSIFIER: in `roll_picture::work`, drop the `drain` call: `Picture::facts` never gives the dates' answers.
#[test]
fn the_real_service_runs_on_the_worker_and_an_unreadable_photo_stays_empty() {
    let Some(gpu) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let app = boot(1600.0, 1000.0);
    let tree = Tree::new(vec!["a".into()], 40, None);
    let up = uploader(&gpu.0);
    let mut view = view_with(&app, &tree, Some(real_gear(&up)), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, 40, true);
    // The head reads' answers (no date could be read) come back through the worker for the model.
    let end = Instant::now() + Duration::from_secs(10);
    let mut answered = 0;
    while answered < 40 {
        view.render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
        while let Some(u) = view.session.as_mut().unwrap().picture.as_mut().and_then(|p| p.facts()) {
            answered += u.dates.len();
        }
        assert!(Instant::now() < end, "the service's answers never came: {answered} of 40");
        std::thread::sleep(Duration::from_millis(2));
    }
    draw(&app, &mut view, &gpu);
    assert_eq!(states(&view), vec![0; 40], "unreadable photos are empty tiles");
    library(&app, false);
    view.frame(&app, None);
    assert_eq!(view.cancelled, 1);
}

/// LB32: a tile is empty, then the soft preview, then sharp, and each only when its cell's copy has been RECORDED
/// for the reservation that owns the slot: never because a cell is reserved or its pixels are decoded.
///
/// FALSIFIER: in `Picture::draw`, initialize each empty Instance with state 2: the tiles are sharp
/// while their pixels still wait for the upload thread.
#[test]
fn a_tile_is_empty_then_soft_then_sharp_only_as_its_cells_land() {
    let Some(gpu) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let app = boot(1600.0, 1000.0);
    let tree = Tree::new(vec!["a".into()], 3, None);
    let (readers, up) = (Readers::new(0), uploader(&gpu.0));
    readers.width.store(3,Ordering::Release);
    readers.sharp.store(false, Ordering::SeqCst);
    up.hold.store(true, Ordering::SeqCst);
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, 3, true);
    // Decoded and reserved, the upload thread held: nothing has landed.
    draw_until(&app, &mut view, &gpu, "the three soft frames are decoded", |_| readers.softs.load(Ordering::SeqCst) == 3);
    for _ in 0..40 {
        draw(&app, &mut view, &gpu);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(states(&view), [0, 0, 0], "decoded and reserved is not landed");
    let snap = view.snapshot().unwrap().clone();
    let at = |rank: usize| {
        let r = snap.layout.tile_rect(rank).unwrap();
        ((r.x + r.w / 2.0) as u32, (r.y + TOP_PAD + r.h / 2.0) as u32)
    };
    let centre = |view: &RollView, rank: usize| pixel(&gpu, view.picture().unwrap().target().unwrap(), at(rank).0, at(rank).1);
    let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 3);
    let empty = centre(&view, 1);
    assert!(!near(empty, SOFT) && !near(empty, SHARP), "an empty tile: {empty:?}");
    // The upload thread runs: the soft previews land.
    up.hold.store(false, Ordering::SeqCst);
    draw_until(&app, &mut view, &gpu, "the soft previews land", |v| states(v) == [1, 1, 1]);
    assert!(near(centre(&view, 1), SOFT), "the soft preview's own pixels: {:?}", centre(&view, 1));
    // The covering pictures.
    readers.sharp.store(true, Ordering::SeqCst);
    draw_until(&app, &mut view, &gpu, "the covering pictures land", |v| states(v) == [2, 2, 2]);
    assert!(near(centre(&view, 1), SHARP), "the covering picture's own pixels: {:?}", centre(&view, 1));
    assert_eq!(centre(&view, 1)[3], 255);
    let between = pixel(&gpu, view.picture().unwrap().target().unwrap(), 2, 2);
    assert_eq!(between[3], 0, "clear between the tiles (the window's ground shows there)");
}

/// The architect's ruling on the slots: the interface thread and the drawing callback never wait on a read.
/// The real service's fresh cloud check blocks the caller worker for a second inside drain; frames keep running.
///
/// FALSIFIER: in `Picture::draw`, block for 600 ms after a new view is asked on an already drawn picture:
/// the scrolling frame exceeds the 400 ms bound, even though reads belong to the worker.
#[test]
fn a_reader_that_blocks_for_a_second_does_not_delay_a_frame() {
    let Some(gpu) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let app = boot(1600.0, 1000.0);
    let tree = Tree::new(vec!["a".into()], 2000, None);
    let (readers, up) = (Readers::new(3), uploader(&gpu.0));
    readers.slow_ms.store(1000, Ordering::SeqCst);
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, 2000, true);
    draw(&app, &mut view, &gpu); // the pass's pipeline is made here, once a session
    let until=Instant::now()+Duration::from_secs(10);
    while !readers.gate_active.load(Ordering::Acquire) {
        assert!(Instant::now()<until,"the worker never reached the slow fresh cloud check");
        std::thread::sleep(Duration::from_millis(1));
    }
    let mut longest = Duration::ZERO;
    for _ in 0..60 {
        wheel(&app, -30.0, i_slint_core::input::TouchPhase::Cancelled);
        let t = Instant::now();
        draw(&app, &mut view, &gpu);
        longest = longest.max(t.elapsed());
        std::thread::sleep(Duration::from_millis(5));
    }
    let tiles=in_picture_now(&app,&mut view).len();
    assert!(readers.gate_blocks.load(Ordering::Acquire)>0,"the real caller worker did perform the slow metadata check");
    if cfg!(windows) {assert!(longest<Duration::from_millis(400),"a frame waited: {longest:?}");}
    assert!(states(&view).len() == tiles, "and every frame drew the tiles in the picture");
}


/// Falsifier: use unsnapped scaled cell edges in Picture::draw. The 125/175% rows expose half pixels.
#[test]
fn b3_picture_tiles_and_fitted_photos_have_whole_device_edges() {
    let Some(gpu)=device() else {return};
    for scale in [1.0,1.25,1.5,1.75,2.0] {
        let app=boot(1600.0,1000.0);
        app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {scale_factor:scale});
        app.window().set_size(slint::LogicalSize::new(1600.0,1000.0));flush();
        let tree=Tree::new(vec!["a".into()],30,None);
        let (readers,up)=(Readers::new(0),uploader(&gpu.0));
        let mut view=view_with(&app,&tree,Some(gear(&readers,&up)),CellSize::MEDIUM);
        library(&app,true);until(&app,&mut view,30,true);
        draw_until(&app,&mut view,&gpu,"pixel geometry after landing",|v|states(v).iter().filter(|&&s|s==2).count()==30);
        let instances=view.picture().unwrap().instances();assert_eq!(instances.len(),30);
        for i in instances {
            let c=i.cell;let p=i.photo;
            for edge in [c[0],c[1],c[0]+c[2],c[1]+c[3],c[0]+p[0],c[1]+p[1],c[0]+p[0]+p[2],c[1]+p[1]+p[3]] {
                assert_eq!(edge,edge.round(),"whole device edge at {scale}: {edge}");
            }
            assert!(p[0]>=0.0 && p[1]>=0.0 && p[0]+p[2]<=c[2] && p[1]+p[3]<=c[3],"fitted photo stays inside its cell");
        }
        let mut gaps=0;
        for pair in instances.windows(2) {if pair[0].cell[1]==pair[1].cell[1] {
            assert_eq!(pair[1].cell[0]-(pair[0].cell[0]+pair[0].cell[2]),4.0*scale,"even horizontal gaps");gaps+=1;
        }}
        assert!(gaps>20);
        let mut rows:Vec<_>=instances.iter().map(|i|(i.cell[1],i.cell[3])).collect();
        rows.dedup();assert!(rows.len()>1);
        for pair in rows.windows(2) {assert_eq!(pair[1].0-(pair[0].0+pair[0].1),4.0*scale,"even vertical gaps");}
        library(&app,false);view.frame(&app,None);
    }
}

/// Falsifier: give Drawn a constant cell_fill so a look change matches the old draw-cache key.
#[test]
fn b3_picture_live_fill_changes_with_the_look_without_scrolling() {
    let Some(gpu)=device() else{return};let app=boot(1600.0,1000.0);
    let tree=Tree::new(vec!["a".into()],1,None);
    let (readers,up)=(Readers::new(1),uploader(&gpu.0));
    let mut view=view_with(&app,&tree,Some(gear(&readers,&up)),CellSize::MEDIUM);
    library(&app,true);until(&app,&mut view,1,true);draw(&app,&mut view,&gpu);
    let centre=|v:&RollView| {let p=v.picture().unwrap();let c=p.instances()[0].cell;pixel(&gpu,p.target().unwrap(),(c[0]+c[2]/2.0) as u32,(c[1]+c[3]/2.0) as u32)};
    assert_eq!(centre(&view),[20,20,20,255]);
    let old_top=view.pos(&app);let old_size=view.picture().unwrap().target().unwrap().size();
    app.set_glass_on(true);app.set_stage_under_on(false);flush();draw(&app,&mut view,&gpu);
    let new=centre(&view);assert_eq!(&new[..3],&[0,0,0]);assert!(new[3].abs_diff(82)<=1);
    assert_eq!(view.pos(&app),old_top);assert_eq!(view.picture().unwrap().target().unwrap().size(),old_size);
    app.set_glass_on(false);flush();draw(&app,&mut view,&gpu);assert_eq!(centre(&view),[20,20,20,255]);
}

/// Falsifier: set the worker width from Performance instead of the live effective mode.
#[test]
fn b3_picture_live_effective_mode_reaches_a_stationary_drive() {
    let Some(gpu)=device() else{return};let app=boot(1600.0,1000.0);
    let cores=std::thread::available_parallelism().map_or(1,|n|n.get());
    let tree=Tree::new(vec!["a".into()],40,None);
    let (readers,up)=(Readers::new(0),uploader(&gpu.0));readers.width.store(cores,Ordering::Release);
    let mut view=view_with(&app,&tree,Some(gear(&readers,&up)),CellSize::MEDIUM);
    app.set_mode_in_effect(i32::from(crate::support::MODE_PERFORMANCE));library(&app,true);until(&app,&mut view,40,true);
    draw_until(&app,&mut view,&gpu,"performance width",|_|readers.drive.lock().unwrap().as_ref().is_some_and(|d|d.width()==crate::read_scheduler::cpu_width(crate::support::MODE_PERFORMANCE,cores)));
    let pos=view.pos(&app);app.set_mode_in_effect(i32::from(crate::support::MODE_POWER_SAVER));
    draw_until(&app,&mut view,&gpu,"changed effective width",|_|readers.drive.lock().unwrap().as_ref().is_some_and(|d|d.width()==crate::read_scheduler::cpu_width(crate::support::MODE_POWER_SAVER,cores)));
    assert_eq!(view.pos(&app),pos);
}

/// Falsifier: omit queue_dates from the picture worker; only its nearby tile window is then read.
#[test]
fn b3_picture_whole_tree_dates_follow_the_visible_slice() {
    let Some(gpu)=device() else{return};let app=boot(1600.0,1000.0);
    let tree=Tree::new(vec!["a".into(),"b".into()],300,None);
    let (readers,up)=(Readers::new(0),uploader(&gpu.0));
    let mut view=view_with(&app,&tree,Some(gear(&readers,&up)),CellSize::MEDIUM);
    library(&app,true);until(&app,&mut view,600,true);app.invoke_roll_seek(0.8);view.frame(&app,Some(Path::new("R")));
    draw_until(&app,&mut view,&gpu,"all dates including the offscreen shoot",|_|readers.folders.lock().unwrap().len()==600);
    let folders=readers.folders.lock().unwrap();assert_eq!(folders.len(),600);
    assert!(folders[..300].iter().all(|f|f=="b"),"the visible slice precedes the quiet pass");
    assert!(folders[300..].iter().all(|f|f=="a"));
}

// The size switch's engine rows: drive the real window property, model, anchor and picture worker.
fn wait_cell(app: &ui::MainWindow, view: &mut RollView, width: f64, height: f64) {
    let viewport = crate::roll_layout::Viewport::at(f64::from(app.get_roll_view_w()), f64::from(app.window().scale_factor()));
    let target = CellSize { width, height };
    let expected = crate::roll_layout::FixedCells::ungrouped(viewport, target, 1).tile_rect(0).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        view.frame(app, Some(Path::new("R")));
        let session = view.session.as_ref();
        let cell = session.and_then(|s| s.shown.as_ref()).and_then(|s| s.layout.tile_rect(0));
        if session.is_some_and(|s| s.size == target)
            && cell.is_some_and(|r| (r.w, r.h) == (expected.w, expected.h)) { return; }
        assert!(Instant::now() < end, "target {width} x {height}; expected {expected:?}, got {cell:?}");
        std::thread::yield_now();
    }
}

/// FALSIFIER: read a fixed 190 in RollView::frame instead of app.get_roll_tile_w().
#[test]
fn tile_size_every_preset_reaches_the_model() {
    let app = boot(1600.0, 1000.0);
    let tree = Tree::new(vec!["a".into()], 300, None);
    let mut view = view_over(&app, &tree);
    app.set_roll_tile_w(94.0);
    library(&app, true);
    until(&app, &mut view, 300, true);
    for (width, height) in [(94.0, 62.0), (190.0, 126.0), (357.0, 239.0), (94.0, 62.0)] {
        app.set_roll_tile_w(width as f32);
        wait_cell(&app, &mut view, width, height);
    }
}

/// FALSIFIER: floor the interpolated height in CellSize::from_width instead of rounding it.
#[test]
fn tile_size_between_presets_follows_the_lines_and_clamps() {
    let app = boot(1600.0, 1000.0);
    let tree = Tree::new(vec!["a".into()], 300, None);
    let mut view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &mut view, 300, true);
    for (input, width, height) in [
        (95.0, 95.0, 63.0), (123.0, 123.0, 81.0), (153.0, 153.0, 101.0),
        (155.0, 155.0, 103.0), (180.0, 180.0, 119.0), (207.0, 207.0, 138.0),
        (259.0, 259.0, 173.0), (20.0, 94.0, 62.0), (300.0, 300.0, 200.0),
        (5000.0, 4096.0, 4096.0 * 239.0 / 357.0),
    ] {
        app.set_roll_tile_w(input);
        wait_cell(&app, &mut view, width, height);
    }
}

/// FALSIFIER: omit pos = p from the new snapshot's anchor restoration in RollView::frame.
#[test]
fn tile_size_change_keeps_the_first_photo_at_its_offset() {
    let app = boot(1600.0, 1000.0);
    let tree = Tree::new(vec!["a".into()], 12_000, None);
    let mut view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &mut view, 12_000, true);
    app.invoke_roll_seek(0.55);
    view.frame(&app, Some(Path::new("R")));
    for (width, height) in [(357.0, 239.0), (94.0, 62.0), (180.0, 119.0), (190.0, 126.0)] {
        let held = first_in_view(&app, &mut view);
        app.set_roll_tile_w(width as f32);
        wait_cell(&app, &mut view, width, height);
        let now = held_offset(&app, &mut view, held.0);
        assert!((now - held.1).abs() < 1.0 / 128.0,
            "size {width}: the first photo's offset was {}, now {now}", held.1);
    }
}

/// A resize crossing column boundaries must preserve the same visible photo, including
/// when subsequent widths put other photos on either side of it.
#[test]
fn resizing_across_column_boundaries_keeps_the_anchor_in_view() {
    let app = boot(1600., 1000.);
    let tree = Tree::new(vec!["a".into()], 12_000, None);
    let mut view = view_over(&app, &tree);
    app.set_roll_tile_w(190.);
    library(&app, true);
    until(&app, &mut view, 12_000, true);
    app.invoke_roll_seek(0.55);
    view.frame(&app, Some(Path::new("R")));
    for width in (800..=1800).step_by(5) {
        let held = first_in_view(&app, &mut view);
        let revision = view.session.as_ref().unwrap().revision;
        app.window().set_size(slint::LogicalSize::new(width as f32, 1000.));
        flush();
        // Exercise both native event orders. The resize itself may cause a draw before the tick.
        if width % 10 == 0 { view.render(&app, None); } else { view.frame(&app, Some(Path::new("R"))); }
        let displayed = view.session.as_ref().unwrap().shown.as_ref().unwrap();
        assert!(displayed.revision > revision, "width {width} appears in this frame");
        let cell = displayed.layout.tile_rect(0).unwrap();
        let expected = crate::roll_layout::FixedCells::ungrouped(f64::from(width), CellSize::MEDIUM, 12_000);
        assert_eq!(cell.w, expected.tile_rect(0).unwrap().w);
        assert_eq!(cell.x, expected.tile_rect(0).unwrap().x);
        let after = displayed.photo_rect(held.0).unwrap().y + TOP_PAD - view.pos(&app);
        assert!((after - held.1).abs() < 0.02, "width {width}: {} to {after}", held.1);
    }
}

/// FALSIFIERS: key pixels by the exact tile size, clear compatible reservations on resize,
/// discard a covering larger class, or forget the first-frame smaller fallback on enlargement.
#[test]
fn tile_size_change_reaches_actual_thumbnail_jobs() {
    let Some(gpu) = device() else {
        eprintln!("skip: no GPU adapter for the real thumbnail caller");
        return;
    };
    let app = boot(1600.0, 1000.0);
    app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: 1.25 });
    app.window().set_size(slint::LogicalSize::new(1600.0, 1000.0));
    flush();
    let tree = Tree::new(vec!["a".into()], 12, None);
    let (readers, up) = (Readers::new(0), uploader(&gpu.0));
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, 12, true);
    draw_until(&app, &mut view, &gpu, "initial class sharp", |v| {
        readers.sizes.lock().unwrap().len() == 12 && states(v).iter().all(|&s| s == 2)
    });
    assert!(readers.sizes.lock().unwrap().iter().all(|&size| size == [256, 256]));
    draw(&app, &mut view, &gpu);
    assert_eq!(view.picture().unwrap().class_scans.get(), 0,
        "a base-size viewport never searches landed tiles for a larger class");
    for (width, height, jobs) in [
        (180.0, 119.0, 12), (357.0, 239.0, 24),
        (94.0, 62.0, 24), (190.0, 126.0, 24),
    ] {
        if width == 357.0 { readers.sharp.store(false, Ordering::Release); }
        app.set_roll_tile_w(width as f32);
        wait_cell(&app, &mut view, width, height);
        draw(&app, &mut view, &gpu);
        assert!(states(&view).iter().all(|&state| state != 0), "the first resized frame keeps each photo");
        if width == 357.0 {
            assert!(states(&view).iter().all(|&state| state == 3), "the retained smaller class is the first-frame soft preview");
            draw(&app, &mut view, &gpu);
            assert!(view.picture().unwrap().class_scans.get() > 0, "a larger viewport still checks its coverage");
            // Shrink and enlarge while the larger decode is still held. Its ticket and
            // sufficiently large atlas destination survive both asks.
            app.set_roll_tile_w(190.);
            wait_cell(&app, &mut view, 190., 126.);
            draw(&app, &mut view, &gpu);
            assert!(states(&view).iter().all(|&state| state == 2));
            view.picture().unwrap().test_facts(Default::default());
            app.set_roll_tile_w(357.);
            wait_cell(&app, &mut view, 357., 239.);
            draw(&app, &mut view, &gpu);
            assert!(states(&view).iter().all(|&state| state == 3));
            readers.sharp.store(true, Ordering::Release);
            readers.gate.1.notify_all();
        }
        draw_until(&app, &mut view, &gpu, "only a missing resolution class is decoded", |v| {
            let total = readers.sizes.lock().unwrap().len();
            assert!(total <= jobs, "target {width} had {total} jobs, expected {jobs}");
            total == jobs && states(v).iter().all(|&s| s == 2)
        });
        eprintln!("TILE-CLASS target={width} jobs={jobs}");
    }
    view.picture().unwrap().test_facts(Default::default());
    let before = readers.sizes.lock().unwrap().len();
    for width in 1100..1300 {
        app.window().set_size(slint::LogicalSize::new(width as f32, 1000.));
        flush();
        wait_cell(&app, &mut view, 190., 126.);
        draw(&app, &mut view, &gpu);
        assert!(states(&view).iter().all(|&state| state == 2), "each same-class resize is sharp in its first frame");
    }
    view.picture().unwrap().test_facts(Default::default());
    assert_eq!(readers.sizes.lock().unwrap().len(), before, "200 widths require no new class decode");
    library(&app, false);
    view.frame(&app, None);
}

#[path = "roll_hover_tests.rs"]
mod hover;
#[path = "roll_tip_place_tests.rs"]
mod tip_place;
#[path = "roll_timeline_view_tests.rs"]
mod timeline_view;

#[test]
fn volume_departure_removes_photos_keeps_place_and_selection_then_relists_in_order() {
    let app = boot(1000., 620.);
    let tree = Tree::new(vec!["A".into(), "B".into(), "Card".into()], 80, None);
    let listing_counts = tree.clone();
    let present = Arc::new(AtomicBool::new(true));
    let probe = present.clone();
    let top_present = Arc::new(AtomicBool::new(true));
    let top_probe = top_present.clone();
    let factory: VolumeMonitor = Box::new(move |root| {
        let present = probe.clone();
        let top = top_probe.clone();
        crate::roll_volumes::Monitor::with(root,
            Arc::new(|path, parent| if path.ends_with("Card") { path.to_owned() } else { parent.unwrap_or(path).to_owned() }),
            Arc::new(move |root| (if root.ends_with("Card") { &present } else { &top }).load(Ordering::Acquire).then(|| root.as_os_str().to_owned())))
    });
    let mut view = RollView::with_volumes(&app, Box::new(move |root, w, h, excluded|
        RollModel::start(Arc::new(crate::roll_volumes::AvailableLister { inner: tree.clone(), excluded: excluded.to_vec() }),
            root, app_walk_config(), w, h)), None, Some(factory));
    library(&app, true);
    until(&app, &mut view, 240, true);
    app.invoke_roll_seek(0.33);
    view.frame(&app, Some(Path::new("R")));
    let before = view.pos(&app);
    assert!(before > 0.);
    let identities = |s: &RollSnapshot| s.order.photos.iter().map(|k| (s.folders[&k.folder].path.clone(), k.row)).collect::<Vec<_>>();
    let initial = identities(view.snapshot().unwrap());
    {
        let session = view.session.as_mut().unwrap();
        let shown = session.shown.as_ref().unwrap();
        session.current = Current::Photo(shown.order.photos[27]);
        session.choice.sync(shown);
        session.choice.toggle(shown, shown.order.photos[80]);
        session.choice.toggle(shown, shown.order.photos[160]);
    }
    present.store(false, Ordering::Release);
    view.monitor.as_ref().unwrap().request_check();
    let deadline = Instant::now() + Duration::from_secs(5);
    while view.monitor.as_ref().and_then(|m| m.availability())
        .is_none_or(|r| !r.unavailable.contains_key(&Path::new("R").join("Card"))) {
        view.frame(&app, Some(Path::new("R")));
        assert!(Instant::now() < deadline, "volume probe answered");
        std::thread::yield_now();
    }
    assert_eq!(view.notice_requests.len(), 1, "one notice request for the departure");
    until(&app, &mut view, 160, true);
    assert_eq!(identities(view.snapshot().unwrap()), initial[..160]);
    assert!((view.pos(&app) - before).abs() < 0.5);
    let shown = view.shown_snapshot().unwrap();
    assert_eq!(view.session.as_ref().unwrap().current.photo(&shown), Some(shown.order.photos[27]));
    assert_eq!(view.choice().unwrap().keys(&shown), [shown.order.photos[80]]);
    let notices: Vec<_> = view.take_notice_requests().collect();
    assert_eq!(notices, [crate::operation_notices::NoticeRequest::VolumeDeparted(Path::new("R").join("Card"))]);
    view.monitor.as_ref().unwrap().request_check();
    let before_return = listing_counts.lists.load(Ordering::Acquire);
    present.store(true, Ordering::Release);
    view.monitor.as_ref().unwrap().request_check();
    until(&app, &mut view, 240, true);
    assert!(listing_counts.lists.load(Ordering::Acquire) > before_return);
    assert_eq!(identities(view.snapshot().unwrap()), initial);
    assert!((view.pos(&app) - before).abs() < 0.5);
    assert_eq!(view.take_notice_requests().count(), 0);
    for _ in 0..2 {
        top_present.store(false, Ordering::Release);
        view.monitor.as_ref().unwrap().request_check();
        until(&app, &mut view, 0, true);
        assert_eq!(view.take_notice_requests().collect::<Vec<_>>(),
            [crate::operation_notices::NoticeRequest::VolumeDeparted(PathBuf::from("R"))]);
        top_present.store(true, Ordering::Release);
        view.monitor.as_ref().unwrap().request_check();
        until(&app, &mut view, 240, true);
        let shown = view.shown_snapshot().unwrap();
        assert_eq!(identities(&shown), initial);
        assert!((view.pos(&app) - before).abs() < 0.5, "the whole drive returned at the old place");
        assert_eq!(view.session.as_ref().unwrap().current.photo(&shown), Some(shown.order.photos[27]));
        assert_eq!(view.choice().unwrap().keys(&shown), [shown.order.photos[80]]);
        assert_eq!(view.take_notice_requests().count(), 0);
    }

    // Parking the empty roll and opening another folder both end the held place.
    for park in [true, false] {
        app.invoke_roll_seek(0.4);
        view.frame(&app, Some(Path::new("R")));
        let shown = view.shown_snapshot().unwrap();
        let s = view.session.as_mut().unwrap();
        s.current = Current::Photo(shown.order.photos[27]);
        s.choice.clear();
        s.choice.toggle(&shown, shown.order.photos[80]);
        top_present.store(false, Ordering::Release);
        view.monitor.as_ref().unwrap().request_check();
        until(&app, &mut view, 0, true);
        if park {
            library(&app, false);
            view.frame(&app, Some(Path::new("R")));
            library(&app, true);
            view.frame(&app, Some(Path::new("R")));
        } else {
            view.frame(&app, Some(Path::new("Other")));
        }
        top_present.store(true, Ordering::Release);
        view.monitor.as_ref().unwrap().request_check();
        until(&app, &mut view, 240, true);
        assert_eq!(view.pos(&app), 0.);
        assert_eq!(view.outlined_rank(), Some(0));
        assert!(view.choice().unwrap().is_empty());
    }
}

#[test]
fn whole_drive_blips_during_timeline_return_restore_the_surviving_identities() {
    struct LostWhileListing(Arc<Tree>);
    impl Lister for LostWhileListing {
        fn root(&self, path: &Path) -> RootFacts { self.0.root(path) }
        fn list(&self, path: &Path, markers: &[&str], cancel: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
            if path.ends_with("C") { return Err(io::ErrorKind::NotFound.into()); }
            self.0.list(path, markers, cancel)
        }
    }
    let app = boot(1000., 620.);
    let original = Tree::new(vec!["A".into(), "B".into(), "C".into()], 80, None);
    let returning = Tree::new(vec!["B".into(), "C".into()], 80, Some("C"));
    let gate = returning.clone();
    let changed = Rc::new(Cell::new(false));
    let after = changed.clone();
    let fail_listing = Rc::new(Cell::new(false));
    let fail_next = fail_listing.clone();
    let present = Arc::new(AtomicBool::new(true));
    let probe = present.clone();
    let factory: VolumeMonitor = Box::new(move |root| {
        let present = probe.clone();
        crate::roll_volumes::Monitor::with(root, Arc::new(|path, parent| parent.unwrap_or(path).to_owned()),
            Arc::new(move |root| present.load(Ordering::Acquire).then(|| root.as_os_str().to_owned())))
    });
    let mut view = RollView::with_volumes(&app, Box::new(move |root, w, h, excluded| {
        let inner = if after.get() { &returning } else { &original };
        if fail_next.replace(false) {
            return RollModel::start(Arc::new(LostWhileListing(inner.clone())), root, app_walk_config(), w, h);
        }
        RollModel::start(Arc::new(crate::roll_volumes::AvailableLister { inner: inner.clone(), excluded: excluded.to_vec() }),
            root, app_walk_config(), w, h)
    }), None, Some(factory));
    library(&app, true);
    app.set_roll_timeline(true);
    let timeline = Cut::Timeline(TimelineLevel::AllPhotos);
    let await_timeline = |view: &mut RollView, n, progress| {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            view.frame(&app, Some(Path::new("R")));
            if let Some(s) = view.shown_snapshot().filter(|s| s.cut == timeline && s.order.photos.len() == n && s.progress == progress) {
                return s;
            }
            assert!(Instant::now() < end, "Timeline did not show {n} photos");
            std::thread::yield_now();
        }
    };
    let shown = await_timeline(&mut view, 240, Progress::Finished);
    let named = |s: &RollSnapshot, folder: &str, row| *s.order.photos.iter().find(|p|
        s.folders[&p.folder].path.ends_with(folder) && p.row == row).unwrap();
    let outline = named(&shown, "C", 48);
    let height = f64::from(app.get_roll_view_h());
    let pos = TOP_PAD + shown.photo_rect(outline).unwrap().y - height / 3.;
    let scroll_range = TOP_PAD + shown.layout.height() + END_PAD - height;
    app.invoke_roll_seek((pos / scroll_range) as f32);
    view.frame(&app, Some(Path::new("R")));
    let offset = held_offset(&app, &mut view, outline);
    assert!((0.0..height - BAR_REACH).contains(&offset));
    let s = view.session.as_mut().unwrap();
    s.current = Current::Photo(outline);
    s.choice.sync(&shown);
    for (folder, row) in [("A", 7), ("B", 18), ("C", 69)] {
        s.choice.toggle(&shown, named(&shown, folder, row));
    }
    present.store(false, Ordering::Release);
    view.monitor.as_ref().unwrap().request_check();
    await_timeline(&mut view, 0, Progress::Finished);
    changed.set(true);
    present.store(true, Ordering::Release);
    view.monitor.as_ref().unwrap().request_check();
    await_timeline(&mut view, 80, Progress::Walking);

    // The system reports removal, but the same drive already answers the worker.
    // C, including the outline and scroll target, has not arrived in this walk.
    let previous = view.cancelled;
    fail_listing.set(true);
    view.monitor.as_ref().unwrap().notify_removed("R".into());
    let end = Instant::now() + Duration::from_secs(10);
    while view.cancelled == previous {
        view.frame(&app, Some(Path::new("R")));
        assert!(Instant::now() < end);
        std::thread::yield_now();
    }
    gate.open();
    // This time the listing learns of the disconnect before the drive worker.
    // Even the finished list with only B readable must keep C's pending identities.
    let partial = await_timeline(&mut view, 80, Progress::Finished);
    assert_eq!(partial.failed_folders, 1);
    assert_eq!(view.choice().unwrap().keys(&partial), [named(&partial, "B", 18)]);
    view.monitor.as_ref().unwrap().notify_removed("R".into());
    let shown = await_timeline(&mut view, 160, Progress::Finished);
    let outline = named(&shown, "C", 48);
    assert!((held_offset(&app, &mut view, outline) - offset).abs() < 0.5);
    assert_eq!(view.session.as_ref().unwrap().current.photo(&shown), Some(outline));
    let selected = view.choice().unwrap().keys(&shown).into_iter().collect::<HashSet<_>>();
    assert_eq!(selected, HashSet::from([named(&shown, "B", 18), named(&shown, "C", 69)]));
}

#[test]
fn overview_roll_moves_its_outline_and_keeps_key_navigation() {
    let app = boot(1100., 700.);
    library(&app, true);
    let tree = Tree::new(vec!["a".into(), "b".into()], 300, None);
    let mut view = view_over(&app, &tree);
    until(&app, &mut view, 600, true);
    app.set_sort_open(true);
    let snapshot = view.shown_snapshot().unwrap();
    let key = snapshot.order.photos[598];
    snapshot.folders[&key.folder].record.set_marks(key.row as usize, 16);
    let feed = crate::sort_overview::OverviewFeed::roll(&snapshot);
    let (bar, local) = feed.place(598).unwrap();
    assert_eq!(feed.total, 600);
    assert!(feed.bars[bar].marks.contains(&(local, true)));
    assert_eq!(view.overview_rank(&app), Some(0));
    view.overview_move(&app, 598);
    assert_eq!(view.overview_rank(&app), Some(598));
    assert!(view.pos(&app) > 0.);
    view.session.as_mut().unwrap().current = Current::Aimed;
    let top = view.pos(&app) - TOP_PAD;
    let rows = snapshot.layout.rows_in(top..top + f64::from(app.get_roll_view_h()));
    assert_eq!(view.overview_rank(&app), Some(rows[0].ranks.start));
    view.overview_move(&app, 598);
    assert!(app.get_sort_open());
    app.set_sort_open(false);
    view.key(&app, crate::roll_keys::Key::Right);
    assert_eq!(view.outlined_rank(), Some(599));
}

/// BACK TO A LIBRARY PLACE WHOSE FOLDER WAS DELETED SHOWS A FOLDER WITH AN X AND "COULDN'T READ THIS FOLDER" (GONELIB;
/// the owner, 3 December 2026, message 786: "Other way 1. just put the words there plus an icon: a folder with an x in
/// it"). Real folders under the temp folder, walked by the app's own drive-aware lister (`AvailableLister` over
/// `DiskLister`), with a drive check whose answer the row sets:
/// 1. The Library on "Event 03" (two photos): no x and no words.
/// 2. The person goes to "Other"; "Event 03" is deleted; Back opens the Library on it (the open itself is
///    `folder_open_tests::back_to_a_library_place_whose_folder_is_gone_opens_it_and_the_next_back_goes_on`): the walk
///    is refused, and the Library shows the outline folder with its x and, under it, "Couldn't read this folder",
///    centred across the roll and down the part of it above the bar's reach.
/// 3. The Library on "Empty", a folder with no photos: unchanged, no x and no words.
/// 4. "Event 03" made again with its two photos and reached again (Forward): the x and the words go and the Library
///    lists the two photos.
/// 5. Its drive goes away while its Library is open: the x and the words come; the drive returns: they go and the
///    Library lists the two photos again.
///
/// FALSIFIER (roll_view.rs `root_unreadable`): answering false (the walk's refused top folder not told to the window):
/// the deleted folder's Library and the one whose drive is away stay empty, with no x and no words (steps 2 and 5).
#[test]
fn back_to_a_deleted_library_place_shows_a_folder_with_an_x_and_the_words_until_it_can_be_read() {
    use std::sync::atomic::AtomicBool;
    let app = boot(1000., 620.);
    let base = std::env::temp_dir().join(format!("falcon-gonelib-{}", std::process::id()));
    let (event, other, empty) = (base.join("Event 03"), base.join("Other"), base.join("Empty"));
    let photos = |dir: &Path| {
        std::fs::create_dir_all(dir).unwrap();
        for name in ["a.jpg", "b.jpg"] { std::fs::write(dir.join(name), b"generated listing only").unwrap(); }
    };
    photos(&event);
    photos(&other);
    std::fs::create_dir_all(&empty).unwrap();
    let present = Arc::new(AtomicBool::new(true));
    let probe = present.clone();
    let factory: VolumeMonitor = Box::new(move |root| {
        let present = probe.clone();
        crate::roll_volumes::Monitor::with(root, Arc::new(|path, parent| parent.unwrap_or(path).to_owned()),
            Arc::new(move |root| present.load(Ordering::Acquire).then(|| root.as_os_str().to_owned())))
    });
    let mut view = RollView::with_volumes(&app, Box::new(|root, w, h, excluded| RollModel::start(
        Arc::new(crate::roll_volumes::AvailableLister { inner: Arc::new(falcon_decode::walk::DiskLister), excluded: excluded.to_vec() }),
        root, app_walk_config(), w, h)), None, Some(factory));
    library(&app, true);
    // Frames on `open` until its roll has finished its walk with `n` photos (and has drawn that).
    let settle = |view: &mut RollView, open: &Path, n: usize| {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            view.frame(&app, Some(open));
            if view.snapshot().is_some_and(|s| s.order.photos.len() == n && s.progress == Progress::Finished
                && s.folders.get(&0).is_some_and(|top| top.path.as_path() == open)) {
                view.frame(&app, Some(open));
                flush();
                return;
            }
            assert!(Instant::now() < end, "the roll on {open:?} never finished with {n} photos");
            std::thread::yield_now();
        }
    };
    // What the Library shows of a folder it cannot read: the folder's and the words' rectangles and the words.
    let gone = || {
        let folder = rect(&app, "RollStage::gonefolder")?;
        let words = E::find_by_element_id(&app, "RollStage::gonewords").next()?;
        Some((folder, rect(&app, "RollStage::gonewords")?, words.accessible_label()?.to_string()))
    };
    // 1. A folder it reads.
    settle(&mut view, &event, 2);
    assert_eq!(mounted(&app), 1, "the Library is shown");
    assert!(!app.get_roll_unreadable() && gone().is_none(), "a folder that is read: no x and no words");
    // 2. Elsewhere; the folder deleted; Back to its Library.
    settle(&mut view, &other, 2);
    std::fs::remove_dir_all(&event).unwrap();
    settle(&mut view, &event, 0);
    assert!(app.get_roll_unreadable(), "the deleted folder's Library says it cannot read it");
    let (folder, words, said) = gone().expect("the folder with the x and the words are shown");
    assert_eq!(said, "Couldn't read this folder");
    assert_eq!((folder.2, folder.3), (64.0, 40.0), "the reference's folder, 64 x 40");
    let stage = rect(&app, "MainWindow::rollstage").expect("the roll");
    assert!((folder.0 + 32.0 - (stage.0 + stage.2 / 2.0)).abs() <= 1.0, "the folder centred across the roll: {folder:?} in {stage:?}");
    assert!((words.0 + words.2 / 2.0 - (stage.0 + stage.2 / 2.0)).abs() <= 1.0, "the words centred across the roll: {words:?}");
    assert!((words.1 - (folder.1 + 40.0 + 22.0)).abs() <= 1.0, "the words 22 px under the folder: {words:?} {folder:?}");
    let group = 40.0 + 22.0 + words.3;
    let room = stage.3 - BAR_REACH as f32;
    assert!((folder.1 - stage.1 - (room - group) / 2.0).abs() <= 1.0, "the two centred down the roll above the bar's reach: {folder:?} {words:?} in {stage:?}");
    // 3. A folder with no photos: as before.
    settle(&mut view, &empty, 0);
    assert!(!app.get_roll_unreadable() && gone().is_none(), "a folder with no photos: no x and no words");
    // 4. The folder made again and reached again: they go, and its photos are listed.
    photos(&event);
    settle(&mut view, &event, 2);
    assert!(!app.get_roll_unreadable() && gone().is_none(), "the folder read again: the x and the words are gone");
    // 5. Its drive away while its Library is open, then back.
    present.store(false, Ordering::Release);
    view.monitor.as_ref().expect("the drive check").request_check();
    settle(&mut view, &event, 0);
    assert!(app.get_roll_unreadable(), "its drive away: the Library says it cannot read the folder");
    assert_eq!(gone().map(|g| g.2).as_deref(), Some("Couldn't read this folder"));
    present.store(true, Ordering::Release);
    view.monitor.as_ref().expect("the drive check").request_check();
    settle(&mut view, &event, 2);
    assert!(!app.get_roll_unreadable() && gone().is_none(), "the drive back: the x and the words go, the photos are listed");
    drop(view);
    std::fs::remove_dir_all(&base).unwrap();
}

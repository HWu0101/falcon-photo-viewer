//! Rows for the window's side of the Library's groups (`roll_groups.rs`): a click on a heading's hint expands and
//! combines its group, the clicked heading keeps its place and the outlined photo its outline, the expanded groups are
//! remembered while Falcon runs and gone at the next start, the hint's tooltip lists the folders, and the floating
//! heading's words inside an expanded folder. The real `MainWindow` under Slint's testing backend (`test_rig`), the
//! real `RollModel` over a made-up tree (an injected lister, no disk). Each row names the edit that makes it fail.
use super::*;
use slint::Model;
use crate::{
    roll_model::{Progress, RollModel},
    roll_view::{app_walk_config, END_PAD},
    test_rig::{boot, flush_tree as flush, E},
    ui,
};
use falcon_decode::{
    walk::{Lister, RootFacts},
    FolderScan, Shot, SrcKind, SubDir, WalkListing,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Made-up trees under `R` and `Q`: folders by their path (`R/Trip/day1`), each with a number of photos; the folders
/// on the way are made with none. Photo `i` of a folder is named `p{i}` with the folder's number first, so a combined
/// group (Name order) mixes its folders.
struct Tree {
    dirs: HashMap<PathBuf, (Vec<String>, usize)>,
}
impl Tree {
    fn new(folders: &[(&str, usize)]) -> Arc<Self> {
        let mut dirs: HashMap<PathBuf, (Vec<String>, usize)> = HashMap::new();
        for root in ["R", "Q"] { dirs.insert(PathBuf::from(root), (Vec::new(), 0)); }
        for (path, photos) in folders {
            let mut parts = path.split('/');
            let mut at = PathBuf::from(parts.next().unwrap());
            for part in parts {
                let subs = &mut dirs.get_mut(&at).unwrap().0;
                if !subs.iter().any(|s| s == part) { subs.push(part.to_string()); }
                at.push(part);
                dirs.entry(at.clone()).or_default();
            }
            dirs.get_mut(&at).unwrap().1 = *photos;
        }
        Arc::new(Self { dirs })
    }
}
impl Lister for Tree {
    fn root(&self, _: &Path) -> RootFacts { RootFacts::default() }
    fn list(&self, path: &Path, _: &[&str], _: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        let (subs, photos) = self.dirs.get(path).cloned().unwrap_or_default();
        Ok(WalkListing {
            scan: FolderScan {
                shots: (0..photos).map(|i| Shot { id: i, name: format!("p{i:04}"), has_raw: false, has_jpg: true, raw: None,
                    jpg: Some(path.join(format!("p{i:04}.jpg"))), kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None }).collect(),
                appledouble: 0, metadata: BTreeMap::new(), enumerate_ms: 0, headers_ms: 0, finish_ms: 0, header_reads: 0,
                readers: 1, changed_sources: HashSet::new(),
            },
            subdirs: subs.iter().map(|n| SubDir { name: n.as_str().into(), link: false, attrs: 0, st_flags: 0, dev: None }).collect(),
            markers: vec![false],
        })
    }
}

/// A shoot of three folders over a hundred photos, then a second shoot, so the first shoot's heading is mid-view.
const SHOOTS: &[(&str, usize)] = &[("R/A", 30), ("R/Trip", 12), ("R/Trip/day1", 40), ("R/Trip/day2", 30), ("R/Walk", 20), ("Q/Other", 5)];
const R_PHOTOS: usize = 30 + 12 + 40 + 30 + 20;

fn library(app: &ui::MainWindow, on: bool) {
    app.set_library_view(on);
    flush();
}
fn view_over(app: &ui::MainWindow, tree: &Arc<Tree>) -> Rc<RefCell<RollView>> {
    let t = tree.clone();
    let view = Rc::new(RefCell::new(RollView::with(app, Box::new(move |root, width, size| RollModel::start(t.clone(), root, app_walk_config(), width, size)), None)));
    RollView::wire_groups(app, &view);
    view
}
/// Frames for the folder `root` until its roll holds `photos` photos, its walk has ended and `also` holds.
fn until(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, root: &str, photos: usize, also: impl Fn(&RollSnapshot) -> bool) -> Arc<RollSnapshot> {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        view.borrow_mut().frame(app, Some(Path::new(root)));
        let ready = view.borrow_mut().snapshot().filter(|s| s.order.photos.len() == photos && s.progress == Progress::Finished && also(s)).cloned();
        if let Some(s) = ready {
            show_of(app, view, root);
            return s;
        }
        assert!(Instant::now() < end, "the roll never came to what the row waits for");
        std::thread::yield_now();
    }
}
/// One tick, then the headings and the floating heading placed as `render` places them; the shown snapshot.
fn show(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>) -> Arc<RollSnapshot> {
    show_of(app, view, "R")
}
fn show_of(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, root: &str) -> Arc<RollSnapshot> {
    view.borrow_mut().frame(app, Some(Path::new(root)));
    let v = view.borrow();
    let snap = v.session.as_ref().and_then(|s| s.shown.clone()).expect("a shown snapshot");
    let pic = crate::roll_picture::View { pos: v.pos(app), width: f64::from(app.get_roll_view_w()), height: f64::from(app.get_roll_view_h()),
        reach: f64::from(app.get_under_top()), scale: f64::from(app.window().scale_factor()) };
    crate::roll_headings::place(app, &snap, &pic);
    flush();
    snap
}
fn heads(app: &ui::MainWindow) -> Vec<(String, String, bool, bool)> {
    app.get_roll_heads().iter().map(|h| (h.name.to_string(), h.hint.to_string(), h.open, h.part)).collect()
}
/// The element boxes with this id, `[x, y, w, h]` in app px of the window.
fn boxes(app: &ui::MainWindow, id: &str) -> Vec<[f32; 4]> {
    E::find_by_element_id(app, id).map(|e| { let (p, z) = (e.absolute_position(), e.size()); [p.x, p.y, z.width, z.height] }).collect()
}
/// The top of the heading whose name is `name`, in app px of the window.
fn top_of(app: &ui::MainWindow, name: &str) -> f32 {
    let row = heads(app).iter().position(|h| h.0 == name).unwrap_or_else(|| panic!("a heading {name}: {:?}", heads(app)));
    boxes(app, "RollStage::head")[row][1]
}
fn pointer(app: &ui::MainWindow, x: f32, y: f32, down: Option<bool>) {
    use i_slint_core::{input::MouseEvent, items::PointerEventButton, lengths::LogicalPoint};
    let (position, button) = (LogicalPoint::new(x, y), PointerEventButton::Left);
    i_slint_core::window::WindowInner::from_pub(app.window()).process_mouse_input(match down {
        None => MouseEvent::Moved { position, touch_finger_id: 0 },
        Some(true) => MouseEvent::Pressed { position, button, click_count: 1, touch_finger_id: 0 },
        Some(false) => MouseEvent::Released { position, button, click_count: 1, touch_finger_id: 0 },
    });
    flush();
}
/// The hint's middle on the heading named `name` (the one hint there), in app px of the window.
fn hint_of(app: &ui::MainWindow, name: &str) -> (f32, f32) {
    let top = top_of(app, name);
    let h = boxes(app, "RollHeading::hint").into_iter().find(|h| (h[1] - top).abs() < 0.5).expect("a hint on that heading");
    (h[0] + h[2] / 2.0, h[1] + h[3] / 2.0)
}
/// A click on the hint of the heading named `name`, then frames until the roll shows the group as `open`.
fn click_hint(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, name: &str, open: bool) -> Arc<RollSnapshot> {
    let (x, y) = hint_of(app, name);
    pointer(app, x, y, None);
    pointer(app, x, y, Some(true));
    pointer(app, x, y, Some(false));
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let s = show(app, view);
        if s.order.slices.iter().any(|x| matches!(x.shape, Shape::Open { .. })) == open { return s; }
        assert!(Instant::now() < end, "the click's cut never arrived");
        std::thread::yield_now();
    }
}
fn outlined(view: &Rc<RefCell<RollView>>) -> Option<crate::head_service::PhotoKey> {
    let v = view.borrow();
    let s = v.session.as_ref()?;
    s.current.photo(s.shown.as_ref()?)
}

/// A click on a group's hint expands it: its heading stays on top with its hint and its arrow up, then each folder's
/// own heading ("(this folder)", "/ day1", "/ day2"); a second click combines it. Each time the clicked heading stays
/// where it was on screen, and the outlined photo keeps its outline.
///
/// FALSIFIER: in `roll_view::update_frame` drop the `group_hold` step (the roll keeps its first tile instead: the
/// heading moves); or in `RollView::toggle_group` keep the roll's target (the outline goes back to the first photo); or
/// in roll.slint put the headings' layer back under `rollpointer` (the hint never hears the click).
#[test]
fn groups_a_click_on_the_hint_expands_and_combines_keeping_the_heading_and_the_outline() {
    let app = boot(1200.0, 900.0);
    let tree = Tree::new(SHOOTS);
    let view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &view, "R", R_PHOTOS, |_| true);
    // The person scrolls Trip's heading up to 30 px under the roll's top, so the first whole row in view is Trip's
    // own (the roll's photo anchor is a photo of the group the click cuts: kept alone, that photo would push the heading
    // away); the outline is on a photo of Walk's.
    let wheel = |dy: f32| crate::test_rig::wheel(&app, 600.0, 450.0, dy);
    let roll_top = boxes(&app, "MainWindow::rollstage")[0][1];
    wheel(-(top_of(&app, "Trip") - roll_top - 30.0));
    show(&app, &view);
    let walk = {
        let v = view.borrow();
        let s = v.session.as_ref().unwrap().shown.clone().unwrap();
        s.order.photos[s.order.slices.iter().find(|x| x.name.as_ref() == "Walk").unwrap().ranks.start]
    };
    view.borrow_mut().session.as_mut().unwrap().current = crate::roll_keys::Current::Photo(walk);
    let before = top_of(&app, "Trip");
    assert!((before - roll_top - 30.0).abs() < 1.0, "premise: Trip's heading 30 px under the roll's top ({before}, {roll_top})");
    assert_eq!(heads(&app).iter().find(|h| h.0 == "Trip").unwrap().1, "3 folders");
    let open = click_hint(&app, &view, "Trip", true);
    let w = |n: &str, h: &str, open: bool, part: bool| (n.to_owned(), h.to_owned(), open, part);
    let words: Vec<_> = open.order.slices.iter().map(|x| w(&crate::roll_headings::name_words(x), &crate::roll_headings::hint_words(x),
        matches!(x.shape, Shape::Open { .. }), matches!(x.shape, Shape::Folder { .. }))).filter(|h| h.0 != "A").collect();
    assert_eq!(words[..4], [w("Trip", "3 folders", true, false), w("(this folder)", "", false, true), w("/ day1", "", false, true), w("/ day2", "", false, true)]);
    // On the window: the group's heading with its arrow up, then the first folder's smaller heading.
    let on = heads(&app);
    let at = on.iter().position(|h| h.0 == "Trip").unwrap();
    assert_eq!(on[at..at + 2], [w("Trip", "3 folders", true, false), w("(this folder)", "", false, true)]);
    assert_eq!(top_of(&app, "Trip"), before, "the clicked heading stays where it was");
    assert_eq!(outlined(&view), Some(walk), "the outlined photo keeps its outline");
    click_hint(&app, &view, "Trip", false);
    assert_eq!(heads(&app).iter().find(|h| h.0 == "Trip").map(|h| (h.1.as_str(), h.2)), Some(("3 folders", false)), "combined again");
    assert_eq!(top_of(&app, "Trip"), before, "and it stays there again");
    assert_eq!(outlined(&view), Some(walk));
    library(&app, false);
    view.borrow_mut().frame(&app, None);
}

/// The expanded groups are kept while Falcon runs: across leaving the Library and coming back (the roll parked), and
/// across another folder and back (a new roll for the same folder); a new start (a new thread: nothing kept) shows
/// every group combined.
///
/// FALSIFIER: keep the set in the session (`Session`) instead of `roll_groups::EXPANDED` (another folder and back
/// shows the group combined); or skip sending it to a new roll's model at its start in `update_frame`.
#[test]
fn groups_expanded_stays_while_falcon_runs_and_is_gone_at_the_next_start() {
    let app = boot(1200.0, 900.0);
    let tree = Tree::new(SHOOTS);
    let view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &view, "R", R_PHOTOS, |_| true);
    click_hint(&app, &view, "Trip", true);
    let open = |s: &RollSnapshot| s.order.slices.iter().any(|x| matches!(x.shape, Shape::Open { .. }));
    // Left and entered again: the roll was parked.
    library(&app, false);
    view.borrow_mut().frame(&app, Some(Path::new("R")));
    library(&app, true);
    assert!(open(&show(&app, &view)), "after the photo view and back");
    // Another folder, then this one again: a new roll.
    view.borrow_mut().frame(&app, Some(Path::new("Q")));
    until(&app, &view, "Q", 5, |_| true);
    assert!(until(&app, &view, "R", R_PHOTOS, open).order.slices.iter().any(|x| x.name.as_ref() == "Trip" && matches!(x.shape, Shape::Open { .. })),
        "after another folder and back");
    assert!(!current().is_empty());
    library(&app, false);
    view.borrow_mut().frame(&app, None);
    // The next start: nothing is kept (`EXPANDED` is the running app's; a new thread is a new start here).
    let fresh = std::thread::spawn(|| current().is_empty()).join().unwrap();
    assert!(fresh, "a new start: every group combined");
}

/// The hint's tooltip: the pointer on the hint shows the app's tooltip with the folders, one line each as their
/// expanded headings read, centred under the hint; it goes when the pointer leaves, and when the Library goes.
///
/// FALSIFIER: in roll.slint hand `head-tip` the heading's name instead of `h.tip`; or drop `changed heads` (the
/// tooltip of a hint that a rewrite of the headings took away stays); or in main_window.slint leave `roll-head-tip` out
/// of `changed library-mounted` (the tooltip stays over the photo view).
#[test]
fn groups_the_hint_shows_its_folders_in_the_apps_tooltip() {
    let app = boot(1200.0, 900.0);
    let tree = Tree::new(SHOOTS);
    let view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &view, "R", R_PHOTOS, |_| true);
    let tip = || app.global::<ui::Tip>();
    let (x, y) = hint_of(&app, "Trip");
    pointer(&app, x, y, None);
    assert_eq!(tip().get_text(), "(this folder)\n/ day1\n/ day2");
    assert!((tip().get_cx() - x).abs() < 0.5 && !tip().get_left(), "centred on the hint, the ordinary tooltip");
    pointer(&app, 5.0, y, None);
    assert_eq!(tip().get_text(), "", "gone when the pointer leaves");
    pointer(&app, x, y, None);
    assert_eq!(tip().get_text(), "(this folder)\n/ day1\n/ day2");
    // A click expands the group: the headings are rewritten under the pointer, and the tooltip goes with the old hint.
    click_hint(&app, &view, "Trip", true);
    assert_eq!(tip().get_text(), "", "gone when the headings are rewritten");
    let (x, y) = hint_of(&app, "Trip");
    pointer(&app, x, y, None);
    assert_eq!(tip().get_text(), "(this folder)\n/ day1\n/ day2", "and back on the new hint");
    library(&app, false);
    assert_eq!((tip().get_text().as_str(), tip().get_cy()), ("", 0.0), "gone with the Library");
    view.borrow_mut().frame(&app, None);
}

/// The floating heading: in the shoot's own group the shoot's name and the count; inside a folder of an expanded group
/// the shoot's name, then the folder's path and its own count (the main session's ruling of 27 November 2026).
///
/// FALSIFIER: in `float_words` give a folder of an expanded group its group's words and total.
#[test]
fn groups_the_floating_heading_inside_an_expanded_folder_says_its_path() {
    let app = boot(1200.0, 900.0);
    let tree = Tree::new(SHOOTS);
    let view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &view, "R", R_PHOTOS, |_| true);
    click_hint(&app, &view, "Trip", true);
    // Down into day1's tiles: its heading wholly out above the roll's upper edge.
    let snap = show(&app, &view);
    let day1 = snap.order.slices.iter().position(|x| crate::roll_headings::name_words(x) == "/ day1").unwrap();
    let y = snap.layout.heading_rect(day1).unwrap().y + 24.0 + 60.0;
    let total = TOP_PAD + snap.layout.height() + END_PAD;
    app.invoke_roll_seek(((y + TOP_PAD) / (total - f64::from(app.get_roll_view_h()))) as f32);
    show(&app, &view);
    let f = app.get_roll_float();
    assert!(app.get_roll_float_on(), "the label shows");
    assert_eq!((f.name.as_str(), f.detail.as_str()), ("Trip", "/ day1, 40 photos"));
    library(&app, false);
    view.borrow_mut().frame(&app, None);
}

/// While dates arrive (a new snapshot every tick, as while a folder's dates are being read), the hint stays live: a
/// press and a release on it 100 ms apart, with new snapshots drawn in between, expand its group; the pointer resting
/// on it through the tooltip's wait, with snapshots still arriving, keeps the tooltip.
///
/// FALSIFIER: in `place_in_year` replace the list of headings for every new snapshot (drop the in-place update): the
/// pressed hint is made again before the release (no click) and `changed heads` cuts the tooltip; or in
/// `RollView::toggle_group` resolve the row against the newest snapshot instead of the headings as drawn.
#[test]
fn groups_the_hint_stays_live_while_dates_arrive() {
    let app = boot(1200.0, 900.0);
    let tree = Tree::new(SHOOTS);
    let view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &view, "R", R_PHOTOS, |_| true);
    // One date for a photo of Walk's: the worker publishes a new snapshot, and the tick draws it.
    let mut t = 0i64;
    let mut arrive = || {
        t += 1;
        let shown = view.borrow().session.as_ref().and_then(|s| s.shown.clone()).expect("a shown snapshot");
        let key = shown.order.photos[shown.order.slices.iter().find(|x| x.name.as_ref() == "Walk").expect("Walk").ranks.start];
        view.borrow().session.as_ref().expect("a session").model.dates(vec![(key, crate::library_record::DateSlot::Known(1_700_000_000 + t), 0)]);
        let end = Instant::now() + Duration::from_secs(10);
        while show(&app, &view).revision == shown.revision {
            assert!(Instant::now() < end, "the date's snapshot never came");
            std::thread::yield_now();
        }
    };
    let (x, y) = hint_of(&app, "Trip");
    pointer(&app, x, y, None);
    pointer(&app, x, y, Some(true));
    arrive();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(100));
    arrive();
    pointer(&app, x, y, Some(false));
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        arrive();
        if view.borrow().session.as_ref().and_then(|s| s.shown.clone()).is_some_and(|s| s.order.slices.iter().any(|x| matches!(x.shape, Shape::Open { .. }))) { break; }
        assert!(Instant::now() < end, "the click was lost: the group never expanded");
    }
    // The tooltip: the pointer comes onto the hint and rests there while snapshots keep arriving.
    pointer(&app, 5.0, y, None);
    let (x, y) = hint_of(&app, "Trip");
    pointer(&app, x, y, None);
    for _ in 0..8 {
        arrive();
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(100));
        flush();
    }
    assert_eq!(app.global::<ui::Tip>().get_text(), "(this folder)\n/ day1\n/ day2", "the tooltip stays through its wait while snapshots arrive");
    library(&app, false);
    view.borrow_mut().frame(&app, None);
}

// HEADSPACE (28 November 2026): the headings' spacing, over this file's tree and with its helpers.
#[path = "headspace_tests.rs"]
mod headspace;

#[path = "roll_float_click_tests.rs"]
mod float_click;
#[path = "library_title_counts_tests.rs"]
mod title_counts;

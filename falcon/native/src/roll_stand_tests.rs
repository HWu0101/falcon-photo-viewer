//! Where the Library's roll stands and that it holds that place until the person moves it (`roll_stand.rs`, and the
//! position's block of `RollView::frame`). A child module of `roll_view_tests.rs`: its window, its generated tree and
//! its helpers; the pointer and the key are `roll_open_tests.rs`'s. Each row names the edit that makes it fail.

use super::*;
use crate::{
    library_open::ReturnPoint,
    roll_keys::Current,
    roll_stand::{self, Place, Shown, Target, POINT_SEARCHES, SEARCHES},
};
use std::cell::RefCell;

fn r() -> &'static Path {
    Path::new("R")
}
fn frame(app: &ui::MainWindow, view: &mut RollView) {
    view.frame(app, Some(r()));
    flush();
}
/// The snapshot the picture is drawn from (`None`: no frame has entered one yet).
fn shown(view: &RollView) -> Option<Arc<RollSnapshot>> {
    view.session.as_ref().and_then(|s| s.shown.clone())
}
/// Frames until the model's snapshot is another one than `revision`, and one more.
pub(super) fn next_snapshot(app: &ui::MainWindow, view: &mut RollView, revision: u64) {
    let end = Instant::now() + Duration::from_secs(20);
    while view.snapshot().unwrap().revision == revision {
        view.frame(app, Some(r()));
        assert!(Instant::now() < end, "no new snapshot");
        std::thread::yield_now();
    }
    frame(app, view);
}
/// The tree's root with `own` photos of its own (`p000000`, ...) before its shoots: the folder an ordinary list has.
struct Rooted(Arc<Tree>, usize);
impl Lister for Rooted {
    fn root(&self, path: &Path) -> RootFacts {
        self.0.root(path)
    }
    fn list(&self, path: &Path, names: &[&str], cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        let mut listing = self.0.list(path, names, cancelled)?;
        if path.components().count() == 1 {
            // A shoot's photos as the tree makes them, as the root's own.
            let mut own = Tree::new(Vec::new(), self.1, None).list(&path.join("own"), names, cancelled)?.scan.shots;
            for shot in &mut own {
                shot.jpg = Some(path.join(format!("{}.jpg", shot.name)));
            }
            listing.scan.shots = own;
        }
        Ok(listing)
    }
}
/// A view over a root with `own` photos and the tree's shoots, told the photo shown by `name` (empty: no photo).
pub(super) fn rooted(app: &ui::MainWindow, tree: &Arc<Tree>, own: usize) -> (RollView, Rc<RefCell<String>>) {
    let lister = Arc::new(Rooted(tree.clone(), own));
    let mut view = RollView::with(app, Box::new(move |root, width, size| RollModel::start(lister.clone(), root, app_walk_config(), width, size)), None);
    let name = Rc::new(RefCell::new(String::new()));
    let n = name.clone();
    view.photo_shown(Box::new(move || Some(n.borrow().clone()).filter(|n| !n.is_empty()).map(Shown::Named)));
    (view, name)
}
/// What a person sees of the roll, in the window, by the window's own values: from the title bar's lower edge to
/// the bottom bar's top edge.
fn uncovered(app: &ui::MainWindow) -> (f64, f64) {
    let bar = rect(app, "RollStage::bottombar").expect("the bottom bar");
    (f64::from(app.get_content_top()), f64::from(bar.1))
}
/// The tile of `rank` in the window: its upper and its lower edge.
fn tile_in_window(app: &ui::MainWindow, view: &RollView, rank: usize) -> (f64, f64) {
    let stage = rect(app, "MainWindow::rollstage").expect("the roll is mounted");
    let tile = shown(view).expect("a shown snapshot").layout.tile_rect(rank).expect("a tile");
    let top = f64::from(stage.1) + tile.y + TOP_PAD - view.pos(app);
    (top, top + tile.h)
}
/// The rank of the root's own photo `name` in the shown snapshot.
pub(super) fn rank_of(view: &RollView, name: &str) -> usize {
    let snap = shown(view).expect("a shown snapshot");
    let root = snap.folders.values().find(|n| n.parent.is_none()).expect("the root's record");
    let row = (0..root.record.len()).find(|&row| root.record.name(row) == name).expect("a photo of that name");
    snap.order.ranks[&PhotoKey { folder: root.ix, row: row as u32 }]
}
fn name_of(view: &RollView, rank: usize) -> String {
    let snap = shown(view).expect("a shown snapshot");
    let key = snap.order.photos[rank];
    snap.folders[&key.folder].record.name(key.row as usize).to_owned()
}
/// How far the middle of `rank`'s row is from the middle of the uncovered part.
fn off_centre(app: &ui::MainWindow, view: &RollView, rank: usize) -> f64 {
    let ((top, bottom), (from, to)) = (tile_in_window(app, view, rank), uncovered(app));
    (top + bottom) / 2.0 - (from + to) / 2.0
}
fn roll_end(app: &ui::MainWindow, view: &RollView) -> f64 {
    TOP_PAD + shown(view).unwrap().layout.height() + END_PAD - f64::from(app.get_roll_view_h())
}
/// Dates that run backwards for the slice `name`: its one re-order.
pub(super) fn re_order(app: &ui::MainWindow, view: &mut RollView, name: &str, photos: u32) {
    let snap = view.snapshot().unwrap().clone();
    let folder = snap.order.slices.iter().find(|s| s.name.as_ref() == name).unwrap().folders[0];
    view.session.as_ref().unwrap().model.dates((0..photos).map(|row| (PhotoKey { folder, row }, DateSlot::Known(1_700_000_000 - i64::from(row)), 128)).collect());
    let end = Instant::now() + Duration::from_secs(20);
    while view.snapshot().unwrap().order_builds == snap.order_builds {
        view.frame(app, Some(r()));
        assert!(Instant::now() < end, "no re-order");
        std::thread::yield_now();
    }
    frame(app, view);
}

/// THE UNCOVERED PART: Rust's own numbers for it (the roll's upper edge, and `BAR_REACH` above its lower edge) are
/// the window's: the title bar's lower edge and the bottom bar's top edge, with legacy blur and on the soft edge.
///
/// FALSIFIER: another `BAR_REACH` (roll_view.rs), or another height or place of `bottombar` (roll.slint).
#[test]
fn roll_stand_the_uncovered_part_is_from_the_title_bar_to_the_bottom_bar_in_both_looks() {
    let app = boot(1280.0, 800.0);
    library(&app, true);
    for soft in [false, true] {
        app.set_stage_under_on(soft);
        flush();
        let (stage, open) = (rect(&app, "MainWindow::rollstage").unwrap(), uncovered(&app));
        assert_eq!(f64::from(stage.1), open.0, "the roll's upper edge is the title bar's lower edge (soft edge: {soft})");
        assert!((f64::from(stage.1) + f64::from(app.get_roll_view_h()) - BAR_REACH - open.1).abs() < 0.5, "the bottom bar's top edge (soft edge: {soft})");
    }
}

/// RULE 1: a roll nobody moved stays at its top while a shoot arrives ABOVE its first tile and while a slice is
/// re-ordered; after ONE plain wheel step the first tile in view stays where it is, as before this rule.
///
/// FALSIFIERS (`roll_view.rs`, `frame`): start a session with `Target::Free` (the roll follows its first tile down
/// when the shoot above arrives: the rule before 17 November 2026); drop `|| band_y != s.band_y` from the person's
/// move (after the wheel step the re-order puts the roll back at its top).
#[test]
fn roll_stand_a_roll_nobody_moved_holds_its_top_and_one_wheel_step_ends_that() {
    let app = boot(1600.0, 1000.0);
    app.set_roll_folder_sort_method(crate::support::SortMethod::Taken.as_i32());
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 400, Some("a"));
    let mut view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &mut view, 800, false);
    assert_eq!(view.pos(&app), 0.0);
    tree.open(); // the shoot above the first tile arrives
    until(&app, &mut view, 1200, true);
    assert_eq!(view.pos(&app), 0.0, "the roll holds its top while a shoot arrives above its first tile");
    re_order(&app, &mut view, "a", 400);
    assert_eq!(view.pos(&app), 0.0, "and while a slice is re-ordered");
    wheel(&app, -700.0, i_slint_core::input::TouchPhase::Cancelled);
    frame(&app, &mut view);
    assert_eq!(view.pos(&app), 700.0);
    let held = first_in_view(&app, &mut view);
    re_order(&app, &mut view, "b", 400);
    app.window().set_size(slint::LogicalSize::new(1100.0, 1000.0));
    flush();
    let revision = view.snapshot().unwrap().revision;
    next_snapshot(&app, &mut view, revision);
    let now = held_offset(&app, &mut view, held.0);
    assert!((now - held.1).abs() < 1.0 / 128.0, "after the wheel step the first tile in view stays where it is: {now}, was {}", held.1);
    assert!(view.pos(&app) > 0.0);
    library(&app, false);
    view.frame(&app, None);
}

/// RULE 1: a press on the scroll bar ends the hold: the shoot that arrives above moves the roll with its first tile.
///
/// FALSIFIER (`roll_view.rs`, `frame`): drop `seek.is_some() ||` from the person's move AND make the wheel's check
/// `false` (the roll is put back at its top when the shoot arrives).
#[test]
fn roll_stand_a_press_on_the_scroll_bar_ends_the_hold() {
    let app = boot(1600.0, 1000.0);
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 400, Some("a"));
    let mut view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &mut view, 800, false);
    let stage = rect(&app, "MainWindow::rollstage").unwrap();
    let at = (stage.0 + stage.2 - 12.0, stage.1 + stage.3 * 0.6);
    super::open::mouse(&app, at.0, at.1, None);
    super::open::mouse(&app, at.0, at.1, Some(true));
    super::open::mouse(&app, at.0, at.1, Some(false));
    frame(&app, &mut view);
    let pos = view.pos(&app);
    assert!(pos > 100.0, "the press on the bar moved the roll: {pos}");
    let held = first_in_view(&app, &mut view);
    tree.open();
    until(&app, &mut view, 1200, true);
    let now = held_offset(&app, &mut view, held.0);
    assert!((now - held.1).abs() < 1.0 / 128.0, "the first tile in view stays where it is: {now}, was {}", held.1);
    assert!(view.pos(&app) > pos + 1000.0, "the shoot above pushed the roll down");
    library(&app, false);
    view.frame(&app, None);
}

/// RULE 1: Ctrl + wheel (the tile's size) keeps the target: after it, and after the other tile size, the roll still
/// holds its top when the shoot above arrives.
///
/// FALSIFIER (`roll_view.rs`, `frame`): drop the target at every new layout (`s.target = Target::Free` where the
/// width or the size changes): the roll follows its first tile down when the shoot arrives.
#[test]
fn roll_stand_ctrl_wheel_keeps_the_target() {
    let app = boot(1600.0, 1000.0);
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 400, Some("a"));
    let mut view = view_over(&app, &tree);
    let steps = Rc::new(Cell::new(0));
    let s = steps.clone();
    app.on_roll_size_wheel(move |_, _, _| s.set(s.get() + 1));
    library(&app, true);
    until(&app, &mut view, 800, false);
    super::open::hold(&app, slint::platform::Key::Control, true);
    wheel(&app, -120.0, i_slint_core::input::TouchPhase::Cancelled);
    super::open::hold(&app, slint::platform::Key::Control, false);
    assert_eq!((steps.get(), app.get_roll_band_y()), (1, 0.0), "Ctrl + wheel is the size's step and does not scroll");
    let revision = view.snapshot().unwrap().revision;
    app.set_roll_tile_w(app.get_roll_tile_w() + 40.0); // what the size's step does (`inspection::wire_roll_size`)
    flush();
    next_snapshot(&app, &mut view, revision);
    tree.open();
    until(&app, &mut view, 1200, true);
    assert_eq!(view.pos(&app), 0.0, "the roll still holds its top");
    library(&app, false);
    view.frame(&app, None);
}

/// RULES 2, 3 AND 4, a new roll, an ordinary list, in one look: the Library is entered with a photo shown far down a
/// long folder. The FIRST frame that has tiles stands with that photo's row centred in the uncovered part (never the
/// top first); the name is searched ONCE; near the roll's start and its end the row is kept inside the ends.
fn a_new_roll_stands_centred(soft: bool) {
    let app = boot(1280.0, 800.0);
    app.set_stage_under_on(soft);
    let tree = Tree::new(Vec::new(), 0, None); // the root's own photos are the whole roll
    let (mut view, name) = rooted(&app, &tree, 3000);
    *name.borrow_mut() = "p002000".into();
    library(&app, true);
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        view.frame(&app, Some(r()));
        if shown(&view).is_some_and(|s| !s.order.photos.is_empty()) {
            break;
        }
        assert_eq!(view.pos(&app), 0.0);
        assert!(Instant::now() < end, "no tiles");
        std::thread::yield_now();
    }
    flush();
    let rank = rank_of(&view, "p002000");
    assert!(rank >= 2000, "far down the roll");
    let off = off_centre(&app, &view, rank);
    assert!(off.abs() < 0.01, "the first frame with tiles has the photo's row centred in the uncovered part: off by {off} (soft edge: {soft})");
    assert!(view.pos(&app) > 5000.0);
    until(&app, &mut view, 3000, true);
    for _ in 0..20 {
        frame(&app, &mut view);
    }
    let off = off_centre(&app, &view, rank_of(&view, "p002000"));
    assert!(off.abs() < 0.01, "and holds it while the roll fills in: off by {off}");
    assert_eq!(SEARCHES.with(Cell::get), 1, "the name was searched once, in no frame after it was found");
    // Near the roll's start and its end the row is kept inside the roll's ends. (A parked roll shown again, its
    // photo out of view.)
    for (photo, at_end) in [("p000001", false), ("p002999", true)] {
        library(&app, false);
        frame(&app, &mut view);
        *name.borrow_mut() = photo.into();
        library(&app, true);
        frame(&app, &mut view);
        let want = if at_end { roll_end(&app, &view) } else { 0.0 };
        assert!(want == 0.0 || want > 5000.0);
        assert!((view.pos(&app) - want).abs() < 1.0 / 128.0, "{photo}: the roll stands at its end, {} for {want}", view.pos(&app));
    }
    library(&app, false);
    view.frame(&app, None);
}
/// FALSIFIERS: `roll_stand.rs`, `stand`: centre in the whole view (`at.open` as `(0.0, at.view)`: off by half the
/// bottom bar's reach); return `Some(0.0)` for a photo that is found (the top); `roll_view.rs`, `frame`: ask `stand`
/// only when `fresh` AND the frame after (the top first, then a jump); in `rank`, do not replace `Find::Name` (a
/// search at each new snapshot).
#[test]
fn roll_stand_a_new_roll_stands_with_the_photos_row_centred_at_its_first_frame_with_legacy_blur() {
    a_new_roll_stands_centred(false);
}
#[test]
fn roll_stand_a_new_roll_stands_with_the_photos_row_centred_at_its_first_frame_on_the_soft_edge() {
    a_new_roll_stands_centred(true);
}

/// RULE 3, a parked roll shown again: with its photo's tile WHOLLY uncovered it does not move by a pixel; with the
/// tile partly under the bottom bar, or out of view, the tile's row is centred. And the roll the person has not
/// moved since holds the photo where it stands (another window width).
///
/// FALSIFIERS (`roll_stand.rs`, `stand`): drop `Hold::First if s.parked => Some(at.pos)` (a wholly uncovered photo
/// is centred: the roll moves); test the whole view in `whole` (`at.view` for `at.open.1`: the tile under the bottom
/// bar is left there).
#[test]
fn roll_stand_a_parked_roll_shown_again_stays_when_its_photo_is_wholly_uncovered_and_centres_otherwise() {
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["a".into()], 40, None);
    let (mut view, name) = rooted(&app, &tree, 3000);
    *name.borrow_mut() = "p001500".into();
    library(&app, true);
    until(&app, &mut view, 3040, true);
    wheel(&app, -37.0, i_slint_core::input::TouchPhase::Cancelled);
    frame(&app, &mut view);
    let pos = view.pos(&app);
    let (from, to) = uncovered(&app);
    let snap = shown(&view).unwrap();
    let first = first_in_view(&app, &mut view).0;
    let ranks = snap.order.ranks[&first]..snap.order.ranks[&first] + 200;
    // A tile wholly uncovered that is not in the middle row, and a tile the bottom bar's top edge cuts.
    let whole = ranks.clone().find(|&rank| {
        let (top, bottom) = tile_in_window(&app, &view, rank);
        top >= from && bottom <= to && off_centre(&app, &view, rank).abs() > 60.0
    }).expect("a wholly uncovered tile off the middle");
    let cut = ranks.clone().find(|&rank| {
        let (top, bottom) = tile_in_window(&app, &view, rank);
        top < to && bottom > to
    }).expect("a tile the bottom bar's top edge cuts");
    let enter = |view: &mut RollView, photo: String| {
        library(&app, false);
        frame(&app, view);
        *name.borrow_mut() = photo;
        library(&app, true);
        frame(&app, view);
    };
    let (whole_name, cut_name) = (name_of(&view, whole), name_of(&view, cut));
    enter(&mut view, whole_name);
    assert_eq!(view.pos(&app), pos, "a wholly uncovered photo: the roll does not move");
    // Nobody moved the roll since: it holds the photo where it stands through another layout.
    let was = tile_in_window(&app, &view, whole).0;
    let photo = snap.order.photos[whole];
    app.window().set_size(slint::LogicalSize::new(1000.0, 800.0));
    flush();
    let revision = view.snapshot().unwrap().revision;
    next_snapshot(&app, &mut view, revision);
    let rank = shown(&view).unwrap().order.ranks[&photo];
    let now = tile_in_window(&app, &view, rank).0;
    assert!((now - was).abs() < 1.0 / 128.0, "the photo's tile is held where it stood: {now}, was {was}");
    app.window().set_size(slint::LogicalSize::new(1280.0, 800.0));
    flush();
    let revision = view.snapshot().unwrap().revision;
    next_snapshot(&app, &mut view, revision);
    assert!((view.pos(&app) - pos).abs() < 1.0 / 128.0, "back at the first width the roll stands as it stood");
    // Partly under the bottom bar: centred.
    assert!({ let (top, bottom) = tile_in_window(&app, &view, cut); top < to && bottom > to }, "the bar still cuts that tile");
    enter(&mut view, cut_name);
    let off = off_centre(&app, &view, cut);
    assert!(off.abs() < 0.01, "a photo partly under the bottom bar: its row is centred (off by {off})");
    // Out of view: centred.
    enter(&mut view, "p000700".into());
    let off = off_centre(&app, &view, rank_of(&view, "p000700"));
    assert!(off.abs() < 0.01, "a photo out of view: its row is centred (off by {off})");
    // No photo shown: a parked roll stays where it is.
    let pos = view.pos(&app);
    enter(&mut view, String::new());
    assert_eq!(view.pos(&app), pos, "no photo: the parked roll stays");
    library(&app, false);
    view.frame(&app, None);
}

/// RESUME IN THE LIBRARY (the owner, 5 December 2026, message 813: Resume "in library view did not scroll the library
/// to that image ... yet I see the 1st photo in the library highlighted in blue"). The Library is shown at the top of
/// a long folder, its first photo current and outlined. The person presses Resume for a photo several screens down:
/// the button's handler (`navigation.rs`, `on_resume_jump`) makes that photo current through the shared jump entry
/// (`on_sel_jump`), and that entry tells the Library after the jump (no rig builds the app's whole wiring, so the row
/// reads those two links from the handlers' source, then does what they do: the photo shown becomes that one, and
/// `roll_stand::jumped`). At the next frame the roll stands with that photo's row centred in the uncovered part and
/// the outline is on it, not on the first photo. A jump while the photo view is shown is not recorded.
///
/// FALSIFIERS: `roll_view.rs`, `frame`: set the target at the entry only (drop `|| jumped`; the code of fc4449f5:
/// the roll stays at its top with the first photo outlined); `navigation.rs`, `on_sel_jump`: drop the
/// `roll_stand::jumped` call; `roll_stand.rs`, `jumped`: record a jump with the photo view shown too.
#[test]
fn roll_stand_resume_while_the_library_is_shown_brings_the_roll_and_its_outline_to_that_photo() {
    let sources = crate::test_source::rust_sources();
    let resume = crate::test_source::block(&sources, "app.on_resume_jump(move |name| {");
    assert!(resume.contains("a.invoke_sel_jump(idx as i32)"), "the Resume button's handler jumps through the shared jump entry");
    let jump = crate::test_source::block(&sources, "let jump_to = Rc::new(move |idx, photo_click| {");
    let nav = sources.iter().find(|s| s.rel == "src/navigation.rs").unwrap();
    assert!(nav.text.contains("app.on_sel_jump(move |idx| sel_jump(idx, false))"));
    let primed = jump.find("pj_sj(idx as usize)").expect("the shared jump entry's jump");
    assert!(jump[primed..].contains("crate::roll_stand::jumped(&a)"), "after its jump the shared jump entry tells the Library");
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(Vec::new(), 0, None); // the root's own photos are the whole roll
    let (mut view, name) = rooted(&app, &tree, 3000);
    *name.borrow_mut() = "p000000".into();
    library(&app, true);
    until(&app, &mut view, 3000, true);
    assert_eq!(view.pos(&app), 0.0, "the Library stands at its top");
    assert_eq!(view.outlined_rank(), Some(0), "the first photo has the outline");
    // Resume for p002000: the current photo is that one (the photo shown, as the Library reads it) and the jump entry
    // tells the Library.
    *name.borrow_mut() = "p002000".into();
    roll_stand::jumped(&app);
    frame(&app, &mut view);
    let rank = rank_of(&view, "p002000");
    assert!(rank >= 2000, "far down the roll");
    let ((top, bottom), (from, to)) = (tile_in_window(&app, &view, rank), uncovered(&app));
    assert!(top >= from && bottom <= to, "the photo's tile is in view: {top}..{bottom} in {from}..{to}");
    let off = off_centre(&app, &view, rank);
    assert!(off.abs() < 0.01, "its row is centred in the uncovered part, as at an entry: off by {off}");
    assert_eq!(view.outlined_rank(), Some(rank), "the outline is on the resumed photo, not on the first");
    // The photo view shown: a jump is not recorded (the Library is told the photo when it is entered).
    library(&app, false);
    frame(&app, &mut view);
    roll_stand::jumped(&app);
    assert!(!roll_stand::take_jump(), "a jump with the photo view shown is not recorded");
    view.frame(&app, None);
}

/// RESUME OVER THE WHOLE LIST (FINDINGS-165 1, 5 December 2026). A Timeline of 5000 photos (one shoot) in the Library;
/// the photo view's list is the one the Library opened around photo 4900, a stretch of `WINDOW_TARGET` (4000) ranks,
/// so the saved photo, `p000100` of the shoot, is not in it. The persisted Resume button's handler (`navigation.rs`,
/// `on_resume_jump`) misses it in the installed list and asks the Library's whole order (`library_open::resume_far`,
/// read from its source, then called here as it calls it: the offer's folder and name, the installed ids, the press);
/// the window prepared around it lands the far way (`folder_opening.rs`, the overview landing: `far_landing`, then
/// `roll_stand::jumped`, read from its source and done here as it does it), each tick asking first whether the person
/// moved since the press (`check_resume`, as `library_bridge::poll_opening` does; here they do not, so it lands; a
/// move is the row `a_pending_far_resume_yields_to_a_later_jump`). With the Library shown: the current photo is that
/// photo (its folder and name), the roll stands with its row centred and the outline on it. With the photo view shown:
/// the same photo becomes current and no Library jump is recorded.
///
/// FALSIFIERS (run `libfix-red`, 5 December 2026, together, red): `OpenSession::resume_jump` answering `None` without
/// arming anything (the handler returned on the miss: nothing happens); `far_landing` refusing Resume's window (`None`:
/// the landing cancels it); the landing's `roll_stand::jumped` taken out: "the far landing takes Resume's window and
/// brings the shown Library to its photo" (the source read comes first).
#[test]
fn roll_stand_resume_reaches_a_photo_outside_the_installed_timeline_stretch() {
    use crate::{identity::{ListFolders, ReviewKey, ShotId, ShotIndex}, library_open::{self, OpenSession, ReadyWindow}};
    use std::cell::Cell;
    let sources = crate::test_source::rust_sources();
    let resume = crate::test_source::block(&sources, "app.on_resume_jump(move |name| {");
    assert!(resume.contains("library_open::resume_far(folder, name.as_str(), &ids, press)"),
        "on a miss in the installed list the Resume button asks the Library's whole order");
    let landing = crate::test_source::block(&sources, "fn scan_results(");
    assert!(landing.contains(".far_landing(&ready)") && landing.contains("if resumed { crate::roll_stand::jumped(app); }"),
        "the far landing takes Resume's window and brings the shown Library to its photo");

    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["a".into()], 5000, None);
    let mut view = view_over(&app, &tree);
    library(&app, true);
    app.set_roll_timeline(true);
    let timeline = crate::roll_model::Cut::Timeline(crate::roll_model::TimelineLevel::AllPhotos);
    let end = Instant::now() + Duration::from_secs(60);
    let snap = loop {
        view.frame(&app, Some(r()));
        if let Some(s) = shown(&view).filter(|s| s.cut == timeline && s.order.photos.len() == 5000 && s.progress == Progress::Finished) {
            break s;
        }
        assert!(Instant::now() < end, "the Timeline never showed its 5000 photos");
        std::thread::yield_now();
    };
    flush();
    let node = snap.folders.values().find(|n| n.path.ends_with("a")).expect("the shoot's folder");
    let folder = node.record.folder;
    let saved = PhotoKey { folder: node.ix, row: node.record.named_row("p000100").expect("the saved photo") };
    let saved_rank = snap.order.ranks[&saved];

    let open = Rc::new(RefCell::new(OpenSession::for_counter_test()));
    library_open::bind(&open);
    let current: Rc<Cell<Option<ShotId>>> = Rc::new(Cell::new(None));
    let now = current.clone();
    view.photo_shown(Box::new(move || Some(Shown::Library(now.get().and_then(library_open::return_point)))));
    // The navigation stamp: the person does not move in this row.
    let stamp = (0, Instant::now());
    let wait = |at: Option<PhotoKey>| -> ReadyWindow {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            open.borrow_mut().check_resume(at, stamp);
            if let Some(ready) = open.borrow_mut().poll(at) { return ready; }
            assert!(Instant::now() < end, "the list never landed");
            std::thread::yield_now();
        }
    };
    // The landing as `folder_opening.rs` makes it: the list, its ids and the Library context together; the photo at
    // `start` current.
    let land = |ready: ReadyWindow| -> (Arc<Vec<crate::Shot>>, Arc<ShotIndex>) {
        let ids = Arc::new(ShotIndex::first(ready.prepared.keys.len()).owned_each(ready.prepared.owners.clone()));
        assert!(open.borrow_mut().accepted(&ready, &ids));
        current.set(ids.id_at(ready.start));
        let shots = Arc::new(ready.prepared.shots);
        library_open::install_context(true, shots.clone(), ids.clone());
        (shots, ids)
    };
    // The photo view's list around photo 4900 (the person browsed there), then the Resume button.
    let resume = |view: &mut RollView, library_shown: bool| -> ReadyWindow {
        open.borrow_mut().open_at_rank(snap.clone(), 4900).unwrap();
        let (shots, ids) = land(wait(None));
        let range = open.borrow().position(open.borrow().photo(current.get().unwrap()).unwrap()).unwrap();
        assert_eq!(range.rank, 4900);
        assert!(crate::support::resume_index_in(&shots, &ListFolders::One(folder), &ReviewKey::new(folder, "p000100")).is_none(),
            "the saved photo is outside the installed stretch: the handler misses it there");
        if library_shown {
            roll_stand::jumped(&app);
            frame(&app, view);
            assert_eq!(view.outlined_rank(), Some(4900), "the Library first stands at the far photo");
        }
        let far_at = open.borrow().photo(current.get().unwrap());
        assert_eq!(library_open::resume_far(folder, "p000100", &ids, (current.get(), stamp)), None, "not installed: the far way");
        assert!(open.borrow().overview_waiting(), "the list is being brought to the saved photo");
        let mut ready = wait(far_at);
        assert!(ready.overview, "the far landing");
        let file = std::env::temp_dir().join(format!("falcon-resume-roll-{}.jpg", std::process::id()));
        std::fs::write(&file, b"generated landing fixture").unwrap();
        let original_path = ready.prepared.shots[ready.start].jpg.replace(file.clone());
        let landing = open.borrow().far_landing(&ready);
        ready.prepared.shots[ready.start].jpg = original_path;
        std::fs::remove_file(file).unwrap();
        assert_eq!(landing, Some(true), "Resume's window lands, as Resume's");
        ready
    };
    let check_identity = |ready: &ReadyWindow| {
        let shot = &ready.prepared.shots[ready.start];
        assert_eq!((ready.prepared.keys[ready.start], ready.prepared.owners[ready.start], shot.name.as_str()),
            (saved, folder, "p000100"), "the landed current photo is the saved one, by its folder and name");
    };

    // The Library shown.
    let ready = resume(&mut view, true);
    check_identity(&ready);
    land(ready);
    roll_stand::jumped(&app); // the far landing's, for Resume's window
    frame(&app, &mut view);
    assert_eq!(view.outlined_rank(), Some(saved_rank), "the outline is on the saved photo");
    let ((top, bottom), (from, to)) = (tile_in_window(&app, &view, saved_rank), uncovered(&app));
    assert!(top >= from && bottom <= to, "the saved photo's tile is in view: {top}..{bottom} in {from}..{to}");
    let off = off_centre(&app, &view, saved_rank);
    assert!(off.abs() < 0.01, "its row is centred in the uncovered part: off by {off}");

    // The photo view shown: the same photo becomes current; no Library jump is recorded.
    library(&app, false);
    view.frame(&app, None);
    let ready = resume(&mut view, false);
    check_identity(&ready);
    land(ready);
    assert_eq!(open.borrow().photo(current.get().unwrap()), Some(saved), "the photo view shows the saved photo");
    roll_stand::jumped(&app);
    assert!(!roll_stand::take_jump(), "with the photo view shown no Library jump is recorded");
    library_open::install_context(false, Default::default(), Default::default());
}

/// A finished roll over three shoots, for the rows that need a snapshot and a photo's key before another roll starts.
fn finished(app: &ui::MainWindow, per: usize) -> (Arc<RollSnapshot>, RollView) {
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], per, None);
    let mut view = view_over(app, &tree);
    library(app, true);
    until(app, &mut view, 3 * per, true);
    (view.snapshot().unwrap().clone(), view)
}
pub(super) fn key_in(snap: &RollSnapshot, slice: &str, row: u32) -> PhotoKey {
    PhotoKey { folder: snap.order.slices.iter().find(|s| s.name.as_ref() == slice).unwrap().folders[0], row }
}

/// RULES 2, 3 AND 4, a Library list's photo whose folder arrives late: the roll shows what it has from its top, and
/// goes to the photo ONCE, in the frame that has its tile; not when the person moved the roll first.
///
/// FALSIFIERS (`roll_stand.rs`, `stand`): for a photo not found yet return `None` for a new roll (the roll follows
/// its first tile, and here stays at the top by chance: then drop the `Hold::First` test, so a late photo frees the
/// target: never centred); `roll_view.rs`: drop the person's move (the roll jumps to the photo after the wheel step).
#[test]
fn roll_stand_a_photo_whose_folder_arrives_late_is_gone_to_once_unless_the_person_moved_the_roll() {
    let app = boot(1280.0, 800.0);
    let (first, mut old) = finished(&app, 400);
    let photo = key_in(&first, "c", 250);
    library(&app, false);
    old.frame(&app, None);
    drop(old);
    for moved in [false, true] {
        let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 400, Some("c"));
        let mut view = view_over(&app, &tree);
        let point = first.clone();
        view.photo_shown(Box::new(move || Some(Shown::Library(Some(ReturnPoint { snapshot: point.clone(), photo, rank: 3 })))));
        library(&app, true);
        until(&app, &mut view, 800, false);
        assert_eq!(view.pos(&app), 0.0, "the top first: the photo's folder has not arrived");
        if moved {
            wheel(&app, -50.0, i_slint_core::input::TouchPhase::Cancelled);
            frame(&app, &mut view);
            assert_eq!(view.pos(&app), 50.0);
        }
        tree.open();
        let end = Instant::now() + Duration::from_secs(60);
        let rank = loop {
            view.frame(&app, Some(r()));
            if let Some(rank) = shown(&view).and_then(|s| s.order.ranks.get(&photo).copied()) {
                break rank;
            }
            assert_eq!(view.pos(&app), if moved { 50.0 } else { 0.0 });
            assert!(Instant::now() < end, "the held shoot never arrived");
            std::thread::yield_now();
        };
        flush();
        if moved {
            assert_eq!(view.pos(&app), 50.0, "the person moved the roll first: it is not taken to the photo");
        } else {
            let off = off_centre(&app, &view, rank);
            assert!(off.abs() < 0.01, "the frame that has the photo's tile stands at it: off by {off}");
        }
        until(&app, &mut view, 1200, true);
        for _ in 0..10 {
            frame(&app, &mut view);
        }
        if moved {
            assert_eq!(view.pos(&app), 50.0);
        } else {
            let off = off_centre(&app, &view, shown(&view).unwrap().order.ranks[&photo]);
            assert!(off.abs() < 0.01, "and holds it: off by {off}");
        }
        library(&app, false);
        view.frame(&app, None);
    }
}

/// RULE 4, the pure part: a Library list's photo is found by the return point's RANK when its snapshot is the one
/// shown (the same `Arc`), by its KEY in the roll's own order when it is another; no return point: a new roll has the
/// top, a parked one keeps its target; an ordinary list's photo by its name, searched once, also when there is no
/// photo of that name.
///
/// FALSIFIERS (`roll_stand.rs`): in `rank`, drop the `Arc::ptr_eq` test (the key's tile, not the rank's) or always
/// use `point.rank` (another snapshot: a wrong tile); in `entered`, give `Some(Target::Top)` for a parked roll; in
/// `rank`, leave `Find::Name` when no row has the name (a search at every call).
#[test]
fn roll_stand_a_photo_is_found_by_the_return_points_rank_or_its_key_or_its_name_once() {
    let app = boot(1280.0, 800.0);
    let (snap, mut view) = finished(&app, 400);
    let view_h = f64::from(app.get_roll_view_h());
    let at = Place { pos: 0.0, view: view_h, total: TOP_PAD + snap.layout.height() + END_PAD, open: (0.0, view_h - BAR_REACH) };
    let centred = |snap: &RollSnapshot, rank: usize| {
        let tile = snap.layout.tile_rect(rank).unwrap();
        tile.y + TOP_PAD + tile.h / 2.0 - (view_h - BAR_REACH) / 2.0
    };
    let photo = key_in(&snap, "c", 100);
    let (own, other) = (snap.order.ranks[&photo], 300);
    assert!(centred(&snap, own) - centred(&snap, other) > 500.0, "two rows far apart");
    let point = |rank| Shown::Library(Some(ReturnPoint { snapshot: snap.clone(), photo, rank }));
    // The return point's snapshot is the shown one: its rank.
    let mut target = roll_stand::entered(Some(point(other)), false).unwrap();
    assert_eq!(target.stand(&snap, at), Some(centred(&snap, other)), "the return point's rank in its own snapshot");
    // Another snapshot (another width): the key, in the roll's own order.
    app.window().set_size(slint::LogicalSize::new(1000.0, 800.0));
    flush();
    next_snapshot(&app, &mut view, snap.revision);
    let newer = view.snapshot().unwrap().clone();
    assert!(!Arc::ptr_eq(&newer, &snap));
    let at2 = Place { total: TOP_PAD + newer.layout.height() + END_PAD, ..at };
    let mut target = roll_stand::entered(Some(point(other)), false).unwrap();
    assert_eq!(target.stand(&newer, at2), Some(centred(&newer, newer.order.ranks[&photo])), "the key in another snapshot");
    // No return point.
    assert!(matches!(roll_stand::entered(Some(Shown::Library(None)), false), Some(Target::Top)), "a new roll: the top");
    assert!(roll_stand::entered(Some(Shown::Library(None)), true).is_none(), "a parked roll keeps what it has");
    assert!(matches!(roll_stand::entered(None, false), Some(Target::Top)) && roll_stand::entered(None, true).is_none(), "no photo shown");
    // A name no photo of the roll's own folder has: one search, the top for a new roll, the place kept for a parked one.
    for parked in [false, true] {
        SEARCHES.with(|n| n.set(0));
        let mut target = roll_stand::entered(Some(Shown::Named("nobody".into())), parked).unwrap();
        let here = Place { pos: 444.0, ..at2 };
        for _ in 0..5 {
            assert_eq!(target.stand(&newer, here), (!parked).then_some(0.0));
        }
        assert_eq!(SEARCHES.with(Cell::get), 1, "one pass over the folder's rows, not one a call");
    }
    library(&app, false);
    view.frame(&app, None);
}

/// RULE 5, a FOLDER dropped while the Library is shown: the Library stays shown; the roll of that folder is at its
/// top and holds it while it fills in, for another folder (a new roll) and for the roll's own folder dropped again.
///
/// FALSIFIERS: `roll_stand.rs`, `drop_resolved`: show the photo view for a folder too (the Library is left); drop the
/// `TOP` line (the own folder's roll stays where the person left it); `roll_view.rs`, `frame`: start a session with
/// `Target::Free` (the new roll follows its first tile down when the shoot above arrives).
#[test]
fn roll_stand_a_folder_dropped_on_the_library_stays_in_the_library_and_its_roll_has_the_top() {
    let app = boot(1600.0, 1000.0);
    let weak = app.as_weak();
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 400, Some("a"));
    let mut view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &mut view, 800, false);
    wheel(&app, -300.0, i_slint_core::input::TouchPhase::Cancelled);
    frame(&app, &mut view);
    assert_eq!(view.pos(&app), 300.0);
    // The roll's own folder dropped again: the top, at once, and held.
    roll_stand::dropped(&weak, r());
    roll_stand::drop_resolved(&weak, r(), r(), false);
    flush();
    assert_eq!(mounted(&app), 1, "the Library stays shown");
    frame(&app, &mut view);
    assert_eq!(view.pos(&app), 0.0, "the own folder dropped again: the top");
    // Another folder: the old roll is not moved while the open is on its way; the new roll has the top and holds it.
    wheel(&app, -300.0, i_slint_core::input::TouchPhase::Cancelled);
    frame(&app, &mut view);
    roll_stand::dropped(&weak, Path::new("Q"));
    roll_stand::drop_resolved(&weak, Path::new("Q"), Path::new("Q"), false);
    frame(&app, &mut view);
    assert_eq!((view.pos(&app), mounted(&app)), (300.0, 1), "the roll on screen stays until the dropped folder's list lands");
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        view.frame(&app, Some(Path::new("Q")));
        assert_eq!(view.pos(&app), 0.0, "the dropped folder's roll is at its top");
        if view.snapshot().is_some_and(|s| s.order.photos.len() == 800) {
            break;
        }
        assert!(Instant::now() < end);
        std::thread::yield_now();
    }
    tree.open();
    loop {
        view.frame(&app, Some(Path::new("Q")));
        assert_eq!(view.pos(&app), 0.0, "and holds it while it fills in");
        if view.snapshot().is_some_and(|s| s.order.photos.len() == 1200 && s.progress == Progress::Finished) {
            break;
        }
        assert!(Instant::now() < end);
        std::thread::yield_now();
    }
    assert_eq!(view.folder().as_deref(), Some(Path::new("Q")));
    library(&app, false);
    view.frame(&app, None);
}

/// RULE 5, a photo FILE dropped while the Library is shown: the photo view is shown when the app takes the open.
/// And anything dropped while the photo view is shown, or with nothing open, is not this module's: nothing is remembered, the view is the one it was, no roll is sent to its top; a remembered drop is
/// spent by the next open the app resolves, whichever it is.
///
/// FALSIFIERS: `roll_stand.rs`: in `drop_resolved`, drop the `photo-view` line (the Library stays shown for a file);
/// in `dropped`, remember the path whatever is shown (a file dropped in the photo view... is still in the photo
/// view, so: a folder dropped there sends the roll of that folder to its top at the next entry: the last block
/// reds); drop `dropped == path` (another open spends the drop as its own).
#[test]
fn roll_stand_a_file_dropped_on_the_library_shows_the_photo_view_and_other_drops_are_as_before() {
    let app = boot(1280.0, 800.0);
    let weak = app.as_weak();
    let (file, dir) = (Path::new("R/a/p000007.jpg"), Path::new("R/a"));
    library(&app, true);
    roll_stand::dropped(&weak, file);
    flush();
    assert_eq!(mounted(&app), 1, "the Library is shown until the app takes the open");
    roll_stand::drop_resolved(&weak, file, dir, true);
    flush();
    assert_eq!((mounted(&app), app.get_library_view()), (0, false), "a file: the photo view is shown");
    // Another open resolved after a drop (the drop was superseded): nothing, and the drop is spent.
    library(&app, true);
    roll_stand::dropped(&weak, file);
    roll_stand::drop_resolved(&weak, Path::new("R/other.jpg"), Path::new("R"), true);
    roll_stand::drop_resolved(&weak, file, dir, true);
    flush();
    assert_eq!(mounted(&app), 1, "an open that is not the drop's changes nothing, and spends the drop");
    // The photo view shown, with a folder open or nothing open: nothing of this runs.
    library(&app, false);
    for empty in [false, true] {
        app.set_empty_state(empty);
        flush();
        let before = (app.get_library_view(), app.get_empty_state(), mounted(&app));
        for is_file in [true, false] {
            roll_stand::dropped(&weak, r());
            roll_stand::drop_resolved(&weak, r(), r(), is_file);
            flush();
            assert_eq!((app.get_library_view(), app.get_empty_state(), mounted(&app)), before);
            assert!(!roll_stand::take_top(r()), "no roll is sent to its top (nothing open: {empty}, a file: {is_file})");
        }
    }
}

/// A WHEEL STEP IS NOT UNDONE BY A SNAPSHOT THAT ARRIVES IN THE SAME FRAME. Found 17 November 2026: while a folder is
/// still being read most frames enter a new snapshot, and each put the roll back where the frame BEFORE had left it,
/// so the wheel did nothing until the read ended. The person's step comes first: the first tile in view after the
/// step is the one that stays. Here a new snapshot is made ready with no frame entering it (a re-order of the LAST
/// slice, far under the view), then one wheel step, then ONE frame: it enters the new snapshot and has the step.
///
/// FALSIFIER (`roll_view.rs`, `frame`): take the `if stepped { .. }` block away (the anchor of the frame before wins:
/// the roll is back at its top after the frame that entered the new snapshot).
#[test]
fn roll_stand_a_wheel_step_is_not_undone_by_a_snapshot_of_the_same_frame() {
    let app = boot(1600.0, 1000.0);
    app.set_roll_folder_sort_method(crate::support::SortMethod::Taken.as_i32());
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 400, None);
    let mut view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &mut view, 1200, true);
    assert_eq!(view.pos(&app), 0.0);
    let snap = view.snapshot().unwrap().clone();
    let folder = snap.order.slices.iter().find(|s| s.name.as_ref() == "c").unwrap().folders[0];
    view.session.as_ref().unwrap().model.dates((0..400).map(|row| (PhotoKey { folder, row }, DateSlot::Known(1_700_000_000 - i64::from(row)), 128)).collect());
    // The model's worker makes the re-ordered snapshot; the view has not entered it (no frame runs here).
    let end = Instant::now() + Duration::from_secs(20);
    while view.snapshot().unwrap().order_builds == snap.order_builds {
        assert!(Instant::now() < end, "no re-order");
        std::thread::yield_now();
    }
    let before = shown(&view).unwrap();
    wheel(&app, -700.0, i_slint_core::input::TouchPhase::Cancelled);
    frame(&app, &mut view);
    assert!(!Arc::ptr_eq(&before, &shown(&view).unwrap()), "precondition: that frame entered the new snapshot");
    assert!((view.pos(&app) - 700.0).abs() < 1.0 / 128.0, "the wheel step is kept through the new snapshot of its own frame: {}", view.pos(&app));
    // And the next step in a frame with no new snapshot moves as it always did.
    wheel(&app, -300.0, i_slint_core::input::TouchPhase::Cancelled);
    frame(&app, &mut view);
    assert!((view.pos(&app) - 1000.0).abs() < 1.0 / 128.0, "{}", view.pos(&app));
    library(&app, false);
    view.frame(&app, None);
}

// ---- A return point from a roll that was ended and started anew (Codex's review P11-R2) ----

/// `R` holds the shoots a, b, c and no photos of its own; `R/c` holds photos and the shoots u, v, w, x, y, z; every
/// other folder holds photos (the inner tree's `per` each; its held shoot is listed only after `Tree::open`). A roll
/// rooted at `R/c` numbers its folders from `R/c`, so a key of a roll rooted at `R` names another folder there.
struct Nested(Arc<Tree>);
impl Lister for Nested {
    fn root(&self, path: &Path) -> RootFacts {
        self.0.root(path)
    }
    fn list(&self, path: &Path, names: &[&str], cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        let mut listing = self.0.list(path, names, cancelled)?;
        let shoots: &[&str] = if path == Path::new("R") {
            &["a", "b", "c"]
        } else if path == Path::new("R/c") {
            &["u", "v", "w", "x", "y", "z"]
        } else {
            &[]
        };
        listing.subdirs = shoots.iter().map(|&n| SubDir { name: n.into(), link: false, attrs: 0, st_flags: 0, dev: None }).collect();
        Ok(listing)
    }
}
fn nested_view(app: &ui::MainWindow, tree: &Arc<Tree>) -> RollView {
    let lister = Arc::new(Nested(tree.clone()));
    RollView::with(app, Box::new(move |root, width, size| RollModel::start(lister.clone(), root, app_walk_config(), width, size)), None)
}
/// Frames of the roll of `root` until it holds `photos` photos (and its walk has finished, with `finished`).
fn until_at(app: &ui::MainWindow, view: &mut RollView, root: &Path, photos: usize, finished: bool) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        view.frame(app, Some(root));
        if view.snapshot().is_some_and(|s| s.order.photos.len() == photos && (!finished || s.progress == Progress::Finished)) {
            view.frame(app, Some(root));
            flush();
            return;
        }
        assert!(Instant::now() < end, "the roll never reached {photos} photos");
        std::thread::yield_now();
    }
}
/// The finished snapshot of the roll of `root` over a `Nested` tree with `per` photos a folder (`photos` in all);
/// the roll is ended after it.
fn nested_snapshot(app: &ui::MainWindow, root: &str, per: usize, photos: usize) -> Arc<RollSnapshot> {
    let tree = Tree::new(Vec::new(), per, None);
    let mut view = nested_view(app, &tree);
    library(app, true);
    until_at(app, &mut view, Path::new(root), photos, true);
    let snap = view.snapshot().unwrap().clone();
    library(app, false);
    view.frame(app, None);
    snap
}
/// The key of row `row` of the folder at `path` in `snap`.
fn key_at(snap: &RollSnapshot, path: &str, row: u32) -> PhotoKey {
    let node = snap.folders.values().find(|n| *n.path == Path::new(path)).expect("a folder at that path");
    PhotoKey { folder: node.ix, row }
}
/// The roll's place for `snap` at its top, and where the roll stands with `rank`'s row centred.
fn place_for(app: &ui::MainWindow, snap: &RollSnapshot) -> Place {
    let view_h = f64::from(app.get_roll_view_h());
    Place { pos: 0.0, view: view_h, total: TOP_PAD + snap.layout.height() + END_PAD, open: (0.0, view_h - BAR_REACH) }
}
fn centred_in(snap: &RollSnapshot, at: Place, rank: usize) -> f64 {
    let tile = snap.layout.tile_rect(rank).unwrap();
    (tile.y + TOP_PAD + tile.h / 2.0 - (at.open.0 + at.open.1) / 2.0).clamp(0.0, (at.total - at.view).max(0.0))
}
/// The return point of `photo` in `snap`, as the opening engine gives it.
fn point_in(snap: &Arc<RollSnapshot>, photo: PhotoKey) -> Shown {
    Shown::Library(Some(ReturnPoint { snapshot: snap.clone(), photo, rank: snap.order.ranks[&photo] }))
}

/// A RETURN POINT FROM A ROLL STARTED ANEW (the roll ended and started again while the photo is showing; here
/// the new roll even has another top folder, `R/c` instead of `R`): the roll stands at THE SAME PHOTO, found by its
/// folder's path and its name, and the outline is on it. Twice: the old key's numbers name ANOTHER photo in the new
/// roll, and they name NOTHING there (resolved, not missing).
///
/// FALSIFIERS (`roll_stand.rs`, `rank`): today's code (BASE: the old key looked up in the new roll: another photo's
/// tile, the outline on that photo; or no tile: the top); step 4 dropped (a key not proved taken as missing: the top).
#[test]
fn roll_stand_a_return_point_from_a_roll_started_anew_finds_its_photo_by_folder_path_and_name() {
    let app = boot(1280.0, 800.0);
    let per = 200;
    let old = nested_snapshot(&app, "R", per, 9 * per);
    let new = nested_snapshot(&app, "R/c", per, 7 * per);
    let at = place_for(&app, &new);
    for (folder, another) in [("R/c", true), ("R/c/z", false)] {
        let photo = key_at(&old, folder, 150);
        let named = new.folders.get(&photo.folder);
        if another {
            assert!(named.is_some_and(|n| *n.path != Path::new(folder) && n.record.len() > 150), "the old numbers name another photo in the new roll");
        } else {
            assert!(named.is_none(), "the old numbers name nothing in the new roll");
        }
        let same = key_at(&new, folder, 150);
        let rank = new.order.ranks[&same];
        assert!(rank > 0 && new.order.ranks.get(&photo) != Some(&rank));
        let mut target = roll_stand::entered(Some(point_in(&old, photo)), false).unwrap();
        let mut current = Current::aimed(&target);
        assert_eq!(target.stand(&new, at), Some(centred_in(&new, at, rank)), "{folder}: the roll stands at the same photo");
        assert_eq!(target.photo(), Some(Some(same)), "{folder}: the target is the roll's own key of the same photo");
        current.follow(&target, None, &new);
        assert_eq!(current.photo(&new), Some(same), "{folder}: the outline is on the photo the roll stands at");
    }
}

/// A NEW ROLL THAT DOES NOT HOLD THE PHOTO (rooted at `R/a`; the photo was in `R/c`): missing, and the roll does
/// what it does for a missing photo: a new roll its top, a parked one stays; the outline goes to the first photo;
/// one pass over the snapshot's folders, none after.
///
/// FALSIFIERS (`roll_stand.rs`): today's code (BASE: the old key is kept and the outline waits for it for ever);
/// in step 4, leave the point unresolved when the path is not found after the walk's end (a pass at every call).
#[test]
fn roll_stand_a_return_point_whose_photo_the_new_roll_does_not_hold_is_missing() {
    let app = boot(1280.0, 800.0);
    let per = 200;
    let old = nested_snapshot(&app, "R", per, 9 * per);
    let new = nested_snapshot(&app, "R/a", per, per);
    let photo = key_at(&old, "R/c", 150);
    for parked in [false, true] {
        POINT_SEARCHES.with(|n| n.set(0));
        let mut target = roll_stand::entered(Some(point_in(&old, photo)), parked).unwrap();
        let mut current = Current::aimed(&target);
        let here = Place { pos: 444.0, ..place_for(&app, &new) };
        for _ in 0..5 {
            assert_eq!(target.stand(&new, here), (!parked).then_some(0.0), "the roll's way with a missing photo");
        }
        assert_eq!(target.photo(), None, "missing: no photo for the outline");
        assert_eq!(POINT_SEARCHES.with(Cell::get), 1, "one pass over the folders, not one a call");
        current.follow(&target, None, &new);
        assert_eq!(current, Current::Photo(new.order.photos[0]), "the outline goes to the first photo");
    }
}

/// THE COMMON CASE, a NEWER SNAPSHOT OF THE SAME WALK (another width): the return point's key is PROVED (same
/// folder number, same path, same row, same name) and used, with no pass over the folders or a folder's photos.
///
/// FALSIFIER (`roll_stand.rs`, `same_photo`): drop step 3 (the proof), so every return point is searched.
#[test]
fn roll_stand_a_return_point_from_a_newer_snapshot_of_the_same_walk_is_proved_without_a_search() {
    let app = boot(1280.0, 800.0);
    let (snap, mut view) = finished(&app, 400);
    let photo = key_in(&snap, "c", 100);
    app.window().set_size(slint::LogicalSize::new(1000.0, 800.0));
    flush();
    next_snapshot(&app, &mut view, snap.revision);
    let newer = view.snapshot().unwrap().clone();
    assert!(!Arc::ptr_eq(&newer, &snap));
    let at = place_for(&app, &newer);
    POINT_SEARCHES.with(|n| n.set(0));
    let mut target = roll_stand::entered(Some(point_in(&snap, photo)), false).unwrap();
    assert_eq!(target.stand(&newer, at), Some(centred_in(&newer, at, newer.order.ranks[&photo])), "the proved key");
    assert_eq!(target.photo(), Some(Some(photo)));
    assert_eq!(POINT_SEARCHES.with(Cell::get), 0, "no pass over folders or photos in the common case");
    library(&app, false);
    view.frame(&app, None);
}

/// THE PHOTO'S FOLDER ARRIVES LATER IN THE NEW WALK (`R/c/u`, held; the old key's numbers name a photo of a folder
/// that has arrived): while the walk runs the target waits (the roll at its top, NO outline: not on the photo the
/// old numbers name), and when the folder arrives the roll stands at the photo and the outline is on it.
///
/// FALSIFIERS (`roll_stand.rs`): in step 4, take a path not found as missing while the walk runs (the roll stays
/// at its top, the outline on the first photo); in `Target::photo`, answer the point's own key for a point (the
/// outline on the photo the old numbers name).
#[test]
fn roll_stand_a_return_point_whose_folder_arrives_late_in_the_new_walk_is_found_then() {
    let app = boot(1280.0, 800.0);
    let per = 200;
    let old = nested_snapshot(&app, "R", per, 9 * per);
    let photo = key_at(&old, "R/c/u", 150);
    let root = Path::new("R/c");
    let tree = Tree::new(Vec::new(), per, Some("u"));
    let mut view = nested_view(&app, &tree);
    let point = old.clone();
    view.photo_shown(Box::new(move || Some(point_in(&point, photo))));
    library(&app, true);
    until_at(&app, &mut view, root, 6 * per, false);
    for _ in 0..5 {
        view.frame(&app, Some(root));
    }
    flush();
    let snap = shown(&view).unwrap();
    assert!(snap.folders.get(&photo.folder).is_some_and(|n| *n.path != Path::new("R/c/u") && n.record.len() > 150), "the old numbers name a photo that has arrived");
    assert_eq!(view.pos(&app), 0.0, "the top while the photo's folder has not arrived");
    let current = view.session.as_ref().unwrap().current;
    assert_eq!(current.photo(&snap), None, "no outline yet ({current:?}), not on the photo the old numbers name");
    tree.open();
    until_at(&app, &mut view, root, 7 * per, true);
    for _ in 0..5 {
        view.frame(&app, Some(root));
    }
    flush();
    let snap = shown(&view).unwrap();
    let same = key_at(&snap, "R/c/u", 150);
    let off = off_centre(&app, &view, snap.order.ranks[&same]);
    assert!(off.abs() < 0.01, "the roll stands at the photo once its folder arrived: off by {off}");
    assert_eq!(view.session.as_ref().unwrap().current.photo(&snap), Some(same), "the outline is on it");
    library(&app, false);
    view.frame(&app, None);
}

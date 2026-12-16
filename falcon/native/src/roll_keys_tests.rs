//! The Library's current photo and its keys (`roll_keys.rs`; register LB30 A): which photo carries the outline, where
//! each key takes it, Enter through the click's own path, the pass's flag, the roll moved just enough, and the gate in
//! the key ladder. A child module of `roll_view_tests.rs`: its window, its generated tree and its helpers; the pointer,
//! the key and the recording engine are `roll_open_tests.rs`'s. Each row names the edit that makes it fail.

use super::*;
use super::open::{click, hold, in_window, shown, wired};
use crate::{
    library_open::ReturnPoint,
    roll_keys::{self, Current},
    roll_layout::Arrow,
    roll_stand::Shown,
};
use slint::platform::Key;
use std::cell::RefCell;

type View = Rc<RefCell<RollView>>;

fn r() -> Option<&'static Path> {
    Some(Path::new("R"))
}
fn frame(app: &ui::MainWindow, view: &View) {
    view.borrow_mut().frame(app, r());
    flush();
}
/// One plain key, pressed and let go, through the window (the key ladder, then `roll-key`).
fn press(app: &ui::MainWindow, key: Key) {
    hold(app, key, true);
    hold(app, key, false);
    flush();
}
/// The outlined tile's rank in the shown snapshot.
fn current(view: &RollView) -> Option<usize> {
    let s = view.session.as_ref()?;
    s.current.rank(s.shown.as_ref()?)
}
fn photo(view: &View) -> Option<PhotoKey> {
    let v = view.borrow();
    let s = v.session.as_ref()?;
    s.current.photo(s.shown.as_ref()?)
}
/// Puts the outline on `photo` (as a key would have left it).
fn put(view: &View, photo: PhotoKey) {
    view.borrow_mut().session.as_mut().expect("a session").current = Current::Photo(photo);
}
fn leave(app: &ui::MainWindow, view: &View) {
    library(app, false);
    view.borrow_mut().frame(app, None);
}

/// THE CURRENT PHOTO AT THE ENTRY: a folder from its top: the roll's first photo; with a photo showing (an ordinary
/// list's, by its name): that photo; after a click on a tile, its landing and the way back: the photo shown then.
///
/// FALSIFIERS: `roll_view.rs`, `frame`: drop `s.current = Current::aimed(&target);` (both photos shown stay on the
/// first photo); `roll_keys.rs`, `follow`: drop the `Aimed` arm (no outline at all); `Current::rank`: answer `None` for
/// `First` (a folder from its top has no outline).
#[test]
fn roll_keys_the_current_photo_at_the_entry_is_the_photo_shown_or_the_first() {
    let app = boot(1600.0, 800.0);
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 40, None);
    let mut view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &mut view, 120, true);
    assert_eq!(current(&view), Some(0), "a folder from its top: the first photo");
    library(&app, false);
    view.frame(&app, None);

    let (mut view, name) = super::stand::rooted(&app, &tree, 30);
    *name.borrow_mut() = "p000021".into();
    library(&app, true);
    until(&app, &mut view, 150, true);
    let want = super::stand::rank_of(&view, "p000021");
    assert!(want > 0, "not the first photo by chance");
    assert_eq!(current(&view), Some(want), "a photo showing: that photo");
    library(&app, false);
    view.frame(&app, None);

    let (view, asked) = wired(&app, &tree, 1);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 120, true);
    let t = shown(&view).layout.tile_rect(30).expect("a tile");
    click(&app, in_window(&app, &view, t.x + t.w / 2.0, t.y + t.h / 2.0));
    let (snapshot, rank) = asked.borrow_mut().pop().expect("the click asked the engine");
    assert_eq!(rank, 30);
    // The landing: the photo view shows that photo, and says so by its return point (as `library_bridge.rs`'s `photo_shown`).
    let shot = snapshot.order.photos[rank];
    view.borrow_mut().photo_shown(Box::new(move || Some(Shown::Library(Some(ReturnPoint { snapshot: snapshot.clone(), photo: shot, rank })))));
    library(&app, false);
    frame(&app, &view);
    library(&app, true);
    frame(&app, &view);
    assert_eq!(current(&view.borrow()), Some(30), "after a click's landing and the way back: the photo shown");
    leave(&app, &view);
}

/// THE KEYS, on a roll of two slices whose last rows are ragged: from every photo, each arrow takes the outline where
/// the layout seam's `step` says; Left and Right cross rows and slices; Home and End; a key that cannot move changes
/// nothing (the outline and the roll's position).
///
/// FALSIFIERS (`roll_keys.rs`, `press`): swap `Arrow::Up` and `Arrow::Down`; give Left `rank - 1` without the seam
/// (the first photo: an underflow) or Right `rank + 1` (past the last photo); give Home the first photo in view; drop
/// `.filter(|&to| Some(to) != at ..)` and scroll for a key that cannot move (`RollView::key`: the position changes).
#[test]
fn roll_keys_each_key_goes_where_the_seam_steps_across_rows_and_slices() {
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["a".into(), "b".into()], 23, None);
    let (view, _) = wired(&app, &tree, 1);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 46, true);
    let snap = shown(&view);
    let t0 = snap.layout.tile_rect(0).expect("a tile");
    let columns = snap.layout.rows_in(t0.y..t0.y + 1.0)[0].ranks.len();
    assert!(columns > 2 && 23 % columns != 0, "rows of several tiles, the last row of each slice ragged ({columns})");
    let to = |from: usize, key: Key| {
        put(&view, snap.order.photos[from]);
        press(&app, key);
        current(&view.borrow()).expect("an outline")
    };
    for rank in 0..46 {
        for (key, arrow, name) in [(Key::LeftArrow, Arrow::Left, "Left"), (Key::RightArrow, Arrow::Right, "Right"), (Key::UpArrow, Arrow::Up, "Up"), (Key::DownArrow, Arrow::Down, "Down")] {
            assert_eq!(to(rank, key), snap.layout.step(rank, arrow).expect("a step"), "{name} from {rank}");
        }
    }
    assert_eq!(to(columns - 1, Key::RightArrow), columns, "Right at a row's end: the next row");
    assert_eq!(to(columns, Key::LeftArrow), columns - 1, "Left at a row's start: the row above");
    assert_eq!(to(22, Key::RightArrow), 23, "Right on the first slice's last photo: the second slice's first");
    assert_eq!(to(23, Key::LeftArrow), 22, "and back");
    assert_eq!(to(30, Key::Home), 0, "Home: the first photo");
    assert_eq!(to(3, Key::End), 45, "End: the last photo");
    // Keys that cannot move: nothing changes, the roll's position to the bit.
    for (from, key, name) in [(0, Key::LeftArrow, "Left on the first"), (1, Key::UpArrow, "Up in the first row"), (45, Key::RightArrow, "Right on the last"), (45, Key::DownArrow, "Down in the last row"), (0, Key::Home, "Home on the first"), (45, Key::End, "End on the last")] {
        put(&view, snap.order.photos[from]);
        let pos = view.borrow().pos(&app);
        press(&app, key);
        assert_eq!(current(&view.borrow()), Some(from), "{name}: the outline stays");
        assert_eq!(view.borrow().pos(&app).to_bits(), pos.to_bits(), "{name}: the roll stays");
    }
    leave(&app, &view);
}

/// ENTER OPENS THE CURRENT PHOTO THROUGH THE CLICK'S OWN PATH: one call of the engine, with the shown snapshot itself
/// and the same rank a click on that tile gives. Ctrl + Enter and Shift + Down do nothing (plain keys only).
///
/// FALSIFIERS: main_window.slint: take `root.roll-key(..)` out of the Library's arm (no call), or let `roll-key-of`
/// pass a key with a modifier (Ctrl + Enter calls); `roll_keys.rs`, `press`: open `rank + 1`; `wire`: call `open`
/// twice.
#[test]
fn roll_keys_enter_opens_the_current_photo_as_a_click_on_its_tile_does() {
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 40, None);
    let (view, asked) = wired(&app, &tree, 1);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 120, true);
    for key in [Key::Home, Key::DownArrow, Key::RightArrow, Key::RightArrow] {
        press(&app, key);
    }
    let rank = current(&view.borrow()).expect("an outline");
    assert!(rank > 2, "the keys moved the outline");
    let snap = shown(&view);
    let taken = || asked.borrow_mut().drain(..).map(|(s, rank)| (Arc::ptr_eq(&s, &snap), rank)).collect::<Vec<_>>();
    press(&app, Key::Return);
    assert_eq!(taken(), [(true, rank)], "Enter: one call, the shown snapshot, the current photo's rank");
    let t = snap.layout.tile_rect(rank).expect("a tile");
    click(&app, in_window(&app, &view, t.x + t.w / 2.0, t.y + t.h / 2.0));
    assert_eq!(taken(), [(true, rank)], "a click on that tile: the same");
    hold(&app, Key::Control, true);
    press(&app, Key::Return);
    hold(&app, Key::Control, false);
    hold(&app, Key::Shift, true);
    press(&app, Key::DownArrow);
    hold(&app, Key::Shift, false);
    flush();
    assert_eq!(taken(), [], "Ctrl + Enter: nothing");
    assert_eq!(current(&view.borrow()), Some(rank), "Shift + Down: nothing");
    leave(&app, &view);
}

/// THE OUTLINE IS THE PASS'S FLAG: the tiles handed to the pass carry `current` 1 for exactly the current photo's tile
/// and 0 for every other once its 120 ms ease finishes, also after a key that does not move the roll; an empty roll
/// has no outline.
///
/// FALSIFIERS (`roll_picture.rs`, `draw`): set the flag by the instance's place in its row; drop the outline update
/// for another current photo (after Right the flag stays on the first tile: the picture is not drawn again);
/// `roll_view.rs`, `render`: pass `None`.
#[test]
fn roll_keys_the_pass_draws_the_outline_on_the_current_tile_alone() {
    let Some(gpu) = device() else { return };
    let app = boot(1600.0, 1000.0);
    let tree = Tree::new(vec!["a".into()], 30, None);
    let (readers, up) = (Readers::new(0), uploader(&gpu.0));
    let view: View = Rc::new(RefCell::new(view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM)));
    roll_keys::wire(&app, &view, Rc::new(|_, _| {}));
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 30, true);
    let flags = |view: &View| {
        let v = view.borrow();
        let p = v.picture().expect("a picture");
        p.instances().iter().zip(p.states().0).filter(|(i, _)| i.current != 0).map(|(i, rank)| (rank, i.current)).collect::<Vec<_>>()
    };
    draw_until(&app, &mut view.borrow_mut(), &gpu, "a picture of the whole roll", |v| v.picture().is_some_and(|p| p.instances().len() == 30));
    assert_eq!(flags(&view), [(0, 1)], "the first photo, a folder from its top");
    let pos = view.borrow().pos(&app);
    press(&app, Key::RightArrow);
    draw(&app, &mut view.borrow_mut(), &gpu);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(120));
    draw(&app, &mut view.borrow_mut(), &gpu);
    assert_eq!(view.borrow().pos(&app), pos, "the roll did not move");
    assert_eq!(flags(&view), [(1, 1)], "Right: the second tile alone");
    press(&app, Key::End);
    draw(&app, &mut view.borrow_mut(), &gpu);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(120));
    draw(&app, &mut view.borrow_mut(), &gpu);
    assert_eq!(flags(&view), [(29, 1)], "End: the last tile alone");
    leave(&app, &view);

    let empty = Tree::new(vec!["a".into()], 0, None);
    let view: View = Rc::new(RefCell::new(view_with(&app, &empty, Some(gear(&readers, &up)), CellSize::MEDIUM)));
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 0, true);
    for _ in 0..3 {
        draw(&app, &mut view.borrow_mut(), &gpu);
    }
    assert_eq!(current(&view.borrow()), None, "an empty roll: no current photo");
    assert!(view.borrow().picture().is_none_or(|p| p.instances().iter().all(|i| i.current == 0)), "and no tile with the flag");
    leave(&app, &view);
}

/// Falsifiers: snap current flags; use linear/ease-in-out or another duration; gate this border
/// on Interface motion; omit the opacity in the shader; keep redrawing after its endpoint;
/// redraw every tile rather than patching the two lines; ignore the pointer's photo.
/// At 20 ms sampling the pass needs six frames (two cells each), and zero more at rest.
#[test]
fn roll_keys_outline_uses_the_grid_ease_and_stops_after_six_sampled_frames() {
    let Some(gpu) = device() else { return };
    let app = boot(1600.0, 1000.0);
    app.set_glass_on(false);
    let tree = Tree::new(vec!["a".into()], 300, None);
    let (readers, up) = (Readers::new(1), uploader(&gpu.0));
    let view: View = Rc::new(RefCell::new(view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM)));
    roll_keys::wire(&app, &view, Rc::new(|_, _| {}));
    crate::roll_view::wire_hover(&app, &view);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 300, true);
    // All generated tiles are cloud-only. Nothing uploads while we count the outline's frames.
    // Keep the displayed snapshot fixed between the key and its rendering callbacks, so a
    // background metadata publication cannot add an unrelated full-picture draw.
    let render = || view.borrow_mut().render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
    render();
    let alpha = |rank: usize| view.borrow().picture().unwrap().instances()[rank].outline_opacity;
    let rim = |rank: usize| {
        let v = view.borrow();
        let p = v.picture().unwrap();
        let cell = p.instances()[rank].cell;
        pixel(&gpu, p.target().unwrap(), cell[0] as u32 + 1, (cell[1] + cell[3] / 2.0) as u32)
    };
    let (accent, base) = (rim(0), rim(1));
    for motion in [false, true] {
        app.set_motion_ui(motion);
        let before = view.borrow().picture().unwrap().draws;
        crate::roll_picture::PICTURE_WORK.with(|n| n.set(0));
        press(&app, Key::RightArrow);
        render();
        let to = current(&view.borrow()).unwrap();
        let from = to - 1;
        assert_eq!((alpha(from), alpha(to)), (1.0, 0.0), "the trigger begins at the old frame");
        assert!(app.window().has_active_animations(), "Slint schedules frames even when Falcon's tick idles");
        for step in 1..=6 {
            i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(20));
            render();
            if step == 3 {
                let mid = i_slint_core::animations::easing_curve(&i_slint_core::animations::EasingCurve::CubicBezier([0.25, 0.1, 0.25, 1.0]), 0.5);
                assert!((mid - 0.80566).abs() < 0.0001, "the reference mid value: {mid}");
                assert!((alpha(from) - (1.0 - mid)).abs() < 0.00001);
                assert!((alpha(to) - mid).abs() < 0.00001);
                for (rank, amount) in [(from, 1.0 - mid), (to, mid)] {
                    let actual = rim(rank);
                    for channel in 0..3 {
                        let expected = (f32::from(accent[channel]) * amount + f32::from(base[channel]) * (1.0 - amount)).round() as i32;
                        assert!((i32::from(actual[channel]) - expected).abs() <= 2, "motion {motion}, tile {rank}, channel {channel}: {actual:?}");
                    }
                }
            }
        }
        assert_eq!((alpha(from), alpha(to)), (0.0, 1.0));
        assert_eq!(view.borrow().picture().unwrap().draws - before, 6, "six sampled frames, with no unchanged trigger frame");
        assert_eq!(crate::roll_picture::PICTURE_WORK.with(|n| n.get()), 12, "only the two cells each frame");
        let stopped = view.borrow().picture().unwrap().draws;
        for _ in 0..3 {
            i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(20));
            render();
        }
        assert_eq!(view.borrow().picture().unwrap().draws, stopped, "no frame after 120 ms");
    }
    // Pointer on the next tile: arrival snaps; on that tile the departure snaps too.
    let tile = shown(&view).layout.tile_rect(3).unwrap();
    let (x, y) = in_window(&app, &view, tile.x + 5.0, tile.y + 5.0);
    super::open::mouse(&app, x, y, None);
    assert!(app.get_roll_hover_on());
    press(&app, Key::RightArrow);
    render();
    assert_eq!(alpha(3), 1.0, "arrival under the pointer is instant");
    press(&app, Key::LeftArrow);
    render();
    assert_eq!(alpha(3), 0.0, "departure under the pointer is instant");
    // A selection that lies outside the picture has no animated cells and no GPU cost.
    let snapshot = shown(&view);
    put(&view, snapshot.order.photos[290]);
    render();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(120));
    render();
    let before = view.borrow().picture().unwrap().draws;
    put(&view, snapshot.order.photos[291]);
    render();
    assert!(!view.borrow().picture().unwrap().instances().iter().any(|i| i.current != 0));
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(120));
    render();
    assert_eq!(view.borrow().picture().unwrap().draws, before, "moving an offscreen current photo costs no frame");
    leave(&app, &view);
}

/// JUST ENOUGH: a tile wholly in view leaves the roll's position untouched to the bit; Down to the roll's end, each
/// key that moves the roll leaves the tile flush with the lower padding; Up to the start, flush with the upper one;
/// the outline scrolled out of view with the wheel: the next key moves from the outlined photo and brings it into
/// view. And a key is the person's move: a new snapshot does not put the roll back at its top.
///
/// FALSIFIERS (`roll_keys.rs`, `just_enough`): `BAR_REACH` for `END_PAD` (not flush); centre the tile; always answer a
/// position (Right in view moves the roll by a rebase); `press`: start from the first tile in view (after the wheel);
/// `roll_view.rs`, `key`: drop `s.target = Target::Free` (the resize puts the roll back at its top).
#[test]
fn roll_keys_the_roll_moves_just_enough_for_the_outlined_tile() {
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 40, None);
    let (view, _) = wired(&app, &tree, 1);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 120, true);
    let snap = shown(&view);
    let h = f64::from(app.get_roll_view_h());
    let pos = || view.borrow().pos(&app);
    let edges = |rank: usize| {
        let t = snap.layout.tile_rect(rank).expect("a tile");
        let top = t.y + TOP_PAD - pos();
        (top, top + t.h)
    };
    let at = || current(&view.borrow()).expect("an outline");
    let before = pos();
    press(&app, Key::RightArrow);
    assert_eq!((at(), pos().to_bits()), (1, before.to_bits()), "a tile in view: the roll does not move at all");
    let walk = |key: Key, flush_edge: &dyn Fn((f64, f64)) -> f64, edge: f64| {
        let mut moved = 0;
        loop {
            let (from, was) = (at(), pos());
            press(&app, key);
            if at() == from {
                return moved;
            }
            let (top, bottom) = edges(at());
            assert!(top >= TOP_PAD - 1e-9 && bottom <= h - END_PAD + 1e-9, "rank {}: wholly in view ({top}, {bottom})", at());
            if pos() != was {
                moved += 1;
                assert!((flush_edge((top, bottom)) - edge).abs() < 1.0 / 128.0, "rank {}: flush ({top}, {bottom})", at());
            }
        }
    };
    assert!(walk(Key::DownArrow, &|(_, bottom)| bottom, h - END_PAD) > 3, "Down to the end moved the roll");
    assert_eq!(snap.layout.step(at(), Arrow::Down), Some(at()), "Down stops in the last row");
    assert!(walk(Key::UpArrow, &|(top, _)| top, TOP_PAD) > 3, "Up to the start moved the roll");
    // The outline scrolled out of view with the wheel.
    let from = at();
    wheel(&app, -2000.0, i_slint_core::input::TouchPhase::Cancelled);
    frame(&app, &view);
    assert!(edges(from).1 < 0.0, "the outlined tile is out of view above");
    press(&app, Key::RightArrow);
    assert_eq!(at(), from + 1, "the key moved from the outlined photo, not from what is in view");
    assert!((edges(from + 1).0 - TOP_PAD).abs() < 1.0 / 128.0, "and brought it into view at the upper padding");
    leave(&app, &view);

    // A key is the person's move: a roll that held its top no longer goes back to it.
    let (view, _) = wired(&app, &tree, 1);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 120, true);
    press(&app, Key::End);
    assert!(view.borrow().pos(&app) > 0.0, "End moved the roll");
    let revision = shown(&view).revision;
    app.window().set_size(slint::LogicalSize::new(1000.0, 800.0));
    flush();
    super::stand::next_snapshot(&app, &mut view.borrow_mut(), revision);
    assert!(view.borrow().pos(&app) > 0.0, "a new snapshot after the key: the roll stays away from its top");
    assert_eq!(current(&view.borrow()), Some(119), "and the outline on the last photo");
    leave(&app, &view);
}

/// THE CURRENT PHOTO KEEPS ITS PHOTO: through a slice's re-order (dates settling), another tile size and the roll kept
/// while the photo view is shown; and when the helper-folders option takes its folder out, the outline goes to the
/// next photo after it in the order that is left (the next slice's first).
///
/// FALSIFIERS (`roll_keys.rs`): keep the current photo as a rank (the re-order moves the outline to another photo);
/// `follow`: drop the hand-over (an outline on no tile) or hand it to the photo before; `roll_view.rs`, `frame`: set
/// `Current::First` at every entry (the kept roll's outline goes to the first photo).
#[test]
fn roll_keys_the_current_photo_survives_re_orders_and_leaves_with_its_folder() {
    let app = boot(1280.0, 800.0);
    app.set_roll_folder_sort_method(crate::support::SortMethod::Taken.as_i32());
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 40, None);
    let (view, _) = wired(&app, &tree, 1);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 120, true);
    let shot = super::stand::key_in(&shown(&view), "b", 5);
    put(&view, shot);
    let before = shown(&view).order.ranks[&shot];
    super::stand::re_order(&app, &mut view.borrow_mut(), "b", 40);
    assert_ne!(shown(&view).order.ranks[&shot], before, "the re-order moved the photo");
    assert_eq!(photo(&view), Some(shot), "dates settling: the same photo");
    app.set_roll_tile_w(123.0);
    wait_cell(&app, &mut view.borrow_mut(), 123.0, 81.0);
    assert_eq!(photo(&view), Some(shot), "another tile size: the same photo");
    library(&app, false);
    frame(&app, &view);
    library(&app, true);
    frame(&app, &view);
    assert_eq!(photo(&view), Some(shot), "the roll kept while the photo view was shown: the same photo");
    leave(&app, &view);
    app.set_roll_tile_w(190.0);

    let lister = Arc::new(super::filter::FirstHidden(tree.clone()));
    let view: View = Rc::new(RefCell::new(RollView::with(&app, Box::new(move |root, width, size| RollModel::start(lister.clone(), root, app_walk_config(), width, size)), None)));
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 120, true);
    let old = shown(&view);
    let shot = super::stand::key_in(&old, "a", 10);
    put(&view, shot);
    let next = old.order.photos[old.order.ranks[&shot]..].iter().copied().find(|p| p.folder != shot.folder).expect("a photo after the slice");
    app.set_roll_hide_helpers(true);
    until(&app, &mut view.borrow_mut(), 80, true);
    assert_eq!(photo(&view), Some(next), "its folder left the roll: the next photo after it");
    app.set_roll_hide_helpers(false);
    until(&app, &mut view.borrow_mut(), 120, true);
    assert_eq!(photo(&view), Some(next), "the folder back: the outline stays where it went");
    leave(&app, &view);
}

/// THE GATE: in the photo view the keys are the photo view's, as before, and none reaches the roll; in the Library each of the seven reaches the roll, in order, and an arrow no
/// longer falls through to the photo view's filmstrip; with a modifier held, or a dialog open, none reaches either.
///
/// FALSIFIERS (main_window.slint, `keys`): take the roll's call out of the Library's arm (no `roll-key`); put it before
/// the gate's `library-mounted` test (the photo view's keys reach the roll); drop `!root.popup-open` (a key under the
/// dialog reaches the roll).
#[test]
fn roll_keys_an_arrow_in_the_library_goes_to_the_roll_and_not_to_the_filmstrip() {
    let app = boot(1280.0, 800.0);
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    let l = log.clone();
    app.on_roll_key(move |k| l.borrow_mut().push(format!("roll-key {k}")));
    macro_rules! on {
        ($($set:ident($($a:tt),*) => $name:literal;)*) => {$(
            let l = log.clone();
            app.$set(move |$($a),*| l.borrow_mut().push($name.into()));
        )*};
    }
    on! {
        on_navigate(_) => "navigate";
        on_navigate_step(_) => "navigate-step";
        on_sel_jump(_) => "sel-jump";
        on_film_scroll(_) => "film-scroll";
        on_key_typed(_, _) => "key-typed";
    }
    let keys = [Key::LeftArrow, Key::RightArrow, Key::UpArrow, Key::DownArrow, Key::Home, Key::End, Key::Return];
    app.set_library_view(false);
    flush();
    for key in keys {
        press(&app, key);
    }
    let heard = std::mem::take(&mut *log.borrow_mut());
    assert!(heard.iter().any(|h| h == "navigate"), "the photo view: the arrows browse ({heard:?})");
    assert!(!heard.iter().any(|h| h.starts_with("roll-key")), "the photo view: nothing reaches the roll ({heard:?})");
    library(&app, true);
    for key in keys {
        press(&app, key);
    }
    assert_eq!(*log.borrow(), (0..7).map(|k| format!("roll-key {k}")).collect::<Vec<_>>(), "the Library: each key to the roll, nothing else");
    log.borrow_mut().clear();
    hold(&app, Key::Shift, true);
    press(&app, Key::RightArrow);
    hold(&app, Key::Shift, false);
    app.set_welcome_open(true);
    flush();
    press(&app, Key::RightArrow);
    press(&app, Key::Home);
    app.set_welcome_open(false);
    flush();
    assert_eq!(*log.borrow(), Vec::<String>::new(), "Shift + Right, or a key under a dialog: nothing");
    library(&app, false);
}
/// Sending the landing through the title bar leaves the Library on screen.
#[test]
fn full_view_tile_click_shows_its_photo_at_the_landing() {
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["a".into()], 120, None);
    let (view, asked) = wired(&app, &tree, 1);
    library(&app, true);
    app.set_immersive(true);
    flush();
    until(&app, &mut view.borrow_mut(), 120, true);
    let snap = shown(&view);
    let t = snap.layout.tile_rect(3).unwrap();
    click(&app, in_window(&app, &view, t.x + t.w / 2.0, t.y + t.h / 2.0));
    let (got, rank) = asked.borrow_mut().pop().expect("the clicked tile opens");
    assert!(Arc::ptr_eq(&got, &snap) && rank == 3);
    assert!(app.get_library_mounted());
    crate::roll_open::landed(&app.as_weak(), crate::library_open::Ticket { session: 1, request: 1, moving: false });
    assert!(app.get_photo_view_shown() && app.get_immersive(), "the accepted photo shows in the full view");
}

/// Allowing "settings" through the immersive toolbar guard opens a panel.
#[test]
fn full_view_title_bar_guard() {
    let app = boot(1280.0, 800.0);
    library(&app, true);
    app.set_immersive(true);
    app.invoke_toolbar_action("settings".into(), 0.0, 0.0);
    assert!(!app.get_settings_open(), "the title bar cannot open Settings in the full view");
}

/// Excluding immersive from the roll-key arm leaves Right on the first tile.
#[test]
fn full_view_roll_keys() {
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["a".into()], 120, None);
    let (view, asked) = wired(&app, &tree, 1);
    library(&app, true);
    app.set_immersive(true);
    flush();
    until(&app, &mut view.borrow_mut(), 120, true);
    let snap = shown(&view);
    for (key, arrow) in [(Key::RightArrow, Arrow::Right), (Key::DownArrow, Arrow::Down), (Key::LeftArrow, Arrow::Left), (Key::UpArrow, Arrow::Up)] {
        let to = snap.layout.step(current(&view.borrow()).unwrap(), arrow);
        press(&app, key);
        assert_eq!(current(&view.borrow()), to);
    }
    press(&app, Key::End);
    assert_eq!(current(&view.borrow()), Some(119));
    press(&app, Key::Home);
    assert_eq!(current(&view.borrow()), Some(0));
    press(&app, Key::Return);
    assert_eq!(asked.borrow_mut().pop().expect("Enter opens the outlined tile").1, 0);
}

fn full_view_key(app: &ui::MainWindow, key: &str) {
    use slint::platform::WindowEvent;
    app.window().dispatch_event(WindowEvent::KeyPressed { text: key.into() });
    app.window().dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    flush();
}

fn full_view_callbacks(app: &ui::MainWindow) {
    let weak = app.as_weak();
    app.on_toggle_fullscreen(move || {
        let app = weak.unwrap();
        app.set_immersive(!app.get_immersive());
    });
    let weak = app.as_weak();
    app.on_exit_immersive(move || {
        weak.unwrap().set_immersive(false);
        true
    });
}

/// Removing exit-immersive from the Library Escape arm leaves the title bar hidden.
#[test]
fn full_view_escape_leaves_the_library_shown() {
    let app = boot(1280.0, 800.0);
    full_view_callbacks(&app);
    library(&app, true);
    app.set_immersive(true);
    press(&app, Key::Escape);
    assert!(app.get_library_mounted() && !app.get_immersive(), "Escape returns to the windowed Library");
}

/// Dropping the change in the roll origin moves the tile by the height of the title bar.
#[test]
fn full_view_key_keeps_the_photo_at_its_window_coordinate() {
    let app = boot(1280.0, 800.0);
    full_view_callbacks(&app);
    let tree = Tree::new(vec!["a".into()], 600, None);
    let (view, _) = wired(&app, &tree, 1);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 600, true);
    wheel(&app, -650.0, i_slint_core::input::TouchPhase::Cancelled);
    frame(&app, &view);
    let snap = shown(&view);
    let p = view.borrow().pos(&app);
    assert!(p > 100.0);
    let rank = snap.layout.rows_in(p + 200.0..p + 400.0)[0].ranks.start;
    let t = snap.layout.tile_rect(rank).unwrap();
    let y = || in_window(&app, &view, t.x, t.y).1;
    let before = y();
    assert!(before > app.get_content_top() && before < 650.0, "the measured tile is visible");
    for escape in [false, true] {
        full_view_key(&app, "f");
        assert!(app.get_immersive(), "F enters the full view");
        frame(&app, &view);
        let stage = rect(&app, "MainWindow::rollstage").unwrap();
        assert_eq!(stage, (0.0, 0.0, 1280.0, 800.0));
        assert_eq!(y(), before, "entering keeps the tile at its window coordinate");
        if escape { press(&app, Key::Escape); } else { full_view_key(&app, "f"); }
        assert!(!app.get_immersive());
        frame(&app, &view);
        assert_eq!(y(), before, "leaving keeps the tile at its window coordinate");
    }
}
/// Keeping the old offset in the photo target moves the tile on the next model publication.
#[test]
fn full_view_parked_photo_keeps_its_window_coordinate_after_publication() {
    let app = boot(1280.0, 800.0);
    full_view_callbacks(&app);
    let tree = Tree::new(vec![], 0, None);
    let (view, name) = super::stand::rooted(&app, &tree, 600);
    let view = Rc::new(RefCell::new(view));
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 600, true);
    wheel(&app, -650.0, i_slint_core::input::TouchPhase::Cancelled);
    frame(&app, &view);
    let snap = shown(&view);
    let p = view.borrow().pos(&app);
    let rank = snap.layout.rows_in(p + 200.0..p + 400.0)[0].ranks.start;
    let key = snap.order.photos[rank];
    *name.borrow_mut() = snap.folders[&key.folder].record.name(key.row as usize).into();
    library(&app, false);
    frame(&app, &view);
    library(&app, true);
    frame(&app, &view);
    assert_eq!(photo(&view), Some(key));
    let y = || in_window(&app, &view, 0.0, shown(&view).layout.tile_rect(rank).unwrap().y).1;
    let before = y();
    full_view_key(&app, "f");
    frame(&app, &view);
    let revision = shown(&view).revision;
    view.borrow().session.as_ref().unwrap().model.marks(key.folder, vec![(key.row, 3)]);
    super::stand::next_snapshot(&app, &mut view.borrow_mut(), revision);
    assert_eq!(y(), before, "a new publication holds the parked photo at its window coordinate");
}

/// Hardcoding F bypasses the binding and a popup gate bypass lets the key act under a menu.
#[test]
fn full_view_uses_the_live_shortcut_outside_menus_and_capture() {
    let app = boot(1280.0, 800.0);
    library(&app, true);
    full_view_callbacks(&app);
    crate::support::refresh_basic_keys(&app, &std::collections::HashMap::from([("full".into(), "v".into())]));
    full_view_key(&app, "f");
    assert!(!app.get_immersive());
    app.set_sort_open(true);
    full_view_key(&app, "v");
    assert!(!app.get_immersive());
    press(&app, Key::Escape);
    app.set_settings_open(true);
    app.set_capture_armed(true);
    let capture = Rc::new(RefCell::new(String::new()));
    let heard = capture.clone();
    app.on_key_typed(move |key, _| *heard.borrow_mut() = key.to_string());
    full_view_key(&app, "v");
    assert!(!app.get_immersive());
    assert_eq!(&*capture.borrow(), "v");
    app.set_capture_armed(false);
    app.set_settings_open(false);
    full_view_key(&app, "v");
    assert!(app.get_immersive(), "the shared binding opens full view");
}

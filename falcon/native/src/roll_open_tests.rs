//! One click on a tile of the Library opens that photo in the photo view (`roll_open.rs`; register NV8 A): the click
//! to a tile, the call to the opening engine, the switch at the landing. A child module of `roll_view_tests.rs`: its
//! window, its generated tree and its helpers. The engine here is one that records what it was asked (the app passes
//! `library_open::open_at_rank`: the source row pins that). Each row names the edit that makes it fail.

use super::*;

use crate::{library_open::Ticket, roll_open};
use std::cell::RefCell;

type Asked = Rc<RefCell<Vec<(Arc<RollSnapshot>, usize)>>>;

/// A view over `tree` wired to an engine that records each call and answers `answer` (1: taken; 0: refused; -1: an
/// error); the roll's keys are wired to the click's way into it, as `main.rs` wires them.
pub(super) fn wired(app: &ui::MainWindow, tree: &Arc<Tree>, answer: i8) -> (Rc<RefCell<RollView>>, Asked) {
    let view = Rc::new(RefCell::new(view_over(app, tree)));
    let asked = Asked::default();
    let a = asked.clone();
    let open = roll_open::wire(
        app,
        &view,
        Box::new(move |snapshot, rank| {
            a.borrow_mut().push((snapshot, rank));
            match answer {
                1 => Ok(true),
                0 => Ok(false),
                _ => Err(io::Error::other("no worker")),
            }
        }),
    );
    crate::roll_keys::wire(app, &view, open);
    (view, asked)
}
fn frame(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>) {
    view.borrow_mut().frame(app, Some(Path::new("R")));
    flush();
}
/// The snapshot the picture is drawn from.
pub(super) fn shown(view: &Rc<RefCell<RollView>>) -> Arc<RollSnapshot> {
    view.borrow().session.as_ref().and_then(|s| s.shown.clone()).expect("a shown snapshot")
}
/// Where a point of the layout is in the window now.
pub(super) fn in_window(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, x: f64, y: f64) -> (f32, f32) {
    let stage = rect(app, "MainWindow::rollstage").expect("the roll is mounted");
    let pos = view.borrow().pos(app);
    ((f64::from(stage.0) + x) as f32, (f64::from(stage.1) + y - (pos - TOP_PAD)) as f32)
}
pub(super) fn mouse(app: &ui::MainWindow, x: f32, y: f32, down: Option<bool>) {
    use i_slint_core::{input::MouseEvent, items::PointerEventButton, lengths::LogicalPoint};
    let (position, button) = (LogicalPoint::new(x, y), PointerEventButton::Left);
    i_slint_core::window::WindowInner::from_pub(app.window()).process_mouse_input(match down {
        None => MouseEvent::Moved { position, touch_finger_id: 0 },
        Some(true) => MouseEvent::Pressed { position, button, click_count: 1, touch_finger_id: 0 },
        Some(false) => MouseEvent::Released { position, button, click_count: 1, touch_finger_id: 0 },
    });
    flush();
}
pub(super) fn click(app: &ui::MainWindow, at: (f32, f32)) {
    mouse(app, at.0, at.1, None);
    mouse(app, at.0, at.1, Some(true));
    mouse(app, at.0, at.1, Some(false));
}
pub(super) fn hold(app: &ui::MainWindow, key: slint::platform::Key, down: bool) {
    let text: slint::SharedString = key.into();
    app.window().dispatch_event(if down { slint::platform::WindowEvent::KeyPressed { text } } else { slint::platform::WindowEvent::KeyReleased { text } });
}
/// What the engine was asked since the last look: each call's rank, and that every call carried `snapshot` itself.
fn taken(asked: &Asked, snapshot: &Arc<RollSnapshot>) -> Vec<usize> {
    asked.borrow_mut().drain(..).map(|(s, rank)| {
        assert!(Arc::ptr_eq(&s, snapshot), "the engine is given the shown snapshot itself, not another");
        rank
    }).collect()
}
fn leave(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>) {
    library(app, false);
    view.borrow_mut().frame(app, None);
}

/// A CLICK ON A TILE ASKS THE ENGINE FOR THAT TILE: the shown snapshot (the same `Arc`) and the tile's rank. The first
/// tile at its middle and at its corners' last pixels; the last tile of the first row; a tile of a lower slice after a
/// wheel step; and at a tile size that is none of the presets (123 px), the last tile of a row and one further down.
///
/// FALSIFIERS: drop the `pointer-event` handler of `rollpointer` (roll.slint) or
/// the `tile-pointer` line on `rollstage` (main_window.slint): no call; in `RollView::tile_at` (roll_view.rs) drop
/// `- TOP_PAD` (a click 1 px inside a tile's lower edge lands 18 px lower: no call) or use the model's newest snapshot
/// in place of `shown` (another `Arc` while the walk goes on); in `roll_open::wire` pass `rank + 1`; replace the
/// layout's `tile_at` by arithmetic with the Medium pitch (the 123 px tiles answer other ranks).
#[test]
fn roll_open_a_click_on_a_tile_asks_the_engine_for_that_tile() {
    let app = boot(1600.0, 800.0);
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 40, None);
    let (view, asked) = wired(&app, &tree, 1);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 120, true);
    let snap = shown(&view);
    let tile = |rank: usize| snap.layout.tile_rect(rank).expect("a tile");
    let t0 = tile(0);
    click(&app, in_window(&app, &view, t0.x + t0.w / 2.0, t0.y + t0.h / 2.0));
    assert_eq!(taken(&asked, &snap), [0], "the first tile, its middle");
    click(&app, in_window(&app, &view, t0.x + 0.5, t0.y + 0.5));
    click(&app, in_window(&app, &view, t0.x + t0.w - 0.5, t0.y + t0.h - 0.5));
    assert_eq!(taken(&asked, &snap), [0, 0], "the first tile, its first and its last pixel");
    let last = snap.layout.rows_in(t0.y..t0.y + 1.0)[0].ranks.end - 1;
    assert!(last > 0, "a row of several tiles");
    let tl = tile(last);
    click(&app, in_window(&app, &view, tl.x + tl.w - 0.5, tl.y + tl.h - 0.5));
    assert_eq!(taken(&asked, &snap), [last], "the last tile of the first row");
    // a wheel step, then a tile of the second slice
    wheel(&app, -300.0, i_slint_core::input::TouchPhase::Cancelled);
    frame(&app, &view);
    assert_eq!(view.borrow().pos(&app), 300.0);
    let snap = shown(&view);
    let t45 = snap.layout.tile_rect(45).unwrap();
    click(&app, in_window(&app, &view, t45.x + 2.0, t45.y + t45.h - 2.0));
    assert_eq!(taken(&asked, &snap), [45], "a tile of the second slice, the roll moved by 300 px");
    // a size that is none of the presets
    app.set_roll_tile_w(123.0);
    wait_cell(&app, &mut view.borrow_mut(), 123.0, 81.0);
    wheel(&app, 10_000.0, i_slint_core::input::TouchPhase::Cancelled);
    frame(&app, &view);
    assert_eq!(view.borrow().pos(&app), 0.0);
    let snap = shown(&view);
    let first = snap.layout.tile_rect(0).unwrap();
    let last = snap.layout.rows_in(first.y..first.y + 1.0)[0].ranks.end - 1;
    for rank in [last, last + 1, 2 * (last + 1) + 3] {
        let t = snap.layout.tile_rect(rank).unwrap();
        // its lower left pixel: at this size the row's last tile reaches under the scroll bar's 8 px, which stops a click
        click(&app, in_window(&app, &view, t.x + 0.5, t.y + t.h - 0.5));
        assert_eq!(taken(&asked, &snap), [rank], "123 px tiles: tile {rank} at its lower left pixel");
    }
    leave(&app, &view);
}

/// FAR DOWN A LONG ROLL the position that counts is the `f64` one: 300,000 photos in one column, the roll at about
/// 17.8 million px (where single precision steps by 2 px) on a position single precision cannot hold; a click 0.2 px
/// inside a tile's upper edge and one 0.2 px inside its lower edge both ask for that tile.
///
/// FALSIFIER: in `RollView::tile_at` take the position through single precision (`f64::from(self.pos(app) as f32)`),
/// or read the scroller's place in the band without the base (`app.get_roll_band_y()` alone).
#[test]
fn roll_open_a_click_far_down_a_long_roll_asks_for_the_tile_under_it() {
    use i_slint_core::input::TouchPhase;
    let app = boot(200.0, 800.0);
    app.set_roll_tile_w(CellSize::LARGE.width as f32); // one column, 300,000 rows
    let names: Vec<String> = (0..2000).map(|i| format!("s{i:04}")).collect();
    let tree = Tree::new(names, 150, None);
    let (view, asked) = wired(&app, &tree, 1);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 300_000, true);
    let snap = shown(&view);
    let (total, h) = (TOP_PAD + snap.layout.height() + END_PAD, f64::from(app.get_roll_view_h()));
    app.invoke_roll_seek((17_800_000.0 / (total - h)) as f32);
    frame(&app, &view);
    let mut pos = view.borrow().pos(&app);
    for _ in 0..8 {
        if (f64::from(pos as f32) - pos).abs() > 0.2 { break; }
        wheel(&app, -0.25, TouchPhase::Cancelled);
        frame(&app, &view);
        pos = view.borrow().pos(&app);
    }
    assert!(pos > 17_000_000.0 && (f64::from(pos as f32) - pos).abs() > 0.2, "a position single precision cannot hold: {pos}");
    let snap = shown(&view);
    let (first, _) = first_in_view(&app, &mut view.borrow_mut());
    let rank = snap.order.ranks[&first] + 2;
    let t = snap.layout.tile_rect(rank).unwrap();
    click(&app, in_window(&app, &view, t.x + t.w / 2.0, t.y + 0.2));
    click(&app, in_window(&app, &view, t.x + t.w / 2.0, t.y + t.h - 0.2));
    assert_eq!(taken(&asked, &snap), [rank, rank], "0.2 px inside the tile's upper and lower edge, at {pos}");
    leave(&app, &view);
}

/// WHERE A CLICK ASKS NOTHING: a heading's row; the 4 px gap between two tiles; the padding above the first heading;
/// below the last row; a tile with Ctrl held, and with Shift held (kept for choosing tiles); a press on one tile and
/// the release on another; the bottom bar and the scroll bar (they stand above the roll's pointer layer and stop the
/// click, over a tile too).
///
/// FALSIFIERS: in roll.slint's `pointer-event` pass `true` for `plain` (Ctrl and Shift open); in `roll_open::wire`
/// drop `went_down_on == photo` (a drag from one tile to another opens the second); answer the nearest tile where the
/// layout's `tile_at` has none (the heading, the gap, the padding and the end open); move `rollpointer` below
/// `bottombar` and `rollbar`'s places in roll.slint, after them in the file: the press and release on the bar reach
/// the tile under it and ask to open it ("the bottom bar stops the click over a tile"; run red on 23 November 2026
/// with `rollpointer` moved to the end of `RollStage`). (Switching off only the bar's own `guard` leaves this green:
/// the point the row finds is still covered by the bar's other pieces.)
#[test]
fn roll_open_a_click_beside_the_tiles_or_with_ctrl_or_shift_asks_nothing() {
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 40, None);
    let (view, asked) = wired(&app, &tree, 1);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 120, true);
    let snap = shown(&view);
    let (t0, t1) = (snap.layout.tile_rect(0).unwrap(), snap.layout.tile_rect(1).unwrap());
    let middle = |app: &ui::MainWindow, r: &crate::roll_layout::Rect| in_window(app, &view, r.x + r.w / 2.0, r.y + r.h / 2.0);
    // the rig hears a click at all (so the silences below mean something)
    click(&app, middle(&app, &t1));
    assert_eq!(taken(&asked, &snap), [1]);
    let head = snap.layout.heading_rect(1).expect("the second slice's heading");
    wheel(&app, -(head.y - 200.0) as f32, i_slint_core::input::TouchPhase::Cancelled);
    frame(&app, &view);
    click(&app, middle(&app, &head));
    assert_eq!(asked.borrow().len(), 0, "a heading's row");
    wheel(&app, 10_000.0, i_slint_core::input::TouchPhase::Cancelled);
    frame(&app, &view);
    assert_eq!(view.borrow().pos(&app), 0.0);
    assert!((t1.x - (t0.x + t0.w) - 4.0).abs() < 1e-9, "the 4 px gap between two tiles");
    click(&app, in_window(&app, &view, t0.x + t0.w + 2.0, t0.y + t0.h / 2.0));
    assert_eq!(asked.borrow().len(), 0, "the gap between two tiles");
    click(&app, in_window(&app, &view, t0.x + t0.w / 2.0, -TOP_PAD / 2.0));
    assert_eq!(asked.borrow().len(), 0, "the padding above the first heading");
    for key in [slint::platform::Key::Control, slint::platform::Key::Shift] {
        hold(&app, key, true);
        click(&app, middle(&app, &t0));
        hold(&app, key, false);
        assert_eq!(asked.borrow().len(), 0, "a click with Ctrl or Shift held");
    }
    // pressed on one tile, released on another
    let (a, b) = (middle(&app, &t0), middle(&app, &t1));
    mouse(&app, a.0, a.1, None);
    mouse(&app, a.0, a.1, Some(true));
    mouse(&app, b.0, b.1, None);
    mouse(&app, b.0, b.1, Some(false));
    assert_eq!(asked.borrow().len(), 0, "a press on one tile and the release on another");
    click(&app, a);
    assert_eq!(taken(&asked, &snap), [0], "and a plain click after it is heard");
    // the bottom bar, at a point with a tile under it
    let stage = rect(&app, "MainWindow::rollstage").unwrap();
    let bar = rect(&app, "RollStage::bottombar").expect("the bottom bar");
    let mut over_a_tile = None;
    'find: for y in [bar.1 + 3.0, bar.1 + bar.3 - 3.0, bar.1 + bar.3 / 2.0] {
        let mut x = bar.0 + 20.0;
        while x < bar.0 + bar.2 - 20.0 {
            if view.borrow().tile_at(&app, f64::from(x - stage.0), f64::from(y - stage.1)).is_some() {
                over_a_tile = Some((x, y));
                break 'find;
            }
            x += 7.0;
        }
    }
    click(&app, over_a_tile.expect("a point of the bottom bar with a tile under it"));
    assert_eq!(asked.borrow().len(), 0, "the bottom bar stops the click over a tile");
    // the scroll bar
    let sb = rect(&app, "RollStage::rollbar").expect("the scroll bar");
    click(&app, (sb.0 + sb.2 / 2.0, stage.1 + 300.0));
    assert_eq!(asked.borrow().len(), 0, "the scroll bar stops the click");
    // below the last row
    app.invoke_roll_seek(1.0);
    frame(&app, &view);
    let (pos, h) = (view.borrow().pos(&app), f64::from(app.get_roll_view_h()));
    assert!(pos - TOP_PAD + h - 3.0 > snap.layout.height(), "the view's last pixels are below the last row");
    click(&app, ((f64::from(stage.0) + t0.x + t0.w / 2.0) as f32, (f64::from(stage.1) + h - 3.0) as f32));
    assert_eq!(asked.borrow().len(), 0, "below the last row");
    leave(&app, &view);
}

/// THE SWITCH. After a click the Library stays shown and usable while no landing came (it scrolls; a click on another
/// tile asks again). A landing the engine asked for by itself (`moving`) switches nothing. At the acceptance of the
/// click's landing the photo view is shown exactly as after a click on the Photo half of the title bar's switch (the
/// view's state, the mount, the photo view's term, the title bar's menus closed). A landing no click asked for
/// switches nothing.
///
/// FALSIFIERS (`roll_open::landed`): drop `ticket.moving ||` (the engine's own landing switches); drop the `ASKED`
/// term (a landing no click asked for switches); `app.set_library_view(false)` in place of `invoke_show_photo_view`
/// (the sort menu stays open: not the switch's path); drop the call (the Library stays). In `wire`: drop
/// `ASKED.with(|a| a.set(true))` (the click's landing switches nothing).
#[test]
fn roll_open_the_photo_view_is_shown_at_the_landing_a_click_asked_for() {
    let state = |app: &ui::MainWindow| (app.get_library_view(), app.get_library_mounted(), app.get_photo_view_shown(), app.get_sort_open(), app.get_row_menu_open(), mounted(app));
    // the reference: a click on the Photo half of the title bar's switch
    let by_the_switch = {
        let app = boot(1440.0, 900.0);
        library(&app, true);
        mouse(&app, 100.0, 300.0, None);
        let sw = E::find_by_element_type_name(&app, "ViewSwitch").next().expect("the title bar's switch");
        let (p, s) = (sw.absolute_position(), sw.size());
        click(&app, (p.x + s.width * 0.25, p.y + s.height / 2.0));
        state(&app)
    };
    assert_eq!(by_the_switch, (false, false, true, false, false, 0), "the Photo half shows the photo view");
    let app = boot(1440.0, 900.0);
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 40, None);
    let (view, asked) = wired(&app, &tree, 1);
    let (weak, own, click_s) = (app.as_weak(), Ticket { session: 1, request: 2, moving: true }, Ticket { session: 1, request: 1, moving: false });
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 120, true);
    // a landing with no click before it
    roll_open::landed(&weak, click_s);
    flush();
    assert!(app.get_library_view(), "a landing no click asked for switches nothing");
    let snap = shown(&view);
    let middle = |rank: usize| {
        let t = snap.layout.tile_rect(rank).unwrap();
        in_window(&app, &view, t.x + t.w / 2.0, t.y + t.h / 2.0)
    };
    click(&app, middle(3));
    assert_eq!(taken(&asked, &snap), [3]);
    // no landing yet: the Library is shown and usable
    for _ in 0..3 {
        frame(&app, &view);
    }
    assert_eq!((app.get_library_view(), mounted(&app)), (true, 1), "the Library stays shown until the list has landed");
    wheel(&app, -40.0, i_slint_core::input::TouchPhase::Cancelled);
    frame(&app, &view);
    assert_eq!(view.borrow().pos(&app), 40.0, "and it scrolls");
    click(&app, middle(5));
    assert_eq!(taken(&asked, &snap), [5], "and a click on another tile asks for that one");
    // the engine's own landing, then the click's
    roll_open::landed(&weak, own);
    flush();
    assert_eq!((app.get_library_view(), mounted(&app)), (true, 1), "a landing the engine asked for by itself switches nothing");
    app.set_sort_open(true);
    roll_open::landed(&weak, click_s);
    flush();
    assert_eq!(state(&app), by_the_switch, "the click's landing shows the photo view as the switch's Photo half does");
    // the next landing has no click behind it
    view.borrow_mut().frame(&app, None);
    library(&app, true);
    roll_open::landed(&weak, click_s);
    flush();
    assert!(app.get_library_view(), "one click, one switch");
    leave(&app, &view);
}

/// A REFUSAL: the engine answers `Ok(false)`, or an error: nothing changes for the person (the Library stays, a
/// landing after it switches nothing), and one line beginning `library:` goes to the log.
///
/// FALSIFIERS (`roll_open::wire`): set `ASKED` before the engine answers (the landing after a refusal switches); drop
/// a `say` (no line).
#[test]
fn roll_open_a_refusal_changes_nothing_and_is_said_in_the_log() {
    for (answer, tail) in [(0, "refused"), (-1, "no worker")] {
        let app = boot(1280.0, 800.0);
        let tree = Tree::new(vec!["a".into()], 40, None);
        let (view, asked) = wired(&app, &tree, answer);
        library(&app, true);
        until(&app, &mut view.borrow_mut(), 40, true);
        let snap = shown(&view);
        let t = snap.layout.tile_rect(2).unwrap();
        roll_open::SAID.with(|s| s.borrow_mut().clear());
        click(&app, in_window(&app, &view, t.x + t.w / 2.0, t.y + t.h / 2.0));
        assert_eq!(taken(&asked, &snap), [2], "answer {answer}: the engine was asked");
        let said = roll_open::SAID.with(|s| s.borrow().clone());
        assert_eq!(said.len(), 1, "answer {answer}: one line: {said:?}");
        assert!(said[0].starts_with("library: ") && said[0].contains(tail), "answer {answer}: {said:?}");
        roll_open::landed(&app.as_weak(), Ticket { session: 1, request: 1, moving: false });
        frame(&app, &view);
        assert_eq!((app.get_library_view(), mounted(&app)), (true, 1), "answer {answer}: the Library stays");
        leave(&app, &view);
    }
}

/// Keeping only a row number through a reread opens its replacement. Treating a panel
/// row as a roll item on Months/Years drills into a card instead of opening the photo.
#[test]
fn review62_open_follows_owner_and_name_and_uses_photo_rank_on_cards() {
    use crate::roll_model::{card_picture_fixture::Fixture, Node, TimelineLevel};
    use falcon_decode::{Shot, SrcKind};
    let make = |owner: usize, names: &[usize]| {
        let dir = std::path::PathBuf::from(owner.to_string());
        let shots: Vec<_> = names.iter().enumerate().map(|(id, name)| Shot {
            id, name: name.to_string(), has_raw: false, has_jpg: true,
            raw: None, jpg: Some(dir.join(name.to_string()).with_extension("jpg")),
            kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None,
        }).collect();
        Arc::new(RollSnapshot::mark_fixture([(0, Node::saving_fixture(0, dir, &shots))].into()))
    };
    let from = make(1, &[11, 12, 13]);
    let target = from.file_photos().nth(1).unwrap();
    let reordered = make(1, &[12, 13, 11]);
    let gone = make(1, &[11, 13]);
    let foreign = make(2, &[11, 12, 13]);
    let open = |shown: &Arc<RollSnapshot>, photo| {
        let received = std::cell::Cell::new(None);
        roll_open::open_review_with(shown, photo, |s, rank| {
            assert!(Arc::ptr_eq(shown, &s));
            received.set(Some(rank));
            Ok(true)
        });
        received.get()
    };
    assert_eq!(open(&reordered, target), Some(0));
    assert_eq!(open(&gone, target), None);
    assert_eq!(open(&foreign, target), None);
    let mut fixture = Fixture::new(900.0);
    let cards = fixture.snapshot(TimelineLevel::Months);
    let rank = cards.order.photos.len() - 1;
    assert!(rank >= cards.item_count());
    assert_eq!(open(&cards, cards.file_photos().nth(rank).unwrap()), Some(rank));
}

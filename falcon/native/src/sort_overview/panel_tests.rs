//! The Sort menu's folder overview (30 November 2026; the owner's picks "1a, 2a, 3a"): its layout (`layout`,
//! `under`, the marks, the names) and, on the real window under the test rig, where it stands in the menu, what it
//! draws from what it is given, and its line as a handle. Each row names the edit it was seen red under.

use super::super::feed::Bar;
use super::super::row::{labels, layout, marks, under};
use super::*;
use crate::test_rig::{boot, flush, frame, hover, mouse, press, rect, release, E, R};
use crate::ui;
use i_slint_core::input::MouseEvent;
use i_slint_core::items::PointerEventButton;
use i_slint_core::lengths::LogicalPoint;
use std::cell::RefCell;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn bar(name: &str, first_rank: usize, photos: usize, marks: &[(usize, bool)]) -> Bar {
    Bar { name: name.into(), first_rank, photos, marks: marks.to_vec() }
}

/// The picked frame's three folders: 400, 400 and 64 photos, with a few picks and rejects.
fn three() -> Rc<OverviewFeed> {
    Rc::new(OverviewFeed {
        heading: "Harbour".into(),
        total: 864,
        merged: false,
        bars: vec![
            bar("100CANON", 0, 400, &[(20, false), (48, true), (300, false)]),
            bar("101CANON", 400, 400, &[(16, false), (36, true)]),
            bar("iPhone", 800, 64, &[]),
        ],
    })
}

/// FALSIFIER: every bar the same width (`widths[i] = left / n`): the two big folders are no longer six times the small one.
#[test]
fn the_picked_frames_three_folders_stand_as_drawn() {
    let bars = layout(&[400, 400, 64], 374.0, 1.0);
    assert_eq!(bars.len(), 3);
    assert!(near(bars[0].0, 0.0), "the first bar at the row's left edge");
    assert!(near(bars[2].0 + bars[2].1, 374.0), "the last bar ends at the row's right edge");
    for pair in bars.windows(2) {
        assert!(near(pair[1].0 - (pair[0].0 + pair[0].1), 4.0), "the drawn gap of 4 px: {bars:?}");
    }
    // The frame draws 169.4, 169.4 and 27.1: whole pixels here.
    assert!((bars[0].1 - 169.4).abs() <= 1.0 && (bars[1].1 - 169.4).abs() <= 1.0 && (bars[2].1 - 27.1).abs() <= 1.0, "{bars:?}");
    assert_eq!(layout(&[400], 374.0, 1.5), vec![(0.0, 374.0)], "one folder: one bar as wide as the row");
}

/// FALSIFIERS: no least width (`least` 0 in every choice): the folder of 3 photos is under 2 px; the gap kept at 4 px
/// (`wanted` = GAP): 82 bars and 81 gaps need more than the row.
#[test]
fn eighty_two_folders_keep_one_row_with_no_bar_under_two_pixels() {
    let counts: Vec<usize> = (0..82).map(|i| [3, 5000, 40, 700, 12, 1800][i % 6]).collect();
    for scale in [1.0f32, 1.5] {
        let bars = layout(&counts, 374.0, scale);
        assert_eq!(bars.len(), 82);
        assert!(near(bars[0].0, 0.0) && near(bars[81].0 + bars[81].1, 374.0), "scale {scale}: the row is filled, edge to edge");
        let gap = bars[1].0 - (bars[0].0 + bars[0].1);
        assert!((1.0..4.0).contains(&gap), "scale {scale}: the gap shrinks towards 1 px, never under it ({gap})");
        for (i, pair) in bars.windows(2).enumerate() {
            assert!(near(pair[1].0 - (pair[0].0 + pair[0].1), gap), "scale {scale}: one gap for the whole row (after bar {i})");
        }
        for (i, b) in bars.iter().enumerate() {
            assert!(b.1 >= 2.0 - 0.01, "scale {scale}: bar {i} of {} photos is {} px", counts[i], b.1);
            assert!(near((b.0 * scale).round(), b.0 * scale) && near((b.1 * scale).round(), b.1 * scale), "scale {scale}: bar {i} on whole screen pixels");
        }
        assert!(bars[1].1 > bars[5].1 && bars[5].1 > bars[3].1 && bars[3].1 >= bars[2].1, "scale {scale}: a bigger folder has the longer bar");
    }
    // More folders than the row has pixels for: still one row inside the row's width.
    let bars = layout(&vec![10; 600], 374.0, 1.0);
    assert!(bars[599].0 + bars[599].1 <= 374.01);
}

/// FALSIFIER: a gap always goes to the bar on its left (`Some((next - 1, 1.0))` for the whole gap).
#[test]
fn the_pointer_maps_to_the_bar_under_it_and_in_a_gap_to_the_nearer_edge() {
    let bars = [(0.0, 100.0), (104.0, 50.0), (158.0, 20.0)];
    assert_eq!(under(&bars, 25.0), Some((0, 0.25)));
    assert_eq!(under(&bars, 129.0), Some((1, 0.5)));
    assert_eq!(under(&bars, 101.0), Some((0, 1.0)), "nearer the left bar's end");
    assert_eq!(under(&bars, 103.5), Some((1, 0.0)), "nearer the right bar's start");
    assert_eq!(under(&bars, -30.0), Some((0, 0.0)), "left of the row");
    assert_eq!(under(&bars, 900.0), Some((2, 1.0)), "right of the row");
    assert_eq!(under(&[], 5.0), None);
}

/// FALSIFIER: no thinning (every mark pushed): 5000 marks on a bar 100 px wide.
#[test]
fn a_bars_marks_are_thinned_to_one_a_screen_pixel_and_the_later_one_shows() {
    let all: Vec<(usize, bool)> = (0..5000).map(|i| (i, i % 2 == 1)).collect();
    let dense = marks(&Folder { name: "a", photos: 5000, marks: &all }, 100.0, 1.5);
    assert!(dense.len() <= 148 && dense.len() >= 140, "one mark a screen pixel of the marks' travel: {}", dense.len());
    let two = marks(&Folder { name: "a", photos: 5000, marks: &[(10, false), (11, true), (2500, false)] }, 100.0, 1.0);
    assert_eq!(two.len(), 2);
    assert!(two[0].reject && near(two[0].at, 11.0 / 5000.0), "of two on one pixel the later one");
    assert!(!two[1].reject && near(two[1].at, 0.5));
}

/// FALSIFIER: every name kept (the `x < free_from` checks dropped): names drawn over one another.
#[test]
fn a_name_under_the_bars_shows_only_where_it_has_room() {
    let seven = |words: &str| words.chars().count() as f32 * 7.0;
    let feed = three();
    let bars = layout(&[400, 400, 64], 374.0, 1.0);
    let shown = labels(&folders(&feed), &bars, 374.0, seven);
    assert_eq!(shown.len(), 3, "the picked frame's three names all fit");
    assert!(near(shown[0].x, bars[0].0) && near(shown[1].x, bars[1].0), "each at its bar's left edge");
    // "iPhone" + 5 + "64" is wider than its bar: it ends at the row's right edge, as drawn.
    assert!(near(shown[2].x + seven("iPhone") + 5.0 + seven("64"), 374.0));
    assert_eq!((shown[2].name.as_str(), shown[2].count.as_str()), ("iPhone", "64"));
    let many = Rc::new(OverviewFeed {
        heading: "Year".into(),
        total: 82 * 100,
        merged: false,
        bars: (0..82).map(|i| bar(&format!("folder {i:02}"), i * 100, 100, &[])).collect(),
    });
    let bars = layout(&[100; 82], 374.0, 1.0);
    let shown = labels(&folders(&many), &bars, 374.0, seven);
    assert!(shown.len() >= 3 && shown.len() < 10, "a few of 82 names: {}", shown.len());
    for pair in shown.windows(2) {
        let end = pair[0].x + seven(pair[0].name.as_str()) + 5.0 + seven(pair[0].count.as_str());
        assert!(pair[1].x >= end + 8.0 - 0.01, "8 px at least between two names");
    }
    assert!(shown.iter().all(|l| l.x >= 0.0), "no name starts left of the row");
}

// ---- on the window ----

fn overview(app: &MainWindow) -> Option<R> {
    E::find_by_element_type_name(app, "FolderOverview").next().map(|e| rect(&e))
}
fn part(app: &MainWindow, id: &str) -> Vec<R> {
    E::find_by_element_id(app, &format!("FolderOverview::{id}")).map(|e| rect(&e)).collect()
}
fn row(app: &MainWindow, label: &str) -> Option<R> {
    E::find_by_accessible_label(app, label).next().map(|e| rect(&e))
}
fn panel_box(app: &MainWindow) -> R {
    rect(crate::test_rig::find(app, "MainWindow::sortmenu / MenuPanel::panel").first().expect("the Sort menu"))
}
/// The photo view of a list from the Library, the counter's order as given (0: one folder).
fn counted(app: &MainWindow, order: i32) {
    app.set_empty_state(false);
    app.set_library_view(false);
    app.set_library_list(true);
    app.set_list_counter(ui::LibraryCounter { order, text: "612/864".into(), widest_a: "000/864".into(), widest_b: "888/864".into() });
    flush();
}
fn open(app: &MainWindow) {
    app.set_sort_menu_x(700.0);
    app.set_sort_menu_y(3.0);
    app.set_sort_open(true);
    frame(app);
    flush();
}
fn tip(app: &MainWindow) -> ui::Tip<'_> {
    app.global::<ui::Tip>()
}
/// The window with the picked frame's three folders given and the line at the 176th photo of the second.
fn given(w: f32, h: f32) -> (MainWindow, Panel, Rc<OverviewFeed>) {
    let app = boot(w, h);
    counted(&app, 1);
    open(&app);
    let (mut panel, feed) = (Panel::default(), three());
    assert!(panel.give(&app, &feed));
    write_line(&app, &feed, Some((1, 175)));
    frame(&app);
    flush();
    (app, panel, feed)
}
/// Every `sort-overview-seek` the window sends, as (x, phase).
fn seeks(app: &MainWindow) -> Rc<RefCell<Vec<(f32, i32)>>> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = seen.clone();
    app.on_sort_overview_seek(move |x, phase| s.borrow_mut().push((x, phase)));
    seen
}

/// FALSIFIERS: the overview mounted after "Scroll to current" (its two lines moved under that row's rule); the menu
/// 400 px whatever it shows (`sort-menu-width: 400px`): the menu of a window that counts no list is no longer 190.
#[test]
fn the_overview_stands_after_the_order_group_and_before_scroll_to_current() {
    let app = boot(1280.0, 800.0);
    for order in [1, 2] {
        counted(&app, order);
        open(&app);
        let (o, p) = (overview(&app).expect("the overview"), panel_box(&app));
        let (merged, scroll) = (row(&app, "Merged").expect("Merged"), row(&app, "Scroll to current").expect("Scroll to current"));
        assert!(near(p.2, 400.0), "order {order}: the menu is 400 px wide with the overview");
        assert!(near(o.0, p.0) && near(o.2, 400.0), "order {order}: the overview is as wide as the menu");
        assert!(o.1 > merged.1 + merged.3 && o.1 + o.3 < scroll.1, "order {order}: after the order group, before Scroll to current");
        let rule = |from: f32, to: f32| crate::test_rig::all(&app, "MenuSep").into_iter().filter(|s| s.1 >= from - 0.01 && s.1 + s.3 <= to + 0.01).count();
        assert_eq!(rule(merged.1 + merged.3, o.1), 1, "order {order}: one rule between the order group and the overview");
        assert_eq!(rule(o.1 + o.3, scroll.1), 1, "order {order}: one rule between the overview and Scroll to current");
        // The names under the bars only in Folder by folder: the height is the window's own, from the first frame.
        assert!(near(o.3, if order == 1 { 100.0 } else { 82.0 }), "order {order}: {} high", o.3);
        app.set_sort_open(false);
        flush();
    }
    // One folder: no order group (as today), the overview first.
    counted(&app, 0);
    open(&app);
    let (o, p) = (overview(&app).expect("the overview"), panel_box(&app));
    assert!(row(&app, "Merged").is_none());
    assert!(near(o.3, 82.0) && o.1 - p.1 < 4.0, "one folder: the overview is the menu's first row");
    app.set_sort_open(false);
    // No list counted (no counter in the title bar): the menu as it was.
    app.set_library_list(false);
    app.set_ordinary_hud_pos("".into());
    flush();
    open(&app);
    assert!(overview(&app).is_none() && near(panel_box(&app).2, 190.0), "no overview: 190 px, as before");
}

/// The Library's Sort menu has it too (the owner, 30 November 2026: "yes"): in Folder view after the order group
/// and its rule, before the folders' own choices.
///
/// FALSIFIER: the overview only in the photo view (`if root.sort-overview-shown && root.photo-view-shown`).
#[test]
fn the_librarys_sort_menu_has_the_overview_too() {
    let app = boot(1280.0, 800.0);
    app.set_empty_state(false);
    app.set_library_view(true);
    app.set_roll_counter(ui::LibraryCounter { order: 1, text: "612/864".into(), widest_a: "000/864".into(), widest_b: "888/864".into() });
    flush();
    assert!(app.get_folder_order_shown(), "the Library's Folder view with several folders");
    open(&app);
    let o = overview(&app).expect("the overview in the Library's Sort menu");
    let (merged, by_name) = (row(&app, "Merged").expect("Merged"), row(&app, "Folders by name").expect("Folders by name"));
    assert!(near(panel_box(&app).2, 400.0));
    assert!(o.1 > merged.1 + merged.3 && o.1 + o.3 < by_name.1, "after the order group, before the folders' choices");
}

/// FALSIFIERS: `give` writes every time (its `Rc` check dropped): the second call says it wrote; the fill not ended
/// at the line (`filled` 1 for the line's own bar): the second bar's fill is as wide as the bar.
#[test]
fn the_bars_the_fill_and_the_line_are_drawn_from_what_rust_gives() {
    let (app, mut panel, feed) = given(1280.0, 800.0);
    assert!(!panel.give(&app, &feed), "the same Rc again: nothing is rebuilt");
    let o = overview(&app).unwrap();
    let want = layout(&[400, 400, 64], app.get_sort_overview_room(), app.window().scale_factor());
    assert!(near(app.get_sort_overview_room(), 374.0), "the row is the menu less the rows' side padding twice");
    let bars = part(&app, "bar");
    assert_eq!(bars.len(), 3);
    for (b, w) in bars.iter().zip(&want) {
        assert!(near(b.0, o.0 + 13.0 + w.0) && near(b.2, w.1), "a bar where the layout puts it: {b:?} against {w:?}");
        assert!(near(b.1, o.1 + 38.0) && near(b.3, 28.0), "28 high, 38 under the overview's top");
    }
    let marks = E::find_by_element_id(&app, "MarksBar::mark").map(|e| rect(&e)).filter(|m| m.1 > o.1 && m.1 < o.1 + o.3).collect::<Vec<_>>();
    assert_eq!(marks.len(), 5, "the five marks of the three folders");
    assert!(marks.iter().all(|m| near(m.2, 2.0) && near(m.3, 16.0) && near(m.1, o.1 + 44.0)), "2 x 16, centred in the bar: {marks:?}");
    // The line at the 176th photo of the second folder: 175 photos before it.
    let cx = o.0 + 13.0 + want[1].0 + want[1].1 * 175.0 / 400.0;
    let line = part(&app, "line");
    assert_eq!(line.len(), 1);
    assert!(near(line[0].2, 2.0) && near(line[0].3, 40.0) && near(line[0].1, o.1 + 32.0), "the line 2 x 40: {line:?}");
    assert!((line[0].0 + 1.0 - cx).abs() <= 0.5, "centred on the photo's place, on a whole pixel: {} against {cx}", line[0].0 + 1.0);
    let fills = E::find_by_element_id(&app, "MarksBar::fill").map(|e| rect(&e)).filter(|m| m.1 > o.1 && m.1 < o.1 + o.3).collect::<Vec<_>>();
    assert_eq!(fills.len(), 2, "the first bar and the line's own are filled, the third is not");
    assert!(near(fills[0].2, want[0].1), "the bars before the line are filled whole");
    assert!(near(fills[1].2, want[1].1 * 175.0 / 400.0), "the line's bar up to the line");
    let names = part(&app, "name");
    assert!(!names.is_empty());
    // A step: only the line's numbers are written.
    write_line(&app, &feed, Some((2, 0)));
    frame(&app);
    flush();
    let line = part(&app, "line");
    assert!((line[0].0 + 1.0 - (o.0 + 13.0 + want[2].0)).abs() <= 0.5, "the line at the third bar's first photo");
    // Closed: the lists are emptied once.
    panel.close(&app);
    frame(&app);
    flush();
    assert!(part(&app, "bar").is_empty() && part(&app, "line").is_empty(), "closed: no bars, no line");
    assert_eq!(app.get_sort_overview_line_bar(), -1);
}

/// 2a: the pointer on the line makes it 4 px and shows the folder's own numbers; a press on it holds it, a press
/// elsewhere on a bar jumps, and the menu stays open through all of it, also when the pointer is let go outside.
///
/// FALSIFIERS: a press on the line sent as a press on a bar (`root.seek(self.mouse-x, 0)` for both); the release
/// not sent (`root.seek(self.mouse-x, 3)` dropped); the tooltip's count the whole list's (`root.total` for the
/// folder's `photos`).
#[test]
fn the_line_is_a_handle_and_a_press_on_a_bar_jumps() {
    let (app, _panel, _feed) = given(1280.0, 800.0);
    let seen = seeks(&app);
    let (o, line) = (overview(&app).unwrap(), part(&app, "line")[0]);
    let left = o.0 + 13.0;
    // The pointer exactly on the line's centre (the drawn line stands on whole pixels, up to half a pixel beside it).
    let second = layout(&[400, 400, 64], app.get_sort_overview_room(), 1.0)[1];
    let (cx, cy) = (left + second.0 + second.1 * 175.0 / 400.0, line.1 + 20.0);
    let same = |seen: &[(f32, i32)], want: &[(f32, i32)]| seen.len() == want.len() && seen.iter().zip(want).all(|(s, w)| near(s.0, w.0) && s.1 == w.1);
    hover(&app, cx, cy);
    let hot = part(&app, "line")[0];
    assert!(near(hot.2, 4.0) && (hot.0 + 2.0 - cx).abs() <= 0.5, "the pointer on the line: 4 px wide, on the same centre: {hot:?}");
    assert_eq!(tip(&app).get_text(), "101CANON · 176 of 400", "the folder's own numbers");
    assert!((tip(&app).get_cx() - cx).abs() <= 0.5 && near(tip(&app).get_cy(), line.1 + 40.0 + 3.0), "under the line, centred on it");
    assert!(!tip(&app).get_now() && !tip(&app).get_above() && !tip(&app).get_left(), "at rest it waits as every tooltip");
    assert!(app.get_sort_overview_hot(), "the menu's scroll body stands still under the pointer");
    // A press on the line holds it.
    press(&app, cx, cy);
    assert!(same(&seen.borrow(), &[(cx - left, 1)]), "a press on the line is the hold: {:?}", seen.borrow());
    assert!(tip(&app).get_now(), "held: the tooltip shows at once");
    mouse(&app, MouseEvent::Moved { position: LogicalPoint::new(cx + 30.0, cy + 60.0), touch_finger_id: 0 });
    assert!(same(&seen.borrow()[1..], &[(cx + 30.0 - left, 2)]), "a move while held, also below the band: {:?}", seen.borrow());
    assert!(near(part(&app, "line")[0].2, 4.0), "held: the line keeps its 4 px away from the pointer");
    release(&app, cx + 30.0, cy + 60.0);
    assert!(same(&seen.borrow()[2..], &[(cx + 30.0 - left, 3)]), "the release: {:?}", seen.borrow());
    assert!(app.get_sort_open(), "the menu stays open after a drag");
    // A press and a release with no movement on the line: the hold and the release, nothing between.
    seen.borrow_mut().clear();
    hover(&app, cx, cy);
    press(&app, cx, cy);
    release(&app, cx, cy);
    assert!(same(&seen.borrow(), &[(cx - left, 1), (cx - left, 3)]), "{:?}", seen.borrow());
    // A press elsewhere on a bar jumps there.
    seen.borrow_mut().clear();
    let far = left + 40.0;
    hover(&app, far, cy);
    assert!(near(part(&app, "line")[0].2, 2.0), "the pointer on a bar, away from the line: the line at rest");
    assert_eq!(tip(&app).get_text(), "", "and no tooltip");
    press(&app, far, cy);
    assert_eq!(seen.borrow().as_slice(), [(40.0, 0)], "a press on a bar");
    // Let go far outside the menu: the release is sent and the menu stays.
    mouse(&app, MouseEvent::Moved { position: LogicalPoint::new(100.0, 700.0), touch_finger_id: 0 });
    release(&app, 100.0, 700.0);
    assert_eq!(seen.borrow().last().map(|s| s.1), Some(3));
    assert!(app.get_sort_open(), "letting go outside the menu does not close it");
    assert!(!app.get_sort_overview_hot(), "nothing held, the pointer away: the menu scrolls by a drag again");
    // The 6 px above and below the bars belong to the line only.
    seen.borrow_mut().clear();
    hover(&app, far, o.1 + 34.0);
    press(&app, far, o.1 + 34.0);
    release(&app, far, o.1 + 34.0);
    assert!(seen.borrow().is_empty(), "a press beside the line, above the bars: nothing");
}

/// TRAP 1: in a menu cut at the window's bottom the scroll body would hold a press back 100 ms and take the drag
/// after 8 px up or down. Under the bars it does neither.
///
/// FALSIFIER: the Sort menu without `still: root.sort-overview-hot`: the press arrives late and the drag is lost.
#[test]
fn the_scroll_body_never_delays_the_press_nor_takes_the_drag() {
    let (app, _panel, _feed) = given(1280.0, 300.0);
    let p = panel_box(&app);
    assert!(p.3 < 300.0 - 44.0, "the menu is cut at the window's bottom: {p:?}");
    let seen = seeks(&app);
    let line = part(&app, "line")[0];
    let (cx, cy) = (line.0 + 1.0, line.1 + 20.0);
    hover(&app, cx, cy);
    let w = i_slint_core::window::WindowInner::from_pub(app.window());
    w.process_mouse_input(MouseEvent::Pressed { position: LogicalPoint::new(cx, cy), button: PointerEventButton::Left, click_count: 1, touch_finger_id: 0 });
    assert_eq!(seen.borrow().len(), 1, "the press reaches the line in the same instant");
    for dy in [10.0, 25.0, 40.0] {
        w.process_mouse_input(MouseEvent::Moved { position: LogicalPoint::new(cx + dy, cy + dy), touch_finger_id: 0 });
    }
    flush();
    assert_eq!(seen.borrow().iter().map(|s| s.1).collect::<Vec<_>>(), [1, 2, 2, 2], "the drag stays the line's, however far down the hand drifts");
    w.process_mouse_input(MouseEvent::Released { position: LogicalPoint::new(cx + 40.0, cy + 40.0), button: PointerEventButton::Left, click_count: 1, touch_finger_id: 0 });
    flush();
    assert_eq!(seen.borrow().last().map(|s| s.1), Some(3));
}

/// TRAP 3: the menu can go mid-drag (Escape, a folder swap, a sort pick) and its elements run no handler then.
///
/// FALSIFIER: `changed sort-open` clears nothing of the overview's: the tooltip stays on screen with no menu.
#[test]
fn closing_the_menu_mid_drag_leaves_no_tooltip_and_no_hold() {
    let (app, _panel, _feed) = given(1280.0, 800.0);
    let line = part(&app, "line")[0];
    let (cx, cy) = (line.0 + 1.0, line.1 + 20.0);
    hover(&app, cx, cy);
    press(&app, cx, cy);
    assert_eq!(tip(&app).get_text(), "101CANON · 176 of 400");
    assert!(tip(&app).get_cy() > 0.0 && app.get_sort_overview_hot() && app.get_sort_overview_tip() != "");
    app.set_sort_open(false);
    frame(&app);
    flush();
    assert_eq!(tip(&app).get_text(), "", "no tooltip without its menu");
    assert!(near(tip(&app).get_cy(), 0.0) && !tip(&app).get_now(), "the tooltip's place and its at-once flag are handed back");
    assert!(!app.get_sort_overview_hot() && app.get_sort_overview_tip() == "");
}

/// Review of 30 November 2026, 1: with 82 folders most bars are a few pixels wide, so a press on the line 3 px beside
/// its centre is over the next folder's bar. The hold must still start on the line's own bar and place, and a release
/// with no movement must land there.
///
/// FALSIFIER: the pointer's distance from the line not taken off (`root.grab-dx = 0px` at the press).
#[test]
fn a_press_beside_the_line_on_a_narrow_bar_holds_the_lines_own_place() {
    let app = boot(1280.0, 800.0);
    counted(&app, 1);
    open(&app);
    let counts: Vec<usize> = (0..82).map(|i| [3, 5000, 40, 700, 12, 1800][i % 6]).collect();
    let feed = Rc::new(OverviewFeed {
        heading: "Year".into(),
        total: counts.iter().sum(),
        merged: false,
        bars: counts.iter().enumerate().map(|(i, &n)| bar(&format!("folder {i:02}"), 0, n, &[])).collect(),
    });
    let mut panel = Panel::default();
    assert!(panel.give(&app, &feed));
    // The photo on screen is the second of a folder of 3: a bar 2 px wide.
    write_line(&app, &feed, Some((6, 1)));
    frame(&app);
    flush();
    let seen = seeks(&app);
    let (o, line) = (overview(&app).unwrap(), part(&app, "line")[0]);
    let (cx, cy) = (line.0 + 1.0, line.1 + 20.0);
    let left = o.0 + 13.0;
    assert_ne!(panel.under(cx + 3.0 - left).map(|u| u.0), Some(6), "3 px beside the line is another folder's bar");
    hover(&app, cx + 3.0, cy);
    press(&app, cx + 3.0, cy);
    release(&app, cx + 3.0, cy);
    let seen = seen.borrow();
    assert_eq!(seen.iter().map(|s| s.1).collect::<Vec<_>>(), [1, 3], "the hold and the release");
    assert!(near(seen[0].0, seen[1].0), "the release at the hold's own x: {seen:?}");
    assert!((seen[0].0 - (cx - left)).abs() <= 0.6, "which is the line's centre, not the pointer's place: {seen:?}");
    assert_eq!(panel.under(seen[0].0).map(|u| u.0), Some(6), "so the data gets the line's own bar");
}

/// Review of 30 November 2026, 2: a press on the line within the hover's 0.6 s wait must show the tooltip at once
/// (the fade that the hover started keeps its wait).
///
/// FALSIFIER: the tooltip's opacity and visibility follow the fade alone (`opacity: self.reveal`).
#[test]
fn a_press_on_the_line_shows_the_tooltip_at_once_also_within_the_hovers_wait() {
    let (app, _panel, _feed) = given(1280.0, 800.0);
    let line = part(&app, "line")[0];
    let (cx, cy) = (line.0 + 1.0, line.1 + 20.0);
    hover(&app, cx, cy);
    assert_eq!(tip(&app).get_text(), "101CANON · 176 of 400");
    assert!(!app.get_tip_shown(), "under the pointer the tooltip waits");
    press(&app, cx, cy);
    assert!(app.get_tip_shown(), "held: the tooltip is on screen in the same instant");
    release(&app, cx, cy);
    assert!(!app.get_tip_shown(), "let go at once: it waits again as at rest");
}

/// Review of 30 November 2026, 3: the Library's Timeline keeps the counter's "Folder by folder" but has one bar and
/// no names, so the overview has no names' band there.
///
/// FALSIFIER: the band follows the order alone (`labelled: root.order-in-use == 1`).
#[test]
fn the_timeline_has_no_names_band_under_its_one_bar() {
    let app = boot(1280.0, 800.0);
    app.set_empty_state(false);
    app.set_library_view(true);
    app.set_roll_counter(ui::LibraryCounter { order: 1, text: "612/864".into(), widest_a: "000/864".into(), widest_b: "888/864".into() });
    flush();
    open(&app);
    assert!(near(overview(&app).expect("the overview").3, 100.0), "Folder view with several folders: the names' band");
    app.set_roll_timeline(true);
    frame(&app);
    flush();
    assert!(app.get_date_sort_only() && app.get_order_in_use() == 1, "the Timeline, the counter still Folder by folder");
    assert!(near(overview(&app).expect("the overview").3, 82.0), "the Timeline: no names' band");
}

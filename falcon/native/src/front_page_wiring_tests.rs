//! THE FRONT PAGE IN THE WINDOW (`front_page_view.rs`, toolbar.slint; 29 November 2026): the title bar's Back and
//! Forward (their place, their tooltips, their presses, and their room counted where Rust decides the row), the Photo | Library switch on
//! a front page, and the page's feeder on temporary folders of generated files and the real folder facts service
//! (the cards fill in; leaving the page drops the feeder; Back restores the scroll place). Rig tests (no window).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model};

use super::*;
use crate::folder_opening::front_nav;
use crate::test_rig::{all, boot, boot_photo, click, even, find, flush, hover, rect};

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// A window on the title bar's way `way` (0 "Today", 1 "Glass pills", 2 "Dark pills"; `glass` off: legacy blur) with a
/// front page open on "2026/Coast" whose Back leads back to "2026" (`back`; else nowhere) and Forward nowhere; in the
/// Library on that folder when `library`.
fn bar(glass: bool, way: i32, back: bool) -> ui::MainWindow {
    bar_in(glass, way, back, false)
}

fn bar_in(glass: bool, way: i32, back: bool, library: bool) -> ui::MainWindow {
    let app = boot(1440.0, 900.0);
    crate::glass_trial::init_tb_glass(&app);
    app.set_glass_on(glass);
    app.set_stage_under_on(glass);
    app.set_title_bar_way(way);
    app.set_empty_state(true);
    app.set_count_all(0);
    app.set_path_text("D:/2026".into());
    app.set_front_page_folder("D:/2026/Coast".into());
    app.set_front_page_name("Coast".into());
    app.set_nav_back_on(back);
    app.set_nav_back_label(if back { "2026".into() } else { "".into() });
    app.set_library_view(library);
    hover(&app, 100.0, 300.0);
    app
}

/// BACK AND FORWARD IN THE TITLE BAR: one control of two square slices (26 x 26 in real pixels, in both looks), ALWAYS
/// there (the owner: "always show but dimmed when nowhere to go"), FIRST in the row, the row's own gap before the
/// Photo | Library switch, on a front page and in the Library; with nowhere to go both halves dimmed (no tooltip, a
/// press does nothing); Back's tooltip "Back to 2026" and its press `nav-back`; Forward dimmed, then usable ("Forward
/// to Coast", `nav-forward`). Its room is in the path piece's reservation (`TbRow.avail`, which Rust decides the row of
/// folders in: the bar's band less the cluster's 324 px, the Library button's room and the pair and its gap), in every
/// way of the bar and in legacy blur.
///
/// FALSIFIERS (each seen red once): `- self.nav-room` dropped from `pill-cap` (toolbar.slint: the room Rust is given
/// does not shrink); `if (root.hot-on)` dropped from `NavPair`'s press (hud.slint: the dimmed Forward goes).
#[test]
fn back_and_forward_stand_first_in_both_views_and_their_room_is_counted() {
    for (glass, way, library) in [(true, 0, false), (true, 1, false), (true, 2, false), (false, 0, false), (true, 0, true), (false, 0, true)] {
        let what = format!("glass {glass}, way {way}, Library {library}");
        let (backs, forwards) = (Rc::new(RefCell::new(0)), Rc::new(RefCell::new(0)));
        let (w, gap) = (2.0 * even(26.0, 1.0), if glass { 6.0 } else { 8.0 });
        // Nowhere to go: the control stands, both halves dimmed.
        let start = bar_in(glass, way, false, library);
        let found = find(&start, "MainToolbar::navpair");
        assert!(!found.is_empty(), "{what}: the control is always there");
        let b = rect(&found[0]);
        start.on_nav_back({ let f = backs.clone(); move || *f.borrow_mut() += 1 });
        let (y, left, right) = (b.1 + b.3 / 2.0, b.0 + b.2 / 4.0, b.0 + b.2 * 3.0 / 4.0);
        hover(&start, left, y);
        assert_eq!(start.global::<ui::Tip>().get_text(), "", "{what}: a dimmed Back says nothing");
        click(&start, left, y);
        assert_eq!(*backs.borrow(), 0, "{what}: a dimmed Back does nothing");
        let app = bar_in(glass, way, true, library);
        let b = rect(&find(&app, "MainToolbar::navpair")[0]);
        let switch = all(&app, "ViewSwitch")[0];
        assert!(near(b.2, w) && near(b.3, even(26.0, 1.0)), "{what}: two squares, {w} wide ({b:?})");
        assert!(near(b.0 + b.2 + gap, switch.0), "{what}: first, the row's gap before the switch ({b:?}, {switch:?})");
        let band = rect(&find(&app, "MainToolbar::hudclip")[0]).2;
        let avail = app.global::<ui::TbRow>().get_avail();
        assert!(near(avail, band - 324.0 - 46.0 - (w + gap)), "{what}: the room Rust decides the row in, {avail}, is the band {band} less 324, 46 and the pair and its gap {}", w + gap);
        // Back: its tooltip and its press.
        app.on_nav_back({ let f = backs.clone(); move || *f.borrow_mut() += 1 });
        app.on_nav_forward({ let f = forwards.clone(); move || *f.borrow_mut() += 1 });
        hover(&app, left, y);
        assert_eq!(app.global::<ui::Tip>().get_text(), "Back to 2026", "{what}: Back's tooltip");
        click(&app, left, y);
        assert_eq!(*backs.borrow(), 1, "{what}: Back's press");
        // Forward with nowhere to go: dimmed, no tooltip, nothing on a press.
        hover(&app, right, y);
        assert_eq!(app.global::<ui::Tip>().get_text(), "", "{what}: a dimmed Forward says nothing");
        click(&app, right, y);
        assert_eq!(*forwards.borrow(), 0, "{what}: a dimmed Forward does nothing");
        // Forward with a place ahead.
        app.set_nav_forward_on(true);
        app.set_nav_forward_label("Coast".into());
        hover(&app, left, y);
        hover(&app, right, y);
        assert_eq!(app.global::<ui::Tip>().get_text(), "Forward to Coast", "{what}: Forward's tooltip");
        click(&app, right, y);
        assert_eq!(*forwards.borrow(), 1, "{what}: Forward's press");
    }
}

/// BACK AND FORWARD ON THE MAC'S OWN TITLE BAR (Codex review 138, finding 3). With the Mac's normal title bar the bar a
/// person sees is the same `MainToolbar` in a window of its own (`MacToolbarWindow`), fed by the window's
/// `toolbar-state` and sending its presses to the window's `toolbar-action`, as the app wires it
/// (`mac_experiment_native::create_full_bar`). With a place behind, Back there is usable: its tooltip says where it goes
/// and its press reaches the window's same `nav-back`; Forward with nowhere to go is dimmed and does nothing, and once
/// there is a place ahead its press reaches `nav-forward`; under a blocking dialog a press does nothing.
///
/// FALSIFIER (main_window.slint): drop the four `nav-*` members of `toolbar-state` (the Mac bar's pair stays dimmed: no
/// tooltip and a press does nothing).
#[test]
fn back_and_forward_work_on_the_macs_own_title_bar() {
    use i_slint_core::input::MouseEvent;
    use i_slint_core::items::PointerEventButton;
    use i_slint_core::lengths::LogicalPoint;
    let app = bar(true, 0, true);
    app.set_is_mac(true);
    let mac = ui::MacToolbarWindow::new().expect("the Mac toolbar window");
    mac.window().set_size(slint::LogicalSize::new(1440.0, 44.0));
    mac.set_host_width(1440.0);
    mac.set_host_height(44.0);
    mac.set_state(app.get_toolbar_state());
    let aw = app.as_weak();
    mac.on_action(move |a, x, y| aw.unwrap().invoke_toolbar_action(a, x, y));
    flush();
    let (backs, forwards) = (Rc::new(RefCell::new(0)), Rc::new(RefCell::new(0)));
    app.on_nav_back({ let f = backs.clone(); move || *f.borrow_mut() += 1 });
    app.on_nav_forward({ let f = forwards.clone(); move || *f.borrow_mut() += 1 });
    let found = i_slint_backend_testing::ElementHandle::find_by_element_id(&mac, "MainToolbar::navpair").collect::<Vec<_>>();
    assert!(!found.is_empty(), "the Mac bar has the control");
    let b = rect(&found[0]);
    let (y, left, right) = (b.1 + b.3 / 2.0, b.0 + b.2 / 4.0, b.0 + b.2 * 3.0 / 4.0);
    // The pointer onto a half (its tooltip, read before the press, which clears it), then a press there.
    let press = |x: f32| {
        let w = i_slint_core::window::WindowInner::from_pub(mac.window());
        let (position, button) = (LogicalPoint::new(x, y), PointerEventButton::Left);
        w.process_mouse_input(MouseEvent::Moved { position, touch_finger_id: 0 });
        flush();
        let tip = mac.get_tip_text();
        w.process_mouse_input(MouseEvent::Pressed { position, button, click_count: 1, touch_finger_id: 0 });
        w.process_mouse_input(MouseEvent::Released { position, button, click_count: 1, touch_finger_id: 0 });
        flush();
        tip
    };
    assert_eq!(press(left), "Back to 2026", "Back's tooltip on the Mac bar");
    assert_eq!(*backs.borrow(), 1, "Back's press on the Mac bar");
    assert_eq!(press(right), "", "a dimmed Forward says nothing");
    assert_eq!(*forwards.borrow(), 0, "a dimmed Forward does nothing");
    app.set_nav_forward_on(true);
    app.set_nav_forward_label("Coast".into());
    mac.set_state(app.get_toolbar_state());
    flush();
    press(left);
    assert_eq!(press(right), "Forward to Coast", "Forward's tooltip on the Mac bar");
    assert_eq!((*backs.borrow(), *forwards.borrow()), (2, 1), "Forward's press on the Mac bar");
    crate::test_rig::ask_confirm(&app, crate::confirm_dialog::ConfirmKind::CopyPicks);
    press(left);
    assert_eq!(*backs.borrow(), 2, "under a blocking dialog a press does nothing");
}

/// THE SWITCH ON A FRONT PAGE: the Photo | Library switch stands in the row (not the Library button, which needs photos
/// to count), and its Library half opens the Library; the row's folders stay live (the path piece's pointer area is on).
///
/// FALSIFIERS (toolbar.slint, each seen red): `|| root.front-page` dropped from `switch-mount`; the switch's
/// `else if (lib && !root.library-view)` arm removed (its Library half does nothing).
#[test]
fn the_switch_stands_on_a_front_page_and_its_library_half_opens_the_library() {
    let app = bar(true, 1, true);
    assert!(app.get_front_page_open());
    let switch = all(&app, "ViewSwitch");
    assert_eq!(switch.len(), 1, "the switch stands in the row");
    assert!(!app.get_library_view());
    let s = switch[0];
    click(&app, s.0 + s.2 * 0.75, s.1 + s.3 / 2.0);
    assert!(app.get_library_view(), "its Library half opens the Library on the page's folder");
}

/// A temporary folder of this test's own, removed when the test ends.
pub(super) struct Scratch(pub(super) PathBuf);
impl Scratch {
    pub(super) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!("falcon-frontpage-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A generated picture, 2 x 1.
pub(super) fn png(path: &Path, rgb: [u8; 3]) {
    let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), 2, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header().unwrap().write_image_data(&rgb.repeat(2)).unwrap();
}

/// A year: "a photos" (three pictures), "b folders" (two folders of pictures), "c both" (one picture and a folder of
/// pictures), "d empty" (nothing), and `more` folders of one picture each.
fn year(root: &Path, more: usize) {
    let make = |dir: &Path, shots: usize| {
        std::fs::create_dir_all(dir).unwrap();
        for i in 0..shots {
            png(&dir.join(format!("shot{i}.png")), [40 * (i as u8 + 1), 90, 160]);
        }
    };
    make(&root.join("a photos"), 3);
    make(&root.join("b folders").join("one"), 2);
    make(&root.join("b folders").join("two"), 1);
    make(&root.join("c both"), 1);
    make(&root.join("c both").join("inner"), 2);
    make(&root.join("d empty"), 0);
    for i in 0..more {
        make(&root.join(format!("e{i:02}")), 1);
    }
}

pub(super) fn service() -> crate::folder_facts::FolderFacts {
    crate::folder_facts::FolderFacts::for_test()
}

pub(super) fn tick(app: &ui::MainWindow, facts: &crate::folder_facts::FolderFacts, front: &RefCell<front_nav::State>) {
    super::tick(app, facts, front, false);
}

pub(super) fn cards(app: &ui::MainWindow) -> Vec<ui::FrontCard> {
    app.get_front_cards().iter().collect()
}

/// The tick's and the frame's own steps, until `done` (30 s at most: the service works on its own threads).
fn until(app: &ui::MainWindow, facts: &crate::folder_facts::FolderFacts, what: &str, mut done: impl FnMut(&[ui::FrontCard]) -> bool) -> Vec<ui::FrontCard> {
    let limit = Instant::now() + Duration::from_secs(30);
    loop {
        tick(app, facts, &Default::default());
        before_render(app);
        flush();
        let c = cards(app);
        if done(&c) {
            return c;
        }
        assert!(Instant::now() < limit, "{what}: not within 30 s ({:?})", c.iter().map(|c| (c.line.name.to_string(), c.look)).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// THE CARDS FILL IN, AND LEAVING THE PAGE DROPS THE FEEDER: with a year's front page open, the window holds its four
/// folders' cards in the app's name order, first by name only, then each in its look as its facts arrive (photos only,
/// folders only, both, "No photos") with its count line; a picture becomes a cover. The detail line counts the folders.
/// While the feeder has work the tick's live work holds it. When the page's folder is no longer accepted the feeder
/// is dropped and the window holds no card.
///
/// FALSIFIERS (front_page_view.rs, each seen red): `view.dirty |= view.feeder.tick();` → `view.feeder.tick();` (the
/// cards never fill in); `if slot.take().is_some()` → `if false` (the old page's cards stay).
#[test]
fn the_cards_fill_in_and_leaving_the_page_drops_the_feeder() {
    let scratch = Scratch::new();
    year(&scratch.0, 0);
    let (app, facts) = (boot_photo(1600.0, 1000.0), service());
    app.set_empty_state(true);
    app.set_front_page_folder(scratch.0.to_string_lossy().as_ref().into());
    tick(&app, &facts, &Default::default());
    assert_eq!(open_folder().as_deref(), Some(scratch.0.as_path()), "the feeder opens with the page");
    let named = until(&app, &facts, "the names", |c| c.len() == 4);
    assert_eq!(named.iter().map(|c| c.line.name.to_string()).collect::<Vec<_>>(), ["a photos", "b folders", "c both", "d empty"]);
    let full = until(&app, &facts, "every card's look", |c| c.iter().map(|c| c.look).collect::<Vec<_>>() == [1, 2, 3, 4]);
    assert_eq!(full.iter().map(|c| c.count.to_string()).collect::<Vec<_>>(), ["3 photos", "2 folders", "1 photo · 1 folder", ""]);
    assert_eq!(app.get_front_detail(), "4 folders");
    until(&app, &facts, "a cover", |c| c[0].covers.iter().any(|s| s.state == 1));
    let drawn = find(&app, "FrontPage::card");
    assert_eq!(drawn.len(), 4, "the page draws them");
    app.set_front_page_folder("".into());
    tick(&app, &facts, &Default::default());
    assert!(open_folder().is_none() && cards(&app).is_empty() && !pending(), "leaving the page drops the feeder");
}

/// BACK RESTORES THE SCROLL PLACE: a page of many cards opened by Back (`front_nav`'s landing of a trip with a scroll
/// place, as `folder_opening` lands it) stands at that place once its cards are laid out, though the page was shorter
/// than that when it opened; the person's own scroll then ends it.
///
/// FALSIFIER (front_page_view.rs, seen red): `view.restore = Some(place);` → `view.restore = None;` in `tick`.
#[test]
fn back_restores_the_scroll_place_once_the_cards_are_laid_out() {
    let scratch = Scratch::new();
    year(&scratch.0, 16);
    let (app, facts) = (boot_photo(640.0, 600.0), service());
    app.set_empty_state(true);
    let state = RefCell::new(front_nav::State::default());
    let trip = front_nav::Trip { restore: Some(1500.0), ..front_nav::Trip::default() };
    state.borrow_mut().resolved(7, trip);
    state.borrow_mut().land(7, true);
    app.set_front_page_folder(scratch.0.to_string_lossy().as_ref().into());
    let limit = Instant::now() + Duration::from_secs(30);
    loop {
        tick(&app, &facts, &state);
        before_render(&app);
        flush();
        if near(app.get_front_scroll_y(), -1500.0) {
            break;
        }
        assert!(Instant::now() < limit, "the place is not restored: {} of {}", app.get_front_scroll_y(), app.get_front_content_h());
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(state.borrow_mut().take_restored_scroll().is_none(), "taken once");
    assert!(app.get_front_content_h() > 1500.0 + 600.0, "a page that long");
    // The person's own scroll: the page stays where they put it.
    app.set_front_scroll_y(-200.0);
    for _ in 0..5 {
        tick(&app, &facts, &Default::default());
        before_render(&app);
        flush();
    }
    assert!(near(app.get_front_scroll_y(), -200.0), "the person's place is kept");
    app.set_front_page_folder("".into());
    tick(&app, &facts, &Default::default());
}

/// The tick's and the frame's own steps with the Back record `front`, until the feeder has nothing left to do.
pub(super) fn settle(app: &ui::MainWindow, facts: &crate::folder_facts::FolderFacts, front: &RefCell<front_nav::State>) {
    let limit = Instant::now() + Duration::from_secs(30);
    loop {
        tick(app, facts, front);
        before_render(app);
        flush();
        if !pending() {
            return;
        }
        assert!(Instant::now() < limit, "the page never settled");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// THE PLACE NEVER STAYS PAST THE PAGE'S END: a page scrolled deep in one column (a window half a 1080p screen wide),
/// then the window made wide enough for four columns: the page stands at its new end, not past it where nothing is
/// drawn.
///
/// FALSIFIER (front_page_view.rs, seen red): `if scroll > end + 0.5 {` → `if false {` in `View::refresh`.
#[test]
fn a_wider_window_brings_a_place_past_the_end_back_to_the_end() {
    let scratch = Scratch::new();
    year(&scratch.0, 16);
    let (app, facts) = (boot_photo(640.0, 600.0), service());
    app.set_empty_state(true);
    let front = RefCell::new(front_nav::State::default());
    app.set_front_page_folder(scratch.0.to_string_lossy().as_ref().into());
    settle(&app, &facts, &front);
    let deep = app.get_front_content_h() - app.get_stage_h();
    assert!(deep > 3000.0, "a long page in one column ({deep})");
    app.set_front_scroll_y(-deep);
    settle(&app, &facts, &front);
    app.window().set_size(slint::LogicalSize::new(2560.0, 600.0));
    flush();
    settle(&app, &facts, &front);
    let end = (app.get_front_content_h() - app.get_stage_h()).max(0.0);
    assert!(end < deep - 1000.0, "the wide page is shorter ({end} < {deep})");
    assert!(near(-app.get_front_scroll_y(), end), "the place is the new end: {} of {end}", -app.get_front_scroll_y());
    app.set_front_page_folder("".into());
    tick(&app, &facts, &front);
}

/// Going into a card of the page `page`, left at `scroll`, as `folder_opening` lands it (the card's folder has photos
/// of its own: no page there) and the tick's look (`front_nav::look_at_window`) puts both places into the chain.
fn enter(app: &ui::MainWindow, facts: &crate::folder_facts::FolderFacts, front: &RefCell<front_nav::State>, page: &Path, scroll: f32, id: u64) {
    front.borrow_mut().history.see(front_nav::Place::front(page, scroll));
    front.borrow_mut().resolved(id, front_nav::Trip::default());
    front.borrow_mut().land(id, false);
    app.set_front_page_folder("".into());
    front.borrow_mut().history.see(front_nav::Place::photo(&page.join("entered"), None));
    tick(app, facts, front);
}

/// Back to the page `page`, as `folder_opening` lands it, and its first frame.
fn back(app: &ui::MainWindow, facts: &crate::folder_facts::FolderFacts, front: &RefCell<front_nav::State>, page: &Path, id: u64) {
    let place = front.borrow_mut().history.go(false).expect("a place to go back to");
    front.borrow_mut().resolved(id, front_nav::Trip { restore: Some(place.scroll), ..front_nav::Trip::default() });
    front.borrow_mut().land(id, true);
    app.set_front_page_folder(page.to_string_lossy().as_ref().into());
    front.borrow_mut().history.see(place);
    tick(app, facts, front);
    before_render(app);
    flush();
}

fn shown(app: &ui::MainWindow) -> Vec<(String, i32)> {
    cards(app).iter().map(|c| (c.line.name.to_string(), c.look)).collect()
}

#[test]
fn front_page_activation_refreshes_the_shown_cards_in_place() {
    let scratch = Scratch::new();
    year(&scratch.0, 0);
    let (app, facts) = (boot_photo(640.0, 900.0), service());
    let front = RefCell::new(front_nav::State::default());
    app.set_empty_state(true);
    app.set_front_page_folder(scratch.0.to_string_lossy().as_ref().into());
    settle(&app, &facts, &front);
    app.set_front_scroll_y(-100.0);
    settle(&app, &facts, &front);
    assert!(app.get_front_page_open());
    assert!(near(app.get_front_scroll_y(), -100.0));
    let before = cards(&app);
    assert_eq!(before.len(), 4);
    assert!(before[2].covers.iter().any(|slot| slot.state == 1));
    assert!(before[2].blocks.iter().any(|block| block.kind != 0));
    let listed = facts.listing_count();

    let changed = scratch.0.join("a photos");
    png(&changed.join("shot3.png"), [60, 70, 80]);
    std::fs::write(changed.join(crate::support::SELECTION_FILE), br#"{"photos":{"shot0":{"flag":true}}}"#).unwrap();
    let new = scratch.0.join("f new");
    std::fs::create_dir(&new).unwrap();
    png(&new.join("shot0.png"), [10, 20, 30]);
    settle(&app, &facts, &front);
    assert_eq!(cards(&app)[0].line.photos, 3, "idle ticks keep the old count");

    app.set_library_view(true);
    assert!(!app.get_front_page_open());
    super::tick(&app, &facts, &front, true);
    settle(&app, &facts, &front);
    assert_eq!(facts.listing_count(), listed, "activation under the Library starts no request");
    app.set_library_view(false);
    assert!(app.get_front_page_open());
    settle(&app, &facts, &front);
    let before = cards(&app);
    super::tick(&app, &facts, &front, true);
    let first = cards(&app);
    assert_eq!((first[0].line.photos, first[0].line.picks), (3, 0));
    assert_eq!(first[0].covers, before[0].covers);
    settle(&app, &facts, &front);

    let after = cards(&app);
    assert_eq!((after[0].line.photos, after[0].line.picks), (4, 1));
    assert_eq!(after[4].line.name, "f new");
    assert_eq!(after[4].line.photos, 1);
    assert!(near(app.get_front_scroll_y(), -100.0));
    for (old, current) in before[1..].iter().zip(&after[1..]) {
        assert!(old.covers == current.covers && old.blocks == current.blocks, "{} was rewritten", old.line.name);
    }
    assert_eq!(facts.listing_count() - listed, 3, "the parent, changed card, and new card");
}

#[test]
fn front_page_activation_does_not_stack() {
    let scratch = Scratch::new();
    year(&scratch.0, 0);
    let (app, facts) = (boot_photo(1600.0, 1000.0), service());
    let front = RefCell::new(front_nav::State::default());
    app.set_empty_state(true);
    app.set_front_page_folder(scratch.0.to_string_lossy().as_ref().into());
    settle(&app, &facts, &front);
    let ticket = || VIEW.with(|view| view.borrow().as_ref().unwrap().feeder.ticket_id());
    let initial = ticket();
    super::tick(&app, &facts, &front, true);
    let refreshing = ticket();
    assert_ne!(refreshing, initial, "the first activation starts a request");
    assert!(pending(), "the first refresh is still pending");
    super::tick(&app, &facts, &front, true);
    assert_eq!(ticket(), refreshing, "the second activation must keep the running request");
    settle(&app, &facts, &front);
    assert_eq!(ticket(), refreshing, "settling must not replay the second activation");
}

/// BACK PUTS THE LEFT PAGE BACK AS IT WAS, THEN BRINGS IT UP TO DATE: a page left by entering one of its cards is kept
/// (nothing of it on screen). The person marks a photo in that card's folder and comes Back: the first frame shows
/// the same cards, counted, at the place they left; within the ticks that follow that card's marks and pick count are
/// the new ones, while the other cards' rows are not written again and only the changed folder is read again. The
/// kept page goes when the Back record is cleared (another folder opened the ordinary way).
///
/// FALSIFIERS (each seen red): front_page_view.rs `parked.push(old.park());` → `drop(old);` (Back builds the page from
/// nothing); `view.feeder.reopen();` removed (the card keeps its old marks); `parked.retain(…)` removed
/// (the kept page stays after the record clears).
#[test]
fn back_puts_the_left_page_back_counted_and_in_place_then_up_to_date() {
    let scratch = Scratch::new();
    year(&scratch.0, 16);
    let page = scratch.0.clone();
    let (app, facts) = (boot_photo(640.0, 600.0), service());
    app.set_empty_state(true);
    let front = RefCell::new(front_nav::State::default());
    app.set_front_page_folder(page.to_string_lossy().as_ref().into());
    settle(&app, &facts, &front);
    // The person scrolls down and goes into "e01", a card in view.
    app.set_front_scroll_y(-1500.0);
    settle(&app, &facts, &front);
    let left = shown(&app);
    assert!(left.iter().any(|(n, _)| n == "e01"), "e01 is held: {left:?}");
    enter(&app, &facts, &front, &page, 1500.0, 1);
    assert_eq!(parked_folders(), std::slice::from_ref(&page), "the page is kept for Back");
    assert!(cards(&app).is_empty() && open_folder().is_none(), "nothing of it on screen");
    // There they pick a photo (the review file as the app writes it).
    std::fs::write(page.join("e01").join(crate::support::SELECTION_FILE), br#"{"photos":{"shot0":{"flag":true}}}"#).unwrap();
    let listed = facts.listing_count();
    back(&app, &facts, &front, &page, 2);
    let first = cards(&app);
    assert_eq!(shown(&app), left, "the first frame: the same cards, counted");
    assert!(first.iter().all(|c| c.look != 0));
    assert!(near(app.get_front_scroll_y(), -1500.0), "at the place from the first frame: {}", app.get_front_scroll_y());
    assert!(parked_folders().is_empty(), "put back, no longer kept");
    let e01 = |c: &[ui::FrontCard]| c.iter().find(|c| c.line.name == "e01").map(|c| (c.line.picks, c.line.marks.row_count())).unwrap();
    assert_eq!(e01(&first), (0, 0), "the first frame shows the card as it was left");
    settle(&app, &facts, &front);
    let now = cards(&app);
    assert_eq!(e01(&now), (1, 1), "then its new pick and its mark");
    for (a, b) in first.iter().zip(&now).filter(|(a, _)| a.line.name != "e01") {
        assert!(a.covers == b.covers && a.blocks == b.blocks && a.line.marks == b.line.marks, "{}: its row is not written again", a.line.name);
    }
    // The page's own one listing (which folders it has now) and the changed folder's.
    assert!(facts.listing_count() - listed <= 2, "only the changed folder is read again ({} listings)", facts.listing_count() - listed);
    // Entered again, then the chain no longer holds the page (here: emptied): the kept page goes.
    enter(&app, &facts, &front, &page, 1500.0, 3);
    assert_eq!(parked_folders(), std::slice::from_ref(&page));
    front.borrow_mut().clear();
    tick(&app, &facts, &front);
    assert!(parked_folders().is_empty(), "the chain no longer holds it: the kept page goes");
}

/// A FOLDER ADDED WHILE THE PERSON WAS AWAY APPEARS AFTER BACK: a page kept for Back, a new folder made inside its
/// folder meanwhile; after Back its card appears with the others.
///
/// FALSIFIER (front_page_view.rs, seen red): `view.feeder.reopen();` removed.
#[test]
fn a_folder_added_while_away_appears_after_back() {
    let scratch = Scratch::new();
    year(&scratch.0, 2);
    let page = scratch.0.clone();
    let (app, facts) = (boot_photo(1600.0, 3000.0), service());
    app.set_empty_state(true);
    let front = RefCell::new(front_nav::State::default());
    app.set_front_page_folder(page.to_string_lossy().as_ref().into());
    settle(&app, &facts, &front);
    assert_eq!(cards(&app).len(), 6);
    enter(&app, &facts, &front, &page, 0.0, 1);
    std::fs::create_dir(page.join("f new")).unwrap();
    png(&page.join("f new").join("shot0.png"), [10, 20, 30]);
    back(&app, &facts, &front, &page, 2);
    settle(&app, &facts, &front);
    let names: Vec<String> = cards(&app).iter().map(|c| c.line.name.to_string()).collect();
    assert!(names.iter().any(|n| n == "f new"), "the new folder's card: {names:?}");
    assert_eq!(app.get_front_detail(), "7 folders");
}

/// AN ORDINARY OPEN OF A KEPT FOLDER BUILDS IT FRESH, AT THE TOP: a page kept for Back, then its folder opened from the
/// title bar's row (the Back record cleared in the same landing, no place to restore): the page starts anew at its
/// top, and the kept one is gone.
///
/// FALSIFIER (front_page_view.rs, seen red): `restored.and_then(|_| parked.iter().rposition(…))` → the lookup alone
/// (the kept page is put back, its old cards at the top).
#[test]
fn an_ordinary_open_of_a_kept_folder_builds_it_fresh_at_the_top() {
    let scratch = Scratch::new();
    year(&scratch.0, 16);
    let page = scratch.0.clone();
    let (app, facts) = (boot_photo(640.0, 600.0), service());
    app.set_empty_state(true);
    let front = RefCell::new(front_nav::State::default());
    app.set_front_page_folder(page.to_string_lossy().as_ref().into());
    settle(&app, &facts, &front);
    app.set_front_scroll_y(-1500.0);
    settle(&app, &facts, &front);
    enter(&app, &facts, &front, &page, 1500.0, 1);
    assert_eq!(parked_folders(), std::slice::from_ref(&page));
    front.borrow_mut().resolved(2, front_nav::Trip::default());
    front.borrow_mut().land(2, true);
    app.set_front_page_folder(page.to_string_lossy().as_ref().into());
    tick(&app, &facts, &front);
    before_render(&app);
    flush();
    assert!(parked_folders().is_empty(), "the kept page is gone");
    assert!(near(app.get_front_scroll_y(), 0.0), "at the top: {}", app.get_front_scroll_y());
    assert!(cards(&app).iter().all(|c| c.look == 0), "built fresh: {:?}", shown(&app));
    app.set_front_page_folder("".into());
    tick(&app, &facts, &front);
}

/// A CARD'S "Show all in library" STARTS NO ROLL ON THE PAGE'S OWN FOLDER: the card's folder opens the ordinary way and the
/// Library shows at once, but until that open lands (the page's folder is still the folder open) the Library starts no
/// roll; when it lands the roll starts on the card's folder. A click on a folder in the title bar's row is not held.
///
/// FALSIFIER (roll_view.rs, seen red): the `if self.held { … return None; }` gate in `update_frame` removed (the roll
/// starts on the page's folder).
#[test]
fn a_cards_show_all_starts_no_roll_on_the_pages_folder() {
    let app = boot_photo(1600.0, 1000.0);
    let memory = crate::folder_opening::FolderMemory::new(&crate::Settings::default(), "", 0);
    let opened = Rc::new(RefCell::new(Vec::<PathBuf>::new()));
    crate::folder_opening::wire_front(&app, &memory, {
        let o = opened.clone();
        Rc::new(move |p, _| o.borrow_mut().push(p))
    });
    let year = std::env::temp_dir().join("2026");
    let event = year.join("Islands");
    memory.land(&year, false, true, None);
    app.set_empty_state(true);
    app.set_front_page_folder(year.to_string_lossy().as_ref().into());
    assert!(app.get_front_page_open());
    app.invoke_front_library(event.to_string_lossy().as_ref().into());
    assert_eq!(*opened.borrow(), std::slice::from_ref(&event), "the card's folder opens the ordinary way");
    flush();
    assert!(app.get_library_mounted(), "the Library shows");
    let _ = all(&app, "Image");
    flush();
    let started = Rc::new(RefCell::new(Vec::<PathBuf>::new()));
    let mut roll = crate::roll_view::RollView::with(&app, Box::new({
        let s = started.clone();
        move |root, _, _| {
            s.borrow_mut().push(root);
            Err(std::io::ErrorKind::Unsupported.into())
        }
    }), None);
    // As `library_bridge::frame_title` does each tick.
    let mut frame = |open: &Path, in_flight: bool| {
        roll.hold(crate::library_bridge::roll_held(&memory.library_for, Some(open), in_flight, app.get_library_mounted()));
        let _ = roll.frame(&app, Some(open));
        flush();
    };
    for _ in 0..3 {
        frame(&year, true);
    }
    assert!(started.borrow().is_empty(), "no roll while the card's folder is on its way: {:?}", started.borrow());
    frame(&event, false);
    assert_eq!(started.borrow().first(), Some(&event), "the roll starts on the card's folder");
    assert!(!started.borrow().contains(&year) && memory.library_for.borrow().is_none());
    // A folder clicked in the row (no card asked): not held.
    started.borrow_mut().clear();
    frame(&year, true);
    assert_eq!(started.borrow().first(), Some(&year), "an ordinary open is not held");
}

/// A file of the test set's photos linked (or copied) in under a generated name.
fn real_photo(from: &Path, to: &Path) {
    if std::fs::hard_link(from, to).is_err() {
        std::fs::copy(from, to).unwrap();
    }
}

/// THE MAKER OF A GENERATED YEAR: folders with neutral names whose covers are the test set's real photos (`photos`: a
/// folder of the approved test photos; its JPEGs, linked in under generated names; no file name of the set is printed
/// or written) and whose other photos are empty files that only count.
pub(super) struct Maker {
    real: Vec<PathBuf>,
    next: std::cell::Cell<usize>,
}

impl Maker {
    pub(super) fn new(photos: PathBuf) -> Self {
        let mut real: Vec<PathBuf> = Vec::new();
        let mut stack = vec![photos];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("jpg")) {
                    real.push(p);
                }
            }
        }
        real.sort();
        assert!(real.len() >= 12, "the test set's photos");
        Self { real, next: std::cell::Cell::new(0) }
    }

    /// `dir` made with `covers` real photos first, then `more` empty finished stills, `raws` empty RAW pairs and `lone`
    /// empty RAWs.
    pub(super) fn fill(&self, dir: &Path, covers: usize, more: usize, raws: usize, lone: usize) {
        std::fs::create_dir_all(dir).unwrap();
        for _ in 0..covers {
            let k = self.next.get();
            self.next.set(k + 1);
            real_photo(&self.real[(k * 5) % self.real.len()], &dir.join(format!("a{k:04}.jpg")));
        }
        for i in 0..more {
            std::fs::write(dir.join(format!("m{i:04}.jpg")), []).unwrap();
        }
        for i in 0..raws {
            std::fs::write(dir.join(format!("r{i:04}.cr3")), []).unwrap();
            std::fs::write(dir.join(format!("r{i:04}.jpg")), []).unwrap();
        }
        for i in 0..lone {
            std::fs::write(dir.join(format!("w{i:04}.cr3")), []).unwrap();
        }
    }
}

/// `n` marks (every fifth a reject, the others picks) spread over the `total` empty stills [`Maker::fill`] made in `dir`.
pub(super) fn marks(dir: &Path, n: usize, total: usize) {
    let mut body = String::from("{\"photos\":{");
    for m in 0..n {
        let i = (m * 7919 + 13) % total;
        let what = if m % 5 == 2 { "reject" } else { "flag" };
        body += &format!("{}\"m{i:04}\":{{\"{what}\":true}}", if m == 0 { "" } else { "," });
    }
    body += "}}";
    std::fs::write(dir.join(crate::support::SELECTION_FILE), body).unwrap();
}

/// FOR THE OWNER'S SHEET, NOT A CHECK (`FALCON_FRONTPAGE_DUMP=<folder>` and `FALCON_FRONTPAGE_PHOTOS=<the approved test
/// photos>`, run with `--ignored`): a generated year with neutral names under `<folder>/gen/2026`, every card case in
/// it (the covers the test set's real photos, linked in under generated names; the other photos empty files that only
/// count; RAW and finished kinds by name), read by the REAL folder facts service through the REAL page wiring, and the
/// cards it made written out (`page-<set>.txt` and each cover's picture `<set>-<card>-<slot>.rgba`) for the picture lane
/// (`platform-tests/stage_look_frontpage.rs`), which draws them in the real window: the year at 2560, 1200 and 960 px
/// and an event's own page. No file name of the test set is printed or written. Without the variables it does nothing.
#[test]
#[ignore = "writes the sheet's cards; run by name with FALCON_FRONTPAGE_DUMP set"]
fn dump_the_page_for_the_sheet() {
    let (Some(out), Some(photos)) = (std::env::var_os("FALCON_FRONTPAGE_DUMP").map(PathBuf::from), std::env::var_os("FALCON_FRONTPAGE_PHOTOS").map(PathBuf::from)) else { return };
    let maker = Maker::new(photos);
    let made = out.join("gen");
    let _ = std::fs::remove_dir_all(&made);
    let year = made.join("2026");
    let fill = |dir: &Path, covers: usize, more: usize, raws: usize, lone: usize| maker.fill(dir, covers, more, raws, lone);
    // Photos only, with marks.
    let d = year.join("2026-01-04 Harbour");
    fill(&d, 3, 180, 0, 0);
    marks(&d, 24, 180);
    // Folders only: six blocks of every kind (one a block of folders).
    let d = year.join("2026-02-11 Islands");
    // (Each with three real covers too: the event's own page shows these folders as cards.)
    fill(&d.join("North beach"), 3, 0, 40, 0);
    fill(&d.join("Ferry"), 3, 25, 0, 0);
    fill(&d.join("Lighthouse"), 3, 12, 30, 0);
    for (n, k) in [("Day 1", 0), ("Day 2", 1), ("Day 3", 2)] {
        fill(&d.join("Villages").join(n), 0, 10 * k, 10 * (2 - k), 0);
    }
    fill(&d.join("Night market"), 3, 0, 0, 22);
    std::fs::create_dir_all(d.join("Notes")).unwrap();
    std::fs::write(d.join("Notes").join("list.txt"), b"x").unwrap();
    // Folders only, nine: 2c.
    let d = year.join("2026-03-02 Coast road");
    for (i, n) in ["Morning", "Cliffs", "Bay", "Harbour", "Lunch", "Dunes", "Sunset", "Night", "Camp"].iter().enumerate() {
        fill(&d.join(n), 0, 8 * (i % 3), 6 * ((i + 1) % 3), 0);
    }
    // Photos and folders, five folders: 1b and the column's "+n".
    let d = year.join("2026-04-19 Old town");
    fill(&d, 3, 60, 0, 0);
    marks(&d, 9, 60);
    for (i, n) in ["Streets", "Church", "Square", "Museum", "Cafe"].iter().enumerate() {
        fill(&d.join(n), 0, 10 + i, if i % 2 == 0 { 10 } else { 0 }, 0);
    }
    // Photos and folders, two folders (one of folders).
    let d = year.join("2026-05-08 Market");
    fill(&d, 3, 40, 12, 0);
    fill(&d.join("Stalls"), 0, 30, 0, 0);
    for n in ["Morning", "Evening", "Food", "People", "Lights"] {
        fill(&d.join("Rounds").join(n), 0, 5, 0, 0);
    }
    // Folders only, three, one of them of folders.
    let d = year.join("2026-06-21 Garden");
    fill(&d.join("Roses"), 0, 20, 0, 0);
    fill(&d.join("Pond"), 0, 0, 15, 0);
    for n in ["Spring", "Summer"] {
        fill(&d.join("Seasons").join(n), 0, 0, 9, 0);
    }
    // No photos.
    let d = year.join("2026-07-30 Station");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("readme.txt"), b"x").unwrap();
    // Folders only, four.
    let d = year.join("2026-08-15 Night streets");
    for n in ["Neon", "Rain", "Trams", "Bridges"] {
        fill(&d.join(n), 0, 14, 7, 0);
    }
    // Photos only; its first photo cannot be read.
    let d = year.join("2026-09-03 Lakeside");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("a0000.jpg"), b"not a picture").unwrap();
    fill(&d, 2, 30, 0, 0);
    // Folders only, one; and two.
    fill(&year.join("2026-10-24 Hill walk").join("Summit"), 0, 0, 33, 0);
    let d = year.join("2026-11-07 Workshop");
    fill(&d.join("Tools"), 0, 18, 0, 0);
    fill(&d.join("Wood"), 0, 0, 12, 0);

    let app = boot_photo(2560.0, 3000.0);
    app.set_empty_state(true);
    let facts = service();
    let ready = |c: &[ui::FrontCard]| {
        !c.is_empty() && c.iter().all(|c| c.look != 0) && c.iter().all(|c| c.covers.iter().all(|s| s.state != 0)) && !pending()
    };
    let dump = |set: &str, page: &str| {
        let cards = cards(&app);
        let mut text = format!("P\t{page}\t{}\t{}\t{}\t{}\n", app.get_front_detail(), app.get_front_content_h(), app.get_front_grid_x(), app.get_front_grid_w());
        let r4 = |r: &ui::FrontRect| format!("{} {} {} {}", r.x, r.y, r.w, r.h);
        for (i, c) in cards.iter().enumerate() {
            let marks: Vec<String> = c.line.marks.iter().map(|m| format!("{}:{}", m.at, u8::from(m.reject))).collect();
            text += &format!(
                "C\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                c.line.name, c.look, c.count, r4(&c.at), c.bar_y, c.button_y, marks.join(","), c.line.picks, c.line.rejects, c.line.photos
            );
            for (s, cover) in c.covers.iter().enumerate() {
                let (w, h) = if cover.state == 1 {
                    let px = cover.picture.to_rgba8().expect("the cover's pixels");
                    std::fs::write(out.join(format!("{set}-{i}-{s}.rgba")), px.as_bytes()).unwrap();
                    (px.width(), px.height())
                } else {
                    (0, 0)
                };
                text += &format!("S\t{}\t{}\t{w}\t{h}\n", cover.state, r4(&cover.at));
            }
            for b in c.blocks.iter() {
                let cells: Vec<String> = b.cells.iter().map(|k| format!("{}:{}", r4(&k.at), k.kind)).collect();
                text += &format!(
                    "B\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    b.name, b.kind, b.plus, r4(&b.at), r4(&b.glyph), b.more, r4(&b.more_at), b.more_size, r4(&b.chev), cells.join(";")
                );
            }
        }
        std::fs::write(out.join(format!("page-{set}.txt")), text).unwrap();
        println!("FRONTPAGE-DUMP: {set}: {} cards", cards.len());
    };
    app.set_front_page_folder(year.to_string_lossy().as_ref().into());
    // The page as it fills in (the owner's questions 2 and 5): its first cards, by name only (as a folder only in the
    // cloud stays), then once, if a tick catches it, a page with some cards counted and some not, or a block not yet
    // counted (drawn as a block only in the cloud is).
    until(&app, &facts, "the year's names", |c| !c.is_empty());
    dump("year-names", "2026");
    let mut mid = false;
    until(&app, &facts, "the year", |c| {
        let some = c.iter().any(|c| c.look == 0) && c.iter().any(|c| c.look != 0);
        let block = c.iter().any(|c| c.blocks.iter().any(|b| b.plus == 0 && b.kind == 0));
        if !mid && (some || block) {
            mid = true;
            dump("year-mid", "2026");
        }
        ready(c)
    });
    for width in [2560.0, 1200.0, 960.0] {
        app.window().set_size(slint::LogicalSize::new(width, 3000.0));
        flush();
        until(&app, &facts, "the year again", ready);
        dump(&format!("year-{width}"), "2026");
    }
    app.window().set_size(slint::LogicalSize::new(1600.0, 3000.0));
    app.set_front_page_folder(year.join("2026-02-11 Islands").to_string_lossy().as_ref().into());
    until(&app, &facts, "the event", ready);
    dump("event", "2026-02-11 Islands");
    app.set_front_page_folder("".into());
    tick(&app, &facts, &Default::default());
}

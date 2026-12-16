//! THE PINNED FOLDERS ON THE START SCREEN (29 November 2026; brief `BRIEF-PINS-the-pinned-folders-on-the-start-screen.md`:
//! the sketches "1c with the marks bar, 2a, 3b, 4a"): the cards as the window draws them, on temporary folders of
//! generated files with the pins in a temporary store (never the person's own list), the real folder facts service and
//! the start screen's own tick and frame steps. Rig tests (no window): the cards appear and fill in; a click opens; the ×
//! unpins and the card leaves where it stood; the "+" asks for a folder; a pin made away shows "not connected"; the
//! rows wrap at two widths and the group's place; the cards in view are reported; the block's cloud.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model, ModelRc, VecModel};

use super::{wire, State};
use crate::folder_facts::{FolderFacts, Own};
use crate::front_page::{Block, Card, Kind};
use crate::front_page_view::{self as view, Look, Rect};
use crate::pinned_folders::{Store, FILE_NAME};
use crate::test_rig::{boot, click, find, flush, hover, rect, E, R};
use crate::ui;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// A temporary folder of this test's own (the folders to pin and the pins' store), removed when the test ends.
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!("falcon-startpins-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn store(&self) -> Store {
        Store { file: self.0.join(FILE_NAME) }
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A generated picture, 2 x 1.
fn png(path: &Path, rgb: [u8; 3]) {
    let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), 2, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header().unwrap().write_image_data(&rgb.repeat(2)).unwrap();
}

/// A folder `name` in the scratch holding `shots` generated pictures and `inner` folders of one picture each.
fn folder(s: &Scratch, name: &str, shots: usize, inner: usize) -> PathBuf {
    let dir = s.0.join(name);
    fs::create_dir_all(&dir).unwrap();
    for i in 0..shots {
        png(&dir.join(format!("shot{i}.png")), [40 * (i as u8 % 5 + 1), 90, 160]);
    }
    for i in 0..inner {
        let sub = dir.join(format!("inner{i}"));
        fs::create_dir_all(&sub).unwrap();
        png(&sub.join("shot.png"), [200, 120, 40]);
    }
    dir
}

fn done(rx: mpsc::Receiver<Vec<PathBuf>>) -> Vec<PathBuf> {
    rx.recv_timeout(Duration::from_secs(10)).unwrap()
}

/// The window on the start screen (no folder open) `w` x `h`, its pins' state wired on `store` (the person's opens and
/// "+" presses recorded), and the facts service.
struct Rig {
    app: ui::MainWindow,
    facts: FolderFacts,
    state: Rc<RefCell<State>>,
    opened: Rc<RefCell<Vec<PathBuf>>>,
    asked: Rc<RefCell<usize>>,
}
impl Rig {
    fn new(store: &Store, w: f32, h: f32) -> Self {
        let app = boot(w, h);
        app.set_empty_state(true);
        app.set_count_all(0);
        let state = Rc::new(RefCell::new(State::new(Some(store.clone()))));
        let opened: Rc<RefCell<Vec<PathBuf>>> = Rc::default();
        wire(&app, &state, {
            let opened = opened.clone();
            Rc::new(move |p| opened.borrow_mut().push(p))
        });
        let asked: Rc<RefCell<usize>> = Rc::default();
        app.on_pick_folder_to_pin({
            let asked = asked.clone();
            move || *asked.borrow_mut() += 1
        });
        hover(&app, 2.0, 300.0);
        Self { app, facts: FolderFacts::for_test(), state, opened, asked }
    }
    /// One tick of the start screen and one frame's step.
    fn step(&self) {
        let _ = self.state.borrow_mut().tick(&self.app, &self.facts, true, None);
        self.state.borrow_mut().before_render(&self.app);
        flush();
    }
    /// Steps until `done` (30 s at most: the service works on its own threads).
    fn until(&self, what: &str, mut done: impl FnMut(&[ui::PinnedFolderCard]) -> bool) -> Vec<ui::PinnedFolderCard> {
        let limit = Instant::now() + Duration::from_secs(30);
        loop {
            self.step();
            let rows = self.rows();
            if done(&rows) {
                return rows;
            }
            assert!(Instant::now() < limit, "{what}: not within 30 s ({:?})", rows.iter().map(|c| (c.name.to_string(), c.card.look)).collect::<Vec<_>>());
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    /// Steps until nothing is left to do.
    fn settle(&self) {
        let limit = Instant::now() + Duration::from_secs(30);
        loop {
            self.step();
            if !self.state.borrow().pending() {
                self.step();
                return;
            }
            assert!(Instant::now() < limit, "the start screen never settled");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    fn rows(&self) -> Vec<ui::PinnedFolderCard> {
        self.app.get_pinned_folder_cards().iter().collect()
    }
    /// The drawn cards, in pin order (the rig finds the repeated cards in their model's order).
    fn drawn(&self) -> Vec<R> {
        find(&self.app, "StartScreen::card").iter().map(rect).collect()
    }
    fn names(&self) -> Vec<String> {
        self.rows().iter().map(|c| c.name.to_string()).collect()
    }
}

/// THE CARDS APPEAR AND FILL IN: three pinned folders (photos of their own; only folders; nothing) are drawn by the
/// front page's card at two thirds, at once by name only (the cover empty, no count) and then each in its look as its
/// facts arrive, with the count line; the card with photos of its own is 183.3 tall with the marks bar 175.3 down (the
/// owner's message 618), the others 169.3; a picture becomes a cover. The window holds each card at the place Rust laid
/// out, and the "+" after them.
///
/// FALSIFIERS (each seen red): `card: drawn,` → `card: ui::FrontCard::default(),` in `card` (screen.rs: no card is
/// drawn as it fills in); `app.set_pinned_card_places(self.places.clone().into());` dropped from `tick` (screen.rs: the
/// window has no places: every card stands at the left).
#[test]
fn the_pinned_cards_appear_by_name_and_fill_in() {
    let s = Scratch::new();
    let store = s.store();
    let paths = [folder(&s, "Alpha", 3, 0), folder(&s, "Bravo", 0, 2), folder(&s, "Charlie", 0, 0)];
    for p in &paths {
        done(store.pin(p.clone()));
    }
    let rig = Rig::new(&store, 1600.0, 1000.0);
    let first = rig.until("the names", |c| !c.is_empty());
    assert_eq!(first.len(), 3, "three cards at once");
    assert!(first.iter().any(|c| !c.counted), "by name before they are counted");
    assert_eq!(rig.names(), ["Alpha", "Bravo", "Charlie"], "in pin order");
    for c in &first {
        if !c.counted {
            assert_eq!(c.card.look, 0, "{}: by name only until it is counted", c.name);
            assert_eq!(c.card.count, "", "{}: no count yet", c.name);
        }
        assert_eq!(c.card.line.name, c.name, "{}: its name on the card", c.name);
    }
    let full = rig.until("every look", |c| c.iter().map(|c| c.card.look).collect::<Vec<_>>() == [Look::Photos as i32, Look::Folders as i32, Look::Empty as i32]);
    assert_eq!(full.iter().map(|c| c.card.count.to_string()).collect::<Vec<_>>(), ["3 photos", "2 folders", ""]);
    assert!(near(full[0].card.at.h, 183.0 + 1.0 / 3.0) && near(full[0].card.bar_y, 175.0 + 1.0 / 3.0), "with photos: the marks bar ({:?}, {})", full[0].card.at, full[0].card.bar_y);
    assert!(near(full[1].card.at.h, 169.0 + 1.0 / 3.0) && full[1].card.bar_y < 0.0, "only folders: no marks bar ({:?})", full[1].card.at);
    assert!(full.iter().all(|c| near(c.card.at.w, 320.0) && c.card.button_y < 0.0), "320 wide, no \"Show all photos\"");
    rig.until("a cover", |c| c[0].card.covers.iter().any(|s| s.state == 1));
    rig.settle();
    let drawn = rig.drawn();
    assert_eq!(drawn.len(), 3, "the start screen draws them");
    let places: Vec<ui::FrontRect> = rig.app.get_pinned_card_places().iter().collect();
    let top = rig.app.get_pinned_rows_y();
    let screen = rect(&find(&rig.app, "MainWindow::startscreen")[0]);
    for (i, r) in drawn.iter().enumerate() {
        assert!(near(r.0, screen.0 + places[i].x) && near(r.1, screen.1 + top + places[i].y), "card {i} at its place ({r:?}, {:?})", places[i]);
        assert!(near(r.2, 320.0), "card {i}: 320 wide");
    }
    let plus = rect(&find(&rig.app, "StartScreen::plus")[0]);
    assert!(plus.0 > drawn[2].0 && near(plus.1, drawn[2].1) && near(plus.2, 320.0 / 3.0), "the \"+\" last, in the same row ({plus:?})");
}

/// A CLICK OPENS, THE × UNPINS, THE "+" ASKS: a click on a card's cover opens that folder; the card under the pointer
/// shows the frame (one card only) and the round × at its cover's top-right corner, with the tooltip "Unpin"; a click on
/// the × unpins that folder (the person's folder is left as it was): its card leaves, the others stay in order at the
/// places laid out for one card fewer; a click on the "+" asks for a folder to pin.
///
/// FALSIFIERS (front_page.slint `StartScreen`, each seen red): `enter(path) => { root.open(path); }` → `enter(path) => { }`
/// (no open); `root.unpin(c.path);` dropped from the ×'s click (no unpin); `root.add();` dropped from the "+"'s click.
#[test]
fn a_click_opens_the_x_unpins_and_the_plus_asks_for_a_folder() {
    let s = Scratch::new();
    let store = s.store();
    let paths = [folder(&s, "Alpha", 2, 0), folder(&s, "Bravo", 2, 0), folder(&s, "Charlie", 2, 0)];
    for p in &paths {
        done(store.pin(p.clone()));
    }
    let rig = Rig::new(&store, 1600.0, 1000.0);
    rig.until("counted", |c| c.len() == 3 && c.iter().all(|c| c.counted));
    rig.settle();
    let cards = rig.drawn();
    // A click on the second card's cover.
    click(&rig.app, cards[1].0 + 160.0, cards[1].1 + 70.0);
    assert_eq!(rig.opened.borrow().as_slice(), std::slice::from_ref(&paths[1]), "a click opens that folder");
    // The pointer on the second card: its frame and its ×.
    hover(&rig.app, cards[1].0 + 160.0, cards[1].1 + 70.0);
    flush();
    let frames = find(&rig.app, "StartScreen::frame");
    assert_eq!(frames.len(), 1, "one card under the pointer");
    let f = rect(&frames[0]);
    assert!(near(f.0, cards[1].0) && near(f.1, cards[1].1) && near(f.2, 320.0) && near(f.3, 212.0 * 2.0 / 3.0), "the frame over its cover ({f:?})");
    let x = (cards[1].0 + 320.0 - 15.0 + 11.0, cards[1].1 - 7.0 + 11.0);
    hover(&rig.app, x.0, x.1);
    flush();
    assert_eq!(rig.app.global::<ui::Tip>().get_text(), "Unpin", "the ×'s tooltip");
    click(&rig.app, x.0, x.1);
    assert!(paths[1].is_dir(), "the folder itself stays");
    assert!(done(store.list()).iter().eq([&paths[0], &paths[2]]), "the × unpins it");
    rig.settle();
    assert_eq!(rig.names(), ["Alpha", "Charlie"], "its card leaves; the others stay in order");
    assert_eq!(rig.app.global::<ui::Tip>().get_text(), "", "the tooltip goes with it");
    let looks: Vec<Look> = vec![Look::Photos; 2];
    let laid = view::pinned_layout(rig.app.get_stage_w(), &looks);
    let places: Vec<ui::FrontRect> = rig.app.get_pinned_card_places().iter().collect();
    assert_eq!(places, laid.cards.iter().map(|r| r.ui()).collect::<Vec<_>>(), "the places for two cards");
    // The "+".
    let plus = rect(&find(&rig.app, "StartScreen::plus")[0]);
    click(&rig.app, plus.0 + plus.2 / 2.0, plus.1 + plus.3 / 2.0);
    assert_eq!(*rig.asked.borrow(), 1, "the \"+\" asks for a folder");
}

/// A PIN MADE AWAY SHOWS 3b: a pinned folder that is not there (its drive not connected) shows the dark empty cover
/// with the folder outline and "not connected" where the count stands; it is not counted.
///
/// FALSIFIER (front_page_view.rs, seen red): `pinned_look`'s `Look::Away` arm → `look(card)` (the away card reads as an
/// empty folder).
#[test]
fn a_pin_made_away_shows_not_connected() {
    let s = Scratch::new();
    let store = s.store();
    let here = folder(&s, "Here", 1, 0);
    let away = s.0.join("Away");
    done(store.pin(here));
    done(store.pin(away));
    let rig = Rig::new(&store, 1600.0, 1000.0);
    let rows = rig.until("both known", |c| c.len() == 2 && c.iter().all(|c| c.availability_known) && c[0].counted);
    assert!(!rows[1].available, "the away folder is not there");
    assert_eq!(rows[1].card.look, Look::Away as i32, "3b");
    assert_eq!(rows[1].card.count, "", "no count");
    rig.settle();
    assert_eq!(find(&rig.app, "FolderCard::awayfolder").len(), 1, "the folder outline on its dark cover");
    let words: Vec<E> = find(&rig.app, "FolderCard::awaywords");
    let said: Vec<String> = words.iter().filter_map(E::accessible_label).map(|t| t.to_string()).collect();
    assert!(said.iter().any(|t| t == "not connected"), "\"not connected\" on it ({said:?})");
}

/// THE ROWS WRAP AT TWO WIDTHS, AND THE GROUP'S PLACE: as many 320 px cards as fit with 35 px at each side, 18 px apart
/// across and down, each row centred and as tall as its tallest item, the "+" the last item: 4 a row at 1600, 1 at the
/// smallest window (half a 1080p screen at 150 %, 640 x 360). Three pins and the "+" are one row. With three pins at
/// 1600 x 1000 the screen's content and the rows are one group centred under the title bar's band, the rows 56 under the
/// Open button; nine pins do not fit: the group starts 48 under the title bar, the screen scrolls and shows its scroll bar.
///
/// FALSIFIERS (front_page_view.rs, each seen red): the row's own centring `((width - row_w) / 2.0).floor()` → `PIN_SIDE`
/// (rows start at the left); `(PIN_W + PIN_GAP)` → `(CARD_W + PIN_GAP)` in `pinned_columns` (3 a row at 1600).
#[test]
fn the_rows_wrap_at_two_widths_and_the_group_is_centred_or_scrolls() {
    // Rust's layout.
    assert_eq!(view::pinned_columns(1600.0), 4, "4 a row at 1600");
    assert_eq!(view::pinned_columns(640.0), 1, "1 a row at the smallest window");
    let mixed = [Look::Photos, Look::Folders, Look::Both, Look::Away, Look::Name, Look::Photos, Look::Empty, Look::Both, Look::Folders];
    let l = view::pinned_layout(1600.0, &mixed);
    let rows: Vec<f32> = l.cards.iter().map(|r| r.y).chain([l.plus.y]).collect();
    assert_eq!(l.cards.iter().filter(|r| near(r.y, 0.0)).count(), 4, "4, 4, then 1 and the \"+\"");
    let tall: f32 = 183.0 + 1.0 / 3.0;
    assert!(near(l.cards[4].y, (tall + 18.0).floor()) && near(l.cards[8].y, (2.0 * tall + 36.0).floor()), "rows as tall as their tallest card, 18 apart ({rows:?})");
    let row_w = 4.0 * 320.0 + 3.0 * 18.0;
    assert!(near(l.cards[0].x, ((1600.0 - row_w) / 2.0_f32).floor()) && near(l.cards[1].x - l.cards[0].x, 338.0), "centred, 18 apart");
    let last_w = 320.0 + 18.0 + 320.0 / 3.0;
    assert!(near(l.cards[8].x, ((1600.0 - last_w) / 2.0_f32).floor()) && near(l.plus.x, l.cards[8].x + 338.0), "the short row centred, the \"+\" last");
    let three = view::pinned_layout(1600.0, &[Look::Photos; 3]);
    assert!(near(three.plus.y, 0.0) && near(three.cards[0].x, ((1600.0 - (3.0 * 338.0 + 320.0 / 3.0)) / 2.0_f32).floor()), "three and the \"+\": one row, centred");
    let small = view::pinned_layout(640.0, &[Look::Photos; 9]);
    assert!(small.cards.iter().all(|r| near(r.x, 160.0)) && near(small.plus.x, ((640.0 - 320.0 / 3.0) / 2.0_f32).floor()), "one a row at 640, centred");

    // The window: three pins, one group centred.
    let s = Scratch::new();
    let store = s.store();
    let paths: Vec<PathBuf> = (0..9).map(|i| folder(&s, &format!("Folder {i}"), 1, 0)).collect();
    for p in &paths[..3] {
        done(store.pin(p.clone()));
    }
    let rig = Rig::new(&store, 1600.0, 1000.0);
    rig.until("counted", |c| c.len() == 3 && c.iter().all(|c| c.counted));
    rig.settle();
    let head = rect(&find(&rig.app, "StartScreen::head")[0]);
    let screen = rect(&find(&rig.app, "MainWindow::startscreen")[0]);
    let top = rig.app.get_pinned_rows_y();
    assert!(near(screen.1 + top, head.1 + head.3 + 56.0), "the rows 56 under the Open button ({head:?}, {top})");
    let ground = rect(&find(&rig.app, "StartScreen::ground")[0]);
    let area = ground.3;
    let group = head.3 + 56.0 + rig.app.get_pinned_rows_h();
    let above = head.1 - ground.1;
    let below = area - above - group;
    // StartScreen floors the centred top to a whole pixel. Each pixel up adds one below and takes one from above.
    assert!((above - below).abs() <= 2.0, "the group centred under the band ({above}, {below})");
    assert!(find(&rig.app, "StartScreen::startbar").is_empty(), "no scroll bar: it fits");
    // Nine pins: the group starts 48 under the title bar and the screen scrolls.
    for p in &paths[3..] {
        rig.app.invoke_pin_folder(p.to_string_lossy().as_ref().into());
    }
    rig.until("nine", |c| c.len() == 9 && c.iter().all(|c| c.counted));
    rig.settle();
    let head = rect(&find(&rig.app, "StartScreen::head")[0]);
    assert!(near(head.1 - screen.1, 48.0), "48 under the title bar ({head:?})");
    assert!(rig.app.get_pinned_content_h() > rig.app.get_stage_h(), "taller than the screen");
    assert_eq!(find(&rig.app, "StartScreen::startbar").len(), 1, "the screen's scroll bar");
}

/// THE CARDS IN VIEW ARE REPORTED: before each frame the start screen tells the feeder the first card in view and how
/// many are (`pinned-folders-viewport`): nine pins in the smallest window, the first cards at the top; scrolled to the
/// end, the last.
///
/// FALSIFIER (screen.rs, seen red): `app.invoke_pinned_folders_viewport(report.0, report.1);` dropped from
/// `before_render` (nothing reported).
#[test]
fn the_cards_in_view_are_reported() {
    let s = Scratch::new();
    let store = s.store();
    for i in 0..9 {
        done(store.pin(folder(&s, &format!("Folder {i}"), 1, 0)));
    }
    let rig = Rig::new(&store, 640.0, 360.0);
    rig.until("nine", |c| c.len() == 9);
    rig.settle();
    let seen = || rig.state.borrow().viewport.get();
    // The rows' top at the screen's top: the first card and the next.
    rig.app.set_pinned_scroll_y(-rig.app.get_pinned_rows_y());
    rig.step();
    let (first, count) = seen();
    assert_eq!(first, 0, "from the first card");
    let h = rig.app.get_stage_h();
    let want = 1 + usize::from(h > 183.0 + 1.0 / 3.0 + 18.0);
    assert_eq!(count, want, "one card a row in a window {h} tall");
    let end = rig.app.get_pinned_content_h() - rig.app.get_stage_h();
    rig.app.set_pinned_scroll_y(-end);
    rig.step();
    let (first, count) = seen();
    assert_eq!(first + count, 9, "at the end: through the last card ({first}, {count})");
    assert!(first >= 7, "only the last ones ({first})");
}

/// THE PLACE NEVER STAYS PAST THE SCREEN'S END: nine pins in the smallest window, scrolled to the end; (a) the last pin
/// unpinned (its row goes: the screen is shorter) and (b) the window made tall enough for everything: after the frame
/// step the screen stands within its range, at its new end in (a) and at its top in (b).
///
/// Falcon's code does not do this: the scroll area does (i-slint-core 1.17 `items/flickable.rs`, its in-bound change
/// handler, run with the change handlers before each frame; a place two-way bound up to the window's
/// `pinned-scroll-y` is brought back too, seen on 30 November 2026 with a bare Flickable bound that way: -1500 became
/// the new end, -300). The row keeps that true for the start screen.
#[test]
fn a_scroll_place_past_the_end_comes_back() {
    let s = Scratch::new();
    let store = s.store();
    let paths: Vec<PathBuf> = (0..9).map(|i| folder(&s, &format!("Folder {i}"), 1, 0)).collect();
    for p in &paths {
        done(store.pin(p.clone()));
    }
    let rig = Rig::new(&store, 640.0, 360.0);
    rig.until("nine", |c| c.len() == 9 && c.iter().all(|c| c.counted));
    rig.settle();
    let end = |rig: &Rig| (rig.app.get_pinned_content_h() - rig.app.get_stage_h()).max(0.0);
    let deep = end(&rig);
    rig.app.set_pinned_scroll_y(-deep);
    rig.step();
    assert!(near(-rig.app.get_pinned_scroll_y(), deep) && deep > 1000.0, "at the end ({deep})");
    // (a) The last pin unpinned: its row goes.
    rig.app.invoke_unpin_folder(paths[8].to_string_lossy().as_ref().into());
    rig.until("eight", |c| c.len() == 8);
    rig.settle();
    let now = end(&rig);
    assert!(now < deep - 100.0, "a shorter screen ({deep} to {now})");
    let place = -rig.app.get_pinned_scroll_y();
    assert!((0.0..=now + 0.5).contains(&place), "(a) within the screen's range: {place} of 0 to {now}");
    // (b) The window made tall enough for everything.
    rig.app.window().set_size(slint::LogicalSize::new(640.0, 2600.0));
    rig.step();
    rig.step();
    assert!(near(end(&rig), 0.0), "everything fits ({})", rig.app.get_pinned_content_h());
    assert!(near(rig.app.get_pinned_scroll_y(), 0.0), "(b) at the top: {}", rig.app.get_pinned_scroll_y());
}

/// A block whose folder's photos are all only in the cloud.
fn cloud_block(name: &str, all_online: bool) -> Block {
    Block {
        name: name.into(),
        path: std::env::temp_dir().join("falcon-startpins-fixture").join(name),
        own: Own::Ordinary,
        cloud: false,
        photos_all_online_only: all_online,
        counted: true,
        photos: 4,
        folders: 0,
        kind: Kind::Raw,
        cells: Vec::new(),
        more: 0,
    }
}

/// THE BLOCK'S CLOUD (4a): a block whose folder's photos are all only in the cloud carries the app's cloud centred in
/// its folder outline (20/64 of the outline wide, centred across it and on its body under the tab), on a front page card
/// and on a pinned card alike (the pinned one at two thirds); a block with photos on the computer has none. The start
/// screen draws it in the block.
///
/// FALSIFIERS (each seen red): `if b.photos_all_online_only && p.glyph.w > 0.0` → `if false` in `card_row`
/// (front_page_view.rs: no cloud); the block's `cloud := CloudGlyph` dropped (front_page.slint: not drawn).
#[test]
fn a_block_whose_photos_are_all_in_the_cloud_shows_the_cloud() {
    let card = Card {
        name: "Holiday".into(),
        path: std::env::temp_dir().join("falcon-startpins-fixture"),
        own: Own::Ordinary,
        readable: true,
        availability_known: true,
        cloud: false,
        photos_all_online_only: false,
        counted: true,
        photos: 0,
        folders: 2,
        kind: Kind::OnlyFolders,
        marks: None,
        covers: [None, None, None],
        blocks: vec![cloud_block("In the cloud", true), cloud_block("On the computer", false)],
    };
    for (scale, w) in [(1.0, 480.0), (view::PIN_SCALE, 320.0)] {
        let row = view::card_row(&card, Rect::new(0.0, 0.0, w, 200.0), Look::Folders, scale, (-1.0, -1.0), 100, |_, _| slint::Image::default());
        let blocks: Vec<ui::FrontBlock> = row.blocks.iter().collect();
        let (b, g, c) = (&blocks[0], blocks[0].glyph.clone(), blocks[0].cloud.clone());
        assert!(near(c.w, g.w * 20.0 / 64.0) && near(c.h, c.w) && c.w > 0.0, "scale {scale}: the cloud 20/64 of the outline ({g:?}, {c:?})");
        assert!(near(c.x + c.w / 2.0, g.x + g.w / 2.0), "scale {scale}: centred across the outline");
        assert!(c.y > g.y && c.y + c.h < g.y + g.h, "scale {scale}: inside the outline");
        assert!(near(blocks[1].cloud.w, 0.0), "scale {scale}: none on a block with photos on the computer");
        assert!(b.at.w > 0.0);
    }
    // Drawn on the start screen.
    let app = boot(1600.0, 1000.0);
    app.set_empty_state(true);
    app.set_count_all(0);
    app.set_start_screen_shown(true);
    let drawn = view::card_row(&card, Rect::new(0.0, 0.0, 320.0, 169.0), Look::Folders, view::PIN_SCALE, (-1.0, -1.0), 100, |_, _| slint::Image::default());
    let b = drawn.blocks.row_data(0).unwrap();
    app.set_pinned_folder_cards(ModelRc::new(VecModel::from(vec![ui::PinnedFolderCard { name: "Holiday".into(), card: drawn, ..Default::default() }])));
    app.set_pinned_card_places(ModelRc::new(VecModel::from(vec![ui::FrontRect { x: 400.0, y: 0.0, w: 320.0, h: 169.0 }])));
    app.set_pinned_plus_at(ui::FrontRect { x: 738.0, y: 0.0, w: 320.0 / 3.0, h: 212.0 * 2.0 / 3.0 });
    app.set_pinned_rows_h(169.0);
    flush();
    let clouds = find(&app, "FolderBlock::cloud");
    assert_eq!(clouds.len(), 1, "one block's cloud");
    let c = rect(&clouds[0]);
    let card_at = rect(&find(&app, "StartScreen::card")[0]);
    assert!(near(c.0, card_at.0 + b.at.x + b.cloud.x) && near(c.1, card_at.1 + b.at.y + b.cloud.y) && near(c.2, b.cloud.w), "drawn where Rust put it ({c:?})");
}

/// "COULDN'T READ THIS FOLDER" ON THE PHOTO VIEW SHOWS THE FOLDER WITH AN X (GONEFOLDER; the owner, 6 December 2026,
/// message 856: "use x icon"). The empty stage's three messages, each published as the app does
/// (`set_empty_stage_text`): with "Couldn't read this folder" the start screen's plain folder is replaced by the
/// Library's folder with an x (`FolderBlockGlyph`, `crossed`), centred where the plain folder is (down, within half a
/// px, its bottom line on sharp pixels), as wide as its drawing (line centre to line centre), in its grey; the heading
/// stands where it stood. With "No photos in this folder" and
/// "No folder open": the plain folder, no x.
///
/// FALSIFIER (landing_navigation.rs `set_empty_stage_text`): `app.set_empty_unreadable(..)` dropped: no x with
/// "Couldn't read this folder".
#[test]
fn couldnt_read_this_folder_shows_the_folder_with_an_x() {
    let app = boot(1600.0, 1000.0);
    app.set_empty_state(true);
    app.set_count_all(0);
    let state = |english: &'static str| {
        crate::support::set_empty_stage_text(&app, english);
        flush();
        let plain = find(&app, "StartScreen::plainfolder");
        let gone = find(&app, "StartScreen::gonefolder");
        let heading = find(&app, "StartScreen::heading");
        assert_eq!(heading.len(), 1, "{english}: the heading");
        assert_eq!(heading[0].accessible_label().as_deref(), Some(english), "{english}: its words");
        (plain.first().map(rect), gone.first().map(rect), rect(&heading[0]))
    };
    let (plain, none, heading) = state(tr_noop!("No folder open"));
    let plain = plain.expect("No folder open: the plain folder");
    assert!(none.is_none(), "No folder open: no x");
    let (plain_too, none, heading_too) = state(tr_noop!("No photos in this folder"));
    assert!(plain_too.is_some() && none.is_none(), "No photos in this folder: the plain folder, no x");
    assert_eq!(heading_too.1, heading.1, "the heading's place");
    let (no_plain, gone, heading_gone) = state(tr_noop!("Couldn't read this folder"));
    let gone = gone.expect("Couldn't read this folder: the folder with an x");
    assert!(no_plain.is_none(), "Couldn't read this folder: the plain folder is not drawn as well");
    assert!(app.get_empty_unreadable());
    // Centred where the plain folder is (its 60 px box is centred in the 80 px one, and its drawing in its box).
    let mid = |r: R| (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
    let (a, b) = (mid(plain), mid(gone));
    assert!((a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() <= 0.5, "centred where the plain folder is: {plain:?} {gone:?}");
    // As wide as the plain folder's drawing at 100 % (icon scale 0: line centres 7.5 to 52.5 px of its 60, `LineIcon`
    // drawing 1:1), its own proportions; a Path draws its line inside its box, so the box is a line more.
    assert_eq!(app.global::<ui::Theme>().get_icon_scale(), 0, "100 %: the first icon scale");
    // Down, its bottom line on a half px (a 1.4 px line is one real px and a bit: sharpest on half pixels), within half a
    // px of the middle.
    let wide: f32 = 52.5 - 7.5;
    assert!((gone.2 - (wide + 1.4)).abs() < 0.01, "as wide as the plain folder's drawing: {gone:?}");
    // Its own proportions, but for its tab's top line, a whole px above the bottom line (within half a px).
    assert!((gone.3 - 1.4 - (gone.3 - 1.4).round()).abs() < 0.01 && (gone.3 - 1.4 - wide * 38.6 / 62.6).abs() <= 0.5, "its own proportions, its top a whole px above its bottom: {gone:?}");
    let bottom_line = gone.1 + gone.3 - 0.7;
    assert!((bottom_line - bottom_line.floor() - 0.5).abs() < 0.01, "its bottom line on a half px: {gone:?}");
    assert_eq!(heading_gone.1, heading.1, "the heading stands where it stood");
    // Back to "No photos in this folder": the plain folder again.
    let (plain_again, none, _) = state(tr_noop!("No photos in this folder"));
    assert!(plain_again.is_some() && none.is_none() && !app.get_empty_unreadable(), "the plain folder again");
}

/// THE FOLDER WITH AN X IS AS SHARP AS THE PLAIN FOLDER AT EVERY SCALE (GONEFOLDER, 6 December 2026; the owner, message
/// 851: "making visuals right is your responsibility"). At 100 %, 125 %, 150 % and 200 % the folder with an x on
/// "Couldn't read this folder" stands its level lines on the real pixels' sharp phase (half pixels for a line an odd
/// number of real pixels wide, whole pixels for an even number): its bottom line (the box's bottom less half a line) and
/// its tab's top line (the box's top plus half a line), its width the plain folder's at that icon scale. The body's top
/// line is the drawing's own (`shoulder`), which the rig cannot read: its sharpness is measured in the look lane's frames.
///
/// FALSIFIER (front_page.slint `gonefolder`): `tall: Math.round(38.6 * self.unit) / self.unit;` dropped (the drawing's
/// own 38.6 units tall: the tab's top line off the phase at every scale).
#[test]
fn the_folder_with_an_x_is_sharp_at_every_scale() {
    for (scale, span) in [(1.0_f32, 45.0_f32), (1.25, 45.3333), (1.5, 45.3333), (2.0, 45.5)] {
        let app = crate::test_rig::boot_photo_scaled(1600.0, 1000.0, scale);
        app.set_empty_state(true);
        app.set_count_all(0);
        crate::support::set_empty_stage_text(&app, tr_noop!("Couldn't read this folder"));
        flush();
        let g = rect(&find(&app, "StartScreen::gonefolder").into_iter().next().expect("the folder with an x"));
        let line = 1.4;
        let real_line = (line * scale).round();
        let phase = if real_line as i32 % 2 == 1 { 0.5 } else { 0.0 };
        let on_phase = |y: f32| {
            let r = y * scale - phase;
            (r - r.round()).abs() < 0.02
        };
        assert!((g.2 - (span + line)).abs() < 0.01, "{scale}: the plain folder's width: {g:?}");
        assert!(on_phase(g.1 + g.3 - line / 2.0), "{scale}: its bottom line on the sharp phase: {g:?}");
        assert!(on_phase(g.1 + line / 2.0), "{scale}: its tab's top line on the sharp phase: {g:?}");
        let tall_px = (g.3 - line) * scale;
        assert!((tall_px - span / 62.6 * 38.6 * scale).abs() <= 0.5, "{scale}: within half a real px of its own proportions: {g:?}");
    }
}

/// A photo of the approved test set linked in (or copied) under a generated name.
fn real_photo(from: &Path, to: &Path) {
    if fs::hard_link(from, to).is_err() {
        fs::copy(from, to).unwrap();
    }
}

/// One drawn card for the sheet: `L` its place under the rows' top, then the front page dump's lines (`C` the card, `S`
/// each cover slot, `B` each block with its cloud), each cover's picture written to `<set>-<card>-<slot>.rgba`.
fn dump_card(out: &Path, set: &str, i: usize, place: &ui::FrontRect, c: &ui::FrontCard, path: &str) -> String {
    let r4 = |r: &ui::FrontRect| format!("{} {} {} {}", r.x, r.y, r.w, r.h);
    let marks: Vec<String> = c.line.marks.iter().map(|m| format!("{}:{}", m.at, u8::from(m.reject))).collect();
    let mut text = format!("L\t{}\t{}\n", r4(place), path);
    text += &format!(
        "C\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
        c.line.name, c.look, c.count, r4(&c.at), c.bar_y, c.button_y, marks.join(","), c.line.picks, c.line.rejects, c.line.photos
    );
    for (s, cover) in c.covers.iter().enumerate() {
        let (w, h) = match cover.picture.to_rgba8() {
            Some(px) if cover.state == 1 => {
                fs::write(out.join(format!("{set}-{i}-{s}.rgba")), px.as_bytes()).unwrap();
                (px.width(), px.height())
            }
            _ => (0, 0),
        };
        text += &format!("S\t{}\t{}\t{w}\t{h}\n", cover.state, r4(&cover.at));
    }
    for b in c.blocks.iter() {
        let cells: Vec<String> = b.cells.iter().map(|k| format!("{}:{}", r4(&k.at), k.kind)).collect();
        text += &format!(
            "B\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            b.name, b.kind, b.plus, r4(&b.at), r4(&b.glyph), b.more, r4(&b.more_at), b.more_size, r4(&b.chev), cells.join(";"), r4(&b.cloud)
        );
    }
    text
}

/// FOR THE OWNER'S SHEET, NOT A CHECK (`FALCON_PINS_DUMP=<folder>` and `FALCON_PINS_PHOTOS=<the approved test photos>`,
/// run with `--ignored`): generated folders with neutral names under `<folder>/gen` (the covers the test set's real
/// photos, linked in under generated names; the other photos empty files that only count; marks), pinned in a store in
/// `<folder>` (never the person's own list), read by the REAL folder facts service through the REAL start screen state
/// in windows of the sheet's sizes, and the start screen as it lays them out written to `pins-<set>.txt` (`Q` the rows'
/// height, the "+"'s place and its dashes; then each card) for the picture lane (`platform-tests/stage_look_pins.rs`):
/// three pins at 2560 (a 4K window at 150 %); nine at 1600 and at the smallest window; one pin away; no pins. And
/// `cloud.txt`: a folder card whose first block's photos are all only in the cloud (a fixture: no cloud file is made),
/// at two thirds and as the front page draws it. No file name of the test set is printed or written. Without the
/// variables it does nothing.
#[test]
#[ignore = "writes the sheet's cards; run by name with FALCON_PINS_DUMP set"]
fn dump_the_pins_for_the_sheet() {
    let (Some(out), Some(photos)) = (std::env::var_os("FALCON_PINS_DUMP").map(PathBuf::from), std::env::var_os("FALCON_PINS_PHOTOS").map(PathBuf::from)) else { return };
    let mut real: Vec<PathBuf> = Vec::new();
    let mut stack = vec![photos];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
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
    let made = out.join("gen");
    let _ = fs::remove_dir_all(&made);
    let next = std::cell::Cell::new(0usize);
    let fill = |dir: &Path, covers: usize, more: usize, raws: usize| {
        fs::create_dir_all(dir).unwrap();
        for _ in 0..covers {
            let k = next.get();
            next.set(k + 1);
            real_photo(&real[(k * 5) % real.len()], &dir.join(format!("a{k:04}.jpg")));
        }
        for i in 0..more {
            fs::write(dir.join(format!("m{i:04}.jpg")), []).unwrap();
        }
        for i in 0..raws {
            fs::write(dir.join(format!("r{i:04}.cr3")), []).unwrap();
            fs::write(dir.join(format!("r{i:04}.jpg")), []).unwrap();
        }
    };
    let marks = |dir: &Path, n: usize, total: usize| {
        let mut body = String::from("{\"photos\":{");
        for m in 0..n {
            let i = (m * 7919 + 13) % total;
            let what = if m % 5 == 2 { "reject" } else { "flag" };
            body += &format!("{}\"m{i:04}\":{{\"{what}\":true}}", if m == 0 { "" } else { "," });
        }
        body += "}}";
        fs::write(dir.join(crate::support::SELECTION_FILE), body).unwrap();
    };
    // The folders to pin: photos with marks; only folders; photos and folders; then more of each, one "No photos".
    let harbour = made.join("2026-01-04 Harbour");
    fill(&harbour, 3, 180, 0);
    marks(&harbour, 24, 180);
    let islands = made.join("2026-02-11 Islands");
    fill(&islands.join("North beach"), 3, 0, 40);
    fill(&islands.join("Ferry"), 3, 25, 0);
    fill(&islands.join("Lighthouse"), 3, 12, 30);
    for (n, k) in [("Day 1", 0), ("Day 2", 1), ("Day 3", 2)] {
        fill(&islands.join("Villages").join(n), 0, 10 * k, 10 * (2 - k));
    }
    let old_town = made.join("2026-04-19 Old town");
    fill(&old_town, 3, 60, 0);
    marks(&old_town, 9, 60);
    for (i, n) in ["Streets", "Church", "Square", "Museum", "Cafe"].iter().enumerate() {
        fill(&old_town.join(n), 0, 10 + i, if i % 2 == 0 { 10 } else { 0 });
    }
    let market = made.join("2026-05-08 Market");
    fill(&market, 3, 40, 12);
    marks(&market, 6, 40);
    let garden = made.join("2026-06-21 Garden");
    fill(&garden.join("Roses"), 0, 20, 0);
    fill(&garden.join("Pond"), 0, 0, 15);
    let station = made.join("2026-07-30 Station");
    fs::create_dir_all(&station).unwrap();
    fs::write(station.join("readme.txt"), b"x").unwrap();
    let lakeside = made.join("2026-09-03 Lakeside");
    fill(&lakeside, 3, 30, 0);
    marks(&lakeside, 4, 30);
    let hills = made.join("2026-10-24 Hill walk");
    fill(&hills, 3, 0, 33);
    let workshop = made.join("2026-11-07 Workshop");
    fill(&workshop.join("Tools"), 0, 18, 0);
    fill(&workshop.join("Wood"), 0, 0, 12);
    // On a drive that is not connected (never made).
    let away = PathBuf::from(if cfg!(windows) { "Q:\\Photos\\2025-12-20 Snow" } else { "/Volumes/Card/2025-12-20 Snow" });

    let three = vec![harbour.clone(), islands.clone(), old_town.clone()];
    let nine = vec![harbour.clone(), islands.clone(), old_town.clone(), market, garden, station, lakeside.clone(), hills, workshop];
    let sets: [(&str, Vec<PathBuf>, (f32, f32)); 5] = [
        ("three", three, (2560.0, 1440.0)),
        ("nine-1600", nine.clone(), (1600.0, 1000.0)),
        ("nine-small", nine, (640.0, 360.0)),
        ("away", vec![harbour, away, lakeside], (1600.0, 1000.0)),
        ("none", Vec::new(), (1600.0, 1000.0)),
    ];
    for (set, pins, size) in sets {
        let store = Store { file: out.join(format!("pinned-{set}.json")) };
        let _ = fs::remove_file(&store.file);
        for p in &pins {
            done(store.pin(p.clone()));
        }
        let rig = Rig::new(&store, size.0, size.1);
        let n = pins.len();
        // Every card in view (all of them, for the sheet's sake) so every cover is made.
        let ready = |c: &[ui::PinnedFolderCard]| c.len() == n && c.iter().all(|c| !c.available || (c.counted && c.covers.iter().all(|s| s.state != 0)));
        let limit = Instant::now() + Duration::from_secs(60);
        loop {
            let _ = rig.state.borrow_mut().tick(&rig.app, &rig.facts, true, None);
            rig.state.borrow_mut().before_render(&rig.app);
            rig.app.invoke_pinned_folders_viewport(0, i32::try_from(n).unwrap());
            flush();
            if ready(&rig.rows()) && !rig.state.borrow().pending() {
                break;
            }
            assert!(Instant::now() < limit, "{set}: the cards did not fill in");
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = rig.state.borrow_mut().tick(&rig.app, &rig.facts, true, None);
        flush();
        let plus = rig.app.get_pinned_plus_at();
        let mut text = format!("Q\t{}\t{} {} {} {}\t{}\n", rig.app.get_pinned_rows_h(), plus.x, plus.y, plus.w, plus.h, rig.app.get_pinned_plus_dashes());
        let places: Vec<ui::FrontRect> = rig.app.get_pinned_card_places().iter().collect();
        for (i, (row, place)) in rig.rows().iter().zip(&places).enumerate() {
            text += &dump_card(&out, set, i, place, &row.card, row.path.as_str());
        }
        fs::write(out.join(format!("pins-{set}.txt")), text).unwrap();
        println!("PINS-DUMP: {set}: {n} cards");
    }
    // The block's cloud: a fixture card of folders, its first block's photos all only in the cloud.
    let mut blocks = vec![cloud_block("Day trip", true), cloud_block("Evening", false)];
    blocks[1].kind = Kind::Finished;
    blocks.push(Block { kind: Kind::Both, ..cloud_block("Boats", false) });
    let card = Card {
        name: "2026-08-15 Coast".into(),
        path: made.join("2026-08-15 Coast"),
        own: Own::Ordinary,
        readable: true,
        availability_known: true,
        cloud: false,
        photos_all_online_only: false,
        counted: true,
        photos: 0,
        folders: blocks.len(),
        kind: Kind::OnlyFolders,
        marks: None,
        covers: [None, None, None],
        blocks,
    };
    let pinned = view::card_row(&card, Rect::new(0.0, 0.0, view::PIN_W, view::pinned_card_height(Look::Folders)), Look::Folders, view::PIN_SCALE, (-1.0, -1.0), 240, |_, _| slint::Image::default());
    let front = view::card_row(&card, Rect::new(0.0, 0.0, 480.0, view::card_height(Look::Folders)), Look::Folders, 1.0, view::bar_and_button(Look::Folders), 240, |_, _| slint::Image::default());
    let zero = ui::FrontRect::default();
    let text = dump_card(&out, "cloud", 0, &zero, &pinned, "") + &dump_card(&out, "cloud", 1, &zero, &front, "");
    fs::write(out.join("cloud.txt"), text).unwrap();
    println!("PINS-DUMP: written to {}", out.display());
}

#[path = "pin_words_tests.rs"]
mod pin_words;

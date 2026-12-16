//! THE FRONT PAGE SCROLLS WITHOUT BUILDING ITS CARDS AGAIN (LAG7, 2 December 2026; the owner's report, number 11:
//! wheel-scrolling a front page built every held card again, about 56 on the owner's 4K screen, each time a row of
//! cards passed one view above the top edge). Rows
//! written as what the person does, each through the REAL folder facts service and the REAL page wiring (`tick`,
//! `before_render`) on a generated year, counted by the page's own work counts ([`work`]): cards made, cards written in
//! place, whole writes, images made from pixels.
//!
//! And one count of the work on the owner's shape, not a check (`measure_a_scroll_on_the_owners_shape`, run by name).

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use slint::Model;

use super::wiring_tests::{cards, marks, png, service, settle, tick, Maker, Scratch};
use super::*;
use crate::folder_opening::front_nav;
use crate::test_rig::{boot_photo, boot_photo_scaled, flush, frame, wheel};

/// A year of `n` folders of three generated photos each (every third with marks), opened as a front page in a window
/// of 1600 x 900 (three columns), its cards in view counted and with their covers.
fn year_page(n: usize) -> (Scratch, ui::MainWindow, crate::folder_facts::FolderFacts) {
    let scratch = Scratch::new();
    for i in 0..n {
        let dir = scratch.0.join(format!("e{i:03}"));
        std::fs::create_dir_all(&dir).unwrap();
        for k in 0..3u8 {
            png(&dir.join(format!("m{k:04}.png")), [40 * (k + 1), (i % 200) as u8, 160]);
        }
        if i % 3 == 0 {
            marks(&dir, 2, 3);
        }
    }
    let (app, facts) = (boot_photo(1600.0, 900.0), service());
    app.set_empty_state(true);
    app.set_front_page_folder(scratch.0.to_string_lossy().as_ref().into());
    settle(&app, &facts, &Default::default());
    (scratch, app, facts)
}

/// Whether two rows of the window are the same row, not one written again: a card's row is made with a covers list of
/// its own, so the same list is the same row. (A whole row cannot be compared: Slint holds that an image with no
/// picture differs from another with none, so a row with an empty picture never equals itself.)
fn same_row(a: &ui::FrontCard, b: &ui::FrontCard) -> bool {
    a.line.path == b.line.path && a.covers == b.covers
}

/// The paths of the cards the window holds, in its order.
fn held(app: &ui::MainWindow) -> Vec<String> {
    cards(app).iter().map(|c| c.line.path.to_string()).collect()
}

/// The page brought to `y` px down and settled there (its cards in view counted and with their covers).
fn settle_at(app: &ui::MainWindow, facts: &crate::folder_facts::FolderFacts, y: f32) {
    app.set_front_scroll_y(-y);
    before_render(app);
    settle(app, facts, &Default::default());
    frame(app);
}

/// One row of cards' pitch on this page (the second row's top less the first's).
fn pitch(app: &ui::MainWindow) -> f32 {
    let ys: Vec<f32> = cards(app).iter().map(|c| c.at.y).collect();
    let first = ys.iter().copied().fold(f32::MAX, f32::min);
    ys.iter().copied().filter(|&y| y > first + 1.0).fold(f32::MAX, f32::min) - first
}

/// The scroll place 4 px past the one at which the first held row of cards leaves the held cards (its foot one view
/// above the view's top): one row of cards crossing.
fn next_crossing(app: &ui::MainWindow) -> f32 {
    let foot = cards(app).iter().map(|c| c.at.y + c.at.h).fold(f32::MAX, f32::min);
    foot + app.get_stage_h() + 4.0
}

/// The cards made, written in place and whole writes since `w0`.
fn since(w0: Work) -> (usize, usize, usize) {
    let w = work();
    (w.made - w0.made, w.written - w0.written, w.whole - w0.whole)
}

/// SCROLLING ONE ROW OF CARDS MAKES ONLY THE CARDS THAT ENTER: on a page of 90 folders settled in its middle, a scroll
/// down by which the top row of the held cards leaves them (a row of cards crossing), and back up by as much: each
/// makes exactly the cards that entered the held set, writes no card that stayed, makes no whole list again, and leaves
/// the window holding the page's cards in their order.
///
/// FALSIFIER (window_rows.rs, seen red: 27 made for 6 entering, one whole write): `want.start >= old.end` →
/// `want.start != old.start` in `Rows::write`'s first test (the run made whole whenever its first card changes, as the
/// page did before LAG7).
#[test]
fn scrolling_one_row_of_cards_makes_only_the_cards_that_enter() {
    let (_scratch, app, facts) = year_page(90);
    let row = pitch(&app);
    settle_at(&app, &facts, 8.0 * row);
    let page: Vec<String> = VIEW.with(|v| v.borrow().as_ref().map(|v| v.feeder.model().cards.iter().map(|c| c.path.display().to_string()).collect())).unwrap();
    let top = -app.get_front_scroll_y();
    for (what, y) in [("down", next_crossing(&app)), ("back up", top)] {
        let before: HashSet<String> = held(&app).into_iter().collect();
        let w0 = work();
        app.set_front_scroll_y(-y);
        before_render(&app);
        frame(&app);
        let after = held(&app);
        let entered = after.iter().filter(|p| !before.contains(*p)).count();
        assert!(entered > 0 && after.len() < 90, "{what}: a row entered the held cards ({entered} of {})", after.len());
        assert!(before.iter().any(|p| !after.contains(p)), "{what}: a row left the held cards");
        assert_eq!(since(w0), (entered, 0, 0), "{what}: cards made, written and whole writes on one row's scroll");
        let at = page.iter().position(|p| *p == after[0]).unwrap();
        assert_eq!(after, page[at..at + after.len()].to_vec(), "{what}: the window holds the page's cards in order");
    }
    app.set_front_page_folder("".into());
    tick(&app, &facts, &Default::default());
}

/// A CARD THAT STAYS ON THE PAGE SENDS NO PICTURE AGAIN: on the same scroll by one row, every card that stays holds the
/// very same cover images (the same pixel buffers, so the graphics card has them already), and the only images made
/// from pixels are those of the cards that entered.
///
/// FALSIFIER: the same break as the row above (the staying cards are made again: none of them is the same row).
#[test]
fn a_card_that_stays_on_the_page_sends_no_picture_again() {
    let (_scratch, app, facts) = year_page(90);
    let row = pitch(&app);
    settle_at(&app, &facts, 8.0 * row);
    let buffers = |app: &ui::MainWindow| -> Vec<(String, Vec<usize>)> {
        cards(app)
            .iter()
            .map(|c| (c.line.path.to_string(), c.covers.iter().filter_map(|s| s.picture.to_rgba8()).map(|p| p.as_bytes().as_ptr() as usize).collect()))
            .collect()
    };
    let before = buffers(&app);
    assert!(before.iter().filter(|(_, b)| !b.is_empty()).count() >= 9, "the cards in view have their covers");
    let model = app.get_front_cards();
    // The rows of the cards that stay, as the window holds them: they must be the same rows after the scroll.
    let rows_before: Vec<ui::FrontCard> = model.iter().collect();
    let w0 = work();
    app.set_front_scroll_y(-next_crossing(&app));
    before_render(&app);
    frame(&app);
    let after = buffers(&app);
    let staying: Vec<&(String, Vec<usize>)> = after.iter().filter(|(p, _)| before.iter().any(|(q, _)| q == p)).collect();
    for (path, b) in &staying {
        let was = &before.iter().find(|(q, _)| q == path).unwrap().1;
        assert_eq!(was, b, "a card that stayed shows the same pixel buffers");
    }
    let rows_after: Vec<ui::FrontCard> = app.get_front_cards().iter().collect();
    let kept_rows = rows_after.iter().filter(|r| rows_before.iter().any(|b| same_row(b, r))).count();
    assert_eq!(kept_rows, staying.len(), "every staying card is the same row (its covers' model the same), not a new one");
    let entered_pictures: usize = after.iter().filter(|(p, _)| !before.iter().any(|(q, _)| q == p)).map(|(_, b)| b.len()).sum();
    let w = work();
    assert!(w.images - w0.images <= entered_pictures, "images made: {} for {entered_pictures} pictures of the entering cards", w.images - w0.images);
    app.set_front_page_folder("".into());
    tick(&app, &facts, &Default::default());
}

/// A CARD THAT LEAVES AND RETURNS HANDS OVER THE SAME PICTURE BUFFER: the page's first card, its covers shown, scrolled
/// far out of the held cards and back: its covers are the same pixel buffers as before (the graphics card keeps a
/// picture by its buffer, so the same buffer is not sent again while it is kept there).
///
/// FALSIFIER (front_page_view.rs, seen red): `Image::from_rgba8(px)` → `Image::from_rgba8(slint::SharedPixelBuffer::
/// clone_from_slice(px.as_bytes(), px.width(), px.height()))` in `front_card` (a fresh copy of the pixels each write).
#[test]
fn a_card_that_leaves_and_returns_hands_over_the_same_picture_buffer() {
    let (_scratch, app, facts) = year_page(90);
    let first = |app: &ui::MainWindow| -> (String, Vec<usize>) {
        let c = cards(app).into_iter().next().expect("a card");
        (c.line.path.to_string(), c.covers.iter().filter_map(|s| s.picture.to_rgba8()).map(|p| p.as_bytes().as_ptr() as usize).collect())
    };
    let (path, was) = first(&app);
    assert_eq!(was.len(), 3, "the first card shows its three covers");
    settle_at(&app, &facts, app.get_front_content_h() - app.get_stage_h());
    assert!(!held(&app).contains(&path), "the first card left the held cards");
    settle_at(&app, &facts, 0.0);
    let (back, now) = first(&app);
    assert_eq!(back, path);
    assert_eq!(now, was, "the same pixel buffers came back");
    app.set_front_page_folder("".into());
    tick(&app, &facts, &Default::default());
}

/// A JUMP TO THE END BUILDS ONLY THE CARDS NEAR THE END: from the top of a page of 90 folders, the scroll bar dragged to
/// the end in one picture: the window holds only the cards within a view of the end and makes only those.
///
/// FALSIFIER (front_page_view.rs, seen red with no other break that touches what is held): `let first =
/// l.cards.iter().position(near).unwrap_or(l.cards.len());` → `let first = 0;` in `View::refresh` (every card from the
/// top down is held).
#[test]
fn a_jump_to_the_end_builds_only_the_cards_near_the_end() {
    let (_scratch, app, facts) = year_page(90);
    let w0 = work();
    let end = app.get_front_content_h() - app.get_stage_h();
    app.set_front_scroll_y(-end);
    before_render(&app);
    frame(&app);
    let w = work();
    let view_h = app.get_stage_h();
    let rows = cards(&app);
    assert!(rows.iter().all(|c| c.at.y + c.at.h >= end - view_h), "only cards within a view of the end are held");
    assert!(rows.len() < 45, "{} cards held at the end", rows.len());
    assert_eq!(w.made - w0.made, rows.len(), "the cards made are the cards held at the end");
    app.set_front_page_folder("".into());
    tick(&app, &facts, &Default::default());
}

/// A year of `n` folders of `photos` photos each (the first three generated pictures, the others empty files that only
/// count) with `marked` of them marked in every folder, opened as a front page in `app` and settled.
fn marked_page(app: &ui::MainWindow, n: usize, photos: usize, marked: usize) -> (Scratch, crate::folder_facts::FolderFacts) {
    let scratch = Scratch::new();
    for i in 0..n {
        let dir = scratch.0.join(format!("e{i:03}"));
        std::fs::create_dir_all(&dir).unwrap();
        for k in 0..photos {
            if k < 3 {
                png(&dir.join(format!("m{k:04}.png")), [40 * (k as u8 + 1), (i % 200) as u8, 160]);
            } else {
                std::fs::write(dir.join(format!("m{k:04}.jpg")), []).unwrap();
            }
        }
        marks(&dir, marked, photos);
    }
    let facts = service();
    app.set_empty_state(true);
    app.set_front_page_folder(scratch.0.to_string_lossy().as_ref().into());
    settle(app, &facts, &Default::default());
    frame(app);
    (scratch, facts)
}

/// Each held card's path and its marks as the folder facts gave them (the page's own model).
fn page_marks() -> Vec<(String, std::sync::Arc<[crate::folder_facts::Mark]>)> {
    VIEW.with(|c| {
        let slot = c.borrow();
        let view = slot.as_ref().expect("a front page is open");
        view.feeder.model().cards.iter().filter_map(|c| Some((c.path.display().to_string(), c.marks.as_ref()?.positions.clone()))).collect()
    })
}

/// A NEW DISPLAY SCALE GIVES EVERY HELD CARD ITS MARKS BAR FOR THE NEW ROOM: a page of 12 folders of 600 photos with 300
/// marks each, at 100 % (a bar has room for 240 marks), the window moved to a screen at 150 % (room for 360): at the next
/// picture, with no scroll, every held card's bar is thinned for 360.
///
/// FALSIFIER (front_page_view.rs): `slots,` → `slots: 0,` in `sig` (the signature does not hold the bar's room, so a
/// held card keeps the bar thinned for the old scale).
#[test]
fn a_new_display_scale_gives_every_held_card_its_marks_bar_for_the_new_room() {
    let app = boot_photo(1600.0, 900.0);
    let (_scratch, facts) = marked_page(&app, 12, 600, 300);
    let given = page_marks();
    let bar = |path: &str, room: usize| given.iter().find(|(p, _)| p == path).map(|(_, m)| crate::row_menu::thin(m, room).len());
    let at_100: Vec<(String, usize)> = cards(&app).iter().map(|c| (c.line.path.to_string(), c.line.marks.row_count())).collect();
    assert!(at_100.len() >= 6, "{} cards held", at_100.len());
    for (path, n) in &at_100 {
        assert_eq!(Some(*n), bar(path, 240), "at 100 % the bar is thinned for 240");
        assert_ne!(bar(path, 240), bar(path, 360), "the page's marks are thinned differently at the two scales");
    }
    app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: 1.5 });
    app.window().set_size(slint::LogicalSize::new(1600.0, 900.0));
    before_render(&app);
    frame(&app);
    let at_150 = cards(&app);
    assert_eq!(at_150.len(), at_100.len(), "the same cards are held");
    let stale = at_150.iter().filter(|c| Some(c.line.marks.row_count()) != bar(c.line.path.as_str(), 360)).count();
    assert_eq!(stale, 0, "held cards whose marks bar is still thinned for the old scale");
    app.set_front_page_folder("".into());
    tick(&app, &facts, &Default::default());
}

/// ONE FACT ARRIVING LOOKS AT NO CARD'S MARKS ONE BY ONE WHEN THEY DID NOT CHANGE: a page of 60 folders of 300 photos
/// with 150 marks each, at 2560 x 1440 at 150 % (the owner's 4K screen), settled; then one fact arrives (what a cover's
/// arrival does: the page's facts changed, so every held card is looked at again). The marks are the folder facts'
/// same lists, so not one mark is compared.
///
/// FALSIFIER (front_page_view.rs): `if std::sync::Arc::ptr_eq(&self.0, &other.0) {` → `if false {` in `MarksSig::eq`
/// (every held card's marks compared mark by mark: the count before the fix).
#[test]
fn a_fact_arriving_compares_no_marks_that_did_not_change() {
    let app = boot_photo_scaled(2560.0, 1440.0, 1.5);
    let (_scratch, facts) = marked_page(&app, 60, 300, 150);
    let held = cards(&app).len();
    let w0 = work();
    VIEW.with(|c| {
        let mut slot = c.borrow_mut();
        let view = slot.as_mut().expect("a front page is open");
        view.dirty = true;
        view.refresh(&app);
    });
    let w = work();
    assert_eq!(w.written - w0.written, 0, "no card is written: nothing it draws changed");
    assert_eq!(w.compared - w0.compared, 0, "marks compared one by one for one fact, {held} cards held");
    app.set_front_page_folder("".into());
    tick(&app, &facts, &Default::default());
}

/// A FLING NEVER SHOWS A PLACE WITHOUT ITS CARD: the wheel moved hard down the page and back, several screens a
/// picture as a fling's fastest pictures are, then slower: in every picture, every card whose place lies in the view is
/// one the window holds (it is drawn in that picture), at the place the page is drawn at.
///
/// FALSIFIER (front_page_view.rs, seen red): `if view.seen != frame_facts(app) {` → `if view.seen.0 != frame_facts(app).0
/// {` in `before_render` (the held cards follow the scroll only at the tick).
#[test]
fn a_fling_never_shows_a_place_without_its_card() {
    let (_scratch, app, facts) = year_page(90);
    let view_h = app.get_stage_h();
    let (x, y) = (800.0, 450.0);
    let (mut pictures, mut deepest) = (0, 0.0f32);
    for dy in [-2400.0, -1800.0, -1200.0, -700.0, -300.0, -120.0, 2600.0, 1900.0, 1100.0, 500.0, 150.0, 60.0] {
        for _ in 0..3 {
            wheel(&app, x, y, dy);
            before_render(&app);
            frame(&app);
            pictures += 1;
            let scroll = -app.get_front_scroll_y();
            deepest = deepest.max(scroll);
            let shown: HashSet<String> = held(&app).into_iter().collect();
            let layout = VIEW.with(|v| v.borrow().as_ref().map(|v| v.layout.cards.clone())).unwrap();
            let page: Vec<String> = VIEW.with(|v| v.borrow().as_ref().map(|v| v.feeder.model().cards.iter().map(|c| c.path.display().to_string()).collect())).unwrap();
            for (r, p) in layout.iter().zip(&page) {
                if r.y + r.h > scroll && r.y < scroll + view_h {
                    assert!(shown.contains(p), "picture {pictures} at {scroll}: a card in view is not held");
                }
            }
        }
    }
    assert!(pictures > 30 && deepest > 4.0 * view_h, "the wheel moved the page far ({deepest})");
    app.set_front_page_folder("".into());
    tick(&app, &facts, &Default::default());
}

/// A FACT ARRIVING FOR ONE CARD WRITES ONLY THAT CARD: while a page of 30 folders fills in (names, then each card's
/// count, marks and covers, a few cards a tick), every card the window writes in place in a tick is a card whose drawing
/// that tick changed (its look, count, marks or a cover); a card whose facts did not change is never written.
///
/// FALSIFIER (window_rows.rs, seen red): `if self.sigs[k] != s {` → `if true {` in `Rows::write` (every card held is
/// written again whenever any fact arrives).
#[test]
fn a_fact_arriving_for_one_card_writes_only_that_card() {
    let scratch = Scratch::new();
    for i in 0..30 {
        let dir = scratch.0.join(format!("e{i:03}"));
        std::fs::create_dir_all(&dir).unwrap();
        for k in 0..2 + i % 3 {
            png(&dir.join(format!("m{k:04}.png")), [30 * (k as u8 + 1), i as u8, 90]);
        }
    }
    let (app, facts) = (boot_photo(1600.0, 900.0), service());
    app.set_empty_state(true);
    app.set_front_page_folder(scratch.0.to_string_lossy().as_ref().into());
    // What a card's row draws, as plain values (its place, look, count, facts, every mark, its covers' states and
    // buffers, its blocks), and the row itself (a row written again is a new row).
    let drawn = |c: &ui::FrontCard| -> String {
        let covers: Vec<String> = c.covers.iter().map(|s| format!("{}:{:?}", s.state, s.picture.to_rgba8().map(|p| p.as_bytes().as_ptr() as usize))).collect();
        let l = &c.line;
        let marks: Vec<(f32, bool)> = l.marks.iter().map(|m| (m.at, m.reject)).collect();
        let blocks: Vec<String> = c
            .blocks
            .iter()
            .map(|b| format!("{} {} {} {} {:?}", b.name, b.kind, b.plus, b.more, b.cells.iter().map(|k| k.kind).collect::<Vec<_>>()))
            .collect();
        format!(
            "{:?} {} {} {:?} {:?} {:?} {:?}",
            (c.at.x, c.at.y, c.at.w, c.at.h),
            c.look,
            c.count,
            (l.counted, l.photos, l.folders, l.kind, l.picks, l.rejects, l.cloud),
            marks,
            covers,
            blocks
        )
    };
    let (mut written, mut wasted) = (0, 0);
    let limit = Instant::now() + Duration::from_secs(30);
    loop {
        let rows: Vec<ui::FrontCard> = app.get_front_cards().iter().collect();
        let w0 = work();
        tick(&app, &facts, &Default::default());
        before_render(&app);
        frame(&app);
        let (_, w, _) = since(w0);
        written += w;
        for now in app.get_front_cards().iter() {
            if let Some(was) = rows.iter().find(|r| r.line.path == now.line.path) {
                if !same_row(was, &now) && drawn(was) == drawn(&now) {
                    wasted += 1;
                }
            }
        }
        if !pending() && cards(&app).iter().all(|c| c.look != 0) {
            break;
        }
        assert!(Instant::now() < limit, "the page did not fill");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(written >= 10, "facts arrived for cards already held ({written} written)");
    assert_eq!(wasted, 0, "cards written though nothing they draw changed");
    app.set_front_page_folder("".into());
    tick(&app, &facts, &Default::default());
}

// ── THE MEASUREMENT (not a check) ─────────────────────────────────────────────────────────────────────────────────

/// THE FRONT PAGE'S SCROLL ON THE OWNER'S SHAPE, COUNTED (`FALCON_LAG7_DATA=<folder>` and `FALCON_FRONTPAGE_PHOTOS=<the
/// approved test photos>`, run by name with `--ignored`; without the variables it does nothing). A generated year of 146
/// folders (`<folder>/gen/2026`; neutral names) in the owner's mix: most with photos of their own (40 to 1500, the
/// covers the test set's real photos linked in, the others empty files that only count, marks on seven in ten of them,
/// up to 40 % of the photos), some with photos and folders, some with folders only. Read by the REAL folder facts
/// service through the REAL page wiring in a window of 2560 x 1440 at 150 % (the owner's 4K screen). Counts only (the
/// round's times are taken once on the joined trunk).
///
/// Printed (`LAG7 ...` lines):
/// - THE FILL: from the page's open until its cards in view have their first and then their sharp (480 px) covers:
///   the tick at which each card in view got them (the order a person sees covers arrive), and the most cards made or
///   written in one tick.
/// - THE SCROLL: the page from its top to its end and back at 40 px a picture (the tick every other picture, as at
///   62.5 Hz under 120 pictures a second): per picture with work, the cards made, written, whole writes, images made
///   from pixels and marks carried; and the totals, with the pictures in which a row of cards crossed the top edge.
#[test]
#[ignore = "a measurement; run by name with FALCON_LAG7_DATA and FALCON_FRONTPAGE_PHOTOS set"]
fn measure_a_scroll_on_the_owners_shape() {
    let (Some(out), Some(photos)) = (std::env::var_os("FALCON_LAG7_DATA").map(PathBuf::from), std::env::var_os("FALCON_FRONTPAGE_PHOTOS").map(PathBuf::from)) else { return };
    let maker = Maker::new(photos);
    let year = out.join("gen").join("2026");
    if !year.join("done").exists() {
        let _ = std::fs::remove_dir_all(out.join("gen"));
        for k in 0..146usize {
            let dir = year.join(format!("2026-{:02}-{:02} Event {k:03}", 1 + (k / 13) % 12, 1 + k % 28));
            let n = 40 + (k * 137) % 1460;
            let marked = |dir: &Path, n: usize| {
                if k % 10 < 7 {
                    marks(dir, n * (5 + (k * 7) % 36) / 100, n);
                }
            };
            match k % 20 {
                0..=11 => {
                    maker.fill(&dir, 3, n, 0, 0);
                    marked(&dir, n);
                }
                12..=16 => {
                    maker.fill(&dir, 3, n / 2, n / 4, 0);
                    marked(&dir, n / 2);
                    for s in 0..2 + k % 3 {
                        maker.fill(&dir.join(format!("Part {s}")), 0, 20 + s * 7, 0, 0);
                    }
                }
                _ => {
                    for s in 0..2 + k % 5 {
                        maker.fill(&dir.join(format!("Day {s}")), 0, 30 + s * 11, 10, 0);
                    }
                }
            }
        }
        std::fs::write(year.join("done"), b"").unwrap();
    }
    let app = boot_photo_scaled(2560.0, 1440.0, 1.5);
    app.set_empty_state(true);
    let facts = service();
    let front = RefCell::new(front_nav::State::default());
    let cover_px = |c: &ui::FrontCard| -> Vec<u32> { c.covers.iter().filter(|s| s.state == 1).filter_map(|s| s.picture.to_rgba8()).map(|p| p.width().max(p.height())).collect() };

    // THE FILL.
    app.set_front_page_folder(year.to_string_lossy().as_ref().into());
    let mut ticks = 0usize;
    let mut first_at: std::collections::HashMap<String, usize> = Default::default();
    let mut sharp_at: std::collections::HashMap<String, usize> = Default::default();
    let mut most = 0usize;
    let limit = Instant::now() + Duration::from_secs(300);
    loop {
        let w0 = work();
        tick(&app, &facts, &front);
        before_render(&app);
        frame(&app);
        flush();
        let (made, written, _) = since(w0);
        most = most.max(made + written);
        ticks += 1;
        let view = -app.get_front_scroll_y() + app.get_stage_h();
        let in_view: Vec<ui::FrontCard> = cards(&app).into_iter().filter(|c| c.at.y < view).collect();
        for c in &in_view {
            let px = cover_px(c);
            if !px.is_empty() {
                first_at.entry(c.line.name.to_string()).or_insert(ticks);
            }
            if !px.is_empty() && px.len() == c.covers.iter().filter(|s| s.state == 1).count() && px.iter().all(|&p| p >= 480) {
                sharp_at.entry(c.line.name.to_string()).or_insert(ticks);
            }
        }
        let photo_cards = in_view.iter().filter(|c| c.look == 1 || c.look == 3).count();
        if !in_view.is_empty() && first_at.len() >= photo_cards && sharp_at.len() >= photo_cards && !pending() {
            break;
        }
        assert!(Instant::now() < limit, "the fill did not end ({} first, {} sharp of {photo_cards})", first_at.len(), sharp_at.len());
        std::thread::sleep(Duration::from_millis(16));
    }
    let list = |m: &std::collections::HashMap<String, usize>| {
        let mut v: Vec<(&String, &usize)> = m.iter().collect();
        v.sort();
        v.iter().map(|(n, t)| format!("{}:{t}", &n[n.len() - 3..])).collect::<Vec<_>>().join(" ")
    };
    println!("LAG7 FILL: {} cards held, {} in view with covers; ticks until settled {ticks}; most cards made or written in one tick {most}", cards(&app).len(), first_at.len());
    println!("LAG7 FILL first covers (card:tick): {}", list(&first_at));
    println!("LAG7 FILL sharp covers (card:tick): {}", list(&sharp_at));

    // THE SCROLL.
    let end = app.get_front_content_h() - app.get_stage_h();
    let mut places: Vec<f32> = Vec::new();
    let mut y = 0.0f32;
    while y < end {
        y = (y + 40.0).min(end);
        places.push(y);
    }
    let down = places.len();
    let back: Vec<f32> = places.iter().rev().skip(1).copied().chain(std::iter::once(0.0)).collect();
    places.extend(back);
    let mut crossings = 0usize;
    let mut total = Work::default();
    let first_held = |app: &ui::MainWindow| app.get_front_cards().row_data(0).map(|c| c.line.path.to_string());
    for (n, &y) in places.iter().enumerate() {
        let was_first = first_held(&app);
        let w0 = work();
        app.set_front_scroll_y(-y);
        if n % 2 == 0 {
            tick(&app, &facts, &front);
        }
        before_render(&app);
        frame(&app);
        let w = work();
        let d = Work { made: w.made - w0.made, written: w.written - w0.written, whole: w.whole - w0.whole, images: w.images - w0.images, marks: w.marks - w0.marks, compared: w.compared - w0.compared };
        total = Work { made: total.made + d.made, written: total.written + d.written, whole: total.whole + d.whole, images: total.images + d.images, marks: total.marks + d.marks, compared: total.compared + d.compared };
        let crossed = first_held(&app) != was_first;
        crossings += usize::from(crossed);
        if d != Work::default() || crossed {
            println!(
                "LAG7 PICTURE {n} ({}) at {y:.0}: made {} written {} whole {} images {} marks {}{}",
                if n < down { "down" } else { "up" }, d.made, d.written, d.whole, d.images, d.marks, if crossed { " CROSSING" } else { "" }
            );
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    println!("LAG7 SCROLL {} pictures ({down} down, {} up), {crossings} row crossings at the top edge", places.len(), places.len() - down);
    println!("LAG7 SCROLL total: made {} written {} whole {} images {} marks {}", total.made, total.written, total.whole, total.images, total.marks);
    app.set_front_page_folder("".into());
    tick(&app, &facts, &front);
}

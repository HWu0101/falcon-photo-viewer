//! THE FOLDERS PANEL ANSWERS AT ONCE, AND A FACT COSTS ITS OWN ROW (lag11, 1 December 2026; the lag round's items 7
//! and 8). A child of `folders_panel_tests.rs` (its helpers, the presses of `folders_panel_stay_tests.rs`, the owner's
//! shape of `folders_panel_smooth_tests.rs`).
//!
//! THE MEASUREMENT (`measure_the_first_fill_and_the_presses`, run by name): a tree of the owner's shape (150 or 1000
//! folders with photos beside the open one, 40 inside it), made of the approved test set's real photos linked in under
//! generated names, read by the real folder facts service through the real panel in the window the test rig boots (no
//! window on screen), at the app's own pace (one tick every 16 ms).
//! - The first fill: how often every row's place is worked out again and how many rows that is, the rows written, the
//!   time the panel's tick takes in each second, and when the rows in view have their counts and their thumbnails.
//! - The presses: the pictures from a press to the complete picture, for a fold, an unfold, a click on a folder and
//!   the panel opened again on the same folder. PICTURE 0 is what the window holds when the press's own handlers have
//!   run and no tick has: what is drawn when the window paints before the next tick. Picture k: after k ticks.
//!
//! THE BOUNDS: what the measurement found is held by counts of work, not by times. A fact about one folder writes that
//! folder's row and works out no other row's place; a folder far from the view costs nothing until it comes near; a
//! row in view shows a fact in the tick it arrives.
//!
//! THE PRESSES: the first picture after an arrow's press, and the first picture of a panel opened again on the folder
//! it was closed on, hold the rows where they stand at rest, before any tick has run.
//!
//! THE SLIDE: the panel slides in whole screen pixels from a resting place that does not move, at four scales
//! (`the_panel_slides_in_whole_screen_pixels_from_a_resting_place_that_does_not_move`).
//!
//! WHAT THE CLOSED PANEL KEEPS IS FOR THE FOLDER AND THE FOLDERS OF NOW: a panel opened again after the view changed
//! (`..._after_the_view_changed_...`) or after Falcon made a folder there (`..._after_falcon_made_a_folder_...`) opens
//! as before (its rows from the tick, the new folder among them); the pins of now: `folders_panel_pin_tests.rs`.

use super::smooth::{owners_shape, real_photos};
use super::stay::{make, press_arrow, press_name};
use super::*;
use crate::folder_facts::{Counts, Fact};

/// A tree far taller than the view: `days` folders of one picture each under "year", the one in the middle open.
/// Returns the folders and the open one.
fn tall(scratch: &Scratch, days: usize) -> (Vec<PathBuf>, PathBuf) {
    let year = scratch.0.join("year");
    let all: Vec<PathBuf> = (0..days).map(|i| make(year.join(format!("day{i:03}")))).collect();
    let open = all[days / 2].clone();
    (all, open)
}

/// A count as the service answers it: so many photos of the folder's own, so many folders inside.
fn count(photos: usize, folders: usize) -> Counts {
    Counts { photos, online_only: 0, with_raw: 0, finished_only: 0, folders, own_folders: 0, children: Vec::new().into() }
}

/// One tick with `open` the open folder, and the window's own work after it.
fn step(app: &ui::MainWindow, facts: &FolderFacts, open: &Path) {
    tick(app, facts, Some(open));
    frame(app);
    flush();
}

/// A COUNT ARRIVING FOR ONE FOLDER WRITES ONE ROW, AND NO OTHER ROW IS LOOKED AT. A tree of 60 folders at rest. The
/// service answers a count for one folder in view (given to the feeder as a tick takes it, `give`): the next tick
/// works out no row's place again and writes exactly that folder's slot, which shows the new count.
///
/// FALSIFIER (folder_tree/feeder.rs `Feeder::fact`, seen red: "one count: every row's place was worked out again"): a
/// fact about one folder is said to change the layout (`Some(folder) => changed`, the rule before).
#[test]
fn a_count_arriving_for_one_folder_writes_one_row() {
    let scratch = Scratch::new();
    let (_, open) = tall(&scratch, 60);
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    let rows = until(&app, &facts, &open, "the tree at rest", |r| r.iter().any(|l| l.line.open && !l.count.is_empty()) && !pending());
    let (scroll, view_h) = (-app.get_folders_panel_scroll(), app.get_folders_panel_view_h());
    let seen = rows
        .iter()
        .find(|r| r.shape == Shape::Photos as i32 && !r.line.open && r.y >= scroll && r.y + r.h <= scroll + view_h)
        .expect("a folder in view beside the open one");
    let (wrote, laid) = (written(), laid_out());
    give(Fact::Counts { folder: PathBuf::from(seen.line.path.as_str()), counts: count(77, 0) });
    step(&app, &facts, &open);
    assert_eq!(laid_out(), laid, "one count: every row's place was worked out again");
    assert_eq!(written() - wrote, 1, "one count writes one row");
    assert_eq!(named(&lines(&app), seen.line.name.as_str()).count, "77", "the row shows the count");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// A FACT FOR A FOLDER FAR FROM THE VIEW WRITES NOTHING UNTIL ITS ROW COMES NEAR. The same tree; the service answers
/// a count for the last folder, far under the view: 123 photos, and two folders inside (which gives the row its
/// arrow). The next tick writes no row and works out no row's place. The person scrolls to the list's end: the row is
/// drawn from its facts, with the count and the arrow.
///
/// FALSIFIER (folders_panel.rs `TreePanel::touch`, seen red: "the row has its arrow"): a row without a slot is left
/// before it is placed again (`if !self.slot_of.contains_key(&Some(path.clone())) { continue; }` before
/// `self.lines[i] = now`).
#[test]
fn a_fact_for_a_folder_far_from_the_view_writes_nothing_until_its_row_comes_near() {
    let scratch = Scratch::new();
    let (days, open) = tall(&scratch, 60);
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    let rows = until(&app, &facts, &open, "the tree at rest", |r| r.iter().any(|l| l.line.open && !l.count.is_empty()) && !pending());
    assert!(!rows.iter().any(|r| r.line.name == "day059"), "the last folder is far from the view");
    let (wrote, laid) = (written(), laid_out());
    give(Fact::Counts { folder: days[59].clone(), counts: count(123, 2) });
    step(&app, &facts, &open);
    assert_eq!(laid_out(), laid, "a fact for a folder far from the view: no row's place is worked out");
    assert_eq!(written(), wrote, "a fact for a folder far from the view writes no row");
    // The person scrolls to the list's end.
    app.set_folders_panel_scroll(-(app.get_folders_panel_content_h() - app.get_folders_panel_view_h()));
    step(&app, &facts, &open);
    let rows = lines(&app);
    let row = named(&rows, "day059");
    assert_eq!(row.count, "123", "the row shows the count that arrived while it was far away");
    assert!(row.arrow_pointed && row.chevron_x >= 0.0, "the row has its arrow (it holds folders)");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// A ROW IN VIEW SHOWS ITS COUNT AND ITS THUMBNAIL IN THE TICK THEY ARRIVE, AS BEFORE. A panel opened on 60 folders,
/// filled by the real service. After every tick, from the first to the tree at rest, each folder's row in view shows
/// exactly what the feeder's row holds (`held`): its count, and whether it has a picture. So a count or a thumbnail is
/// on screen no tick later than the tick that took it from the service, which is when it was on screen before facts
/// stopped working out every row's place.
///
/// FALSIFIER (folders_panel.rs `TreePanel::touch`, seen red: "is not on screen in the tick it arrived"): the row a
/// fact named is not noted for writing (`self.touched.push(i);` removed).
#[test]
fn a_row_in_views_count_and_thumbnail_are_never_later_than_before() {
    let scratch = Scratch::new();
    let (_, open) = tall(&scratch, 60);
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    let limit = Instant::now() + Duration::from_secs(30);
    let (mut ticks, mut compared) = (0, 0);
    while ticks < 3 || pending() {
        step(&app, &facts, &open);
        ticks += 1;
        let feeder = held();
        let (scroll, view_h) = (-app.get_folders_panel_scroll(), app.get_folders_panel_view_h());
        for r in lines(&app).iter().filter(|r| r.shape == Shape::Photos as i32 && r.y + r.h > scroll && r.y < scroll + view_h) {
            let (count, picture) = feeder.get(r.line.path.as_str()).unwrap_or_else(|| panic!("{} has a row in the feeder", r.line.name));
            assert_eq!(r.count.as_str(), count, "tick {ticks}: the count of {} is not on screen in the tick it arrived", r.line.name);
            assert_eq!(r.line.thumb_valid, *picture, "tick {ticks}: the thumbnail of {} is not on screen in the tick it arrived", r.line.name);
            compared += usize::from(!count.is_empty());
        }
        assert!(Instant::now() < limit, "the tree at rest: not within 30 s");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(compared > 20, "rows in view had their counts while the tree filled ({compared} compared)");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// What a picture shows of the tree: each row near the view with its place and its fold, top to bottom.
fn picture(app: &ui::MainWindow) -> Vec<(String, i32, f32, bool, bool)> {
    lines(app).iter().map(|r| (r.line.path.to_string(), r.shape, r.y, r.folded, r.line.open)).collect()
}

/// The rows in view that show a thumbnail's shape: how many, how many with their count, how many with their picture.
fn in_view_facts(app: &ui::MainWindow) -> (usize, usize, usize) {
    let (scroll, view_h) = (-app.get_folders_panel_scroll(), app.get_folders_panel_view_h());
    let rows: Vec<ui::TreeLine> =
        lines(app).into_iter().filter(|r| r.shape == Shape::Photos as i32 && r.y + r.h > scroll && r.y < scroll + view_h).collect();
    (rows.len(), rows.iter().filter(|r| !r.count.is_empty()).count(), rows.iter().filter(|r| r.line.thumb_valid).count())
}

/// One tick and the window's own work after it, at the app's pace: returns the tick's time in ms, and sleeps to the
/// next 16 ms.
fn paced(app: &ui::MainWindow, facts: &FolderFacts, open: &Path) -> f64 {
    let t = Instant::now();
    tick(app, facts, Some(open));
    let ms = t.elapsed().as_secs_f64() * 1e3;
    frame(app);
    flush();
    if let Some(rest) = Duration::from_millis(16).checked_sub(t.elapsed()) {
        std::thread::sleep(rest);
    }
    ms
}

/// Ticks at the app's pace until the panel has no work left (and at least three): what the fill cost, printed.
fn fill(app: &ui::MainWindow, facts: &FolderFacts, open: &Path, what: &str) {
    let (laid, wrote, start) = (laid_out(), written(), Instant::now());
    let mut ticks: Vec<f64> = Vec::new();
    let (mut counts_at, mut thumbs_at) = (None, None);
    while ticks.len() < 3 || pending() {
        ticks.push(paced(app, facts, open));
        let (n, counted, pictured) = in_view_facts(app);
        let at = (ticks.len(), start.elapsed().as_secs_f64() * 1e3);
        if n > 0 && counted == n { counts_at.get_or_insert(at); } else { counts_at = None; }
        if n > 0 && pictured == n { thumbs_at.get_or_insert(at); } else { thumbs_at = None; }
        assert!(start.elapsed() < Duration::from_secs(900), "the tree at rest: not within 900 s");
    }
    let secs = start.elapsed().as_secs_f64();
    let (calls, rows) = (laid_out().0 - laid.0, laid_out().1 - laid.1);
    let spent: f64 = ticks.iter().sum();
    let worst = ticks.iter().copied().fold(0.0, f64::max);
    let over = ticks.iter().filter(|t| **t > 4.0).count();
    println!(
        "LAG11-FILL {what}: at rest after {:.0} ms, {} ticks; places worked out {calls} times ({:.0} a second), {rows} rows in all; \
         {} rows written; the tick took {spent:.0} ms in all ({:.1} ms in each second), the worst {worst:.2} ms, {over} over 4 ms; \
         the rows in view had their counts at tick {} ({:.0} ms) and their thumbnails at tick {} ({:.0} ms)",
        secs * 1e3, ticks.len(), calls as f64 / secs, written() - wrote, spent / secs,
        counts_at.map_or(0, |c| c.0), counts_at.map_or(-1.0, |c| c.1), thumbs_at.map_or(0, |c| c.0), thumbs_at.map_or(-1.0, |c| c.1),
    );
}

/// The pictures from now (a press just made, no tick yet) to the tree at rest: the first picture that shows the rows
/// where they stand at rest, and how many pictures there were.
fn pictures(app: &ui::MainWindow, facts: &FolderFacts, open: &Path) -> (usize, usize) {
    frame(app);
    flush();
    let mut seen = vec![picture(app)];
    while seen.len() < 4 || pending() {
        paced(app, facts, open);
        seen.push(picture(app));
        assert!(seen.len() < 4000, "the tree at rest");
    }
    let rest = seen.last().unwrap().clone();
    (seen.iter().position(|p| *p == rest).unwrap(), seen.len())
}

/// The rows near the view by name and place, and the list's place: what a picture shows of where the rows stand.
fn stand(app: &ui::MainWindow) -> (Vec<(String, i32, f32, bool)>, f32) {
    (lines(app).iter().map(|r| (r.line.path.to_string(), r.shape, r.y, r.folded)).collect(), -app.get_folders_panel_scroll())
}

/// THE FIRST PICTURE AFTER AN ARROW'S PRESS IS COMPLETE. "day20" is the open folder among 40 and holds six folders.
/// The person presses its arrow: before any tick has run (the window's own work only: what it paints when it paints
/// before the next tick), the six folders are gone and every row under them stands where it stands at rest. They
/// press it again: the six folders are back, in the same way.
///
/// FALSIFIER (folders_panel.rs `fold`, seen red: "the first picture after the fold"): the press only notes the change
/// for the next tick (`tree.settle(app, listing);` and `panel.show_tree(app, listing);` removed).
#[test]
fn the_first_picture_after_an_arrows_press_is_complete() {
    let scratch = Scratch::new();
    let (_, open) = tall(&scratch, 40);
    for i in 0..6 {
        make(open.join(format!("card{i}")));
    }
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    until(&app, &facts, &open, "the tree at rest", |r| r.iter().any(|l| l.line.name == "card5") && !pending());
    for (what, cards) in [("fold", false), ("unfold", true)] {
        press_arrow(&app, &lines(&app), "day020");
        // No tick: the window's own work only.
        frame(&app);
        flush();
        let first = stand(&app);
        assert_eq!(first.0.iter().any(|r| r.0.ends_with("card3")), cards, "the first picture after the {what}: the folders inside");
        for _ in 0..4 {
            step(&app, &facts, &open);
        }
        until(&app, &facts, &open, "the tree at rest", |_| !pending());
        assert_eq!(first, stand(&app), "the first picture after the {what} is the picture at rest");
    }
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// A PANEL OPENED AGAIN ON THE SAME FOLDER HAS ITS ROWS IN ITS FIRST PICTURE. A panel at rest on "day20" among 40
/// folders is closed (a tick sees it closed and takes its rows down), and opened again by the title bar's folder icon
/// (the window's one opener of the panel). Before any tick has run, the rows near the view stand where they stand
/// when the tree is at rest again, the open folder's row in view; then their counts arrive as they always did.
///
/// FALSIFIER (folders_panel.rs `frame_at_location`, seen red: "the first picture of the panel opened again holds its
/// rows"): the closing panel keeps nothing (`KEPT.with(|k| *k.borrow_mut() = None);` in place of `= kept`).
#[test]
fn a_panel_opened_again_has_its_rows_in_its_first_picture() {
    let scratch = Scratch::new();
    let (_, open) = tall(&scratch, 40);
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    until(&app, &facts, &open, "the tree at rest", |r| r.iter().any(|l| l.line.open && !l.count.is_empty()) && !pending());
    let before = stand(&app);
    // Closed: the tick takes the rows down.
    app.set_folders_panel_open(false);
    step(&app, &facts, &open);
    assert!(lines(&app).is_empty(), "the closed panel holds no rows");
    // Opened again by the title bar's folder icon. No tick: the window's own work only.
    app.invoke_toolbar_action("folders".into(), 0.0, 0.0);
    assert!(app.get_folders_panel_open(), "the folder icon opened the panel");
    frame(&app);
    flush();
    let first = stand(&app);
    assert!(first.0.len() > 10 && first.0.iter().any(|r| r.0.ends_with("day020")), "the first picture of the panel opened again holds its rows ({} rows)", first.0.len());
    assert_eq!(first, before, "the rows stand where they stood before the panel closed");
    // The names are asked again, and the counts arrive as for any tree.
    for _ in 0..3 {
        step(&app, &facts, &open);
    }
    let rows = until(&app, &facts, &open, "the tree at rest again", |r| r.iter().any(|l| l.line.open && !l.count.is_empty()) && !pending());
    assert_eq!(first, stand(&app), "the first picture is the picture at rest");
    assert!(rows.iter().filter(|r| r.shape == Shape::Photos as i32).all(|r| !r.count.is_empty()), "the counts arrived");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// A PANEL OPENED AGAIN AFTER THE VIEW CHANGED OPENS AS BEFORE. The panel closed on its folder at rest; then, with no
/// tick between, the title row's folder becomes another one (the photo view shows another folder's photo, as after a
/// switch between the photo view and a parked Library on another folder), and the panel is opened: its first picture
/// holds none of the old folder's rows (the tick makes the tree, as before the closed panel kept its names).
///
/// FALSIFIER (folders_panel.rs `opened`, seen red: "the first picture after the view changed holds the old folder's
/// rows"): the check of the title row's folder at the opening removed.
#[test]
fn a_panel_opened_again_after_the_view_changed_opens_as_before() {
    let scratch = Scratch::new();
    let (all, open) = tall(&scratch, 40);
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    until(&app, &facts, &open, "the tree at rest", |r| r.iter().any(|l| l.line.open && !l.count.is_empty()) && !pending());
    app.set_folders_panel_open(false);
    step(&app, &facts, &open);
    // Another folder's photo in the photo view, with no tick since.
    let other = &all[3];
    crate::title_row::set_crumbs(&app, &[
        crate::title_row::Crumb { text: "day003".into(), path: other.display().to_string(), file: false },
        crate::title_row::Crumb { text: "photo.png".into(), path: other.join("photo.png").display().to_string(), file: true },
    ]);
    app.invoke_toolbar_action("folders".into(), 0.0, 0.0);
    assert!(app.get_folders_panel_open(), "the folder icon opened the panel");
    frame(&app);
    flush();
    assert!(lines(&app).is_empty(), "the first picture after the view changed holds the old folder's rows ({} rows)", lines(&app).len());
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(other));
}

/// A PANEL OPENED AGAIN AFTER FALCON MADE A FOLDER THERE OPENS AS BEFORE, WITH THAT FOLDER. The panel closed on its
/// folder at rest; a photo is moved to `Rejected` inside it (the folder made on disk, and the photo view's reread
/// asked, as Falcon's move does); the panel opened again holds no kept rows in its first picture, and its tree at rest
/// has the `Rejected` row.
///
/// FALSIFIER (file_queue.rs `Reread::want`, seen red: "the first picture after Falcon made a folder holds the kept
/// rows"): `folders_panel::forget_kept()` not called there.
#[test]
fn a_panel_opened_again_after_falcon_made_a_folder_opens_as_before() {
    let scratch = Scratch::new();
    let (_, open) = tall(&scratch, 40);
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    until(&app, &facts, &open, "the tree at rest", |r| r.iter().any(|l| l.line.open && !l.count.is_empty()) && !pending());
    app.set_folders_panel_open(false);
    step(&app, &facts, &open);
    make(open.join("Rejected"));
    crate::file_queue::Reread::default().want(open.clone(), true);
    app.invoke_toolbar_action("folders".into(), 0.0, 0.0);
    frame(&app);
    flush();
    assert!(lines(&app).is_empty(), "the first picture after Falcon made a folder holds the kept rows ({} rows)", lines(&app).len());
    let rows = until(&app, &facts, &open, "the tree at rest with Rejected", |r| r.iter().any(|l| l.line.name == "Rejected") && !pending());
    assert!(rows.iter().any(|l| l.line.open), "the open folder's row");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// THE SEARCH LIST'S WORDS, MEASURED (run by name; generated folders only). 300 folders of different name lengths,
/// each with three folders named "sel-…": the text "sel" finds 900 folders under 300 different parents, so every
/// result row has its own parent path to cut. The list is scrolled from its top to its end, 216 px a tick (rows are
/// 60 px), twice. Printed: the widths asked for and the ones Slint measured (the rest were kept), the time the rows'
/// words took and the time of the whole tick.
#[test]
#[ignore = "a measurement; run by name"]
fn measure_the_search_list_scrolled() {
    let scratch = Scratch::new();
    let year = scratch.0.join("year");
    let mut open = PathBuf::new();
    for i in 0..300 {
        let day = year.join(format!("day{i:03}{}", "-long".repeat(i % 7)));
        for inside in ["sel-a", "sel-b", "sel-c"] {
            std::fs::create_dir_all(day.join(inside)).unwrap();
        }
        if i == 0 {
            open = make(day);
        }
    }
    let app = boot_photo(2560.0, 1440.0);
    app.set_motion_ui(false);
    app.set_folders_panel_open(true);
    flush();
    wire(&app);
    let facts = FolderFacts::for_test();
    until(&app, &facts, &open, "the tree at rest", |r| r.iter().any(|l| l.line.open) && !pending());
    app.invoke_folders_find_focus(true);
    app.invoke_folders_find_edited("sel".into());
    let limit = Instant::now() + Duration::from_secs(120);
    while !search::status().is_some_and(|s| matches!(s.view, crate::folder_search::View::Results { still_looking: false }) && s.total >= 900) || pending() {
        step(&app, &facts, &open);
        assert!(Instant::now() < limit, "the results: not within 120 s");
        std::thread::sleep(Duration::from_millis(2));
    }
    let view_h = app.get_folders_panel_view_h();
    let end = app.get_folders_find_content_h() - view_h;
    println!("LAG11-WORDS {} results; the list is {} px tall, its view {view_h} px", search::status().map_or(0, |s| s.total), end + view_h);
    for pass in ["the first time", "again"] {
        app.set_folders_panel_scroll(0.0);
        for _ in 0..3 {
            step(&app, &facts, &open);
        }
        let from = find::measured();
        let (mut ticks, mut y): (Vec<f64>, f32) = (Vec::new(), 0.0);
        while y < end {
            y = (y + 216.0).min(end);
            app.set_folders_panel_scroll(-y);
            let t = Instant::now();
            tick(&app, &facts, Some(&open));
            ticks.push(t.elapsed().as_secs_f64() * 1e3);
            frame(&app);
            flush();
        }
        let now = find::measured();
        let words = (now.2 - from.2).as_secs_f64() * 1e3;
        let all: f64 = ticks.iter().sum();
        println!(
            "LAG11-WORDS scrolled to the end {pass}: {} ticks of 216 px; widths asked for {}, measured by Slint {}; the rows' words took \
             {words:.1} ms in all ({:.3} ms a tick), the ticks {all:.0} ms in all ({:.2} ms a tick, the worst {:.2} ms)",
            ticks.len(), now.0 - from.0, now.1 - from.1, words / ticks.len() as f64, all / ticks.len() as f64,
            ticks.iter().copied().fold(0.0, f64::max),
        );
    }
    app.invoke_folders_find_cancel();
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// THE MEASUREMENT. `FALCON_LAG11_TREE`: where the trees are made (on the test photos' drive, so they are linked, not
/// copied); `FALCON_PHOTO_TEST_DIR_WINDOWS`: the approved set; `FALCON_LAG11_N`: the folders beside the open one (150
/// without it). Without the first two it does nothing.
#[test]
#[ignore = "a measurement; run by name with FALCON_LAG11_TREE and the test set's variable"]
fn measure_the_first_fill_and_the_presses() {
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let (Some(root), Some(photos)) = (var("FALCON_LAG11_TREE"), var("FALCON_PHOTO_TEST_DIR_WINDOWS")) else { return };
    let n: usize = std::env::var("FALCON_LAG11_N").ok().and_then(|n| n.parse().ok()).unwrap_or(150);
    let real = real_photos(&photos);
    assert!(real.len() >= 8, "the test set's photos");
    let root = root.join(format!("tree-{n}"));
    std::fs::create_dir_all(&root).unwrap();
    // The big tree's folders hold fewer stills that only count: the folders are what is measured.
    let open = owners_shape(&root, &real, n, 40, if n > 300 { 30 } else { 300 });
    // The owner's window: 4K at 150 %.
    let app = boot_photo(2560.0, 1440.0);
    app.set_motion_ui(false);
    wire(&app);
    let facts = FolderFacts::for_test();
    app.set_folders_panel_open(true);
    flush();
    for round in 0..2 {
        fill(&app, &facts, &open, &format!("{n} folders, the panel opened ({})", if round == 0 { "first time" } else { "again, same folder" }));
        println!("LAG11-FILL the window holds {} rows; the tree is {} px tall, its view {} px", app.get_folders_panel_rows().row_count(), app.get_folders_panel_content_h(), app.get_folders_panel_view_h());
        if round == 0 {
            for what in ["fold", "unfold"] {
                let rows = lines(&app);
                let here = rows.iter().find(|r| r.line.open).expect("the open folder's row");
                let (x, y) = at(&app, here, here.chevron_x + 7.0);
                hover(&app, x, y);
                let (wrote, laid) = (written(), laid_out());
                click(&app, x, y);
                println!(
                    "LAG11-PRESS {what}: the press itself wrote {} slots and worked out every row's place {} times ({} rows)",
                    written() - wrote, laid_out().0 - laid.0, laid_out().1 - laid.1
                );
                let (first, all) = pictures(&app, &facts, &open);
                println!("LAG11-PRESS {what}: complete in picture {first} of {all}");
            }
            // The panel closed and opened again on the same folder: picture 0, then each picture's rows.
            app.set_folders_panel_open(false);
            paced(&app, &facts, &open);
            // By the title bar's folder icon: the window's one opener of the panel.
            app.invoke_toolbar_action("folders".into(), 0.0, 0.0);
            flush();
            frame(&app);
            flush();
            let (seen, counted, pictured) = in_view_facts(&app);
            println!("LAG11-PRESS the panel opened again: picture 0 holds {} rows ({seen} with a thumbnail's shape in view, {counted} with their count, {pictured} with their picture)", lines(&app).len());
            let mut log = Vec::new();
            for k in 1..=8 {
                paced(&app, &facts, &open);
                let (seen, counted, pictured) = in_view_facts(&app);
                log.push(format!("{k}: {} rows, {seen}/{counted}/{pictured}", lines(&app).len()));
            }
            println!("LAG11-PRESS the panel opened again, pictures 1 to 8 (rows, in view / counted / pictured): {}", log.join("; "));
        }
    }
    // A click on a folder beside the open one: the tick that carries the new open folder, then to rest.
    let rows = lines(&app);
    let other = rows.iter().find(|r| r.shape == Shape::Photos as i32 && !r.line.open && r.line.name.starts_with("Event")).expect("a folder beside the open one");
    let next = PathBuf::from(other.line.path.as_str());
    press_name(&app, &rows, other.line.name.as_str());
    let (first, all) = pictures(&app, &facts, &next);
    println!("LAG11-PRESS a click on a folder beside the open one: complete in picture {first} of {all} (picture 1 is the first tick with the new open folder)");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&next));
}

/// THE PANEL SLIDES IN WHOLE SCREEN PIXELS FROM A RESTING PLACE THAT DOES NOT MOVE (the owner, 1 December 2026: "the
/// panel could move in whole screen pixels instead"; the offset-only form of the Review panel, the toast and the
/// export sheet, the lag round's fix of 2 December). At the scales 1.0, 1.25, 1.5 and 2.0 the panel rests EXACTLY
/// where it rested before the whole-pixel work (3 px from the left, 3 px under the title bar, unrounded), with motion
/// off at once; opened with motion on and the window's clock stepped 16 ms at a time to the end of its 200 ms slide,
/// every place it stands at is that resting place less a whole number of screen pixels, straight above it; it starts
/// 8 px above, ends there, moves down only and through several places.
///
/// FALSIFIER (folders_panel.slint `fppanel`, seen red: "the slide's offset on a part of a screen pixel"): the offset
/// unrounded, as before the whole-pixel work (`y: root.content-top + 3px - (1.0 - root.eff) * 8px;`).
#[test]
fn the_panel_slides_in_whole_screen_pixels_from_a_resting_place_that_does_not_move() {
    let place = |app: &ui::MainWindow| {
        let found = find(app, "MainWindow::fpwrap / FoldersPanel::fppanel");
        assert_eq!(found.len(), 1, "the panel is mounted");
        let r = rect(&found[0]);
        (r.0, r.1)
    };
    let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3;
    for scale in [1.0f32, 1.25, 1.5, 2.0] {
        let app = crate::test_rig::boot_photo_scaled(1280.0, 800.0, scale);
        // The display's scale as the window's own property, as the app sets it before a frame (`window_render.rs`).
        app.set_win_sf(scale);
        let top = app.get_content_top();
        let rest = (3.0, top + 3.0);
        app.set_motion_ui(true);
        // Opened and closed once first: the rig gives an animated value read for the first time its end value at
        // once (see `the_big_panels_glass_carries_the_panels_fade`); closing, the panel's own `changed glass-geo`
        // reads the slide's value back to 0, as in the app, so the next opening slides from there.
        app.set_folders_panel_open(true);
        flush();
        frame(&app);
        app.set_folders_panel_open(false);
        flush();
        frame(&app);
        app.set_folders_panel_open(true);
        flush();
        frame(&app);
        let mut seen = vec![place(&app)];
        for _ in 0..16 {
            i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
            flush();
            seen.push(place(&app));
        }
        for (x, y) in &seen {
            let off = (rest.1 - y) * scale;
            assert!(
                (off - off.round()).abs() < 2e-3,
                "at {scale}: the slide's offset on a part of a screen pixel ({x}, {y}; rests at {rest:?}): {seen:?}"
            );
            assert!((*x - rest.0).abs() < 1e-3, "at {scale}: the panel slides straight down: {seen:?}");
        }
        assert!(near(seen[0], (rest.0, rest.1 - 8.0)), "at {scale}: the slide starts 8 px above the resting place: {seen:?}");
        assert!(near(*seen.last().unwrap(), rest), "at {scale}: the slide ends at the resting place {rest:?}: {seen:?}");
        assert!(seen.windows(2).all(|w| w[1].1 >= w[0].1 - 1e-3), "at {scale}: the panel moves down only: {seen:?}");
        let places = seen.iter().map(|p| (p.1 * scale * 8.0).round() as i32).collect::<std::collections::HashSet<_>>().len();
        assert!(places >= 5, "at {scale}: the panel glides through several places, not a jump ({places}): {seen:?}");
        // Motion off: at its resting place at once.
        app.set_folders_panel_open(false);
        flush();
        app.set_motion_ui(false);
        app.set_folders_panel_open(true);
        flush();
        frame(&app);
        assert!(near(place(&app), rest), "at {scale}: with motion off the panel stands at its resting place at once, exactly as before");
        app.set_folders_panel_open(false);
        flush();
    }
}

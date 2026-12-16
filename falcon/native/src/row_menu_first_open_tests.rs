//! THE FOLDER MENU'S FIRST OPENING (panel24, 1 December 2026; the owner: "the small lag seems to be related to loading
//! folder lists and thumbnails now it is observed in when opening the folder dropdown the first time too"). A child of
//! `row_menu_wiring_tests.rs` (its helpers).
//!
//! THE MEASUREMENT (`measure_the_folder_menus_first_and_second_opening`, run by name): the title bar's folder menu
//! opened by the real press on its chevron, on the tree of the owner's shape that `folders_panel`'s measurement made
//! (about 150 folders beside the open one). Every frame's interface work (the menu's tick, the window's `if`s and
//! `for`s made, the handlers run) timed from the press until nothing is owed, for the first opening and the second.

use super::*;
use crate::test_rig::frame;

fn one_frame(app: &ui::MainWindow, facts: &FolderFacts) -> f64 {
    let t = Instant::now();
    row_menu::tick(app, facts);
    frame(app);
    flush();
    t.elapsed().as_secs_f64() * 1e3
}

/// `FALCON_PANEL24_TREE`: the tree (made by `measure_a_fold_on_the_owners_shape`). Without it, it does nothing.
#[test]
#[ignore = "a measurement; run by name with FALCON_PANEL24_TREE"]
fn measure_the_folder_menus_first_and_second_opening() {
    let Some(root) = std::env::var_os("FALCON_PANEL24_TREE").map(PathBuf::from) else { return };
    let open = root.join("Photos").join("Year").join("Event 075");
    assert!(open.is_dir(), "the tree is made by the Folders panel's measurement first");
    let (app, facts) = (glass_app(1), service());
    in_folder(&app, &open);
    row_menu::tick(&app, &facts);
    for opening in ["first", "second"] {
        let t = Instant::now();
        open_menu(&app);
        let press = t.elapsed().as_secs_f64() * 1e3;
        let (mut times, mut named_at, mut named_frame) = (Vec::new(), None, 0.0);
        let limit = Instant::now() + Duration::from_secs(120);
        loop {
            let had = rows(&app).len();
            let ms = one_frame(&app, &facts);
            if named_at.is_none() && rows(&app).len() > had.max(1) || (named_at.is_none() && had > 1) {
                named_at = Some(t.elapsed().as_secs_f64() * 1e3);
                named_frame = ms;
            }
            times.push(ms);
            let r = rows(&app);
            if !r.is_empty() && r.iter().all(|l| l.counted) && !row_menu::pending() {
                break;
            }
            assert!(Instant::now() < limit, "the menu at rest: not within 120 s");
            std::thread::sleep(Duration::from_millis(1));
        }
        let mut sorted = times.clone();
        sorted.sort_by(|a, b| b.partial_cmp(a).unwrap());
        let worst: Vec<String> = sorted.iter().take(5).map(|t| format!("{t:.2}")).collect();
        let over = times.iter().filter(|t| **t > 4.0).count();
        println!(
            "PANEL24-MENU {opening} opening, {} rows: the press itself {press:.2} ms; the names shown after {:.0} ms (that frame {named_frame:.2} ms); at rest after {:.0} ms and {} frames; the five longest frames, ms: {}; frames over 4 ms: {over}; all frames together {:.0} ms",
            rows(&app).len(),
            named_at.unwrap_or(0.0),
            t.elapsed().as_secs_f64() * 1e3,
            times.len(),
            worst.join(" "),
            times.iter().sum::<f64>(),
        );
        // Closed (Escape's own way: the property), and a tick to drop the request.
        app.set_row_menu_open(false);
        one_frame(&app, &facts);
    }
}

/// THE MENU MAKES ONLY THE ROWS NEAR ITS VIEW. Beside 120 folders the window holds no more rows than a view as tall
/// as the window can show and four more each way, the open folder's row among them (the menu opens on it); the room
/// of the folders before and after them and the rows' own make the height of all 120, so the list scrolls as the
/// whole list. When the menu says it stands at the list's end, the last folder's row is one of them, written in
/// place (the same number of rows).
///
/// FALSIFIER (row_menu.rs, seen red): `near_view` returns every folder (`0..total`: the window holds 120 rows).
#[test]
fn the_menu_makes_only_the_rows_near_its_view() {
    let scratch = Scratch::new();
    for i in 0..120 {
        let dir = scratch.0.join(format!("day{i:03}"));
        std::fs::create_dir(&dir).unwrap();
        png(&dir.join("shot0.png"), [40, 90, 160]);
    }
    let (app, facts) = (glass_app(1), service());
    in_folder(&app, &scratch.0.join("day060"));
    row_menu::tick(&app, &facts);
    open_menu(&app);
    let shown = until(&app, &facts, "the names", |r| !r.is_empty());
    let bound = (900.0_f32 / 44.0).ceil() as usize + 8;
    assert_eq!(shown.len(), bound, "the rows a 900 px window can show, and four more each way");
    assert_eq!(app.get_row_menu_open_at(), 60, "the open folder's place in the whole list");
    assert!(shown.iter().any(|l| l.open && l.name == "day060"), "the open folder's row is one of them");
    let whole = app.get_row_menu_before() + shown.len() as f32 * 44.0 + app.get_row_menu_after();
    assert_eq!(whole, 120.0 * 44.0, "the list is as tall as all 120 folders");
    // The menu at the list's end.
    app.set_row_menu_scroll(120.0 * 44.0 - 600.0);
    let end = until(&app, &facts, "the end's rows", |r| r.iter().any(|l| l.name == "day119"));
    assert_eq!((end.len(), app.get_row_menu_after()), (bound, 0.0), "the same number of rows, none after them");
    app.set_row_menu_open(false);
    row_menu::tick(&app, &facts);
}

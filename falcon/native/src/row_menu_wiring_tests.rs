//! THE FOLDER MENU'S ROWS FROM THE FOLDER FACTS SERVICE (`row_menu.rs`; 29 November 2026), on temporary folders of
//! generated files and the real service, in the menu of the open folder's parent (the folders beside the open folder):
//! the names in the service's order with the open folder's row marked, then each folder's count, marks and first
//! picture; a closed menu's request cancelled; the rows kept while the menu's folder is the same, the mark moving with
//! the open folder. Each level's own list: `row_menu_levels_tests.rs`. Rig tests (no window), a child module of `title_bar_ways_tests.rs`, on its helpers and on
//! `title_row_menu_tests.rs`'s.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use slint::Model;

use super::title_row_menu_tests::open_menu;
use super::{flush, glass_app, row};
use crate::folder_facts::{FolderFacts, Mark};
use crate::row_menu::{self, nearest_first, same_folder, thin};
use crate::title_row;
use crate::ui;

/// A temporary folder of this test's own, removed when the test ends.
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!("falcon-rowmenu-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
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
fn png(path: &Path, rgb: [u8; 3]) {
    let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), 2, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header().unwrap().write_image_data(&rgb.repeat(2)).unwrap();
}

fn service() -> FolderFacts {
    FolderFacts::for_test()
}

/// Four folders beside each other: "Alpha" (two pictures; the first picked, the second rejected), "Beta" (three
/// pictures), "Gamma" (no photo) and Falcon's own "Picks".
fn four(root: &Path) {
    for (name, shots) in [("Alpha", 2), ("Beta", 3), ("Gamma", 0), ("Picks", 1)] {
        let dir = root.join(name);
        std::fs::create_dir(&dir).unwrap();
        for i in 0..shots {
            png(&dir.join(format!("shot{i}.png")), [40 * (i as u8 + 1), 90, 160]);
        }
    }
    std::fs::write(root.join("Alpha").join(crate::support::SELECTION_FILE), br#"{"photos":{"shot0":{"flag":true},"shot1":{"reject":true}}}"#).unwrap();
}

fn rows(app: &ui::MainWindow) -> Vec<ui::FolderLine> {
    app.get_row_menu_rows().iter().collect()
}

/// The tick's own step, until `done` (30 s at most: the service works on its own threads).
fn until(app: &ui::MainWindow, facts: &FolderFacts, what: &str, mut done: impl FnMut(&[ui::FolderLine]) -> bool) -> Vec<ui::FolderLine> {
    let limit = Instant::now() + Duration::from_secs(30);
    loop {
        row_menu::tick(app, facts);
        flush();
        let r = rows(app);
        if done(&r) {
            return r;
        }
        assert!(Instant::now() < limit, "{what}: not within 30 s ({:?})", r.iter().map(|l| (l.name.to_string(), l.counted, l.thumb_valid)).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The row's names for a photo of `dir`, as the photo view publishes them.
fn in_folder(app: &ui::MainWindow, dir: &Path) {
    row(app, &title_row::crumbs(dir, Some("shot0.png")), None);
}

/// THE MENU ASKS WHEN IT OPENS, AND ITS ROWS FILL IN AS THE FACTS ARRIVE: with a photo of "Beta" open and the menu
/// opened, the four folders beside it arrive in the service's order (the app's name order), Falcon's own folder
/// among them like any other, "Beta" marked as the open folder and `row-menu-open-at` its place; then each folder's
/// count, the marks of the one with a review file (a pick at the first photo, a reject at the second), and each
/// first photo's picture (none for the folder without a photo). While answers are owed the tick's list of live work
/// holds the menu's request, and no longer.
///
/// FALSIFIERS (row_menu.rs, each seen red): `let open = false;` in `State::names` (no row is the open folder's);
/// `Fact::Counts` applied without `l.counted = true;` (the rows never show their counts).
#[test]
fn the_menu_asks_when_it_opens_and_its_rows_fill_in() {
    let scratch = Scratch::new();
    four(&scratch.0);
    let (app, facts) = (glass_app(1), service());
    in_folder(&app, &scratch.0.join("Beta"));
    row_menu::tick(&app, &facts);
    assert!(!row_menu::asking() && rows(&app).is_empty(), "nothing is asked while the menu is closed");
    open_menu(&app);
    let named = until(&app, &facts, "the names", |r| !r.is_empty());
    assert_eq!(named.iter().map(|l| l.name.to_string()).collect::<Vec<_>>(), ["Alpha", "Beta", "Gamma", "Picks"], "the folders beside, in the service's order");
    assert_eq!(named.iter().map(|l| l.open).collect::<Vec<_>>(), [false, true, false, false], "the open folder's row");
    assert_eq!(app.get_row_menu_open_at(), 1, "its place, for the menu's opening position");
    assert_eq!(named.iter().map(|l| l.own).collect::<Vec<_>>(), [0, 0, 0, 1], "Falcon's own folder is listed like any other, and known");
    assert!(named.iter().all(|l| l.readable && Path::new(l.path.as_str()).parent() == Some(scratch.0.as_path())), "each row's path is its folder's");
    let full = until(&app, &facts, "the counts, the marks and the pictures", |r| {
        r.len() == 4 && r.iter().all(|l| l.counted) && r[0].marks.row_count() == 2 && r.iter().filter(|l| l.thumb_valid).count() == 3 && !row_menu::pending()
    });
    assert_eq!(full.iter().map(|l| l.photos).collect::<Vec<_>>(), [2, 3, 0, 1], "the photos of each");
    assert_eq!(full.iter().map(|l| l.kind).collect::<Vec<_>>(), [2, 2, 0, 2], "finished stills only; none in the folder without a photo");
    let marks: Vec<(f32, bool)> = full[0].marks.iter().map(|m| (m.at, m.reject)).collect();
    assert_eq!(marks, [(0.0, false), (0.5, true)], "a pick at the first photo, a reject at the second");
    assert_eq!((full[0].picks, full[0].rejects, full[1].marks.row_count()), (1, 1, 0), "the totals; no mark without a review file");
    assert_eq!(full.iter().map(|l| (l.thumb_valid, l.cloud)).collect::<Vec<_>>(), [(true, false), (true, false), (false, false), (true, false)], "a picture where there is a photo");
    assert!(full.iter().all(|l| l.open == (l.name == "Beta")), "the open folder's row stays marked");
    assert!(!row_menu::pending(), "nothing owed: the tick may rest");
}

/// A CLOSED MENU'S REQUEST IS CANCELLED, THE SAME FOLDER'S ROWS ARE KEPT, AND THE MARK FOLLOWS THE OPEN FOLDER.
/// Closing the menu drops its request in the next tick; opening it again for the same folder shows the rows it had at
/// once (before any answer) and asks again; when the open folder is another one beside it the menu closes
/// (`title_row::decide`), the parent's rows stay (they are inside the same folder) and the mark is on the other row in
/// the same tick, before the menu is opened again.
///
/// FALSIFIERS (row_menu.rs, each seen red): drop `s.ticket = None;` under `if !open` (a closed menu keeps its
/// request); drop `s.mark(app);` where the next folder changes (the folder that left keeps its row marked).
#[test]
fn a_closed_menus_request_is_cancelled_and_the_same_folders_rows_are_kept() {
    let scratch = Scratch::new();
    four(&scratch.0);
    let (app, facts) = (glass_app(1), service());
    in_folder(&app, &scratch.0.join("Beta"));
    open_menu(&app);
    assert!({ row_menu::tick(&app, &facts); row_menu::asking() }, "the open menu asks");
    until(&app, &facts, "every count", |r| r.len() == 4 && r.iter().all(|l| l.counted));
    app.set_row_menu_open(false);
    row_menu::tick(&app, &facts);
    assert!(!row_menu::asking() && !row_menu::pending(), "the closed menu's request is cancelled");
    assert_eq!(rows(&app).len(), 4, "its rows are kept while the open folder is the same");
    open_menu(&app);
    row_menu::tick(&app, &facts);
    let again = rows(&app);
    assert!(row_menu::asking() && again.len() == 4 && again.iter().all(|l| l.counted), "opened again: the rows it had, at once, and a fresh request");
    until(&app, &facts, "the fresh answers", |r| r.len() == 4 && !row_menu::pending());
    // Another open folder.
    in_folder(&app, &scratch.0.join("Alpha"));
    assert!(!app.get_row_menu_open(), "the menu closed with its folder");
    row_menu::tick(&app, &facts);
    assert!(!row_menu::asking(), "nothing is asked for the closed menu");
    assert_eq!(rows(&app).iter().map(|l| l.open).collect::<Vec<_>>(), [true, false, false, false], "the parent's rows are kept, the other folder's row the marked one");
    assert_eq!(app.get_row_menu_open_at(), 0);
    open_menu(&app);
    let named = until(&app, &facts, "the fresh names", |r| !r.is_empty() && !row_menu::pending());
    assert_eq!(named.iter().map(|l| l.open).collect::<Vec<_>>(), [true, false, false, false], "and stays so when the fresh answers arrive");
}

/// WHICH ROW IS THE OPEN FOLDER DOES NOT DEPEND ON LETTER CASE ON WINDOWS (the names on disk keep their spelling; the
/// path the person opened may differ in case), and does elsewhere; a different folder, a parent and a child are never
/// the same. THE ORDER THE SERVICE WORKS IN: the open folder's row, then its neighbours, the nearest first. THE MARKS
/// ARE THINNED TO THE BAR'S REAL PIXELS: at most one a pixel, in the bar's order, the later of two on one pixel kept.
///
/// FALSIFIERS (row_menu.rs, each seen red): `x == y` on every platform in `same_folder`; `order.sort_by_key(|&i| i)`
/// in `nearest_first`; `thin` returning every mark.
#[test]
fn the_open_folders_row_the_work_order_and_the_thinned_marks() {
    let (a, b) = (Path::new("D:\\Pictures\\Coast walk"), Path::new("d:\\pictures\\COAST WALK"));
    assert!(same_folder(a, a));
    assert_eq!(same_folder(a, b), cfg!(windows), "letter case counts only where the file system keeps it apart");
    assert!(!same_folder(a, Path::new("D:\\Pictures\\Coast")) && !same_folder(a, Path::new("D:\\Pictures")) && !same_folder(a, &a.join("x")));
    assert_eq!(nearest_first(6, 3), [3, 4, 2, 5, 1, 0]);
    assert_eq!(nearest_first(3, 0), [0, 1, 2]);
    assert!(nearest_first(0, 0).is_empty());
    let many: Vec<Mark> = (0..5000).map(|i| Mark { at: i as f32 / 5000.0, reject: false }).collect();
    assert_eq!(thin(&many, 135).len(), 135, "five thousand marks on a bar of 135 real pixels: one a pixel");
    // Two marks a pixel, a pick and then a reject.
    let pairs: Vec<Mark> = (0..270).map(|i| Mark { at: (i as f32 + 0.25) / 270.0, reject: i % 2 == 1 }).collect();
    let thinned = thin(&pairs, 135);
    assert_eq!(thinned.len(), 135);
    assert!(thinned.windows(2).all(|w| w[0].at < w[1].at), "in the bar's order");
    assert!(thinned.iter().all(|m| m.reject), "the later of the marks on one pixel is kept");
    let few = [Mark { at: 0.0, reject: false }, Mark { at: 0.5, reject: true }, Mark { at: 1.0, reject: false }];
    assert_eq!(thin(&few, 135).iter().map(|m| (m.at, m.reject)).collect::<Vec<_>>(), [(0.0, false), (0.5, true), (1.0, false)], "a few marks are kept as they are");
}

/// A generated picture `w` x `h` with a soft two-colour ramp and a few bands (so a small thumbnail reads as a photo).
fn picture(path: &Path, w: u32, h: u32, seed: u32) {
    let a = [(seed * 53 % 200 + 40) as f32, (seed * 97 % 180 + 50) as f32, (seed * 31 % 190 + 50) as f32];
    let b = [(seed * 17 % 120 + 20) as f32, (seed * 71 % 140 + 30) as f32, (seed * 43 % 160 + 60) as f32];
    let mut px = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let t = (x as f32 / w as f32 * 0.6 + y as f32 / h as f32 * 0.4 + (((x / 9 + y / 7 + seed) % 5) as f32) * 0.03).clamp(0.0, 1.0);
            let horizon = if y > h * (40 + seed % 30) / 100 { 0.72 } else { 1.0 };
            for c in 0..3 {
                px.push(((a[c] * (1.0 - t) + b[c] * t) * horizon).clamp(0.0, 255.0) as u8);
            }
        }
    }
    let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), w, h);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header().unwrap().write_image_data(&px).unwrap();
}

/// FOR THE OWNER'S SHEET, NOT A CHECK (`FALCON_ROWMENU_DUMP=<folder>`, run with `--ignored`): generated folders with
/// neutral names under `<folder>/gen` (a parent of 82 folders and a parent of 5; each folder's first photo a generated
/// picture, the rest empty files that only count; some with a review file), read by the REAL service through the REAL
/// wiring with the menu open on one of them, and the rows it made written out (`rows-long.txt`, `rows-short.txt`, each
/// row's picture `<set>-<place>.rgba`) for the picture lane (`platform-tests/stage_look_rowmenu.rs`), which draws them
/// in the real window. Without the variable it does nothing.
#[test]
#[ignore = "writes the sheet's rows; run by name with FALCON_ROWMENU_DUMP set"]
fn dump_the_rows_for_the_sheet() {
    let Some(out) = std::env::var_os("FALCON_ROWMENU_DUMP").map(PathBuf::from) else { return };
    let made = out.join("gen");
    let _ = std::fs::remove_dir_all(&made);
    let places = ["Harbour", "Old town", "Lakeside", "Market", "Hill walk", "Garden", "Coast road", "Station", "Riverside", "Night streets", "Workshop", "Forest"];
    let folder = |parent: &Path, name: &str, k: u32, shots: u32, marks: u32| {
        let dir = parent.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        if shots > 0 {
            picture(&dir.join("shot0000.png"), 240, 160, k + 3);
        }
        for i in 1..shots {
            std::fs::write(dir.join(format!("shot{i:04}.jpg")), []).unwrap();
        }
        if marks > 0 && shots > 1 {
            let mut body = String::from("{\"photos\":{");
            for m in 0..marks {
                let i = 1 + (m * 7919 + k * 31) % (shots - 1);
                let what = if (m + k).is_multiple_of(5) { "reject" } else { "flag" };
                body += &format!("{}\"shot{i:04}\":{{\"{what}\":true}}", if m == 0 { "" } else { "," });
            }
            body += "}}";
            std::fs::write(dir.join(crate::support::SELECTION_FILE), body).unwrap();
        }
    };
    let long = made.join("2026");
    let mut names = Vec::new();
    for k in 0..82u32 {
        let name = format!("2026-{:02}-{:02} {}", 1 + k * 12 / 82, 1 + (k * 5) % 27, places[(k as usize * 5) % places.len()]);
        folder(&long, &name, k, 24 + (k * 37) % 560, if k % 4 == 3 { 0 } else { 3 + (k * 13) % 40 });
        names.push(name);
    }
    let short = made.join("Pictures");
    for (k, (name, shots, marks)) in [("Canon", 286, 15), ("Coast walk", 174, 9), ("Nikon", 48, 0), ("Phone", 1203, 60), ("Video clips", 0, 0)].into_iter().enumerate() {
        folder(&short, name, 100 + k as u32, shots, marks);
    }
    let (app, facts) = (glass_app(1), service());
    for (set, open) in [("long", long.join(&names[44])), ("short", short.join("Coast walk"))] {
        app.set_row_menu_open(false);
        in_folder(&app, &open);
        row_menu::tick(&app, &facts);
        open_menu(&app);
        let rows = until(&app, &facts, "every fact", |r| !r.is_empty() && r.iter().all(|l| l.counted) && !row_menu::pending());
        let mut text = format!("{}\n", app.get_row_menu_open_at());
        for (i, l) in rows.iter().enumerate() {
            let marks: Vec<String> = l.marks.iter().map(|m| format!("{}:{}", m.at, u8::from(m.reject))).collect();
            let size = l.thumb.size();
            if l.thumb_valid {
                let px = l.thumb.to_rgba8().expect("the picture's pixels");
                std::fs::write(out.join(format!("{set}-{i}.rgba")), px.as_bytes()).unwrap();
            }
            text += &format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                l.name, u8::from(l.open), u8::from(l.readable), u8::from(l.counted), l.photos, l.folders, l.kind, l.own, l.picks, l.rejects,
                if l.thumb_valid { size.width } else { 0 }, if l.thumb_valid { size.height } else { 0 }, u8::from(l.cloud), marks.join(",")
            );
        }
        std::fs::write(out.join(format!("rows-{set}.txt")), text).unwrap();
        println!("ROWMENU-DUMP: {set}: {} rows, the open folder at {}", rows.len(), app.get_row_menu_open_at());
    }
}

// panel24 (1 December 2026): the menu's first opening, measured.
#[path = "row_menu_first_open_tests.rs"]
mod first_open;

// Each level's own list, the names on hover and the opening's time (1 December 2026): a child here for this file's rig.
#[path = "row_menu_levels_tests.rs"]
mod levels;

// lag12 (2 December 2026): what each opening of the menu writes, measured and guarded.
#[path = "row_menu_lag12_tests.rs"]
mod lag12;

// lag12 (2 December 2026): the menu kept made while it is closed.
#[path = "row_menu_kept_tests.rs"]
mod kept;

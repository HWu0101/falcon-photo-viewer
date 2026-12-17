//! THE FOLDERS PANEL IN THE WINDOW (`folders_panel.rs`, folders_panel.slint; stage 6, 29 November 2026): the panel's
//! tree on temporary folders of generated files and the real folder facts service (the top at rest, the rows' places,
//! a press on the reveal button, a click on a folder, hiding), its switch "By folder | Merged", and how it opens and
//! closes. Rig tests (no window, no GPU).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use std::cell::RefCell;
use std::rc::Rc;

use slint::Model;

use super::*;
use crate::test_rig::{all, boot_photo, click, click_button, find, flush, frame, hover, rect};
use i_slint_core::items::PointerEventButton;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// A temporary folder of this test's own, removed when the test ends.
pub(super) struct Scratch(pub(super) PathBuf);
impl Scratch {
    pub(super) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!("falcon-folderspanel-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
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

/// The board's example, generated: Harbour › EOS R5 II › 100CANON (two pictures) and 101CANON (three, and its Picks
/// with one); Harbour › iPhone (one); Lighthouse beside Harbour (one). Returns 101CANON, the open folder.
pub(super) fn harbour(root: &Path) -> PathBuf {
    let make = |dir: &Path, shots: usize| {
        std::fs::create_dir_all(dir).unwrap();
        for i in 0..shots {
            png(&dir.join(format!("shot{i}.png")), [40 * (i as u8 + 1), 90, 160]);
        }
    };
    let camera = root.join("Harbour").join("EOS R5 II");
    make(&camera.join("100CANON"), 2);
    make(&camera.join("101CANON"), 3);
    make(&camera.join("101CANON").join("Picks"), 1);
    make(&root.join("Harbour").join("iPhone"), 1);
    make(&root.join("Lighthouse"), 1);
    camera.join("101CANON")
}

/// The tree's rows near the view, top to bottom (the window's model holds them in slots, in no order, and slots that
/// draw nothing).
pub(super) fn lines(app: &ui::MainWindow) -> Vec<ui::TreeLine> {
    let mut rows: Vec<ui::TreeLine> = app.get_folders_panel_rows().iter().filter(|r| r.shape != Shape::Empty as i32).collect();
    rows.sort_by(|a, b| a.y.total_cmp(&b.y));
    rows
}

fn named<'a>(rows: &'a [ui::TreeLine], name: &str) -> &'a ui::TreeLine {
    rows.iter().find(|r| r.line.name == name && r.shape != Shape::Button as i32).unwrap_or_else(|| panic!("a row \"{name}\""))
}

fn button(rows: &[ui::TreeLine]) -> Option<&ui::TreeLine> {
    rows.iter().find(|r| r.shape == Shape::Button as i32)
}

/// The tick's own step with `open` the title bar's active folder, until `done` (30 s at most: the service works on its
/// own threads).
pub(super) fn until(app: &ui::MainWindow, facts: &FolderFacts, open: &Path, what: &str, mut done: impl FnMut(&[ui::TreeLine]) -> bool) -> Vec<ui::TreeLine> {
    let limit = Instant::now() + Duration::from_secs(30);
    loop {
        tick(app, facts, Some(open));
        frame(app);
        flush();
        let rows = lines(app);
        if done(&rows) {
            return rows;
        }
        assert!(
            Instant::now() < limit,
            "{what}: not within 30 s ({:?})",
            rows.iter().map(|r| (r.line.name.to_string(), r.shape, r.y)).collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A window of the photo view with the Folders panel shown (no motion: it stands at its place at once).
fn shown() -> ui::MainWindow {
    let app = boot_photo(1600.0, 1000.0);
    app.set_motion_ui(false);
    app.set_folders_panel_open(true);
    flush();
    app
}

/// A row's middle in the window: the panel at x 3, 3 px under the title bar; the tree's block 68 px into it, and the
/// tree 48 px into the block, under the search field (8 + 32 + 8).
fn at(app: &ui::MainWindow, r: &ui::TreeLine, x: f32) -> (f32, f32) {
    let top = app.get_content_top() + 3.0 + 68.0 + 48.0 + app.get_folders_panel_scroll();
    (3.0 + x, top + r.y + r.h / 2.0)
}

/// THE TREE AT REST, AS DRAWN: the panel opens with the open folder's GRANDPARENT as its top line (the owner's "1a"),
/// the folders on the way down with their chevrons, the folders beside the open folder with thumbnails (the open
/// folder's own too, with its highlight), Falcon's own folder under it with its icon, and the reveal button under the
/// open folder's level, at the board's numbers (section C3: chevrons at x 20, 38, 56; the open row's highlight from
/// x 50, 430 wide, 1 px into its 54 px row; its thumbnail at 76 and its name at 136; the button from x 58).
///
/// FALSIFIER (folders_panel.rs, seen red): `top_for` returns the open folder's parent (the top is "EOS R5 II").
#[test]
fn the_tree_at_rest_has_the_grandparent_on_top_and_the_boards_places() {
    let scratch = Scratch::new();
    let open = harbour(&scratch.0);
    let (app, facts) = (shown(), FolderFacts::for_test());
    let rows = until(&app, &facts, &open, "the tree at rest", |r| {
        button(r).is_some() && r.iter().any(|l| l.line.name == "Picks" && l.line.counted) && r.iter().any(|l| l.line.open && l.line.counted)
    });
    assert_eq!(feeding().as_deref(), Some(open.as_path()), "the feeder is open on the open folder");
    let names: Vec<String> = rows.iter().filter(|r| r.shape != Shape::Button as i32).map(|r| r.line.name.to_string()).collect();
    assert_eq!(names, ["Harbour", "EOS R5 II", "100CANON", "101CANON", "Picks"], "the top line is the grandparent");
    let (top, camera, other, here, picks) =
        (named(&rows, "Harbour"), named(&rows, "EOS R5 II"), named(&rows, "100CANON"), named(&rows, "101CANON"), named(&rows, "Picks"));
    assert!(near(top.chevron_x, 20.0) && near(camera.chevron_x, 38.0) && near(here.chevron_x, 56.0), "the chevrons by level");
    assert!(near(other.chevron_x, -1.0), "no chevron on a folder beside without folders");
    assert_eq!((top.shape, camera.shape), (Shape::Name as i32, Shape::Name as i32), "the way down: names only");
    assert_eq!((other.shape, here.shape), (Shape::Photos as i32, Shape::Photos as i32), "beside the open folder: thumbnails");
    assert!(near(top.y, 5.0) && near(camera.y, 37.0) && near(other.y, 69.0) && near(here.y, 123.0), "the pitches 32, 32, 54");
    assert!(near(here.h, 54.0) && near(here.wash_x, 50.0) && near(here.thumb_x, 76.0) && near(here.name_x, 136.0), "the open row");
    assert!(here.line.open && here.count == "3", "the open folder's count");
    assert_eq!(picks.shape, Shape::Own as i32, "Falcon's own folder");
    assert!(near(picks.thumb_x, 76.0) && near(picks.name_x, 96.0) && picks.count == "1", "its icon at 76, its name at 96, its count ({}, {}, {:?})", picks.thumb_x, picks.name_x, picks.count);
    let b = button(&rows).unwrap();
    assert!(near(b.name_x, 58.0) && b.words == "Show folders next to EOS R5 II", "the button under the open folder's level");
    // Drawn: the open folder's highlight in the window.
    let lit = find(&app, "FolderTreeRow::highlight");
    assert_eq!(lit.len(), 1, "one highlight, the open folder's");
    let h = rect(&lit[0]);
    assert!(near(h.0, 53.0) && near(h.2, 430.0) && near(h.3, 52.0), "the highlight from x 50 of the panel, 430 x 52 ({h:?})");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// A PRESS ON THE BUTTON reveals one more level: Harbour's other folder (iPhone) comes beside the camera's, and the
/// button moves to Harbour's level and names it.
///
/// FALSIFIER (folders_panel.rs, seen red): `panel.feeder.reveal_next();` dropped from `wire`'s handler.
#[test]
fn a_press_on_the_button_reveals_the_next_level() {
    let scratch = Scratch::new();
    let open = harbour(&scratch.0);
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    let rows = until(&app, &facts, &open, "the button", |r| button(r).is_some());
    let b = button(&rows).unwrap().clone();
    let (x, y) = at(&app, &b, b.name_x + 40.0);
    click(&app, x, y);
    let rows = until(&app, &facts, &open, "the next level", |r| {
        r.iter().any(|l| l.line.name == "iPhone") && button(r).is_some_and(|b| b.words == "Show folders next to Harbour")
    });
    assert!(near(button(&rows).unwrap().name_x, 40.0), "the button at Harbour's level");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

#[cfg(windows)]
#[test]
fn cloud_folder_click_opens_the_tree_row_without_an_arrow_or_count() {
    check_cloud_tree_click(true);
}

#[cfg(windows)]
#[test]
fn disabled_cloud_folder_click_leaves_the_tree_alone() {
    crate::folder_opening::OPEN_PLATFORM.set(falcon_decode::dir_class::Platform::OtherUnix);
    check_cloud_tree_click(false);
}

#[cfg(windows)]
fn check_cloud_tree_click(opens: bool) {
    use windows::{core::HSTRING, Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_OFFLINE}};
    let scratch = Scratch::new();
    let open = harbour(&scratch.0);
    let cloud = open.parent().unwrap().join("remote");
    std::fs::create_dir(&cloud).unwrap();
    // A recall bit on a generated directory, without a provider.
    unsafe { SetFileAttributesW(&HSTRING::from(cloud.as_os_str()), FILE_ATTRIBUTE_OFFLINE) }.unwrap();
    let (app, facts) = (shown(), FolderFacts::for_test());
    let log = Rc::new(RefCell::new(Vec::new()));
    app.on_title_crumb({
        let log = log.clone();
        move |k, p| log.borrow_mut().push((k, PathBuf::from(p.as_str())))
    });
    let rows = until(&app, &facts, &open, "cloud sibling", |r| r.iter().any(|l| l.line.name == "remote"));
    let other = named(&rows, "remote");
    assert!(!other.line.readable && !other.line.counted && other.count.is_empty());
    assert!(other.chevron_x < 0.0 && other.shape == Shape::Name as i32);
    let (x, y) = at(&app, other, other.name_x + 10.0);
    click(&app, x, y);
    assert_eq!(*log.borrow(), if opens { vec![(0, cloud)] } else { vec![] });
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// A CLICK ON A FOLDER'S ROW OPENS THAT FOLDER (the title bar's own way, `title-crumb` 0) AND THE PANEL STAYS; a click
/// on the open folder's own row opens nothing; a right click copies the folder's path (`title-crumb` 1).
///
/// FALSIFIER (folders_panel.slint, seen red): `root.open(root.row.line.path);` → `root.copy(root.row.line.path);` in the
/// row's `clicked`.
#[test]
fn a_click_opens_a_folder_and_the_panel_stays() {
    let scratch = Scratch::new();
    let open = harbour(&scratch.0);
    let (app, facts) = (shown(), FolderFacts::for_test());
    let log = Rc::new(RefCell::new(Vec::<(i32, String)>::new()));
    app.on_title_crumb({
        let log = log.clone();
        move |k, p| log.borrow_mut().push((k, p.to_string()))
    });
    let rows = until(&app, &facts, &open, "the rows", |r| r.iter().any(|l| l.line.name == "100CANON"));
    let other = named(&rows, "100CANON").clone();
    let (x, y) = at(&app, &other, other.name_x + 10.0);
    click(&app, x, y);
    assert_eq!(*log.borrow(), vec![(0, other.line.path.to_string())], "the click opens that folder");
    assert!(app.get_folders_panel_open(), "the panel stays");
    log.borrow_mut().clear();
    let here = named(&rows, "101CANON").clone();
    let (x, y) = at(&app, &here, here.name_x + 10.0);
    click(&app, x, y);
    assert!(log.borrow().is_empty(), "the open folder's own row opens nothing");
    click_button(&app, x, y, PointerEventButton::Right);
    assert_eq!(*log.borrow(), vec![(1, here.line.path.to_string())], "a right click copies its path");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// THE SWITCH "By folder | Merged" is the photo counter's order choice in a second place (the owner's "3a"): in one
/// ordinary folder it is dimmed and a press picks nothing; in a list opened from the Library a press on a side picks
/// that order through the counter menu's own pick (`pick-library-order`: 1 folder by folder, 2 merged; its saving is
/// `counter_order_tests`'), and its lit side is the order in use.
///
/// FALSIFIER (main_window.slint, seen red): `order-live: true;` at the panel's mount (the dimmed switch picks).
#[test]
fn the_switch_is_dimmed_in_one_folder_and_picks_the_order_in_a_list() {
    let app = shown();
    let picks = Rc::new(RefCell::new(Vec::<i32>::new()));
    app.on_pick_library_order({
        let picks = picks.clone();
        move |p| picks.borrow_mut().push(p)
    });
    frame(&app);
    let s = all(&app, "FolderTimelineSwitch");
    assert_eq!(s.len(), 1, "the panel's switch");
    let s = s[0];
    assert_eq!(app.get_order_in_use(), 0, "one ordinary folder");
    click(&app, s.0 + s.2 * 0.25, s.1 + s.3 / 2.0);
    assert!(picks.borrow().is_empty(), "dimmed: a press picks nothing");
    // A list opened from the Library, merged.
    app.set_library_view(false);
    app.set_library_list(true);
    app.set_list_counter(ui::LibraryCounter { order: 2, text: "1/40".into(), widest_a: "00/40".into(), widest_b: "88/40".into() });
    flush();
    assert_eq!(app.get_order_in_use(), 2, "a merged list");
    hover(&app, 10.0, 600.0);
    click(&app, s.0 + s.2 * 0.25, s.1 + s.3 / 2.0);
    assert_eq!(*picks.borrow(), vec![1], "a press on \"By folder\" picks folder by folder");
}

/// Falsifier: bypass the pack in either side of the Folders switch.
#[test]
fn chinese_folders_switch_uses_both_translated_labels() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = shown();
    slint::select_bundled_translation("zh-CN").unwrap();
    frame(&app);
    for (id, expected) in [("FolderTimelineSwitch::folder-word", "按文件夹"), ("FolderTimelineSwitch::timeline-word", "合并显示")] {
        let text = E::find_by_element_id(&app, id).next().unwrap().accessible_label().unwrap();
        assert_eq!(text.as_str(), expected);
    }
    slint::select_bundled_translation("en").unwrap();
}

/// HOW THE PANEL OPENS AND CLOSES, AND HIDING DROPS THE FEEDER: it closes with its × and with Escape (which is spent on
/// it); it is one of the top-left panels (Settings opens in its place and closes it, and it closes the Review panel);
/// once hidden the next tick drops the feeder (its requests retired) and the window holds no row.
///
/// FALSIFIERS (each seen red): `a.set_folders_panel_open(false);` dropped from `escape_popups_then_ask` (main.rs);
/// `if slot.take().is_some()` → `if slot.as_ref().is_some()` in `tick` (folders_panel.rs: the feeder outlives the panel).
#[test]
fn the_panel_closes_and_hiding_drops_the_feeder() {
    let scratch = Scratch::new();
    let open = harbour(&scratch.0);
    let (app, facts) = (shown(), FolderFacts::for_test());
    until(&app, &facts, &open, "the rows", |r| !r.is_empty());
    assert!(feeding().is_some());
    // The ×: at the title line's right end (x 466 and y 35 of the panel).
    click(&app, 3.0 + 466.0, app.get_content_top() + 3.0 + 35.0);
    assert!(!app.get_folders_panel_open(), "the × closes it");
    tick(&app, &facts, Some(&open));
    assert!(feeding().is_none() && lines(&app).is_empty() && !pending(), "hiding drops the feeder and its rows");
    // Escape.
    app.set_folders_panel_open(true);
    flush();
    tick(&app, &facts, Some(&open));
    assert!(feeding().is_some(), "a new feeder when it shows again");
    assert!(crate::escape_popups_then_ask(&app) && !app.get_folders_panel_open(), "Escape closes it and is spent");
    tick(&app, &facts, Some(&open));
    assert!(feeding().is_none());
    // One top-left panel at a time.
    app.set_sel_open(true);
    flush();
    app.set_folders_panel_open(true);
    flush();
    assert!(!app.get_sel_open(), "the Folders panel closes the Review panel");
    app.set_settings_open(true);
    flush();
    assert!(!app.get_folders_panel_open(), "Settings closes the Folders panel");
    app.set_settings_open(false);
    tick(&app, &facts, Some(&open));
}

/// FOR THE OWNER'S SHEET, NOT A CHECK (`FALCON_PANEL_DUMP=<folder>` and `FALCON_PANEL_PHOTOS=<the approved test photos>`,
/// run with `--ignored`): the board's tree generated under `<folder>/gen` (2026 › 2026-10-24 Harbour › EOS R5 II ›
/// 100CANON and 101CANON with its Picks, and Archive, a folder of folders; Harbour › iPhone; two more shoots beside
/// Harbour), each folder's first photo
/// one of the test set's real photos linked in under a generated name and the rest empty files that only count, marks
/// in the review files; read by the REAL folder facts service through the REAL panel, and the rows it made written out
/// at rest, with the open folder folded by its chevron, after one press on the reveal button and after two
/// (`rows-<set>.txt`, ending with the fold, the folders icon and the pinned columns, and each thumbnail
/// `<set>-<row>.rgba`) for the picture lane (`platform-tests/stage_look_folders.rs`). Set `tail`: the tree after the two presses
/// with two folders pinned in the dump's own pins file (one of them a folder of the tree), and the pinned list the
/// panel then shows under the tree (`find-tail.txt`, the search dump's columns, for `stage_look_goto.rs`). No file name of the test set is
/// printed or written. Without the variables it does nothing.
#[test]
#[ignore = "writes the sheet's rows; run by name with FALCON_PANEL_DUMP set"]
fn dump_the_panel_for_the_sheet() {
    let (Some(out), Some(photos)) = (std::env::var_os("FALCON_PANEL_DUMP").map(PathBuf::from), std::env::var_os("FALCON_PANEL_PHOTOS").map(PathBuf::from)) else { return };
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
    assert!(real.len() >= 8, "the test set's photos");
    let made = out.join("gen");
    let _ = std::fs::remove_dir_all(&made);
    let next = std::cell::Cell::new(0usize);
    // One real photo first (the folder's thumbnail), then `more` empty stills; `marks` of them marked (every fifth a
    // reject).
    let fill = |dir: &Path, more: usize, marks: usize| {
        std::fs::create_dir_all(dir).unwrap();
        let k = next.get();
        next.set(k + 1);
        let to = dir.join("a0000.jpg");
        if std::fs::hard_link(&real[(k * 7 + 3) % real.len()], &to).is_err() {
            std::fs::copy(&real[(k * 7 + 3) % real.len()], &to).unwrap();
        }
        for i in 0..more {
            std::fs::write(dir.join(format!("m{i:04}.jpg")), []).unwrap();
        }
        if marks > 0 {
            let mut body = String::from("{\"photos\":{");
            for m in 0..marks {
                let i = (m * 7919 + 13) % more;
                let what = if m % 5 == 2 { "reject" } else { "flag" };
                body += &format!("{}\"m{i:04}\":{{\"{what}\":true}}", if m == 0 { "" } else { "," });
            }
            body += "}}";
            std::fs::write(dir.join(crate::support::SELECTION_FILE), body).unwrap();
        }
    };
    let year = made.join("2026");
    let shoot = year.join("2026-10-24 Harbour");
    let camera = shoot.join("EOS R5 II");
    fill(&camera.join("100CANON"), 47, 6);
    fill(&camera.join("101CANON"), 285, 15);
    fill(&camera.join("101CANON").join("Picks"), 11, 0);
    fill(&shoot.join("iPhone"), 63, 4);
    fill(&year.join("2026-10-18 Lighthouse"), 120, 0);
    fill(&year.join("2026-11-02 Market"), 75, 0);
    // A folder of folders beside the open one (no photos of its own): its well shows the folders icon (fix21).
    fill(&camera.join("Archive").join("Day 1"), 30, 0);
    fill(&camera.join("Archive").join("Day 2"), 18, 0);
    let open = camera.join("101CANON");

    let app = boot_photo(2560.0, 1440.0);
    app.set_motion_ui(false);
    app.set_folders_panel_open(true);
    flush();
    wire(&app);
    let facts = FolderFacts::for_test();
    let settled = |r: &[ui::TreeLine]| button(r).is_some() && r.iter().any(|l| l.line.open && l.line.counted && l.line.thumb_valid) && !pending();
    let dump = |set: &str, rows: &[ui::TreeLine]| {
        let mut text = format!("H\t{}\n", app.get_folders_panel_content_h());
        for (i, t) in rows.iter().enumerate() {
            let l = &t.line;
            let marks: Vec<String> = l.marks.iter().map(|m| format!("{}:{}", m.at, u8::from(m.reject))).collect();
            let (w, h) = match l.thumb.to_rgba8() {
                Some(px) if l.thumb_valid => {
                    std::fs::write(out.join(format!("{set}-{i}.rgba")), px.as_bytes()).unwrap();
                    (px.width(), px.height())
                }
                _ => (0, 0),
            };
            text += &format!(
                "R\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{w}\t{h}\t{}\t{}\t{}\t{}\n",
                t.shape, t.y, t.h, t.chevron_x, t.thumb_x, t.name_x, t.wash_x, t.count, u8::from(t.marks_known), t.words,
                l.name, u8::from(l.open), u8::from(l.readable), u8::from(l.counted), l.photos, l.folders, l.kind, l.own, l.picks,
                l.rejects, marks.join(","), u8::from(l.cloud), u8::from(l.thumb_valid), u8::from(t.folded),
                u8::from(l.only_folders), u8::from(t.pinned), u8::from(t.arrow_pointed),
            );
        }
        std::fs::write(out.join(format!("rows-{set}.txt")), text).unwrap();
        println!("PANEL-DUMP: {set}: {} rows", rows.len());
    };
    let rows = until(&app, &facts, &open, "at rest", |r| settled(r) && r.iter().any(|l| l.line.name == "Archive" && l.line.counted));
    dump("rest", &rows);
    // The open folder folded by its chevron (fix21), then unfolded again for the presses below.
    app.invoke_folders_panel_fold(open.display().to_string().into());
    let rows = until(&app, &facts, &open, "folded", |r| !r.iter().any(|l| l.line.name == "Picks") && settled(r));
    dump("folded", &rows);
    app.invoke_folders_panel_fold(open.display().to_string().into());
    until(&app, &facts, &open, "unfolded", |r| r.iter().any(|l| l.line.name == "Picks") && settled(r));
    app.invoke_folders_panel_reveal();
    let rows = until(&app, &facts, &open, "one press", |r| r.iter().any(|l| l.line.name == "iPhone" && l.line.counted) && settled(r));
    dump("one", &rows);
    app.invoke_folders_panel_reveal();
    let rows = until(&app, &facts, &open, "two presses", |r| r.iter().any(|l| l.line.name == "2026-11-02 Market" && l.line.counted) && settled(r));
    dump("two", &rows);
    // The pinned list under the tree (set `tail`, the last one: the pins stay with the panel): two pinned folders,
    // the tree's rows after the two presses again (a pinned folder's button shows) and the list's lines.
    {
        let store = crate::pinned_folders::Store::for_file(out.join("panel-pins.json"));
        let _ = std::fs::remove_file(out.join("panel-pins.json"));
        for pin in [camera.join("100CANON"), year.join("2026-11-02 Market")] {
            store.pin(pin).recv_timeout(Duration::from_secs(3)).unwrap();
        }
        let mut pins = crate::pinned_folders::screen::State::new(Some(store));
        let end = Instant::now() + Duration::from_secs(40);
        let found = loop {
            // The pinned folders' own tick first, as the app's frame runs it (it takes the store's answer).
            pins.tick(&app, &facts, false, Some(&open));
            frame_tick(&app, &facts, Some(&open), Some(&pins), false);
            frame(&app);
            flush();
            let found: Vec<ui::FindLine> = app.get_folders_find_rows().iter().collect();
            let (listed, pictured) = (found.iter().filter(|f| f.shape == 0).count(), found.iter().filter(|f| f.shape == 0 && f.line.thumb_valid && !f.count.is_empty()).count());
            let in_tree = lines(&app).iter().any(|l| l.pinned);
            // The list and the tree's pin, then the list's pictures and counts (20 s at most for those).
            if !pending() && listed == 2 && in_tree && (pictured == 2 || Instant::now() + Duration::from_secs(20) > end) {
                break found;
            }
            assert!(Instant::now() < end, "the pinned list under the tree: {listed} listed, {pictured} pictured, in the tree {in_tree}, pending {}, view {}", pending(), app.get_folders_find_view());
            std::thread::sleep(Duration::from_millis(2));
        };
        dump("tail", &lines(&app));
        let mut text = format!("S\t{}\t{}\t{}\t\n", app.get_folders_find_view(), app.get_folders_find_content_h(), app.get_folders_find_lit());
        for (i, f) in found.iter().enumerate() {
            let l = &f.line;
            let marks: Vec<String> = l.marks.iter().map(|m| format!("{}:{}", m.at, u8::from(m.reject))).collect();
            let (w, h) = match l.thumb.to_rgba8() {
                Some(px) if l.thumb_valid => {
                    std::fs::write(out.join(format!("find-tail-{i}.rgba")), px.as_bytes()).unwrap();
                    (px.width(), px.height())
                }
                _ => (0, 0),
            };
            // The parent path as if the folders stood under D:\Photos.
            let parent = if f.shape == 0 {
                Path::new(l.path.as_str()).parent().map(|p| p.display().to_string().replace(&made.display().to_string(), "D:\\Photos")).unwrap_or_default()
            } else {
                String::new()
            };
            text += &format!(
                "F\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{parent}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{w}\t{h}\t{}\t{}\n",
                f.shape, f.index, f.y, f.h, f.before, f.hit, f.after, f.count, u8::from(f.away), u8::from(f.bar), f.words,
                l.name, u8::from(l.open), u8::from(l.readable), l.own, l.picks, l.rejects, marks.join(","), u8::from(l.cloud),
                u8::from(l.thumb_valid), u8::from(l.only_folders), u8::from(f.pinned),
            );
        }
        std::fs::write(out.join("find-tail.txt"), text).unwrap();
        println!("PANEL-DUMP: tail: {} lines of the pinned list", found.len());
    }
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// A FOLDER OPENED FROM OUTSIDE THE TREE while the panel shows (its own "Open folder…", a drop) gets the
/// owner's top, two folders above it ("1a"), the same tree as when the panel opens on it; the feeder follows it.
///
/// FALSIFIER (folders_panel.rs, seen red): `!p.holds(open)` → `false` in `tick` (the old tree's `set_open`: the new
/// folder's parent is the top, "Shoot").
#[test]
fn a_folder_opened_from_outside_the_tree_gets_two_folders_above_it() {
    let scratch = Scratch::new();
    let open = harbour(&scratch.0);
    let far = scratch.0.join("Other").join("Shoot").join("Day");
    std::fs::create_dir_all(&far).unwrap();
    png(&far.join("shot0.png"), [10, 20, 30]);
    let (app, facts) = (shown(), FolderFacts::for_test());
    until(&app, &facts, &open, "the tree at rest", |r| button(r).is_some());
    let rows = until(&app, &facts, &far, "the far folder's tree", |r| r.iter().any(|l| l.line.open && l.line.name == "Day"));
    let names: Vec<String> = rows.iter().filter(|r| r.shape != Shape::Button as i32).map(|r| r.line.name.to_string()).collect();
    assert_eq!(names.first().map(String::as_str), Some("Other"), "two folders above the open one: {names:?}");
    assert_eq!(feeding().as_deref(), Some(far.as_path()), "the feeder is open on the far folder");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&far));
}

/// OPENING A FOLDER OF THE TREE BRINGS ITS ROW INTO VIEW: the person scrolled the tree to its end, so the row of the
/// folder beside the open one lies above the view; a click on it (its open, here through the tick) brings it back into
/// view.
///
/// FALSIFIER (folders_panel.rs, seen red): `panel.aiming = true;` dropped after `set_open` in `tick` (the scroll stays).
#[test]
fn opening_a_folder_of_the_tree_brings_its_row_into_view() {
    let scratch = Scratch::new();
    let open = harbour(&scratch.0);
    let app = boot_photo(1600.0, 300.0);
    app.set_motion_ui(false);
    app.set_folders_panel_open(true);
    flush();
    let facts = FolderFacts::for_test();
    let rows = until(&app, &facts, &open, "the tree at rest", |r| button(r).is_some() && r.iter().any(|l| l.line.open && l.line.counted) && !pending());
    let view_h = app.get_folders_panel_view_h();
    let end = app.get_folders_panel_content_h() - view_h;
    let other = named(&rows, "100CANON").clone();
    assert!(view_h > 0.0 && other.y < end, "100CANON lies above the view at the tree's end (view {view_h}, end {end})");
    app.set_folders_panel_scroll(-end);
    until(&app, &facts, &open, "scrolled", |_| true);
    let target = PathBuf::from(other.line.path.as_str());
    let rows = until(&app, &facts, &target, "100CANON opened", |r| r.iter().any(|l| l.line.open && l.line.name == "100CANON"));
    let (scroll, row) = (-app.get_folders_panel_scroll(), named(&rows, "100CANON"));
    assert!(row.y >= scroll - 0.5 && row.y + row.h <= scroll + view_h + 0.5, "in view: the row {}..{}, the view {scroll}..{}", row.y, row.y + row.h, scroll + view_h);
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&target));
}

/// Generated folder names exercise the panel's Rust interface without opening a native window.
#[test]
fn folder_search_edits_keep_visible_rows_until_the_new_list_can_be_chosen() {
    let scratch = Scratch::new();
    let pin = scratch.0.join("pin");
    let first = pin.join("match1");
    let second = pin.join("match2");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    let store = crate::pinned_folders::Store::for_file(scratch.0.join("pins.json"));
    store.pin(pin.clone()).recv_timeout(Duration::from_secs(3)).unwrap();
    let pins = crate::pinned_folders::screen::State::new(Some(store));
    let (app, facts) = (shown(), FolderFacts::for_test());
    let settle = || {
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            frame_tick(&app, &facts, None, Some(&pins), false);
            if !pending() { break; }
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let paths = || search::rows(0..3).into_iter().map(|row| row.folder.path).collect::<Vec<_>>();
    search::activate();
    settle();
    assert_eq!(paths(), std::slice::from_ref(&pin));
    search::edit("m".into());
    assert_eq!(paths(), [pin]);
    assert!(search::choose(None).is_none());
    settle();
    assert_eq!(paths(), [first.clone(), second.clone()]);
    search::step(1);
    search::edit("ma".into());
    search::edit("mat".into());
    assert_eq!(paths(), [first.clone(), second.clone()]);
    assert_eq!(search::status().unwrap().highlighted, Some(1));
    assert_eq!(search::rows(0..1)[0].emphasis, Some(0..1));
    assert!(search::choose(None).is_none());
    settle();
    assert_eq!(search::status().unwrap().highlighted, Some(0));
    assert_eq!(search::rows(0..1)[0].emphasis, Some(0..3));

    search::edit(second.display().to_string());
    assert_eq!(paths(), [first.clone(), second.clone()]);
    assert!(search::choose(None).is_none());
    settle();
    assert_eq!(paths(), std::slice::from_ref(&second));
    search::edit("match1".into());
    assert_eq!(paths(), [second]);
    assert!(search::choose(None).is_none());
    settle();
    assert_eq!(search::choose(None), Some(first));
}

#[test]
fn folder_search_waiting_for_the_wider_reach_keeps_matches_and_highlight() {
    use crate::folder_search::{Search, View};
    let scratch = Scratch::new();
    let reach = scratch.0.join("original");
    let open = reach.join("open");
    let selected = reach.join("match3");
    for path in [&open, &selected, &reach.join("match2"), &scratch.0.join("match1")] {
        std::fs::create_dir_all(path).unwrap();
    }
    let facts = FolderFacts::for_test();
    let mut search = Search::default();
    search.edit("match".into());
    let settle = |search: &mut Search, reach: &Path| {
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            search.tick(&facts, Some(&open), Some(reach), None);
            if !search.pending() { break; }
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    settle(&mut search, &reach);
    assert_eq!(search.total(), 2);
    search.step(1);
    // The Mac feeder supplies no reach between the reveal press and its volume-boundary reply.
    search.tick(&facts, Some(&open), None, None);
    assert_eq!(search.view(), View::Results { still_looking: true });
    // Let outstanding matcher work settle while the feeder still has no answer.
    let until = Instant::now() + Duration::from_millis(180);
    while Instant::now() < until {
        search.tick(&facts, Some(&open), None, None);
        assert_eq!(search.total(), 2);
        assert_eq!(search.highlighted(), Some(1));
        std::thread::sleep(Duration::from_millis(2));
    }
    settle(&mut search, &scratch.0);
    assert_eq!(search.total(), 3);
    assert_eq!(search.choose(None), Some(selected));
    search.tick(&facts, None, None, None);
    assert_eq!(search.view(), View::Pinned);
}

#[test]
fn folder_search_callbacks_return_safely_while_panel_state_is_in_use() {
    let app = shown();
    search::activate();
    search::edit("original".into());
    PANEL.with_borrow_mut(|_| {
        search::activate();
        search::rest();
        search::edit("replacement".into());
        search::step(1);
        assert!(search::choose(None).is_none());
        search::cancel();
        search::reveal(&app);
        assert!(search::status().is_none());
        assert!(search::rows(0..1).is_empty());
    });
    let status = search::status().unwrap();
    assert!(status.active);
    assert_eq!(status.text, "original");
}

#[test]
fn folder_search_reaches_one_level_further_with_each_real_reveal() {
    let scratch = Scratch::new();
    let open = scratch.0.join("one/two/three/four/five");
    std::fs::create_dir_all(&open).unwrap();
    let facts = FolderFacts::for_test();
    let mut feeder = Feeder::open(&facts, top_for(&open), open.clone());
    for levels in [2, 3, 4] {
        if levels > 2 { assert!(feeder.reveal_next()); }
        assert_eq!(feeder.reach(), open.ancestors().nth(levels).unwrap());
    }
}

#[test]
fn folder_search_start_screen_pins_at_rest_then_their_descendants_and_away_pin() {
    use crate::folder_search::View;
    let scratch = Scratch::new();
    let pin = scratch.0.join("pin");
    let away = scratch.0.join("away");
    let inside = pin.join("nested/needle");
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir(scratch.0.join("needle outside")).unwrap();
    let app = shown();
    let facts = FolderFacts::for_test();
    let store = crate::pinned_folders::Store::for_file(scratch.0.join("pins.json"));
    store.pin(away.clone()).recv_timeout(Duration::from_secs(3)).unwrap();
    store.pin(pin.clone()).recv_timeout(Duration::from_secs(3)).unwrap();
    let mut pins = crate::pinned_folders::screen::State::new(Some(store));
    let frame_panel = |pins: &mut crate::pinned_folders::screen::State| {
        pins.tick(&app, &facts, true, None);
        frame_tick(&app, &facts, None, Some(pins), false);
    };
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        frame_panel(&mut pins);
        if search::status().is_some_and(|s| s.total == 2) { break; }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(search::status().unwrap().view, View::Pinned);
    assert!(feeding().is_none());
    let at_rest = search::rows(0..2);
    assert_eq!(at_rest.iter().map(|r| &r.folder.path).collect::<Vec<_>>(), pins.paths().iter().collect::<Vec<_>>());
    PANEL.with_borrow(|p| assert!(!p.as_ref().unwrap().search.walk_started_for_test()));
    search::activate();
    search::edit("needle".into());
    loop {
        frame_panel(&mut pins);
        if !pending() { break; }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
    let hits = search::rows(0..5);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].folder.path, inside);
    assert_eq!(hits[0].emphasis, Some(0..6));
    search::edit("away".into());
    loop {
        frame_panel(&mut pins);
        if !pending() { break; }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(search::rows(0..1)[0].not_connected);
    assert!(search::choose(None).is_none());

    // A whole path takes its own probe even when the file is outside every pin.
    let outside = scratch.0.join("needle outside");
    let file = outside.join("pasted.txt");
    std::fs::write(&file, b"generated").unwrap();
    search::edit(format!("\"{}\"", file.display()));
    loop {
        frame_panel(&mut pins);
        if !pending() { break; }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(search::choose(None), Some(outside.clone()));
    assert_eq!(search::status().unwrap().view, View::Pinned);

    // A pin made while the panel stays open is in the at-rest list before another activation.
    pins.pin(outside);
    loop {
        frame_panel(&mut pins);
        if search::status().unwrap().total == 3 { break; }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
    search::cancel();
    app.set_folders_panel_open(false);
    frame_panel(&mut pins);
    assert!(search::status().is_none() && !pending());
}

#[test]
fn folder_search_choosing_inside_and_outside_preserves_the_panel_and_window_return_refreshes_names() {
    use crate::folder_search::View;
    let scratch = Scratch::new();
    let generated = scratch.0.join("year");
    let open = harbour(&generated);
    let sibling = open.with_file_name("100CANON");
    let outside = generated.join("Lighthouse");
    let (app, facts) = (shown(), FolderFacts::for_test());
    until(&app, &facts, &open, "generated siblings", |r| r.iter().any(|l| l.line.name == "100CANON"));
    assert_eq!(search::status().unwrap().view, View::Tree);
    PANEL.with_borrow(|p| assert!(!p.as_ref().unwrap().search.walk_started_for_test()));
    let settled = |open: &Path| {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            tick(&app, &facts, Some(open));
            if !pending() { break; }
            assert!(Instant::now() < deadline, "panel search did not settle");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    search::activate();
    search::edit("100can".into());
    settled(&open);
    let rows = PANEL.with_borrow(|p| p.as_ref().unwrap().tree.as_ref().unwrap().rows.clone());
    assert_eq!(search::choose(None).as_deref(), Some(sibling.as_path()));
    settled(&sibling);
    assert_eq!(search::status().unwrap().view, View::Tree);
    PANEL.with_borrow(|p| assert!(Rc::ptr_eq(&rows, &p.as_ref().unwrap().tree.as_ref().unwrap().rows)));
    let added = sibling.join("newly added");
    std::fs::create_dir(&added).unwrap();
    search::activate();
    search::edit("newly".into());
    settled(&sibling);
    assert!(matches!(search::status().unwrap().view, View::NothingFound { .. }));
    search::rest();
    frame_tick(&app, &facts, Some(&sibling), None, true);
    search::activate();
    settled(&sibling);
    assert_eq!(search::rows(0..1)[0].folder.path, added);
    search::edit("lighthouse".into());
    settled(&sibling);
    assert!(matches!(search::status().unwrap().view, View::NothingFound { .. }));
    assert!(search::status().unwrap().can_widen);
    search::reveal(&app);
    settled(&sibling);
    assert_eq!(search::choose(Some(0)).as_deref(), Some(outside.as_path()));
    // A new tree is required for this result, which was outside the tree's drawn rows.
    tick(&app, &facts, Some(&outside));
    PANEL.with_borrow(|p| {
        let panel = p.as_ref().unwrap();
        assert!(!Rc::ptr_eq(&rows, &panel.tree.as_ref().unwrap().rows));
        assert!(panel.search.walk_started_for_test());
    });
    app.set_folders_panel_open(false);
    tick(&app, &facts, None);
    assert!(search::status().is_none() && !pending());
}

/// THE REVEAL BUTTON'S WORDS END IN "…" INSIDE THE BUTTON: with a long folder name the label keeps 12 px from each end
/// of the button.
///
/// FALSIFIER (folders_panel.slint, seen red): `inset: Theme.space-3;` dropped from the reveal button (the label keeps
/// its own width and runs past the button).
#[test]
fn the_reveal_buttons_words_end_inside_the_button() {
    let scratch = Scratch::new();
    let long = "A camera folder with a very long name that goes on and on past the button";
    let open = scratch.0.join("Shoot").join(long).join("Day");
    std::fs::create_dir_all(&open).unwrap();
    png(&open.join("shot0.png"), [10, 20, 30]);
    let (app, facts) = (shown(), FolderFacts::for_test());
    let rows = until(&app, &facts, &open, "the button", |r| button(r).is_some_and(|b| b.words.contains(long)));
    frame(&app);
    let b = button(&rows).unwrap().clone();
    let (_, y) = at(&app, &b, 0.0);
    let btn = all(&app, "ActionBtn").into_iter().find(|r| y >= r.1 && y <= r.1 + r.3 && r.0 < 400.0).expect("the reveal button");
    let label = find(&app, "ActionBtn::label-text").iter().map(rect).find(|l| l.1 >= btn.1 && l.1 + l.3 <= btn.1 + btn.3 + 0.5 && l.0 >= btn.0 - 1000.0 && l.0 < btn.0 + btn.2).expect("its label");
    assert!(label.0 >= btn.0 + 12.0 - 0.5 && label.0 + label.2 <= btn.0 + btn.2 - 12.0 + 0.5, "the label {label:?} inside the button {btn:?}, 12 px from each end");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// "SHOW ALL IN LIBRARY"'S TOOLTIP GOES WITH ITS BUTTON: shown under a resting pointer, it is taken down (its text and
/// its place) when the open row changes and the button leaves that row.
///
/// FALSIFIER (folders_panel.rs, seen red): `clear_library_tip(app);` dropped from `refresh`.
#[test]
fn the_library_buttons_tooltip_goes_when_the_open_row_changes() {
    let scratch = Scratch::new();
    let open = harbour(&scratch.0);
    let (app, facts) = (shown(), FolderFacts::for_test());
    let rows = until(&app, &facts, &open, "the tree at rest", |r| {
        button(r).is_some() && r.iter().any(|l| l.line.name == "100CANON") && r.iter().any(|l| l.line.open && l.shape == Shape::Photos as i32)
    });
    let tip = app.global::<ui::Tip>();
    tip.set_text("Show all in library".into());
    tip.set_cy(300.0);
    let target = PathBuf::from(named(&rows, "100CANON").line.path.as_str());
    until(&app, &facts, &target, "100CANON opened", |r| r.iter().any(|l| l.line.open && l.line.name == "100CANON"));
    assert_eq!((tip.get_text().as_str(), tip.get_cy()), ("", 0.0), "the tooltip is taken down");
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&target));
}

#[test]
fn build21_empty_folder_keeps_the_tree() { check_empty_landing("empty"); }
#[test]
fn build21_unsupported_files_keep_the_tree() { check_empty_landing("unsupported"); }
#[test]
fn build21_empty_descendants_keep_the_tree() { check_empty_landing("descendants"); }
#[test]
fn build21_unreadable_folder_keeps_the_tree() { check_empty_landing("unreadable"); }
#[test]
fn build21_disconnected_folder_keeps_the_tree() { check_empty_landing("disconnected"); }

fn check_empty_landing(case: &str) {
    use crate::folder_opening::{finish_open, publish_landing, FolderMemory};
    let scratch = Scratch::new();
    let neighbour = scratch.0.join("year").join("neighbour");
    let target = neighbour.with_file_name(case);
    std::fs::create_dir_all(&neighbour).unwrap();
    std::fs::create_dir(&target).unwrap();
    png(&neighbour.join("local.png"), [40, 90, 160]);
    let (app, facts) = (shown(), FolderFacts::for_test());
    let memory = FolderMemory::new(&Default::default(), "", 0);
    frame_at_location(&app, &facts, None, Some(&memory), None, false);
    assert!(feeding().is_none());
    memory.land(&neighbour, true, false, None);
    let before = until(&app, &facts, &neighbour, "neighbours listed", |rows| {
        rows.iter().any(|r| r.line.name == case)
    });
    assert!(!named(&before, case).line.open);
    let level = |path: &Path| PANEL.with(|panel| {
        panel.borrow().as_ref().unwrap().tree.as_ref().unwrap().feeder.model().iter()
            .find(|row| row.path == path && row.kind != Kind::Button).unwrap().level
    });
    let before_level = level(&target);
    let library = matches!(case, "empty" | "unsupported");
    app.set_library_view(library);
    match case {
        "unsupported" => std::fs::write(target.join("readme.txt"), b"text").unwrap(),
        "descendants" => std::fs::create_dir_all(target.join("a").join("b")).unwrap(),
        "unreadable" | "disconnected" => {
            std::fs::remove_dir(&target).unwrap();
            if case == "unreadable" { std::fs::write(&target, b"cannot be listed").unwrap(); }
        }
        _ => {}
    }
    let landing = falcon_decode::FolderCatalogue::read(&target, || false)
        .and_then(|catalogue| finish_open(catalogue, || false));
    if matches!(case, "unreadable" | "disconnected") {
        assert!(landing.is_err());
    } else {
        let (scan, front_page) = landing.unwrap();
        assert!(scan.shots.is_empty() && !front_page);
    }
    memory.land(&target, false, false, None);
    app.set_empty_state(true);
    publish_landing(&app, &target, false);
    crate::title_row::tick(&app, None, None);
    let active = crate::row_menu::tick(&app, &facts);
    assert!(active.is_none() && memory.open_folder.borrow().is_none());
    assert_eq!(app.get_library_mounted(), library);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        frame_at_location(&app, &facts, active.as_deref(), Some(&memory), None, false);
        if !pending() { break; }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(feeding().as_deref(), Some(target.as_path()));
    let rows = lines(&app);
    assert!(named(&rows, case).line.open);
    assert_eq!(level(&target), before_level);
    assert!(named(&rows, "neighbour").line.readable);
    assert_eq!(search::status().unwrap().view, crate::folder_search::View::Tree);
    memory.land(&neighbour, true, false, None);
    // The active crumb is also temporarily absent at scan start.
    frame_at_location(&app, &facts, None, Some(&memory), None, false);
    assert_eq!(feeding().as_deref(), Some(neighbour.as_path()));
}

// fix21 (30 November 2026): the open folder's fold, and the folders icon in a row's well.
#[path = "folders_panel_fold_tests.rs"]
mod fold;
// panel24 (1 December 2026): every folder folds and unfolds by its own arrow.
#[path = "folders_panel_arrows_tests.rs"]
mod arrows;
// panel24 (1 December 2026): folding is smooth (the measurement and its bound).
#[path = "folders_panel_smooth_tests.rs"]
mod smooth;
// panel24's fixes (1 December 2026): what the person sees stays when they act on it.
#[path = "folders_panel_stay_tests.rs"]
mod stay;
// lag11 (1 December 2026): opening a folder changes no level above it, rows that arrive above the view do not move
// it, the first picture after a fold at the list's end is complete.
#[path = "folders_panel_steady_tests.rs"]
mod steady;
// lag11 (1 December 2026): a press is answered in its own picture, an arriving fact costs its own row.
#[path = "folders_panel_quick_tests.rs"]
mod quick;
// lag11 (1 December 2026): a click on a folder and the button's press move the list as they always did.
#[path = "folders_panel_press_tests.rs"]
mod press;
#[path = "folders_well_tests.rs"]
mod well;

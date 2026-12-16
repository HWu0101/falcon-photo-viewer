//! THE FOLDER MENU'S OPENINGS, WHAT EACH TICK WRITES (lag12, 2 December 2026; the owner's report, finding 2). A child of
//! `row_menu_wiring_tests.rs` (its helpers).
//!
//! THE MEASUREMENT (`measure_what_each_opening_writes`, run by name): the title bar's folder menu opened by the real
//! press on the tree of 150 folders `folders_panel`'s measurement made, then closed and opened again on the same
//! folders (nothing on disk changed between): each tick's rows written in place for a fact, from the press until
//! nothing is owed. It prints the figures; it checks nothing.
//!
//! THE GUARD (`a_later_opening_writes_no_row_and_keeps_every_picture`): the same flow on generated folders.

use super::*;
use crate::row_menu::MENU_ROW_WRITES;

fn written() -> usize {
    MENU_ROW_WRITES.with(|w| w.get())
}

/// `FALCON_PANEL24_TREE`: the tree (made by `measure_a_fold_on_the_owners_shape`). Without it, it does nothing.
#[test]
#[ignore = "a measurement; run by name with FALCON_PANEL24_TREE"]
fn measure_what_each_opening_writes() {
    let Some(root) = std::env::var_os("FALCON_PANEL24_TREE").map(PathBuf::from) else { return };
    let open = root.join("Photos").join("Year").join("Event 075");
    assert!(open.is_dir(), "the tree is made by the Folders panel's measurement first");
    let (app, facts) = (glass_app(1), service());
    in_folder(&app, &open);
    row_menu::tick(&app, &facts);
    for opening in ["first", "second", "third"] {
        let w0 = written();
        open_menu(&app);
        let (mut per_tick, limit) = (Vec::new(), Instant::now() + Duration::from_secs(120));
        loop {
            let w = written();
            row_menu::tick(&app, &facts);
            flush();
            per_tick.push(written() - w);
            let r = rows(&app);
            if !r.is_empty() && r.iter().all(|l| l.counted) && !row_menu::pending() {
                break;
            }
            assert!(Instant::now() < limit, "the menu at rest: not within 120 s");
            std::thread::sleep(Duration::from_millis(1));
        }
        let busy: Vec<String> = per_tick.iter().enumerate().filter(|(_, n)| **n > 0).map(|(k, n)| format!("tick {k}: {n}")).collect();
        println!(
            "LAG12-WRITES {opening} opening: {} rows held; {} rows written for facts in {} ticks ({})",
            rows(&app).len(),
            written() - w0,
            per_tick.len(),
            busy.join(", ")
        );
        app.set_row_menu_open(false);
        row_menu::tick(&app, &facts);
        flush();
    }
}

/// A LATER OPENING OF THE SAME FOLDER'S MENU WRITES NO ROW AND KEEPS EVERY PICTURE. Six folders beside the open one,
/// five with a picture and three with marks, one with no photo (no picture: Slint calls two empty pictures
/// different): the menu opened by the real press until every fact has arrived, closed, and opened again on the same
/// folders (nothing changed on disk). The second opening shows the rows it had at once, and the service's answers to
/// it (the names, then each fact), which repeat what the rows show, write no row: the count is every write into the
/// window's rows (`row_menu::MENU_ROW_WRITES`: the names' rows and each fact's), and every row keeps its own picture
/// and marks (nothing is uploaded or drawn again).
///
/// FALSIFIERS (row_menu.rs, seen red): `State::update` writes every fact (its `shows_same` check dropped); the names'
/// rows compared with Slint's `==` in `State::show` (Codex review 120, 1: the row with no picture written again).
#[test]
fn a_later_opening_writes_no_row_and_keeps_every_picture() {
    let scratch = Scratch::new();
    for (k, name) in ["Alpha", "Beta", "Gamma", "Delta", "Epsilon", "Zeta"].into_iter().enumerate() {
        let dir = scratch.0.join(name);
        std::fs::create_dir(&dir).unwrap();
        if k != 2 {
            picture(&dir.join("shot0000.png"), 48, 32, k as u32);
            std::fs::write(dir.join("shot0001.jpg"), []).unwrap();
        }
        if k % 2 == 1 {
            std::fs::write(dir.join(crate::support::SELECTION_FILE), br#"{"photos":{"shot0000":{"flag":true}}}"#).unwrap();
        }
    }
    let (app, facts) = (glass_app(1), service());
    in_folder(&app, &scratch.0.join("Beta"));
    row_menu::tick(&app, &facts);
    let at_rest = |r: &[ui::FolderLine]| r.len() == 6 && r.iter().all(|l| l.counted) && r.iter().filter(|l| l.thumb_valid).count() == 5 && !row_menu::pending();
    open_menu(&app);
    let first = until(&app, &facts, "the first opening's facts", at_rest);
    app.set_row_menu_open(false);
    row_menu::tick(&app, &facts);
    flush();
    let w = written();
    open_menu(&app);
    assert_eq!(rows(&app).len(), 6, "the second opening shows the rows it had at once");
    let second = until(&app, &facts, "the second opening's answers", |r| at_rest(r));
    // A few ticks more: any late answer.
    for _ in 0..20 {
        row_menu::tick(&app, &facts);
        flush();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(written() - w, 0, "the second opening's answers repeat what the rows show: no row written");
    for (a, b) in first.iter().zip(rows(&app).iter()) {
        // (a row with no picture holds the empty one, which Slint calls different from itself)
        assert!(!a.thumb_valid || a.thumb == b.thumb, "{}: the row keeps its own picture", a.name);
        assert!(a.marks == b.marks, "{}: the row keeps its own marks", a.name);
    }
    assert_eq!(second.len(), 6);
    app.set_row_menu_open(false);
    row_menu::tick(&app, &facts);
}

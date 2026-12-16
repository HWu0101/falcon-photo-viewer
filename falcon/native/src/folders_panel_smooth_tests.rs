//! FOLDING AND UNFOLDING ARE SMOOTH (panel24, 1 December 2026; the owner: "the folding/expanding animations in the
//! folder panel does not feel smooth it feels like there's a strange chunkiness or lag when doing these folder
//! expand/collapse actions"). A child of `folders_panel_tests.rs` (its helpers).
//!
//! THE MEASUREMENT (`measure_a_fold_on_the_owners_shape`, run by name): a tree of the owner's shape (about 150 folders
//! with photos beside the open one, 40 folders inside it), made of the approved test set's real photos linked in under
//! generated names, read by the real folder facts service through the real panel in the window the test rig boots (no
//! window on screen). The real press on the open folder's arrow, then every frame's interface work (the panel's tick,
//! the window's `if`s and `for`s made, the handlers run) timed until the tree is at rest; the rows the window held
//! before and after the fold written out for the picture lane, which draws them on the graphics card and times the
//! frames there (`platform-tests/stage_look_panel24.rs`).
//!
//! THE BOUND (`a_fold_writes_only_the_rows_near_the_view`): what the measurement found is held by a count of work,
//! not by a time: the window holds a row only for the folders near the view, and a fold writes those and no more.

use super::*;

/// The model's rows as the window holds them (every slot, in the model's own order).
fn model(app: &ui::MainWindow) -> Vec<ui::TreeLine> {
    app.get_folders_panel_rows().iter().collect()
}

/// The rows as the picture lane reads them (`stage_look_folders::rows`), with each thumbnail's pixels beside them.
pub(super) fn dump_rows(out: &Path, set: &str, rows: &[ui::TreeLine], content_h: f32) {
    let mut text = format!("H\t{content_h}\n");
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
}

/// The approved test set's finished stills (their names are never printed or written).
pub(super) fn real_photos(dir: &Path) -> Vec<PathBuf> {
    let mut real = Vec::new();
    let mut stack = vec![dir.to_owned()];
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
    real
}

/// The owner's shape under `root` (made once, kept between runs): `Year` with `beside` event folders, each one real
/// photo and some stills that only count (20 and up to `stills` more); the event in the middle holds `inside` folders
/// of one real photo each. Returns that event, the open folder.
pub(super) fn owners_shape(root: &Path, real: &[PathBuf], beside: usize, inside: usize, stills: usize) -> PathBuf {
    let year = root.join("Photos").join("Year");
    let open = year.join(format!("Event {:03}", beside / 2));
    if root.join("made.txt").exists() {
        return open;
    }
    let next = std::cell::Cell::new(0usize);
    let fill = |dir: &Path, more: usize| {
        std::fs::create_dir_all(dir).unwrap();
        let k = next.get();
        next.set(k + 1);
        let to = dir.join("a0000.jpg");
        let from = &real[(k * 7 + 3) % real.len()];
        if std::fs::hard_link(from, &to).is_err() {
            std::fs::copy(from, &to).unwrap();
        }
        for i in 0..more {
            std::fs::write(dir.join(format!("m{i:04}.jpg")), []).unwrap();
        }
    };
    for i in 0..beside {
        fill(&year.join(format!("Event {i:03}")), 20 + (i * 37) % stills);
    }
    for i in 0..inside {
        fill(&open.join(format!("Card {i:02}")), 10 + (i * 13) % 90);
    }
    std::fs::write(root.join("made.txt"), "the owner's shape\n").unwrap();
    open
}

/// One frame of the interface's work, as the app's frame does it for the panel: its tick, the window's `if`s and
/// `for`s made, the handlers run. Returns its time in ms.
fn one_frame(app: &ui::MainWindow, facts: &FolderFacts, open: &Path) -> f64 {
    let t = Instant::now();
    tick(app, facts, Some(open));
    frame(app);
    flush();
    t.elapsed().as_secs_f64() * 1e3
}

/// Frames until the panel has no work left (and at least `least`), each one's time.
fn frames_to_rest(app: &ui::MainWindow, facts: &FolderFacts, open: &Path, least: usize) -> Vec<f64> {
    let mut times = Vec::new();
    let limit = Instant::now() + Duration::from_secs(60);
    while times.len() < least || pending() {
        times.push(one_frame(app, facts, open));
        assert!(Instant::now() < limit, "the tree at rest: not within 60 s");
        if pending() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    times
}

fn say(what: &str, times: &[f64]) {
    let worst = times.iter().copied().fold(0.0, f64::max);
    let first: Vec<String> = times.iter().take(6).map(|t| format!("{t:.2}")).collect();
    println!("PANEL24-FOLD {what}: {} frames to rest; the first ms {}; the worst {worst:.2} ms", times.len(), first.join(" "));
}

/// THE MEASUREMENT. `FALCON_PANEL24_TREE`: where the tree is made (on the test photos' drive, so they are linked, not
/// copied); `FALCON_PHOTO_TEST_DIR_WINDOWS`: the approved set; `FALCON_PANEL24_OUT`: where the rows for the picture
/// lane go. Without them it does nothing.
#[test]
#[ignore = "a measurement; run by name with FALCON_PANEL24_TREE, FALCON_PANEL24_OUT and the test set's variable"]
fn measure_a_fold_on_the_owners_shape() {
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let (Some(root), Some(out), Some(photos)) = (var("FALCON_PANEL24_TREE"), var("FALCON_PANEL24_OUT"), var("FALCON_PHOTO_TEST_DIR_WINDOWS")) else { return };
    let real = real_photos(&photos);
    assert!(real.len() >= 8, "the test set's photos");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let open = owners_shape(&root, &real, 150, 40, 300);
    // The owner's window: 4K at 150 %.
    let app = boot_photo(2560.0, 1440.0);
    app.set_motion_ui(false);
    app.set_folders_panel_open(true);
    flush();
    wire(&app);
    let facts = FolderFacts::for_test();
    let t = Instant::now();
    let arriving = frames_to_rest(&app, &facts, &open, 3);
    println!("PANEL24-FOLD the panel opened on the tree: at rest after {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
    say("the tree arriving", &arriving);
    let idle: Vec<f64> = (0..20).map(|_| one_frame(&app, &facts, &open)).collect();
    say("at rest, nothing to do", &idle);
    println!("PANEL24-FOLD the window holds {} rows; the tree is {} px tall, its view {} px", model(&app).len(), app.get_folders_panel_content_h(), app.get_folders_panel_view_h());
    dump_rows(&out, "unfolded", &model(&app), app.get_folders_panel_content_h());
    for round in 0..3 {
        for what in ["fold", "unfold"] {
            let here = model(&app).into_iter().find(|r| r.line.open).expect("the open folder's row");
            let (x, y) = at(&app, &here, here.chevron_x + 7.0);
            hover(&app, x, y);
            let t = Instant::now();
            click(&app, x, y);
            let press = t.elapsed().as_secs_f64() * 1e3;
            let times = frames_to_rest(&app, &facts, &open, 3);
            say(&format!("{what} {round} (the press itself {press:.2} ms)"), &times);
            if round == 0 && what == "fold" {
                dump_rows(&out, "folded", &model(&app), app.get_folders_panel_content_h());
            }
        }
    }
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

/// A FOLD WRITES ONLY THE ROWS NEAR THE VIEW, AND NO ROW MOVES AFTER THE FOLD'S OWN FRAME. A tree far taller than the
/// view (120 folders beside the open one, 30 inside it). The window holds a row only for the folders within two rows
/// of the view (its slots), however long the tree is. The real press on the open folder's arrow: from the press to
/// rest the panel writes no more than three times the rows the view fits (a slot's new row, a row the shorter tree
/// brings into view, a thumbnail where one comes), the number of slots stays within the same bound, and every row stands in the first frame after the press where it stands at
/// rest. The same for the unfold.
///
/// FALSIFIER (folders_panel.rs, seen red: "the window holds 153 rows for a view that fits 32 at most"): `near_view`
/// returns every row (`0..lines.len()`).
#[test]
fn a_fold_writes_only_the_rows_near_the_view() {
    let scratch = Scratch::new();
    let year = scratch.0.join("year");
    let make = |dir: PathBuf| {
        std::fs::create_dir_all(&dir).unwrap();
        png(&dir.join("photo.png"), [30, 60, 90]);
        dir
    };
    let days: Vec<PathBuf> = (0..120).map(|i| make(year.join(format!("day{i:03}")))).collect();
    let open = days[60].clone();
    for i in 0..30 {
        make(open.join(format!("card{i:02}")));
    }
    let (app, facts) = (shown(), FolderFacts::for_test());
    wire(&app);
    until(&app, &facts, &open, "the tree at rest", |r| r.iter().any(|l| l.line.name == "card00") && !pending());
    let (tree_h, view_h) = (app.get_folders_panel_content_h(), app.get_folders_panel_view_h());
    let bound = ((view_h + 2.0 * REACH) / NAME_PITCH) as usize + 2;
    assert!(tree_h > 6.0 * view_h, "the tree is far taller than the view ({tree_h} in {view_h})");
    assert!(model(&app).len() <= bound, "the window holds {} rows for a view that fits {bound} at most", model(&app).len());
    for what in ["fold", "unfold"] {
        let here = lines(&app).into_iter().find(|r| r.line.open).expect("the open folder's row");
        let (x, y) = at(&app, &here, here.chevron_x + 7.0);
        hover(&app, x, y);
        let before = written();
        click(&app, x, y);
        tick(&app, &facts, Some(&open));
        frame(&app);
        flush();
        let first: Vec<(String, f32)> = lines(&app).iter().filter(|r| r.shape != Shape::Button as i32).map(|r| (r.line.path.to_string(), r.y)).collect();
        assert_eq!(first.iter().any(|(p, _)| p.contains("card")), what == "unfold", "the {what} shows in the first frame after the press");
        until(&app, &facts, &open, what, |r| {
            for row in r.iter().filter(|r| r.shape != Shape::Button as i32) {
                if let Some((_, y)) = first.iter().find(|(p, _)| *p == row.line.path.as_str()) {
                    assert_eq!(row.y, *y, "{} moved after the {what}'s own frame", row.line.name);
                }
            }
            !pending()
        });
        let writes = written() - before;
        assert!(writes <= 3 * bound, "the {what} wrote {writes} rows; the view fits {bound}");
        assert!(model(&app).len() <= bound, "after the {what} the window holds {} rows", model(&app).len());
    }
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}

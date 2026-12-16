//! THE TITLE BAR'S FOLDER ROW, WHAT IS LEFT OF ITS LAG (lag12, 2 December 2026; the owner's report, finding 2). A child
//! of `title_bar_ways_tests.rs` (its helpers).
//!
//! THE MEASUREMENT (`measure_the_rows_widths_and_tick`, run by name): the interface thread's time in the row's own
//! work each tick (`title_row::tick`, which decides the row from the widths `title_row::measure_at` keeps), in a
//! window of the owner's size (a 4K screen at 150 %: 2560 x 1440), while the window is narrowed and widened across
//! the row's folding points, while nothing changes, and while folders of a deep path are opened one after another
//! (five photos stepped in each) on a tree of 150 and of 1000 folders beside each other; and the cost of one width
//! Slint measures. It prints the figures; it checks nothing.

use std::path::{Path, PathBuf};
use std::time::Instant;

use slint::{ComponentHandle, Model};

use super::{flush, glass_app, hover};
use crate::title_row::{self, MEASURED, ROW_WRITES};

fn measured() -> usize {
    MEASURED.with(|m| m.get())
}

fn writes() -> usize {
    ROW_WRITES.with(|m| m.get())
}

/// One call's time in microseconds, the widths Slint measured in it and the row's writes.
struct Call {
    us: f64,
    measured: usize,
    wrote: usize,
}

fn timed(f: impl FnOnce()) -> Call {
    let (m, w) = (measured(), writes());
    let t = Instant::now();
    f();
    Call { us: t.elapsed().as_secs_f64() * 1e6, measured: measured() - m, wrote: writes() - w }
}

fn say(what: &str, calls: &[Call]) {
    let mut us: Vec<f64> = calls.iter().map(|c| c.us).collect();
    us.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |q: f64| us[((us.len() - 1) as f64 * q).round() as usize];
    let with_many: Vec<&Call> = calls.iter().filter(|c| c.measured >= 4).collect();
    let worst_many = with_many.iter().map(|c| c.us).fold(0.0, f64::max);
    println!(
        "LAG12-ROW {what}: {} calls; us median {:.1}, p99 {:.1}, max {:.1}; widths measured {} (calls with any {}, with 4 or more {}, the longest of those {:.1} us); the row written {} times",
        calls.len(),
        at(0.5),
        at(0.99),
        us[us.len() - 1],
        calls.iter().map(|c| c.measured).sum::<usize>(),
        calls.iter().filter(|c| c.measured > 0).count(),
        with_many.len(),
        worst_many,
        calls.iter().map(|c| c.wrote).sum::<usize>(),
    );
}

/// The folders of a tree's year (sorted), made when `make` names how many.
fn year(root: &Path, make: Option<usize>) -> Vec<PathBuf> {
    if let Some(n) = make {
        let places = ["Harbour", "Old town", "Lakeside", "Market", "Hill walk", "Garden", "Coast road", "Station", "Riverside", "Night streets"];
        for k in 0..n {
            let name = format!("2026-{:02}-{:02} {} {k:04}", 1 + k * 12 / n, 1 + (k * 5) % 27, places[k % places.len()]);
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
    }
    let mut v: Vec<PathBuf> = std::fs::read_dir(root).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    v.sort();
    v
}

/// `FALCON_LAG12_TREE150`: the year of the 150-folder tree (`folders_panel`'s measurement made it); the 1000-folder
/// tree is made under the system's temporary folder and removed after.
#[test]
#[ignore = "a measurement; run by name"]
fn measure_the_rows_widths_and_tick() {
    let app = glass_app(1);
    app.window().set_size(slint::LogicalSize::new(2560.0, 1440.0));
    hover(&app, 100.0, 300.0);
    let tree150 = std::env::var_os("FALCON_LAG12_TREE150").map(PathBuf::from);
    let big = std::env::temp_dir().join(format!("falcon-lag12-{}", std::process::id()));
    let deep = big.join("Photos").join("Archive").join("Year");
    let mut trees: Vec<(&str, Vec<PathBuf>)> = Vec::new();
    if let Some(t) = tree150.as_deref() {
        trees.push(("150 folders", year(t, None)));
    }
    trees.push(("1000 folders", year(&deep, Some(1000))));

    // The cost of one width: 400 words not measured before, then the same 400 again (kept).
    let words: Vec<String> = (0..400).map(|k| format!("2026-{:02}-{:02} Unmeasured place {k:04}", 1 + k % 12, 1 + k % 27)).collect();
    let cold = timed(|| words.iter().for_each(|w| { let _ = title_row::measure(&app, w); }));
    let warm = timed(|| words.iter().for_each(|w| { let _ = title_row::measure(&app, w); }));
    println!(
        "LAG12-ROW one width: measured by Slint {:.1} us each ({} measured); kept {:.2} us each",
        cold.us / words.len() as f64,
        cold.measured,
        warm.us / words.len() as f64
    );
    // The Sort menu's overview after the store was emptied: 82 folder names and 82 counts measured again.
    let names82: Vec<String> = (0..82).map(|k| format!("2026-{:02}-{:02} Overview place {k:02}", 1 + k % 12, 1 + k % 27)).collect();
    let counts82: Vec<String> = (0..82).map(|k| format!("{}", 24 + (k * 37) % 560)).collect();
    let overview = timed(|| names82.iter().chain(counts82.iter()).for_each(|w| { let _ = title_row::measure(&app, w); }));
    println!("LAG12-ROW the overview's 82 names and counts measured anew: {:.0} us ({} measured)", overview.us, overview.measured);

    for (label, folders) in &trees {
        // A deep path: the tree's year, an event of it, a camera's folder in it, and a photo.
        let first = folders[folders.len() / 2].join("100CANON");
        title_row::set_crumbs(&app, &title_row::crumbs(&first, Some("IMG_0001.JPG")));
        title_row::tick(&app, None, None);
        hover(&app, 100.0, 300.0);
        println!("LAG12-ROW {label}: the row holds {} names", app.get_tb_row().iter().count());

        // Nothing changes: the tick decides the row again.
        let idle: Vec<Call> = (0..2000).map(|_| timed(|| title_row::tick(&app, None, None))).collect();
        say(&format!("{label}, a tick with nothing changed"), &idle);

        // The window narrowed from 2560 to 640 px in 4 px steps and widened back: each step a layout (the bar reports
        // its room) and then the tick, timed.
        let mut resize = Vec::new();
        for w in (160..=640).rev().chain(160..=640) {
            app.window().set_size(slint::LogicalSize::new(w as f32 * 4.0, 1440.0));
            hover(&app, 100.0, 300.0);
            resize.push(timed(|| title_row::tick(&app, None, None)));
        }
        say(&format!("{label}, the window narrowed and widened across the folding points"), &resize);
        app.window().set_size(slint::LogicalSize::new(2560.0, 1440.0));
        hover(&app, 100.0, 300.0);
        title_row::tick(&app, None, None);

        // Each folder opened in turn, five photos stepped in each: the step publishes the names (`set_crumbs`, which
        // decides the row) and the tick decides it again; then two ticks with nothing changed.
        let (mut steps, mut after) = (Vec::new(), Vec::new());
        let mut n = 0;
        for f in folders.iter() {
            let dir = f.join("100CANON");
            for _ in 0..5 {
                n += 1;
                let names = title_row::crumbs(&dir, Some(&format!("IMG_{:04}.JPG", n % 10000)));
                steps.push(timed(|| {
                    title_row::set_crumbs(&app, &names);
                    title_row::tick(&app, None, None);
                }));
                flush();
                after.push(timed(|| title_row::tick(&app, None, None)));
                after.push(timed(|| title_row::tick(&app, None, None)));
            }
        }
        say(&format!("{label}, a photo step or a folder opened (every folder, five photos each)"), &steps);
        say(&format!("{label}, the ticks after those steps"), &after);
    }
    let _ = std::fs::remove_dir_all(&big);
}

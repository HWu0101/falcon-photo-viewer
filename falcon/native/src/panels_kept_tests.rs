//! THE EVENTS CENTRE KEEPS ITS ROWS; SETTINGS AND THE INFO PANEL MEASURED (lag round, builder lag10, 1 December
//! 2026; the owner's report, section 4: "Settings is built from nothing on every open; the info panel rebuilds its rows
//! at every photo"). Rig rows (Slint's testing backend, no window on screen, no GPU) on `test_rig`.
//!
//! WHAT WAS FOUND (4K at 150 %, the interface crate optimised as in the app; `REPORT-LAG10.md`): the events centre's
//! list was replaced whenever its number of rows changed, so an event arriving made every row again; it is now written
//! by key (`model_rows::write`) and the rows below hold that, and that a kept row's frosted card follows it. Settings
//! and the info panel were measured and left as they are (the report says why, with the figures).
//!
//! THE MEASUREMENT (`measure_the_three_panels`, run by name): the window at the owner's size (4K at 150 %, 2560 x 1440
//! app px) with a photo shown. For each panel, what the window makes (elements counted before and after) and the
//! interface work (the `if`s and `for`s made, the handlers run, the layout read) of each open of Settings and of the
//! events centre with 1, 20 and 200 rows, of one event arriving while the events centre is open, and of a settle
//! on the next photo with the info panel's Full view open. The picture on the graphics card is timed by the picture
//! lane (`platform-tests/stage_look_lag10.rs`).

use std::collections::VecDeque;
use std::time::Instant;

use i_slint_backend_testing::{ElementHandle as E, ElementQuery};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::rc::Rc;

use crate::operation_notices::{rebuild_notif_model, NotifEntry};
use crate::test_rig::{boot_photo, by_id, flush, frame};
use crate::ui::{self, ExifRow, NotifRow};

/// Every element the window holds now (each lazily made `if` and `for` is made first, as a frame does).
fn elements(app: &ui::MainWindow) -> usize {
    frame(app);
    ElementQuery::from_root(app).match_descendants().find_all().len()
}

/// The time of `change` and of the frame's interface work after it (the `if`s and `for`s made, the handlers run, and
/// the layout of `laid` read, which is what the renderer reads first), in ms.
fn timed(app: &ui::MainWindow, laid: &str, change: impl FnOnce()) -> f64 {
    let t = Instant::now();
    change();
    flush();
    frame(app);
    flush();
    if !laid.is_empty() {
        let _ = by_id(app, laid);
    }
    t.elapsed().as_secs_f64() * 1e3
}

/// The process's private memory, MB (Windows; 0 elsewhere).
fn private_mb() -> f64 {
    crate::oom_watch::proc_memory().map_or(0.0, |m| m.commit as f64 / 1048576.0)
}

/// `n` events, newest first, as the log holds them.
fn log_of(n: usize) -> VecDeque<NotifEntry> {
    let now = Instant::now();
    (0..n).map(|i| NotifEntry::new(format!("Copied {} photos to the folder you chose", i + 1), (i % 4) as i32, now)).collect()
}

/// The info panel's Full view rows of a photo: 26 kinds of detail, the values made from `seed`.
fn exif_rows(seed: usize, kinds: usize) -> Vec<ExifRow> {
    const KEYS: [&str; 26] = [
        "Camera", "Lens", "Date", "Shutter", "Aperture", "ISO", "Focal length", "Exposure bias", "White balance",
        "Color temp", "Flash", "Metering", "Exposure program", "Exposure mode", "Dimensions", "Orientation", "Color space",
        "Artist", "Copyright", "Software", "Focus mode", "Drive mode", "Image quality", "Serial number", "Lens serial",
        "Files",
    ];
    KEYS.iter().take(kinds).enumerate().map(|(i, k)| ExifRow { k: (*k).into(), v: format!("{} {}", seed * 7 + i, k).into() }).collect()
}

/// The handles of the elements `id` names now (a row's own element: when its row is made again, the old handle is no
/// longer valid).
fn handles(app: &ui::MainWindow, id: &str) -> Vec<E> {
    frame(app);
    crate::test_rig::find(app, id)
}

/// How many of `before` were dropped (made again or gone), and how many of the elements `id` names now are new.
fn made_again(app: &ui::MainWindow, id: &str, before: &[E]) -> (usize, usize) {
    let dropped = before.iter().filter(|e| !e.is_valid()).count();
    let now = handles(app, id).len();
    (dropped, now.saturating_sub(before.len() - dropped))
}

#[test]
#[ignore = "a measurement; run by name with --nocapture"]
fn measure_the_three_panels() {
    // ── Settings ──
    let app = boot_photo(2560.0, 1440.0);
    let at_rest = elements(&app);
    let mem0 = private_mb();
    for n in 1..=3 {
        let t = Instant::now();
        app.set_settings_open(true);
        flush();
        frame(&app);
        flush();
        let made_ms = t.elapsed().as_secs_f64() * 1e3;
        let _ = by_id(&app, "MainWindow::body");
        let ms = t.elapsed().as_secs_f64() * 1e3;
        println!("LAG10 Settings open {n}: made in {made_ms:.2} ms, laid out by {ms:.2} ms");
        let made = elements(&app) - at_rest;
        let mem = private_mb();
        println!("LAG10 Settings open {n}: {made} elements made; interface {ms:.2} ms; private memory +{:.1} MB", mem - mem0);
        let ms = timed(&app, "", || app.set_settings_open(false));
        println!("LAG10 Settings close {n}: interface {ms:.2} ms; {} elements held over the window at rest", elements(&app) - at_rest);
    }
    let still: Vec<f64> = (0..5).map(|_| timed(&app, "", || {})).collect();
    println!("LAG10 a frame with nothing changed, Settings closed: {still:.3?} ms");

    // ── The events centre ──
    let model = Rc::new(VecModel::<NotifRow>::default());
    app.set_notif_model(ModelRc::from(model.clone()));
    for n in [1usize, 20, 200] {
        let log = log_of(n);
        rebuild_notif_model(&model, &log, Instant::now(), "");
        let before = elements(&app);
        let ms = timed(&app, "MainWindow::notiflist", || app.set_notif_open(true));
        println!("LAG10 events centre open with {n} rows: {} elements made; interface {ms:.2} ms", elements(&app) - before);
        let mut log = log;
        log.push_front(NotifEntry::new("Moved 3 photos to ./Rejected", 1, Instant::now()));
        let rows = handles(&app, "MainWindow::nrowcard");
        let ms = timed(&app, "MainWindow::notiflist", || rebuild_notif_model(&model, &log, Instant::now(), ""));
        let (dropped, new) = made_again(&app, "MainWindow::nrowcard", &rows);
        println!("LAG10 one event arriving while open over {n} rows: {dropped} rows dropped, {new} rows made; interface {ms:.2} ms");
        // The same arrival as one row added at the top (the list's other way), for comparison.
        let first = model.row_data(0).unwrap();
        model.remove(0);
        let _ = elements(&app);
        let rows = handles(&app, "MainWindow::nrowcard");
        let ms = timed(&app, "MainWindow::notiflist", || model.insert(0, first.clone()));
        let (dropped, new) = made_again(&app, "MainWindow::nrowcard", &rows);
        println!("LAG10 the same arrival as one row added: {dropped} rows dropped, {new} rows made; interface {ms:.2} ms");
        let rows = handles(&app, "MainWindow::nrowcard");
        let ms = timed(&app, "MainWindow::notiflist", || rebuild_notif_model(&model, &log, Instant::now(), ""));
        let (dropped, new) = made_again(&app, "MainWindow::nrowcard", &rows);
        println!("LAG10 the open panel's refresh with nothing new over {} rows: {dropped} dropped, {new} made; interface {ms:.2} ms", n + 1);
        timed(&app, "", || app.set_notif_open(false));
    }

    // ── The info panel, Full view ──
    let exif = Rc::new(VecModel::<ExifRow>::default());
    app.set_exif_rows(ModelRc::from(exif.clone()));
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_info_view(2);
    exif.set_vec(exif_rows(0, 26));
    let _ = elements(&app);
    for step in 1..=3 {
        let rows_before = crate::test_rig::find(&app, "ExifRowsView::exflick")
            .first()
            .map(|f| f.query_descendants().match_type_name("Text").find_all())
            .unwrap_or_default();
        let ms = timed(&app, "ExifRowsView::exflick", || exif.set_vec(exif_rows(step, 26)));
        let dropped = rows_before.iter().filter(|e| !e.is_valid()).count();
        println!(
            "LAG10 info panel settle {step} (26 kinds of detail, the same kinds): {} of {} row texts made again; interface {ms:.2} ms",
            dropped,
            rows_before.len()
        );
    }
    for step in 4..=6 {
        let rows = exif_rows(step, 26);
        let ms = timed(&app, "ExifRowsView::exflick", || {
            for (i, r) in rows.into_iter().enumerate() {
                exif.set_row_data(i, r);
            }
        });
        println!("LAG10 info panel settle {step} written in place (for comparison): interface {ms:.2} ms");
    }
    let rows_before = crate::test_rig::find(&app, "ExifRowsView::exflick")
        .first()
        .map(|f| f.query_descendants().match_type_name("Text").find_all())
        .unwrap_or_default();
    let ms = timed(&app, "ExifRowsView::exflick", || exif.set_vec(exif_rows(9, 18)));
    let dropped = rows_before.iter().filter(|e| !e.is_valid()).count();
    println!("LAG10 info panel settle on a photo with 18 kinds: {dropped} of {} row texts dropped; interface {ms:.2} ms", rows_before.len());
    assert_eq!(exif.row_count(), 18);
}

/// The open events centre over `n` events, as the app writes it; its log and its model.
fn events_open(n: usize) -> (ui::MainWindow, VecDeque<NotifEntry>, Rc<VecModel<NotifRow>>) {
    let app = boot_photo(1600.0, 1000.0);
    let model = Rc::new(VecModel::<NotifRow>::default());
    app.set_notif_model(ModelRc::from(model.clone()));
    let log = log_of(n);
    rebuild_notif_model(&model, &log, Instant::now(), "");
    app.set_notif_open(true);
    flush();
    let _ = elements(&app);
    (app, log, model)
}

/// AN EVENT ARRIVING IN THE OPEN EVENTS CENTRE MAKES ONE ROW. Three events shown; a fourth arrives (newest first, at
/// the top, as the log takes it): the three rows on screen are the same rows as before (none made again: their hover
/// and their place in the renderer's caches stay), and one row is made for the new event, at the top.
///
/// FALSIFIER (operation_notices.rs, seen red: "3 of the 3 rows on screen were made again"): `rebuild_notif_model`
/// replaces the list when its length changes (`model.set_vec(rows)`), as before this round.
#[test]
fn an_event_arriving_in_the_open_events_centre_makes_one_row() {
    let (app, mut log, model) = events_open(3);
    let rows = handles(&app, "MainWindow::nrowcard");
    assert_eq!(rows.len(), 3, "the three rows on screen");
    log.push_front(NotifEntry::new("Moved 3 photos to ./Rejected", 1, Instant::now()));
    rebuild_notif_model(&model, &log, Instant::now(), "");
    flush();
    let (dropped, made) = made_again(&app, "MainWindow::nrowcard", &rows);
    assert_eq!(dropped, 0, "{dropped} of the 3 rows on screen were made again");
    assert_eq!(made, 1, "one row is made for the new event");
    assert_eq!(model.row_data(0).map(|r| r.text), Some("Moved 3 photos to ./Rejected".into()), "the new event is at the top");
    assert_eq!(model.row_count(), 4);
}

/// A DISMISSED EVENT DROPS ITS ONE ROW, and the rows above and below it are the same rows as before.
///
/// FALSIFIER: as the row above (seen red: "2 of the 2 rows left were made again").
#[test]
fn a_dismissed_event_drops_only_its_row() {
    let (app, mut log, model) = events_open(3);
    let rows = handles(&app, "MainWindow::nrowcard");
    log.remove(1);
    rebuild_notif_model(&model, &log, Instant::now(), "");
    flush();
    let (dropped, made) = made_again(&app, "MainWindow::nrowcard", &rows);
    assert_eq!((dropped, made), (1, 0), "{} of the 2 rows left were made again", dropped.saturating_sub(1));
    assert_eq!(model.row_count(), 2);
}

/// THE WRITER ITSELF (`model_rows::write`), on a plain list of (key, value).
mod writer {
    use crate::model_rows::{write, Written};
    use slint::{Model, VecModel};

    fn model(rows: &[(i32, &str)]) -> VecModel<(i32, slint::SharedString)> {
        VecModel::from(rows.iter().map(|(k, v)| (*k, (*v).into())).collect::<Vec<_>>())
    }

    fn rows(rows: &[(i32, &str)]) -> Vec<(i32, slint::SharedString)> {
        rows.iter().map(|(k, v)| (*k, (*v).into())).collect()
    }

    fn done(m: &VecModel<(i32, slint::SharedString)>, to: &[(i32, &str)]) -> Written {
        let w = write(m, rows(to), |r| r.0);
        assert_eq!(m.iter().collect::<Vec<_>>(), rows(to), "the model holds the new list");
        w
    }

    #[test]
    fn a_row_added_at_the_top_is_the_one_row_made() {
        let m = model(&[(1, "a"), (2, "b"), (3, "c")]);
        assert_eq!(done(&m, &[(4, "d"), (1, "a"), (2, "b"), (3, "c")]), Written { written: 0, made: 1, dropped: 0 });
    }

    #[test]
    fn a_row_gone_from_the_middle_and_the_end_is_dropped_and_a_changed_value_written() {
        let m = model(&[(1, "a"), (2, "b"), (3, "c"), (4, "d")]);
        assert_eq!(done(&m, &[(1, "a"), (3, "C")]), Written { written: 1, made: 0, dropped: 2 });
    }

    #[test]
    fn nothing_changed_writes_nothing() {
        let m = model(&[(1, "a"), (2, "b")]);
        assert_eq!(done(&m, &[(1, "a"), (2, "b")]), Written::default());
    }

    #[test]
    fn keys_in_another_order_or_twice_are_written_in_place() {
        let m = model(&[(1, "a"), (2, "b"), (3, "c")]);
        assert_eq!(done(&m, &[(3, "c"), (2, "b"), (1, "a"), (5, "e")]), Written { written: 2, made: 1, dropped: 0 });
        let m = model(&[(1, "a"), (1, "b")]);
        assert_eq!(done(&m, &[(1, "a")]), Written { written: 0, made: 0, dropped: 1 });
    }

    #[test]
    fn a_list_with_no_row_kept_is_replaced_whole() {
        let m = model(&[(1, "a"), (2, "b")]);
        assert_eq!(done(&m, &[(7, "x")]), Written { written: 0, made: 1, dropped: 2 });
        let m = model(&[]);
        assert_eq!(done(&m, &[(7, "x"), (8, "y")]), Written { written: 0, made: 2, dropped: 0 });
    }
}

/// Each events row's place against what its frosted card's slot (`BigGlass.blocks[72 + i]`) holds: the rows whose card
/// is not where the row is, as "row i: card <rect>, row <rect>".
fn cards_off_their_rows(app: &ui::MainWindow, model: &VecModel<NotifRow>) -> Vec<String> {
    // The rig finds only the rows inside the list's view; each is matched to its place in the list by its own words.
    let rows = handles(app, "MainWindow::nrowcard");
    assert!(rows.len() >= 3, "the rows in the view are found");
    let texts: Vec<slint::SharedString> = model.iter().map(|r| r.text).collect();
    let blocks = app.global::<ui::BigGlass>().get_blocks();
    let mut off = Vec::new();
    for e in &rows {
        let words = e.query_descendants().match_type_name("Text").find_all().into_iter().filter_map(|t| t.accessible_label());
        let i = words.into_iter().find_map(|w| texts.iter().position(|t| *t == w)).expect("a row's words are an event's");
        let r = crate::test_rig::rect(e);
        let b = blocks.row_data(72 + i).unwrap_or_default();
        let card = (b.x, b.y, b.w, b.h);
        if [card.0 - r.0, card.1 - r.1, card.2 - r.2, card.3 - r.3].iter().any(|d| d.abs() > 0.01) {
            off.push(format!("row {i}: card {card:?}, row {r:?}"));
        }
    }
    off
}

/// IN THE NEW GLASS, A KEPT ROW'S FROSTED CARD FOLLOWS THE ROW WHEN ITS NUMBER CHANGES. Each events row pushes its
/// rectangle into its glass slot (72 + its number, `BlockSlot`). Rows are kept across a dismissal now, so a row below the
/// dismissed one takes the number one lower; with the list scrolled to its end, the list's end comes up by the removed
/// row's height and those rows stay where they are on screen, so nothing else tells their new slot where they are.
/// Ten events, the list scrolled to its end, the third dismissed: every row's slot holds that row's place.
///
/// FALSIFIER (structs.slint, seen red on the rebased head before the fix: "after the third row was dismissed", the
/// five rows in view each with its card one row above it): `BlockSlot` without its `changed slot` line.
#[test]
fn a_kept_events_row_s_card_follows_its_row_when_its_number_changes() {
    let app = crate::test_rig::boot_big_glass(1600.0, 1000.0);
    let model = Rc::new(VecModel::<NotifRow>::default());
    app.set_notif_model(ModelRc::from(model.clone()));
    let mut log = log_of(10);
    rebuild_notif_model(&model, &log, Instant::now(), "");
    app.set_notif_open(true);
    flush();
    let _ = elements(&app);
    let f = by_id(&app, "MainWindow::notifflick");
    crate::test_rig::wheel(&app, f.0 + f.2 / 2.0, f.1 + f.3 / 2.0, -5000.0);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1000));
    crate::test_rig::hover(&app, 10.0, 10.0);
    let _ = elements(&app);
    let last = handles(&app, "MainWindow::nrowcard").last().map(crate::test_rig::rect).expect("the rows");
    println!("LAG10 the list's view {f:?}; its last row {last:?}");
    assert!((last.1 + last.3 - (f.1 + f.3)).abs() < 1.0, "the list stands at its end: the last row's bottom at the view's bottom");
    assert_eq!(cards_off_their_rows(&app, &model), Vec::<String>::new(), "before the dismissal");
    log.remove(2);
    rebuild_notif_model(&model, &log, Instant::now(), "");
    flush();
    let _ = elements(&app);
    flush();
    let _ = elements(&app);
    assert_eq!(cards_off_their_rows(&app, &model), Vec::<String>::new(), "after the third row was dismissed");
}

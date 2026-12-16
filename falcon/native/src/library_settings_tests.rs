//! The Settings sheet's LIBRARY section (briefs in `memory_archive/rounds/2026-11-15_library_build/`:
//! `BRIEF-B3-settings-option.md`, `BRIEF-B4-settings-date-rows.md`). The owner (16 November 2026): "keep an option in
//! settings to leave helper folders and system files out of the roll, default off", and of the two counts that decide
//! where Falcon keeps the dates it has read: "make these numbers tweakable in settings with a seg slider". One more
//! section, LIBRARY, directly after REVIEW. Its card holds a switch row that sets ONE window value (`roll-hide-helpers`), saved with the settings, and
//! under it the two counts' rows, each a `CustomSeg` sending decimal text to Rust (`set-library-cache-make`,
//! `set-library-cache-keep`; `date_cache_placement_tests.rs` tests what Rust does with it). The Library leaving anything out is the engine's job and not tested here.
//!
//! Rig tests (Slint's testing backend, no window, no GPU), on the helpers of `library_titlebar_tests.rs` (this file is
//! its child module, so `main.rs` is not touched). The rig draws nothing and its search skips what a clip hides: the
//! places in the sheet are read on a window tall enough to show the whole sheet, the section list and the scroll on
//! a 960 x 720 window, which scrolls.

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use super::{boot, by_id, click, flush, hover, mid, rect, R};
use crate::test_rig::wheel;
use crate::ui;

const ROW: &str = "Leave out helper folders and system files";
const HELP: &str = "The Library skips the small copies a camera or a NAS keeps beside your photos, and hidden or system files.";
/// The two counts' rows: their captions and lines of help, the owner's words (19 November 2026).
const MAKE_CAP: &str = "Remember dates for folders over";
const MAKE_HELP: &str = "Falcon keeps the dates it has read in one small file at the top of the folder, so the Timeline opens at once next time.";
const KEEP_CAP: &str = "A folder keeps its own durable cache over";
const KEEP_HELP: &str = "A very large folder inside also gets its own durable cache, so it opens faster on its own.";
/// The "In the background" card, the form of the two counts' rows: its wait row's caption, and its GPU-limit row's
/// caption (a captioned control with a line of help under it; mounted while the mode is Custom).
const BG_CAP: &str = "Release memory after Falcon has been in the background for";
const LIMIT_CAP: &str = "GPU memory usage limit";
/// REVIEW's card, the form the LIBRARY card's switch row copies: its switch row and that row's help line. The card's
/// last row is the "Appears" choice (`hoverappearsseg`), with no line under it (the owner, 7 December 2026, of the
/// line that stood there: "nobody cares about that simply remove that sentence").
const REVIEW_ROW: &str = "Hover to preview";
const REVIEW_HELP: &str = "Rest the mouse on a Review thumbnail for a moment to see it larger beside the panel. A narrow window has no room for it.";
const REVIEW_LAST: &str = "MainWindow::hoverappearsseg";

/// The sheet's sections in order, with FILE ASSOCIATIONS where the platform shows it.
fn sections(assoc: bool) -> Vec<&'static str> {
    let mut v = vec!["LANGUAGE", "INPUT", "COPY SHORTCUT", "PERFORMANCE", "DISPLAY", "REVIEW", "LIBRARY", "COLOUR"];
    if assoc {
        v.push("FILE ASSOCIATIONS");
    }
    v.extend(["DEVELOPER", "CONTROLS", "BASIC SHORTCUTS"]);
    v
}

fn looks(app: &ui::MainWindow, glass: bool) {
    app.set_glass_on(glass);
    app.set_stage_under_on(glass);
    flush();
}

fn wait(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
    flush();
}

/// Rest the pointer at (x, y) for `ms` on Slint's clock.
fn rest(app: &ui::MainWindow, x: f32, y: f32, ms: u64) {
    hover(app, x, y);
    wait(ms);
    hover(app, x, y);
}

fn size(app: &ui::MainWindow, h: f32) {
    app.window().set_size(slint::LogicalSize::new(960.0, h));
    rest(app, 800.0, 400.0, 300);
}

/// A window with the Settings sheet open in one look.
fn sheet(glass: bool, assoc: bool, h: f32) -> ui::MainWindow {
    let app = boot(960.0, h);
    open_sheet(&app, glass, assoc);
    app
}

fn open_sheet(app: &ui::MainWindow, glass: bool, assoc: bool) {
    looks(app, glass);
    app.set_file_assoc_visible(assoc);
    app.set_welcome_open(false);
    app.set_grid_open(false);
    app.set_sel_open(false);
    app.set_settings_open(true);
    rest(app, 800.0, 400.0, 300);
}

/// The settings record as the app saves it (`build_settings` off the window).
fn snapshot(app: &ui::MainWindow) -> crate::support::Settings {
    crate::support::build_settings(
        app,
        true,
        true,
        &std::collections::HashMap::new(),
        "",
        "",
        &[],
        &[],
        "name.asc",
        &[],
        &[],
        &std::collections::BTreeMap::new(),
        false,
        crate::support::INFO_VIEW_STANDARD,
    )
}

#[test]
fn speed_rows_apply_each_click_and_save_independently_in_both_looks() {
    use std::{cell::RefCell, rc::Rc};

    let older: crate::support::Settings = serde_json::from_str("{}").unwrap();
    assert!(older.faster_raw_preview && older.faster_progressive_thumbnails);
    for glass in [false, true] {
        let app = sheet(glass, true, 9000.0);
        let clicks = Rc::new(RefCell::new(Vec::new()));
        let raw = clicks.clone();
        app.on_set_faster_raw_preview(move |on| raw.borrow_mut().push(("RAW", on)));
        let jpeg = clicks.clone();
        app.on_set_faster_progressive_thumbnails(move |on| jpeg.borrow_mut().push(("JPEG", on)));
        let saved = || {
            let json = serde_json::to_string(&snapshot(&app)).unwrap();
            let settings: crate::support::Settings = serde_json::from_str(&json).unwrap();
            (settings.faster_raw_preview, settings.faster_progressive_thumbnails)
        };
        assert_eq!(saved(), (true, true));
        for (id, expected) in [
            ("MainWindow::fasterrawrow", (false, true)),
            ("MainWindow::fasterjpegrow", (false, false)),
            ("MainWindow::fasterrawrow", (true, false)),
            ("MainWindow::fasterjpegrow", (true, true)),
        ] {
            let (x, y) = mid(by_id(&app, id));
            click(&app, x, y);
            assert_eq!(saved(), expected);
        }
        assert_eq!(*clicks.borrow(), [("RAW", false), ("JPEG", false), ("RAW", true), ("JPEG", true)]);
    }
}

#[test]
fn timeline_sort_settings_round_trip_separately_from_folder_sort() {
    let app = boot(960.0, 720.0);
    app.set_sort_method(0);
    app.set_sort_desc(true);
    for (json, method, desc, token) in [
        ("{}", 1, false, "taken.asc"),
        (r#"{"roll_timeline_sort":"modified.desc"}"#, 2, true, "modified.desc"),
        (r#"{"roll_timeline_sort":"created.asc"}"#, 3, false, "created.asc"),
        (r#"{"roll_timeline_sort":"size.desc"}"#, 1, false, "taken.asc"),
    ] {
        crate::apply_library_settings(&app, &serde_json::from_str(json).unwrap());
        assert_eq!((app.get_roll_timeline_sort_method(), app.get_roll_timeline_sort_desc()), (method, desc));
        assert_eq!((app.get_sort_method(), app.get_sort_desc()), (0, true));
        let saved = serde_json::to_value(snapshot(&app)).unwrap();
        assert_eq!(saved["roll_timeline_sort"], token);
        crate::apply_library_settings(&app, &serde_json::from_value(saved).unwrap());
        assert_eq!((app.get_roll_timeline_sort_method(), app.get_roll_timeline_sort_desc()), (method, desc));
    }
}

/// Falsifier: store sibling order in the Timeline or per-folder photo preference.
#[test]
fn sibling_order_survives_an_app_settings_round_trip_independently() {
    let app = boot(960.0, 720.0);
    let previous = serde_json::from_str(r#"{"roll_timeline_sort":"created.desc"}"#).unwrap();
    app.set_sort_method(6);
    app.set_roll_folder_sort_method(2);
    app.set_roll_folder_sort_desc(true);
    crate::apply_library_settings(&app, &previous);
    assert_eq!((app.get_roll_folder_order_method(), app.get_roll_folder_order_desc()), (0, false));
    for (method, name) in ["name", "earliest", "latest"].into_iter().enumerate() {
        for descending in [false, true] {
            app.set_roll_folder_order_method(method as i32);
            app.set_roll_folder_order_desc(descending);
            let json = serde_json::to_value(snapshot(&app)).unwrap();
            assert_eq!(json["roll_folder_order"], serde_json::json!({ "method": name, "descending": descending }));
            assert_eq!(json["roll_timeline_sort"], "created.desc");
            app.set_roll_folder_order_method(0);
            app.set_roll_folder_order_desc(false);
            crate::apply_library_settings(&app, &serde_json::from_value(json).unwrap());
            assert_eq!((app.get_roll_folder_order_method(), app.get_roll_folder_order_desc()), (method as i32, descending));
            assert_eq!((app.get_roll_timeline_sort_method(), app.get_roll_timeline_sort_desc()), (3, true));
            assert_eq!((app.get_roll_folder_sort_method(), app.get_roll_folder_sort_desc()), (2, true));
            assert_eq!(app.get_sort_method(), 6);
        }
    }
}

/// What a settings file's text reads back as.
fn stored(json: &str) -> bool {
    crate::support::normalize_loaded_settings(serde_json::from_str::<crate::support::Settings>(json).unwrap()).roll_hide_helpers
}

/// The texts `t` inside the sheet's panel (not the section list's entries, which stand right of it).
fn in_body(app: &ui::MainWindow, t: &str) -> Vec<R> {
    let p = by_id(app, "MainWindow::setbox");
    E::find_by_accessible_label(app, t).map(|e| rect(&e)).filter(|r| r.2 > 1.0 && r.0 >= p.0 && r.0 + r.2 <= p.0 + p.2 + 0.5).collect()
}

fn one(app: &ui::MainWindow, t: &str) -> R {
    let v = in_body(app, t);
    assert_eq!(v.len(), 1, "one `{t}` in the sheet: {v:?}");
    v[0]
}

fn body_y(app: &ui::MainWindow) -> f32 {
    by_id(app, "MainWindow::body").1
}

/// Every section's caption, its top in the sheet's column (read on a tall window, then back to 720).
fn places(app: &ui::MainWindow, names: &[&'static str]) -> Vec<f32> {
    size(app, 9000.0);
    let v = names.iter().map(|t| one(app, t).1 - body_y(app)).collect();
    size(app, 720.0);
    v
}

fn list(app: &ui::MainWindow) -> Option<R> {
    E::find_by_element_type_name(app, "SectionJump").next().map(|e| rect(&e))
}

/// The section list, opened by a rest beside the scroll bar.
fn open_list(app: &ui::MainWindow) -> R {
    let band = by_id(app, "MiniVBar::barta");
    rest(app, band.0 - 9.0, band.1 + band.3 / 2.0, 340);
    list(app).expect("the section list is open")
}

/// The entries `t` of the open list.
fn entries(app: &ui::MainWindow, t: &str) -> Vec<R> {
    let l = list(app).expect("the section list is open");
    E::find_by_accessible_label(app, t)
        .map(|e| rect(&e))
        .filter(|r| r.2 > 1.0 && r.0 >= l.0 && r.0 < l.0 + l.2 && r.1 >= l.1 && r.1 < l.1 + l.3)
        .collect()
}

fn entry(app: &ui::MainWindow, t: &str) -> R {
    let v = entries(app, t);
    assert_eq!(v.len(), 1, "one `{t}` in the list: {v:?}");
    v[0]
}

/// The list holds exactly `names`, in order, 27 px apart, and is as tall as that many rows.
fn assert_list(app: &ui::MainWindow, names: &[&'static str], what: &str) {
    let l = list(app).expect("the section list is open");
    let rows: Vec<R> = names.iter().map(|t| entry(app, t)).collect();
    assert!(rows.windows(2).all(|p| (p[1].1 - p[0].1 - 27.0).abs() < 0.5), "{what}: the entries in the sheet's order: {rows:?}");
    assert!((l.3 - (18.0 + names.len() as f32 * 27.0 - 3.0)).abs() < 0.5, "{what}: {} rows and no more ({})", names.len(), l.3);
}

/// The list's entry the accent pill stands on.
fn current(app: &ui::MainWindow, names: &[&'static str]) -> &'static str {
    let p = by_id(app, "SectionJump::pill");
    let cy = p.1 + p.3 / 2.0;
    names.iter().copied().find(|t| { let r = entry(app, t); cy > r.1 && cy < r.1 + r.3 }).expect("the pill is on an entry")
}

/// A click on the list's entry `t`, then the pointer rests on the list's middle (the 80 ms glide lands).
fn jump(app: &ui::MainWindow, t: &str) {
    let (l, r) = (list(app).expect("the section list is open"), entry(app, t));
    click(app, r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
    rest(app, l.0 + l.2 / 2.0, l.1 + l.3 / 2.0, 200);
}

/// Where the sheet's column stands after a jump to the caption at `off`: that caption where the first one rests,
/// or the end of the scroll.
fn landed(app: &ui::MainWindow, off: f32, first: f32) -> f32 {
    let (f, b) = (by_id(app, "MainWindow::setflick"), by_id(app, "MainWindow::body"));
    f.1 - (off - first).clamp(0.0, (b.3 - f.3).max(0.0))
}

/// (the switch's knob from its pill's left edge: 3 off, 23 on; the window's value)
fn switch(app: &ui::MainWindow) -> (f32, bool) {
    let row = by_id(app, "MainWindow::libhelpersrow");
    let inside = |r: &R, o: &R| r.0 >= o.0 && r.0 + r.2 <= o.0 + o.2 && r.1 >= o.1 && r.1 + r.3 <= o.1 + o.3;
    let pill = E::find_by_element_type_name(app, "ToggleTrack").map(|e| rect(&e)).find(|r| inside(r, &row)).expect("the row's pill");
    let knob = E::find_by_element_type_name(app, "Rectangle")
        .map(|e| rect(&e))
        .find(|r| inside(r, &pill) && (r.2 - 20.0).abs() < 0.01 && (r.3 - 20.0).abs() < 0.01)
        .expect("the pill's knob");
    (knob.0 - pill.0, app.get_roll_hide_helpers())
}

/// THE LIBRARY SECTION STANDS DIRECTLY AFTER REVIEW, in both looks and with or without FILE ASSOCIATIONS. The sections
/// stand in their order; LIBRARY's heading stands the sheet's own step (12 px of the card, 8 + 4 + 8 of the column)
/// under REVIEW's card, at the other headings' left edge and height; its card is REVIEW's form at its top: the switch
/// row as far under the heading as "Hover to preview" is under REVIEW's, the help line under the row as REVIEW's is
/// under its row, at the same left edge and width; COLOUR follows the card's last line (the second count's line of
/// help) by the same step. The section list has LIBRARY after REVIEW; a click on it brings the heading where the first one rests,
/// with the pill on it; the entries after it still go to their own sections; and once the user scrolls, the pill
/// follows the scroll position onto LIBRARY while its heading is the last at or above the top.
///
/// FALSIFIERS (main_window.slint): put a line of help back under REVIEW's "Appears" row (the heading is more than the
/// sheet's step under REVIEW's last row); move the section's three members under COLOUR's card (the sections are out of
/// order); give the card `padding-bottom: 0px` or the help line another padding (the form is not
/// REVIEW's); in `jl-key-of` drop the `r == 6 ? 11` arm (a click on LIBRARY goes to COLOUR) or the `r > 6 ? r - 1`
/// shift (a click on COLOUR goes to FILE ASSOCIATIONS or DEVELOPER); in `jl-row-of` drop the `k > 5 ? 1 : 0` shift
/// (the pill stands one entry too high after LIBRARY); in `jl-cap` answer key 11 with `col-cap.y` (the jump lands on
/// COLOUR); take the `jl-past(11)` arm out of `jl-current` (after the wheel the pill is on REVIEW).
#[test]
fn the_library_section_stands_directly_after_review() {
    for glass in [false, true] {
        for assoc in [true, false] {
            let what = format!("glass {glass}, file associations {assoc}");
            let app = sheet(glass, assoc, 9000.0);
            let names = sections(assoc);
            let ys: Vec<f32> = names.iter().map(|t| one(&app, t).1).collect();
            assert!(ys.windows(2).all(|p| p[0] < p[1]), "{what}: the sections in their order: {ys:?}");
            let (rev, lib, col) = (one(&app, "REVIEW"), one(&app, "LIBRARY"), one(&app, "COLOUR"));
            assert!((lib.0 - rev.0).abs() < 0.01 && (lib.3 - rev.3).abs() < 0.01, "{what}: the other headings' left edge and height");
            let (card, row, help) = (by_id(&app, "MainWindow::libsetcard"), one(&app, ROW), one(&app, HELP));
            let (rrow, rhelp, rlast) = (one(&app, REVIEW_ROW), one(&app, REVIEW_HELP), by_id(&app, REVIEW_LAST));
            assert!((card.1 - (lib.1 + lib.3) - 8.0).abs() < 0.01, "{what}: the card one column step under its heading");
            assert!(((row.1 - lib.1) - (rrow.1 - rev.1)).abs() < 0.01 && (row.0 - rrow.0).abs() < 0.01 && (row.3 - rrow.3).abs() < 0.01, "{what}: the switch row as REVIEW's");
            assert!(((help.1 - row.1) - (rhelp.1 - rrow.1)).abs() < 0.01, "{what}: the help line under its row as REVIEW's");
            assert!((help.0 - rhelp.0).abs() < 0.01 && (help.2 - rhelp.2).abs() < 0.01, "{what}: the help line's left edge and width");
            let last = one(&app, KEEP_HELP);
            let step = lib.1 - (rlast.1 + rlast.3);
            assert!((step - 32.0).abs() < 0.51, "{what}: the heading the sheet's own step under REVIEW's card: {step}");
            assert!(((col.1 - (last.1 + last.3)) - step).abs() < 0.01, "{what}: COLOUR follows the card's last line by the same step");
            // The section list.
            let offs = places(&app, &names);
            let l = open_list(&app);
            let (lcx, lcy) = (l.0 + l.2 / 2.0, l.1 + l.3 / 2.0);
            assert_list(&app, &names, &what);
            assert_eq!(names[6], "LIBRARY");
            for t in ["LIBRARY", "COLOUR", "DEVELOPER", "REVIEW", "LIBRARY"] {
                let k = names.iter().position(|n| *n == t).unwrap();
                jump(&app, t);
                assert!((body_y(&app) - landed(&app, offs[k], offs[0])).abs() < 0.5, "{what}: a click on {t} brings its heading up ({} vs {})", body_y(&app), landed(&app, offs[k], offs[0]));
                assert_eq!(current(&app, &names), t, "{what}: the pill on {t}");
            }
            // The user scrolls 20 px on: the scroll position decides, and LIBRARY's heading is the last at or above the top.
            wheel(&app, lcx, lcy, -20.0);
            rest(&app, lcx, lcy, 200);
            let top = by_id(&app, "MainWindow::setflick").1 - body_y(&app);
            assert!((top - (offs[6] - offs[0] + 20.0)).abs() < 0.5, "{what}: precondition, 20 px past LIBRARY's heading: {top}");
            assert_eq!(current(&app, &names), "LIBRARY", "{what}: scrolled, the pill is on LIBRARY");
        }
    }
}

/// THE ROW. Its words and its help line, once each; off at the start (the window's value false, the knob at the
/// pill's left); a click on the row sets `roll-hide-helpers` and shows the switch on (the knob at the right); a
/// second click sets it off again. In both looks.
///
/// FALSIFIERS (main_window.slint): `in-out property <bool> roll-hide-helpers: true;` (on at the start); take the
/// row's `toggled` body away (a click sets nothing); bind the row's `on` to another value (the value is set and the
/// switch does not show it); change a word of the label or the help line.
#[test]
fn the_row_is_off_at_the_start_and_a_click_sets_the_value_and_shows_it() {
    for glass in [false, true] {
        let app = sheet(glass, true, 9000.0);
        assert_eq!((in_body(&app, ROW).len(), in_body(&app, HELP).len()), (1, 1), "glass {glass}: the label and the help line");
        assert_eq!(switch(&app), (3.0, false), "glass {glass}: off at the start");
        let (x, y) = mid(by_id(&app, "MainWindow::libhelpersrow"));
        click(&app, x, y);
        wait(300);
        assert_eq!(switch(&app), (23.0, true), "glass {glass}: a click sets the value and the switch shows it on");
        click(&app, x, y);
        wait(300);
        assert_eq!(switch(&app), (3.0, false), "glass {glass}: a second click, off");
    }
}

/// THE VALUE IS REMEMBERED. The settings record takes the window's value (`build_settings`): off at the start, on
/// after a click on the row, and the saved text reads back on; a file with no such key (an older one) reads as off.
/// A start that puts the stored value into the window, as the app's start does, shows the switch on, in both looks.
///
/// FALSIFIERS (settings_file.rs): `roll_hide_helpers: false,` in `build_settings` in place of
/// `roll_hide_helpers: app.get_roll_hide_helpers(),` (the click is not saved: the row's red run);
/// `roll_hide_helpers: true` in `impl Default for Settings` (an older file reads as on).
#[test]
fn the_value_is_saved_with_the_settings_and_a_start_with_it_stored_on_shows_the_switch_on() {
    let app = sheet(false, true, 9000.0);
    assert!(!snapshot(&app).roll_hide_helpers, "off at the start is saved as off");
    let (x, y) = mid(by_id(&app, "MainWindow::libhelpersrow"));
    click(&app, x, y);
    wait(300);
    assert!(snapshot(&app).roll_hide_helpers, "a click on the row is in the record that is saved");
    let saved = serde_json::to_string(&snapshot(&app)).unwrap();
    assert!(stored(&saved), "and it reads back on");
    click(&app, x, y);
    wait(300);
    assert!(!stored(&serde_json::to_string(&snapshot(&app)).unwrap()), "a second click is saved as off");
    assert!(!stored("{}"), "an older file has no key: off");
    assert!(stored(r#"{"roll_hide_helpers":true}"#) && !stored(r#"{"roll_hide_helpers":false}"#), "the stored value is the one read");
    // a start with it stored on (and off): what main.rs does with the loaded record, then the sheet
    for glass in [false, true] {
        for (json, knob, on) in [(r#"{"roll_hide_helpers":true}"#, 23.0f32, true), ("{}", 3.0, false)] {
            let app = boot(960.0, 9000.0);
            app.set_roll_hide_helpers(stored(json));
            open_sheet(&app, glass, true);
            assert_eq!(switch(&app), (knob, on), "glass {glass}, {json}: the switch at the start");
        }
    }
}

/// The labels `ts` inside the control `id`, each once, left to right in that order; their rects.
fn cells(app: &ui::MainWindow, id: &str, ts: &[&str]) -> Vec<R> {
    let s = by_id(app, id);
    let v: Vec<R> = ts
        .iter()
        .map(|t| {
            let found: Vec<R> = E::find_by_accessible_label(app, t)
                .map(|e| rect(&e))
                .filter(|r| r.2 > 1.0 && r.0 >= s.0 - 0.5 && r.0 + r.2 <= s.0 + s.2 + 0.5 && r.1 >= s.1 - 0.5 && r.1 + r.3 <= s.1 + s.3 + 0.5)
                .collect();
            assert_eq!(found.len(), 1, "one `{t}` in {id}: {found:?}");
            found[0]
        })
        .collect();
    assert!(v.windows(2).all(|p| p[0].0 + p[0].2 <= p[1].0), "{id}: {ts:?} left to right: {v:?}");
    v
}

/// Which of the labels `ts` of the control `id` the accent pill stands on.
fn lit(app: &ui::MainWindow, id: &str, ts: &[&str]) -> String {
    let s = by_id(app, id);
    let p = E::find_by_element_id(app, "CustomSeg::cpill")
        .map(|e| rect(&e))
        .find(|r| r.0 >= s.0 - 0.5 && r.0 + r.2 <= s.0 + s.2 + 0.5 && r.1 >= s.1 - 0.5 && r.1 < s.1 + s.3)
        .unwrap_or_else(|| panic!("{id}'s pill"));
    let cx = p.0 + p.2 / 2.0;
    let r = cells(app, id, ts);
    ts.iter().zip(r).find(|(_, r)| cx > r.0 - 6.0 && cx < r.0 + r.2 + 6.0).map(|(t, _)| t.to_string()).unwrap_or_else(|| panic!("{id}: the pill on none of {ts:?}"))
}

const MAKE_STOPS: [&str; 3] = ["6400", "12800", "25600"];
const KEEP_STOPS: [&str; 3] = ["12800", "25600", "51200"];

/// THE TWO COUNTS' ROWS STAND IN THE LIBRARY CARD UNDER THE HELPERS ROW, with the owner's words (19 November 2026),
/// in both looks: row 1 "Remember dates for folders over" (6400 · 12800 · 25600), row 2 "A folder keeps its own
/// durable cache over" (12800 · 25600 · 51200), each with its line of help under its control. Each control is a
/// `CustomSeg`: its typed cell ("Custom") first, then the three stops. The distances are the "In the background"
/// card's GPU-limit row's (its caption, 11 px, its control, 7 px, its line of help; rows 11 px apart; 12 px sides),
/// measured on that row itself (the mode set to Custom mounts it): caption to control as that row's, control to help
/// as that row's, the helpers' line of help to row 1's caption and row 1's help to row 2's caption as the wait row's
/// control to the GPU-limit caption, the sides as that card's.
///
/// FALSIFIERS (main_window.slint): a word of a caption or a line of help changed; a stop's number changed
/// (`"6400"` to `"6500"`); the two rows' order swapped; the rows' `padding-top: 11px` taken away.
#[test]
fn the_two_count_rows_stand_under_the_helpers_row_with_the_owners_words() {
    for glass in [false, true] {
        let what = format!("glass {glass}");
        let app = boot(960.0, 9000.0);
        app.set_mode(3);
        app.set_library_cache_make("12800".into());
        app.set_library_cache_keep("25600".into());
        open_sheet(&app, glass, true);
        let card = by_id(&app, "MainWindow::libsetcard");
        let inside = |r: R| r.0 >= card.0 && r.0 + r.2 <= card.0 + card.2 + 0.5 && r.1 >= card.1 && r.1 + r.3 <= card.1 + card.3 + 0.5;
        let (help, c1, h1, c2, h2) = (one(&app, HELP), one(&app, MAKE_CAP), one(&app, MAKE_HELP), one(&app, KEEP_CAP), one(&app, KEEP_HELP));
        let (s1, s2) = (by_id(&app, "MainWindow::libmakeseg"), by_id(&app, "MainWindow::libkeepseg"));
        for (n, r) in [("caption 1", c1), ("control 1", s1), ("help 1", h1), ("caption 2", c2), ("control 2", s2), ("help 2", h2)] {
            assert!(inside(r), "{what}: {n} inside the LIBRARY card: {r:?} in {card:?}");
        }
        let mut stops1 = vec!["Custom"];
        stops1.extend(MAKE_STOPS);
        let mut stops2 = vec!["Custom"];
        stops2.extend(KEEP_STOPS);
        cells(&app, "MainWindow::libmakeseg", &stops1);
        cells(&app, "MainWindow::libkeepseg", &stops2);
        // The reference: the "In the background" card's wait row and GPU-limit row.
        let bg = by_id(&app, "MainWindow::bgcard");
        let (bwait, lcap, lseg, lline) = (by_id(&app, "MainWindow::bgwaitseg"), one(&app, LIMIT_CAP), by_id(&app, "MainWindow::ckeepseg"), by_id(&app, "MainWindow::ckeepline"));
        let bcap = one(&app, BG_CAP);
        let bot = |r: R| r.1 + r.3;
        let (cap_ctl, ctl_help, row_row, side) = (lseg.1 - bot(lcap), lline.1 - bot(lseg), lcap.1 - bot(bwait), bcap.0 - bg.0);
        assert!((cap_ctl - 11.0).abs() < 0.01 && (ctl_help - 7.0).abs() < 0.01 && (row_row - 11.0).abs() < 0.01 && (side - 12.0).abs() < 0.01, "{what}: precondition, the reference's numbers: {cap_ctl} {ctl_help} {row_row} {side}");
        for (n, d, want) in [
            ("the helpers' help to caption 1", c1.1 - bot(help), row_row),
            ("caption 1 to control 1", s1.1 - bot(c1), cap_ctl),
            ("control 1 to help 1", h1.1 - bot(s1), ctl_help),
            ("help 1 to caption 2", c2.1 - bot(h1), row_row),
            ("caption 2 to control 2", s2.1 - bot(c2), cap_ctl),
            ("control 2 to help 2", h2.1 - bot(s2), ctl_help),
        ] {
            assert!((d - want).abs() < 0.01, "{what}: {n} {d}, the reference's {want}");
        }
        for (n, r) in [("caption 1", c1), ("control 1", s1), ("help 1", h1), ("caption 2", c2), ("control 2", s2), ("help 2", h2)] {
            assert!((r.0 - card.0 - side).abs() < 0.01, "{what}: {n}'s left side {} (the reference's {side})", r.0 - card.0);
        }
        for (n, r, rf) in [("control 1", s1, lseg), ("control 2", s2, lseg), ("help 1", h1, lline), ("help 2", h2, lline)] {
            assert!((card.0 + card.2 - r.0 - r.2 - (bg.0 + bg.2 - rf.0 - rf.2)).abs() < 0.01, "{what}: {n}'s right side as the reference's");
        }
        assert!((s1.3 - lseg.3).abs() < 0.01 && (s2.3 - lseg.3).abs() < 0.01, "{what}: the controls' height as the reference's");
    }
}

/// EACH CONTROL'S LIT CELL FOLLOWS ITS STRING, AND A PICK CALLS ITS OWN SETTER WITH PLAIN DIGITS. A stop's value lights
/// that stop; another value lights the typed cell, which shows it (in place of "Custom"). A click on a stop sends the
/// stop's number to that row's setter (`set-library-cache-make` for row 1, `set-library-cache-keep`
/// for row 2), and nothing to the other.
///
/// FALSIFIERS (main_window.slint): the two rows' setters swapped (row 1's `picked` calls `set-library-cache-keep`);
/// a stop sending other text than its digits (`"6400 "`); row 2's `v` read from `library-cache-make`; `index` off by one.
#[test]
fn each_count_lights_its_value_and_a_pick_sends_plain_digits_to_its_own_setter() {
    use std::{cell::RefCell, rc::Rc};
    for glass in [false, true] {
        let what = format!("glass {glass}");
        let app = boot(960.0, 9000.0);
        let sent: Rc<RefCell<Vec<(&'static str, String)>>> = Rc::default();
        let (a, b) = (sent.clone(), sent.clone());
        app.on_set_library_cache_make(move |t| a.borrow_mut().push(("make", t.to_string())));
        app.on_set_library_cache_keep(move |t| b.borrow_mut().push(("keep", t.to_string())));
        app.set_library_cache_make("6400".into());
        app.set_library_cache_keep("51200".into());
        open_sheet(&app, glass, true);
        for (id, stops, set, v_stop) in [
            ("MainWindow::libmakeseg", MAKE_STOPS, 0, ["6400", "12800", "25600"]),
            ("MainWindow::libkeepseg", KEEP_STOPS, 1, ["12800", "25600", "51200"]),
        ] {
            let put = |v: &str| {
                if set == 0 { app.set_library_cache_make(v.into()) } else { app.set_library_cache_keep(v.into()) }
                wait(300);
            };
            let mut all = vec!["Custom"];
            all.extend(stops);
            for (i, v) in v_stop.iter().enumerate() {
                put(v);
                assert_eq!(lit(&app, id, &all), stops[i], "{what}: {id} at {v} lights its stop");
            }
            put("10000");
            let mut typed = vec!["10000"];
            typed.extend(stops);
            assert_eq!(lit(&app, id, &typed), "10000", "{what}: {id} at 10000 lights the typed cell, which shows it");
            for (i, t) in stops.iter().enumerate() {
                sent.borrow_mut().clear();
                let r = cells(&app, id, &typed)[i + 1];
                let (x, y) = mid(r);
                click(&app, x, y);
                wait(300);
                let want = (if set == 0 { "make" } else { "keep" }, v_stop[i].to_string());
                assert_eq!(*sent.borrow(), vec![want], "{what}: a click on {id}'s {t}");
            }
        }
    }
}

/// THE SECTION'S HEIGHT COVERS THE TALLER CARD. The 4 px spacer that holds the section (`lib-gap`) ends a column step and 4 px under the card's bottom, so COLOUR's heading stands the sheet's own step
/// (8 + 4 + 8) under the card, which now ends with the second count's line of help (12 px under it, the card's
/// `padding-bottom`). In both looks.
///
/// FALSIFIER (main_window.slint): `lib-gap`'s height as a fixed length, the section's height at `BASE` (the card without the two
/// rows): the spacer ends inside the card and COLOUR's heading stands over its rows.
#[test]
fn the_section_height_covers_the_taller_card() {
    for glass in [false, true] {
        let what = format!("glass {glass}");
        let app = sheet(glass, true, 9000.0);
        let (card, gap, col, last) = (by_id(&app, "MainWindow::libsetcard"), by_id(&app, "MainWindow::lib-gap"), one(&app, "COLOUR"), one(&app, KEEP_HELP));
        println!("{what}: lib-gap {gap:?}, card {card:?}, COLOUR {col:?}");
        assert!((card.1 + card.3 - (last.1 + last.3) - 12.0).abs() < 0.01, "{what}: the card ends 12 px under the second count's help: {}", card.1 + card.3 - (last.1 + last.3));
        assert!((gap.1 + gap.3 - (card.1 + card.3) - 12.0).abs() < 0.01, "{what}: the spacer ends a step and 4 px under the card: {}", gap.1 + gap.3 - (card.1 + card.3));
        assert!((col.1 - (card.1 + card.3) - 20.0).abs() < 0.01, "{what}: COLOUR the sheet's step under the card: {}", col.1 - (card.1 + card.3));
    }
}

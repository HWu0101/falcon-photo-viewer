//! THE SPEED PANEL'S EXPLANATIONS ARE THE HOVER TEXTS OF THEIR CONTROLS (13 December 2026; brief
//! `memory_archive/rounds/2026-11-15_library_build/BRIEF-HOVERTIPS-the-explanations-under-a-control-move-into-its-hover-in-every-panel-that-is-not-settings.md`).
//! The owner, with a picture of the speed panel and one of the colour chip's hover: "fold these additional explanations
//! in the hover of that element instead to keep the interface clean for any non-settings panels, like the speed panel".
//! The speed panel is the one panel outside Settings that had such paragraphs (the survey is in the builder's report).
//!
//! Rig rows (Slint's testing backend, no window on screen, no GPU) on `test_rig`, each written as what a person does:
//! (1) the Ultrafast row: its small text is not in the panel and is the row's hover, under the row, switch on and off;
//! (2) "When zoomed": hovering Speed and Always sharp shows each option's sentences in every state that has its own,
//!     with each option chosen; none of them stands in the panel; the "Held to ~10 fps" warning stays where it stood;
//! (3) the panel closes up where the paragraphs stood (no gap);
//! (4) the hover's place and its clearing: moving from Speed straight to Always sharp, leaving, a live change while
//!     the pointer is on it, the panel closing under the pointer.
//! That the panel's glass follows its new height in every frame is `ultrafast_ui_tests`' row (9) (the row's block and
//! the panel's glass, opening and resizing) and row (7) (the picture 1:1 on its tile).
//!
//! FALSIFIER: the base (`c5bf8dca`) with these rows: each is red (run of 13 December 2026, log `hovertips-red`; the red
//! lines are in the builder's report).

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use crate::test_rig::{boot, by_id, click, flush, hover, mid, rect, rect_of, R};
use crate::ui;

/// The words, as the panel had them (the owner's of 7 December 2026 for Ultrafast; the others from the app).
pub(crate) const ULTRA: &str = "Browses on the small preview your camera stored in each JPEG. Faster, but softer in a large window. The photo sharpens when you stop.";
pub(crate) const SPEED: &str = "Zoomed browsing keeps full speed; detail sharpens moments after each landing.";
pub(crate) const HELD: &str = "Held to ~10 fps while zoomed. Run a benchmark (Settings → Fast View) to use your device's real full-res rate.";
pub(crate) const HEIC: &str = "HEIC files step at their decode rate here — each zoomed step waits for the full frame.";

/// Let every glide land, then flush, with the pointer parked outside the panel.
fn settle(app: &ui::MainWindow) {
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(400));
    hover(app, 1100.0, 860.0);
}

/// The browse-speed panel, opened as the » button opens it, laid out.
fn open_panel(app: &ui::MainWindow) {
    app.set_settings_open(false);
    app.set_loading_open(true);
    settle(app);
}

/// The app's one tooltip as the window holds it: (text, cx, cy).
pub(crate) fn tip(app: &ui::MainWindow) -> (String, f32, f32) {
    let t = app.global::<ui::Tip>();
    (t.get_text().to_string(), t.get_cx(), t.get_cy())
}

/// How many texts of exactly these words stand in the window, the tooltip's own text left out.
pub(crate) fn mounted(app: &ui::MainWindow, words: &str) -> usize {
    E::find_by_accessible_label(app, words).filter(|e| e.id().as_deref() != Some("MainWindow::tiplab")).count()
}

/// The "When zoomed" control in the speed panel, and the centre of its option `i` (the Seg's tiling: 3 px edges and
/// gaps, two equal cells).
pub(crate) fn zoom_option(app: &ui::MainWindow, i: usize) -> (R, (f32, f32)) {
    let panel = by_id(app, "MainWindow::spdpanel");
    let r = E::find_by_element_type_name(app, "Seg")
        .map(|s| rect(&s))
        .find(|s| s.0 >= panel.0 - 0.5 && s.0 + s.2 <= panel.0 + panel.2 + 0.5 && s.1 >= panel.1 && s.1 + s.3 <= panel.1 + panel.3)
        .expect("the \"When zoomed\" control in the speed panel");
    let segw = (r.2 - 3.0) / 2.0;
    (r, (r.0 + i as f32 * segw + 3.0 + (segw - 3.0) / 2.0, r.1 + r.3 / 2.0))
}

/// The pointer on option `i` of "When zoomed" (the panel open): the tooltip's text then.
pub(crate) fn hover_zoom_option(app: &ui::MainWindow, i: usize) -> String {
    let (_, (x, y)) = zoom_option(app, i);
    hover(app, x, y);
    tip(app).0
}

/// What Always sharp's hover says in a state: the sentence for the benchmark's state, then the HEIC sentence after a
/// line break where there is one.
fn sharp_words(state: &Bench, heic: &str) -> String {
    let first = match state {
        Bench::Governs => crate::support::zoom_sharp_note(14, true).to_string(),
        Bench::Generated => crate::support::zoom_sharp_note(14, true).to_string(),
        Bench::None => HELD.to_string(),
    };
    if heic.is_empty() {
        first
    } else {
        format!("{first}\n{heic}")
    }
}

/// The states of the benchmark: with a result (on the folder's photos, or on generated test images on a Mac) the
/// sentence with the rate; with none, the "Held to ~10 fps" sentence.
#[derive(Debug, Clone, Copy)]
enum Bench {
    /// A benchmark on the current folder's photos.
    Governs,
    /// A benchmark on generated test images on a Mac: the same sentence with its rate, as on Windows (the owner,
    /// 7 December 2026: "3 should show the speed limit like windows").
    Generated,
    /// No benchmark at all.
    None,
}

fn set_bench(app: &ui::MainWindow, b: Bench, heic: &str) {
    app.set_zoom_sharp_note(crate::support::zoom_sharp_note(14, true));
    app.set_zoom_sharp_slow_note(heic.into());
    match b {
        Bench::Governs => {
            app.set_benchmarked(true);
            app.set_bench_synthetic(false);
            app.set_is_mac(false);
        }
        Bench::Generated => {
            app.set_benchmarked(true);
            app.set_bench_synthetic(true);
            app.set_is_mac(true);
        }
        Bench::None => {
            app.set_benchmarked(false);
            app.set_bench_synthetic(false);
            app.set_is_mac(false);
        }
    }
}

/// (1) A PERSON RESTS THE POINTER ON THE ULTRAFAST ROW: the small text acknowledging the trade-offs is not a paragraph in
/// the panel any more; it is the row's hover, centred on the row and 6 px under it (not at the title bar's height),
/// wrapped at the colour note's width, with the switch off and on. Leaving the row takes it down.
///
/// FALSIFIER: the base: "the small text is not mounted in the panel" (1 there); the row without `tip`: "the row's hover
/// is the small text"; `Tip.cy` left at 0 by the row: "under the row".
#[test]
fn the_ultrafast_small_text_is_the_rows_hover_and_not_in_the_panel() {
    let app = boot(1200.0, 900.0);
    app.set_ultrafast(false);
    open_panel(&app);
    for on in [false, true] {
        assert_eq!(app.get_ultrafast(), on);
        assert_eq!(mounted(&app, ULTRA), 0, "the small text is not mounted in the panel (switch on: {on})");
        let row = by_id(&app, "MainWindow::ultrarow");
        let (x, y) = mid(row);
        hover(&app, x, y);
        let (text, cx, cy) = tip(&app);
        assert_eq!(text, ULTRA, "the row's hover is the small text (switch on: {on})");
        assert!((cx - (row.0 + row.2 / 2.0)).abs() < 0.51, "centred on the row: {cx} for {row:?}");
        assert!((cy - (row.1 + row.3 + 6.0)).abs() < 0.51, "under the row: cy {cy} for {row:?}");
        // The tooltip as drawn after its wait: at the row's place, wrapped at 232 px, inside the window.
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(800));
        flush();
        assert!(app.get_tip_shown(), "the tooltip shows after its wait");
        assert!((app.get_tip_y() - cy).abs() < 0.51, "drawn under the row, not on the title bar's line: {}", app.get_tip_y());
        assert!(app.get_tip_w() <= 232.0 + 0.01, "wrapped at the colour note's width: {}", app.get_tip_w());
        assert!(app.get_tip_h() > 30.0, "on more than one line: {}", app.get_tip_h());
        assert!(app.get_tip_x() >= 0.0 && app.get_tip_x() + app.get_tip_w() <= 1200.0, "inside the window");
        // The click is the switch's; the hover stays the row's.
        click(&app, x, y);
        assert_eq!(app.get_ultrafast(), !on, "a click flips Ultrafast");
        assert_eq!(tip(&app).0, ULTRA, "the hover stays while the pointer is on the row");
        // Leaving the row (to the panel's header) takes it down.
        let panel = by_id(&app, "MainWindow::spdpanel");
        hover(&app, panel.0 + panel.2 / 2.0, panel.1 + 12.0);
        let (t, _, cy) = tip(&app);
        assert_eq!((t.as_str(), cy), ("", 0.0), "after the pointer leaves: no text and cy 0 (switch on: {})", !on);
    }
    // Settings' switch rows are as they were: no hover of their own.
    app.set_loading_open(false);
    let set = boot(1200.0, 9000.0);
    set.set_loading_open(false);
    set.set_settings_open(true);
    settle(&set);
    let label = E::find_by_accessible_label(&set, "GPU JPEG decode (nvJPEG)").next().map(|e| rect(&e)).expect("a Settings switch row");
    hover(&set, label.0 + 4.0, label.1 + label.3 / 2.0);
    assert_eq!(tip(&set).0, "", "a Settings switch row shows no hover");
}

/// (2) A PERSON RESTS THE POINTER ON "SPEED" AND ON "ALWAYS SHARP", with each of them chosen, in each state of the
/// benchmark (a result on the folder's photos; a result on generated test images on a Mac, which reads as Windows
/// does since the owner's word of 7 December 2026; none), with the HEIC sentence and without: Speed's hover is its
/// sentence; Always sharp's is the sentence of the state, then the HEIC sentence after a line break. None of those
/// sentences stands in the panel. What stays: the "Held to ~10 fps" warning while Always sharp is chosen with no
/// benchmark (in the warning colour).
///
/// FALSIFIER: the base: "Speed's sentence is not mounted" and "Speed's hover"; `tips` gated on the chosen option:
/// "hovering Speed while Always sharp is chosen"; the HEIC sentence left out of the hover: "Always sharp's hover".
#[test]
fn each_when_zoomed_option_shows_its_sentences_as_its_hover_in_every_state() {
    let app = boot(1200.0, 900.0);
    open_panel(&app);
    for b in [Bench::Governs, Bench::Generated, Bench::None] {
        for heic in [HEIC, ""] {
            for chosen in [false, true] {
                set_bench(&app, b, heic);
                app.set_zoom_always_sharp(chosen);
                settle(&app);
                let ctx = format!("{b:?}, HEIC sentence {}, Always sharp chosen: {chosen}", !heic.is_empty());
                // Not in the panel.
                assert_eq!(mounted(&app, SPEED), 0, "Speed's sentence is not mounted ({ctx})");
                assert_eq!(mounted(&app, &crate::support::zoom_sharp_note(14, true)), 0, "the measured sentence is not mounted ({ctx})");
                assert_eq!(mounted(&app, HEIC), 0, "the HEIC sentence is not mounted ({ctx})");
                // What stays.
                let warn = matches!(b, Bench::None) && chosen;
                assert_eq!(mounted(&app, HELD), usize::from(warn), "the \"Held to ~10 fps\" warning stays where it stood ({ctx})");
                if warn {
                    let w = E::find_by_element_id(&app, "MainWindow::sharpunbenched").next().expect("the warning");
                    assert_eq!(w.accessible_label().as_deref(), Some(HELD));
                    let painted = rect_of(&app, "MainWindow::sharpunbenched").expect("the warning's place");
                    assert!(painted.3 > 0.0, "the warning has its height");
                }
                // The hovers, on whichever option is chosen.
                assert_eq!(hover_zoom_option(&app, 0), SPEED, "Speed's hover ({ctx})");
                assert_eq!(hover_zoom_option(&app, 1), sharp_words(&b, heic), "Always sharp's hover ({ctx})");
                settle(&app);
                assert_eq!(tip(&app).0, "", "after leaving, no text ({ctx})");
            }
        }
    }
}

/// (3) THE PANEL CLOSES UP WHERE THE PARAGRAPHS STOOD: "When zoomed" stands the panel's own spacing under the Ultrafast
/// row, and the panel ends its padding under "When zoomed" (or, with no benchmark and Always sharp chosen, under the
/// warning, which stands the block's own spacing under "When zoomed"), with the switch off and on, each option chosen.
///
/// FALSIFIER: the base: "When zoomed stands the panel's spacing under the Ultrafast row" (the small text between).
#[test]
fn the_speed_panel_closes_up_where_the_paragraphs_stood() {
    let app = boot(1200.0, 900.0);
    let theme = app.global::<ui::Theme>();
    let (gap, pad, inner) = (theme.get_space_3(), theme.get_space_5(), theme.get_space_1h());
    for b in [Bench::Governs, Bench::None] {
        for (ultra, chosen) in [(false, false), (true, true), (false, true)] {
            set_bench(&app, b, HEIC);
            app.set_ultrafast(ultra);
            app.set_zoom_always_sharp(chosen);
            open_panel(&app);
            let ctx = format!("{b:?}, Ultrafast {ultra}, Always sharp chosen: {chosen}");
            let panel = by_id(&app, "MainWindow::spdpanel");
            let row = by_id(&app, "MainWindow::ultrarow");
            let (seg, _) = zoom_option(&app, 0);
            assert!((seg.1 - (row.1 + row.3) - gap).abs() < 0.51, "\"When zoomed\" stands the panel's spacing under the Ultrafast row ({ctx}): {row:?} {seg:?}");
            let last = match rect_of(&app, "MainWindow::sharpunbenched") {
                Some(w) => {
                    assert!((w.1 - (seg.1 + seg.3) - inner).abs() < 0.51, "the warning stands its block's spacing under \"When zoomed\" ({ctx})");
                    w
                }
                None => seg,
            };
            let below = panel.1 + panel.3 - (last.1 + last.3);
            assert!((below - pad).abs() < 0.51, "the panel ends its padding under its last line, no gap ({ctx}): {below:.2}, want {pad:.2}");
            eprintln!("HOVERTIPS: the speed panel {panel:?} ({ctx})");
            app.set_loading_open(false);
            settle(&app);
        }
    }
}

/// (4) THE HOVER'S PLACE AND ITS CLEARING, for the "When zoomed" options: centred on the option under the pointer and
/// 6 px under the control; moving from Speed straight to Always sharp changes the text and the place; a change of
/// Always sharp's sentence while the pointer rests on it shows at once, and the leave after it clears it; the panel
/// closing under the pointer takes the tooltip with it (on an option, and on the Ultrafast row). After each: no text,
/// and `cy` back at 0.
///
/// FALSIFIER: the base: "Speed's hover"; the Seg's leave comparing the live text (`Tip.text == root.hov-tip`) instead of
/// what it wrote: "after the live text changed and the pointer left"; no `changed loading-open`: "after the panel closes
/// under the pointer".
#[test]
fn the_zoomed_options_hover_stands_under_its_option_follows_the_pointer_and_is_cleared() {
    let app = boot(1200.0, 900.0);
    set_bench(&app, Bench::None, HEIC);
    app.set_zoom_always_sharp(false);
    open_panel(&app);
    let (seg, (x0, y0)) = zoom_option(&app, 0);
    let (_, (x1, _)) = zoom_option(&app, 1);
    // Speed, then straight across to Always sharp.
    hover(&app, x0, y0);
    let (t, cx, cy) = tip(&app);
    assert_eq!(t, SPEED, "Speed's hover");
    assert!((cx - x0).abs() < 0.51, "centred on Speed: {cx} for {x0}");
    assert!((cy - (seg.1 + seg.3 + 6.0)).abs() < 0.51, "under the control: cy {cy} for {seg:?}");
    hover(&app, x1, y0);
    let (t, cx, cy) = tip(&app);
    assert_eq!(t, sharp_words(&Bench::None, HEIC), "moving straight to Always sharp changes the text");
    assert!((cx - x1).abs() < 0.51, "…and the place: {cx} for {x1}");
    assert!((cy - (seg.1 + seg.3 + 6.0)).abs() < 0.51, "under the control: cy {cy}");
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(800));
    flush();
    assert!(app.get_tip_shown() && (app.get_tip_y() - cy).abs() < 0.51, "drawn under the control, not on the title bar's line: {}", app.get_tip_y());
    assert!(app.get_tip_w() <= 232.0 + 0.01, "wrapped at the colour note's width: {}", app.get_tip_w());
    // A live change while the pointer rests on Always sharp: a benchmark lands.
    set_bench(&app, Bench::Governs, HEIC);
    flush();
    assert_eq!(tip(&app).0, sharp_words(&Bench::Governs, HEIC), "the change shows at once");
    let panel = by_id(&app, "MainWindow::spdpanel");
    hover(&app, panel.0 + panel.2 / 2.0, panel.1 + 12.0);
    let (t, _, cy) = tip(&app);
    assert_eq!((t.as_str(), cy), ("", 0.0), "after the live text changed and the pointer left: no text, cy 0");
    // The panel closes under the pointer: on an option…
    hover(&app, x1, y0);
    assert_eq!(tip(&app).0, sharp_words(&Bench::Governs, HEIC));
    app.set_loading_open(false);
    flush();
    let (t, _, cy) = tip(&app);
    assert_eq!((t.as_str(), cy), ("", 0.0), "after the panel closes under the pointer (an option): no text, cy 0");
    // …and on the Ultrafast row.
    open_panel(&app);
    let row = by_id(&app, "MainWindow::ultrarow");
    hover(&app, mid(row).0, mid(row).1);
    assert_eq!(tip(&app).0, ULTRA);
    app.set_loading_open(false);
    flush();
    let (t, _, cy) = tip(&app);
    assert_eq!((t.as_str(), cy), ("", 0.0), "after the panel closes under the pointer (the Ultrafast row): no text, cy 0");
}

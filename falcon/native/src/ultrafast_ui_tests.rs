//! THE ULTRAFAST SWITCH ON THE BROWSE-SPEED PANEL AND ITS CELL IN SETTINGS (7 December 2026; brief
//! `memory_archive/rounds/2026-11-15_library_build/BRIEF-ULTRAUI-the-ultrafast-switch-on-the-speed-panel-and-its-cell-in-settings.md`).
//! The owner: "a dedicated ultrafast mode added in settings (plus a toggle for ultrafast on the speed panel, with the
//! small text acknowledging the trade-offs), before 2.0.0", and to the drawn proposal: "2 yes".
//!
//! Rig rows (Slint's testing backend, no window on screen, no GPU) on `test_rig`, each written as what a person does:
//! (1) the speed panel's switch row, between the slider and "When zoomed", with its small text as its hover, on and off
//!     (13 December 2026, the owner: "fold these additional explanations in the hover of that element instead to keep
//!     the interface clean for any non-settings panels, like the speed panel"; until then the small text stood under
//!     the row; `hovertips_tests` holds the hover's place and clearing);
//! (2) Settings' "Detail" with three cells, one setting with the panel's switch both ways;
//! (3) with Ultrafast on: no Eco line, no frost on the slider, no "Applied"; "Apply" turns Ultrafast off;
//! (4) a flip is saved and restored; (5) the Chinese pack has both strings and the row and the cells fit in Chinese.
//!
//! FALSIFIER: the base (`07ea566d`) with these rows, the frost's element name and the Eco helper at the base's own
//! behaviour (`eco_moves_preview` returning the Faster/Sharper choice alone): every row is red (run 7 December 2026,
//! recorded in the builder's report).
//!
//! THE OWNER'S THREE ANSWERS (7 December 2026, to the first sheet): "1 B; 2 the toggle should have the same rounded
//! rectangle block under it like other settings entries; 3 fine". Rows (6) to (8): (6) the Detail cells read
//! "Ultrafast", "Faster", "Sharper" (Chinese "超快", "更快预览", "更清晰预览"), each inside its cell, and the choice keeps
//! its name "Faster preview" outside the control; (7) the panel's switch row stands in its block, as a Settings switch
//! row does, in both looks; (8) the Chinese for Ultrafast is "超快", and "Turbo" keeps "极速".
//! FALSIFIER: the branch's head before these answers (`3e7429d6`) with rows (6) to (8): each is red (run 7 December
//! 2026, log `ultrafix-red`).
//!
//! THE CHECKS MADE STRICTER (Codex review 207, 7 December 2026): rows (3), (5) and (7) go the app's own way (the tick's
//! sentences, the card's real button wired as the app wires it, the Settings note's words, the panel's glass picture),
//! and (9) steps the frames while the panel opens (its second opening, the one that slides) and the window is resized;
//! (10) a block that moved asks the panel's glass picture for a frame. What only the app's start, the overlay's
//! frame and the glass's frame step run is held by `source_rules_tests::ultrafast_wiring`. Each row's falsifiers are
//! named on the row (runs of 7 December 2026, logs `checks207-red1` to `checks207-red3`).

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use crate::test_rig::{boot, by_id, click, flush, hover, mid, rect, rect_of, R};
use crate::ui;

/// The switch's label and its small text, the owner's words (7 December 2026).
const LABEL: &str = "Ultrafast";
const SMALL: &str = "Browses on the small preview your camera stored in each JPEG. Faster, but softer in a large window. The photo sharpens when you stop.";
/// The Chinese: the label's "超快" (the main session's suggestion, the owner: "fine"), the small text the owner gave.
const LABEL_ZH: &str = "超快";
const SMALL_ZH: &str = "浏览时使用相机存在每张 JPEG 里的小预览图。更快，但在大窗口里会偏软；停下后照片会变清晰。";

/// Let every glide land (the switch's knob, the Seg's pill), then flush.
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

/// Settings, opened, laid out (the window is tall enough for the whole sheet: the Flickable clips).
fn open_settings(app: &ui::MainWindow) {
    app.set_loading_open(false);
    app.set_settings_open(true);
    settle(app);
}

fn inside(outer: R, e: &E) -> bool {
    let r = rect(e);
    r.2 > 0.5 && r.0 >= outer.0 - 0.5 && r.0 + r.2 <= outer.0 + outer.2 + 0.5 && r.1 >= outer.1 - 0.5
        && r.1 + r.3 <= outer.1 + outer.3 + 0.5
}

/// Where the panel's switch shows its knob: true on the right (on), false on the left (off). The knob is the 20 px
/// round child of the row's `ToggleTrack` (3 px from the track's left when off, 3 px from its right when on).
fn knob_on(app: &ui::MainWindow) -> bool {
    let row = by_id(app, "MainWindow::ultrarow");
    let track = E::find_by_element_type_name(app, "ToggleTrack")
        .find(|t| inside(row, t))
        .expect("the switch's track inside its row");
    let t = rect(&track);
    let knob = track
        .query_descendants()
        .match_predicate(|e| (e.size().width - 20.0).abs() < 0.01 && (e.size().height - 20.0).abs() < 0.01)
        .find_first()
        .expect("the switch's knob");
    let x = rect(&knob).0 - t.0;
    assert!((x - 3.0).abs() < 0.5 || (x - 23.0).abs() < 0.5, "the knob stands at a rest place, not at {x}");
    (x - 23.0).abs() < 0.5
}

/// The Detail control's rectangle and its three cells' centres (the Seg's tiling: 3 px edges and gaps).
fn detail_cells(app: &ui::MainWindow) -> (R, [(f32, f32); 3]) {
    let r = by_id(app, "MainWindow::detailseg");
    let segw = (r.2 - 3.0) / 3.0;
    let c = |i: usize| (r.0 + i as f32 * segw + 3.0 + (segw - 3.0) / 2.0, r.1 + r.3 / 2.0);
    (r, [c(0), c(1), c(2)])
}

/// Which of the Detail control's three cells its accent pill stands on.
fn detail_pill(app: &ui::MainWindow) -> usize {
    let (r, _) = detail_cells(app);
    let pill = E::find_by_element_id(app, "Seg::pill").find(|p| inside(r, p)).expect("the Detail control's pill");
    let segw = (r.2 - 3.0) / 3.0;
    let x = rect(&pill).0 - r.0;
    let i = ((x - 3.0) / segw).round();
    assert!((x - (i * segw + 3.0)).abs() < 0.5, "the pill stands on a cell, not at {x}");
    i as usize
}

fn shown(app: &ui::MainWindow, text: &str) -> usize {
    E::find_by_accessible_label(app, text).count()
}

/// (1) A PERSON OPENS THE BROWSE-SPEED PANEL: the switch row "Ultrafast" stands between the speed slider and "When
/// zoomed", and its small text is the row's hover (13 December 2026; before, a paragraph under the row), whether the
/// switch is on or off. A click turns Ultrafast on, a second click off, and the Faster/Sharper choice is what it was
/// all along.
///
/// FALSIFIER: the base (no row: "the switch row is mounted"); the row's `tip` given only `if root.ultrafast` (the off
/// half reddens); the row's `toggled` writing `quality-super` (the choice assert reddens).
#[test]
fn the_speed_panel_has_the_ultrafast_switch_between_the_slider_and_when_zoomed() {
    let app = boot(1200.0, 900.0);
    for choice in [0, 1] {
        app.set_quality_super(choice);
        app.set_ultrafast(false);
        open_panel(&app);
        let panel = by_id(&app, "MainWindow::spdpanel");
        let row = rect_of(&app, "MainWindow::ultrarow").expect("the switch row is mounted in the speed panel");
        let slider = E::find_by_element_type_name(&app, "CustomSeg")
            .find(|s| inside(panel, s))
            .map(|s| rect(&s))
            .expect("the speed slider");
        let zoomed = E::find_by_accessible_label(&app, "When zoomed")
            .find(|e| inside(panel, e))
            .map(|e| rect(&e))
            .expect("\"When zoomed\"");
        // Where the row's label stands against the panel's other labels (the stock row's 12 px side padding).
        let label = E::find_by_accessible_label(&app, LABEL).find(|e| inside(row, e)).map(|e| rect(&e)).expect("its label");
        eprintln!("ULTRAUI: the row's label at x {:.2}, \"When zoomed\" at x {:.2}, the slider at x {:.2}", label.0, zoomed.0, slider.0);
        for on in [false, true] {
            assert_eq!(shown(&app, LABEL), 1, "the row's label");
            assert_eq!(crate::hovertips_tests::mounted(&app, SMALL), 0, "the small text is not in the panel (switch on: {on})");
            assert!(slider.1 + slider.3 <= row.1 + 0.5, "the row is under the slider: {slider:?} {row:?}");
            assert!(row.1 + row.3 <= zoomed.1 + 0.5, "\"When zoomed\" is under the row: {row:?} {zoomed:?}");
            assert_eq!(app.get_ultrafast(), on);
            assert_eq!(knob_on(&app), on, "the switch shows the setting");
            let (x, y) = mid(row);
            hover(&app, x, y);
            assert_eq!(crate::hovertips_tests::tip(&app).0, SMALL, "the small text is the row's hover (switch on: {on})");
            click(&app, x, y);
            settle(&app);
            assert_eq!(app.get_ultrafast(), !on, "a click flips Ultrafast");
            assert_eq!(app.get_quality_super(), choice, "the Faster/Sharper choice is untouched");
            assert!(app.get_loading_open(), "the click is the row's, not the click-away's");
        }
        assert!(!app.get_ultrafast(), "two clicks: off again");
    }
}

/// (2) A PERSON PICKS IN SETTINGS → PERFORMANCE → FAST VIEW: "Detail" has three cells, Ultrafast on the left. Ultrafast
/// turns Ultrafast on and leaves the Faster/Sharper choice; Faster or Sharper turns it off and sets the choice. The cell
/// follows a flip on the panel and the panel's switch follows a pick here; the small text is there only while
/// Ultrafast is the choice.
///
/// FALSIFIER: the base (two cells: the labels' order and the picks redden); a pick of Faster/Sharper that leaves
/// Ultrafast on (the "turns it off" asserts redden); the small text mounted always (its unmount asserts redden).
#[test]
fn settings_detail_has_three_cells_that_are_one_setting_with_the_panel_switch() {
    let app = boot(1200.0, 9000.0);
    app.set_quality_super(1);
    app.set_ultrafast(false);
    open_settings(&app);
    let (r, cells) = detail_cells(&app);
    // A label is found by the control's row (a label wider than its cell reaches past the control's edge in English).
    let x_of = |t: &str| {
        E::find_by_accessible_label(&app, t)
            .find(|e| rect(e).1 >= r.1 && rect(e).1 < r.1 + r.3)
            .map(|e| rect(&e).0)
            .unwrap_or_else(|| panic!("\"{t}\" inside the Detail control"))
    };
    assert!(x_of(LABEL) < x_of("Faster") && x_of("Faster") < x_of("Sharper"), "Ultrafast | Faster | Sharper");
    assert_eq!(detail_pill(&app), 2, "Sharper preview, the default, is chosen");
    assert_eq!(rect_of(&app, "MainWindow::ultradetailnote"), None, "no small text while Faster/Sharper is the choice");

    // Each pick, from each state.
    let pick = |i: usize| {
        click(&app, cells[i].0, cells[i].1);
        settle(&app);
    };
    pick(0);
    assert!(app.get_ultrafast(), "Ultrafast turns it on");
    assert_eq!(app.get_quality_super(), 1, "…and leaves the choice");
    assert_eq!(detail_pill(&app), 0);
    let note = rect_of(&app, "MainWindow::ultradetailnote").expect("the small text while Ultrafast is the choice");
    assert!(note.1 > r.1 + r.3 - 0.5, "under the row");
    assert_eq!(shown(&app, SMALL), 1, "its words");
    pick(1);
    assert!(!app.get_ultrafast(), "Faster preview turns Ultrafast off");
    assert_eq!(app.get_quality_super(), 0, "…and is the choice");
    assert_eq!(detail_pill(&app), 1);
    assert_eq!(rect_of(&app, "MainWindow::ultradetailnote"), None, "the small text goes");
    pick(0);
    assert!(app.get_ultrafast());
    assert_eq!(app.get_quality_super(), 0, "Ultrafast keeps the Faster choice under it");
    pick(2);
    assert!(!app.get_ultrafast(), "Sharper preview turns Ultrafast off");
    assert_eq!(app.get_quality_super(), 1);
    assert_eq!(detail_pill(&app), 2);

    // The panel's flip, seen in Settings; and back: turning the switch off brings back the choice from before.
    open_panel(&app);
    let (x, y) = mid(by_id(&app, "MainWindow::ultrarow"));
    click(&app, x, y);
    open_settings(&app);
    assert_eq!(detail_pill(&app), 0, "the cell follows the panel's switch");
    assert!(rect_of(&app, "MainWindow::ultradetailnote").is_some());
    open_panel(&app);
    let (x, y) = mid(by_id(&app, "MainWindow::ultrarow"));
    click(&app, x, y);
    open_settings(&app);
    assert_eq!(detail_pill(&app), 2, "switched off on the panel: Sharper preview, as before");

    // A pick in Settings, seen on the panel.
    let (_, cells) = detail_cells(&app);
    click(&app, cells[0].0, cells[0].1);
    open_panel(&app);
    assert!(knob_on(&app), "the panel's switch follows the Ultrafast cell");
    open_settings(&app);
    let (_, cells) = detail_cells(&app);
    click(&app, cells[1].0, cells[1].1);
    open_panel(&app);
    assert!(!knob_on(&app), "…and a Faster preview pick");
}

/// The window's benchmark callbacks wired by the app's own wiring (`browse_limits::wire_benchmarks`, as `main` calls it),
/// on fresh channels and cells: nothing runs until a callback is invoked, and the rows here invoke only Apply's.
fn wire_the_benchmarks(app: &ui::MainWindow) {
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};
    let state = crate::browse_limits::State::new(crate::browse_limits::Adaptation::new(0));
    let shots = Arc::new(Mutex::new(crate::identity::LiveList::new(
        Arc::new(Vec::new()),
        Arc::new(crate::identity::ShotIndex::default()),
    )));
    let (bench_tx, _) = std::sync::mpsc::channel();
    let (posture_tx, _) = std::sync::mpsc::channel();
    let (upload_tx, _) = std::sync::mpsc::sync_channel(1);
    crate::browse_limits::wire_benchmarks(
        app,
        &state,
        &shots,
        &bench_tx,
        &posture_tx,
        &Arc::new(AtomicBool::new(false)),
        &Arc::new(AtomicBool::new(false)),
        &upload_tx,
        &std::rc::Rc::new(std::cell::Cell::new(0)),
        &std::rc::Rc::new(std::cell::Cell::new(0)),
        1,
        1,
        false,
    );
}

/// A press on the recommendation card's "Apply" in Settings, as a hand does it: a click at its middle (a disabled button
/// does nothing with it).
fn press_apply(app: &ui::MainWindow) {
    let buttons: Vec<E> = E::find_by_element_id(app, "BenchRecCard::apply-btn").filter(|b| rect(b).2 > 0.0).collect();
    assert_eq!(buttons.len(), 1, "one Apply button (Settings' card)");
    let (x, y) = mid(rect(&buttons[0]));
    click(app, x, y);
    settle(app);
}

/// (3) WITH ULTRAFAST ON, THE LINES THAT WOULD BE UNTRUE ARE NOT SHOWN, AND APPLY TURNS IT OFF (two rows, so that a
/// fault of each half shows on its own).
///
/// - Eco: "Eco is using Faster preview right now — your setting is kept." is absent from Fast View and from the mode
///   row's status line, because Eco changes nothing while Ultrafast browses.
/// - The speed slider's frost (the speeds the benchmark could not sustain) is absent: the benchmark has no figure for
///   the camera's preview.
/// - (the next row) The recommendation card does not say "Applied" (what is in force is not the recommendation), and
///   its "Apply" turns Ultrafast off and applies its pick.
///
/// FALSIFIER: the base: the Eco helper at the base's behaviour (the Faster/Sharper choice alone) keeps the line; the
/// frost stays. Codex review 207: the mode row's memo key without `eco_moves && limits.quiet`
/// (`browse_limits::publish_mode_sentences`): "a flip of Ultrafast alone" (`checks207-red1`); the Fast View note given
/// `app.get_quality_super() != 0` in place of `eco_moves`: "the tick's Fast View note is empty" (`checks207-red2`).
#[test]
fn with_ultrafast_on_the_eco_line_and_the_frost_are_absent() {
    use crate::support::{efficiency_sampling_sentence, eco_moves_preview, mode_note, EfficiencyLimits};
    let eco_line = "Eco is using Faster preview right now — your setting is kept.";
    let engaged = EfficiencyLimits::test_ceiling(12.0);
    // ── The Eco line, at its producer: the control (Sharper chosen, Ultrafast off) says it, Ultrafast on does not.
    assert_eq!(efficiency_sampling_sentence(engaged, eco_moves_preview(true, false)), eco_line, "CONTROL");
    assert_eq!(efficiency_sampling_sentence(engaged, eco_moves_preview(true, true)), "", "Ultrafast on: no Eco line");
    assert_eq!(efficiency_sampling_sentence(engaged, eco_moves_preview(false, false)), "", "Faster chosen: none, as before");
    let note = |moves: bool| {
        mode_note(
            crate::support::MODE_POWER_SAVER,
            true,
            crate::support::ModeInEffect { mode: crate::support::MODE_POWER_SAVER, reason: crate::support::ModeReason::Chosen },
            crate::support::PowerSnapshot { source: crate::support::PowerSource::Dc, saver: false },
            None,
            false,
            false,
            engaged,
            30.0,
            moves,
        )
    };
    assert!(note(eco_moves_preview(true, false)).contains(eco_line), "CONTROL: the mode row's line says it");
    assert!(!note(eco_moves_preview(true, true)).contains(eco_line), "Ultrafast on: the mode row's line does not");
    // …and in the window, as the tick writes both (`browse_limits::publish_mode_sentences`, run by `frame_verdict` with
    // the mode row's own memo): Eco in effect with Sharper preview chosen, then the person turns Ultrafast on with the
    // panel's switch and nothing else changes, and the tick runs again.
    let app = boot(1200.0, 9000.0);
    app.set_quality_super(1);
    app.set_ultrafast(false);
    let seen = std::cell::Cell::new(None);
    let eco = crate::support::ModeInEffect { mode: crate::support::MODE_POWER_SAVER, reason: crate::support::ModeReason::Chosen };
    let battery = crate::support::PowerSnapshot { source: crate::support::PowerSource::Dc, saver: false };
    let tick = |a: &ui::MainWindow| {
        crate::browse_limits::publish_mode_sentences(a, &seen, eco, crate::support::MODE_POWER_SAVER, false, battery, engaged);
    };
    tick(&app);
    assert!(app.get_mode_note().contains(eco_line), "CONTROL: the tick's mode row line says it: {:?}", app.get_mode_note());
    assert_eq!(app.get_fastview_eff_note(), eco_line, "CONTROL: the tick's Fast View note says it");
    open_settings(&app);
    assert!(rect_of(&app, "MainWindow::fvnote").is_some(), "CONTROL: the card shows the Eco line");
    open_panel(&app);
    let (x, y) = mid(by_id(&app, "MainWindow::ultrarow"));
    click(&app, x, y);
    assert!(app.get_ultrafast(), "the switch turned Ultrafast on");
    tick(&app);
    assert!(
        !app.get_mode_note().contains(eco_line),
        "a flip of Ultrafast alone: the tick's mode row line no longer says it: {:?}",
        app.get_mode_note()
    );
    assert_eq!(app.get_fastview_eff_note(), "", "Ultrafast on: the tick's Fast View note is empty");
    open_settings(&app);
    assert_eq!(rect_of(&app, "MainWindow::fvnote"), None, "no Eco line on the card");

    // ── The slider's frost.
    let app = boot(1200.0, 900.0);
    app.set_benchmarked(true);
    app.set_bench_sub_fps(40);
    app.set_bench_super_fps(25);
    app.set_quality_super(1);
    app.set_ultrafast(false);
    open_panel(&app);
    let frost = |a: &ui::MainWindow| E::find_by_element_id(a, "CustomSeg::frostveil").count();
    assert_eq!(frost(&app), 1, "CONTROL: a benchmark under the scale's top frosts the speeds above it");
    app.set_ultrafast(true);
    settle(&app);
    assert_eq!(frost(&app), 0, "Ultrafast on: no frost");
    app.set_ultrafast(false);
    settle(&app);
    assert_eq!(frost(&app), 1, "off again: the frost is back");
}

/// (3, its second half) WITH ULTRAFAST ON THE RECOMMENDATION CARD DOES NOT SAY "Applied", AND ITS "Apply" TURNS ULTRAFAST
/// OFF: the card's own button in Settings, wired as the app wires it (`browse_limits::wire_benchmarks`), pressed while the
/// recommendation is the remembered speed and Faster/Sharper choice (it keeps the pair) and while it is not (it applies
/// its pick).
///
/// FALSIFIER: the base: "Applied" stays; Apply leaves Ultrafast on. Codex review 207: the card's button
/// `enabled: root.rec-text != "" && root.applied;`: "Apply on the remembered pair turns Ultrafast off" (`checks207-red2`);
/// `app.on_apply_bench_rec` taken out of `wire_benchmarks`: "Apply on the remembered pair turns Ultrafast off"
/// (`checks207-red3`).
#[test]
fn with_ultrafast_on_applied_is_absent_and_apply_turns_it_off() {
    let app = boot(1200.0, 9000.0);
    wire_the_benchmarks(&app);
    app.set_benchmarked(true);
    app.set_bench_sub_fps(104);
    app.set_bench_super_fps(69);
    app.set_bench_w(8216);
    crate::support::publish_bench_rec(&app, 104, 69, 8216, 3840);
    app.set_scrub_fps(app.get_bench_rec_fps());
    app.set_quality_super(if app.get_bench_rec_super() { 1 } else { 0 });
    app.set_ultrafast(false);
    open_settings(&app);
    assert!(app.get_bench_rec_applied(), "CONTROL: the live pair is the recommendation");
    assert_eq!(shown(&app, "Applied"), 1, "CONTROL: the card says so");
    app.set_ultrafast(true);
    settle(&app);
    assert!(!app.get_bench_rec_applied(), "Ultrafast on: the recommendation is not what is in force");
    assert_eq!(shown(&app, "Applied"), 0, "…and the card does not say Applied");
    // The recommendation is the remembered speed and Faster/Sharper choice, and Ultrafast is on: the button is usable,
    // and its click turns Ultrafast off and keeps the pair.
    let (fps, choice) = (app.get_scrub_fps(), app.get_quality_super());
    press_apply(&app);
    assert!(!app.get_ultrafast(), "Apply on the remembered pair turns Ultrafast off");
    assert!((app.get_scrub_fps() - fps).abs() < 0.01 && app.get_quality_super() == choice, "…and keeps the pair");
    assert!(app.get_bench_rec_applied(), "…and then it is applied");
    // Both settings away from the recommendation, Ultrafast on again: Apply applies its pick.
    app.set_scrub_fps(60.0);
    app.set_quality_super(if app.get_bench_rec_super() { 0 } else { 1 });
    app.set_ultrafast(true);
    settle(&app);
    press_apply(&app);
    assert!(!app.get_ultrafast(), "Apply turns Ultrafast off");
    assert_eq!(app.get_quality_super(), if app.get_bench_rec_super() { 1 } else { 0 }, "…and applies its preview pick");
    assert!((app.get_scrub_fps() - app.get_bench_rec_fps()).abs() < 0.01, "…and its speed");
    assert!(app.get_bench_rec_applied(), "…and then it is applied");
}

/// (4) A PERSON FLIPS THE SWITCH AND STARTS FALCON AGAIN: the flip is saved (from the property, as the Faster/Sharper
/// choice is) and restored, on the panel and in Settings.
///
/// FALSIFIER: the base (no switch to click: "the switch row is mounted"). That the start calls the restore is
/// `source_rules_tests::ultrafast_wiring::the_start_restores_ultrafast_from_the_settings_it_loaded` (the start is
/// `main()`). The periodic save's own decision (`settings_quit::step_persistence`) is not run here: its save writes the
/// settings file of the machine's own profile (`QUESTION-CHECKS207.md`, 7 December 2026).
#[test]
fn a_flip_of_the_switch_is_saved_and_restored() {
    use std::collections::{BTreeMap, HashMap};
    let snapshot = |a: &ui::MainWindow| {
        let s = crate::support::build_settings(
            a, true, true, &HashMap::new(), "", "", &[], &[], "name.asc", &[], &[], &BTreeMap::new(), false,
            crate::support::INFO_VIEW_STANDARD,
        );
        serde_json::from_str::<crate::support::Settings>(&serde_json::to_string_pretty(&s).unwrap()).unwrap()
    };
    let app = boot(1200.0, 9000.0);
    app.set_quality_super(0);
    open_panel(&app);
    let row = rect_of(&app, "MainWindow::ultrarow").expect("the switch row is mounted");
    click(&app, mid(row).0, mid(row).1);
    let saved = snapshot(&app);
    assert!(saved.ultrafast, "the flip is in the saved settings");
    assert!(!saved.quality_super, "…beside the Faster choice");
    // A new start: the window reads the file.
    let again = boot(1200.0, 9000.0);
    crate::support::apply_preview_settings(&again, &saved);
    open_panel(&again);
    assert!(knob_on(&again), "the switch is on after a restart");
    open_settings(&again);
    assert_eq!(detail_pill(&again), 0, "…and Settings shows Ultrafast");
    // Off again, saved, restored with the choice from before.
    open_panel(&again);
    let row = by_id(&again, "MainWindow::ultrarow");
    click(&again, mid(row).0, mid(row).1);
    let saved = snapshot(&again);
    assert!(!saved.ultrafast && !saved.quality_super, "off, with the Faster choice");
    let third = boot(1200.0, 9000.0);
    third.set_ultrafast(true);
    crate::support::apply_preview_settings(&third, &saved);
    open_settings(&third);
    assert_eq!(detail_pill(&third), 1, "Faster preview after the restart");
}

/// (5) IN CHINESE: the pack has both strings, the panel's row fits the panel and its hover reads the small text in the
/// language, wrapped inside the window, and the three cells' labels each fit their cell (Seg centres a label over its
/// cell and does not shorten it).
///
/// FALSIFIER: the base (no entries: the pack asserts redden; no row: "the switch row"). Codex review 207: the
/// Settings note's sentence as a plain string, not `@tr`: "the small text under Detail reads in the language"
/// (`checks207-red1`).
#[test]
fn the_chinese_pack_has_both_strings_and_the_row_and_the_three_cells_fit() {
    let pack: serde_json::Value =
        serde_json::from_str(include_str!("../translations/zh-CN.json")).expect("the zh-CN pack parses");
    assert_eq!(pack.get(LABEL).and_then(|v| v.as_str()), Some(LABEL_ZH), "the label");
    assert_eq!(pack.get(SMALL).and_then(|v| v.as_str()), Some(SMALL_ZH), "the small text");
    for (lang, label, small) in [("en", LABEL, SMALL), ("zh-CN", LABEL_ZH, SMALL_ZH)] {
        let app = boot(1200.0, 9000.0);
        slint::select_bundled_translation(lang).expect("the language is bundled");
        // The panel: the label left of the switch, the small text inside the panel.
        open_panel(&app);
        let panel = by_id(&app, "MainWindow::spdpanel");
        let row = rect_of(&app, "MainWindow::ultrarow").expect("the switch row");
        let l = E::find_by_accessible_label(&app, label).find(|e| inside(row, e)).map(|e| rect(&e)).expect("its label");
        let track = E::find_by_element_type_name(&app, "ToggleTrack").find(|t| inside(row, t)).map(|t| rect(&t)).unwrap();
        assert!(l.0 + l.2 <= track.0, "[{lang}] the label stands clear of the switch: {l:?} {track:?}");
        assert!(row.0 >= panel.0 && row.0 + row.2 <= panel.0 + panel.2, "[{lang}] the row inside the panel");
        hover(&app, mid(row).0, mid(row).1);
        assert_eq!(crate::hovertips_tests::tip(&app).0, small, "[{lang}] the row's hover reads the small text");
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(800));
        flush();
        assert!(app.get_tip_w() <= 232.01 && app.get_tip_x() >= 0.0 && app.get_tip_x() + app.get_tip_w() <= 1200.0, "[{lang}] the hover wraps inside the window");
        settle(&app);
        // Settings: each label inside its own cell.
        app.set_quality_super(1);
        app.set_ultrafast(true);
        open_settings(&app);
        let (r, _) = detail_cells(&app);
        let pill = E::find_by_element_id(&app, "Seg::pill").find(|p| inside(r, p)).map(|p| rect(&p)).unwrap();
        let cell = pill.2;
        for t in [label.to_string(), crate_tr(lang, "Faster"), crate_tr(lang, "Sharper")] {
            let w = E::find_by_accessible_label(&app, &t)
                .find(|e| inside(r, e) || rect(e).1 >= r.1 && rect(e).1 < r.1 + r.3)
                .map(|e| rect(&e).2)
                .unwrap_or_else(|| panic!("[{lang}] \"{t}\" in the Detail control"));
            eprintln!("[{lang}] \"{t}\": {w:.2} px in a {cell:.2} px cell");
            if lang == "zh-CN" {
                assert!(w <= cell, "[{lang}] \"{t}\" measures {w:.2} px in a {cell:.2} px cell");
            }
        }
        let n = rect_of(&app, "MainWindow::ultradetailnote").expect("the small text under Detail");
        assert!(n.0 >= r.0 - 60.0 && n.0 + n.2 <= r.0 + r.2 + 0.5, "[{lang}] the small text wraps inside the card");
        let words = E::find_by_element_id(&app, "MainWindow::ultradetailnote").next().and_then(|e| e.accessible_label());
        assert_eq!(words.as_deref(), Some(small), "[{lang}] the small text under Detail reads in the language");
    }
    let _ = slint::select_bundled_translation("en");
}

/// The Detail control's three cells (the Seg's tiling: 3 px edges and gaps; each label centres on its cell).
fn detail_cell_rects(app: &ui::MainWindow) -> [R; 3] {
    let r = by_id(app, "MainWindow::detailseg");
    let segw = (r.2 - 3.0) / 3.0;
    std::array::from_fn(|i| (r.0 + i as f32 * segw + 3.0, r.1, segw - 3.0, r.3))
}

/// Where the words `t` stand in the Detail control's row (None when no text of exactly these words stands there).
fn word_in_detail(app: &ui::MainWindow, t: &str) -> Option<R> {
    let r = by_id(app, "MainWindow::detailseg");
    E::find_by_accessible_label(app, t).map(|e| rect(&e)).find(|w| w.1 >= r.1 - 0.5 && w.1 + w.3 <= r.1 + r.3 + 0.5)
}

/// What is painted exactly at `at` (window px), as a render reads it: each rectangle there that paints (a fill that is
/// not fully transparent), as (fill, corner radius, border width).
fn fills_at(app: &ui::MainWindow, at: R) -> Vec<(slint::Color, f32, f32)> {
    crate::test_rig::frame(app);
    painted_at(app, at)
}

/// [`fills_at`] in the frame as it stands, with nothing run first: what this frame's render reads there.
fn painted_at(app: &ui::MainWindow, at: R) -> Vec<(slint::Color, f32, f32)> {
    use i_slint_core::item_tree::ItemRc;
    use i_slint_core::items::{BasicBorderRectangle, BorderRectangle, Rectangle};
    fn walk(item: &ItemRc, at: R, out: &mut Vec<(slint::Color, f32, f32)>) {
        let g = item.geometry();
        let p = item.map_to_window(g.origin);
        let near = |a: f32, b: f32| (a - b).abs() < 0.51;
        if near(p.x, at.0) && near(p.y, at.1) && near(g.width(), at.2) && near(g.height(), at.3) {
            let seen = if let Some(x) = item.downcast::<Rectangle>() {
                Some((x.as_pin_ref().background().color(), 0.0, 0.0))
            } else if let Some(x) = item.downcast::<BasicBorderRectangle>() {
                let x = x.as_pin_ref();
                Some((x.background().color(), x.border_radius().get(), x.border_width().get()))
            } else if let Some(x) = item.downcast::<BorderRectangle>() {
                let x = x.as_pin_ref();
                Some((x.background().color(), x.border_radius().get(), x.border_width().get()))
            } else {
                None
            };
            out.extend(seen.filter(|s| s.0.alpha() > 0));
        }
        let mut c = item.first_child();
        while let Some(ch) = c {
            walk(&ch, at, out);
            c = ch.next_sibling();
        }
    }
    let root = i_slint_core::window::WindowInner::from_pub(app.window()).window_item_rc().expect("the window's root item");
    let mut out = Vec::new();
    walk(&root, at, &mut out);
    out
}

/// THE REFERENCE (the owner's second picture: Settings → Performance, "GPU JPEG decode (nvJPEG)", a switch row in its
/// rounded block): the block's rectangle, the label's and the switch's. In a window that shows the whole sheet.
fn reference_row(app: &ui::MainWindow) -> (R, R, R) {
    open_settings(app);
    let (block, label) = reference_block(app);
    let within = |t: &R| t.0 >= block.0 && t.0 + t.2 <= block.0 + block.2 && t.1 >= block.1 && t.1 + t.3 <= block.1 + block.3;
    let track = E::find_by_element_type_name(app, "ToggleTrack").map(|e| rect(&e)).find(within).expect("its switch");
    (block, label, track)
}

/// The reference's block and its label where they stand now (Settings open).
fn reference_block(app: &ui::MainWindow) -> (R, R) {
    let label = E::find_by_accessible_label(app, "GPU JPEG decode (nvJPEG)").next().map(|e| rect(&e)).expect("the reference's label");
    let holds = |b: R| b.0 <= label.0 && b.0 + b.2 >= label.0 + label.2 && b.1 <= label.1 && b.1 + b.3 >= label.1 + label.3;
    let block = E::find_by_element_type_name(app, "SettingsGroup")
        .map(|e| rect(&e))
        .filter(|b| holds(*b))
        .min_by(|a, b| (a.2 * a.3).total_cmp(&(b.2 * b.3)))
        .expect("the reference's block");
    (block, label)
}

/// The panel's switch row, its label, its switch and the speed slider.
fn panel_row(app: &ui::MainWindow, label: &str) -> (R, R, R, R) {
    open_panel(app);
    let panel = by_id(app, "MainWindow::spdpanel");
    let row = by_id(app, "MainWindow::ultrarow");
    let l = E::find_by_accessible_label(app, label).find(|e| inside(row, e)).map(|e| rect(&e)).expect("the row's label");
    let track = E::find_by_element_type_name(app, "ToggleTrack").find(|t| inside(row, t)).map(|t| rect(&t)).expect("its switch");
    let slider = E::find_by_element_type_name(app, "CustomSeg").find(|s| inside(panel, s)).map(|s| rect(&s)).expect("the speed slider");
    (row, l, track, slider)
}

/// This frame's glass as the app plans it (the scene, the tiles, every surface's slot and `BigGlass` flag), and the big
/// panels' blocks Rust hands the glass (`glass_trial::big_blocks`).
fn planned_blocks(app: &ui::MainWindow) -> Vec<crate::glass_backdrop::BigBlocks> {
    let blocks = before_rendering(app).1;
    flush();
    blocks
}

/// One frame's glass, in the window's order: Slint's start of the frame (every `if` and `for` made, the reports pushed),
/// then `BeforeRendering` as the app runs it (`glass_trial`'s `frame_backdrop`: this frame's surfaces planned, the slots
/// and the `BigGlass` flags written, the big panels' blocks handed on), with nothing run after it before the render
/// reads the window. The tiles and the blocks.
fn before_rendering(app: &ui::MainWindow) -> (Vec<crate::glass_backdrop::Tile>, Vec<crate::glass_backdrop::BigBlocks>) {
    use crate::{glass_backdrop, glass_trial};
    crate::test_rig::frame(app);
    let d = glass_trial::d_scene(app);
    let m = glass_trial::materials_for(&glass_trial::TrialValues::default(), 1.0, falcon_gpu::glass::GLASS_TINT);
    let tiles = glass_backdrop::plan(&d, 1.0, &m, (4096, 4096)).expect("fits");
    glass_trial::set_d_slots(app, &tiles, &d);
    let blocks = glass_trial::big_blocks(app, &tiles);
    (tiles, blocks)
}

/// (6) THE OWNER'S ANSWER 1 ("B": "Three cells with shorter English words: Detail [ Ultrafast | Faster | Sharper ]"): in
/// English the Detail cells read "Ultrafast", "Faster", "Sharper", each word inside its own cell; in Chinese "超快",
/// "更快预览", "更清晰预览", each inside its cell. Outside the control the choice keeps its name: the Eco line still says
/// "Faster preview", and the Chinese pack still translates it and the benchmark's readout ("Faster preview …, Sharper
/// preview …").
///
/// FALSIFIER: the head before the answer (`3e7429d6`): "\"Faster\" in the Detail control" ("Faster preview" stands
/// there); the choice renamed everywhere ("Faster preview" to "Faster" in the Eco line): "the Eco line keeps the name".
#[test]
fn the_detail_cells_read_ultrafast_faster_sharper_and_each_word_fits_its_cell() {
    for (lang, words) in [("en", [LABEL, "Faster", "Sharper"]), ("zh-CN", [LABEL_ZH, "更快预览", "更清晰预览"])] {
        let app = boot(1200.0, 9000.0);
        slint::select_bundled_translation(lang).expect("the language is bundled");
        app.set_quality_super(1);
        app.set_ultrafast(false);
        open_settings(&app);
        let cells = detail_cell_rects(&app);
        for (i, w) in words.iter().enumerate() {
            let at = word_in_detail(&app, w).unwrap_or_else(|| panic!("[{lang}] \"{w}\" in the Detail control"));
            let c = cells[i];
            eprintln!("ULTRAFIX [{lang}] \"{w}\": {:.2} px at x {:.2} in cell {i} at x {:.2}, {:.2} px", at.2, at.0, c.0, c.2);
            assert!(at.0 >= c.0 - 0.5 && at.0 + at.2 <= c.0 + c.2 + 0.5, "[{lang}] \"{w}\" inside cell {i}: {at:?} in {c:?}");
        }
        for old in ["Faster preview", "Sharper preview"] {
            assert_eq!(word_in_detail(&app, old), None, "[{lang}] \"{old}\" is no cell's words any more");
        }
    }
    let _ = slint::select_bundled_translation("en");
    // Outside the control: the choice is still called "Faster preview" / "Sharper preview".
    use crate::support::{eco_moves_preview, efficiency_sampling_sentence, EfficiencyLimits};
    let eco = efficiency_sampling_sentence(EfficiencyLimits::test_ceiling(12.0), eco_moves_preview(true, false));
    assert_eq!(eco, "Eco is using Faster preview right now — your setting is kept.", "the Eco line keeps the name");
    let pack: serde_json::Value = serde_json::from_str(include_str!("../translations/zh-CN.json")).expect("the zh-CN pack parses");
    for key in [
        "Eco is using Faster preview right now — your setting is kept.",
        "Faster preview {sub_res}: {sub_fps}, Sharper preview {super_res}: {super_fps}, Full {full_res}: {full_fps} fps (browse-sustained)",
    ] {
        assert!(pack.get(key).is_some(), "the Chinese pack still translates \"{key}\"");
    }
}

/// (7) THE OWNER'S ANSWER 2 ("the toggle should have the same rounded rectangle block under it like other settings
/// entries"): the Ultrafast switch row on the browse-speed panel stands in its block, as the reference (Settings →
/// Performance, "GPU JPEG decode (nvJPEG)") stands in its own. In legacy blur the row paints the block's fill, corner
/// and border exactly as the reference's block does; on the big panels' glass the row paints nothing of its own and
/// the glass draws its block at the row (its slot handed to `big_blocks` with the panel's surface), with the reference's
/// corner. The block's left and right edges are the speed slider's; the label and the switch stand inset in it as the
/// reference's do in its block. (The small text that stood under the block is the row's hover since 13 December 2026.)
///
/// The panel's glass picture, in which the glass draws the block, is shown 1:1 on the panel's tile, on every platform;
/// that the glass's frame step hands the blocks on is `source_rules_tests::ultrafast_wiring::each_frame_hands_the_big_panels_blocks_to_the_glass`.
///
/// FALSIFIER: the head before the answer (`3e7429d6`, the row flat on the panel): "legacy blur: the row paints the
/// reference's block"; the row's `blk` left out: "the glass draws the row's block". Codex review 207: the panel's glass
/// picture at `opacity: 0;`: "the panel's glass picture is shown" (`checks207-red1`); the picture taken out: "the
/// panel's glass picture is mounted" (`checks207-red2`).
#[test]
fn the_panels_ultrafast_switch_stands_in_its_block_as_a_settings_switch_does() {
    // Legacy blur.
    let app = boot(1200.0, 900.0);
    let (row, label, track, slider) = panel_row(&app, LABEL);
    let reference = boot(1200.0, 9000.0);
    let (block, ref_label, ref_track) = reference_row(&reference);
    let theme = app.global::<ui::Theme>();
    let want = fills_at(&reference, block);
    assert_eq!(want.len(), 1, "the reference's block paints one rectangle: {want:?}");
    assert_eq!(want[0].0, theme.get_block(), "the reference's block is the block fill");
    assert_eq!(fills_at(&app, row), want, "legacy blur: the row paints the reference's block (fill, corner, border)");
    let near = |a: f32, b: f32| (a - b).abs() < 0.51;
    assert!(near(row.0, slider.0) && near(row.0 + row.2, slider.0 + slider.2), "the block's edges are the slider's: {row:?} {slider:?}");
    assert!(near(label.0 - row.0, ref_label.0 - block.0), "the label's inset: {:.2} here, {:.2} in the reference", label.0 - row.0, ref_label.0 - block.0);
    assert!(near(row.0 + row.2 - track.0 - track.2, block.0 + block.2 - ref_track.0 - ref_track.2), "the switch's inset from the block's right edge");
    for on in [false, true] {
        app.set_ultrafast(on);
        settle(&app);
        assert_eq!(fills_at(&app, row), want, "on and off alike (switch on: {on})");
    }

    // The big panels' glass.
    for (on, glass_reference) in [(false, true), (true, false)] {
        let app = boot(1200.0, 900.0);
        crate::glass_trial::init_big_glass(&app);
        app.set_empty_state(false);
        app.set_glass_on(true);
        app.set_glass_under(2);
        app.set_ultrafast(on);
        let (row, ..) = panel_row(&app, LABEL);
        let (tiles, blocks) = before_rendering(&app);
        flush();
        // The reference on the glass: Settings with the same look. 1800 px: the sheet shows Performance (the element
        // finder skips what its Flickable clips), and its glass fits the planned canvas.
        let set = glass_reference.then(|| {
            let set = boot(1200.0, 1800.0);
            crate::glass_trial::init_big_glass(&set);
            set.set_empty_state(false);
            set.set_glass_on(true);
            set.set_glass_under(2);
            let (block, ..) = reference_row(&set);
            (set, block)
        });
        let own = fills_at(&app, row);
        assert!(own.is_empty(), "on the glass the row paints nothing of its own (switch on: {on}): {own:?}");
        // The panel's glass picture, the one the block is drawn in, is shown: at the popup's opacity (whole at rest)
        // and 1:1 on the panel's tile.
        let tile = tiles.iter().find(|t| t.surf == crate::glass_backdrop::Surface::Speed).expect("the panel's glass is planned");
        let ((x, y, w, h), o) = crate::glass_wire_tests::image_of(&app, "MainWindow::glassspd").expect("the panel's glass picture is mounted");
        assert_eq!(o, 1.0, "the panel's glass picture is shown (switch on: {on})");
        assert!(
            near(x, tile.org[0] as f32) && near(y, tile.org[1] as f32) && near(w, tile.canvas[2] as f32) && near(h, tile.canvas[3] as f32),
            "the panel's glass picture stands 1:1 on its tile: {:?} {tile:?}",
            (x, y, w, h)
        );
        let speed = blocks.iter().find(|b| b.surf == crate::glass_backdrop::Surface::Speed).expect("the glass draws the row's block: the panel's blocks are handed on");
        let r = [row.0, row.1, row.2, row.3];
        assert!(speed.rects.iter().any(|b| b.iter().zip(r).all(|(a, b)| near(*a, b))), "the glass draws the row's block at the row: {:?} {r:?}", speed.rects);
        if let Some((set, block)) = &set {
            let set_blocks = planned_blocks(set);
            let settings = set_blocks.iter().find(|b| b.surf == crate::glass_backdrop::Surface::Settings).expect("Settings' blocks");
            let b = [block.0, block.1, block.2, block.3];
            assert!(settings.rects.iter().any(|x| x.iter().zip(b).all(|(p, q)| near(*p, q))), "the reference's block is drawn by the glass");
            assert!(fills_at(set, *block).is_empty(), "…and paints nothing of its own");
            assert_eq!(speed.radius, settings.radius, "the row's block has the reference's corner");
        }
    }
}

/// (8) THE OWNER'S ANSWER 3 ("fine", to "超快" for Ultrafast): the Chinese pack gives "超快" for Ultrafast and keeps "极速"
/// for Turbo; in Chinese the panel's switch reads "超快", and Settings' Mode control still reads "极速" for Turbo.
///
/// FALSIFIER: the head before the answer (`3e7429d6`, "Ultrafast": "极速"): "Ultrafast is 超快".
#[test]
fn the_chinese_for_ultrafast_is_chao_kuai_and_turbo_keeps_ji_su() {
    let pack: serde_json::Value = serde_json::from_str(include_str!("../translations/zh-CN.json")).expect("the zh-CN pack parses");
    assert_eq!(pack.get(LABEL).and_then(|v| v.as_str()), Some("超快"), "Ultrafast is 超快");
    assert_eq!(pack.get("Turbo").and_then(|v| v.as_str()), Some("极速"), "Turbo keeps 极速");
    let app = boot(1200.0, 9000.0);
    slint::select_bundled_translation("zh-CN").expect("the language is bundled");
    let (row, ..) = panel_row(&app, "超快");
    assert!(row.2 > 0.0, "the panel's switch reads 超快");
    open_settings(&app);
    assert!(E::find_by_accessible_label(&app, "极速").count() >= 1, "Settings' Mode control reads 极速 for Turbo");
    assert_eq!(word_in_detail(&app, "极速"), None, "…and no Detail cell does");
    let _ = slint::select_bundled_translation("en");
}

/// One frame of a big panel's lone switch row on the glass, as its render reads it: whether the row paints its own fill,
/// whether the panel shows its glass (no fill of its own), whether this frame's plan holds the row's block, whether the
/// panel's glass picture (the block is drawn in it) is mounted and as visible as the panel itself (both carry the
/// panel's opening fade, so a picture left at 0 while the panel fades in is a block not drawn), and the panel's
/// rectangle.
#[derive(Debug)]
struct BlockFrame {
    fill: bool,
    glass: bool,
    held: bool,
    shown: bool,
    panel: R,
}

impl BlockFrame {
    /// Neither the row's own fill nor the glass's block, drawn, behind it.
    fn gap(&self) -> bool {
        !(self.fill || (self.glass && self.held && self.shown))
    }
}

/// One frame run as the window runs it ([`before_rendering`]), then read: the row's block (`block`), its panel (`panel`,
/// an element id), the panel's glass picture (`picture`, an element id) and the surface whose blocks the plan hands on.
fn block_frame(app: &ui::MainWindow, surf: crate::glass_backdrop::Surface, panel: &str, picture: &str, block: &dyn Fn(&ui::MainWindow) -> R) -> BlockFrame {
    let (_, blocks) = before_rendering(app);
    let b = block(app);
    let p = by_id(app, panel);
    let near = |a: f32, b: f32| (a - b).abs() < 0.51;
    let fade = E::find_by_element_id(app, panel).next().map(|e| e.computed_opacity()).expect("the panel");
    BlockFrame {
        fill: !painted_at(app, b).is_empty(),
        glass: painted_at(app, p).is_empty(),
        shown: crate::glass_wire_tests::image_of(app, picture).is_some_and(|(_, o)| (o - fade).abs() < 0.005),
        held: blocks.iter().filter(|x| x.surf == surf).any(|x| x.rects.iter().any(|r| near(r[0], b.0) && near(r[1], b.1) && near(r[2], b.2) && near(r[3], b.3))),
        panel: p,
    }
}

/// (9) THE SWITCH ROW HAS A BLOCK UNDER IT IN EVERY FRAME WHILE THE PANEL OPENS AND WHILE THE WINDOW IS RESIZED (Codex
/// review 207, question 5: the row gives up its fill on the planned tile's flag, `BigGlass.spd`, while the panel shows
/// its glass only where its rectangle fits its slot, `spdpanel.glass`; could a drawn frame fall between the two?). The
/// new glass, motion on, the frames stepped at the app's full tick rate (`support::TICK_FULL_MS`), each run as the window
/// runs it ([`before_rendering`]); for every frame the row's own fill, the panel's glass and the plan's block for the
/// row ([`BlockFrame`]). Phases: the panel opens for the first time (the frame it mounts in and the frames after it);
/// it is closed and opens again; then the window is resized step by step with it open. THE SECOND OPENING IS THE ONE
/// THAT SLIDES: Slint gives an animated value its end at its first read, and the reveal (`speed-reveal`, `set-reveal`) is
/// read only by its mounted panel, so a panel's first opening in a run stands at rest from its mount frame; the close is
/// read once more while the panel leaves (here in Slint's turn after the close, `flush`; the reveal snaps to 0), and
/// every later opening fades and slides its 8 px from there. The row asserts that the second opening moved. (In the
/// app a panel opened in another panel's place does not slide either: `panel-switch`.) The reference, recorded the same way over
/// the same phases: Settings' "GPU JPEG decode (nvJPEG)" in its block. A gap frame has neither the row's fill nor the
/// glass's block behind it: the speed panel's row has none in any phase, and neither has the reference (run of
/// 7 December 2026, log `checks207-slide`). The resize does not move or resize the speed panel (it stands at 44, 47,
/// 440 x 252 throughout since the small texts became hover texts, 13 December 2026, log `hovertips-green2`; Settings
/// grows shorter with the window).
///
/// FALSIFIER: `glass: root.big-d && spdspot.fits && root.width > 1150px;` on `spdpanel` (the panel's glass held back
/// once the window is narrower, the row's flag not): "the speed panel's row has no gap frame", 6 of the 10 resize frames
/// (`checks207-red2`). Codex review 209: `glassspd`'s opacity at 0 while the panel fades in
/// (`opacity: spdpanel.glass && root.speed-eff >= 1 ? root.speed-eff * root.blocks-tick : 0;`): the same line, in the
/// frames of the second opening (`join42-row9-red`).
#[test]
fn the_switch_row_has_a_block_under_it_in_every_frame_while_the_panel_opens_and_the_window_resizes() {
    use crate::glass_backdrop::Surface;
    const OPEN_FRAMES: usize = 16;
    const RESIZE_FRAMES: u32 = 10;
    let tick = || i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(crate::support::TICK_FULL_MS));
    // Each phase's frames: the first opening, the second opening, the resize.
    let record = |surf: Surface, panel: &str, picture: &str, open: &dyn Fn(&ui::MainWindow, bool), block: &dyn Fn(&ui::MainWindow) -> R| {
        let app = boot(1200.0, 1800.0);
        crate::glass_trial::init_big_glass(&app);
        app.set_empty_state(false);
        app.set_glass_on(true);
        app.set_glass_under(2);
        app.set_motion_ui(true);
        before_rendering(&app);
        let frames = || -> Vec<BlockFrame> {
            (0..OPEN_FRAMES)
                .map(|k| {
                    if k > 0 {
                        tick();
                    }
                    block_frame(&app, surf, panel, picture, block)
                })
                .collect()
        };
        open(&app, true);
        let opening = frames();
        // Closed, as a click away from the panel closes it: Slint's turn (the leaving panel's handlers run), the frame
        // the panel leaves in, and a tick; then opened again.
        open(&app, false);
        flush();
        before_rendering(&app);
        tick();
        open(&app, true);
        let again = frames();
        let resizing: Vec<BlockFrame> = (1..=RESIZE_FRAMES)
            .map(|k| {
                app.window().set_size(slint::LogicalSize::new(1200.0 - 12.0 * k as f32, 1800.0 - 20.0 * k as f32));
                tick();
                block_frame(&app, surf, panel, picture, block)
            })
            .collect();
        [opening, again, resizing]
    };
    let gaps = |v: &[BlockFrame]| v.iter().filter(|f| f.gap()).count();
    let tops = |v: &[BlockFrame]| v.iter().map(|f| f.panel.1).collect::<Vec<_>>();
    let speed = record(
        Surface::Speed,
        "MainWindow::spdpanel",
        "MainWindow::glassspd",
        &|a: &ui::MainWindow, on: bool| a.set_loading_open(on),
        &|a: &ui::MainWindow| by_id(a, "MainWindow::ultrarow"),
    );
    let settings = record(
        Surface::Settings,
        "MainWindow::setpanel",
        "MainWindow::glassset",
        &|a: &ui::MainWindow, on: bool| a.set_settings_open(on),
        &|a: &ui::MainWindow| reference_block(a).0,
    );
    for (name, [opening, again, resizing]) in [("the speed panel's row", &speed), ("the Settings reference", &settings)] {
        eprintln!(
            "CHECKS207 (a) {name}: first opening {} gap frames of {} (the panel's tops {:?}); second opening {} of {} (tops {:?}); resize {} of {}; the panel at {:?} before the resize, {:?} after",
            gaps(opening),
            opening.len(),
            tops(opening),
            gaps(again),
            again.len(),
            tops(again),
            gaps(resizing),
            resizing.len(),
            again.last().map(|f| f.panel),
            resizing.last().map(|f| f.panel)
        );
        // The premise of the second opening: the panel slid (it started above where it came to rest).
        let t = tops(again);
        assert!(t[0] < t[t.len() - 1] - 0.5, "the premise: {name}'s panel slides in its second opening: {t:?}");
    }
    let [opening, again, resizing] = &speed;
    assert_eq!(
        (gaps(opening), gaps(again), gaps(resizing)),
        (0, 0, 0),
        "the speed panel's row has no gap frame (the Settings reference: first opening {} of {}, second opening {} of {}, resize {} of {}): {speed:?}",
        gaps(&settings[0]),
        settings[0].len(),
        gaps(&settings[1]),
        settings[1].len(),
        gaps(&settings[2]),
        settings[2].len()
    );
    // The premise: the row stood on the glass's block once the panel had opened, each time, and after the resize.
    for f in [opening.last(), again.last(), resizing.last()].into_iter().flatten() {
        assert!(!f.fill && f.glass && f.held && f.shown, "the premise: the row on the glass's block, drawn, its own fill off: {f:?}");
    }
}

/// (10) A BLOCK THAT MOVED ASKS FOR A FRAME, ON THE SPEED PANEL AS ON EVERY BIG PANEL. The glass draws a panel's blocks
/// with the panel's own picture, and a block's push changes nothing else a render reads; so each big panel's glass
/// picture reads the pushes' count in its opacity (`blocks-tick`, main_window.slint: 1 always; the read is the point),
/// and a push makes the window draw again. The speed panel had no block until the Ultrafast row (7 December 2026). The
/// picture's opacity is read under a tracker, as a frame's render reads it; then a block of the panel pushes a moved
/// rectangle (`BigGlass.push`, as `BlockSlot` does): the tracker is dirty. The reference: Settings' picture, the same way.
///
/// FALSIFIER: `opacity: spdpanel.glass ? root.speed-eff : 0;` on `glassspd` (the head before): "the speed panel's glass
/// picture asks for a frame once a block of its panel moved" (run of 7 December 2026, log `checks207-tick-red`).
#[test]
fn a_block_that_moved_asks_the_speed_panels_glass_picture_for_a_frame() {
    use slint::Model;
    type Open = fn(&ui::MainWindow);
    let panels: [(&str, &str, std::ops::Range<usize>, Open); 2] =
        [("Settings", "MainWindow::glassset", 0..64, open_settings), ("the speed panel", "MainWindow::glassspd", 293..294, open_panel)];
    for (name, picture, slots, open) in panels {
        let app = boot(1200.0, 1800.0);
        crate::glass_trial::init_big_glass(&app);
        app.set_empty_state(false);
        app.set_glass_on(true);
        app.set_glass_under(2);
        open(&app);
        before_rendering(&app);
        flush();
        before_rendering(&app);
        flush();
        let pic = E::find_by_element_id(&app, picture).next().unwrap_or_else(|| panic!("{name}'s glass picture is mounted"));
        let tracker: std::pin::Pin<Box<i_slint_core::properties::PropertyTracker>> = Box::pin(Default::default());
        let shown = tracker.as_ref().evaluate(|| pic.computed_opacity());
        assert_eq!(shown, 1.0, "the premise: {name}'s glass picture is shown");
        assert!(!tracker.as_ref().is_dirty(), "the premise: nothing asks for a frame yet ({name})");
        let glass = app.global::<ui::BigGlass>();
        let blocks = glass.get_blocks();
        let (slot, was) = slots
            .filter_map(|i| blocks.row_data(i).map(|r| (i, r)))
            .find(|(_, r)| r.w > 0.0 && r.h > 0.0)
            .unwrap_or_else(|| panic!("the premise: a block of {name} pushed its rectangle"));
        glass.invoke_push(slot as i32, ui::GlassRect { y: was.y + 1.0, ..was });
        assert!(tracker.as_ref().is_dirty(), "{name}'s glass picture asks for a frame once a block of its panel moved");
    }
}

/// The language's word for `english` (the zh-CN pack's entry, or the English).
fn crate_tr(lang: &str, english: &str) -> String {
    if lang != "zh-CN" {
        return english.to_string();
    }
    let pack: serde_json::Value =
        serde_json::from_str(include_str!("../translations/zh-CN.json")).expect("the zh-CN pack parses");
    pack.get(english).and_then(|v| v.as_str()).unwrap_or(english).to_string()
}

//! THE REVIEW PANEL WITH A DECLARED SOURCE (the clean-up's step 1.7, part B (c), 23 November 2026). The Review panel
//! shows in the photo view and over the Library: the two views are two SOURCES of the same panel. ONE test set: each
//! behaviour is ONE function, and each row runs it for the photo view's feed and for the Library's. A feed hands the
//! window what its view's producer publishes (the photo view's `sel-*` and `count-*`, the Library's `lib-sel-*` and
//! `lib-count-*`, as the picture lanes' `Feed` and `LibFeed` do), and both views always hold a list, so a part that read
//! the other view's facts shows the other list's words. The rows find the panel's parts by their kind, their words and
//! their place (never by an id inside the panel), so the set reads the same before and after the panel became one
//! component.
//!
//! WHAT OTHER ROWS ALREADY HOLD (named, not written twice):
//! - scrolling and the window of rows, a tile keeping its element through a scroll, only a changed tile's row written
//!   again, the list shrinking under the view: the writer's one contract set,
//!   `review_rows_tests::the_writer_s_contract_holds_for_the_photo_view_s_list` and
//!   `roll_review_tests::the_writer_s_contract_holds_for_the_library_s_list`;
//! - every act of a tile (hover, clicks, stars, badges, the menu, the drag to Compare) in both views: `review_tile_tests.rs`;
//! - where the photo view's scroll lands after each named action:
//!   `review_rows_tests::the_scroll_lands_where_the_list_s_arithmetic_puts_it_after_each_named_action`.

use std::cell::RefCell;
use std::rc::Rc;

use slint::ComponentHandle;

use crate::review_rows::{Lay, Source, Window, SEL_ROW_PITCH};
use crate::test_rig::{boot, click, flush, hover, mid, rect, wheel, E, R};
use crate::ui;

/// The two sources of the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Feed {
    /// The photo view's list over the open folder.
    Photo,
    /// The Library's list over the roll.
    Library,
}

const FEEDS: [Feed; 2] = [Feed::Photo, Feed::Library];

/// What a feed publishes beside its list: the panel's chips, the Selected chip and the star numbers.
struct Counts {
    all: i32,
    selected: i32,
    reviewed: i32,
    rated: i32,
    picks: i32,
    rejects: i32,
    rotated: i32,
    digits: [i32; 6],
    landing_zero: i32,
}

/// The counts a row shows, and the other view's, which the panel must never show (every number its own, none a digit).
const SHOWN: Counts = Counts { all: 77, selected: 3, reviewed: 41, rated: 29, picks: 23, rejects: 17, rotated: 19, digits: [5, 0, 3, 0, 2, 2], landing_zero: 6 };
const HIDDEN: Counts = Counts { all: 88, selected: 7, reviewed: 61, rated: 62, picks: 63, rejects: 64, rotated: 65, digits: [0, 4, 0, 4, 0, 0], landing_zero: 0 };

impl Feed {
    fn other(self) -> Self {
        match self {
            Feed::Photo => Feed::Library,
            Feed::Library => Feed::Photo,
        }
    }
    fn source(self) -> Source {
        match self {
            Feed::Photo => Source::Folder,
            Feed::Library => Source::Library,
        }
    }
    /// What each tile's caption number of this feed's list begins with (`FilmItem.number`).
    fn mark(self) -> &'static str {
        match self {
            Feed::Photo => "P",
            Feed::Library => "L",
        }
    }
    /// This feed's view comes to the front (the Library over the photo view, or not).
    fn show(self, app: &ui::MainWindow) {
        app.set_library_view(self == Feed::Library);
    }
    /// Hands the window this feed's list of `n` photos, every row real, as its producer publishes it: the model, the
    /// list's rows and height, the first real row and no spacers. `starts` are the places that begin a folder (each
    /// starts a row): the same rows in both feeds, the first row of each folder marked for a line (the tile's
    /// `divider-before`), and for the Library the line's room and the lines themselves (`lib-sel-line-extra`,
    /// `lib-sel-lines`), as `roll_review.rs` publishes them. (The photo view's producer makes no folder runs; the marks
    /// in its rows show that the panel stands no row lower in the photo view, whatever a tile carries.)
    fn list(self, app: &ui::MainWindow, n: usize, starts: &[usize]) {
        let room = app.get_review_lib_line_room().max(0.0);
        let lay = Lay::new(n, starts, room);
        let mark = self.mark();
        let item = |p: usize, line: bool| ui::FilmItem {
            idx: p as i32,
            number: format!("{mark}{p}").into(),
            name: "Generated".into(),
            badge: "JPG".into(),
            valid: true,
            divider_before: line,
            ..Default::default()
        };
        let rows: Vec<ui::SelTileRow> = (0..lay.rows())
            .map(|r| {
                let (p, k) = lay.places(r);
                ui::SelTileRow { a: item(p, lay.line(r)), b: if k > 1 { item(p + 1, false) } else { ui::FilmItem::default() }, has_b: k > 1 }
            })
            .collect();
        let model = slint::ModelRc::new(slint::VecModel::from(rows));
        match self {
            Feed::Photo => {
                app.set_sel_rows(model);
                Source::Folder.publish_list(app, &lay);
                Source::Folder.publish_window(app, &Window::default());
            }
            Feed::Library => {
                app.set_lib_sel_rows(model);
                Source::Library.publish_list(app, &lay);
                Source::Library.publish_window(app, &Window::default());
                app.set_lib_sel_line_extra(lay.extra());
                let lines: Vec<f32> = (0..lay.rows()).filter(|&r| lay.line(r)).map(|r| lay.line_y(r)).collect();
                app.set_lib_sel_lines(slint::ModelRc::new(slint::VecModel::from(lines)));
            }
        }
    }
    /// Hands the window this feed's counts.
    fn counts(self, app: &ui::MainWindow, c: &Counts) {
        let label = crate::support::selected_chip_label(c.selected as usize);
        let digits = slint::ModelRc::new(slint::VecModel::from(c.digits.to_vec()));
        match self {
            Feed::Photo => {
                app.set_count_all(c.all);
                app.set_count_selected(c.selected);
                app.set_selected_chip_label(label.into());
                app.set_count_reviewed(c.reviewed);
                app.set_count_rated(c.rated);
                app.set_count_picks(c.picks);
                app.set_count_rejects(c.rejects);
                app.set_count_rotated(c.rotated);
                app.set_dchip_counts(digits);
                app.set_dchip_landing_zero(c.landing_zero);
            }
            Feed::Library => {
                app.set_lib_count_all(c.all);
                app.set_lib_count_selected(c.selected);
                app.set_lib_selected_chip_label(label.into());
                app.set_lib_count_reviewed(c.reviewed);
                app.set_lib_count_rated(c.rated);
                app.set_lib_count_picks(c.picks);
                app.set_lib_count_rejects(c.rejects);
                app.set_lib_count_rotated(c.rotated);
                app.set_lib_dchip_counts(digits);
                app.set_lib_dchip_landing_zero(c.landing_zero);
            }
        }
    }
    /// The Library's switches for the panel's six buttons, all one way (the photo view has none).
    fn library_switches(app: &ui::MainWindow, on: bool) {
        app.set_review_lib_copy(on);
        app.set_review_lib_export(on);
        app.set_review_lib_move(on);
        app.set_review_lib_empty(on);
        app.set_review_lib_rot_apply(on);
        app.set_review_lib_rot_discard(on);
    }
}

/// The window, 1400 x 900, with the Review panel open in `feed`'s view over `n` photos (folders starting at `starts`),
/// the other view holding a list of its own (the same shape) and the other view's counts, the pointer off the panel.
fn panel(feed: Feed, n: usize, starts: &[usize]) -> ui::MainWindow {
    let app = boot(1400.0, 900.0);
    app.set_immersive(false);
    app.set_compare(false);
    app.set_empty_state(false);
    app.set_grid_open(false);
    for f in FEEDS {
        f.list(&app, n, starts);
        f.counts(&app, if f == feed { &SHOWN } else { &HIDDEN });
    }
    feed.show(&app);
    app.set_sel_open(true);
    flush();
    hover(&app, 1300.0, 850.0);
    assert_eq!(app.get_library_mounted(), feed == Feed::Library, "precondition: the view the row wants is shown");
    app
}

/// Falsifier: the old close-only branch for an open panel ignores S while fullscreen hides it.
#[test]
fn review_key_reveals_the_existing_panel_after_fullscreen() {
    use crate::test_rig::key;
    let app = panel(Feed::Photo, 4, &[0]);
    let selection = Rc::new(crate::review_selection::State::default());
    crate::review_selection::wire_filter(&app, &selection);
    app.invoke_set_filter(3);
    app.set_sel_rating_filter(4);
    let weak = app.as_weak();
    app.on_key_typed(move |text, _| {
        if crate::ACTIONS.iter().any(|&(action, _, binding)| action == "selpanel" && binding == text.as_str()) {
            weak.unwrap().invoke_toggle_sel_panel();
        }
    });
    for pin in [false, true] {
        app.set_sel_pin(pin);
        app.set_immersive(true);
        flush();
        assert!(!app.get_review_mounted());
        app.on_exit_immersive(|| panic!("a modal blocks leaving fullscreen"));
        app.set_rot_reminder_open(true);
        key(&app, "s");
        app.set_rot_reminder_open(false);
        app.on_exit_immersive(|| false); // native fullscreen transition in progress
        key(&app, "s");
        assert!(app.get_immersive() && app.get_sel_open());
        let weak = app.as_weak();
        app.on_exit_immersive(move || {
            weak.unwrap().set_immersive(false);
            true
        });
        key(&app, "s");
        assert!(app.get_review_mounted() && !app.get_immersive());
        assert_eq!((app.get_sel_pin(), app.get_filter_mode(), app.get_sel_rating_filter()), (pin, 3, 4));
    }
    key(&app, "s");
    assert!(!app.get_sel_open(), "a visible Review panel closes as usual");
}

/// The panel's rectangle in the window (its place and size are the window's: 3 px in, under the title bar).
fn panel_rect(app: &ui::MainWindow) -> R {
    let top = app.get_content_top() + 3.0;
    (3.0, top, 500.0, app.window().size().to_logical(app.window().scale_factor()).height - top - 3.0)
}

fn inside(r: R, area: R) -> bool {
    let (x, y) = mid(r);
    x >= area.0 && x <= area.0 + area.2 && y >= area.1 && y <= area.1 + area.3
}

/// Every element in the panel whose words are `words` (a Text's words are its accessible label), as drawn rectangles.
fn words_in_panel(app: &ui::MainWindow, words: &str) -> Vec<R> {
    let area = panel_rect(app);
    E::find_by_accessible_label(app, words).map(|e| rect(&e)).filter(|r| r.2 > 1.0 && inside(*r, area)).collect()
}

/// The panel's elements of a kind, in reading order (by column, then down).
fn kind_in_panel(app: &ui::MainWindow, kind: &str) -> Vec<E> {
    let area = panel_rect(app);
    let mut v: Vec<E> = E::find_by_element_type_name(app, kind).filter(|e| e.size().width > 1.0 && inside(rect(e), area)).collect();
    v.sort_by(|p, q| {
        let (a, b) = (rect(p), rect(q));
        (a.0.round() as i32, a.1.round() as i32).cmp(&(b.0.round() as i32, b.1.round() as i32))
    });
    v
}

/// The middle of one element in the panel whose words are `words`.
fn at_words(app: &ui::MainWindow, words: &str) -> (f32, f32) {
    let found = words_in_panel(app, words);
    assert_eq!(found.len(), 1, "one `{words}` in the panel: {found:?}");
    mid(found[0])
}

/// The star number `v` (0 to 5): its chip on the Rated row, right of the word "Rated".
fn digit(app: &ui::MainWindow, v: usize) -> (f32, f32) {
    let rated = words_in_panel(app, "Rated");
    assert_eq!(rated.len(), 1, "the word Rated");
    let (rx, ry) = mid(rated[0]);
    let found: Vec<R> = words_in_panel(app, &v.to_string()).into_iter().filter(|r| (mid(*r).1 - ry).abs() < 16.0 && r.0 > rx).collect();
    assert_eq!(found.len(), 1, "one star number {v} on the Rated row: {found:?}");
    mid(found[0])
}

/// Everything the panel's presses can invoke on the window, in the order it was invoked.
struct Calls(Rc<RefCell<Vec<String>>>);

impl Calls {
    fn on(app: &ui::MainWindow) -> Self {
        let log: Rc<RefCell<Vec<String>>> = Rc::default();
        macro_rules! rec {
            ($set:ident, $words:literal) => {{
                let l = log.clone();
                app.$set(move || l.borrow_mut().push($words.to_owned()));
            }};
        }
        let l = log.clone();
        app.on_set_filter(move |i| l.borrow_mut().push(format!("set-filter({i})")));
        rec!(on_clear_selection, "clear-selection");
        rec!(on_roll_clear_selection, "roll-clear-selection");
        rec!(on_toggle_xmp_sync, "toggle-xmp-sync");
        rec!(on_open_export, "open-export");
        rec!(on_empty_rejected_ask, "empty-rejected-ask");
        rec!(on_apply_rotations_ask, "apply-rotations-ask");
        let l = log.clone();
        app.on_library_rotations_ask(move |apply| l.borrow_mut().push(format!("library-rotations-ask({apply})")));
        let l = log.clone();
        app.on_library_files_ask(move |kind| l.borrow_mut().push(format!("library-files-ask({kind})")));
        Calls(log)
    }
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.borrow_mut())
    }
}

/// One act's calls against the base's: a difference is written to `faults`.
fn want(faults: &mut Vec<String>, feed: Feed, what: &str, got: Vec<String>, exp: &[&str]) {
    let exp: Vec<String> = exp.iter().map(|s| (*s).to_owned()).collect();
    if got != exp {
        faults.push(format!("{feed:?}: {what}: {got:?}, expected {exp:?}"));
    }
}

fn check(faults: &mut Vec<String>, feed: Feed, what: &str, ok: bool) {
    if !ok {
        faults.push(format!("{feed:?}: {what}"));
    }
}

fn assert_no_faults(name: &str, faults: Vec<String>) {
    assert!(faults.is_empty(), "{name}:\n{}", faults.join("\n"));
}

/// The six buttons, each pressed once, and what each did: (confirm-kind, the calls). The confirm kind is put back to 0
/// before each press.
fn press_buttons(app: &ui::MainWindow, calls: &Calls) -> Vec<(i32, Vec<String>)> {
    let buttons = kind_in_panel(app, "ActionBtn");
    assert_eq!(buttons.len(), 6, "the panel's six buttons are drawn");
    buttons
        .iter()
        .map(|b| {
            app.set_confirm_kind(0);
            flush();
            let (x, y) = mid(rect(b));
            click(app, x, y);
            let done = (app.get_confirm_kind(), calls.take());
            app.set_confirm_kind(0);
            done
        })
        .collect()
}

/// What each of the six buttons does when it takes a press, in the panel's order: Copy picks, Export picks, Move
/// rejected, Empty → Bin, Apply rotations, Discard rotations. Over the Library the two Rotations buttons ask the
/// Library's count first (`library-rotations-ask`, the brief LTURN), and Copy, Move rejected and Empty ask the
/// Library's question (`library-files-ask` with the dialog's kind, the brief LIBFILES).
fn button_acts(feed: Feed) -> Vec<(i32, Vec<String>)> {
    let export = (0, vec!["open-export".to_string()]);
    match feed {
        Feed::Photo => vec![(1, vec![]), export, (2, vec![]), (0, vec!["empty-rejected-ask".into()]), (0, vec!["apply-rotations-ask".into()]), (4, vec![])],
        Feed::Library => vec![
            (0, vec!["library-files-ask(1)".into()]), export, (0, vec!["library-files-ask(2)".into()]), (0, vec!["library-files-ask(3)".into()]),
            (0, vec!["library-rotations-ask(true)".into()]), (0, vec!["library-rotations-ask(false)".into()]),
        ],
    }
}

/// The facts that light the six buttons, all on: the open folder's, and the Library's own (its first column's count,
/// `lib-count-out-col1`; its rejects, `lib-count-rejects`; the files in its Rejected folders, `lib-count-bin`; its
/// Rotated count).
fn buttons_live(app: &ui::MainWindow) {
    app.set_count_out_col1(3);
    app.set_lib_count_out_col1(3);
    app.set_count_rejects(2);
    app.set_lib_count_rejects(2);
    app.set_count_bin(1);
    app.set_lib_count_bin(1);
    app.set_count_rotated(1);
    app.set_lib_count_rotated(1);
    app.set_sel_busy(false);
    app.set_apply_rotations_waits(false);
    app.set_lib_rotations_wait(false);
}

// ── (1) THE CHIPS AND THE COUNTS ─────────────────────────────────────────────────────────────────────────────────────

/// THE CHIPS AND THE COUNTS ARE THE SHOWN VIEW'S: the four tab chips carry their words and the view's own counts
/// (Reviewed, Picks, Rejects, Rotated), the Rated pill its count, the Selected chip its label while the view has a
/// selection and is absent without one; no number of the other view shows anywhere in the panel. An empty list shows
/// the empty state's words for the view's own photo count, and the Rotated hint while the view has rotations.
fn the_chips_and_the_counts(feed: Feed, faults: &mut Vec<String>) {
    let app = panel(feed, 4, &[0]);
    let chips = kind_in_panel(&app, "OptionChip");
    check(faults, feed, "four tab chips", chips.len() == 4);
    for (chip, (words, n)) in chips.iter().zip([("Reviewed", SHOWN.reviewed), ("Picks", SHOWN.picks), ("Rejects", SHOWN.rejects), ("Rotated", SHOWN.rotated)]) {
        let area = rect(chip);
        let has = |w: &str| E::find_by_accessible_label(&app, w).any(|e| e.size().width > 1.0 && inside(rect(&e), area));
        check(faults, feed, &format!("the {words} chip shows its word and the count {n}"), has(words) && has(&n.to_string()));
    }
    check(faults, feed, "the Rated pill shows its count", words_in_panel(&app, &SHOWN.rated.to_string()).len() == 1);
    for n in [HIDDEN.all, HIDDEN.reviewed, HIDDEN.rated, HIDDEN.picks, HIDDEN.rejects, HIDDEN.rotated] {
        check(faults, feed, &format!("the other view's count {n} is not shown"), words_in_panel(&app, &n.to_string()).is_empty());
    }
    let label = crate::support::selected_chip_label(SHOWN.selected as usize);
    check(faults, feed, "one Selected chip", kind_in_panel(&app, "SelectedChip").len() == 1);
    check(faults, feed, "the Selected chip's label is the view's", words_in_panel(&app, &label).len() == 1);
    check(faults, feed, "not the other view's label", words_in_panel(&app, &crate::support::selected_chip_label(HIDDEN.selected as usize)).is_empty());
    feed.counts(&app, &Counts { selected: 0, ..SHOWN });
    flush();
    check(faults, feed, "no selection: no Selected chip", kind_in_panel(&app, "SelectedChip").is_empty());
    // The empty state: the view's own list is empty (the other view's is not).
    let empty = "Nothing reviewed yet.";
    check(faults, feed, "a list with rows shows no empty state", words_in_panel(&app, empty).is_empty());
    feed.list(&app, 0, &[0]);
    feed.counts(&app, &Counts { rotated: 0, ..SHOWN });
    flush();
    check(faults, feed, "an empty list with photos in the view: \"Nothing reviewed yet.\"", words_in_panel(&app, empty).len() == 1);
    let hint = "Rotations aren't in this view — see the Rotated filter above.";
    check(faults, feed, "no rotations: no Rotated hint", words_in_panel(&app, hint).is_empty());
    feed.counts(&app, &SHOWN);
    flush();
    check(faults, feed, "rotations in the view: the Rotated hint", words_in_panel(&app, hint).len() == 1);
    feed.counts(&app, &Counts { all: 0, rotated: 0, ..SHOWN });
    flush();
    check(faults, feed, "no photos in the view: \"Open a folder to start culling.\"", words_in_panel(&app, "Open a folder to start culling.").len() == 1);
}

/// THE CHIPS AND THE COUNTS, for both sources ([`the_chips_and_the_counts`]).
///
/// FALSIFIERS (run red first, at the job's base, in one build with the other rows' falsifiers): the Picks chip shows
/// the Rejects count (`count: root.rv-count-rejects` on the Picks chip): "the Picks chip shows its word and the count";
/// the Rated pill shows the photo view's count in both views (`root.count-rated`): the Library's "the Rated pill".
#[test]
fn the_chips_and_the_counts_are_the_shown_view_s() {
    let mut faults = Vec::new();
    for feed in FEEDS {
        the_chips_and_the_counts(feed, &mut faults);
    }
    assert_no_faults("the chips and the counts", faults);
}

// ── (2) EACH PRESS ───────────────────────────────────────────────────────────────────────────────────────────────────

/// EACH PRESS IN THE PANEL DOES WHAT IT DID AT THE JOB'S BASE (every act but the tiles', which `review_tile_tests.rs`
/// holds):
/// - the four tab chips ask their tabs (`set-filter` 0, 1, 2, 4) and the Selected chip its own (5); the Selected chip's
///   × clears the view's selection (the photo view's `clear-selection`, the Library's `roll-clear-selection`);
/// - the word Rated asks the Rated tab (3), and with it shown, Reviewed (0);
/// - a live star number filters to it and again lets go of it; a star number with nothing behind it does nothing; the
///   0 under the Rated tab asks Reviewed first, then filters to 0;
/// - the pin turns the pin off and on again;
/// - a click on the list's empty space clears the view's selection, and in the photo view not while Compare is on;
/// - the XMP switch asks the switch (over the Library with its switch on);
/// - each of the six buttons, live, asks its act: the confirm kinds 1, 2 and 4, Export, Empty → Bin, Apply rotations
///   (over the Library, the Library's own questions: [`button_acts`]);
/// - the header's × closes the panel.
fn each_press(feed: Feed, faults: &mut Vec<String>) {
    let app = panel(feed, 4, &[0]);
    let calls = Calls::on(&app);
    let clear = match feed {
        Feed::Photo => "clear-selection",
        Feed::Library => "roll-clear-selection",
    };
    // The chips.
    for (k, mode) in [(0usize, 0), (1, 1), (2, 2), (3, 4)] {
        let chips = kind_in_panel(&app, "OptionChip");
        let (x, y) = mid(rect(&chips[k]));
        click(&app, x, y);
        want(faults, feed, &format!("tab chip {k}"), calls.take(), &[&format!("set-filter({mode})")]);
    }
    let label = crate::support::selected_chip_label(SHOWN.selected as usize);
    let (x, y) = at_words(&app, &label);
    click(&app, x, y);
    want(faults, feed, "the Selected chip", calls.take(), &["set-filter(5)"]);
    let cross = E::find_by_element_id(&app, "SelectedChip::selchipx").next().expect("the Selected chip's ×");
    let (x, y) = mid(rect(&cross));
    click(&app, x, y);
    want(faults, feed, "the Selected chip's ×", calls.take(), &[clear]);
    // The word Rated.
    let (x, y) = at_words(&app, "Rated");
    click(&app, x, y);
    want(faults, feed, "Rated", calls.take(), &["set-filter(3)"]);
    app.set_filter_mode(3);
    flush();
    click(&app, x, y);
    want(faults, feed, "Rated, with the Rated tab shown", calls.take(), &["set-filter(0)"]);
    app.set_filter_mode(0);
    flush();
    // The star numbers (this view's counts: 5, 0, 3, 0, 2, 2 behind 0 to 5).
    let (x, y) = digit(&app, 2);
    click(&app, x, y);
    check(faults, feed, "the star number 2 filters to 2", app.get_sel_rating_filter() == 2);
    click(&app, x, y);
    check(faults, feed, "and again lets go", app.get_sel_rating_filter() == -1);
    let (x, y) = digit(&app, 1);
    click(&app, x, y);
    check(faults, feed, "the star number 1, with nothing behind it, does nothing", app.get_sel_rating_filter() == -1 && calls.take().is_empty());
    app.set_filter_mode(3);
    flush();
    let (x, y) = digit(&app, 0);
    click(&app, x, y);
    want(faults, feed, "the 0 under the Rated tab", calls.take(), &["set-filter(0)"]);
    check(faults, feed, "and it filters to 0", app.get_sel_rating_filter() == 0);
    app.set_filter_mode(0);
    app.set_sel_rating_filter(-1);
    flush();
    // The pin.
    let pins = kind_in_panel(&app, "PinGlyph");
    check(faults, feed, "one pin in the panel", pins.len() == 1);
    let (x, y) = mid(rect(&pins[0]));
    let pinned = app.get_sel_pin();
    click(&app, x, y);
    check(faults, feed, "the pin turns over", app.get_sel_pin() != pinned);
    click(&app, x, y);
    check(faults, feed, "and back", app.get_sel_pin() == pinned);
    // The list's empty space.
    let tiles = kind_in_panel(&app, "SelTile");
    let below = tiles.iter().map(|t| rect(t).1 + rect(t).3).fold(0.0f32, f32::max) + 24.0;
    let buttons_top = kind_in_panel(&app, "ActionBtn").iter().map(|b| rect(b).1).fold(f32::MAX, f32::min);
    assert!(below < buttons_top - 60.0, "precondition: empty list space under the tiles ({below} above the buttons at {buttons_top})");
    click(&app, 253.0, below);
    want(faults, feed, "the empty space", calls.take(), &[clear]);
    app.set_compare(true);
    flush();
    click(&app, 253.0, below);
    let held: &[&str] = if feed == Feed::Photo { &[] } else { &[clear] };
    want(faults, feed, "the empty space while Compare is on", calls.take(), held);
    app.set_compare(false);
    flush();
    // The XMP switch (over the Library with its switch on: that switch's two values are the capabilities' row).
    if feed == Feed::Library {
        Feed::library_switches(&app, true);
    }
    buttons_live(&app);
    flush();
    let track = kind_in_panel(&app, "ToggleTrack");
    check(faults, feed, "one XMP switch", track.len() == 1);
    let (x, y) = mid(rect(&track[0]));
    click(&app, x, y);
    want(faults, feed, "the XMP switch", calls.take(), &["toggle-xmp-sync"]);
    // The six buttons.
    let got = press_buttons(&app, &calls);
    if got != button_acts(feed) {
        faults.push(format!("{feed:?}: the six buttons: {got:?}, expected {:?}", button_acts(feed)));
    }
    // The header's ×: the dismiss button of a title row (`PanelHeader`) in the panel's top 64 px (the develop panel's title
    // row, under the photo view's panel, has its own dismiss button, at the window's bottom).
    let area = panel_rect(&app);
    let head = (area.0, area.1, area.2, 64.0);
    let close: Vec<E> = E::find_by_element_id(&app, "PanelHeader::phclose").filter(|e| inside(rect(e), head)).collect();
    check(faults, feed, "one × in the panel's header", close.len() == 1);
    let (x, y) = mid(rect(&close[0]));
    click(&app, x, y);
    check(faults, feed, "the × closes the panel", !app.get_sel_open());
}

/// EACH PRESS, for both sources ([`each_press`]).
///
/// FALSIFIERS (run red first, at the job's base, in one build): the Rotated chip asks tab 3 (`root.set-filter(3)`):
/// "tab chip 3"; the empty space forgets Compare (`else if (!root.compare)` to `else`): the photo view's "the empty
/// space while Compare is on"; the 0 under Rated no longer asks Reviewed (`v == 0 && root.filter-mode == 3` to `v == 9
/// && ...`): "the 0 under the Rated tab".
#[test]
fn each_press_in_the_panel_does_what_it_did() {
    let mut faults = Vec::new();
    for feed in FEEDS {
        each_press(feed, &mut faults);
    }
    assert_no_faults("each press", faults);
}

// ── (3) EACH BUTTON'S RULE ───────────────────────────────────────────────────────────────────────────────────────────

/// One case of a button's rule: its name, what it sets on the window, and the buttons that take a press then.
type Case<'a> = (&'a str, &'a dyn Fn(&ui::MainWindow), Vec<usize>);

/// EACH OF THE SIX BUTTONS TAKES A PRESS ONLY WHEN ITS RULE ALLOWS (the Library's switches on, so the rule's other terms
/// show): Copy and Export while the first column's set has photos (`count-out-col1`), Move rejected while there are
/// rejects (`count-rejects`), Empty → Bin while the Rejected folders hold files (`count-bin`), the two rotation buttons
/// while there are rotations, Apply rotations not while the count waits, and none while an operation runs (`sel-busy`).
/// Each count is the shown view's own: over the Library `lib-count-out-col1` (the brief LIBEXPORT), `lib-count-rejects`
/// and `lib-count-bin` (the brief LIBFILES), `lib-count-rotated` and the fade `lib-rotations-wait` (the brief LTURN),
/// never the open folder's.
fn each_button_rule(feed: Feed, faults: &mut Vec<String>) {
    let app = panel(feed, 4, &[0]);
    let calls = Calls::on(&app);
    Feed::library_switches(&app, true);
    let acts = button_acts(feed);
    let live = |which: &[usize]| -> Vec<(i32, Vec<String>)> { (0..6).map(|k| if which.contains(&k) { acts[k].clone() } else { (0, vec![]) }).collect() };
    let library = feed == Feed::Library;
    let none: &dyn Fn(&ui::MainWindow) = if library { &|a| a.set_lib_count_rotated(0) } else { &|a| a.set_count_rotated(0) };
    let other_none: &dyn Fn(&ui::MainWindow) = if library { &|a| a.set_count_rotated(0) } else { &|a| a.set_lib_count_rotated(0) };
    let waits: &dyn Fn(&ui::MainWindow) = if library { &|a| a.set_lib_rotations_wait(true) } else { &|a| a.set_apply_rotations_waits(true) };
    let empty: &dyn Fn(&ui::MainWindow) = if library { &|a| a.set_lib_count_out_col1(0) } else { &|a| a.set_count_out_col1(0) };
    let other_empty: &dyn Fn(&ui::MainWindow) = if library { &|a| a.set_count_out_col1(0) } else { &|a| a.set_lib_count_out_col1(0) };
    let no_rejects: &dyn Fn(&ui::MainWindow) = if library { &|a| a.set_lib_count_rejects(0) } else { &|a| a.set_count_rejects(0) };
    let other_no_rejects: &dyn Fn(&ui::MainWindow) = if library { &|a| a.set_count_rejects(0) } else { &|a| a.set_lib_count_rejects(0) };
    let no_bin: &dyn Fn(&ui::MainWindow) = if library { &|a| a.set_lib_count_bin(0) } else { &|a| a.set_count_bin(0) };
    let other_no_bin: &dyn Fn(&ui::MainWindow) = if library { &|a| a.set_count_bin(0) } else { &|a| a.set_lib_count_bin(0) };
    let cases: [Case; 11] = [
        ("all live", &|_| {}, vec![0, 1, 2, 3, 4, 5]),
        ("the first column's set empty", empty, vec![2, 3, 4, 5]),
        ("the other view's first column empty", other_empty, vec![0, 1, 2, 3, 4, 5]),
        ("no rejects", no_rejects, vec![0, 1, 3, 4, 5]),
        ("the other view has no rejects", other_no_rejects, vec![0, 1, 2, 3, 4, 5]),
        ("an empty bin", no_bin, vec![0, 1, 2, 4, 5]),
        ("the other view's bin is empty", other_no_bin, vec![0, 1, 2, 3, 4, 5]),
        ("no rotations", none, vec![0, 1, 2, 3]),
        ("the other view has no rotations", other_none, vec![0, 1, 2, 3, 4, 5]),
        ("the count waits", waits, vec![0, 1, 2, 3, 5]),
        ("an operation runs", &|a| a.set_sel_busy(true), vec![]),
    ];
    for (what, set, which) in cases {
        buttons_live(&app);
        set(&app);
        flush();
        let got = press_buttons(&app, &calls);
        if got != live(&which) {
            faults.push(format!("{feed:?}: {what}: {got:?}, expected {:?}", live(&which)));
        }
    }
}

/// EACH BUTTON'S RULE, for both sources ([`each_button_rule`]).
///
/// FALSIFIER (run red first, at the job's base, in one build): Move rejected forgets the rejects
/// (`&& root.count-rejects > 0` dropped): "no rejects" in both views.
/// FALSIFIER (the brief LTURN, run red, `redB`): the rotation buttons read the open folder's count over the Library too
/// (`rotated: root.count-rotated`): the Library's "no rotations" and "the other view has no rotations".
/// FALSIFIER (the brief LIBEXPORT, run red): the first column reads the open folder's count over the Library too
/// (`col1-count: root.count-out-col1`): the Library's two first-column cases.
/// FALSIFIER (the brief LIBFILES, run red, `redR`): Move rejected and Empty read the open folder's counts over the
/// Library too (`rejects: root.count-rejects`, `bin: root.count-bin`): the Library's four cases of rejects and the bin.
#[test]
fn each_button_takes_a_press_only_when_its_rule_allows() {
    let mut faults = Vec::new();
    for feed in FEEDS {
        each_button_rule(feed, &mut faults);
    }
    assert_no_faults("each button's rule", faults);
}

// ── (4) EACH CAPABILITY ──────────────────────────────────────────────────────────────────────────────────────────────

/// WHAT THE PANEL DOES IN EACH VIEW, each capability in its two values: the tiles show Compare's A and B marks (the
/// photo view; never over the Library); the jump list opens beside the scroll bar (both views: over the Library too
/// since 24 November 2026, `review_jump_tests.rs`); a folder's first row stands lower by its line's room (over the Library; the photo view's list stands
/// at its even pitch, whatever its tiles carry); the XMP switch takes a press in both views (the owner, 7 December 2026:
/// "if the user wants to sync, it syncs"); each of the six buttons takes a press (the photo view always; over the
/// Library each only while its own switch is on: `review-lib-copy`, ...).
fn each_capability(feed: Feed, faults: &mut Vec<String>) {
    let photo = feed == Feed::Photo;
    // Compare's marks.
    let app = panel(feed, 4, &[0]);
    app.set_compare(true);
    app.set_cmp_a_idx(0);
    app.set_cmp_b_idx(1);
    flush();
    let tiles: Vec<R> = kind_in_panel(&app, "SelTile").iter().map(rect).collect();
    let on_tiles = |w: &str| words_in_panel(&app, w).into_iter().filter(|r| tiles.iter().any(|t| inside(*r, *t))).count();
    let marks = on_tiles("A") + on_tiles("B");
    check(faults, feed, &format!("Compare's marks on the tiles: {marks}"), marks == if photo { 2 } else { 0 });
    // A folder's first row: photos 0 | 1, 2 | 3 (a line before place 1).
    let app = panel(feed, 4, &[0, 1]);
    let y = |p: usize| at_words(&app, &format!("{}{p}", feed.mark())).1;
    let step = y(1) - y(0);
    let extra = Lay::new(4, &[0, 1], app.get_review_lib_line_room().max(0.0)).extra();
    let expect = if photo { SEL_ROW_PITCH } else { SEL_ROW_PITCH + extra };
    check(faults, feed, &format!("the row after a folder line stands {step} under the row above, for {expect}"), (step - expect).abs() < 0.05);
    // The jump list: rest 9 px left of the scroll bar for 340 ms (a list taller than the panel).
    let app = panel(feed, 40, &[0]);
    let bars = kind_in_panel(&app, "MiniVBar");
    check(faults, feed, "the panel's scroll bar", bars.len() == 1);
    if let Some(bar) = bars.first().map(rect) {
        let (x, y) = (bar.0 - 9.0, bar.1 + bar.3 / 2.0);
        hover(&app, x, y);
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(340));
        hover(&app, x, y);
        let open = E::find_by_element_type_name(&app, "PhotoJump").next().is_some();
        check(faults, feed, &format!("the jump list opens beside the bar: {open}"), open);
    }
    // The XMP switch and the six buttons.
    let app = panel(feed, 4, &[0]);
    let calls = Calls::on(&app);
    buttons_live(&app);
    flush();
    let xmp = |app: &ui::MainWindow| {
        let track = kind_in_panel(app, "ToggleTrack");
        let (x, y) = mid(rect(&track[0]));
        click(app, x, y);
        calls.take() == vec!["toggle-xmp-sync".to_owned()]
    };
    let acts = button_acts(feed);
    let none = (0, vec![]);
    if photo {
        check(faults, feed, "the XMP switch takes a press", xmp(&app));
        let got = press_buttons(&app, &calls);
        check(faults, feed, &format!("every button takes a press: {got:?}"), got == acts);
    } else {
        Feed::library_switches(&app, false);
        flush();
        check(faults, feed, "the XMP switch takes a press, the buttons' switches off", xmp(&app));
        let got = press_buttons(&app, &calls);
        check(faults, feed, &format!("no button takes a press, the switches off: {got:?}"), got.iter().all(|g| *g == none));
        let switches: [&dyn Fn(bool); 6] = [
            &|on| app.set_review_lib_copy(on),
            &|on| app.set_review_lib_export(on),
            &|on| app.set_review_lib_move(on),
            &|on| app.set_review_lib_empty(on),
            &|on| app.set_review_lib_rot_apply(on),
            &|on| app.set_review_lib_rot_discard(on),
        ];
        for (k, switch) in switches.iter().enumerate() {
            switch(true);
            flush();
            let got = press_buttons(&app, &calls);
            let exp: Vec<(i32, Vec<String>)> = (0..6).map(|j| if j == k { acts[j].clone() } else { none.clone() }).collect();
            check(faults, feed, &format!("button {k}'s switch alone on: {got:?}"), got == exp);
            switch(false);
        }
    }
}

/// EACH CAPABILITY'S TWO VALUES, for both sources ([`each_capability`]).
///
/// FALSIFIERS (run red first): the XMP switch's area given `enabled: root.caps.compare-marks` (`review_panel.slint`,
/// `xmpta`: inert over the Library, whose `compare-marks` is false; run 8 December 2026): the Library's XMP line; a folder's line room in the photo view too (`root.rv-lib && row.a.divider-before` to `row.a.divider-before`): the photo
/// view's "the row after a folder line".
#[test]
fn each_capability_takes_its_two_values() {
    let mut faults = Vec::new();
    for feed in FEEDS {
        each_capability(feed, &mut faults);
    }
    assert_no_faults("each capability", faults);
}

// ── (5) THE SCROLLER'S SOURCE ────────────────────────────────────────────────────────────────────────────────────────

/// Where the panel's list is drawn scrolled to, read from a tile caption of `feed`'s list in view: its place under
/// the caption of place 0 at rest (`rest`), less the rows above it.
fn drawn_scroll(app: &ui::MainWindow, feed: Feed, n: usize, rest: f32) -> Option<f32> {
    (0..n).find_map(|p| {
        let found = words_in_panel(app, &format!("{}{p}", feed.mark()));
        found.first().map(|r| mid(*r).1 - rest - (p / 2) as f32 * SEL_ROW_PITCH)
    })
}

/// A SCROLL THE SOURCE ASKS FOR LANDS, AND EACH VIEW'S LIST KEEPS ITS PLACE IN THE ONE SCROLLER (`feed` shown first, the
/// other view second), read from the drawn tiles and from each view's mirror (what its producer reads):
/// - (a) the shown view's producer asks for a scroll: the list is drawn there and its mirror says so; a wheel step moves
///   it on from there;
/// - (b) the other view comes to the front: its own list, at the place it was left (the top: the panel opened there);
///   the first view's mirror keeps its place;
/// - (c) a wheel step there; (d) the photo view's producer, still running behind the Library, asks for a scroll: the
///   Library's list does not move (the Library's producer is parked while the photo view is shown, so the Library never
///   asks from behind);
/// - (e) the first view again: the photo view at the scroll it asked for from behind, the Library where it was left;
///   (f) the second view again: where it was left;
/// - (g) the first view comes to the front and its producer asks for a scroll in the same frame: the request wins.
fn the_scroller_s_source(feed: Feed, faults: &mut Vec<String>) {
    let n = 40;
    let app = panel(feed, n, &[0]);
    // Unpinned: pinned over the Library the wheel scrolls the Library, over the panel too (drift item 6, the owner's
    // Q22, `60df6b78`); unpinned it scrolls the panel's own list, which this row's wheel steps move.
    app.set_sel_pin(false);
    flush();
    let other = feed.other();
    let rest = at_words(&app, &format!("{}0", feed.mark())).1;
    let drawn = |f: Feed| drawn_scroll(&app, f, n, rest).unwrap_or(f32::NAN);
    let near = |a: f32, b: f32| (a - b).abs() < 0.5;
    let over = (253.0, rest + 40.0);
    // (a)
    feed.source().scroll_to(&app, -600.0);
    flush();
    check(faults, feed, &format!("(a) the request lands: drawn {}, mirror {}", drawn(feed), feed.source().view(&app).0), near(drawn(feed), -600.0) && near(feed.source().view(&app).0, -600.0));
    wheel(&app, over.0, over.1, -240.0);
    let left = drawn(feed);
    check(faults, feed, &format!("(a) a wheel step moves it on: {left}"), left < -600.5 && near(feed.source().view(&app).0, left));
    // (b)
    other.show(&app);
    flush();
    check(faults, feed, &format!("(b) the other view's list at its top: {}", drawn(other)), near(drawn(other), 0.0) && near(other.source().view(&app).0, 0.0));
    check(faults, feed, "(b) the first view's mirror keeps its place", near(feed.source().view(&app).0, left));
    // (c)
    wheel(&app, over.0, over.1, -240.0);
    let other_left = drawn(other);
    check(faults, feed, &format!("(c) a wheel step on the other view: {other_left}"), other_left < -0.5 && near(other.source().view(&app).0, other_left));
    // (d)
    if feed == Feed::Photo {
        feed.source().scroll_to(&app, -300.0);
        flush();
        check(faults, feed, &format!("(d) the photo view asks from behind: the Library stays at {}", drawn(other)), near(drawn(other), other_left));
    }
    // (e)
    feed.show(&app);
    flush();
    let back = if feed == Feed::Photo { -300.0 } else { left };
    check(faults, feed, &format!("(e) back to the first view: drawn {}, for {back}", drawn(feed)), near(drawn(feed), back) && near(feed.source().view(&app).0, back));
    // (f)
    other.show(&app);
    flush();
    check(faults, feed, &format!("(f) back to the other view: drawn {}, for {other_left}", drawn(other)), near(drawn(other), other_left));
    // (g)
    feed.show(&app);
    feed.source().scroll_to(&app, -900.0);
    flush();
    check(faults, feed, &format!("(g) a change of view and a request in one frame: drawn {}", drawn(feed)), near(drawn(feed), -900.0) && near(feed.source().view(&app).0, -900.0));
}

/// THE SCROLLER'S SOURCE, for both sources first ([`the_scroller_s_source`]).
///
/// FALSIFIER (run red first, at the job's base, in one build): a change back to the photo view forgets the request it
/// made from behind (`changed lib`: `root.sel-scroll-seq != self.seq-seen ? root.sel-scroll-y : root.sel-vp-y` to
/// `root.sel-vp-y`): the photo view's "(e)".
#[test]
fn a_scroll_the_source_asks_for_lands_and_each_view_keeps_its_place() {
    let mut faults = Vec::new();
    for feed in FEEDS {
        the_scroller_s_source(feed, &mut faults);
    }
    assert_no_faults("the scroller's source", faults);
}

// ── (6) THE MENU'S FROST ─────────────────────────────────────────────────────────────────────────────────────────────

/// A picture of one colour for list place `p` of `feed`'s list (the frost test tells the tiles apart by it).
fn colour_of(feed: Feed, p: usize) -> [u8; 3] {
    [(40 + 20 * p) as u8, (200 - 15 * p) as u8, if feed == Feed::Photo { 60 } else { 160 }]
}

/// Gives each tile of `feed`'s list a picture of its own, one colour a place (the Library's tiles carry theirs, from the
/// roll's panel pictures).
fn give_pictures(feed: Feed, app: &ui::MainWindow) {
    use slint::Model;
    let model = match feed {
        Feed::Photo => app.get_sel_rows(),
        Feed::Library => app.get_lib_sel_rows(),
    };
    let picture = |p: i32| {
        let mut buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(12, 8);
        let [r, g, b] = colour_of(feed, p as usize);
        buffer.make_mut_slice().fill(slint::Rgba8Pixel { r, g, b, a: 255 });
        slint::Image::from_rgba8(buffer)
    };
    let rows: Vec<ui::SelTileRow> = model
        .iter()
        .map(|mut row| {
            row.a.thumb = picture(row.a.idx);
            if row.has_b {
                row.b.thumb = picture(row.b.idx);
            }
            row
        })
        .collect();
    let rows = slint::ModelRc::new(slint::VecModel::from(rows));
    match feed {
        Feed::Photo => app.set_sel_rows(rows),
        Feed::Library => app.set_lib_sel_rows(rows),
    }
}

/// THE MENU'S LEGACY FROST TAKES THE SHOWN VIEW'S LIST WHERE THE PANEL DRAWS IT (`window_glass::backdrop_layers`: the blurred
/// picture behind a tile's menu with legacy blur). With a tile's menu open, every picture box the frost takes from the
/// panel stands on a picture box the panel draws (`SelTile::imgbox`, a folder's first row lower by its line's room over
/// the Library), every tile in view is taken, and each box's picture is that tile's: in the photo view the photo by its
/// place in the folder (the folder's frost caches give its picture), over the Library the tile's own picture (a tile's
/// `idx` is a place in the panel's list there, not a photo). The photo view's photo is behind its panel; over the
/// Library nothing of the photo view is taken.
fn the_menu_frost(feed: Feed, faults: &mut Vec<String>) {
    let app = panel(feed, 3, &[0, 1]);
    give_pictures(feed, &app);
    crate::photo_menu::show(&app, true);
    flush();
    let (cache, gamut, frost) = (RefCell::new(crate::tick::FastCache::new()), RefCell::new(crate::meta::ShotGamuts::new()), crate::tick::FrostMap::default());
    let rot = crate::RotState::new(false);
    let layers = crate::window_glass::backdrop_layers(&app, 0, false, 0, 0, &cache, &gamut, &rot, &frost, true, &crate::window_glass::Behind::default()).expect("the frost's layers");
    let top = app.get_content_top();
    // The picture boxes the panel draws, each with its tile's place (the caption's number in the same tile).
    let tiles: Vec<R> = kind_in_panel(&app, "SelTile").iter().map(rect).collect();
    let boxes: Vec<(usize, R)> = E::find_by_element_id(&app, "SelTile::imgbox")
        .map(|e| rect(&e))
        .filter(|r| r.2 > 1.0 && inside(*r, panel_rect(&app)))
        .filter_map(|r| {
            let tile = tiles.iter().find(|t| inside(r, **t))?;
            (0..3).find(|p| words_in_panel(&app, &format!("{}{p}", feed.mark())).iter().any(|c| inside(*c, *tile))).map(|p| (p, r))
        })
        .collect();
    check(faults, feed, &format!("precondition: the panel draws its 3 tiles' picture boxes: {}", boxes.len()), boxes.len() == 3);
    let sampled: Vec<&crate::backdrop::Layer> = layers.iter().filter(|l| l.cover).collect();
    for l in &sampled {
        let (x, y, w) = (l.rect.x, l.rect.y + top, l.rect.w);
        let Some(&(p, b)) = boxes.iter().find(|(_, b)| (x - b.0).abs() < 1.0 && (y - b.1).abs() < 1.0) else {
            faults.push(format!("{feed:?}: a picture box at ({x}, {y}) stands on no box the panel draws"));
            continue;
        };
        check(faults, feed, &format!("place {p}'s box is the drawn box's width ({w} for {})", b.2), (w - b.2).abs() < 0.01);
        match feed {
            Feed::Photo => check(faults, feed, &format!("place {p}'s box is its photo's ({})", l.id), l.id == p),
            Feed::Library => {
                let own = l.mip.as_ref().is_some_and(|(m, ..)| m.len() >= 4 && m[..3] == colour_of(feed, p));
                check(faults, feed, &format!("place {p}'s box carries the tile's own picture"), own);
            }
        }
    }
    for (p, _) in &boxes {
        let taken = sampled.iter().any(|l| boxes.iter().any(|(q, b)| q == p && (l.rect.x - b.0).abs() < 1.0 && (l.rect.y + top - b.1).abs() < 1.0));
        check(faults, feed, &format!("place {p}'s tile is in view and taken"), taken);
    }
    let photo_view = layers.iter().filter(|l| !l.cover && l.id != usize::MAX).count();
    check(faults, feed, &format!("the photo view's photo and strips behind the panel: {photo_view} layers"), (photo_view > 0) == (feed == Feed::Photo));
    app.set_sel_ctx_open(false);
}

/// THE MENU'S FROST, for both sources ([`the_menu_frost`]).
///
/// FALSIFIER (run red first): `backdrop_layers` as it was before the clean-up's step 1.7, part B (c): the photo view's
/// leg passes; over the Library the frost took the photo view's list (`sel-rows`, laid out without the folder line's
/// room: "a picture box ... stands on no box the panel draws"), looked its tiles' places up as folder photos ("carries
/// the tile's own picture") and took the photo view's photo box ("the photo view's photo and strips").
#[test]
fn the_menu_s_frost_takes_the_shown_view_s_list() {
    let mut faults = Vec::new();
    for feed in FEEDS {
        the_menu_frost(feed, &mut faults);
    }
    assert_no_faults("the menu's frost", faults);
}

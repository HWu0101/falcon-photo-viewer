//! COMPARE A|B FROM THE LIBRARY ALWAYS HAS A PHOTO TO OPEN, ITS KEY WORKS THERE, AND ZOOM TO FIT AND THE INFO PANEL ROW
//! ARE SWITCHED OFF THERE (the owner, 13 December 2026: question 8, answer A, "The first photo on screen (on Months and
//! Years: the first photo of the topmost month or year shown; if no photo is on screen, the first photo of the
//! Library)"; question 16: "16 only C works the other 2 are disabled for now as currently they do not make sense in
//! library view, but may revisit this decision later", and "16 gray out the 2 features in other places like context menu
//! too"). `roll_view_rows.rs` (`compare_photo`, `compare_photos`, `open_row`), `roll_view.rs` (`keyed_card`,
//! `first_on_screen`), `keyboard.rs` (`library_action`), `main_window.slint` (the Library's key arm, `kb-compare`),
//! `photo_menu_core.rs` (`Row::off_in_library`, the tile menu's two rows), `view_rows.rs` (`ViewRow::off_in_library`),
//! `roll_menubar.rs` (`open_acts`). A child of `roll_view_rows_tests.rs`, on its rig and helpers (`menu_rig`, `record`, `land`, `bar`,
//! `press`, `compare_button`). Compare is pressed three ways in every case: the Mac's View menu row as its pump presses
//! it (`menu_bar_command`), the title bar's own button by a real click, and Compare's key by a real key event through the
//! window's key ladder into a printable-key handler that does `main.rs`'s binding lookup and then the app's own Library
//! step (`keyboard::library_action`). Each row names the edit that makes it fail.
use super::*;
use std::collections::HashMap;

/// `main.rs`'s printable keys on the rig: the binding map (the default keys, Compare's on `compare`) published to the
/// window's key arms by the app's own publisher (`refresh_basic_keys`), and a handler that looks the key up in that map
/// as `keyboard.rs` does, gives an open menu the action first, keeps the dialog gate, and then runs the app's own
/// Library step.
fn main_keys(rig: &Rig, compare: &str) {
    let mut map: HashMap<String, String> = crate::ACTIONS.iter().map(|(a, _, d)| (a.to_string(), d.to_string())).collect();
    map.insert("compare".into(), compare.into());
    crate::support::refresh_basic_keys(&rig.app, &map);
    flush();
    let (aw, v, n) = (rig.app.as_weak(), rig.view.clone(), rig.notices.clone());
    rig.app.on_key_typed(move |text, repeat| {
        let Some(app) = aw.upgrade() else { return };
        let Some(action) = map.iter().find(|(_, k)| k.as_str() == text.as_str()).map(|(a, _)| a.clone()) else { return };
        if crate::support::key_repeat_ignored(&action, repeat) || app.invoke_menu_action(action.as_str().into(), true) || app.get_modal_open() {
            return;
        }
        if app.get_library_mounted() {
            crate::keyboard::library_action(&app, &v, &n, &action);
        }
    });
}

/// The roll stood so that the view's top edge is at `y` in the layout (the scroller's own placing, as a wheel leaves it).
fn stand_at(rig: &Rig, y: f64) {
    let s = rig.shown();
    let view = f64::from(rig.app.get_roll_view_h());
    let total = TOP_PAD + s.layout.height() + crate::roll_view::end_pad(&rig.app);
    let band = rig.view.borrow_mut().scroll.place(y + TOP_PAD, total, view);
    rig.app.set_roll_band_y(band);
}

/// The first photo of the topmost item (a tile, or a month's or a year's card) whose rectangle is in the view, worked
/// out from the layout's own rectangles.
fn topmost(rig: &Rig) -> usize {
    let s = rig.shown();
    let top = rig.view.borrow().pos(&rig.app) - TOP_PAD;
    let h = f64::from(rig.app.get_roll_view_h());
    let item = (0..s.item_count()).find(|&i| s.layout.tile_rect(i).is_some_and(|t| t.y + t.h > top && t.y < top + h))
        .expect("an item in view");
    s.photo_range(item..item + 1).start
}

/// The first item of the layout's row `row` (items share a row when their rectangles share a top).
fn row_start(rig: &Rig, row: usize) -> usize {
    let s = rig.shown();
    let mut tops: Vec<f64> = (0..s.item_count()).filter_map(|i| s.layout.tile_rect(i).map(|t| t.y)).collect();
    tops.dedup();
    let y = tops[row];
    (0..s.item_count()).find(|&i| s.layout.tile_rect(i).is_some_and(|t| t.y == y)).expect("the row's first item")
}

/// Compare pressed three ways (the Mac's row, the title bar's button, Compare's key `key`): each asks the engine for the
/// photos it opens, in turn.
fn compare_three_ways(rig: &Rig, at: (f32, f32), key: &str) -> Vec<Vec<usize>> {
    press(rig, mm::TAG_COMPARE);
    let mac = asked(rig);
    click(&rig.app, at);
    let button = asked(rig);
    rig.key(key);
    let keyed = asked(rig);
    vec![mac, button, keyed]
}

/// Compare lit three ways: the Mac's row, the title bar's button (written by the tick), and (for the key) the same.
fn compare_lit(rig: &Rig) -> (bool, bool) {
    rig.frame();
    (mm::enabled_for(mm::TAG_COMPARE, &bar(rig)), rig.app.get_library_compare_on())
}

/// The rig dated as `roll_timeline_view_tests.rs`'s card fixture dates its photos: three photos a month, twelve months a
/// year, from January 2024; Timeline then shown at `level` (2 Months, 3 Years).
fn dated(rig: &Rig) {
    let snap = rig.shown();
    let dates = snap.order.photos.iter().enumerate().map(|(i, &p)| {
        let (year, month) = (2024 + i / 36, i / 3 % 12 + 1);
        let at = crate::support::exif_datetime_epoch(&format!("{year}:{month:02}:01 00:00:{:02}", i % 3)).expect("a date");
        (p, crate::library_record::DateSlot::Known(at), 0)
    }).collect();
    rig.view.borrow().session.as_ref().unwrap().model.dates(dates);
    let end = Instant::now() + Duration::from_secs(30);
    while !rig.view.borrow().shown_snapshot().is_some_and(|s| s.revision > snap.revision && s.folders.values()
        .all(|n| (0..n.record.len()).all(|i| n.record.date(i) != crate::library_record::DateSlot::Unread))) {
        rig.frame();
        assert!(Instant::now() < end, "the dates never arrived");
    }
    rig.app.invoke_roll_pick_timeline(true);
}

fn level(rig: &Rig, level: i32, cut: Cut) {
    rig.app.invoke_roll_pick_level(level);
    let end = Instant::now() + Duration::from_secs(30);
    while !rig.view.borrow().shown_snapshot().is_some_and(|s| s.cut == cut) {
        rig.frame();
        assert!(Instant::now() < end, "{cut:?} never showed");
    }
    rig.frame();
}

/// ANSWER 8 A ON MONTHS AND YEARS: nothing outlined (no tile can be, and the keys have not outlined a card) and nothing
/// chosen, Compare A|B is lit on the Mac's View menu and the title bar, and a press of the row, the button or C opens the
/// first photo of the topmost month shown (the roll stood with the view's top across the cards of its third row: that
/// row's first month), and at the landing switches the photo view's own Compare on (B is its own: the next photo); on
/// Years the first photo of the topmost year shown. With a month outlined by the arrow keys (the main session's reading,
/// 13 December 2026), that month's first photo, though the roll was then moved away from it (not the card's cover).
///
/// FALSIFIERS (run red first): `roll_view_rows.rs`, `compare_photo`: `self.row_photo(app)` alone (dark and nothing opens:
/// the old rule); `compare_photo`: without the `keyed` step (the keyed month is not opened: the topmost is).
#[test]
fn on_months_and_years_compare_opens_the_topmost_period_s_first_photo_or_the_keyed_month_s() {
    let rig = Rig::over(&["a".to_string()], 72, 1280.0, 1400.0);
    crate::roll_view::wire_view_rows(&rig.app, &rig.view);
    main_keys(&rig, "c");
    let log = record(&rig);
    dated(&rig);
    level(&rig, 2, Cut::Timeline(TimelineLevel::Months));
    assert!(rig.chosen().is_empty(), "nothing chosen");
    assert_eq!(compare_lit(&rig), (true, true), "Months, nothing outlined or chosen: Compare is lit on the bar and the title bar");
    let at = compare_button(&rig, |t| t == "Compare A/B");
    // The view's top across the middle of the third row of month cards.
    let third = row_start(&rig, 2);
    let card = rig.shown().layout.tile_rect(third).expect("the card");
    stand_at(&rig, card.y + card.h / 2.0);
    let want = rig.shown().photo_range(third..third + 1).start;
    assert!(want > 0, "the topmost month is not the Library's first");
    assert_eq!(topmost(&rig), want, "the topmost month in view is the third row's first");
    assert_eq!(compare_three_ways(&rig, at, "c"), vec![vec![want]; 3], "the row, the button and C open the topmost month's first photo");
    let keys = rig.shown().order.photos.to_vec();
    land(&rig, &keys);
    assert_eq!(take(&log), ["toggle-compare"], "the photo view's own Compare, once, at the landing");
    back(&rig);
    // Years.
    level(&rig, 3, Cut::Timeline(TimelineLevel::Years));
    assert_eq!(compare_lit(&rig), (true, true), "Years: lit");
    let last = rig.shown().item_count() - 1;
    let card = rig.shown().layout.tile_rect(last).expect("the card");
    stand_at(&rig, card.y + card.h / 2.0);
    let want = topmost(&rig);
    assert_eq!(compare_three_ways(&rig, at, "c"), vec![vec![want]; 3], "Years: the topmost year's first photo");
    // A month outlined by the keys, then the roll moved away from it.
    level(&rig, 2, Cut::Timeline(TimelineLevel::Months));
    rig.app.invoke_roll_key(4); // Home: the first month
    rig.app.invoke_roll_key(1); // Right: the second month
    let second = rig.shown().photo_range(1..2).start;
    let card = rig.shown().layout.tile_rect(third).expect("the card");
    stand_at(&rig, card.y + card.h / 2.0);
    assert_ne!(topmost(&rig), second, "the keyed month is not the topmost");
    assert_eq!(compare_three_ways(&rig, at, "c"), vec![vec![second]; 3], "the keyed month's first photo");
}

/// ANSWER 8 A ON A PHOTO ARRANGEMENT (Folder): nothing outlined (the state an aimed entry leaves while its photo's
/// folder has not arrived) and nothing chosen, Compare is lit and the row, the button and C open the first photo on screen
/// (the roll stood down from its top: the first photo of the topmost row in view); with no photo on screen
/// (the roll stood past its end), the Library's first photo. With a changed binding (Compare on K) K opens it and C does
/// nothing.
///
/// FALSIFIERS (run red first): `roll_view_rows.rs`, `compare_photo`: `self.row_photo(app)` alone (dark, nothing opens);
/// `main_window.slint`, the Library's key arm: without `|| e.text == root.kb-compare` (C and K do nothing).
#[test]
fn on_folder_with_nothing_outlined_compare_opens_the_first_photo_on_screen() {
    let rig = menu_rig(&["a", "b"], 40);
    crate::roll_view::wire_view_rows(&rig.app, &rig.view);
    main_keys(&rig, "c");
    let _log = record(&rig);
    let no_outline = || {
        rig.view.borrow_mut().session.as_mut().unwrap().current = Current::Aimed;
        assert_eq!(rig.view.borrow().session.as_ref().unwrap().current, Current::Aimed, "no photo outlined");
    };
    no_outline();
    assert_eq!(compare_lit(&rig), (true, true), "Folder, nothing outlined or chosen: lit");
    no_outline();
    let at = compare_button(&rig, |t| t == "Compare A/B");
    let tile = rig.shown().layout.tile_rect(row_start(&rig, 3)).expect("the tile");
    stand_at(&rig, tile.y + tile.h / 2.0);
    let fourth = topmost(&rig);
    assert!(fourth > 0, "the roll stands away from its top");
    assert_eq!(compare_three_ways(&rig, at, "c"), vec![vec![fourth]; 3], "the first photo on screen");
    // No photo on screen: the Library's first.
    rig.app.set_roll_band_y(-1.0e7);
    assert!(rig.view.borrow().first_on_screen(&rig.app).is_none(), "no photo on screen");
    press(&rig, mm::TAG_COMPARE);
    rig.key("c");
    assert_eq!(asked(&rig), [0, 0], "the row and C open the Library's first photo");
    stand_at(&rig, tile.y + tile.h / 2.0);
    // A changed binding.
    main_keys(&rig, "k");
    rig.key("c");
    assert!(asked(&rig).is_empty(), "C does nothing once Compare is on K");
    rig.key("k");
    assert_eq!(asked(&rig), [fourth], "K opens what the button opens");
}

/// A LIBRARY OF ONE PHOTO, nothing outlined and nothing chosen: Compare stays dark on the Mac's View menu and the title
/// bar, and neither the row nor C opens anything ("Compare needs at least two photos").
///
/// FALSIFIER (run red first): `roll_view_rows.rs`, `publish_compare`: `n >= 1` (the button lit with one photo).
#[test]
fn with_one_photo_and_nothing_outlined_compare_stays_dark() {
    let one = menu_rig(&["a"], 1);
    crate::roll_view::wire_view_rows(&one.app, &one.view);
    main_keys(&one, "c");
    one.view.borrow_mut().session.as_mut().unwrap().current = Current::Aimed;
    assert_eq!(compare_lit(&one), (false, false), "one photo: dark");
    one.view.borrow_mut().session.as_mut().unwrap().current = Current::Aimed;
    press(&one, mm::TAG_COMPARE);
    one.key("c");
    assert!(asked(&one).is_empty(), "one photo: nothing opens");
}

/// ANSWER 16: ZOOM TO FIT AND THE INFO PANEL ROW ARE SWITCHED OFF IN THE LIBRARY. With a photo outlined: the tile's
/// right-click menu shows "Zoom to fit" and the info panel row greyed, and a press of either opens nothing and does
/// nothing (no landing waits: a later click's landing does only its own switch); Immersive stays lit. The Mac's View menu:
/// both rows dark, also in the Library's full view, and a press opens nothing; Zoom 1:1 stays lit. Z and I do nothing.
/// In the photo view both menu rows are lit by its own rule.
///
/// FALSIFIER (run red first): `photo_menu_core.rs`, `Row::off_in_library`: `false` (both rows lit and opening the photo).
#[test]
fn zoom_to_fit_and_the_info_panel_row_are_greyed_and_inert_in_the_library() {
    use crate::photo_menu::{self as pm, Row, Source};
    let rig = menu_rig(&["a", "b"], 4);
    main_keys(&rig, "c");
    let log = record(&rig);
    let keys = rig.shown().order.photos.to_vec();
    let r = rig.rank_of("b", 1);
    let info = rig.app.get_info_cmd_title().to_string();
    for words in ["Zoom to fit", info.as_str()] {
        rig.outline(r);
        rig.menu_on(r);
        assert!(rig.app.get_ctx_open(), "{words}: the menu opened");
        assert!(!rig.row_enabled(words), "{words} is greyed in the Library");
        assert!(rig.row_enabled("Immersive (fullscreen)"), "Immersive stays lit");
        rig.press_row(words);
        rig.app.set_ctx_open(false);
        flush();
        assert!(asked(&rig).is_empty(), "{words}: nothing opens");
    }
    // The Mac's View menu, in the Library and in its full view.
    for immersive in [false, true] {
        rig.app.set_immersive(immersive);
        rig.outline(r);
        let s = bar(&rig);
        assert!(!mm::enabled_for(mm::TAG_ZOOM_FIT, &s) && !mm::enabled_for(mm::TAG_INFO_PANEL, &s), "immersive {immersive}: both dark");
        assert!(mm::enabled_for(mm::TAG_ZOOM_11, &s), "immersive {immersive}: Zoom 1:1 lit");
        press(&rig, mm::TAG_ZOOM_FIT);
        press(&rig, mm::TAG_INFO_PANEL);
        assert!(asked(&rig).is_empty(), "immersive {immersive}: nothing opens");
    }
    rig.app.set_immersive(false);
    flush();
    // Z and I.
    rig.key("z");
    rig.key("i");
    assert!(asked(&rig).is_empty(), "Z and I open nothing");
    // Nothing waits for a landing.
    rig.click_with(r, false, false);
    assert_eq!(asked(&rig), [r]);
    land(&rig, &keys);
    assert!(take(&log).is_empty(), "no row was left waiting");
    // The photo view's own rows.
    let mut f = pm::MenuFacts::at_rest(&rig.app);
    f.roll = None;
    let mut live = rig.app.get_menu_live();
    live.at_fit = false;
    live.immersive = false;
    assert!(pm::view(Row::ZoomToFit, Source::PhotoView, &f, &live).enabled, "the photo view: Zoom to fit lit when zoomed");
    assert!(pm::view(Row::InfoPanel, Source::PhotoView, &f, &live).enabled, "the photo view: the info panel row lit");
}

/// THE INFO PANEL ROW IN THE LIBRARY'S FULL VIEW (the owner, 13 December 2026, question 31: one rule for the info panel
/// in the Library, greyed there everywhere): the tile's menu opened in the Library's full view shows it greyed and its
/// press opens nothing.
///
/// FALSIFIER (run red first): `photo_menu_core.rs`, `view`, the info panel row: `roll.is_some() || !live.immersive` (lit
/// over the Library whatever the full view).
#[test]
fn the_info_panel_row_is_greyed_in_the_library_s_full_view() {
    let rig = menu_rig(&["a", "b"], 4);
    rig.app.set_immersive(true);
    flush();
    let r = rig.rank_of("a", 2);
    let info = rig.app.get_info_cmd_title().to_string();
    rig.outline(r);
    rig.menu_on(r);
    assert!(rig.app.get_ctx_open(), "the menu opened in the full view");
    assert!(!rig.row_enabled(&info), "the info panel row is greyed in the Library's full view");
    rig.press_row(&info);
    assert!(asked(&rig).is_empty(), "nothing opens");
}

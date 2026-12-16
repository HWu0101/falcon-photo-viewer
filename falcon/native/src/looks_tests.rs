//! Rows for the owner's picks of 27 November 2026 on the Library's folder groups and the jump lists:
//! - "(this folder)": the heading of the photos lying directly in a shoot's own folder, inside its opened group, and
//!   its line in the hint's tooltip, in both languages (`roll_headings::part_words`);
//! - a folder's heading inside an opened group stands closer: the same space above and under its text, smaller than a
//!   standard heading's (`roll_layout::FixedCells::with_parts`);
//! - the two jump lists (Settings' section list, the Review panel's jump list) fade in and out with the new glass
//!   (`JumpLatch`, ui/widgets.slint), and come and go at once with legacy blur and with "Interface motion" off.
//!
//! The window rows run the real `MainWindow` under Slint's testing backend (`test_rig`); the lists are held open by
//! the developer input `dbg-jumplist` (the latch's `force`), as the lane H rows open them. Each row names the edit
//! that makes it fail.
use std::sync::Arc;
use std::time::Duration;

use crate::glass_registry::{self, GlassId};
use crate::roll_headings::{float_words, name_words, tip_words};
use crate::roll_layout::{CellSize, CutLayout, FixedCells, RollLayout, Viewport};
use crate::roll_model::{Category, Part, Shape, Slice};
use crate::test_rig::{boot_moving, click, find, flush, frame, rect, rect_of, E};
use crate::ui;
use slint::ComponentHandle;

/// A shoot's own group made of its own folder and two folders in it.
fn group() -> Slice {
    let part = |path: &str, photos: usize| Part { folder: 0, path: path.into(), photos, span: None };
    Slice {
        root: 0, name: "Trip 2026".into(), merged: true, place: Arc::from([]), category: Category::Own, holder: Some("Trip 2026".into()),
        parts: Arc::from([part("/", 12), part("/ day1", 30), part("/ Picks / export", 193)]), shape: Shape::Combined, ranks: 0..235,
        folders: Vec::new(), date_span: None, dates_settled: true, states: Vec::new(),
    }
}

/// THE OWNER, 27 November 2026: "\"(this folder)\" (no slash needed as is not nested)". The photos lying directly in
/// the shoot's own folder read "(this folder)" as their heading inside the opened group, as their line in the hint's
/// tooltip and in the floating heading's grey part; a nested folder keeps its path with its slashes; in Chinese the
/// pack's words.
///
/// FALSIFIER (seen red): `part_words` gives the path back for "/" (the heading reads "/" again); or the Chinese entry
/// is taken out of `translations/zh-CN.json` (the Chinese half fails).
#[test]
fn looks_the_shoots_own_folder_reads_this_folder_in_both_languages() {
    let combined = group();
    let own = Slice { shape: Shape::Folder { group: 0, part: 0 }, ranks: 0..12, ..group() };
    let nested = Slice { shape: Shape::Folder { group: 0, part: 2 }, ranks: 42..235, ..group() };
    crate::i18n::use_english();
    assert_eq!(name_words(&own), "(this folder)");
    assert_eq!(tip_words(&combined), "(this folder)\n/ day1\n/ Picks / export", "the tooltip lists the folders as their headings read");
    assert_eq!(float_words(&own), ("Trip 2026".to_owned(), "(this folder), 12 photos".to_owned()));
    assert_eq!(name_words(&nested), "/ Picks / export", "a nested folder keeps its path");
    assert_eq!(float_words(&nested), ("Trip 2026".to_owned(), "/ Picks / export, 193 photos".to_owned()), "the floating heading as built");
    assert_eq!(name_words(&combined), "Trip 2026", "the group's own heading is its name");
    crate::i18n::use_test_pack("zh-CN", "none", include_str!("../translations/zh-CN.json"));
    let chinese = (name_words(&own), tip_words(&combined), name_words(&nested));
    crate::i18n::use_english();
    assert_eq!(chinese, ("（此文件夹）".to_owned(), "（此文件夹）\n/ day1\n/ Picks / export".to_owned(), "/ Picks / export".to_owned()));
}

/// The places the heading's line gives its text (ui/roll_heading.slint): a folder's heading in an opened group draws
/// its text in a box 15 high, 5 px down its 28 px line; under it the line keeps 8 px to its tiles.
const PART_TEXT: (f64, f64) = (5.0, 20.0);
/// A group's own name: a box 16 high at the line's top.
const NAME_BOTTOM: f64 = 16.0;

/// The distances around each heading of a roll whose slices 2 and 3 are the folders of the opened group 1:
/// [the first folder's text from its group's heading's text, the first folder's text to its tiles, the second folder's
/// text from the tiles above, the second folder's text to its tiles, the group's own heading from the tiles above, the
/// next standard heading from the tiles above, that heading's line to its tiles].
fn distances(l: &dyn RollLayout) -> [f64; 7] {
    let head = |i: usize| l.heading_rect(i).expect("a heading").y;
    let top = |rank: usize| l.tile_rect(rank).expect("a tile").y;
    let bottom = |rank: usize| { let r = l.tile_rect(rank).expect("a tile"); r.y + r.h };
    [
        head(2) + PART_TEXT.0 - (head(1) + NAME_BOTTOM),
        top(5) - (head(2) + PART_TEXT.1),
        head(3) + PART_TEXT.0 - bottom(7),
        top(8) - (head(3) + PART_TEXT.1),
        head(1) - bottom(4),
        head(4) - bottom(11),
        top(12) - head(4),
    ]
}

/// THE OWNER, 27 November 2026: "closer together (I did not see a sample but I would assume it means same spacing above
/// and beneath the text, and that spacing is smaller than standard titles)". A folder's heading inside an opened group
/// has 8 px above its text and 8 px under it (the space every heading keeps under its text), counted from the tiles
/// above it or, for the group's first folder, from the text of the group's own heading; the group's own heading and
/// every heading outside an opened group keep 20 px above their line and 28 px from the line's top to their tiles (the
/// owner's pick "C" of 28 November 2026);
/// with no folder named the layout is `FixedCells::new`'s, value for value. The rows, the hit test and the headings
/// in view follow the same places, also after the window is resized to another number of columns.
///
/// FALSIFIER (seen red): in `FixedCells::with_parts` give a folder's heading the standard space (`rows.after_band()`
/// for every slice); or in `FixedCells::resized` re-index with a lead of 0.0 (the resized half fails).
#[test]
fn looks_a_folders_heading_in_an_opened_group_has_equal_smaller_space_above_and_under_its_text() {
    let slices = [0..5, 5..5, 5..8, 8..12, 12..20];
    let part = [false, false, true, true, false];
    let closer = FixedCells::with_parts(960.0, CellSize::MEDIUM, &slices, &part);
    let want = [8.0, 8.0, 8.0, 8.0, 20.0, 20.0, 28.0];
    assert_eq!(distances(&closer), want);
    let standard = FixedCells::new(960.0, CellSize::MEDIUM, &slices);
    assert_eq!(distances(&standard), [37.0, 8.0, 25.0, 8.0, 20.0, 20.0, 28.0], "premise: the standard spaces");
    let none = FixedCells::with_parts(960.0, CellSize::MEDIUM, &slices, &[false; 5]);
    for i in 0..5 {
        assert_eq!(none.heading_rect(i), standard.heading_rect(i), "no folder named: the standard heading {i}");
        assert_eq!(closer.heading_rect(i).map(|r| (r.x, r.w, r.h)), standard.heading_rect(i).map(|r| (r.x, r.w, r.h)), "heading {i}: its line as before");
    }
    assert_eq!((closer.heading_rect(0), closer.heading_rect(1)), (standard.heading_rect(0), standard.heading_rect(1)), "what stands above the opened group does not move");
    assert_eq!(none.height(), standard.height());
    // The rows, the hit test and the headings in view are the same places.
    let check = |l: &dyn RollLayout, what: &str| {
        assert_eq!(distances(l), want, "{what}");
        assert_eq!(l.headings_in(0.0..l.height()), [0, 1, 2, 3, 4], "{what}");
        let rows = l.rows_in(0.0..l.height());
        assert_eq!(rows.iter().flat_map(|r| r.ranks.clone()).collect::<Vec<_>>(), (0..20).collect::<Vec<_>>(), "{what}: every photo in a row, in order");
        for rank in 0..20 {
            let r = l.tile_rect(rank).unwrap();
            assert_eq!(l.tile_at(r.x + r.w / 2.0, r.y + r.h / 2.0), Some(rank), "{what}: the tile {rank} under its own middle");
            assert!(rows.iter().any(|row| row.ranks.contains(&rank) && row.rect.y == r.y), "{what}: the tile {rank} in its row");
        }
        for i in 2..4 {
            let h = l.heading_rect(i).unwrap();
            assert_eq!(l.tile_at(h.x + 40.0, h.y + 12.0), None, "{what}: no tile under the folder heading {i}");
        }
        let last = l.tile_rect(19).unwrap();
        assert_eq!(l.height(), last.y + last.h, "{what}: the roll ends under its last row");
    };
    check(&closer, "as laid");
    let resized = CutLayout::Cells(closer).resized(Viewport::from(520.0), CellSize::MEDIUM).expect("another width");
    check(&resized, "resized to another number of columns");
}

// ───────────────────────────── The jump lists' fade ─────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
enum List { Sections, Review }

impl List {
    fn id(self) -> GlassId { if self == List::Sections { GlassId::Sections } else { GlassId::Jump } }
    fn picture(self) -> &'static str {
        if self == List::Sections { "MainWindow::glasssecj" } else { "MainWindow::selwrap / ReviewPanel::glassjump" }
    }
    fn element(self, app: &ui::MainWindow) -> Option<E> {
        E::find_by_element_type_name(app, if self == List::Sections { "SectionJump" } else { "PhotoJump" }).next()
    }
    /// The list's opacity as drawn; `None` while it is not mounted.
    fn opacity(self, app: &ui::MainWindow) -> Option<f32> { self.element(app).map(|e| e.computed_opacity()) }
    /// Whether its glass's registry row is mounted.
    fn registered(self, app: &ui::MainWindow) -> bool {
        if self == List::Sections { app.get_secj_mounted() } else { app.get_jump_mounted() }
    }
    /// The card's rectangle in the window (the rectangle its spot reports).
    fn card(self, app: &ui::MainWindow) -> crate::test_rig::R {
        if self == List::Sections { rect(&self.element(app).expect("mounted")) } else { rect_of(app, "PhotoJump::card").expect("the card") }
    }
}

/// The window with the list's panel open and everything settled; `glass`: the new glass with the big panels' glass
/// (the lists' look gate, `big-d`), else legacy blur; `motion`: "Interface motion".
fn scene(list: List, glass: bool, motion: bool) -> ui::MainWindow {
    let app = boot_moving(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_motion_ui(motion);
    if glass {
        app.set_glass_on(true);
        app.set_glass_big(true);
        app.set_glass_under(2);
    }
    assert_eq!(app.get_big_d(), glass, "premise: the lists' look gate");
    match list {
        List::Sections => app.set_settings_open(true),
        List::Review => {
            app.set_sel_open(true);
            crate::review_rows_tests::show_whole_list(&app, crate::window_glass::glass_wire_tests::review_rows(300));
            frame(&app);
            let picks = crate::support::jump_rows(300, app.get_review_jump_n().max(0) as usize);
            app.set_review_jump_rows(slint::ModelRc::new(slint::VecModel::from(picks.iter().map(|&r| r as i32).collect::<Vec<i32>>())));
            crate::review_rows_tests::show_jump_entries(&app);
        }
    }
    step(&app, 1000); // the panel's own entrance has landed
    app
}

/// `ms` of the app's clock, then what a frame's start does.
fn step(app: &ui::MainWindow, ms: u64) {
    if ms > 0 { i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms)); }
    flush();
    frame(app);
    flush();
}

/// Writes the card's glass slot for the rectangle it reports now, as `BeforeRendering` does.
fn plan_glass(app: &ui::MainWindow, list: List) {
    let r = glass_registry::report(app, list.id()).rect;
    assert!(r.w > 0.0 && r.h > 0.0, "{list:?}: the card reports its rectangle");
    glass_registry::set_slot(app, list.id(), ui::GlassSlot { on: true, fx: r.x, fy: r.y, fw: r.w, fh: r.h, clip_w: 64, clip_h: 64, w: r.w, h: r.h, ..Default::default() });
}

fn picture_opacity(app: &ui::MainWindow, list: List) -> f32 {
    find(app, list.picture()).first().map_or(0.0, |e| e.computed_opacity())
}

/// THE OWNER, 27 November 2026, of how the jump lists appear and disappear: "I want fade animations". With the new
/// glass, when the list opens it is mounted at opacity 0 and fades to 1 in the app's standard fade (`Theme.anim`,
/// 120 ms, `ease`); when it closes it stays mounted, fades to 0 and is gone when the fade has landed. Its glass picture
/// has the list's own opacity in every frame, the first included (no frame where one stands without the other), and
/// its glass's registry row stays mounted until the list has gone. While it fades out it takes no pointer (a click on
/// it jumps nowhere); an opening during a fade-out goes on from the opacity it had. The window asks for frames only
/// while a fade runs: none once it has landed, open or gone.
///
/// FALSIFIERS (each seen red): `JumpLatch.shown` is `open` alone (the list is gone in the frame it closes); the list's
/// `opacity: latch.amount` is taken off the host (it shows whole in its first frame); the glass picture keeps
/// `? 1 : 0` (the glass stands whole under a fading list); `live: latch.open` is taken off the host (a click on the
/// Review panel's list fading out jumps; one on Settings' list is taken by the list and Settings stays open); the
/// host's `jump-shown` / `secj-open` follows `open` (the glass's row leaves when the fade-out begins).
fn the_list_fades(list: List) {
    let app = scene(list, true, true);
    let o = |app: &ui::MainWindow| list.opacity(app);
    assert_eq!((o(&app), list.registered(&app)), (None, false), "{list:?}: closed");
    assert!(!app.window().has_active_animations(), "{list:?}: premise: the window is at rest");

    // Opening: the first frame at 0, the middle between, landed at 1; the glass with it in every frame.
    app.set_dbg_jumplist(true);
    step(&app, 0);
    assert_eq!(o(&app), Some(0.0), "{list:?}: mounted at 0 in its first frame");
    assert!(list.registered(&app), "{list:?}: its glass's row is mounted with it");
    plan_glass(&app, list);
    assert_eq!(picture_opacity(&app, list), 0.0, "{list:?}: the glass at 0 with it");
    assert!(app.window().has_active_animations(), "{list:?}: the fade asks for frames while it runs");
    let mut seen = vec![0.0];
    for at in [30, 60, 90] {
        step(&app, 30);
        let now = o(&app).expect("mounted");
        assert!(now > *seen.last().unwrap() && now < 1.0, "{list:?}: opening, {at} ms: {now} after {seen:?}");
        assert_eq!(picture_opacity(&app, list), now, "{list:?}: opening, {at} ms: the glass has the list's opacity");
        seen.push(now);
    }
    step(&app, 30);
    assert_eq!((o(&app), picture_opacity(&app, list)), (Some(1.0), 1.0), "{list:?}: landed at 120 ms");
    seen.push(1.0);
    println!("{list:?} opening, opacity at 0, 30, 60, 90, 120 ms: {seen:?}");
    step(&app, 40);
    assert!(!app.window().has_active_animations(), "{list:?}: open and landed: no frame asked");

    // Open, it takes the pointer: a click on its far end jumps.
    let place = |app: &ui::MainWindow| match list {
        List::Sections => rect_of(app, "MainWindow::body").map(|r| r.1),
        List::Review => Some(app.get_sel_vp_y()),
    };
    let card = list.card(&app);
    let (cx, far, near) = (card.0 + card.2 / 2.0, card.1 + card.3 - 16.0, card.1 + 16.0);
    let before = place(&app).expect("the panel's list");
    click(&app, cx, far);
    step(&app, 300);
    let jumped = place(&app).expect("the panel's list");
    assert!((jumped - before).abs() > 20.0, "{list:?}: premise: a click on the open list jumps ({before} to {jumped})");
    assert_eq!(o(&app), Some(1.0), "{list:?}: still open (held by the developer input)");
    plan_glass(&app, list);

    // Closing: mounted, fading, taking no pointer; gone when the fade has landed.
    app.set_dbg_jumplist(false);
    step(&app, 0);
    assert_eq!((o(&app), list.registered(&app)), (Some(1.0), true), "{list:?}: still whole and registered in the frame it closes");
    let mut seen = vec![1.0];
    for at in [30, 60, 90] {
        step(&app, 30);
        let now = o(&app).expect("mounted while it fades out");
        assert!(now < *seen.last().unwrap() && now > 0.0, "{list:?}: closing, {at} ms: {now} after {seen:?}");
        assert_eq!(picture_opacity(&app, list), now, "{list:?}: closing, {at} ms: the glass has the list's opacity");
        assert!(list.registered(&app), "{list:?}: closing, {at} ms: its glass's row stays");
        seen.push(now);
    }
    // The click goes to what lies under the list, as it does once the list has gone (under Settings' list that is the
    // photo, where a click closes Settings).
    click(&app, cx, near);
    flush();
    assert!(place(&app).is_none_or(|p| p == jumped), "{list:?}: a click on the list fading out jumps nowhere ({:?}, it stood at {jumped})", place(&app));
    if list == List::Sections {
        assert!(!app.get_settings_open(), "{list:?}: the click on the list fading out reached the photo under it (Settings closes)");
    }
    step(&app, 30);
    assert_eq!((o(&app), list.registered(&app)), (None, false), "{list:?}: gone at 120 ms, its glass's row with it");
    seen.push(0.0);
    println!("{list:?} closing, opacity at 0, 30, 60, 90, 120 ms: {seen:?}");
    step(&app, 400); // (Settings, closed by that click, has left too)
    assert!(!app.window().has_active_animations(), "{list:?}: gone: no frame asked");

    // An opening during a fade-out turns round from where it is.
    crate::test_rig::hover(&app, 2.0, 2.0);
    if list == List::Sections {
        app.set_settings_open(true);
        step(&app, 1000);
    }
    app.set_dbg_jumplist(true);
    step(&app, 0); // the fade's clock starts with the frame that first draws the list
    step(&app, 200);
    assert_eq!(o(&app), Some(1.0), "{list:?}: premise: open again and whole");
    app.set_dbg_jumplist(false);
    step(&app, 0);
    step(&app, 60);
    let low = o(&app).expect("fading out");
    assert!(low > 0.0 && low < 1.0, "{list:?}: premise: mid fade-out ({low})");
    app.set_dbg_jumplist(true);
    step(&app, 0);
    assert_eq!(o(&app), Some(low), "{list:?}: it turns round from where it is");
    step(&app, 30);
    let up = o(&app).expect("fading in");
    assert!(up > low && up < 1.0, "{list:?}: and rises from there ({low} to {up})");
    step(&app, 90);
    assert_eq!(o(&app), Some(1.0), "{list:?}: to whole in the fade's 120 ms");
}

#[test]
fn looks_settings_section_list_fades_in_and_out_with_its_glass() { the_list_fades(List::Sections); }

#[test]
fn looks_the_review_panels_jump_list_fades_in_and_out_with_its_glass() { the_list_fades(List::Review); }

/// With LEGACY BLUR the two lists keep their behaviour (the old look changes only when the owner asks for it by name):
/// whole in the frame they open, gone in the frame they close, no frame asked for either. The same with the new glass
/// and "Interface motion" off (as the app's other surfaces that come and go).
///
/// FALSIFIERS (each seen red): the hosts' `fades` drops its look gate (`root.motion` / `root.motion-ui` alone: with
/// legacy blur the list opens at 0); or drops its motion gate (`root.glass-look` / `root.big-d` alone: with "Interface
/// motion" off the list opens at 0).
#[test]
fn looks_with_legacy_blur_or_motion_off_the_lists_come_and_go_at_once() {
    for list in [List::Sections, List::Review] {
        for (glass, motion) in [(false, true), (false, false), (true, false)] {
            let app = scene(list, glass, motion);
            let what = format!("{list:?}, glass {glass}, motion {motion}");
            app.set_dbg_jumplist(true);
            step(&app, 0);
            assert_eq!(list.opacity(&app), Some(1.0), "{what}: whole in the frame it opens");
            if glass {
                plan_glass(&app, list);
                assert_eq!(picture_opacity(&app, list), 1.0, "{what}: its glass whole");
            }
            step(&app, 60);
            assert_eq!(list.opacity(&app), Some(1.0), "{what}: and it stays whole");
            app.set_dbg_jumplist(false);
            step(&app, 0);
            assert_eq!((list.opacity(&app), list.registered(&app)), (None, false), "{what}: gone in the frame it closes");
        }
    }
}

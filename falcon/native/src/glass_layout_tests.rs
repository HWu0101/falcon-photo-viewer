//! Glass trial, the layout lane (12 November 2026, branch `claude/glass-trial-ui`): rig tests for the four
//! pieces built there: the fullscreen line (brief 6), the menus' tighter rows, the A/B Compare bar's even
//! gaps and its two buttons' rectangles, the floating EXIF panel's list. Headless (Slint's testing backend,
//! no window, no GPU). Each test names the edit that makes it fail.
//!
//! The helpers are this module's own small copies of the geometry rig's (`tipgeom_tests.rs`), so this lane
//! never edits that shared file.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use crate::test_rig::{boot, click, find, flush, hover, rect};
use crate::ui;

fn count(app: &ui::MainWindow, id: &str) -> usize {
    E::find_by_element_id(app, id).count()
}

/// The one element `id` names (an element's id, or a part of a named instance: `test_rig::find`).
fn one(app: &ui::MainWindow, id: &str) -> E {
    let mut it = find(app, id).into_iter();
    let h = it.next().unwrap_or_else(|| panic!("{id} is not mounted"));
    assert!(it.next().is_none(), "{id} must be unique");
    h
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.51
}

// ── 1. The fullscreen line (brief 6) ──────────────────────────────────────────────────────────────────

/// Single-view fullscreen, `w` x `h`, the material at `glass`, a flagged photo with 3 stars in the
/// selection, the develop panel on (so today's peek has a context).
fn fullscreen(w: f32, h: f32, glass: bool) -> ui::MainWindow {
    let app = boot(w, h);
    app.set_empty_state(false);
    app.set_compare(false);
    app.set_raw_open(true);
    app.set_raw_min(false);
    app.set_info_open(true);
    app.set_flagged(true);
    app.set_rejected(false);
    app.set_rating(3);
    app.set_cur_in_selection(true);
    app.set_count_selected(4);
    app.set_cur_has_raw(true);
    app.set_cur_has_finished(true);
    app.set_cur_finished_format("JPG".into());
    app.set_info_name("IMG_1017".into());
    app.set_glass_on(glass);
    app.set_immersive(true);
    flush();
    hover(&app, w / 2.0, h / 3.0);
    app
}

struct Reveal {
    chip: Cell<i32>,
    raw: Cell<i32>,
    info: Cell<i32>,
}

impl Reveal {
    fn new() -> Self {
        Reveal { chip: Cell::new(0), raw: Cell::new(0), info: Cell::new(0) }
    }
    fn tick(&self, app: &ui::MainWindow, n: i32) {
        for _ in 0..n {
            crate::operation_notices::step_immersive_reveal(app, &self.chip, &self.raw, &self.info);
        }
        flush();
    }
}

/// AT REST ONLY THE ACTIVE MARKS (TAIL-LIT), NO SHADE; THE BAND BRINGS THE WHOLE LINE; LEAVING IT LETS THE
/// LINE GO AFTER THE ROW'S LINGER; THE CARD AND THE PEEK ARE GONE.
///
/// FALSIFIER: draw an unlit mark at full strength at rest (`fs-flag-a` / `fs-rej-a` without the lit
/// term), mount the shade at rest, keep the corner zone (`br-hot` without the band), let the line's
/// countdown load today's setting instead of the row (`reveal_arm`), or leave `!fs-line-on` off the card's
/// mount, and this fails.
#[test]
fn the_fullscreen_line_rests_on_its_active_marks_and_the_band_brings_the_rest() {
    let (w, h) = (1440.0, 900.0);
    let app = fullscreen(w, h, true);
    let r = Reveal::new();
    r.tick(&app, 1);
    assert!(app.get_fs_line_on() && count(&app, "MainWindow::fsline") == 1, "the line is mounted in fullscreen");
    assert_eq!(count(&app, "MainWindow::cullcard"), 0, "the card is replaced");
    // At rest: the lit flag and CHECK only; no shade, nothing else.
    assert!(!app.get_fs_line_shown());
    assert_eq!(count(&app, "MainWindow::fsshade"), 0, "no shade at rest");
    assert_eq!((app.get_fs_flag_a(), app.get_fs_rej_a(), app.get_fs_empty_star_a(), app.get_fs_line_eff()), (1.0, 0.0, 0.0, 0.0));
    assert_eq!(count(&app, "MainWindow::fscheck"), 1, "CHECK: the photo is in the selection");
    app.set_cur_in_selection(false);
    flush();
    assert_eq!(count(&app, "MainWindow::fscheck"), 0, "no CHECK for a photo outside the selection");
    app.set_cur_in_selection(true);
    // The bottom-left corner (today's peek zone) does nothing now; the band, full width, brings the line.
    hover(&app, 40.0, h - 120.0); // inside 140 px of the bottom, at the left edge
    assert!(app.get_chip_corner_hot(), "the band arms at the left end too");
    assert!(!app.get_raw_corner_hot(), "the peek's corner is off");
    r.tick(&app, 1);
    assert!(!app.get_raw_revealed(), "the peek never reveals beside the line");
    assert!(app.get_fs_line_shown());
    assert_eq!(count(&app, "MainWindow::fsshade"), 1, "the deeper shade comes with the line");
    assert_eq!((app.get_fs_flag_a(), app.get_fs_rej_a(), app.get_fs_empty_star_a(), app.get_fs_line_eff()), (1.0, 1.0, 0.45, 1.0)); // CL6: 45 %
    hover(&app, w / 2.0, h - 141.0);
    assert!(!app.get_chip_corner_hot(), "141 px up is outside the band");
    // It lingers for the row's time (start: the owner's 1 s = 60 ticks, 13 November 2026), then goes.
    let linger = app.get_glass_line_linger();
    assert_eq!(linger, crate::support::reveal_linger_frames(1));
    r.tick(&app, linger - 1);
    assert!(app.get_fs_line_shown(), "still up one tick short of the linger");
    r.tick(&app, 1);
    assert!(!app.get_fs_line_shown(), "gone on the linger");
    // Another step of the row (2 s) is the countdown's.
    app.set_glass_line_linger(120);
    hover(&app, w / 2.0, h - 10.0);
    r.tick(&app, 1);
    hover(&app, w / 2.0, h / 3.0);
    r.tick(&app, 119);
    assert!(app.get_fs_line_shown(), "still up one tick short of the row's 2 s");
    r.tick(&app, 1);
    assert!(!app.get_fs_line_shown(), "the row's 2 s");
    // A mark changed with a key arms the same countdown with the same row (one owner).
    assert_eq!(crate::operation_notices::reveal_arm(&app), 120);
}

/// THE PIN KEEPS THE LINE; A CLICK AT REST GOES TO THE PHOTO; THE MARKS ARE THE CARD'S CALLBACKS.
///
/// FALSIFIER: drop the pin from `fs-line-shown`, gate a mark's `hit` on anything but the line being up
/// (at rest the click would flag), or route a mark through anything but `set-flag` / `set-rating`, and
/// this fails.
#[test]
fn the_pin_keeps_the_line_and_the_marks_act_only_while_it_is_up() {
    let (w, h) = (1440.0, 900.0);
    let app = fullscreen(w, h, true);
    let r = Reveal::new();
    let flags = Rc::new(RefCell::new(Vec::new()));
    let f2 = flags.clone();
    app.on_set_flag(move |v| f2.borrow_mut().push(v));
    let rates = Rc::new(RefCell::new(Vec::new()));
    let r2 = rates.clone();
    app.on_set_rating(move |v| r2.borrow_mut().push(v));
    let pins = Rc::new(RefCell::new(Vec::new()));
    let p2 = pins.clone();
    app.on_glass_line_pin_toggled(move |v| p2.borrow_mut().push(v));
    r.tick(&app, 1);
    // The flag's place: the right pill's offsets from `fs-right` (W - 10), 34 px up.
    let flag = rect(&one(&app, "MainWindow::fsflag"));
    assert!(near(flag.0, w - 10.0 - 222.0) && near(flag.1, h - 43.0 + 3.0), "the flag at its drawn place: {flag:?}");
    // At rest the flag is not a control: the click reaches the photo.
    click(&app, flag.0 + 14.0, flag.1 + 14.0);
    assert!(flags.borrow().is_empty(), "no mark changes from a click at rest");
    // Up (the pointer in the band), the same click flags through the card's callback.
    hover(&app, w / 2.0, h - 20.0);
    r.tick(&app, 1);
    click(&app, flag.0 + 14.0, flag.1 + 14.0);
    assert_eq!(*flags.borrow(), vec![false], "unflag the flagged photo, as the card does");
    let stars = rect(&one(&app, "MainWindow::fsstars"));
    click(&app, stars.0 + 18.0 * 4.0 + 10.0, stars.1 + 13.0); // the fifth star
    assert_eq!(*rates.borrow(), vec![5]);
    // The pin keeps it after the pointer leaves, past any linger; off again, the line goes.
    let pin = rect(&one(&app, "MainWindow::fspin"));
    assert!(near(pin.0 + pin.2, w - 10.0 - 6.0), "the pin at the right end: {pin:?}");
    click(&app, pin.0 + 14.0, pin.1 + 14.0);
    assert!(app.get_glass_line_pin() && *pins.borrow() == vec![true]);
    hover(&app, w / 2.0, h / 3.0);
    r.tick(&app, 700);
    assert!(app.get_fs_line_shown(), "pinned: it stays");
    assert_eq!(count(&app, "MainWindow::fsshade"), 1, "with its shade (STAY-OVER)");
    app.set_glass_line_pin(false);
    flush();
    assert!(!app.get_fs_line_shown(), "unpinned with the pointer away: it goes");
}

/// CHECK TAKES ITS INK FROM RUST AT REST AND IS WHITE ON THE SHADE; PLACED AT ITS ONE SOURCE.
///
/// FALSIFIER: draw CHECK from anything but `fs-check-geo`, or let the dark ink show over the shade.
#[test]
fn check_is_placed_from_its_geometry_and_white_on_the_shade() {
    let (w, h) = (1280.0, 720.0);
    let app = fullscreen(w, h, true);
    let g = app.get_fs_check_geo();
    let c = rect(&one(&app, "MainWindow::fscheck"));
    assert!(near(c.0, g.x) && near(c.1, g.y) && near(c.2, 16.0), "CHECK at its geometry: {c:?} vs {g:?}");
    assert!(near(g.x, w - 254.0) && near(g.y, h - 34.0), "28 px left of the flag, 34 px up");
    let white = slint::Color::from_rgb_u8(0xf7, 0xf7, 0xf7);
    assert_eq!(app.get_fs_check_ink(), white);
    app.set_fs_check_dark(true);
    assert_eq!(app.get_fs_check_ink(), slint::Color::from_rgb_u8(0x17, 0x17, 0x17), "dark over a bright photo at rest");
    app.set_glass_line_pin(true);
    assert_eq!(app.get_fs_check_ink(), white, "white on the shade");
    // The ink's change takes the one motion gate: with `motion-ui` off (as the rig runs) the glyph's
    // tint lands at once, as the line's own fade does. FALSIFIER: animate it whatever `motion-ui` says.
    assert_eq!(app.get_fs_check_tint(), white, "the glyph shows white on the shade");
    app.set_glass_line_pin(false);
    assert_eq!(app.get_fs_check_tint(), slint::Color::from_rgb_u8(0x17, 0x17, 0x17), "no ease with motion off");
}

/// LEGACY BLUR IS TODAY'S FULLSCREEN: the card in the bottom-right corner zone, the peek in the bottom-left,
/// no line, today's linger.
///
/// FALSIFIER: mount the line without `glass-on`, or let the band replace the corners with legacy blur chosen.
#[test]
fn with_blur_chosen_fullscreen_is_todays_card_and_peek() {
    let (w, h) = (1440.0, 900.0);
    let app = fullscreen(w, h, false);
    let r = Reveal::new();
    assert!(!app.get_fs_line_on());
    assert_eq!(count(&app, "MainWindow::fsline"), 0);
    hover(&app, w / 2.0, h - 20.0);
    assert!(!app.get_chip_corner_hot(), "the bottom middle is not a zone today");
    hover(&app, w - 10.0, h - 10.0);
    assert!(app.get_chip_corner_hot(), "today's bottom-right corner");
    r.tick(&app, 1);
    assert!(app.get_chip_revealed());
    assert_eq!(count(&app, "MainWindow::cullcard"), 1, "today's card");
    hover(&app, 10.0, h - 10.0);
    assert!(app.get_raw_corner_hot(), "today's bottom-left corner");
    assert_eq!(crate::operation_notices::reveal_arm(&app), crate::support::reveal_linger_frames(app.get_reveal_linger_sec()));
}

/// THE INK STEP, END TO END: a bright photo under CHECK makes it dark, a dark one white, a photo near the
/// switch point holds, a new photo starts from white; nothing is read while CHECK is not shown.
///
/// FALSIFIER: read the stage's photo through anything but its `img-*` box, or start a new photo from the
/// last photo's ink, and this fails. (It checks the ink each step gives, not how often it is recomputed.)
#[test]
fn the_ink_follows_the_picture_under_check_and_holds_near_the_switch() {
    use crate::tick::{FastCache, FastEntry, FrostMap};
    let (w, h) = (1280.0, 720.0);
    let app = fullscreen(w, h, true);
    let cache: RefCell<FastCache> = RefCell::new(Default::default());
    let frost: FrostMap = Default::default();
    let gamut = RefCell::new(crate::meta::ShotGamuts::new());
    let rot = crate::support::RotState::new(true);
    let st = RefCell::new(crate::glass_line::LineInk::default());
    let put = |idx: usize, v: u8| {
        let mip: std::sync::Arc<[u8]> = (0..16 * 9).flat_map(|_| [v, v, v, 255]).collect::<Vec<u8>>().into();
        let e = FastEntry { rendition: Default::default(), img: slint::Image::default(), w: 1600, h: 900, blur: mip, bw: 16, bh: 9, dim: 0, turns: 0 };
        cache.borrow_mut().insert(idx, e);
    };
    let step = |idx: usize| crate::glass_line::step_line_ink(&app, idx, &cache, &frost, &gamut, &rot, &st);
    // The photo fills the screen (16:9 on 16:9) so CHECK lies on it.
    app.set_img_aspect(16.0 / 9.0);
    flush();
    assert!(app.get_img_w() > w - 1.0, "the photo fills the width");
    put(0, 240);
    step(0);
    assert!(app.get_fs_check_dark(), "snow under CHECK: dark ink");
    put(0, 20);
    step(0);
    assert!(!app.get_fs_check_dark(), "night under CHECK: white ink");
    // Near the switch: 58 % grey goes dark, then 52 % holds it, 45 % brings white back.
    for (v, want) in [(148u8, true), (133, true), (115, false)] {
        put(0, v);
        step(0);
        assert_eq!(app.get_fs_check_dark(), want, "grey {v}");
    }
    // A new photo at 52 % starts from white.
    put(0, 148);
    step(0);
    assert!(app.get_fs_check_dark());
    put(1, 133);
    step(1);
    assert!(!app.get_fs_check_dark(), "a new photo does not inherit the last one's dark ink");
    // A photo pushed off CHECK's place (zoomed and panned away): the stage colour under it, white.
    put(1, 250);
    app.set_pan_x(-5000.0);
    flush();
    step(1);
    assert!(!app.get_fs_check_dark(), "CHECK over the stage's own dark colour");
    // Not in the selection: nothing is read (the state stays as it was).
    app.set_pan_x(0.0);
    app.set_cur_in_selection(false);
    flush();
    step(1);
    assert!(!app.get_fs_check_dark(), "no read while CHECK is not on screen");
}

// ── 2. The menus' rows ────────────────────────────────────────────────────────────────────────────────

/// One menu's rows from top to bottom: (kind, y, height), kind 'h' header, 's' separator, 'i' item.
fn menu_rows(app: &ui::MainWindow) -> Vec<(char, f32, f32)> {
    let mut v: Vec<(char, f32, f32)> = Vec::new();
    for (ty, k) in [("MenuHeader", 'h'), ("MenuSep", 's'), ("MenuItem", 'i')] {
        for e in E::find_by_element_type_name(app, ty) {
            let (_, y, _, h) = rect(&e);
            v.push((k, y, h));
        }
    }
    v.sort_by(|a, b| a.1.total_cmp(&b.1));
    v
}

/// Opens one of the four menus (0 photo, 1 Review tile, 2 Sort, 3 Language) with the material at `glass`.
fn open_menu(which: usize, glass: bool) -> (ui::MainWindow, &'static str, bool) {
    let app = boot(1200.0, 1100.0); // tall enough that no row is clipped out of a menu's Flickable
    app.set_empty_state(false);
    app.set_glass_on(glass);
    crate::photo_menu::set_facts(&app, |m| { m.header = "IMG_1017".into(); m.plural = false; });
    let (id, rating) = match which {
        0 => {
            app.set_ctx_x(300.0);
            app.set_ctx_y(20.0);
            crate::photo_menu::show(&app, false);
            ("MainWindow::ctxmenu / MenuPanel::panel", true)
        }
        1 => {
            app.set_sel_ctx_x(300.0);
            app.set_sel_ctx_y(60.0);
            crate::photo_menu::show(&app, true);
            ("MainWindow::sctxmenu / MenuPanel::panel", true)
        }
        2 => {
            app.set_sort_menu_x(300.0);
            app.set_sort_open(true);
            ("MainWindow::sortmenu / MenuPanel::panel", false)
        }
        _ => {
            let langs: Vec<slint::SharedString> = ["English", "Deutsch", "Español", "Français", "日本語"].map(Into::into).to_vec();
            app.set_language_options(Rc::new(slint::VecModel::from(langs)).into());
            app.set_language_menu_x(300.0);
            app.set_language_menu_y(200.0);
            app.set_language_menu_w(180.0);
            app.set_language_menu_open(true);
            ("MainWindow::langmenu / MenuPanel::panel", false)
        }
    };
    flush();
    (app, id, rating)
}

/// TIGHTER IN THE GLASS: item rows 26 high and 2 px apart, the name and rating rows 30, the separators'
/// 5 px slot, the file name centred between the menu's top edge and the first line; WITH LEGACY BLUR, today's
/// 30 / 3 / 32 / 7, for the photo menu, the Review-tile menu, the Sort menu and the Language list.
///
/// FALSIFIER: leave one menu's body at 3 px, its rating row at 32, MenuItem at 30 or MenuSep at 7 with
/// the new glass, drop the name's 1 px, or let any of it reach a menu with legacy blur, and this fails.
#[test]
fn the_four_menus_take_the_tighter_rows_with_glass_and_keep_todays_with_blur() {
    for which in 0..4 {
        for glass in [true, false] {
            let (app, id, rating) = open_menu(which, glass);
            let panel = rect(&one(&app, id));
            let rows = menu_rows(&app);
            assert!(rows.len() > 4, "menu {which}: its rows are found ({})", rows.len());
            // A2 (5b row 9 C): the separator's slot on the glass is 6 px (was 5), so every row stays on whole screen pixels at 150 %.
            let (row, gap, head, sep) = if glass { (26.0, 2.0, 30.0, 6.0) } else { (30.0, 3.0, 32.0, 7.0) };
            for &(k, y, h) in &rows {
                let want = match k { 'h' => head, 's' => sep, _ => row };
                assert!(near(h, want), "menu {which} glass {glass}: a '{k}' row at {y} is {h} high, want {want}");
            }
            assert!(near(rows[0].1 - panel.1, gap), "menu {which} glass {glass}: the body's top padding");
            let last = rows[rows.len() - 1];
            assert!(near(panel.1 + panel.3 - (last.1 + last.2), gap), "menu {which} glass {glass}: the bottom padding");
            // Each step down is one gap, except over the rating row (header, line, rating, Flag).
            let mut rating_seen = false;
            for w in rows.windows(2) {
                let step = w[1].1 - (w[0].1 + w[0].2);
                if rating && !rating_seen && w[0].0 == 's' && step > gap + 1.0 {
                    rating_seen = true;
                    let rh = if glass { 30.0 } else { 32.0 };
                    assert!(near(step, gap + rh + gap), "menu {which} glass {glass}: the rating row is {}", step - 2.0 * gap);
                    continue;
                }
                assert!(near(step, gap), "menu {which} glass {glass}: a gap of {step} below the row at {}", w[0].1);
            }
            assert_eq!(rating_seen, rating, "menu {which}: the rating row");
            if glass && rows[0].0 == 'h' {
                let name = rect(&one(&app, "MenuHeader::htxt"));
                let line = E::find_by_element_id(&app, "MenuSep::sepline").map(|e| rect(&e).1).fold(f32::MAX, f32::min);
                let centre = name.1 + name.3 / 2.0 - panel.1;
                assert!(near(centre, (line - panel.1) / 2.0), "menu {which}: the name's middle {centre}, the line at {}", line - panel.1);
            }
        }
    }
}

// ── 3. A/B Compare's bar ──────────────────────────────────────────────────────────────────────────────

/// EVEN GAPS WITH THE NEW GLASS: 4 px before the Fit button, above and below every control and after the JPG / RAW
/// switch (the owner, 19 November 2026: "I said even spacing in all gaps"; B4's follow-up, once the buttons are 26 px
/// high); the bar on a whole real pixel of the window. Today's 10 / 10 with legacy blur. B4 (the owner, 19 November 2026:
/// "apply its shape to the 2 buttons in the AB compare top bar too";
/// "the fit button stay as is and the AB compare buttons build on its values"): with the new glass the Fit and Center
/// buttons are 26 px high like the switches, at the switches' height in the bar (4 px from its top), "Center" with 8 px
/// a side round its word; with legacy blur 20 px, 7 px from the top, "Center" 9 px a side. The two rectangles are pushed
/// in stage px (so the darker patches under them follow them), Fit's without width while solid.
///
/// FALSIFIER: keep the 7 px start (or the 10 px, or the 20 px of ends) with the new glass, centre the bar on a half
/// pixel with the new glass (`Theme.on-px` out of `ctlbar`'s `x`), let the gaps reach legacy blur, leave a
/// button at 20 px with the new glass (or give legacy blur 26), or push a rectangle in window px (off by the title bar)
/// or from the wrong button, and this fails.
#[test]
fn the_compare_bar_has_even_gaps_with_glass_and_pushes_its_buttons() {
    for glass in [true, false] {
        let app = boot(1400.0, 900.0);
        app.set_empty_state(false);
        app.set_glass_on(glass);
        app.set_compare(true);
        flush();
        hover(&app, 700.0, 500.0);
        let bar = rect(&one(&app, "MainWindow::ctlbar"));
        let fit = rect(&one(&app, "MainWindow::cmpbadge"));
        let raw = rect(&one(&app, "MainWindow::cmpraw"));
        let center = rect(&one(&app, "MainWindow::cmpcenter"));
        let (lead, tail) = if glass { (4.0, 4.0) } else { (10.0, 10.0) };
        if glass {
            // the bar's left edge on a whole real pixel of the window, at 100, 125, 150, 175 and 200 %
            for s in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
                app.global::<ui::Theme>().set_device_scale(s);
                flush();
                let x = rect(&one(&app, "MainWindow::ctlbar")).0 * s;
                assert!((x - x.round()).abs() < 0.01, "the bar's left edge at {s}: {x} real pixels");
            }
            app.global::<ui::Theme>().set_device_scale(1.0);
            flush();
        }
        assert!(near(fit.0 - bar.0, lead), "glass {glass}: {} px before Fit", fit.0 - bar.0);
        assert!(near(bar.0 + bar.2 - (raw.0 + raw.2), tail), "glass {glass}: {} px after the switch", bar.0 + bar.2 - (raw.0 + raw.2));
        assert!(near(raw.1 - bar.1, 4.0), "4 px above the switch");
        let (high, top, side) = if glass { (26.0, 4.0, 8.0) } else { (20.0, 7.0, 9.0) };
        for (what, r) in [("Fit", fit), ("Center", center)] {
            assert!((r.3 - high).abs() < 1e-3 && (r.1 - bar.1 - top).abs() < 1e-3, "glass {glass}: {what} {} high, {} from the bar's top", r.3, r.1 - bar.1);
        }
        let word = rect(&one(&app, "MainWindow::fitb"));
        assert!((center.2 - word.2 - 2.0 * side).abs() < 1e-3, "glass {glass}: \"Center\" {} a side round its word", (center.2 - word.2) / 2.0);
        assert_eq!(app.get_glass_cmpback_on(), glass);
        let (ox, oy) = (app.get_stage_x(), app.get_content_top());
        let same = |g: ui::GlassRect, r: (f32, f32, f32, f32)| near(g.x + ox, r.0) && near(g.y + oy, r.1) && near(g.w, r.2) && near(g.h, r.3);
        assert!(same(app.get_glass_back_cfit(), fit), "Fit's rectangle, stage px: {:?} vs {fit:?}", app.get_glass_back_cfit());
        assert!(same(app.get_glass_back_ccenter(), center), "Center's rectangle: {:?} vs {center:?}", app.get_glass_back_ccenter());
        // A sharp 1:1 fills Fit's face: no fill under it.
        app.set_cmp_zoom_pct(100);
        app.set_cmp_zoom_pct_valid(true);
        app.set_cmp_detail_live(true);
        flush();
        assert!(near(app.get_glass_back_cfit().w, 0.0), "no width while the face is solid");
    }
}

// ── 4. The floating EXIF panel's list ─────────────────────────────────────────────────────────────────

/// WITH THE NEW GLASS THE LIST SIMPLY ENDS AND SHOWS ITS SCROLL BAR: no bottom fade, the bar in the panel's right
/// padding beside the list, only while the list overflows; WITH LEGACY BLUR, today's fade and no bar.
///
/// FALSIFIER: keep the fade with the new glass, leave the bar out (or mount it with legacy blur, or for a list that fits),
/// or pass the panel's choice to nothing, and this fails.
#[test]
fn the_floating_exif_list_ends_plainly_with_its_scroll_bar_in_the_glass() {
    for (glass, rows) in [(true, 40usize), (false, 40), (true, 3)] {
        let app = boot(1200.0, 520.0); // short, so 40 rows overflow the list's height budget
        app.set_empty_state(false);
        app.set_glass_on(glass);
        let list: Vec<ui::ExifRow> =
            (0..rows).map(|i| ui::ExifRow { k: format!("Key {i}").into(), v: format!("Value {i}").into() }).collect();
        let panel = ui::FloatExifPanel {
            name: "IMG_1017.JPG".into(),
            pinned: true,
            x: 100.0,
            y: 100.0,
            rows: Rc::new(slint::VecModel::from(list)).into(),
        };
        app.set_float_exif(Rc::new(slint::VecModel::from(vec![panel])).into());
        flush();
        hover(&app, 900.0, 300.0);
        let over = rows > 3;
        let fades = count(&app, "ExifRowsView::exfade");
        let bars = count(&app, "ExifRowsView::exbar");
        assert_eq!(fades, usize::from(!glass), "glass {glass}, {rows} rows: the fade");
        assert_eq!(bars, usize::from(glass && over), "glass {glass}, {rows} rows: the scroll bar");
        if glass && over {
            let flick = rect(&one(&app, "ExifRowsView::exflick"));
            let bar = rect(&one(&app, "ExifRowsView::exbar"));
            let fx = rect(&E::find_by_element_type_name(&app, "FloatingExif").next().expect("the panel"));
            assert!(near(bar.0, flick.0 + flick.2 + 4.0) && near(bar.2, 8.0), "the bar 4 px right of the list: {bar:?} {flick:?}");
            assert!(near(bar.1, flick.1) && near(bar.3, flick.3), "as tall as the list");
            assert!(bar.0 + bar.2 <= fx.0 + fx.2 - 4.0 + 0.51, "inside the panel's right padding");
        }
    }
}

// ── B4 whole pixels (19 November 2026): Compare's bar and the corner pill on whole real pixels with the new glass ──────

/// B4 WHOLE PIXELS (the owner, 19 November 2026: "how hard is the fix for 125% and 175%? if there's no other unexpected
/// consequences then fix it too"): WITH THE NEW GLASS COMPARE'S BAR AND THE CORNER PILL ARE WHOLE REAL PIXELS, by the
/// Library bottom bar's rule. At 100, 125, 150, 175 and 200 %: every control of the bar (Fit, Center, the two switches)
/// and of the pill (the switch, the zoom button) is the floor of 26 px in real pixels (26, 32, 39, 45, 52); each pill is
/// that plus twice the 4 px distance in whole real pixels (34, 42, 51, 59, 68), stands on whole real pixels across and
/// down, and has its first control that distance from its left edge and from its top. With legacy blur Compare's bar is
/// 34 px with its 20 px buttons and 26 px switches, as before.
///
/// FALSIFIER: the 34 px bar or pill, or a 26 px control, back with the new glass, or a pill off a whole real pixel, and
/// this fails.
#[test]
fn the_compare_bar_and_the_corner_pill_are_whole_real_pixels_with_the_new_glass() {
    let scales = [1.0f32, 1.25, 1.5, 1.75, 2.0];
    let whole = |v: f32, s: f32| (v * s - (v * s).round()).abs() < 0.01;
    let is = |v: f32, s: f32, want: f32| (v * s - want).abs() < 0.01;
    for glass in [true, false] {
        let app = boot(1400.0, 900.0);
        app.set_empty_state(false);
        app.set_glass_on(glass);
        app.set_compare(true);
        flush();
        for s in scales {
            app.global::<ui::Theme>().set_device_scale(s);
            flush();
            hover(&app, 700.0, 500.0);
            let (ctrl, gap) = ((26.0 * s).floor(), (4.0 * s).round());
            let bar = rect(&one(&app, "MainWindow::ctlbar"));
            let key = format!("glass {glass} at {:.0} %", s * 100.0);
            if glass {
                assert!(whole(bar.0, s) && whole(bar.1, s), "{key}: the bar on a whole real pixel ({bar:?})");
                assert!(is(bar.3, s, ctrl + 2.0 * gap), "{key}: the bar {} real pixels high, want {}", bar.3 * s, ctrl + 2.0 * gap);
                for id in ["MainWindow::cmpbadge", "MainWindow::cmpcenter", "MainWindow::cmpwheel", "MainWindow::cmpraw"] {
                    let c = rect(&one(&app, id));
                    assert!(is(c.3, s, ctrl) && is(c.1 - bar.1, s, gap), "{key}: {id} {} real pixels high, {} below the bar's top", c.3 * s, (c.1 - bar.1) * s);
                }
                assert!(is(rect(&one(&app, "MainWindow::cmpbadge")).0 - bar.0, s, gap), "{key}: Fit the distance from the bar's left edge");
            } else {
                let (fit, wheel) = (rect(&one(&app, "MainWindow::cmpbadge")), rect(&one(&app, "MainWindow::cmpwheel")));
                assert!(near(bar.3, 34.0) && near(fit.3, 20.0) && near(wheel.3, 26.0), "{key}: legacy blur as before ({bar:?} {fit:?} {wheel:?})");
            }
        }
    }
    // The corner pill (the new glass only: it exists with the new glass).
    let app = boot(1440.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_pills(true);
    app.set_raw_open(true);
    app.set_raw_min(false);
    app.set_cur_has_finished(true);
    app.set_cur_finished_format("JPG".into());
    app.set_cur_has_raw(true);
    flush();
    for s in scales {
        app.global::<ui::Theme>().set_device_scale(s);
        flush();
        hover(&app, 700.0, 300.0);
        let (ctrl, gap) = ((26.0 * s).floor(), (4.0 * s).round());
        let pill = rect(&one(&app, "MainWindow::glpill"));
        let key = format!("the corner pill at {:.0} %", s * 100.0);
        assert!(whole(pill.0, s) && whole(pill.1, s), "{key}: on a whole real pixel ({pill:?})");
        assert!(is(pill.3, s, ctrl + 2.0 * gap), "{key}: {} real pixels high, want {}", pill.3 * s, ctrl + 2.0 * gap);
        for id in ["MainWindow::lpseg", "MainWindow::lpzoom"] {
            let c = rect(&one(&app, id));
            assert!(is(c.3, s, ctrl) && is(c.1 - pill.1, s, gap), "{key}: {id} {} real pixels high, {} below the pill's top", c.3 * s, (c.1 - pill.1) * s);
        }
        assert!(is(rect(&one(&app, "MainWindow::lpseg")).0 - pill.0, s, gap), "{key}: the switch the distance from the pill's left edge");
    }
}

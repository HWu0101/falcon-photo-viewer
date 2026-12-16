//! SETTINGS, 7 DECEMBER 2026 (brief SETFOLD; the owner, after test build 31: "there's this leftover settings section
//! that did not really reflect the new design, so update its content to fit the new exif panel designs; also rename
//! detailed glass controls to customize new glass UI and fold these new entries under it").
//!
//! Part one: the DISPLAY card "Floating panels" says what the corner pills show while they are on (`pills-on`: the new
//! glass with the Developer glass row "Panels" on "Pills"), and today's words while they are off. Part two: the
//! DEVELOPER fold is "Customize new glass UI", the five entries stand under its card and are laid out only while it
//! is, their block slots are emptied when they go, and its count takes them in. Rig rows (Slint's testing backend, no
//! window, no GPU).

use slint::{ComponentHandle, Model};

use crate::test_rig::{boot, boot_big_glass, flush, flush_tree, hover, E};
use crate::ui;

// ── Part one: the card's words ────────────────────────────────────────────────────────────────────────────────────

const HIDDEN_FIRST: &str = "Both floating panels start hidden when you open a folder or photo, and stay hidden until you bring them back.";
const MIN_OLD: &str = "Both floating panels start parked as small buttons in the photo's bottom corners — a magnifier bottom-left for image/RAW & zoom, an \"i\" bottom-right for shot info & EXIF. Click either to open that panel.";
const MIN_NEW: &str = "The info panel starts as a pill in the photo's bottom-right corner, with flag, reject and stars. Hover over it, or pin it, to see the file name and exposure values; click its three dots to open the panel. The image/RAW & zoom pill stays in the bottom-left corner.";
const ON_OLD: &str = "Both floating panels start open — image/RAW & zoom over the photo's bottom-left corner, shot info & EXIF bottom-right.";
const ON_NEW: &str = "Both start open — the image/RAW & zoom pill in the photo's bottom-left corner, and the info panel in the bottom-right (in the Simple view, its pill).";
const INDEP_OLD: &str = "After that, each panel's own controls move it on its own.";
const INDEP_NEW: &str = "After that, the pill's three dots open the info panel, and the panel's own buttons shrink it back to the pill.";
const APPLY_OLD: &str = "Choosing one of these applies it to both panels right away and saves it as your default.";
const APPLY_NEW: &str = "Choosing one of these applies it right away and saves it as your default.";
const VIEW_OLD: &str = "A launch default for folders you have not arranged; a folder you have already read in Simple or Full keeps its own. The panel's own header buttons change the view you are in now — only this row changes the default.";
const VIEW_NEW: &str = "A launch default for folders you have not arranged; a folder you have already read in Simple or Full keeps its own. In the Simple view the pill in the photo's bottom-right corner stands in for the panel. The pill's three dots and the panel's header buttons change the view you are in now — only this row changes the default.";

/// The words in the language shown: the English itself, or the zh-CN pack's text for it.
fn word(zh: Option<&serde_json::Value>, en: &str) -> String {
    match zh {
        None => en.to_string(),
        Some(pack) => pack[en].as_str().unwrap_or_else(|| panic!("{en:?} is in the zh-CN pack")).to_string(),
    }
}

/// Every mounted Text's words.
fn texts(app: &ui::MainWindow) -> Vec<String> {
    E::find_by_element_type_name(app, "Text").filter_map(|e| e.accessible_label()).map(|l| l.to_string()).collect()
}

/// THE CARD "FLOATING PANELS" SAYS WHAT THE CORNER PILLS SHOW WHILE THEY ARE ON, AND TODAY'S WORDS WHILE THEY ARE OFF.
/// With the pills on: "Minimised" and "On" start with their new first sentence and carry the new sentence after it and
/// the new last sentence; "Hidden" keeps today's first sentence and ends with the new last sentence; the text under
/// "Info panel view" is the new one; no text of today's five shows. With the pills off (Legacy blur; and the new glass
/// with "Panels" on "Today's") every one is today's and no new one shows. The same in Chinese (the zh-CN pack).
///
/// FALSIFIER (run red once on the unchanged card, log `setfold-red`): today's card has no second wording, so with the
/// pills on "Hidden" ends with today's last sentence ("the last sentence is ..." fails).
#[test]
fn the_floating_panels_card_says_what_the_pills_show_and_today_s_words_without_them() {
    let pack: serde_json::Value = serde_json::from_str(include_str!("../translations/zh-CN.json")).expect("the zh-CN pack parses");
    let app = boot(1200.0, 9000.0);
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0);
    // (look, glass on, Panels on Pills, the pills on)
    let looks = [("the pills on", true, true, true), ("Legacy blur", false, true, false), ("New glass, Panels on Today's", true, false, false)];
    for zh in [None, Some(&pack)] {
        if zh.is_some() {
            slint::select_bundled_translation("zh-CN").expect("zh-CN is bundled");
        }
        let lang = if zh.is_some() { "zh-CN" } else { "en" };
        let w = |en: &str| word(zh, en);
        for (look, glass, pills, on) in looks {
            app.set_glass_on(glass);
            app.set_glass_pills(pills);
            hover(&app, 600.0, 300.0);
            assert_eq!(app.get_pills_on(), on, "{look}: the pills' state");
            let (first, indep, apply, view) = if on {
                ([w(HIDDEN_FIRST), w(MIN_NEW), w(ON_NEW)], w(INDEP_NEW), w(APPLY_NEW), w(VIEW_NEW))
            } else {
                ([w(HIDDEN_FIRST), w(MIN_OLD), w(ON_OLD)], w(INDEP_OLD), w(APPLY_OLD), w(VIEW_OLD))
            };
            let other = if on { [w(MIN_OLD), w(ON_OLD), w(INDEP_OLD), w(APPLY_OLD), w(VIEW_OLD)] } else { [w(MIN_NEW), w(ON_NEW), w(INDEP_NEW), w(APPLY_NEW), w(VIEW_NEW)] };
            for cell in 0..3 {
                app.set_panels_default(cell);
                hover(&app, 600.0, 300.0);
                let all = texts(&app);
                let caption = all
                    .iter()
                    .find(|t| t.starts_with(&first[cell as usize]))
                    .unwrap_or_else(|| panic!("{lang}, {look}, cell {cell}: the caption starts {:?}", first[cell as usize]));
                assert!(caption.ends_with(&apply), "{lang}, {look}, cell {cell}: the last sentence is {apply:?}: {caption:?}");
                assert_eq!(caption.contains(&indep), cell != 0, "{lang}, {look}, cell {cell}: the sentence after the first ({indep:?}) on Minimised and On only: {caption:?}");
                for o in &other {
                    assert!(!caption.contains(o.as_str()), "{lang}, {look}, cell {cell}: {o:?} is not in the caption: {caption:?}");
                }
                assert!(all.contains(&view), "{lang}, {look}: the text under \"Info panel view\" is {view:?}");
                assert!(!all.contains(&other[4]), "{lang}, {look}: and not {:?}", other[4]);
            }
        }
    }
    let _ = slint::select_bundled_translation("en");
    app.set_settings_open(false);
}

// ── Part two: the fold "Customize new glass UI" ────────────────────────────────────────────────────────────────────

/// The five entries in their order (their ids, their block slots).
const ENTRIES: [(&str, usize); 5] =
    [("librarybaredgerow", 48), ("titlebarwayseg", 63), ("menuglassseg", 62), ("stripframeseg", 58), ("gridframeseg", 59)];

/// The card (`SettingsGroup`) an element stands in, or the element itself when it is a lone row.
fn block_of(app: &ui::MainWindow, id: &str) -> Option<(f32, f32, f32, f32)> {
    let e = E::find_by_element_id(app, &format!("MainWindow::{id}")).next()?;
    let (p, s) = (e.absolute_position(), e.size());
    if id == "librarybaredgerow" {
        return Some((p.x, p.y, s.width, s.height));
    }
    E::find_by_element_type_name(app, "SettingsGroup")
        .map(|g| (g.absolute_position(), g.size()))
        .find(|(gp, gs)| p.x >= gp.x && p.y >= gp.y && p.x + s.width <= gp.x + gs.width && p.y + s.height <= gp.y + gs.height)
        .map(|(gp, gs)| (gp.x, gp.y, gs.width, gs.height))
}

/// THE FIVE ENTRIES STAND UNDER THE FOLD'S CARD AND ARE LAID OUT ONLY WHILE IT IS. With the new glass and the fold
/// closed: none of the five is laid out and their block slots are empty (after they were open). Open: every entry this
/// platform shows is laid out, in the brief's order, the first one column step (8 px) under the fold's card, each the
/// next one column step under the one before, and the Advanced fold's header one column step under the last; their
/// slots hold their rectangles. On the Mac (`is-mac`) the same, "Menus' glass" included (7 December 2026, the owner: "the
/// mac must have consistent looks to the windows version"). Legacy blur, the fold's own property forced open: no header,
/// none of the five.
///
/// FALSIFIERS (each run red once): the unchanged markup (log `setfold-red`): the four cards stand after the Legacy fold,
/// so "titlebarwayseg one column step under the block before" fails (4952 vs 4868); `if (false && !self.blk-c48)` in
/// the `changed blk-c48` handler (log `setfold-break`): "folded: slot 48 is empty" fails with 320; the card's earlier
/// `if !root.is-mac` (log `macglass-red`): "the Mac, open: menuglassseg is laid out".
#[test]
fn the_five_entries_stand_under_the_fold_s_card_only_while_it_is_open() {
    for mac in [false, true] {
        let app = boot_big_glass(1200.0, 9000.0);
        app.set_is_mac(mac);
        app.set_glass_on(true);
        app.set_settings_open(true);
        hover(&app, 600.0, 300.0);
        let bg = app.global::<ui::BigGlass>();
        let slot_w = |i: usize| bg.get_blocks().row_data(i).map_or(0.0, |g| g.w);
        let tag = if mac { "the Mac" } else { "Windows" };

        // open: in order, one column step apart, between the card and the Advanced header; their slots pushed
        app.set_dev_glass_open(true);
        hover(&app, 600.0, 300.0);
        // The `if`s' contents are made when first read; their pushes run with the next change handlers.
        flush_tree();
        flush();
        let card = E::find_by_element_id(&app, "MainWindow::devglasscard").next().expect("the fold's card");
        let mut bottom = card.absolute_position().y + card.size().height;
        for (id, slot) in &ENTRIES {
            let b = block_of(&app, id).unwrap_or_else(|| panic!("{tag}, open: {id} is laid out"));
            assert!((b.1 - bottom - 8.0).abs() < 0.51, "{tag}, open: {id} one column step under the block before ({} vs {bottom})", b.1);
            bottom = b.1 + b.3;
            let g = bg.get_blocks().row_data(*slot).expect("the slot");
            assert!((g.x - b.0).abs() < 1e-3 && (g.y - b.1).abs() < 1e-3 && (g.w - b.2).abs() < 1e-3 && (g.h - b.3).abs() < 1e-3, "{tag}, open: slot {slot} holds {id}'s rectangle: {g:?} vs {b:?}");
        }
        let adv = E::find_by_element_id(&app, "MainWindow::devadvancedhead").next().expect("the Advanced header").absolute_position().y;
        assert!((adv - bottom - 8.0).abs() < 0.51, "{tag}, open: the Advanced header one column step under the last entry ({adv} vs {bottom})");

        // closed: none laid out, every slot empty
        app.set_dev_glass_open(false);
        hover(&app, 600.0, 300.0);
        flush();
        for (id, slot) in &ENTRIES {
            assert_eq!(E::find_by_element_id(&app, &format!("MainWindow::{id}")).count(), 0, "{tag}, fold closed: {id} is not laid out");
            assert_eq!(slot_w(*slot), 0.0, "{tag}, folded: slot {slot} is empty");
        }
        let head = E::find_by_element_id(&app, "MainWindow::devglasshead").next().expect("the header");
        let adv = E::find_by_element_id(&app, "MainWindow::devadvancedhead").next().expect("the Advanced header").absolute_position().y;
        assert!((adv - head.absolute_position().y - head.size().height - 8.0).abs() < 0.51, "{tag}, fold closed: no gap, Advanced one column step under the header");

        // Legacy blur chosen WHILE THE FOLD STANDS OPEN (its entries laid out and their slots filled again first, so the
        // look's change is what empties them; review 211): no header, none of the five, every slot empty
        app.set_dev_glass_open(true);
        hover(&app, 600.0, 300.0);
        flush_tree();
        flush();
        for (id, slot) in &ENTRIES {
            assert!(slot_w(*slot) > 0.0, "{tag}, open again: slot {slot} holds {id}'s rectangle before the look changes");
        }
        app.set_glass_on(false);
        hover(&app, 600.0, 300.0);
        flush();
        assert_eq!(E::find_by_element_id(&app, "MainWindow::devglasshead").count(), 0, "{tag}, Legacy blur: no header");
        for (id, slot) in &ENTRIES {
            assert_eq!(E::find_by_element_id(&app, &format!("MainWindow::{id}")).count(), 0, "{tag}, Legacy blur: {id} is not laid out");
            assert_eq!(slot_w(*slot), 0.0, "{tag}, Legacy blur: slot {slot} is empty");
        }
        app.set_settings_open(false);
    }
}

/// THE FOLD'S HEADER: "Customize new glass UI", and with a count "Customize new glass UI (N changed)"; THE COUNT TAKES IN
/// THE FIVE ENTRIES. Published by the real tick step (`settings_quit::step_dev_fold_counts`): every entry at its default
/// (`Settings::default()`) adds nothing; each entry moved off its default adds one, also with the fold closed, and back
/// at its default adds none; with one card row moved as well the header says "(2 changed)"; the same on the Mac
/// (`is-mac`), "Menus' glass" included (7 December 2026).
///
/// FALSIFIERS (each run red once): the unchanged code (log `setfold-red`): the header reads "Detailed glass controls",
/// so "all at their default: the name alone" fails with (0, 0); `+ 0 * support::dev_glass_entries_changed(..)` in
/// `settings_quit::step_dev_fold_counts` (log `setfold-break`): "roll_bar_on_edge moved" fails with 0; the entry's
/// earlier `(!app.get_is_mac()).then(..)` there (log `macglass-red`): "the Mac, fold open true: menu_glass_way moved"
/// fails with 0.
#[test]
fn the_fold_s_header_reads_customize_new_glass_ui_and_counts_the_five_entries() {
    use crate::glass_trial::{Glass, TrialValues, ROWS, SHADOW};
    let label = |app: &ui::MainWindow, t: &str| E::find_by_accessible_label(app, t).count();
    let publish = |app: &ui::MainWindow| {
        crate::settings_quit::step_dev_fold_counts(app);
        hover(app, 600.0, 300.0);
    };
    let d = crate::support::Settings::default();
    // (the entry, a step off its default, back to its default)
    type Move = (&'static str, fn(&ui::MainWindow, &crate::support::Settings, bool));
    let moves: [Move; 5] = [
        ("roll_bar_on_edge", |a, d, off| a.set_roll_bar_on_edge(if off { !d.roll_bar_on_edge } else { d.roll_bar_on_edge })),
        ("title_bar_way", |a, d, off| a.set_title_bar_way(if off { (d.title_bar_way + 1) % 3 } else { d.title_bar_way })),
        ("menu_glass_way", |a, d, off| a.set_menu_glass_way(if off { (d.menu_glass_way + 1) % 3 } else { d.menu_glass_way })),
        ("strip_frame_way", |a, d, off| a.set_strip_frame_way(if off { 1 - d.strip_frame_way } else { d.strip_frame_way })),
        ("grid_frame_way", |a, d, off| a.set_grid_frame_way(if off { 1 - d.grid_frame_way } else { d.grid_frame_way })),
    ];
    for mac in [false, true] {
        let tag = if mac { "the Mac" } else { "Windows" };
        let app = boot(1200.0, 9000.0);
        app.set_is_mac(mac);
        let glass = Glass::with_values(&app, TrialValues::default(), None, None);
        app.set_settings_open(true);
        publish(&app);
        assert_eq!((app.get_dev_glass_changed(), label(&app, "Customize new glass UI")), (0, 1), "{tag}: all at their default: the name alone");
        for open in [true, false] {
            app.set_dev_glass_open(open);
            for (name, set) in &moves {
                set(&app, &d, true);
                publish(&app);
                assert_eq!(app.get_dev_glass_changed(), 1, "{tag}, fold open {open}: {name} moved");
                assert_eq!(label(&app, "Customize new glass UI (1 changed)"), 1, "{tag}, fold open {open}: {name} moved: the header says so");
                set(&app, &d, false);
                publish(&app);
                assert_eq!((app.get_dev_glass_changed(), label(&app, "Customize new glass UI")), (0, 1), "{tag}, fold open {open}: {name} back");
            }
        }
        // a card row and an entry together
        let other = (ROWS[SHADOW].start + 1) % ROWS[SHADOW].steps.len();
        app.invoke_glass_pick(SHADOW as i32, other as i32);
        assert_eq!(glass.borrow().values.sel[SHADOW], other, "the pick reached the values");
        (moves[0].1)(&app, &d, true);
        publish(&app);
        assert_eq!((app.get_dev_glass_changed(), label(&app, "Customize new glass UI (2 changed)")), (2, 1), "{tag}: a row and an entry");
        // …and a second entry with them: the entries are added up, each its own one (review 211)
        (moves[3].1)(&app, &d, true);
        publish(&app);
        assert_eq!((app.get_dev_glass_changed(), label(&app, "Customize new glass UI (3 changed)")), (3, 1), "{tag}: a row and two entries");
        app.set_settings_open(false);
    }
}

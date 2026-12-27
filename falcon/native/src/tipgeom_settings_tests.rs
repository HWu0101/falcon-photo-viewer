// The tipgeom rig's rows for one surface. Settings: every section (speed and benchmark, developer, glass trial switch,
// mode and custom cards, section list, scroll bar), the language picker and the translated-label (Fit text) rows. A
// child of `tipgeom_tests.rs`, which holds `boot()`, the fixtures and the helpers more than one surface shares. The one
// import is `use super::*;`: an explicit `use crate::test_rig::...` would swap the parent's `click`, `frame` and
// `wheel` for test_rig's different functions of the same names.
use super::*;

/// Round-1 review R5 (owner ruling: "Use a dropdown"): the LANGUAGE picker is a dropdown whose rows
/// each get the menu's full width, scrolling when the list outgrows the window.
/// FALSIFIERS: drop the menu shell's height cap at its `context` placement (`context-height: body.preferred-height`) and the
/// long list runs off a short window; drop the Language list's arm of `layer-escape` and Esc leaves the menu open; drop the
/// `changed settings-open` teardown and the menu outlives Settings; drop the trigger's
/// `keys.focus()` and a focused Settings text field swallows Esc (re-check R5).
#[test]
fn the_language_dropdown_gives_every_language_a_row() {
    use i_slint_backend_testing::ElementHandle as E;
    use i_slint_core::items::PointerEventButton::Left;
    let app = boot();
    let win_h = 600.0;
    app.window().set_size(slint::LogicalSize::new(1200.0, win_h));
    let mut names: Vec<slint::SharedString> =
        vec!["System (Português (Brasil))".into(), "English".into(), "Português (Brasil)".into(), "简体中文".into()];
    names.extend((0..30).map(|i| slint::SharedString::from(format!("Language {i:02}"))));
    app.set_language_options(std::rc::Rc::new(slint::VecModel::from(names)).into());
    app.set_language_sel(0);
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0); // layout pass
    let count = |label: &str| E::find_by_accessible_label(&app, label).count();
    let centre = |id: &str| {
        let e = E::find_by_element_id(&app, id).next().unwrap_or_else(|| panic!("{id} is mounted"));
        let (p, s) = (e.absolute_position(), e.size());
        (p.x + s.width / 2.0, p.y + s.height / 2.0, s.width)
    };
    assert_eq!(count("System (Português (Brasil))"), 1, "the trigger shows the current choice");
    let (tx, ty, tw) = centre("MainWindow::languagebtn");
    click(&app, tx, ty, Left);
    assert!(app.get_language_menu_open(), "a click opens the menu");

    let panel = crate::test_rig::find(&app, "MainWindow::langmenu / MenuPanel::panel").into_iter().next().expect("the menu is mounted");
    let (mp, ms) = (panel.absolute_position(), panel.size());
    assert!(mp.y >= 0.0 && mp.y + ms.height <= win_h, "the menu stays inside the window: y={} h={}", mp.y, ms.height);
    assert!((ms.width - tw).abs() < 1.0, "the menu is as wide as its trigger ({} vs {tw})", ms.width);
    let row = E::find_by_accessible_label(&app, "Português (Brasil)").next().expect("a long own name has a row");
    assert!(
        row.absolute_position().x + row.size().width <= mp.x + ms.width + 0.5,
        "the row's text fits inside the menu"
    );
    assert_eq!(count("Language 29"), 0, "the last of 34 rows is scrolled out of a 600 px window, not drawn off it");

    let (rx, ry) = (row.absolute_position().x + row.size().width / 2.0, row.absolute_position().y + row.size().height / 2.0);
    click(&app, rx, ry, Left);
    assert_eq!(app.get_language_sel(), 2, "picking a row selects it");
    assert!(!app.get_language_menu_open(), "and closes the menu");
    assert_eq!(count("Português (Brasil)"), 1, "the trigger now shows it");

    click(&app, tx, ty, Left);
    assert!(app.get_language_menu_open());
    key(&app, slint::platform::Key::Escape);
    assert!(!app.get_language_menu_open(), "Esc closes the menu");
    assert!(app.get_settings_open(), "…and leaves Settings open");

    click(&app, tx, ty, Left);
    app.set_settings_open(false);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(!app.get_language_menu_open(), "closing Settings closes the menu");

    // Re-check R5: a Settings text field that still holds the keyboard must not swallow the menu's
    // Esc. The rows above start from boot's focus; this one starts from the Resolution limit field,
    // put on screen by a taller window.
    app.set_settings_open(true);
    app.set_roi_hi_res(false);
    app.set_res_limit_text("4321".into());
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    hover(&app, 600.0, 300.0); // layout pass
    let field = i_slint_backend_testing::ElementQuery::from_root(&app)
        .match_descendants()
        .match_accessible_role(i_slint_backend_testing::AccessibleRole::TextInput)
        .find_all()
        .into_iter()
        .find(|t| t.accessible_value().as_deref() == Some("4321"))
        .expect("the Resolution limit field is mounted");
    let (fp, fs) = (field.absolute_position(), field.size());
    click(&app, fp.x + fs.width / 2.0, fp.y + fs.height / 2.0, Left);
    for event in [
        slint::platform::WindowEvent::KeyPressed { text: "7".into() },
        slint::platform::WindowEvent::KeyReleased { text: "7".into() },
    ] {
        app.window().dispatch_event(event);
    }
    assert!(
        field.accessible_value().is_some_and(|v| v.contains('7')),
        "the field holds the keyboard: a typed digit lands in it"
    );
    let (tx, ty, _) = centre("MainWindow::languagebtn");
    click(&app, tx, ty, Left);
    assert!(app.get_language_menu_open());
    key(&app, slint::platform::Key::Escape);
    assert!(!app.get_language_menu_open(), "Esc closes the menu after a Settings text field had the keyboard");
    assert!(app.get_settings_open(), "…and leaves Settings open");
}

/// FALSIFIER: drop `Theme.fit-text` or the picker row from `build_settings`, or the toggle's write in
/// the row.
#[test]
fn the_fit_text_toggle_and_the_language_row_are_saved() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    app.set_settings_open(true);
    let snapshot = |a: &ui::MainWindow| {
        crate::support::build_settings(
            a, true, true, &std::collections::HashMap::new(), "", "", &[], &[], "name.asc", &[], &[],
            &std::collections::BTreeMap::new(), false, crate::support::INFO_VIEW_STANDARD,
        )
    };
    let before = snapshot(&app);
    assert!(!before.fit_text_widths);
    assert_eq!(before.language, "", "the System row saves an empty preference");
    // Tall enough that the whole Settings body, DEVELOPER included, is on screen to be clicked.
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    let row = E::find_by_accessible_label(&app, "Widen controls to fit text").next().expect("the Developer row is mounted");
    let (p, s) = (row.absolute_position(), row.size());
    assert!(p.y + s.height < 9000.0, "the row is inside the window");
    let at = slint::LogicalPosition::new(p.x + s.width / 2.0, p.y + s.height / 2.0);
    for event in [
        slint::platform::WindowEvent::PointerPressed { position: at, button: slint::platform::PointerEventButton::Left },
        slint::platform::WindowEvent::PointerReleased { position: at, button: slint::platform::PointerEventButton::Left },
    ] {
        app.window().dispatch_event(event);
    }
    assert!(app.global::<ui::Theme>().get_fit_text(), "the row turns it on");
    app.set_language_sel(1);
    let after = snapshot(&app);
    assert!(after.fit_text_widths);
    assert_eq!(after.language, "en", "the English row saves English");
}

/// Language packs, round 2 (PLAN §4): Settings → Developer → Widen controls to fit text reaches the
/// colour card's Rust-owned cut-off. Under `xx-TEST` a second display's Auto-detect pill falls back to
/// "this display" with the toggle off (its shown label is past the English budget) and shows the
/// whole name with it on, through the real section composer.
///
/// FALSIFIER: make main.rs `fit_text` return `false` (the toggle never reaches the cut-off) and the
/// "on" row fails.
#[cfg(falcon_pseudo_language)]
#[test]
fn the_fit_text_toggle_reaches_the_colour_cards_auto_detect_pill() {
    use slint::Model;
    let a = boot();
    crate::i18n::use_pseudo_language();
    let lg = ident("LG", "LG");
    let dell = ident("DELL", "DELL S2725QS");
    let display = |id: &crate::support::DisplayIdent, x: i32| crate::support::LiveDisplay {
        ident: id.clone(),
        device: Some(format!(r"\\.\DISPLAY{x}")),
        origin: Some((x * 3840, 0)),
        native_id: None,
        group_paths: vec![id.key.clone()],
    };
    let live = vec![display(&lg, 1), display(&dell, 2)];
    let colors = std::collections::BTreeMap::new();
    let open = std::collections::BTreeSet::new();
    let no_fail = std::collections::BTreeSet::new();
    let pill = |a: &ui::MainWindow| {
        crate::rebuild_display_sections(a, &live, &colors, Some(&lg), &open, &no_fail);
        let rows = a.get_display_sections();
        (0..rows.row_count())
            .filter_map(|i| rows.row_data(i))
            .find(|r| r.key.as_str() == "DELL")
            .expect("the second display has a section")
            .auto_label
            .to_string()
    };
    assert_eq!(pill(&a), "⟦Auto-detect this display⟧", "off: the English budget, counted as shown");
    a.global::<ui::Theme>().set_fit_text(true);
    assert_eq!(pill(&a), "⟦Auto-detect DELL S2725QS⟧", "on: the whole name");
    crate::i18n::use_english();
}


/// Language packs, round 2 (PLAN §5): the welcome footer's Skip for now (110 px) and Done (88 px)
/// buttons keep their English-tuned widths unless Settings → Developer → Widen controls to fit text
/// is on, and then grow by exactly as much as their label is wider than the English it was tuned for
/// — so each is at least its label's preferred width plus its English slack, and English itself does
/// not move. Off: exactly 110 / 88 in every language.
///
/// FALSIFIERS: ignore `Theme.fit-text` in the width rule of `DialogButtons` (`modal_host.slint`) and the "on"
/// rows fail; hand the Done button its label's own width as `en-width` and its "on" row fails.
#[cfg(falcon_pseudo_language)]
#[test]
fn the_welcome_buttons_widen_to_a_translated_label_only_when_asked() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    app.set_welcome_open(true);
    hover(&app, 600.0, 300.0); // layout pass
    // The footer's two buttons, inside the welcome's mount on the dialog shell: Skip for now, then Done.
    let width = |i: usize| {
        crate::test_rig::find(&app, "MainWindow::welhost / DialogButtons::btn").get(i).unwrap_or_else(|| panic!("button {i} is mounted")).size().width
    };
    let buttons = || (width(0), width(1));
    assert_eq!(buttons(), (110.0, 88.0), "English, toggle off: the tuned widths");
    app.global::<ui::Theme>().set_fit_text(true);
    assert_eq!(buttons(), (110.0, 88.0), "English, toggle on: English already fits, nothing moves");
    // Each label's own width, in English and then in the pseudo-language (a Text's width is its
    // preferred width: the button sizes nothing inside it).
    let label = |text: &str| E::find_by_accessible_label(&app, text).next().unwrap_or_else(|| panic!("{text}")).size().width;
    let (skip_en, done_en) = (label("Skip for now"), label("Done"));
    slint::select_bundled_translation("xx-TEST").expect("every non-release build bundles xx-TEST");
    let (skip_tr, done_tr) = (label("⟦Skip for now⟧"), label("⟦Done⟧"));
    assert!(skip_tr > skip_en && done_tr > done_en, "the pseudo-language's labels are wider: {skip_tr}/{skip_en}, {done_tr}/{done_en}");
    let (skip, done) = buttons();
    assert!((skip - (110.0 + skip_tr - skip_en)).abs() < 0.01, "Skip grows by its label's extra width: {skip}");
    assert!((done - (88.0 + done_tr - done_en)).abs() < 0.01, "Done grows by its label's extra width: {done}");
    assert!(skip >= skip_tr && done >= done_tr, "each button is at least as wide as its label");
    app.global::<ui::Theme>().set_fit_text(false);
    assert_eq!(buttons(), (110.0, 88.0), "toggle off: exactly the tuned widths, translated or not");
}

/// Language packs, round 2 (PLAN §4): the title bar's count and section chips publish TRANSLATED
/// tips, and the L22 clears on their unmount seams compare hudclip's tip properties — the same
/// translated text — so under `xx-TEST` a tip latched by a real hover still clears when its chip
/// unmounts under the resting pointer (no pointer move: a destroyed TouchArea never fires `changed
/// has-hover`, so only the seam's own clear can do it), and a foreign tip still survives.
///
/// FALSIFIERS: put the English literals back in toolbar.slint's `changed chips-show` guard (the
/// count chips' tips stay up) or its `changed ctrl-show` guard (the section chips' tips stay up).
#[cfg(falcon_pseudo_language)]
#[test]
fn the_title_bar_chip_tips_clear_on_their_unmount_seams_under_the_pseudo_language() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    slint::select_bundled_translation("xx-TEST").expect("every non-release build bundles xx-TEST");
    app.set_count_all(18);
    app.set_hud_pos("9/18".into());
    app.set_path_text("C:\\shoot".into());
    let tip = |a: &ui::MainWindow| a.global::<ui::Tip>().get_text().to_string();
    let resize = |a: &ui::MainWindow, w: f32| {
        a.window().set_size(slint::LogicalSize::new(w, 800.0));
        i_slint_core::properties::ChangeTracker::run_change_handlers();
    };
    // Band = W − 466: at W 960 (band 494; Back and Forward take 60) every chip mounts (this path has no tiers, so the
    // numbers stay while the path keeps its 60 px beside them); W 950 (band 484) crosses only the count chips' seam, W 500
    // (band 34) the section chips' T3 seam. The Library button is the third
    // SectionChip; its tip is plain English until the Library's words join the language packs, so only
    // filmstrip's and grid's are checked here (`take`).
    for (ty, narrow, n, translated) in [("HudChip", 950.0, 3, 3), ("SectionChip", 500.0, 3, 2)] {
        resize(&app, 960.0);
        hover(&app, 100.0, 300.0);
        let chips: Vec<(f32, f32)> = E::find_by_element_type_name(&app, ty)
            .map(|c| {
                let (p, s) = (c.absolute_position(), c.size());
                (p.x + s.width / 2.0, p.y + s.height / 2.0)
            })
            .collect();
        assert_eq!(chips.len(), n, "band 494: every {ty} mounts");
        for (cx, cy) in chips.into_iter().take(translated) {
            resize(&app, 960.0);
            hover(&app, 100.0, 300.0);
            hover(&app, cx, cy);
            let t = tip(&app);
            assert!(t.starts_with('⟦') && t.ends_with('⟧'), "the {ty} at {cx},{cy} publishes a translated tip: {t:?}");
            resize(&app, narrow);
            assert_eq!(E::find_by_element_type_name(&app, ty).count(), 0, "the {ty} seam was crossed");
            assert_eq!(tip(&app), "", "{t:?} clears when its {ty} unmounts under the pointer");
        }
        resize(&app, 960.0);
        hover(&app, 100.0, 300.0);
        app.global::<ui::Tip>().set_text("⟦Settings⟧".into());
        resize(&app, narrow);
        assert_eq!(tip(&app), "⟦Settings⟧", "the {ty} seam leaves a foreign tip alone");
        app.global::<ui::Tip>().set_text("".into());
    }
}

/// Language packs, round 2 (PLAN §4): the compare bar's focus badge publishes a TRANSLATED tip, and
/// both of its clears — its own hover-out and the `changed compare` unmount edge — compare the root's
/// `cmp-tip-one-to-one` / `cmp-tip-fit`, the properties it published, so under `xx-TEST` the tip (and
/// its positioned `cy`) still clears on each.
///
/// FALSIFIERS: put `Tip.text == "Zoom to 1:1" || Tip.text == "Zoom to fit"` back in the badge's
/// `hover-changed` (the hover-out row fails) or in `changed compare` (the unmount row fails).
#[cfg(falcon_pseudo_language)]
#[test]
fn the_compare_badge_tip_clears_on_leave_and_unmount_under_the_pseudo_language() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    slint::select_bundled_translation("xx-TEST").expect("every non-release build bundles xx-TEST");
    app.set_compare(true);
    app.set_zoom(1.0);
    hover(&app, 600.0, 600.0);
    let badge = E::find_by_element_id(&app, "MainWindow::cmpbadge").next().expect("the compare bar's focus badge");
    let (bp, bs) = (badge.absolute_position(), badge.size());
    let (cx, cy) = (bp.x + bs.width / 2.0, bp.y + bs.height / 2.0);
    let tip = || app.global::<ui::Tip>().get_text().to_string();
    let tip_cy = || app.global::<ui::Tip>().get_cy();
    hover(&app, cx, cy);
    assert_eq!(tip(), "⟦Zoom to 1:1⟧", "the badge's tip is translated");
    assert!(tip_cy() > 0.0, "a positioned host");
    hover(&app, 600.0, 600.0);
    assert_eq!((tip().as_str(), tip_cy()), ("", 0.0), "hover-out clears the translated tip and its cy");
    app.set_zoom(4.0);
    hover(&app, cx, cy);
    assert_eq!(tip(), "⟦Zoom to fit⟧", "the state-derived tip, translated");
    app.set_compare(false);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert_eq!((tip().as_str(), tip_cy()), ("", 0.0), "the compare edge clears the tip its unmounted badge left");
}

/// Language packs, round 2 (PLAN §5): the compare bar's three fixed-width controls — the focus badge
/// (116 px), Browse | Zoom (124 px) and the RAW toggle (108 px) — keep their tuned widths unless
/// Settings → Developer → Widen controls to fit text is on; then each is at least as wide as its
/// words: the badge's row, padding included, and each pill's widest label plus `Theme.space-1` a
/// side in every cell. Off: exactly today's widths, translated or not.
///
/// FALSIFIERS: ignore `Theme.fit-text` at any of the three (`width: 116px` / `124px` / `108px`) and
/// that control's "on" row fails.
#[cfg(falcon_pseudo_language)]
#[test]
fn the_compare_bar_controls_widen_to_their_translated_words_only_when_asked() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    app.set_compare(true);
    app.set_cmp_has_raw(true);
    app.set_cmp_raw_only(false); // the finished-format cell: its default, "Images"
    // The badge's widest bounded state, the one its 116 px was measured from.
    app.set_cmp_zoom_pct(crate::comparison::ZOOM_PCT_DISPLAY_MAX);
    app.set_cmp_zoom_pct_valid(true);
    app.set_cmp_detail_live(true);
    app.set_cmp_one_to_one_known(true);
    app.set_zoom(12.0);
    hover(&app, 600.0, 600.0);
    let el = |id: &str| E::find_by_element_id(&app, id).next().unwrap_or_else(|| panic!("{id} is mounted"));
    let widths = || {
        hover(&app, 600.0, 600.0); // layout pass
        (el("MainWindow::cmpbadge").size().width, el("MainWindow::cmpwheel").size().width, el("MainWindow::cmpraw").size().width)
    };
    // How much room each control's words need: the badge's last cell ends inside its 8 px right
    // padding; a pill's widest label (its own measurers) plus 4 px a side fills each cell.
    let badge_spare = || {
        let badge = el("MainWindow::cmpbadge");
        let unit = badge.query_descendants().match_id("FocusBadge::fbunit").find_first().expect("the % cell");
        badge.absolute_position().x + badge.size().width - 8.0 - (unit.absolute_position().x + unit.size().width)
    };
    let pill_need = |id: &str| {
        let pill = el(id);
        let widest = ["SegPill::fitm0", "SegPill::fitm1", "SegPill::fitm2"]
            .iter()
            .filter_map(|m| pill.query_descendants().match_id(*m).find_first())
            .map(|t| t.size().width)
            .fold(0.0f32, f32::max);
        2.0 * (widest + 8.0) + 4.0
    };
    assert_eq!(widths(), (116.0, 124.0, 108.0), "English, toggle off: the tuned widths");
    app.global::<ui::Theme>().set_fit_text(true);
    assert_eq!(widths(), (116.0, 124.0, 108.0), "English, toggle on: English already fits, nothing moves");
    app.set_cmp_raw_only(true); // the toggle's other English label, "Preview"
    assert_eq!(widths(), (116.0, 124.0, 108.0), "English, toggle on, \"Preview | RAW\": nothing moves");
    app.set_cmp_raw_only(false);
    app.global::<ui::Theme>().set_fit_text(false);
    slint::select_bundled_translation("xx-TEST").expect("every non-release build bundles xx-TEST");
    assert_eq!(widths(), (116.0, 124.0, 108.0), "translated, toggle off: still the tuned widths");
    // Premise, so the rows below can fail: the pseudo-language's words do not fit the tuned widths.
    let (wheel_need, raw_need) = (pill_need("MainWindow::cmpwheel"), pill_need("MainWindow::cmpraw"));
    assert!(badge_spare() < -0.01, "the translated badge overflows 116 px (spare {})", badge_spare());
    assert!(wheel_need > 124.0 && raw_need > 108.0, "the translated pills need {wheel_need} / {raw_need}");
    app.global::<ui::Theme>().set_fit_text(true);
    let (_, wheel, raw) = widths();
    assert!(badge_spare() >= -0.01, "on: the badge holds its translated words (spare {})", badge_spare());
    assert!(wheel >= wheel_need - 0.01, "on: Browse | Zoom is {wheel}, its words need {wheel_need}");
    assert!(raw >= raw_need - 0.01, "on: the RAW toggle is {raw}, its words need {raw_need}");
    app.global::<ui::Theme>().set_fit_text(false);
    assert_eq!(widths(), (116.0, 124.0, 108.0), "toggle off again: exactly the tuned widths");
}

/// Round-2 review R1: the empty stage card's log names the state by the English message recorded
/// where it was published, never by working back from the drawn text — two messages may share one
/// translation. A pack that gives all three the same words still logs three different states.
///
/// FALSIFIER: drop the record from `set_empty_stage_text` and the open-but-empty folder logs "No
/// folder open". (The reverse search this replaced fails the same way: Codex's review probe.)
#[test]
fn the_empty_stage_log_keeps_each_state_when_translations_coincide() {
    let app = boot();
    crate::i18n::use_test_pack(
        "xx-SAME",
        "one_other",
        r#"{"No folder open": "Nothing to display", "Couldn't read this folder": "Nothing to display",
            "No photos in this folder": "Nothing to display"}"#,
    );
    for english in [tr_noop!("No photos in this folder"), tr_noop!("Couldn't read this folder"), tr_noop!("No folder open")] {
        crate::support::set_empty_stage_text(&app, english);
        assert_eq!(app.get_empty_text(), "Nothing to display", "the card draws the pack's words");
        assert_eq!(crate::support::empty_stage_text_english(), english, "the log keeps the state");
    }
    crate::i18n::use_english();
    crate::support::set_empty_stage_text(&app, tr_noop!("No photos in this folder"));
    assert_eq!(app.get_empty_text(), "No photos in this folder", "English draws its own message");
}

/// Both menus grow to fit a translated Clear selection row only with Widen controls to fit text on.
/// Use an ordinary row here. Select new / edited and a counted Rating can size the menu even
/// with the setting off. Keep the menus' 8 px window margins and 10 px of glass after the labels.
/// Owner ruling (4 October): the rows set the width — a long filename header never widens the menu,
/// and neither does a roomier window.
///
/// FALSIFIERS: ignore `Theme.fit-text` at either menu (`width: 224px`) and that menu's "on" row
/// fails; drop either header's `preferred-width: 0px` and its filename row fails.
#[cfg(falcon_pseudo_language)]
#[test]
fn the_context_menus_widen_to_a_translated_row_only_when_asked() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    slint::select_bundled_translation("xx-TEST").expect("every non-release build bundles xx-TEST");
    crate::i18n::use_test_pack(
        "xx-LONG",
        "one_other",
        r#"{"Clear selection": "⟦Clear the entire selection of photos in this folder⟧"}"#,
    );
    app.set_count_all(9);
    let label = crate::support::clear_selection_label(0);
    assert!(label.starts_with('⟦'), "production publishes the pack's row: {label}");
    crate::photo_menu::set_facts(&app, |m| m.clear_sel_label = label.as_str().into());
    // (glass width, glass right edge, the right edge of the widest label inside the glass's band)
    let measure = |id: &str| {
        hover(&app, 900.0, 700.0); // layout pass
        let panel = crate::test_rig::find(&app, id).into_iter().next().unwrap_or_else(|| panic!("{id} is mounted"));
        let (p, s) = (panel.absolute_position(), panel.size());
        let worst = E::find_by_element_type_name(&app, "Text")
            .filter(|t| {
                let q = t.absolute_position();
                q.x >= p.x && q.x <= p.x + s.width && q.y >= p.y && q.y <= p.y + s.height
            })
            .map(|t| t.absolute_position().x + t.size().width)
            .fold(0.0f32, f32::max);
        (s.width, p.x + s.width, worst)
    };
    for (id, photo) in [("MainWindow::ctxmenu / MenuPanel::panel", true), ("MainWindow::sctxmenu / MenuPanel::panel", false)] {
        app.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
        if photo {
            app.set_ctx_x(200.0);
            app.set_ctx_y(60.0);
            crate::photo_menu::show(&app, false);
        } else {
            app.set_sel_ctx_x(200.0);
            app.set_sel_ctx_y(100.0);
            crate::photo_menu::show(&app, true);
        }
        let (w, right, worst) = measure(id);
        assert_eq!(w, 224.0, "{id}, toggle off: the tuned width");
        assert!(worst > right - 10.0, "{id}: premise — the translated row overflows 224 px ({worst} vs {right})");
        app.global::<ui::Theme>().set_fit_text(true);
        let (w, right, worst) = measure(id);
        assert!(w > 224.0 && worst <= right - 10.0, "{id}, toggle on: {w} px holds every row ({worst} vs {right})");
        // Owner ruling (4 October): the width follows the longest ROW — never the filename header,
        // which keeps shortening the name, and never the window while it has room.
        let long_name = format!("{}.CR3", "IMG_20261004_a_long_exported_file_name_".repeat(6));
        crate::photo_menu::set_facts(&app, |m| m.header = long_name.as_str().into());
        let (with_name, _, _) = measure(id);
        assert_eq!(with_name, w, "{id}: a long filename header never widens the menu");
        crate::photo_menu::set_facts(&app, |m| m.header = "".into());
        app.window().set_size(slint::LogicalSize::new(1600.0, 800.0));
        let (roomier, _, _) = measure(id);
        assert_eq!(roomier, w, "{id}: a roomier window does not widen the menu");
        // capped at the window less the two 8 px margins (never below the tuned 224 px)
        app.window().set_size(slint::LogicalSize::new(w + 10.0, 800.0));
        let (capped, _, _) = measure(id);
        let expect = (w - 6.0).max(224.0);
        assert!((capped - expect).abs() < 0.01, "{id}: capped at {expect} in a {} px window, got {capped}", w + 10.0);
        app.global::<ui::Theme>().set_fit_text(false);
        let (w, _, _) = measure(id);
        assert_eq!(w, 224.0, "{id}, toggle off again: exactly 224 px");
        app.set_ctx_open(false);
        app.set_sel_ctx_open(false);
    }
    crate::i18n::use_english();
}

/// Language packs (round 2, batch 3): `cull-undo-label` is an English ID. Rust publishes "Undo move"
/// or "Undo" (`support::undo_pill_label`), both context menus compare it to rename their Undo row,
/// and the Events header pill reads it — and only the words each surface draws are translated.
/// Under `xx-TEST` the published value stays English, both menus show the translated "Undo move"
/// row (never the default "Undo last change"), and the header pill draws translated words.
///
/// FALSIFIERS: translate the published value (`undo_pill_label` returns `i18n::tr("Undo move")`)
/// and both menus fall back to their default row; draw the id as is on the header pill
/// (`text: root.cull-undo-label`) and the pill shows untranslated English.
#[cfg(falcon_pseudo_language)]
#[test]
fn the_undo_label_is_an_english_id_and_only_its_words_are_translated() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    slint::select_bundled_translation("xx-TEST").expect("every non-release build bundles xx-TEST");
    crate::i18n::use_pseudo_language();
    app.window().set_size(slint::LogicalSize::new(1200.0, 1400.0)); // the whole menu is laid out
    app.set_motion_ui(false);
    crate::photo_menu::set_facts(&app, |m| m.target = -1);
    app.set_can_cull_undo(true);
    let published = crate::support::undo_pill_label(Some(crate::support::UndoArm::Move(40)));
    assert_eq!(published, "Undo move", "the published value is the English id, whatever the language");
    app.set_cull_undo_label(published.into());
    let count = |label: &str| E::find_by_accessible_label(&app, label).count();
    for photo in [true, false] {
        if photo {
            crate::photo_menu::show(&app, false);
        } else {
            crate::photo_menu::show(&app, true);
        }
        hover(&app, 600.0, 300.0);
        // (a menu row is found by its own label and by its Text's, so presence is `> 0`)
        assert!(count("⟦Undo move⟧") > 0, "photo menu {photo}: a move on top renames the row, translated");
        assert_eq!(count("⟦Undo last change⟧"), 0, "photo menu {photo}: …instead of the default row");
        assert_eq!(count("Undo move"), 0, "photo menu {photo}: …and never untranslated");
        app.set_ctx_open(false);
        app.set_sel_ctx_open(false);
    }
    app.set_notif_open(true);
    hover(&app, 600.0, 300.0);
    assert!(count("⟦Undo move⟧") > 0, "the Events header pill draws the translated words");
    assert_eq!(count("Undo move"), 0, "…and never the id itself");
    app.set_cull_undo_label(crate::support::undo_pill_label(None).into());
    hover(&app, 600.0, 300.0);
    assert!(count("⟦Undo⟧") > 0, "the plain arm's id is drawn translated too");
    assert_eq!(count("Undo"), 0, "…and never untranslated");
    app.set_notif_open(false);
    crate::i18n::use_english();
}

/// Language packs (round 2, PLAN §5, batch 3): the toast card is a hard 320 px, and its [Yes][No]
/// row was tuned into a 124 px budget (the row's pills, the gap between them and the column's 12 px
/// padding a side). With Settings → Developer → Widen controls to fit text on, the card grows by
/// exactly as much as the row needs past that budget, so the question's sentence keeps its width
/// beside a longer pair of words; off, exactly 320 px in any language; English never moves.
///
/// FALSIFIER: ignore `Theme.fit-text` at the card (`width: 320px`) and the translated "on" row fails.
#[cfg(falcon_pseudo_language)]
#[test]
fn the_toast_card_widens_for_a_translated_yes_no_row_only_when_asked() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    app.set_motion_ui(false); // the card is fully shown (and its pills mounted) the same frame
    app.set_toast_text("Rate all 12 photos 5★?".into());
    app.set_toast_show(true);
    app.set_toast_bulk_ask(true);
    // (card left, card width, the row's need read off the mounted pills, the [No] pill's right edge)
    let measure = || {
        hover(&app, 100.0, 700.0); // layout pass, off the card
        let card = E::find_by_element_id(&app, "MainWindow::toastcard").next().expect("the toast card");
        let (cx, cw) = (card.absolute_position().x, card.size().width);
        let (cy, ch) = (card.absolute_position().y, card.size().height);
        let pills: Vec<_> = E::find_by_element_type_name(&app, "PillBtn")
            .filter(|p| {
                let q = p.absolute_position();
                q.x >= cx && q.x <= cx + cw && q.y >= cy && q.y <= cy + ch
            })
            .collect();
        assert_eq!(pills.len(), 2, "only the [Yes][No] pair is on the card");
        let left = pills.iter().map(|p| p.absolute_position().x).fold(f32::MAX, f32::min);
        let right = pills.iter().map(|p| p.absolute_position().x + p.size().width).fold(f32::MIN, f32::max);
        (cx, cw, right - left + 24.0, right)
    };
    let (_, w, need_en, _) = measure();
    assert_eq!(w, 320.0, "English, toggle off: the tuned 320 px");
    assert!(need_en <= 124.0, "premise: English fits its 124 px budget (needs {need_en})");
    app.global::<ui::Theme>().set_fit_text(true);
    assert_eq!(measure().1, 320.0, "English, toggle on: English already fits, nothing moves");
    app.global::<ui::Theme>().set_fit_text(false);
    slint::select_bundled_translation("xx-TEST").expect("every non-release build bundles xx-TEST");
    let (_, w, need, _) = measure();
    assert_eq!(w, 320.0, "translated, toggle off: still 320 px");
    assert!(need > 124.0, "premise: the translated pair passes its 124 px budget (needs {need})");
    app.global::<ui::Theme>().set_fit_text(true);
    let (cx, w, need_on, right) = measure();
    assert!((need_on - need).abs() < 0.01, "the pills hug their words either way");
    assert!(
        (w - (320.0 + need - 124.0)).abs() < 0.01,
        "toggle on: the card grows by what the row needs past its budget — {w} px for a {need} px row"
    );
    assert!(right <= cx + w - 12.0 + 0.01, "…and the row sits inside the card's padding");
    app.global::<ui::Theme>().set_fit_text(false);
    assert_eq!(measure().1, 320.0, "toggle off again: exactly 320 px");
}

/// Language packs (round 2, PLAN §5, batch 4): the preset editor's two LABEL COLUMNS were sized for
/// the English words — 52 px on the left (Font, Colour, and the spacer that lines the font warning
/// up under the controls) and 56 px on the right (Opacity, Size, Position, Format, Size, Quality,
/// Colour). With Settings → Developer → Widen controls to fit text on, each column takes its widest
/// label's width, never below today's, and every label in it shares that one width, so the
/// controls beside them still start on one line; off, exactly today's widths in any language.
/// The words' widths are read off the sheet's own measurers (the labels' text style).
///
/// FALSIFIERS (on Windows, where the premise is measured): ignore `Theme.fit-text` in either column
/// (`lbl-left-w: 52px` or `lbl-right-w: 56px`) and that column's translated "on" rows fail.
#[cfg(falcon_pseudo_language)]
#[test]
fn the_export_label_columns_widen_to_their_widest_translated_label_only_when_asked() {
    use i_slint_backend_testing::ElementHandle as E;
    const LEFT: [&str; 3] = ["MainWindow::exlfont", "MainWindow::exlwarn", "MainWindow::exlcolour"];
    const RIGHT: [&str; 7] = [
        "MainWindow::exrop",
        "MainWindow::exrsize",
        "MainWindow::exrpos",
        "MainWindow::exrfmt",
        "MainWindow::exrosize",
        "MainWindow::exrq",
        "MainWindow::exrcol",
    ];
    const LEFT_WORDS: [&str; 2] = ["MainWindow::exmfont", "MainWindow::exmcolour"];
    const RIGHT_WORDS: [&str; 6] = [
        "MainWindow::exmopacity",
        "MainWindow::exmsize",
        "MainWindow::exmposition",
        "MainWindow::exmformat",
        "MainWindow::exmquality",
        "MainWindow::exmcolour",
    ];
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
    app.set_export_open(true);
    app.set_export_mode(1); // the preset EDITOR: both columns
    app.set_wm_type(2); // Text: the Font and Colour rows (left) and the PLACEMENT rows (right) mount
    app.set_wm_text("Studio".into());
    app.set_wm_font_missing(true); // …and the warning row with its label-column spacer
    let el = |id: &str| E::find_by_element_id(&app, id).next().unwrap_or_else(|| panic!("{id} is mounted"));
    // Every label's width, and every label's right edge (where the control beside it starts).
    let column = |ids: &[&str]| -> (Vec<f32>, Vec<f32>) {
        hover(&app, 8.0, 880.0); // layout pass, pointer off the sheet
        ids.iter().map(|id| { let e = el(id); (e.size().width, e.absolute_position().x + e.size().width) }).unzip()
    };
    let need = |ids: &[&str]| -> f32 {
        hover(&app, 8.0, 880.0);
        ids.iter().map(|id| el(id).size().width).fold(0.0f32, f32::max)
    };
    let today = |what: &str| {
        let (l, _) = column(&LEFT);
        let (r, _) = column(&RIGHT);
        assert!(l.iter().all(|w| *w == 52.0), "{what}: the left column is exactly 52 px, got {l:?}");
        assert!(r.iter().all(|w| *w == 56.0), "{what}: the right column is exactly 56 px, got {r:?}");
    };
    today("English, toggle off");
    let (left_en, right_en) = (need(&LEFT_WORDS), need(&RIGHT_WORDS));
    assert!(left_en > 10.0 && right_en > 10.0, "anti-vacuity: the measurers measure ({left_en}, {right_en})");
    assert!(left_en <= 52.0 && right_en <= 56.0, "premise: English fits today's columns ({left_en}, {right_en})");
    app.global::<ui::Theme>().set_fit_text(true);
    today("English, toggle on (English already fits, nothing moves)");
    app.global::<ui::Theme>().set_fit_text(false);
    slint::select_bundled_translation("xx-TEST").expect("every non-release build bundles xx-TEST");
    today("translated, toggle off");
    let (left_need, right_need) = (need(&LEFT_WORDS), need(&RIGHT_WORDS));
    assert!(left_need > left_en && right_need > right_en, "premise: the pseudo-language's words are wider");
    // Premise, so the rows below can fail: on Windows' fonts the pseudo-language's words pass both
    // columns (54 > 52 and 61 > 56 px when written; the brackets come from a fallback font). Another
    // platform's fallback glyphs may be narrower, so there the exact rule below is still asserted.
    if cfg!(windows) {
        assert!(left_need > 52.0, "premise: the translated left labels need more than 52 px ({left_need})");
        assert!(right_need > 56.0, "premise: the translated right labels need more than 56 px ({right_need})");
    }
    app.global::<ui::Theme>().set_fit_text(true);
    for (ids, tuned, need, name) in [(&LEFT[..], 52.0f32, left_need, "left"), (&RIGHT[..], 56.0, right_need, "right")] {
        let want = need.max(tuned);
        let (widths, rights) = column(ids);
        assert!(
            widths.iter().all(|w| (w - want).abs() < 0.01),
            "on: every {name} label is its widest translated label's width, never below {tuned} px \
             ({want} px), got {widths:?}"
        );
        assert!(
            rights.iter().all(|r| (r - rights[0]).abs() < 0.01),
            "on: the {name} column's controls still start on one line, got {rights:?}"
        );
    }
    app.global::<ui::Theme>().set_fit_text(false);
    today("toggle off again");
    app.set_export_open(false);
}

/// Language packs (round 2, PLAN §5, batch 4): the Review panel's "Selected: N" pill. Its 122 px
/// (ledger L5, `the_selected_chip_row_fits_the_panel`) was a MEASUREMENT of the English label, not
/// a width the pill is held to: the pill hugs its words, so a longer translation widens it with
/// Widen controls to fit text off or on, and there is no English-tuned width to unlock. This row
/// pins that, with a test pack's longer translation of the Rust-composed label.
///
/// FALSIFIER: give `SelectedChip` a fixed width (`width: 122px;`) and the test fails (the × no
/// longer fits inside the pill, already for the English "Selected: 8888").
#[test]
fn the_selected_pill_hugs_its_translated_label_in_either_state() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    app.set_sel_open(true);
    app.set_count_selected(8888);
    let measure = || {
        hover(&app, 250.0, 300.0); // layout pass
        let chip = E::find_by_element_type_name(&app, "SelectedChip").next().expect("the Selected chip");
        let label = chip.query_descendants().match_id("SelectedChip::selchiplbl").find_first().expect("its label");
        let x = chip.query_descendants().match_id("SelectedChip::selchipx").find_first().expect("its ×");
        let (cx, cw) = (chip.absolute_position().x, chip.size().width);
        // the label sits wholly inside the chip, before the ×, and the × inside the chip
        let label_right = label.absolute_position().x + label.size().width;
        assert!(label.absolute_position().x >= cx - 0.01 && label_right <= x.absolute_position().x + 0.01,
                "the label sits inside the pill, before its ×");
        assert!(x.absolute_position().x + x.size().width <= cx + cw + 0.01, "the × sits inside the pill");
        (cw, label.size().width, cx + cw)
    };
    app.set_selected_chip_label(crate::support::selected_chip_label(8888).into());
    let (w_en, label_en, _) = measure();
    assert_eq!(app.get_selected_chip_label(), "Selected: 8888", "English is unchanged");
    crate::i18n::use_test_pack(
        "xx-LONG",
        "one_other",
        r#"{"Selected: {n}": "Photographs in the current selection: {n}"}"#,
    );
    app.set_selected_chip_label(crate::support::selected_chip_label(8888).into());
    crate::i18n::use_english();
    assert_eq!(app.get_selected_chip_label(), "Photographs in the current selection: 8888");
    for on in [false, true] {
        app.global::<ui::Theme>().set_fit_text(on);
        let (w, label, right) = measure();
        assert!(label > label_en + 50.0, "premise: the translation is much longer ({label} vs {label_en})");
        assert!(
            (w - w_en - (label - label_en)).abs() < 0.01,
            "toggle {on}: the pill grows by exactly what its words grew ({w} vs {w_en})"
        );
        assert!(right <= 3.0 + 500.0 - 20.0 + 0.5, "toggle {on}: …and still fits the panel body ({right})");
    }
    app.global::<ui::Theme>().set_fit_text(false);
    app.set_sel_open(false);
}

/// Language packs (round 2, owner request, 4 October): the copy sheet's three content choices —
/// "RAW + image", "RAW only", "Image only" — are fixed thirds of the 392 px sheet's control row, and
/// `Seg` cuts a label wider than its cell, with no ellipsis
/// (`the_copy_sheets_content_segments_name_the_slot_and_fit_their_cells`). With Settings →
/// Developer → Widen controls to fit text on, the copy sheet grows until every cell holds its
/// widest label plus `Theme.space-3` (12 px) a side, capped at the window less 8 px a side; never
/// below 392 px. Off: today's widths in any language. English never moves, and no other kind grows.
///
/// FALSIFIERS: ignore `Theme.fit-text` at the sheet (its width back to today's 480 / 392 px
/// expression alone) and the translated "on" row fails; drop the `confirm-kind == 1` term and the
/// move-rejects row fails.
#[cfg(falcon_pseudo_language)]
#[test]
fn the_copy_sheet_widens_for_its_translated_content_choices_only_when_asked() {
    use i_slint_backend_testing::ElementHandle as E;
    const EN: [&str; 3] = ["RAW + image", "RAW only", "Image only"];
    const TR: [&str; 3] = ["⟦RAW + image⟧", "⟦RAW only⟧", "⟦Image only⟧"];
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
    let theme = app.global::<ui::Theme>();
    // (sheet width, cell width, widest label): the sheet is `cfbox`, a cell is the Seg's pill.
    let measure = |labels: [&str; 3]| {
        hover(&app, 4.0, 880.0); // layout pass, off the sheet
        let sheet = E::find_by_element_id(&app, "MainWindow::cfbox").next().expect("the confirm sheet");
        let (sp, ss) = (sheet.absolute_position(), sheet.size());
        let inside = |e: &E| {
            let p = e.absolute_position();
            e.size().width > 1.0 && p.x >= sp.x && p.x < sp.x + ss.width && p.y >= sp.y && p.y < sp.y + ss.height
        };
        let cell = E::find_by_element_id(&app, "Seg::pill").find(|e| inside(e)).map_or(0.0, |p| p.size().width);
        let widest = labels
            .iter()
            .filter_map(|l| E::find_by_accessible_label(&app, l).find(|e| inside(e)))
            .map(|t| t.size().width)
            .fold(0.0f32, f32::max);
        (ss.width, cell, widest)
    };
    // What the rule asks for: the sheet's 16 px padding a side, the Seg's 3 px track edges, and
    // three cells of the widest label plus 12 px a side and the 3 px gap.
    let need = |widest: f32| 2.0 * 16.0 + 3.0 + 3.0 * (widest + 24.0 + 3.0);
    ask_confirm(&app, ConfirmKind::CopyPicks);
    let (w, cell, widest_en) = measure(EN);
    assert_eq!(w, 392.0, "English, toggle off: the tuned 392 px");
    assert!(widest_en > 10.0 && cell > 10.0, "anti-vacuity: the labels and the cell measure ({widest_en}, {cell})");
    assert!(need(widest_en) <= 392.0, "premise: English fits its cells with room ({} px)", need(widest_en));
    theme.set_fit_text(true);
    assert_eq!(measure(EN).0, 392.0, "English, toggle on: English already fits, nothing moves");
    theme.set_fit_text(false);
    slint::select_bundled_translation("xx-TEST").expect("every non-release build bundles xx-TEST");
    let (w, cell, widest) = measure(TR);
    assert_eq!(w, 392.0, "translated, toggle off: still 392 px");
    assert!(widest > widest_en, "the pseudo-language's choices are wider ({widest} vs {widest_en})");
    // Premise, so the rows below can fail: on Windows' fonts (95 px when written; the brackets come
    // from a fallback font) the widest translated choice with its insets passes its 116 px cell.
    // Another platform's fallback glyphs may be narrower, so there the exact rule is still asserted.
    if cfg!(windows) {
        assert!(widest + 24.0 > cell, "premise: the widest translated choice and its insets pass the {cell} px cell ({widest})");
    }
    theme.set_fit_text(true);
    let (w, cell, widest_on) = measure(TR);
    let want = need(widest).max(392.0);
    assert!((w - want).abs() < 0.01, "toggle on: the sheet is {w} px; its widest choice asks for {want}");
    assert!(cell >= widest_on + 24.0 - 0.01, "…so every cell holds its label with 12 px a side ({cell} vs {widest_on})");
    if cfg!(windows) {
        assert!(w > 392.0, "toggle on: the sheet grew ({w})");
    }
    // capped at the window less the two 8 px margins, never below 392 px
    app.window().set_size(slint::LogicalSize::new(w + 10.0, 900.0));
    let capped = measure(TR).0;
    let expect = (w - 6.0).max(392.0);
    assert!((capped - expect).abs() < 0.01, "capped at {expect} in a {} px window, got {capped}", w + 10.0);
    app.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
    // only the copy sheet carries the choices, so no other kind grows
    ask_confirm(&app, ConfirmKind::MoveRejects);
    assert_eq!(measure(TR).0, 392.0, "move rejects, toggle on: still 392 px");
    ask_confirm(&app, ConfirmKind::Delete);
    assert_eq!(measure(TR).0, 480.0, "delete, toggle on: still its 480 px");
    ask_confirm(&app, ConfirmKind::CopyPicks);
    theme.set_fit_text(false);
    assert_eq!(measure(TR).0, 392.0, "toggle off again: exactly 392 px");
    app.set_confirm_kind(0);
}

/// Language packs (round 2, owner request, 4 October): the web-export progress card is a fixed
/// 308 px, and its title row — the run's title (it neither wraps nor elides) and the done / total
/// counts — has no room to give: a long translated title pushes the counts out past the card's
/// clipped edge. With Settings → Developer → Widen controls to fit text on, the card grows to fit
/// that row, with room held for the done count so the card does not step wider as a run counts up,
/// capped at the window less 8 px a side; never below 308 px. Off: exactly 308 px in any language.
/// At 99,999 the displayed set needs 313 px with widening on. The others fit 308 px. Inter's
/// digits are proportional, so the done count's room is the total's digit count times the widest
/// digit — a smaller count ("100") can be wider than a narrow-digit total ("111").
///
/// FALSIFIERS: ignore `Theme.fit-text` at the card (`width: 308px`) and the translated toggle-on
/// rows fail; hold no room for the done count (drop `exptotal.text.character-count *
/// self.exp-digit-w`) and the counts run into the card's padding once the run has counts; hold it
/// at the total's own width (`2 * exptotal.preferred-width`, the R2 bug) and the total-111 rows fail.
#[test]
fn the_export_progress_card_widens_for_a_translated_title_only_when_asked() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    let theme = app.global::<ui::Theme>();
    app.set_export_running(true);
    let run = |title: &str, done: i32, total: i32| {
        app.set_web_progress_run_title(title.into());
        app.set_export_done(done);
        app.set_export_total(total);
    };
    // (card left, card width, the title's width, the right edge of the title row: the total)
    let measure = || {
        hover(&app, 4.0, 700.0); // layout pass, off the card
        let el = |id: &str| E::find_by_element_id(&app, id).next().unwrap_or_else(|| panic!("{id} is mounted"));
        let (card, title) = (el("MainWindow::expprog"), el("MainWindow::exptitle"));
        let (ty, th) = (title.absolute_position().y, title.size().height);
        let right = card
            .query_descendants()
            .match_type_name("Text")
            .find_all()
            .into_iter()
            .filter(|t| t.absolute_position().y < ty + th && t.absolute_position().y + t.size().height > ty)
            .map(|t| t.absolute_position().x + t.size().width)
            .fold(0.0f32, f32::max);
        (card.absolute_position().x, card.size().width, title.size().width, right)
    };
    // English, both states, every set (5 selected, 1 picks, 3 rated, 2 rejects, 0 displayed).
    for on in [false, true] {
        theme.set_fit_text(on);
        for filt in [5, 1, 3, 2, 0] {
            run(&crate::support::out_web_progress_title(filt, 99_999), 99_999, 99_999);
            let (x, width, _, right) = measure();
            assert!(right <= x + width - 12.0, "set {filt}: the counts must stay inside the right padding");
            let expected = if on && filt == 0 { 313.0 } else { 308.0 };
            assert_eq!(width, expected, "English, toggle {on}, set {filt} at 99,999");
        }
    }
    theme.set_fit_text(false);
    crate::i18n::use_test_pack(
        "xx-LONG",
        "one_other",
        r#"{"Exporting {n} pick": {"one": "Exportation en cours de {n} photo choisie pour le Web",
            "other": "Exportation en cours de {n} photos choisies pour le Web"}}"#,
    );
    let long = crate::support::out_web_progress_title(1, 120);
    crate::i18n::use_english();
    assert!(long.starts_with("Exportation"), "production composes the pack's title: {long}");
    // The title's own width: with the toggle on and done = total = one digit d, the title gets its
    // width plus (widest digit − d's width); the smallest over the ten digits is its own width.
    theme.set_fit_text(true);
    let mut natural = f32::MAX;
    for d in 0..=9 {
        run(&long, d, d);
        let (_, w, title, _) = measure();
        assert!(w > 308.0, "anti-vacuity: the long title passes 308 px on its own ({w})");
        natural = natural.min(title);
    }
    theme.set_fit_text(false);
    run(&long, 120, 120);
    let (cx, w, title, right) = measure();
    assert_eq!(w, 308.0, "translated, toggle off: still 308 px");
    assert!(
        title < natural - 0.5 || right > cx + w - 12.0 + 0.5,
        "premise: off, the row does not fit 308 px (title {title} of {natural} px, counts end at {right})"
    );
    theme.set_fit_text(true);
    run(&long, 0, 120);
    let (_, w0, _, _) = measure();
    run(&long, 120, 120);
    let (cx, w, title, right) = measure();
    assert!(w > 308.0, "toggle on: the card grew ({w})");
    assert_eq!(w0, w, "the card does not step wider as the run counts up");
    assert!(title >= natural - 0.01, "toggle on: the whole title shows ({title} vs {natural})");
    assert!(right <= cx + w - 12.0 + 0.01, "…and the counts sit inside the card's padding ({right})");
    // Review R2: a narrow-digit total, with done counts whose digits are wider than its own.
    run(&long, 0, 111);
    let (_, still, _, _) = measure();
    for done in [0, 1, 100, 104, 108, 110, 111] {
        run(&long, done, 111);
        let (cx, w, title, right) = measure();
        assert_eq!(w, still, "total 111, done {done}: the card holds still");
        assert!(title >= natural - 0.01, "total 111, done {done}: the whole title shows ({title} vs {natural})");
        assert!(right <= cx + w - 12.0 + 0.01, "total 111, done {done}: the counts sit inside the padding ({right})");
    }
    run(&long, 120, 120);
    // capped at the window less the two 8 px margins, never below 308 px
    app.window().set_size(slint::LogicalSize::new(w + 10.0, 800.0));
    let capped = measure().1;
    let expect = (w - 6.0).max(308.0);
    assert!((capped - expect).abs() < 0.01, "capped at {expect} in a {} px window, got {capped}", w + 10.0);
    app.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
    theme.set_fit_text(false);
    assert_eq!(measure().1, 308.0, "toggle off again: exactly 308 px");
    app.set_export_running(false);
}

/// Language packs (round 2, owner request, 4 October): the toast's "Open Settings" row was listed
/// beside the [Yes][No] row's 124 px figure, but for this row that figure is its English width
/// (12 px padding a side around a ~91 px pill), not a limit: the pill sits alone on its own
/// right-aligned row with all 296 px inside the 320 px card's padding, and hugs its words. So a
/// longer translation widens the pill and still fits, with Widen controls to fit text off or on,
/// and there is no English-tuned width to unlock — the words would have to be about 3.7 times as
/// wide as the English to reach the card's padding. This row pins that.
///
/// FALSIFIER: give the pill a fixed width tuned to English (`PillBtn { width: 91px; text:
/// @tr("falcon" => "Open Settings"); …`) and the translated rows fail (the words run past the pill).
#[cfg(falcon_pseudo_language)]
#[test]
fn the_toast_open_settings_pill_hugs_its_translated_label_in_either_state() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    let theme = app.global::<ui::Theme>();
    app.set_motion_ui(false); // the card is fully shown (and its pill mounted) the same frame
    app.set_toast_text("Couldn't load the colour profile “Dell_S2725QS_Native_v2.icm”.".into());
    app.set_toast_show(true);
    app.set_toast_settings(true);
    // (card width, pill width, label width), after checking the words sit inside the pill's 8 px
    // insets and the pill inside the card's 12 px padding.
    let measure = |what: &str| {
        hover(&app, 100.0, 700.0); // layout pass, off the card
        let card = E::find_by_element_id(&app, "MainWindow::toastcard").next().expect("the toast card");
        let (cx, cw) = (card.absolute_position().x, card.size().width);
        let pills: Vec<_> = E::find_by_element_type_name(&app, "PillBtn").collect();
        assert_eq!(pills.len(), 1, "{what}: only the Open Settings pill is on the card");
        let (px, pw) = (pills[0].absolute_position().x, pills[0].size().width);
        let label = pills[0].query_descendants().match_type_name("Text").find_first().expect("its words");
        let (lx, lw) = (label.absolute_position().x, label.size().width);
        assert!(
            lx >= px + 8.0 - 0.01 && lx + lw <= px + pw - 8.0 + 0.01,
            "{what}: the words sit inside the pill's insets ({lx} + {lw} in {px} + {pw})"
        );
        assert!(px >= cx + 12.0 - 0.01 && px + pw <= cx + cw - 12.0 + 0.01, "{what}: the pill sits inside the card's padding");
        (cw, pw, lw)
    };
    let (w, pill_en, label_en) = measure("English, toggle off");
    assert_eq!(w, 320.0, "English, toggle off: the tuned 320 px");
    theme.set_fit_text(true);
    assert_eq!(measure("English, toggle on").0, 320.0, "English, toggle on: nothing moves");
    theme.set_fit_text(false);
    slint::select_bundled_translation("xx-TEST").expect("every non-release build bundles xx-TEST");
    let (w, pill, label) = measure("translated, toggle off");
    assert_eq!(w, 320.0, "translated, toggle off: still 320 px");
    assert!(label > label_en, "the pseudo-language's words are wider ({label} vs {label_en})");
    assert!((pill - pill_en - (label - label_en)).abs() < 0.01, "the pill grows by exactly what its words grew ({pill} vs {pill_en})");
    // (Windows' fonts) the translated row passes the 124 px figure and still fits: never a limit.
    if cfg!(windows) {
        assert!(pill + 24.0 > 124.0, "premise: the translated row passes 124 px ({})", pill + 24.0);
    }
    theme.set_fit_text(true);
    assert_eq!(measure("translated, toggle on").1, pill, "toggle on: the same pill");
    theme.set_fit_text(false);
}

/// Both benchmark round-trip rows hold this for their whole body: restore_bench_ui writes
/// the process-wide latency/provenance sources, so reader-only locking cannot isolate them.
fn bench_roundtrip_guard() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// v0.8.82 (tester issue 9): the benchmark PROVENANCE round-trip — build_settings captures
/// bench_synthetic + bench_synth_mp off the drain-written properties, the serde hop (the
/// settings.json format) preserves them, and restore_bench_ui rebuilds the flag, the MP and
/// the honest Fast-View caption on a fresh boot. An old settings.json without the keys
/// loads as a folder-era result (no caption).
#[test]
fn bench_provenance_roundtrip() {
    let _g = bench_roundtrip_guard();
    use std::collections::HashMap;
    let a = boot();
    a.set_benchmarked(true); // build_settings stamps BENCH_SCHEMA_VER off this
    a.set_bench_w(9548);
    a.set_bench_sub_fps(47);
    a.set_bench_super_fps(30);
    a.set_bench_fullres_fps(9);
    a.set_bench_full_gpu(true);
    a.set_bench_target_mp(61);
    // what drain_bench writes for a welcome forced-synthetic run:
    a.set_bench_synthetic(true);
    a.set_bench_synth_mp(61);
    // v0.9.23 (one-pool): the serial per-decode latencies ride the SAME record through their
    // process-global live source (the GPU-memo pattern) — drain_bench writes it, build_settings
    // stamps it, restore_bench_ui re-seeds it (the macOS r×L floor reads the persisted values).
    crate::support::set_bench_lat(crate::support::BenchLat { sub_ms: 154.5, super_ms: 216.0 });
    let km: HashMap<String, String> = HashMap::new();
    let s = crate::support::build_settings(
        &a, true, true, &km, "", "", &[], &[], "name.asc", &[], &[],
        &std::collections::BTreeMap::new(), // v0.8.107: no per-display entries in this row
        false,                              // v0.8.108: the one-time migration marker
        crate::support::INFO_VIEW_STANDARD, // v1.0.0-rc (item 33): the info-view FLOOR, not this row's subject
    );
    assert!(s.bench_synthetic, "build_settings captures the provenance flag");
    assert_eq!(s.bench_synth_mp, 61, "build_settings captures the target MP used");
    assert_eq!(s.bench_sub_lat_ms, 154.5, "build_settings stamps the live serial latency");
    assert_eq!(s.bench_super_lat_ms, 216.0);

    // the disk hop (settings.json is serde_json)
    let json = serde_json::to_string(&s).expect("settings serialize");
    let s2: crate::support::Settings = serde_json::from_str(&json).expect("settings reload");
    assert!(s2.bench_synthetic && s2.bench_synth_mp == 61, "the serde hop preserves provenance");
    assert_eq!(s2.bench_sub_lat_ms, 154.5, "the serde hop preserves the latencies");

    // boot-restore onto a FRESH window — the exact function main() calls
    crate::support::set_bench_lat(crate::support::BenchLat::default()); // fresh process state
    let b = boot();
    crate::support::restore_bench_ui(&b, &s2, 3840);
    assert!(b.get_benchmarked(), "the schema-gated restore accepts the record");
    assert!(b.get_bench_synthetic(), "provenance survives the full round-trip");
    assert_eq!(b.get_bench_synth_mp(), 61);
    assert_eq!(
        crate::support::bench_lat_snapshot(),
        crate::support::BenchLat { sub_ms: 154.5, super_ms: 216.0 },
        "restore re-seeds the latency live source from the schema-gated record"
    );
    crate::support::set_bench_lat(crate::support::BenchLat::default()); // hygiene (parallel tests)
    assert!(
        b.get_bench_synth_note().contains("61 MP"),
        "the honest caption is rebuilt at boot (got: {})",
        b.get_bench_synth_note()
    );

    // v0.8.119 (design-sweep Y64): a FOLDER-mode record now restores with its OWN provenance
    // sentence — the mismatch is symmetric, so the caption exists for both directions and the
    // MOUNT (`bench-synthetic != bench-use-synthetic`) decides which one is shown. Before this the
    // folder half had no string at all, so flipping the seg to "Target size" without pressing Run
    // left a folder-sourced result under a target-size heading with nothing saying so.
    //
    // FALSIFIER (L28): restore the `if settings.bench_synthetic { … } else { "".into() }` arm in
    // restore_bench_ui (or in browse_limits::drain_bench) and the folder row below goes empty again — and
    // the welcome/Fast-View mount, which now keys on the disagreement, would render a blank line's
    // worth of nothing in the case the fix exists for.
    let mut s3 = s2.clone();
    s3.bench_synthetic = false;
    s3.bench_synth_mp = 0;
    let c = boot();
    crate::support::restore_bench_ui(&c, &s3, 3840);
    assert!(!c.get_bench_synthetic());
    assert_eq!(
        c.get_bench_synth_note().as_str(),
        "This result is from the current folder's photos, not a generated target-size test.",
        "the folder-provenance twin"
    );

    // an OLD settings.json without the new keys → folder-era defaults (serde container default)
    let legacy: crate::support::Settings = serde_json::from_str("{}").expect("legacy load");
    assert!(!legacy.bench_synthetic && legacy.bench_synth_mp == 0);
}

/// v0.8.174 (F2c): the FULL tier's clamp caption round-trips exactly as the provenance pair does —
/// the drain writes the probe size onto the property, `build_settings` captures it, the serde hop
/// preserves it, and `restore_bench_ui` rebuilds BOTH the size and the honest sentence on a fresh
/// boot. Without this half a restart would show "Full 8216: 9 fps" with nothing saying the upload
/// stage was measured at 2560 — the same lie the round exists to remove, one launch later.
///
/// FALSIFIER: drop the `bench_full_probe_res` write from `build_settings` (or the note rebuild from
/// `restore_bench_ui`) and the restored row goes silent while the number stays.
#[test]
fn bench_clamp_caption_roundtrip() {
    let _g = bench_roundtrip_guard();
    use std::collections::HashMap;
    let a = boot();
    a.set_benchmarked(true);
    a.set_bench_w(8216); // the 45 MP target the welcome card benchmarks
    a.set_bench_sub_fps(47);
    a.set_bench_super_fps(30);
    a.set_bench_fullres_fps(9);
    a.set_bench_clamp_res(2560); // what the weak box's upload probe really staged
    let km: HashMap<String, String> = HashMap::new();
    let s = crate::support::build_settings(
        &a, true, true, &km, "", "", &[], &[], "name.asc", &[], &[],
        &std::collections::BTreeMap::new(),
        false,
        crate::support::INFO_VIEW_STANDARD, // v1.0.0-rc (item 33): the info-view FLOOR, not this row's subject
    );
    assert_eq!(s.bench_full_probe_res, 2560, "build_settings captures the real probe size");
    let json = serde_json::to_string(&s).expect("settings serialize");
    let s2: crate::support::Settings = serde_json::from_str(&json).expect("settings reload");

    let b = boot();
    crate::support::restore_bench_ui(&b, &s2, 3840);
    assert_eq!(b.get_bench_clamp_res(), 2560, "the size survives the round-trip");
    assert!(
        b.get_bench_clamp_note().contains("2560") && b.get_bench_clamp_note().contains("8216"),
        "the caption is rebuilt at boot (got: {})",
        b.get_bench_clamp_note()
    );

    // A machine that clamped NOTHING restores silent — the mount is "there is something to say".
    let mut s3 = s2.clone();
    s3.bench_full_probe_res = 8216;
    let c = boot();
    crate::support::restore_bench_ui(&c, &s3, 3840);
    assert_eq!(c.get_bench_clamp_note().as_str(), "", "an unclamped record carries no caption");

    // …and a pre-v0.8.174 settings.json has no key at all → 0 → silent, exactly as before.
    let legacy: crate::support::Settings = serde_json::from_str("{}").expect("legacy load");
    assert_eq!(legacy.bench_full_probe_res, 0);
}

/// 1.0.15 (audit 2026-10-17, finding 3): a FAILED benchmark run clears the previous result — on
/// screen, in the saved settings and after a restart — and leaves the user's own settings alone,
/// even the ones its recommendation set; a later good run brings everything back. Driven through
/// the real `browse_limits::drain_bench`, `build_settings` (+ the serde hop), `restore_bench_ui` and Apply.
///
/// Block 5 is the other way a run ends with no result (review R1): the empty-folder start.
///
/// FALSIFIER (L28): drop `clear_bench_result(app)` from `support::show_bench_no_result` (the
/// pre-1.0.15 behaviour of both routes) and blocks 2 and 5 redden with the old run's properties;
/// drop any one reset from `clear_bench_result` and block 2's fresh-window comparison names that
/// property; drop the memo resets and block 2's latency/provenance rows redden and block 3 saves
/// the stale latencies.
#[test]
fn a_failed_benchmark_run_clears_the_previous_result_and_a_good_run_brings_it_back() {
    let _g = bench_roundtrip_guard();
    use crate::support::{BenchLat, BenchProv, BenchResult};
    let result = |sub: u32, sup: u32, full: u32| BenchResult {
        sub_res: 2054,
        super_res: 4108,
        full_res: 8216,
        sub_fps: sub,
        super_fps: sup,
        full_fps: full,
        sub_decode: sub + 10,
        super_decode: sup + 5,
        full_decode: full + 1,
        sub_upload: 300,
        super_upload: 120,
        full_upload: 20,
        full_gpu: false,
        sub_lat_ms: 40.0,
        super_lat_ms: 90.0,
        synthetic: true,
        synth_mp: 61,
        src_fmt: "JPG".into(),
        pool_w: 12,
        full_probe_res: 2560,
    };
    // Every property a successful drain or a restore writes, as one comparable snapshot.
    let state = |w: &ui::MainWindow| -> Vec<(&'static str, String)> {
        vec![
            ("benchmarked", w.get_benchmarked().to_string()),
            ("bench-w", w.get_bench_w().to_string()),
            ("bench-sub-fps", w.get_bench_sub_fps().to_string()),
            ("bench-super-fps", w.get_bench_super_fps().to_string()),
            ("bench-fullres-fps", w.get_bench_fullres_fps().to_string()),
            ("bench-full-gpu", w.get_bench_full_gpu().to_string()),
            ("bench-synthetic", w.get_bench_synthetic().to_string()),
            ("bench-synth-mp", w.get_bench_synth_mp().to_string()),
            ("bench-synth-note", w.get_bench_synth_note().to_string()),
            ("bench-clamp-res", w.get_bench_clamp_res().to_string()),
            ("bench-clamp-note", w.get_bench_clamp_note().to_string()),
            ("zoom-sharp-note", w.get_zoom_sharp_note().to_string()),
            ("bench-rec-text", w.get_bench_rec_text().to_string()),
            ("bench-rec-hint", w.get_bench_rec_hint().to_string()),
            ("bench-rec-fps", w.get_bench_rec_fps().to_string()),
            ("bench-rec-super", w.get_bench_rec_super().to_string()),
        ]
    };
    let km: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let save = |w: &ui::MainWindow| -> crate::support::Settings {
        let s = crate::support::build_settings(
            w, true, true, &km, "", "", &[], &[], "name.asc", &[], &[],
            &std::collections::BTreeMap::new(),
            false,
            crate::support::INFO_VIEW_STANDARD,
        );
        serde_json::from_str(&serde_json::to_string(&s).expect("settings serialize")).expect("settings reload")
    };
    crate::support::set_bench_lat(BenchLat::default());
    crate::support::clear_bench_prov();
    let fresh = state(&boot());

    let a = boot();
    a.set_bench_use_synthetic(true); // the user's own "Benchmark with" choice
    a.set_bench_target_mp(61); // …and target size
    let (tx, rx) = std::sync::mpsc::channel::<Option<BenchResult>>();
    let running = std::cell::Cell::new(true);

    // 1) A good run lands, and the user applies its recommendation.
    tx.send(Some(result(47, 30, 9))).expect("send");
    crate::browse_limits::drain_bench(&rx, &running, &a);
    assert!(a.get_benchmarked() && !a.get_bench_rec_text().is_empty(), "the good run is live");
    crate::support::apply_bench_rec(&a);
    assert!(a.get_bench_rec_applied(), "its recommendation is applied");
    let (scrub, quality) = (a.get_scrub_fps(), a.get_quality_super());

    // 2) A rerun fails: the previous result goes, the user's settings stay.
    running.set(true);
    a.set_bench_running(true);
    tx.send(None).expect("send");
    crate::browse_limits::drain_bench(&rx, &running, &a);
    assert!(!running.get() && !a.get_bench_running(), "the running flags clear");
    assert_eq!(state(&a), fresh, "every result property is back to a never-benchmarked window's");
    assert_eq!(crate::support::bench_lat_snapshot(), BenchLat::default(), "the latency memo is cleared");
    assert_eq!(crate::support::bench_prov_snapshot(), BenchProv::default(), "the provenance memo is cleared");
    assert_eq!(a.get_bench_text().as_str(), "no photos to benchmark");
    assert!(!a.get_bench_rec_applied() && !a.get_benchmarked(), "nothing left to apply or to pace by");
    assert_eq!((a.get_scrub_fps(), a.get_quality_super()), (scrub, quality), "browsing speed and quality stay");
    assert!(a.get_bench_use_synthetic() && a.get_bench_target_mp() == 61, "the benchmark choices stay");

    // 3) Saved and restored, the failure is still "never benchmarked" — not the older run.
    let s = save(&a);
    assert_eq!(s.bench_ver, 0, "no result to stamp");
    assert_eq!((s.bench_sub_fps, s.bench_super_fps, s.bench_fullres_fps, s.bench_w), (0, 0, 0, 0));
    assert_eq!((s.bench_sub_lat_ms, s.bench_super_lat_ms, s.bench_src_fmt.as_str(), s.bench_pool_w), (0.0, 0.0, "", 0));
    assert_eq!((s.scrub_fps, s.quality_super), (scrub, quality == 1), "the saved user settings stay");
    let b = boot();
    crate::support::restore_bench_ui(&b, &s, 3840);
    assert_eq!(state(&b), fresh, "a restart restores no benchmark");

    // 4) A later good run brings it all back, live and through a restart.
    tx.send(Some(result(60, 24, 12))).expect("send");
    crate::browse_limits::drain_bench(&rx, &running, &a);
    assert!(a.get_benchmarked() && !a.get_bench_rec_text().is_empty(), "usable again");
    assert_eq!((a.get_bench_sub_fps(), a.get_bench_super_fps(), a.get_bench_fullres_fps()), (60, 24, 12));
    assert_eq!(crate::support::bench_lat_snapshot(), BenchLat { sub_ms: 40.0, super_ms: 90.0 });
    assert_eq!(crate::support::bench_prov_snapshot(), BenchProv { src_fmt: "JPG".into(), pool_w: 12 });
    let s2 = save(&a);
    assert_eq!(s2.bench_ver, crate::BENCH_SCHEMA_VER, "the new result is stamped");
    let c = boot();
    crate::support::restore_bench_ui(&c, &s2, 3840);
    assert!(c.get_benchmarked() && !c.get_bench_rec_text().is_empty(), "and restores after a restart");

    // 5) Review R1: Run benchmark on Current folder with no photos open is refused before it starts
    //    (`on_run_benchmark` calls the same `show_bench_no_result`; a census in main.rs pins that) —
    //    and clears the good result exactly like a failed run, keeping the user's choices.
    a.set_bench_use_synthetic(false); // Settings → "Benchmark with": Current folder
    crate::support::show_bench_no_result(&a);
    assert_eq!(state(&a), fresh, "a refused start leaves a never-benchmarked window too");
    assert_eq!(crate::support::bench_lat_snapshot(), BenchLat::default(), "the latency memo is cleared");
    assert_eq!(crate::support::bench_prov_snapshot(), BenchProv::default(), "the provenance memo is cleared");
    assert_eq!(a.get_bench_text().as_str(), "no photos to benchmark");
    assert_eq!((a.get_scrub_fps(), a.get_quality_super()), (scrub, quality), "browsing speed and quality stay");
    assert!(!a.get_bench_use_synthetic() && a.get_bench_target_mp() == 61, "the benchmark choices stay");
    assert_eq!(save(&a).bench_ver, 0, "and the older result is not saved again");

    crate::support::set_bench_lat(BenchLat::default()); // hygiene (parallel tests)
    crate::support::clear_bench_prov();
}

/// The window-space cell centres of a named `Seg` instance, from its measured track geometry (the
/// component's own `segw = (width - 3px) / n` stride, pill i at `i*segw + 3px`).
fn seg_cell_centres(app: &ui::MainWindow, id: &str, n: usize) -> (Vec<f32>, f32) {
    let e = i_slint_backend_testing::ElementHandle::find_by_element_id(app, id)
        .next()
        .unwrap_or_else(|| panic!("{id} not found — Settings open? section mounted?"));
    let p = e.absolute_position();
    let s = e.size();
    assert!(s.width > 60.0, "{id} measured {}px wide — layout ran?", s.width);
    let win_h = app.window().size().height as f32 / app.window().scale_factor();
    assert!(
        p.y > 0.0 && p.y + s.height < win_h,
        "{id} sits at y={} h={} in a {win_h}px window — grow the test window until the \
         Settings card is on screen, or the synthetic pointer lands on the Flickable's clip",
        p.y,
        s.height
    );
    let segw = (s.width - 3.0) / n as f32;
    let xs: Vec<f32> = (0..n).map(|i| p.x + i as f32 * segw + 3.0 + (segw - 3.0) / 2.0).collect();
    (xs, p.y + s.height / 2.0)
}

/// v0.8.96 (owner ruling 2026-07-26, superseding v0.8.94's C2/C19/C23 fix): the Settings Info-panel
/// seg DRAGS like every other seg in the app again — v0.8.94 made it the one non-draggable control,
/// which the owner called inconsistent — but it commits ON RELEASE, exactly once.
///
/// The hazard the deferral exists for is unchanged: the middle cell (Minimised) writes the min
/// flags, which the tick recorder persists into the OPEN FOLDER's panel memory, so a LIVE drag from
/// On to Hidden left the folder remembering "minimised" — a state the gesture explicitly said to
/// leave behind, discoverable only on a later visit. With `deferred-commit` the finger still drags
/// the highlight across the row, but nothing at all is written until the button comes up.
///
/// v0.8.97: the same gesture over the same row, now the floating-panels LAUNCH PREFERENCE — so the
/// mid-gesture probes watch BOTH panels (the immediate-apply ruling would otherwise strobe all four
/// fields across the stage) and the preference itself, which must not move until the release either.
///
/// CONTROLLED EXPERIMENT: the same gesture is first driven across the "Fast View → Detail" seg
/// (same component, same Settings Flickable, `deferred-commit` left at its default false), and its
/// value is sampled MID-GESTURE — it must already have changed while the button is still down. That
/// is what makes the info-seg half non-vacuous: if synthetic drags ever stopped reaching Segs
/// through the Flickable, or if every Seg silently became deferred, the control fails first.
///
/// FALSIFIER (L28) for the deferral: delete the `if (!root.deferred-commit)` guard around the
/// `moved` handler's `changed()` in segs.slint and the mid-gesture assertions fire on the first
/// crossed cell (three emissions, and `info-min` true at the end). Change the release arm's
/// `root.deferred-commit ? root.drag-seg : root.press-seg` back to plain `root.press-seg` and part
/// (a) fails on the emitted cell (2, the press cell, not 0) and (b) fails outright — the row would
/// be back to "won't slide under a drag".
#[test]
fn info_seg_drags_but_commits_once_on_release() {
    let app = boot();
    let pms = panel_seen(); // v0.8.98: the recorder's last-seen pair, exactly as main.rs passes it
    // Tall enough that the DISPLAY section's Info panel card is inside the Settings viewport (the
    // Flickable clips, so an off-screen card would swallow the synthetic pointer).
    // Language packs (4 October 2026): grown 2200 → 2400 for the LANGUAGE section that now leads
    // Settings.
    // v0.8.195 fix tail: grown 1800 → 2200 — PERFORMANCE's Efficiency-mode card gained a
    // three-sentence caption and a live-state note line, which pushed this DISPLAY card back out of
    // the viewport. Exactly the v0.8.171 event below, one round on; the rows themselves are
    // unchanged.
    // v0.8.171: grown from 1600 because PERFORMANCE gained the HEIC speed-priority card above this
    // one — which is the remedy `seg_cell_centres`' own assertion message names, and the reason it
    // names it: this number is a property of everything ABOVE the card, so it moves whenever the
    // sheet does.
    app.window().set_size(slint::LogicalSize::new(1200.0, 2400.0));
    // Every cell this seg EMITS, in order. `apply_panels_seg` is the whole of what a commit does, so
    // this list is exactly what the per-folder panel-min recorder downstream can ever observe.
    let emitted = std::rc::Rc::new(std::cell::RefCell::new(Vec::<i32>::new()));
    let awz = app.as_weak();
    let em = emitted.clone();
    app.on_set_panels_default(move |cell| {
        if let Some(a) = awz.upgrade() {
            em.borrow_mut().push(cell);
            crate::photo_details::apply_panels_seg(&a, cell, &pms);
        }
    });
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0); // layout pass

    // ── CONTROL: an ordinary Seg still commits LIVE. Detail (Ultrafast | Faster | Sharper since 7 December 2026)
    // starts on cell 2 (Sharper preview); the drag crosses into cell 1 (Faster preview, quality-super 0).
    let (dxs, dy) = seg_cell_centres(&app, "MainWindow::detailseg", 3);
    assert_eq!(app.get_quality_super(), 1, "Detail starts on Supersample");
    let mut live_mid: Option<i32> = None;
    drag_probed(&app, &[(dxs[2], dy), ((dxs[1] + dxs[2]) / 2.0, dy), (dxs[1], dy)], |i| {
        if i == 2 {
            live_mid = Some(app.get_quality_super());
        }
    });
    assert_eq!(
        live_mid,
        Some(0),
        "CONTROL: a default Seg writes the crossed cell WHILE the button is still down (if this \
         fails the deferred halves below prove nothing — synthetic drags stopped reaching Segs, or \
         every Seg silently became deferred)"
    );
    assert_eq!(app.get_quality_super(), 0, "…and the release leaves it there");

    // ── (a) SUBJECT: On (cell 2) → Minimised (cell 1) → Hidden (cell 0), released on Hidden.
    let (ixs, iy) = seg_cell_centres(&app, "MainWindow::infoseg", 3);
    app.invoke_set_panels_default(2); // On: both panels open + expanded, preference On
    emitted.borrow_mut().clear();
    // (step, emissions so far, the four live fields, the preference) — everything a mid-gesture
    // write could disturb: the panels the user is looking at AND the value the seg persists.
    #[allow(clippy::type_complexity)]
    let mut mid: Vec<(usize, usize, (bool, bool, bool, bool), i32)> = Vec::new();
    drag_probed(&app, &[(ixs[2], iy), (ixs[1], iy), (ixs[0], iy)], |i| {
        mid.push((
            i,
            emitted.borrow().len(),
            (app.get_info_open(), app.get_info_min(), app.get_raw_open(), app.get_raw_min()),
            app.get_panels_default(),
        ));
    });
    assert_eq!(mid.len(), 2, "both intermediate moves were probed");
    for &(step, n, fields, pref) in &mid {
        assert_eq!(n, 0, "step {step}: the deferred seg wrote something MID-gesture");
        assert_eq!(
            fields,
            (true, false, true, false),
            "step {step}: a live panel field moved mid-gesture — BOTH panels strobe through the \
             crossed states and the tick recorder banks a min the gesture is only passing through"
        );
        assert_eq!(pref, 2, "step {step}: the persisted preference moved mid-gesture too");
    }
    assert_eq!(
        *emitted.borrow(),
        vec![0],
        "exactly ONE emission for the whole gesture, and it is the RELEASE cell (Hidden)"
    );
    assert_eq!(app.get_panels_default(), 0, "Hidden committed as the preference");
    assert!(!app.get_info_open() && !app.get_raw_open(), "…and applied to both panels");
    assert!(
        !app.get_info_min() && !app.get_raw_min(),
        "…and Hidden is a strict-subset write, so the crossed Minimised never reached either min \
         flag — the write that used to outlive the gesture in the open folder's panel memory"
    );

    // ── (b) a drag that RELEASES on Minimised DOES commit Minimised, once: the deferral is not a
    //        refusal, the cell you let go on is the cell you get.
    app.invoke_set_panels_default(0);
    emitted.borrow_mut().clear();
    drag(&app, &[(ixs[0], iy), (ixs[1], iy)]);
    assert_eq!(*emitted.borrow(), vec![1], "released on Minimised → exactly one emission, cell 1");
    assert_eq!(app.get_panels_default(), 1, "…and Minimised is what landed");
    assert!(app.get_info_open() && app.get_info_min(), "…on the info panel");
    assert!(app.get_raw_open() && app.get_raw_min(), "…and on the develop panel");

    // ── (c) plain TAPS are unchanged — a no-move press seeds drag-seg with press-seg, so the
    //        release arm commits the tapped cell exactly as before.
    for (cell, want_open, want_min) in [(0usize, false, true), (2, true, false), (1, true, true)] {
        emitted.borrow_mut().clear();
        click(&app, ixs[cell], iy, i_slint_core::items::PointerEventButton::Left);
        assert_eq!(*emitted.borrow(), vec![cell as i32], "tap on cell {cell}: exactly one emission");
        assert_eq!(app.get_panels_default(), cell as i32, "tap on cell {cell}: the preference");
        assert_eq!(app.get_info_open(), want_open, "tap on cell {cell}: info-open");
        assert_eq!(app.get_raw_open(), want_open, "tap on cell {cell}: raw-open");
        assert_eq!(app.get_info_min(), want_min, "tap on cell {cell}: info-min");
        assert_eq!(app.get_raw_min(), want_min, "tap on cell {cell}: raw-min");
    }

    // ── (d) a RIGHT-click still commits nothing. The v0.8.95 V2 guard is load-bearing here for the
    //        same reason it was under v0.8.94's no-drag opt-out: the release arm is this row's ONLY
    //        commit path.
    emitted.borrow_mut().clear();
    click(&app, ixs[0], iy, i_slint_core::items::PointerEventButton::Right);
    assert!(
        emitted.borrow().is_empty(),
        "a right-click on the deferred seg emits nothing — least of all the -1 a never-pressed \
         press-seg carries"
    );
    app.set_settings_open(false);
}

/// v0.8.96: the VISIBLE half of commit-on-release — while the button is down the accent pill must
/// GLIDE UNDER THE FINGER, because the caller's `sel` cannot move until the release. Nothing on the
/// Rust side can show this (that is the whole point of deferring the write), so the rig measures the
/// handle itself: `Seg`'s pill is named `pill`, and the one inside the info seg's rect is found by
/// geometry. `shown-sel` is what the pill's `x` binds to.
///
/// FALSIFIER (L28): bind the pill's `x` back to `root.sel * root.segw + 3px` and the pill sits still
/// at the press cell for the entire gesture — every "moved left of" assertion below fails at once.
#[test]
fn deferred_seg_pill_follows_the_finger() {
    let app = boot();
    let pms = panel_seen(); // v0.8.98: the recorder's last-seen pair, exactly as main.rs passes it
    // v0.8.195 fix tail: grown 1800 → 2200 for the Efficiency card's caption + note line; 2200 →
    // 2400 for the LANGUAGE section (4 October 2026). See the sibling row above.
    // v0.8.171: grown from 1600 — PERFORMANCE gained a card above the DISPLAY section. See the
    // sibling row above.
    app.window().set_size(slint::LogicalSize::new(1200.0, 2400.0));
    let awz = app.as_weak();
    app.on_set_panels_default(move |cell| {
        if let Some(a) = awz.upgrade() {
            crate::photo_details::apply_panels_seg(&a, cell, &pms);
        }
    });
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0); // layout pass
    app.invoke_set_panels_default(2); // On — the RIGHTMOST cell, so a leftward drag has room to show

    let seg = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::infoseg")
        .next()
        .expect("infoseg not found — Settings open? DISPLAY section mounted?");
    let (sp, ss) = (seg.absolute_position(), seg.size());
    // Every Seg in the tree owns a `pill`; take the one inside THIS seg's rect.
    let pill = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "Seg::pill")
        .find(|e| {
            let p = e.absolute_position();
            p.x >= sp.x && p.x < sp.x + ss.width && p.y >= sp.y && p.y < sp.y + ss.height
        })
        .expect("no Seg::pill inside the info seg's rect");
    // Settle the pill on its resting cell before measuring (the x binding animates, anim-fast).
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(200));
    let at_rest = pill.absolute_position().x;

    let (ixs, iy) = seg_cell_centres(&app, "MainWindow::infoseg", 3);
    let mut seen: Vec<f32> = Vec::new();
    drag_probed(&app, &[(ixs[2], iy), (ixs[1], iy), (ixs[0], iy)], |_| {
        // let the pill's `animate x` reach the new cell before sampling
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(200));
        seen.push(pill.absolute_position().x);
    });
    assert_eq!(seen.len(), 2, "both intermediate moves were sampled");
    assert!(
        seen[0] < at_rest - 1.0,
        "the pill must LEAVE the press cell as the finger crosses onto Minimised (rest x={at_rest}, \
         mid-drag x={}) — with `sel` frozen until the release, a still pill means the highlight \
         stopped telling the user what they are about to pick",
        seen[0]
    );
    assert!(
        seen[1] < seen[0] - 1.0,
        "…and keep following onto Hidden ({} then {})",
        seen[0],
        seen[1]
    );
    // The release writes the cell the pill was already showing, so nothing jumps back.
    assert_eq!(app.get_panels_default(), 0, "released on Hidden → Hidden committed");
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(200));
    let settled = pill.absolute_position().x;
    assert!(
        (settled - seen[1]).abs() < 1.0,
        "the pill must stay where the finger left it (mid-drag {}, after release {settled}) — a \
         jump here is the highlight disagreeing with the value that was just committed",
        seen[1]
    );
    app.set_settings_open(false);
}

/// v0.8.95 (v0.8.94-audit V2): a RIGHT-click on a segmented control commits NOTHING. The shared
/// pointer-event arm gated its DOWN branch on the left button but not its UP branch, and the engine
/// delivers `Up` for every button — so a right-click emitted `changed(press-seg)` with a `press-seg`
/// no left press had ever set. On a freshly mounted control that is -1: the Settings sheet is
/// `if root.settings-open : Rectangle`, so every open remounts the subtree at -1, and one right-click
/// on a seg row wrote -1 into a real setting while the accent pill slid out of the clipped track and
/// NO cell was highlighted. Pre-existing, but v0.8.94 promoted this arm to the info seg's ONLY commit
/// path — and v0.8.96's commit-on-release keeps it there (`deferred-commit` leaves `committed` false
/// for the whole gesture, so the release arm is the only writer), so it is load-bearing.
///
/// The LEFT click at the end is the control: it proves the pointer really reaches this seg through
/// the Settings Flickable, so the right-click assertions are not vacuous.
#[test]
fn right_click_on_a_seg_commits_nothing() {
    let app = boot();
    // Tall enough that the Fast View card is inside the Settings viewport (the Flickable clips);
    // 1600 → 1800 when the LANGUAGE section came to lead Settings (4 October 2026); 1800 → 2100
    // when the mode row and the background wait joined PERFORMANCE above Fast View (round 2a).
    app.window().set_size(slint::LogicalSize::new(1200.0, 2100.0));
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0); // layout pass
    // Detail's three cells (Ultrafast | Faster | Sharper since 7 December 2026); Sharper is cell 2.
    let (dxs, dy) = seg_cell_centres(&app, "MainWindow::detailseg", 3);
    assert_eq!(app.get_quality_super(), 1, "Detail starts on Supersample");
    #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
    for cell in 0..3 {
        click(&app, dxs[cell], dy, i_slint_core::items::PointerEventButton::Right);
        assert_eq!(
            app.get_quality_super(),
            1,
            "a right-click on cell {cell} must commit nothing — least of all the -1 a never-pressed \
             press-seg carries (that renders as NO cell selected at all)"
        );
        assert!(!app.get_ultrafast(), "…nor Ultrafast (cell {cell})");
    }
    // CONTROL: the same coordinates, left button — still a normal commit (Faster preview).
    click(&app, dxs[1], dy, i_slint_core::items::PointerEventButton::Left);
    assert_eq!(
        app.get_quality_super(),
        0,
        "CONTROL: a left click still commits (if this fails, the right-click halves prove nothing)"
    );
    app.set_settings_open(false);
}

/// v0.8.96-audit (owner amendment, 2026-07-26): the Settings → CONTROLS row for the "i" action reads
/// STATE-DERIVED. Its ACTIONS-table label is the COMMON case — "Minimise / expand info panel" —
/// because fully-off is a rare state the user opts into deliberately; but while the panel IS off
/// that label describes something the key cannot do from there, so the rendered row borrows the
/// ctx-menu's own off-state imperative instead. Both halves are pinned: the derived property across
/// all four (open, min) pairs, and the RENDERED row — which is fed from a Rust-built STATIC model,
/// so from the Rust side alone a stale label and a live one look identical.
///
/// LIVE is the whole point: the row has to move while the Settings sheet is open, because that is
/// exactly where a user watching it presses i.
///
/// FALSIFIER (L28): bind the row's Text back to plain `kb.label` and the rendered half fails — the
/// row keeps reading "Minimise / expand info panel" with the panel off. Give `info-bind-label`'s off
/// branch its own "Show info panel" literal instead of reading `info-cmd-title` and the equality
/// below stops proving anything: reword the photo's right-click row and only one of the two
/// surfaces would follow.
///
/// v0.8.97 (ruling 5): the off branch inherits the plural for free — it READS `info-cmd-title`, so
/// with both floating panels hidden this row now says "Show panels" with no second decision written
/// anywhere. That inheritance is asserted below across `raw-open` rather than assumed.
#[test]
fn controls_info_row_label_follows_the_panel_state() {
    let app = boot();
    // ── the derived property, all four states × both develop-panel states.
    for (open, min) in [(false, false), (false, true), (true, true), (true, false)] {
        for raw_open in [false, true] {
            app.set_info_open(open);
            app.set_info_min(min);
            app.set_raw_open(raw_open);
            let want = if open {
                "Minimise / expand info panel"
            } else if raw_open {
                "Show info panel" // the LEGACY pair — the develop panel is already on screen
            } else {
                "Show panels" // the seg's Hidden cell put both away; the key brings both back
            };
            assert_eq!(
                app.get_info_bind_label().as_str(),
                want,
                "(open={open}, min={min}, raw_open={raw_open})"
            );
            if !open {
                assert_eq!(
                    app.get_info_bind_label().as_str(),
                    app.get_info_cmd_title().as_str(),
                    "the off-state label must BE the ctx-menu's own string, not a second copy of it"
                );
            }
        }
    }
    app.set_raw_open(true);

    // ── the RENDERED row, built from the real ACTIONS table through the real row builder.
    let keymap: std::collections::HashMap<String, String> =
        crate::ACTIONS.iter().map(|(id, _, d)| (id.to_string(), d.to_string())).collect();
    let rows = crate::support::keybind_rows(&keymap, &None, &None);
    assert_eq!(
        rows.iter().find(|r| r.action.as_str() == "info").expect("an `info` row in ACTIONS").label.as_str(),
        "Minimise / expand info panel",
        "the STATIC label — what capture-conflict messages name this action by — is the common case"
    );
    app.set_keybinds(std::rc::Rc::new(slint::VecModel::from(rows)).into());
    // RIG GOTCHA: the element finder SKIPS items that are clipped away (`ItemRc::is_visible`), and
    // CONTROLS is the second-to-last section of a very tall Settings body inside a clipping
    // Flickable. At the sibling seg tests' 1800px the sheet mounts and `detailseg` (Fast View) is
    // found while every CONTROLS row silently reports zero matches — indistinguishable from a
    // broken binding. The window is sized past the whole body instead of scrolling the Flickable
    // (whose viewport-y no rig-reachable property exposes).
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    app.set_settings_open(true);
    let shown = |a: &ui::MainWindow, s: &str| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, s).count()
    };

    app.set_info_open(true);
    app.set_info_min(false);
    hover(&app, 600.0, 300.0); // layout pass
    // A sibling row proves the CONTROLS list really rendered — without it, every count below
    // would read 0 for a clipped-away section and the assertions would pass vacuously in reverse.
    assert_eq!(shown(&app, "Reset zoom"), 1, "CONTROL: the keybind list is rendered and reachable");
    assert_eq!(shown(&app, "Minimise / expand info panel"), 1, "the open-state row renders");
    assert_eq!(shown(&app, "Show info panel"), 0, "…and only that one");

    // The user presses i with the sheet still open — the row must follow, in place.
    app.set_info_open(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(shown(&app, "Show info panel"), 1, "the label moves LIVE while Settings is open");
    assert_eq!(
        shown(&app, "Minimise / expand info panel"),
        0,
        "a stale static label is exactly what a Rust-side model rebuild would have left behind here"
    );
    app.set_settings_open(false);
}

/// v0.8.116 (D-C, owner ruling) — THE REVEAL-LINGER CARD MOVES TO DISPLAY.
///
/// "Include it in display as you recommended since it also touches full screen mode hover-linger
/// time." The card governs a RECOVERY affordance (how long the "i" button waits after a hover reveals
/// it) and every full-screen corner reveal — pacing, not an engine lever — yet it sat under DEVELOPER's
/// "changing them can degrade performance" note, which is the G4 rule inverted.
///
/// Pinned positionally, because that is what a section IS in a scrolling body: the card's title must
/// render below the DISPLAY label and above the next section's. The window is 9000px tall so the whole
/// Settings body mounts — a row scrolled out of the body's Flickable reports ZERO matches to the
/// element finder, which is indistinguishable from a broken binding (v0.8.96-audit).
///
/// FALSIFIER (L28): move the card back under the DEVELOPER label and the ordering assertion fails.
/// Delete the caption's second clause (the full-screen half) and the caption row fails — the owner's
/// reason for the move is that ONE timer serves both roles, so a caption naming one of them is the
/// card the sweep already flagged.
#[test]
fn the_reveal_linger_card_sits_in_display() {
    let app = boot();
    // The whole Settings body must be mounted for the finder to see the lower sections.
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    app.set_motion_ui(false);
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0);

    let label_y = |t: &str| -> f32 {
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "SectionLabel")
            .find(|e| e.accessible_label().map(|l| l == t).unwrap_or(false))
            .unwrap_or_else(|| panic!("the {t} section label is mounted"))
            .absolute_position()
            .y
    };
    let card_y = i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, "Corner controls stay visible")
        .next()
        .expect("the Reveal linger card's title is mounted")
        .absolute_position()
        .y;
    let (display_y, dev_y) = (label_y("DISPLAY"), label_y("DEVELOPER"));
    assert!(display_y < dev_y, "DISPLAY precedes DEVELOPER in the Settings body");
    assert!(
        card_y > display_y && card_y < dev_y,
        "the Reveal linger card must render inside DISPLAY (label {display_y}, card {card_y}, \
         DEVELOPER {dev_y})"
    );

    // THE CAPTION names BOTH roles — the reason the card belongs in DISPLAY at all. Read off the
    // rendered text, so a caption that quietly loses one half fails here.
    let caption = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "Text")
        .filter_map(|e| e.accessible_label())
        .map(|s| s.to_string())
        .find(|s| s.starts_with("Keep corner controls visible for "))
        .expect("the linger caption is rendered");
    assert!(
        caption.contains("normal view") && caption.contains("info button"),
        "the caption must name the NORMAL-view reveal (the \"i\" button): {caption:?}"
    );
    assert!(
        caption.contains("immersive mode"),
        "the caption must name the FULL-SCREEN hover linger — the owner's reason for DISPLAY: {caption:?}"
    );
    // v0.8.117 (F2, owner-ruled option (a)): …and the FULL-SCREEN half LEADS. The normal-view "i"
    // reveal is armed only while the info panel is fully off, and the fresh-install default is both
    // panels ON — so leading with it opened the card on a state the reader must opt into from
    // Settings (the COMMON-CASE COPY inversion), while the half every user reaches from the default
    // came second. FALSIFIER (L28): swap the two clauses back and this fails while the two
    // "names both roles" assertions above stay green — which is exactly how v0.8.116 shipped it.
    let fs = caption.find("immersive mode").expect("checked above");
    let iv = caption.find("normal view").expect("checked above");
    assert!(
        fs < iv,
        "the full-screen half must LEAD — it is the one reachable from the shipped default: {caption:?}"
    );
    // …and the garden-path reduced relative is gone with it.
    assert!(
        !caption.contains("button a bottom-right hover brings back"),
        "the reduced relative clause is retired: {caption:?}"
    );
    assert!(
        !caption.contains("flash"),
        "reveal copy never uses \"flash\" (the standing word ban): {caption:?}"
    );
}

/// v0.8.169 (items 3+6+7, OWNER RULING) — THE DEVELOPER SECTION, RESTRUCTURED.
///
/// *"…as most of the developer options are no longer touched for quite a while, fold the developer
/// section items except the dev panel (HUD) and the new locate logs button in a show legacy dev
/// settings section so that they do not distract users."* Plus item 7's lane-cap control, which the
/// owner ruled into the VISIBLE tier because he is going to use it on the laptop.
///
/// The claim has two halves and a test that proved only one would be worse than none: the folded
/// rows must be GONE (mount-gated, never `visible:` — a hidden body keeps its space and steals its
/// clicks, ledger L4), and the three visible rows must still be there. Both directions, plus the
/// folds KEPT across a close and a reopen while Falcon runs (the owner, 24 November 2026: "a location
/// and expand state memory could be helpful [...] and such memory clears when falcon is closed"): the
/// properties are the window's own, so they outlive the sheet's mount gate.
///
/// FALSIFIER (L28): delete the `if root.dev-legacy-open` gate and block 1's `count == 0` asserts
/// redden. Move any of the three visible rows inside the fold and its block-1 presence assert
/// reddens. Put a `root.dev-legacy-open = false` line back in the open arm of `changed settings-open`
/// and block 3 reddens while blocks 1 and 2 stay green — a fold that forgets when it should not.
/// Change `visible:` for the `if` and block 1 reddens too (a hidden element still mounts).
///
/// v1.0.0-rc (queue item 33, OWNER RULING 2.4b) — ONE FOLD BECAME TWO, so this row now measures
/// both. The membership lists ARE the ruling ((c): Advanced = the levers with a reason to be
/// touched; Legacy = the five engine levers), so a row that migrates between them fails here by
/// name, and each header must open ONLY its own body. The `visible:`-versus-`if` half is no
/// longer left to the count alone: block 1b measures the DISTANCE between the two headers, which
/// is the geometry a real unmount collapses and a hidden body does not (ledger L49).
///
/// FALSIFIER, item 33 additions: swap one row between the two folds and block 1's shared loop
/// still passes while block 2 fails on that name; spell either body's gate `visible:` instead of
/// `if` and block 1b's `gap_closed` assertion fails while every count stays green; put
/// `root.dev-advanced-open = false` back in `changed settings-open` and block 3's first assertion
/// fails alone.
#[test]
fn the_developer_section_folds_advanced_and_legacy_and_keeps_them_as_left() {
    let app = boot();
    // Tall enough for the whole Settings body to mount — the rig's finder skips Flickable-clipped
    // rows, and this section is far down the sheet (the v0.8.96-audit 1200x9000 precedent).
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    app.set_motion_ui(false);
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0);

    let seen = |t: &str| {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, t).count()
    };
    // The two folds' rows, by their rendered labels — ADVANCED first, then LEGACY. WHICH LIST a
    // row is in is the owner's 2.4b split, so a row that migrates between them fails by name.
    let advanced = [
        "Direct bulk rating (no ask)",
        "Posture benchmark (dev)",
        "Filmstrip drag-up tolerance",
        "GPU backend",
    ];
    let legacy = [
        "Async frosted blur (decode pool)",
        "RAM frame cache (L2)",
        "Browse-priority detail scheduling",
        "Frost from thumbnails",
        "Decode pool: cores − 2 workers (restart)",
    ];

    // ── (1) COLLAPSED on open: both headers are there, neither body is, and the three rows the
    //        ruling keeps visible are.
    assert!(!app.get_dev_advanced_open(), "the Advanced fold opens collapsed");
    assert!(!app.get_dev_legacy_open(), "the Legacy fold opens collapsed");
    assert_eq!(seen("Advanced"), 1, "the first disclosure header is always mounted");
    assert_eq!(seen("Legacy"), 1, "…and so is the second");
    assert_eq!(
        seen("Legacy dev settings"),
        0,
        "…under its item-33 name: the section label already says DEVELOPER, so \"dev settings\" \
         was the section's own word repeated inside it"
    );
    for l in advanced.iter().chain(legacy.iter()) {
        assert_eq!(seen(l), 0, "{l:?} must be folded away, not merely dimmed");
    }
    assert_eq!(seen("Dev panel (HUD)"), 1, "the HUD toggle stays in the visible tier");
    assert_eq!(seen("Show log file"), 1, "…and the locate-logs button the menu gave up (item 3)");
    assert_eq!(
        seen("HEIC hardware lane: speculative decode cap"),
        1,
        "…and item 7's lane-cap card, which the owner ruled OUT of the fold and re-confirmed \
         VISIBLE for item 33 (\"Proceed with (a)\", 2026-09-06)"
    );
    assert_eq!(
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::lanecapseg")
            .count(),
        1,
        "the three-option control itself is mounted (no env lever set in this process)"
    );

    // ── (1b) L49: THE ABSENCE ABOVE IS ALSO A GEOMETRY CLAIM. Slint's element query skips
    //        `visible: false` items, so "count == 0" alone passes identically for a body that is
    //        unmounted (correct, L4) and for one that merely cannot be seen while still holding
    //        its space and stealing its clicks. The DISTANCE between the two headers is what only
    //        a real unmount collapses.
    let head_y = |id: &str| {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id)
            .next()
            .unwrap_or_else(|| panic!("{id} is mounted"))
            .absolute_position()
            .y
    };
    let gap_closed = head_y("MainWindow::devlegacyhead") - head_y("MainWindow::devadvancedhead");
    assert!(
        gap_closed < 60.0,
        "with Advanced closed the Legacy header sits one row below it, not a body away \
         ({gap_closed}px)"
    );

    // ── (2) EACH HEADER OPENS ONLY ITS OWN BODY.
    app.set_dev_advanced_open(true);
    hover(&app, 600.0, 300.0);
    for l in advanced {
        assert_eq!(seen(l), 1, "{l:?} must be reachable once ADVANCED is open");
    }
    for l in legacy {
        assert_eq!(seen(l), 0, "{l:?} belongs to the OTHER fold and must stay unmounted");
    }
    let gap_open = head_y("MainWindow::devlegacyhead") - head_y("MainWindow::devadvancedhead");
    assert!(
        gap_open > 300.0,
        "…and the opened body really occupies the space between the two headers ({gap_open}px \
         against {gap_closed}px closed)"
    );
    app.set_dev_legacy_open(true);
    hover(&app, 600.0, 300.0);
    for l in advanced.iter().chain(legacy.iter()) {
        assert_eq!(seen(l), 1, "{l:?} must be reachable with both folds open");
    }
    assert_eq!(seen("Dev panel (HUD)"), 1, "…and the visible tier is not duplicated by expanding");
    assert_eq!(seen("Show log file"), 1);
    // v0.9.63's rule, kept by the split: the dev-levers note rides INSIDE Legacy, with the two
    // rows it annotates (RAM frame cache L2, pool18) — not in the fold the other rows went to.
    app.set_dev_levers_live(false);
    app.set_dev_levers_note("Not on this build.".into());
    hover(&app, 600.0, 300.0);
    assert_eq!(seen("Not on this build."), 1, "the O28 honest-dead-row note stayed with its rows");
    app.set_dev_advanced_open(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(seen("Not on this build."), 1, "…and it is Legacy's, so closing Advanced keeps it");
    app.set_dev_advanced_open(true);
    app.set_dev_levers_live(true);
    app.set_dev_levers_note("".into());

    // ── (3) BOTH FOLDS KEPT. Close and reopen: each is as it was left (both open here), its rows
    //        mounted again with the panel.
    app.set_settings_open(false);
    // The close must be OBSERVED before the reopen (`changed settings-open` runs only when change
    // handlers are flushed), or the two writes coalesce into "no change at all" and a reset put back
    // in the handler would not fire. (That is a fact about the rig, not about the app: a real close and
    // a real reopen are separated by whole event loops.)
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    app.set_settings_open(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    hover(&app, 600.0, 300.0);
    assert!(app.get_dev_advanced_open(), "the Advanced fold is still open after a reopen");
    assert!(app.get_dev_legacy_open(), "…and Legacy too");
    assert_eq!(seen("Frost from thumbnails"), 1, "…and their rows are mounted again with the panel");
    assert_eq!(seen("Direct bulk rating (no ask)"), 1);
    app.set_settings_open(false);
}

/// v0.8.119 (design-sweep O18): the Floating-panels captions stop promising a memory that is
/// switched off. The per-folder panel min-state memory has no cap of its own — it SHARES the sort
/// cap (`resolve_panel_min` returns None at 0) — so a photographer who set Settings → INPUT → Sort
/// memory to 0 because he wants one sort everywhere silently lost panel memory too, while all three
/// cells kept telling him "Folders you have already arranged reopen the way you left them".
///
/// FALSIFIER (L28): bind `memory-clause` to the note unconditionally (its pre-round shape) and the
/// cap-0 rows fail. Change `sort-cap-eff`'s tier table from `[0, 3, 10]` so it stops mirroring
/// support::eff_resume_cap and the tier rows fail.
#[test]
fn the_panel_memory_promise_tracks_the_cap_that_governs_it() {
    let app = boot();
    let caption = |a: &ui::MainWindow| -> String {
        // the three Floating-panels captions are the only Texts carrying this sentence's tail
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(a, "Text")
            .filter_map(|e| e.accessible_label())
            .map(|l| l.to_string())
            .find(|l| l.contains("applies it to both panels right away"))
            .expect("the Floating panels caption is mounted")
    };
    // The whole Settings body must be mounted for the finder to reach DISPLAY (the Flickable
    // culls what is off-screen) — the reveal-linger row's idiom.
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    app.set_motion_ui(false);
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0);

    // the cap's effective value must mirror support::eff_resume_cap exactly (custom wins; else the
    // named preset). eff_resume_cap's own table is pinned by main.rs's unit test.
    for (custom, tier, want) in [(0, 0, 0), (0, 1, 3), (0, 2, 10), (50, 2, 50), (7, 0, 7)] {
        app.set_sort_cap_custom(custom);
        app.set_sort_cap_tier(tier);
        assert_eq!(app.get_sort_cap_eff(), want, "custom {custom} / tier {tier}");
    }

    for cell in [0, 1, 2] {
        app.set_panels_default(cell);
        app.set_sort_cap_custom(0);
        app.set_sort_cap_tier(2); // 10 folders — the memory is really on
        hover(&app, 180.0, 400.0);
        let on = caption(&app);
        assert!(
            on.contains("Folders you have already arranged reopen the way you left them"),
            "cell {cell}: with a live cap the promise is true and stays"
        );
        app.set_sort_cap_tier(0); // Off
        hover(&app, 180.0, 400.0);
        let off = caption(&app);
        assert!(
            !off.contains("Folders you have already arranged"),
            "cell {cell}: with the cap at 0 the memory is off, so the sentence must go"
        );
        assert!(
            off.contains("applies it to both panels right away"),
            "cell {cell}: …and the rest of the caption is untouched"
        );
        assert!(!off.contains("  "), "cell {cell}: no double space where the clause was removed");
    }
    app.set_settings_open(false);
}

/// v0.8.124 (R5) — **§43's rate cap accepts the lane the acceptance window was widened to learn.**
///
/// I4 widened the producer's window to 3.0 s so the 48 MP HEIC lane could be measured at all; the
/// consumer kept a bare `sustained_fps > 1.0` sentinel from the JPEG era, when a 0.5 s window could
/// not emit anything below 2 fps. So every rate that lane actually settles at — the alternating
/// 0.9 s / 2.4 s profile folds to 0.94 fps — was silently discarded by the ONLY consumer that reads
/// it, back to the benched JPEG figure or the 10 fps floor. That is the exact fallback I4 exists to
/// stop, on the exact lane it was widened for.
///
/// FALSIFIER (L28): restore the `sustained_fps > 1.0` sentinel and block 2 reddens; write the floor
/// as an independent literal instead of `1.0 / DETAIL_FPS_MAX_GAP_S` and block 3's two edge rows
/// stop meaning what they say the moment the window moves; drop the `zoom_sharp_active` guard and
/// block 4 reddens (Speed mode would be capped by a hold it does not do).
#[test]
fn the_zoomed_sharp_cap_accepts_a_sub_one_fps_lane() {
    let app = boot();
    app.set_compare(false);
    app.set_zoom_always_sharp(true);
    app.set_zoom(2.0); // past ZOOM_SHARP_EPS — the mode is engaged
    app.set_scrub_fps(30.0);
    app.set_bench_fullres_fps(14);

    // ---- (1) NOTHING MEASURED YET ⇒ the benched full-res figure, exactly as before ----
    assert!((crate::navigation::effective_scrub_fps(&app, 0.0, crate::support::EfficiencyLimits::RELEASED) - 14.0).abs() < 1e-4);

    // ---- (2) THE LANE I4 WAS WIDENED FOR. 0.25·(1/2.4) + 0.75·(1/0.9) = 0.937 fps — a genuinely
    // learned HEIC rate, and the one v0.8.123 threw away.
    assert!(
        (crate::navigation::effective_scrub_fps(&app, 0.937, crate::support::EfficiencyLimits::RELEASED) - 0.937).abs() < 1e-4,
        "a measured sub-1 fps lane paces the browse; it is not 'no measurement'"
    );

    // ---- (3) THE FLOOR IS THE PRODUCER'S OWN WINDOW, both sides of it ----
    let floor = crate::support::DETAIL_FPS_MIN;
    assert!((crate::navigation::effective_scrub_fps(&app, floor, crate::support::EfficiencyLimits::RELEASED) - floor).abs() < 1e-4);
    assert!(
        (crate::navigation::effective_scrub_fps(&app, floor * 0.9, crate::support::EfficiencyLimits::RELEASED) - 14.0).abs() < 1e-4,
        "below what the fold can ever emit is not a rate — fall back rather than pace to it"
    );

    // ---- (4) SPEED mode / unzoomed: the user's own scrub rate, untouched ----
    app.set_zoom_always_sharp(false);
    assert!((crate::navigation::effective_scrub_fps(&app, 0.937, crate::support::EfficiencyLimits::RELEASED) - 30.0).abs() < 1e-4);
    app.set_zoom(1.0);
}

/// v0.8.123 (I3, owner-ruled 2026-07-28) — **the §43 Always-sharp explanation names the slow lane under
/// EVERY one of its arms.**
///
/// The mode's sentences quote a rate: the benchmarked one from `bench_fullres_fps`, the
/// unbenchmarked one as "~10 fps". Both are JPEG-lane figures and a 48 MP HEIC lane sustains ~1.1
/// shots/s, so the owner turned this mode on, browsed a phone folder, and got one shot per
/// multi-second decode with nothing anywhere saying the figure did not apply to his files. One
/// producer, joined after every arm, so no arm can carry a stale copy.
///
/// 13 December 2026 (the owner: "fold these additional explanations in the hover of that element instead to keep the
/// interface clean for any non-settings panels, like the speed panel"): the sentences are the hover text of the
/// "Always sharp" option, no longer paragraphs in the panel (`spd-sharp-tip`, main_window.slint). So this row hovers
/// the option and reads the tooltip, and pins that the HEIC sentence is no paragraph (`slownote` is gone).
///
/// v0.8.124 (R8): the sentence is CAPABILITY-GATED at its producer — "" where the HEIC lane decodes
/// in hardware — so the hover adds it only where the string is not empty (no empty line), and block 5 pins
/// that. The rig drives the property directly, which is how the Windows trunk can pin the Mac trunk's
/// rendering.
///
/// HONEST LIMIT (N30): this test WRITES the property it then reads, so the one production wire
/// (`app.set_zoom_sharp_slow_note(...)` in main.rs's settings restore) has NO falsifier here. What IS
/// pinned: the sentence itself (unit row), every arm, the Speed option's absence of it, and the
/// capability gate.
///
/// FALSIFIER (L28): join the caveat after only the benched arm and block 3 reddens; add it to Speed's
/// hover and block 4 reddens; drop the `zoom-sharp-slow-note != ""` term from the join and block 5 reddens
/// (an accelerated lane would end the hover with an empty line).
#[test]
fn the_zoomed_always_sharp_caption_names_slow_formats_in_both_arms() {
    use crate::hovertips_tests::{hover_zoom_option, mounted};
    let app = boot();
    let note = crate::support::zoom_sharp_slow_note();
    // The Windows/Linux trunk's own sentence; on an accelerated trunk `note` is "", so the rig drives
    // a non-empty literal for blocks 1-4 and pins the empty case explicitly in block 5.
    let live_note = if note.is_empty() {
        "HEIC files step at their decode rate here — each zoomed step waits for the full frame."
    } else {
        note
    };
    let ends = |t: &str| t.ends_with(&format!("\n{live_note}"));
    app.set_zoom_sharp_slow_note(live_note.into());
    app.set_loading_open(true); // the browse-speed popup, where the "When zoomed" control lives
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(400)); // its slide lands
    app.set_zoom_always_sharp(true);

    // ---- (1)+(2) BENCHMARKED: the rate sentence, and the caveat after it ----
    app.set_benchmarked(true);
    app.set_zoom_sharp_note(crate::support::zoom_sharp_note(14, true));
    let t = hover_zoom_option(&app, 1);
    assert!(t.starts_with(app.get_zoom_sharp_note().as_str()) && ends(&t), "the benched arm carries the slow-format caveat: {t:?}");
    assert_eq!(mounted(&app, live_note), 0, "…in the hover, not as a paragraph");

    // ---- (3) NOT BENCHMARKED: the "~10 fps" arm carries the SAME sentence ----
    app.set_benchmarked(false);
    hover(&app, 1100.0, 760.0);
    let t = hover_zoom_option(&app, 1);
    assert!(t.starts_with("Held to ~10 fps") && ends(&t), "the unbenched arm carries it too — its 10 fps is a JPEG figure as well: {t:?}");

    // ---- (4) SPEED says nothing about slow formats: it makes no rate promise to qualify ----
    let t = hover_zoom_option(&app, 0);
    assert!(!t.contains(live_note), "COMMON-CASE COPY: no caveat where there is no claim: {t:?}");

    // ---- (5) v0.8.124 (R8): the HARDWARE-HEIC trunk. The producer returns "" there, and an empty
    // line is not an honest caption. The join tests the string, so the hover ends with the arm.
    app.set_zoom_sharp_slow_note("".into());
    hover(&app, 1100.0, 760.0);
    let t = hover_zoom_option(&app, 1);
    assert!(!t.contains('\n') && t.starts_with("Held to ~10 fps"), "an accelerated lane names no slow format at all: {t:?}");
    app.set_loading_open(false);
}

/// THE OWNER, 7 DECEMBER 2026: "3 should show the speed limit like windows". AFTER A BENCHMARK ON GENERATED TEST
/// IMAGES A MAC'S SPEED PANEL SHOWS WHAT WINDOWS' SHOWS: the speed slider's limit veil, the line with the measured
/// rate (the mode's limit as a share of the benchmark), and the "Always sharp" caption with its rate (since
/// 13 December 2026 the caption is the option's hover text, so the row reads the hover). The Rust readers
/// are read with the Mac's value on the window: `browse_limits::bench_best_fps` (the mode's limits each tick, Custom's
/// typed speed, Balanced's limit on Custom's card, the ask before a mode change) gives the generated result's rate, and
/// `navigation::effective_scrub_fps` paces a zoomed Always-sharp browse to the result's full-size rate. The same
/// result is read with `is-mac` false and true, and the two read alike. Without a result the warning arm stands
/// alone.
///
/// FALSIFIER (L28): the Mac's term put back, `&& !(root.is-mac && root.bench-synthetic)`, on the veil's `limit-frac`
/// and on the hover text's `root.benchmarked` arm (`spd-sharp-tip`), and `&& !(app.get_is_mac() && app.get_bench_synthetic())` in `bench_best_fps`'s
/// first argument and in `effective_scrub_fps`'s `b > 0`: the Mac row reddens at "the benchmark's best".
#[test]
fn a_generated_benchmark_shows_a_mac_the_speed_limits_windows_shows() {
    use i_slint_backend_testing::ElementHandle as E;
    let note = crate::support::zoom_sharp_note(14, true);
    let read = |is_mac: bool, benchmarked: bool| {
        let app = boot();
        app.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
        app.set_motion_ui(false);
        app.set_is_mac(is_mac);
        // A generated-image result as the drain or the restore leaves it, or none (a never-benchmarked window).
        let fps = |v: i32| if benchmarked { v } else { 0 };
        app.set_benchmarked(benchmarked);
        app.set_bench_synthetic(benchmarked);
        app.set_bench_sub_fps(fps(40));
        app.set_bench_super_fps(fps(25));
        app.set_bench_fullres_fps(fps(14));
        app.set_quality_super(1);
        app.set_ultrafast(false);
        app.set_scrub_fps(30.0);
        app.set_compare(false);
        app.set_zoom(2.0);
        app.set_zoom_always_sharp(true);
        app.set_zoom_sharp_note(note.clone());
        let best = crate::browse_limits::bench_best_fps(&app, true);
        let limits = crate::support::mode_limits(
            crate::support::MODE_BALANCED,
            crate::support::CustomLimits::BALANCED_COPY,
            None,
            8,
            30.0,
            None,
            None,
            best,
        );
        let line = crate::support::scrub_fps_mode_note(limits, 30.0);
        app.set_fps_eff_note(line.clone().into());
        let paced = crate::navigation::effective_scrub_fps(&app, 0.0, crate::support::EfficiencyLimits::RELEASED);
        app.set_loading_open(true); // the browse-speed panel
        hover(&app, 600.0, 300.0);
        let n = |id: &str| E::find_by_element_id(&app, id).count();
        let shown = |t: &str| E::find_by_accessible_label(&app, t).count();
        let caption = usize::from(crate::hovertips_tests::hover_zoom_option(&app, 1) == note.as_str());
        hover(&app, 600.0, 300.0);
        let seen = (n("CustomSeg::frostveil"), shown(&line), caption, n("MainWindow::sharpunbenched"));
        (best, line, seen, paced)
    };
    let (best, line, seen, paced) = read(false, true);
    assert_eq!(best, Some(25.0), "Windows: the benchmark's best at Sharper preview");
    assert!(line.contains("two-thirds of this machine's benchmark speed"), "Windows: the line with the rate: {line:?}");
    assert_eq!(seen, (1, 1, 1, 0), "Windows: the veil, the line with the rate, the caption with its rate, no warning");
    assert!((paced - 14.0).abs() < 1e-4, "Windows: the zoomed pace is the result's full-size rate: {paced}");
    let (mbest, mline, mseen, mpaced) = read(true, true);
    assert_eq!(mbest, best, "a Mac: the benchmark's best, as Windows");
    assert_eq!(mline, line, "a Mac: the line with the rate, as Windows");
    assert_eq!(mseen, seen, "a Mac: the veil, the line and the caption with its rate, as Windows");
    assert!((mpaced - paced).abs() < 1e-4, "a Mac: the zoomed pace, as Windows: {mpaced}");
    // Without a result, on either platform: no rate anywhere, and the warning arm.
    for is_mac in [false, true] {
        let (best, line, seen, paced) = read(is_mac, false);
        assert_eq!(best, None, "is_mac {is_mac}: no result, no best");
        assert_eq!((seen.0, seen.2, seen.3), (0, 0, 1), "is_mac {is_mac}: no veil, no caption with a rate, the warning");
        assert!(!line.contains("benchmark speed"), "is_mac {is_mac}: no line with a rate: {line:?}");
        assert!((paced - 10.0).abs() < 1e-4, "is_mac {is_mac}: the 10 fps floor: {paced}");
    }
}

/// v0.8.196 FIX TAIL (skeptic B, R4 — CONFIRMED) — **THE FAST VIEW CARD SAYS WHEN THE POSTURE IS
/// HOLDING ITS SETTING.**
///
/// The posture forces Subsample; the user's control is `detailseg` in the very next `SettingsGroup`,
/// whose pill went on sitting on **Supersample** while the app decoded **Subsample**, with no note
/// anywhere. That is the v0.8.195 R1c defect — *"the title IS the setting and the pill sits on it"* —
/// re-cut on the card next door, in the round that quotes it.
///
/// RED-FIRST — RUN. With the note mounted unconditionally the released block reads
/// `released, the Fast View card has nothing to say: left: 1 / right: 0`.
///
/// FALSIFIER (L28): make `efficiency_sampling_sentence` speak for a Subsample install and the
/// third block reddens — a user already on Subsample sees no change and must not be told he does.
#[test]
fn the_fast_view_card_says_when_the_posture_is_holding_its_setting() {
    let app = boot();
    // The Fast View card sits well down the sheet, so the 1200x9000 idiom the other Settings
    // rows use (the rig's Flickable-clipped rows report zero matches otherwise).
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    app.set_motion_ui(false);
    app.set_settings_open(true);
    let engaged = crate::support::EfficiencyLimits::test_ceiling(12.0);
    let mounted = |a: &ui::MainWindow| {
        i_slint_backend_testing::ElementHandle::find_by_element_id(a, "MainWindow::fvnote").count()
    };
    let publish = |a: &ui::MainWindow, lim, user_super: bool| {
        a.set_quality_super(if user_super { 1 } else { 0 });
        a.set_fastview_eff_note(crate::support::efficiency_sampling_sentence(lim, user_super).into());
        hover(a, 600.0, 300.0);
    };

    // RELEASED: nothing to say, and the line is UNMOUNTED rather than blank (L4).
    publish(&app, crate::support::EfficiencyLimits::RELEASED, true);
    assert_eq!(mounted(&app), 0, "released, the Fast View card has nothing to say");

    // ENGAGED on a Supersample install: the card says what is actually being decoded, in its own
    // vocabulary, and promises the setting back.
    publish(&app, engaged, true);
    assert_eq!(mounted(&app), 1, "engaged over a Supersample stop, the card speaks");
    let t = crate::support::efficiency_sampling_sentence(engaged, true);
    assert!(t.contains("Faster preview"), "…in the Fast View card's OWN word: {t}");
    assert!(t.contains("kept"), "…and it promises the user's setting back: {t}");

    // ENGAGED on a Subsample install: nothing changed for him, so nothing is said.
    publish(&app, engaged, false);
    assert_eq!(mounted(&app), 0, "a Subsample install sees no change and is told nothing");
}

/// v0.8.160 (B4/U11) — **"Applied" IS A FACT ABOUT THE LIVE SETTINGS, NOT A LATCH.**
///
/// The card's `applied` flag was written true by the Apply callback and cleared only by a NEW
/// benchmark result. Move the scrub slider or the Fast View seg one click afterwards and the card
/// kept saying "Applied" with its button still disabled: a lying label AND a dead control, in a
/// shipped Settings card, for the rest of the session.
///
/// Driven through the REAL publisher (`support::publish_bench_rec`, the one producer the Apply
/// callback re-derives from) against the REAL binding, because the claim is that the two cannot
/// skew.
///
/// FALSIFIER (L28): re-latch `bench-rec-applied` (make it `in-out` and set it true in
/// `on_apply_bench_rec`) and block 3 reddens — the seg moves and the card still claims Applied.
/// Publish the recommendation's fps UNCLAMPED (drop `bench_rec_scrub_fps`) and block 2 reddens at
/// the Max stop, where `scrub-fps` is clamped to 120 and the raw stop is not.
#[test]
fn the_bench_recommendation_card_says_applied_only_while_it_is() {
    let app = boot();
    app.set_benchmarked(true);
    // The dev box's own numbers: sub 104 / super 69 on an 8216px source, 4K screen ⇒ 30 fps +
    // Supersample (`recommendation_picks_tier_and_stop`'s first row).
    crate::support::publish_bench_rec(&app, 104, 69, 8216, 3840);
    i_slint_core::properties::ChangeTracker::run_change_handlers();

    // ── (1) NOT APPLIED: the live settings are the defaults, not the recommendation.
    app.set_scrub_fps(60.0);
    app.set_quality_super(0);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(!app.get_bench_rec_applied(), "nothing has been applied yet");

    // ── (2) APPLY (exactly the pair `on_apply_bench_rec` writes) ⇒ Applied.
    app.set_scrub_fps(crate::support::bench_rec_scrub_fps(30));
    app.set_quality_super(1);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(app.get_bench_rec_applied(), "the live pair IS the recommendation");

    // ── (3) MOVE THE FAST-VIEW SEG ⇒ the button re-arms, in the same frame, with no write anywhere.
    app.set_quality_super(0);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(!app.get_bench_rec_applied(), "one seg click away is NOT applied");
    // …and BACK ⇒ Applied again. A latch could never do this direction at all.
    app.set_quality_super(1);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(app.get_bench_rec_applied(), "drifting back onto the recommendation re-arms the label");

    // ── (4) THE SCRUB STOP is the other term.
    app.set_scrub_fps(20.0);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(!app.get_bench_rec_applied(), "a different scrub stop is not the recommendation either");

    // ── (5) AND THE PLACEHOLDER STATE (L15): with no benchmark there is nothing to have applied.
    app.set_scrub_fps(crate::support::bench_rec_scrub_fps(30));
    app.set_benchmarked(false);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(!app.get_bench_rec_applied(), "an un-benchmarked machine has applied nothing");
}

/// v0.8.156 (design round, WAVE C — owner rulings Q6, Q3 and Q8+Q32): the three Settings-sheet
/// reorg items, each pinned at the one thing about it that is STRUCTURAL and therefore silently
/// losable — where the sections sit, what the recommendation card says before any benchmark has
/// run, and whether the CONTROLS reset pill exists beside the BASIC pill it was copied from.
///
/// RIG GOTCHA (v0.8.96-audit, restated because this test depends on it): the element finder honours
/// `ItemRc::is_visible`, so rows clipped away by the Settings Flickable report ZERO matches —
/// indistinguishable from a broken binding. The window is sized past the WHOLE body (1200×9000, the
/// established figure) rather than scrolled, because no rig-reachable property exposes viewport-y.
/// The welcome panel is held CLOSED throughout: it hosts the twin `BenchRecCard`, so an open
/// welcome would double every count below.
///
/// FALSIFIER (L28), per part:
///  (1) delete the `SectionLabel { text: "COLOUR"; }` line (i.e. put the colour card back in
///      DISPLAY's tail) and the COLOUR count assert reddens; move that label above the "Reveal
///      linger" card and the `reveal < colour` ordering assert reddens.
///  (2) remove the Settings `BenchRecCard` instance and part 2's first two counts read 0; drop its
///      `if root.rec-text == "" : Text` first-run hint and the "shown after the run" assert
///      reddens; hard-wire the value text (ignoring `rec-text`) and the post-write assert reddens.
///  (3) remove the CONTROLS `cullreset` pill and part 3 reads 0 where it expects 1 — while the
///      basics-edit step still reads 1, which is what tells the two pills apart.
#[test]
fn wave_c_settings_reorg_order_first_run_and_reset_pill() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    app.set_welcome_open(false);
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0); // layout pass
    let shown = |a: &ui::MainWindow, s: &str| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, s).count()
    };
    let y_of = |a: &ui::MainWindow, s: &str| -> f32 {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, s)
            .next()
            .unwrap_or_else(|| panic!("“{s}” not found — Settings open? tall enough window?"))
            .absolute_position()
            .y
    };

    // ── (1) Q6: COLOUR is a section of its own, immediately after DISPLAY ──────────────
    assert_eq!(shown(&app, "COLOUR"), 1, "exactly one COLOUR SectionLabel in the Settings body");
    let display = y_of(&app, "DISPLAY");
    let reveal = y_of(&app, "Corner controls stay visible"); // DISPLAY's last card, unchanged by this wave
    let colour = y_of(&app, "COLOUR");
    let gamut = y_of(&app, "Output colour gamut"); // the moved card's own header row
    let assoc = y_of(&app, "FILE ASSOCIATIONS"); // the section that used to follow DISPLAY
    assert!(
        display < reveal && reveal < colour,
        "the COLOUR label sits AFTER every DISPLAY card (display {display}, reveal linger {reveal}, \
         colour {colour}) — it is what moves the card out of DISPLAY's tail"
    );
    assert!(
        colour < gamut && gamut < assoc,
        "…and immediately BEFORE the colour card, which still precedes FILE ASSOCIATIONS \
         (colour {colour}, card {gamut}, assoc {assoc})"
    );

    // ── (2) Q3: the recommendation card is in Fast View, honest before any run (L15) ───
    assert_eq!(
        shown(&app, "RECOMMENDED FOR THIS MACHINE"),
        1,
        "the Fast View card carries the recommendation card (the welcome's twin is closed)"
    );
    assert_eq!(
        shown(&app, "shown after the run"),
        1,
        "first run: no benchmark has ever run, so the card names what fills it instead of \
         showing a blank line over a dead button"
    );
    app.set_bench_rec_text("Browse at 30 photos/s, sharper preview 4108 px".into());
    hover(&app, 600.0, 300.0);
    assert_eq!(
        shown(&app, "Browse at 30 photos/s, sharper preview 4108 px"),
        1,
        "a result renders the recommendation itself — the ONE string support::bench_rec_text builds"
    );
    assert_eq!(
        shown(&app, "shown after the run"),
        0,
        "…and the first-run hint unmounts with it (mount-gated, never a reserved empty row)"
    );

    // ── (3) Q8+Q32: CONTROLS has the reset pill, and it is a SECOND one ────────────────
    assert!(!app.get_basics_edit(), "BASIC SHORTCUTS starts locked, so its own pill is unmounted");
    assert_eq!(
        shown(&app, "Reset to defaults"),
        1,
        "the CONTROLS pill — the only one on screen while BASIC SHORTCUTS is locked"
    );
    assert_eq!(
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::cullreset")
            .count(),
        1,
        "…and it is the named CONTROLS instance, not the BASIC one leaking out of its Edit gate"
    );
    app.set_basics_edit(true);
    hover(&app, 600.0, 300.0);
    assert_eq!(
        shown(&app, "Reset to defaults"),
        2,
        "unlocking BASIC SHORTCUTS shows ITS pill too — two sections, two identical pills"
    );
    app.set_basics_edit(false);
    app.set_settings_open(false);
}

/// 2026-10-26 (round 2a) — plan test 12: **THE MODE ROW FITS THE SETTINGS CARD IN ITS WIDEST STATE,
/// ENGLISH AND ZH-CN (L5), AND THE STATUS LINE MOUNTS ON ITS TEXT.**
///
/// (2) It lives in PERFORMANCE with the Developer fold shut, and the battery switch and the
/// background wait sit with it. (3) `Seg` centres each label over a clipped track and does NOT
/// elide, so every label (Turbo, Balanced, Eco, Custom) is found inside this instance's control and
/// measured against its own pill, in both languages. (4) The status line is Rust-composed and
/// mounts on its text (L4).
///
/// FALSIFIER (L28): rename a cell in the markup and block 3 cannot find its label; give the Seg a
/// row label (the Efficiency card's "When it runs") and the "Turbo" label overflows its pill in
/// block 3; render the status line unconditionally and block 4's unmount assert reddens.
#[test]
fn the_mode_row_fits_the_settings_card_in_english_and_chinese() {
    use i_slint_backend_testing::ElementHandle as E;
    for (lang, tr) in [("en", (|s: &str| s.to_string()) as fn(&str) -> String), ("zh-CN", zh)] {
        let app = boot();
        slint::select_bundled_translation(lang).expect("the language is bundled");
        app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
        app.set_motion_ui(false);
        // ── (2) PERFORMANCE, with the Developer fold shut — the state a window's first open of Settings is in.
        app.set_settings_open(true);
        hover(&app, 600.0, 300.0);
        assert!(!app.get_dev_legacy_open(), "precondition: the Developer fold opens collapsed");
        let seen = |t: &str| E::find_by_accessible_label(&app, t).count();
        assert_eq!(seen(&tr("Mode")), 1, "[{lang}] the card's title is mounted in the visible tier");
        assert_eq!(E::find_by_element_id(&app, "MainWindow::modeseg").count(), 1, "[{lang}] the control");
        assert_eq!(seen(&tr("Use Eco on battery power")), 1, "[{lang}] the battery switch");
        assert_eq!(seen(&tr("In the background")), 1, "[{lang}] the wait card beside it");
        assert_eq!(E::find_by_element_id(&app, "MainWindow::bgwaitseg").count(), 1);
        assert_eq!(seen(&tr("Efficiency mode")), 0, "[{lang}] the Efficiency card is gone, not joined");
        // ── (3) EVERY LABEL FITS ITS OWN CELL — an OVERLAP test (see the export sheet's twin).
        let seg = E::find_by_element_id(&app, "MainWindow::modeseg").next().expect("the mode Seg");
        let (sp, ss) = (seg.absolute_position(), seg.size());
        let inside = |e: &E| {
            let p = e.absolute_position();
            let w = e.size().width;
            w > 1.0 && p.x < sp.x + ss.width && p.x + w > sp.x && p.y >= sp.y && p.y < sp.y + ss.height
        };
        let pill = E::find_by_element_id(&app, "Seg::pill").find(inside).expect("the mode Seg's pill");
        let cell = pill.size().width;
        assert!(cell > 1.0, "premise: the control has real geometry ({cell}px)");
        for opt in ["Turbo", "Balanced", "Eco", "Custom"] {
            let t = tr(opt);
            let label = E::find_by_accessible_label(&app, &t)
                .find(inside)
                .unwrap_or_else(|| panic!("[{lang}] the \"{t}\" segment label inside the control"));
            assert!(
                label.size().width <= cell,
                "[{lang}] \"{t}\" measures {:.2}px in a {cell:.2}px cell — Seg clips (no elide)",
                label.size().width
            );
        }
        // The battery switch's label fits the card beside its switch: its row is the card's width.
        let row = E::find_by_element_id(&app, "MainWindow::batteryrow").next().expect("the battery row");
        let label = E::find_by_accessible_label(&app, &tr("Use Eco on battery power")).next().unwrap();
        let (rp, rs) = (row.absolute_position(), row.size());
        let (lp, ls) = (label.absolute_position(), label.size());
        assert!(lp.x >= rp.x && lp.x + ls.width <= rp.x + rs.width - 40.0, "[{lang}] the label clears the switch");
        // ── (4) THE STATUS LINE: Rust-composed, mounted on its text, and it names the reason.
        assert_eq!(E::find_by_element_id(&app, "MainWindow::modenote").count(), 0, "[{lang}] empty ⇒ unmounted");
        let longest = "On battery: Eco. Eco is limiting browsing to 5 fps right now. That is the slowest step Falcon will use — this machine is currently slower than 5 fps. Eco is using Faster preview right now — your setting is kept.";
        app.set_mode_note(longest.into());
        hover(&app, 600.0, 300.0);
        let note = E::find_by_element_id(&app, "MainWindow::modenote").next().expect("the status line mounts");
        assert!(note.size().width <= ss.width + 0.5, "[{lang}] the line wraps inside the card");
        assert_eq!(seen(longest), 1, "[{lang}] …and says why");
        app.set_mode_note("".into());
        hover(&app, 600.0, 300.0);
        assert_eq!(E::find_by_element_id(&app, "MainWindow::modenote").count(), 0, "UNMOUNTED, not blank (L4)");
        app.set_settings_open(false);
    }
    let _ = slint::select_bundled_translation("en");
}

/// 2026-10-26 (round 2a) — plan test 14: **THE SPEED PANEL GREYS THE STOPS ABOVE THE MODE'S LIMIT BY
/// GEOMETRY (L49), DISTINCT FROM THE BENCHMARK'S FROST, AND A PICK ON ONE ASKS INSTEAD OF COMMITTING.**
///
/// The veil is proved by where it STARTS (the cell boundary before the first greyed stop), never by
/// `visible:`. A pick on a greyed stop must leave the speed alone and raise the ask with its pills;
/// "Switch to …" changes the mode and then the speed; the battery variant offers the override.
///
/// FALSIFIER (L28): drop `grey-from` from the speed panel and block 1 reddens; route `picked` back to
/// `set-fps` and block 2's unchanged-speed assert reddens; drop the second-row pills and their
/// mount asserts redden.
#[test]
fn the_speed_panel_greys_mode_limited_stops_and_asks_before_switching() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
    app.set_motion_ui(false);
    app.set_scrub_fps(12.0);
    app.set_loading_open(true);
    hover(&app, 600.0, 300.0);
    // ── (1) GREYING BY GEOMETRY: none in Performance; from the 30 stop at Balanced's 20/s.
    assert_eq!(E::find_by_element_id(&app, "CustomSeg::greyveil").count(), 0, "Turbo greys nothing");
    app.set_mode_limit_fps(20.0);
    hover(&app, 600.0, 300.0);
    let veil = E::find_by_element_id(&app, "CustomSeg::greyveil").next().expect("the mode's veil mounts");
    let thirty = E::find_by_accessible_label(&app, "30").next().expect("the 30 stop");
    let twenty = E::find_by_accessible_label(&app, "20").next().expect("the 20 stop");
    let vx = veil.absolute_position().x;
    assert!(vx > twenty.absolute_position().x + twenty.size().width, "20/s is allowed in Balanced");
    assert!(vx < thirty.absolute_position().x, "30/s and Max are greyed");
    app.set_mode_limit_fps(12.0);
    hover(&app, 600.0, 300.0);
    let vx12 = E::find_by_element_id(&app, "CustomSeg::greyveil").next().unwrap().absolute_position().x;
    assert!(vx12 < vx, "Eco's 12/s greys from the 20 stop");
    // …and it is a different element from the benchmark's frost, which needs a benchmark to mount.
    assert_eq!(E::find_by_element_id(&app, "CustomSeg::greyveil").count(), 1);
    // ── (2) THE ASK: a click on a greyed stop reaches Rust as a REQUEST (`pick-fps`, where
    //        `support::mode_ask` decides), never as a speed. Back at Balanced's 20/s for the click.
    app.set_mode_limit_fps(20.0);
    hover(&app, 600.0, 300.0);
    let asked = std::rc::Rc::new(std::cell::Cell::new(0.0f32));
    let set = std::rc::Rc::new(std::cell::Cell::new(0.0f32));
    {
        let asked = asked.clone();
        app.on_pick_fps(move |f| asked.set(f));
        let set = set.clone();
        app.on_set_fps(move |f| set.set(f));
    }
    let thirty = E::find_by_accessible_label(&app, "30").next().expect("the 30 stop");
    let (tp, ts) = (thirty.absolute_position(), thirty.size());
    click(&app, tp.x + ts.width / 2.0, tp.y + ts.height / 2.0, i_slint_core::items::PointerEventButton::Left);
    assert_eq!(asked.get(), 30.0, "the greyed pick is a request");
    assert_eq!(set.get(), 0.0, "…and nothing committed the speed");
    assert_eq!(app.get_scrub_fps(), 12.0, "the speed is unchanged");
    // The pills mount on the card's second row with Rust-composed labels, one per variant.
    app.set_toast_text("30 photos/s needs Turbo.".into());
    app.set_toast_show(true);
    app.set_toast_mode_yes("Switch to Turbo".into());
    app.set_toast_mode_no("Keep Balanced".into());
    app.set_toast_mode_ask(1);
    hover(&app, 600.0, 300.0);
    assert_eq!(E::find_by_element_id(&app, "MainWindow::modeaskyes").count(), 1);
    assert_eq!(E::find_by_element_id(&app, "MainWindow::modeaskno").count(), 1);
    assert_eq!(E::find_by_element_id(&app, "MainWindow::modeholdyes").count(), 0);
    app.set_toast_mode_yes("Use Balanced until the power source changes".into());
    app.set_toast_mode_no("Keep Eco".into());
    app.set_toast_mode_ask(2);
    hover(&app, 600.0, 300.0);
    let yes = E::find_by_element_id(&app, "MainWindow::modeholdyes").next().expect("the battery variant");
    let no = E::find_by_element_id(&app, "MainWindow::modeholdno").next().unwrap();
    assert!(no.absolute_position().y > yes.absolute_position().y, "the long pill gets its own row");
    assert_eq!(E::find_by_element_id(&app, "MainWindow::modeaskyes").count(), 0);
    let card = E::find_by_element_id(&app, "MainWindow::toastcard").next().expect("the toast card");
    let (cp, cs) = (card.absolute_position(), card.size());
    for e in [&yes, &no] {
        let (p, s) = (e.absolute_position(), e.size());
        assert!(p.x >= cp.x && p.x + s.width <= cp.x + cs.width, "a pill stays on the card");
    }
    app.set_toast_mode_ask(0);
    app.set_loading_open(false);
}

/// 2026-10-26 (round 2a) — plan test 15: **THE LEAF FOLLOWS POWER SAVER IN EFFECT, WHATEVER THE
/// REASON** — chosen, on battery or on Battery saver — and never Balanced. The tick publishes
/// `limits.quiet` (its one publisher is the rule `the_power_saver_leaf_has_one_publisher`,
/// source_rules_tests), which the leaf's `if` reads (its geometry rows are the three
/// `efficiency_leaf_*` tests above).
///
/// FALSIFIER (L28): make `quiet` follow only the chosen mode and the battery row reddens; set it for
/// Balanced and the Balanced row reddens.
#[test]
fn the_leaf_mounts_while_power_saver_is_in_effect_whatever_the_reason() {
    use crate::support::*;
    let dc = PowerSnapshot { source: PowerSource::Dc, saver: false };
    let saver = PowerSnapshot { source: PowerSource::Ac, saver: true };
    let ac = PowerSnapshot { source: PowerSource::Ac, saver: false };
    let leaf = |saved: u8, s: PowerSnapshot| {
        let eff = mode_in_effect(saved, true, s, false, false);
        mode_limits(eff.mode, crate::support::CustomLimits::BALANCED_COPY, None, 18, 30.0, None, None, None).quiet
    };
    assert!(leaf(MODE_POWER_SAVER, ac), "chosen");
    assert!(leaf(MODE_BALANCED, dc), "on battery");
    assert!(leaf(MODE_PERFORMANCE, saver), "on Battery saver");
    assert!(!leaf(MODE_BALANCED, ac), "Balanced has no leaf");
    assert!(!leaf(MODE_PERFORMANCE, ac));
}

/// v0.8.195 FIX TAIL (skeptic B, R1c — CONFIRMED) — **THE BROWSE-SPEED POPUP STOPS CLAIMING A RATE
/// THE POSTURE HAS TAKEN AWAY.**
///
/// That popup's TITLE *is* the number (`PanelHeader { title: root.fps-text }`), its `CustomSeg`'s
/// pill sits on the user's stop, and it already carries a purpose-built affordance for "this stop is
/// not reachable on this machine" (the `limit-frac` device-max veil). With the efficiency posture
/// engaged and a setting above the ceiling, all three of those said **30** while the browse stepped
/// at **20** — which is the v0.8.123 defect ("built from a JPEG benchmark figure and said nothing
/// about lanes that cannot reach it") re-cut on this popup's own title a hundred versions later.
///
/// MOUNT IFF BINDING, both directions. The composer's own table
/// (`the_browse_popup_speaks_only_when_the_posture_is_binding`) decides WHEN the string exists; this
/// row decides that the markup mounts on exactly that and nothing else, so a user at 12 fps — who is
/// not being limited by anything — is never told he is.
///
/// FALSIFIER (L28): drop the `if root.fps-eff-note != ""` gate (render the Text unconditionally) and
/// the empty rows redden with a blank line in the popup; delete the Text and the mounted row reddens.
#[test]
fn the_browse_speed_popup_says_when_the_posture_is_holding_it() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
    app.set_motion_ui(false);
    app.set_loading_open(true);
    hover(&app, 600.0, 300.0);
    let note = "Balanced limits browsing to 20 fps.";
    let seen = |t: &str| i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, t).count();
    let mounted = |id: &str| {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id).count()
    };


    // The popup itself is up, and its subtitle is the anchor this row is measured against.
    assert_eq!(seen("Continuous browsing speed"), 1, "premise: the speed popup is mounted");
    assert_eq!(seen(note), 0, "nothing is said while the composer has nothing to say");
    assert_eq!(mounted("MainWindow::fpsnote"), 0, "…and the line does not MOUNT either (L4)");

    app.set_fps_eff_note(note.into());
    hover(&app, 600.0, 300.0);
    assert_eq!(seen(note), 1, "…and the sentence lands where the NUMBER is, not only in the log");
    assert_eq!(mounted("MainWindow::fpsnote"), 1);

    app.set_fps_eff_note("".into());
    hover(&app, 600.0, 300.0);
    assert_eq!(seen(note), 0, "released (or already under the ceiling) ⇒ it unmounts again");
    assert_eq!(
        mounted("MainWindow::fpsnote"),
        0,
        "UNMOUNTED, not merely blank — an empty Text still owns a row in the layout (L4)"
    );
    app.set_loading_open(false);
}

/// v1.0.0-rc (queue item 33, §2 R3 — OWNER RULING 2.4a) — **THE SETTINGS ROW: ITS LABELS, ITS
/// CAPTION, ITS PLACE, AND THE FIT.**
///
/// Four claims the markup makes and nothing else checked. (a) the three rendered cells ARE
/// `support::InfoView::label()` in index order — the `panels_seg_labels_are_pinned_to_the_cells`
/// idiom, applied to the second half-pinned control in the same card, because an inline array
/// literal deep in the Settings tree is unreachable from Rust and could be reworded apart with
/// every test green. (b) the row is the SECOND row of Floating panels, under the panels seg. (c)
/// the caption says the three things the cells cannot. (d) every label FITS its own cell: `Seg`
/// centres its labels over a clipped track and does NOT elide, so an over-long one is cut off at
/// both ends with nothing on screen to say so (the v0.8.194 finding).
///
/// FALSIFIER (L28): reword one entry of `info-view-seg-opts` — or reorder two — and (a) fails on
/// that index; reword the matching `InfoView::label()` arm and it fails the same way from the
/// other side; move the row above the panels seg and (b) fails; drop the caption's last clause
/// and (c) fails; widen a cell label (try "Everything") and (d) fails with both measurements.
#[test]
fn the_settings_view_row_names_its_three_views() {
    use slint::Model;

    let app = boot();
    // Tall enough for the whole Settings body to mount — the finder skips Flickable-clipped rows
    // (the v0.8.96-audit 1200x9000 precedent).
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    app.set_motion_ui(false);
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0);

    // ── (a) ONE SOURCE FOR THE WORDS.
    let rendered: Vec<String> =
        app.get_info_view_seg_opts().iter().map(|s| s.to_string()).collect();
    let views = [
        crate::support::InfoView::Simple,
        crate::support::InfoView::Standard,
        crate::support::InfoView::Full,
    ];
    let from_rust: Vec<String> = views.iter().map(|v| v.label().to_string()).collect();
    assert_eq!(
        rendered, from_rust,
        "the seg's rendered labels must BE InfoView::label(), in index order — one source, or \
         the control says one thing and the persisted value another"
    );
    assert_eq!(rendered.len(), 3, "three views, three cells");

    // ── (b) THE SECOND ROW OF FLOATING PANELS.
    let el = |id: &str| {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id)
            .next()
            .unwrap_or_else(|| panic!("{id} is mounted"))
    };
    let (panels, view) = (el("MainWindow::infoseg"), el("MainWindow::infoviewseg"));
    let (py, vy) = (panels.absolute_position().y, view.absolute_position().y);
    assert!(vy > py, "the view row renders BELOW the panels row ({vy} vs {py})");
    let card_y =
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, "Floating panels")
            .next()
            .expect("the card's title is mounted")
            .absolute_position()
            .y;
    let linger_y =
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, "Corner controls stay visible")
            .next()
            .expect("the card that follows it")
            .absolute_position()
            .y;
    assert!(
        vy > card_y && vy < linger_y,
        "…and INSIDE the Floating panels card (title {card_y}, row {vy}, next card {linger_y})"
    );
    let seen = |t: &str| {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, t).count()
    };
    assert_eq!(seen("Info panel view"), 1, "the row label names the axis the control sets");

    // ── (c) THE CAPTION, which carries what the three words cannot.
    let caption = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "Text")
        .filter_map(|e| e.accessible_label())
        .map(|s| s.to_string())
        .find(|s| s.starts_with("A launch default for folders you have not arranged"))
        .expect("the view row's caption is rendered");
    assert!(
        caption.contains("keeps its own"),
        "the caption must say a folder you have already read in another view keeps it: {caption:?}"
    );
    assert!(
        caption.contains("only this row changes the default"),
        "…and that nothing else moves the default — the ruling, in one clause: {caption:?}"
    );

    // ── (d) EVERY LABEL FITS ITS OWN CELL (the effseg shape: an OVERLAP test, because a label
    //       wider than its cell gets a NEGATIVE centring offset and would stop being FOUND
    //       inside the track — "no such element" is a worse message about a different thing).
    let (sp, ss) = (view.absolute_position(), view.size());
    let inside = |e: &i_slint_backend_testing::ElementHandle| {
        let p = e.absolute_position();
        let w = e.size().width;
        w > 1.0 && p.x < sp.x + ss.width && p.x + w > sp.x && p.y >= sp.y && p.y < sp.y + ss.height
    };
    let pill = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "Seg::pill")
        .find(inside)
        .expect("the view seg's pill");
    let cell = pill.size().width;
    assert!(cell > 1.0, "premise: the control has real geometry ({cell}px)");
    for opt in &rendered {
        let label = i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, opt)
            .find(inside)
            .unwrap_or_else(|| panic!("the \"{opt}\" segment label inside the control"));
        assert!(
            label.size().width <= cell,
            "\"{opt}\" measures {:.2}px in a {cell:.2}px cell — Seg clips (no elide), so the \
             overflow would be cut off both ends with nothing on screen to say so",
            label.size().width
        );
    }
    app.set_settings_open(false);
}

// Falsifier: omit the toggle callback or persisted field. A real pointer click must
// change both permission and the Settings record on Windows and Mac layouts.
#[test]
fn diagnostic_logging_toggle_is_live_and_persisted_on_both_layouts() {
    use i_slint_backend_testing::ElementHandle as E;
    for mac in [false, true] {
        let app = boot();
        app.window().set_size(slint::LogicalSize::new(1200., 9000.));
        app.set_native_window_controls(mac);
        app.set_motion_ui(false);
        app.set_settings_open(true);
        let permission = std::rc::Rc::new(crate::diagnostic_log::LogGate::new());
        let gate = permission.clone();
        app.on_diagnostic_logging_toggled(move |enabled| { gate.set_enabled(enabled, || {}); });
        hover(&app, 600., 300.);
        assert!(!app.get_diagnostic_logging());
        for enabled in [true, false] {
            let row = E::find_by_element_id(&app, "MainWindow::diagnosticlog").next().expect("visible Developer toggle");
            let p = row.absolute_position(); let size = row.size();
            click(&app, p.x + size.width / 2., p.y + size.height / 2., i_slint_core::items::PointerEventButton::Left);
            assert_eq!(app.get_diagnostic_logging(), enabled);
            assert_eq!(permission.enabled(), enabled, "the live callback reached the logging gate");
            let settings = crate::support::build_settings(&app, true, true, &std::collections::HashMap::new(),
                "", "", &[], &[], "name.asc", &[], &[], &std::collections::BTreeMap::new(),
                false, crate::support::INFO_VIEW_STANDARD);
            assert_eq!(settings.diagnostic_logging, enabled, "the saved snapshot follows the control");
        }
    }
}

// Falsifier: restore Settings x/y=3px, or speed x=44px/y=3px. At fractional
// desktop scales the cached panel layer then resamples all its otherwise sharp text.
#[test]
fn refinement_settings_and_speed_layers_land_on_device_pixels() {
    let app = boot_titlebar();
    app.set_motion_ui(false);
    for (name, width) in [("Settings", 360.0), ("Speed", 440.0)] {
        app.set_settings_open(name == "Settings");
        app.set_loading_open(name == "Speed");
        for sf in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
            app.set_win_sf(sf);
            for hosted in [false, true] {
                app.set_mac_experiment_host(hosted);
                app.set_native_toolbar_inset(if hosted { 38.0 } else { 0.0 });
                hover(&app, 800., 500.);
                let panel = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "GlassPanel")
                    .find(|e| (e.size().width - width).abs() < 0.1)
                    .unwrap_or_else(|| panic!("the actual {name} panel"));
                let p = panel.absolute_position();
                for (axis, v) in [("x", p.x), ("y", p.y)] {
                    assert!((v * sf - (v * sf).round()).abs() < 0.002,
                        "{name} {axis}={v} at scale {sf}, hosted={hosted}: fractional layer origin");
                }
            }
        }
    }
}

// Falsifiers: default On; drop the saved getter/callback; apply the preference before
// the registry operation succeeds. Exercise the real UI and preference callback.
#[test]
fn distinct_raw_icons_default_off_toggle_save_and_failure() {
    use i_slint_backend_testing::ElementHandle as E;
    let old: crate::support::Settings = serde_json::from_str("{}").unwrap();
    assert!(!old.distinct_raw_icons);
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200., 9000.));
    app.set_motion_ui(false);
    app.set_settings_open(true);
    app.set_file_assoc_visible(true);
    app.set_assoc_mac_mode(false);
    let calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let fail = std::rc::Rc::new(std::cell::Cell::new(false));
    let (record, failure) = (calls.clone(), fail.clone());
    crate::file_icons::wire_preference(&app, move |value| {
        record.borrow_mut().push(value);
        if failure.get() && value { Err(std::io::Error::other("fixture denied")) } else { Ok(()) }
    });
    hover(&app, 600., 300.);
    assert!(!app.get_distinct_raw_icons());
    for enabled in [true, false] {
        let row = E::find_by_element_id(&app, "MainWindow::raw-icon-option").next().expect("Windows file icon preference");
        let p = row.absolute_position(); let size = row.size();
        click(&app, p.x + size.width / 2., p.y + size.height / 2., i_slint_core::items::PointerEventButton::Left);
        assert_eq!(app.get_distinct_raw_icons(), enabled);
        let saved = crate::support::build_settings(&app, true, true, &std::collections::HashMap::new(),
            "", "", &[], &[], "name.asc", &[], &[], &std::collections::BTreeMap::new(),
            false, crate::support::INFO_VIEW_STANDARD);
        let loaded: crate::support::Settings = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(loaded.distinct_raw_icons, enabled);
    }
    assert_eq!(*calls.borrow(), [true, false]);
    fail.set(true);
    app.invoke_distinct_raw_icons_toggled();
    assert!(!app.get_distinct_raw_icons());
    assert!(app.get_assoc_status().contains("fixture denied"));
    assert_eq!(*calls.borrow(), [true, false, true, false]);
    app.set_assoc_mac_mode(true);
    hover(&app, 600., 300.);
    assert!(E::find_by_element_id(&app, "MainWindow::raw-icon-option").next().is_none(), "Windows-only option is unmounted on Mac");
}

// Falsifier: always append plural seconds at the one-second stop.
#[test]
fn release_review_corner_caption_is_singular_at_one_second() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200., 9000.));
    app.set_settings_open(true);
    app.set_reveal_linger_sec(1);
    hover(&app, 700., 400.);
    let labels: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "Text")
            .filter_map(|e| e.accessible_label())
            .map(|s| s.to_string())
            .collect();
    assert!(labels
        .iter()
        .any(|s| s.starts_with("Keep corner controls visible for 1 second after")));
    assert!(!labels.iter().any(|s| s.contains("1 seconds")));
    // (Queue entry 6 removed the "While the folder is loading" group and its caption, which this row
    // also placed above the wheel setting; `settings_input_part_starts_with_the_wheel_setting` has
    // the INPUT part's layout now.)
}

/// Queue entry 6 (owner, 2 November 2026: "always allow and remove the setting"): the Settings page's
/// INPUT part without its first group. The heading is followed straight by "Mouse wheel changes photo",
/// at the same distance as DISPLAY's heading from its first row ("Auto-orient (EXIF)"), so no empty
/// space or empty heading is left where the group stood; the rest follows in its order; no
/// "While the folder is loading" anywhere on the page. The window is tall enough that the whole body
/// mounts (the rig's element finder skips what a `Flickable` clips).
///
/// FALSIFIER (L28): put an empty `SettingsGroup { }` back under the INPUT heading (the gap differs);
/// put the group back (its title is found).
#[test]
fn settings_input_part_starts_with_the_wheel_setting() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200., 9000.));
    app.set_motion_ui(false);
    app.set_settings_open(true);
    hover(&app, 700., 400.);
    let top = |label: &str| {
        let e = E::find_by_element_type_name(&app, "Text")
            .find(|e| e.accessible_label().is_some_and(|s| s == label))
            .unwrap_or_else(|| panic!("{label} is on the page"));
        e.absolute_position().y
    };
    let bottom = |id: &str| { let e = one(&app, id); e.absolute_position().y + e.size().height };
    let input = bottom("MainWindow::input-cap");
    let rows = ["Mouse wheel changes photo", "Press current rating again to clear", "Never browse onto a blank photo",
        "Resume position memory", "Remember sorting and panel layout"];
    let ys: Vec<f32> = rows.iter().map(|r| top(r)).collect();
    assert!(ys.windows(2).all(|w| w[0] < w[1]), "the INPUT rows keep their order: {ys:?}");
    assert!(ys[4] < one(&app, "MainWindow::copy-cap").absolute_position().y, "…all above COPY SHORTCUT");
    let display = bottom("MainWindow::disp-cap");
    let (gap_input, gap_display) = (ys[0] - input, top("Auto-orient (EXIF)") - display);
    assert!((gap_input - gap_display).abs() < 0.5,
        "INPUT's first row sits where DISPLAY's does under its heading ({gap_input} vs {gap_display})");
    for gone in ["While the folder is loading", "View only", "Allow photo edits",
        "Applies when you open a single photo and the rest of its folder is still loading."] {
        assert!(E::find_by_element_type_name(&app, "Text").all(|e| e.accessible_label().is_none_or(|s| s != gone)),
            "{gone:?} is gone from the page");
    }
}

// Settings reuses the existing bar without taking width from controls. Removing its mount
// fails the first geometry lookup; disconnecting seek fails the footer/top assertions.
#[test]
fn settings_scroll_bar_fits_padding_and_seeks_the_body() {
    use i_slint_backend_testing::ElementHandle as E;
    use i_slint_core::items::PointerEventButton::Left;
    let app = boot();
    app.set_motion_ui(false);
    app.set_welcome_open(false);
    app.set_grid_open(false);
    app.set_sel_open(false);
    app.set_settings_open(true);
    let element = |id: &str| E::find_by_element_id(&app, id).next().unwrap_or_else(|| panic!("{id}"));
    for (width, height, sf) in [(960., 1080., 1.), (768., 864., 1.25), (640., 720., 1.5)] {
        app.window().set_size(slint::LogicalSize::new(width, height));
        app.set_win_sf(sf);
        for inset in [0., 38.25] {
            app.set_mac_experiment_host(inset > 0.);
            app.set_native_toolbar_inset(inset);
            hover(&app, width - 20., 400.);
            let panel = element("MainWindow::setbox");
            let flick = element("MainWindow::setflick");
            let band = element("MiniVBar::barta"); // zero-offset child: actual hit band
            let (pp, ps) = (panel.absolute_position(), panel.size());
            let (fp, fs) = (flick.absolute_position(), flick.size());
            let (bp, bs) = (band.absolute_position(), band.size());
            assert!((ps.width - 360.).abs() < 0.01 && (fs.width - 320.).abs() < 0.01,
                "Settings and controls retain their existing widths");
            assert!((bs.width - 8.).abs() < 0.01);
            assert!(bp.x - (fp.x + fs.width) >= 5., "bar must not overlap controls");
            assert!(pp.x + ps.width - (bp.x + bs.width) >= 5., "bar fits existing right padding");
            assert!((bp.y - fp.y).abs() <= 1. / sf && (bs.height - fs.height).abs() <= 1. / sf);
            for edge in [bp.x, bp.y, bp.y + bs.height] {
                assert!((edge * sf - (edge * sf).round()).abs() < 0.002,
                    "bar edge {edge} must be on device pixels at {sf}, inset {inset}");
            }
        }
    }
    app.window().set_size(slint::LogicalSize::new(960., 720.));
    app.set_win_sf(1.);
    app.set_mac_experiment_host(false);
    app.set_native_toolbar_inset(0.);
    hover(&app, 800., 400.);
    let flick = element("MainWindow::setflick");
    let body = element("MainWindow::body");
    let band = element("MiniVBar::barta");
    let thumb = element("MiniVBar::thumb");
    let (fp, fs) = (flick.absolute_position(), flick.size());
    let (bp, bs) = (band.absolute_position(), band.size());
    let start = body.absolute_position().y;
    let initial_thumb = thumb.absolute_position().y;
    assert!(body.size().height > fs.height + 100., "fixture genuinely scrolls");
    let settle = || {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(200));
        hover(&app, 800., 400.);
    };
    wheel(&app, fp.x + fs.width / 2., fp.y + 80., -120.);
    settle();
    assert!(body.absolute_position().y < start - 1., "wheel still scrolls Settings");
    assert!(thumb.absolute_position().y > initial_thumb, "thumb follows wheel scrolling");
    let x = bp.x + bs.width / 2.;
    drag(&app, &[(x, bp.y + bs.height / 2.), (x, bp.y + bs.height - 1.)]);
    settle();
    assert!((body.absolute_position().y + body.size().height - fp.y - fs.height).abs() < 1.,
        "dragging down reaches the real end of the scroll body");
    // The footer's actual button centre must remain in the viewport and reachable.
    let footer = element("MainWindow::about-version-hit");
    let footer_centre = footer.absolute_position().y + footer.size().height / 2.;
    assert!(footer_centre >= fp.y && footer_centre <= fp.y + fs.height,
        "dragging down reaches footer: footer={:?}/{:?}, viewport={fp:?}/{fs:?}, body={:?}/{:?}, band={bp:?}/{bs:?}, thumb={:?}/{:?}",
        footer.absolute_position(), footer.size(), body.absolute_position(), body.size(),
        thumb.absolute_position(), thumb.size());
    assert!(app.get_settings_open() && !app.get_welcome_open(), "bar clicks stay in Settings");
    click(&app, x, bp.y + 1., Left);
    settle();
    assert!((body.absolute_position().y - start).abs() < 1., "top click returns to the first section");
    app.window().set_size(slint::LogicalSize::new(1200., 9000.));
    settle();
    assert!(body.size().height < flick.size().height, "tall fixture fits the complete body");
    assert_eq!(E::find_by_element_type_name(&app, "MiniVBar").count(), 0,
        "no bar when Settings needs no scrolling");
}

/// A caption's row in the open list (the label inside the list's rect, not the body's caption).
fn sj_row(app: &ui::MainWindow, t: &str) -> SjRect {
    let (lx, ly, lw, lh) = sj_list(app).expect("the list is open");
    let e = i_slint_backend_testing::ElementHandle::find_by_accessible_label(app, t)
        .find(|e| {
            let p = e.absolute_position();
            e.size().width > 1. && p.x >= lx && p.x < lx + lw && p.y >= ly && p.y < ly + lh
        })
        .unwrap_or_else(|| panic!("{t} in the list"));
    (e.absolute_position().x, e.absolute_position().y, e.size().width, e.size().height)
}

/// Where the open list's top lies (window logical px, scale 1) for a pointer at `py` beside a band at `by`, `bh`: its
/// middle at the pointer, inside the track's insets (`jl-top`, `jl-bot`), top-aligned when it does not fit.
fn sj_place(by: f32, bh: f32, lh: f32, py: f32) -> f32 {
    let (top, bot) = (by + 8., by + bh - 8.);
    if lh >= bot - top { top } else { (py - lh / 2.).clamp(top, bot - lh).round() }
}

/// 16 November 2026 (the owner, on the second test build: "the jump menu, if shorter than the full height, should
/// appear near where the mouse pointer is not always stick on the top (slightly move it up/down but never out of the
/// full height range so when mouse is at bottom the list should not be clipped)") — **SETTINGS' SECTION LIST OPENS
/// WITH ITS MIDDLE AT THE POINTER'S HEIGHT, MOVED ONLY AS FAR AS KEEPS IT WHOLLY BESIDE THE BAR'S TRACK (8 PX IN AT
/// EITHER END); IT STAYS WHERE IT OPENED WHILE OPEN; A LIST TALLER THAN THE TRACK STAYS TOP-ALIGNED; THE KEEP-OPEN ZONE
/// JOINS THE BAR AND THE LOW LIST; ITS GLASS IS PUSHED AT THE NEW PLACE.**
///
/// FALSIFIER (run): `jl-ly: self.jl-bt + 8px` again (the old top alignment): "the pointer at the bottom".
#[test]
fn the_section_list_opens_at_the_pointers_height_inside_the_track() {
    let (app, (bx, by, bw, bh), (px, _py, pw, _ph)) = sj_settings();
    let open_at = |y: f32| {
        sj_rest(&app, 800., 400., 400);
        assert!(sj_list(&app).is_none(), "closed first");
        sj_rest(&app, bx - 9., y, 210);
        sj_list(&app).expect("open")
    };
    for (y, what) in [(by + 2., "the pointer at the top"), (by + bh / 2., "the pointer in the middle"), (by + bh - 2., "the pointer at the bottom")] {
        let (_, ly, _, lh) = open_at(y);
        assert!((ly - sj_place(by, bh, lh, y)).abs() < 0.5, "{what}: the list at {ly} (expected {})", sj_place(by, bh, lh, y));
        assert!(ly >= by + 8. - 0.5 && ly + lh <= by + bh - 8. + 0.5, "{what}: wholly beside the track ({ly}, {lh})");
        if y > by + bh / 2. + 1. {
            assert!((ly + lh - (by + bh - 8.)).abs() < 0.5, "{what}: its bottom 8 px above the track's end");
        }
    }
    // Open low: it does not move as the pointer travels along the bar and into the list, and the pointer crossing
    // from the bar to a row never closes it (the keep-open zone follows the list).
    let (lx, ly, lw, lh) = open_at(by + bh - 2.);
    for (x, y) in [(bx - 9., by + bh / 2.), (bx + bw / 2., by + 10.), (px + pw + 4., ly + lh / 2.), (lx + lw / 2., ly + 20.)] {
        sj_rest(&app, x, y, 60);
        let (_, ly2, _, _) = sj_list(&app).expect("still open");
        assert!((ly2 - ly).abs() < 0.01, "it stays where it opened ({ly2} vs {ly}) with the pointer at ({x}, {y})");
    }
    // Its glass's rectangle is the list's new place.
    let g = crate::glass_registry::report(&app, crate::glass_registry::GlassId::Sections).rect;
    assert!((g.y - ly).abs() < 0.01 && (g.h - lh).abs() < 0.01, "the glass is pushed at the list's place: {g:?}");
    // Closed and opened again higher: at the new place.
    let (_, ly3, _, lh3) = open_at(by + bh / 2.);
    assert!((ly3 - sj_place(by, bh, lh3, by + bh / 2.)).abs() < 0.5 && (ly3 - ly).abs() > 1., "a new rest, a new place");
    // A window so short the list does not fit beside the track: top-aligned, as before.
    app.window().set_size(slint::LogicalSize::new(960., 330.));
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(300));
    sj_rest(&app, 800., 200., 400);
    use i_slint_backend_testing::ElementHandle as E;
    let band = E::find_by_element_id(&app, "MiniVBar::barta").next().expect("the bar");
    let (by, bh) = (band.absolute_position().y, band.size().height);
    let (_, ly, _, lh) = open_at(by + bh - 2.);
    assert!(lh >= bh - 16., "the short window's track is shorter than the list ({lh} vs {bh})");
    assert!((ly - (by + 8.)).abs() < 0.5, "a list that does not fit stays top-aligned ({ly} vs {})", by + 8.);
}

const SJ_SECTIONS: [&str; 12] = ["LANGUAGE", "INPUT", "COPY SHORTCUT", "PERFORMANCE", "DISPLAY", "REVIEW", "LIBRARY",
    "COLOUR", "FILE ASSOCIATIONS", "DEVELOPER", "CONTROLS", "BASIC SHORTCUTS"];

/// 2026-10-29 (owner, testing 1.1.0-rc.1, after mockups: variant A; "make sure the hover detection
/// box is big enough so it is easy to reach rather than dropping when the cursor is in the gap
/// between the slider and the panel"; "standard reveal and disappear animations/timings similar to
/// the review panel image hover"; testing rc.2: "reduce the hover jump menu's trigger delay", 200 ms
/// for both lists) — **THE SETTINGS SECTION LIST OPENS AFTER A 200 MS REST WITHIN 10 PX
/// OF EITHER SIDE OF THE SCROLL BAR, 8 PX RIGHT OF THE PANEL BESIDE THE BAR'S TRACK (AT THE POINTER'S HEIGHT SINCE 16 NOVEMBER), WITH THE
/// TWELVE SECTIONS IN ORDER; IT STAYS OPEN ACROSS THE GAP, OVER THE LIST AND ITS MARGIN, AND CLOSES
/// 120 MS AFTER THE POINTER LEAVES.**
///
/// FALSIFIER (L28), ALL RUN: shorten the reach (`self.jl-bx - 10px` to `- 2px`) and the 210 ms row
/// reddens; drop the rest (200 ms to 0) and the 120 ms row reddens; drop the list's rect from the
/// zone and the list row reddens; drop the linger (120 ms to 0) and the 100 ms row reddens.
#[test]
fn the_section_list_opens_by_the_bar_after_a_rest_and_stays_across_the_gap() {
    let (app, (bx, by, bw, bh), (px, _py, pw, _ph)) = sj_settings();
    let open = || sj_list(&app).is_some();
    let mid = by + bh / 2.;
    // A pass that does not rest does not open it.
    sj_rest(&app, bx - 9., mid, 120);
    assert!(!open(), "120 ms by the bar: not yet");
    sj_rest(&app, 800., 400., 400);
    assert!(!open(), "left before 200 ms: it never opens");
    // A rest 9 px left of the band (over the panel, beside its controls) opens it at 200 ms.
    sj_rest(&app, bx - 9., mid, 190);
    assert!(!open(), "190 ms: not yet");
    sj_rest(&app, bx - 9., mid, 20);
    let (lx, ly, lw, lh) = sj_list(&app).expect("210 ms: open");
    assert!((lx - (px + pw + 8.)).abs() < 0.5, "8 px right of the panel ({lx} vs {})", px + pw + 8.);
    // 16 November 2026: its middle at the pointer's height, inside the track (`sj_place`).
    assert!((ly - sj_place(by, bh, lh, mid)).abs() < 0.5, "at the pointer's height, inside the track ({ly} vs {})", sj_place(by, bh, lh, mid));
    assert!((lh - (18. + 12. * 27. - 3.)).abs() < 0.5, "twelve 24 px rows, 3 px apart ({lh})");
    let rows: Vec<SjRect> = SJ_SECTIONS.iter().map(|t| sj_row(&app, t)).collect();
    assert!(rows.windows(2).all(|p| (p[1].1 - p[0].1 - 27.).abs() < 0.5), "in Settings' order: {rows:?}");
    assert!(rows.iter().all(|r| r.0 >= lx + 9. && r.0 + r.2 <= lx + lw - 9.), "every caption inside its cell");
    // The other side of the band, across the gap, over the list and its margin: it stays open.
    for (x, y, what) in [
        (bx + bw + 9., mid, "9 px right of the band"),
        (px + pw + 4., ly + 40., "the gap"),
        (lx + lw / 2., ly + lh / 2., "the list"),
        (lx + lw + 10., ly + lh + 10., "the margin"),
    ] {
        sj_rest(&app, x, y, 500);
        assert!(open(), "{what}: still open");
    }
    // Leaving: still there at 100 ms, gone at 130 ms.
    sj_rest(&app, 800., 400., 100);
    assert!(open(), "100 ms after leaving: still open");
    sj_rest(&app, 800., 400., 30);
    assert!(!open(), "130 ms after leaving: closed");
    // Closed, the list's place is no longer a zone: resting there does not reopen it.
    sj_rest(&app, lx + lw / 2., ly + lh / 2., 500);
    assert!(!open(), "the closed list's place does not reopen it");
    // Coming back within 120 ms keeps it open.
    sj_rest(&app, bx - 9., mid, 340);
    assert!(open(), "reopened");
    sj_rest(&app, 800., 400., 100);
    sj_rest(&app, lx + lw / 2., ly + lh / 2., 500);
    assert!(open(), "back within 120 ms: it never closed");
}

/// 2026-10-29 (owner: "dragging the sections in that small panel should also jump through the
/// respective sections"; "the last element "basic shortcuts" cannot be correctly turned to selected
/// state - make sure it does not happen in the real app"; solid blue for the current section) —
/// **A CLICK ON THE SECTION LIST PUTS THAT SECTION'S CAPTION WHERE LANGUAGE'S SITS AT REST; A DRAG
/// JUMPS SECTION BY SECTION, KEEPS THE LIST OPEN WHEREVER THE POINTER GOES, AND PAST THE END LANDS ON
/// THE LAST; THE ACCENT PILL MARKS THE CURRENT SECTION: THE JUMPED-TO ONE UNTIL THE USER SCROLLS, THE
/// LAST AT THE BOTTOM OF THE SCROLL, ELSE THE LAST CAPTION AT OR ABOVE THE TOP. WITHOUT FILE
/// ASSOCIATIONS THE LIST HAS ELEVEN ROWS AND STILL JUMPS TO THE RIGHT SECTIONS.**
///
/// FALSIFIER (L28), ALL RUN: drop the bottom rule and the wheel-to-the-end row reddens; drop the
/// jumped rule and the CONTROLS row reddens; drop `held` from the latch and the dragged-away row
/// reddens; map keys to rows without skipping k = 7 and the eleven-row DEVELOPER row reddens.
#[test]
fn a_section_list_click_or_drag_jumps_and_marks_the_current_section_to_the_last() {
    use i_slint_backend_testing::ElementHandle as E;
    use i_slint_core::items::PointerEventButton::Left;
    let (app, (bx, by, _bw, bh), (px, _py, pw, _ph)) = sj_settings();
    let flick = E::find_by_element_id(&app, "MainWindow::setflick").next().unwrap();
    let body = E::find_by_element_id(&app, "MainWindow::body").next().unwrap();
    let body_y = || body.absolute_position().y;
    // A body caption's place in the body. The rig's search skips what a clip hides, so the places
    // are read on a window tall enough to show the whole body (the body's width, and so its layout,
    // does not depend on the window's height), then the window goes back to scrolling.
    let cap = |t: &str| {
        E::find_by_accessible_label(&app, t)
            .find(|e| e.absolute_position().x < px + pw && e.size().width > 1.)
            .map(|e| e.absolute_position().y)
            .unwrap_or_else(|| panic!("the body's {t}"))
            - body_y()
    };
    app.window().set_size(slint::LogicalSize::new(960., 9000.));
    hover(&app, 800., 400.);
    let offs: Vec<f32> = SJ_SECTIONS.iter().map(|t| cap(t)).collect();
    app.window().set_size(slint::LogicalSize::new(960., 720.));
    hover(&app, 800., 400.);
    sj_rest(&app, bx - 9., by + bh / 2., 340);
    let (lx, ly, lw, lh) = sj_list(&app).expect("open");
    let (lcx, lcy) = (lx + lw / 2., ly + lh / 2.);
    let (fy, fh, bodyh) = (flick.absolute_position().y, flick.size().height, body.size().height);
    let jumped_to = |k: usize| fy - (offs[k] - offs[0]).clamp(0., bodyh - fh);
    let pill_on = |t: &str| {
        let p = E::find_by_element_id(&app, "SectionJump::pill").next().expect("the pill");
        let (cy, r) = (p.absolute_position().y + p.size().height / 2., sj_row(&app, t));
        cy > r.1 && cy < r.1 + r.3
    };
    assert!(pill_on("LANGUAGE"), "at the top: LANGUAGE");
    // A click: DISPLAY's caption goes where LANGUAGE's sat.
    let r = sj_row(&app, "DISPLAY");
    click(&app, r.0 + r.2 / 2., r.1 + r.3 / 2., Left);
    sj_rest(&app, lcx, lcy, 200);
    assert!((body_y() - jumped_to(4)).abs() < 0.5, "DISPLAY at the top ({} vs {})", body_y(), jumped_to(4));
    assert!(pill_on("DISPLAY"), "the pill on DISPLAY");
    // A drag from REVIEW down the list: each section it crosses is jumped to, in order.
    let centres: Vec<(f32, f32)> = SJ_SECTIONS[5..].iter().map(|t| { let r = sj_row(&app, t); (lcx, r.1 + r.3 / 2.) }).collect();
    let mut pts = centres.clone();
    pts.push((lcx, ly + lh + 30.)); // past the end
    pts.push((900., 600.));         // and far away, still pressed
    let mut seen = Vec::new();
    drag_probed(&app, &pts, |i| {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(200));
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        seen.push((i, body_y(), sj_list(&app).is_some()));
    });
    for &(i, y, open) in &seen {
        let k = (5 + i).min(11);
        assert!((y - jumped_to(k)).abs() < 0.5, "drag step {i}: {} ({y} vs {})", SJ_SECTIONS[k], jumped_to(k));
        assert!(open, "drag step {i}: the list stays open while it is dragged, wherever the pointer is");
    }
    assert!((body_y() + bodyh - fy - fh).abs() < 0.5, "past the end: the bottom of the scroll");
    sj_rest(&app, lcx, lcy, 200);
    assert!(pill_on("BASIC SHORTCUTS"), "and BASIC SHORTCUTS is current");
    // CONTROLS cannot reach the top this near the end, yet once jumped to it is the current one.
    assert!(offs[10] - offs[0] > bodyh - fh + 1., "precondition: CONTROLS sits within the last screen: {offs:?}, body {bodyh}, viewport {fh}");
    let r = sj_row(&app, "CONTROLS");
    click(&app, r.0 + r.2 / 2., r.1 + r.3 / 2., Left);
    sj_rest(&app, lcx, lcy, 200);
    assert!(pill_on("CONTROLS"), "jumped to CONTROLS: CONTROLS, not the bottom's BASIC SHORTCUTS");
    // The user scrolls (the wheel over the list): the scroll position decides again.
    for _ in 0..4 {
        wheel(&app, lcx, lcy, 120.);
    }
    sj_rest(&app, lcx, lcy, 200);
    let top = fy - body_y();
    let k = (0..12).rev().find(|&k| offs[k] - offs[0] <= top + 0.5).unwrap();
    assert!(body_y() + bodyh > fy + fh + 1., "precondition: off the bottom");
    assert!(pill_on(SJ_SECTIONS[k]), "after the wheel: {} (the last caption at or above the top)", SJ_SECTIONS[k]);
    for _ in 0..40 {
        wheel(&app, lcx, lcy, -120.);
    }
    sj_rest(&app, lcx, lcy, 200);
    assert!(pill_on("BASIC SHORTCUTS"), "the wheel to the end: BASIC SHORTCUTS, with no jump");
    // Where the platform hides FILE ASSOCIATIONS: eleven rows, and DEVELOPER still jumps to DEVELOPER.
    app.set_file_assoc_visible(false);
    sj_rest(&app, lcx, lcy, 200);
    assert!(E::find_by_accessible_label(&app, "FILE ASSOCIATIONS").next().is_none());
    let (_, _, _, lh10) = sj_list(&app).expect("still open");
    assert!((lh10 - (18. + 11. * 27. - 3.)).abs() < 0.5, "eleven rows ({lh10})");
    let r = sj_row(&app, "DEVELOPER");
    click(&app, r.0 + r.2 / 2., r.1 + r.3 / 2., Left);
    sj_rest(&app, lcx, lcy, 200);
    assert!((cap("DEVELOPER") + body_y() - fy - offs[0]).abs() < 0.5, "DEVELOPER at the top, not CONTROLS");
    assert!(pill_on("DEVELOPER"));
}

/// 2026-10-29 (owner, from a mockup bug: "scrolling mouse wheel when the hover panel is active is
/// blocked (the settings page/panel is not moving) - make sure it does not happen in the actual
/// app") — **THE WHEEL SCROLLS SETTINGS OVER THE SCROLL BAR, THE GAP AND THE OPEN LIST, KEEPING THE
/// LIST OPEN, AND OVER THE PANEL'S HEADER; OVER THE PHOTO AWAY FROM SETTINGS IT STILL MOVES NOTHING.**
///
/// FALSIFIER (L28), ALL RUN: drop the open zone from `jl-wheels` and the margin row reddens; drop
/// `jl-panel` and the header row reddens; make `jl-wheels` always true and the photo row reddens.
#[test]
fn the_wheel_scrolls_settings_over_the_bar_the_gap_and_the_open_list() {
    use i_slint_backend_testing::ElementHandle as E;
    let (app, (bx, by, bw, bh), (px, py, pw, _ph)) = sj_settings();
    let body_y = || E::find_by_element_id(&app, "MainWindow::body").next().unwrap().absolute_position().y;
    sj_rest(&app, bx - 9., by + bh / 2., 340);
    let (lx, ly, lw, lh) = sj_list(&app).expect("open");
    for (x, y, what) in [
        (bx + bw / 2., by + bh / 2., "the bar"),
        (px + pw + 4., ly + 40., "the gap"),
        (lx + lw / 2., ly + lh / 2., "the list"),
        (lx + lw + 8., ly + lh / 2., "the margin beside the list"),
    ] {
        hover(&app, x, y);
        let before = body_y();
        wheel(&app, x, y, -120.);
        sj_rest(&app, x, y, 200);
        assert!(body_y() < before - 1., "{what}: the wheel scrolls Settings ({before} to {})", body_y());
        assert!(sj_list(&app).is_some(), "{what}: and the list stays open");
    }
    let before = body_y();
    wheel(&app, px + 100., py + 30., 120.);
    sj_rest(&app, px + 100., py + 30., 200);
    assert!(body_y() > before + 1., "the header: the wheel scrolls Settings ({before} to {})", body_y());
    let before = body_y();
    wheel(&app, 800., 400., -120.);
    sj_rest(&app, 800., 400., 200);
    assert!((body_y() - before).abs() < 0.5, "over the photo: Settings does not move");
}


/// Reported M5 result: a generated 45 MP test measured 36/25 fps but offered no settings.
/// Falsifier: restore the synthetic recommendation refusal or hide its source label; the
/// live/restore card checks fail. Restore the Apply refusal and the Mac action check fails.
#[test]
fn generated_benchmark_offers_labelled_starting_settings() {
    use i_slint_backend_testing::ElementHandle as E;
    let _g = bench_roundtrip_guard();
    for is_mac in [false, true] {
        for restored in [false, true] {
            let app = boot();
            app.set_is_mac(is_mac);
            app.set_empty_state(true);
            app.set_scrub_fps(60.0);
            app.set_quality_super(0);
            if restored {
                let saved = crate::support::Settings {
                    bench_ver: crate::BENCH_SCHEMA_VER,
                    bench_w: 8216,
                    bench_sub_fps: 36,
                    bench_super_fps: 25,
                    bench_fullres_fps: 5,
                    bench_synthetic: true,
                    bench_synth_mp: 45,
                    ..Default::default()
                };
                crate::support::restore_bench_ui(&app, &saved, 3840);
            } else {
                app.set_benchmarked(true);
                app.set_bench_w(8216);
                app.set_bench_sub_fps(36);
                app.set_bench_super_fps(25);
                app.set_bench_fullres_fps(5);
                app.set_bench_synthetic(true);
                crate::support::publish_bench_rec(&app, 36, 25, 8216, 3840);
            }
            assert_eq!(app.get_bench_rec_text().as_str(),
                "Browse at 20 photos/s, sharper preview 4108 px");
            let weak = app.as_weak();
            app.on_apply_bench_rec(move || {
                if let Some(a) = weak.upgrade() { crate::support::apply_bench_rec(&a); }
            });
            // Both actual hosts show the same source label and use the same Apply action.
            for welcome in [true, false] {
                app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
                app.set_welcome_open(welcome);
                app.set_settings_open(!welcome);
                hover(&app, 0.0, 0.0);
                assert_eq!(E::find_by_accessible_label(&app,
                    "Starting settings from generated test images").count(), 1);
                let button = E::find_by_element_id(&app, "BenchRecCard::apply-btn")
                    .next().expect("the card's Apply button");
                assert_ne!(button.accessible_enabled(), Some(false));
                let p = button.absolute_position();
                let sz = button.size();
                click(&app, p.x + sz.width / 2.0, p.y + sz.height / 2.0,
                    i_slint_core::items::PointerEventButton::Left);
                assert_eq!(app.get_scrub_fps(), 20.0);
                assert_eq!(app.get_quality_super(), 1);
                assert!(app.get_bench_rec_applied());
                app.set_scrub_fps(60.0);
                app.set_quality_super(0);
                assert!(!app.get_bench_rec_applied(), "changing a setting re-enables Apply");
            }
        }
    }
}

/// RC3 (owner, 27 December 2026): at Settings → Fast View and at the Welcome, typing 61 over 45 in the benchmark's
/// target-size field and pressing Run benchmark WITHOUT Enter runs at 61. Run first commits what the mounted field
/// shows through the field's own production commit (`browse_limits::wire_custom_fields`: parse, clamp, echo), then
/// runs; Enter still commits on its own; an emptied field gets the committed size back; a draft typed into a field
/// that then unmounted is dropped, and a run with no field on screen keeps its mode and size. The size is read at
/// the run callback, where `on_run_benchmark` reads `bench-target-mp`.
/// FALSIFIER: drop `root.commit-bench-mp-draft()` from either Run button and that surface's block runs at 45.
#[test]
fn rc3_typed_bench_mp_is_committed_by_run_benchmark() {
    use i_slint_backend_testing::ElementHandle as E;
    use i_slint_core::items::PointerEventButton::Left;
    use slint::platform::Key;
    use std::{cell::RefCell, rc::Rc};
    let app = boot();
    app.set_motion_ui(false);
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    crate::browse_limits::wire_custom_fields(&app);
    let runs: Rc<RefCell<Vec<(bool, i32)>>> = Rc::default();
    {
        let (runs, weak) = (runs.clone(), app.as_weak());
        app.on_run_benchmark(move |force_synthetic| {
            let a = weak.upgrade().expect("the window");
            runs.borrow_mut().push((force_synthetic, a.get_bench_target_mp()));
        });
    }
    // What startup restores from a saved 45 (main.rs).
    app.set_bench_target_mp(45);
    app.set_bench_target_mp_text("45".into());
    let settle = |app: &ui::MainWindow| hover(app, 0.0, 0.0);
    // The size field's text input at Settings (`benchmpfield`) or at the Welcome (`welbenchmpfield`), if mounted.
    let fields = |app: &ui::MainWindow, id: &str| -> Vec<E> {
        crate::test_rig::find(app, &format!("MainWindow::{id} / TextField::ti")).into_iter().filter(|t| t.size().width > 1.0).collect()
    };
    let value = |app: &ui::MainWindow, id: &str| -> Option<String> {
        let found = fields(app, id);
        assert!(found.len() <= 1, "{id}: one field at most");
        found.first().and_then(|f| f.accessible_value().map(|v| v.to_string()))
    };
    let retype = |app: &ui::MainWindow, id: &str, from: &str, to: &str| -> E {
        let mut found = fields(app, id);
        assert_eq!(found.len(), 1, "{id} is on screen");
        let f = found.remove(0);
        assert_eq!(f.accessible_value().as_deref(), Some(from), "{id} shows {from:?} before the typing");
        let (p, s) = (f.absolute_position(), f.size());
        click(app, p.x + s.width - 2.0, p.y + s.height / 2.0, Left); // past the digits: the caret at the end
        for _ in 0..from.chars().count() {
            key(app, Key::Backspace);
        }
        for c in to.chars() {
            key(app, c.to_string());
        }
        assert_eq!(f.accessible_value().unwrap_or_default().as_str(), to, "the field shows what was typed");
        f
    };
    let run = |app: &ui::MainWindow| {
        let b: Vec<E> = E::find_by_accessible_label(app, "Run benchmark").filter(|e| e.size().width > 1.0).collect();
        assert_eq!(b.len(), 1, "one Run benchmark button on screen");
        let (p, s) = (b[0].absolute_position(), b[0].size());
        click(app, p.x + s.width / 2.0, p.y + s.height / 2.0, Left);
    };
    let last = |runs: &Rc<RefCell<Vec<(bool, i32)>>>| runs.borrow().last().copied();

    // ── Settings → Fast View, "Benchmark with" on Target size.
    app.set_welcome_open(false);
    app.set_settings_open(true);
    app.set_bench_use_synthetic(true);
    settle(&app);
    const SET: &str = "benchmpfield";
    const WEL: &str = "welbenchmpfield";
    retype(&app, SET, "45", "61");
    assert_eq!(app.get_bench_target_mp(), 45, "premise: no Enter, nothing committed yet");
    run(&app);
    assert_eq!(last(&runs), Some((false, 61)), "Settings: Run runs at the typed 61, on the seg's own mode");
    assert_eq!(app.get_bench_target_mp_text().as_str(), "61");
    assert_eq!(value(&app, SET).as_deref(), Some("61"));
    // Out of range: the existing clamp, and the field shows the size that ran.
    let max = crate::BENCH_MP_MAX.to_string();
    retype(&app, SET, "61", "999");
    run(&app);
    assert_eq!(last(&runs), Some((false, crate::BENCH_MP_MAX)), "the clamp applies before the run");
    assert_eq!(value(&app, SET), Some(max.clone()), "the canonical echo");
    // Emptied: the committed size stays, and the field says it again before the run.
    retype(&app, SET, &max, "");
    run(&app);
    assert_eq!(last(&runs), Some((false, crate::BENCH_MP_MAX)), "an empty field runs the committed size");
    assert_eq!(value(&app, SET), Some(max.clone()), "…and shows it, not an empty field");
    // Enter still commits on its own, with no run.
    let n = runs.borrow().len();
    retype(&app, SET, &max, "52");
    key(&app, Key::Return);
    assert_eq!((app.get_bench_target_mp(), runs.borrow().len()), (52, n), "Enter commits 52 and runs nothing");
    assert_eq!(value(&app, SET).as_deref(), Some("52"));
    // A draft in a field that unmounts is dropped: the folder run keeps its mode and size, and the field comes back
    // showing the committed size.
    retype(&app, SET, "52", "33");
    app.set_bench_use_synthetic(false);
    settle(&app);
    assert_eq!(value(&app, SET), None, "premise: Current folder shows no size field");
    run(&app);
    assert_eq!(last(&runs), Some((false, 52)), "Current folder: the hidden 33 is not committed");
    assert!(!app.get_bench_use_synthetic(), "the seg is untouched");
    app.set_bench_use_synthetic(true);
    settle(&app);
    assert_eq!(value(&app, SET).as_deref(), Some("52"), "the field returns without the old draft");

    // ── The Welcome with no folder open: its inline field and its forced generated run.
    app.set_settings_open(false);
    app.set_welcome_open(true);
    app.set_empty_state(true);
    settle(&app);
    retype(&app, WEL, "52", "61");
    assert_eq!(app.get_bench_target_mp(), 52, "premise: no Enter");
    run(&app);
    assert_eq!(last(&runs), Some((true, 61)), "Welcome: Run runs at the typed 61");
    assert_eq!(value(&app, WEL).as_deref(), Some("61"), "the field shows the size that ran");
    // A folder opens over a typed draft: the field unmounts, and the folder run neither commits it nor changes mode.
    retype(&app, WEL, "61", "70");
    app.set_empty_state(false);
    settle(&app);
    assert_eq!(value(&app, WEL), None, "premise: with a folder open the Welcome shows no size field");
    run(&app);
    assert_eq!(last(&runs), Some((false, 61)), "Welcome with a folder: the hidden 70 is not committed");
}

/// 2026-10-29 (owner, testing 1.1.0-rc.1, after mockups: "go with 11 and 11"; "group the 3
/// background-related items together") — **THE CUSTOM AND IN THE BACKGROUND CARDS: 11 PX BETWEEN THE
/// GROUPS AND UNDER EACH SMALL HEADING, 7 PX BETWEEN THE ROWS OF A GROUP; THE THREE BACKGROUND SETTINGS
/// IN ONE CARD.** Measured box to box at every heading. The GPU memory usage limit and Release over sit
/// in the In the background card under the wait, and mount only while Custom is selected.
///
/// FALSIFIER (L28): set a card's outer spacing, or a group's heading gap, back to 7 px, or a group's
/// rows to 11, and its row reddens; mount the two Custom rows without `if root.mode == 3` and the
/// Balanced row reddens; leave them in the Custom card and the card rows redden.
#[test]
fn the_custom_and_background_cards_keep_11_px_around_headings() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    app.set_motion_ui(false);
    app.set_settings_open(true);
    app.set_mode(3);
    let settle = |app: &ui::MainWindow| {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(500));
        hover(app, 600.0, 300.0);
    };
    settle(&app);
    let span = |e: E| (e.absolute_position().y, e.absolute_position().y + e.size().height);
    let row = |n: &str| span(E::find_by_element_id(&app, &format!("MainWindow::{n}")).next().unwrap_or_else(|| panic!("{n}")));
    let text = |card: &str, t: &str| {
        let (top, bottom) = row(card);
        span(E::find_by_accessible_label(&app, t)
            .find(|e| e.size().width > 1.0 && e.absolute_position().y >= top && e.absolute_position().y < bottom)
            .unwrap_or_else(|| panic!("\"{t}\" in {card}")))
    };
    let gap = |upper: (f32, f32), lower: (f32, f32)| lower.0 - upper.1;
    // The Custom card: (what is above, the heading, the row under it).
    let lead = text("customcard", "The most Falcon prepares; memory limits can lower these.");
    for (above, heading, under) in [
        (lead, "Browsing speed", row("customfpsseg")),
        (row("customfpsseg"), "Previews kept ready", row("cprevahead")),
        (row("cprevbehind"), "Sharp photos kept ready", row("csharpahead")),
        (row("csharpbehind"), "Sharp photos while zoomed", row("czoomahead")),
        (row("czoombehind"), "Thumbnails", row("cthumbseg")),
    ] {
        let h = text("customcard", heading);
        assert!((gap(above, h) - 11.0).abs() < 0.5, "Custom, {heading}: 11 px from the group above ({})", gap(above, h));
        assert!((gap(h, under) - 11.0).abs() < 0.5, "Custom, {heading}: 11 px to its own rows ({})", gap(h, under));
    }
    for (a, b) in [("cprevahead", "cprevbehind"), ("cthumbseg", "cthumbmb"), ("cthumbmb", "cthumbline")] {
        assert!((gap(row(a), row(b)) - 7.0).abs() < 0.5, "Custom: {a} to {b} 7 px ({})", gap(row(a), row(b)));
    }
    // The In the background card: the wait, then Custom's limit and release speed.
    let (custom, bg) = (row("customcard"), row("bgcard"));
    for n in ["ckeepseg", "ckeepline", "creleaseseg"] {
        let r = row(n);
        assert!(r.0 >= bg.0 && r.1 <= bg.1, "{n} is in the In the background card");
        assert!(r.0 >= custom.1, "{n} is no longer in the Custom card");
    }
    let wait = text("bgcard", "Release memory after Falcon has been in the background for");
    assert!((gap(wait, row("bgwaitseg")) - 11.0).abs() < 0.5, "the wait: 11 px to its row ({})", gap(wait, row("bgwaitseg")));
    for (above, heading, under) in [
        (row("bgwaitseg"), "GPU memory usage limit", row("ckeepseg")),
        (row("ckeepline"), "Release over", row("creleaseseg")),
    ] {
        let h = text("bgcard", heading);
        assert!((gap(above, h) - 11.0).abs() < 0.5, "In the background, {heading}: 11 px from the group above ({})", gap(above, h));
        assert!((gap(h, under) - 11.0).abs() < 0.5, "In the background, {heading}: 11 px to its own rows ({})", gap(h, under));
    }
    assert!((gap(row("ckeepseg"), row("ckeepline")) - 7.0).abs() < 0.5, "the limit's line: 7 px under it");
    // Balanced: the wait only.
    app.set_mode(1);
    settle(&app);
    assert_eq!(E::find_by_element_id(&app, "MainWindow::bgwaitseg").count(), 1, "Balanced: the wait");
    for n in ["ckeepseg", "ckeepline", "creleaseseg"] {
        assert_eq!(E::find_by_element_id(&app, &format!("MainWindow::{n}")).count(), 0, "Balanced: no {n}");
    }
    assert_eq!(E::find_by_accessible_label(&app, "GPU memory usage limit").count(), 0);
}

/// 2026-10-27 (round 2b) — plan test 6, the card's half: **THE CUSTOM CARD MOUNTS ONLY WHILE CUSTOM
/// IS SELECTED, EVERY ROW FITS IT IN ENGLISH AND ZH-CN (L5), TEXT CELLS SHARE ONE WIDTH AND NUMBER
/// CELLS ANOTHER (the owner's rule), A STOP WRITES ITS NUMBER, AND EACH LINE NAMES THE CHOICE IN
/// FULL.**
///
/// FALSIFIER (L28): mount the card without `if root.mode == 3` and the Balanced row reddens; drop
/// `wide-last` from the speed row (or `wide-first` from the keep row) and its equal-width row
/// reddens; point a CountRow's `pick` at another property and the click row reddens; swap two of
/// the thumbnail lines and the line rows redden; mount the whole folder's cap row without its
/// `if root.custom-thumbs == 2`, or fix the line's number at 500, and the cap rows redden (owner,
/// 27 October: adjustable, starting at 500 MB, shown only with Whole folder).
#[test]
fn the_custom_card_mounts_only_for_custom_and_its_rows_fit() {
    use i_slint_backend_testing::ElementHandle as E;
    let settle = |app: &ui::MainWindow| {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(500));
        hover(app, 600.0, 300.0);
    };
    for (lang, tr) in [("en", (|s: &str| s.to_string()) as fn(&str) -> String), ("zh-CN", zh)] {
        let app = boot();
        slint::select_bundled_translation(lang).expect("the language is bundled");
        app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
        app.set_motion_ui(false);
        app.set_settings_open(true);
        settle(&app);
        let find = |n: &str| E::find_by_element_id(&app, &format!("MainWindow::{n}")).next();
        // ── (1) MOUNTED ONLY FOR CUSTOM (L4/L49: the `if` is the mount).
        assert_eq!(app.get_mode(), 1);
        assert!(find("customcard").is_none(), "[{lang}] Balanced: no Custom card");
        app.set_mode(3);
        settle(&app);
        let card = find("customcard").unwrap_or_else(|| panic!("[{lang}] Custom: the card"));
        let (cp, cs) = (card.absolute_position(), card.size());
        assert!(find("modenote").is_none(), "precondition: no status line in the way");
        let mode = find("modeseg").expect("the mode Seg");
        assert!(cp.y > mode.absolute_position().y, "[{lang}] under the Mode card");
        // ── (2) EVERY ROW INSIDE THE CARD.
        assert_eq!(app.get_custom_thumbs(), 2, "precondition: Whole folder, so the cap row is mounted");
        let rows = ["customfpsseg", "cprevahead", "cprevbehind", "csharpahead", "csharpbehind", "czoomahead",
            "czoombehind", "cthumbseg", "cthumbmb", "cthumbline"];
        for n in rows {
            let e = find(n).unwrap_or_else(|| panic!("[{lang}] {n}"));
            let (p, s) = (e.absolute_position(), e.size());
            assert!(s.width > 100.0 && p.x >= cp.x && p.x + s.width <= cp.x + cs.width + 0.5, "[{lang}] {n} inside the card");
        }
        // 2026-10-29 (owner): the GPU memory usage limit and Release over are in the In the background
        // card, still mounted only for Custom.
        let bg = find("bgcard").unwrap_or_else(|| panic!("[{lang}] the In the background card"));
        let (bp, bs) = (bg.absolute_position(), bg.size());
        for n in ["ckeepseg", "ckeepline", "creleaseseg"] {
            let e = find(n).unwrap_or_else(|| panic!("[{lang}] {n}"));
            let (p, s) = (e.absolute_position(), e.size());
            assert!(s.width > 100.0 && p.x >= bp.x && p.x + s.width <= bp.x + bs.width + 0.5
                && p.y >= bp.y && p.y + s.height <= bp.y + bs.height + 0.5, "[{lang}] {n} inside the In the background card");
        }
        let inside = |e: &E, n: &str| {
            let r = find(n).unwrap();
            let (rp, rs, p, w) = (r.absolute_position(), r.size(), e.absolute_position(), e.size().width);
            w > 1.0 && p.x >= rp.x - 0.5 && p.x + w <= rp.x + rs.width + 0.5 && p.y >= rp.y - 0.5 && p.y < rp.y + rs.height
        };
        let pill = |n: &str, which: &str| {
            E::find_by_element_id(&app, which).find(|e| inside(e, n)).unwrap_or_else(|| panic!("[{lang}] {n}'s pill")).size().width
        };
        let label = |n: &str, t: &str| {
            E::find_by_accessible_label(&app, t).find(|e| inside(e, n)).map(|e| e.size().width)
        };
        // ── (3) THE SPEED ROW: the typed cell and "Unlimited" one width, 12 / 20 / 30 another.
        let mut w = Vec::new();
        for v in [33, 0, 12, 20, 30] {
            app.set_custom_fps(v);
            settle(&app);
            w.push(pill("customfpsseg", "CustomSeg::cpill"));
        }
        assert!((w[0] - w[1]).abs() < 0.5, "[{lang}] typed and Unlimited share a width: {w:?}");
        assert!((w[2] - w[3]).abs() < 0.5 && (w[3] - w[4]).abs() < 0.5, "[{lang}] the numbers share one: {w:?}");
        assert!(w[2] + 5.0 < w[1], "[{lang}] and it is narrower: {w:?}");
        assert!(label("customfpsseg", &tr("Unlimited")).expect("Unlimited") <= w[1], "[{lang}] Unlimited fits");
        assert!(label("customfpsseg", &tr("Custom")).expect("the typed cell's word") <= w[1], "[{lang}] Custom fits");
        // Until the user picks, the row shows Balanced's own limit: a stop when it is one, else typed.
        app.set_custom_fps(-1);
        app.set_custom_fps_balanced(16);
        settle(&app);
        assert!(label("customfpsseg", "16").is_some(), "[{lang}] Balanced's 16 in the typed cell");
        app.set_custom_fps_balanced(20);
        settle(&app);
        assert!(label("customfpsseg", "16").is_none() && label("customfpsseg", &tr("Custom")).is_some());
        assert!((pill("customfpsseg", "CustomSeg::cpill") - w[3]).abs() < 0.5, "[{lang}] on the 20 stop");
        // ── (4) THE KEEP AND RELEASE ROWS: the text cell wider, the number cells equal; THE THUMBNAIL
        //        ROW: three text cells, equal. Every label inside its cell.
        let seg_widths = |n: &str, set: &dyn Fn(i32), values: &[i32]| -> Vec<f32> {
            values.iter().map(|&v| { set(v); settle(&app); pill(n, "Seg::pill") }).collect()
        };
        let k = seg_widths("ckeepseg", &|v| app.set_custom_bg_keep(v), &[0, 10, 25, 50]);
        assert!((k[1] - k[2]).abs() < 0.5 && (k[2] - k[3]).abs() < 0.5 && k[0] > k[1] + 5.0, "[{lang}] keep {k:?}");
        assert!(label("ckeepseg", &tr("In use")).expect("In use") <= k[0]);
        assert!(label("ckeepseg", "50%").expect("50%") <= k[3]);
        let r = seg_widths("creleaseseg", &|v| app.set_custom_bg_release_s(v), &[0, 10, 30]);
        assert!((r[1] - r[2]).abs() < 0.5 && r[0] > r[1] + 5.0, "[{lang}] release {r:?}");
        assert!(label("creleaseseg", &tr("At once")).expect("At once") <= r[0]);
        assert!(label("creleaseseg", &tr("30 s")).expect("30 s") <= r[2]);
        let th = seg_widths("cthumbseg", &|v| app.set_custom_thumbs(v), &[0, 1, 2]);
        assert!((th[0] - th[1]).abs() < 0.5 && (th[1] - th[2]).abs() < 0.5, "[{lang}] thumbnails {th:?}");
        for (i, opt) in ["On screen", "Nearby", "Whole folder"].iter().enumerate() {
            assert!(label("cthumbseg", &tr(opt)).unwrap_or_else(|| panic!("[{lang}] {opt}")) <= th[i], "[{lang}] {opt} fits");
        }
        // The count rows: the typed cell's word fits it.
        for n in ["cprevahead", "csharpbehind", "czoomahead"] {
            let typed_w = {
                let seg = E::find_by_element_id(&app, "CountRow::seg").find(|e| inside(e, n)).expect("the row's control");
                let _ = seg;
                // A value that is not a stop puts the pill on the typed cell.
                match n {
                    "cprevahead" => app.set_custom_previews_ahead(55),
                    "csharpbehind" => app.set_custom_sharp_behind(7),
                    _ => app.set_custom_zoomed_ahead(30),
                }
                settle(&app);
                pill(n, "CustomSeg::cpill")
            };
            match n {
                "cprevahead" => app.set_custom_previews_ahead(40),
                "csharpbehind" => app.set_custom_sharp_behind(1),
                _ => app.set_custom_zoomed_ahead(8),
            }
            settle(&app);
            assert!(label(n, &tr("Custom")).expect("Custom") <= typed_w, "[{lang}] {n}: Custom fits");
        }
        // THE WHOLE FOLDER'S CAP (owner, 27 October): "Up to [typed | 250 | 500 | 1000 | 2000] MB",
        // starting at 500, the count rows' shape (the typed cell is their wider text cell, the four
        // numbers share one width), the unit after it inside the card, and mounted only while Whole
        // folder is the choice.
        assert_eq!(app.get_custom_thumbs_mb(), 500, "[{lang}] it starts at 500 MB");
        let mb: Vec<f32> = [750, 250, 500, 1000, 2000]
            .iter()
            .map(|&v| { app.set_custom_thumbs_mb(v); settle(&app); pill("cthumbmb", "CustomSeg::cpill") })
            .collect();
        assert!(mb[1..].windows(2).all(|p| (p[0] - p[1]).abs() < 0.5), "[{lang}] the cap's numbers share one width: {mb:?}");
        assert!(mb[0] > mb[1] + 5.0, "[{lang}] and the typed cell is the wider one: {mb:?}");
        assert!(label("cthumbmb", &tr("Custom")).is_some_and(|w| w <= mb[0]), "[{lang}] the typed cell's word fits it");
        for (i, t) in ["250", "500", "1000", "2000"].iter().enumerate() {
            assert!(label("cthumbmb", t).unwrap_or_else(|| panic!("[{lang}] {t}")) <= mb[i + 1], "[{lang}] {t} fits");
        }
        let seg = E::find_by_element_id(&app, "CountRow::seg").find(|e| inside(e, "cthumbmb")).expect("the cap's control");
        let unit = E::find_by_accessible_label(&app, &tr("MB")).find(|e| inside(e, "cthumbmb")).expect("the unit");
        assert!(
            unit.absolute_position().x >= seg.absolute_position().x + seg.size().width
                && unit.absolute_position().x + unit.size().width <= cp.x + cs.width + 0.5,
            "[{lang}] MB after the control, inside the card"
        );
        app.set_custom_thumbs_mb(750);
        settle(&app);
        assert!(label("cthumbmb", "750").is_some(), "[{lang}] a typed 750 shows in the typed cell");
        // The tick and the save read the cap off the card, and the settings apply writes it there.
        assert_eq!(crate::support::custom_limits_of(&app).thumbs_mb, 750, "[{lang}] the card is read");
        crate::support::set_custom_limits_on(&app, crate::support::CustomLimits { thumbs_mb: 1000, ..crate::support::custom_limits_of(&app) });
        assert_eq!(app.get_custom_thumbs_mb(), 1000, "[{lang}] and written");
        app.set_custom_thumbs_mb(500);
        app.set_custom_thumbs(1);
        settle(&app);
        assert!(find("cthumbmb").is_none(), "[{lang}] Nearby: no cap row");
        app.set_custom_thumbs(2);
        settle(&app);
        assert!(find("cthumbmb").is_some(), "[{lang}] Whole folder: the cap row");
        // A typed 0 (no sharp photos ahead) shows in the typed cell, not on the nearest stop.
        app.set_custom_sharp_ahead(0);
        settle(&app);
        assert!(label("csharpahead", "0").is_some(), "[{lang}] a typed 0 is shown");
        app.set_custom_sharp_ahead(3);
        settle(&app);
        // ── (5) A STOP WRITES ITS NUMBER, through the real control.
        let click_label = |n: &str, t: &str| {
            let e = E::find_by_accessible_label(&app, t).find(|e| inside(e, n)).unwrap_or_else(|| panic!("[{lang}] {t} in {n}"));
            let (p, s) = (e.absolute_position(), e.size());
            click(&app, p.x + s.width / 2.0, p.y + s.height / 2.0, i_slint_core::items::PointerEventButton::Left);
            settle(&app);
        };
        click_label("cprevahead", "80");
        assert_eq!(app.get_custom_previews_ahead(), 80, "[{lang}] 80 previews ahead");
        click_label("czoombehind", "4");
        assert_eq!(app.get_custom_zoomed_behind(), 4, "[{lang}] 4 zoomed behind");
        click_label("cthumbmb", "1000");
        assert_eq!(app.get_custom_thumbs_mb(), 1000, "[{lang}] up to 1000 MB");
        assert_eq!(app.get_custom_previews_ahead(), 80, "…and nothing else moved");
        click_label("customfpsseg", &tr("Unlimited"));
        assert_eq!(app.get_custom_fps(), 0, "[{lang}] Unlimited");
        click_label("cthumbseg", &tr("Nearby"));
        assert_eq!(app.get_custom_thumbs(), 1, "[{lang}] Nearby");
        click_label("ckeepseg", "25%");
        assert_eq!(app.get_custom_bg_keep(), 25);
        click_label("creleaseseg", &tr("At once"));
        assert_eq!(app.get_custom_bg_release_s(), 0);
        // ── (6) EACH LINE NAMES THE CHOICE IN FULL, and follows it.
        let line = |n: &str| find(n).unwrap().accessible_label().unwrap().to_string();
        for (v, text) in [
            (0, "Visible only: thumbnails for the photos on screen."),
            (1, "Visible and nearby: also the ones just off screen and around the current photo."),
        ] {
            app.set_custom_thumbs(v);
            settle(&app);
            assert_eq!(line("cthumbline"), tr(text), "[{lang}] thumbnails {v}");
        }
        let whole = "Whole folder: then the rest of the folder while Falcon is idle, up to about {} MB. Cloud-only files are skipped.";
        for mb in [500, 750] {
            app.set_custom_thumbs(2);
            app.set_custom_thumbs_mb(mb);
            settle(&app);
            assert_eq!(line("cthumbline"), tr(whole).replace("{}", &mb.to_string()), "[{lang}] the line names the cap");
        }
        app.set_custom_bg_keep(0);
        settle(&app);
        assert_eq!(line("ckeepline"), tr("Only the photos in use: everything else is released."));
        app.set_custom_bg_keep(25);
        settle(&app);
        assert_eq!(line("ckeepline"), tr("Up to {}% of GPU memory.").replace("{}", "25"));
        for n in ["cthumbline", "ckeepline"] {
            assert!(find(n).unwrap().size().width <= cs.width, "[{lang}] {n} wraps inside the card");
        }
        // Leaving Custom unmounts the card (and keeps its numbers).
        app.set_mode(0);
        settle(&app);
        assert!(find("customcard").is_none(), "[{lang}] Turbo: no card");
        assert_eq!(app.get_custom_previews_ahead(), 80);
        app.set_settings_open(false);
    }
    let _ = slint::select_bundled_translation("en");
}

// ─────────────────────────────────────────────────────────────────────────────────────────────────────
// GLASS TRIAL (12 November 2026, branch `claude/glass-trial`; `src/glass_trial.rs`). The switch and its
// rows in Settings → DEVELOPER, "as today" with the switch off, the panels' glass guard, and the real
// frame step on a real GPU (in a child process, `hw_child`).
// ─────────────────────────────────────────────────────────────────────────────────────────────────────

/// The fold "Customize new glass UI" in DEVELOPER (under "Widen controls to fit text", above the Advanced
/// fold), shown only while the glass is on (brief 4, T5: chosen in DISPLAY, "Look"; a fresh
/// install starts on the new glass since GL18, 14 November 2026, so the row starts here from a saved legacy blur): with it
/// off neither the fold's header nor its card is mounted; with it on the header is, and a click on it mounts
/// the rows, each with the brief's label, steps and starting step, every step fitting its cell; a click
/// on a cell reaches the values and the renderer's parameters through the real callback;
/// choosing legacy blur unmounts the header and the rows.
///
/// FALSIFIER: start `glass-on` true, mount the header or the card without `root.glass-on` in its `if`, drop
/// the `changed(k) => { root.glass-pick(i, k); }` arm, or publish a row's steps out of order, and the
/// matching block fails; lengthen a step past its cell (try "Wide, smooth and soft") and the fit block
/// fails with both widths.
#[test]
fn the_glass_trial_switch_and_its_rows_live_in_developer() {
    use crate::glass_trial::{display_step, params_for, ROWS, SHADOW, TINT_EDGE};
    use i_slint_backend_testing::ElementHandle as E;
    use i_slint_core::items::PointerEventButton::Left;
    use slint::Model;
    let app = boot();
    // Tall enough that the whole Settings body, DEVELOPER included, is mounted and clickable.
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    app.set_motion_ui(false);
    // GL18: a fresh install starts on the new glass; this row walks the switch from a saved legacy blur.
    assert!(crate::glass_trial::TrialValues::default().on, "GL18: the start is Glass");
    let saved_blur = crate::glass_trial::TrialValues { on: false, ..Default::default() };
    let glass = crate::glass_trial::Glass::with_values(&app, saved_blur, None, None);
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0);
    let count = |t: &str| E::find_by_accessible_label(&app, t).count();
    let first_y = |t: &str| {
        E::find_by_accessible_label(&app, t).next().unwrap_or_else(|| panic!("{t:?} is mounted")).absolute_position().y
    };

    // The DISPLAY row's two cells (brief 4, T5).
    let mat_cell = |word: &str| {
        let seg = E::find_by_element_id(&app, "MainWindow::glassmatseg").next().expect("the Look row");
        let (sp, ss) = (seg.absolute_position(), seg.size());
        let c = E::find_by_accessible_label(&app, word)
            .find(|e| {
                let p = e.absolute_position();
                p.x >= sp.x && p.x < sp.x + ss.width && p.y >= sp.y && p.y < sp.y + ss.height
            })
            .unwrap_or_else(|| panic!("the {word:?} cell"));
        let (p, s) = (c.absolute_position(), c.size());
        (p.x + s.width / 2.0, p.y + s.height / 2.0)
    };

    // ── (1) the glass off: nothing of the fold is mounted.
    let head = || E::find_by_element_id(&app, "MainWindow::devglasshead").next();
    assert!(!app.get_glass_on() && !glass.borrow().values.on, "a saved Blur: off");
    assert!(head().is_none() && count("Customize new glass UI") == 0, "no header while the glass is off");
    for r in &ROWS {
        assert_eq!(count(r.label), 0, "{:?} is not mounted while the glass is off", r.label);
    }
    assert!(app.get_glass_note().contains("glass-perf.log"), "the note names the log: {}", app.get_glass_note());

    // ── (2) "New glass" in DISPLAY turns it on, through the real row and callback.
    let (gx, gy) = mat_cell("New glass");
    click(&app, gx, gy, Left);
    assert!(app.get_glass_on(), "Glass turns the trial on");
    assert!(glass.borrow().values.on, "…and the trial's values follow");
    hover(&app, 600.0, 300.0);
    // The fold's header, in the visible tier; its click opens the rows.
    let (fit_y, sw_y, adv_y) = (first_y("Widen controls to fit text"), first_y("Customize new glass UI"), first_y("Advanced"));
    assert!(fit_y < sw_y && sw_y < adv_y, "fit {fit_y} < glass {sw_y} < Advanced {adv_y}");
    let h = head().expect("the fold's header with the glass on");
    click(&app, h.absolute_position().x + h.size().width / 2.0, h.absolute_position().y + h.size().height / 2.0, Left);
    hover(&app, 600.0, 300.0);

    // ── (3) the rows: labels, steps, starting steps, in order, above the Advanced fold.
    let rows = app.get_glass_rows();
    assert_eq!(rows.row_count(), ROWS.len());
    let mut last_y = sw_y;
    for (i, r) in ROWS.iter().enumerate() {
        let m = rows.row_data(i).expect("row");
        assert_eq!(m.label.as_str(), r.label);
        let opts: Vec<String> = m.opts.iter().map(|o| o.to_string()).collect();
        assert_eq!(opts, r.steps.iter().map(|s| display_step(i, s)).collect::<Vec<_>>(), "{}", r.label);
        assert_eq!(m.sel as usize, r.start, "{} starts at {}", r.label, r.steps[r.start]);
        let y = E::find_by_accessible_label(&app, r.label)
            .map(|e| e.absolute_position().y)
            .find(|y| *y > sw_y)
            .unwrap_or_else(|| panic!("{:?} is mounted under the switch", r.label));
        assert!(y > last_y, "{} renders below the row before it", r.label);
        last_y = y;
    }
    assert!(first_y("Advanced") > last_y, "the rows sit above the Advanced fold");
    // B4 (`BRIEF-B4-bars-row-removed.md`): the whole-bar fall is simply how the bars look; no row chooses it.
    // FALSIFIER: put the "Bars with no photo under them" row back in `glass_trial::ROWS`.
    assert_eq!(count("Bars with no photo under them"), 0, "no row for the bars with no photo under them");

    // ── (4) every step fits its cell (`Seg` centres its labels and does not elide).
    let mut segs: Vec<E> = E::find_by_element_id(&app, "MainWindow::glassseg").collect();
    segs.sort_by(|a, b| a.absolute_position().y.total_cmp(&b.absolute_position().y));
    assert_eq!(segs.len(), ROWS.len(), "one control per row");
    for (i, (seg, r)) in segs.iter().zip(ROWS.iter()).enumerate() {
        let (sp, ss) = (seg.absolute_position(), seg.size());
        let inside = |e: &E| {
            let (p, w) = (e.absolute_position(), e.size().width);
            w > 1.0 && p.x < sp.x + ss.width && p.x + w > sp.x && p.y >= sp.y && p.y < sp.y + ss.height
        };
        let cell = E::find_by_element_id(&app, "Seg::pill").find(inside).expect("the row's pill").size().width;
        for step in r.steps {
            let shown = display_step(i, step);
            let l = E::find_by_accessible_label(&app, &shown).find(inside).unwrap_or_else(|| panic!("{shown:?} in {}", r.label));
            assert!(l.size().width <= cell, "{:?} in {:?} measures {:.2}px in a {cell:.2}px cell", shown, r.label, l.size().width);
            // A two-line step stays inside the track (the Seg clips at its own 34 px).
            assert!(l.absolute_position().y >= sp.y && l.absolute_position().y + l.size().height <= sp.y + ss.height,
                "{shown:?} in {:?} overflows the track: {:?} {:?} vs {sp:?} {ss:?}", r.label, l.absolute_position(), l.size());
        }
    }

    // ── (5) a cell click reaches the values, the model and the renderer.
    let tint_seg = &segs[TINT_EDGE];
    let (tp, ts) = (tint_seg.absolute_position(), tint_seg.size());
    let same = E::find_by_accessible_label(&app, "Same")
        .find(|e| (e.absolute_position().y - tp.y).abs() < ts.height)
        .expect("the Same cell of Tint at the edge");
    let (cp, cs) = (same.absolute_position(), same.size());
    click(&app, cp.x + cs.width / 2.0, cp.y + cs.height / 2.0, Left);
    assert_eq!(glass.borrow().values.sel[TINT_EDGE], 0, "the click picked Same");
    assert_eq!(app.get_glass_rows().row_data(TINT_EDGE).expect("row").sel, 0, "…the control shows it");
    assert_eq!(params_for(&glass.borrow().values, 1.5, [0.0; 3]).tint_floor, 1.0, "…and the renderer gets it");
    assert_eq!(glass.borrow().values.sel[SHADOW], ROWS[SHADOW].start, "no other row moved");

    // ── (6) legacy blur: the rows go.
    let (bx, by) = mat_cell("Legacy blur");
    click(&app, bx, by, Left);
    hover(&app, 600.0, 300.0);
    assert!(!app.get_glass_on() && !glass.borrow().values.on);
    assert_eq!(count("Tint at the edge"), 0, "the rows unmount with the switch");
    assert!(head().is_none(), "…and the fold's header with them");
    app.set_settings_open(false);
}

/// THE FOLD "CUSTOMIZE NEW GLASS UI" IS NOT LAID OUT WITH LEGACY BLUR (the owner, 17 November 2026: "folded as a small
/// section in dev only if the user turns on glass"; its five entries folded under it, 7 December 2026). With legacy
/// blur chosen and Settings open: no header, no card, no note, no row and none of the five entries, even with the
/// fold's own property forced open; and no gap is left in the column: the Advanced fold's header sits one column step
/// (8 px) under the "Widen controls to fit text" card (its note's bottom + the card's 12 px).
///
/// FALSIFIER (run): take `root.glass-on` out of the `if` of `devglasshead` and of `devglasscard`
/// (main_window.slint): the header is mounted, then the card; take it out of the `if` of the five entries' wrapper
/// and they are.
#[test]
fn the_customize_new_glass_ui_fold_is_not_laid_out_with_legacy_blur() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    app.set_motion_ui(false);
    let legacy = crate::glass_trial::TrialValues { on: false, ..Default::default() };
    let _glass = crate::glass_trial::Glass::with_values(&app, legacy, None, None);
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0);
    let id = |i: &str| E::find_by_element_id(&app, i).count();
    let label = |t: &str| E::find_by_accessible_label(&app, t).count();
    for forced_open in [false, true] {
        app.set_dev_glass_open(forced_open);
        hover(&app, 600.0, 300.0);
        assert!(!app.get_glass_on(), "legacy blur");
        assert_eq!(id("MainWindow::devglasshead"), 0, "no header (fold forced open: {forced_open})");
        assert_eq!(id("MainWindow::devglasscard"), 0, "no card (fold forced open: {forced_open})");
        assert_eq!(id("MainWindow::glassseg"), 0, "no row (fold forced open: {forced_open})");
        assert_eq!(label("Customize new glass UI"), 0, "the header's words are nowhere");
        assert_eq!(label(app.get_glass_note().as_str()), 0, "the note is not mounted");
        for entry in ["librarybaredgerow", "titlebarwayseg", "menuglassseg", "stripframeseg", "gridframeseg"] {
            assert_eq!(id(&format!("MainWindow::{entry}")), 0, "{entry} is not laid out (fold forced open: {forced_open})");
        }
        // No gap left behind in the column.
        let note = E::find_by_accessible_label(&app, "For checking translations. Off keeps the standard layout.").next().expect("the card above");
        let adv = E::find_by_element_id(&app, "MainWindow::devadvancedhead").next().expect("the Advanced fold's header");
        let gap = adv.absolute_position().y - (note.absolute_position().y + note.size().height);
        assert!((gap - 20.0).abs() < 0.51, "the Advanced header is the card's 12 px + one 8 px column step under the note: {gap}");
    }
    app.set_settings_open(false);
}

/// THE FOLD "CUSTOMIZE NEW GLASS UI" IS A FOLD OF DEVELOPER'S KIND. With the new glass and Settings open: the header
/// is mounted (the Advanced header's row: 30 px, the same left edge and width) and the card is not, nor the Library's
/// row, and Advanced follows the header one column step under it; a click on the header mounts the card with its
/// note and every row, then the Library's row under it, above the Advanced fold; no title "Glass trial" is anywhere;
/// a second click folds it; and Settings closed and opened again shows it as it was left, open (the owner, 24
/// November 2026: "a location and expand state memory could be helpful").
///
/// FALSIFIER: put `root.dev-glass-open = false;` back in the OPEN arm of `changed settings-open`
/// (main_window.slint): the last block fails, the fold is closed after Settings reopens. Mount
/// `devglasscard` without `root.dev-glass-open` and the "not until it is clicked" block fails.
#[test]
fn the_customize_new_glass_ui_fold_opens_on_a_click_and_stays_as_left_when_settings_reopens() {
    use crate::glass_trial::ROWS;
    use i_slint_backend_testing::ElementHandle as E;
    use i_slint_core::items::PointerEventButton::Left;
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    app.set_motion_ui(false);
    let _glass = crate::glass_trial::Glass::with_values(&app, crate::glass_trial::TrialValues::default(), None, None);
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0);
    assert!(app.get_glass_on(), "the new glass");
    let one = |i: &str| E::find_by_element_id(&app, i).next();
    let id = |i: &str| E::find_by_element_id(&app, i).count();
    let label = |t: &str| E::find_by_accessible_label(&app, t).count();
    let click_head = || {
        let h = one("MainWindow::devglasshead").expect("the fold's header");
        click(&app, h.absolute_position().x + h.size().width / 2.0, h.absolute_position().y + h.size().height / 2.0, Left);
        hover(&app, 600.0, 300.0);
    };

    // ── folded: the header, and nothing of the card until it is clicked.
    let (head, adv) = (one("MainWindow::devglasshead").expect("the header"), one("MainWindow::devadvancedhead").expect("Advanced"));
    assert_eq!(label("Customize new glass UI"), 1, "the header's words, with no suffix");
    assert!((head.size().height - 30.0).abs() < 0.01 && (head.size().height - adv.size().height).abs() < 0.01, "the Advanced header's 30 px row");
    assert!((head.absolute_position().x - adv.absolute_position().x).abs() < 0.01 && (head.size().width - adv.size().width).abs() < 0.01, "…its left edge and width");
    assert_eq!(id("MainWindow::librarybaredgerow"), 0, "folded, the scroll bar row is not laid out");
    assert!((adv.absolute_position().y - head.absolute_position().y - 38.0).abs() < 0.01, "folded, Advanced is one row and one column step under the header");
    assert!(!app.get_dev_glass_open() && id("MainWindow::devglasscard") == 0 && id("MainWindow::glassseg") == 0, "the rows are not mounted until it is clicked");
    assert_eq!(label(app.get_glass_note().as_str()), 0, "nor the note");

    // ── a click: the card and its rows, above the Library's row and the Advanced fold.
    click_head();
    assert!(app.get_dev_glass_open(), "the click opened the fold");
    let card = one("MainWindow::devglasscard").expect("the card");
    let (head, adv) = (one("MainWindow::devglasshead").expect("the header"), one("MainWindow::devadvancedhead").expect("Advanced"));
    assert_eq!(id("MainWindow::glassseg"), ROWS.len(), "every row");
    assert_eq!(label(app.get_glass_note().as_str()), 1, "the note");
    assert!((card.absolute_position().y - (head.absolute_position().y + 38.0)).abs() < 0.01, "the card one column step under the header");
    let edge = one("MainWindow::librarybaredgerow").expect("the Library's scroll bar row");
    assert!((edge.absolute_position().y - (card.absolute_position().y + card.size().height + 8.0)).abs() < 0.01, "the scroll bar row one column step under the card");
    assert!(adv.absolute_position().y > edge.absolute_position().y + edge.size().height, "Advanced follows the fold's entries (their order: `setfold_tests`)");
    assert_eq!(label("Glass trial"), 0, "the card has no title");

    // ── a second click folds it.
    click_head();
    assert!(!app.get_dev_glass_open() && id("MainWindow::devglasscard") == 0, "the second click folds it");

    // ── opened, then Settings closed and opened again: still open, the card and every row mounted again.
    click_head();
    assert!(app.get_dev_glass_open() && id("MainWindow::devglasscard") == 1);
    app.set_settings_open(false);
    hover(&app, 600.0, 300.0);
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0);
    assert!(app.get_dev_glass_open(), "Settings reopens with the fold as it was left, open");
    assert!(id("MainWindow::devglasshead") == 1 && id("MainWindow::devglasscard") == 1 && id("MainWindow::glassseg") == ROWS.len(), "the header, the card, every row");
    app.set_settings_open(false);
}

/// THE FOLD'S HEADER COUNTS THE ROWS OFF THEIR STARTING STEP, as the Advanced and Legacy headers count their
/// levers: published by the same tick step (`settings_quit::step_dev_fold_counts`) from the rows the window shows against
/// `ROWS[i].start` (`glass_trial::rows_changed`). All rows at their start: "Customize new glass UI"; one row
/// moved through the real callback: "(1 changed)"; a second: "(2 changed)"; both back: no suffix; and a launch
/// with a saved row off its start (the rows' own file, not settings.json) says "(1 changed)" at once. (The five
/// entries under the card add theirs: `setfold_tests`.)
///
/// FALSIFIER (run): take the `set_dev_glass_changed` line out of `settings_quit::step_dev_fold_counts`: "one row moved"
/// fails with 0. Count against step 0 instead of `r.start` in `rows_changed` and the first block fails.
#[test]
fn the_customize_new_glass_ui_header_counts_the_rows_off_their_start() {
    use crate::glass_trial::{rows_changed, Glass, TrialValues, ROWS, SHADOW, TINT_EDGE};
    use i_slint_backend_testing::ElementHandle as E;
    let label = |app: &ui::MainWindow, t: &str| E::find_by_accessible_label(app, t).count();
    let publish = |app: &ui::MainWindow| {
        crate::settings_quit::step_dev_fold_counts(app);
        hover(app, 600.0, 300.0);
    };
    assert_eq!(rows_changed(TrialValues::default().sel), 0, "every row at its start");
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    app.set_motion_ui(false);
    let glass = Glass::with_values(&app, TrialValues::default(), None, None);
    app.set_settings_open(true);
    publish(&app);
    assert_eq!((app.get_dev_glass_changed(), label(&app, "Customize new glass UI")), (0, 1), "all at their start: no suffix");

    // one row moved, through the real callback
    let other = |row: usize| (ROWS[row].start + 1) % ROWS[row].steps.len();
    app.invoke_glass_pick(TINT_EDGE as i32, other(TINT_EDGE) as i32);
    assert_eq!(glass.borrow().values.sel[TINT_EDGE], other(TINT_EDGE), "the pick reached the values");
    publish(&app);
    assert_eq!(app.get_dev_glass_changed(), 1, "one row moved");
    assert_eq!((label(&app, "Customize new glass UI (1 changed)"), label(&app, "Customize new glass UI")), (1, 0), "the header says so");
    // a second
    app.invoke_glass_pick(SHADOW as i32, other(SHADOW) as i32);
    publish(&app);
    assert_eq!((app.get_dev_glass_changed(), label(&app, "Customize new glass UI (2 changed)")), (2, 1));
    // both back
    app.invoke_glass_pick(TINT_EDGE as i32, ROWS[TINT_EDGE].start as i32);
    app.invoke_glass_pick(SHADOW as i32, ROWS[SHADOW].start as i32);
    publish(&app);
    assert_eq!((app.get_dev_glass_changed(), label(&app, "Customize new glass UI")), (0, 1), "back at their start: no suffix");
    app.set_settings_open(false);
    // the twins' counts are their own
    assert_eq!((app.get_dev_advanced_changed(), app.get_dev_legacy_changed()), (0, 0));

    // a launch with a saved row off its start
    let mut saved = TrialValues::default();
    saved.sel[SHADOW] = other(SHADOW);
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    app.set_motion_ui(false);
    let _glass = Glass::with_values(&app, saved, None, None);
    app.set_settings_open(true);
    publish(&app);
    assert_eq!((app.get_dev_glass_changed(), label(&app, "Customize new glass UI (1 changed)")), (1, 1), "a saved row off its start");
    app.set_settings_open(false);
}

/// BRIEF 4, T5: THE GLASS IS CHOSEN IN DISPLAY. "Look" ("New glass" / "Legacy blur", the owner's words of
/// 17 November 2026) sits in DISPLAY directly above "Floating panels", and it and the trial's own file
/// (`glass-trial.json`) agree both ways: a file saying on shows "New glass" picked, off shows "Legacy blur"; a click on
/// a cell turns the trial on or off and the file follows.
///
/// FALSIFIER: bind the row's `sel` to `root.glass-on ? 1 : 0`, drop `root.glass-toggled(...)` from its
/// `changed` (the file keeps the old value), or move the card out of DISPLAY.
#[test]
fn the_panel_material_row_in_display_and_the_trials_file_agree() {
    use crate::glass_trial::{load_from, serialize, Glass, TrialValues};
    use i_slint_backend_testing::ElementHandle as E;
    use i_slint_core::items::PointerEventButton::Left;
    let file = std::env::temp_dir().join(format!("falcon-glass-trial-t5-{}.json", std::process::id()));
    let wait_for = |want: bool| {
        for _ in 0..300 {
            if std::fs::read_to_string(&file).is_ok_and(|t| t.contains("\"on\"")) && load_from(&file).on == want {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the file never said on = {want}: {:?}", std::fs::read_to_string(&file));
    };
    for on in [true, false] {
        std::fs::write(&file, serialize(&TrialValues { on, ..Default::default() })).expect("the file");
        let app = boot();
        app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
        app.set_motion_ui(false);
        let glass = Glass::with_values(&app, load_from(&file), Some(file.clone()), None);
        app.set_settings_open(true);
        hover(&app, 600.0, 300.0);
        let seg = E::find_by_element_id(&app, "MainWindow::glassmatseg").next().expect("the Look row");
        let (sp, ss) = (seg.absolute_position(), seg.size());
        let inside = |e: &E| {
            let p = e.absolute_position();
            p.x >= sp.x && p.x < sp.x + ss.width && p.y >= sp.y && p.y < sp.y + ss.height
        };
        let centre = |word: &str| {
            let c = E::find_by_accessible_label(&app, word).find(inside).unwrap_or_else(|| panic!("the {word:?} cell"));
            let (p, s) = (c.absolute_position(), c.size());
            (p.x + s.width / 2.0, p.y + s.height / 2.0)
        };
        let picked = || {
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(400)); // the pill's glide
            let pill = E::find_by_element_id(&app, "Seg::pill").find(inside).expect("the row's pill");
            let mid = pill.absolute_position().x + pill.size().width / 2.0;
            if (mid - centre("New glass").0).abs() < (mid - centre("Legacy blur").0).abs() { "New glass" } else { "Legacy blur" }
        };
        // the place: DISPLAY, right above Floating panels, below the DISPLAY caption
        let y = |t: &str| E::find_by_accessible_label(&app, t).next().unwrap_or_else(|| panic!("{t:?}")).absolute_position().y;
        let disp_y = E::find_by_element_id(&app, "MainWindow::disp-cap").next().expect("DISPLAY's caption").absolute_position().y;
        let (mat_y, float_y) = (y("Look"), y("Floating panels"));
        assert!(disp_y < mat_y && mat_y < float_y && y("Remember window size & position") < mat_y, "DISPLAY {disp_y} < row {mat_y} < Floating panels {float_y}");
        // file -> row
        assert_eq!(app.get_glass_on(), on);
        assert_eq!(picked(), if on { "New glass" } else { "Legacy blur" }, "a file saying on = {on}");
        // row -> file, the other way and back
        let (other, back) = if on { ("Legacy blur", "New glass") } else { ("New glass", "Legacy blur") };
        let (x, yy) = centre(other);
        click(&app, x, yy, Left);
        assert_eq!((app.get_glass_on(), glass.borrow().values.on), (!on, !on), "{other} picked");
        wait_for(!on);
        assert_eq!(picked(), other);
        let (x, yy) = centre(back);
        click(&app, x, yy, Left);
        wait_for(on);
        assert_eq!(picked(), back);
        app.set_settings_open(false);
    }
    let _ = std::fs::remove_file(&file);
}

/// THE LOOK CONTROL'S WORDS FIT THEIR CELLS (the owner's words for the control, 17 November 2026: "Look", with
/// "New glass" and "Legacy blur"). Settings' panel has one width at every window size and display scale
/// (`Theme.section-w` + its padding: 360 px; the card 320, the control 296, each of its two cells 143.5), and a
/// `Seg` centres its labels and does not elide, so a word that fits here fits at 100 to 200 %. With either look
/// chosen and at the width of the app's smallest window (half of a 1080p screen) and of a large one (the window
/// tall, so that Settings' whole body is mounted): the title reads "Look",
/// each word is measured (wider than 20 px, so the measurement is real), is no wider than its cell less 8 px
/// a side, and lies inside its own cell and inside the track. The numbers are printed.
///
/// FALSIFIER: lengthen a word past its cell (try "Legacy blur, as in the released app") and the fit fails with
/// both widths.
#[test]
fn the_look_controls_words_fit_their_cells() {
    use i_slint_backend_testing::ElementHandle as E;
    for (w, h) in [(960.0_f32, 9000.0_f32), (1920.0, 9000.0)] {
        for on in [true, false] {
            let app = boot();
            app.window().set_size(slint::LogicalSize::new(w, h));
            app.set_motion_ui(false);
            let values = crate::glass_trial::TrialValues { on, ..Default::default() };
            let _glass = crate::glass_trial::Glass::with_values(&app, values, None, None);
            app.set_settings_open(true);
            hover(&app, 600.0, 300.0);
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(400)); // the pill's glide
            assert_eq!(E::find_by_accessible_label(&app, "Look").count(), 1, "the card's title");
            assert_eq!(E::find_by_accessible_label(&app, "Panel material").count(), 0, "the stand-in is gone");
            let seg = E::find_by_element_id(&app, "MainWindow::glassmatseg").next().expect("the Look row");
            let (sp, ss) = (seg.absolute_position(), seg.size());
            let inside = |e: &E| {
                let p = e.absolute_position();
                p.x >= sp.x && p.x < sp.x + ss.width && p.y >= sp.y && p.y < sp.y + ss.height
            };
            let cell = E::find_by_element_id(&app, "Seg::pill").find(inside).expect("the row's pill").size().width;
            assert!((ss.width - 296.0).abs() < 0.01 && (cell - 143.5).abs() < 0.01, "the control {} px, a cell {cell} px", ss.width);
            for (i, word) in ["New glass", "Legacy blur"].into_iter().enumerate() {
                let l = E::find_by_accessible_label(&app, word).find(inside).unwrap_or_else(|| panic!("the {word:?} cell"));
                let (lp, lw, lh) = (l.absolute_position(), l.size().width, l.size().height);
                let cell_x = sp.x + 3.0 + i as f32 * (cell + 3.0);
                println!("LOOK FIT {w}x{h} on={on}: {word:?} measures {lw:.2} x {lh:.2} px in a {cell:.2} px cell of a {:.0} px track", ss.height);
                assert!(lw > 20.0, "{word:?} is measured: {lw}");
                assert!(lw <= cell - 16.0, "{word:?} measures {lw:.2} px in a {cell:.2} px cell");
                assert!(lp.x >= cell_x && lp.x + lw <= cell_x + cell, "{word:?} lies in its own cell: {} .. {} in {cell_x} .. {}", lp.x, lp.x + lw, cell_x + cell);
                assert!(lp.y >= sp.y && lp.y + lh <= sp.y + ss.height, "{word:?} lies inside the track");
            }
            app.set_settings_open(false);
        }
    }
}

/// The scroll trace reads the Settings viewport that a settled draw presents, including when
/// Diagnostic logging is enabled after the already-open list has scrolled. It never feeds back.
/// FALSIFIERS: omit the diagnostic-position binding/observer or its enable dependency.
#[test]
fn scroll_trace_settings_mirror_follows_the_presented_viewport() {
    use i_slint_backend_testing::ElementHandle as E;
    for sf in [1.0_f32, 1.25, 1.5, 1.75] {
        let app = boot();
        app.window().set_size(slint::LogicalSize::new(1440.0, 900.0));
        app.set_win_sf(sf);
        app.global::<ui::Theme>().set_device_scale(sf);
        app.set_motion_ui(false);
        app.set_settings_open(true);
        let settle = || {
            hover(&app, 700.0, 300.0);
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(500));
            hover(&app, 700.0, 300.0);
        };
        let actual = || {
            let body = E::find_by_element_id(&app, "MainWindow::body").next().expect("Settings body");
            let flick = E::find_by_element_id(&app, "MainWindow::setflick").next().expect("Settings viewport");
            body.absolute_position().y - flick.absolute_position().y
        };
        settle();
        let flick = E::find_by_element_id(&app, "MainWindow::setflick").next().unwrap();
        let (p, s) = (flick.absolute_position(), flick.size());
        wheel(&app, p.x + s.width / 2.0, p.y + s.height / 2.0, -90.0);
        settle();
        let moved_while_off = actual();
        assert!(moved_while_off < -10.0, "{sf}: the real list scrolled");
        assert_eq!(app.get_scroll_settings_y(), 0.0, "Off: source binding is parked");
        app.set_scroll_trace_on(true);
        settle();
        assert!((app.get_scroll_settings_y() - actual()).abs() < 0.01, "{sf}: enabling on an open, scrolled list publishes its drawn position");
        wheel(&app, p.x + s.width / 2.0, p.y + s.height / 2.0, -90.0);
        settle();
        assert!(actual() < moved_while_off - 10.0, "{sf}: another scroll moved it farther");
        assert!((app.get_scroll_settings_y() - actual()).abs() < 0.01, "{sf}: the mirror follows the drawn viewport");
        app.set_scroll_trace_on(false);
        settle();
        assert_eq!(app.get_scroll_settings_y(), 0.0);
        assert!(actual() < moved_while_off - 10.0, "turning the observer Off never moves the list");
    }
}

// The tipgeom rig's rows for one surface. The photo and selection context menus, the sort and open menus, menu keycaps
// and icons. A child of `tipgeom_tests.rs`, which holds `boot()`, the fixtures and the helpers more than one surface
// shares. The one import is `use super::*;`: an explicit `use crate::test_rig::...` would swap the parent's `click`,
// `frame` and `wheel` for test_rig's different functions of the same names.
use super::*;


/// R27: the Delete rows' ellipsis promises a dialog, in both menus, and the row still does what it did. The
/// settings row and the welcome card name the action: neither can say which drive it's about.
///
/// FALSIFIER (L28): bind either row's text to a literal: its menu. Reverse the ternary: the first row.
#[test]
fn a_delete_rows_ellipsis_follows_whether_it_asks() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 1000.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(false);
    let shown = |a: &ui::MainWindow, s: &str| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, s).count()
    };
    let at_once = "Delete this photo";
    let asks = "Delete this photo…";
    for review in [false, true] {
        for _ in 0..2 {
            crate::photo_menu::show(&app, review);
            crate::photo_menu::set_facts(&app, |m| m.delete_asks = true);
            hover(&app, 600.0, 300.0);
            assert_eq!((shown(&app, asks), shown(&app, at_once)), (2, 0), "a card or a stick: the dialog follows");
            crate::photo_menu::set_facts(&app, |m| m.delete_asks = false);
            hover(&app, 600.0, 300.0);
            assert_eq!((shown(&app, asks), shown(&app, at_once)), (0, 2), "a fixed disk: it goes at once");
            crate::photo_menu::set_open(&app, review, false);
        }
    }
    crate::photo_menu::set_facts(&app, |m| m.delete_asks = true);
}

/// v0.8.54 (owner bug): the stage right-click menu must land AT the cursor while the grid
/// dock is open. The stage begins at window-x = dock-width then, and the opener passed the
/// STAGE-LOCAL mouse-x into the WINDOW-space ctx anchor (the menu's x clamps against
/// root.width) — so the menu opened exactly dock-width LEFT of the click. The fix routes
/// through absolute-position (the film-thumb/grid-tile openers' owner-verified formula).
/// Dock closed is the control (stage-local == window there, so both worlds agree); the
/// panel-position assertion pins the FULL chain, not just the property.
#[test]
fn stage_ctx_menu_anchors_at_cursor_with_dock_open() {
    let app = boot();
    app.set_motion_ui(false);
    // control: dock closed — right-click mid-stage
    click(&app, 700.0, 400.0, i_slint_core::items::PointerEventButton::Right);
    assert!(app.get_ctx_open(), "stage right-click opens the menu");
    assert_eq!(app.get_ctx_x(), 700.0, "dock closed: the anchor sits at the cursor");
    app.set_ctx_open(false);
    // the defect world: dock open — the stage starts at window x = 392
    app.set_grid_open(true);
    hover(&app, 700.0, 400.0); // solve the docked layout first
    click(&app, 700.0, 400.0, i_slint_core::items::PointerEventButton::Right);
    assert!(app.get_ctx_open(), "stage right-click opens the menu with the dock open");
    assert_eq!(
        app.get_ctx_x(),
        700.0,
        "dock open: the anchor must still sit at the cursor (the bug put it at 700 − dock-w = 308)"
    );
    // the menu panel itself lands at the anchor (700 < the right-edge clamp, so x == anchor)
    // v0.8.131 (F-P2 rule 5): keyed on the ELEMENT ID. Both context menus start at 224px, so a
    // width finder no longer discriminates between them — and a finder that can silently pick the
    // wrong panel is a test that measures the wrong thing without saying so.
    let panel = crate::test_rig::find(&app, "MainWindow::ctxmenu / MenuPanel::panel").into_iter()
        .next()
        .expect("the mounted photo ctx-menu GlassPanel");
    assert!(
        (panel.absolute_position().x - 700.0).abs() < 0.5,
        "the menu panel sits at the cursor x (got {})",
        panel.absolute_position().x
    );
    app.set_ctx_open(false);
    app.set_grid_open(false);
}

/// v0.8.120 (design-sweep O21): the Delete… keycap follows a rebind, like every sibling chip.
/// `refresh_menu_shortcuts` filled every other chip from the LIVE keymap and pinned this one to a
/// platform constant — so rebinding "Delete photo…" to End left the right-click menu teaching
/// "Del", a key that then did nothing at all.
///
/// FALSIFIER (L28): restore `a.set_sc_delete(crate::platform::PLATFORM.key_delete.into())` in
/// support::refresh_menu_shortcuts and row 2 fails (row 1 keeps passing — that is the point: the
/// Windows default is byte-identical, which is why the defect stayed latent).
#[test]
fn the_delete_keycap_follows_a_rebind() {
    use std::collections::HashMap;
    let app = boot();
    let mut map: HashMap<String, String> = HashMap::new();
    map.insert("delete".to_string(), "Del".to_string());
    crate::support::refresh_menu_shortcuts(&app, &map);
    assert_eq!(app.get_sc_delete().as_str(), "Del", "the default is unchanged");
    map.insert("delete".to_string(), "End".to_string());
    crate::support::refresh_menu_shortcuts(&app, &map);
    assert_eq!(app.get_sc_delete().as_str(), "End", "a rebind reaches the menu chip");
}

// ─────────────────────────────────────────────────────────────────────────────
// v0.8.119 — ROUND B, WAVE 1 (the silent-failure / enablement sweep).
// Design-sweep items O2/Y55, O11, O17/O19/O23, O18, O20/O22, O33, O36, Y41,
// Y45, Y52, Y59, Y68, Y69. The context-menu rows are probed through the
// MenuItem a11y surface (`accessible-enabled`, and — new this round —
// `accessible-description` carrying the shortcut chip), the v0.8.95 precedent.
// ─────────────────────────────────────────────────────────────────────────────

/// The stage/film/grid context menu's shortcut keycaps, as RENDERED.
fn ctx_chip(app: &ui::MainWindow, row: &str) -> String {
    i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "MenuItem")
        .find(|e| e.accessible_label().is_some_and(|label| label == row))
        .unwrap_or_else(|| panic!("ctx-menu row {row:?} is not mounted"))
        .accessible_description()
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn row_enabled(app: &ui::MainWindow, row: &str) -> bool {
    i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "MenuItem")
        .find(|e| e.accessible_label().is_some_and(|label| label == row))
        .unwrap_or_else(|| panic!("menu row {row:?} is not mounted"))
        .accessible_enabled()
        .expect("MenuItem publishes accessible-enabled")
}

/// v0.8.119 (design-sweep O17/O19/O23 + Y41): the shared right-click menu's keycaps tell the truth
/// about which key does this row's job. Three independent conditions, all previously ignored:
///
///  1. TARGET — the menu is reused verbatim by the filmstrip and the grid dock with `ctx-target` =
///     the CLICKED thumb, while r / Shift+R / Del act on the CURRENT shot. Reading "Rotate right R"
///     over thumb #57 while browsing #12 taught a key that rotates a different photo.
///  2. MODE — the Del cap once taught a key that was refused in compare. It works there now, on the
///     active half (R5), so the cap stays in both modes.
///  3. WHICH COPY ROW — Ctrl+C walks the §33 ranked list; at the shipped default ranking a RAW+JPG
///     shot resolves to "Copy both", so the chip sitting on the fixed first row was on the wrong
///     one. Every label and dispatch is untouched; only the cap moved.
///
/// FALSIFIER (L28): restore any chip to its unconditional form — e.g. `shortcut: root.sc-rotcw` on
/// Rotate right — and the thumb-target block fails. Drop the `!root.compare` term from the delete row
/// and
/// the compare block fails. Bind the Copy chip to `root.ctx-target == -1 ? root.sc-copy : ""`
/// (target-only, the pre-round shape for the honest case) and the ranked block fails, because
/// `ctx-rank-mode` is 2 there and the cap belongs on "Copy both".
#[test]
fn ctx_menu_keycaps_follow_the_target_the_mode_and_the_ranked_row() {
    let app=boot(); app.window().set_size(slint::LogicalSize::new(1200.,1600.));
    crate::photo_menu::set_facts(&app, |m| { m.has_raw = true; m.has_finished = true; }); crate::photo_menu::set_facts(&app, |m| m.copy_fmt_label = "Copy JPG".into());
    app.set_sc_rotcw("R".into()); app.set_sc_rotccw("Shift+R".into());
    app.set_sc_delete("Del".into()); app.set_sc_copy("Ctrl+C".into());
    for review in [false,true] { for target in [-1,57] { for compare in [false,true] {
        crate::photo_menu::set_facts(&app, |m| { m.target = target; m.idx = 57; }); app.set_sel_ctx_idx(57);
        app.set_compare(compare); crate::photo_menu::set_facts(&app, |m| m.plural = false);
        crate::photo_menu::set_open(&app, false, !review); crate::photo_menu::set_open(&app, true, review);
        for rank in 0..3 {
            crate::photo_menu::set_facts(&app, |m| m.rank_mode = rank); hover(&app,700.,300.);
            assert_eq!(ctx_chip(&app,"Rotate right"),"R");
            assert_eq!(ctx_chip(&app,"Rotate left"),"Shift+R");
            assert_eq!(ctx_chip(&app,"Delete this photo…"),"Del");
            for (i,row) in ["Copy JPG","Copy RAW","Copy both"].iter().enumerate() {
                assert_eq!(ctx_chip(&app,row),if rank==i as i32 {"Ctrl+C"} else {""});
            }
        }
    }}}
    app.set_sc_delete("Backspace".into()); hover(&app,700.,300.);
    assert_eq!(ctx_chip(&app,"Delete this photo…"),"Backspace");
    app.set_sc_delete("".into()); hover(&app,700.,300.);
    assert_eq!(ctx_chip(&app,"Delete this photo…"),"");
}

/// v0.8.169 (item 4, OWNER: *"Flag and Reject are missing their shortcut previews"*) — THE THREE
/// MARK ROWS' KEYCAPS, AND THE DOCTRINE THEY ARRIVED UNDER.
///
/// They were bare deliberately: v0.8.120's own note says "p / x act on the CURRENT shot, so on a
/// thumb-scoped row a keycap would teach the same false equivalence v0.8.119 removed from the
/// rotate/delete/copy rows". So the fix is not "add three chips" — it is the ROTATE rows' exact
/// conditional, `ctx-target == -1 ? cap : ""`, which is what this row measures on both sides.
///
/// It also pins the PREMISE the wave's brief got wrong, because a stale key in a spec is how a
/// wrong keycap ships: the brief named Flag = S. `main.rs` ACTIONS binds flag to **p**, reject to
/// **x** and unflag (Unmark) to **u**; **s** is `selpanel`, the Review-panel toggle. The values
/// pushed below are what `support::refresh_menu_shortcuts` publishes from that table.
///
/// FALSIFIER (L28): make any of the three unconditional (`shortcut: root.sc-flag`) and the
/// THUMB-SCOPED block reddens for that row while the stage block stays green — which is exactly the
/// bug's shape, so the stage block alone could never catch it. Bind any of them to a literal
/// ("P") instead of the live property and the REBIND block reddens (the v0.8.120 O21 class:
/// `sc-delete` was pinned to a constant while its action was rebindable). Drop the
/// `bulk-actions-armed` term from a PLURAL row's chip and the disarmed-plural assert reddens.
#[test]
fn the_mark_rows_teach_their_keys_only_where_the_keys_do_this_row() {
    let app=boot(); app.window().set_size(slint::LogicalSize::new(1200.,1600.));
    crate::photo_menu::set_facts(&app, |m| m.flag = true);
    app.set_sc_flag("K".into()); app.set_sc_reject("P".into()); app.set_sc_unmark("U".into());
    for review in [false,true] { for selected in [0,3] {
        crate::photo_menu::set_open(&app, false, !review); crate::photo_menu::set_open(&app, true, review);
        crate::photo_menu::set_facts(&app, |m| { m.target = 57; m.idx = 57; }); app.set_sel_ctx_idx(57);
        app.set_count_selected(selected); crate::photo_menu::set_facts(&app, |m| m.plural = false);
        hover(&app,700.,300.);
        assert_eq!(ctx_chip(&app,"Flag"),"K","singular menu owns K even with another selection");
        assert_eq!(ctx_chip(&app,"Reject"),"P"); assert_eq!(ctx_chip(&app,"Unmark"),"U");
    }}
    crate::photo_menu::set_facts(&app, |m| { m.bulk_flag_label = "Flag 3".into(); m.plural = true; }); app.set_count_selected(3);
    hover(&app,700.,300.); assert_eq!(ctx_chip(&app,"Flag 3"),"K");
    app.set_sc_flag("".into()); hover(&app,700.,300.); assert_eq!(ctx_chip(&app,"Flag 3"),"");
}

/// v0.8.169 (item 5, OWNER RULING: *"add a select entry with the shortcut of ctrl or shift (show
/// both, separated by '/')"*) — THE SELECT ROW, ON BOTH TWINS.
///
/// The semantics were GROUNDED, not chosen: `sel-gesture-kind(ctrl, shift)` is the app's one
/// selection classifier and its Ctrl arm is kind 0, TOGGLE. A menu row has no range origin, so the
/// Shift arm has nothing to range from — the row performs the Ctrl arm on the menu's own target.
/// Its enablement is that same function, asked with (ctrl=true, shift=false), which makes the
/// dormancy rule (inert in compare, immersive and under a modal) true BY CONSTRUCTION rather than
/// by a transcription that could drift (L21).
///
/// FALSIFIER (L28): replace the row's `enabled` with a hand-written `!root.compare &&
/// !root.immersive` — the MODAL row below reddens, because that is the term such a rewrite always
/// forgets. Drop the `ctx-idx >= 0` term and the out-of-range row reddens. Change the chip to a
/// single modifier and the chord assert reddens.
#[test]
fn the_select_row_is_the_ctrl_click_gesture_and_says_so() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 950.0)); // mount the whole menu (see above)
    app.set_sc_select("Ctrl / Shift".into()); // what support::sel_gesture_chord_display publishes

    app.set_compare(false);
    app.set_immersive(false);
    crate::photo_menu::set_facts(&app, |m| { m.idx = 12; m.target = 12; });
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);
    assert!(row_enabled(&app, "Select"), "an ordinary browse: the gesture is live, so the row is");
    assert_eq!(
        ctx_chip(&app, "Select"),
        "Ctrl / Shift",
        "the ruling's chip: BOTH selection modifiers, slash-separated"
    );

    // THE DORMANCY MATRIX, straight off the classifier the row's `enabled` calls.
    for (compare, immersive, want) in
        [(true, false, false), (false, true, false), (false, false, true)]
    {
        app.set_compare(compare);
        app.set_immersive(immersive);
        hover(&app, 600.0, 300.0);
        assert_eq!(
            row_enabled(&app, "Select"),
            want,
            "compare {compare} / immersive {immersive}: the row must agree with sel-gesture-kind"
        );
        assert_eq!(
            app.invoke_sel_gesture_kind(true, false) >= 0,
            want,
            "…and this IS the predicate it asks (not a copy of its terms)"
        );
    }
    app.set_compare(false);
    app.set_immersive(false);

    // THE MODAL TERM — the one a hand-written mirror always drops. The menu can be reached with a
    // sheet up in the rig, and the classifier refuses there, so the row must too.
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0);
    assert!(!row_enabled(&app, "Select"), "under a modal the classifier refuses — so does the row");
    app.set_settings_open(false);

    // AN OUT-OF-RANGE TARGET (the empty-header state) has nothing to select.
    crate::photo_menu::set_facts(&app, |m| m.idx = -1);
    hover(&app, 600.0, 300.0);
    assert!(!row_enabled(&app, "Select"), "no resolved photograph ⇒ nothing to toggle");
    crate::photo_menu::set_facts(&app, |m| m.idx = 12);
    app.set_ctx_open(false);

    // THE TWIN carries the identical row (the two menus have been twinned since v0.8.131).
    app.set_sel_ctx_idx(7);
    crate::photo_menu::show(&app, true);
    hover(&app, 600.0, 300.0);
    assert!(row_enabled(&app, "Select"), "the Selection-tile menu's Select row is live too");
    assert_eq!(ctx_chip(&app, "Select"), "Ctrl / Shift", "…with the same chord");
    app.set_sel_ctx_open(false);
}

/// v0.8.169 (items 2+3, OWNER RULING) — THE RE-CUT GROUPS, MEASURED BY POSITION.
///
/// Two claims, and neither is checkable from the menu's HEIGHT: removing "Show log file" and adding
/// "Select" costs and buys exactly 33px each, so the natural height this file pins elsewhere was
/// unchanged by that wave. What changed is WHERE the rows are, so that is what this measures.
/// (v1.0.0-rc, item 27: the height it names is the pinned one at `:9421`, which this round moves
/// 846 → 879 — the number is CITED here rather than re-asserted, and the assert that holds it lives
/// at that row. The bottom row's label is "Delete this photo…" from this round.)
///
///  1. "Show log file" is GONE from both menus — it is a dev tool and now lives in Settings →
///     Developer (its `show-log` callback is untouched; only the surface moved).
///  2. "View EXIF" left the view-controls group and joined the file-ops group: it now sits BELOW
///     the immersive row (the last view row) and ABOVE `reveal-verb`, on both twins.
///
/// FALSIFIER (L28): put the "Show log file" MenuItem back on either menu and block 1 reddens. Move
/// "View EXIF" back above the immersive row and the ordering asserts redden (the `<` comparisons
/// invert). Swap it with `reveal-verb` and the in-app-before-out-of-app assert reddens.
#[test]
fn view_exif_sits_with_reveal_and_the_log_row_has_left_the_menu() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 950.0)); // mount the whole menu (see above)
    // Rust fills this from the platform table at boot; under the rig it is "" and an empty label
    // would make the finder meaningless.
    app.set_reveal_verb("Reveal in Explorer".into());
    let y_of = |label: &str| -> f32 {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, label)
            .next()
            .unwrap_or_else(|| panic!("menu row {label:?} is not mounted"))
            .absolute_position()
            .y
    };
    let count = |label: &str| {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, label).count()
    };

    app.set_compare(false);
    app.set_immersive(false);
    crate::photo_menu::set_facts(&app, |m| { m.plural = false; m.target = -1; m.idx = 3; });
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);

    // ── (1) the dev tool is off the photographer's right-click, on BOTH menus.
    assert_eq!(count("Show log file"), 0, "the log row has left the photo context menu");

    // ── (2) the file-ops group: [View EXIF · Reveal in Explorer], under the view group.
    let (immersive_y, exif_y, reveal_y) =
        (y_of("Immersive (fullscreen)"), y_of("View EXIF"), y_of(&app.get_reveal_verb()));
    assert!(
        immersive_y < exif_y,
        "View EXIF left the view group — it must sit BELOW its last row (immersive {immersive_y}, \
         exif {exif_y})"
    );
    assert!(
        exif_y < reveal_y,
        "…and IN-APP before the row that hands the user to another application (exif {exif_y}, \
         reveal {reveal_y})"
    );
    // …and still above Delete…, i.e. it did not fall out of the group entirely.
    assert!(reveal_y < y_of("Delete this photo…"), "the destructive row stays last");
    app.set_ctx_open(false);

    // ── THE TWIN takes the same category (the menus are twinned; a category that reached only one
    //    of them is the drift twinning exists to prevent).
    app.set_sel_ctx_idx(7);
    crate::photo_menu::show(&app, true);
    hover(&app, 600.0, 300.0);
    assert_eq!(count("Show log file"), 0, "…nor was one ever added to the twin");
    let (rot_y, texif_y, treveal_y) =
        (y_of("Rotate left"), y_of("View EXIF"), y_of(&app.get_reveal_verb()));
    assert!(rot_y < texif_y && texif_y < treveal_y, "the twin's [View EXIF · Reveal] pair, in order");
    assert!(
        texif_y > y_of("Select all"),
        "…and it really LEFT the twin's view/navigation group, where v0.8.159 had put it"
    );
    // The row "Open in viewer" is gone from the tile menu (the owner, 17 November 2026: "Remove \"Open in viewer\"
    // as it would be confusing to the user, why even put a one left click thing into the context menu"), in the
    // singular and the plural menu, with the clicked tile selected and not. A plain click on the tile opens the photo.
    // FALSIFIER (run): put the `MenuItem` with `text: @tr("falcon" => "Open in viewer")` back among the Review tile's menu's rows (`sctxmenu`).
    for (plural, selected) in [(false, false), (false, true), (true, true), (true, false)] {
        crate::photo_menu::set_facts(&app, |m| { m.plural = plural; m.tile_selected = selected; });
        hover(&app, 600.0, 300.0);
        assert_eq!(count("Open in viewer"), 0, "no \"Open in viewer\" row (plural {plural}, tile selected {selected})");
        assert!(count("Select all") >= 1, "CONTROL: the tile menu is mounted (plural {plural}, tile selected {selected})");
    }
    crate::photo_menu::set_facts(&app, |m| { m.plural = false; m.tile_selected = false; });
    app.set_sel_ctx_open(false);
}

/// v0.8.119 (design-sweep O2/Y55, O20/O22, Y52): lit-but-dead menu controls get the honest
/// grey. Each `enabled` now mirrors the guard its own handler already runs, so the surface and the
/// dispatch cannot disagree (L21) — that is the whole class this wave exists to close. (The wave's
/// fourth control was O35's "Copy path" row; v0.8.192 retired the menu it lived on, and its block
/// went with it — the same L21 guard is now `pathta.enabled` on the pill itself.)
///
/// FALSIFIER (L28): delete any of the remaining `enabled:` bindings and its block below fails. Bind the
/// Compare rows back to `root.film.length >= 2` (the pre-round predicate) and the count-0 block
/// still passes them, because the filmstrip model is a fixed-width virtualized WINDOW — which is
/// exactly why the old predicate was dead. Change `at-fit` to `root.zoom < 1.0` and the fit block
/// fails.
#[test]
fn menu_rows_are_grey_exactly_when_their_handler_would_refuse() {
    let app = boot();
    crate::photo_menu::set_facts(&app, |m| m.target = -1);
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);

    // ── O2/Y55: "Compare — send to A/B" refuses below two shots (on_sel_to_compare: `if len < 2 {
    //    return }`). The button in the title bar shares the predicate; both used to read the
    //    virtualized strip model, which is never shorter than five rows.
    app.set_count_all(0);
    hover(&app, 600.0, 300.0);
    assert!(!row_enabled(&app, "Compare — send to A (left)"), "0 shots: nothing to compare");
    app.set_count_all(1);
    hover(&app, 600.0, 300.0);
    assert!(!row_enabled(&app, "Compare — send to B (right)"), "1 shot: still nothing to compare");
    app.set_count_all(2);
    hover(&app, 600.0, 300.0);
    assert!(row_enabled(&app, "Compare — send to A (left)"), "2 shots: live");

    // ── O20/O22: the row is "Zoom to fit" now (on_pan_reset sets zoom 1.0 = FIT; 100% means 1:1
    //    everywhere else in this app, and the macOS View twin already said "Zoom to Fit"), and it
    //    is greyed at fit, where it does nothing at all.
    app.set_compare(false);
    app.set_zoom(1.0);
    hover(&app, 600.0, 300.0);
    assert!(!row_enabled(&app, "Zoom to fit"), "already at fit with pan 0 ⇒ a no-op");
    app.set_zoom(2.4);
    hover(&app, 600.0, 300.0);
    assert!(row_enabled(&app, "Zoom to fit"), "zoomed ⇒ the row has work to do");
    app.set_zoom(1.0);
    app.set_compare(true);
    hover(&app, 600.0, 300.0);
    assert!(row_enabled(&app, "Zoom to fit"), "compare stays live — pan-reset also clears cmp-pan");
    app.set_compare(false);
    app.set_ctx_open(false);

    // ── Y52: "Scroll to current" only re-centres surfaces that are on screen; both are toggleable
    //    from the very chip cluster this menu hangs off.
    app.set_sort_open(true);
    for (film, grid, want) in
        [(false, false, false), (true, false, true), (false, true, true), (true, true, true)]
    {
        app.set_film_visible(film);
        app.set_grid_open(grid);
        hover(&app, 600.0, 300.0);
        assert_eq!(
            row_enabled(&app, "Scroll to current"),
            want,
            "film-visible {film} / grid-open {grid}"
        );
    }
    app.set_sort_open(false);
    // (O35's "Copy path" row was measured here until v0.8.192 retired the title-bar path menu
    // outright — the pill copies on click now, and the empty-state guard that row carried is
    // `pathta.enabled`, measured in `the_path_pill_is_inert_while_there_is_no_folder`.)
}

/// v0.8.121 (Round-B fix F11 = audit A20, L5): the right-click menu can no longer climb off the top
/// of a short window. Y56's three new rows grew it 517px → 616px, and its y binding pinned only the
/// BOTTOM: once the menu is taller than the overlay the else-arm goes negative and EVERY right-click
/// parks it above the window edge, silently clipping the Rating stars and the new Flag/Reject/Unmark
/// rows, with no scroll and no indication anything is missing.
///
/// FALSIFIER (L28), corrected in v0.8.122 (M2) — the v0.8.121 text named two falsifiers that do
/// not fire, so the row was reporting more than it measured:
///  • **Block 2 (the cap)** — restore the menu shell's `context-height: body.preferred-height` (i.e. drop the
///    `min(…, root.height - 16px)` cap) and block 2 reddens by 156px on this window: the body
///    renders at its 616px natural height inside a 460px allowance.
///  • **Block 1 (the floor)** — this does NOT redden on that same edit, which is what v0.8.121
///    claimed. With the cap gone the bottom-pinning else-arm does go negative, but `max(0px, …)`
///    catches it and the menu parks flush at the overlay top (y = 0 ⇒ absolute 44), which is
///    exactly what block 1 asks for. The floor is unreachable WHILE the cap holds
///    (height <= parent.height − 16px ⇒ parent.height − height − 8px >= 8px), so block 1 is a
///    deliberate BELT row: it falsifies only when the floor AND the cap are both removed, and it
///    exists so that loosening the cap in future cannot silently re-open the off-the-top defect.
///  • **Block 3 (the cap is conditional)** — it pins the 616px NATURAL height, so applying the cap
///    unconditionally (e.g. `height: parent.height - 16px`) reddens it: a tall window must still
///    get the menu at full size with the Flickable inert. The v0.8.121 assert was only
///    `> the short-window height`, which an unconditional cap satisfies.
///  • **The overflow affordance (M5)** — delete the `PanelBottomFade` (or hand-roll a gradient
///    instead of instantiating the shared component) and block 3b reddens; position it inside
///    the shell's `flick`, where it would scroll away with the content, and its bottom-edge assert
///    reddens. A gradient's OPACITY is not readable from the element tree, so — exactly as the
///    EXIF fade row does (v0.8.116) — blocks 4 and 3c assert the INPUT to `more` instead: the
///    scrolled body is taller than its viewport on the short window and equal to it on the tall
///    one, which makes the shipped expression true and false BY CONSTRUCTION. Binding
///    `more: true` therefore does NOT redden this row, and this doc does not claim it does.
#[test]
fn the_context_menu_never_climbs_off_the_top_of_a_short_window() {
    let app = boot();
    // Shorter than the menu's own 616px body — a 1080p laptop at 175% boots ~543px, and the
    // window's deliberate `min-height: 400px` permits a quarter-snap well below that.
    app.window().set_size(slint::LogicalSize::new(900.0, 520.0));
    app.set_immersive(false);
    crate::photo_menu::show(&app, false);
    app.set_ctx_x(200.0);
    app.set_ctx_y(300.0); // a cursor well down the stage — the worst case for the old clamp
    hover(&app, 450.0, 300.0); // the rig's layout-solve idiom
    // v0.8.131 (F-P2 rule 5): keyed on the ELEMENT ID. Both context menus start at 224px, so a
    // width finder no longer discriminates between them — and a finder that can silently pick the
    // wrong panel is a test that measures the wrong thing without saying so.
    let panel = crate::test_rig::find(&app, "MainWindow::ctxmenu / MenuPanel::panel").into_iter()
        .next()
        .expect("the mounted photo ctx-menu GlassPanel");
    let top = panel.absolute_position().y;
    let h = panel.size().height;

    // ── (1) the floor: the menu starts at or below the overlay's own top (the 44px title bar) ──
    assert!(
        top >= 43.5,
        "the menu must never be drawn above the overlay it lives in (top {top}, overlay starts at 44)"
    );

    // ── (2) the cap: it fits inside the overlay, so nothing spills past the bottom either ──
    let overlay_h = 520.0 - 44.0;
    assert!(
        h <= overlay_h - 16.0 + 0.5,
        "the body is capped to the overlay minus its 8px margins (height {h}, overlay {overlay_h})"
    );

    // ── (3b) v0.8.122 (M5): the short window is the OVERFLOW state, so the menu wears the house
    //     panel-bottom gradient — the shared component, on the scroll body's own bottom edge. The
    //     `more:` input is asserted below; a gradient's opacity is not readable from the element
    //     tree (the EXIF fade row's precedent, v0.8.116).
    let ctxflick = || {
        crate::test_rig::find(&app, "MainWindow::ctxmenu / MenuPanel::flick").into_iter()
            .next()
            .expect("the ctx menu's scroll body is mounted")
    };
    let ctxfade = || {
        crate::test_rig::find(&app, "MainWindow::ctxmenu / MenuPanel::fade").into_iter()
            .next()
            .expect("the ctx menu's PanelBottomFade — the SHARED component, not a hand-rolled twin")
    };
    let (fade, fl) = (ctxfade(), ctxflick());
    assert_eq!(fade.absolute_position().x, fl.absolute_position().x, "the fade spans the scroll body");
    assert_eq!(fade.size().width, fl.size().width, "…exactly, not a hand-sized rectangle");
    assert!(
        (fade.absolute_position().y + fade.size().height
            - (fl.absolute_position().y + fl.size().height))
            .abs()
            < 0.01,
        "the fade sits ON the body's bottom edge (the events-panel geometry verbatim)"
    );
    // ── (4) …and it is OVERFLOW-gated, so it can never become a permanent smudge. `more:` reads
    //     `viewport-height + viewport-y > height`, and `viewport-height` IS the shell's `body.
    //     preferred-height` — so measure that pair. Here the body really does continue below the clip edge.
    let ctxbox = || {
        crate::test_rig::find(&app, "MainWindow::ctxmenu / MenuPanel::body").into_iter()
            .next()
            .expect("the ctx menu's scrolled body is mounted")
    };
    assert!(
        ctxbox().size().height > fl.size().height + 1.0,
        "the short window must actually clip the menu (body {}px in a {}px viewport) — else the \
         `more` gate below proves nothing",
        ctxbox().size().height,
        fl.size().height
    );

    // ── (3) and on a NORMAL window nothing changed: the menu is its full NATURAL height ──
    // v0.8.184 (D1/P1): 760 -> 846px. The menu gained the CULL-HISTORY GROUP — two
    // MenuItems (Undo / Redo) at 33px each and the two MenuSeps that fence them off as
    // their own group at 10px each (7px rule + the body's 3px gap). 66 + 20 = 86.
    // v0.8.159 (B2, RULING Q19): 727 -> 760px. The menu gained the universal "View EXIF" row —
    // one MenuItem (30px) plus the body's 3px gap, the same 33px every added row costs here.
    // v0.8.158 (B1a, RULING Q31): 692 -> 727px. The menu gained the SUBJECT HEADER + its rule
    // at the top (32 + 3 + 7 + 3 = 45px) and LOST the rule under the rating row (7 + 3 = 10px),
    // because the ruling moves the rating row into the flag/reject category. Net +35px, re-pinned
    // rather than loosened for the reason the v0.8.129 note below states.
    // v0.8.134 (ORANGE-2): 682 -> 692px. The menu gains the SEPARATOR under its rating row that
    // its twin (the Selection-tile menu) got with its own star row in v0.8.133 — 7px of MenuSep
    // plus the body's 3px gap. The two menus are twinned and differed by exactly this one rule.
    // v0.8.130 (W2-4): 649 -> 682px. The menu grew ONE MORE row -- the folder-scoped
    // "Select new / edited" -- for the same 33px (a MenuItem plus the body's 3px gap).
    // v0.8.129 (W1-5): 616 -> 649px. The menu grew ONE row (the counted "Clear selection"), and a
    // MenuItem plus the body's 3px gap is 33px. The number is RE-PINNED rather than loosened,
    // because pinning it is what makes this a measurement: the row exists to catch the menu
    // silently growing past what its one-sided y-binding can place, which is what happened in
    // v0.8.120 and cost the F11 clamp.
    // v0.8.122 (M2): pinned to the number, not merely "> the capped height". The v0.8.121 assert
    // (`panel2.size().height > h`) passes under an UNCONDITIONAL cap too — 740px on this window is
    // greater than 460px — so it did not measure the thing its own falsifier claimed.
    // v0.8.159 (B2): 800 -> 950px TALL. The 760px menu no longer FITS an 800px window (the cap is
    // `parent.height - 16` on an overlay that starts 44px down = 740px), so at 800 this block would
    // have measured the cap and called it the natural height — the exact confusion M2 removed.
    // The window is the variable here, not the claim: the whole point of (3) is a window tall
    // enough for the cap to be inert.
    // 30 November 2026: 950 -> 1000px TALL, the menu's 922px no longer fits a 950px window's 890 cap.
    app.window().set_size(slint::LogicalSize::new(1200.0, 1000.0));
    hover(&app, 600.0, 300.0);
    let panel2 = crate::test_rig::find(&app, "MainWindow::ctxmenu / MenuPanel::panel").into_iter()
        .next()
        .expect("the ctx-menu GlassPanel on the full-size window");
    let h2 = panel2.size().height;
    // v1.0.0-rc (queue item 27, sheet 2.1 B7): 846 -> 879px. The menu gained ONE row in the state
    // this block drives (`ctx-plural` false): "Select all", a MenuItem plus the body's 3px gap = the
    // same 33px every added row has cost here since v0.8.129. The PLURAL state gains a second
    // ("Delete 12 photos…") and is 912; both are pinned by
    // `both_context_menus_fit_the_minimum_window_and_pin_their_naturals`, which also measures the
    // 400px window this file has never had a menu row below. RE-PINNED rather than loosened, for the
    // reason the v0.8.129 note above states.
    // 30 November 2026: +43 on every menu and scope, the row "Copy path" after Select all (33) and the separator under it (10).
    assert!(
        (h2 - 922.0).abs() < 1.0,
        "a tall window renders the menu at its 922px natural height — the cap is CONDITIONAL and \
         the absorber is inert there (got {h2}px)"
    );
    assert!(h2 > h, "…which is taller than the capped body the short window got ({h}px)");
    // ── (3c) …and with nothing to scroll, `more` is false BY CONSTRUCTION: the scrolled body and its
    // viewport are the same height, so `viewport-height > height` cannot hold. That is the "never
    // a permanent veil" half of the owner's rule.
    let fl2 = ctxflick();
    assert!(
        (fl2.size().height - ctxbox().size().height).abs() < 0.5,
        "a menu that FITS has nothing below its clip edge, so the gradient can never veil it \
         (viewport {}px, body {}px)",
        fl2.size().height,
        ctxbox().size().height
    );
    app.set_ctx_open(false);
}

/// v0.8.131 (F-P2 rule 3 + J2) — THE SELECTION-TILE MENU'S GEOMETRY, the twin of the photo menu's.
///
/// That menu grew to 15 items + 5 separators this round with NO floor, NO height cap and NO
/// Flickable, while its `y` binding pins only the BOTTOM: on any window shorter than the menu the
/// else-arm goes negative and every right-click parks it above the window edge, silently clipping
/// the top rows off-screen. Its sibling got exactly this fix in v0.8.121 and the re-pinned rig row
/// covered only the sibling — so this row is the missing half, with the coordinate-space
/// correction the port needs (`sel-ctx-y` is WINDOW coords, so `- parent.y` survives in both arms).
///
/// It doubles as J2's falsifier: the menu has TWO natural heights now, one per scope, and both are
/// pinned. Un-gate the three bulk rows (drop the `if root.ctx-tile-selected`) and the unselected
/// height rises to the selected one.
///
/// v0.8.133 (C-2): both naturals move by 45px — the menu gains the RATING STAR ROW (a 32px row + the
/// body's 3px gap) and the separator under it (7px + 3px). MEASURED, then pinned: 628px selected /
/// 562px not (v0.8.158 / B1a: +35px each — the subject header and its rule, less the rule that
/// used to fence the rating row off from the mark verbs it now sits with; v0.8.159 / B2:
/// +33px more each — the universal "View EXIF" row, one MenuItem plus the body's 3px gap). The scroll break-even moves with them: the cap is `parent.height - 16` and the overlay
/// starts at the 44px title bar, so the selected menu now needs a 653px window to render whole,
/// which is what the F-P2 cap + Flickable exist to absorb below.
///
/// FALSIFIER (L28): drop the `max(0px, …)` floor and the short-window row reddens (the menu is
/// drawn above the overlay); drop the `min(…, parent.height - 16px)` cap and the height row
/// reddens; drop the `- parent.y` term from either arm and the anchor row reddens by ~44px.
#[test]
fn the_selection_tile_menu_never_climbs_off_the_top_of_a_short_window() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(900.0, 520.0));
    app.set_immersive(false);
    app.set_count_selected(12);
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = true); // the widest scope: the counted rows are mounted
    // v1.0.0-rc (item 27, B4): …and `ctx-plural` is what they mount ON now. `ctx-tile-selected` stays
    // set because `ctx-rate-armed` and the star pill still read it — the two are set together here
    // exactly as `on_ctx_populate` publishes them together.
    crate::photo_menu::set_facts(&app, |m| m.plural = true);
    crate::photo_menu::show(&app, true);
    app.set_sel_ctx_x(200.0);
    app.set_sel_ctx_y(400.0); // a cursor well down the window — the worst case for the old clamp
    hover(&app, 450.0, 300.0);
    let panel = || {
        crate::test_rig::find(&app, "MainWindow::sctxmenu / MenuPanel::panel").into_iter()
            .next()
            .expect("the mounted Selection-tile ctx menu")
    };
    let (top, h) = (panel().absolute_position().y, panel().size().height);

    // (1) THE FLOOR: never drawn above the overlay it lives in (which starts at the 44px title bar).
    assert!(top >= 43.5, "the menu must never climb above its overlay (top {top})");
    // (2) THE CAP: it fits inside the overlay, so nothing spills past the bottom either.
    let overlay_h = 520.0 - 44.0;
    assert!(h <= overlay_h - 16.0 + 0.5, "capped to the overlay minus its 8px margins (height {h})");
    // (3) …and the short window really is the OVERFLOW state, so the gate below proves something.
    let flick = || {
        crate::test_rig::find(&app, "MainWindow::sctxmenu / MenuPanel::flick").into_iter()
            .next()
            .expect("the menu's scroll body is mounted")
    };
    let body = || {
        crate::test_rig::find(&app, "MainWindow::sctxmenu / MenuPanel::body").into_iter()
            .next()
            .expect("the menu's scrolled body is mounted")
    };
    assert!(
        body().size().height > flick().size().height + 1.0,
        "the short window must actually clip the menu (body {}px in a {}px viewport)",
        body().size().height,
        flick().size().height
    );
    // (4) the shared bottom fade sits ON the scroll body's edge — the events-panel geometry.
    let fade = crate::test_rig::find(&app, "MainWindow::sctxmenu / MenuPanel::fade").into_iter()
        .next()
        .expect("the menu's PanelBottomFade — the SHARED component, not a hand-rolled twin");
    let fl = flick();
    assert_eq!(fade.absolute_position().x, fl.absolute_position().x, "the fade spans the scroll body");
    assert_eq!(fade.size().width, fl.size().width, "…exactly, not a hand-sized rectangle");
    assert!(
        (fade.absolute_position().y + fade.size().height - (fl.absolute_position().y + fl.size().height)).abs() < 0.01,
        "the fade sits ON the body's bottom edge"
    );

    // (5) ON A TALL WINDOW nothing is capped and BOTH natural heights are pinned — the J2 pair.
    // v0.8.184 (D1/P1): 800 -> 900px TALL. At 770px natural the selected menu no longer fits an
    // 800px window (cap = 800 - 44 - 16 = 740), so this block would have measured the CAP and
    // called it the natural height — the exact confusion the v0.8.122 M2 note removed.
    // v1.0.0-rc (item 27): 900 -> 1000px, and block (6) is why rather than block (5). At 836px the
    // plural menu still fits a 900px cap (840), but the ANCHOR block below asks the menu to open AT
    // a cursor 100px down the window, and the y binding pins the BOTTOM: with an 803px body the
    // else-arm takes over at 900 (856 - 803 - 8 = 45) and the menu is placed correctly and 11px
    // above the cursor. The window is the variable, not the claim — the v0.8.159 rule at the twin.
    app.window().set_size(slint::LogicalSize::new(1200.0, 1000.0));
    app.set_sel_ctx_y(100.0);
    hover(&app, 600.0, 300.0);
    let h_sel = panel().size().height;
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = false); // the clicked tile is NOT in the selection
    crate::photo_menu::set_facts(&app, |m| m.plural = false);
    hover(&app, 600.0, 300.0);
    let h_plain = panel().size().height;
    // PINNED to the numbers, not merely ordered — pinning is what makes this a measurement (the
    // v0.8.122 M2 lesson): the row exists to catch this menu silently growing past what its
    // y-binding can place, and "taller than the other one" passes under an unconditional cap too.
    // v0.8.184 (D1/P1): +76px on BOTH scopes. The twin gained the same two history rows
    // (33px each) plus ONE new MenuSep (10px) — its leading separator is the bulk trio's
    // own, because a second one there would be a Sep-Sep run. The rows are ungated, so
    // the scope difference below is untouched.
    // v0.8.169 (item 5): 661 -> 694 and 562 -> 595. The menu gained the "Select" row on both
    // scopes — one MenuItem plus the body's 3px gap = the same 33px every added row costs here.
    // Item 2 moved "View EXIF" WITHIN this menu (view/navigation group -> beside `reveal-verb`),
    // which is why the move contributes nothing: a row that changes group changes no height. The
    // numbers are RE-PINNED rather than loosened, for the reason stated below.
    // v1.0.0-rc (queue item 27, sheet 2.1 B1 ii + B4 + B7): 770 -> 836 and 671 -> 803, and the SCOPE
    // predicate moved with them. The counted rows now mount on `ctx-plural` (B4: "counted rows only
    // from two selected"), so this block drives that property rather than `ctx-tile-selected` alone;
    // the plural scope gains "Select all" (+33) and the fourth counted row "Unmark N" (+33), and the
    // single scope gains "Select all" (+33) and the three single mark rows the `!ctx-plural` arm now
    // carries (+99, and without them a one-photo selection would have no way to flag from its own
    // tile menu). The gap between the scopes is therefore 33px — the fourth counted row against the
    // three singles — where it used to be the whole trio's 99.
    // v1.0.0-rc TAIL (item 27, skeptic R1): the numeral was 20 and the scope mounts 21 —
    // `73 + 33N + 10S` with S = 7 gives N = 21 for 836, and N = 20 is 803, which is the SINGLE
    // line's value one row down. Counted by hand too: 11 ungated MenuItems + 10 plural-gated
    // (3 copy · 4 mark · 2 rotate · 1 reveal) = 21, against 11 + 9 (3 copy · 3 mark · 2 rotate ·
    // 1 reveal) = 20 on the single arm. A wrong decomposition is what makes the next reader
    // re-derive the height instead of re-running the row (D-V3).
    // 17 November 2026: 836 -> 803 and 803 -> 770. The row "Open in viewer" left the menu (the owner: "Remove
    // \"Open in viewer\""), one ungated MenuItem: 33px less on both scopes, 20 rows plural and 19 single. The
    // 1000px window above still holds both.
    // 30 November 2026: +43 on every menu and scope, the row "Copy path" after Select all (33) and the separator under it (10).
    assert!((h_sel - 846.0).abs() < 1.0, "tile PLURAL: 21 rows + 8 seps + the star row + the B1a header = 846px (got {h_sel})");
    assert!((h_plain - 813.0).abs() < 1.0, "tile SINGLE: 20 rows + 8 seps + the star row + the B1a header = 813px — the counted four unmount and the three singles mount (got {h_plain})");
    // v0.8.133 (C-2): the star row is on BOTH scopes — it is the only cull verb this menu has, and a
    // tile outside the selection still needs it. So the +45px lands on both naturals, and the gap
    // between them stays exactly the three bulk rows.
    assert!((h_sel - h_plain - 33.0).abs() < 1.0, "the scope difference is the fourth counted row against the three singles");
    assert!(h_sel > h, "…and both exceed the capped body the short window got ({h}px)");
    // (6) the anchor lands at the cursor in WINDOW coords — the correction the port needed.
    assert!(
        (panel().absolute_position().y - 100.0).abs() < 0.5,
        "the menu opens AT the cursor (got {})",
        panel().absolute_position().y
    );
    app.set_sel_ctx_open(false);
}

/// A selected Review tile in the photo view. MenuItem does not elide its text. If the
/// body outgrows the panel it carries the Rating row's host past the edge with it.
#[test]
fn every_selection_menu_label_fits_inside_the_glass() {
    use crate::support::ManifestState;
    let app = boot();
    app.set_count_all(2000);
    app.set_sel_ctx_x(200.0);
    app.set_sel_ctx_y(100.0);
    crate::photo_menu::show(&app, true);
    for glass in [false, true] {
        app.set_glass_on(glass);
        for count in [1, 12, 1234] {
            app.set_count_selected(count);
            for state in [ManifestState::Ok, ManifestState::Absent, ManifestState::Unreadable] {
                let label = crate::support::select_new_edited_label(state);
                crate::photo_menu::set_facts(&app, |m| {
                    m.tile_selected = true;
                    m.plural = count > 1;
                    m.rate_label = crate::support::ctx_rate_label(m.plural, count as usize).into();
                    m.sel_new_label = label.as_str().into();
                });
                hover(&app, 600.0, 300.0);
                let part = |id| crate::test_rig::find(&app, id).into_iter().next().expect("mounted menu part");
                let panel = part("MainWindow::sctxmenu / MenuPanel::panel");
                let right = panel.absolute_position().x + panel.size().width;
                // Measure every mounted Text in the panel's band, including rows with shortcuts.
                let mut worst = 0.0f32;
                let mut n = 0;
                for t in i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "Text") {
                    let p = t.absolute_position();
                    if p.x < panel.absolute_position().x || p.x > right {
                        continue;
                    }
                    if p.y < panel.absolute_position().y || p.y > panel.absolute_position().y + panel.size().height {
                        continue;
                    }
                    n += 1;
                    worst = worst.max(p.x + t.size().width);
                }
                assert!(n >= 12, "the menu's rows are mounted (found {n} labels) for {label:?}");
                // "Rate 1234" needs more room than even the unreadable label. The larger need wins.
                let expected = match (count, state) {
                    (1234, _) => 240.0,
                    (_, ManifestState::Unreadable) => 234.0,
                    _ => 224.0,
                };
                assert_eq!(panel.size().width, expected, "{label:?}, glass {glass}, {count} selected");
                assert!(worst <= right - 10.0, "{label:?} ({glass}, {count}): label ends at {worst}, glass at {right}");
                if state == ManifestState::Unreadable {
                    let host = part("MainWindow::sctxmenu / PhotoMenuRow::ratehost");
                    let end = host.absolute_position().x + host.size().width;
                    assert!(end <= right - 3.0, "glass {glass}, {count} selected: Rating host ends at {end}, panel at {right}");
                }
            }
        }
    }
    app.set_sel_ctx_open(false);
}

/// v0.8.134 (ORANGE-2) - **ONE MENU, ONE SCOPE - AND THE STAR ROW IS PART OF THE MENU.**
///
/// v0.8.131 (J2) closed "two scopes in one menu" on the three counted bulk rows: right-clicking an
/// UNSELECTED tile beside a 12-photo selection used to offer "Flag 12 photos" directly under "Open
/// in viewer", with the photograph under the cursor in neither scope. v0.8.133 then gave BOTH
/// twinned menus a rating row and armed it on `bulk-actions-armed` ALONE - so the same menu, on the
/// same unselected photograph, showed a GLOWING five-star row one row above the fence, and clicking
/// a star asked about the twelve.
///
/// The arm carries the target term now. The row itself STAYS MOUNTED either way, because unarmed it
/// is the single-photo rating control - the one cull verb the tile menu has - so only its armed arm
/// gates and neither menu's height moves. That is asserted here rather than assumed: an `if` on the
/// row would have been the cheap fix and would have changed both menus' geometry under the F-P2
/// clamp, which is exactly what the C-2 pins exist to catch.
///
/// `ctx-tile-selected` answers this for BOTH menus: `on_ctx_populate` computes it from the RESOLVED
/// target (the clicked tile or thumb, or the CURRENT shot when the stage is right-clicked with
/// idx -1), and all five open sites call that one populate.
///
/// FALSIFIER (L28): drop `&& root.ctx-tile-selected` from `ctx-rate-armed` and block 1's
/// disagreement row reddens (that is the defect itself, restored); mount-gate either star row on
/// `ctx-rate-armed` instead of gating only its armed arm, and block 2 reddens by the row's 35px.
#[test]
fn the_ctx_star_rows_arm_only_on_a_photo_inside_the_selection() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
    app.set_immersive(false);
    app.set_compare(false);

    // ── (1) THE ADDED TERM, as a differential. `bulk-actions-armed` holds throughout, so a row
    //     that still read it alone could not pass.
    app.set_count_selected(12);
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = true);
    assert!(app.get_bulk_actions_armed(), "premise: 12 selected in the bare view arms the explicit surfaces");
    assert!(crate::photo_menu::rate_armed(&crate::photo_menu::facts(&app), &app.get_menu_live()), "a photo INSIDE the selection: the star row rates the twelve");
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = false);
    assert!(app.get_bulk_actions_armed(), "...and the explicit-surface predicate is STILL true here");
    assert!(
        !crate::photo_menu::rate_armed(&crate::photo_menu::facts(&app), &app.get_menu_live()),
        "a photo OUTSIDE the selection: the star row is the single-photo control, not a 12-photo one"
    );
    // The dormancy pair rides in through `bulk-actions-armed`, so the target term cannot resurrect it.
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = true);
    app.set_compare(true);
    assert!(!crate::photo_menu::rate_armed(&crate::photo_menu::facts(&app), &app.get_menu_live()), "compare: dormant (A-2), whatever the target is");
    app.set_compare(false);
    app.set_immersive(true);
    assert!(!crate::photo_menu::rate_armed(&crate::photo_menu::facts(&app), &app.get_menu_live()), "immersive: dormant (A-3)");
    app.set_immersive(false);
    app.set_count_selected(0);
    assert!(!crate::photo_menu::rate_armed(&crate::photo_menu::facts(&app), &app.get_menu_live()), "an empty selection arms nothing, and the target term cannot either");

    // ── (2) THE ROW STAYS MOUNTED. The photo menu's natural height is IDENTICAL in both scopes -
    //     the star row is there for the single photograph too, and only its arm changed.
    app.set_count_selected(12);
    crate::photo_menu::show(&app, false);
    app.set_ctx_x(200.0);
    app.set_ctx_y(100.0);
    let h = |app: &ui::MainWindow| {
        hover(app, 600.0, 300.0);
        crate::test_rig::find(app, "MainWindow::ctxmenu / MenuPanel::panel").into_iter()
            .next()
            .expect("the mounted photo ctx-menu GlassPanel")
            .size()
            .height
    };
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = true);
    let armed_h = h(&app);
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = false);
    let plain_h = h(&app);
    assert!(
        (armed_h - plain_h).abs() < 0.51,
        "the star row is mounted in BOTH scopes - the menu is {armed_h}px armed and {plain_h}px not"
    );
    app.set_ctx_open(false);
    app.set_count_selected(0);
}

/// v0.8.136 (V3, OWNER RULING) — **NO STAR CARRIES A HALO; THE CLUSTER CARRIES A LINE.**
///
/// Three waves tried to make a Slint drop-shadow behave like an outline traced around a five-point
/// star. v0.8.130 hung the shadow on the Star's root box — five 36px lozenges against an 18px pitch,
/// merged into the container slab section 4 forbids. v0.8.133 moved it onto a circular carrier the
/// size of the glyph. v0.8.135 painted a glyph-shaped occluder between carrier and star so the
/// halo's saturated core stopped washing the glyph it was decorating. The owner's third feel-test
/// ended the sequence: "too much and are in a weird circle shape instead of star, and the new
/// opaque fill is kind of ugly so remove these glow". A drop-shadow paints the CASTER'S BOX; a star
/// is not a box and never becomes one, so the affordance is DELETED rather than re-tuned a fourth
/// time — `carrier`, `bgpath`, `Star.glow`, `Star.bg`, and the `Theme.glow-star` token with them.
///
/// v0.8.136 replaced the halo with one `StarGlowLine` under the cluster. THE OWNER LOOKED AT IT
/// ONCE: "too bright... I want a simpler and more consistent design". So v0.8.137 (W2) retires the
/// underline in turn and puts the cluster on a PILL — the shape this app already uses to say "this
/// control is armed", which is what "more consistent" names.
///
/// The pill is the interesting case for a rig, because it is defined as much by what it must NOT do
/// as by what it paints:
///  - it is PRESENT IN BOTH STATES, transparent when unarmed, because its horizontal padding is
///    what holds the cluster's position. Mount-gating it (the underline's own idiom, L4) would slide
///    five stars 8px sideways on every arm and disarm, and "the stars must not move" is the half the
///    owner asked for by name.
///  - it therefore has to be measured by its ARMED-ness and its layout space, not by its existence —
///    which is exactly the assert `find_by_element_id(...).count() == 0` can no longer make.
///
/// FALSIFIER (L28), each measured and each named with the state it fires in:
///  - Re-add `carrier :=` or `bgpath :=` to `Star` and block 1 reddens (the live tree).
///  - THE SHARP ONE, for the rule this design turns on: reserve the flanks only while armed
///    (`width: starbox.preferred-width + (root.armed ? 2 * Theme.space-2 : 0px)`) and block 3
///    reddens with "arming moved the stars by (16, 0)px" — 16 and not 8 because the cell is
///    right-anchored in the row, so the whole padding comes off its left edge. That number IS the
///    owner's "the stars must not move", measured.
///  - Mount-gate the pill (`if root.armed : pill := StarBulkPill`) and this row also reddens, but
///    at the ARMED element lookup in block 2 rather than on a geometry number — a conditional
///    element stops resolving under `find_by_element_id` here. Recorded as it behaves, not as it
///    would read better: the row above is the one that pins the shift.
///  - Drop the `2 * Theme.space-2` from CullStarCell's width entirely and block 2's symmetry/flank
///    row reddens: the pill would be flush with the cluster and stop being a pill around it.
///  - Give either menu's star row extra height to "make room for the pill" and block 5's pinned
///    naturals redden by that amount.
///    The PAINT is still not pinnable — Slint exposes no fill or shadow readback and this rig renders
///    nothing — so the face, the halo and the radius are not checked here. Said, rather than implied
///    covered. (v0.8.138, X5: the owner looked at the shipped pill, `Theme.hover-flat` #3a3a3a, and
///    called it too bright, so the face is `Theme.block` #262626 now, only while armed — a quieter
///    member of the same token family, nothing minted.)
#[test]
fn the_star_glow_is_retired_and_the_plural_signal_is_one_pill() {
    let app = boot();
    // v0.8.184 (D1/P1): 900 -> 1000px tall. The photo menu is 846px natural now and a 900px
    // window caps it at 840 — this block re-verifies NATURALS, so the cap must stay inert.
    app.window().set_size(slint::LogicalSize::new(1400.0, 1000.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(true);
    app.set_info_min(false);

    app.set_count_selected(12);
    hover(&app, 700.0, 400.0);
    for dead in ["Star::carrier", "Star::bgpath"] {
        assert_eq!(
            i_slint_backend_testing::ElementHandle::find_by_element_id(&app, dead).count(),
            0,
            "{dead} is mounted in a live armed row"
        );
    }

    // ── (2) THE EXIF ROW: the pill WRAPS the cluster, symmetrically, at the button height. ─────
    let starbox = || {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CullStarCell::starbox")
            .find(|e| e.size().width > 1.0)
            .expect("the cull row's star cluster")
    };
    let cull_row = || {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::cullrow")
            .next()
            .expect("the EXIF panel's cull row")
    };
    let cull_pill = || {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CullStarCell::pill")
            .find(|e| e.size().width > 1.0)
            .expect("the cull row's star pill")
    };
    let armed_stars = starbox().absolute_position();
    let armed_rowh = cull_row().size().height;
    let (pp, ps) = (cull_pill().absolute_position(), cull_pill().size());
    let (sp, ss) = (armed_stars, starbox().size());
    // The pad is READ from the shipped geometry on both flanks and asserted EQUAL, rather than
    // compared to an 8 literal: that catches a one-sided padding (which still "wraps") as well as a
    // changed token, and it is the property the eye actually reads.
    let pad_l = sp.x - pp.x;
    let pad_r = (pp.x + ps.width) - (sp.x + ss.width);
    assert!(
        (pad_l - pad_r).abs() < 0.51,
        "the pill must wrap the cluster SYMMETRICALLY (left {pad_l}, right {pad_r})"
    );
    assert!(
        pad_l > 4.0,
        "…with real flanks, not a hairline (got {pad_l}px) — a pill flush with the glyphs is not a pill"
    );
    // 26px is the CullButton height: armed, the star cell and the two counted buttons are three
    // pills of one height on one line, which is the whole point of choosing this shape.
    assert!((ps.height - 26.0).abs() < 0.51, "the pill is the CullButton's own 26px (got {})", ps.height);
    assert!(
        (pp.y + ps.height / 2.0 - (sp.y + ss.height / 2.0)).abs() < 0.51,
        "…and it is centred on the cluster (pill mid {}, cluster mid {})",
        pp.y + ps.height / 2.0,
        sp.y + ss.height / 2.0
    );

    // ── (3) UNARMED: the face goes, THE SPACE STAYS, and nothing moved. ────────────────────────
    app.set_count_selected(0);
    hover(&app, 700.0, 400.0);
    assert!(!app.get_bulk_actions_armed(), "the row is single-photo again");
    let plain_stars = starbox().absolute_position();
    // THE ROW THE MOUNT-GATE FALSIFIER FIRES ON, and it is FIRST on purpose: mount-gating the pill
    // makes the element lookup below panic, which would redden this test on a missing handle rather
    // than on the defect. The stars' own position is the thing the owner ruled about, so it is what
    // the mutation must report — `if root.armed : pill := …` fails here with (8, 0), the padding the
    // cell stops reserving.
    assert!(
        (plain_stars.x - armed_stars.x).abs() < 0.01 && (plain_stars.y - armed_stars.y).abs() < 0.01,
        "arming moved the stars by ({}, {})px — the pill reserves its padding in BOTH states \
         precisely so it cannot",
        (plain_stars.x - armed_stars.x).abs(),
        (plain_stars.y - armed_stars.y).abs()
    );
    // …and the pill is still MOUNTED (paint that turned transparent, not an element that left),
    // holding exactly the same layout space it held armed.
    let (pp2, ps2) = (cull_pill().absolute_position(), cull_pill().size());
    assert!(
        (ps2.width - ps.width).abs() < 0.01 && (pp2.x - pp.x).abs() < 0.01,
        "the pill's LAYOUT SPACE must be identical unarmed (was {}w at {}, now {}w at {}) — \
         mount-gating it is what moves the stars",
        ps.width,
        pp.x,
        ps2.width,
        pp2.x
    );
    assert!(
        (cull_row().size().height - armed_rowh).abs() < 0.01,
        "the EXIF row changed height by {}px between armed and not",
        (cull_row().size().height - armed_rowh).abs()
    );

    // ── (4) BOTH CONTEXT MENUS wear the same line on the same predicate. ───────────────────────
    app.set_count_selected(12);
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = true);
    app.set_ctx_x(200.0);
    app.set_ctx_y(120.0);
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);
    assert!(crate::photo_menu::rate_armed(&crate::photo_menu::facts(&app), &app.get_menu_live()), "the photo menu's star row is plural");
    let menu_pill = |id: &str, cluster: &str| {
        let l = crate::test_rig::find(&app, id).into_iter()
            .find(|e| e.size().width > 1.0)
            .unwrap_or_else(|| panic!("{id} is mounted while armed"));
        let c = crate::test_rig::find(&app, cluster).into_iter()
            .find(|e| e.size().width > 1.0)
            .unwrap_or_else(|| panic!("{cluster} is mounted"));
        let (lp, ls) = (l.absolute_position(), l.size());
        let (cp, cs) = (c.absolute_position(), c.size());
        let (pad_l, pad_r) = (cp.x - lp.x, (lp.x + ls.width) - (cp.x + cs.width));
        assert!(
            (pad_l - pad_r).abs() < 0.51 && pad_l > 4.0,
            "{id}: the pill wraps its cluster symmetrically with real flanks (left {pad_l}, right {pad_r})"
        );
        assert!(
            (lp.y + ls.height / 2.0 - (cp.y + cs.height / 2.0)).abs() < 0.51,
            "{id}: the pill is centred on its cluster ({} vs {})",
            lp.y + ls.height / 2.0,
            cp.y + cs.height / 2.0
        );
        assert!((ls.height - 26.0).abs() < 0.51, "{id}: the same 26px pill as the EXIF row (got {})", ls.height);
    };
    menu_pill("MainWindow::ctxmenu / PhotoMenuRow::starpill", "MainWindow::ctxmenu / PhotoMenuRow::stars");

    // ── (5) …AND NEITHER MENU GREW. The pill lives in slack the 32px star row already had: a 24px
    // Star is 22px tall, centred in 32 => the cluster spans y 5..27, and a 26px pill centred in the
    // same 32 spans 3..29 — inside the row either way. So the F-P2 / C-2 naturals are RE-VERIFIED
    // here, not re-pinned — which is the honest outcome and the one worth pinning, because a future
    // placement that needs a slot instead of slack has to move these numbers and will be caught
    // doing it. (The pill's 6px halo DOES bloom into the 3px inter-row gap; that is paint, not
    // layout, and no height moves for it.)
    let ctxh = crate::test_rig::find(&app, "MainWindow::ctxmenu / MenuPanel::panel").into_iter()
        .next()
        .expect("the photo ctx menu")
        .size()
        .height;
    // v0.8.169 (items 3+5): UNCHANGED at 760, and that is arithmetic rather than luck — the wave
    // REMOVED "Show log file" (−33px) and ADDED "Select" (+33px) on this menu, and moving
    // "View EXIF" between two existing groups costs nothing. Which is exactly why the wave also
    // ships `view_exif_sits_with_reveal_and_the_log_row_has_left_the_menu`: a height pin is blind
    // to both structural changes, so those are measured by POSITION there.
    // v0.8.184 (D1/P1): 760 -> 846 — the cull-history group (2 rows + 2 seps). Re-pinned here as
    // well as at its own row, because a height pin held in two places catches a drift in either.
    // v1.0.0-rc (item 27): 846 -> 879 — the "Select all" row (B7). RE-PINNED here as well as at its
    // own row, because a height held in two places catches a drift in either.
    // 30 November 2026: +43 on every menu and scope, the row "Copy path" after Select all (33) and the separator under it (10).
    assert!((ctxh - 922.0).abs() < 1.0, "the photo menu keeps its natural height, B1a header + B2 View EXIF + the history group + B7 Select all + Copy path included (got {ctxh})");
    app.set_ctx_open(false);

    review_panel(&app, sel_rows_marked(2, false, false));
    // 30 November 2026: the panel's rig leaves a 900px window, whose 840 cap the tile menu's 846 (with "Copy path") no
    // longer fits: 1000px, so the naturals below are naturals.
    app.window().set_size(slint::LogicalSize::new(1400.0, 1000.0));
    app.set_sel_ctx_x(200.0);
    app.set_sel_ctx_y(120.0);
    crate::photo_menu::show(&app, true);
    hover(&app, 600.0, 300.0);
    menu_pill("MainWindow::sctxmenu / PhotoMenuRow::starpill", "MainWindow::sctxmenu / PhotoMenuRow::stars");
    let sctx = || {
        crate::test_rig::find(&app, "MainWindow::sctxmenu / MenuPanel::panel").into_iter()
            .next()
            .expect("the Selection-tile ctx menu")
            .size()
            .height
    };
    // v0.8.169 (item 5): 661 -> 694 / 562 -> 595 — the "Select" row on both scopes, 33px each.
    // v1.0.0-rc (item 27): 770 -> 836 / 671 -> 803, and the scope predicate is `ctx-plural` now (B4).
    // 17 November 2026: 836 -> 803 / 803 -> 770, the row "Open in viewer" left the menu (33px on both scopes).
    // 30 November 2026: +43 on every menu and scope, the row "Copy path" after Select all (33) and the separator under it (10).
    crate::photo_menu::set_facts(&app, |m| m.plural = true);
    hover(&app, 600.0, 300.0);
    assert!((sctx() - 846.0).abs() < 1.0, "the tile menu keeps its plural natural (got {})", sctx());
    crate::photo_menu::set_facts(&app, |m| { m.plural = false; m.tile_selected = false; });
    hover(&app, 600.0, 300.0);
    assert!((sctx() - 813.0).abs() < 1.0, "…and its single one (got {})", sctx());
    // A tile OUTSIDE the selection rates itself alone. The pill is STILL MOUNTED here — it is the
    // cluster's reserved padding — so the honest assert is that the row went single-photo and the
    // geometry did not move (the face itself is not checked: the rig reads no fill).
    assert!(!crate::photo_menu::rate_armed(&crate::photo_menu::facts(&app), &app.get_menu_live()), "the star row is single-photo for an unselected tile");
    assert_eq!(
        crate::test_rig::find(&app, "MainWindow::sctxmenu / PhotoMenuRow::starpill").into_iter()
            .filter(|e| e.size().width > 1.0)
            .count(),
        1,
        "…and its pill keeps its layout space, so the stars do not shift under the menu"
    );
    app.set_sel_ctx_open(false);
    app.set_sel_open(false);
    app.set_count_selected(0);
    app.set_info_open(false);
}

/// v0.8.160 (B2/U9) — **THE OFF-TARGET NOTIFIER IS FOR MENUS, AND ONLY A MENU SAYS SO.**
///
/// D1b's ruling is about POPUP-TARGETED actions. The hook landed on four SHARED callbacks that the
/// grid thumbs' and Review tiles' own badges and star rows also invoke — visible surfaces whose
/// badges update on the same tick, so the toast is redundant there, and destructive besides:
/// `show_transient_toast` clears `toast-restore` and the bulk ask, so a badge click on a
/// non-current tile killed a live [Restore] / [Yes] offer.
///
/// The discriminator is an explicit argument, so the observable is the argument itself — which is
/// what the guarded code READS (L28): Rust's `note_offscreen_edit` call sites are gated on
/// `changed && from_menu`, so a `false` here cannot raise a toast and cannot clear an offer.
///
/// FALSIFIER (L28): pass `true` from either tile call site (the SelTile badges or the grid thumb's)
/// and block 1 reddens; pass `false` from the menu row and block 2 reddens.
#[test]
fn only_a_menu_initiated_edit_announces_itself() {
    use i_slint_core::items::PointerEventButton;
    use std::cell::RefCell;
    use std::rc::Rc;
    let app = boot();
    let seen: Rc<RefCell<Vec<(i32, bool)>>> = Rc::new(RefCell::new(Vec::new()));
    {
        let s = seen.clone();
        app.on_sel_toggle_flag(move |i, from_menu| s.borrow_mut().push((i, from_menu)));
    }

    // ── (1) A REVIEW TILE'S OWN FLAG BADGE: the photograph is on screen, so no announcement.
    review_panel(&app, sel_rows_marked(2, false, false));
    let badge = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "SelTile::fbta")
        .find(|e| e.size().width > 1.0)
        .expect("the tile's flag badge");
    let (bp, bs) = (badge.absolute_position(), badge.size());
    click(&app, bp.x + bs.width / 2.0, bp.y + bs.height / 2.0, PointerEventButton::Left);
    assert_eq!(
        *seen.borrow(),
        vec![(0, false)],
        "a tile badge is a VISIBLE surface — it must not claim to be a menu, or its own toast \
         would destroy whatever [Restore]/[Yes] offer is live"
    );
    app.set_sel_open(false);
    app.set_count_selected(0);
    seen.borrow_mut().clear();

    // ── (2) THE PHOTO MENU'S "Flag" ROW, target-scoped to a thumb (ctx-target != -1): announced.
    // The menu's natural height is 760px, and the rig's element finder honours `is_visible` — a row
    // scrolled out of the menu's scroll body (`flick`) reports ZERO matches (the v0.8.96-audit note). So the
    // window is sized tall enough for the whole menu to mount.
    app.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
    crate::photo_menu::set_facts(&app, |m| { m.target = 4; m.idx = 4; });
    app.set_ctx_x(200.0);
    app.set_ctx_y(20.0);
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);
    // "Flag" is also the EXIF cull row's button label, so the candidate is filtered to the one
    // INSIDE the menu panel's own rect — the row this ruling is about.
    let panel = crate::test_rig::find(&app, "MainWindow::ctxmenu / MenuPanel::panel").into_iter()
        .next()
        .expect("the photo ctx menu");
    let (pp, ps) = (panel.absolute_position(), panel.size());
    let row = i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, "Flag")
        .find(|e| {
            let p = e.absolute_position();
            e.size().width > 1.0
                && p.x >= pp.x
                && p.x < pp.x + ps.width
                && p.y >= pp.y
                && p.y < pp.y + ps.height
        })
        .expect("the photo menu's Flag row");
    let (rp, rs) = (row.absolute_position(), row.size());
    click(&app, rp.x + rs.width / 2.0, rp.y + rs.height / 2.0, PointerEventButton::Left);
    assert_eq!(
        *seen.borrow(),
        vec![(4, true)],
        "a menu row carries a CAPTURED index and can act on a photograph that is not on screen — \
         that is the whole subject of ruling D1b"
    );
    app.set_ctx_open(false);
    crate::photo_menu::set_facts(&app, |m| { m.target = -1; m.idx = -1; });
}

/// v0.8.137 (W3, OWNER) - **A SHORTCUT CHIP APPEARS ONLY WHERE THE KEY DOES THIS ROW'S JOB.**
///
/// "multiple keyboard shortcut hints are missing... like deselect, fix them." The v0.8.119 doctrine
/// governs what may be added: a chip is honest only where the key performs EXACTLY this row's
/// action on THIS row's target, in every reachable state; a chip that teaches a false equivalence
/// is worse than no chip. Auditing every row of both menus against the Rust key ladder produced one
/// certain addition and one BUG, and this row pins both plus the boundary that keeps the rest out.
///
/// (1) THE ADDITION - "Clear selection" <-> Ctrl+D, on BOTH menus. It is the only row in either menu
///     whose handler takes NO index, so the target-scope question that keeps chips off rotate /
///     delete / copy here cannot arise: there is nothing for the filmstrip or grid-dock reuse of the
///     photo menu to re-target. The states line up in the safe direction too - the row is enabled on
///     `bulk-actions-armed` (count>0 && !compare && !immersive) while the chord's arm refuses
///     compare and immersive and its handler no-ops on an empty set.
///
/// (2) THE BUG - "Delete..." had gone dishonest UNDER US at v0.8.135. That wave sent the Del key
///     PLURAL whenever a selection exists (`delete-key` checks the same armed gate and opens the
///     "Delete 12 photos..." confirm), while this row still deletes the ONE photograph it names. So
///     from the moment anything was selected the chip taught that Del deletes this photo, and Del
///     offered to delete twelve. The term added is `bulk-actions-armed` - the key's own gate.
///
/// (3) THE BOUNDARY - Flag / Reject / Unmark stay CHIPLESS, and that is a finding, not an omission.
///     p / x / u diverge from those rows in two independent ways at once: they act on the CURRENT
///     shot while the row acts on `ctx-idx` (already true pre-v0.8.135), and when a selection exists
///     they act on the WHOLE SELECTION while the row acts on one photograph. No single chip
///     condition can be honest across both splits. [VD in the wave report.]
///
///     ── v0.8.169 (item 4, OWNER RULING) — CLAUSE (3) IS SUPERSEDED, AND ITS ANALYSIS SURVIVES
///     INTACT. The owner asked for the missing previews ("Flag and Reject are missing their
///     shortcut previews"), so the rows are chipped now — but the two splits above are exactly
///     right and both are still binding, so the chip carries ONE TERM PER SPLIT:
///     `(ctx-target == -1 && !bulk-actions-armed)`. The claim "no single chip condition can be
///     honest across both" was the one thing the old note got wrong: the CONJUNCTION is, and the
///     Delete… row one group down had already been built that way for the identical pair of
///     reasons. This block now pins the conjunction — the same protection, aimed at the condition
///     rather than at the absence of one.
///
/// FALSIFIER (L28), measured:
///  - Delete the `shortcut: root.sc-deselect` from either menu's clear row and that menu's assert
///    reddens.
///  - Publish the cap as a Slint literal instead of from `PLATFORM.deselect_shortcut_display` and
///    the platform-source row reddens (the macOS arm is a table swap; a literal silently freezes
///    "Ctrl+D" onto a Mac).
///  - Drop the `!root.bulk-actions-armed` term from the Delete... chip and row 2 reddens - the exact
///    v0.8.135 regression, reproduced.
///  - Drop EITHER term from a mark row's chip and row 3 reddens naming that row: without
///    `ctx-target == -1` a filmstrip open teaches the current shot's key, without
///    `!bulk-actions-armed` a stage open beside a selection teaches a key that marks the whole set.
///    The behavioural twin of this row is `the_mark_rows_teach_their_keys_only_where_the_keys_do_
///    this_row`, which drives the rendered chips; this one pins the SOURCE, because a source-level
///    typo that happens to be true in every state the rig visits is still a lie waiting.
#[test]
fn the_ctx_menus_chip_only_the_rows_their_keys_really_perform() {
    let app=boot(); app.window().set_size(slint::LogicalSize::new(1200.,1600.));
    let mut map=std::collections::HashMap::new(); map.insert("delete".to_string(),"Del".to_string());
    crate::support::refresh_menu_shortcuts(&app,&map);
    assert_eq!(app.get_sc_deselect().as_str(),crate::platform::PLATFORM.deselect_shortcut_display);
    crate::photo_menu::set_facts(&app, |m| m.plural = true); app.set_count_selected(3); crate::photo_menu::set_facts(&app, |m| m.bulk_delete_label = "Delete 3 photos…".into());
    for review in [false,true] {
        crate::photo_menu::set_open(&app, false, !review); crate::photo_menu::set_open(&app, true, review); hover(&app,700.,300.);
        assert!(!ctx_chip(&app,"Delete 3 photos…").is_empty());
        assert!(ctx_chip(&app,"Delete this photo…").is_empty(),"only the counted delete action owns the key");
    }
}

/// v0.8.158 (B1a, OWNER RULING Q31) - **THE MENU OPENS ON ITS SUBJECT, AND THE STARS SIT WITH THE
/// MARK VERBS.**
///
/// Both context menus opened on the RATING row, so the one thing neither said was WHICH photograph
/// it was about - on the filmstrip and the grid tile, where the menu's target is deliberately NOT
/// the shot on the stage. The ruling puts a filename header at the top ("[n] images" when the
/// menu's verbs are the bulk ones) and moves the rating row down into the flag/reject category.
///
/// v0.8.163 (§7 item 2, OWNER RULING) - **AND THE SINGULAR HEADER IS NOW A COPY BUTTON.**
///
/// "the EXIF panel's filename is CLICKABLE (copies the name) - the menu header does the same." That
/// SUPERSEDES this test's v0.8.158 contract, which asserted the header "is not a button" from the
/// B1 executor's own (then correct) rationale. The honest contract is a SPLIT, and the split is
/// what block 1 and block 3 assert as a differential pair: the SINGULAR header announces as a
/// button and carries the copy affordance; the PLURAL "[n] images" header has no single name to
/// copy and stays exactly the inert subject line it was.
///
/// FALSIFIERS (L28), one per assert group:
///  - delete either `MenuHeader { … }` call site and the matching header count drops to 0 (one
///    property, two menus - so the pair also proves the twins did not diverge);
///  - drop `clickable:` from the photo menu's header (or hard-code it false) and block 1's
///    `header_is_a_button` reddens - the ruling's affordance is gone;
///  - hard-code `clickable: true` instead of `!root.ctx-plural` and block 3 reddens: a plural
///    header would offer to copy a name it is not showing;
///  - restore v0.8.134's `MenuSep {}` between the rating row and "Flag" and the 35px assert reddens
///    at 45px (32px row + 3px gap + 7px rule + 3px gap).
#[test]
fn the_ctx_menus_open_on_a_subject_header_and_not_on_the_stars() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_count_selected(0);
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = false);
    // The EXIF panel's cull row carries its own "Flag" label; park it so every label counted below
    // belongs to the menu under test and the counts are exact rather than "at least one".
    app.set_info_open(false);
    crate::photo_menu::set_facts(&app, |m| m.header = "DSC_0421.NEF".into());

    let shown = |a: &ui::MainWindow, s: &str| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, s).count()
    };

    // ── (1) THE PHOTO MENU renders the published subject, and (v0.8.163) the SINGULAR one is a
    //     copy button. `ctx-plural` false = the singular arm: a filename header, clickable.
    crate::photo_menu::set_facts(&app, |m| m.plural = false);
    crate::photo_menu::show(&app, false);
    app.set_ctx_x(200.0);
    app.set_ctx_y(60.0);
    hover(&app, 600.0, 400.0);
    // Like a MenuItem, a clickable header publishes its label TWICE — on the row (accessible-role:
    // button, accessible-label: the text) and on the Text inside it. The ROLE tells them apart.
    assert_eq!(shown(&app, "DSC_0421.NEF"), 2, "the photo menu's header renders the published filename, and announces it");
    assert_eq!(shown(&app, "Flag"), 2, "CONTROL: the menu body is mounted (row + its Text)");
    let header_is_a_button =
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, "DSC_0421.NEF")
            .any(|e| e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::Button));
    assert!(
        header_is_a_button,
        "v0.8.163: the singular subject header IS a command now - it copies the filename it shows, \
         mirroring the EXIF panel's own header click"
    );

    // ── (2) THE RATING ROW IS IN THE MARK GROUP. The 32px row and the 30px "Flag" row are one 3px
    //     menu gap apart; the separator that used to fence them off would add 10px more.
    // The ROW's y, not its inner Text's: a MenuItem answers `find_by_accessible_label` twice
    // and only the row carries the button role.
    let row_y = |a: &ui::MainWindow, label: &str| -> f32 {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, label)
            .find(|e| e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::Button))
            .unwrap_or_else(|| panic!("expected the `{label}` ROW in the open menu"))
            .absolute_position()
            .y
    };
    let label_y = |a: &ui::MainWindow, label: &str| -> f32 {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, label)
            .next()
            .unwrap_or_else(|| panic!("expected `{label}` in the open menu"))
            .absolute_position()
            .y
    };
    let gap = row_y(&app, "Flag") - label_y(&app, "Rating");
    assert!(
        (gap - 35.0).abs() < 0.51,
        "rating -> Flag is 32px + one 3px menu gap = 35px when they share a group; a restored \
         MenuSep makes it 45. Measured {gap}px"
    );

    // ── (3) THE TWIN, AND THE PLURAL EXEMPTION (v0.8.163). Same published string, same component,
    //     the tile menu - and with `ctx-plural` true the header is the inert subject line again:
    //     "[n] images" names no file, so there is nothing for a copy click to put on the clipboard.
    app.set_ctx_open(false);
    crate::photo_menu::set_facts(&app, |m| { m.header = "3 images".into(); m.plural = true; });
    crate::photo_menu::show(&app, true);
    app.set_sel_ctx_x(300.0);
    app.set_sel_ctx_y(160.0);
    hover(&app, 600.0, 400.0);
    assert_eq!(shown(&app, "3 images"), 1, "the Selection-tile menu binds the SAME header property, and the PLURAL header announces nothing");
    assert!(
        !i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, "3 images")
            .any(|e| e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::Button)),
        "the plural header stays a subject line - no name to copy, so no command is offered"
    );
    assert_eq!(shown(&app, "Select all"), 2, "CONTROL: the tile menu's body is mounted (row + its Text)");
    crate::photo_menu::set_facts(&app, |m| m.plural = false);
    hover(&app, 600.0, 400.0);
    assert_eq!(shown(&app, "Rating"), 1, "...and its rating row is still mounted, in its new group");
    app.set_sel_ctx_open(false);
    app.set_info_open(true);
}

/// v0.8.163 (§7 item 3, OWNER RULING) - **THE PLURAL MENU'S ACTION ROWS SAY WHAT THEY ACT ON.**
///
/// "when multiple images are selected, the context menu should say rate [n], flag [n], reject [n]
/// with bold text, and the rating text shouldn't be faded out as it is still functional."
///
/// The premise this test pins is the one that made the change more than a relabel: the photo menu's
/// mark rows were TARGET-scoped in every state (`sel-toggle-flag` writes one index) while the
/// header above them has said "[n] images" since v0.8.158 - so a counted label had to arrive with
/// the counted DISPATCH or it would have promised three and marked one. The plural arm is therefore
/// the Selection-tile menu's own row: same published label, same `bulk-mark` door. What the rig can
/// read is the SWAP - which row is mounted, and which string it binds; the weight and the colour
/// are paint, and are the owner's to judge.
///
/// FALSIFIER (L28): delete the `if root.ctx-plural` guard from any one of the three plural rows and
/// block 2's exclusivity assert reddens (both arms mount, so the menu shows "Flag 3" AND "Flag");
/// bind the plural Flag row back to `"Flag"` and block 2's label assert reddens; drop `ctx-plural`
/// from the rating label's colour/weight ternaries and nothing here moves - that is deliberate, and
/// is why block 1 asserts the LABEL property instead, which is the same publish.
#[test]
fn the_plural_context_menu_counts_its_mark_rows() {
    let app = boot();
    // v1.0.0-rc (item 27): 900 -> 1000px. The plural photo menu is 912px now, and at 900 the cap
    // (900 - 44 - 16 = 840) clips its last rows away -- and a clipped row reports ZERO matches from
    // the element finder, indistinguishable from a row that is not mounted. The window is the
    // variable, not the claim (the v0.8.159 note at the F11 row states the same rule).
    app.window().set_size(slint::LogicalSize::new(1200.0, 1000.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(false); // the EXIF cull row carries its own "Flag" - park it (the B1 rule)
    crate::photo_menu::set_facts(&app, |m| m.header = "DSC_0421.NEF".into());

    let shown = |a: &ui::MainWindow, s: &str| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, s).count()
    };

    // ── (1) SINGLE-TARGET: the plain rows, and the muted caption. `ctx-rate-label` is what the
    //     rating row renders, and Rust publishes "Rating" for exactly this state.
    crate::photo_menu::set_facts(&app, |m| { m.plural = false; m.rate_label = "Rating".into(); });
    crate::photo_menu::show(&app, false);
    app.set_ctx_x(200.0);
    app.set_ctx_y(60.0);
    hover(&app, 600.0, 400.0);
    assert_eq!(shown(&app, "Flag"), 2, "the single-target row (row + its Text) - unchanged by this ruling");
    assert_eq!(shown(&app, "Unmark"), 2, "...and so is Unmark");
    assert_eq!(shown(&app, "Rating"), 1, "the caption over a single photograph's stars");

    // ── (2) PLURAL: the counted rows REPLACE them - never both, which is the two-scopes-in-one-menu
    //     defect J2 closed on the twin.
    crate::photo_menu::set_facts(&app, |m| {
        m.plural = true;
        m.rate_label = "Rate 3".into();
        m.bulk_flag_label = "Flag 3".into();
        m.bulk_reject_label = "Reject 3".into();
        m.bulk_unmark_label = "Unmark 3".into();
        m.bulk_delete_label = "Delete 12 photos…".into();
    });
    app.set_count_selected(3);
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = true);
    hover(&app, 600.0, 400.0);
    assert_eq!(shown(&app, "Flag 3"), 2, "the plural menu names the count on the row that acts on it");
    assert_eq!(shown(&app, "Reject 3"), 2, "...and on Reject");
    assert_eq!(shown(&app, "Unmark 3"), 2, "...and on Unmark [VD]");
    assert_eq!(shown(&app, "Rate 3"), 1, "...and the rating row is a counted command, not a caption");
    assert_eq!(shown(&app, "Flag"), 0, "EXCLUSIVE: the single-target rows are gone while plural");
    assert_eq!(shown(&app, "Unmark"), 0, "...all three of them");
    assert_eq!(shown(&app, "Rating"), 0, "...and the muted caption with them");
    // v1.0.0-rc (item 27, B1 i): THE FOURTH PLURAL ROW, and the rename under it. The Del key has
    // opened the count-naming confirm since v0.8.135, so a menu headed "3 images" whose only delete
    // row was a bare target-scoped "Delete..." was the last mark verb still singular here.
    assert_eq!(shown(&app, "Delete 12 photos…"), 2, "the plural arm's fourth row (B1 i)");
    assert_eq!(shown(&app, "Delete this photo…"), 2, "...beside the renamed single row, which names its own scope");
    assert_eq!(shown(&app, "Delete…"), 0, "...and the bare verb, whose scope had to be inferred, is gone");

    // …and back to a single-target menu, where only the renamed row survives.
    crate::photo_menu::set_facts(&app, |m| { m.plural = false; m.tile_selected = false; });
    app.set_count_selected(0);
    hover(&app, 600.0, 400.0);
    assert_eq!(shown(&app, "Delete 12 photos…"), 0, "...and no selection, no counted delete row");
    assert_eq!(shown(&app, "Delete this photo…"), 2, "...while the single row stands in every state");
    app.set_ctx_open(false);
    crate::photo_menu::set_facts(&app, |m| { m.plural = false; m.tile_selected = false; });
    app.set_count_selected(0);
    app.set_info_open(true);
}

/// v0.8.159 (B2, OWNER RULING Q19 + Q23) - **THE MENU ROW IS EVERYWHERE, AND IT IS SINGLE-SHOT.**
///
/// "A **View EXIF** row is added to the context menu UNIVERSALLY (every surface that has the menu)".
/// Both twinned menus carry it; on a menu whose verbs are PLURAL it is disabled, because EXIF is a
/// single-shot concept (mechanism 10) - so the row's grey and the header's plural can never
/// disagree.
///
/// **v0.8.181 (pre-merge review): THE PREDICATE IS `ctx-plural`, AND THIS ROW USED TO SAY
/// `ctx-rate-armed`.** B2 reached for the rating arm because it was the nearest set-scope-looking
/// flag, and this test agreed with it by never setting `ctx-plural` at all - it drove the plural
/// state through `count-selected` + `ctx-tile-selected`, the two inputs `ctx-rate-armed` reads, and
/// so could not tell the two predicates apart. They differ in exactly one state and it is a common
/// one: a selection of ONE containing the right-clicked photograph. There `ctx-rate-armed` is true
/// (its contract - the star row rates the one) while the menu is single-target throughout: the
/// header names the FILE, the mark rows are singular, and `on_float_exif_open` carries no plural
/// gate whatsoever. The row greyed anyway. `ctx-plural`'s own declaration in the markup
/// (main_window.slint ~:1553) had written this down; the rating pill took the correction at
/// v0.8.163; the two EXIF rows are the pair that did not. Block (2b) is that state.
///
/// FALSIFIER (L28, block 2b RED-FIRST - RUN): delete either menu's row and its count drops; put
/// `enabled: !root.ctx-rate-armed` back on either row and block 2b reads
/// `a selection of ONE is a single-target menu ... left: Some(false) right: Some(true)`; gate the
/// row on `bulk-actions-armed` alone and block 2's middle row reddens - that is the v0.8.134
/// ORANGE-2 defect, one surface over.
#[test]
fn the_view_exif_row_is_on_both_menus_and_grey_when_the_menu_is_plural() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 1000.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(false);
    app.set_count_selected(0);
    crate::photo_menu::set_facts(&app, |m| { m.tile_selected = false; m.header = "DSC_0421.NEF".into(); });

    // The ROW, by its button role (a MenuItem answers the label lookup twice - see the B1a row).
    let row = |a: &ui::MainWindow| -> Option<bool> {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, "View EXIF")
            .find(|e| e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::Button))
            .and_then(|e| e.accessible_enabled())
    };

    // ── (1) THE PHOTO MENU (stage · filmstrip · grid tile · compare half all open THIS menu).
    crate::photo_menu::show(&app, false);
    app.set_ctx_x(200.0);
    app.set_ctx_y(60.0);
    hover(&app, 600.0, 500.0);
    assert_eq!(row(&app), Some(true), "single-shot menu: the row is live");

    // ── (2) PLURAL → DISABLED. `ctx-plural` is what `on_ctx_populate` publishes here
    //        (`bulk_scoped && n_sel > 1`, main.rs ~:10324) — set alongside its two inputs, which is
    //        what this block was missing: driving only the inputs left the assert unable to
    //        distinguish the predicate under test from `ctx-rate-armed`.
    app.set_count_selected(3);
    crate::photo_menu::set_facts(&app, |m| { m.tile_selected = true; m.plural = true; });
    hover(&app, 600.0, 500.0);
    assert!(crate::photo_menu::rate_armed(&crate::photo_menu::facts(&app), &app.get_menu_live()), "premise: this menu's verbs are the bulk ones");
    assert_eq!(row(&app), Some(false), "a [n] images menu cannot open ONE photograph's EXIF");
    // …and the same terms that disarm the bulk rows re-enable it, so the row is never grey for a
    // reason the rest of the menu does not share.
    crate::photo_menu::set_facts(&app, |m| { m.tile_selected = false; m.plural = false; });
    hover(&app, 600.0, 500.0);
    assert_eq!(row(&app), Some(true), "the clicked photo is outside the selection: single scope again");

    // ── (2b) v0.8.181 — THE STATE THE TWO PREDICATES DISAGREE ABOUT. A selection of ONE, and the
    //         right-clicked photograph IS it: `ctx-rate-armed` is true (the star row rates the one),
    //         `ctx-plural` is false, the header names the file, and every other verb in this menu
    //         is singular. Ctrl-click one photograph, right-click it, ask what it is — the ordinary
    //         cull gesture, on which this row was grey and its handler would have opened the panel.
    app.set_count_selected(1);
    crate::photo_menu::set_facts(&app, |m| { m.tile_selected = true; m.plural = false; });
    hover(&app, 600.0, 500.0);
    assert!(crate::photo_menu::rate_armed(&crate::photo_menu::facts(&app), &app.get_menu_live()), "premise: the pre-fix predicate really is true in this state");
    assert_eq!(
        row(&app),
        Some(true),
        "a selection of ONE is a single-target menu, so its EXIF row is live"
    );
    app.set_ctx_open(false);

    // ── (3) THE TWIN, both scopes — the menus are twinned and a predicate that reached only one of
    //        them is the drift twinning exists to prevent.
    crate::photo_menu::show(&app, true);
    app.set_sel_ctx_x(300.0);
    app.set_sel_ctx_y(160.0);
    hover(&app, 600.0, 500.0);
    assert_eq!(row(&app), Some(true), "the Selection-tile menu carries the row too (universally)");
    assert_eq!(
        row(&app),
        Some(true),
        "…and at a selection of ONE the twin is live for the same reason as block 2b"
    );
    app.set_count_selected(3);
    crate::photo_menu::set_facts(&app, |m| m.plural = true);
    hover(&app, 600.0, 500.0);
    assert_eq!(row(&app), Some(false), "…and plural greys the twin exactly as it greys the photo menu");
    crate::photo_menu::set_facts(&app, |m| m.plural = false);
    app.set_sel_ctx_open(false);
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = false);
    app.set_count_selected(0);
    app.set_info_open(true);
}

// ─────────────────────────────────────────────────────────────────────────────
// v0.8.184 (D1) — THE UNDO SURFACE. Four surfaces gain the cull-history pair the
// Ctrl+Z / Ctrl+Y chords have owned alone since v0.3.x: rows on both context
// menus, a pill pair on the Events header, one welcome key line and one
// BASIC SHORTCUTS display row. F2 / F3 / F4 of the round's falsifier set.
// ─────────────────────────────────────────────────────────────────────────────

/// v0.8.184 (D1 / F2) — **the history rows are lit by the property, on BOTH menus.**
///
/// The rows dispatch `undo()` / `redo()`, whose handler refuses silently on an empty stack (and,
/// through `on_recover_delete`, refuses a delete record left in another folder with a toast). So
/// their `enabled` is bound to `can-cull-undo` / `can-cull-redo`, which Rust publishes each tick
/// from `support::cull_undo_armed` — v0.8.186 (U1) made that not an extraction of `on_undo`'s first
/// branch but the SAME CALL the handler dispatches on (`live_undo_arm`), so the lit row and the
/// action it triggers cannot be two spellings of one rule. This row
/// measures the RENDERED enabled state (the v0.8.95 MenuItem a11y probe) in both directions on
/// both menus, plus the caps, which are unconditional here because the chord performs exactly what
/// the row performs on the same folder-scoped subject.
///
/// FALSIFIER (L28), the exact asserts that redden:
///   • unbind either row's `enabled:` (the MenuItem default is `true`) → the false-arm asserts fail
///     on whichever menu was edited; the true arm keeps passing, which is why both arms are here;
///   • swap `can-cull-undo` for `can-cull-redo` on either row → the mixed-state blocks fail;
///   • drop `shortcut: root.sc-undo` (or bind it conditionally, the rotate-row shape) → the cap
///     asserts fail — and on the TWIN they are the whole point, since that menu is otherwise
///     deliberately cap-free.
#[test]
fn the_cull_history_rows_track_their_arming_on_both_context_menus() {
    // v0.8.184 (review W3a): the rows name their SUBJECT. A context menu is opened ON a photograph
    // and every other row acts on that photograph, so a bare "Undo" read as "undo this photo" —
    // and a bare "Undo" is ALSO the Events header's pill text, which made these probes ambiguous
    // the moment two surfaces could be mounted at once.
    // v0.8.186 (fix wave, lens finding 4): the Undo row's label is STATE-DERIVED now — it reads
    // "Undo move" when `cull-undo-label` says a move tops the history, and this v0.8.184 wording in
    // every other state. These probes look the row up BY ITS ACCESSIBLE LABEL, so they are pinned
    // to the non-move state, which this test never leaves (`cull-undo-label` keeps its "Undo"
    // default here). The dynamic case is covered where the property is decided —
    // `support::undo_pill_label`'s table (F-A row 8) — and by the header pill's own widest-state
    // measurement, which drives the same property. Asserting the swapped label HERE would need the
    // menu re-laid-out under a second property state and would only re-test that table.
    const UNDO_ROW: &str = "Undo last change";
    const REDO_ROW: &str = "Redo last change";
    //
    // W3a WIDTH — MEASURED ONCE, DECLARED HERE, DELIBERATELY NOT ASSERTED (L28: declare a
    // limitation rather than ship a green row that cannot redden). A `MenuItem`'s label is the
    // row's only stretchy cell, so the rendered geometry ALWAYS fills the 218px body cell exactly
    // — 218 = the 224px glass less the body's 2 × 3px padding — whatever the label says. An
    // over-long label produces NO geometric signature: it is clipped in paint, the keycap does not
    // move, and the row's right edge does not move. A first draft of this test asserted the
    // keycap's right edge and its own differential proved the assertion inert (forcing a 30-char
    // keycap left every edge at 0px slack), so it was removed rather than shipped green.
    //
    // The numbers, taken with the label temporarily pinned to `self.preferred-width` (a throwaway
    // probe, reverted), against the row budget 10 + label + 8 + keycap + 10 of 218px:
    //
    //   "Undo last change"            label  94 + keycap 45 ("Ctrl+Z")  = 167px  (51px spare)
    //   "Redo last change"            label  94 + keycap 45 ("Ctrl+Y")  = 167px  (51px spare)
    //   "Select"                      label  34 + keycap 65 ("Ctrl / Shift") = 127px
    //   "Rotate right"                label  63 + keycap 20 ("R")       = 111px  (+14px icon)
    //   "Delete…"                     label  47 + keycap 30 ("Del")     = 105px
    //   "Compare — send to B (right)" label 154 + no keycap            = 182px  ← THE WIDEST ROW
    //
    // v1.0.0-rc (queue item 27) — NOT RE-MEASURED, and said rather than guessed. The round renames
    // "Delete…" to "Delete this photo…" and adds "Select all", "Rotate N right" / "Rotate N left",
    // "Reveal N in Explorer" and "Delete N photos…". None of their widths appear above, because the
    // only way to take one is the throwaway `self.preferred-width` probe this block's own note
    // describes — a MenuItem's label is the row's single stretchy cell and produces no geometric
    // signature — and no row here can redden on the answer either way. What the table still supports
    // is the claim it was written for: the WIDEST row is unchanged, so the menu's 224px width still
    // comes from "Compare — send to B (right)", and every new label is shorter than that string.
    // The consequence of being wrong is a clipped label in paint, not a broken layout (v0.8.131 F-P2).
    //
    // So the two new rows are the menu's SECOND widest, 15px inside the row that set this menu's
    // 224px width in the first place (v0.8.131 F-P2 rule 2), with 51px of their own budget spare.
    let app = boot();
    // tall enough that the whole (now two rows + two separators longer) menu is laid out
    app.window().set_size(slint::LogicalSize::new(1200.0, 1400.0));
    // what support::refresh_menu_shortcuts publishes from the Windows platform table. The WHOLE
    // cap set is seeded, not just the two new ones: the W3a width gate below compares the new rows
    // against the widest EXISTING chipped row, and an unseeded cap renders no chip at all (the
    // MenuItem `if root.shortcut != ""` slot), which would have made that comparison vacuous.
    app.set_sc_undo("Ctrl+Z".into());
    app.set_sc_redo("Ctrl+Y".into());
    app.set_sc_rotcw("R".into());
    app.set_sc_rotccw("Shift+R".into());
    app.set_sc_copy("Ctrl+C".into());
    app.set_sc_delete("Del".into());
    app.set_sc_zoom("Z".into());
    app.set_sc_deselect("Ctrl+D".into());
    app.set_sc_select("Ctrl / Shift".into()); // the app's WIDEST keycap
    app.set_sc_flag("P".into());
    app.set_sc_reject("X".into());
    app.set_sc_unmark("U".into());
    crate::photo_menu::set_facts(&app, |m| m.target = -1); // stage-scoped: the target-conditional caps render

    for menu in ["photo", "selection-tile"] {
        let photo = menu == "photo";
        if photo {
            crate::photo_menu::show(&app, false);
        } else {
            crate::photo_menu::show(&app, true);
        }

        // (1) BOTH DEAD — the fresh-folder state, and the one a user meets first.
        app.set_can_cull_undo(false);
        app.set_can_cull_redo(false);
        hover(&app, 600.0, 300.0);
        assert!(!row_enabled(&app, UNDO_ROW), "{menu} menu: nothing on the stack ⇒ Undo is greyed");
        assert!(!row_enabled(&app, REDO_ROW), "{menu} menu: …and so is Redo");

        // (2) MIXED — an edit was made, so undo is live and redo is not (a fresh edit clears the
        //     redo branch). The two properties are read independently.
        app.set_can_cull_undo(true);
        hover(&app, 600.0, 300.0);
        assert!(row_enabled(&app, UNDO_ROW), "{menu} menu: an edit on the stack lights Undo");
        assert!(!row_enabled(&app, REDO_ROW), "{menu} menu: …and only Undo");

        // (3) THE OTHER WAY ROUND — proves neither row is wired to the other's property.
        app.set_can_cull_undo(false);
        app.set_can_cull_redo(true);
        hover(&app, 600.0, 300.0);
        assert!(!row_enabled(&app, UNDO_ROW), "{menu} menu: an emptied stack greys Undo again");
        assert!(row_enabled(&app, REDO_ROW), "{menu} menu: …while the redo branch lights Redo");

        // (4) THE CAPS, on both menus. The twin strips caps from R / Shift+R / Del because those
        //     act on the CURRENT shot while its rows target the CLICKED tile; `undo()` / `redo()`
        //     take no index at all, so there is no target for a tile-scoped open to lie about.
        assert_eq!(ctx_chip(&app, UNDO_ROW), "Ctrl+Z", "{menu} menu: the undo cap");
        assert_eq!(ctx_chip(&app, REDO_ROW), "Ctrl+Y", "{menu} menu: the redo cap");

        // (5) v0.8.186 (fix wave, lens finding 4): THE ROW TAKES THE MOVE'S NAME. A context menu is
        //     the surface most likely to be open when a move tops the history, and "Undo last
        //     change" for an operation that moved twelve files on disk names a change, not THE
        //     change. The row reads the same `cull-undo-label` the header pill renders, so this
        //     also pins that the two surfaces cannot disagree about which arm is armed.
        //     DIFFERENTIAL: the v0.8.184 wording must be GONE in that state — the row was RENAMED,
        //     not duplicated, and asserting only the new label would pass on a menu carrying both.
        app.set_can_cull_undo(true); // block (3) left it greyed; the rename is about the LABEL
        app.set_cull_undo_label("Undo move".into());
        hover(&app, 600.0, 300.0);
        assert!(
            row_enabled(&app, "Undo move"),
            "{menu} menu: a move on top of the history renames the row and keeps it live"
        );
        assert_eq!(
            i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, UNDO_ROW).count(),
            0,
            "{menu} menu: the row is RENAMED, not duplicated — {UNDO_ROW:?} is gone in the move state"
        );
        // …and back, because every state in this test but this one is the non-move state.
        app.set_cull_undo_label("Undo".into());
        hover(&app, 600.0, 300.0);
        assert!(row_enabled(&app, UNDO_ROW), "{menu} menu: …and the default wording returns");
        app.set_can_cull_undo(false); // leave the loop's state as block (3) had it

        if photo {
            app.set_ctx_open(false);
        } else {
            app.set_sel_ctx_open(false);
        }
    }
}

/// ── v0.8.187 (W6, OWNER RULING D25) — **THE ROTATE ROWS GREY ON AN ANIMATED GIF.** ───────────────
///
/// The animated-GIF playback lane has no rotation code at all, while the filmstrip tile, the EXIF
/// dimensions and the web export all turn — so a rotate recorded a delta, changed four surfaces and
/// left the picture on the stage exactly where it was. The owner ruled an honest refusal.
///
/// This row pins the GREYING half on BOTH menus, through the rendered `accessible-enabled` (the
/// v0.8.95 probe — a MenuItem's inertness is otherwise only a text colour, which no test can read).
/// The SPEAKING half lives at `on_rotate_shot`, which is installed in `main()` and unreachable here;
/// it is stated at the site with its own falsifier.
///
/// FALSIFIER (L28): drop `enabled: !root.ctx-rotate-blocked` from either menu's pair and that menu's
/// asserts redden. Publish the predicate from `kind == Gif` instead of the lane's `>= 2 frames`
/// datum and no test here reddens — which is why the STILL-GIF rule is stated at the publisher
/// (`on_ctx_populate`) and pinned by `AnimatedGifs`' own row below.
#[test]
fn the_rotate_rows_grey_on_an_animated_gif_in_both_menus() {
    let app = boot();
    let row_enabled = |a: &ui::MainWindow, label: &str| -> Option<bool> {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, label)
            .next()
            .unwrap_or_else(|| panic!("no rendered menu row labelled {label:?}"))
            .accessible_enabled()
    };
    for (open, name) in [(0, "the photo context menu"), (1, "the Review-tile context menu")] {
        crate::photo_menu::set_open(&app, false, open == 0);
        crate::photo_menu::set_open(&app, true, open == 1);
        crate::photo_menu::set_facts(&app, |m| m.rotate_blocked = false);
        hover(&app, 600.0, 300.0);
        assert_eq!(row_enabled(&app, "Rotate right"), Some(true), "{name}: live on an ordinary shot");
        assert_eq!(row_enabled(&app, "Rotate left"), Some(true), "{name}: …both directions");
        crate::photo_menu::set_facts(&app, |m| m.rotate_blocked = true);
        hover(&app, 600.0, 300.0);
        assert_eq!(
            row_enabled(&app, "Rotate right"),
            Some(false),
            "{name}: an animated GIF cannot be rotated, so the row must not offer it"
        );
        assert_eq!(row_enabled(&app, "Rotate left"), Some(false), "{name}: …both directions");
        app.set_ctx_open(false);
        app.set_sel_ctx_open(false);
    }
}

/// v0.8.194 (FIX 2026-08-18 §1D/§1E2) — **THE COPY ROWS COUNT THE SELECTION, AND THEY COPY IT.**
///
/// The owner's report: *"when selected multiple images, the right-click context menu did not have
/// copy[n], and both it and the keyboard shortcuts only copy the current image instead of all
/// selected."* The MARK rows have had counted, set-scoped twins since v0.8.163 — the copy rows never
/// did, so a menu headed "3 images" offered three rows that copied one photograph, silently.
///
/// What the rig can read is the two halves that matter: WHICH row is mounted in each scope, and
/// WHICH DOOR its click goes through. The label strings themselves are published by Rust and pinned
/// by `support::export_words::tests::bulk_copy_tests`; the weight is paint and is the owner's to judge.
///
/// The single rows' own gates (`ctx-has-finished` / `ctx-has-raw`) are left TRUE throughout, so the
/// only thing that can move a row in or out of this menu is the SCOPE predicate under test.
///
/// FALSIFIER (L28): point the counted rows at `copy-files` and block 1's dispatch assert reddens
/// (the whole bug, restored); delete the `if root.ctx-plural` guard from any counted row and block
/// 1's exclusivity assert reddens (both arms mount — two scopes in one menu, the J2 defect); mount
/// the Selection-tile twins on `ctx-plural` instead of this menu's own `ctx-tile-selected` and
/// block 3 reddens at a selection whose tile is the clicked one.
#[test]
fn the_plural_context_menus_copy_the_whole_selection() {
    use i_slint_core::items::PointerEventButton;
    use std::cell::RefCell;
    use std::rc::Rc;
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(false); // the EXIF cull row carries its own labels — park it (the B1 rule)

    let single: Rc<RefCell<Vec<(i32, i32)>>> = Rc::new(RefCell::new(Vec::new()));
    let bulk: Rc<RefCell<Vec<i32>>> = Rc::new(RefCell::new(Vec::new()));
    {
        let s = single.clone();
        app.on_copy_files(move |i, k| s.borrow_mut().push((i, k)));
    }
    {
        let b = bulk.clone();
        app.on_copy_selected(move |k| b.borrow_mut().push(k));
    }
    let shown = |a: &ui::MainWindow, s: &str| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, s).count()
    };
    // A row is identified by its label AND by the menu panel it is inside — "Copy RAW" is a string
    // both menus can carry, and only one of them is the subject of any given block.
    let click_row = |a: &ui::MainWindow, panel: &str, label: &str| {
        let p = crate::test_rig::find(a, panel).into_iter()
            .next()
            .unwrap_or_else(|| panic!("the {panel} menu is mounted"));
        let (pp, ps) = (p.absolute_position(), p.size());
        let row = i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, label)
            .find(|e| {
                let q = e.absolute_position();
                e.size().width > 1.0
                    && q.x >= pp.x
                    && q.x < pp.x + ps.width
                    && q.y >= pp.y
                    && q.y < pp.y + ps.height
            })
            .unwrap_or_else(|| panic!("the row \"{label}\" inside {panel}"));
        let (rp, rs) = (row.absolute_position(), row.size());
        click(a, rp.x + rs.width / 2.0, rp.y + rs.height / 2.0, PointerEventButton::Left);
    };

    // The published state of a 3-photo selection whose RAW count is 2 — the three rows legitimately
    // carry DIFFERENT numbers, because each names the photographs its own kind yields a file from.
    crate::photo_menu::set_facts(&app, |m| {
        m.has_finished = true;
        m.has_raw = true;
        m.copy_fmt_label = "Copy JPG".into();
        m.bulk_copy_fin_label = "Copy JPG (3)".into();
        m.bulk_copy_raw_label = "Copy RAW (2)".into();
        m.bulk_copy_both_label = "Copy both (3)".into();
        m.bulk_copy_fin_on = true;
        m.bulk_copy_raw_on = true;
        m.bulk_copy_both_on = true;
    });
    app.set_count_selected(3);

    // ── (1) THE PHOTO MENU, PLURAL (the right-clicked photograph is IN the selection). ──────────
    crate::photo_menu::set_facts(&app, |m| m.header = "3 images".into());
    crate::photo_menu::set_facts(&app, |m| m.target = -1); // the stage case
    crate::photo_menu::set_facts(&app, |m| { m.idx = 2; m.tile_selected = true; m.plural = true; });
    app.set_ctx_x(200.0);
    app.set_ctx_y(20.0);
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);
    assert!(app.get_bulk_actions_armed(), "premise: the one bulk gate is armed in this state");
    assert_eq!(shown(&app, "Copy JPG (3)"), 2, "the plural menu counts the photographs it copies");
    assert_eq!(shown(&app, "Copy RAW (2)"), 2, "…per ROW, not per menu — only two carry a RAW");
    assert_eq!(shown(&app, "Copy both (3)"), 2, "…and 'both' copies every file the three hold");
    assert_eq!(shown(&app, "Copy JPG"), 0, "EXCLUSIVE: the target-scoped rows are gone while plural");
    assert_eq!(shown(&app, "Copy RAW"), 0, "…all three of them");
    assert_eq!(shown(&app, "Copy both"), 0);
    click_row(&app, "MainWindow::ctxmenu / MenuPanel::panel", "Copy RAW (2)");
    assert_eq!(*bulk.borrow(), vec![1], "the counted row went through the SET's door, kind 1");
    assert!(
        single.borrow().is_empty(),
        "…and never through the single-shot one — which IS the owner's bug"
    );

    // ── (2) THE SAME LIVE SELECTION, a menu opened on a photograph OUTSIDE it. Single scope, the
    //        single door, the CAPTURED target — unchanged by this round.
    bulk.borrow_mut().clear();
    app.set_ctx_open(false);
    crate::photo_menu::set_facts(&app, |m| {
        m.plural = false;
        m.tile_selected = false;
        m.header = "DSC_0421.NEF".into();
    });
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);
    assert!(app.get_bulk_actions_armed(), "premise: the selection is still live and armed");
    assert_eq!(shown(&app, "Copy RAW"), 2, "an off-selection target keeps the target-scoped rows");
    assert_eq!(shown(&app, "Copy JPG"), 2, "…including the format-named finished row");
    assert_eq!(shown(&app, "Copy RAW (2)"), 0, "…and the counted twins go with the scope");
    click_row(&app, "MainWindow::ctxmenu / MenuPanel::panel", "Copy RAW");
    assert_eq!(*single.borrow(), vec![(2, 1)], "it copies the menu's own target, kind 1");
    assert!(bulk.borrow().is_empty(), "…and dispatches no set-scoped copy at all");

    // ── (3) THE SELECTION-TILE TWIN, on ITS OWN predicate. Its other set-scoped rows (Flag /
    //        Reject / Delete) mount on `ctx-tile-selected`, so these do too — one menu, one scope.
    app.set_ctx_open(false);
    single.borrow_mut().clear();
    bulk.borrow_mut().clear();
    app.set_sel_ctx_idx(2);
    app.set_sel_ctx_x(300.0);
    app.set_sel_ctx_y(120.0);
    crate::photo_menu::show(&app, true);
    hover(&app, 600.0, 400.0);
    assert_eq!(shown(&app, "Copy RAW"), 2, "an UNSELECTED tile keeps the tile-scoped copies");
    // v1.0.0-rc (item 27, B4): the twins' counted rows mount on `ctx-plural` now — "counted rows only
    // from two selected" — so this block sets the predicate the menu really reads. The selection is
    // three photographs and the clicked tile is one of them, which is what `ctx-plural` MEANS.
    crate::photo_menu::set_facts(&app, |m| { m.tile_selected = true; m.plural = true; });
    hover(&app, 600.0, 400.0);
    assert_eq!(shown(&app, "Copy RAW (2)"), 2, "…and a SELECTED tile’s menu counts the whole set");
    assert_eq!(shown(&app, "Copy RAW"), 0, "…exclusively, exactly as on the twin");
    click_row(&app, "MainWindow::sctxmenu / MenuPanel::panel", "Copy both (3)");
    assert_eq!(*bulk.borrow(), vec![2], "the twin's counted row shares the ONE set-scoped door");
    assert!(single.borrow().is_empty());
    // The bold term's input, both ways (§1F4, the owner: "Clear selection (N)" is bold exactly while it
    // counts; the rig reads no font weight). `clear_selection_label` is the ONE composer of the string
    // this row renders, so these two states ARE the two the weight discriminates.
    app.set_count_selected(3);
    assert!(app.get_count_selected() > 0, "n > 0: the bold term is true…");
    assert_eq!(crate::support::clear_selection_label(3), "Clear selection (3)", "…and the label counts");
    app.set_count_selected(0);
    assert!(app.get_count_selected() == 0, "n == 0: the bold term is false…");
    assert_eq!(crate::support::clear_selection_label(0), "Clear selection", "…and the count is gone");

    app.set_sel_ctx_open(false);
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = false);
    app.set_count_selected(0);
    app.set_info_open(true);
}

/// v1.0.0-rc (queue item 27, §2 R2 — sheet 2.1 B4, OWNER RULING) — **A COUNTED ROW NEEDS TWO
/// SELECTED, AND THE TILE MENU GAINS THE SINGLE MARK VERBS IT NEVER HAD.**
///
/// The owner's B4: *"yes, counted rows only from two selected"*. Every counted row in the
/// Selection-tile menu mounted on `ctx-tile-selected`, which is TRUE at a selection of ONE — so
/// right-clicking the one photograph you had ctrl-clicked offered "Flag 1" / "Delete 1 photo…"
/// over a set of one, in a menu whose header named the FILE. The gate becomes the photo menu's own
/// `ctx-plural` (`bulk_scoped && n_sel > 1`), and the `!ctx-plural` arm gains the three single mark
/// verbs — WITHOUT them B4 would leave a one-photo selection with no way to flag from its own tile
/// menu, which is a regression from "Flag 1", a row that worked.
///
/// FALSIFIER (L28): put any one counted row back on `ctx-tile-selected` and block 1's absence
/// assert for that row reddens; delete any single mark row from the `!ctx-plural` arm and block 1's
/// presence assert for it reddens; mount the singles unconditionally and block 2's exclusivity
/// assert reddens (two scopes in one menu, the J2 defect).
#[test]
fn the_tile_menus_counted_rows_need_two_selected() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 1000.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(false); // the EXIF cull row carries its own "Flag" — park it (the B1 rule)
    let shown = |a: &ui::MainWindow, s: &str| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, s).count()
    };
    // The published state of a THREE-photo selection, so the counted strings are distinguishable
    // from the single ones in every block (`bulk_copy_row_label` drops its "(n)" at n <= 1, which
    // is exactly why the copy rows are driven at three here and not at one).
    crate::photo_menu::set_facts(&app, |m| {
        m.has_finished = true;
        m.has_raw = true;
        m.copy_fmt_label = "Copy JPG".into();
        m.bulk_copy_fin_label = "Copy JPG (3)".into();
        m.bulk_copy_raw_label = "Copy RAW (3)".into();
        m.bulk_copy_both_label = "Copy both (3)".into();
        m.bulk_copy_fin_on = true;
        m.bulk_copy_raw_on = true;
        m.bulk_copy_both_on = true;
        m.bulk_flag_label = "Flag 3".into();
        m.bulk_reject_label = "Reject 3".into();
        m.bulk_unmark_label = "Unmark 3".into();
        m.bulk_delete_label = "Delete 3 photos…".into();
    });
    app.set_sel_ctx_idx(0);
    app.set_sel_ctx_x(300.0);
    app.set_sel_ctx_y(120.0);

    // ── (1) A SELECTION OF ONE CONTAINING THE CLICKED TILE — `ctx-tile-selected` true,
    //        `ctx-plural` false. This is the state B4 retires.
    app.set_count_selected(1);
    crate::photo_menu::set_facts(&app, |m| { m.tile_selected = true; m.plural = false; });
    crate::photo_menu::show(&app, true);
    hover(&app, 600.0, 400.0);
    assert_eq!(shown(&app, "Flag"), 2, "B4: at ONE selected the tile menu shows the SINGLE mark row (row + its Text)");
    assert_eq!(shown(&app, "Reject"), 2, "…and Reject");
    assert_eq!(shown(&app, "Unmark"), 2, "…and Unmark, a verb this menu never carried in any scope");
    assert_eq!(shown(&app, "Flag 3"), 0, "…and NO counted row is mounted below two");
    assert_eq!(shown(&app, "Unmark 3"), 0, "…none of them");
    assert_eq!(shown(&app, "Delete 3 photos…"), 0, "…including the destructive one");
    assert_eq!(shown(&app, "Copy JPG"), 2, "…and the copy rows move to the same gate: the tile-scoped singles");
    assert_eq!(shown(&app, "Copy JPG (3)"), 0, "…exclusively");

    // ── (2) TWO OR MORE: the counted group replaces them, and Unmark N is the fourth (B1 ii).
    app.set_count_selected(3);
    crate::photo_menu::set_facts(&app, |m| m.plural = true);
    hover(&app, 600.0, 400.0);
    assert_eq!(shown(&app, "Flag 3"), 2, "the counted group is the menu's mark surface from two up");
    assert_eq!(shown(&app, "Reject 3"), 2, "…and Reject");
    assert_eq!(shown(&app, "Unmark 3"), 2, "…and the FOURTH row this round adds (B1 ii)");
    assert_eq!(shown(&app, "Delete 3 photos…"), 2, "…and the counted delete");
    assert_eq!(shown(&app, "Copy JPG (3)"), 2, "…and the counted copies, on the same predicate");
    assert_eq!(shown(&app, "Flag"), 0, "EXCLUSIVE: the single mark rows are gone while plural");
    assert_eq!(shown(&app, "Unmark"), 0, "…all three of them");
    assert_eq!(shown(&app, "Copy JPG"), 0, "…and the single copies with them");
    assert_eq!(shown(&app, "Delete this photo…"), 2, "…while the tile-scoped delete stands in BOTH scopes");

    app.set_sel_ctx_open(false);
    crate::photo_menu::set_facts(&app, |m| { m.tile_selected = false; m.plural = false; });
    app.set_count_selected(0);
    app.set_info_open(true);
}

/// v1.0.0-rc (queue item 27, §2 R3 + R4 — sheet 2.1 B1 iii + B7, OWNER RULING) — **THE SELECT ROW
/// NAMES THE MEMBERSHIP ITS CLICK TOGGLES, AND BOTH MENUS OFFER "SELECT ALL".**
///
/// B1 iii: *"the 'Select' row reads 'Select' / 'Deselect' by state"*. The row dispatches
/// `sel-gesture(idx, 0, …)` — kind 0 is a TOGGLE — under a label that always said "Select", so on a
/// photograph already in the set the word stated the opposite of what the click did (L20).
/// `ctx-tile-selected` is `sel_ctx_set.contains(t)` for the RESOLVED target, which is exactly the
/// membership the toggle flips.
///
/// B7: *"yes, a 'Select all' row"* — one new row on both menus, directly after Select/Deselect, on
/// the Ctrl+A ladder's OWN gate (`!modal-open && !capture-armed && !compare && !immersive` plus
/// "there is something to select"), because a row whose key is dead in a mode must be dead there too
/// (L21/L26).
///
/// FALSIFIER (L28): bind either Select row's text back to the literal "Select" and block 1/3
/// reddens; delete either "Select all" row and its own presence assert reddens; drop the
/// `capture-armed` term from the enablement and block 2's capture case reddens; drop `count-all > 0`
/// and block 2's empty-folder case reddens.
#[test]
fn the_select_row_names_its_state_and_both_menus_offer_select_all() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 1000.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(false);
    app.set_capture_armed(false);
    app.set_count_all(24);
    crate::photo_menu::set_facts(&app, |m| m.header = "DSC_0421.NEF".into());
    app.set_sc_select_all("Ctrl+A".into());
    let shown = |a: &ui::MainWindow, s: &str| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, s).count()
    };
    // The ROW, by its button role — a MenuItem answers the label lookup twice (row + its Text).
    let row_enabled = |a: &ui::MainWindow, s: &str| -> Option<bool> {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, s)
            .find(|e| e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::Button))
            .and_then(|e| e.accessible_enabled())
    };

    // ── (1) THE PHOTO MENU, both states of the membership.
    crate::photo_menu::set_facts(&app, |m| m.idx = 3);
    app.set_ctx_x(200.0);
    app.set_ctx_y(20.0);
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = false);
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);
    assert_eq!(shown(&app, "Select"), 2, "a target OUTSIDE the set: the row offers to select it");
    assert_eq!(shown(&app, "Deselect"), 0, "…and only that");
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = true);
    hover(&app, 600.0, 300.0);
    assert_eq!(shown(&app, "Deselect"), 2, "a target INSIDE the set: the word is what the toggle will do");
    assert_eq!(shown(&app, "Select"), 0, "…exclusively — a two-literal state ternary, never both rows");

    // ── (2) "SELECT ALL", on the Ctrl+A ladder's own four terms.
    assert_eq!(shown(&app, "Select all"), 2, "B7: the row is on the photo menu");
    // THE CAP. `sc-select-all` is a FIXED chord like Ctrl+C / Ctrl+D (spelled in the FocusScope
    // ladder, not in ACTIONS); the rig sets it above, and the row wears it as its description.
    assert_eq!(
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, "Select all")
            .find(|e| e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::Button))
            .and_then(|e| e.accessible_description())
            .as_deref(),
        Some("Ctrl+A"),
        "the row wears the chord it performs"
    );
    assert_eq!(row_enabled(&app, "Select all"), Some(true), "…live in the ordinary state");
    app.set_compare(true);
    hover(&app, 600.0, 300.0);
    assert_eq!(row_enabled(&app, "Select all"), Some(false), "compare: the chord is refused there, so the row is too");
    app.set_compare(false);
    app.set_capture_armed(true);
    hover(&app, 600.0, 300.0);
    assert_eq!(row_enabled(&app, "Select all"), Some(false), "a rebind is listening: no chord may act, and no row either");
    app.set_capture_armed(false);
    app.set_count_all(0);
    hover(&app, 600.0, 300.0);
    assert_eq!(row_enabled(&app, "Select all"), Some(false), "an empty folder has nothing to select (L15)");
    app.set_count_all(24);
    hover(&app, 600.0, 300.0);
    assert_eq!(row_enabled(&app, "Select all"), Some(true), "…and it comes back with the folder");

    // ── (2b) WITH THE REVIEW PANEL OPEN THE TERM IS THE PANEL'S OWN FEED, because that is what
    //        the handler returns early on. `count-all` is the FOLDER's emptiness;
    //        `on_select_all_displayed` reads `Shared::displayed_order`, which while the panel is
    //        open IS the panel's filtered feed — so with a filter matching nothing (the Rejected
    //        filter in a folder with no rejects) a folder term would leave a LIT row whose click
    //        does nothing (L15). `sel-row-count` is that feed's row count as its producer publishes
    //        it (here `show_whole_list`), and the panel's own empty-state copy is mounted on the
    //        same count (`rv-row-count == 0`), so the row, the panel's own words and the handler
    //        read ONE term.
    app.set_sel_open(true);
    crate::review_rows_tests::show_whole_list(&app, sel_rows(0));
    hover(&app, 600.0, 300.0);
    assert_eq!(row_enabled(&app, "Select all"), Some(false), "an open panel filtered to nothing displays nothing to select (L15)");
    crate::review_rows_tests::show_whole_list(&app, sel_rows(3));
    hover(&app, 600.0, 300.0);
    assert_eq!(row_enabled(&app, "Select all"), Some(true), "…and a feed with rows lights it again");
    crate::review_rows_tests::show_whole_list(&app, sel_rows(0));
    app.set_sel_open(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(
        row_enabled(&app, "Select all"),
        Some(true),
        "…while a CLOSED panel is back on the FOLDER's count — the strip and the dock show everything, and a filter with no surface must not narrow the row"
    );
    app.set_ctx_open(false);

    // ── (3) THE TWIN. The two menus have been twinned since v0.8.131; a row that reached only one
    //        of them is the drift twinning exists to prevent.
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = false);
    app.set_sel_ctx_idx(2);
    app.set_sel_ctx_x(300.0);
    app.set_sel_ctx_y(120.0);
    crate::photo_menu::show(&app, true);
    hover(&app, 600.0, 400.0);
    assert_eq!(shown(&app, "Select"), 2, "the tile menu's row reads the same membership…");
    assert_eq!(shown(&app, "Deselect"), 0);
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = true);
    hover(&app, 600.0, 400.0);
    assert_eq!(shown(&app, "Deselect"), 2, "…and flips with it");
    assert_eq!(shown(&app, "Select"), 0);
    assert_eq!(shown(&app, "Select all"), 2, "…and carries the B7 row too");
    assert_eq!(row_enabled(&app, "Select all"), Some(true), "…on the same gate");

    app.set_sel_ctx_open(false);
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = false);
    app.set_info_open(true);
}

/// v1.0.0-rc (queue item 27, §2 R7 — sheet 2.1 B1 i, OWNER RULING) — **THE PHOTO MENU'S TWO DELETE
/// ROWS GO THROUGH THEIR OWN DOORS.**
///
/// B1 i: *"add 'Delete N photos…' to the stage/filmstrip menu and rename the single row 'Delete this
/// photo…'"*. The menu had ONE delete row, a bare "Delete…", which deleted the target — beside a
/// header reading "12 images" and a Del key that has opened the PLURAL confirm since v0.8.135. The
/// plural row dispatches `bulk-delete-ask` (the only door to the count-naming confirm) and the
/// renamed single row keeps `delete-shot`, target-scoped.
///
/// WHAT THIS ROW ASSERTS, and why (declared limitation, L28): the rig binds no Rust handlers, so
/// `confirm-kind` / `del-bulk` are written by bodies that do not exist here. What it CAN read is the
/// DOOR each row dispatches through, which is the whole of the change — the two doors' own confirm
/// behaviour is `open_bulk_delete`'s and `open_delete_confirm`'s, both already pinned in main.rs.
///
/// FALSIFIER (L28): point the plural row at `delete-shot` and block 1's door assert reddens; delete
/// the plural row and its lookup panics; leave the bottom row named "Delete…" and block 1's rename
/// assert reddens; mount the plural row unconditionally and block 2 reddens.
#[test]
fn the_photo_menus_two_delete_rows_go_through_their_own_doors() {
    use i_slint_core::items::PointerEventButton;
    use std::cell::RefCell;
    use std::rc::Rc;
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 1000.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(false);
    let single: Rc<RefCell<Vec<i32>>> = Rc::new(RefCell::new(Vec::new()));
    let bulk: Rc<RefCell<u32>> = Rc::new(RefCell::new(0));
    {
        let s = single.clone();
        app.on_delete_shot(move |i| s.borrow_mut().push(i));
    }
    {
        let b = bulk.clone();
        app.on_bulk_delete_ask(move || *b.borrow_mut() += 1);
    }
    let shown = |a: &ui::MainWindow, s: &str| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, s).count()
    };
    let click_row = |a: &ui::MainWindow, panel: &str, label: &str| {
        let p = crate::test_rig::find(a, panel).into_iter()
            .next()
            .unwrap_or_else(|| panic!("the {panel} menu is mounted"));
        let (pp, ps) = (p.absolute_position(), p.size());
        let row = i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, label)
            .find(|e| {
                let q = e.absolute_position();
                e.size().width > 1.0 && q.x >= pp.x && q.x < pp.x + ps.width && q.y >= pp.y && q.y < pp.y + ps.height
            })
            .unwrap_or_else(|| panic!("the row \"{label}\" inside {panel}"));
        let (rp, rs) = (row.absolute_position(), row.size());
        click(a, rp.x + rs.width / 2.0, rp.y + rs.height / 2.0, PointerEventButton::Left);
    };

    // ── (1) PLURAL: both rows are on the glass, and each goes to its own door.
    app.set_count_selected(12);
    crate::photo_menu::set_facts(&app, |m| {
        m.tile_selected = true;
        m.plural = true;
        m.bulk_delete_label = "Delete 12 photos…".into();
        m.target = -1;
        m.idx = 4;
    });
    app.set_ctx_x(200.0);
    app.set_ctx_y(20.0);
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);
    assert_eq!(shown(&app, "Delete 12 photos…"), 2, "the counted row (row + its Text)");
    assert_eq!(shown(&app, "Delete this photo…"), 2, "…and the renamed single row, which says whose photo it is");
    assert_eq!(shown(&app, "Delete…"), 0, "the bare verb is gone — its scope was the one thing the user had to infer");
    click_row(&app, "MainWindow::ctxmenu / MenuPanel::panel", "Delete 12 photos…");
    assert_eq!(*bulk.borrow(), 1, "the counted row raises the PLURAL confirm's only door");
    assert!(single.borrow().is_empty(), "…and never the target-scoped one");
    // EVERY ROW IN THESE MENUS CLOSES ITS MENU (`root.ctx-open = false` is in every `clicked`
    // arm), so a second click needs the menu re-opened and re-laid-out. Stated rather than
    // worked around: the close IS the behaviour, and a helper that hid it would make the next
    // reader think a menu survives its own row.
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);
    click_row(&app, "MainWindow::ctxmenu / MenuPanel::panel", "Delete this photo…");
    assert_eq!(*single.borrow(), vec![4], "…while the single row deletes the menu's own target");
    assert_eq!(*bulk.borrow(), 1, "…and raises no second plural ask");

    // ── (2) SINGLE: the counted row is not there at all.
    app.set_ctx_open(false);
    crate::photo_menu::set_facts(&app, |m| { m.plural = false; m.tile_selected = false; });
    app.set_count_selected(0);
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);
    assert_eq!(shown(&app, "Delete 12 photos…"), 0, "no selection, no counted row");
    assert_eq!(shown(&app, "Delete this photo…"), 2, "…and the single row is what a single-target menu offers");

    app.set_ctx_open(false);
    app.set_info_open(true);
}

/// v1.0.0-rc (queue item 27, §2 R9 — the OWNER'S GATE, MEASURED) — **BOTH MENUS, TALLEST, AT THE
/// APP'S MINIMUM WINDOW; AND THE FOUR NATURAL HEIGHTS.**
///
/// The owner's condition on the whole of sheet 2.1 was *"double check if it fits in the current
/// interface spacing"*. The arithmetic answer is §0 of the round's spec; this is the measurement.
/// At **560×400** — the window's own `min-height: 400px` — the overlay is 356px, the cap is
/// `parent.height - 16` = 340, and no state of either menu has fitted that since v0.8.120. What the
/// tree already carries is the absorber: a capped `GlassPanel` over a `Flickable` whose
/// `viewport-height` is the body's preferred height, plus the shared `PanelBottomFade`. So the claim
/// this round owes is REACHABILITY: the cap engages, the body really is taller than its viewport,
/// and the LAST row — the destructive one — is reachable by the wheel and lands inside the panel.
///
/// Then the four naturals, at windows tall enough for the cap to be INERT (the v0.8.122 M2 lesson:
/// a natural-height pin taken under an engaged cap measures the cap). The plural photo menu's 955
/// needs a cap of at least 955, i.e. a window of 1015px or taller; 1100 is used here. Every number
/// below is the number the assert holds
/// (D-V3) — photo 922 single / 955 plural, tile 813 single / 846 plural (17 November 2026: 33 less each, the
/// row "Open in viewer" left the tile menu; 30 November 2026: 43 more each, "Copy path" and its separator), derived in §0 from the
/// menus' own constants (MenuItem 30, MenuSep 7, header 32, star row 32, body padding 3, spacing 3)
/// and measured here.
///
/// FALSIFIER (L28): drop the `min(…, parent.height - 16px)` cap from either panel and block 1's
/// 340px assert reddens; make either `Flickable` non-interactive and the wheel walk stops moving,
/// reddening its own progress assert; add or remove any row and the naturals redden by 33px each.
#[test]
fn both_context_menus_fit_the_minimum_window_and_pin_their_naturals() {
    let app = boot();
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(false);
    app.set_capture_armed(false);
    app.set_count_all(24);
    crate::photo_menu::set_facts(&app, |m| m.header = "12 images".into());
    // THE TALLEST STATE OF BOTH MENUS: plural, every counted row mounted, every copy row live.
    app.set_count_selected(12);
    crate::photo_menu::set_facts(&app, |m| {
        m.tile_selected = true;
        m.plural = true;
        m.has_finished = true;
        m.has_raw = true;
        m.bulk_copy_fin_on = true;
        m.bulk_copy_raw_on = true;
        m.bulk_copy_both_on = true;
        m.bulk_copy_fin_label = "Copy JPG (12)".into();
        m.bulk_copy_raw_label = "Copy RAW (12)".into();
        m.bulk_copy_both_label = "Copy both (12)".into();
        m.bulk_flag_label = "Flag 12".into();
        m.bulk_reject_label = "Reject 12".into();
        m.bulk_unmark_label = "Unmark 12".into();
        m.bulk_delete_label = "Delete 12 photos…".into();
        m.rate_label = "Rate 12".into();
        m.clear_sel_label = "Clear selection (12)".into();
    });

    let hnd = |id: &str| -> i_slint_backend_testing::ElementHandle {
        crate::test_rig::find(&app, id).into_iter()
            .next()
            .unwrap_or_else(|| panic!("{id} is mounted"))
    };
    // The last row of BOTH menus, found INSIDE the named panel's own box.
    let last_row_in = |panel: &str| -> Option<(f32, f32)> {
        let p = hnd(panel);
        let (pp, ps) = (p.absolute_position(), p.size());
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, "Delete this photo…")
            .find(|e| {
                let q = e.absolute_position();
                e.size().width > 1.0 && q.x >= pp.x && q.x < pp.x + ps.width
            })
            .map(|e| (e.absolute_position().y, e.size().height))
    };
    // Walk a menu's Flickable to its bottom stop with the wheel; returns the settled viewport-y
    // (the scrolled body's own offset inside its viewport, which is what `viewport-y` IS).
    let walk = |flick: &str, body: &str, x: f32, y: f32| -> f32 {
        let vy = || hnd(body).absolute_position().y - hnd(flick).absolute_position().y;
        let mut last = vy();
        for _ in 0..80 {
            wheel(&app, x, y, -120.0);
            let now = vy();
            if (now - last).abs() < 0.01 {
                break;
            }
            last = now;
        }
        last
    };

    // ── (1) THE PHOTO MENU AT 560×400 — the cap engages, the body overflows, the wheel reaches the
    //        last row and it lands inside the panel.
    app.window().set_size(slint::LogicalSize::new(560.0, 400.0));
    app.set_ctx_x(100.0);
    app.set_ctx_y(100.0);
    crate::photo_menu::show(&app, false);
    hover(&app, 200.0, 200.0);
    let h_min = hnd("MainWindow::ctxmenu / MenuPanel::panel").size().height;
    assert!(
        (h_min - 340.0).abs() < 0.5,
        "400 - 44 (the title bar) - 16 (the panel's own 8px margins) = 340px of menu at the app's \
         own minimum window (got {h_min})"
    );
    assert!(
        hnd("MainWindow::ctxmenu / MenuPanel::body").size().height > hnd("MainWindow::ctxmenu / MenuPanel::flick").size().height + 1.0,
        "…and the body really does continue below the clip edge, else the walk proves nothing"
    );
    assert!(last_row_in("MainWindow::ctxmenu / MenuPanel::panel").is_none(), "premise: the last row is NOT reachable unscrolled");
    let vy = walk("MainWindow::ctxmenu / MenuPanel::flick", "MainWindow::ctxmenu / MenuPanel::body", 200.0, 200.0);
    assert!(vy < -1.0, "the wheel really scrolls this menu (settled viewport-y {vy})");
    let (rp, rh) = last_row_in("MainWindow::ctxmenu / MenuPanel::panel").expect("the LAST row is reachable by the wheel");
    let (pp, ps) = (hnd("MainWindow::ctxmenu / MenuPanel::panel").absolute_position(), hnd("MainWindow::ctxmenu / MenuPanel::panel").size());
    assert!(
        rp >= pp.y - 0.5 && rp + rh <= pp.y + ps.height + 0.5,
        "…and its box lands INSIDE the panel's (row {rp}..{}, panel {}..{})",
        rp + rh,
        pp.y,
        pp.y + ps.height
    );
    app.set_ctx_open(false);

    // ── (2) THE TWIN, same window, same walk.
    app.set_sel_ctx_idx(2);
    app.set_sel_ctx_x(100.0);
    app.set_sel_ctx_y(120.0);
    crate::photo_menu::show(&app, true);
    hover(&app, 200.0, 200.0);
    let sh_min = hnd("MainWindow::sctxmenu / MenuPanel::panel").size().height;
    assert!((sh_min - 340.0).abs() < 0.5, "the twin takes the same 340px cap (got {sh_min})");
    assert!(
        hnd("MainWindow::sctxmenu / MenuPanel::body").size().height > hnd("MainWindow::sctxmenu / MenuPanel::flick").size().height + 1.0,
        "…and overflows it too"
    );
    let svy = walk("MainWindow::sctxmenu / MenuPanel::flick", "MainWindow::sctxmenu / MenuPanel::body", 200.0, 200.0);
    assert!(svy < -1.0, "the wheel scrolls the twin (settled viewport-y {svy})");
    let (srp, srh) = last_row_in("MainWindow::sctxmenu / MenuPanel::panel").expect("the twin's LAST row is reachable too");
    let (spp, sps) = (hnd("MainWindow::sctxmenu / MenuPanel::panel").absolute_position(), hnd("MainWindow::sctxmenu / MenuPanel::panel").size());
    assert!(
        srp >= spp.y - 0.5 && srp + srh <= spp.y + sps.height + 0.5,
        "…and lands inside the twin's panel (row {srp}..{}, panel {}..{})",
        srp + srh,
        spp.y,
        spp.y + sps.height
    );
    app.set_sel_ctx_open(false);

    // ── (3) THE FOUR NATURALS, at a window tall enough for the cap to be inert (1015px is the floor
    //        for 955; 1100 is used).
    app.window().set_size(slint::LogicalSize::new(1200.0, 1100.0));
    app.set_ctx_y(20.0);
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);
    let photo_plural = hnd("MainWindow::ctxmenu / MenuPanel::panel").size().height;
    assert!(
        (photo_plural - 955.0).abs() < 1.0,
        "photo · plural = 846 + 33 (Select all) + 33 (Delete 12 photos…) + 43 (Copy path, its separator) = 955 (got {photo_plural})"
    );
    crate::photo_menu::set_facts(&app, |m| { m.plural = false; m.tile_selected = false; });
    hover(&app, 600.0, 300.0);
    let photo_single = hnd("MainWindow::ctxmenu / MenuPanel::panel").size().height;
    assert!(
        (photo_single - 922.0).abs() < 1.0,
        "photo · single = 846 + 33 (Select all) + 43 (Copy path, its separator) = 922 (got {photo_single})"
    );
    app.set_ctx_open(false);

    app.set_sel_ctx_y(20.0);
    crate::photo_menu::show(&app, true);
    hover(&app, 600.0, 300.0);
    let tile_single = hnd("MainWindow::sctxmenu / MenuPanel::panel").size().height;
    assert!(
        (tile_single - 813.0).abs() < 1.0,
        "tile · single = 671 + 33 (Select all) + 99 (the three single mark rows) - 33 (Open in viewer, removed) + 43 (Copy path, its separator) = 813 (got {tile_single})"
    );
    crate::photo_menu::set_facts(&app, |m| { m.tile_selected = true; m.plural = true; });
    hover(&app, 600.0, 300.0);
    let tile_plural = hnd("MainWindow::sctxmenu / MenuPanel::panel").size().height;
    assert!(
        (tile_plural - 846.0).abs() < 1.0,
        "tile · plural = 770 + 33 (Select all) + 33 (Unmark 12) - 33 (Open in viewer, removed) + 43 (Copy path, its separator) = 846 (got {tile_plural})"
    );
    assert!(
        (tile_plural - tile_single - 33.0).abs() < 1.0,
        "…and the scope difference is exactly the fourth counted row against the three singles"
    );
    app.set_sel_ctx_open(false);

    // ── (4) THE REPORT BLOCK — the sentence §0 hands the sheet. At a 950px window (cap 890) the
    //        photo menu scrolls and the tile menu still fits, which is the whole of what changes for
    //        a user who never touches the minimum. (30 November 2026: 900 -> 950px; with "Copy path" the
    //        tile menu's 846 no longer fits a 900px window's 840 cap: there both menus scroll.)
    app.window().set_size(slint::LogicalSize::new(1200.0, 950.0));
    app.set_ctx_y(20.0);
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);
    let capped = hnd("MainWindow::ctxmenu / MenuPanel::panel").size().height;
    assert!((capped - 890.0).abs() < 0.5, "950 - 44 - 16 = 890: the photo menu's plural body is capped (got {capped})");
    assert!(
        hnd("MainWindow::ctxmenu / MenuPanel::body").size().height > hnd("MainWindow::ctxmenu / MenuPanel::flick").size().height + 1.0,
        "…and it scrolls at 950px, which is what §0 reports to the sheet"
    );
    app.set_ctx_open(false);
    crate::photo_menu::show(&app, true);
    hover(&app, 600.0, 300.0);
    let fits = hnd("MainWindow::sctxmenu / MenuPanel::panel").size().height;
    assert!((fits - 846.0).abs() < 1.0, "…while the tile menu's 846 still FITS the same 890 cap (got {fits})");
    assert!(
        (hnd("MainWindow::sctxmenu / MenuPanel::body").size().height - hnd("MainWindow::sctxmenu / MenuPanel::flick").size().height).abs() < 0.5,
        "…so its absorber stays inert there, and the fade can never veil it"
    );

    app.set_sel_ctx_open(false);
    crate::photo_menu::set_facts(&app, |m| { m.tile_selected = false; m.plural = false; });
    app.set_count_selected(0);
    app.set_info_open(true);
}

/// v1.0.0-rc (queue item 27, §2 R5 + R6 — sheet 2.1 B2 b + B3 b, OWNER RULINGS) — **THE PLURAL
/// ROTATE AND REVEAL ROWS ARE ON BOTH MENUS, AND THEY GO THROUGH THE SET'S OWN DOORS.**
///
/// B2 (b) and B3 (b) create the round's two new index-free doors, `bulk-rotate(dir)` and
/// `reveal-selected()`. What the rig can read is the two halves that matter and that no unit row
/// can see: WHICH row is mounted in each scope, and WHICH callback its click reaches. The labels
/// themselves are composed in Rust and pinned by `multiselect_menu_tests`; the weight is paint.
///
/// The photo menu's plural rotate rows carry the R / Shift+R caps, and that is honest here for the
/// same reason the plural copy rows carry Ctrl+C: while a selection is armed the key goes through
/// the same door (`the_rotate_keys_route_to_the_plural_door_while_armed` pins that arm). The tile
/// menu carries no caps at all — its own blanket v0.8.42 rule.
///
/// FALSIFIER (L28): point either plural row at `rotate-shot` / `reveal-shot` and block 1's door
/// assert reddens; delete an `if root.ctx-plural` guard and block 1's exclusivity assert reddens
/// (both arms mount); mount the tile menu's twins on `ctx-tile-selected` and block 3 reddens at a
/// selection of one containing the clicked tile.
#[test]
fn the_plural_rotate_and_reveal_rows_are_on_both_menus() {
    use i_slint_core::items::PointerEventButton;
    use std::cell::RefCell;
    use std::rc::Rc;
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 1000.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(false);

    let single_rot: Rc<RefCell<Vec<(i32, i32)>>> = Rc::new(RefCell::new(Vec::new()));
    let bulk_rot: Rc<RefCell<Vec<i32>>> = Rc::new(RefCell::new(Vec::new()));
    let single_rev: Rc<RefCell<Vec<i32>>> = Rc::new(RefCell::new(Vec::new()));
    let bulk_rev: Rc<RefCell<u32>> = Rc::new(RefCell::new(0));
    {
        let s = single_rot.clone();
        app.on_rotate_shot(move |i, d| s.borrow_mut().push((i, d)));
    }
    {
        let b = bulk_rot.clone();
        app.on_bulk_rotate(move |d| b.borrow_mut().push(d));
    }
    {
        let s = single_rev.clone();
        app.on_reveal_shot(move |i| s.borrow_mut().push(i));
    }
    {
        let b = bulk_rev.clone();
        app.on_reveal_selected(move || *b.borrow_mut() += 1);
    }
    let shown = |a: &ui::MainWindow, s: &str| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, s).count()
    };
    let click_row = |a: &ui::MainWindow, panel: &str, label: &str| {
        let p = crate::test_rig::find(a, panel).into_iter()
            .next()
            .unwrap_or_else(|| panic!("the {panel} menu is mounted"));
        let (pp, ps) = (p.absolute_position(), p.size());
        let row = i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, label)
            .find(|e| {
                let q = e.absolute_position();
                e.size().width > 1.0 && q.x >= pp.x && q.x < pp.x + ps.width && q.y >= pp.y && q.y < pp.y + ps.height
            })
            .unwrap_or_else(|| panic!("the row \"{label}\" inside {panel}"));
        let (rp, rs) = (row.absolute_position(), row.size());
        click(a, rp.x + rs.width / 2.0, rp.y + rs.height / 2.0, PointerEventButton::Left);
    };

    app.set_reveal_verb("Reveal in Explorer".into());
    crate::photo_menu::set_facts(&app, |m| {
        m.bulk_rot_cw_label = "Rotate 12 right".into();
        m.bulk_rot_ccw_label = "Rotate 12 left".into();
        m.reveal_label = "Reveal 12 in Explorer".into();
        m.rotate_blocked = false;
    });

    // ── (1) THE PHOTO MENU, PLURAL.
    app.set_count_selected(12);
    crate::photo_menu::set_facts(&app, |m| { m.tile_selected = true; m.plural = true; m.target = -1; m.idx = 4; });
    app.set_ctx_x(200.0);
    app.set_ctx_y(20.0);
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);
    assert_eq!(shown(&app, "Rotate 12 right"), 2, "the counted rotate row (row + its Text)");
    assert_eq!(shown(&app, "Rotate 12 left"), 2, "…and its CCW twin");
    assert_eq!(shown(&app, "Reveal 12 in Explorer"), 2, "…and the counted reveal row");
    assert_eq!(shown(&app, "Rotate right"), 0, "EXCLUSIVE: the single rows are gone while plural");
    assert_eq!(shown(&app, "Reveal in Explorer"), 0, "…including the single reveal verb");
    click_row(&app, "MainWindow::ctxmenu / MenuPanel::panel", "Rotate 12 right");
    assert_eq!(*bulk_rot.borrow(), vec![1], "the counted row turns the SELECTION, direction CW");
    // EVERY ROW IN THESE MENUS CLOSES ITS MENU (`root.ctx-open = false` is in every `clicked`
    // arm), so a second click needs the menu re-opened and re-laid-out. Stated rather than
    // worked around: the close IS the behaviour, and a helper that hid it would make the next
    // reader think a menu survives its own row.
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);
    click_row(&app, "MainWindow::ctxmenu / MenuPanel::panel", "Rotate 12 left");
    assert_eq!(*bulk_rot.borrow(), vec![1, -1], "…and its twin turns it the other way");
    // EVERY ROW IN THESE MENUS CLOSES ITS MENU (`root.ctx-open = false` is in every `clicked`
    // arm), so a second click needs the menu re-opened and re-laid-out. Stated rather than
    // worked around: the close IS the behaviour, and a helper that hid it would make the next
    // reader think a menu survives its own row.
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);
    click_row(&app, "MainWindow::ctxmenu / MenuPanel::panel", "Reveal 12 in Explorer");
    assert_eq!(*bulk_rev.borrow(), 1, "…and the counted reveal opens ONE window for the set");
    assert!(single_rot.borrow().is_empty() && single_rev.borrow().is_empty(), "…none of them through a single-shot door");

    // ── (2) SINGLE: the rows are the target-scoped ones, byte-unchanged.
    app.set_ctx_open(false);
    crate::photo_menu::set_facts(&app, |m| { m.plural = false; m.tile_selected = false; });
    app.set_count_selected(0);
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);
    assert_eq!(shown(&app, "Rotate right"), 2, "an unarmed menu keeps the single rotate rows");
    assert_eq!(shown(&app, "Reveal in Explorer"), 2, "…and the single reveal verb");
    assert_eq!(shown(&app, "Rotate 12 right"), 0, "…exclusively");
    click_row(&app, "MainWindow::ctxmenu / MenuPanel::panel", "Rotate right");
    assert_eq!(*single_rot.borrow(), vec![(4, 1)], "…and it rotates the menu's own target");
    // EVERY ROW IN THESE MENUS CLOSES ITS MENU (`root.ctx-open = false` is in every `clicked`
    // arm), so a second click needs the menu re-opened and re-laid-out. Stated rather than
    // worked around: the close IS the behaviour, and a helper that hid it would make the next
    // reader think a menu survives its own row.
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0);
    click_row(&app, "MainWindow::ctxmenu / MenuPanel::panel", "Reveal in Explorer");
    assert_eq!(*single_rev.borrow(), vec![-1], "…and reveals that one file");
    app.set_ctx_open(false);

    // ── (3) THE TWIN, on the SAME predicate (B4 unified them this round).
    bulk_rot.borrow_mut().clear();
    single_rot.borrow_mut().clear();
    single_rev.borrow_mut().clear();
    app.set_sel_ctx_idx(2);
    app.set_sel_ctx_x(300.0);
    app.set_sel_ctx_y(120.0);
    app.set_count_selected(1);
    crate::photo_menu::set_facts(&app, |m| m.tile_selected = true);
    crate::photo_menu::set_facts(&app, |m| m.plural = false); // a selection of ONE containing the clicked tile
    crate::photo_menu::show(&app, true);
    hover(&app, 600.0, 400.0);
    assert_eq!(shown(&app, "Rotate right"), 2, "at ONE selected the tile menu keeps its tile-scoped rotate");
    assert_eq!(shown(&app, "Rotate 12 right"), 0, "…and no counted row (B4)");
    app.set_count_selected(12);
    crate::photo_menu::set_facts(&app, |m| m.plural = true);
    hover(&app, 600.0, 400.0);
    assert_eq!(shown(&app, "Rotate 12 right"), 2, "…and from two up it counts, exactly as its twin does");
    assert_eq!(shown(&app, "Reveal 12 in Explorer"), 2, "…including reveal");
    assert_eq!(shown(&app, "Rotate right"), 0, "…exclusively");
    click_row(&app, "MainWindow::sctxmenu / MenuPanel::panel", "Rotate 12 left");
    assert_eq!(*bulk_rot.borrow(), vec![-1], "the twin's counted row shares the ONE set-scoped door");
    crate::photo_menu::show(&app, true);
    hover(&app, 600.0, 400.0);
    click_row(&app, "MainWindow::sctxmenu / MenuPanel::panel", "Reveal 12 in Explorer");
    assert_eq!(*bulk_rev.borrow(), 2, "…and so does its reveal");
    assert!(single_rot.borrow().is_empty() && single_rev.borrow().is_empty());

    app.set_sel_ctx_open(false);
    crate::photo_menu::set_facts(&app, |m| { m.tile_selected = false; m.plural = false; });
    app.set_count_selected(0);
    app.set_info_open(true);
}



#[test]
fn photo_menu_keys_and_mouse_share_target_and_do_not_fall_through() {
    use std::{cell::{Cell,RefCell},rc::Rc};
    use slint::platform::{Key,WindowEvent};
    let app=boot(); app.window().set_size(slint::LogicalSize::new(1400.,1700.));
    app.set_count_all(10); app.set_cur_idx(9); crate::photo_menu::set_facts(&app, |m| { m.idx = 4; m.target = 4; }); app.set_sel_ctx_idx(4);
    crate::photo_menu::set_facts(&app, |m| { m.has_finished = true; m.has_raw = true; }); crate::photo_menu::set_facts(&app, |m| m.rank_mode = 2);
    crate::photo_menu::set_facts(&app, |m| { m.copy_fmt_label = "Copy JPG".into(); m.flag = true; }); crate::photo_menu::set_facts(&app, |m| m.rating = 1);
    app.set_kb_del("Del".into());
    let calls=Rc::new(RefCell::new(Vec::<(String,i32,i32)>::new()));
    let sink=calls.clone(); app.on_sel_toggle_flag(move |id,menu| {assert!(menu);sink.borrow_mut().push(("flag".into(),id,0));});
    let sink=calls.clone(); app.on_sel_toggle_reject(move |id,menu| {assert!(menu);sink.borrow_mut().push(("reject".into(),id,0));});
    let sink=calls.clone(); app.on_sel_unmark(move |id,menu| {assert!(menu);sink.borrow_mut().push(("unflag".into(),id,0));});
    let sink=calls.clone(); app.on_sel_set_rating(move |id,r,menu| {assert!(menu);sink.borrow_mut().push(("rate".into(),id,r));});
    let sink=calls.clone(); app.on_rotate_shot(move |id,r| sink.borrow_mut().push(("rotate".into(),id,r)));
    let sink=calls.clone(); app.on_copy_files(move |id,kind| sink.borrow_mut().push(("copy".into(),id,kind)));
    let sink=calls.clone(); app.on_delete_shot(move |id| sink.borrow_mut().push(("delete".into(),id,0)));
    let sink=calls.clone(); app.on_bulk_mark(move |kind| sink.borrow_mut().push(("bulk-mark".into(),-1,kind)));
    let sink=calls.clone(); app.on_bulk_delete_ask(move || sink.borrow_mut().push(("bulk-delete".into(),-1,0)));
    let sink=calls.clone(); app.on_undo(move || sink.borrow_mut().push(("undo".into(),-1,0)));
    let fallback=Rc::new(Cell::new(0));
    let weak=app.as_weak(); let count=fallback.clone();
    app.on_key_typed(move |text, _repeat| {
        let a=weak.upgrade().unwrap();
        let action=match text.as_str() {"k"=>"flag","x"=>"reject","u"=>"unflag","r"=>"rotcw","1"=>"rate1",_=>return};
        if !a.invoke_menu_action(action.into(),true) { count.set(count.get()+1); }
    });
    let weak=app.as_weak(); let count=fallback.clone(); app.on_delete_key(move || {
        if !weak.upgrade().unwrap().invoke_menu_action("delete".into(),true) {count.set(count.get()+1);}
    });
    let weak=app.as_weak(); let count=fallback.clone(); app.on_copy_shortcut(move || {
        if !weak.upgrade().unwrap().invoke_menu_action("copy".into(),true) {count.set(count.get()+1);}
    });
    let send=|txt:&str| {
        app.window().dispatch_event(WindowEvent::KeyPressed{text:txt.into()});
        app.window().dispatch_event(WindowEvent::KeyReleased{text:txt.into()});
        i_slint_core::properties::ChangeTracker::run_change_handlers();
    };
    let open=|review: bool| {crate::photo_menu::set_open(&app, false, !review); crate::photo_menu::set_open(&app, true, review); hover(&app,1000.,300.);};
    for review in [false,true] { for compare in [false,true] {
        app.set_compare(compare); app.set_count_selected(3); crate::photo_menu::set_facts(&app, |m| m.plural = false);
        for (k,verb,n) in [("k","flag",0),("x","reject",0),("u","unflag",0),("r","rotate",1)] {
            open(review); send(k);
            assert_eq!(calls.borrow().last().unwrap(),&(verb.into(),4,n));
            assert!(!app.get_ctx_open() && !app.get_sel_ctx_open());
            assert_eq!(app.get_cur_idx(),9,"right-click action never navigates to its target");
        }
        open(review); key(&app,Key::Delete);
        assert_eq!(calls.borrow().last().unwrap(), &("delete".into(),4,0),"compare menu can target a concrete photo");
        open(review);
        app.window().dispatch_event(WindowEvent::KeyPressed{text:Key::Control.into()}); send("c");
        app.window().dispatch_event(WindowEvent::KeyReleased{text:Key::Control.into()});
        assert_eq!(calls.borrow().last().unwrap(), &("copy".into(),4,2));
        app.set_same_key_clear(false); open(review); send("1");
        assert_eq!(calls.borrow().last().unwrap(), &("rate".into(),4,1));
        app.set_same_key_clear(true); open(review); send("1");
        assert_eq!(calls.borrow().last().unwrap(), &("rate".into(),4,0));
        // Mouse Flag goes through the same command body; compare its target with the key.
        open(review);
        let row=i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app,"MenuItem").find(|e|e.accessible_label().is_some_and(|s|s=="Flag")).unwrap();
        let pos=row.absolute_position(); let size=row.size();
        click(&app,pos.x+size.width/2.,pos.y+size.height/2.,i_slint_core::items::PointerEventButton::Left);
        assert_eq!(calls.borrow().last().unwrap(), &("flag".into(),4,0));
        for edge in [1.,size.width-1.] {
            open(review);
            click(&app,pos.x+edge,pos.y+size.height/2.,i_slint_core::items::PointerEventButton::Left);
            assert_eq!(calls.borrow().last().unwrap(), &("flag".into(),4,0),"full-width highlight has a matching hit area");
            assert!(!app.get_ctx_open() && !app.get_sel_ctx_open());
        }
    }}
    assert_eq!(fallback.get(),0,"contextual keys execute once, never through the global fallback");
    open(false);
    app.window().dispatch_event(WindowEvent::KeyPressed{text:"k".into()});
    let repeated_at=calls.borrow().len();
    for _ in 0..3 {app.window().dispatch_event(WindowEvent::KeyPressRepeated{text:"k".into()});}
    app.window().dispatch_event(WindowEvent::KeyReleased{text:"k".into()});
    assert_eq!(calls.borrow().len(),repeated_at);
    assert_eq!(fallback.get(),0,"held key cannot spill into the closed-menu global target");
    app.set_compare(false); crate::photo_menu::set_facts(&app, |m| m.plural = true); app.set_count_selected(3);
    open(false); send("k"); assert_eq!(calls.borrow().last().unwrap(), &("bulk-mark".into(),-1,0));
    open(true); key(&app,Key::Delete); assert_eq!(calls.borrow().last().unwrap(), &("bulk-delete".into(),-1,0));
    app.set_can_cull_undo(true); open(false);
    app.window().dispatch_event(WindowEvent::KeyPressed{text:Key::Control.into()}); send("z");
    app.window().dispatch_event(WindowEvent::KeyReleased{text:Key::Control.into()});
    assert_eq!(calls.borrow().last().unwrap(), &("undo".into(),-1,0));
    let before=calls.borrow().len();
    app.on_context_stale(||true); open(false); send("k");
    assert_eq!(calls.borrow().len(),before); assert!(!app.get_ctx_open());
    assert_eq!(fallback.get(),0,"a stale context consumes the key rather than acting on the new photo");
    app.on_context_stale(||false); open(false); app.set_settings_open(true);
    assert!(app.invoke_menu_action("flag".into(),true)); assert_eq!(calls.borrow().len(),before);
    app.set_settings_open(false); app.set_ctx_open(false); app.set_sel_ctx_open(false); send("k");
    assert_eq!(fallback.get(),1,"closed menus keep the established global route");
}

#[test]
fn photo_menu_hover_spans_panel_and_cropped_backdrop_stays_in_content_coordinates() {
    let app=boot(); app.window().set_size(slint::LogicalSize::new(1400.,1700.));
    crate::photo_menu::set_facts(&app, |m| { m.idx = 1; m.target = 1; }); app.set_sel_ctx_idx(1);
    app.set_ctx_x(100.);app.set_ctx_y(60.); app.set_sel_ctx_x(100.);app.set_sel_ctx_y(104.);
    for review in [false,true] {
        crate::photo_menu::set_open(&app, false, !review);crate::photo_menu::set_open(&app, true, review);hover(&app,1000.,300.);
        let panel=crate::test_rig::find(&app,if review {"MainWindow::sctxmenu / MenuPanel::panel"} else {"MainWindow::ctxmenu / MenuPanel::panel"}).into_iter().next().unwrap();
        let row=i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app,"MenuItem").find(|e|e.accessible_label().is_some_and(|s|s=="Flag")).unwrap();
        let pp=panel.absolute_position();let ps=panel.size();let rp=row.absolute_position();let rs=row.size();
        assert!((rp.x-pp.x).abs()<0.1);assert!((rs.width-ps.width).abs()<0.1,"hover/hit rectangle fills the menu");
        assert!((app.get_context_menu_x()-pp.x).abs()<0.1);
        assert!((app.get_context_menu_y()-(pp.y-44.)).abs()<0.1);
        app.set_menu_blur_x(pp.x-20.);app.set_menu_blur_y(pp.y-44.-20.);
        app.set_menu_blur_w(ps.width+40.);app.set_menu_blur_h(ps.height+40.);app.set_menu_blur_ready(true);
        hover(&app,1000.,300.);
        let backdrop=i_slint_backend_testing::ElementHandle::find_by_element_id(&app,"GlassPanel::bdrop")
            .find(|e| (e.size().width-(ps.width+40.)).abs()<0.1).expect("the menu uses the cropped canvas");
        let bp=backdrop.absolute_position();
        assert!((bp.x-(pp.x-20.)).abs()<0.1);assert!((bp.y-(pp.y-20.)).abs()<0.1);
    }
}


#[test]
fn menu_backdrop_review_layers_match_actual_cover_boxes_and_scroll_clip() {
    use std::{cell::RefCell,sync::{Arc,Mutex}};
    let app=boot();app.window().set_size(slint::LogicalSize::new(1400.,950.));
    app.set_grid_open(false);app.set_film_visible(false);app.set_motion_ui(false);
    app.set_sel_open(true);crate::photo_menu::show(&app, true);
    let tile=|id| ui::FilmItem {idx:id,badge:"JPG".into(),valid:true,..Default::default()};
    let rows:Vec<_>=(0..20).map(|i|ui::SelTileRow {a:tile(i*2),b:tile(i*2+1),has_b:true}).collect();
    crate::review_rows_tests::show_whole_list(&app, slint::ModelRc::new(slint::VecModel::from(rows)));
    let cache: RefCell<crate::tick::FastCache> = RefCell::new(Default::default());let gamut=RefCell::new(crate::meta::ShotGamuts::new());
    let rot=crate::RotState::new(true);
    let frost:crate::tick::FrostMap=Arc::new(Mutex::new((0..40).filter_map(|i|Some((crate::identity::live_id(i)?,(Arc::from([90u8,70,40,255]),1,1,crate::Gamut::Srgb)))).collect()));
    for scroll in [0.,-300.] {
        app.set_sel_scroll_y(scroll);app.set_sel_scroll_seq(app.get_sel_scroll_seq()+1);
        hover(&app,1000.,600.);
        let layers=crate::window_glass::backdrop_layers(&app,0,false,0,0,&cache,&gamut,&rot,&frost,true,&crate::window_glass::Behind::default()).unwrap();
        assert!(layers.iter().any(|l|l.id==usize::MAX),"opaque Review ground hides the underlying stage");
        let images:Vec<_>=layers.iter().filter(|l|l.cover).collect();
        assert!(!images.is_empty() && images.len()<12,"only the visible subset is sampled");
        let actual:Vec<_>=i_slint_backend_testing::ElementHandle::find_by_element_id(&app,"SelTile::imgbox")
            .map(|e| {let p=e.absolute_position();let s=e.size();crate::backdrop::Rect::new(p.x,p.y-44.,s.width,s.height)}).collect();
        for layer in images {
            assert!(actual.iter().any(|r|(r.x-layer.rect.x).abs()<0.1 && (r.y-layer.rect.y).abs()<0.1
                && (r.w-layer.rect.w).abs()<0.1 && (r.h-layer.rect.h).abs()<0.1),"sample rectangle {:?} matches a rendered image box",layer.rect);
            assert!(!layer.contain);assert!(layer.mip.is_some());
        }
    }
}

// Falsifiers: leave sort out of either the UI mount or cropped scheduler; omit
// hover-glass; omit the sort panel's real bounds publication or stale-crop reset.
#[test]
fn refinement_sort_menu_samples_the_same_cropped_glass() {
    let app = boot_titlebar();
    app.set_motion_ui(false);
    app.set_info_open(false); app.set_raw_open(false); app.set_compare(false);
    app.set_sort_open(true);
    hover(&app, 800., 500.);
    assert!(app.get_blur_sampler_mounted(), "sort alone must request a backdrop");
    assert!(crate::window_glass::menu_backdrop_active(&app), "sort must use the cropped worker path");
    let panel = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "GlassPanel")
        .find(|e| (e.size().width - app.get_sort_menu_width()).abs() < 0.1).expect("sort panel"); // 400 with the folder overview, 190 without
    let pos=panel.absolute_position(); let size=panel.size();
    let row=i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app,"Name").next().unwrap();
    assert!((row.absolute_position().x-pos.x).abs()<0.01);
    assert!((row.size().width-size.width).abs()<0.01,"sort hover fills the whole panel width");
    assert!((app.get_context_menu_x()-pos.x).abs()<0.01);
    assert!((app.get_context_menu_y()-(pos.y-app.get_content_top())).abs()<0.01);
    assert!((app.get_context_menu_w()-size.width).abs()<0.01);
    assert!((app.get_context_menu_h()-size.height).abs()<0.01);
    let bdrop=one(&app,"GlassPanel::bdrop");
    assert!(bdrop.computed_opacity()>0.99, "glass must actually sample its image");
    app.set_menu_blur_x(pos.x-10.); app.set_menu_blur_y(pos.y-app.get_content_top()-10.);
    app.set_menu_blur_w(size.width+20.); app.set_menu_blur_h(size.height+20.);
    app.set_menu_blur_ready(true);
    hover(&app,800.,500.);
    assert!((bdrop.size().width-(size.width+20.)).abs()<0.01, "sample the cropped texture, not whole content");
    app.set_sort_open(false); hover(&app,800.,500.);
    assert!(!app.get_menu_blur_ready(), "a later menu must not inherit crop readiness");
}

// Falsifier: omit sort from the shared toolbar action's modal guard. Both the
// inline and Mac title-bar toolbar call this actual shared action.
#[test]
fn refinement_sort_cannot_open_over_a_blocking_dialog() {
    let app=boot_titlebar(); app.set_motion_ui(false);
    ask_confirm(&app, ConfirmKind::CopyPicks);
    assert!(app.get_modal_blocking());
    app.invoke_toolbar_action("sort".into(),500.,44.);
    assert!(!app.get_sort_open());
    app.set_confirm_kind(0);
    app.invoke_toolbar_action("sort".into(),500.,44.);
    assert!(app.get_sort_open(), "usable when the dialog is gone");
}

// Falsifier: leave the sorting rows enabled while Rust refuses incomplete-folder changes.
#[test]
fn refinement_sort_options_wait_for_complete_folder_identity() {
    let app=boot_titlebar(); app.set_sort_open(true); app.set_motion_ui(false);
    app.set_opening_photo(true); hover(&app,800.,500.);
    for label in ["Name", "Date taken", "Date modified", "Date created", "Size", "Type", "Rating", "Ascending", "Descending"] {
        let row=i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app,label).next().unwrap();
        assert_eq!(row.accessible_enabled(),Some(false),"{label} must mirror the Rust scan guard");
    }
    app.set_opening_photo(false); hover(&app,800.,500.);
    let row=i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app,"Name").next().unwrap();
    assert_eq!(row.accessible_enabled(),Some(true));
}

/// RC3 (owner, 27 December 2026): sorting by Size orders by the file's bytes, so in Chinese the Sort menu's row reads
/// 文件大小 (file size), not 尺寸 (dimensions), while English keeps "Size". The row found by its words is the one that
/// picks method 4, and no 尺寸 row is left in the Chinese menu.
/// FALSIFIER: put the row back on the shared "Size" message and the Chinese block finds 尺寸.
#[test]
fn rc3_size_sort_row_names_file_size_in_chinese() {
    use i_slint_backend_testing::ElementHandle as E;
    use std::{cell::Cell, rc::Rc};
    for (lang, want) in [("en", "Size"), ("zh-CN", "文件大小")] {
        let app = boot_titlebar();
        slint::select_bundled_translation(lang).expect("the language is bundled");
        app.set_motion_ui(false);
        let picked = Rc::new(Cell::new(-1));
        let p = picked.clone();
        app.on_sort_pick(move |m| p.set(m));
        app.set_sort_open(true);
        hover(&app, 800., 500.);
        let panel = crate::test_rig::find(&app, "MainWindow::sortmenu / MenuPanel::panel").into_iter().next().expect("the Sort menu");
        let (pp, ps) = (panel.absolute_position(), panel.size());
        let in_menu = |label: &str| -> Vec<E> {
            E::find_by_accessible_label(&app, label)
                .filter(|e| {
                    let (p, s) = (e.absolute_position(), e.size());
                    s.width > 1.0 && p.x >= pp.x && p.y >= pp.y && p.x + s.width <= pp.x + ps.width + 0.5 && p.y + s.height <= pp.y + ps.height + 0.5
                })
                .collect()
        };
        if lang == "zh-CN" {
            assert!(in_menu("尺寸").is_empty(), "no dimensions word in the Chinese Sort menu");
        }
        let rows = in_menu(want); // the row and its words both carry the label
        assert!(!rows.is_empty(), "[{lang}] a {want:?} row in the Sort menu");
        let (pos, size) = (rows[0].absolute_position(), rows[0].size());
        click(&app, pos.x + size.width / 2., pos.y + size.height / 2., i_slint_core::items::PointerEventButton::Left);
        assert_eq!(picked.get(), 4, "[{lang}] {want:?} is the Size sort row");
    }
}

/// Queue entry 6: the photo menu while the folder loads, through its real `menu-action` body (the rows'
/// clicks and their keys both run it). Its star, flag, reject, unmark and turn rows act on the photo the
/// menu was opened on; its Delete and Copy rows still wait for the whole folder; Home and End wait; a
/// real dialog stops the review rows too. Twice. Then, once the folder has loaded, Delete, Copy, Home
/// and End go.
///
/// FALSIFIER (L28): put the opening term back into `modal-open-base` (the review rows stop); drop the
/// `opening-photo` line from the menu's delete or copy arm (they go during the load); drop Home/End's
/// `opening-photo` term (they jump to the batch's ends).
#[test]
fn while_a_folder_loads_the_photo_menu_reviews_but_never_deletes_or_copies() {
    use slint::platform::Key;
    use std::{cell::RefCell, rc::Rc};
    let app = boot_titlebar();
    app.set_motion_ui(false); app.set_welcome_open(false); app.set_empty_state(false);
    app.set_opening_photo(true); app.set_photo_ready(true);
    app.set_opening_before(true); app.set_opening_after(true);
    app.set_count_all(21); app.set_cur_idx(10);
    let calls = Rc::new(RefCell::new(Vec::<String>::new()));
    let c = calls.clone(); app.on_sel_toggle_flag(move |i, _| c.borrow_mut().push(format!("flag {i}")));
    let c = calls.clone(); app.on_sel_toggle_reject(move |i, _| c.borrow_mut().push(format!("reject {i}")));
    let c = calls.clone(); app.on_sel_unmark(move |i, _| c.borrow_mut().push(format!("unmark {i}")));
    let c = calls.clone(); app.on_sel_set_rating(move |i, n, _| c.borrow_mut().push(format!("{n} stars {i}")));
    let c = calls.clone(); app.on_rotate_shot(move |i, d| c.borrow_mut().push(format!("turn {d} {i}")));
    let c = calls.clone(); app.on_delete_shot(move |i| c.borrow_mut().push(format!("delete {i}")));
    let c = calls.clone(); app.on_copy_files(move |i, m| c.borrow_mut().push(format!("copy {m} {i}")));
    let c = calls.clone(); app.on_sel_jump(move |i| c.borrow_mut().push(format!("jump {i}")));
    app.on_context_stale(|| false);
    crate::photo_menu::set_facts(&app, |m| { m.has_finished = true; m.has_raw = true; }); crate::photo_menu::set_facts(&app, |m| m.rank_mode = 0);
    crate::photo_menu::set_facts(&app, |m| m.flag = true);
    let open_on = |idx: i32| { crate::photo_menu::set_facts(&app, |m| { m.target = idx; m.idx = idx; }); crate::photo_menu::show(&app, false); };
    // The photo the menu is on: 12 the first time, 7 the second (a filmstrip right-click each time).
    for photo in [12, 7] {
        calls.borrow_mut().clear();
        for action in ["rate3", "flag", "reject", "unflag", "rotcw", "delete-one", "copy-fin"] {
            open_on(photo);
            assert!(app.invoke_menu_action(action.into(), false), "{action}: the menu takes it");
        }
        assert_eq!(*calls.borrow(), [format!("3 stars {photo}"), format!("flag {photo}"), format!("reject {photo}"),
            format!("unmark {photo}"), format!("turn 1 {photo}")], "photo {photo}: review rows act on it, Delete and Copy wait");
        app.set_ctx_open(false);
        calls.borrow_mut().clear();
        key(&app, Key::Home); key(&app, Key::End);
        assert!(calls.borrow().is_empty(), "Home and End wait for the folder's real first and last photo");
        ask_confirm(&app, ConfirmKind::CopyPicks);
        open_on(photo);
        assert!(app.invoke_menu_action("rate3".into(), false));
        assert!(calls.borrow().is_empty(), "a real dialog still stops a review row");
        app.set_confirm_kind(0); app.set_ctx_open(false);
    }
    // The whole list has landed.
    app.set_opening_photo(false); app.set_opening_before(false); app.set_opening_after(false);
    for action in ["delete-one", "copy-fin"] {
        open_on(7);
        assert!(app.invoke_menu_action(action.into(), false));
    }
    app.set_ctx_open(false);
    key(&app, Key::Home); key(&app, Key::End);
    assert_eq!(*calls.borrow(), ["delete 7", "copy 0 7", "jump 0", "jump 20"], "once loaded, all of them go");
}

/// IC2 / IC3 / IC4 / IC5 / IC6 / IC7 · the photo menu and the Review-tile menu ALWAYS show icons: every row
/// keeps the icon column (an icon where the sketches drew one, the column empty where none is drawn yet), so
/// every label starts at the same place; the rotate rows draw option 1, the EXIF row the "i" with a solid
/// dot, the Compare rows a big and a small rectangle with the big one on the side the row sends to; the
/// Rating row has its star and is not greyed.
///
/// The rig checks the icon column on every row of both menus (one column, 14 px icons, the Rating row's star); the
/// drawings themselves are measured in their pixels by `platform-tests/icons.rs`, and the renderer's fitting signal
/// is the rule `the_menu_icons_alone_carry_the_renderers_fitting_signal` in `slint_rules_tests.rs`.
///
/// FALSIFIER: drop a row's icon or its column, and this fails.
#[test]
fn the_menus_always_show_their_icons() {
    let app = boot();
    app.set_count_all(40);
    app.set_empty_state(false);
    app.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
    for (photo, panel) in [(true, "MainWindow::ctxmenu / MenuPanel::panel"), (false, "MainWindow::sctxmenu / MenuPanel::panel")] {
        if photo {
            app.set_ctx_x(200.0);
            app.set_ctx_y(40.0);
            crate::photo_menu::show(&app, false);
        } else {
            app.set_ctx_open(false);
            app.set_sel_ctx_x(200.0);
            app.set_sel_ctx_y(40.0);
            crate::photo_menu::show(&app, true);
        }
        hover(&app, 1100.0, 880.0);
        let pr = one(&app, panel);
        let inside = |e: &i_slint_backend_testing::ElementHandle| {
            let (p, q, sz) = (pr.absolute_position(), e.absolute_position(), pr.size());
            q.x >= p.x && q.x <= p.x + sz.width && q.y >= p.y && q.y <= p.y + sz.height
        };
        let rows: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "MenuItem").filter(|e| inside(e)).collect();
        let glyphs: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "MenuGlyph").filter(|e| inside(e)).collect();
        assert!(rows.len() >= 15, "{panel}: the menu's rows are mounted ({})", rows.len());
        assert_eq!(glyphs.len(), rows.len() + 1, "{panel}: an icon column on every row, and the Rating row's star");
        let x0 = glyphs[0].absolute_position().x;
        for gl in &glyphs {
            assert_eq!(gl.absolute_position().x, x0, "{panel}: every icon in one column (so every label at one x)");
            assert_eq!((gl.size().width, gl.size().height), (14.0, 14.0), "{panel}: 14 px icons");
        }
        for r in &rows {
            let (ry, rh) = (r.absolute_position().y, r.size().height);
            assert!(
                glyphs.iter().any(|gl| gl.absolute_position().y >= ry && gl.absolute_position().y < ry + rh),
                "{panel}: the row at y {ry} has its icon column"
            );
        }
    }
}

/// The fix step · THE FLAG ROW OF BOTH RIGHT-CLICK MENUS (the owner, 14 November 2026, "Blue and filled"): while the
/// photo is flagged the row's flag icon is blue with its pennant filled, matching the blue word; unflagged it is
/// the row's icon ink, unfilled. Both menus' singular Flag rows pass it from the same `ctx-flag` as the word
/// (not checked here: the rig reads a probe row).
///
/// FALSIFIER: leave the row's icon on the icon ink while flagged, or drop its fill, and this fails.
#[test]
fn the_menus_flag_row_is_blue_and_filled_while_flagged() {
    let app = boot();
    let th = app.global::<ui::Theme>();
    let p = IconInkProbe::new().expect("the probe");
    for tight in [false, true] {
        p.set_tight(tight);
        p.set_flag_on(false);
        let rest = if tight { th.get_icon_glass() } else { th.get_icon() };
        assert_eq!(rgba(p.get_flag_icon()), rgba(rest), "unflagged: the row's icon ink (glass {tight})");
        assert_eq!(brush_rgba(p.get_flag_fill()).3, 0, "unflagged: no fill (glass {tight})");
        assert_eq!(rgba(p.get_flag_label()), rgba(th.get_text()), "unflagged: the white word");
        p.set_flag_on(true);
        assert_eq!(rgba(p.get_flag_icon()), rgba(th.get_accent()), "flagged: the icon blue (glass {tight})");
        assert_eq!(brush_rgba(p.get_flag_fill()), rgba(th.get_accent()), "flagged: the pennant filled blue (glass {tight})");
        assert_eq!(rgba(p.get_flag_label()), rgba(th.get_accent()), "flagged: the blue word, as before");
    }
}

/// A2b (the review of A2, finding 14; MN6 B, the owner, 15 November 2026: with many photos selected the context menu
/// grows as wide as "Rate n" needs): THE GROWN MENU KEEPS AN EVEN WIDTH. The growth beyond the label's 42 px cell is
/// rounded up to a whole 2 px, so a menu clamped at the window's right edge (x = W - width - 8) lands on a whole pixel
/// like the 224 px menu does (at 150 % a whole screen pixel on an even window width), its icons with it, instead of a
/// fraction of a pixel. One photo: exactly 224 px.
///
/// FALSIFIER: drop the rounding from either menu's width (the label's fractional width then makes the menu a fraction
/// of a pixel wide), and this fails.
#[test]
fn the_menu_grown_for_rate_n_keeps_an_even_width() {
    let app = boot();
    app.set_count_all(40);
    app.set_empty_state(false);
    app.window().set_size(slint::LogicalSize::new(1201.0, 900.0));
    let mut grown = 0;
    for (photo, panel) in [(true, "MainWindow::ctxmenu / MenuPanel::panel"), (false, "MainWindow::sctxmenu / MenuPanel::panel")] {
        for (plural, label) in [(false, "Rating"), (true, "Rate 7"), (true, "Rate 99"), (true, "Rate 1000"), (true, "Rate 12345"), (true, "Rate 1234567"), (true, "为 1234 张照片评分")] {
            crate::photo_menu::set_facts(&app, |m| { m.plural = plural; m.rate_label = label.into(); });
            app.set_ctx_open(false);
            app.set_sel_ctx_open(false);
            if photo {
                app.set_ctx_x(1190.0);
                app.set_ctx_y(40.0);
                crate::photo_menu::show(&app, false);
            } else {
                app.set_sel_ctx_x(1190.0);
                app.set_sel_ctx_y(40.0);
                crate::photo_menu::show(&app, true);
            }
            hover(&app, 600.0, 880.0);
            let p = one(&app, panel);
            let (x, w) = (p.absolute_position().x, p.size().width);
            assert_eq!(w % 2.0, 0.0, "{panel} {label:?}: the menu is {w} px wide, not a whole 2 px");
            assert_eq!(x.fract(), 0.0, "{panel} {label:?}: clamped at the right edge, at x {x}");
            if !plural {
                assert_eq!(w, 224.0, "{panel}: one photo, 224 px");
            } else if w > 224.0 {
                grown += 1;
            }
        }
    }
    assert!(grown >= 2, "the long labels grow the menu ({grown})");
    app.set_ctx_open(false);
    app.set_sel_ctx_open(false);
    crate::photo_menu::set_facts(&app, |m| m.plural = false);
}

/// The fix step · "RATING" WHOLE IN BOTH MENUS (the owner's sketch `1063:416`, at 4x): the menu 224 px wide, the
/// star icon at x 13, the label at x 35, the five stars from x 90 on a 26 px pitch, the last ending at x 209. A
/// star's drawing sits about 4.8 px inside its 24 px cell, so the cells start at x 85; the label's cell runs from
/// x 35 to the star host at 77, 42 px, which holds "Rating" (35.7 px in 12 px Inter) and "Rate 12" in bold.
///
/// FALSIFIER: put the row's right padding back at 11 px (the stars 8 px left, the label cut), and this fails.
#[test]
fn the_menus_rating_row_puts_the_stars_where_the_sketch_has_them() {
    let app = boot();
    app.set_count_all(40);
    app.set_empty_state(false);
    app.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
    for (photo, panel, cluster) in [(true, "MainWindow::ctxmenu / MenuPanel::panel", "MainWindow::ctxmenu / PhotoMenuRow::stars"), (false, "MainWindow::sctxmenu / MenuPanel::panel", "MainWindow::sctxmenu / PhotoMenuRow::stars")] {
        if photo {
            app.set_ctx_x(200.0);
            app.set_ctx_y(40.0);
            crate::photo_menu::show(&app, false);
        } else {
            app.set_ctx_open(false);
            app.set_sel_ctx_x(200.0);
            app.set_sel_ctx_y(40.0);
            crate::photo_menu::show(&app, true);
        }
        hover(&app, 1100.0, 880.0);
        let pr = one(&app, panel);
        let (px, pw) = (pr.absolute_position().x, pr.size().width);
        assert_eq!(pw, 224.0, "{panel}: the 224 px menu");
        let c = one(&app, cluster);
        let (cx, cw) = (c.absolute_position().x - px, c.size().width);
        eprintln!("{panel}: stars' cells {cx}..{}", cx + cw);
        assert_eq!(cx, 85.0, "{panel}: the first star's cell at x 85 (its drawing at about 90)");
        assert_eq!(cw, 128.0, "{panel}: five 24 px cells, 2 px apart (a 26 px pitch)");
        let stars: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "Star")
            .filter(|s| {
                let q = s.absolute_position();
                q.x >= px && q.x <= px + pw && q.y >= pr.absolute_position().y && q.y <= pr.absolute_position().y + pr.size().height
            })
            .collect();
        assert_eq!(stars.len(), 5, "{panel}: five stars");
        for (i, s) in stars.iter().enumerate() {
            assert_eq!(s.absolute_position().x - px, 85.0 + 26.0 * i as f32, "{panel}: star {} on the 26 px pitch", i + 1);
        }
        let star_icon = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "MenuGlyph")
            .find(|g| {
                let q = g.absolute_position();
                q.x >= px && q.x <= px + pw && (q.y - c.absolute_position().y).abs() < 20.0
            })
            .expect("the Rating row's star icon");
        let ix = star_icon.absolute_position().x - px;
        assert_eq!(ix, 13.0, "{panel}: the row's icon at x 13");
        // The label's cell: from the icon's 16 px cell and 6 px gap (x 35) to the star host's left flank (x 77).
        assert_eq!(cx - 8.0 - (ix + 22.0), 42.0, "{panel}: the label's cell is 42 px");
    }
}

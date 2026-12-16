// The tipgeom rig's rows for one surface. Keys and wheel browsing (scrub pace, held keys, notches, popups that pause
// them) and A/B Compare (bar, pins, browse). A child of `tipgeom_tests.rs`, which holds `boot()`, the fixtures and the
// helpers more than one surface shares. The one import is `use super::*;`: an explicit `use crate::test_rig::...` would
// swap the parent's `click`, `frame` and `wheel` for test_rig's different functions of the same names.
use super::*;

/// v0.8.52 (owner fix 3): Up/Down = current ± one grid ROW, ONLY while the dock is open.
/// The rig registers on_sel_jump and drives real key events through the window: with the
/// dock closed the arrows fall through to key-typed (their pre-existing route — they had
/// NO binding: the keys scope had no arm and ACTIONS binds letters only); open, they jump
/// by the live column count, clamped at both folder ends.
#[test]
fn grid_arrow_keys_row_jump() {
    let app = boot();
    let jumped: std::rc::Rc<std::cell::Cell<i32>> = std::rc::Rc::new(std::cell::Cell::new(-1));
    let j = jumped.clone();
    app.on_sel_jump(move |i| j.set(i));
    app.set_count_all(20);
    app.set_cur_idx(7);
    app.set_grid_cols(3);
    key(&app, slint::platform::Key::DownArrow);
    assert_eq!(jumped.get(), -1, "dock closed: Down must NOT row-jump (falls through as before)");
    app.set_grid_open(true);
    key(&app, slint::platform::Key::DownArrow);
    assert_eq!(jumped.get(), 10, "Down = current + cols");
    key(&app, slint::platform::Key::UpArrow);
    assert_eq!(jumped.get(), 4, "Up = current − cols (cur-idx pinned at 7 — the rig runs no tick)");
    app.set_cur_idx(1);
    key(&app, slint::platform::Key::UpArrow);
    assert_eq!(jumped.get(), 0, "clamped at the folder start");
    app.set_cur_idx(18);
    key(&app, slint::platform::Key::DownArrow);
    assert_eq!(jumped.get(), 19, "clamped at the folder end");
    app.set_grid_open(false);
}

/// v0.8.160 (B1/U8, OWNER RULING 1's own parity note): **`current` DOES NOT MOVE UNDER AN OPEN
/// MENU.**
///
/// D1a gated the three photo WHEELS on `popup-open`; every NAV KEY arm kept `!modal-open`, which
/// contains none of the popup surfaces (six when this was written; five since v0.8.192 retired the
/// title-bar path menu). So a right-click menu — which captures its target index
/// when it opens — could have the current shot walked out from under it by Home / End / the arrows /
/// compare's Tab and Space, which is the frozen-menu case D1b was written to apologise for. The
/// predicate already existed and the comment beside the wheel gates already promised nav parity;
/// this is that promise, kept.
///
/// The DIFFERENTIAL is the whole test: every arm is driven with the popup OPEN and with it CLOSED,
/// so a gate so wide the keys never work fails just as loudly as no gate at all.
///
/// FALSIFIER (L28): revert any one nav arm to `!root.modal-open` and its own row reddens with a
/// dispatch that fired under an open menu; delete a term from `popup-open` and every arm reddens
/// for that surface alone.
#[test]
fn an_open_popup_pauses_the_nav_keys() {
    let app = boot();
    let hits: std::rc::Rc<std::cell::Cell<i32>> = std::rc::Rc::new(std::cell::Cell::new(0));
    let (j, n, s, p) = (hits.clone(), hits.clone(), hits.clone(), hits.clone());
    app.on_sel_jump(move |_| j.set(j.get() + 1));
    app.on_navigate(move |_| n.set(n.get() + 1));
    app.on_compare_set_active(move |_| s.set(s.get() + 1));
    app.on_compare_toggle_pin(move |_| p.set(p.get() + 1));
    app.set_count_all(20);
    app.set_cur_idx(7);
    app.set_grid_cols(3);
    app.set_grid_open(true); // Up/Down are dock-gated — mount their precondition
    app.set_compare(true); // …and Tab/Space are compare-gated

    use slint::platform::Key;
    let arms: [(&str, Key); 6] = [
        ("→ next", Key::RightArrow),
        ("← prev", Key::LeftArrow),
        ("Home", Key::Home),
        ("End", Key::End),
        ("↑ row", Key::UpArrow),
        ("↓ row", Key::DownArrow),
    ];
    // Tab and Space are typed as text tokens, not named keys, on this scope's compare arms.
    let taps = |a: &ui::MainWindow| {
        for (_, k) in arms {
            key(a, k);
        }
        key(a, Key::Tab);
        key(a, Key::Space);
    };

    // BASELINE: nothing open, every arm dispatches.
    hits.set(0);
    taps(&app);
    let free = hits.get();
    assert!(free >= 8, "baseline: all eight nav arms must dispatch with nothing open (got {free})");

    // The four menus' flags.
    let names = ["ctx-open", "sel-ctx-open", "sort-open", "notif-open"];
    let set_flag = |a: &ui::MainWindow, i: usize, v: bool| match i {
        0 => crate::photo_menu::set_open(a, false, v),
        1 => crate::photo_menu::set_open(a, true, v),
        2 => a.set_sort_open(v),
        3 => a.set_notif_open(v),
        _ => unreachable!(),
    };
    for (i, name) in names.iter().enumerate() {
        set_flag(&app, i, true);
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        assert!(app.get_popup_open(), "{name} must raise the shared popup predicate");
        hits.set(0);
        taps(&app);
        assert_eq!(
            hits.get(),
            0,
            "{name}: a nav key moved `current` under an open popup — the menu's captured target is \
             now a photograph the reader is no longer looking at"
        );
        set_flag(&app, i, false);
        i_slint_core::properties::ChangeTracker::run_change_handlers();
    }

    // …and closing them gives every arm back (the gate is not a latch).
    hits.set(0);
    taps(&app);
    assert_eq!(hits.get(), free, "closed again: the nav keys work exactly as before");
    app.set_compare(false);
    app.set_grid_open(false);
}

/// v0.8.123 (I1b) — **the Selection viewport mirror tracks a real wheel gesture.**
///
/// The mirror is what the v0.8.42 demand-loader / eviction-pinner steers by: if `sel-vp-y` ever stops
/// following the grid, the tick pins rows 0..~4 forever and, on a folder past the thumb-cache cap,
/// eviction takes exactly the tiles the user has scrolled to — the reported "Selection tiles go
/// dark". Nothing measured that end-to-end before this row; the mirror was written by a two-way
/// binding and simply assumed to hold.
///
/// v0.8.123 makes it a one-way `changed` observer, because one way is the direction it has (Rust
/// only reads it) and because Slint's Flickable calls `viewport_y.remove_binding()` on every
/// non-Ended wheel phase, which a two-way link has to survive to keep working.
///
/// HONEST LIMIT, measured rather than assumed: the two-way form does NOT freeze on Slint 1.17. Six
/// notches leave `sel-vp-y` at -720 under both forms, so restoring `<=>` leaves this row GREEN and
/// the change is robustness, not a repair. The reported tiles-go-dark cause remains open.
///
/// FALSIFIER (L28): drop the `changed viewport-y` handler and block 2 reddens at `sel-vp-y == 0`
/// (nothing publishes the offset at all); break `Lay::window`'s scroll term (`review_rows.rs`) and block 3 reddens.
/// Restoring `viewport-y <=> root.sel-vp-y` is deliberately NOT claimed as a falsifier — it was run
/// and it stays green, which is the finding above.
/// v0.8.155 (D1a, OWNER RULING 1): an open popup surface freezes the photo wheel.
///
/// Read on COMPARE's stage because that is the one wheel handler whose effect is written in Slint
/// (`root.zoom = clamp(...)` with the Browse|Zoom pill on Zoom) rather than dispatched into Rust —
/// so the rig can observe the gate's outcome without a live backend. The gate itself is the SAME
/// `!root.popup-open` term the single-view stage and the filmstrip carry, which is the point of
/// there being one predicate.
///
/// FALSIFIER (L28), per assert: revert any of the three wheel gates to `!root.modal-open` and the
/// matching row below reddens with a zoom that moved — the menus are not in `modal-open` and never
/// were, which is the whole defect. Drop a term from `popup-open`'s declaration and that term's row
/// reddens alone; the baseline asserts top and tail catch the opposite mistake (a gate so wide the
/// wheel never works).
#[test]
fn a_popup_freezes_the_photo_wheel() {
    let app = boot();
    app.set_count_all(2);
    app.set_compare(true);
    app.set_cmp_wheel(1); // Zoom: the compare wheel then writes `root.zoom` in Slint
    app.set_zoom(1.0);
    hover(&app, 600.0, 400.0); // solve the layout so the compare stage has a real rect
    let cta = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::cta")
        .next()
        .expect("the compare stage's interaction layer is mounted");
    let (p, s) = (cta.absolute_position(), cta.size());
    let (cx, cy) = (p.x + s.width / 2.0, p.y + s.height / 2.0);
    wheel(&app, cx, cy, 120.0); // POSITIVE = zoom IN (a zoom-out from 1.0 clamps back to 1.0)
    assert!(
        app.get_zoom() > 1.0,
        "baseline: with nothing open the compare wheel must zoom (got {})",
        app.get_zoom()
    );
    // The owner's enumeration, one flag at a time — a shared predicate that misses one surface is
    // exactly the per-surface drift ruling 1 exists to end.
    // The four menus' flags.
    let names = ["ctx-open", "sel-ctx-open", "sort-open", "notif-open"];
    let set_flag = |a: &ui::MainWindow, i: usize, v: bool| match i {
        0 => crate::photo_menu::set_open(a, false, v),
        1 => crate::photo_menu::set_open(a, true, v),
        2 => a.set_sort_open(v),
        3 => a.set_notif_open(v),
        _ => unreachable!(),
    };
    for (i, name) in names.iter().enumerate() {
        app.set_zoom(1.0);
        set_flag(&app, i, true);
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        assert!(app.get_popup_open(), "{name} must raise the shared popup predicate");
        wheel(&app, cx, cy, 120.0); // POSITIVE = zoom IN (a zoom-out from 1.0 clamps back to 1.0)
        assert_eq!(app.get_zoom(), 1.0, "{name}: an open popup must freeze the photo wheel");
        set_flag(&app, i, false);
        i_slint_core::properties::ChangeTracker::run_change_handlers();
    }
    // …and closing them all gives the wheel back (the gate is not a one-way latch).
    app.set_zoom(1.0);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(!app.get_popup_open(), "every flag cleared ⇒ the predicate is false again");
    wheel(&app, cx, cy, 120.0); // POSITIVE = zoom IN (a zoom-out from 1.0 clamps back to 1.0)
    assert!(app.get_zoom() > 1.0, "the wheel works again once the popups are closed");
}

/// v0.8.125 (C1 / design-sweep O1) — THE COMPARE HALF'S HONEST-LOADING STATE, ON THE UI.
///
/// The Rust half of this (which shot a half's pixels belong to, and the readiness the cull gate
/// reads) is pinned in `navigation::tests::compare_semantics_tests`. This is the surface the photographer sees:
/// while a half's pixels do not describe its labels, that half — and ONLY that half — wears the
/// G1 scrim and a "Loading…" pill, and the pill sits INSIDE the half rather than at stage centre,
/// which is what makes it say WHICH side is waiting.
///
/// FALSIFIER (L28): drop the `if root.cmp-loading-a` mount gate (or bind both halves to one flag)
/// and the "only the loading half" rows fail — which is the shape O1's fix must not take, because
/// a scrim over the READY half would stop the comparison the mode exists for. Move the pill to the
/// stage-centre overlay and the geometry row fails: its centre would no longer sit in half A.
#[test]
fn only_the_waiting_compare_half_says_it_is_loading() {
    let app = boot();
    let pill = |a: &ui::MainWindow, id: &str| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_element_id(a, id).count()
    };
    app.set_compare(true);
    app.set_cmp_loading_a(false);
    app.set_cmp_loading_b(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(pill(&app, "MainWindow::lpilla"), 0, "both halves live — no pill anywhere");
    assert_eq!(pill(&app, "MainWindow::lpillb"), 0);

    // B's index moved on and no frame has landed: B says so, A is untouched.
    app.set_cmp_loading_b(true);
    hover(&app, 600.0, 300.0);
    assert_eq!(pill(&app, "MainWindow::lpillb"), 1, "the waiting half says it is waiting");
    assert_eq!(
        pill(&app, "MainWindow::lpilla"),
        0,
        "the READY half must stay clean — dimming it would break the comparison itself"
    );

    // the pill is anchored IN its half, not at stage centre (O1's fix sketch is explicit).
    //
    // v0.8.126 (audit N36): measured in the STAGE's own coordinate space. The asserts used to
    // compare a window-space `absolute_position` against `stage-w * 0.5`, a stage-RELATIVE width —
    // which only agrees while the Selection dock is closed and `stage.x == 0`. Open the dock and
    // the halves sit at x in [dock_w, width], so the "A's pill centres in the LEFT half" row
    // inverts and reports a false red (or, if the rows are ever split, a false green). The assert
    // now measures what its message says.
    let stage = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::stage")
        .next()
        .expect("the image stage");
    let ox = stage.absolute_position().x;
    let sw = stage.size().width;
    let h = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::lpillb")
        .next()
        .expect("B's loading pill");
    let r = h.absolute_position();
    let sz = h.size();
    let cx = r.x + sz.width / 2.0 - ox;
    assert!(cx > sw * 0.5, "B's pill centres in the RIGHT half (cx {cx} of stage {sw})");

    // and the state is per-half, both ways round.
    app.set_cmp_loading_a(true);
    app.set_cmp_loading_b(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(pill(&app, "MainWindow::lpilla"), 1);
    assert_eq!(pill(&app, "MainWindow::lpillb"), 0);
    let h = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::lpilla")
        .next()
        .expect("A's loading pill");
    let r = h.absolute_position();
    let sz = h.size();
    assert!(r.x + sz.width / 2.0 - ox < sw * 0.5, "A's pill centres in the LEFT half");

    // ...and the same, WITH THE GRID DOCK OPEN. This is what makes the row discriminating: the
    // stage is right-aligned against the dock, so `stage.x` is no longer 0 and a window-space
    // centre compared against a stage-RELATIVE width inverts. The pre-v0.8.126 expression passes
    // the rows above and fails here.
    app.set_grid_open(true);
    app.set_immersive(false);
    hover(&app, 600.0, 300.0);
    let stage = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::stage")
        .next()
        .expect("the image stage");
    let ox = stage.absolute_position().x;
    let sw = stage.size().width;
    assert!(ox > 1.0, "the dock really did push the stage off the window's left edge (x {ox})");
    let h = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::lpilla")
        .next()
        .expect("A's loading pill");
    let r = h.absolute_position();
    let sz = h.size();
    assert!(
        r.x + sz.width / 2.0 - ox < sw * 0.5,
        "A's pill still centres in the LEFT half of the STAGE, not of the window"
    );
    app.set_grid_open(false);
}

/// v0.8.125 (C2 / design-sweep O3+Y73) — THE COMPARE BAR STOPS CLAIMING 1:1 AT 1.5x.
///
/// The chip's lit state was the literal `zoom > 1.5`, so three Ctrl+wheel notches on a 45 MP file
/// lit an accent "1:1" at about 3 % of native — on the surface built for the focus check, with no
/// percentage anywhere to contradict it. The chip is now the SINGLE VIEW'S OWN badge, fed the
/// focused half's real percentage, so the false claim is not merely corrected: it is unreachable.
///
/// FALSIFIER (L28): bind the compare instance to `root.zoom > 1.5` again (or feed it the single
/// view's `zoom-pct`) and the 1.52x row fails — the badge would read "Focus 1:1" over a frame at
/// 3 % of native. Drop `pct-valid` from the compare instance and the unknown-dims row fails: the
/// badge would print a number for a photo whose true size nothing knows.
#[test]
fn the_compare_bar_reads_the_focused_halfs_real_zoom() {
    let app = boot();
    let word = |a: &ui::MainWindow| -> String {
        i_slint_backend_testing::ElementHandle::find_by_element_id(a, "FocusBadge::fbtext")
            .next()
            .expect("the compare bar's focus badge")
            .accessible_label()
            .expect("a Text's default accessible-label is its text")
            .to_string()
    };
    app.set_compare(true); // the single view's instance unmounts; compare's is the only one
    app.set_cmp_zoom_pct_valid(true);
    app.set_cmp_detail_live(true);
    app.set_cmp_one_to_one_known(true);

    // (1) THE BUG'S STATE: 1.52x on a big file. The old chip lit accent "1:1" here.
    app.set_zoom(1.52);
    app.set_cmp_zoom_pct(3);
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Zoomed", "1.52x on a 45 MP file is nowhere near pixel level");

    // (2) true 1:1 on a SMALL file — a factor of ~1.3, which the old threshold could never light.
    app.set_zoom(1.3);
    app.set_cmp_zoom_pct(100);
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Focus 1:1", "the lit state follows the real factor, not a constant");

    // (3) at Fit the badge is a readout, not a verdict.
    app.set_zoom(1.0);
    app.set_cmp_zoom_pct(24);
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Fit");

    // (3b) v1.0.0-rc (queue item 30, §1.E / §2 R5): …unless a sharper frame for this half is still
    //      owed, in which case the compact chip says the same quiet word its panel twin does. ONE
    //      component, two hosts, one rule (L7).
    app.set_cmp_detail_pending(true);
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Loading…", "the compare bar's chip waits out loud too");
    app.set_cmp_detail_pending(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Fit", "…and stops the moment the half's own frame lands");

    // (4) 1:1 over the still-loading fast proxy: the honest wait, never a sharpness claim.
    app.set_zoom(2.0);
    app.set_cmp_zoom_pct(100);
    app.set_cmp_detail_live(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Loading…");

    // (5) the true size is unknown (RAW-only / unreadable header): claim NOTHING.
    //
    // v0.8.126 (audit N40): the row used to leave `cmp-one-to-one-known` TRUE beside
    // `cmp-zoom-pct-valid` false — a combination production cannot produce (`known` implies
    // `valid`), so it read as the RAW-only case while not being it, and the L21
    // dimmed-but-clickable behaviour C2 introduced for that case was asserted by nothing.
    app.set_cmp_zoom_pct_valid(false);
    app.set_cmp_one_to_one_known(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Zoomed", "no percentage is claimed, so no 1:1 verdict is either");
    let pct = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "FocusBadge::fbpct")
        .next()
        .expect("the badge's percentage cell");
    assert_eq!(
        pct.accessible_label().unwrap_or_default().to_string(),
        "—",
        "the claim-nothing token, not a number"
    );

    // (6) v0.8.126 (audit N6/N37): THE LATCHED FAILURE. The compare host never passed `failed`, so
    // `stalled` could not fire and a half whose full-res decode had given up read amber "Loading…"
    // for ever — the false promise the v0.8.96-audit "Not sharp" state exists to kill, re-created
    // one host over, on a surface with no retry card to contradict it.
    app.set_cmp_zoom_pct_valid(true);
    app.set_cmp_one_to_one_known(true);
    app.set_zoom(2.0);
    app.set_cmp_zoom_pct(100);
    app.set_cmp_detail_live(false);
    app.set_cmp_detail_failed(true);
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Not sharp", "a decode that has given up is not a wait");
    app.set_cmp_detail_failed(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Loading…", "…and an ordinary wait still reads as one");

    // (7) v0.8.126 (audit N24): THE ACTION HAS A NAME AGAIN. C2 replaced the bar's literal "1:1"
    // chip with this state-reading badge, so at Fit — the state a photographer is in when they
    // decide to check focus — the control that PERFORMS the check named only its own state. The
    // Tip is state-derived (L20), so the imperative is never wrong in some state.
    let badge = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::cmpbadge")
        .next()
        .expect("the compare bar's focus badge");
    let bp = badge.absolute_position();
    let bs = badge.size();
    app.set_zoom(1.0);
    hover(&app, bp.x + bs.width / 2.0, bp.y + bs.height / 2.0);
    assert_eq!(app.global::<ui::Tip>().get_text().to_string(), "Zoom to 1:1");
    app.set_zoom(4.0); // the state flips under a stationary pointer — the tip must follow
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert_eq!(app.global::<ui::Tip>().get_text().to_string(), "Zoom to fit");
    hover(&app, 600.0, 600.0); // leave: a POSITIONED tip host must clear text AND cy (L22)
    assert_eq!(app.global::<ui::Tip>().get_text().to_string(), "");
    assert_eq!(app.global::<ui::Tip>().get_cy(), 0.0);
}

/// v1.0 MERGE TAIL [A-R1] — **A HELD ARROW OWNS THE WHEEL ONLY WHERE THE PLATFORM SAYS SO.**
///
/// The mac branch's v0.9.8 rule (a trackpad's resting-finger and momentum scroll fight a held arrow
/// over `current`) was macOS-scoped on BOTH parents. The merge's first cut made it unconditional and
/// argued the row was unreachable on Windows "by input physics"; that argument was false —
/// `on_navigate_step` banks on ANY non-zero scroll delta with no held-key term, so a held arrow plus
/// one mouse notch (or a precision touchpad's stream) reaches it, and trunk `c1ff8f8` APPLIED that
/// notch. This row is the scope, measured at the STEP rather than at the pure decision, because the
/// scope lives at the call site: `held_dir != 0 && support::HELD_KEY_OWNS_NAV`.
///
/// It reads the const rather than a `cfg`, so ONE body describes both platforms and the mac CI runs
/// the arm this host cannot. The const's own per-arm value is pinned separately below — without that
/// pin a const stuck at `false` would make this row pass everywhere while saying nothing.
///
/// FALSIFIER (L28): drop the `&& support::HELD_KEY_OWNS_NAV` from `step_wheel_advance`'s call and
/// the Windows arm reddens with a notch that vanished; drop the `held` ladder row from
/// `wheel_step_decision` and the macOS arm reddens on the mac CI.
#[test]
fn a_held_nav_key_owns_the_wheel_only_where_the_platform_says_so() {
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    let app = boot();
    app.set_scrub_fps(30.0);
    app.set_zoom(1.0);
    app.set_zoom_always_sharp(false); // §43 is a different machine — keep it out of this row
    app.set_scrub_wait_cache(false); // …and so is C7's bar, which is the OTHER drop route
    let shots: Vec<falcon_decode::Shot> = (0..4)
        .map(|i| falcon_decode::Shot {
            id: i,
            name: format!("IMG_{i:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from("C:/f/a.HEIC")),
            kind: falcon_decode::SrcKind::Heic,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let thumbs: RefCell<crate::tick::ThumbCache> = RefCell::new(crate::tick::ThumbCache::new());
    let tfail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    let ffail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    let detail: RefCell<crate::tick::DetailCache> = RefCell::new(Default::default());
    let dfail: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let dfps = Cell::new(0.0f32);
    let dpace: RefCell<crate::support::DetailPace> = RefCell::new(Default::default());
    let fastc: RefCell<crate::tick::FastCache> = RefCell::new(Default::default());
    let nkind: Cell<crate::comparison::NavKind> = Cell::new(crate::comparison::NavKind::Absolute);

    // ONE banked notch, one interval of credit, and a nav key that may or may not be down.
    let step = |held_dir: i32| -> (usize, i32) {
        let now = Instant::now();
        let accum = Cell::new(1i32);
        let wheel_at = RefCell::new(now);
        let wheel_adv = RefCell::new(now - Duration::from_millis(40));
        let last_motion = RefCell::new(now);
        let cur = RefCell::new(0usize);
        let qt = quiet_wheel_toast();
        crate::navigation::step_wheel_advance(
            &app, now, shots.len(), &accum, &wheel_at, &wheel_adv, &last_motion, &cur,
            &shots, &detail, &dfail, &dfps, &dpace, 0, &thumbs, &fastc, &tfail, &ffail, &Default::default(), &nkind,
            held_dir,
            crate::support::EfficiencyLimits::RELEASED,
            crate::navigation::WheelToast { counts_unread: &qt.0, left: &qt.1, at: &qt.2 },
        );
        let out = *cur.borrow();
        (out, accum.get())
    };

    // (1) NO KEY HELD — byte-identical on every platform: the notch is applied.
    assert_eq!(step(0), (1, 0), "no key held: the wheel advances and spends its notch");

    // (2) A KEY HELD — the platform decides, and the const is the platform.
    let (cur, bank) = step(1);
    if crate::support::HELD_KEY_OWNS_NAV {
        assert_eq!(
            (cur, bank),
            (0, 0),
            "macOS: the held arrow owns navigation, so the notch is dropped (and the bank cleared)"
        );
    } else {
        assert_eq!(
            (cur, bank),
            (1, 0),
            "Windows: trunk c1ff8f8 applied a notch during a held arrow, and v1.0 still does"
        );
    }
    // …and the direction of the hold is not a term: backwards is the same fact.
    assert_eq!(step(-1), step(1), "which way the key is held cannot change the answer");

    // (3) THE CONST ITSELF, per arm — without this a const stuck at `false` would make (2) pass
    // everywhere and assert nothing. Two literals, one per platform, exactly as the PLATFORM table
    // pins its own.
    // clippy's `assertions_on_constants` is RIGHT and that is the point: the const IS the claim,
    // and a per-arm literal is what the PLATFORM table pins about itself everywhere else. An
    // assertion that cannot fail at runtime here can still fail to COMPILE-time-equal the value
    // the platform arm defines, which is the only failure mode this pin has.
    #[cfg(target_os = "macos")]
    #[allow(clippy::assertions_on_constants)]
    {
        assert!(
            crate::support::HELD_KEY_OWNS_NAV,
            "macOS is the platform the v0.9.8 rule was filed for"
        );
    }
    #[cfg(not(target_os = "macos"))]
    #[allow(clippy::assertions_on_constants)]
    {
        assert!(
            !crate::support::HELD_KEY_OWNS_NAV,
            "off macOS the wheel keeps trunk's behaviour — the merge's first cut did not"
        );
    }

    // (4) THE PURE DECISION still answers BOTH truth values explicitly, whatever the platform is —
    // the `scrub_wait_tests` table in `navigation_tests.rs` owns the rest, this is the seam pin.
    use crate::navigation::WheelStep;
    assert_eq!(
        crate::navigation::wheel_step_decision(true, false, true, true, 1, false, true),
        WheelStep::DropExcess(crate::support::WheelDrop::Held)
    );
    assert_eq!(
        crate::navigation::wheel_step_decision(false, false, true, true, 1, false, true),
        WheelStep::AdvanceSharp
    );
}

/// R4 (1 November safety round) — **A WHEEL NOTCH OR HELD KEY FROM THE FOLDER YOU LEFT NEVER MOVES
/// THE NEXT ONE.** `apply_scan` accepts a landing before the same tick's `step_wheel_advance`, so a
/// notch still banked from folder A paid out into folder B and moved it off its landing photo (row
/// 1, the 1.1.0 mechanism, kept as the control). Rows 2-4 drive `navigation::end_gestures_on_folder_change`
/// (what `apply_scan` runs on an actual folder change; the gate itself is pinned by
/// `a_folder_change_ends_the_browse_gestures_and_a_same_folder_landing_keeps_them` in main.rs) and
/// then the REAL step. Row 5 is the empty-folder stop: the step used to return early on `len == 0`
/// without draining, so a notch made on an empty folder waited there for the next folder.
///
/// FALSIFIER (L28): drop the bank, held-key or pace-clock line from `end_gestures_on_folder_change`
/// and row 2, 3 or 4 reddens; put back `if wheel_accum.get() == 0 || len == 0 { return None; }` and
/// row 5 reddens.
#[test]
fn a_notch_or_held_key_from_the_folder_you_left_never_moves_the_next_one() {
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    let app = boot();
    app.set_scrub_fps(30.0); // a 33 ms step
    app.set_zoom(1.0);
    app.set_zoom_always_sharp(false);
    app.set_scrub_wait_cache(false);
    let shots: Vec<falcon_decode::Shot> = (0..4)
        .map(|i| falcon_decode::Shot {
            id: i,
            name: format!("IMG_{i:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from("C:/f/a.HEIC")),
            kind: falcon_decode::SrcKind::Heic,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let thumbs: RefCell<crate::tick::ThumbCache> = RefCell::new(crate::tick::ThumbCache::new());
    let tfail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    let ffail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    let detail: RefCell<crate::tick::DetailCache> = RefCell::new(Default::default());
    let dfail: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let dfps = Cell::new(0.0f32);
    let dpace: RefCell<crate::support::DetailPace> = RefCell::new(Default::default());
    let fastc: RefCell<crate::tick::FastCache> = RefCell::new(Default::default());
    let nkind: Cell<crate::comparison::NavKind> = Cell::new(crate::comparison::NavKind::Absolute);

    // The gesture's cells as folder A left them: one notch banked by a live spin, 40 ms of pace
    // credit (more than one 33 ms step), and an arrow key down.
    let t0 = Instant::now();
    let gesture = || (Cell::new(1i32), RefCell::new(t0), RefCell::new(t0 - Duration::from_millis(40)), RefCell::new(1i32));
    // One tick of the real step over a folder of `len` photos that landed on photo 0.
    let step = |now: Instant, len: usize, cells: &(Cell<i32>, RefCell<Instant>, RefCell<Instant>, RefCell<i32>)| -> usize {
        let (accum, wheel_at, wheel_adv, _) = cells;
        let last_motion = RefCell::new(now);
        let cur = RefCell::new(0usize);
        let qt = quiet_wheel_toast();
        crate::navigation::step_wheel_advance(
            &app, now, len, accum, wheel_at, wheel_adv, &last_motion, &cur,
            &shots, &detail, &dfail, &dfps, &dpace, 0, &thumbs, &fastc, &tfail, &ffail, &Default::default(), &nkind,
            0, // the held key's own precedence (macOS) is a different row; this one is about the bank
            crate::support::EfficiencyLimits::RELEASED,
            crate::navigation::WheelToast { counts_unread: &qt.0, left: &qt.1, at: &qt.2 },
        );
        cur.into_inner()
    };
    let end = |cells: &(Cell<i32>, RefCell<Instant>, RefCell<Instant>, RefCell<i32>)| {
        crate::navigation::end_gestures_on_folder_change(t0, &cells.3, &cells.0, &cells.2);
    };

    // (1) THE CONTROL: with nothing ended, the old folder's notch moves the new folder.
    let a = gesture();
    assert_eq!(step(t0, shots.len(), &a), 1, "control: a banked notch pays into whatever folder is on screen");

    // (2) Ended at the change: the new folder stays on its landing photo and the bank is empty.
    let b = gesture();
    end(&b);
    assert_eq!((step(t0, shots.len(), &b), b.0.get()), (0, 0), "the old folder's notch is gone");

    // (3) …and the held arrow is released, so it cannot keep owning (or scrubbing) the new folder.
    assert_eq!(*b.3.borrow(), 0, "the held key is released at the change");

    // (4) The old spin's pace credit is gone too: a fresh notch in the new folder waits one step,
    //     like the first notch after any pause, instead of paying at once on folder A's credit.
    let c = gesture();
    end(&c);
    c.0.set(1); // a notch made in the new folder, with the wheel live
    assert_eq!(step(t0, shots.len(), &c), 0, "no burst on the old folder's credit");
    assert_eq!(step(t0 + Duration::from_millis(40), shots.len(), &c), 1, "the notch pays one step later");

    // (5) THE EMPTY-FOLDER STOP: a notch made over an empty folder is spent there, so the next
    //     folder (even one reached without a folder-change reset) lands where it should.
    let e = gesture();
    assert_eq!(step(t0, 0, &e), 0);
    assert_eq!(e.0.get(), 0, "an empty folder drains the bank");
    assert_eq!(step(t0, shots.len(), &e), 0, "the next folder stays on its landing photo");
    crate::thumb_width::set_moving(false);
}

/// v0.8.125 (C7, owner report) — ONE SETTING, BOTH GESTURES.
///
/// The opt-in "Scrub waits for loaded photos" gate lived on the held-key advance and nowhere else,
/// so with the switch ON the arrow keys paced to a decode while the wheel flew over blurry
/// previews. These rows drive the two REAL steps: with a thumb in hand both advance, with nothing
/// in hand both hold, and with the switch off both advance regardless.
///
/// FALSIFIER (L28): delete the `wait_cache` arm from `step_scrub_advance` and the key-side HOLD row
/// fails; delete the new arm from `step_wheel_advance` and the wheel-side HOLD row fails — that
/// second one is v0.8.124 exactly, and it is the asymmetry the owner reported. Restore the
/// fast-tier bar (drop the thumb arm in `scrub_wait_ready`) and BOTH "thumb in hand" rows fail,
/// which is the ~1 shot/second HEIC pacing.
#[test]
fn the_wait_setting_governs_the_wheel_and_the_keys_alike() {
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    let app = boot();
    app.set_scrub_fps(30.0);
    app.set_zoom(1.0);
    app.set_zoom_always_sharp(false); // §43 is a different machine — keep it out of these rows
    let shots: Vec<falcon_decode::Shot> = (0..4)
        .map(|i| falcon_decode::Shot {
            id: i,
            name: format!("IMG_{i:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from("C:/f/a.HEIC")),
            kind: falcon_decode::SrcKind::Heic,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let thumbs: RefCell<crate::tick::ThumbCache> = RefCell::new(crate::tick::ThumbCache::new());
    let tfail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    let ffail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    let detail: RefCell<crate::tick::DetailCache> = RefCell::new(Default::default());
    let dfail: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let dfps = Cell::new(0.0f32);
    let dpace: RefCell<crate::support::DetailPace> = RefCell::new(Default::default());
    let fastc: RefCell<crate::tick::FastCache> = RefCell::new(Default::default());
    let nkind: Cell<crate::comparison::NavKind> = Cell::new(crate::comparison::NavKind::Absolute);

    // ── the HELD-KEY path ───────────────────────────────────────────────────────────────
    // `credit_ms` is ONE interval's worth of banked time (the loop banks up to 4 steps otherwise).
    // It has to be passed rather than fixed at 40 ms because §43's own pacing CAP changes the
    // interval: with always-sharp active `effective_scrub_fps` clamps the browse to the benched
    // full-res rate (10 fps unbenched, so 100 ms), and 40 ms of credit would leave the loop unable
    // to take a single step — a row that passes because nothing ran is not a row.
    let key_step = |wait: bool, from: usize, credit_ms: u64| -> usize {
        app.set_scrub_wait_cache(wait);
        let now = Instant::now();
        let held = RefCell::new(1i32);
        let scrubbing = RefCell::new(true);
        let last_key = RefCell::new(now);
        let last_adv = RefCell::new(now - Duration::from_millis(credit_ms));
        let last_motion = RefCell::new(now);
        let cur = RefCell::new(from);
        crate::navigation::step_scrub_advance(
            &app, now, shots.len(), 0, &held, &scrubbing, &last_key, &last_adv, &last_motion,
            &cur, &shots, &thumbs, &fastc, &tfail, &ffail, &Default::default(), &detail, &dfail, &dfps, &dpace, &nkind,
            None, crate::support::EfficiencyLimits::RELEASED, // v0.8.195: released for every pre-existing row
        );
        let out = *cur.borrow();
        out
    };
    // ── the WHEEL path ──────────────────────────────────────────────────────────────────
    let wheel_step = |wait: bool, from: usize, credit_ms: u64| -> usize {
        app.set_scrub_wait_cache(wait);
        let now = Instant::now();
        let accum = Cell::new(1i32);
        let wheel_at = RefCell::new(now);
        let wheel_adv = RefCell::new(now - Duration::from_millis(credit_ms));
        let last_motion = RefCell::new(now);
        let cur = RefCell::new(from);
        let qt = quiet_wheel_toast();
        crate::navigation::step_wheel_advance(
            &app, now, shots.len(), &accum, &wheel_at, &wheel_adv, &last_motion, &cur,
            &shots, &detail, &dfail, &dfps, &dpace, 0, &thumbs, &fastc, &tfail, &ffail, &Default::default(), &nkind,
            0, // v1.0 MERGE (F1-4): no nav key held — the wheel owns `current` in every row here
            crate::support::EfficiencyLimits::RELEASED, // v0.8.195: released for every pre-existing row
            crate::navigation::WheelToast { counts_unread: &qt.0, left: &qt.1, at: &qt.2 },
        );
        let out = *cur.borrow();
        out
    };

    // (1) switch OFF: both gestures advance onto a shot with nothing in hand (today's default,
    //     and the measured-correct path — it must be byte-identical).
    assert_eq!(key_step(false, 0, 40), 1, "gate off: the held key advances");
    assert_eq!(wheel_step(false, 0, 40), 1, "gate off: the wheel advances");

    // (2) switch ON with NOTHING in hand: BOTH hold. Before v0.8.125 the wheel row read 1.
    assert_eq!(key_step(true, 0, 40), 0, "gate on: the held key waits for something to show");
    assert_eq!(wheel_step(true, 0, 40), 0, "gate on: THE WHEEL WAITS TOO — the owner's mismatch");

    // (3) a THUMBNAIL is enough on both: full-speed browsing over previews, never onto a blank.
    thumbs
        .borrow_mut()
        .insert(1, (slint::Image::from_rgba8(slint::SharedPixelBuffer::new(1, 1)), 0u64));
    assert_eq!(key_step(true, 0, 40), 1, "a preview satisfies the promise");
    assert_eq!(wheel_step(true, 0, 40), 1);

    // (4) v0.8.126 (R6b / audit N9+N15+N27+N39) — THE THIRD GESTURE. C7's caption said "the wheel
    //     and held keys alike"; inside compare the wheel went to `compare-browse`, which consulted
    //     nothing and banked nothing. It is an accumulator + this applier now, so the same switch
    //     governs it — and, critically, a blocked notch is HELD rather than eaten: the pending
    //     count survives the hold and applies when the frame lands. An early return in the old
    //     event handler would have silently swallowed the spin instead, which is worse than the
    //     ungated browse it replaced.
    let cmp_step = |wait: bool, from: usize, notches: i32| -> (usize, i32) {
        app.set_scrub_wait_cache(wait);
        app.set_compare(true);
        app.set_pin_a(true); // A held, B free — the one-free case
        app.set_pin_b(false);
        app.set_cmp_focus(0);
        let now = Instant::now();
        let compare = Cell::new(true);
        let accum = Cell::new(notches);
        let wheel_at = RefCell::new(now);
        let wheel_adv = RefCell::new(now - Duration::from_millis(100));
        let last_motion = RefCell::new(now);
        let a_idx = Cell::new(0usize);
        let b_idx = Cell::new(from);
        let cur = RefCell::new(from);
        let ff = Cell::new(false);
        crate::comparison::step_compare_browse_advance_for_test(
            &app, now, shots.len(), 0, &compare, &accum, &wheel_at, &wheel_adv, &last_motion,
            &a_idx, &b_idx, &cur, &ff, &nkind, &shots, &thumbs, &fastc, &tfail, &ffail, &Default::default(),
            crate::support::EfficiencyLimits::RELEASED, // v0.8.195: released for every pre-existing row
            None, // the gate alone: nothing asks for a missing target here
        );
        (b_idx.get(), accum.get())
    };
    // shot 2 has nothing in hand (only shot 1 has a thumb), so the free half must HOLD there…
    assert_eq!(cmp_step(true, 1, 1), (1, 1), "the compare wheel waits — and BANKS the notch");
    // …and the identical spin with the switch off advances, exactly as it always did.
    assert_eq!(cmp_step(false, 1, 1), (2, 0), "gate off: the compare wheel is unchanged");
    // with something to show, the banked notch applies.
    thumbs
        .borrow_mut()
        .insert(2, (slint::Image::from_rgba8(slint::SharedPixelBuffer::new(1, 1)), 0u64));
    assert_eq!(cmp_step(true, 1, 1), (2, 0), "the held notch lands when the frame does");

    // (5) v0.8.126 (R6c / audit N18+N39) — THE TWO GATES COMPOSE, THEY DO NOT SHADOW. With
    //     always-sharp active the wait arm used to be unreachable (an if/else-if on the key path,
    //     an explicit `&& !zoom_sharp` on the wheel path) — and `detail_ready` reads READY on a
    //     LATCHED full-res failure, which says nothing about the thumb tier. So a zoomed
    //     always-sharp browse could step onto a shot with nothing at ANY tier, which is the one
    //     thing this setting promises cannot happen. Neither boundary had a row.
    app.set_compare(false); // the compare rows above turned it on; §43 is single-view only
    app.set_zoom_always_sharp(true);
    app.set_zoom(3.0);
    dfail.borrow_mut().insert(3); // shot 3's full-res has given up → §43 says "ready"
    // …and the fixture really can move under that pacing cap: with BOTH bars satisfied it steps.
    thumbs
        .borrow_mut()
        .insert(3, (slint::Image::from_rgba8(slint::SharedPixelBuffer::new(1, 1)), 0u64));
    assert_eq!(key_step(true, 2, 120), 3, "the credit clears one capped interval");
    thumbs.borrow_mut().remove(&3);
    assert_eq!(key_step(true, 2, 120), 2, "the thumb floor still holds under always-sharp");
    assert_eq!(wheel_step(true, 2, 120), 2, "…on the wheel too");
    // and §43 remains the STRICTER bar where it applies: a shot with a thumb but no full-res holds.
    dfail.borrow_mut().clear();
    assert_eq!(key_step(true, 0, 120), 0, "the detail bar is not weakened by the composition");
    app.set_zoom_always_sharp(false);
    app.set_zoom(1.0);
}

/// v0.8.125 (C3 / design-sweep O4) — THE BROWSE|ZOOM SEG STOPS BEING A DEAD CONTROL.
///
/// While both halves are pinned the seg paints from a FORCED value, so a click on "Browse" wrote
/// `cmp-wheel` and the handle snapped straight back to "Zoom" with no other response at all — and
/// the drag-a-thumb-onto-a-zone entry path LANDS in exactly that state, which makes this the first
/// thing a photographer touches after the marquee compare gesture. It now does the obvious thing:
/// unpin the half he is NOT judging (the focused one is the reference he chose) and switch.
///
/// FALSIFIER (L28): drop the `if (i == 0 && cmp.bothpin)` line from the seg's `changed` and row (2)
/// fails — the click writes cmp-wheel, `wheel-eff` forces it straight back, and the control is dead
/// again. Drop the `cmp.bothpin` mount gate from the caption and row (1) fails: the line would
/// claim the wheel zooms while a half is free to browse.
#[test]
fn the_browse_seg_is_live_while_both_compare_halves_are_pinned() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let app = boot();
    let unpinned: Rc<RefCell<Vec<i32>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = unpinned.clone();
    app.on_compare_toggle_pin(move |half| sink.borrow_mut().push(half));
    app.set_compare(true);
    app.set_cmp_wheel(1);
    app.set_pin_a(true);
    app.set_pin_b(true);
    app.set_cmp_focus(0); // judging A
    // v0.8.126 (judge-first e / audit N26): the caption LINGERS now — armed by Rust on entry into
    // the state and on every refusal — so the rig arms it explicitly rather than relying on a
    // sentence that used to be mounted for as long as bothpin lasted.
    app.set_cmp_bothpin_hint(true);
    hover(&app, 600.0, 300.0);

    // (1) the caption is mounted, and ONLY while both halves are held.
    let caption = |a: &ui::MainWindow| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_element_id(a, "MainWindow::bothpin-txt")
            .count()
    };
    assert_eq!(caption(&app), 1, "the wheel's behaviour has a stated reason while bothpin");

    // (2) THE FIX: clicking "Browse" (the seg's left cell) unpins the NON-focused half.
    let seg = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::cmpwheel")
        .next()
        .expect("the compare bar's Browse|Zoom seg");
    let p = seg.absolute_position();
    let sz = seg.size();
    click(
        &app,
        p.x + sz.width * 0.25,
        p.y + sz.height * 0.5,
        i_slint_core::items::PointerEventButton::Left,
    );
    assert_eq!(
        *unpinned.borrow(),
        vec![1],
        "B — the half he is NOT judging — is released, so Browse has something to browse"
    );
    assert_eq!(app.get_cmp_wheel(), 0, "…and the mode really is Browse now");
    // v0.8.126 (audit N35): …and THE END STATE, not just the intermediate. The click's own
    // `compare-toggle-pin` is a recording sink here, so `pin-b` was still true and `wheel-eff`
    // still forced Zoom — the row asserted "the mode really is Browse now" in a state where it was
    // not. Drive the real unpin the sink stands in for and assert through a surface `wheel-eff`
    // actually drives: the caption unmounts, which is the chain O4 depends on end to end.
    app.set_pin_b(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(caption(&app), 0, "bothpin fell, so wheel-eff follows cmp-wheel and Browse is live");
    app.set_pin_b(true);
    app.set_cmp_bothpin_hint(true);
    hover(&app, 600.0, 300.0);

    // (3) the mirror case: judging B releases A.
    unpinned.borrow_mut().clear();
    app.set_cmp_focus(1);
    app.set_cmp_wheel(1);
    hover(&app, 600.0, 300.0);
    click(
        &app,
        p.x + sz.width * 0.25,
        p.y + sz.height * 0.5,
        i_slint_core::items::PointerEventButton::Left,
    );
    assert_eq!(*unpinned.borrow(), vec![0]);

    // (4) with one half already free the click is an ordinary mode switch — no pin is touched.
    unpinned.borrow_mut().clear();
    app.set_pin_a(true);
    app.set_pin_b(false);
    app.set_cmp_wheel(1);
    hover(&app, 600.0, 300.0);
    assert_eq!(caption(&app), 0, "the caption is gone the moment a half is free");
    click(
        &app,
        p.x + sz.width * 0.25,
        p.y + sz.height * 0.5,
        i_slint_core::items::PointerEventButton::Left,
    );
    assert!(unpinned.borrow().is_empty(), "nothing to release — the seg is just a seg here");
    assert_eq!(app.get_cmp_wheel(), 0);

    // (5) v0.8.126 (judge-first e / audit N26): the caption is a LINGER, not a fixture. Bothpin is
    //     the drag-to-compare entry's permanent default, so a sentence mounted for as long as the
    //     state lasts parked instructional chrome over the two photographs indefinitely — in the
    //     mode whose entire purpose is looking at them. Rust arms it on entry into the state and
    //     again on every refusal; when the linger runs out the state is unchanged and the sentence
    //     is gone.
    app.set_pin_b(true);
    app.set_cmp_bothpin_hint(true);
    hover(&app, 600.0, 300.0);
    assert_eq!(caption(&app), 1, "armed: the sentence explains the state it was armed for");
    app.set_cmp_bothpin_hint(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(caption(&app), 0, "…and retires, without the pins changing at all");
    assert!(app.get_pin_a() && app.get_pin_b(), "the state itself is untouched");
}






/// v0.8.126 (R4+R5, audit N3+N13+N16+N21+N32) — THE RETARGET HELPER, IN TICK ORDER.
///
/// Two claims in `step_compare_retarget`'s own doc were false, and no row in the batch could see
/// either: "no invoker can bypass it" and "a refused move is put back before any other step has
/// seen it". `step_scrub_advance` and `step_wheel_advance` are `current` writers that run BELOW it
/// in the same tick, and the re-read that feeds display, filmstrip, prefetch and the cull chrome
/// happens after them. The pure truth table cannot observe step ORDER, so this row drives the two
/// steps in the order the tick runs them.
///
/// FALSIFIER (L28): delete the second `step_compare_retarget` call from the tick (step 4c) and the
/// ordering row fails — `current` is left on the drifted index for the whole back half of the tick,
/// which is the highlight chatter and the ~30-row filmstrip rebuild per frame. Make the `Only(h)`
/// arm ignore `NavKind` and the step row fails: the free half teleports beside the pin again.
/// Delete the `*current = to` reconcile from the `Step` arm and the cull-target row fails, because
/// `current` would name a shot on neither half — N12's shape, re-created by N13's fix.
#[test]
fn the_compare_retarget_step_is_wired_to_the_real_invokers() {
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    let app = boot();
    let r = cmp_rig(400);
    app.set_compare(true);
    app.set_scrub_fps(30.0);
    app.set_zoom_always_sharp(false);
    app.set_scrub_wait_cache(false);
    let nkind = Cell::new(crate::comparison::NavKind::Absolute);

    // ── (1) R5: a RELATIVE key move steps the FREE half from its own position ──
    app.set_pin_a(true);
    app.set_pin_b(false);
    app.set_cmp_focus(0); // judging the pinned reference
    r.a_idx.set(5);
    r.b_idx.set(300); // browsed a long way out — the comparison the photographer built
    let current = RefCell::new(6usize); // one arrow press: on_navigate wrote 5 + 1
    nkind.set(crate::comparison::NavKind::Relative);
    assert!(!crate::comparison::step_compare_retarget(
        &app, &current, &r.compare, &r.a_idx, &r.b_idx, &nkind, r.shots.len(),
    ));
    assert_eq!(r.b_idx.get(), 301, "B steps from 300 — it does not teleport to 6");
    assert_eq!(app.get_cmp_focus(), 1, "…and the half that moved takes the focus");
    assert_eq!(*current.borrow(), 301, "…and `current` is reconciled onto it (R1's invariant)");
    assert_eq!(nkind.get(), crate::comparison::NavKind::Absolute, "the tag is consumed and re-defaulted");
    // …so the cull target that follows names the shot actually on screen.
    assert_eq!(
        crate::comparison::compare_cull_target(app.get_cmp_focus(), r.a_idx.get(), r.b_idx.get()),
        301,
    );

    // ── (2) an ABSOLUTE jump still NAMES its destination (filmstrip click, Home/End, …) ──
    app.set_cmp_focus(0);
    r.b_idx.set(300);
    let current = RefCell::new(250usize);
    nkind.set(crate::comparison::NavKind::Absolute);
    assert!(!crate::comparison::step_compare_retarget(
        &app, &current, &r.compare, &r.a_idx, &r.b_idx, &nkind, r.shots.len(),
    ));
    assert_eq!(r.b_idx.get(), 250, "a named destination is honoured exactly");

    // ── (3) R4: THE TICK ORDER. Both halves held; a held key is scrubbing. ──
    app.set_pin_a(true);
    app.set_pin_b(true);
    app.set_cmp_focus(0);
    r.a_idx.set(10);
    r.b_idx.set(20);
    let current = RefCell::new(10usize);
    let now = Instant::now();
    let held = RefCell::new(1i32);
    let scrubbing = RefCell::new(true);
    let last_key = RefCell::new(now);
    let last_adv = RefCell::new(now - Duration::from_millis(40));
    let last_motion = RefCell::new(now);
    let thumbs: RefCell<crate::tick::ThumbCache> = RefCell::new(crate::tick::ThumbCache::new());
    let fastc: RefCell<crate::tick::FastCache> = RefCell::new(Default::default());
    let tfail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    let ffail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    let dcache: RefCell<crate::tick::DetailCache> = RefCell::new(Default::default());
    let dfail: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let dfps = Cell::new(0.0f32);
    let dpace: RefCell<crate::support::DetailPace> = RefCell::new(Default::default());

    // tick TOP: nothing has moved yet, so the helper is idle.
    assert!(!crate::comparison::step_compare_retarget(
        &app, &current, &r.compare, &r.a_idx, &r.b_idx, &nkind, r.shots.len(),
    ));
    // step 4: the scrub engine advances `current` off the pinned half, exactly as it does live.
    crate::navigation::step_scrub_advance(
        &app, now, r.shots.len(), 0, &held, &scrubbing, &last_key, &last_adv, &last_motion,
        &current, &r.shots, &thumbs, &fastc, &tfail, &ffail, &Default::default(), &dcache, &dfail, &dfps, &dpace,
        &nkind,
        None, crate::support::EfficiencyLimits::RELEASED, // v0.8.195: released for every pre-existing row
    );
    assert_ne!(*current.borrow(), 10, "the fixture really reproduces the in-tick write");
    // step 4c: THE FIX. The helper runs again, before the re-read that feeds every step below.
    let refused = crate::comparison::step_compare_retarget(
        &app, &current, &r.compare, &r.a_idx, &r.b_idx, &nkind, r.shots.len(),
    );
    assert!(refused, "both halves are held, so the move is refused");
    assert_eq!(
        *current.borrow(),
        10,
        "…and `current` is back on the focused half AT THE POINT `c` IS RE-READ — no drifted \
         index reaches display, filmstrip, prefetch or the cull chrome"
    );
    assert_eq!(r.a_idx.get(), 10, "and no held half moved");
    assert_eq!(r.b_idx.get(), 20);
}

/// v0.8.126 (R7 / audit N10+N20) — THE COMPARE BAND IN ITS WIDEST STATE, AT THE NARROWEST WINDOW.
///
/// C2's 116px badge grew the control bar by ~82px, and both pin labels solved their x AND a floored
/// name budget from that same width — so below a stage of ~620px the floor bound, the label became
/// wider than the gutter left for it, and label A's x went NEGATIVE. What the stage clipped was its
/// LEFT edge: the pin dot and the letter, i.e. the exact signifier C4 made load-bearing ("unpin one
/// to move it" while the dot you must click is off screen). Break-even before the round was ~540px,
/// below the 560px window minimum, so this was a REGRESSION, not a pre-existing condition — and the
/// round added 385 lines of rig without a row that measures this seam.
///
/// FALSIFIER (L28): restore `name-max: max(40px, …)` and drop the label's `width: min(…, slot)` and
/// the first two asserts fail at 560px. Remove the percentage clamp and the badge row fails — a
/// six-digit reading overflows a fixed-width chip, which is what makes the width a size rather than
/// a guess.
#[test]
fn the_compare_pin_labels_survive_the_narrowest_supported_window() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(560.0, 800.0)); // main_window.slint:86 minimum
    app.set_compare(true);
    app.set_sel_open(false);
    app.set_grid_open(false);
    // the WIDEST label state: a long name, a rating digit AND a reject glyph on both sides.
    app.set_name_a("IMG_20260729_183045_HDR.HEIC".into());
    app.set_name_b("IMG_20260729_183112_HDR.HEIC".into());
    app.set_rating_a(5);
    app.set_rating_b(5);
    app.set_rejected_a(true);
    app.set_rejected_b(true);
    app.set_pin_a(true);
    app.set_pin_b(true);
    // …and the WIDEST badge state: the accent word plus the clamped four-digit percentage.
    app.set_cmp_zoom_pct(crate::comparison::ZOOM_PCT_DISPLAY_MAX);
    app.set_cmp_zoom_pct_valid(true);
    app.set_cmp_detail_live(true);
    app.set_cmp_one_to_one_known(true);
    app.set_zoom(12.0);
    hover(&app, 300.0, 400.0);

    let el = |id: &str| {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id)
            .next()
            .unwrap_or_else(|| panic!("{id} is mounted"))
    };
    let stage = el("MainWindow::stage");
    let (sx, sw) = (stage.absolute_position().x, stage.size().width);
    let a = el("MainWindow::pinlabel-a");
    let b = el("MainWindow::pinlabel-b");
    assert!(
        a.absolute_position().x >= sx - 0.5,
        "label A's left edge — its pin DOT — is on the stage (x {} vs stage x {sx})",
        a.absolute_position().x
    );
    assert!(
        b.absolute_position().x + b.size().width <= sx + sw + 0.5,
        "label B's right edge is on the stage ({} vs {})",
        b.absolute_position().x + b.size().width,
        sx + sw
    );

    // the badge's own widest bounded state fits the fixed width it is sized from.
    let badge = el("MainWindow::cmpbadge");
    let word = el("FocusBadge::fbtext");
    let unit = el("FocusBadge::fbunit");
    let bright = badge.absolute_position().x + badge.size().width;
    assert!(
        word.size().width > 45.0,
        "the accent word is at its natural width, not compressed ({}) — otherwise the fit assert \
         below would pass vacuously",
        word.size().width
    );
    assert!(
        unit.absolute_position().x + unit.size().width <= bright,
        "\"Focus 1:1 {} %\" fits inside the chip ({} vs {bright})",
        crate::comparison::ZOOM_PCT_DISPLAY_MAX,
        unit.absolute_position().x + unit.size().width
    );
    let span = unit.absolute_position().x + unit.size().width - word.absolute_position().x;
    assert!(
        badge.size().width - span <= 30.0,
        "the fixed width IS the measured widest state, not a round number with air in it \
         (width {} vs content {span})",
        badge.size().width
    );

    // v1.0.0-rc (queue item 30, §2 R5 width leg): the Fit-loading word in the SAME fixed chip.
    // "Loading…" is an existing word of this component (the zoomed wait has read it since
    // v0.8.96), but item 30 makes it reachable at Fit, where the percentage beside it is a live
    // three-digit reading — so the pair is measured rather than assumed. The figure goes in the
    // round record; the assert is that it fits the 116 px the chip is sized to.
    app.set_zoom(1.0);
    app.set_cmp_zoom_pct(100);
    app.set_cmp_detail_live(false);
    app.set_cmp_detail_pending(true);
    hover(&app, 300.0, 400.0);
    let lw = el("FocusBadge::fbtext");
    let lu = el("FocusBadge::fbunit");
    let lspan = lu.absolute_position().x + lu.size().width - lw.absolute_position().x;
    assert!(
        lu.absolute_position().x + lu.size().width <= badge.absolute_position().x + badge.size().width,
        "\"Loading… 100 %\" fits inside the chip (content span {lspan} in {})",
        badge.size().width
    );
    assert!(lspan > 45.0, "…at its natural width, so the fit assert is not vacuous ({lspan})");
    app.set_cmp_detail_pending(false);
}

/// v0.8.127 (F1 — the owner's zoomed-browse FREEZE) — EVERY CAP THE PRODUCER CAN LEARN MUST BE ONE
/// THE CONSUMER CAN STEP.
///
/// The owner zoomed in with "Always sharp" on, held an arrow, and the photograph stopped changing —
/// no loading pill, no stall message, nothing. §43 had measured his 48 MP HEIC lane at 0.937 fps and
/// asked the advance loops for a 1067 ms step interval, and the loops could not take a single step
/// at that interval: all three carried a fixed 250 ms resync, so any interval at or above 250 ms had
/// its banked credit handed back before (wheel, compare) or on the same tick as (held key) the step
/// it was banking toward. The producer, the consumer and the EXECUTOR were three parties and only
/// two of them had ever been checked against each other — v0.8.124's R5 fixed the CONSUMER's
/// sentinel (`> 1.0` -> DETAIL_FPS_MIN) and left the loops that have to run the answer unexamined.
///
/// These rows drive the REAL steps across simulated 16 ms ticks (the `last_key` / `wheel_at`
/// re-stamping is what a held key's OS auto-repeat and a live spin do) and assert two things per
/// rate: it MOVES, and it moves at about the interval the cap asks for rather than whenever the
/// resync happened to let it through.
///
/// FALSIFIER (L28): restore the bare `Duration::from_millis(250)` at any of the three sites and that
/// site's sub-4-fps rows redden — the wheel and compare rows at 4.0 fps too, since a PRE-loop resync
/// pre-empts an interval of exactly 250 ms as well. Restore it at all three and the 0.937 row — the
/// owner's own measured lane — reds on every gesture in the app. Delete the `resync > interval` term
/// from either PRE-loop site and that site reds at every rate below 4 fps while the held key stays
/// green: the clamp then fires on the exact tick the credit reaches one step and hands it back
/// forever, which is the failure this row caught the first time it ran against the constant alone.
#[test]
fn every_scrub_cap_the_estimator_can_hold_is_one_the_advance_loops_can_step() {
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    let app = boot();
    app.set_scrub_fps(30.0);
    app.set_scrub_wait_cache(false); // C7's thumb bar is a different machine — keep it out
    app.set_compare(false);
    app.set_zoom_always_sharp(true);
    app.set_zoom(2.0); // §43 armed: zoomed + always-sharp in the single view
    let shots: Vec<falcon_decode::Shot> = (0..64)
        .map(|i| falcon_decode::Shot {
            id: i,
            name: format!("IMG_{i:04}"),
            has_raw: false,
            has_jpg: true,
            jpg: Some(std::path::PathBuf::from("C:/f/a.HEIC")),
            raw: None,
            kind: falcon_decode::SrcKind::Heic,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    // EVERYTHING CACHED, at every tier: this row is about the PACER, so nothing else may hold.
    let px = || slint::Image::from_rgba8(slint::SharedPixelBuffer::new(1, 1));
    let thumbs: RefCell<crate::tick::ThumbCache> =
        RefCell::new((0..64).map(|i| (i, (px(), 0u64))).collect());
    let detail: RefCell<crate::tick::DetailCache> =
        RefCell::new((0..64).map(|i| (i, (px(), 1u32, 1u32))).collect());
    let tfail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    let ffail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    let dfail: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let fastc: RefCell<crate::tick::FastCache> = RefCell::new(Default::default());
    let dfps = Cell::new(0.0f32);
    let dpace: RefCell<crate::support::DetailPace> = RefCell::new(Default::default());
    let nkind: Cell<crate::comparison::NavKind> = Cell::new(crate::comparison::NavKind::Absolute);

    // ── the three EXECUTORS, each driven a tick at a time until `current` first moves ──────
    // Returns the elapsed simulated ms at the first advance, or None if it never moved.
    let tick_ms = 16u64;
    let key_first_step =
        |fps: f32, budget_ms: u64, eff: crate::support::EfficiencyLimits| -> Option<u64> {
        dfps.set(fps);
        dpace.borrow_mut().on_folder_swap();
        let t0 = Instant::now();
        let held = RefCell::new(1i32);
        let scrubbing = RefCell::new(true);
        let last_key = RefCell::new(t0);
        let last_adv = RefCell::new(t0);
        let last_motion = RefCell::new(t0);
        let cur = RefCell::new(0usize);
        for k in 1..=(budget_ms / tick_ms) {
            let now = t0 + Duration::from_millis(tick_ms * k);
            *last_key.borrow_mut() = now; // the key is still down (the OS auto-repeat re-stamps)
            crate::navigation::step_scrub_advance(
                &app, now, shots.len(), 0, &held, &scrubbing, &last_key, &last_adv, &last_motion,
                &cur, &shots, &thumbs, &fastc, &tfail, &ffail, &Default::default(), &detail, &dfail, &dfps, &dpace,
                &nkind,
                None, eff, // v0.8.195 fix tail (skeptic A, O1 / L29): and the posture is a PARAMETER now
            );
            if *cur.borrow() != 0 {
                return Some(tick_ms * k);
            }
        }
        None
    };
    let wheel_first_step =
        |fps: f32, budget_ms: u64, eff: crate::support::EfficiencyLimits| -> Option<u64> {
        dfps.set(fps);
        dpace.borrow_mut().on_folder_swap();
        let t0 = Instant::now();
        let accum = Cell::new(crate::WHEEL_ACCUM_MAX);
        let wheel_at = RefCell::new(t0);
        let wheel_adv = RefCell::new(t0);
        let last_motion = RefCell::new(t0);
        let cur = RefCell::new(0usize);
        let qt = quiet_wheel_toast();
        for k in 1..=(budget_ms / tick_ms) {
            let now = t0 + Duration::from_millis(tick_ms * k);
            *wheel_at.borrow_mut() = now; // a live spin keeps this fresh (else the residual drops)
            crate::navigation::step_wheel_advance(
                &app, now, shots.len(), &accum, &wheel_at, &wheel_adv, &last_motion, &cur, &shots,
                &detail, &dfail, &dfps, &dpace, 0, &thumbs, &fastc, &tfail, &ffail, &Default::default(), &nkind,
                0, // v1.0 MERGE (F1-4): no nav key held
                eff, // v0.8.195 fix tail (skeptic A, O1 / L29)
                crate::navigation::WheelToast { counts_unread: &qt.0, left: &qt.1, at: &qt.2 },
            );
            if *cur.borrow() != 0 {
                return Some(tick_ms * k);
            }
        }
        None
    };
    // T3: the compare applier reads `effective_scrub_fps(app, 0.0)`, so its cap is the user's own
    // fps (floored at 1.0) — the freeze band is reached from the SETTING rather than from a measured
    // lane, and a slow card's bench fallback reaches it the same way.
    let cmp_first_step =
        |fps: f32, budget_ms: u64, eff: crate::support::EfficiencyLimits| -> Option<u64> {
        app.set_compare(true);
        app.set_pin_a(true); // A held, B free
        app.set_pin_b(false);
        app.set_cmp_focus(0);
        app.set_scrub_fps(fps);
        let t0 = Instant::now();
        let compare = Cell::new(true);
        let accum = Cell::new(crate::WHEEL_ACCUM_MAX);
        let wheel_at = RefCell::new(t0);
        let wheel_adv = RefCell::new(t0);
        let last_motion = RefCell::new(t0);
        let a_idx = Cell::new(0usize);
        let b_idx = Cell::new(0usize);
        let cur = RefCell::new(0usize);
        let ff = Cell::new(false);
        let mut out = None;
        for k in 1..=(budget_ms / tick_ms) {
            let now = t0 + Duration::from_millis(tick_ms * k);
            *wheel_at.borrow_mut() = now;
            crate::comparison::step_compare_browse_advance_for_test(
                &app, now, shots.len(), 0, &compare, &accum, &wheel_at, &wheel_adv, &last_motion,
                &a_idx, &b_idx, &cur, &ff, &nkind, &shots, &thumbs, &fastc, &tfail, &ffail, &Default::default(),
                eff, // v0.8.195 fix tail (skeptic A, O1 / L29)
                None,
            );
            if b_idx.get() != 0 {
                out = Some(tick_ms * k);
                break;
            }
        }
        app.set_compare(false);
        app.set_pin_a(false);
        app.set_scrub_fps(30.0);
        out
    };

    // ── T1: THE OWNER'S OWN LANE. 0.937 fps is a 1067 ms interval; before this fix neither the
    //    held key nor the wheel took a step in ANY number of ticks.
    let interval_ms = |fps: f32| (1000.0f32 / fps).max(8.0) as u64;
    let owner = 0.937f32;
    let kt = key_first_step(owner, 4_000, crate::support::EfficiencyLimits::RELEASED).expect("a held arrow must advance at the measured cap");
    let wt = wheel_first_step(owner, 4_000, crate::support::EfficiencyLimits::RELEASED).expect("…and so must the wheel over the same photos");
    for (what, got) in [("held key", kt), ("wheel", wt)] {
        assert!(
            got >= interval_ms(owner) && got <= interval_ms(owner) + 4 * tick_ms,
            "the {what} steps AT the capped interval ({} ms), not whenever a resync let it through: \
             {got} ms",
            interval_ms(owner)
        );
        assert!(got <= 1_500, "…and inside the 1.5 s the owner would ever wait: {got} ms");
    }

    // ── T2/T3: THE PROPERTY ROW. Every value `effective_scrub_fps` can return, on all three
    //    executors. DETAIL_FPS_MIN is the SLOWEST the fold can hold (I4's 3 s window), 0.937 is the
    //    owner's measured lane, 3.9/4.0 bracket the old 250 ms resync exactly (a pre-loop resync
    //    pre-empts 4.0 fps too, a post-loop one does not — the two shapes differ only there), and
    //    5.0/30.0 are shipped stops that must be byte-identical.
    // v0.8.195 fix tail (skeptic A, O1 — L29): **20.0 JOINS THE SWEEP.** The ledger's own words in
    // the round's pasted §4 are "test the executor at the new extremes — the fps ceiling: a multi-tick
    // executability row at 20 fps, not just the min() parity", and the round shipped
    // `EFFICIENCY_SCRUB_FPS_MAX` with its arithmetic pinned and its executability unpinned. The stop
    // is also a real one on the browse-speed popup's own scale, so it is worth a row on its own
    // terms; the ENGAGED arm below is the half that reaches it through the posture.
    for fps in [crate::support::DETAIL_FPS_MIN, 0.937, 3.9, 4.0, 5.0, 20.0, 30.0] {
        let want = interval_ms(fps);
        let budget = want * 2 + 10 * tick_ms;
        let k = key_first_step(fps, budget, crate::support::EfficiencyLimits::RELEASED)
            .unwrap_or_else(|| panic!("the HELD KEY never stepped at {fps} fps ({want} ms)"));
        let w = wheel_first_step(fps, budget, crate::support::EfficiencyLimits::RELEASED)
            .unwrap_or_else(|| panic!("the WHEEL never stepped at {fps} fps ({want} ms)"));
        assert!(k >= want && k <= want + 4 * tick_ms, "held key at {fps} fps: {k} ms vs {want} ms");
        assert!(w >= want && w <= want + 4 * tick_ms, "wheel at {fps} fps: {w} ms vs {want} ms");
        // the compare applier: its own cap (the user's fps, floored at 1.0), its own executor.
        app.set_compare(true);
        app.set_scrub_fps(fps);
        let cwant = interval_ms(crate::navigation::effective_scrub_fps(&app, 0.0, crate::support::EfficiencyLimits::RELEASED));
        app.set_compare(false);
        app.set_scrub_fps(30.0);
        let c = cmp_first_step(fps, cwant * 2 + 10 * tick_ms, crate::support::EfficiencyLimits::RELEASED)
            .unwrap_or_else(|| panic!("COMPARE BROWSE never stepped at {fps} fps ({cwant} ms)"));
        assert!(c >= cwant && c <= cwant + 4 * tick_ms, "compare at {fps} fps: {c} ms vs {cwant} ms");
    }

    // ── v0.8.195 FIX TAIL (skeptic A, O1 — L29): THE POSTURE'S CEILING, ON ALL THREE EXECUTORS. ─
    //
    // The round's one FEEL-VISIBLE arm shipped with a pure-arithmetic parity row on
    // `efficiency_scrub_cap` and nothing that ever ran an executor with the posture engaged — the
    // exact gap L29 names. This is the differential: the SAME 30 fps setting, driven twice, and the
    // engaged pass must land on the 50 ms step rather than the 33 ms one.
    //
    // It also settles the corner the skeptic could only hand-check: the compare wheel's pre-loop
    // resync is `max(250 ms, interval)`, which is 250 ms at BOTH 33 ms and 50 ms, so the lone-notch
    // class v0.8.175 exists for is in the same regime at the ceiling as it is at the default — and
    // the compare arm below proves the notch still lands rather than being eaten.
    app.set_zoom_always_sharp(false); // the ceiling is the UNZOOMED browse rate's own cap
    app.set_zoom(1.0);
    app.set_scrub_fps(30.0);
    // Round 2a: the 20 fps ceiling is Balanced's own limit now (the default mode's), driven through
    // a hand-built limited value exactly as before.
    let ceiling = crate::support::BALANCED_FPS_MAX;
    let capped = interval_ms(ceiling);
    let uncapped = interval_ms(30.0);
    assert!(capped > uncapped, "premise: the posture really is a slower step ({capped} vs {uncapped} ms)");
    let budget = capped * 2 + 10 * tick_ms;
    for (what, got) in [
        ("HELD KEY", key_first_step(30.0, budget, crate::support::EfficiencyLimits::test_ceiling(ceiling))),
        ("WHEEL", wheel_first_step(30.0, budget, crate::support::EfficiencyLimits::test_ceiling(ceiling))),
    ] {
        let got = got.unwrap_or_else(|| {
            panic!("the {what} never stepped at all with the posture engaged ({capped} ms wanted)")
        });
        assert!(
            got >= capped && got <= capped + 4 * tick_ms,
            "the {what} must step at the POSTURE's {capped} ms, not the setting's {uncapped} ms: {got} ms"
        );
    }
    // …and the compare applier, whose own cap is the user's fps (it passes 0.0 for the measured
    // lane), so the ceiling reaches it through exactly the same `min()`.
    app.set_scrub_fps(30.0);
    let c = cmp_first_step(30.0, budget, crate::support::EfficiencyLimits::test_ceiling(ceiling))
        .expect("COMPARE BROWSE never stepped with the posture engaged — the lone notch was eaten");
    assert!(
        c >= capped && c <= capped + 4 * tick_ms,
        "compare at the ceiling: {c} ms vs {capped} ms"
    );
    // The RELEASED control on the identical setting, so the row cannot pass by accident.
    let free = key_first_step(30.0, budget, crate::support::EfficiencyLimits::RELEASED).expect("released, the held key steps at 30 fps");
    assert!(
        free >= uncapped && free < capped,
        "released, the same 30 fps setting steps at {uncapped} ms: {free} ms"
    );
    // ── v0.8.196 FIX TAIL (skeptic A, O2 — L29 PAID AT THE WAVE'S OWN EXTREMES). ─────────────
    //
    // The sweep above is every value reachable through the SETTING, and the one engaged arm drove
    // `EFFICIENCY_SCRUB_FPS_MAX` — a constant the wave replaced. The ceilings this posture actually
    // ships are DERIVED and non-round: 12.8 (78 ms, the SIM arm's own number) and 10.3 (97 ms, the
    // seed arm's), and the 5 fps FLOOR is reached through `max(sustainable, FLOOR)` rather than
    // through any stop a user can pick. The ledger's words are "test the executor at the NEW
    // extremes"; v0.8.195 paid it for the constant and this wave replaced the constant.
    for ceil in [12.8f32, 10.3, crate::support::EFFICIENCY_CEILING_FLOOR_FPS] {
        let lim = crate::support::EfficiencyLimits::test_ceiling(ceil);
        let want = interval_ms(ceil);
        let budget = want * 2 + 10 * tick_ms;
        let k = key_first_step(30.0, budget, lim)
            .unwrap_or_else(|| panic!("the HELD KEY never stepped at a derived {ceil} fps"));
        let w = wheel_first_step(30.0, budget, lim)
            .unwrap_or_else(|| panic!("the WHEEL never stepped at a derived {ceil} fps"));
        assert!(
            k >= want && k <= want + 4 * tick_ms,
            "held key at the derived {ceil} fps: {k} ms vs {want} ms"
        );
        assert!(w >= want && w <= want + 4 * tick_ms, "wheel at {ceil} fps: {w} ms vs {want} ms");
        // the compare applier, whose own pre-loop resync is `max(250 ms, interval)` — 250 ms at
        // every one of these, so the lone-notch class sits in the same regime at all three.
        app.set_compare(true);
        let cwant = interval_ms(crate::navigation::effective_scrub_fps(&app, 0.0, lim));
        app.set_compare(false);
        let c = cmp_first_step(30.0, cwant * 2 + 10 * tick_ms, lim)
            .unwrap_or_else(|| panic!("COMPARE BROWSE never stepped at a derived {ceil} fps"));
        assert!(c >= cwant && c <= cwant + 4 * tick_ms, "compare at {ceil} fps: {c} ms vs {cwant} ms");
    }
    app.set_scrub_fps(30.0);
    app.set_zoom_always_sharp(false);
    app.set_zoom(1.0);
}

/// v0.8.175 (THE ZOOMED-WHEEL STICK — the owner's report, at the step) — ONE NOTCH, THE WHEEL
/// STOPS, AND THE PHOTO MOVES.
///
/// RED-FIRST, on the real executor. `wheel_at` is stamped ONCE here and never again: one notch,
/// then the physical wheel stops, which is exactly the gesture the owner made. On v0.8.174 every
/// row below returns `None` — the notch banks, `sharp_block` refuses it and zeroes its credit, and
/// 140 ms later the phantom-scroll rule discards the bank. Nothing moved and nothing was logged;
/// that is the whole of "the zoomed wheel sticks".
///
/// The rows separate the two faces of that eat. (1) is the reported one: the next shot's full-res
/// is not cached, so the §43 hold blocks. (2) needs no block at all — the frame IS cached and the
/// notch was still eaten, because at the owner's measured 0.937 fps lane the paced interval
/// (1067 ms) is far longer than the 140 ms staleness deadline, so the deadline always won. (3) is
/// the ruling's timing bar: at a cap whose interval is SHORTER than the deadline the escape hatch
/// fires at the notch, with the keypress's own promptness, not after the timeout.
///
/// FALSIFIER (L28): restore the head's `wheel_accum.set(0); return;` and all three rows return
/// `None` again. Make `wheel_step_decision`'s stale arm answer `DropExcess` and (1)+(2) red while
/// (3) stays green — the two halves of the fix are independently pinned. Delete the `pending == 1`
/// term and (3) still passes but the pure spin rows in `navigation::tests::scrub_wait_tests` red, which is where
/// "escape hatch, never the norm" is enforced.
#[test]
fn a_lone_zoomed_wheel_notch_is_never_discarded_unadvanced() {
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    let app = boot();
    app.set_scrub_fps(30.0);
    app.set_scrub_wait_cache(false); // C7's thumb bar is a different machine — kept out
    app.set_compare(false);
    app.set_zoom_always_sharp(true);
    app.set_zoom(2.0); // §43 armed: zoomed + always-sharp in the single view
    let shots: Vec<falcon_decode::Shot> = (0..8)
        .map(|i| falcon_decode::Shot {
            id: i,
            name: format!("IMG_{i:04}"),
            has_raw: false,
            has_jpg: true,
            jpg: Some(std::path::PathBuf::from("C:/f/a.HEIC")),
            raw: None,
            kind: falcon_decode::SrcKind::Heic,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let px = || slint::Image::from_rgba8(slint::SharedPixelBuffer::new(1, 1));
    let thumbs: RefCell<crate::tick::ThumbCache> =
        RefCell::new((0..8).map(|i| (i, (px(), 0u64))).collect());
    let tfail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    let ffail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    let dfail: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let fastc: RefCell<crate::tick::FastCache> = RefCell::new(Default::default());
    let nkind: Cell<crate::comparison::NavKind> = Cell::new(crate::comparison::NavKind::Absolute);

    let tick_ms = 16u64;
    // ONE notch banked, and then the wheel STOPS: `wheel_at` is never re-stamped, so the staleness
    // deadline arrives mid-run exactly as it does on the owner's desk. Returns the simulated ms at
    // which `current` first moved, or None if the notch was eaten.
    let one_notch = |cap: f32, next_cached: bool, budget_ms: u64| -> Option<u64> {
        let detail: RefCell<crate::tick::DetailCache> = RefCell::new(if next_cached {
            (0..8).map(|i| (i, (px(), 1u32, 1u32))).collect()
        } else {
            // the DISPLAYED shot is sharp; its neighbour is the cache miss that blocks §43
            std::iter::once((0usize, (px(), 1u32, 1u32))).collect()
        });
        let dfps = Cell::new(cap);
        let dpace: RefCell<crate::support::DetailPace> = RefCell::new(Default::default());
        let t0 = Instant::now();
        let accum = Cell::new(1i32);
        let wheel_at = RefCell::new(t0);
        let wheel_adv = RefCell::new(t0);
        let last_motion = RefCell::new(t0);
        let cur = RefCell::new(0usize);
        let qt = quiet_wheel_toast();
        for k in 1..=(budget_ms / tick_ms) {
            let now = t0 + Duration::from_millis(tick_ms * k);
            crate::navigation::step_wheel_advance(
                &app, now, shots.len(), &accum, &wheel_at, &wheel_adv, &last_motion, &cur, &shots,
                &detail, &dfail, &dfps, &dpace, 0, &thumbs, &fastc, &tfail, &ffail, &Default::default(), &nkind,
                0, // v1.0 MERGE (F1-4): no nav key held
                crate::support::EfficiencyLimits::RELEASED, // v0.8.195: released for every pre-existing row
                crate::navigation::WheelToast { counts_unread: &qt.0, left: &qt.1, at: &qt.2 },
            );
            if *cur.borrow() != 0 {
                return Some(tick_ms * k);
            }
        }
        None
    };

    let hold = crate::HOLD_TIMEOUT_MS;
    let owner = 0.937f32; // his measured 48 MP lane: a 1067 ms interval

    // (1) THE REPORTED BUG: next's full-res is not cached, the wheel stops, the notch advances on
    //     the proxy at the staleness deadline rather than evaporating at it.
    let blocked = one_notch(owner, false, 3_000)
        .expect("A BANKED NOTCH MAY NOT BE EATEN: the zoomed wheel stuck for the owner here");
    assert!(
        blocked <= hold + 4 * tick_ms,
        "the escape hatch pays out AT the deadline, not an interval later: {blocked} ms"
    );

    // (2) THE SECOND FACE — no block at all. Everything cached; the eat came from the paced
    //     interval simply being longer than the deadline, so the frame the mode promises was
    //     sitting on the GPU while the notch was thrown away.
    let ready = one_notch(owner, true, 3_000)
        .expect("a CACHED next frame was eaten too — the interval outran the staleness rule");
    assert!(ready <= hold + 4 * tick_ms, "…and it advances at the deadline: {ready} ms");

    // (3) THE TIMING BAR: where the interval is shorter than the deadline (10 fps = 100 ms, the
    //     un-benched default cap), the escape hatch fires AT THE NOTCH — the keypress feel the
    //     ruling asks for — rather than waiting for the wheel to go quiet.
    let at_notch = one_notch(10.0, false, 3_000).expect("the notch must advance at 10 fps too");
    assert!(
        at_notch < hold,
        "the escape hatch is a notch-time decision, not a timeout: {at_notch} ms vs the {hold} ms \
         staleness deadline"
    );

    app.set_zoom_always_sharp(false);
    app.set_zoom(1.0);
}

/// v0.8.127 (T5) — THE CLASS PIN: A PIN FLAG IS ONLY A PIN INSIDE COMPARE.
///
/// `pin-a` / `pin-b` and `cmp_a_idx` / `cmp_b_idx` are plain window properties that OUTLIVE a
/// compare session: leave compare with both halves held and the flags stay true with stale indices
/// underneath them. Every reader of those flags therefore has to test `compare` FIRST, and the two
/// that gate movement do — `nav_allowed` (main.rs:5677) opens with `if !compare.get() { return true }`
/// and `step_compare_retarget` (`comparison.rs`) opens with `if !compare.get() { return false }`. This
/// row pins that: in the single view a stale both-pinned state moves nothing, refuses nothing, and
/// the ordinary held-key advance walks straight through it.
///
/// It is a CLASS pin rather than a bug fix — it was green before v0.8.127 and must stay green. The
/// class is "a compare-scoped latch read outside compare", which is the same family as R2's
/// generation-keyed `HalfFrame` and the reason `nav_allowed` has that first line at all.
///
/// FALSIFIER (L28): delete the `!compare.get()` guard from `step_compare_retarget` and row (2)
/// reddens — the junk `cmp_b_idx` is assigned or `current` is thrown back to a stale index; delete
/// the same first line from `nav_allowed`'s body and single-view navigation goes dead whenever a
/// previous compare session left two pins set, which row (3) reproduces one layer down.
#[test]
fn a_stale_both_pinned_state_cannot_reach_single_view_navigation() {
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    let app = boot();
    app.set_scrub_fps(30.0);
    app.set_scrub_wait_cache(false);
    app.set_zoom_always_sharp(false);
    app.set_zoom(1.0);
    app.set_compare(false); // SINGLE VIEW …
    app.set_pin_a(true); // … with both pins left set by a previous compare session
    app.set_pin_b(true);
    app.set_cmp_focus(1);
    let shots: Vec<falcon_decode::Shot> = (0..8)
        .map(|i| falcon_decode::Shot {
            id: i,
            name: format!("IMG_{i:04}"),
            has_raw: false,
            has_jpg: true,
            jpg: Some(std::path::PathBuf::from("C:/f/a.jpg")),
            raw: None,
            kind: falcon_decode::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();

    // (1) the gate every navigation invoker asks BEFORE it writes `current` (R4). Outside compare
    //     the pins are not a hold — this is `nav_allowed`'s first line, and the single-view answer
    //     may not depend on the stale flags at all.
    let nav_allowed = |a: &ui::MainWindow| -> bool {
        !a.get_compare()
            || crate::comparison::unpinned_target(a.get_pin_a(), a.get_pin_b())
                != crate::comparison::PinTarget::NoneFree
    };
    assert!(nav_allowed(&app), "outside compare, two stale pins may not refuse navigation");

    // (2) the tick's belt, with JUNK indices from that dead session: it must not fire at all.
    let current = RefCell::new(3usize);
    let compare = Cell::new(false);
    let a_idx = Cell::new(999usize); // stale: a longer folder, a different sort
    let b_idx = Cell::new(777usize);
    let nkind: Cell<crate::comparison::NavKind> = Cell::new(crate::comparison::NavKind::Relative);
    let refused = crate::comparison::step_compare_retarget(
        &app, &current, &compare, &a_idx, &b_idx, &nkind, shots.len(),
    );
    assert!(!refused, "a single-view move is never refused by compare's pins");
    assert_eq!(*current.borrow(), 3, "…and `current` is left exactly where the invoker put it");
    assert_eq!((a_idx.get(), b_idx.get()), (999, 777), "no half is retargeted outside compare");

    // (3) and the real advance still moves the photograph, which is the user-visible claim.
    let thumbs: RefCell<crate::tick::ThumbCache> = RefCell::new(crate::tick::ThumbCache::new());
    let tfail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    let ffail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    let detail: RefCell<crate::tick::DetailCache> = RefCell::new(Default::default());
    let dfail: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let fastc: RefCell<crate::tick::FastCache> = RefCell::new(Default::default());
    let dfps = Cell::new(0.0f32);
    let dpace: RefCell<crate::support::DetailPace> = RefCell::new(Default::default());
    let now = Instant::now();
    let held = RefCell::new(1i32);
    let scrubbing = RefCell::new(true);
    let last_key = RefCell::new(now);
    let last_adv = RefCell::new(now - Duration::from_millis(40));
    let last_motion = RefCell::new(now);
    crate::navigation::step_scrub_advance(
        &app, now, shots.len(), 0, &held, &scrubbing, &last_key, &last_adv, &last_motion, &current,
        &shots, &thumbs, &fastc, &tfail, &ffail, &Default::default(), &detail, &dfail, &dfps, &dpace, &nkind,
        None, crate::support::EfficiencyLimits::RELEASED, // v0.8.195: released for every pre-existing row
    );
    assert_eq!(*current.borrow(), 4, "the held key advances in the single view, pins or no pins");
    app.set_pin_a(false);
    app.set_pin_b(false);
}

/// v0.8.127 (the MX Master 3S tilt) — THE WHEEL'S TWO MAPPINGS, AS THE UI ITSELF COMPUTES THEM.
///
/// The owner's thumb wheel tilts left/right and every one of the four scroll handlers read delta-y
/// only, through a ternary with no neutral arm: a tilt therefore took the FALSE branch in both
/// directions — zoom OUT on the stage (either way), backwards on the strip and in compare, smaller
/// on the watermark. The fix is two pure functions on the root that every handler now calls, so this
/// row measures the real expressions rather than a re-statement of them.
///
/// FALSIFIER (L28): drop the dominance test from `wheel-nav-dir` and the tilt rows return the
/// vertical mapping's -1 for a rightward tilt; drop the `dy == 0` arm and a pure tilt with |dx| <
/// |dy| (impossible) or a zero-zero event navigates BACKWARD; make `wheel-zoom-delta` return `dy`
/// unconditionally and the "a tilt can never zoom" row reddens with the -1 that shrank the photo.
#[test]
fn a_horizontal_tilt_navigates_and_never_zooms() {
    let app = boot();

    // (1) a PURE TILT: dy is exactly zero, which is what the hardware sends. Right = NEXT (the
    //     filmstrip's own left-to-right order); left = previous. Neither zooms.
    assert_eq!(app.invoke_wheel_nav_dir(120.0, 0.0), 1, "tilt RIGHT walks forward along the strip");
    assert_eq!(app.invoke_wheel_nav_dir(-120.0, 0.0), -1, "tilt LEFT walks back");
    assert_eq!(app.invoke_wheel_zoom_delta(120.0, 0.0), 0.0, "a tilt is not a zoom…");
    assert_eq!(app.invoke_wheel_zoom_delta(-120.0, 0.0), 0.0, "…in either direction (it zoomed OUT)");

    // (2) THE VERTICAL WHEEL IS UNTOUCHED — byte-identical to `e.delta-y > 0 ? -1 : 1` and
    //     `e.delta-y / 1px`, which is what every one of the four sites carried.
    assert_eq!(app.invoke_wheel_nav_dir(0.0, 120.0), -1, "wheel up = previous photo (unchanged)");
    assert_eq!(app.invoke_wheel_nav_dir(0.0, -120.0), 1, "wheel down = next photo (unchanged)");
    assert_eq!(app.invoke_wheel_zoom_delta(0.0, 120.0), 120.0, "the zoom delta passes through");
    assert_eq!(app.invoke_wheel_zoom_delta(0.0, -120.0), -120.0);

    // (3) HORIZONTAL WINS ONLY WHEN IT DOMINATES, so a diagonal trackpad flick keeps the vertical
    //     behaviour it has today rather than flipping meaning halfway through a gesture.
    assert_eq!(app.invoke_wheel_nav_dir(4.0, 20.0), -1, "a mostly-vertical flick is still vertical");
    assert_eq!(app.invoke_wheel_zoom_delta(4.0, 20.0), 20.0);
    assert_eq!(app.invoke_wheel_nav_dir(20.0, 4.0), 1, "a mostly-horizontal one is a tilt");
    assert_eq!(app.invoke_wheel_zoom_delta(20.0, 4.0), 0.0);
    assert_eq!(app.invoke_wheel_nav_dir(9.0, 9.0), -1, "a tie is NOT dominance — vertical keeps it");

    // (4) A ZERO-ZERO EVENT IS INERT. Both mappings return 0, and 0 is a no-op at every receiver —
    //     which is the half of this fix that lives in Rust (`on_navigate_step` folded 0 to +1).
    assert_eq!(app.invoke_wheel_nav_dir(0.0, 0.0), 0, "nothing moved, so nothing navigates");
    assert_eq!(app.invoke_wheel_zoom_delta(0.0, 0.0), 0.0, "…and nothing zooms");
}

/// v0.8.158 (B1b, OWNER RULING Q16) - **THE DEVELOP PANEL IS NOT IN COMPARE, AND ITS TOGGLE IS.**
///
/// "entering A/B compare HIDES the develop panel by default; the compare floating control bar
/// gains one more button: Show RAW (the RAW toggle)." Both halves are asserted together because
/// either alone is a trap: hiding the panel without moving the toggle deletes the RAW/JPG switch
/// from the mode, and adding the toggle without hiding the panel ships two of them.
///
/// FALSIFIER (L28): drop `&& !root.compare` from `raw-panel-mounted` and block 1 reddens; drop it
/// from `raw-stub-mounted` and block 2 reddens (the stub is the way BACK to the panel, so it has to
/// go with it); delete `cmpraw` and block 3 reddens; bind the toggle's opacity/gate to
/// `cur-has-raw` instead of `cmp-has-raw` and block 3's premise (cur-has-raw left FALSE) makes the
/// mounted control describe the wrong shot.
#[test]
fn compare_hides_the_develop_panel_and_hosts_its_raw_toggle() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    app.set_immersive(false);
    app.set_raw_open(true);
    app.set_raw_min(false);

    let mounted = |a: &ui::MainWindow, id: &str| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_element_id(a, id).count()
    };

    // ── (1) SINGLE VIEW: the panel is there. COMPARE: it is not - and leaving RESTORES it, because
    //     the term is a MODE term and writes neither `raw-open` nor `raw-min`.
    app.set_compare(false);
    hover(&app, 700.0, 400.0);
    assert_eq!(mounted(&app, "MainWindow::rawpanel"), 1, "premise: the develop panel is open in single view");
    app.set_compare(true);
    hover(&app, 700.0, 400.0);
    assert_eq!(mounted(&app, "MainWindow::rawpanel"), 0, "compare HIDES the develop panel");
    app.set_compare(false);
    hover(&app, 700.0, 400.0);
    assert_eq!(mounted(&app, "MainWindow::rawpanel"), 1, "...and leaving compare restores it, unlatched");
    assert!(app.get_raw_open() && !app.get_raw_min(), "the visibility fields were never written");

    // ── (2) THE PARKED STUB GOES WITH IT.
    app.set_raw_min(true);
    hover(&app, 700.0, 400.0);
    assert_eq!(mounted(&app, "MainWindow::magstub"), 1, "premise: minimised in single view = the stub");
    app.set_compare(true);
    hover(&app, 700.0, 400.0);
    assert_eq!(mounted(&app, "MainWindow::magstub"), 0, "compare hides the parked stub too");
    app.set_raw_min(false);

    // ── (3) THE BAR CARRIES THE TOGGLE, gated on COMPARE's own fact (L21). `cur-has-raw` describes
    //     the single view's cursor and is left FALSE throughout to prove it is unread here.
    app.set_cur_has_raw(false);
    app.set_cmp_has_raw(true);
    app.set_cmp_raw_only(false);
    app.set_cmp_finished_format("JPG".into());
    hover(&app, 700.0, 400.0);
    let seg = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::cmpraw")
        .next()
        .expect("the compare bar's RAW toggle is mounted in compare");
    assert!(seg.size().width > 0.0, "the toggle has real geometry in the bar");
    let texts = |a: &ui::MainWindow| -> Vec<String> {
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(a, "Text")
            .filter_map(|t| t.accessible_label())
            .map(|s| s.to_string())
            .collect()
    };
    let labels = texts(&app);
    assert!(labels.iter().any(|l| l == "RAW"), "the bar's toggle names its RAW cell:\n{labels:?}");
    assert!(
        labels.iter().any(|l| l == "JPG"),
        "...and its finished-file cell, so BOTH states are labelled and neither can lie (L20):\n{labels:?}"
    );
    // The Q17 rule applied to a PAIR: two RAW-only halves relabel the left cell.
    app.set_cmp_raw_only(true);
    hover(&app, 700.0, 400.0);
    let labels2 = texts(&app);
    assert!(
        labels2.iter().any(|l| l == "Preview") && !labels2.iter().any(|l| l == "JPG"),
        "a RAW-only pair says Preview, never JPG:\n{labels2:?}"
    );

    // ── (4) L5, THE WIDEST STATE: the bar with its new button still fits the supported minimum
    //     window, and the two pin labels still have a positive slot to flank it in.
    app.window().set_size(slint::LogicalSize::new(560.0, 600.0));
    hover(&app, 280.0, 300.0);
    let bar = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::ctlbar")
        .next()
        .expect("the compare control bar");
    let bw = bar.size().width;
    assert!(
        bw <= 560.0,
        "the compare bar with the RAW toggle must fit the 560px supported minimum; it is {bw}px"
    );
    assert!(bar.absolute_position().x >= 0.0, "...and it is centred inside the stage, not off its left edge");
    app.set_compare(false);
}

/// v0.8.158 (B1c, OWNER RULING Q24) - **BOTH PIN LABELS EXIST TO CARRY THE WARNING.**
///
/// The colour itself is argued from source (the rig cannot read a rendered colour, and the house
/// verification rule is that colour/geometry claims are argued from computed values): both
/// `ComparePinLabel` instances are handed `warn: root.cmp-same-shot`, and the component paints the
/// NAME `Theme.warn` on it. What the rig owns is the pair - the ruling says both names turn, and a
/// warning on one side would read as a fact about that side.
///
/// The IDENTITY half of the ruling (equal names are not one photograph, L42) is pinned by
/// `support::compare_same_shot`'s differential row, which is where the decision is actually made.
///
/// FALSIFIER (L28): mount-gate either `pinlabel-a` / `pinlabel-b` on anything, or drop one of the
/// two `warn:` binds, and this row can no longer find its pair of labels.
#[test]
fn the_same_shot_warning_has_two_labels_to_paint() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    app.set_immersive(false);
    app.set_compare(true);
    app.set_name_a("DSC_0001.JPG".into());
    app.set_name_b("DSC_0002.JPG".into());
    app.set_cmp_same_shot(true);
    hover(&app, 700.0, 400.0);
    let labels = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "ComparePinLabel")
        .count();
    assert_eq!(labels, 2, "compare mounts BOTH pin labels - the warning is a pair, never one side");
    app.set_compare(false);
}


/// v0.8.159 (B2, OWNER RULING Q19, first sentence) - **COMPARE MINIMISES THE INFO PANEL TO ITS
/// STUB, AND THAT IS NOT THE SAME WORD AS THE DEVELOP PANEL'S.**
///
/// Two panels, two rulings, two mechanisms, and this row exists because they are one wave apart and
/// look alike: Q16 HIDES the develop panel (a mode term in its mount gate - nothing is written, and
/// no stub remains), Q19 MINIMISES the info panel (a real `info-min` write - L25's stub stays, so
/// one click brings it back INSIDE compare, which is what "by default" means).
///
/// Driven through the real `photo_details::step_compare_info_panel` against a real MainWindow, because the
/// claim is about an EDGE and about the two panels' surfaces on the other side of it.
///
/// FALSIFIER (L28): make the info panel's mount gate carry `!compare` (i.e. copy Q16's mechanism
/// onto Q19) and block 2 reddens - the stub would be gone with the panel. Drop the `by_us` latch
/// and block 3 reddens: a panel that was already minimised before compare would spring open on the
/// way out.
#[test]
fn compare_minimises_the_info_panel_to_its_stub() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 950.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(true);
    app.set_info_min(false);
    let last = std::cell::Cell::new(false);
    let by_us = std::cell::Cell::new(false);
    let pms = panel_seen();
    let step = |a: &ui::MainWindow| {
        crate::photo_details::step_compare_info_panel(a, &last, &by_us, &pms);
        hover(a, 700.0, 500.0);
    };
    let mounted = |a: &ui::MainWindow, id: &str| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_element_id(a, id).count()
    };

    // ── (1) PREMISE: single view, the expanded panel is up and there is no stub.
    step(&app);
    assert_eq!(mounted(&app, "MainWindow::exifpanel"), 1, "premise: the info panel is open");
    assert_eq!(mounted(&app, "MainWindow::infostub"), 0, "premise: …so no stub");

    // ── (2) ENTER COMPARE: the panel minimises and the STUB takes its place. Both halves matter -
    //     a hide would leave neither.
    app.set_compare(true);
    step(&app);
    assert!(app.get_info_min(), "entering compare MINIMISES it (a written field, not a mode gate)");
    assert_eq!(mounted(&app, "MainWindow::exifpanel"), 0, "the expanded panel is away…");
    assert_eq!(mounted(&app, "MainWindow::infostub"), 1, "…and its stub is on screen - L25, closed is not gone");
    assert!(app.get_info_open(), "and it is MINIMISED, not turned off");

    // ── (3) LEAVE: restored, because this edge is what minimised it.
    app.set_compare(false);
    step(&app);
    assert!(!app.get_info_min(), "leaving restores what the entry took");
    assert_eq!(mounted(&app, "MainWindow::exifpanel"), 1, "…and the panel is back");

    // ── (4) A PANEL THE USER HAD ALREADY MINIMISED IS NOT SPRUNG OPEN ON THE WAY OUT.
    app.set_info_min(true);
    app.set_compare(true);
    step(&app);
    assert!(app.get_info_min(), "already minimised: nothing to do on entry");
    app.set_compare(false);
    step(&app);
    assert!(app.get_info_min(), "…and nothing to undo on exit - the latch says we did not do it");
    app.set_info_min(false);
}



/// v1.0.0-rc (queue item 30, §1.D / §2 R4 — owner ruling 2.3b) — **A DROPPED WHEEL NOTCH SPEAKS.**
///
/// With "Never browse onto a blank photo" ON, one notch onto a photo with nothing to show — and
/// then the wheel going quiet — is discarded. Since v0.8.175 that discard is honest in the LOG
/// (`wheel_notch_dropped_line`); on screen it was silence, and the owner ruled 2.3b: *"as
/// recommended — the same brief toast the other refusal shows"*. The refusal it means is the cull
/// key's `cull_gate` sentence, so this rides the same card, the same kind, the same 10 s linger and
/// the same 1.5 s limiter — with the GESTURE'S OWN VERB (a notch is scrolled, not pressed).
///
/// It is raised INSIDE `step_wheel_advance`, under the log's own `say` gate, so this row reaches
/// it. A raise at the `main.rs` call site would have been a site no row can drive (L28's uncalled-
/// twin shape), and the limiter is measured against the STEP'S OWN `now`, which is why this row can
/// place the previous raise at an exact distance instead of sleeping.
///
/// FALSIFIER (L28): raise for `pending == 3` as well (drop the `say` gate) and the EXCESS row
/// reddens — an excess of a spin is legitimately dropped and stays log-free and silent; drop the
/// limiter and the 500 ms row raises a second card half a second after the first.
#[test]
fn a_dropped_wheel_notch_says_so_on_screen_once_every_second_and_a_half() {
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    let app = boot();
    app.set_motion_ui(false);
    app.set_zoom(1.0);
    app.set_zoom_always_sharp(false); // §43 is a different machine — it cannot reach this arm

    let shots: Vec<falcon_decode::Shot> = (0..4)
        .map(|i| falcon_decode::Shot {
            id: i,
            name: format!("IMG_{i:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from("C:/f/a.HEIC")),
            kind: falcon_decode::SrcKind::Heic,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let thumbs: RefCell<crate::tick::ThumbCache> = RefCell::new(crate::tick::ThumbCache::new());
    let tfail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    let ffail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    let detail: RefCell<crate::tick::DetailCache> = RefCell::new(Default::default());
    let dfail: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let dfps = Cell::new(0.0f32);
    let dpace: RefCell<crate::support::DetailPace> = RefCell::new(Default::default());
    let fastc: RefCell<crate::tick::FastCache> = RefCell::new(Default::default());
    let nkind: Cell<crate::comparison::NavKind> = Cell::new(crate::comparison::NavKind::Absolute);

    /// (cur, accum, toast text, toast linger, toast shown)
    struct Out(usize, i32, String, i32, bool);
    // `spoke_ms_ago` seeds the limiter cell relative to the step's OWN `now`.
    let drop_step = |wait: bool, notches: i32, spoke_ms_ago: Option<u64>| -> Out {
        app.set_scrub_wait_cache(wait);
        app.set_toast_text("".into());
        app.set_toast_show(false);
        let now = Instant::now();
        let accum = Cell::new(notches);
        // 200 ms > HOLD_TIMEOUT_MS (140): the spin is OVER, which is the whole premise of this arm.
        let wheel_at = RefCell::new(now - Duration::from_millis(200));
        let wheel_adv = RefCell::new(now - Duration::from_millis(200));
        let last_motion = RefCell::new(now);
        let cur = RefCell::new(0usize);
        let tcu = Cell::new(true);
        let tleft = Cell::new(0i32);
        let at: Cell<Option<Instant>> =
            Cell::new(spoke_ms_ago.map(|ms| now - Duration::from_millis(ms)));
        crate::navigation::step_wheel_advance(
            &app, now, shots.len(), &accum, &wheel_at, &wheel_adv, &last_motion, &cur,
            &shots, &detail, &dfail, &dfps, &dpace, 0, &thumbs, &fastc, &tfail, &ffail, &Default::default(), &nkind,
            0, // no nav key held: the wheel owns `current` in every row here
            crate::support::EfficiencyLimits::RELEASED,
            crate::navigation::WheelToast { counts_unread: &tcu, left: &tleft, at: &at },
        );
        let landed = *cur.borrow();
        Out(landed, accum.get(), app.get_toast_text().to_string(), tleft.get(), app.get_toast_show())
    };

    // ── (1) THE DROP: the bar is on, shot 1 has nothing in hand, the wheel has gone quiet.
    let o = drop_step(true, 1, None);
    assert_eq!(o.0, 0, "the notch is not applied — that is the setting doing its job");
    assert_eq!(o.1, 0, "…and the bank is cleared");
    assert_eq!(o.2, crate::support::WHEEL_WAIT_TOAST);
    assert!(o.4, "…and, unlike every build before this one, the user is told");
    assert_eq!(o.3, 10_000, "the cull gate's own linger — the same brief toast (owner, 2.3b)");

    // ── (2) THE LIMITER, against the step's own clock. Half a second later: nothing.
    let o = drop_step(true, 1, Some(500));
    assert_eq!(o.2, "", "a second notch inside 1.5 s repeats no sentence");
    assert!(!o.4);
    assert_eq!(o.1, 0, "…and the drop itself is unaffected — only the SAYING is rate-limited");
    // …and past the gap it speaks again.
    let o = drop_step(true, 1, Some(1_600));
    assert_eq!(o.2, crate::support::WHEEL_WAIT_TOAST, "a new gesture, a new notice");

    // ── (3) ABSENCE: an EXCESS is legitimately dropped and stays silent (v0.8.175's rule, and the
    //        `say` gate the log line already used).
    let o = drop_step(true, 3, None);
    assert_eq!(o.2, "", "three banked notches at the end of a spin are excess, not a refusal");
    assert!(!o.4);

    // ── (4) ABSENCE: with the bar OFF the wheel simply advances — nothing was refused.
    let o = drop_step(false, 1, None);
    assert_eq!(o.0, 1, "the gate is off: the notch lands");
    assert_eq!(o.2, "");

    // ── (5) ABSENCE: a thumbnail satisfies the bar, so there is nothing to refuse.
    thumbs
        .borrow_mut()
        .insert(1, (slint::Image::from_rgba8(slint::SharedPixelBuffer::new(1, 1)), 0u64));
    let o = drop_step(true, 1, None);
    assert_eq!(o.0, 1, "a preview is enough — the promise is kept and the browse moves");
    assert_eq!(o.2, "");
    thumbs.borrow_mut().clear();

    // ── (6) THE OTHER ROUTE IS NOT THIS ROUND'S. `WheelDrop::Held` is macOS-only
    //        (`HELD_KEY_OWNS_NAV`), keeps its once-per-hold log line and gains no toast — sheet
    //        3.1c owns it. Where the const is false the Held arm cannot be reached, so this row
    //        checks only that the WaitBar route speaks there.
    if !crate::support::HELD_KEY_OWNS_NAV {
        let o = drop_step(true, 1, None);
        assert_eq!(o.2, crate::support::WHEEL_WAIT_TOAST, "the WaitBar route is the one that speaks");
    }
    app.set_scrub_wait_cache(false);
    app.set_toast_show(false);
}

// Browsing a verified partial list works while the folder loads. Queue entry 6 (changed on purpose):
// stars, flags, rejects and turns no longer wait for the folder (`modal-open` is false); Home and End
// still do, through their own term. Falsifier: keep arrows/wheel on popup-open rather than the
// inspection/navigation gate, drop Home/End's opening term, or let real dialogs/menus fall through
// that gate.
#[test]
fn refinement_view_only_browses_neighbours_but_true_popups_still_block() {
    use std::{cell::Cell,rc::Rc};
    use slint::platform::Key;
    let app=boot_titlebar(); app.set_motion_ui(false); app.set_empty_state(false);
    app.set_opening_photo(true); app.set_photo_ready(true);
    app.set_grid_open(false); app.set_film_visible(false); app.set_raw_open(false); app.set_info_open(false);
    app.set_count_all(21); app.set_cur_idx(10); app.set_wheel_nav(true);
    let hits=Rc::new(Cell::new(0));
    let h=hits.clone(); app.on_navigate(move |_|h.set(h.get()+1));
    let h=hits.clone(); app.on_navigate_step(move |_|h.set(h.get()+1));
    let h=hits.clone(); app.on_sel_jump(move |_|h.set(h.get()+1));
    hover(&app,700.,400.);
    assert!(!app.get_modal_open(),"stars, flags, rejects and turns work while the folder loads");
    assert_eq!(app.invoke_sel_gesture_kind(true,false),-1,"no partial-list multi-selection");
    key(&app,Key::RightArrow); key(&app,Key::LeftArrow);
    key(&app,Key::Home); key(&app,Key::End); wheel(&app,700.,400.,-40.);
    assert_eq!(hits.get(),3,"arrows/wheel browse before full scan; Home/End still need real folder endpoints");
    assert!(app.invoke_neighbour_browse_allowed(false,false));
    assert!(!app.invoke_neighbour_browse_allowed(true,false));
    assert!(!app.invoke_neighbour_browse_allowed(false,true));
    for popup in 0..4 {
        match popup { 0=>app.set_settings_open(true),1=>ask_confirm(&app,ConfirmKind::CopyPicks),
            2=>app.set_sort_open(true),_=>app.set_welcome_open(true) }
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        let before=hits.get(); key(&app,Key::RightArrow); wheel(&app,700.,400.,-40.);
        // Queue entry 6 (changed on purpose): with Settings open the arrow key browses; the wheel still waits.
        assert_eq!(hits.get(),before+usize::from(popup==0),"popup {popup}: the wheel stays blocked, and the key unless it is Settings");
        app.set_settings_open(false); app.set_confirm_kind(0); app.set_sort_open(false); app.set_welcome_open(false);
    }
}

/// Queue entry 6 (the owner's row: "browsing keys work while the browse-speed panel or Settings is
/// open"), through the real key handler, on a list of named photos whose callbacks move `cur-idx` as
/// Rust would. With Settings open, then with the browse-speed panel open, twice each: → and ← step,
/// Home and End go to ANT and JAY, ↓ and ↑ in the grid move a row; a held → presses, repeats and
/// releases; a star key still reaches nothing (the Rust key handler reads `modal-open`, still true);
/// the wheel and a click on a thumbnail still wait, as they did. With a confirm dialog, the
/// forget-display confirm or the language list on top of Settings, or a menu open, → waits.
///
/// FALSIFIER (L28): the arrows, Home/End or the grid's arrows read `photo-popup-open` again; `dialog-open`
/// leaves out a real dialog from `real-dialog-open`; `browse-keys-blocked` leaves out the menus or the
/// language list; `modal-open` stops counting Settings.
#[test]
fn the_browsing_keys_work_with_settings_or_the_speed_panel_open() {
    use slint::platform::{Key, WindowEvent as W};
    use std::{cell::{Cell, RefCell}, rc::Rc};
    const NAMES: [&str; 10] = ["ANT", "BEE", "CAT", "DOG", "EEL", "FOX", "GNU", "HEN", "IBIS", "JAY"];
    let app = boot_titlebar();
    app.set_motion_ui(false); app.set_welcome_open(false); app.set_empty_state(false);
    app.set_count_all(10); app.set_cur_idx(4); app.set_wheel_nav(true);
    app.set_grid_open(true); app.set_grid_cols(3); app.set_grid_virtual_h(400.);
    let items: Vec<ui::FilmItem> = NAMES.iter().enumerate().map(|(i, n)| ui::FilmItem {
        idx: i as i32, name: (*n).into(), valid: true, ..Default::default() }).collect();
    app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(items)));
    let weak = app.as_weak();
    app.on_navigate(move |d| { let a = weak.upgrade().unwrap(); a.set_cur_idx((a.get_cur_idx() + d).clamp(0, 9)); });
    let weak = app.as_weak();
    app.on_sel_jump(move |i| weak.upgrade().unwrap().set_cur_idx(i));
    let released = Rc::new(Cell::new(0)); let r = released.clone(); app.on_nav_released(move || r.set(r.get() + 1));
    let wheel_steps = Rc::new(Cell::new(0)); let w = wheel_steps.clone(); app.on_navigate_step(move |_| w.set(w.get() + 1));
    let typed = Rc::new(RefCell::new(Vec::<String>::new())); let t = typed.clone();
    app.on_key_typed(move |k, _| t.borrow_mut().push(k.to_string()));
    let on = || NAMES[app.get_cur_idx() as usize];
    let settle = || i_slint_core::properties::ChangeTracker::run_change_handlers();
    for (panel, open) in [("Settings", 0), ("the browse-speed panel", 1), ("Settings", 0), ("the browse-speed panel", 1)] {
        if open == 0 { app.set_settings_open(true) } else { app.set_loading_open(true) }
        settle();
        hover(&app, 900., 400.);
        app.set_cur_idx(4);
        key(&app, Key::RightArrow);
        assert_eq!(on(), "FOX", "{panel}: → steps from EEL");
        key(&app, Key::RightArrow); key(&app, Key::LeftArrow);
        assert_eq!(on(), "FOX", "{panel}: → then ←");
        key(&app, Key::DownArrow);
        assert_eq!(on(), "IBIS", "{panel}: ↓ in the grid moves a row");
        key(&app, Key::UpArrow);
        assert_eq!(on(), "FOX", "{panel}: ↑ moves back");
        key(&app, Key::End);
        assert_eq!(on(), "JAY", "{panel}: End");
        key(&app, Key::Home);
        assert_eq!(on(), "ANT", "{panel}: Home");
        // Held: the press, two of the system's repeats, the release.
        let before = released.get();
        app.window().dispatch_event(W::KeyPressed { text: Key::RightArrow.into() });
        for _ in 0..2 { app.window().dispatch_event(W::KeyPressRepeated { text: Key::RightArrow.into() }); }
        app.window().dispatch_event(W::KeyReleased { text: Key::RightArrow.into() });
        settle();
        assert_eq!((on(), released.get() - before), ("DOG", 1), "{panel}: a held → runs and stops");
        // Everything else the panel blocks stays blocked.
        assert!(app.get_modal_open(), "{panel}: the star key's own gate (Rust's `key_typed` reads `modal-open`)");
        typed.borrow_mut().clear();
        app.window().dispatch_event(W::KeyPressed { text: "3".into() });
        app.window().dispatch_event(W::KeyReleased { text: "3".into() });
        assert_eq!(*typed.borrow(), ["3"], "{panel}: the digit goes to the Rust handler, which refuses it");
        let steps = wheel_steps.get();
        wheel(&app, 900., 400., -40.);
        assert_eq!(wheel_steps.get(), steps, "{panel}: the photo wheel still waits");
        // Every thumbnail click (the grid's, the filmstrip's, the Review list's, the blue edges) asks this.
        assert!(!app.invoke_neighbour_browse_allowed(false, false), "{panel}: a click on a thumbnail still waits");
        // What still stops the keys with the panel open.
        let blockers: [(&str, &dyn Fn(bool)); 4] = [
            ("a confirm dialog", &|b| if b { ask_confirm(&app, ConfirmKind::CopyPicks) } else { app.set_confirm_kind(0) }),
            ("the forget-display confirm", &|b| app.set_display_del_confirm(b)),
            ("the language list", &|b| app.set_language_menu_open(b)),
            ("the photo menu", &|b| crate::photo_menu::set_open(&app, false, b)),
        ];
        for (what, set) in blockers {
            set(true); settle();
            key(&app, Key::RightArrow); key(&app, Key::End); key(&app, Key::DownArrow);
            assert_eq!(on(), "DOG", "{panel}: {what} still stops the browsing keys");
            set(false); settle();
        }
        app.set_settings_open(false); app.set_loading_open(false); settle();
    }
}

/// Queue entry 6: a text field in the browse-speed panel that has the keyboard keeps its arrows. A
/// click on the speed's Custom cell opens its number field; → and End there move the caret, not the
/// photo; Enter hands the keyboard back, and → browses again. Twice.
///
/// FALSIFIER (L28): the speed panel's `custom-committed` stops giving the keyboard back
/// (`keys.focus()`): → after Enter does nothing.
#[test]
fn a_focused_text_field_in_the_speed_panel_keeps_its_arrows() {
    use i_slint_backend_testing::ElementHandle as E;
    use slint::platform::Key;
    const NAMES: [&str; 6] = ["ANT", "BEE", "CAT", "DOG", "EEL", "FOX"];
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
    app.set_motion_ui(false); app.set_welcome_open(false); app.set_empty_state(false);
    app.set_count_all(6); app.set_cur_idx(1); app.set_scrub_fps(12.0);
    let weak = app.as_weak();
    app.on_navigate(move |d| { let a = weak.upgrade().unwrap(); a.set_cur_idx((a.get_cur_idx() + d).clamp(0, 5)); });
    let weak = app.as_weak();
    app.on_sel_jump(move |i| weak.upgrade().unwrap().set_cur_idx(i));
    app.on_set_fps_custom(|_| {});
    let on = || NAMES[app.get_cur_idx() as usize];
    app.set_loading_open(true);
    hover(&app, 600.0, 300.0);
    for (from, to) in [("BEE", "CAT"), ("CAT", "DOG")] {
        assert_eq!(on(), from);
        // The Custom cell is the control's first, at its left end.
        let custom = E::find_by_element_id(&app, "CustomSeg::ta").next().expect("the speed control");
        let (p, size) = (custom.absolute_position(), custom.size());
        click(&app, p.x + 12., p.y + size.height / 2., i_slint_core::items::PointerEventButton::Left);
        key(&app, Key::RightArrow); key(&app, Key::End); key(&app, Key::LeftArrow);
        assert_eq!(on(), from, "the field has the keyboard: its arrows are its own");
        key(&app, Key::Return);
        key(&app, Key::RightArrow);
        assert_eq!(on(), to, "Enter gives the keyboard back, and → browses");
    }
}

// Falsifiers: change only the Slint default, only the Rust default, or force a saved false to true.
#[test]
fn release_ui_wheel_default_preserves_saved_choices() {
    use crate::support::{build_settings, normalize_loaded_settings, Settings};
    assert!(Settings::default().wheel_nav);
    let app = boot();
    assert!(app.get_wheel_nav());
    for (json, want) in [
        ("{}", true),
        (r#"{"wheel_nav":false}"#, false),
        (r#"{"wheel_nav":true}"#, true),
    ] {
        let loaded = normalize_loaded_settings(serde_json::from_str::<Settings>(json).unwrap());
        assert_eq!(loaded.wheel_nav, want);
        let app = boot();
        crate::support::apply_input_settings(&app, &loaded);
        let saved = build_settings(
            &app,
            false,
            true,
            &Default::default(),
            "",
            "",
            &[],
            &[],
            "name.asc",
            &[],
            &[],
            &Default::default(),
            false,
            crate::support::INFO_VIEW_STANDARD,
        );
        let restored: Settings =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(
            restored.wheel_nav, want,
            "saving must preserve the explicit choice"
        );
    }
}

// Falsifier: leave the birth default off; a real stage wheel event zooms instead of browsing.
#[test]
fn release_ui_first_stage_wheel_browses_and_opt_out_still_zooms() {
    use std::{cell::Cell, rc::Rc};
    let app = boot_titlebar();
    app.set_motion_ui(false);
    app.set_empty_state(false);
    app.set_photo_ready(true);
    app.set_grid_open(false);
    app.set_film_visible(false);
    app.set_raw_open(false);
    app.set_info_open(false);
    app.set_count_all(5);
    app.set_cur_idx(2);
    let nav = Rc::new(Cell::new(0));
    let zoom = Rc::new(Cell::new(0));
    let n = nav.clone();
    app.on_navigate_step(move |_| n.set(n.get() + 1));
    let z = zoom.clone();
    app.on_zoom_at(move |_, _, _| z.set(z.get() + 1));
    hover(&app, 700., 400.);
    wheel(&app, 700., 400., -40.);
    assert_eq!((nav.get(), zoom.get()), (1, 0));
    // Slint maps physical Command to Control on Mac; this exercises the shared modifier arm.
    use slint::platform::{Key, WindowEvent};
    for is_mac in [false, true] {
        app.set_is_mac(is_mac);
        let before = (nav.get(), zoom.get());
        app.window().dispatch_event(WindowEvent::KeyPressed {
            text: Key::Control.into(),
        });
        wheel(&app, 700., 400., -40.);
        app.window().dispatch_event(WindowEvent::KeyReleased {
            text: Key::Control.into(),
        });
        assert_eq!((nav.get(), zoom.get()), (before.0, before.1 + 1));
    }
    wheel(&app, 700., 400., -40.);
    assert_eq!(nav.get(), 2, "releasing the modifier restores browsing");
    let before = zoom.get();
    app.set_wheel_nav(false);
    wheel(&app, 700., 400., -40.);
    assert_eq!((nav.get(), zoom.get()), (2, before + 1));
}

// Falsifier: keep JPG hardcoded, use the single-view cursor, or choose just one mixed half.
#[test]
fn release_ui_compare_source_caption_describes_both_halves() {
    use falcon_decode::{Shot, SrcKind};
    use std::{
        cell::{Cell, RefCell},
        sync::Mutex,
    };
    let app = boot_titlebar();
    app.set_motion_ui(false);
    app.set_empty_state(false);
    app.set_compare(true);
    app.set_cur_has_raw(false);
    app.set_cur_finished_format("PNG".into());
    let mut a = Shot {
        id: 0,
        name: "A".into(),
        has_raw: true,
        has_jpg: true,
        raw: Some("A.RAF".into()),
        jpg: Some("A.JPG".into()),
        kind: SrcKind::Heic,
        sniffed: Some(SrcKind::Heic),
        cloud_placeholder: false,
    };
    let mut b = a.clone();
    b.id = 1;
    b.name = "B".into();
    let update = |a: &Shot, b: &Shot, want: &str| {
        // Exercise the real publisher, including clamping the second displayed index.
        // Removing its source-label call (or describing only its first half) must fail here.
        let shots = [a.clone(), b.clone()];
        crate::comparison::step_compare_feed(
            &app, &crate::camera_view::CameraViews::default(),
            shots.len(),
            1,
            &shots,
            &Cell::new(true),
            &Cell::new(0),
            &Cell::new(usize::MAX),
            &RefCell::new(Default::default()),
            &RefCell::new(Default::default()),
            &RefCell::new(Default::default()),
            &Mutex::new(Default::default()),
            &RefCell::new(vec![0; 2]),
            &RefCell::new(vec![0; 2]),
            &Cell::new(Default::default()),
            &Cell::new(Default::default()), |_, _| None,
        );
        hover(&app, 700., 400.);
        assert_eq!(app.get_cmp_finished_format().as_str(), want);
        assert!(
            i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, want)
                .next()
                .is_some()
        );
    };
    update(&a, &b, "HEIC");
    b.kind = SrcKind::Png;
    update(&a, &b, "Images");
    a.has_jpg = false;
    update(&a, &b, "Images");
    b.has_jpg = false;
    update(&a, &b, "Preview");
}

// Falsifier: let the detached EXIF background swallow wheels, or block a small corner overlay.
#[test]
fn release_review_wheel_passes_small_photo_overlays() {
    use std::{cell::Cell, rc::Rc};
    let app = boot_titlebar();
    app.set_motion_ui(false);
    app.set_empty_state(false);
    app.set_photo_ready(true);
    app.window().set_size(slint::LogicalSize::new(1400., 950.));
    app.set_grid_open(false);
    app.set_film_visible(false);
    app.set_raw_open(true);
    app.set_info_open(true);
    app.set_count_all(6);
    app.set_cur_idx(2);
    let nav = Rc::new(Cell::new(0));
    let n = nav.clone();
    app.on_navigate_step(move |_| n.set(n.get() + 1));
    for id in ["MainWindow::rawswallow", "MainWindow::exifswallow"] {
        hover(&app, 700., 400.);
        let e = one(&app, id);
        let p = e.absolute_position();
        let before = nav.get();
        wheel(&app, p.x + 8., p.y + 8., -40.);
        assert_eq!(nav.get(), before + 1, "{id}");
    }
    app.set_float_exif(slint::ModelRc::new(slint::VecModel::from(vec![
        ui::FloatExifPanel {
            name: "fixture".into(),
            pinned: true,
            x: 300.,
            y: 200.,
            rows: Default::default(),
        },
    ])));
    hover(&app, 700., 400.);
    let e = one(&app, "FloatingExif::fxswallow");
    let p = e.absolute_position();
    let before = nav.get();
    wheel(&app, p.x + 8., p.y + 8., -40.);
    assert_eq!(nav.get(), before + 1);
}

// Falsifier: remove Review's local absorber, or block the whole stage while Review is open.
#[test]
fn release_review_wheel_stops_at_large_review_panel_only() {
    use std::{cell::Cell, rc::Rc};
    let app = boot_titlebar();
    app.set_motion_ui(false);
    app.set_empty_state(false);
    app.set_photo_ready(true);
    app.set_grid_open(false);
    app.set_film_visible(false);
    app.set_raw_open(false);
    app.set_info_open(false);
    app.set_count_all(120);
    app.set_cur_idx(2);
    app.set_sel_open(true);
    let nav = Rc::new(Cell::new(0));
    let zoom = Rc::new(Cell::new(0));
    let n = nav.clone();
    app.on_navigate_step(move |_| n.set(n.get() + 1));
    let z = zoom.clone();
    app.on_zoom_at(move |_, _, _| z.set(z.get() + 1));
    hover(&app, 700., 400.);
    for (x, y) in [(10., 100.), (30., 65.), (250., 400.)] {
        wheel(&app, x, y, -40.);
    }
    assert_eq!((nav.get(), zoom.get()), (0, 0));
    wheel(&app, 800., 400., -40.);
    assert_eq!(nav.get(), 1, "stage beside Review stays live");
    crate::review_rows_tests::show_whole_list(&app, sel_rows(60));
    hover(&app, 700., 400.);
    let e = one(&app, "MainWindow::selwrap / ReviewPanel::selflick");
    let p = e.absolute_position();
    let size = e.size();
    wheel(&app, p.x + size.width / 2., p.y + size.height / 2., -120.);
    assert!(app.get_sel_vp_y() < 0., "Review content still scrolls");
    assert_eq!((nav.get(), zoom.get()), (1, 0));
}

/// Grid review R1 (re-check): Compare with both halves free and "Never browse onto a blank photo"
/// on, A at the top of the folder and B far down. The grid asked for B's next two photos while
/// their rows were on screen, then scrolled away: retirement keeps 501 (B's next) but drops 502.
/// The first wheel step lands on 501; the SECOND needs 502, which nothing else would ever ask for
/// again. The held step asks for it, and the browse goes on.
/// FALSIFIER: return at the top of `comparison::ask_target_thumbnail` and the second step stays held.
#[test]
fn a_compare_browse_survives_two_steps_after_a_grid_scroll() {
    use crate::comparison::{step_compare_browse_advance_for_test as step_compare_browse_advance, NavKind, ThumbAsk};
    use crate::folder_grid::{drain_thumbs, feed_visible_thumb, step_retire_thumbs, thumb_keep_around};
    use crate::tick::{FastCache, ThumbDrop};
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    let app = boot();
    app.set_scrub_fps(30.0);
    app.set_zoom(1.0);
    app.set_zoom_always_sharp(false);
    app.set_scrub_wait_cache(true);
    app.set_compare(true);
    app.set_pin_a(false);
    app.set_pin_b(false);
    app.set_cmp_focus(0);
    let shots: Vec<falcon_decode::Shot> = (0..600)
        .map(|i| falcon_decode::Shot {
            id: i,
            name: format!("IMG_{i:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from("C:/f/a.jpg")),
            kind: falcon_decode::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let film = crate::Film::new();
    let rot = crate::RotState::new(true);
    let (tx, rx) = std::sync::mpsc::channel();
    let mut queue = crate::support::ThumbQueue::new(rx);
    let (res_tx, res_rx) = std::sync::mpsc::channel::<ThumbDrop>();
    let tg = Cell::new(0u64);
    let fastc = RefCell::new(FastCache::new());
    let ffail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
    // A's side is the focused half: the filmstrip and preview prefetch already cover it.
    for i in 1..=3 {
        film.thumbs.borrow_mut().insert(i, (slint::Image::from_rgba8(slint::SharedPixelBuffer::new(1, 1)), 0));
    }
    // Every request the workers take now lands (the drain the tick runs).
    let land = |queue: &mut crate::support::ThumbQueue| {
        while let Some(r) = queue.try_take() {
            res_tx.send((r.idx, r.gen, vec![255; 4].into(), 1, 1, 0, 0, 0)).unwrap();
        }
        drain_thumbs(&res_rx, &film, &rot, &tg, 0, 0, 0, 0, crate::THUMB_CACHE_MAX);
    };
    let keep = |a: usize, b: usize| thumb_keep_around(a, Some((a, b)));

    film.pinned.borrow_mut().extend(495..510); // the grid dock shows B's rows
    {
        let mut tp = film.pending.borrow_mut();
        for i in [501, 502] {
            feed_visible_thumb(&tx, &mut tp, i, 0, 0, crate::GRID_FEED_PENDING_MAX);
        }
    }
    step_retire_thumbs(&tx, &film, (0, 5), &keep(0, 500), 0, &tg);
    film.pinned.borrow_mut().clear(); // the dock scrolls away before either decode starts
    assert_eq!(step_retire_thumbs(&tx, &film, (0, 5), &keep(0, 500), 0, &tg), 1, "502 retires; 501 is kept");
    land(&mut queue);

    let compare = Cell::new(true);
    let a_idx = Cell::new(0usize);
    let b_idx = Cell::new(500usize);
    let cur = RefCell::new(0usize);
    let ff = Cell::new(false);
    let nkind = Cell::new(NavKind::Absolute);
    let notch = || {
        let now = Instant::now();
        let accum = Cell::new(1i32);
        let wheel_at = RefCell::new(now);
        let wheel_adv = RefCell::new(now - Duration::from_millis(100));
        let last_motion = RefCell::new(now);
        step_compare_browse_advance(
            &app, now, shots.len(), 0, &compare, &accum, &wheel_at, &wheel_adv, &last_motion,
            &a_idx, &b_idx, &cur, &ff, &nkind, &shots, &film.thumbs, &fastc, &film.failed, &ffail, &film.cloud_skipped,
            crate::support::EfficiencyLimits::RELEASED,
            Some(ThumbAsk { tx: &tx, film: &film, rot: &rot }),
        );
        (a_idx.get(), b_idx.get())
    };
    assert_eq!(notch(), (1, 501), "the first step lands on B's kept next photo");
    assert_eq!(notch(), (1, 501), "the second step waits: 502 was retired");
    assert!(film.pending.borrow().contains(&502), "the held step asked for 502 again");
    assert_eq!(step_retire_thumbs(&tx, &film, (0, 5), &keep(1, 501), 0, &tg), 0, "and it is protected now");
    land(&mut queue);
    assert_eq!(notch(), (2, 502), "its thumbnail lands and the browse goes on");
    app.set_compare(false);
}

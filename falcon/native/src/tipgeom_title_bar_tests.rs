// The tipgeom rig's rows for one surface. The title bar: tooltips, HUD cluster, path pill, count and section chips,
// native controls, Mac toolbar, caption buttons, cache meter. A child of `tipgeom_tests.rs`, which holds `boot()`, the
// fixtures and the helpers more than one surface shares. The one import is `use super::*;`: an explicit `use
// crate::test_rig::...` would swap the parent's `click`, `frame` and `wheel` for test_rig's different functions of the
// same names.
use super::*;

/// The five wired left-cluster buttons: 44px cells from window x = 0 (title-bar
/// geometry contract, v0.7.2) → true centres 22 / 66 / 110 / 154 / 198.
#[test]
fn tip_cx_matches_button_centres() {
    let app = boot();
    // The folder icon's tip names what it opens, the Folders panel (30 November 2026).
    // v0.8.130 (W2-5): the panel is called "Review" now — the title-bar tip is one of its six
    // renamed strings, and this row is the one that reads the live value back off the chrome.
    // v0.8.154 (A1, owner ruling Q2): the fifth tip is STATE-DERIVED now — a disabled title-bar
    // button says WHY. `boot()` gives the rig an empty folder, so `count-all == 0` and Compare is
    // disabled for the reason the ruling names. The enabled spelling is asserted below, under the
    // pointer, so both arms of the ternary are covered rather than whichever one the rig happens
    // to boot into.
    let labels = ["Settings", "Browse speed", "Folders panel", "Review", "Compare A/B — needs 2 photos"];
    for (i, label) in labels.iter().enumerate() {
        // v0.8.180: the row carries a 2px lead-in (the uniform-4px edge gap) and the cells are
        // 40px wide (the true-square wash ruling), so centres sit at 2 + 40i + 20. A side profit
        // for this test's ORIGINAL purpose (the v0.8.45 double-count guard): button 0 used to sit
        // at x=0, where a re-introduced double-count is invisible (2·0 = 0) — now every button,
        // the first included, would drift the assert.
        let centre = 2.0 + 40.0 * i as f32 + 20.0;
        hover(&app, centre, 22.0);
        let tip = app.global::<ui::Tip>();
        assert_eq!(
            tip.get_text(),
            *label,
            "hover at x={centre} must report the '{label}' tip (hit-order regression?)"
        );
        let cx = tip.get_cx();
        assert!(
            (cx - centre).abs() < 0.5,
            "'{label}': reported cx {cx} != true window centre {centre} (drift {})",
            cx - centre
        );
    }
    // ── v0.8.154 (A1): THE DYNAMIC TIP RE-PUBLISHES UNDER A STATIONARY POINTER ────────────────
    // The pointer is still on Compare from the loop above. Giving the folder two shots enables the
    // button WITHOUT any pointer movement, so the only thing that can refresh the shared channel is
    // IconBtn's `changed tip` handler.
    //
    // FALSIFIER (L28), naming the exact asserts: delete `changed tip` from IconBtn (controls.slint)
    // and the first assert below reddens — the channel still reads "Compare A/B — needs 2 photos",
    // i.e. the reader is told a photo count that is no longer true. The second assert then reddens
    // too, because the unhover branch's ownership guard (`Tip.text == root.tip`) can no longer
    // match the stale string and the tooltip STRANDS on screen with no host under the pointer.
    app.set_count_all(2);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert_eq!(
        app.global::<ui::Tip>().get_text(),
        "Compare A/B",
        "an enabling state change must re-publish the hovered button's tip in place"
    );
    // Leaving the bar clears the latch (the unhover branch owns its own tip only).
    hover(&app, 600.0, 400.0);
    assert_eq!(app.global::<ui::Tip>().get_text(), "", "tip latch clears on unhover");
}

/// v0.8.192 (OWNER ORDER): the title-bar path pill is CLICK-TO-COPY again — and it is
/// no longer a grid trigger at all. From v0.8.50 (option (b)) its LEFT click toggled
/// `grid-open` while the copy hid behind a right-click "Copy path" menu; v0.8.52 then
/// put the grid SectionChip beside it and the edge pill already existed, so the pill's
/// click was a THIRD route to the same dock. The menu is retired with its state, so a
/// right-click is now inert on this surface. Every click dispatches `copy-path` — the
/// UNCHANGED Rust handler — which is counted here rather than assumed, because the rig
/// has no clipboard and no toast to read.
///
/// The group centres in hudclip's span (x 286, width 1200−286−180=734 → centre 653) —
/// the HorizontalLayout centres its content, and with count-all 0 the pill and Back and
/// Forward before it (52 px and the 8 px gap, 2 December 2026) are that content's only
/// mounted children, so the pill's middle stands 30 px right of 653, at 683. A hit here also pins that no later-declared surface
/// occludes the pill (the title-bar drag TA is EARLIER, so the pill wins by declaration
/// order — this is the regression tripwire).
///
/// FALSIFIER (L28): restore `root.grid-open = !root.grid-open` in `pathta.clicked` and
/// the grid assertions fail; drop `root.copy-path()` from it and the counter assertions
/// fail; re-add a right-button `pointer-event` handler that dispatches and the
/// right-click row fails.
#[test]
fn path_pill_click_copies_the_path_and_never_touches_the_grid() {
    let app = boot();
    let copies = std::rc::Rc::new(std::cell::Cell::new(0u32));
    {
        let c = copies.clone();
        app.on_copy_path(move || c.set(c.get() + 1));
    }
    app.set_path_text("C:\\shoot".into());
    hover(&app, 683.0, 22.0);
    assert!(!app.get_grid_open(), "grid starts closed");
    click(&app, 683.0, 22.0, i_slint_core::items::PointerEventButton::Left);
    assert_eq!(copies.get(), 1, "path-pill click must dispatch copy-path");
    assert!(!app.get_grid_open(), "…and must NOT open the grid dock (v0.8.192: not a grid trigger)");
    click(&app, 683.0, 22.0, i_slint_core::items::PointerEventButton::Left);
    assert_eq!(copies.get(), 2, "it copies every time — there is no toggle state here");
    assert!(!app.get_grid_open(), "still closed after the second click");
    click(&app, 683.0, 22.0, i_slint_core::items::PointerEventButton::Right);
    assert_eq!(copies.get(), 2, "a RIGHT click does nothing at all now — the menu is retired");
    assert!(!app.get_grid_open(), "…and it certainly does not toggle the grid");
}

/// v0.8.58 (owner, the residual flicker): every title-bar cluster member's FRAME must be
/// shot-invariant. The v0.8.57 pill tiers fixed the pill, but the POSITION CHIP still hugged
/// its live "N/total" text — Inter's digits are proportional (no tabular-numerals API in
/// Slint 1.17), so 7809→7810 ('9'→'1') changed the chip width sub-px and the whole centred
/// cluster re-flowed every shot. Chips now size to folder-derived templates. This test
/// drives the REAL glyph swaps the permuted-digit v0.8.57 test could not see: 9→10 (numerator
/// gains a digit — still inside the folder-sized frame), 29→30 (same length, different glyph
/// widths), a same-digit-count cull, then the folder-swap re-size (65 → 6500 totals). The
/// path stays constant here — the pill has its own tier test; this one pins the CHIPS.
#[test]
fn hud_cluster_frames_shot_invariant() {
    let app = boot();
    app.set_motion_ui(false);
    app.set_count_all(65);
    app.set_count_picks(2);
    app.set_count_rejects(5);
    app.set_path_text("D:\\…\\2026Shoot\\101CANON\\HWU_7809.CR3".into());
    app.set_hud_pos("9/65".into());
    app.set_hud_pos_widest_a("00/65".into());
    app.set_hud_pos_widest_b("88/65".into());
    hover(&app, 600.0, 300.0);
    let frames = |app: &ui::MainWindow| -> Vec<(f32, f32)> {
        let mut v: Vec<(f32, f32)> =
            i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "HudChip")
                .chain(i_slint_backend_testing::ElementHandle::find_by_element_type_name(
                    app,
                    "SectionChip",
                ))
                .map(|c| (c.absolute_position().x, c.size().width))
                .collect();
        assert_eq!(v.len(), 6, "3 HudChips + 3 SectionChips (filmstrip, grid, Library) mounted");
        v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        v
    };
    let s1 = frames(&app);
    // 9 → 10: the numerator gains a DIGIT — the folder-sized frame must absorb it
    app.set_hud_pos("10/65".into());
    hover(&app, 600.0, 300.0);
    assert_eq!(frames(&app), s1, "9→10 must not move a single frame");
    // 29 → 30: same length, different glyph widths (the proportional-digit flicker case)
    app.set_hud_pos("29/65".into());
    hover(&app, 600.0, 300.0);
    assert_eq!(frames(&app), s1, "…→29 must not move a single frame");
    app.set_hud_pos("30/65".into());
    hover(&app, 600.0, 300.0);
    assert_eq!(frames(&app), s1, "29→30 must not move a single frame");
    // a cull inside the same digit count: the picks chip's quantized frame holds
    app.set_count_picks(3);
    hover(&app, 600.0, 300.0);
    assert_eq!(frames(&app), s1, "a 2→3 pick must not move a single frame");
    // folder swap: a 6500-total folder re-sizes the position chip (allowed — count-key edge)
    app.set_count_all(6500);
    app.set_hud_pos("29/6500".into());
    app.set_hud_pos_widest_a("0000/6500".into());
    app.set_hud_pos_widest_b("8888/6500".into());
    hover(&app, 600.0, 300.0);
    let s2 = frames(&app);
    assert!(
        s2.iter().map(|f| f.1).sum::<f32>() > s1.iter().map(|f| f.1).sum::<f32>(),
        "the folder swap grows the position chip's frame (re-size happens on the swap edge only)"
    );
}

/// v0.8.57 (owner): the path pill's width QUANTIZES to 72px tiers so the title-bar chips
/// around it stay perfectly still during fast browsing (the path names the CURRENT photo,
/// so an exact-width pill re-measured per shot jittered the whole cluster). Pinned through
/// the neighbors themselves: the position chip's x — the thing that visibly flickered —
/// must not move across same-pattern filenames (± a character), must step by a whole tier
/// (the centred layout shifts right-side chips by step/2) for a much longer path, and must
/// stop moving entirely once the pill clamps at the unchanged cap.
#[test]
#[expect(clippy::manual_range_contains, reason = "the float bounds stay written as comparisons, each edge and NaN as written")]
fn path_pill_width_quantizes_to_tiers() {
    let app = boot();
    // Wide enough that a one-character step stays below the cap (Back and Forward's 60 px are taken from it).
    app.window().set_size(slint::LogicalSize::new(1300.0, 800.0));
    app.set_count_all(18);
    app.set_hud_pos("1/18".into());
    let hud_x = |app: &ui::MainWindow| -> f32 {
        // the leftmost HudChip = the position chip, the pill's right-hand neighbor
        let mut xs: Vec<f32> =
            i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "HudChip")
                .map(|c| c.absolute_position().x)
                .collect();
        assert_eq!(xs.len(), 3, "position + picks + rejects chips mounted");
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        xs[0]
    };
    // Same-pattern browsing pair, font-proof by construction: PERMUTED digits render at an
    // IDENTICAL total advance width in any font, so this pins "consistent naming = zero
    // neighbor movement" without baking Inter's per-digit metrics into the test.
    app.set_path_text("D:\\…\\2026Shoot\\101CANON\\HWU_0102.CR3".into());
    hover(&app, 600.0, 300.0);
    let x1 = hud_x(&app);
    app.set_path_text("D:\\…\\2026Shoot\\101CANON\\HWU_0201.CR3".into());
    hover(&app, 600.0, 300.0);
    assert_eq!(hud_x(&app), x1, "same-pattern filenames must not move the neighbors");
    // ± a character: EITHER in-tier (no movement) OR a whole-tier step — never a raw few-px
    // drift (the flicker). Which side of a boundary a given string lands on is font metrics,
    // so the assertion pins the LADDER (Δwidth ∈ {0, 72, 144…}), not the metrics.
    app.set_path_text("D:\\…\\2026Shoot\\101CANON\\HWU_01021.CR3".into());
    hover(&app, 600.0, 300.0);
    let dw1 = (hud_x(&app) - x1) * 2.0; // centred layout: right-side chips move by Δwidth / 2
    let rem1 = dw1.abs() % 72.0;
    assert!(
        rem1 < 0.51 || rem1 > 71.49,
        "± a character: Δwidth must be a whole tier multiple incl. zero (Δw {dw1}, rem {rem1})"
    );
    // the clamp first (it also anchors the step assertion below): two different giant
    // paths land on the SAME capped width — the cap (hudclip − 280) is deliberately NOT
    // a ladder rung, so cap-hits are a legal ladder outcome the step check must accept.
    app.set_path_text(format!("D:\\{}", "x".repeat(300)).as_str().into());
    hover(&app, 600.0, 300.0);
    let x_cap = hud_x(&app);
    app.set_path_text(format!("D:\\{}", "y".repeat(400)).as_str().into());
    hover(&app, 600.0, 300.0);
    assert_eq!(hud_x(&app), x_cap, "over-cap paths clamp to the same max width (ellipsis inside)");
    // a much longer path: strictly up, landing ON a ladder rung or AT the cap — never a
    // raw text-width drift (metrics-proof: which of the two it is depends on the font).
    app.set_path_text("D:\\…\\2026Shoot\\101CANON\\HWU_0102_much_longer_export_name.CR3".into());
    hover(&app, 600.0, 300.0);
    let x2 = hud_x(&app);
    assert!(x2 > x1, "a much longer path steps up the ladder");
    let dw = (x2 - x1) * 2.0;
    let rem = dw % 72.0;
    assert!(
        rem < 0.51 || rem > 71.49 || (x2 - x_cap).abs() < 0.01,
        "the width change must be a whole tier multiple or the cap (Δw {dw}, rem {rem})"
    );
}

/// v0.8.53 (hotfix, audit ORANGE): a SectionChip's tip is DYNAMIC ("Hide…" ⇄ "Show…" flips
/// with the click), so the constant-tip unhover guard alone could never reclaim the pre-flip
/// string — a stale, now-WRONG tooltip lingered after click-then-leave. The chip now clears
/// the latch at click time (while the ownership compare still matches). This drives the exact
/// repro: hover the filmstrip chip (tip latches), click (state + binding flip), move away —
/// the latch must be empty, not the pre-flip string.
#[test]
fn section_chip_click_clears_dynamic_tip_latch() {
    let app = boot();
    app.set_count_all(18); // the section chips mount with a folder open
    app.set_path_text("C:\\shoot".into());
    hover(&app, 600.0, 300.0); // force a layout pass so the chips solve
    let mut chips: Vec<(f32, f32)> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "SectionChip")
            .map(|c| {
                let p = c.absolute_position();
                let s = c.size();
                (p.x + s.width / 2.0, p.y + s.height / 2.0)
            })
            .collect();
    assert_eq!(chips.len(), 3, "the three section buttons (filmstrip, grid, Library) mount beside the path");
    chips.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap()); // leftmost = the filmstrip chip
    let (cx, cy) = chips[0];
    hover(&app, cx, cy);
    assert_eq!(
        app.global::<ui::Tip>().get_text(),
        "Hide filmstrip",
        "the filmstrip chip's tip latches on hover"
    );
    click(&app, cx, cy, i_slint_core::items::PointerEventButton::Left);
    assert!(!app.get_film_visible(), "the click toggles the section");
    hover(&app, 600.0, 400.0); // leave the chip
    assert_eq!(
        app.global::<ui::Tip>().get_text(),
        "",
        "the dynamic-tip latch must clear on the flip (stale-tooltip ORANGE)"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// v0.8.88 (L22): stranded-tooltip cleanup on the HUD tier-gate UNMOUNT seams. When
// the title-bar band narrows past a tier threshold the gated subtree unmounts; a
// TouchArea destroyed mid-hover never fires `changed has-hover`, so the shared Tip
// channel would strand the stale string until the next Tip host hovers. Each mount
// gate's `changed` observer now clears the channel on its hide edge, ownership-
// guarded. Band = W − 466 on the Windows rig defaults (parent.width − 286 − 180 —
// the same 734 span pinned at W=1200 by tip_cx_matches_bell_centre / the pill test),
// so in legacy blur, with a path of no tiers, the seams sit at W = 956 (the numbers, band ≥490),
// 716 (the pill, ≥250), 648 (ctrl/T3, ≥182): `hud_four_tier_flip_points` pins them.
// The contract per the spec: set Tip.text on the global, flip the band width, assert
// the observer clears it on the hide edge (and a foreign tip survives — no over-clear).
// ─────────────────────────────────────────────────────────────────────────────

/// The pill's seam (band ≥250): the path pill's pill-tip strands when the pill unmounts. Narrowing
/// 720→700 crosses ONLY the pill seam (the numbers left at 956, the view buttons stay to 648), so a
/// cleared channel with the three view buttons still present proves the pill observer did it.
#[test]
fn pill_unmount_clears_stranded_tip() {
    let app = boot();
    app.set_count_all(18);
    app.set_hud_pos("9/18".into());
    app.set_path_text("C:\\shoot".into());
    let sections = |a: &ui::MainWindow| {
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(a, "SectionChip").count()
    };
    // band 254: the pill and the view buttons mount (the numbers have left)
    app.window().set_size(slint::LogicalSize::new(720.0, 800.0));
    hover(&app, 600.0, 300.0);
    assert_eq!(sections(&app), 3, "band 254: the three view buttons mount");
    // strand the pill's tooltip on the shared channel (the hover-latched state a
    // width-driven unmount cannot clear itself).
    // v0.8.117: latched by a REAL hover over the pill rather than a hand-written literal. The tip is
    // COMPOSED now (the full path, then the action label), and a literal copy here would be exactly
    // the drift the L22 guard was rewritten to make impossible — it compares against hudclip's
    // `path-tip` expression, which is also what the pill publishes.
    hover_pill(&app);
    assert_eq!(
        app.global::<ui::Tip>().get_text(),
        "C:\\shoot\nCopy path",
        "the pill latches its own composed tip on hover"
    );
    // narrow past the pill's seam only (band 234: pill-show false, ctrl-show still true)
    app.window().set_size(slint::LogicalSize::new(700.0, 800.0));
    hover(&app, 100.0, 300.0);
    assert_eq!(sections(&app), 3, "band 234 keeps the view buttons — only the pill seam was crossed");
    assert_eq!(
        app.global::<ui::Tip>().get_text(),
        "",
        "the pill unmount must clear its stranded tip (L22)"
    );
    // ownership guard: a FOREIGN tip on the channel survives the same seam (no over-clear)
    app.window().set_size(slint::LogicalSize::new(720.0, 800.0));
    hover(&app, 600.0, 300.0);
    app.global::<ui::Tip>().set_text("Settings".into());
    app.window().set_size(slint::LogicalSize::new(700.0, 800.0));
    hover(&app, 100.0, 300.0);
    assert_eq!(
        app.global::<ui::Tip>().get_text(),
        "Settings",
        "the pill observer must NOT clear a tip it doesn't own"
    );
}

/// v0.8.118 (V1) — A DYNAMIC TIP MUST RE-PUBLISH ON THE FLIP.
///
/// v0.8.117 composed the pill's tip from live state (the full path, then the action label), which
/// re-opened the v0.8.53 stale/stranded class BOTH L22 guards exist for: each compares `Tip.text`
/// against the CURRENT value of that expression, and nothing re-published the channel when the
/// expression changed. `path-text` is rewritten on EVERY shot change, so a browse step with the
/// pointer resting on the pill (a) left the rendered tooltip naming the PREVIOUS photo — the one
/// thing the rider was added to make readable — and (b) STRANDED it: the unhover branch and the
/// unmount clear both stopped matching, and `tiplayer` shows on `Tip.text != \"\"` alone. Reachable
/// in one keystroke: `pathta` is a hover-only TouchArea, so hovering never moves focus off `keys`
/// and Left/Right still step the shot.
///
/// The v0.8.117 rig row could not observe it — it latches and clears without ever changing
/// `path-text` in between, the F8 blind-spot shape one level up — so this row changes it.
///
/// FALSIFIER (L28): delete the `changed pill-tip` observer and the REFRESH assertion fails on the
/// stale string, and the CLEAR assertion after it fails too (the unhover branch no longer owns what
/// it published) — the two halves of the defect, in order. Drop the `pathta.has-hover` guard and the
/// last block fails: a cold pill would seize a channel another host owns on every shot change.
#[test]
fn pill_tip_refreshes_on_a_shot_change_mid_hover() {
    let app = boot();
    app.set_count_all(18);
    app.set_hud_pos("9/18".into());
    app.set_path_text("C:\\shoot\\IMG_0001.CR3".into());
    app.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
    hover(&app, 600.0, 300.0);
    let tip = || app.global::<ui::Tip>().get_text().to_string();

    hover_pill(&app);
    assert_eq!(
        tip(),
        "C:\\shoot\\IMG_0001.CR3\nCopy path",
        "the pill latches its own composed tip on hover"
    );
    // THE STEP: the shot changes under a RESTING pointer. There is no mouse event to carry it —
    // `path_text` is rewritten from the tick — so only a property observer can.
    app.set_path_text("C:\\shoot\\IMG_0002.CR3".into());
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert_eq!(
        tip(),
        "C:\\shoot\\IMG_0002.CR3\nCopy path",
        "the visible tooltip must name the shot the user is on NOW, not the one it was on"
    );
    // …and ownership came back with it, so the unhover branch can still reclaim its own tip.
    hover(&app, 600.0, 400.0);
    assert_eq!(tip(), "", "the unhover branch owns the channel again and clears it (L22)");
    // OWNERSHIP: a cold pill never seizes a channel another host owns, however often the shot
    // changes underneath it — the reason this is a guarded re-publish and not an unconditional one.
    app.global::<ui::Tip>().set_text("Settings".into());
    app.set_path_text("C:\\shoot\\IMG_0003.CR3".into());
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert_eq!(tip(), "Settings", "a foreign tip survives every shot change while the pill is cold");
}

/// The numbers' seam (band ≥490 with a path of no tiers): the three count chips share the HudChip tip
/// observer and unmount together. Narrowing W=960 (band 494: the pill and the chips mounted) to W=950
/// (band 484) crosses ONLY the chips seam (the pill stays); each of the three tip strings must clear
/// and a foreign tip must survive.
///
/// FALSIFIER (L28) — v0.8.132 (J16 (b)): RENAME one of the chips' `tip:` values in
/// main_window.slint WITHOUT updating the `changed chips-show` guard's literal list, and this row
/// reddens. That is the whole reason it was rewritten: the version of this test that spelled the
/// three strings out by hand asserted only that the guard clears the strings the guard already
/// knows about, so it stayed green through exactly that rename for seven versions (v0.8.119 Y53 →
/// v0.8.130). Break the guard instead — drop one literal from line ~4098 — and it reddens too.
#[test]
fn count_chips_unmount_clears_stranded_tip() {
    let app = boot();
    app.set_count_all(18);
    app.set_hud_pos("9/18".into());
    app.set_path_text("C:\\shoot".into());
    let huds = |a: &ui::MainWindow| {
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(a, "HudChip").count()
    };
    // v0.8.132 (J16 (b)) — LIVE CAPTURE, NOT LITERALS.
    //
    // This row used to spell the three chip tips out by hand, and v0.8.130 caught it holding the
    // bare "Picks"/"Rejects" of before v0.8.119 (Y53), which had renamed them to name the click.
    // The row still passed the whole time: it was asserting that the guard clears strings the guard
    // itself was written against, so a mid-hover unmount had quietly stopped clearing either of the
    // real ones for seven versions. Re-syncing the literals fixed that instance and left the CLASS
    // open. So the strings come off the running chips now: hover each real HudChip, read whatever
    // it publishes, hover away, push THAT back, and cross the seam. A rename can no longer walk
    // past this row, because the row no longer knows what the names are.
    app.window().set_size(slint::LogicalSize::new(960.0, 800.0));
    hover(&app, 100.0, 300.0);
    assert_eq!(huds(&app), 3, "band 494: the three count chips mount");
    let centres: Vec<(f32, f32)> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "HudChip")
            .map(|c| {
                (
                    c.absolute_position().x + c.size().width / 2.0,
                    c.absolute_position().y + c.size().height / 2.0,
                )
            })
            .collect();
    assert_eq!(centres.len(), 3, "three chips to capture from");
    let mut captured: Vec<String> = Vec::new();
    for (cx, cy) in &centres {
        hover(&app, *cx, *cy);
        let t = app.global::<ui::Tip>().get_text().to_string();
        assert!(!t.is_empty(), "a count chip must publish a tip on hover (none at {cx},{cy})");
        captured.push(t);
        hover(&app, 100.0, 300.0); // leave, so the latch is cold before the next capture
    }
    captured.sort();
    captured.dedup();
    assert_eq!(captured.len(), 3, "three chips, three DISTINCT sentences: {captured:?}");
    for tip in &captured {
        let tip = tip.as_str();
        // above the numbers' seam (band 494): the three count chips mount
        app.window().set_size(slint::LogicalSize::new(960.0, 800.0));
        hover(&app, 100.0, 300.0);
        assert_eq!(huds(&app), 3, "band 494: the three count chips mount");
        app.global::<ui::Tip>().set_text(tip.into());
        // narrow past the numbers' seam (band 484: chips-show false, pill-show still true)
        app.window().set_size(slint::LogicalSize::new(950.0, 800.0));
        hover(&app, 100.0, 300.0);
        assert_eq!(huds(&app), 0, "band 484: the count chips unmount");
        assert_eq!(
            app.global::<ui::Tip>().get_text(),
            "",
            "'{tip}' must clear when the count chips unmount (L22)"
        );
    }
    // ownership guard: a foreign tip survives the numbers' seam
    app.window().set_size(slint::LogicalSize::new(960.0, 800.0));
    hover(&app, 100.0, 300.0);
    app.global::<ui::Tip>().set_text("Settings".into());
    app.window().set_size(slint::LogicalSize::new(950.0, 800.0));
    hover(&app, 100.0, 300.0);
    assert_eq!(
        app.global::<ui::Tip>().get_text(),
        "Settings",
        "the chips observer must NOT clear a foreign tip"
    );
}

/// T3 (ctrl, ≥122 since the Library button joined filmstrip and grid: 34 + 8 + 34 + 8 + 38; ≥76 with the two alone):
/// the three SectionChips share the ctrl-show gate; its observer (which already
/// resets the cache-meter hover) now also clears a stranded SectionChip tip — all four dynamic
/// states enumerated. Crossing this seam needs W < 588 (band < 122); the testing backend honors
/// set_size below the component's 560px min-width (a real-WM constraint only), so W=500 → band 34
/// and the section chips actually unmount (self-checked below).
#[test]
fn section_chips_unmount_clears_stranded_tip() {
    let app = boot();
    app.set_count_all(18);
    app.set_path_text("C:\\shoot".into());
    let secs = |a: &ui::MainWindow| {
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(a, "SectionChip").count()
    };
    for tip in ["Hide filmstrip", "Show filmstrip", "Hide photo grid", "Show photo grid"] {
        // above the T3 seam (band 334): the three section chips mount
        app.window().set_size(slint::LogicalSize::new(800.0, 800.0));
        hover(&app, 100.0, 300.0);
        assert_eq!(secs(&app), 3, "band 334: the three section chips mount");
        app.global::<ui::Tip>().set_text(tip.into());
        // narrow past the T3 seam (band 34: ctrl-show false — below 560, honored by the rig)
        app.window().set_size(slint::LogicalSize::new(500.0, 800.0));
        hover(&app, 100.0, 300.0);
        assert_eq!(secs(&app), 0, "band 34: the section chips unmount (the T3 seam flipped)");
        assert_eq!(
            app.global::<ui::Tip>().get_text(),
            "",
            "'{tip}' must clear when the section chips unmount (L22)"
        );
    }
    // ownership guard: a foreign tip survives the T3 seam
    app.window().set_size(slint::LogicalSize::new(800.0, 800.0));
    hover(&app, 100.0, 300.0);
    app.global::<ui::Tip>().set_text("Settings".into());
    app.window().set_size(slint::LogicalSize::new(500.0, 800.0));
    hover(&app, 100.0, 300.0);
    assert_eq!(
        app.global::<ui::Tip>().get_text(),
        "Settings",
        "the ctrl observer must NOT clear a foreign tip"
    );
}

/// The bell (Fix 3) sits in the right cluster, flush to the right edge. v0.8.180: the
/// bell is a bar-wash button and narrowed 44→40 with the true-square ruling (the caption
/// trio behind it stays 44 — Windows convention), so the cluster is 40 + 3×44 = 172 and
/// the bell's centre is width − 172 + 20 = width − 152. Regression-pins the right-edge
/// host AND the 3px clamp maths of the tiplayer (cx − w/2 vs width − w − 3).
#[test]
fn tip_cx_matches_bell_centre() {
    let app = boot();
    let centre = 1200.0 - (40.0 + 3.0 * 44.0) + 20.0; // first right-cluster cell = the bell (40px)
    hover(&app, centre, 22.0);
    let tip = app.global::<ui::Tip>();
    assert_eq!(tip.get_text(), "Notifications", "the bell reports its tip");
    let cx = tip.get_cx();
    assert!(
        (cx - centre).abs() < 0.5,
        "bell: reported cx {cx} != true centre {centre} (drift {})",
        cx - centre
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// v0.9.11 (native traffic lights): the macOS title-bar arm, measured on the rig.
// native-window-controls + titlebar-leading-inset default to the WINDOWS values
// (false / 0px) — every other test in this file runs the bar at those defaults,
// so the existing suite (button centres at 44·i+22, the bell at width−4·44+22,
// the HUD frames, the path-pill tiers) IS the Windows byte-identity pin. This
// test flips the two properties to the macOS boot values (main.rs) and asserts
// the three .slint effects: the left cluster shifts right by the inset, the
// inset zone itself hosts NO Falcon hover target (the native lights above must
// win it), and the custom min/max/close cluster unmounts (the bell becomes the
// LAST right-cluster cell).
// v0.9.59 (S3): the 80px pinned here is now ALSO the clamp the AppKit-side
// traffic-light shift reads (support::traffic_light_dx, fed the live
// titlebar-leading-inset property by both center_traffic_lights call sites) —
// the lights are placed so that cluster-right + 8px stays inside this inset.
// The round moved the AppKit x positions only, so the Slint pin is unchanged;
// if a later round grows the inset, BOTH this pin and the clamp move with it
// automatically because they read the one property.
// ─────────────────────────────────────────────────────────────────────────────
#[test]
fn native_window_controls_shift_cluster_and_inert_inset() {
    let app = boot();
    app.set_native_window_controls(true);
    app.set_titlebar_leading_inset(80.0);
    // Left cluster: the Settings cell now spans 80..124 — centre 102.
    hover(&app, 102.0, 22.0);
    let tip = app.global::<ui::Tip>();
    assert_eq!(tip.get_text(), "Settings", "left cluster shifts right by the 80px inset");
    assert!((tip.get_cx() - 102.0).abs() < 0.5, "cx {} != shifted centre 102", tip.get_cx());
    // The inset (traffic-light) zone is inert chrome: no tip may latch there.
    hover(&app, 600.0, 400.0); // clear the latch off-bar first
    hover(&app, 40.0, 22.0);
    assert_eq!(tip.get_text(), "", "no Falcon hover target under the lights");
    // Right cluster: min/max/close are unmounted — the bell is the last cell, and v1.0 MERGE
    // (F1-1's own arithmetic) it is a 40 px one: trunk's v0.8.180 ruling narrowed every
    // bar-wash button. The hover below is comfortably inside either, which is exactly why the
    // EDGE row beside this one exists.
    hover(&app, 1200.0 - 22.0, 22.0);
    assert_eq!(tip.get_text(), "Notifications", "bell sits flush right once min/max/close unmount");
    // Flip back to the Windows values: the original geometry returns LIVE (belt-and-
    // braces beyond the boot defaults the rest of the suite pins).
    app.set_native_window_controls(false);
    app.set_titlebar_leading_inset(0.0);
    hover(&app, 22.0, 22.0);
    assert_eq!(tip.get_text(), "Settings", "Windows geometry restored at the defaults");
}

// ─────────────────────────────────────────────────────────────────────────────
// v0.9.59 (OWNER RULINGS 08-02 / C3): the two title-bar COMPOSITION rulings.
// S4a — the title/path HUD group centres on the WINDOW, not on the free band
// (findings §C-2: band-centring put it W/2 + 159px right of centre on macOS).
// S4b — the cache meter moves to the RIGHT group, immediately left of the bell,
// "so the left-right side is slightly more balanced"; Windows keeps both as is.
// Both are rig-measurable; the VISUAL result is tester-round-5 proof.
// ─────────────────────────────────────────────────────────────────────────────

/// Boot a bar with a full HUD cluster mounted (T1: chips + pill + meter) at `w` logical px.
fn hud_app(w: f32, mac: bool) -> ui::MainWindow {
    let app = boot();
    app.set_motion_ui(false);
    app.set_native_window_controls(mac);
    app.set_titlebar_leading_inset(if mac { 80.0 } else { 0.0 });
    app.set_count_all(65);
    app.set_count_picks(2);
    app.set_count_rejects(5);
    app.set_path_text("D:\\…\\2026Shoot\\101CANON\\HWU_7809.CR3".into());
    app.set_hud_pos("9/65".into());
    app.set_hud_pos_widest_a("00/65".into());
    app.set_hud_pos_widest_b("88/65".into());
    app.set_cache_meter_show(true);
    app.set_cache_len_before(0.5);
    app.set_cache_len_after(0.5);
    app.set_cache_frac_before(0.8);
    app.set_cache_frac_after(0.4);
    app.window().set_size(slint::LogicalSize::new(w, 800.0));
    hover(&app, w / 2.0, 300.0); // settle the layout the way the other bar tests do
    app
}

/// The HUD group's measured (left, width) in WINDOW space, from the row element itself.
fn hud_row(app: &ui::MainWindow) -> (f32, f32) {
    let e = i_slint_backend_testing::ElementHandle::find_by_element_id(app, "MainToolbar::hudrow")
        .next()
        .expect("the HUD row is mounted");
    (e.absolute_position().x, e.size().width)
}

/// v1.0 MERGE (F6-3) — **THE CLUSTER'S EDGES, NOT ITS CENTRES.**
///
/// `native_window_controls_shift_cluster_and_inert_inset` probes CENTRES: it hovers 102 and expects
/// "Settings", hovers 40 and expects nothing. Both survive a boundary that is one, two or four pixels
/// out of place — a 44 px first cell starting at 80 answers identically at its centre, and so does a
/// 40 px one starting at 78. F6-3's point is that the numbers this platform's layout is BUILT from
/// are boundaries, so a row has to measure boundaries.
///
/// The two that matter, and what each one is:
///   * x = 82 — where Falcon's first cell begins, which is the SUM `titlebar-leading-inset (80) +
///     padding-left (2)` that the Settings-centre pin depends on (F1-5 / owner default L2), read from
///     the other side. Note what that means: 80..82 is the 2 px window-edge lead-in and it is inert
///     chrome too, so this pair measures BOTH terms of the sum at once — drop the lead-in and the
///     boundary moves to 80, drop the inset and it moves to 2.
///   * x = W − 40 — where the bell cell begins, which is F1-1's own literal: the bell was a 44 px
///     cell when the branch's cache-meter row was written and is a 40 px one now.
///
/// FALSIFIER (L28): change `titlebar-leading-inset` to 78 or 82 and the first pair reddens; restore
/// any bar-wash button to `width: 44px` and the second pair does.
#[test]
fn mac_cluster_edges_are_where_the_arithmetic_says() {
    let app = boot();
    app.set_native_window_controls(true);
    app.set_titlebar_leading_inset(80.0);
    let tip = app.global::<ui::Tip>();
    let probe = |x: f32| -> String {
        hover(&app, 600.0, 400.0); // clear the latch off-bar between probes (the A→B hover rule)
        hover(&app, x, 22.0);
        tip.get_text().to_string()
    };
    // THE FIRST CELL'S LEADING EDGE, at inset 80 + lead-in 2 = 82. Inside the inset AND inside the
    // lead-in: inert chrome, no Falcon target at all. One pixel past the sum: Settings.
    assert_eq!(probe(79.0), "", "x=79 is the traffic-light zone");
    assert_eq!(probe(81.0), "", "x=81 is the 2 px window-edge lead-in — still not a target");
    assert_eq!(probe(83.0), "Settings", "x=83 is inside the first cell (80 + 2)");
    // THE BELL'S EDGES, with the trio unmounted. `boot()` sizes the window to 1200 (every row in
    // this battery's neighbourhood does). 2026-09-25 (owner, "Option 1 + 2 pt"): the bell no longer
    // sits flush against the window edge — a 2 px trailing lead-in mirrors the leading one — so its
    // 40 px cell spans W − 42 .. W − 2 and the last 2 px are inert chrome.
    let w = 1200.0_f32;
    assert_eq!(probe(w - 41.0), "Notifications", "the bell owns the 40 px cell before the 2 px lead-in");
    assert_ne!(
        probe(w - 43.0),
        "Notifications",
        "one pixel left of W−42 is NOT the bell — the cell would be 44 px wide"
    );
    assert_eq!(probe(w - 1.0), "", "the trailing 2 px lead-in is not a target");
}

/// v0.9.59 (S4a, OWNER RULING C3): on macOS the HUD group's CENTRE is the WINDOW's centre — not the
/// centre of the free band between the button groups, which is what §C-2 measured as 159px right of
/// centre (97px after S4b's rebalance). Windows is untouched: it keeps band-centring, the geometry
/// the whole v0.7.2 contract and the rest of this file pin.
/// FALSIFIER: delete the `root.native-window-controls ?` arm of `hudrow`'s x binding (i.e. keep
/// band-centring everywhere) — the macOS assert reddens by ~97px. Deleting only the CLAMP instead
/// reddens `hud_group_clamps_into_the_band_at_narrow_widths`.
#[test]
fn hud_group_centres_on_the_window_under_native_controls() {
    // A wide window: the window centre is comfortably inside the band, so the clamp is inert.
    let app = hud_app(1600.0, true);
    let (x, w) = hud_row(&app);
    let centre = x + w / 2.0;
    // ── v1.0 MERGE [A-2]: RE-DERIVED, because the row is on the even grid now. ─────────────
    // Trunk's v0.8.188 (L46) snap wraps this row's x on BOTH platforms — the ruling is that an
    // unsnapped row origin hands its half-pixel phase down to every mount below it, which is the
    // filmstrip-chip defect that round was about, and it is not a Windows-only fact. The branch's
    // window-centred offset is computed exactly as it was and THEN rounded to the even grid relative
    // to the band origin, so the achievable centre is the window centre plus a residual of at most
    // one logical pixel.
    //
    //   band x          = left-reserve 224 + the 80 px light inset            = 304
    //   ideal local x   = (1600 − w) / 2 − 304
    //   snapped local x = round(ideal / 2) × 2                                (the L46 snap)
    //   expected centre = 304 + snapped local x + w / 2
    //
    // At the measured row width (525 on this rig's metrics) that is 538 + 262.5 = 800.5. The 0.5 px
    // TOLERANCE STAYS, and it is applied to the DERIVED value rather than to a literal: a font-metric
    // change to the row's preferred width now moves the expectation with it instead of reddening this
    // row for a reason that has nothing to do with centring. The snap's own bound — the thing a
    // reader actually wants to know — is the second assert.
    let band_x = 224.0 + 80.0;
    let ideal = (1600.0 - w) / 2.0 - band_x;
    let expected = band_x + (ideal / 2.0).round() * 2.0 + w / 2.0;
    assert!(
        (centre - expected).abs() < 0.5,
        "mac: HUD centre {centre} != the snapped window centre {expected} (row x {x}, w {w})"
    );
    assert!(
        (centre - 800.0).abs() <= 1.0,
        "mac: the even-grid snap may cost at most 1 logical px of centring, not {} (centre {centre})",
        (centre - 800.0).abs()
    );
    assert_eq!(x % 2.0, 0.0, "mac: the row origin {x} is off the even grid the snap exists to hold");
    // The SAME window on Windows margins keeps the historic band-centring: band =
    // [286, 1600-180] → centre 853 = W/2 + 53, the long-standing (and deliberately unchanged)
    // Windows offset the findings doc names.
    let app = hud_app(1600.0, false);
    let (x, w) = hud_row(&app);
    let centre = x + w / 2.0;
    // v1.0 MERGE [A-2]: DERIVED THE SAME WAY, and it has to be. This row's 853 was measured on the
    // branch, where `hudrow`'s x was the raw band-centred offset; the snap now rounds it here too, so
    // the Windows arm reads 852.5 for exactly the reason the mac arm reads 800.5 — an odd row width
    // against an even grid. Pinning the literal would have made this row assert that Windows was NOT
    // snapped, which is the opposite of the L46 ruling it now lives under. The band is
    // [286, 1600 − 180] and its centre is 853; the residual bound is the assert that matters.
    //
    // NOTE THE DIFFERENT ARITHMETIC, which is the whole point of the platform split: the Windows arm
    // centres the row in the BAND (its own parent), the mac arm centres it on the WINDOW and clamps
    // into the band. Same snap, two ideals — so this expectation is built from the band width and
    // the one above is built from the window width.
    let band_x = 286.0;
    let band_w = 1600.0 - 286.0 - 180.0;
    let ideal = (band_w - w) / 2.0;
    let expected = band_x + (ideal / 2.0).round() * 2.0 + w / 2.0;
    assert!(
        (centre - expected).abs() < 0.5,
        "windows: HUD centre {centre} != the snapped band centre {expected} (row x {x}, w {w})"
    );
    assert!(
        (centre - 853.0).abs() <= 1.0,
        "windows: the band centre is 853 = W/2 + 53 and the snap may cost at most 1 px, not {}",
        (centre - 853.0).abs()
    );
    assert_eq!(x % 2.0, 0.0, "windows: the row origin {x} is off the even grid");
}

/// v0.9.59 (S4a): the clamp. Window-centring inside a CLIPPING frame is only safe if it degrades at
/// the edges — at narrow widths the window centre would push the group's left edge off the band (and
/// its right edge under the buttons), where hudclip.clip would simply cut it. So it pins to the band
/// edge instead, and never leaves the band.
/// FALSIFIER: drop the `clamp(...)` in `hudrow`'s x binding (return the raw window-centred offset) —
/// the "never negative" assert reddens with a negative x at the narrow width.
#[test]
fn hud_group_clamps_into_the_band_at_narrow_widths() {
    for w in [1600.0_f32, 1200.0, 1000.0, 900.0, 820.0] {
        let app = hud_app(w, true);
        let (x, gw) = hud_row(&app);
        // Band geometry under native controls: left 224 + 80 inset, right 110.
        let band_x = 224.0 + 80.0;
        let band_w = (w - 224.0 - 80.0 - 110.0).max(0.0);
        assert!(
            x >= band_x - 0.5,
            "w={w}: the group's left edge {x} escaped the band's left edge {band_x}"
        );
        assert!(
            x + gw <= band_x + band_w + 0.5,
            "w={w}: the group's right edge {} escaped the band's right edge {}",
            x + gw,
            band_x + band_w
        );
    }
}

/// v0.9.59 (S4b, OWNER RULING C3): the cache meter's ANCHOR. On macOS it is the last element before
/// the notification bell — its right edge meets the bell's cell, i.e. W − 40; on Windows it stays in
/// the left group, after the 2 px window-edge lead-in and the five 40 px buttons (x = 202). Exactly
/// ONE instance mounts in either mode (the two gates are mutually exclusive), so the shared
/// `cache-meter-cx` channel can never have two writers.
///
/// v1.0 MERGE TAIL [A-O1]: this header said "the bell's 44px cell, i.e. W − 44" and "the five 44px
/// buttons (x = 220)" — both disproved by the asserts underneath it, which the merge corrected and
/// this paragraph did not. Trunk's v0.8.180 owner ruling made every bar-wash button a 40×44 CELL
/// (40 wide) and added the 2 px lead-in; F1-1 is the whole reason this row was on the merge's list,
/// so a header still describing the world before it is the defect F1-1 is about, one level up.
/// FALSIFIER: swap the two call sites' `native-window-controls` gates in main_window.slint (i.e.
/// revert the anchor) — both position asserts redden, and the "exactly one instance" assert holds,
/// which is what makes the position asserts the real evidence.
#[test]
fn cache_meter_anchors_left_of_the_bell_on_mac_and_stays_left_on_windows() {
    let meter = |app: &ui::MainWindow| -> (usize, f32, f32) {
        let v: Vec<_> =
            i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "CacheMeter")
                .collect();
        let n = v.len();
        let e = v.first().expect("the cache meter is mounted");
        (n, e.absolute_position().x, e.size().width)
    };
    // macOS: [W−104, W−42] — flush against the bell cell.
    // v1.0 MERGE (F1-1): the bell was a 44 px cell when this row was written; trunk's v0.8.180
    // ruling narrowed every bar-wash button to a 40 px cell. 2026-09-25 (owner, "Option 1 + 2 pt"):
    // a 2 px trailing lead-in follows the bell, so the bell's left edge is W − 42.
    let app = hud_app(1600.0, true);
    let (n, x, w) = meter(&app);
    assert_eq!(n, 1, "exactly one meter instance mounts");
    assert!((w - 62.0).abs() < 0.5, "the meter keeps its 62px width, got {w}");
    assert!(
        (x + w - (1600.0 - 42.0)).abs() < 0.5,
        "mac: meter right edge {} != the bell's left edge {}",
        x + w,
        1600.0 - 42.0
    );
    // Windows: after the 2 px lead-in and the five 40 px buttons, with no traffic-light inset.
    let app = hud_app(1600.0, false);
    let (n, x, w) = meter(&app);
    assert_eq!(n, 1, "exactly one meter instance mounts");
    // v1.0 MERGE (F1-1): 220 was 5 × 44. Trunk's v0.8.180 owner ruling made the bar cells 40 px
    // wide and added a 2 px window-edge lead-in, so the meter now starts at 2 + 5×40 = 202.
    assert!((x - 202.0).abs() < 0.5, "windows: meter x {x} != 2 + 5×40 = 202");
    assert!((w - 62.0).abs() < 0.5);
}

/// v0.9.59 (S4b): the reservation arithmetic moved WITH the element, so the centre BAND keeps the
/// exact WIDTH it had before the meter changed sides (the 62px leaves the left reservation and
/// arrives in the right one) — which is why the T1/T2/T3 seams and `mac_native_controls_band_four_tiers`
/// did not have to move. Only the band's ORIGIN shifts, 62px left, which is the point of the move.
/// FALSIFIER: change hudclip's macOS `right-reserve` to 48px (the pre-S4b value) without touching
/// `left-reserve` — the band grows 62px and the width assert reddens (and, on the real bar, the
/// meter would sit under the group).
#[test]
fn mac_band_width_survives_the_meter_move() {
    let band = |app: &ui::MainWindow| -> (f32, f32) {
        let e = i_slint_backend_testing::ElementHandle::find_by_element_id(app, "MainToolbar::hudclip")
            .next()
            .expect("the HUD clip frame is mounted");
        (e.absolute_position().x, e.size().width)
    };
    // macOS: left 224 + the 80px light inset, right 110 → x 304, width W − 414 — the SAME width the
    // pre-S4b 286/inset/48 arithmetic produced.
    let app = hud_app(1600.0, true);
    let (x, w) = band(&app);
    assert!((x - 304.0).abs() < 0.5, "mac: band x {x} != 224 + 80");
    assert!((w - (1600.0 - 414.0)).abs() < 0.5, "mac: band width {w} != W − 414");
    assert!(
        (w - (1600.0 - 286.0 - 80.0 - 48.0)).abs() < 0.5,
        "the pre-move arithmetic gives the SAME width — that is why the tier seams stand"
    );
    // Windows: the v0.7.2 contract, byte-identical — 286 left, 180 right.
    let app = hud_app(1600.0, false);
    let (x, w) = band(&app);
    assert!((x - 286.0).abs() < 0.5, "windows: band x {x} != 286");
    assert!((w - (1600.0 - 466.0)).abs() < 0.5, "windows: band width {w} != W − 286 − 180");
}


// ─────────────────────────────────────────────────────────────────────────────
// The centre band's FOUR TIERS (v0.8.87; the order since 6 December 2026, the
// owner's "8 the 3 numbers": the three numbers leave BEFORE the path). These rigs
// measure the REAL mounted cluster so the arithmetic behind the gates stays pinned
// to the code. Tier sets, as (HudChips, SectionChips, path pill):
//   T1 FULL (3,3,1) / T2 NO NUMBERS (0,3,1) / T3 TOGGLES-ONLY (0,3,0) /
//   T4 NONE (0,0,0). The pill is found via its pathtxt element id (it is an
//   anonymous Rectangle, not a component type). These rows give the one-line path
//   no tiers (`path-mid` empty), so the numbers stay while the pill keeps its 60 px
//   beside them; with tiers they stay only while the whole path fits beside them
//   (`title_bar_ways_tests`).
// ─────────────────────────────────────────────────────────────────────────────

/// A four-digit position and four-digit pick and reject counts. The bar gives the numbers at
/// least their measured need (`nums-room`), so check the whole group against the actual band
/// and record its width with Inter. The view buttons alone have a fixed 122 px floor.
#[test]
fn hud_cluster_width_budget() {
    let app = boot();
    app.set_motion_ui(false);
    app.set_count_all(9999);
    app.set_count_picks(9999);
    app.set_count_rejects(9999);
    app.set_path_text("D:\\…\\2026Shoot\\101CANON\\HWU_7809.CR3".into());
    app.set_hud_pos("8888/9999".into());
    app.set_hud_pos_widest_a("0000/9999".into());
    app.set_hud_pos_widest_b("8888/9999".into());
    hover(&app, 600.0, 300.0);
    let hud: Vec<f32> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "HudChip")
            .map(|c| c.size().width)
            .collect();
    let sect: Vec<f32> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "SectionChip")
            .map(|c| c.size().width)
            .collect();
    let pill =
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainToolbar::pathtxt")
            .count();
    assert_eq!(hud.len(), 3, "position + picks + rejects mounted in T1");
    assert_eq!(sect.len(), 3, "filmstrip + grid section chips and the Library button mounted");
    assert_eq!(pill, 1, "the path pill is mounted in T1 (1200px window, band 734)");
    let chips: f32 = hud.iter().sum::<f32>() + sect.iter().sum::<f32>();
    let pill_min = 60.0; // the path pill's floor tier
    let fixed = chips + 5.0 * 8.0; // 6 fixed members → 5 Theme.space-2 gaps
    let full = fixed + 8.0 + pill_min; // + the pill and its gap
    let band = crate::test_rig::by_id(&app, "MainToolbar::hudclip").2;
    println!("hud widths: sections {sect:?}, numbers {hud:?}, with gaps and minimum path {full} of {band}");
    assert!(full <= band, "the full group ({full}px) must fit the centre band ({band}px)");
    assert!((full - 441.0).abs() <= 0.5, "the four-digit group with Inter measures {full}px");
    assert_eq!(
        sect.iter().sum::<f32>() + 2.0 * 8.0,
        122.0,
        "the TOGGLES-ONLY (T3) floor is the two 34px section chips + the 38px Library button + two 8px gaps"
    );
    // …and the chips really are the 34px the centring fix needs — measured, not quoted, so a
    // revert in hud.slint reddens HERE as well as at the geometry rows in this file.
    assert!((sect[2] - 38.0).abs() < 0.01, "the Library button is 38px wide (got {})", sect[2]);
    for w in &sect[..2] {
        assert!(
            (w - 34.0).abs() < 0.01,
            "a section chip is 34px wide (got {w}) — 32 cannot centre either of its icons on the \
             even grid, which is the v0.8.139 hotfix"
        );
    }
}

/// The tier flips at real window widths under the WINDOWS margins, legacy blur
/// (band = W − 286 − 180 = W − 466). With Back and Forward (60 px in legacy blur) and the Library
/// button (46 px) in every gate: the numbers stay down to a window of 956 px (the pill's 60 px beside
/// them: band 490 = 60 + 324 + 106); below it they leave FIRST and the pill takes their room (the
/// owner, 6 December 2026: "8 the 3 numbers"; before it the pill left at 956 and the numbers stayed
/// to 888); the pill stays down to 716 px (band 250 = its 60 px + the view buttons' 84 + 106); the
/// toggles to 648 px (band 182). Every seam is asserted at the exact boundary AND ±1px, so no width
/// exists where an element double-mounts or vanishes early — at each seam the sets differ by
/// precisely one tier's elements (the three numbers at T1/T2; the pill at T2/T3; the three toggles at
/// T3/T4). At both pill seams the pill's width is rig-read: its 60px min tier. Mount-gated `if` ⇒ an
/// unmounted element does not exist to the finder.
#[test]
fn hud_four_tier_flip_points() {
    let app = boot();
    app.set_motion_ui(false);
    app.set_count_all(65);
    app.set_count_picks(2);
    app.set_count_rejects(5);
    app.set_path_text("D:\\…\\2026Shoot\\101CANON\\HWU_7809.CR3".into());
    app.set_hud_pos("9/65".into());
    app.set_hud_pos_widest_a("00/65".into());
    app.set_hud_pos_widest_b("88/65".into());
    let at = |app: &ui::MainWindow, w: f32| -> (usize, usize, usize) {
        app.window().set_size(slint::LogicalSize::new(w, 800.0));
        hover(app, w / 2.0, 300.0);
        (
            i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "HudChip")
                .count(),
            i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "SectionChip")
                .count(),
            i_slint_backend_testing::ElementHandle::find_by_element_id(app, "MainToolbar::pathtxt")
                .count(),
        )
    };
    let pill_w = |app: &ui::MainWindow| -> Vec<f32> {
        i_slint_backend_testing::ElementHandle::find_by_element_id(app, "MainToolbar::pathtxt").map(|e| e.size().width).collect()
    };
    assert_eq!(at(&app, 1200.0), (3, 3, 1), "1200 wide (band 734): T1 FULL");
    assert_eq!(at(&app, 960.0), (3, 3, 1), "960 Windows half-screen (band 494): T1 FULL (this path has no tiers)");
    assert_eq!(at(&app, 957.0), (3, 3, 1), "957 (band 491): T1");
    assert_eq!(at(&app, 956.0), (3, 3, 1), "956 (band 490): the exact T1 seam — the numbers stay HERE");
    assert_eq!(pill_w(&app), vec![60.0], "at the T1 seam (band 490) the pill has exactly its 60px min tier beside the numbers");
    assert_eq!(at(&app, 955.0), (0, 3, 1), "955 (band 489): T2 — ONLY the three numbers differ across the T1 seam");
    assert_eq!(at(&app, 889.0), (0, 3, 1), "889 (band 423): T2");
    assert_eq!(at(&app, 887.0), (0, 3, 1), "887 (band 421): T2");
    assert_eq!(at(&app, 717.0), (0, 3, 1), "717 (band 251): T2");
    assert_eq!(at(&app, 716.0), (0, 3, 1), "716 (band 250): the exact T2 floor — the pill mounts HERE");
    assert_eq!(pill_w(&app), vec![60.0], "at the T2 floor (band 250) the pill has exactly its 60px min tier");
    assert_eq!(at(&app, 715.0), (0, 3, 0), "715 (band 249): T3 — ONLY the pill differs across the T2 floor");
    assert_eq!(at(&app, 649.0), (0, 3, 0), "649 (band 183): T3");
    assert_eq!(at(&app, 648.0), (0, 3, 0), "648 (band 182): the exact T3 floor");
    assert_eq!(at(&app, 647.0), (0, 0, 0), "647 (band 181): T4 — below the toggles floor");
    assert_eq!(
        at(&app, 560.0),
        (0, 0, 0),
        "560 window minimum (band 94): T4 — the toggles need a band of 182"
    );
}


/// v0.8.82 merge (the Mac double-penalty fix) + the four tiers: under native window
/// controls the centre band's RIGHT reservation is the bell-only 48px, not the Windows
/// trio's 180, on top of the 80px leading inset → band = W − 286 − 80 − 48 = W − 414
/// (boundary windows: T1 at 904, the pill's floor at 664, T3 at 596). The tier gates read the BAND,
/// so the Mac margins are absorbed by construction. Seams asserted exact and ±1, same discipline as
/// hud_four_tier_flip_points (the Windows twin, which carries the same order: the numbers leave
/// first, 6 December 2026).
#[test]
fn mac_native_controls_band_four_tiers() {
    let app = boot();
    app.set_motion_ui(false);
    app.set_native_window_controls(true);
    app.set_titlebar_leading_inset(80.0);
    app.set_count_all(65);
    app.set_count_picks(2);
    app.set_count_rejects(5);
    app.set_path_text("D:\\…\\2026Shoot\\101CANON\\HWU_7809.CR3".into());
    app.set_hud_pos("9/65".into());
    app.set_hud_pos_widest_a("00/65".into());
    app.set_hud_pos_widest_b("88/65".into());
    let at = |app: &ui::MainWindow, w: f32| -> (usize, usize, usize) {
        app.window().set_size(slint::LogicalSize::new(w, 800.0));
        hover(app, w / 2.0, 300.0);
        (
            i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "HudChip")
                .count(),
            i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "SectionChip")
                .count(),
            i_slint_backend_testing::ElementHandle::find_by_element_id(app, "MainToolbar::pathtxt")
                .count(),
        )
    };
    assert_eq!(at(&app, 1200.0), (3, 3, 1), "Mac 1200 wide (band 786): T1 FULL");
    assert_eq!(at(&app, 960.0), (3, 3, 1), "Mac 960 (band 546): T1 FULL");
    assert_eq!(at(&app, 905.0), (3, 3, 1), "Mac 905 (band 491): T1");
    assert_eq!(at(&app, 904.0), (3, 3, 1), "Mac 904 (band 490): the exact T1 seam — the numbers stay HERE");
    let pill_w: Vec<f32> =
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainToolbar::pathtxt")
            .map(|e| e.size().width)
            .collect();
    assert_eq!(
        pill_w,
        vec![60.0],
        "at the Mac T1 seam (band 490) the pill has exactly its 60px min tier beside the numbers"
    );
    assert_eq!(at(&app, 903.0), (0, 3, 1), "Mac 903 (band 489): T2 — ONLY the three numbers differ across the T1 seam");
    assert_eq!(
        at(&app, 756.0),
        (0, 3, 1),
        "Mac 756 half-screen (band 342): T2 — the numbers need a band of 490 here, the pill 250"
    );
    assert_eq!(at(&app, 665.0), (0, 3, 1), "Mac 665 (band 251): T2");
    assert_eq!(at(&app, 664.0), (0, 3, 1), "Mac 664 (band 250): the exact T2 floor — the pill mounts HERE");
    assert_eq!(at(&app, 663.0), (0, 3, 0), "Mac 663 (band 249): T3 — ONLY the pill differs across the T2 floor");
    assert_eq!(
        at(&app, 560.0),
        (0, 0, 0),
        "Mac 560 window minimum (band 146): T4 — the toggles need a band of 182"
    );
    assert_eq!(at(&app, 596.0), (0, 3, 0), "Mac 596 (band 182): the exact T3 floor");
    assert_eq!(
        at(&app, 595.0),
        (0, 0, 0),
        "Mac 595 (band 181): T4 — below the toggles floor (unreachable live: window min-width 560)"
    );
}


/// 2026-10-28 (the cloud-only round, owner answer 8) — **THE CACHE METER LEAVES CLOUD-ONLY PHOTOS OUT
/// OF BOTH NUMBERS.** The steady reading of `cache_meter_holds_its_reading_through_a_window_collapse`
/// (3/3 behind, 4/8 ahead), with two photos ahead noted as only in the cloud this folder: they are
/// never prepared, so the ahead half reads 4/6. A noted photo that is cached all the same still
/// counts (498), and another folder's note does not (505).
///
/// FALSIFIER (L28): count a noted photo as available and the ahead reading is 4/8 again.
#[test]
fn the_cache_meter_leaves_cloud_only_photos_out() {
    use std::cell::{Cell, RefCell};
    let app = boot();
    app.set_motion_ui(false);
    app.set_count_all(1000);
    app.set_hud_pos("501/1000".into());
    let img = slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1));
    let blur: std::sync::Arc<[u8]> = std::sync::Arc::from(vec![0u8; 4]);
    let cache: RefCell<crate::tick::FastCache> = RefCell::new(Default::default());
    for i in 497..=504 {
        cache.borrow_mut().insert(
            i,
            crate::tick::FastEntry { rendition: Default::default(), img: img.clone(), w: 2, h: 1, blur: blur.clone(), bw: 1, bh: 1, dim: 2048, turns: 0 },
        );
    }
    let detail: RefCell<crate::tick::DetailCache> = RefCell::new(Default::default());
    let shots: Vec<crate::Shot> = (0..1000)
        .map(|i| crate::Shot {
            id: i,
            name: format!("IMG_{i:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(format!("C:/rig/IMG_{i:04}.jpg"))),
            kind: crate::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let fin = crate::support::CloudFile::Finished;
    let notes: crate::support::CloudNotes =
        std::sync::Mutex::new([(4, 506, fin), (4, 507, fin), (4, 498, fin), (3, 505, fin)].into_iter().collect());
    let (eff_win, pf_win) = (Cell::new((78usize, 26usize)), Cell::new((8usize, 3usize)));
    let last = crate::browse_limits::MeterLast::default();
    crate::browse_limits::step_cache_meter(
        &app, 500, 1000, None, &cache, &detail, &eff_win, &pf_win, "", &last, &shots, &notes, 4, false,
    );
    hover(&app, 600.0, 300.0);
    assert_eq!(app.get_cache_meter_tip().to_string(), "Cache: behind 3/3, ahead 4/6");
}

// ─────────────────────────────────────────────────────────────────────────────
// v0.8.113 — THE CACHE METER MUST NOT FLASH WHILE BROWSING.
//
// Owner report, 2026-07-28, with a screenshot: the cache indicator "disappears
// and flashes back when browsing", and the hover tip read
// `Cache: behind 0/0, ahead 0/0` — both denominators ZERO in a real folder.
//
// ROOT CAUSE: `step_prefetch_fast` publishes eff_win = pf_win = (0,0) whenever
// the fast window is COLLAPSED — G7/H4 while a detail/ROI decode the user is
// waiting on holds the pool, and the folder-open priming hold. That is a PAUSE
// ("enqueue nothing this tick"), not a prefetch target, and on a HEIC browse it
// happens on every settle. The meter consumed it verbatim as a denominator, so
// it published 0/0 → both halves get length 0 → both `if root.cache-len-* > 0`
// mount gates in ui/main_window.slint go false → the two CacheBars and the
// centre dot UNMOUNT, and remount when the window reopens. That mount churn is
// the flash.
//
// This row drives the REAL `step_cache_meter` against the REAL MainWindow
// through steady → collapsed → steady, and pins both halves of the contract:
// the published reading, and the mount count the user actually sees.
// ─────────────────────────────────────────────────────────────────────────────

/// FALSIFIERS (L28), each independently sufficient:
///   * revert `support::meter_available` to v0.8.112's raw
///     `min(eff_win, pf_win)` — i.e. return `Some(...)` unconditionally instead of `None` on a
///     collapsed window — and block 2 fails on its FIRST assert: the tip becomes
///     `Cache: behind 0/0, ahead 0/0`, both `cache-len-*` go to 0 and the CacheBar count drops
///     from 2 to 0, which is the owner's vanishing indicator reproduced headlessly;
///   * make the hold recompute the numerator against a held denominator and block 2's
///     "nothing published during the pause" assert fails (frames land mid-pause here on purpose);
///   * make the hold permanent (never re-read the windows) and block 3 fails — the meter would be
///     wedged at the pre-pause reading for the rest of the folder.
#[test]
fn cache_meter_holds_its_reading_through_a_window_collapse() {
    use std::cell::{Cell, RefCell};

    let app = boot();
    app.set_motion_ui(false);
    app.set_count_all(1000);
    app.set_hud_pos("501/1000".into());

    // A 1×1 placeholder frame — the meter only ever asks `contains_key`, so the pixels are inert.
    let img = slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1));
    let blur: std::sync::Arc<[u8]> = std::sync::Arc::from(vec![0u8; 4]);
    let cache: RefCell<crate::tick::FastCache> = RefCell::new(Default::default());
    let bank = |i: usize| {
        cache.borrow_mut().insert(
            i,
            crate::tick::FastEntry {
                rendition: Default::default(),
                img: img.clone(), w: 2, h: 1, blur: blur.clone(), bw: 1, bh: 1, dim: 2048, turns: 0,
            },
        );
    };
    let detail: RefCell<crate::tick::DetailCache> = RefCell::new(Default::default());

    // The owner's posture: a wide retention window with the SHORT costly runway in force, mid-folder
    // so neither side is a folder edge. Behind is fully banked, ahead is half — a reading with two
    // distinct, non-trivial values, so "unchanged" below is a real claim.
    const C: usize = 500;
    const LEN: usize = 1000;
    let eff_win: Cell<(usize, usize)> = Cell::new((78, 26));
    let pf_win: Cell<(usize, usize)> = Cell::new((8, 3));
    // v0.8.196 (WAVE 2, §C): a FOURTH key element — the posture epoch the leaf's clause derives
    // from. See `browse_limits::step_cache_meter`.
    let last = crate::browse_limits::MeterLast::default();
    for i in 497..=504 {
        bank(i);
    }

    let step = || {
        crate::browse_limits::step_cache_meter(
            &app, C, LEN, None, &cache, &detail, &eff_win, &pf_win,
            // v0.8.196: this row is about the meter's own honesty, so it drives the RELEASED
            // posture — the leaf's arm gets its own rows. v0.8.196 fix tail: the step takes the
            // COMPOSED sentence now, and a released posture composes nothing.
            "",
            &last,
            // The cloud-only round: nothing noted, so nothing is left out.
            &[], &Default::default(), 0, false,
        );
    };
    // Everything the user can see: the four published bar properties, the tip sentence, the
    // visibility flag — and the MOUNTED bar count, which is what actually blinked.
    let reading = || {
        hover(&app, 600.0, 300.0); // force the item-tree/layout pass the `if` gates evaluate in
        (
            app.get_cache_meter_show(),
            app.get_cache_frac_before(),
            app.get_cache_frac_after(),
            app.get_cache_len_before(),
            app.get_cache_len_after(),
            app.get_cache_meter_tip().to_string(),
            i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "CacheBar")
                .count(),
        )
    };
    // The two denominators out of "…behind N/D · ahead N/D", so a zero one is caught as a NUMBER
    // rather than by string-matching a tip whose wording may change.
    let denominators = |tip: &str| -> Vec<u32> {
        tip.split('/')
            .skip(1)
            .map(|s| {
                s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0)
            })
            .collect()
    };

    // ── (1) STEADY: the meter measures the cache against the costly runway (8 ahead, 3 behind) ──
    step();
    let steady = reading();
    assert!(steady.0, "a ≥2-shot folder shows the meter");
    assert_eq!(steady.5, "Cache: behind 3/3, ahead 4/8", "measured against the RUNWAY (R6)");
    assert_eq!(denominators(&steady.5), vec![3, 8], "…and neither denominator is zero");
    assert!(steady.3 > 0.0 && steady.4 > 0.0, "both halves have width mid-folder");
    assert_eq!(steady.6, 2, "both CacheBar halves are mounted");

    // ── (2) THE PAUSE: G7/H4 collapses BOTH windows to (0,0) for the decode the user is waiting
    //        on. Frames still LAND during it (the in-flight ones the collapse cannot cancel), which
    //        is exactly the case that separates "holds its reading" from "recomputes it".
    eff_win.set((0, 0));
    pf_win.set((0, 0));
    for i in 505..=508 {
        bank(i);
    }
    step();
    assert_eq!(reading(), steady, "a pause is not a target: the meter publishes NOTHING and holds");
    // …and it stays held for as long as the pause lasts, tick after tick.
    step();
    step();
    assert_eq!(reading(), steady, "…on every tick of the collapse, not just the first");

    // ── (3) THE REOPEN: the hold is a hold, not a wedge — the moment there is a target again the
    //        meter reports it, including everything that landed during the pause.
    eff_win.set((78, 26));
    pf_win.set((8, 3));
    step();
    let after = reading();
    assert_eq!(after.5, "Cache: behind 3/3, ahead 8/8", "the frames banked during the pause show");
    assert_ne!(after, steady, "the meter is not frozen — it resumes the instant the window reopens");
    assert_eq!(after.6, 2, "…and the bar never unmounted across the whole cycle");
    assert!(after.0, "…nor was it ever hidden");
}
// ─────────────────────────────────────────────────────────────────────────────
// v0.8.116 — THE FOUR OWNER-RULED DIVERGENCES (the 2026-07-25 sweep's PART 2).
// Each row measures the SHIPPED element, not a mirror of it.
// ─────────────────────────────────────────────────────────────────────────────

/// The tier the title-bar pill actually rendered. Slint gives every `Text` an
/// `accessible-label: text` by default, so this reads the string on screen — the
/// pill lives inside a mount-gated `if`, and this is the honest way in.
fn pill_text(app: &ui::MainWindow) -> String {
    i_slint_backend_testing::ElementHandle::find_by_element_id(app, "MainToolbar::pathtxt")
        .next()
        .and_then(|e| e.accessible_label())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// v0.8.117 (F8) — THE DIMENSION THE ROUND'S ARITHMETIC ACTUALLY LIVES IN.
///
/// `pill_text` above reads `accessible_label`, i.e. the BOUND string — not the rendered glyphs. Every
/// assertion in the sweep below therefore passed identically whether the chosen tier fitted or was
/// clipped to "D:\…\2026Sh…", which is why v0.8.116's FOLDER-band defect (the narrowest tier taken
/// without ever measuring it) and its FULL→MIDDLE seam collapse both shipped green. The load-bearing
/// claims — the 324px cluster reservation, `cap = max(60, W − 790)`, the 72px ladder and the 4px
/// slack — had no row that could flip. This reads the width the compositor solved, so they do now.
fn pill_w(app: &ui::MainWindow) -> f32 {
    i_slint_backend_testing::ElementHandle::find_by_element_id(app, "MainToolbar::pathtxt")
        .next()
        .map(|e| e.size().width)
        .unwrap_or(0.0)
}

/// Hover the CENTRE of the path pill (pathta fills it, so this lands on the tip's host).
///
/// It moves OFF the pill first: the tip is latched by a `changed has-hover` observer, which fires on
/// a TRANSITION — re-hovering an already-hovered pill would leave the PREVIOUS string on the shared
/// channel and quietly turn any "the tip recomposed" assertion into a no-op.
fn hover_pill(app: &ui::MainWindow) {
    let e = i_slint_backend_testing::ElementHandle::find_by_element_id(app, "MainToolbar::pathtxt")
        .next()
        .expect("the path pill is mounted at this window width");
    let (p, sz) = (e.absolute_position(), e.size());
    let cx = p.x + sz.width / 2.0;
    hover(app, cx, 300.0); // off the 44px title bar, same x — always inside the window
    hover(app, cx, p.y + sz.height / 2.0);
}

/// v0.8.116 (D-A, owner ruling) — THE PILL'S THREE-TIER ELISION.
///
/// The pill names the CURRENT PHOTO (v0.7.5): folder first, filename last. Slint elides at the END,
/// so narrowing the window dropped the filename first — the pill lost the one thing it was added for
/// and kept the folder the user already knows. The owner's ruling adds a MIDDLE tier that keeps the
/// filename and elides the folder, with the filename hidden only at the narrowest widths ("the user
/// can view the filename via the exif panel anyway").
///
/// WHAT IS PINNED, and why it is font-metric-proof: which exact window width each seam falls at is a
/// font metric, so asserting one would bake Inter's advance widths into the suite. What must be true
/// on any font is the ORDER and the EXISTENCE of the middle band:
///   1. every rendered string is one of the three tiers — never a fourth thing, never empty;
///   2. the sequence is MONOTONE as the window narrows (full… → mid… → dir…) — no tier ever comes
///      back, which is what makes the degradation legible rather than a flicker;
///   3. a real middle band EXISTS: at least one width shows the filename WITHOUT the folder path,
///      which is the ruling itself;
///   4. the filename survives strictly longer than the full path does — the inversion of the bug;
///   5. ABSENT tiers (`path-mid` == "", every folder-level caller) reproduce v0.8.115 byte for byte
///      at every width.
///
/// FALSIFIER (L28): revert `pathtxt.text` to `root.path-text` and (3) fails — no width shows the
/// filename alone, which is the pre-v0.8.116 behaviour exactly. Order the ternary the other way
/// (`path-dir` before `path-mid`) and (2)/(4) fail: the pill drops the name while the folder still
/// fits. Feed the tier choice from the pill's own rendered width instead of `pill-cap` and the sweep
/// oscillates — a tier re-deciding itself, the failure the four title-bar tiers are written against.
/// Delete the ABSENT short-circuit and (5) fails at every narrow width for the folder-level callers.
#[test]
fn the_path_pill_keeps_the_filename_through_a_middle_tier() {
    let app = boot();
    app.set_motion_ui(false);
    app.set_count_all(18);
    app.set_hud_pos("1/18".into());
    app.set_hud_pos_widest_a("00/18".into());
    app.set_hud_pos_widest_b("88/18".into());
    let full = "D:\\…\\2026Shoot\\101CANON\\HWU_7812.CR3";
    let mid = "…\\HWU_7812.CR3";
    let dir = "D:\\…\\2026Shoot\\101CANON";
    app.set_path_text(full.into());
    app.set_path_mid(mid.into());
    app.set_path_dir(dir.into());
    // The three numbers stay while the whole path fits beside them; then they leave and the pill takes
    // their room (the owner, 6 December 2026: "8 the 3 numbers"), so the shorter tiers show only after
    // that, down to the pill's own seam at band ≥ 250, i.e. W ≥ 716 on the Windows margins (W − 466).
    // Sweep from a wide window down to that seam; 8px steps are finer than any tier boundary can be.
    let at = |w: f32| -> String {
        app.window().set_size(slint::LogicalSize::new(w, 800.0));
        hover(&app, w / 2.0, 300.0);
        pill_text(&app)
    };
    // v0.8.117 (F8): the same sample, plus the RENDERED WIDTH — see `pill_w`.
    let at_wide = |w: f32| -> (String, f32, usize) {
        app.window().set_size(slint::LogicalSize::new(w, 800.0));
        hover(&app, w / 2.0, 300.0);
        (pill_text(&app), pill_w(&app), i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "HudChip").count())
    };
    let widths: Vec<f32> = (0..=130).map(|i| 1756.0 - 8.0 * i as f32).collect();
    let sampled: Vec<(f32, String, f32, usize)> = widths
        .iter()
        .map(|&w| {
            let (t, pw, nums) = at_wide(w);
            (w, t, pw, nums)
        })
        .collect();
    let seen: Vec<(f32, String)> = sampled.iter().map(|(w, t, _, _)| (*w, t.clone())).collect();
    // The three numbers are in the bar only while the whole path shows beside them; the counter alone (since the owner's
    // message 871 it stays after the picks and the rejects) only beside the whole path or the middle tier.
    for (w, t, _, nums) in &sampled {
        assert!(*nums == 0 || t == full || (*nums == 1 && t == mid), "at {w}px {nums} numbers are in the bar beside {t:?}");
    }
    // (1) only the three tiers, ever.
    for (w, s) in &seen {
        assert!(
            s == full || s == mid || s == dir,
            "at {w}px the pill rendered {s:?}, which is none of the three composed tiers"
        );
    }
    // (2) monotone: rank 2 (full) → 1 (mid) → 0 (dir), never increasing as the window narrows.
    let rank = |s: &str| if s == full { 2 } else if s == mid { 1 } else { 0 };
    let mut prev = 3;
    for (w, s) in &seen {
        let r = rank(s);
        assert!(r <= prev, "tier went BACK UP at {w}px ({s:?}) — the degradation must be monotone");
        prev = r;
    }
    // The seams, printed so the round's width arithmetic is checkable rather than asserted from memory.
    let first = |t: &str| seen.iter().find(|(_, s)| s == t).map(|(w, _)| *w);
    let last = |t: &str| seen.iter().rev().find(|(_, s)| s == t).map(|(w, _)| *w);
    // v0.8.117: the caps are printed too — a seam at window W means the tier's own measured width is
    // cap(W) − 4 to within the 8px sample step, so this line IS the round's width table.
    let cap_at = |w: Option<f32>| w.map(|w| (w - 466.0 - 84.0 - 106.0).max(60.0));
    eprintln!(
        "pill tiers (Windows margins, without the numbers cap = max(60, W − 656)): full {:?}..{:?} / mid {:?}..{:?} / \
         dir {:?}..{:?}  |  caps: full-last {:?}, mid-first {:?}, mid-last {:?}",
        first(full),
        last(full),
        first(mid),
        last(mid),
        first(dir),
        last(dir),
        cap_at(last(full)),
        cap_at(first(mid)),
        cap_at(last(mid))
    );
    // (3) the middle band exists — the ruling.
    assert!(
        seen.iter().any(|(_, s)| s == mid),
        "no window width rendered the middle tier — the owner's ruling is that a band exists where \
         the filename is kept and the folder is not"
    );
    // (4) …and the filename outlives the full path (the inversion of the bug).
    let last_full = last(full).expect("the widest windows show the whole path");
    let last_named = last(mid).expect("the middle tier renders somewhere");
    assert!(
        last_named < last_full,
        "the filename must survive NARROWER windows than the full path does (full to {last_full}px, \
         named to {last_named}px)"
    );
    // …and the narrowest tier is the MEASURED one now (v0.8.117, F1/F3). At the pill's seam the cap is
    // 60px, which the ~160px folder cannot fit either — so the pill KEEPS the filename-bearing middle
    // tier and lets IT elide, rather than swapping in a folder prefix that would elide harder and
    // name nothing new. The FOLDER arm survives for the paths where it genuinely renders clean (a
    // short folder beside a long filename), which the grammar row in main.rs composes.
    assert_eq!(
        at(716.0),
        mid,
        "at the pill's seam (band 250, cap 60) the folder does not fit either — the pill keeps the name"
    );

    // ── (6) v0.8.117 (F4/F8): THE FRAME IS THE FULL STRING'S, whichever tier renders inside it.
    //
    // v0.8.116 fed the 72px ladder from `pathtxt.preferred-width`, i.e. the CHOSEN tier — so at the
    // FULL→MIDDLE seam the rung dropped a whole band in ONE pixel of resize (min(276,274)=274 →
    // min(132,273)=132 on the round's own measured strings), shifting every title-bar chip 71px in a
    // single frame. Two assertions, both font-metric-proof: the width never GROWS as the window
    // narrows (but at a step where numbers leave and the pill takes their room, where it
    // may grow back to its whole ladder rung), and it never falls by more than one whole ladder rung
    // between adjacent 8px samples.
    let mut prev_w = f32::INFINITY;
    let mut prev_nums = 3;
    for (w, t, pw, nums) in &sampled {
        assert!(*pw > 0.0, "the pill must be mounted and measurable at {w}px (it renders {t:?})");
        let left = *nums < prev_nums;
        assert!(left || *pw <= prev_w + 0.01, "the pill GREW as the window narrowed at {w}px ({prev_w} → {pw})");
        assert!(!left || *pw <= prev_w + 72.01, "the pill grew by more than a rung where the numbers left at {w}px ({prev_w} → {pw})");
        prev_nums = *nums;
        assert!(
            prev_w.is_infinite() || prev_w - *pw <= 72.01,
            "the pill's width fell {} px across one 8px step of resize at {w}px — more than a whole \
             72px ladder rung, i.e. the frame is following the SHOWN tier instead of the full string",
            prev_w - *pw
        );
        prev_w = *pw;
    }

    // ── (6b) v0.8.117 (F1/F3): THE FOLDER ARM IS NARROWED, NOT KILLED.
    //
    // For the reference path the guard refuses it at every width, because `hud_dir` ("D:\…\2026Shoot\
    // 101CANON", ≈160px) is WIDER than "…\HWU_7812.CR3" (≈116px) — dropping the filename there buys
    // nothing and costs the photo's name. That must not make the third tier dead code: give the pill
    // the shape where dropping the name genuinely buys width — a SHORT folder and a LONG exported
    // filename — and the folder tier appears at the narrow end, which is the owner's ruling working.
    //
    // FALSIFIER (L28): revert the two new clauses (take `path-dir` whenever the middle tier does not
    // fit) and the reference sweep above shows `dir` across its whole narrow band while this scenario
    // is unchanged — i.e. exactly the v0.8.116 behaviour, which is why the ordering row alone could
    // not see the defect. Keep only the `fits` clause and drop `mpathdir < mpathmid` and the
    // reference sweep shows `dir` again at the widths where the folder happens to fit but is wider
    // than the name it replaced.
    let full_s = "D:\\P\\IMG_0001_a_very_long_exported_filename_2026.CR3";
    let mid_s = "…\\IMG_0001_a_very_long_exported_filename_2026.CR3";
    let dir_s = "D:\\P";
    app.set_path_text(full_s.into());
    app.set_path_mid(mid_s.into());
    app.set_path_dir(dir_s.into());
    let sampled_s: Vec<(f32, String, usize)> = widths.iter().map(|&w| { let (t, _, n) = at_wide(w); (w, t, n) }).collect();
    let seen_s: Vec<(f32, String)> = sampled_s.iter().map(|(w, t, _)| (*w, t.clone())).collect();
    let first_s = |t: &str| seen_s.iter().find(|(_, x)| x == t).map(|(w, _)| *w);
    let last_s = |t: &str| seen_s.iter().rev().find(|(_, x)| x == t).map(|(w, _)| *w);
    eprintln!(
        "pill tiers, SHORT folder + long name: full {:?}..{:?} / mid {:?}..{:?} / dir {:?}..{:?}",
        first_s(full_s),
        last_s(full_s),
        first_s(mid_s),
        last_s(mid_s),
        first_s(dir_s),
        last_s(dir_s)
    );
    assert!(
        seen_s.iter().any(|(_, x)| x == dir_s),
        "the FOLDER tier must still be reachable where the folder is the narrower string"
    );
    // …and it is still the LAST rung, never an early one: monotone here too, but at the step where the counter leaves
    // (since the owner's message 871 it stays beside the middle tier) and the pill takes its room, where the whole path
    // may fit again.
    let rank_s = |x: &str| if x == full_s { 2 } else if x == mid_s { 1 } else { 0 };
    let (mut prev_s, mut prev_n) = (3, 3);
    for (w, x, n) in &sampled_s {
        let r = rank_s(x);
        assert!(r <= prev_s || *n < prev_n, "tier went BACK UP at {w}px ({x:?}) in the short-folder sweep");
        prev_s = r;
        prev_n = *n;
    }
    assert!(
        last_s(mid_s).is_some() && last_s(dir_s).unwrap() <= last_s(mid_s).unwrap(),
        "the folder tier sits BELOW the middle one — the name is dropped last, not first"
    );
    // restore the reference strings for the ABSENT sweep below.
    app.set_path_text(full.into());

    // (5) ABSENT tiers = v0.8.115 verbatim, at every width…
    app.set_path_mid("".into());
    app.set_path_dir("".into());
    for (i, &w) in widths.iter().enumerate() {
        let (t, pw, nums) = at_wide(w);
        assert_eq!(t, full, "with no tiers composed the pill must render path-text at {w}px");
        // …and (v0.8.117, F4) THE FRAME IS THE SAME FRAME. With the tiers composed the pill renders a
        // SHORTER string over the narrow half of this sweep, and its width must not change because of
        // that — the rung is the FULL path's and the shorter tier CENTRES inside it (the HudChip
        // widest-a grammar). This is the seam collapse stated as an equality rather than a bound, at
        // every width where the three numbers stand as they stood with the tiers (with no tiers they
        // stay down to the pill's 60 px beside them, so between the two seams the room differs).
        assert!(
            nums != sampled[i].3 || (pw - sampled[i].2).abs() < 0.01,
            "at {w}px the pill's FRAME changed with the tier it renders ({} showing {:?}, {pw} showing \
             the full path) — the frame must be the full path's ladder rung either way",
            sampled[i].2,
            sampled[i].1
        );
    }

    // ── (7) v0.8.117 (owner default): THE HOVER TIP CARRIES THE FULL PATH, as its FIRST line.
    //
    // At the MIDDLE and FOLDER tiers the folder chain is nowhere on screen — the EXIF panel names the
    // FILE, not the chain — so without this the only route back to it is "copy it and paste
    // somewhere to read it". Pinned through the tiplayer's SOLVED HEIGHT as well as the string,
    // because the whole claim is that it renders as TWO lines: a tip that swallowed the "\n" would
    // still contain the path and would still be unreadable.
    app.window().set_size(slint::LogicalSize::new(1650.0, 800.0));
    app.set_path_text("".into());
    hover_pill(&app);
    let tip = app.global::<ui::Tip>();
    assert_eq!(
        tip.get_text(),
        "Copy path",
        "with no path there is nothing to prepend — the tip is the action label, unchanged"
    );
    let (w1, h1) = (app.get_tip_w(), app.get_tip_h());
    app.set_path_text(full.into());
    hover_pill(&app);
    assert_eq!(
        tip.get_text(),
        format!("{full}\nCopy path"),
        "the path leads and the action label stays"
    );
    let (w2, h2) = (app.get_tip_w(), app.get_tip_h());
    assert!(h2 > h1 + 1.0, "the tip renders as TWO lines ({h1} → {h2})");
    assert!(w2 > w1, "…and the path is the wider of the two lines ({w1} → {w2})");
    // L22: the unmount clear compares against the SAME expression, so narrowing past the T1 seam
    // mid-hover still empties the shared channel — a stale two-line tip would strand the whole path
    // over whatever the user hovered next.
    app.window().set_size(slint::LogicalSize::new(800.0, 800.0));
    hover(&app, 400.0, 300.0);
    assert_eq!(tip.get_text(), "", "the pill's unmount clears its own tip, composed or not");
}

/// v0.8.119 (design-sweep O36): in the empty state the title-bar path pill is a LABEL, not a
/// control. It used to be the app's marquee centre-of-title-bar affordance on the default first
/// run — cursor:pointer, hover-washed, tooltipped — whose click dismissed the first-run welcome
/// (latching onboarding-shown, so it never returns on its own) and flipped a PERSISTED `grid-open`
/// preference, while nothing on screen moved: the dock and both edge-pill reveals already carry
/// `!empty-state`.
///
/// v0.8.192 (owner order): the click's PAYLOAD changed — it copies the path now — and the gate is
/// unchanged and still load-bearing. With zero shots there is no current photo whose path could be
/// copied, so a click here would reach `on_copy_path`'s honest else-arm and post "No photo open —
/// nothing to copy" over a pill that is displaying a real folder path. That is what the counter
/// below measures.
///
/// FALSIFIER (L28): drop `&& !root.empty-state` from pathta's `enabled` and every empty-state
/// assertion fails — the click dispatches copy-path and dismisses the welcome again. Keep the gate
/// but remove the `changed pill-inert` clear and the stranded-tip assertion fails.
#[test]
fn the_path_pill_is_inert_while_there_is_no_folder() {
    let app = boot();
    let copies = std::rc::Rc::new(std::cell::Cell::new(0u32));
    {
        let c = copies.clone();
        app.on_copy_path(move || c.set(c.get() + 1));
    }
    app.set_path_text("C:\\shoot".into());
    app.set_empty_state(true);
    app.set_welcome_open(true);
    hover(&app, 683.0, 22.0); // over the pill (its centre — see path_pill_click_copies_the_path_and_never_touches_the_grid)
    assert_eq!(
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainToolbar::pathtxt")
            .count(),
        1,
        "the pill STAYS MOUNTED — it names the folder, which is worth reading with zero shots"
    );
    click(&app, 683.0, 22.0, i_slint_core::items::PointerEventButton::Left);
    assert_eq!(copies.get(), 0, "no shot to copy ⇒ the click must not dispatch copy-path at all");
    assert!(!app.get_grid_open(), "no silent persisted preference flip");
    assert!(app.get_welcome_open(), "…and no invisible dismissal of the first-run panel");

    // L22: the pill can go inert UNDER the pointer (open a folder with no photos while hovering it).
    let tip = || app.global::<ui::Tip>().get_text().to_string();
    app.set_empty_state(false);
    hover(&app, 683.0, 22.0);
    assert!(!tip().is_empty(), "hovering the LIVE pill publishes its tip");
    app.set_empty_state(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert_eq!(
        tip(),
        "",
        "going inert mid-hover must clear the shared Tip channel, not strand this pill's string"
    );

    // …and with a folder open it is a live control again (v0.8.192: the control is copy-path).
    app.set_empty_state(false);
    hover(&app, 683.0, 22.0);
    click(&app, 683.0, 22.0, i_slint_core::items::PointerEventButton::Left);
    assert_eq!(copies.get(), 1, "with photos open the pill dispatches its copy");
}

/// v0.8.121 (Round-B fix F10 + F23g = audit A19): the title-bar Compare button's TWO gates, on the
/// real bar. Wave 1 (O2/Y55) rewrote its `enabled:` to the folder truth `count-all >= 2` and left
/// the predicate unguarded; wave 2 gated four sibling buttons on `modal-blocking` and skipped this
/// one, although its own body changes `current` behind the scrim — the reason Y42 blocked compare's
/// Tab/Space from the keyboard in the same commit.
///
/// The probe is `close-bar-menus()`: `IconBtn` runs `clicked => { if (root.enabled) { … } }`, so a
/// click that leaves the bar menus open is a click the `enabled:` binding refused. That measures the
/// binding without needing the Rust `toggle-compare` handler the rig cannot install.
///
/// FALSIFIER (L28): drop `root.count-all >= 2` from the button's `enabled:` and block 1 reddens;
/// drop `&& !root.modal-blocking` and block 3 reddens; drop `|| root.compare` and block 2b reddens
/// (a folder that shrank below 2 while comparing would trap the user in compare).
#[test]
fn the_compare_button_yields_to_the_folder_and_to_a_modal() {
    use i_slint_core::items::PointerEventButton::Left;
    let app = boot();
    // The left cluster's five 44px cells: Settings / Browse speed / Open / Selection / Compare.
    let compare_x = 198.0f32;
    let refused = |a: &ui::MainWindow| -> bool {
        a.set_sort_open(true);
        click(a, compare_x, 22.0, Left);
        a.get_sort_open() // still open ⇒ the click never reached the body
    };

    // ── (1) fewer than two shots: the marquee button is honestly dead ──
    app.set_confirm_kind(0);
    app.set_compare(false);
    app.set_count_all(1);
    assert!(refused(&app), "one shot cannot be compared with anything — the button must be inert");
    app.set_count_all(0);
    assert!(refused(&app), "…nor can an empty folder");

    // ── (2) two shots: live ──
    app.set_count_all(2);
    assert!(!refused(&app), "the folder truth is >= 2 shots, so the button works");

    // ── (2b) …and a folder that shrank below 2 while comparing can still toggle OFF ──
    app.set_count_all(1);
    app.set_compare(true);
    assert!(!refused(&app), "already comparing ⇒ the exit is always available");
    app.set_compare(false);

    // ── (3) v0.8.121 (F10): under a scrim-bearing modal it joins its four siblings ──
    app.set_count_all(5);
    ask_confirm(&app, ConfirmKind::EmptyRejected); // "Empty → Bin" — any scrim-bearing kind
    assert!(app.get_modal_blocking());
    assert!(
        refused(&app),
        "the panel this button drives changes `current` BEHIND the scrim — the same reason Y42 \\
         blocked compare's Tab/Space from the keyboard"
    );
    app.set_confirm_kind(0);
    app.set_sort_open(false);
}

/// v0.8.196 FIX TAIL (skeptic B, R1 — CONFIRMED) — **THE FILL STAYS INSIDE THE SHORTENED TRACK, IN
/// THE NEAR-FOLDER-EDGE STATE THAT REACHES IT.**
///
/// `browse_limits::step_cache_meter`'s `MIN_LEN` is a FRACTION (0.14) whose comment states the pixel value it
/// was tuned to produce: *"~8 px of the 62 px bar"*. The leaf takes 16 px off the TRACK, so the same
/// share is 5.6 px — and a `CacheBar`'s inner fill floors at its own 8 px height for ANY non-zero
/// fraction, so the short half painted **2.4 px past the meter's contracted 62 px cell**, which is
/// the very number the round's headline claim is about. Reachable on the first and last few shots of
/// every folder, i.e. the first thing a user sees after opening one on battery.
///
/// The round's containment row could not see it: it measured `h.size().width` on the **CacheBar**,
/// the parent, while its comment said "no fill may overflow" — and its fixture was deliberately
/// mid-folder, so no row in this file exercised the `MIN_LEN` state at all.
///
/// RED-FIRST — RUN, and the transcript is in §C.TAIL2. With the floor removed
/// (`lw: track-w * len-before`) the first failure is the RELEASED arm's LEFT-side assert, because
/// the loop runs `released` before `engaged`: the behind fill floors at its own 8 px height and is
/// anchored right inside a `lw` of `56 × 0.05 = 2.8` px, so it starts `8 − 2.8 = 5.20` px left of
/// the track. (The engaged arm's number is `40 × 0.05 = 2.0` ⇒ `6.00` px, which is what this line
/// quoted before v0.8.196 tail 2 — the right value under the wrong arm and the wrong assert.)
///
/// FALSIFIER (L28): drop `clip: true` from the track and this still passes (the geometry is the
/// claim, and clip is the belt); drop the `mf` floor and it reddens at every width in both postures.
#[test]
fn the_meter_fill_never_escapes_the_shortened_track() {
    let app = boot_meter();
    // The near-edge reading: a behind half far below the legible minimum, which is what `MIN_LEN`
    // exists to floor and what the leaf's 16 px made too small to be floored by a share.
    app.set_cache_len_before(0.05);
    app.set_cache_len_after(0.95);
    app.set_cache_frac_before(0.2);
    app.set_cache_frac_after(0.4);
    // v1.0 MERGE TAIL [B-O1]: BOTH anchors. The 8 px floor is the CacheMeter's own property and the
    // mac host mounts the same component, so a floor that held only in the left group would be a
    // claim about one platform written as a claim about the widget.
    for native in [false, true] {
        anchor(&app, native);
        for w in MOUNT_CHAIN_WIDTHS {
            app.window().set_size(slint::LogicalSize::new(w, 900.0));
            for (what, on) in [("released", false), ("engaged", true)] {
                app.set_efficiency_leaf(on);
                hover(&app, 600.0, 300.0);
                let m = meter_box(&app).unwrap_or_else(|| panic!("W {w}: the meter must be mounted"));
                let track: Vec<_> =
                    i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CacheMeter::track")
                        .collect();
                assert_eq!(track.len(), 1, "W {w} {what}: one track");
                let (tx, tw) = (track[0].absolute_position().x, track[0].size().width);
                assert!(tx >= m.0 - 0.01 && tx + tw <= m.0 + m.2 + 0.01, "W {w} {what}: track inside cell");
                // THE FILLS, which is what the round's row claimed to measure and did not.
                let fills: Vec<_> =
                    i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CacheBar::fill")
                        .collect();
                assert_eq!(fills.len(), 2, "W {w} {what}: both halves have a fill");
                for (i, f) in fills.iter().enumerate() {
                    let (fx, fw) = (f.absolute_position().x, f.size().width);
                    assert!(
                        fx >= tx - 0.01,
                        "W {w} {what}: fill {i} starts {:.2} px left of the track",
                        tx - fx
                    );
                    assert!(
                        fx + fw <= tx + tw + 0.01,
                        "W {w} {what}: the behind fill runs {:.2} px past the track",
                        fx + fw - (tx + tw)
                    );
                }
            }
    }
    }
    anchor(&app, false);
    app.set_efficiency_leaf(false);
}

/// v0.8.139 (R1, owner ruling + marked-up screenshot) [VD] — **THE CAPTION BUTTONS ARE WINDOWS
/// CAPTION BUTTONS.**
///
/// He circled the three window controls. On Windows they are full-height rectangles that tile
/// edge-to-edge into the top-right corner and whose hover fill paints the WHOLE cell. Falcon drew
/// them with `bar: true`, whose wash was then a 3px-inset rounded square at `Theme.radius` floating
/// inside the 44px cell — three little rounded tiles with gaps above, below and between, where the
/// convention is a continuous band. (That inset is 2px/4px in a 40px cell since v0.8.180's uniform
/// 4px-gap ruling; the 3px is the v0.7.2 era this ruling was made against, and it is left here as
/// history rather than restated as fact.)
///
/// THE MODE ALREADY EXISTED: `circle: false` is IconBtn's plain full-rect wash, which controls.slint
/// still describes in its own words as "the Windows-convention title-bar close". Combined with the
/// `radius: 0` these call sites already passed, the wash becomes the cell.
///
/// WHAT DID **NOT** CHANGE, measured here because the ruling could be misread as a layout change:
/// the cells were ALWAYS 44×44 and always tiled contiguously (spacing 0, padding-right 0, close
/// last), and IconBtn's TouchArea always filled its cell. So no glyph centre moves and NO HIT
/// TARGET GROWS — R1 is paint. The rows below pin the cells and then prove the routing, so a future
/// edit cannot quietly turn the caption band into three floating tiles again.
///
/// THE CLOSE EXCEPTION ("except close which upper right corner is naturally rounded by the window
/// corner") NEEDED NO CODE, and this row records why rather than leaving it folklore: `winroot`
/// clips every pixel to the 16px arc whenever the window is rounded, so the red fill is cut to the
/// window silhouette by the shell; when `chrome-square` is true the window really is square. A
/// hand-rolled top-right radius would have been a second, drifting copy of the window's corner.
///
/// FALSIFIER (L28): change a cell width off 44 or leave a gap and the tiling row reddens with the
/// measured rects; move the button layout ABOVE the drag TouchArea in the markup and the routing
/// rows redden — that ordering is the whole mechanism by which a caption press is not a window
/// drag.
///
/// v0.8.181 (pre-merge review) — block (5)'s falsifiers, NAMED, because until this round it had
/// none that could bite: it filtered on `y≈0 && cw≈44 && ch≈44` and asserted those three back.
/// Widen any of the six 40px application buttons in main_window.slint back to `width: 44px` and the
/// count assert reddens (`4 != 3`, with both rect lists printed). Give the caption row a
/// `padding-right` — the shape the v0.8.180 lead-in edit could plausibly have mirrored onto the
/// wrong end — and the right-edge-offset row reddens naming the measured distance. Move the cache
/// meter to the right of close and the rightmost-cluster assert reddens. All three are geometry
/// edits the old block would have passed.
#[test]
fn the_caption_buttons_are_windows_caption_buttons() {
    // ── (5) THE SHIPPED CELL RECTS, measured. Two window widths, because the cluster is anchored to
    //        the right edge by a stretch spacer and a width-dependent bug would hide at one size.
    let app = boot();
    app.set_empty_state(false);
    app.set_immersive(false);
    for w in [1200.0f32, 1401.0] {
        app.window().set_size(slint::LogicalSize::new(w, 900.0));
        hover(&app, w / 2.0, 400.0);
        // Every IconBtn in the title band, unfiltered — the "rightmost" claim below is only worth
        // anything if the cells it is measured against include the ones it must beat.
        let mut band: Vec<(f32, f32, f32, f32)> =
            i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "IconBtn")
                .map(|e| {
                    let p = e.absolute_position();
                    let s = e.size();
                    (p.x, p.y, s.width, s.height)
                })
                .filter(|(_, y, _, ch)| y.abs() < 0.01 && (ch - 44.0).abs() < 0.01)
                .collect();
        band.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        // The caption trio is the only 44-WIDE cluster in the band: v0.8.180 narrowed all six
        // bar-wash buttons to 40 so their wash could be a true 36px square inside a uniform 4px gap,
        // and left the caption cells edge-tiled at the Windows convention's 44. So "44 wide" IS the
        // trio's signature here, and the count is an expectation rather than a filter artefact.
        let cells: Vec<(f32, f32, f32, f32)> =
            band.iter().copied().filter(|(_, _, cw, _)| (cw - 44.0).abs() < 0.01).collect();
        assert_eq!(
            cells.len(),
            3,
            "at w={w} exactly three 44px full-height cells belong in the band — the caption trio \
             (every application button is 40 wide since v0.8.180). Got {cells:?} out of {band:?}"
        );
        let caption_cells = &cells[..];
        // …AND THEY ARE THE RIGHTMOST THREE. Nothing in this band sits to the right of the trio.
        assert_eq!(
            &band[band.len() - 3..],
            caption_cells,
            "at w={w} the caption trio must be the rightmost cluster in the band ({band:?})"
        );

        // v0.8.181 (pre-merge review): THESE ASSERTS USED TO RE-STATE THE FILTER. The block filtered
        // candidates on `y≈0 && cw≈44 && ch≈44` and then asserted those same three predicates back —
        // L28's vacuous `f(x) == f(x)`, which cannot fail by construction. What the trio's ruled
        // geometry actually claims (spec §7C) is contiguous 44px edge-tiling ending flush at the
        // window's right edge, and that is what is measured now: the count above, the rightmost
        // claim above, the right-edge offsets here, and the contiguity/flush pair below.
        for (_, y, cw, ch) in caption_cells.iter() {
            // L41: every cell edge on an even logical px relative to the band and to its own size.
            for (what, v) in [("top", *y), ("bottom", y + ch), ("width", *cw)] {
                assert!(
                    (v / 2.0 - (v / 2.0).round()).abs() < 0.001,
                    "at w={w} a caption cell's {what} = {v} is not even"
                );
            }
        }
        // THE X AXIS — the one v0.8.180 moved, and the one this block used to throw away with a
        // `let _ = x;`. It is pinned RIGHT-EDGE-RELATIVE and deliberately not as absolute-x
        // evenness: the cluster is right-anchored by a stretch spacer, so at an odd window width the
        // cells sit at odd x by construction (w=1401 puts minimize at 1269) and an evenness assert
        // would redden on a correct build. What IS invariant at every width is the distance from the
        // right edge: 132 / 88 / 44, i.e. three 44px cells tiled into the corner.
        for (k, (x, ..)) in caption_cells.iter().enumerate() {
            let from_right = w - x;
            let want = 44.0 * (3 - k) as f32;
            assert!(
                (from_right - want).abs() < 0.01,
                "at w={w} caption cell {k} starts {from_right}px from the right edge, not {want}"
            );
        }
        // CONTIGUOUS, AND FLUSH TO THE WINDOW'S RIGHT EDGE — no gaps between, none after close.
        for k in 1..3 {
            let gap = caption_cells[k].0 - (caption_cells[k - 1].0 + caption_cells[k - 1].2);
            assert!(
                gap.abs() < 0.01,
                "at w={w} there is a {gap}px gap between caption cells {} and {k}", k - 1
            );
        }
        let right = caption_cells[2].0 + caption_cells[2].2;
        assert!(
            (right - w).abs() < 0.01,
            "at w={w} the close cell ends at {right}, not at the window's right edge"
        );
    }

    // ── (6) THE ROUTING, WITH REAL EVENTS. A press at a caption cell's centre must reach THAT
    //        button and not the band-wide drag surface underneath it; a press on bare bar
    //        background must reach no button at all. This is the drag-exclusion property stated as
    //        behaviour rather than as arithmetic — the cells did not grow, so the risk R1 carries
    //        is a paint change that quietly re-orders the item tree.
    use std::cell::Cell;
    use std::rc::Rc;
    app.window().set_size(slint::LogicalSize::new(1200.0, 900.0));
    hover(&app, 600.0, 400.0);
    let hits: Rc<Cell<(u32, u32, u32)>> = Rc::new(Cell::new((0, 0, 0)));
    {
        let h = hits.clone();
        app.on_minimize_requested(move || { let mut v = h.get(); v.0 += 1; h.set(v); });
        let h = hits.clone();
        app.on_maximize_requested(move || { let mut v = h.get(); v.1 += 1; h.set(v); });
        let h = hits.clone();
        app.on_close_requested(move || { let mut v = h.get(); v.2 += 1; h.set(v); });
    }
    let btn = i_slint_core::items::PointerEventButton::Left;
    // Cell centres, from the right edge: close 1178, maximize 1134, minimize 1090.
    click(&app, 1200.0 - 22.0, 22.0, btn);
    assert_eq!(hits.get().2, 1, "a press in the close cell must reach close, not the drag surface");
    click(&app, 1200.0 - 66.0, 22.0, btn);
    assert_eq!(hits.get().1, 1, "a press in the maximize cell must reach maximize");
    click(&app, 1200.0 - 110.0, 22.0, btn);
    assert_eq!(hits.get().0, 1, "a press in the minimize cell must reach minimize");
    // …and the CORNER PIXEL of the close cell — the one the window's arc clips — still routes to
    // close, which is the half of the exception that a clip could plausibly have broken.
    click(&app, 1200.0 - 2.0, 2.0, btn);
    assert_eq!(hits.get().2, 2, "the close cell's corner must still be the close button");
    // Bare bar background (left of the caption cluster, right of the application buttons): no
    // caption callback may fire. If a cell had over-reached, this is where it would show.
    let before = hits.get();
    click(&app, 600.0, 22.0, btn);
    assert_eq!(hits.get(), before, "a press on the bar background must not reach a caption button");
}
// ─────────────────────────────────────────────────────────────────────────────
// v0.8.196 (EFFICIENCY WAVE 2, §C) — THE LEAF, INSIDE THE METER'S OWN FOOTPRINT.
//
// The owner's ruling was explicit about the geometry: *"shrink the length of this
// indicator so that the leaf can fit into the same exact width"*. So the claim
// these rows exist to pin is a NEGATIVE one — that the title bar did not move —
// plus the positive one that the glyph is really there and really inside.
// THE TITLE-BAR GEOMETRY CONTRACT (§5 of the round spec) is what would break
// silently: the 62 px cell, the 286/180 hudclip reservations, the 40x44 cells and
// the four tiers. Every pre-existing row in this file's title-bar battery passing
// unchanged is the other half of that evidence; these rows are the direct half.
// ─────────────────────────────────────────────────────────────────────────────

/// The meter's own box, or `None` when it is not mounted.
///
/// v1.0 MERGE TAIL [B-O1]: BY COMPONENT TYPE, not by `MainWindow::cmeter`. That id belongs to the
/// WINDOWS anchor alone — the macOS one is an anonymous `CacheMeter` in the right group — so every
/// leaf row below ran the Windows arm only, and hard-wiring the mac anchor to `leaf: false` (the
/// exact inverse of owner default L3, "ONE leaf … on both platforms") left the whole rig GREEN.
/// Measured, not argued: skeptic B ran that mutation. The type lookup answers from either host, the
/// two mount gates are mutually exclusive so it can never find two, and
/// `cache_meter_anchors_left_of_the_bell_on_mac_and_stays_left_on_windows` already uses it.
fn meter_box(app: &ui::MainWindow) -> Option<(f32, f32, f32, f32)> {
    let v: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "CacheMeter")
            .collect();
    assert!(v.len() < 2, "two cache meters mounted at once — the anchor gates are not exclusive");
    v.first().map(|h| {
        (h.absolute_position().x, h.absolute_position().y, h.size().width, h.size().height)
    })
}

/// v1.0 MERGE TAIL [B-O1]: the two anchors, driven as data. `false` is the Windows left-group host,
/// `true` the macOS right-group one (immediately left of the bell). The inset rides with it because
/// the band's origin depends on the sum, exactly as `hud_app` does it.
fn anchor(app: &ui::MainWindow, native: bool) {
    app.set_native_window_controls(native);
    app.set_titlebar_leading_inset(if native { 80.0 } else { 0.0 });
}

/// A title bar with the cache meter live and BOTH halves non-empty (the ordinary mid-folder
/// reading — a folder edge collapses one half and is a different, already-pinned shape).
fn boot_meter() -> ui::MainWindow {
    let app = boot_titlebar();
    app.set_cache_meter_show(true);
    app.set_cache_len_before(0.4);
    app.set_cache_len_after(0.6);
    app.set_cache_frac_before(0.9);
    app.set_cache_frac_after(0.3);
    app
}

/// §C — **THE LEAF COSTS THE TITLE BAR NOTHING.** The meter's outer box is byte-identical in
/// both postures at all four widths: same x, same y, same 62 px width, same height. What
/// changes is INSIDE it.
///
/// RED-FIRST — RUN. With the leaf's lead taken off the CELL instead of the track
/// (`width: self.meter-w + self.leaf-lead`) this reads
/// `W 1440: the meter's own box must not move when the leaf mounts: (202.0, 0.0, 78.0, 44.0) vs
/// (202.0, 0.0, 62.0, 44.0)`.
///
/// FALSIFIER (L28): change the `62px` literal in either direction and every width reddens; make
/// the leaf's mount `visible:` instead of `if` and the mount-count row below reddens (L4).
#[test]
fn the_efficiency_leaf_lives_inside_the_meters_own_62px_footprint() {
    let app = boot_meter();
    // v1.0 MERGE TAIL [B-O1]: BOTH anchors. Owner default L3 is "ONE leaf … on both platforms", and
    // until this loop existed the promise was measured on one of them.
    for native in [false, true] {
            anchor(&app, native);
        for w in MOUNT_CHAIN_WIDTHS {
            app.window().set_size(slint::LogicalSize::new(w, 900.0));
            hover(&app, 600.0, 300.0);
            app.set_efficiency_leaf(false);
            hover(&app, 600.0, 300.0);
            let released = meter_box(&app).unwrap_or_else(|| panic!("W {w}: the meter must be mounted"));
            assert_eq!(released.2, 62.0, "W {w}: the contract's 62 px cell");
            assert_eq!(
                i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CacheMeter::leafglyph")
                    .count(),
                0,
                // RESIDUE, RECORDED (mutation RUN, did NOT redden): spelling the mount as
                // `visible: root.efficiency-leaf` on an always-mounted glyph leaves this assert GREEN —
                // Slint's testing element query does not report an invisible element, so it cannot tell
                // `visible: false` from unmounted. The L4 guarantee therefore rests on the source
                // spelling (`if root.efficiency-leaf : leafglyph := …`), which is what this row's
                // FALSIFIER note above should be read as naming. Every other L4 row in this file shares
                // the limitation; it is stated here because this round is the one that measured it.
                "W {w}: RELEASED — the rig finds no leaf"
            );

            app.set_efficiency_leaf(true);
            hover(&app, 600.0, 300.0);
            let engaged = meter_box(&app).unwrap();
            assert_eq!(
                engaged, released,
                "W {w}: the meter's own box must not move when the leaf mounts"
            );
            let leaves: Vec<_> =
                i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CacheMeter::leafglyph")
                    .collect();
            assert_eq!(leaves.len(), 1, "W {w}: ENGAGED — exactly one leaf");
            let leaf = &leaves[0];
            // L41: an EVEN box. L46: an even mount origin on both axes, so the whole chain from the
            // bar cell down is on whole logical pixels and therefore whole device ones at 150%.
            assert_eq!(leaf.size().width, 12.0, "W {w}: the leaf box is even and ≤16");
            assert_eq!(leaf.size().height, 12.0, "W {w}");
            let (lx, ly) = (leaf.absolute_position().x, leaf.absolute_position().y);
            assert_eq!(lx, engaged.0, "W {w}: the leaf sits at the meter's LEADING edge");
            assert_eq!(ly % 2.0, 0.0, "W {w}: leaf y {ly} is off the even grid");
            // ── v1.0 MERGE TAIL [B-O1]: THE X GRID IS THE HOST'S, AND THE TWO HOSTS DIFFER. ────────
            // Sweeping the mac anchor for the first time is what surfaced this, and it is a REAL
            // asymmetry rather than a markup defect. The Windows anchor's origin is a CONSTANT — the
            // 2 px lead-in plus five 40 px cells, x = 202 — so it is even at every window width and
            // everything the layout hangs off it inherits that. The macOS anchor is RIGHT-anchored at
            // W − 102, so its origin is even iff the window's logical width is: at W = 1441 the meter
            // sits at 1339 and so does the leaf.
            //
            // No expression inside `CacheMeter` can fix that, and trunk already recorded the class:
            // v0.8.188's own L46 note (D26(b)) says a window whose LOGICAL width is not integral leaves
            // the parent width fractional and "no expression here can recover the device grid from it —
            // the compensating seam is Rust-side: snapping the window's PHYSICAL size before it becomes
            // a logical one. Not built this round." This is that residue reached from the right edge
            // instead of through a text-measured width.
            //
            // So the row pins what the MARKUP owns — the glyph takes its host's origin exactly, with an
            // even offset inside it — and pins the absolute even grid wherever the host's origin is
            // even, which is EVERY width on Windows and the even widths on macOS.
            assert_eq!(
                (lx - engaged.0) % 2.0,
                0.0,
                "W {w}: the leaf's offset inside the meter is odd — that IS a markup defect"
            );
            if !native {
                assert_eq!(
                    engaged.0 % 2.0,
                    0.0,
                    "W {w}: the Windows anchor's origin is a constant and must be even"
                );
            }
            if engaged.0 % 2.0 == 0.0 {
                assert_eq!(lx % 2.0, 0.0, "W {w}: leaf x {lx} is off the even grid");
                for (axis, v) in [("x", lx * OWNER_SF), ("y", ly * OWNER_SF)] {
                    assert_eq!(v, v.round(), "W {w}: leaf device {axis} {v} is not a whole pixel");
                }
            } else {
                // The odd-width macOS case. The vertical chain is still wholly ours, so it still holds.
                let dy = ly * OWNER_SF;
                assert_eq!(dy, dy.round(), "W {w}: leaf device y {dy} is not a whole pixel");
            }
    }
    }
    anchor(&app, false);
}

/// v1.0.0-rc TAIL (OWNER FIELD BUG) — **THE LEAF IS CENTRED ON THE METER'S ROW, NOT PARKED AT ITS
/// TOP-LEFT.** The owner reported the leaf rendering hard against the top-left of the 44 px cell
/// instead of sitting beside the bar, and he was right: `leafglyph` was a fixed-HEIGHT child of a
/// `HorizontalLayout`, which does not centre such a child on the cross axis, so it rendered at
/// `y = 0` while the two `CacheBar`s centre themselves explicitly. The markup's own comment claimed
/// the opposite ("the layout centres it on the 44 px row"), and
/// `the_efficiency_leaf_lives_inside_the_meters_own_62px_footprint` asserted only `ly % 2.0 == 0.0`
/// — which **0 satisfies**. That is the whole lesson: an even coordinate is not a centred one, and a
/// parity row cannot stand in for a placement row.
///
/// So this row measures the CENTRE, and measures it against the two things the leaf is supposed to
/// line up with — the meter's own box and the track beside it — rather than against a literal, so it
/// survives any future row height.
///
/// RED-FIRST — RUN, on the shipped markup before the fix
/// (`if root.leaf : leafglyph := LeafGlyph { width: root.leaf-box; height: root.leaf-box; }`):
/// `assertion \`left == right\` failed: W 1440 (win): the leaf must be centred on the meter's row`
/// / `left: 6.0` / `right: 22.0`. (v1.0.0-rc TAIL 3, verifier Y5: the doc used to paraphrase this
/// as "leaf centre 6 vs meter centre 22", which is not text any assert here emits — an L28 doc has
/// to be re-runnable, so it quotes the `assert_eq!` verbatim.)
///
/// FALSIFIER (L28): put the glyph back as a bare fixed-height layout child, or set `y: 0` on it
/// inside the wrapper, and the first assert reddens by exactly the 16 px the centring is worth.
#[test]
fn the_efficiency_leaf_is_centred_on_the_meters_own_row() {
    let app = boot_meter();
    for native in [false, true] {
        anchor(&app, native);
        for w in MOUNT_CHAIN_WIDTHS {
            app.window().set_size(slint::LogicalSize::new(w, 900.0));
            app.set_efficiency_leaf(true);
            hover(&app, 600.0, 300.0);
            let host = if native { "mac" } else { "win" };
            let meter = meter_box(&app).unwrap_or_else(|| panic!("W {w} ({host}): the meter must be mounted"));
            let leaves: Vec<_> =
                i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CacheMeter::leafglyph")
                    .collect();
            assert_eq!(leaves.len(), 1, "W {w} ({host}): exactly one leaf");
            let leaf = &leaves[0];
            let leaf_mid = leaf.absolute_position().y + leaf.size().height / 2.0;
            let meter_mid = meter.1 + meter.3 / 2.0;
            assert_eq!(
                leaf_mid, meter_mid,
                "W {w} ({host}): the leaf must be centred on the meter's row"
            );
            // …and on the TRACK it sits beside, which is what the owner actually looks at. The track
            // is the meter's other child and fills the same row, so this is a second, independent
            // reading of the same fact — it would still hold if the meter's own box ever grew padding.
            let tracks: Vec<_> =
                i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CacheMeter::track")
                    .collect();
            assert_eq!(tracks.len(), 1, "W {w} ({host}): exactly one track");
            let track_mid = tracks[0].absolute_position().y + tracks[0].size().height / 2.0;
            assert_eq!(leaf_mid, track_mid, "W {w} ({host}): the leaf and the bar share a centre line");
            // The centring must not have cost the even grid it was already on (L46): (44 − 12)/2 = 16.
            let ly = leaf.absolute_position().y;
            assert_eq!(ly % 2.0, 0.0, "W {w} ({host}): leaf y {ly} is off the even grid");
            let dy = ly * OWNER_SF;
            assert_eq!(dy, dy.round(), "W {w} ({host}): leaf device y {dy} is not a whole pixel");
            // And the structural lead is untouched — the cell is still the contract's 62 px, so the
            // wrapper bought the centring without buying a millimetre of title bar.
            assert_eq!(meter.2, 62.0, "W {w} ({host}): the contract's 62 px cell");
        }
    }
    anchor(&app, false);
}

/// §C — **THE TRACK SHORTENS BY EXACTLY LEAF + GAP, AND THE FILL STAYS INSIDE IT.** The bars are
/// what give way; the cell does not. Both postures, both halves, all four widths.
///
/// RED-FIRST — RUN. With the two `CacheBar` x offsets left at their v0.8.195 spellings (no
/// `parent.leaf-lead` term) this reads `W 1440: the behind bar starts under the leaf: 202 < 218`.
///
/// FALSIFIER (L28): drop `- self.leaf-lead` from `track-w` and the containment assert reddens with
/// a fill that runs past the meter's right edge.
#[test]
fn the_efficiency_leaf_shortens_the_meter_track_and_never_the_cell() {
    let app = boot_meter();
    let bars = |app: &ui::MainWindow| -> Vec<(f32, f32)> {
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "CacheBar")
            .map(|h| (h.absolute_position().x, h.size().width))
            .collect()
    };
    // v1.0 MERGE TAIL [B-O1]: BOTH anchors — see `meter_box`.
    for native in [false, true] {
        anchor(&app, native);
        for w in MOUNT_CHAIN_WIDTHS {
            app.window().set_size(slint::LogicalSize::new(w, 900.0));
            app.set_efficiency_leaf(false);
            hover(&app, 600.0, 300.0);
            let m = meter_box(&app).unwrap();
            let released = bars(&app);
            assert_eq!(released.len(), 2, "W {w}: both halves mounted (the fixture is mid-folder)");
            let track_released: f32 = released.iter().map(|b| b.1).sum();

            app.set_efficiency_leaf(true);
            hover(&app, 600.0, 300.0);
            let engaged = bars(&app);
            assert_eq!(engaged.len(), 2, "W {w}: both halves survive the leaf");
            let track_engaged: f32 = engaged.iter().map(|b| b.1).sum();
            // 12 px of leaf + a 4 px gap comes off the TRACK, and nothing else moves.
            assert!(
                (track_released - track_engaged - 16.0).abs() < 0.01,
                "W {w}: the track must shorten by exactly leaf + gap: {track_released} → {track_engaged}"
            );
            // …and the leading bar starts past the leaf rather than under it.
            assert!(
                engaged[0].0 >= m.0 + 16.0 - 0.01,
                "W {w}: the behind bar starts under the leaf: {} < {}",
                engaged[0].0,
                m.0 + 16.0
            );
            // CONTAINMENT, both postures: no fill may overflow the cell in either direction.
            for (what, set) in [("released", &released), ("engaged", &engaged)] {
                for (i, (x, bw)) in set.iter().enumerate() {
                    assert!(*x >= m.0 - 0.01, "W {w} {what}: bar {i} starts left of the cell ({x})");
                    assert!(
                        x + bw <= m.0 + m.2 + 0.01,
                        "W {w} {what}: bar {i} runs past the cell's right edge ({} > {})",
                        x + bw,
                        m.0 + m.2
                    );
                }
            }
    }
    }
    anchor(&app, false);
}

/// The Eco leaf's box in window space (`CacheMeter::leafglyph`), in the main window or the Mac's own title-bar window.
fn leaf_of<C: slint::ComponentHandle>(c: &C) -> Option<(f32, f32, f32, f32)> {
    let v: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_id(c, "CacheMeter::leafglyph").collect();
    assert!(v.len() < 2, "one leaf at most");
    v.first().map(|h| (h.absolute_position().x, h.absolute_position().y, h.size().width, h.size().height))
}
/// The cache meter's cell in window space, in the main window or the Mac's own title-bar window.
fn meter_of<C: slint::ComponentHandle>(c: &C) -> Option<(f32, f32, f32, f32)> {
    let v: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_type_name(c, "CacheMeter").collect();
    assert!(v.len() < 2, "one meter at most");
    v.first().map(|h| (h.absolute_position().x, h.absolute_position().y, h.size().width, h.size().height))
}

/// 7B (the owner, message 830, 5 December 2026: the Eco leaf stays on its own when the cache bar hides) and the owner's
/// message 852, 6 December 2026 ("the leaf always shows when eco is on, regardless of photo open or not"). With Eco in
/// effect and the bar hidden (over photos, or with no photo open: the title bar's gate reads Eco and the bar alone),
/// the leaf stays exactly where it stands beside the bar, on both anchors at all four widths and in the Mac's own
/// title-bar window: the meter's cell and the leaf keep their boxes, the bar's halves unmount, the pointer on the leaf
/// shows its explanation and the empty rest of the cell takes no hover. Eco not in effect: the meter goes with the bar,
/// as before. Nothing changes while the bar shows.
///
/// FALSIFIERS (run `libfix-red`, 5 December 2026, together, red): the mount gates back to `cache-meter-show &&
/// hudclip.ctrl-show` and the pointer area kept at the whole cell: "W 1440 (win anchor): the meter's cell stays where it
/// is" (left: None). Run `ecoleaf-red` on 1f3a7b2f (red): the gates' `cache-leaf-alone` term (no leaf with no photo
/// open): the same line.
#[test]
fn the_eco_leaf_stays_where_it_stands_when_the_cache_bar_hides() {
    use i_slint_backend_testing::ElementHandle as E;
    fn halves<C: slint::ComponentHandle>(c: &C) -> usize {
        E::find_by_element_type_name(c, "CacheBar").count()
    }
    let app = boot_meter();
    app.set_cache_meter_tip("Eco is on".into());
    for native in [false, true] {
        anchor(&app, native);
        let host = if native { "mac anchor" } else { "win anchor" };
        for w in MOUNT_CHAIN_WIDTHS {
            app.window().set_size(slint::LogicalSize::new(w, 900.0));
            app.set_efficiency_leaf(true);
            app.set_cache_meter_show(true);
            hover(&app, 600.0, 300.0);
            let (cell, leaf) = (meter_of(&app).expect("the bar shows"), leaf_of(&app).expect("Eco: the leaf"));
            assert_eq!(halves(&app), 2, "W {w} ({host}): the bar's two halves");
            // The bar hides (over photos or with none open): the leaf alone.
            app.set_cache_meter_show(false);
            hover(&app, 600.0, 300.0);
            assert_eq!(meter_of(&app), Some(cell), "W {w} ({host}): the meter's cell stays where it is");
            assert_eq!(leaf_of(&app), Some(leaf), "W {w} ({host}): the leaf stays exactly where it stands beside the bar");
            assert_eq!(halves(&app), 0, "W {w} ({host}): the bar's halves hide");
            // Its explanation under the pointer: on the leaf, and not over the empty rest of the cell.
            hover(&app, leaf.0 + leaf.2 / 2.0, leaf.1 + leaf.3 / 2.0);
            assert!(app.get_cache_meter_hover(), "W {w} ({host}): the pointer on the leaf shows its explanation");
            hover(&app, cell.0 + cell.2 - 8.0, cell.1 + cell.3 / 2.0);
            assert!(!app.get_cache_meter_hover(), "W {w} ({host}): the empty rest of the cell takes no hover");
            // Eco not in effect: nothing there.
            app.set_efficiency_leaf(false);
            hover(&app, 600.0, 300.0);
            assert_eq!(meter_of(&app), None, "W {w} ({host}): no Eco, no bar: no meter");
        }
    }
    anchor(&app, false);
    // The Mac's own title-bar window (`MacToolbarWindow`, fed `toolbar-state`).
    for width in [960.0f32, 1280.0, 1920.0] {
        let app = hud_app(width, true);
        app.set_efficiency_leaf(true);
        let bar = ui::MacToolbarWindow::new().unwrap();
        bar.set_host_width(width);
        bar.set_state(app.get_toolbar_state());
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        let (cell, leaf) = (meter_of(&bar).expect("the bar shows"), leaf_of(&bar).expect("Eco: the leaf"));
        assert_eq!(halves(&bar), 2, "W {width} (Mac window): the bar's two halves");
        app.set_cache_meter_show(false);
        bar.set_state(app.get_toolbar_state());
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        assert_eq!(meter_of(&bar), Some(cell), "W {width} (Mac window): the meter's cell stays where it is");
        assert_eq!(leaf_of(&bar), Some(leaf), "W {width} (Mac window): the leaf stays exactly where it stands");
        assert_eq!(halves(&bar), 0, "W {width} (Mac window): the bar's halves hide");
        app.set_efficiency_leaf(false);
        bar.set_state(app.get_toolbar_state());
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        assert_eq!(meter_of(&bar), None, "W {width} (Mac window): no Eco, no bar: nothing there");
    }
}

/// Codex review 169: with the pointer resting on the Eco leaf alone, the bar appears under it: the pointer stays inside
/// the same pointer area (`CacheMeter.cmta`, which grows from the leaf to the whole cell), so no `changed has-hover`
/// fires; the tooltip's anchor follows the bar to the cell's centre all the same, and back to the leaf when the bar
/// hides again with the pointer still on the leaf. Both anchors of the main window, and the Mac's own title-bar window
/// through its relay callback (`meter-hover`, which `mac_experiment_native.rs` forwards to the main window).
///
/// FALSIFIER (run `libfix-bar-red` on b43ec2d6, red): no republication on `bar-shown`: "W 1440 (win anchor): the bar
/// appears under the resting pointer: the tooltip centres on the bar (208 against 233)", the leaf's centre kept.
#[test]
fn the_meter_tooltip_follows_the_bar_appearing_and_hiding_under_a_resting_pointer() {
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    let app = boot_meter();
    app.set_cache_meter_tip("Eco is on".into());
    app.window().set_size(slint::LogicalSize::new(1440.0, 900.0));
    app.set_efficiency_leaf(true);
    for native in [false, true] {
        anchor(&app, native);
        let host = if native { "mac anchor" } else { "win anchor" };
        // The leaf alone, the pointer brought to rest on it.
        app.set_cache_meter_show(false);
        hover(&app, 600.0, 300.0);
        let (cell, leaf) = (meter_of(&app).expect("the leaf alone"), leaf_of(&app).expect("Eco: the leaf"));
        let on_leaf = leaf.0 + leaf.2 / 2.0;
        hover(&app, on_leaf, leaf.1 + leaf.3 / 2.0);
        assert!(app.get_cache_meter_hover() && near(app.get_cache_meter_cx(), on_leaf),
            "W 1440 ({host}): the pointer on the leaf: its tooltip over the leaf ({} against {on_leaf})", app.get_cache_meter_cx());
        // The bar appears under the resting pointer.
        app.set_cache_meter_show(true);
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        assert_eq!(meter_of(&app), Some(cell), "W 1440 ({host}): the meter's cell stays where it is");
        assert!(app.get_cache_meter_hover() && near(app.get_cache_meter_cx(), cell.0 + cell.2 / 2.0),
            "W 1440 ({host}): the bar appears under the resting pointer: the tooltip centres on the bar ({} against {})",
            app.get_cache_meter_cx(), cell.0 + cell.2 / 2.0);
        // And the bar hides again, the pointer still on the leaf.
        app.set_cache_meter_show(false);
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        assert!(app.get_cache_meter_hover() && near(app.get_cache_meter_cx(), on_leaf),
            "W 1440 ({host}): the bar hides under the resting pointer: the tooltip back over the leaf ({} against {on_leaf})",
            app.get_cache_meter_cx());
        hover(&app, 600.0, 300.0);
    }
    anchor(&app, false);
    // The Mac's own title-bar window: what its relay callback says.
    let app = hud_app(1280.0, true);
    app.set_efficiency_leaf(true);
    app.set_cache_meter_show(false);
    let bar = ui::MacToolbarWindow::new().unwrap();
    bar.set_host_width(1280.0);
    bar.set_state(app.get_toolbar_state());
    let said = std::rc::Rc::new(std::cell::Cell::new((false, 0.0f32)));
    let relay = said.clone();
    bar.on_meter_hover(move |h, x, _| relay.set((h, x)));
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    let (cell, leaf) = (meter_of(&bar).expect("the leaf alone"), leaf_of(&bar).expect("Eco: the leaf"));
    let on_leaf = leaf.0 + leaf.2 / 2.0;
    bar.window().dispatch_event(slint::platform::WindowEvent::PointerMoved {
        position: slint::LogicalPosition::new(on_leaf, leaf.1 + leaf.3 / 2.0),
    });
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(said.get().0 && near(said.get().1, on_leaf), "Mac window: the pointer on the leaf: {:?} against {on_leaf}", said.get());
    app.set_cache_meter_show(true);
    bar.set_state(app.get_toolbar_state());
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(said.get().0 && near(said.get().1, cell.0 + cell.2 / 2.0),
        "Mac window: the bar appears under the resting pointer: the relay says the bar's centre ({:?} against {})", said.get(),
        cell.0 + cell.2 / 2.0);
    app.set_cache_meter_show(false);
    bar.set_state(app.get_toolbar_state());
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(said.get().0 && near(said.get().1, on_leaf),
        "Mac window: the bar hides under the resting pointer: the relay says the leaf's centre ({:?} against {on_leaf})", said.get());
}

#[test]
fn full_mac_toolbar_geometry_matches_the_inline_shared_bar() {
    use i_slint_backend_testing::ElementHandle as E;
    for mac in [false, true] {
        for width in [960., 1280., 1920.] {
            let app = hud_app(width, mac);
            let bar = ui::MacToolbarWindow::new().unwrap();
            bar.set_state(app.get_toolbar_state());
            bar.set_host_width(width);
            bar.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(width-1., 43.) });
            i_slint_core::properties::ChangeTracker::run_change_handlers();
            for name in ["hudclip", "hudrow", "pathtxt", "astpath", "barrule"] {
                let id = format!("MainToolbar::{name}");
                let a = E::find_by_element_id(&app, &id).next().unwrap();
                let b = E::find_by_element_id(&bar, &id).next().unwrap();
                assert_eq!(a.absolute_position(), b.absolute_position(), "{id} mac={mac} width={width}");
                assert_eq!(a.size(), b.size(), "{id} size mac={mac} width={width}");
            }
        }
    }
}

/// 2026-09-25 (owner: option 1 with "Option 1 + 2 pt"). The Mac title-bar toolbar is sized to
/// AppKit's measured title bar, 38 pt in the compact toolbar style. In full04-3 a 44 pt surface in
/// that 38 pt title bar lost its top 6 pt. At 38, every bar button is a 34 pt cell whose hover
/// square is 30×30 and centred on the bar's middle. The status chips centre there too. The bell's
/// badge keeps its place above the bell glyph, and the bell's cell ends 2 pt before the window
/// edge. At 44 the cells are the Windows 40 pt with 36 pt squares. The squares' 10 pt radius is a
/// formula on `barwash` (12 × side / 36, rounded to even) that the rig cannot read; the owner
/// judges it on the Mac.
/// FALSIFIER: restore `height: 44px` in MacToolbarWindow and every row at 38 fails. Restore
/// `width: 40px` on the bar buttons and the cell and square rows fail. Restore `y: 9px` on the
/// badge and the badge row fails. Restore `padding-right: 0px` and the edge row fails.
#[test]
fn mac_title_bar_toolbar_fits_the_measured_title_bar() {
    use i_slint_backend_testing::ElementHandle as E;
    let width = 1280.;
    let app = hud_app(width, true);
    app.set_notif_unread(1);
    let bar = ui::MacToolbarWindow::new().unwrap();
    bar.set_state(app.get_toolbar_state());
    bar.set_host_width(width);
    for (h, cell, side) in [(38.0f32, 34.0f32, 30.0f32), (44., 40., 36.)] {
        bar.set_host_height(h);
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        let cells: Vec<_> = E::find_by_element_type_name(&bar, "IconBtn").collect();
        assert_eq!(cells.len(), 6, "five left buttons and the bell at h={h}");
        for c in &cells {
            assert_eq!(c.size(), slint::LogicalSize::new(cell, h), "bar button cell at h={h}");
        }
        let washes: Vec<_> = E::find_by_element_id(&bar, "IconBtn::barwash").collect();
        assert_eq!(washes.len(), 6, "every bar button has its hover square at h={h}");
        for w in &washes {
            assert_eq!(w.size(), slint::LogicalSize::new(side, side), "the hover square stays square at h={h}");
            assert_eq!(w.absolute_position().y + side / 2., h / 2., "the hover square is centred on the bar at h={h}");
        }
        let row = E::find_by_element_id(&bar, "MainToolbar::hudrow").next().expect("the status chips are mounted");
        let row_mid = row.absolute_position().y + row.size().height / 2.;
        assert!((row_mid - h / 2.).abs() <= 1., "status chips centred within 1 pt at h={h}: {row_mid}");
        let badge = E::find_by_element_id(&bar, "MainToolbar::unreadbadge").next().expect("the unread badge is mounted");
        assert_eq!(badge.absolute_position().y, (h - 16.) / 2. - 5., "badge 5 pt above the bell glyph at h={h}");
        assert!(badge.absolute_position().y + badge.size().height <= h, "badge inside the bar at h={h}");
        let bell = cells.iter().max_by(|a, b| a.absolute_position().x.total_cmp(&b.absolute_position().x)).unwrap();
        assert_eq!(bell.absolute_position().x + bell.size().width, width - 2., "the bell's cell ends 2 pt before the edge at h={h}");
    }
}

#[test]
fn full_mac_toolbar_uses_owner_actions_and_original_key_handler() {
    use slint::platform::{Key, WindowEvent as W};
    use std::{rc::Rc, cell::RefCell};
    let app = hud_app(1280., true);
    app.set_is_mac(true);
    let bar = ui::MacToolbarWindow::new().unwrap();
    bar.set_state(app.get_toolbar_state());
    let aw = app.as_weak();
    bar.on_action(move |a,x,y| { aw.unwrap().invoke_toolbar_action(a,x,y); });
    let aw = app.as_weak();
    bar.on_forward_key(move |e,p| { aw.unwrap().invoke_toolbar_key(e,p); });
    let calls = Rc::new(RefCell::new(Vec::new()));
    let c = calls.clone(); app.on_key_typed(move |s, _| c.borrow_mut().push(s.to_string()));
    let full = Rc::new(std::cell::Cell::new(0));
    let f = full.clone(); app.on_toggle_fullscreen(move || f.set(f.get()+1));
    bar.window().dispatch_event(W::KeyPressed { text: "f".into() });
    bar.window().dispatch_event(W::KeyReleased { text: "f".into() });
    assert_eq!(&*calls.borrow(), &["f"], "F takes the normal rebindable Rust route once");
    bar.window().dispatch_event(W::KeyPressed { text: Key::Control.into() });
    bar.window().dispatch_event(W::KeyPressed { text: Key::Meta.into() });
    bar.window().dispatch_event(W::KeyPressed { text: "f".into() });
    bar.window().dispatch_event(W::KeyReleased { text: "f".into() });
    bar.window().dispatch_event(W::KeyReleased { text: Key::Meta.into() });
    bar.window().dispatch_event(W::KeyReleased { text: Key::Control.into() });
    assert_eq!(full.get(), 1, "modifier-bearing shortcut survives cross-surface forwarding");
    assert_eq!(calls.borrow().len(), 1, "modified F does not also run plain F");
    let before = app.get_grid_open();
    bar.invoke_action("grid".into(), 0., 44.);
    assert_eq!(app.get_grid_open(), !before);
    bar.invoke_action("folders".into(), 160., 44.);
    assert!(app.get_folders_panel_open(), "the Mac toolbar's folder icon opens the Folders panel");
    bar.invoke_action("folders".into(), 160., 44.);
    assert!(!app.get_folders_panel_open(), "and closes it");
    ask_confirm(&app, ConfirmKind::CopyPicks);
    bar.invoke_action("folders".into(), 160., 44.);
    assert!(!app.get_folders_panel_open(), "a stale toolbar snapshot cannot bypass the live modal guard");
}

#[test]
fn native_toolbar_inset_reflows_stage_and_keeps_popup_content_coordinates() {
    let app = hud_app(1280., true);
    app.set_mac_experiment_host(true);
    app.set_native_toolbar_inset(44.);
    hover(&app, 600., 300.);
    let stage_h = app.get_stage_h();
    for overlap in [0., 12., 44.] {
        app.set_native_toolbar_inset(overlap);
        hover(&app, 600., 300.);
        assert_eq!(app.get_content_top(), overlap);
        assert_eq!(app.get_stage_h(), stage_h + 44. - overlap, "no duplicate native toolbar row");
        app.invoke_toolbar_action("sort".into(), 160., overlap);
        assert_eq!(app.get_sort_menu_y(), 3.);
        app.set_sort_open(false);
    }
    app.set_immersive(true);
    assert_eq!(app.get_content_top(), 0.);
    app.set_immersive(false);
    app.set_mac_experiment_host(false);
    app.set_native_toolbar_inset(0.);
    assert_eq!(app.get_content_top(), 44., "ordinary Windows/Mac geometry ignores native experiment measurements");
}

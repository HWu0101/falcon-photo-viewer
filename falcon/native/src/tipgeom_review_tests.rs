// The tipgeom rig's rows for one surface. The Review panel: rows and tiles, selection gestures, rating filter, hover
// preview, its scroll bar, the jump list. A child of `tipgeom_tests.rs`, which holds `boot()`, the fixtures and the
// helpers more than one surface shares. The one import is `use super::*;`: an explicit `use crate::test_rig::...` would
// swap the parent's `click`, `frame` and `wheel` for test_rig's different functions of the same names.
use super::*;

/// R3: the Review panel holds its tile through a landing that keeps the photo on screen and the order, by
/// the real list `review_selection::step_selection` makes, and scrolls by a row only if the tile moved one. A new photo
/// or a re-sort keeps today's recentre.
///
/// FALSIFIER (L28): in `sel_hold_start`, drop `last_sel_view.set((true, gen_now));`: the first delete
/// recentres. Drop `!kept.same_photo`: the Del row stops recentring. In `sel_hold_finish`, drop the
/// row shift: the tile leaves its place when tiles above it go. Drop the `sel_vp_prog` write or the
/// nonce: the panel's own write reads as the person's scroll, or never reaches the panel.
#[test]
fn the_review_panel_holds_its_tile_through_a_landing() {
    use crate::review_rows::{SEL_GRID_PAD_TOP, SEL_ROW_PITCH};
    use crate::review_selection::{sel_hold_finish, sel_hold_start, test_step_selection as step_selection};
    use crate::tick::FastCache;
    use slint::Model;
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    let app = boot();
    app.set_sel_open(true);
    app.set_sel_rating_filter(-1);
    app.set_sel_vp_h(600.0);
    let mut list = numbered_photos(80);
    let rig = LandingRig::new(1);
    let cache = RefCell::new(FastCache::new());
    let film = crate::Film::new();
    let thumb_gen = Cell::new(0u64);
    let (thumb_req, _rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
    let (ratings, marks) = (RefCell::new(Vec::new()), RefCell::new(Vec::new()));
    let filter_mode = Cell::new(0i32); // Reviewed: every photo below is rated, so all are in the list
    let sel_gen = Cell::new(7u64);
    let select = RefCell::new(crate::support::SelectSet::default());
    let select_gen = Cell::new(0u64);
    let last_sel_key = Cell::new((u64::MAX, i32::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX));
    let last_count_key = Cell::new((u64::MAX, u64::MAX, u64::MAX, u64::MAX));
    let last_out_key = Cell::new((u64::MAX, u64::MAX, u64::MAX, i32::MIN, i32::MIN, i32::MIN, i32::MIN));
    let sel_rated_sig = Cell::new((0i32, 0u64));
    let last_sel_log = Cell::new((i32::MIN, i32::MIN, usize::MAX, usize::MAX, usize::MAX, i32::MIN, u64::MAX));
    let last_sel_view = Cell::new((false, u64::MAX));
    let sel_vp_prog: Cell<Option<crate::support::PanelMemo>> = Cell::new(None);
    let sel_model = slint::VecModel::<ui::SelTileRow>::default();
    let rot = crate::RotState::new(false);
    let cloud: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let fast_gen = Cell::new(0u64);
    // The step's memory: the panel's list lives there (the model holds only the rows near the view).
    let memo = RefCell::new(crate::review_selection::SelCache::default());
    // The folder the list was last made for (the list is places in it).
    let shown: RefCell<Vec<crate::Shot>> = RefCell::new(Vec::new());
    let run = |shots: &[crate::Shot], c: usize, generation: u64| {
        *ratings.borrow_mut() = vec![1; shots.len()];
        *marks.borrow_mut() = vec![0u8; shots.len()];
        let plan = crate::support::plan_from_shots(shots);
        step_selection(
            &app, c, shots.len(), generation, shots, &plan, &ratings, &marks, &filter_mode, &sel_gen, &select,
            &select_gen, &cache, &fast_gen, &film, &thumb_gen, &thumb_req, &last_sel_key, &last_count_key,
            &last_out_key, &sel_rated_sig, &last_sel_log, &last_sel_view, &sel_vp_prog, &sel_model,
            &rot, &cloud, &memo, &|_: &std::path::Path, _: &std::collections::HashSet<std::ffi::OsString>| crate::support::CopyCountListing::default(),
        );
        *shown.borrow_mut() = shots.to_vec();
    };
    // The tile's height on screen, from the list the step really made.
    let tile_y = |name: &str| {
        let memo = memo.borrow();
        let place = memo.list().iter().position(|&photo| shown.borrow()[photo].name == name).expect("in the list");
        memo.lay().tile_top(memo.lay().row_of(place).0) + app.get_sel_vp_y()
    };
    // The tick after a landing, in the tick's order, with the panel's `changed scroll-seq` mirror.
    let land = |list: &[crate::Shot], new: &[crate::Shot], start: usize| {
        let kept = rig.land(&app, list, new, start, &[]);
        let generation = rig.folder_gen.get();
        let hold = kept.as_ref().and_then(|k| sel_hold_start(&app, k, generation, &last_sel_view, memo.borrow().list()));
        sel_vp_prog.set(None);
        run(new, start, generation);
        if let Some(hold) = hold {
            let memo = memo.borrow();
            sel_hold_finish(&app, hold, memo.list(), memo.lay(), &sel_vp_prog);
        }
    };
    run(&list, 1, rig.folder_gen.get());
    assert!(memo.borrow().lay().rows() >= 30, "two to a row, and enough to scroll: {}", memo.borrow().lay().rows());
    let columns = if sel_model.row_data(0).unwrap().has_b { 2 } else { 1 };
    let scrolled = -(SEL_GRID_PAD_TOP + 10.0 * SEL_ROW_PITCH + 5.0);
    app.set_sel_vp_y(scrolled);
    let top_tile = format!("HWU_{:04}", 10 * columns);
    let place = tile_y(&top_tile);
    let at_place = || (tile_y(&top_tile) - place).abs() < 0.01;
    let seq = app.get_sel_scroll_seq();
    // Three tiles in view go: nothing moves above them.
    for offset in [3, 5, 4] {
        let deleted = format!("HWU_{:04}", 10 * columns + offset);
        let new = without(&list, &[deleted.as_str()]);
        let start = crate::support::land_by_photo(&list, *rig.current.borrow(), &new, &[]);
        land(&list, &new, start);
        assert_eq!(new[start].name, "HWU_0001", "{deleted}: on the same photo");
        assert_eq!(app.get_sel_scroll_seq(), seq, "{deleted}: the panel isn't told to scroll");
        assert!(at_place(), "{deleted}: the same tile, in the same place");
        list = new;
    }
    // As many tiles as a row hold go from above the view: the tile moves up a row, and the scroll with it.
    let above: Vec<String> = (0..columns).map(|i| format!("HWU_{:04}", 3 + i)).collect();
    let above: Vec<&str> = above.iter().map(String::as_str).collect();
    let new = without(&list, &above);
    let start = crate::support::land_by_photo(&list, *rig.current.borrow(), &new, &[]);
    land(&list, &new, start);
    list = new;
    assert_eq!(app.get_sel_scroll_seq(), seq.wrapping_add(1), "told to scroll, once");
    let wrote = app.get_sel_scroll_y();
    assert_eq!(wrote, scrolled + SEL_ROW_PITCH);
    assert_eq!(sel_vp_prog.get().map(|m| m.target), Some(wrote), "the step declares its write");
    app.set_sel_vp_y(wrote); // the panel's mirror
    assert!(at_place(), "the same tile, in the same place");
    // Del on the photo on screen: a new photo, so today's recentre on it runs.
    let seq = app.get_sel_scroll_seq();
    let new = without(&list, &["HWU_0001"]);
    let start = crate::support::land_by_photo(&list, *rig.current.borrow(), &new, &[]);
    land(&list, &new, start);
    list = new;
    assert_eq!(list[start].name, "HWU_0002");
    assert_eq!(app.get_sel_scroll_seq(), seq.wrapping_add(1), "the panel is told once");
    let recentred = memo.borrow().lay().recenter(start / columns, app.get_sel_vp_h());
    assert_eq!(app.get_sel_scroll_y(), recentred, "it recentres on the next photo, as today");
    app.set_sel_vp_y(scrolled);
    // A re-sort: today's recentre again.
    let seq = app.get_sel_scroll_seq();
    let reversed: Vec<crate::Shot> = list.iter().rev().cloned().collect();
    let start = reversed.iter().position(|s| s.name == "HWU_0002").unwrap();
    land(&list, &reversed, start);
    assert_eq!(app.get_sel_scroll_seq(), seq.wrapping_add(1), "a re-sort recentres");
    app.set_sel_open(false);
}

/// v0.8.62 (owner ruling 2): the A/B drop zones centre on the VISIBLE STAGE — the
/// window-centred anchors sat ~dock-w/2 left of the photos' centre with the grid dock
/// open. The owner's example values: W=1400, dock 392 → centre 896; dock closed → 700.
/// The anchor binding is LIVE off stage-w (the [dock | stage] layout resolves it), so a
/// splitter resize mid-drag re-anchors the zones; drop-zone-at reads the same anchors,
/// so the drag hit-test agrees with the drawn zones by construction — a glide onto the
/// NEW stage centre registers zone A and the OLD window centre is dead. The full-window
/// dim + capturing blocker deliberately STAY window-sized (input must die everywhere,
/// the dock included — the press over the dock proves it); only the zone anchors move.
#[test]
fn drop_zones_centre_on_the_visible_stage() {
    use i_slint_core::input::MouseEvent;
    use i_slint_core::items::PointerEventButton;
    use i_slint_core::lengths::LogicalPoint;

    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    app.set_motion_ui(false);
    app.set_sel_dragging(true);
    hover(&app, 600.0, 300.0); // mount the drag overlay + solve the layout
    let zone_xs = |app: &ui::MainWindow| -> Vec<f32> {
        let mut xs: Vec<f32> =
            i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "DropZone")
                .map(|z| z.absolute_position().x)
                .collect();
        assert_eq!(xs.len(), 2, "both A/B zones mount during a drag");
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        xs
    };
    let near = |got: &[f32], want_centre: f32, label: &str| {
        // A sits left of the centre by gap+width, B right of it by the gap (184px zones, 14px gaps)
        let want = [want_centre - 14.0 - 184.0, want_centre + 14.0];
        assert!(
            (got[0] - want[0]).abs() < 0.5 && (got[1] - want[1]).abs() < 0.5,
            "{label}: zones at {got:?}, want {want:?}"
        );
    };
    // dock closed: the stage IS the window → centre 700
    near(&zone_xs(&app), 700.0, "dock closed");
    // dock open: visible stage [392, 1400] → centre 896 (the owner's example)
    app.set_grid_open(true);
    hover(&app, 600.0, 300.0);
    near(&zone_xs(&app), 896.0, "dock open");
    // splitter mid-drag: a 264-wide dock → centre (1400+264)/2 = 832 — the binding is LIVE
    app.set_grid_dock_w(264.0);
    hover(&app, 600.0, 300.0);
    near(&zone_xs(&app), 832.0, "splitter resize while dragging");
    // hit-test agreement, driven through the capturing blocker: press over the DOCK (the
    // full-window overlay must own that input too), glide onto the NEW A centre → zone A;
    // glide to the OLD window-centred A position → dead; release there → clean no-drop end.
    let dropped: std::rc::Rc<std::cell::Cell<bool>> = std::rc::Rc::new(std::cell::Cell::new(false));
    let d = dropped.clone();
    app.on_sel_to_compare(move |_, _| d.set(true));
    // stage-h at 900 = 754 → drop-y 44 + (754−224)/2 = 309 → zone mid-y 421
    let w = i_slint_core::window::WindowInner::from_pub(app.window());
    w.process_mouse_input(MouseEvent::Pressed {
        position: LogicalPoint::new(100.0, 421.0),
        button: PointerEventButton::Left,
        click_count: 1,
        touch_finger_id: 0,
    });
    w.process_mouse_input(MouseEvent::Moved {
        position: LogicalPoint::new(832.0 - 14.0 - 92.0, 421.0), // the NEW A centre (634+92)
        touch_finger_id: 0,
    });
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert_eq!(app.get_sel_drag_zone(), 0, "a glide onto the stage-centred A must register");
    w.process_mouse_input(MouseEvent::Moved {
        position: LogicalPoint::new(594.0, 421.0), // the OLD window-centred A centre (502+92)
        touch_finger_id: 0,
    });
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert_eq!(
        app.get_sel_drag_zone(),
        -1,
        "the old window-centred anchor must be DEAD once the zones follow the stage"
    );
    w.process_mouse_input(MouseEvent::Released {
        position: LogicalPoint::new(594.0, 421.0),
        button: PointerEventButton::Left,
        click_count: 1,
        touch_finger_id: 0,
    });
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(!app.get_sel_dragging(), "release finalises the drag through the blocker");
    assert!(!dropped.get(), "a release over no zone must not send a compare");
    app.set_grid_open(false);
}

// ─────────────────────────────────────────────────────────────────────────────
// v0.8.84: POSITIONED tips. The Tip channel gains `cy` — 0 is the SENTINEL
// (title-bar tip, the pre-existing contract) and > 0 is a positioned host's
// window-space top edge. The first positioned host is the Selection panel's
// compact "XMP sync" toggle (the v0.8.71 round found the text/cx-only channel
// couldn't reach it: the renderer was hard-pinned at y 47). These tests pin
// BOTH paths on the real MainWindow: the sentinel byte-identity (y == 47
// exactly while cy is 0), the positioned geometry (adjacent BELOW the Rated
// row, inside the window, the shared x-clamp riding the new path), the
// latch/equality-guard semantics including the stale-cy A→B race, and the
// L18-style leave-path enumeration (unhover / host handover / click / panel
// close under the pointer / the immersive edge). The renderer frame reads
// through the root tip-x/y/w/h mirrors (the tiplayer is an anonymous
// window-root Rectangle — type-name lookup can't reach it).
// ─────────────────────────────────────────────────────────────────────────────

/// The Selection XMP toggle's ToggleTrack (the shared 46×26 pill) — the only one
/// mounted while Settings/welcome/loading stay closed. Returns (centre, top-left,
/// size) in window coordinates.
fn xmp_track(app: &ui::MainWindow) -> ((f32, f32), (f32, f32), (f32, f32)) {
    let tracks: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "ToggleTrack")
            .collect();
    assert_eq!(tracks.len(), 1, "the Selection XMP toggle is the only mounted ToggleTrack");
    let p = tracks[0].absolute_position();
    let s = tracks[0].size();
    ((p.x + s.width / 2.0, p.y + s.height / 2.0), (p.x, p.y), (s.width, s.height))
}

/// cy unset → the renderer's y is EXACTLY the pre-v0.8.84 contract (the literal
/// 47px title-bar line) and the x-clamp is the untouched formula — the sentinel
/// path's byte-identity pin for every pre-existing host.
#[test]
fn tip_sentinel_path_renders_at_47_exactly() {
    let app = boot();
    hover(&app, 22.0, 22.0); // the Settings IconBtn (leftmost 44px cell)
    let tip = app.global::<ui::Tip>();
    assert_eq!(tip.get_text(), "Settings");
    assert_eq!(tip.get_cy(), 0.0, "no sentinel host ever writes cy");
    assert_eq!(app.get_tip_y(), 47.0, "cy 0 => the literal 47px title-bar line");
    let w = app.get_tip_w();
    let want_x = (22.0f32 - w / 2.0).min(1200.0 - w - 3.0).max(3.0);
    assert!(
        (app.get_tip_x() - want_x).abs() < 0.5,
        "the pre-existing x-clamp is untouched (got {}, want {want_x})",
        app.get_tip_x()
    );
}

/// The positioned path at the panel's one real geometry: the pill anchors off the
/// host TouchArea's OWN coordinates (no hand offsets), lands adjacent BELOW the
/// Rated row (never covering the toggle or its row), and stays inside the window.
#[test]
fn xmp_toggle_tip_positions_below_row() {
    let app = boot();
    app.set_sel_open(true);
    hover(&app, 600.0, 600.0); // force a layout pass, pointer off the panel
    let ((cx0, cy0), (_tx, ty), (_tw, th)) = xmp_track(&app);
    hover(&app, cx0, cy0);
    let tip = app.global::<ui::Tip>();
    assert_eq!(
        tip.get_text(),
        "Only star ratings sync to XMP — flags and rejects stay in Falcon.",
        "the XMP toggle latches its tip on hover"
    );
    let track_bottom = ty + th;
    let cy = tip.get_cy();
    // anchor = the host TouchArea's bottom + space-2 (8px). The host wraps the
    // 26px track centred in the ≤32px row, so the written top edge lands 8..=11px
    // under the track — BELOW the row by construction, derived not hand-tuned.
    assert!(
        cy >= track_bottom + 7.5,
        "tip top {cy} must clear the row (track bottom {track_bottom})"
    );
    assert!(cy <= track_bottom + 11.5, "tip top {cy} drifted away from its anchor row");
    assert!(
        (app.get_tip_y() - cy).abs() < 0.5,
        "no bottom clamp at 800px height — the renderer takes the positioned arm verbatim"
    );
    let (x, w, h) = (app.get_tip_x(), app.get_tip_w(), app.get_tip_h());
    assert!(w > 100.0, "the long tip string must actually measure (w {w})");
    assert!(x >= 2.5 && x + w <= 1200.0 - 2.5, "pill x [{x}, {}] inside the 3px insets", x + w);
    assert!(app.get_tip_y() + h <= 800.0 - 2.5, "pill bottom inside the window");
    // leaving clears BOTH channels (the full leave-path matrix lives in the latch test)
    hover(&app, 600.0, 600.0);
    assert_eq!(tip.get_text(), "");
    assert_eq!(tip.get_cy(), 0.0);
    app.set_sel_open(false);
}

/// L5 widest-state: the full tip string against the window edges. At the 560px
/// window minimum the shared x-clamp engages and keeps the pill fully inside; a
/// short window engages the NEW bottom clamp (inside-window beats adjacency in
/// the degenerate case — the sentinel path never clamps, pinned above).
#[test]
fn xmp_toggle_tip_clamps_inside_narrow_and_short_windows() {
    let app = boot();
    app.set_info_open(false); // keep the right-docked info panel clear of a 560px window
    app.set_sel_open(true);
    app.window().set_size(slint::LogicalSize::new(560.0, 800.0));
    hover(&app, 530.0, 600.0); // layout pass, pointer off the panel
    let ((cx0, cy0), _, _) = xmp_track(&app);
    hover(&app, cx0, cy0);
    let tip = app.global::<ui::Tip>();
    assert!(tip.get_text().starts_with("Only star ratings"), "tip latched");
    let (x, w) = (app.get_tip_x(), app.get_tip_w());
    let want_x = (tip.get_cx() - w / 2.0).min(560.0 - w - 3.0).max(3.0);
    assert!(
        (x - want_x).abs() < 0.5,
        "the title-bar x-clamp formula rides the positioned path (got {x}, want {want_x})"
    );
    assert!(x >= 2.5 && x + w <= 560.0 - 2.5, "pill x [{x}, {}] inside the 560px window", x + w);
    assert!(
        x + w >= 560.0 - 3.5,
        "the right clamp actually engaged — the widest-state check has teeth (w {w})"
    );
    // SHORT window: the toggle row sits ~180px down, so 200px puts the anchor past
    // the clamp line and the bottom clamp must take over.
    app.window().set_size(slint::LogicalSize::new(1200.0, 200.0));
    hover(&app, 600.0, 100.0); // reset hover + layout at the new size
    let ((cx1, cy1), _, _) = xmp_track(&app);
    hover(&app, cx1, cy1);
    let (y2, h2) = (app.get_tip_y(), app.get_tip_h());
    let cy2 = app.global::<ui::Tip>().get_cy();
    assert!(
        cy2 > 200.0 - h2 - 3.0,
        "geometry premise: the anchor ({cy2}) really is past the clamp line — shrink the window if this fires"
    );
    assert!(
        (y2 - (200.0 - h2 - 3.0)).abs() < 0.5,
        "bottom clamp = height − pill − 3px (the side-inset rule, vertical): got {y2}"
    );
    assert!(y2 + h2 <= 200.0 - 2.5, "pill fully inside the short window");
    app.set_sel_open(false);
}

/// L18-style leave-path enumeration for the positioned host: EVERY way the XMP
/// hover can end leaves NO stuck tip and NO stale cy, and the equality guard
/// never clobbers a third party's fresh tip.
#[test]
fn xmp_toggle_tip_latch_and_every_leave_path() {
    let app = boot();
    let flips = std::rc::Rc::new(std::cell::Cell::new(0));
    let f = flips.clone();
    app.on_toggle_xmp_sync(move || f.set(f.get() + 1));
    app.set_sel_open(true);
    hover(&app, 600.0, 600.0);
    let ((cx0, cy0), _, _) = xmp_track(&app);
    let tip = app.global::<ui::Tip>();

    // (1) plain unhover
    hover(&app, cx0, cy0);
    assert!(tip.get_cy() > 0.0 && !tip.get_text().is_empty(), "latch armed");
    hover(&app, 600.0, 600.0);
    assert_eq!(tip.get_text(), "", "(1) unhover clears the text latch");
    assert_eq!(tip.get_cy(), 0.0, "(1) unhover resets the anchor");

    // (2) the A→B handover race: straight from the toggle onto a title-bar host.
    // Whichever order the two changed handlers ran in, the outcome must be B's
    // tip AT THE TITLE BAR — a stale cy re-anchoring B's tip at the dead toggle
    // was THE regression this design had to dodge.
    hover(&app, cx0, cy0);
    hover(&app, 22.0, 22.0);
    assert_eq!(tip.get_text(), "Settings", "(2) B's tip survives the handover (equality guard)");
    assert_eq!(tip.get_cy(), 0.0, "(2) no stale positioned anchor after the handover");
    assert_eq!(app.get_tip_y(), 47.0, "(2) B renders at the title bar, not at the dead toggle");
    // …and B→A: the sentinel host's guarded leave must not clobber A's fresh write
    hover(&app, cx0, cy0);
    assert!(
        tip.get_text().starts_with("Only star ratings"),
        "(2b) A's tip holds after the reverse handover"
    );
    assert!(tip.get_cy() > 0.0, "(2b) A's anchor holds");

    // (3) click — the SectionChip v0.8.53 click-clear grammar (the OFF→ON flip can
    // mount the kind-7 backfill confirm under the pointer; the window-top pill must
    // never float over a modal)
    click(&app, cx0, cy0, i_slint_core::items::PointerEventButton::Left);
    assert_eq!(flips.get(), 1, "(3) the click still reaches toggle-xmp-sync");
    assert_eq!(tip.get_text(), "", "(3) click clears the latch");
    assert_eq!(tip.get_cy(), 0.0, "(3) click resets the anchor");

    // (4) panel closed while hovered — the unmount fires NO has-hover (the G11
    // class); every close route flips sel-open, so the owner-side observer covers
    // them all
    hover(&app, 600.0, 600.0);
    hover(&app, cx0, cy0);
    assert!(tip.get_cy() > 0.0, "(4) latch re-armed");
    app.set_sel_open(false);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert_eq!(tip.get_text(), "", "(4) the close edge clears the stuck tip");
    assert_eq!(tip.get_cy(), 0.0, "(4) the close edge resets the anchor");

    // (5) the immersive edge (panel AND title bar unmount together)
    app.set_sel_open(true);
    hover(&app, 600.0, 600.0);
    hover(&app, cx0, cy0);
    assert!(tip.get_cy() > 0.0, "(5) latch re-armed");
    app.set_immersive(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert_eq!(tip.get_text(), "", "(5) the immersive edge clears the tip");
    assert_eq!(tip.get_cy(), 0.0, "(5) the immersive edge resets the anchor");
    app.set_immersive(false);
    app.set_sel_open(false);
}

/// v0.8.119 (design-sweep Y59): "★ Rated" is `r >= 1` and the nested 0 chip ANDs `r == 0` — an
/// empty set for every shot, always, built in two clicks, with a lit gold parent and a lit blue
/// child both claiming a filter. Asking for the unrated ones is a coherent intent, so the click
/// honours it: the parent drops to Reviewed first, then the digit applies.
///
/// v0.8.124 (R3) — AND THE FIXTURE IS ONE PRODUCTION CAN EMIT. The v0.8.123 row seeded
/// `dchip-counts = [2, …]` while `filter-mode == 3`, a histogram the tick's sweep cannot produce:
/// mode 3's arm is `r >= 1`, so bucket 0 is structurally ZERO under Rated for every folder. That
/// impossible fixture is what kept this row green while I1d's `enabled: parent.live` made the
/// shipped chip permanently inert and killed the very route this test exists to pin. The chip reads
/// the CLICK'S LANDING view now (`dchip-landing-zero` — reviewed-but-unrated, the set the mode-drop
/// actually produces), so the fixture below is `dchip[0] == 0` under mode 3, as production emits.
///
/// FALSIFIER (L28): remove the `if (v == 0 && root.filter-mode == 3)` guard from the digit chip's
/// TouchArea and block 1 fails — mode 3 survives beside ratingf 0, which is the unsatisfiable pair.
/// Widen the guard to any `v` and block 2 fails: ★3 under Rated is a perfectly good filter and must
/// not drop the mode. Drop the `(v == 0 && root.filter-mode == 3 && root.dchip-landing-zero > 0)`
/// disjunct from `live` and block 1 fails at the ENABLEMENT (the click never reaches the guard —
/// the v0.8.123 defect exactly). Drop only its `dchip-landing-zero > 0` term and block 1b fails:
/// the chip would offer to build a view that can only be empty, which is what L15 forbids.
#[test]
fn the_rated_pill_and_the_zero_chip_can_no_longer_build_an_empty_set() {
    let app = boot();
    // the rig owns no Rust handlers, so stand in for on_set_filter (which writes filter-mode).
    let w = app.as_weak();
    app.on_set_filter(move |i| {
        if let Some(a) = w.upgrade() {
            a.set_filter_mode(i);
        }
    });
    app.set_sel_open(true);
    // v0.8.123 (I1d): the chips are ENABLEMENT-GATED on their own bucket now, so a rig that means
    // to click one has to say the folder has shots behind it — exactly as the tick's count sweep
    // would. v0.8.124 (R3): under mode 3 that sweep CANNOT put anything in bucket 0, so this
    // fixture says so, and the digit-0 escape is fed by the landing-view bucket instead.
    let dchips = |a: &ui::MainWindow, v: Vec<i32>| {
        a.set_dchip_counts(slint::ModelRc::new(slint::VecModel::from(v)));
    };
    dchips(&app, vec![0, 1, 1, 3, 1, 1]);
    app.set_dchip_landing_zero(2); // two reviewed-but-unrated shots — the click's landing view
    hover(&app, 180.0, 400.0); // layout pass so the panel's chips have geometry

    let chips: Vec<_> =
        crate::test_rig::find(&app, "MainWindow::selwrap / ReviewPanel::dchip").into_iter()
            .collect();
    assert_eq!(chips.len(), 6, "the 0..5 exact-rating chips are mounted");
    let centre = |i: usize| {
        let p = chips[i].absolute_position();
        let s = chips[i].size();
        (p.x + s.width / 2.0, p.y + s.height / 2.0)
    };

    // (1) Rated + 0 — the unsatisfiable pair, from the state the tick really produces.
    app.set_filter_mode(3);
    app.set_sel_rating_filter(-1);
    hover(&app, 180.0, 400.0);
    let (x, y) = centre(0);
    click(&app, x, y, i_slint_core::items::PointerEventButton::Left);
    assert_eq!(app.get_sel_rating_filter(), 0, "the digit the user clicked is applied");
    assert_eq!(
        app.get_filter_mode(),
        0,
        "…and the Rated pill drops to Reviewed, so the two halves describe a set that can exist"
    );

    // (1b) v0.8.124 (R3): …and when the LANDING view is empty too — no reviewed-but-unrated shot in
    // the folder — the chip is honestly inert. L15 is preserved, not traded away for Y59.
    app.set_filter_mode(3);
    app.set_sel_rating_filter(-1);
    app.set_dchip_landing_zero(0);
    hover(&app, 180.0, 400.0);
    let (x, y) = centre(0);
    click(&app, x, y, i_slint_core::items::PointerEventButton::Left);
    assert_eq!(app.get_sel_rating_filter(), -1, "nothing to show ⇒ the chip does not offer itself");
    assert_eq!(app.get_filter_mode(), 3, "…and the pill it would have dropped is untouched");
    app.set_dchip_landing_zero(2);

    // (2) Every other digit is compatible with Rated and must leave it alone.
    app.set_filter_mode(3);
    app.set_sel_rating_filter(-1);
    let (x, y) = centre(3);
    click(&app, x, y, i_slint_core::items::PointerEventButton::Left);
    assert_eq!(app.get_sel_rating_filter(), 3);
    assert_eq!(app.get_filter_mode(), 3, "★3 under Rated is a real filter — untouched");

    // ---- (3) v0.8.123 (I1d, L15/L21): A DIGIT WITH NOTHING BEHIND IT DOES NOT OFFER ITSELF ----
    // The bucket is the count WITHIN the current mode, so this is the state that produced the
    // owner's complaint in miniature: a chip lit over a grid that can only be empty.
    app.set_filter_mode(0);
    app.set_sel_rating_filter(-1);
    dchips(&app, vec![0, 0, 4, 0, 0, 0]);
    hover(&app, 180.0, 400.0);
    let (x, y) = centre(5);
    click(&app, x, y, i_slint_core::items::PointerEventButton::Left);
    assert_eq!(
        app.get_sel_rating_filter(),
        -1,
        "an empty digit is INERT — clicking it must not build a filter that can only be empty"
    );
    // …and the one digit that HAS shots behind it is untouched by the gate.
    let (x, y) = centre(2);
    click(&app, x, y, i_slint_core::items::PointerEventButton::Left);
    assert_eq!(app.get_sel_rating_filter(), 2, "a digit with shots behind it still filters");
    // ---- (4) …and the ACTIVE chip stays live even when its own bucket empties (L25) ----
    // Un-rate the last ★2 while the ★2 filter is on: the bucket goes to 0 under the ONLY control
    // that can clear the filter. An inert chip here would be a trap with no exit.
    dchips(&app, vec![0, 0, 0, 0, 0, 0]);
    hover(&app, 180.0, 400.0);
    click(&app, x, y, i_slint_core::items::PointerEventButton::Left);
    assert_eq!(app.get_sel_rating_filter(), -1, "the lit chip can always be clicked off again");
    app.set_sel_open(false);
}

/// v0.8.121 (Round-B fix F18 = audit Y15): the Selection panel's empty state names the view
/// rotations ARE in. Mode 0 ("Reviewed") is `rated || flagged || rejected` — rotation is mode 4
/// alone — so straightening twelve horizons and opening this panel the ORDINARY way said "No
/// selections yet." while the Rotated chip directly above it read 12.
///
/// FALSIFIER (L28): drop the `root.count-rotated > 0` term from the new line's mount gate and block
/// 2 reddens (the line would greet a folder with no rotations at all); drop the
/// `root.filter-mode == 0` term and block 3 reddens (it would sit under the Rotated view itself,
/// pointing at the filter the user is already in).
#[test]
fn the_selection_empty_state_points_at_the_rotated_filter() {
    let app = boot();
    let line = "Rotations aren't in this view — see the Rotated filter above.";
    let shown = |a: &ui::MainWindow| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, line).count()
    };
    app.set_count_all(40);
    app.set_sel_open(true);
    app.set_filter_mode(0);
    app.set_sel_rating_filter(-1);

    // ── (1) rotations exist, the default view cannot show them: say where they are ──
    app.set_count_rotated(12);
    hover(&app, 300.0, 400.0);
    assert_eq!(shown(&app), 1, "the dead end gets a way out");

    // ── (2) …and only then. A folder with no rotations must not read about rotations ──
    app.set_count_rotated(0);
    hover(&app, 300.0, 400.0);
    assert_eq!(shown(&app), 0, "COMMON-CASE COPY: nothing rotated, nothing to say");

    // ── (3) …nor under the Rotated view itself, which IS the answer ──
    app.set_count_rotated(12);
    app.set_filter_mode(4);
    hover(&app, 300.0, 400.0);
    assert_eq!(shown(&app), 0, "the Rotated view must not point at the Rotated filter");

    // ── (4) …nor under a rating filter, whose own empty-state line names its own escape ──
    app.set_filter_mode(0);
    app.set_sel_rating_filter(3);
    hover(&app, 300.0, 400.0);
    assert_eq!(shown(&app), 0, "a rating filter owns the empty state, and says so itself");
    app.set_sel_rating_filter(-1);
    app.set_sel_open(false);
}

/// v0.8.123 (I1a) — **THE OWNER'S BUG: the rating filter was not per-folder.**
///
/// `apply_scan` re-seeds every other piece of per-folder Selection state and re-seeded neither
/// filter, so a digit chosen in folder A stayed lit and silently filtered every folder opened after
/// it — "the Selection panel is always empty", with mode pills still showing whole-folder counts
/// over a grid that could only be empty. This drives the shared reset body the swap chokepoint calls
/// and then asks the panel's own predicate what the new folder would show.
///
/// v0.8.124 (R1 + R9) — AND THE DECISION, NOT JUST THE ACT. Blocks 1-3 drive the shared reset BODY;
/// they would stay green if the production call were deleted, and they could not see that the call
/// was UNGATED — which it was, so every post-op rescan (delete, move-rejects, undo, recover, every
/// sort pick) silently threw the user's live cull filter away. Block 4 drives
/// `support::reset_folder_filters_on_scan`, the seam `apply_scan` calls, with a REAL
/// `LastScannedDir` and with a CLONE of the `Rc<Cell<i32>>` made exactly as `apply_scan` makes it
/// (`let filter_mode_scan = filter_mode.clone()`), and asserts the ORIGINAL `Rc` — the one
/// `review_selection::step_selection` reads — sees the write. HONEST RESIDUAL, stated rather than implied: `apply_scan`
/// is an inline closure over ~100 `main()` locals and cannot be executed from a test, so no row here
/// can prove main.rs still calls the seam. That last edge is covered by a LOG gate instead: the call
/// site writes exactly one of `sel-filters: reset (new folder)` / `sel-filters: kept (same-folder
/// rescan)` per `apply_scan` landing, and `FALCON_DEBUG_OPEN=<A>;<B>;<B>` drives three real landings
/// through the dropped-folder path in one headless boot. TESTING.md §8f run C carries the invocation
/// and its expected transcript (kept · reset · kept, measured at v0.8.124); delete the call and all
/// three lines vanish. The initial argv scan does NOT go through `apply_scan`, so a plain boot log is
/// silent here and is not the gate.
///
/// FALSIFIER (L28): drop `set_sel_rating_filter(-1)` from `support::reset_folder_filters` and block
/// 2 reddens (the digit survives the swap, and the predicate rejects a perfectly good shot); drop
/// the `fm` Cell write and block 3 reddens — that is the half a Slint-only reset would have missed,
/// because the tile feed reads the MODE from the Cell, not from the property. Drop the
/// `!same_folder` gate from `reset_folder_filters_on_scan` and block 4a reddens; drop its
/// `reset_folder_filters` call and block 4b reddens; pass it a clone that is not an alias and 4b's
/// last assert reddens.
#[test]
fn the_rating_filter_does_not_follow_you_into_the_next_folder() {
    let app = boot();
    let fm = std::rc::Rc::new(std::cell::Cell::new(0i32));

    // ---- (1) FOLDER A: the user narrows to "rated exactly 2" under the Rated pill ----
    fm.set(3);
    app.set_filter_mode(3);
    app.set_sel_rating_filter(2);
    app.set_sel_open(true); // and leaves the panel OPEN across the swap — the owner's case
    hover(&app, 300.0, 400.0);
    assert_eq!(app.get_sel_rating_filter(), 2, "the pre-swap state this test is about");

    // ---- (2) FOLDER B lands: the swap chokepoint's reset ----
    crate::support::reset_folder_filters(&app, &fm);
    hover(&app, 300.0, 400.0);
    assert_eq!(app.get_sel_rating_filter(), -1, "no rating filter follows a folder swap");
    assert_eq!(app.get_filter_mode(), 0, "…and the MODE returns to Reviewed with it");
    assert_eq!(fm.get(), 0, "…in the Rust Cell the tile feed actually reads");

    // ---- (3) …so the new folder's shots are SHOWN. The predicate, exactly as `review_selection::step_selection`
    // composes it: the shared mode arm AND the rating-value term. A flagged, unrated shot in folder
    // B is the case the stale "rated exactly 2" filter used to hide.
    let ratingf = app.get_sel_rating_filter();
    let shows = |r: i32, mk: u8| {
        // v0.8.129 (W1-4): + the `selected` term. This row is about the FOLDER-SWAP reset, and
        // nothing is selected across a swap by construction, so it passes `false` and keeps
        // measuring exactly what it measured before.
        crate::support::sel_mode_ok(fm.get(), r, mk, false, false) && (ratingf < 0 || r == ratingf)
    };
    assert!(shows(0, crate::MARK_FLAG), "a flagged unrated shot is in the new folder's Reviewed view");
    assert!(shows(4, 0), "…and so is a ★4");
    assert!(shows(2, 0), "…and the digit that WAS lit no longer excludes everything else");
    assert!(!shows(0, 0), "an untouched shot is still not a selection — the reset is not a widening");

    // ---- (4) v0.8.124 (R1 + R9): THE SCAN'S OWN DECISION, on the production clone chain ----
    let filter_mode = std::rc::Rc::new(std::cell::Cell::new(0i32));
    let filter_mode_scan = filter_mode.clone(); // apply_scan's capture, verbatim
    let mut scanned = crate::support::LastScannedDir::at_boot("C:/A", true);

    // (4a) A SAME-FOLDER rescan — a delete, a move-rejects, an undo-move, a recover, any sort pick.
    // The user is mid-cull with "Rejects" + ★4 lit; the rescan must not take it off him.
    filter_mode.set(2);
    app.set_filter_mode(2);
    app.set_sel_rating_filter(4);
    assert!(
        !crate::support::reset_folder_filters_on_scan(
            &app,
            &filter_mode_scan,
            // v0.8.132 (J16 (f)): the seam takes the ANSWER now — `apply_scan` computes it once at
            // the top of the arm for its three consumers. The instrument stays IN this row, so the
            // read-before-record split (4c) is still what the row proves.
            !scanned.opens_new_folder("C:/A"),
        ),
        "a rescan of the folder already open is not a folder change"
    );
    assert_eq!(app.get_sel_rating_filter(), 4, "a post-op rescan keeps the live cull filter");
    assert_eq!(app.get_filter_mode(), 2, "…and its mode");
    assert_eq!(filter_mode.get(), 2, "…in the Cell the tile feed reads");

    // (4b) A REAL folder swap still resets both halves — the owner's original bug — and the write
    // lands in the ORIGINAL Rc through the clone the swap body holds.
    assert!(
        crate::support::reset_folder_filters_on_scan(&app, &filter_mode_scan, !scanned.opens_new_folder("C:/B")),
        "a different folder IS a folder change"
    );
    assert_eq!(app.get_sel_rating_filter(), -1);
    assert_eq!(app.get_filter_mode(), 0);
    assert_eq!(filter_mode.get(), 0, "the clone and the original are one Cell");

    // (4c) …and once the scan TAIL has recorded B, a rescan of B reads as same-folder again — the
    // read/record split `apply_scan` relies on (the gate is read BEFORE the tail records).
    scanned.record("C:/B", true);
    filter_mode.set(1);
    app.set_filter_mode(1);
    app.set_sel_rating_filter(5);
    assert!(!crate::support::reset_folder_filters_on_scan(
        &app,
        &filter_mode_scan,
        !scanned.opens_new_folder("C:/B")
    ));
    assert_eq!(filter_mode.get(), 1, "B's own post-op rescans keep B's filter");
    assert_eq!(app.get_sel_rating_filter(), 5);
    app.set_sel_open(false);
}


#[test]
fn a_wheel_scroll_keeps_reporting_the_selection_viewport() {
    let app = boot();
    app.set_sel_open(true);
    app.set_count_all(120);
    crate::review_rows_tests::show_whole_list(&app, sel_rows(60)); // ~60 rows × the tile pitch ⇒ a viewport far taller than the panel
    hover(&app, 300.0, 400.0); // solve the layout so the Flickable has a height + a viewport

    let flick = crate::test_rig::find(&app, "MainWindow::selwrap / ReviewPanel::selflick").into_iter()
        .next()
        .expect("the Selection grid's Flickable is mounted");
    let (fp, fs) = (flick.absolute_position(), flick.size());
    assert!(fs.height > 0.0, "the grid area has a height to scroll within");

    // ---- (1) at rest the mirror reads the top, and the height mirror is live ----
    assert_eq!(app.get_sel_vp_y(), 0.0, "a freshly opened panel starts at the top");
    assert!(app.get_sel_vp_h() > 0.0, "the height observer published the viewport height");

    // ---- (2) a real WHEEL gesture over the grid — the one that used to sever the mirror ----
    for _ in 0..6 {
        wheel(&app, fp.x + fs.width / 2.0, fp.y + fs.height / 2.0, -120.0);
    }
    let vp = app.get_sel_vp_y();
    assert!(
        vp < 0.0,
        "nothing published the Selection viewport offset ({vp}) after a real wheel scroll — the \
         `changed viewport-y` observer is gone, or the Flickable stopped receiving the wheel. (The \
         message used to blame a restored two-way binding; this test's own doc records that the \
         two-way form does NOT freeze on Slint 1.17, so that was the one cause it cannot be.)"
    );

    // ---- (3) …and the tick's own mapping now names rows the user is really looking at ----
    let scroll = (-vp).max(0.0);
    assert!(app.get_sel_vp_h() > 0.0, "a populated grid with a solved height maps to a row range");
    let (r0, count) = crate::review_rows::Lay::one_run(120).window(scroll, app.get_sel_vp_h());
    let r1 = r0 + count - 1;
    assert!(r0 > 0, "the visible range starts below the top ({r0}..={r1}) — this is what gets pinned");
    assert!(r1 >= r0 && r1 < 60, "…and stays inside the model ({r0}..={r1})");
    app.set_sel_open(false);
}

/// v0.8.123 (I1c) — **the empty-state explanation cannot be scrolled off its own panel.**
///
/// It used to be the last child of `gridcol`, i.e. INSIDE the scrolled Flickable. With any residual
/// scroll offset from the previous filter — and, before I1b, one that nothing could ever reset — the
/// only thing on screen explaining an empty grid was itself scrolled out of view, leaving an
/// unexplained blank panel. It is a SIBLING of the Flickable now, gated on the row count.
///
/// FALSIFIER (L28): move the block back inside `gridcol` and block 2 reddens — its top would sit at
/// or below the Flickable's own top, i.e. inside the scrolled region.
#[test]
fn the_selection_empty_state_lives_outside_the_scrolled_grid() {
    let app = boot();
    app.set_sel_open(true);
    app.set_count_all(40);
    app.set_filter_mode(3);
    app.set_sel_rating_filter(-1);
    crate::review_rows_tests::show_whole_list(&app, sel_rows(0)); // the filter matched nothing — the state the copy exists for
    hover(&app, 300.0, 400.0);

    // ---- (1) the explanation is mounted ----
    let line = "Nothing rated yet.";
    let txt = i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, line)
        .next()
        .expect("the empty state names the view the user is in");

    // ---- (2) …ABOVE the scroll container, not inside it ----
    let flick = crate::test_rig::find(&app, "MainWindow::selwrap / ReviewPanel::selflick").into_iter()
        .next()
        .expect("the Selection grid's Flickable is mounted");
    let (tp, fp) = (txt.absolute_position(), flick.absolute_position());
    assert!(
        tp.y < fp.y,
        "the empty-state explanation sits at y={} with the scrolled viewport starting at y={} — it \
         is inside the region a residual scroll can carry it out of",
        tp.y,
        fp.y
    );

    // ---- (3) …and it goes away the moment the grid has something to show ----
    crate::review_rows_tests::show_whole_list(&app, sel_rows(4));
    hover(&app, 300.0, 400.0);
    assert_eq!(
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, line).count(),
        0,
        "a populated grid must not also carry an empty-state explanation"
    );
    app.set_sel_open(false);
}

// ============================ v0.8.129: THE SELECTION ROUND, WAVE 1 ============================

/// Synthetic MODIFIED click (v0.8.129): hold Ctrl and/or Shift down ACROSS a press+release.
///
/// Slint fills a PointerEvent's `modifiers` from the window context's live modifier state, which is
/// updated by key events (there is no ModifiersChanged event) -- so a modified click really is a key
/// press, a click, and a key release, exactly as it is on a desk. That is also why this rig can pin
/// the gesture matrix at all: nothing about it is simulated except the timing.
fn click_mod(app: &ui::MainWindow, x: f32, y: f32, ctrl: bool, shift: bool) {
    use i_slint_core::items::PointerEventButton;
    use slint::platform::{Key, WindowEvent};
    if ctrl {
        app.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    }
    if shift {
        app.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Shift.into() });
    }
    click(app, x, y, PointerEventButton::Left);
    if shift {
        app.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Shift.into() });
    }
    if ctrl {
        app.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
    }
    i_slint_core::properties::ChangeTracker::run_change_handlers();
}

/// v0.8.129 (W1-2) -- THE ONE GESTURE CLASSIFIER, and the dormancy it enforces for every surface.
///
/// Four surfaces ask this function what a click means (filmstrip, grid dock, Review tile, stage).
/// Putting the DORMANCY gate inside it is what makes "selection is inert in compare and immersive"
/// a fact rather than four separate intentions -- and compare is not dormant for free: all three
/// tile surfaces mount AND take input there.
///
/// FALSIFIER (L28): drop the `root.compare` term and the COMPARE row reddens (that is the v0.8.126
/// RED class exactly -- a write landing on photographs displayed in neither half); drop
/// `root.immersive` or `root.modal-open` and their rows redden; swap the ctrl/shift arms and the
/// toggle/range rows swap with them; return 0 instead of -1 for a plain click and row 1 reddens,
/// which is the difference between "a click selects" and "a click still navigates".
#[test]
fn the_selection_gesture_classifier_is_one_table() {
    let app = boot();
    let k = |c: bool, sh: bool| app.invoke_sel_gesture_kind(c, sh);
    assert_eq!(k(false, false), -1, "a PLAIN click is never a selection gesture");
    assert_eq!(k(true, false), 0, "Ctrl/Cmd = toggle one");
    assert_eq!(k(false, true), 1, "Shift = range, replacing");
    assert_eq!(k(true, true), 2, "Ctrl+Shift = range, additive");
    // Each dormancy gate ON ITS OWN, so a row can only fail for its own reason.
    app.set_compare(true);
    assert_eq!(k(true, false), -1, "COMPARE: fully dormant (addendum A-2)");
    assert_eq!(k(true, true), -1, "…every combination, not just the toggle");
    app.set_compare(false);
    app.set_immersive(true);
    assert_eq!(k(false, true), -1, "IMMERSIVE: selecting blind is refused");
    app.set_immersive(false);
    app.set_settings_open(true); // → modal-open
    assert!(app.get_modal_open(), "the arrangement this row is about");
    assert_eq!(k(true, false), -1, "under a MODAL nothing behind the scrim may mutate state");
    app.set_settings_open(false);
    assert_eq!(k(true, false), 0, "…and it comes straight back when the modal closes");
}

/// v0.8.129 (W1-2) -- A MODIFIED CLICK ON A GRID TILE SELECTS; A PLAIN ONE STILL JUMPS.
///
/// End-to-end through the real component tree: GridThumb's pointer-up hands its modifiers to the
/// host, the host asks the shared classifier, and the host routes. The COMPARE row is mandatory
/// (the v0.8.126 RED class): the dock mounts and takes input in compare, so if the gate were
/// missing this exact click would silently select there.
///
/// FALSIFIER (L28): make GridThumb call `root.jump()` again instead of `clicked-with(...)` and rows
/// 2-4 redden while row 1 stays green (which is the point of the differential -- the plain click is
/// UNCHANGED); drop the host's `else { root.sel-jump(...) }` and row 1 reddens instead.
#[test]
fn a_modified_click_on_a_grid_tile_selects_instead_of_jumping() {
    use i_slint_core::items::PointerEventButton;
    use std::cell::RefCell;
    use std::rc::Rc;
    let app = boot();
    app.set_grid_open(true);
    app.set_grid_cols(3);
    app.set_grid_win_y(8.0);
    let items: Vec<ui::FilmItem> = (0..7)
        .map(|i| ui::FilmItem {
            badge: slint::format!("JPG"),
            number: slint::format!("{i}"),
            idx: i,
            ..Default::default()
        })
        .collect();
    app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(items)));
    hover(&app, 600.0, 300.0); // force the docked layout pass
    let gestures: Rc<RefCell<Vec<(i32, i32, bool)>>> = Rc::new(RefCell::new(Vec::new()));
    let jumps: Rc<RefCell<Vec<i32>>> = Rc::new(RefCell::new(Vec::new()));
    {
        let g = gestures.clone();
        app.on_sel_gesture(move |i, k, p| g.borrow_mut().push((i, k, p)));
    }
    {
        let j = jumps.clone();
        app.on_grid_photo_clicked(move |i| j.borrow_mut().push(i));
    }
    // tile #4 = row 1, col 1 (the pitch this rig already pins): x = 8 + 128 + 60, y = 44 + 8 + 88 + 40.
    let (tx, ty) = (8.0 + 128.0 + 60.0, 44.0 + 8.0 + 88.0 + 40.0);
    click(&app, tx, ty, PointerEventButton::Left);
    assert_eq!(*jumps.borrow(), vec![4], "a PLAIN click still jumps -- today's behaviour, untouched");
    assert!(gestures.borrow().is_empty(), "…and produces no selection gesture at all");
    click_mod(&app, tx, ty, true, false);
    assert_eq!(*gestures.borrow(), vec![(4, 0, false)], "Ctrl+click = toggle, whole-folder order");
    click_mod(&app, tx, ty, false, true);
    assert_eq!(gestures.borrow()[1], (4, 1, false), "Shift+click = the replacing range");
    click_mod(&app, tx, ty, true, true);
    assert_eq!(gestures.borrow()[2], (4, 2, false), "Ctrl+Shift+click = the additive range");
    assert_eq!(*jumps.borrow(), vec![4], "…and NONE of the three navigated");
    // THE COMPARE ROW (mandatory): the dock is mounted and live there, so only the gate stands it down.
    app.set_compare(true);
    click_mod(&app, tx, ty, true, false);
    assert_eq!(gestures.borrow().len(), 3, "compare: the gesture never fires (A-2)");
    assert_eq!(*jumps.borrow(), vec![4, 4], "…it falls through to today's semantics, which is a jump");
    app.set_compare(false);
    app.set_grid_open(false);
}

/// v0.8.129 (W1-5) -- THE GRID DOCK'S EMPTY SPACE CLEARS THE SELECTION, AND A TILE STILL DOES NOT.
///
/// FALSIFIER (L28): declare the background TouchArea AFTER the Flickable and row 2 reddens (it
/// would swallow every tile click); drop it and row 1 reddens.
#[test]
fn the_grid_dock_background_clears_the_selection() {
    use i_slint_core::items::PointerEventButton;
    use std::cell::Cell;
    use std::rc::Rc;
    let app = boot();
    app.set_grid_open(true);
    app.set_grid_cols(3);
    app.set_grid_win_y(8.0);
    let items: Vec<ui::FilmItem> = (0..3)
        .map(|i| ui::FilmItem {
            badge: slint::format!("JPG"),
            number: slint::format!("{i}"),
            idx: i,
            ..Default::default()
        })
        .collect();
    app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(items)));
    hover(&app, 600.0, 300.0);
    let clears = Rc::new(Cell::new(0i32));
    let jumps = Rc::new(Cell::new(0i32));
    {
        let c = clears.clone();
        app.on_clear_selection(move || c.set(c.get() + 1));
    }
    {
        let j = jumps.clone();
        app.on_grid_photo_clicked(move |_| j.set(j.get() + 1));
    }
    // Well below the single row of tiles (which ends at y = 44 + 8 + 80), inside the 392px dock.
    click(&app, 200.0, 500.0, PointerEventButton::Left);
    assert_eq!(clears.get(), 1, "the dock background is empty space and clears");
    assert_eq!(jumps.get(), 0, "…without navigating anywhere");
    // A TILE is declared after it, so a tile click still belongs to the tile.
    click(&app, 8.0 + 60.0, 44.0 + 8.0 + 40.0, PointerEventButton::Left);
    assert_eq!(jumps.get(), 1, "a tile still jumps");
    assert_eq!(clears.get(), 1, "…and the background never saw that click");
    app.set_grid_open(false);
}

/// v0.8.129 (W1-2, spec H6) -- CTRL+CLICK ON THE STAGE TOGGLES THE CURRENT PHOTO AND CONSUMES THE
/// CLICK. Without the interception it fell through to `photo-clicked` and ALSO toggled 1:1 zoom:
/// one gesture, two actions, one of them invisible.
///
/// FALSIFIER (L28): move the selection arm BELOW `photo-clicked` (or drop the `else`) and row 3
/// reddens -- the zoom fires alongside the selection again.
#[test]
fn ctrl_click_on_the_stage_toggles_selection_without_zooming() {
    use i_slint_core::items::PointerEventButton;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    let app = boot();
    app.set_cur_idx(3);
    hover(&app, 600.0, 400.0);
    let zooms = Rc::new(Cell::new(0i32));
    let gestures: Rc<RefCell<Vec<(i32, i32, bool)>>> = Rc::new(RefCell::new(Vec::new()));
    {
        let z = zooms.clone();
        app.on_photo_clicked(move |_, _| z.set(z.get() + 1));
    }
    {
        let g = gestures.clone();
        app.on_sel_gesture(move |i, k, p| g.borrow_mut().push((i, k, p)));
    }
    click(&app, 600.0, 400.0, PointerEventButton::Left);
    assert_eq!(zooms.get(), 1, "a plain stage click still toggles 1:1 -- the ruled cohabitation");
    assert!(gestures.borrow().is_empty());
    click_mod(&app, 600.0, 400.0, true, false);
    assert_eq!(*gestures.borrow(), vec![(3, 0, false)], "Ctrl+click toggles the CURRENT photo");
    assert_eq!(zooms.get(), 1, "…and the 1:1 toggle did NOT also fire (the gate this test is for)");
}

/// v0.8.129 (W1-2) -- CTRL+A, AND THE FOUR STATES IT STANDS DOWN IN (spec R-D's exact predicate).
///
/// FALSIFIER (L28): drop the `!root.capture-armed` term and the capture row reddens (a rebind
/// listening for a key would eat a select-all instead); drop `!root.compare` / `!root.immersive` /
/// `!root.modal-open` and their rows redden; place the arm below the FocusScope's Ctrl catch-all
/// and row 1 reddens (the chord would be rejected before it is read).
#[test]
fn ctrl_a_selects_the_displayed_set_and_stands_down_where_it_must() {
    use slint::platform::{Key, WindowEvent};
    use std::cell::Cell;
    use std::rc::Rc;
    let app = boot();
    let hits = Rc::new(Cell::new(0i32));
    {
        let h = hits.clone();
        app.on_select_all_displayed(move || h.set(h.get() + 1));
    }
    let ctrl_a = |app: &ui::MainWindow| {
        app.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
        app.window().dispatch_event(WindowEvent::KeyPressed { text: "a".into() });
        app.window().dispatch_event(WindowEvent::KeyReleased { text: "a".into() });
        app.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
        i_slint_core::properties::ChangeTracker::run_change_handlers();
    };
    ctrl_a(&app);
    assert_eq!(hits.get(), 1, "bare browse: Ctrl+A selects everything displayed");
    app.set_sel_open(true);
    ctrl_a(&app);
    assert_eq!(hits.get(), 2, "…and it DOES fire with the Review panel open -- that is a selection surface");
    app.set_sel_open(false);
    app.set_compare(true);
    ctrl_a(&app);
    assert_eq!(hits.get(), 2, "compare: dormant (A-2)");
    app.set_compare(false);
    app.set_immersive(true);
    ctrl_a(&app);
    assert_eq!(hits.get(), 2, "immersive: dormant");
    app.set_immersive(false);
    app.set_settings_open(true);
    ctrl_a(&app);
    assert_eq!(hits.get(), 2, "under a modal: dormant");
    app.set_settings_open(false);
    app.set_capture_armed(true);
    ctrl_a(&app);
    assert_eq!(hits.get(), 2, "while a REBIND is listening: dormant");
    app.set_capture_armed(false);
    ctrl_a(&app);
    assert_eq!(hits.get(), 3, "…and it comes back the moment the capture ends");
}

/// v0.8.129 (W1-3) -- THE SHIFT-HELD MIRROR, and the one place its dormancy is decided.
///
/// v0.8.132 (J16 (a)): ROWS 3-4 EXIST NOW. The note below has promised them since v0.8.129 while
/// `sel-preview` was a PRIVATE property no test could read, so the two terms that make the
/// range-origin preview obey addendum A-2/A-3 (selection is inert in compare and in immersive) were
/// held by a comment and nothing else. The property is `out` now and the rows are the difference
/// between Shift being HELD (which never stands down — it is a keyboard mirror) and the preview
/// being LIVE (which does).
///
/// FALSIFIER (L28): drop the assignment from `key-released` and row 2 reddens (the preview would
/// stick on for ever after one Shift press); drop `!root.compare` from `sel-affordance-live` and
/// row 3 reddens; drop `!root.immersive` from it and row 4 reddens; drop both and row 5 still
/// passes, which is why 3 and 4 are separate flips rather than one combined state.
///
/// v0.8.134 (R7): the two dormancy terms are cited on `sel-affordance-live`, which is where they
/// have lived since v0.8.133 (D) — `sel-preview` is `shift-held && sel-affordance-live` and holds
/// neither term itself, so an executor following the old cite would have gone looking for
/// something to delete that is not there. (That property carries a THIRD term, `!modal-open`,
/// which this row does not exercise; the D wave's own row does.)
#[test]
fn shift_held_drives_the_range_origin_preview_only_where_selection_lives() {
    use slint::platform::{Key, WindowEvent};
    let app = boot();
    assert!(!app.get_shift_held(), "nothing held at boot");
    assert!(!app.get_sel_preview(), "…and no preview with it");
    app.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Shift.into() });
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(app.get_shift_held(), "the mirror arms on the Shift press itself");
    // (row 3) COMPARE — A-2. Shift is still held; the preview is not.
    assert!(app.get_sel_preview(), "premise: on the bare browse view the preview is live");
    app.set_compare(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(app.get_shift_held(), "compare does not un-press the key — the MIRROR is not what stands down");
    assert!(!app.get_sel_preview(), "…the PREVIEW is: selection is inert in compare (A-2)");
    app.set_compare(false);
    // (row 4) IMMERSIVE — A-3, the same shape through a different flag.
    app.set_immersive(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(app.get_shift_held(), "…nor does immersive");
    assert!(!app.get_sel_preview(), "…and immersive is dormant too (A-3)");
    app.set_immersive(false);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    // (row 5) …and it comes back with the surface, without a second Shift press.
    assert!(app.get_sel_preview(), "leaving the dormant surface restores the preview under the held key");
    app.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Shift.into() });
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(!app.get_shift_held(), "…and disarms on release");
    assert!(!app.get_sel_preview(), "…which takes the preview with it");
}

/// v0.8.129 (W1-4, ledger L5) -- THE WIDEST STATE OF THE REVIEW PANEL'S FILTER ROWS, MEASURED.
///
/// The Selected chip lives on its OWN row above the four category chips, and this row is the
/// measurement that decision was made from: it asserts (a) that nothing overflows the 460px panel
/// body at the widest label + count either row can hold, and (b) that the two rows COULD NOT have
/// been one -- the arithmetic in the call site's comment, taken from the live layout instead of
/// from an estimate.
///
/// FALSIFIER (L28): move the SelectedChip into the category HorizontalLayout and part (a) reddens
/// (a chip runs off the panel); shorten the labels and part (b) reddens, which would mean the split
/// is no longer justified and should be revisited.
#[test]
fn the_selected_chip_row_fits_the_panel() {
    let app = boot();
    app.set_sel_open(true);
    app.set_count_selected(8888);
    app.set_selected_chip_label("Selected: 8888".into());
    app.set_count_reviewed(8888);
    app.set_count_picks(8888);
    app.set_count_rejects(8888);
    app.set_count_rotated(8888);
    hover(&app, 250.0, 300.0);
    // The panel: x = 3, width 500, body padding = Theme.space-5 (20) => content spans 23..483.
    let body_right = 3.0 + 500.0 - 20.0;
    let chip = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "SelectedChip")
        .next()
        .expect("the Selected chip mounts while the selection is non-empty");
    let chip_right = chip.absolute_position().x + chip.size().width;
    assert!(
        chip_right <= body_right + 0.5,
        "the Selected chip must fit the panel body (right edge {chip_right}, body {body_right})"
    );
    let cat: Vec<(f32, f32)> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "OptionChip")
            .map(|c| (c.absolute_position().x, c.size().width))
            .collect();
    assert_eq!(cat.len(), 4, "the four category chips, and only those (Settings is closed)");
    for (x, w) in &cat {
        assert!(x + w <= body_right + 0.5, "a category chip runs off the panel ({} > {body_right})", x + w);
    }
    // (b) THE SPLIT IS FORCED, and here is the number. Slint never shrinks a child below its
    // content minimum, so five chips in one row would need the sum of their widths plus four 8px
    // gaps -- measured against the 460px body.
    let five_wide: f32 = cat.iter().map(|(_, w)| *w).sum::<f32>() + chip.size().width + 4.0 * 8.0;
    assert!(
        five_wide > 460.0,
        "the five-in-a-row layout is supposed to be impossible — measured {five_wide}px against a \
         460px body. If this ever fits, the own-row split can be revisited."
    );
    app.set_sel_open(false);
}

/// v0.8.129 (W1-1/W1-4 + the A-9 rider: review_selection::step_selection IS harness-reachable) -- THE REVIEW PANEL'S
/// TILE FEED, DRIVEN HEADLESSLY, THROUGH THE SELECTION'S OWN GENERATION.
///
/// Two properties in one differential. (1) Mode 5 shows the working set and NOTHING else: the six
/// shots here are unrated, unmarked and unrotated, so any tile in this grid is there because it is
/// selected. (2) `select_gen` ALONE is sufficient invalidation -- the second call bumps no `sel_gen`
/// and no thumb generation, and the grid still follows. That is the half of the "never reuse
/// sel_gen" rule a test can hold: the other half (that the selection handlers hold no `sel_gen`
/// clone at all, so the persistence flush is never armed by a Ctrl+click) is TRUE BY CONSTRUCTION
/// in main.rs and is not reachable from here -- stated, not implied.
///
/// FALSIFIER (L28) — v0.8.132 (J16 (i)): remove `select_gen` from `last_sel_key` and block **(2)**
/// reddens (the grid keeps the previous selection's two tiles), which is the block that moves ONLY
/// `select_gen` and is therefore the only one that can see the term go missing — block (3) bumps
/// `sel_gen` as well, so it would rebuild anyway and stay green. Remove it from `last_count_key` and
/// the count assert reddens; drop the `5 => selected` arm from `sel_mode_ok` and the FIRST block
/// reddens with an empty grid, because mode 5 would fall through to Reviewed over six untouched
/// photographs.
#[test]
fn the_review_panel_feeds_from_the_selections_own_generation() {
    use crate::review_selection::test_step_selection as step_selection;
    use crate::tick::FastCache;
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    let app = boot();
    app.set_sel_open(true);
    app.set_sel_rating_filter(-1);
    let shots: Vec<crate::Shot> = (0..6)
        .map(|i| crate::Shot {
            id: i,
            name: format!("HWU_{i:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(format!("C:/rig/HWU_{i:04}.jpg"))),
            kind: crate::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let plan = crate::support::plan_from_shots(&shots);
    let cache = RefCell::new(FastCache::new());
    let film = crate::Film::new();
    let thumb_gen = Cell::new(0u64);
    let (thumb_req, _rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
    let ratings = RefCell::new(vec![0i32; 6]);
    let marks = RefCell::new(vec![0u8; 6]);
    let filter_mode = Cell::new(5i32); // the hidden Selected category
    let sel_gen = Cell::new(7u64);
    let select = RefCell::new(crate::support::SelectSet::default());
    let select_gen = Cell::new(0u64);
    let last_sel_key = Cell::new((u64::MAX, i32::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX));
    let last_count_key = Cell::new((u64::MAX, u64::MAX, u64::MAX, u64::MAX));
    let last_out_key = Cell::new((u64::MAX, u64::MAX, u64::MAX, i32::MIN, i32::MIN, i32::MIN, i32::MIN)); // v0.8.130 (W2-1)
    let sel_rated_sig = Cell::new((0i32, 0u64));
    let last_sel_log = Cell::new((i32::MIN, i32::MIN, usize::MAX, usize::MAX, usize::MAX, i32::MIN, u64::MAX));
    let last_sel_view = Cell::new((false, u64::MAX)); // v0.8.154 (A3): the open-recenter tracker
    let sel_vp_prog: Cell<Option<crate::support::PanelMemo>> = Cell::new(None); // v0.8.178 (W4 tail 2): the recenter's memo
    let sel_model = slint::VecModel::<ui::SelTileRow>::default();
    let rot = crate::RotState::new(false);
    let cloud: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let fast_gen = Cell::new(0u64); // v0.8.187 (Y1)
    let memo = RefCell::new(crate::review_selection::SelCache::default()); // the step's memory: the panel's list lives there
    let run = || {
        step_selection(
            &app, 0, 6, 1, &shots, &plan, &ratings, &marks, &filter_mode, &sel_gen, &select,
            &select_gen, &cache, &fast_gen, &film, &thumb_gen, &thumb_req, &last_sel_key, &last_count_key,
            &last_out_key, &sel_rated_sig, &last_sel_log, &last_sel_view, &sel_vp_prog, &sel_model,
            // Fix round 2 (`CS-27`): a made-up listing in which every photo's file is online-only and
            // nothing is in ./Picks; the scan's tag (`cloud`) decides which photos are asked about.
            &rot, &cloud, &memo,
            &|_: &std::path::Path, wanted: &std::collections::HashSet<std::ffi::OsString>| crate::support::CopyCountListing {
                online: Some(wanted.clone()),
                in_picks: std::collections::HashSet::new(),
            },
        )
    };
    use slint::Model;
    // (1) two selected photographs, over six untouched ones.
    select.borrow_mut().select_all(&[1, 3]);
    select_gen.set(1);
    run();
    assert_eq!(app.get_count_selected(), 2, "the count publishes from the gated sweep");
    assert_eq!(app.get_selected_chip_label(), "Selected: 2", "…and so does the chip's whole label");
    assert_eq!(sel_model.row_count(), 1, "two tiles chunk into one 2-up row");
    let row = sel_model.row_data(0).expect("row 0");
    assert_eq!((row.a.idx, row.b.idx), (1, 3), "in FOLDER order, and both marked selected");
    assert!(row.a.selected && row.b.selected, "FilmItem.selected reaches the tiles");
    // (2) a third joins. ONLY select_gen moves -- no cull edit, no thumb landing, no swap.
    let sel_gen_before = sel_gen.get();
    select.borrow_mut().toggle(4);
    select_gen.set(2);
    run();
    assert_eq!(app.get_count_selected(), 3);
    assert_eq!(sel_model.row_count(), 2, "three tiles = two rows -- the rebuild key saw select_gen");
    assert_eq!(sel_gen.get(), sel_gen_before, "the panel feed bumps no sel_gen: the FLUSH stays disarmed");
    // (3) the DIGIT chips compose on mode 5 (owner ruling Q10): a rating filter narrows the view to
    // selection n rating, so the panel can never show a photo the user did not select.
    ratings.borrow_mut()[3] = 4;
    app.set_sel_rating_filter(4);
    sel_gen.set(sel_gen.get() + 1); // a real rating edit bumps sel_gen, exactly as production does
    run();
    assert_eq!(sel_model.row_count(), 1, "one tile: the only SELECTED shot rated exactly 4");
    let row = sel_model.row_data(0).expect("row 0");
    assert_eq!(row.a.idx, 3);
    assert!(!row.has_b, "…and nothing else composed in");
    // (3b) v0.8.131 (J16 / F4 f9): THE GRID IS `support::displayed_order`. The tile loop used to
    // spell the predicate out again, so "the panel and the buttons agree" was a convention held by
    // hand across two files. FALSIFIER (L28): re-inline the predicate and drop one of its terms —
    // this equality reddens while every other assert in this test still passes.
    let expect = crate::support::displayed_order(
        6,
        filter_mode.get(),
        app.get_sel_rating_filter(),
        &ratings.borrow(),
        &marks.borrow(),
        &|i| rot.delta_of(i) != 0,
        &|i| select.borrow().contains(i),
    );
    let grid: Vec<usize> = (0..sel_model.row_count())
        .filter_map(|r| sel_model.row_data(r))
        .flat_map(|r| {
            let mut v = vec![r.a.idx as usize];
            if r.has_b {
                v.push(r.b.idx as usize);
            }
            v
        })
        .collect();
    // The panel's list is the step's memory (the model holds the rows near the view: here the whole short list).
    assert_eq!(memo.borrow().list(), expect.as_slice(), "the panel's list IS the displayed order — one predicate, not two");
    assert_eq!(app.get_sel_first_row(), 0, "a list this short is real from its first row");
    assert_eq!(grid, expect, "…and the real rows show exactly that list");
    // (4) v0.8.130 (W2-1): THE ADAPTING OUTPUT COLUMN, over the same state. Its count is the
    // DISPLAYED set — here selection ∩ rating 4, i.e. ONE — and not the three-photo selection and
    // not the folder's picks. That is the M8 ruling: the button cannot act on a photograph the
    // user cannot see, and the confirm names the number it will really touch.
    //
    // FALSIFIER (L28): drop `ratingf` from `displayed_order`'s call in the out-column block and
    // this count becomes 3 (the whole selection) while the grid above still shows one tile; make
    // `out_col1_label` mode-blind and the two label asserts redden.
    assert_eq!(app.get_count_out_col1(), 1, "the column targets selection ∩ digit, not the selection");
    assert_eq!(app.get_out_col1_title(), "Selected");
    assert_eq!(app.get_out_copy_label(), "Copy selected");
    assert_eq!(app.get_out_web_label(), "Export selected");
    assert_eq!(crate::test_rig::confirm_state().told().out_confirm_title, "selected photo → copy to ./Picks", "singular, at a count of one");
    assert!(
        crate::test_rig::confirm_state().told().out_confirm_body.starts_with("Copy 1 selected photo to the Picks subfolder"),
        "the confirm body leads with the REAL count: {}",
        crate::test_rig::confirm_state().told().out_confirm_body
    );
    // (5) v0.8.131 (F-P8): THE KIND-1 ADVISORIES DESCRIBE THE SET THE COPY ACTS ON. One selected
    // photograph, cloud-tagged AND carrying an unapplied rotation, in a folder with ZERO flags.
    // The v0.8.130 advisories scanned the folder for MARK_FLAG and answered "" to both — so the
    // confirm the user pressed said nothing about hydrating a RAW or copying an un-straightened
    // frame. Both must now say 1.
    //
    // FALSIFIER (L28): revert either call site to the mark scan (`unapplied_rotation_picks(mv,
    // MARK_FLAG, …)` / `cloud_placeholder_picks(mv, MARK_FLAG, …)`) and this block reddens with
    // two empty strings.
    app.set_sel_rating_filter(-1);
    filter_mode.set(5);
    rot.set_delta(&shots[3].name, 3, 1);
    cloud.borrow_mut().insert(3);
    select.borrow_mut().select_all(&[3]);
    select_gen.set(select_gen.get() + 1);
    sel_gen.set(sel_gen.get() + 1);
    run();
    // Fix round 2 (`CS-27`): the download line is counted only while the copy confirm is open (it is
    // drawn nowhere else), so closed it is empty; opened, it counts the one file.
    assert_eq!(crate::test_rig::confirm_state().told().copy_cloud_notice, "", "closed confirm: nothing asked, nothing said");
    ask_confirm(&app, ConfirmKind::CopyPicks);
    run();
    assert_eq!(app.get_count_out_col1(), 1, "the copy targets the one selected photograph");
    assert!(
        crate::test_rig::confirm_state().told().copy_rot_notice.starts_with("1 photo has unapplied rotation"),
        "the rotation advisory follows the TARGET SET, not the folder's flags: {:?}",
        crate::test_rig::confirm_state().told().copy_rot_notice
    );
    assert!(
        crate::test_rig::confirm_state().told().copy_cloud_notice.contains('1'),
        "…and so does the download advisory: {:?}",
        crate::test_rig::confirm_state().told().copy_cloud_notice
    );
    app.set_confirm_kind(0);
    // v0.8.131 (F-P7): the WEB sheet's strings follow the same walk — noun-led and numberless,
    // beside the big count the headline now reads from `count-out-col1`.
    assert_eq!(app.get_out_web_sentence(), "selected photo → export copies → export folder");
    assert_eq!(app.get_out_web_progress_title(), "Exporting 1 selected photo");
    assert!(
        app.get_out_web_description().contains("selected photo"),
        "the description is set-aware too: {:?}",
        app.get_out_web_description()
    );
    // v1.0.0-rc EXPORT FORMAT tail (§R-B B-Y) — **AND IT NAMES THE CONTAINER.** The format row,
    // the two stops and the conversion sentence all live in the preset EDITOR; this is the
    // surface every routine export passes through, and it said only "converted to sRGB". The
    // second half of the row is ledger L45: the format is now an input to this composer, so it
    // had to enter the memo key too — flip it with nothing else moving, and if the key does not
    // carry it the sentence keeps naming the previous preset's container.
    assert!(
        app.get_out_web_description().contains("converted to JPG and sRGB for web & social"),
        "the list sentence names the format the selected preset will write: {:?}",
        app.get_out_web_description()
    );
    app.set_out_format(1);
    run();
    assert!(
        app.get_out_web_description().contains("converted to PNG and sRGB for web & social"),
        "a format flip with nothing else moving must re-compose it (L45): {:?}",
        app.get_out_web_description()
    );
    app.set_out_format(0);
    run();

    // …and the Rejects category is the one where the column stands down (design section 6).
    filter_mode.set(2);
    app.set_sel_rating_filter(-1);
    sel_gen.set(sel_gen.get() + 1);
    run();
    assert_eq!(app.get_count_out_col1(), 0, "Rejects: the copy column does not act (enablement is count > 0)");
    assert_eq!(app.get_out_copy_label(), "Nothing to copy", "…and the disabled label SAYS so, in place");
    // v0.8.131 (F-P8): the else arm BLANKS the two copy notices — a latched string from the
    // category the column targeted a moment ago is exactly the stale advisory this fix is about.
    assert_eq!(crate::test_rig::confirm_state().told().copy_rot_notice, "", "no target set ⇒ no advisory, not the last one");
    assert_eq!(crate::test_rig::confirm_state().told().copy_cloud_notice, "");
    // …while the MOVE advisory is still MARK_REJECT-derived and folder-wide, which is what its own
    // op acts on: relocating it would have blanked it exactly on Rejects.
    marks.borrow_mut()[2] = crate::support::MARK_REJECT;
    cloud.borrow_mut().insert(2);
    sel_gen.set(sel_gen.get() + 1);
    run();
    assert!(
        crate::test_rig::confirm_state().told().move_cloud_notice.contains('1'),
        "the move's advisory survives the relocation: {:?}",
        crate::test_rig::confirm_state().told().move_cloud_notice
    );

    // (6) v0.8.132 (OQ1, owner-ruled 08-03): THE REJECTED-PHOTOGRAPHS TOGGLE, over this same
    // published column. Two SELECTED photographs, one of which the photographer rejected an hour
    // ago. The column keeps displayed semantics — so the reject IS in the target set — and the
    // confirm asks about it instead of quietly copying it (v0.8.131) or quietly dropping it.
    //
    // FALSIFIER (L28): drop `inc_o` from `out_key` and the flip block reddens (the counts latch at
    // the value they had when the dialog opened); measure `out-reject-count` over the FILTERED vec
    // and the "still mounted" assert reddens, which is the row taking itself off the screen;
    // make the tick read `get_include_rejects()` unconditionally instead of through
    // `include_rejects_effective` and the CLOSED-state assert on mode 0 reddens.
    filter_mode.set(5);
    app.set_sel_rating_filter(-1);
    app.set_confirm_kind(0);
    marks.borrow_mut()[2] = 0; // undo block (5)'s reject — this block owns the mark vector now
    marks.borrow_mut()[1] = crate::support::MARK_REJECT;
    select.borrow_mut().select_all(&[1, 3]);
    select_gen.set(select_gen.get() + 1);
    sel_gen.set(sel_gen.get() + 1);
    run();
    assert!(app.get_include_rejects_default(), "mode 5: the toggle starts ON — he named these two by hand");
    assert_eq!(app.get_out_reject_count(), 1, "one of the two selected photographs is a reject");
    assert_eq!(app.get_out_include_label(), "Include 1 rejected photo?", "singular, count-composed in Rust");
    assert_eq!(app.get_count_out_col1(), 2, "…and under the mode-5 default both are targeted");
    // The confirm opens. The reset edge writes the category default onto the toggle (L18), and the
    // number does NOT lurch: the closed-state publish was already measured under that same default.
    ask_confirm(&app, ConfirmKind::CopyPicks);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(app.get_include_rejects(), "the open RESETS the toggle to its category default");
    run();
    assert_eq!(app.get_count_out_col1(), 2, "the count does not move at the open");
    // …and the flip. Every published surface follows it; the row's own count does not, because that
    // count is the row's mount gate and a control that vanishes when you switch it off is one-way.
    app.set_include_rejects(false);
    run();
    assert_eq!(app.get_count_out_col1(), 1, "the effective set drops the reject");
    assert_eq!(app.get_out_reject_count(), 1, "…while the row that says so stays mounted");
    assert_eq!(crate::test_rig::confirm_state().told().out_confirm_title, "selected photo → copy to ./Picks", "singular follows the EFFECTIVE count");
    assert!(
        crate::test_rig::confirm_state().told().out_confirm_body.starts_with("Copy 1 selected photo"),
        "the body names the effective count too: {}",
        crate::test_rig::confirm_state().told().out_confirm_body
    );
    assert_eq!(app.get_out_web_sentence(), "selected photo → export copies → export folder", "and so does the sheet");
    // …and REVIEWED is the other default, over the very same two photographs: the toggle he flipped
    // inside a dialog does not follow him out of it (the counts read the category default while
    // nothing is open, which is the state the next open will start in).
    app.set_confirm_kind(0);
    filter_mode.set(0);
    sel_gen.set(sel_gen.get() + 1);
    run();
    assert!(!app.get_include_rejects_default(), "mode 0: the toggle starts OFF — nobody enumerated this set");
    assert_eq!(app.get_out_reject_count(), 1, "the reject is still in the Reviewed feed (it is 'touched')");
    assert_eq!(app.get_count_out_col1(), 1, "…and the closed-state publish already excludes it");

    app.set_confirm_kind(0);
    app.set_sel_open(false);
}

/// v0.8.178 (W4 tail 2) — **THE REVIEW PANEL'S OPEN RECENTER IS NOT A USER PANEL SCROLL EITHER.**
///
/// The first tail fixed the folder-grid dock's follow-recenter and recorded, in the detector's own
/// comment, that "the Review panel has no programmatic writer on the Rust side". It has one:
/// `review_selection::step_selection`'s open-edge block writes `sel-scroll-y` and bumps `sel-scroll-seq`, and the
/// .slint `changed scroll-seq` handler mirrors that value into `sel-vp-y` — the property the tick
/// reads to stamp the INPUT clock. And this edge is worse than the dock's, because it fires on a
/// GENERATION change as well as an open: a folder opened with the panel already open stamped the
/// clock one tick later and parked the new folder's opening burst for the whole park window.
///
/// This is the WRITE-SITE half (the step records what it wrote); the detector's half is
/// `support::panel_scroll_stamped`, whose rows sit beside the dock's in `support`.
///
/// FALSIFIER (L28) — RUN. Deleting the `sel_vp_prog.set(..)` line in `review_selection::step_selection` (which IS the
/// pre-tail-2 code — the cell did not exist, so the defect is not expressible as a row against those
/// bytes any other way) reddens the memo row:
/// `THE FIX: the step declares the value it wrote into the mirror — left: None right: Some(-2539.667)`.
#[test]
fn the_review_panels_open_recenter_does_not_stamp_the_input_clock() {
    use crate::review_selection::test_step_selection as step_selection;
    use crate::tick::FastCache;
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    let app = boot();
    app.set_sel_open(true);
    app.set_sel_rating_filter(-1);
    let shots: Vec<crate::Shot> = (0..40)
        .map(|i| crate::Shot {
            id: i,
            name: format!("HWU_{i:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(format!("C:/rig/HWU_{i:04}.jpg"))),
            kind: crate::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let plan = crate::support::plan_from_shots(&shots);
    let cache = RefCell::new(FastCache::new());
    let film = crate::Film::new();
    let thumb_gen = Cell::new(0u64);
    let (thumb_req, _rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
    let ratings = RefCell::new(vec![0i32; 40]);
    let marks = RefCell::new(vec![0u8; 40]);
    let filter_mode = Cell::new(0i32); // Reviewed — every shot is in the feed, so `c` has a row
    let sel_gen = Cell::new(7u64);
    let select = RefCell::new(crate::support::SelectSet::default());
    let select_gen = Cell::new(0u64);
    let last_sel_key = Cell::new((u64::MAX, i32::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX));
    let last_count_key = Cell::new((u64::MAX, u64::MAX, u64::MAX, u64::MAX));
    let last_out_key = Cell::new((u64::MAX, u64::MAX, u64::MAX, i32::MIN, i32::MIN, i32::MIN, i32::MIN));
    let sel_rated_sig = Cell::new((0i32, 0u64));
    let last_sel_log = Cell::new((i32::MIN, i32::MIN, usize::MAX, usize::MAX, usize::MAX, i32::MIN, u64::MAX));
    let last_sel_view = Cell::new((false, u64::MAX));
    let sel_vp_prog: Cell<Option<crate::support::PanelMemo>> = Cell::new(None);
    let sel_model = slint::VecModel::<ui::SelTileRow>::default();
    let rot = crate::RotState::new(false);
    let cloud: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let fast_gen = Cell::new(0u64); // v0.8.187 (Y1)
    // Every shot "reviewed" so mode 0 populates the grid, and a viewport tall enough that the
    // recenter's `view_h > 0.0` guard opens (the Flickable mirrors this in the real app).
    for r in ratings.borrow_mut().iter_mut() {
        *r = 1;
    }
    app.set_sel_vp_h(600.0);
    let memo = RefCell::new(crate::review_selection::SelCache::default()); // the step's memory, kept across ticks as the window keeps it
    let run = |c: usize| {
        step_selection(
            &app, c, 40, 1, &shots, &plan, &ratings, &marks, &filter_mode, &sel_gen, &select,
            &select_gen, &cache, &fast_gen, &film, &thumb_gen, &thumb_req, &last_sel_key, &last_count_key,
            &last_out_key, &sel_rated_sig, &last_sel_log, &last_sel_view, &sel_vp_prog, &sel_model,
            &rot, &cloud, &memo, &|_: &std::path::Path, _: &std::collections::HashSet<std::ffi::OsString>| crate::support::CopyCountListing::default(),
        )
    };

    // THE OPEN EDGE, on a shot deep enough in the folder that the panel really does scroll.
    let before = app.get_sel_vp_y();
    run(30);
    let wrote = app.get_sel_scroll_y();
    assert!(wrote < -1.0, "the recenter must actually have scrolled for this row to mean anything");
    assert_eq!(
        sel_vp_prog.get().map(|m| m.target),
        Some(wrote),
        "THE FIX: the step declares the value it wrote into the mirror"
    );
    assert!(
        !crate::support::panel_scroll_stamped(before, wrote, sel_vp_prog.get().map(|m| m.target)),
        "the panel's own open-recenter is not a user scroll and must not stamp the input clock"
    );
    // …AND A REAL SCROLL IN THE SAME TICK STILL STAMPS — the expected-value memo, not a skip flag.
    assert!(
        crate::support::panel_scroll_stamped(
            before,
            wrote + 120.0,
            sel_vp_prog.get().map(|m| m.target)
        ),
        "a real scroll landing on the same tick as a recenter must still stamp"
    );

    // …and a steady tick (edge consumed) declares nothing, so any movement is the user's.
    sel_vp_prog.set(None);
    run(30);
    assert_eq!(sel_vp_prog.get(), None, "the recenter is edge-triggered — a steady tick owes nothing");
    assert!(crate::support::panel_scroll_stamped(wrote, wrote + 120.0, None));

    app.set_sel_open(false);
}

/// v1.0.0-rc (FIX 2026-09-07, round X1 / F3) — **THE FROST FEEDER DOES NOT GET AHEAD OF THE
/// VISIBLE TILES.**
///
/// `step_frost_feed` runs BEFORE `step_filmstrip` and `review_selection::step_selection` in the tick (`frame_control.rs`'s
/// `frost_feed` step, ahead of `film` and `sel`) and sends up to `FROST_FEED_PENDING_MAX` = 32
/// speculative mip jobs on the
/// SAME `thumb_req` channel every thumb worker dequeues. Until this round that channel had one
/// lane, so the Review panel's own visible tiles were decoded behind the frost window: 32 ÷ W
/// workers × the owner's measured `decode-stats thumb PNG med=66–86 ms` ≈ 600 ms at four workers,
/// 1 200 ms at two.
///
/// This row asserts ORDER at the DEQUEUE POINT, not counts — every existing thumb row asserts
/// membership, which is exactly why a FIFO head start has never shown up. It drives the real
/// producers into a real channel and takes through `support::ThumbQueue` (the macOS elastic worker's
/// dequeue). The lane order it measures is `frame_payloads::ThumbLanes`, which the fixed pool's
/// `fixed_thumb_queue::FixedQueue` shares; the fixed pool's own dequeue has its rows in `png_pool_tests.rs`.
///
/// The tick's own step order is REPRODUCED, not corrected: the feeder still goes first. The fix is
/// the lane, not the sequence.
///
/// RED-FIRST (run against the one unlaned FIFO, reading the receiver directly): `the panel's
/// VISIBLE tiles are served before the frost feeder's speculation — first six off the queue:
/// [0, 1, 2, 3, 4, 5]`.
///
/// FALSIFIER (L28), ALL RUN: make `ThumbLanes::pop` take from `speculative` first and the
/// first-six assert reddens with the frost ids again; send the frost feeder's requests as
/// `ThumbReq::explicit` and it reddens the same way; send the panel's as `speculative` and it
/// reddens with the frost window ahead of them.
#[test]
fn the_frost_feeder_does_not_get_ahead_of_the_visible_tiles() {
    use crate::folder_grid::step_frost_feed;
    use crate::review_selection::test_step_selection as step_selection;
    use crate::tick::FastCache;
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    const N: usize = 400;
    let app = boot();
    app.set_sel_open(true);
    app.set_sel_rating_filter(-1);
    let shots: Vec<crate::Shot> = (0..N)
        .map(|i| crate::Shot {
            id: i,
            name: format!("HWU_{i:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(format!("C:/rig/HWU_{i:04}.jpg"))),
            kind: crate::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let plan = crate::support::plan_from_shots(&shots);
    let cache = RefCell::new(FastCache::new());
    let film = crate::Film::new();
    let thumb_gen = Cell::new(0u64);
    let (thumb_req, rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
    let ratings = RefCell::new(vec![1i32; N]);
    let marks = RefCell::new(vec![0u8; N]);
    let filter_mode = Cell::new(0i32);
    let sel_gen = Cell::new(7u64);
    let select = RefCell::new(crate::support::SelectSet::default());
    let select_gen = Cell::new(0u64);
    let last_sel_key = Cell::new((u64::MAX, i32::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX));
    let last_count_key = Cell::new((u64::MAX, u64::MAX, u64::MAX, u64::MAX));
    let last_out_key = Cell::new((u64::MAX, u64::MAX, u64::MAX, i32::MIN, i32::MIN, i32::MIN, i32::MIN));
    let sel_rated_sig = Cell::new((0i32, 0u64));
    let last_sel_log = Cell::new((i32::MIN, i32::MIN, usize::MAX, usize::MAX, usize::MAX, i32::MIN, u64::MAX));
    let last_sel_view = Cell::new((false, u64::MAX));
    let sel_vp_prog: Cell<Option<crate::support::PanelMemo>> = Cell::new(None);
    let sel_model = slint::VecModel::<ui::SelTileRow>::default();
    let rot = crate::RotState::new(false);
    let cloud: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let fast_gen = Cell::new(0u64);

    // THE PANEL IS SCROLLED FAR FROM `c` — which is the only way a tile is BOTH visible and
    // outside the fast window, i.e. the state the hover preview exists for.
    app.set_sel_vp_h(400.0);
    app.set_sel_vp_y(-(60.0 * crate::review_rows::SEL_ROW_PITCH));

    // THE TICK'S OWN ORDER: the speculative feeder first, then the panel's visible tiles.
    let eff_win: Cell<(usize, usize)> = Cell::new((10, 0)); // frost window = 0..=10
    step_frost_feed(0, N, &shots, &eff_win, &film, &thumb_req, 1, &rot);
    let frost_sent = film.pending.borrow().len();
    assert!(frost_sent > 0, "the frost feeder must actually have fed for this row to mean anything");
    step_selection(
        &app, 0, N, 1, &shots, &plan, &ratings, &marks, &filter_mode, &sel_gen, &select,
        &select_gen, &cache, &fast_gen, &film, &thumb_gen, &thumb_req, &last_sel_key,
        &last_count_key, &last_out_key, &sel_rated_sig, &last_sel_log, &last_sel_view,
        &sel_vp_prog, &sel_model, &rot, &cloud, &std::cell::RefCell::new(crate::review_selection::SelCache::default()), &|_: &std::path::Path, _: &std::collections::HashSet<std::ffi::OsString>| crate::support::CopyCountListing::default(),
    );

    // THE DEQUEUE POINT, which is where the lane lives: `take` is what the fixed pools block in
    // and `try_take` is the elastic worker's `try_thumb`. Both pop through one rule, so either
    // drives the shipped order; the first six go through the BLOCKING one (the channel holds far
    // more than six at this point, so it cannot park), the rest through the non-blocking one.
    let mut q = crate::support::ThumbQueue::new(rx);
    let mut got: Vec<usize> = Vec::new();
    for _ in 0..6 {
        got.push(q.take_via(crate::support::ThumbQueue::try_take).expect("the queue holds every request both steps just sent").idx);
    }
    while let Some(r) = q.try_take() {
        got.push(r.idx);
    }
    let visible: Vec<usize> = got.iter().copied().filter(|&i| i >= 100).collect();
    let speculative: Vec<usize> = got.iter().copied().filter(|&i| i <= 10).collect();
    assert!(visible.len() >= 6, "the panel asked for its visible tiles: {visible:?}");
    assert!(!speculative.is_empty(), "…and the frost feeder asked for its window: {speculative:?}");

    let first_six: Vec<usize> = got.iter().copied().take(6).collect();
    assert!(
        first_six.iter().all(|&i| i >= 100),
        "the panel's VISIBLE tiles are served before the frost feeder's speculation — first six \
         off the queue: {first_six:?}"
    );
    // …and the frost window is still SERVED, at the back — a lane is an ordering, not a veto.
    assert_eq!(
        got.len(),
        visible.len() + speculative.len(),
        "every request both producers made comes off the queue: {got:?}"
    );
    assert!(
        got[visible.len()..].iter().all(|&i| i <= 10),
        "the speculative lane follows the explicit one whole, not interleaved: {got:?}"
    );

    app.set_sel_open(false);
}

/// 2026-10-29 (the jump lists round; plan: "those shown are pinned while the list is open (eviction
/// safe), and missing ones are asked for like on-screen tiles (cloud-only photos show the cloud
/// outline, never downloaded)"; testing rc.2: "Thumbnails near the pointer first", "Keep list
/// thumbnails between opens") — **THE ROWS RUST PUBLISHES ARE THE SAMPLER'S FOR THE TIER THE PANEL
/// REPORTS; WHILE THE REVIEW JUMP LIST IS OPEN ITS PHOTOS ARE PINNED WITH THE VISIBLE TILES AND ASKED
/// FOR AFTER THEM, FROM THE FOCUS ENTRY OUTWARD, EXCEPT A PHOTO NOTED AS ONLY IN THE CLOUD; CLOSED,
/// THOSE ALREADY LOADED STAY PINNED WHILE THE PANEL IS OPEN, THE REST ARE NOT (SO THEIR QUEUED
/// REQUESTS CAN BE RETIRED), AND NOTHING NEW IS ASKED FOR.**
///
/// FALSIFIER (L28), ALL RUN: never ask for them (`if open {` to `if false {`) and the asked-for row
/// reddens; give the entries a distance of 0 and the visible-first row reddens; order them from the
/// top (`rank.abs_diff(focus)` to `rank`) and the focus-first row reddens; drop the kept pins
/// (`pin.extend(keep);`) and the closed-pinned row reddens; keep the unloaded ones too (`} else if
/// loaded.contains_key(&idx) {` to `} else {`) and the closed-pinned row reddens too; ask while closed
/// (`if open {` to `if true {`) and the nothing-new row reddens.
#[test]
fn the_open_review_jump_list_pins_its_photos_and_asks_for_them_after_the_visible_tiles() {
    use crate::review_selection::test_step_selection as step_selection;
    use slint::Model;
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    const N: usize = 400;
    let app = boot();
    app.set_sel_open(true);
    app.set_sel_rating_filter(-1);
    let shots: Vec<crate::Shot> = (0..N)
        .map(|i| crate::Shot {
            id: i,
            name: format!("HWU_{i:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(format!("C:/rig/HWU_{i:04}.jpg"))),
            kind: crate::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let plan = crate::support::plan_from_shots(&shots);
    let cache = RefCell::new(crate::tick::FastCache::new());
    let film = crate::Film::new();
    let thumb_gen = Cell::new(0u64);
    let (thumb_req, rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
    let ratings = RefCell::new(vec![1i32; N]);
    let marks = RefCell::new(vec![0u8; N]);
    let filter_mode = Cell::new(0i32);
    let sel_gen = Cell::new(7u64);
    let select = RefCell::new(crate::support::SelectSet::default());
    let select_gen = Cell::new(0u64);
    let last_sel_key = Cell::new((u64::MAX, i32::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX));
    let last_count_key = Cell::new((u64::MAX, u64::MAX, u64::MAX, u64::MAX));
    let last_out_key = Cell::new((u64::MAX, u64::MAX, u64::MAX, i32::MIN, i32::MIN, i32::MIN, i32::MIN));
    let sel_rated_sig = Cell::new((0i32, 0u64));
    let last_sel_log = Cell::new((i32::MIN, i32::MIN, usize::MAX, usize::MAX, usize::MAX, i32::MIN, u64::MAX));
    let last_sel_view = Cell::new((false, u64::MAX));
    let sel_vp_prog: Cell<Option<crate::support::PanelMemo>> = Cell::new(None);
    let sel_model = slint::VecModel::<ui::SelTileRow>::default();
    let rot = crate::RotState::new(false);
    let cloud: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let fast_gen = Cell::new(0u64);
    let memo = RefCell::new(crate::review_selection::SelCache::default()); // the step's memory, kept across ticks as the window keeps it
    let step = || {
        step_selection(
            &app, 0, N, 1, &shots, &plan, &ratings, &marks, &filter_mode, &sel_gen, &select,
            &select_gen, &cache, &fast_gen, &film, &thumb_gen, &thumb_req, &last_sel_key,
            &last_count_key, &last_out_key, &sel_rated_sig, &last_sel_log, &last_sel_view,
            &sel_vp_prog, &sel_model, &rot, &cloud, &memo, &|_: &std::path::Path, _: &std::collections::HashSet<std::ffi::OsString>| crate::support::CopyCountListing::default(),
        )
    };
    app.set_sel_vp_h(400.0);
    app.set_sel_vp_y(0.0);
    app.set_review_jump_n(12);
    let picks = crate::support::jump_rows(N / 2, 12);
    let photos: Vec<usize> = picks.iter().flat_map(|&r| [2 * r, 2 * r + 1]).collect();
    // One of the list's photos is noted as only in the cloud.
    let noted = photos[11];
    film.cloud_skipped.lock().unwrap().insert((1, noted, crate::support::CloudFile::Finished));
    // OPEN: the rows, the pins, the requests, asked for from the entry under the pointer (6) outward.
    app.set_review_jump_open(true);
    app.set_review_jump_focus(6);
    step();
    let shown: Vec<usize> = app.get_review_jump_rows().iter().map(|r| r as usize).collect();
    assert_eq!(shown, picks, "the published rows are the sampler's for the reported tier");
    let visible: HashSet<usize> = (0..10).collect(); // rows 0..=4 (the viewport and its 2-row margin)
    {
        let pin = film.pinned.borrow();
        assert!(visible.iter().all(|i| pin.contains(i)), "the visible tiles are pinned");
        assert!(photos.iter().all(|i| pin.contains(i)), "every photo in the open list is pinned: {photos:?}");
    }
    let sent: Vec<usize> = std::iter::from_fn(|| rx.try_recv().ok()).map(|r| r.idx).collect();
    let first_list = sent.iter().position(|i| !visible.contains(i)).expect("the list's photos were asked for");
    assert!(
        visible.iter().all(|i| sent[..first_list].contains(i)),
        "the visible tiles are asked for first (a visible one in the list again is only promoted): {sent:?}"
    );
    let asked: HashSet<usize> = sent.iter().copied().collect();
    assert!(photos.iter().filter(|&&i| i != noted).all(|i| asked.contains(i)), "every list photo is asked for: {sent:?}");
    assert!(!asked.contains(&noted), "except the one only in the cloud");
    // From entry 6 outward: its pair first, then entries 5 and 7, then 4 and 8.
    let list: Vec<usize> = sent[first_list..].iter().copied().filter(|i| !visible.contains(i)).collect();
    let entry = |k: usize| [photos[2 * k], photos[2 * k + 1]];
    let ring = |ks: &[usize]| ks.iter().flat_map(|&k| entry(k)).filter(|&i| i != noted).collect::<HashSet<usize>>();
    assert_eq!(list[..2].iter().copied().collect::<HashSet<_>>(), ring(&[6]), "the focus entry's pair first: {list:?}");
    let r1 = ring(&[5, 7]);
    assert_eq!(list[2..2 + r1.len()].iter().copied().collect::<HashSet<_>>(), r1, "then its neighbours: {list:?}");
    // Entry 6's pair lands. CLOSED: those loaded stay pinned while the panel is open, the rest are
    // not, so their queued requests can be retired; and nothing new is asked for.
    let cm = crate::support::cm_bake_key(app.get_output_gamut());
    for i in entry(6) {
        film.thumbs.borrow_mut().insert(i, (slint::Image::from_rgba8(slint::SharedPixelBuffer::new(3, 2)), cm));
    }
    app.set_review_jump_open(false);
    step();
    let more: Vec<usize> = std::iter::from_fn(|| rx.try_recv().ok()).map(|r| r.idx).collect();
    assert!(more.iter().all(|i| visible.contains(i)), "closed: nothing new is asked for: {more:?}");
    let pin = film.pinned.borrow();
    let kept: HashSet<usize> = visible.iter().copied().chain(entry(6)).collect();
    assert_eq!(pin.iter().copied().collect::<HashSet<_>>(), kept, "closed: the loaded list photos stay pinned");
    assert!(entry(7).iter().all(|i| !pin.contains(i)), "closed: the not-loaded ones are not pinned");
}

/// v0.8.130 (W2-2, ledger L26): THE UI'S BULK MIRROR ANSWERS THE SAME QUESTION AS RUST.
///
/// `bulk-actions-armed` is what makes every plural control glow and enable, and it must agree with
/// `support::bulk_actions_allowed` state for state — a mirror that drifts is a control that glows
/// while the dispatch it advertises is inert, or worse, the reverse.
///
/// v0.8.135 (W1): this row used to drive `bulk-armed`, the KEYBOARD's four-term mirror, against
/// `bulk_keys_allowed`. Both are gone with the owner's supersession of N1, so the rows moved onto
/// the one mirror that survives — including the `sel_open` sweep, which is now an assertion that the
/// panel CANNOT move the answer rather than that it must.
///
/// FALSIFIER (L28): drop either dormancy term from the Slint expression and the compare or
/// immersive row reddens; re-add `root.sel-open &&` to it and the supersession block reddens.
#[test]
fn the_bulk_armed_mirror_agrees_with_the_rust_gate() {
    let app = boot();
    for (sel_open, immersive, compare, count) in [
        (true, false, false, 12),
        (false, false, false, 12),
        (true, true, false, 12),
        (false, true, false, 12),
        (true, false, true, 12),
        (false, false, true, 12),
        (true, false, false, 0),
        (false, false, false, 0),
    ] {
        app.set_sel_open(sel_open);
        app.set_immersive(immersive);
        app.set_compare(compare);
        app.set_count_selected(count);
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        assert_eq!(
            app.get_bulk_actions_armed(),
            crate::support::bulk_actions_allowed(count as usize, compare, immersive),
            "mirror drift at (sel_open {sel_open}, immersive {immersive}, compare {compare}, count {count})"
        );
    }
    // THE SUPERSESSION, as a differential the mirror alone can carry: the Review panel is not a
    // term. Same selection, same modes, panel open and shut — one answer.
    app.set_immersive(false);
    app.set_compare(false);
    app.set_count_selected(12);
    app.set_sel_open(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(app.get_bulk_actions_armed(), "panel open, 12 selected");
    app.set_sel_open(false);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(app.get_bulk_actions_armed(), "…and panel SHUT: the keys stay plural (W1, owner)");
    app.set_immersive(false);
    app.set_compare(false);
    app.set_count_selected(0);
}

/// **THE REVIEW GRID'S ROW PITCH, MEASURED OFF THE SHIPPED TILES.**
///
/// The panel places its rows by `SEL_ROW_PITCH` (`review_rows.rs`, `Lay`: the window of rows and
/// its spacers, the opening recentre of ruling Q11, the pin's follow), and at row 200 a 2px/row
/// error puts the shot the panel opened to show off screen - so the number has to be measured, not
/// transcribed.
///
/// This mounts the real Review panel on a short list (every row real) and reads a real `SelTile`'s
/// height plus the real distance between two consecutive rows' tiles off the element tree. On a
/// long list, scrolled, in both looks: `review_rows_tests.rs`,
/// `the_writers_geometry_is_what_the_panel_lays_out` (every real tile against `Lay`).
///
/// FALSIFIER (L28): change `gridcol`'s 18px row `spacing`, its 9px side padding, the 18px column
/// gutter, the 500px panel width or the 20px body padding in main_window.slint - or `SelTile`
/// `imgslot`'s `width * 2 / 3` in filmstrip.slint - without moving the `SEL_*` constants, and the
/// matching assert below reddens with the measured number. That is the exact omission v0.8.135 made
/// and A3 had to find by hand nineteen versions later.
#[test]
fn the_review_grids_row_pitch_is_measured_off_the_shipped_tiles() {
    let app = boot();
    review_panel(&app, sel_rows_marked(4, false, false));
    // The tiles that are actually mounted and laid out (a Flickable-clipped one reports zero size).
    let mut tiles: Vec<(f32, f32, f32)> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "SelTile")
            .filter(|e| e.size().width > 1.0)
            .map(|e| (e.absolute_position().x, e.absolute_position().y, e.size().height))
            .collect();
    assert!(tiles.len() >= 4, "the rig needs two full rows of tiles (got {})", tiles.len());
    tiles.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));

    // (1) TILE HEIGHT — the image box (width × 2/3) + caption spacing + the caption row.
    let measured_h = tiles[0].2;
    assert!(
        (measured_h - crate::review_rows::SEL_TILE_H).abs() < 0.51,
        "SEL_TILE_H is {} but a shipped tile measures {measured_h}",
        crate::review_rows::SEL_TILE_H
    );

    // (2) ROW PITCH — the vertical distance between row 0's tile and row 1's. This is the number
    //     `Lay` places the rows by (`review_rows.rs`: `Lay::window`, `Lay::recenter`).
    let row0_y = tiles[0].1;
    let row1_y = tiles.iter().map(|t| t.1).find(|y| *y > row0_y + 1.0).expect("a second row");
    let measured_pitch = row1_y - row0_y;
    assert!(
        (measured_pitch - crate::review_rows::SEL_ROW_PITCH).abs() < 0.51,
        "SEL_ROW_PITCH is {} but the shipped rows sit {measured_pitch}px apart",
        crate::review_rows::SEL_ROW_PITCH
    );

    // (3) COLUMN PITCH is the same chain read across, so a gutter/padding edit cannot hide in the
    //     one axis the loader does not divide by.
    let col_gap = tiles[1].0 - tiles[0].0;
    let tile_w = (crate::review_rows::SEL_GRID_W - 2.0 * crate::review_rows::SEL_GRID_PAD_X - crate::review_rows::SEL_COL_GAP) / 2.0;
    assert!(
        (col_gap - (tile_w + crate::review_rows::SEL_COL_GAP)).abs() < 0.51,
        "the two columns sit {col_gap}px apart; the chain says {}",
        tile_w + crate::review_rows::SEL_COL_GAP
    );
    app.set_sel_open(false);
}

/// v0.8.133 (A-F1 / A-F3) / v0.8.135 (W4) - **THE SELECTION GLOW HAS ROOM, ON ALL FOUR SIDES.**
///
/// The owner reported the glow as half-missing and too intense, and both were one fact: a 20px
/// outward halo with a +6px bias, on a 224px tile inside a Flickable that clips flush with the outer
/// column edges. v0.8.133 answered it by casting INWARD from a caster inset 6px inside the cell -
/// which worked, and cost the photograph 6px on every side for ever. The owner's second feel-test
/// rejected that mat, so v0.8.135 casts OUTWARD again at the filmstrip's 9px/+2px and buys the
/// clearance in the GRID: 9px left/right padding, 7px top (9-2), 11px bottom (9+2), and 18px gaps
/// in both axes (9+9 across, 11+7 down). The tile is 212px - exactly what the v0.8.133 photograph
/// measured inside its mat - so the picture did not change size; only who pays for the halo did.
///
/// WHAT THIS ROW CAN AND CANNOT SEE. Slint's `drop-shadow-*` properties are not readable from the
/// element tree (the same limit the v0.8.122 M5 fade rows state about `more:`), so BLUR and OFFSET
/// are quoted here as constants and everything else is measured. That makes this a CLEARANCE row:
/// it proves the room the shipped 9/2 needs exists on every flank of every tile, and that no two
/// tiles' halo footprints intersect. Raising the blur in filmstrip.slint without moving these
/// numbers is the one regression it cannot catch - said, rather than implied covered.
///
/// FALSIFIER (L28): restore `spacing: Theme.space-3` (12px) on `gridcol` or on its rows and the
/// gap block reddens by 6px; drop any one of the four `gridcol` paddings and the matching viewport
/// block reddens; re-inset the caster (put `photobox` back) and block 1 reddens.
#[test]
fn the_review_tile_glow_is_bounded_by_its_own_tile() {
    let app = boot();
    review_panel(&app, sel_rows_marked(3, false, true));
    // The shipped halo, from filmstrip.slint's `imgbox`. Not readable through the element tree.
    const BLUR: f32 = 9.0;
    const OFF_Y: f32 = 2.0;
    let (reach_x, reach_up, reach_down) = (BLUR, BLUR - OFF_Y, BLUR + OFF_Y);

    let cells: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "SelTile::imgbox")
        .filter(|e| e.size().width > 1.0)
        .collect();
    let tiles: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "SelTile")
        .filter(|e| e.size().width > 1.0)
        .collect();
    let flick = crate::test_rig::find(&app, "MainWindow::selwrap / ReviewPanel::selflick").into_iter()
        .find(|e| e.size().width > 1.0)
        .expect("the Review grid's Flickable - the element that clips");
    assert!(cells.len() >= 4, "the Review grid mounts its tiles (found {} cells)", cells.len());
    assert_eq!(cells.len(), tiles.len(), "one cell per tile");
    assert!(
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "SelTile::photobox").next().is_none(),
        "`photobox` is back - the inward caster and its 6px mat are what W4 removed"
    );

    // (1) THE CASTER IS THE CELL. Flush with the tile on every side, so the halo it throws is a
    //     halo AROUND the photograph rather than a ring inside a mat.
    for (c, t) in cells.iter().zip(tiles.iter()) {
        let (cp, cs) = (c.absolute_position(), c.size());
        let (tp, ts) = (t.absolute_position(), t.size());
        assert!((cp.x - tp.x).abs() < 0.51, "the cell is inset {}px from its tile", cp.x - tp.x);
        assert!((cs.width - ts.width).abs() < 0.51, "the cell is {}px narrower than its tile", ts.width - cs.width);
        assert!((cs.width - 212.0).abs() < 1.0, "the ruled tile width is 212px (got {})", cs.width);
    }

    // (2) THE VIEWPORT HAS THE CLEARANCE, per side, per tile. `selflick` is the binding clip, and
    //     every flank of every tile has at least the halo's reach on that side.
    let (fp, fs) = (flick.absolute_position(), flick.size());
    for c in &cells {
        let (cp, cs) = (c.absolute_position(), c.size());
        assert!(cp.x - fp.x >= reach_x - 0.51, "left clearance {} < {reach_x}", cp.x - fp.x);
        assert!(
            (fp.x + fs.width) - (cp.x + cs.width) >= reach_x - 0.51,
            "right clearance {} < {reach_x}",
            (fp.x + fs.width) - (cp.x + cs.width)
        );
        assert!(cp.y - fp.y >= reach_up - 0.51, "top clearance {} < {reach_up}", cp.y - fp.y);
        assert!(
            (fp.y + fs.height) - (cp.y + cs.height) >= reach_down - 0.51,
            "bottom clearance {} < {reach_down}",
            (fp.y + fs.height) - (cp.y + cs.height)
        );
    }

    // (3) NO TWO HALOES TOUCH. Each cell's halo FOOTPRINT (the cell grown by its per-side reach) is
    //     pairwise disjoint - which is the "a selected pair was the hottest thing on the panel"
    //     doubling, gone by construction rather than by tuning a radius.
    for a in &cells {
        for b in &cells {
            let (ap, asz) = (a.absolute_position(), a.size());
            let (bp, bsz) = (b.absolute_position(), b.size());
            if (ap.x - bp.x).abs() < 0.01 && (ap.y - bp.y).abs() < 0.01 {
                continue;
            }
            let (al, ar) = (ap.x - reach_x, ap.x + asz.width + reach_x);
            let (at, ab) = (ap.y - reach_up, ap.y + asz.height + reach_down);
            let (bl, br) = (bp.x - reach_x, bp.x + bsz.width + reach_x);
            let (bt, bb) = (bp.y - reach_up, bp.y + bsz.height + reach_down);
            let disjoint = ar <= bl + 0.51 || br <= al + 0.51 || ab <= bt + 0.51 || bb <= at + 0.51;
            assert!(
                disjoint,
                "two tile HALOES overlap - {ap:?}/{asz:?} vs {bp:?}/{bsz:?} (reach {reach_x}/{reach_up}/{reach_down})"
            );
        }
    }
    app.set_sel_open(false);
}

/// v0.8.133 (A-F4, BUG) - **THE REJECT BANDS STOP PAINTING OVER THE IDENTITY RIM.**
///
/// v0.8.129 ruled that while a tile is SELECTED the white rim wins over every other claimant, reject
/// included. The source said so and the screen did not: the two red bands were 100%x100% children
/// drawn AFTER `imgbox`'s own border, and Slint draws a border INSIDE the element's bounds - so the
/// 5px 24%-red band landed directly on the 1-2px white rim and composited it to a pink #f3cdce. The
/// band wrapper is inset by the LIVE rim weight now, so the bands begin where the rim ends.
///
/// FALSIFIER (L28): restore `width: 100%; height: 100%` (drop the `x`/`y` inset) on the band wrapper
/// and this row reddens by exactly the rim weight.
#[test]
fn the_reject_band_never_covers_the_identity_border() {
    let app = boot();
    review_panel(&app, sel_rows_marked(2, true, true));
    let cells: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "SelTile::imgbox")
        .filter(|e| e.size().width > 1.0)
        .collect();
    let bands: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "SelTile::rejband")
        .filter(|e| e.size().width > 1.0)
        .collect();
    assert!(!bands.is_empty(), "a rejected tile mounts its inner-glow bands");
    assert_eq!(cells.len(), bands.len(), "one band wrapper per rejected tile");
    // The rim is `border-select-w` at rest; the assertion is against that weight - a band that clears
    // the resting rim clears the rim, which is the ruling this row exists to make literal.
    let rim = app.global::<ui::Theme>().get_border_select_w();
    assert!(rim > 0.0);
    for (c, b) in cells.iter().zip(bands.iter()) {
        let (cp, cs) = (c.absolute_position(), c.size());
        let (bp, bs) = (b.absolute_position(), b.size());
        assert!(bp.x - cp.x >= rim - 0.01, "the band starts {}px in; the rim is {rim}px", bp.x - cp.x);
        assert!(bp.y - cp.y >= rim - 0.01, "...on the top edge too ({})", bp.y - cp.y);
        assert!((cp.x + cs.width) - (bp.x + bs.width) >= rim - 0.01, "...and the right");
        assert!((cp.y + cs.height) - (bp.y + bs.height) >= rim - 0.01, "...and the bottom");
    }
    app.set_sel_open(false);
}

/// v0.8.133 (D) - **BOTH PREVIEWS ARE DORMANT WHEREVER THE GESTURE IS REFUSED.**
///
/// A preview is a promise about a click. `sel-gesture-kind` refuses in compare, in immersive AND
/// under a modal; `sel-preview` carried only the first two, so with a confirm dialog up, holding
/// Shift lit the current photo's tile for a click the classifier would have thrown away. The Ctrl
/// twin this wave adds would have inherited the same hole. Both read ONE predicate now, and this row
/// walks the whole matrix against the classifier itself rather than against a copy of its terms.
///
/// FALSIFIER (L28): drop `!modal-open` from `sel-affordance-live` and the modal rows redden; drop
/// `!compare` and the compare rows redden; bind `sel-ctrl-preview` to `ctrl-held` alone and every
/// dormant row reddens.
#[test]
fn both_selection_previews_are_dormant_wherever_the_gesture_is_refused() {
    let app = boot();
    app.set_shift_held(true);
    app.set_ctrl_held(true);
    let mut refusals = 0;
    for (compare, immersive, modal) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (false, false, true),
        (true, true, true),
    ] {
        app.set_compare(compare);
        app.set_immersive(immersive);
        app.set_settings_open(modal); // one of `modal-open`'s seven terms
        let live = app.invoke_sel_gesture_kind(true, false) >= 0;
        if !live {
            refusals += 1;
        }
        assert_eq!(
            app.get_sel_preview(),
            live,
            "shift preview vs the classifier at (compare {compare}, immersive {immersive}, modal {modal})"
        );
        assert_eq!(
            app.get_sel_ctrl_preview(),
            live,
            "ctrl preview vs the classifier at (compare {compare}, immersive {immersive}, modal {modal})"
        );
        assert_eq!(app.get_sel_affordance_live(), live, "...and both read the ONE published predicate");
    }
    assert_eq!(refusals, 4, "the matrix really does contain refusals - otherwise the row proves nothing");
    // ...and the modifiers are what turn a live affordance into a preview: neither held, no preview.
    app.set_compare(false);
    app.set_immersive(false);
    app.set_settings_open(false);
    app.set_shift_held(false);
    app.set_ctrl_held(false);
    assert!(app.get_sel_affordance_live(), "the affordance is live");
    assert!(!app.get_sel_preview() && !app.get_sel_ctrl_preview(), "...but nothing is held, so nothing previews");
}

/// v0.8.133 (B) - **THE NESTED x HAS ITS OWN HOVER STEP, AND THE SIZE THE HOUSE GIVES ONE.**
///
/// The x was 18px against the three house precedents' 22-28px, and its 15% white wash landed on a
/// chip J4's hot-OR had ALREADY lifted to `well-hover` - so the step the pointer produced was
/// #2e2e2e -> #4d4d4d, which is below threshold. The opaque `hover-flat` is the IconBtn
/// `visible-flat-hover` split and is a real rung off that lit body; on the ACTIVE chip the body is
/// saturated accent, where theme.slint already records that a white wash barely moves, so that arm
/// keeps the translucent `hover` (which over accent IS the visible one).
///
/// FALSIFIER (L28): revert the x to 18px/radius-xs and block 1 reddens; make both arms use
/// `Theme.hover` again and block 2's inactive assert reddens (the wash equals the chip body's own
/// hover fill, i.e. no step at all).
#[test]
fn the_selected_chip_x_has_its_own_hover_step() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    app.set_immersive(false);
    app.set_sel_open(true);
    app.set_count_selected(12);
    app.set_selected_chip_label("Selected 12".into());
    hover(&app, 700.0, 400.0);
    // (1) the size the house gives a nested x - the Rated digit chip's 22px/radius-sm tier.
    let x = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "SelectedChip::selchipx")
        .find(|e| e.size().width > 1.0)
        .expect("the Selected chip's nested x is mounted");
    let sz = x.size();
    assert!((sz.width - 22.0).abs() < 0.51 && (sz.height - 22.0).abs() < 0.51, "the x is {sz:?}, not 22x22");

    // (2) THE TOKEN STEP, in both states. `hover-flat` is what the x paints over a chip body already
    //     sitting at `well-hover`; they must differ, or the pointer produces no step at all.
    let th = app.global::<ui::Theme>();
    assert_ne!(
        (th.get_hover_flat().red(), th.get_hover_flat().green(), th.get_hover_flat().blue()),
        (th.get_well_hover().red(), th.get_well_hover().green(), th.get_well_hover().blue()),
        "the INACTIVE x wash must be a real rung off the chip's own lit body"
    );
    // On the active chip the body is accent and the wash is translucent white over it - a step iff
    // the composite differs from accent, which the flatten arithmetic decides.
    let (a, h) = (th.get_accent(), th.get_hover());
    let comp = flatten([a.red(), a.green(), a.blue()], [h.red(), h.green(), h.blue()], h.alpha());
    assert_ne!(comp, [a.red(), a.green(), a.blue()], "the ACTIVE x wash must move the accent body");
    app.set_sel_open(false);
    app.set_count_selected(0);
}


// ═══════════════════════════════════════════════════════════════════════════════════════════════
//  v0.8.135 (THE FEEDBACK WAVE) — the owner's second feel-test, as rows
// ═══════════════════════════════════════════════════════════════════════════════════════════════

/// v0.8.135 (W2a) — **THE REVIEW PANEL'S EMPTY SPACE CLEARS, AND ITS TILES STILL DO NOT.**
///
/// The panel opened with ONE bare `TouchArea {}` at the top of its glass, there to keep the stage
/// under it inert. It also absorbed the grid's gutters, its margins and everything past the last
/// tile — the largest expanse of genuine empty space in the app — so a click there answered nothing
/// at all. The clearing area is the first child of the `selgrid` wrapper now, which is exactly the
/// grid's own rectangle and is declared before the Flickable that holds the tiles.
///
/// FALSIFIER (L28): delete the wrapper's TouchArea and row 1 reddens; move it AFTER the Flickable
/// (or put it inside the viewport) and row 2 reddens — it would swallow every tile click.
#[test]
fn the_review_panels_empty_space_clears_the_selection() {
    use i_slint_core::items::PointerEventButton;
    use std::cell::Cell;
    use std::rc::Rc;
    let app = boot();
    review_panel(&app, sel_rows_marked(2, false, false));
    let clears = Rc::new(Cell::new(0i32));
    let jumps = Rc::new(Cell::new(0i32));
    {
        let c = clears.clone();
        app.on_clear_selection(move || c.set(c.get() + 1));
    }
    {
        let j = jumps.clone();
        app.on_sel_jump(move |_| j.set(j.get() + 1));
    }
    let grid = crate::test_rig::find(&app, "MainWindow::selwrap / ReviewPanel::selgrid").into_iter()
        .find(|e| e.size().width > 1.0)
        .expect("the Review grid's clearing wrapper");
    let (gp, gs) = (grid.absolute_position(), grid.size());
    // (1) THE LEFT GUTTER — inside the grid rectangle, left of the first tile column (the 9px pad
    //     W4 added for the halo). Empty space by construction, at any scroll offset.
    click(&app, gp.x + 4.0, gp.y + gs.height / 2.0, PointerEventButton::Left);
    assert_eq!(clears.get(), 1, "the grid's own gutter is empty space and clears");
    assert_eq!(jumps.get(), 0, "…without navigating anywhere");
    // (2) A TILE is declared after it, inside the Flickable, so it still owns its own hits.
    let cell = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "SelTile::imgbox")
        .find(|e| e.size().width > 1.0)
        .expect("a Review tile is mounted");
    let (cp, cs) = (cell.absolute_position(), cell.size());
    click(&app, cp.x + cs.width / 2.0, cp.y + cs.height / 2.0, PointerEventButton::Left);
    assert_eq!(jumps.get(), 1, "a tile still jumps");
    assert_eq!(clears.get(), 1, "…and the clearing area never saw that click");
    app.set_sel_open(false);
}

/// v0.8.135 (W2b) — **THE DOCK'S RIGHT LANE CLEARS TOO.**
///
/// The dock's background TouchArea is declared BEFORE the Flickable; the hide-pill proximity lane is
/// declared after it and covers the right 8px for the dock's full height. So an 8px column that
/// looks exactly like dock background — and reads as dock background to anyone clicking it — was the
/// one part of the dock's empty space that answered nothing.
///
/// FALSIFIER (L28): drop the lane's `clicked` arm and this row reddens; give the same arm to the
/// scrollbar's `gbarta` and a SEEK would clear the selection, which is why it deliberately has none.
#[test]
fn the_dock_hover_lane_clears_the_selection() {
    use i_slint_core::items::PointerEventButton;
    use std::cell::Cell;
    use std::rc::Rc;
    let app = boot();
    app.set_grid_open(true);
    app.set_grid_cols(3);
    app.set_grid_win_y(8.0);
    let items: Vec<ui::FilmItem> = (0..3)
        .map(|i| ui::FilmItem {
            badge: slint::format!("JPG"),
            number: slint::format!("{i}"),
            idx: i,
            ..Default::default()
        })
        .collect();
    app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(items)));
    hover(&app, 600.0, 300.0);
    let clears = Rc::new(Cell::new(0i32));
    {
        let c = clears.clone();
        app.on_clear_selection(move || c.set(c.get() + 1));
    }
    // The lane is the dock's last 8px. The scrollbar that would replace it needs a grid taller than
    // its viewport, which three tiles are not — so this is the "otherwise" state the lane owns.
    assert!(app.get_grid_virtual_h() <= app.get_grid_vp_h(), "the scrollbar is not mounted here");
    let lane_x = app.get_grid_dock_w() - 4.0;
    click(&app, lane_x, 500.0, PointerEventButton::Left);
    assert_eq!(clears.get(), 1, "the 8px lane is dock background and clears");
    app.set_grid_open(false);
}

/// v0.8.135 (W6, OWNER VETO) — **A REVIEW TILE'S BADGES EDIT THE PHOTOGRAPH THEY ARE DRAWN ON.**
///
/// v0.8.130 gave a selected tile's flag/reject badges the bulk glow AND the bulk dispatch, so the
/// corner square over ONE thumbnail wrote to twelve photographs. The owner's second feel-test ruled
/// the whole tile single-photo, permanently: the plural mouse surfaces are the EXIF cull row and the
/// two context menus, each of which glows and carries a counted, directed label beside it.
///
/// FALSIFIER (L28): restore `toggle-flag => { if (root.bulk-armed && row.a.selected) {
/// root.bulk-mark(0); } … }` at the mount and the dispatch row reddens.
#[test]
fn a_review_tiles_badges_are_single_photo_whatever_is_selected() {
    use i_slint_core::items::PointerEventButton;
    use std::cell::RefCell;
    use std::rc::Rc;
    let app = boot();
    // The state the veto is about: a live selection, this tile inside it.
    app.set_count_selected(12);
    review_panel(&app, sel_rows_marked(2, false, true));
    assert!(app.get_bulk_actions_armed(), "the plural gate IS armed — so the tile is standing itself down");
    let flags: Rc<RefCell<Vec<i32>>> = Rc::new(RefCell::new(Vec::new()));
    let bulk: Rc<RefCell<Vec<i32>>> = Rc::new(RefCell::new(Vec::new()));
    {
        let f = flags.clone();
        app.on_sel_toggle_flag(move |i, from_menu| { assert!(!from_menu, "a tile badge is not a menu"); f.borrow_mut().push(i) });
    }
    {
        let b = bulk.clone();
        app.on_bulk_mark(move |k| b.borrow_mut().push(k));
    }
    let badge = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "SelTile::fbta")
        .find(|e| e.size().width > 1.0)
        .expect("the tile's flag badge");
    let (bp, bs) = (badge.absolute_position(), badge.size());
    click(&app, bp.x + bs.width / 2.0, bp.y + bs.height / 2.0, PointerEventButton::Left);
    assert_eq!(*flags.borrow(), vec![0], "the badge flagged THIS tile's photograph (idx 0)");
    assert!(bulk.borrow().is_empty(), "…and dispatched no bulk mark at all");

    app.set_sel_open(false);
    app.set_count_selected(0);
}

/// v0.8.135 (W8, owner rule) — **THE GENERIC OPEN LANDS ON THE WORK; A PRE-SET OPEN DOES NOT.**
///
/// The `s` key and the title-bar Review button promise no category, so they land on "Selected" while
/// a selection exists and on the "Reviewed" default otherwise. The rule lives at the TOGGLE, not
/// inside the shared `open-sel-panel()` body — because the rotation reminder and the count chips all
/// run that body and the reminder pre-sets filter 4, which it must keep.
///
/// FALSIFIER (L28): drop the `if (root.sel-open)` guard and the refused-open row reddens.
#[test]
fn the_generic_review_open_lands_on_the_selection_when_there_is_one() {
    let app = boot();
    app.set_immersive(false);
    app.set_compare(false);
    let filters = std::rc::Rc::new(std::cell::RefCell::new(Vec::<i32>::new()));
    {
        let f = filters.clone();
        app.on_set_filter(move |i| {
            f.borrow_mut().push(i);
        });
    }
    // (1) A SELECTION EXISTS → Selected (mode 5).
    app.set_sel_open(false);
    app.set_count_selected(12);
    app.invoke_toggle_sel_panel();
    assert!(app.get_sel_open(), "the panel opened");
    assert_eq!(*filters.borrow(), vec![5], "the generic open lands on Selected");
    // (2) NOTHING SELECTED → the Reviewed default (mode 0).
    filters.borrow_mut().clear();
    app.set_sel_open(false);
    app.set_count_selected(0);
    app.invoke_toggle_sel_panel();
    assert_eq!(*filters.borrow(), vec![0], "…and on Reviewed when there is nothing selected");
    // (3) A REFUSED OPEN FILES NOTHING. `modal-blocking` stands the shared body down, and a landing
    //     applied anyway would silently re-file the view for the next open that succeeds.
    filters.borrow_mut().clear();
    app.set_sel_open(false);
    app.set_count_selected(12);
    ask_confirm(&app, ConfirmKind::Delete); // a modal owns the screen
    app.invoke_toggle_sel_panel();
    assert!(!app.get_sel_open(), "the shared body refused");
    assert!(filters.borrow().is_empty(), "…so nothing was filed");
    app.set_confirm_kind(0);
    app.set_sel_open(false);
    app.set_count_selected(0);
}

/// v0.8.135 (W12 b) — **THE SHIFT PATH, END TO END, ON A REAL WINDOW.**
///
/// The owner reported "hold shift start-end selecting did not work". The cause is the span's
/// no-anchor degradation (pinned by `the_shift_range_spans_displayed_order_and_degrades_safely` in
/// selection_bulk_tests.rs), but that had to be established rather than assumed
/// — a Shift+click travels through the classifier, a per-surface receiver and the displayed-order
/// resolver before it reaches `set_range`, and W1/W6 both edited surfaces on that route. This row
/// walks it: the classifier's kind-1 arm, the receiver that forwards it, and the scope flag that
/// decides which order the span is measured in.
///
/// FALSIFIER (L28): return -1 for the shift-only case in `sel-gesture-kind` and row 1 reddens; pass
/// `true` for `from_panel` at the dock's receiver and the scope row reddens (a dock range would be
/// measured against the Review panel's filtered feed); drop the `!root.compare` term from the
/// classifier and the dormancy row reddens.
#[test]
fn a_shift_click_reaches_the_range_path_from_every_surface() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let app = boot();
    // (1) THE CLASSIFIER. Shift alone is the REPLACING range; the other three arms are unchanged.
    assert_eq!(app.invoke_sel_gesture_kind(false, true), 1, "Shift alone = the replacing range");
    assert_eq!(app.invoke_sel_gesture_kind(true, false), 0, "Ctrl = toggle");
    assert_eq!(app.invoke_sel_gesture_kind(true, true), 2, "Ctrl+Shift = the additive range");
    assert_eq!(app.invoke_sel_gesture_kind(false, false), -1, "a plain click is not a gesture");
    // …and its dormancy, which every surface inherits rather than re-implements.
    for set in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        app.set_compare(set.0);
        app.set_immersive(set.1);
        app.set_settings_open(set.2);
        assert_eq!(app.invoke_sel_gesture_kind(false, true), -1, "dormant at {set:?}");
    }
    app.set_compare(false);
    app.set_immersive(false);
    app.set_settings_open(false);

    // (2) THE RECEIVER, on the grid dock — and the SCOPE flag it forwards. `false` means "measure
    //     the span against the whole folder", which is what the dock displays.
    app.set_grid_open(true);
    app.set_grid_cols(3);
    app.set_grid_win_y(8.0);
    let items: Vec<ui::FilmItem> = (0..7)
        .map(|i| ui::FilmItem { badge: slint::format!("JPG"), number: slint::format!("{i}"), idx: i, ..Default::default() })
        .collect();
    app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(items)));
    hover(&app, 600.0, 300.0);
    let gestures: Rc<RefCell<Vec<(i32, i32, bool)>>> = Rc::new(RefCell::new(Vec::new()));
    {
        let g = gestures.clone();
        app.on_sel_gesture(move |i, k, p| g.borrow_mut().push((i, k, p)));
    }
    let (tx, ty) = (8.0 + 128.0 + 60.0, 44.0 + 8.0 + 88.0 + 40.0); // tile #4, the rig's pinned pitch
    click_mod(&app, tx, ty, false, true);
    assert_eq!(
        *gestures.borrow(),
        vec![(4, 1, false)],
        "a bare Shift+click on a dock tile IS a replacing range over the whole folder"
    );
    app.set_grid_open(false);
}

/// v0.8.135 (W9) — **CTRL+D DESELECTS, BESIDE CTRL+A, UNDER THE SAME GATE.**
///
/// Ctrl+A had no inverse: every clearing route was a mouse gesture or Esc (which also closes things).
/// D is verified free of any other arm in this FocusScope. It routes through `clear-selection`, the
/// one clearing body, so it inherits the A-4 category fallback and the >=3 Restore offer.
///
/// FALSIFIER (L28): drop the `!compare` term from the chord and the compare row reddens; route it at
/// a bare `sel-clear` instead of the shared callback and the handler's own recovery would be missed —
/// which is why the arm calls the callback the menus call.
#[test]
fn ctrl_d_clears_the_selection_wherever_ctrl_a_would_build_one() {
    use std::cell::Cell;
    use std::rc::Rc;
    let app = boot();
    let clears = Rc::new(Cell::new(0i32));
    let alls = Rc::new(Cell::new(0i32));
    {
        let c = clears.clone();
        app.on_clear_selection(move || c.set(c.get() + 1));
    }
    {
        let a = alls.clone();
        app.on_select_all_displayed(move || a.set(a.get() + 1));
    }
    // The chord's own grammar, exactly as the Ctrl+A row drives it: Control DOWN, the letter, both up.
    let chord = |app: &ui::MainWindow, letter: &str| {
        use slint::platform::{Key, WindowEvent};
        app.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
        app.window().dispatch_event(WindowEvent::KeyPressed { text: letter.into() });
        app.window().dispatch_event(WindowEvent::KeyReleased { text: letter.into() });
        app.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
        i_slint_core::properties::ChangeTracker::run_change_handlers();
    };
    app.set_compare(false);
    app.set_immersive(false);
    chord(&app, "d");
    chord(&app, "a");
    assert_eq!(clears.get(), 1, "bare browse: Ctrl+D clears the selection");
    assert_eq!(alls.get(), 1, "…and its twin still builds one (so the chord family still reads)");
    // THE DORMANCY PAIR — the chord states its own gate, above the capture funnel.
    for (compare, immersive) in [(true, false), (false, true)] {
        app.set_compare(compare);
        app.set_immersive(immersive);
        chord(&app, "d");
        assert_eq!(clears.get(), 1, "compare {compare} / immersive {immersive}: the chord stands down");
        app.set_compare(false);
        app.set_immersive(false);
    }
    // …under a modal, and while a rebind row is listening.
    app.set_settings_open(true);
    chord(&app, "d");
    assert_eq!(clears.get(), 1, "under a modal: dormant");
    app.set_settings_open(false);
    app.set_capture_armed(true);
    chord(&app, "d");
    assert_eq!(clears.get(), 1, "a listening rebind row owns the keyboard");
    app.set_capture_armed(false);
    chord(&app, "d");
    assert_eq!(clears.get(), 2, "…and it comes back the moment the capture ends");
    // D IS FREE: the same key WITHOUT Control must not reach the clearing body (it is the plain
    // browse/keymap funnel's), or the chord would be indistinguishable from a stray keystroke.
    key(&app, slint::platform::Key::Escape); // settle any latched state
    let before = clears.get();
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: "d".into() });
    app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text: "d".into() });
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert_eq!(clears.get(), before, "a bare `d` is not a deselect");
}

/// ── v0.8.187 (W2, audit M2) — **THE MOVE ADVISORY FOLLOWS THE PLACEHOLDER SET.** ─────────────────
///
/// The Review panel tells the confirm dialog the move's cloud line (`confirm_dialog::State::tell_move`)
/// — "N cloud-only files will be downloaded by this operation." — from `cloud_tagged`, inside a block gated on `(sel_gen, gen, select_gen)`.
/// `step_cloud_retry` SHRINKS that set with no generation bump of any kind (a placeholder that
/// finished hydrating is dropped from it the moment its retry decodes), so the sentence kept quoting
/// a download the folder no longer owed until some unrelated edit happened to move one of the three.
/// The out-column key one block below took exactly this term in v0.8.131 (F-P8) and left this one.
///
/// The differential is the whole point: block (2) moves NOTHING except the placeholder set.
///
/// RED-FIRST / FALSIFIER (L28): drop the fourth slot from `count_key` (back to the shipped
/// `(sel_gen, gen_now, select_gen)`) and block (2) reddens — the notice still names two files after
/// one of them has hydrated.
#[test]
fn the_move_download_advisory_follows_the_live_placeholder_set() {
    use crate::review_selection::test_step_selection as step_selection;
    use crate::tick::FastCache;
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    let app = boot();
    app.set_sel_open(true);
    app.set_sel_rating_filter(-1);
    let shots: Vec<crate::Shot> = (0..6)
        .map(|i| crate::Shot {
            id: i,
            name: format!("HWU_{i:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(format!("C:/rig/HWU_{i:04}.jpg"))),
            kind: crate::SrcKind::Jpeg,
            cloud_placeholder: true,
            sniffed: None,
        })
        .collect();
    let plan = crate::support::plan_from_shots(&shots);
    let cache = RefCell::new(FastCache::new());
    let film = crate::Film::new();
    let thumb_gen = Cell::new(0u64);
    let (thumb_req, _rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
    let ratings = RefCell::new(vec![0i32; 6]);
    // Two REJECTED shots — the Move advisory is mark-based (the F-P8 note explains why it stays so).
    let mut mk = vec![0u8; 6];
    mk[1] = crate::MARK_REJECT;
    mk[3] = crate::MARK_REJECT;
    let marks = RefCell::new(mk);
    let filter_mode = Cell::new(0i32);
    let sel_gen = Cell::new(7u64);
    let select = RefCell::new(crate::support::SelectSet::default());
    let select_gen = Cell::new(0u64);
    let last_sel_key = Cell::new((u64::MAX, i32::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX));
    let last_count_key = Cell::new((u64::MAX, u64::MAX, u64::MAX, u64::MAX));
    let last_out_key = Cell::new((u64::MAX, u64::MAX, u64::MAX, i32::MIN, i32::MIN, i32::MIN, i32::MIN));
    let sel_rated_sig = Cell::new((0i32, 0u64));
    let last_sel_log = Cell::new((i32::MIN, i32::MIN, usize::MAX, usize::MAX, usize::MAX, i32::MIN, u64::MAX));
    let last_sel_view = Cell::new((false, u64::MAX));
    let sel_vp_prog: Cell<Option<crate::support::PanelMemo>> = Cell::new(None);
    let sel_model = slint::VecModel::<ui::SelTileRow>::default();
    let rot = crate::RotState::new(false);
    let cloud: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let fast_gen = Cell::new(0u64);
    let run = || {
        step_selection(
            &app, 0, 6, 1, &shots, &plan, &ratings, &marks, &filter_mode, &sel_gen, &select,
            &select_gen, &cache, &fast_gen, &film, &thumb_gen, &thumb_req, &last_sel_key, &last_count_key,
            &last_out_key, &sel_rated_sig, &last_sel_log, &last_sel_view, &sel_vp_prog, &sel_model,
            &rot, &cloud, &std::cell::RefCell::new(crate::review_selection::SelCache::default()), &|_: &std::path::Path, _: &std::collections::HashSet<std::ffi::OsString>| crate::support::CopyCountListing::default(),
        )
    };

    // (1) both rejected shots are cloud placeholders → the advisory names two downloads.
    cloud.borrow_mut().insert(1);
    cloud.borrow_mut().insert(3);
    run();
    assert_eq!(
        crate::test_rig::confirm_state().told().move_cloud_notice.to_string(),
        "2 cloud-only files will be downloaded by this operation.",
        "the advisory counts the INCLUDED placeholders"
    );

    // (2) THE DIFFERENTIAL: one of them finishes hydrating, exactly as `step_cloud_retry` records it
    //     — the set shrinks and NOTHING else moves. No cull edit, no selection change, no swap.
    let (sg, gg) = (sel_gen.get(), select_gen.get());
    cloud.borrow_mut().remove(&1);
    run();
    assert_eq!((sel_gen.get(), select_gen.get()), (sg, gg), "the differential really moved nothing else");
    assert_eq!(
        crate::test_rig::confirm_state().told().move_cloud_notice.to_string(),
        "1 cloud-only file will be downloaded by this operation.",
        "…and the advisory follows it down — a count with no term for the set it counts is stale by \
         construction (audit M2)"
    );

    // (3) …to empty, which HIDES the line rather than saying zero.
    cloud.borrow_mut().remove(&3);
    run();
    assert_eq!(crate::test_rig::confirm_state().told().move_cloud_notice.to_string(), "", "an empty set hides the row");
}

// ══════════════════════════════════════════════════════════════════════════════════════════════
// v1.0.0-rc (queue item 31, sheet 2.5) — REVIEW PANEL: HOVER TO PREVIEW
//
// A hover defect is LOG-SILENT — the 09-01 mac hover-flash report's own line is "Log signature:
// NONE — and that silence is the diagnosis" — so these rows and the four `hover-preview:` log lines
// are the whole of this feature's observability. Everything below either drives the REAL production
// step (`folder_grid::step_hover_preview`, with real tiers) or measures the REAL mounted card.
// ══════════════════════════════════════════════════════════════════════════════════════════════

/// A placeholder frame the testing backend accepts (no GPU, no event loop) — the `fast::tests::img`
/// construction, with dimensions, so a row can talk about an aspect ratio.
fn hp_img(w: u32, h: u32) -> slint::Image {
    slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(w, h))
}

/// A resident fast-tier frame at `turns`, as the upload drain would have inserted it.
fn hp_entry(w: u32, h: u32, turns: u8) -> crate::tick::FastEntry {
    crate::tick::FastEntry {
        rendition: Default::default(),
        img: hp_img(w, h),
        w,
        h,
        blur: std::sync::Arc::from(vec![0u8; 4].into_boxed_slice()),
        bw: 1,
        bh: 1,
        dim: 2048,
        turns,
    }
}

#[test]
fn camera_consumer_hover_loading_tracks_the_camera_picture_s_fit() {
    use crate::camera_view::Rendition;

    let app = boot();
    let rig = hp_rig();
    rig.fast.camera.configure_for_test([None; 2], [0; 2], 2048, true, false, false);
    hp_panel(&app);
    let tiles = hp_tiles(&app);
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);

    let cm = crate::support::cm_bake_key(app.get_output_gamut());
    rig.film.thumbs.borrow_mut().insert(0, (hp_img(256, 171), cm));
    hp_step(&app, &rig, 1);
    assert_eq!(app.get_sel_preview_img().size().width, 256);
    assert!(app.get_sel_preview_loading(), "a thumbnail can arrive first");

    let stored_kind = Rendition::Camera { source: (6000, 4000) };
    rig.fast.cache.borrow_mut().insert(0, crate::tick::FastEntry {
        rendition: stored_kind, ..hp_entry(360, 240, 0)
    });
    hp_step(&app, &rig, 1);
    assert_eq!(app.get_sel_preview_img().size().width, 360);
    assert!(app.get_sel_preview_loading(), "a camera picture smaller than the photo box keeps the existing fast ask");
    assert_eq!(rig.fast.hover_ask.load(std::sync::atomic::Ordering::Relaxed), 0);

    rig.fast.cache.borrow_mut().insert(0, crate::tick::FastEntry {
        rendition: stored_kind, ..hp_entry(900, 600, 0)
    });
    hp_step(&app, &rig, 1);
    assert_eq!(app.get_sel_preview_img().size().width, 900);
    assert!(!app.get_sel_preview_loading(), "a final camera picture clears the pill");
    assert_eq!(rig.fast.hover_ask.load(std::sync::atomic::Ordering::Relaxed), -1);
}

/// The four things `step_hover_preview` reads besides the window, built empty.
struct HpRig {
    fast: crate::FastTier,
    film: crate::Film,
    hover: crate::folder_grid::HoverTier,
    rot: crate::support::RotState,
}

fn hp_rig() -> HpRig {
    HpRig {
        fast: crate::FastTier::new(),
        film: crate::Film::new(),
        hover: crate::folder_grid::HoverTier::new(),
        rot: crate::support::RotState::new(false),
    }
}

/// Drive the real step once, at "At once" so the row does not have to sleep a third of a second.
fn hp_step(app: &ui::MainWindow, r: &HpRig, gen: u64) {
    crate::folder_grid::step_hover_preview(
        app,
        &r.hover,
        &r.fast,
        &r.film,
        &[],
        &r.rot,
        gen,
        std::time::Instant::now(),
    );
}

/// Mount the Review panel with four rows of tiles, the hover feature live and instant.
fn hp_panel(app: &ui::MainWindow) {
    review_panel(app, sel_rows_marked(4, false, false));
    app.set_hover_to_preview(true);
    app.set_hover_preview_instant(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
}

/// Every laid-out `SelTile`'s rect, top-to-bottom then left-to-right.
fn hp_tiles(app: &ui::MainWindow) -> Vec<(f32, f32, f32, f32)> {
    let mut v: Vec<(f32, f32, f32, f32)> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "SelTile")
            .filter(|e| e.size().width > 1.0)
            .map(|e| {
                let (p, s) = (e.absolute_position(), e.size());
                (p.x, p.y, s.width, s.height)
            })
            .collect();
    v.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));
    v
}

/// v1.0.0-rc (item 31, §3.A.1) — **THE WHOLE TILE IS THE HOVER SURFACE.**
///
/// Slint hover is EXCLUSIVE, so the pointer crossing a corner badge or one of the five caption
/// stars drops `jta.has-hover`. A hover-preview term spelled `jta.has-hover` — which is what every
/// OTHER hover consumer in `SelTile` is spelled as, correctly, for its own purpose — would blink the
/// card off inside the very tile it is previewing. `SelTile.hot` is the OR of all eight surfaces.
///
/// FALSIFIER (L28), RUN and its red quoted in the round record: replace `hot`'s body with
/// `jta.has-hover` and the badge and star legs redden with `left: -1 right: 0`.
#[test]
fn a_review_tile_reports_hover_from_every_surface_it_owns() {
    let app = boot();
    hp_panel(&app);
    let tiles = hp_tiles(&app);
    assert!(tiles.len() >= 4, "the rig needs two full rows of tiles (got {})", tiles.len());
    let (tx, ty, tw, _th) = tiles[0];

    // (1) THE TILE BODY — `jta`, which every shipped hover reader already keys on.
    let imgbox_h = tw * 2.0 / 3.0;
    hover(&app, tx + tw / 2.0, ty + imgbox_h / 2.0);
    assert_eq!(app.get_sel_hover_idx(), 0, "the tile body reports the tile");

    // (2) A CORNER BADGE — the 22px flag square, found by its own glyph so the row measures the
    //     shipped inset rather than re-deriving it.
    let flag = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "FlagGlyph")
        .map(|e| (e.absolute_position(), e.size()))
        .find(|(p, _)| p.x > tx && p.x < tx + tw && p.y > ty && p.y < ty + imgbox_h)
        .expect("tile 0's flag badge glyph");
    hover(&app, flag.0.x + flag.1.width / 2.0, flag.0.y + flag.1.height / 2.0);
    assert_eq!(
        app.get_sel_hover_idx(),
        0,
        "crossing the flag badge must NOT drop the tile's hover — Slint hover is exclusive"
    );

    // (3) A CAPTION STAR — the same question one row lower, where `Star.hov` is the only reporter.
    let star = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "Star")
        .map(|e| (e.absolute_position(), e.size()))
        .filter(|(p, s)| p.x > tx && p.x < tx + tw && p.y > ty + imgbox_h && s.width > 1.0)
        .min_by(|a, b| a.0.x.total_cmp(&b.0.x))
        .expect("tile 0's first caption star");
    hover(&app, star.0.x + star.1.width / 2.0, star.0.y + star.1.height / 2.0);
    assert_eq!(app.get_sel_hover_idx(), 0, "…and neither must a star");

    // (4) LEAVING THE TILE ENTIRELY clears it — the same edge, from the other side.
    hover(&app, 700.0, 880.0);
    assert_eq!(app.get_sel_hover_idx(), -1, "off the grid, nothing is hovered");
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31, §3.A.3) — **LEAVING TILE A FOR TILE B NEVER CLEARS B.**
///
/// The hazard has two halves. The live leg drives a real pointer from one tile to the next and
/// asserts the index ends on B. The other half is the GUARD (`else if (root.sel-hover-idx == idx)`)
/// that makes that true when the two handlers run in the other order inside one frame — Slint gives
/// no ordering promise between a departing element's `changed` and an arriving one's, and an
/// unguarded `else` clear would wipe the index B had just set. A pointer sweep cannot exhibit that
/// order on demand, so the guard is not checked here.
///
/// FALSIFIER (L28): none written; the check left is the live leg (the pointer on B leaves the index
/// on B).
#[test]
fn leaving_tile_a_for_tile_b_never_clears_b() {
    let app = boot();
    hp_panel(&app);
    let tiles = hp_tiles(&app);
    let ib = |t: (f32, f32, f32, f32)| (t.0 + t.2 / 2.0, t.1 + t.2 / 3.0);
    let (ax, ay) = ib(tiles[0]);
    let (bx, by) = ib(tiles[1]);
    hover(&app, ax, ay);
    assert_eq!(app.get_sel_hover_idx(), 0);
    hover(&app, bx, by);
    assert_eq!(app.get_sel_hover_idx(), 1, "the pointer is on B, so the index is B's");
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31, §3.A.4) — **A SCROLL UNDER A RESTING POINTER CLEARS THE HOVER.**
///
/// The Flickable moves the tiles under a pointer that has not moved, so no TouchArea fires anything
/// at all and the card would go on describing the tile that used to be there. The next pointer
/// motion re-arms it.
///
/// TWO LEGS, AND THE SECOND IS THE ONE THE CLEAR IS FOR. A WHEEL notch is itself a pointer event at
/// a position, so Slint re-runs the hit test after the scroll and the departing tile's `changed hot`
/// fires on its own — leg (1) is therefore a row about the OUTCOME, not about the handler, and it
/// passes with the handler's clear removed. (Measured: the b6 falsifier run left it green, which is
/// the L28/L49 vacuity class and is why leg (2) exists.) The RECENTRE channel is the case with no
/// pointer event of any kind — Rust writes `sel-scroll-y` and bumps the nonce, the tiles move, and
/// nothing on the pointer's side is told — and it is the case only `changed viewport-y` can catch.
///
/// FALSIFIER (L28): drop `root.sel-hover-idx = -1;` from the `changed viewport-y` handler and leg
/// (2) reddens with the stale index still published; leg (1) does not, and says so.
#[test]
fn a_scroll_under_a_resting_pointer_clears_the_hover() {
    let app = boot();
    hp_panel(&app);
    let tiles = hp_tiles(&app);
    let (tx, ty, tw, _) = tiles[0];
    let (px, py) = (tx + tw / 2.0, ty + tw / 3.0);

    // (1) THE WHEEL. The outcome the photographer sees: after a scroll the index never names a tile
    //     that is no longer under the pointer.
    hover(&app, px, py);
    assert_eq!(app.get_sel_hover_idx(), 0, "premise: a tile is hovered");
    let before = app.get_sel_vp_y();
    wheel(&app, px, py, -180.0);
    assert!(app.get_sel_vp_y() < before - 1.0, "premise: the wheel really scrolled the grid");
    let after_wheel = app.get_sel_hover_idx();
    assert!(
        after_wheel != 0,
        "after a scroll the index may not still name the tile that has moved away (got {after_wheel})"
    );

    // (2) THE RECENTRE CHANNEL — Rust writes the viewport and bumps the nonce. No pointer event
    //     exists, so no TouchArea can fire; `changed viewport-y` is the only observer there is.
    hover(&app, 700.0, 880.0); // off the grid, so the move back is a real arrival
    hover(&app, px, py);
    let held = app.get_sel_hover_idx();
    assert!(held >= 0, "premise: some tile is hovered again (got {held})");
    app.set_sel_scroll_y(-2.0 * crate::review_rows::SEL_ROW_PITCH);
    app.set_sel_scroll_seq(app.get_sel_scroll_seq() + 1);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(app.get_sel_vp_y() < -1.0, "premise: the recentre really moved the viewport");
    assert_eq!(
        app.get_sel_hover_idx(),
        -1,
        "a programmatic scroll under a resting pointer clears the hover — nothing else can"
    );
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31, §2 Q8 / ledger L22) — **A RESET TILE SET CANNOT STRAND THE HOVER, AND A
/// RATING IN PLACE KEEPS IT.**
///
/// The Review model is NOT reset on every change: `review_selection::step_selection` writes its rows in place when
/// the list's row COUNT is unchanged (a rating, a flag, a landing thumbnail) and sets the window of real rows whole
/// (the full destroy-and-recreate, `review_rows::Rows::write`) when a filter or selection change alters the count.
/// The two paths owe opposite things; this row and the next measure both.
///
/// WHAT THIS RIG CAN AND CANNOT SEE: leg (2) MEASURES the hazard (a destroyed tile fires no `changed has-hover`, so
/// the index survives its own tile). There is no Slint-side observer that could clear it: that is the whole content
/// of L22, so the clear is Rust's, in the same tick as the reset. The row that RUNS that clear through the real step
/// is `review_rows_tests::a_reset_tile_set_clears_the_hover_in_the_tick_that_destroys_its_tile`, with its falsifiers.
#[test]
fn a_reset_tile_set_cannot_strand_the_hover() {
    let app = boot();
    hp_panel(&app);
    let tiles = hp_tiles(&app);
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);
    assert_eq!(app.get_sel_hover_idx(), 0, "premise: tile 0 is hovered");

    // (2) THE HAZARD, MEASURED. A shorter model destroys every tile subtree; the hovered one takes
    //     its `changed hot` with it.
    crate::review_rows_tests::show_whole_list(&app, sel_rows_marked(1, false, false));
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    hp_tiles(&app); // force the layout pass
    assert_eq!(
        app.get_sel_hover_idx(),
        0,
        "a destroyed TouchArea never fires `changed has-hover` — this is the stranding L22 names"
    );
    app.set_sel_open(false);
}

/// The other half of Q8: a rating keeps the tile, its TouchArea and its preview (sheet 2.5h, h5).
///
/// FALSIFIER (L28): make `review_selection::step_selection` take the `set_vec` path unconditionally and the app's
/// behaviour matches leg (2) of the row above instead of this one — which is why this row asserts
/// the ROW COUNT is unchanged as its premise, so it cannot pass by accidentally taking that path.
#[test]
fn a_rating_in_place_keeps_the_hover() {
    let app = boot();
    hp_panel(&app);
    let tiles = hp_tiles(&app);
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);
    assert_eq!(app.get_sel_hover_idx(), 0, "premise: tile 0 is hovered");
    let before = hp_tiles(&app).len();

    // The same COUNT of rows, with a rating changed — `review_selection::step_selection`'s `set_row_data` path.
    crate::review_rows_tests::show_whole_list(&app, sel_rows_marked(4, true, false));
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert_eq!(hp_tiles(&app).len(), before, "premise: the row count did not move");
    assert_eq!(app.get_sel_hover_idx(), 0, "a rating in place keeps the tile and its preview");
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31, §3.B.2) — **THE GATE HAS FIVE TERMS, AND THE CARD IS AN `if` MOUNT.**
///
/// A table over `{hover-to-preview, sel-open, immersive, popup-open, compare}`: with all five
/// satisfied the `HoverPreview` element is found once; flip any one and it is gone. An absence count
/// is legitimate here — and ONLY here — because the mount is an `if`, not a `visible:` (ledger L49:
/// the rig's element query skips invisible items, so a count of 0 cannot tell an unmount from a
/// hidden element). The row states that by ALSO asserting the shown case's real geometry, so it can
/// never degrade into a bare absence count.
///
/// FALSIFIER (L28): drop any one term from `hover-preview-live` and that term's row reads a count of
/// 1 where it must read 0; spell the mount as `visible:` and the geometry leg loses its meaning
/// while every count leg still passes, which is the L49 trap this shape avoids.
#[test]
fn the_gate_has_five_terms() {
    let app = boot();
    let r = hp_rig();
    hp_panel(&app);
    app.window().set_size(slint::LogicalSize::new(1280.0, 720.0));
    let tiles = hp_tiles(&app);
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);
    r.film.thumbs.borrow_mut().insert(
        0,
        (hp_img(256, 171), crate::support::cm_bake_key(app.get_output_gamut())),
    );
    hp_step(&app, &r, 1);
    let card = |app: &ui::MainWindow| {
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "HoverPreview")
            .count()
    };
    assert_eq!(card(&app), 1, "all five terms satisfied and a completed rest: the card is mounted");

    // …and it is a REAL card, not merely an element that exists (L49).
    let e = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "HoverPreview")
        .next()
        .expect("the mounted card");
    let (p, s) = (e.absolute_position(), e.size());
    assert!(p.x >= 511.0 - 0.51, "the card starts beside the panel, not over it (x {})", p.x);
    assert!(s.width > 100.0 && s.height > 60.0, "…and it has a real box ({}x{})", s.width, s.height);

    // THE TABLE. Each term, alone, and put back before the next.
    for (name, off, on) in [
        ("hover-to-preview", &(|a: &ui::MainWindow| a.set_hover_to_preview(false)) as &dyn Fn(&ui::MainWindow), &(|a: &ui::MainWindow| a.set_hover_to_preview(true)) as &dyn Fn(&ui::MainWindow)),
        ("sel-open", &|a: &ui::MainWindow| a.set_sel_open(false), &|a: &ui::MainWindow| a.set_sel_open(true)),
        ("immersive", &|a: &ui::MainWindow| a.set_immersive(true), &|a: &ui::MainWindow| a.set_immersive(false)),
        ("popup-open", &|a: &ui::MainWindow| crate::photo_menu::show(a, true), &|a: &ui::MainWindow| a.set_sel_ctx_open(false)),
        ("compare", &|a: &ui::MainWindow| a.set_compare(true), &|a: &ui::MainWindow| a.set_compare(false)),
    ] {
        off(&app);
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        assert_eq!(card(&app), 0, "{name} must take the card down");
        on(&app);
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        assert_eq!(card(&app), 1, "…and putting {name} back brings it right back");
    }
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31, §3.B.4 + §5) — **A CACHED FRAME COSTS NOTHING: NO DECODE, NO UPLOAD, NO NEW
/// TEXTURE.** The one row that pins §1.6's zero-upload claim, which nothing in the tree pinned.
///
/// `FastEntry.img` is a `slint::Image` already wrapping a resident GPU texture, and `e.img.clone()`
/// is a refcount clone — binding one such value to several elements is already routine here (one
/// `film.thumbs` entry feeds the filmstrip, the Review tile and the grid dock at once). This row
/// drives the REAL step against a REAL `FastTier` and asserts that nothing at all moved on the pump
/// or the upload set, and that the published picture is the cached frame's own size.
///
/// FALSIFIER (L28): make the miss arm unconditional (push whether or not `fast_peek` hit) and the
/// queue assert reddens with the index in it.
#[test]
fn the_preview_reuses_the_resident_texture() {
    let app = boot();
    let r = hp_rig();
    hp_panel(&app);
    r.fast.cache.borrow_mut().insert(0, hp_entry(2560, 1707, 0));
    let tiles = hp_tiles(&app);
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);
    hp_step(&app, &r, 1);

    assert!(app.get_sel_preview_shown(), "the cached frame shows at once");
    assert!(!app.get_sel_preview_loading(), "…and says nothing, because nothing is coming");
    let img = app.get_sel_preview_img();
    assert_eq!(
        (img.size().width, img.size().height),
        (2560, 1707),
        "the published picture IS the resident fast frame, not a copy of anything"
    );
    let p = r.fast.pump.0.lock().unwrap();
    assert!(p.queue.is_empty() && p.inflight.is_empty(), "a cached hover asks for NOTHING");
    drop(p);
    assert!(r.fast.uploading.borrow().is_empty(), "…and uploads nothing");
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31, §3.B.4) — **A STALE-TURNS ENTRY READS AS ABSENT.**
///
/// `step_display`'s own note: an entry whose baked `turns` no longer match the live effective value
/// must read as ABSENT, or the surface shows a wrong-orientation photograph. `fast_peek` asks
/// `fast_want_class` rather than restating the test, so the rule lives in one place.
///
/// FALSIFIER (L28): drop the `fast_want_class` call from `fast_peek` and the stale leg reddens with
/// `Some((.., 2560, 1707))` — the transposed frame the card would have shown.
#[test]
fn a_stale_turns_entry_reads_as_absent() {
    let mut cache: crate::tick::FastCache = Default::default();
    cache.insert(7, hp_entry(2560, 1707, 1)); // baked a quarter turn round
    assert!(
        crate::render_prefetch::fast_peek(&cache, 7, 0).is_none(),
        "an entry baked for turns the shot no longer carries must read as ABSENT"
    );
    let hit = crate::render_prefetch::fast_peek(&cache, 7, 1).expect("the live-turns read hits");
    assert_eq!((hit.1, hit.2), (2560, 1707), "…and at the live turns it is the frame itself");
    assert!(crate::render_prefetch::fast_peek(&cache, 8, 0).is_none(), "an absent index is absent");
}

/// v1.0.0-rc (item 31, §3.B.5 / ledger L45) — **THE PREVIEW CLEARS ON A FOLDER SWAP.**
///
/// A published `slint::Image` on the window root is a PRESENTATION RECORD, not a cache: the swap
/// empties every cache in the app and reaches none of the properties. `step_compare_feed` carries
/// `HalfFrame { gen, .. }` and assigns `Image::default()` on a mismatch for exactly this reason;
/// this record carries the generation in its own key for the same one.
///
/// **WHAT THIS ROW PINS, AND WHAT IT DOES NOT** [09-07, skeptic A R1]. It pins the TWO-TIER CLEAR
/// and the eviction pin's release: both tiers are emptied before the second step, so `picture` is
/// `None`, the record falls to `HoverPub::default()` through the `_ =>` arm, the published image
/// becomes `Image::default()` and `fast.hover_pin` lets go of the old index.
///
/// It does NOT reach the GENERATION in the publish key. This doc used to name "drop `gen` from
/// `HoverPub`" as its falsifier; A ran exactly that mutation and all 28 of this round's rows stayed
/// green, because with no picture the record falls to its default WHATEVER the key holds. The case
/// `gen` exists for is the one where the NEW folder has a picture at the same index and every other
/// key field is identical, and it is the sibling row
/// `the_publish_record_needs_its_generation_when_the_new_folder_has_a_picture` below.
///
/// FALSIFIER (L28), RUN: write the pin from the state machine's `shown` ALONE —
/// `fast.hover_pin.set(shown)` in place of `shown.filter(|_| picture.is_some())`, which is exactly
/// the pre-fix code — and the pin assert reddens with `left: Some(0) right: None`, the red this
/// round's own first green run produced (§C.2 R-J1, ledger L43).
///
/// MEASURED 09-07, and worth the line: the OTHER natural mutation — skipping the pin write
/// entirely when nothing is shown — leaves THIS row green and reddens
/// `a_hovered_frame_is_not_evicted_under_the_pointer` instead (`left: Some(2) right: None`),
/// because after the swap the pointer has not moved, so `shown` is still `Some(0)` here and the
/// write still runs. Two mutations of one line, two different rows: it is the row's business to
/// say which one is ITS falsifier.
#[test]
fn the_preview_clears_on_a_folder_swap() {
    let app = boot();
    let r = hp_rig();
    hp_panel(&app);
    r.fast.cache.borrow_mut().insert(0, hp_entry(1600, 1200, 0));
    let tiles = hp_tiles(&app);
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);
    hp_step(&app, &r, 1);
    assert!(app.get_sel_preview_shown(), "premise: a card is published under generation 1");

    // The swap, as `apply_scan` performs it: every tier cleared, the generation bumped.
    r.fast.on_folder_swap();
    r.film.thumbs.borrow_mut().clear();
    hp_step(&app, &r, 2);
    assert!(!app.get_sel_preview_shown(), "the card cannot survive its folder");
    assert_eq!(
        (app.get_sel_preview_img().size().width, app.get_sel_preview_img().size().height),
        (0, 0),
        "…and the published image is Image::default(), not the old folder's picture"
    );
    assert_eq!(r.fast.hover_pin.get(), None, "…and the eviction pin let go of the old index");
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31, §3.C.1) — **A MISS ASKS FOR ONE FRAME, AND A NEW REST SUPERSEDES IT.**
///
/// Sheet 2.5g (b): the rest buys ONE browse-size decode through the same front-push door the
/// displayed shot uses. Two rests on two misses must leave ONE ask, not two — otherwise a sweep
/// down a 500-shot Review panel would queue a decode per tile it paused on.
///
/// FALSIFIER (L28): delete the supersede (`p.queue.retain`) and the second leg reddens with both
/// indices queued; delete the whole miss arm and the first leg reddens with an empty queue.
#[test]
fn a_hover_miss_requests_at_most_one_fast_frame() {
    let app = boot();
    let r = hp_rig();
    hp_panel(&app);
    let cm = crate::support::cm_bake_key(app.get_output_gamut());
    for i in 0..4 {
        r.film.thumbs.borrow_mut().insert(i, (hp_img(256, 171), cm));
    }
    let tiles = hp_tiles(&app);
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);
    hp_step(&app, &r, 1);
    {
        let p = r.fast.pump.0.lock().unwrap();
        assert_eq!(p.queue.iter().copied().collect::<Vec<_>>(), vec![0], "one rest, one ask");
    }
    assert!(app.get_sel_preview_loading(), "…and the word is true while it is genuinely in flight");

    // A second rest on a different tile supersedes the first — the queue never accumulates.
    hover(&app, tiles[2].0 + tiles[2].2 / 2.0, tiles[2].1 + tiles[2].2 / 3.0);
    hp_step(&app, &r, 1);
    {
        let p = r.fast.pump.0.lock().unwrap();
        assert_eq!(
            p.queue.iter().copied().collect::<Vec<_>>(),
            vec![2],
            "a new rest REPLACES the old ask; two rests may never leave two decodes queued"
        );
    }
    app.set_sel_open(false);
}

/// 2026-10-28 (the cloud-only round, owner answer 5) — **A HOVER ON A CLOUD-ONLY REVIEW TILE ASKS
/// FOR NOTHING AND NEVER SAYS "LOADING…".** The card shows what is in hand (here the tile's
/// thumbnail, baked before the file was freed up); a tile whose preview file a worker found only in
/// the cloud is not asked for. An un-noted tile asks as before, and that ask is marked for the
/// worker's own check (nobody is looking at a hovered photo yet), so a file freed up since is refused
/// there and noted.
///
/// FALSIFIER (L28): drop the `cloud` term from the hover's miss arm and the first block reddens with
/// the index queued and "Loading…" shown; push the ask unmarked and the marked row reddens.
#[test]
fn a_hover_on_a_cloud_only_tile_asks_for_nothing_and_never_says_loading() {
    let app = boot();
    let r = hp_rig();
    hp_panel(&app);
    let shots: Vec<crate::Shot> = (0..8)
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
    let step = || {
        crate::folder_grid::step_hover_preview(&app, &r.hover, &r.fast, &r.film, &shots, &r.rot, 1, std::time::Instant::now())
    };
    let cm = crate::support::cm_bake_key(app.get_output_gamut());
    r.film.thumbs.borrow_mut().insert(0, (hp_img(256, 171), cm));
    r.film.cloud_skipped.lock().unwrap().insert((1, 0, crate::support::CloudFile::Finished));
    let tiles = hp_tiles(&app);
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);
    step();
    assert!(app.get_sel_preview_shown(), "the card shows what is in hand");
    assert!(!app.get_sel_preview_loading(), "…and never says Loading for a file it will not download");
    assert!(r.fast.pump.0.lock().unwrap().queue.is_empty(), "…and asks for nothing");
    assert_eq!(r.fast.hover_ask.load(std::sync::atomic::Ordering::Relaxed), -1);
    // An un-noted tile asks as before, marked for the worker's own check.
    r.film.cloud_skipped.lock().unwrap().clear();
    step();
    let p = r.fast.pump.0.lock().unwrap();
    assert_eq!(p.queue.iter().copied().collect::<Vec<_>>(), vec![0], "a local file is asked for as before");
    assert!(p.local_only_q.contains(&0), "…marked: nobody is looking at a hovered photo yet");
    drop(p);
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31, §3.C.1) — **A FAILED DECODE FALLS BACK TO THE THUMBNAIL, WITH NO WORD AND NO
/// RETRY.** The fast tier's `(gen, idx)` failure latch is its retry-storm guard; a hover that
/// re-asked every tick for a corrupt file would be the storm it exists to prevent.
///
/// FALSIFIER (L28): drop the `failed` test from the miss arm and both asserts redden — the index is
/// queued again and the card says "Loading…" for a frame that will never come.
#[test]
fn a_failed_hover_decode_falls_back_to_the_thumbnail_without_retry() {
    let app = boot();
    let r = hp_rig();
    hp_panel(&app);
    let cm = crate::support::cm_bake_key(app.get_output_gamut());
    r.film.thumbs.borrow_mut().insert(0, (hp_img(256, 171), cm));
    r.fast.failed.lock().unwrap().insert((1, 0));
    let tiles = hp_tiles(&app);
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);
    hp_step(&app, &r, 1);

    assert!(app.get_sel_preview_shown(), "the thumbnail still shows the right photograph");
    assert!(!app.get_sel_preview_loading(), "…and says NOTHING, because nothing is coming");
    let p = r.fast.pump.0.lock().unwrap();
    assert!(p.queue.is_empty(), "a shot the tier has already failed is never asked again");
    drop(p);
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31, §3.C.2) — **THE HOVERED FRAME IS NOT EVICTED UNDER THE POINTER.**
///
/// Two legs. The pure leg drives `support::fast_evict_protected`, which IS the eviction's own
/// predicate (the closure at the one eviction site calls it, so this is not a twin). The live leg
/// asserts the step is its only writer and that it lets go the moment nothing is shown.
///
/// FALSIFIER (L28): drop the `hover_pin` term from `fast_evict_protected` and the hovered rows
/// redden; stop clearing `fast.hover_pin` when nothing is shown and the release leg reddens with a
/// stale index pinned into the exemption for ever (ledger L43).
#[test]
fn a_hovered_frame_is_not_evicted_under_the_pointer() {
    use crate::support::fast_evict_protected as prot;
    // The pure table: c = 4, no compare, a 500-shot folder, the pointer resting on 300.
    assert!(prot(4, 4, false, 0, 0, 500, None), "the displayed shot, as before");
    assert!(!prot(300, 4, false, 0, 0, 500, None), "…and a far frame with no hover is fair game");
    assert!(prot(300, 4, false, 0, 0, 500, Some(300)), "…but not while the pointer is on it");
    assert!(!prot(301, 4, false, 0, 0, 500, Some(300)), "…and only that one");
    // The older exemption is untouched by the new term.
    assert!(prot(90, 4, true, 90, 91, 500, None), "compare half A stays exempt");
    assert!(prot(91, 4, true, 90, 91, 500, Some(300)), "…and half B, with a hover elsewhere");

    // The live leg: the step sets the pin, and clears it.
    let app = boot();
    let r = hp_rig();
    hp_panel(&app);
    r.fast.cache.borrow_mut().insert(2, hp_entry(2048, 1365, 0));
    let tiles = hp_tiles(&app);
    hover(&app, tiles[2].0 + tiles[2].2 / 2.0, tiles[2].1 + tiles[2].2 / 3.0);
    hp_step(&app, &r, 1);
    assert_eq!(r.fast.hover_pin.get(), Some(2), "the shown tile is pinned while it is shown");
    app.set_hover_to_preview(false); // any ending of the reason at all
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    hp_step(&app, &r, 1);
    assert_eq!(r.fast.hover_pin.get(), None, "…and the frame is ordinary again the moment it is not");
    app.set_sel_open(false);
}

/// v1.0.0-rc (FIX 2026-09-07, R2) — **THE FAR ASK IS PUBLISHED WHERE THE FAST WORKERS CAN READ
/// IT.**
///
/// `HoverTier::requested` is a `Cell` on the UI thread, so the decode pool's worker threads
/// cannot see it; `FastTier::hover_ask` is its cross-thread mirror and the only thing that lets
/// `support::fast_job_stale` exempt a far hover ask from the pool's chase-latest skip. That skip
/// discarding the ask, every tick, is the owner's 2026-09-07 field report.
///
/// This row drives the REAL step (`folder_grid::step_hover_preview`) through the mirror's whole
/// lifecycle — a rest on a miss, a second rest superseding it, the frame arriving, the reason
/// ending, and the folder swap — because a mirror that is set and not cleared is an exemption
/// pinned onto a worker thread for the life of the session (ledger L43, one thread further out
/// than the eviction pin above).
///
/// FALSIFIER (L28), BOTH RUN: delete the `fast.hover_ask.store(..)` line from
/// `step_hover_preview` and the first ask assert reddens with `left: -1 right: 0`; delete the
/// `hover_ask` clear from `FastTier::on_folder_swap` — which is the write that fast.rs cites
/// this row for — and the swap leg reddens with `left: 7 right: -1`.
#[test]
fn the_hover_ask_is_mirrored_where_the_fast_workers_can_read_it() {
    use std::sync::atomic::Ordering;
    let app = boot();
    let r = hp_rig();
    hp_panel(&app);
    let cm = crate::support::cm_bake_key(app.get_output_gamut());
    for i in 0..4 {
        r.film.thumbs.borrow_mut().insert(i, (hp_img(256, 171), cm));
    }
    let ask = || r.fast.hover_ask.load(Ordering::Relaxed);
    assert_eq!(ask(), -1, "premise: nothing is asked for before a pointer rests");

    let tiles = hp_tiles(&app);
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);
    hp_step(&app, &r, 1);
    assert_eq!(ask(), 0, "a rest on a tile with no fast frame publishes ITS index to the pool");

    // A new rest withdraws the old ask and states the new one — the supersede the queue makes.
    hover(&app, tiles[2].0 + tiles[2].2 / 2.0, tiles[2].1 + tiles[2].2 / 3.0);
    hp_step(&app, &r, 1);
    assert_eq!(ask(), 2, "…and a new rest replaces it, so at most one index is exempt at a time");

    // The frame lands: `fast_peek` hits, the picture IS the fast frame, and the ask is over.
    r.fast.cache.borrow_mut().insert(2, hp_entry(2048, 1365, 0));
    hp_step(&app, &r, 1);
    assert_eq!(ask(), -1, "the tick the frame lands, the exemption withdraws itself");

    // Any ending of the reason at all — the same edge the eviction pin is released on.
    hover(&app, tiles[1].0 + tiles[1].2 / 2.0, tiles[1].1 + tiles[1].2 / 3.0);
    hp_step(&app, &r, 1);
    assert_eq!(ask(), 1, "premise: a rest on another miss asks again");
    app.set_hover_to_preview(false);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    hp_step(&app, &r, 1);
    assert_eq!(ask(), -1, "…and the ask is withdrawn the moment the reason ends");

    // The folder swap clears the mirror with no tick at all, because an index into the OUTGOING
    // folder must not survive inside an exemption a worker thread reads (L43).
    r.fast.hover_ask.store(7, Ordering::Relaxed);
    r.fast.on_folder_swap();
    assert_eq!(ask(), -1, "the swap chokepoint clears it with the rest of the tier");
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31, §3.D.4 + §4) — **THE CARD IS CLAMPED INSIDE THE WINDOW, AT EVERY SIZE.**
///
/// The card's rect may never intersect the Review panel (x ≥ 511), the title band (y ≥ 52) or the
/// filmstrip band (y + h ≤ H − 110), at any hovered row and at either window. Below the 240 px room
/// floor it does not appear at all and `sel-preview-room` says so (sheet 2.5h, h7).
///
/// FALSIFIER (L28): drop the `max(52px, …)` from the y clamp and the short-window leg reddens with a
/// negative range; drop the clamp entirely and the top and bottom rows redden; and — added 09-07,
/// skeptic A Y5 — move the SLINT `x` literal ALONE to 561 and the scale-1.0 equality leg reddens
/// with `the card's left edge IS the Rust constant`. The one-sided `x >= 511` this row shipped with
/// is satisfied by a LARGER x, so A moved the literal 50 px and all five card rows stayed green.
#[test]
fn the_preview_is_clamped_inside_the_window() {
    let app = boot();
    app.set_hover_to_preview(true);
    app.set_sel_open(true);
    app.set_immersive(false);
    app.set_compare(false);
    app.set_sel_preview_shown(true);
    for (w, h) in [(1280.0f32, 720.0f32), (2560.0, 1440.0)] {
        app.window().set_size(slint::LogicalSize::new(w, h));
        let (bw, bh) = crate::support::hover_card(w, h, 1.5, 1.0).card;
        app.set_sel_preview_w(bw);
        app.set_sel_preview_h(bh);
        for cy in [60.0f32, h / 2.0, h - 60.0] {
            app.set_sel_hover_cy(cy);
            i_slint_core::properties::ChangeTracker::run_change_handlers();
            hover(&app, 20.0, 20.0);
            let e =
                i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "HoverPreview")
                    .next()
                    .expect("the card is mounted at this size");
            let (p, s) = (e.absolute_position(), e.size());
            assert!(p.x >= 511.0 - 0.51, "{w}x{h} cy {cy}: x {} is over the panel", p.x);
            // THE EQUALITY, at the scale where the snap is the identity (`win-sf` defaults to 1.0,
            // `main_window.slint:1502`): `support::HOVER_CARD_X` and the component's own literal are
            // ONE source only because this assert holds them together, which is what that constant's
            // doc claims — and the claim was false until this line (skeptic A Y5, 09-07).
            assert!(
                (p.x - 511.0).abs() <= 0.51,
                "{w}x{h} cy {cy}: the card's left edge IS the Rust constant, not merely right of it \
                 — x = {}, support::HOVER_CARD_X = {}",
                p.x,
                crate::support::HOVER_CARD_X
            );
            assert!(p.x + s.width <= w - 8.0 + 0.51, "{w}x{h} cy {cy}: the card passes the right margin");
            assert!(p.y >= 52.0 - 0.51, "{w}x{h} cy {cy}: y {} is under the title bar", p.y);
            assert!(
                p.y + s.height <= h - 110.0 + 0.51,
                "{w}x{h} cy {cy}: the card reaches into the filmstrip band ({} + {})",
                p.y,
                s.height
            );
        }
    }
    // THE NARROW WINDOW, as a real TRANSITION rather than as a poked property: the step publishes a
    // card at 1280x720, the window shrinks under the app's own minimum-adjacent size, and the step
    // takes it down because there is no room beside the panel (sheet 2.5h, h7).
    assert!(!crate::support::hover_has_room(560.0), "the app's minimum window has 41 px beside the panel");
    let r = hp_rig();
    app.set_hover_preview_instant(true);
    app.window().set_size(slint::LogicalSize::new(1280.0, 720.0));
    r.fast.cache.borrow_mut().insert(0, hp_entry(2048, 1365, 0));
    app.set_sel_hover_idx(0);
    app.set_sel_hover_cy(360.0);
    hp_step(&app, &r, 1);
    assert!(app.get_sel_preview_shown(), "premise: the step published a card at 1280x720");
    assert!(app.get_sel_preview_room(), "…with room beside the panel");
    app.window().set_size(slint::LogicalSize::new(560.0, 400.0));
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    hp_step(&app, &r, 1);
    assert!(!app.get_sel_preview_room(), "sel-preview-room is the h7 predicate, published");
    assert!(!app.get_sel_preview_shown(), "…and below the floor the card does not appear at all");
    assert_eq!(
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "HoverPreview").count(),
        0,
        "…which the element tree agrees with, because the mount is an `if`"
    );
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31, §3.D.4 / ledger L46 + L48) — **EVERY EDGE OF THE CARD LANDS ON A WHOLE DEVICE
/// PIXEL, AT ALL EIGHT FIELD SCALES WINDOWS SHIPS.**
///
/// The card wraps a `GlassPanel`, and every `GlassPanel` is a clip+radius LAYER host. A layer blits
/// at its RAW fractional device origin and bilinearly resamples its whole content, so a card at a
/// half device pixel would smear the very photograph it exists to show more clearly. `SEL_ROW_PITCH`
/// is 183.33 — a fractional-origin generator at every row — and 511 × 1.5 is 766.5, so the bare
/// literal x would have been fractional too.
///
/// FALSIFIER (L28): return `v` unchanged from `support::snap_dev`, or spell the component's x as a
/// bare `511px`, and the 1.25 and 1.5 rows redden with a half-pixel device origin.
#[test]
fn the_preview_origin_is_whole_device_px() {
    let app = boot();
    app.set_hover_to_preview(true);
    app.set_sel_open(true);
    app.set_immersive(false);
    app.set_compare(false);
    app.set_sel_preview_shown(true);
    app.window().set_size(slint::LogicalSize::new(1280.0, 720.0));
    // 09-07 (skeptic B Y6): the list was 1.0 / 1.25 / 1.5 / 2.0 and read as the whole story. These
    // are the eight steps the Windows display setting offers. 175 % is the only one where the snap
    // moves the card TOWARDS the panel (logical 510.857, device 894 — whole, and the gap to the
    // panel is 7.86 px rather than 8); every one of the eight lands on a whole device pixel.
    for sf in [1.0f32, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5, 3.0] {
        app.set_win_sf(sf);
        for aspect in [1.5f32, 2.0 / 3.0, 3.0] {
            // The card as `step_hover_preview` publishes it (13 November: the photo box plus the rim).
            let (bw, bh) = crate::support::hover_card(1280.0, 720.0, aspect, sf).card;
            app.set_sel_preview_w(bw);
            app.set_sel_preview_h(bh);
            for cy in [180.0f32, 361.0, 517.0] {
                app.set_sel_hover_cy(cy);
                i_slint_core::properties::ChangeTracker::run_change_handlers();
                hover(&app, 20.0, 20.0);
                let e = i_slint_backend_testing::ElementHandle::find_by_element_type_name(
                    &app,
                    "HoverPreview",
                )
                .next()
                .expect("the card");
                let (p, s) = (e.absolute_position(), e.size());
                for (v, what) in
                    [(p.x, "x"), (p.y, "y"), (s.width, "w"), (s.height, "h")]
                {
                    let dev = v * sf;
                    assert!(
                        (dev - dev.round()).abs() < 2e-3,
                        "sf {sf} aspect {aspect:.3} cy {cy}: {what} = {v} lands at device {dev}, \
                         which is not a whole pixel — the layer would resample the photograph"
                    );
                }
            }
        }
    }
    app.set_win_sf(1.0);
    app.set_sel_open(false);
}

/// The hover card exactly as `folder_grid::step_hover_preview` publishes it for a photo of `aspect` (window logical
/// size `win`, scale `sf`), mounted with a real picture of that shape, and the photo box (`hpground`) as laid
/// out: (card origin and size, ground origin and size), logical px.
fn hp_mount(app: &ui::MainWindow, win: (f32, f32), aspect: f32, sf: f32) -> ([f32; 4], [f32; 4]) {
    // A picture of the photo's own shape, as the fast tier or the thumbnail hands it over.
    let (iw, ih) = if aspect >= 1.0 { (1200u32, (1200.0 / aspect).round() as u32) } else { (((1200.0 * aspect).round()) as u32, 1200u32) };
    app.set_sel_preview_img(slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(iw, ih)));
    app.set_win_sf(sf);
    let (bw, bh) = crate::support::hover_card(win.0, win.1, iw as f32 / ih as f32, sf).card;
    app.set_sel_preview_w(bw);
    app.set_sel_preview_h(bh);
    app.set_sel_hover_cy(win.1 / 2.0);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    hover(app, 20.0, 20.0);
    let rect = |e: &i_slint_backend_testing::ElementHandle| {
        let (p, s) = (e.absolute_position(), e.size());
        [p.x, p.y, s.width, s.height]
    };
    let card = i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "HoverPreview").next().expect("the card");
    let ground = i_slint_backend_testing::ElementHandle::find_by_element_id(app, "HoverPreview::hpground").next().expect("its photo box");
    (rect(&card), rect(&ground))
}

/// 13 November (the owner: "the aspect ratio of the outer part of that panel did not match the inner photo")
/// — **THE PICTURE COVERS ITS PHOTO BOX: NO STRIP OF GROUND WIDER THAN ONE DEVICE PIXEL, AND THE RIM IS THE
/// SAME ON ALL FOUR SIDES.** The card as published, mounted with a picture of the photo's shape (3:2, 2:3,
/// 1:1, 16:9, 4:3, 3:1) at 100, 125 and 150 %: the laid-out `hpground` (the `Image` fills it with
/// `image-fit: contain`) holds the picture with at most one device px of `Theme.stage` on any side, and the
/// card's edge is `HOVER_RIM` from the photo box's on every side.
///
/// FALSIFIER (run): publish the old card (`snap_dev(hover_box)`, the card taking the photo's shape) and this
/// reads `aspect 1.5000 at 1: 2.75 device px of ground on a side (photo box 628.00x415.00 device px, picture
/// 1200x800)`.
#[test]
fn the_hover_previews_picture_covers_its_photo_box() {
    let app = boot();
    app.set_hover_to_preview(true);
    app.set_sel_open(true);
    app.set_immersive(false);
    app.set_compare(false);
    app.set_sel_preview_shown(true);
    let win = (1280.0f32, 720.0f32);
    app.window().set_size(slint::LogicalSize::new(win.0, win.1));
    for sf in [1.0f32, 1.25, 1.5] {
        for aspect in [1.5f32, 2.0 / 3.0, 1.0, 16.0 / 9.0, 4.0 / 3.0, 3.0] {
            let (card, ground) = hp_mount(&app, win, aspect, sf);
            let (iw, ih) = if aspect >= 1.0 { (1200.0f32, (1200.0 / aspect).round()) } else { ((1200.0 * aspect).round(), 1200.0f32) };
            let (gw, gh) = (ground[2] * sf, ground[3] * sf);
            let k = (gw / iw).min(gh / ih);
            let strip = ((gw - iw * k) / 2.0).max((gh - ih * k) / 2.0);
            assert!(
                strip <= 1.0,
                "aspect {aspect:.4} at {sf}: {strip:.2} device px of ground on a side (photo box {gw:.2}x{gh:.2} \
                 device px, picture {iw}x{ih})"
            );
            let rim = crate::support::HOVER_RIM;
            let sides = [
                ground[0] - card[0],
                ground[1] - card[1],
                (card[0] + card[2]) - (ground[0] + ground[2]),
                (card[1] + card[3]) - (ground[1] + ground[3]),
            ];
            assert!(sides.iter().all(|s| (s - rim).abs() < 1e-3), "aspect {aspect:.4} at {sf}: the rim reads {sides:?}, not {rim} all round");
        }
    }
    app.set_win_sf(1.0);
    app.set_sel_open(false);
}

/// 13 November — **THE RIM IS ONE NUMBER.** `support::HOVER_RIM` (which sizes the card round the photo box)
/// and the `Theme.space-1h` that `HoverPreview` insets `hpground` by (and that `glass_trial::d_scene` cuts the
/// glass's hole by) are the same 6 px, measured off the laid-out card.
///
/// FALSIFIER: set `HOVER_RIM` to 8, or `hpground`'s inset to `Theme.space-2`, and this fails.
#[test]
fn the_hover_previews_rim_is_one_number() {
    let app = boot();
    app.set_hover_to_preview(true);
    app.set_sel_open(true);
    app.set_immersive(false);
    app.set_compare(false);
    app.set_sel_preview_shown(true);
    app.window().set_size(slint::LogicalSize::new(1280.0, 720.0));
    assert_eq!(app.global::<ui::Theme>().get_space_1h(), crate::support::HOVER_RIM, "Theme.space-1h is the Rust rim");
    let (card, ground) = hp_mount(&app, (1280.0, 720.0), 1.5, 1.0);
    assert_eq!((ground[0] - card[0], ground[1] - card[1]), (crate::support::HOVER_RIM, crate::support::HOVER_RIM), "hpground's inset is the Rust rim");
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31, §2 Q7 / §3.D.4) — **THE CARD IS LEVEL WITH THE TILE THE POINTER IS ON.**
///
/// Measured off the SHIPPED tiles, the `the_review_grids_row_pitch_is_measured_off_the_shipped_tiles`
/// method — the constants it guards were 2 px/row stale for nineteen versions, so a preview that
/// re-derived its own y from `SEL_ROW_PITCH` would inherit that class instead of the guard. The tile
/// pushes `jta.absolute-position.y + jta.height / 2`, read off the TouchArea and never off the
/// component root (Slint 1.17.0 double-counts a layout-positioned root's own x).
///
/// FALSIFIER (L28), BOTH RUN 09-07: read `hover-cy` off the SelTile root instead of `jta` and the
/// pushed-centre assert reddens by 12 px — half of the 4 px gap plus the 20 px caption row, which
/// is what the root contains and the picture does not (`476.99997 vs 464.99997`); drop
/// `- root.box-h / 2` from the component's `raw-y` and the card assert reddens by half the card
/// (`556.5 vs 464.99997`).
///
/// BOTH BOUNDS ARE `< 0.51`, not `< 1.0` [09-07, skeptic B Y10]: the subject is a value snapped to a
/// whole DEVICE pixel, so half a device pixel is the whole of the slack it may have, and a logical
/// pixel of it was habit rather than need — B ran the tighter pair green before asking for it.
#[test]
fn the_card_centres_on_the_hovered_tile() {
    let app = boot();
    let r = hp_rig();
    hp_panel(&app);
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    r.fast.cache.borrow_mut().insert(2, hp_entry(1800, 1200, 0));
    let tiles = hp_tiles(&app);
    let (tx, ty, tw, _) = tiles[2];
    let imgbox_h = tw * 2.0 / 3.0;
    hover(&app, tx + tw / 2.0, ty + imgbox_h / 2.0);
    hp_step(&app, &r, 1);

    let want_cy = ty + imgbox_h / 2.0;
    assert!(
        (app.get_sel_hover_cy() - want_cy).abs() < 0.51,
        "the pushed centre is the TILE's own picture centre: {} vs {want_cy}",
        app.get_sel_hover_cy()
    );
    let e = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "HoverPreview")
        .next()
        .expect("the card");
    let (p, s) = (e.absolute_position(), e.size());
    let card_cy = p.y + s.height / 2.0;
    let clamped = (want_cy - s.height / 2.0)
        .max(52.0)
        .min((900.0f32 - 110.0 - s.height).max(52.0));
    assert!(
        (card_cy - (clamped + s.height / 2.0)).abs() < 0.51,
        "the card centres on the hovered tile unless the clamp bit: {card_cy} vs {}",
        clamped + s.height / 2.0
    );
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31, §3.F, sheet 2.5a) — **THE A/B ROW: ITS TWO CELLS ARE `HoverAppears::label()`,
/// THEY FIT THEIR OWN CELLS, AND THE ROW IS DEAD WHILE THE SWITCH ABOVE IT IS OFF.**
///
/// (a) the rendered cells ARE the enum's labels in index order — the
/// `panels_seg_labels_are_pinned_to_the_cells` idiom, because an inline array literal deep in the
/// Settings tree is unreachable from Rust and could be reworded apart with every test green;
/// (b) each label FITS: `Seg` centres its labels over a clipped track and does NOT elide, so an
/// over-long one is cut off at both ends with nothing on screen to say so (the v0.8.194 finding);
/// (c) the P5 mute really MUTES: with the switch off, a click on the other cell writes nothing.
///
/// FALSIFIER (L28): reword either entry of `hover-appears-seg-opts` — or reorder them — and (a)
/// fails; widen a cell label and (b) fails with both measurements; drop `enabled` from the Seg (or
/// the `root.enabled &&` from its commit arm) and (c) fails with the value written behind the dim.
#[test]
fn hover_appears_labels_are_pinned_to_the_cells() {
    use slint::Model;
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    app.set_motion_ui(false);
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0);

    // (a) ONE SOURCE FOR THE WORDS.
    let rendered: Vec<String> =
        app.get_hover_appears_seg_opts().iter().map(|s| s.to_string()).collect();
    let from_rust: Vec<String> =
        [crate::support::HoverAppears::Rest, crate::support::HoverAppears::Instant]
            .iter()
            .map(|a| a.label().to_string())
            .collect();
    assert_eq!(rendered, from_rust, "the seg's cells must BE HoverAppears::label(), in index order");
    assert_eq!(rendered.len(), 2, "two timings, two cells");

    // (b) THE FIT, measured against the shipped pill.
    let seg = i_slint_backend_testing::ElementHandle::find_by_element_id(
        &app,
        "MainWindow::hoverappearsseg",
    )
    .next()
    .expect("the A/B row is mounted");
    let (sp, ss) = (seg.absolute_position(), seg.size());
    let inside = |e: &i_slint_backend_testing::ElementHandle| {
        let p = e.absolute_position();
        let w = e.size().width;
        w > 1.0 && p.x < sp.x + ss.width && p.x + w > sp.x && p.y >= sp.y && p.y < sp.y + ss.height
    };
    let pill = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "Seg::pill")
        .find(inside)
        .expect("the A/B seg's pill");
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

    // (c) THE MUTE SWALLOWS. Observed AT THE CALLBACK, because `boot()` mounts the real MainWindow
    //     with no handlers on it — the app's own `on_set_hover_appears` lives in photo_details.rs — so the
    //     honest observable here is whether the control EMITS, which is precisely what the P5 mute
    //     governs (`IconBtn`'s "dims and still swallows").
    let fired = std::rc::Rc::new(std::cell::Cell::new(-1i32));
    let f = fired.clone();
    app.on_set_hover_appears(move |c| f.set(c));
    app.set_hover_to_preview(false);
    app.set_hover_preview_instant(false);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    let cx = sp.x + ss.width * 0.75;
    let cy = sp.y + ss.height / 2.0;
    click(&app, cx, cy, i_slint_core::items::PointerEventButton::Left);
    assert_eq!(fired.get(), -1, "a dead row must EMIT nothing — the P5 mute dims AND swallows");
    // …and with the switch back on, the same click does land, so (c) is not vacuous.
    app.set_hover_to_preview(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    click(&app, cx, cy, i_slint_core::items::PointerEventButton::Left);
    assert_eq!(fired.get(), 1, "…and a live row still commits the cell it was released on");

    // (d) THE HANDLER'S REFUSAL, driven directly: an out-of-range cell writes nothing at all — not
    //     the property, not the line. (Cells 0 and 1 are deliberately NOT driven here: they log,
    //     and a rig row must not append to the log beside the test binary.)
    crate::photo_details::apply_hover_appears(&app, 7);
    assert!(!app.get_hover_preview_instant(), "an out-of-range cell writes nothing at all");
    app.set_settings_open(false);
}

/// v1.0.0-rc (item 31, §2 Q6) — **REVIEW IS A NEW SECTION, BETWEEN DISPLAY AND COLOUR.**
///
/// The sections of the Settings body are FLAT SIBLINGS delimited by `SectionLabel`s, so a card's
/// membership IS the label above it; this row asserts the new label exists exactly once and sits in
/// the ruled place, with its switch inside it.
///
/// FALSIFIER (L28): move the `SectionLabel { text: "REVIEW"; }` below the COLOUR label and the
/// ordering assert reddens; delete it and the count assert reddens.
#[test]
fn the_review_section_sits_between_display_and_colour() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 9000.0));
    app.set_motion_ui(false);
    app.set_settings_open(true);
    hover(&app, 600.0, 300.0);
    let y_of = |t: &str| {
        let hits: Vec<f32> =
            i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, t)
                .map(|e| e.absolute_position().y)
                .collect();
        assert_eq!(hits.len(), 1, "exactly one \"{t}\" in the Settings sheet, got {}", hits.len());
        hits[0]
    };
    let (display, review, colour) = (y_of("DISPLAY"), y_of("REVIEW"), y_of("COLOUR"));
    assert!(
        display < review && review < colour,
        "REVIEW sits after DISPLAY and before COLOUR (DISPLAY {display}, REVIEW {review}, COLOUR {colour})"
    );
    let row = y_of("Hover to preview");
    assert!(row > review && row < colour, "…and the switch is inside it ({row})");
    app.set_settings_open(false);
}

// ══════════════════════════════════════════════════════════════════════════════════════════════
// v1.0.0-rc — QUEUE ITEM 31, THE RULED TAIL (2026-09-07). Six rows the skeptic pair asked for:
// three lifted from skeptic A's own review worktree (the generation key, the closed panel, the
// worker hand-off), one lifted and narrowed to the LEFT button (the press path), and two written
// here (the reopened panel's stale index, and the no-picture line). Every one drives the REAL
// `folder_grid::step_hover_preview` or the REAL mounted tiles.
// ══════════════════════════════════════════════════════════════════════════════════════════════

/// v1.0.0-rc (item 31 TAIL, skeptic A R1 / ledger L45) — **THE PUBLISH RECORD NEEDS ITS GENERATION
/// WHEN THE NEW FOLDER HAS A PICTURE.**
///
/// `the_preview_clears_on_a_folder_swap` above names its falsifier as "drop `gen` from `HoverPub`" —
/// and A ran exactly that mutation with all 28 of this round's rows GREEN, because that row clears
/// BOTH tiers, so `picture` is `None` and the record falls to `HoverPub::default()` through the
/// `_ =>` arm whatever the key holds. The case `gen` is actually for is the ordinary second after a
/// swap: the NEW folder has a picture at the same index whose every other key field is identical —
/// same `idx`, same `turns`, same tier, same `loading`, and, because the two thumbnails share an
/// aspect exactly (512/342 == 256/171 in f32), the same snapped box. Then the generation is the ONLY
/// thing that differs, and without it the comparison at the publish settles, nothing is re-set, and
/// the old folder's photograph stays on the window root with nothing left that can clear it.
///
/// FALSIFIER (L28), RUN: `gen: gen_now` → `gen: 0` in the `(true, Some(i))` arm and the final assert
/// reddens with `left: (256, 171) right: (512, 342)`.
#[test]
fn the_publish_record_needs_its_generation_when_the_new_folder_has_a_picture() {
    let app = boot();
    let r = hp_rig();
    hp_panel(&app);
    app.window().set_size(slint::LogicalSize::new(1280.0, 720.0));
    let cm = crate::support::cm_bake_key(app.get_output_gamut());
    r.film.thumbs.borrow_mut().insert(0, (hp_img(256, 171), cm));
    let tiles = hp_tiles(&app);
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);
    hp_step(&app, &r, 1);
    assert!(app.get_sel_preview_shown(), "premise: a card under generation 1");
    let first = app.get_sel_preview_img().size();
    assert_eq!((first.width, first.height), (256, 171), "premise: it is folder 1's thumbnail");

    // THE SWAP. Every tier cleared and the generation bumped — and the new folder's row 0 has its
    // own thumbnail already baked, at the SAME ASPECT, so every other field of the publish key is
    // identical and only the generation moves.
    r.fast.on_folder_swap();
    r.film.thumbs.borrow_mut().clear();
    r.film.thumbs.borrow_mut().insert(0, (hp_img(512, 342), cm));
    hp_step(&app, &r, 2);
    let second = app.get_sel_preview_img().size();
    assert_eq!(
        (second.width, second.height),
        (512, 342),
        "the card must show the NEW folder's picture: with `gen` out of the publish key every \
         other field is identical, the record compares equal, nothing is republished, and the \
         window root keeps the OLD folder's photograph (ledger L45)"
    );
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31 TAIL, skeptic A Y4) — **A CLOSED REVIEW PANEL DOES NO WORK AT ALL, AND AN
/// OPEN ONE WITH NOTHING TO SHOW PUBLISHES THE DEFAULT RECORD.**
///
/// R-J2's fix — "nothing shown" being the DEFAULT record rather than the default record wearing
/// this folder's generation — shipped UNPINNED: A reverted it and all 28 of this round's rows
/// stayed green. TWO LEGS, because the ruling has two halves and no single premise reaches both.
///
/// **LEG 1 (09-07, verifier Y1) — THE ARM ITSELF, WHICH NEEDS THE PANEL OPEN.** The verifier re-ran
/// A's revert against the WHOLE workspace suite rather than the 34 hover rows: 1 480 passed, 0
/// failed — not one row in the tree bit. With THIS leg in it the same revert names exactly one:
/// 1 480 passed, 1 failed, and the one is this row. Leg 2 below cannot bite it, and the reason is
/// leg 2's own premise — with the panel
/// already CLOSED the step takes the early return on every tick and the `_` arm is never executed,
/// so the ruling was discharged by a row that does not reach the mechanism it names. The arm needs
/// the state the app is in whenever the pointer is off the grid with the panel OPEN: the previous
/// tick left a carry behind, so `prev != HoverState::default()` and the early return is not
/// available to this one; `shown` has no picture; and the record must fall to `HoverPub::default()`
/// — its own default, NOT the default wearing generation 7. Under the revert it becomes
/// `{gen: 7, ..default}`, `published` stops equalling its default, and THE EARLY RETURN IS
/// UNREACHABLE FOR THE REST OF THAT FOLDER'S LIFE, which is the whole of the defect. The leg runs
/// on a `HoverTier` of its own, because the epoch leg 2 reads is a cell any open-panel tick writes.
///
/// **LEG 2 — THE EARLY RETURN'S REACHABILITY.** What the fix buys is the exit, and the observable
/// that proves the exit was taken is `hover.epoch`, whose single write sits BELOW it: an epoch that
/// is still `None` after forty closed-panel ticks under a generation that is not the first IS the
/// exit having been taken every time. Measured cost of losing it: 648 ns per tick against 147 ns —
/// skeptic A's TEMPORARY row `sk_measure_the_two_per_tick_paths`, debug, 20 000 calls per path; it
/// is not in this tree, and its output is in that round document's §A.3.
///
/// FALSIFIERS (L28), BOTH RUN: revert R-J2 (`_ => HoverPub { gen: gen_now, ..HoverPub::default() }`)
/// and leg 1's record assert reddens; delete the early return and leg 2's epoch assert reddens.
#[test]
fn a_closed_panel_never_starts_the_hover_clock() {
    let app = boot();

    // ── LEG 1: THE PANEL IS OPEN, THE GATE IS LIVE, AND THE POINTER IS NOWHERE. Neither tier holds
    // a picture for tile 0, so the first tick leaves a carry in the state machine without publishing
    // anything; the pointer then leaves the grid, and THAT tick is the one that reaches the `_` arm.
    let r1 = hp_rig();
    hp_panel(&app);
    let tiles = hp_tiles(&app);
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);
    hp_step(&app, &r1, 7); // generation 7 — R-J2's own case is any folder but the first
    assert!(!app.get_sel_preview_shown(), "premise: neither tier holds a picture, so no card");
    assert_ne!(
        r1.hover.state.get(),
        crate::support::HoverState::default(),
        "premise: the tick left a carry, so the early return is closed to the next one"
    );
    hover(&app, 700.0, 880.0);
    assert_eq!(app.get_sel_hover_idx(), -1, "premise: the pointer has left the grid");
    hp_step(&app, &r1, 7);
    assert!(
        r1.hover.published.get() == crate::folder_grid::HoverPub::default(),
        "nothing shown is the DEFAULT record, not the default wearing this folder's generation: \
         carry the generation into it and the record can never equal its own default again, which \
         is exactly what makes the early return below unreachable for the whole life of the folder"
    );

    // ── LEG 2: THE PANEL IS CLOSED, on a tier of its own — leg 1's open panel has already written
    // the epoch this leg reads, and the two claims are about different ticks.
    let r = hp_rig();
    app.set_sel_open(false);
    app.set_hover_to_preview(true);
    app.set_sel_hover_idx(-1);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    for _ in 0..40 {
        hp_step(&app, &r, 7); // a folder generation that is NOT the first — R-J2's own case
    }
    assert!(
        r.hover.epoch.get().is_none(),
        "the early return is ABOVE the epoch's only write, so a still-unset epoch is the exit \
         having been taken on all forty ticks"
    );
    assert!(r.hover.published.get() == crate::folder_grid::HoverPub::default(), "nothing is published");
    assert!(!app.get_sel_preview_shown(), "…and the card is not on screen");
}

/// v1.0.0-rc (FIX 2026-09-07 (b)) — **THE "NOTHING SHOWN" RECORD CARRIES THE −1 SENTINEL, SO THE
/// LOG LINE CANNOT INVENT A HOVER OF SHOT 0.**
///
/// `HoverPub`'s doc has said "`idx == -1` is 'nothing', the same sentinel the Slint side pushes"
/// since the record was minted, and the publish's log guard `rec.idx >= 0 && rec.idx != was_idx`
/// was written for that value — but the struct DERIVED `Default`, so the nothing-record's `idx` was
/// **0**, the one value the guard was written to reject. Every card HIDE from a shot other than #0
/// therefore passed the guard, fell into the `else` arm (no fast entry, nothing in flight) and
/// logged `hover-preview: #0 thumb, no fast entry` for a hover that never happened, while a real
/// rest on shot 0 straight after a hide logged nothing at all (0 == 0). FIVE of those lines are in
/// the owner's 09-07 log (`falcon-39576.log` at 782018, 785835, 790416, 790629 and 794390 —
/// re-counted at the log; the spec's own reading named four), two of them between tiles #136/#145
/// and #353/#374 — an impossible pointer path that nearly sent this round's diagnosis after a
/// failed decode of shot 0.
///
/// STATED PLAINLY: THERE IS NO LOG CAPTURE IN THIS RIG. The row pins the SENTINEL, which is the
/// thing that was wrong; the guard three lines under `hover.published.set(rec)` in
/// `folder_grid::step_hover_preview` reads it, and the round record cites that line. Leg (2) is the
/// sentinel arriving where it matters — through the REAL step, after a real card has really been
/// shown and hidden — so the guard is false BY CONSTRUCTION on every hide, rather than by a record
/// written by hand.
///
/// FALSIFIER (L28), RED-FIRST — RUN: put `Default` back in `HoverPub`'s derive and leg (1) reads
/// `left: 0 right: -1`.
#[test]
fn the_nothing_record_carries_the_minus_one_sentinel() {
    // (1) THE SENTINEL ITSELF — the doc's, the Slint side's and the log guard's, one value.
    assert_eq!(
        crate::folder_grid::HoverPub::default().idx,
        -1,
        "the record's own doc names -1 as 'nothing' and the publish guard tests `idx >= 0`"
    );

    // (2) …AND IT IS WHAT A REAL HIDE LEAVES BEHIND.
    let app = boot();
    let r = hp_rig();
    hp_panel(&app);
    let tiles = hp_tiles(&app);
    r.fast.cache.borrow_mut().insert(2, hp_entry(2048, 1365, 0));
    hover(&app, tiles[2].0 + tiles[2].2 / 2.0, tiles[2].1 + tiles[2].2 / 3.0);
    assert_eq!(app.get_sel_hover_idx(), 2, "premise: the pointer is on tile 2");
    hp_step(&app, &r, 1);
    assert!(app.get_sel_preview_shown(), "premise: tile 2's card is on screen");
    assert_eq!(r.hover.published.get().idx, 2, "premise: the record names the shot it shows");

    // The pointer goes to the gutter and stays there past `support::HOVER_LINGER_MS` = 120 ms.
    hover(&app, 700.0, 880.0);
    hp_step(&app, &r, 1);
    std::thread::sleep(std::time::Duration::from_millis(140));
    hp_step(&app, &r, 1);
    assert!(!app.get_sel_preview_shown(), "premise: the card is gone");
    assert!(
        r.hover.published.get() == crate::folder_grid::HoverPub::default(),
        "nothing shown is still the DEFAULT record — R-J2's property, which this fix keeps"
    );
    assert_eq!(
        r.hover.published.get().idx,
        -1,
        "…and the default's own idx is the sentinel, so the publish's log guard is false on a \
         hide instead of naming shot 0"
    );
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31 TAIL, skeptic A Y8, §3.A.2) — **A PRESS RAISES THE FLAG, DROPS THE INDEX, AND
/// NOTHING RE-ARMS IT UNTIL THE POINTER LEAVES.**
///
/// The press path shipped with no row at all — `sel_hover_press` appeared zero times in this file —
/// on the very mechanism §C.10 asked to be looked at hardest. The tile's `pointer-event` down arm
/// fires `hover-changed(idx, false, cy, true)`, so the host raises `sel-hover-press` AND drops the
/// index; and because `hot` is still TRUE (the pointer has not moved), Slint's `ChangeTracker`
/// cannot fire `changed hot` again — it notifies on a CHANGE only
/// (`i-slint-core-1.17.0/properties/change_tracker.rs:131`) — which is exactly what makes the
/// suppression last until the pointer LEAVES. The measured sequence this row asserts, printed by
/// skeptic A's TEMPORARY diagnostic `sk7b` (not in this tree; its output is in that round
/// document's §A.1 Y8): `on-t0=0  after-press=-1  press-flag=true  after-release=-1  off-grid=-1
/// on-t1=1  off-grid-2=-1  back-on-t0=0`.
///
/// **LEFT BUTTON ONLY, DELIBERATELY, AND THE REASON IS IN THE SOURCE.** After a RIGHT press+release
/// the rig sees the tile's `Exit` withheld, so `hot` stays latched and no tile re-arms until the next
/// press — a pre-existing consequence of Slint's own input routing that every other consumer of
/// `jta.has-hover` inherits. It is written up beside `jta`'s down arm in `filmstrip.slint`, queued
/// (QUEUE §2, 09-07) and on sheet 3.1j; asserting it here would pin a defect rather than the design.
///
/// FALSIFIER (L28), RUN: change the down arm's `hover-changed(root.item.idx, false,
/// root.hover-cy, true)` to pass `false` for `pressed` and the flag assert reddens with
/// `the down arm raises the press flag`.
#[test]
fn a_press_on_a_tile_raises_the_flag_and_cannot_re_arm_until_the_pointer_leaves() {
    use i_slint_core::input::MouseEvent;
    use i_slint_core::items::PointerEventButton;
    use i_slint_core::lengths::LogicalPoint;
    let app = boot();
    hp_panel(&app);
    let tiles = hp_tiles(&app);
    let (tx, ty, tw, _) = tiles[0];
    let (t1x, t1y, _, _) = tiles[1];
    let (px, py) = (tx + tw / 2.0, ty + tw / 3.0);
    let w = i_slint_core::window::WindowInner::from_pub(app.window());

    hover(&app, 700.0, 880.0);
    hover(&app, px, py);
    assert_eq!(app.get_sel_hover_idx(), 0, "premise: tile 0 is hovered");
    app.set_sel_hover_press(false);
    w.process_mouse_input(MouseEvent::Pressed {
        position: LogicalPoint::new(px, py),
        button: PointerEventButton::Left,
        click_count: 1,
        touch_finger_id: 0,
    });
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(app.get_sel_hover_press(), "the down arm raises the press flag");
    assert_eq!(app.get_sel_hover_idx(), -1, "…and drops the index in the same breath");
    // The pointer has NOT moved, so `hot` has not changed and `changed hot` cannot fire.
    hover(&app, px, py);
    assert_eq!(
        app.get_sel_hover_idx(),
        -1,
        "nothing on this tile may re-arm the index while the pointer sits on it — Slint's \
         ChangeTracker notifies on a CHANGE only"
    );
    w.process_mouse_input(MouseEvent::Released {
        position: LogicalPoint::new(px, py),
        button: PointerEventButton::Left,
        click_count: 1,
        touch_finger_id: 0,
    });
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert_eq!(app.get_sel_hover_idx(), -1, "…and the release does not either");

    // ANOTHER tile is a different question, and a real leave-and-return re-arms the pressed one.
    hover(&app, t1x + tw / 2.0, t1y + tw / 3.0);
    assert_eq!(app.get_sel_hover_idx(), 1, "a different tile re-arms at once");
    hover(&app, 700.0, 880.0);
    hover(&app, px, py);
    assert_eq!(app.get_sel_hover_idx(), 0, "a real leave-and-return re-arms the pressed tile");
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31 TAIL, skeptic A Y11) — **A WORKER THAT POPS THE HOVER ASK BETWEEN TWO TICKS
/// LEAVES IT RUNNING**, which is the one window in which "at most one hover decode in flight" is not
/// literally true.
///
/// The supersede can only withdraw a QUEUED ask; a decode a worker has already popped is `inflight`
/// and cannot be un-asked. `support::pump_pop` IS the pool's own hand-off (its production callers are
/// the fixed pool and the mac elastic pool), so driving it is driving the worker. The outcome is
/// harmless and is what the spec always said happens — the old frame, if it lands, is simply cached —
/// and this row exists so the SENTENCE cannot drift back to the stronger claim. ONE EXCEPTION since the
/// 2026-09-07 field fix (FB-09-07, M4): a HEIC on the D3D11VA lane under `support::heic_speed_priority()`
/// is ABORTED mid-grid by `hwheic::watch_supersession` the moment the hover's ask is withdrawn, so it does
/// NOT run to completion and nothing is cached — and this row cannot see that, because it drives the pump's
/// bookkeeping (`pump_pop`, `inflight`, `queue`), never a decode's completion.
///
/// FALSIFIER (L28), RUN — AND IT IS NOT THE ONE THIS ROW WAS FIRST GIVEN, which is worth the two
/// lines. Deleting the supersede (`p.queue.retain` + `costly_q.remove`) leaves this row GREEN: the
/// ask it is about has already been POPPED, so there is nothing in the queue to withdraw — that IS
/// the row. (The same mutation reddens `a_hover_miss_requests_at_most_one_fast_frame` with
/// `left: [2, 0] right: [2]`, which is where that falsifier belongs.) The mutation that reddens
/// THIS one is the one that would make the stronger claim true: add `p.inflight.remove(&old);` to
/// the withdraw, so a popped ask is un-asked after all, and it reads
/// `left: ([], [2]) right: ([0], [2])`.
#[test]
fn a_worker_that_pops_the_hover_ask_between_two_ticks_leaves_it_running() {
    let app = boot();
    let r = hp_rig();
    hp_panel(&app);
    let cm = crate::support::cm_bake_key(app.get_output_gamut());
    for i in 0..4 {
        r.film.thumbs.borrow_mut().insert(i, (hp_img(256, 171), cm));
    }
    let tiles = hp_tiles(&app);
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);
    hp_step(&app, &r, 1);
    {
        let p = r.fast.pump.0.lock().unwrap();
        assert_eq!(p.queue.iter().copied().collect::<Vec<_>>(), vec![0], "premise: one ask, queued");
    }
    // THE WORKER, between the two ticks.
    {
        let mut p = r.fast.pump.0.lock().unwrap();
        let popped = crate::support::pump_pop(&mut p);
        assert_eq!(popped.map(|(i, _, _)| i), Some(0), "premise: the worker took the hover's ask");
    }
    // The rest moves. The withdraw looks in the QUEUE, and the ask is not there any more.
    hover(&app, tiles[2].0 + tiles[2].2 / 2.0, tiles[2].1 + tiles[2].2 / 3.0);
    hp_step(&app, &r, 1);
    let p = r.fast.pump.0.lock().unwrap();
    let inflight: Vec<usize> = {
        let mut v: Vec<usize> = p.inflight.iter().copied().collect();
        v.sort_unstable();
        v
    };
    assert_eq!(
        (inflight, p.queue.iter().copied().collect::<Vec<_>>()),
        (vec![0], vec![2]),
        "MEASURED, not argued: the popped ask keeps running for the tile the pointer has left \
         while the new rest queues its own — two hover-originated decodes are live at once, and \
         the frame the old one produces is simply cached (a hardware-lane HEIC under speed priority \
         excepted — FB-09-07 M4; this row pins the pump's bookkeeping, not a decode's completion)"
    );
}

/// v1.0.0-rc (item 31 TAIL, skeptic A Y3 / ledger L22) — **A REOPENED PANEL DOES NOT INHERIT A STALE
/// HOVER.**
///
/// §C.7 presented FIVE L22 clears as the answer to "a destroyed TouchArea never fires `changed
/// has-hover`". A deleted the three Slint ones together — `changed sel-open`, `changed immersive`,
/// `changed modal-open` — and all 28 of this round's rows stayed green; only the Flickable's and
/// `review_selection::step_selection`'s were reachable from a row. They are NOT redundancy, and this row is what they
/// are for: without them a panel that closes while the pointer rests on a tile REOPENS with that
/// index still pushed, so the step rests on a tile the pointer is not on and shows its card after the
/// third of a second — a photograph on screen for a tile nobody is pointing at, with nothing on the
/// way to clear it but a pointer move over the grid.
///
/// The pointer is moved off the grid WHILE THE PANEL IS CLOSED, on purpose: no `SelTile` exists then,
/// so nothing writes the index in either direction and the reopened state is the clears' own work.
/// This row runs at "After a short rest" and sleeps past `HOVER_REST_MS` (333 ms) rather than at "At
/// once", because the claim is that nothing shows even when the feature is given its whole clock.
///
/// **THREE EDGES, ONE PER CLEAR (09-07, verifier Y2).** The row shipped with the CLOSE edge only,
/// and the verifier measured exactly what that pinned: deleting `changed sel-open` ALONE reddened
/// it, while deleting `changed immersive` + `changed modal-open` together LEFT IT GREEN. Two of the
/// three clears were therefore real, correct and reachable from no row in the tree, and the
/// paragraph above read as though this row covered all three. They have a leg each now — the
/// IMMERSIVE edge (`sel-open && !immersive` is the panel's own mount gate, so F11 destroys every
/// tile TouchArea exactly as the close does) and the MODAL edge (a sheet puts a scrim, and for the
/// blocking ones a swallow, between the pointer and the tiles, so the hovered tile stops being
/// hovered without ever saying so). In both, THE POINTER NEVER MOVES: that is the ordinary case,
/// and it leaves the edge's own observer as the only thing that can drop the index, so each leg is
/// exactly its own clear and nothing else.
///
/// **WHICH ASSERTS DISCRIMINATE (09-07, verifier N1).** The row's claims are the INDEX after each of
/// the three edges — that is what would carry a stale hover into a remounted panel, and it is what
/// every falsifier below reddens. `!sel_preview_shown` and the zero `HoverPreview` element count are
/// DOWNSTREAM CONFIRMATIONS: with the index at −1 the step publishes nothing, so neither can fail
/// while the index assert above it holds. The verifier tried two ways to make them fail on their own
/// — the empty publish arm made to claim a card, and the pointer left ON tile 0 through the close
/// and the reopen — and both left the row green. They are kept because they say what the
/// photographer would see, not because they are separate evidence.
///
/// FALSIFIERS (L28), ALL FOUR RUN: delete the three Slint clears together and the close-edge assert
/// reddens with `left: 0 right: -1`, the index the reopened panel would have inherited; delete
/// `changed immersive` ALONE and the immersive leg reddens the same way; delete `changed modal-open`
/// ALONE and the modal leg does; and the two-clear batch that used to leave this row green now bites
/// on the immersive leg, which is the first of the two it reaches.
#[test]
fn a_reopened_panel_does_not_inherit_a_stale_hover() {
    let app = boot();
    let r = hp_rig();
    hp_panel(&app);
    app.set_hover_preview_instant(false);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    r.fast.cache.borrow_mut().insert(0, hp_entry(2048, 1365, 0));
    let tiles = hp_tiles(&app);
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);
    assert_eq!(app.get_sel_hover_idx(), 0, "premise: the pointer is on tile 0 and the index says so");

    // THE PANEL CLOSES. Its own unmount destroys every tile TouchArea at once, so `changed sel-open`
    // is the only thing that can clear the pushed index; the step's arm 1 returns the state machine
    // to its default because the gate went false with it.
    app.set_sel_open(false);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    hp_step(&app, &r, 1);
    assert_eq!(app.get_sel_hover_idx(), -1, "the close edge clears the pushed index");
    assert_eq!(
        r.hover.state.get(),
        crate::support::HoverState::default(),
        "…and the dead gate returns the state machine to its default"
    );

    // The pointer moves away while there is no grid to hear it, then the panel REOPENS.
    hover(&app, 700.0, 880.0);
    app.set_sel_open(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    hp_step(&app, &r, 1);
    std::thread::sleep(std::time::Duration::from_millis(360)); // past HOVER_REST_MS = 333
    hp_step(&app, &r, 1);

    assert_eq!(
        app.get_sel_hover_idx(),
        -1,
        "a reopened panel may not inherit the index the closed one was resting on"
    );
    assert!(
        !app.get_sel_preview_shown(),
        "…so a full rest passes with the pointer nowhere near the grid and nothing shows"
    );
    assert_eq!(
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "HoverPreview")
            .count(),
        0,
        "…which the element tree agrees with, because the mount is an `if`"
    );

    // ── THE IMMERSIVE EDGE. `sel-open && !immersive` is the Review panel's own mount gate — in
    // immersive the panel is not hidden, it is UNMOUNTED — so F11 destroys every tile TouchArea at
    // once with no `changed has-hover` to say so (L22), and `changed immersive` is the clear that
    // owns that edge. The pointer is put back on tile 0 through an off-grid bounce, because `hot` is
    // still latched from the leg above and Slint notifies on a CHANGE only.
    hover(&app, 700.0, 880.0);
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);
    assert_eq!(app.get_sel_hover_idx(), 0, "premise: the pointer is back on tile 0");
    app.set_immersive(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    hp_step(&app, &r, 1);
    app.set_immersive(false);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    hp_step(&app, &r, 1);
    std::thread::sleep(std::time::Duration::from_millis(360)); // past HOVER_REST_MS = 333
    hp_step(&app, &r, 1);
    assert_eq!(
        app.get_sel_hover_idx(),
        -1,
        "leaving immersive may not restore the hover its own unmount destroyed"
    );
    assert!(!app.get_sel_preview_shown(), "…so a full rest passes and nothing shows");
    assert_eq!(
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "HoverPreview")
            .count(),
        0,
        "…which the element tree agrees with"
    );

    // ── THE MODAL EDGE. `modal-open` is an `out` property, not a settable one — it ORs the seven
    // flags of `modal-open-base` plus `welcome-open`, eight in all, and `settings-open` is the
    // first of the seven — so this leg drives the source and asserts the derived flag it needs.
    // `popup-open` carries `modal-open` into the gate, so the step's state is forced to its default
    // while the sheet is up. What `changed modal-open` ADDS is the clear of the SOURCE on the OPEN
    // direction, so the card cannot come back on the sheet's CLOSE under a pointer that never
    // moved — which is why this leg never moves it.
    hover(&app, 700.0, 880.0);
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);
    assert_eq!(app.get_sel_hover_idx(), 0, "premise: the pointer is on tile 0 once more");
    app.set_settings_open(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(app.get_modal_open(), "premise: a sheet is up, so the gate is dead");
    hp_step(&app, &r, 1);
    app.set_settings_open(false);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    hp_step(&app, &r, 1);
    std::thread::sleep(std::time::Duration::from_millis(360));
    hp_step(&app, &r, 1);
    assert_eq!(
        app.get_sel_hover_idx(),
        -1,
        "a sheet's close may not hand the card back under a pointer that never moved"
    );
    assert!(!app.get_sel_preview_shown(), "…so a full rest passes and nothing shows");
    assert_eq!(
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "HoverPreview")
            .count(),
        0,
        "…which the element tree agrees with"
    );
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 31 TAIL, skeptic B Y7, h8) — **A HOVER WITH NO PICTURE SAYS SO ONCE, AND NEVER
/// ONCE A TICK.**
///
/// A rest that finds neither a fast frame nor a baked thumbnail shows nothing — and, before this
/// tail, said nothing: the record falls to `HoverPub::default()`, so the show arm (guarded by
/// `rec.idx >= 0`) never runs and the log is silent. That is the exact class h8 exists for, and it is
/// reachable in ordinary use: during an output-gamut re-bake `standin_thumb` returns `None` for a
/// second or two while the tile beside it deliberately keeps drawing the old bake.
///
/// **WHAT THIS ROW READS, AND WHY IT IS THE CELL RATHER THAN THE LINE.** `support::log_event` writes
/// to stderr and to the session log; neither is capturable from inside a `cargo test` row, and no row
/// in this file greps a log. The once-per-index CELL is the guard — the line is emitted if and only
/// if `no_picture_logged` changes — so the cell's value over N ticks is exactly the claim "one line,
/// never per tick", stated plainly rather than dressed up as a log assertion.
///
/// FALSIFIER (L28), RUN: delete `hover.no_picture_logged.set(no_pic);` — which is what makes the
/// comparison true on every tick and the line per-tick — and the first cell assert reddens with
/// `left: None right: Some(0)`.
#[test]
fn a_hover_with_no_picture_says_so_once_and_never_once_a_tick() {
    let app = boot();
    let r = hp_rig();
    hp_panel(&app); // "At once": the rest is not this row's subject
    let tiles = hp_tiles(&app);
    // NEITHER TIER HAS ANYTHING for this shot — no fast entry, no baked thumbnail.
    hover(&app, tiles[0].0 + tiles[0].2 / 2.0, tiles[0].1 + tiles[0].2 / 3.0);
    hp_step(&app, &r, 1);
    assert!(!app.get_sel_preview_shown(), "premise: nothing to show, so no card");
    assert_eq!(
        r.hover.no_picture_logged.get(),
        Some(0),
        "the first tick of the state names the shot — one line"
    );
    for _ in 0..40 {
        hp_step(&app, &r, 1);
    }
    assert_eq!(
        r.hover.no_picture_logged.get(),
        Some(0),
        "forty more ticks of the same state may not re-arm the key: once per index, never per tick"
    );

    // A DIFFERENT shot with nothing to show earns its own line.
    hover(&app, tiles[2].0 + tiles[2].2 / 2.0, tiles[2].1 + tiles[2].2 / 3.0);
    hp_step(&app, &r, 1);
    assert_eq!(r.hover.no_picture_logged.get(), Some(2), "a new rest is a new line");

    // …and a picture RELEASES the key, so the same shot losing its bake again would say so again.
    let cm = crate::support::cm_bake_key(app.get_output_gamut());
    r.film.thumbs.borrow_mut().insert(2, (hp_img(256, 171), cm));
    hp_step(&app, &r, 1);
    assert_eq!(r.hover.no_picture_logged.get(), None, "a picture releases the key");
    assert!(app.get_sel_preview_shown(), "…because there is a card now");
    app.set_sel_open(false);
}

// ══════════════════════════════════════════════════════════════════════════════════════════════
// v1.0.0-rc (queue item 37, sheet 2.9) — THE REVIEW PANEL'S MINI SCROLL BAR, AS ONE COMPONENT.
//
// The owner, verbatim (2026-09-07): "the review panel does not have the scroll bar like the
// filmstrip/grid, add it". The dock grid already carried exactly that bar — an 8 px right-edge
// band, a 4 px track, a 6 px proportional thumb, accent while engaged, press-or-drag to seek —
// written inline in `main_window.slint`. This round minted it as `MiniVBar` in `widgets.slint`,
// migrated the dock grid's copy onto it, and mounted it in the Review panel's 20 px right pad.
//
// WHAT THESE ROWS CAN AND CANNOT SEE, stated before the first assert. The rig CAN count an
// `if`-gated mount, read an element's window-space rect and drive real pointer events into the
// band's own TouchArea. It CANNOT see a `visible:` (ledger L49 — so the mount row reads the markup
// for the `if` as well as counting), it cannot see the thumb's colour or its `Theme.anim` fade
// under a held pointer (no row below claims either), and it cannot see the blit the enclosing
// `GlassPanel` layer performs — the geometry row pins the band's own window-space device
// integrality, which is what this markup owns, and the panel's own origin fraction is stated in
// the round record rather than asserted here.
// ══════════════════════════════════════════════════════════════════════════════════════════════

/// `round(v · s) / s`, with `s` floored at 0.5 exactly as the markup's `sfx` idiom floors it — the
/// device-pixel snap `HoverPreview` and the modal dialogs already use, re-spelled here so a row can
/// compute the expected edge instead of transcribing it.
fn mvb_snap(v: f32, sf: f32) -> f32 {
    let s = sf.max(0.5);
    (v * s).round() / s
}

/// One window-space rect, `(x, y, w, h)` — what `ElementHandle`'s `absolute_position` and `size`
/// collapse to for the rows below. Named because the pair of them trips `clippy::type_complexity`,
/// and a `type` is the fix this file already uses (`QuietToast`); a fresh allow-attribute is not
/// permitted by this round's gate.
type MvbRect = (f32, f32, f32, f32);

/// `selgrid`'s window-space rect and the ONE `MiniVBar`'s.
///
/// The count assert is the row's own premise, not decoration: `review_panel` never opens the folder
/// grid dock, whose `MiniVBar` lives inside `if root.grid-open && … : griddock`, so with the dock
/// closed every `MiniVBar` in the tree is the Review panel's.
fn mvb_review_geom(app: &ui::MainWindow) -> (MvbRect, MvbRect) {
    let grid = crate::test_rig::find(app, "MainWindow::selwrap / ReviewPanel::selgrid").into_iter()
        .next()
        .expect("the Review panel's grid wrapper `selgrid`");
    let bars: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "MiniVBar").collect();
    assert_eq!(
        bars.len(),
        1,
        "the fixture must hold exactly ONE MiniVBar — the Review panel's (the dock grid is closed)"
    );
    let (gp, gs) = (grid.absolute_position(), grid.size());
    let (bp, bs) = (bars[0].absolute_position(), bars[0].size());
    ((gp.x, gp.y, gs.width, gs.height), (bp.x, bp.y, bs.width, bs.height))
}

/// The Review grid's CONTENT height, evaluated by hand off `gridcol`'s own markup — 7 px top pad,
/// `n` tiles, `n − 1` 18 px row gaps, 11 px bottom pad — with the tile height MEASURED off a
/// mounted `SelTile` rather than transcribed from `review_rows.rs`.
fn mvb_content_h(tile_h: f32, rows: usize) -> f32 {
    7.0 + rows as f32 * tile_h + (rows as f32 - 1.0) * 18.0 + 11.0
}

/// v1.0.0-rc (item 37, R1) — **THE BAR IS AN `if`, AND IT IS GONE WHEN EVERYTHING FITS.**
///
/// Ledger L4 (an invisible element still occupies layout and still takes clicks) and L49 (the rig
/// cannot tell an unmounted element from a `visible: false` one). This row counts the mount across the
/// overflow edge; by L49 the count alone does not prove the gate is an `if`, and the gate's form is not
/// checked here.
///
/// FALSIFIER (L28), IN the harness and RUN: mount the bar unconditionally (drop the
/// `if selflick.viewport-height > selflick.height :` prefix) and the short leg reddens with
/// `left: 1 right: 0`.
#[test]
fn the_review_panels_scroll_bar_mounts_only_when_the_grid_overflows() {
    let app = boot();
    review_panel(&app, sel_rows(12));
    assert!(
        !app.get_grid_open(),
        "premise: the dock grid is closed, so every MiniVBar found here is the Review panel's"
    );
    let long = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "MiniVBar")
        .count();
    assert_eq!(long, 1, "twelve rows overflow the panel — the bar must be mounted");

    // THE SHORT LEG, with a geometric premise instead of a hopeful one: one row of tiles plus
    // `gridcol`'s own 7 px / 11 px pads is shorter than the grid wrapper, so the content genuinely
    // fits and the gate genuinely closes.
    crate::review_rows_tests::show_whole_list(&app, sel_rows(1));
    hover(&app, 700.0, 400.0);
    let tiles = hp_tiles(&app);
    assert_eq!(tiles.len(), 2, "one row = two tiles");
    let grid = crate::test_rig::find(&app, "MainWindow::selwrap / ReviewPanel::selgrid").into_iter()
        .next()
        .expect("`selgrid`");
    let vp_h = grid.size().height;
    let content = mvb_content_h(tiles[0].3, 1);
    assert!(
        content < vp_h,
        "premise: one row ({content} px of content) must FIT the {vp_h} px viewport"
    );
    let short = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "MiniVBar")
        .count();
    assert_eq!(short, 0, "one row fits the panel — the bar must be genuinely absent");
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 37, R2) — **THE BAND LANDS ON WHOLE DEVICE PIXELS AT EVERY FIELD SCALE.**
///
/// The panel sits at window x 3 and the band at panel x 486, so the band's WINDOW x is 489 — 733.5
/// device px at the owner's 150 %, half a column under a 4 px track and a 6 px thumb (ledger L48,
/// and the reason round 31 snapped every edge of the hover card). The mount therefore rounds its
/// window-space left edge, top edge and BOTTOM edge onto the device grid and derives its height
/// from the two snapped edges — a snapped top over a raw, layout-derived `selgrid.height` would put
/// the bottom straight back off the grid.
///
/// Every expectation here is computed from the MEASURED `selgrid` rect, never from the literals, so
/// the row survives a panel-width or padding change and reddens on a placement change.
///
/// FALSIFIER (L28), IN the harness and RUN: drop the snap (bind `x` to the raw
/// `selgrid.x + selgrid.width + 6px` and `height` to `selgrid.height`) and the 125 % and 150 % legs
/// redden on the device-integrality assert; move the band to the tiles' flank and the clearance
/// assert reddens.
#[test]
fn the_review_scroll_bar_band_lands_on_whole_device_pixels() {
    let app = boot();
    review_panel(&app, sel_rows(12));
    let mut snap_engaged = false;
    // TWO PANEL SHAPES, because the row that only ever measures one arrangement measures a
    // coincidence: the "Selected: N" chip row mounts above the grid on a non-empty selection and
    // pushes `selgrid` down by its own text-derived height.
    for selected in [0i32, 3] {
        app.set_count_selected(selected);
        app.set_selected_chip_label(slint::format!("Selected: {selected}"));
        for sf in [1.0f32, 1.25, 1.5, 2.0] {
            app.set_win_sf(sf);
            hover(&app, 700.0, 400.0);
            let ((gx, gy, gw, gh), (bx, by, bw, bh)) = mvb_review_geom(&app);
            println!(
                "R2 sel {selected} sf {sf}: selgrid ({gx}, {gy}, {gw}, {gh})  band ({bx}, {by}, {bw}, {bh})  \
                 device ({}, {}) .. ({}, {})",
                bx * sf,
                by * sf,
                (bx + bw) * sf,
                (by + bh) * sf
            );
            assert!((bw - 8.0).abs() < 1e-3, "sf {sf}: the band is 8 px wide, got {bw}");
            // WHERE: sheet 2.9a ★ (a) — 6 px past the grid's right edge, centred in the 20 px pad.
            let (raw_x, raw_top, raw_bot) = (gx + gw + 6.0, gy, gy + gh);
            let want_x = mvb_snap(raw_x, sf);
            let want_top = mvb_snap(raw_top, sf);
            let want_bot = mvb_snap(raw_bot, sf);
            assert!(
                (bx - want_x).abs() < 2e-3,
                "sf {sf}: band x {bx} != snapped (selgrid right {} + 6) = {want_x}",
                gx + gw
            );
            assert!((by - want_top).abs() < 2e-3, "sf {sf}: band y {by} != snapped selgrid y {want_top}");
            assert!(
                (by + bh - want_bot).abs() < 2e-3,
                "sf {sf}: band bottom {} != snapped selgrid bottom {want_bot}",
                by + bh
            );
            for (name, v) in [("x", bx), ("y", by), ("x+w", bx + bw), ("y+h", by + bh)] {
                let dev = v * sf;
                assert!(
                    (dev - dev.round()).abs() < 2e-3,
                    "sf {sf}: band {name} = {v} logical => {dev} device, not a whole device pixel"
                );
            }
            // …and it lives entirely in the panel's right pad: past the grid, inside the 20 px pad.
            assert!(bx >= gx + gw - 1e-3, "sf {sf}: the band {bx} overlaps the tiles (grid ends {})", gx + gw);
            assert!(
                bx + bw <= gx + gw + 20.0 + 1e-3,
                "sf {sf}: the band ends at {} — past the panel's own 20 px right pad",
                bx + bw
            );
            if (raw_x - want_x).abs() > 1e-4
                || (raw_top - want_top).abs() > 1e-4
                || (raw_bot - want_bot).abs() > 1e-4
            {
                snap_engaged = true;
            }
        }
    }
    // THE TEETH (the `confirm_dialog_btn_borders_land_on_device_pixels` idiom): if every raw edge
    // in every combination were already device-whole, every assert above would pass with the snap
    // deleted and this row would prove nothing.
    assert!(
        snap_engaged,
        "the snap never moved an edge — the raw geometry was already device-integer in all eight          combinations, so this row lost its teeth"
    );
    app.set_count_selected(0);
    app.set_win_sf(1.0);
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 37, R3) — **A PRESS OR A DRAG IN THE BAND SEEKS, AND THE SEEK CLEARS THE HOVER.**
///
/// The component's arithmetic, verbatim from the dock grid's: the target is
/// `−clamp((mouse-y − padt − thumbh/2) / (trackh − thumbh), 0, 1) × (content − vp)`. At the band's
/// vertical MIDDLE the bracket is exactly ½ whatever the thumb's height — `padt + thumbh/2 +
/// (trackh − thumbh)/2 = padt + trackh/2 = height/2` — so the middle press has a closed-form
/// expectation that does not need the thumb measured at all.
///
/// `content − vp` is checked TWO WAYS rather than taken from the app: the drag-to-bottom leg reads
/// what the clamp produces, and `mvb_content_h` computes the same quantity by hand off `gridcol`'s
/// 7/18/11 markup with the tile height measured off a mounted `SelTile`.
///
/// The hover leg is a MECHANISM pin, not an end-state one: the pointer is already resting in the
/// band when the index is re-armed by hand, so no tile can fire a `hover-changed` and the Flickable's
/// `changed viewport-y` is the only writer left that could clear it.
///
/// TIGHTER THAN THE SPEC, flagged in the round record: the spec allowed one row pitch (183.33 px)
/// on the middle leg; the formula is exact, so the row asserts 1.0 px.
///
/// TWO THINGS THE HARNESS DISPROVED, written down rather than left as plausible sentences.
/// (a) THE MIDDLE PRESS CANNOT SEE `padt`. With `mouse-y = height/2` the bracket is
/// `(height/2 − padt − thumbh/2) / (trackh − thumbh)` and `trackh = height − 2·padt`, so the
/// numerator is exactly half the denominator for ANY pad and ANY thumb: a 12 px pad left the middle
/// leg green. Hence leg (2b) below, a quarter down the band, where nothing cancels.
/// (b) THE `clamp(…, 0, 1)` IS REDUNDANT IN BOTH HOSTS AS THE RIG CAN SEE THEM. Deleting it from the
/// component's two seek arms left every leg here green, because a Flickable clamps its own
/// `viewport-y` to its bounds: the drag-to-bottom leg's overshoot (DERIVED, not asserted: the
/// unclamped bracket is 1.18 over a −1651 travel) and the top leg's wrong-way positive were both
/// absorbed, and no assert here could see either. The clamp is kept because it is the retired
/// inline block's arithmetic verbatim and because a host without a Flickable would need it — but NO
/// row here claims it is load-bearing, and the round record carries the negative result.
///
/// FALSIFIER (L28), IN the harness and RUN: change the component's `padt` from 8 px to 12 px and
/// leg (2b) reddens with `a quarter-down press must land -261.8031, got -250.35712`; drop the leading
/// minus from the component's seek expression and leg (1) reddens FIRST, with `a drag to the bottom
/// of the band must land the LAST row: want -1651, got 0` — the seek runs the wrong way and the
/// Flickable clamps the positive result back to zero.
#[test]
fn a_press_in_the_review_scroll_bar_seeks_the_grid() {
    let app = boot();
    review_panel(&app, sel_rows(12));
    let tiles = hp_tiles(&app);
    let ((_gx, _gy, _gw, gh), (bx, by, bw, bh)) = mvb_review_geom(&app);
    let travel = mvb_content_h(tiles[0].3, 12) - gh;
    assert!(travel > 100.0, "premise: twelve rows must genuinely overflow (travel {travel})");
    let cx = bx + bw / 2.0;

    // (1) A DRAG TO THE BAND'S BOTTOM — the clamp's far end.
    drag(&app, &[(cx, by + bh / 2.0), (cx, by + bh - 1.0)]);
    let bottom = app.get_sel_vp_y();
    assert!(
        (bottom + travel).abs() < 1.0,
        "a drag to the bottom of the band must land the LAST row: want {}, got {bottom} \
         (content − viewport, evaluated by hand off gridcol's 7/18/11 pads)",
        -travel
    );

    // (2) THE MIDDLE — and the hover clear, with the pointer resting in the band so nothing else can.
    app.set_sel_hover_idx(7);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    click(&app, cx, by + bh / 2.0, i_slint_core::items::PointerEventButton::Left);
    let mid = app.get_sel_vp_y();
    assert!(
        (mid + travel / 2.0).abs() < 1.0,
        "a press at the band's middle must land HALF the travel: want {}, got {mid}",
        -travel / 2.0
    );
    assert_eq!(
        app.get_sel_hover_idx(),
        -1,
        "a seek scrolls the grid under a resting pointer, so the hovered index it names is no \
         longer under that pointer — `changed viewport-y` is the only writer that can say so"
    );

    // (2b) AN ASYMMETRIC POINT — a quarter down the band, where `padt` and the thumb's own height
    //      are terms no symmetry cancels. The expected value is the component's formula evaluated
    //      here from the band's MEASURED rect and the thumb's MEASURED height, with the pad written
    //      out as the 8 px the component declares — so a change to that declaration reddens this.
    let thumb = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MiniVBar::thumb")
        .next()
        .expect("the bar's thumb");
    let th = thumb.size().height;
    let padt = 8.0f32;
    let trackh = bh - 2.0 * padt;
    let py = by + bh * 0.25;
    let frac = (((py - by) - padt - th / 2.0) / (trackh - th)).clamp(0.0, 1.0);
    let want = -frac * travel;
    assert!(want < -1.0 && want > -travel + 1.0, "premise: the quarter press lands strictly inside the travel (got {want})");
    click(&app, cx, py, i_slint_core::items::PointerEventButton::Left);
    assert!(
        (app.get_sel_vp_y() - want).abs() < 1.0,
        "a quarter-down press must land {want}, got {} (band y {by} h {bh}, padt {padt}, \
         trackh {trackh}, thumbh {th}, travel {travel})",
        app.get_sel_vp_y()
    );

    // (3) THE TOP — the near end of the travel.
    click(&app, cx, by + 2.0, i_slint_core::items::PointerEventButton::Left);
    let top = app.get_sel_vp_y();
    assert!((top).abs() < 1.0, "a press at the top of the band must land row 0: got {top}");
    app.set_sel_open(false);
}

/// v1.0.0-rc (item 37, R4) — **THE THUMB FOLLOWS THE FLICKABLE, NOT THE OTHER WAY ROUND.**
///
/// Driven through the RECENTER CHANNEL (`sel-scroll-y` + a `sel-scroll-seq` bump), which is the real
/// Rust→Slint route `review_selection::step_selection` uses and the one path that moves the viewport with no
/// pointer event anywhere near the band — so the thumb's position can only have come from its own
/// `frac` binding.
///
/// FALSIFIER (L28), IN the harness and RUN: bind the component's `frac` to `0.0` and this row
/// reddens with the thumb parked at the track's top.
#[test]
fn the_review_scroll_bars_thumb_follows_the_viewport() {
    let app = boot();
    review_panel(&app, sel_rows(12));
    let tiles = hp_tiles(&app);
    let ((_gx, _gy, _gw, gh), (_bx, by, _bw, bh)) = mvb_review_geom(&app);
    let travel = mvb_content_h(tiles[0].3, 12) - gh;

    app.set_sel_scroll_y(-travel / 2.0);
    app.set_sel_scroll_seq(app.get_sel_scroll_seq() + 1);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    hover(&app, 700.0, 880.0); // off the panel body; a layout pass, no press anywhere near the band
    assert!(
        (app.get_sel_vp_y() + travel / 2.0).abs() < 1.0,
        "premise: the recentre channel really moved the viewport to half the travel (got {})",
        app.get_sel_vp_y()
    );

    let thumb = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MiniVBar::thumb")
        .next()
        .expect("the bar's thumb");
    let ty = thumb.absolute_position().y;
    let th = thumb.size().height;
    // the component's own binding: padt + (trackh − thumbh) · frac, with padt 8 and trackh = h − 16
    let want = by + 8.0 + (bh - 16.0 - th) * 0.5;
    assert!(
        (ty - want).abs() < 0.5,
        "the thumb must sit at half its travel: want {want}, got {ty} (band y {by} h {bh}, thumb h {th})"
    );
    app.set_sel_open(false);
}

// ── 2026-10-29 (the jump lists round) — THE REVIEW JUMP LIST. ──────────────────────────────────

/// The Review panel open on a 1400 × `h` window with `rows` rows (2 photos each), motion off, and the
/// rows Rust would publish for the tier the panel reports (the rig runs no tick).
fn jr_panel(app: &ui::MainWindow, h: f32, rows: slint::ModelRc<ui::SelTileRow>) {
    use slint::Model;
    app.window().set_size(slint::LogicalSize::new(1400.0, h));
    app.set_motion_ui(false);
    app.set_immersive(false);
    app.set_compare(false);
    app.set_grid_open(false);
    app.set_settings_open(false);
    app.set_sel_open(true);
    let n = rows.row_count();
    crate::review_rows_tests::show_whole_list(app, rows);
    hover(app, 900.0, 400.0);
    let picks = crate::support::jump_rows(n, app.get_review_jump_n().max(0) as usize);
    app.set_review_jump_rows(slint::ModelRc::new(slint::VecModel::from(picks.iter().map(|&r| r as i32).collect::<Vec<i32>>())));
    crate::review_rows_tests::show_jump_entries(app);
    hover(app, 900.0, 400.0);
}

/// Open the list the way a person does: rest 9 px left of the bar's band for 340 ms. Returns the bar.
fn jr_open(app: &ui::MainWindow) -> MvbRect {
    let (_g, bar) = mvb_review_geom(app);
    sj_rest(app, bar.0 - 9., bar.1 + bar.3 / 2., 340);
    assert!(jr_list(app).is_some(), "the Review jump list opened");
    bar
}

/// The open list's keep-open area (the `PhotoJump` element) and its card.
fn jr_list(app: &ui::MainWindow) -> Option<(MvbRect, MvbRect)> {
    use i_slint_backend_testing::ElementHandle as E;
    let e = E::find_by_element_type_name(app, "PhotoJump").next()?;
    let c = E::find_by_element_id(app, "PhotoJump::card").next()?;
    let r = |e: &E| (e.absolute_position().x, e.absolute_position().y, e.size().width, e.size().height);
    Some((r(&e), r(&c)))
}

/// The entries' rects, top to bottom.
fn jr_entries(app: &ui::MainWindow) -> Vec<MvbRect> {
    let mut v: Vec<MvbRect> = i_slint_backend_testing::ElementHandle::find_by_element_id(app, "PhotoJump::entry")
        .map(|e| (e.absolute_position().x, e.absolute_position().y, e.size().width, e.size().height))
        .collect();
    v.sort_by(|a, b| a.1.total_cmp(&b.1));
    v
}

/// Which entry the current entry's accent plate stands on.
fn jr_plate(app: &ui::MainWindow) -> Option<usize> {
    let p = i_slint_backend_testing::ElementHandle::find_by_element_id(app, "PhotoJump::plate").next()?;
    let cy = p.absolute_position().y + p.size().height / 2.;
    jr_entries(app).iter().position(|e| cy > e.1 && cy < e.1 + e.3)
}

/// 2026-10-29 (owner: "keep the fixed even sampled but the previews number should have a few fixed
/// tiers to snap to … actually the logical res not the screen pixels"; "add a smaller tier if a
/// laptop user uses it non-maximized"; "It adapts to whatever the true height is and do the math so
/// the total number of photos does not change and the total height is equal to the actual slider")
/// — **THE REVIEW JUMP LIST'S ENTRY COUNT SNAPS TO 12 / 17 / 25 / 40 / 64 BY THE SCROLL BAR'S REAL
/// TRACK HEIGHT; ITS ENTRIES SHARE THAT TRACK EXACTLY, THE FIRST LEVEL WITH ITS TOP AND THE LAST
/// ENDING AT ITS BOTTOM; WITH NO MORE ROWS THAN ENTRIES IT SHOWS EVERY ROW AT THE TIER'S OWN PITCH.**
/// Measured at the plan's window heights: the logical height of a 864, 1080, 1440 and 2160 px tall
/// screen less a 48 px taskbar, and a short laptop window. Prints the measured tracks.
///
/// FALSIFIER (L28), ALL RUN: move a threshold (`< 600px` to `< 700px`) and the 1032 px row reddens.
#[test]
fn the_review_jump_list_snaps_to_its_tier_and_fills_the_track_exactly() {
    for (h, want) in [(560., 12), (816., 17), (1032., 25), (1392., 40), (2112., 64)] {
        let app = boot();
        jr_panel(&app, h, sel_rows(300));
        let bar = jr_open(&app);
        let (top, track) = (bar.1 + 8., bar.3 - 16.);
        eprintln!("review jump list: window {h} px, track {track:.1} px, {} entries", app.get_review_jump_n());
        assert_eq!(app.get_review_jump_n(), want, "window {h}: track {track}");
        let e = jr_entries(&app);
        assert_eq!(e.len(), want as usize, "window {h}: one entry per sampled row");
        let pitch = track / want as f32;
        assert!((e[0].1 - top).abs() < 0.5, "window {h}: the first entry level with the track's top ({} vs {top})", e[0].1);
        let last = e[want as usize - 1];
        assert!((last.1 + last.3 + 2. - (top + track)).abs() < 0.5, "window {h}: the last ends at the track's bottom");
        assert!(e.windows(2).all(|p| (p[1].1 - p[0].1 - pitch).abs() < 0.05), "window {h}: one pitch apart ({pitch})");
        assert!(e.iter().all(|r| (r.2 - 1.5 * 2. * (pitch - 6.) - 6.).abs() < 0.05), "window {h}: two 3:2 photos an entry");
    }
    // Ten rows on a 25-entry window: every row, at the 25-entry pitch.
    let app = boot();
    jr_panel(&app, 1032., sel_rows(10));
    let bar = jr_open(&app);
    let e = jr_entries(&app);
    assert_eq!(e.len(), 10, "every row");
    assert!(e.windows(2).all(|p| (p[1].1 - p[0].1 - (bar.3 - 16.) / 25.).abs() < 0.05), "at the tier's own pitch");
}

/// 2026-10-29 (owner: the Mac Dock-style zoom, "keep it"; "make the zoom and select snappy instead
/// of having a delay for the zoom-in") — **THE ENTRY UNDER THE POINTER IS AT ONCE 1.8 TIMES ITS
/// SIZE, ITS NEIGHBOURS 1.48 AND 1.16, THE NEXT UNCHANGED, AND THE POINT UNDER THE POINTER STAYS
/// UNDER IT; THE CARD KEEPS ITS WIDTH AND THE ZOOMED ENTRY GROWS OUT PAST IT (owner, testing rc.2:
/// "should only zoom the affected thumbnails not the whole menu panel"); BESIDE IT THE LABEL NAMES
/// ITS PHOTOS; THE BIG HOVER PREVIEW IS OFF WHILE THE LIST IS OPEN; A CLOUD-ONLY PHOTO SHOWS THE
/// CLOUD OUTLINE.**
///
/// FALSIFIER (L28), ALL RUN: zoom 1.6 (`0.8` to `0.6`) and the 1.8 row reddens; widen the reach
/// (`2.5` to `3.5`) and the unchanged row reddens; drop `lift` and the under-the-pointer row
/// reddens; drop `!root.review-jump-open` from `hover-preview-live` and its row reddens; drop the
/// cloud outline and its row reddens; let the card grow with the zoom again (its width
/// `2 * root.tw + 18px` to `2 * (1 + root.grow(root.under)) * root.tw + 18px`) and the card row
/// reddens; drop the list's `changed under` copy and the entry-under-the-pointer row reddens.
#[test]
fn the_review_jump_list_zooms_at_once_under_the_pointer_and_names_its_photos() {
    use i_slint_backend_testing::ElementHandle as E;
    use slint::Model;
    let app = boot();
    app.set_hover_to_preview(true);
    let rows = sel_rows(300);
    let mut r0 = rows.row_data(0).unwrap();
    r0.a.valid = false;
    r0.a.cloud = true;
    rows.set_row_data(0, r0);
    jr_panel(&app, 1032., rows);
    assert!(app.get_hover_preview_live(), "precondition: the hover preview is live");
    jr_open(&app);
    assert!(!app.get_hover_preview_live(), "the hover preview is off while the list is open");
    let (_, card) = jr_list(&app).unwrap();
    let e0 = jr_entries(&app);
    let th = e0[0].3 - 4.;
    assert_eq!(app.get_review_jump_focus(), 0, "by the bar: the current entry is where loading starts");
    let k = 10;
    let (px, py) = (card.0 + 12., e0[k].1 + e0[k].3 / 2.);
    hover(&app, px, py); // no time passes: the zoom has no easing and no delay
    assert_eq!(app.get_review_jump_focus(), k as i32, "over the list: the entry under the pointer is");
    let e = jr_entries(&app);
    for (d, s) in [(0usize, 1.8f32), (1, 1.48), (2, 1.16), (3, 1.0)] {
        for i in [k - d, k + d] {
            assert!((e[i].3 - (s * th + 4.)).abs() < 0.05, "entry {i}, {d} from the pointer: {s}× ({} vs {})", e[i].3, s * th + 4.);
        }
    }
    assert!((e[k].1 + e[k].3 / 2. - py).abs() < 0.5, "the pointer's point stays under it ({} vs {py})", e[k].1 + e[k].3 / 2.);
    let (_, zoomed) = jr_list(&app).unwrap();
    assert!((zoomed.2 - card.2).abs() < 0.05, "the card keeps its width ({} vs {})", zoomed.2, card.2);
    assert!(e[k].0 + e[k].2 > zoomed.0 + zoomed.2 + 10., "the zoomed entry grows out past the card");
    let r = crate::support::jump_rows(300, 25)[k];
    let label = format!("photos {}–{} of 600", 2 * r + 1, 2 * r + 2);
    let l = E::find_by_accessible_label(&app, &label).next().unwrap_or_else(|| panic!("the label \"{label}\""));
    assert!(l.absolute_position().x > e[k].0 + e[k].2, "the label is beside the entry");
    // Entry 0's first photo is only in the cloud: the outline, inside the list.
    let (_, card) = jr_list(&app).unwrap();
    assert!(
        E::find_by_element_type_name(&app, "CloudGlyph").any(|g| g.absolute_position().x >= card.0 && g.absolute_position().y < e[0].1 + e[0].3),
        "the cloud outline on the cloud-only photo"
    );
    // Leaving closes the list and gives the hover preview back.
    sj_rest(&app, 900., 400., 200);
    assert!(jr_list(&app).is_none() && app.get_hover_preview_live(), "closed: the hover preview is back");
}

/// 2026-10-29 (owner: "click/drag jump"; the same current-entry rules as the Settings list; "the
/// wheel scrolls the panel") — **A CLICK ON AN ENTRY PUTS ITS ROW AT THE TOP OF THE REVIEW PANEL, A
/// DRAG GOES ENTRY BY ENTRY AND PAST THE END TO THE LAST; THE PLATE MARKS THE ENTRY A JUMP WENT TO
/// UNTIL THE USER SCROLLS, THE LAST AT THE BOTTOM, ELSE THE ONE WHOSE STRETCH HOLDS THE TOP ROW; THE
/// WHEEL OVER THE LIST AND OVER THE BAR SCROLLS THE PANEL AND KEEPS THE LIST OPEN.**
///
/// FALSIFIER (L28), ALL RUN: drop the jumped rule and the ten-row entry 8 row reddens; drop the
/// bottom rule and the ten-row wheel row reddens; reject the wheel in the list's `scroll-event` and
/// the list wheel row reddens; drop `review-swallow`'s forward and the bar wheel row reddens.
#[test]
fn the_review_jump_list_jumps_the_panel_and_marks_the_current_entry() {
    use i_slint_core::items::PointerEventButton::Left;
    let app = boot();
    jr_panel(&app, 1032., sel_rows(300));
    let bar = jr_open(&app);
    let picks = crate::support::jump_rows(300, 25);
    let pitch = crate::review_rows::SEL_ROW_PITCH;
    let travel = 300. * pitch - app.get_sel_vp_h();
    let at = |r: usize| -(r as f32 * pitch).min(travel);
    // The entries' places before any zoom: the frame the pointer is measured against (a zoom moves
    // what is drawn, never where an entry is taken from).
    let e0 = jr_entries(&app);
    let centre = |i: usize| (e0[i].0 + 12., e0[i].1 + e0[i].3 / 2.);
    assert_eq!(jr_plate(&app), Some(0), "at the top: the first entry");
    let (x, y) = centre(5);
    click(&app, x, y, Left);
    hover(&app, x, y);
    assert!((app.get_sel_vp_y() - at(picks[5])).abs() < 0.5, "entry 5: its row at the top ({} vs {})", app.get_sel_vp_y(), at(picks[5]));
    assert_eq!(jr_plate(&app), Some(5));
    // A drag from entry 5 down the list: each entry it crosses, in order, then past the end.
    let mut pts: Vec<(f32, f32)> = (5..=9).map(centre).collect();
    let (_, card) = jr_list(&app).unwrap();
    pts.push((x, card.1 + card.3 + 40.));
    let mut seen = Vec::new();
    drag_probed(&app, &pts, |i| {
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        seen.push((i, app.get_sel_vp_y()));
    });
    for &(i, vy) in &seen {
        let k = if i < 5 { 5 + i } else { 24 }; // the last point is past the end
        assert!((vy - at(picks[k])).abs() < 0.5, "drag step {i}: entry {k} ({vy} vs {})", at(picks[k]));
    }
    hover(&app, x, y);
    assert_eq!(jr_plate(&app), Some(24), "past the end: the last entry");
    // The wheel over the list scrolls the panel; the plate follows the scroll again.
    let before = app.get_sel_vp_y();
    for _ in 0..8 {
        wheel(&app, x, y, 120.);
    }
    hover(&app, x, y);
    assert!(app.get_sel_vp_y() > before + 100., "the wheel over the list scrolls the panel");
    assert!(jr_list(&app).is_some(), "and the list stays open");
    let top = ((-app.get_sel_vp_y() + 0.5) / pitch).floor() as usize;
    let want = (top as f32 * 24. / 299.).round() as usize;
    assert_eq!(jr_plate(&app), Some(want), "the entry whose stretch holds row {top}");
    // The wheel over the bar too.
    let before = app.get_sel_vp_y();
    wheel(&app, bar.0 + bar.2 / 2., bar.1 + bar.3 / 2., -120.);
    hover(&app, bar.0 + bar.2 / 2., bar.1 + bar.3 / 2.);
    assert!(app.get_sel_vp_y() < before - 1., "the wheel over the bar scrolls the panel");
    for _ in 0..80 {
        wheel(&app, x, y, -120.);
    }
    hover(&app, x, y);
    assert_eq!(jr_plate(&app), Some(24), "the wheel to the end: the last entry, with no jump");
    // Ten rows, every row an entry: row 8 cannot reach the top, yet once jumped to it is current.
    let app = boot();
    jr_panel(&app, 1032., sel_rows(10));
    jr_open(&app);
    let (x, y) = { let e = jr_entries(&app)[8]; (e.0 + 12., e.1 + e.3 / 2.) };
    click(&app, x, y, Left);
    hover(&app, x, y);
    assert!((app.get_sel_vp_y() + (10. * pitch - app.get_sel_vp_h())).abs() < 0.5, "row 8 stops at the bottom");
    assert_eq!(jr_plate(&app), Some(8), "jumped to entry 8: entry 8, not the bottom's last");
    // A wheel is the user's own scroll: at the bottom, the last entry (the top row there is row 6).
    wheel(&app, x, y, -120.);
    hover(&app, x, y);
    assert_eq!(jr_plate(&app), Some(9), "the wheel at the bottom: the last entry");
}

/// 2026-10-29 (Codex review R1, required; the owner's rule: the plate marks the entry a jump went to
/// "until the user scrolls") — **A JUMP STAYS CURRENT ONLY WHILE WHAT IT WAS MADE ON IS UNCHANGED:
/// A NEW TIER (THE WINDOW'S HEIGHT), A NEW ROW COUNT OR OTHER PHOTOS (A FILTER, A NEW FOLDER) OR A
/// RECENTRE LETS GO OF IT FOR GOOD AND THE PLATE FOLLOWS THE SCROLL AGAIN; A THUMBNAIL LANDING AND THE
/// SELECTED CHIP ROW KEEP IT, EVEN ON A ROW THAT CANNOT REACH THE TOP.** Each stale case leaves the
/// remembered entry inside the new list, so a plate that merely exists would not pass. The row-count
/// case changes the rows and the sampled rows in one step, as the tick does, onto a list where the
/// remembered entry's row ends at the bottom too, so it cannot pass by the order the change handlers
/// happen to run in.
///
/// FALSIFIER (L28), ALL RUN: drop the row term from `jr-held` and the new tier row reddens; drop the
/// content key term and the other photos row reddens; drop the recentre's `jr-jumped = -1` and the
/// recentre to the top row reddens; drop the `changed jr-held` handler and the tier-and-back row
/// reddens; hold the jump on the scroll position in place of both terms (the first draft,
/// `abs(viewport-y - jr-at) < 0.5px`) and the row-count row reddens (the Flickable's own clamp lands
/// on the jump's new target first, so the stale entry 7 stays); put that scroll term in place of the
/// row term only and the chip row reddens.
#[test]
fn the_review_jump_marker_lets_go_of_a_jump_when_the_rows_or_the_scroll_change_under_it() {
    use i_slint_core::items::PointerEventButton::Left;
    use slint::Model;
    let pitch = crate::review_rows::SEL_ROW_PITCH;
    // The plate the scroll alone gives: the last at the bottom, else the entry whose stretch holds
    // the top row.
    let by_scroll = |app: &ui::MainWindow, rows: usize, m: usize| -> usize {
        let vp = app.get_sel_vp_y();
        if vp <= app.get_sel_vp_h() - rows as f32 * pitch + 0.5 {
            return m - 1;
        }
        let top = ((-vp + 0.5) / pitch).floor().max(0.) as usize;
        if rows <= m { top.min(m - 1) } else { (top as f32 * (m - 1) as f32 / (rows - 1) as f32).round() as usize }
    };
    // The tick's answers: the content key for the photos the panel holds, and the sampled rows.
    let key = |photos: std::ops::Range<usize>| crate::support::review_rows_key(1, &photos.collect::<Vec<_>>());
    let publish = |app: &ui::MainWindow, rows: usize| {
        let picks = crate::support::jump_rows(rows, app.get_review_jump_n().max(0) as usize);
        app.set_review_jump_rows(slint::ModelRc::new(slint::VecModel::from(picks.iter().map(|&r| r as i32).collect::<Vec<i32>>())));
        crate::review_rows_tests::show_jump_entries(app);
        hover(app, 900., 400.);
    };
    let resize = |app: &ui::MainWindow, h: f32, rows: usize| {
        app.window().set_size(slint::LogicalSize::new(1400., h));
        hover(app, 900., 400.);
        publish(app, rows);
    };
    // Jump to entry i, then leave the list (it closes).
    let jump = |app: &ui::MainWindow, i: usize| {
        jr_open(app);
        let e = jr_entries(app)[i];
        click(app, e.0 + 12., e.1 + e.3 / 2., Left);
        hover(app, e.0 + 12., e.1 + e.3 / 2.);
        assert_eq!(jr_plate(app), Some(i), "jumped to entry {i}");
        sj_rest(app, 900., 400., 200);
    };
    let plate = |app: &ui::MainWindow| {
        jr_open(app);
        let p = jr_plate(app);
        sj_rest(app, 900., 400., 200);
        p
    };
    // A new tier: entry 12 of 25 is row 150, which is in entry 8's stretch of 17.
    let app = boot();
    jr_panel(&app, 1032., sel_rows(300));
    jump(&app, 12);
    resize(&app, 816., 300);
    assert_eq!(app.get_review_jump_n(), 17, "precondition: the 17-entry tier");
    assert_eq!(by_scroll(&app, 300, 17), 8, "precondition: row 150 is at the top");
    assert_eq!(plate(&app), Some(8), "a new tier: the plate follows the scroll");
    // A new row count (a filter), the rows and the sampled rows in one step: entry 7 of 25 is row 87;
    // on ten rows entry 7 is row 7, which ends at the bottom too, where the last entry is current.
    let app = boot();
    jr_panel(&app, 1032., sel_rows(300));
    app.set_review_rows_key(key(0..600));
    jump(&app, 7);
    crate::review_rows_tests::show_whole_list(&app, sel_rows(10));
    app.set_review_rows_key(key(0..20));
    publish(&app, 10);
    assert_eq!(by_scroll(&app, 10, 10), 9, "precondition: ten rows, at the bottom");
    assert_eq!(plate(&app), Some(9), "a new row count: the plate follows the scroll");
    // Other photos, the same count (a filter, or a new folder that does not recentre): the tick
    // rewrites the rows in place, as for a thumbnail, and the sampled rows stay the same.
    let app = boot();
    jr_panel(&app, 1032., sel_rows(10));
    app.set_review_rows_key(key(0..20));
    jump(&app, 8);
    let rows = app.get_sel_rows();
    for r in 0..rows.row_count() {
        let mut d = rows.row_data(r).unwrap();
        d.a.idx += 100;
        d.b.idx += 100;
        rows.set_row_data(r, d);
    }
    app.set_review_rows_key(key(100..120));
    publish(&app, 10);
    assert_eq!(by_scroll(&app, 10, 10), 9, "precondition: at the bottom");
    assert_eq!(plate(&app), Some(9), "other photos: the plate follows the scroll");
    // A recentre (a new folder): to the top, entry 0; on ten rows, to the bottom where the jump to
    // row 8 had put the panel, the bottom's own last entry.
    let app = boot();
    jr_panel(&app, 1032., sel_rows(300));
    jump(&app, 12);
    app.set_sel_scroll_y(0.);
    app.set_sel_scroll_seq(app.get_sel_scroll_seq() + 1);
    hover(&app, 900., 400.);
    assert_eq!(plate(&app), Some(0), "a recentre to the top: the first entry");
    let app = boot();
    jr_panel(&app, 1032., sel_rows(10));
    jump(&app, 8);
    app.set_sel_scroll_y(app.get_sel_vp_y());
    app.set_sel_scroll_seq(app.get_sel_scroll_seq() + 1);
    hover(&app, 900., 400.);
    assert_eq!(plate(&app), Some(9), "a recentre to the bottom: the last entry");
    // Let go of for good: on 40 rows the jump to entry 23 (row 37) stops at the bottom; a 17-entry
    // window lets go of it, and the panel back at the same bottom shows the bottom's last entry.
    let app = boot();
    jr_panel(&app, 1032., sel_rows(40));
    jump(&app, 23);
    assert_eq!(by_scroll(&app, 40, 25), 24, "precondition: row 37 cannot reach the top");
    resize(&app, 816., 40);
    assert_eq!(plate(&app), Some(by_scroll(&app, 40, 17)), "17 entries: the plate follows the scroll");
    resize(&app, 1032., 40);
    assert_eq!(by_scroll(&app, 40, 25), 24, "precondition: back at the bottom");
    assert_eq!(plate(&app), Some(24), "the tier and back: the jump stays let go of");
    // A thumbnail landing rewrites the rows in place (the tick's same-count path, the same photos) and
    // a republish of the same rows changes nothing; selecting a photo shows the Selected chip row and
    // makes the panel shorter. Neither scrolls: the jump to row 8, which cannot reach the top, stays
    // current.
    let app = boot();
    jr_panel(&app, 1032., sel_rows(10));
    app.set_review_rows_key(key(0..20));
    jump(&app, 8);
    let rows = app.get_sel_rows();
    let thumb = slint::Image::from_rgba8(slint::SharedPixelBuffer::new(3, 2));
    for r in 0..rows.row_count() {
        let mut d = rows.row_data(r).unwrap();
        d.a.thumb = thumb.clone();
        d.b.thumb = thumb.clone();
        d.b.rating = 3;
        rows.set_row_data(r, d);
    }
    hover(&app, 900., 400.);
    publish(&app, 10);
    assert_eq!(plate(&app), Some(8), "a thumbnail landing keeps the jump");
    let h = app.get_sel_vp_h();
    app.set_count_selected(1);
    hover(&app, 900., 400.);
    assert!(app.get_sel_vp_h() < h - 20., "precondition: the chip row makes the panel shorter ({} vs {h})", app.get_sel_vp_h());
    assert_eq!(plate(&app), Some(8), "the Selected chip row keeps the jump");
    app.set_count_selected(0);
    hover(&app, 900., 400.);
    assert_eq!(plate(&app), Some(8), "and its going keeps it");
}

/// 2026-10-29 (owner, testing rc.2: "Re-sample after bigger changes"; the fix's own check) — **WITH
/// THE ROWS KEPT FOR A SLIGHTLY DIFFERENT ROW COUNT, THE PLATE AND WHERE LOADING STARTS ARE THE ENTRY
/// WHOSE STRETCH HOLDS THE TOP ROW ON THE SPACING THE ROWS WERE SAMPLED FOR.** Sampled for 608 rows,
/// the panel now has 628: row 582 is entry 23's own row, and the 628-row spacing would call it 22.
///
/// FALSIFIER (L28), ALL RUN: read the current row count instead (`jr-basis` to
/// `root.sel-row-count`) and the entry-23 row reddens.
#[test]
fn the_review_jump_list_marks_the_entry_for_its_kept_rows() {
    let pitch = crate::review_rows::SEL_ROW_PITCH;
    let app = boot();
    jr_panel(&app, 1032., sel_rows(628));
    let mut kept = crate::support::jump_rows(608, 25);
    kept[24] = 627;
    assert_eq!(kept[23], 582, "precondition: entry 23 is row 582");
    app.set_review_jump_rows(slint::ModelRc::new(slint::VecModel::from(kept.iter().map(|&r| r as i32).collect::<Vec<i32>>())));
    crate::review_rows_tests::show_jump_entries(&app);
    app.set_review_jump_basis(608);
    app.set_sel_scroll_y(-582. * pitch);
    app.set_sel_scroll_seq(app.get_sel_scroll_seq() + 1);
    hover(&app, 900., 400.);
    jr_open(&app);
    assert_eq!(jr_plate(&app), Some(23), "row 582 at the top: entry 23");
    assert_eq!(app.get_review_jump_focus(), 23, "and loading starts there");
}

/// 2026-10-29 (owner, testing rc.2 on a 7,000-photo folder with 1,216 photos in Review: "it
/// took >10s for the hover to appear or simply does not trigger at all - it need to appear
/// immediately, even if some thumbnails are not ready yet ... ALSO CAREFULLY CHECK THE LOGIC") — **A JUMP LIST
/// OPENS 200 MS AFTER THE POINTER COMES NEAR ITS BAR AND CLOSES 120 MS AFTER IT LEAVES, WHILE
/// THUMBNAILS LAND IN THE REVIEW ROWS AND THE HAND DRIFTS; A SCROLL BAR THAT DISAPPEARS UNDER THE
/// POINTER DOES NOT LEAVE THE LIST TO OPEN BY ITSELF LATER.** The cause was Slint restarting a
/// delayed animation whenever its binding is marked dirty: every Review-row change reached the
/// latch through the bar's need for the grid's layout, and every pointer move through the reach.
/// The Review rows rest the pointer still on the bar itself, so only the landings could restart the
/// clock (the owner's case); the Settings rows drift the hand.
///
/// FALSIFIER (L28), ALL RUN: let the rest read `near` again (`rest: self.near-v` to `self.near`, in
/// the binding and the delay) and the Review landing row reddens; let the close read `zone` again
/// (`keep-v` to `self.zone || self.held`, in the binding and the delay) and the closing row reddens;
/// drop the `changed jr-bars` clear and the bar-gone row reddens.
#[test]
fn the_jump_lists_open_on_time_while_thumbnails_land_and_the_hand_drifts() {
    use slint::Model;
    let step = std::time::Duration::from_millis(50);
    // REVIEW: the pointer rests still on the bar; every 50 ms a thumbnail lands in a far row (a new
    // picture in row 250 or after, far below the view).
    let app = boot();
    jr_panel(&app, 1032., sel_rows(300));
    let rows = app.get_sel_rows();
    let land = |k: usize| {
        let r = 250 + k % 40;
        let mut d = rows.row_data(r).unwrap();
        d.a.thumb = slint::Image::from_rgba8(slint::SharedPixelBuffer::new(3, 2));
        d.a.valid = k.is_multiple_of(2);
        rows.set_row_data(r, d);
    };
    let (_g, bar) = mvb_review_geom(&app);
    let (x, y) = (bar.0 + bar.2 / 2., bar.1 + bar.3 / 2.);
    let mut opened = None;
    for k in 0..40 {
        land(k);
        hover(&app, x, y);
        if jr_list(&app).is_some() {
            opened = Some(k * 50);
            break;
        }
        i_slint_backend_testing::mock_elapsed_time(step);
    }
    let t = opened.expect("the list opened while thumbnails landed (it never did in 2 s)");
    assert!((200..=250).contains(&t), "opened at {t} ms, 200 ms after the rest began");
    // Leaving while they keep landing: closed 120 ms later, not when they stop.
    let mut closed = None;
    for k in 0..40 {
        land(100 + k);
        hover(&app, 900., 400.);
        if jr_list(&app).is_none() {
            closed = Some(k * 50);
            break;
        }
        i_slint_backend_testing::mock_elapsed_time(step);
    }
    let t = closed.expect("the list closed while thumbnails landed (it never did in 2 s)");
    assert!((100..=200).contains(&t), "closed at {t} ms, 120 ms after the pointer left");
    // The bar goes under the pointer (the rows come to fit), the pointer leaves, the rows come back:
    // nothing near the bar, so the list stays shut.
    let app = boot();
    jr_panel(&app, 1032., sel_rows(300));
    let (_g, bar) = mvb_review_geom(&app);
    hover(&app, bar.0 + bar.2 / 2., bar.1 + bar.3 / 2.);
    crate::review_rows_tests::show_whole_list(&app, sel_rows(2));
    hover(&app, bar.0 + bar.2 / 2., bar.1 + bar.3 / 2.);
    hover(&app, 900., 400.);
    crate::review_rows_tests::show_whole_list(&app, sel_rows(300));
    sj_rest(&app, 900., 400., 500);
    assert!(jr_list(&app).is_none(), "the bar gone and back: the list does not open by itself");
    // SETTINGS: the pointer rests beside the bar with the hand drifting by 1 px every 50 ms.
    let (app, (bx, by, _bw, bh), _panel) = sj_settings();
    let mut opened = None;
    for k in 0..40 {
        hover(&app, bx - 9. + (k % 2) as f32, by + bh / 2.);
        if sj_list(&app).is_some() {
            opened = Some(k * 50);
            break;
        }
        i_slint_backend_testing::mock_elapsed_time(step);
    }
    let t = opened.expect("the Settings list opened while the hand drifted (it never did in 2 s)");
    assert!((200..=250).contains(&t), "Settings opened at {t} ms");
}

/// B1 (Codex review 61): A REVIEW TILE'S CAPTION IS DRAWN AFTER ITS PICTURE BOX. In legacy blur the picture box casts
/// the tile's glow (a chosen tile) or lift shadow (a hovered one), 9 px blurred and 2 px down, so it reaches into the
/// caption's row below the picture (the frame number and the stars, 4 px under it). The caption is drawn over that
/// shadow, as at `39ac9a8f` (before the box was stood on whole real pixels, which took it out of the column and left it
/// drawn AFTER the caption, its shadow over the number and the stars). Slint paints an element's children in the order
/// they stand in the tree, so the order of `imgbox` and the caption's first star in the tree is the paint order. The
/// approved whole-pixel standing stays: the box is where its place in the column (`imgslot`) puts it, to the nearest
/// real pixel, and the caption's row stands 4 px under that place.
///
/// FALSIFIER (run red before the fix): filmstrip.slint, `SelTile`: put the column (`imgslot` and the caption) back
/// before `imgbox`.
#[test]
fn the_review_tile_s_caption_is_drawn_after_its_picture_box_and_its_shadow() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    review_panel(&app, sel_rows_marked(3, false, true));
    // Every element under the panel's scroller once, in the tree's order.
    let mut order: Vec<String> = Vec::new();
    let flick = crate::test_rig::find(&app, "MainWindow::selwrap / ReviewPanel::selflick").into_iter().next().expect("the Review grid's scroller");
    flick.visit_descendants(|e| {
        if let Some(id) = e.id().filter(|i| i == "SelTile::imgbox" || i == "SelTile::st1") { order.push(id.to_string()); }
        std::ops::ControlFlow::<()>::Continue(())
    });
    assert_eq!(order.len(), 12, "six tiles, each with its picture box and its first star: {order:?}");
    for (tile, pair) in order.chunks(2).enumerate() {
        assert_eq!(pair, ["SelTile::imgbox", "SelTile::st1"], "tile {tile}: the picture box (and its shadow) first, the caption over it");
    }
    // The standing is kept: each box at its place in the column to the nearest real pixel (here 100 %: within half a
    // pixel), and the caption's row 4 px under that place, 20 px high.
    let boxes: Vec<_> = E::find_by_element_id(&app, "SelTile::imgbox").collect();
    let slots: Vec<_> = E::find_by_element_id(&app, "SelTile::imgslot").collect();
    let stars: Vec<_> = E::find_by_element_id(&app, "SelTile::st1").collect();
    assert_eq!((boxes.len(), slots.len(), stars.len()), (6, 6, 6));
    for ((b, s), st) in boxes.iter().zip(&slots).zip(&stars) {
        let (bp, sp) = (b.absolute_position(), s.absolute_position());
        assert!(bp.y.fract() == 0.0 && (bp.y - sp.y).abs() <= 0.5 && (bp.x - sp.x).abs() <= 0.5, "the box on a whole pixel at its place: {bp:?} for {sp:?}");
        assert!(b.size().height.fract() == 0.0 && (b.size().height - s.size().height).abs() <= 0.5, "its height whole");
        let (star, row) = (st.absolute_position(), sp.y + s.size().height + 4.0);
        assert!(star.y >= row - 0.01 && star.y + st.size().height <= row + 20.01,
            "the caption's row 4 px under the picture's place, 20 px high, its star inside it: {star:?} ({} high) for a row at {row}", st.size().height);
    }
}

use slint::ComponentHandle;

use crate::test_rig::hover;
use crate::tipgeom_tests::{boot, CmpRig, LandingRig, cmp_rig, frame, landing_photos, landing_tile, without};
use crate::ui;

#[test]
fn camera_consumer_compare_each_half_waits_for_its_own_browsing_frame() {
    use crate::camera_view::{CameraViews, Rendition};
    use crate::tick::FastEntry;
    use std::sync::Arc;

    let app = boot();
    let r = cmp_rig(2);
    let camera = CameraViews::default();
    camera.configure_for_test([Some(0), Some(1)], [720, 720], 2048, true, false, false);
    app.set_compare(true);
    let feed = || crate::comparison::step_compare_feed(
        &app, &camera, r.shots.len(), 9, &r.shots, &r.compare, &r.a_idx, &r.b_idx, &r.detail, &r.fast, &r.det_failed,
        &r.fast_failed, &r.ratings, &r.marks, &r.half_a, &r.half_b, |_, _| Some(1.5),
    );
    let roi = crate::RoiZoom::new();
    let requested = Default::default();
    let (tx, _rx) = std::sync::mpsc::channel();
    let rot = crate::RotState::new(false);
    let badge = || {
        crate::comparison::step_compare_zoom(
            &app, r.shots.len(), 9, &r.shots, &r.compare, &r.a_idx, &r.b_idx, &r.half_a,
            &r.half_b, &roi, &requested, &tx, &rot, 8192, &r.detail, &r.det_failed,
        );
        (app.get_cmp_detail_live(), app.get_cmp_detail_pending(), app.get_cmp_detail_failed())
    };
    let picture = |w, h, rendition| {
        let (img, _, _) = frame(w, h);
        FastEntry { img, w, h, blur: Arc::from([0; 4]), bw: 1, bh: 1, dim: 2048, turns: 0, rendition }
    };
    let stored_kind = Rendition::Camera { source: (6000, 4000) };
    r.fast.borrow_mut().insert(0, picture(360, 240, stored_kind));
    r.fast.borrow_mut().insert(1, picture(450, 300, stored_kind));
    feed();
    assert_eq!((app.get_photo_a().size().width, app.get_photo_b().size().width), (360, 450));
    assert!(app.get_cmp_loading_a() && app.get_cmp_loading_b(), "both stored pictures are stopgaps");

    r.detail.borrow_mut().insert(1, frame(900, 600));
    feed();
    assert_eq!((app.get_photo_a().size().width, app.get_photo_b().size().width), (360, 900));
    assert!(app.get_cmp_loading_a() && !app.get_cmp_loading_b(), "only the right half sharpened");

    r.fast.borrow_mut().insert(0, picture(360, 240, Rendition::Main));
    feed();
    assert!(!app.get_cmp_loading_a() && !app.get_cmp_loading_b(), "same-sized browsing pixels finish the left half");

    r.fast.borrow_mut().insert(0, picture(360, 240, stored_kind));
    for ultrafast in [false, true] {
        r.detail.borrow_mut().clear();
        let fit = if ultrafast { [720, 720] } else { [360, 450] };
        camera.configure_for_test([Some(0), Some(1)], fit, 2048, true, ultrafast, false);
        feed();
        assert_eq!((app.get_photo_a().size().width, app.get_photo_b().size().width), (360, 450));
        assert!(!app.get_cmp_loading_a() && !app.get_cmp_loading_b());
        app.set_cmp_focus(0);
        assert_eq!(badge(), (false, true, false));
        r.det_failed.borrow_mut().insert(0);
        feed();
        assert_eq!(badge(), (false, false, true));
        assert!(!app.get_cmp_loading_a());
        r.det_failed.borrow_mut().remove(&0);
        r.detail.borrow_mut().insert(0, frame(720, 480));
        feed();
        assert_eq!((app.get_photo_a().size().width, app.get_photo_b().size().width), (720, 450));
        assert_eq!(badge(), (true, false, false));
        app.set_cmp_focus(1);
        assert_eq!(badge(), (false, true, false));
        r.detail.borrow_mut().insert(1, frame(900, 600));
        feed();
        assert_eq!((app.get_photo_a().size().width, app.get_photo_b().size().width), (720, 900));
        assert!(r.half_a.get().detail && r.half_b.get().detail);
        assert_eq!(badge(), (true, false, false));
    }
}

/// Decision 7, "Keep", "Both": Compare stays on a Move rejected, whichever side of the pair the photos
/// left from, and the pair keeps its pins and its tiles. Stars go to the photo the half shows, because
/// the indexes followed. Named, and repeated (L52, L53). A photo of the pair leaving (R5): its half takes
/// the next that stayed, and with fewer than two left Compare closes.
///
/// FALSIFIER (L28): in `KeptView::restore`, drop the `compare.set(true)`: Compare closes. Follow nothing in
/// `support::halves_after` (`Some((a, b))`): stars go to the wrong photo after ACE leaves. Read a half that
/// left as closing: the last rows.
#[test]
fn view_move_keeps_compare_on_the_same_two_photos() {
    use crate::comparison::{compare_cull_target, step_compare_retarget};
    let app = boot();
    let mut list = landing_photos(&["ACE", "ANT", "BEE", "CAT", "DOG", "ELK", "FOX"]);
    let rig = LandingRig::new(1);
    let nav_kind = std::cell::Cell::new(crate::comparison::NavKind::Absolute);
    let idx = |list: &[crate::Shot], name: &str| list.iter().position(|s| s.name == name).unwrap();
    rig.view.compare.set(true);
    app.set_compare(true);
    rig.halves.0.set(1);
    rig.halves.1.set(2);
    app.set_cmp_focus(0);
    app.set_pin_b(true);
    app.set_zoom(2.5);
    app.set_pan_x(12.0);
    app.set_pan_y(-8.0);
    for moved in [&["CAT"][..], &["ACE"], &["DOG", "ELK"]] {
        let new = without(&list, moved);
        let start = crate::support::land_by_photo(&list, *rig.current.borrow(), &new, &[]);
        let tiles = [landing_tile(idx(&list, "ANT")), landing_tile(idx(&list, "BEE")), landing_tile(idx(&list, moved[0]))];
        rig.land(&app, &list, &new, start, &tiles);
        assert!(rig.view.compare.get() && app.get_compare(), "{moved:?}: Compare stays");
        assert_eq!((app.get_zoom(), app.get_pan_x(), app.get_pan_y()), (2.5, 12.0, -8.0), "{moved:?}: the zoom and the spot");
        assert!(app.get_pin_b(), "{moved:?}: the pin");
        assert_eq!(new[rig.halves.0.get()].name, "ANT", "{moved:?}");
        assert_eq!(new[rig.halves.1.get()].name, "BEE", "{moved:?}");
        // The tick's first steps leave the pair alone, and a star goes to the photo the half shows.
        assert!(!step_compare_retarget(&app, &rig.current, &rig.view.compare, &rig.halves.0, &rig.halves.1, &nav_kind, new.len()));
        assert_eq!((new[rig.halves.0.get()].name.as_str(), new[rig.halves.1.get()].name.as_str()), ("ANT", "BEE"), "{moved:?}");
        for (focus, photo) in [(0, "ANT"), (1, "BEE")] {
            assert_eq!(new[compare_cull_target(focus, rig.halves.0.get(), rig.halves.1.get())].name, photo, "{moved:?}: a star");
        }
        let held: Vec<&str> = rig.roi.kept_tiles.borrow().iter().map(|t| crate::identity::live_position(t.id)).map(|at| if at == Some(idx(&new, "ANT")) { "ANT" } else if at == Some(idx(&new, "BEE")) { "BEE" } else { "other" }).collect();
        assert_eq!(held, ["ANT", "BEE"], "{moved:?}: the pair's tiles follow them, and the moved photo's go");
        rig.bookkeeping(&app, &new);
        list = new;
    }
    // BEE itself moved: its half takes the next that stayed, at the same zoom and spot, with its pin.
    let new = without(&list, &["BEE"]);
    let start = crate::support::land_by_photo(&list, *rig.current.borrow(), &new, &[]);
    rig.land(&app, &list, &new, start, &[]);
    assert!(rig.view.compare.get() && app.get_compare(), "BEE left, and FOX takes its half");
    assert_eq!((new[rig.halves.0.get()].name.as_str(), new[rig.halves.1.get()].name.as_str()), ("ANT", "FOX"));
    assert_eq!((app.get_zoom(), app.get_pan_x(), app.get_pan_y()), (2.5, 12.0, -8.0));
    assert!(app.get_pin_b());
    assert!(!step_compare_retarget(&app, &rig.current, &rig.view.compare, &rig.halves.0, &rig.halves.1, &nav_kind, new.len()));
    assert_eq!((new[rig.halves.0.get()].name.as_str(), new[rig.halves.1.get()].name.as_str()), ("ANT", "FOX"), "the tick's first steps leave them");
    // And FOX: one photo left. Compare closes on it, and the view returns to fit.
    let list = new;
    let new = without(&list, &["FOX"]);
    let start = crate::support::land_by_photo(&list, *rig.current.borrow(), &new, &[]);
    rig.land(&app, &list, &new, start, &[]);
    assert!(!rig.view.compare.get() && !app.get_compare(), "one photo left");
    assert_eq!(new[*rig.current.borrow()].name, "ANT");
    assert_eq!(app.get_zoom(), 1.0);
}

/// R5 (owner chose B), and R6's refusal the way X asks: Del on the active half, three times, on the real
/// window. Its photo leaves the real take-out's list, the half takes the next photo, the zoom, spot, focus
/// and pins stay, and the tick's first steps leave the pair alone. Until the half shows what it names, a
/// second Del is refused, and when it does the labels name that photo. With both halves pinned too, whose
/// pins refuse a navigation: this isn't one.
///
/// FALSIFIER (L28): in `settle_by_photo`, land by the anchor alone: `current` isn't the focused half, so
/// `step_compare_retarget` moves or refuses. In `KeptView::restore`, don't set the halves: the labels stay on
/// the photo that left. Have `compare_cull_blocked` ignore the generation: the gate passes before the half is
/// shown.
#[test]
fn del_in_compare_keeps_zoom_spot_focus_and_pins_three_times() {
    use crate::comparison::{compare_cull_blocked, compare_cull_target, step_compare_feed, step_compare_retarget};
    let app = boot();
    for (focus, pins, names) in [
        (0, (true, false), [("ANT", "CAT"), ("CAT", "DOG"), ("DOG", "EEL")]),
        (1, (true, false), [("BEE", "CAT"), ("CAT", "DOG"), ("DOG", "EEL")]),
        (0, (true, true), [("ANT", "CAT"), ("CAT", "DOG"), ("DOG", "EEL")]),
    ] {
        let case = format!("focus {focus}, pins {pins:?}");
        let mut list = landing_photos(&["ANT", "BEE", "CAT", "DOG", "EEL", "FOX"]);
        let rig = LandingRig::new(focus as usize);
        let nav_kind = std::cell::Cell::new(crate::comparison::NavKind::Absolute);
        let caches = cmp_rig(list.len());
        rig.view.compare.set(true);
        app.set_compare(true);
        rig.halves.0.set(0);
        rig.halves.1.set(1);
        app.set_cmp_focus(focus);
        app.set_pin_a(pins.0);
        app.set_pin_b(pins.1);
        app.set_zoom(2.5);
        app.set_pan_x(12.0);
        app.set_pan_y(-8.0);
        app.set_cmp_pan_fx(0.25);
        app.set_cmp_pan_fy(-0.125);
        let feed = |list: &[crate::Shot]| step_compare_feed(
            &app, &crate::camera_view::CameraViews::default(), list.len(), rig.folder_gen.get(), list, &rig.view.compare, &rig.halves.0, &rig.halves.1, &caches.detail, &caches.fast,
            &caches.det_failed, &caches.fast_failed, &caches.ratings, &caches.marks, &caches.half_a, &caches.half_b, |_, _| None);
        let refused = || compare_cull_blocked(app.get_cmp_focus(), rig.halves.0.get(), rig.halves.1.get(), caches.half_a.get(), caches.half_b.get(), rig.folder_gen.get());
        let kept_half = if focus == 0 { "BEE" } else { "ANT" };
        for i in 0..list.len() {
            caches.detail.borrow_mut().insert(i, frame(400, 300));
        }
        feed(&list);
        for (gone, next) in names {
            assert!(!refused(), "{case}: {gone} is showing, so Del goes");
            let target = compare_cull_target(app.get_cmp_focus(), rig.halves.0.get(), rig.halves.1.get());
            assert_eq!(list[target].name, gone, "{case}: the active half");
            let mut done = crate::support::take_out_scan(&list, &[(target, list[target].clone())], std::path::PathBuf::from("folder"), None, crate::FolderAttrs::default(), true, None,
                crate::support::AppliedScan { sort: (crate::SortMethod::Name, false), review_load: crate::support::ReviewLoad::Loaded });
            let landing = crate::photo_open::settle_by_photo(&mut done, &list, *rig.current.borrow(), 0, rig.pair(&app));
            rig.land_settled(&app, &list, &done.shots, done.start, landing, &[]);
            let new = done.shots;
            assert!(rig.view.compare.get() && app.get_compare(), "{case}, {gone}: Compare stays");
            assert_eq!((app.get_zoom(), app.get_pan_x(), app.get_pan_y()), (2.5, 12.0, -8.0), "{case}, {gone}: the zoom and the spot");
            assert_eq!((app.get_cmp_pan_fx(), app.get_cmp_pan_fy()), (0.25, -0.125), "{case}, {gone}: Compare's own spot");
            assert_eq!((app.get_cmp_focus(), app.get_pin_a(), app.get_pin_b()), (focus, pins.0, pins.1), "{case}, {gone}: the focus and the pins");
            // The tick's first step: this was no navigation, so nothing moves and nothing is refused.
            assert!(!step_compare_retarget(&app, &rig.current, &rig.view.compare, &rig.halves.0, &rig.halves.1, &nav_kind, new.len()), "{case}, {gone}: no refusal");
            let shown = |i: usize| new[i].name.as_str();
            let (now_active, now_other) = if focus == 0 { (rig.halves.0.get(), rig.halves.1.get()) } else { (rig.halves.1.get(), rig.halves.0.get()) };
            assert_eq!((shown(now_active), shown(now_other)), (next, kept_half), "{case}: {gone} goes, {next} takes its half");
            assert_eq!(shown(*rig.current.borrow()), next, "{case}: `current` mirrors the active half");
            // Nothing of it to show yet: a second Del is refused, by the half, not by any list.
            assert!(refused(), "{case}, {next}: the landing's new generation means it isn't shown yet");
            caches.detail.borrow_mut().clear();
            caches.detail.borrow_mut().insert(now_other, frame(400, 300));
            feed(&new);
            assert!(refused(), "{case}, {next}: no frame, so a second Del is refused");
            assert!(if focus == 0 { app.get_cmp_loading_a() } else { app.get_cmp_loading_b() }, "{case}, {next}: and the half says it's loading");
            // Its frame arrives.
            for i in 0..new.len() {
                caches.detail.borrow_mut().insert(i, frame(400, 300));
            }
            feed(&new);
            assert!(!refused(), "{case}, {next}: now it can go");
            let (label_a, label_b) = (app.get_name_a().to_string(), app.get_name_b().to_string());
            assert_eq!(if focus == 0 { label_a } else { label_b }, next, "{case}: the half's label names it");
            rig.bookkeeping(&app, &new);
            list = new;
        }
    }
}

/// v0.8.126 (audit N30+N31, R1, R2) — WHAT `step_compare_feed` ACTUALLY WRITES.
///
/// The v0.8.125 row named `a_compare_half_never_wears_another_shots_name` asserted nothing about a
/// name: its body was six calls on an enum, and production writes the label block OUTSIDE the
/// presentation match, so the invariant in the title was covered by no assertion at all. It is
/// covered here, where the step runs: after a miss the PIXELS are gone, the loading flag is up, and
/// the name is the NEW shot's — the pill and the mute are the only things describing the empty box.
///
/// FALSIFIER (L28): invert `let a_load = !half_ready(a_act)` and the ready half claims to be
/// loading while the waiting one claims to be live — the exact shape C1's doc says the fix must not
/// take. Delete the `Clear` arm's `set_photo_a(Image::default())` and the stale texture survives
/// under the new name, which is O1 verbatim. Drop the generation from the record's stamp and the
/// folder-boundary row passes another scan's pixels off as this one's.
#[test]
fn a_cleared_compare_half_shows_no_pixels_and_says_so() {
    let app = boot();
    let r = cmp_rig(50);
    app.set_compare(true);
    app.set_cmp_focus(0);
    r.ratings.borrow_mut()[40] = 4;
    r.marks.borrow_mut()[47] = 1; // MARK_FLAG on the shot B is ABOUT to move to

    // (1) both halves have their own frame → present, ready, labels believable.
    r.a_idx.set(40);
    r.b_idx.set(41);
    r.detail.borrow_mut().insert(40, frame(400, 300));
    r.detail.borrow_mut().insert(41, frame(300, 400));
    crate::comparison::step_compare_feed(
        &app, &crate::camera_view::CameraViews::default(), r.shots.len(), 9, &r.shots, &r.compare, &r.a_idx, &r.b_idx, &r.detail, &r.fast, &r.det_failed, &r.fast_failed,
        &r.ratings, &r.marks, &r.half_a, &r.half_b, |_, _| None,
    );
    assert!(!app.get_cmp_loading_a() && !app.get_cmp_loading_b());
    assert_eq!(app.get_name_a().to_string(), "IMG_0040");
    assert_eq!(app.get_rating_a(), 4);
    assert!(app.get_photo_a().size().width > 0, "a landed frame is on screen");
    assert_eq!(r.half_a.get().idx, 40);
    assert_eq!(r.half_a.get().gen, 9, "the record is stamped with THIS folder's generation");
    let held_aspect = app.get_cmp_aspect_b();

    // (2) THE MISS. B retargets to 47 with no frame in hand. Pixels cleared, flag up, the NEW
    //     name published — and the ASPECT deliberately held so the split does not lurch.
    r.b_idx.set(47);
    crate::comparison::step_compare_feed(
        &app, &crate::camera_view::CameraViews::default(), r.shots.len(), 9, &r.shots, &r.compare, &r.a_idx, &r.b_idx, &r.detail, &r.fast, &r.det_failed, &r.fast_failed,
        &r.ratings, &r.marks, &r.half_a, &r.half_b, |_, _| None,
    );
    assert!(app.get_cmp_loading_b(), "the waiting half says it is waiting");
    assert!(!app.get_cmp_loading_a(), "…and the READY half stays clean — the comparison survives");
    assert_eq!(app.get_photo_b().size().width, 0, "THE INVARIANT: no pixels under the new name");
    assert_eq!(app.get_name_b().to_string(), "IMG_0047");
    assert!(app.get_flagged_b(), "the labels describe 47, which is why the pixels may not be 40's");
    assert_eq!(app.get_cmp_aspect_b(), held_aspect, "the empty box keeps its shape");
    assert_eq!(r.half_b.get().idx, -1);

    // (3) v0.8.126 (R2 / audit N1+N14) THE FOLDER BOUNDARY. Land B's frame, then bump the
    //     generation with the SAME index still wanted: the record is another scan's, so the half
    //     must clear rather than hold the previous folder's photograph under this folder's labels.
    r.detail.borrow_mut().insert(47, frame(400, 300));
    crate::comparison::step_compare_feed(
        &app, &crate::camera_view::CameraViews::default(), r.shots.len(), 9, &r.shots, &r.compare, &r.a_idx, &r.b_idx, &r.detail, &r.fast, &r.det_failed, &r.fast_failed,
        &r.ratings, &r.marks, &r.half_a, &r.half_b, |_, _| None,
    );
    assert!(!app.get_cmp_loading_b());
    assert_eq!(r.half_b.get().gen, 9);
    r.detail.borrow_mut().clear(); // the swap empties every cache
    crate::comparison::step_compare_feed(
        &app, &crate::camera_view::CameraViews::default(), r.shots.len(), 10, &r.shots, &r.compare, &r.a_idx, &r.b_idx, &r.detail, &r.fast, &r.det_failed, &r.fast_failed,
        &r.ratings, &r.marks, &r.half_a, &r.half_b, |_, _| None,
    );
    assert!(app.get_cmp_loading_b(), "another folder's #47 is not this folder's #47");
    assert_eq!(app.get_photo_b().size().width, 0);
}

/// v1.0.0-rc (FIX 2026-09-07, round X2 / F3) — **A COMPARE HALF WHOSE ONLY PRODUCER HAS FAILED
/// DOES NOT SAY "Loading…".**
///
/// R4, red-first. `cmp_loading_b` was `!half_ready(b_act)` — "is a frame PRESENT", never "is one
/// COMING". A far half whose full-res latched in `detail.failed` is skipped by the detail tier's
/// `find` for ever, and it sits outside the fast tier's own `lo..=hi` want set around `c` (that
/// tier's `displayed()` is an exemption from the hold, never an addition — the tree's own words in
/// `step_upload_drain`). So nothing is in flight, nothing ever will be, and the pill said
/// "Loading…" for the life of the compare: bound ∞. Round 30's rule for loading words is that a
/// word which can be true while nothing is in flight is a lie; round 31's H9 is that a failed
/// decode shows what it has and says nothing.
///
/// FALSIFIER (L28), BOTH RUN: pass `false` for the failure term at half B's flag and leg (1)
/// reddens at `THE FIX: a half with no producer left shows what it has and says nothing`; do the
/// same at half A's and leg (2) reddens at `half A reads the same latches half B reads`. (Dropping
/// the term from `comparison::half_says_loading` itself reddens both, and the pure row beside it.)
#[test]
fn a_failed_compare_half_does_not_say_loading() {
    let app = boot();
    let r = cmp_rig(500);
    app.set_compare(true);
    app.set_cmp_focus(0);
    // (1) HALF B, FAR AND FAILED. A is pinned with its own frame; B was browsed 400 shots away and
    //     its full-res decode Err'd once.
    r.a_idx.set(3);
    r.b_idx.set(400);
    r.detail.borrow_mut().insert(3, frame(400, 300));
    r.det_failed.borrow_mut().insert(400);
    crate::comparison::step_compare_feed(
        &app, &crate::camera_view::CameraViews::default(), r.shots.len(), 9, &r.shots, &r.compare, &r.a_idx, &r.b_idx, &r.detail, &r.fast, &r.det_failed, &r.fast_failed,
        &r.ratings, &r.marks, &r.half_a, &r.half_b, |_, _| None,
    );
    assert!(
        !app.get_cmp_loading_b(),
        "THE FIX: a half with no producer left shows what it has and says nothing"
    );
    assert!(!app.get_cmp_loading_a(), "…and the ready half is untouched");

    // (2) THE TWIN, HALF A — the same reading, through the FAST tier's own latch.
    let r2 = cmp_rig(500);
    r2.a_idx.set(410);
    r2.b_idx.set(3);
    r2.detail.borrow_mut().insert(3, frame(400, 300));
    // THE FAST tier's latch alone this time — `(gen, idx)`-keyed, and the generation matters.
    r2.fast_failed.lock().expect("uncontended").insert((9, 410));
    crate::comparison::step_compare_feed(
        &app, &crate::camera_view::CameraViews::default(), r2.shots.len(), 9, &r2.shots, &r2.compare, &r2.a_idx, &r2.b_idx, &r2.detail, &r2.fast, &r2.det_failed, &r2.fast_failed,
        &r2.ratings, &r2.marks, &r2.half_a, &r2.half_b, |_, _| None,
    );
    assert!(!app.get_cmp_loading_a(), "half A reads the same latches half B reads");
    assert!(!app.get_cmp_loading_b(), "…and the half with a frame never claimed to be loading");

    // (2b) …AND THE GENERATION MATTERS: the same latch keyed to a folder this is not (gen 8 against
    // the call's gen 9) is nobody's failure here, so half A is genuinely waiting and still says so.
    // Narrow verifier 09-08, Y1: leg (2) had set BOTH latches, so `failed_for`'s short-circuit never
    // reached the fast term and the `(gen, idx)` key was pinned by nothing (the whole bin stayed green
    // with the term deleted); the `det_failed` line is gone from (2) and this leg pins the key.
    let r2b = cmp_rig(500);
    r2b.a_idx.set(410);
    r2b.b_idx.set(3);
    r2b.detail.borrow_mut().insert(3, frame(400, 300));
    r2b.fast_failed.lock().expect("uncontended").insert((8, 410));
    crate::comparison::step_compare_feed(
        &app, &crate::camera_view::CameraViews::default(), r2b.shots.len(), 9, &r2b.shots, &r2b.compare, &r2b.a_idx, &r2b.b_idx, &r2b.detail, &r2b.fast, &r2b.det_failed, &r2b.fast_failed,
        &r2b.ratings, &r2b.marks, &r2b.half_a, &r2b.half_b, |_, _| None,
    );
    assert!(app.get_cmp_loading_a(), "a stale generation's failure is not this folder's — half A is still waiting");

    // (3) …AND A HALF THAT IS GENUINELY WAITING STILL SAYS SO. Nothing has failed for 401.
    let r3 = cmp_rig(500);
    r3.a_idx.set(3);
    r3.b_idx.set(401);
    r3.detail.borrow_mut().insert(3, frame(400, 300));
    crate::comparison::step_compare_feed(
        &app, &crate::camera_view::CameraViews::default(), r3.shots.len(), 9, &r3.shots, &r3.compare, &r3.a_idx, &r3.b_idx, &r3.detail, &r3.fast, &r3.det_failed, &r3.fast_failed,
        &r3.ratings, &r3.marks, &r3.half_a, &r3.half_b, |_, _| None,
    );
    assert!(app.get_cmp_loading_b(), "a half the tiers will still serve keeps its word");
}

/// v0.8.126 (R1 / audit N12 [RED]) — THE PRODUCTION WIRING OF THE CULL IDENTITY.
///
/// The pure table in `navigation::tests::compare_semantics_tests` cannot see this, and a pure-fn-only test would
/// have recreated exactly the false coverage v0.8.125 shipped: its C1 row exercised `half_ready`,
/// which the gate does not call, and asserted "the cull gate must refuse here" about an expression
/// production re-derives itself. So this row drives the REAL feed, reads the REAL records it wrote,
/// and resolves the target through the SAME helper the mutators use — with `current` deliberately
/// parked somewhere else, which is the whole finding.
///
/// FALSIFIER (L28): make `compare_cull_target` return `*current` in compare (the v0.8.125
/// behaviour) and the last two asserts fail — the rating would land on shot 121 while the gate had
/// certified shot 120. Drop the gen term from `compare_cull_blocked` and the swap row passes.
#[test]
fn the_compare_cull_target_is_the_focused_half_not_current() {
    let app = boot();
    let r = cmp_rig(200);
    app.set_compare(true);
    app.set_cmp_focus(1); // B is the judgement target — the accent-bordered half
    r.a_idx.set(100);
    r.b_idx.set(120);
    r.detail.borrow_mut().insert(100, frame(400, 300));
    r.detail.borrow_mut().insert(120, frame(400, 300));
    crate::comparison::step_compare_feed(
        &app, &crate::camera_view::CameraViews::default(), r.shots.len(), 5, &r.shots, &r.compare, &r.a_idx, &r.b_idx, &r.detail, &r.fast, &r.det_failed, &r.fast_failed,
        &r.ratings, &r.marks, &r.half_a, &r.half_b, |_, _| None,
    );

    // THE N12 STATE: a held arrow has run `current` on past the half it is feeding. v0.8.125's
    // gate asked half B (landed → pass) and its mutators wrote `*current` (121) — a shot displayed
    // in neither half and named in neither pin label, with the round's own gate certifying it.
    let current = std::cell::RefCell::new(121usize);
    assert!(
        !crate::comparison::compare_cull_blocked(
            app.get_cmp_focus(), r.a_idx.get(), r.b_idx.get(), r.half_a.get(), r.half_b.get(), 5,
        ),
        "half B really is showing its own shot, so the key is allowed"
    );
    assert_eq!(
        crate::comparison::compare_cull_target(app.get_cmp_focus(), r.a_idx.get(), r.b_idx.get()),
        120,
        "…and it edits THAT shot — the one under the accent border"
    );
    assert_ne!(*current.borrow(), 120, "the fixture really is the divergent state");

    // …and the chrome the toggle keys compute their NEW state from follows the same half (R1).
    r.ratings.borrow_mut()[120] = 3;
    r.marks.borrow_mut()[120] = 1;
    crate::comparison::step_compare_feed(
        &app, &crate::camera_view::CameraViews::default(), r.shots.len(), 5, &r.shots, &r.compare, &r.a_idx, &r.b_idx, &r.detail, &r.fast, &r.det_failed, &r.fast_failed,
        &r.ratings, &r.marks, &r.half_a, &r.half_b, |_, _| None,
    );
    assert_eq!(app.get_rating(), 3, "the header stars read the FOCUSED half");
    assert!(app.get_flagged(), "…and so does `set-flag(!root.flagged)`'s input");

    // the gate refuses the moment that half stops showing its own shot.
    r.b_idx.set(121);
    crate::comparison::step_compare_feed(
        &app, &crate::camera_view::CameraViews::default(), r.shots.len(), 5, &r.shots, &r.compare, &r.a_idx, &r.b_idx, &r.detail, &r.fast, &r.det_failed, &r.fast_failed,
        &r.ratings, &r.marks, &r.half_a, &r.half_b, |_, _| None,
    );
    assert!(crate::comparison::compare_cull_blocked(
        app.get_cmp_focus(), r.a_idx.get(), r.b_idx.get(), r.half_a.get(), r.half_b.get(), 5,
    ));
    // …and across a folder generation, with every index unchanged.
    r.b_idx.set(120);
    assert!(crate::comparison::compare_cull_blocked(
        app.get_cmp_focus(), r.a_idx.get(), r.b_idx.get(), r.half_a.get(), r.half_b.get(), 6,
    ));
}

/// v0.8.126 (R3+R7, audit N2+N23+N10) — WHAT `step_compare_zoom` PUBLISHES.
///
/// `valid` had only the `src_w.is_some()` disjunct while the fit box comes from `cmp-aspect-*`, a
/// property C1 deliberately holds STALE so the split does not lurch. So during the loading window
/// the badge asserted a percentage computed from the previous shot's box against the new shot's
/// source width — a ~40 % overstatement on an orientation flip, on the surface built for the focus
/// check, over a half showing nothing at all.
///
/// FALSIFIER (L28): drop the identity term from `valid` and row (2) publishes a number for a half
/// whose pixels are gone. Drop the clamp and row (3) reads six digits, which no fixed-width chip
/// can hold. Revert `known` to `src_w.is_some()` alone and row (4) dims the badge on an ordinary
/// JPEG pair before the probe lands — the state O33 refused to create.
#[test]
fn the_compare_zoom_readout_claims_nothing_while_a_half_is_loading() {
    let app = boot();
    let r = cmp_rig(50);
    app.set_compare(true);
    app.set_cmp_focus(0);
    app.set_zoom(1.0);
    hover(&app, 600.0, 300.0); // run the layout so `stage-w`/`stage-h` (out properties) are real
    assert!(app.get_stage_w() > 100.0 && app.get_stage_h() > 100.0, "the stage has a size");
    let roi = crate::RoiZoom::new();
    let dims_req: std::cell::RefCell<std::collections::HashSet<usize>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
    let (tx, _rx) = std::sync::mpsc::channel::<(usize, u64)>();
    let rot = crate::support::RotState::new(false);
    let dfail: std::cell::RefCell<std::collections::HashSet<usize>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
    let zoom = |gen: u64| {
        crate::comparison::step_compare_zoom(
            &app, r.shots.len(), gen, &r.shots, &r.compare, &r.a_idx, &r.b_idx, &r.half_a,
            &r.half_b, &roi, &dims_req, &tx, &rot, 8192, &r.detail, &dfail,
        );
    };

    // (1) A is showing its own 3:2 frame and the header probe has landed: a real percentage.
    r.a_idx.set(10);
    r.detail.borrow_mut().insert(10, frame(3000, 2000));
    crate::comparison::step_compare_feed(
        &app, &crate::camera_view::CameraViews::default(), r.shots.len(), 1, &r.shots, &r.compare, &r.a_idx, &r.b_idx, &r.detail, &r.fast, &r.det_failed, &r.fast_failed,
        &r.ratings, &r.marks, &r.half_a, &r.half_b, |_, _| None,
    );
    roi.src.borrow_mut().insert(10, (3000, 2000));
    zoom(1);
    assert!(app.get_cmp_zoom_pct_valid(), "its own frame + a landed probe = a real percentage");
    assert!(app.get_cmp_zoom_pct() > 0 && app.get_cmp_zoom_pct() < 100, "fit is below 1:1 here");

    // (2) THE BUG'S STATE: A retargets to a PORTRAIT shot whose probe is already memoised, but no
    //     frame has landed. The aspect is still the landscape one by design, so any percentage
    //     computed now describes the previous photograph's box.
    r.a_idx.set(11);
    r.detail.borrow_mut().remove(&10);
    crate::comparison::step_compare_feed(
        &app, &crate::camera_view::CameraViews::default(), r.shots.len(), 1, &r.shots, &r.compare, &r.a_idx, &r.b_idx, &r.detail, &r.fast, &r.det_failed, &r.fast_failed,
        &r.ratings, &r.marks, &r.half_a, &r.half_b, |_, _| None,
    );
    roi.src.borrow_mut().insert(11, (2000, 3000));
    zoom(1);
    assert!(app.get_cmp_loading_a(), "the half really is in the loading window");
    assert!(
        !app.get_cmp_zoom_pct_valid(),
        "claim NOTHING while the box on screen belongs to another photograph"
    );

    // (3) v0.8.126 (R7): the printed number is BOUNDED. A tiny source at deep zoom is genuinely
    //     five and six digits; the chip is a fixed width flanked by two filename labels.
    r.detail.borrow_mut().insert(11, frame(24, 36));
    crate::comparison::step_compare_feed(
        &app, &crate::camera_view::CameraViews::default(), r.shots.len(), 1, &r.shots, &r.compare, &r.a_idx, &r.b_idx, &r.detail, &r.fast, &r.det_failed, &r.fast_failed,
        &r.ratings, &r.marks, &r.half_a, &r.half_b, |_, _| None,
    );
    roi.src.borrow_mut().insert(11, (24, 36));
    app.set_zoom(12.0);
    zoom(1);
    assert!(app.get_cmp_zoom_pct_valid());
    // the fixture really is in the overflow regime — the same arithmetic the step runs, unclamped.
    let hw = ((app.get_stage_w() - 2.0) / 2.0).max(1.0);
    let sh = app.get_stage_h().max(1.0);
    let asp = app.get_cmp_aspect_a();
    let bw = if (hw / sh) < asp { hw } else { sh * asp };
    let raw = (bw * 12.0 * app.window().scale_factor() / 24.0 * 100.0).round() as i32;
    assert!(raw > crate::comparison::ZOOM_PCT_DISPLAY_MAX, "unclamped this reads {raw} %");
    assert_eq!(
        app.get_cmp_zoom_pct(),
        crate::comparison::ZOOM_PCT_DISPLAY_MAX,
        "the display is bounded; the zoom factor itself is untouched"
    );
    assert!((app.get_zoom() - 12.0).abs() < 0.001, "the arithmetic underneath stays honest");

    // (4) v0.8.126 (audit N5): a shot with a finished file is KNOWABLE even before the probe
    //     lands, because the 1:1 handler reads its header synchronously. Dimming there said "this
    //     cannot act here" about a control that can.
    roi.src.borrow_mut().clear();
    zoom(1);
    assert!(app.get_cmp_one_to_one_known(), "an ordinary JPEG pair is never dimmed");

    // (5) v0.8.126 (audit N6/N37): the per-half latched failure reaches the badge at last.
    assert!(!app.get_cmp_detail_failed());
    dfail.borrow_mut().insert(11);
    r.detail.borrow_mut().remove(&11);
    zoom(1);
    assert!(app.get_cmp_detail_failed(), "a decode that has given up is publishable here now");
}

/// A RAW preview can be zoomed to 100% of the photograph once its developed
/// dimensions arrive. Only a full-size picture earns the full-resolution claim.
#[test]
fn a_raw_only_compare_half_shows_its_true_zoom_ratio() {
    let app = boot();
    let mut r = cmp_rig(50);
    r.shots[12] = falcon_decode::Shot {
        has_raw: true,
        has_jpg: false,
        raw: Some(std::path::PathBuf::from("C:/f/b.CR3")),
        jpg: None,
        ..r.shots[12].clone()
    };
    app.set_compare(true);
    app.set_cmp_focus(0);
    hover(&app, 600.0, 300.0); // run the layout so `stage-w`/`stage-h` (out properties) are real
    let roi = crate::RoiZoom::new();
    let dims_req: std::cell::RefCell<std::collections::HashSet<usize>> = Default::default();
    let (tx, _rx) = std::sync::mpsc::channel::<(usize, u64)>();
    let rot = crate::support::RotState::new(false);
    let dfail: std::cell::RefCell<std::collections::HashSet<usize>> = Default::default();
    let feed = |r: &CmpRig| {
        crate::comparison::step_compare_feed(
            &app, &crate::camera_view::CameraViews::default(), r.shots.len(), 1, &r.shots, &r.compare, &r.a_idx, &r.b_idx, &r.detail, &r.fast,
            &r.det_failed, &r.fast_failed, &r.ratings, &r.marks, &r.half_a, &r.half_b, |_, _| None,
        );
    };
    let zoom = |r: &CmpRig| {
        crate::comparison::step_compare_zoom(
            &app, r.shots.len(), 1, &r.shots, &r.compare, &r.a_idx, &r.b_idx, &r.half_a,
            &r.half_b, &roi, &dims_req, &tx, &rot, 8192, &r.detail, &dfail,
        );
    };
    // The focused half's fit box, the arithmetic the step runs.
    let pct = |nw: f32| {
        let hw = ((app.get_stage_w() - 2.0) / 2.0).max(1.0);
        let sh = app.get_stage_h().max(1.0);
        let asp = app.get_cmp_aspect_a();
        let bw = if (hw / sh) < asp { hw } else { sh * asp };
        (bw * app.get_zoom() * app.window().scale_factor() / nw * 100.0).round() as i32
    };

    // (1) A RAW-only half in Preview mode: its ~1600 px embedded preview is on screen.
    r.a_idx.set(12);
    r.detail.borrow_mut().insert(12, frame(1600, 1067));
    feed(&r);
    app.set_zoom(4.0);
    roi.raw_src.borrow_mut().insert(12, (6024, 4016));
    zoom(&r);
    assert!(app.get_cmp_zoom_pct_valid());
    assert_ne!(pct(6024.0), pct(1600.0), "the two divisors must be distinguishable at this zoom");
    assert_eq!(app.get_cmp_zoom_pct(), pct(6024.0), "measured against the photograph, not its preview");
    assert!(!app.get_cmp_zoom_full_res(), "an upscaled preview does not carry the photograph");
    assert!(app.get_cmp_one_to_one_known(), "the developed size is enough to target 1:1");

    // (2) …a full-size frame of the same RAW carries it.
    r.detail.borrow_mut().insert(12, frame(6024, 4016));
    feed(&r);
    zoom(&r);
    assert_eq!(app.get_cmp_zoom_pct(), pct(6024.0));
    assert!(app.get_cmp_zoom_full_res());

    // (2b) R1: a RAW whose developed long side IS the decode limit (8192), in this half's own detail
    //      frame of that size, carries it (it read "Zoomed 100%")...
    roi.raw_src.borrow_mut().insert(12, (8192, 5461));
    r.detail.borrow_mut().insert(12, frame(8192, 5461));
    feed(&r);
    zoom(&r);
    assert_eq!(app.get_cmp_zoom_pct(), pct(8192.0));
    assert!(app.get_cmp_zoom_full_res(), "a frame carrying the RAW's own size at the limit is 1:1");
    // ...while the same capped frame from a LARGER RAW does not.
    roi.raw_src.borrow_mut().insert(12, (9504, 6336));
    zoom(&r);
    assert_eq!(app.get_cmp_zoom_pct(), pct(9504.0), "the developed size, not the capped frame's");
    assert!(!app.get_cmp_zoom_full_res(), "a capped frame is not 1:1 with a larger photograph");

    // (3) A JPEG half is unchanged: never held back from 1:1, measured by its header.
    r.a_idx.set(10);
    r.detail.borrow_mut().insert(10, frame(3000, 2000));
    feed(&r);
    roi.src.borrow_mut().insert(10, (3000, 2000));
    roi.raw_src.borrow_mut().insert(10, (9000, 6000)); // never read for a shot with a finished file
    zoom(&r);
    assert_eq!(app.get_cmp_zoom_pct(), pct(3000.0));
    assert!(app.get_cmp_zoom_full_res());
}

#[test]
fn compare_one_to_one_uses_the_rotated_raw_on_the_focused_half() {
    let app = boot();
    app.set_compare(true);
    app.set_cmp_focus(1);
    app.set_zoom(1.0);
    hover(&app, 600.0, 300.0);
    let mut r = cmp_rig(2);
    r.shots[1].has_raw = true;
    r.shots[1].has_jpg = false;
    r.shots[1].raw = Some("B.CR3".into());
    r.shots[1].jpg = None;
    let state = super::State::new();
    state.compare.set(true);
    state.cmp_b_idx.set(1);
    let roi = crate::RoiZoom::new();
    let rot = crate::RotState::new(true);
    rot.note_base_from(1, 1, true);
    let requested = Default::default();
    let (tx, rx) = std::sync::mpsc::channel();
    let readout = |generation| super::step_compare_zoom(
        &app, 2, generation, &r.shots, &state.compare, &state.cmp_a_idx, &state.cmp_b_idx,
        &state.cmp_half_a, &state.cmp_half_b, &roi, &requested, &tx, &rot, 8192,
        &r.detail, &r.det_failed,
    );
    let click = |generation| super::apply_one_to_one(
        &app, &state, &r.shots, generation, &roi, &rot, std::time::Instant::now(),
    );
    r.detail.borrow_mut().insert(0, frame(900, 600));
    r.detail.borrow_mut().insert(1, frame(400, 600));
    super::step_compare_feed(
        &app, &crate::camera_view::CameraViews::default(), 2, 7, &r.shots, &state.compare,
        &state.cmp_a_idx, &state.cmp_b_idx, &r.detail, &r.fast, &r.det_failed, &r.fast_failed,
        &r.ratings, &r.marks, &state.cmp_half_a, &state.cmp_half_b, |_, _| None,
    );

    // The other half's header, a mismatched finished-file size and an embedded
    // preview below the cap cannot establish B's developed size.
    roi.src.borrow_mut().insert(0, (900, 600));
    roi.src.borrow_mut().insert(1, (600, 400));
    readout(7);
    assert_eq!(rx.try_recv().unwrap(), (1, 7));
    assert!(!app.get_cmp_one_to_one_known() && !app.get_cmp_zoom_pct_valid());
    assert!(!click(7));
    assert_eq!(app.get_zoom(), 1.0);

    roi.raw_src.borrow_mut().insert(1, (3000, 2000));
    readout(7);
    assert!(app.get_cmp_one_to_one_known() && app.get_cmp_zoom_pct_valid());
    app.set_cmp_pan_fx(0.4);
    app.set_cmp_pan_fy(-0.3);
    assert!(click(7));
    let fit = ((app.get_stage_w() - 2.0) / 2.0).min(app.get_stage_h() * 2.0 / 3.0);
    assert!((app.get_zoom() * fit * app.window().scale_factor() - 2000.0).abs() < 0.01);
    assert_eq!((app.get_cmp_pan_fx(), app.get_cmp_pan_fy()), (0.0, 0.0));
    readout(7);
    assert_eq!(app.get_cmp_zoom_pct(), 100);
    assert!(!app.get_cmp_zoom_full_res(), "100% cannot add resolution to the embedded preview");

    // A retained box from a different folder must not size the next shot.
    readout(8);
    assert!(!app.get_cmp_one_to_one_known() && !app.get_cmp_zoom_pct_valid());
    assert!(!click(8));
}

/// v0.8.160 (Y2, completing B1c/Q24) - **THE SAME-SHOT WARNING IS PUBLISHED BY THE SHIPPED FEED,
/// FROM RESOLVED INDICES.**
///
/// `compare_same_shot`'s own unit row is a pure differential and cannot see the CALL SITE, so its
/// stated falsifier ("make `step_compare` publish `name_a == name_b`") could not redden anything -
/// the two names it compared were test-local strings. This row drives `comparison::step_compare_feed`,
/// the function that actually writes `cmp-same-shot`, against a real MainWindow.
///
/// The mutation it guards against is the L42 one: two DIFFERENT photographs whose display names are
/// byte-identical (a card dump, two cameras, a re-import) must NOT warn, and one photograph reached
/// through both halves MUST.
///
/// FALSIFIER (L28): replace the publish with `app.get_name_a() == app.get_name_b()` and block 1
/// reddens - the feed writes those two names from the same two indices, so the mutation is
/// expressible at exactly the call site the claim is about.
#[test]
fn the_same_shot_warning_is_published_by_the_compare_feed_from_resolved_indices() {
    use std::cell::{Cell, RefCell};
    let app = boot();
    // Four photographs, TWO of which share a display name - the case identity must survive.
    let shots: Vec<falcon_decode::Shot> = (0..4)
        .map(|i| falcon_decode::Shot {
            id: i,
            name: if i < 2 { "DSC_0001.JPG".to_string() } else { format!("DSC_{i:04}.JPG") },
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(format!("C:/f/{i}.jpg"))),
            kind: falcon_decode::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let compare = Cell::new(true);
    let (a_idx, b_idx) = (Cell::new(0usize), Cell::new(1usize));
    let detail: RefCell<crate::tick::DetailCache> = RefCell::new(Default::default());
    let cache: RefCell<crate::tick::FastCache> = RefCell::new(Default::default());
    let ratings = RefCell::new(vec![0i32; 4]);
    let marks = RefCell::new(vec![0u8; 4]);
    let (half_a, half_b) = (Cell::new(Default::default()), Cell::new(Default::default()));
    // v1.0.0-rc (round X2 / F3): both latches EMPTY, so this row measures exactly what it measured
    // before — with nothing failed, `half_says_loading` is `!half_ready`.
    let det_failed: RefCell<std::collections::HashSet<usize>> =
        RefCell::new(std::collections::HashSet::new());
    let fast_failed: std::sync::Mutex<std::collections::HashSet<(u64, usize)>> =
        std::sync::Mutex::new(std::collections::HashSet::new());
    let feed = |a: &ui::MainWindow| {
        crate::comparison::step_compare_feed(
            a, &crate::camera_view::CameraViews::default(), shots.len(), 1, &shots, &compare, &a_idx, &b_idx, &detail, &cache, &det_failed,
            &fast_failed, &ratings, &marks, &half_a, &half_b, |_, _| None,
        );
    };

    // ── (1) TWO PHOTOGRAPHS, ONE NAME: no warning. A name-keyed publish would warn here.
    feed(&app);
    assert_eq!(app.get_name_a(), app.get_name_b(), "premise: the two halves DO show one name");
    assert!(
        !app.get_cmp_same_shot(),
        "…and they are still two photographs — the warning is keyed on the resolved index (L42)"
    );

    // ── (2) ONE PHOTOGRAPH IN BOTH HALVES: the ruling's own case.
    b_idx.set(0);
    feed(&app);
    assert!(app.get_cmp_same_shot(), "one photograph reached through both halves warns");

    // ── (3) …and moving one half off it clears the warning again (not a latch).
    b_idx.set(3);
    feed(&app);
    assert!(!app.get_cmp_same_shot(), "the warning is a live reading, not a latch");
    app.set_compare(false);
}

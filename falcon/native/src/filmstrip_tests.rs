use crate::test_rig::hover;
use crate::tipgeom_tests::boot;
use crate::ui;

/// v0.8.120 (design-sweep O16): the filmstrip centres the current thumb on the WINDOW, not on the
/// stage. The strip is a full-width sibling BELOW the [grid dock | stage] row, so with the dock
/// open `stage-w` is short by the dock's width and every quantity derived from it was wrong: the
/// accent-framed current thumb sat dock_w/2 left of the strip's own middle, and the virtualized row
/// stopped short of the right edge.
///
/// FALSIFIER (L28): change `let w = app.get_strip_w()` back to `app.get_stage_w()` in
/// `filmstrip::step_filmstrip` — the offset assert below lands 196px to the left. v0.8.121 (F23d)
/// corrects the second clause, which was misattributed: re-binding `strip-w: stage.width` in
/// main_window.slint does NOT redden the offset assert (this test derives its expected centre from
/// `strip-w` itself, so both sides would move together) — it reddens the SETUP guard
/// `stage_w < win_w - 100.0` above, which then reports a dock problem for a centring bug.
#[test]
fn the_filmstrip_centres_on_the_window_not_the_stage() {
    use std::cell::{Cell, RefCell};
    use std::time::Instant;

    let app = boot(); // 1200x800
    // Open the grid dock so the stage is genuinely narrower than the window (the reported state).
    app.set_grid_open(true);
    app.set_grid_dock_w(392.0);
    hover(&app, 600.0, 300.0); // the rig's layout-solve idiom (grid_dock_splits_stage_and_restores)
    let win_w = app.get_strip_w();
    let stage_w = app.get_stage_w();
    assert!(win_w > 1000.0, "the rig window is 1200 logical px wide, got {win_w}");
    assert!(
        stage_w < win_w - 100.0,
        "the dock must really narrow the stage for this test to mean anything (stage {stage_w}, window {win_w})"
    );

    // A 40-shot folder, current shot 20, sitting still (no follow/drag) so `pos` == 20 exactly.
    let shots: Vec<falcon_decode::Shot> = (0..40)
        .map(|i| falcon_decode::Shot {
            id: i,
            name: format!("IMG_{i:04}.JPG"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: None,
            kind: falcon_decode::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let stems: Vec<&str> = shots.iter().map(|s| s.name.as_str()).collect();
    let plan = falcon_decode::tile_number_plan(&stems);
    let film = crate::film::Film::new();
    let (tx, _rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
    let cache = RefCell::new(crate::tick::FastCache::default());
    let ratings = RefCell::new(vec![0i32; 40]);
    let marks = RefCell::new(vec![0u8; 40]);
    let rot = crate::support::RotState::new(false);
    let film_model = slint::VecModel::<ui::FilmItem>::default();
    let now = Instant::now();
    let (last_tick, pos, base) = (Cell::new(now), Cell::new(20.0f32), Cell::new(0i64));
    let (dragging, follow, target) = (Cell::new(false), Cell::new(false), Cell::new(20.0f32));
    let (thumb_gen, sel_gen) = (Cell::new(0u64), Cell::new(0u64));
    let select = RefCell::new(crate::support::SelectSet::default()); // v0.8.129 (W1-1)
    let select_gen = Cell::new(0u64);
    let last_key = RefCell::new((0i64, 0u64, 0usize, 0usize, 0u64, 0u64, 0u64)); // v0.8.187 (Y1): slot 1 = fast_gen
    // v0.8.179 (wave-2 tail 2): the clamp bounds this step publishes for the strip's input handlers.
    let film_clamp = Cell::new((0.0f32, f32::MAX));
    let fast_gen = Cell::new(0u64); // v0.8.187 (Y1)
    crate::filmstrip::step_filmstrip(
        &app, 20, 40, now, &last_tick, 0, &shots, &plan, &cache, &film, &thumb_gen, &tx, &fast_gen,
        &ratings, &marks, &sel_gen, &select, &select_gen, &pos, &base, &dragging, &follow,
        &target, &film_clamp, &last_key,
        &film_model, &rot, crate::support::ThumbScope::Nearby,
    );
    // The picture drawn after this tick: the strip's offset reaches the window in it.
    crate::test_rig::strip_picture(&app, &film, &pos, &dragging, &base, now);
    // …and it is the SAME `(lo, hi)` the step just clamped with: a 40-shot folder on this window is
    // wider than the strip, so the pair is the real range and every strip gesture can move.
    assert!(film_clamp.get().0 < film_clamp.get().1, "{:?}", film_clamp.get());

    // Mapping to the first and last photo instead of the actual scroll stops
    // leaves the scrollbar thumb stranded short of either end.
    let chase = film.strip_chase.get().unwrap();
    assert_eq!(chase.frac(film_clamp.get().0), 0.);
    assert_eq!(chase.frac(film_clamp.get().1), 1.);

    // The contract: cell k's centre lands at offset + (k - base)*128 + 60. For k == c that must be
    // the WINDOW's middle — the strip's own documented "the current thumb sits at the strip's
    // centre", and the same middle the window-centred bottom edge pill uses.
    let centre = app.get_film_offset_px() + (20 - base.get()) as f32 * 128.0 + 60.0;
    assert!(
        (centre - win_w / 2.0).abs() < 0.51,
        "the current thumb must centre on the WINDOW ({}), got {centre} (stage centre would be {})",
        win_w / 2.0,
        stage_w / 2.0
    );
}

/// v0.8.135 (W2c) — **THE STRIP HANDS ITS RECEIVER BOTH COORDINATES, AND ONE FRACTION.**
///
/// The gap/floor decision is `support::film_cell_at`, unit-tested in `landing_navigation_tests.rs`. What only the real
/// window can answer is the two halves of the single-sourcing: the click callback must carry `y` at
/// all (it took `x` alone, so "below the thumbs" was unaskable), and the HOVER site must divide by
/// the same fraction the receiver does — those were a literal `0.9375` here and a bare `floor()`
/// there, which is why the strip showed no lift over a gap it nevertheless navigated from. The rig
/// checks that the window's `film-thumb-frac` equals the receiver's `FILM_THUMB_FRAC`; that the hover
/// site divides by it is not checked here.
///
/// FALSIFIER (L28): change `FILM_THUMB_FRAC` and not the property's default — the published-fraction
/// row reddens; drop the second argument at the call site and this does not compile, which is the
/// strongest form the coordinate half can take.
#[test]
fn the_filmstrip_click_carries_y_and_shares_one_thumb_fraction() {
    let app = boot();
    assert!(
        (app.get_film_thumb_frac() - crate::support::FILM_THUMB_FRAC).abs() < 1e-6,
        "the hover site reads {} while the receiver divides by {}",
        app.get_film_thumb_frac(),
        crate::support::FILM_THUMB_FRAC
    );
    // The callback's ARITY is the y half: this closure would not compile against a one-argument
    // callback, and the strip's own call site passes `self.mouse-y` into it.
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::<(f32, f32)>::new()));
    {
        let sn = seen.clone();
        app.on_film_clicked(move |x, y| sn.borrow_mut().push((x, y)));
    }
}

/// ── v0.8.187 (Y1) — **A FAST FRAME LANDING AT CONSTANT CACHE LENGTH REPAINTS THE STRIP.** ────────
///
/// `lookup_thumb` serves a cached FAST frame as the tile's stopgap while the thumbnail is still out,
/// and the filmstrip's rebuild key carried `cache.borrow().len()` for it — a COUNT standing for a
/// SET. The fast cache pins at its byte budget / `FAST_CACHE_MAX` in ordinary use, and from that
/// moment every insert is paired with an eviction: the length is CONSTANT while the membership
/// churns, so a frame arriving for a tile in view moved no key and the tile kept its blank state.
///
/// The differential holds the length fixed at 1 and swaps WHICH id is resident — the exact shape a
/// full cache produces on every landing.
///
/// RED-FIRST / FALSIFIER (L28): put `cache.borrow().len()` back in `last_film_key`'s slot 1 and the
/// second block reddens — tile 21 stays `valid: false` with its frame sitting in the cache.
#[test]
fn a_fast_frame_landing_repaints_the_strip_at_constant_cache_length() {
    use crate::tick::{FastCache, FastEntry};
    use std::cell::{Cell, RefCell};
    use std::sync::Arc;
    use std::time::Instant;
    use slint::Model;

    let app = boot();
    hover(&app, 600.0, 300.0);
    let shots: Vec<falcon_decode::Shot> = (0..40)
        .map(|i| falcon_decode::Shot {
            id: i,
            name: format!("IMG_{i:04}.JPG"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: None,
            kind: falcon_decode::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect();
    let stems: Vec<&str> = shots.iter().map(|s| s.name.as_str()).collect();
    let plan = falcon_decode::tile_number_plan(&stems);
    let film = crate::film::Film::new();
    let (tx, _rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
    let cache = RefCell::new(FastCache::default());
    let ratings = RefCell::new(vec![0i32; 40]);
    let marks = RefCell::new(vec![0u8; 40]);
    let rot = crate::support::RotState::new(false);
    let film_model = slint::VecModel::<ui::FilmItem>::default();
    let now = Instant::now();
    let (last_tick, pos, base) = (Cell::new(now), Cell::new(20.0f32), Cell::new(0i64));
    let (dragging, follow, target) = (Cell::new(false), Cell::new(false), Cell::new(20.0f32));
    let (thumb_gen, sel_gen) = (Cell::new(0u64), Cell::new(0u64));
    let select = RefCell::new(crate::support::SelectSet::default());
    let select_gen = Cell::new(0u64);
    let last_key = RefCell::new((0i64, 0u64, 0usize, 0usize, 0u64, 0u64, 0u64));
    let film_clamp = Cell::new((0.0f32, f32::MAX));
    let fast_gen = Cell::new(0u64);
    let entry = || FastEntry {
        rendition: Default::default(),
        img: slint::Image::from_rgba8(slint::SharedPixelBuffer::new(1, 1)),
        w: 1,
        h: 1,
        blur: Arc::from(vec![0u8; 4].into_boxed_slice()),
        bw: 1,
        bh: 1,
        dim: 2048,
        turns: 0,
    };
    let run = || {
        crate::filmstrip::step_filmstrip(
            &app, 20, 40, now, &last_tick, 0, &shots, &plan, &cache, &film, &thumb_gen, &tx,
            &fast_gen, &ratings, &marks, &sel_gen, &select, &select_gen, &pos, &base, &dragging,
            &follow, &target, &film_clamp, &last_key, &film_model, &rot,
            crate::support::ThumbScope::Nearby,
        );
    };
    // The model is a window [base, base+count); this maps an absolute index to its slot.
    let slot_of = |idx: i64| (idx - base.get()) as usize;
    let valid = |idx: i64| film_model.row_data(slot_of(idx)).expect("slot").valid;

    // (1) one resident frame, id 19. Its tile shows it; id 21's does not.
    cache.borrow_mut().insert(19, entry());
    fast_gen.set(fast_gen.get() + 1);
    run();
    assert!(valid(19), "the resident fast frame is the tile's stopgap art");
    assert!(!valid(21), "…and its neighbour has nothing to show yet");
    assert_eq!(cache.borrow().len(), 1);

    // (2) THE DIFFERENTIAL: a landing for 21 evicts 19 — the LENGTH IS UNCHANGED, which is what a
    //     cache at its budget does on every insert for the rest of the session.
    cache.borrow_mut().remove(&19);
    cache.borrow_mut().insert(21, entry());
    fast_gen.set(fast_gen.get() + 1); // the drain's one production bump
    assert_eq!(cache.borrow().len(), 1, "the differential really holds the length fixed");
    run();
    assert!(
        valid(21),
        "a fast frame that LANDED must reach the tile — a length key cannot see an insert paired \
         with an eviction, which is every insert once the cache is full (audit Y1)"
    );
    assert!(!valid(19), "…and the evicted one goes back to nothing to show");
}

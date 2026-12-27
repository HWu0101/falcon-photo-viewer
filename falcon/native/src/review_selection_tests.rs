// Review row identity, incremental publication and jump-list sampling.
// Included by the headless test rig so its shared builders and test paths stay intact.

/// Codex review R1 (the jump lists round) — **THE TICK PUBLISHES THE REVIEW PANEL'S CONTENT KEY FROM
/// THE FOLDER AND THE PHOTOS IT HOLDS: A THUMBNAIL LANDING OR A RATING IN PLACE KEEPS IT; THE SAME
/// NUMBER OF ROWS WITH ANOTHER PHOTO, OR ANOTHER FOLDER, CHANGES IT.** The jump list remembers a
/// jump only while the key is unchanged (`jr-held`).
///
/// FALSIFIER (L28), ALL RUN: fold the thumbnail generation into the key (`gen_now` to
/// `gen_now ^ tgen`) and the thumbnail row reddens; key on no photos (`&order` to `&order[..0]`) and
/// the first row, the key names the folder and the photos, reddens.
#[test]
fn the_tick_keys_the_review_rows_on_their_photos_not_their_pictures() {
    use crate::support::review_rows_key;
    use crate::review_selection::test_step_selection as step_selection;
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
    let (thumb_req, _rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
    // Every photo but the last is rated, so the Reviewed view holds 399 photos in 200 rows.
    let mut r = vec![1i32; N];
    r[N - 1] = 0;
    let ratings = RefCell::new(r);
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
    let step = |gen: u64| {
        step_selection(
            &app, 0, N, gen, &shots, &plan, &ratings, &marks, &filter_mode, &sel_gen, &select,
            &select_gen, &cache, &fast_gen, &film, &thumb_gen, &thumb_req, &last_sel_key,
            &last_count_key, &last_out_key, &sel_rated_sig, &last_sel_log, &last_sel_view,
            &sel_vp_prog, &sel_model, &rot, &cloud, &std::cell::RefCell::new(crate::review_selection::SelCache::default()), &|_: &std::path::Path, _: &std::collections::HashSet<std::ffi::OsString>| crate::support::CopyCountListing::default(),
        )
    };
    app.set_sel_vp_h(400.0);
    app.set_sel_vp_y(0.0);
    step(1);
    let k = app.get_review_rows_key();
    assert_eq!(app.get_sel_row_count(), 200, "precondition: 399 photos, 200 rows");
    assert_eq!(k, review_rows_key(1, &(0..N - 1).collect::<Vec<_>>()), "the key names the folder and the photos");
    // A thumbnail landing rebuilds the rows (their pictures change) and keeps the key.
    thumb_gen.set(thumb_gen.get() + 1);
    step(1);
    assert_eq!(app.get_review_rows_key(), k, "a thumbnail landing keeps the key");
    // A rating changed in place keeps the photos, so the key.
    ratings.borrow_mut()[5] = 3;
    sel_gen.set(sel_gen.get() + 1);
    step(1);
    assert_eq!(app.get_review_rows_key(), k, "a rating in place keeps the key");
    // The first photo out, the last in: the same 200 rows, another photo.
    ratings.borrow_mut()[0] = 0;
    ratings.borrow_mut()[N - 1] = 1;
    sel_gen.set(sel_gen.get() + 1);
    step(1);
    assert_eq!(app.get_sel_row_count(), 200, "precondition: the same number of rows");
    let swapped = review_rows_key(1, &(1..N).collect::<Vec<_>>());
    assert!(app.get_review_rows_key() == swapped && swapped != k, "another photo changes the key");
    // Another folder with the same photo numbers.
    step(2);
    assert_eq!(app.get_review_rows_key(), review_rows_key(2, &(1..N).collect::<Vec<_>>()), "another folder changes the key");
    app.set_sel_open(false);
}

/// A `step_selection` rig of its own (the tests above build theirs inline): one window, its Review
/// rows bound to the window as in the app, and the step's per-window memos, so two can run side by
/// side over the same folder state.
struct SelRig {
    app: ui::MainWindow,
    model: std::rc::Rc<slint::VecModel<ui::SelTileRow>>,
    key: std::cell::Cell<(u64, i32, u64, u64, u64, u64)>,
    count: std::cell::Cell<(u64, u64, u64, u64)>,
    out: std::cell::Cell<(u64, u64, u64, i32, i32, i32, i32)>,
    rated: std::cell::Cell<(i32, u64)>,
    log: std::cell::Cell<(i32, i32, usize, usize, usize, i32, u64)>,
    view: std::cell::Cell<(bool, u64)>,
    prog: std::cell::Cell<Option<crate::support::PanelMemo>>,
}

fn sel_rig() -> SelRig {
    use std::cell::Cell;
    let app = boot();
    app.set_sel_open(true);
    app.set_sel_rating_filter(-1);
    app.set_sel_vp_h(400.0);
    app.set_sel_vp_y(0.0);
    let model = std::rc::Rc::new(slint::VecModel::default());
    app.set_sel_rows(model.clone().into());
    SelRig {
        app,
        model,
        key: Cell::new(crate::background_memory::SEL_KEY_UNBUILT),
        count: Cell::new((u64::MAX, u64::MAX, u64::MAX, u64::MAX)),
        out: Cell::new((u64::MAX, u64::MAX, u64::MAX, i32::MIN, i32::MIN, i32::MIN, i32::MIN)),
        rated: Cell::new((0, 0)),
        log: Cell::new((i32::MIN, i32::MIN, usize::MAX, usize::MAX, usize::MAX, i32::MIN, u64::MAX)),
        view: Cell::new((false, u64::MAX)),
        prog: Cell::new(None),
    }
}

/// `n` generated JPEG shots named `{stem}_0000…`.
fn sel_rig_shots(n: usize, stem: &str) -> Vec<crate::Shot> {
    (0..n)
        .map(|i| crate::Shot {
            id: i,
            name: format!("{stem}_{i:04}"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(format!("C:/rig/{stem}_{i:04}.jpg"))),
            kind: crate::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect()
}

/// 2026-10-29 (owner, testing rc.2: "lighter row updates", for this build) — **A PASS OVER THE SAME
/// PHOTOS REWRITES ONLY THE ROWS WHOSE TILES CHANGED, AND AFTER EVERY KIND OF CHANGE THE ROWS ARE
/// EXACTLY A FULL REBUILD'S: A THUMBNAIL LANDING IN OR OUT OF THE PANEL, AN EVICTION, A FAILURE, A
/// CLOUD NOTE, A ROTATION, THE CURRENT PHOTO MOVING, A RATING, ANOTHER PHOTO, ANOTHER FOLDER, AND A
/// ROTATION THAT CHANGES WHICH PHOTOS THE ROTATED VIEW HOLDS.** Two rigs run each pass over the same
/// folder state: one keeps the step's memory, the other starts empty every pass (always the full
/// rebuild). A marker in an untouched row shows what the lighter pass leaves alone. The rigs' view is
/// 60 rows high, so the window of real rows (`review_rows.rs`) holds every row a leg touches and the marker's.
///
/// FALSIFIER (L28), ALL RUN: write every row that stayed again (`review_rows.rs`, `Rows::write`: `if *was !=
/// now` to `if true`) and the own-row row reddens; leave the current photo out of the inputs (`current: i ==
/// c` to `current: false`) and the current-photo row reddens; leave the photo out of `TileSig`'s comparison
/// (`self.idx, ` and `o.idx, ` dropped) and the another-photo row reddens; leave the folder's generation out of
/// it (`self.generation, ` and `o.generation, ` dropped) and the another-folder row reddens; compare pictures as
/// Slint does (`self.thumb == o.thumb`) and the own-row row reddens; let the memory keep its tiles after the
/// background release (drop `memo.rows.forget()` in the closed arm) and the released row reddens.
#[test]
fn the_review_rows_are_rewritten_only_where_a_tile_changed_and_match_a_full_rebuild() {
    use crate::review_selection::{test_step_selection as step_selection, SelCache};
    use slint::Model;
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    const N: usize = 400;
    let shots = sel_rig_shots(N, "HWU");
    let shots2 = sel_rig_shots(N, "DSC"); // another folder, the same photo numbers
    let (plan, plan2) = (crate::support::plan_from_shots(&shots), crate::support::plan_from_shots(&shots2));
    let fast = RefCell::new(crate::tick::FastCache::new());
    let film = crate::Film::new();
    let thumb_gen = Cell::new(0u64);
    let (thumb_req, _rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
    let mut r = vec![1i32; N];
    r[N - 1] = 0; // 399 photos in the Reviewed view, 200 rows
    let ratings = RefCell::new(r);
    let marks = RefCell::new(vec![0u8; N]);
    let filter_mode = Cell::new(0i32);
    let sel_gen = Cell::new(7u64);
    let select = RefCell::new(crate::support::SelectSet::default());
    let select_gen = Cell::new(0u64);
    let rot = crate::RotState::new(false);
    let cloud: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let fast_gen = Cell::new(0u64);
    let (light, full) = (sel_rig(), sel_rig());
    for rig in [&light, &full] {
        rig.app.set_sel_vp_h(60.0 * crate::review_rows::SEL_ROW_PITCH);
    }
    let memo = RefCell::new(SelCache::default());
    let step = |c: usize, gen: u64| {
        let (s, p) = if gen == 1 { (&shots, &plan) } else { (&shots2, &plan2) };
        for (rig, cache) in [(&light, &memo), (&full, &RefCell::new(SelCache::default()))] {
            step_selection(
                &rig.app, c, N, gen, s, p, &ratings, &marks, &filter_mode, &sel_gen, &select,
                &select_gen, &fast, &fast_gen, &film, &thumb_gen, &thumb_req, &rig.key,
                &rig.count, &rig.out, &rig.rated, &rig.log, &rig.view,
                &rig.prog, &rig.model, &rot, &cloud, cache, &|_: &std::path::Path, _: &std::collections::HashSet<std::ffi::OsString>| crate::support::CopyCountListing::default(),
            );
        }
    };
    // Rows alike: every field, the picture by identity, two empty pictures alike (Slint's own
    // comparison never counts two empty images as equal).
    let alike = |a: &ui::FilmItem, b: &ui::FilmItem| {
        let empty = |i: &slint::Image| i.size().width == 0;
        let (mut x, mut y) = (a.clone(), b.clone());
        (x.thumb, y.thumb) = (slint::Image::default(), slint::Image::default());
        (a.thumb == b.thumb || (empty(&a.thumb) && empty(&b.thumb))) && format!("{x:?}") == format!("{y:?}")
    };
    let same = |what: &str| {
        assert_eq!(light.model.row_count(), full.model.row_count(), "{what}: the row count");
        for r in 0..full.model.row_count() {
            let (l, f) = (light.model.row_data(r).unwrap(), full.model.row_data(r).unwrap());
            assert!(alike(&l.a, &f.a) && alike(&l.b, &f.b) && l.has_b == f.has_b, "{what}: row {r} is a full rebuild's: {l:?} vs {f:?}");
        }
    };
    // Row 50 marked in the lighter rig: a pass that rewrote every row would wipe the mark.
    let mark = || {
        let mut d = light.model.row_data(50).unwrap();
        d.a.name = "MARK".into();
        light.model.set_row_data(50, d);
    };
    let marked = || light.model.row_data(50).unwrap().a.name == "MARK";
    let unmark = || light.model.set_row_data(50, full.model.row_data(50).unwrap());
    let bump = || thumb_gen.set(thumb_gen.get() + 1);
    let pic = || slint::Image::from_rgba8(slint::SharedPixelBuffer::new(3, 2));
    step(0, 1);
    same("the first pass");
    let cm = crate::support::cm_bake_key(light.app.get_output_gamut());
    // A thumbnail lands for photo 20 (row 10): its row is rewritten, row 50 is not.
    mark();
    film.thumbs.borrow_mut().insert(20, (pic(), cm));
    bump();
    step(0, 1);
    assert!(marked(), "a landing rewrites only its own row");
    unmark();
    same("a thumbnail landed");
    // One lands for photo 399, not in the panel: nothing is rewritten.
    mark();
    film.thumbs.borrow_mut().insert(N - 1, (pic(), cm));
    bump();
    step(0, 1);
    assert!(marked(), "a landing outside the panel rewrites nothing");
    unmark();
    same("a landing outside the panel");
    film.thumbs.borrow_mut().remove(&20);
    bump();
    step(0, 1);
    same("an eviction");
    film.failed.lock().unwrap().insert((1, 30));
    bump();
    step(0, 1);
    same("a failure");
    film.cloud_skipped.lock().unwrap().insert((1, 40, crate::support::CloudFile::Finished));
    bump();
    step(0, 1);
    same("a cloud note");
    rot.delta_idx.borrow_mut().insert(60, 1);
    bump();
    step(0, 1);
    same("a rotation");
    bump();
    step(50, 1);
    same("the current photo moved");
    ratings.borrow_mut()[5] = 3;
    sel_gen.set(sel_gen.get() + 1);
    step(50, 1);
    same("a rating in place");
    // The same number of rows with another photo: the first out, the last in.
    ratings.borrow_mut()[0] = 0;
    ratings.borrow_mut()[N - 1] = 1;
    sel_gen.set(sel_gen.get() + 1);
    step(50, 1);
    same("another photo");
    step(50, 2);
    same("another folder");
    // The Rotated view holds photo 60; rotating photo 70 adds it, with no other key moving (one row,
    // then a full pair).
    filter_mode.set(4);
    bump();
    step(50, 2);
    same("the Rotated view");
    rot.delta_idx.borrow_mut().insert(70, 1);
    bump();
    step(50, 2);
    same("a photo rotated into the view");
    // Closed, the window keeps the list's first rows (what a reopened panel shows before its first tick) and the
    // jump list's entries, and the memory those tiles and no others; after the background release has emptied the
    // rows (`background_memory::release_unrefreshed_models`: the model emptied, the key unbuilt) the memory lets go
    // of every picture.
    let tiles = |m: &dyn Model<Data = ui::SelTileRow>| (0..m.row_count()).filter_map(|r| m.row_data(r)).map(|r| 1 + usize::from(r.has_b)).sum::<usize>();
    let open_pictures = memo.borrow().pictures();
    assert!(open_pictures > 0, "precondition: the memory holds the pictures");
    light.app.set_sel_open(false);
    full.app.set_sel_open(false);
    step(50, 2);
    let closed = memo.borrow().pictures();
    let in_window = tiles(&*light.model) + tiles(&light.app.get_review_jump_tiles());
    assert!(closed <= open_pictures && closed == in_window, "closed: the tiles the window still has and no others: {closed} for {in_window}");
    light.model.set_vec(Vec::new());
    light.key.set(crate::background_memory::SEL_KEY_UNBUILT);
    step(50, 2);
    assert_eq!(memo.borrow().pictures(), 0, "released: the memory holds no pictures");
    assert_eq!(light.model.row_count(), 0, "released: and the rows stay empty until the panel opens");
}

/// 2026-10-29 (owner, testing rc.2: "Re-sample after bigger changes") — **A NEW PICK KEEPS THE JUMP
/// LIST'S ROWS, THE LAST ON THE NEW LAST ROW; A CHANGE OF A SPACING OR MORE, OR A NEW TIER, SAMPLES
/// AFRESH.** The tick keeps the rows between passes in its memory.
///
/// FALSIFIER (L28), ALL RUN: never keep (`Some(j) if j.n == n` to `Some(j) if false && j.n == n`) and
/// the new-pick row reddens.
#[test]
fn the_jump_lists_rows_stay_when_a_pick_comes_in_and_resample_after_a_bigger_change() {
    use crate::support::jump_rows;
    use crate::review_selection::{test_step_selection as step_selection, SelCache};
    use slint::Model;
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    const N: usize = 400;
    let shots = sel_rig_shots(N, "HWU");
    let plan = crate::support::plan_from_shots(&shots);
    let fast = RefCell::new(crate::tick::FastCache::new());
    let film = crate::Film::new();
    let thumb_gen = Cell::new(0u64);
    let (thumb_req, _rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
    let ratings = RefCell::new((0..N).map(|i| i32::from(i < 380)).collect::<Vec<i32>>()); // 380 photos, 190 rows
    let marks = RefCell::new(vec![0u8; N]);
    let filter_mode = Cell::new(0i32);
    let sel_gen = Cell::new(7u64);
    let select = RefCell::new(crate::support::SelectSet::default());
    let select_gen = Cell::new(0u64);
    let rot = crate::RotState::new(false);
    let cloud: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let fast_gen = Cell::new(0u64);
    let rig = sel_rig();
    let memo = RefCell::new(SelCache::default());
    let step = || {
        step_selection(
            &rig.app, 0, N, 1, &shots, &plan, &ratings, &marks, &filter_mode, &sel_gen, &select,
            &select_gen, &fast, &fast_gen, &film, &thumb_gen, &thumb_req, &rig.key, &rig.count,
            &rig.out, &rig.rated, &rig.log, &rig.view, &rig.prog, &rig.model, &rot, &cloud, &memo, &|_: &std::path::Path, _: &std::collections::HashSet<std::ffi::OsString>| crate::support::CopyCountListing::default(),
        );
        rig.app.get_review_jump_rows().iter().map(|r| r as usize).collect::<Vec<usize>>()
    };
    rig.app.set_review_jump_n(25);
    let a = step();
    assert_eq!(a, jump_rows(190, 25), "first: evenly sampled");
    // One new pick: 191 rows, the same rows, the last on the new last row.
    ratings.borrow_mut()[380] = 1;
    sel_gen.set(sel_gen.get() + 1);
    let b = step();
    assert_eq!((&b[..24], b[24]), (&a[..24], 190), "a new pick keeps the rows");
    // Nineteen more: 200 rows, ten more than sampled for, past a spacing of 189 / 24: afresh.
    for i in 381..N {
        ratings.borrow_mut()[i] = 1;
    }
    sel_gen.set(sel_gen.get() + 1);
    assert_eq!(step(), jump_rows(200, 25), "a bigger change samples afresh");
    rig.app.set_review_jump_n(40);
    assert_eq!(step(), jump_rows(200, 40), "a new tier samples afresh");
    rig.app.set_sel_open(false);
}


/// Falsifier: refusing every clear in Compare leaves both selected photos after the ×.
#[test]
fn compare_selected_cross_clears_only_the_selection() {
    use crate::{identity, review_selection, test_rig};
    use std::{rc::Rc, sync::Arc};
    let app = test_rig::boot(1400.0, 900.0);
    let state = Rc::new(review_selection::State::default());
    let shots = Arc::new(sel_rig_shots(4, "pair"));
    let index = identity::ShotIndex::first(shots.len()).owned_by(identity::FolderIx::of("C:/rig"));
    state.restore_scan_selection(None, shots, Arc::new(index), false, false);
    assert_eq!(state.select_set.borrow_mut().select_all(&[1, 3]), 2);
    review_selection::wire_filter(&app, &state);
    let selection = state.clone();
    review_selection::wire_clear(&app, state.clone(), move |a, (count, _)| {
        assert_eq!(count, 2);
        selection.leave_empty_filter(a);
    });
    app.set_count_selected(2);
    app.set_selected_chip_label(crate::support::selected_chip_label(2).into());
    app.set_sel_open(true);
    app.invoke_set_filter(1);
    app.invoke_set_filter(5);
    app.set_compare(true);
    app.set_cmp_a_idx(1);
    app.set_cmp_b_idx(3);
    app.set_cmp_focus(1);
    test_rig::flush();
    assert!(!app.get_bulk_actions_armed());
    let cross = test_rig::rect_of(&app, "SelectedChip::selchipx").expect("Selected ×");
    let (x, y) = test_rig::mid(cross);
    test_rig::click(&app, x, y);
    assert!(state.select_set.borrow().is_empty());
    assert_eq!(app.get_filter_mode(), 1, "return to Picks");
    assert!(app.get_compare());
    assert_eq!((app.get_cmp_a_idx(), app.get_cmp_b_idx(), app.get_cmp_focus()), (1, 3, 1));
}

#[test]
fn review_chips_wait_for_the_folder_and_update_both_filter_values() {
    let app = boot();
    let state = std::rc::Rc::new(crate::review_selection::State::default());
    crate::review_selection::wire_filter(&app, &state);
    app.set_sel_rating_filter(0);
    app.set_opening_photo(true);
    app.invoke_set_filter(3);
    assert_eq!((state.filter_mode.get(), state.sel_gen.get(), app.get_sel_rating_filter()), (0, 0, 0));

    app.set_opening_photo(false);
    app.invoke_set_filter(3);
    assert_eq!((state.filter_mode.get(), app.get_filter_mode(), state.sel_gen.get()), (3, 3, 1));
    assert_eq!(app.get_sel_rating_filter(), -1);
    app.invoke_set_filter(5);
    state.leave_empty_filter(&app);
    assert_eq!((state.filter_mode.get(), app.get_filter_mode(), state.sel_gen.get()), (3, 3, 3));
}

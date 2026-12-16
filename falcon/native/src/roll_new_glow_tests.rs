//! THE BLUE GLOW ON NEW PHOTOS (`roll_new_glow.rs`, `roll_frames.rs` `with_new`, the pass's `Instance::glows`): a
//! photo marked NEW draws the selected tile's rim and glow in `Theme.glow-new`, the glow breathing while both fade
//! away; about three seconds after its tile was first drawn the tile is an ordinary tile again and its mark has ended.
//! The owner, 30 November 2026: "have a blue glow (similar to select, but blue) breath and fade in like 3 seconds".
//! A child module of `roll_view_tests.rs` (its window and helpers), on Slint's mock clock.
use super::*;
use crate::{roll_keys::{Current, Key}, roll_picture::{frames::Tokens, new_glow}};

/// Mark these photos of the shown snapshot NEW, as the walk marks a photo added while Falcon was away.
fn mark_new(view: &RollView, keys: &[PhotoKey]) {
    let s = view.session.as_ref().unwrap();
    let shown = s.shown.clone().unwrap();
    for key in keys {
        let node = &shown.folders[&key.folder];
        s.model.new_marks.mark(&node.path, node.record.primary_leaf(key.row as usize).unwrap());
    }
}

/// Slint's clock moves `ms`, then the window draws.
fn later(app: &ui::MainWindow, view: &mut RollView, gpu: &Gpu, ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
    view.render(app, Some((&gpu.0, &gpu.1, &gpu.2)));
}

/// THE ROW: four NEW tiles in the picture (the current photo, a plain tile, a chosen tile, a rejected tile) and one
/// out of it. At the first frame the plain tile has the blue rim (`glow-new` at `border-select-w`) and no glow yet; half
/// a breath later its glow is the selection's alpha times `new_glow::strength`, blue; the chosen tile keeps the white
/// rim and glow; the rejected tile keeps its red frame with the blue glow round it; the current photo keeps its accent
/// line, no band, the blue glow round it. Past `LIFE` the four are ordinary tiles and their marks have ended; the photo
/// out of the picture is still NEW, its glow plays when it is scrolled into the picture (with its last look), and its
/// mark ends after it.
///
/// FALSIFIERS: `roll_frames.rs` `with_new`: drop the `sel_vis` arm (the chosen tile turns blue); `roll_new_glow.rs`
/// `NewGlows::frame`: begin every NEW photo's glow, in the picture or not (the photo out of it loses its mark unseen);
/// `NewGlows::end`: never remove the marks (the four stay NEW).
#[test]
fn a_new_photo_glows_blue_breathes_fades_and_its_mark_ends_with_it() {
    use slint::ComponentHandle;
    let Some(gpu) = require_gpu() else { return };
    let app = boot(1280., 800.);
    app.set_glass_on(false);
    let tree = Tree::new(vec!["Event".into()], 400, None);
    let (readers, up) = (Readers::new(1), uploader(&gpu.0));
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, 400, true);
    let snapshot = view.shown_snapshot().unwrap();
    let key = |rank: usize| snapshot.order.photos[rank];
    view.session.as_mut().unwrap().current = Current::Photo(key(0));
    view.session.as_ref().unwrap().model.marks(key(3).folder, vec![(key(3).row, 16)]);
    view.choose_at(&app, &snapshot, 2, true, false);
    draw(&app, &mut view, &gpu);
    let inst = |view: &RollView, rank: usize| view.picture().unwrap().instances()[rank];
    for _ in 0..60 {
        later(&app, &mut view, &gpu, 20);
        if inst(&view, 2).edge[1] == 1.0 && inst(&view, 3).edge[1] == 1.0 && inst(&view, 3).marks == 16 { break; }
    }
    assert_eq!(inst(&view, 3).marks, 16, "the reject arrived");
    let tokens = Tokens::theme(&app);
    let last = key(399);
    mark_new(&view, &[key(0), key(1), key(2), key(3), last]);
    later(&app, &mut view, &gpu, 0);
    // A glow waits for its tile's picture (or the word that none will come), which arrives from a worker: draw
    // until the three blue ones have begun. Slint's clock stands still meanwhile, so this is still their first frame.
    draw_until(&app, &mut view, &gpu, "the new tiles' glows begin", |v| [0, 1, 3].iter().all(|&r| inst(v, r).glows & 1 == 1));
    let t = app.global::<crate::ui::Theme>();
    let blue = |c: [f32; 4]| c[..3] == tokens.glow_new[..3];
    assert!(blue(tokens.new_rim) && tokens.new_rim[3] == 1.0, "the rim: glow-new at border-select's alpha: {:?}", tokens.new_rim);
    assert_eq!(tokens.glow_new, [t.get_glow_new().red(), t.get_glow_new().green(), t.get_glow_new().blue(), 255].map(|v| f32::from(v) / 255.0));
    let plain = inst(&view, 1);
    assert_eq!(plain.band, tokens.new_rim, "the first frame: the blue rim");
    assert_eq!(plain.edge, [tokens.rim_w, 1.0, 0.0, 0.0], "border-select-w, whole, no glow yet (the breath starts from nothing)");
    assert_eq!(plain.glows & 1, 1, "the glow's colour is the new photos' blue");
    later(&app, &mut view, &gpu, new_glow::BREATH / 2);
    let at = new_glow::strength(new_glow::BREATH / 2).unwrap();
    let plain = inst(&view, 1);
    assert!((plain.edge[2] - tokens.glow * at.glow).abs() < 1e-6 && plain.edge[2] > 0.4, "half a breath: the glow swells: {:?}", plain.edge);
    assert!((plain.edge[1] - at.rim).abs() < 1e-6, "the rim fades: {:?}", plain.edge);
    let chosen = inst(&view, 2);
    assert_eq!((chosen.band, chosen.edge[2], chosen.glows & 1), (tokens.rim, tokens.glow, 0), "a chosen NEW tile: the white rim and glow, no blue");
    let rejected = inst(&view, 3);
    assert_eq!((rejected.band, rejected.edge[0]), (tokens.reject, tokens.identity_w), "a rejected NEW tile keeps its red frame");
    assert_eq!((rejected.edge[2], rejected.glows & 1), (plain.edge[2], 1), "with the blue glow round it");
    let current = inst(&view, 0);
    assert_eq!((current.edge[1], current.edge[2], current.glows & 1, current.outline_opacity), (0.0, plain.edge[2], 1, 1.0),
        "the current photo: the accent line, no band, the blue glow round it");
    assert!(view.picture().unwrap().wants_frame(&app, snapshot.revision, view.pos(&app) - TOP_PAD - f64::from(app.get_under_top())),
        "a glow alive asks for the next frame");
    for _ in 0..(new_glow::LIFE / 100) {
        later(&app, &mut view, &gpu, 100);
    }
    later(&app, &mut view, &gpu, 16);
    for rank in 0..4 {
        assert!(!view.photo_is_new(key(rank)), "tile {rank}: its mark ended with its glow");
        assert_eq!(inst(&view, rank).glows & 1, 0, "tile {rank}: no blue");
    }
    assert_eq!(inst(&view, 1).edge, [0.0; 4], "an ordinary tile: nothing stays");
    assert_eq!(inst(&view, 2).band, tokens.rim, "the chosen tile keeps its rim");
    assert_eq!(inst(&view, 3).edge, [tokens.identity_w, 1.0, 0.0, 0.0], "the rejected tile keeps its frame, no glow");
    assert!(view.photo_is_new(last), "a NEW photo out of the picture keeps its mark");
    let _ = view.key(&app, Key::End);
    // Its file is online-only here (`Readers::new(1)`): its glow plays when its last look, the empty tile, is drawn.
    draw_until(&app, &mut view, &gpu, "End brings the last photo into the picture and its glow plays", |v| {
        let (visible, _) = v.picture().unwrap().states();
        visible.contains(&399) && inst(v, 399 - visible.start).glows & 1 == 1
    });
    assert!(view.photo_is_new(last));
    for _ in 0..(new_glow::LIFE / 100) {
        later(&app, &mut view, &gpu, 100);
    }
    later(&app, &mut view, &gpu, 16);
    assert!(!view.photo_is_new(last), "and its mark ends after it");
    library(&app, false);
    view.frame(&app, None);
}

/// THE FRAME WHERE GLOWS END (the review of 30 November 2026, R1): it drops the photos whose glows ended from what was
/// found, and looks at no row of their folder again (a folder of 400 here; the owner's events reach about 5000); what
/// it keeps is what a fresh look at the marks finds.
///
/// FALSIFIER: `roll_new_glow.rs` `NewGlows::drop_ended`: find everything again on every end (its revision check made
/// `marks.revision() != moved + 1`).
#[test]
fn a_frame_where_glows_end_does_not_walk_their_folder_again() {
    let Some(gpu) = require_gpu() else { return };
    let app = boot(1280., 800.);
    let tree = Tree::new(vec!["Event".into()], 400, None);
    let (readers, up) = (Readers::new(1), uploader(&gpu.0));
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, 400, true);
    let snapshot = view.shown_snapshot().unwrap();
    let key = |rank: usize| snapshot.order.photos[rank];
    let last = key(399);
    mark_new(&view, &[key(1), key(2), last]);
    let inst = |view: &RollView, rank: usize| view.picture().unwrap().instances()[rank];
    draw_until(&app, &mut view, &gpu, "the two glows begin", |v| inst(v, 1).glows & 1 == 1 && inst(v, 2).glows & 1 == 1);
    for _ in 0..(new_glow::LIFE / 100 - 1) {
        later(&app, &mut view, &gpu, 100);
    }
    assert!(view.photo_is_new(key(1)) && view.photo_is_new(key(2)), "the two glows still run");
    let walked = view.picture().unwrap().new_glows().rows_walked;
    later(&app, &mut view, &gpu, 116);
    assert!(!view.photo_is_new(key(1)) && !view.photo_is_new(key(2)), "the two glows ended, their marks with them");
    assert!(view.photo_is_new(last), "the photo out of the picture keeps its mark");
    let glows = view.picture().unwrap().new_glows();
    assert_eq!(glows.rows_walked, walked, "the frame where they ended looked at no row of the folder");
    let marks = &view.session.as_ref().unwrap().model.new_marks;
    assert_eq!(glows.shown_keys(), new_glow::NewGlows::found_afresh(&snapshot, marks), "what it keeps is what a fresh look finds");
    assert_eq!(glows.shown_keys(), vec![last]);
    library(&app, false);
    view.frame(&app, None);
}

/// THE GLOW WAITS FOR ITS PICTURE (the owner, 30 November 2026, the review's O2: the 3 seconds must not play round an
/// empty tile): a NEW photo whose thumbnail has not landed keeps its mark, shows no glow and keeps no frame coming; its
/// glow begins at the frame its picture is first drawn. A NEW photo no picture will come for (its file online-only)
/// begins with its empty tile, its last look.
///
/// FALSIFIERS: `roll_new_glow.rs` `NewGlows::frame`: begin without `drawn_whole` (the held photo glows round its empty
/// tile); `roll_picture.rs`, the worker's drain: never send `pictureless` (the online-only photo never glows).
#[test]
fn a_new_photo_s_glow_waits_for_its_picture() {
    let Some(gpu) = require_gpu() else { return };
    let app = boot(1280., 800.);
    let tree = Tree::new(vec!["Event".into()], 12, None);
    let (readers, up) = (Readers::new(3), uploader(&gpu.0));
    up.hold.store(true, Ordering::SeqCst);
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, 12, true);
    let snapshot = view.shown_snapshot().unwrap();
    let rank = |row: u32| snapshot.order.photos.iter().position(|k| k.row == row).unwrap();
    // Row 3 is online-only (`Readers::new(3)`); row 4's picture is read and held at the upload.
    let (cloud, held) = (rank(3), rank(4));
    mark_new(&view, &[snapshot.order.photos[cloud], snapshot.order.photos[held]]);
    let inst = |view: &RollView, rank: usize| view.picture().unwrap().instances()[rank];
    draw_until(&app, &mut view, &gpu, "the online-only photo's glow begins", |v| inst(v, cloud).glows & 1 == 1);
    assert_eq!(inst(&view, cloud).state, 0, "round its empty tile: no picture will come");
    for _ in 0..20 {
        draw(&app, &mut view, &gpu);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(states(&view)[held], 0, "the held photo's picture has not landed");
    assert_eq!((inst(&view, held).glows & 1, inst(&view, held).edge), (0, [0.0; 4]), "no glow round its empty tile");
    for _ in 0..(new_glow::LIFE / 100 + 1) {
        later(&app, &mut view, &gpu, 100);
    }
    assert!(!view.photo_is_new(snapshot.order.photos[cloud]), "the online-only photo's glow has ended");
    assert!(view.photo_is_new(snapshot.order.photos[held]), "the waiting photo keeps its mark");
    assert!(!view.picture().unwrap().new_glows().alive(), "a waiting tile keeps no frame coming");
    up.hold.store(false, Ordering::SeqCst);
    draw_until(&app, &mut view, &gpu, "the held picture lands", |v| states(v)[held] != 0);
    let tile = inst(&view, held);
    assert_eq!((tile.glows & 1, tile.edge[1]), (1, 1.0), "its glow begins at the frame its picture is first drawn: {:?}", tile.edge);
    library(&app, false);
    view.frame(&app, None);
}

/// A GLOW RUNS ONCE (the review's O3): its start is kept beside the marks, so when the roll's picture is made again (as
/// a walk again, a drive refresh or the folder watcher's reset makes it) a running glow goes on where it stood, and a
/// glow that has ended never comes back, its mark ending at once if it comes again. The start is kept by the file name
/// without its extension, so it follows a RAW-only photo's mark to its JPG's name.
///
/// FALSIFIERS: `roll_new_glow.rs` `NewGlows::sync`: the kept starts not read (the glow starts again with the new
/// picture); `roll_model/arrivals.rs` `glow_name`: the whole file name (the renamed mark loses its start).
#[test]
fn a_running_glow_goes_on_when_the_picture_is_made_again() {
    use crate::roll_model::arrivals::{glow_name, NewMarks};
    use std::ffi::OsStr;
    let Some(gpu) = require_gpu() else { return };
    let app = boot(1280., 800.);
    let tree = Tree::new(vec!["Event".into()], 40, None);
    let (readers, up) = (Readers::new(1), uploader(&gpu.0));
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, 40, true);
    let snapshot = view.shown_snapshot().unwrap();
    let photo = snapshot.order.photos[1];
    mark_new(&view, &[photo]);
    let inst = |view: &RollView| view.picture().unwrap().instances()[1];
    draw_until(&app, &mut view, &gpu, "the glow begins", |v| inst(v).glows & 1 == 1);
    later(&app, &mut view, &gpu, 1500);
    let mid = inst(&view);
    assert!(mid.edge[1] > 0.0 && mid.edge[1] < 1.0, "half way: {:?}", mid.edge);
    let remake = |view: &mut RollView| {
        let picture = view.session.as_mut().unwrap().picture.take();
        if let Some(p) = picture { p.end(&mut view.returns); }
    };
    remake(&mut view);
    draw_until(&app, &mut view, &gpu, "the new picture draws the glow", |v| v.picture().is_some_and(|p| p.instances().len() > 1) && inst(v).glows & 1 == 1);
    assert_eq!(inst(&view).edge, mid.edge, "the glow goes on where it stood, not from its beginning");
    for _ in 0..16 {
        later(&app, &mut view, &gpu, 100);
    }
    assert!(!view.photo_is_new(photo), "it ended on time");
    remake(&mut view);
    mark_new(&view, &[photo]);
    for _ in 0..10 {
        draw(&app, &mut view, &gpu);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(view.picture().is_some_and(|p| p.instances().len() > 1), "the new picture is drawn");
    assert_eq!(inst(&view).glows & 1, 0, "an ended glow never comes back");
    assert!(!view.photo_is_new(photo), "its mark, come again, ends at once");
    // A RAW-only photo's mark is renamed to its JPG's when that arrives: its start is found by either name.
    let marks = NewMarks::default();
    let folder = Arc::new(PathBuf::from("X:/generated/Event"));
    marks.begin(&[(folder.clone(), glow_name(OsStr::new("p000005.nef")).to_owned(), 7)]);
    assert_eq!(marks.starts_in(&folder).unwrap().get(glow_name(OsStr::new("p000005.jpg"))), Some(&7));
    library(&app, false);
    view.frame(&app, None);
}

/// THE IDLE ROW: a NEW photo's glow asks for a frame at every tick from its first and for as long as it lives, then the
/// settled roll asks for none (`roll_idle_draw_tests.rs`'s clock).
///
/// FALSIFIERS: `roll_picture.rs` `draw_rims`: drop the glow's `animation_tick` (its ticks ask for nothing);
/// `roll_new_glow.rs` `NewGlows::end`: never remove the marks (the mark stays).
#[test]
fn a_new_photo_s_glow_asks_for_its_frames_then_the_roll_is_quiet() {
    use super::idle_draw::{asked, frame, Tracker};
    let Some(gpu) = require_gpu() else { return };
    let app = boot(1280., 800.);
    let tree = Tree::new(vec!["Event".into()], 12, None);
    let (readers, up) = (Readers::new(1), uploader(&gpu.0));
    let (redraw, requested) = std::sync::mpsc::sync_channel(1);
    let mut gear = gear(&readers, &up);
    gear.wake = Arc::new(move || { let _ = redraw.try_send(()); });
    let mut view = view_with(&app, &tree, Some(gear), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, 12, true);
    let snapshot = view.shown_snapshot().unwrap();
    view.session.as_mut().unwrap().current = Current::Photo(snapshot.order.photos[0]);
    let third = snapshot.order.photos[2];
    let tracker: Tracker = Box::pin(Default::default());
    mark_new(&view, &[third]);
    frame(&app, &mut view, &gpu, &tracker); // the frame the arrival asks for (`RollView::frame`'s request)
    // The thumbnail's terminal answer requests a redraw. Keep the mock clock
    // still until that redraw starts the glow, then let the animation drive it.
    let end = Instant::now() + Duration::from_secs(20);
    while !view.picture().unwrap().new_glows().alive() {
        requested.recv_timeout(end.saturating_duration_since(Instant::now()))
            .expect("the picture worker requests a frame for the waiting glow");
        frame(&app, &mut view, &gpu, &tracker);
    }
    let ticks = asked(&app, &mut view, &gpu, &tracker, (new_glow::LIFE / 16 + 60) as usize);
    let glowing = ticks.iter().take_while(|&&a| a).count();
    assert!(glowing as u64 >= new_glow::LIFE / 16 - 2, "the glow asks for its frames: {glowing} ticks");
    assert!(ticks[glowing..].iter().all(|&a| !a), "after it ends no tick asks: {ticks:?}");
    assert!(!view.photo_is_new(third), "its mark ended");
}

/// WHAT A FRAME COSTS WITH 200 NEW TILES IN THE PICTURE (the brief: "say in the report what a frame costs with 200 new
/// tiles in view"): one short run, the CPU and the GPU of a frame (the draw, then the device's fence), while the 200
/// glows breathe, beside a frame of the same picture scrolled a pixel (the whole picture drawn again, no glow).
/// `cargo test -p falcon-native --bins frame_cost_with_200_new_glows -- --ignored --nocapture`.
#[test]
#[ignore]
fn frame_cost_with_200_new_glows() {
    let gpu = device().expect("an offscreen GPU");
    let app = boot(2560., 1440.);
    let tree = Tree::new(vec!["Event".into()], 600, None);
    let (readers, up) = (Readers::new(1), uploader(&gpu.0));
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::SMALL);
    library(&app, true);
    until(&app, &mut view, 600, true);
    for _ in 0..40 { later(&app, &mut view, &gpu, 16); }
    let (visible, _) = view.picture().unwrap().states();
    let shown = view.shown_snapshot().unwrap();
    let keys: Vec<_> = shown.order.photos[visible.start..visible.start + 200.min(visible.len())].to_vec();
    assert_eq!(keys.len(), 200, "200 tiles in the picture ({} there)", visible.len());
    mark_new(&view, &keys);
    later(&app, &mut view, &gpu, 0);
    let timed = |view: &mut RollView, step: &mut dyn FnMut(&mut RollView)| {
        let mut ms = Vec::new();
        for _ in 0..30 {
            let t0 = Instant::now();
            step(view);
            gpu.0.poll(wgpu::PollType::wait_indefinitely()).expect("the frame's fence");
            ms.push(t0.elapsed().as_secs_f64() * 1e3);
        }
        ms.sort_by(f64::total_cmp);
        (ms[ms.len() / 2], ms[ms.len() - 1])
    };
    let glowing = timed(&mut view, &mut |v| later(&app, v, &gpu, 16));
    assert!(view.picture().unwrap().instances().iter().filter(|i| i.glows & 1 == 1).count() >= 200, "the glows were drawn");
    for _ in 0..(new_glow::LIFE / 16 + 10) { later(&app, &mut view, &gpu, 16); }
    let mut y = app.get_roll_band_y();
    let scrolled = timed(&mut view, &mut |v| { y += 1.0; app.set_roll_band_y(y); later(&app, v, &gpu, 16); });
    println!("NEWGLOW-COST {} tiles in the picture, 200 NEW: a frame while the glows breathe {:.2} ms (median; worst {:.2}); a frame scrolled a pixel, no glow, {:.2} ms (worst {:.2})",
        visible.len(), glowing.0, glowing.1, scrolled.0, scrolled.1);
    library(&app, false);
    view.frame(&app, None);
}

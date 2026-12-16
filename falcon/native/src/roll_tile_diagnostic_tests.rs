//! TILEFILL (2 December 2026): THE TILE DIAGNOSTIC COUNTS WHAT THE PERSON SEES. A timing run's Diagnostic logging said
//! "13 visible tiles empty for at least 5 s (... 13 upload pending ...)" three times in each minute of turning the
//! wheel in the Library; the owner: "fix them". The tiles were not empty. The diagnostic runs between the roll's tick
//! and its draw (`frame_control`: `RollView::thumbnail_diagnostics` after `library_bridge::frame_title`; the draw is
//! Slint's `BeforeRendering`), and it took a tile as shown only when the last picture stood at the roll's place of THIS
//! tick and came from the snapshot shown at THIS tick. While the roll moves, or a new order waits for its picture,
//! neither is ever so: every tile that stayed in view for five seconds was counted, its pixels long since offered
//! ("upload pending" is the thumbnail worker's word for a tile whose pixels it handed over). The diagnostic now reads
//! the last picture handed to the window, at its own place and from its own snapshot (`Picture::presented`).
//!
//! Each row runs one tick in the app's order: the roll's place moves (or a new snapshot is shown), the roll's `frame`,
//! the diagnostic's step (`RollView::diagnose_tiles`, what the app's tick runs), then the draw (`render`).
//!
//! FALSIFIERS (all three applied in one run, each row red for its own):
//! - A, `roll_picture_diagnostics.rs` `step`: place the presented picture's cells at the roll's place now
//!   (`viewport.start`) instead of the picture's own top: the moving row counts every tile in view.
//! - B, same: read the presented picture only while its snapshot is the one shown now (`revision ==`): the new order's
//!   row counts every tile in view.
//! - C, same: a tile drawn empty (state 0) counts as shown: the held uploads' row counts none.
use super::*;

/// One turn of the app's tick at 120 frames a second (the diagnostic's own clock; the five seconds are its own).
const TICK: Duration = Duration::from_millis(8);
const PHOTOS: usize = 600;

/// A roll of 600 photos at its middle: the window, the roll, its readers and uploader (kept alive with it).
fn middle(gpu: Gpu) -> (Gpu, ui::MainWindow, RollView, ReaderOwner, Uploader) {
    let app = boot(1280., 800.);
    let tree = Tree::new(vec!["Event".into()], PHOTOS, None);
    let (readers, up) = (Readers::new(0), uploader(&gpu.0));
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, PHOTOS, true);
    app.invoke_roll_seek(0.5);
    view.frame(&app, Some(Path::new("R")));
    flush();
    (gpu, app, view, readers, up)
}

/// `middle`, with every tile the picture covers between 12 px above and 12 px below the middle drawn with its picture.
fn primed(gpu: Gpu) -> (Gpu, ui::MainWindow, RollView, ReaderOwner, Uploader, f32) {
    let (gpu, app, mut view, readers, up) = middle(gpu);
    let band = app.get_roll_band_y();
    for y in [band - 12., band + 12., band] {
        app.set_roll_band_y(y);
        draw_until(&app, &mut view, &gpu, "every tile in the picture shows its picture", |v| {
            let s = states(v);
            !s.is_empty() && s.iter().all(|&s| s != 0)
        });
    }
    (gpu, app, view, readers, up, band)
}

/// One tick in the app's order, with `change` done first (the roll's place moved, a new order shown); returns the
/// tiles the diagnostic counts empty at that tick.
fn tick(app: &ui::MainWindow, view: &mut RollView, gpu: &Gpu, now: Instant, change: impl FnOnce(&ui::MainWindow, &mut RollView)) -> usize {
    view.frame(app, Some(Path::new("R")));
    change(app, view);
    view.diagnose_tiles(app, now, true);
    let counted = view.tile_diagnostics.tracked().len();
    view.render(app, Some((&gpu.0, &gpu.1, &gpu.2)));
    counted
}

/// THE ROW: the wheel turning one way and back for six seconds (750 ticks of half a pixel, the direction changing
/// every 24): no tile that shows its picture is counted empty at any tick.
#[test]
fn while_the_roll_moves_a_tile_that_shows_its_picture_is_not_counted_empty() {
    let Some(gpu) = require_gpu() else { return };
    let (gpu, app, mut view, _readers, _up, band) = primed(gpu);
    let (mut now, mut y, mut step, mut most) = (Instant::now(), band, 0.5_f32, 0);
    for t in 0..750 {
        if t % 24 == 12 {
            step = -step;
        }
        y += step;
        now += TICK;
        most = most.max(tick(&app, &mut view, &gpu, now, |app, _| app.set_roll_band_y(y)));
    }
    let shown = states(&view);
    assert!(!shown.is_empty() && shown.iter().all(|&s| s != 0), "every tile in the picture still shows its picture");
    eprintln!("moving: at most {most} tiles counted empty at one tick, of {} in the picture", shown.len());
    assert_eq!(most, 0, "tiles counted empty at one tick while every tile showed its picture");
}

/// A new order shown under a still roll at every tick (as while photos' dates settle a capture-date order), each drawn
/// a moment later: no tile that shows its picture is counted empty.
#[test]
fn while_a_new_order_waits_for_its_picture_a_tile_that_shows_its_picture_is_not_counted_empty() {
    let Some(gpu) = require_gpu() else { return };
    let (gpu, app, mut view, _readers, _up, _) = primed(gpu);
    let (mut now, mut most) = (Instant::now(), 0);
    for t in 0..100_u64 {
        now += TICK;
        most = most.max(tick(&app, &mut view, &gpu, now, |_, view| {
            let s = view.session.as_mut().unwrap();
            let old = s.shown.clone().unwrap();
            let revision = old.revision + 1000 + t;
            s.shown = Some(Arc::new(RollSnapshot { revision, ..(*old).clone() }));
            assert_ne!(view.picture().unwrap().presented_revision(), Some(revision), "the new order is not drawn yet");
        }));
    }
    let shown = states(&view);
    assert!(!shown.is_empty() && shown.iter().all(|&s| s != 0), "every tile in the picture still shows its picture");
    eprintln!("new order: at most {most} tiles counted empty at one tick, of {} in the picture", shown.len());
    assert_eq!(most, 0, "tiles counted empty at one tick while every tile showed its picture");
}

/// The diagnostic still sees an empty tile: the roll moved five screens down with the upload thread held (the tiles'
/// pixels are read and wait to be sent to the graphics card), the tiles counted empty are exactly the tiles the last
/// picture drew empty.
#[test]
fn a_tile_drawn_empty_is_counted_empty() {
    let Some(gpu) = require_gpu() else { return };
    let (gpu, app, mut view, _readers, up, band) = primed(gpu);
    let before = view.picture().unwrap().states().0;
    up.hold.store(true, Ordering::Release);
    app.set_roll_band_y(band - 5. * app.get_roll_view_h());
    for _ in 0..10 {
        draw(&app, &mut view, &gpu);
        std::thread::sleep(Duration::from_millis(5));
    }
    view.frame(&app, Some(Path::new("R")));
    view.diagnose_tiles(&app, Instant::now(), true);
    let counted = view.tile_diagnostics.tracked();
    let (ranks, drawn) = view.picture().unwrap().states();
    assert!(ranks.start >= before.end, "the roll moved past the tiles it showed: {before:?} then {ranks:?}");
    let snapshot = view.session.as_ref().unwrap().shown.clone().unwrap();
    let empty: HashSet<PhotoKey> = ranks.zip(drawn).filter(|&(_, s)| s == 0).map(|(rank, _)| snapshot.order.photos[rank]).collect();
    up.hold.store(false, Ordering::Release);
    assert!(!empty.is_empty(), "the held uploads leave tiles empty");
    eprintln!("held uploads: {} tiles counted empty, {} drawn empty", counted.len(), empty.len());
    assert_eq!(counted, empty, "the tiles counted empty are the tiles drawn empty");
}

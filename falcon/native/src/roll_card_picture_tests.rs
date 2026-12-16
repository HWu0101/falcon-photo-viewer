//! The real picture worker, scheduler, session store, atlas uploads and card scene on synthetic records.
use super::*;
use crate::{roll_model::{card_picture_fixture::Fixture, TimelineLevel}, roll_picture::{Picture, View}};
use falcon_gpu::roll::Tier;

#[derive(Default)]
struct Calls {
    heads: Mutex<Vec<usize>>,
    pixels: Mutex<Vec<(usize, [u32; 2])>>,
    forbidden: AtomicUsize,
}
impl Calls {
    fn local(&self, row: usize) {
        if row >= 32 { self.forbidden.fetch_add(1, Ordering::SeqCst); }
        assert!(row < 32, "cloud-only fixture was opened");
    }
}
fn card_gear(up: &Uploader, calls: &Arc<Calls>) -> Gear {
    let calls = calls.clone();
    Gear { upload: up.door.clone(), colour: Box::new(|| (Gamut::Srgb, 0)), wake: Arc::new(|| {}),
        stops: Some(up.stops.clone()), service: Arc::new(move |_, gamut, profile| {
            let (head, pixels) = (calls.clone(), calls.clone());
            ThumbService::with(DriveScheduler::new(VolumeKind::InternalSsd, 1, 1), gamut, profile,
                Arc::new(move |path, _| {
                    let row = row_of(path); head.local(row); head.heads.lock().unwrap().push(row);
                    falcon_decode::head::HeadFacts { date: falcon_decode::head::DateState::KnownAbsent,
                        orientation: Some(1), stored_dims: Some((6000, 4000)), ..Default::default() }
                }), Arc::new(|path| path.extension().is_some() && row_of(path) >= 32),
                Arc::new(move |job, emit| {
                    let row = job.key.row as usize; pixels.local(row);
                    let size = job.class_size(); pixels.pixels.lock().unwrap().push((row, size));
                    if emit(State::Soft, flat(SOFT, 30, 20)) {
                        emit(State::Sharp, flat([40 + (row % 16) as u8 * 10, 60, 200, 255], size[0], (f64::from(size[0])*2.0/3.0).round() as u32));
                    }
                    Ok(())
                }), Arc::new(|_| crate::review_peek::ReviewPeek::Absent))
        }) }
}
fn card_view(snapshot: &RollSnapshot, rank: usize, scale: f64) -> View {
    let cell = snapshot.layout.tile_rect(rank).unwrap();
    View { pos: TOP_PAD + cell.y, width: 900., height: cell.h, reach: 0., scale }
}
fn card_draw(app: &ui::MainWindow, picture: &mut Picture, gpu: &Gpu, snapshot: &Arc<RollSnapshot>, rank: usize, scale: f64, returns: &mut Vec<UploadWork>) {
    let current = PhotoKey { folder: 0, row: 15 };
    picture.draw(app, &gpu.0, &gpu.1, &gpu.2, snapshot, card_view(snapshot, rank, scale),
        Some(current), Some(current), (Gamut::Srgb, 0), returns);
    while picture.facts().is_some() {}
}
fn card_ready(app: &ui::MainWindow, picture: &mut Picture, gpu: &Gpu, snapshot: &Arc<RollSnapshot>, rank: usize, scale: f64, returns: &mut Vec<UploadWork>) {
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        card_draw(app, picture, gpu, snapshot, rank, scale, returns);
        if !picture.instances().is_empty() && picture.instances().iter().all(|i| i.state == 2) { break; }
        assert!(Instant::now() < end, "the synthetic card never became sharp");
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn card_store_bytes(picture: &Picture, snapshot: &RollSnapshot, label: &str) {
    let mut store = picture.kept.lock().unwrap();
    let mut packed = 0;
    let mut charged = 0;
    for (&photo, instance) in snapshot.card_groups().unwrap().groups[3].covers.iter().zip(picture.instances()) {
        let size = [instance.photo[2].ceil() as u32, instance.photo[3].ceil() as u32];
        let key = crate::roll_thumbs::kept::Key::new(snapshot, photo, Tier::ALL[instance.tier as usize], size, Gamut::Srgb, 0, &Default::default());
        let (source, state, image) = store.best(&key, size, true, false).expect("the visible card has retained pixels");
        assert_eq!(state, State::Sharp, "the retained class covers the actual card partition");
        assert_eq!(image.width.max(image.height), source.class().side());
        let bytes = image.bytes();
        let charge = bytes + crate::roll_thumbs::kept::OVERHEAD;
        packed += bytes; charged += charge;
        eprintln!("B43_CARD_IMAGE kind={label} row={} size={}x{} packed_bytes={bytes} charged_bytes={charge}", photo.row, image.width, image.height);
    }
    eprintln!("B43_CARD_TOTAL kind={label} packed_bytes={packed} charged_bytes={charged}");
}

/// The tile path copies the real rendered glyph pixel for pixel over the same fill. Resample
/// that composite in premultiplied space, then return the imported texture's straight RGBA.
/// This remains valid for glass: interpolating straight RGB directly would change the edges.
fn resampled_cloud_reference(tile: &[[u8; 4]], source_side: usize, destination_side: usize) -> Vec<[u8; 4]> {
    (0..destination_side * destination_side).map(|at| {
        let coordinate = |n: usize| ((n as f32 + 0.5) * source_side as f32 / destination_side as f32 - 0.5).clamp(0., (source_side - 1) as f32);
        let (x, y) = (coordinate(at % destination_side), coordinate(at / destination_side));
        let (left, top) = (x.floor() as usize, y.floor() as usize);
        let (right, bottom) = ((left + 1).min(source_side - 1), (top + 1).min(source_side - 1));
        let (fx, fy) = (x.fract(), y.fract());
        let mut colour = [0.; 4];
        for (px, py, weight) in [(left, top, (1. - fx) * (1. - fy)), (right, top, fx * (1. - fy)),
            (left, bottom, (1. - fx) * fy), (right, bottom, fx * fy)] {
            let sample = tile[py * source_side + px];
            let alpha = f32::from(sample[3]) / 255.;
            for c in 0..3 { colour[c] += f32::from(sample[c]) * alpha * weight; }
            colour[3] += f32::from(sample[3]) * weight;
        }
        let alpha = colour[3] / 255.;
        std::array::from_fn(|c| if c == 3 { colour[c].round() as u8 } else { (colour[c] / alpha.max(0.000001)).round() as u8 })
    }).collect()
}

/// Falsifiers: enumerate group members instead of covers, ask prefetch before visible pictures,
/// use the full year rectangle for all jobs, reset the session store on a cut change, fail to
/// refresh a marked cover, or route a group's outline by its chosen cover instead of membership.
#[test]
fn b43_card_picture_visible_reads_marks_return_hits_and_budget() {
    let Some(gpu) = require_gpu() else { return };
    let app = boot(900., 700.);
    let up = uploader(&gpu.0);
    let calls = Arc::new(Calls::default());
    let mut fixture = Fixture::new(900.);
    let years = fixture.snapshot(TimelineLevel::Years);
    let mut picture = Picture::new(&gpu.0, crate::read_scheduler::SessionDrive::new(PathBuf::from("R")), &card_gear(&up, &calls)).unwrap();
    picture.set_budget(4 << 20);
    let mut returns = Vec::new();
    card_ready(&app, &mut picture, &gpu, &years, 3, 1., &mut returns);
    assert_eq!(picture.states().0, 3..4, "one visible year card");
    assert_eq!(picture.instances().iter().map(|i| i.tier).collect::<Vec<_>>(), [3, 1, 1]);
    assert!(picture.instances().iter().all(|i| i.current == 1 && i.marks == 0), "the noncover current photo outlines the whole card");
    assert_eq!(&calls.heads.lock().unwrap()[..3], &[12, 13, 14], "all visible covers precede prefetch heads");
    let decoded = calls.pixels.lock().unwrap().clone();
    assert!(decoded.iter().all(|(row, _)| row % 4 < 3), "the fourth photo is never a pixel request");
    for expected in [(12, [1024, 1024]), (13, [256, 256]), (14, [256, 256])] {
        assert!(decoded.contains(&expected), "cover requests use whole-picture resolution classes: {expected:?}");
    }
    assert_eq!(decoded.iter().collect::<HashSet<_>>().len(), decoded.len(), "each photo/class is decoded once");
    let changed = fixture.mark(15, 8 | 5);
    assert_eq!(changed.card_groups().unwrap().groups[3].covers[0].row, 15);
    card_ready(&app, &mut picture, &gpu, &changed, 3, 1., &mut returns);
    assert!(calls.pixels.lock().unwrap().contains(&(15, [1024, 1024])), "the new marked cover reaches the real worker");
    let cell = picture.instances()[0].cell;
    assert_eq!(pixel(&gpu, picture.target().unwrap(), (cell[0] + 200.) as u32, 100), [190, 60, 200, 255], "the new cover's pixels reach the scene");
    card_store_bytes(&picture, &changed, "year");
    let months = fixture.snapshot(TimelineLevel::Months);
    card_ready(&app, &mut picture, &gpu, &months, 3, 1., &mut returns);
    card_store_bytes(&picture, &months, "month");
    let years = fixture.snapshot(TimelineLevel::Years);
    let before = calls.pixels.lock().unwrap().iter().filter(|(row, _)| years.card_groups().unwrap().groups[3].covers.iter().any(|k| k.row as usize == *row)).count();
    card_draw(&app, &mut picture, &gpu, &years, 3, 1., &mut returns);
    assert_eq!(picture.instances().iter().map(|i| i.state).collect::<Vec<_>>(), [2, 2, 2], "the first returning frame restores all year covers from the session store");
    let after = calls.pixels.lock().unwrap().iter().filter(|(row, _)| years.card_groups().unwrap().groups[3].covers.iter().any(|k| k.row as usize == *row)).count();
    assert_eq!(before, after, "the returning visible covers cause no decode");
    card_ready(&app, &mut picture, &gpu, &years, 3, 1.5, &mut returns);
    card_store_bytes(&picture, &years, "year150");
    card_ready(&app, &mut picture, &gpu, &months, 3, 1.5, &mut returns);
    card_store_bytes(&picture, &months, "month150");
    picture.test_facts(Default::default()); // worker acknowledgement after its preceding requests
    let (entries, packed, charged) = picture.kept.lock().unwrap().stats();
    assert!(entries >= 4 && packed > 0);
    assert_eq!(charged, packed + entries * crate::roll_thumbs::kept::OVERHEAD);
    assert!(charged <= 4 << 20);
    eprintln!("B43_CARD_STORE entries={entries} packed_bytes={packed} charged_bytes={charged} limit={}", 4 << 20);
    picture.set_budget(2048);
    picture.test_facts(Default::default()); // FIFO acknowledgement of the budget change
    let (_, _, trimmed) = picture.kept.lock().unwrap().stats();
    assert!(trimmed <= 2048, "the real worker honours a reduced session budget");
    eprintln!("B43_CARD_STORE trimmed_bytes={trimmed} limit=2048");
    assert_eq!(calls.forbidden.load(Ordering::SeqCst), 0, "neither panic-on-cloud reader was entered");
    picture.end(&mut returns);
}

/// Falsifiers: demand a cover for the all-cloud group, omit the real glyph atlas on an empty
/// card, keep the tile's 22 px cloud box, or lose the cloud state while changing scale/look.
#[test]
fn b43_cloud_card_real_artwork_both_looks_and_scales_without_reads() {
    let Some(gpu) = require_gpu() else { return };
    let app = boot(900., 700.);
    let up = uploader(&gpu.0);
    let calls = Arc::new(Calls::default());
    let mut fixture = Fixture::new(900.);
    let mut picture = Picture::new(&gpu.0, crate::read_scheduler::SessionDrive::new(PathBuf::from("R")), &card_gear(&up, &calls)).unwrap();
    let mut returns = Vec::new();
    for glass in [false, true] {
        app.set_glass_on(glass);
        app.set_output_gamut(Gamut::DciP3.to_i32());
        crate::apply_theme_transform(&app);
        for scale in [1.0f32, 1.5] {
            app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
            app.window().set_size(slint::LogicalSize::new(900., 700.));
            flush();
            for level in [TimelineLevel::Months, TimelineLevel::Years] {
                let snapshot = fixture.snapshot(level);
                let group = &snapshot.card_groups().unwrap().groups[8];
                assert!(group.only_cloud && group.covers.is_empty());
                card_draw(&app, &mut picture, &gpu, &snapshot, 8, scale.into(), &mut returns);
                assert_eq!(picture.instances().len(), 1, "one empty parent, including in Years");
                let i = picture.instances()[0];
                assert_eq!((i.state, i.date_state, i.marks), (0, 2, 0));
                let (left, top) = ((i.cell[0] + (i.cell[2] - 30. * scale) * 0.5).floor() as u32,
                    (i.cell[1] + (i.cell[3] - 30. * scale) * 0.5).floor() as u32);
                let artwork = pixels(&gpu, picture.target().unwrap(), left, top, (30. * scale) as u32, (30. * scale) as u32);
                let tiles = fixture.snapshot(TimelineLevel::AllPhotos);
                card_draw(&app, &mut picture, &gpu, &tiles, 32, scale.into(), &mut returns);
                let tile = picture.instances()[32 - picture.states().0.start];
                assert_eq!(tile.date_state, 2);
                let source_side = (22. * scale).ceil() as u32;
                let (tile_left, tile_top) = ((tile.cell[0] + (tile.cell[2] - 22. * scale) * 0.5).floor() as u32,
                    (tile.cell[1] + (tile.cell[3] - 22. * scale) * 0.5).floor() as u32);
                let source = pixels(&gpu, picture.target().unwrap(), tile_left, tile_top, source_side, source_side);
                let backdrop = pixel(&gpu, picture.target().unwrap(), tile_left - 5, tile_top);
                assert!(source.iter().any(|p| p.iter().zip(backdrop).any(|(a,b)| a.abs_diff(b) > 4)), "the real tile oracle contains the cloud drawing");
                let expected = resampled_cloud_reference(&source, source_side as usize, (30. * scale) as usize);
                let worst = artwork.iter().zip(&expected).flat_map(|(actual, expected)| actual.iter().zip(expected).map(|(a,b)| a.abs_diff(*b))).max().unwrap();
                assert!(worst <= 4, "30 px card cloud differs from the resampled real 22 px tile cloud by {worst}/255: {glass}/{scale}/{level:?}");
            }
        }
    }
    picture.end(&mut returns);
    let end = Instant::now() + Duration::from_secs(3);
    while up.stops.lock().unwrap().iter().any(|s| !s.ended()) {
        assert!(Instant::now() < end, "cloud card worker did not stop");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(calls.forbidden.load(Ordering::SeqCst), 0, "neither cloud head nor cloud decode reader was entered");
}

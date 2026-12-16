use super::*;
const PREVIEW: [u32; 2] = [864, 576];

/// An expired hover cannot deliver its slow answer after the new one. Omitting the
/// generation check or retaining the second queued hover on leave exposes the old bytes.
#[test]
fn review62_hover_replaces_one_request_and_cancels_on_leave() {
    let shown = listing(Path::new("62"), &[0, 1, 2]);
    let rows = rows(&shown, 0..3);
    let (started, entering) = std::sync::mpsc::channel();
    let (release, gate) = std::sync::mpsc::channel();
    let gate = Mutex::new(gate);
    let reads = Arc::new(Mutex::new(Vec::new()));
    let seen = reads.clone();
    let mut panel = PanelPictures::new(drive(), store(), Default::default(), Arc::new(|| {}));
    panel.with_hover_reader(Arc::new(move |shot, _, _, _, _| {
        let n: u8 = shot.name.parse().unwrap();
        seen.lock().unwrap().push(n);
        if n == 0 {
            started.send(()).unwrap();
            gate.lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(8))
                .unwrap();
        }
        Ok(flat([n, 17, 18, 255], 64, 32))
    }));
    let mut hover = |row| panel.hover(&shown, row, PREVIEW, OUTPUT, &Default::default());
    assert!(pixels_of(&hover(None)).is_none());
    hover(Some(&rows[0]));
    entering.recv_timeout(Duration::from_secs(8)).unwrap();
    hover(Some(&rows[1]));
    hover(None);
    hover(Some(&rows[2]));
    release.send(()).unwrap();
    let pixels = settled(|| pixels_of(&hover(Some(&rows[2]))));
    assert_eq!(&pixels.as_bytes()[..4], &[2, 17, 18, 255]);
    assert_eq!(*reads.lock().unwrap(), [0, 2]);
    assert!(pixels_of(&hover(None)).is_none());
}

/// Removing the cloud gate lets the hover read a placeholder. Reusing a stale
/// listing's row index reads a different file with the same position.
#[test]
fn review62_hover_cloud_starts_no_pixel_read() {
    let shown = listing(Path::new("62"), &[8]);
    let target = shown.review_row(0).unwrap();
    let entered = Arc::new(AtomicUsize::new(0));
    let read = entered.clone();
    let mut panel = PanelPictures::with_reader(
        drive(),
        store(),
        Arc::new(|| {}),
        Arc::new(|_| true),
        Arc::new(|_, _, _, _, _| panic!("cloud tile decode entered")),
    );
    panel.with_hover_reader(Arc::new(move |_, _, _, _, _| {
        read.fetch_add(1, Ordering::SeqCst);
        Err("cloud preview decode entered".into())
    }));
    settled(|| {
        matches!(
            panel.hover(&shown, Some(&target), PREVIEW, OUTPUT, &Default::default()),
            PanelImage::CloudOnly
        )
        .then_some(())
    });
    assert_eq!(entered.load(Ordering::SeqCst), 0);
}

/// Putting hover in speculative preparation lets a queued Rest read get ahead; giving
/// it Clicked priority takes the drive before the explicit photo opening that came later.
#[test]
fn review62_hover_waits_for_an_open_and_precedes_preparation() {
    use crate::read_scheduler::{ReadClass, ReadScheduler};
    let shared = drive();
    let log = Arc::new(Mutex::new(Vec::new()));
    let (started, wait_start) = std::sync::mpsc::channel();
    let (send, wait) = std::sync::mpsc::channel();
    let wait = Mutex::new(wait);
    let (done, _rx) = std::sync::mpsc::channel();
    let recorded = log.clone();
    let reads = ReadScheduler::on(
        shared.clone(),
        move |n: &usize| {
            if *n == 0 {
                started.send(()).unwrap();
                wait.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(8))
                    .unwrap();
            } else {
                recorded.lock().unwrap().push(*n);
            }
        },
        |_| false,
        done,
    );
    reads.submit(0, ReadClass::Clicked, 0, 0, vec![]);
    wait_start.recv_timeout(Duration::from_secs(8)).unwrap();
    let shown = listing(Path::new("62"), &[2]);
    let row = shown.review_row(0).unwrap();
    let mut panel = PanelPictures::with_reader(
        shared,
        store(),
        Arc::new(|| {}),
        Arc::new(|_| false),
        Arc::new(|_, _, _, _, _| panic!("unexpected tile request")),
    );
    let recorded = log.clone();
    panel.with_hover_reader(Arc::new(move |_, _, _, _, _| {
        recorded.lock().unwrap().push(2);
        Ok(flat(SHARP, 36, 24))
    }));
    reads.submit(3, ReadClass::Rest, 0, 0, vec![]);
    panel.hover(&shown, Some(&row), PREVIEW, OUTPUT, &Default::default());
    reads.submit(1, ReadClass::Clicked, 0, 0, vec![]);
    send.send(()).unwrap();
    settled(|| (log.lock().unwrap().len() == 3).then_some(()));
    assert_eq!(*log.lock().unwrap(), [1, 2, 3]);
}

/// Omitting either the output transform or the pending turn differs from the Fast
/// photo-view rendition of this asymmetric generated picture.
#[test]
fn review62_hover_fast_pixels_keep_colour_and_turn() {
    let files = SampleDirectory::new(1);
    let (_model, shown) = turned_listing(&files);
    let row = shown.review_row(0).unwrap();
    let photo = row.photo();
    let shot = photo
        .node()
        .record
        .shot(&photo.node().path, photo.key().row as usize);
    let mut expected =
        falcon_decode::browse_frame_rgba(&shot, PREVIEW[0], true, falcon_decode::Lane::Fast)
            .unwrap();
    let gamut = falcon_decode::frame_source_gamut(&shot, expected.source);
    falcon_color::transform_rgba(&mut expected.rgba, gamut, Gamut::DisplayP3);
    let (bytes, w, h) = falcon_decode::rotate_rgba(&expected.rgba, expected.w, expected.h, 1);
    let mut panel = PanelPictures::new(drive(), store(), Default::default(), Arc::new(|| {}));
    let result = settled(|| {
        pixels_of(&panel.hover(
            &shown,
            Some(&row),
            PREVIEW,
            (Gamut::DisplayP3, 1),
            &Default::default(),
        ))
    });
    assert_eq!((result.width(), result.height()), (w, h));
    assert!(
        result.as_bytes() == bytes,
        "large preview differs from the oriented Fast picture"
    );
    from_mounted_roll();
}

/// Routing the large picture through the parked photo view, or leaving a panel request
/// live after the Library is left, breaks the public entry's session lifetime.
fn from_mounted_roll() {
    let Some(gpu) = require_gpu() else { return };
    let files = SampleDirectory::new(3);
    let app = boot(900., 620.);
    let up = uploader(&gpu.0);
    let drive = drive();
    let shared = drive.clone();
    let gear = Gear {
        service: Arc::new(move |_, gamut, key| ThumbService::new(shared.clone(), gamut, key)),
        ..real_gear(&up)
    };
    let mut view = RollView::with(
        &app,
        Box::new(|path, w, h| {
            RollModel::start(
                Arc::new(falcon_decode::walk::DiskLister),
                path,
                app_walk_config(),
                w,
                h,
            )
        }),
        Some(gear),
    );
    library(&app, true);
    let row = settled(|| {
        view.frame(&app, Some(&files.0));
        view.render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
        view.shown_snapshot()?.review_row(1)
    });
    assert!(!view.panel_hover_loading());
    let image = settled(|| {
        view.frame(&app, Some(&files.0));
        view.render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
        let picture = view.panel_hover(Some(&row), PREVIEW);
        if view.panel_hover_loading() {
            None
        } else {
            pixels_of(&picture)
        }
    });
    assert!(image.width() >= TILE[0]);
    // The accepted open goes through a separate production worker. Removing its actual
    // boundary hook leaves this request queued even if the scheduler's Clicked class wins.
    let shown = view.shown_snapshot().unwrap();
    let (entered, started) = std::sync::mpsc::channel();
    let (release, waiting) = std::sync::mpsc::channel();
    let waiting = Mutex::new(waiting);
    let (done, _rx) = std::sync::mpsc::channel();
    let block = crate::read_scheduler::ReadScheduler::on(drive, move |_: &usize| {
        entered.send(()).unwrap();
        let _ = waiting.lock().unwrap().recv_timeout(Duration::from_secs(10));
    }, |_| false, done);
    block.submit(0, crate::read_scheduler::ReadClass::Clicked, 0, 0, vec![]);
    started.recv_timeout(Duration::from_secs(8)).unwrap();
    let next = shown.review_row(2).unwrap();
    view.panel_hover(Some(&next), PREVIEW);
    assert!(view.panel_hover_loading());
    let view_cell = std::cell::RefCell::new(view);
    let mut opening = crate::library_open::OpenSession::for_counter_test();
    let scans = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = scans.clone();
    view_cell.borrow().wire_panel_open(&mut opening, std::rc::Rc::new(move || count.set(count.get() + 1)));
    let mut view = view_cell.borrow_mut();
    assert!(opening.open_at_rank(shown, 0).unwrap());
    assert_eq!(scans.get(), 1);
    assert!(!view.picture().unwrap().panel_hover_loading(), "opening must withdraw the queued hover even while the roll is borrowed");
    assert!(matches!(view.panel_hover(Some(&next), PREVIEW), PanelImage::Pending));
    assert!(!view.panel_hover_loading(), "the last pointer rest cannot restart during the open");
    release.send(()).unwrap();
    library(&app, false);
    view.frame(&app, Some(&files.0));
    assert!(matches!(
        view.panel_hover(Some(&row), PREVIEW),
        PanelImage::Pending
    ));
    assert!(!view.panel_hover_loading());
    assert!(pixels_of(&view.panel_hover(None, PREVIEW)).is_none());
    assert!(!view.panel_hover_loading());
}

/// Removing the retained-first lookup leaves a blank preview until the new Fast job
/// finishes. A cold hover starts only that full job.
#[test]
fn review62_hover_shows_kept_pixels_during_a_slow_full_read() {
    let files = SampleDirectory::new(1);
    let shown = listing(&files.0, &[0]);
    let target = shown.review_row(0).unwrap();
    let shared = drive();
    let kept = store();
    prepare_largest(&shown, kept.clone(), shared.clone(), Duration::ZERO);
    let mut panel = PanelPictures::new(shared, kept, Default::default(), Arc::new(|| {}));
    let (released, gate) = std::sync::mpsc::channel();
    let gate = Mutex::new(gate);
    let (entered, wait_start) = std::sync::mpsc::channel();
    panel.with_hover_reader(Arc::new(move |_, _, _, _, _| {
        entered.send(()).unwrap();
        let _ = gate.lock().unwrap().recv_timeout(Duration::from_secs(8));
        Ok(flat(SHARP, 173, 91))
    }));
    let first = panel.hover(&shown, Some(&target), PREVIEW, OUTPUT, &Default::default());
    wait_start.recv_timeout(Duration::from_secs(5)).unwrap();
    let early = if let PanelImage::Ready(image) = first {
        image.size().width
    } else {
        settled(|| {
            pixels_of(&panel.hover(&shown, Some(&target), PREVIEW, OUTPUT, &Default::default()))
                .filter(|p| p.width() != 173)
                .map(|p| p.width())
        })
    };
    assert!(early > 173);
    released.send(()).unwrap();
    let full = settled(|| {
        pixels_of(&panel.hover(&shown, Some(&target), PREVIEW, OUTPUT, &Default::default()))
            .filter(|p| p.width() == 173)
    });
    assert_eq!(&full.as_bytes()[..4], &SHARP);
}

/// Ask the real roll service for its largest tier, with the same local source and the
/// same single-reader width as the hover comparison. Delay one first file read for the
/// generated slow-drive case; the SSD case uses the physical local file directly.
fn prepare_largest(
    shown: &Arc<RollSnapshot>,
    storage: kept::Shared,
    shared: DriveScheduler,
    delay: Duration,
) -> Frame {
    use crate::roll_thumbs::{Demand, ViewRequest};
    use falcon_gpu::{
        roll::Tier,
        roll_pages::{PageSpec, SlotAllocator},
    };
    let tier = *Tier::ALL.last().unwrap();
    let key = shown.order.photos[0];
    let size = [tier.side(); 2];
    let mut roll = ThumbService::new(shared, OUTPUT.0, OUTPUT.1);
    roll.store = storage;
    roll.open_heads_with(Arc::new(move |path, role, file| {
        std::thread::sleep(delay);
        falcon_decode::head::read_open_file_facts(path, role, file)
    }));
    let mut slots = SlotAllocator::new(1);
    roll.request_pictures(
        shown,
        &mut slots,
        ViewRequest {
            visible: 0..1,
            device_size: size,
            pages: PageSpec {
                tier,
                side: tier.side(),
                layers: 1,
                budget_bytes: u64::from(tier.side()).pow(2) * 4,
            },
            output: OUTPUT.0,
            colour_key: OUTPUT.1,
        },
        &[Demand {
            key,
            rank: 0,
            visible: true,
            size,
            tier,
        }],
    );
    settled(|| {
        let mut picture = None;
        roll.drain(&slots, |r| {
            if r.state == State::Sharp {
                picture = r.frame;
            }
        });
        picture
    })
}

#[test]
#[ignore = "generated local and seek-delayed hover measurements"]
fn review62_hover_picture_ways() {
    let files = SampleDirectory::new(1);
    let internal_ssd = u8::from(matches!(
        crate::support::volume::volume_kind(&files.0),
        VolumeKind::InternalSsd
    ));
    let shown = listing(&files.0, &[0]);
    let target = shown.review_row(0).unwrap();
    let photo = target.photo();
    let shot = photo
        .node()
        .record
        .shot(&photo.node().path, photo.key().row as usize);
    let expected = crate::roll_panel::hover_frame(&shot, PREVIEW, OUTPUT.0, true, 0).unwrap();
    let expected_width = expected.w;
    let preview_bytes = expected.rgba.len();
    drop(expected);
    for delay_ms in [0_u64, 25] {
        let delay = Duration::from_millis(delay_ms);
        for way in 0..3 {
            let mut first = Vec::new();
            let mut full = Vec::new();
            for _ in 0..7 {
                let shared = drive();
                let storage = store();
                // 0 = full only. 1 = fetch largest after hover. 2 = largest already kept.
                if way == 2 {
                    prepare_largest(&shown, storage.clone(), shared.clone(), delay);
                }
                let mut panel = PanelPictures::new(
                    shared.clone(),
                    storage.clone(),
                    Default::default(),
                    Arc::new(|| {}),
                );
                panel.with_hover_reader(Arc::new(move |shot, px, gamut, auto, turns| {
                    std::thread::sleep(delay);
                    crate::roll_panel::hover_frame(shot, px, gamut, auto, turns)
                }));
                let start = Instant::now();
                // Hand the just-decoded frame directly to Slint. This alternative does
                // not need to re-inflate its own newly arrived frame before displaying it.
                let stand_in = (way == 1).then(|| {
                    let frame = prepare_largest(&shown, store(), shared, delay);
                    let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                        &frame.rgba,
                        frame.w,
                        frame.h,
                    );
                    slint::Image::from_rgba8(buffer)
                });
                let mut first_us = stand_in.as_ref().map(|_| start.elapsed().as_micros());
                settled(|| {
                    let ready =
                        panel.hover(&shown, Some(&target), PREVIEW, OUTPUT, &Default::default());
                    let PanelImage::Ready(image) = ready else {
                        return None;
                    };
                    first_us.get_or_insert_with(|| start.elapsed().as_micros());
                    // The generated source's largest roll tier is wider than the Fast target.
                    (image.size().width == expected_width).then_some(())
                });
                first.push(first_us.unwrap());
                full.push(start.elapsed().as_micros());
                drop(stand_in);
            }
            eprintln!("REVIEW62 hover delay_ms={delay_ms} ssd={internal_ssd} way={way} first_us={} full_us={} preview_bytes={preview_bytes} repetitions=7",
                median_time(&mut first), median_time(&mut full));
        }
    }
}

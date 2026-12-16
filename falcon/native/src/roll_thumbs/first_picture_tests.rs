//! Stop at the first real publication, before the requested picture can reach the store.
use super::*;
use crate::roll_model::{Cut, TimelineLevel};

fn sample(kind: SrcKind) -> Sample {
    if kind == SrcKind::Tiff {
        let sample = Sample::new(false);
        add_level(sample.1.jpg.as_ref().unwrap(), 64, 48);
        return sample;
    }
    let root = std::env::temp_dir().join(format!("tile-283-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    if kind == SrcKind::Jxl {
        std::fs::write(root.join("turn.jxl"), falcon_decode::JXL_TURN).unwrap();
    } else {
        let path = root.join("portrait.jpg");
        let mut enc = jpeg_encoder::Encoder::new(std::fs::File::create(&path).unwrap(), 92);
        enc.set_progressive_scans(4);
        let pixels: Vec<_> = (0u32..1024 * 2048 * 3).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
        enc.encode(&pixels, 1024, 2048, jpeg_encoder::ColorType::Rgb).unwrap();
        let facts = falcon_decode::head::read_file_facts(&path, FileRole::Finished);
        assert!(facts.embedded.is_empty() && falcon_decode::first_picture::progressive_tile(&facts, 511));
    }
    let shot = falcon_decode::scan_folder(&root).unwrap().remove(0);
    Sample(root, shot)
}

fn snapshot(sample: &Sample, fill: bool) -> Arc<RollSnapshot> {
    let mut model = RollModel::start(
        Arc::new(falcon_decode::walk::DiskLister),
        sample.0.clone(),
        WalkConfig {
            limits: WalkLimits::default(),
            platform: Platform::Windows,
            home: None,
            own_names: vec![],
            export_manifest: "falcon_export.json".into(),
        },
        960.,
        CellSize::LARGE,
    )
    .unwrap();
    if fill {
        model.cut(Cut::Timeline(TimelineLevel::Months));
    }
    wait_for(|| {
        model.install_ready(4);
        model.snapshot().is_some_and(|s| s.progress == Progress::Finished && s.card_groups().is_some() == fill)
    });
    model.snapshot().unwrap().clone()
}

fn service(door: ProductionDoor) -> ThumbService {
    let mut service = ThumbService::new(DriveScheduler::new(VolumeKind::InternalSsd, 1, 1), Gamut::Srgb, 0);
    service.sources.as_ref().unwrap().set_detail_cap(511);
    service.store.lock().unwrap().trim(8 << 20);
    service.measure_decode = Some(door);
    service
}

fn ask(s: &mut ThumbService, snap: &RollSnapshot, slots: &mut SlotAllocator, tile: Demand, visible: bool) {
    let pages = PageSpec::for_view(tile.tier, 1, &falcon_gpu::app_base_limits()).unwrap();
    let view = ViewRequest { device_size: tile.size, ..request(0..usize::from(visible), pages) };
    s.request_pictures(snap, slots, view, if visible { std::slice::from_ref(&tile) } else { &[] });
}

// Falsifier: send either early callback as a verified intermediate, or promote it on a RAM hit.
fn scroll(kind: SrcKind, size: [u32; 2], fill: bool) {
    if !isolated() {
        return;
    }
    let sample = sample(kind);
    let snap = snapshot(&sample, fill);
    let key = snap.order.photos[0];
    let tile = Demand { key, rank: 0, visible: true, size, tier: Tier::Large };
    // Classify even the small fixtures as expensive so scrolling retires a running read.
    crate::work_room::CEILING.store(1, Ordering::Relaxed);
    let (release, held) = mpsc::channel();
    let held = Mutex::new(held);
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let mut s = service(Arc::new(move |job, publish| {
        let first = count.fetch_add(1, Ordering::SeqCst) == 0;
        decode_shared(job, &mut |state, frame, class, shared| {
            let active = publish(state, frame, class, shared);
            if first {
                held.lock().unwrap().recv_timeout(LIMIT).unwrap();
                return false;
            }
            active
        })
    }));
    let mut slots = SlotAllocator::new(1);
    ask(&mut s, &snap, &mut slots, tile, true);
    let job = s.entries[&key].job.clone();
    let mut early = None;
    wait_for(|| {
        s.drain(&slots, |r| {
            if r.frame.is_some() {
                early = Some(r)
            }
        });
        early.is_some() || s.entries[&key].finished
    });
    let early = early.expect("expected an early picture");
    let frame = early.frame.unwrap();
    assert!(!s.entries[&key].finished && !early.terminal && early.retained != 0);
    let dimensions = [frame.w, frame.h];
    assert_eq!(dimensions, if kind == SrcKind::Tiff { [64, 48] } else { [128, 256] });
    assert!(kept::covers(dimensions, size, fill));
    assert_eq!(kept::covers(dimensions, size, true), fill);
    ask(&mut s, &snap, &mut slots, tile, false);
    slots.forget(tile.slot());
    release.send(()).unwrap();
    assert!(!s.entries.contains_key(&key), "the running read must actually retire");
    let (_, state, image) = s.store.lock().unwrap().best(&job.cache_key, size, fill, true).unwrap();
    assert_eq!(image.serial, early.retained);
    assert_eq!(state, State::Rough, "the returning tile must still await the proper picture");
    ask(&mut s, &snap, &mut slots, tile, true);
    assert!(!s.entries[&key].finished && s.entries[&key].job.ticket != job.ticket);
    let mut restored = false;
    let mut proper = None;
    wait_for(|| {
        s.drain(&slots, |r| {
            if r.retained == image.serial {
                assert_eq!(r.state, State::Rough);
                restored = true;
            }
            if r.state == State::Sharp {
                proper = Some(r);
            }
        });
        s.entries[&key].finished
    });
    assert!(restored);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let proper = proper.unwrap();
    let mut store = s.store.lock().unwrap();
    let (state, final_image) = store.shown(&job.cache_key).unwrap();
    assert_eq!((state, final_image.serial), (State::Sharp, proper.retained));
    let bytes = final_image.rgba();
    assert!(bytes == proper.frame.unwrap().rgba && bytes != frame.rgba);
    assert_eq!(store.best(&job.cache_key, size, fill, true).unwrap().1, State::Sharp);
}

#[test]
fn round283_fitted_progressive_scan() {
    scroll(SrcKind::Jpeg, [357, 239], false);
}

#[test]
fn round283_filled_progressive_scan() {
    scroll(SrcKind::Jpeg, [120, 220], true);
}

#[test]
fn round283_shared_tiff_level() {
    scroll(SrcKind::Tiff, [60, 300], false);
}

#[test]
fn round283_shared_jxl() {
    scroll(SrcKind::Jxl, [357, 239], false);
}

// Falsifier: count the first scan as a completed picture or let it satisfy a new reservation.
fn failure(tier: Tier) {
    if !isolated() {
        return;
    }
    let sample = sample(SrcKind::Jpeg);
    let snap = snapshot(&sample, false);
    let key = snap.order.photos[0];
    let size = if tier == Tier::Medium { [190, 126] } else { [357, 239] };
    let tile = Demand { key, rank: 0, visible: true, size, tier };
    let run = |offer: bool| {
        let mut s = service(Arc::new(move |job, publish| {
            // End the same ticket with a read error, with or without handing on its first pixels.
            decode_shared(job, &mut |state, frame, class, shared| {
                if offer {
                    publish(state, frame, class, shared);
                }
                false
            })?;
            Err("read failed after the first scan".into())
        }));
        let mut slots = SlotAllocator::new(1);
        ask(&mut s, &snap, &mut slots, tile, true);
        let job = s.entries[&key].job.clone();
        wait_for(|| {
            s.drain(&slots, |_| {});
            s.entries[&key].finished
        });
        let no_picture = matches!(s.picture_progress(key), PictureProgress::NoPixels);
        let mut store = s.store.lock().unwrap();
        assert_eq!(store.state(&job.cache_key), offer.then_some(State::Rough));
        let never_sharp = Tier::ALL.into_iter().all(|class| {
            [false, true].into_iter().all(|fill| {
                store
                    .best(&job.cache_key.at_class(class), [64, 64], fill, true)
                    .is_none_or(|hit| hit.1 != State::Sharp)
            })
        });
        drop(store);
        ask(&mut s, &snap, &mut slots, tile, true);
        let same = s.entries[&key].job.ticket == job.ticket;
        slots.forget(tile.slot());
        ask(&mut s, &snap, &mut slots, tile, true);
        let retried = !s.entries[&key].finished && s.entries[&key].job.ticket != job.ticket;
        wait_for(|| {
            s.drain(&slots, |_| {});
            s.entries[&key].finished
        });
        (no_picture, same, retried, matches!(s.picture_progress(key), PictureProgress::NoPixels), never_sharp)
    };
    let control = run(false);
    assert_eq!(control, (true, true, true, true, true));
    assert_eq!(run(true), control);
}

#[test]
fn round283_large_read_error() {
    failure(Tier::Large);
}

#[test]
fn round283_medium_shared_read_error() {
    failure(Tier::Medium);
}

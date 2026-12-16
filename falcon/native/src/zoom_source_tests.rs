use super::*;
use falcon_decode::{crop_region_norm, shot_source_gamut};

fn key(s: &Sources, id: usize) -> Key {
    s.key(id, 1, false, Gamut::Srgb, falcon_color::custom_profile_gen())
}
fn explicit(id: usize) -> support::ExplicitSet {
    support::ExplicitSet::new(id, false, 0, 0, 4, None, -1)
}

// Advance the same stopped-photo gate as the tick, then reserve through the real two-slot
// store. Test code controls the time at which the off-thread decoder returns.
fn tick(s: &Sources, id: usize, ms: u64, mode: u8, mains: bool, room: usize) -> bool {
    let allowed = mode_allows(mode, mains);
    s.focus(
        Some(key(s, id)),
        explicit(id),
        (!allowed).then_some("mode"),
        mode,
        room,
        None,
    );
    allowed && settled(Duration::from_millis(ms), None) && s.reserve(key(s, id), 24, false).is_some()
}
fn decoded(s: &Sources, id: usize) {
    let expected = key(s, id);
    assert_eq!(s.lock().flight.as_ref().unwrap().key, expected);
    s.finish(Ok(((vec![17; 12], 2, 2), Stages::default())), Instant::now());
}

#[test]
fn a_stopped_photo_prepares_on_mains_or_turbo_and_the_zoom_only_crops() {
    for (mode, mains, expected) in [
        (support::MODE_BALANCED, true, true),
        (support::MODE_PERFORMANCE, false, true),
        (support::MODE_BALANCED, false, false),
        (support::MODE_POWER_SAVER, true, false),
        (support::MODE_POWER_SAVER, false, false),
        (support::MODE_CUSTOM, true, false),
    ] {
        let s = Sources::default();
        for ms in (0..700).step_by(16) {
            assert!(!tick(&s, 0, ms, mode, mains, 48));
        }
        assert_eq!(tick(&s, 0, 704, mode, mains, 48), expected);
        if expected {
            decoded(&s, 0);
            assert!(!tick(&s, 0, 720, mode, mains, 48));
            let Lookup::Ready(rgb, "prepared-source", _) = s.lookup(key(&s, 0)) else {
                panic!("cold after a stop")
            };
            let crop = crop_region_norm(&rgb.0, rgb.1, rgb.2, 0., 0., 0.5, 0.5, 1).unwrap();
            assert_eq!(crop.0, [17, 17, 17, 255]);
            let Lookup::Ready(again, "cached-source", _) = s.lookup(key(&s, 0)) else {
                panic!("source lost")
            };
            assert!(std::ptr::eq(rgb.as_ref(), again.as_ref()));
        } else {
            assert!(matches!(s.lookup(key(&s, 0)), Lookup::Cold));
        }
    }
}

#[test]
fn a_cloud_or_unavailable_source_stops_before_the_first_read() {
    let s = Sources::default();
    assert!(tick(&s, 0, 704, support::MODE_BALANCED, true, 48));
    let mut opens = 0;
    let mut read = |_| {
        opens += 1;
        Ok(())
    };
    assert!(local_read(None, &mut read).is_err());
    assert!(local_read(Some((true, true, 12)), &mut read).is_err());
    assert!(local_read(Some((true, false, 12)), &mut read).is_ok());
    assert_eq!(opens, 1);
}

#[test]
fn another_photo_can_decode_while_the_old_preparation_is_still_running() {
    let s = Sources::default();
    assert!(tick(&s, 0, 704, support::MODE_BALANCED, true, 48));
    // The explicit worker may already be waiting on this source. Moving wakes it.
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| s.lookup(key(&s, 0)));
        let (guard, wait) = s
            .changed
            .wait_timeout_while(s.lock(), Duration::from_secs(5), |state| {
                !state.flight.as_ref().unwrap().joined
            })
            .unwrap();
        assert!(!wait.timed_out(), "explicit zoom did not join");
        drop(guard);
        assert!(!tick(&s, 1, 0, support::MODE_BALANCED, true, 48));
        assert!(matches!(waiting.join().unwrap(), Lookup::Moved));
        assert!(matches!(s.lookup(key(&s, 1)), Lookup::Cold));
        s.insert(key(&s, 1), (vec![29; 12], 2, 2), |k| k.destination() == Some((1, 1))).unwrap();
        assert!(matches!(s.lookup(key(&s, 1)), Lookup::Ready(_, "cached-source", _)));
        decoded(&s, 0); // old decoder returns *after* the new photo's crop could be served
        assert!(matches!(s.lookup(key(&s, 0)), Lookup::Cold));
    });
}

#[test]
fn a_zoom_claims_one_preparation_even_before_the_view_settles() {
    let s = Sources::default();
    assert!(tick(&s, 0, 704, support::MODE_BALANCED, true, 48));
    s.want_regions(&[0], 1, false);
    assert!(s.lock().flight.as_ref().unwrap().joined);
    assert!(!tick(&s, 0, 720, support::MODE_BALANCED, true, 48));
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| s.lookup(key(&s, 0)));
        decoded(&s, 0);
        tick(&s, 0, 736, support::MODE_BALANCED, true, 48);
        assert!(matches!(
            waiting.join().unwrap(),
            Lookup::Ready(_, "joined-preparation", _)
        ));
    });
}

#[test]
fn memory_admission_keeps_requested_photos_and_reserves_the_missing_compare_half() {
    let s = Sources::default();
    s.insert(key(&s, 1), (vec![1; 12], 2, 2), |k| k.destination() == Some((1, 1))).unwrap();
    assert!(!tick(&s, 0, 704, support::MODE_BALANCED, true, 23));
    assert!(matches!(s.lookup(key(&s, 1)), Lookup::Ready(_, _, _)));
    // The available-memory reading already excludes the first source.
    assert!(tick(&s, 0, 720, support::MODE_BALANCED, true, 24));
    decoded(&s, 0);
    tick(&s, 0, 736, support::MODE_BALANCED, true, 1);
    // Both slots are pinned by Compare and the hover request.
    s.focus(
        Some(key(&s, 2)),
        support::ExplicitSet::new(2, true, 1, 2, 4, Some(0), -1),
        None,
        support::MODE_PERFORMANCE,
        120,
        None,
    );
    assert!(s.reserve(key(&s, 2), 24, false).is_none());
    assert_eq!(s.lock().entries.len(), 2);
    // The other half that has not been decoded also consumes admission room.
    s.focus(
        Some(key(&s, 2)),
        explicit(2),
        None,
        support::MODE_PERFORMANCE,
        35,
        Some((key(&s, 3), 12)),
    );
    assert!(s.reserve(key(&s, 2), 24, false).is_none());
    // A held second half can stay in its slot and is already included in the system reading.
    s.focus(
        Some(key(&s, 2)),
        support::ExplicitSet::new(2, true, 1, 2, 4, None, -1),
        None,
        support::MODE_PERFORMANCE,
        24,
        Some((key(&s, 1), 12)),
    );
    assert!(s.reserve(key(&s, 2), 24, false).is_some());
    decoded(&s, 2);
    s.focus(
        Some(key(&s, 2)),
        support::ExplicitSet::new(2, true, 1, 2, 4, None, -1),
        None,
        support::MODE_PERFORMANCE,
        1,
        Some((key(&s, 1), 12)),
    );
    assert!(matches!(s.lookup(key(&s, 2)), Lookup::Ready(_, "prepared-source", _)));
    assert!(matches!(s.lookup(key(&s, 1)), Lookup::Ready(_, _, _)));
}

#[test]
fn switching_to_eco_background_or_pressure_stops_an_inflight_preparation() {
    for (mode, hold) in [
        (support::MODE_POWER_SAVER, "mode or power changed"),
        (support::MODE_BALANCED, "view inactive"),
        (support::MODE_BALANCED, "memory pressure"),
    ] {
        let s = Sources::default();
        assert!(tick(&s, 0, 704, support::MODE_BALANCED, true, 48));
        let stop = s.lock().flight.as_ref().unwrap().stop.clone();
        s.focus(Some(key(&s, 0)), explicit(0), Some(hold), mode, 48, None);
        assert!(stop.load(Ordering::Acquire));
        s.finish(Err("superseded"), Instant::now());
        assert!(matches!(s.lookup(key(&s, 0)), Lookup::Cold));
    }
}

#[test]
fn a_stopped_preparation_leaves_the_photo_readable_at_the_next_zoom() {
    let roi = RoiZoom::new();
    let s = &roi.sources;
    assert!(tick(s, 0, 704, support::MODE_BALANCED, true, 48));
    s.want_regions(&[1], 1, false);
    assert!(s.lock().flight.as_ref().unwrap().stop.load(Ordering::Acquire));
    s.finish(Err("superseded"), Instant::now());
    assert!(roi.failed.lock().unwrap().is_empty());
    assert!(matches!(s.lookup(key(s, 0)), Lookup::Cold));
    s.insert(key(s, 0), (vec![19; 12], 2, 2), |k| k.destination() == Some((1, 0))).unwrap(); // explicit decode is accepted
    assert!(matches!(s.lookup(key(s, 0)), Lookup::Ready(_, "cached-source", _)));
}

#[test]
fn being_on_screen_alone_does_not_raise_the_preparation() {
    let s = Sources::default();
    #[cfg(windows)]
    let pool = s
        .pool
        .get_or_init(|| prep_priority::ZoomPool::new(2))
        .as_ref()
        .expect("private priority pool");
    assert!(tick(&s, 0, 704, support::MODE_BALANCED, true, 48));
    assert!(!tick(&s, 0, 720, support::MODE_BALANCED, true, 48));
    assert!(!s.lock().flight.as_ref().unwrap().joined);
    #[cfg(windows)]
    assert_eq!(pool.helper_priorities(), [-1, -1]);
    s.want_regions(&[0], 1, false);
    assert!(s.lock().flight.as_ref().unwrap().joined);
    #[cfg(windows)]
    assert_eq!(pool.helper_priorities(), [0, 0]);
}

#[test]
fn prepared_delivery_requires_the_same_display_profile() {
    let s = Sources::default();
    let make = |profile| s.key(0, 1, false, Gamut::Custom, profile);
    s.focus(Some(make(11)), explicit(0), None, support::MODE_BALANCED, 48, None);
    let receipt = s.reserve(make(11), 24, false).unwrap();
    s.finish_for(&receipt, Ok(((vec![17; 12], 2, 2), Stages::default())), Instant::now());
    s.focus(Some(make(12)), explicit(0), None, support::MODE_BALANCED, 48, None);
    assert!(s.lock().entries.is_empty());
}

#[test]
fn zoom_review_turn_keeps_the_prepared_source() {
    let s = Sources::default();
    let rot = RotState::new(true);
    assert!(tick(&s, 0, 704, support::MODE_BALANCED, true, 48));
    rot.show_turn(0, 1);
    s.finish(Ok(((vec![17, 17, 17, 18, 18, 18, 19, 19, 19, 20, 20, 20], 2, 2), Stages::default())), Instant::now());
    s.focus(Some(key(&s, 0)), explicit(0), None, support::MODE_BALANCED, 48, None);
    let Lookup::Ready(rgb, "prepared-source", _) = s.lookup(key(&s, 0)) else {
        panic!("turn discarded the unturned preparation");
    };
    let turns = rot.effective(0);
    assert_eq!(turns, 1);
    let (u0, v0, u1, v1) = display_rect_to_source(turns, 0., 0., 0.5, 0.5);
    let crop = crop_region_norm(&rgb.0, rgb.1, rgb.2, u0, v0, u1, v1, 1).unwrap();
    assert_eq!(crop.0, [19, 19, 19, 255]);
}

#[test]
fn zoom_review_unready_picture_blocks_start_but_does_not_stop_preparation() {
    let s = Sources::default();
    assert!(tick(&s, 0, 704, support::MODE_BALANCED, true, 48));
    let stop = s.lock().flight.as_ref().unwrap().stop.clone();
    let (hold, can_start) = window_render::zoom_preparation_gate(true, true, false, false, false);
    assert!(!can_start);
    s.focus(Some(key(&s, 0)), explicit(0), hold, support::MODE_BALANCED, 48, None);
    assert!(!stop.load(Ordering::Acquire), "an unready picture stopped preparation");
}

#[test]
#[ignore = "one cold/prepared comparison with the approved local JPEG"]
fn approved_photo_request_to_crop() {
    let path =
        std::path::PathBuf::from(std::env::var_os("FALCON_TEST_ZOOM_SOURCE").expect("approved input required"));
    let shot = Shot {
        id: 0,
        name: String::new(),
        has_raw: false,
        has_jpg: true,
        raw: None,
        jpg: Some(path),
        kind: SrcKind::Jpeg,
        sniffed: None,
        cloud_placeholder: false,
    };
    let dims = source_dimensions(&shot).expect("local JPEG");
    let dst = if shot_source_gamut(&shot) == Gamut::DisplayP3 {
        Gamut::Srgb
    } else {
        Gamut::DisplayP3
    };

    let roi = RoiZoom::new();
    let shots = Arc::new(Mutex::new(identity::LiveList::unlanded(vec![shot.clone()])));
    let (req_tx, req_rx) = std::sync::mpsc::channel();
    let (res_tx, res_rx) = std::sync::mpsc::sync_channel(1);
    let (yuv, _) = std::sync::mpsc::sync_channel(1);
    let off = Arc::new(AtomicBool::new(false));
    window_render::start_roi(
        &shots,
        &Arc::new(AtomicU64::new(1)),
        &res_tx,
        &yuv,
        &off,
        &Arc::new([AtomicU32::new(0), AtomicU32::new(0)]),
        &roi,
        &Arc::new(AtomicU32::new(dst.to_i32() as u32)),
        &off,
        &off,
        None,
        req_rx,
        4,
    );
    let request = || {
        let dx = 1792.0 / dims.0 as f32;
        let dy = 1120.0 / dims.1 as f32;
        let rects = [
            (0, 0),
            (-1, 0),
            (1, 0),
            (0, -1),
            (0, 1),
            (-1, -1),
            (1, -1),
            (-1, 1),
            (1, 1),
        ]
        .map(|(i, j)| {
            let x = 0.5 + i as f32 * 2560.0 / dims.0 as f32;
            let y = 0.5 + j as f32 * 1600.0 / dims.1 as f32;
            (
                (x - dx).max(0.),
                (y - dy).max(0.),
                (x + dx).min(1.),
                (y + dy).min(1.),
                3584,
            )
        });
        let req = RoiReq {
            crops: vec![crate::roi::Crop::worker_test(roi.sources.key(0, 1, false, dst, falcon_color::custom_profile_gen()))],
            rects: rects.to_vec(),
            compare: false,
            timing: None,
        };
        let at = Instant::now();
        req_tx.send(req).unwrap();
        let tile = res_rx
            .recv_timeout(Duration::from_secs(60))
            .expect("zoom worker returned no crop");
        let visible = at.elapsed();
        for _ in 1..9 {
            drop(res_rx.recv_timeout(Duration::from_secs(60)).unwrap());
        }
        (visible, tile.rgba)
    };
    let (cold, first) = request();
    roi.sources.land(2, None);
    let sample_key = roi.sources.key(0, 1, false, dst, falcon_color::custom_profile_gen());
    let present = || {
        roi.sources.focus(
            Some(sample_key.clone()),
            explicit(0),
            None,
            support::MODE_BALANCED,
            8usize << 30,
            None,
        )
    };
    present();
    roi.sources.prepare(sample_key.clone(), &shot, dims, L2Store::new(0, 0).work_ahead_ram_floor());
    let state = roi.sources.lock();
    let (state, wait) = roi
        .sources
        .changed
        .wait_timeout_while(state, Duration::from_secs(60), |s| {
            s.flight.as_ref().is_some_and(|f| f.completed.is_none())
        })
        .unwrap();
    assert!(!wait.timed_out());
    drop(state);
    present();
    assert!(roi
        .sources
        .lock()
        .entries
        .iter()
        .any(|e| e.served == "prepared-source"));
    let (prepared, second) = request();
    assert!(first == second, "both zooms must return identical pixels");
    println!(
        "zoom-crop cold_ms={:.2} prepared_ms={:.2}",
        cold.as_secs_f64() * 1000.,
        prepared.as_secs_f64() * 1000.
    );
}

#[derive(Default)]
pub(crate) struct MemoryProbe {
    site: Mutex<Option<&'static str>>,
    pub(crate) override_room: AtomicUsize,
    pub(crate) requests: AtomicUsize,
    pub(crate) calls: AtomicUsize,
    pub(crate) fired: AtomicUsize,
    fail_crop: AtomicBool,
    pub(crate) waiter: AtomicBool,
    pause: Mutex<Option<Receiver<()>>>,
}

impl MemoryProbe {
    pub(crate) fn room(&self) -> Option<usize> {
        let room = self.override_room.load(Ordering::Relaxed);
        if room != 0 { return Some(room); }
        self.site.lock().unwrap().is_some().then_some(usize::MAX)
    }

    pub(crate) fn arm(&self, site: &'static str, pause: Option<Receiver<()>>) {
        self.fail_crop.store(matches!(site, "crop RGBA" | "crop planes"), Ordering::Relaxed);
        *self.site.lock().unwrap() = Some(site);
        *self.pause.lock().unwrap() = pause;
    }

    pub(crate) fn refuse_storage(&self, site: &'static str) -> bool {
        if *self.site.lock().unwrap() != Some(site) { return false; }
        self.fired.fetch_add(1, Ordering::Release);
        true
    }

    pub(crate) fn crop<T>(&self, crop: impl FnOnce() -> T) -> T {
        if !self.fail_crop.swap(false, Ordering::AcqRel) {
            return crop();
        }
        // Arm the actual task taking the crop, including when Rayon stole that tile.
        falcon_decode::jpeg_allocation_probe::FAIL.set(Some("output"));
        let result = crop();
        if falcon_decode::jpeg_allocation_probe::FAIL.take().is_none() {
            self.fired.fetch_add(1, Ordering::Release);
        }
        result
    }

    pub(crate) fn lift(&self) { *self.site.lock().unwrap() = None; }

    pub(crate) fn decode<T: Send>(&self, preparing: bool, decode: impl FnOnce() -> T + Send) -> T {
        let Some(site) = *self.site.lock().unwrap() else { return decode() };
        self.calls.fetch_add(1, Ordering::Release);
        if let Some(wait) = self.pause.lock().unwrap().take() {
            let _ = wait.recv_timeout(Duration::from_secs(30));
        }
        if matches!(site, "source storage" | "crop RGBA") { return decode(); }
        let run = || {
            let input = &falcon_decode::jpeg_allocation_probe::FAIL;
            let vendor = &jpeg_decoder::allocation_probe::FAIL;
            jpeg_decoder::allocation_probe::PARALLEL.set(Some(true));
            if site == "input" { input.set(Some(site)); } else { vendor.set(Some((site, 0))); }
            let result = decode();
            let consumed = input.take().is_none() && vendor.take().is_none();
            jpeg_decoder::allocation_probe::PARALLEL.set(None);
            if consumed { self.fired.fetch_add(1, Ordering::Release); }
            result
        };
        // The preparation already owns a one-helper ZoomPool in these rows. For the explicit
        // worker, confine the vendored decoder's parallel colour-row allocations to the armed thread.
        if preparing { run() } else {
            rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap().install(run)
        }
    }
}

impl Sources {
    pub(crate) fn one_test_helper(&self) {
        self.pool.get_or_init(|| prep_priority::ZoomPool::new(1)).as_ref().unwrap();
    }
    pub(crate) fn preparation_released(&self) -> bool {
        #[cfg(windows)]
        if self.pool.get().and_then(Option::as_ref).is_some_and(|p| p.helper_priorities() != [-1]) {
            return false;
        }
        self.lock().flight.is_none()
    }
}

#[test]
fn round255_flight_flag_refusal_starts_nothing_and_is_remembered() {
    let s = Sources::default();
    let source = key(&s, 0);
    let focus = |room| s.focus(Some(source.clone()), explicit(0), None, support::MODE_PERFORMANCE, room, None);
    focus(48);
    s.probe.arm("flight flag", None);
    assert!(s.reserve(source.clone(), 12, false).is_none());
    assert_eq!(s.probe.fired.load(Ordering::Acquire), 1);
    assert!(s.preparation_released());
    s.probe.lift();
    // Removing remember on the flag failure turns this into a cold decode.
    assert!(matches!(s.lookup(source.clone()), Lookup::NoRoom));
    focus(59);
    assert!(s.reserve(source.clone(), 12, false).is_none());
    focus(60);
    assert!(s.reserve(source, 12, false).is_some());
}

#[test]
fn round250_recovery_requires_new_room_or_cheaper_work() {
    let s = Sources::default();
    let source = key(&s, 0);
    let focus = |room| s.focus(Some(source.clone()), explicit(0), None, support::MODE_PERFORMANCE, room, None);
    focus(1024);
    let flight = s.reserve(source.clone(), 256, false).unwrap();
    // Use a deterministic room reading on both sides of the reservation.
    s.probe.override_room.store(1024, Ordering::Relaxed);
    s.finish_for(&flight, Err(Failure::NoRoom), Instant::now());
    assert!(matches!(s.lookup(source.clone()), Lookup::NoRoom));
    focus(1279);
    assert!(s.reserve(source.clone(), 256, false).is_none());
    focus(1280);
    assert!(matches!(s.lookup(source.clone()), Lookup::Cold));
    assert!(s.reserve(source.clone(), 256, false).is_some());
    s.finish(Ok(((vec![99;12], 2, 2), Stages::default())), Instant::now());
    focus(1280);
    s.no_room(&source, Work::Crops, 256, 1280);
    assert!(!s.eligible(&source, || 256, |_,_| false));
    assert!(s.eligible(&source, || 255, |_,_| false));
    focus(1536);
    assert!(s.eligible(&source, || 256, |_,_| false));
}

#[test]
fn round250_preparation_keeps_both_admission_refusals() {
    let s = Sources::default();
    let path = std::env::temp_dir().join(format!("falcon-250-admission-{}.jpg", std::process::id()));
    std::fs::write(&path, [255,216,255,217]).unwrap();
    let shot = Shot { id: 0, name: String::new(), jpg: Some(path.clone()), raw: None, has_jpg: true,
        has_raw: false, kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None };
    let source = key(&s, 0);
    for (allowance, free, reason) in [(24, 100, "RAM allowance"), (100, 24, "RAM pressure")] {
        s.focus(Some(source.clone()), explicit(0), None, support::MODE_PERFORMANCE, allowance, None);
        s.probe.override_room.store(free, Ordering::Relaxed);
        let stop = s.reserve(source.clone(), 24, false).unwrap();
        let result = s.decode(source.clone(), &shot, (3,3), stop.clone(), 0);
        assert!(matches!(&result, Err(Failure::Dropped(r)) if *r == reason));
        s.finish_for(&stop, result, Instant::now());
        assert!(matches!(s.lookup(source.clone()), Lookup::Cold));
        s.focus(None, explicit(0), None, support::MODE_PERFORMANCE, allowance, None);
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn jpeg_colour_refusal_leaves_zoom_unprepared() {
    let s = Sources::default();
    let path = std::env::temp_dir().join(format!("falcon-259-colour-{}.jpg", std::process::id()));
    let mut jpeg = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut jpeg, 90);
    encoder.add_icc_profile(&falcon_color::icc_bytes_for_gamut(Gamut::DisplayP3).unwrap()).unwrap();
    encoder.encode(&[120; 32*32*3], 32, 32, jpeg_encoder::ColorType::Rgb).unwrap();
    std::fs::write(&path, jpeg).unwrap();
    let shot = Shot { id: 0, name: String::new(), jpg: Some(path.clone()), raw: None, has_jpg: true,
        has_raw: false, kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None };
    assert_eq!(shot_source_gamut(&shot), Gamut::DisplayP3);
    let source = key(&s, 0);
    s.focus(Some(source.clone()), explicit(0), None, support::MODE_PERFORMANCE, 1 << 20, None);
    s.probe.override_room.store(1 << 20, Ordering::Relaxed);
    let stop = s.reserve(source.clone(), 32*32*6, false).unwrap();
    falcon_decode::jpeg_allocation_probe::METADATA_SIZE.set(Some(512 * 1024));
    let result = s.decode(source.clone(), &shot, (32,32), stop.clone(), 0);
    std::fs::remove_file(path).unwrap();
    assert!(falcon_decode::jpeg_allocation_probe::METADATA_SIZE.take().is_none());
    assert!(matches!(result, Err(Failure::NoRoom)));
    s.finish_for(&stop, result, Instant::now());
    assert!(matches!(s.lookup(source), Lookup::NoRoom));
}

// A cached planeset must not make an identical failed crop eligible every tick.
#[test]
fn round265_plane_crop_refusal_needs_room_or_a_smaller_batch() {
    let s = Sources::default();
    let source = key(&s, 0);
    s.focus(Some(source.clone()), explicit(0), None, support::MODE_PERFORMANCE, 1024, None);
    s.probe.override_room.store(1024, Ordering::Relaxed);
    s.plane_switches.set((Arc::new(AtomicBool::new(true)), Arc::new(AtomicBool::new(true)))).unwrap();
    let frame = falcon_nvjpeg::YuvFrame {
        y: vec![0; 64], cb: vec![0; 16], cr: vec![0; 16], w: 8, h: 8, cw: 4, ch: 4,
    };
    assert!(s.insert_planes(&source, frame, Gamut::Srgb, |_| false).unwrap().is_some());
    s.no_room(&source, Work::Crops, 256, 1024);
    assert!(!s.eligible(&source, || 256, |_,_| true));
    assert!(s.eligible(&source, || 128, |_,_| true));
}

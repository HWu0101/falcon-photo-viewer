use super::*;
use crate::{
    review_peek::{ReviewSnapshot, ReviewSource},
    roll_layout::CellSize,
    roll_model::{Progress, RollModel},
    support::{FolderAttrs, Sel},
};
use falcon_decode::{
    dir_class::Platform,
    walk::{Lister, RootFacts, WalkConfig, WalkLimits},
    FolderScan, SrcKind, WalkListing,
};
use std::{
    collections::BTreeMap,
    io,
    sync::{atomic::AtomicUsize, Condvar, Mutex},
    time::Instant,
};

struct Images(usize);
impl Lister for Images {
    fn root(&self, _: &Path) -> RootFacts {
        RootFacts::default()
    }
    fn list(
        &self,
        dir: &Path,
        _: &[&str],
        _: &(dyn Fn() -> bool + Sync),
    ) -> io::Result<WalkListing> {
        Ok(WalkListing {
            scan: FolderScan {
                shots: (0..self.0)
                    .map(|i| Shot {
                        id: i,
                        name: format!("p{i:06}"),
                        has_raw: false,
                        has_jpg: true,
                        raw: None,
                        jpg: Some(dir.join(if i == 44 {
                            "cloud.jpg".into()
                        } else {
                            format!("p{i:06}.jpg")
                        })),
                        kind: SrcKind::Jpeg,
                        cloud_placeholder: false,
                        sniffed: None,
                    })
                    .collect(),
                metadata: BTreeMap::new(),
                appledouble: 0,
                enumerate_ms: 0,
                headers_ms: 0,
                finish_ms: 0,
                header_reads: 0,
                readers: 1,
                changed_sources: HashSet::new(),
            },
            subdirs: Vec::new(),
            markers: vec![false],
        })
    }
}
fn model(n: usize) -> RollModel {
    let config = WalkConfig {
        limits: WalkLimits::default(),
        platform: Platform::Windows,
        home: None,
        own_names: vec![],
        export_manifest: "falcon_export.json".into(),
    };
    let mut m = RollModel::start(
        Arc::new(Images(n)),
        PathBuf::from("R"),
        config,
        960.0,
        CellSize::SMALL,
    )
    .unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < until);
        m.install_ready(4);
        if m.snapshot()
            .is_some_and(|s| s.progress == Progress::Finished)
        {
            return m;
        }
        std::thread::yield_now();
    }
}
fn frame(value: u8) -> Frame {
    Frame {
        rgba: vec![value; 4 * 4 * 4],
        w: 4,
        h: 4,
        gamut: Gamut::Srgb,
    }
}
fn head(_: &Path, _: FileRole) -> HeadFacts {
    HeadFacts {
        date: DateState::Known("2024:01:01 12:00:00".into()),
        stored_dims: Some((6000, 4000)),
        orientation: Some(1),
        ..HeadFacts::default()
    }
}
fn spec(n: u32) -> PageSpec {
    PageSpec::for_view(Tier::Small, n, &falcon_gpu::app_base_limits()).unwrap()
}

/// Falsifiers: skip the cloud gate; request every photo instead of the page window; change the
/// centre-out order; omit Soft; ignore the source's colour; reread a review file every request.
#[test]
fn b3_view_requests_are_bounded_progressive_cloud_safe_and_peek_once() {
    let mut m = model(300000);
    let snap = m.snapshot().unwrap();
    let opens = Arc::new(AtomicUsize::new(0));
    let peeks = Arc::new(AtomicUsize::new(0));
    let order = Arc::new(Mutex::new(Vec::new()));
    let o = opens.clone();
    let head = Arc::new(move |p: &Path, r| {
        o.fetch_add(1, Ordering::SeqCst);
        assert!(!p.ends_with("cloud.jpg"));
        head(p, r)
    });
    let o = order.clone();
    let door: Door = Arc::new(move |job, emit| {
        assert!(!picture_path(&job.shot).unwrap().ends_with("cloud.jpg"));
        assert_eq!(job.class_size(), [128, 128], "the atlas still allocates by class");
        assert_eq!(job.device_size, [94, 62], "the worker also gets the tile geometry");
        o.lock().unwrap().push(job.key.row);
        if emit(State::Soft, frame(64)) {
            emit(State::Sharp, frame(128));
        }
        Ok(())
    });
    let p = peeks.clone();
    let peek = Arc::new(move |_: &Path| {
        p.fetch_add(1, Ordering::SeqCst);
        ReviewPeek::Known {
            snapshot: ReviewSnapshot {
                photos: BTreeMap::from([(
                    "p000045".into(),
                    Sel {
                        rating: 5,
                        flag: true,
                        reject: false,
                    },
                )]),
                rotations: BTreeMap::new(),
                attrs: FolderAttrs::default(),
            },
            source: ReviewSource::New,
            stamp: None,
        }
    });
    let mut s = ThumbService::with(
        DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1),
        Gamut::Srgb,
        0,
        head,
        Arc::new(|p| p.ends_with("cloud.jpg")),
        door,
        peek,
    );
    let spec = spec(10);
    let mut slots = SlotAllocator::new(spec.capacity());
    s.request_view(
        snap,
        &mut slots,
        ViewRequest {
            visible: 40..50,
            device_size: [94, 62],
            pages: spec,
            output: Gamut::Srgb,
            colour_key: 0,
        },
    );
    let until = Instant::now() + Duration::from_secs(15);
    let mut states: HashMap<PhotoKey, Vec<State>> = HashMap::new();
    let mut cloud = false;
    let mut marks = Vec::new();
    loop {
        assert!(Instant::now() < until);
        let updates = s.drain(&slots, |r| {
            if r.key.row == 44 {
                cloud |= r.cloud;
                assert!(r.frame.is_none());
            } else {
                states.entry(r.key).or_default().push(r.state);
            }
        });
        marks.extend(updates.review_pages.into_iter().filter_map(|p| Some((p.folder, p.rows?))));
        if s.entries.values().all(|e| e.finished)
            && peeks.load(Ordering::SeqCst) == 1
            && !marks.is_empty()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    s.drain(&slots, |r| {
        if r.key.row != 44 {
            states.entry(r.key).or_default().push(r.state);
        }
    });
    assert!(cloud);
    assert_eq!(states.len(), spec.capacity() as usize - 1);
    assert!(states
        .values()
        .all(|v| v == &[State::Empty, State::Soft, State::Sharp]));
    assert_eq!(opens.load(Ordering::SeqCst), spec.capacity() as usize - 1);
    assert_eq!(
        order.lock().unwrap()[0],
        43,
        "centre 44 is online-only, then its left neighbour"
    );
    assert_eq!(slots.len(), spec.capacity() as usize);
    assert!(marks.iter().any(|(f, v)| *f == 0 && v.contains(&(45, 13))));
    s.request_view(
        snap,
        &mut slots,
        ViewRequest {
            visible: 40..50,
            device_size: [94, 62],
            pages: spec,
            output: Gamut::Srgb,
            colour_key: 0,
        },
    );
    assert_eq!(peeks.load(Ordering::SeqCst), 1);
    assert_eq!(opens.load(Ordering::SeqCst), spec.capacity() as usize - 1);
    assert_eq!(tier_for(94.0, 62.0), Tier::Medium);
    assert_eq!(tier_for(94.0 * 1.5, 62.0 * 1.5), Tier::Medium);
    assert_eq!(tier_for(CellSize::LARGE.width * 1.5, CellSize::LARGE.height * 1.5), Tier::Year);
}

/// Falsifier: deliver a cancelled pixel generation, or let a late result use a replaced slot.
#[test]
fn b3_cancelled_pixels_and_replaced_slots_never_publish() {
    let mut m = model(1);
    let snap = m.snapshot().unwrap();
    let hold = Arc::new((Mutex::new(false), Condvar::new()));
    let began = Arc::new(AtomicUsize::new(0));
    let (h, b) = (hold.clone(), began.clone());
    let door: Door = Arc::new(move |_, emit| {
        let n = b.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            emit(State::Soft, frame(17));
            let mut released = h.0.lock().unwrap();
            while !*released {
                released = h.1.wait(released).unwrap();
            }
            emit(State::Sharp, frame(17));
        } else {
            emit(State::Sharp, frame(211));
        }
        Ok(())
    });
    let mut s = ThumbService::with(
        DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1),
        Gamut::Srgb,
        0,
        Arc::new(head),
        Arc::new(|_| false),
        door,
        Arc::new(|_| ReviewPeek::Absent),
    );
    let spec = spec(1);
    let mut slots = SlotAllocator::new(spec.capacity());
    s.request_view(
        snap,
        &mut slots,
        ViewRequest {
            visible: 0..1,
            device_size: [94, 62],
            pages: spec,
            output: Gamut::Srgb,
            colour_key: 0,
        },
    );
    let until = Instant::now() + Duration::from_secs(10);
    let mut soft = false;
    while !soft {
        assert!(Instant::now() < until);
        s.drain(&slots, |r| soft |= r.state == State::Soft);
        std::thread::yield_now();
    }
    s.cancel();
    s.request_view(
        snap,
        &mut slots,
        ViewRequest {
            visible: 0..1,
            device_size: [94, 62],
            pages: spec,
            output: Gamut::Srgb,
            colour_key: 0,
        },
    );
    *hold.0.lock().unwrap() = true;
    hold.1.notify_all();
    let mut sharp = false;
    while !sharp {
        assert!(Instant::now() < until);
        s.drain(&slots, |r| {
            if let Some(f) = r.frame {
                assert_eq!(f.rgba[0], 211);
                sharp |= r.state == State::Sharp;
            }
        });
        std::thread::yield_now();
    }
    // Retain a worker-produced pixel in transit until its physical slot is replaced.
    let (pixel_tx, pixel_rx) = mpsc::channel();
    let old_pixels = std::mem::replace(&mut s.pixels, pixel_rx);
    let key = PhotoKey { folder: 0, row: 0 };
    let job = s.entries[&key].job.clone();
    s.reads.submit(job, ReadClass::Tile, 0, 0, vec![PathBuf::from("R/p000000.jpg")]);
    let pixel = old_pixels.recv_timeout(Duration::from_secs(10)).unwrap();
    pixel_tx.send(pixel).unwrap();
    // A later upload has to consult this SAME reservation after a physical slot replacement.
    let old = s.entries.values().next().unwrap().job.reservation;
    slots.set_view(&[(
        SlotKey {
            folder: 0,
            row: 100,
        },
        100,
    )]);
    for row in 100..100 + spec.capacity() + 1 {
        slots.reserve(SlotKey { folder: 0, row }, row as u64);
    }
    assert!(!slots.is_current(old));
    s.empty.push(Ready {
        retained: 0,
        key: PhotoKey { folder: 0, row: 0 },
        reservation: old,
        tier: Tier::Small,
        state: State::Empty,
        terminal: false,
        base_before_upgrade: false,
        cloud: false,
        none_coming: false,
        frame: None,
    });
    s.drain(&slots, |_| panic!("stale reservation published"));
}

/// Real decode door, generated bytes: the small embedded image is published before the covering
/// range, and an edited main image never shows its old embedded preview. Falsifier: remove the
/// edited guard or fit the cached frame to the current tile instead of its resolution class.
#[test]
fn b3_real_range_route_and_edited_main_image_route() {
    use falcon_decode::head::{EmbeddedImage, EmbeddedKind};
    let dir = std::env::temp_dir().join(format!(
        "falcon-roll-thumb-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _scratch = Scratch(dir.clone());
    let small = falcon_decode::encode_jpeg_rgb(&[32, 180, 64].repeat(96 * 64), 96, 64, 99).unwrap();
    let large =
        falcon_decode::encode_jpeg_rgb(&[32, 180, 64].repeat(384 * 256), 384, 256, 99).unwrap();
    let mut bytes = vec![0; 4096];
    let small_at = bytes.len();
    bytes.extend_from_slice(&small);
    let large_at = bytes.len();
    bytes.extend_from_slice(&large);
    let path = dir.join("generated.CR3");
    std::fs::write(&path, &bytes).unwrap();
    let key = PhotoKey { folder: 0, row: 0 };
    let reservation = SlotAllocator::new(1)
        .reserve(SlotKey { folder: 0, row: 0 }, 0)
        .unwrap();
    let mut job = Job {
        sources: None, base_ready: false, measure_decode: None,
        retain: false,
        ticket: 1,
        picture_file: Default::default(),
        cache_key: kept::Key::new(model(1).snapshot().unwrap(), key, Tier::Medium, [154,153], Gamut::Srgb, 0, &Default::default()),
        generation: 0,
        key,
        reservation,
        tier: Tier::Medium,
        shot: Shot {
            id: 0,
            name: "generated".into(),
            has_raw: true,
            has_jpg: false,
            raw: Some(path),
            jpg: None,
            kind: SrcKind::Unsupported,
            cloud_placeholder: false,
            sniffed: None,
        },
        near: NearFacts {
            kind_by_bytes: None, preview: Default::default(),
            orientation: Some(6),
            container_turn: None,
            stored_dims: Some((6000, 4000)),
            software: None,
            embedded: vec![
                EmbeddedImage {
                    what: EmbeddedKind::Cr3Thumbnail,
                    range: small_at as u64..large_at as u64,
                    dims: Some((96, 64)),
                },
                EmbeddedImage {
                    what: EmbeddedKind::Cr3Preview,
                    range: large_at as u64..bytes.len() as u64,
                    dims: Some((384, 256)),
                },
            ],
        },
        output: Gamut::Srgb,
        device_size: [154, 153],
        fill: false,
    };
    let mut frames = Vec::new();
    decode(&job, &mut |s, f| {
        frames.push((s, f));
        true
    })
    .unwrap();
    assert_eq!(
        frames.iter().map(|(s, _)| *s).collect::<Vec<_>>(),
        [State::Soft, State::Sharp]
    );
    assert_eq!((frames[1].1.w, frames[1].1.h), (170, 256));
    // A RAW-only cold Library tile keeps these exact indexed pixels even when the
    // source index is connected. The synthetic file has no decodable sensor master.
    job.sources = Some(Default::default());
    let mut indexed = Vec::new();
    decode_shared(&job, &mut |state, frame, _, shared| {
        assert!(shared.is_none());
        indexed.push((state, frame));
        true
    }).unwrap();
    assert_eq!(indexed.len(), frames.len());
    for ((state, frame), (expected_state, expected)) in indexed.iter().zip(&frames) {
        assert_eq!((state, frame.w, frame.h), (expected_state, expected.w, expected.h));
        assert!(frame.rgba == expected.rgba);
    }
    // A sidecar changes orientation while retaining the class's full long-side resolution.
    job.device_size = [94, 62];
    let sidecar = falcon_decode::sidecar_path_for(job.shot.raw.as_deref().unwrap(), true);
    falcon_decode::write_xmp_sidecar(&sidecar, 1).unwrap();
    let mut turned = Vec::new();
    decode(&job, &mut |state, frame| { turned.push((state, frame)); true }).unwrap();
    let sharp = turned.iter().find(|(s, _)| *s == State::Sharp).unwrap();
    assert_eq!((sharp.1.w, sharp.1.h), (256, 170), "class pixels follow Falcon's sidecar orientation");
    job.cache_key.change.turns = 1;
    let mut manual = None;
    decode(&job, &mut |state, frame| {
        if state == State::Sharp { manual = Some((frame.w, frame.h)); }
        true
    }).unwrap();
    assert_eq!(manual, Some((170, 256)), "a pending turn preserves the complete class-sized picture");
    job.cache_key.change.turns = 0;
    let path = dir.join("edited.jpg");
    std::fs::write(
        &path,
        falcon_decode::encode_jpeg_rgb(&[220, 40, 20].repeat(900 * 600), 900, 600, 99).unwrap(),
    )
    .unwrap();
    job.shot.jpg = Some(path);
    job.shot.has_jpg = true;
    job.shot.kind = SrcKind::Jpeg;
    job.near.orientation = Some(1);
    job.near.software = Some("Adobe Lightroom".into());
    let mut frames = Vec::new();
    decode(&job, &mut |s, f| {
        frames.push((s, f));
        true
    })
    .unwrap();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].0, State::Sharp);
    assert!(frames[0].1.rgba[0] > 200 && frames[0].1.rgba[1] < 60);
}

fn request(visible: Range<usize>, pages: PageSpec) -> ViewRequest {
    ViewRequest { visible, pages, device_size: [94, 62], output: Gamut::Srgb, colour_key: 0 }
}
fn wait_for(mut ready: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < until, "worker did not answer");
        std::thread::yield_now();
    }
}

/// Pause the single reader on both sides of the head/decode handoff. Each new atlas
/// has the same three photos, so changing priority never needs a replacement read.
#[test]
fn library_visible_first_refreshes_heads_and_decodes_across_slot_changes() {
    let mut m = model(3);
    let snap = m.snapshot().unwrap();
    let drive = DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1);
    drive.set_library_parked(true, false);
    let (read, heads) = mpsc::channel();
    let (decoded, pictures) = mpsc::channel();
    let mut service = ThumbService::with(
        drive.clone(), Gamut::Srgb, 0,
        Arc::new(move |p, role| {
            read.send(p.file_stem().unwrap().to_owned()).unwrap();
            head(p, role)
        }), Arc::new(|_| false),
        Arc::new(move |job, _| { decoded.send(job.key.row).unwrap(); Ok(()) }),
        Arc::new(|_| ReviewPeek::Absent),
    );
    let ask = |s: &mut ThumbService, visible: Range<usize>| {
        let mut slots = SlotAllocator::new(3);
        let demand: Vec<_> = window(3, &visible, 3).into_iter().map(|rank| Demand {
            key: snap.order.photos[rank], rank, visible: visible.contains(&rank),
            size: [94, 62], tier: Tier::Small,
        }).collect();
        s.request_pictures(snap, &mut slots, request(visible, spec(3)), &demand);
        slots
    };
    ask(&mut service, 0..1);
    let slots = ask(&mut service, 1..3);
    drive.set_library_parked(false, false);
    let next = || heads.recv_timeout(Duration::from_secs(10)).unwrap();
    let order = [next(), next(), next()];
    assert_eq!(order[2], "p000000", "the old visible head must follow both new ones");
    drive.set_library_parked(true, false);
    wait_for(|| { service.drain(&slots, |_| {}); service.reads.queued() == 3 });
    let tickets = service.ticket;
    let slots = ask(&mut service, 0..1);
    assert_eq!(tickets, service.ticket);
    assert!(service.entries.values().all(|e| slots.is_current(e.job.reservation)));
    assert_eq!(drive.queued_classes(), [ReadClass::Tile, ReadClass::Rest, ReadClass::Rest]);
    drive.set_library_parked(false, false);
    assert_eq!(pictures.recv_timeout(Duration::from_secs(10)).unwrap(), 0);
    wait_for(|| { service.drain(&slots, |_| {}); service.reads_in_flight() == 0 });
}

/// A base the UI has already restored does not need the queued upgrade. Keep
/// the larger ticket for another resize, behind photos that are still blank.
#[test]
fn library_visible_first_shrink_demotes_and_reuses_a_larger_ticket() {
    struct Restored(SlotAllocator, DriveScheduler);
    impl Slots for Restored {
        fn set_view(&mut self, view: &[(SlotKey, u64)]) { self.0.set_view(view); }
        fn capacity(&self) -> usize { self.0.capacity() }
        fn is_current(&self, r: Reservation) -> bool { self.0.is_current(r) }
        fn restored(&self, _: Reservation) -> bool { true }
        fn reserve(&mut self, key: SlotKey, rank: u64) -> Option<Reservation> {
            assert_eq!(self.1.queued_classes(), [ReadClass::Rest], "move work before processing the first tile");
            self.0.reserve(key, rank)
        }
    }
    let mut m = model(1);
    let snap = m.snapshot().unwrap();
    let drive = DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1);
    let mut service = ThumbService::with(drive.clone(), Gamut::Srgb, 0, Arc::new(head),
        Arc::new(|_| false), Arc::new(|_, _| Ok(())), Arc::new(|_| ReviewPeek::Absent));
    let key = snap.order.photos[0];
    service.heads.request(key, ReadClass::Date, &snap.folders[&key.folder].record,
        &snap.folders[&key.folder].path, key.folder);
    service.ask_review(snap, key.folder);
    let mut slots = SlotAllocator::new(1);
    wait_for(|| { service.drain(&slots, |_| {}); service.heads.near(key).is_some() && service.reviews.queued() == 0 });
    drive.set_library_parked(true, false);
    let pages = PageSpec::for_view(Tier::Large, 1, &falcon_gpu::app_base_limits()).unwrap();
    let large = Demand { key, rank: 0, visible: true, size: [400, 300], tier: Tier::Large };
    service.request_pictures(snap, &mut slots, request(0..1, pages), &[large]);
    let ticket = service.entries[&key].job.ticket;
    assert_eq!(drive.queued_classes(), [ReadClass::Tile]);
    let base = Demand { size: [200, 150], tier: Tier::Medium, ..large };
    service.request_pictures(snap, &mut Restored(SlotAllocator::new(1), drive.clone()), request(0..1, pages), &[base]);
    assert_eq!(drive.queued_classes(), [ReadClass::Rest]);
    service.request_pictures(snap, &mut slots, request(0..1, pages), &[large]);
    assert_eq!(drive.queued_classes(), [ReadClass::Tile]);
    assert_eq!(service.entries[&key].job.ticket, ticket);
    drive.set_library_parked(false, false);
    wait_for(|| { service.drain(&slots, |_| {}); service.reads_in_flight() == 0 });
}

/// Falsifiers: cancel compatible pixels on a geometry change, include exact dimensions
/// in their key, or deliver the original reservation after the atlas is replaced.
#[test]
fn class_job_survives_same_class_resize_and_replacement_once() {
    let mut m = model(1);
    let snap = m.snapshot().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let (began_tx, began) = mpsc::channel();
    let (release, held) = mpsc::channel();
    let held = Arc::new(Mutex::new(held));
    let mut service = ThumbService::with(
        DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1),
        Gamut::Srgb, 0, Arc::new(head), Arc::new(|_| false),
        Arc::new(move |_, emit| {
            count.fetch_add(1, Ordering::SeqCst);
            emit(State::Soft, frame(20));
            began_tx.send(()).unwrap();
            held.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
            emit(State::Sharp, frame(200));
            Ok(())
        }), Arc::new(|_| ReviewPeek::Absent));
    let pages = spec(1);
    let mut first = SlotAllocator::new(pages.capacity());
    service.request_view(snap, &mut first, request(0..1, pages));
    wait_for(|| { service.drain(&first, |_| {}); began.try_recv().is_ok() });
    let key = PhotoKey { folder: 0, row: 0 };
    let old = service.entries[&key].job.clone();
    let mut replacement = SlotAllocator::new(pages.capacity());
    let mut resized = request(0..1, pages);
    resized.device_size = [110, 73];
    service.request_view(snap, &mut replacement, resized);
    let current = service.entries[&key].job.clone();
    assert_eq!(old.ticket, current.ticket);
    assert_ne!(old.reservation, current.reservation);
    release.send(()).unwrap();
    let mut sharp = false;
    wait_for(|| {
        service.drain(&replacement, |reply| {
            assert_eq!(reply.reservation, current.reservation);
            sharp |= reply.state == State::Sharp;
        });
        sharp && service.entries[&key].finished
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1, "one photo, one class, one decode");
}

/// Falsifiers: delete a started decode with its atlas slot, start it again on a
/// returning request, discard cacheable pixels solely because their slot was evicted,
/// or charge an obsolete slot as the first visible upload.
#[test]
fn started_class_job_survives_eviction_reattaches_and_caches_once() {
    let mut m = model(4);
    let snap = m.snapshot().unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let count = calls.clone();
    let (began_tx, began) = mpsc::channel();
    let (release, held) = mpsc::channel();
    let held = Arc::new(Mutex::new(held));
    let (finish, finishing) = mpsc::channel();
    let finishing = Arc::new(Mutex::new(finishing));
    let mut service = ThumbService::with(
        DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1),
        Gamut::Srgb, 0, Arc::new(head), Arc::new(|_| false),
        Arc::new(move |job, emit| {
            count.lock().unwrap().push(job.key.row);
            if job.key.row == 0 {
                emit(State::Soft, frame(20));
                began_tx.send(()).unwrap();
                held.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
            }
            emit(State::Sharp, Frame { rgba: [40, 100, 180, 255].repeat(512 * 341),
                w: 512, h: 341, gamut: Gamut::Srgb });
            if job.key.row == 0 { finishing.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap(); }
            Ok(())
        }), Arc::new(|_| ReviewPeek::Absent));
    service.store.lock().unwrap().trim(8 << 20);
    let pages = PageSpec::for_view(Tier::Large, 1, &falcon_gpu::app_base_limits()).unwrap();
    let mut slots = SlotAllocator::new(1);
    let ask = |service: &mut ThumbService, slots: &mut SlotAllocator, row: u32, visible: bool| {
        let demand = [Demand { key: PhotoKey { folder: 0, row }, rank: row as usize,
            visible, size: [300, 200], tier: Tier::Large }];
        service.request_pictures(snap, slots, ViewRequest { visible: row as usize..row as usize + 1,
            device_size: [300, 200], pages, output: Gamut::Srgb, colour_key: 0 }, &demand);
    };
    ask(&mut service, &mut slots, 0, true);
    wait_for(|| { service.drain(&slots, |_| {}); began.try_recv().is_ok() });
    let key = PhotoKey { folder: 0, row: 0 };
    let original = service.entries[&key].job.clone();
    ask(&mut service, &mut slots, 1, true);
    assert!(!slots.is_current(original.reservation));
    assert_eq!(service.entries[&key].job.ticket, original.ticket);
    ask(&mut service, &mut slots, 0, true);
    let reattached = service.entries[&key].job.clone();
    assert_eq!(reattached.ticket, original.ticket);
    assert_ne!(reattached.reservation, original.reservation);
    ask(&mut service, &mut slots, 2, true);
    assert!(!slots.is_current(reattached.reservation));
    assert!(service.entries.len() <= 2, "one resident and one running request");
    release.send(()).unwrap();
    wait_for(|| {
        service.drain(&slots, |ready| assert_ne!(ready.key, key, "an evicted slot cannot receive pixels"));
        service.store.lock().unwrap().state(&original.cache_key) == Some(State::Sharp)
    });
    assert!(!service.entries[&key].finished, "exercise cached pixels before Done");
    assert!(!service.store.lock().unwrap().first_upload(&original.cache_key, reattached.reservation));
    ask(&mut service, &mut slots, 0, true);
    let mut restored = false;
    service.drain(&slots, |ready| restored |= ready.key == key && ready.state == State::Sharp);
    assert!(restored, "a visible UI miss restores pixels that reached RAM before the worker ask");
    finish.send(()).unwrap();
    wait_for(|| { service.drain(&slots, |_| {}); service.entries[&key].finished });
    ask(&mut service, &mut slots, 2, true);
    ask(&mut service, &mut slots, 0, true);
    let mut completed_restore = false;
    service.drain(&slots, |ready| completed_restore |= ready.key == key && ready.state == State::Sharp);
    assert!(completed_restore, "a completed visible miss also uses its retained pixels");
    assert_eq!(calls.lock().unwrap().iter().filter(|&&row| row == 0).count(), 1,
        "one source identity/class starts once across eviction and return");
}

/// Falsifiers: require a new read when an intermediate covers the tile, treat the promoted
/// intermediate as a terminal source, or let a restored-only finished entry suppress an
/// enlargement using the same resolution class and atlas reservation.
#[test]
fn a_soft_preview_remains_visible_until_the_shared_base_is_ready() {
    let mut m = model(1);
    let snap = m.snapshot().unwrap();
    let key = PhotoKey { folder: 0, row: 0 };
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let mut service = ThumbService::with(
        DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1),
        Gamut::Srgb, 0, Arc::new(head), Arc::new(|_| false),
        Arc::new(move |_, emit| {
            count.fetch_add(1, Ordering::SeqCst);
            emit(State::Sharp, Frame { rgba: [40, 100, 180, 255].repeat(256 * 170),
                w: 256, h: 170, gamut: Gamut::Srgb });
            Ok(())
        }), Arc::new(|_| ReviewPeek::Absent));
    let cache_key = kept::Key::new(snap, key, Tier::Medium, [140, 93], Gamut::Srgb, 0, &Default::default());
    let preview = Frame { rgba: [50, 110, 190, 255].repeat(160 * 107), w: 160, h: 107, gamut: Gamut::Srgb };
    service.store.lock().unwrap().trim(1 << 20);
    service.store.lock().unwrap().insert(cache_key, State::Soft,
        roll_thumb::packed::Packed::new(&preview), false, None, None);
    let pages = PageSpec::for_view(Tier::Medium, 1, &falcon_gpu::app_base_limits()).unwrap();
    let mut slots = SlotAllocator::new(1);
    let ask = |service: &mut ThumbService, slots: &mut SlotAllocator, size| {
        service.request_pictures(snap, slots, ViewRequest { visible: 0..1, device_size: size,
            pages, output: Gamut::Srgb, colour_key: 0 }, &[Demand { key, rank: 0, visible: true, size, tier: Tier::Medium }]);
    };
    ask(&mut service, &mut slots, [140, 93]);
    let reservation = service.entries[&key].job.reservation;
    let mut soft = false;
    service.drain(&slots, |ready| {
        if ready.frame.as_ref().is_some_and(|frame| frame.w == 160) {
            soft = true;
            assert_eq!(ready.state, State::Soft);
            assert!(!ready.terminal);
        }
    });
    assert!(soft, "the intermediate remains visible while the base is made");
    ask(&mut service, &mut slots, [230, 153]);
    assert_eq!(service.entries[&key].job.reservation, reservation);
    let mut upgraded = false;
    wait_for(|| {
        service.drain(&slots, |ready| upgraded |= ready.state == State::Sharp && ready.frame.as_ref().is_some_and(|f| f.w == 256));
        upgraded && service.entries[&key].finished
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1, "the missing class result is made once");
}

/// Falsifier: omit demotion in request_view's entry-retention closures.
#[test]
fn b3_departed_heads_run_after_the_new_view() {
    let mut m = model(20);
    let snap = m.snapshot().unwrap();
    let (started_tx, started) = mpsc::channel();
    let (release, held) = mpsc::channel();
    let held = Arc::new(Mutex::new(held));
    let order = Arc::new(Mutex::new(Vec::new()));
    let seen = order.clone();
    let door = Arc::new(move |p: &Path, role| {
        let first = {
            let mut list = seen.lock().unwrap();
            list.push(p.to_path_buf());
            list.len() == 1
        };
        if first {
            started_tx.send(()).unwrap();
            held.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
        }
        head(p, role)
    });
    let mut s = ThumbService::with(
        DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1),
        Gamut::Srgb, 0, door, Arc::new(|_| false), Arc::new(|_, _| Ok(())),
        Arc::new(|_| ReviewPeek::Absent));
    let pages = spec(1);
    let mut slots = SlotAllocator::new(3);
    s.request_view(snap, &mut slots, request(0..3, pages));
    started.recv_timeout(Duration::from_secs(10)).unwrap();
    s.request_view(snap, &mut slots, request(10..13, pages));
    release.send(()).unwrap();
    wait_for(|| { s.drain(&slots, |_| {}); order.lock().unwrap().len() == 6 });
    let names: Vec<_> = order.lock().unwrap().iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert!(names[1..4].iter().all(|n| ["p000010.jpg", "p000011.jpg", "p000012.jpg"].contains(&n.as_str())), "{names:?}");
    assert_eq!(names.len(), 6, "departed dates still complete");
}

/// Falsifier: clear the page-window facts with cancel_pixels on a tier change.
#[test]
fn b3_tier_change_keeps_page_window_head_facts() {
    let mut m = model(3);
    let snap = m.snapshot().unwrap();
    let opens = Arc::new(AtomicUsize::new(0));
    let count = opens.clone();
    let mut s = ThumbService::with(
        DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1),
        Gamut::Srgb, 0, Arc::new(move |p, r| { count.fetch_add(1, Ordering::SeqCst); head(p, r) }),
        Arc::new(|_| false), Arc::new(|_, emit| { emit(State::Sharp, frame(1)); Ok(()) }),
        Arc::new(|_| ReviewPeek::Absent));
    let mut slots = SlotAllocator::new(3);
    s.request_view(snap, &mut slots, request(0..3, spec(1)));
    wait_for(|| { s.drain(&slots, |_| {}); s.entries.values().all(|e| e.finished) });
    assert_eq!(opens.load(Ordering::SeqCst), 3);
    // The bounded date-reader side table has moved past these photos.
    s.heads.keep_near(|_| false);
    let medium = PageSpec::for_view(Tier::Medium, 1, &falcon_gpu::app_base_limits()).unwrap();
    let mut slots = SlotAllocator::new(3);
    s.request_view(snap, &mut slots, request(0..3, medium));
    wait_for(|| { s.drain(&slots, |_| {}); s.entries.values().all(|e| e.finished) });
    assert_eq!(opens.load(Ordering::SeqCst), 3, "no second head open for any page-window tile");
}

/// Falsifier: discard compatible work when its atlas reservation changes.
#[test]
fn b3_same_batch_reservation_replacement_rebinds_job() {
    let mut m = model(4);
    let snap = m.snapshot().unwrap();
    let (started_tx, started) = mpsc::channel();
    let (release, held) = mpsc::channel();
    let held = Arc::new(Mutex::new(held));
    let first = Arc::new(AtomicUsize::new(0));
    let mut s = ThumbService::with(
        DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1),
        Gamut::Srgb, 0, Arc::new(move |p, r| {
            if first.fetch_add(1, Ordering::SeqCst) == 0 {
                started_tx.send(()).unwrap();
                held.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
            }
            head(p, r)
        }), Arc::new(|_| false), Arc::new(|_, _| Ok(())), Arc::new(|_| ReviewPeek::Absent));
    let mut slots = SlotAllocator::new(3);
    s.request_view(snap, &mut slots, request(2..3, spec(1)));
    started.recv_timeout(Duration::from_secs(10)).unwrap();
    let key = PhotoKey { folder: 0, row: 2 };
    s.queue(key, NearFacts::of(head(Path::new("unused"), FileRole::Finished)), true);
    let old = s.entries[&key].job.clone();
    // A new order places the old key far away. The first reservation evicts it; later in this
    // same batch the key returns, with a new reservation, before the final retention pass.
    slots.reorder(|k| Some(match k.row { 2 => 101, 3 => 100, _ => 99 }));
    s.request_view(snap, &mut slots, request(0..1, spec(1)));
    let replaced = s.entries[&key].job.reservation != old.reservation;
    let same_ticket = s.entries[&key].job.ticket == old.ticket;
    release.send(()).unwrap();
    wait_for(|| { s.drain(&slots, |_| {}); s.entries.values().all(|e| e.finished) });
    assert!(replaced, "exercise replacement within this batch");
    assert!(same_ticket, "the replacement receives the existing class job, without another decode");
}

/// Falsifier: ignore included_folders in queue_dates. An excluded folder never gets a head job.
#[test]
fn b3_review_excluded_folder_has_no_date_read() {
    let mut m = model(12);
    let snap = m.snapshot().unwrap();
    let excluded = RollSnapshot {
        revision: snap.revision, layout: snap.layout.clone(),
        review_counts: Default::default(), review_list: Default::default(),
            content: Arc::new(crate::roll_model::SnapshotContent {
                folder_sort: (crate::support::SortMethod::Name, false),
            folder_order: snap.folder_order, merge_layer: snap.merge_layer, helper_exclusions: snap.helper_exclusions, cut: snap.cut,
            date_progress: snap.date_progress, order: snap.order.clone(), folders: snap.folders.clone(), owner_folders: snap.owner_folders.clone(),
            progress: snap.progress, failed_folders: snap.failed_folders, date_reorders: snap.date_reorders,
            included_folders: HashSet::new(), order_builds: snap.order_builds, expanded: Default::default(),
            retained_adoptions: snap.retained_adoptions.clone(),
        }),
    };
    let mut s = ThumbService::with(DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1), Gamut::Srgb, 0,
        Arc::new(|_, _| panic!("excluded folder read")), Arc::new(|_| false),
        Arc::new(|_, _| panic!("no pixels asked")), Arc::new(|_| ReviewPeek::Absent));
    s.queue_dates(&excluded, 100);
    assert!(s.head_asked.is_empty());
    assert_eq!(s.heads.queued(), 0);
}

/// Falsifiers: use queue length alone as activity (a running/undrained head is missed),
/// seed real-read counts from remembered dates, or keep a no-read scan active after exhaustion.
#[test]
fn b42_date_work_tracks_running_reads_then_idle_without_counting_remembered_dates() {
    let mut model = model(4);
    let snapshot = model.snapshot().unwrap().clone();
    let (release, held) = mpsc::channel();
    let held = Arc::new(Mutex::new(held));
    let (begun, started) = mpsc::channel();
    let mut service = ThumbService::with(
        DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1), Gamut::Srgb, 0,
        Arc::new(move |p, role| {
            begun.send(()).unwrap(); held.lock().unwrap().recv().unwrap(); head(p, role)
        }), Arc::new(|_| false), Arc::new(|_, _| panic!("no pixels requested")), Arc::new(|_| ReviewPeek::Absent));
    service.queue_dates(&snapshot, 256);
    started.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(service.date_work(), DateWork { active: true, reads: 0 });
    for _ in 0..4 { release.send(()).unwrap(); }
    let slots = SlotAllocator::new(1);
    wait_for(|| { service.drain(&slots, |_| {}); service.date_work().reads == 4 });
    service.queue_dates(&snapshot, 256);
    assert_eq!(service.date_work(), DateWork { active: false, reads: 4 });

    model.dates(snapshot.order.photos.iter().map(|&key| (key, DateSlot::Known(100), 0)).collect());
    let deadline = Instant::now() + Duration::from_secs(10);
    let cached = loop {
        if let Some(snapshot) = model.snapshot().filter(|s| s.date_progress.read == 4) { break snapshot.clone(); }
        assert!(Instant::now() < deadline); std::thread::yield_now();
    };
    let mut remembered = ThumbService::with(
        DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1), Gamut::Srgb, 0,
        Arc::new(|_, _| panic!("remembered date was reread")), Arc::new(|_| false),
        Arc::new(|_, _| panic!("no pixels requested")), Arc::new(|_| ReviewPeek::Absent));
    remembered.queue_dates(&cached, 256);
    assert_eq!(remembered.date_work(), DateWork { active: false, reads: 0 });
}

#[test]
fn timeline_file_sort_queues_no_capture_or_placement_reads() {
    use crate::{roll_model::{Cut, TimelineLevel}, support::SortMethod};
    let mut model = model(4);
    let mut service = ThumbService::with(
        DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1), Gamut::Srgb, 0,
        Arc::new(|_, _| panic!("file-time ordering submitted a capture read")), Arc::new(|_| false),
        Arc::new(|_, _| panic!("no tiles requested")), Arc::new(|_| ReviewPeek::Absent));
    for method in [SortMethod::Modified, SortMethod::Created] {
        model.timeline_sort((method, false));
        model.cut(Cut::Timeline(TimelineLevel::Days));
        let deadline = Instant::now() + Duration::from_secs(10);
        let snapshot = loop {
            if let Some(s) = model.snapshot().filter(|s| s.order.timeline.as_ref().is_some_and(|i| i.sort().0 == method)) {
                break s.clone();
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        };
        assert!(!service.queue_dates(&snapshot, 256));
        assert_eq!(service.date_work(), DateWork { active: false, reads: 0 });
        assert!(service.head_asked.is_empty());
        assert!(service.date_plan.is_none());
        assert!(!snapshot.date_progress.putting_in_order && snapshot.date_progress.complete);
    }
}

#[test]
fn timeline_file_sort_retires_only_queued_dates_and_resumes_the_folder_cursor() {
    use crate::{roll_model::{Cut, TimelineLevel}, support::SortMethod};
    let mut model = model(4);
    let folder = model.snapshot().unwrap().clone();
    let (release, hold) = mpsc::channel();
    let hold = Mutex::new(hold);
    let (begun, started) = mpsc::channel();
    let mut service = ThumbService::with(
        DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1), Gamut::Srgb, 0,
        Arc::new(move |p, role| {
            let _ = begun.send(());
            hold.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
            head(p, role)
        }), Arc::new(|_| false), Arc::new(|_, _| panic!("no tiles requested")), Arc::new(|_| ReviewPeek::Absent));
    service.queue_dates(&folder, 256);
    started.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(service.heads.queued(), 3);
    model.timeline_sort((SortMethod::Modified, false));
    model.cut(Cut::Timeline(TimelineLevel::Days));
    let mut file = None;
    wait_for(|| {
        file = model.snapshot().filter(|s| s.cut != Cut::Folder && !s.reads_timeline_dates()).cloned();
        file.is_some()
    });
    service.queue_dates(&file.unwrap(), 256);
    assert_eq!(service.heads.queued(), 0);
    let slots = SlotAllocator::new(1);
    release.send(()).unwrap();
    wait_for(|| { service.drain(&slots, |_| {}); service.date_work().reads == 1 });
    service.queue_dates(&folder, 256);
    for _ in 0..3 { release.send(()).unwrap(); }
    wait_for(|| { service.drain(&slots, |_| {}); service.date_work().reads == 4 });
    assert!(service.heads.idle());
}


/// Falsifier: count the parked heads against the first group's 1,024 queued reads.
/// An earlier screen filled the queue. Rank zero in the new order belongs to another folder.
#[test]
fn parked_first_group_can_submit_a_date_past_a_full_quiet_queue() {
    let mut model = model(1024);
    model.folder_sort((crate::support::SortMethod::Taken, false));
    let until = Instant::now() + Duration::from_secs(10);
    let list = loop {
        assert!(Instant::now() < until, "the capture-date order did not publish");
        if let Some(snapshot) = model.snapshot().filter(|s| s.folder_sort.0 == crate::support::SortMethod::Taken) {
            break snapshot.clone();
        }
        std::thread::yield_now();
    };
    let drive = DriveScheduler::new(crate::support::volume::VolumeKind::SpinningDisk, 1, 1);
    drive.set_library_parked(true, false);
    let (seen, read) = mpsc::channel();
    let mut service = ThumbService::with(drive, Gamut::Srgb, 0, Arc::new(move |p, role| {
        let _ = seen.send(());
        head(p, role)
    }), Arc::new(|_| false), Arc::new(|_, _| Ok(())), Arc::new(|_| ReviewPeek::Absent));
    let record = &list.folders[&0].record;
    for row in 0..1024 {
        service.heads.request(PhotoKey { folder: 7, row }, ReadClass::Rest, record, Path::new("quiet"), 7);
    }
    assert_eq!(service.heads.queued(), 1024);
    service.await_first(true);
    service.photo_waits(crate::roll_picture::PhotoWaits { parked: true, ..Default::default() });
    service.queue_dates(&list, 256);
    read.recv_timeout(Duration::from_secs(5)).expect("the first group must get a reader");
    assert_eq!(service.heads.unawaited_queued(), 1024);
}

/// Falsifier: ignore the unsure flag when assigning within-day priorities. The uncertain row then
/// waits behind the other offscreen row of the visible day on this one-slot seeking drive.
#[test]
fn b4_timeline_heads_prioritize_tiles_then_unsure_days_then_quiet_without_cloud_reads() {
    use crate::{library_record::{FileFacts,FolderRecord},roll_model::{Cut,TimelineLevel}};
    let mut model = model(6);
    let key = |row| PhotoKey {folder:0,row};
    let times = [0,86400,86410,86420,172800,259200];
    model.dates(times.iter().enumerate().map(|(row,t)| (key(row as u32),DateSlot::Known(*t),0)).collect());
    model.cut(Cut::Timeline(TimelineLevel::Days));
    let until = Instant::now()+Duration::from_secs(10);
    loop {
        assert!(Instant::now()<until);
        if model.snapshot().is_some_and(|s| s.cut == Cut::Timeline(TimelineLevel::Days)) {break;}
        std::thread::yield_now();
    }
    let original = model.snapshot().unwrap();
    let mut folders = original.folders.clone();
    let node = folders.get_mut(&0).unwrap();
    let shots = node.record.shots(&node.path);
    let mut record = FolderRecord::from_shots(node.record.folder,node.record.tags,&shots,|p|Some(FileFacts {
        len:1,modified:None,cloud:p.ends_with("p000005.jpg"),hidden_system:false }));
    for (row,t) in times.into_iter().enumerate() {record.set_estimate(row,t,row==3);}
    node.record=Arc::new(record);
    let snap = RollSnapshot {
        revision:original.revision, layout:original.layout.clone(),
        review_counts: Default::default(), review_list: Default::default(),
            content: Arc::new(crate::roll_model::SnapshotContent {
                folder_sort: (crate::support::SortMethod::Name, false),
            folder_order: original.folder_order, merge_layer:original.merge_layer, helper_exclusions:original.helper_exclusions, cut:original.cut,
            date_progress:original.date_progress, order:original.order.clone(), folders, owner_folders: original.owner_folders.clone(),
            progress:original.progress, failed_folders:original.failed_folders, date_reorders:original.date_reorders,
            included_folders:original.included_folders.clone(), order_builds:original.order_builds, expanded: Default::default(),
            retained_adoptions: original.retained_adoptions.clone(),
        }),
    };
    let drive = DriveScheduler::new(crate::support::volume::VolumeKind::SpinningDisk,1,1);
    let (release,wait)=mpsc::channel(); let wait=Arc::new(Mutex::new(wait));
    let (begun,started)=mpsc::channel(); let (done,_)=mpsc::channel();
    let blocker=ReadScheduler::on(drive.clone(),move |_:&u32| {begun.send(()).unwrap();wait.lock().unwrap().recv().unwrap();},|_|false,done);
    blocker.submit(0,ReadClass::Clicked,0,0,Vec::new());
    started.recv_timeout(Duration::from_secs(10)).unwrap();
    let order=Arc::new(Mutex::new(Vec::new()));let got=order.clone();
    let mut service=ThumbService::with(drive,Gamut::Srgb,0,Arc::new(move |p,role| {
        assert!(!p.ends_with("p000005.jpg"),"cloud reader must never run");
        let row=p.file_stem().unwrap().to_str().unwrap().trim_start_matches('p').parse::<u32>().unwrap();
        #[cfg(windows)] {
            use windows::Win32::System::Threading::{GetCurrentThread,GetThreadPriority,THREAD_PRIORITY_BELOW_NORMAL};
            // SAFETY: query this reader thread's current native priority without changing it.
            let actual=unsafe {GetThreadPriority(GetCurrentThread())};
            assert_eq!(actual,if row==0||row==4 {THREAD_PRIORITY_BELOW_NORMAL.0}else{0});
        }
        got.lock().unwrap().push(row);
        head(p,role)
    }),Arc::new(|p|p.ends_with("p000005.jpg")),Arc::new(|_,emit|{emit(State::Sharp,frame(128));Ok(())}),Arc::new(|_|ReviewPeek::Absent));
    let mut slots=SlotAllocator::new(2);
    service.request_view(&snap,&mut slots,request(1..2,spec(1)));
    service.queue_timeline_dates(&snap,1..2,100,1024);
    assert!(!service.head_asked.contains(&key(5)));
    release.send(()).unwrap();
    let until=Instant::now()+Duration::from_secs(10);let mut dates=HashMap::new();
    loop {
        assert!(Instant::now()<until);
        for (photo,date,_) in service.drain(&slots, |_|{}).dates {dates.insert(photo,date);}
        if dates.len()==5 && service.entries.values().all(|e|e.finished) {break;}
        std::thread::yield_now();
    }
    assert_eq!(*order.lock().unwrap(),[1,3,2,0,4]);
    assert!(dates.values().all(|v|matches!(v,DateSlot::Known(_))),"tile and date reads feed one result stream");
    service.queue_timeline_dates(&snap,1..2,100,1024);
    assert_eq!(service.heads.queued(),0,"each photo read once, including the tile head");
    service.cancel();
}


/// O3 measurement through the actual production planner, with zero scheduling budget (no reads).
/// Falsifier: build the plan from every rank instead of the groups in view; PLAN_VISITS then grows
/// to 300,000. Timing is reported; the deterministic visited-row bound is the regression check.
#[test]
fn b4_review_plan_rebuild_at_three_hundred_thousand() {
    use crate::roll_model::{Cut,TimelineLevel};
    let mut model=model(300_000);
    model.dates((0..300_000).map(|row|(PhotoKey {folder:0,row},DateSlot::Known(i64::from(row/300)*86400+i64::from(row%300)),0)).collect());
    model.cut(Cut::Timeline(TimelineLevel::Days));
    let until=Instant::now()+Duration::from_secs(60);
    loop {
        assert!(Instant::now()<until);
        if model.snapshot().is_some_and(|s|s.cut==Cut::Timeline(TimelineLevel::Days) && s.order.timeline.as_ref().unwrap().days.groups.len()==1000) {break;}
        std::thread::yield_now();
    }
    let original=model.snapshot().unwrap();
    let mut folders=original.folders.clone();
    let record=Arc::make_mut(&mut folders.get_mut(&0).unwrap().record);
    for row in 0..300_000 {record.set_date(row,DateSlot::Unread);}
    let snapshot=RollSnapshot {
        revision:original.revision, layout:original.layout.clone(),
        review_counts: Default::default(), review_list: Default::default(),
            content: Arc::new(crate::roll_model::SnapshotContent {
                folder_sort: (crate::support::SortMethod::Name, false),
            folder_order: original.folder_order, merge_layer:original.merge_layer, helper_exclusions:original.helper_exclusions, cut:original.cut,
            date_progress:original.date_progress, order:original.order.clone(), folders, owner_folders: original.owner_folders.clone(),
            progress:original.progress, failed_folders:original.failed_folders, date_reorders:original.date_reorders,
            included_folders:original.included_folders.clone(), order_builds:original.order_builds, expanded: Default::default(),
            retained_adoptions: original.retained_adoptions.clone(),
        }),
    };
    let mut service=ThumbService::with(DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd,1,1),Gamut::Srgb,0,
        Arc::new(|_,_|panic!("measurement must not read")),Arc::new(|_|false),Arc::new(|_,_|panic!("no pixels requested")),Arc::new(|_|ReviewPeek::Absent));
    let mut times=Vec::new();let mut max_visits=0;
    for day in [500,501,400,650,500,100,800,500,501] {
        timeline::PLAN_VISITS.with(|n|n.set(0));
        let now=Instant::now();
        service.queue_timeline_dates(&snapshot,day*300+50..day*300+90,0,1024);
        times.push(now.elapsed());
        max_visits=max_visits.max(timeline::PLAN_VISITS.with(|n|n.get()));
    }
    times.sort();
    eprintln!("O3 actual planner 300000: median={:?} max={:?} visits={max_visits}",times[4],times[8]);
    assert!(max_visits<=600,"date planning only visits the groups in view");
}

#[path = "placement_tests.rs"]
mod placement_tests;

/// An independent, uniformly coloured JPEG embedded in the thumbnail IFD.
fn with_camera_preview(main: Vec<u8>, preview: &[u8]) -> Vec<u8> {
    // Empty primary IFD at 8, thumbnail IFD at 14, JPEG at 44.
    let mut exif = b"Exif\0\0II\x2a\0\x08\0\0\0\0\0\x0e\0\0\0\x02\0".to_vec();
    for (tag, value) in [(0x0201u16, 44u32), (0x0202, preview.len() as u32)] {
        exif.extend(tag.to_le_bytes());
        exif.extend(4u16.to_le_bytes());
        exif.extend(1u32.to_le_bytes());
        exif.extend(value.to_le_bytes());
    }
    exif.extend(0u32.to_le_bytes());
    exif.extend(preview);
    let mut bytes = vec![0xff, 0xd8, 0xff, 0xe1];
    bytes.extend(u16::try_from(exif.len() + 2).unwrap().to_be_bytes());
    bytes.extend(exif);
    bytes.extend(&main[2..]);
    bytes
}

fn sharp_zoom_tile(columns: usize, preview_width: u32) -> (Frame, u32) {
    use crate::roll_layout::{FixedCells, RollLayout, Viewport};
    let viewport = Viewport::at(3840. / 1.5, 1.5);
    let width = viewport.photo_columns().step(CellSize::LARGE.width, 7 - columns as i32).unwrap();
    let layout = FixedCells::ungrouped(viewport, CellSize::from_width(width), 8);
    let tile = layout.tile_rect(0).unwrap();
    assert_eq!(layout.rows_in(tile.y..tile.y + 1.0)[0].ranks.len(), columns);
    let size = [tile.w, tile.h].map(|side| (side * viewport.scale).round() as u32);
    let tier = tier_for(f64::from(size[0]), f64::from(size[1]));
    assert_eq!(tier, Tier::HighDpi);

    let serial = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("falcon-zoom-{}-{columns}-{preview_width}-{serial}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    struct Scratch(PathBuf);
    impl Drop for Scratch { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    let _scratch = Scratch(dir.clone());
    let jpeg = |w, h, rgb: [u8; 3]| falcon_decode::encode_jpeg_rgb(&rgb.repeat((w * h) as usize), w, h, 85).unwrap();
    let main = jpeg(2400, 1600, [230, 30, 30]);
    let preview = jpeg(preview_width, preview_width * 2 / 3, [30, 30, 230]);
    std::fs::write(dir.join("generated.jpg"), with_camera_preview(main, &preview)).unwrap();
    let mut model = RollModel::start(
        Arc::new(falcon_decode::walk::DiskLister), dir,
        crate::roll_view::app_walk_config(), viewport, CellSize::from_width(width),
    ).unwrap();
    wait_for(|| {
        model.install_ready(4);
        model.snapshot().is_some_and(|s| s.progress == Progress::Finished)
    });
    let snapshot = model.snapshot().unwrap();
    let mut service = ThumbService::new(
        DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1),
        Gamut::Srgb, 0,
    );
    let pages = PageSpec::for_view(tier, 1, &falcon_gpu::app_base_limits()).unwrap();
    let mut slots = SlotAllocator::new(pages.capacity());
    service.request_view(snapshot, &mut slots, ViewRequest { device_size: size, ..request(0..1, pages) });
    let mut soft = false;
    let mut sharp = None;
    wait_for(|| {
        service.drain(&slots, |ready| {
            if ready.state == State::Sharp {
                assert!(soft, "the soft base arrives first");
                sharp = ready.frame;
            } else if ready.state == State::Soft {
                soft = true;
            }
        });
        sharp.is_some()
    });
    (sharp.unwrap(), size[0])
}

/// Falsifier: ask the reader for 2048 even though the 1620 px preview covers the tile.
#[test]
fn roll_sharp_zoom_three_columns_uses_the_camera_preview() {
    let (sharp, width) = sharp_zoom_tile(3, 1620);
    assert_eq!(width, 1268);
    assert!(sharp.rgba[2] > sharp.rgba[0], "sharp pixels must be from the blue preview");
    assert_eq!(sharp.w.max(sharp.h), width);
}

/// Falsifiers: accept the preview below the two-column size or ask the main reader for 2048.
#[test]
fn roll_sharp_zoom_two_columns_uses_the_main_jpeg_at_tile_size() {
    let (sharp, width) = sharp_zoom_tile(2, 1620);
    assert_eq!(width, 1905);
    assert!(sharp.rgba[0] > sharp.rgba[2], "sharp pixels must be from the red main JPEG");
    assert_eq!(sharp.w.max(sharp.h), width, "the main decode fits the two-column tile");
}

/// Falsifiers: accept a preview just below the fitted tile width or keep the class-sized target.
#[test]
fn roll_sharp_zoom_refuses_a_preview_just_below_tile_size() {
    let (sharp, width) = sharp_zoom_tile(3, 1248);
    assert_eq!(width, 1268);
    assert!(sharp.rgba[0] > sharp.rgba[2], "the undersized blue preview must stay soft");
    assert_eq!(sharp.w.max(sharp.h), width);
}

#[test]
fn shared_thumb_both_views_decode_once_and_preserve_photo_bytes() {
    shared_thumb_both_orders(None);
}

/// Both routes reach the entropy decoder only for an eligible main image. Changing the
/// setting when the Library publishes its base must affect the next request, not its upgrade.
#[test]
fn progressive_switch_routes_live_grid_and_library_and_keeps_each_request() {
    use falcon_decode::{roll_thumb::COMPACT_RUNS, set_faster_progressive_thumbnails as switch};
    use crate::shared_thumb::Sources;
    // The live setting is process-wide. Only this test changes it in its child, even in
    // a parallel suite that opens other Library views at the same time.
    const CHILD: &str = "FALCON_TEST_THUMBNAIL_SWITCH_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let thread = std::thread::current();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", thread.name().unwrap(), "--nocapture"])
            .env(CHILD, "1").output().unwrap();
        assert!(child.status.success(), "isolated thumbnail switch test failed: {}",
            String::from_utf8_lossy(&child.stderr));
        assert!(String::from_utf8_lossy(&child.stdout).contains("1 passed"), "child ran the named test");
        return;
    }
    struct Restore(bool, PathBuf);
    impl Drop for Restore {
        fn drop(&mut self) {
            switch(self.0);
            let _ = std::fs::remove_file(&self.1);
        }
    }
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!("falcon-prog-thumb-{}-{nonce}.jpg", std::process::id()));
    let _restore = Restore(falcon_decode::faster_progressive_thumbnails(), path.clone());
    // Both requested long sides fit at one eighth of this JPEG.
    let (w, h) = (4104u16, 256u16);
    let gray: Vec<u8> = (0..usize::from(w)*usize::from(h)).map(|i| ((i ^ (i >> 5)) & 255) as u8).collect();
    let mut jpeg = Vec::new();
    let mut enc = jpeg_encoder::Encoder::new(&mut jpeg, 90);
    enc.set_progressive_scans(4);
    enc.encode(&gray, w, h, jpeg_encoder::ColorType::Luma).unwrap();
    std::fs::write(&path, jpeg).unwrap();
    let shot = Shot { id: 0, name: String::new(), has_raw: false, has_jpg: true, kind: SrcKind::Jpeg,
        jpg: Some(path.clone()), raw: None, sniffed: None, cloud_placeholder: false };
    let header = falcon_decode::head::read_file_facts(&path, FileRole::Finished);
    let base = falcon_decode::browse_frame_rgba(&shot, crate::THUMB_DIM, true, falcon_decode::Lane::Thumb).unwrap();
    let large = falcon_decode::browse_frame_rgba(&shot, Tier::Large.side(), true, falcon_decode::Lane::Thumb).unwrap();
    let expected_large = falcon_decode::downscale_rgba(&large.rgba, large.w, large.h, Tier::Large.side());
    let key = PhotoKey { folder: 0, row: 0 };
    let reservation = SlotAllocator::new(1).reserve(SlotKey { folder: 0, row: 0 }, 0).unwrap();
    for enabled in [false, true] {
        switch(enabled);
        let before = COMPACT_RUNS.get();
        let photo = Sources::default().get(&shot, crate::THUMB_DIM).unwrap();
        assert_eq!(COMPACT_RUNS.get() - before, usize::from(enabled), "grid/filmstrip entropy route");
        assert!(photo.pixels.as_bytes() == base.rgba.as_slice());
        let job = Job { sources: Some(Sources::default()), base_ready: false, measure_decode: None, retain: true,
            ticket: 1, generation: 0, cache_key: kept::Key::new(model(1).snapshot().unwrap(), key, Tier::Large,
                [512; 2], Gamut::Srgb, 0, &Default::default()), key, reservation, tier: Tier::Large,
            shot: shot.clone(), near: NearFacts::of(header.clone()), output: Gamut::Srgb,
            device_size: [512; 2], fill: false, picture_file: Default::default() };
        let before = COMPACT_RUNS.get();
        let mut publications = Vec::new();
        decode_shared(&job, &mut |state, frame, tier, _| {
            publications.push((state, tier));
            if tier == Tier::Medium {
                assert!(frame.rgba == base.rgba);
                switch(!enabled);
            } else {
                assert_eq!((frame.w, frame.h), (expected_large.1, expected_large.2));
                assert!(frame.rgba == expected_large.0);
            }
            true
        }).unwrap();
        assert_eq!(publications, [(State::Soft, Tier::Medium), (State::Sharp, Tier::Large)]);
        assert_eq!(COMPACT_RUNS.get() - before, 2 * usize::from(enabled), "Library base and upgrade entropy route");
    }
}

#[test]
fn camera_preview_serves_filmstrip_grid_and_library_in_either_order() {
    shared_thumb_both_orders(Some((1200, 800)));
}

#[test]
fn refused_camera_preview_keeps_main_image_bytes_in_either_order() {
    shared_thumb_both_orders(Some((384, 384)));
}

fn shared_thumb_both_orders(preview_size: Option<(u32, u32)>) {
    use crate::{shared_thumb::Sources, support::ThumbReq, tick::ThumbPixels};
    use std::sync::atomic::{AtomicBool, AtomicU32};
    let serial = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("falcon-shared-thumb-{}-{serial}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    struct Scratch(PathBuf);
    impl Drop for Scratch { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    let _scratch = Scratch(dir.clone());
    let path = dir.join(serial.to_string()).with_extension("jpg");
    let rgb: Vec<_> = (0..480 * 320 * 3).map(|i| ((i * 19 + i / 33) % 251) as u8).collect();
    let main = falcon_decode::encode_jpeg_rgb(&rgb, 480, 320, 94).unwrap();
    let bytes = if let Some((pw, ph)) = preview_size {
        let mut preview = Vec::with_capacity((pw * ph * 3) as usize);
        for y in 0..ph {
            for x in 0..pw {
                let v = ((x / 7 + y / 11) % 64) as u8;
                preview.extend([18 + v, 160 - v, 77 + v]);
            }
        }
        let preview = falcon_decode::encode_jpeg_rgb(&preview, pw, ph, 85).unwrap();
        with_camera_preview(main, &preview)
    } else { main };
    std::fs::write(&path, bytes).unwrap();
    falcon_decode::write_xmp_sidecar(&falcon_decode::sidecar_path_for(&path, false), 6).unwrap();
    let shot = falcon_decode::scan_folder(&dir).unwrap().remove(0);
    let target = Gamut::DisplayP3;
    let baseline = falcon_decode::browse_frame_rgba(&shot, crate::THUMB_DIM, true, falcon_decode::Lane::Thumb).unwrap();
    let base = crate::support::note_orientation(falcon_decode::read_orientation(&shot, false));
    assert_ne!(base, 0, "fixture sidecar supplies a base rotation");
    let header = falcon_decode::head::read_file_facts(&path, FileRole::Finished);
    assert_eq!(header.embedded.len(), usize::from(preview_size.is_some()));
    let accepted = preview_size == Some((1200, 800));
    let (mut rgba, width, height, gamut) = if accepted {
        let mut file = std::fs::File::open(&path).unwrap();
        let expected = roll_thumb::shared_preview(&mut file, &header, crate::THUMB_DIM, None).unwrap();
        (expected.rgba, expected.w, expected.h, expected.gamut)
    } else {
        (baseline.rgba, baseline.w, baseline.h, falcon_decode::frame_source_gamut(&shot, baseline.source))
    };
    let near = NearFacts::of(header);
    let expected_mip = falcon_decode::downscale_frost_rgba(&rgba, width, height, crate::BLUR_DIM);
    falcon_color::transform_rgba(&mut rgba, gamut, target);
    let key = PhotoKey { folder: 0, row: 0 };
    let reservation = SlotAllocator::new(1).reserve(SlotKey { folder: 0, row: 0 }, 0).unwrap();
    for (grid_first, auto) in [(true, true), (false, true), (true, false), (false, false)] {
        let applies = crate::support::compose_turns(auto, base, 1);
        let (reference, w, h) = falcon_decode::rotate_rgba(&rgba, width, height, applies);
        let sources = Sources::default();
        let grid = || {
            let (tx, rx) = std::sync::mpsc::channel();
            let film = crate::Film::new();
            let ctx = crate::ThumbWorkerCtx {
                sources: sources.clone(),
                shots: Arc::new(std::sync::Mutex::new(crate::identity::LiveList::unlanded(vec![shot.clone()]))),
                generation: Arc::new(AtomicU64::new(0)), thumb_res_tx: tx,
                output_gamut: Arc::new(AtomicU32::new(target.to_i32() as u32)),
                thumb_failed: film.failed.clone(), frost_map: film.frost.clone(), cloud_skipped: film.cloud_skipped.clone(),
                auto_orient: Arc::new(AtomicBool::new(auto)), orient_cache: Arc::new(std::sync::Mutex::new(crate::OrientCache::new())),
            };
            crate::run_thumb_job(&ctx, ThumbReq::explicit(0, 0, 1));
            let (_, _, payload, gw, gh, _, _, _) = rx.recv().unwrap();
            assert_eq!((gw, gh), (w, h));
            assert!(&*payload == reference.as_slice(), "grid RGBA matches the original production recipe");
            let ThumbPixels::Shared(display) = payload else { panic!("missing grid pixels") };
            let frost = ctx.frost_map.lock().unwrap();
            let mip = frost.values().next().expect("worker retained a frost mip");
            assert!(&*mip.0 == expected_mip.0.as_slice());
            assert_eq!((mip.1, mip.2, mip.3), (expected_mip.1, expected_mip.2, gamut));
            display.photo
        };
        let mut cache_key = kept::Key::new(model(1).snapshot().unwrap(), key, Tier::Medium,
            [256; 2], target, if auto { 0 } else { AUTO_OFF }, &Default::default());
        cache_key.change.turns = 1;
        let mut job = Job { sources: Some(sources.clone()), base_ready: false, measure_decode: None, retain: true,
            ticket: 1, generation: 0, cache_key, key, reservation, tier: Tier::Medium,
            shot: shot.clone(), near: near.clone(), output: target, device_size: [256; 2], fill: false, picture_file: Default::default() };
        let library = |job: &Job| {
            let mut result = None;
            decode_shared(job, &mut |state, frame, class, shared| {
                assert_eq!((state, class), (State::Sharp, Tier::Medium));
                assert_eq!((frame.w, frame.h), (w, h));
                assert!(frame.rgba == reference, "Library presentation matches the original grid");
                result = shared;
                true
            }).unwrap();
            result.unwrap()
        };
        let before = crate::shared_thumb::MAIN_IMAGE_READS.get();
        let (grid_photo, library_display) = if grid_first { (grid(), library(&job)) } else {
            let library_display = library(&job); (grid(), library_display)
        };
        assert!(Arc::ptr_eq(&grid_photo, &library_display.photo));
        assert_eq!(grid_photo.source_dims, Some((480, 320)), "the original stored dimensions in either request order");
        assert_eq!(crate::shared_thumb::MAIN_IMAGE_READS.get() - before, usize::from(!accepted),
            "covering previews bypass the master, refused and absent previews read it once");
        assert_eq!(sources.reads(), 1, "one physical source decode in either direction");
        job.tier = Tier::Large;
        job.device_size = [512; 2];
        let mut stages = Vec::new();
        decode_shared(&job, &mut |state, frame, class, _| {
            stages.push((state, class, frame.w.max(frame.h)));
            true
        }).unwrap();
        assert_eq!(stages[0], (State::Soft, Tier::Medium, crate::THUMB_DIM));
        assert_eq!((stages.last().unwrap().0, stages.last().unwrap().1), (State::Sharp, Tier::Large));
        assert_eq!(sources.reads(), 1, "the warm base is shown without another source read");
        if accepted && grid_first {
            // A cold Large tile can make both stops in one pass. Its base must be
            // byte-identical to an independent grid request, including after turning.
            let fresh = Sources::default();
            job.sources = Some(fresh.clone());
            let mut from_large = None;
            let mut sharp = None;
            decode_shared(&job, &mut |state, frame, class, shared| {
                if class == Tier::Medium {
                    assert_eq!(state, State::Soft);
                    assert!(frame.rgba == reference);
                    from_large = shared;
                } else if state == State::Sharp {
                    sharp = Some(frame);
                }
                true
            }).unwrap();
            let from_large = from_large.unwrap();
            assert!(Arc::ptr_eq(&from_large.photo, &fresh.get(&shot, crate::THUMB_DIM).unwrap()));
            assert_eq!(fresh.reads(), 1);
            let expected = roll_thumb::decode_covering_from_file(&shot, &facts(&job), None, auto, job.tier.side()).unwrap();
            let expected = turned(expected, job.cache_key.change.turns as u8);
            let sharp = sharp.unwrap();
            assert_eq!((sharp.w, sharp.h, sharp.gamut), (expected.w, expected.h, expected.gamut));
            assert!(sharp.rgba == expected.rgba, "Large keeps its independent higher-resolution pixels");
        }
    }
    let sources = Sources::default();
    let meet = std::sync::Barrier::new(2);
    let (left, right) = std::thread::scope(|scope| {
        let run = || { meet.wait(); sources.get(&shot, crate::THUMB_DIM).unwrap() };
        let left = scope.spawn(run);
        (run(), left.join().unwrap())
    });
    assert!(Arc::ptr_eq(&left, &right));
    assert_eq!(sources.reads(), 1, "simultaneous requests join the same decode");
    sources.forget(&shot);
    assert!(!Arc::ptr_eq(&left, &sources.get(&shot, crate::THUMB_DIM).unwrap()),
        "an explicit file-change signal wins even while another view holds the old pixels");

}

#[test]
fn shared_thumb_resolution_counts_follow_the_presets_on_each_display() {
    let mut m = model(1);
    let snap = m.snapshot().unwrap();
    for scale in [1.0, 1.5, 2.0] {
        for (preset, base) in [(CellSize::SMALL, true), (CellSize::MEDIUM, true), (CellSize::LARGE, false)] {
            let sizes = Arc::new(Mutex::new(Vec::new()));
            let seen = sizes.clone();
            let mut service = ThumbService::with(
                DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1),
                Gamut::Srgb, 0, Arc::new(head), Arc::new(|_| false),
                Arc::new(move |job, emit| { seen.lock().unwrap().push(job.class_size()[0]); emit(State::Sharp, frame(1)); Ok(()) }),
                Arc::new(|_| ReviewPeek::Absent));
            let size = [preset.width * scale, preset.height * scale];
            let class = requested_tier(size, scale, base);
            let spec = PageSpec::for_view(class, 1, &falcon_gpu::app_base_limits()).unwrap();
            let mut slots = SlotAllocator::new(spec.capacity());
            let mut request = request(0..1, spec);
            request.device_size = size.map(|v| v.ceil() as u32);
            service.request_view(snap, &mut slots, request);
            wait_for(|| { service.drain(&slots, |_| {}); service.entries.values().all(|e| e.finished) });
            let expected = if base { crate::THUMB_DIM } else if scale == 1.0 { 512 } else { 1024 };
            assert_eq!(&*sizes.lock().unwrap(), &[expected], "logical width {} at scale {scale}", preset.width);
        }
    }
    for scale in [1., 1.5, 2.] {
        let limit = shared_thumb_limit(scale);
        assert_eq!(requested_tier([limit, 10.], scale, false), Tier::Medium);
        assert_ne!(requested_tier([limit + 0.001, 10.], scale, false), Tier::Medium);
    }
    assert_eq!(shared_thumb_limit(1.), shared_thumb_limit(1.5));
    assert_eq!(shared_thumb_limit(2.), 256. * 1.15 * (2. / 1.5));
}

#[test]
fn addendum58_o5_visible_badges_overtake_queued_background_counts() {
    let snapshot = crate::library_open::tests::snapshot(vec![1, 1]);
    let drive = DriveScheduler::new(crate::support::volume::VolumeKind::SpinningDisk, 1, 1);
    let paths = snapshot.folders.clone();
    let (seen, reads) = mpsc::channel();
    let (release, hold) = mpsc::channel();
    let hold = Mutex::new(hold);
    let mut service = ThumbService::with(
        drive, Gamut::Srgb, 0, Arc::new(head), Arc::new(|_| false),
        Arc::new(|_, _| panic!()),
        Arc::new(move |path| {
            let (&ix, _) = paths.iter().find(|(_, n)| n.path.as_path() == path).unwrap();
            seen.send(ix).unwrap();
            if ix == 0 {
                hold.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
            }
            ReviewPeek::Absent
        }),
    );
    service.ask_review(&snapshot, 0);
    let timeout = Duration::from_secs(10);
    assert_eq!(reads.recv_timeout(timeout).unwrap(), 0);
    service.count_scope(&snapshot);
    service.ask_review(&snapshot, 2);
    service.count_scope(&snapshot);
    release.send(()).unwrap();
    assert_eq!(reads.recv_timeout(timeout).unwrap(), 2);
    assert_eq!(reads.recv_timeout(timeout).unwrap(), 1);
}

#[test]
fn review_counts58_count_publication_keeps_bound_file_plans() {
    let mut m = model(2);
    let shown = m.snapshot().unwrap().clone();
    let (_, confirmation) = m.file_scope(&shown).into_parts();
    m.review_page(crate::roll_model::ReviewPage {
        folder: 0, listing: shown.folders[&0].record.listing_read,
        revision: shown.review_counts.source_revision, rows: Some(vec![(0, 8)]),
    });
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(Instant::now() < until);
        let latest = m.snapshot().unwrap();
        if latest.review_counts.picks == 1 {
            assert!(confirmation.is_current() && confirmation.matches(latest));
            assert!(Arc::ptr_eq(&shown.content, &latest.content));
            assert_eq!(shown.order_builds, latest.order_builds);
            break;
        }
        std::thread::yield_now();
    }
}

#[test]
fn replaced_jpeg_supplies_both_library_sizes_and_the_shared_stamp() {
    use std::fs::{self, File};
    let path = std::env::temp_dir().join(format!("falcon-259-replace-{}.jpg", std::process::id()));
    let staged = path.with_extension("new");
    let jpeg = |rgb: [u8; 3], w, h| falcon_decode::encode_jpeg_rgb(&rgb.repeat((w*h) as usize), w, h, 90).unwrap();
    fs::write(&path, with_camera_preview(jpeg([210, 20, 20], 600, 400), &jpeg([210, 20, 20], 150, 100))).unwrap();
    let mut old = File::open(&path).unwrap();
    let facts = falcon_decode::head::read_open_file_facts(&path, FileRole::Finished, &mut old);
    assert!(roll_thumb::can_try_shared_preview(&facts));
    fs::write(&staged, jpeg([20, 20, 210], 720, 480)).unwrap();
    fs::rename(staged, &path).unwrap();
    assert_ne!(old.metadata().unwrap().len(), fs::metadata(&path).unwrap().len());
    let shot = Shot { id: 0, name: String::new(), has_raw: false, has_jpg: true, kind: SrcKind::Jpeg,
        jpg: Some(path.clone()), raw: None, sniffed: None, cloud_placeholder: false };
    let sources = crate::shared_thumb::Sources::default();
    let mut held = None;
    for base_ready in [false, true] {
        let target = TileSource { shot: &shot, tier: Tier::Large, output: Gamut::Srgb, auto: true,
            turns: 0, base_ready, coverage: CoverSize::Long(512) };
        let mut sharp = false;
        decode_tile(&target, &sources, &facts, Some(old.try_clone().unwrap()), &mut |state, frame, _, display| {
            assert!(frame.rgba[2] > frame.rgba[0], "an old preview or main picture was published");
            sharp |= state == State::Sharp;
            if let Some(display) = display { held = Some(display); }
            true
        }).unwrap();
        assert!(sharp);
        let cached = sources.cached(&shot).unwrap();
        assert!(Arc::ptr_eq(&held.as_ref().unwrap().photo, &cached));
        assert_eq!(cached.source_dims, Some((720, 480)));
        assert!(cached.pixels.as_bytes()[2] > cached.pixels.as_bytes()[0]);
    }
    fs::remove_file(path).unwrap();
}

#[test]
fn grid_can_retry_after_a_parent_colour_refusal() {
    use crate::support::ThumbReq;
    use std::sync::atomic::{AtomicBool, AtomicU32};
    let path = std::env::temp_dir().join(format!("falcon-259-grid-{}.jpg", std::process::id()));
    let profile = falcon_color::icc_bytes_for_gamut(Gamut::DisplayP3).unwrap();
    let mut main = Vec::new();
    let mut enc = jpeg_encoder::Encoder::new(&mut main, 90);
    enc.add_icc_profile(&profile).unwrap();
    enc.encode(&[120; 64*64*3], 64, 64, jpeg_encoder::ColorType::Rgb).unwrap();
    let preview = falcon_decode::encode_jpeg_rgb(&[100; 64*64*3], 64, 64, 85).unwrap();
    std::fs::write(&path, with_camera_preview(main, &preview)).unwrap();
    let shot = Shot { id: 0, name: String::new(), has_raw: false, has_jpg: true, kind: SrcKind::Jpeg,
        jpg: Some(path.clone()), raw: None, sniffed: None, cloud_placeholder: false };
    let (tx, rx) = std::sync::mpsc::channel();
    let film = crate::Film::new();
    let ctx = crate::ThumbWorkerCtx {
        sources: Default::default(),
        shots: Arc::new(Mutex::new(crate::identity::LiveList::unlanded(vec![shot]))),
        generation: Arc::new(AtomicU64::new(0)), thumb_res_tx: tx,
        output_gamut: Arc::new(AtomicU32::new(Gamut::DisplayP3.to_i32() as u32)),
        thumb_failed: film.failed.clone(), frost_map: film.frost.clone(), cloud_skipped: film.cloud_skipped.clone(),
        auto_orient: Arc::new(AtomicBool::new(true)), orient_cache: Arc::new(Mutex::new(crate::OrientCache::new())),
    };
    falcon_decode::jpeg_allocation_probe::METADATA_SIZE.set(Some(profile.len()));
    crate::run_thumb_job(&ctx, ThumbReq::explicit(0, 0, 0));
    assert!(falcon_decode::jpeg_allocation_probe::METADATA_SIZE.take().is_none());
    assert_eq!(rx.try_recv().unwrap().3, 0);
    assert!(ctx.thumb_failed.lock().unwrap().is_empty());
    crate::run_thumb_job(&ctx, ThumbReq::explicit(0, 0, 0));
    let crate::tick::ThumbPixels::Shared(display) = rx.try_recv().unwrap().2 else { panic!("missing retry") };
    assert_eq!(display.photo.gamut, Gamut::DisplayP3);
    std::fs::remove_file(path).unwrap();
}

#[path = "admission_tests.rs"]
mod admission_tests;

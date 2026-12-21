//! The stall of 8 December 2026 (the owner, message 978: "Observed a temporary stall where forward
//! cache stopped increasing"): after a step back, the cache bar read "behind 46/47, ahead 5/95" for
//! about 11 seconds with no decode running. The loop these rows reproduce with generated data fits that log;
//! the log does not show which photo it was. One photo behind had only its temporary camera picture
//! in RAM (`Rendition::First`). Each tick it was served from RAM, uploaded, and released again at its
//! arrival because the cache was at its count limit and a temporary picture went first even inside
//! the window. It never stayed and was never decoded, so "behind first" never ended and the photos
//! ahead were never asked for.
//!
//! These rows drive the real prefetch step (`step_prefetch_fast`) and land each RAM serve through
//! the real arrival eviction (`render_upload::evict_at_arrival`), the way the upload drain does.
use super::*;
use crate::camera_view::Rendition;

const C: usize = 150;
const SOURCE: (u32, u32) = (6000, 4000);

fn entry(rendition: Rendition) -> FastEntry {
    let (w, h) = if rendition.source().is_some() { (1620, 1080) } else { (1, 1) };
    FastEntry { rendition, img: slint::Image::default(), w, h, blur: Arc::from([]), bw: 0, bh: 0, dim: 2048, turns: 0 }
}

/// A rig with an enabled RAM store holding the temporary camera picture of `stand_in`, and a camera
/// policy under which that picture does not cover the stage (so it is temporary and wants its
/// proper copy). The fast cache holds `cached`, all ordinary browsing previews.
fn rig_with(stand_in: usize, cached: impl IntoIterator<Item = usize>) -> Rig {
    let rig = Rig::new();
    *rig.l2.borrow_mut() = L2Store::new(2 * 1024 * 1024 * 1024, 32_000_000_000);
    rig.l2.borrow_mut().insert(
        stand_in,
        l2::L2Entry {
            rendition: Rendition::First { source: SOURCE },
            rgba: Arc::from(vec![0u8; 4].into_boxed_slice()),
            w: 1620, h: 1080,
            blur: Arc::from(Vec::new().into_boxed_slice()),
            bw: 0, bh: 0, dim: 2048, gamut: Gamut::Srgb, master: false, epoch: 0,
        },
        C,
        &|_| false,
    );
    rig.fast.camera.configure_for_test([Some(C), None], [3400, 2200], 2048, true, false, false);
    {
        let mut cache = rig.fast.cache.borrow_mut();
        for i in cached {
            cache.insert(i, entry(Rendition::Main));
        }
    }
    rig
}

/// What one tick did: the pool's queue, what RAM served, and whether the stand-in was still in the
/// fast cache after the serves landed.
#[derive(Debug)]
struct Tick {
    queue: Vec<usize>,
    served: Vec<usize>,
    kept: bool,
}

/// One tick of the real step with the RAM store on, then the landing of every RAM serve through the
/// arrival's eviction at the count limit (`FAST_CACHE_MAX`, 150), the photo on screen protected.
fn tick(rig: &Rig, shots: &[Shot], stand_in: usize) -> Tick {
    let queue = rig.tick_gate(
        C, shots, costly_view(), support::costly_prefetch_cap(18), false, false, false, None,
        false, true,
    );
    let served = rig.served_from_ram();
    {
        let mut cache = rig.fast.cache.borrow_mut();
        for &i in &served {
            let rendition = rig.l2.borrow().browsing_entry(i, 2048).map(|e| e.rendition).expect("served from RAM");
            cache.insert(i, entry(rendition));
            crate::render_upload::evict_at_arrival(
                &mut cache, C, rig.eff_win.get(), rig.budget.get(), crate::FAST_CACHE_MAX, &|i| i == C, false,
            );
        }
    }
    rig.fast.uploading.borrow_mut().clear();
    Tick { queue, served, kept: rig.fast.cache.borrow().contains_key(&stand_in) }
}

/// **THE STALL, REPRODUCED.** The owner's state: a step back, the cache at its count limit of 150 with
/// previews outside the window (95 ahead, 47 behind), all 47 photos behind cached but one, whose only
/// copy in RAM is a temporary camera picture, and 5 ahead. Over six ticks the photo behind must stay
/// once it has landed, its proper copy must be asked for, "behind first" must end, and the photos
/// ahead must be asked for.
///
/// RED on 686b2852: every tick serves the stand-in from RAM again, it is released at its arrival,
/// nothing is queued, "behind first" stays on.
#[test]
fn a_stand_in_behind_at_the_count_limit_no_longer_stalls_the_photos_ahead() {
    let shots: Vec<_> = (0..300).map(jpeg).collect();
    let stand_in = C - 5;
    // 98 stale previews far behind, outside the window; 46 of the 47 behind; the photo on screen;
    // 5 ahead: 150, the count limit.
    let cached = (0..98).chain((C - 47..C).filter(|&i| i != stand_in)).chain(C..=C + 5);
    let rig = rig_with(stand_in, cached);
    assert_eq!(rig.fast.cache.borrow().len(), crate::FAST_CACHE_MAX, "the premise: the cache at its count limit");
    rig.preview_priority.note_step(-1, "wheel", 47);
    let ticks: Vec<Tick> = (0..6).map(|step| {
        // A temporary picture keeps backward priority until its usable copy arrives.
        if step == 2 {
            assert!(rig.preview_priority.behind_first());
            rig.fast.cache.borrow_mut().insert(stand_in, entry(Rendition::Main));
        }
        tick(&rig, &shots, stand_in)
    }).collect();
    assert_eq!(rig.eff_win.get(), (95, 47), "the premise: the owner's window");
    let served = ticks.iter().flat_map(|t| t.served.iter()).filter(|&&i| i == stand_in).count();
    assert!(
        served == 1 && ticks.iter().all(|t| t.kept)
            && ticks.iter().any(|t| t.queue.contains(&stand_in))
            && ticks.iter().any(|t| t.queue.iter().any(|&i| i > C))
            && !rig.preview_priority.behind_first(),
        "the stand-in stays after one serve, its proper copy is asked, behind first ends and the photos \
         ahead are asked; ticks: {ticks:?}, behind first still on: {}",
        rig.preview_priority.behind_first(),
    );
}

/// **ITEM 1: WHEN THE CACHE MUST MAKE ROOM, WHAT IS OUTSIDE THE WINDOW GOES FIRST, FARTHEST FIRST,
/// TEMPORARY OR NOT; THEN WHAT IS INSIDE, THE TEMPORARY PICTURES FIRST, THEN FARTHEST FIRST.** The
/// photo on screen is never released.
///
/// RED on 686b2852: a temporary picture went before every ordinary one, wherever it was, so the
/// order was 1, 12, 30, 20, 13, 11.
#[test]
fn room_is_made_outside_the_window_first_and_a_temporary_picture_goes_first_only_inside_it() {
    let c = 10;
    let mut cache = FastCache::default();
    for (i, rendition) in [
        (10, Rendition::Main),
        (11, Rendition::Main),
        (12, Rendition::First { source: SOURCE }),
        (13, Rendition::Main),
        (1, Rendition::First { source: SOURCE }),
        (20, Rendition::Main),
        (30, Rendition::Main),
    ] {
        cache.insert(i, entry(rendition));
    }
    let mut order = Vec::new();
    while cache.len() > 1 {
        let before: HashSet<usize> = cache.keys().collect();
        let room = before.len() - 1;
        let released = crate::render_upload::evict_fast_window_aware(
            &mut cache, c, (3, 3), u64::MAX, room, &|i| i == c, usize::MAX,
        );
        assert_eq!(released, 1);
        order.extend(before.into_iter().filter(|i| !cache.contains_key(i)));
    }
    assert_eq!(order, vec![30, 20, 1, 12, 13, 11], "outside farthest first, then inside temporary first, then farthest");
    assert!(cache.contains_key(&c), "the photo on screen stays");
}

/// **ITEM 2: A TEMPORARY PICTURE SERVED FROM RAM IS FOLLOWED BY THE DECODE OF ITS PROPER COPY, WITH NO
/// SECOND SERVE.** No step back here, so only the cache's room decides it. The cache is at its count
/// limit with 8 stale previews outside the window; the photo 10 ahead has only its temporary camera
/// picture in RAM.
///
/// RED on 686b2852: the picture was served on every tick and released at each arrival, and its decode
/// was never asked.
#[test]
fn a_stand_in_served_from_ram_is_followed_by_its_proper_decode_without_a_second_serve() {
    let shots: Vec<_> = (0..300).map(jpeg).collect();
    let stand_in = C + 10;
    let cached = (0..8).chain((C - 47..=C + 95).filter(|&i| i != stand_in));
    let rig = rig_with(stand_in, cached);
    assert_eq!(rig.fast.cache.borrow().len(), crate::FAST_CACHE_MAX, "the premise: the cache at its count limit");
    let ticks: Vec<Tick> = (0..4).map(|_| tick(&rig, &shots, stand_in)).collect();
    let served = ticks.iter().flat_map(|t| t.served.iter()).filter(|&&i| i == stand_in).count();
    assert!(
        served == 1 && ticks.iter().all(|t| t.kept) && ticks[1..].iter().all(|t| t.queue.contains(&stand_in)),
        "one serve, then its proper copy is queued for decode on every later tick; ticks: {ticks:?}",
    );
    // The queued decode is the proper copy: the resident temporary picture still asks for an upgrade.
    let cache = rig.fast.cache.borrow();
    assert_eq!(rig.fast.camera.class(stand_in, cache.get(&stand_in), 2048, 0), Some(true));
}

/// **ITEM 3: "BEHIND FIRST" IS AN ORDER, NOT A BLOCK.** After a step back, a photo behind whose decode
/// never finishes (in the pool's hands for good) leaves the side behind unready. The photos behind
/// are still asked first, and the photos ahead follow them in the same queue, nearest first.
/// "Behind first" stays on, as today, until the side behind is ready.
///
/// RED on 686b2852: the queue held only the photo on screen and the one photo behind.
#[test]
fn behind_first_asks_the_photos_ahead_after_the_photos_behind() {
    let here = 100;
    let shots: Vec<_> = (0..200).map(jpeg).collect();
    let rig = Rig::new();
    let balanced = support::mode_limits(
        support::MODE_BALANCED, support::CustomLimits::BALANCED_COPY, Some(900.0),
        64, 30.0, None, None, None,
    );
    let stuck = here - 3;
    let open = here - 5;
    {
        let mut cache = rig.fast.cache.borrow_mut();
        for i in (here - 10..here).filter(|&i| i != stuck && i != open) {
            cache.insert(i, entry(Rendition::Main));
        }
    }
    rig.fast.pump.0.lock().unwrap().inflight.insert(stuck);
    rig.preview_priority.note_step(-1, "key", 8);
    let queue = rig.tick_mode(here, &shots, costly_view(), support::costly_prefetch_cap(64), false, balanced);
    assert_eq!(queue[..2], [here, open], "the photo on screen, then the photo behind: {queue:?}");
    assert!(
        queue.len() > 2 && queue[2..].iter().copied().eq(here + 1..here + queue.len() - 1),
        "…then the photos ahead, nearest first: {queue:?}",
    );
    assert!(rig.preview_priority.behind_first(), "behind first still on while the side behind is not ready");
}

#[test]
fn round279_temporary_in_every_setting_and_protected_until_replaced() {
    let mut shots: Vec<_> = (0..300).map(jpeg).collect();
    for kind in [SrcKind::Tiff, SrcKind::Jpeg, SrcKind::Png] {
        for ultra in [true, false] {
            shots[C].kind = kind;
            shots[C].sniffed = Some(kind);
            let rig = rig_with(C, 0..crate::FAST_CACHE_MAX);
            rig.l2.borrow_mut().clear();
            rig.fast.camera.configure_for_test([Some(C), None], [400, 300], 2048, true, ultra, false);
            let first = Rendition::Rough { source: SOURCE };
            {
                let mut cache = rig.fast.cache.borrow_mut();
                cache.insert(C, entry(first));
                crate::render_upload::evict_at_arrival(
                    &mut cache,
                    C,
                    (3, 3),
                    u64::MAX,
                    crate::FAST_CACHE_MAX,
                    &|i| i == C,
                    false,
                );
                assert!(cache.contains_key(&C));
                assert_eq!(cache.len(), crate::FAST_CACHE_MAX);
            }
            let t = tick(&rig, &shots, C);
            assert!(t.kept && t.queue.contains(&C), "{kind:?} {ultra} {t:?}");
            assert_eq!(rig.fast.cache.borrow().get(&C).unwrap().rendition, first);
            let sources = crate::shared_thumb::Sources::default();
            sources.set_detail_cap(2048);
            let worker = rig.fast.camera.worker(sources);
            let mut cache = rig.fast.cache.borrow_mut();
            cache.insert(C, entry(Rendition::Main));
            rig.fast.camera.schedule_queue(&std::collections::VecDeque::from([C]), &HashSet::new(), &cache);
            assert!(worker.first_cap(0, C, &shots[C]).is_none());
        }
    }
}

#[test]
fn round279_first_and_equal_size_final_share_one_receipt_and_never_go_backwards() {
    let rig = Rig::new();
    let (send, receive) = std::sync::mpsc::channel();
    let pump = || {
        crate::render_upload::step_upload_fast(
            C,
            300,
            0,
            &receive,
            &rig.drain_buf,
            true,
            &rig.fast,
            &rig.compare,
            &rig.cmp_a,
            &rig.cmp_b,
            &rig.gamut,
            &rig.sup,
            &rig.tx,
            &rig.rot,
            false,
        )
    };
    let first = Rendition::Rough { source: SOURCE };
    let early =
        || Decoded { l2: support::L2Deposit::Browse { rendition: first, _handoff: None }, ..fast_frame(C, 0) };
    rig.fast.pump.0.lock().unwrap().inflight.insert(C);
    send.send(early()).unwrap();
    pump();
    assert!(rig.fast.pump.0.lock().unwrap().inflight.contains(&C));
    assert!(matches!(rig._rx.try_recv(), Ok(UploadJob::Fast{d,..}) if d.l2.rendition()==first));
    send.send(fast_frame(C, 0)).unwrap();
    pump();
    assert!(!rig.fast.pump.0.lock().unwrap().inflight.contains(&C));
    assert_eq!(rig.drain_buf.borrow().len(), 1);
    rig.fast.uploading.borrow_mut().remove(&C);
    let mut soft = entry(first);
    soft.w = 1;
    soft.h = 1;
    rig.fast.cache.borrow_mut().insert(C, soft);
    pump();
    assert!(matches!(rig._rx.try_recv(), Ok(UploadJob::Fast{d,..}) if d.l2.rendition()==Rendition::Main));
    rig.fast.uploading.borrow_mut().remove(&C);
    for resident in [Rendition::Main, Rendition::Camera { source: SOURCE }, Rendition::First { source: SOURCE }] {
        rig.fast.cache.borrow_mut().insert(C, entry(resident));
        send.send(early()).unwrap();
        pump();
        assert!(rig._rx.try_recv().is_err());
        assert_eq!(rig.fast.cache.borrow().get(&C).unwrap().rendition, resident);
    }
}

/// Count only usable previews. Reverting the photo meter to contains_key counts all four.
#[test]
fn resize_meter_rechecks_fit_bucket_and_camera_quality() {
    let app = crate::test_rig::boot(1400.0, 900.0);
    let rig = Rig::new();
    let shots: Vec<_> = (0..5).map(jpeg).collect();
    let win = Cell::new((4, 0));
    let read = |width, height, want, ultra| {
        rig.fast.camera.configure_for_test([Some(0), None], [width, height], want, true, ultra, false);
        crate::browse_limits::step_cache_meter(
            &app, 0, shots.len(), None, &rig.fast, &RefCell::new(Default::default()),
            &win, &win, "", &Default::default(), &shots, &rig.cloud, 1, false, &rig.rot,
        ).unwrap().after
    };
    {
        let mut cache = rig.fast.cache.borrow_mut();
        cache.insert(1, entry(Rendition::Camera { source: SOURCE }));
        cache.insert(2, entry(Rendition::Main));
        cache.insert(3, entry(Rendition::Rough { source: SOURCE }));
        cache.insert(4, FastEntry { dim: 3264, ..entry(Rendition::Main) });
    }
    assert_eq!(read(3200, 2200, 3264, false), (1, 4));
    assert_eq!(read(1500, 1000, 2048, false), (3, 4));
    assert_eq!(read(3200, 2200, 3264, true), (1, 4));
    rig.fast.cache.borrow_mut().insert(1, FastEntry { dim: 3264, ..entry(Rendition::Main) });
    assert_eq!(read(3200, 2200, 3264, false), (2, 4));
}

/// With missing-first ordering the neighbours without pictures bury both visible upgrades.
#[test]
fn resize_current_and_compare_partner_precede_missing_neighbours() {
    let shots: Vec<_> = (0..300).map(jpeg).collect();
    let rig = rig_with(C, []);
    rig.compare.set(true);
    rig.cmp_a.set(C);
    rig.cmp_b.set(C + 6);
    rig.fast.camera.configure_for_test([Some(C), Some(C + 6)], [3400, 2200], 2048, true, false, false);
    for i in [C, C + 6] {
        rig.fast.cache.borrow_mut().insert(i, entry(Rendition::First { source: SOURCE }));
    }
    let queue = rig.tick(C, &shots, relaxed_view(), 8, false);
    assert_eq!(&queue[..2], &[C, C + 6]);
}

/// Removing the near upgrade band puts the next photo behind every far-away cache miss.
#[test]
fn resize_next_photos_sharpen_before_distant_misses_in_both_directions() {
    let shots: Vec<_> = (0..300).map(jpeg).collect();
    for (split, next, far) in [(0.80, C + 1, C + 25), (0.20, C - 1, C - 25)] {
        let rig = rig_with(next, [C]);
        rig.split.set(split);
        rig.fast.cache.borrow_mut().insert(next, entry(Rendition::Camera { source: SOURCE }));
        let queue = rig.tick(C, &shots, relaxed_view(), 8, false);
        let at = |id| queue.iter().position(|&i| i == id).unwrap();
        assert!(at(next) < at(far), "next photo {next}: {queue:?}");
    }
}

/// Balanced keeps more photos than it decodes. After browsing away and back, the
/// camera sizes of evicted photos are still known. They must not spend the JPEG
/// allowance outside the decode window while nearby photos need larger copies.
#[test]
fn resize_balanced_keeps_sharpening_past_the_first_two_neighbours() {
    use slint::ComponentHandle;
    let app = crate::test_rig::boot(1400.0, 900.0);
    app.set_zoom(1.0);
    app.set_ultrafast(false);
    let shots: Vec<_> = (0..50).map(jpeg).collect();
    let rig = Rig::new();
    let balanced = support::mode_limits(
        support::MODE_BALANCED, support::CustomLimits::BALANCED_COPY, Some(500.0),
        18, 4.0, None, None, None,
    );
    let configure = || rig.fast.camera.configure(&app, [Some(0), None], 1, 2048, true, false, rig.budget.get());
    let tick = || rig.tick_mode(0, &shots, costly_view(), support::costly_prefetch_cap(18), false, balanced);
    configure();
    let worker = rig.fast.camera.worker(Default::default());
    for i in 0..=12 {
        worker.found(1, i, SOURCE, 1620, 0);
    }
    for i in 0..=8 {
        rig.fast.cache.borrow_mut().insert(i, entry(Rendition::Camera { source: SOURCE }));
    }
    assert!(tick().is_empty());
    assert_eq!(rig.pf_win.get().0, 8);
    assert!(rig.eff_win.get().0 >= 12);

    app.window().set_size(slint::LogicalSize::new(3400.0, 2200.0));
    configure();
    let first = tick();
    assert_eq!(&first[..3], &[0, 1, 2]);
    for i in 0..=2 {
        rig.fast.cache.borrow_mut().insert(i, entry(Rendition::Main));
    }
    let next = [tick(), tick()];
    assert!(next.iter().all(|q| q.first() == Some(&3)), "first {first:?}, next {next:?}");
    for i in 3..=8 {
        assert_eq!(tick().first(), Some(&i));
        rig.fast.cache.borrow_mut().insert(i, entry(Rendition::Main));
    }
    assert!(tick().is_empty());
}

/// Reverting to counting every Main by the JPEG sampling rule makes the first two vanish.
#[test]
fn resize_ultrafast_still_counts_other_formats_and_raw_pairs() {
    let app = crate::test_rig::boot(1400.0, 900.0);
    let rig = Rig::new();
    let mut shots: Vec<_> = (0..4).map(jpeg).collect();
    shots[1].kind = SrcKind::Png;
    shots[2].has_raw = true;
    let win = Cell::new((3, 0));
    rig.fast.camera.configure_for_test([Some(0), None], [3200, 2200], 2048, true, true, false);
    for i in 1..4 { rig.fast.cache.borrow_mut().insert(i, entry(Rendition::Main)); }
    let meter = crate::browse_limits::step_cache_meter(
        &app, 0, 4, None, &rig.fast, &RefCell::new(Default::default()),
        &win, &win, "", &Default::default(), &shots, &rig.cloud, 1, true, &rig.rot,
    ).unwrap();
    assert_eq!(meter.after, (2, 3));
}

/// When RAW is selected the camera stand-in cannot be displayed. A size-only check
/// would accept it forever, including when it comes back from RAM.
#[test]
fn resize_raw_pair_replaces_embedded_camera_picture_even_at_same_bucket() {
    let mut shots: Vec<_> = (0..300).map(jpeg).collect();
    shots[C].has_raw = true;
    let rig = rig_with(C, []);
    rig.rot.raw_mode.set(true);
    rig.fast.cache.borrow_mut().insert(C, entry(Rendition::Camera {source: SOURCE}));
    assert_eq!(tick(&rig, &shots, C).queue.first(), Some(&C));
    rig.fast.cache.borrow_mut().remove(&C);
    let next = tick(&rig, &shots, C);
    assert!(!next.served.contains(&C));
    assert_eq!(next.queue.first(), Some(&C));
    rig.fast.cache.borrow_mut().insert(C, entry(Rendition::Main));
    assert!(!tick(&rig, &shots, C).queue.contains(&C));
}

/// A count of nine cannot be used as a contiguous distance across a gap at offset four.
#[test]
fn resize_meter_uses_exact_neighbours_in_a_mixed_window() {
    let app = crate::test_rig::boot(1400.0, 900.0);
    let rig = Rig::new();
    let mut shots: Vec<_> = (0..51).map(jpeg).collect();
    shots[6] = heic(6);
    for i in (0..10).filter(|&i| i != 6) {
        rig.fast.cache.borrow_mut().insert(i, entry(Rendition::Main));
    }
    let read = || {
        rig.tick(10, &shots, costly_view(), 6, false);
        crate::browse_limits::step_cache_meter(
            &app, 10, shots.len(), None, &rig.fast, &RefCell::new(Default::default()),
            &rig.eff_win, &rig.meter_win, "", &Default::default(), &shots, &rig.cloud, 1, false, &rig.rot,
        ).unwrap().before
    };
    assert_eq!(read(), (9, 9));
    rig.fast.cache.borrow_mut().remove(&0);
    rig.fast.cache.borrow_mut().insert(6, entry(Rendition::Main));
    assert_eq!(read(), (8, 9));
}

/// A backward step across stale previews must still favour the direction of travel.
#[test]
fn resize_behind_first_waits_for_usable_copies() {
    let rig = Rig::new();
    let shots: Vec<_> = (0..300).map(jpeg).collect();
    rig.fast.camera.configure_for_test([Some(C), None], [2048, 1366], 2048, true, false, false);
    for i in 0..=C {
        rig.fast.cache.borrow_mut().insert(i, FastEntry { dim: 1024, ..entry(Rendition::Main) });
    }
    rig.preview_priority.note_step(-1, "key", 10);
    let q = rig.tick(C, &shots, relaxed_view(), 6, false);
    assert!(rig.preview_priority.behind_first());
    assert_eq!(q[..2], [C, C - 1]);
    assert!(q.contains(&(C+1)));
}

/// A jump or hover must leave an intermediate frame's upload receipt alone, while
/// a new generation at the same slot must still be able to ask for its own pixels.
#[test]
fn resize_upload_wait_survives_hover_and_jump_without_aliasing_another_list() {
    let fast = FastTier::new();
    fast.drain_buf.borrow_mut().push_back(fast_frame(4, 2));
    assert!(fast.awaiting_upload(4, 2));
    assert!(!fast.awaiting_upload(4, 3));
    assert!(!fast.awaiting_upload(3, 2));
    fast.drain_buf.borrow_mut().clear();
    fast.uploading.borrow_mut().insert(4);
    assert!(fast.awaiting_upload(4, 2));
    fast.uploading.borrow_mut().clear();
    assert!(!fast.awaiting_upload(4, 2));
}

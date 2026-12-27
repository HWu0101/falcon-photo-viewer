//! Queue order, with a gate after the real TIFF decoder has chosen its working set.
use super::*;
use crate::support::volume::VolumeKind;

#[path = "band_tests.rs"]
mod band_tests;

const LIMIT: Duration = Duration::from_secs(20);
const N: usize = crate::THUMB_PENDING_MAX;

// 100.8 MP, RGBA16. One hundred equal PackBits strips reference the same flat bytes.
fn flat() -> Vec<u8> {
    let mut v = b"II*\0\x08\0\0\0".to_vec();
    let count = 12u16;
    let bits = 8 + 2 + 12 * u32::from(count) + 4;
    let offsets = bits + 8;
    let sizes = offsets + 400;
    let data = sizes + 400;
    let len = 10080 * 100 * 8 / 64;
    v.extend(count.to_le_bytes());
    for (tag, ty, n, value) in [
        (256u16, 4u16, 1u32, 10080u32),
        (257, 4, 1, 10000),
        (258, 3, 4, bits),
        (259, 3, 1, 32773),
        (262, 3, 1, 2),
        (273, 4, 100, offsets),
        (277, 3, 1, 4),
        (278, 4, 1, 100),
        (279, 4, 100, sizes),
        (284, 3, 1, 1),
        (338, 3, 1, 2),
        (339, 3, 1, 1),
    ] {
        v.extend(tag.to_le_bytes());
        v.extend(ty.to_le_bytes());
        v.extend(n.to_le_bytes());
        v.extend(value.to_le_bytes());
    }
    v.extend([0; 4]);
    v.extend([16, 0].repeat(4));
    v.extend(data.to_le_bytes().repeat(100));
    v.extend(u32::to_le_bytes(len).repeat(100));
    v.extend([129, 255].repeat(len as usize / 2));
    v
}

struct Hold {
    root: PathBuf,
    running: mpsc::Receiver<()>,
    release: Arc<(Mutex<bool>, Condvar)>,
}
impl Hold {
    fn new(n: usize) -> Self {
        let root = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("huge-samples")
            .join(format!("queue-268-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let tiff = flat();
        for i in 0..n {
            std::fs::write(root.join(format!("a{i:02}.tif")), &tiff).unwrap();
        }
        let jpg = falcon_decode::encode_jpeg_rgb(&[32, 180, 64].repeat(1600 * 1200), 1600, 1200, 89).unwrap();
        for i in 0..=N {
            std::fs::write(root.join(format!("b{i:02}.jpg")), &jpg).unwrap();
        }
        // The installed CPU count determines how many TIFF strips are live.
        // Price that actual route for the test, so this also holds on a small host.
        let head = falcon_decode::head::read_file_facts(&root.join("a00.tif"), FileRole::Finished);
        let cost = falcon_decode::admission::Target::thumbnail(256).cost(&head, tiff.len() as u64);
        assert_ne!(cost, falcon_decode::admission::Cost::UNKNOWN);
        let cap = if n == 1 { cost.peak - 1 } else { cost.peak + cost.peak / 2 };
        crate::work_room::CEILING.store(cap, Ordering::Relaxed);
        let (tx, running) = mpsc::channel();
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let gate = release.clone();
        let dir = root.clone();
        *falcon_decode::admission::BEFORE_BANDS.lock().unwrap() = Some(Arc::new(move |path| {
            if !path.starts_with(&dir) {
                return;
            }
            tx.send(()).unwrap();
            let _wait = gate.1.wait_while(gate.0.lock().unwrap(), |open| !*open).unwrap();
        }));
        Self { root, running, release }
    }
    fn open(&self) {
        *self.release.0.lock().unwrap() = true;
        self.release.1.notify_all();
    }
}
impl Drop for Hold {
    fn drop(&mut self) {
        self.open();
        *falcon_decode::admission::BEFORE_BANDS.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

// Run with private budget, signal and decoder hook, independent of concurrent queue tests.
fn isolated() -> bool {
    let name = std::thread::current().name().unwrap().to_owned();
    if std::env::var("FALCON_QUEUE_ROW").as_ref() == Ok(&name) {
        return true;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name])
        .env("FALCON_QUEUE_ROW", &name)
        .output()
        .unwrap();
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    false
}

fn feed(limit: usize) {
    if !isolated() {
        return;
    }
    static TWO: crate::thumb_width::Seats = crate::thumb_width::Seats::new(|| 2);
    let hold = Hold::new(3);
    let shots = falcon_decode::scan_folder(&hold.root).unwrap();
    assert_eq!(shots[3].kind, SrcKind::Jpeg);
    let (ctx, replies) = crate::png_pool_tests::context(shots);
    let (send, jobs) = mpsc::channel();
    let budget = Arc::new(crate::thumb_budget::PixelBudget::new(101_000_000));
    crate::spawn_fixed_thumb_pool_with(jobs, &ctx, budget, 2, &TWO);
    let mut pending = HashSet::new();
    let ask = |i, p: &mut HashSet<_>| crate::folder_grid::feed_visible_thumb(&send, p, i, 0, 0, limit);
    for i in 0..3 {
        ask(i, &mut pending);
    }
    hold.running.recv_timeout(LIMIT).expect("first TIFF started");
    for i in 3..=N + 3 {
        ask(i, &mut pending);
    }
    let mut next = limit;
    for _ in 0..=N {
        let (i, _, _, w, h, _, _, _) = replies.recv_timeout(LIMIT).expect("JPEG published while TIFF held");
        assert!(i >= 3 && w > 0 && h > 0 && pending.remove(&i));
        if next <= N + 3 {
            ask(next, &mut pending);
            next += 1;
        }
    }
    assert!(hold.running.try_recv().is_err());
    hold.open();
    for _ in 0..3 {
        let (i, _, _, w, h, _, _, _) = replies.recv_timeout(Duration::from_secs(120)).unwrap();
        assert!(i < 3 && w > 0 && h > 0 && pending.remove(&i));
    }
}

#[test]
fn grid_passes_a_held_tiff() {
    feed(crate::GRID_FEED_PENDING_MAX);
}
#[test]
fn strip_passes_a_held_tiff() {
    feed(crate::THUMB_PENDING_MAX);
}

#[test]
fn library_passes_a_held_tiff() {
    library(2, false);
}

#[test]
fn library_single_reader_yields_to_a_new_tile() {
    library(1, false);
}

#[test]
fn library_visible_first_single_reader_yields_to_a_prefetched_tile() {
    library(1, true);
}

fn library(width: usize, prefetch: bool) {
    if !isolated() {
        return;
    }
    let heavy = if width == 1 { 1 } else { 3 };
    let hold = Hold::new(heavy);
    let mut m = RollModel::start(
        Arc::new(falcon_decode::walk::DiskLister),
        hold.root.clone(),
        WalkConfig {
            limits: WalkLimits::default(),
            platform: Platform::Windows,
            home: None,
            own_names: vec![],
            export_manifest: "falcon_export.json".into(),
        },
        960.,
        CellSize::SMALL,
    )
    .unwrap();
    wait_for(|| {
        m.install_ready(4);
        m.snapshot().is_some_and(|s| s.progress == Progress::Finished)
    });
    let snap = m.snapshot().unwrap();
    let mut s = ThumbService::new(DriveScheduler::new(VolumeKind::InternalSsd, width, width), Gamut::Srgb, 0);
    let mut slots = SlotAllocator::new(4);
    let mut demand = Vec::new();
    for rank in 0..=heavy {
        demand.push(Demand {
            key: snap.order.photos[rank],
            rank,
            visible: true,
            size: [94, 62],
            tier: Tier::Medium,
        });
    }
    let mut shown = HashSet::new();
    demand[heavy].visible = !prefetch;
    s.request_pictures(snap, &mut slots, request(0..heavy, spec(4)), &demand[..heavy + usize::from(prefetch)]);
    wait_for(|| {
        s.drain(&slots, |_| {});
        hold.running.try_recv().is_ok()
    });
    demand[heavy].visible = true;
    s.request_pictures(snap, &mut slots, request(0..heavy + 1, spec(4)), &demand);
    if width == 1 {
        hold.open();
    }
    let mut order = Vec::new();
    let mut deliver = || {
        s.drain(&slots, |r| {
            if r.state == State::Sharp && r.frame.is_some() {
                shown.insert(r.key);
                order.push(r.key);
            }
        });
        shown.len()
    };
    wait_for(|| deliver() >= 1);
    if width > 1 {
        assert!(hold.running.try_recv().is_err());
        hold.open();
    }
    let until = Instant::now() + Duration::from_secs(180);
    while deliver() != heavy + 1 {
        assert!(Instant::now() < until);
        std::thread::yield_now();
    }
    assert_eq!(order.first(), Some(&demand[heavy].key));
    assert_eq!(order.len(), heavy + 1);
    assert!(demand.iter().all(|d| shown.contains(&d.key)));
}

fn pool(
    hold: &Hold,
    width: usize,
) -> (crate::ThumbWorkerCtx, mpsc::Sender<crate::support::ThumbReq>, mpsc::Receiver<crate::tick::ThumbDrop>) {
    static ONE: crate::thumb_width::Seats = crate::thumb_width::Seats::new(|| 1);
    static TWO: crate::thumb_width::Seats = crate::thumb_width::Seats::new(|| 2);
    let (ctx, replies) = crate::png_pool_tests::context(falcon_decode::scan_folder(&hold.root).unwrap());
    let (send, jobs) = mpsc::channel();
    crate::spawn_fixed_thumb_pool_with(
        jobs,
        &ctx,
        crate::thumb_budget::shared(),
        width,
        if width == 1 { &ONE } else { &TWO },
    );
    (ctx, send, replies)
}

#[test]
fn single_worker_yields_at_the_first_boundary_and_resumes() {
    use crate::support::ThumbReq;
    if !isolated() {
        return;
    }
    let hold = Hold::new(1);
    let (ctx, send, replies) = pool(&hold, 1);
    send.send(ThumbReq::explicit(0, 0, 0)).unwrap();
    hold.running.recv_timeout(LIMIT).unwrap();
    send.send(ThumbReq::explicit(1, 0, 0)).unwrap();
    wait_for(|| ctx.sources.yielded(0));
    assert!(replies.try_recv().is_err());
    hold.open();
    for expected in [1, 0] {
        let r = replies.recv_timeout(LIMIT).unwrap();
        assert_eq!(r.0, expected);
        assert!(r.3 > 0);
    }
    assert!(ctx.thumb_failed.lock().unwrap().is_empty());
}

#[test]
fn retiring_the_running_and_queued_tiles_releases_room() {
    use crate::support::ThumbReq;
    if !isolated() {
        return;
    }
    let hold = Hold::new(3);
    let (ctx, send, replies) = pool(&hold, 2);
    send.send(ThumbReq::explicit(0, 0, 0)).unwrap();
    hold.running.recv_timeout(LIMIT).unwrap();
    for i in 1..3 {
        send.send(ThumbReq::explicit(i, 0, 0)).unwrap();
    }
    let pending = HashSet::from([0, 1, 2]);
    wait_for(|| ctx.sources.visible_limit(&pending, 0, 3) == 6);
    send.send(ThumbReq::retire(1, 0)).unwrap();
    send.send(ThumbReq::retire(0, 0)).unwrap();
    wait_for(|| ctx.sources.retired(0));
    hold.open();
    hold.running.recv_timeout(LIMIT).expect("second live decode got the released bytes");
    let r = replies.recv_timeout(LIMIT).unwrap();
    assert_eq!(r.0, 2);
    assert!(r.3 > 0 && ctx.thumb_failed.lock().unwrap().is_empty());
    assert!(replies.try_recv().is_err());
}

#[test]
fn cloud_cost_never_opens_the_source() {
    use crate::{support::ThumbReq, work_room::*};
    if !isolated() {
        return;
    }
    let hold = Hold::new(1);
    let (ctx, replies) = crate::png_pool_tests::context(falcon_decode::scan_folder(&hold.root).unwrap());
    let attempt = Attempt {
        tile: Tile::new(true),
        wake: Arc::new(|| {}),
        pool: Pool::Visible,
        width: 2,
        defer: Box::new(|_| panic!("cloud file queued for room")),
    };
    crate::run_thumb_job_gated(
        &ctx,
        ThumbReq::explicit(0, 0, 0),
        |_| true,
        crate::THUMB_DIM,
        Some((crate::thumb_budget::shared_ref(), crate::thumb_budget::Visibility::Fixed(true), None, attempt)),
    );
    assert_eq!(replies.try_recv().unwrap().3, 0);
    assert_eq!(crate::work_room::probed(), 0);
    assert_eq!(ctx.sources.reads(), 0);
}

#[test]
fn actual_cost_reserves_the_last_seat_even_with_spare_ram() {
    use crate::work_room::*;
    use falcon_decode::admission::Target;
    if !isolated() {
        return;
    }
    let hold = Hold::new(3);
    let shots = falcon_decode::scan_folder(&hold.root).unwrap();
    let target = Target::thumbnail(256);
    let light = Plan::local(&shots[3], target).cost;
    let large = Plan::local(&shots[0], target).cost;
    assert!(large.work > light.work * 8);
    CEILING.store(large.peak * 10, Ordering::Relaxed);
    let waiting: Vec<_> =
        (0..4).map(|_| Request::new(Pool::Visible, light, Priority::Visible, Arc::default(), None)).collect();
    let (ctx, send, replies) = pool(&hold, 2);
    for idx in 0..3 {
        send.send(crate::support::ThumbReq::explicit(idx, 0, 0)).unwrap();
    }
    hold.running.recv_timeout(LIMIT).unwrap();
    wait_for(|| ctx.sources.visible_limit(&HashSet::from([0, 1, 2]), 0, 3) == 6);
    send.send(crate::support::ThumbReq::explicit(3, 0, 0)).unwrap();
    let r = replies.recv_timeout(LIMIT).unwrap();
    assert!(r.0 == 3 && r.3 > 0);
    assert!(hold.running.try_recv().is_err());
    drop(waiting);
    hold.open();
    for _ in 0..3 {
        assert!(replies.recv_timeout(LIMIT).unwrap().3 > 0);
    }
}

#[test]
fn round273_ahead_fills_the_room_beside_current_and_visible_work() {
    use crate::work_room::*;
    use falcon_decode::admission::Target;
    if !isolated() {
        return;
    }
    // SOF0, 8192 x 5464, three components. Price a 12 MiB file without decoding it.
    let mut header = vec![0xff, 0xd8, 0xff, 0xc0, 0, 17, 8];
    header.extend(5464u16.to_be_bytes());
    header.extend(8192u16.to_be_bytes());
    header.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xff, 0xd9]);
    let facts = falcon_decode::head::read_head_facts(&mut std::io::Cursor::new(&header), header.len() as u64);
    let cost = Target::picture(3840, false).cost(&facts, 12 << 20);
    assert_eq!(cost.peak, 118_141_952);
    for (room, width, count) in [(1024 << 20, 16, 8), (256 << 20, 8, 1)] {
        CEILING.store(room, Ordering::Relaxed);
        let ask = |pool, rank| Request::new(pool, cost, rank, Arc::default(), None);
        let current = ask(Pool::Fast, Priority::Current);
        assert!(current.try_start(width));
        let _visible = ask(Pool::Visible, Priority::Visible);
        let ahead: Vec<_> = (0..=count).map(|_| ask(Pool::Fast, Priority::Ahead)).collect();
        for job in &ahead[..count] {
            assert!(job.try_start(width));
        }
        assert!(!ahead[count].try_start(width));
        assert!(!current.heavy() && ahead.iter().all(|job| !job.heavy()));
    }
}

#[test]
fn round273_uniform_folder_reuses_each_freed_place() {
    use crate::work_room::*;
    use falcon_decode::admission::Cost;
    if !isolated() {
        return;
    }
    CEILING.store(120, Ordering::Relaxed);
    let mut running = std::collections::VecDeque::new();
    let mut jobs = (0..8).map(|_| {
        Request::new(Pool::Fast, Cost { peak: 40, work: 40 }, Priority::Ahead, Arc::default(), None)
    });
    for job in jobs.by_ref().take(3) {
        assert!(job.try_start(8));
        running.push_back(job);
    }
    for job in jobs {
        assert!(!job.try_start(8));
        drop(running.pop_front().unwrap());
        assert!(job.try_start(8));
        assert!(!job.heavy());
        running.push_back(job);
    }
}

#[test]
fn round273_memory_class_follows_the_current_room() {
    use crate::work_room::*;
    use falcon_decode::admission::Cost;
    if !isolated() {
        return;
    }
    CEILING.store(120, Ordering::Relaxed);
    let ask = |peak, rank| Request::new(Pool::Fast, Cost { peak, work: 100 }, rank, Arc::default(), None);
    let current = ask(20, Priority::Current);
    assert!(current.try_start(4));
    let next = ask(91, Priority::Ahead);
    assert!(!next.try_start(4));
    assert!(next.heavy());
    // The same 30-byte share now leaves exactly 91 bytes.
    CEILING.store(121, Ordering::Relaxed);
    assert!(next.ready(4));
    assert!(!next.heavy());
    assert!(next.try_start(4));
}

#[test]
fn round273_ordinary_peers_pass_a_work_outlier() {
    use crate::work_room::*;
    use falcon_decode::admission::Cost;
    if !isolated() {
        return;
    }
    CEILING.store(100, Ordering::Relaxed);
    let ask = |work, rank| Request::new(Pool::Fast, Cost { peak: 25, work }, rank, Arc::default(), None);
    let visible = ask(25, Priority::Visible);
    assert!(visible.try_start(8));
    let outlier = ask(1000, Priority::Ahead);
    assert!(!outlier.try_start(8));
    assert!(outlier.heavy());
    let ordinary = [ask(25, Priority::Ahead), ask(25, Priority::Ahead)];
    for job in &ordinary {
        assert!(job.try_start(8));
        assert!(!job.heavy());
    }
    drop((visible, ordinary));
    assert!(outlier.try_start(8));
    assert!(outlier.heavy());
}

#[test]
fn mixed_tiers_share_room_and_a_too_large_first_job_still_gets_one_turn() {
    use crate::work_room::*;
    use falcon_decode::admission::Cost;
    if !isolated() {
        return;
    }
    CEILING.store(120, Ordering::Relaxed);
    let ask = |pool, peak, priority| Request::new(pool, Cost { peak, work: peak }, priority, Arc::default(), None);
    // The smaller expensive jobs are work outliers in their respective pools.
    // The zoom alone is oversized by memory. Waiting peers hold no bytes.
    let _peers = [Pool::Detail, Pool::Visible, Pool::Stopped, Pool::Drive(1)]
        .map(|pool| ask(pool, 3, Priority::Ahead));
    let sharp = ask(Pool::Detail, 51, Priority::Current);
    assert!(sharp.try_start(4));
    let tile = ask(Pool::Visible, 45, Priority::Visible);
    assert!(!tile.try_start(4));
    let zoom = ask(Pool::Zoom, 1000, Priority::Current);
    assert!(!zoom.try_start(4));
    let jpg = ask(Pool::Fast, 29, Priority::Current);
    assert!(jpg.try_start(4));
    drop(sharp);
    assert!(!tile.try_start(4));
    assert!(zoom.try_start(4));
    assert!(!tile.try_start(4));
    drop(zoom);
    assert!(tile.try_start(4));
    let ahead = ask(Pool::Stopped, 31, Priority::Ahead);
    assert!(!ahead.try_start(4));
    drop((jpg, tile));
    assert!(ahead.try_start(4));
    let other = ask(Pool::Drive(1), 31, Priority::Visible);
    assert!(other.try_start(4));
    assert!(ahead.heavy() && other.heavy());
}

#[test]
fn browsing_a_later_jpeg_while_a_tiff_is_current() {
    use crate::{FastTier, FastWorkerCtx};
    use std::sync::atomic::{AtomicBool, AtomicU32};
    if !isolated() {
        return;
    }
    let hold = Hold::new(2);
    let shots = falcon_decode::scan_folder(&hold.root).unwrap();
    let (thumb, _) = crate::png_pool_tests::context(shots);
    let fast = FastTier::new();
    let (tx, rx) = mpsc::sync_channel(4);
    let (derive_tx, _) = mpsc::sync_channel(1);
    let ctx = FastWorkerCtx {
        camera: None,
        pump: fast.pump.clone(),
        cur_atomic: Arc::new(AtomicUsize::new(0)),
        hover_ask: fast.hover_ask.clone(),
        tx,
        shots: thumb.shots,
        generation: thumb.generation,
        scrub_dim_atomic: Arc::new(AtomicU32::new(1280)),
        fast_super: Arc::new(AtomicBool::new(true)),
        async_blur: Arc::default(),
        frost_thumb: Arc::default(),
        frost_map: thumb.frost_map,
        frost_misses: Arc::default(),
        fast_decodes: Arc::default(),
        fast_memory: fast.memory.clone(), fast_failed: fast.failed.clone(),
        orient_cache: thumb.orient_cache,
        detail_dim: Arc::new(AtomicU32::new(2560)),
        adapt_max: 2880,
        raw_mode: Arc::default(),
        det_epoch: Arc::default(),
        derive_tx,
        cloud_skipped: thumb.cloud_skipped,
    };
    fast.pump.0.lock().unwrap().list.1 = ctx.shots.lock().unwrap().index().clone();
    crate::spawn_fixed_fast_pool(2, false, &ctx);
    let push = |i, ahead| {
        let mut p = fast.pump.0.lock().unwrap();
        crate::support::pump_push_front(&mut p, i, false, ahead);
        fast.pump.1.notify_all();
    };
    push(0, false);
    hold.running.recv_timeout(LIMIT).unwrap();
    push(1, true);
    wait_for(|| fast.pump.0.lock().unwrap().deferred.contains_key(&1));
    ctx.cur_atomic.store(2, Ordering::Release);
    push(2, false);
    let first = rx.recv_timeout(LIMIT).unwrap();
    assert_eq!(first.id, 2);
    assert!(first.w > 0 && first.h > 0);
    assert!(hold.running.try_recv().is_err());
    hold.open();
    assert_eq!(rx.recv_timeout(LIMIT).unwrap().id, 0);
    assert_eq!(rx.recv_timeout(LIMIT).unwrap().id, 1);
    assert!(fast.failed.lock().unwrap().is_empty());
}

#[test]
fn full_grid_feed_keeps_room_for_another_visible_request() {
    full_feed(crate::GRID_FEED_PENDING_MAX);
}
#[test]
fn full_strip_feed_keeps_room_for_another_visible_request() {
    full_feed(N);
}

fn full_feed(limit: usize) {
    if !isolated() {
        return;
    }
    let hold = Hold::new(limit);
    let (ctx, send, replies) = pool(&hold, 2);
    let mut pending = HashSet::new();
    for i in 0..limit {
        crate::folder_grid::feed_visible_thumb(&send, &mut pending, i, 0, 0, limit);
    }
    hold.running.recv_timeout(LIMIT).unwrap();
    wait_for(|| ctx.sources.visible_limit(&pending, 0, limit) == limit * 2);
    let slots = ctx.sources.visible_limit(&pending, 0, limit);
    crate::folder_grid::feed_visible_thumb(&send, &mut pending, limit, 0, 0, slots);
    let r = replies.recv_timeout(LIMIT).unwrap();
    assert!(r.0 == limit && r.3 > 0 && pending.remove(&r.0));
    // Leaving the window retires all the expensive requests, including the one
    // inside the barrier. The next JPEG must not need any of their replies.
    for idx in 0..limit {
        send.send(crate::support::ThumbReq::retire(idx, 0)).unwrap();
    }
    wait_for(|| ctx.sources.visible_limit(&pending, 0, limit) == limit + 1);
    hold.open();
    wait_for(|| ctx.sources.visible_limit(&pending, 0, limit) == limit);
    assert!(replies.try_recv().is_err());
}

#[test]
fn a_covering_thumbnail_and_a_large_main_image_have_different_costs() {
    use falcon_decode::admission::{Cost, Target};
    let main = falcon_decode::encode_jpeg_rgb(&[31, 19, 22].repeat(1600 * 1200), 1600, 1200, 90).unwrap();
    let small = falcon_decode::encode_jpeg_rgb(&[31, 19, 22].repeat(320 * 240), 320, 240, 90).unwrap();
    let bytes = with_camera_preview(main, &small);
    let head = falcon_decode::head::read_head_facts(&mut std::io::Cursor::new(&bytes), bytes.len() as u64);
    let thumb = Target::thumbnail(256);
    let cost = thumb.cost(&head, bytes.len() as u64);
    assert_ne!(cost, Cost::UNKNOWN);
    assert_eq!(cost, thumb.cost(&head, u64::MAX));
    assert!(cost.work < Target::picture(1600, false).cost(&head, bytes.len() as u64).work);
    assert_eq!(thumb.cost(&HeadFacts::default(), 0), Cost::UNKNOWN);
}

#[test]
fn round276_camera_picture_is_ordinary_beside_visible_work() {
    use crate::work_room::*;
    use falcon_decode::admission::{Cost, Target};
    if !isolated() {
        return;
    }
    let path = std::env::temp_dir().join(format!("falcon-276-{}.raf", std::process::id()));
    let jpg = falcon_decode::encode_jpeg_rgb(&[56, 96, 132].repeat(640 * 480), 640, 480, 87).unwrap();
    let mut raw = vec![0; 128];
    raw[..15].copy_from_slice(b"FUJIFILMCCD-RAW");
    raw[84..88].copy_from_slice(&128u32.to_be_bytes());
    raw[88..92].copy_from_slice(&(jpg.len() as u32).to_be_bytes());
    raw.extend(&jpg);
    std::fs::write(&path, raw).unwrap();
    let mut shot = falcon_decode::Shot {
        id: 0, name: String::new(), has_raw: true, has_jpg: false, raw: Some(path.clone()),
        kind: falcon_decode::SrcKind::Jpeg, jpg: None, sniffed: None, cloud_placeholder: true,
    };
    let target = Target::picture(640, false);
    assert_eq!(Plan::local(&shot, target).cost, Cost::UNKNOWN);
    shot.cloud_placeholder = false;
    CEILING.store(64 << 20, Ordering::Relaxed);
    let visible = Request::new(Pool::Visible, Cost::raster((640, 480), None), Priority::Visible, Arc::default(), None);
    assert!(visible.try_start(4));
    let mut ahead = Pending::local(&shot, target, Pool::Fast, Priority::Ahead, Arc::default(), None);
    assert_ne!(ahead.plan.cost, Cost::UNKNOWN);
    assert!(ahead.plan.cost.peak >= 640 * 480 * 12 + jpg.len() as u64);
    assert!(ahead.request.try_start(4));
    assert!(!ahead.request.heavy());
    assert_eq!(ahead.run(|| falcon_decode::jpeg_bytes(&shot)).unwrap(), jpg);
    std::fs::remove_file(path).unwrap();
}

/// A queued JPEG that crosses a decoder scale boundary needs its new working size.
#[test]
fn resize_deferred_jpeg_must_be_repriced_before_another_attempt() {
    use crate::work_room::Plan;
    use falcon_decode::admission::Target;
    let root = std::env::temp_dir().join(format!("falcon-resize-price-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("resize.jpg");
    let jpg = falcon_decode::encode_jpeg_rgb(&[32, 180, 64].repeat(1600 * 1200), 1600, 1200, 89).unwrap();
    std::fs::write(&path, jpg).unwrap();
    let shot = falcon_decode::scan_folder(&root).unwrap().remove(0);
    let small = Plan::local(&shot, Target::picture(400, false));
    let big = Plan::local(&shot, Target::picture(1200, false));
    assert!(big.cost.peak > small.cost.peak);
    assert!(small.matches(&shot, 400));
    assert!(!small.matches(&shot, 1200));
    assert!(!big.matches(&shot, 400));
    drop((small, big));
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(root).unwrap();
}

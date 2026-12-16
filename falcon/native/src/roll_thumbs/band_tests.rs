//! One real worker owns the strip read. Subscribers go back to their own queues.
use super::*;
use crate::work_room::{Pending, Pool, Priority};
use falcon_decode::{admission::Target, browse_frame_or_superseded, Lane};

#[path = "first_picture_tests.rs"]
mod first_picture_tests;

struct Sample(PathBuf, Shot);
impl Sample {
    fn new(embedded: bool) -> Self {
        let root = std::env::temp_dir().join(format!("bands-274-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("generated.tif");
        falcon_decode::huge_tiff::write(&path, false, (4096, 3072), 0);
        if embedded {
            let jpeg = falcon_decode::encode_jpeg_rgb(&[202, 24, 48].repeat(320 * 240), 320, 240, 95).unwrap();
            let mut bytes = std::fs::read(&path).unwrap();
            let end = bytes.len();
            bytes[end - 4..].copy_from_slice(&(end as u32).to_le_bytes());
            bytes.extend(5u16.to_le_bytes());
            for (tag, value) in
                [(254u16, 1u32), (256, 320), (257, 240), (513, end as u32 + 66), (514, jpeg.len() as u32)]
            {
                bytes.extend(tag.to_le_bytes());
                bytes.extend(4u16.to_le_bytes());
                bytes.extend(1u32.to_le_bytes());
                bytes.extend(value.to_le_bytes());
            }
            bytes.extend([0; 4]);
            bytes.extend(jpeg);
            std::fs::write(path, bytes).unwrap();
        }
        let shot = falcon_decode::scan_folder(&root).unwrap().remove(0);
        Self(root, shot)
    }
    fn job(&self, pool: Pool, long: u32, priority: Priority) -> Pending {
        let target = if long == 256 { Target::thumbnail(long) } else { Target::picture(long, false) };
        Pending::local(&self.1, target, pool, priority, Arc::default(), None)
    }
    fn read(&self, mut job: Pending, long: u32) -> bool {
        assert!(job.request.try_start(3));
        let frame = job.run(|| browse_frame_or_superseded(&self.1, long, true, Lane::Fast));
        if job.request.stop().load(Ordering::Acquire) {
            return false;
        }
        let f = frame.unwrap().unwrap();
        assert_eq!((f.w, f.h), (long, long * 3 / 4));
        assert!(f.rgba[0].abs_diff(40) < 2);
        true
    }
}
impl Drop for Sample {
    fn drop(&mut self) {
        *falcon_decode::admission::BEFORE_BANDS.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn round274_tile_alone_never_reads_a_master() {
    if !isolated() {
        return;
    }
    let s = Sample::new(false);
    let mut job = s.job(Pool::Visible, 256, Priority::Visible);
    assert!(job.request.try_start(2));
    let tile = job.run(|| crate::shared_thumb::Sources::default().get(&s.1, 256)).unwrap();
    assert_eq!(tile.pixels.width(), 256);
    assert_eq!(falcon_decode::WHOLE_DECODES.get(), 0);
    assert_eq!(falcon_decode::admission::STRIPS.get(), 24);
}

#[test]
fn round274_stored_tile_publishes_during_a_held_pass() {
    if !isolated() {
        return;
    }
    let s = Sample::new(true);
    let (thumb, replies) = crate::png_pool_tests::context(vec![s.1.clone()]);
    let (tx, rx) = mpsc::channel();
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let wait = gate.clone();
    *falcon_decode::admission::BEFORE_BANDS.lock().unwrap() = Some(Arc::new(move |_| {
        tx.send(()).unwrap();
        let _guard = wait.1.wait_timeout_while(wait.0.lock().unwrap(), LIMIT, |v| !*v).unwrap();
    }));
    std::thread::scope(|scope| {
        let full = scope.spawn(|| s.read(s.job(Pool::Detail, 2048, Priority::Current), 2048));
        rx.recv_timeout(LIMIT).unwrap();
        static TWO: crate::thumb_width::Seats = crate::thumb_width::Seats::new(|| 2);
        let (send, jobs) = mpsc::channel();
        crate::spawn_fixed_thumb_pool_with(jobs, &thumb, crate::thumb_budget::shared(), 2, &TWO);
        crate::folder_grid::feed_visible_thumb(&send, &mut HashSet::new(), 0, 0, 0, 1);
        let (_, _, pixels, w, h, _, _, _) = replies.recv_timeout(LIMIT).unwrap();
        assert!(w >= 256 && h > 0);
        let crate::tick::ThumbPixels::Shared(display) = pixels else { panic!("missing shared base") };
        assert!(display.pixels.as_bytes()[0] > 190);
        assert!(!full.is_finished());
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        assert!(full.join().unwrap());
    });
}

#[test]
fn round274_cancel_owner_then_last_at_a_strip_boundary() {
    if !isolated() {
        return;
    }
    let s = Sample::new(false);
    let single = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
    single.install(|| {
        use falcon_decode::admission::{AFTER_STRIP, STRIPS};
        for last in [false, true] {
            STRIPS.set(0);
            let owner = s.job(Pool::Fast, 1920, Priority::Ahead);
            let other = s.job(Pool::Detail, 2048, Priority::Current);
            let first = owner.request.stop();
            let second = other.request.stop();
            let account = falcon_decode::admission::account();
            let initial = account.held_bytes();
            AFTER_STRIP.set(Some(Box::new(move || {
                first.store(true, Ordering::Release);
                if last {
                    AFTER_STRIP.set(Some(Box::new(move || second.store(true, Ordering::Release))));
                }
            })));
            assert!(!s.read(owner, 1920));
            assert_eq!(STRIPS.get(), if last { 2 } else { 24 });
            if !last {
                assert!(s.read(other, 2048));
                assert_eq!(STRIPS.get(), 24);
            } else {
                drop(other);
            }
            assert_eq!(account.held_bytes(), initial);
        }
    });
}

#[test]
fn round274_priority_follows_the_live_consumers() {
    if !isolated() {
        return;
    }
    let s = Sample::new(false);
    let owner = s.job(Pool::Fast, 1920, Priority::Ahead);
    assert!(owner.request.try_start(3));
    let tile = s.job(Pool::Visible, 256, Priority::Visible);
    assert!(!tile.request.try_start(3));
    assert_eq!(owner.request.rank_for_test(), Priority::Visible as u8);
    let sharp = s.job(Pool::Detail, 2048, Priority::Current);
    assert!(!sharp.request.try_start(3));
    assert_eq!(owner.request.rank_for_test(), Priority::Current as u8);
    sharp.request.stop().store(true, Ordering::Release);
    assert_eq!(owner.request.rank_for_test(), Priority::Visible as u8);
    drop(tile);
    assert_eq!(owner.request.rank_for_test(), Priority::Ahead as u8);
}

#[test]
fn round274_registered_and_late_asks_have_two_exact_passes() {
    if !isolated() {
        return;
    }
    let s = Sample::new(false);
    let early = s.job(Pool::Fast, 1920, Priority::Current);
    let path = s.1.clone();
    let mut pair = Target::thumbnail(Tier::Large.side());
    pair.keep = true;
    let mut tile = Pending::local(&path, pair, Pool::Drive(1), Priority::Visible, Arc::default(), None);
    let (tx, rx) = mpsc::channel();
    falcon_decode::admission::AFTER_STRIP.set(Some(Box::new(move || {
        let late = Pending::local(
            &path,
            Target::picture(2048, false),
            Pool::Detail,
            Priority::Current,
            Arc::default(),
            None,
        );
        tx.send(late).ok().unwrap();
    })));
    assert!(s.read(early, 1920));
    assert!(tile.request.try_start(2));
    let mut published = Vec::new();
    let facts = falcon_decode::head::read_file_facts(s.1.jpg.as_ref().unwrap(), FileRole::Finished);
    let target = TileSource {
        shot: &s.1,
        tier: Tier::Large,
        output: Gamut::Srgb,
        auto: true,
        turns: 0,
        base_ready: false,
        coverage: CoverSize::Long(Tier::Large.side()),
    };
    tile.run(|| {
        decode_tile(&target, &crate::shared_thumb::Sources::default(), &facts, None, &mut |state, frame, _, _| {
            published.push((state, frame.w));
            true
        })
    })
    .unwrap();
    assert_eq!(published, [(State::Soft, 256), (State::Sharp, Tier::Large.side())]);
    assert!(s.read(rx.recv_timeout(LIMIT).unwrap(), 2048));
    assert_eq!(falcon_decode::admission::STRIPS.get(), 48);
}

/// A cold Library tile joins two existing passes. Its 256 base comes from
/// a single reduced strip, its larger fit from the same strips as browsing.
#[test]
fn round275_two_directories_have_independent_workers_and_library_slots() {
    if !isolated() {
        return;
    }
    use falcon_decode::admission::STRIPS;
    let s = Sample::new(false);
    let path = s.1.jpg.as_ref().unwrap();
    add_level(path,320,240);
    let facts = falcon_decode::head::read_file_facts(path, FileRole::Finished);
    let mut small = s.job(Pool::Visible, 256, Priority::Visible);
    let large = s.job(Pool::Fast, 1920, Priority::Current);
    let mut pair = Target::thumbnail(Tier::Large.side());
    pair.keep = true;
    let mut tile = Pending::local(&s.1, pair, Pool::Drive(1), Priority::Visible, Arc::default(), None);
    assert!(small.request.try_start(3));
    assert!(!tile.request.try_start(3));
    assert!(s.read(large, 1920));
    assert_eq!(STRIPS.get(), 24);
    let frame = small.run(|| browse_frame_or_superseded(&s.1, 256, true, Lane::Thumb)).unwrap().unwrap();
    assert_eq!(frame.rgba[0], 46);
    assert!(tile.request.has_output());
    assert!(tile.request.try_start(3));
    let mut published = Vec::new();
    let target = TileSource {
        shot: &s.1,
        tier: Tier::Large,
        output: Gamut::Srgb,
        auto: true,
        turns: 0,
        base_ready: false,
        coverage: CoverSize::Long(Tier::Large.side()),
    };
    tile.run(|| {
        decode_tile(&target, &crate::shared_thumb::Sources::default(), &facts, None, &mut |state, frame, _, _| {
            published.push((state, frame.w, frame.rgba[0]));
            true
        })
    })
    .unwrap();
    assert_eq!(published, [(State::Soft, 256, 46), (State::Sharp, Tier::Large.side(), 40)]);
    assert_eq!(STRIPS.get(), 25);
}

#[test]
fn round279_stored_tiff_jpeg_and_editor() {
    if !isolated() {
        return;
    }
    let s = Sample::new(true);
    let path = s.1.jpg.as_ref().unwrap();
    let facts = falcon_decode::head::read_file_facts(path, FileRole::Finished);
    eprintln!(
        "TIFF length {}, stored JPEG {}",
        path.metadata().unwrap().len(),
        facts.embedded[0].range.end - facts.embedded[0].range.start
    );
    // The sharp reader can own the main pass before the photo worker starts.
    let mut owner = s.job(Pool::Detail, 2048, Priority::Current);
    assert!(owner.request.try_start(3));
    let mut waiting = s.job(Pool::Fast, 1920, Priority::Current);
    assert!(!waiting.request.try_start(3) && waiting.request.sharing_bands());
    let mut widths = Vec::new();
    waiting.run(|| falcon_decode::first_picture::while_sharing(&s.1, 1920, 2048, |_, frame| widths.push(frame.w)));
    assert_eq!(widths, [320]);
    let sharp = owner.run(|| browse_frame_or_superseded(&s.1, 2048, true, Lane::Native)).unwrap().unwrap();
    assert_eq!(sharp.w, 2048);
    drop(owner);
    assert!(waiting.request.has_output());
    assert!(s.read(waiting, 1920));
    assert_eq!(falcon_decode::admission::STRIPS.get(), 24);
    for edited in [false, true] {
        if edited {
            let mut bytes = std::fs::read(path).unwrap();
            let at = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
            let mut dir = bytes[at..at + 126].to_vec();
            dir[0] = 11;
            let mut tag = vec![49, 1, 2, 0, 6, 0, 0, 0];
            tag.extend((bytes.len() as u32).to_le_bytes());
            bytes.extend(b"Adobe\0");
            dir.splice(110..110, tag);
            let next = bytes.len() as u32;
            bytes[4..8].copy_from_slice(&next.to_le_bytes());
            bytes.extend(dir);
            std::fs::write(path, bytes).unwrap();
        }
        let mut job = s.job(Pool::Fast, 1920, Priority::Current);
        assert!(job.request.try_start(3));
        let mut first = None;
        falcon_decode::admission::STRIPS.set(0);
        let proper = job
            .run(|| {
                falcon_decode::first_picture::browse(&s.1, 1920, true, 2048, |size, frame| {
                    assert_eq!(size, (4096, 3072));
                    assert_eq!(falcon_decode::admission::STRIPS.get(), 0);
                    assert!(frame.rgba[0] > 190);
                    first = Some(frame.w);
                })
            })
            .unwrap()
            .unwrap();
        assert_eq!(first, (!edited).then_some(320));
        assert_eq!((proper.w, proper.rgba[0]), (1920, 40));
        assert_eq!(falcon_decode::admission::STRIPS.get(), 24);
    }
}

#[test]
fn round279_progressive_library_soft_then_own_size() {
    if !isolated() {
        return;
    }
    let s = Sample::new(false);
    let mut shot = s.1.clone();
    let path = s.0.join("passes.jpg");
    let mut bytes = Vec::new();
    let mut enc = jpeg_encoder::Encoder::new(&mut bytes, 92);
    enc.set_progressive_scans(4);
    let pixels: Vec<_> = (0u32..2048 * 1024 * 3).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
    enc.encode(&pixels, 2048, 1024, jpeg_encoder::ColorType::Rgb).unwrap();
    std::fs::write(&path, bytes).unwrap();
    shot.kind = SrcKind::Jpeg;
    shot.sniffed = Some(SrcKind::Jpeg);
    shot.jpg = Some(path.clone());
    let facts = falcon_decode::head::read_file_facts(&path, FileRole::Finished);
    for (cap, tier) in [(2048, Tier::Medium), (2047, Tier::Medium), (2047, Tier::Large)] {
        let target = TileSource {
            shot: &shot,
            tier,
            output: Gamut::Srgb,
            auto: true,
            turns: 0,
            base_ready: false,
            coverage: CoverSize::Long(tier.side()),
        };
        let sources = crate::shared_thumb::Sources::default();
        sources.set_detail_cap(cap);
        let mut results = Vec::new();
        decode_tile(
            &target,
            &sources,
            &facts,
            Some(std::fs::File::open(&path).unwrap()),
            &mut |state, frame, _, _| {
                results.push((state, frame.w, frame.h));
                true
            },
        )
        .unwrap();
        let mut expected = vec![(State::Sharp, tier.side(), tier.side() / 2)];
        if cap < 2048 {
            expected.insert(0, (State::Rough, 256, 128));
        }
        assert_eq!(results, expected);
    }
}

#[test]
fn round280_jxl_library_soft_then_proper() {
    if !isolated() {
        return;
    }
    let sample = Sample::new(false);
    let path = sample.0.join("turn.jxl");
    std::fs::write(&path, falcon_decode::JXL_TURN).unwrap();
    let shot = Shot { kind: SrcKind::Jxl, sniffed: Some(SrcKind::Jxl), jpg: Some(path.clone()), ..sample.1.clone() };
    let facts = falcon_decode::head::read_file_facts(&path, FileRole::Finished);
    let sources = crate::shared_thumb::Sources::default();
    sources.set_detail_cap(511);
    let target = TileSource {
        shot: &shot,
        tier: Tier::Medium,
        output: Gamut::Srgb,
        auto: true,
        turns: 0,
        base_ready: false,
        coverage: CoverSize::Long(256),
    };
    let mut results = Vec::new();
    decode_tile(&target, &sources, &facts, Some(std::fs::File::open(&path).unwrap()), &mut |state, frame, _, _| {
        results.push((state, frame.w, frame.h, frame.rgba));
        true
    }).unwrap();
    assert_eq!(results.iter().map(|r| (r.0,r.1,r.2)).collect::<Vec<_>>(),
        [(State::Rough,128,256),(State::Sharp,128,256)]);
    assert!(results[0].3 != results[1].3);
    assert!(results[1].3 == falcon_decode::fast_frame_rgba(&shot,256,true).unwrap().0);
}

fn add_level(path: &Path, w: u32, h: u32) {
    let mut bytes = std::fs::read(path).unwrap();
    let end = bytes.len();
    bytes[end - 4..].copy_from_slice(&(end as u32).to_le_bytes());
    let bits = end as u32 + 2 + 12 * 10 + 4;
    bytes.extend(10u16.to_le_bytes());
    for (tag, ty, count, value) in [
        (254u16, 4u16, 1u32, 1u32),
        (256, 4, 1, w),
        (257, 4, 1, h),
        (258, 3, 3, bits),
        (259, 3, 1, 1),
        (262, 3, 1, 2),
        (273, 4, 1, bits + 6),
        (277, 3, 1, 3),
        (278, 4, 1, h),
        (279, 4, 1, w * h * 3),
    ] {
        bytes.extend(tag.to_le_bytes());
        bytes.extend(ty.to_le_bytes());
        bytes.extend(count.to_le_bytes());
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend([0; 4]);
    bytes.extend([8, 0].repeat(3));
    bytes.extend([46, 40, 100].repeat((w * h) as usize));
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn round279_moving_off_during_the_first_strip_stops_and_releases_the_claim() {
    if !isolated() {
        return;
    }
    use falcon_decode::admission::{account, AFTER_STRIP, STRIPS};
    let s = Sample::new(false);
    add_level(s.1.jpg.as_ref().unwrap(), 64, 48);
    let mut job = s.job(Pool::Fast, 1920, Priority::Current);
    let mut claims = crate::photo_flight::Claims::default();
    let ticket = claims.issue(0, 0, None, false);
    assert!(job.request.try_start(3));
    job.request.follow_visible(&ticket, Priority::Current);
    let start = account().held_bytes();
    AFTER_STRIP.set(Some(Box::new(move || {
        assert!(account().held_bytes() > start);
        crate::work_room::selection(crate::support::ExplicitSet::new(1, false, 0, 0, 2, None, -1));
    })));
    let result = job.run(|| {
        falcon_decode::first_picture::browse(&s.1, 1920, true, 2048, |_, _| panic!("cancelled picture published"))
    });
    assert!(job.request.stop().load(Ordering::Acquire));
    assert!(result.is_err() || result.unwrap().is_none());
    assert_eq!(STRIPS.get(), 1);
    drop(job);
    assert_eq!(account().held_bytes(), start);
}

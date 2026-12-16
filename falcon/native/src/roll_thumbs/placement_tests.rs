use super::*;
use crate::roll_model::{Cut, TimelineLevel, TileDateState};

fn timeline_model(n: usize, month: bool) -> RollModel {
    placement_model(n, month, Cut::Timeline(TimelineLevel::Days))
}
fn placement_model(n: usize, month: bool, cut: Cut) -> RollModel {
    let mut m = RollModel::start(Arc::new(Images(n)), PathBuf::from(if month { "2024-01" } else { "R" }),
        WalkConfig { limits: WalkLimits::default(), platform: Platform::Windows, home: None,
            own_names: vec![], export_manifest: "falcon_export.json".into() }, 960.0, CellSize::SMALL).unwrap();
    m.cut(cut);
    wait_for(|| { m.install_ready(4); m.snapshot().is_some_and(|s| s.progress == Progress::Finished && s.cut == cut) });
    m
}
fn pump(s: &mut ThumbService, m: &mut RollModel, slots: &SlotAllocator, placed: &mut usize) {
    let u = s.drain(slots, |_| {});
    *placed += u.placements.len();
    m.dates(u.dates);
    m.placements(u.placements);
    let snap = m.snapshot().unwrap().clone();
    s.queue_dates(&snap, 256);
}
fn service(door: HeadDoor, gate: Gate) -> ThumbService {
    on_drive(door, gate, DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1))
}
fn on_drive(door: HeadDoor, gate: Gate, drive: DriveScheduler) -> ThumbService {
    ThumbService::with(drive, Gamut::Srgb, 0, door, gate, Arc::new(|_, _| Ok(())), Arc::new(|_| ReviewPeek::Absent))
}

/// Falsifiers: bypass queue_placement; discard UNSURE; keep a month estimate after a missing date is confirmed. The class2 count and actual settled model key/mark pin the full path.
#[test]
fn b4_placement_only_unread_photos_keep_the_month_estimate() {
    let mut m = timeline_model(400, true);
    let opens = Arc::new(AtomicUsize::new(0)); let seen = opens.clone();
    let mut s = service(Arc::new(move |_, _| { seen.fetch_add(1, Ordering::SeqCst);
        HeadFacts { date: DateState::KnownAbsent, ..HeadFacts::default() } }), Arc::new(|_| false));
    let slots = SlotAllocator::new(0); let mut placed = 0;
    // Drive only until the finished placement is queued, before enabling the quiet pass.
    wait_for(|| {
        let u = s.drain(&slots, |_| {});
        m.dates(u.dates);
        if !u.placements.is_empty() { placed += u.placements.len(); m.placements(u.placements); return true; }
        assert!(opens.load(Ordering::SeqCst) <= 10, "class2 must finish its ten samples before the quiet pass");
        s.queue_dates(m.snapshot().unwrap(), 256); false
    });
    assert_eq!(placed, 1);
    assert_eq!(opens.load(Ordering::SeqCst), 10, "only the two dependent dateless sample batches");
    wait_for(|| m.snapshot().unwrap().folders[&0].record.estimate(1).is_some());
    let snap = m.snapshot().unwrap();
    assert_eq!(snap.date_progress.read, 10);
    assert!(snap.folders[&0].record.unsure(1), "month-bound unread estimates retain UNSURE");
    assert!(!snap.date_progress.complete);
    assert_eq!(snap.date_reorders, 0, "samples alone do not reorder a resting group");
    let months = &snap.order.timeline.as_ref().unwrap().months.groups;
    let january = |year| crate::roll_model::CalendarGroup::Month(year, 1);
    assert!(months.iter().any(|m| m.calendar == january(2024) && m.ranks.len() == 390),
        "only the 390 unread estimates belong in the folder month");
    assert!(months.iter().any(|m| m.calendar == january(1970) && m.ranks.len() == 10),
        "the ten confirmed absences use their file dates");
    wait_for(|| { pump(&mut s, &mut m, &slots, &mut placed); m.snapshot().unwrap().date_progress.complete });
    let snap = m.snapshot().unwrap();
    assert_eq!(opens.load(Ordering::SeqCst), 400, "quiet pass reads only the remaining photos");
    assert_eq!(snap.date_reorders, 1, "one completion reorder");
    assert!(snap.order.timeline.as_ref().unwrap().months.groups.len() == 1);
    for row in 0..400 {
        let key = PhotoKey { folder: 0, row };
        assert_eq!(snap.folders[&0].record.date(row as usize), DateSlot::KnownAbsent);
        assert_eq!(snap.tile_date_state(key), Some(TileDateState::FileDate));
    }
    assert_eq!(snap.order.timeline.as_ref().unwrap().months.groups[0].calendar, january(1970));
}

/// Falsifiers: route samples to Rest; remove the scheduler cloud gate; overwrite real states
/// with estimates. Known slots are not reread; samples and real tile reads share one head.
#[test]
fn b4_placement_preserves_real_dates_and_uses_shared_date_priority_and_cloud_gate() {
    let mut m = timeline_model(200, false);
    let key = |row| PhotoKey { folder: 0, row };
    let exact = crate::support::exif_datetime_epoch("2024:01:01 12:00:00").unwrap();
    m.dates(vec![(key(0), DateSlot::Known(exact), 0), (key(17), DateSlot::KnownAbsent, 0),
        (key(18), DateSlot::Unavailable, 0)]);
    wait_for(|| m.snapshot().unwrap().folders[&0].record.date(0) == DateSlot::Known(exact));
    let opened = Arc::new(Mutex::new(HashSet::new())); let seen = opened.clone();
    let mut s = service(Arc::new(move |p, role| {
        assert!(seen.lock().unwrap().insert(p.to_path_buf()), "a head is read only once");
        assert!(!p.ends_with("cloud.jpg"), "fresh cloud gate is the shared read door");
        assert!(!p.ends_with("p000000.jpg") && !p.ends_with("p000017.jpg") && !p.ends_with("p000018.jpg"), "known results must not be reread");
        #[cfg(windows)] {
            use windows::Win32::System::Threading::{GetCurrentThread,GetThreadPriority};
            // SAFETY: inspect this worker's priority; no thread state is changed.
            assert_eq!(unsafe { GetThreadPriority(GetCurrentThread()) }, 0, "class2 samples are Date, not quiet Rest");
        }
        head(p, role)
    }), Arc::new(|p| p.ends_with("cloud.jpg")));
    let mut slots = SlotAllocator::new(1);
    let snap = m.snapshot().unwrap().clone();
    // This listed-local photo is online-only at the actual read door. Its tile and any
    // sample share that gate, and its eventual unavailable result must keep its state.
    let cloud_rank = snap.order.ranks[&key(44)];
    s.request_view(&snap, &mut slots, request(cloud_rank..cloud_rank+1, spec(1)));
    wait_for(|| {
        let u = s.drain(&slots, |_| {}); m.dates(u.dates);
        if !u.placements.is_empty() {
            // A concurrently requested tile may supply an exact answer while pure placement
            // is finishing. The delayed estimate must not replace any of these three states.
            m.dates(vec![(key(2), DateSlot::Known(exact+7), 0), (key(3), DateSlot::KnownAbsent, 0),
                (key(4), DateSlot::Unavailable, 0)]);
            m.placements(u.placements); return true;
        }
        s.queue_dates(m.snapshot().unwrap(), 256); false
    });
    wait_for(|| m.snapshot().unwrap().folders[&0].record.estimate(1).is_some());
    let snap = m.snapshot().unwrap(); let record = &snap.folders[&0].record;
    assert_eq!(record.date(0), DateSlot::Known(exact));
    assert_eq!(record.date(17), DateSlot::KnownAbsent);
    assert_eq!(record.date(18), DateSlot::Unavailable);
    assert_eq!(record.estimate(1), Some(exact));
    assert_eq!(record.date(2), DateSlot::Known(exact+7));
    assert_eq!(record.date(3), DateSlot::KnownAbsent);
    assert_eq!(record.date(4), DateSlot::Unavailable);
    assert_eq!(record.date(44), DateSlot::Unavailable);
    assert_eq!(record.estimate(44), None);
    assert!(!opened.lock().unwrap().iter().any(|p| p.ends_with("cloud.jpg")), "cloud file must never reach the door, even a caught reader panic");
    assert!(opened.lock().unwrap().len() < 20, "rough placement samples rather than reading the tree");
    // A completion already drained while a snapshot is stale is reused by a later sample batch.
    // Cancellation drops its reply channel and prevents a finished placement crossing sessions.
    s.cancel();
    assert!(s.drain(&slots, |_| {}).placements.is_empty());
}

/// Falsifier: keep the class2 run on cancel. Its blocked batch would deliver into the next session.
#[test]
fn b4_placement_cancel_drops_pending_round_and_late_head_result() {
    let mut m = timeline_model(400, true);
    let (begun, started) = mpsc::channel(); let (release, held) = mpsc::channel();
    let held = Arc::new(Mutex::new(held)); let (ended, finished) = mpsc::channel();
    let drive = DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1);
    let mut s = on_drive(Arc::new(move |_, _| { begun.send(()).unwrap();
        held.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
        ended.send(()).unwrap(); HeadFacts { date: DateState::KnownAbsent, ..HeadFacts::default() }
    }), Arc::new(|_| false), drive.clone());
    let slots = SlotAllocator::new(0);
    wait_for(|| { s.queue_dates(m.snapshot().unwrap(), 256); started.try_recv().is_ok() });
    assert!(s.placement.running());
    s.cancel();
    assert!(!s.placement.running(), "pending pure placement cancelled with its session");
    let (notified, notification) = mpsc::channel();
    let sentinel = ReadScheduler::on(drive, |_: &u32| (), |_| false, notified);
    sentinel.submit(0, ReadClass::Clicked, 0, 0, Vec::new());
    release.send(()).unwrap(); finished.recv_timeout(Duration::from_secs(10)).unwrap();
    notification.recv_timeout(Duration::from_secs(10)).unwrap(); // the same one-slot drive has finished the old reader
    let u = s.drain(&slots, |_| {});
    assert!(u.dates.is_empty() && u.placements.is_empty(), "late results cannot enter another session");
}

/// Falsifier: letting a folder month override file dates on switching from Folder to Timeline.
#[test]
fn b4_placement_known_undated_folder_to_timeline_publishes_without_a_read() {
    let mut m = placement_model(40, true, Cut::Folder);
    m.dates((0..40).map(|row| (PhotoKey { folder: 0, row }, DateSlot::KnownAbsent, 0)).collect());
    wait_for(|| m.snapshot().unwrap().order.slices[0].dates_settled);
    m.cut(Cut::Timeline(TimelineLevel::Days));
    wait_for(|| matches!(m.snapshot().unwrap().cut, Cut::Timeline(_)));
    let before = m.snapshot().unwrap().order_builds;
    let mut s = service(Arc::new(|_, _| panic!("all dates already read")), Arc::new(|_| false));
    let slots = SlotAllocator::new(0); let mut placed = 0;
    wait_for(|| { pump(&mut s, &mut m, &slots, &mut placed);
        placed == 1 && m.snapshot().unwrap().date_progress.complete });
    let snap = m.snapshot().unwrap();
    assert!(snap.order.timeline.as_ref().unwrap().months.groups.iter()
        .all(|g| matches!(g.calendar, crate::roll_model::CalendarGroup::Month(1970, 1))),
        "known missing capture dates stay on their file dates");
    assert_eq!(placed, 1);
    assert_eq!(snap.order_builds, before, "a month bound for Folder does not reorder the Timeline");
    assert_eq!(snap.date_reorders, 0, "no read-driven reorder with all dates already known");
    assert!(snap.date_progress.complete);
    assert!(s.head_asked.is_empty());
    assert!(snap.order.photos.iter().all(|&key| snap.tile_date_state(key) == Some(TileDateState::FileDate)));
}

/// Falsifiers: demote Tile to Date in placement reprioritization; or resubmit an outstanding
/// head in request_view. Active and queued samples both supply a tile without a second open.
#[test]
fn b4_placement_pending_round_yields_to_tile_and_reuses_its_head() {
    let mut m = timeline_model(400, false);
    let (begun, started) = mpsc::channel(); let (release, held) = mpsc::channel();
    let held = Arc::new(Mutex::new(held));
    let order = Arc::new(Mutex::new(Vec::new())); let seen = order.clone();
    let drive = DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1);
    let mut s = on_drive(Arc::new(move |p, role| {
        let row = p.file_stem().unwrap().to_str().unwrap().trim_start_matches('p').parse::<u32>().unwrap();
        let first = { let mut v = seen.lock().unwrap(); v.push(row); v.len() == 1 };
        if first { begun.send(()).unwrap(); held.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap(); }
        head(p, role)
    }), Arc::new(|_| false), drive.clone());
    let mut slots = SlotAllocator::new(1);
    wait_for(|| { s.queue_dates(m.snapshot().unwrap(), 256); started.try_recv().is_ok() });
    // The first sample is active. Visiting it must wait for its same near-facts reply.
    let active = m.snapshot().unwrap().clone(); let first = active.order.ranks[&PhotoKey { folder: 0, row: 0 }];
    s.request_view(&active, &mut slots, request(first..first+1, spec(1)));
    // Pick a later sample in this very round, so Tile promotion also proves head sharing.
    let key = PhotoKey { folder: 0, row: 299 };
    let snap = m.snapshot().unwrap().clone(); let rank = snap.order.ranks[&key];
    s.request_view(&snap, &mut slots, request(rank..rank+1, spec(1)));
    s.queue_dates(&snap, 256);
    release.send(()).unwrap();
    wait_for(|| {
        let u = s.drain(&slots, |_| {}); m.dates(u.dates);
        if !u.placements.is_empty() { m.placements(u.placements); return true; }
        s.queue_dates(m.snapshot().unwrap(), 256); false
    });
    let (done, completed) = mpsc::channel();
    let sentinel = ReadScheduler::on(drive, |_: &u32| (), |_| false, done);
    sentinel.submit_priority(0, ReadClass::Rest, u64::MAX, 0, 0, Vec::new());
    completed.recv_timeout(Duration::from_secs(10)).unwrap();
    let seen = order.lock().unwrap();
    assert_eq!(seen.iter().filter(|&&row| row == 0).count(), 1, "active sample is reused by its tile");
    assert_eq!(seen[1], 299, "visible tile precedes the pending Date samples");
    assert_eq!(seen.iter().filter(|&&row| row == 299).count(), 1, "the tile and sample share one head");
}

/// Falsifier: placement samples of class AheadDate. With the app clock on and hands on, a drive's readers keep reads
/// of class Rest and AheadDate to the moving width (`read_scheduler`'s `next_read`), and the visible Timeline groups'
/// dates are asked only once the placement samples have answered (`queue_dates`). So the samples must be of a class
/// the clock never narrows: the person opens the Timeline and scrolls while it lays out, and its layout is not late.
#[test]
fn hands_clock_timeline_layout_reads_are_never_narrowed() {
    let mut m = timeline_model(400, false);
    let (begun, started) = mpsc::channel(); let (release, held) = mpsc::channel();
    let held = Arc::new(Mutex::new(held));
    let first = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let drive = DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, 1, 1);
    let mut s = on_drive(Arc::new(move |p, role| {
        if first.swap(false, Ordering::SeqCst) {
            begun.send(()).unwrap();
            held.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
        }
        head(p, role)
    }), Arc::new(|_| false), drive.clone());
    wait_for(|| { s.queue_dates(m.snapshot().unwrap(), 256); started.try_recv().is_ok() });
    assert!(s.placement.running());
    let waiting = drive.queued_classes();
    assert!(!waiting.is_empty(), "the placement samples wait behind the first");
    assert!(waiting.iter().all(|&class| class == ReadClass::Date), "placement samples are layout reads: {waiting:?}");
    assert!(!s.queue_dates(m.snapshot().unwrap(), 256), "the visible groups' dates wait for the samples");
    release.send(()).unwrap();
}

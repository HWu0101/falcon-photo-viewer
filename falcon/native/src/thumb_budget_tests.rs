//! Rows of the PNG thumbnail round (27 November 2026, the owner: "build 1, 2 and 3"): which on-screen thumbnails the
//! lane takes, and the pixel budget every whole-picture thumbnail decode of the fixed pool asks first
//! (`thumb_budget.rs`).
use super::*;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

fn shot(kind: SrcKind, has_jpg: bool, path: &str) -> Shot {
    Shot {
        id: 0,
        name: "P_0001".into(),
        has_raw: !has_jpg,
        has_jpg,
        raw: (!has_jpg).then(|| std::path::PathBuf::from(format!("{path}.CR3"))),
        jpg: has_jpg.then(|| std::path::PathBuf::from(path)),
        kind,
        cloud_placeholder: false,
        sniffed: None,
    }
}

/// Waits (a test only) until `cond` holds; fails after ten seconds.
fn until(what: &str, cond: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !cond() {
        assert!(Instant::now() < end, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Every finished picture on screen goes to the lane, whatever its format; a RAW-only photo stays with the ordinary
/// workers.
///
/// FALSIFIER: put back the old condition in `visible_lane::takes` (`shot.has_jpg && shot.kind == SrcKind::Jpeg`) and
/// this row reddens at the PNG.
#[test]
fn the_lane_takes_every_finished_picture_on_screen() {
    for kind in [SrcKind::Jpeg, SrcKind::Png, SrcKind::Tiff, SrcKind::Heic, SrcKind::Webp, SrcKind::Jxl] {
        assert!(crate::visible_lane::takes(&shot(kind, true, "C:/f/P_0001.x")), "{kind:?} on screen goes to the lane");
    }
    assert!(!crate::visible_lane::takes(&shot(SrcKind::Unsupported, false, "C:/f/P_0001")), "a RAW-only photo does not");
}

/// Eight decodes of 40 pixels ask a budget of 100 at once: never more than 100 are held, two run side by side, and
/// every one of them runs.
///
/// Falsifier: make `fits` always grant room and the concurrent reservations reach 320.
#[test]
fn never_more_pixels_in_flight_than_the_budget() {
    let budget = Arc::new(PixelBudget::new(100));
    let peak = Arc::new(AtomicU64::new(0));
    let done = Arc::new(AtomicUsize::new(0));
    let threads: Vec<_> = (0..8).map(|i| {
        let (budget, peak, done) = (budget.clone(), peak.clone(), done.clone());
        std::thread::spawn(move || {
            let _room = budget.admit(40, i % 2 == 0);
            peak.fetch_max(budget.in_flight().0, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(20));
            done.fetch_add(1, Ordering::SeqCst);
        })
    }).collect();
    for t in threads { t.join().unwrap(); }
    assert_eq!(done.load(Ordering::SeqCst), 8, "every decode ran");
    assert!(peak.load(Ordering::SeqCst) <= 100, "at most the budget in flight, saw {}", peak.load(Ordering::SeqCst));
    assert_eq!(peak.load(Ordering::SeqCst), 80, "two that fit run side by side");
    assert_eq!(budget.in_flight(), (0, 0), "all given back");
}

/// A decode larger than the whole budget waits for what is in flight, then runs alone; a small one that asked after
/// it does not overtake it, and runs once it is done. A decode that counts nothing (a JPEG) never waits.
///
/// Falsifiers: remove the empty-budget exception in `fits` and the oversized decode never
/// starts. Bypass the FIFO check in `Waiter::precedes` and the small decode overtakes it.
#[test]
fn a_decode_larger_than_the_budget_runs_alone_and_nothing_overtakes_it() {
    let budget = Arc::new(PixelBudget::new(100));
    let first = budget.admit(60, true);
    let (tx, rx) = mpsc::channel::<&'static str>();
    let large = {
        let (budget, tx) = (budget.clone(), tx.clone());
        std::thread::spawn(move || {
            let _room = budget.admit(150, true);
            tx.send("large in").unwrap();
            assert_eq!(budget.in_flight(), (150, 1), "the large one runs alone");
            std::thread::sleep(Duration::from_millis(50));
            tx.send("large out").unwrap();
        })
    };
    until("the large one waits", || budget.waiting() == 1);
    let small = {
        let (budget, tx) = (budget.clone(), tx.clone());
        std::thread::spawn(move || {
            let _room = budget.admit(10, true);
            tx.send("small in").unwrap();
        })
    };
    until("the small one waits behind it", || budget.waiting() == 2);
    // A JPEG's decode counts nothing and passes at once, beside everything.
    drop(budget.admit(0, false));
    assert!(rx.try_recv().is_err(), "nobody got in while the first decode holds 60 of 100");
    drop(first);
    let order: Vec<_> = (0..3).map(|_| rx.recv_timeout(Duration::from_secs(10)).expect("the large one runs alone")).collect();
    assert_eq!(order, ["large in", "large out", "small in"], "nothing overtakes the large one");
    large.join().unwrap();
    small.join().unwrap();
    assert_eq!(budget.in_flight(), (0, 0));
}

/// While a decode holds the whole budget, work ahead of the person asks first and a tile on screen asks after it:
/// when room frees, the tile on screen is let in first.
///
/// Falsifier: order waiters by ticket alone in `Waiter::precedes` and background work enters first.
#[test]
fn tiles_on_screen_are_let_in_before_work_ahead() {
    let budget = Arc::new(PixelBudget::new(100));
    let full = budget.admit(100, true);
    let (tx, rx) = mpsc::channel::<&'static str>();
    let ask = |name: &'static str, on_screen: bool| {
        let (budget, tx) = (budget.clone(), tx.clone());
        std::thread::spawn(move || {
            let _room = budget.admit(60, on_screen);
            tx.send(name).unwrap();
            std::thread::sleep(Duration::from_millis(30));
        })
    };
    let ahead = ask("ahead", false);
    until("the work ahead waits", || budget.waiting() == 1);
    let tile = ask("tile", true);
    until("the tile waits", || budget.waiting() == 2);
    drop(full);
    let order: Vec<_> = (0..2).map(|_| rx.recv_timeout(Duration::from_secs(10)).unwrap()).collect();
    assert_eq!(order, ["tile", "ahead"], "the tile on screen first");
    ahead.join().unwrap();
    tile.join().unwrap();
}

/// A picture read whole counts its header's pixels; a JPEG, a HEIC and a RAW-only photo count nothing (their
/// thumbnails never read the whole picture). The shared ceiling is an eighth of installed RAM in eight-byte units.
///
/// FALSIFIERS: make `charge` answer 0 for every shot and this row reddens at the PNG; take `SrcKind::Heic` out of
/// `charge`'s first test and it reddens at "a HEIC counts nothing" (the system codec reads the file's size).
#[test]
fn a_whole_picture_read_counts_its_header_s_pixels() {
    let base = std::env::temp_dir().join(format!("falcon_png3_charge_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let path = base.join("P_0001.png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&path).unwrap()), 64, 48);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().unwrap();
    w.write_image_data(&vec![128u8; 64 * 48 * 3]).unwrap();
    w.finish().unwrap();
    assert_eq!(charge(&shot(SrcKind::Png, true, path.to_str().unwrap())), 64 * 48, "a PNG counts its pixels");
    assert_eq!(charge(&shot(SrcKind::Heic, true, path.to_str().unwrap())), 0, "a HEIC counts nothing");
    assert_eq!(charge(&shot(SrcKind::Jpeg, true, "C:/f/P_0001.JPG")), 0, "a JPEG counts nothing");
    assert_eq!(charge(&shot(SrcKind::Unsupported, false, "C:/f/P_0001")), 0, "a RAW-only photo counts nothing");
    let _ = std::fs::remove_dir_all(&base);
    assert_eq!(cap_for_ram(64_000_000_000), 1_000_000_000, "64 GB: a gigapixel");
    assert_eq!(cap_for_ram(8_000_000_000), 125_000_000, "8 GB: 125 MP");
}

/// The ordinary thumbnail workers follow the speed setting (`thumb_width::width`, the Library's shared width rule):
/// Performance every core, Balanced all but one, Power saver its share; never past the queue's 48. The whole folder's
/// share of the queue follows the same width, from 8 up to just below the frost feeder's 32.
///
/// FALSIFIERS: make `thumb_width::width` answer the old `(cores / 4).clamp(2, 4)` and this row reddens at Balanced;
/// make `folder_grid::whole_folder_share` answer `WHOLE_FOLDER_PENDING_FLOOR` and it reddens at "the share follows".
#[test]
fn the_ordinary_workers_and_the_whole_folder_share_follow_the_speed_setting() {
    use crate::support::{MODE_BALANCED, MODE_PERFORMANCE, MODE_POWER_SAVER};
    use crate::thumb_width::width;
    assert_eq!(width(MODE_BALANCED, 20), 19, "Balanced: all but one");
    assert_eq!(width(MODE_PERFORMANCE, 20), 20, "Performance: every core");
    assert_eq!(width(MODE_POWER_SAVER, 20), crate::support::efficiency_worker_share(20), "Power saver: its share");
    assert_eq!(width(MODE_PERFORMANCE, 96), crate::THUMB_PENDING_MAX, "never past the queue's cap");
    use crate::folder_grid::{whole_folder_share, WHOLE_FOLDER_PENDING_FLOOR};
    assert_eq!(whole_folder_share(19), 19, "the share follows the width");
    assert_eq!(whole_folder_share(2), WHOLE_FOLDER_PENDING_FLOOR, "never below the floor");
    assert_eq!(whole_folder_share(48), crate::FROST_FEED_PENDING_MAX - 1, "below the frost feeder's share");
}

static SEAT_WIDTH: AtomicUsize = AtomicUsize::new(2);
fn seat_width() -> usize {
    SEAT_WIDTH.load(Ordering::SeqCst)
}

/// Six workers ask for a seat at a width of 2: two work, four wait; a wider setting lets two more in at once
/// (`Seats::changed`, as the speed setting's change calls it), and a seat given back lets the next one in.
///
/// FALSIFIER: drop the wait loop of `Seats::sit` and this row reddens at "two seated" (all six sit at once).
#[test]
fn never_more_workers_than_the_width_and_a_wider_setting_lets_more_in() {
    let seats: &'static crate::thumb_width::Seats = Box::leak(Box::new(crate::thumb_width::Seats::new(seat_width)));
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let go = Arc::new(std::sync::Mutex::new(go_rx));
    let workers: Vec<_> = (0..6).map(|_| {
        let go = go.clone();
        std::thread::spawn(move || {
            let _seat = seats.sit();
            let _ = go.lock().unwrap().recv();
        })
    }).collect();
    until("two seated", || seats.taken() == 2);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(seats.taken(), 2, "never more than the width at work");
    SEAT_WIDTH.store(4, Ordering::SeqCst);
    seats.changed();
    until("four seated after the wider setting", || seats.taken() == 4);
    go_tx.send(()).unwrap();
    until("the next one takes the seat given back", || seats.taken() == 4);
    for _ in 0..5 { go_tx.send(()).unwrap(); }
    for w in workers { w.join().unwrap(); }
    assert_eq!(seats.taken(), 0);
}

/// The on-screen lane never runs more jobs at once than its limit: a fifth job waits until one ends, so no more tiles
/// on screen decode at normal priority at once than the width.
///
/// FALSIFIER: drop the wait loop of `Lane::spawn_within` and this row reddens with four running.
#[test]
fn the_on_screen_lane_never_runs_more_than_its_width() {
    let lane = crate::visible_lane::Lane::start(4, "lane-width-row").unwrap();
    let running = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    for _ in 0..5 {
        let (running, peak) = (running.clone(), peak.clone());
        let queued = lane.spawn_within(|| 2, || false, move || {
            peak.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(30));
            running.fetch_sub(1, Ordering::SeqCst);
        });
        assert!(queued.is_ok(), "queued");
    }
    until("all ran", || lane.busy() == 0);
    assert_eq!(peak.load(Ordering::SeqCst), 2, "at most the width at once");
}

/// While the person moves the photo view, the photo view's thumbnails work as before the PNG round; still, at this
/// round's widths (`thumb_width::seat_width`, `visible_lane::route`): the seats are the shipped `cores / 4` (2 to 4)
/// while moving and the speed setting's width at rest; an on-screen JPEG keeps the lane it had (if it has room), every
/// other on-screen picture runs on the ordinary worker while moving and goes to the lane at rest; the whole folder's
/// jobs are never held (the ordinary worker runs them, as before).
///
/// FALSIFIERS: make `seat_width` ignore `moving` and this row reddens at "moving: the shipped width"; route an
/// on-screen PNG to the lane while moving and it reddens at "moving: a PNG on the ordinary worker"; route an on-screen
/// JPEG to the worker while moving and it reddens at "moving: a JPEG keeps today's lane".
#[test]
fn while_the_person_moves_the_thumbnails_work_as_before_and_at_the_width_when_still() {
    use crate::support::{MODE_BALANCED, MODE_PERFORMANCE};
    use crate::thumb_width::{seat_width, shipped};
    use crate::visible_lane::{route, Route};
    assert_eq!(seat_width(true, MODE_BALANCED, 20), 4, "moving: the shipped width");
    assert_eq!(seat_width(true, MODE_PERFORMANCE, 8), 2, "moving: the shipped width on 8 cores");
    assert_eq!(seat_width(false, MODE_BALANCED, 20), 19, "still: the speed setting's width");
    assert_eq!((shipped(4), shipped(20), shipped(64)), (2, 4, 4), "the shipped width: cores / 4, 2 to 4");
    let (png, jpeg) = (shot(SrcKind::Png, true, "p.png"), shot(SrcKind::Jpeg, true, "p.jpg"));
    assert_eq!(route(true, true, &png), Route::Worker, "moving: a PNG on the ordinary worker");
    assert_eq!(route(true, true, &jpeg), Route::LaneIfRoom, "moving: a JPEG keeps today's lane");
    assert_eq!(route(false, true, &png), Route::Lane, "still: every finished picture to the lane");
    assert_eq!(route(false, true, &jpeg), Route::Lane, "still: a JPEG to the lane");
    assert_eq!((route(true, false, &png), route(false, false, &png)), (Route::Worker, Route::Worker),
        "work ahead is never held: the ordinary worker runs it in both states");
}

static SWITCH_R3: crate::thumb_width::Switch = crate::thumb_width::Switch::new();
fn width_r3() -> usize {
    if SWITCH_R3.get() { 1 } else { 2 }
}

/// A change between moving and still wakes the workers waiting for a seat (`thumb_width::Switch::set`, as
/// `set_moving` calls it): moving, one seat of one is held and a second worker waits; still, the width is two and the
/// waiter sits at once, with no seat given back.
///
/// FALSIFIER: drop `seats.changed()` from `Switch::set` and this row reddens at "still: the waiting worker sits at once".
#[test]
fn a_change_between_moving_and_still_wakes_the_waiting_workers() {
    let seats: &'static crate::thumb_width::Seats = Box::leak(Box::new(crate::thumb_width::Seats::new(width_r3)));
    SWITCH_R3.set(true, seats);
    let held = seats.sit();
    let (sat_tx, sat_rx) = mpsc::channel::<()>();
    let waiter = std::thread::spawn(move || {
        let _seat = seats.sit();
        sat_tx.send(()).unwrap();
    });
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(seats.taken(), 1, "moving: one seat");
    SWITCH_R3.set(false, seats);
    assert!(sat_rx.recv_timeout(Duration::from_secs(2)).is_ok(), "still: the waiting worker sits at once");
    drop(held);
    waiter.join().unwrap();
}

static SWITCH_R1: crate::thumb_width::Switch = crate::thumb_width::Switch::new();
fn width_r1() -> usize {
    if SWITCH_R1.get() { 1 } else { 3 }
}

/// The person starts moving while tiles wait at the full on-screen lane and workers are seated at the rest width
/// (`visible_lane::place`, `Lane::wake`, `thumb_width::Seats::try_work_for`): the waiting tile is handed back to its worker
/// at once and nothing new starts on the lane; of the three workers seated at rest with a job taken, only the moving
/// width (one) starts its job, the others wait for it to end.
///
/// FALSIFIERS: drop the give-up check of `Lane::spawn_within` and this row reddens at "moving: handed back"; make
/// `Seats::try_work_for` never refuse and it reddens at "moving: no more started than the moving width".
#[test]
fn when_the_person_starts_moving_no_tile_starts_beyond_the_moving_width() {
    use crate::visible_lane::{place, Lane, Route};
    let seats: &'static crate::thumb_width::Seats = Box::leak(Box::new(crate::thumb_width::Seats::new(width_r1)));
    let lane = Arc::new(Lane::start(4, "moving-row").unwrap());
    SWITCH_R1.on_change(lane.wake());
    let gate = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let hold = |gate: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>| move || {
        let (m, c) = &*gate;
        let mut open = m.lock().unwrap();
        while !*open { open = c.wait(open).unwrap(); }
    };
    // At rest the lane is full (two of two) and a PNG tile waits at its gate.
    for _ in 0..2 {
        assert!(lane.spawn_within(|| 2, || false, hold(gate.clone())).is_ok(), "at rest: queued");
    }
    let (back_tx, back_rx) = mpsc::channel::<bool>();
    let waiting = {
        let lane = lane.clone();
        std::thread::spawn(move || {
            let png = |moving: bool| if moving { Route::Worker } else { Route::Lane };
            let back = place(&lane, || SWITCH_R1.get(), png, || 2, 1, || {});
            back_tx.send(back.is_some()).unwrap();
        })
    };
    // Three workers seated at the rest width, each with a job taken.
    let seated: Vec<_> = (0..3).map(|_| seats.sit()).collect();
    std::thread::sleep(Duration::from_millis(50));
    assert!(back_rx.try_recv().is_err(), "at rest: the tile waits for a slot");

    SWITCH_R1.set(true, seats);
    assert_eq!(back_rx.recv_timeout(Duration::from_secs(2)), Ok(true), "moving: handed back");
    assert_eq!(lane.busy(), 2, "moving: nothing new on the lane");
    waiting.join().unwrap();

    let started = Arc::new(AtomicUsize::new(0));
    let release = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let workers: Vec<_> = seated.into_iter().map(|seat| {
        let (started, release) = (started.clone(), release.clone());
        std::thread::spawn(move || {
            let _work = seats.work();
            started.fetch_add(1, Ordering::SeqCst);
            hold(release)();
            drop(seat);
        })
    }).collect();
    // One has started (waited for, never timed: a busy machine may run none of the three within a fixed pause); the
    // pause after it gives a second one the time to start, if the width let it.
    until("one started", || started.load(Ordering::SeqCst) >= 1);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(started.load(Ordering::SeqCst), 1, "moving: no more started than the moving width");
    assert_eq!(seats.working(), 1, "moving: one job running");
    *release.0.lock().unwrap() = true;
    release.1.notify_all();
    for w in workers { w.join().unwrap(); }
    assert_eq!(started.load(Ordering::SeqCst), 3, "the others start in turn");
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
    until("the lane emptied", || lane.busy() == 0);
}

static SWITCH_N1: crate::thumb_width::Switch = crate::thumb_width::Switch::new();
fn width_n1() -> usize {
    if SWITCH_N1.get() { 2 } else { 5 }
}

/// Idle workers blocked on an empty queue hold their seats, and the person starts moving: the jobs taken while moving
/// still start at once, up to the moving width (two), without waiting for the gesture to end (`Seats::try_work_for` counts
/// running jobs, not seats; the re-check's N1).
///
/// FALSIFIER: make `Seats::try_work_for` refuse while the SEATS taken reach the width (`c.taken >= ...`) and this row reddens at
/// "moving: two start while idle workers hold seats".
#[test]
fn idle_workers_holding_seats_never_keep_a_job_from_starting_while_moving() {
    let seats: &'static crate::thumb_width::Seats = Box::leak(Box::new(crate::thumb_width::Seats::new(width_n1)));
    // At rest, five workers sit and wait on an empty queue; two more seats are held by the workers that take jobs.
    let idle: Vec<_> = (0..5).map(|_| seats.sit()).collect();
    SWITCH_N1.set(true, seats);
    let started = Arc::new(AtomicUsize::new(0));
    let release = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let jobs: Vec<_> = (0..3).map(|_| {
        let (started, release) = (started.clone(), release.clone());
        std::thread::spawn(move || {
            let _work = seats.work();
            started.fetch_add(1, Ordering::SeqCst);
            let (m, c) = &*release;
            let mut open = m.lock().unwrap();
            while !*open { open = c.wait(open).unwrap(); }
        })
    }).collect();
    until("moving: two start while idle workers hold seats", || started.load(Ordering::SeqCst) == 2);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(started.load(Ordering::SeqCst), 2, "moving: never more than the moving width");
    *release.0.lock().unwrap() = true;
    release.1.notify_all();
    for j in jobs { j.join().unwrap(); }
    assert_eq!(started.load(Ordering::SeqCst), 3, "the third starts when one ends");
    drop(idle);
}

/// The lane as it was before the PNG round (`Lane::try_spawn_within`): a job goes in while the lane has room, and is
/// handed back when it is full.
///
/// FALSIFIER: make `try_spawn_within` queue whatever the count and this row reddens at "full: handed back".
#[test]
fn today_s_lane_hands_a_job_back_when_it_is_full() {
    let lane = crate::visible_lane::Lane::start(2, "test-lane").unwrap();
    let gate = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let hold = |gate: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>| move || {
        let (m, c) = &*gate;
        let mut open = m.lock().unwrap();
        while !*open { open = c.wait(open).unwrap(); }
    };
    assert!(lane.try_spawn_within(1, hold(gate.clone())).is_ok(), "room: queued");
    assert!(lane.try_spawn_within(1, hold(gate.clone())).is_err(), "full: handed back");
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
    until("the lane emptied", || lane.busy() == 0);
    assert!(lane.try_spawn_within(1, || {}).is_ok(), "room again: queued");
}

/// The tick's test for a still photo view (`folder_grid::photo_view_settled`, `thumb_width::GestureClock`): a gesture,
/// a scrub or a filmstrip drag is movement; an app start or a folder opening is not (the clock is empty until the
/// first gesture).
///
/// FALSIFIER: make `GestureClock::since` answer zero before the first gesture (as a clock seeded at the start would)
/// and this row reddens at "a folder opening is not movement".
#[test]
fn the_photo_view_is_not_still_while_the_grid_scrolls() {
    let ms = Duration::from_millis;
    let settled = crate::folder_grid::photo_view_settled;
    let clock = crate::thumb_width::GestureClock::new();
    let start = Instant::now();
    assert!(settled(false, false, clock.since(start)), "a folder opening is not movement");
    clock.stamp(start);
    assert!(!settled(false, false, clock.since(start + ms(100))), "a grid scroll 100 ms ago");
    assert!(settled(false, false, clock.since(start + ms(crate::IDLE_DEEPEN_MS))), "still again after 700 ms");
    assert!(!settled(true, false, ms(5000)), "a key scrub");
    assert!(!settled(false, true, ms(5000)), "a filmstrip drag");
}

/// Generated IHDRs only. No full-size pixel allocation is needed to decide whether two
/// thumbnails fit beside one another.
#[test]
fn large_png_headers_charge_the_decoded_buffers_against_available_memory() {
    let dir = std::env::temp_dir().join(format!("falcon-png-room-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut charges = Vec::new();
    for (name, color) in [("rgb", png::ColorType::Rgb), ("rgba", png::ColorType::Rgba)] {
        let path = dir.join(format!("{name}.png"));
        let mut data = Vec::new();
        let mut encoder = png::Encoder::new(&mut data, 12000, 8000);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Sixteen);
        drop(encoder.write_header().unwrap());
        // The header reader stops at IDAT. Its contents are never inflated.
        let end = data.len() - 12;
        data.splice(end..end, [0, 0, 0, 0, b'I', b'D', b'A', b'T', 0x35, 0xaf, 6, 0x1e]);
        std::fs::write(&path, data).unwrap();
        charges.push(falcon_decode::png_thumbnail_buffer_bytes(&path));
    }
    assert_eq!(charges, [Some(288_000_000), Some(672_000_000)]);
    // 4 GB available on a 64 GB machine gives 500 MB. Test the actual admission door.
    let budget = PixelBudget {
        available: || Some(4_000_000_000),
        ..PixelBudget::new(cap_for_ram(64_000_000_000))
    };
    let rgb = shot(SrcKind::Png, true, dir.join("rgb.png").to_str().unwrap());
    let held = budget.admit_photo(&rgb, Visibility::Fixed(false), None);
    std::thread::scope(|scope| {
        let next = scope.spawn(|| budget.admit_photo(&rgb, Visibility::Fixed(true), None));
        until("the second 288 MB decode waits behind the first", || budget.waiting() == 1);
        drop(held);
        drop(next.join().unwrap());
    });
    std::fs::remove_dir_all(dir).unwrap();
}

/// A speculative job that has left the queue can still become the first to acquire the
/// ordinary decode slot. The one-slot width represents the measured clamp during movement.
#[test]
fn a_running_png_promotion_gets_the_next_decode_slot() {
    use crate::fixed_thumb_queue::FixedQueue;
    use crate::support::ThumbReq;
    let budget = PixelBudget::new(100);
    let seats = crate::thumb_width::Seats::new(|| 1);
    let occupied = seats.work();
    let (send, requests) = mpsc::channel();
    let queue = FixedQueue::start(requests);
    let worker = crate::prep_priority::PREP.worker(1);
    let (events, admitted) = mpsc::channel();
    std::thread::scope(|scope| {
        let mut workers = Vec::new();
        for idx in 0..2 {
            send.send(ThumbReq::speculative(idx, 4, 0)).unwrap();
            let (req, visibility, _tile) = queue.take(Some(&worker), 4).unwrap();
            let (budget, seats, events) = (&budget, &seats, events.clone());
            workers.push(scope.spawn(move || {
                let _permit = budget.reserve(40, true, visibility, Some(seats));
                events.send(req.idx).unwrap();
            }));
            until("each PNG waits for the occupied slot", || budget.waiting() == idx + 1);
        }
        send.send(ThumbReq::promote(1, 4, 0)).unwrap();
        until("the second running job is visible", || budget.lock().waiting.iter().any(|w| w.visibility.visible()));
        assert_eq!(budget.in_flight(), (0, 0), "jobs waiting for a CPU slot hold no memory");
        drop(occupied);
        assert_eq!(admitted.recv_timeout(Duration::from_secs(3)).unwrap(), 1);
        assert_eq!(admitted.recv_timeout(Duration::from_secs(3)).unwrap(), 0);
        for worker in workers { worker.join().unwrap(); }
    });
}

//! PNG rows exercise the same worker threads and result channel as the photo view.
use super::*;

pub(crate) fn context(shots: Vec<falcon_decode::Shot>) -> (ThumbWorkerCtx, Receiver<tick::ThumbDrop>) {
    let (thumb_res_tx, results) = channel();
    let film = film::Film::new();
    (ThumbWorkerCtx {
        shots: Arc::new(Mutex::new(identity::LiveList::unlanded(shots))),
        generation: Arc::new(AtomicU64::new(0)),
        sources: film.sources.clone(),
        thumb_res_tx,
        output_gamut: Arc::new(AtomicU32::new(0)),
        thumb_failed: film.failed.clone(),
        frost_map: film.frost.clone(),
        auto_orient: Arc::new(AtomicBool::new(true)),
        orient_cache: Arc::new(Mutex::new(support::OrientCache::new())),
        cloud_skipped: film.cloud_skipped.clone(),
    }, results)
}

fn generated_folder(label: &str, count: usize) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("falcon-png-{label}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..count {
        let file = std::fs::File::create(dir.join(format!("{i}.png"))).unwrap();
        let mut enc = png::Encoder::new(file, 2, 2);
        enc.set_color(png::ColorType::Rgb);
        enc.write_header().unwrap().write_image_data(&[123; 12]).unwrap();
    }
    dir
}

#[test]
fn a_promoted_png_reaches_the_visible_lane_while_all_background_workers_are_busy() {
    static TWO: thumb_width::Seats = thumb_width::Seats::new(|| 2);
    let folder = generated_folder("overtake", 3);
    let (ctx, results) = context(falcon_decode::scan_folder(&folder).unwrap());
    let (send, jobs) = channel();
    let budget = Arc::new(thumb_budget::PixelBudget::new(1));
    let held = budget.admit(1, true);
    spawn_fixed_thumb_pool_with(jobs,
        &ctx, budget.clone(), 2, &TWO);
    let wait_for = |n| {
        let start = Instant::now();
        while budget.waiting() < n && start.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(1));
        }
        budget.waiting()
    };
    for idx in 0..2 { send.send(support::ThumbReq::speculative(idx, 0, 0)).unwrap(); }
    assert_eq!(wait_for(2), 2, "the background workers reached the memory guard");
    send.send(support::ThumbReq::speculative(2, 0, 0)).unwrap();
    send.send(support::ThumbReq::promote(2, 0, 0)).unwrap();
    let waiting = wait_for(3);
    drop(held);
    drop(send);
    let mut completed = Vec::new();
    for _ in 0..3 {
        let reply = results.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(reply.3 > 0);
        completed.push(reply.0);
    }
    completed.sort_unstable();
    assert_eq!(completed, [0, 1, 2]);
    std::fs::remove_dir_all(folder).unwrap();
    assert_eq!(waiting, 3, "the promoted tile reaches admission before either background worker finishes");
}

#[test]
fn hands_clock_folder_open_fills_the_first_screen_with_ahead_decodes_held() {
    const CHILD: &str = "FALCON_TEST_HANDS_FIRST_SCREEN";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .env(CHILD, "1").env("FALCON_HANDS_CLOCK", "1").env("FALCON_MEASURE45_EIGHT_THREADS", "1")
            .output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
        return;
    }

    // Eight cores at Balanced has seven visible seats. With the Folders panel press still
    // active, all seven first-screen pictures must reach admission beside the two ahead jobs.
    let folder = generated_folder("hands-first-screen", 10);
    let (ctx, results) = context(falcon_decode::scan_folder(&folder).unwrap());
    let (send, jobs) = channel();
    let budget = Arc::new(thumb_budget::PixelBudget::new(1));
    let held = budget.admit(1, true);
    crate::hands_clock::hold_folder_press_for_test();
    assert!(crate::hands_clock::now().active());
    spawn_fixed_thumb_pool_with(jobs, &ctx, budget.clone(), 8, &thumb_width::SEATS);
    for idx in 0..3 { send.send(support::ThumbReq::speculative(idx, 0, 0)).unwrap(); }
    for idx in 3..10 { send.send(support::ThumbReq::explicit(idx, 0, 0)).unwrap(); }
    let deadline = Instant::now() + Duration::from_secs(5);
    while budget.waiting() < 9 && Instant::now() < deadline {
        std::thread::yield_now();
    }
    let waiting = budget.waiting();
    drop(held);
    drop(send);
    for _ in 0..10 { assert!(results.recv_timeout(Duration::from_secs(5)).unwrap().3 > 0); }
    std::fs::remove_dir_all(folder).unwrap();
    assert_eq!(waiting, 9, "seven visible plus two ahead reached decode admission");
}

#[test]
#[ignore = "headless whole-folder timing; set FALCON_GENERATED_PNG_FOLDER to generated files"]
fn generated_png_folder_time() {
    let dir = std::env::var_os("FALCON_GENERATED_PNG_FOLDER").unwrap();
    let shots = falcon_decode::scan_folder(std::path::Path::new(&dir)).unwrap();
    let count = shots.len();
    assert!(count >= 200 && shots.iter().all(|s| s.kind == falcon_decode::SrcKind::Png));
    let (ctx, results) = context(shots);
    let (send, jobs) = channel();
    prep_priority::PREP.configure(cfg!(windows));
    spawn_fixed_thumb_pool(jobs, &ctx);
    let width = thumb_width::live();
    let start = Instant::now();
    for idx in 0..width { send.send(support::ThumbReq::speculative(idx, 0, 0)).unwrap(); }
    for i in 0..count {
        let reply = results.recv_timeout(Duration::from_secs(60)).unwrap();
        assert!(reply.3 > 0 && reply.4 > 0);
        let next = i + width;
        if next < count { send.send(support::ThumbReq::speculative(next, 0, 0)).unwrap(); }
    }
    eprintln!("PNG folder: {count} thumbnails, {width} workers, {:.3} seconds", start.elapsed().as_secs_f64());
}

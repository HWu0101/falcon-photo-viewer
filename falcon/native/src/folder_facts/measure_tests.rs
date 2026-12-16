//! THE MEASURING ROWS OF THE FOLDER LISTS' BACKGROUND WORK (the lag round, 1 December 2026). Each is ignored and run by
//! name, alone (`--ignored --nocapture --test-threads=1`), with `FALCON_LAG5_TREE` (where the tree is made, once) and
//! the approved test set's variable (`FALCON_PHOTO_TEST_DIR_WINDOWS`); without them a row does nothing. They print
//! lines that start `LAG5-`; no line holds a file's or a folder's real name.
//!
//! - THE TREE (made once): twelve of the test set's RAW and JPEG pairs copied under neutral names (`seed`), and hard
//!   links to those copies: three year folders of 82, 150 and 1000 empty event folders (`names`); a year of 150 event
//!   folders of two pairs each (`rows`); one event of 1500 pairs (`big`).
//! - THE SERVICE is the app's own (`FolderFacts::new`): the process's seats, foreground flag and pixel budget.
//! - THE LOADS are the app's own code: the photo view's thumbnail pool (`spawn_fixed_thumb_pool`) preparing the big
//!   event, and a drive scheduler reading head facts (the Library's date read) at the class the Library asks them.
//! - THE MENU is the title bar's folder menu as `row_menu.rs` asks: beside the open folder, one cover a folder, the
//!   rows nearest the open folder first, drained once a 16 ms tick.
use super::*;
use crate::read_scheduler::{DriveScheduler, ForegroundRead, ReadClass, ReadScheduler};
use std::{
    fs,
    path::Path,
    sync::atomic::AtomicUsize,
    time::{Duration, Instant},
};

fn var(key: &str) -> Option<PathBuf> {
    std::env::var_os(key).map(PathBuf::from)
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

/// The test set's RAW and JPEG pairs (a `.CR3` and a `.JPG` of one stem), in name order.
fn pairs(photos: &Path) -> Vec<(PathBuf, PathBuf)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(photos).unwrap().flatten() {
        let raw = entry.path();
        if raw.extension().is_some_and(|e| e.eq_ignore_ascii_case("cr3")) {
            let jpg = ["JPG", "jpg"].iter().map(|e| raw.with_extension(e)).find(|p| p.is_file());
            if let Some(jpg) = jpg {
                found.push((raw, jpg));
            }
        }
    }
    found.sort();
    found
}

struct Tree {
    root: PathBuf,
}

impl Tree {
    fn year(&self, children: usize) -> PathBuf {
        self.root.join("names").join(format!("Year {children}"))
    }

    fn rows(&self) -> PathBuf {
        self.root.join("rows").join("Year")
    }

    fn big(&self) -> PathBuf {
        self.root.join("big").join("Event")
    }

    /// Made once, kept between runs (`made.txt`).
    fn make() -> Option<Self> {
        let (root, photos) = (var("FALCON_LAG5_TREE")?, var("FALCON_PHOTO_TEST_DIR_WINDOWS")?);
        let tree = Self { root };
        if tree.root.join("made.txt").exists() {
            return Some(tree);
        }
        let seed = tree.root.join("seed");
        fs::create_dir_all(&seed).unwrap();
        let real = pairs(&photos);
        assert!(real.len() >= 12, "the test set's pairs");
        let mut seeds = Vec::new();
        for (i, (raw, jpg)) in real.iter().take(12).enumerate() {
            let to = (seed.join(format!("s{i:02}.cr3")), seed.join(format!("s{i:02}.jpg")));
            fs::copy(raw, &to.0).unwrap();
            fs::copy(jpg, &to.1).unwrap();
            seeds.push(to);
        }
        let link = |dir: &Path, name: &str, k: usize| {
            let (raw, jpg) = &seeds[k % seeds.len()];
            fs::hard_link(raw, dir.join(format!("{name}.cr3"))).unwrap();
            fs::hard_link(jpg, dir.join(format!("{name}.jpg"))).unwrap();
        };
        for children in [82, 150, 1000] {
            let year = tree.year(children);
            for i in 0..children {
                fs::create_dir_all(year.join(format!("Event {i:04}"))).unwrap();
            }
            fs::create_dir_all(year.join("Event 0003").join("Picks")).unwrap();
            fs::write(year.join("Event 0007").join(crate::support::EXPORT_MANIFEST_FILE), []).unwrap();
        }
        for i in 0..150 {
            let event = tree.rows().join(format!("Event {i:03}"));
            fs::create_dir_all(&event).unwrap();
            link(&event, "a0000", i * 5 + 1);
            link(&event, "a0001", i * 7 + 2);
        }
        fs::create_dir_all(tree.big()).unwrap();
        for i in 0..1500 {
            link(&tree.big(), &format!("b{i:05}"), i);
        }
        fs::write(tree.root.join("made.txt"), "the lag round's measuring tree\n").unwrap();
        // A folder's answers are kept only once its own stamp is two seconds old.
        std::thread::sleep(Duration::from_millis(2500));
        Some(tree)
    }
}

fn app_service() -> FolderFacts {
    FolderFacts::new(Default::default(), Arc::new(AtomicBool::new(true)))
}

/// The memory this process has committed, in bytes (0 where it cannot be read).
fn committed() -> usize {
    #[cfg(windows)]
    {
        use windows::Win32::System::{
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::GetCurrentProcess,
        };
        let mut counters = PROCESS_MEMORY_COUNTERS::default();
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        // SAFETY: the structure is this call's own and `size` is its size.
        if unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) }.is_ok() {
            return counters.PagefileUsage;
        }
    }
    0
}

/// SECTION 4: what the store of facts holds for 2000 folders (their names, counts and marks; no picture).
#[test]
#[ignore = "a measurement; run by name with FALCON_LAG5_TREE and the test set's variable"]
fn measure_the_store() {
    const FOLDERS: usize = 2000;
    let Some(tree) = Tree::make() else { return };
    let year = tree.root.join("store").join("Year");
    if !year.join("made.txt").exists() {
        let _ = fs::remove_dir_all(&year);
        // A file has at most 1023 links: the 8000 are spread over the twelve seeds.
        let seed = |k: usize| tree.root.join("seed").join(format!("s{:02}", k % 12));
        for i in 0..FOLDERS {
            let event = year.join(format!("Event {i:04}"));
            fs::create_dir_all(&event).unwrap();
            for (k, name) in ["a0000", "a0001"].into_iter().enumerate() {
                fs::hard_link(seed(i * 2 + k).with_extension("cr3"), event.join(format!("{name}.cr3"))).unwrap();
                fs::hard_link(seed(i * 2 + k).with_extension("jpg"), event.join(format!("{name}.jpg"))).unwrap();
            }
        }
        fs::write(year.join("made.txt"), "").unwrap();
    }
    let service = app_service();
    for run in 0..2 {
        let before = committed();
        let mut ticket = service.request(Request::new(Purpose::Inside, year.clone()));
        let mut counted = 0;
        let until = Instant::now() + Duration::from_secs(300);
        while ticket.pending() {
            counted += ticket.drain().iter().filter(|a| matches!(a.fact, Fact::Counts { .. })).count();
            assert!(Instant::now() < until, "the 2000 folders' counts");
            std::thread::sleep(Duration::from_millis(4));
        }
        let grew = committed().saturating_sub(before);
        println!(
            "LAG5-STORE run {run}: {counted} folders of two pairs counted; the process holds {:.2} MiB more ({} bytes a folder); {} listings so far",
            grew as f64 / 1048576.0, grew / FOLDERS, service.stats.listings(),
        );
    }
}

/// One names answer for the folders beside `open`: the time until it arrived and what it cost.
fn names_once(service: &FolderFacts, open: &Path) -> (f64, stats::NamesCost, usize) {
    let t = Instant::now();
    let ticket = service.names_only(Request::new(Purpose::Beside, open.to_owned()));
    let rows = loop {
        match ticket.inbox.recv_timeout(Duration::from_secs(120)).expect("the names") {
            Message::Names(rows, ..) => break rows,
            Message::NamesFailed(_) => panic!("the generated parent could not be read"),
            _ => {}
        }
    };
    let took = ms(t);
    // The worker notes the cost right after it sends the answer.
    std::thread::sleep(Duration::from_millis(20));
    (took, service.stats.last_names(), rows.len())
}

/// REPORT 4: what the names of 82, 150 and 1000 folders cost, the first and the second time, and with another
/// surface's request for the same parent ahead.
#[test]
#[ignore = "a measurement; run by name with FALCON_LAG5_TREE and the test set's variable"]
fn measure_names() {
    let Some(tree) = Tree::make() else { return };
    for children in [82, 150, 1000] {
        let open = tree.year(children).join("Event 0005");
        for run in 0..2 {
            let service = app_service();
            let (first_ms, first, named) = names_once(&service, &open);
            let (second_ms, second, _) = names_once(&service, &open);
            println!(
                "LAG5-NAMES {children} folders, run {run}: first opening {first_ms:.1} ms ({:.1} ms on the worker, {} disk questions, {named} named); second opening {second_ms:.1} ms ({:.1} ms, {} disk questions)",
                first.ms, first.calls, second.ms, second.calls,
            );
            // The Folders panel's request for the same parent is ahead of the menu's.
            let service = app_service();
            let before = service.stats.fs_calls();
            let t = Instant::now();
            let panel = service.names_only(Request::new(Purpose::Beside, open.clone()));
            let menu = service.names_only(Request::new(Purpose::Beside, open.clone()));
            let wait = |ticket: &Ticket| loop {
                if let Message::Names(..) = ticket.inbox.recv_timeout(Duration::from_secs(120)).expect("the names") {
                    break ms(t);
                }
            };
            let (panel_ms, menu_ms) = (wait(&panel), wait(&menu));
            std::thread::sleep(Duration::from_millis(20));
            println!(
                "LAG5-NAMES {children} folders, run {run}: with the panel's request ahead, the panel's names after {panel_ms:.1} ms, the menu's after {menu_ms:.1} ms; {} disk questions and {} enumerations for both",
                service.stats.fs_calls() - before,
                service.stats.listings(),
            );
        }
    }
}

/// What one filling of the menu took, from the moment its names arrived.
#[derive(Debug, Default, Clone, Copy)]
struct Fill {
    names_ms: f64,
    first_count_ms: f64,
    first_picture_ms: f64,
    /// Every row on screen has its count and its picture.
    on_screen_ms: f64,
    /// The rows on screen that were complete when the time ran out (all of them otherwise).
    complete: usize,
    listing_wait: stats::WaitSummary,
    cover_wait: stats::WaitSummary,
}

const ON_SCREEN: usize = 12;

/// The rows the menu's view shows around the open folder's row, and every row nearest that row first.
fn menu_view(rows: &[Folder], open: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let at = rows.iter().position(|r| r.path == open).unwrap_or(0);
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by_key(|&i| (i.abs_diff(at), i));
    let first = at.saturating_sub(ON_SCREEN / 2 - 1).min(rows.len().saturating_sub(ON_SCREEN));
    let on_screen = rows[first..(first + ON_SCREEN).min(rows.len())].iter().map(|r| r.path.clone()).collect();
    (on_screen, order.into_iter().map(|i| rows[i].path.clone()).collect())
}

/// Tells the service the menu's view, as `row_menu.rs` does once the names are known.
fn aim(ticket: &mut Ticket, on_screen: &[PathBuf], nearest_first: &[PathBuf]) {
    ticket.view(on_screen, nearest_first);
}

/// Opens the menu beside `open` and drains it once a tick until its rows on screen are complete or `limit` passed.
fn menu_fill(service: &FolderFacts, open: &Path, limit: Duration) -> Fill {
    for stage in [stats::Stage::Listing, stats::Stage::Cover] {
        service.stats.take_waits(stage, true);
        service.stats.take_waits(stage, false);
    }
    let t0 = Instant::now();
    let mut ticket = service.request(Request { covers: 1, ..Request::new(Purpose::Beside, open.to_owned()) });
    let mut fill = Fill::default();
    let mut named = None;
    let mut on_screen: Vec<PathBuf> = Vec::new();
    let (mut counted, mut pictured) = (HashSet::new(), HashSet::new());
    loop {
        for answer in ticket.drain() {
            match answer.fact {
                Fact::Names(rows) => {
                    fill.names_ms = ms(t0);
                    named = Some(Instant::now());
                    let (view, order) = menu_view(&rows, open);
                    aim(&mut ticket, &view, &order);
                    on_screen = view;
                }
                Fact::Counts { folder, .. } if on_screen.contains(&folder) => {
                    if counted.is_empty() {
                        fill.first_count_ms = ms(named.unwrap());
                    }
                    counted.insert(folder);
                }
                Fact::Cover { folder, slot: 0, .. } if on_screen.contains(&folder) => {
                    if pictured.is_empty() {
                        fill.first_picture_ms = ms(named.unwrap());
                    }
                    pictured.insert(folder);
                }
                _ => {}
            }
        }
        fill.complete = on_screen.iter().filter(|p| counted.contains(*p) && pictured.contains(*p)).count();
        if let Some(named) = named.filter(|_| fill.complete == on_screen.len()) {
            fill.on_screen_ms = ms(named);
            break;
        }
        if t0.elapsed() > limit {
            fill.on_screen_ms = f64::INFINITY;
            break;
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    // Before the service knew which rows are on screen, every wait was counted with "the rest".
    let both = |stage| {
        let (a, b) = (service.stats.take_waits(stage, true), service.stats.take_waits(stage, false));
        if a.n != 0 { a } else { b }
    };
    fill.listing_wait = both(stats::Stage::Listing);
    fill.cover_wait = both(stats::Stage::Cover);
    fill
}

fn say_fill(what: &str, fill: &Fill) {
    println!(
        "LAG5-ROWS {what}: names after {:.0} ms; then first count {:.0} ms, first picture {:.0} ms, all {ON_SCREEN} rows on screen complete {:.0} ms ({} of {ON_SCREEN} complete); wait asked to started: counts {} jobs p95 {} ms longest {:.0} ms, pictures {} jobs p95 {} ms longest {:.0} ms",
        fill.names_ms, fill.first_count_ms, fill.first_picture_ms, fill.on_screen_ms, fill.complete,
        fill.listing_wait.n, fill.listing_wait.p95_ms, fill.listing_wait.max_ms,
        fill.cover_wait.n, fill.cover_wait.p95_ms, fill.cover_wait.max_ms,
    );
}

/// The photo view's thumbnail pool over the big event's photos (the app's own pool and context).
struct Pool {
    send: Option<std::sync::mpsc::Sender<crate::support::ThumbReq>>,
    results: std::sync::Mutex<Receiver<crate::tick::ThumbDrop>>,
    count: usize,
}

impl Pool {
    fn start(folder: &Path) -> Self {
        let shots = falcon_decode::scan_folder(folder).unwrap();
        let count = shots.len();
        let (thumb_res_tx, results) = mpsc::channel();
        let film = crate::film::Film::new();
        let ctx = crate::ThumbWorkerCtx {
            shots: Arc::new(std::sync::Mutex::new(crate::identity::LiveList::unlanded(shots))),
            generation: Arc::new(AtomicU64::new(0)),
            sources: film.sources.clone(),
            thumb_res_tx,
            output_gamut: Arc::new(AtomicU32::new(0)),
            thumb_failed: film.failed.clone(),
            frost_map: film.frost.clone(),
            auto_orient: Arc::new(AtomicBool::new(true)),
            orient_cache: Arc::new(std::sync::Mutex::new(crate::support::OrientCache::new())),
            cloud_skipped: film.cloud_skipped.clone(),
        };
        let (send, jobs) = mpsc::channel();
        crate::prep_priority::PREP.configure(cfg!(windows));
        crate::spawn_fixed_thumb_pool(jobs, &ctx);
        Self { send: Some(send), results: std::sync::Mutex::new(results), count }
    }

    /// The whole-folder pass over the photos `from..to` (ones no earlier pass has read), a width's worth asked at a
    /// time as the tick's share does; `done` counts the thumbnails made. Returns its seconds.
    fn whole_folder(&self, from: usize, to: usize, done: &AtomicUsize) -> f64 {
        let send = self.send.as_ref().unwrap();
        let to = to.min(self.count);
        let width = crate::thumb_width::live();
        let start = Instant::now();
        for idx in from..(from + width).min(to) {
            send.send(crate::support::ThumbReq::speculative(idx, 0, 0)).unwrap();
        }
        for i in 0..to - from {
            self.results.lock().unwrap().recv_timeout(Duration::from_secs(120)).expect("a thumbnail of the pass");
            done.fetch_add(1, Ordering::Relaxed);
            let next = from + i + width;
            if next < to {
                send.send(crate::support::ThumbReq::speculative(next, 0, 0)).unwrap();
            }
        }
        start.elapsed().as_secs_f64()
    }

    /// `n` thumbnails asked as tiles on screen, from photo `from`; the ms until all have arrived.
    fn on_screen(&self, from: usize, n: usize) -> f64 {
        let send = self.send.as_ref().unwrap();
        let t = Instant::now();
        for idx in from..from + n {
            send.send(crate::support::ThumbReq::explicit(idx, 0, 0)).unwrap();
        }
        for _ in 0..n {
            self.results.lock().unwrap().recv_timeout(Duration::from_secs(120)).expect("an on-screen thumbnail");
        }
        ms(t)
    }
}

/// Menu fillings one after another on fresh services (nothing kept) until `stop`: folder rows always being served.
fn fills_until(open: PathBuf, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<usize> {
    std::thread::spawn(move || {
        let mut fills = 0;
        while !stop.load(Ordering::Acquire) {
            let service = app_service();
            menu_fill(&service, &open, Duration::from_secs(2));
            fills += 1;
        }
        fills
    })
}

/// Runs `work` alone, then with menus filling beside it; both ms.
fn both_ways(open: &Path, mut work: impl FnMut() -> f64) -> (f64, f64) {
    let alone = work();
    let stop = Arc::new(AtomicBool::new(false));
    let fills = fills_until(open.to_owned(), stop.clone());
    std::thread::sleep(Duration::from_millis(150));
    let beside = work();
    stop.store(true, Ordering::Release);
    fills.join().unwrap();
    (alone, beside)
}

/// The Library's date read of `files` on one drive scheduler, at most 1024 queued at a time, at the class the Library
/// reads the dates of a folder in view; `done` counts the reads. `disk_wait` models a drive that has not read the
/// files before: each read waits that long for it (the test set is on an internal SSD and is read from memory after
/// the first pass, when a read is all processor). Returns its seconds.
fn dates_pass(files: &[PathBuf], done: &AtomicUsize, disk_wait: Duration) -> f64 {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let width = crate::read_scheduler::cpu_width(crate::support::MODE_BALANCED, cores);
    let drive = DriveScheduler::new(crate::support::volume::VolumeKind::InternalSsd, width, cores);
    let (sent, answers) = mpsc::channel();
    let reads: ReadScheduler<PathBuf, bool> = ReadScheduler::on(
        drive,
        move |path: &PathBuf| {
            if !disk_wait.is_zero() {
                std::thread::sleep(disk_wait);
            }
            let Ok(mut file) = fs::File::open(path) else { return false };
            let len = file.metadata().map_or(0, |m| m.len());
            let _facts = falcon_decode::head::read_head_facts(&mut file, len);
            true
        },
        falcon_decode::file_is_cloud_placeholder,
        sent,
    );
    let start = Instant::now();
    let mut next = 0;
    let mut finished = 0;
    while finished < files.len() {
        while next < files.len() && reads.queued() < 1024 {
            reads.submit(files[next].clone(), ReadClass::Date, 0, next as u32, vec![files[next].clone()]);
            next += 1;
        }
        if answers.recv_timeout(Duration::from_secs(120)).is_ok() {
            finished += 1 + answers.try_iter().count();
            done.store(finished, Ordering::Relaxed);
        }
    }
    start.elapsed().as_secs_f64()
}

/// Every file of the big event (the RAW and the JPEG of each pair), several times over.
fn big_files(tree: &Tree, times: usize) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(tree.big()).unwrap().flatten().map(|e| e.path()).collect();
    files.sort();
    (0..times).flat_map(|_| files.iter().cloned()).collect()
}

fn wait_for(done: &AtomicUsize, at_least: usize) {
    let until = Instant::now() + Duration::from_secs(120);
    while done.load(Ordering::Relaxed) < at_least {
        assert!(Instant::now() < until, "the load did not start");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// REPORT 5: from a menu's names to its first count and picture on screen, (a) idle, (b) while the photo view
/// prepares a whole folder's thumbnails, (c) while the Library reads the dates of a large folder.
#[test]
#[ignore = "a measurement; run by name with FALCON_LAG5_TREE and the test set's variable"]
fn measure_rows_on_screen() {
    let Some(tree) = Tree::make() else { return };
    let open = tree.rows().join("Event 075");
    let limit = Duration::from_secs(30);
    let pool = Arc::new(Pool::start(&tree.big()));
    for run in 0..2 {
        say_fill(&format!("(a) idle, run {run}"), &menu_fill(&app_service(), &open, limit));

        // (b) The pass runs on its own thread; the menu opens once the pass is under way.
        let done = Arc::new(AtomicUsize::new(0));
        let pass = {
            let (pool, done) = (pool.clone(), done.clone());
            std::thread::spawn(move || pool.whole_folder(run * 750, run * 750 + 750, &done))
        };
        wait_for(&done, 60);
        let at = done.load(Ordering::Relaxed);
        let fill = menu_fill(&app_service(), &open, limit);
        let during = done.load(Ordering::Relaxed) - at;
        say_fill(&format!("(b) during the photo view's whole-folder pass, run {run} ({during} of its thumbnails made meanwhile)"), &fill);
        println!("LAG5-PASS with a menu opened during it, run {run}: 750 thumbnails in {:.2} s", pass.join().unwrap());

        // (c) The dates of the big event four times over, each read waiting 3 ms for the drive.
        let files = big_files(&tree, 4);
        let done = Arc::new(AtomicUsize::new(0));
        let pass = {
            let done = done.clone();
            std::thread::spawn(move || dates_pass(&files, &done, Duration::from_millis(3)))
        };
        wait_for(&done, 300);
        let fill = menu_fill(&app_service(), &open, limit);
        say_fill(&format!("(c) while the Library reads the dates of a folder a drive has not read before, run {run}"), &fill);
        println!("LAG5-DATES with a menu opened during it, run {run}: 12000 date reads in {:.2} s", pass.join().unwrap());
    }
}

/// WHAT MUST NOT GET SLOWER, both ways in the same run: each figure alone, then with folder menus filling beside it.
#[test]
#[ignore = "a measurement; run by name with FALCON_LAG5_TREE and the test set's variable"]
fn measure_what_must_not_get_slower() {
    let Some(tree) = Tree::make() else { return };
    let open = tree.rows().join("Event 075");
    let big = tree.big();
    let shots = falcon_decode::scan_folder(&big).unwrap();
    let pool = Pool::start(&big);
    for run in 0..2 {
        // The photo on screen: a 2048 px decode of one photo under the flag its decode holds.
        let sources = crate::shared_thumb::Sources::default();
        let mut k = run * 40;
        let (alone, beside) = both_ways(&open, || {
            let t = Instant::now();
            for _ in 0..8 {
                let _foreground = ForegroundRead::start();
                k += 1;
                sources.get(&shots[k], 2048).unwrap();
            }
            ms(t) / 8.0
        });
        println!("LAG5-KEEP the photo on screen (a 2048 px decode under the foreground flag, mean of 8), run {run}: alone {alone:.1} ms, with menus filling {beside:.1} ms");

        // The photo view's on-screen thumbnails: 24 tiles through the app's pool, of photos no pass has read.
        let mut from = 1400 + run * 48 - 24;
        let (alone, beside) = both_ways(&open, || {
            from += 24;
            pool.on_screen(from, 24)
        });
        println!("LAG5-KEEP 24 on-screen thumbnails of the photo view, run {run}: alone {alone:.0} ms, with menus filling {beside:.0} ms");

        // The open folder's scan, under the flag the open holds.
        let (alone, beside) = both_ways(&open, || {
            let t = Instant::now();
            let _foreground = ForegroundRead::start();
            falcon_decode::scan_folder(&big).unwrap();
            ms(t)
        });
        println!("LAG5-KEEP the open folder's scan (1500 pairs), run {run}: alone {alone:.0} ms, with menus filling {beside:.0} ms");

        // The Library's dates for what is on screen: the big event twenty times over, read from memory (all
        // processor), and four times over from a drive that has not read it (3 ms a read).
        let files = big_files(&tree, 20);
        let (alone, beside) = both_ways(&open, || dates_pass(&files, &AtomicUsize::new(0), Duration::ZERO) * 1e3);
        println!("LAG5-KEEP the Library's dates, 60000 reads from memory, run {run}: alone {alone:.0} ms, with menus filling {beside:.0} ms");
        let files = big_files(&tree, 4);
        let (alone, beside) = both_ways(&open, || dates_pass(&files, &AtomicUsize::new(0), Duration::from_millis(3)) * 1e3);
        println!("LAG5-KEEP the Library's dates, 12000 reads at 3 ms of drive each, run {run}: alone {alone:.0} ms, with menus filling {beside:.0} ms");

        // The whole-folder pass for off-screen thumbnails: it may give way; by how much.
        let mut from = run * 700;
        let (alone, beside) = both_ways(&open, || {
            from += 350;
            pool.whole_folder(from - 350, from, &AtomicUsize::new(0)) * 1e3
        });
        println!("LAG5-PASS 350 thumbnails of the whole-folder pass, run {run}: alone {alone:.0} ms, with menus filling {beside:.0} ms");
    }
}

/// REPORT 9: what the interface thread pays when a Folders panel row is given a front page's 480 px picture (made
/// the thumbnail's size by the cover worker before it is given: `folder_thumbs::fitted`).
#[test]
#[ignore = "a measurement; run by name"]
fn measure_the_panels_fit() {
    let mut large = Pixels::new(480, 320);
    for (i, byte) in large.make_mut_bytes().iter_mut().enumerate() {
        *byte = (i * 31 % 251) as u8;
    }
    let fitted = crate::folder_thumbs::fitted(large);
    for run in 0..2 {
        let mut worst: f64 = 0.0;
        let t = Instant::now();
        for i in 0..24 {
            let one = Instant::now();
            let folder = PathBuf::from(format!("measure-fit-{run}-{i}"));
            // What the cover worker gives the store now: the picture fitted (`folder_thumbs::fitted`, off this thread).
            crate::folder_thumbs::put(&folder, fitted.clone());
            worst = worst.max(ms(one));
            crate::folder_thumbs::forget(&folder);
        }
        println!("LAG5-FIT 24 pictures of 480 px given to the panel's store in one tick, run {run}: {:.2} ms in all, the slowest {worst:.2} ms", ms(t));
    }
}

/// SECTION 4: listings on the second visit of a year's front page with the Folders panel open.
#[test]
#[ignore = "a measurement; run by name with FALCON_LAG5_TREE and the test set's variable"]
fn measure_a_second_visit() {
    let Some(tree) = Tree::make() else { return };
    let year = tree.rows();
    let open = year.join("Event 075");
    let service = app_service();
    let visit = |what: &str| {
        let (before, questions) = (service.stats.listings(), service.stats.fs_calls());
        let t = Instant::now();
        let mut page = crate::front_page::Feeder::open(&service, year.clone());
        let mut panel = crate::folder_tree::Feeder::open(&service, year.parent().unwrap().to_owned(), open.clone());
        let until = Instant::now() + Duration::from_secs(60);
        let mut told = false;
        loop {
            let _ = page.tick();
            let _ = panel.tick();
            if !told && !page.model().cards.is_empty() {
                // The first twelve cards and the open folder's neighbours are in view.
                let cards: Vec<PathBuf> = page.model().cards.iter().take(12).map(|c| c.path.clone()).collect();
                page.set_on_screen(&cards);
                let rows: Vec<PathBuf> = (70..82).map(|i| year.join(format!("Event {i:03}"))).collect();
                panel.set_on_screen(&rows);
                told = true;
            }
            if told && !page.pending() && !panel.pending() {
                break;
            }
            assert!(
                Instant::now() < until,
                "the page and the panel at rest (page pending {}, panel pending {})
{}",
                page.pending(),
                panel.pending(),
                service.dump(),
            );
            std::thread::sleep(Duration::from_millis(16));
        }
        println!(
            "LAG5-VISIT {what}: the page of 150 cards and the panel at rest after {:.0} ms; {} enumerations, {} disk questions",
            ms(t), service.stats.listings() - before, service.stats.fs_calls() - questions,
        );
    };
    visit("first visit");
    visit("second visit");
    visit("third visit");
}

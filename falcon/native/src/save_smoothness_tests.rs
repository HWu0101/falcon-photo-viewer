//! The lag round's rows for saves and writes (mounted from `durable_writer.rs`): what the interface thread does in a
//! review save, at Apply rotations' end and for the Review panel's Rejected count, as work counts and as times.
//! The rows named `measure_*` are ignored: they print the figures (`LAG9-` lines) and assert nothing about time.
use super::*;

fn lag_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("falcon-lag9-{tag}-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn lag_shot(name: &str) -> Shot {
    Shot { id: 0, name: name.into(), jpg: Some(PathBuf::from(format!("{name}.jpg"))), raw: None,
        has_jpg: true, has_raw: false, kind: falcon_decode::SrcKind::Jpeg, cloud_placeholder: false, sniffed: None }
}

/// A folder of `photos` generated names, every `photos / marked`-th one rated, as a landing leaves it: the stars
/// and marks installed in a review store, the baseline what was loaded, and the folder has a review file.
struct BigFolder {
    dir: PathBuf,
    row: Rc<crate::folder_table::FolderRow>,
    shots: Vec<Shot>,
    table: Rc<crate::folder_table::FolderTable>,
    store: crate::review_store::ReviewStore,
    lrus: [RefCell<Vec<(String, String)>>; 3],
    warned: RefCell<std::collections::HashSet<(u64, String)>>,
    notices: RefCell<Vec<crate::tick::NotifEntry>>,
}

impl BigFolder {
    fn open(tag: &str, photos: usize, marked: usize) -> BigFolder {
        let dir = lag_dir(tag);
        forget_review_attempts(&dir);
        let table = Rc::new(crate::folder_table::FolderTable::new());
        let row = table.land_open(&dir.display().to_string(), false);
        let shots: Vec<Shot> = (0..photos).map(|i| lag_shot(&format!("IMG_{i:05}"))).collect();
        let every = (photos / marked.max(1)).max(1);
        let ratings: Vec<i32> = (0..photos).map(|i| if marked > 0 && i % every == 0 { 1 + (i % 5) as i32 } else { 0 }).collect();
        let marks = vec![0u8; photos];
        std::fs::write(dir.join(SELECTION_FILE), b"{}").unwrap();
        row.had_file.set(true);
        // The landing's stretch and its baseline, as `folder_opening::apply_scan` leaves them.
        let store = crate::review_store::ReviewStore::new(table.clone());
        store.install(row.land_list((&[], &crate::identity::ShotIndex::default()), &shots).index, ratings, marks);
        let loaded = crate::review_peek::ReviewSnapshot { photos: store.marked_of(row.folder, &shots), ..Default::default() };
        *row.baseline.borrow_mut() = Arc::new(loaded).into();
        BigFolder { dir, row, shots, table, store, lrus: Default::default(), warned: Default::default(), notices: Default::default() }
    }

    /// A person's edit of the photo at `place`, through the store's door.
    fn edit(&self, place: usize, to: impl Fn(crate::review_store::Review) -> crate::review_store::Review) {
        self.store.edit(self.store.id_at(place).expect("an id at every place"), &to).expect("the photo is in the list");
    }

    fn star(&self, place: usize, rating: i32) {
        self.edit(place, |was| crate::review_store::Review { rating, ..was });
    }

    fn mark(&self, place: usize, mark: u8) {
        self.edit(place, |was| crate::review_store::Review { mark, ..was });
    }

    /// What every save reads of the row besides the store.
    fn view<R>(&self, xmp_sync: bool, with: impl FnOnce(&RowView<'_>) -> R) -> R {
        let (ratings, marks) = (self.store.ratings(), self.store.marks());
        with(&RowView { row: &self.row, shots: &self.shots, folders: crate::identity::ListFolders::One(self.row.folder),
            ratings: &ratings, marks: &marks, xmp_sync })
    }

    fn tick(&self) -> SaveReason<'_> {
        SaveReason::Tick(TickSave { viewed_lru: &self.lrus[0], sort_lru: &self.lrus[1], panel_lru: &self.lrus[2],
            save_warned: &self.warned, notif_pending: &self.notices, now: Instant::now() })
    }

    /// The tick's save of the open folder, as `settings_quit::step_persistence` asks for it in the app (the live
    /// door); what is handed to the writer is counted and dropped (the writer is not what is measured). What it did,
    /// how long the caller stayed in it, and how many saves it handed over.
    fn tick_save(&self, xmp_sync: bool) -> (RowSaved, Duration, usize) {
        let queued = Cell::new(0usize);
        self.view(xmp_sync, |view| {
            let start = Instant::now();
            let did = save_row_live(self.tick(), view, &self.store, |_, _| { queued.set(queued.get() + 1); Ok(()) });
            (did, start.elapsed(), queued.get())
        })
    }

    fn close(self) {
        let _ = std::fs::remove_dir_all(&self.dir);
        begin_review_visit();
    }
}

/// The longest a rig's stand-in disk or lister waits for the row's go. No row comes near it; it is there so that a
/// change which moves that work onto the row's own thread fails the row within seconds and never hangs the run.
const GATE_BOUND: Duration = Duration::from_secs(10);

fn ms(d: Duration) -> String { format!("{:.3}", d.as_secs_f64() * 1000.0) }

/// BEFORE and AFTER (b): the interface thread's stay in the save step after one flag, and during continuous
/// rating (one changed star before each save, ten saves), at 5000 and at 45 000 photos with 3000 marked.
#[test]
#[ignore = "a measurement: prints LAG9-SAVE lines"]
fn measure_the_save_step() {
    let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for (photos, marked) in [(5000usize, 3000usize), (45_000, 3000), (45_000, 300)] {
        for xmp in [false, true] {
            let rig = BigFolder::open("save", photos, marked);
            reseed_xmp_journal(&rig.shots, &rig.store.ratings(), &rig.row.xmp_journal);
            let (nothing, t_nothing, _) = rig.tick_save(xmp);
            rig.mark(photos / 2 + 1, MARK_FLAG);
            crate::support::save_work_reset();
            let (flag, t_flag, bytes) = rig.tick_save(xmp);
            let work = crate::support::save_work();
            let mut rated = Vec::new();
            for round in 0..10 {
                // A mark, never a star, so that with the XMP sync on no sidecar is written by this rig.
                rig.mark(photos / 3 + 7 * round + 1, MARK_REJECT);
                let (did, t, _) = rig.tick_save(xmp);
                assert_eq!(did, RowSaved::Written);
                rated.push(t);
            }
            rated.sort();
            assert_eq!((nothing, flag), (RowSaved::Unchanged, RowSaved::Written));
            println!("LAG9-SAVE photos={photos} marked={marked} xmp={xmp}: nothing-owed {} ms; one flag {} ms (photos looked at {}, text made on this thread {} bytes, saves handed to the writer {}); continuous: median {} ms, longest {} ms",
                ms(t_nothing), ms(t_flag), work.0, work.1, bytes, ms(rated[rated.len() / 2]), ms(rated[rated.len() - 1]));
            rig.close();
        }
    }
}

/// BEFORE (a): how long the caller of the writer's barrier stays in it while the writer is slow on purpose, with
/// one star's sidecar and the review file queued before it.
#[test]
#[ignore = "a measurement: prints LAG9-APPLY lines; the last case takes 6 s"]
fn measure_the_barrier_wait() {
    for slow_ms in [0u64, 200, 3000] {
        let dir = lag_dir("barrier");
        let (tx, rx) = std::sync::mpsc::channel::<WriteMsg>();
        let writer = std::thread::spawn(move || {
            let slow = Duration::from_millis(slow_ms);
            writer_loop(rx, |_, _| { std::thread::sleep(slow); Ok(()) }, |_, _| { std::thread::sleep(slow); Ok(()) },
                |_, _, _| {}, review_write_target, |_, _, _| {});
        });
        tx.send(WriteMsg::XmpRating { sidecar: dir.join("IMG_1.xmp"), rating: 3 }).unwrap();
        tx.send(WriteMsg::Write { target: dir.join(SELECTION_FILE), data: b"{}".to_vec() }).unwrap();
        let start = Instant::now();
        let confirmed = confirm_folder_writer_channel(&tx, vec![dir.clone()], Duration::from_secs(10));
        println!("LAG9-APPLY writer slow by {slow_ms} ms a write, 2 writes queued: the caller waited {} ms (confirmed {confirmed})", ms(start.elapsed()));
        drop(tx);
        writer.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// AFTER (c): how long the timer's step for the Rejected count stays on its thread, with 0, 300 and 3000 files and a
/// lister that is as fast as the disk or half a second slower; and when the count it shows comes in.
#[test]
#[ignore = "a measurement: prints LAG9-REJECTED lines"]
fn measure_the_rejected_step() {
    for files in [0usize, 300, 3000] {
        for slow_ms in [0u64, 500] {
            let dir = lag_dir("rejected-step");
            std::fs::create_dir_all(dir.join("Rejected")).unwrap();
            for i in 0..files {
                std::fs::write(dir.join("Rejected").join(format!("IMG_{i:05}.jpg")), b"").unwrap();
            }
            let counter = crate::delete_recover::RejectedCounter::with_runner(Box::new(move |dir| {
                std::thread::sleep(Duration::from_millis(slow_ms));
                rejected_file_count(dir)
            }));
            let on_screen = dir.display().to_string();
            let start = Instant::now();
            let mut shown = counter.step(&on_screen, true);
            let asked = start.elapsed();
            let (mut longest, mut ticks) = (asked, 1);
            while shown != Some(files) || ticks == 1 {
                assert!(start.elapsed() < Duration::from_secs(10), "the count never came in");
                std::thread::sleep(Duration::from_millis(1));
                let tick = Instant::now();
                if let Some(count) = counter.step(&on_screen, false) { shown = Some(count); }
                longest = longest.max(tick.elapsed());
                ticks += 1;
            }
            println!("LAG9-REJECTED (after) files={files}, lister slow by {slow_ms} ms: the step that asks stayed {} ms, the longest of {ticks} steps {} ms; the count was shown after {} ms",
                ms(asked), ms(longest), ms(start.elapsed()));
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// BEFORE (c): how long the caller of the Rejected folder's count stays in it, with 0, 300 and 3000 files.
#[test]
#[ignore = "a measurement: prints LAG9-REJECTED lines"]
fn measure_the_rejected_listing() {
    for files in [0usize, 300, 3000] {
        let dir = lag_dir("rejected");
        std::fs::create_dir_all(dir.join("Rejected")).unwrap();
        for i in 0..files {
            std::fs::write(dir.join("Rejected").join(format!("IMG_{i:05}.jpg")), b"").unwrap();
        }
        let mut times: Vec<Duration> = (0..3).map(|_| { let start = Instant::now(); assert_eq!(rejected_file_count(&dir), files); start.elapsed() }).collect();
        times.sort();
        println!("LAG9-REJECTED files={files}: the caller listed the folder in {} ms (median of 3; first {} ms)", ms(times[1]), ms(times[2]));
        let _ = std::fs::remove_dir_all(dir);
    }
}

// ───────────────────── Apply rotations' end: the interface thread never waits for the writer ─────────────────────
use crate::rotation_controls::{apply_tick, ApplyEnd, ApplyHeld, JournalWait};

/// The disk under the rig's writer.
enum Disk {
    /// Each write waits until the row lets one through (`ApplyRig::open_disk`).
    Gated,
    /// Each write takes this long.
    Slow(Duration),
}

/// Apply's end as the timer runs it (`rotation_controls::apply_tick`), against the real writer loop on its own
/// thread. The fold is the save a finished Apply asks for with the barrier queued behind it, as
/// `rotation_controls::State::bind_apply_completion` queues them; the journal is the folder row's own. Three
/// photos, each with a star and a pending turn.
struct ApplyRig {
    folder: BigFolder,
    tx: std::sync::mpsc::Sender<WriteMsg>,
    disk: RefCell<Option<std::sync::mpsc::Sender<()>>>,
    writer: Option<std::thread::JoinHandle<()>>,
    end: ApplyEnd,
    waiting: RefCell<Option<(u64, JournalWait)>>,
    handed_back: crate::rotation_controls::HandedBack,
    busy: Arc<AtomicBool>,
    applying: Arc<AtomicBool>,
    result: Arc<Mutex<Option<crate::support::OpResult>>>,
    folds: Cell<usize>,
    /// The folder generation on screen: [`PLANNED_IN`] until a landing ([`ApplyRig::land_other_folder`]).
    generation: Cell<u64>,
}

/// The folder generation the rig's Apply was planned in.
const PLANNED_IN: u64 = 7;

impl ApplyRig {
    fn open(tag: &str, disk: Disk) -> ApplyRig {
        let folder = BigFolder::open(tag, 3, 3);
        for shot in &folder.shots {
            folder.row.rotations.set(&shot.name, 1);
        }
        let (tx, rx) = std::sync::mpsc::channel::<WriteMsg>();
        let (open, gate) = std::sync::mpsc::channel::<()>();
        let writer = std::thread::spawn(move || {
            writer_loop(rx, move |path, data| {
                match disk {
                    Disk::Gated => { let _ = gate.recv_timeout(GATE_BOUND); } // a rig that is gone opens the disk for good
                    Disk::Slow(by) => std::thread::sleep(by),
                }
                write_atomic(path, data)
            }, |_, _| Ok(()), |_, _, _| {}, review_write_target, |_, _, _| {});
        });
        ApplyRig { folder, tx, disk: RefCell::new(Some(open)), writer: Some(writer), end: ApplyEnd::new(), waiting: RefCell::new(None),
            handed_back: Mutex::new(None), busy: Default::default(), applying: Default::default(), result: Default::default(),
            folds: Cell::new(0), generation: Cell::new(PLANNED_IN) }
    }

    /// Another folder lands, as `folder_opening.rs` runs it for the folder being left: what was handed back under
    /// the generation on screen is folded into the outgoing journal, the folder's last save is queued, and the
    /// generation moves, so that whatever is handed back from here on is of a folder no longer on screen.
    fn land_other_folder(&self) {
        if let Some((planned_in, applied)) = self.handed_back.lock().unwrap().take() {
            if planned_in == self.generation.get() {
                for (_, name, _, _) in &applied {
                    self.folder.row.rotations.set(name, 0);
                }
            }
        }
        let _ = self.view_save(SaveReason::Leaving);
        self.generation.set(self.generation.get() + 1);
    }

    /// An Apply starts: `transfers::begin` takes the busy flag, the handler raises the sort picks' switch.
    fn start(&self) {
        assert!(!self.busy.swap(true, Ordering::SeqCst));
        self.applying.store(true, Ordering::SeqCst);
    }

    /// The worker wrote this photo's turn into its file and hands the photo back.
    fn hand_back(&self, place: usize) {
        crate::support::publish_applied(&self.handed_back, PLANNED_IN, (place, self.folder.shots[place].name.clone(), 1, 1));
    }

    /// The worker ends: it leaves its result and the two guards it holds, as the Apply worker does.
    fn worker_ends(&self) {
        self.end.park(ApplyHeld {
            result: ("applied".into(), crate::OpSeverity::from_err(false), -1, None),
            applying: crate::support::FlagGuard(self.applying.clone()),
            busy: crate::OpGuard { busy: self.busy.clone(), slot: self.result.clone(), kind: -1, origin: None },
        });
    }

    /// A save of the rig's folder into the rig's writer: a finished Apply's through the live door, as the app's
    /// fold asks for it; any other through the door that hands over text.
    fn view_save(&self, reason: SaveReason<'_>) -> RowSaved {
        self.folder.view(false, |view| match reason {
            SaveReason::ApplyFinished => save_row_live(reason, view, &self.folder.store, |dir, data| enqueue_review_snapshot_via(Some(&self.tx), dir, data)),
            reason => save_row(reason, view, |dir, bytes| enqueue_review_data_via(Some(&self.tx), dir, bytes)),
        })
    }

    /// One tick of the timer's step. How long the interface thread stayed in it.
    fn tick(&self) -> Duration {
        let fold = |applied: Vec<(usize, String, u8, u8)>| {
            self.folds.set(self.folds.get() + 1);
            for (_, name, _, _) in &applied {
                self.folder.row.rotations.set(name, 0);
            }
            assert_eq!(self.view_save(SaveReason::ApplyFinished), RowSaved::Written);
            Some(JournalWait {
                flush: Some(begin_folder_flush_on(&self.tx, vec![self.folder.dir.clone()], Duration::from_secs(10))),
                row: self.folder.row.clone(),
                turns: self.folder.row.turns_snapshot(),
            })
        };
        let start = Instant::now();
        apply_tick(&self.end, &self.waiting, &self.handed_back, self.generation.get(), &|| self.folder.row.clone(), Instant::now(), &fold);
        start.elapsed()
    }

    /// Tick, a millisecond apart, until `done`; five seconds at most.
    fn tick_until(&self, done: impl Fn(&ApplyRig) -> bool) {
        let limit = Instant::now() + Duration::from_secs(5);
        while !done(self) {
            assert!(Instant::now() < limit, "the timer's step never got there");
            self.tick();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn open_disk(&self, writes: usize) {
        for _ in 0..writes {
            self.disk.borrow().as_ref().expect("a gate").send(()).unwrap();
        }
    }

    /// Is the worker's own result posted (never the line of a worker that did not finish)?
    fn posted(&self) -> bool {
        self.result.lock().unwrap().as_ref().map(|result| assert_eq!(result.0, "applied")).is_some()
    }

    fn on_disk(&self) -> Vec<u8> {
        std::fs::read(review_write_target(&self.folder.dir)).unwrap()
    }

    /// The pending turns the review file on disk lists, by photo.
    fn turns_on_disk(&self) -> BTreeMap<String, u8> {
        serde_json::from_slice::<SelectionFile>(&self.on_disk()).expect("a review file").rotations
    }

    fn turns(&self, places: &[usize]) -> BTreeMap<String, u8> {
        places.iter().map(|&place| (self.folder.shots[place].name.clone(), 1)).collect()
    }

    fn close(mut self) {
        drop(self.disk.borrow_mut().take());
        let ApplyRig { folder, tx, writer, .. } = &mut self;
        drop(std::mem::replace(tx, std::sync::mpsc::channel().0));
        writer.take().unwrap().join().unwrap();
        let _ = std::fs::remove_dir_all(&folder.dir);
        begin_review_visit();
    }
}

/// THE WINDOW KEEPS DRAWING WHILE APPLY ROTATIONS WAITS FOR A SLOW DISK. The journal is queued and the disk never
/// answers; 300 ticks of the timer's step all come back, having folded once (one review-file write per answer, never
/// one per tick).
/// FALSIFIER: in `FolderFlush::poll` wait for the answer (`answer.recv_timeout(..)` up to the deadline, as
/// `writer_barrier_for` does): the first tick stays ten seconds.
#[test]
fn the_window_keeps_drawing_while_apply_rotations_waits_for_a_slow_disk() {
    let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let rig = ApplyRig::open("draws", Disk::Gated);
    rig.start();
    rig.hand_back(0);
    rig.worker_ends();
    let spent: Duration = (0..300).map(|_| rig.tick()).sum();
    assert!(spent < Duration::from_secs(2), "300 ticks against a disk that does not answer took {spent:?}");
    assert_eq!(rig.folds.get(), 1, "one fold while the answer is out");
    assert!(rig.waiting.borrow().is_some(), "the answer is still out");
    rig.close();
}

/// APPLY'S TOAST COMES AFTER THE WRITE IS ON DISK, NEVER BEFORE, and so does what the close reminder is told. While
/// the disk holds the journal back the result is not posted and the file is the old one; once the write is through,
/// the result is posted and the file lists the turns still pending without the one applied.
/// FALSIFIER: in `apply_tick` drop the first step's `return` (go on while the answer is out): the result is posted
/// over the old file.
#[test]
fn applys_toast_comes_after_the_write_is_on_disk_never_before() {
    let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let rig = ApplyRig::open("toast", Disk::Gated);
    rig.start();
    rig.hand_back(0);
    rig.worker_ends();
    for _ in 0..100 {
        rig.tick();
    }
    assert!(!rig.posted(), "no result while the journal is not written");
    assert_eq!(rig.on_disk(), b"{}", "the old file");
    assert!(rig.folder.row.rot_acked.borrow().is_empty(), "the close reminder is not told yet");
    rig.open_disk(1);
    rig.tick_until(|rig| rig.posted());
    assert_eq!(rig.turns_on_disk(), rig.turns(&[1, 2]), "the journal without the applied turn was on disk first");
    assert_eq!(*rig.folder.row.rot_acked.borrow(), rig.turns(&[1, 2]), "the close reminder is told what the fold left");
    rig.close();
}

/// A SECOND APPLY CANNOT START WHILE ONE IS FINISHING: the busy flag `transfers::begin` refuses on, and the sort
/// picks' switch, stay up from the worker's end until the journal is written, and come down with the result.
/// FALSIFIER: in `ApplyEnd::park` post at once (`held.post()` for every phase): both are down while the disk waits.
#[test]
fn a_second_apply_cannot_start_while_one_is_finishing() {
    let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let rig = ApplyRig::open("second", Disk::Gated);
    rig.start();
    rig.hand_back(0);
    rig.worker_ends();
    for _ in 0..100 {
        rig.tick();
        assert!(rig.busy.load(Ordering::SeqCst), "a second Apply is refused while the first one's journal is not written");
        assert!(rig.applying.load(Ordering::SeqCst), "the sort picks stay off");
    }
    rig.open_disk(1);
    rig.tick_until(|rig| !rig.busy.load(Ordering::SeqCst));
    assert!(!rig.applying.load(Ordering::SeqCst) && rig.posted());
    rig.close();
}

/// QUITTING DURING A FINISHING APPLY LOSES NOTHING. The first photo's journal is with a disk that has not answered,
/// a second photo was handed back meanwhile and the worker has ended. The shutdown releases the operation
/// (`ApplyEnd::release_for_quit`): the busy flag is down at once, so its wait for the file operation passes; the
/// photo handed back is still there for its drain; its last save and its wait for the writer leave a file with
/// neither applied turn, the turn still pending and every star. A worker that ends after that lets go itself.
/// FALSIFIER: in `ApplyEnd::release_for_quit` return at once (the release left out): the busy flag stays up and the
/// shutdown would wait its ten seconds (seen red with the release left out). And in `apply_tick` take and drop the
/// hand-back before the first step: nothing handed back is folded or kept for the shutdown's drain.
#[test]
fn quitting_during_a_finishing_apply_loses_nothing() {
    let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let rig = ApplyRig::open("quit", Disk::Gated);
    rig.start();
    rig.hand_back(0);
    rig.tick();
    rig.hand_back(1);
    rig.worker_ends();
    for _ in 0..20 {
        rig.tick();
    }
    assert_eq!(rig.folds.get(), 1, "the second photo waits for the first one's answer");
    assert!(rig.busy.load(Ordering::SeqCst) && !rig.posted());
    // The shutdown: release, the drain of what was handed back, the last save, the wait for the writer.
    rig.end.release_for_quit();
    assert!(!rig.busy.load(Ordering::SeqCst) && !rig.applying.load(Ordering::SeqCst), "the shutdown's wait for the operation passes at once");
    assert!(rig.posted());
    let (planned_in, rest) = rig.handed_back.lock().unwrap().take().expect("the photo handed back while the answer was out");
    assert_eq!((planned_in, rest.len()), (PLANNED_IN, 1));
    rig.folder.row.rotations.set(&rest[0].1, 0);
    assert_eq!(rig.view_save(SaveReason::Quitting), RowSaved::Written);
    drop(rig.disk.borrow_mut().take());
    assert!(confirm_folder_writer_channel(&rig.tx, vec![rig.folder.dir.clone()], Duration::from_secs(10)));
    assert_eq!(rig.turns_on_disk(), rig.turns(&[2]));
    let file: SelectionFile = serde_json::from_slice(&rig.on_disk()).unwrap();
    assert_eq!(file.photos, selection_map(&rig.folder.shots, &rig.folder.store.ratings(), &rig.folder.store.marks()));
    // A worker still writing its last photo when the quit began: it posts and lets go itself.
    *rig.result.lock().unwrap() = None;
    rig.start();
    rig.worker_ends();
    assert!(!rig.busy.load(Ordering::SeqCst) && rig.posted());
    rig.close();
}

/// A FOLDER OPENED DURING AN APPLY LANDS AFTER IT, AND NO WRITTEN PHOTO KEEPS ITS TURN IN THE JOURNAL. The first
/// photo is written and folded and its review-file write is stalled; the second photo is still being written. The
/// person opens another folder and its scan is in: each tick first asks whether it may land, as `scan_results`
/// does, then runs Apply's step. The worker hands the second photo back only after that, and ends. The folder
/// lands when the Apply has ended; the journal on disk then lists neither written photo, only the turn still
/// pending, and the second photo was folded (not dropped as another folder's).
/// FALSIFIER: `rotation_controls::holds_folder_landing` answers `false`: the folder lands at once, the second
/// photo's hand-back is of another generation and is dropped, and the journal on disk keeps its turn.
#[test]
fn a_folder_opened_during_an_apply_lands_after_it_and_no_written_photo_keeps_its_turn() {
    let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let rig = ApplyRig::open("landing", Disk::Gated);
    rig.start();
    rig.hand_back(0);
    rig.tick();
    assert_eq!(rig.folds.get(), 1, "the first photo is folded; its review-file write is with a disk that does not answer");
    let landed = Cell::new(false);
    let tick = |rig: &ApplyRig| {
        if !landed.get() && !crate::rotation_controls::holds_folder_landing(&rig.applying) {
            rig.land_other_folder();
            landed.set(true);
        }
        rig.tick();
    };
    for _ in 0..50 {
        tick(&rig);
    }
    rig.hand_back(1);
    rig.worker_ends();
    for _ in 0..50 {
        tick(&rig);
    }
    let held = !landed.get();
    drop(rig.disk.borrow_mut().take()); // the disk answers from here on
    let limit = Instant::now() + Duration::from_secs(5);
    while !landed.get() {
        assert!(Instant::now() < limit, "the folder never landed");
        tick(&rig);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(confirm_folder_writer_channel(&rig.tx, vec![rig.folder.dir.clone()], Duration::from_secs(10)));
    assert_eq!(rig.turns_on_disk(), rig.turns(&[2]), "the journal on disk lists no turn for either written photo");
    assert!(held, "the folder landed while the Apply was still finishing");
    assert!(rig.posted() && rig.folds.get() == 2, "both photos were folded and the result was posted before the landing");
    rig.close();
}

/// THE APP'S OWN WIRING OF THAT HOLD: `scan_results` passes the Apply's own flag to `land_open_scan_slots`.
/// Both scan results stay in their slots while Apply rotations runs or finishes.
/// FALSIFIER: in `land_open_scan_slots` remove `if apply_holds { return; }`: "both slots wait for Apply rotations".
#[test]
fn an_explicit_opens_scan_is_not_taken_while_an_apply_runs() {
    let app = crate::test_source::app_code();
    let scan = crate::test_source::named_block(&app, "scan_results");
    assert!(scan.contains("let apply_holds = crate::rotation_controls::holds_folder_landing(&frame.shared.rotation.applying_rotations);"),
        "`scan_results` asks the Apply's own flag");
    assert!(scan.contains("land_open_scan_slots(&frame.shared.folder_opening.scans, apply_holds, &**apply_scan_t);"),
        "`scan_results` passes the Apply's flag to the slot drain");
    let drain = crate::test_source::named_block(&app, "land_open_scan_slots");
    let (_, body) = drain.split_once('{').expect("the slot drain has a body");
    let body = body.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(body.starts_with("if apply_holds { return; }"), "both slots wait for Apply rotations");
    assert!(body.contains("scans.early_scan.try_lock()") && body.contains("scans.scan_done.try_lock()"),
        "the slot drain handles both the early and final scan results");
}

/// AFTER (a): the longest stay of the interface thread in the timer's step at Apply's end, and when the result is
/// posted, with a writer made slow on purpose. Ticks are 16 ms apart, as the window's.
#[test]
#[ignore = "a measurement: prints LAG9-APPLY lines; the last case takes 3 s"]
fn measure_applys_end() {
    let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for slow_ms in [0u64, 200, 3000] {
        let rig = ApplyRig::open("after", Disk::Slow(Duration::from_millis(slow_ms)));
        rig.start();
        rig.hand_back(0);
        rig.worker_ends();
        let (start, mut longest, mut ticks) = (Instant::now(), Duration::ZERO, 0);
        while !rig.posted() {
            longest = longest.max(rig.tick());
            ticks += 1;
            std::thread::sleep(Duration::from_millis(16));
        }
        println!("LAG9-APPLY (after) writer slow by {slow_ms} ms a write, 1 write queued: the longest stay in the timer's step {} ms over {ticks} ticks; the result came after {} ms",
            ms(longest), ms(start.elapsed()));
        rig.close();
    }
}

// ───────────────────── Review saves: no pass over the list and no text on the interface thread ─────────────────────

/// A folder's review file as the door that reads the list would write it now (the text the old writer made).
fn text_of(rig: &BigFolder) -> Vec<u8> {
    let (photos, rotations) = rig.view(false, |view| view.entries());
    review_file_text(&photos, &rotations, &rig.row.attrs.borrow()).unwrap().into_bytes()
}

/// The real writer loop on its own thread, writing what it is sent; each write waits for the row's go.
struct GatedWriter {
    tx: Option<std::sync::mpsc::Sender<WriteMsg>>,
    go: std::sync::mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Every write in the order the writer made it.
    wrote: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl GatedWriter {
    fn start() -> GatedWriter {
        let (tx, rx) = std::sync::mpsc::channel::<WriteMsg>();
        let (go, gate) = std::sync::mpsc::channel::<()>();
        let wrote = Arc::new(Mutex::new(Vec::new()));
        let log = wrote.clone();
        let thread = std::thread::spawn(move || {
            writer_loop(rx, move |path, data| {
                let _ = gate.recv_timeout(GATE_BOUND);
                log.lock().unwrap().push(data.to_vec());
                write_atomic(path, data)
            }, |_, _| Ok(()), |_, _, _| {}, review_write_target, |_, _, _| {});
        });
        GatedWriter { tx: Some(tx), go, thread: Some(thread), wrote }
    }

    fn tx(&self) -> &std::sync::mpsc::Sender<WriteMsg> {
        self.tx.as_ref().expect("the writer runs")
    }

    /// Let `writes` writes through and wait until the writer has made them and recorded them as saved.
    fn let_through(&self, dir: &Path, writes: usize) {
        for _ in 0..writes {
            self.go.send(()).unwrap();
        }
        assert!(confirm_folder_writer_channel(self.tx(), vec![dir.to_owned()], Duration::from_secs(10)), "the writer answers");
    }

    fn close(mut self) {
        drop(self.tx.take());
        let (open, _) = std::sync::mpsc::channel();
        drop(std::mem::replace(&mut self.go, open)); // a writer still waiting at the gate goes on
        self.thread.take().unwrap().join().unwrap();
    }
}

/// THE STORE'S KEPT MAP IS THE LIST'S, after every kind of change: a person's edits, a roll's edit reflected into the
/// list, values installed anew for the same list, a re-sorted list. What a save reads from it is what a pass over
/// the list reads.
/// FALSIFIER: in `ReviewStore::edit_value` note the changed place only for a person's edit (`if changed && notify`):
/// the reflected star is missing from the kept map.
#[test]
fn the_kept_map_of_marked_photos_is_what_a_pass_over_the_list_reads() {
    let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut rig = BigFolder::open("kept", 40, 10);
    let by_list = |rig: &BigFolder| selection_map(&rig.shots, &rig.store.ratings(), &rig.store.marks());
    let kept = |rig: &BigFolder| rig.store.marked_of(rig.row.folder, &rig.shots);
    assert_eq!(kept(&rig), by_list(&rig), "as landed");
    rig.star(1, 4);
    rig.mark(2, MARK_FLAG);
    rig.mark(2, MARK_REJECT);
    rig.star(0, 0); // the last value of a photo taken off: its entry goes
    assert_eq!(kept(&rig), by_list(&rig), "after a person's edits");
    assert!(!kept(&rig).contains_key(&rig.shots[0].name));
    rig.store.reflect(rig.store.id_at(5).unwrap(), crate::review_store::Review { rating: 3, mark: MARK_FLAG });
    assert_eq!(kept(&rig), by_list(&rig), "after a roll's edit reflected into the list");
    assert_eq!(kept(&rig)[&rig.shots[5].name], Sel { rating: 3, flag: true, reject: false });
    rig.star(7, 9); // more stars than the file holds: written as five, as the pass over the list writes it
    assert_eq!(kept(&rig), by_list(&rig));
    // Values installed anew for the same list (an outside change merged in), then one more edit.
    let (mut ratings, marks) = (rig.store.ratings().to_vec(), rig.store.marks().to_vec());
    ratings[9] = 2;
    ratings[1] = 0;
    rig.store.install(rig.store.index(), ratings, marks);
    rig.mark(11, MARK_FLAG);
    assert_eq!(kept(&rig), by_list(&rig), "after an install over the same list");
    // A re-sorted list: the values carried by name, the list in another order.
    let carried = by_list(&rig);
    let mut turned = rig.shots.clone();
    turned.reverse();
    let (ratings, marks) = apply_selection(&carried, &turned);
    let landing = rig.row.land_list((&rig.shots, &rig.store.index()), &turned);
    rig.store.install(landing.index, ratings, marks);
    rig.shots = turned;
    rig.star(1, 1);
    assert_eq!(kept(&rig), by_list(&rig), "after a re-sort");
    assert_eq!(kept(&rig).len(), carried.len() + 1);
    rig.close();
}

/// THE SAVE FILE IS BYTE FOR BYTE THE OLD WRITER'S. The live door hands the writer a snapshot and the writer makes
/// the text; for one set of marks after another (none; stars and marks; one taken off; a file that is not in the
/// list; a pending turn; a sort and a resume photo) the bytes the writer puts on disk are the bytes the door that
/// reads the list hands over for the same state (whose text `review_file_tests` pins letter by letter). While its
/// write is held back the save is Pending and a folder open would read those same bytes; it is Saved only after.
/// FALSIFIER: in `ReviewStore::marked_of` keep a photo whose last value was taken off (insert its all-default entry
/// in place of removing it): the file gains an empty entry the old writer never wrote.
#[test]
fn the_save_file_is_byte_for_byte_the_old_writers() {
    let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let rig = BigFolder::open("bytes", 30, 6);
    let writer = GatedWriter::start();
    type Step<'a> = (&'a str, &'a dyn Fn(&BigFolder));
    let steps: [Step<'_>; 7] = [
        ("every mark taken off", &|rig: &BigFolder| (0..30).for_each(|place| rig.edit(place, |_| Default::default()))),
        ("stars and marks", &|rig: &BigFolder| { rig.star(3, 5); rig.mark(4, MARK_FLAG); rig.mark(5, MARK_REJECT); rig.star(5, 2); }),
        ("one taken off again", &|rig: &BigFolder| rig.star(3, 0)),
        ("a file that is not in the list", &|rig: &BigFolder| { rig.row.leftovers.borrow_mut().insert("MOVED_OUT".into(), Sel { rating: 4, flag: false, reject: true }); }),
        ("a pending turn", &|rig: &BigFolder| { rig.row.rotations.set(&rig.shots[8].name, 3); }),
        ("a sort and a resume photo", &|rig: &BigFolder| { *rig.row.attrs.borrow_mut() = FolderAttrs { sort: Some("rating.desc".into()), resume_shot: Some(rig.shots[4].name.clone()), panel_min: Some((true, false, 1)) }; }),
        ("more stars", &|rig: &BigFolder| (10..20).for_each(|place| rig.star(place, 1 + (place % 5) as i32))),
    ];
    for (what, step) in steps {
        step(&rig);
        let old = text_of(&rig);
        let did = rig.view(false, |view| save_row_live(rig.tick(), view, &rig.store, |dir, data| enqueue_review_snapshot_via(Some(writer.tx()), dir, data)));
        assert_eq!(did, RowSaved::Written, "{what}");
        assert_eq!(review_save_status(&rig.dir), Some(ReviewSaveStatus::Pending), "{what}: not saved while the disk holds it back");
        assert_eq!(unsaved_review_bytes(&rig.dir).as_deref(), Some(old.as_slice()), "{what}: what a folder open reads meanwhile");
        writer.let_through(&rig.dir, 1);
        assert_eq!(review_save_status(&rig.dir), Some(ReviewSaveStatus::Saved), "{what}");
        assert_eq!(std::fs::read(review_write_target(&rig.dir)).unwrap(), old, "{what}: the file on disk");
        assert_eq!(writer.wrote.lock().unwrap().last(), Some(&old), "{what}: the bytes the writer wrote");
        assert!(unsaved_review_bytes(&rig.dir).is_none(), "{what}: nothing is held once it is on disk");
    }
    assert_eq!(writer.wrote.lock().unwrap().len(), steps.len(), "one write a save");
    writer.close();
    rig.close();
}

/// AN UNMARK BACK TO THE SAVED STATE WRITES NOTHING. A flag set and taken off again before the save comes: the save
/// finds the folder as it last saved it, hands the writer nothing and makes no text. The same after a save: a star
/// changed and changed back.
/// FALSIFIER: in `Baseline::holds` take two snapshots as the same only when they are the same object
/// (`Arc::ptr_eq`): every save after any edit writes.
#[test]
fn an_unmark_back_to_the_saved_state_writes_nothing() {
    let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let rig = BigFolder::open("back", 200, 50);
    rig.mark(7, MARK_FLAG);
    rig.mark(7, 0);
    crate::support::save_work_reset();
    assert_eq!(rig.tick_save(false).0, RowSaved::Unchanged, "back at the loaded state");
    assert_eq!(crate::support::save_work(), (0, 0), "and no text was made to find that out");
    let was = rig.store.ratings()[8];
    rig.star(9, 3);
    assert_eq!((rig.tick_save(false).0, rig.tick_save(false).0), (RowSaved::Written, RowSaved::Unchanged), "a real change is written once");
    rig.star(8, was + 1);
    rig.star(8, was);
    let (did, _, handed) = rig.tick_save(false);
    assert_eq!((did, handed), (RowSaved::Unchanged, 0), "back at the state that save wrote");
    rig.close();
}

/// ONE FLAG IN A FOLDER OF 45 000 PHOTOS DOES NOT SCAN THE LIST, and the interface thread makes no text for it: the
/// save after the flag looks at no photo of the list (the store's kept map gives the row's 3000 marked photos and the
/// one that changed) and hands the writer the snapshot.
/// FALSIFIER: in `save_snapshot` read the row's photos off the list for the live door too (`view.entries()` for
/// `Some(store)`): 45 000 photos looked at. Or hand over text from the live door (`ReviewBytes::from` the bytes of
/// `review_file_text`): the text is made on this thread.
#[test]
fn one_flag_in_a_folder_of_45_000_photos_does_not_scan_the_list() {
    let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let rig = BigFolder::open("flag", 45_000, 3000);
    rig.mark(22_501, MARK_FLAG);
    crate::support::save_work_reset();
    let handed = RefCell::new(None);
    let did = rig.view(false, |view| save_row_live(rig.tick(), view, &rig.store, |_, data| { *handed.borrow_mut() = Some(data); Ok(()) }));
    let (looked_at, text) = crate::support::save_work();
    assert_eq!(did, RowSaved::Written);
    assert_eq!((looked_at, text), (0, 0), "photos of the list looked at, and bytes of text made, on the saving thread");
    // What was handed over is the whole file all the same, made by whoever asks for it (the writer).
    let old = text_of(&rig);
    let handed = handed.into_inner().expect("a save was handed to the writer");
    assert_eq!(std::thread::spawn(move || handed.get().unwrap()).join().unwrap().as_ref(), old.as_slice());
    assert!(serde_json::from_slice::<SelectionFile>(&old).unwrap().photos[&rig.shots[22_501].name].flag, "with the flag in it");
    rig.close();
}

/// A FOLDER SWAP HANDS THE OLD FOLDER'S MARKS TO THE WRITER FIRST. A star saved by the tick is on disk; a flag is
/// made and the folder is left before any tick: the leaving save (`SaveReason::Leaving`, the door that reads the
/// list) writes the star and the flag, though the tick's own save is recorded as saved. Then the next folder's list
/// lands in the store and is edited: the old folder's file never sees it. And in the writer's one queue the tick's
/// save, still held back by the disk, is written before the leaving save that was queued after it, each with the
/// state of its own moment.
/// FALSIFIER: in `final_flush_owed` take a baseline the tick's save left (a snapshot) together with a save recorded
/// as saved for proof that the disk has the folder's state (answer "not owed"): the flag never reaches the file.
#[test]
fn a_folder_swap_hands_the_old_folders_marks_to_the_writer_first() {
    let _save_state = SAVE_STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let rig = BigFolder::open("swap", 20, 4);
    let writer = GatedWriter::start();
    let live = |reason: SaveReason<'_>| rig.view(false, |view| save_row_live(reason, view, &rig.store, |dir, data| enqueue_review_snapshot_via(Some(writer.tx()), dir, data)));
    let leave = || rig.view(false, |view| save_row(SaveReason::Leaving, view, |dir, bytes| enqueue_review_data_via(Some(writer.tx()), dir, bytes)));
    let file = || std::fs::read(review_write_target(&rig.dir)).unwrap();
    // The tick's save of a star, on disk.
    rig.star(1, 5);
    assert_eq!(live(rig.tick()), RowSaved::Written);
    writer.let_through(&rig.dir, 1);
    assert_eq!(review_save_status(&rig.dir), Some(ReviewSaveStatus::Saved));
    // A flag, and the folder is left before a tick.
    rig.mark(2, MARK_FLAG);
    let leaving = text_of(&rig);
    assert_eq!(leave(), RowSaved::Written, "the flag is owed to the disk");
    writer.let_through(&rig.dir, 1);
    assert_eq!(file(), leaving, "the star and the flag");
    // Held back by the disk: the tick's save of a reject, then the leaving save with one more star.
    rig.mark(3, MARK_REJECT);
    let at_tick = text_of(&rig);
    assert_eq!(live(rig.tick()), RowSaved::Written);
    rig.star(6, 2);
    let at_leave = text_of(&rig);
    assert_eq!(leave(), RowSaved::Written);
    // The next folder's list lands in the store and is edited; the old folder's saves are already the writer's.
    let next = rig.table.land_open("the next folder", false);
    let list: Vec<Shot> = (0..5).map(|i| lag_shot(&format!("NEXT_{i}"))).collect();
    rig.store.install(next.land_list((&[], &crate::identity::ShotIndex::default()), &list).index, vec![0; 5], vec![0; 5]);
    rig.store.edit(rig.store.id_at(0).unwrap(), &|was| crate::review_store::Review { rating: 5, ..was }).unwrap();
    writer.let_through(&rig.dir, 2);
    let wrote = writer.wrote.lock().unwrap().clone();
    assert_eq!(wrote[2..], [at_tick, at_leave.clone()], "in the order they were handed over, each its own moment's state");
    assert_eq!(file(), at_leave);
    assert!(!String::from_utf8(file()).unwrap().contains("NEXT_"), "nothing of the next folder");
    writer.close();
    rig.close();
}

// ───────────────────── The Review panel's Rejected count: listed on a thread of its own ─────────────────────

/// A lister for the rows: each listing waits for the row's go, then answers the count the row has set for the
/// folder by then. It notes the thread of every listing. The wait has a bound ([`GATE_BOUND`]): a change that puts
/// the listing on the row's own thread must turn the row red, not leave it waiting for a go only it can send.
struct HeldLister {
    go: std::sync::mpsc::Sender<()>,
    counts: Arc<Mutex<HashMap<PathBuf, usize>>>,
    threads: Arc<Mutex<Vec<std::thread::ThreadId>>>,
    /// The listings that have reached the gate (each holds it until its go, or for [`GATE_BOUND`] at most).
    at_gate: Arc<std::sync::atomic::AtomicUsize>,
}

impl HeldLister {
    fn counter() -> (HeldLister, crate::delete_recover::RejectedCounter) {
        let (go, gate) = std::sync::mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let counts: Arc<Mutex<HashMap<PathBuf, usize>>> = Default::default();
        let threads: Arc<Mutex<Vec<std::thread::ThreadId>>> = Default::default();
        let at_gate: Arc<std::sync::atomic::AtomicUsize> = Default::default();
        let (counts_l, threads_l, at_gate_l) = (counts.clone(), threads.clone(), at_gate.clone());
        let counter = crate::delete_recover::RejectedCounter::with_runner(Box::new(move |dir| {
            threads_l.lock().unwrap().push(std::thread::current().id());
            {
                let gate = gate.lock().unwrap();
                at_gate_l.fetch_add(1, Ordering::SeqCst);
                let _ = gate.recv_timeout(GATE_BOUND);
            }
            counts_l.lock().unwrap().get(dir).copied().unwrap_or(0)
        }));
        (HeldLister { go, counts, threads, at_gate }, counter)
    }

    fn holds(&self, dir: &str, count: usize) {
        self.counts.lock().unwrap().insert(PathBuf::from(dir), count);
    }

    fn listings(&self) -> usize {
        self.threads.lock().unwrap().len()
    }

    fn at_gate(&self) -> usize {
        self.at_gate.load(Ordering::SeqCst)
    }
}

/// Step the count, a millisecond apart, until it shows something; five seconds at most.
fn shown_next(counter: &crate::delete_recover::RejectedCounter, on_screen: &str) -> usize {
    let limit = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(count) = counter.step(on_screen, false) { return count; }
        assert!(Instant::now() < limit, "no count came in");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// THE REVIEW PANEL OPENS WITHOUT LISTING A FOLDER ON THE INTERFACE THREAD. The step that asks for the count comes
/// back while the lister has not answered; every listing ran on another thread; the count is shown on the tick its
/// answer is found.
/// FALSIFIER: in `RejectedCounter::ask` list the folder there (`(self.shared.run)(..)` on the caller, the answer
/// pushed to `found`): the listing is the test's own thread's, and the step stays in the lister.
/// FALSIFIER: in `RejectedCounter::step` ask without the check for no folder (`if false {` in place of
/// `if on_screen.is_empty() {`): "no listing with no folder open".
#[test]
fn the_review_panel_opens_without_listing_a_folder_on_the_interface_thread() {
    let (lister, counter) = HeldLister::counter();
    lister.holds("A", 3);
    assert_eq!(counter.step("A", true), Some(0), "no count is known for the folder yet: none is shown, and the step is back");
    // The go comes after that check: a listing let go before it can answer inside the very step that asked.
    lister.go.send(()).unwrap();
    assert_eq!(shown_next(&counter, "A"), 3);
    let me = std::thread::current().id();
    let threads = lister.threads.lock().unwrap().clone();
    assert!(!threads.is_empty() && threads.iter().all(|thread| *thread != me), "every listing on a thread of its own");
    // With no folder open nothing is listed at all (a listing notes its thread as it starts: one gets the time to).
    assert_eq!(counter.step("", true), Some(0));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(lister.listings(), 1, "no listing with no folder open");
}

/// A SLOW REJECTED FOLDER DOES NOT HOLD A PICTURE BACK. The lister does not answer: 300 ticks of the step all come
/// back at once, and the panel shows the last count known for that folder from the ask on. Another folder, with no
/// count known, shows none while its own listing is out, never the first folder's number; an answer that comes in
/// for a folder that is no longer on screen is not shown, and is what that folder shows at once when the person is
/// back.
/// FALSIFIER: in `RejectedCounter::step` wait for the folder's listing after asking (sleep while `listing` holds
/// the folder, three seconds at most): the step that asks comes back with the count, not at once (the row's first
/// check), and against the lister that does not answer it stays its three seconds.
#[test]
fn a_slow_rejected_folder_does_not_hold_a_picture_back() {
    let (lister, counter) = HeldLister::counter();
    lister.holds("A", 7);
    assert_eq!(counter.step("A", true), Some(0));
    lister.go.send(()).unwrap(); // after the check, as in the row above
    assert_eq!(shown_next(&counter, "A"), 7);
    // The panel opens again; the drive does not answer.
    lister.holds("A", 9);
    let start = Instant::now();
    assert_eq!(counter.step("A", true), Some(7), "the folder's last known count shows from the ask on");
    assert!((0..300).all(|_| counter.step("A", false).is_none()), "nothing new to show while the answer is out");
    if cfg!(windows) {
        assert!(start.elapsed() < Duration::from_secs(1), "301 ticks against a lister that does not answer took {:?}", start.elapsed());
    }
    // The person opens another folder: no count of its own is known, so none is shown. (A's second listing holds the
    // lister's gate before B is asked for (for `GATE_BOUND` at most), so the row's next go is A's: the two listings
    // wait at one gate. Waited
    // for at the gate itself, never timed: a listing notes its thread before it takes the gate.)
    let limit = Instant::now() + Duration::from_secs(5);
    while lister.at_gate() < 2 {
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(1));
    }
    lister.holds("B", 4);
    assert_eq!(counter.step("B", true), Some(0), "never the other folder's 7");
    // A's answer comes in while B is on screen: not shown.
    lister.go.send(()).unwrap();
    let limit = Instant::now() + Duration::from_secs(5);
    while lister.listings() < 3 { // A's first, A's second, B's
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(1));
    }
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(counter.step("B", false), None, "an answer for a folder that is not on screen");
    lister.go.send(()).unwrap();
    assert_eq!(shown_next(&counter, "B"), 4);
    // A's answer of 9 came in while B was on screen; a tick takes it in. Waited for a tick at a time: A's listing
    // thread puts its answer in after it lets go of the gate, so B's answer can be shown first.
    let limit = Instant::now() + Duration::from_secs(5);
    while counter.known("A") != Some(9) {
        assert!(Instant::now() < limit, "A's answer never came in");
        assert_eq!(counter.step("B", false), None, "an answer for a folder that is not on screen");
        std::thread::sleep(Duration::from_millis(1));
    }
    // Back in A with the drive still slow: A's own last known count, the one that came in meanwhile, at once.
    lister.holds("A", 11);
    assert_eq!(counter.step("A", true), Some(9), "A's own count is put back on screen, never B's 4");
    lister.go.send(()).unwrap();
    assert_eq!(shown_next(&counter, "A"), 11);
}

/// BACK IN A FOLDER SEEN BEFORE, ITS OWN REJECTED COUNT SHOWS AT ONCE, NEVER THE FOLDER BEFORE'S. Folder A holds
/// 300, folder B holds 2; the person goes back to A while A's new listing is slow. The window (which keeps the last
/// count a step gave it, as `rejected_count` does) shows 300 in the tick of the ask and through every tick after
/// it, never B's 2; and the same the other way round.
/// FALSIFIER: in `RejectedCounter::step` show nothing new for a folder whose count is known
/// (`known.get(on_screen).is_none().then_some(0)`): the window keeps B's 2 for A.
#[test]
fn back_in_a_folder_its_own_rejected_count_shows_never_the_folder_befores() {
    let (lister, counter) = HeldLister::counter();
    let window = Cell::new(usize::MAX);
    let step = |on_screen: &str, wanted: bool| {
        if let Some(count) = counter.step(on_screen, wanted) {
            window.set(count);
        }
    };
    let until = |on_screen: &str, count: usize| {
        let limit = Instant::now() + Duration::from_secs(5);
        while window.get() != count {
            assert!(Instant::now() < limit, "{on_screen} never showed {count}");
            step(on_screen, false);
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    lister.holds("A", 300);
    lister.holds("B", 2);
    lister.go.send(()).unwrap();
    step("A", true);
    until("A", 300);
    step("B", true);
    assert_eq!(window.get(), 0, "B is not counted yet: none, never A's 300");
    lister.go.send(()).unwrap(); // after the check: a listing let go before it can answer inside the step that asked
    until("B", 2);
    // Back to A; the drive does not answer.
    step("A", true);
    assert_eq!(window.get(), 300, "A's own count in the tick of the ask");
    for _ in 0..300 {
        step("A", false);
        assert_eq!(window.get(), 300);
    }
    // And to B, with A's and B's listings still out.
    step("B", true);
    assert_eq!(window.get(), 2, "B's own count, never A's 300");
}

/// THE EMPTY CONFIRM NEVER OPENS ON A COUNT OLDER THAN ITS OWN OPENING. Files come into ./Rejected after the last
/// count and nothing asks for a new one; the person presses Empty: `read_now` lists the folder on the caller's
/// thread and answers the new number at once. With a listing of the folder still out (it read the folder before
/// the confirm opened), no older count follows the fresh one: that listing runs once more before it answers; and an
/// older answer that was already in is dropped.
/// FALSIFIER: in `RejectedCounter::read_now` answer the last known count in place of the listing: the confirm leads
/// with 2. Leave a listing that is out as it is (the `again` left out): its older 300 follows the fresh 305. Leave
/// the answers already in (`found` not taken): the older 305 follows the fresh 310.
#[test]
fn the_empty_confirm_reads_its_count_when_it_opens() {
    let me = std::thread::current().id();
    let counts: Arc<Mutex<HashMap<PathBuf, usize>>> = Default::default();
    let listings = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (go, gate) = std::sync::mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let (counts_l, listings_l) = (counts.clone(), listings.clone());
    // A lister that reads the folder as it begins; on a thread of its own it then takes as long as the row lets it.
    let counter = crate::delete_recover::RejectedCounter::with_runner(Box::new(move |dir| {
        let count = counts_l.lock().unwrap().get(dir).copied().unwrap_or(0);
        listings_l.fetch_add(1, Ordering::SeqCst);
        if std::thread::current().id() != me {
            let _ = gate.lock().unwrap().recv_timeout(GATE_BOUND);
        }
        count
    }));
    let holds = |count: usize| { counts.lock().unwrap().insert(PathBuf::from("A"), count); };
    let listed = |times: usize| {
        let limit = Instant::now() + Duration::from_secs(5);
        while listings.load(Ordering::SeqCst) < times {
            assert!(Instant::now() < limit, "listing {times} never began");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    holds(2);
    assert_eq!(counter.step("A", true), Some(0));
    go.send(()).unwrap(); // after the check: a listing let go before it can answer inside the step that asked
    assert_eq!(shown_next(&counter, "A"), 2);
    // Files come in; nothing asks. The confirm opens.
    holds(300);
    assert_eq!(counter.read_now("A"), 300, "the confirm leads with the folder as it is now");
    assert_eq!(listings.load(Ordering::SeqCst), 2, "one listing, on this thread, with no wait");
    assert_eq!(counter.read_now(""), 0, "no folder open: nothing is listed");
    assert_eq!(listings.load(Ordering::SeqCst), 2);
    // A listing is out (it read 300); more files come in; the confirm opens.
    assert_eq!(counter.step("A", true), Some(300));
    listed(3);
    holds(305);
    assert_eq!(counter.read_now("A"), 305);
    go.send(()).unwrap(); // the older listing comes back
    let limit = Instant::now() + Duration::from_secs(5);
    while listings.load(Ordering::SeqCst) < 5 {
        assert!(Instant::now() < limit, "the listing that was out lists once more");
        if let Some(count) = counter.step("A", false) {
            assert_eq!(count, 305, "an older count followed the confirm's own");
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    go.send(()).unwrap();
    assert_eq!(shown_next(&counter, "A"), 305);
    // An answer is already in (305) when the confirm opens on 310: it is dropped.
    go.send(()).unwrap();
    assert_eq!(counter.step("A", true), Some(305));
    listed(6);
    std::thread::sleep(Duration::from_millis(50)); // the listing has answered: its count waits for the next tick
    holds(310);
    assert_eq!(counter.read_now("A"), 310);
    assert_eq!(counter.step("A", false), None, "the older answer that was already in is not shown");
}

/// A COUNT ASKED FOR WHILE A LISTING RUNS IS LISTED AGAIN: the count shown after a file operation is the folder as
/// the operation left it, never a listing that began before it ended. One thread lists the folder twice; the first
/// listing's number is never shown.
/// FALSIFIER: in `RejectedCounter::ask` leave a running listing as it is (return without setting `again`): the
/// count shown is the listing's from before the operation.
#[test]
fn a_count_asked_for_while_a_listing_runs_is_listed_again() {
    let (lister, counter) = HeldLister::counter();
    lister.holds("A", 5);
    assert_eq!(counter.step("A", true), Some(0));
    let limit = Instant::now() + Duration::from_secs(5);
    while lister.listings() < 1 {
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(1));
    }
    // A file operation ends while that listing is out: the folder now holds 2, and the count is asked for again.
    assert_eq!(counter.step("A", true), Some(0));
    lister.go.send(()).unwrap();
    while lister.listings() < 2 {
        assert!(Instant::now() < limit, "the folder is listed again");
        std::thread::sleep(Duration::from_millis(1));
    }
    lister.holds("A", 2);
    assert_eq!(counter.step("A", false), None, "the first listing's answer is not shown");
    lister.go.send(()).unwrap();
    assert_eq!(shown_next(&counter, "A"), 2);
    assert_eq!(lister.listings(), 2);
}

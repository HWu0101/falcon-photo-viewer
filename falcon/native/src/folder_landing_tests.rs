//! A folder's list landing on the interface thread (lag round, brief LAG8): a sort pick, the Date taken landing and
//! a folder open's landing (`apply_scan`), with the REAL folder-opening actions (`Actions::new`) on the testing
//! backend's window. The rig builds every state `apply_scan` touches the way `main` builds it.

use super::*;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize};

pub(super) struct Rig {
    app: MainWindow,
    pub(super) actions: Actions,
    scans: Scans,
    pub(super) memory: FolderMemory,
    pub(super) rereads: Reread,
    pub(super) shots: Arc<Mutex<identity::LiveList>>,
    pub(super) folders: Rc<folder_table::FolderTable>,
    pub(super) current: Rc<RefCell<usize>>,
    cur_atomic: Arc<AtomicUsize>,
    pub(super) review: Rc<review_store::ReviewStore>,
    pub(super) select: Rc<review_selection::State>,
    // The stores a landing lets go of (brief LANDING: `folder_leaving_tests.rs` fills them as a long visit leaves them).
    pub(super) l2: Rc<RefCell<L2Store>>,
    pub(super) film: Rc<Film>,
    pub(super) fast: Rc<FastTier>,
    detail: Rc<DetailTier>,
    detail_epoch: Arc<AtomicU64>,
    detail_dim: Arc<AtomicU32>,
    scrub_dim: Arc<AtomicU32>,
    output: Arc<AtomicU32>,
    raw: Arc<AtomicBool>,
    parked_done: Rc<RefCell<Vec<support::UploadDone>>>,
    rot: Rc<RotState>,
    roi: Rc<RoiZoom>,
    undo: Rc<RefCell<UndoRedo>>,
    navigation: navigation::State,
    comparison: comparison::State,
    library_opening: Rc<RefCell<library_open::OpenSession>>,
    roll: Rc<RefCell<roll_view::RollView>>,
    notices: Rc<operation_notices::State>,
    // Kept alive: the actions' closures hold clones, and the workers' channels must not close.
    _keep: Box<dyn std::any::Any>,
}

impl Rig {
    pub(super) fn new() -> Self {
        Self::with_roll(|_, _| {})
    }

    fn with_roll(configure: impl FnOnce(&MainWindow, &mut roll_view::RollView)) -> Self {
        // An optimised build (the measurement's times) has no element debug info, which `boot` checks for.
        #[cfg(debug_assertions)]
        let app = crate::test_rig::boot(1600.0, 1000.0);
        #[cfg(not(debug_assertions))]
        let app = crate::test_rig::window(1600.0, 1000.0);
        let boot = Settings::default();
        let folders = Rc::new(folder_table::FolderTable::new());
        let landing = folders.row().land_list((&[], &identity::ShotIndex::default()), &[]);
        let shots: Arc<Mutex<identity::LiveList>> =
            Arc::new(Mutex::new(identity::LiveList::new(Arc::new(Vec::new()), landing.index.clone())));
        let meta = Rc::new(meta::PerShotMeta::new(0));
        let memory = FolderMemory::new(&boot, "", 0);
        let current = Rc::new(RefCell::new(0usize));
        let len_atomic = Arc::new(AtomicUsize::new(0));
        let cur_atomic = Arc::new(AtomicUsize::new(0));
        let undo_stack: Rc<RefCell<UndoRedo>> = Rc::new(RefCell::new(UndoRedo::default()));
        let file_history = Rc::new(RefCell::new(support::FileHistory::default()));
        let file_queue = file_queue::FileQueue::new();
        let sel_status_slot = Arc::new(Mutex::new(None::<support::OpResult>));
        let act_seq = Rc::new(Cell::new(0u64));
        let applying_rotations = Arc::new(AtomicBool::new(false));
        let rot: Rc<RotState> = Rc::new(RotState::in_table(false, folders.clone()));
        let review = Rc::new(review_store::ReviewStore::new(folders.clone()));
        review.install(landing.index, Vec::new(), Vec::new());
        let fast = Rc::new(FastTier::new());
        let l2: Rc<RefCell<L2Store>> = Rc::new(RefCell::new(L2Store::new(1 << 30, 16 << 30)));
        let detail = Rc::new(DetailTier::new());
        let parked_done: Rc<RefCell<Vec<support::UploadDone>>> = Rc::new(RefCell::new(Vec::new()));
        let roi = Rc::new(RoiZoom::new());
        let film = Rc::new(Film::new());
        let cloud_retry = Rc::new(RefCell::new(HashMap::new()));
        let now = Instant::now();
        let navigation = navigation::State::new(now, now, now, now, now);
        let comparison = comparison::State::new();
        navigation.attach_prime_jump(&app, &current, &cur_atomic, &fast, &shots, &comparison);
        navigation.attach_view(Rc::new(view::ViewReset {
            compare: comparison.compare.clone(), pan_carry: navigation.pan_carry.clone(), shown: Rc::default(),
            last_seen: navigation.last_seen.clone(), blur_key: Rc::default(), last_film_key: Rc::default(),
            film_pos: Rc::default(), film_base: Rc::default(), film_follow: Rc::new(Cell::new(true)), film_target: Rc::default(),
            film_dragging: Rc::default(), scrubbing: navigation.scrubbing.clone(), nav_dir: navigation.nav_dir.clone(),
        }));
        let (wb_req_tx, _wb_req_rx) = channel();
        let (_wb_res_tx, wb_res_rx) = channel();
        let (exif_req_tx, _exif_req_rx) = channel();
        let (_exif_res_tx, exif_res_rx) = channel();
        let (dims_req_tx, _dims_req_rx) = channel();
        let photo_details = photo_details::State::new(&app, &boot, &shots, &meta,
            photo_details::Workers { wb_req_tx, wb_res_rx, exif_req_tx, exif_res_rx, dims_req_tx });
        let selection = Rc::new(review_selection::State::default());
        let notices = Rc::new(operation_notices::State::new());
        let delete_recover = delete_recover::State::new();
        let library_opening = Rc::new(RefCell::new(library_open::OpenSession::new(Arc::new(|| {}))));
        let (upload_job_tx, _upload_job_rx) = std::sync::mpsc::sync_channel::<support::UploadJob>(4);
        let library = library_bridge::State::new(&app, &upload_job_tx, &Arc::new(AtomicU32::new(0)), &film, &Arc::new(AtomicBool::new(false)));
        let roll = library.roll.clone();
        configure(&app, &mut roll.borrow_mut());
        let scans = Scans::new(false);
        let rereads = Reread::new();
        let flush_old = outgoing_flush(&app, &shots, &review, &folders, &rot, &undo_stack, memory.generation());
        let detail_epoch = Arc::new(AtomicU64::new(0));
        let detail_dim = Arc::new(AtomicU32::new(2560));
        let scrub_dim = Arc::new(AtomicU32::new(2048));
        let output = Arc::new(AtomicU32::new(0));
        let raw = Arc::new(AtomicBool::new(false));
        let actions = Actions::new(&app, &memory, &scans, &rereads, flush_old, Startup {
            scrub_dim: &scrub_dim, detail_epoch: &detail_epoch, detail_dim: &detail_dim, output: &output, raw: &raw,
            shots: &shots, folders: &folders, current: &current, len_atomic: &len_atomic, cur_atomic: &cur_atomic,
            undo_stack: &undo_stack, file_history: &file_history, file_queue: &file_queue, sel_status_slot: &sel_status_slot,
            act_seq: &act_seq, applying_rotations: &applying_rotations, rot: &rot, review: &review, fast: &fast, l2: &l2,
            detail: &detail, parked_done: &parked_done, meta: &meta, roi: &roi, film: &film, cloud_retry: &cloud_retry,
            navigation: &navigation, comparison: &comparison, photo_details: &photo_details, selection: &selection,
            notices: &notices, delete_recover: &delete_recover, library_opening: &library_opening, roll: &roll,
        });
        let (l2_kept, film_kept, fast_kept) = (l2.clone(), film.clone(), fast.clone());
        let keep: Box<dyn std::any::Any> = Box::new((
            (_wb_req_rx, _wb_res_tx, _exif_req_rx, _exif_res_tx, _dims_req_rx, _upload_job_rx, library),
            (meta, len_atomic, file_history, file_queue, sel_status_slot, act_seq, applying_rotations),
            (fast, l2, cloud_retry, photo_details, delete_recover),
            film,
        ));
        Self { app, actions, memory,
            scans,
            rereads, shots, folders, current, cur_atomic, review, select: selection,
            l2: l2_kept, film: film_kept, fast: fast_kept, detail, detail_epoch, detail_dim, scrub_dim, output, raw,
            parked_done, rot, roi, undo: undo_stack,
            navigation, comparison, library_opening, roll, notices, _keep: keep }
    }

    pub(super) fn list(&self) -> Arc<Vec<Shot>> {
        self.shots.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(super) fn on(&self) -> String {
        self.list()[*self.current.borrow()].name.clone()
    }
}

#[cfg(windows)]
#[test]
fn cloud_folder_explicit_scan_enters_once_and_keeps_the_photo_online_only() {
    check_cloud_opens(true);
}

#[cfg(windows)]
#[test]
fn cloud_folder_disabled_keeps_all_explicit_paths_on_the_ordinary_listing() {
    OPEN_PLATFORM.set(Platform::OtherUnix);
    check_cloud_opens(false);
}

#[cfg(windows)]
fn check_cloud_opens(allowed: bool) {
    use falcon_decode::walk::guard_entries_under;
    let scratch = cloud_fixture();
    let folder = scratch.root.join("shown");
    let rig = Rig::new();
    // The row, picker, drop, typed path, pins and recent items all hand over the same
    // path. Drive the actual resolver and both scan workers, then the file route.
    let wait = |ready: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !ready() {
            assert!(Instant::now() < deadline, "cloud folder scan did not finish");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    for (i, path) in [folder.clone(), folder.clone(), folder.join("online.jpg")].into_iter().enumerate() {
        (rig.actions.begin_reload)(path);
        wait(&|| rig.scans.resolved_open.lock().unwrap().is_some());
        let resolved = rig.scans.resolved_open.lock().unwrap().take().unwrap();
        (rig.actions.begin_resolved)(resolved);
        wait(&|| rig.scans.scan_done.lock().unwrap().is_some());
        let done = rig.scans.scan_done.lock().unwrap().take().unwrap();
        assert_eq!(guard_entries_under(&scratch.root), if allowed { i + 1 } else { 0 });
        assert!(!done.scan_err && done.shots.len() == 1 && done.shots[0].cloud_placeholder);
        assert_eq!(done.dir, folder);
        (rig.actions.apply_scan)(done);
    }
}

#[path = "one_selection_tests.rs"]
mod one_selection_tests;

#[path = "folder_flight_tests.rs"]
mod folder_flight_tests;
pub(crate) use folder_flight_tests::{round245_detail_decoded, round248_zoom_event, ZoomEvent};

fn overview_compare_landing(compare: bool, both_pinned: bool, destination: usize) {
    let rig = Rig::new();
    let app = &rig.app;
    let mut open = rig.library_opening.borrow_mut();
    *open = library_open::OpenSession::for_counter_test();
    let source = library_open::tests::snapshot(vec![500; 24]);
    open.open_at_rank(source.clone(), 0).unwrap();
    let wait = |open: &mut library_open::OpenSession| {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(ready) = open.poll_with_holds(None, support::LandingHolds::from_window(app)) {
                break ready;
            }
            assert!(Instant::now() < end, "overview window did not arrive");
            std::thread::yield_now();
        }
    };
    let first = wait(&mut open);
    drop(open);
    (rig.actions.apply_scan)(first.into_scan());
    let cmp = &rig.comparison;
    cmp.compare.set(compare);
    app.set_compare(compare);
    cmp.cmp_a_idx.set(0);
    cmp.cmp_b_idx.set(1);
    app.set_cmp_focus(0);
    app.set_pin_a(true);
    app.set_pin_b(both_pinned);
    app.set_sort_open(true);
    let (allowed, refuse) = cmp.bind_navigation(app, &Rc::default(), &Rc::default());
    if allowed() {
        let mut open = rig.library_opening.borrow_mut();
        let half = cmp.overview_half(app);
        let index = rig.review.index();
        let other = half.and_then(|half| index.id_at(cmp.half_index(1 - half)));
        let local = open.overview_jump(destination, &index, other);
        if let Some(local) = local {
            drop(open);
            crate::sort_overview::jump_photo(app, cmp, &rig.navigation, &rig.current, local, half);
        } else {
            let ready = wait(&mut open);
            assert_eq!(open.far_landing(&ready), Some(false));
            let ready = if let Some(half) = half {
                open.keep_overview_partner(ready, half, other).expect("the first window keeps the pinned photo")
            } else {
                ready
            };
            let start = ready.start;
            drop(open);
            (rig.actions.apply_scan)(ready.into_scan());
            (rig.navigation.prime_jump())(start);
        }
    } else {
        refuse();
        assert!(!rig.library_opening.borrow().overview_waiting());
    }
    let open = rig.library_opening.borrow();
    let index = rig.review.index();
    let key_at = |slot| index.id_at(slot).and_then(|id| open.photo(id));
    let key = |rank| Some(source.order.photos[rank]);
    assert_eq!(cmp.compare.get(), compare, "the far jump must keep Compare open with the pinned photo");
    if compare {
        assert_eq!(key_at(cmp.cmp_a_idx.get()), key(0), "the pinned half must keep its photo");
        assert_eq!(key_at(cmp.cmp_b_idx.get()), key(if both_pinned { 1 } else { destination }));
        assert_eq!(app.get_cmp_focus(), i32::from(!both_pinned));
    }
    assert_eq!(key_at(*rig.current.borrow()), key(if both_pinned { 0 } else { destination }));
}

/// Falsifier: prepare the destination alone and the real landing replaces the pinned half.
#[test]
fn overview_landing_far_compare_keeps_the_pinned_photo() {
    overview_compare_landing(true, false, 11_000);
}

#[test]
fn overview_landing_far_single_photo_keeps_the_existing_jump() {
    overview_compare_landing(false, false, 11_000);
}

#[test]
fn overview_landing_refuses_near_and_far_places_with_both_pins() {
    for destination in [30, 11_000] {
        overview_compare_landing(true, true, destination);
    }
}

fn compare_reread_land(rig: &Rig, dir: &Path) {
    file_queue::ask_on_return(&Cell::new(Some(false)), Some(true), dir.to_str().unwrap(), &rig.rereads.reread);
    let mut reread = rig.rereads.reread.borrow_mut();
    let gen = rig.memory.generation().load(Ordering::Relaxed);
    let ticket = reread.start(gen, 0).unwrap();
    let library = library_open::member(dir);
    let input = file_queue::ListingInput {
        review_on_return: (ticket.returning && library.is_none())
            .then(|| crate::review_return::ReturnCheck::for_row(&rig.folders.row(), dir)),
        library, live: rig.list(),
        live_sort: None, sort_lru: Vec::new(), sort_cap: 0, inline_dates: false,
    };
    let listed = file_queue::run_listing(dir, input, falcon_decode::scan_folder_with_metadata);
    *ticket.arrived.lock().unwrap() = Some(listed);
    let row = rig.folders.row();
    let file_queue::Acceptance::Land(mut done, _) = reread.accept(gen, 0, row.listing_stamps.borrow().as_ref(), false, || false)
        else { panic!("the generated edit must produce a changed listing"); };
    drop(reread);
    done.land_by_photo = Some(support::Named::default());
    (rig.actions.apply_scan)(*done);
}

#[test]
fn reread_review_changed_listing_merges_before_saving_the_outgoing_row() {
    let rig = Rig::new();
    let dir = std::env::temp_dir().join(format!("falcon-return-merge-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join(support::SELECTION_FILE);
    std::fs::write(dir.join("a.jpg"), []).unwrap();
    std::fs::write(&file, br#"{"photos":{"a":{"rating":1}}}"#).unwrap();
    (rig.actions.apply_scan)(open_scan(&dir, 1));
    let id = rig.review.id_at(0).unwrap();
    rig.review.edit(id, &|r| review_store::Review { rating: 5, ..r }).unwrap();

    // A second window marked both the old photo and a new arrival while this one was away.
    std::fs::write(dir.join("b.jpg"), []).unwrap();
    std::fs::write(&file, br#"{"photos":{"a":{"flag":true,"rating":3},"b":{"reject":true,"rating":4}},
        "rotations":{"a":1},"resume_shot":"b"}"#).unwrap();
    compare_reread_land(&rig, &dir);

    let saved = support::parse_selection(&std::fs::read(&file).unwrap()).unwrap();
    assert!(saved.photos["a"].flag, "the outgoing save must include the outside pick");
    assert_eq!(saved.photos["a"].rating, 5, "our unsaved rating wins just its own field");
    assert!(saved.photos["b"].reject);
    assert_eq!(saved.photos["b"].rating, 4);
    assert_eq!(saved.rotations["a"], 1);
    assert_eq!(rig.on(), "a");
    let at = |name| rig.list().iter().position(|s| s.name == name).unwrap();
    assert_eq!(rig.review.id_at(at("a")), Some(id));
    assert_eq!(rig.review.rating_at(at("a")), 5);
    assert_eq!(rig.review.marks_at(at("a")), crate::MARK_FLAG);
    assert_eq!(rig.rot.delta_of(at("a")), 1);
    assert_eq!(rig.review.rating_at(at("b")), 4);
    assert_eq!(rig.review.marks_at(at("b")), crate::MARK_REJECT);

    // This time all changes are outside. Neither the landing nor leaving the folder
    // should rewrite the file or send the other window's stars to a sidecar.
    rig.app.set_xmp_sync(true);
    let outside = br#"{"photos":{"a":{"rating":2},"b":{"flag":true}},"resume_shot":"a"}"#;
    std::fs::write(&file, outside).unwrap();
    std::fs::remove_file(dir.join("b.jpg")).unwrap();
    compare_reread_land(&rig, &dir);
    assert_eq!(rig.review.rating_at(0), 2);
    assert_eq!(rig.review.marks_at(0), 0);
    assert_eq!(rig.rot.delta_of(0), 0);
    assert!(rig.folders.row().leftovers.borrow()["b"].flag);
    outgoing_flush(&rig.app, &rig.shots, &rig.review, &rig.folders, &rig.rot, &rig.undo, rig.memory.generation())();
    assert_eq!(std::fs::read(&file).unwrap(), outside);
    assert!(!falcon_decode::sidecar_path_for(&dir.join("a.jpg"), false).exists());
    std::fs::remove_dir_all(dir).unwrap();
}

fn unreadable_review(tag: &str) -> (Rig, PathBuf) {
    let dir = generated_folder_for(tag, 2);
    std::fs::File::create(dir.join(support::SELECTION_FILE)).unwrap()
        .set_len(support::SELECTION_MAX_BYTES + 1).unwrap();
    let rig = Rig::new();
    let id = support::begin_explicit_scan(&rig.scans.scan_id, &rig.scans.scan_done);
    (rig.actions.apply_scan)(open_scan(&dir, id));
    assert!(support::review_data_unresolved(&dir));
    (rig, dir)
}

/// Run the resolver and the ordinary opening worker, including the current-request check.
fn open_after_edit(rig: &Rig, path: PathBuf) {
    let wait = |ready: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ready() {
            assert!(Instant::now() < deadline, "opening worker did not finish");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    (rig.actions.begin_reload)(path);
    wait(&|| rig.scans.resolved_open.lock().unwrap().is_some());
    let resolved = rig.scans.resolved_open.lock().unwrap().take().unwrap();
    let listed = resolved.target.is_ok();
    (rig.actions.begin_resolved)(resolved);
    if listed {
        wait(&|| rig.scans.scan_done.lock().unwrap().is_some());
        land_open_scan_slots(&rig.scans, false, &*rig.actions.apply_scan);
    }
}

/// Falsifier: skip unresolved rows or trust the flush clock, which also counts panel and resume changes.
#[test]
fn unreadable_review_close_waits_only_for_real_edits() {
    let (rig, dir) = unreadable_review("unread-close");
    let row = rig.folders.row();
    let poll = |dirty| library_persistence::SaveState::default().with_photo(&row, &rig.review, dirty);
    row.attrs.borrow_mut().resume_shot = Some(rig.on());
    assert_eq!(poll(true).outstanding(), 0);
    let id = rig.review.id_at(0).unwrap();
    rig.review.edit(id, &|r| review_store::Review { rating: 5, ..r }).unwrap();
    let latch = Cell::new(false);
    assert!(poll(true).defer_close(&latch), "the first close must wait even before a flush");
    outgoing_flush(&rig.app, &rig.shots, &rig.review, &rig.folders, &rig.rot, &rig.undo, rig.memory.generation())();
    let saves = poll(false);
    assert_eq!(saves.failed.as_slice(), std::slice::from_ref(&dir));
    assert_eq!(saves.outstanding(), 1);
    assert!(!saves.defer_close(&latch), "a repeat still closes");
    rig.review.edit(id, &|_| Default::default()).unwrap();
    assert_eq!(poll(true).outstanding(), 0, "the rating was removed");
    rig.rot.load_rotations(&BTreeMap::from([(rig.on(), 1)]), &rig.list());
    assert_eq!(poll(false).outstanding(), 1, "a turn alone is an edit");
    support::note_review_load(&dir, support::ReviewLoad::Absent);
}

/// Falsifier: swap on the first scan result, accept an older answer, or clear the live mark on Stay.
#[test]
fn unreadable_review_switch_waits_for_leave_and_keeps_the_original_file() {
    let (rig, dir) = unreadable_review("unread-switch");
    let other = generated_folder_for("unread-destination", 1);
    let file = dir.join(support::SELECTION_FILE);
    let id = rig.review.id_at(0).unwrap();
    rig.review.edit(id, &|r| review_store::Review { mark: MARK_REJECT, ..r }).unwrap();
    open_after_edit(&rig, other.join("missing.jpg"));
    assert_eq!(rig.app.get_confirm_kind(), 0);
    let mut failed = open_scan(&other, support::begin_explicit_scan(&rig.scans.scan_id, &rig.scans.scan_done));
    failed.scan_err = true;
    (rig.actions.apply_scan)(failed);
    assert_eq!(rig.app.get_confirm_kind(), 0);
    assert_eq!(rig.review.id_at(0), Some(id));
    open_after_edit(&rig, other.join("IMG_00000.jpg"));
    assert_ne!(rig.app.get_confirm_kind(), 0, "ask before replacing the edited folder");
    rig.app.invoke_confirm_answer(0);
    assert!(!rig.app.get_scanning());
    assert_eq!(rig.review.id_at(0), Some(id));
    assert_eq!(rig.review.marks_at(0), MARK_REJECT);
    open_after_edit(&rig, other.clone());
    support::begin_explicit_scan(&rig.scans.scan_id, &rig.scans.scan_done);
    rig.app.invoke_confirm_answer(1);
    assert_eq!(rig.review.id_at(0), Some(id), "the previous answer cannot authorize a new request");
    // A prepared combined list can also replace the photo folder.
    prepare_combined_leave(&rig);
    rig.app.invoke_confirm_answer(0);
    assert!(!roll_open::open_taken());
    assert_eq!(rig.review.marks_at(0), MARK_REJECT);
    open_after_edit(&rig, other.clone());
    rig.app.invoke_confirm_answer(1);
    assert_eq!(rig.memory.open_folder.borrow().as_ref(), Some(&other));
    assert_eq!(std::fs::metadata(file).unwrap().len(), support::SELECTION_MAX_BYTES + 1);
    support::note_review_load(&dir, support::ReviewLoad::Absent);
}

fn prepare_combined_leave(rig: &Rig) {
    *rig.library_opening.borrow_mut() = library_open::OpenSession::for_counter_test();
    library_open::bind(&rig.library_opening);
    let open = roll_open::wire(&rig.app, &rig.roll, Box::new(library_open::open_at_rank));
    open(library_open::tests::snapshot(vec![1, 1]), 0);
    let deadline = Instant::now() + Duration::from_secs(10);
    let ready = loop {
        if let Some(ready) = rig.library_opening.borrow_mut().poll(None) { break ready; }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    };
    (rig.actions.apply_scan)(ready.into_scan());
    assert_eq!(rig.app.get_confirm_kind(), confirm_dialog::ConfirmKind::LeaveFolder as i32);
    assert!(roll_open::open_taken());
}

#[test]
fn unreadable_review_replaced_question_stays_and_releases_the_combined_list() {
    use confirm_dialog::ConfirmKind;
    let (rig, dir) = unreadable_review("unread-replaced");
    let id = rig.review.id_at(0).unwrap();
    rig.review.edit(id, &|r| review_store::Review { mark: MARK_REJECT, ..r }).unwrap();
    prepare_combined_leave(&rig);
    // Library export finishes counting after the Leave question opened.
    let dialog = crate::test_rig::confirm_state();
    dialog.tell_library_collide(1, "1 of 2 already exists");
    confirm_dialog::ask(&rig.app, &dialog, ConfirmKind::ExportCollide);
    crate::test_rig::confirm_step(&rig.app);
    assert_eq!(rig.app.get_confirm_kind(), ConfirmKind::ExportCollide as i32);
    assert!(!roll_open::open_taken(), "the old click cannot carry over to the next list");
    assert!(!rig.library_opening.borrow().active());
    rig.app.invoke_leave_folder_answer(true);
    assert_eq!(rig.review.id_at(0), Some(id));
    assert_eq!(rig.review.marks_at(0), MARK_REJECT);
    support::note_review_load(&dir, support::ReviewLoad::Absent);
}

#[test]
fn unreadable_review_failed_back_cannot_claim_a_later_open() {
    let (rig, dir) = unreadable_review("unread-back");
    let other = generated_folder_for("unread-back-target", 1);
    let id = rig.review.id_at(0).unwrap();
    rig.review.edit(id, &|r| review_store::Review { rating: 4, ..r }).unwrap();
    let target = front_nav::Place::front(&other, 12.0);
    let request = support::begin_explicit_scan(&rig.scans.scan_id, &rig.scans.scan_done);
    {
        let mut front = rig.memory.front.borrow_mut();
        front.history.see(target.clone());
        front.history.see(front_nav::Place::photo(&dir, None));
        front.history.go(false).unwrap();
        front.resolved(request, front_nav::Trip { restore: Some(target.scroll), folder: Some(other.clone()), ..Default::default() });
    }
    let mut failed = open_scan(&other, request);
    failed.scan_err = true;
    (rig.actions.apply_scan)(failed);
    let mut front = rig.memory.front.borrow_mut();
    front.history.see(target);
    assert!(!front.history.can_forward(), "the next visit is a fresh open, not the failed Back");
    support::note_review_load(&dir, support::ReviewLoad::Absent);
}

/// Falsifier: a successful reopen starts fresh or the outgoing save overwrites the recovered flags.
#[test]
fn unreadable_review_reopen_merges_our_rating_with_recovered_marks() {
    let (rig, dir) = unreadable_review("unread-retry");
    let file = dir.join(support::SELECTION_FILE);
    let id = rig.review.id_at(0).unwrap();
    rig.review.edit(id, &|r| review_store::Review { rating: 5, ..r }).unwrap();
    open_after_edit(&rig, dir.join("IMG_00001.jpg"));
    assert_eq!(rig.on(), "IMG_00001");
    assert_eq!(rig.review.rating_at(0), 5);
    assert!(support::review_data_unresolved(&dir));
    std::fs::write(&file, br#"{"photos":{"IMG_00000":{"rating":2,"flag":true},"gone":{"reject":true}}}"#).unwrap();
    open_after_edit(&rig, dir.clone());
    assert_eq!(rig.app.get_confirm_kind(), 0);
    assert!(!support::review_data_unresolved(&dir));
    assert_eq!(rig.review.rating_at(0), 5);
    assert_eq!(rig.review.marks_at(0), MARK_FLAG);
    outgoing_flush(&rig.app, &rig.shots, &rig.review, &rig.folders, &rig.rot, &rig.undo, rig.memory.generation())();
    let saved = support::parse_selection(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(saved.photos["IMG_00000"].rating, 5);
    assert!(saved.photos["IMG_00000"].flag && saved.photos["gone"].reject);
}

fn set_compare_pair(rig: &Rig, a: usize, b: usize) {
    rig.comparison.compare.set(true);
    rig.comparison.cmp_a_idx.set(a);
    rig.comparison.cmp_b_idx.set(b);
    rig.app.set_compare(true);
    rig.app.set_cmp_focus(0);
    rig.app.set_pin_a(true);
    rig.app.set_pin_b(false);
}

/// Falsifier: refresh around the focused half alone, so the other half loses its own neighbours.
#[test]
fn compare_reread_lands_on_the_missing_photos_own_neighbour() {
    let rig = Rig::new();
    library_open::bind(&rig.library_opening);
    let root = generated_folder_for("compare-reread-library", 0).join("R");
    let source = library_open::tests::snapshot_in(root, vec![500; 24]);
    let kept = source.order.photos[0];
    let removed = source.order.photos[11_000];
    let next = source.order.photos[11_001];
    let member = &source.folders[&removed.folder];
    std::fs::create_dir_all(&*member.path).unwrap();
    for shot in member.record.shots(&member.path) {
        std::fs::write(shot.jpg.unwrap(), []).unwrap();
    }
    let wait = |current| {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(ready) = rig.library_opening.borrow_mut().poll_with_holds(current, Default::default()) { break ready; }
            assert!(Instant::now() < end, "the changed Library window did not arrive");
            std::thread::yield_now();
        }
    };
    *rig.library_opening.borrow_mut() = library_open::OpenSession::for_counter_test();
    rig.library_opening.borrow_mut().open_with_partner(source.clone(), 0, Some(removed)).unwrap();
    let first = wait(None);
    let b = first.prepared.keys.iter().position(|&key| key == removed).unwrap();
    (rig.actions.apply_scan)(first.into_scan());
    assert!(library_open::seam().is_some());
    set_compare_pair(&rig, 0, b);
    std::fs::remove_file(member.record.shot(&member.path, removed.row as usize).jpg.unwrap()).unwrap();
    compare_reread_land(&rig, &member.path);
    let ready = wait(Some(kept));
    (rig.actions.apply_scan)(ready.into_scan());
    let open = rig.library_opening.borrow();
    let index = rig.review.index();
    let photo = |slot| index.id_at(slot).and_then(|id| open.photo(id));
    assert_eq!(photo(rig.comparison.cmp_a_idx.get()), Some(kept));
    assert_eq!(photo(rig.comparison.cmp_b_idx.get()), Some(next), "the changed half takes its own next photo");
}

/// Falsifier: leave a successful change to a compared photo silent.
#[test]
fn compare_reread_announces_each_external_removal_once() {
    let rig = Rig::new();
    let dir = generated_folder_for("compare-reread-notice", 5);
    for i in [0, 4] {
        std::fs::write(dir.join(format!("IMG_{i:05}.jpg")), []).unwrap();
    }
    (rig.actions.apply_scan)(open_scan(&dir, 1));
    set_compare_pair(&rig, 0, 1);
    std::fs::remove_file(dir.join("IMG_00000.jpg")).unwrap();
    compare_reread_land(&rig, &dir);
    let count = || rig.notices.pending.borrow().iter().filter(|entry| entry.text == "IMG_00000 is removed by another program").count();
    assert_eq!(count(), 1, "one notification names the missing photo");
    std::fs::remove_file(dir.join("IMG_00004.jpg")).unwrap();
    compare_reread_land(&rig, &dir);
    assert_eq!(count(), 1, "a later landing does not repeat the notification");
}

/// F31.1: an Export sheet not yet pressed belongs to the folder it was opened over. Its Export reads the folder on screen
/// at the press (`transfers::export_web`; over the Library the roll that follows it), so a sheet left open across a drop
/// or an outside open would export the new folder. A same-folder rescan keeps the sheet; another folder's landing closes
/// it, through the editor's own Cancel when a preset draft is open.
/// Falsifier: drop the `export_editor::invalidate_sheet` call after `reset_transient_ui` in `apply_scan` and the sheet
/// stays open over the new folder.
#[test]
fn export_sheet_closes_when_another_folder_lands() {
    let rig = Rig::new();
    let app = &rig.app;
    let (a, b) = (generated_folder_for("export-sheet-a", 3), generated_folder_for("export-sheet-b", 3));
    let cancels = Rc::new(Cell::new(0));
    let counted = cancels.clone();
    app.on_export_editor_cancel(move || counted.set(counted.get() + 1));
    (rig.actions.apply_scan)(open_scan(&a, 1));
    app.set_export_open(true);
    app.set_export_mode(0);
    (rig.actions.apply_scan)(open_scan(&a, 0));
    assert!(app.get_export_open(), "a rescan of the same folder keeps the sheet");
    (rig.actions.apply_scan)(open_scan(&b, 2));
    assert!(!app.get_export_open(), "another folder's landing closes the sheet opened over the first");
    assert_eq!(cancels.get(), 0, "the list mode has no draft to revert");
    // The preset editor with its font picker open: the draft is reverted by the editor's Cancel.
    app.set_export_open(true);
    app.set_export_mode(1);
    app.set_wm_font_open(true);
    (rig.actions.apply_scan)(open_scan(&a, 3));
    assert!(!app.get_export_open() && !app.get_wm_font_open());
    assert_eq!(cancels.get(), 1, "the unsaved preset draft goes through the editor's Cancel");
}

/// One uncompressed, eight-bit grayscale TIFF strip, written entirely from the test pixels.
fn write_tiff(path: &Path, pixels: &[u8]) {
    write_tiff_strip(path, pixels.len() as u32, pixels);
}

fn write_tiff_strip(path: &Path, width: u32, pixels: &[u8]) {
    let byte_count = pixels.len() as u32;
    let height = byte_count / width;
    assert_eq!(width * height, byte_count);
    let tags = [(256u16, 4u16, width), (257, 4, height), (258, 3, 8), (259, 3, 1), (262, 3, 1),
        (273, 4, 8 + 2 + 9 * 12 + 4), (277, 3, 1), (278, 4, height), (279, 4, byte_count)];
    let mut file = b"II\x2a\0\x08\0\0\0".to_vec();
    file.extend((tags.len() as u16).to_le_bytes());
    for (tag, kind, value) in tags {
        file.extend(tag.to_le_bytes());
        file.extend(kind.to_le_bytes());
        file.extend(1u32.to_le_bytes());
        file.extend(value.to_le_bytes());
    }
    file.extend(0u32.to_le_bytes());
    file.extend(pixels);
    std::fs::write(path, file).unwrap();
}

/// Exercise the same-folder landing with a real scanner split, its ordinary sorted
/// neighbour, and an overwrite. The decoded image handle identifies the completed work in each store.
#[test]
fn ready_tiff_reread_matches_pixels_independently_of_its_review_name() {
    let rig = Rig::new();
    let dir = std::env::temp_dir().join(format!("falcon-ready-tiff-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let source = dir.join("scene.tif");
    write_tiff(&source, &[17, 83]);
    (rig.actions.apply_scan)(open_scan(&dir, 1));
    let id = identity::live_id(0).unwrap();
    let shot = rig.list()[0].clone();
    let frame = std::thread::spawn(move || falcon_decode::browse_frame_rgba(&shot, 2048, true, falcon_decode::Lane::Fast).unwrap()).join().unwrap();
    assert_eq!((frame.w, frame.h), (2, 1));
    let img = slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        &frame.rgba, frame.w, frame.h));
    rig.fast.cache.borrow_mut().insert(0, tick::FastEntry {
        rendition: Default::default(), img: img.clone(), w: 2, h: 1, blur: Arc::from([]),
        bw: 0, bh: 0, dim: 2048, turns: 0,
    });
    rig.detail.cache.borrow_mut().insert(0, (img.clone(), 2, 1));
    rig.film.thumbs.borrow_mut().insert(0, (img.clone(), support::cm_bake_key(rig.app.get_output_gamut())));
    rig.roi.src.borrow_mut().insert(0, (200, 100));
    rig.roi.tiles.borrow_mut().push(RoiTile { format: Default::default(), timing: None, id, u0: 0.25, v0: 0.,
        u1: 0.75, v1: 1., src_long: 200, img: img.clone(), bytes: 8, turns: 0 });
    support::push_undo(&rig.undo, 1, id, 2, 0);
    for (filename, same_name) in [("another.jpg", true), ("scene.jpg", false)] {
        jpeg_encoder::Encoder::new(std::fs::File::create(dir.join(filename)).unwrap(), 90)
            .encode(&[87, 12, 198], 1, 1, jpeg_encoder::ColorType::Rgb).unwrap();
        compare_reread_land(&rig, &dir);
        let at = rig.list().iter().position(|s| s.jpg.as_ref() == Some(&source)).unwrap();
        assert_eq!(*rig.current.borrow(), at);
        assert_eq!(rig.on() == "scene", same_name);
        assert_eq!(rig.fast.cache.borrow().get(&at).map(|e| &e.img), Some(&img), "{filename}: browsing picture");
        assert_eq!(rig.detail.cache.borrow()[&at].0, img);
        assert_eq!(rig.film.thumbs.borrow()[&at].0, img);
        assert_eq!(rig.roi.src.borrow()[&at], (200, 100));
        assert_eq!(rig.undo.borrow().undo.len(), usize::from(same_name));
        let tiles = rig.roi.kept_tiles.take();
        assert!(tiles.iter().any(|t| t.id == id && t.img == img && (t.u0, t.u1) == (0.25, 0.75)));
        rig.roi.tiles.replace(tiles);
    }
    write_tiff(&source, &[22, 33, 45]);
    compare_reread_land(&rig, &dir);
    assert!(rig.fast.cache.borrow().is_empty() && rig.detail.cache.borrow().is_empty());
    assert!(rig.film.thumbs.borrow().is_empty() && rig.roi.kept_tiles.borrow().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn ready_tiff_provisional_stages_compare_each_new_version() {
    for changed_at in [None, Some(0), Some(1), Some(2)] {
        let rig = Rig::new();
        let dir = std::env::temp_dir().join(format!("falcon-ready-stages-{}-{changed_at:?}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let source = dir.join("scene.tif");
        write_tiff(&source, &[33]);
        let ahead = dir.join("ahead.jpg");
        std::fs::write(&ahead, [0xff, 0xd8, 0xff]).unwrap();
        let mut catalogue = falcon_decode::FolderCatalogue::read(&dir, || false).unwrap();
        for stage in 0..3 {
            if stage > 0 && changed_at == Some(stage) { write_tiff(&source, &[55, 88]); }
            let mut done = open_scan(&dir, 1);
            // Use the same catalogue at each worker boundary, just as a real open does.
            done.shots = match stage {
                0 => vec![catalogue.requested_shot(&source, || false).unwrap().unwrap()],
                1 => catalogue.scan_batch(&[ahead.clone(), source.clone()], || false).unwrap().unwrap().shots,
                _ => {
                    let full = catalogue.finish(|| false).unwrap();
                    done.changed_sources = full.changed_sources;
                    done.stamps = Some(support::listing_stamps(full.metadata));
                    full.shots
                }
            };
            done.ratings.resize(done.shots.len(), 0);
            done.marks.resize(done.shots.len(), 0);
            let at = done.shots.iter().position(|s| s.jpg.as_ref() == Some(&source)).unwrap();
            done.start = at;
            done.partial = stage < 2;
            if done.partial {
                done.land = Some(at);
                done.stamps = None;
                // Some(0) models an opening worker unable to obtain the first file stamp.
                if stage != 0 || changed_at != Some(0) {
                    done.ahead = provisional_pictures(&done.shots, &mut HashSet::new());
                }
            }
            (rig.actions.apply_scan)(done);
            if stage > 0 {
                let kept = rig.film.thumbs.borrow().contains_key(&at);
                let invalidated = changed_at == Some(stage) || stage == 1 && changed_at == Some(0)
                    || stage == 2 && changed_at == Some(1);
                assert_eq!(kept, !invalidated, "stage {stage}, changed at {changed_at:?}");
            }
            rig.film.thumbs.borrow_mut().insert(at, (slint::Image::default(), support::cm_bake_key(rig.app.get_output_gamut())));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn ready_tiff_changed_profile_and_invalidation_refuse_old_pixels() {
    let rig = Rig::new();
    let dir = std::env::temp_dir().join(format!("falcon-ready-controls-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let source = dir.join("scene.tif");
    write_tiff(&source, &[17, 31]);
    (rig.actions.apply_scan)(open_scan(&dir, 1));
    rig.app.set_output_gamut(4);
    let cm = support::cm_bake_key(rig.app.get_output_gamut());
    let other_profile = support::cm_bake_key_of(4, falcon_color::custom_profile_gen().wrapping_add(1));
    rig.fast.cache.borrow_mut().insert(0, tick::FastEntry {
        rendition: Default::default(), img: slint::Image::default(), w: 1, h: 1,
        blur: Arc::from([]), bw: 0, bh: 0, dim: 128, turns: 0,
    });
    rig.detail.cache.borrow_mut().insert(0, (slint::Image::default(), 2, 1));
    (rig.actions.apply_scan)(open_scan(&dir, 0));
    assert!(rig.fast.cache.borrow().is_empty(), "the new browsing size needs its own picture");
    assert_eq!(rig.detail.cache.borrow().len(), 1, "only the browsing size changed");
    for case in ["profile", "invalidated", "role", "sidecar"] {
        rig.film.thumbs.borrow_mut().insert(0, (slint::Image::default(), if case == "profile" { other_profile } else { cm }));
        if case == "role" { std::fs::write(dir.join("scene.dng"), [0; 32]).unwrap(); }
        if case == "sidecar" { std::fs::write(falcon_decode::sidecar_path_for(&source, false), b"xmp").unwrap(); }
        let mut next = open_scan(&dir, 0);
        if case == "invalidated" { next.changed_sources.insert(source.clone()); }
        (rig.actions.apply_scan)(next);
        assert!(rig.film.thumbs.borrow().is_empty(), "{case}");
        if case == "invalidated" {
            // Work completed after the invalidation belongs to the incoming version.
            rig.film.thumbs.borrow_mut().insert(0, (slint::Image::default(), cm));
            (rig.actions.apply_scan)(open_scan(&dir, 0));
            assert!(rig.film.thumbs.borrow().contains_key(&0), "the new work survives the next compatible listing");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// What the open's worker hands the landing for a plain folder (`begin_resolved`'s worker, its final stage): the
/// listing, the review read and the sort, with every tenth photo given three stars and every seventh a pick, as a
/// culled folder's review file gives them.
pub(super) fn open_scan(dir: &Path, id: u64) -> ScanDone {
    let warn = Mutex::new(None);
    let review_st = review_data_state(dir);
    let review_stamp = crate::review_peek::return_stamp(dir).ok();
    let had_file = review_data_present(review_st, dir);
    let (sel_map, rotations, attrs, from_ledger, review_load) = support::load_selection_through_ledger(review_st, dir, &warn);
    let (method, desc) = resolve_sort_spec(attrs.sort.as_deref(), &[], &dir.display().to_string(), 10);
    let (scan, front_page) = finish_open(falcon_decode::FolderCatalogue::read(dir, || false).expect("lists"), || false).expect("lists");
    let mut shots = scan.shots;
    sort_scanned_shots(&mut shots, method, desc, &sel_map, &scan.metadata);
    let (mut rv, mut mv) = apply_selection(&sel_map, &shots);
    if !had_file {
        for i in 0..shots.len() {
            if i % 10 == 0 { rv[i] = 3; }
            if i % 7 == 0 { mv[i] = 1; }
        }
    }
    let extra = selection_leftover(sel_map, &shots);
    let ahead = support::WorkedAhead { tile_plan: Some((shots.len(), support::plan_from_shots(&shots))), ..Default::default() };
    ScanDone { ahead, review_origin: crate::review_return::Origin::Open(review_stamp), changed_sources: HashSet::new(), stamps: Some(support::listing_stamps(scan.metadata)),
        partial: false, pending_edges: (false, false), source_order: Vec::new(), id, dir: dir.to_path_buf(), shots, ratings: rv, marks: mv, start: 0, land: None,
        land_by_photo: None, extra, rotations, attrs, had_file, from_ledger, identity: None, manifest: None, sort: (method, desc), front_page, scan_err: false,
        scan_denied: false, unlisted_target: None, review_load, taken_pass: None, delete_asks: Some(false), reread_moves: None, member_listing: None, library: None }
}

/// A folder of `n` generated files (16 to 1000 bytes, never a photo), made once and kept between runs.
pub(super) fn generated_folder(n: usize) -> PathBuf {
    generated_folder_for("landing", n)
}

/// [`generated_folder`] of its own for one test (`tag`), so tests running at once never share one.
pub(super) fn generated_folder_for(tag: &str, n: usize) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("falcon_lag8_{tag}_{n}"));
    let done = dir.join(".complete");
    if !done.exists() {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..n {
            std::fs::write(dir.join(format!("IMG_{i:05}.jpg")), vec![1u8; 16 + (i * 7919) % 997]).unwrap();
        }
        std::fs::write(&done, b"").unwrap();
    }
    // A new visit: no review file from a run before.
    for f in ["falcon_review_data.json", "falcon.cache"] {
        let _ = std::fs::remove_file(dir.join(f));
    }
    dir
}

fn laps<R>(work: impl FnOnce() -> R) -> (R, Duration, Vec<(&'static str, Duration)>) {
    LAPS.with(|l| *l.borrow_mut() = Some((Instant::now(), Vec::new())));
    let began = Instant::now();
    let r = work();
    let took = began.elapsed();
    let laps = LAPS.with(|l| l.borrow_mut().take()).map(|(_, v)| v).unwrap_or_default();
    (r, took, laps)
}

fn say(what: &str, took: Duration, laps: &[(&'static str, Duration)]) {
    let mut parts: Vec<_> = laps.iter().filter(|(_, d)| d.as_micros() >= 300).map(|(n, d)| format!("{n}={:.1}", d.as_secs_f64() * 1e3)).collect();
    if parts.is_empty() { parts.push("-".into()); }
    eprintln!("LAG8 {what}: {:.1} ms [{}]", took.as_secs_f64() * 1e3, parts.join(" "));
}

impl Rig {
    /// What `order_again` reads from the list on screen to start an order.
    pub(super) fn order_input(&self, dir: &Path, sort: (support::SortMethod, bool)) -> resort::ResortInput {
        let stamps = self.folders.row().listing_stamps.borrow().clone().expect("a whole listing landed");
        let written = crate::library_saving::rotations::own_writes_in(dir);
        resort::ResortInput { dir: dir.to_path_buf(), live: self.list(), ratings: self.review.ratings().to_vec(), stamps, written, sort, gen: 0, on_its_own: false }
    }

    /// What the tick does with an order that arrived (`sort_and_list`).
    pub(super) fn land_order(&self, dir: &Path, ordered: resort::Ordered, sort: (support::SortMethod, bool)) {
        let row = self.folders.row();
        let manifest = row.export_manifest.borrow_mut().take();
        let done = support::order_scan(dir.to_path_buf(), ordered, sort, row.listing_stamps.borrow().clone(), row.attrs.borrow().clone(),
            row.had_file.get(), manifest, row.review_load.get());
        drop(row);
        (self.actions.apply_scan)(done);
    }
}

/// The pick as `apply_pick` makes it for an ordinary sort: the folder's memory and the root's live sort.
fn pick(rig: &Rig, dir: &Path, method: support::SortMethod, desc: bool) {
    let spec = encode_sort_spec(method, desc);
    let row = rig.folders.row();
    support::remember_sort(10, row.had_file.get(), &mut row.attrs.borrow_mut(), &mut rig.memory.sort_lru.borrow_mut(), &dir.display().to_string(), spec);
    rig.rereads.reread.borrow_mut().choose_root_sort(dir.to_path_buf(), (method, desc), false);
}

/// MEASUREMENT (run by name, `--ignored`): the interface thread's time for a folder open's landing, each sort pick and
/// a Date taken landing, at 300, 5000 and 45000 generated photos, with each part's share.
#[test]
#[ignore]
fn measure_landings() {
    use support::SortMethod::*;
    let sizes: Vec<usize> = std::env::var("LAG8_SIZES").ok().map(|s| s.split(',').filter_map(|n| n.parse().ok()).collect()).unwrap_or(vec![300, 5000, 45000]);
    for n in sizes {
        let dir = generated_folder(n);
        let rig = Rig::new();
        let done = open_scan(&dir, 1);
        let ((), took, l) = laps(|| (rig.actions.apply_scan)(done));
        say(&format!("n={n} open landing (apply_scan)"), took, &l);
        // A second open of another state: the same folder again as a new visit is not one; open it twice to warm.
        *rig.current.borrow_mut() = n / 2;
        for (method, desc) in [(Name, true), (Modified, false), (Created, false), (Size, false), (Kind, false), (Rating, true), (Name, false), (Taken, false)] {
            pick(&rig, &dir, method, desc);
            let on = rig.on();
            let (input, took_start) = { let at = Instant::now(); let input = rig.order_input(&dir, (method, desc)); (input, at.elapsed()) };
            let at = Instant::now();
            let ordered = resort::order(&input, at);
            let worker = at.elapsed();
            let ((), took, l) = laps(|| rig.land_order(&dir, ordered, (method, desc)));
            say(&format!("n={n} sort pick {method:?} desc={desc}: start {:.2} ms, worker {:.1} ms, landing", took_start.as_secs_f64() * 1e3, worker.as_secs_f64() * 1e3), took, &l);
            assert_eq!(rig.on(), on, "the photo on screen stays");
        }
    }
}

// ── lag8, item 17: the order-only re-sort ─────────────────────────────────────────────────────────────────────────

const ALL_SORTS: [(support::SortMethod, bool); 14] = {
    use support::SortMethod::*;
    [(Name, false), (Name, true), (Taken, false), (Taken, true), (Modified, false), (Modified, true), (Created, false),
     (Created, true), (Size, false), (Size, true), (Kind, false), (Kind, true), (Rating, false), (Rating, true)]
};

/// A rig with `n` generated photos open, landed as an open lands, standing on the photo at `at`.
fn opened(tag: &str, n: usize, at: usize) -> (Rig, PathBuf) {
    let dir = generated_folder_for(tag, n);
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&dir, 1));
    *rig.current.borrow_mut() = at;
    (rig, dir)
}

/// Each photo's stars and mark, by name, from the review store as it is now.
fn review_by_name(rig: &Rig) -> BTreeMap<String, (i32, u8)> {
    let list = rig.list();
    list.iter().enumerate().map(|(i, s)| (s.name.clone(), (rig.review.rating_at(i), rig.review.marks_at(i)))).collect()
}

fn selected_names(rig: &Rig) -> BTreeSet<String> {
    let list = rig.list();
    rig.select.select_set.borrow().indices_sorted().into_iter().map(|i| list[i].name.clone()).collect()
}

/// The order a fresh listing of `dir` gets for `sort`, as the open and the old sort pick made it: the listing's
/// own order, sorted with the live stars.
fn listed_order(rig: &Rig, dir: &Path, sort: (support::SortMethod, bool)) -> Vec<String> {
    let (scan, _) = finish_open(falcon_decode::FolderCatalogue::read(dir, || false).expect("lists"), || false).expect("lists");
    let list = rig.list();
    let sel = support::selection_map(&list, &rig.review.ratings(), &rig.review.marks());
    let mut shots = scan.shots;
    sort_scanned_shots(&mut shots, sort.0, sort.1, &sel, &scan.metadata);
    shots.iter().map(|s| s.name.clone()).collect()
}

/// Wait for the worker's order, as the tick's acceptance does, at most ten seconds. `held`: what a landing that
/// arrives on its own waits for is open.
fn arrived(resort: &mut resort::Resort, rig: &Rig, gen: u64, on_screen: bool, held: bool) -> resort::ResortLanding {
    arrived_waiting(resort, rig, gen, on_screen, |own| own && held)
}

fn arrived_waiting(resort: &mut resort::Resort, rig: &Rig, gen: u64, on_screen: bool, held: impl FnOnce(bool) -> bool) -> resort::ResortLanding {
    let until = Instant::now() + Duration::from_secs(10);
    while resort.working() && !resort.has_arrived() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(1));
    }
    resort.accept(gen, &rig.list(), |_| on_screen, held)
}

fn names_of(shots: &[Shot]) -> Vec<String> {
    shots.iter().map(|s| s.name.clone()).collect()
}

/// "A sort pick lists no folder": the folder is moved away before the order is made, and every sort still
/// orders every photo, exactly as a fresh listing sorted the same way would (ties in the listing's order).
/// FALSIFIER: order from a listing of the folder (`FolderCatalogue::read`) in `order_known` (nothing is
/// there to list), or drop its first sort by name (the ties follow the order on screen, not the listing's).
#[test]
fn a_sort_pick_lists_no_folder_and_orders_as_a_listing_would() {
    let (rig, dir) = opened("asplnfaoaalw", 240, 7);
    for sort in ALL_SORTS {
        let expected = listed_order(&rig, &dir, sort);
        let input = rig.order_input(&dir, sort);
        let away = dir.with_extension("away");
        std::fs::rename(&dir, &away).unwrap();
        let ordered = resort::order(&input, Instant::now());
        std::fs::rename(&away, &dir).unwrap();
        assert_eq!(names_of(&ordered.shots), expected, "{sort:?}: the order a listing gives");
        assert!(ordered.shots.iter().enumerate().all(|(i, s)| s.id == i), "{sort:?}: ids are places, as a listing's");
        rig.land_order(&dir, ordered, sort);
    }
}

/// "The photo on screen is the same photo after every sort, with its marks and the selection", and the
/// counter's place is the photo's new place.
/// FALSIFIER: land the order at its start (`order_scan` with `land_by_photo: None`), or carry the stars by
/// place instead of by name.
#[test]
fn the_photo_on_screen_is_the_same_photo_after_every_sort_with_its_marks_and_the_selection() {
    let (rig, dir) = opened("tpositspaeswimats", 240, 101);
    for i in [3, 50, 101, 199] {
        rig.select.select_set.borrow_mut().toggle(i);
    }
    let photo = rig.on();
    let review = review_by_name(&rig);
    let selected = selected_names(&rig);
    assert_eq!(selected.len(), 4);
    for sort in ALL_SORTS {
        let input = rig.order_input(&dir, sort);
        rig.land_order(&dir, resort::order(&input, Instant::now()), sort);
        assert_eq!(rig.on(), photo, "{sort:?}: the same photo on screen");
        assert_eq!(rig.list().iter().position(|s| s.name == photo), Some(*rig.current.borrow()), "{sort:?}: the counter's place");
        assert_eq!(review_by_name(&rig), review, "{sort:?}: every photo keeps its stars and its mark");
        assert_eq!(selected_names(&rig), selected, "{sort:?}: the selection stays on its photos");
    }
}

/// In between, an arrow key: the order lands on the photo the person is on when it lands, not the one at the pick.
/// FALSIFIER: land on the photo named at the pick (`order_scan` naming `input.live[current]`).
#[test]
fn an_arrow_key_between_the_pick_and_the_landing_keeps_the_photo_it_reached() {
    let (rig, dir) = opened("aakbtpatlktpir", 120, 40);
    let sort = (support::SortMethod::Size, true);
    let input = rig.order_input(&dir, sort);
    *rig.current.borrow_mut() += 1;
    let reached = rig.on();
    rig.land_order(&dir, resort::order(&input, Instant::now()), sort);
    assert_eq!(rig.on(), reached);
}

/// In between, a click on a tile far away: the same rule, the photo clicked is the photo landed on.
/// FALSIFIER: as the arrow key's.
#[test]
fn a_tile_click_between_the_pick_and_the_landing_keeps_the_photo_clicked() {
    let (rig, dir) = opened("atcbtpatlktpc", 120, 40);
    let sort = (support::SortMethod::Modified, true);
    let input = rig.order_input(&dir, sort);
    *rig.current.borrow_mut() = 117;
    let clicked = rig.on();
    rig.land_order(&dir, resort::order(&input, Instant::now()), sort);
    assert_eq!(rig.on(), clicked);
}

/// In between, a rating in a Rating order: the new star counts, so the photo sorts among its new equals, and
/// keeps the star.
/// FALSIFIER: an order with no names to sort again by (`source_order` empty in `resort::order`).
#[test]
fn a_rating_between_the_pick_and_the_landing_sorts_by_the_new_star() {
    let (rig, dir) = opened("arbtpatlsbtns", 120, 40);
    let sort = (support::SortMethod::Rating, true);
    let input = rig.order_input(&dir, sort);
    let at = (0..rig.list().len()).find(|&i| rig.review.rating_at(i) == 0).unwrap();
    let rated = rig.list()[at].name.clone();
    let id = rig.review.id_at(at).unwrap();
    rig.review.edit(id, &|r| review_store::Review { rating: 5, ..r });
    rig.land_order(&dir, resort::order(&input, Instant::now()), sort);
    let list = rig.list();
    let place = list.iter().position(|s| s.name == rated).unwrap();
    assert_eq!(rig.review.rating_at(place), 5, "the star stays");
    assert_eq!(place, 0, "the only five-star photo leads a highest-first order");
}

/// In between, a delete: its take-out lands first, so the order on its way is of a list that is gone. It is
/// made again from the list on screen, and the deleted photo never comes back.
/// FALSIFIER: land an order whose generation is older (`Resort::accept` without its generation check).
#[test]
fn a_delete_between_the_pick_and_the_landing_orders_the_list_again() {
    let (rig, dir) = opened("adbtpatlotla", 120, 40);
    let sort = (support::SortMethod::Size, false);
    let gen = rig.memory.generation();
    let mut input = rig.order_input(&dir, sort);
    input.gen = gen.load(Ordering::Relaxed);
    let mut resort = resort::Resort::default();
    resort.start(input, None);
    let list = rig.list();
    let gone = list[40].clone();
    let row = rig.folders.row();
    let take_out = support::take_out_scan(&list, &[(40, gone.clone())], dir.clone(), row.listing_stamps.borrow().as_ref(), row.attrs.borrow().clone(),
        row.had_file.get(), None, support::AppliedScan { sort: (support::SortMethod::Name, false), review_load: row.review_load.get() });
    drop(row);
    (rig.actions.apply_scan)(take_out);
    let now = gen.load(Ordering::Relaxed);
    match arrived(&mut resort, &rig, now, true, false) {
        resort::ResortLanding::Again { sort: again, .. } => {
            assert_eq!(again, sort);
            let mut input = rig.order_input(&dir, again);
            input.gen = now;
            rig.land_order(&dir, resort::order(&input, Instant::now()), again);
        }
        _ => panic!("an order of the list before the delete must be made again"),
    }
    assert_eq!(rig.list().len(), 119);
    assert!(rig.list().iter().all(|s| s.name != gone.name), "the deleted photo doesn't come back");
}

/// In between, a second sort pick: the first order never lands, the second does.
/// FALSIFIER: `Resort::start` keeping the order already on its way instead of replacing it.
#[test]
fn a_second_sort_pick_between_the_pick_and_the_landing_lands_only_the_second() {
    let (rig, dir) = opened("asspbtpatllots", 120, 40);
    let mut resort = resort::Resort::default();
    resort.start(rig.order_input(&dir, (support::SortMethod::Name, true)), None);
    resort.start(rig.order_input(&dir, (support::SortMethod::Size, false)), None);
    match arrived(&mut resort, &rig, 0, true, false) {
        resort::ResortLanding::Land { sort, .. } => assert_eq!(sort, (support::SortMethod::Size, false)),
        _ => panic!("the second pick lands"),
    }
    assert!(!resort.working(), "and nothing else is on its way");
}

/// In between, a folder open: when the order arrives its folder is no longer the one on screen (the tick's
/// `on_screen` says no), so it is dropped and nothing lands.
/// FALSIFIER: `Resort::accept` without asking whether its folder is still on screen.
#[test]
fn an_order_whose_folder_is_no_longer_on_screen_is_dropped() {
    let (rig, dir) = opened("afobtpatldto", 120, 40);
    let mut resort = resort::Resort::default();
    resort.start(rig.order_input(&dir, (support::SortMethod::Size, false)), None);
    assert!(matches!(arrived(&mut resort, &rig, 0, false, false), resort::ResortLanding::Nothing));
    assert!(!resort.working(), "nothing is left on its way");
}

/// In between, Falcon closing: the order writes nothing, so dropping it with its thread still working leaves
/// the folder exactly as it was.
/// FALSIFIER: an order that saves the folder's review file (`falcon_review_data.json` appears).
#[test]
fn quitting_between_the_pick_and_the_landing_writes_nothing() {
    let (rig, dir) = opened("qbtpatlwn", 240, 40);
    let files = || { let mut f: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect(); f.sort(); f };
    let before = files();
    let mut resort = resort::Resort::default();
    resort.start(rig.order_input(&dir, (support::SortMethod::Created, true)), None);
    drop(resort);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(files(), before);
}

/// The Date taken read's landing arrives on its own: it waits while something it would close is open, and
/// lands when that is closed.
/// FALSIFIER: `Resort::accept` landing an order that arrives on its own without asking `held`.
#[test]
fn the_date_taken_landing_waits_for_what_it_would_close() {
    let (rig, dir) = opened("tdtlwfwiwc", 120, 40);
    let mut resort = resort::Resort::default();
    let mut input = rig.order_input(&dir, (support::SortMethod::Taken, false));
    input.on_its_own = true;
    resort.start(input, None);
    assert!(matches!(arrived(&mut resort, &rig, 0, true, true), resort::ResortLanding::Nothing));
    assert!(resort.working(), "still waiting");
    assert!(matches!(arrived(&mut resort, &rig, 0, true, false), resort::ResortLanding::Land { .. }));
}
// ── lag8, item 18: a folder open's landing ───────────────────────────────────────────────────────────────────────

/// A folder of `n` generated files under other names than [`generated_folder`]'s, so its badges differ.
fn other_folder(n: usize) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("falcon_lag8_other_{n}"));
    let done = dir.join(".complete");
    if !done.exists() {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..n {
            std::fs::write(dir.join(format!("trip{}_v{}_{:04}.jpg", i % 3, i % 2, i)), vec![2u8; 20 + i % 50]).unwrap();
        }
        std::fs::write(&done, b"").unwrap();
    }
    for f in ["falcon_review_data.json", "falcon.cache"] {
        let _ = std::fs::remove_file(dir.join(f));
    }
    dir
}

/// "Nothing of the old folder shows on the new folder's first picture": after the one landing of another
/// folder, every per-folder thing the first picture can show is the new folder's: its photos, their stars and
/// marks, the number badges' plan, no selection, the photo it opens on, the XMP journal's names.
/// FALSIFIER: don't install the open worker's badge plan in `apply_scan` (the new row keeps the plan of no
/// photos it was made with), or keep the old folder's selection.
#[test]
fn nothing_of_the_old_folder_shows_on_the_new_folders_first_picture() {
    let (rig, _) = opened("notoffsotnffp", 200, 120);
    for i in [5, 120, 180] {
        rig.select.select_set.borrow_mut().toggle(i);
    }
    let b = other_folder(90);
    let done = open_scan(&b, 2);
    let (names, ratings, marks) = (names_of(&done.shots), done.ratings.clone(), done.marks.clone());
    (rig.actions.apply_scan)(done);
    let list = rig.list();
    assert_eq!(names_of(&list), names, "the new folder's photos");
    assert_eq!(&*rig.review.ratings(), &ratings[..], "their stars");
    assert_eq!(&*rig.review.marks(), &marks[..], "their marks");
    assert_eq!(*rig.current.borrow(), 0, "the photo it opens on");
    assert!(rig.select.select_set.borrow().is_empty(), "no selection from the folder left");
    let row = rig.folders.row();
    assert_eq!(row.tile_plan.borrow().len(), support::plan_from_shots(&list).len(), "the new folder's badges");
    assert!(!support::plan_from_shots(&list).is_empty(), "a plan that shows");
    let journal = row.xmp_journal.borrow();
    assert!(journal.len() == list.len() && list.iter().all(|s| journal.contains_key(&s.name)), "the XMP journal names the new photos only");
}

/// An open's result lands whole in the one call the tick makes when it arrives, as it did before the badge plan
/// moved to the open's worker: nothing of it waits for a later tick. (It counts no ticks and no time.)
/// FALSIFIER: leave any part of the swap for a following tick (the list, the stars or the photo it opens on are
/// still the old folder's after the call).
#[test]
fn a_folder_opens_result_lands_whole_in_the_one_call() {
    let (rig, _) = opened("tfponofltst", 200, 120);
    let b = other_folder(90);
    let done = open_scan(&b, 2);
    let names = names_of(&done.shots);
    let start = done.start;
    (rig.actions.apply_scan)(done);
    assert_eq!(names_of(&rig.list()), names);
    assert_eq!(*rig.current.borrow(), start);
    assert_eq!(rig.review.ratings().len(), names.len());
}

// ── lag8 fixes (2 December 2026): an order from a snapshot never lands over a list that changed meanwhile ──────────

/// Fix 1: a sort picked before Apply rotations starts does not land while Apply writes (its landing would move the
/// generation, and Apply's later photos would be dropped with their turns still in the journal). It lands when
/// Apply has ended.
/// FALSIFIER: `every_order_waits` without Apply's flag.
#[test]
fn an_order_waits_while_apply_rotations_writes_and_lands_after() {
    let (rig, dir) = opened("aowwarwala", 120, 40);
    let applying = AtomicBool::new(true);
    let history = support::FileHistory::default();
    let mut resort = resort::Resort::default();
    resort.start(rig.order_input(&dir, (support::SortMethod::Size, false)), None);
    let wait = |a: &AtomicBool| resort::every_order_waits(a, false, &history);
    assert!(matches!(arrived_waiting(&mut resort, &rig, 0, true, |_| wait(&applying)), resort::ResortLanding::Nothing));
    assert!(resort.working(), "still waiting for Apply");
    applying.store(false, Ordering::SeqCst);
    assert!(matches!(arrived_waiting(&mut resort, &rig, 0, true, |_| wait(&applying)), resort::ResortLanding::Land { .. }));
}

/// Fix 2: after a Recover or an Undo move, while the photos coming back wait for their reread (their undo steps and
/// the blue edge's list), an order does not land first; when the reread has landed it lands, ordered again.
/// FALSIFIER: `every_order_waits` without the returning photos.
#[test]
fn an_order_waits_for_the_reread_that_brings_photos_back() {
    let (rig, dir) = opened("aowftrtbpb", 120, 40);
    let applying = AtomicBool::new(false);
    let mut history = support::FileHistory::default();
    history.brought_back.push(dir.join("IMG_00999.jpg"));
    let mut resort = resort::Resort::default();
    resort.start(rig.order_input(&dir, (support::SortMethod::Size, false)), None);
    assert!(matches!(arrived_waiting(&mut resort, &rig, 0, true, |_| resort::every_order_waits(&applying, true, &history)), resort::ResortLanding::Nothing));
    assert!(resort.working(), "still waiting for the reread");
    history.brought_back.clear(); // the reread's landing took them
    assert!(matches!(arrived_waiting(&mut resort, &rig, 0, true, |_| resort::every_order_waits(&applying, false, &history)), resort::ResortLanding::Land { .. }));
}

/// Fix 3: a fact corrected in place while the order was made (a cloud photo that finished downloading,
/// `LiveList::amend`, which moves no generation) is the live one after the landing, and the photo keeps its id.
/// FALSIFIER: land the worker's copies of the photos (no `done.shots` from the live list in `apply_scan`).
#[test]
fn a_fact_corrected_in_place_during_an_order_stays_after_its_landing() {
    let (rig, dir) = opened("afcipdaosail", 120, 40);
    let sort = (support::SortMethod::Name, true);
    let input = rig.order_input(&dir, sort);
    let ordered = resort::order(&input, Instant::now());
    let name = rig.list()[17].name.clone();
    let id = rig.shots.lock().unwrap().index().id_at(17);
    rig.shots.lock().unwrap().amend(|list| list[17].cloud_placeholder = !list[17].cloud_placeholder);
    let live_flag = rig.list()[17].cloud_placeholder;
    rig.land_order(&dir, ordered, sort);
    let list = rig.list();
    let place = list.iter().position(|s| s.name == name).unwrap();
    assert_eq!(list[place].cloud_placeholder, live_flag, "the live fact, not the worker's copy");
    assert_eq!(rig.shots.lock().unwrap().index().id_at(place), id, "the same photo, not a changed one");
}

/// Fix 4: what Falcon itself writes, it knows. After a write of Falcon's gives a photo a new modified time (as
/// Apply rotations' JPEG patch does), a "Date modified" pick puts it where a fresh listing would, with no listing.
/// FALSIFIER: `order_known` reading the listed stamps only (not `OwnWrites::stamp`).
#[test]
fn after_falcons_own_write_a_date_modified_pick_orders_as_a_listing_would() {
    let (rig, dir) = opened("afowadmpoaalw", 120, 40);
    let path = crate::identity::primary_path(&rig.list()[60]).unwrap().clone();
    let before = rig.folders.row().listing_stamps.borrow().as_ref().unwrap().get(&path).copied().unwrap();
    let later = std::time::SystemTime::now() + Duration::from_secs(86_400);
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(later).unwrap();
    let after = std::fs::metadata(&path).unwrap();
    crate::library_saving::rotations::note_own_write(&path, before, (after.len(), after.modified().unwrap()));
    for sort in [(support::SortMethod::Modified, true), (support::SortMethod::Modified, false)] {
        let expected = listed_order(&rig, &dir, sort);
        let ordered = resort::order(&rig.order_input(&dir, sort), Instant::now());
        assert_eq!(names_of(&ordered.shots), expected, "{sort:?}: where a fresh listing puts it");
    }
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(before.1).unwrap();
}

/// Drive a successful empty listing through the real landing and retrace it with the window's Back and Forward.
#[test]
fn history_182_an_opened_empty_folder_is_a_back_and_forward_step_in_either_view() {
    use front_nav::{look_at_window, open_target, photo_side, place_now, Next, Place, Trip};

    let first = generated_folder_for("history_182_first", 1);
    let prior = generated_folder_for("history_182_prior", 1);
    let empty = generated_folder_for("history_182_empty", 0);
    let newer = generated_folder_for("history_182_newer", 1);
    for (in_library, timeline) in [(false, false), (true, false), (true, true)] {
        let rig = Rig::new();
        let app = &rig.app;
        let next = Rc::new(RefCell::new(None));
        wire_front(app, &rig.memory, {
            let next = next.clone();
            Rc::new(move |path, trip| *next.borrow_mut() = Some((path, trip)))
        });
        let step = || {
            let open = rig.memory.open_folder.borrow();
            let open = open.as_deref();
            let photos = rig.list();
            let photo = photos.get(*rig.current.borrow()).and_then(identity::primary_path).map(PathBuf::as_path);
            look_at_window(app, &rig.memory.front, false, place_now(app, open, open, false, photo),
                photo_side(app, open, open, false, photo))
        };
        let id = Cell::new(0);
        let land = |target: &Path, mut trip: Option<Trip>| {
            let dir = open_target(target, trip.as_mut()).unwrap().0;
            id.set(id.get() + 1);
            rig.memory.front.borrow_mut().resolved(id.get(), trip.unwrap_or_default());
            (rig.actions.apply_scan)(open_scan(&dir, id.get()));
            if step() == Some(Next::PhotoView) {
                app.invoke_toolbar_action("photo-view".into(), 0., 0.);
                step();
            }
        };
        let history = |forward| {
            if forward { app.invoke_nav_forward(); } else { app.invoke_nav_back(); }
            let (target, trip) = next.borrow_mut().take().expect("the history press opens a folder or photo");
            land(&target, trip);
        };
        let check_empty = || {
            assert!(app.get_empty_state() && !app.get_front_page_open());
            assert_eq!(support::empty_stage_text_english(), "No photos in this folder");
            assert_eq!(app.get_library_mounted(), in_library);
            let expected = if in_library { Place::library(&empty, timeline, 1) } else { Place::photo(&empty, None) };
            assert_eq!(rig.memory.front.borrow().history.here(), Some(&expected), "the empty folder is a history step");
        };

        land(&first, None);
        land(&prior, None);
        app.set_library_view(in_library);
        app.set_roll_timeline(timeline);
        app.set_roll_timeline_level(1);
        land(&empty, None);
        check_empty();
        history(false);
        assert_eq!(rig.memory.open_folder.borrow().as_deref(), Some(prior.as_path()), "Back returns to the preceding folder");
        assert!(!app.get_library_mounted());
        app.set_roll_timeline(false);
        history(true);
        check_empty();
        if timeline {
            app.set_roll_timeline_level(2);
            step();
            assert_eq!(rig.memory.front.borrow().history.here(), Some(&Place::library(&empty, true, 2)));
            app.set_roll_timeline_level(1);
            step();
        }
        app.set_library_view(false);
        app.set_roll_timeline(false);
        land(&newer, None);
        history(false);
        check_empty();
    }
}

/// A missing photo belongs to its own visit. Even if the next folder contains the same
/// name, Back and Forward must reach the saved folder and let us continue through it.
#[test]
fn ordinary_history_missing_photo_opens_its_folder_and_keeps_both_directions() {
    use crate::roll_view::choice;
    let rig = Rig::new();
    let a = &rig.app;
    wire_front(a, &rig.memory, rig.actions.begin_open.clone());
    choice::set_voice(choice::Voice {
        say: Box::new(|a, text, _| a.set_toast_text(text.into())),
        ask: Box::new(|_, _| panic!("unexpected question")),
    });
    let before = generated_folder_for("history_before", 1);
    let saved = generated_folder_for("history_saved", 0);
    let after = generated_folder_for("history_after", 1);
    let file = saved.join("IMG_00000.jpg");
    let remaining = saved.join("remaining.jpg");
    std::fs::write(&remaining, [1; 32]).unwrap();
    let observe = |dir: &Path, photo: &Path| {
        let place = front_nav::Place::photo(dir, Some(photo));
        front_nav::look_at_window(a, &rig.memory.front, false, Some(place.clone()), Some(place));
    };
    let wait = |ready: &dyn Fn() -> bool| {
        let end = Instant::now() + Duration::from_secs(10);
        while !ready() {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    for forward in [false, true] {
        rig.memory.front.borrow_mut().clear();
        std::fs::write(&file, [1; 32]).unwrap();
        let (from, beyond) = if forward { (&before, &after) } else { (&after, &before) };
        (rig.actions.apply_scan)(open_scan(from, 1));
        observe(&before, &before.join("IMG_00000.jpg"));
        observe(&saved, &file);
        observe(&after, &after.join("IMG_00000.jpg"));
        if forward {
            let mut front = rig.memory.front.borrow_mut();
            for _ in 0..2 {
                let place = front.history.go(false).unwrap();
                assert!(front.history.see(place));
            }
        }
        std::fs::remove_file(&file).unwrap();
        a.set_toast_text("".into());
        if forward { a.invoke_nav_forward(); } else { a.invoke_nav_back(); }
        wait(&|| rig.scans.resolved_open.lock().unwrap().is_some());
        let resolved = rig.scans.resolved_open.lock().unwrap().take().unwrap();
        assert_eq!(resolved.target.as_ref().ok(), Some(&(saved.clone(), None)));
        (rig.actions.begin_resolved)(resolved);
        wait(&|| rig.scans.scan_done.lock().unwrap().is_some());
        let done = rig.scans.scan_done.lock().unwrap().take().unwrap();
        assert_eq!(done.dir, saved);
        (rig.actions.apply_scan)(done);
        assert_eq!(a.get_toast_text(), "The previous photo is no longer available.");
        assert_eq!(rig.list()[*rig.current.borrow()].jpg.as_ref(), Some(&remaining));
        observe(&saved, &remaining);
        assert!(a.get_nav_back_on() && a.get_nav_forward_on());
        assert_eq!(&rig.memory.front.borrow_mut().history.go(forward).unwrap().folder, beyond);
    }
}

#[test]
fn pending_folder_survives_a_blocked_arrow_but_not_a_real_step() {
    pending_folder_at_end(false);
}

#[test]
fn pending_folder_survives_a_blocked_wheel_but_not_a_real_step() {
    pending_folder_at_end(true);
}

fn pending_folder_at_end(wheel: bool) {
    let (rig, dir) = opened(if wheel { "pending_wheel" } else { "pending_arrow" }, 2, 1);
    let a = &rig.app;
    let nav = &rig.navigation;
    let photo = photo_at_press(&rig.shots, &rig.current, nav);
    let step = |dir: i32| {
        let from = *rig.current.borrow();
        if wheel {
            let now = *nav.wheel_advance.borrow() + Duration::from_millis(150);
            *nav.wheel_at.borrow_mut() = now;
            nav.wheel_accum.set(dir);
            navigation::step_wheel_advance(a, now, 2, &nav.wheel_accum, &nav.wheel_at, &nav.wheel_advance,
                &nav.last_motion, &rig.current, &rig.list(), &rig.detail.cache, &rig.detail.failed, &Cell::new(30.),
                &RefCell::new(support::DetailPace::default()), 0, &rig.film.thumbs, &rig.fast.cache, &rig.film.failed,
                &rig.fast.failed, &rig.film.cloud_skipped, &Cell::new(comparison::NavKind::Relative), 0,
                support::EfficiencyLimits::RELEASED, navigation::WheelToast {
                    counts_unread: &Cell::new(false), left: &Cell::new(0), at: &Cell::new(None),
                });
            if *rig.current.borrow() != from { support::note_navigation(&nav.nav_count); }
        } else {
            let next = review_pin::next_photo(2, from, i64::from(dir), None);
            let moved = rig.comparison.write_step(a, None, from, next.to, &mut rig.current.borrow_mut());
            nav.note_navigation(moved);
        }
    };
    for (at, outward) in [(1, 1), (0, -1)] {
        *rig.current.borrow_mut() = at;
        let stay = photo().unwrap();
        let stay = if at == 1 { stay.at_sibling(false, || panic!("unexpected empty folder")) } else { stay.requiring_match() };
        roll_open::ask_unshown(dir.clone(), Some(dir.clone()), Some(stay));
        step(outward);
        assert_eq!(*rig.current.borrow(), at);
        roll_open::poll_stay(a, &rig.library_opening, false);
        assert!(roll_open::staying(), "a step past the end changed nothing");
        step(-outward);
        assert_ne!(*rig.current.borrow(), at);
        step(outward);
        assert_eq!(*rig.current.borrow(), at);
        roll_open::poll_stay(a, &rig.library_opening, false);
        assert!(!roll_open::staying(), "moving away and back still cancels");
    }
}

/// Exercise the actual scan landing, including the stage reset and the new list used by the strip and grid.
#[test]
fn connected_menu_lands_on_the_shown_file_without_clearing_the_stage() {
    let (rig, dir) = opened("connected_menu", 4, 2);
    let child = dir.join("event");
    std::fs::create_dir_all(&child).unwrap();
    std::fs::write(child.join("child.jpg"), [1u8; 32]).unwrap();
    let a = &rig.app;
    let picture = slint::Image::from_rgb8(slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(32, 24));
    a.set_photo(picture.clone());
    a.set_photo_ready(true);
    let photo = rig.list()[2].jpg.clone();
    let next = rig.list()[3].jpg.clone();
    let moved = slint::Image::from_rgb8(slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(24, 32));
    library_open::bind(&rig.library_opening);
    roll_open::wire(a, &rig.roll, Box::new(library_open::open_at_rank));
    wire_front_with_photo(a, &rig.memory, Rc::new(|_, _| panic!("ordinary open")), &rig.scans,
        photo_at_press(&rig.shots, &rig.current, &rig.navigation));
    let check = || {
        assert!(a.get_photo_view_shown() && !a.get_front_page_open() && !a.get_empty_state());
        assert!(crate::soft_edge_wire::Picture::same(&a.get_photo(), &picture));
        assert_eq!(rig.list()[*rig.current.borrow()].jpg, photo);
    };
    for step in [true, false] {
        a.invoke_row_menu_photo(dir.to_string_lossy().as_ref().into());
        assert!(roll_open::staying());
        let end = Instant::now() + Duration::from_secs(30);
        while roll_open::pending() {
            if step && roll_open::stay_prepared() {
                *rig.current.borrow_mut() = 3;
                a.set_photo(moved.clone());
                rig.navigation.nav_count.set(rig.navigation.nav_count.get() + 1);
            }
            if let Some(ready) = roll_open::poll_stay(a, &rig.library_opening, false) {
                (rig.actions.apply_scan)(ready.into_scan());
            }
            let mut roll = rig.roll.borrow_mut();
            roll.unshown(roll_open::unshown_folder(false).is_some());
            let _ = roll.frame(a, Some(&dir));
            roll_open::first_tick(a, &roll, false, Some(&dir));
            drop(roll);
            roll_open::first_open();
            crate::test_rig::flush();
            if step && *rig.current.borrow() == 3 {
                assert!(crate::soft_edge_wire::Picture::same(&a.get_photo(), &moved));
                assert_eq!(rig.list()[3].jpg, next);
            } else {
                check();
            }
            assert!(Instant::now() < end);
            std::thread::yield_now();
        }
        if step {
            assert_eq!((*rig.current.borrow(), rig.list().len()), (3, 4));
            *rig.current.borrow_mut() = 2;
            a.set_photo(picture.clone());
        }
    }
    check();
    assert_eq!((*rig.current.borrow(), rig.list().len()), (2, 5));
    assert_eq!(rig.list()[4].jpg.as_deref(), Some(child.join("child.jpg").as_path()));
}

/// The title bar opens the parent without ever drawing a Library. Back runs the real resolver
/// and lands the ordinary folder, whose writer must now be able to undo the combined edits.
#[test]
fn combined_history_back_keeps_marks_and_turns_on_the_same_photo() {
    combined_history_round_trip(true);
}

#[test]
fn combined_history_back_keeps_edits_with_one_photo_folder() {
    combined_history_round_trip(false);
}

fn combined_history_round_trip(several: bool) {
    use crate::{library_marks, library_saving::LibraryMark, transfers};
    let root = generated_folder_for(if several { "combined_undo" } else { "combined_undo_one" }, 0);
    let day = root.join("Day");
    let other = root.join("Earlier");
    for dir in std::iter::once(&day).chain(several.then_some(&other)) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("same.jpg"), [1u8; 32]).unwrap();
        let _ = std::fs::remove_file(support::review_write_target(dir));
    }
    let rig = Rig::new();
    let a = &rig.app;
    let seq = Rc::new(Cell::new(0));
    let generation = rig.select.sel_gen.clone();
    let commands = review_store::ReviewCommands::new(rig.review.clone(), rig.undo.clone(), seq.clone(), generation.clone());
    library_marks::bind(&seq, &rig.undo);
    library_open::bind(&rig.library_opening);
    library_persistence::track_photo_turns(&rig.rot);
    let save = outgoing_flush(a, &rig.shots, &rig.review, &rig.folders, &rig.rot, &rig.undo, rig.memory.generation());
    let saving = library_persistence::bind(generation, rig.folders.clone(), rig.shots.clone(), rig.review.clone(), save.clone());
    roll_view::wire_marks(a, &rig.roll, rig.notices.pending.clone());
    roll_open::wire(a, &rig.roll, Box::new(library_open::open_at_rank));
    wire_front_with_photo(a, &rig.memory, rig.actions.begin_open.clone(), &rig.scans,
        photo_at_press(&rig.shots, &rig.current, &rig.navigation));

    let mut first = open_scan(&day, 1);
    first.ratings.fill(0);
    first.marks.fill(0);
    (rig.actions.apply_scan)(first);
    commands.set_rating(rig.review.id_at(0).unwrap(), 1).unwrap();
    a.set_photo_ready(true);
    let observe = || {
        let combined = library_open::library_installed();
        let list = rig.list();
        let photo = list[*rig.current.borrow()].jpg.as_deref();
        assert_eq!(photo, Some(day.join("same.jpg").as_path()));
        let place = front_nav::photo_side(a, Some(&day), Some(&root), combined, photo);
        front_nav::look_at_window(a, &rig.memory.front, false, place.clone(), place);
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    let settle = || {
        while roll_open::pending() {
            if let Some(ready) = roll_open::poll_stay(a, &rig.library_opening, false) {
                (rig.actions.apply_scan)(ready.into_scan());
            }
            let mut roll = rig.roll.borrow_mut();
            roll.unshown(roll_open::unshown_folder(false).is_some());
            let _ = roll.frame(a, Some(&root));
            roll_open::first_tick(a, &roll, false, Some(&day));
            drop(roll);
            roll_open::first_open();
            crate::test_rig::flush();
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        observe();
        assert!(a.get_nav_back_on() && library_open::library_installed());
        assert_eq!(library_open::marks_through_library(), several);
    };
    observe();
    a.invoke_title_ancestor(root.to_string_lossy().as_ref().into());
    settle();
    let pos = *rig.current.borrow();
    let notices = &rig.notices.pending;
    if several {
        assert!(roll_view::photo_view_rate(a, &rig.shots, &rig.review, pos, 3, true, notices));
        roll_view::photo_view_mark(a, &rig.shots, &rig.review, &[pos], &[LibraryMark::Flag(true)], "Flag", false, notices).unwrap();
        roll_view::photo_view_turn(&rig.shots, &rig.review, &[pos], 1, false, notices).unwrap();
        assert_eq!(library_marks::undo_top(), Some(4));
    } else {
        // A widened list with just one owner still uses the ordinary folder writer.
        let id = rig.review.id_at(pos).unwrap();
        commands.set_rating(id, 3).unwrap();
        commands.set_mark(id, &|_| MARK_FLAG).unwrap();
        let name = rig.on();
        let key = identity::ReviewKey::new(rig.review.index().folder_at(pos).unwrap(), &name);
        let (before, _) = rig.rot.rotate(&key, pos, 1);
        support::push_undo_rot(&rig.undo, crate::next_act_seq(&seq), &name, id, before);
        assert_eq!(rig.undo.borrow().top_seq(), Some(4));
    }

    a.invoke_nav_back();
    while rig.scans.resolved_open.lock().unwrap().is_none() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    let resolved = rig.scans.resolved_open.lock().unwrap().take().unwrap();
    (rig.actions.begin_resolved)(resolved);
    while rig.scans.scan_done.lock().unwrap().is_none() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    let done = rig.scans.scan_done.lock().unwrap().take().unwrap();
    (rig.actions.apply_scan)(done);
    observe();
    assert_eq!(rig.list().len(), 1);
    assert!(!library_open::library_installed() && !a.get_library_mounted());
    let state = || (rig.review.rating_at(0), rig.review.marks_at(0), rig.rot.delta_of(0));
    assert_eq!(state(), (3, MARK_FLAG, 1));
    let step = |back| {
        let library = if back {
            let history = rig.undo.borrow();
            let library_top = transfers::library_top(library_marks::undo_top(), crate::library_file_ops::undo_top(), false);
            transfers::undo_step(false, library_top, history.top_seq().map(support::UndoArm::Stack),
                None, false, history.undo.last().map(|act| &act.entry), false) == transfers::UndoStep::Library
        } else {
            library_marks::redo_top().is_some_and(|l| rig.undo.borrow().redo_top_seq().is_none_or(|p| l < p))
        };
        if library {
            transfers::library_undo_shown(a, back, &rig.roll, &rig.shots, notices, &Cell::new(false), &Cell::new(0),
                "", &|i, _| assert_eq!(i, 0), &rig.review, 0);
        } else if back {
            commands.undo(&rig.rot, &|_| {}, 0).unwrap();
        } else {
            commands.redo(&rig.rot, &|_| {}, 0).unwrap();
        }
    };
    for (back, expected) in [(true, (3, MARK_FLAG, 0)), (true, (3, 0, 0)), (true, (1, 0, 0)), (true, (0, 0, 0)),
                             (false, (1, 0, 0)), (false, (3, 0, 0)), (false, (3, MARK_FLAG, 0)), (false, (3, MARK_FLAG, 1))] {
        step(back);
        assert_eq!(state(), expected);
    }
    step(true);
    step(true);
    save();
    let saved = open_scan(&day, 2);
    assert_eq!((saved.ratings[0], saved.marks[0]), (3, 0));
    assert!(saved.rotations.is_empty());
    assert!(!support::review_write_target(&other).exists());
    if !several { return; }

    // Forward keeps each stamp on only one stack. The flag goes through the mark writer
    // and the turn returns to the Library with the value from the ordinary Undo.
    a.invoke_nav_forward();
    settle();
    assert_eq!((library_marks::undo_top(), library_marks::redo_top()), (None, Some(4)));
    assert_eq!(rig.undo.borrow().redo_top_seq(), Some(3));
    let pos = *rig.current.borrow();
    let write = |targets: &[(usize, review_store::Review)]| roll_view::photo_view_write(a, &rig.shots, &rig.review, targets, notices);
    assert_eq!(commands.step_marks_through(false, pos, &write).unwrap().0, 3);
    assert_eq!(rig.review.marks_at(pos), MARK_FLAG);
    assert_eq!(rig.undo.borrow().redo_top_seq(), None);
    let folder = rig.review.index().folder_at(pos).unwrap();
    for (back, turn) in [(false, 1), (true, 0)] {
        if back {
            let history = rig.undo.borrow();
            let library_top = transfers::library_top(library_marks::undo_top(), crate::library_file_ops::undo_top(), false);
            assert_eq!(transfers::undo_step(false, library_top, history.top_seq().map(support::UndoArm::Stack),
                None, true, history.undo.last().map(|act| &act.entry), false), transfers::UndoStep::Library);
        }
        transfers::library_undo_shown(a, back, &rig.roll, &rig.shots, notices, &Cell::new(false), &Cell::new(0),
            "", &|i, _| assert_eq!(i, pos), &rig.review, pos);
        assert_eq!(saving.borrow().turn_of(folder, &rig.on()), Some(turn));
        assert_eq!((rig.review.rating_at(pos), rig.review.marks_at(pos)), (3, MARK_FLAG));
    }
    assert_eq!((library_marks::undo_top(), library_marks::redo_top()), (None, Some(4)));
    assert_eq!(rig.undo.borrow().top_seq(), Some(3));
    assert!(!support::review_write_target(&other).exists());
}

/// Falsifier: leave the opening-photo hold on the replacement listing. The real worker
/// has finished, but removing the last menu hold still leaves the first photo loading.
#[test]
fn partial_recovery_after_opening_a_missing_photo() {
    recover_interrupted_open("missing_open", false, false);
}

/// Falsifier: log a failed same-folder read without returning the failure to the window.
/// The folder is available again for the retry, but no listing is ever requested.
#[test]
fn partial_recovery_after_a_failed_reopen() {
    recover_interrupted_open("failed_reopen", true, false);
}

/// Falsifier: let any partial folder finish once the first attempt at recovery starts.
/// A newer open must already hold the old result while its target is still resolving.
#[test]
fn partial_recovery_yields_to_a_newer_open() {
    recover_interrupted_open("stale_recovery", false, true);
}

fn recover_interrupted_open(tag: &str, reopen: bool, supersede: bool) {
    let dir = generated_folder_for(tag, 3);
    let rig = Rig::new();
    let app = &rig.app;
    let scans = &rig.scans;
    let id = support::begin_explicit_scan(&scans.scan_id, &scans.scan_done);
    let mut first = open_scan(&dir, id);
    first.partial = true;
    first.pending_edges = (true, true);
    first.shots = vec![Shot { id: 0, ..first.shots[1].clone() }];
    first.ratings = vec![0];
    first.marks = vec![0];
    first.ahead = provisional_pictures(&first.shots, &mut HashSet::new());
    first.stamps = None;
    (rig.actions.apply_scan)(first);
    *scans.scan_done.lock().unwrap() = Some(open_scan(&dir, id));
    let holds = || support::LandingHolds {
        reopen_pending: scans.reopen_pending.borrow().holds_landing(Instant::now()),
        ..support::LandingHolds::from_window(app)
    };
    assert!(app.get_opening_photo());
    assert_eq!(rig.list()[0].jpg, Some(dir.join("IMG_00001.jpg")));
    let wait = |ready: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ready() && Instant::now() < deadline { std::thread::sleep(Duration::from_millis(2)); }
    };
    (rig.actions.begin_reload)(dir.join(if reopen { "IMG_00000.jpg" } else { "missing.jpg" }));
    assert!(scans.scan_done.lock().unwrap().is_none(), "the retained folder's scan was retired");
    wait(&|| scans.resolved_open.lock().unwrap().is_some());
    let resolved = scans.resolved_open.lock().unwrap().take().expect("resolved");
    assert_eq!(resolved.target.is_ok(), reopen);
    let parked = dir.with_extension(format!("away-{}", std::process::id()));
    if reopen { std::fs::rename(&dir, &parked).unwrap(); }
    (rig.actions.begin_resolved)(resolved);
    if reopen {
        wait(&|| scans.resolved_open.lock().unwrap().is_some());
        std::fs::rename(&parked, &dir).unwrap();
        let failed = scans.resolved_open.lock().unwrap().take().expect("the failed reopen must report back");
        (rig.actions.begin_resolved)(failed);
        app.set_opening_wait_dir(1); // A step past the edge must not hold the list it needs.
    }
    let gen = rig.memory.generation().load(Ordering::Relaxed);
    let queue = &rig.rereads.reread;
    let ticket = queue.borrow_mut().start(gen, 0).expect("retry the retained folder");
    let arrived = ticket.arrived.clone();
    (rig.actions.start_listing)(ticket);
    wait(&|| arrived.lock().unwrap().is_some());
    assert!(arrived.lock().unwrap().is_some());
    let accept = || scans.accept_listing(app, &mut queue.borrow_mut(), gen, 0, None, holds);
    if supersede {
        let other = generated_folder_for("superseding_open", 1);
        (rig.actions.begin_reload)(other.clone());
        assert!(matches!(accept(), file_queue::Acceptance::Nothing), "the next open owns the screen");
        wait(&|| scans.resolved_open.lock().unwrap().is_some());
        let resolved = scans.resolved_open.lock().unwrap().take().unwrap();
        (rig.actions.begin_resolved)(resolved);
        wait(&|| scans.scan_done.lock().unwrap().is_some());
        land_open_scan_slots(scans, false, &*rig.actions.apply_scan);
        assert_eq!(rig.memory.open_folder.borrow().as_ref(), Some(&other));
        assert!(queue.borrow_mut().forget_unless(|d| rig.memory.last_scanned_dir.borrow().still_on_screen(&d.display().to_string())));
        assert!(!queue.borrow().wanted_or_running());
        return;
    }
    let commands = review_store::ReviewCommands::new(rig.review.clone(), rig.undo.clone(), Rc::default(), rig.select.sel_gen.clone());
    commands.set_rating(rig.review.id_at(0).unwrap(), 5).unwrap();
    app.set_zoom(2.0);
    app.set_sort_open(true);
    assert!(matches!(accept(), file_queue::Acceptance::Nothing), "the menu holds the result");
    app.set_sort_open(false);
    app.set_settings_open(true);
    assert!(matches!(accept(), file_queue::Acceptance::Nothing), "a dialog still holds a pending step");
    app.set_settings_open(false);
    let file_queue::Acceptance::Land(mut done, _) = accept() else { panic!("recovery waited for a retired scan"); };
    if done.id == 0 { done.land_by_photo = Some(support::Named::default()); }
    (rig.actions.apply_scan)(*done);
    assert!(!app.get_opening_photo() && !app.get_opening_boundary_wait());
    assert_eq!(rig.list().len(), 3);
    let expected = if reopen { "IMG_00002.jpg" } else { "IMG_00001.jpg" };
    assert_eq!(rig.list()[*rig.current.borrow()].jpg, Some(dir.join(expected)));
    assert_eq!(rig.review.rating_at(1), 5);
    assert_eq!(rig.undo.borrow().top_seq(), Some(1));
    if !reopen { assert_eq!(app.get_zoom(), 2.0); }
}

/// The first photo is at zero. The same scan moves it to two before the parent can start.
#[test]
fn menu_photo_waits_across_the_real_partial_to_final_landing() {
    let root = generated_folder_for("ancestor_discovery", 0);
    let dir = root.join("day");
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["A", "B", "C"] { std::fs::write(dir.join(format!("{name}.jpg")), [1u8; 32]).unwrap(); }
    let rig = Rig::new();
    let a = &rig.app;
    let id = support::begin_explicit_scan(&rig.scans.scan_id, &rig.scans.scan_done);
    let mut first = open_scan(&dir, id);
    first.partial = true;
    first.shots.drain(..2);
    first.ratings.drain(..2);
    first.marks.drain(..2);
    first.ahead = Default::default();
    first.stamps = None;
    (rig.actions.apply_scan)(first);
    wire_front_with_photo(a, &rig.memory, Rc::new(|_, _| panic!("ordinary open")), &rig.scans,
        photo_at_press(&rig.shots, &rig.current, &rig.navigation));
    assert!(a.get_opening_photo());
    a.invoke_title_ancestor(root.to_string_lossy().as_ref().into());
    roll_open::poll_stay(a, &rig.library_opening, false);
    assert!(roll_open::staying() && roll_open::unshown_folder(false).is_none());
    (rig.actions.apply_scan)(open_scan(&dir, id));
    assert!(!a.get_opening_photo());
    assert_eq!(*rig.current.borrow(), 2);
    assert_eq!(rig.list()[2].jpg, Some(dir.join("C.jpg")));
    roll_open::poll_stay(a, &rig.library_opening, false);
    assert_eq!(roll_open::unshown_folder(false), Some(root));
    roll_open::end_first();
}

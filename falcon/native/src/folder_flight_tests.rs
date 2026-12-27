//! Promotion and passive reread with the real sharp worker and upload staging.

use super::*;
use std::collections::VecDeque;
use std::sync::mpsc::{sync_channel, SyncSender};

const WAIT: Duration = Duration::from_secs(10);
const CORNERS: [u8; 4] = [19, 71, 133, 227];

#[path = "folder_zoom_tests.rs"]
mod folder_zoom_tests;
pub(crate) use folder_zoom_tests::{round248_zoom_event, ZoomEvent};

/// A row that sends a picture request through a real worker runs in its own process, with a fixed working room there
/// (`hw_child::run_here`, then `work_room::CEILING` = 4 GiB in the child). The working room and its queues are the
/// whole process's, and these rigs send each request once, where the app's pump and ticks send a refused one again.
/// How many heavy jobs may run at once follows the machine's cores, and what counts as heavy follows the memory that
/// is available at that moment (on a Mac the free and the inactive pages; not the memory installed). On 3 cores the
/// sharp and zoom workers are two wide, so each of their pools has ONE seat for a heavy job; the fast worker is three
/// wide and has two (the tile request one row sends by hand passes two). A job is "oversized" when its peak is above
/// half the room (two wide) or two thirds of it (three wide); the room is about an eighth of the available memory,
/// so the 384 MiB picture of these rows is oversized below about 6 GiB available on the sharp and zoom workers and
/// below about 4.5 GiB on the fast one. The bytes that run count across all pools. So on a small machine another
/// row's job CAN make a single attempt fail; this computer seats them side by side. In its own process no other
/// row's job is in the room, and the fixed room prices the pictures as on this computer. Two kinds of row do not
/// lean on this: the row that expects a refusal while the shared pass is busy and sends again on purpose, and the
/// rows with a worker of their own (a private account) or marked ignored.
fn own_room(module: &str, row: &str) -> bool {
    if !crate::hw_child::run_here(module, row) {
        return false;
    }
    crate::work_room::CEILING.store(4 << 30, Ordering::Relaxed);
    true
}

struct DecodeHold {
    source: PathBuf,
    started: SyncSender<()>,
    release: Receiver<()>,
}

static HELD_DECODES: Mutex<Vec<DecodeHold>> = Mutex::new(Vec::new());

pub(crate) fn round245_detail_decoded(source: Option<&Path>) {
    let mut holds = HELD_DECODES.lock().unwrap();
    let Some(i) = holds.iter().position(|hold| Some(hold.source.as_path()) == source) else { return };
    let hold = holds.swap_remove(i);
    drop(holds);
    let _ = hold.started.send(());
    let _ = hold.release.recv();
}

struct HeldDecode {
    source: PathBuf,
    started: Receiver<()>,
    release: SyncSender<()>,
}

impl HeldDecode {
    fn new(source: &Path) -> Self {
        let (started_tx, started) = sync_channel(1);
        let (release, release_rx) = sync_channel(1);
        HELD_DECODES.lock().unwrap().push(DecodeHold {
            source: source.to_owned(), started: started_tx, release: release_rx,
        });
        Self { source: source.to_owned(), started, release }
    }

    fn wait(&self) {
        self.started.recv_timeout(Duration::from_secs(180)).expect("the worker reached the pause for the generated photo");
    }
}

impl Drop for HeldDecode {
    fn drop(&mut self) {
        let _ = self.release.try_send(());
        HELD_DECODES.lock().unwrap().retain(|hold| hold.source != self.source);
    }
}

struct Samples {
    dir: PathBuf,
    tiff: PathBuf,
}

impl Samples {
    fn new(tag: &str, neighbours: usize) -> Self {
        let base = std::env::var_os("CARGO_TARGET_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
        let dir = base.join("huge-samples").join(format!("round245-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tiff = dir.join("scene.tif");
        write_tiff_strip(&tiff, 2, &CORNERS);
        let samples = Self { dir, tiff };
        for n in 0..neighbours {
            samples.jpeg(&format!("ahead-{n:03}.jpg"));
        }
        samples
    }

    fn jpeg(&self, name: &str) {
        let image = jpeg_encoder::Encoder::new(std::fs::File::create(self.dir.join(name)).unwrap(), 90);
        image.encode(&[238, 15, 102], 1, 1, jpeg_encoder::ColorType::Rgb).unwrap();
    }

    fn index(&self, list: &[Shot]) -> usize {
        list.iter().position(|shot| shot.jpg.as_ref() == Some(&self.tiff)).unwrap()
    }
}

impl Drop for Samples {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).unwrap();
    }
}

struct SharpWorker {
    requests: Sender<crate::photo_flight::SharpRequest>,
    decoded: Receiver<Detail>,
    dimensions: Receiver<tick::DimsAnswer>,
    busy: Arc<AtomicBool>,
}

impl SharpWorker {
    fn new(rig: &Rig) -> Self {
        Self::with_card(rig, None)
    }

    fn with_card(rig: &Rig, card: Option<falcon_nvjpeg::NvjpegContext>) -> Self {
        let (requests, req_rx) = channel();
        let (det_tx, decoded) = channel();
        let (dims_tx, dimensions) = channel();
        let (derive_tx, _) = sync_channel(1);
        let busy = Arc::new(AtomicBool::new(false));
        window_render::start_detail(
            &det_tx, &dims_tx, &rig.shots, rig.memory.generation(),
            &Arc::new(AtomicBool::new(card.is_some())), &rig.raw,
            &meta::PerShotMeta::new(rig.list().len()), &rig.detail_epoch,
            &busy, &Arc::new(AtomicBool::new(false)), &rig.detail_dim, &rig.output,
            &rig.cur_atomic, &Arc::new(AtomicBool::new(false)), &Arc::new(AtomicUsize::new(3)),
            &Arc::new(AtomicI64::new(-1)), &Arc::new(AtomicBool::new(card.is_some())),
            &derive_tx, &rig.scrub_dim, &Arc::new(AtomicBool::new(false)),
            &rig.film, card, 1, req_rx,
        );
        Self { requests, decoded, dimensions, busy }
    }

    fn request(&self, rig: &Rig) {
        sharp_prefetch(rig, &self.busy, &self.requests);
        assert!(rig.detail.sent.borrow().contains(&*rig.current.borrow()), "the selected photo was requested first");
    }

    fn wait(&self) -> Detail {
        let pixels = self.decoded.recv_timeout(WAIT).expect("the sharp worker answered");
        let deadline = Instant::now() + WAIT;
        while self.busy.load(Ordering::Relaxed) {
            assert!(Instant::now() < deadline, "the sharp worker did not release its slot");
            std::thread::yield_now();
        }
        pixels
    }
}

fn sharp_prefetch(
    rig: &Rig, busy: &AtomicBool, requests: &Sender<crate::photo_flight::SharpRequest>,
) {
    let now = Instant::now();
    let still = now - Duration::from_secs(1);
    let c = *rig.current.borrow();
    let list = rig.list();
    let (upload, _) = sync_channel(1);
    render_prefetch::step_prefetch_detail(
        c, list.len(), now, 0, 0, 1, false, false,
        &RefCell::new(false), &Cell::new(false), &RefCell::new(still), busy, &Cell::new(1),
        &rig.detail, &rig.comparison.compare, &rig.comparison.cmp_a_idx, &rig.comparison.cmp_b_idx,
        &rig.detail.sent, requests, false, &Cell::new((c, still, false)), false, &Cell::new(0.0),
        rig.memory.generation().load(Ordering::Relaxed), rig.detail_dim.load(Ordering::Relaxed),
        false, &rig.l2, &Cell::new(0), &rig.output, &rig.detail_epoch, &upload, &rig.rot,
        support::PublishGate::Full, &Cell::new(None), &AtomicI64::new(-1),
        &list, rig.raw.load(Ordering::Relaxed), &rig.film.cloud_skipped,
    );
}

fn assert_no_duplicate_sharp_request(rig: &Rig) {
    let (tx, rx) = channel();
    let idle = AtomicBool::new(false);
    for _ in 0..3 {
        sharp_prefetch(rig, &idle, &tx);
        assert!(rx.try_recv().is_err(), "another tick asked for the selected TIFF again");
    }
}

struct SharpStaging {
    upload: SyncSender<UploadJob>,
    assigned: Receiver<UploadJob>,
    parked: RefCell<Option<Detail>>,
    last_publish: Cell<Option<Instant>>,
}

impl SharpStaging {
    fn new() -> Self {
        let (upload, assigned) = sync_channel(1);
        Self { upload, assigned, parked: RefCell::new(None),
            last_publish: Cell::new(None) }
    }

    fn stage(&self, rig: &Rig, pixels: Option<Detail>) {
        let (tx, rx) = channel();
        if let Some(pixels) = pixels { tx.send(pixels).unwrap(); }
        render_upload::step_upload_detail(
            *rig.current.borrow(), rig.list().len(), rig.memory.generation().load(Ordering::Relaxed),
            3, &rx, &rig.detail_epoch, true, &rig.detail, &rig.comparison.compare,
            &rig.comparison.cmp_a_idx, &rig.comparison.cmp_b_idx, &rig.detail.sent, &self.upload, &rig.rot,
            support::PublishGate::Full, &self.last_publish, &self.parked, rig.raw.load(Ordering::Relaxed), -1, Instant::now(),
        );
    }

    fn park(&self, rig: &Rig, pixels: Detail) {
        self.upload.try_send(UploadJob::Backdrop { rgba: Vec::new(), w: 1, h: 1 }).unwrap();
        self.stage(rig, Some(pixels));
        assert!(matches!(self.assigned.try_recv().unwrap(), UploadJob::Backdrop { .. }));
        assert!(self.parked.borrow().is_some(), "the full upload queue parked the TIFF");
    }

    fn assert_assignment(&self, destination: usize) -> UploadJob {
        let job = self.assigned.try_recv().expect("sharp picture assigned to upload");
        let UploadJob::Detail { dt, .. } = &job else {
            panic!("only the sharp TIFF should have been assigned");
        };
        assert_eq!(dt.id, destination, "TIFF pixels belong to the current TIFF position");
        let (w,h) = (dt.w as usize,dt.h as usize);
        assert!(w >= 2 && h >= 2);
        assert_eq!([0,w-1,(h-1)*w,w*h-1].map(|i| dt.rgba[4*i]), CORNERS);
        assert!(self.assigned.try_recv().is_err(), "one picture assignment");
        job
    }
}

fn sharp_done(job: UploadJob) -> UploadDone {
    let UploadJob::Detail { dt, started, turns, paced } = job else { panic!("expected sharp upload") };
    UploadDone::Detail {
        ticket: dt.ticket, id: dt.id, gen: dt.gen, epoch: dt.epoch, w: dt.w, h: dt.h,
        ms: dt.ms, gpu: dt.gpu, turns, texture: support::Landed::from_pixels(dt.w, dt.h, dt.rgba),
        started, from_ram: false, retained: None, paced,
    }
}

fn fast_done(job: UploadJob) -> UploadDone {
    let UploadJob::Fast { d, dst, turns } = job else { panic!("expected browsing upload") };
    UploadDone::Fast {
        ticket: d.ticket, id: d.id, gen: d.gen, w: d.w, h: d.h, blur: d.blur.into(), bw: d.bw, bh: d.bh,
        dim: d.dim, sup: d.sup, gamut: d.gamut, dst, prof_gen: 0, turns, l2: d.l2,
        texture: support::Landed::from_pixels(d.w, d.h, d.rgba.clone()), rgba: d.rgba.into(),
    }
}

fn drain_uploads(rig: &Rig, completed: impl IntoIterator<Item = UploadDone>, gate: support::PublishGate) {
    drain_at_zoom_size(rig, completed, gate, (8192, 1.0));
}

fn drain_at_zoom_size(rig: &Rig, completed: impl IntoIterator<Item = UploadDone>, gate: support::PublishGate,
    limits: (u32, f32)) {
    let (tx, rx) = channel();
    for done in completed { assert!(tx.send(done).is_ok()); }
    let backdrop = render_upload::BackdropSink { app: &rig.app, key: &RefCell::default(),
        inflight: &Cell::new(false), rebuilds: &Cell::new(0) };
    render_upload::step_upload_drain(
        *rig.current.borrow(), rig.list().len(), rig.memory.generation().load(Ordering::Relaxed),
        &rig.detail_epoch, Gamut::from_i32(rig.output.load(Ordering::Relaxed) as i32), false, &rx,
        &rig.fast.cache, &Cell::new(1 << 20), &Cell::new(0), &Cell::new(0), &RefCell::default(),
        &rig.fast.uploading, &rig.fast.failed, &rig.detail.failed, &Cell::new((3, 3)), 8, false,
        &rig.fast.hover_pin, &rig.l2, true, 3, None, 8, &rig.detail.cache, &rig.detail.order, 1 << 20,
        &Cell::new(0), &Cell::new(false), &rig.detail.uploading, &RefCell::new(support::DetailPace::default()),
        Instant::now(), &rig.comparison.compare, &rig.comparison.cmp_a_idx, &rig.comparison.cmp_b_idx,
        &rig.roi.tiles, &rig.roi.region, 1 << 20, &rig.rot, &rig.film, &backdrop, gate,
        &rig.parked_done, &AtomicI64::new(-1), limits,
    );
}

#[derive(Default)]
struct StagePictures {
    shown: RefCell<Option<support::ShownRec>>,
    dims: RefCell<(u32, u32)>,
    standin: Cell<bool>,
    count: Cell<u64>,
    last: Option<slint::Image>,
    assignments: Vec<(usize, Vec<u8>)>,
}

impl StagePictures {
    fn tick(&mut self, rig: &Rig) {
        let c = *rig.current.borrow();
        render_display::step_display(
            &rig.app, &rig.fast.camera, c, rig.memory.generation().load(Ordering::Relaxed),
            &rig.list(), &rig.navigation.scrubbing, &rig.detail.cache, &rig.fast.cache,
            &self.shown, &self.dims, &self.standin, &self.count, &rig.film.thumbs, &rig.fast.failed,
            &rig.detail.failed, (false, false), &RefCell::new(HashSet::new()), &rig.navigation.pan_carry, false, &rig.rot,
            &rig.detail_epoch, &RefCell::new(None), |_, _| Some(1.0),
        );
        let image = rig.app.get_photo();
        if rig.app.get_photo_ready() && self.last.as_ref().is_none_or(|old| *old != image) {
            self.last = Some(image.clone());
            let pixels = image.to_rgba8().expect("a recorded picture has pixels");
            let values = pixels.as_bytes();
            let (w,h) = (pixels.width() as usize,pixels.height() as usize);
            let corners = if w*h == 1 { vec![values[0]] } else {
                [0,w-1,(h-1)*w,w*h-1].map(|i| values[4*i]).to_vec()
            };
            self.assignments.push((c,corners));
        }
    }
}

fn opening_stages(samples: &Samples) -> [ScanDone; 3] {
    opening_stages_for(samples, &samples.tiff)
}

fn opening_stages_for(samples: &Samples, target: &Path) -> [ScanDone; 3] {
    let mut catalogue = falcon_decode::FolderCatalogue::read(&samples.dir, || false).unwrap();
    let mut sidecars = HashSet::new();
    std::array::from_fn(|stage| {
        let mut done = open_scan(&samples.dir, 1);
        match stage {
            0 => done.shots = vec![catalogue.requested_shot(target, || false).unwrap().unwrap()],
            1 => {
                let paths = [samples.dir.join("ahead-032.jpg"), samples.dir.join("ahead-033.jpg"), target.to_owned()];
                done.shots = catalogue.scan_batch(&paths, || false).unwrap().unwrap().shots;
            }
            _ => {
                let full = catalogue.finish(|| false).unwrap();
                done.changed_sources = full.changed_sources;
                done.stamps = Some(support::listing_stamps(full.metadata));
                done.shots = full.shots;
            }
        }
        let at = done.shots.iter().position(|shot| shot.jpg.as_deref() == Some(target)).unwrap();
        done.ratings.resize(done.shots.len(), 0);
        done.marks.resize(done.shots.len(), 0);
        done.start = at;
        done.partial = stage != 2;
        if done.partial {
            done.land = Some(at);
            done.pending_edges = (true, stage == 0);
            done.stamps = None;
            done.ahead = provisional_pictures(&done.shots, &mut sidecars);
        }
        done
    })
}

#[test]
fn round260_full_list_stays_when_both_lists_arrive_during_the_first_landing() {
    let samples = Samples::new("260-stages", 34);
    let rig = Rig::new();
    let [first, nearby, full] = opening_stages(&samples);
    let scans = Scans::new(false);
    scans.scan_id.store(1, Ordering::Relaxed);
    *scans.early_scan.lock().unwrap() = Some(first);
    let remaining = Cell::new(Some((nearby, full)));
    let landed = RefCell::new(Vec::new());
    let apply = |done: ScanDone| {
        landed.borrow_mut().push(done.shots.len());
        if let Some((nearby, full)) = remaining.take() {
            *scans.early_scan.lock().unwrap() = Some(nearby);
            *scans.scan_done.lock().unwrap() = Some(full);
        }
        (rig.actions.apply_scan)(done);
    };
    for _ in 0..3 {
        land_open_scan_slots(&scans, false, &apply);
    }
    assert_eq!(*landed.borrow(), [1, 35]);
    assert_eq!(rig.list().len(), 35);
    assert!(!rig.app.get_opening_photo(), "the shared Compare and Delete guard must be off");
    assert!(!rig.app.get_opening_before() && !rig.app.get_opening_after());
}

#[cfg(windows)]
#[test]
fn round260_uppercase_xmp_changed_turn_drops_the_old_pictures() {
    let samples = Samples::new("260-turn", 0);
    let side = samples.dir.join("scene.tif.XMP");
    std::fs::write(&side, r#"<rdf:Description tiff:Orientation="6"/>"#).unwrap();
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    let turn = support::note_orientation(falcon_decode::read_orientation(&rig.list()[0], false));
    assert_eq!(turn, 1);
    rig.rot.base.borrow_mut().insert(0, turn);
    rig.detail.cache.borrow_mut().insert(0, (slint::Image::default(), 2, 2));
    rig.film.thumbs.borrow_mut().insert(0, (slint::Image::default(), support::cm_bake_key(rig.app.get_output_gamut())));
    // A different length makes the version change observable even on a coarse clock.
    std::fs::write(&side, r#"<rdf:Description tiff:Orientation="3" />"#).unwrap();
    samples.jpeg("scene.jpg");
    compare_reread_land(&rig, &samples.dir);
    let at = samples.index(&rig.list());
    assert_eq!(falcon_decode::read_orientation(&rig.list()[at], false), Some(3));
    assert!(!rig.rot.base.borrow().contains_key(&at), "the previous turn must be read again");
    assert!(!rig.detail.cache.borrow().contains_key(&at));
    assert!(!rig.film.thumbs.borrow().contains_key(&at));
}

#[cfg(windows)]
#[test]
fn round260_uppercase_xmp_clean_delete_needs_no_second_landing() {
    let samples = Samples::new("260-delete", 1);
    std::fs::write(samples.dir.join("scene.tif.XMP"), b"xmp").unwrap();
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    let list = rig.list();
    let at = samples.index(&list);
    let row = rig.folders.row();
    let take_out = support::take_out_scan(&list, &[(at, list[at].clone())], samples.dir.clone(),
        row.listing_stamps.borrow().as_ref(), row.attrs.borrow().clone(), row.had_file.get(), None,
        support::AppliedScan { sort: (support::SortMethod::Name, false), review_load: row.review_load.get() });
    (rig.actions.apply_scan)(take_out);
    for (_, image, side) in file_queue::delete_members(&list[at]) {
        std::fs::remove_file(image).unwrap();
        std::fs::remove_file(side).unwrap();
    }
    let mut reread = rig.rereads.reread.borrow_mut();
    let gen = rig.memory.generation().load(Ordering::Relaxed);
    reread.want(samples.dir.clone(), false);
    let ticket = reread.start(gen, 0).unwrap();
    let input = file_queue::ListingInput {
        review_on_return: None, library: None, live: rig.list(), live_sort: None,
        sort_lru: Vec::new(), sort_cap: 0, inline_dates: false,
    };
    *ticket.arrived.lock().unwrap() = Some(file_queue::run_listing(&samples.dir, input, falcon_decode::scan_folder_with_metadata));
    assert!(matches!(reread.accept(gen, 0, row.listing_stamps.borrow().as_ref(), false, || false),
        file_queue::Acceptance::Unchanged(_)));
}

#[test]
fn round245_nearby_and_final_lists_land_while_the_selected_tiff_is_pending() {
    if !own_room(module_path!(), "round245_nearby_and_final_lists_land_while_the_selected_tiff_is_pending") { return; }
    let samples = Samples::new("earlier-lists", 34);
    let rig = Rig::new();
    let [first, nearby, final_list] = opening_stages(&samples);
    let scans = Scans::new(false);
    scans.scan_id.store(1, Ordering::Relaxed);
    *scans.early_scan.lock().unwrap() = Some(first);
    let tick = || land_open_scan_slots(&scans, false, &*rig.actions.apply_scan);
    tick();
    assert_eq!(rig.list().len(), 1);
    let worker = SharpWorker::new(&rig);
    let hold = HeldDecode::new(&samples.tiff);
    worker.request(&rig);
    hold.wait();
    assert!(!rig.app.get_photo_ready(), "the TIFF is still being prepared");
    *scans.early_scan.lock().unwrap() = Some(nearby);
    tick();
    let nearby_count = rig.list().len();
    *scans.scan_done.lock().unwrap() = Some(final_list);
    tick();
    let final_count = rig.list().len();
    drop(hold);
    assert_eq!((nearby_count, final_count), (3, 35));
}

#[test]
fn round245_sharp_tiff_flies_through_promotion_and_respects_a_new_selection() {
    if !own_room(module_path!(), "round245_sharp_tiff_flies_through_promotion_and_respects_a_new_selection") { return; }
    for navigate in [false, true] {
        let samples = Samples::new(if navigate { "leave" } else { "adopt" }, 34);
        if !navigate {
            let (w,h) = (12_288usize,8_192usize);
            let mut gray = vec![0; w*h];
            for (row,pixels) in gray.chunks_exact_mut(w).enumerate() {
                let pair = if row < h/2 { &CORNERS[..2] } else { &CORNERS[2..] };
                pixels[..w/2].fill(pair[0]);
                pixels[w/2..].fill(pair[1]);
            }
            write_tiff_strip(&samples.tiff,w as u32,&gray);
        }
        let rig = Rig::new();
        let mut stage = StagePictures::default();
        let [first, nearby, final_list] = opening_stages(&samples);
        (rig.actions.apply_scan)(first);
        stage.tick(&rig);
        let worker = SharpWorker::new(&rig);
        let hold = HeldDecode::new(&samples.tiff);
        worker.request(&rig);
        hold.wait();
        (rig.actions.apply_scan)(nearby);
        stage.tick(&rig);
        (rig.actions.apply_scan)(final_list);
        stage.tick(&rig);
        assert!(stage.assignments.is_empty(), "no ready picture while the selected TIFF is held");
        let tiff_at = samples.index(&rig.list());
        assert_eq!(tiff_at, 34);
        assert_eq!(*rig.current.borrow(), tiff_at);
        if navigate {
            (rig.navigation.prime_jump())(0);
            assert_eq!(*rig.current.borrow(), 0);
            stage.tick(&rig);
        }
        drop(hold);
        let staging = SharpStaging::new();
        let pixels = worker.wait();
        if !navigate { assert_no_duplicate_sharp_request(&rig); }
        staging.stage(&rig, Some(pixels));
        if navigate {
            assert!(staging.assigned.try_recv().is_err(), "departed TIFF cannot replace the new selection");
            stage.tick(&rig);
            assert!(stage.assignments.is_empty());
            worker.request(&rig);
            staging.stage(&rig, Some(worker.wait()));
            let next = staging.assigned.try_recv().expect("the newly selected JPEG is assigned");
            drain_uploads(&rig, [sharp_done(next)], support::PublishGate::Full);
            stage.tick(&rig);
            assert_eq!(stage.assignments.len(), 1);
            assert_eq!(stage.assignments[0].0, 0);
            assert_eq!(stage.assignments[0].1.len(), 1);
            assert!(stage.assignments[0].1[0] > 200, "the JPEG's red pixel reached the stage");
        } else {
            let staged = staging.assert_assignment(tiff_at);
            drain_uploads(&rig, [sharp_done(staged)], support::PublishGate::Full);
            stage.tick(&rig);
            stage.tick(&rig);
            assert_eq!(stage.assignments, [(tiff_at, CORNERS.to_vec())]);
            assert_no_duplicate_sharp_request(&rig);
        }
    }
}

#[test]
fn round245_reread_adopts_held_and_parked_sharp_work_by_the_source_that_supplied_its_pixels() {
    if !own_room(module_path!(), "round245_reread_adopts_held_and_parked_sharp_work_by_the_source_that_supplied_its_pixels") { return; }
    for parked in [false, true] {
        for edit in ["unrelated", "same-stem", "overwrite"] {
            let samples = Samples::new(&format!("reread-{parked}-{edit}"), 0);
            let rig = Rig::new();
            (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
            let worker = SharpWorker::new(&rig);
            let staging = SharpStaging::new();
            let hold = HeldDecode::new(&samples.tiff);
            worker.request(&rig);
            hold.wait();
            let mut hold = Some(hold);
            if parked {
                drop(hold.take());
                staging.park(&rig, worker.wait());
            }
            match edit {
                "unrelated" => samples.jpeg("ahead.jpg"),
                "same-stem" => samples.jpeg("scene.jpg"),
                "overwrite" => write_tiff(&samples.tiff, &[83, 21, 40, 56, 166]),
                _ => unreachable!(),
            }
            compare_reread_land(&rig, &samples.dir);
            let destination = samples.index(&rig.list());
            assert_eq!(*rig.current.borrow(), destination, "{parked} / {edit}");
            drop(hold);
            let pixels = if parked { None } else { Some(worker.wait()) };
            if edit != "overwrite" { assert_no_duplicate_sharp_request(&rig); }
            staging.stage(&rig, pixels);
            if edit == "overwrite" {
                assert!(staging.assigned.try_recv().is_err(), "the overwritten TIFF's old pixels cannot publish");
            } else {
                staging.assert_assignment(destination);
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum ChangedRequest { Size, Profile, Role }

impl ChangedRequest {
    fn change(self, samples: &Samples, rig: &Rig) {
        match self {
            Self::Size => rig.detail_dim.store(5120, Ordering::Relaxed),
            Self::Profile => {
                rig.output.store(1, Ordering::Relaxed);
                rig.app.set_output_gamut(1);
            }
            Self::Role => {
                std::fs::write(samples.dir.join("scene.dng"), [0; 32]).unwrap();
                rig.raw.store(true, Ordering::Relaxed);
            }
        }
    }
}

#[test]
fn round245_changed_sharp_requests_reject_held_and_parked_pixels() {
    if !own_room(module_path!(), "round245_changed_sharp_requests_reject_held_and_parked_pixels") { return; }
    for parked in [false, true] {
        for change in [ChangedRequest::Size, ChangedRequest::Profile, ChangedRequest::Role] {
            let samples = Samples::new(&format!("request-{parked}-{change:?}"), 0);
            let rig = Rig::new();
            (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
            let worker = SharpWorker::new(&rig);
            let staging = SharpStaging::new();
            let mut hold = Some(HeldDecode::new(&samples.tiff));
            worker.request(&rig);
            hold.as_ref().unwrap().wait();
            if parked {
                drop(hold.take());
                staging.park(&rig, worker.wait());
            }
            samples.jpeg("ahead.jpg");
            change.change(&samples, &rig);
            compare_reread_land(&rig, &samples.dir);
            if matches!(change, ChangedRequest::Role) {
                assert!(rig.list()[*rig.current.borrow()].has_raw);
            }
            drop(hold);
            staging.stage(&rig, if parked { None } else { Some(worker.wait()) });
            assert!(staging.assigned.try_recv().is_err(), "{parked} / {change:?}: old pixels assigned");
            let (tx, new_requests) = channel();
            sharp_prefetch(&rig, &AtomicBool::new(false), &tx);
            assert_eq!(new_requests.try_recv().unwrap().place, *rig.current.borrow(),
                "{parked} / {change:?}: the new rendition remains requestable");
        }
    }
}

#[test]
fn round245_an_old_sharp_completion_does_not_clear_the_new_claim_at_its_place() {
    if !own_room(module_path!(), "round245_an_old_sharp_completion_does_not_clear_the_new_claim_at_its_place") { return; }
    let samples = Samples::new("claim-replacement", 0);
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    let worker = SharpWorker::new(&rig);
    let staging = SharpStaging::new();
    let hold = HeldDecode::new(&samples.tiff);
    worker.request(&rig);
    hold.wait();
    write_tiff_strip(&samples.tiff, 2, &[31, 73, 137, 229, 98, 189]);
    compare_reread_land(&rig, &samples.dir);
    assert_eq!(*rig.current.borrow(), 0);
    drop(hold);
    let obsolete_pixels = worker.wait();

    let hold = HeldDecode::new(&samples.tiff);
    worker.request(&rig);
    hold.wait();
    staging.stage(&rig, Some(obsolete_pixels));
    assert!(staging.assigned.try_recv().is_err(), "the old file version cannot publish");
    assert!(rig.detail.sent.borrow().contains(&0), "the replacement still owns the same place");
    assert_no_duplicate_sharp_request(&rig);
    drop(hold);
    staging.stage(&rig, Some(worker.wait()));
    let UploadJob::Detail { dt, .. } = staging.assigned.try_recv().unwrap() else { panic!("expect sharp upload") };
    assert_eq!((dt.id, dt.w, dt.h), (0, 2, 3));
    assert_eq!(dt.rgba[0], 31, "the replacement carried the new file's pixels");
}

#[test]
fn round245_queued_requests_start_on_the_selected_file_after_promotion() {
    if !own_room(module_path!(), "round245_queued_requests_start_on_the_selected_file_after_promotion") { return; }
    let samples = Samples::new("queued",34);
    let rig = Rig::new();
    let [first,nearby,full] = opening_stages(&samples);
    (rig.actions.apply_scan)(first);
    let (request_tx, request_rx) = channel();
    sharp_prefetch(&rig,&AtomicBool::new(false),&request_tx);
    support::pump_push_front(&mut rig.fast.pump.0.lock().unwrap(),0,true,false);
    (rig.actions.apply_scan)(nearby);
    (rig.actions.apply_scan)(full);
    let sharp = SharpWorker::new(&rig);
    sharp.requests.send(request_rx.try_recv().unwrap()).unwrap();
    let staging = SharpStaging::new();
    staging.stage(&rig,Some(sharp.wait()));
    staging.assert_assignment(34);
    let fast = FastStaging::new();
    let (worker,decoded,count) = start_fast_worker(&rig,false);
    assert!(worker.join().unwrap());
    fast.tick(&rig,&decoded);
    let job = fast.assigned.try_recv().unwrap();
    drain_uploads(&rig,[fast_done(job)],support::PublishGate::Full);
    let mut stage = StagePictures::default();
    stage.tick(&rig);
    assert_eq!(stage.assignments,[(34,CORNERS.to_vec())]);
    assert_eq!(count.load(Ordering::Relaxed),1);
}

#[test]
fn round245_a_setting_changed_after_the_list_lands_is_checked_at_delivery() {
    if !own_room(module_path!(), "round245_a_setting_changed_after_the_list_lands_is_checked_at_delivery") { return; }
    for uploading in [false,true] {
        for change in [ChangedRequest::Size,ChangedRequest::Profile,ChangedRequest::Role] {
            let samples = Samples::new(&format!("after-landing-{uploading}-{change:?}"),0);
            if matches!(change,ChangedRequest::Role) {
                std::fs::write(samples.dir.join("scene.dng"), [0;32]).unwrap();
            }
            let rig = Rig::new();
            (rig.actions.apply_scan)(open_scan(&samples.dir,1));
            let sharp = SharpWorker::new(&rig);
            let staging = SharpStaging::new();
            sharp.request(&rig);
            let mut frame = Some(sharp.wait());
            let uploaded = uploading.then(|| {
                staging.stage(&rig,frame.take());
                sharp_done(staging.assert_assignment(0))
            });
            samples.jpeg("ahead.jpg");
            compare_reread_land(&rig,&samples.dir);
            let place = samples.index(&rig.list());
            assert_eq!(place,1);
            if uploading { assert_eq!(rig.detail.uploading.get(),Some(place)); }
            else { assert!(rig.detail.sent.borrow().contains(&place)); }
            match change {
                ChangedRequest::Size => rig.detail_dim.store(4096,Ordering::Relaxed),
                ChangedRequest::Profile => rig.output.store(1,Ordering::Relaxed),
                ChangedRequest::Role => rig.raw.store(true,Ordering::Relaxed),
            }
            if let Some(done) = uploaded { drain_uploads(&rig,[done],support::PublishGate::Full); }
            else { staging.stage(&rig,frame); }
            assert!(staging.assigned.try_recv().is_err());
            assert!(rig.detail.cache.borrow().is_empty());
            assert!(rig.detail.uploading.get().is_none() && rig.detail.sent.borrow().is_empty());
        }
    }
}

#[test]
fn round245_gpu_parked_sharp_upload_checks_the_reread_and_live_rendition() {
    if !own_room(module_path!(), "round245_gpu_parked_sharp_upload_checks_the_reread_and_live_rendition") { return; }
    for edit in ["unrelated", "same-stem", "overwrite", "size", "profile", "role"] {
        let samples = Samples::new(&format!("gpu-parked-{edit}"), 2);
        let rig = Rig::new();
        (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
        let source_at = samples.index(&rig.list());
        assert_eq!(source_at, 2);
        (rig.navigation.prime_jump())(source_at);
        let worker = SharpWorker::new(&rig);
        let staging = SharpStaging::new();
        worker.request(&rig);
        staging.stage(&rig, Some(worker.wait()));
        let tiff = sharp_done(staging.assert_assignment(source_at));

        // While the person is looking at the first JPEG, a different completion uses the
        // drain's allowance. The TIFF waits in the real carried-finish buffer.
        (rig.navigation.prime_jump())(0);
        let filler = UploadDone::Fast {
            ticket: Default::default(), id: 1, gen: rig.memory.generation().load(Ordering::Relaxed),
            w: 1, h: 1, blur: Arc::from([]), bw: 0, bh: 0, dim: 2048, sup: false,
            gamut: Gamut::Srgb, dst: Gamut::from_i32(1), prof_gen: 0, turns: 0,
            texture: support::Landed::from_pixels(1, 1, vec![0; 4]), rgba: Arc::from([]),
            l2: support::L2Deposit::Frame,
        };
        drain_uploads(&rig, [filler, tiff], support::PublishGate::Park);
        assert_eq!(rig.parked_done.borrow().len(), 1, "the real drain parked the TIFF texture");
        (rig.navigation.prime_jump())(source_at);
        match edit {
            "unrelated" => samples.jpeg("a.jpg"),
            "same-stem" => samples.jpeg("scene.jpg"),
            "overwrite" => write_tiff(&samples.tiff, &[83, 21, 40, 56, 166]),
            other => {
                samples.jpeg("a.jpg");
                match other {
                    "size" => ChangedRequest::Size,
                    "profile" => ChangedRequest::Profile,
                    "role" => ChangedRequest::Role,
                    _ => unreachable!(),
                }.change(&samples, &rig);
            }
        }
        compare_reread_land(&rig, &samples.dir);
        let at = samples.index(&rig.list());
        assert_eq!(*rig.current.borrow(), at);
        drain_uploads(&rig, [], support::PublishGate::Full);
        let mut stage = StagePictures::default();
        stage.tick(&rig);
        if matches!(edit, "unrelated" | "same-stem") {
            assert_eq!(stage.assignments, [(at, CORNERS.to_vec())], "{edit}");
        } else {
            assert!(stage.assignments.is_empty(), "{edit}: the obsolete texture reached the stage");
        }
    }
}

struct FastStaging {
    buffered: RefCell<VecDeque<Decoded>>,
    upload: SyncSender<UploadJob>,
    assigned: Receiver<UploadJob>,
}

impl FastStaging {
    fn new() -> Self {
        let (upload, assigned) = sync_channel(1);
        Self { buffered: RefCell::default(), upload, assigned }
    }

    fn tick(&self, rig: &Rig, decoded: &Receiver<Decoded>) {
        render_upload::step_upload_fast(
            *rig.current.borrow(), rig.list().len(), rig.memory.generation().load(Ordering::Relaxed),
            decoded, &self.buffered, true, &rig.fast, &rig.comparison.compare,
            &rig.comparison.cmp_a_idx, &rig.comparison.cmp_b_idx, &rig.output, &AtomicBool::new(false),
            &self.upload, &rig.rot, false,
        );
    }

    fn park(&self, rig: &Rig, decoded: &Receiver<Decoded>) {
        self.upload.try_send(UploadJob::Backdrop { rgba: Vec::new(), w: 1, h: 1 }).unwrap();
        self.tick(rig, decoded);
        assert!(matches!(self.assigned.try_recv().unwrap(), UploadJob::Backdrop { .. }));
        assert_eq!(self.buffered.borrow().len(), 1);
    }
}

fn start_fast_worker(rig: &Rig, enqueue: bool) -> (std::thread::JoinHandle<bool>, Receiver<Decoded>, Arc<AtomicUsize>) {
    let (tx, decoded) = sync_channel(4);
    let (derive_tx, _) = sync_channel(1);
    let decodes = Arc::new(AtomicUsize::new(0));
    let ctx = crate::FastWorkerCtx {
        camera: Some(rig.fast.camera.worker(rig.film.sources.clone())), pump: rig.fast.pump.clone(), cur_atomic: rig.cur_atomic.clone(),
        hover_ask: rig.fast.hover_ask.clone(), tx, shots: rig.shots.clone(),
        generation: rig.memory.generation().clone(), scrub_dim_atomic: rig.scrub_dim.clone(),
        fast_super: Arc::new(AtomicBool::new(false)), async_blur: Arc::new(AtomicBool::new(false)),
        frost_thumb: Arc::new(AtomicBool::new(false)), frost_map: Arc::new(Mutex::new(HashMap::new())),
        frost_misses: Arc::new(AtomicUsize::new(0)), fast_decodes: decodes.clone(),
        fast_memory: rig.fast.memory.clone(), fast_failed: rig.fast.failed.clone(), orient_cache: Arc::new(Mutex::new(OrientCache::new())),
        detail_dim: rig.detail_dim.clone(), adapt_max: 2880, raw_mode: rig.raw.clone(),
        det_epoch: rig.detail_epoch.clone(), derive_tx, cloud_skipped: rig.film.cloud_skipped.clone(),
    };
    let expected = *rig.current.borrow();
    let (index, regime, local_only, ticket) = {
        let mut pump = rig.fast.pump.0.lock().unwrap();
        if enqueue { support::pump_push_front(&mut pump, expected, false, false); }
        pump.pop_request(0).unwrap()
    };
    assert_eq!(index, expected);
    let worker = std::thread::spawn(move || crate::run_fast_request(&ctx, index, regime, local_only, ticket, |_| false));
    (worker, decoded, decodes)
}

fn jpeg_samples(tag: &str, neighbours: usize) -> (Samples, PathBuf) {
    let samples = Samples::new(tag, neighbours);
    std::fs::remove_file(&samples.tiff).unwrap();
    let path = samples.dir.join("scene.jpg");
    let jpeg = |w, h, tone| falcon_decode::encode_jpeg_rgb(&vec![tone; (w * h * 3) as usize], w, h, 90).unwrap();
    let bytes = crate::camera_view::jpeg_with_preview(&jpeg(1024, 768, 125), &jpeg(320, 240, 210));
    std::fs::write(&path, bytes).unwrap();
    (samples, path)
}

fn configure_jpeg(rig: &Rig) {
    rig.app.set_ultrafast(false);
    rig.fast.camera.configure(&rig.app, [Some(*rig.current.borrow()), None],
        rig.memory.generation().load(Ordering::Relaxed), rig.scrub_dim.load(Ordering::Relaxed),
        false, false, 64 << 20);
}

fn publish_jpeg(rig: &Rig, staging: &FastStaging, decoded: &Receiver<Decoded>) {
    staging.tick(rig, decoded);
    let job = staging.assigned.try_recv().expect("JPEG assigned to upload at its current place");
    drain_uploads(rig, [fast_done(job)], support::PublishGate::Full);
}

fn request_jpeg(rig: &Rig) {
    let at = *rig.current.borrow();
    rig.fast.camera.schedule_queue(&VecDeque::from([at]), &HashSet::new(), &rig.fast.cache.borrow());
    let (worker, decoded, count) = start_fast_worker(rig, true);
    assert!(worker.join().unwrap());
    publish_jpeg(rig, &FastStaging::new(), &decoded);
    assert_eq!(count.load(Ordering::Relaxed), 1);
}

fn first_picture(rig: &Rig, at: usize) -> slint::Image {
    assert_eq!(*rig.current.borrow(), at);
    // The landing clears the shown record, so every check starts with a fresh display tick.
    let mut stage = StagePictures::default();
    stage.tick(rig);
    assert!(!rig.app.get_stage_stale(), "the loading layer must not darken the picture");
    assert!(stage.standin.get() && !rig.app.get_photo_ready());
    let cache = rig.fast.cache.borrow();
    let entry = cache.get(&at).expect("the quick picture follows its photo");
    assert!(entry.rendition.temporary());
    assert_eq!((entry.w, entry.h), (320, 240));
    assert_eq!(rig.app.get_photo(), entry.img);
    let bucket = rig.scrub_dim.load(Ordering::Relaxed);
    assert_eq!(rig.fast.camera.class(at, Some(entry), bucket, 0), Some(true));
    assert_eq!(rig.l2.borrow().browsing_entry(at, bucket).unwrap().rendition, entry.rendition);
    entry.img.clone()
}

#[test]
fn round253_jpeg_first_picture_stays_through_both_lists_until_replaced() {
    if !own_room(module_path!(), "round253_jpeg_first_picture_stays_through_both_lists_until_replaced") { return; }
    let (samples, path) = jpeg_samples("253-ready", 34);
    let [first, nearby, full] = opening_stages_for(&samples, &path);
    let rig = Rig::new();
    (rig.actions.apply_scan)(first);
    configure_jpeg(&rig);
    request_jpeg(&rig);
    let picture = first_picture(&rig, 0);
    for (list, at) in [(nearby, 2), (full, 34)] {
        (rig.actions.apply_scan)(list);
        assert_eq!(first_picture(&rig, at), picture);
    }
    request_jpeg(&rig);
    let mut stage = StagePictures::default();
    stage.tick(&rig);
    assert!(rig.app.get_photo_ready() && !stage.standin.get());
    assert_eq!(rig.app.get_photo().size().width, 1024);
    assert_eq!(rig.fast.cache.borrow().get(&34).unwrap().rendition, crate::camera_view::Rendition::Main);
}

fn jpeg_in_flight(tag: &str, during_read: bool) {
    let (samples, path) = jpeg_samples(tag, 34);
    let [first, nearby, full] = opening_stages_for(&samples, &path);
    let rig = Rig::new();
    (rig.actions.apply_scan)(first);
    configure_jpeg(&rig);
    let staging = FastStaging::new();
    let hold = during_read.then(|| HeldDecode::new(&path));
    let (worker, decoded, count) = start_fast_worker(&rig, true);
    if let Some(hold) = hold {
        hold.wait();
        (rig.actions.apply_scan)(nearby);
        drop(hold);
        assert!(worker.join().unwrap());
    } else {
        assert!(worker.join().unwrap());
        staging.park(&rig, &decoded);
        (rig.actions.apply_scan)(nearby);
    }
    assert_eq!(*rig.current.borrow(), 2);
    staging.tick(&rig, &decoded);
    let job = staging.assigned.try_recv().expect("quick picture reached upload after nearby list");
    (rig.actions.apply_scan)(full);
    drain_uploads(&rig, [fast_done(job)], support::PublishGate::Full);
    first_picture(&rig, 34);
    assert_eq!(count.load(Ordering::Relaxed), 1);
}

#[test]
fn round253_jpeg_landing_during_the_read() {
    if !own_room(module_path!(), "round253_jpeg_landing_during_the_read") { return; }
    jpeg_in_flight("253-reading", true);
}

#[test]
fn round253_jpeg_landing_while_waiting_to_upload() {
    if !own_room(module_path!(), "round253_jpeg_landing_while_waiting_to_upload") { return; }
    jpeg_in_flight("253-waiting", false);
}

#[test]
fn round253_jpeg_reread_keeps_the_first_picture_even_while_zoomed() {
    if !own_room(module_path!(), "round253_jpeg_reread_keeps_the_first_picture_even_while_zoomed") { return; }
    for zoom in [1., 2.] {
        let (samples, _) = jpeg_samples(&format!("253-reread-{zoom}"), 0);
        let rig = Rig::new();
        (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
        configure_jpeg(&rig);
        request_jpeg(&rig);
        let picture = first_picture(&rig, 0);
        rig.app.set_zoom_always_sharp(false);
        rig.app.set_zoom(zoom);
        samples.jpeg("ahead.jpg");
        compare_reread_land(&rig, &samples.dir);
        assert_eq!(rig.app.get_zoom(), zoom);
        assert_eq!(first_picture(&rig, 1), picture);
    }
}

#[test]
fn round253_jpeg_reread_drops_a_replaced_or_turned_picture() {
    if !own_room(module_path!(), "round253_jpeg_reread_drops_a_replaced_or_turned_picture") { return; }
    for turn in [false, true] {
        let (samples, _) = jpeg_samples(&format!("253-changed-{turn}"), 0);
        let rig = Rig::new();
        (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
        configure_jpeg(&rig);
        request_jpeg(&rig);
        first_picture(&rig, 0);
        if turn {
            rig.rot.set_delta(&rig.list()[0].name, 0, 1);
        } else {
            samples.jpeg("scene.jpg");
        }
        samples.jpeg("ahead.jpg");
        compare_reread_land(&rig, &samples.dir);
        assert_eq!(*rig.current.borrow(), 1);
        assert_eq!(rig.rot.delta_of(1), u8::from(turn));
        assert!(rig.fast.cache.borrow().get(&1).is_none());
        if !turn { assert!(rig.l2.borrow().browsing_entry(1, 0).is_none()); }
    }
}

#[test]
fn round245_browsing_tiff_follows_rereads_while_running_or_waiting_to_upload() {
    if !own_room(module_path!(), "round245_browsing_tiff_follows_rereads_while_running_or_waiting_to_upload") { return; }
    for parked in [false, true] {
        for edit in ["unrelated", "same-stem", "overwrite", "size", "profile", "role"] {
            let samples = Samples::new(&format!("browsing-{parked}-{edit}"), 0);
            let rig = Rig::new();
            (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
            let staging = FastStaging::new();
            let hold = HeldDecode::new(&samples.tiff);
            let (worker, decoded, decodes) = start_fast_worker(&rig,true);
            let (mut worker, mut hold) = (Some(worker), Some(hold));
            hold.as_ref().unwrap().wait();
            if parked {
                drop(hold.take());
                assert!(worker.take().unwrap().join().unwrap());
                staging.park(&rig, &decoded);
            }
            match edit {
                "unrelated" => samples.jpeg("ahead.jpg"),
                "same-stem" => samples.jpeg("scene.jpg"),
                "overwrite" => write_tiff(&samples.tiff, &[83, 21, 40, 56, 166]),
                "size" => {
                    samples.jpeg("ahead.jpg");
                    rig.scrub_dim.store(4096, Ordering::Relaxed);
                }
                "role" | "profile" => {
                    samples.jpeg("ahead.jpg");
                    if edit == "role" { ChangedRequest::Role } else { ChangedRequest::Profile }.change(&samples, &rig);
                }
                _ => unreachable!(),
            }
            compare_reread_land(&rig, &samples.dir);
            let at = samples.index(&rig.list());
            assert_eq!(*rig.current.borrow(), at);
            drop(hold);
            if let Some(worker) = worker { worker.join().unwrap(); }
            staging.tick(&rig, &decoded);
            if matches!(edit, "unrelated" | "same-stem") {
                let job = staging.assigned.try_recv().expect("the browsing TIFF was assigned to upload");
                drain_uploads(&rig, [fast_done(job)], support::PublishGate::Full);
                let mut stage = StagePictures::default();
                stage.tick(&rig);
                assert_eq!(stage.assignments, [(at, CORNERS.to_vec())], "{parked} / {edit}");
                assert_eq!(decodes.load(Ordering::Relaxed), 1, "the TIFF decoded once");
            } else {
                assert!(staging.assigned.try_recv().is_err(), "{parked} / {edit}: old browsing pixels assigned");
            }
        }
    }
}

/// A thumbnail and a browsing request arrive while the sharp worker
/// has the local TIFF open. Both give their worker back and later publish
/// through their own channels, with no second trip through the strips.
#[test]
fn round274_sharp_browse_and_tile_use_their_own_channels() {
    if !own_room(module_path!(), "round274_sharp_browse_and_tile_use_their_own_channels") { return; }
    use crate::work_room::{Attempt, Pool, Tile};
    let samples = Samples::new("joint", 0);
    falcon_decode::huge_tiff::write(&samples.tiff, false, (4096, 3072), 0);
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    rig.detail_dim.store(2048, Ordering::Relaxed);
    rig.scrub_dim.store(2560, Ordering::Relaxed);
    let sharp = SharpWorker::new(&rig);
    let (thumb, tiles) = crate::png_pool_tests::context(falcon_decode::scan_folder(&samples.dir).unwrap());
    let tile = Tile::new(true);
    let ask = || crate::run_thumb_job_in(&thumb, support::ThumbReq::explicit(0, 0, 0),
        crate::thumb_budget::shared_ref(), crate::thumb_budget::Visibility::Fixed(true), None,
        Attempt { tile: tile.clone(), wake: Arc::new(|| {}), pool: Pool::Visible, width: 2, defer: Box::new(|_| {}) });
    let starts = Arc::new(AtomicUsize::new(0));
    let count = starts.clone();
    let file = samples.tiff.clone();
    let hold = HeldDecode::new(&samples.tiff);
    *falcon_decode::admission::BEFORE_BANDS.lock().unwrap() = Some(Arc::new(move |path| {
        if path == file {
            count.fetch_add(1, Ordering::Relaxed);
            round245_detail_decoded(Some(path));
        }
    }));
    sharp.request(&rig);
    hold.wait();
    let (browse, _, _) = start_fast_worker(&rig, true);
    assert!(!browse.join().unwrap());
    assert!(rig.fast.pump.0.lock().unwrap().deferred.contains_key(&0));
    ask();
    assert!(tile.pending.lock().unwrap().is_some());
    drop(hold);
    let detail = sharp.wait();
    assert_eq!((detail.w, detail.h), (2048, 1536));
    let (browse, frames, _) = start_fast_worker(&rig, false);
    assert!(browse.join().unwrap());
    let fast = frames.recv_timeout(WAIT).unwrap();
    assert_eq!((fast.w, fast.h), (1280, 960));
    ask();
    let (_, _, _, w, h, _, _, _) = tiles.recv_timeout(WAIT).unwrap();
    assert_eq!((w, h), (256, 192));
    *falcon_decode::admission::BEFORE_BANDS.lock().unwrap() = None;
    assert_eq!(starts.load(Ordering::Relaxed), 1);
}

#[test]
fn round279_same_size_first_and_proper_reach_the_stage_in_one_job() {
    if !own_room(module_path!(), "round279_same_size_first_and_proper_reach_the_stage_in_one_job") { return; }
    let samples = Samples::new("passes279", 0);
    std::fs::remove_file(&samples.tiff).unwrap();
    let path = samples.dir.join("passes.jpg");
    let mut encoder = jpeg_encoder::Encoder::new(std::fs::File::create(&path).unwrap(), 90);
    encoder.set_progressive_scans(4);
    let mut seed = 53u32;
    let pixels: Vec<_> = (0..2048 * 1024 * 3)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 24) as u8
        })
        .collect();
    encoder.encode(&pixels, 2048, 1024, jpeg_encoder::ColorType::Rgb).unwrap();
    first_and_proper(&samples, 1024, 256);
}

#[test]
fn round280_jxl_first_then_proper_on_stage() {
    if !own_room(module_path!(), "round280_jxl_first_then_proper_on_stage") { return; }
    let samples = Samples::new("passes280", 0);
    std::fs::remove_file(&samples.tiff).unwrap();
    std::fs::write(samples.dir.join("turn.jxl"), falcon_decode::JXL_TURN).unwrap();
    // This worker uses the half-size stop. The codestream turns it upright.
    first_and_proper(&samples, 511, 64);
}

fn first_and_proper(samples: &Samples, cap: u32, width: u32) {
    for ultra in [false, true] {
        let rig = Rig::new();
        (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
        rig.scrub_dim.store(256, Ordering::Relaxed);
        rig.film.sources.set_detail_cap(cap);
        rig.app.set_ultrafast(ultra);
        rig.fast.camera.configure(
            &rig.app,
            [Some(0), None],
            rig.memory.generation().load(Ordering::Relaxed),
            256,
            false,
            false,
            64 << 20,
        );
        let (worker, decoded, count) = start_fast_worker(&rig, true);
        assert!(worker.join().unwrap());
        let staging = FastStaging::new();
        let mut stage = StagePictures::default();
        publish_jpeg(&rig, &staging, &decoded);
        stage.tick(&rig);
        assert!(rig.fast.cache.borrow().get(&0).unwrap().rendition.rough());
        assert!(stage.standin.get() && !rig.app.get_photo_ready());
        let size = rig.app.get_photo().size();
        assert_eq!(size.width, width);
        publish_jpeg(&rig, &staging, &decoded);
        stage.tick(&rig);
        assert_eq!(rig.app.get_photo().size(), size);
        assert!(rig.app.get_photo_ready() && !stage.standin.get());
        assert!(!rig.fast.cache.borrow().get(&0).unwrap().rendition.temporary());
        assert!(!rig.l2.borrow().browsing_entry(0, 256).unwrap().rendition.temporary());
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }
}

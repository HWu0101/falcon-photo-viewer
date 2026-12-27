//! Native zoom sources and crops across the real opening and reread landings.

use super::*;
use crate::support::{RoiReq, RoiRes, RoiYuvRes};

const SMALL: u32 = 512;
const NEW_CORNERS: [u8; 4] = [250, 175, 123, 53];
const ZOOM_WAIT: Duration = Duration::from_secs(180);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ZoomEvent { Rgb, CardRgb, Planes, Cropping, Prepared, PreparationFinished }

struct Observation {
    path: PathBuf,
    events: Sender<ZoomEvent>,
    hold: Option<(ZoomEvent, Receiver<()>)>,
}

static OBSERVATIONS: Mutex<Vec<Observation>> = Mutex::new(Vec::new());

pub(crate) fn round248_zoom_event(path: Option<&Path>, event: ZoomEvent) {
    let mut observations = OBSERVATIONS.lock().unwrap();
    let Some(probe) = observations.iter_mut().find(|probe| Some(probe.path.as_path()) == path) else { return };
    let hold = probe.hold.take_if(|(at, _)| *at == event);
    if event != ZoomEvent::Cropping || hold.is_some() { let _ = probe.events.send(event); }
    drop(observations);
    if let Some((_, release)) = hold {
        let _ = release.recv();
    }
}

struct ZoomProbe {
    path: PathBuf,
    events: Receiver<ZoomEvent>,
    release: Option<SyncSender<()>>,
}

impl ZoomProbe {
    fn watch(path: &Path, pause_at: Option<ZoomEvent>) -> Self {
        let (tx, events) = channel();
        let (release, hold) = sync_channel(1);
        OBSERVATIONS.lock().unwrap().push(Observation {
            path: path.to_owned(), events: tx, hold: pause_at.map(|event| (event, hold)),
        });
        Self { path: path.to_owned(), events, release: Some(release) }
    }

    fn expect(&self, event: ZoomEvent) {
        assert_eq!(self.events.recv_timeout(ZOOM_WAIT).unwrap(), event);
    }

    fn release(&mut self) {
        self.release.take();
    }

    fn quiet(&self) {
        assert_eq!(self.events.try_iter().collect::<Vec<_>>(), [], "no duplicate full-size source work");
    }
}

impl Drop for ZoomProbe {
    fn drop(&mut self) {
        self.release();
        OBSERVATIONS.lock().unwrap().retain(|probe| probe.path != self.path);
    }
}

fn striped(path: &Path, w: u32, h: u32, corners: [u8; 4]) {
    let mut pixels = vec![0; (w * h) as usize];
    for (row, pixels) in pixels.chunks_exact_mut(w as usize).enumerate() {
        let [left, right] = if row < h as usize / 2 { [corners[0], corners[1]] } else { [corners[2], corners[3]] };
        let (a, b) = pixels.split_at_mut(w as usize / 2);
        a.fill(left);
        b.fill(right);
    }
    write_tiff_strip(path, w, &pixels);
}

fn coloured_jpeg(path: &Path, size: u16, red: u8) {
    let pixels = [red, 45, 90].repeat(usize::from(size).pow(2));
    let mut writer = jpeg_encoder::Encoder::new(std::fs::File::create(path).unwrap(), 90);
    writer.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
    writer.encode(&pixels, size, size, jpeg_encoder::ColorType::Rgb).unwrap();
}

fn position(rig: &Rig, path: &Path) -> usize {
    rig.list().iter().position(|shot| shot.jpg.as_deref() == Some(path)).unwrap()
}

#[derive(Clone, Copy, Debug)]
enum RereadEdit { Unrelated, SameStem, Overwrite }

impl RereadEdit {
    const ALL: [Self; 3] = [Self::Unrelated, Self::SameStem, Self::Overwrite];

    fn apply(self, samples: &Samples, path: &Path) {
        match self {
            Self::Unrelated => samples.jpeg("ahead.jpg"),
            Self::SameStem if path == samples.tiff => samples.jpeg("scene.jpg"),
            Self::SameStem => coloured_jpeg(&path.with_extension("jpeg"), SMALL as u16, 26),
            Self::Overwrite if path == samples.tiff => striped(path, SMALL + 4, SMALL, NEW_CORNERS),
            Self::Overwrite => coloured_jpeg(path, (SMALL + 4) as u16, 26),
        }
    }

    fn changes_source(self) -> bool { matches!(self, Self::Overwrite) }
}

/// Run the real single or Compare tick, source worker and upload admission. As in round 245, the
/// testing backend substitutes pixel-backed texture import so it can inspect the actual overlays.
struct ZoomRig {
    requests: Sender<RoiReq>,
    dims: Sender<(usize, u64)>,
    dimensions: Receiver<tick::DimsAnswer>,
    results: Receiver<RoiRes>,
    yuv_results: Receiver<RoiYuvRes>,
    busy: Arc<AtomicBool>,
    upload: SyncSender<UploadJob>,
    assigned: Receiver<UploadJob>,
    clock: Cell<Instant>,
    last_view: Cell<(f32, f32, f32)>,
    settle: RefCell<Instant>,
    motion: RefCell<Instant>,
    cap: Cell<u32>,
    max: Cell<u32>,
}

impl ZoomRig {
    fn new(rig: &Rig, nvjpeg: Option<falcon_nvjpeg::NvjpegContext>) -> Self {
        let (requests, request_rx) = channel();
        let (dims, dims_rx) = channel();
        let (dims_tx, dimensions) = channel();
        window_render::start_dims(&rig.shots, rig.memory.generation(), &dims_tx, dims_rx);
        let (result_tx, results) = sync_channel(32);
        let (yuv_tx, yuv_results) = sync_channel(32);
        let (upload, assigned) = sync_channel(32);
        let busy = Arc::default();
        let accelerated = Arc::new(AtomicBool::new(nvjpeg.is_some()));
        window_render::start_roi(&rig.shots, rig.memory.generation(), &result_tx, &yuv_tx, &busy,
            &Arc::new([AtomicU32::new(0), AtomicU32::new(0)]), &rig.roi, &rig.output,
            &accelerated, &accelerated, nvjpeg, request_rx, 2);
        let now = Instant::now();
        rig.app.set_roi_hi_res(true);
        rig.app.set_stage_under_on(false);
        Self { requests, dims, dimensions, results, yuv_results, busy, upload, assigned, clock: Cell::new(now),
            last_view: Cell::default(), settle: RefCell::new(now), motion: RefCell::new(now),
            cap: Cell::new(96), max: Cell::new(512) }
    }

    fn tick(&self, rig: &Rig) {
        let list = rig.list();
        navigation::step_bookkeeping(&rig.app, self.clock.get(), &rig.current, &rig.navigation.last_seen,
            &rig.navigation.last_motion, &rig.roi.region, &rig.roi.tiles, &list, &*rig.review,
            &*rig.review, &rig.comparison.compare, &rig.navigation.pan_carry);
        // The frame puts these back after scan bookkeeping and before its ROI steps.
        rig.roi.tiles.borrow_mut().append(&mut rig.roi.kept_tiles.borrow_mut());
        let gen = rig.memory.generation().load(Ordering::Relaxed);
        let current = *rig.current.borrow();
        let places = if rig.comparison.compare.get() {
            [rig.comparison.cmp_a_idx.get(), rig.comparison.cmp_b_idx.get()]
        } else { [current; 2] };
        for i in places {
            if i >= list.len() || rig.roi.src.borrow().contains_key(&i)
                || (!list[i].has_jpg && rig.roi.raw_src.borrow().contains_key(&i)) { continue; }
            self.dims.send((i, gen)).unwrap();
            let answer = self.dimensions.recv_timeout(ZOOM_WAIT).unwrap();
            assert_eq!((answer.0, answer.1), (i, gen));
            tick::record_dims(answer, gen, &rig.roi);
        }
        let dims_tx = &self.dims;
        // Above, we synchronously ran each probe the interface would queue once.
        let dims_requested = RefCell::new(places.into_iter().collect());
        let raw = rig.raw.load(Ordering::Relaxed);
        let now = self.clock.get() + Duration::from_secs(2);
        // Present an already settled pose. A synthetic clock keeps wait durations out of the test.
        let pan = if rig.comparison.compare.get() {
            (rig.app.get_cmp_pan_fx(), rig.app.get_cmp_pan_fy())
        } else { (rig.app.get_pan_x(), rig.app.get_pan_y()) };
        self.last_view.set((rig.app.get_zoom(), pan.0, pan.1));
        if rig.comparison.compare.get() {
            roi::step_roi_compare(&rig.app, list.len(), now, gen, &rig.navigation.scrubbing,
                &rig.comparison.compare, &self.last_view, &self.settle, &self.motion, 0,
                &rig.comparison.cmp_a_idx, &rig.comparison.cmp_b_idx, &rig.roi, &dims_requested,
                dims_tx, &self.busy, &self.requests, &self.cap, &self.max, &Cell::new(1.), raw, &rig.rot, &list);
        } else {
            roi::step_roi_single(&rig.app, *rig.current.borrow(), list.len(), now, gen, &rig.navigation.scrubbing,
                &rig.comparison.compare, &self.last_view, &self.settle, &self.motion, 0, &rig.roi,
                &dims_requested, dims_tx, &self.busy, &self.requests, &self.cap, &self.max, 64 << 20,
                &Cell::new(1.), raw, &RefCell::new(render_display::AnimatedGifs::default()), &rig.rot, &list);
        }
        self.clock.set(now);
    }

    /// Refresh the live request and choose display overlays while leaving dispatch stopped, as when
    /// the old worker is still occupied and the publication gate is evaluating its result.
    fn inspect(&self, rig: &Rig) {
        self.wait();
        self.busy.store(true, Ordering::Relaxed);
        self.tick(rig);
        self.busy.store(false, Ordering::Relaxed);
    }

    fn wait(&self) {
        let deadline = Instant::now() + ZOOM_WAIT;
        while self.busy.load(Ordering::Relaxed) {
            assert!(Instant::now() < deadline, "the real ROI worker did not finish");
            std::thread::yield_now();
        }
    }

    fn stage(&self, rig: &Rig) -> Vec<UploadJob> {
        self.wait();
        let cur_gamut = Gamut::from_i32(rig.output.load(Ordering::Relaxed) as i32);
        // The worker requests up to nine tiles per single view and the UI sends two per tick.
        for _ in 0..5 {
            roi::step_upload_roi(*rig.current.borrow(), rig.list().len(),
                rig.memory.generation().load(Ordering::Relaxed), cur_gamut, &self.results, &self.yuv_results,
                true, &rig.comparison.compare, &rig.comparison.cmp_a_idx, &rig.comparison.cmp_b_idx,
                &self.upload, &rig.rot, &rig.app, (self.max.get(), 1.));
        }
        self.assigned.try_iter().collect()
    }

    fn present(&self, rig: &Rig, jobs: Vec<UploadJob>) {
        drain_at_zoom_size(rig, jobs.into_iter().map(|job| {
            let UploadJob::Roi(mut r) = job else { panic!("expected RGB crop") };
            let (rgba, w, h) = falcon_decode::rotate_rgba(&std::mem::take(&mut r.rgba), r.w, r.h, r.turns);
            (r.w, r.h) = (w, h);
            UploadDone::Roi { r, texture: support::Landed::from_pixels(w, h, rgba) }
        }), support::PublishGate::Full, (self.max.get(), 1.));
        self.inspect(rig);
    }
}

fn setup_stage(rig: &Rig) {
    rig.app.set_welcome_open(false);
    rig.app.set_grid_open(false);
    rig.app.set_empty_state(false);
    rig.app.set_film_visible(false);
    rig.app.set_img_aspect(1.);
}

fn zoom_into_quadrant(rig: &Rig, right: bool) {
    rig.app.set_zoom(4.);
    rig.app.set_pan_x((if right { -0.35 } else { 0.35 }) * (rig.app.get_img_w() - rig.app.get_stage_w()));
    rig.app.set_pan_y(0.35 * (rig.app.get_img_h() - rig.app.get_stage_h()));
}

fn red_at_centre(image: slint::Image) -> u8 {
    let p = image.to_rgba8().expect("the displayed crop has pixels");
    let idx = (p.height() / 2 * p.width() + p.width() / 2) as usize * 4;
    p.as_bytes()[idx]
}

fn assert_single_overlay(rig: &Rig, expected: u8) -> [f32; 4] {
    assert!(rig.app.get_region_active(), "the crop reached the single-photo overlay");
    assert_eq!(red_at_centre(rig.app.get_region_photo()), expected);
    [rig.app.get_region_u0(), rig.app.get_region_v0(), rig.app.get_region_u1(), rig.app.get_region_v1()]
}

#[test]
fn round248_ready_tiff_source_and_visible_crop_follow_the_photo() {
    if !own_room(module_path!(), "round248_ready_tiff_source_and_visible_crop_follow_the_photo") { return; }
    for edit in RereadEdit::ALL {
        let samples = Samples::new(&format!("248-ready-tiff-{edit:?}"), 0);
        striped(&samples.tiff, SMALL, SMALL, CORNERS);
        let rig = Rig::new();
        (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
        setup_stage(&rig);
        let zoom = ZoomRig::new(&rig, None);
        let probe = ZoomProbe::watch(&samples.tiff, None);
        zoom_into_quadrant(&rig, false);
        zoom.tick(&rig);
        zoom.present(&rig, zoom.stage(&rig));
        let before = assert_single_overlay(&rig, CORNERS[0]);
        probe.expect(ZoomEvent::Rgb);

        edit.apply(&samples, &samples.tiff);
        compare_reread_land(&rig, &samples.dir);
        assert_eq!(*rig.current.borrow(), samples.index(&rig.list()));
        zoom.inspect(&rig);
        if edit.changes_source() {
            assert!(!rig.app.get_region_active(), "the overwritten TIFF's old crop must leave the stage");
        } else {
            assert_eq!(assert_single_overlay(&rig, CORNERS[0]), before);
        }
        // A changed output size is another crop from this source. Clear the published tiles as the
        // display cap control does, so this assertion measures the source reuse itself.
        rig.roi.clear_developed();
        rig.app.set_region_active(false);
        rig.roi.region.borrow_mut().take();
        zoom.max.set(128);
        zoom_into_quadrant(&rig, true);
        zoom.tick(&rig);
        zoom.present(&rig, zoom.stage(&rig));
        if edit.changes_source() {
            assert_single_overlay(&rig, NEW_CORNERS[1]);
            probe.expect(ZoomEvent::Rgb);
        } else {
            assert_single_overlay(&rig, CORNERS[1]);
        }
        probe.quiet();
        zoom.tick(&rig);
        assert!(zoom.stage(&rig).is_empty(), "the covering tile already satisfies the live view");
    }
}

#[test]
fn round248_explicit_source_decode_finishes_for_its_current_photo() {
    if !own_room(module_path!(), "round248_explicit_source_decode_finishes_for_its_current_photo") { return; }
    for edit in RereadEdit::ALL {
        let samples = Samples::new(&format!("248-flight-tiff-{edit:?}"), 0);
        striped(&samples.tiff, SMALL, SMALL, CORNERS);
        let rig = Rig::new();
        (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
        setup_stage(&rig);
        let zoom = ZoomRig::new(&rig, None);
        let mut probe = ZoomProbe::watch(&samples.tiff, Some(ZoomEvent::Rgb));
        zoom_into_quadrant(&rig, false);
        zoom.tick(&rig);
        probe.expect(ZoomEvent::Rgb);

        edit.apply(&samples, &samples.tiff);
        compare_reread_land(&rig, &samples.dir);
        let destination = samples.index(&rig.list());
        assert_eq!(*rig.current.borrow(), destination);
        zoom.tick(&rig);
        probe.release();
        let jobs = zoom.stage(&rig);
        if edit.changes_source() {
            assert!(jobs.is_empty(), "the overwrite invalidates the old native decode");
            assert!(!rig.app.get_region_active());
        } else {
            assert!(jobs.iter().all(|job| matches!(job, UploadJob::Roi(r) if r.id == destination)));
            zoom.present(&rig, jobs);
            assert_single_overlay(&rig, CORNERS[0]);
        }
        zoom_into_quadrant(&rig, true);
        zoom.tick(&rig);
        zoom.present(&rig, zoom.stage(&rig));
        if edit.changes_source() {
            probe.expect(ZoomEvent::Rgb);
            assert_single_overlay(&rig, NEW_CORNERS[1]);
        } else {
            assert_single_overlay(&rig, CORNERS[1]);
        }
        probe.quiet();
    }
}

#[test]
fn round248_a_queued_zoom_starts_only_on_the_same_source() {
    if !own_room(module_path!(), "round248_a_queued_zoom_starts_only_on_the_same_source") { return; }
    for edit in [Some(RereadEdit::Unrelated), Some(RereadEdit::SameStem), Some(RereadEdit::Overwrite), None] {
        let samples = Samples::new(&format!("248-queued-{edit:?}"), 0);
        striped(&samples.tiff, SMALL, SMALL, CORNERS);
        let rig = Rig::new();
        (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
        setup_stage(&rig);
        let mut zoom = ZoomRig::new(&rig, None);
        let probe = ZoomProbe::watch(&samples.tiff, None);
        let (hold, pending) = channel();
        let worker = std::mem::replace(&mut zoom.requests, hold);
        zoom_into_quadrant(&rig, false);
        zoom.tick(&rig);
        let request = pending.try_recv().expect("zoom requested before the reread");
        if let Some(edit) = edit {
            edit.apply(&samples, &samples.tiff);
        } else {
            samples.jpeg("replacement.jpg");
            std::fs::remove_file(&samples.tiff).unwrap();
        }
        compare_reread_land(&rig, &samples.dir);
        zoom.tick(&rig); // frame bookkeeping precedes upload in the landing tick
        assert!(worker.send(request).is_ok());
        let jobs = zoom.stage(&rig);
        if edit.is_some_and(|e| !e.changes_source()) {
            probe.expect(ZoomEvent::Rgb);
            zoom.present(&rig, jobs);
            assert_single_overlay(&rig, CORNERS[0]);
        } else {
            assert!(jobs.is_empty());
        }
        probe.quiet();
    }
}

#[test]
fn round248_compare_crops_waiting_for_upload_reach_their_own_halves() {
    if !own_room(module_path!(), "round248_compare_crops_waiting_for_upload_reach_their_own_halves") { return; }
    for worker_held in [false, true] {
        let samples = Samples::new(&format!("248-compare-{worker_held}"), 0);
        striped(&samples.tiff, SMALL, SMALL, CORNERS);
        let other = samples.dir.join("twin.jpg");
        coloured_jpeg(&other, SMALL as u16, 245);
        let rig = Rig::new();
        (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
        setup_stage(&rig);
        set_compare_pair(&rig, position(&rig, &other), samples.index(&rig.list()));
        rig.app.set_cmp_aspect_a(1.);
        rig.app.set_cmp_aspect_b(1.);
        rig.app.set_zoom(4.);
        rig.app.set_cmp_pan_fx(0.7);
        rig.app.set_cmp_pan_fy(0.7);
        let zoom = ZoomRig::new(&rig, None);
        let mut probe = ZoomProbe::watch(&samples.tiff, worker_held.then_some(ZoomEvent::Cropping));
        zoom.tick(&rig);
        probe.expect(ZoomEvent::Rgb);
        if worker_held { probe.expect(ZoomEvent::Cropping); }
        let jobs = (!worker_held).then(|| {
            let jobs = zoom.stage(&rig);
            assert_eq!(jobs.len(), 2, "both crops were waiting at the upload boundary");
            jobs
        });

        samples.jpeg("ahead.jpg");
        compare_reread_land(&rig, &samples.dir);
        assert_eq!(rig.comparison.cmp_a_idx.get(), position(&rig, &other));
        assert_eq!(rig.comparison.cmp_b_idx.get(), samples.index(&rig.list()));
        if worker_held { zoom.tick(&rig); } else { zoom.inspect(&rig); }
        probe.release();
        let jobs = jobs.unwrap_or_else(|| zoom.stage(&rig));
        zoom.present(&rig, jobs);
        assert!(rig.app.get_region_a_active(), "the JPEG crop reaches A");
        assert!(rig.app.get_region_b_active(), "the TIFF crop reaches B");
        assert!(red_at_centre(rig.app.get_region_photo_a()) > 230);
        assert_eq!(red_at_centre(rig.app.get_region_photo_b()), CORNERS[0]);
        assert_eq!(rig.app.get_region_a_u0(), rig.app.get_region_b_u0());
        assert_eq!(rig.app.get_region_a_v0(), rig.app.get_region_b_v0());
        assert!(rig.app.get_region_b_u1() < 0.65 && rig.app.get_region_b_v1() < 0.65,
            "the inspected region stayed near the upper-left");
        probe.quiet();
    }
}

// Uncompressed 384 × 256 GRBG DNG. A small JPEG precedes the larger camera preview.
// The three sizes differ so no view can pass by mistaking a thumbnail for a source.
fn zoom_dng(path: &Path, preview: u16) {
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    let tags = [
        (256u16, 4u16, 1u32, 384u32), (257, 4, 1, 256), (258, 3, 1, 16), (259, 3, 1, 1),
        (262, 3, 1, 32803), (271, 2, 7, 320), (272, 2, 7, 320), (273, 4, 1, 512),
        (274, 3, 1, 1), (277, 3, 1, 1), (278, 4, 1, 256), (279, 4, 1, 384 * 256 * 2),
        (33421, 3, 2, 0x00020002), (33422, 1, 4, 0x01020001), (50706, 1, 4, 0x0401),
        (50707, 1, 4, 0x0101), (50708, 2, 7, 320), (50714, 3, 1, 0), (50717, 4, 1, 4095),
        (50721, 10, 9, 328), (50728, 5, 3, 400), (50778, 3, 1, 21),
    ];
    b.extend((tags.len() as u16).to_le_bytes());
    for (tag, kind, count, value) in tags {
        b.extend(tag.to_le_bytes());
        b.extend(kind.to_le_bytes());
        b.extend(count.to_le_bytes());
        b.extend(value.to_le_bytes());
    }
    b.resize(320, 0);
    b.extend(b"Falcon\0\0");
    for n in [3240i32,-1537,-499,-969,1876,42,56,-204,1057] {
        b.extend(n.to_le_bytes());
        b.extend(1000i32.to_le_bytes());
    }
    b.extend(1u32.to_le_bytes().repeat(6));
    b.resize(512, 0);
    b.extend(512u16.to_le_bytes().repeat(384 * 256));
    for (w, red) in [(48u16, 25), (preview, 215)] {
        let h = w * 2 / 3;
        jpeg_encoder::Encoder::new(&mut b, 90).encode(&[red, 42, 64].repeat(usize::from(w) * usize::from(h)),
            w, h, jpeg_encoder::ColorType::Rgb).unwrap();
    }
    std::fs::write(path, b).unwrap();
}

// Restoring the finished-file-only gate skips the cropped RAW in both views.
#[test]
fn raw_only_zoom_developed_crop() {
    if !own_room(module_path!(), "raw_only_zoom_developed_crop") { return; }
    raw_only_zoom(true, false);
}

// Restoring the finished-file-only gate drops the embedded picture. Charging
// its crop at the RAW size instead would also fail the byte-count assertion.
#[test]
fn raw_only_zoom_camera_preview() {
    if !own_room(module_path!(), "raw_only_zoom_camera_preview") { return; }
    raw_only_zoom(false, false);
}

// Looking up only the finished header for a Compare half leaves the RAW side soft.
#[test]
fn raw_only_zoom_compare() {
    if !own_room(module_path!(), "raw_only_zoom_compare") { return; }
    for raw in [false, true] { raw_only_zoom(raw, true); }
}

fn raw_only_zoom(raw: bool, compare: bool) {
    let samples = Samples::new("raw-only-zoom", 0);
    let path = samples.dir.join("camera.dng");
    zoom_dng(&path, 192);
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    let list = rig.list();
    let a = list.iter().position(|s| s.raw.as_ref() == Some(&path)).unwrap();
    assert!(!list[a].has_jpg && list[a].has_raw);
    assert_eq!(falcon_decode::raw_picture_dimensions(&list[a]), Some((384, 256)));
    (rig.navigation.prime_jump())(a);
    setup_stage(&rig);
    rig.raw.store(raw, Ordering::Relaxed);
    rig.rot.set_raw_mode(raw);
    rig.app.set_raw_mode(raw);
    let zoom = ZoomRig::new(&rig, None);
    rig.detail_dim.store(zoom.cap.get(), Ordering::Relaxed);
    let sharp = SharpWorker::new(&rig);
    sharp.request(&rig);
    let base = sharp.wait();
    assert_eq!((base.id, base.w, base.h), (a, 96, 64));
    tick::drain_dims(&sharp.dimensions, base.gen, &rig.roi);
    rig.rot.show_turn(a, 1);
    rig.app.set_img_aspect(2. / 3.);
    if compare {
        set_compare_pair(&rig, a, samples.index(&list));
        rig.app.set_cmp_aspect_a(2. / 3.);
        rig.app.set_cmp_aspect_b(1.);
    }
    // Put the rotated photo at exactly 100% on the test stage.
    rig.app.window().set_size(slint::LogicalSize::new(340., 290.));
    rig.app.set_zoom_mode(4);
    let height = || if compare { rig.app.get_cmp_a_h() } else { rig.app.get_img_h() };
    rig.app.set_zoom(384. / height());
    assert!((height() - 384.).abs() < 0.01 && rig.app.get_zoom() > 1.);
    zoom.tick(&rig);
    let mut jobs = zoom.stage(&rig);
    let want = if raw { (384, 256) } else { (192, 128) };
    let Some(UploadJob::Roi(tile)) = jobs.first() else { panic!("no native crop for {want:?}"); };
    assert_eq!((tile.id, tile.turns, tile.source_dims, tile.crop.key.raw), (a, 1, want, raw));
    assert_eq!(tile.crop.full_bytes(), zoom_source::rgb_bytes(want));
    assert_eq!(tile.sampling, 1.);
    let source_key = tile.crop.key.clone();
    jobs.truncate(1);
    zoom.present(&rig, jobs);
    let image = if compare {
        assert!(rig.app.get_region_a_active() && !rig.app.get_region_b_active());
        rig.app.get_region_photo_a()
    } else {
        assert!(rig.app.get_region_active());
        rig.app.get_region_photo()
    };
    let red = red_at_centre(image);
    assert!(if raw { (80..125).contains(&red) } else { red.abs_diff(215) <= 2 }, "{red}");
    zoom.tick(&rig);
    assert!(zoom.stage(&rig).is_empty(), "a still picture is already covered");

    // Checking only the capped frame hides a sharp RAW. Checking only the
    // presence of an overlay makes the half-size JPEG falsely claim 1:1.
    let badge = || {
        if compare {
            let cmp = &rig.comparison;
            cmp.cmp_half_a.set(comparison::HalfFrame {
                gen: base.gen, idx: a as i64, detail: true, raw_mode: raw, w: base.h, h: base.w,
                ..Default::default()
            });
            comparison::step_compare_zoom(&rig.app, list.len(), base.gen, &list, &cmp.compare,
                &cmp.cmp_a_idx, &cmp.cmp_b_idx, &cmp.cmp_half_a, &cmp.cmp_half_b, &rig.roi,
                &Default::default(), &zoom.dims, &rig.rot, zoom.cap.get(), &rig.detail.cache,
                &rig.detail.failed);
            assert_eq!(rig.app.get_cmp_zoom_pct(), 100);
            rig.app.get_cmp_zoom_full_res()
        } else {
            rig.app.set_photo_ready(true);
            navigation::step_zoom_pct(&rig.app, a, &rig.roi, &RefCell::new((base.h, base.w)),
                &rig.rot, false, true, zoom.cap.get(), raw);
            assert_eq!(rig.app.get_zoom_pct(), 100);
            rig.app.get_zoom_full_res()
        }
    };
    assert_eq!(badge(), raw);
    if raw {
        rig.roi.tiles.borrow_mut()[0].format.sampling = 0.5;
        assert!(!badge(), "a downsampled tile is not native");
        rig.roi.tiles.borrow_mut()[0].format.sampling = 1.;
        rig.roi.tiles.borrow_mut()[0].u1 = 0.6;
        assert!(!badge(), "a partial tile leaves part of the base visible");
        rig.roi.tiles.borrow_mut()[0].u1 = 1.;
    }
    assert!(view::accept_raw_mode(&rig.app, !raw, &rig.raw, &rig.rot, &rig.detail_epoch));
    assert!(!badge(), "a ticket for the other source cannot earn 1:1");
    rig.roi.clear_developed();
    rig.roi.region.borrow_mut().take();
    zoom.tick(&rig);
    assert!(!rig.app.get_region_active() && !rig.app.get_region_a_active());
    let next = zoom.stage(&rig);
    if raw {
        assert!(next.is_empty(), "no Preview size yet, never substitute the developer's size");
    } else {
        assert!(matches!(next.first(), Some(UploadJob::Roi(t)) if t.crop.key.raw && t.source_dims == (384, 256)));
        if !compare {
            // Carrying the camera size by position would hand it to the new JPEG.
            assert!(view::accept_raw_mode(&rig.app, false, &rig.raw, &rig.rot, &rig.detail_epoch));
            samples.jpeg("ahead.jpg");
            compare_reread_land(&rig, &samples.dir);
            let moved = *rig.current.borrow();
            assert_ne!(a, moved);
            assert_eq!(rig.list()[moved].raw.as_ref(), Some(&path));
            assert!(!rig.roi.camera_src.borrow().contains_key(&a));
            assert_eq!(rig.roi.camera_src.borrow()[&moved], want);
            assert_eq!(source_key.destination().unwrap().1, moved);
            assert!(matches!(rig.roi.sources.lookup(source_key.clone()), zoom_source::Lookup::Ready(..)));
            rig.roi.clear_developed();
            zoom.tick(&rig);
            let cached = zoom.stage(&rig);
            assert!(matches!(cached.first(), Some(UploadJob::Roi(t)) if t.id == moved
                && !t.crop.key.raw && t.source_dims == want && t.crop.full_bytes() == zoom_source::rgb_bytes(want)));

            // An overwrite must discard both the cached source and its measurement.
            zoom_dng(&path, 72);
            compare_reread_land(&rig, &samples.dir);
            assert!(source_key.destination().is_none());
            assert!(!rig.roi.camera_src.borrow().contains_key(&moved));
            sharp.request(&rig);
            let small = sharp.wait();
            tick::drain_dims(&sharp.dimensions, small.gen, &rig.roi);
            assert_eq!(rig.roi.camera_src.borrow()[&moved], (72, 48));
            zoom.tick(&rig);
            assert!(zoom.stage(&rig).is_empty(), "a smaller preview cannot sharpen at the RAW's size");
        }
    }
}

#[test]
fn round260_still_raw_zoom_requests_one_batch() {
    if !own_room(module_path!(), "round260_still_raw_zoom_requests_one_batch") { return; }
    still_raw_zoom(false);
}

#[test]
fn round260_still_raw_compare_requests_one_batch() {
    if !own_room(module_path!(), "round260_still_raw_compare_requests_one_batch") { return; }
    still_raw_zoom(true);
}

fn still_raw_zoom(compare: bool) {
    let samples = Samples::new(if compare { "260-compare" } else { "260-single" }, 0);
    let pair = samples.dir.join("pair.jpg");
    let fallback = samples.dir.join("fallback.jpg");
    for path in [&pair, &fallback] {
        coloured_jpeg(path, 768, 214);
        std::fs::write(path.with_extension("dng"), [0; 32]).unwrap();
    }
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    let (a, b) = (position(&rig, &pair), position(&rig, &fallback));
    assert!(rig.list()[a].has_raw && rig.list()[b].has_raw);
    (rig.navigation.prime_jump())(a);
    setup_stage(&rig);
    rig.raw.store(true, Ordering::Relaxed);
    rig.rot.set_raw_mode(true);
    rig.app.set_raw_mode(true);
    if compare {
        set_compare_pair(&rig, a, b);
        rig.app.set_cmp_aspect_a(1.);
        rig.app.set_cmp_aspect_b(1.);
    }
    rig.app.set_zoom(3.);
    let zoom = ZoomRig::new(&rig, None);
    zoom.max.set(256);
    // Seed only A's developed RGB. B in Compare must fall back to its finished file.
    let sources = &rig.roi.sources;
    let key = sources.key(a, rig.memory.generation().load(Ordering::Relaxed), true,
        Gamut::from_i32(rig.app.get_output_gamut()), falcon_color::custom_profile_gen());
    sources.insert(key, (vec![73; 1536 * 1536 * 3], 1536, 1536), |_| false).unwrap().unwrap();
    zoom.tick(&rig);
    let mut jobs = zoom.stage(&rig);
    assert_eq!(rig.roi.src.borrow()[&a], (768, 768));
    if !compare { jobs.truncate(1); } // Only the centre is needed in the rig's small tile cache.
    zoom.present(&rig, jobs);
    if compare {
        assert!(rig.app.get_region_a_active() && rig.app.get_region_b_active());
        assert_eq!(red_at_centre(rig.app.get_region_photo_a()), 73);
        assert!(red_at_centre(rig.app.get_region_photo_b()) > 200);
    } else {
        assert_single_overlay(&rig, 73);
    }
    let requests = || sources.probe.requests.load(Ordering::Acquire);
    let mut counts = vec![requests()];
    for _ in 0..3 {
        zoom.tick(&rig);
        let mut jobs = zoom.stage(&rig);
        counts.push(requests());
        if !compare { jobs.truncate(1); }
        zoom.present(&rig, jobs);
    }
    assert_eq!(counts, [1, 1, 1, 1]);
}

#[test]
fn round253_a_finished_batch_survives_a_small_pan_before_upload() {
    if !own_room(module_path!(), "round253_a_finished_batch_survives_a_small_pan_before_upload") { return; }
    let samples = Samples::new("253-pan", 0);
    // Fit the whole batch in the rig's 1 MiB store so eviction cannot mask admission.
    striped(&samples.tiff, 256, 256, CORNERS);
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    setup_stage(&rig);
    let zoom = ZoomRig::new(&rig, None);
    zoom_into_quadrant(&rig, false);
    zoom.tick(&rig);
    zoom.wait();
    let x = rig.app.get_img_x();
    rig.app.set_pan_x(rig.app.get_pan_x() - 1.);
    assert_ne!(rig.app.get_img_x(), x);
    let jobs = zoom.stage(&rig);
    let count = jobs.len();
    assert!(count > 1, "the visible piece and its neighbours pass upload admission");
    let UploadJob::Roi(first) = &jobs[0] else { panic!("expected RGB crop") };
    let covering = [first.u0, first.v0, first.u1, first.v1];
    zoom.present(&rig, jobs);
    assert_eq!(rig.roi.tiles.borrow().len(), count);
    assert_eq!(assert_single_overlay(&rig, CORNERS[0]), covering);
    zoom.tick(&rig);
    assert!(zoom.stage(&rig).is_empty(), "the covering piece still has enough detail");
}

#[test]
fn round253_wheel_step_keeps_the_covering_crop_and_requests_sharper_detail() {
    if !own_room(module_path!(), "round253_wheel_step_keeps_the_covering_crop_and_requests_sharper_detail") { return; }
    let samples = Samples::new("253-wheel", 0);
    striped(&samples.tiff, 2048, 2048, CORNERS);
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    setup_stage(&rig);
    let zoom = ZoomRig::new(&rig, None);
    zoom.max.set(256);
    zoom_into_quadrant(&rig, false);
    zoom.tick(&rig);
    let jobs = zoom.stage(&rig);
    let UploadJob::Roi(first) = &jobs[0] else { panic!("expected RGB crop") };
    let (sampling, u0, u1) = (first.sampling, first.u0, first.u1);
    let width = rig.app.get_img_w();
    rig.app.set_zoom(5.);
    assert!(rig.app.get_img_w() > width);
    zoom.present(&rig, jobs);
    assert!(!rig.roi.tiles.borrow().is_empty());
    let shown = assert_single_overlay(&rig, CORNERS[0]);
    assert_eq!((shown[0], shown[2]), (u0, u1));
    zoom.tick(&rig);
    let fresh = zoom.stage(&rig);
    let Some(UploadJob::Roi(sharper)) = fresh.first() else { panic!("expected a sharper crop") };
    assert!(sharper.sampling > sampling);
}

#[test]
fn round253_compare_keeps_a_crop_when_only_the_other_half_moves() {
    if !own_room(module_path!(), "round253_compare_keeps_a_crop_when_only_the_other_half_moves") { return; }
    let samples = Samples::new("253-compare", 0);
    striped(&samples.tiff, SMALL, SMALL, CORNERS);
    let other = samples.dir.join("twin.jpg");
    coloured_jpeg(&other, SMALL as u16, 245);
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    setup_stage(&rig);
    set_compare_pair(&rig, position(&rig, &other), samples.index(&rig.list()));
    rig.app.set_cmp_aspect_a(1.);
    rig.app.set_cmp_aspect_b(1.);
    rig.app.set_zoom(4.);
    rig.app.set_cmp_pan_fx(0.7);
    rig.app.set_cmp_pan_fy(0.7);
    let zoom = ZoomRig::new(&rig, None);
    zoom.tick(&rig);
    zoom.wait();
    let a = (rig.app.get_cmp_a_x(), rig.app.get_cmp_a_y());
    let b = (rig.app.get_cmp_b_x(), rig.app.get_cmp_b_y());
    // Pan is shared. Updating A's aspect moves A alone.
    rig.app.set_cmp_aspect_a(1.1);
    assert_ne!((rig.app.get_cmp_a_x(), rig.app.get_cmp_a_y()), a);
    assert_eq!((rig.app.get_cmp_b_x(), rig.app.get_cmp_b_y()), b);
    zoom.present(&rig, zoom.stage(&rig));
    assert_eq!(rig.roi.tiles.borrow().len(), 2);
    assert!(rig.app.get_region_b_active());
    assert_eq!(red_at_centre(rig.app.get_region_photo_b()), CORNERS[0]);
}

#[derive(Clone, Copy, Debug)]
enum CropChange { Turn, Region, Size, Role, Profile }

#[test]
fn round248_upload_checks_current_turn_region_size_role_and_profile() {
    if !own_room(module_path!(), "round248_upload_checks_current_turn_region_size_role_and_profile") { return; }
    for change in [CropChange::Turn, CropChange::Region, CropChange::Size, CropChange::Role, CropChange::Profile] {
        let samples = Samples::new(&format!("248-crop-{change:?}"), 0);
        let source_long = if matches!(change, CropChange::Size) { 2048 } else { SMALL };
        striped(&samples.tiff, source_long, source_long, CORNERS);
        let rig = Rig::new();
        (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
        setup_stage(&rig);
        let zoom = ZoomRig::new(&rig, None);
        // Put the visible crop well inside one quadrant. For a new output size retain the pose.
        zoom_into_quadrant(&rig, false);
        let probe = ZoomProbe::watch(&samples.tiff, None);
        zoom.tick(&rig);
        let mut jobs = zoom.stage(&rig).into_iter();
        let visible = jobs.next().expect("the visible crop was staged before the change");
        let UploadJob::Roi(before) = &visible else { panic!("expected RGB crop") };
        let original = (before.w, before.h, before.u0, before.v0);
        probe.expect(ZoomEvent::Rgb);

        samples.jpeg("ahead.jpg");
        if matches!(change, CropChange::Role) {
            std::fs::write(samples.tiff.with_extension("dng"), [0; 32]).unwrap();
        }
        compare_reread_land(&rig, &samples.dir);
        zoom.inspect(&rig);
        match change {
            CropChange::Turn => rig.rot.show_turn(samples.index(&rig.list()), 1),
            CropChange::Region => zoom_into_quadrant(&rig, true),
            CropChange::Size => zoom.max.set(300),
            CropChange::Role => rig.raw.store(true, Ordering::Relaxed),
            CropChange::Profile => {
                rig.output.store(Gamut::DisplayP3.to_i32() as u32, Ordering::Relaxed);
                rig.app.set_output_gamut(Gamut::DisplayP3.to_i32());
            }
        }
        zoom.inspect(&rig);
        zoom.present(&rig, vec![visible]);
        if matches!(change, CropChange::Region) {
            assert_eq!(rig.roi.tiles.borrow().len(), 1, "the old region is still usable there");
        } else {
            assert!(rig.roi.tiles.borrow().is_empty(), "{change:?}: the obsolete upload cannot publish");
        }
        assert!(!rig.app.get_region_active(), "{change:?}: the obsolete crop cannot be shown");

        if matches!(change, CropChange::Role) { continue; }
        zoom.tick(&rig);
        let jobs = zoom.stage(&rig);
        let Some(UploadJob::Roi(fresh)) = jobs.first() else { panic!("{change:?}: fresh crop is requestable") };
        match change {
            CropChange::Turn => assert_eq!(fresh.turns, 1),
            CropChange::Region => assert_ne!(fresh.u0, original.2),
            CropChange::Size => {
                assert_ne!((fresh.w, fresh.h), (original.0, original.1));
                assert_eq!((fresh.u0, fresh.v0), (original.2, original.3));
            }
            CropChange::Profile => {
                assert_eq!(fresh.gamut, Gamut::DisplayP3);
                probe.expect(ZoomEvent::Rgb);
            }
            CropChange::Role => unreachable!(),
        }
        probe.quiet();
        zoom.present(&rig, jobs);
        assert!(rig.app.get_region_active());
    }
}

#[test]
fn round248_a_larger_crop_keeps_the_visible_pixels_until_it_replaces_them() {
    if !own_room(module_path!(), "round248_a_larger_crop_keeps_the_visible_pixels_until_it_replaces_them") { return; }
    let samples = Samples::new("248-larger-crop", 0);
    striped(&samples.tiff, 2048, 2048, CORNERS);
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    setup_stage(&rig);
    let zoom = ZoomRig::new(&rig, None);
    let probe = ZoomProbe::watch(&samples.tiff, None);
    zoom_into_quadrant(&rig, false);
    zoom.max.set(256);
    zoom.tick(&rig);
    zoom.present(&rig, zoom.stage(&rig));
    probe.expect(ZoomEvent::Rgb);
    let old = rig.app.get_region_photo();
    let old_rect = assert_single_overlay(&rig, CORNERS[0]);

    samples.jpeg("ahead.jpg");
    compare_reread_land(&rig, &samples.dir);
    zoom.max.set(512);
    zoom.tick(&rig);
    assert_eq!(rig.app.get_region_photo(), old);
    assert!(rig.app.get_region_active());
    let jobs = zoom.stage(&rig);
    assert!(!jobs.is_empty());
    zoom.present(&rig, jobs);
    assert_eq!(assert_single_overlay(&rig, CORNERS[0]), old_rect);
    assert!(rig.app.get_region_photo().size().width > old.size().width);
    zoom.tick(&rig);
    assert!(zoom.stage(&rig).is_empty());
    probe.quiet();
}

#[test]
fn round248_provisional_opening_shows_a_real_zoom_at_the_final_position() {
    if !own_room(module_path!(), "round248_provisional_opening_shows_a_real_zoom_at_the_final_position") { return; }
    for navigate in [false, true] {
        let samples = Samples::new(&format!("248-opening-{navigate}"), 34);
        let dims = if navigate { (2048, 1536) } else { (12_288, 8192) };
        striped(&samples.tiff, dims.0, dims.1, CORNERS);
        let rig = Rig::new();
        let [first, nearby, final_list] = opening_stages(&samples);
        let scans = Scans::new(false);
        scans.scan_id.store(1, Ordering::Relaxed);
        *scans.early_scan.lock().unwrap() = Some(first);
        let land = || land_open_scan_slots(&scans, false, &*rig.actions.apply_scan);
        land();
        setup_stage(&rig);
        let mut stage = StagePictures::default();
        let (fast, decoded, _) = start_fast_worker(&rig, true);
        assert!(fast.join().unwrap());
        let staging = FastStaging::new();
        staging.tick(&rig, &decoded);
        drain_uploads(&rig, [fast_done(staging.assigned.try_recv().expect("the first preview is ready"))], support::PublishGate::Full);
        stage.tick(&rig);
        assert!(rig.app.get_photo_ready(), "the still-provisional photo now accepts zoom input");
        let (dims_tx, _) = channel();
        inspection::wire(&rig.app, &Rc::default(), &Rc::new(Cell::new(Instant::now())),
            &Rc::new(RefCell::new(*stage.dims.borrow())), &rig.roi, &Rc::new(meta::PerShotMeta::new(35)),
            &dims_tx, rig.memory.generation(), &rig.current, &rig.rot);

        let zoom = ZoomRig::new(&rig, None);
        let mut probe = ZoomProbe::watch(&samples.tiff, Some(ZoomEvent::Rgb));
        rig.roi.src.borrow_mut().insert(0, dims);
        rig.app.invoke_photo_clicked(rig.app.get_stage_w() * 0.2, rig.app.get_stage_h() * 0.2);
        assert!(rig.app.get_zoom() > 1.);
        zoom.tick(&rig);
        probe.expect(ZoomEvent::Rgb);

        *scans.early_scan.lock().unwrap() = Some(nearby);
        land();
        *scans.scan_done.lock().unwrap() = Some(final_list);
        land();
        assert_eq!(*rig.current.borrow(), 34);
        if navigate { (rig.navigation.prime_jump())(0); }
        zoom.tick(&rig);
        probe.release();
        let jobs = zoom.stage(&rig);
        if navigate {
            assert_eq!(*rig.current.borrow(), 0);
            assert!(jobs.is_empty(), "the old TIFF cannot zoom on the newly selected JPEG");
            assert!(!rig.app.get_region_active());
        } else {
            assert!(jobs.iter().all(|job| matches!(job, UploadJob::Roi(r) if r.id == 34)));
            zoom.present(&rig, jobs);
            assert_single_overlay(&rig, CORNERS[0]);
        }
        probe.quiet();
    }
}

fn focus_preparation(rig: &Rig, position: usize) -> crate::zoom_source::Key {
    let gen = rig.memory.generation().load(Ordering::Relaxed);
    let key = rig.roi.sources.key(position, gen, false, Gamut::Srgb, falcon_color::custom_profile_gen());
    let shown = support::ExplicitSet::new(position, false, 0, 0, rig.list().len(), None, -1);
    rig.roi.sources.focus(Some(key.clone()), shown, None, support::MODE_PERFORMANCE, 32 << 20, None);
    key
}

#[test]
fn round248_joined_stopped_jpeg_preparation_follows_its_photo() {
    if !own_room(module_path!(), "round248_joined_stopped_jpeg_preparation_follows_its_photo") { return; }
    let samples = Samples::new("248-prepared-moves", 0);
    let original = samples.dir.join("view.jpg");
    coloured_jpeg(&original, SMALL as u16, 244);
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    (rig.navigation.prime_jump())(position(&rig, &original));
    setup_stage(&rig);
    let zoom = ZoomRig::new(&rig, None);
    let mut probe = ZoomProbe::watch(&original, Some(ZoomEvent::Prepared));
    let before = position(&rig, &original);
    let key = focus_preparation(&rig, before);
    rig.roi.sources.prepare(key, &rig.list()[before], (SMALL, SMALL), 0);
    probe.expect(ZoomEvent::Prepared);

    zoom_into_quadrant(&rig, false);
    zoom.tick(&rig);
    assert!(zoom.busy.load(Ordering::Relaxed), "the explicit crop joined the held preparation");
    samples.jpeg("ahead.jpg");
    compare_reread_land(&rig, &samples.dir);
    let at = position(&rig, &original);
    assert_ne!(at, before);
    focus_preparation(&rig, at);
    zoom.tick(&rig);
    probe.release();
    probe.expect(ZoomEvent::PreparationFinished);
    focus_preparation(&rig, at);
    zoom.present(&rig, zoom.stage(&rig));
    assert!(rig.app.get_region_active());
    assert!(red_at_centre(rig.app.get_region_photo()) > 230);
    probe.quiet();
}

#[test]
fn round248_old_stopped_completion_cannot_clear_the_new_explicit_source_at_its_place() {
    if !own_room(module_path!(), "round248_old_stopped_completion_cannot_clear_the_new_explicit_source_at_its_place") { return; }
    let samples = Samples::new("248-prepared-superseded", 0);
    let original = samples.dir.join("scene.jpg");
    std::fs::remove_file(&samples.tiff).unwrap();
    coloured_jpeg(&original, SMALL as u16, 244);
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    setup_stage(&rig);
    let zoom = ZoomRig::new(&rig, None);
    let mut probe = ZoomProbe::watch(&original, Some(ZoomEvent::Prepared));
    let key = focus_preparation(&rig, 0);
    rig.roi.sources.prepare(key, &rig.list()[0], (SMALL, SMALL), 0);
    probe.expect(ZoomEvent::Prepared);

    coloured_jpeg(&original, (SMALL + 4) as u16, 24);
    compare_reread_land(&rig, &samples.dir);
    assert_eq!(position(&rig, &original), 0);
    focus_preparation(&rig, 0);
    zoom_into_quadrant(&rig, false);
    zoom.tick(&rig);
    zoom.present(&rig, zoom.stage(&rig));
    probe.expect(ZoomEvent::Rgb);
    assert!(rig.app.get_region_active());
    assert!(red_at_centre(rig.app.get_region_photo()) < 40);

    probe.release();
    probe.expect(ZoomEvent::PreparationFinished);
    focus_preparation(&rig, 0);
    zoom_into_quadrant(&rig, true);
    zoom.tick(&rig);
    zoom.present(&rig, zoom.stage(&rig));
    assert!(red_at_centre(rig.app.get_region_photo()) < 40, "the late preparation cannot restore the overwritten pixels");
    probe.quiet();
}

#[test]
fn round248_gpu_jpeg_planes_follow_the_finished_file_and_survive_a_profile_change() {
    if !own_room(module_path!(), "round248_gpu_jpeg_planes_follow_the_finished_file_and_survive_a_profile_change") {
        return;
    }
    let Some(gpu) = support::test_gpu() else {
        eprintln!("GPU JPEG proof skipped: no upload device");
        return;
    };
    let present = |rig: &Rig, zoom: &ZoomRig, jobs: Vec<UploadJob>| {
        let (gpu_tx, gpu_rx) = channel();
        let (send, recv) = channel();
        let (done, finished) = channel();
        support::spawn_upload_thread(gpu_rx, recv, done, rig.output.clone(), Arc::new(AtomicBool::new(true)),
            Default::default(), Default::default(), Default::default(), Default::default(), Default::default(),
            Default::default(), support::StageLink { lost: Default::default(), release: Default::default(),
                resident: Default::default(), kept: Default::default(), retired: None, memory: 8 << 30 });
        gpu_tx.send(gpu.clone()).unwrap();
        let count = jobs.len();
        for job in jobs { assert!(send.send(job).is_ok()); }
        drop(send);
        let landed = (0..count).map(|_| {
            let result = finished.recv_timeout(ZOOM_WAIT).expect("the JPEG crop completed GPU conversion");
            assert!(matches!(result, UploadDone::Roi { .. }));
            result
        });
        drain_at_zoom_size(rig, landed, support::PublishGate::Full, (zoom.max.get(), 1.0));
        zoom.inspect(rig);
        assert!(rig.app.get_region_active());
        assert!(rig.app.get_region_photo().size().width > 0);
    };
    for edit in RereadEdit::ALL {
        let Some(nvjpeg) = falcon_nvjpeg::NvjpegContext::new() else {
            eprintln!("GPU JPEG proof skipped: nvJPEG is unavailable on this machine");
            return;
        };
        let samples = Samples::new(&format!("248-ready-yuv-{edit:?}"), 0);
        let original = samples.dir.join("scene.jpg");
        std::fs::remove_file(&samples.tiff).unwrap();
        coloured_jpeg(&original, SMALL as u16, 244);
        let rig = Rig::new();
        (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
        setup_stage(&rig);
        let zoom = ZoomRig::new(&rig, Some(nvjpeg));
        let probe = ZoomProbe::watch(&original, None);
        zoom_into_quadrant(&rig, false);
        zoom.tick(&rig);
        let jobs = zoom.stage(&rig);
        let [first, ..] = &jobs[..] else { panic!("the real JPEG worker returned no crop") };
        let UploadJob::RoiYuv(before) = first else { panic!("an eligible baseline JPEG should take the native YUV route") };
        let old_y = before.planes.y[0];
        let old_u = before.meta.u0;
        probe.expect(ZoomEvent::Planes);
        present(&rig, &zoom, jobs);

        edit.apply(&samples, &original);
        compare_reread_land(&rig, &samples.dir);
        let at = position(&rig, &original);
        assert_eq!(*rig.current.borrow(), at);
        rig.output.store(Gamut::DisplayP3.to_i32() as u32, Ordering::Relaxed);
        rig.app.set_output_gamut(Gamut::DisplayP3.to_i32());
        zoom_into_quadrant(&rig, true);
        zoom.tick(&rig);
        let jobs = zoom.stage(&rig);
        let Some(UploadJob::RoiYuv(after)) = jobs.first() else { panic!("the native planar source is requestable after reread") };
        assert_eq!(after.meta.id, at);
        assert_eq!(after.meta.gamut, Gamut::DisplayP3);
        assert_ne!(after.meta.u0, old_u);
        if edit.changes_source() {
            assert!(old_y.abs_diff(after.planes.y[0]) > 30);
            probe.expect(ZoomEvent::Planes);
        } else {
            assert_eq!(after.planes.y[0], old_y, "the output profile does not change the unconverted source planes");
        }
        present(&rig, &zoom, jobs);
        probe.quiet();
    }
    eprintln!("Verified nvJPEG source reuse, fused uploads and the displayed crops for all three list changes.");
}

fn grey_420(path: &Path, (w, h): (u16, u16), progressive: bool) {
    // Every block has DC difference zero and no AC coefficients. The two one-bit
    // Huffman codes let us write full-size, valid entropy without building a raster.
    fn marker(data: &mut Vec<u8>, id: u8, payload: &[u8]) {
        data.extend([255, id]);
        data.extend(((payload.len() + 2) as u16).to_be_bytes());
        data.extend(payload);
    }
    fn scan(data: &mut Vec<u8>, header: &[u8], bits: usize) {
        marker(data, 218, header);
        data.resize(data.len() + bits / 8, 0);
        if !bits.is_multiple_of(8) { data.push(255 >> (bits % 8)); }
    }
    assert!(w % 16 == 0 && h % 16 == 0);
    let mcus = usize::from(w / 16) * usize::from(h / 16);
    let mut data = vec![255, 216];
    let mut quant = [1; 65];
    quant[0] = 0;
    marker(&mut data, 219, &quant);
    let [hh, hl] = h.to_be_bytes();
    let [wh, wl] = w.to_be_bytes();
    marker(&mut data, if progressive { 194 } else { 192 },
        &[8, hh, hl, wh, wl, 3, 1, 0x22, 0, 2, 0x11, 0, 3, 0x11, 0]);
    for id in [0, 16] {
        let mut table = [0; 18];
        table[0] = id;
        table[1] = 1;
        marker(&mut data, 196, &table);
    }
    if progressive {
        scan(&mut data, &[3,1,0,2,0,3,0,0,0,0], mcus * 6);
        for (component, blocks) in [(1,4), (2,1), (3,1)] {
            scan(&mut data, &[1,component,0,1,63,0], mcus * blocks);
        }
    } else {
        scan(&mut data, &[3,1,0,2,0,3,0,0,63,0], mcus * 12);
    }
    data.extend([255, 217]);
    std::fs::write(path, data).unwrap();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MemoryRoute { Preparation, Joined, Explicit }

fn memory_zoom_row(route: MemoryRoute, progressive: bool, site: &'static str, huge: bool) {
    let preparing = route != MemoryRoute::Explicit;
    let samples = Samples::new(&format!("250-{route:?}-{progressive}-{site}-{huge}"), 0);
    let original = samples.dir.join("photo.jpg");
    let control = samples.dir.join("small.jpg");
    coloured_jpeg(&control, SMALL as u16, 230);
    let dims = if huge { (24576, 10240) } else { (512, 512) };
    grey_420(&original, dims, progressive);
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    let at = position(&rig, &original);
    (rig.navigation.prime_jump())(at);
    setup_stage(&rig);
    let zoom = ZoomRig::new(&rig, None);
    let key = focus_preparation(&rig, at);
    let gen = rig.memory.generation().load(Ordering::Relaxed);
    let sources = &rig.roi.sources;
    sources.focus(Some(key.clone()), support::ExplicitSet::new(at, false, 0, 0, rig.list().len(), None, -1),
        None, support::MODE_PERFORMANCE, usize::MAX, None);
    let (dims_tx, _) = channel();
    inspection::wire(&rig.app, &Rc::default(), &Rc::new(Cell::new(Instant::now())),
        &Rc::new(RefCell::new((96, 96))), &rig.roi, &Rc::new(meta::PerShotMeta::new(3)),
        &dims_tx, rig.memory.generation(), &rig.current, &rig.rot);
    let visible = slint::Image::from_rgb8(slint::SharedPixelBuffer::<slint::Rgb8Pixel>::clone_from_slice(&[128u8; 12], 2, 2));
    let toast = (rig.app.get_toast_seq(), rig.app.get_toast_show());
    rig.app.set_photo(visible.clone());
    rig.app.set_photo_ready(true);
    let (release, held) = channel();
    sources.probe.arm(site, (route == MemoryRoute::Joined).then_some(held));
    let shot = rig.list()[at].clone();
    let dims = (u32::from(dims.0), u32::from(dims.1));
    if preparing {
        sources.one_test_helper();
        sources.prepare(key.clone(), &shot, dims, 0);
    }
    if route != MemoryRoute::Preparation {
        zoom_into_quadrant(&rig, false);
        rig.app.invoke_zoom_at(80., 80., 1.);
        zoom.tick(&rig);
    } else {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !sources.preparation_released() {
            assert!(Instant::now() < deadline, "the preparation did not release its flight");
            std::thread::yield_now();
        }
    }
    if route == MemoryRoute::Joined {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !sources.probe.waiter.load(Ordering::Acquire) {
            assert!(Instant::now() < deadline, "the explicit worker did not join");
            std::thread::yield_now();
        }
        release.send(()).unwrap();
    }
    assert!(zoom.stage(&rig).is_empty());
    assert_eq!(sources.probe.fired.load(Ordering::Acquire), 1, "{site} fired once");
    assert!(rig.roi.failed.lock().unwrap().is_empty(), "{site} marked the photo failed");
    assert!(sources.preparation_released());
    if route == MemoryRoute::Preparation && site == "source storage" {
        // Without remember in finish_for, this same gesture would decode the picture again.
        assert!(matches!(sources.lookup(key.clone()), crate::zoom_source::Lookup::NoRoom));
    }
    assert!(!zoom.busy.load(Ordering::Acquire));
    let requests = sources.probe.requests.load(Ordering::Acquire);
    for _ in 0..3 {
        sources.prepare(key.clone(), &shot, dims, 0);
        if route != MemoryRoute::Preparation { zoom.tick(&rig); }
        assert!(zoom.stage(&rig).is_empty());
    }
    assert_eq!(sources.probe.calls.load(Ordering::Acquire), 1);
    assert_eq!(sources.probe.requests.load(Ordering::Acquire), requests, "unchanged ticks must leave the worker idle");
    assert!(sources.preparation_released());
    assert_eq!(*rig.current.borrow(), at);
    assert!(rig.app.get_photo() == visible);
    assert_eq!((rig.app.get_toast_seq(), rig.app.get_toast_show()), toast);
    assert!(rig.app.get_photo_ready());
    assert_eq!(key.destination(), Some((gen, at)));
    if !huge && !progressive && route == MemoryRoute::Explicit && site == "input" {
        rig.app.invoke_zoom_at(80., 80., 1.);
        zoom.tick(&rig);
        assert!(zoom.stage(&rig).is_empty());
        zoom.tick(&rig);
        assert!(zoom.stage(&rig).is_empty());
        assert_eq!(sources.probe.calls.load(Ordering::Acquire), 2, "one attempt for the new gesture");
    }
    sources.probe.lift();
    if site == "crop RGBA" {
        // Magnifying the existing view here shrinks the source rectangle without generating input.
        rig.app.set_zoom(rig.app.get_zoom() * 2.);
        zoom.tick(&rig);
        let jobs = zoom.stage(&rig);
        assert!(!jobs.is_empty(), "a smaller crop can use the surviving source without another gesture");
        zoom.present(&rig, jobs);
        assert_single_overlay(&rig, 128);
    }
    if !huge {
        if route == MemoryRoute::Preparation { zoom_into_quadrant(&rig, false); }
        rig.app.invoke_zoom_at(80., 80., 1.);
        zoom.tick(&rig);
        zoom.present(&rig, zoom.stage(&rig));
        assert_single_overlay(&rig, 128);
    }
    (rig.navigation.prime_jump())(position(&rig, &control));
    zoom_into_quadrant(&rig, false);
    zoom.tick(&rig);
    zoom.present(&rig, zoom.stage(&rig));
    assert!(rig.app.get_region_active() && red_at_centre(rig.app.get_region_photo()) > 210);
}

fn memory_zoom_matrix(route: MemoryRoute, progressive: bool) {
    memory_zoom_row(route, progressive, "input", true);
    if !progressive {
        memory_zoom_row(route, false, "source storage", false);
        if route == MemoryRoute::Explicit { memory_zoom_row(route, false, "crop RGBA", false); }
    }
    for site in ["input", if progressive { "progressive coefficients" } else { "coefficient row" },
        "component plane", "upsampling row", "packed output"] {
        memory_zoom_row(route, progressive, site, false);
    }
}

#[test]
fn round255_unstored_preparation_keeps_the_photo_and_remembers_the_refusal() {
    if !own_room(module_path!(), "round255_unstored_preparation_keeps_the_photo_and_remembers_the_refusal") { return; }
    memory_zoom_row(MemoryRoute::Preparation, false, "source storage", false);
}

#[test]
fn round250_joined_baseline() {
    if !own_room(module_path!(), "round250_joined_baseline") { return; }
    memory_zoom_matrix(MemoryRoute::Joined, false);
}
#[test]
fn round250_joined_progressive() {
    if !own_room(module_path!(), "round250_joined_progressive") { return; }
    memory_zoom_matrix(MemoryRoute::Joined, true);
}
#[test]
fn round250_explicit_baseline() {
    if !own_room(module_path!(), "round250_explicit_baseline") { return; }
    memory_zoom_matrix(MemoryRoute::Explicit, false);
}
#[test]
fn round250_explicit_progressive() {
    if !own_room(module_path!(), "round250_explicit_progressive") { return; }
    memory_zoom_matrix(MemoryRoute::Explicit, true);
}

#[test]
fn round250_stopped_photo_without_a_joiner() {
    if !own_room(module_path!(), "round250_stopped_photo_without_a_joiner") { return; }
    for progressive in [false, true] {
        memory_zoom_row(MemoryRoute::Preparation, progressive, "component plane", false);
    }
}

#[test]
fn round250_corrupt_jpeg_keeps_its_zoom_failure_mark() {
    if !own_room(module_path!(), "round250_corrupt_jpeg_keeps_its_zoom_failure_mark") { return; }
    let samples = Samples::new("250-corrupt", 0);
    let path = samples.dir.join("broken.jpg");
    grey_420(&path, (512, 512), false);
    let mut data = std::fs::read(&path).unwrap();
    let sos = data.windows(2).position(|b| b == [255, 218]).unwrap();
    data[sos+6] = 0x33; // This scan refers to Huffman tables that do not exist.
    std::fs::write(&path, data).unwrap();
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    let at = position(&rig, &path);
    (rig.navigation.prime_jump())(at);
    setup_stage(&rig);
    let zoom = ZoomRig::new(&rig, None);
    zoom_into_quadrant(&rig, false);
    zoom.tick(&rig);
    assert!(zoom.stage(&rig).is_empty());
    assert!(rig.roi.failed.lock().unwrap().contains(&(rig.memory.generation().load(Ordering::Relaxed), at)));
}

#[test]
fn round250_a_waiting_compare_half_follows_its_photo_and_leaves_the_other_half_free() {
    if !own_room(module_path!(), "round250_a_waiting_compare_half_follows_its_photo_and_leaves_the_other_half_free") { return; }
    let samples = Samples::new("250-compare", 0);
    let a = samples.dir.join("left.jpg");
    let b = samples.dir.join("right.jpg");
    coloured_jpeg(&a, SMALL as u16, 110);
    coloured_jpeg(&b, SMALL as u16, 230);
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    let initial = position(&rig, &a);
    (rig.navigation.prime_jump())(initial);
    setup_stage(&rig);
    let zoom = ZoomRig::new(&rig, None);
    let receipt = focus_preparation(&rig, initial);
    rig.roi.sources.probe.arm("input", None);
    zoom_into_quadrant(&rig, false);
    zoom.tick(&rig);
    assert!(zoom.stage(&rig).is_empty());
    assert_eq!(rig.roi.sources.probe.fired.load(Ordering::Acquire), 1);
    rig.roi.sources.probe.lift();

    samples.jpeg("ahead.jpg");
    compare_reread_land(&rig, &samples.dir);
    let left = position(&rig, &a);
    let right = position(&rig, &b);
    assert_ne!(initial, left);
    assert_eq!(receipt.destination().unwrap().1, left);
    set_compare_pair(&rig, left, right);
    // The real Compare frame publishes these indices before the next input callback.
    rig.app.set_cmp_a_idx(left as i32);
    rig.app.set_cmp_b_idx(right as i32);
    rig.app.set_cmp_aspect_a(1.);
    rig.app.set_cmp_aspect_b(1.);
    rig.app.set_zoom(4.);
    zoom.tick(&rig);
    let jobs = zoom.stage(&rig);
    assert_eq!(jobs.len(), 1);
    zoom.present(&rig, jobs);
    assert!(!rig.app.get_region_a_active() && rig.app.get_region_b_active());
    assert!(red_at_centre(rig.app.get_region_photo_b()) > 210);
    let requests = rig.roi.sources.probe.requests.load(Ordering::Acquire);
    zoom.tick(&rig);
    assert!(zoom.stage(&rig).is_empty());
    assert_eq!(rig.roi.sources.probe.requests.load(Ordering::Acquire), requests, "the covered half must not resubmit an empty request");

    let (dims_tx, _) = channel();
    inspection::wire(&rig.app, &Rc::default(), &Rc::new(Cell::new(Instant::now())),
        &Rc::new(RefCell::new((96,96))), &rig.roi, &Rc::new(meta::PerShotMeta::new(4)), &dims_tx,
        rig.memory.generation(), &rig.current, &rig.rot);
    rig.app.invoke_compare_zoom_input(true);
    zoom.tick(&rig);
    zoom.present(&rig, zoom.stage(&rig));
    assert!(rig.app.get_region_a_active() && rig.app.get_region_b_active());
}

#[test]
fn round265_card_refusal_releases_the_zoom_worker_without_publishing() {
    if !own_room(module_path!(), "round265_card_refusal_releases_the_zoom_worker_without_publishing") {
        return;
    }
    for site in ["plane storage", "crop planes"] {
        let Some(nv) = falcon_nvjpeg::NvjpegContext::new() else {
            eprintln!("SKIP: hardware JPEG decoder unavailable");
            return;
        };
        let samples = Samples::new(&format!("265-{site}"), 0);
        std::fs::remove_file(&samples.tiff).unwrap();
        coloured_jpeg(&samples.dir.join("generated.jpg"), SMALL as u16, 150);
        let rig = Rig::new();
        (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
        setup_stage(&rig);
        let zoom = ZoomRig::new(&rig, Some(nv));
        let sources = &rig.roi.sources;
        let visible = slint::Image::from_rgb8(slint::SharedPixelBuffer::<slint::Rgb8Pixel>::clone_from_slice(&[128u8; 12], 2, 2));
        rig.app.set_photo(visible.clone());
        sources.probe.arm(site, None);
        zoom_into_quadrant(&rig, false);
        for _ in 0..3 {
            zoom.tick(&rig);
            assert!(zoom.stage(&rig).is_empty(), "partial publication or RGB retry at {site}");
            assert!(!zoom.busy.load(Ordering::Acquire));
            assert!(rig.roi.failed.lock().unwrap().is_empty());
            assert!(rig.app.get_photo() == visible);
        }
        assert_eq!(sources.probe.fired.load(Ordering::Acquire), 1, "{site}");
        assert_eq!(sources.probe.requests.load(Ordering::Acquire), 1, "{site}");
        sources.probe.lift();
        sources.zoom_gesture([0,0]);
        zoom.tick(&rig);
        assert!(matches!(zoom.stage(&rig).first(), Some(UploadJob::RoiYuv(_))));
    }
}

#[test]
fn round265_huge_card_header_and_portable_stop() {
    if !crate::hw_child::run_here(module_path!(), "round265_huge_card_header_and_portable_stop") { return; }
    let Some(mut dec) = falcon_nvjpeg::NvJpegDecoder::create(Arc::new(AtomicBool::new(true))) else {
        eprintln!("SKIP: hardware JPEG decoder unavailable");
        return;
    };
    let samples = Samples::new("265-header", 0);
    let path = samples.dir.join("generated.jpg");
    let shot = Shot { id: 0, name: String::new(), has_raw: false, has_jpg: true,
        raw: None, jpg: Some(path.clone()), kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None };
    for progressive in [false,true] {
        grey_420(&path, (24576,10240), progressive);
        let jpeg = std::fs::read(&path).unwrap();
        let exif = b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        let mut image = vec![255,216,255,225];
        image.extend(((exif.len()+2) as u16).to_be_bytes());
        image.extend(exif);
        image.extend(&jpeg[2..]);
        std::fs::write(&path, image).unwrap();
        assert_eq!(falcon_decode::read_orientation(&shot,false),Some(6));
        let count = &falcon_decode::jpeg_allocation_probe::CARD_READ;
        count.set(0);
        let mut source = None;
        let result = dec.request(&mut source,&shot,Vec::new(),
            falcon_nvjpeg::Request::Detail { target: 3072, yuv: true },||false,||{}).unwrap();
        eprintln!("24576x10240 progressive={progressive}, card input bytes={}, accepted={}",count.get(),result.is_some());
        match result {
            None => {
                assert_eq!(count.get(),4096);
                // Earlier rows exercise full progressive allocation failures.
                if !progressive {
                    let frame = source.unwrap().cpu_detail(3072).unwrap().unwrap();
                    assert_eq!((frame.w,frame.h),(3072,1280));
                    assert!(frame.rgba.chunks_exact(4).all(|p| p == [128,128,128,255]));
                }
            }
            Some(DecodedPixels::Rgb8 {w,h,..}) if !progressive => assert_eq!((w,h),(3072,1280)),
            _ => panic!("unexpected hardware layout"),
        }
    }
}

// A memory skip follows the real reply/ticket drain. Treating it as a
// cancellation resends every tick, treating it as a failure poisons this photo.
#[test]
fn round265_detail_pressure_drops_the_claim_and_waits_for_a_new_request() {
    let samples = Samples::new("265-detail", 0);
    std::fs::remove_file(&samples.tiff).unwrap();
    coloured_jpeg(&samples.dir.join("generated.jpg"), SMALL as u16, 170);
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    let (tx,rx) = channel();
    let busy = AtomicBool::new(false);
    sharp_prefetch(&rig,&busy,&tx);
    let pending = rx.try_recv().unwrap();
    let stage = SharpStaging::new();
    let generation = rig.memory.generation().load(Ordering::Relaxed);
    stage.stage(&rig,Some(Detail {
        ticket:pending.ticket, id:0, gen:generation, epoch:rig.detail_epoch.load(Ordering::Relaxed),
        rgba:Vec::new(),w:0,h:0,ms:0,gpu:false,skipped:Some(falcon_decode::DecodeError::Oom),yuv:None,base:0,
    }));
    assert!(rig.detail.sent.borrow().is_empty());
    assert!(rig.detail.requests.borrow().ticket_at(0).is_none());
    assert!(rig.detail.failed.borrow().is_empty());
    assert!(stage.assigned.try_recv().is_err());
    assert_no_duplicate_sharp_request(&rig);
    rig.detail_epoch.fetch_add(1,Ordering::Release);
    sharp_prefetch(&rig,&AtomicBool::new(false),&tx);
    assert!(rx.try_recv().is_ok());
}

#[test]
fn round267_card_miss_serves_detail_then_retries_the_card() {
    if !own_room(module_path!(), "round267_card_miss_serves_detail_then_retries_the_card") { return; }
    for site in ["device-room", "device", "execution", "host-room", "y"] {
        let Some(mut nv) = falcon_nvjpeg::NvjpegContext::new() else {
            eprintln!("SKIP: hardware JPEG decoder unavailable");
            return;
        };
        nv.refuse_next = Some(site);
        let samples = Samples::new(&format!("267-detail-{site}"), 0);
        std::fs::remove_file(&samples.tiff).unwrap();
        coloured_jpeg(&samples.dir.join("generated.jpg"), SMALL as u16, 150);
        let rig = Rig::new();
        (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
        rig.detail_dim.store(SMALL, Ordering::Release);
        let worker = SharpWorker::with_card(&rig, Some(nv));
        worker.request(&rig);
        let reply = worker.wait();
        let stage = SharpStaging::new();
        let host = matches!(site, "host-room" | "y");
        assert_eq!(reply.skipped, host.then_some(falcon_decode::DecodeError::Oom), "{site}");
        assert!(!reply.gpu && reply.yuv.is_none());
        assert_eq!(reply.rgba.is_empty(), host);
        assert!(!support::yuv_refused(reply.gen, 0, support::YuvRequest::Detail(reply.epoch)));
        stage.stage(&rig, Some(reply));
        assert!(rig.detail.sent.borrow().is_empty());
        assert!(rig.detail.requests.borrow().ticket_at(0).is_none());
        assert!(rig.detail.failed.borrow().is_empty());
        if host {
            assert_no_duplicate_sharp_request(&rig);
            assert!(stage.assigned.try_recv().is_err());
        } else {
            assert!(rig.detail.refused.borrow().is_empty());
            let job = stage.assigned.try_recv().unwrap();
            drain_uploads(&rig, [sharp_done(job)], support::PublishGate::Full);
            assert!(rig.detail.cache.borrow_mut().remove(&0).is_some());
            worker.request(&rig);
            assert!(worker.wait().yuv.is_some(), "{site}");
        }
    }
}

#[test]
fn round267_card_miss_serves_zoom_then_retries_the_card() {
    if !own_room(module_path!(), "round267_card_miss_serves_zoom_then_retries_the_card") { return; }
    for site in ["device-room", "device", "execution", "host-room", "y"] {
        let Some(mut nv) = falcon_nvjpeg::NvjpegContext::new() else {
            eprintln!("SKIP: hardware JPEG decoder unavailable");
            return;
        };
        nv.refuse_next = Some(site);
        let samples = Samples::new(&format!("267-zoom-{site}"), 0);
        std::fs::remove_file(&samples.tiff).unwrap();
        coloured_jpeg(&samples.dir.join("generated.jpg"), SMALL as u16, 150);
        let rig = Rig::new();
        (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
        setup_stage(&rig);
        let zoom = ZoomRig::new(&rig, Some(nv));
        zoom_into_quadrant(&rig, false);
        let probe = ZoomProbe::watch(&samples.dir.join("generated.jpg"), None);
        zoom.tick(&rig);
        let jobs = zoom.stage(&rig);
        let gen = rig.memory.generation().load(Ordering::Relaxed);
        let key = rig.roi.sources.key(0, gen, false, Gamut::Srgb, falcon_color::custom_profile_gen());
        let host = matches!(site, "host-room" | "y");
        assert_eq!(rig.roi.sources.may_decode_planes(&key), !host, "{site}");
        assert!(!support::yuv_refused(gen, 0, support::YuvRequest::Zoom));
        assert!(rig.roi.failed.lock().unwrap().is_empty());
        assert!(!zoom.busy.load(Ordering::Acquire));
        if host {
            assert!(jobs.is_empty());
            probe.quiet();
        } else {
            assert!(matches!(jobs.first(), Some(UploadJob::Roi(_))), "{site}");
            probe.expect(ZoomEvent::Rgb);
            // No tile has landed yet. Coverage asks again without a new gesture.
            zoom.tick(&rig);
            assert!(matches!(zoom.stage(&rig).first(), Some(UploadJob::RoiYuv(_))), "{site}");
        }
    }
}

#[test]
fn round267_only_gamut_memory_failure_pauses_detail() {
    use falcon_decode::{jpeg_allocation_probe::FAIL, DecodeError};
    let samples = Samples::new("267-colour", 0);
    std::fs::remove_file(&samples.tiff).unwrap();
    coloured_jpeg(&samples.dir.join("generated.jpg"), SMALL as u16, 150);
    for memory in [true, false] {
        let rig = Rig::new();
        (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
        let (tx, rx) = channel();
        sharp_prefetch(&rig, &AtomicBool::new(false), &tx);
        let pending = rx.try_recv().unwrap();
        let result = if memory {
            FAIL.set(Some("metadata"));
            falcon_decode::try_shot_source_gamut(&rig.list()[0])
        } else {
            // The current probe absorbs ordinary misses. Exercise a propagated error at its boundary.
            Err(DecodeError::Io.into())
        };
        let reason = window_render::detail_gamut_skip(falcon_decode::is_oom(&result.unwrap_err()));
        assert_eq!(FAIL.take(), None);
        let stage = SharpStaging::new();
        stage.stage(&rig, Some(Detail {
            ticket: pending.ticket, id: 0, gen: rig.memory.generation().load(Ordering::Relaxed),
            epoch: rig.detail_epoch.load(Ordering::Relaxed), rgba: Vec::new(), w: 0, h: 0, ms: 0,
            gpu: false, skipped: Some(reason), yuv: None, base: 0,
        }));
        assert!(rig.detail.failed.borrow().is_empty());
        assert!(stage.assigned.try_recv().is_err());
        sharp_prefetch(&rig, &AtomicBool::new(false), &tx);
        assert_eq!(rx.try_recv().is_ok(), !memory);
    }
}

#[test]
fn round272_zoom_without_room() {
    zoom_big_tiff(false);
}
#[test]
#[ignore = "prepares a real 9.29 GB RGB source and cuts a zoom tile"]
fn round272_zoom_with_room() {
    let room = falcon_decode::admission::remaining();
    eprintln!("Available after margin: {room} bytes");
    assert!(room > falcon_decode::huge_tiff::RGB_BYTES + (256 << 20));
    zoom_big_tiff(true);
}

fn zoom_big_tiff(enough: bool) {
    let samples = Samples::new(if enough { "272-zoom" } else { "272-refusal" }, 0);
    falcon_decode::huge_tiff::write(&samples.tiff, true, falcon_decode::huge_tiff::SIZE, 0);
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&samples.dir, 1));
    setup_stage(&rig);
    let visible = slint::Image::from_rgb8(slint::SharedPixelBuffer::<slint::Rgb8Pixel>::clone_from_slice(
        &[128u8; 12],
        2,
        2,
    ));
    rig.app.set_photo(visible.clone());
    rig.app.set_photo_ready(true);
    let zoom = ZoomRig::new(&rig, None);
    let sources = &rig.roi.sources;
    if !enough {
        sources.probe.override_room.store(1 << 30, Ordering::Relaxed);
    }
    let key = focus_preparation(&rig, 0);
    let probe = ZoomProbe::watch(&samples.tiff, None);
    zoom_into_quadrant(&rig, false);
    let start = Instant::now();
    zoom.tick(&rig);
    let jobs = zoom.stage(&rig);
    assert!(rig.roi.failed.lock().unwrap().is_empty());
    if enough {
        assert!(!jobs.is_empty());
        probe.expect(ZoomEvent::Rgb);
        let UploadJob::Roi(tile) = &jobs[0] else { panic!("expected an RGB tile") };
        assert_eq!(tile.source_dims, falcon_decode::huge_tiff::SIZE);
        let mark = |start: f32, end: f32| 40 + 80 * ((start + end) * 1.5).floor() as u8;
        let expected = [mark(tile.u0, tile.u1), mark(tile.v0, tile.v1), 100];
        let at = ((tile.h / 2 * tile.w + tile.w / 2) * 4) as usize;
        for (&actual, expected) in tile.rgba[at..at + 3].iter().zip(expected) {
            assert!(actual.abs_diff(expected) <= 2, "{actual} vs {expected}");
        }
        #[cfg(windows)]
        {
            use windows::Win32::System::{
                ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
                Threading::GetCurrentProcess,
            };
            let mut counters = PROCESS_MEMORY_COUNTERS::default();
            let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            // SAFETY: this process, writable output of the stated size.
            unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) }.unwrap();
            eprintln!(
                "Peak working set {} bytes, peak commit {} bytes",
                counters.PeakWorkingSetSize, counters.PeakPagefileUsage
            );
        }
        probe.quiet();
        eprintln!("Zoom with {} RGB bytes took {:?}", falcon_decode::huge_tiff::RGB_BYTES, start.elapsed());
    } else {
        assert!(jobs.is_empty());
        assert!(matches!(sources.lookup(key), crate::zoom_source::Lookup::NoRoom));
        assert!(rig.app.get_photo() == visible && rig.app.get_photo_ready());
        probe.quiet();
    }
}

//! Leaving a folder (lag round, brief LANDING, 2 December 2026): a landing lets go of what the folder it leaves
//! had prepared (the RAM cache's frames, the thumbnails, the frost mips, the previews' blur mips), with the REAL
//! folder-opening actions (`landing_tests::Rig`). The caches are filled as a long visit to a large folder leaves
//! them (the owner's run: 87 frames, 3649 MB, in the RAM cache; a thumbnail for every photo on Turbo).

use super::landing_tests::{generated_folder_for, open_scan, Rig};
use super::*;
use falcon_color::Gamut;

/// A folder of `n` folders and no photo of its own: a year folder, whose front page opens.
fn front_page_folder(n: usize) -> PathBuf {
    // Several leaving tests can reach a cold fixture at once. Do not let a second
    // builder remove a directory while the first is about to write its picture.
    static CREATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = CREATE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("falcon_landing_front_{n}"));
    let done = dir.join(".complete");
    if !done.exists() {
        for i in 0..n {
            let sub = dir.join(format!("event {i:03}"));
            std::fs::create_dir_all(&sub).unwrap();
            std::fs::write(sub.join("IMG_00001.jpg"), [1u8; 64]).unwrap();
        }
        std::fs::write(&done, b"").unwrap();
    }
    dir
}

/// What a long visit leaves in the caches, in sizes a test can set: `frames` frames of `frame_bytes` in the RAM
/// cache, a thumbnail of `thumb` (w, h) for each of `thumbs` photos (and its shared source for `sources` of them), the
/// 400 frost mips the frost map keeps, and `previews` previews with their blur mips.
pub(super) struct Visit {
    pub(super) frames: usize,
    pub(super) frame_bytes: usize,
    pub(super) thumbs: usize,
    pub(super) thumb: (u32, u32),
    pub(super) sources: usize,
    pub(super) previews: usize,
}

const MIP: (u32, u32) = (160, 107);

fn mip() -> Arc<[u8]> {
    vec![5u8; (MIP.0 * MIP.1 * 4) as usize].into()
}

/// What was put in, watched without being kept alive (a thumbnail's pixels by a clone of their shared buffer: freed
/// once that clone is the last one, which [`unique`] tells).
#[derive(Default)]
pub(super) struct Watched {
    pub(super) frames: Vec<std::sync::Weak<[u8]>>,
    pub(super) thumbs: Vec<slint::SharedPixelBuffer<slint::Rgba8Pixel>>,
    pub(super) sources: Vec<std::sync::Weak<crate::shared_thumb::Photo>>,
    pub(super) frost: Vec<std::sync::Weak<[u8]>>,
}

/// Fills the rig's caches as `visit` says, each store under the photo its place holds now.
pub(super) fn fill(rig: &Rig, visit: &Visit) -> Watched {
    let mut watched = Watched::default();
    let n = rig.list().len();
    // The RAM cache's budget as a 32 GB machine's (8 GiB, its nominal ceiling), so nothing put in is evicted.
    *rig.l2.borrow_mut() = L2Store::new(8 << 30, 32 << 30);
    for i in 0..visit.frames.min(n) {
        let rgba: Arc<[u8]> = vec![7u8; visit.frame_bytes].into();
        let blur = mip();
        watched.frames.push(Arc::downgrade(&rgba));
        watched.frames.push(Arc::downgrade(&blur));
        let entry = l2::L2Entry { rendition: Default::default(), rgba, w: 1, h: 1, blur, bw: MIP.0, bh: MIP.1, dim: 3840, gamut: Gamut::Srgb, master: false, epoch: 0 };
        rig.l2.borrow_mut().insert(i, entry, 0, &|_| false);
    }
    assert_eq!(rig.l2.borrow().len(), visit.frames.min(n), "every frame stays in the RAM cache");
    {
        let mut thumbs = rig.film.thumbs.borrow_mut();
        for i in 0..visit.thumbs.min(n) {
            let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(visit.thumb.0, visit.thumb.1);
            watched.thumbs.push(buf.clone());
            thumbs.insert(i, (slint::Image::from_rgba8(buf), 1));
        }
        let mut sources = rig.film.thumb_sources.borrow_mut();
        for i in 0..visit.sources.min(n) {
            let photo = Arc::new(crate::shared_thumb::Photo {
                pixels: slint::SharedPixelBuffer::new(visit.thumb.0, visit.thumb.1), gamut: Gamut::Srgb,
                route: falcon_decode::DecodeRoute::Cpu, orientation: None, source_dims: None,
            });
            watched.sources.push(Arc::downgrade(&photo));
            sources.insert(i, photo);
        }
    }
    {
        let mut frost = rig.film.frost.lock().unwrap();
        for i in 0..400.min(n) {
            let m = mip();
            watched.frost.push(Arc::downgrade(&m));
            frost.insert(identity::live_id(i).unwrap(), (m, MIP.0, MIP.1, Gamut::Srgb));
        }
    }
    {
        let mut cache = rig.fast.cache.borrow_mut();
        for i in 0..visit.previews.min(n) {
            let img = slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1));
            cache.insert(i, tick::FastEntry { rendition: Default::default(), img, w: 1, h: 1, blur: mip(), bw: MIP.0, bh: MIP.1, dim: 3840, turns: 0 });
        }
    }
    watched
}

/// Is this clone of a thumbnail's pixels the last one (so the buffer would have been freed without it)? Asked once
/// per buffer: a shared buffer is copied by the question.
fn unique(buf: &mut slint::SharedPixelBuffer<slint::Rgba8Pixel>) -> bool {
    let at = buf.as_bytes().as_ptr();
    at == buf.make_mut_bytes().as_ptr()
}

/// The owner's run (timing24, P6): a photo view on a folder of 5000 photos, 87 frames of 42 MB in the RAM cache,
/// a thumbnail for every photo (Turbo prepares the whole folder), 55 previews.
pub(super) fn owners_visit() -> Visit {
    Visit { frames: 87, frame_bytes: 42 << 20, thumbs: 5000, thumb: (256, 171), sources: 0, previews: 55 }
}

/// The same visit in the counts that matter here and small buffers: every row reads how many buffers were freed
/// where, never a time.
fn counted_visit() -> Visit {
    Visit { frames: 87, frame_bytes: 64 << 10, thumbs: 5000, thumb: (16, 11), sources: 5000, previews: 55 }
}

/// A rig standing on photo 2500 of a folder of 5000, its caches as [`counted_visit`] leaves them.
fn after_a_long_visit(tag: &str) -> (Rig, Watched) {
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&generated_folder_for(tag, 5000), 1));
    *rig.current.borrow_mut() = 2500;
    let watched = fill(&rig, &counted_visit());
    (rig, watched)
}

/// Leaving for the parent's front page, as the title bar's folder row opens it.
fn open_the_front_page(rig: &Rig) {
    let done = open_scan(&front_page_folder(82), 2);
    assert!(done.shots.is_empty() && done.front_page, "the parent opens its front page");
    (rig.actions.apply_scan)(done);
}

fn dead<T: ?Sized>(watched: &[std::sync::Weak<T>]) -> usize {
    watched.iter().filter(|w| w.strong_count() == 0).count()
}

/// Leaving a folder of 5000 photos for its parent's front page frees none of the RAM cache's frames on the interface
/// thread: the landing hands them over, and they are all freed once the let-go thread drops them (nothing kept).
///
/// FALSIFIER: `L2Store::clear` back to `self.map.clear()`: all 174 buffers are freed inside the landing.
#[test]
fn leaving_a_folder_of_5000_for_its_parents_front_page_frees_none_of_its_ram_frames_on_the_interface_thread() {
    let (rig, watched) = after_a_long_visit("leave_frames");
    let hold = let_go::hold();
    open_the_front_page(&rig);
    let here = dead(&watched.frames);
    eprintln!("LANDING RAM frames freed on the interface thread by the landing: {here} of {}", watched.frames.len());
    assert_eq!(here, 0, "the landing freed {here} of the RAM cache's {} buffers on the interface thread", watched.frames.len());
    assert_eq!(rig.l2.borrow().len(), 0, "the RAM cache is empty for the new folder at once");
    assert!(hold.packages() > 0);
    drop(hold);
    assert_eq!(dead(&watched.frames), watched.frames.len(), "every frame is freed once the let-go thread drops them");
}

/// Leaving a folder of 5000 photos for its parent's front page frees none of its 5000 thumbnails on the interface
/// thread.
///
/// FALSIFIER: `Film::on_folder_swap` clears `thumbs` in place again: all 5000 are freed inside the landing.
#[test]
fn leaving_a_folder_of_5000_for_its_parents_front_page_frees_none_of_its_thumbnails_on_the_interface_thread() {
    let (rig, mut watched) = after_a_long_visit("leave_thumbs");
    let hold = let_go::hold();
    open_the_front_page(&rig);
    assert!(rig.film.thumbs.borrow().is_empty(), "the thumbnails are gone for the new folder at once");
    let here = watched.thumbs.iter_mut().map(unique).filter(|&u| u).count();
    eprintln!("LANDING thumbnails freed on the interface thread by the landing: {here} of {}", watched.thumbs.len());
    assert_eq!(here, 0, "the landing freed {here} of the {} thumbnails on the interface thread", watched.thumbs.len());
    drop(hold);
}

/// Opening another folder of 5000 photos from one of 5000 (any landing that leaves a folder, not only a front page)
/// frees none of the thumbnails' shared sources and none of the frost mips on the interface thread, and all of them
/// once the let-go thread drops them.
///
/// FALSIFIER: `Film::on_folder_swap` clears `thumb_sources` and `frost` in place again.
#[test]
fn opening_another_folder_of_5000_from_one_of_5000_frees_none_of_the_thumbnail_sources_or_frost_mips_on_the_interface_thread() {
    let (rig, watched) = after_a_long_visit("leave_sources");
    let other = generated_folder_for("leave_sources_other", 5000);
    let hold = let_go::hold();
    (rig.actions.apply_scan)(open_scan(&other, 2));
    assert_eq!(rig.list().len(), 5000, "the other folder is on screen");
    let (sources, frost) = (dead(&watched.sources), dead(&watched.frost));
    eprintln!("LANDING sources freed on the interface thread: {sources} of {}; frost mips {frost} of {}", watched.sources.len(), watched.frost.len());
    assert_eq!((sources, frost), (0, 0), "the landing freed {sources} sources and {frost} frost mips on the interface thread");
    drop(hold);
    assert_eq!((dead(&watched.sources), dead(&watched.frost)), (watched.sources.len(), watched.frost.len()), "all freed by the let-go thread");
}

fn laps<R>(work: impl FnOnce() -> R) -> (R, Duration, Vec<(&'static str, Duration)>) {
    LAPS.with(|l| *l.borrow_mut() = Some((Instant::now(), Vec::new())));
    let began = Instant::now();
    let r = work();
    let took = began.elapsed();
    let laps = LAPS.with(|l| l.borrow_mut().take()).map(|(_, v)| v).unwrap_or_default();
    (r, took, laps)
}

/// MEASUREMENT (run by name, `--ignored`): which part of the landing takes the interface thread's time when a photo
/// view on a large folder opens its parent's front page. Prints each part's time over 0.3 ms.
#[test]
#[ignore]
fn measure_leaving_for_the_front_page() {
    let photos = generated_folder_for("leaving", 5000);
    for round in 0..2 {
        let rig = Rig::new();
        (rig.actions.apply_scan)(open_scan(&photos, 1));
        *rig.current.borrow_mut() = 2500;
        let filled = if round == 0 { Visit { frames: 0, thumbs: 0, previews: 0, ..owners_visit() } } else { owners_visit() };
        drop(fill(&rig, &filled));
        let ((), took, l) = laps(|| open_the_front_page(&rig));
        let mut parts: Vec<_> = l.iter().filter(|(_, d)| d.as_micros() >= 300).map(|(n, d)| format!("{n}={:.1}", d.as_secs_f64() * 1e3)).collect();
        if parts.is_empty() { parts.push("-".into()); }
        eprintln!("LANDING leave 5000 for a front page, caches {}: {:.1} ms [{}]",
            if round == 0 { "empty" } else { "as the owner's run (87 frames, 5000 thumbnails)" }, took.as_secs_f64() * 1e3, parts.join(" "));
    }
}

// ── Codex review 128: what is on its way back is counted, and memory decisions are taken on it ─────────────────────────

/// The RAM cache's low water on a 32 GB machine (`l2_low_water`: 6 % of the total, at least 1.5 GiB), and its band.
const LOW_32: u64 = 32 * (1 << 30) / 100 * 6;
const BAND: u64 = 3 * (1 << 30) / 2;

/// A pressure sample taken while the left folder's frames are on their way back (a free-memory reading just under the
/// low water, the hand-over's bytes not yet freed) does not step the RAM cache down; the same reading with nothing
/// pending does.
///
/// FALSIFIER: `l2::free_soon` returns `avail` alone: the first sample steps the cache down.
#[test]
fn a_pressure_sample_while_the_left_folders_frames_are_on_their_way_back_does_not_step_the_cache_down_and_one_with_nothing_pending_does() {
    let (rig, watched) = after_a_long_visit("pressure_pending");
    let frames: u64 = watched.frames.iter().filter_map(|w| w.upgrade()).map(|a| a.len() as u64).sum();
    let hold = let_go::hold();
    open_the_front_page(&rig);
    let pending = let_go::pending_bytes();
    assert!(pending >= frames, "the frames handed over are counted: {pending} pending, {frames} of frames");
    let avail = LOW_32 - 1;
    let before = rig.l2.borrow().effective_budget();
    let action = rig.l2.borrow_mut().pressure_sample(l2::free_soon(avail, pending), 0, false, &|_| false);
    assert_eq!(action, l2::PressureAction::None, "a sample inside the hand-over latches nothing");
    assert_eq!(rig.l2.borrow().effective_budget(), before);
    drop(hold);
    assert_eq!(let_go::pending_bytes(), 0, "the count falls to 0 once everything is freed");
    let action = rig.l2.borrow_mut().pressure_sample(l2::free_soon(avail, let_go::pending_bytes()), 0, false, &|_| false);
    assert!(matches!(action, l2::PressureAction::Degrade { .. }), "the same reading with nothing pending is genuine pressure: {action:?}");
}

/// A thumbnail that shows its source's own pixels (unrotated, in the display's own gamut: `Photo::display` hands out
/// the same allocation) is counted once on its way back (Codex review 129: counted twice, real memory pressure
/// looked safe), and with the source, which is freed last (Codex review 130: counted with the thumbnail, the count
/// fell while the source still held the pixels); a thumbnail with pixels of its own (turned or converted) is counted
/// beside its source.
///
/// FALSIFIERS (each seen red): the thumbnails' count in `Film::on_folder_swap` no longer looks at the sources' pixels:
/// the six shared allocations count twice (20 buffers instead of 14). The shared allocation counted with the
/// thumbnail instead of the source: 4 buffers left instead of 10 once the thumbnails' package is freed.
#[test]
fn a_thumbnail_that_shows_its_sources_own_pixels_is_counted_once_on_its_way_back() {
    let rig = Rig::new();
    (rig.actions.apply_scan)(open_scan(&generated_folder_for("leave_shared", 12), 1));
    let (w, h) = (16u32, 11u32);
    let one = u64::from(w * h * 4);
    {
        let mut thumbs = rig.film.thumbs.borrow_mut();
        let mut sources = rig.film.thumb_sources.borrow_mut();
        for i in 0..10 {
            let photo = Arc::new(crate::shared_thumb::Photo {
                pixels: slint::SharedPixelBuffer::new(w, h), gamut: Gamut::Srgb,
                route: falcon_decode::DecodeRoute::Cpu, orientation: None, source_dims: None,
            });
            // The first six show the source's own pixels; the last four have pixels of their own.
            let pixels = if i < 6 { photo.display(Gamut::Srgb, 0) } else { slint::SharedPixelBuffer::new(w, h) };
            assert_eq!(pixels.as_bytes().as_ptr() == photo.pixels.as_bytes().as_ptr(), i < 6);
            thumbs.insert(i, (slint::Image::from_rgba8(pixels), 1));
            sources.insert(i, photo);
        }
    }
    let hold = let_go::hold();
    (rig.actions.apply_scan)(open_scan(&generated_folder_for("leave_shared_other", 12), 2));
    assert!(rig.film.thumbs.borrow().is_empty() && rig.film.thumb_sources.borrow().is_empty());
    assert_eq!(let_go::pending_bytes(), 14 * one, "the ten sources and the four thumbnails with pixels of their own");
    // The let-go thread frees the thumbnails' package first. The ten sources still hold their pixels then, the six
    // shared allocations among them: the count keeps all ten until the sources' package is freed (Codex review 130).
    while let_go::pending_bytes() == 14 * one {
        assert!(hold.free_next(), "a package lowers the count");
    }
    assert_eq!(let_go::pending_bytes(), 10 * one, "the thumbnails are freed, the ten sources still hold their pixels");
    drop(hold);
    assert_eq!(let_go::pending_bytes(), 0, "the count falls to 0 once everything is freed");
}

/// The pressure path's own clear (the step that disables the RAM cache) frees the frames at once, on the thread that
/// decided, and hands nothing to the let-go thread's queue.
///
/// FALSIFIER: `pressure_sample`'s `Disable` arm calls `self.clear()` again: the frames are handed over, still alive.
#[test]
fn the_pressure_paths_clear_frees_the_frames_at_once() {
    let mut store = L2Store::new(1 << 30, 32 << 30);
    let mut watched = Vec::new();
    for i in 0..4 {
        let rgba: Arc<[u8]> = vec![1u8; 64 << 10].into();
        watched.push(Arc::downgrade(&rgba));
        store.insert(i, l2::L2Entry { rendition: Default::default(), rgba, w: 1, h: 1, blur: mip(), bw: MIP.0, bh: MIP.1, dim: 3840, gamut: Gamut::Srgb, master: false, epoch: 0 }, 0, &|_| false);
    }
    let hold = let_go::hold();
    let mut disabled = false;
    for _ in 0..16 {
        if let l2::PressureAction::Disable { .. } = store.pressure_sample(0, 0, false, &|_| false) {
            disabled = true;
            break;
        }
    }
    assert!(disabled, "no free memory at all ends in the disabling step");
    assert_eq!(store.len(), 0);
    assert_eq!(dead(&watched), watched.len(), "every frame is freed at once, not handed over");
    assert_eq!((hold.packages(), let_go::pending_bytes()), (0, 0), "nothing queued, nothing pending");
}

/// Falsifier: use the RAM cache's installed-memory threshold on Windows.
#[cfg(windows)]
#[test]
fn round168_windows_release_hold_uses_fixed_low_water() {
    let gib = 1_u64 << 30;
    let pending = 100 << 20;
    let large = L2Store::new(8 << 30, 128 * gib);
    let small = L2Store::new(1 << 30, 8 * gib);

    assert!(small.work_ahead_waits(14 * gib / 10, pending), "1.4 GiB free holds preparation");
    assert!(!large.work_ahead_waits(6 * gib, pending), "6 GiB free leaves room for preparation");
}

/// Work ahead waits for bytes on their way back only when headroom is tight (free memory under the low water and its
/// band): with room to spare, or with nothing pending, nothing waits.
///
/// FALSIFIER: `L2Store::work_ahead_waits` answers `pending > 0` alone: it waits with room to spare.
#[test]
fn work_ahead_waits_for_bytes_on_their_way_back_only_when_headroom_is_tight() {
    let store = L2Store::new(8 << 30, 32 << 30);
    let pending = 100 << 20;
    let low_water = if cfg!(windows) { l2::L2_LOW_WATER_MIN } else { LOW_32 };
    assert!(store.work_ahead_waits(low_water + BAND - 1, pending), "tight headroom and bytes on their way back: work ahead waits");
    assert!(!store.work_ahead_waits(low_water + BAND, pending), "room to spare: nothing waits");
    assert!(!store.work_ahead_waits(0, 0), "nothing pending: nothing waits for it (genuine pressure has its own steps)");
}

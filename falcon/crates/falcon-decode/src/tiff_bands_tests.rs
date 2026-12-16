use super::*;
use crate::tiff_band_pixels_tests::{CHUNKS, SCRATCH_LIMIT};
use std::cell::{Cell, RefCell};
use std::fs::{self, File};
use std::sync::atomic::AtomicBool;
use tiff::encoder::{colortype, TiffEncoder};

thread_local! {
    pub(super) static AFTER_BAND: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    pub(crate) static OS_OOM: Cell<bool> = const { Cell::new(false) };
    pub(crate) static OS_ATTEMPTS: Cell<usize> = const { Cell::new(0) };
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Event {
    Reserve,
    Read,
}

pub(super) type Hook = std::sync::Arc<dyn Fn(Event, u32) + Send + Sync>;
thread_local! {
    pub(super) static LAST_METER: RefCell<Option<std::sync::Arc<crate::alloc_probe::Group>>> = const { RefCell::new(None) };
    pub(crate) static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
    pub(crate) static WIDTH: Cell<usize> = const { Cell::new(0) };
    pub(crate) static RAM_BYTES: Cell<Option<usize>> = const { Cell::new(None) };
}

struct Sample(std::path::PathBuf);

impl Sample {
    fn new(name: &str) -> Self {
        let build = std::env::var_os("CARGO_TARGET_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let folder = build.join("huge-samples");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(format!("tiff-249-{}-{name}.tif", std::process::id()));
        let mut enc = TiffEncoder::new(File::create(&path).unwrap()).unwrap();
        let mut img = enc.new_image::<colortype::RGBA16>(19, 27).unwrap();
        img.rows_per_strip(4).unwrap();
        img.write_data(&[0x8307u16; 19 * 27 * 4]).unwrap();
        Self(path)
    }
}

impl Drop for Sample {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn clear() {
    CHUNKS.set(0);
    OS_ATTEMPTS.set(0);
    crate::WHOLE_DECODES.set(0);
}

#[test]
fn stop_at_next_band() {
    RAM_BYTES.set(Some(0));
    let sample = Sample::new("stop");
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    assert!(scaled(&sample.0, 8, &stop, |_, _| true).unwrap().is_some());
    let before = crate::alloc_probe::live_bytes();
    let trigger = stop.clone();
    AFTER_BAND.set(Some(Box::new(move || {
        trigger.store(true, Ordering::Relaxed)
    })));
    clear();
    let err = scaled(&sample.0, 8, &stop, |_, _| true).unwrap_err();
    assert!(err.to_string().contains("stopped"));
    drop(err);
    assert!(
        crate::alloc_probe::live_bytes() <= before,
        "cancelled band retained heap storage"
    );
    assert_eq!(
        (CHUNKS.get(), OS_ATTEMPTS.get(), crate::WHOLE_DECODES.get()),
        (1, 0, 0)
    );
    assert!(scaled(&sample.0, 8, &AtomicBool::new(false), |_, _| true)
        .unwrap()
        .is_some());
}

#[test]
fn changed_handle_or_path_is_not_published() {
    for replace in [false, true] {
        let sample = Sample::new(if replace { "replace" } else { "overwrite" });
        let path = sample.0.clone();
        let spare = Sample::new(if replace { "new" } else { "unused" });
        AFTER_BAND.set(Some(Box::new(move || {
            if replace {
                let f = File::options().write(true).open(&spare.0).unwrap();
                f.set_len(f.metadata().unwrap().len() + 17).unwrap();
                drop(f);
                fs::rename(&spare.0, &path).unwrap();
            } else {
                use std::io::{Seek, SeekFrom, Write};
                let mut f = File::options().read(true).write(true).open(&path).unwrap();
                let stamp = f.metadata().unwrap().modified().unwrap();
                let offsets = Decoder::new(&f)
                    .unwrap()
                    .get_tag_u32_vec(Tag::StripOffsets)
                    .unwrap();
                f.seek(SeekFrom::Start(u64::from(offsets[1]))).unwrap();
                f.write_all(&[0xff; 8]).unwrap();
                // Keep length fixed and make the time change explicit on coarse filesystems.
                f.set_modified(stamp - std::time::Duration::from_secs(60))
                    .unwrap();
            }
        })));
        clear();
        let err = scaled(&sample.0, 8, &AtomicBool::new(false), |_, _| true).unwrap_err();
        assert!(err.to_string().contains("changed"), "{err}");
        assert!(CHUNKS.get() > 0);
        assert_eq!((OS_ATTEMPTS.get(), crate::WHOLE_DECODES.get()), (0, 0));
    }
}

#[test]
fn every_band_reservation_returns_oom_without_retry() {
    RAM_BYTES.set(Some(0));
    let sample = Sample::new("alloc");
    let shot = crate::tiff_band_pixels_tests::shot(&sample.0);
    let decode = || crate::decode_checked_keep(&shot, Some(8), crate::Keep::NONE);
    let mut failures = 0;
    for n in 0..32 {
        clear();
        crate::streaming_rgb8::FAILURE.set(Some(n));
        let result = decode();
        crate::streaming_rgb8::FAILURE.set(None);
        assert_eq!((OS_ATTEMPTS.get(), crate::WHOLE_DECODES.get()), (0, 0));
        match result {
            Err(e) => assert!(crate::decode::is_oom(&e), "{e}"),
            Ok(_) => break,
        }
        failures += 1;
        assert!(decode().is_ok());
    }
    // Subscriber, two tables per axis, sums, intermediate row, result, samples and RGB band.
    assert_eq!(failures, 10);
    SCRATCH_LIMIT.set(1);
    clear();
    let refused = decode();
    SCRATCH_LIMIT.set(usize::MAX);
    assert!(crate::decode::is_oom(&refused.unwrap_err()));
    assert_eq!(
        (CHUNKS.get(), OS_ATTEMPTS.get(), crate::WHOLE_DECODES.get()),
        (0, 0, 0)
    );
    assert!(decode().is_ok());
}

fn damage_second_strip(sample: &Sample) {
    use std::io::{Read, Seek, SeekFrom, Write};
    let mut f = File::options()
        .read(true)
        .write(true)
        .open(&sample.0)
        .unwrap();
    // The generated little-endian encoder writes classic LONG strip offsets.
    let mut head = [0; 8];
    f.read_exact(&mut head).unwrap();
    assert_eq!(&head[..4], b"II*\0");
    f.seek(SeekFrom::Start(
        u32::from_le_bytes(head[4..].try_into().unwrap()).into(),
    ))
    .unwrap();
    let mut count = [0; 2];
    f.read_exact(&mut count).unwrap();
    let mut patched = false;
    for _ in 0..u16::from_le_bytes(count) {
        let mut entry = [0; 12];
        f.read_exact(&mut entry).unwrap();
        if u16::from_le_bytes(entry[..2].try_into().unwrap()) == 273 {
            let table = u32::from_le_bytes(entry[8..].try_into().unwrap());
            f.seek(SeekFrom::Start(u64::from(table) + 4)).unwrap();
            f.write_all(&u32::MAX.to_le_bytes()).unwrap();
            patched = true;
            break;
        }
    }
    assert!(patched);
}

#[test]
fn bad_chunk_uses_original_os_fallback_once() {
    RAM_BYTES.set(Some(0));
    let sample = Sample::new("bad-chunk");
    damage_second_strip(&sample);
    let expected = crate::decode_tiff_rgb(&sample.0, crate::Keep::NONE)
        .and_then(|(px, w, h)| crate::finish_source_keep(px, w, h, Some(8)));
    clear();
    let actual = scaled(&sample.0, 8, &AtomicBool::new(false), |_, _| true).map(Option::unwrap);
    assert_eq!((CHUNKS.get(), OS_ATTEMPTS.get()), (1, 1));
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(3)
        .build()
        .unwrap();
    pool.install(|| {
        RAM_BYTES.set(Some(usize::MAX));
        clear();
        let result = scaled(&sample.0, 8, &AtomicBool::new(false), |_, _| true).map(Option::unwrap);
        assert_eq!((WIDTH.get(), OS_ATTEMPTS.get()), (3, 1));
        match (&result, &expected) {
            (Ok(a), Ok(b)) => assert_eq!(a, b),
            (Err(a), Err(b)) => assert_eq!(a.to_string(), b.to_string()),
            _ => panic!("parallel fallback differs"),
        }
    });
    match (actual, expected) {
        (Ok(a), Ok(b)) => assert_eq!(a, b),
        (Err(a), Err(b)) => assert_eq!(a.to_string(), b.to_string()),
        _ => panic!("band and whole decoder fallback results differ"),
    }
}

#[test]
fn parallel_stop_and_worker_reservation() {
    use std::sync::atomic::AtomicUsize;
    use std::sync::{Arc, Condvar, Mutex};
    let sample = Sample::new("helpers");
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(2)
        .build()
        .unwrap();
    pool.install(|| {
        RAM_BYTES.set(Some(usize::MAX));
        for oom in [true, false] {
            let stop = Arc::new(AtomicBool::new(false));
            let trigger = stop.clone();
            let active = Arc::new(AtomicUsize::new(0));
            let observed = active.clone();
            let rendezvous = (Mutex::new(0), Condvar::new());
            // First use of both HERE, outside the request's meter. On a Mac the standard library allocates a mutex's
            // and a condition variable's system object at their first use (64 and 48 bytes); first used inside the
            // hook, on a metered thread, they are freed only after the request and the row read 112 bytes of
            // "helper storage retained after error" (the Mac build of 14 December 2026). Windows allocates neither.
            drop(rendezvous.0.lock().unwrap());
            rendezvous.1.notify_all();
            let caller = std::thread::current().id();
            HOOK.set(Some(Arc::new(move |event, chunk| {
                if (oom && event == Event::Reserve) || (!oom && event == Event::Read) {
                    assert!(chunk < 2, "started another chunk after failure or stop");
                    let (lock, wake) = &rendezvous;
                    let mut n = lock.lock().unwrap();
                    *n += 1;
                    wake.notify_all();
                    let (_guard, wait) = wake
                        .wait_timeout_while(n, std::time::Duration::from_secs(10), |n| *n < 2)
                        .unwrap();
                    assert!(
                        !wait.timed_out(),
                        "two Rayon workers must reach the chunk together"
                    );
                    if oom {
                        if std::thread::current().id() != caller {
                            crate::streaming_rgb8::FAILURE.set(Some(0));
                        }
                    } else {
                        observed.fetch_add(1, Ordering::Relaxed);
                        trigger.store(true, Ordering::Relaxed);
                    }
                }
            })));
            clear();
            let result = scaled(&sample.0, 8, &stop, |_, _| true);
            HOOK.set(None);
            let error = result.unwrap_err();
            if oom {
                assert!(crate::decode::is_oom(&error));
            } else {
                assert!(error.to_string().contains("stopped"));
                assert_eq!(active.load(Ordering::Relaxed), 2);
            }
            let meter = LAST_METER.take().unwrap();
            meter.enter(|| drop(error));
            assert_eq!(meter.live(), 0, "helper storage retained after error");
            assert_eq!((OS_ATTEMPTS.get(), crate::WHOLE_DECODES.get()), (0, 0));
        }
    });
}

#[test]
fn tiff_first_input_refusal() {
    let sample = Sample::new("first-input");
    clear();
    crate::jpeg_allocation_probe::FAIL.set(Some("input"));
    let result = scaled(&sample.0, 8, &AtomicBool::new(false), |_, _| true);
    assert!(result.is_err_and(|e| is_oom(&e)));
    assert_eq!(crate::jpeg_allocation_probe::FAIL.take(), None);
    assert_eq!((CHUNKS.get(), OS_ATTEMPTS.get()), (0, 0));
}

#[test]
fn tiff_helper_input_refusal() {
    let sample = Sample::new("helper-input");
    let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
    pool.install(|| {
        RAM_BYTES.set(Some(usize::MAX));
        clear();
        let result = scaled(&sample.0, 8, &AtomicBool::new(false), |_, _| {
            assert_eq!(WIDTH.get(), 2);
            crate::jpeg_allocation_probe::FAIL.set(Some("input"));
            true
        });
        assert!(result.is_err_and(|e| is_oom(&e)));
        assert_eq!(crate::jpeg_allocation_probe::FAIL.take(), None);
        assert_eq!((CHUNKS.get(), OS_ATTEMPTS.get()), (0, 0));
    });
}

#[test]
fn tiff_os_refusal_preserves_memory_kind() {
    let sample = Sample::new("os-refusal");
    fs::write(&sample.0, b"II*\0").unwrap();
    OS_OOM.set(true);
    let error = crate::decode_tiff_rgb(&sample.0, crate::Keep::NONE).unwrap_err();
    assert!(!OS_OOM.take());
    assert!(is_oom(&error));
    let ordinary = crate::decode_tiff_rgb(&sample.0, crate::Keep::NONE).unwrap_err();
    assert!(!is_oom(&ordinary));
    assert!(ordinary.to_string().contains("OS codec also failed"));
}

#[test]
fn scaled_tiff_os_refusal_preserves_memory_kind() {
    RAM_BYTES.set(Some(0));
    let sample = Sample::new("scaled-os-refusal");
    damage_second_strip(&sample);
    clear();
    OS_OOM.set(true);
    let result = scaled(&sample.0, 8, &AtomicBool::new(false), |_, _| true);
    assert_eq!((CHUNKS.get(), OS_ATTEMPTS.get()), (1, 1));
    assert!(!OS_OOM.take());
    assert!(result.is_err_and(|e| is_oom(&e)));
}

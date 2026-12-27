//! Generated containers only. Count the physical reads at the camera source, including the table.
use super::*;
use std::cell::{Cell, RefCell};
use std::io::{Seek, SeekFrom, Write};
use std::ops::Range;

thread_local! {
    static READS: RefCell<Vec<Range<u64>>> = const { RefCell::new(Vec::new()) };
    static INTERRUPT: Cell<bool> = const { Cell::new(false) };
}
pub(super) fn record(at: u64, n: usize) {
    READS.with_borrow_mut(|v| v.push(at..at + n as u64));
    if n >= 65536 && INTERRUPT.replace(false) {
        admission::stop().unwrap().store(true, std::sync::atomic::Ordering::Relaxed);
    }
}
fn reads() -> Vec<Range<u64>> {
    READS.take()
}
const FAR: u32 = 600_309_759; // SOI straddles a 128 KiB boundary
struct Generated(Shot);
impl Generated {
    fn new(ext: &str, header: &[u8], at: u32, body: &[u8]) -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("falcon-276-{}-{id}.{ext}", std::process::id()));
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(header).unwrap();
        file.seek(SeekFrom::Start(at.into())).unwrap();
        file.write_all(body).unwrap();
        Self(Shot {
            id: 0,
            name: String::new(),
            raw: Some(path),
            jpg: None,
            has_raw: true,
            has_jpg: false,
            kind: SrcKind::Jpeg,
            sniffed: None,
            cloud_placeholder: false,
        })
    }
    fn path(&self) -> &Path {
        self.0.raw.as_deref().unwrap()
    }
    fn picture(&self) -> Vec<u8> {
        indexed_camera_preview_bytes(&self.0).unwrap()
    }
}
impl Drop for Generated {
    fn drop(&mut self) {
        std::fs::remove_file(self.path()).unwrap();
    }
}
fn jpeg(w: u32, h: u32) -> Vec<u8> {
    encode_jpeg_rgb(&[16, 64, 160].repeat((w * h) as usize), w, h, 90).unwrap()
}

fn table(at: u32, images: &[(u32, u32, Vec<u8>)]) -> Vec<u8> {
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    let end = 8 + 42 + 66 * images.len() as u32;
    let mut dir = |entries: &[(u16, u32)], next: u32| {
        b.extend((entries.len() as u16).to_le_bytes());
        for &(tag, value) in entries {
            b.extend(tag.to_le_bytes());
            b.extend(4u16.to_le_bytes());
            b.extend(1u32.to_le_bytes());
            b.extend(value.to_le_bytes());
        }
        b.extend(next.to_le_bytes());
    };
    dir(&[(259, 1), (273, end), (279, at - end)], 50);
    // Visit in reverse physical order. A tie follows the bytes, not directory order.
    for (i, (w, h, jpg)) in images.iter().enumerate().rev() {
        let offset = at + images[..i].iter().map(|p| p.2.len() as u32).sum::<u32>();
        dir(
            &[(254, 1), (256, *w), (257, *h), (513, offset), (514, jpg.len() as u32)],
            if i == 0 { 0 } else { end - 66 * i as u32 },
        );
    }
    b
}
fn tiff(at: u32, sizes: &[(u32, u32)], winner: usize) {
    let images: Vec<_> = sizes.iter().map(|&(w, h)| (w, h, jpeg(w, h))).collect();
    let mut data = table(at, &images);
    let end = data.len() as u64;
    data.resize(data.len() + 512, 0x5b);
    let payload: Vec<_> = images.iter().flat_map(|p| p.2.iter().copied()).collect();
    let raw = Generated::new("nef", &data, at, &payload);
    let start = u64::from(at) + images[..winner].iter().map(|p| p.2.len() as u64).sum::<u64>();
    let expected = &images[winner].2;
    if at != FAR {
        data.resize(at as usize, 0x5b);
        data.extend(payload);
        assert_eq!(largest_embedded_jpeg(&data), Some(start as usize));
    }
    reads();
    let input = admission::Input::open(&raw.0).unwrap();
    // Reporting only a cached search winner would miss an indexed JPEG.
    let bytes = admission::run(raw.path(), input, Arc::default(), || {
        let picture = raw.picture();
        assert_eq!(admission::camera_dimensions(), Some(sizes[winner]));
        picture
    });
    assert!(admission::camera_dimensions().is_none());
    assert_eq!(bytes, *expected);
    only(end, start, expected.len());
}
fn only(table_end: u64, start: u64, size: usize) {
    let io = reads();
    assert!(
        io.iter().all(|r| r.end <= table_end || r.start >= start && r.end <= start + size as u64),
        "unexpected reads {:?}",
        &io[..io.len().min(12)]
    );
    assert_eq!(io.iter().filter(|r| r.start >= start).map(|r| r.end - r.start).sum::<u64>(), size as u64);
    assert!(io.iter().map(|r| r.end - r.start).sum::<u64>() <= table_end + size as u64);
}
#[test]
fn round276_tiff_sensor() {
    tiff(32768, &[(80, 48)], 0);
}
#[test]
fn round276_far_tiff() {
    tiff(FAR, &[(80, 48)], 0);
}
#[test]
fn round276_different_crops() {
    tiff(32768, &[(72, 24), (48, 64)], 1);
}
#[test]
fn round276_physical_tie() {
    tiff(32768, &[(72, 24), (24, 72)], 0);
}

#[test]
fn round276_far_cr3() {
    let jpg = jpeg(72, 40);
    let mut h = b"\0\0\0\x0cftypcrx ".to_vec();
    h.extend((FAR - 12).to_be_bytes());
    h.extend(b"free");
    let mut tail = (56 + jpg.len() as u32).to_be_bytes().to_vec();
    tail.extend(b"uuid");
    tail.extend([0xea, 0xf4, 0x2b, 0x5e, 0x1c, 0x98, 0x4b, 0x88, 0xb9, 0xfb, 0xb7, 0xdc, 0x40, 0x6e, 0x4d, 0x16]);
    tail.extend(1u64.to_be_bytes());
    tail.extend((24 + jpg.len() as u32).to_be_bytes());
    tail.extend(b"PRVW");
    tail.extend([0, 0, 0, 0, 0, 0, 0, 72, 0, 40, 0, 0]);
    tail.extend((jpg.len() as u32).to_be_bytes());
    tail.extend(&jpg);
    let raw = Generated::new("cr3", &h, FAR, &tail);
    let mut f = std::fs::File::open(raw.path()).unwrap();
    let facts = head::read_head_facts(&mut f, u64::from(FAR) + tail.len() as u64);
    assert_eq!(facts.embedded[0].range.start, u64::from(FAR) + 56);
    reads();
    assert_eq!(raw.picture(), jpg);
    let io = reads();
    assert!(io.iter().all(|r| r.end <= 20 || r.start >= u64::from(FAR)));
    assert!(io.iter().map(|r| r.end - r.start).sum::<u64>() <= 20 + tail.len() as u64);
}
#[test]
fn round276_raf() {
    let jpg = jpeg(48, 32);
    let mut h = vec![0; 92];
    h[..15].copy_from_slice(b"FUJIFILMCCD-RAW");
    h[84..88].copy_from_slice(&4096u32.to_be_bytes());
    h[88..92].copy_from_slice(&(jpg.len() as u32).to_be_bytes());
    let raw = Generated::new("raf", &h, 4096, &jpg);
    reads();
    assert_eq!(raw.picture(), jpg);
    only(92, 4096, jpg.len());
}

#[test]
fn round276_search_far_once() {
    let jpg = jpeg(80, 48);
    let raw = Generated::new("x3f", b"opaque", FAR, &jpg);
    reads();
    let (got, peak) = alloc_probe::measure(|| admission::with_room(1024 * 1024, || raw.picture()));
    assert_eq!(got, jpg);
    // Includes this test's log of every 128 KiB read, the cache and JPEG header decoder.
    assert!(peak < 1024 * 1024, "{peak} bytes live");
    eprintln!("round276 opaque search peak including read log: {peak}");
    let io = reads();
    assert!(io.iter().all(|r| r.end - r.start <= jpeg_input::BLOCK as u64));
    assert!(io.iter().map(|r| r.end - r.start).sum::<u64>() >= u64::from(FAR));
    assert_eq!(raw.picture(), jpg);
    only(0, FAR.into(), jpg.len());
    let probe = admission::Input::open(&raw.0).unwrap().unwrap();
    assert_ne!(
        admission::Target::picture(256, false).cost(&probe.head.facts, probe.len_bytes()),
        admission::Cost::UNKNOWN
    );
    assert!(reads().is_empty());
}
#[test]
fn round276_changed_size_and_time() {
    let jpg = jpeg(80, 48);
    let raw = Generated::new("x3f", b"opaque", 32768, &jpg);
    let mut body = std::fs::read(raw.path()).unwrap();
    for i in 0..3 {
        if i > 0 {
            if i == 1 {
                body.resize(body.len() + 8192, 0);
            }
            body.rotate_right(512);
            std::fs::write(raw.path(), &body).unwrap();
            let f = std::fs::OpenOptions::new().write(true).open(raw.path()).unwrap();
            f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000 + i)).unwrap();
        }
        reads();
        assert_eq!(raw.picture(), jpg);
        assert!(reads().iter().any(|r| r.start == 0 && r.end > 4096));
        assert_eq!(raw.picture(), jpg);
        only(0, 32768 + i * 512, jpg.len());
    }
}
#[test]
fn round276_stop_during_search() {
    let raw = Generated::new("x3f", b"opaque", 4 << 20, &jpeg(80, 48));
    reads();
    INTERRUPT.set(true);
    let stop = Arc::default();
    let result = admission::run(raw.path(), None, stop, || indexed_camera_preview_bytes(&raw.0));
    assert!(result.is_err());
    assert!(reads().iter().all(|r| r.end <= jpeg_input::BLOCK as u64));
}

#[test]
fn round276_unlisted_competitor_keeps_the_search() {
    let small = jpeg(48, 32);
    let larger = jpeg(84, 64);
    let h = table(8192, &[(48, 32, small.clone())]);
    let mut body = small;
    body.extend(&larger);
    let raw = Generated::new("dng", &h, 8192, &body);
    assert_eq!(raw.picture(), larger);
}

pub(super) fn check_switch_off() {
    let jpg = jpeg(48, 32);
    let h = table(8192, &[(48, 32, jpg.clone())]);
    let raw = Generated::new("nef", &h, 8192, &jpg);
    reads();
    assert!(admission::Input::open(&raw.0).unwrap().is_none());
    assert_eq!(jpeg_bytes(&raw.0).unwrap(), jpg);
    assert_eq!(reads()[0], 0..8192 + jpg.len() as u64);
}

/// Approved real camera files only. Prints counts, never names, paths or EXIF text.
/// Falsifier: choose another stored JPEG than the whole-file search used before round 276,
/// or cut it at another end, through the table, Canon's index or the block search.
#[test]
fn approved_raw_files_keep_todays_camera_picture() {
    // The end walk as it was before round 276, kept here as the independent oracle.
    fn old_end(buf: &[u8], start: usize) -> Option<usize> {
        if buf.get(start..start.checked_add(2)?)? != [0xff, 0xd8] { return None; }
        let mut p = start + 2;
        let mut scan = false;
        loop {
            if scan {
                while *buf.get(p)? != 0xff { p += 1; }
            }
            if *buf.get(p)? != 0xff { return None; }
            while *buf.get(p)? == 0xff { p += 1; }
            let marker = *buf.get(p)?;
            p += 1;
            match marker {
                0xd9 => return Some(p),
                0x00 if scan => continue,
                0xd0..=0xd7 if scan => continue,
                0x01 => continue,
                0x00 | 0xd8 | 0xd0..=0xd7 => return None,
                _ => {
                    let size = u16::from_be_bytes([*buf.get(p)?, *buf.get(p + 1)?]) as usize;
                    if size < 2 { return None; }
                    p = p.checked_add(size)?;
                    if p > buf.len() { return None; }
                    scan = marker == 0xda || (marker == 0xdc && scan);
                }
            }
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    let (mut files, mut table, mut canon, mut searched, mut none) = (0, 0, 0, 0, 0);
    for root in [
        crate::fixture_paths::photos(),
        crate::fixture_paths::standard(),
        crate::fixture_paths::edge(),
        crate::fixture_paths::other_raw(),
    ] {
        for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
            let p = entry.path();
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
            if !RAW_EXTS.contains(&ext.as_str()) || !seen.insert(p.clone()) || !crate::fixture_paths::local_file(&p) {
                continue;
            }
            let buf = std::fs::read(&p).expect("approved file read");
            assert!((buf.len() as u64) <= raw_preview::LEGACY_END, "approved file {files} is larger than the old search read");
            let expected = largest_embedded_jpeg(&buf).map(|at| &buf[at..old_end(&buf, at).unwrap_or(buf.len())]);
            let shot = Shot {
                id: 0,
                name: String::new(),
                raw: Some(p.clone()),
                jpg: None,
                has_raw: true,
                has_jpg: false,
                kind: SrcKind::Jpeg,
                sniffed: None,
                cloud_placeholder: false,
            };
            raw_preview::forget(&p);
            cr3_view::ORDINARY_SCANS.set(0);
            let got = indexed_camera_preview_bytes(&shot).ok();
            assert!(got.as_deref() == expected, "approved file {files}: the indexed read chose another picture");
            let scans = cr3_view::ORDINARY_SCANS.get();
            // The remembered place gives the same bytes.
            assert!(indexed_camera_preview_bytes(&shot).ok().as_deref() == expected, "approved file {files}: the remembered read differs");
            // The developer row switched off: the block search alone.
            raw_preview::forget(&p);
            assert!(raw_preview::read(&p, false, false).ok().as_deref() == expected, "approved file {files}: the block search chose another picture");
            raw_preview::forget(&p);
            files += 1;
            match (expected.is_some(), scans > 0, ext == "cr3") {
                (false, ..) => none += 1,
                (_, true, _) => searched += 1,
                (_, false, true) => canon += 1,
                _ => table += 1,
            }
        }
    }
    reads();
    eprintln!(
        "round276 approved RAW files: {files}; by the table alone: {table}; by Canon's verified index: {canon}; by the block search: {searched}; no stored JPEG: {none}"
    );
}

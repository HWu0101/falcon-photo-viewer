use super::*;
use std::io::{self, Cursor};

const DATE: &str = "2023:04:05 06:07:08";

struct Counted {
    cursor: Cursor<Vec<u8>>,
    calls: usize,
    bytes: usize,
    limit: usize,
    fail: bool,
}
impl Counted {
    fn new(bytes: Vec<u8>) -> Self {
        Self {
            cursor: Cursor::new(bytes),
            calls: 0,
            bytes: 0,
            limit: usize::MAX,
            fail: false,
        }
    }
    fn facts(&mut self) -> HeadFacts {
        let len = self.cursor.get_ref().len() as u64;
        read_head_facts(self, len)
    }
}
impl Read for Counted {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.calls += 1;
        assert!(self.calls <= READ_CALL_CAP, "physical read budget");
        if self.fail {
            return Err(io::Error::other("injected read failure"));
        }
        let n = b.len().min(self.limit);
        let got = self.cursor.read(&mut b[..n])?;
        self.bytes += got;
        assert!(self.bytes <= READ_BYTE_CAP, "byte budget");
        Ok(got)
    }
}
impl Seek for Counted {
    fn seek(&mut self, p: SeekFrom) -> io::Result<u64> {
        if let SeekFrom::Start(pos) = p {
            assert!(pos <= self.cursor.get_ref().len() as u64, "seek past end");
        }
        self.cursor.seek(p)
    }
}

#[derive(Clone, Copy)]
struct Endian(bool);
impl Endian {
    fn u16(self, n: u16) -> [u8; 2] {
        if self.0 {
            n.to_le_bytes()
        } else {
            n.to_be_bytes()
        }
    }
    fn u32(self, n: u32) -> [u8; 4] {
        if self.0 {
            n.to_le_bytes()
        } else {
            n.to_be_bytes()
        }
    }
}
fn entry(o: Endian, tag: u16, ty: u16, count: u32, value: u32) -> Vec<u8> {
    let mut b = o.u16(tag).to_vec();
    b.extend(o.u16(ty));
    b.extend(o.u32(count));
    if ty == 3 && count == 1 {
        b.extend(o.u16(value as u16));
        b.extend([0, 0]);
    } else {
        b.extend(o.u32(value));
    }
    b
}
fn ifd(b: &mut [u8], o: Endian, at: usize, entries: Vec<Vec<u8>>, next: u32) {
    let n = entries.len();
    b[at..at + 2].copy_from_slice(&o.u16(n as u16));
    for (i, e) in entries.into_iter().enumerate() {
        b[at + 2 + i * 12..at + 14 + i * 12].copy_from_slice(&e);
    }
    b[at + 2 + n * 12..at + 6 + n * 12].copy_from_slice(&o.u32(next));
}
fn tiff(o: Endian, len: usize) -> Vec<u8> {
    let mut b = vec![0; len];
    b[..4].copy_from_slice(if o.0 { b"II*\0" } else { b"MM\0*" });
    b[4..8].copy_from_slice(&o.u32(8));
    b
}
fn image(w: u16, h: u16) -> Vec<u8> {
    let mut b = Vec::new();
    jpeg_encoder::Encoder::new(&mut b, 75)
        .encode(
            &vec![70; w as usize * h as usize * 3],
            w,
            h,
            jpeg_encoder::ColorType::Rgb,
        )
        .unwrap();
    b
}
fn segment(code: u8, bytes: &[u8]) -> Vec<u8> {
    assert!(bytes.len() <= 65533);
    let mut b = vec![0xff, code];
    b.extend(((bytes.len() + 2) as u16).to_be_bytes());
    b.extend(bytes);
    b
}

#[test]
fn finished_jpeg_fallback_reuses_the_open_prefix_and_missing_tail() {
    use crate::{browse_frame_rgba, frame_source_gamut, read_orientation, Lane, Shot, SrcKind};

    for needs_tail in [false, true] {
        let mut picture = vec![0xff, 0xd8];
        let endian = Endian(true);
        let mut metadata = tiff(endian, 64);
        ifd(&mut metadata, endian, 8,
            vec![entry(endian, 0x0112, 3, 1, 6), entry(endian, 0x8769, 4, 1, 40)], 0);
        ifd(&mut metadata, endian, 40, vec![entry(endian, 0xa001, 3, 1, 2)], 0);
        let mut exif = b"Exif\0\0".to_vec();
        exif.extend(metadata);
        picture.extend(segment(0xe1, &exif));
        if needs_tail {
            // Put the main image beyond the first physical read, using valid marker lengths.
            picture.extend(segment(0xfe, &vec![0u8; HEAD_CAP - 2 * 1024]));
            picture.extend(segment(0xfe, &vec![0u8; 3 * 1024]));
        }
        picture.extend_from_slice(&image(600, 400)[2..]);
        assert_eq!(picture.len() > HEAD_CAP, needs_tail);

        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("falcon-fallback-{}-{nonce}", std::process::id())).with_extension("jpeg");
        let parked = path.with_extension("data");
        std::fs::write(&path, &picture).unwrap();
        let shot = Shot { id: 0, name: String::new(), has_raw: false, has_jpg: true, raw: None,
            jpg: Some(path.clone()), kind: SrcKind::Jpeg, sniffed: None, cloud_placeholder: false };
        let old = browse_frame_rgba(&shot, 256, true, Lane::Thumb).unwrap();
        let old_gamut = frame_source_gamut(&shot, old.source);
        let old_orientation = read_orientation(&shot, false);
        let mut file = std::fs::File::open(&path).unwrap();
        let probe = finished_preview_head(&shot, &mut file).unwrap();
        assert!(probe.facts.embedded.is_empty());

        // Moving the test file makes any new by-path open fail while the old handle stays valid.
        std::fs::rename(&path, &parked).unwrap();
        let result = probe.original_jpeg_thumb(&shot, &mut file, 256, true);
        drop(file);
        std::fs::remove_file(parked).unwrap();

        let (frame, orientation) = result.unwrap().expect("confirmed ordinary JPEG");
        assert_eq!((frame.w, frame.h), (old.w, old.h));
        assert_eq!(frame.rgba, old.rgba);
        assert_eq!(frame.gamut, old_gamut);
        assert_eq!(frame.gamut, falcon_color::Gamut::AdobeRgb);
        assert_eq!(orientation, old_orientation);
        assert_eq!(orientation, Some(6));
    }
}

fn jpeg_exif(with_thumb: bool, thumb_at: usize) -> (Vec<u8>, usize) {
    let thumb = image(32, 20);
    let mut t = tiff(Endian(true), (thumb_at + thumb.len()).max(250));
    ifd(
        &mut t,
        Endian(true),
        8,
        vec![
            entry(Endian(true), 0x0112, 3, 1, 6),
            entry(Endian(true), 0x0131, 2, 7, 200),
            entry(Endian(true), 0x8769, 4, 1, 60),
        ],
        if with_thumb { 110 } else { 0 },
    );
    ifd(
        &mut t,
        Endian(true),
        60,
        vec![
            entry(Endian(true), 0x9003, 2, 20, 220),
            entry(Endian(true), 0xa002, 4, 1, 6000),
            entry(Endian(true), 0xa003, 4, 1, 4000),
        ],
        0,
    );
    ifd(
        &mut t,
        Endian(true),
        110,
        vec![
            entry(Endian(true), 0x0201, 4, 1, thumb_at as u32),
            entry(Endian(true), 0x0202, 4, 1, thumb.len() as u32),
        ],
        0,
    );
    t[200..207].copy_from_slice(b"Camera\0");
    t[220..239].copy_from_slice(DATE.as_bytes());
    t[thumb_at..thumb_at + thumb.len()].copy_from_slice(&thumb);
    let mut b = vec![0xff, 0xd8];
    let mut payload = b"Exif\0\0".to_vec();
    payload.extend(t);
    b.extend(segment(0xe1, &payload));
    b.extend([0xff, 0xd9]);
    (b, 12 + thumb_at)
}

/// Falsifier: use file-relative EXIF offsets, omit IFD1, or replace the shared date conversion.
#[test]
fn jpeg_facts_and_ifd1_are_from_the_same_segment() {
    for present in [false, true] {
        let (b, start) = jpeg_exif(present, 300);
        let mut r = Counted::new(b.clone());
        let f = r.facts();
        assert_eq!(f.date, DateState::Known(DATE.into()));
        assert_eq!(f.orientation, Some(6));
        assert_eq!(f.stored_dims, Some((6000, 4000)));
        assert_eq!(f.software.as_deref(), Some("Camera"));
        assert_eq!(f.embedded.len(), usize::from(present));
        if present {
            assert_eq!(f.embedded[0].range.start, start as u64);
            assert_eq!(f.embedded[0].dims, Some((32, 20)));
        }
        assert_eq!(r.calls, 1);
        let e = crate::date_exif_from(&mut Cursor::new(&b), b.len() as u64).unwrap();
        assert_eq!(
            e.get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)
                .and_then(crate::exif_string),
            Some(DATE.into())
        );
    }
    let (mut b, _) = jpeg_exif(true, 300);
    // The IFD1 offset is valid in the file after padding, but outside the EXIF segment.
    b[12 + 120..12 + 124].copy_from_slice(&70_000u32.to_le_bytes());
    b.resize(72_000, 0);
    assert!(Counted::new(b).facts().embedded.is_empty());
}

#[test]
fn shared_thumbnail_uses_physical_shape_parent_colour_and_container_modification() {
    use falcon_color::Gamut;
    let profile = falcon_color::icc_bytes_for_gamut(Gamut::DisplayP3).unwrap();
    let master = crate::encode_jpeg(&[12, 100, 210].repeat(120 * 80), 120, 80, 85, Some(&profile)).unwrap();
    let (mut file, _) = jpeg_exif(true, 300);
    file.truncate(file.len() - 2);
    file.extend_from_slice(&master[2..]);
    let facts = Counted::new(file).facts();
    assert_eq!(facts.stored_dims, Some((6000, 4000)));
    assert_eq!(facts.preview.main_dims, Some((120, 80)), "SOF is the actual image");
    assert_eq!(facts.preview.parent_gamut, Some(Gamut::DisplayP3));
    assert!(crate::roll_thumb::can_try_shared_preview(&facts));

    let (mut auxiliary, _) = mpf_file(3, false);
    // The MP TIFF begins at byte 10. Directory data begins at 40, with 16 bytes per image.
    let attr = 10 + 40 + 16;
    auxiliary[attr..attr+4].copy_from_slice(&0x020002u32.to_be_bytes());
    let facts = Counted::new(auxiliary).facts();
    assert_eq!(facts.preview.declined, 1, "alternate view rejected but unspecified range retained");

    for o in [Endian(true), Endian(false)] {
        let mut b = distant_tiff(o, false);
        let icc_at = 16_384;
        ifd(&mut b, o, 8, vec![entry(o, 0x0100, 4, 1, 6000), entry(o, 0x0101, 4, 1, 4000),
            entry(o, 34675, 7, profile.len() as u32, icc_at), entry(o, 0x0132, 2, 20, 300)], 100);
        let jpeg = image(28, 16);
        ifd(&mut b, o, 100, vec![entry(o, 0x00fe, 4, 1, 1), entry(o, 0x0201, 4, 1, 400),
            entry(o, 0x0202, 4, 1, jpeg.len() as u32), entry(o, 0x0132, 2, 20, 340)], 0);
        let stamp = |day| format!("{:04}:{:02}:{day:02} {:02}:{:02}:{:02}\0", 2000, 1, 3, 4, 5);
        b[300..320].copy_from_slice(stamp(2).as_bytes());
        b[340..360].copy_from_slice(stamp(1).as_bytes());
        b[icc_at as usize..icc_at as usize+profile.len()].copy_from_slice(&profile);
        let facts = Counted::new(b).facts();
        assert_eq!(facts.preview.parent_gamut, Some(Gamut::DisplayP3));
        assert_eq!(facts.preview.declined, 1, "reduced directory predates the main image");
        assert!(!crate::roll_thumb::can_try_shared_preview(&facts));
    }
}

/// Falsifier: parse only the first 64 KiB or re-read the thumb after loading its APP1 tail.
#[test]
fn jpeg_cut_segment_reads_exactly_its_missing_tail() {
    let (original, start) = jpeg_exif(true, 62_000);
    let pad = segment(0xe0, &vec![0; 4000]);
    let mut b = original[..2].to_vec();
    b.extend(&pad);
    b.extend(&original[2..]);
    let end = b.len() - 2;
    b.resize(200_000, 0);
    let mut r = Counted::new(b);
    let f = r.facts();
    assert_eq!(f.date, DateState::Known(DATE.into()));
    assert_eq!(f.embedded[0].range.start, (start + pad.len()) as u64);
    // One head, one APP1 suffix, one small header window for the end marker.
    assert!(r.calls <= 3);
    assert!(r.bytes <= end + HEAD_CAP);
}

fn mpf_file(n: usize, late: bool) -> (Vec<u8>, Vec<Range<u64>>) {
    let o = Endian(false);
    let mut b = vec![0xff, 0xd8];
    if late {
        b.extend(segment(0xe0, &vec![0; 65530]));
        b.extend(segment(0xe0, &[0; 100]));
    }
    let base = b.len() + 8;
    let mut t = tiff(o, 40 + n * 16);
    ifd(
        &mut t,
        o,
        8,
        vec![
            entry(o, 0xb001, 4, 1, n as u32),
            entry(o, 0xb002, 7, (n * 16) as u32, 40),
        ],
        0,
    );
    let index_end = b.len() + 8 + t.len();
    let mut next = 150_000usize.max(index_end + 10);
    let mut ranges = Vec::new();
    let images: Vec<_> = (1..n).map(|i| image((20 + i) as u16, 12)).collect();
    for (i, im) in images.iter().enumerate() {
        let at = 40 + (i + 1) * 16;
        t[at + 4..at + 8].copy_from_slice(&o.u32(im.len() as u32));
        t[at + 8..at + 12].copy_from_slice(&o.u32((next - base) as u32));
        ranges.push(next as u64..(next + im.len()) as u64);
        next += im.len();
    }
    let mut p = b"MPF\0".to_vec();
    p.extend(t);
    b.extend(segment(0xe2, &p));
    b.extend([0xff, 0xd9]);
    b.resize(next, 0);
    for (im, range) in images.iter().zip(&ranges) {
        b[range.start as usize..range.end as usize].copy_from_slice(im);
    }
    (b, ranges)
}

/// Falsifier: interpret MP offsets from SOI, take only the second image, or scan for APP2 bytes.
#[test]
fn mpf_two_three_images_and_late_index_use_file_ranges() {
    for n in [2, 3] {
        for late in [false, true] {
            let (b, ranges) = mpf_file(n, late);
            let mut r = Counted::new(b);
            let f = r.facts();
            assert_eq!(
                f.embedded
                    .iter()
                    .map(|p| p.range.clone())
                    .collect::<Vec<_>>(),
                ranges
            );
            assert_eq!(f.date, DateState::KnownAbsent);
            assert!(f.embedded.iter().all(|p| p.dims.is_some()));
            assert_eq!(r.calls, 1 + usize::from(late) + n - 1);
        }
    }
    let (mut b, _) = mpf_file(2, false);
    b[10 + 40 + 16 + 8..10 + 40 + 16 + 12].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(Counted::new(b).facts().embedded.is_empty());
    let f = Counted::new(image(25, 14)).facts();
    assert!(f.embedded.is_empty());
    assert_eq!(f.stored_dims, Some((25, 14)));
    assert_eq!(f.date, DateState::KnownAbsent);
}

/// Falsifier: require every marker's length bytes to fit the initial head, or ignore the index
/// on the other side of that boundary. Each row moves APP2 by one byte, not by a guessed block.
#[test]
fn jpeg_marker_lengths_can_straddle_the_head() {
    let (original, _) = mpf_file(2, false);
    for at in 65_533..=65_537 {
        let mut b = original[..2].to_vec();
        if at <= 65_535 {
            b.extend(segment(0xe0, &vec![0; at - 6]));
        } else {
            b.extend(segment(0xe0, &vec![0; at - 10]));
            b.extend(segment(0xe0, &[]));
        }
        assert_eq!(b.len(), at);
        b.extend(&original[2..]);
        let f = Counted::new(b).facts();
        assert_eq!(f.embedded.len(), 1);
        assert_eq!(f.embedded[0].range.start, (150_000 + at - 2) as u64);
    }
}

fn distant_tiff(o: Endian, sub: bool) -> Vec<u8> {
    let distant = 3 * 1024 * 1024;
    let preview = image(28, 16);
    let mut b = tiff(o, distant + 200);
    let mut entries = vec![
        entry(o, 0x0112, 3, 1, 8),
        entry(o, 0x8769, 4, 1, distant as u32),
        entry(o, 0x0100, 4, 1, 6000),
        entry(o, 0x0101, 4, 1, 4000),
    ];
    if sub {
        entries.push(entry(o, 0x014a, 4, 1, 100));
    }
    ifd(&mut b, o, 8, entries, if sub { 0 } else { 100 });
    ifd(
        &mut b,
        o,
        distant,
        vec![entry(o, 0x9003, 2, 20, (distant + 80) as u32)],
        0,
    );
    b[distant + 80..distant + 99].copy_from_slice(DATE.as_bytes());
    ifd(
        &mut b,
        o,
        100,
        vec![
            entry(o, 0x00fe, 4, 1, 1),
            entry(o, 0x0103, 3, 1, 7),
            entry(o, 0x0111, 4, 1, 400),
            entry(o, 0x0117, 4, 1, preview.len() as u32),
            entry(o, 0x0100, 4, 1, 28),
            entry(o, 0x0101, 4, 1, 16),
        ],
        0,
    );
    b[400..400 + preview.len()].copy_from_slice(&preview);
    b
}

/// Falsifier: restrict offsets to the head, swap byte order, skip SubIFDs or omit reduced strips.
#[test]
fn tiff_distant_date_and_previews_cost_four_reads_in_either_order() {
    for o in [Endian(true), Endian(false)] {
        for sub in [false, true] {
            let b = distant_tiff(o, sub);
            let mut r = Counted::new(b);
            let f = r.facts();
            assert_eq!(f.date, DateState::Known(DATE.into()));
            assert_eq!(f.orientation, Some(8));
            assert_eq!(f.stored_dims, Some((6000, 4000)));
            assert_eq!(f.embedded.len(), 1);
            assert_eq!(f.embedded[0].dims, Some((28, 16)));
            assert_eq!(f.embedded[0].range.start, 400);
            assert_eq!(r.calls, 4);
            assert_eq!(r.bytes, HEAD_CAP + 2 + 16 + 20);
        }
    }
}

/// Falsifier: recognise only magic 42, or conflate a readable empty date with failed I/O.
#[test]
fn tiff_raw_magics_and_empty_dates_keep_the_same_directory_rules() {
    for (magic, little) in [
        (*b"IIU\0", true),
        (*b"IIRO", true),
        (*b"IIRS", true),
        (*b"MMOR", false),
    ] {
        let mut b = distant_tiff(Endian(little), true);
        b[..4].copy_from_slice(&magic);
        let f = Counted::new(b.clone()).facts();
        assert_eq!(f.kind_by_bytes, Some(crate::SrcKind::Tiff));
        assert_eq!(f.date, DateState::Known(DATE.into()));
        assert_eq!(f.orientation, Some(8));
        b[3 * 1024 * 1024 + 80..3 * 1024 * 1024 + 100].fill(0);
        assert_eq!(Counted::new(b).facts().date, DateState::KnownAbsent);
    }
}

/// Falsifier: treat an unfinished walk as absent, follow a loop, accept a malformed BigTIFF header or multistrip JPEG range.
#[test]
fn tiff_absent_bad_offsets_cycles_and_preview_rules() {
    let o = Endian(true);
    let mut b = tiff(o, 100);
    ifd(&mut b, o, 8, vec![], 0);
    assert_eq!(Counted::new(b.clone()).facts().date, DateState::KnownAbsent);
    ifd(&mut b, o, 8, vec![], 8);
    let mut r = Counted::new(b.clone());
    assert_eq!(r.facts().date, DateState::Unread);
    assert_eq!(r.calls, 1);
    ifd(&mut b, o, 8, vec![entry(o, 0x8769, 4, 1, 200)], 0);
    assert_eq!(Counted::new(b.clone()).facts().date, DateState::Unread);
    b[2] = 43;
    assert_eq!(Counted::new(b).facts().date, DateState::Unread);
    let mut b = distant_tiff(o, true);
    // Reduced-image flag is required: not every JPEG strip is a preview.
    b[110..114].copy_from_slice(&0u32.to_le_bytes());
    assert!(Counted::new(b.clone()).facts().embedded.is_empty());
    b[110..114].copy_from_slice(&1u32.to_le_bytes());
    // Multiple strips are not a single independently decodable JPEG.
    b[100 + 2 + 2 * 12 + 4..100 + 2 + 2 * 12 + 8].copy_from_slice(&2u32.to_le_bytes());
    assert!(Counted::new(b).facts().embedded.is_empty());
}

/// Falsifier: omit the JPEG-interchange pair or EXIF pixel dimensions, or let Software/IFD counts
/// allocate with file size. These are directory facts; no raster decode is needed.
#[test]
fn tiff_interchange_dimensions_text_and_directory_caps() {
    let o = Endian(false);
    let preview = image(32, 20);
    let mut b = tiff(o, 1500);
    ifd(
        &mut b,
        o,
        8,
        vec![entry(o, 0x0131, 2, 7, 200), entry(o, 0x8769, 4, 1, 70)],
        110,
    );
    b[200..207].copy_from_slice(b"Camera\0");
    ifd(
        &mut b,
        o,
        70,
        vec![entry(o, 0xa002, 4, 1, 5000), entry(o, 0xa003, 4, 1, 3000)],
        0,
    );
    ifd(
        &mut b,
        o,
        110,
        vec![
            entry(o, 0x00fe, 4, 1, 1),
            entry(o, 0x0201, 4, 1, 300),
            entry(o, 0x0202, 4, 1, preview.len() as u32),
        ],
        0,
    );
    b[300..300 + preview.len()].copy_from_slice(&preview);
    let f = Counted::new(b.clone()).facts();
    assert_eq!(f.stored_dims, Some((5000, 3000)));
    assert_eq!(f.software.as_deref(), Some("Camera"));
    assert_eq!(f.embedded.len(), 1);
    assert_eq!(f.date, DateState::KnownAbsent);
    b[14..18].copy_from_slice(&o.u32(u32::MAX));
    let f = Counted::new(b).facts();
    assert!(f.software.is_none());
    assert_eq!(f.date, DateState::Unread);
    let mut b = tiff(o, 200_000);
    b[8..10].copy_from_slice(&o.u16(u16::MAX));
    let mut r = Counted::new(b);
    assert_eq!(r.facts().date, DateState::Unread);
    assert_eq!(r.calls, 1);
    // Thirty-three chained IFDs: bounded walk, even though every offset is in the head.
    let mut b = tiff(o, 1000);
    for i in 0..33 {
        ifd(
            &mut b,
            o,
            8 + i * 8,
            vec![],
            if i == 32 { 0 } else { (16 + i * 8) as u32 },
        );
    }
    assert_eq!(Counted::new(b).facts().date, DateState::Unread);
}

/// Falsifier: drop the physical-read budget or trust a length without checking available bytes.
#[test]
fn truncation_short_reads_and_failures_are_bounded() {
    let inputs = [
        jpeg_exif(true, 300).0,
        jpeg_exif(true, 62_000).0,
        mpf_file(3, true).0,
        distant_tiff(Endian(true), true),
        distant_tiff(Endian(false), false),
    ];
    for b in inputs {
        let mut cuts = vec![
            0,
            1,
            2,
            3,
            4,
            7,
            8,
            12,
            31,
            60,
            101,
            255,
            511,
            65535,
            65536,
            b.len().saturating_sub(1),
        ];
        cuts.extend((0..b.len()).step_by((b.len() / 40).max(1)));
        for cut in cuts.into_iter().filter(|&n| n <= b.len()) {
            let mut r = Counted::new(b[..cut].to_vec());
            let _ = r.facts();
            assert!(r.bytes <= READ_BYTE_CAP);
            assert!(r.calls <= READ_CALL_CAP);
        }
    }
    let mut r = Counted::new(jpeg_exif(true, 300).0);
    r.limit = 1;
    assert_eq!(r.facts().date, DateState::Unread);
    assert_eq!(r.calls, READ_CALL_CAP);
    let mut r = Counted::new(vec![0; 100]);
    r.fail = true;
    assert_eq!(r.facts().date, DateState::Unavailable);
}

/// Falsifier: return a range in the wrong coordinate system, or change a date/orientation.
/// Approved paths stay in fixture_paths; assertions and output contain counts only, never EXIF.
#[test]
fn approved_samples_match_existing_dates_orientation_and_preview_headers() {
    let roots = [
        crate::fixture_paths::photos(),
        crate::fixture_paths::standard(),
        crate::fixture_paths::edge(),
        crate::fixture_paths::other_raw(),
    ];
    let mut counts = [[0usize; 7]; 2]; // files, dated, turned, with preview, previews, sized, newly explicit upright
    let mut sizes = std::collections::BTreeMap::<(usize, u32, u32), usize>::new();
    let mut visited = std::collections::BTreeSet::new();
    for root in roots {
        let entries = std::fs::read_dir(root)
            .map(|r| r.flatten().collect::<Vec<_>>())
            .unwrap_or_default();
        for entry in entries {
            let p = entry.path();
            if !visited.insert(p.clone()) || !crate::fixture_paths::local_file(&p) {
                continue;
            }
            let mut file = std::fs::File::open(&p).expect("approved sample open");
            let len = file.metadata().expect("approved sample length").len();
            // Classify only the head. Other formats are outside this first delivery.
            let mut head = [0; 32];
            let n = file.read(&mut head).expect("approved sample head");
            let slot = match crate::sniff_kind(&head[..n]) {
                Some(crate::SrcKind::Jpeg) => 0,
                Some(crate::SrcKind::Tiff) => 1,
                _ => continue,
            };
            let f = read_head_facts(&mut file, len);
            counts[slot][0] += 1;
            let raw = p
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| crate::RAW_EXTS.contains(&s.to_ascii_lowercase().as_str()));
            let shot = crate::Shot {
                id: 0,
                name: String::new(),
                has_jpg: !raw,
                has_raw: raw,
                jpg: (!raw).then(|| p.clone()),
                raw: raw.then(|| p.clone()),
                kind: f.kind_by_bytes.unwrap(),
                cloud_placeholder: false,
                sniffed: None,
            };
            if let Some(want) = crate::read_date_taken_with(&shot, |_| false) {
                counts[slot][1] += 1;
                assert!(
                    f.date == DateState::Known(want),
                    "approved sample date mismatch"
                );
            }
            let turn = if raw {
                crate::raw_orientation(&p)
            } else {
                crate::exif_orientation(&p)
            };
            // No orientation means upright in today's viewer. The directory walk can find an
            // explicit 1 in a TIFF the old capped container reader cannot parse at all.
            assert!(
                f.orientation.unwrap_or(1) == turn.unwrap_or(1),
                "approved sample rotation mismatch"
            );
            counts[slot][6] += usize::from(f.orientation == Some(1) && turn.is_none());
            counts[slot][2] += usize::from(turn.is_some());
            counts[slot][3] += usize::from(!f.embedded.is_empty());
            for preview in &f.embedded {
                counts[slot][4] += 1;
                assert!(preview.range.end <= len);
                file.seek(SeekFrom::Start(preview.range.start))
                    .expect("preview seek");
                let mut marker = [0; 2];
                file.read_exact(&mut marker).expect("preview marker");
                assert!(marker == [0xff, 0xd8], "approved preview marker mismatch");
                file.seek(SeekFrom::Start(preview.range.start)).unwrap();
                let mut decoder = jpeg_decoder::Decoder::new(
                    (&mut file).take(preview.range.end - preview.range.start),
                );
                assert!(
                    decoder.read_info().is_ok(),
                    "approved preview header must parse independently"
                );
                if let Some(dims) = preview.dims {
                    let info = decoder.info().unwrap();
                    assert!(
                        dims == (u32::from(info.width), u32::from(info.height)),
                        "approved preview size mismatch"
                    );
                    counts[slot][5] += 1;
                    *sizes.entry((slot, dims.0, dims.1)).or_default() += 1;
                }
            }
        }
    }
    for (kind, c) in ["JPEG", "TIFF-family"].iter().zip(counts) {
        eprintln!("{kind}: files {}, dated {}, orientation {}, with previews {}, previews {}, sized {}, newly explicit upright {}", c[0],c[1],c[2],c[3],c[4],c[5],c[6]);
    }
    for ((kind, w, h), n) in sizes {
        eprintln!("preview sizes: kind {kind}, {w} x {h}: {n}");
    }
    crate::fixture_paths::require_available(
        counts[0][0] > 0 && counts[1][0] > 0,
        "approved JPEG/TIFF samples",
    );
}

/// Falsifier: take only IFD0 dimensions, ignoring the full-resolution SubIFD.
#[test]
fn b3_tiff_raw_main_dimensions_outlive_reduced_ifd0() {
    for o in [Endian(true), Endian(false)] {
        for exif_dims in [false, true] {
            let mut b = tiff(o, 1024);
            ifd(&mut b, o, 8, vec![
                entry(o, 0x00fe, 4, 1, 1),
                entry(o, 0x0100, 4, 1, 160),
                entry(o, 0x0101, 4, 1, 120),
                entry(o, 0x014a, 4, 1, 128),
                entry(o, 0x8769, 4, 1, 256),
            ], 0);
            ifd(&mut b, o, 128, vec![
                entry(o, 0x00fe, 4, 1, 0),
                entry(o, 0x0100, 4, 1, 6048),
                entry(o, 0x0101, 4, 1, 4032),
            ], 384);
            ifd(&mut b, o, 256, if exif_dims { vec![
                entry(o, 0xa002, 4, 1, 6000),
                entry(o, 0xa003, 4, 1, 4000),
            ] } else { vec![] }, 0);
            // A later reduced preview cannot replace either authoritative main size.
            ifd(&mut b, o, 384, vec![
                entry(o, 0x00fe, 4, 1, 1),
                entry(o, 0x0100, 4, 1, 320),
                entry(o, 0x0101, 4, 1, 240),
            ], 0);
            let mut reader = Counted::new(b);
            assert_eq!(reader.facts().stored_dims,
                Some(if exif_dims { (6000, 4000) } else { (6048, 4032) }));
            assert_eq!(reader.calls, 1, "all generated directories lie in the bounded head");
        }
    }
}

fn check_parent_colour_refusal(bytes: Vec<u8>, size: usize, extension: &str) {
    use crate::jpeg_allocation_probe::METADATA_SIZE;
    let shot = crate::jpeg_stream_tests::generated(extension);
    let path = shot.jpg.as_deref().unwrap();
    std::fs::write(path, &bytes).unwrap();
    let mut file = std::fs::File::open(path).unwrap();
    let read = |file: &mut std::fs::File| read_open_file_facts(path, FileRole::Finished, file);
    METADATA_SIZE.set(Some(size));
    let facts = read(&mut file);
    assert_eq!(METADATA_SIZE.take(), None);
    assert_eq!(facts.date, DateState::Known(DATE.into()));
    assert!(crate::roll_thumb::can_try_shared_preview(&facts));
    let preview = crate::roll_thumb::try_shared_preview(&mut file, &facts, 16, None);
    assert!(preview.is_err_and(|e| crate::is_oom(&e)));
    assert!(facts.preview.colour_unread);
    METADATA_SIZE.set(Some(size));
    assert!(try_finished_preview_head(&shot, &mut file).is_err_and(|e| crate::is_oom(&e)));
    assert_eq!(METADATA_SIZE.take(), None);
    let good = read(&mut file);
    let frame = crate::roll_thumb::try_shared_preview(&mut file, &good, 16, None).unwrap().unwrap();
    assert_eq!(frame.gamut, falcon_color::Gamut::DisplayP3);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn jpeg_parent_colour_refusal_preserves_date() {
    let profile = falcon_color::icc_bytes_for_gamut(falcon_color::Gamut::DisplayP3).unwrap();
    let master = crate::encode_jpeg(&[12, 100, 210].repeat(128 * 80), 128, 80, 85, Some(&profile)).unwrap();
    let (mut file, _) = jpeg_exif(true, 300);
    file.truncate(file.len() - 2);
    file.extend_from_slice(&master[2..]);
    check_parent_colour_refusal(file, profile.len(), "parent-jpeg");
}

#[test]
fn tiff_parent_colour_refusal_preserves_date() {
    let profile = falcon_color::icc_bytes_for_gamut(falcon_color::Gamut::DisplayP3).unwrap();
    let o = Endian(true);
    let mut file = distant_tiff(o, false);
    ifd(&mut file, o, 8, vec![
        entry(o, 0x0100, 4, 1, 280), entry(o, 0x0101, 4, 1, 160),
        entry(o, 0x8769, 4, 1, 3 * 1024 * 1024), entry(o, 34675, 7, profile.len() as u32, 16384),
    ], 100);
    file[16384..16384+profile.len()].copy_from_slice(&profile);
    let size = crate::icc_description(&profile).unwrap().len();
    check_parent_colour_refusal(file, size, "parent-tiff");
}

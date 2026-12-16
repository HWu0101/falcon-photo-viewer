use super::*;
use std::io::{self, Cursor};

pub(super) const DATE: &str = "2023:04:05 06:07:08";
const CANON: [u8; 16] = [
    0x85, 0xc0, 0xb6, 0x87, 0x82, 0x0f, 0x11, 0xe0, 0x81, 0x11, 0xf4, 0xce, 0x46, 0x2b, 0x6a, 0x48,
];
const PREVIEW: [u8; 16] = [
    0xea, 0xf4, 0x2b, 0x5e, 0x1c, 0x98, 0x4b, 0x88, 0xb9, 0xfb, 0xb7, 0xdc, 0x40, 0x6e, 0x4d, 0x16,
];

struct Counted<R> {
    inner: R,
    calls: usize,
    bytes: usize,
    short: usize,
    short_from: usize,
    fail_at: usize,
}
impl<R> Counted<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            calls: 0,
            bytes: 0,
            short: usize::MAX,
            short_from: 0,
            fail_at: usize::MAX,
        }
    }
}
impl<R: Read> Read for Counted<R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.calls += 1;
        assert!(self.calls <= READ_CALL_CAP, "RAW physical read cap");
        if self.calls >= self.fail_at {
            return Err(io::Error::other("injected"));
        }
        let n = if self.calls >= self.short_from {
            self.short.min(b.len())
        } else {
            b.len()
        };
        let got = self.inner.read(&mut b[..n])?;
        self.bytes += got;
        assert!(self.bytes <= READ_BYTE_CAP, "RAW byte cap");
        Ok(got)
    }
}
impl<R: Seek> Seek for Counted<R> {
    fn seek(&mut self, p: SeekFrom) -> io::Result<u64> {
        self.inner.seek(p)
    }
}
fn read(b: &[u8]) -> (HeadFacts, usize, usize) {
    let mut r = Counted::new(Cursor::new(b));
    let f = read_head_facts(&mut r, b.len() as u64);
    (f, r.calls, r.bytes)
}
fn image(w: u16, h: u16) -> Vec<u8> {
    let mut b = Vec::new();
    jpeg_encoder::Encoder::new(&mut b, 80)
        .encode(
            &vec![96; w as usize * h as usize * 3],
            w,
            h,
            jpeg_encoder::ColorType::Rgb,
        )
        .unwrap();
    b
}
fn le_entry(b: &mut Vec<u8>, tag: u16, ty: u16, n: u32, val: u32) {
    b.extend(tag.to_le_bytes());
    b.extend(ty.to_le_bytes());
    b.extend(n.to_le_bytes());
    b.extend(val.to_le_bytes());
}
fn cmt(date: bool, present: bool) -> Vec<u8> {
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    let n: u16 = if date {
        if present {
            3
        } else {
            0
        }
    } else {
        3
    };
    b.extend(n.to_le_bytes());
    if date && present {
        le_entry(&mut b, 0x9003, 2, 20, 50);
        le_entry(&mut b, 0xa002, 4, 1, 6000);
        le_entry(&mut b, 0xa003, 4, 1, 4000);
    } else if !date {
        le_entry(&mut b, 0x0112, 3, 1, 6);
        le_entry(&mut b, 0x0100, 4, 1, 6000);
        le_entry(&mut b, 0x0101, 4, 1, 4000);
    }
    b.extend(0u32.to_le_bytes());
    if date && present {
        b.resize(50, 0);
        b.extend(DATE.as_bytes());
        b.push(0);
    }
    b
}
fn atom(kind: &[u8; 4], payload: &[u8], wide: bool) -> Vec<u8> {
    let mut b = if wide {
        1u32
    } else {
        (payload.len() + 8) as u32
    }
    .to_be_bytes()
    .to_vec();
    b.extend(kind);
    if wide {
        b.extend((payload.len() as u64 + 16).to_be_bytes());
    }
    b.extend(payload);
    b
}
fn picture(preview: bool) -> Vec<u8> {
    let jpeg = image(if preview { 64 } else { 32 }, if preview { 40 } else { 20 });
    let mut p = vec![0; 16];
    let (d, l) = if preview { (6, 12) } else { (4, 8) };
    p[d..d + 2].copy_from_slice(&(if preview { 64u16 } else { 32 }).to_be_bytes());
    p[d + 2..d + 4].copy_from_slice(&(if preview { 40u16 } else { 20 }).to_be_bytes());
    p[l..l + 4].copy_from_slice(&(jpeg.len() as u32).to_be_bytes());
    p.extend(jpeg);
    atom(if preview { b"PRVW" } else { b"THMB" }, &p, false)
}
pub(super) fn canon_file(late_date: bool, wide: bool, dated: bool) -> Vec<u8> {
    let mut metadata = CANON.to_vec();
    metadata.extend(atom(b"CMT1", &cmt(false, true), wide));
    if late_date {
        metadata.extend(atom(b"free", &vec![0; HEAD_CAP + 100], false));
    }
    metadata.extend(atom(b"CMT2", &cmt(true, dated), wide));
    metadata.extend(picture(false));
    let mut movie = atom(b"uuid", &metadata, wide);
    movie.extend(atom(b"free", &vec![0; HEAD_CAP * 2], false));
    let mut b = atom(b"ftyp", b"crx \0\0\0\0crx ", wide);
    b.extend(atom(b"moov", &movie, wide));
    let mut preview = PREVIEW.to_vec();
    preview.extend([0, 0, 0, 0, 0, 0, 0, 1]);
    preview.extend(picture(true));
    b.extend(atom(b"uuid", &preview, wide));
    b.extend(atom(b"mdat", &[0; 16], false));
    b
}
pub(super) fn raf_file(at: usize) -> (Vec<u8>, usize) {
    // IFD0 -> Exif date; IFD1 -> tiny JPEG, at TIFF offset 128. Main SOF follows the APP1.
    let thumb = image(32, 20);
    let mut t = b"II*\0\x08\0\0\0".to_vec();
    t.extend(2u16.to_le_bytes());
    le_entry(&mut t, 0x0112, 3, 1, 6);
    le_entry(&mut t, 0x8769, 4, 1, 38);
    t.extend(56u32.to_le_bytes());
    t.extend(1u16.to_le_bytes());
    le_entry(&mut t, 0x9003, 2, 20, 100);
    t.extend(0u32.to_le_bytes());
    t.extend(2u16.to_le_bytes());
    le_entry(&mut t, 0x0201, 4, 1, 128);
    le_entry(&mut t, 0x0202, 4, 1, thumb.len() as u32);
    t.extend(0u32.to_le_bytes());
    t.resize(100, 0);
    t.extend(DATE.as_bytes());
    t.push(0);
    t.resize(128, 0);
    t.extend(thumb);
    let mut jpg = vec![0xff, 0xd8, 0xff, 0xe1];
    jpg.extend(((t.len() + 8) as u16).to_be_bytes());
    jpg.extend(b"Exif\0\0");
    jpg.extend(t);
    jpg.extend(&image(64, 40)[2..]);
    let mut b = vec![0; at];
    b[..15].copy_from_slice(b"FUJIFILMCCD-RAW");
    b[84..88].copy_from_slice(&(at as u32).to_be_bytes());
    b[88..92].copy_from_slice(&(jpg.len() as u32).to_be_bytes());
    b.extend(jpg);
    (b, at + 12 + 128)
}

fn raf_late_exif() -> (Vec<u8>, usize) {
    let at = HEAD_CAP * 2;
    let (mut b, thumb) = raf_file(at);
    let mut padding = vec![0xff, 0xe0, 0xff, 0xf2]; // 65522 payload+length bytes
    padding.resize(65524, 0);
    b.splice(at + 2..at + 2, padding);
    let len = (b.len() - at) as u32;
    b[88..92].copy_from_slice(&len.to_be_bytes());
    (b, thumb + 65524)
}

/// Falsifier: require moov/uuid to fit the head, skip the next top-level UUID, or fail to retag
/// CMT2's IFD0 date. Includes a distant CMT2 and ordinary/64-bit box headers (including ftyp).
#[test]
fn cr3_walks_large_parents_and_locates_both_pictures() {
    for wide in [false, true] {
        for late in [false, true] {
            let b = canon_file(late, wide, true);
            let (f, calls, bytes) = read(&b);
            assert_eq!(f.raw_kind_by_bytes, Some(RawKind::Cr3));
            assert_eq!(f.date, DateState::Known(DATE.into()));
            assert_eq!(f.orientation, Some(6));
            assert_eq!(f.stored_dims, Some((6000, 4000)));
            assert_eq!(f.embedded.len(), 2);
            for (p, kind, d) in [
                (0, EmbeddedKind::Cr3Thumbnail, (32, 20)),
                (1, EmbeddedKind::Cr3Preview, (64, 40)),
            ] {
                assert_eq!(f.embedded[p].what, kind);
                assert_eq!(f.embedded[p].dims, Some(d));
                assert_eq!(&b[f.embedded[p].range.start as usize..][..2], &[0xff, 0xd8]);
            }
            assert!(
                calls <= if late { 18 } else { 10 },
                "small positioned reads, not a moov read"
            );
            assert!(bytes < HEAD_CAP + 4096, "no read of the skipped gap");
        }
    }
}

/// Falsifier: reject a parent that ends past the physical file, or discard facts already found
/// when a later leaf is truncated. Complete CMT2 without a date is absent; missing CMT2 is unread.
#[test]
fn cr3_truncated_parents_keep_complete_metadata_and_absence_is_proven() {
    let b = canon_file(false, false, true);
    let f = read(&b[..HEAD_CAP]).0;
    assert_eq!(f.date, DateState::Known(DATE.into()));
    assert_eq!(f.orientation, Some(6));
    assert_eq!(f.embedded.len(), 1);
    assert_eq!(
        read(&canon_file(false, false, false)).0.date,
        DateState::KnownAbsent
    );
    let absent = atom(b"ftyp", b"crx \0\0\0\0", false);
    assert_eq!(read(&absent).0.date, DateState::Unread);
    let mut bad = canon_file(false, false, true);
    let cmt = bad.windows(4).position(|w| w == b"CMT2").unwrap();
    bad[cmt - 4..cmt].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(read(&bad).0.date, DateState::Unread);
}

/// Falsifier: treat zero size as no progress, wrap a huge/undersized size, or drop the box-work
/// cap (tiny in-head boxes would otherwise bypass the physical I/O cap).
#[test]
fn cr3_zero_size_invalid_lengths_and_box_work_are_bounded() {
    let mut b = canon_file(false, false, true);
    let moov = b.windows(4).position(|w| w == b"moov").unwrap();
    b[moov - 4..moov].copy_from_slice(&0u32.to_be_bytes());
    assert_eq!(read(&b).0.date, DateState::Known(DATE.into()));
    for n in [2, 4, 7, u32::MAX] {
        let mut b = atom(b"ftyp", b"crx \0\0\0\0", false);
        b.extend(n.to_be_bytes());
        b.extend(b"moov");
        assert_eq!(read(&b).0.date, DateState::Unread);
    }
    let mut b = atom(b"ftyp", b"crx \0\0\0\0", false);
    b.extend(1u32.to_be_bytes());
    b.extend(b"moov");
    b.extend(u64::MAX.to_be_bytes());
    assert_eq!(read(&b).0.date, DateState::Unread);
    let mut b = atom(b"ftyp", b"crx \0\0\0\0", false);
    for _ in 0..300 {
        b.extend(atom(b"free", &[], false));
    }
    let (f, calls, _) = read(&b);
    assert_eq!(f.date, DateState::Unread);
    assert_eq!(calls, 1);
}

/// Falsifier: scan for JPEG instead of following 84/88, forget to translate nested IFD1 offsets,
/// reset the budgets in the child, or let the child read past its declared substream length.
#[test]
fn raf_jump_and_nested_thumbnail_use_original_file_offsets() {
    for at in [128, HEAD_CAP - 50, HEAD_CAP * 3] {
        let (b, thumb) = raf_file(at);
        let (f, calls, bytes) = read(&b);
        assert_eq!(f.raw_kind_by_bytes, Some(RawKind::Raf));
        assert_eq!(f.date, DateState::Known(DATE.into()));
        assert_eq!(f.orientation, Some(6));
        assert_eq!(f.stored_dims, Some((64, 40)));
        assert_eq!(f.embedded.len(), 2);
        assert_eq!(f.embedded[0].what, EmbeddedKind::RafPreview);
        assert_eq!(f.embedded[0].range, at as u64..b.len() as u64);
        assert_eq!(f.embedded[0].dims, Some((64, 40)));
        assert_eq!(f.embedded[1].range.start, thumb as u64);
        assert_eq!(f.embedded[1].dims, Some((32, 20)));
        assert!(calls <= 2);
        assert!(bytes <= HEAD_CAP + 2048);
        for (off, len) in [
            (u32::MAX, 10),
            (at as u32, u32::MAX),
            (50, 100),
            (at as u32, 4),
        ] {
            let mut bad = b.clone();
            bad[84..88].copy_from_slice(&off.to_be_bytes());
            bad[88..92].copy_from_slice(&len.to_be_bytes());
            assert_eq!(read(&bad).0.date, DateState::Unread);
        }
    }
}

/// Falsifier: keep absolute seeks unshifted, reset child I/O counters, or copy only the first
/// JPEG window. This RAF needs additional reads inside the embedded JPEG, after its own head.
#[test]
fn raf_jpeg_continuation_keeps_origin_and_budget() {
    let (b, thumb) = raf_late_exif();
    let (f, calls, bytes) = read(&b);
    assert_eq!(f.date, DateState::Known(DATE.into()));
    assert_eq!(f.embedded[1].range.start, thumb as u64);
    assert_eq!(f.stored_dims, Some((64, 40)));
    assert!(calls <= 4);
    assert!(bytes < HEAD_CAP * 2 + 4096);
    let mut r = Counted::new(Cursor::new(&b));
    r.short = 1;
    r.short_from = 3;
    let f = read_head_facts(&mut r, b.len() as u64);
    assert_eq!(f.date, DateState::Unread);
    assert_eq!(r.calls, READ_CALL_CAP);
    let mut r = Counted::new(Cursor::new(&b));
    r.fail_at = 3;
    assert_eq!(
        read_head_facts(&mut r, b.len() as u64).date,
        DateState::Unavailable
    );
    let mut b = raf_file(128).0;
    b.truncate(128);
    b.extend(image(64, 40));
    let len = (b.len() - 128) as u32;
    b[88..92].copy_from_slice(&len.to_be_bytes());
    assert_eq!(read(&b).0.date, DateState::KnownAbsent);
    b[128] = 0;
    assert_eq!(read(&b).0.date, DateState::Unread);
}

/// Falsifier: remove bounds, trust declared sizes, or give RAF's child fresh budgets. Every
/// generated construction is shortened across headers and payloads; short reads and errors too.
#[test]
fn raw_truncations_short_reads_and_failures_keep_the_shared_limits() {
    let mut samples = vec![
        raf_late_exif().0,
        raf_file(128).0,
        raf_file(HEAD_CAP - 50).0,
        raf_file(HEAD_CAP * 3).0,
    ];
    for wide in [false, true] {
        for late in [false, true] {
            for dated in [false, true] {
                samples.push(canon_file(late, wide, dated));
            }
        }
    }
    for b in samples {
        let cuts = (0..128)
            .chain((128..b.len()).step_by((b.len() / 80).max(1)))
            .chain([b.len() - 1, b.len()]);
        for cut in cuts {
            let _ = read(&b[..cut]);
        }
        let mut r = Counted::new(Cursor::new(&b));
        r.short = 1;
        assert_eq!(
            read_head_facts(&mut r, b.len() as u64).date,
            DateState::Unread
        );
        assert_eq!(r.calls, READ_CALL_CAP);
        let mut r = Counted::new(Cursor::new(&b));
        r.fail_at = 1;
        assert_eq!(
            read_head_facts(&mut r, b.len() as u64).date,
            DateState::Unavailable
        );
        let mut r = Counted::new(Cursor::new(&b));
        r.fail_at = 2;
        let f = read_head_facts(&mut r, b.len() as u64);
        if r.calls >= 2 {
            assert!(matches!(
                f.date,
                DateState::Known(_) | DateState::Unavailable
            ));
        }
    }
}

/// Falsifier: alter a date/effective turn, mis-base any picture range or return false dimensions.
/// Approved fixtures only; output contains counts/sizes, never names, paths or EXIF text.
#[test]
fn approved_raw_samples_match_existing_readers_and_picture_headers() {
    let mut seen = std::collections::BTreeSet::new();
    let mut counts = [[0usize; 6]; 2];
    let mut sizes = std::collections::BTreeMap::new();
    let mut moov_ends = std::collections::BTreeMap::new();
    let mut costs = [(usize::MAX, 0, usize::MAX, 0); 2];
    for root in [
        crate::fixture_paths::photos(),
        crate::fixture_paths::standard(),
        crate::fixture_paths::edge(),
        crate::fixture_paths::other_raw(),
    ] {
        for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
            let p = entry.path();
            if !seen.insert(p.clone()) || !crate::fixture_paths::local_file(&p) {
                continue;
            }
            let mut file = std::fs::File::open(&p).expect("approved file open");
            let len = file.metadata().expect("approved file length").len();
            let mut prefix = [0; 32];
            let n = file.read(&mut prefix).expect("approved prefix");
            let k = if cr3::recognises(&prefix[..n]) {
                0
            } else if prefix[..n].starts_with(b"FUJIFILMCCD-RAW") {
                1
            } else {
                continue;
            };
            let mut r = Counted::new(&mut file);
            let f = read_head_facts(&mut r, len);
            let c = &mut costs[k];
            c.0 = c.0.min(r.calls);
            c.1 = c.1.max(r.calls);
            c.2 = c.2.min(r.bytes);
            c.3 = c.3.max(r.bytes);
            counts[k][0] += 1;
            assert_eq!(
                f.raw_kind_by_bytes,
                Some(if k == 0 { RawKind::Cr3 } else { RawKind::Raf })
            );
            let shot = crate::Shot {
                id: 0,
                name: String::new(),
                has_jpg: false,
                has_raw: true,
                jpg: None,
                raw: Some(p.clone()),
                kind: crate::SrcKind::Jpeg,
                cloud_placeholder: false,
                sniffed: None,
            };
            if let Some(want) = crate::read_date_taken_with(&shot, |_| false) {
                counts[k][1] += 1;
                assert!(
                    f.date == DateState::Known(want),
                    "approved RAW date mismatch"
                );
            }
            let turn = crate::raw_orientation(&p);
            counts[k][2] += usize::from(turn.is_some());
            assert!(
                f.orientation.unwrap_or(1) == turn.unwrap_or(1),
                "approved RAW effective turn mismatch"
            );
            counts[k][3] += usize::from(!f.embedded.is_empty());
            for pic in f.embedded {
                assert!(pic.range.end <= len);
                file.seek(SeekFrom::Start(pic.range.start)).unwrap();
                let mut marker = [0; 2];
                file.read_exact(&mut marker).unwrap();
                assert_eq!(marker, [0xff, 0xd8]);
                file.seek(SeekFrom::Start(pic.range.start)).unwrap();
                let mut dec =
                    jpeg_decoder::Decoder::new((&mut file).take(pic.range.end - pic.range.start));
                assert!(dec.read_info().is_ok(), "approved RAW embedded JPEG header");
                counts[k][4] += 1;
                if let Some(dims) = pic.dims {
                    let info = dec.info().unwrap();
                    assert!(
                        dims == (u32::from(info.width), u32::from(info.height)),
                        "approved RAW JPEG dimensions"
                    );
                    counts[k][5] += 1;
                    *sizes.entry((k, dims)).or_insert(0) += 1;
                }
            }
            if k == 0 {
                // Independent top-level header measurement, no file-content scan or whole mapping.
                let mut at = 0;
                for _ in 0..256 {
                    if len.saturating_sub(at) < 8 {
                        break;
                    }
                    file.seek(SeekFrom::Start(at)).unwrap();
                    let mut h = [0; 8];
                    file.read_exact(&mut h).unwrap();
                    let mut size = u64::from(u32::from_be_bytes(h[..4].try_into().unwrap()));
                    if size == 1 {
                        file.read_exact(&mut h[..8]).unwrap();
                        size = u64::from_be_bytes(h);
                        file.seek(SeekFrom::Start(at + 4)).unwrap();
                        file.read_exact(&mut h[4..]).unwrap();
                    }
                    if size == 0 {
                        size = len - at
                    }
                    if size < 8 || size > len - at {
                        break;
                    }
                    if &h[4..] == b"moov" {
                        *moov_ends.entry(at + size).or_insert(0) += 1;
                        break;
                    }
                    at += size;
                }
            }
        }
    }
    for k in 0..2 {
        let c = counts[k];
        let v = costs[k];
        eprintln!("{}: files {}, dated {}, orientation {}, with previews {}, JPEG ranges {}, sized {}; calls {}..{}, bytes {}..{}",if k==0 {"CR3"} else {"RAF"},c[0],c[1],c[2],c[3],c[4],c[5],v.0,v.1,v.2,v.3);
    }
    for ((k, (w, h)), n) in sizes {
        eprintln!("RAW kind {k} JPEG dimensions {w} x {h}: {n}");
    }
    if let (Some((&min, _)), Some((&max, _))) =
        (moov_ends.first_key_value(), moov_ends.last_key_value())
    {
        let total: usize = moov_ends.values().sum();
        let within: usize = moov_ends.range(..=HEAD_CAP as u64).map(|(_, n)| *n).sum();
        eprintln!("CR3 moov ends: {total} measured, bytes {min}..{max}, {within} within 64 KiB");
        assert_eq!(total, counts[0][0], "every approved CR3 moov measured");
    }
    crate::fixture_paths::require_available(
        counts[0][0] > 0 && counts[1][0] > 0,
        "approved CR3/RAF samples",
    );
}

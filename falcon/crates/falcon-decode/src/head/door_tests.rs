//! The door over every kind (`PLAN-B2` D5, step 8): the rows that hold its promises. Synthetic files
//! are built here; the approved samples only through `fixture_paths`, by count per kind, never by name.

use super::*;
use crate::date_read_tests::{heif, Heif, WANT};
use std::io::Cursor;

/// A reader that counts its read calls and the bytes they asked for.
struct Counting {
    inner: Cursor<Vec<u8>>,
    calls: usize,
    bytes: usize,
}

impl Counting {
    fn new(bytes: Vec<u8>) -> Self {
        Counting { inner: Cursor::new(bytes), calls: 0, bytes: 0 }
    }
    fn facts(&mut self) -> HeadFacts {
        let len = self.inner.get_ref().len() as u64;
        read_head_facts(self, len)
    }
}

impl Read for Counting {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        self.calls += 1;
        self.bytes += b.len();
        self.inner.read(b)
    }
}

impl Seek for Counting {
    fn seek(&mut self, p: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(p)
    }
}

/// A PNG: signature, IHDR, an `eXIf` chunk holding a little TIFF block with the date (when asked),
/// IEND. CRCs are zero: the EXIF parse does not check them.
fn png(with_exif: bool) -> Vec<u8> {
    let chunk = |t: &[u8; 4], body: &[u8]| {
        let mut c = (body.len() as u32).to_be_bytes().to_vec();
        c.extend_from_slice(t);
        c.extend_from_slice(body);
        c.extend_from_slice(&[0; 4]);
        c
    };
    let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
    b.extend(chunk(b"IHDR", &[0, 0, 0, 4, 0, 0, 0, 3, 8, 2, 0, 0, 0]));
    if with_exif {
        b.extend(chunk(b"eXIf", &tiff_block()));
    }
    b.extend(chunk(b"IEND", &[]));
    b
}

/// A WebP (RIFF, `VP8X` with the EXIF flag, an `EXIF` chunk).
fn webp(with_exif: bool) -> Vec<u8> {
    let chunk = |t: &[u8; 4], body: &[u8]| {
        let mut c = t.to_vec();
        c.extend_from_slice(&(body.len() as u32).to_le_bytes());
        c.extend_from_slice(body);
        if body.len() % 2 == 1 {
            c.push(0);
        }
        c
    };
    let mut body = b"WEBP".to_vec();
    body.extend(chunk(b"VP8X", &[if with_exif { 0x08 } else { 0 }, 0, 0, 0, 3, 0, 0, 2, 0, 0]));
    if with_exif {
        body.extend(chunk(b"EXIF", &tiff_block()));
    }
    let mut b = b"RIFF".to_vec();
    b.extend_from_slice(&(body.len() as u32).to_le_bytes());
    b.extend(body);
    b
}

/// A little-endian TIFF block: IFD0 with Orientation 8 and the Exif pointer; the Exif IFD with the date.
fn tiff_block() -> Vec<u8> {
    let mut t = b"II*\0".to_vec();
    t.extend_from_slice(&8u32.to_le_bytes());
    t.extend_from_slice(&2u16.to_le_bytes());
    for (tag, ty, count, value) in [(0x0112u16, 3u16, 1u32, 8u32), (0x8769, 4, 1, 38)] {
        t.extend_from_slice(&tag.to_le_bytes());
        t.extend_from_slice(&ty.to_le_bytes());
        t.extend_from_slice(&count.to_le_bytes());
        t.extend_from_slice(&value.to_le_bytes());
    }
    t.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(t.len(), 38);
    t.extend_from_slice(&1u16.to_le_bytes());
    // DateTimeOriginal: ASCII, 20 bytes, at offset 56.
    t.extend_from_slice(&0x9003u16.to_le_bytes());
    t.extend_from_slice(&2u16.to_le_bytes());
    t.extend_from_slice(&20u32.to_le_bytes());
    t.extend_from_slice(&56u32.to_le_bytes());
    t.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(t.len(), 56);
    t.extend_from_slice(WANT.as_bytes());
    t.push(0);
    t
}

/// A JPEG the bounded reader cannot finish (more than its 256 markers before the Exif segment)
/// and today's date read can (its walk has no marker count).
fn jpeg_past_the_marker_cap() -> Vec<u8> {
    let mut b = vec![0xff, 0xd8];
    for _ in 0..300 {
        b.extend_from_slice(&[0xff, 0xe0, 0, 2]);
    }
    let tiff = tiff_block();
    b.extend_from_slice(&[0xff, 0xe1]);
    b.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
    b.extend_from_slice(b"Exif\0\0");
    b.extend_from_slice(&tiff);
    b.extend_from_slice(&[0xff, 0xd9]);
    b
}

fn today(bytes: &[u8]) -> Option<String> {
    crate::date_exif_from(&mut Cursor::new(bytes), bytes.len() as u64).as_ref().and_then(todays_date)
}

/// Step 8 (D5): **HEIF's date, turn and stored size from one read of its head**, the date the date
/// read's own, the turn the primary item's (in `container_turn`; `orientation` is the EXIF tag, absent
/// in these files), the size the primary item's, never the decoy's; and a `meta` past the head costs
/// one read to its end, the Exif item one more.
///
/// FALSIFIER: drop the HEIF arm of `read_head_facts` (the date is Unread and the turn and size are
/// gone), or take the turn and size from the head instead of the bytes read to `meta`'s end (the far
/// row's are None).
#[test]
fn heif_date_turn_and_size_from_one_head() {
    for (irot, want) in [(None, 1), (Some(1), 8), (Some(3), 6)] {
        let bytes = heif(Heif { ispe: Some((4032, 3024)), irot, ..Heif::default() });
        assert_eq!(today(&bytes).as_deref(), Some(WANT));
        let mut r = Counting::new(bytes);
        let f = r.facts();
        assert_eq!(f.kind_by_bytes, Some(crate::SrcKind::Heic));
        assert_eq!(f.date, DateState::Known(WANT.into()), "today's date");
        assert_eq!((f.container_turn, f.stored_dims), (Some(want), Some((4032, 3024))), "irot {irot:?}");
        assert_eq!(f.orientation, None, "the EXIF tag: none in these files");
        assert_eq!(r.calls, 1, "everything in the head: one read");
    }
    let far = heif(Heif { ispe: Some((640, 480)), irot: Some(2), meta_pad: 70_000, ..Heif::default() });
    let mut r = Counting::new(far.clone());
    let f = r.facts();
    assert_eq!(f.date, DateState::Known(WANT.into()));
    assert_eq!((f.container_turn, f.stored_dims), (Some(3), Some((640, 480))));
    assert!(r.calls <= 3, "head, meta's end, the item: {} calls", r.calls);
}

/// Step 8 (D5): **PNG and WebP go through today's container parse on the head**: the same date, the
/// EXIF turn, one read; with no EXIF in the head the door cannot tell (Unread), which is what today's
/// reader answers too (no date).
///
/// FALSIFIER: drop the PNG/WebP arm (the dated rows read Unread), or ask today's parse a second time
/// for them (the call count reds).
#[test]
fn png_and_webp_through_todays_container_parse() {
    for (what, bytes, dated) in [("png", png(true), true), ("webp", webp(true), true), ("png", png(false), false), ("webp", webp(false), false)] {
        assert_eq!(today(&bytes).is_some(), dated, "{what}: premise");
        let mut r = Counting::new(bytes);
        let f = r.facts();
        if dated {
            assert_eq!((f.date.clone(), f.orientation), (DateState::Known(WANT.into()), Some(8)), "{what}");
        } else {
            assert_eq!(f.date, DateState::Unread, "{what}: no EXIF in the head is not proof of none");
        }
        assert_eq!(r.calls, 1, "{what}: the head only");
    }
}

/// Step 8 (D5, "a date is the same date"): **where a bounded reader cannot tell, the file door asks
/// today's parse once more**, and answers with today's date; `read_head_facts` itself keeps the
/// bounded readers' answer and budget (Unread, one head).
///
/// FALSIFIER: drop the fallback in `read_file_facts` (the door stays Unread while today's reader has
/// the date).
#[test]
fn where_the_bounded_reader_cannot_tell_todays_date_answers() {
    let bytes = jpeg_past_the_marker_cap();
    assert_eq!(today(&bytes).as_deref(), Some(WANT), "premise: today's reader finds it");
    let mut r = Counting::new(bytes.clone());
    assert_eq!(r.facts().date, DateState::Unread, "the bounded reader cannot tell");
    assert_eq!(r.calls, 1, "and it cost one head read");
    let dir = scratch("today");
    let path = dir.join("many.jpg");
    std::fs::write(&path, &bytes).unwrap();
    assert_eq!(read_file_facts(&path, FileRole::Finished).date, DateState::Known(WANT.into()), "the door answers with today's date");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A folder of the row's own, named so no other row can make it.
fn scratch(what: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("falcon_door_{what}_{}_{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir(&dir).unwrap();
    dir
}

/// Step 8 (D5): **every synthetic file cut at many lengths**: no panic, and no read past the caps
/// (the bounded readers' 512 KiB, and for HEIF the date read's own bound: head, `meta` to 1 MiB, the
/// item to 256 KiB).
///
/// FALSIFIER: take the first bytes for the caller as a fixed 32-byte slice of the head (a file cut
/// shorter than 32 bytes panics).
#[test]
fn every_kind_cut_at_many_lengths_never_panics_or_reads_past_the_caps() {
    let files = [
        heif(Heif { ispe: Some((10, 10)), irot: Some(1), ..Heif::default() }),
        heif(Heif { ispe: Some((10, 10)), meta_pad: 70_000, ..Heif::default() }),
        png(true),
        webp(true),
        jpeg_past_the_marker_cap(),
    ];
    let cap = HEAD_CAP + 1024 * 1024 + 256 * 1024;
    for b in files {
        let mut cuts: Vec<usize> = (0..b.len()).step_by((b.len() / 60).max(1)).collect();
        cuts.extend([0, 1, 4, 8, 12, 16, 31, 32, 33, 64, 4096, 65_535, 65_536, b.len()]);
        for cut in cuts.into_iter().filter(|&c| c <= b.len()) {
            let mut r = Counting::new(b[..cut].to_vec());
            let _ = r.facts();
            assert!(r.bytes <= cap, "{} bytes asked at cut {cut}", r.bytes);
            assert!(r.calls <= READ_CALL_CAP + 8, "{} calls at cut {cut}", r.calls);
        }
    }
}

/// Step 8 (D5): **the door keeps feeding the learned-kinds table**: a PNG named `.jpg`, read as a
/// finished file, leaves the answer every list install applies, with no line written.
///
/// FALSIFIER: drop `learn_kind` from `read_file_facts` (the table has nothing for the file).
#[test]
fn the_door_feeds_the_learned_kinds_table() {
    let dir = scratch("learned");
    let path = dir.join("misnamed.jpg");
    std::fs::write(&path, png(true)).unwrap();
    let shot = crate::Shot { id: 0, name: "misnamed".into(), has_raw: false, has_jpg: true, raw: None, jpg: Some(path.clone()),
        kind: crate::SrcKind::Jpeg, cloud_placeholder: false, sniffed: None };
    let f = read_file_facts(&path, FileRole::Finished);
    assert_eq!(f.kind_by_bytes, Some(crate::SrcKind::Png));
    let learned = crate::learned_from_bytes(&shot).expect("the table has the file's answer");
    assert_eq!((learned.kind, learned.sniffed), (crate::SrcKind::Png, Some(crate::SrcKind::Png)));
    assert_eq!(read_file_facts(&dir.join("gone.jpg"), FileRole::Finished).date, DateState::Unavailable, "a file that cannot be opened");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Step 8 (D5, "a date is the same date" and the same turn): **on every approved sample the door gives
/// today's date wherever today's reader has one, and today's turn** (compared as effective turns: no
/// tag means upright), counted per kind, never named. A CR3 and a RAF take theirs from their bounded
/// readers (`approved_cr3_and_raf_get_todays_date_and_turn_without_rawler` counts that rawler is not
/// asked).
///
/// FALSIFIER: drop the HEIF arm of `read_head_facts` (the HEIF dates differ). (Dropping the RAW
/// block's rawler step no longer reds it: every approved CR3 and RAF is dated by its bounded reader,
/// and the set holds no TIFF-based RAW; the generated rows below hold that step.)
#[test]
fn approved_samples_get_todays_date_and_turn_through_the_door() {
    let roots = [
        crate::fixture_paths::photos(),
        crate::fixture_paths::heic(),
        crate::fixture_paths::standard(),
        crate::fixture_paths::edge(),
        crate::fixture_paths::other_raw(),
    ];
    // Per kind: files, dated by today's reader, same date, turned by today's reader, same turn,
    // embedded pictures found, HEIF container turns found.
    let mut counts: std::collections::BTreeMap<&'static str, [usize; 7]> = Default::default();
    let mut seen = std::collections::BTreeSet::new();
    for root in roots {
        let entries = std::fs::read_dir(root).map(|r| r.flatten().collect::<Vec<_>>()).unwrap_or_default();
        for entry in entries {
            let p = entry.path();
            if !seen.insert(p.clone()) || !crate::fixture_paths::local_file(&p) {
                continue;
            }
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
            let raw = crate::RAW_EXTS.contains(&ext.as_str());
            let finished = crate::finished_name_kind(&ext, crate::heic_scan_kind_here).is_some();
            if !raw && !finished {
                continue;
            }
            let mut head = [0u8; 16];
            let n = std::fs::File::open(&p).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
            let kind: &'static str = if raw {
                if n >= 12 && &head[4..8] == b"ftyp" {
                    "CR3"
                } else if head.starts_with(b"FUJIFILMCCD-RAW") {
                    "RAF"
                } else {
                    "TIFF-based RAW"
                }
            } else {
                match crate::sniff_kind(&head[..n]) {
                    Some(crate::SrcKind::Jpeg) => "JPEG",
                    Some(crate::SrcKind::Tiff) => "TIFF",
                    Some(crate::SrcKind::Heic) => "HEIF",
                    Some(crate::SrcKind::Png) => "PNG",
                    Some(crate::SrcKind::Webp) => "WebP",
                    _ => "other",
                }
            };
            let role = if raw { FileRole::Raw } else { FileRole::Finished };
            let f = read_file_facts(&p, role);
            let c = counts.entry(kind).or_default();
            c[0] += 1;
            let shot = crate::Shot {
                id: 0, name: String::new(), has_jpg: !raw, has_raw: raw,
                jpg: (!raw).then(|| p.clone()), raw: raw.then(|| p.clone()),
                kind: crate::SrcKind::Jpeg, cloud_placeholder: false, sniffed: None,
            };
            if let Some(want) = crate::read_date_taken_with(&shot, |_| false) {
                c[1] += 1;
                assert!(f.date == DateState::Known(want), "approved sample: a {kind} whose date differs");
                c[2] += 1;
            }
            let turn = if raw { crate::raw_orientation(&p) } else { crate::exif_orientation(&p) };
            c[3] += usize::from(turn.is_some());
            assert!(f.orientation.unwrap_or(1) == turn.unwrap_or(1), "approved sample: a {kind} whose turn differs");
            c[4] += 1;
            c[5] += f.embedded.len();
            c[6] += usize::from(f.container_turn.is_some());
        }
    }
    for (kind, c) in &counts {
        eprintln!("door, {kind}: files {}, dated by today's reader {}, same date {}, turned by today's reader {}, same turn {}, embedded pictures {}, container turns {}",
            c[0], c[1], c[2], c[3], c[4], c[5], c[6]);
    }
    crate::fixture_paths::require_available(counts.values().map(|c| c[0]).sum::<usize>() > 0, "approved samples for the door");
}

/// Batch 2b, item 1 (D5, "a date is the same date"): **a RAW whose bounded read finds no date
/// (KnownAbsent) still asks rawler**, as today's `read_date_taken_with` asks rawler whenever its direct
/// parse finds none; and a RAW whose date the bounded reader found never asks it. A stand-in rawler
/// step counts its calls.
///
/// FALSIFIER: put the RAW block's condition back to `== DateState::Unread` (the dateless TIFF stays
/// KnownAbsent and the stand-in is never called).
#[test]
fn a_raw_with_no_date_found_asks_rawler_and_a_dated_one_does_not() {
    let dir = scratch("rawler");
    // A TIFF whose first directory is empty: a completed inspection with no date (KnownAbsent).
    let mut dateless = b"II*\0".to_vec();
    dateless.extend_from_slice(&8u32.to_le_bytes());
    dateless.extend_from_slice(&0u16.to_le_bytes());
    dateless.extend_from_slice(&0u32.to_le_bytes());
    dateless.resize(64, 0);
    let (no_date, dated) = (dir.join("dateless.DNG"), dir.join("dated.DNG"));
    std::fs::write(&no_date, &dateless).unwrap();
    std::fs::write(&dated, tiff_block()).unwrap();
    assert_eq!(read_head_facts(&mut Cursor::new(&dateless), dateless.len() as u64).date, DateState::KnownAbsent, "premise");
    let calls = std::cell::Cell::new(0);
    let rawler = |_: &std::path::Path| {
        calls.set(calls.get() + 1);
        Some("2021:02:03 04:05:06".to_string())
    };
    let f = read_file_facts_with(&no_date, FileRole::Raw, rawler, no_turn);
    assert_eq!((f.date, calls.get()), (DateState::Known("2021:02:03 04:05:06".into()), 1), "asked once, its date taken");
    let f = read_file_facts_with(&dated, FileRole::Raw, rawler, no_turn);
    assert_eq!((f.date, calls.get()), (DateState::Known(WANT.into()), 1), "a dated RAW never asks");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A turn step for the rows that do not count it.
fn no_turn(_: &std::path::Path) -> Option<u32> {
    None
}

/// Rename the one TIFF entry with tag `from` and type `ty` in a generated file to tag `to` (the
/// entry's value is untouched, its meaning gone). The pair must occur exactly once in the file.
fn retag(bytes: &mut [u8], from: u16, ty: u16, to: u16) {
    let mut entry = from.to_le_bytes().to_vec();
    entry.extend_from_slice(&ty.to_le_bytes());
    let at: Vec<usize> = bytes.windows(4).enumerate().filter(|(_, w)| *w == &entry[..]).map(|(i, _)| i).collect();
    assert_eq!(at.len(), 1, "the entry {from:#06x} occurs once");
    bytes[at[0]..at[0] + 2].copy_from_slice(&to.to_le_bytes());
}

/// The swap (`BRIEF-B2-swap.md`): **a dated CR3 and a dated RAF with a turn, read through the door, ask
/// rawler nothing**: neither its date step nor the turn read `raw_orientation` (each maps the whole
/// file). The date, the turn and the pictures are the bounded readers'. Generated files (`raw_tests`'
/// constructions): the CR3's date near the start and past the head (64-bit boxes), the RAF's JPEG near
/// the start and past the head.
///
/// FALSIFIER: ask the turn read for every CR3 and RAF again (drop `&& facts.orientation.is_none()`
/// from the RAW block: the turn stand-in is called), or ask rawler's date for every RAW (the date
/// condition made `true`: the date stand-in is called).
#[test]
fn a_dated_turned_cr3_and_raf_through_the_door_ask_rawler_nothing() {
    let dir = scratch("bounded_raw");
    let (dates, turns) = (std::cell::Cell::new(0), std::cell::Cell::new(0));
    let date_step = |_: &std::path::Path| -> Option<String> {
        dates.set(dates.get() + 1);
        None
    };
    let turn_step = |_: &std::path::Path| -> Option<u32> {
        turns.set(turns.get() + 1);
        None
    };
    let files = [
        ("CR3", super::raw_tests::canon_file(false, false, true), RawKind::Cr3),
        ("CR3, its date past the head, 64-bit boxes", super::raw_tests::canon_file(true, true, true), RawKind::Cr3),
        ("RAF", super::raw_tests::raf_file(128).0, RawKind::Raf),
        ("RAF, its JPEG past the head", super::raw_tests::raf_file(HEAD_CAP * 3).0, RawKind::Raf),
    ];
    for (i, (what, bytes, kind)) in files.into_iter().enumerate() {
        let path = dir.join(format!("bounded_{i}.raw"));
        std::fs::write(&path, &bytes).unwrap();
        let f = read_file_facts_with(&path, FileRole::Raw, date_step, turn_step);
        assert_eq!(f.raw_kind_by_bytes, Some(kind), "{what}");
        assert_eq!((f.date, f.orientation), (DateState::Known(super::raw_tests::DATE.into()), Some(6)), "{what}: the bounded reader's");
        assert_eq!(f.embedded.len(), 2, "{what}: both pictures");
        assert_eq!((dates.get(), turns.get()), (0, 0), "{what}: rawler asked (date step, turn read)");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The swap: **where the bounded CR3 and RAF readers leave a gap, rawler still answers**, so the date
/// and the turn stay today's for every file. A CR3 and a RAF whose bounded reader found no turn (their
/// Orientation entry renamed) take the turn read's answer; a CR3 and a RAF with no date found, proven
/// absent (KnownAbsent: no DateTimeOriginal) or not told (Unread: the CR3's CMT2 box size broken),
/// take rawler's date. Each asks only the step its gap needs. Generated files; stand-ins that count.
///
/// FALSIFIER: drop the turn fallback (the RAW block never sets `orientation`): the turnless files keep
/// no turn. The date's falsifier, the condition back to `== DateState::Unread`, reds the KnownAbsent
/// cases here and `a_raw_with_no_date_found_asks_rawler_and_a_dated_one_does_not`.
#[test]
fn where_the_bounded_cr3_and_raf_readers_leave_a_gap_rawler_still_answers() {
    const RAWLER_DATE: &str = "2021:02:03 04:05:06";
    let dir = scratch("raw_gaps");
    let (dates, turns) = (std::cell::Cell::new(0), std::cell::Cell::new(0));
    let date_step = |_: &std::path::Path| -> Option<String> {
        dates.set(dates.get() + 1);
        Some(RAWLER_DATE.into())
    };
    let turn_step = |_: &std::path::Path| -> Option<u32> {
        turns.set(turns.get() + 1);
        Some(3)
    };
    let turnless = |mut b: Vec<u8>| {
        retag(&mut b, 0x0112, 3, 0x0113);
        b
    };
    let undated = |mut b: Vec<u8>| {
        retag(&mut b, 0x9003, 2, 0x9004);
        b
    };
    let mut untold = super::raw_tests::canon_file(false, false, true);
    let cmt2 = untold.windows(4).position(|w| w == b"CMT2").unwrap();
    untold[cmt2 - 4..cmt2].copy_from_slice(&u32::MAX.to_be_bytes());
    let dated = || DateState::Known(super::raw_tests::DATE.into());
    let rawlers = || DateState::Known(RAWLER_DATE.into());
    // What; the file; the bounded reader's date and turn (the premise); the door's date and turn; the
    // calls made to rawler's date step and to the turn read.
    let cases = [
        ("CR3 with no turn", turnless(super::raw_tests::canon_file(false, false, true)), (dated(), None), (dated(), Some(3)), (0, 1)),
        ("RAF with no turn", turnless(super::raw_tests::raf_file(128).0), (dated(), None), (dated(), Some(3)), (0, 1)),
        ("CR3 with no date", super::raw_tests::canon_file(false, false, false), (DateState::KnownAbsent, Some(6)), (rawlers(), Some(6)), (1, 0)),
        ("RAF with no date", undated(super::raw_tests::raf_file(128).0), (DateState::KnownAbsent, Some(6)), (rawlers(), Some(6)), (1, 0)),
        ("CR3 whose date cannot be told", untold, (DateState::Unread, Some(6)), (rawlers(), Some(6)), (1, 0)),
    ];
    for (i, (what, bytes, premise, want, calls)) in cases.into_iter().enumerate() {
        let head = read_head_facts(&mut Cursor::new(&bytes), bytes.len() as u64);
        assert_eq!((head.date, head.orientation), premise, "{what}: premise");
        let path = dir.join(format!("gap_{i}.raw"));
        std::fs::write(&path, &bytes).unwrap();
        dates.set(0);
        turns.set(0);
        let f = read_file_facts_with(&path, FileRole::Raw, date_step, turn_step);
        assert_eq!((f.date, f.orientation), want, "{what}");
        assert_eq!((dates.get(), turns.get()), calls, "{what}: rawler's date step and the turn read, asked");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The swap, on the approved samples: **for every CR3 and RAF the door's date and turn are today's
/// readers'** (the date `read_date_taken_with` gives, the turn `raw_orientation` gives, compared
/// exactly), **and the door asked rawler for none of them**: its two steps are stand-ins that count,
/// then ask the real ones. Counted per kind, never named; also how many give a Software text.
///
/// FALSIFIER: CR3's bounded reader stops giving the turn (`cr3::primary_fields` leaves `orientation`
/// None): every CR3 asks the turn read (its turn still agrees, through the fallback).
#[test]
fn approved_cr3_and_raf_get_todays_date_and_turn_without_rawler() {
    let (dates, turns) = (std::cell::Cell::new(0), std::cell::Cell::new(0));
    let date_step = |p: &std::path::Path| {
        dates.set(dates.get() + 1);
        crate::rawler_date_taken(p)
    };
    let turn_step = |p: &std::path::Path| {
        turns.set(turns.get() + 1);
        crate::raw_orientation(p)
    };
    // Per kind (CR3, RAF): files, dated by today's reader, same date, turned by today's reader, same
    // turn, with a Software text.
    let mut counts = [[0usize; 6]; 2];
    let mut seen = std::collections::BTreeSet::new();
    for root in [
        crate::fixture_paths::photos(),
        crate::fixture_paths::standard(),
        crate::fixture_paths::edge(),
        crate::fixture_paths::other_raw(),
    ] {
        let entries = std::fs::read_dir(root).map(|r| r.flatten().collect::<Vec<_>>()).unwrap_or_default();
        for entry in entries {
            let p = entry.path();
            if !seen.insert(p.clone()) || !crate::fixture_paths::local_file(&p) {
                continue;
            }
            let mut prefix = [0u8; 32];
            let n = std::fs::File::open(&p).and_then(|mut f| f.read(&mut prefix)).unwrap_or(0);
            let k = if cr3::recognises(&prefix[..n]) {
                0
            } else if prefix[..n].starts_with(b"FUJIFILMCCD-RAW") {
                1
            } else {
                continue;
            };
            let kind = ["CR3", "RAF"][k];
            let f = read_file_facts_with(&p, FileRole::Raw, date_step, turn_step);
            let c = &mut counts[k];
            c[0] += 1;
            let shot = crate::Shot {
                id: 0, name: String::new(), has_jpg: false, has_raw: true, jpg: None, raw: Some(p.clone()),
                kind: crate::SrcKind::Jpeg, cloud_placeholder: false, sniffed: None,
            };
            match crate::read_date_taken_with(&shot, |_| false) {
                Some(want) => {
                    c[1] += 1;
                    assert!(f.date == DateState::Known(want), "approved sample: a {kind} whose date differs");
                    c[2] += 1;
                }
                None => assert!(!matches!(f.date, DateState::Known(_)), "approved sample: a {kind} dated by the door only"),
            }
            let turn = crate::raw_orientation(&p);
            c[3] += usize::from(turn.is_some());
            assert!(f.orientation == turn, "approved sample: a {kind} whose turn differs");
            c[4] += 1;
            c[5] += usize::from(f.software.is_some());
        }
    }
    for (k, c) in counts.iter().enumerate() {
        eprintln!("door without rawler, {}: files {}, dated by today's reader {}, same date {}, turned by today's reader {}, same turn {}, with a Software text {}",
            ["CR3", "RAF"][k], c[0], c[1], c[2], c[3], c[4], c[5]);
    }
    eprintln!("door without rawler: rawler's date step asked {}, the turn read asked {}", dates.get(), turns.get());
    assert_eq!((dates.get(), turns.get()), (0, 0), "the door asked rawler about an approved CR3 or RAF");
    crate::fixture_paths::require_available(counts[0][0] > 0 && counts[1][0] > 0, "approved CR3/RAF samples");
}

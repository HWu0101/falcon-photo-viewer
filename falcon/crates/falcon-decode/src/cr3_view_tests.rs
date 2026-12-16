use super::*;
use std::io::Cursor;

fn atom(tag: &[u8; 4], body: &[u8]) -> Vec<u8> {
    [
        ((body.len() + 8) as u32).to_be_bytes().as_slice(),
        tag,
        body,
    ]
    .concat()
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|w| w.to_be_bytes()).collect()
}

fn jpeg(side: u16) -> Vec<u8> {
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 80)
        .encode(
            &vec![120; usize::from(side).pow(2)],
            side,
            side,
            jpeg_encoder::ColorType::Luma,
        )
        .unwrap();
    out
}

fn movie(start: usize, pictures: &[&[u8]; 4]) -> Vec<u8> {
    let mut cctp = words(&[0, 1, 3]);
    for (ty, index) in [(16, 1), (1, 2), (0, 3)] {
        cctp.extend(atom(b"CCDT", &words(&[0, ty, 0, index])));
    }
    let mut tracks = atom(b"uuid", &[CANON.as_slice(), &atom(b"CCTP", &cctp)].concat());
    let mut at = start;
    for (i, bytes) in pictures.iter().enumerate() {
        let desc = atom(if i == 3 { b"CTMD" } else { b"CRAW" }, &[]);
        let sd = atom(b"stsd", &[words(&[0, 1]), desc].concat());
        let ts = atom(b"stts", &words(&[0, 1, 1, 1]));
        let sc = atom(b"stsc", &words(&[0, 1, 1, 1, 1]));
        let sz = atom(b"stsz", &words(&[0, 0, 1, bytes.len() as u32]));
        let co = atom(b"co64", &words(&[0, 1, 0, at as u32]));
        let tables = atom(b"stbl", &[sd, ts, sc, sz, co].concat());
        tracks.extend(atom(b"trak", &atom(b"mdia", &atom(b"minf", &tables))));
        at += bytes.len();
    }
    atom(b"moov", &tracks)
}

fn file(prefix: &[u8], picture: &[u8], sensor: &[u8]) -> Vec<u8> {
    let tracks = [picture, &[0u8; 4][..], sensor, &[0u8; 4][..]];
    let header = atom(b"ftyp", b"crx ");
    let extra = atom(b"free", prefix);
    let start = header.len() + movie(0, &tracks).len() + extra.len() + 8;
    [
        header,
        movie(start, &tracks),
        extra,
        atom(b"mdat", &tracks.concat()),
    ]
    .concat()
}

fn indexed(data: &[u8]) -> Option<Vec<u8>> {
    read(&mut Cursor::new(data), data.len() as u64)
}

fn legacy(data: &[u8]) -> Option<&[u8]> {
    let start = crate::largest_embedded_jpeg(data)?;
    let end = crate::embedded_jpeg_end(data, start).unwrap_or(data.len());
    Some(&data[start..end])
}

#[test]
fn indexed_bytes_equal_the_legacy_winner() {
    let main = jpeg(32);
    let data = file(&jpeg(8), &main, &vec![0; BLOCK + 4]);
    let mut stream = Cursor::new(&data);
    let selected = read(&mut stream, data.len() as u64);
    assert_eq!(selected.as_deref(), legacy(&data));
    assert_eq!(selected, Some(main));
    assert_eq!(stream.position(), data.len() as u64);
}

#[test]
fn a_larger_unindexed_sensor_picture_with_unchanged_tables_wins() {
    let main = jpeg(32);
    let larger = jpeg(64);
    let mut sensor = vec![0; BLOCK - 5];
    sensor.extend(&larger); // SOI spans two read blocks (four bytes from the second track precede it).
    let altered = file(&[], &main, &sensor);
    assert_eq!(legacy(&altered), Some(larger.as_slice()));
    assert!(indexed(&altered).is_none());
}

#[test]
fn earlier_ties_candidate_cutoff_and_jpeg_boundaries_use_the_scan() {
    let main = jpeg(32);
    for prefix in [
        main.clone(),
        [255, 216, 255, 217].repeat(crate::MAX_RAW_JPEG_CANDIDATES),
    ] {
        let data = file(&prefix, &main, &[0; 128]);
        assert!(indexed(&data).is_none());
    }
    let nested = [&main[..2], &[255, 225, 0, 4, 255, 217], &main[2..]].concat();
    let cut = &main[..main.len() - 2];
    for candidate in [&nested[..], cut] {
        let data = file(&[], candidate, &[0; 128]);
        assert!(indexed(&data).is_none());
        assert!(legacy(&data).is_some());
    }
}

#[test]
fn ambiguous_tables_lengths_and_short_reads_fall_back() {
    let main = jpeg(32);
    let base = file(&[], &main, &[0; 132]);
    // Change one field at a time, leaving the compressed image and legacy choice identical.
    for (tag, delta, value) in [
        (b"stsz", 12, 2),
        (b"co64", 16, u32::MAX),
        (b"stsc", 16, 2),
        (b"CCDT", 8, 7),
        (b"stts", 12, 2),
        (b"stsd", 8, 2),
    ] {
        let mut b = base.clone();
        let at = memmem::find(&b, tag).unwrap() + delta;
        b[at..at + 4].copy_from_slice(&value.to_be_bytes());
        assert!(indexed(&b).is_none());
        assert_eq!(legacy(&b), Some(main.as_slice()));
    }
    assert!(read(&mut Cursor::new(&base[..base.len() - 1]), base.len() as u64).is_none());
    assert!(read(&mut Cursor::new(&base), base.len() as u64 + 1).is_none());
    assert!(indexed(&base[..base.len() - 1]).is_none());
}

#[test]
fn actual_raw_handle_and_public_entry_preserve_fallbacks() {
    use std::fs::{File, OpenOptions};
    use std::io::{Seek, Write};
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Generated(std::path::PathBuf);
    impl Drop for Generated {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let mut path =
        std::env::temp_dir().join(format!("falcon-generated-{}-{id}", std::process::id()));
    path.set_extension("cr3");
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap();
    let generated = Generated(path);
    let main = jpeg(32);
    let larger = jpeg(64);
    let valid = file(&[], &main, &larger);
    let cap = valid.len() as u64;
    out.write_all(&valid).unwrap();
    drop(out);

    let shot = crate::Shot {
        id: 0,
        name: String::new(),
        has_raw: true,
        has_jpg: false,
        kind: crate::SrcKind::Jpeg,
        jpg: None,
        raw: Some(generated.0.clone()),
        sniffed: None,
        cloud_placeholder: false,
    };
    struct RestoreSetting;
    impl Drop for RestoreSetting {
        fn drop(&mut self) {
            crate::set_faster_raw_preview(true);
        }
    }
    let _restore = RestoreSetting;
    crate::set_faster_raw_preview(false);
    crate::raw_preview_tests::check_switch_off();
    INDEX_ATTEMPTS.set(0);
    assert_eq!(crate::jpeg_bytes(&shot).unwrap(), larger);
    assert_eq!(INDEX_ATTEMPTS.get(), 0);
    crate::raw_preview::forget(&generated.0);
    assert_eq!(crate::indexed_camera_preview_bytes(&shot).unwrap(), larger);
    assert_eq!(INDEX_ATTEMPTS.get(), 1);
    assert!(local_stamp(&generated.0, true, cap).is_none());
    assert!(local_stamp(&generated.0, false, cap - 1).is_none());
    let previously = local_stamp(&generated.0, false, cap).unwrap();
    let mut f = File::open(&generated.0).unwrap();
    assert!(from_file(&mut f, previously, cap).unwrap().is_none());
    assert_eq!(f.stream_position().unwrap(), 0);
    drop(f);

    // The GPU feed and both CPU viewing lanes must take the selected route. Count the
    // ordinary scan too: trying a valid index and then discarding its result must fail.
    let check_live = |s: &crate::Shot, expected: &[u8], attempts, scans| {
        let reset = || {
            // Each route assertion is for a cold request. A warm search hit
            // intentionally skips both readers, checked in raw_preview_tests.
            crate::raw_preview::forget(&generated.0);
            INDEX_ATTEMPTS.set(0);
            ORDINARY_SCANS.set(0);
        };
        let route = || assert_eq!((INDEX_ATTEMPTS.get(), ORDINARY_SCANS.get()), (attempts, scans));
        reset();
        assert_eq!(crate::jpeg_bytes(s).unwrap(), expected);
        route();
        let (rgb, w, h) = crate::decode_jpeg(expected, None).unwrap();
        let expected_rgba = crate::rgb_to_rgba(&rgb);
        for lane in [crate::Lane::Fast, crate::Lane::Native] {
            reset();
            let frame = crate::browse_frame_rgba(s, 128, true, lane).unwrap();
            assert_eq!((frame.w, frame.h), (w, h));
            assert_eq!(frame.rgba, expected_rgba);
            route();
        }
    };
    // Generated RAW contains an unindexed, larger picture with the same tables.
    check_live(&shot, &larger, 0, 1);
    crate::set_faster_raw_preview(true);
    check_live(&shot, &larger, 1, 1);

    std::fs::write(&generated.0, file(&[], &main, &[0; 128])).unwrap();
    check_live(&shot, &main, 1, 0);
    crate::set_faster_raw_preview(false);
    check_live(&shot, &main, 0, 1);
    crate::set_faster_raw_preview(true);
    let mut cloud = shot.clone();
    cloud.cloud_placeholder = true;
    check_live(&cloud, &main, 0, 1);
    let sibling = Generated(generated.0.with_extension("jpg"));
    std::fs::write(&sibling.0, &larger).unwrap();
    let mut pair = shot.clone();
    pair.has_jpg = true;
    pair.jpg = Some(sibling.0.clone());
    check_live(&pair, &larger, 0, 0);

    let short = &main[..main.len() - 2];
    std::fs::write(&generated.0, short).unwrap();
    let mut changed = File::open(&generated.0).unwrap();
    assert!(from_file(&mut changed, previously, cap).unwrap().is_none());
    assert_eq!(changed.stream_position().unwrap(), 0);
    drop(changed);
    assert_eq!(crate::jpeg_bytes(&shot).unwrap(), short);
    assert_eq!(crate::indexed_camera_preview_bytes(&shot).unwrap(), short);
    std::fs::write(&generated.0, b"empty").unwrap();
    for enabled in [false, true] {
        crate::set_faster_raw_preview(enabled);
        assert_eq!(
            crate::jpeg_bytes(&shot).unwrap_err().to_string(),
            "no embedded JPEG preview in raw"
        );
    }
}

#[test]
fn file_read_errors_keep_the_original_error() {
    struct Failure;
    impl Read for Failure {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "generated read refusal",
            ))
        }
    }
    let err = checked_read(&mut Failure, 128).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    assert_eq!(err.to_string(), "generated read refusal");
    assert!(checked_read(&mut Cursor::new(&[]), 128).unwrap().is_none());
}

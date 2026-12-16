use super::*;
use std::cell::Cell;
use std::fs::File;

pub(super) use super::jpeg_allocation_probe::FAIL;

thread_local! {
    pub(super) static BYTES: Cell<u64> = const { Cell::new(0) };
    pub(super) static READ_END: Cell<u64> = const { Cell::new(0) };
    pub(super) static INPUT_PEAK: Cell<usize> = const { Cell::new(0) };
    pub(super) static DECODES: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn generated(label: &str) -> Shot {
    let path = std::env::temp_dir().join(format!("falcon-{label}-{}.jpg", std::process::id()));
    let mut bytes = Vec::new();
    jpeg_encoder::Encoder::new(&mut bytes, 85)
        .encode(&[93; 4096], 64, 64, jpeg_encoder::ColorType::Luma).unwrap();
    std::fs::write(&path, bytes).unwrap();
    Shot { id: 0, name: String::new(), has_raw: false, has_jpg: true,
        raw: None, jpg: Some(path), kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None }
}

#[test]
fn cpu_ignores_padding_past_the_old_file_size_limit() {
    let shot = generated("padded");
    let path = shot.jpg.as_ref().unwrap();
    let expected = decode_full_rgb(&shot).unwrap();
    let file = File::options().write(true).open(path).unwrap();
    file.set_len(600_000_001).unwrap();
    drop(file);
    INPUT_PEAK.set(0);
    READ_END.set(0);
    let (actual, peak) = alloc_probe::measure(|| decode_full_rgb(&shot).unwrap());
    std::fs::remove_file(path).unwrap();
    eprintln!("padded JPEG: read end {}, peak input {}, total peak {peak}", READ_END.get(), INPUT_PEAK.get());
    assert_eq!(actual, expected);
    assert!(peak < 4 << 20, "allocated {peak} bytes to open a padded 64 px JPEG");
    assert!((1..=128*1024).contains(&READ_END.get()));
    assert!((1..=128*1024).contains(&INPUT_PEAK.get()));
}

#[test]
fn jpeg_reservations_return_oom_without_retrying() {
    let shot = generated("gray");
    File::options().write(true).open(shot.jpg.as_ref().unwrap()).unwrap().set_len(300_000).unwrap();
    for route in ["ordinary", "preparing", "thumbnail"] {
        for reservation in ["input", "output", "metadata"] {
            if reservation == "metadata" && route == "ordinary" { continue; }
            FAIL.set(Some(reservation));
            DECODES.set(0);
            let result = match route {
                "preparing" => decode_full_rgb_preparing(&shot, Arc::new(AtomicBool::new(false)), || {}).map(drop),
                "thumbnail" => roll_thumb::single_finished_jpeg_thumbnail(&shot, 32).map(drop),
                _ => decode_full_rgb(&shot).map(drop),
            };
            assert_eq!(result.unwrap_err().downcast_ref::<decode::DecodeError>(), Some(&decode::DecodeError::Oom),
                "{route} / {reservation}");
            assert_eq!(FAIL.get(), None, "the targeted reservation ran");
            assert_eq!(DECODES.get(), usize::from(reservation == "output"), "{route} retried");
        }
    }
    assert!(decode_full_rgb(&shot).is_ok());
    std::fs::remove_file(shot.jpg.unwrap()).unwrap();
}

#[test]
fn decoder_plane_failure_stops_preparation() {
    let shot = generated("decoder-plane");
    jpeg_decoder::allocation_probe::FAIL.set(Some(("component plane", 0)));
    DECODES.set(0);
    let result = decode_full_rgb_preparing(&shot, Arc::new(AtomicBool::new(false)), || {});
    std::fs::remove_file(shot.jpg.unwrap()).unwrap();
    assert_eq!(result.err().and_then(|e| e.downcast::<decode::DecodeError>().ok()), Some(decode::DecodeError::Oom));
    assert_eq!(DECODES.get(), 1);
}

#[test]
fn cpu_decoder_preserves_the_memory_error() {
    use decode::{CpuDecoder, DecodeError, ImageDecoder};
    let shot = generated("cpu-seam");
    FAIL.set(Some("output"));
    assert!(matches!(CpuDecoder.decode_scaled(&shot, 24), Err(DecodeError::Oom)));
    FAIL.set(Some("input"));
    assert!(matches!(CpuDecoder.decode_full(&shot), Err(DecodeError::Oom)));
    std::fs::remove_file(shot.jpg.unwrap()).unwrap();
}

#[test]
fn an_embedded_reservation_failure_stops_before_main_decode() {
    let shot = generated("embedded-oom");
    let path = shot.jpg.as_ref().unwrap();
    for kind in [None, Some(SrcKind::Jpeg)] {
        let dims = Some((64, 64));
        let facts = head::HeadFacts {
            kind_by_bytes: kind,
            stored_dims: dims,
            preview: head::PreviewFacts { main_dims: dims, ..Default::default() },
            embedded: vec![head::EmbeddedImage {
                what: head::EmbeddedKind::ExifThumbnail,
                range: 0..std::fs::metadata(path).unwrap().len(),
                dims,
            }],
            ..Default::default()
        };
        FAIL.set(Some("output"));
        DECODES.set(0);
        let result = roll_thumb::decode_covering_from_file(&shot, &facts, Some(File::open(path).unwrap()), false, 32);
        let error = result.err().expect("allocation failure escaped the preview selector");
        assert!(decode::is_oom(&error));
        assert_eq!(DECODES.get(), 0, "a failed embedded allocation reached the main image");
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn preparation_refuses_a_changed_open_file() {
    let shot = generated("changed-version");
    let path = shot.jpg.as_ref().unwrap();
    let result = decode_full_rgb_preparing(&shot, Arc::new(AtomicBool::new(false)), || {
        File::options().write(true).open(path).unwrap().set_len(32).unwrap();
    });
    assert!(result.unwrap_err().to_string().contains("changed"));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_declined_camera_thumbnail_decodes_the_open_main_picture() {
    let shot = generated("declined-range");
    let path = shot.jpg.as_ref().unwrap();
    let expected = roll_thumb::single_finished_jpeg_thumbnail(&shot, 32).unwrap();
    let file = File::open(path).unwrap();
    let dims = Some((64, 64));
    let facts = head::HeadFacts {
        kind_by_bytes: Some(SrcKind::Jpeg),
        stored_dims: dims,
        preview: head::PreviewFacts { main_dims: dims, ..Default::default() },
        embedded: vec![head::EmbeddedImage {
            what: head::EmbeddedKind::ExifThumbnail,
            range: 4..16,
            dims,
        }],
        ..Default::default()
    };
    let moved = path.with_extension("moved");
    std::fs::rename(path, &moved).unwrap();
    let actual = roll_thumb::decode_covering_from_file(&shot, &facts, Some(file), false, 32);
    std::fs::remove_file(moved).unwrap();
    assert_eq!(actual.unwrap().rgba, expected.rgba);
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn truncation_recovery_uses_the_original_open_file() {
    let shot = generated("recovery-handle");
    let path = shot.jpg.as_ref().unwrap();
    let moved = path.with_extension("moved");
    let replacement = std::fs::read(path).unwrap();
    let truncated = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mismatch/truncated.jpg"));
    std::fs::write(path, truncated).unwrap();
    let expected = decode_full_rgb(&shot).unwrap();
    let result = decode_full_rgb_preparing(&shot, Arc::new(AtomicBool::new(false)), || {
        std::fs::rename(path, &moved).unwrap();
        std::fs::write(path, replacement).unwrap();
    });
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(moved).unwrap();
    assert_eq!(result.unwrap(), expected);
}

fn segment(jpeg: &mut Vec<u8>, marker: u8, payload: &[u8]) {
    jpeg.extend_from_slice(&[255, marker]);
    jpeg.extend_from_slice(&u16::try_from(payload.len() + 2).unwrap().to_be_bytes());
    jpeg.extend_from_slice(payload);
}

#[test]
fn huge_jpeg_shrinks_before_allocating_pixels() {
    // One-bit codes for zero DC difference and end-of-block. Four grey
    // blocks per byte, so even the fixture needs no full-size raster.
    let (w, h) = (24576u16, 10240u16);
    let [wh, wl] = w.to_be_bytes();
    let [hh, hl] = h.to_be_bytes();
    let mut jpeg = vec![255, 216];
    let mut quant = [1; 65];
    quant[0] = 0;
    segment(&mut jpeg, 219, &quant);
    segment(&mut jpeg, 192, &[8, hh, hl, wh, wl, 1, 1, 0x11, 0]);
    for id in [0, 16] {
        let mut table = [0; 18];
        table[0] = id;
        table[1] = 1;
        segment(&mut jpeg, 196, &table);
    }
    segment(&mut jpeg, 218, &[1, 1, 0, 0, 63, 0]);
    let pixels = usize::from(w) * usize::from(h);
    jpeg.resize(jpeg.len() + pixels / (64 * 4), 0);
    jpeg.extend([255, 217]);
    let shot = generated("huge-scaled");
    let path = shot.jpg.as_ref().unwrap();
    std::fs::write(path, jpeg).unwrap();
    let ((rgb, sw, sh), peak) = alloc_probe::measure(|| decode_source_scaled(&shot, 2560).unwrap());
    std::fs::remove_file(path).unwrap();
    assert_eq!((sw, sh), (3072, 1280));
    assert_eq!(rgb.len(), pixels / 64 * 3);
    assert!(rgb.iter().all(|&n| n == 128));
    assert!(peak < pixels, "even a single full-size plane would exceed the measured {peak} bytes");
}

#[test]
fn parallel_jpeg_output_matches_serial_at_each_scale_and_returns_oom() {
    use jpeg_decoder::allocation_probe::{FAIL, PARALLEL};
    use jpeg_encoder::{ColorType, Encoder, SamplingFactor};

    // Partial blocks at both edges and two block rows per luma MCU.
    let rgb: Vec<_> = (0..513 * 257 * 3).map(|i| (i ^ (i >> 7)) as u8).collect();
    let mut jpeg = Vec::new();
    let mut encoder = Encoder::new(&mut jpeg, 90);
    encoder.set_sampling_factor(SamplingFactor::R_4_2_0);
    encoder.encode(&rgb, 513, 257, ColorType::Rgb).unwrap();
    for target in [None, Some(256), Some(128), Some(64)] {
        PARALLEL.set(Some(false));
        let reference = decode_jpeg(&jpeg, target).unwrap();
        PARALLEL.set(Some(true));
        assert!(decode_jpeg(&jpeg, target).unwrap() == reference, "scale {target:?}");
    }
    for site in ["component plane", "packed output"] {
        FAIL.set(Some((site, 0)));
        assert!(decode::is_oom(&decode_jpeg(&jpeg, None).unwrap_err()));
        assert_eq!(FAIL.get(), None);
    }
    PARALLEL.set(None);
}

#[test]
fn multi_block_jpeg_and_reduced_zoom_match_the_contiguous_picture() {
    let shot = generated("multi-block-zoom");
    let path = shot.jpg.as_ref().unwrap();
    let mut seed = 73u32;
    let rgb: Vec<_> = (0..769 * 513 * 3).map(|_| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 24) as u8
    }).collect();
    let gamut = falcon_color::Gamut::AdobeRgb;
    let profile = falcon_color::icc_bytes_for_gamut(gamut).unwrap();
    let encoded = encode_jpeg(&rgb, 769, 513, 90, Some(&profile)).unwrap();
    let mut jpeg = vec![255, 216];
    segment(&mut jpeg, 225, b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0");
    jpeg.extend_from_slice(&encoded[2..]);
    assert!(jpeg.len() > 2 * jpeg_input::BLOCK);
    std::fs::write(path, &jpeg).unwrap();

    let (pixels, w, h) = decode_full_rgb(&shot).unwrap();
    let (reference, rw, rh) = decode_jpeg(&jpeg, None).unwrap();
    assert_eq!((w, h), (rw, rh));
    assert!(pixels == reference);
    assert_eq!(decode_source_scaled(&shot, 192).unwrap(), decode_jpeg(&jpeg, Some(192)).unwrap());
    assert_eq!(shot_source_gamut(&shot), gamut);
    assert_eq!(read_orientation(&shot, false), Some(6));
    jpeg_decoder::allocation_probe::FAIL.set(Some(("preview AC lookup", 0)));
    DECODES.set(0);
    assert!(decode::is_oom(&decode_full_rgb(&shot).unwrap_err()));
    assert_eq!(DECODES.get(), 1);
    assert_eq!(jpeg_decoder::allocation_probe::FAIL.take(), None);
    std::fs::remove_file(path).unwrap();

    // Use the old packed crop and whole-picture Lanczos as the pixel oracle.
    let packed: Vec<_> = pixels.chunks_exact(769 * 3).skip(9).take(501)
        .flat_map(|row| row[7 * 3..762 * 3].iter().copied()).collect();
    let (expected, ow, oh) = resize_to_long(packed, 755, 501, 641).unwrap();
    let tile = crop_region_rgba(&pixels, w, h, 7, 9, 755, 501, 641).unwrap();
    assert_eq!(tile, (rgb_to_rgba(&expected), ow, oh, 7, 9, 755, 501));

    let crop = || try_crop_region_norm(&pixels, w, h, 0., 0., 1., 1., 641);
    for site in 0..5 { // two axis tables each, then row storage
        streaming_rgb8::FAILURE.set(Some(site));
        assert!(decode::is_oom(&crop().unwrap_err()));
        assert_eq!(streaming_rgb8::FAILURE.take(), None);
    }
    FAIL.set(Some("output"));
    assert!(decode::is_oom(&crop().unwrap_err()));
    assert_eq!(FAIL.take(), None);
}

#[test]
fn jpeg_parser_recovers_from_marker_and_profile_reservation_failures() {
    use jpeg_decoder::allocation_probe::FAIL;
    let shot = generated("decoder-markers");
    let path = shot.jpg.as_ref().unwrap();
    let original = std::fs::read(path).unwrap();
    let mut jpeg = vec![255, 216];
    segment(&mut jpeg, 225, b"Exif\0\0test");
    segment(&mut jpeg, 225, b"http://ns.adobe.com/xap/1.0/\0xmp");
    segment(&mut jpeg, 226, b"ICC_PROFILE\0\x02\x02tail");
    segment(&mut jpeg, 226, b"ICC_PROFILE\0\x01\x02head");
    segment(&mut jpeg, 237, b"Photoshop 3.0\0resource");
    segment(&mut jpeg, 254, b"comment");
    jpeg.extend_from_slice(&original[2..]);
    std::fs::write(path, &jpeg).unwrap();

    for (site, skip) in [("APP payload", 0), ("APP payload", 1), ("APP payload", 2),
        ("ICC payload", 1), ("ICC markers", 1), ("frame header", 0),
        ("Huffman symbols", 0), ("Huffman lengths", 0), ("Huffman codes", 0), ("Huffman values", 0)] {
        FAIL.set(Some((site, skip)));
        DECODES.set(0);
        assert_eq!(decode_full_rgb(&shot).unwrap_err().downcast::<DecodeError>().unwrap(), DecodeError::Oom);
        assert_eq!(FAIL.get(), None);
        assert_eq!(DECODES.get(), 1);
    }
    let mut decoder = jpeg_decoder::Decoder::new(jpeg.as_slice());
    decoder.decode().unwrap();
    assert_eq!(decoder.exif_data(), Some(&b"test"[..]));
    assert_eq!(decoder.xmp_data(), Some(&b"xmp"[..]));
    FAIL.set(Some(("ICC profile", 0)));
    assert!(decode::is_oom(&decoder.try_icc_profile().unwrap_err().into()));
    assert_eq!(decoder.try_icc_profile().unwrap().as_deref(), Some(&b"headtail"[..]));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn lossless_jpeg_reservations_return_oom() {
    let shot = generated("decoder-lossless");
    let path = shot.jpg.as_ref().unwrap();
    // Two RGB pixels, predictor 1. The DC table uses a single code for differences of +/-1.
    let mut jpeg = vec![255, 216];
    segment(&mut jpeg, 195, &[8, 0, 1, 0, 2, 3, 1, 17, 0, 2, 17, 0, 3, 17, 0]);
    let mut table = [0; 18];
    table[1] = 1;
    table[17] = 1;
    segment(&mut jpeg, 196, &table);
    segment(&mut jpeg, 218, &[3, 1, 0, 2, 0, 3, 0, 1, 0, 0]);
    jpeg.extend_from_slice(&[0x44, 0x4f, 255, 217]);
    std::fs::write(path, jpeg).unwrap();
    for site in ["lossless plane", "lossless differences", "lossless interleave", "packed output"] {
        jpeg_decoder::allocation_probe::FAIL.set(Some((site, 0)));
        DECODES.set(0);
        let error = decode_full_rgb_preparing(&shot, Arc::new(AtomicBool::new(false)), || {}).unwrap_err();
        assert_eq!(error.downcast::<DecodeError>().unwrap(), DecodeError::Oom);
        assert_eq!(DECODES.get(), 1);
    }
    assert_eq!(decode_full_rgb(&shot).unwrap(), (vec![129, 127, 129, 128, 128, 128], 2, 1));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn jpeg_colour_refusal_is_distinct_from_an_untagged_picture() {
    use falcon_color::Gamut;
    use crate::jpeg_allocation_probe::METADATA_SIZE;
    let shot = generated("colour-tag");
    let path = shot.jpg.as_deref().unwrap();
    assert_eq!(try_shot_source_gamut(&shot).unwrap(), Gamut::Srgb);
    let profile = falcon_color::icc_bytes_for_gamut(Gamut::DisplayP3).unwrap();
    std::fs::write(path, encode_jpeg(&[75; 8*8*3], 8, 8, 85, Some(&profile)).unwrap()).unwrap();
    for size in [JPEG_COLOUR_CAP, profile.len(), icc_description(&profile).unwrap().len()] {
        METADATA_SIZE.set(Some(size));
        let result = try_shot_source_gamut(&shot);
        assert_eq!(METADATA_SIZE.take(), None);
        assert!(result.is_err_and(|e| is_oom(&e)));
        assert_eq!(try_shot_source_gamut(&shot).unwrap(), Gamut::DisplayP3);
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn round279_progressive_one_read_and_stop() {
    use jpeg_encoder::{ColorType, Encoder};
    let shot = generated("dc279");
    let path = shot.jpg.as_ref().unwrap();
    let mut bytes = Vec::new();
    let mut enc = Encoder::new(&mut bytes, 92);
    enc.set_progressive_scans(4);
    let mut seed = 17u32;
    let rgb: Vec<_> = (0..2048 * 1024 * 3)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 24) as u8
        })
        .collect();
    enc.encode(&rgb, 2048, 1024, ColorType::Rgb).unwrap();
    std::fs::write(path, &bytes).unwrap();
    let proper = browse_frame_rgba(&shot, 512, true, Lane::Fast).unwrap();
    for (cap, cancel) in [(2048, false), (2047, false), (2047, true)] {
        let stop = Arc::new(AtomicBool::new(false));
        let mut early = None;
        let input = admission::Input::open(&shot).unwrap().unwrap();
        BYTES.set(input.head.prefix.len() as u64);
        DECODES.set(0);
        let answer = admission::with_room(512 << 20, || {
            let account = admission::account();
            let answer = admission::run(path, Some(input), stop.clone(), || {
                first_picture::browse(&shot, 512, true, cap, |source, frame| {
                    assert_eq!(source, (2048, 1024));
                    assert_eq!((frame.w, frame.h), (256, 128));
                    assert!(account.held_bytes() > 0);
                    assert!(early.replace(BYTES.get()).is_none());
                    stop.store(cancel, std::sync::atomic::Ordering::Release);
                })
            });
            assert_eq!(account.held_bytes(), 0);
            answer
        });
        assert_eq!(DECODES.get(), 1);
        eprintln!(
            "JPEG cap {cap}, stopped {cancel}, first {early:?}, total {}, length {}",
            BYTES.get(),
            bytes.len()
        );
        if cap == 2048 {
            assert_eq!(early, None);
        } else {
            assert!(early.expect("DC picture") * 4 <= bytes.len() as u64);
        }
        if cancel {
            assert!(answer.is_err() || answer.unwrap().is_none());
            assert_eq!(BYTES.get(), early.unwrap());
        } else {
            assert_eq!(BYTES.get(), bytes.len() as u64);
            assert!(answer.unwrap().unwrap().rgba == proper.rgba);
        }
    }
    std::fs::remove_file(path).unwrap();
}

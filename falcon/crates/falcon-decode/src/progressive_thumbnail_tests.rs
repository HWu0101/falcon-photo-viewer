use super::{alloc_probe, decode_jpeg, decode_jpeg_mode, finish_fast_rgba, roll_thumb::COMPACT_RUNS};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};

fn generated(color: ColorType, sampling: SamplingFactor, scans: u8) -> Vec<u8> {
    let channels = match color {
        ColorType::Luma => 1,
        ColorType::Cmyk => 4,
        _ => 3,
    };
    let (w, h) = (513u16, 257u16);
    let mut bits = 54u32;
    let pixels: Vec<_> = (0..usize::from(w) * usize::from(h) * channels)
        .map(|_| {
            bits = bits.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (bits >> 24) as u8
        })
        .collect();
    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(&mut bytes, 86);
    encoder.set_sampling_factor(sampling);
    encoder.set_progressive_scans(scans);
    encoder.set_restart_interval(7);
    encoder.encode(&pixels, w, h, color).unwrap();
    bytes
}

fn segment(out: &mut Vec<u8>, marker: u8, payload: &[u8]) {
    out.extend_from_slice(&[255, marker]);
    out.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(payload);
}

// Two grayscale blocks with one DC and two AC coefficient planes. The final DC bit
// changes an actual output pixel. The second AC scan includes sign, insertion and correction.
fn refinements(dc_last: bool, ac_refinement: u8) -> Vec<u8> {
    let mut out = vec![255, 216];
    let mut quant = vec![17; 65];
    quant[0] = 0;
    segment(&mut out, 219, &quant);
    segment(&mut out, 194, &[8, 0, 8, 0, 16, 1, 1, 17, 0]);
    // DC: category 1 = 0. AC: new value = 0, EOB = 10, invalid refinement size 2 = 110.
    let mut tables = vec![0, 1];
    tables.extend_from_slice(&[0; 15]);
    tables.extend_from_slice(&[1, 16, 1, 1, 1]);
    tables.extend_from_slice(&[0; 13]);
    tables.extend_from_slice(&[1, 0, 2]);
    segment(&mut out, 196, &tables);
    let mut scan = |start, end, approx, entropy: &[u8]| {
        segment(&mut out, 218, &[1, 1, 0, start, end, approx]);
        out.extend_from_slice(entropy);
    };
    scan(0, 0, 1, &[0b0101_1111]);
    if !dc_last {
        scan(0, 0, 16, &[0b1011_1111]);
    }
    scan(1, 63, 1, &[0b0110_0110]);
    scan(1, 63, 16, &[ac_refinement]);
    if dc_last {
        scan(0, 0, 16, &[0b1011_1111]);
    }
    out.extend_from_slice(&[255, 217]);
    out
}

fn same_result(input: &[u8], target: u32) -> Result<Vec<u8>, String> {
    let finished = |result: anyhow::Result<(Vec<u8>, u32, u32)>| {
        result
            .and_then(|(rgb, w, h)| finish_fast_rgba(rgb, w, h, target))
            .map_err(|err| err.to_string())
    };
    let old = finished(decode_jpeg(input, Some(target)));
    let new = finished(decode_jpeg_mode(input, Some(target), true));
    assert!(old == new, "different thumbnail or decode error");
    new.map(|(rgba, _, _)| rgba)
}

#[test]
fn progressive_thumbnail_matches_spectral_scripts_sampling_and_restart_errors() {
    for (color, sampling, scans) in [
        (ColorType::Luma, SamplingFactor::R_4_4_4, 3),
        (ColorType::Rgb, SamplingFactor::R_4_4_4, 4),
        (ColorType::Rgb, SamplingFactor::R_4_2_2, 5),
        (ColorType::Rgb, SamplingFactor::R_4_2_0, 7),
        (ColorType::Cmyk, SamplingFactor::R_4_4_4, 3),
    ] {
        let source = generated(color, sampling, scans);
        same_result(&source, 32).unwrap();
        same_result(&source, 128).unwrap();
        let mut damaged = source.clone();
        let restart = damaged
            .windows(2)
            .rposition(|v| v[0] == 255 && (208..=215).contains(&v[1]))
            .unwrap();
        damaged[restart + 1] = 208 + (damaged[restart + 1] - 208 + 1) % 8;
        assert!(same_result(&damaged, 32).unwrap_err().contains("RST"));
        assert!(same_result(&source[..restart], 32).is_err());
    }
}

#[test]
fn progressive_thumbnail_preserves_dc_refinements_and_rejects_bad_ac() {
    for dc_last in [false, true] {
        let good = refinements(dc_last, 0b0111_0101);
        let rgba = same_result(&good, 2).unwrap();
        assert_ne!(rgba[0], rgba[4]);
        let mut no_dc_bit = good.clone();
        let dc = no_dc_bit
            .windows(10)
            .position(|s| s == [255, 218, 0, 8, 1, 1, 0, 0, 0, 16])
            .unwrap();
        no_dc_bit[dc + 10] = 0b0011_1111;
        assert_ne!(same_result(&no_dc_bit, 2).unwrap(), rgba);
        let bad = refinements(dc_last, 0b1101_1111);
        assert!(same_result(&bad, 2)
            .unwrap_err()
            .contains("unexpected huffman code"));
        // A repeated initial scan is accepted by the ordinary reader. The compact reader
        // declines this script and the original bytes must still produce its picture.
        let mut repeated = good[..good.len() - 2].to_vec();
        let initial = good
            .windows(10)
            .position(|s| s == [255, 218, 0, 8, 1, 1, 0, 0, 0, 1])
            .unwrap();
        repeated.extend_from_slice(&good[initial..initial + 11]);
        repeated.extend_from_slice(&[255, 217]);
        same_result(&repeated, 2).unwrap();
        let mut twelve_bit = good;
        let sof = twelve_bit.windows(2).position(|s| s == [255, 194]).unwrap();
        twelve_bit[sof + 4] = 12;
        assert!(same_result(&twelve_bit, 2).is_err());
    }
}

#[test]
fn progressive_thumbnail_uses_compact_blocks_only_at_the_one_eighth_stop() {
    let source = generated(ColorType::Rgb, SamplingFactor::R_4_2_0, 4);
    for (request, compact) in [(32, true), (128, false)] {
        let (old, full_peak) =
            alloc_probe::measure(|| decode_jpeg(&source, Some(request)).unwrap());
        let (new, thumb_peak) =
            alloc_probe::measure(|| decode_jpeg_mode(&source, Some(request), true).unwrap());
        assert!(old == new);
        if compact {
            assert!(
                thumb_peak < full_peak / 2,
                "ordinary {full_peak}, thumbnail {thumb_peak}"
            );
        } else {
            let mut decoder = jpeg_decoder::Decoder::new(std::io::Cursor::new(&source));
            decoder.scale(request as u16, request as u16).unwrap();
            assert!(decoder.try_decode_progressive_thumbnail().is_none());
        }
    }
}

#[test]
fn live_thumbnail_keeps_ordinary_recovery_and_refusals() {
    use crate::{head, roll_thumb::ThumbnailReader, Shot, SrcKind};
    let serial = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!("falcon-prog-recovery-{}-{serial}.jpg", std::process::id()));
    let shot = Shot { id: 0, name: String::new(), has_raw: false, has_jpg: true, raw: None,
        jpg: Some(path.clone()), kind: SrcKind::Jpeg, sniffed: None, cloud_placeholder: false };
    let good = refinements(false, 0b0111_0101);
    let initial = good.windows(10).position(|s| s == [255, 218, 0, 8, 1, 1, 0, 0, 0, 1]).unwrap();
    let mut repeated = good[..good.len() - 2].to_vec();
    repeated.extend_from_slice(&good[initial..initial + 11]);
    repeated.extend_from_slice(&[255, 217]);
    let mut twelve = good.clone();
    let sof = twelve.windows(2).position(|s| s == [255, 194]).unwrap();
    twelve[sof + 4] = 12;
    let mut restart = generated(ColorType::Rgb, SamplingFactor::R_4_2_0, 4);
    let pos = restart.windows(2).rposition(|s| s[0] == 255 && (208..=215).contains(&s[1])).unwrap();
    let truncated = restart[..pos].to_vec();
    restart[pos + 1] = 208 + (restart[pos + 1] - 208 + 1) % 8;
    for (source, target, accepted) in [
        (repeated, 2, Some(true)), (refinements(false, 0b1101_1111), 2, Some(false)),
        (twelve, 2, Some(false)), (restart, 32, Some(false)), (truncated, 32, None),
        (generated(ColorType::Rgb, SamplingFactor::R_4_2_0, 5), 128, Some(true)),
    ] {
        std::fs::write(&path, source).unwrap();
        let facts = head::read_file_facts(&path, head::FileRole::Finished);
        let read = |reader: ThumbnailReader| reader.covering_from_file(&shot, &facts, None, true, target)
            .map(|f| (f.w, f.h, f.gamut, f.rgba)).map_err(|e| e.to_string());
        let ordinary = read(ThumbnailReader::ORDINARY);
        if let Some(accepted) = accepted { assert_eq!(ordinary.is_ok(), accepted); }
        assert!(ordinary == read(ThumbnailReader { compact: true }),
            "the live covering entry must preserve the ordinary pixels or refusal");
    }
    std::fs::remove_file(path).unwrap();
}
#[test]
fn progressive_thumbnail_single_output_matches_both_views_in_source_colour_and_rotation() {
    use crate::{head, roll_thumb, Lane, Shot, SrcKind};
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    let mut picture = vec![255, 216];
    // One little-endian IFD containing only the SHORT Orientation value 6.
    segment(
        &mut picture,
        225,
        b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0",
    );
    let gamut = falcon_color::Gamut::AdobeRgb;
    let mut profile = b"ICC_PROFILE\0\x01\x01".to_vec();
    profile.extend_from_slice(&falcon_color::icc_bytes_for_gamut(gamut).unwrap());
    segment(&mut picture, 226, &profile);
    picture.extend_from_slice(&generated(ColorType::Rgb, SamplingFactor::R_4_2_0, 5)[2..]);

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir()
        .join(format!("falcon-progressive-{}-{nonce}", std::process::id()))
        .with_extension("jpeg");
    fs::write(&path, &picture).unwrap();
    let shot = Shot {
        id: 0,
        name: String::new(),
        has_jpg: true,
        has_raw: false,
        kind: SrcKind::Jpeg,
        sniffed: None,
        jpg: Some(path.clone()),
        raw: None,
        cloud_placeholder: false,
    };
    let expected = crate::browse_frame_rgba(&shot, 32, true, Lane::Thumb).unwrap();
    let mut file = fs::File::open(&path).unwrap();
    let head = head::finished_preview_head(&shot, &mut file).unwrap();
    assert!(head.facts.embedded.is_empty());
    let facts = head.facts.clone();
    let before = COMPACT_RUNS.get();
    let single = roll_thumb::single_finished_jpeg_thumbnail(&shot, 32).unwrap();
    assert_eq!(
        COMPACT_RUNS.get(),
        before + 1,
        "eligible main uses compact entropy"
    );
    let (photo, orientation) = head
        .original_jpeg_thumb(&shot, &mut file, 32, true)
        .unwrap()
        .unwrap();
    let mut library = Vec::new();
    roll_thumb::decode(&shot, &facts, 32, |covering, frame| {
        library.push((covering, frame));
        true
    })
    .unwrap();
    drop(file);
    fs::remove_file(path).unwrap();
    assert_eq!(
        (photo.w, photo.h, photo.gamut, orientation),
        (expected.w, expected.h, gamut, Some(6))
    );
    assert_eq!(photo.rgba, expected.rgba);
    assert_eq!(library.len(), 1);
    let (covering, tile) = library.pop().unwrap();
    assert!(covering);
    let turns = crate::orientation_to_turns(6);
    let (rgba, w, h) = crate::rotate_rgba(&expected.rgba, expected.w, expected.h, turns);
    assert_eq!((tile.w, tile.h, tile.gamut), (w, h, gamut));
    assert_eq!(tile.rgba, rgba);
    assert_eq!(
        (single.w, single.h, single.gamut),
        (tile.w, tile.h, tile.gamut)
    );
    assert_eq!(single.rgba, tile.rgba);
}

#[test]
fn single_jpeg_thumbnail_uses_trusted_cover_without_decoding_the_progressive_main() {
    use crate::{head, roll_thumb, Shot, SrcKind};
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    let preview = crate::encode_jpeg_rgb(&[20, 60, 180].repeat(96 * 48), 96, 48, 90).unwrap();
    // IFD0 has no entries and points to IFD1 at 14. The two IFD1 entries locate the JPEG at 44.
    let mut tiff = b"II*\0\x08\0\0\0\0\0\x0e\0\0\0\x02\0".to_vec();
    for (tag, value) in [(0x0201u16, 44u32), (0x0202, preview.len() as u32)] {
        tiff.extend_from_slice(&tag.to_le_bytes());
        tiff.extend_from_slice(&[4, 0, 1, 0, 0, 0]);
        tiff.extend_from_slice(&value.to_le_bytes());
    }
    tiff.extend_from_slice(&[0; 4]);
    tiff.extend(preview);
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend(tiff);
    let mut picture = vec![255, 216];
    segment(&mut picture, 225, &app1);
    picture.extend_from_slice(&generated(ColorType::Rgb, SamplingFactor::R_4_2_0, 5)[2..]);

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir()
        .join(format!(
            "falcon-progressive-cover-{}-{nonce}",
            std::process::id()
        ))
        .with_extension("jpeg");
    fs::write(&path, &picture).unwrap();
    let shot = Shot {
        id: 0,
        name: String::new(),
        has_jpg: true,
        has_raw: false,
        kind: SrcKind::Jpeg,
        sniffed: None,
        jpg: Some(path.clone()),
        raw: None,
        cloud_placeholder: false,
    };
    let mut file = fs::File::open(&path).unwrap();
    let probe = head::finished_preview_head(&shot, &mut file).unwrap();
    let expected = roll_thumb::shared_preview(&mut file, &probe.facts, 32, None).unwrap();
    let before = COMPACT_RUNS.get();
    let actual = roll_thumb::single_finished_jpeg_thumbnail(&shot, 32).unwrap();
    let tile = roll_thumb::ThumbnailReader { compact: true }
        .covering_from_file(&shot, &probe.facts, None, true, 32).unwrap();
    assert!(tile.rgba == expected.rgba);
    assert_eq!(tile.gamut, expected.gamut);
    drop(file);
    fs::remove_file(path).unwrap();
    assert_eq!(
        COMPACT_RUNS.get(),
        before,
        "covering preview must bypass compact main entropy"
    );
    assert_eq!(
        (actual.w, actual.h, actual.gamut),
        (expected.w, expected.h, expected.gamut)
    );
    assert!(
        actual.rgba == expected.rgba,
        "single output must be the trusted preview"
    );
}

// A repeated DC scan legitimately retries with full coefficients. Memory pressure at
// either representation must end the request exactly where it occurred.
#[test]
fn progressive_thumbnail_propagates_coefficient_pressure() {
    use crate::{jpeg_stream_tests::{self, DECODES}, roll_thumb::ThumbnailReader, DecodeError};
    use jpeg_decoder::allocation_probe::{FAIL, PARALLEL};
    let good = refinements(false, 0b0111_0101);
    let initial = good.windows(10).position(|s| s == [255,218,0,8,1,1,0,0,0,1]).unwrap();
    let mut repeated = good[..good.len()-2].to_vec();
    repeated.extend_from_slice(&good[initial..initial+11]);
    repeated.extend_from_slice(&[255,217]);

    let shot = jpeg_stream_tests::generated("decoder-repeated-dc");
    let path = shot.jpg.as_ref().unwrap();
    std::fs::write(path, repeated).unwrap();
    let facts = crate::head::read_file_facts(path, crate::head::FileRole::Finished);
    let read = || ThumbnailReader { compact: true }.covering_from_file(&shot, &facts, None, true, 2);
    for parallel in [false, true] {
        PARALLEL.set(Some(parallel));
        for (site, attempts) in [("compact mask", 1), ("compact DC", 1), ("progressive coefficients", 2)] {
            FAIL.set(Some((site, 0)));
            DECODES.set(0);
            let error = read().err().expect("the injected reservation must stop the thumbnail");
            assert_eq!(FAIL.get(), None);
            assert_eq!(error.downcast::<DecodeError>().unwrap(), DecodeError::Oom);
            assert_eq!(DECODES.get(), attempts);
        }
    }
    PARALLEL.set(None);
    assert!(read().is_ok());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn unfinished_progressive_row_failure_joins_outstanding_work() {
    use jpeg_decoder::allocation_probe::{FAIL, PARALLEL};
    let mut jpeg = generated(ColorType::Rgb, SamplingFactor::R_4_2_0, 4);
    let scan = jpeg.windows(2).enumerate().filter(|(_, bytes)| *bytes == [255,218]).nth(1).unwrap().0;
    jpeg.truncate(scan);
    jpeg.extend_from_slice(&[255,217]);
    // EOI after the DC scan renders the unfinished components in batches. Refuse the
    // second row after the first has been handed to the worker.
    for parallel in [false, true] {
        PARALLEL.set(Some(parallel));
        FAIL.set(Some(("coefficient row", 1)));
        assert!(crate::decode::is_oom(&decode_jpeg(&jpeg, Some(32)).unwrap_err()));
        assert_eq!(FAIL.get(), None);
        assert!(decode_jpeg(&jpeg, Some(32)).is_ok());
    }
    PARALLEL.set(None);
}

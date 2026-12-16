//! Cold Library base and covering fit from the same source rows.
use super::*;
use falcon_decode::{SrcKind, WHOLE_DECODES};

/// A generated 1200 x 800 PNG with detail in every direction (a shrink that differed by one filter tap would show).
fn png(base: &Path) -> Shot {
    std::fs::create_dir_all(base).unwrap();
    let path = base.join("P_0001.png");
    let (w, h) = (1200u32, 800u32);
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            data.extend_from_slice(&[((x * 7) ^ (y * 13)) as u8, ((x + y) * 3) as u8, ((x * y) >> 5) as u8]);
        }
    }
    let mut enc = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&path).unwrap()), w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().unwrap();
    writer.write_image_data(&data).unwrap();
    writer.finish().unwrap();
    Shot {
        id: 0,
        name: "P_0001".into(),
        has_raw: false,
        has_jpg: true,
        raw: None,
        jpg: Some(path),
        kind: SrcKind::Png,
        cloud_placeholder: false,
        sniffed: None,
    }
}

/// Compare the paired reductions to independent requests through both real readers.
#[test]
fn a_large_png_tile_decodes_its_picture_once_for_both_sizes() {
    let base = std::env::temp_dir().join(format!("falcon_png3_once_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let shot = png(&base);
    check_pair(&shot, false);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn round274_a_library_tiff_tile_reduces_both_sizes() {
    let base = std::env::temp_dir().join(format!("falcon-tile-274-{}", std::process::id()));
    std::fs::create_dir_all(&base).unwrap();
    falcon_decode::huge_tiff::write(&base.join("tile.tif"), true, (4096,3072), 0);
    let shot = falcon_decode::scan_folder(&base).unwrap().remove(0);
    check_pair(&shot, true);
    std::fs::remove_dir_all(base).unwrap();
}

fn check_pair(shot: &Shot, tiff: bool) {
    let path = shot.jpg.clone().unwrap();
    let facts = falcon_decode::head::read_file_facts(&path, FileRole::Finished);
    assert!(Tier::Large.side() > crate::THUMB_DIM, "a tile above 256 px");
    let target = TileSource { shot, tier: Tier::Large, output: Gamut::Srgb, auto: true, turns: 0,
        base_ready: false, coverage: CoverSize::Long(Tier::Large.side()) };
    let sources = crate::shared_thumb::Sources::default();
    let mut published = Vec::new();
    let before = WHOLE_DECODES.get();
    let strips = falcon_decode::admission::STRIPS.get();
    let rows = falcon_decode::still_rows::ROW_READS.get();
    decode_tile(&target, &sources, &facts, None, &mut |state, frame, tier, _| {
        published.push((state, tier, frame));
        true
    }).unwrap();
    if tiff {
        assert_eq!(falcon_decode::admission::STRIPS.get() - strips, 24);
    } else {
        assert_eq!(falcon_decode::still_rows::ROW_READS.get() - rows, 1, "one row pass for both sizes");
    }
    assert_eq!(WHOLE_DECODES.get() - before, 0, "no retained whole page");
    assert_eq!(published.iter().map(|(s, t, _)| (*s, *t)).collect::<Vec<_>>(),
        [(State::Soft, Tier::Medium), (State::Sharp, Tier::Large)], "the base first, then the larger size");

    // The same pixels as before: the base as an independent 256 px read, the larger size as a second decode.
    let base_frame = roll_thumb::ThumbnailReader::ORDINARY.main_image(shot, crate::THUMB_DIM, falcon_decode::Lane::Thumb).unwrap();
    let got = &published[0].2;
    assert_eq!((got.w, got.h), (base_frame.w, base_frame.h));
    assert!(got.rgba == base_frame.rgba, "the 256 base, bit for bit");
    let larger = roll_thumb::ThumbnailReader::ORDINARY
        .covering_sized_from_file(shot, &facts, None, true, CoverSize::Long(Tier::Large.side())).unwrap();
    let got = &published[1].2;
    assert_eq!((got.w, got.h), (larger.w, larger.h), "the larger size, bit for bit");
    assert!(got.rgba == larger.rgba, "the larger size, bit for bit");
}

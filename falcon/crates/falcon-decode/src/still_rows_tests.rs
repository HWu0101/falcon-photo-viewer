use crate::*;
use std::{fs::File, path::PathBuf};

const W: u32 = 4097;
const H: u32 = 513;
struct Sample(PathBuf);
impl Sample {
    fn new(ext: &str) -> Self {
        let dir = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("huge-samples");
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir.join(format!(
            "269-{}-{:?}.{ext}",
            std::process::id(),
            std::thread::current().id()
        )))
    }
    fn shot(&self, kind: SrcKind) -> Shot {
        Shot {
            kind,
            ..tiff_band_pixels_tests::shot(&self.0)
        }
    }
    fn compare(&self, kind: SrcKind) -> Result<()> {
        let shot = self.shot(kind);
        let (px, w, h) = whole_source_keep(&shot, Keep::NONE)?.unwrap();
        let full = px.into_rgb8()?;
        if kind != SrcKind::Webp {
            let facts = head::read_file_facts(&self.0, head::FileRole::Finished);
            let mut target = admission::Target::thumbnail(512);
            target.keep = true;
            let cost = target.cost(&facts, self.0.metadata()?.len());
            let mut charged = 0;
            let pair = still_rows::scaled(&self.0, kind, [256, 512], |n| { charged = n; true })?.unwrap();
            assert_eq!(cost.peak, charged as u64, "Library price for {kind:?}");
            for (picture, long) in pair.into_iter().zip([256, 512]) {
                let expected = resize_rgb8_ref(&full, w, h, long)?;
                assert_eq!(picture.size, (expected.1, expected.2));
                assert!(picture.rgb == expected.0);
            }
        }
        for long in [256, 1920, 2048] {
            let expected = resize_rgb8_ref(&full, w, h, long)?;
            WHOLE_DECODES.set(0);
            let ((result, copies), peak) = alloc_probe::measure(|| {
                alloc_probe::count_size(full.len(), || {
                    decode_checked_keep(&shot, Some(long), Keep::NONE)
                })
            });
            let (px, x, y) = result?;
            assert_eq!(copies, 0, "second whole RGB copy");
            let mut bound = 0;
            assert!(still_rows::scaled(&self.0, kind, [long], |bytes| {
                bound = bytes;
                false
            })
            .is_err_and(|e| decode::is_oom(&e)));
            eprintln!(
                "{kind:?} {long}: peak {peak} estimate {bound}, RGB {}",
                full.len()
            );
            if kind != SrcKind::Webp {
                assert!(peak <= bound, "{peak} > {bound}");
                assert!(peak < full.len() / 3 + expected.0.len());
            }
            let rgb = px.into_rgb8()?;
            assert_eq!((x, y), (expected.1, expected.2));
            assert!(rgb == expected.0, "{kind:?} {long}");
            assert_eq!(WHOLE_DECODES.get(), 0, "whole {kind:?} {long}");
        }
        // Count the reducer sites so the second injection hits the adapter
        // itself, after the target and its filter tables have been reserved.
        let mut reducer = streaming_rgb8::Reducer::new((w, h))?;
        let stop = std::sync::atomic::AtomicBool::new(false);
        streaming_rgb8::FAILURE.set(Some(usize::MAX));
        reducer.subscribe(long_fit(w, h, 256).unwrap(), &stop)?;
        let sites = usize::MAX - streaming_rgb8::FAILURE.take().unwrap();
        for site in [0, sites] {
            streaming_rgb8::FAILURE.set(Some(site));
            assert!(decode_checked_keep(&shot, Some(256), Keep::NONE)
                .is_err_and(|e| decode::is_oom(&e)));
            assert_eq!(streaming_rgb8::FAILURE.take(), None);
        }
        Ok(())
    }
}
impl Drop for Sample {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn pattern() -> Vec<u8> {
    (0..W * H)
        .flat_map(|i| {
            let (x, y) = (i % W, i / W);
            [
                if x == 0 || x == W - 1 || y == 0 || y == H - 1 {
                    255
                } else {
                    (x % 2 * 129) as u8
                },
                (y * 31) as u8,
                (x ^ y) as u8,
                (x + y) as u8,
            ]
        })
        .collect()
}
#[test]
fn png_rows() -> Result<()> {
    let f = Sample::new("png");
    let mut enc = png::Encoder::new(File::create(&f.0)?, W, H);
    enc.set_color(png::ColorType::Rgba);
    enc.write_header()?.write_image_data(&pattern())?;
    f.compare(SrcKind::Png)
}
#[test]
fn bmp_rows() -> Result<()> {
    let f = Sample::new("bmp");
    image::codecs::bmp::BmpEncoder::new(&mut File::create(&f.0)?).encode(
        &pattern(),
        W,
        H,
        image::ExtendedColorType::Rgba8,
    )?;
    f.compare(SrcKind::Bmp)
}
#[test]
fn gif_rows() -> Result<()> {
    let f = Sample::new("gif");
    {
        let mut enc = gif::Encoder::new(
            File::create(&f.0)?,
            W as u16,
            H as u16,
            &[0, 0, 0, 255, 10, 50],
        )?;
        let mut frame = gif::Frame {
            width: 511,
            height: 255,
            left: 123,
            top: 45,
            transparent: Some(0),
            buffer: (0..511 * 255)
                .map(|i| (i % 2) as u8)
                .collect::<Vec<_>>()
                .into(),
            ..Default::default()
        };
        enc.write_frame(&frame)?;
        frame.left = 0;
        enc.write_frame(&frame)?;
    }
    let GifPlayback::InMemory(anim) = decode_gif_animation(&f.0)? else {
        panic!()
    };
    assert!(anim.frames[0].rgba != anim.frames[1].rgba);
    f.compare(SrcKind::Gif)
}
#[test]
fn webp_rows() -> Result<()> {
    let f = Sample::new("webp");
    image_webp::WebPEncoder::new(File::create(&f.0)?).encode(
        &pattern(),
        W,
        H,
        image_webp::ColorType::Rgba8,
    )?;
    f.compare(SrcKind::Webp)
}

// Small controls still have enough rows to make the streamed pass cheaper.
fn control(f: &Sample, kind: SrcKind, whole: bool) -> Result<()> {
    let shot = f.shot(kind);
    let (px, w, h) = whole_source_keep(&shot, Keep::NONE)?.unwrap();
    let expected = resize_rgb8_ref(&px.into_rgb8()?, w, h, 97)?;
    WHOLE_DECODES.set(0);
    let (got, x, y) = decode_checked_keep(&shot, Some(97), Keep::NONE)?;
    assert_eq!((x, y), (expected.1, expected.2));
    assert!(got.into_rgb8()? == expected.0, "{kind:?} bytes");
    assert_eq!(WHOLE_DECODES.get(), usize::from(whole));
    Ok(())
}

#[test]
fn png_samples_and_apng() -> Result<()> {
    use png::{BitDepth::*, ColorType::*};
    let f = Sample::new("png");
    for (color, depth) in [
        (Indexed, Two),
        (Grayscale, One),
        (GrayscaleAlpha, Sixteen),
        (Rgb, Eight),
        (Rgba, Sixteen),
    ] {
        let (w, h) = (1025, 513);
        let mut enc = png::Encoder::new(File::create(&f.0)?, w, h);
        enc.set_color(color);
        enc.set_depth(depth);
        if color == Indexed {
            enc.set_palette(vec![0, 12, 32, 64, 88, 55, 33, 210, 56, 128, 241, 23]);
            enc.set_trns(vec![0, 255, 127, 63]);
        }
        let pitch = (w as usize * color.samples() * depth as usize).div_ceil(8);
        let samples = (0..pitch * h as usize)
            .map(|i| (i * 59) as u8)
            .collect::<Vec<_>>();
        enc.write_header()?.write_image_data(&samples)?;
        control(&f, SrcKind::Png, false)?;
    }
    for separate in [false, true] {
        let mut enc = png::Encoder::new(File::create(&f.0)?, 1025, 513);
        enc.set_animated(2, 0)?;
        enc.set_sep_def_img(separate)?;
        let mut writer = enc.write_header()?;
        for i in 0..2 + usize::from(separate) {
            writer.write_image_data(&vec![i as u8 * 77; 1025 * 513])?;
        }
        writer.finish()?;
        control(&f, SrcKind::Png, true)?;
    }
    Ok(())
}

#[test]
fn png_adam7_and_small_stay_whole() -> Result<()> {
    // Constant greys with filter None, one filter byte per pass row.
    let f = Sample::new("png");
    for (w, h, adam) in [(101u32, 15u32, false), (1025, 513, true)] {
        write_png_passes(&f,w,h,adam)?;
        control(&f, SrcKind::Png, true)?;
    }
    Ok(())
}

#[test]
fn bmp_storage_rows_and_rle() -> Result<()> {
    let f = Sample::new("bmp");
    for (depth, compression) in [
        (1, 0),
        (2, 0),
        (4, 0),
        (8, 0),
        (16, 0),
        (24, 0),
        (32, 0),
        (16, 3),
        (32, 3),
        (4, 2),
        (8, 1),
    ] {
        for top in [false, true] {
            if top && matches!(compression, 1 | 2) {
                continue;
            }
            let (w, h) = (513usize, 213usize);
            let colors = if depth <= 8 { 1 << depth } else { 0 };
            let offset = 14 + 56 + colors * 4;
            let mut data = vec![0; offset];
            data[..2].copy_from_slice(b"BM");
            for (at, n) in [
                (10, offset as u32),
                (14, 56),
                (18, w as u32),
                (22, if top { (-(h as i32)) as u32 } else { h as u32 }),
                (26, 1 | (depth << 16)),
                (30, compression),
            ] {
                data[at..at + 4].copy_from_slice(&n.to_le_bytes());
            }
            if compression == 3 {
                let masks = if depth == 16 {
                    [0xf800u32, 0x7e0, 31, 0]
                } else {
                    [0x3ff00000, 0xffc00, 0x3ff, 0xc0000000]
                };
                for (out, mask) in data[54..70].chunks_exact_mut(4).zip(masks) {
                    out.copy_from_slice(&mask.to_le_bytes());
                }
            }
            for (i, b) in data[70..].iter_mut().enumerate() {
                *b = (i * 17) as u8;
            }
            if matches!(compression, 1 | 2) {
                for _ in 0..h {
                    data.extend([255, 1, 255, 3, 3, 5, 0, 0]);
                }
                data.extend([0, 1]);
            } else {
                data.extend(
                    (0..(w * depth as usize).div_ceil(32) * 4 * h).map(|i| (i * 37 + i / 11) as u8),
                );
            }
            let len = data.len() as u32;
            data[2..6].copy_from_slice(&len.to_le_bytes());
            std::fs::write(&f.0, data)?;
            control(&f, SrcKind::Bmp, matches!(compression, 1 | 2))?;
        }
    }
    Ok(())
}
#[test]
fn gif_interlaced_first_stays_whole() -> Result<()> {
    let f = Sample::new("gif");
    {
        let mut enc = gif::Encoder::new(File::create(&f.0)?, 1025, 513, &[0, 0, 0, 255, 10, 50])?;
        enc.write_frame(&gif::Frame {
            width: 127,
            height: 63,
            interlaced: true,
            left: 100,
            top: 33,
            buffer: vec![1; 127 * 63].into(),
            ..Default::default()
        })?;
    }
    control(&f, SrcKind::Gif, true)
}
#[test]
fn webp_shared_sizes() -> Result<()> {
    let f = Sample::new("webp");
    let (w, h) = (1025, 513);
    for alpha in [false, true] {
        let channels = if alpha { 4 } else { 3 };
        let color = if alpha {
            image_webp::ColorType::Rgba8
        } else {
            image_webp::ColorType::Rgb8
        };
        let data = (0..w * h * channels)
            .map(|i| (i * 13) as u8)
            .collect::<Vec<_>>();
        image_webp::WebPEncoder::new(File::create(&f.0)?).encode(&data, w, h, color)?;
        let full = decode_webp_rgb(&f.0, Keep::NONE)?.0.into_rgb8()?;
        still_rows::WEBP_READS.set(0);
        let (out, copies) = alloc_probe::count_size(full.len(), || {
            still_rows::scaled(&f.0, SrcKind::Webp, [256, 512], |_| true)
        });
        assert_eq!(copies, usize::from(!alpha));
        assert_eq!(still_rows::WEBP_READS.get(), 1);
        let shot = f.shot(SrcKind::Webp);
        let mut kept = None;
        WHOLE_DECODES.set(0);
        let (base, allocations) = alloc_probe::count_size(full.len(), || {
            browse_frame_keeping(&shot, 256, Lane::Thumb, false, &mut kept)
        });
        assert_eq!(allocations, usize::from(!alpha));
        let frames = [
            base?.unwrap(),
            kept_frame(kept.as_ref(), &shot, 512).unwrap()?,
        ];
        assert_eq!(WHOLE_DECODES.get(), 1);
        for ((p, long), frame) in out?.unwrap().into_iter().zip([256, 512]).zip(frames) {
            let (rgb, x, y) = resize_rgb8_ref(&full, w, h, long)?;
            assert!(p.rgb == rgb);
            assert!(frame.rgba == finish_fast_rgba_timed(rgb, x, y, long)?.0);
        }
    }
    Ok(())
}

#[test]
fn webp_offset_animation_uses_first_composite() -> Result<()> {
    fn chunk(dst: &mut Vec<u8>, tag: &[u8; 4], body: &[u8]) {
        dst.extend(tag);
        dst.extend((body.len() as u32).to_le_bytes());
        dst.extend(body);
        if body.len() % 2 == 1 {
            dst.push(0);
        }
    }
    let f = Sample::new("webp");
    let mut riff = b"WEBP".to_vec();
    // VP8X flags for alpha + animation, 1025 by 513 canvas.
    chunk(&mut riff, b"VP8X", &[18, 0, 0, 0, 0, 4, 0, 0, 2, 0]);
    chunk(&mut riff, b"ANIM", &[0; 6]);
    for value in [43, 219] {
        let mut frame = vec![10, 0, 0, 15, 0, 0, 63, 0, 0, 31, 0, 0, 100, 0, 0, 0];
        let mut encoded = Vec::new();
        image_webp::WebPEncoder::new(&mut encoded).encode(
            &[value, 57, 126, 140].repeat(64 * 32),
            64,
            32,
            image_webp::ColorType::Rgba8,
        )?;
        frame.extend_from_slice(&encoded[12..]);
        chunk(&mut riff, b"ANMF", &frame);
    }
    let mut bytes = Vec::new();
    chunk(&mut bytes, b"RIFF", &riff);
    std::fs::write(&f.0, &bytes)?;
    assert_eq!(webp_reader(&f.0)?.decoder.num_frames(), 2);
    control(&f, SrcKind::Webp, false)?;
    let (Pixels::Rgba8(control), cw, _) = decode_webp_rgb(&f.0, Keep::ALL)? else { unreachable!() };
    let mark = (30 * cw as usize + 20) * 4;
    // Keep the original little frame but put it on a canvas whose RGBA
    // byte count overflows the library's u32 animation calculation.
    let (w, h) = huge_tiff::SIZE;
    bytes[24..27].copy_from_slice(&(w - 1).to_le_bytes()[..3]);
    bytes[27..30].copy_from_slice(&(h - 1).to_le_bytes()[..3]);
    std::fs::write(&f.0, bytes)?;
    admission::with_room(1 << 30, || {
        let result = decode_webp_rgb(&f.0, Keep::NONE);
        assert!(result.is_err_and(|e| is_oom(&e)));
    });
    let mut reader = webp_reader(&f.0)?;
    let mut top = vec![0u8; w as usize * 64 * 4];
    reader.read(&mut top)?;
    let at = (30 * w as usize + 20) * 4;
    assert_eq!(&top[at..at + 4], &control[mark..mark + 4]);
    Ok(())
}

#[test]
fn png_library_turn_and_truncated_last_idat() -> Result<()> {
    let f = Sample::new("png");
    let mut enc = png::Encoder::new(File::create(&f.0)?, W, H);
    enc.set_color(png::ColorType::Rgba);
    enc.write_header()?.write_image_data(&pattern())?;
    let shot = f.shot(SrcKind::Png);
    let facts = head::HeadFacts {
        kind_by_bytes: Some(SrcKind::Png),
        stored_dims: Some((W, H)),
        orientation: Some(6),
        ..Default::default()
    };
    let reader = roll_thumb::ThumbnailReader::ORDINARY;
    let stored = reader.main_image_keeping(&shot, 256, Lane::Thumb, &mut None)?;
    WHOLE_DECODES.set(0);
    let turned = reader.covering_sized_from_file(
        &shot,
        &facts,
        None,
        true,
        roll_thumb::CoverSize::Long(256),
    )?;
    assert_eq!(WHOLE_DECODES.get(), 0);
    assert_eq!((turned.w, turned.h), (stored.h, stored.w));
    assert!(turned.rgba == rotate_rgba(&stored.rgba, stored.w, stored.h, 1).0);
    let file = File::options().write(true).open(&f.0)?;
    file.set_len(file.metadata()?.len() - 24)?;
    drop(file);
    assert!(decode_checked_keep(&shot, Some(256), Keep::NONE).is_err());
    Ok(())
}

#[test]
fn round272_bmp_above_the_library_side_limit() -> Result<()> {
    let sample = Sample::new("bmp");
    let (w, h) = (65536, 32);
    let data = [17, 101, 234].repeat(w as usize * h as usize);
    image::codecs::bmp::BmpEncoder::new(&mut File::create(&sample.0)?).encode(
        &data,
        w,
        h,
        image::ExtendedColorType::Rgb8,
    )?;
    assert_eq!(bmp_dimensions(&sample.0), Some((w, h)));
    let (pixels, x, y) = decode_bmp_rgb(&sample.0, Keep::NONE)?;
    assert_eq!((x, y), (w, h));
    assert_eq!(pixels.into_rgb8()?, data);
    let reduced = still_rows::single(&sample.0, SrcKind::Bmp, 256)?.unwrap();
    assert_eq!(reduced[0].size, (256, 1));
    assert!(reduced[0].rgb.chunks_exact(3).all(|p| p[0].abs_diff(17) <= 1));
    Ok(())
}

fn write_png_passes(f: &Sample, w: u32, h: u32, adam: bool) -> Result<()> {
    let mut data = Vec::new();
    let mut enc = png::Encoder::new(&mut data, w, h);
    enc.set_filter(png::FilterType::NoFilter);
    enc.write_header()?.write_image_data(&vec![77; (w * h) as usize])?;
    if adam {
        let mut rows = Vec::new();
        for (x, y, dx, dy) in
            [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]
        {
            if x >= w {
                continue;
            }
            for py in (y..h).step_by(dy) {
                rows.push(0);
                rows.extend((x..w).step_by(dx as usize).map(|px| (px ^ py) as u8));
            }
        }
        let mut info = data[16..29].to_vec();
        info[12] = 1;
        data.truncate(8);
        for (tag, bytes) in
            [(b"IHDR", info), (b"IDAT", miniz_oxide::deflate::compress_to_vec_zlib(&rows, 1)), (b"IEND", vec![])]
        {
            data.extend((bytes.len() as u32).to_be_bytes());
            let mut crc = !0u32;
            for &b in tag.iter().chain(&bytes) {
                data.push(b);
                crc ^= b as u32;
                for _ in 0..8 {
                    crc = (crc >> 1) ^ if crc & 1 == 1 { 0xedb88320 } else { 0 };
                }
            }
            data.extend((!crc).to_be_bytes());
        }
    }
    std::fs::write(&f.0, data)?;
    Ok(())
}

#[test]
fn round279_adam7_one_read() -> Result<()> {
    let f = Sample::new("png");
    write_png_passes(&f, 1025, 513, true)?;
    let shot = f.shot(SrcKind::Png);
    let proper = browse_frame_rgba(&shot, 256, true, Lane::Fast)?;
    for cap in [1025, 1024] {
        let mut first = None;
        WHOLE_DECODES.set(0);
        first_picture::SAMPLES.set(0);
        let pic = first_picture::browse(&shot, 256, true, cap, |source, frame| {
            assert_eq!(source, (1025, 513));
            assert_eq!(&frame.rgba[4..8], &[8, 8, 8, 255]);
            assert!(first.replace((frame.w, frame.h, first_picture::SAMPLES.get())).is_none());
        })?
        .unwrap();
        assert_eq!(first, (cap < 1025).then_some((129, 65, 129 * 65)));
        assert!(pic.rgba == proper.rgba);
        assert_eq!(WHOLE_DECODES.get(), 1);
        if cap < 1025 {
            assert_eq!(first_picture::SAMPLES.get(), 1025 * 513);
        }
    }
    Ok(())
}

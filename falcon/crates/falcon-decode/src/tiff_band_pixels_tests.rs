//! Generated first-page TIFFs. The same requests can capture and compare every output byte
//! across two builds by setting FALCON_TIFF_TEST_REFERENCE to "capture" then "compare".
use super::*;

#[path = "tiff_levels_tests.rs"]
pub(crate) mod levels;

#[path = "tiff_first_tests.rs"]
pub(crate) mod first;

use std::cell::Cell;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};

thread_local! {
    pub(super) static CHUNKS: Cell<usize> = const { Cell::new(0) };
    pub(super) static SCRATCH_LIMIT: Cell<usize> = const { Cell::new(usize::MAX) };
    pub(super) static PEAK: Cell<(usize, usize, usize)> = const { Cell::new((0, 0, 0)) };
}

#[derive(Clone, Copy)]
struct Page {
    w: u32,
    h: u32,
    band: u32,
    tile: Option<u32>,
    samples: u16,
    depth: u16,
    photo: u16,
    codec: u16,
    planar: u16,
    sample_format: u16,
    predictor: u16,
    orientation: u16,
}

const RGB: Page = Page {
    w: 4099,
    h: 97,
    band: 16,
    tile: None,
    samples: 3,
    depth: 8,
    photo: 2,
    codec: 1,
    planar: 1,
    sample_format: 1,
    predictor: 1,
    orientation: 1,
};

impl Page {
    fn chunks(self) -> usize {
        (self.w.div_ceil(self.tile.unwrap_or(self.w))
            * self.h.div_ceil(self.band)
            * if self.planar == 2 {
                u32::from(self.samples)
            } else {
                1
            }) as usize
    }

    fn write(self, path: &Path) {
        let mut f = File::create(path).unwrap();
        f.write_all(b"II\x2a\0\0\0\0\0").unwrap();
        let w = self.tile.unwrap_or(self.w);
        let nx = self.w.div_ceil(w);
        let ny = self.h.div_ceil(self.band);
        let huge = self.w == 12288;
        // Cache two different compressed strips for the 101 MP page. Give every strip its own
        // file range. Distinct rows, alternating bands and fine edges exercise the filter seams.
        let mut repeat = [None, None];
        let mut offsets = Vec::new();
        let mut counts = Vec::new();
        for n in 0..self.chunks() as u32 {
            let x = n % nx * w;
            let y = n / nx % ny * self.band;
            let h = if self.tile.is_some() {
                self.band
            } else {
                self.band.min(self.h - y)
            };
            let data = if huge {
                repeat[n as usize % 2].get_or_insert_with(|| self.payload(w, h, x, y, 0))
            } else {
                repeat[0] = Some(self.payload(w, h, x, y, n / (nx * ny)));
                repeat[0].as_ref().unwrap()
            };
            offsets.push(f.stream_position().unwrap() as u32);
            counts.push(data.len() as u32);
            f.write_all(data).unwrap();
        }
        let mut tags = Vec::new();
        let mut add = |tag: u16, ty: u16, values: Vec<u32>| {
            let count = values.len();
            let mut bytes = Vec::new();
            for value in values {
                if ty == 3 {
                    bytes.extend_from_slice(&(value as u16).to_le_bytes());
                } else {
                    bytes.extend_from_slice(&value.to_le_bytes());
                }
            }
            if bytes.len() > 4 {
                let offset = f.stream_position().unwrap() as u32;
                f.write_all(&bytes).unwrap();
                bytes = offset.to_le_bytes().to_vec();
            }
            bytes.resize(4, 0);
            tags.push((tag, ty, count as u32, bytes));
        };
        add(256, 4, vec![self.w]);
        add(257, 4, vec![self.h]);
        add(258, 3, vec![self.depth as u32; self.samples as usize]);
        add(259, 3, vec![self.codec.into()]);
        add(262, 3, vec![self.photo.into()]);
        add(274, 3, vec![self.orientation.into()]);
        add(277, 3, vec![self.samples.into()]);
        add(284, 3, vec![self.planar.into()]);
        if self.predictor != 1 {
            add(317, 3, vec![self.predictor.into()]);
        }
        if let Some(w) = self.tile {
            add(322, 4, vec![w]);
            add(323, 4, vec![self.band]);
            add(324, 4, offsets);
            add(325, 4, counts);
        } else {
            add(273, 4, offsets);
            add(278, 4, vec![self.band]);
            add(279, 4, counts);
        }
        if self.photo == 3 {
            add(
                320,
                3,
                (0..3 * (1 << self.depth))
                    .map(|i| (i * 257 + i / 256 * 599) & 65535)
                    .collect(),
            );
        }
        if (self.photo == 1 && self.samples == 2) || (self.photo == 2 && self.samples == 4) {
            add(338, 3, vec![2]);
        }
        if self.sample_format != 1 {
            add(
                339,
                3,
                vec![self.sample_format.into(); self.samples as usize],
            );
        }
        let ifd = f.stream_position().unwrap() as u32;
        tags.sort_by_key(|t| t.0);
        f.write_all(&(tags.len() as u16).to_le_bytes()).unwrap();
        for (tag, ty, count, value) in tags {
            f.write_all(&tag.to_le_bytes()).unwrap();
            f.write_all(&ty.to_le_bytes()).unwrap();
            f.write_all(&count.to_le_bytes()).unwrap();
            f.write_all(&value).unwrap();
        }
        f.write_all(&0u32.to_le_bytes()).unwrap();
        f.seek(SeekFrom::Start(4)).unwrap();
        f.write_all(&ifd.to_le_bytes()).unwrap();
    }

    fn payload(self, w: u32, h: u32, x0: u32, y0: u32, plane: u32) -> Vec<u8> {
        let channels = if self.planar == 2 {
            1
        } else {
            u32::from(self.samples)
        };
        if self.depth == 1 {
            return vec![0x96; (w.div_ceil(8) * h) as usize];
        }
        let mut bytes = Vec::new();
        for y in y0..y0 + h {
            let mut previous = [0u16; 4];
            for x in x0..x0 + w {
                for c in 0..channels {
                    // The narrow impulses fall on BOTH sides of 128 x 16 tile seams.
                    let edge = if x % 128 < 2 || y % 16 == 15 { 173 } else { 0 };
                    let high = (x / 9 + y * 7 + (c + plane) * 61 + edge + (x % 7) * (y % 5)) as u8;
                    let sample = if self.depth == 8 {
                        u16::from(high)
                    } else {
                        (u16::from(high) << 8) | ((x + 13 * y + c) as u16 & 255)
                    };
                    let diff = if self.predictor == 2 {
                        sample.wrapping_sub(previous[c as usize])
                    } else {
                        sample
                    };
                    previous[c as usize] = sample;
                    if self.depth == 8 {
                        bytes.push(diff as u8);
                    } else {
                        bytes.extend_from_slice(&diff.to_le_bytes());
                    }
                }
            }
        }
        match self.codec {
            5 => lzw_rgba16(w, h, &bytes),
            7 => {
                let mut compressed = Vec::new();
                jpeg_encoder::Encoder::new(&mut compressed, 90)
                    .encode(&bytes, w as u16, h as u16, jpeg_encoder::ColorType::Rgb)
                    .unwrap();
                compressed
            }
            8 => miniz_oxide::deflate::compress_to_vec_zlib(&bytes, 2),
            32773 => {
                let mut compressed = Vec::new();
                for run in bytes.chunks(128) {
                    compressed.push((run.len() - 1) as u8);
                    compressed.extend_from_slice(run);
                }
                compressed
            }
            _ => bytes,
        }
    }
}

/// Use the locked encoder to make one compressed payload, independently of our first directory.
fn lzw_rgba16(w: u32, h: u32, bytes: &[u8]) -> Vec<u8> {
    use tiff::{
        decoder::Decoder,
        encoder::{colortype::RGBA16, compression::Lzw, TiffEncoder},
        tags::Tag,
    };
    let words: Vec<_> = bytes
        .chunks_exact(2)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .collect();
    let mut encoded = Cursor::new(Vec::new());
    {
        let mut enc = TiffEncoder::new(&mut encoded).unwrap();
        let mut image = enc
            .new_image_with_compression::<RGBA16, _>(w, h, Lzw)
            .unwrap();
        image.rows_per_strip(h).unwrap();
        image.write_data(&words).unwrap();
    }
    encoded.set_position(0);
    let mut decoder = Decoder::new(&mut encoded).unwrap();
    let offset = decoder.get_tag_u32_vec(Tag::StripOffsets).unwrap()[0] as usize;
    let count = decoder.get_tag_u32_vec(Tag::StripByteCounts).unwrap()[0] as usize;
    encoded.get_ref()[offset..offset + count].to_vec()
}

pub(super) fn shot(path: &Path) -> Shot {
    Shot {
        id: 0,
        name: "generated".into(),
        has_raw: false,
        has_jpg: true,
        raw: None,
        jpg: Some(path.to_owned()),
        kind: SrcKind::Tiff,
        sniffed: None,
        cloud_placeholder: false,
    }
}

fn request(shot: &Shot, target: u32) -> Result<BrowseFrame> {
    match target {
        256 => roll_thumb::ThumbnailReader::ORDINARY.main_image(shot, target, Lane::Thumb),
        1920 => {
            browse_frame_or_superseded(shot, target, true, Lane::Fast)?.context("browse superseded")
        }
        _ => browse_frame_or_superseded(shot, target, true, Lane::Native)?
            .context("detail superseded"),
    }
}

// Include the result kind and dimensions, including the exact platform error on a rejected layout.
fn outcome(result: Result<BrowseFrame>) -> Vec<u8> {
    match result {
        Ok(frame) => {
            assert_eq!(frame.source, FrameSource::MainImage);
            assert_eq!(frame.route, DecodeRoute::Cpu);
            let mut bytes = frame.rgba;
            bytes.extend_from_slice(&frame.w.to_le_bytes());
            bytes.extend_from_slice(&frame.h.to_le_bytes());
            bytes.push(1);
            bytes
        }
        Err(e) => {
            let mut bytes = format!("{e:#}").into_bytes();
            bytes.push(0);
            bytes
        }
    }
}

struct Run {
    dir: PathBuf,
    mode: String,
    misses: Vec<String>,
}

impl Run {
    fn new(group: &str) -> Self {
        let mode = std::env::var("FALCON_TIFF_TEST_REFERENCE").unwrap_or_default();
        assert!(matches!(mode.as_str(), "" | "capture" | "compare"));
        let suffix = if mode.is_empty() {
            format!("-{}", std::process::id())
        } else {
            String::new()
        };
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = base
            .join("huge-samples")
            .join(format!("tiff-249-{group}{suffix}"));
        fs::create_dir_all(&dir).unwrap();
        Self {
            dir,
            mode,
            misses: Vec::new(),
        }
    }

    fn check(&self, key: &str, bytes: &[u8], original: impl FnOnce() -> Vec<u8>) {
        let path = self.dir.join(format!("{key}.ref"));
        if self.mode == "capture" {
            fs::write(path, bytes).unwrap();
        } else if self.mode == "compare" {
            let mut input = File::open(path).unwrap();
            assert_eq!(input.metadata().unwrap().len(), bytes.len() as u64, "{key}");
            let mut buffer = vec![0; 64 * 1024];
            for (i, chunk) in bytes.chunks(buffer.len()).enumerate() {
                input.read_exact(&mut buffer[..chunk.len()]).unwrap();
                assert!(
                    buffer[..chunk.len()] == *chunk,
                    "{key} differs in block {i}"
                );
            }
        } else {
            assert!(
                *bytes == original(),
                "{key} differs from whole-page reference"
            );
        }
    }

    fn page(&mut self, name: &str, page: Page, streamed: bool, targets: &[u32]) {
        let path = self.dir.join(format!("{name}.tif"));
        if self.mode != "compare" {
            page.write(&path);
        }
        let shot = shot(&path);
        if page.orientation == 6 {
            assert_eq!(read_orientation(&shot, false), Some(6));
        }
        for &target in targets {
            CHUNKS.set(0);
            WHOLE_DECODES.set(0);
            PEAK.set((0, 0, 0));
            let huge = page.w == 12288;
            if huge {
                SCRATCH_LIMIT.set(128 << 20);
            }
            let (result, heap) = if huge && self.mode == "capture" {
                alloc_probe::measure(|| request(&shot, target))
            } else {
                (request(&shot, target), 0)
            };
            SCRATCH_LIMIT.set(usize::MAX);
            let whole = WHOLE_DECODES.get();
            let chunks = CHUNKS.get();
            if streamed {
                assert!(result.is_ok(), "{name}/{target}: {:?}", result.err());
            }
            let success = result.is_ok();
            let bytes = outcome(result);
            let key = format!("{name}-{target}");
            self.check(&key, &bytes, || {
                outcome(roll_thumb::ThumbnailReader::ORDINARY.main_image_keeping(
                    &shot,
                    target,
                    Lane::Thumb,
                    &mut None,
                ))
            });
            if streamed && (chunks != page.chunks() || whole != 0) {
                self.misses.push(format!(
                    "{key}: chunks={chunks}/{}, whole={whole}",
                    page.chunks()
                ));
            }
            if !streamed {
                assert_eq!((chunks, whole), (0, usize::from(success)), "{key}");
            }
            if huge {
                let (actual, bound, output) = PEAK.get();
                eprintln!(
                    "{key} chunks={chunks} in_flight={} whole={whole} baseline_heap={heap} working={actual} bound={bound} RGB_output={output} frame_bytes={}",
                    crate::tiff_bands::tests::WIDTH.get(), bytes.len() - 9
                );
                if self.mode != "capture" {
                    assert!(
                        actual > 0 && bound >= actual && bound <= (128 << 20),
                        "{key}"
                    );
                    assert_eq!(output / 3 * 4, bytes.len() - 9, "{key}");
                }
            }
        }
        if self.mode.is_empty() {
            fs::remove_file(path).unwrap();
        }
    }

    fn finish(self) {
        if self.mode.is_empty() {
            fs::remove_dir(self.dir).unwrap();
        }
        assert!(
            self.misses.is_empty(),
            "expected band reads: {}",
            self.misses.join(", ")
        );
    }
}

#[test]
fn generated_pixel_routes() {
    let mut run = Run::new("pixels");
    for (name, page) in [
        (
            "rgb8-turn",
            Page {
                orientation: 6,
                ..RGB
            },
        ),
        (
            "rgb16-predicted",
            Page {
                depth: 16,
                predictor: 2,
                codec: 8,
                ..RGB
            },
        ),
        ("rgba8", Page { samples: 4, ..RGB }),
        (
            "rgba16",
            Page {
                samples: 4,
                depth: 16,
                ..RGB
            },
        ),
        (
            "gray8",
            Page {
                samples: 1,
                photo: 1,
                ..RGB
            },
        ),
        (
            "white-is-zero16",
            Page {
                samples: 1,
                depth: 16,
                photo: 0,
                ..RGB
            },
        ),
        (
            "cmyk8",
            Page {
                samples: 4,
                photo: 5,
                ..RGB
            },
        ),
        (
            "tile-seams",
            Page {
                tile: Some(128),
                codec: 32773,
                ..RGB
            },
        ),
    ] {
        run.page(name, page, true, &[256, 1920, 3072]);
    }
    run.finish();
}

#[test]
fn generated_fallback_routes() {
    let mut run = Run::new("fallback");
    for (name, page) in [
        ("one-strip", Page { band: RGB.h, ..RGB }),
        (
            "most-of-page",
            Page {
                band: RGB.h - 1,
                ..RGB
            },
        ),
        (
            "one-tile-row",
            Page {
                tile: Some(128),
                band: 112,
                ..RGB
            },
        ),
        ("planes", Page { planar: 2, ..RGB }),
        (
            "palette",
            Page {
                photo: 3,
                samples: 1,
                ..RGB
            },
        ),
        (
            "gray-alpha",
            Page {
                photo: 1,
                samples: 2,
                ..RGB
            },
        ),
        (
            "bilevel",
            Page {
                photo: 1,
                samples: 1,
                depth: 1,
                ..RGB
            },
        ),
        (
            "cmyk16",
            Page {
                photo: 5,
                samples: 4,
                depth: 16,
                ..RGB
            },
        ),
        (
            "signed",
            Page {
                sample_format: 2,
                ..RGB
            },
        ),
        (
            "unhandled-predictor",
            Page {
                predictor: 3,
                ..RGB
            },
        ),
        ("jpeg", Page { codec: 7, ..RGB }),
        (
            "unknown-compression",
            Page {
                codec: 65530,
                ..RGB
            },
        ),
    ] {
        run.page(name, page, false, &[256]);
    }
    run.finish();
}

#[test]
fn bigtiff_uses_strips() {
    let run = Run::new("bigtiff");
    let path = run.dir.join("big-offsets.tif");
    if run.mode != "compare" {
        let file = File::create(&path).unwrap();
        let mut encoder = tiff::encoder::TiffEncoder::new_big(file).unwrap();
        let mut page = encoder
            .new_image::<tiff::encoder::colortype::RGB8>(RGB.w, RGB.h)
            .unwrap();
        page.rows_per_strip(RGB.band).unwrap();
        page.write_data(&RGB.payload(RGB.w, RGB.h, 0, 0, 0))
            .unwrap();
    }
    let shot = shot(&path);
    CHUNKS.set(0);
    WHOLE_DECODES.set(0);
    let result = request(&shot, 256);
    assert!(result.is_ok());
    assert_eq!((CHUNKS.get(), WHOLE_DECODES.get()), (RGB.chunks(), 0));
    run.check("big-offsets", &outcome(result), || {
        outcome(roll_thumb::ThumbnailReader::ORDINARY.main_image_keeping(
            &shot,
            256,
            Lane::Thumb,
            &mut None,
        ))
    });
    if run.mode.is_empty() {
        fs::remove_file(path).unwrap();
    }
    run.finish();
}

// Not on a Mac: when Falcon's own TIFF reader refuses a file, the system's decoder is asked (`tiff_os_fallback`).
// Windows' decoder refuses a file whose only strip lies beyond its end too, and the row pins that refusal; the Mac's decoder opens it and
// gives a picture (seen in the Mac build of 14 December 2026), so there is no refusal to compare there.
#[test]
#[cfg_attr(target_os = "macos", ignore = "the Mac's own decoder opens the TIFF with a missing strip that this row expects to be refused")]
fn unreadable_single_strip_preserves_the_error() {
    let run = Run::new("error");
    let path = run.dir.join("missing-strip.tif");
    if run.mode != "compare" {
        Page { band: RGB.h, ..RGB }.write(&path);
        let mut bytes = fs::read(&path).unwrap();
        let directory = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        let count =
            u16::from_le_bytes(bytes[directory..directory + 2].try_into().unwrap()) as usize;
        // Preserve a valid first directory, but make its lone strip point beyond EOF.
        let offset = bytes[directory + 2..][..count * 12]
            .chunks_exact_mut(12)
            .find(|tag| tag[..2] == 273u16.to_le_bytes())
            .unwrap();
        offset[8..12].copy_from_slice(&0xffff_ff00u32.to_le_bytes());
        fs::write(&path, bytes).unwrap();
    }
    let shot = shot(&path);
    CHUNKS.set(0);
    let result = request(&shot, 256);
    assert!(result.is_err());
    assert_eq!(CHUNKS.get(), 0);
    run.check("error", &outcome(result), || {
        outcome(roll_thumb::ThumbnailReader::ORDINARY.main_image_keeping(
            &shot,
            256,
            Lane::Thumb,
            &mut None,
        ))
    });
    if run.mode.is_empty() {
        fs::remove_file(path).unwrap();
    }
    run.finish();
}

#[test]
fn library_applies_the_tiff_turn_after_reduction() {
    let mut run = Run::new("turned");
    let path = run.dir.join("turned.tif");
    if run.mode != "compare" {
        Page {
            orientation: 6,
            ..RGB
        }
        .write(&path);
    }
    let shot = shot(&path);
    let facts = head::HeadFacts {
        kind_by_bytes: Some(SrcKind::Tiff),
        stored_dims: Some((RGB.w, RGB.h)),
        orientation: read_orientation(&shot, false),
        ..Default::default()
    };
    assert_eq!(facts.orientation, Some(6));
    CHUNKS.set(0);
    WHOLE_DECODES.set(0);
    let reader = roll_thumb::ThumbnailReader::ORDINARY;
    let frame = reader
        .covering_sized_from_file(&shot, &facts, None, true, roll_thumb::CoverSize::Long(256))
        .unwrap();
    let reads = (CHUNKS.get(), WHOLE_DECODES.get());
    if reads != (RGB.chunks(), 0) {
        run.misses.push(format!("turned Library tile: {reads:?}"));
    }
    let stored = reader
        .main_image_keeping(&shot, 256, Lane::Thumb, &mut None)
        .unwrap();
    assert_eq!((frame.w, frame.h), (stored.h, stored.w));
    for y in 0..stored.h {
        for x in 0..stored.w {
            let src = 4 * (y * stored.w + x) as usize;
            let dst = 4 * (x * frame.w + stored.h - 1 - y) as usize;
            assert_eq!(frame.rgba[dst..dst + 4], stored.rgba[src..src + 4]);
        }
    }
    run.check("turned-256", &frame.rgba, || {
        try_rotate_rgba(stored.rgba, stored.w, stored.h, 1)
            .unwrap()
            .0
    });
    if run.mode.is_empty() {
        fs::remove_file(path).unwrap();
    }
    run.finish();
}

#[test]
fn keeping_and_full_size() {
    let run = Run::new("keeping");
    let path = run.dir.join("kept.tif");
    if run.mode != "compare" {
        RGB.write(&path);
    }
    let shot = shot(&path);
    CHUNKS.set(0);
    WHOLE_DECODES.set(0);
    let mut kept = None;
    let first = roll_thumb::ThumbnailReader::ORDINARY.main_image_keeping(
        &shot,
        256,
        Lane::Thumb,
        &mut kept,
    );
    let first = outcome(first);
    let next = outcome(kept_frame(kept.as_ref(), &shot, 1920).unwrap());
    assert_eq!((WHOLE_DECODES.get(), CHUNKS.get()), (1, 0));
    run.check("base", &first, || outcome(request(&shot, 256)));
    run.check("covering", &next, || outcome(request(&shot, 1920)));
    CHUNKS.set(0);
    WHOLE_DECODES.set(0);
    let full = outcome(request(&shot, RGB.w));
    let (rgb, w, h) = decode_full_rgb(&shot).unwrap();
    assert_eq!((WHOLE_DECODES.get(), CHUNKS.get()), (2, 0));
    run.check("full", &full, || {
        outcome(kept.as_ref().unwrap().frame(RGB.w))
    });
    run.check("zoom", &rgb, || match &kept.as_ref().unwrap().pixels {
        KeptPixels::Whole(rgb) => rgb.clone(),
        KeptPixels::Fit { .. } => panic!("explicit whole-picture request"),
    });
    assert_eq!((w, h), (RGB.w, RGB.h));
    if run.mode.is_empty() {
        fs::remove_file(path).unwrap();
    }
    run.finish();
}

#[test]
#[ignore = "generates two 101 MP compressed TIFFs and checks each tier separately"]
fn huge_strip_pixel_routes() {
    let mut run = Run::new("huge");
    for (name, codec) in [("deflate", 8), ("lzw", 5)] {
        run.page(
            name,
            Page {
                w: 12288,
                h: 8192,
                band: 64,
                samples: 4,
                depth: 16,
                codec,
                predictor: 2,
                ..RGB
            },
            true,
            &[256, 1920, 8192],
        );
    }
    run.finish();
}

#[test]
fn round274_three_cold_sizes_one_expansion() {
    let run = Run::new("three");
    let path = run.dir.join("flat.tif");
    let page = Page { w: 12288, h: 8192, band: 64, samples: 4, depth: 16, codec: 8, predictor: 2, ..RGB };
    page.write(&path);
    let photo = shot(&path);
    let sizes = [256, 1920, 8192];
    let mut separate = 0;
    WHOLE_DECODES.set(0);
    let reference = sizes.map(|long| {
        CHUNKS.set(0);
        let frame = request(&photo, long).unwrap();
        assert_eq!(CHUNKS.get(), page.chunks());
        let (_, working, output) = PEAK.get();
        separate += working + output;
        frame
    });
    CHUNKS.set(0);
    let stop = Arc::new(AtomicBool::new(false));
    let extra = [1920, 8192].map(|long| admission::TiffSize::new(long, stop.clone()));
    let (base, w, h) = tiff_bands::scaled_with(&path, 256, &stop, |_, _| true, &extra).unwrap().unwrap();
    let (actual, working, output) = PEAK.get();
    let shared = working + output;
    let mut pictures = vec![streaming_rgb8::Picture { rgb: base.into_rgb8().unwrap(), size: (w, h) }];
    pictures.extend(extra.iter().map(|s| s.take().unwrap()));
    let chunks = CHUNKS.get();
    fs::remove_file(path).unwrap();
    run.finish();
    for (got, want) in pictures.into_iter().zip(reference) {
        assert_eq!(got.size, (want.w, want.h));
        let (rgba, _, _, _, _) = finish_fast_rgba_timed(got.rgb, want.w, want.h, want.w).unwrap();
        assert!(rgba == want.rgba);
    }
    eprintln!("shared charge {shared}, measured peak {}, separate sum {separate}, chunks {chunks}", actual + output);
    assert!(actual <= working);
    assert_eq!(WHOLE_DECODES.get(), 0);
    assert_eq!(chunks, page.chunks());
    assert!(shared < separate);
}

fn test_pool(width: usize) -> rayon::ThreadPool {
    rayon::ThreadPoolBuilder::new()
        .num_threads(width)
        .build()
        .unwrap()
}

fn logical_processors() -> usize {
    std::env::var("NUMBER_OF_PROCESSORS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().unwrap().get())
}

fn compare_pool_widths(name: &str, page: Page, targets: &[u32]) {
    use crate::tiff_bands::tests::{Event, HOOK, RAM_BYTES, WIDTH};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let run = Run::new(name);
    let path = run.dir.join("parallel.tif");
    page.write(&path);
    let one = test_pool(1);
    let wide = test_pool(logical_processors().max(2));
    for &target in targets {
        let decode = || {
            CHUNKS.set(0);
            WHOLE_DECODES.set(0);
            let frame = request(&shot(&path), target).unwrap();
            assert_eq!((CHUNKS.get(), WHOLE_DECODES.get()), (page.chunks(), 0));
            (frame, PEAK.get())
        };
        let (reference, (_, serial_bound, output)) = one.install(decode);
        let reads: Arc<Vec<_>> =
            Arc::new((0..page.chunks()).map(|_| AtomicUsize::new(0)).collect());
        let (parallel, (peak, bound, parallel_output)) = wide.install(|| {
            RAM_BYTES.set(Some(usize::MAX));
            let counts = reads.clone();
            HOOK.set(Some(Arc::new(move |event, chunk| {
                if event == Event::Read {
                    counts[chunk as usize].fetch_add(1, Ordering::Relaxed);
                }
            })));
            let out = decode();
            HOOK.set(None);
            RAM_BYTES.set(None);
            assert_eq!(WIDTH.get(), wide.current_num_threads().min(page.chunks()));
            out
        });
        assert!(reads.iter().all(|n| n.load(Ordering::Relaxed) == 1));
        assert_eq!((parallel.w, parallel.h), (reference.w, reference.h));
        assert!(parallel.rgba == reference.rgba);
        assert_eq!(parallel_output, output);
        assert!(peak <= bound, "working {peak} > admitted {bound}");
        assert!(
            bound > serial_bound,
            "several workers need their own chunk storage"
        );
        drop(parallel);
        let (limited, (limited_peak, limited_bound, _)) = wide.install(|| {
            // Exactly the previous reader's working bytes plus its finished output.
            RAM_BYTES.set(Some((output + serial_bound) * 8));
            let out = decode();
            RAM_BYTES.set(None);
            assert_eq!(WIDTH.get(), 1);
            out
        });
        assert!(limited.rgba == reference.rgba);
        assert_eq!(limited_bound, serial_bound);
        assert!(limited_peak <= serial_bound);
        eprintln!("codec={} target={target} width={} working={peak} bound={bound} serial_bound={serial_bound} limited_working={limited_peak} output={output}", page.codec, wide.current_num_threads());
    }
    fs::remove_file(path).unwrap();
    run.finish();
}

#[test]
fn tiles_across_pool_widths() {
    compare_pool_widths(
        "tile-widths",
        Page {
            tile: Some(128),
            codec: 32773,
            ..RGB
        },
        &[256, 1920, 3072],
    );
}

#[test]
#[ignore = "compares every output byte of two generated 101-megapixel pages"]
fn huge_strips_across_pool_widths() {
    for codec in [8, 5] {
        compare_pool_widths(
            "strip-widths",
            Page {
                w: 12288,
                h: 8192,
                band: 64,
                samples: 4,
                depth: 16,
                predictor: 2,
                codec,
                ..RGB
            },
            &[256, 1920, 8192],
        );
    }
}

#[test]
#[ignore = "six single-run elapsed figures for the joined build"]
fn six_deflate_figures() {
    let run = Run::new("figures");
    let path = run.dir.join("deflate.tif");
    Page {
        w: 12288,
        h: 8192,
        band: 64,
        samples: 4,
        depth: 16,
        predictor: 2,
        codec: 8,
        ..RGB
    }
    .write(&path);
    for pool in [test_pool(1), test_pool(logical_processors())] {
        pool.install(|| {
            for target in [256, 1920, 8192] {
                let now = std::time::Instant::now();
                let frame = request(&shot(&path), target).unwrap();
                let elapsed = now.elapsed();
                let (working, bound, output) = PEAK.get();
                eprintln!("Deflate target={target} pool={} in_flight={} result={}x{} elapsed={elapsed:.3?} working={working} bound={bound} output={output}", rayon::current_num_threads(), crate::tiff_bands::tests::WIDTH.get(), frame.w, frame.h);
            }
        });
    }
    fs::remove_file(path).unwrap();
    run.finish();
}

thread_local! {pub(super) static GAP:Cell<u64>=const {Cell::new(0)};}

struct LargePage(PathBuf);
impl LargePage {
    fn new(big: bool, dims: (u32, u32), gap: u64) -> Self {
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map_or_else(std::env::temp_dir, PathBuf::from)
            .join("huge-samples");
        fs::create_dir_all(&base).unwrap();
        let page = Self(base.join(format!("272-{}-{:?}.tif", std::process::id(), std::thread::current().id())));
        huge_tiff::write(&page.0, big, dims, gap);
        GAP.set(gap);
        page
    }
}
impl Drop for LargePage {
    fn drop(&mut self) {
        GAP.set(0);
        fs::remove_file(&self.0).unwrap();
    }
}

fn large_page(big: bool) {
    let page = LargePage::new(big, huge_tiff::SIZE, 0);
    let shot = shot(&page.0);
    for long in [256, 1920, 8192] {
        CHUNKS.set(0);
        WHOLE_DECODES.set(0);
        let frame = request(&shot, long).unwrap();
        assert_eq!((frame.w, frame.h), long_fit(huge_tiff::SIZE.0, huge_tiff::SIZE.1, long).unwrap());
        assert_eq!((CHUNKS.get(), WHOLE_DECODES.get()), (432, 0));
        for (y, g) in [(0, 40), (frame.h / 2, 120), (frame.h - 1, 200)] {
            for (x, r) in [(0, 40), (frame.w / 2, 120), (frame.w - 1, 200)] {
                let at = ((y * frame.w + x) * 4) as usize;
                for (actual, expected) in frame.rgba[at..at + 3].iter().zip([r, g, 100]) {
                    assert!(actual.abs_diff(expected) <= 2, "mark at {x},{y}: {actual} vs {expected}");
                }
            }
        }
        let (peak, estimate, output) = PEAK.get();
        eprintln!("BigTIFF={big} long={long} peak={} charged={}", peak + output, estimate + output);
        assert!(peak <= estimate && ((peak + output) as u64) < huge_tiff::RGB_BYTES / 4);
    }
}
#[test]
fn round272_classic() {
    large_page(false);
}
#[test]
fn round272_big() {
    large_page(true);
}
#[test]
fn round272_past_four_gib() {
    let page = LargePage::new(true, (600, 384), 1 << 32);
    CHUNKS.set(0);
    let result = tiff_bands::scaled(&page.0, 256, &AtomicBool::new(false), |_, _| true).unwrap();
    assert!(result.is_some());
    assert_eq!(CHUNKS.get(), 3);
}
#[test]
fn round272_whole_refused() {
    admission::with_room(512 << 20, || {
        let page = LargePage::new(true, huge_tiff::SIZE, 0);
        let (result, peak) = alloc_probe::measure(|| decode_full_rgb(&shot(&page.0)));
        assert!(result.is_err_and(|e| is_oom(&e)));
        assert!(peak < 1 << 20);
        for long in [256, 1920, 8192] {
            CHUNKS.set(0);
            assert!(request(&shot(&page.0), long).is_ok());
            assert_eq!(CHUNKS.get(), 432);
        }
    });
}
#[test]
fn round272_absurd() {
    let page = LargePage::new(true, (u32::MAX, u32::MAX), 0);
    let (errors, peak) = alloc_probe::measure(|| {
        [
            tiff_bands::scaled(&page.0, 256, &AtomicBool::new(false), |_, _| true).err(),
            decode_full_rgb(&shot(&page.0)).err(),
        ]
    });
    assert!(errors.iter().all(|e| e.as_ref().is_some_and(is_oom)));
    assert!(peak < 1 << 20);
}

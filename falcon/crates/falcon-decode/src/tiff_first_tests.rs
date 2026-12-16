//! First pictures from independent strip starts. Count reads below the TIFF
//! buffers, including reads by the ordinary decoder's parallel slots.
use super::*;
use falcon_color::Gamut;
use roll_thumb::Frame;
use std::cell::RefCell;
use std::sync::{atomic::Ordering, Arc, Mutex};

pub(crate) type ReadHook = Arc<dyn Fn(u64, usize) + Send + Sync>;
thread_local! {
    pub(crate) static READS: RefCell<Option<ReadHook>> = const { RefCell::new(None) };
}

const NOISE: Page = Page { w: 1536, h: 10240, band: 32, codec: 8, predictor: 2, ..RGB };
const SMALL: Page = Page { w: 385, h: 4096, band: 16, ..NOISE };
const START: u64 = 65536;

struct Strips {
    path: PathBuf,
    page: Page,
    offsets: Vec<u64>,
    expected: Vec<Vec<u8>>,
}

impl Drop for Strips {
    fn drop(&mut self) {
        READS.take();
        let _ = fs::remove_file(&self.path);
    }
}

fn path() -> PathBuf {
    std::env::temp_dir().join(format!("strips282-{}-{:?}.tif", std::process::id(), std::thread::current().id()))
}

impl Strips {
    fn new(page: Page, big: bool, mm: bool) -> Self {
        let path = path();
        let mut f = File::create(&path).unwrap();
        let word = if big { 8 } else { 4 };
        let number =
            |v: u64, n: usize| if mm { v.to_be_bytes()[8 - n..].to_vec() } else { v.to_le_bytes()[..n].to_vec() };
        f.write_all(if mm { b"MM" } else { b"II" }).unwrap();
        f.write_all(&number(if big { 43 } else { 42 }, 2)).unwrap();
        if big {
            f.write_all(&number(8, 2)).unwrap();
            f.write_all(&[0, 0]).unwrap();
        }
        // Keep payload disjoint from header read-ahead for exact byte counts.
        f.seek(SeekFrom::Start(START)).unwrap();
        let mut offsets = vec![START];
        let mut expected = Vec::new();
        let mut seed = 0x52c1484fu32;
        let channels = page.samples as usize;
        let pitch = page.w as usize * channels;
        let profiled = page.orientation == 6;
        let measure = page.w == 55296;
        let mut cached = Vec::new();
        for strip in 0..page.chunks() {
            // For the multi-gigabyte measurement, repeat four independently
            // compressed noise strips, each at a distinct 64-bit file offset.
            if !measure || strip < 4 {
                let mut raw = vec![0u8; pitch * page.band as usize * (page.depth as usize / 8)];
                for b in &mut raw {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    *b = if measure { (seed & 15) as u8 } else { seed as u8 };
                }
                if profiled {
                    // Constant down each column so a full vertical reduction
                    // and reduction of the chosen rows have identical pixels.
                    for row in raw.chunks_exact_mut(pitch) {
                        for (x, p) in row.chunks_exact_mut(3).enumerate() {
                            p.copy_from_slice(&[x as u8, 83, 167]);
                        }
                    }
                }
                if !measure {
                    let mut rgb = Vec::new();
                    let high: Vec<_> = raw
                        .chunks_exact(page.depth as usize / 8)
                        .take(pitch)
                        .map(|v| if mm { v[0] } else { v[v.len() - 1] })
                        .collect();
                    for p in high.chunks_exact(channels) {
                        rgb.extend(match page.photo {
                            0 => [255 - p[0]; 3],
                            1 => [p[0]; 3],
                            2 if channels == 3 => [p[0], p[1], p[2]],
                            2 => [over_white(p[0], p[3]), over_white(p[1], p[3]), over_white(p[2], p[3])],
                            5 => tiff_cmyk8(p[0], p[1], p[2], p[3]),
                            _ => unreachable!(),
                        });
                    }
                    expected.push(rgb);
                    if page.predictor == 2 {
                        if page.depth == 8 {
                            for row in raw.chunks_exact_mut(pitch) {
                                for i in (channels..row.len()).rev() {
                                    row[i] = row[i].wrapping_sub(row[i - channels]);
                                }
                            }
                        } else {
                            let mut values: Vec<_> = raw
                                .chunks_exact(2)
                                .map(|v| {
                                    let b = [v[0], v[1]];
                                    if mm {
                                        u16::from_be_bytes(b)
                                    } else {
                                        u16::from_le_bytes(b)
                                    }
                                })
                                .collect();
                            for row in values.chunks_exact_mut(pitch) {
                                for i in (channels..row.len()).rev() {
                                    row[i] = row[i].wrapping_sub(row[i - channels]);
                                }
                            }
                            for (dst, v) in raw.chunks_exact_mut(2).zip(values) {
                                dst.copy_from_slice(&if mm { v.to_be_bytes() } else { v.to_le_bytes() });
                            }
                        }
                    }
                }
                let payload = match page.codec {
                    1 => raw,
                    5 => weezl::encode::Encoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8)
                        .encode(&raw)
                        .unwrap(),
                    8 | 32946 => miniz_oxide::deflate::compress_to_vec_zlib(&raw, 2),
                    _ => unreachable!(),
                };
                if measure {
                    cached.push(payload);
                } else {
                    f.write_all(&payload).unwrap();
                }
            }
            if measure {
                f.write_all(&cached[strip % 4]).unwrap();
            }
            offsets.push(f.stream_position().unwrap());
        }
        let mut tags = Vec::new();
        let mut add = |tag: u64, ty: u64, values: Vec<u64>| {
            let unit = match ty {
                3 => 2,
                4 => 4,
                7 => 1,
                _ => 8,
            };
            let mut data: Vec<_> = values.iter().flat_map(|&v| number(v, unit)).collect();
            if data.len() > word {
                let at = f.stream_position().unwrap();
                f.write_all(&data).unwrap();
                data = number(at, word);
            }
            data.resize(word, 0);
            tags.extend(number(tag, 2));
            tags.extend(number(ty, 2));
            tags.extend(number(values.len() as u64, word));
            tags.extend(data);
        };
        let ty = if big { 16 } else { 4 };
        add(256, 4, vec![page.w.into()]);
        add(257, 4, vec![page.h.into()]);
        add(258, 3, vec![page.depth.into(); channels]);
        add(259, 3, vec![page.codec.into()]);
        add(262, 3, vec![page.photo.into()]);
        add(273, ty, offsets[..page.chunks()].to_vec());
        add(274, 3, vec![page.orientation.into()]);
        add(277, 3, vec![channels as u64]);
        add(278, 4, vec![page.band.into()]);
        add(279, ty, offsets.windows(2).map(|o| o[1] - o[0]).collect());
        add(317, 3, vec![page.predictor.into()]);
        if page.photo == 2 && channels == 4 {
            add(338, 3, vec![2]);
        }
        if profiled {
            add(
                34675,
                7,
                falcon_color::icc_bytes_for_gamut(Gamut::DisplayP3)
                    .unwrap()
                    .iter()
                    .copied()
                    .map(u64::from)
                    .collect(),
            );
        }
        let at = f.stream_position().unwrap();
        f.write_all(&number((tags.len() / (4 + 2 * word)) as u64, if big { 8 } else { 2 })).unwrap();
        f.write_all(&tags).unwrap();
        f.write_all(&number(0, word)).unwrap();
        f.seek(SeekFrom::Start(word as u64)).unwrap();
        f.write_all(&number(at, word)).unwrap();
        Self { path, page, offsets, expected }
    }

    fn check(&self) {
        let page = self.page;
        let size = long_fit(page.w, page.h, 256).unwrap();
        let reads = Arc::new(Mutex::new(Vec::new()));
        let record = reads.clone();
        let end = *self.offsets.last().unwrap();
        READS.set(Some(Arc::new(move |pos, n| {
            if (START..end).contains(&pos) {
                record.lock().unwrap().push((pos, n as u64));
            }
        })));
        let frame = first(&self.path, Arc::default()).expect("missing first picture");
        READS.take();
        assert_eq!((frame.w, frame.h), size);
        let rows = size.1 as usize;
        let stop = AtomicBool::new(false);
        let mut reducer = streaming_rgb8::Reducer::new((page.w, size.1)).unwrap();
        reducer.subscribe(size, &stop).unwrap();
        let mut reference = None;
        let reads = reads.lock().unwrap();
        let mut blocks = reads.iter().peekable();
        let mut selected = 0;
        for y in 0..rows {
            let i = (2 * y + 1) * page.chunks() / (2 * rows);
            reducer.push(&self.expected[i], &stop, |_, p| reference = Some(p.rgb)).unwrap();
            let start = self.offsets[i];
            let limit = self.offsets[i + 1];
            selected += limit - start;
            let mut at = start;
            while let Some(&&(pos, n)) = blocks.peek() {
                if pos >= limit {
                    break;
                }
                assert_eq!(pos, at);
                assert!(n <= 16384);
                at += n;
                blocks.next();
            }
            assert!(at > start && at < limit);
            if page.codec == 1 {
                assert_eq!(at - start, u64::from(page.w) * u64::from(page.samples) * u64::from(page.depth / 8));
            }
            if page.w == NOISE.w {
                assert_eq!(at - start, 16384);
                assert!(limit - start > 8 * 16384 && limit - start > 24 * u64::from(page.w) * 3);
            }
        }
        assert!(blocks.next().is_none());
        let bytes = reads.iter().map(|r| r.1).sum::<u64>();
        assert!(bytes <= selected / 4 && bytes <= (end - START) / 4);
        assert!(rows <= page.h as usize / 8);
        assert!(frame.rgba == try_rgb_to_rgba(&reference.unwrap()).unwrap(), "wrong sampled pixels");
        eprintln!(
            "{}x{}, tag {}, {} bits, {} samples: {bytes} bytes in {} reads, {selected} selected",
            page.w,
            page.h,
            page.codec,
            page.depth,
            page.samples,
            reads.len()
        );
    }
}

fn first(path: &Path, stop: Arc<AtomicBool>) -> Option<Frame> {
    let photo = shot(path);
    let input = admission::Input::open(&photo).unwrap().unwrap();
    let mut frame = None;
    admission::with_room(64 << 20, || {
        let account = admission::account();
        let before = account.held_bytes();
        admission::run(path, Some(input), stop, || {
            first_picture::while_sharing(&photo, 1920, 256, |_, p| assert!(frame.replace(p).is_none()));
        });
        assert_eq!(account.held_bytes(), before);
    });
    frame
}

#[test]
fn round282_classic() {
    Strips::new(NOISE, false, false).check();
}
#[test]
fn round282_big() {
    Strips::new(NOISE, true, false).check();
}
#[test]
fn round282_plain() {
    Strips::new(Page { codec: 1, predictor: 1, ..SMALL }, false, false).check();
}
#[test]
fn round282_lzw() {
    Strips::new(Page { w: 3073, codec: 5, depth: 16, samples: 4, ..SMALL }, false, true).check();
}
#[test]
fn round282_old_deflate() {
    Strips::new(Page { codec: 32946, predictor: 1, ..SMALL }, false, true).check();
}
#[test]
fn round282_words() {
    for mm in [false, true] {
        Strips::new(Page { w: 3001, depth: 16, ..SMALL }, mm, mm).check();
    }
}
#[test]
fn round282_colours() {
    for (photo, samples, depth) in [(0, 1, 16), (1, 1, 8), (2, 4, 8), (5, 4, 8)] {
        Strips::new(Page { photo, samples, depth, ..SMALL }, false, false).check();
    }
}

#[test]
fn round282_encoded_limit() {
    // A repeated line takes most of its strip's compressed bytes to decode.
    // The row count alone would admit it, but the input budget must stop it.
    let s = Strips::new(Page { w: 512, h: 2048, band: 8, orientation: 6, predictor: 1, ..SMALL }, false, false);
    let end = *s.offsets.last().unwrap();
    let bytes = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let read = bytes.clone();
    READS.set(Some(Arc::new(move |pos, n| {
        if (START..end).contains(&pos) {
            read.fetch_add(n as u64, Ordering::Relaxed);
        }
    })));
    assert!(first(&s.path, Arc::default()).is_none());
    assert_eq!(bytes.load(Ordering::Relaxed), (end - START) / 4);
}

#[test]
fn round282_profile_and_turn() {
    let s = Strips::new(Page { w: 512, h: 2048, band: 8, orientation: 6, codec: 1, ..SMALL }, false, false);
    let photo = shot(&s.path);
    let input = admission::Input::open(&photo).unwrap().unwrap();
    let facts = &input.head.facts;
    assert_eq!(facts.orientation, Some(6));
    let proper = roll_thumb::ThumbnailReader::ORDINARY
        .covering_sized_from_file(&photo, facts, None, true, roll_thumb::CoverSize::Long(256))
        .unwrap();
    let frame = first(&s.path, Arc::default()).unwrap();
    assert_eq!((proper.gamut, frame.gamut), (Gamut::DisplayP3, Gamut::DisplayP3));
    let (pixels, w, h) =
        try_rotate_rgba(frame.rgba, frame.w, frame.h, orientation_to_turns(facts.orientation.unwrap())).unwrap();
    assert_eq!((w, h), (proper.w, proper.h));
    assert_eq!((w, h), (256, 64));
    assert!(pixels == proper.rgba);
}

const SHORT: Page = Page { w: 2048, h: 1024, band: 1, codec: 1, predictor: 1, ..RGB };

#[test]
fn round282_big_short() {
    let s = Strips::new(SHORT, true, false);
    let f = first(&s.path, Arc::default()).unwrap();
    assert_eq!((f.w, f.h), (256, 128));
    let rows: Vec<u8> = (4..1024).step_by(8).flat_map(|i| s.expected[i].iter().copied()).collect();
    let stop = AtomicBool::new(false);
    let mut reducer = streaming_rgb8::Reducer::new((2048, 128)).unwrap();
    reducer.subscribe((256, 128), &stop).unwrap();
    let mut reference = None;
    reducer.push(&rows, &stop, |_, p| reference = Some(p.rgb)).unwrap();
    assert!(f.rgba == try_rgb_to_rgba(&reference.unwrap()).unwrap());
}

#[test]
fn round282_flat_library_and_price() {
    let s = Strips::new(SHORT, true, false);
    let input = admission::Input::open(&shot(&s.path)).unwrap().unwrap();
    let facts = &input.head.facts;
    let tile = roll_thumb::CoverSize::Tile { device: [120, 120], fill: false, limit: 512 };
    let shape = facts.preview.main_dims.or(facts.stored_dims);
    assert_eq!(shape, None);
    assert_eq!(tile.side(shape), 512);
    for target in [admission::Target::thumbnail(256), admission::Target::picture(1920, false)] {
        assert_eq!(target.cost(facts, input.len_bytes()), admission::Cost::UNKNOWN);
    }
    assert_eq!(admission::tiff_cost(facts, input.len_bytes(), &[256]), None);
}

#[test]
fn round282_too_few() {
    let path = path();
    Page { w: 8, h: 2048, band: 9, ..RGB }.write(&path);
    assert!(first(&path, Arc::default()).is_none());
    fs::remove_file(path).unwrap();
}

#[test]
fn round282_tiles_and_jpeg() {
    let path = path();
    for page in [Page { tile: Some(128), ..SMALL }, Page { codec: 7, predictor: 1, ..SMALL }] {
        page.write(&path);
        assert!(first(&path, Arc::default()).is_none());
    }
    fs::remove_file(path).unwrap();
}

// Not on a Mac: when Falcon's own TIFF reader refuses a file, the system's decoder is asked (`tiff_os_fallback`).
// Windows' decoder refuses this damaged file too, and the row pins that refusal; the Mac's decoder opens it and
// gives a picture (seen in the Mac build of 14 December 2026), so there is no refusal to compare there.
#[test]
#[cfg_attr(target_os = "macos", ignore = "the Mac's own decoder opens the damaged TIFF that this row expects to be refused")]
fn round282_damage() {
    {
        let s = Strips::new(SMALL, true, false);
        let mut f = File::options().write(true).open(&s.path).unwrap();
        f.seek(SeekFrom::Start(s.offsets[3])).unwrap();
        f.write_all(&[0xff; 16]).unwrap();
        drop(f);
        let photo = shot(&s.path);
        let prior = request(&photo, 1920).err().expect("damaged proper strip");
        assert!(first(&s.path, Arc::default()).is_none());
        let input = admission::Input::open(&photo).unwrap();
        let after = admission::run(&s.path, input, Arc::default(), || {
            first_picture::browse(&photo, 1920, true, 256, |_, _| panic!("damaged picture"))
        })
        .err()
        .expect("damaged proper strip");
        assert_eq!(prior.to_string(), after.to_string());
    }
    Strips::new(SMALL, false, false).check();
}

#[test]
fn round282_stop() {
    let s = Strips::new(SMALL, false, false);
    let stop = Arc::new(AtomicBool::new(false));
    let signal = stop.clone();
    let at = s.offsets[3];
    let end = *s.offsets.last().unwrap();
    READS.set(Some(Arc::new(move |pos, _| {
        if (START..end).contains(&pos) {
            assert!(!signal.load(Ordering::Acquire), "read past cancellation");
            if pos == at {
                signal.store(true, Ordering::Release);
            }
        }
    })));
    assert!(first(&s.path, stop.clone()).is_none());
    assert!(stop.load(Ordering::Acquire));
}

#[test]
#[ignore = "one generated BigTIFF, two individual reads for the build handoff"]
fn round282_measure() {
    use std::sync::atomic::AtomicU64;
    use std::time::Instant;
    let s = Strips::new(Page { w: 55296, h: 55296, band: 128, ..NOISE }, true, false);
    let photo = shot(&s.path);
    let input = admission::Input::open(&photo).unwrap();
    let end = *s.offsets.last().unwrap();
    let bytes = Arc::new(AtomicU64::new(0));
    let payload = Arc::new(AtomicU64::new(0));
    let (all, raster) = (bytes.clone(), payload.clone());
    READS.set(Some(Arc::new(move |pos, n| {
        all.fetch_add(n as u64, Ordering::Relaxed);
        raster.fetch_add((pos + n as u64).min(end).saturating_sub(pos.max(START)), Ordering::Relaxed);
    })));
    eprintln!("file {} payload {}", s.path.metadata().unwrap().len(), end - START);
    admission::run(&s.path, input, Arc::default(), || {
        let start = Instant::now();
        let mut offered = false;
        first_picture::while_sharing(&photo, 1920, 8192, |size, f| {
            let elapsed = start.elapsed();
            assert_eq!(size, (55296, 55296));
            assert_eq!((f.w, f.h), (256, 256));
            offered = true;
            eprintln!(
                "first {elapsed:?} total {} payload {}",
                bytes.swap(0, Ordering::Relaxed),
                payload.swap(0, Ordering::Relaxed)
            );
        });
        assert!(offered);
        assert_eq!(CHUNKS.get(), 0);
        let start = Instant::now();
        let f = request(&photo, 1920).unwrap();
        let elapsed = start.elapsed();
        assert_eq!((f.w, f.h), (1920, 1920));
        assert_eq!(CHUNKS.get(), 432);
        eprintln!(
            "proper {elapsed:?} total {} payload {} chunks {}",
            bytes.load(Ordering::Relaxed),
            payload.load(Ordering::Relaxed),
            CHUNKS.get()
        );
    });
}

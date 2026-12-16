// Generated 8-bit 4:2:0 HEVC. One red tile and one blue cover, encoded once with
// x265 (bt709 matrix and primaries, sRGB transfer, no SEI). No runtime encoder.
use super::*;
use falcon_decode::{browse_frame_rgba, FrameSource};

const MAIN: &[u8] = &[
    1, 1, 96, 0, 0, 0, 144, 0, 0, 0, 0, 0, 90, 240, 0, 252, 253, 248, 248, 0, 0, 15, 3, 160, 0, 1, 0, 24, 64, 1,
    12, 1, 255, 255, 1, 96, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 90, 149, 152, 9, 161, 0, 1, 0, 46, 66, 1, 1, 1,
    96, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 90, 160, 4, 2, 0, 128, 89, 101, 102, 146, 76, 175, 1, 106, 2, 26, 2,
    8, 0, 0, 3, 0, 8, 0, 0, 3, 0, 200, 64, 162, 0, 1, 0, 7, 68, 1, 193, 114, 180, 98, 64,
];
const RED: &[u8] = &[
    0, 0, 0, 105, 40, 1, 175, 29, 16, 92, 45, 73, 74, 17, 247, 207, 128, 255, 241, 204, 31, 202, 94, 23, 51, 149,
    174, 190, 179, 88, 109, 120, 240, 64, 134, 73, 140, 1, 109, 168, 23, 150, 3, 76, 78, 26, 128, 0, 0, 112, 64,
    147, 11, 147, 64, 0, 0, 3, 0, 0, 138, 128, 135, 0, 0, 3, 0, 0, 3, 0, 1, 19, 0, 0, 3, 0, 0, 3, 0, 0, 57, 224,
    0, 0, 3, 0, 0, 3, 0, 2, 90, 0, 0, 3, 0, 0, 3, 0, 10, 104, 0, 0, 3, 0, 0, 3, 0, 30, 16,
];
const COVER: &[u8] = &[
    1, 1, 96, 0, 0, 0, 144, 0, 0, 0, 0, 0, 63, 240, 0, 252, 253, 248, 248, 0, 0, 15, 3, 160, 0, 1, 0, 24, 64, 1,
    12, 1, 255, 255, 1, 96, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 63, 149, 152, 9, 161, 0, 1, 0, 45, 66, 1, 1, 1,
    96, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 63, 160, 4, 2, 1, 1, 101, 149, 154, 73, 50, 188, 5, 168, 8, 104, 8,
    32, 0, 0, 3, 0, 32, 0, 0, 3, 3, 33, 162, 0, 1, 0, 7, 68, 1, 193, 114, 180, 98, 64,
];
const BLUE: &[u8] = &[
    0, 0, 0, 66, 40, 1, 175, 29, 33, 112, 181, 64, 247, 207, 128, 255, 248, 144, 250, 59, 119, 135, 150, 150, 186,
    250, 205, 97, 181, 227, 193, 2, 25, 38, 48, 5, 180, 168, 23, 150, 3, 76, 78, 26, 128, 0, 0, 112, 64, 147, 11,
    147, 64, 0, 0, 3, 0, 0, 138, 128, 135, 0, 0, 3, 0, 0, 3, 0, 1, 21,
];

fn bx(name: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
    [&((bytes.len() + 8) as u32).to_be_bytes()[..], name, bytes].concat()
}
fn full(name: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
    bx(name, &[&[0; 4][..], bytes].concat())
}
fn grid(cols: u16, cover: bool) -> Vec<u8> {
    let rows = cols / 2;
    let (width, height) = ((512 * cols).to_be_bytes(), (512 * rows).to_be_bytes());
    let count = cols * rows;
    let last = count + 1 + u16::from(cover);
    let ftyp = bx(b"ftyp", b"heic\0\0\0\0mif1heicmiaf");
    let mut mdat = vec![0, 0, rows as u8 - 1, cols as u8 - 1];
    mdat.extend(width);
    mdat.extend(height);
    let mut iinf = last.to_be_bytes().to_vec();
    let mut iloc = vec![0x44, 0];
    iloc.extend(last.to_be_bytes());
    let mut ipma = u32::from(last).to_be_bytes().to_vec();
    let mut dimg = vec![0, 1];
    dimg.extend(count.to_be_bytes());
    for id in 1..=last {
        let mut infe = vec![2, 0, 0, u8::from(id != 1 && id <= count + 1)];
        infe.extend(id.to_be_bytes());
        infe.extend([0, 0]);
        infe.extend(if id == 1 { b"grid" } else { b"hvc1" });
        infe.push(0);
        iinf.extend(bx(b"infe", &infe));
        let (start, len, props): (usize, usize, &[u8]) = if id == 1 {
            (0, 8, &[1, 2, 3])
        } else {
            let start = mdat.len();
            let (item, props): (&[u8], &[u8]) = if id <= count + 1 {
                dimg.extend(id.to_be_bytes());
                (RED, &[4, 0x85, 2, 3])
            } else {
                (BLUE, &[6, 0x87, 2, 3])
            };
            mdat.extend(item);
            (start, item.len(), props)
        };
        iloc.extend(id.to_be_bytes());
        iloc.extend([0, 0, 0, 1]);
        iloc.extend((start as u32).to_be_bytes());
        iloc.extend((len as u32).to_be_bytes());
        ipma.extend(id.to_be_bytes());
        ipma.push(props.len() as u8);
        ipma.extend(props);
    }
    let mut refs = bx(b"dimg", &dimg);
    if cover {
        refs.extend(bx(b"thmb", &[last.to_be_bytes(), [0, 1], [0, 1]].concat()));
    }
    let ispe = |w: u16, h: u16| full(b"ispe", &[u32::from(w).to_be_bytes(), u32::from(h).to_be_bytes()].concat());
    let mut props = [
        ispe(cols * 512, rows * 512),
        full(b"pixi", &[3, 8, 8, 8]),
        bx(b"colr", b"nclx\0\x01\0\x0d\0\x01\0"),
        ispe(512, 512),
        bx(b"hvcC", MAIN),
    ]
    .concat();
    if cover {
        props.extend(ispe(512, 256));
        props.extend(bx(b"hvcC", COVER));
    }
    let iprp = bx(b"iprp", &[bx(b"ipco", &props), full(b"ipma", &ipma)].concat());
    let meta = |loc: &[u8]| {
        full(
            b"meta",
            &[
                full(b"hdlr", b"\0\0\0\0pict\0\0\0\0\0\0\0\0\0\0\0\0\0"),
                full(b"pitm", &[0, 1]),
                full(b"iloc", loc),
                full(b"iinf", &iinf),
                full(b"iref", &refs),
                iprp.clone(),
            ]
            .concat(),
        )
    };
    let base = (ftyp.len() + meta(&iloc).len() + 8) as u32;
    for loc in iloc[4..].chunks_exact_mut(14) {
        let off = u32::from_be_bytes(loc[6..10].try_into().unwrap());
        loc[6..10].copy_from_slice(&(base + off).to_be_bytes());
    }
    [ftyp, meta(&iloc), bx(b"mdat", &mdat)].concat()
}

struct Sample(PathBuf);
impl Sample {
    fn new(cols: u16, cover: bool, pad: bool) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "heic277-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("grid.heic");
        let mut data = grid(cols, cover);
        if pad {
            data.extend(b"\0\0\0\0free");
        }
        std::fs::write(&path, &data).unwrap();
        if pad {
            std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_len((256 << 20) + 1).unwrap();
        }
        Self(path)
    }
    fn shot(&self) -> falcon_decode::Shot {
        falcon_decode::scan_folder(self.0.parent().unwrap()).unwrap().pop().unwrap()
    }
}
impl Drop for Sample {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_dir(self.0.parent().unwrap());
    }
}

#[test]
fn round277_windows_sources() {
    if !falcon_decode::wic_heif_codec_present() {
        eprintln!("SKIP no WIC HEIF");
        return;
    }
    for cover in [false, true] {
        let sample = Sample::new(16, cover, false);
        let shot = sample.shot();
        let probe = falcon_decode::probe_heic_codec(&sample.0);
        eprintln!("cover={cover}, {probe:?}");
        assert_eq!(probe.frame, Some((8192, 4096)));
        for (lane, long) in [(Lane::Thumb, 256), (Lane::Fast, 1024)] {
            let p = browse_frame_rgba(&shot, long, true, lane).unwrap();
            let gamut = falcon_decode::frame_source_gamut(&shot, p.source);
            eprintln!(
                "{lane:?} {long} {:?} {:?} {}x{} {gamut:?} {:?} stop={}",
                p.source,
                p.route,
                p.w,
                p.h,
                &p.rgba[..4],
                falcon_decode::heic_decode_at_scale_engages(&sample.0, long)
            );
            let thumb = cover && lane == Lane::Thumb;
            assert_eq!(
                p.source,
                if lane == Lane::Thumb && probe.thumb.is_some() {
                    FrameSource::EmbeddedPreview
                } else {
                    FrameSource::MainImage
                }
            );
            assert_eq!((p.w, p.h), (long, long / 2));
            eprintln!("range {:?} {:?}", p.rgba.chunks_exact(4).min(), p.rgba.chunks_exact(4).max());
            assert_eq!(gamut, falcon_color::Gamut::Srgb);
            let expected = if thumb { [0, 15, 255, 255] } else { [254, 23, 0, 255] };
            assert!(p.rgba.chunks_exact(4).all(|px| px == expected));
        }
    }
}

#[test]
fn round277_padded_grid() {
    let sample = Sample::new(2, false, true);
    let file = std::fs::File::open(&sample.0).unwrap();
    let len = file.metadata().unwrap().len();
    let read = std::cell::Cell::new(0);
    let mut reader = Counted(file, &read);
    let plan = TileInput::plan(&mut reader, len).unwrap();
    assert!(read.get() < 4096);
    let before = read.get();
    let src = plan.load().unwrap();
    assert_eq!(read.get() - before, 2 * RED.len() as u64);
    eprintln!("padded HEIC: {before} description bytes, {} total", read.get());
    assert_eq!(src.tiles.len(), 2);
    if falcon_decode::wic_heif_codec_present() {
        let shown = browse_frame_rgba(&sample.shot(), 256, true, Lane::Fast).unwrap();
        assert_eq!((shown.w, shown.h), (256, 128));
        assert!(shown.rgba.chunks_exact(4).all(|p| p == [254, 23, 0, 255]));
    }
    assert_eq!(falcon_decode::heif_decode_plan(&sample.0).unwrap().grid.display, (1024, 512));
}

#[test]
fn round277_wic_after_decline() {
    if !falcon_decode::wic_heif_codec_present() {
        eprintln!("SKIP no WIC HEIF");
        return;
    }
    let sample = Sample::new(2, false, false);
    let src = falcon_hwdec::tile_source(&sample.0).unwrap();
    assert_eq!(src.tiles.len(), 2);
    assert!(matches!(hw_decode_heic(&sample.0, Some(256), Lane::Fast), HwHeicAnswer::Declined));
    let p = browse_frame_rgba(&sample.shot(), 256, true, Lane::Fast).unwrap();
    eprintln!("WIC {:?} {}x{} {:?}", p.route, p.w, p.h, &p.rgba[..4]);
    assert_eq!(p.route, DecodeRoute::Cpu);
    assert_eq!((p.w, p.h), (256, 128));
}

#[test]
fn round277_card() {
    // The installed hook is process-wide. Keep it out of every other test.
    if std::env::var_os("FALCON_TEST_277_CHILD").is_none() {
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["round277_card", "--nocapture", "--test-threads=1"])
            .env("FALCON_TEST_277_CHILD", "1")
            .status()
            .unwrap();
        assert!(run.success());
        return;
    }
    if !probe_inner() {
        eprintln!("SKIP no hardware HEVC lane");
        return;
    }
    let sample = Sample::new(16, false, false);
    let input = TileInput::open(&sample.0).unwrap();
    let need = room::buffers(input.header(), input.payload(), (1024, 512), FinishOut::SourceRgb).unwrap();
    assert_eq!(input.payload().bytes, 128 * RED.len() as u64);
    assert!(need.assembly >= 8192 * 4096 * (4 + 1) + 8192 * 4096 / 2 + 4 * 1024 * (4096 + 512));
    assert!(need.host >= input.payload().bytes + 1024 * 512 * 7);
    eprintln!("128 tiles, {} bytes, {need:?}", input.payload().bytes);
    drop(input);

    let padded = Sample::new(2, false, true);
    let small = padded.shot();
    let sessions = SESSIONS_CREATED.load(Ordering::Relaxed);
    CARD_LIMIT.set(0);
    let fallback = browse_frame_rgba(&small, 256, true, Lane::Fast).unwrap();
    assert_eq!(fallback.route, DecodeRoute::Cpu);
    assert_eq!(SESSIONS_CREATED.load(Ordering::Relaxed), sessions);
    assert!(matches!(cached_tile_source(&padded.0), Ok(Input::Planned(..))));
    assert_eq!(room::held(), (0, 0));
    CARD_LIMIT.set(u64::MAX);
    let shown = browse_frame_rgba(&small, 256, true, Lane::Fast).unwrap();
    assert_eq!(shown.route, DecodeRoute::Hardware);
    assert_eq!((shown.w, shown.h), (256, 128));

    // The same cold photo can be declined by both sides. Only a memory
    // refusal reaches the worker and no replacement is sent for display.
    let cold = Sample::new(4, false, false);
    memory_refusal(&cold);
    assert!(matches!(cached_tile_source(&cold.0), Ok(Input::Planned(..))));
    assert!(memoised_decline(&cold.0, FinishOut::SourceRgb).is_none());

    let stop = Arc::new(AtomicBool::new(false));
    STOP.with_borrow_mut(|s| *s = Some(stop.clone()));
    falcon_decode::admission::with_room(need.host, || {
        let before = falcon_decode::admission::remaining();
        let result = falcon_decode::admission::run(&sample.0, None, stop.clone(), || {
            hw_decode_heic(&sample.0, Some(1024), Lane::Fast)
        });
        assert!(matches!(result, HwHeicAnswer::Superseded));
        assert!(stop.load(Ordering::Relaxed));
        assert_eq!(BOUNDARIES.get(), 2);
        assert_eq!(falcon_decode::admission::remaining(), before);
        assert_eq!(room::held(), (0, 0));
    });
    STOP.with_borrow_mut(|s| *s = None);
    let covered = Sample::new(16, true, false);
    for current in [&sample, &covered] {
        let shot = current.shot();
        for long in [256, 1024] {
            let p = browse_frame_rgba(&shot, long, true, Lane::Fast).unwrap();
            eprintln!("card {long} {:?} {:?} {}x{} {:?}", p.source, p.route, p.w, p.h, &p.rgba[..4]);
            assert_eq!(falcon_decode::frame_source_gamut(&shot, p.source), falcon_color::Gamut::Srgb);
            assert_eq!(p.source, FrameSource::MainImage);
            assert_eq!(p.route, DecodeRoute::Hardware);
            assert_eq!(BOUNDARIES.get() - 1, 128);
            assert_eq!(room::held(), (0, 0));
            assert_eq!((p.w, p.h), (long, long / 2));
            eprintln!("card range {:?} {:?}", p.rgba.chunks_exact(4).min(), p.rgba.chunks_exact(4).max());
            assert!(p.rgba.chunks_exact(4).all(|px| px == [255, 24, 0, 255]));
        }
    }
}

thread_local! {
    pub(super) static CARD_LIMIT:std::cell::Cell<u64>=const {std::cell::Cell::new(u64::MAX)};
    static BOUNDARIES:std::cell::Cell<usize>=const {std::cell::Cell::new(0)};
    static STOP:std::cell::RefCell<Option<Arc<AtomicBool>>>=const {std::cell::RefCell::new(None)};
}

pub(super) fn begin() {
    BOUNDARIES.set(0);
}
pub(super) fn boundary() {
    BOUNDARIES.set(BOUNDARIES.get() + 1);
    if BOUNDARIES.get() == 2 {
        STOP.with_borrow(|s| {
            if let Some(flag) = s {
                assert_eq!(falcon_decode::admission::remaining(), 0);
                assert!(room::held().0 > 0);
                flag.store(true, Ordering::Release);
            }
        });
    }
}

fn memory_refusal(sample: &Sample) {
    use crate::{FastTier, FastWorkerCtx};
    use std::sync::{atomic::AtomicU32, mpsc};
    let shots = vec![sample.shot()];
    let (thumb, _) = crate::png_pool_tests::context(shots);
    let fast = FastTier::new();
    let (tx, rx) = mpsc::sync_channel(4);
    let (derive_tx, _) = mpsc::sync_channel(1);
    let ctx = FastWorkerCtx {
        camera: None,
        pump: fast.pump.clone(),
        cur_atomic: Arc::new(AtomicUsize::new(0)),
        hover_ask: fast.hover_ask.clone(),
        tx,
        shots: thumb.shots,
        generation: thumb.generation,
        scrub_dim_atomic: Arc::new(AtomicU32::new(1280)),
        fast_super: Arc::new(AtomicBool::new(true)),
        async_blur: Arc::default(),
        frost_thumb: Arc::default(),
        frost_map: thumb.frost_map,
        frost_misses: Arc::default(),
        fast_decodes: Arc::default(),
        fast_memory: fast.memory.clone(),
        fast_failed: fast.failed.clone(),
        orient_cache: thumb.orient_cache,
        detail_dim: Arc::new(AtomicU32::new(2560)),
        adapt_max: 2880,
        raw_mode: Arc::default(),
        det_epoch: Arc::default(),
        derive_tx,
        cloud_skipped: thumb.cloud_skipped,
    };
    fast.pump.0.lock().unwrap().list.1 = ctx.shots.lock().unwrap().index().clone();
    falcon_decode::admission::with_room(1, || {
        assert!(!crate::run_fast_job(&ctx, 0, 1, false));
        assert!(rx.try_recv().is_err());
        assert!(fast.failed.lock().unwrap().is_empty());
        assert!(fast.memory.lock().unwrap().contains(&(0, 0)));
        assert_eq!(falcon_decode::admission::remaining(), 1);
    });
    assert_eq!(room::held(), (0, 0));
}

use std::io::{Read, Seek, SeekFrom};
struct Counted<'a>(std::fs::File, &'a std::cell::Cell<u64>);

impl Read for Counted<'_> {
    fn read(&mut self, dst: &mut [u8]) -> std::io::Result<usize> {
        let n = self.0.read(dst)?;
        self.1.set(self.1.get() + n as u64);
        Ok(n)
    }
}
impl Seek for Counted<'_> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.0.seek(pos)
    }
}

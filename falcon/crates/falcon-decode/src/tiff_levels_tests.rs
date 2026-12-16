//! A directory's pixel mark and the sequence of actual chunk decodes independently identify the source.
use super::*;
use std::cell::RefCell;

thread_local! {
    pub(crate) static DIRECTORY: Cell<u64> = const { Cell::new(0) };
    static READS: RefCell<Option<Vec<(u64,u32)>>> = const { RefCell::new(None) };
}

pub(crate) fn record(chunk: u32) {
    READS.with_borrow_mut(|v| {
        if let Some(v) = v {
            v.push((DIRECTORY.get(), chunk));
        }
    });
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Case {
    Top,
    Sub,
    Page,
    Mask,
    Shape,
    Model,
    Profile,
    Older,
    Turn,
    Multiple,
    Huge,
}

struct Pyramid {
    path: PathBuf,
    main: u64,
    level: u64,
    small: u64,
    main_chunks: u32,
}

impl Drop for Pyramid {
    fn drop(&mut self) {
        GAP.set(0);
        READS.take();
        fs::remove_file(&self.path).unwrap();
    }
}

const TILE: u32 = 512;
const MAIN: u8 = 100;
const LEVEL: u8 = 106;
const SMALL: u8 = 112;

impl Pyramid {
    fn new(case: Case, big: bool) -> Self {
        let path = std::env::temp_dir().join(format!(
            "levels-{}-{:?}.tif",
            std::process::id(),
            std::thread::current().id()
        ));
        let mut f = File::create(&path).unwrap();
        let word = if big { 8 } else { 4 };
        let gap = if big { 1u64 << 32 } else { 0 };
        GAP.set(gap);
        f.write_all(if big { b"II+\0\x08\0\0\0" as &[u8] } else { b"II*\0" }).unwrap();
        f.write_all(&[0; 8][..word]).unwrap();
        // Write children first. Every tile owns a distinct compressed range.
        let mut page = |w: u32, h: u32, mark: u8, next: u64, child: u64| {
            let reduced = mark != MAIN;
            let channels = if reduced && case == Case::Model { 1 } else { 3 };
            let count = w.div_ceil(TILE) * h.div_ceil(TILE);
            let payload =
                miniz_oxide::deflate::compress_to_vec_zlib(&vec![mark; (TILE * TILE * channels) as usize], 2);
            let mut offsets = vec![];
            for _ in 0..count {
                offsets.push(f.stream_position().unwrap() + gap);
                f.write_all(&payload).unwrap();
            }
            let mut tags = Vec::new();
            let mut add = |tag: u16, ty: u16, values: Vec<u64>| {
                let unit = match ty {
                    2 | 7 => 1,
                    3 => 2,
                    4 | 13 => 4,
                    _ => 8,
                };
                let mut bytes = Vec::new();
                for v in &values {
                    bytes.extend(&v.to_le_bytes()[..unit]);
                }
                if bytes.len() > word {
                    let at = f.stream_position().unwrap() + gap;
                    f.write_all(&bytes).unwrap();
                    bytes = at.to_le_bytes()[..word].to_vec();
                }
                bytes.resize(word, 0);
                tags.extend(tag.to_le_bytes());
                tags.extend(ty.to_le_bytes());
                tags.extend(&(values.len() as u64).to_le_bytes()[..word]);
                tags.extend(bytes);
            };
            if reduced && case != Case::Page {
                add(254, 4, vec![if case == Case::Mask { 5 } else { 1 }]);
            }
            add(256, 4, vec![w.into()]);
            add(257, 4, vec![h.into()]);
            add(258, 3, vec![8; channels as usize]);
            add(259, 3, vec![8]);
            add(262, 3, vec![if channels == 1 { 1 } else { 2 }]);
            add(274, 3, vec![if reduced && case == Case::Turn { 6 } else { 1 }]);
            add(277, 3, vec![channels.into()]);
            let date =
                if reduced && case == Case::Older { b"2026:12:10 12:00:00\0" } else { b"2026:12:11 12:00:00\0" };
            add(306, 2, date.iter().copied().map(u64::from).collect());
            add(322, 4, vec![TILE.into()]);
            add(323, 4, vec![TILE.into()]);
            let ty = if big { 16 } else { 4 };
            add(324, ty, offsets);
            add(325, ty, vec![payload.len() as u64; count as usize]);
            if child != 0 {
                add(330, if big { 18 } else { 13 }, vec![child]);
            }
            if case == Case::Profile {
                use falcon_color::{icc_bytes_for_gamut, Gamut};
                let profile =
                    icc_bytes_for_gamut(if reduced { Gamut::DisplayP3 } else { Gamut::AdobeRgb }).unwrap();
                add(34675, 7, profile.iter().copied().map(u64::from).collect());
            }
            let at = f.stream_position().unwrap() + gap;
            let n = (tags.len() / (4 + 2 * word)) as u64;
            f.write_all(&n.to_le_bytes()[..if big { 8 } else { 2 }]).unwrap();
            f.write_all(&tags).unwrap();
            f.write_all(&next.to_le_bytes()[..word]).unwrap();
            (at, count)
        };
        let small = if case == Case::Multiple { page(1024, 512, SMALL, 0, 0).0 } else { 0 };
        let (level, _) = page(4096, if case == Case::Shape { 1536 } else { 2048 }, LEVEL, small, 0);
        let w = if case == Case::Huge { 81920 } else { 8192 };
        let (next, child) = if case == Case::Sub { (0, level) } else { (level, 0) };
        let (main, main_chunks) = page(w, w / 2, MAIN, next, child);
        f.seek(SeekFrom::Start(word as u64)).unwrap();
        f.write_all(&main.to_le_bytes()[..word]).unwrap();
        READS.replace(Some(Vec::new()));
        Self { path, main, level, small, main_chunks }
    }

    fn check(&self, mark: u8) {
        let (dir, count) = match mark {
            MAIN => (self.main, self.main_chunks),
            LEVEL => (self.level, 32),
            SMALL => (self.small, 2),
            _ => unreachable!(),
        };
        let reads = READS.replace(Some(Vec::new())).unwrap();
        assert_eq!(reads.len(), count as usize, "unexpected number of chunks");
        assert!(reads.into_iter().eq((0..count).map(|i| (dir, i))), "wrong directory or repeated chunk");
    }

    fn single(&self, long: u32, mark: u8) {
        let f = request(&shot(&self.path), long).unwrap();
        assert_eq!((f.w, f.h), (long, long / 2));
        assert_eq!(f.rgba[0], mark);
        self.check(mark);
    }
}

fn levels(case: Case, big: bool) {
    let p = Pyramid::new(case, big);
    if big {
        assert!(p.level > u64::from(u32::MAX));
    }
    p.single(256, LEVEL);
    p.single(1920, LEVEL);
    let mut kept = None;
    let photo = shot(&p.path);
    let base = library_row_pair(&photo, [256, 1920], &mut kept).unwrap().unwrap();
    let upgrade = kept_frame(kept.as_ref(), &photo, 1920).unwrap().unwrap();
    assert_eq!((base.w, base.rgba[0], upgrade.w, upgrade.rgba[0]), (256, LEVEL, 1920, LEVEL));
    p.check(LEVEL);
    p.single(6144, MAIN);
}

#[test]
fn round275_top() {
    levels(Case::Top, false);
}
#[test]
fn round275_sub() {
    levels(Case::Sub, false);
}
#[test]
fn round275_big() {
    levels(Case::Sub, true);
    levels(Case::Top, true);
}
#[test]
fn round275_guards() {
    for case in [Case::Page, Case::Mask, Case::Shape, Case::Model, Case::Profile, Case::Older, Case::Turn] {
        Pyramid::new(case, false).single(256, MAIN);
    }
}
#[test]
fn round275_zoom() {
    let p = Pyramid::new(Case::Top, false);
    let (pixels, w, h) = decode_tiff_rgb_crate(&p.path, Keep::NONE).unwrap();
    assert_eq!((w, h, pixels.into_rgb8().unwrap()[0]), (8192, 4096, MAIN));
    p.check(MAIN);
}
#[test]
fn round275_smallest_and_separate() {
    let p = Pyramid::new(Case::Multiple, false);
    let mut kept = None;
    let base = library_row_pair(&shot(&p.path), [256, 1920], &mut kept).unwrap().unwrap();
    assert_eq!(base.rgba[0], SMALL);
    p.check(SMALL);
    assert!(kept.is_none());
    p.single(1920, LEVEL);
    p.single(4096, LEVEL);
}
#[test]
fn round275_cost() {
    let p = Pyramid::new(Case::Huge, false);
    let input = admission::Input::open(&shot(&p.path)).unwrap().unwrap();
    let facts = &input.head.facts;
    let price = admission::Target::thumbnail(256).cost(facts, input.len_bytes());
    let level = facts.preview.level(256).unwrap();
    assert_eq!(level.offset, p.level);
    assert_eq!(price.work, level.encoded + 4096 * 2048 * 4 + 256 * 128);
    assert!(price.work < 50_000_000, "{price:?}");
    eprintln!("level work {} peak {}", price.work, price.peak);
    assert_eq!(price, admission::tiff_cost(facts, input.len_bytes(), &[256]).unwrap());
    assert!(price.peak < 256 * 1024 * 1024);
}

#[test]
fn round279_below_fit_and_same_picture() {
    for (case, cap) in [
        (Case::Top, 8192),
        (Case::Shape, 4096),
        (Case::Model, 4096),
        (Case::Profile, 4096),
        (Case::Older, 4096),
        (Case::Multiple, 4096),
    ] {
        let p = Pyramid::new(case, false);
        let source = shot(&p.path);
        let input = admission::Input::open(&source).unwrap();
        if case == Case::Multiple {
            let i = input.as_ref().unwrap();
            eprintln!(
                "TIFF length {}, levels {:?}",
                i.len_bytes(),
                i.head
                    .facts
                    .preview
                    .levels
                    .as_ref()
                    .unwrap()
                    .iter()
                    .map(|l| (l.size, l.encoded))
                    .collect::<Vec<_>>()
            );
        }
        let mut first = None;
        let pic = admission::run(&p.path, input, Arc::default(), || {
            first_picture::browse(&source, 6144, true, cap, |size, frame| {
                assert_eq!(size, (8192, 4096));
                p.check(LEVEL);
                assert!(first.replace((frame.w, frame.h, frame.rgba[0])).is_none());
            })
        })
        .unwrap()
        .unwrap();
        assert_eq!(first, (case == Case::Multiple).then_some((4096, 2048, LEVEL)), "{case:?}");
        assert_eq!((pic.w, pic.rgba[0]), (6144, MAIN));
        p.check(MAIN);
    }
}

#[test]
fn round279_sparse_independent_strips() {
    let path = std::env::temp_dir().join(format!("sparse279-{}.tif", std::process::id()));
    Page { w: 2048, h: 1024, band: 1, ..RGB }.write(&path);
    let photo = shot(&path);
    READS.replace(Some(Vec::new()));
    let input = admission::Input::open(&photo).unwrap();
    let mut first = None;
    let proper = admission::run(&path, input, Arc::default(), || {
        first_picture::browse(&photo, 512, true, 1024, |size, frame| {
            assert_eq!(size, (2048, 1024));
            let reads = READS.replace(Some(Vec::new())).unwrap();
            first = Some((frame.w, frame.h, reads.len()));
            assert!(reads.first().unwrap().1 < 8 && reads.last().unwrap().1 >= 1016);
        })
    })
    .unwrap()
    .unwrap();
    assert_eq!(first, Some((256, 128, 128)));
    assert_eq!(READS.take().unwrap().len(), 1024);
    assert_eq!(proper.w, 512);
    fs::remove_file(path).unwrap();
}

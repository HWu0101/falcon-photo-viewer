use crate::*;
use std::cell::Cell;
use std::sync::{atomic::Ordering, Arc};

thread_local! {
    static FED: Cell<usize> = const { Cell::new(0) };
    static STOP: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn feed(used: usize) {
    FED.set(FED.get() + used);
    if STOP.get() && used != 0 {
        admission::stop().unwrap().store(true, Ordering::Release);
    }
}

fn sample(name: &str) -> Shot {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/jxl_tests").join(name);
    Shot { kind: SrcKind::Jxl, ..tiff_band_pixels_tests::shot(&path) }
}

fn check(name: &str, cap: u32, want: bool) -> Result<Option<roll_thumb::Frame>> {
    let shot = sample(name);
    let length = shot.jpg.as_ref().unwrap().metadata()?.len() as usize;
    let proper = browse_frame_rgba(&shot, 128, true, Lane::Fast)?;
    let gamut = try_shot_source_gamut(&shot)?;
    let dimensions = jxl_dimensions(shot.jpg.as_ref().unwrap()).unwrap();
    FED.set(0);
    let mut early = None;
    let result = first_picture::browse(&shot, 128, true, cap, |size, frame| {
        assert!(early.is_none());
        assert_eq!(size, dimensions);
        assert_eq!((frame.w, frame.h), (proper.w, proper.h));
        assert_eq!(frame.gamut, gamut);
        eprintln!("first {} of {} bytes, {:?}, {:?}", FED.get(), length, size, gamut);
        assert!((1..=length / 4).contains(&FED.get()));
        if name == "turn.jxl" {
            // Six header bytes, 11 frame header/TOC bytes, 147 LF global, 2097 LF group.
            assert_eq!(FED.get(), 2261);
        }
        assert!(frame.rgba != proper.rgba);
        early = Some(frame);
    })?
    .unwrap();
    assert_eq!(FED.get(), length);
    assert!(result.rgba == proper.rgba);
    assert_eq!(early.is_some(), want);
    Ok(early)
}

#[test]
fn round280_first_then_identical_proper() -> Result<()> {
    let picture = check("turn.jxl", 511, true)?.unwrap();
    assert_eq!((picture.w, picture.h), (64, 128));
    for (x, y) in [(10, 12), (52, 12), (10, 106), (52, 106)] {
        let at = (y * 64 + x) * 4;
        assert_eq!(picture.rgba[at] > 125, y < 64);
        assert_eq!(picture.rgba[at + 1] > 115, x >= 32);
    }
    Ok(())
}

#[test]
fn round280_small_and_modular_stay_single() -> Result<()> {
    check("turn.jxl", 512, false)?;
    check("lossless.jxl", 64, false)?;
    Ok(())
}

#[test]
fn round280_alpha() -> Result<()> {
    let picture = check("alpha.jxl", 128, true)?.unwrap();
    let at = |x: usize| &picture.rgba[(128 * 48 + x) * 4..][..4];
    assert_eq!(at(15), [255; 4]);
    assert!((140..180).contains(&at(48)[1]));
    assert!(at(96)[1] < 100);
    Ok(())
}

#[test]
fn round280_profile() -> Result<()> {
    let bytes = include_bytes!("icc1.jxl");
    assert!(read_jxl_header(bytes)?.0.original_icc().is_some());
    let picture = check("icc1.jxl", 256, true)?.unwrap();
    assert_eq!(picture.gamut, falcon_color::Gamut::DisplayP3);
    Ok(())
}

#[test]
fn round280_stop_in_first_part() {
    let shot = sample("turn.jxl");
    let stop = Arc::new(AtomicBool::new(false));
    admission::with_room(64 << 20, || {
        FED.set(0);
        STOP.set(true);
        let res = admission::run(shot.jpg.as_ref().unwrap(), None, stop.clone(), || {
            first_picture::browse(&shot, 128, true, 256, |_, _| panic!("published after stop"))
        });
        STOP.set(false);
        assert!(stop.load(Ordering::Acquire) && res.is_err());
        assert!((1..=JXL_TURN.len() / 4).contains(&FED.get()));
        assert_eq!(admission::account().held_bytes(), 0);
    });
}

#[test]
fn round280_cost() -> Result<()> {
    let shot = sample("turn.jxl");
    let base = JXL_TURN.len() as u64 + 256 * 1024 + 512 * 256 * (36 + 3);
    for (cap, room, want) in [(512, base, false), (511, base, false), (511, 64 << 20, true)] {
        admission::with_room(room, || -> Result<()> {
            let mut offered = false;
            first_picture::browse(&shot, 128, true, cap, |_, frame| {
                offered = true;
                assert!(admission::account().held_bytes() >= base + frame.rgba.len() as u64);
            })?
            .unwrap();
            assert_eq!(offered, want);
            assert_eq!(admission::account().held_bytes(), 0);
            Ok(())
        })?;
    }
    Ok(())
}

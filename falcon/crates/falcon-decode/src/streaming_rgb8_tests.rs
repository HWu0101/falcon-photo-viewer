use super::*;
use crate::{
    long_fit, resize_rgb8_into, FilterType, Image, PixelType, ResizeAlg, ResizeOptions, Resizer,
};
use fast_image_resize::{images::ImageRef, CpuExtensions};
use std::sync::atomic::Ordering;

fn generated((w, h): Size) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(w as usize * h as usize * 3);
    let mut noise = 247u32;
    for y in 0..h {
        for x in 0..w {
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            let gradient =
                ((u64::from(x) + u64::from(y)) * 255 / (u64::from(w) + u64::from(h))) as u8;
            let pixel = if x % 53 == 1 || y % 64 == 0 {
                [255, 0, 17]
            } else {
                [
                    (noise >> 24) as u8,
                    gradient,
                    if x < w / 2 { 1 } else { 254 },
                ]
            };
            rgb.extend_from_slice(&pixel);
        }
    }
    rgb
}

fn modes() -> impl Iterator<Item = CpuExtensions> {
    [
        CpuExtensions::None,
        #[cfg(target_arch = "x86_64")]
        CpuExtensions::Sse4_1,
        #[cfg(target_arch = "x86_64")]
        CpuExtensions::Avx2,
        #[cfg(target_arch = "aarch64")]
        CpuExtensions::Neon,
    ]
    .into_iter()
    .filter(CpuExtensions::is_supported)
}

fn forced(rgb: &[u8], (w, h): Size, (nw, nh): Size, mode: CpuExtensions) -> Vec<u8> {
    let src = ImageRef::new(w, h, rgb, PixelType::U8x3).unwrap();
    let mut dst = Image::new(nw, nh, PixelType::U8x3);
    let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
    let mut resizer = Resizer::new();
    // SAFETY: modes() only yields extensions supported by the running CPU.
    unsafe {
        resizer.set_cpu_extensions(mode);
    }
    resizer.resize(&src, &mut dst, &opts).unwrap();
    dst.into_vec()
}

fn equal(actual: &[u8], expected: &[u8], context: impl std::fmt::Debug) {
    assert_eq!(actual.len(), expected.len(), "{context:?}");
    if let Some(i) = actual.iter().zip(expected).position(|(a, b)| a != b) {
        panic!("{context:?} byte {i}: {} vs {}", actual[i], expected[i]);
    }
}

fn compare(source: Size, targets: &[Size]) {
    let bound = peak_bytes(source, targets).unwrap();
    let rgb = generated(source);
    let mut references = Vec::new();
    for &size in targets {
        let reference = resize_rgb8_into(&rgb, source.0, source.1, size.0, size.1).unwrap();
        for mode in modes() {
            equal(
                &forced(&rgb, source, size, mode),
                &reference,
                (source, size, mode),
            );
        }
        references.push(reference);
    }
    let flag = AtomicBool::new(false);
    for chunk in [1, 7, 64, source.1 as usize] {
        let mut pass = Reducer::new(source).unwrap();
        for (id, &size) in targets.iter().enumerate() {
            assert_eq!(
                pass.subscribe(size, &flag).unwrap(),
                Registration::Registered(id)
            );
        }
        let peak = pass.reserved_bytes();
        assert!(peak <= bound);
        if source == (12288, 8192) && chunk == 1 {
            eprintln!("combined reducer reservations {peak}, upfront {bound}, packed source {}, modes {:?}",rgb.len(),modes().collect::<Vec<_>>());
            assert!(bound < rgb.len());
        }
        let mut delivered = vec![false; targets.len()];
        let mut rows = rgb.chunks(chunk * source.0 as usize * 3).peekable();
        while let Some(part) = rows.next() {
            let flow = pass
                .push(part, &flag, |id, picture| {
                    assert!(!delivered[id]);
                    delivered[id] = true;
                    assert_eq!(picture.size, targets[id]);
                    equal(&picture.rgb, &references[id], (source, targets[id], chunk));
                })
                .unwrap();
            assert_eq!(
                flow,
                if rows.peek().is_none() {
                    Flow::Stop
                } else {
                    Flow::MoreRows
                }
            );
        }
        assert!(delivered.into_iter().all(|done| done));
    }
}

#[test]
fn two_targets_and_geometry() {
    for (source, targets) in [
        ((37, 25), vec![(7, 4), (19, 17)]),
        ((197, 301), vec![long_fit(197, 301, 256).unwrap(), (23, 41)]),
        ((257, 193), vec![(256, 192), (257, 61), (59, 193)]),
        ((4051, 1), vec![long_fit(4051, 1, 1920).unwrap(), (33, 1)]),
        ((1, 347), vec![(1, 256), (1, 73)]),
    ] {
        compare(source, &targets);
    }
}

#[test]
fn huge_three_sizes() {
    let source = (12288, 8192);
    compare(
        source,
        &[256, 1920, 7680].map(|long| long_fit(source.0, source.1, long).unwrap()),
    );
}

#[test]
fn subscriber_boundaries() {
    let source = (47, 35);
    let rgb = generated(source);
    let mid = 17 * 47 * 3;
    let next = mid + 47 * 3;
    let stop = AtomicBool::new(false);
    let cancel = AtomicBool::new(false);
    let mut pass = Reducer::new(source).unwrap();
    pass.subscribe((7, 4), &cancel).unwrap();
    pass.subscribe((31, 19), &stop).unwrap();
    assert_eq!(
        pass.push(&rgb[..47 * 3], &stop, |_, _| panic!()).unwrap(),
        Flow::MoreRows
    );
    assert_eq!(
        pass.subscribe((5, 3), &stop).unwrap(),
        Registration::NeedsSeparatePass
    );
    assert_eq!(
        pass.push(&rgb[47 * 3..mid], &stop, |_, _| panic!())
            .unwrap(),
        Flow::MoreRows
    );
    let before = pass.reserved_bytes();
    cancel.store(true, Ordering::Relaxed);
    assert_eq!(
        pass.push(&rgb[mid..next], &stop, |_, _| panic!()).unwrap(),
        Flow::MoreRows
    );
    assert_eq!(
        before - pass.reserved_bytes(),
        TargetLayout::new(source, (7, 4)).unwrap().bytes().unwrap()
    );
    let mut delivered = false;
    assert_eq!(
        pass.push(&rgb[next..], &stop, |id, picture| {
            assert_eq!(id, 1);
            equal(
                &picture.rgb,
                &resize_rgb8_into(&rgb, 47, 35, 31, 19).unwrap(),
                "survivor",
            );
            delivered = true;
        })
        .unwrap(),
        Flow::Stop
    );
    assert!(delivered);
    assert_eq!(pass.reserved_bytes(), 0);

    for stop_whole_pass in [false, true] {
        cancel.store(false, Ordering::Relaxed);
        stop.store(false, Ordering::Relaxed);
        let mut pass = Reducer::new(source).unwrap();
        pass.subscribe((7, 4), &cancel).unwrap();
        pass.push(&rgb[..mid], &stop, |_, _| panic!()).unwrap();
        if stop_whole_pass { &stop } else { &cancel }.store(true, Ordering::Relaxed);
        assert_eq!(
            pass.push(&rgb[mid..], &stop, |_, _| panic!()).unwrap(),
            Flow::Stop
        );
        assert_eq!(pass.row, 17);
        assert_eq!(pass.reserved_bytes(), 0);
    }

    // The first handoff can withdraw the second subscriber on the very same row.
    stop.store(false, Ordering::Relaxed);
    cancel.store(false, Ordering::Relaxed);
    let mut pass = Reducer::new(source).unwrap();
    pass.subscribe((7, 4), &stop).unwrap();
    pass.subscribe((31, 19), &cancel).unwrap();
    let mut ids = Vec::new();
    assert_eq!(
        pass.push(&rgb, &stop, |id, _| {
            ids.push(id);
            cancel.store(true, Ordering::Relaxed);
        })
        .unwrap(),
        Flow::Stop
    );
    assert_eq!(ids, [0]);
}

#[test]
fn each_reservation_is_recoverable() {
    let flag = AtomicBool::new(false);
    let attempt = || -> Result<()> {
        let mut pass = Reducer::new((17, 15))?;
        pass.subscribe((7, 5), &flag)?;
        pass.subscribe((13, 9), &flag)?;
        let mut count = 0;
        pass.push(&[123; 17 * 15 * 3], &flag, |_, p| {
            assert!(p.rgb.iter().all(|&b| b == 123));
            count += 1;
        })?;
        assert_eq!(count, 2);
        Ok(())
    };
    for index in 0..100 {
        FAILURE.set(Some(index));
        let result = attempt();
        FAILURE.set(None);
        match result {
            Ok(()) => {
                assert!(index > 0);
                eprintln!("injected failures at all {index} reservations");
                return;
            }
            Err(error) => {
                assert!(
                    crate::decode::is_oom(&error),
                    "reservation {index}: {error}"
                );
                assert!(matches!(
                    error.downcast_ref::<DecodeError>(),
                    Some(DecodeError::Oom)
                ));
            }
        }
        attempt().unwrap();
    }
    panic!("reservation enumeration did not finish");
}

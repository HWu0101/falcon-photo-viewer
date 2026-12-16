#[path = "../../test-support/hw_child.rs"]
mod hw_child;
use super::*;
use falcon_decode::{jpeg_allocation_probe::FAIL, SrcKind};

struct Picture(Shot);
impl Picture {
    fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("generated-{}-{label}.jpg", std::process::id()));
        let mut jpeg = Vec::new();
        let rgb: Vec<u8> = (0..128 * 96 * 3).map(|i| (i * 11 + i / 17) as u8).collect();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode(&rgb, 128, 96, image::ExtendedColorType::Rgb8)
            .unwrap();
        assert!((4097..16000).contains(&jpeg.len()));
        jpeg.resize(16000, 0);
        std::fs::write(&path, jpeg).unwrap();
        Self(Shot {
            id: 0,
            name: "generated".into(),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(path),
            kind: SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
    }
    fn path(&self) -> &std::path::Path {
        self.0.jpg.as_deref().unwrap()
    }
}
impl Drop for Picture {
    fn drop(&mut self) {
        std::fs::remove_file(self.path()).unwrap();
    }
}

fn card() -> Option<NvJpegDecoder> {
    let decoder = NvJpegDecoder::create(Arc::new(AtomicBool::new(true)));
    if decoder.is_none() {
        eprintln!("SKIP: hardware JPEG decoder unavailable");
    }
    decoder
}

// Swallowing input OOM as Unsupported would start a second decode.
#[test]
fn card_input_refusal_is_terminal() {
    if !hw_child::run_here(module_path!(), "card_input_refusal_is_terminal") {
        return;
    }
    let Some(mut dec) = card() else { return };
    let p = Picture::new("input");
    FAIL.set(Some("metadata"));
    assert!(matches!(dec.decode_full(&p.0), Err(DecodeError::Oom)));
    assert_eq!(FAIL.take(), None);
    FAIL.set(Some("input"));
    assert!(matches!(
        dec.decode_scaled_reusing(&p.0, 128, &mut Vec::new()),
        Err(DecodeError::Oom)
    ));
    assert!(FAIL.take().is_none());
    assert!(matches!(
        dec.decode_full(&p.0),
        Ok(DecodedPixels::Rgb8 { w: 128, h: 96, .. })
    ));
}

// A progressive header should never reach the contiguous input reservation.
#[test]
fn declined_header_spends_no_input() {
    if !hw_child::run_here(module_path!(), "declined_header_spends_no_input") {
        return;
    }
    let Some(mut dec) = card() else { return };
    let p = Picture::new("header");
    let mut jpeg = std::fs::read(p.path()).unwrap();
    let sof = jpeg.windows(2).position(|b| b == [255, 192]).unwrap();
    jpeg[sof + 1] = 194;
    std::fs::write(p.path(), jpeg).unwrap();
    std::fs::File::options()
        .write(true)
        .open(p.path())
        .unwrap()
        .set_len(600_000_001)
        .unwrap();
    FAIL.set(Some("input"));
    assert!(matches!(
        dec.decode_full(&p.0),
        Err(DecodeError::Unsupported)
    ));
    assert_eq!(FAIL.take(), Some("input"));
}

// Reopening after a hardware miss would spend the injected CPU file-reader reservation.
#[test]
fn unsupported_uses_the_one_card_read() {
    if !hw_child::run_here(module_path!(), "unsupported_uses_the_one_card_read") {
        return;
    }
    let Some(mut dec) = card() else { return };
    let p = Picture::new("borrow");
    let count = &falcon_decode::jpeg_allocation_probe::CARD_READ;
    count.set(0);
    let mut source = falcon_decode::CardJpeg::open(&p.0, Vec::new()).unwrap();
    REFUSE.set(Some("unsupported"));
    let result = dec.attempt(&mut source, 0, true, || false, || FAIL.set(Some("input")));
    assert!(matches!(result, Err(DecodeError::Unsupported)));
    let result = source.cpu(None).unwrap();
    assert_eq!(result.1, 128);
    assert_eq!(count.get(), 16000);
    assert_eq!(FAIL.take(), Some("input"));
}

#[test]
fn hardware_decodes_a_control() {
    if !hw_child::run_here(module_path!(), "hardware_decodes_a_control") {
        return;
    }
    let Some(mut dec) = card() else { return };
    let p = Picture::new("control");
    assert!(matches!(
        dec.decode_scaled(&p.0, 128),
        Ok(DecodedPixels::PlanarYuv { w: 128, h: 96, .. })
    ));
    assert!(matches!(
        dec.decode_scaled(&p.0, 64),
        Ok(DecodedPixels::Rgb8 { w: 64, h: 48, .. })
    ));
}

// Replacing any checked host buffer with vec! leaves its failure unconsumed.
#[test]
fn plane_and_device_refusals_stop_without_rgb_retry() {
    if !hw_child::run_here(
        module_path!(),
        "plane_and_device_refusals_stop_without_rgb_retry",
    ) {
        return;
    }
    let Some(mut dec) = card() else { return };
    let p = Picture::new("planes");
    for site in ["y", "cb", "cr", "device", "rgb"] {
        REFUSE.set(Some(site));
        let result = dec.decode_scaled(&p.0, if site == "rgb" { 64 } else { 128 });
        let expected = if site == "device" { DecodeError::Device } else { DecodeError::Oom };
        assert_eq!(result.err(), Some(expected), "{site}");
        assert_eq!(REFUSE.take(), None);
        assert!(dec.decode_full(&p.0).is_ok());
    }
}

// The header query includes padded output and retained device capacity.
// A refusal here must precede any contiguous-input reservation.
#[test]
fn pressure_precedes_the_contiguous_read() {
    if !hw_child::run_here(module_path!(), "pressure_precedes_the_contiguous_read") {
        return;
    }
    let Some(mut dec) = card() else { return };
    let p = Picture::new("limits");
    for site in ["host-room", "device-room"] {
        let mut source = None;
        REFUSE.set(Some(site));
        FAIL.set(Some("input"));
        let result = dec.request(
            &mut source,
            &p.0,
            Vec::new(),
            Request::Detail {
                target: 128,
                yuv: true,
            },
            || false,
            || {},
        );
        let expected = if site == "device-room" { DecodeError::Device } else { DecodeError::Oom };
        assert_eq!(result.err(), Some(expected), "{site}");
        assert_eq!(REFUSE.take(), None);
        assert_eq!(FAIL.take(), Some("input"));
        assert_eq!(source.unwrap().remaining(), 16000 - 4096);
    }
}

// The same bytes must reach the portable detail finish after both hardware
// layouts decline. Reopening, losing the DCT stop or retrying OOM fails here.
#[test]
fn detail_and_zoom_share_only_the_current_request() {
    if !hw_child::run_here(
        module_path!(),
        "detail_and_zoom_share_only_the_current_request",
    ) {
        return;
    }
    let Some(mut dec) = card() else { return };
    let p = Picture::new("requests");
    for target in [0, 60, 46] {
        let zoom = target == 0;
        let expected = (!zoom).then(|| falcon_decode::fast_frame_rgba(&p.0, target, true).unwrap());
        let count = &falcon_decode::jpeg_allocation_probe::CARD_READ;
        count.set(0);
        let mut input = None;
        for mode in if zoom {
            vec![Request::Planes, Request::Rgb]
        } else {
            vec![Request::Detail {
                target,
                yuv: false,
            }]
        } {
            REFUSE.set(Some("unsupported"));
            assert!(matches!(
                dec.request(&mut input, &p.0, Vec::new(), mode, || false, || {}),
                Ok(None)
            ));
            assert_eq!(REFUSE.take(), None);
        }
        FAIL.set(Some("input"));
        if zoom {
            let actual = input.unwrap().cpu(None).unwrap();
            assert_eq!((actual.1, actual.2), (128, 96));
        } else {
            let f = input.unwrap().cpu_detail(target).unwrap().unwrap();
            assert_eq!((f.rgba, f.w, f.h), expected.unwrap());
        }
        assert_eq!(FAIL.take(), Some("input"));
        assert_eq!(count.get(), 16000);
    }
    // Neither a refusal in another layout nor one for a previous version sticks.
    assert!(dec.decode_yuv(&p.0).is_ok());
}

#[test]
fn pressure_cancellation_replacement_and_damage_are_distinct() {
    if !hw_child::run_here(
        module_path!(),
        "pressure_cancellation_replacement_and_damage_are_distinct",
    ) {
        return;
    }
    let Some(mut dec) = card() else { return };
    let p = Picture::new("states");
    let stop = std::cell::Cell::new(false);
    let mut input = None;
    assert!(matches!(
        dec.request(
            &mut input,
            &p.0,
            Vec::new(),
            Request::Rgb,
            || stop.get(),
            || stop.set(true)
        ),
        Err(DecodeError::Cancelled)
    ));
    let mut input = None;
    let replaced = dec.request(
        &mut input,
        &p.0,
        Vec::new(),
        Request::Rgb,
        || false,
        || {
            std::fs::write(p.path(), [255, 216, 255, 217]).unwrap();
        },
    );
    assert!(matches!(replaced, Err(DecodeError::Changed)));
    assert!(matches!(
        input.unwrap().cpu(None),
        Err(DecodeError::Changed)
    ));
    let mut broken = None;
    assert!(matches!(
        dec.request(&mut broken, &p.0, Vec::new(), Request::Rgb, || false, || {}),
        Err(DecodeError::Corrupt)
    ));
    assert!(matches!(
        broken.unwrap().cpu(None),
        Err(DecodeError::Corrupt)
    ));
    for status in [4, 5, 6, 8] {
        assert_eq!(nv(status), Err(DecodeError::Device));
    }
    assert_eq!(nv(3), Err(DecodeError::Corrupt));
    assert_eq!(nv(10), Err(DecodeError::Corrupt));
    assert_eq!(cuda(2), Err(DecodeError::Device));
}

#[test]
fn even_a_failed_host_reservation_drains_submitted_work() {
    let mut drained = 0;
    let result = receive_yuv_planes(
        None,
        || Err(DecodeError::Oom),
        || {
            drained += 1;
            Ok(())
        },
        |_, _| panic!("copy"),
    );
    assert!(matches!(result, Err(DecodeError::Oom)));
    assert_eq!(drained, 1);
}

#[test]
fn card_fault_hands_the_processor_one_complete_read() {
    if !hw_child::run_here(module_path!(), "card_fault_hands_the_processor_one_complete_read") {
        return;
    }
    let Some(mut dec) = card() else { return };
    let p = Picture::new("card-fault");
    let count = &falcon_decode::jpeg_allocation_probe::CARD_READ;
    for site in ["device", "execution"] {
        for mode in [Request::Detail { target: 64, yuv: true }, Request::Planes, Request::Rgb] {
            let detail = matches!(mode, Request::Detail { .. });
            count.set(0);
            REFUSE.set(Some(site));
            let mut input = None;
            let result = dec.request(&mut input, &p.0, Vec::new(), mode, || false, || {});
            assert!(matches!(result, Err(DecodeError::Device)), "{site}");
            assert_eq!(REFUSE.take(), None);
            let source = input.unwrap();
            assert_eq!(source.remaining(), 0);
            FAIL.set(Some("input"));
            if detail {
                let frame = source.cpu_detail(64).unwrap().unwrap();
                assert_eq!((frame.w, frame.h), (64, 48));
            } else {
                let (_, w, h) = source.cpu(None).unwrap();
                assert_eq!((w, h), (128, 96));
            }
            assert_eq!(FAIL.take(), Some("input"));
            assert_eq!(count.get(), 16000);
        }
    }
}

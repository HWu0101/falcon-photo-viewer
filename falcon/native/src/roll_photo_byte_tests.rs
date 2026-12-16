//! Pin the pixels published to the photo view while its thumbnail source is shared with the roll.
use super::*;
use crate::{film::Film, support};
use std::sync::atomic::AtomicU32;

#[test]
fn filmstrip_and_grid_publish_the_base_thumbnail_bytes() {
    let _app = boot(900., 620.);
    let dir = std::env::temp_dir().join(format!("falcon-byte-check-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join(format!("{}.{}", 0, "jpg"));
    let (w, h) = (721u32, 477u32);
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            rgb.extend_from_slice(&[(x ^ y) as u8, (7 * x + y) as u8, (x + 13 * y) as u8]);
        }
    }
    std::fs::write(
        &path,
        falcon_decode::encode_jpeg_rgb(&rgb, w, h, 91).unwrap(),
    )
    .unwrap();
    let shots = falcon_decode::scan_folder(&dir).unwrap();
    assert_eq!(shots.len(), 1);
    // The BASE filmstrip and grid use this exact decoder call, then colour-manage and rotate.
    // This generated RGB JPEG is sRGB, has no rotation and the requested display is sRGB.
    let reference =
        falcon_decode::browse_frame_rgba(&shots[0], 256, true, falcon_decode::Lane::Thumb).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let film = Film::new();
    let ctx = crate::ThumbWorkerCtx {
        shots: Arc::new(Mutex::new(crate::identity::LiveList::unlanded(shots))),
        generation: Arc::new(AtomicU64::new(0)),
        sources: film.sources.clone(),
        thumb_res_tx: tx,
        output_gamut: Arc::new(AtomicU32::new(0)),
        thumb_failed: film.failed.clone(),
        frost_map: film.frost.clone(),
        auto_orient: Arc::new(AtomicBool::new(true)),
        orient_cache: Arc::new(Mutex::new(support::OrientCache::new())),
        cloud_skipped: film.cloud_skipped.clone(),
    };
    let rot = support::RotState::new(true);
    let gen = Cell::new(0);
    for request in [
        support::ThumbReq::explicit(0, 0, 0),
        support::ThumbReq::speculative(0, 0, 0),
    ] {
        crate::run_thumb_job(&ctx, request);
        crate::folder_grid::drain_thumbs(&rx, &film, &rot, &gen, 0, support::cm_bake_key(0), 0, 0, 1);
        let cache = film.thumbs.borrow();
        let actual = cache[&0].0.to_rgba8().unwrap();
        assert_eq!(
            (actual.width(), actual.height()),
            (reference.w, reference.h)
        );
        assert!(
            actual.as_bytes() == reference.rgba,
            "a published byte differs from the BASE photo-view decoder"
        );
        let hash = actual
            .as_bytes()
            .iter()
            .fold(0xcbf29ce484222325u64, |sum, &b| {
                (sum ^ b as u64).wrapping_mul(0x100000001b3)
            });
        println!(
            "PHOTO_BYTES samples={} fnv64={hash:016x}",
            actual.as_bytes().len()
        );
        drop(cache);
        film.thumbs.borrow_mut().clear();
    }
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

use super::*;

/// §43 synthetic benchmark path: generate → the frames are real decodable JPEGs a folder scan
/// finds → the drop-guard removes the dir. A small long side keeps it fast; the same code path
/// the "Target size" bench drives, so a regression in generation/scan/cleanup fails here.
#[test]
fn synth_bench_dir_generates_scannable_jpegs_and_cleans_up() {
    let dir_path;
    {
        let guard = synth_bench_dir(512, 4).expect("synthetic frames generate");
        dir_path = guard.0.clone();
        assert!(dir_path.is_dir(), "temp dir exists during the bench");
        let shots = scan_folder(&guard.0).expect("scan the generated dir");
        assert_eq!(shots.len(), 4, "one shot per generated frame");
        assert!(shots.iter().all(|s| s.is_jpeg_source()), "all decodable JPEG sources");
        // A real fast decode succeeds on a generated frame (the bench's actual measurement).
        let (rgba, w, h) = fast_frame_rgba(&shots[0], 256, true).expect("fast decode");
        assert!(w > 0 && h > 0 && rgba.len() == (w as usize * h as usize * 4));
    } // guard drops here
    assert!(!dir_path.exists(), "the drop-guard removed the temp dir");
}

/// 1.0.15 (audit 2026-10-17, finding 2): the benchmark counts DECODES, not attempts — through
/// the real preview and full-size decoders on real files. The good frame is a real JPEG made
/// with the encoder the "Target size" generator uses (not `synth_bench_dir` itself: its folder is
/// named per PROCESS, so a second test calling it would delete the first one's frames); the bad
/// ones are JPEG-named files whose bytes are not a JPEG, the shape of a folder whose photos fail
/// to decode.
///
/// FALSIFIER (L28): count every attempt in `support::bench_pool_run` (the pre-1.0.15 `run` and
/// CPU fallback) and the mixed rows read 8 for 2 and the all-bad row reads 8 for 0; return the
/// old clamp for 0 in `support::bench_rate` and the all-bad rate reads 1; drop a tier from
/// `support::bench_decodes_usable` and its row reddens.
#[test]
fn the_benchmark_counts_successful_decodes_not_attempts() {
    let root = std::env::temp_dir().join(format!("falcon-bench-decode-count-{}", std::process::id()));
    let (good_dir, bad_dir) = (root.join("good"), root.join("bad"));
    std::fs::create_dir_all(&good_dir).expect("scratch dir");
    std::fs::create_dir_all(&bad_dir).expect("scratch dir");
    let (w, h) = (512u32, 342u32);
    let rgb: Vec<u8> = (0..w * h).flat_map(|i| [(i % w) as u8, (i / w) as u8, (i % 7 * 31) as u8]).collect();
    let jpeg = falcon_decode::encode_jpeg_rgb(&rgb, w, h, 90).expect("encode a real JPEG");
    std::fs::write(good_dir.join("good.jpg"), jpeg).expect("write the good file");
    let good = scan_folder(&good_dir).expect("scan the good file").remove(0);
    let bad: Vec<Shot> = (1..=3)
        .map(|k| {
            let p = bad_dir.join(format!("broken-{k}.jpg"));
            std::fs::write(&p, b"this is not a jpeg ".repeat(64)).expect("write the broken file");
            Shot { id: k, name: format!("broken-{k}"), jpg: Some(p), ..good.clone() }
        })
        .collect();
    let preview = |s: &Shot| fast_frame_rgba(s, 256, true).is_ok();
    let full = |s: &Shot| decode_full_rgb(s).is_ok();
    assert!(preview(&good) && full(&good), "the generated frame decodes on both paths");
    assert!(bad.iter().all(|s| !preview(s) && !full(s)), "the broken files decode on neither");

    // One good photo in four, eight attempts: two decodes, on the preview path and the CPU fallback.
    let mixed: Vec<&Shot> = std::iter::once(&good).chain(bad.iter()).collect();
    let (ok, _) = support::bench_pool_run(4, 8, |j| preview(mixed[j % mixed.len()]));
    assert_eq!(ok, 2, "preview tier: successful decodes, not the 8 attempts");
    let (ok, _) = support::bench_pool_run(4, 8, |j| full(mixed[j % mixed.len()]));
    assert_eq!(ok, 2, "CPU full-size fallback: successful decodes, not the 8 attempts");

    // Nothing decodes: no rate, and the run is not a usable result.
    let (ok, secs) = support::bench_pool_run(4, 8, |j| preview(&bad[j % bad.len()]));
    assert_eq!((ok, support::bench_rate(ok, secs)), (0, 0), "an undecodable sample has no rate");
    let (ok, secs) = support::bench_pool_run(4, 8, |j| full(&bad[j % bad.len()]));
    assert_eq!(support::bench_rate(ok, secs), 0, "nor does its CPU full-size fallback");

    // The rate itself: successes over time, the long-standing 1..240 clamp once anything decoded.
    assert_eq!(support::bench_rate(2, 1.0), 2);
    assert_eq!(support::bench_rate(1, 10.0), 1, "a real but slow decode still reads 1");
    assert_eq!(support::bench_rate(5000, 1.0), 240);

    // Usable only when every decode tier measured something.
    assert!(support::bench_decodes_usable(47, 30, 9));
    assert!(!support::bench_decodes_usable(0, 30, 9), "no Faster-preview decode");
    assert!(!support::bench_decodes_usable(47, 0, 9), "no Sharper-preview decode");
    assert!(!support::bench_decodes_usable(47, 30, 0), "no full-size decode");
    assert!(!support::bench_decodes_usable(0, 0, 0), "nothing decoded");
    let _ = std::fs::remove_dir_all(&root);
}

/// v0.9.9 (P6): the posture-bench send-on-Drop guard delivers EXACTLY ONE completion signal on a
/// NORMAL drop — the UI thread's tick drain clears the shared `bench_running` guard once.
#[test]
fn posture_done_guard_signals_once_on_normal_drop() {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    {
        let _g = PostureDoneGuard::new(tx);
    } // normal drop → Drop sends
    assert!(rx.recv().is_ok(), "one completion signal on normal drop");
    assert!(rx.try_recv().is_err(), "exactly one — no second signal");
}

/// v0.9.9 (P6): the guard ALSO delivers exactly one signal when the worker body UNWINDS — the whole
/// point of the hardening. Constructed FIRST in a spawned thread that then panics, its Drop still
/// fires during the unwind, so the shared guard is released and both Run buttons re-enable. The
/// panic is confined to the spawned thread (join → Err), so the test observes it without aborting.
#[test]
fn posture_done_guard_signals_once_on_panic() {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let h = std::thread::spawn(move || {
        let _g = PostureDoneGuard::new(tx); // constructed FIRST — Drop runs during the unwind below
        panic!("simulated posture-bench body panic");
    });
    assert!(h.join().is_err(), "the worker thread unwound (panicked)");
    assert!(rx.recv().is_ok(), "the guard released the shared lock on the unwind path");
    assert!(rx.try_recv().is_err(), "exactly one signal — never two");
}

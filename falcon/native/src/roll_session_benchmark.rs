//! Generated SSD thumbnails through the real roll, service, uploader and drawing pass.
//! CPU clocks end when visible sharp copies are recorded; no window is shown.
use super::*;
use falcon_decode::walk::DiskLister;
use std::collections::HashSet;
use std::io::Write;

const COUNT: usize = 5_000;
fn base() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("measure38")
}

/// Only generated new files use unbuffered writes. No system cache state changes.
/// JPEG permits bytes after its end marker; padding keeps every write sector-aligned.
#[cfg(windows)]
fn write_generated(path: &Path, jpg: &[u8]) -> usize {
    use std::os::windows::fs::OpenOptionsExt;
    const NO_BUFFERING: u32 = 0x20000000;
    const WRITE_THROUGH: u32 = 0x80000000;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(NO_BUFFERING | WRITE_THROUGH)
        .open(path)
        .unwrap();
    let mut allocation = vec![0u8; 131071];
    let offset = allocation.as_ptr().align_offset(65536);
    let block = &mut allocation[offset..offset + 65536];
    for chunk in jpg.chunks(block.len()) {
        block.fill(0);
        block[..chunk.len()].copy_from_slice(chunk);
        file.write_all(block).unwrap();
    }
    falcon_decode::file_io::sync_file(&file).unwrap();
    jpg.len().div_ceil(block.len()) * block.len()
}
#[cfg(not(windows))]
fn write_generated(path: &Path, jpg: &[u8]) -> usize {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .unwrap();
    file.write_all(jpg).unwrap();
    jpg.len()
}

pub(super) struct Files(pub(super) PathBuf);
impl Drop for Files {
    fn drop(&mut self) {
        let base = base();
        assert!(self.0.parent() == Some(base.as_path()));
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            eprintln!("generated thumbnail fixture cleanup: {e}");
        }
    }
}
pub(super) fn files() -> Files {
    let base = base();
    std::fs::create_dir_all(&base).unwrap();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let own = Files(base.join(format!("generated-{}-{nonce}", std::process::id())));
    std::fs::create_dir(&own.0).expect("new generated child only");
    let (w, h) = (600u32, 400u32);
    let mut scenes = Vec::new();
    for scene in 0..16u32 {
        let mut seed = 0x31415926u32 ^ scene.wrapping_mul(0x9e3779b9);
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let noise = (seed >> 27) as u8;
                rgb.extend_from_slice(&[
                    ((x * 193 / w + scene * 11) as u8).wrapping_add(noise),
                    ((y * 211 / h + scene * 7) as u8).wrapping_add(noise),
                    (((x / 23 + y / 19 + scene) % 2) * 150 + 40) as u8,
                ]);
            }
        }
        scenes.push(falcon_decode::encode_jpeg_rgb(&rgb, w, h, 90).unwrap());
    }
    let mut bytes = 0usize;
    for row in 0..COUNT {
        let jpg = &scenes[row % scenes.len()];
        bytes += write_generated(&own.0.join(format!("p{row:06}.jpg")), jpg);
    }
    let cache = if cfg!(windows) {
        "data-cache-unprimed"
    } else {
        "warm_after_write"
    };
    println!("MEASURE38 fixture photos={COUNT} files={COUNT} generated_scenes=16 dimensions={w}x{h} bytes={bytes} OS_cache={cache} controller_cache=uncontrolled directory_cache=uncontrolled");
    own
}
fn step(app: &ui::MainWindow, view: &mut RollView, root: &Path, gpu: &Gpu) {
    view.frame(app, Some(root));
    flush();
    view.render(app, Some((&gpu.0, &gpu.1, &gpu.2)));
}
fn sharp(app: &ui::MainWindow, view: &mut RollView) -> bool {
    let states = states(view);
    !states.is_empty()
        && states.len() == in_picture_now(app, view).len()
        && states.iter().all(|&s| s == 2)
}
fn screen(app: &ui::MainWindow, view: &mut RollView, root: &Path, gpu: &Gpu) -> (f64, usize) {
    let start = Instant::now();
    let mut frames = 0;
    loop {
        step(app, view, root, gpu);
        frames += 1;
        if view
            .snapshot()
            .is_some_and(|s| s.order.photos.len() == COUNT)
            && sharp(app, view)
        {
            return (start.elapsed().as_secs_f64() * 1000.0, frames);
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "sharp screen deadline"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn first_screen(app: &ui::MainWindow, view: &mut RollView, root: &Path, gpu: &Gpu) -> (f64, usize) {
    app.invoke_roll_seek(0.0);
    screen(app, view, root, gpu)
}
fn pass(app: &ui::MainWindow, view: &mut RollView, root: &Path, gpu: &Gpu) -> (f64, usize, f64) {
    let start = Instant::now();
    let mut seen = HashSet::new();
    let mut screens = 0;
    let mut longest = 0.0f64;
    loop {
        let (ms, _) = screen(app, view, root, gpu);
        longest = longest.max(ms);
        screens += 1;
        let snap = view.snapshot().unwrap().clone();
        for rank in in_picture_now(app, view) {
            seen.insert(snap.order.photos[rank]);
        }
        if seen.len() == COUNT {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(600),
            "5k pass deadline"
        );
        let old = view.pos(app);
        let delta = (f64::from(app.get_roll_view_h()) - CellSize::LARGE.height - 8.0).max(32.0);
        wheel(
            app,
            -(delta as f32),
            i_slint_core::input::TouchPhase::Cancelled,
        );
        step(app, view, root, gpu);
        assert!(
            view.pos(app) > old,
            "scroll reaches every photo, not the end early: {} of {COUNT}",
            seen.len()
        );
    }
    (start.elapsed().as_secs_f64() * 1000.0, screens, longest)
}
fn wait(what: &str, mut ready: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !ready() {
        assert!(Instant::now() < end, "deadline: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[derive(Default)]
struct Reads {
    heads: AtomicUsize,
    decodes: AtomicUsize,
}
fn gear(up: &Uploader, reads: &Arc<Reads>) -> Gear {
    let counts = reads.clone();
    Gear {
        upload: up.door.clone(),
        colour: Box::new(|| (Gamut::Srgb, 0)),
        wake: Arc::new(|| {}),
        stops: Some(up.stops.clone()),
        service: Arc::new(move |drive, output, key| {
            let (heads, decodes) = (counts.clone(), counts.clone());
            ThumbService::with(
                drive.scheduler(),
                output,
                key,
                Arc::new(move |path, role| {
                    heads.heads.fetch_add(1, Ordering::SeqCst);
                    falcon_decode::head::read_file_facts(path, role)
                }),
                Arc::new(falcon_decode::file_is_cloud_placeholder),
                Arc::new(move |job, emit| {
                    decodes.decodes.fetch_add(1, Ordering::SeqCst);
                    crate::roll_thumbs::decode(job, emit)
                }),
                Arc::new(crate::review_peek::review_peek),
            )
        }),
    }
}
fn counts(reads: &Reads) -> (usize, usize) {
    (
        reads.heads.load(Ordering::SeqCst),
        reads.decodes.load(Ordering::SeqCst),
    )
}
fn candidates(view: &RollView, tile: &str) {
    use std::hint::black_box;
    let screen = states(view).len();
    let images = view.picture().unwrap().kept.lock().unwrap().sample(screen);
    let rgba: Vec<_> = images.iter().map(|p| p.rgba()).collect();
    let rgb: Vec<Vec<_>> = rgba
        .iter()
        .map(|v| {
            v.chunks_exact(4)
                .flat_map(|p| p[..3].iter().copied())
                .collect()
        })
        .collect();
    for (form, bytes) in [
        ("rgba", rgba.iter().map(Vec::len).sum::<usize>()),
        ("rgb", rgb.iter().map(Vec::len).sum()),
        ("packed", images.iter().map(|p| p.bytes()).sum()),
    ] {
        let mut times = Vec::new();
        for _ in 0..21 {
            let start = Instant::now();
            for (i, image) in images.iter().enumerate() {
                let pixels = match form {
                    "rgba" => rgba[i].clone(),
                    "rgb" => falcon_decode::rgb_to_rgba(&rgb[i]),
                    _ => image.rgba(),
                };
                black_box(pixels);
            }
            times.push(start.elapsed());
        }
        times.sort();
        println!("MEASURE38 candidate tile={tile} form={form} screen={screen} bytes_per_photo={} unpack_screen_median_ms={:.4}",bytes/screen,times[10].as_secs_f64()*1000.0);
    }
}
fn run(size: CellSize, name: &str) {
    crate::support::init_writer();
    let tree = files();
    let gpu = device().expect("headless adapter required for thumbnail measurements");
    let up = uploader(&gpu.0);
    let app = boot(1280.0, 800.0);
    app.set_roll_tile_w(size.width as f32);
    let mut retained = None;
    for fresh in 0..3 {
        if fresh == 2 {
            crate::roll_picture::MEASURE_OPEN_STORE.set(retained.take());
        }
        let reads = Arc::new(Reads::default());
        let mut view = RollView::with(
            &app,
            Box::new(|root, width, size| {
                RollModel::start_cached(Arc::new(DiskLister), root, app_walk_config(), width, size)
            }),
            Some(gear(&up, &reads)),
        );
        library(&app, true);
        let (first, frames) = screen(&app, &mut view, &tree.0, &gpu);
        let (heads, decodes) = counts(&reads);
        let cache = if cfg!(windows) && fresh == 0 {
            "data-cache-unprimed"
        } else {
            "warm_unpurged"
        };
        let store = if fresh == 2 { "preloaded" } else { "empty" };
        println!("MEASURE38 first_screen tile={name} fresh_session={fresh} application_store={store} OS_cache={cache} ms={first:.6} frames={frames} visible={} head_calls={heads} decode_calls={decodes}",states(&view).len());
        if fresh == 2 {
            assert_eq!(decodes, 0);
            library(&app, false);
            view.frame(&app, None);
            break;
        }
        wait("generated scan complete", || {
            step(&app, &mut view, &tree.0, &gpu);
            view.snapshot()
                .is_some_and(|s| s.progress == Progress::Finished && s.order.photos.len() == COUNT)
        });
        let before = counts(&reads);
        let (ms, screens, longest) = pass(&app, &mut view, &tree.0, &gpu);
        let after = counts(&reads);
        println!("MEASURE38 pass tile={name} fresh_session={fresh} state=first photos={COUNT} screens={screens} ms={ms:.6} longest_screen_ms={longest:.6} head_calls={} decode_calls={} poll_ms=1",after.0-before.0,after.1-before.1);
        let (entries, payload, charged) = view.picture().unwrap().kept.lock().unwrap().stats();
        println!("MEASURE38 store tile={name} entries={entries} payload_bytes={payload} charged_bytes={charged} ram_bytes={:?}",falcon_decode::total_ram_bytes());
        let before = counts(&reads);
        let (back, frames) = first_screen(&app, &mut view, &tree.0, &gpu);
        if fresh == 0 {
            candidates(&view, name);
            let year = view.picture().unwrap().kept.lock().unwrap().measure_year();
            println!(
                "MEASURE38 year tile={name} entries={} payload={} charged={}",
                year.0, year.1, year.2
            );
        }
        let (ms, screens, longest) = pass(&app, &mut view, &tree.0, &gpu);
        let after = counts(&reads);
        println!("MEASURE38 pass tile={name} fresh_session={fresh} state=same_session photos={COUNT} screens={screens} ms={ms:.6} longest_screen_ms={longest:.6} return_screen_ms={back:.6} return_frames={frames} head_calls={} decode_calls={} poll_ms=1",after.0-before.0,after.1-before.1);
        assert_eq!(after.1, before.1);
        assert_eq!(frames, 1);
        if fresh == 1 {
            retained = Some(view.picture().unwrap().kept.clone());
        }
        let capture = view
            .session
            .as_ref()
            .unwrap()
            .model
            .drive
            .as_ref()
            .unwrap()
            .capture()
            .unwrap()
            .clone();
        library(&app, false);
        view.frame(&app, None);
        drop(view);
        wait("picture worker retired", || {
            up.stops.lock().unwrap().iter().all(|s| s.ended())
        });
        wait("generated cache retired", || {
            capture.status() == (false, 0, 0, false)
        });
        crate::support::writer_barrier(Duration::from_secs(10));
    }
    app.set_roll_picture(slint::Image::default());
    drop(up);
    println!("MEASURE38 complete tile={name} controller_cache=uncontrolled directory_cache=uncontrolled window_presentation=unmeasured");
}

#[test]
#[ignore = "generated 5k SSD thumbnail first-screen and repeated-scroll measurement"]
fn session_thumbnails_5000_small() {
    run(CellSize::SMALL, "Small");
}
#[test]
#[ignore = "generated 5k SSD thumbnail first-screen and repeated-scroll measurement"]
fn session_thumbnails_5000_medium() {
    run(CellSize::MEDIUM, "Medium");
}
#[test]
#[ignore = "generated 5k SSD thumbnail first-screen and repeated-scroll measurement"]
fn session_thumbnails_5000_large() {
    run(CellSize::LARGE, "Large");
}

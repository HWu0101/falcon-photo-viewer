//! Generated JPEG rows use the real fast worker, uploader and photo stage.
use super::*;
use crate::camera_view::{jpeg_with_preview, Rendition};
use std::path::PathBuf;

const REQUEST: u32 = 4096;
const BUDGET: u64 = 512 << 20;
const SOURCE: (u32, u32) = (4800, 3200);
const STORED: (u32, u32) = (1620, 1080);

fn jpeg_shot(id: usize, path: PathBuf) -> Shot {
    Shot {
        id,
        name: "sample".into(),
        has_raw: false,
        has_jpg: true,
        raw: None,
        jpg: Some(path),
        kind: SrcKind::Jpeg,
        sniffed: None,
        cloud_placeholder: false,
    }
}

struct Fixture {
    root: PathBuf,
    shots: [Shot; 2],
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "falcon-camera-view-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let shots = [
            jpeg_shot(0, root.join("main.jpg")),
            jpeg_shot(1, root.join("camera.jpg")),
        ];
        std::fs::create_dir(&root).unwrap();
        let fixture = Self { root, shots };
        let jpeg = |(w, h), tone| {
            let rgb = vec![tone; w as usize * h as usize * 3];
            falcon_decode::encode_jpeg_rgb(&rgb, w, h, 90).unwrap()
        };
        let primary = jpeg(SOURCE, 125);
        let preview = jpeg(STORED, 210);
        std::fs::write(fixture.shots[0].jpg.as_ref().unwrap(), &primary).unwrap();
        std::fs::write(
            fixture.shots[1].jpg.as_ref().unwrap(),
            jpeg_with_preview(&primary, &preview),
        )
        .unwrap();
        fixture
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for shot in &self.shots {
            let _ = std::fs::remove_file(shot.jpg.as_ref().unwrap());
        }
        let _ = std::fs::remove_dir(&self.root);
    }
}

fn stage(w: f32, h: f32) -> ui::MainWindow {
    let app = boot(w, h);
    app.set_zoom(1.0);
    app
}

fn configure(foreground: &Foreground, app: &ui::MainWindow, rested: bool) {
    foreground.fast.camera.configure(
        app,
        [Some(foreground.target), None],
        0,
        REQUEST,
        true,
        rested,
        BUDGET,
    );
}

fn next_dispatch(foreground: &Foreground, idx: usize) -> Option<bool> {
    let cache = foreground.fast.cache.borrow();
    let turns = foreground.rot.effective_from(idx, false);
    foreground
        .fast
        .camera
        .class(idx, cache.get(&idx), REQUEST, turns)
}

fn detail_requests(foreground: &Foreground, compare: bool, a: usize, b: usize) -> Vec<usize> {
    let now = Instant::now();
    let last_motion = now - Duration::from_millis(2 * crate::SETTLE_MS);
    let (req_tx, req_rx) = mpsc::channel();
    let (up_tx, _up_rx) = mpsc::sync_channel(1);
    let sent = RefCell::new(HashSet::new());
    let busy = AtomicBool::new(false);
    let mut asked = Vec::new();
    for _ in 0..foreground.shots.len() {
        crate::render_prefetch::step_prefetch_detail(
            foreground.target, foreground.shots.len(), now, 0, 0, foreground.shots.len(),
            false, false, &RefCell::new(false), &Cell::new(false), &RefCell::new(last_motion),
            &busy, &Cell::new(1), &foreground.detail, &Cell::new(compare), &Cell::new(a),
            &Cell::new(b), &sent, &req_tx, false, &Cell::new((foreground.target, last_motion, true)),
            false, &Cell::new(0.0), 0, SOURCE.0, false, &foreground.l2, &Cell::new(0),
            &AtomicU32::new(0), &foreground.epoch, &up_tx, &foreground.rot,
            support::PublishGate::Full, &Cell::new(None), &AtomicI64::new(-1),
            &foreground.shots, false, &Mutex::new(HashSet::new()),
        );
        let Ok(request) = req_rx.try_recv() else { break };
        let idx = request.place;
        asked.push(idx);
        busy.store(false, Ordering::Relaxed);
    }
    asked
}

// Each row that asks the worker for a picture runs in its own process with a fixed working room. The room and the
// queues of `work_room` are the whole process's: in the whole suite another row's running decode, on a machine with
// little free memory, can refuse this row's request once, and this rig's worker runs each request exactly once (the
// app's pump would retry it), so the row would wait out its 10 s and fail.
fn isolated() -> bool {
    let name = std::thread::current().name().unwrap().to_owned();
    if std::env::var("FALCON_CAMERA_VIEW_ROW").as_ref() == Ok(&name) {
        crate::work_room::CEILING.store(4 << 30, Ordering::Relaxed);
        return true;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name])
        .env("FALCON_CAMERA_VIEW_ROW", &name)
        .output()
        .unwrap();
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    // What the row wrote to stderr is passed on: `require_gpu` says there when a row was skipped for want of a
    // graphics adapter on a build service, and a skipped row must not look like one that ran.
    {
        use std::io::Write;
        let _ = std::io::stderr().write_all(&out.stderr);
    }
    false
}

fn land_detail(foreground: &Foreground, idx: usize) -> slint::Image {
    let (w, h) = SOURCE;
    let image = slint::Image::from_rgba8(slint::SharedPixelBuffer::new(w, h));
    foreground.detail.cache.borrow_mut().insert(idx, (image.clone(), w, h));
    image
}

fn await_picture(
    foreground: &Foreground,
    app: &ui::MainWindow,
    up: &Upload,
    idx: usize,
    start: Instant,
    expected: impl Fn(Rendition) -> bool,
) -> Duration {
    loop {
        foreground.tick(app, up);
        let cache = foreground.fast.cache.borrow();
        let ready = cache.get(&idx).is_some_and(|entry| {
            expected(entry.rendition)
                && (idx != foreground.target
                    || crate::soft_edge_wire::Picture::same(&app.get_photo(), &entry.img))
        });
        if ready {
            let elapsed = start.elapsed();
            assert!(foreground
                .result
                .recv_timeout(Duration::from_secs(10))
                .expect("fast worker result"));
            return elapsed;
        }
        if start.elapsed() >= Duration::from_secs(10) {
            let kind = cache.get(&idx).map(|e| match e.rendition {
                Rendition::Main => "main",
                Rendition::First { .. } => "first",
                Rendition::Rough { .. } => "rough",
                Rendition::Camera { .. } => "camera",
                Rendition::Faster => "faster",
                Rendition::Sharper => "sharper",
            });
            panic!("stage deadline: kind={kind:?}, worker={:?}, decode_failed={}, uploading={}, staged={}, photo_ready={}",
                foreground.result.try_recv(), foreground.fast.failed.lock().unwrap().contains(&(0,idx)),
                foreground.fast.uploading.borrow().contains(&idx), foreground.drain.borrow().len(), app.get_photo_ready());
        }
        drop(cache);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn camera_view_prepares_ahead_then_replaces_the_first_picture_after_landing() {
    if !isolated() { return; }
    let Some(gpu) = require_gpu() else { return };
    let fixture = Fixture::new();
    let app = stage(4096.0, 2500.0);
    let up = Upload::new(&gpu);
    let mut foreground = Foreground::configured(&fixture.shots, 0, REQUEST, true, Some(&app));
    assert_eq!(next_dispatch(&foreground, 1), Some(false));
    let start = foreground.request_preview(1, true);
    await_picture(&foreground, &app, &up, 1, start, |r| {
        r == Rendition::First { source: SOURCE }
    });
    assert!(foreground.film.thumbs.borrow().is_empty());
    assert_eq!(next_dispatch(&foreground, 1), Some(true));

    foreground.select(1);
    configure(&foreground, &app, false);
    foreground.tick(&app, &up);
    let size = app.get_photo().size();
    assert_eq!((size.width, size.height), STORED);
    assert!(foreground.standin.get());
    foreground.fast.camera.schedule(1, true);
    let start = foreground.request_preview(1, false);
    await_picture(&foreground, &app, &up, 1, start, |r| r == Rendition::Main);
    assert_eq!(app.get_photo().size().width, REQUEST);
    assert!(!foreground.standin.get());
}

#[test]
fn camera_view_and_filmstrip_use_the_same_exact_ordinary_thumbnail() {
    let fixture = Fixture::new();
    let shot = &fixture.shots[1];
    let ordinary = crate::shared_thumb::Sources::default()
        .get(shot, crate::THUMB_DIM)
        .unwrap();
    let sources = crate::shared_thumb::Sources::default();
    let read = sources
        .camera_picture(shot, BUDGET, &Cell::new(false))
        .unwrap().unwrap();
    let (picture, held) = (read.frame, read.thumbnail);
    let shared = sources.get(shot, crate::THUMB_DIM).unwrap();
    assert!(Arc::ptr_eq(
        &held.expect("the foreground read also serves the thumbnail"),
        &shared
    ));
    assert_eq!(ordinary.pixels.as_bytes(), shared.pixels.as_bytes());
    assert_eq!(ordinary.gamut, shared.gamut);
    assert_eq!((picture.w, picture.h), STORED);
}

#[test]
fn camera_view_small_fit_requests_detail_without_a_browsing_decode() {
    if !isolated() { return; }
    let Some(gpu) = require_gpu() else { return };
    let fixture = Fixture::new();
    let app = stage(1500.0, 950.0);
    let up = Upload::new(&gpu);
    let foreground = Foreground::configured(&fixture.shots, 1, REQUEST, true, Some(&app));
    let start = foreground.request_preview(1, false);
    await_picture(&foreground, &app, &up, 1, start, |r| {
        r == Rendition::Camera { source: SOURCE }
    });
    assert!(app.get_photo_ready());
    assert_eq!(next_dispatch(&foreground, 1), None);
    configure(&foreground, &app, true);
    assert_eq!(detail_requests(&foreground, false, 1, 1), [1]);
    let badge = || crate::window_render::publish_detail_badge(
        &app, &foreground.detail, 1, false, false, false,
    );
    badge();
    assert_eq!((app.get_detail_live(), app.get_detail_pending(), app.get_detail_failed()), (false, true, false));
    foreground.detail.failed.borrow_mut().insert(1);
    badge();
    assert_eq!((app.get_detail_live(), app.get_detail_pending(), app.get_detail_failed()), (false, false, true));
    foreground.detail.failed.borrow_mut().remove(&1);
    let full = land_detail(&foreground, 1);
    foreground.tick(&app, &up);
    badge();
    assert_eq!((app.get_detail_live(), app.get_detail_pending(), app.get_detail_failed()), (true, false, false));
    assert!(crate::soft_edge_wire::Picture::same(&app.get_photo(), &full));
    assert!(app.get_photo_ready());
    app.set_zoom(1.5);
    configure(&foreground, &app, true);
    foreground.tick(&app, &up);
    assert!(crate::soft_edge_wire::Picture::same(&app.get_photo(), &full));
    app.set_zoom(1.0);

    app.set_ultrafast(true);
    configure(&foreground, &app, true);
    assert_eq!(
        next_dispatch(&foreground, 1),
        None,
        "a sharp-enough camera picture stays at rest"
    );
    app.set_ultrafast(false);

    app.window()
        .set_size(slint::LogicalSize::new(4096.0, 2500.0));
    configure(&foreground, &app, true);
    assert_eq!(next_dispatch(&foreground, 1), Some(true));
}

#[test]
fn camera_view_ultrafast_requests_sharper_and_detail_at_rest() {
    if !isolated() { return; }
    let Some(gpu) = require_gpu() else { return };
    let fixture = Fixture::new();
    let app = stage(4096.0, 2500.0);
    app.set_ultrafast(true);
    let up = Upload::new(&gpu);
    let foreground = Foreground::configured(&fixture.shots, 1, REQUEST, true, Some(&app));
    let start = foreground.request_preview(1, false);
    await_picture(&foreground, &app, &up, 1, start, |r| {
        r == Rendition::Camera { source: SOURCE }
    });
    assert_eq!(next_dispatch(&foreground, 1), None);

    configure(&foreground, &app, true);
    assert_eq!(next_dispatch(&foreground, 1), Some(true));
    foreground.fast.camera.schedule(1, true);
    let start = foreground.request_preview(1, false);
    assert_eq!(detail_requests(&foreground, false, 1, 1), [1]);
    await_picture(&foreground, &app, &up, 1, start, |r| {
        r == Rendition::Sharper
    });
    assert_eq!(app.get_photo().size().width, REQUEST);
    let full = land_detail(&foreground, 1);
    foreground.tick(&app, &up);
    assert!(crate::soft_edge_wire::Picture::same(&app.get_photo(), &full));
}

#[test]
fn camera_view_compare_requests_detail_for_both_halves_at_rest() {
    if !isolated() { return; }
    let Some(gpu) = require_gpu() else { return };
    let fixture = Fixture::new();
    std::fs::copy(
        fixture.shots[1].jpg.as_ref().unwrap(),
        fixture.shots[0].jpg.as_ref().unwrap(),
    ).unwrap();
    let app = stage(1500.0, 950.0);
    app.set_compare(true);
    let up = Upload::new(&gpu);
    let fg = Foreground::configured(&fixture.shots, 0, REQUEST, true, Some(&app));
    let stage = [Some(0), Some(1)];
    fg.fast.camera.configure(&app, stage, 0, REQUEST, true, false, BUDGET);
    for idx in 0..2 {
        let start = fg.request_preview(idx, idx != 0);
        await_picture(&fg, &app, &up, idx, start, |r| r == Rendition::Camera { source: SOURCE });
        assert_eq!(next_dispatch(&fg, idx), None);
    }
    fg.fast.camera.configure(&app, stage, 0, REQUEST, true, true, BUDGET);
    assert_eq!(detail_requests(&fg, true, 0, 1), [0, 1]);
    let compare = Cell::new(true);
    let (a, b) = (Cell::new(0), Cell::new(1));
    let (half_a, half_b) = (Cell::default(), Cell::default());
    let ratings = RefCell::new(vec![0; 2]);
    let marks = RefCell::new(vec![0; 2]);
    let feed = || crate::comparison::step_compare_feed(
        &app, &fg.fast.camera, 2, 0, &fixture.shots, &compare, &a, &b,
        &fg.detail.cache, &fg.fast.cache, &fg.detail.failed, &fg.fast.failed,
        &ratings, &marks, &half_a, &half_b, |_, _| Some(1.5),
    );
    let widths = || (app.get_photo_a().size().width, app.get_photo_b().size().width);
    feed();
    assert_eq!(widths(), (STORED.0, STORED.0));
    assert!(!app.get_cmp_loading_a() && !app.get_cmp_loading_b());
    land_detail(&fg, 0);
    feed();
    assert_eq!(widths(), (SOURCE.0, STORED.0));
    land_detail(&fg, 1);
    feed();
    assert_eq!(widths(), (SOURCE.0, SOURCE.0));
    app.set_zoom(1.5);
    feed();
    assert_eq!(widths(), (SOURCE.0, SOURCE.0));
}

#[test]
fn camera_view_ultrafast_without_a_stored_picture_uses_faster_then_sharper() {
    if !isolated() { return; }
    let Some(gpu) = require_gpu() else { return };
    let fixture = Fixture::new();
    let app = stage(4096.0, 2500.0);
    app.set_ultrafast(true);
    let up = Upload::new(&gpu);
    let fg = Foreground::configured(&fixture.shots, 0, REQUEST, true, Some(&app));
    let start = fg.request_preview(0, false);
    await_picture(&fg, &app, &up, 0, start, |r| r == Rendition::Faster);
    assert_eq!(app.get_photo().size().width, SOURCE.0 / 2);
    configure(&fg, &app, true);
    assert_eq!(next_dispatch(&fg, 0), Some(true));
    fg.fast.camera.schedule(0, true);
    let start = fg.request_preview(0, false);
    await_picture(&fg, &app, &up, 0, start, |r| r == Rendition::Sharper);
    assert_eq!(app.get_photo().size().width, REQUEST);
}

#[cfg(target_os = "windows")]
fn approved_local_sample() -> Shot {
    let root = Path::new("F:/FalconBuild/test-photos")
        .canonicalize()
        .expect("approved photo root is unavailable");
    let mut pending = vec![root.clone()];
    while let Some(dir) = pending.pop() {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        entries.sort_unstable_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            let candidate = entry.path();
            if falcon_decode::file_is_cloud_placeholder(&candidate) {
                continue;
            }
            let Ok(path) = candidate.canonicalize() else {
                continue;
            };
            if !path.starts_with(&root) {
                continue;
            }
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file()
                && path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
                    s.eq_ignore_ascii_case("jpg") || s.eq_ignore_ascii_case("jpeg")
                })
            {
                let shot = jpeg_shot(0, path);
                let Some(mut file) = shot
                    .jpg
                    .as_ref()
                    .and_then(|path| std::fs::File::open(path).ok())
                else {
                    continue;
                };
                let Some(head) = falcon_decode::head::finished_preview_head(&shot, &mut file)
                else {
                    continue;
                };
                if head
                    .facts
                    .preview
                    .main_dims
                    .is_some_and(|(w, h)| w.max(h) > REQUEST)
                    && falcon_decode::roll_thumb::camera_picture(
                        &mut file,
                        &head.facts,
                        false,
                        BUDGET,
                    )
                    .is_some_and(|(frame, _)| frame.w.max(frame.h) <= 2048)
                {
                    return shot;
                }
            }
        }
    }
    panic!("no eligible local JPEG in the approved photo set");
}

#[cfg(target_os = "windows")]
#[test]
#[ignore = "one headless camera and ordinary stage-latency pair on the approved photo set"]
fn camera_view_measure_one_request_to_stage_pair() {
    assert!(
        !crate::support::diagnostic_logging_enabled()
            && !crate::diagnostic_log::startup_capture_active()
    );
    let shot = approved_local_sample();
    let gpu = device().expect("headless adapter required");
    let upload = Upload::new(&gpu);
    let measure = |camera: bool| {
        let app = stage(4096.0, 4096.0);
        let fg = Foreground::configured(
            std::slice::from_ref(&shot),
            0,
            REQUEST,
            true,
            camera.then_some(&app),
        );
        assert!(
            fg.fast.cache.borrow().is_empty()
                && fg.film.thumbs.borrow().is_empty()
                && fg.detail.cache.borrow().is_empty()
        );
        let start = fg.request_preview(0, false);
        let elapsed = await_picture(&fg, &app, &upload, 0, start, |r| {
            if camera {
                matches!(r, Rendition::First { .. })
            } else {
                r == Rendition::Main
            }
        });
        assert!(app.get_photo().size().width > 0);
        elapsed.as_secs_f64() * 1000.0
    };
    let camera_ms = measure(true);
    let ordinary_ms = measure(false);
    println!("MEASURE202 camera_request_to_stage_ms={camera_ms:.6} ordinary_4096_supersample_request_to_stage_ms={ordinary_ms:.6} polling_target_ms=1 samples_per_path=1");
}

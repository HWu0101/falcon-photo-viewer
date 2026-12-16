//! Timings for generated camera files only. A real folder walk, tile service, uploader and GPU
//! draw run under Slint's test backend. The second clock submits the same visible photo indices
//! to the photo view's thumbnail job and waits for its real image-cache drain.
use super::*;
use crate::{film::Film, roll_thumbs, support, tick};
use falcon_decode::roll_thumb;
use std::sync::atomic::AtomicU32;

const COUNT: usize = 78;

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}
fn measured<T>(time: &AtomicU64, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let value = f();
    time.fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
    value
}
fn total(time: &AtomicU64) -> f64 {
    time.load(Ordering::Relaxed) as f64 / 1e6
}

#[derive(Default)]
struct Stages {
    list: AtomicU64,
    head: AtomicU64,
    decode: AtomicU64,
    emit: AtomicU64,
    upload: AtomicU64,
    head_calls: AtomicUsize,
    jobs: AtomicUsize,
    starts: Mutex<std::collections::BTreeMap<(u32, u32, u32), usize>>,
    active: AtomicUsize,
    peak: AtomicUsize,
    drive: Mutex<Option<DriveScheduler>>,
}
struct TimedList(Arc<Stages>);
impl Lister for TimedList {
    fn list(
        &self,
        dir: &Path,
        markers: &[&str],
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> io::Result<WalkListing> {
        measured(&self.0.list, || DiskLister.list(dir, markers, cancel))
    }
    fn root(&self, root: &Path) -> RootFacts {
        DiskLister.root(root)
    }
}
fn camera_gear(up: &Uploader, clocks: Arc<Stages>) -> Gear {
    let stage = clocks.clone();
    let door = up.door.clone();
    Gear {
        upload: Arc::new(move |work| {
            let stage = stage.clone();
            door(Box::new(move |d, s| measured(&stage.upload, || work(d, s))))
        }),
        colour: Box::new(|| (Gamut::Srgb, 0)),
        wake: Arc::new(|| {}),
        stops: Some(up.stops.clone()),
        service: Arc::new(move |session, gamut, key| {
            // Windows can report all system threads even when this process is pinned to eight.
            // Build the same Balanced drive the four-core/eight-thread run would actually get.
            let drive = if std::env::var_os("FALCON_MEASURE45_EIGHT_THREADS").is_some() {
                let width = crate::read_scheduler::cpu_width(support::MODE_BALANCED, 8);
                DriveScheduler::new(VolumeKind::InternalSsd, width, width)
            } else {
                session.scheduler()
            };
            *clocks.drive.lock().unwrap() = Some(drive.clone());
            let (h, d, opened) = (clocks.clone(), clocks.clone(), clocks.clone());
            let mut service = ThumbService::with(
                drive,
                gamut,
                key,
                Arc::new(move |p, r| {
                    h.head_calls.fetch_add(1, Ordering::Relaxed);
                    measured(&h.head, || falcon_decode::head::read_file_facts(p, r))
                }),
                Arc::new(falcon_decode::file_is_cloud_placeholder),
                Arc::new(roll_thumbs::decode),
                Arc::new(crate::review_peek::review_peek),
            );
            service.sources = Some(Default::default());
            service.measure_decode = Some(Arc::new(move |job, emit| {
                    d.jobs.fetch_add(1, Ordering::Relaxed);
                    *d.starts.lock().unwrap().entry((job.key.folder, job.key.row, job.class_size()[0])).or_default() += 1;
                    d.peak.fetch_max(
                        1 + d.active.fetch_add(1, Ordering::Relaxed),
                        Ordering::Relaxed,
                    );
                    let result = measured(&d.decode, || {
                        roll_thumbs::decode_shared(job, &mut |s, f, class, shared| measured(&d.emit, || emit(s, f, class, shared)))
                    });
                    d.active.fetch_sub(1, Ordering::Relaxed);
                    result
            }));
            service.open_heads_with(Arc::new(move |p,r,file| {
                opened.head_calls.fetch_add(1, Ordering::Relaxed);
                measured(&opened.head, || falcon_decode::head::read_open_file_facts(p,r,file))
            }));
            service
        }),
    }
}
struct Screen<'a> {
    app: &'a ui::MainWindow,
    view: RollView,
    root: &'a Path,
    gpu: &'a Gpu,
    draws: usize,
    draw_ns: AtomicU64,
    gpu_wait: Duration,
    count: usize,
}
impl Screen<'_> {
    fn step(&mut self) -> Duration {
        self.view.frame(self.app, Some(self.root));
        i_slint_core::properties::ChangeTracker::run_change_handlers();
        let start = Instant::now();
        self.view.render(self.app, Some((&self.gpu.0, &self.gpu.1, &self.gpu.2)));
        let draw = start.elapsed();
        self.draw_ns.fetch_add(draw.as_nanos() as u64, Ordering::Relaxed);
        self.draws += 1;
        draw
    }
    fn fence(&mut self) {
        let start = Instant::now();
        self.gpu.0.poll(wgpu::PollType::wait_indefinitely()).expect("GPU finished Library frame");
        self.gpu_wait += start.elapsed();
    }
    fn sharp(&mut self) -> Vec<usize> {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            self.step();
            if self
                .view
                .snapshot()
                .is_some_and(|s| s.order.photos.len() == self.count)
            {
                let ranks = in_picture_now(self.app, &mut self.view);
                let s = states(&self.view);
                if !ranks.is_empty() && s.len() == ranks.len() && s.iter().all(|&q| q == 2) {
                    self.fence();
                    return ranks;
                }
            }
            assert!(
                Instant::now() < deadline,
                "camera measurement sharp deadline"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    fn sweep(&mut self) {
        let mut seen = HashSet::new();
        let mut fraction = 0f32;
        loop {
            seen.extend(self.sharp());
            if seen.len() == self.count {
                break;
            }
            assert!(fraction < 1.0, "measurement did not visit every rank");
            let height = self.view.snapshot().unwrap().layout.height();
            let viewport = f64::from(self.app.get_roll_view_h());
            fraction = (fraction
                + (viewport * 0.65 / (height + TOP_PAD + END_PAD - viewport).max(1.0)) as f32)
                .min(1.0);
            self.app.invoke_roll_seek(fraction);
        }
    }

    /// Seek a viewport per animation tick without waiting for its workers. Include the
    /// frame and its GPU fence; report the final screen's time to sharp separately.
    fn fast_scroll(&mut self) -> (f64, f64, f64, f64, usize) {
        let verify_slots = std::env::var_os("FALCON_MEASURE45_WIDE").is_some();
        if verify_slots { self.check_visible_slots(); }
        let viewport = f64::from(self.app.get_roll_view_h());
        let height = self.view.snapshot().unwrap().layout.height() + TOP_PAD + END_PAD;
        let steps = ((height - viewport) / viewport).ceil() as usize;
        if steps == 0 {
            return (0., 0., 0., 0., 0);
        }
        let start = Instant::now();
        let mut frames = Vec::with_capacity(steps);
        for step in 1..=steps {
            self.app.invoke_roll_seek(step as f32 / steps as f32);
            let begin = Instant::now();
            self.step();
            self.gpu.0.poll(wgpu::PollType::wait_indefinitely()).expect("scroll frame fence");
            frames.push(ms(begin.elapsed()));
            if verify_slots { self.check_visible_slots(); }
            if step < steps {
                std::thread::sleep(Duration::from_millis(16).saturating_sub(begin.elapsed()));
            }
        }
        let moving = ms(start.elapsed());
        let settle = Instant::now();
        self.sharp();
        let settle = ms(settle.elapsed());
        frames.sort_by(f64::total_cmp);
        (moving, settle, frames[frames.len() / 2], frames[(frames.len() * 95).div_ceil(100) - 1], steps)
    }

    fn check_visible_slots(&mut self) {
        let snapshot = self.view.snapshot().unwrap().clone();
        assert_eq!(self.view.picture().unwrap().visible_without_a_slot(&snapshot), 0,
            "every visible photo needs an atlas slot while scrolling");
    }
}

// Same shots, same number visible, identical desired long side, including the thumbnail
// worker's orientation, colour, frost mip and Slint image publication. No window compositor.
fn grid(root: &Path, indices: &[usize], pixels: u32, workers: usize) -> f64 {
    let start = Instant::now();
    let shots = falcon_decode::scan_folder(root).expect("generated grid folder");
    assert_eq!(shots.len(), COUNT);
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
    let next = AtomicUsize::new(0);
    let rot = support::RotState::new(true);
    let gen = Cell::new(0);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(&idx) = indices.get(next.fetch_add(1, Ordering::Relaxed)) {
                    crate::run_thumb_job_at(
                        &ctx,
                        support::ThumbReq::explicit(idx, 0, 0),
                        falcon_decode::file_is_cloud_placeholder,
                        pixels,
                    );
                }
            });
        }
        while film.thumbs.borrow().len() < indices.len() {
            crate::folder_grid::drain_thumbs(
                &rx,
                &film,
                &rot,
                &gen,
                0,
                support::cm_bake_key(0),
                0,
                0,
                COUNT,
            );
            assert!(
                start.elapsed() < Duration::from_secs(120),
                "grid publication deadline"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    ms(start.elapsed())
}
fn photo_grid(app: &ui::MainWindow, root: &Path) -> (usize, f64) {
    photo_fill(app, root, COUNT, false, false)
}

fn photo_fill(
    app: &ui::MainWindow,
    root: &Path,
    count: usize,
    strip: bool,
    sweep: bool,
) -> (usize, f64) {
    use slint::Model;
    use std::cell::RefCell;
    let start = Instant::now();
    app.set_count_all(count as i32);
    app.set_grid_open(!strip);
    flush();
    let shots = falcon_decode::scan_folder(root).expect("generated grid folder");
    assert_eq!(shots.len(), count);
    let plan = support::plan_from_shots(&shots);
    let film = Film::new();
    let (send, replies) = std::sync::mpsc::channel();
    let ctx = crate::ThumbWorkerCtx {
        shots: Arc::new(Mutex::new(crate::identity::LiveList::unlanded(
            shots.clone(),
        ))),
        generation: Arc::new(AtomicU64::new(0)),
        sources: film.sources.clone(),
        thumb_res_tx: send,
        output_gamut: Arc::new(AtomicU32::new(0)),
        thumb_failed: film.failed.clone(),
        frost_map: film.frost.clone(),
        auto_orient: Arc::new(AtomicBool::new(true)),
        orient_cache: Arc::new(Mutex::new(support::OrientCache::new())),
        cloud_skipped: film.cloud_skipped.clone(),
    };
    let (asks, jobs) = std::sync::mpsc::channel();
    crate::spawn_fixed_thumb_pool(jobs, &ctx);
    let model = Rc::new(slint::VecModel::<ui::FilmItem>::default());
    if strip {
        app.set_film(model.clone().into());
    } else {
        app.set_grid_items(model.clone().into());
    }
    let (rot, gen) = (support::RotState::new(true), Cell::new(0));
    let cache = RefCell::new(crate::FastCache::new());
    let ratings = RefCell::new(vec![0i32; count]);
    let marks = RefCell::new(vec![0u8; count]);
    let key = Cell::new((i64::MIN, usize::MAX, 0, 0, 0, 0, 0, 0, (0, 0)));
    let open = Cell::new((false, u64::MAX));
    let last = Cell::new(usize::MAX);
    let select = RefCell::new(support::SelectSet::default());
    let strip_base = Cell::new(0);
    let strip_pos = Cell::new(0.);
    let strip_tick = Cell::new(start);
    let strip_drag = Cell::new(false);
    let strip_follow = Cell::new(true);
    let strip_target = Cell::new(0.);
    let strip_bounds = Cell::new((0., 0.));
    let strip_key = RefCell::new((i64::MIN, 0, 0, 0, 0, 0, 0));
    let mut screen_start = start;
    let mut first = None;
    let mut next_unseen = 0;
    let mut times = Vec::new();
    let mut publication = Duration::ZERO;
    let zero = Cell::new(0u64);
    let memo = Cell::new(None);
    let answer = loop {
        let before_tick = Instant::now();
        crate::folder_grid::drain_thumbs(
            &replies,
            &film,
            &rot,
            &gen,
            0,
            support::cm_bake_key(0),
            0,
            0,
            count.min(crate::THUMB_CACHE_MAX),
        );
        if strip {
            crate::filmstrip::step_filmstrip(
                app,
                0,
                count,
                Instant::now(),
                &strip_tick,
                0,
                &shots,
                &plan,
                &cache,
                &film,
                &gen,
                &asks,
                &zero,
                &ratings,
                &marks,
                &zero,
                &select,
                &zero,
                &strip_pos,
                &strip_base,
                &strip_drag,
                &strip_follow,
                &strip_target,
                &strip_bounds,
                &strip_key,
                &model,
                &rot,
                support::ThumbScope::Nearby,
            );
        } else {
            crate::folder_grid::step_folder_grid(
                app,
                0,
                count,
                0,
                &shots,
                &plan,
                &cache,
                &film,
                &gen,
                &asks,
                &zero,
                &ratings,
                &marks,
                &zero,
                &select,
                &zero,
                &key,
                &open,
                &last,
                &memo,
                &model,
                &rot,
                support::ThumbScope::Nearby,
            );
        }
        publication += before_tick.elapsed();
        if strip {
            // The picture drawn after this tick: the strip's offset reaches the window in it.
            crate::test_rig::strip_picture(app, &film, &strip_pos, &strip_drag, &strip_base, strip_tick.get());
        }
        let (from, until, base) = if strip {
            let offset = app.get_film_offset_px();
            let base = strip_base.get();
            let lo = ((-offset - 120.) / 128.).floor() as i64 + 1;
            let hi = ((app.get_strip_w() - offset) / 128.).ceil() as i64;
            (
                (base + lo).max(0) as usize,
                ((base + hi).max(0) as usize).min(count),
                base,
            )
        } else {
            let cols = app.get_grid_cols() as usize;
            let scroll = -app.get_grid_vp_y();
            let row = |y: f32| {
                ((y - crate::folder_grid::GRID_PAD) / tick::GRID_ROW_PITCH)
                    .floor()
                    .max(0.) as usize
            };
            let lo = row(scroll - app.get_under_top()) * cols;
            let hi = (row(scroll + app.get_grid_vp_h() + app.get_under_bottom()) + 1) * cols;
            (lo, hi.min(count), key.get().0 * cols as i64)
        };
        if until > from
            && (from..until).all(|i| {
                usize::try_from(i as i64 - base)
                    .ok()
                    .and_then(|slot| model.row_data(slot))
                    .is_some_and(|item| item.valid)
            })
        {
            first.get_or_insert((until - from, ms(start.elapsed())));
            assert!(from <= next_unseen, "unvisited viewport gap");
            next_unseen = until;
            times.push(ms(screen_start.elapsed()));
            if !sweep || next_unseen == count {
                break first.unwrap();
            }
            let scroll = -app.get_grid_vp_y();
            let next =
                (scroll + app.get_grid_vp_h()).min(app.get_grid_virtual_h() - app.get_grid_vp_h());
            assert!(next > scroll, "scroll advancement");
            screen_start = Instant::now();
            app.set_grid_vp_y(-next);
        }
        assert!(
            screen_start.elapsed() < Duration::from_secs(120),
            "photo publication deadline"
        );
        std::thread::sleep(Duration::from_millis(1));
    };
    if sweep || strip {
        let whole = ms(start.elapsed());
        let kind = if strip { "film" } else { "grid" };
        let first = times[0];
        let rest = if times.len() > 1 {
            &mut times[1..]
        } else {
            &mut times[..]
        };
        rest.sort_by(f64::total_cmp);
        let mid = |p: usize| rest[(rest.len() - 1) * p / 100];
        println!("CAMERA47 {kind} count={count} first_ms={first:.3} whole_ms={whole:.3} visible={} publication_ms={:.3} screens={} min_ms={:.3} median_ms={:.3} p95_ms={:.3} max_ms={:.3}",
            answer.0, ms(publication), rest.len(), rest[0], mid(50), mid(95), rest.last().unwrap());
    }
    // Let requested margin jobs finish before timing another session.
    while !film.pending.borrow().is_empty() {
        crate::folder_grid::drain_thumbs(
            &replies,
            &film,
            &rot,
            &gen,
            0,
            support::cm_bake_key(0),
            0,
            0,
            count.min(crate::THUMB_CACHE_MAX),
        );
        assert!(
            screen_start.elapsed() < Duration::from_secs(120),
            "grid retirement deadline"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    app.set_grid_open(false);
    flush();
    answer
}

// The Slint test adapter converts WindowSize with a fixed scale of 1. Dispatch both native
// events explicitly so the backing size and the component's logical viewport agree at 150%.
fn physical_window(app: &ui::MainWindow, w: u32, h: u32, scale: f32) {
    let size = slint::PhysicalSize::new(w, h);
    app.window().set_size(size);
    app.window()
        .dispatch_event(slint::platform::WindowEvent::Resized {
            size: size.to_logical(scale),
        });
}

fn run(
    app: &ui::MainWindow,
    gpu: &Gpu,
    root: &Path,
    paired: bool,
    width: u32,
    height: u32,
    scale: f32,
    cell: CellSize,
    rep: usize,
    count: usize,
    scrolling: bool,
) {
    let clocks = Arc::new(Stages::default());
    let list = clocks.clone();
    let up = uploader(&gpu.0);
    app.window()
        .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
    physical_window(app, width, height, scale);
    crate::sync_theme_device_scale(&app.global::<ui::Theme>(), scale);
    app.set_roll_tile_w(cell.width as f32);
    app.set_mode_in_effect(i32::from(support::MODE_BALANCED));
    let view = RollView::with(
        app,
        Box::new(move |path, w, size| {
            RollModel::start_cached(
                Arc::new(TimedList(list.clone())),
                path,
                app_walk_config(),
                w,
                size,
            )
        }),
        Some(camera_gear(&up, clocks.clone())),
    );
    crate::read_scheduler::QUEUE_WAIT_NS.store(0, Ordering::Relaxed);
    roll_thumbs::COLOUR_NS.store(0, Ordering::Relaxed);
    roll_thumbs::PACK_NS.store(0, Ordering::Relaxed);
    crate::head_service::SOURCE_OPEN_CALLS.store(0, Ordering::Relaxed);
    crate::head_service::SOURCE_REUSES.store(0, Ordering::Relaxed);
    crate::head_service::SOURCE_HANDLE_PEAK.store(0, Ordering::Relaxed);
    let mut screen = Screen {
        app,
        view,
        root,
        gpu,
        draws: 0,
        draw_ns: AtomicU64::new(0),
        gpu_wait: Duration::ZERO,
        count,
    };
    let start = Instant::now();
    library(app, true);
    let first = screen.sharp();
    let first_ms = ms(start.elapsed());
    let first_fence = ms(screen.gpu_wait);
    let first_gpu_draws = screen.view.picture().unwrap().draws;
    let first_frames = screen.draws;
    let snap = screen.view.snapshot().unwrap();
    let first_indices = first
        .iter()
        .map(|&i| snap.order.photos[i].row as usize)
        .collect::<Vec<_>>();
    let tile = snap.layout.tile_rect(0).unwrap();
    assert!(
        (app.get_roll_view_w() * scale - width as f32).abs() < 2.,
        "physical Library viewport"
    );
    let px = (tile.w * f64::from(scale))
        .min(tile.h * f64::from(scale) * 1.5)
        .ceil() as u32;
    if scrolling {
        let (moving, settle, p50, p95, steps) = screen.fast_scroll();
        let pic = screen.view.picture().unwrap();
        let memory = pic.measure(Default::default());
        let (_, _, store) = pic.kept.lock().unwrap().stats();
        let pages = memory.bytes.get("gpu.pages").copied().unwrap_or(0);
        println!("CAMERA45 scroll count={count} w={width} h={height} pct={} tile={} rep={rep} visible={} first_ms={first_ms:.3} moving_ms={moving:.3} settle_ms={settle:.3} p50_ms={p50:.3} p95_ms={p95:.3} frames={steps} pages={pages} store={store}", (scale * 100.) as u32, cell.width, first.len());
        screen.view.frame(app, None);
        drop(screen);
        drop(up);
        library(app, false);
        return;
    }
    screen.sweep();
    let whole = ms(start.elapsed());
    let (entries, payload, charged) = screen.view.picture().unwrap().kept.lock().unwrap().stats();
    {
        let starts = clocks.starts.lock().unwrap();
        println!("CAMERA45 starts photo_classes={} repeat_starts={} most_per_class={}",
            starts.len(), starts.values().map(|count| count - 1).sum::<usize>(),
            starts.values().copied().max().unwrap_or(0));
    }
    println!("CAMERA45 fence first_wait_ms={first_fence:.3} whole_wait_ms={:.3}", ms(screen.gpu_wait));
    println!("CAMERA45 source_opens={} handle_reuses={} handle_peak={} handle_limit=128", crate::head_service::SOURCE_OPEN_CALLS.load(Ordering::Relaxed), crate::head_service::SOURCE_REUSES.load(Ordering::Relaxed), crate::head_service::SOURCE_HANDLE_PEAK.load(Ordering::Relaxed));
    println!("CAMERA45 library pair={} w={} h={} pct={} tile={} rep={} visible={} first_ms={:.3} whole_ms={:.3} first_frames={} frames={} first_gpu_draws={} gpu_draws={} jobs={} heads={} width={} peak={} queue_wait_ms={:.3} list_ms={:.3} head_ms={:.3} decode_ms={:.3} emit_ms={:.3} colour_ms={:.3} pack_ms={:.3} upload_ms={:.3} draw_ms={:.3} entries={} payload={} charge={}",
        u8::from(paired),width,height,(scale*100.) as u32,cell.width,rep,first.len(),first_ms,whole,first_frames,screen.draws,first_gpu_draws,screen.view.picture().unwrap().draws,clocks.jobs.load(Ordering::Relaxed),clocks.head_calls.load(Ordering::Relaxed),clocks.drive.lock().unwrap().as_ref().unwrap().width(),clocks.peak.load(Ordering::Relaxed),total(&crate::read_scheduler::QUEUE_WAIT_NS),total(&clocks.list),total(&clocks.head),total(&clocks.decode)-total(&clocks.emit),total(&clocks.emit),total(&roll_thumbs::COLOUR_NS),total(&roll_thumbs::PACK_NS),total(&clocks.upload),total(&screen.draw_ns),entries,payload,charged);
    if !paired && width == 1920 && scale == 1.5 && cell.width == CellSize::SMALL.width && rep == 0 {
        for (w, target) in [
            (width, CellSize::MEDIUM),
            (width, CellSize::LARGE),
            (width, CellSize::SMALL),
            (width - 17, CellSize::SMALL),
        ] {
            let before = clocks.jobs.load(Ordering::Relaxed);
            let revision = screen.view.snapshot().unwrap().revision;
            physical_window(app, w, height, scale);
            app.set_roll_tile_w(target.width as f32);
            flush();
            let deadline = Instant::now() + Duration::from_secs(10);
            while screen.view.snapshot().unwrap().revision == revision {
                screen.step();
                assert!(Instant::now() < deadline, "resize model deadline");
                std::thread::sleep(Duration::from_millis(1));
            }
            app.invoke_roll_seek(0.);
            screen.sweep();
            println!(
                "CAMERA45 change w={w} tile={} decodes={}",
                target.width,
                clocks.jobs.load(Ordering::Relaxed) - before
            );
        }
    }
    screen.view.frame(app, None);
    drop(screen);
    drop(up);
    library(app, false);
    if std::env::var_os("FALCON_MEASURE47_ONLY").is_some() { return; }
    let grid_workers = crate::visible_thumb_workers();
    let matched = grid(root, &first_indices, px, grid_workers);
    if std::env::var_os("FALCON_MEASURE45_WORKERS").is_some() && !paired {
        let regular_workers = crate::thumb_pool_workers();
        let regular = grid(root, &first_indices, px, regular_workers);
        println!("CAMERA45 pool count={} pixels={px} rep={rep} regular_workers={regular_workers} visible_workers={grid_workers} regular_ms={regular:.3} visible_ms={matched:.3}", first_indices.len());
    }
    let (native_visible, native) = if cell == CellSize::MEDIUM {
        photo_grid(app, root)
    } else {
        (0, 0.)
    };
    println!("CAMERA45 grid pair={} w={width} h={height} pct={} tile={} rep={rep} visible={} pixels={px} matched_ms={matched:.3} native_visible={native_visible} native_ms={native:.3} workers={grid_workers}",u8::from(paired),(scale*100.) as u32,cell.width,first.len());
}

#[cfg(windows)]
fn curve_wall_time() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

#[cfg(not(windows))]
fn curve_wall_time() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    format!(
        "unix-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
    )
}

struct CurveFill {
    ranks: std::ops::Range<usize>,
    something: Duration,
    sharp: Duration,
    soft: usize,
    frames: Vec<f64>,
}

impl Screen<'_> {
    /// A milestone requires the states of the actual drawn tiles and a completed GPU frame.
    fn curve_fill(
        &mut self,
        start: Instant,
        previous: std::ops::Range<usize>,
    ) -> Option<CurveFill> {
        let mut something = None;
        let mut frames = Vec::new();
        let mut draws = self.view.picture().map_or(0, |p| p.draws);
        loop {
            let draw = self.step();
            let complete_list = self
                .view
                .snapshot()
                .is_some_and(|s| s.order.photos.len() == self.count);
            if let Some(picture) = self.view.picture() {
                if picture.draws != draws {
                    draws = picture.draws;
                    frames.push(ms(draw));
                }
                if complete_list {
                    let (ranks, states) = picture.states();
                    let needed = |rank: &usize| !previous.contains(rank);
                    if !ranks.is_empty() && ranks.len() == states.len() {
                        let mut shown = ranks
                            .clone()
                            .zip(states)
                            .filter(|(rank, _)| needed(rank))
                            .peekable();
                        shown.peek()?;
                        let (mut empty, mut soft) = (0, 0);
                        for (_, state) in shown {
                            empty += usize::from(state == 0);
                            soft += usize::from(state != 0 && state != 2);
                        }
                        if empty == 0 {
                            if soft == 0 {
                                self.fence();
                                let sharp = start.elapsed();
                                let (something, soft) = something.unwrap_or((sharp, 0));
                                return Some(CurveFill {
                                    ranks,
                                    something,
                                    sharp,
                                    soft,
                                    frames,
                                });
                            }
                            if something.is_none() {
                                self.fence();
                                something = Some((start.elapsed(), soft));
                            }
                        }
                    }
                }
            }
            assert!(
                start.elapsed() < Duration::from_secs(120),
                "big Library tiles did not fill"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn curve_run(gpu: &Gpu, root: &Path, paired: bool, columns: usize, rep: usize) {
    use falcon_gpu::roll::Tier;
    const SCALE: f32 = 1.5;
    let app = boot(1280., 800.);
    let up = uploader(&gpu.0);
    let clocks = Arc::new(Stages::default());
    let list = clocks.clone();
    let cell = match columns {
        26 => CellSize::SMALL,
        13 => CellSize::MEDIUM,
        _ => CellSize::LARGE,
    };
    app.window()
        .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
            scale_factor: SCALE,
        });
    physical_window(&app, 3840, 2088, SCALE);
    crate::sync_theme_device_scale(&app.global::<ui::Theme>(), SCALE);
    app.set_roll_tile_w(cell.width as f32);
    app.set_mode_in_effect(i32::from(support::MODE_BALANCED));
    let view = RollView::with(
        &app,
        Box::new(move |path, viewport, size| {
            RollModel::start_cached(
                Arc::new(TimedList(list.clone())),
                path,
                app_walk_config(),
                viewport,
                size,
            )
        }),
        Some(camera_gear(&up, clocks.clone())),
    );
    crate::inspection::wire_roll_size(
        &app,
        &std::rc::Rc::new(std::cell::Cell::new(Instant::now())),
        view.sizes.clone(),
        |_, _, _| {},
    );
    for timer in [
        &crate::read_scheduler::QUEUE_WAIT_NS,
        &roll_thumbs::COLOUR_NS,
        &roll_thumbs::PACK_NS,
    ] {
        timer.store(0, Ordering::Relaxed);
    }
    let mut screen = Screen {
        app: &app,
        view,
        root,
        gpu,
        draws: 0,
        draw_ns: AtomicU64::new(0),
        gpu_wait: Duration::ZERO,
        count: COUNT,
    };
    let started = curve_wall_time();
    let start = Instant::now();
    library(&app, true);
    let presets = crate::inspection::RollSize::viewport(&app).photo_columns();
    let start_columns = presets.count(cell.width);
    app.invoke_roll_size_wheel((start_columns as f32 - columns as f32) * 60., 0., 0.);
    let first = screen
        .curve_fill(start, 0..0)
        .expect("first Library screen");
    let snap = screen.view.snapshot().unwrap();
    assert_eq!(app.window().size(), slint::PhysicalSize::new(3840, 2088));
    assert!(
        (app.get_roll_view_w() * SCALE - 3840.).abs() < 2.,
        "physical Library viewport"
    );
    let viewport = f64::from(app.get_roll_view_h());
    let max_scroll = (snap.layout.height() + TOP_PAD + END_PAD - viewport).max(0.);
    let tile = snap.layout.tile_rect(0).unwrap();
    assert_eq!(
        snap.layout.rows_in(tile.y..tile.y + 1.0)[0].ranks.len(),
        columns
    );
    let tile_px = [tile.w, tile.h].map(|n| (n * f64::from(SCALE)).round());
    let tier =
        roll_thumbs::requested_tier(tile_px, f64::from(SCALE), snap.layout.base_thumbnail_size());
    // The generated JPEGs have a 1620 px preview. The source follows tile coverage
    // within a class, as checked by the source probe and the regression rows.
    let source = match tier {
        Tier::Medium => "jpeg-preview/shared256",
        Tier::Large | Tier::Year | Tier::HighDpi if tile_px[0] <= 1620. => "jpeg-preview",
        Tier::Large | Tier::Year | Tier::HighDpi => "scaled-main-jpeg",
        Tier::Small => unreachable!("Library photos use at least Medium"),
    };
    let visible = first.ranks.len();
    let draw = total(&screen.draw_ns);
    let fence = ms(screen.gpu_wait);
    let mut stages = String::new();
    use std::fmt::Write;
    let decode = total(&clocks.decode);
    let emit = total(&clocks.emit);
    for (stage, time) in [
        ("list", total(&clocks.list)),
        ("head", total(&clocks.head)),
        ("decode", (decode - emit).max(0.)),
        ("emit", emit),
        ("colour", total(&roll_thumbs::COLOUR_NS)),
        ("pack", total(&roll_thumbs::PACK_NS)),
        ("upload", total(&clocks.upload)),
        ("draw", draw),
        ("queue_wait", total(&crate::read_scheduler::QUEUE_WAIT_NS)),
        ("fence", fence),
    ] {
        write!(stages, " {stage}_ms={time:.3}").unwrap();
    }
    let scrolled = Instant::now();
    let second = if max_scroll > 0. {
        app.invoke_roll_seek((viewport / max_scroll).min(1.) as f32);
        screen.curve_fill(scrolled, first.ranks.clone())
    } else {
        None
    };
    let ended = curve_wall_time();
    if max_scroll > 0. {
        assert!(
            (screen.view.pos(&app) - viewport.min(max_scroll)).abs() < 1.,
            "one Library page down"
        );
    }
    let newly_visible = second.as_ref().map_or(0, |fill| {
        fill.ranks
            .clone()
            .filter(|r| !first.ranks.contains(r))
            .count()
    });
    let scroll_ms = second
        .as_ref()
        .map_or_else(|| "NA".into(), |fill| format!("{:.3}", ms(fill.sharp)));
    let pic = screen.view.picture().unwrap();
    let memory = pic.measure(Default::default());
    let (_, _, store) = pic.kept.lock().unwrap().stats();
    let pages = memory.bytes.get("gpu.pages").copied().unwrap_or(0);
    let workers = clocks.drive.lock().unwrap().as_ref().unwrap().width();
    let mut frames = first.frames;
    let first_draw = frames[0];
    frames.sort_by(f64::total_cmp);
    let p50 = (frames[(frames.len() - 1) / 2] + frames[frames.len() / 2]) / 2.;
    let p95 = frames[(frames.len() * 95).div_ceil(100) - 1];
    let [w, h] = tile_px;
    let (something_ms, sharp_ms) = (ms(first.something), ms(first.sharp));
    let per_ms = sharp_ms / visible as f64;
    let folder = if paired { "paired" } else { "single" };
    println!("CURVE72 folder={folder} columns={columns} rep={rep} start={started} end={ended} tile={w}x{h} visible={visible} tier={tier:?} source={source} something_ms={something_ms:.3} sharp_ms={sharp_ms:.3} per_ms={per_ms:.3} soft_at_something={} scroll_new={newly_visible} scroll_ms={scroll_ms} first_draw_ms={first_draw:.3} p50_draw_ms={p50:.3} p95_draw_ms={p95:.3} frames={} pages={pages} store={store} workers={workers}{stages}", first.soft, frames.len());
    library(&app, false);
    screen.view.frame(&app, None);
    assert!(screen.view.snapshot().is_none() && screen.view.picture().is_none());
    drop(screen);
    drop(up);
    // Closing cancels queued reads. Let outstanding reads release their timing closures
    // before the next run resets the shared stage counters.
    let deadline = Instant::now() + Duration::from_secs(15);
    while Arc::strong_count(&clocks) != 1 {
        assert!(Instant::now() < deadline, "previous Library run still has readers");
        std::thread::sleep(Duration::from_millis(1));
    }
    gpu.0
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("GPU finished closing Library");
}

/// Isolate the source route from the screen clocks. The 1620 px preview covers
/// the three-column tile, and the two-column tile needs the main image.
fn curve_source_probe(root: &Path) {
    let shots = falcon_decode::scan_folder(root).expect("generated paired photos");
    for (row, shot) in shots.iter().take(3).enumerate() {
        assert!(shot.has_raw && shot.has_jpg);
        let path = shot.jpg.as_deref().unwrap();
        let mut file = std::fs::File::open(path).expect("generated JPEG");
        let facts = falcon_decode::head::read_open_file_facts(
            path,
            falcon_decode::head::FileRole::Finished,
            &mut file,
        );
        for target in [256, 512, 1024, 1260] {
            assert!(roll_thumb::shared_preview(&mut file, &facts, target, None)
                .is_some_and(|frame| frame.w.max(frame.h) >= target));
        }
        assert!(roll_thumb::shared_preview(&mut file, &facts, 1893, None).is_none());
        let targets = if row % 2 == 0 {
            [1260, 1893]
        } else {
            [1893, 1260]
        };
        for target in targets {
            let file = std::fs::File::open(path).expect("generated JPEG");
            let start = Instant::now();
            let frame = roll_thumb::ThumbnailReader::current()
                .covering_from_file(shot, &facts, Some(file), true, target)
                .expect("covering generated JPEG frame");
            println!(
                "CURVE72 source_probe sample={row} target={target} output={} decode_ms={:.3}",
                frame.w.max(frame.h),
                ms(start.elapsed())
            );
        }
    }
}

#[cfg(windows)]
fn curve_process() {
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetPriorityClass, GetProcessAffinityMask,
    };
    let (mut process_mask, mut system_mask) = (0, 0);
    let process = unsafe { GetCurrentProcess() };
    unsafe { GetProcessAffinityMask(process, &mut process_mask, &mut system_mask) }
        .expect("read the test's own CPU affinity");
    let priority = unsafe { GetPriorityClass(process) };
    println!(
        "CURVE72 affinity={process_mask:#X} allowed_cpus={} priority={priority:#X}",
        process_mask.count_ones()
    );
}

#[test]
#[ignore = "generated 45 MP camera fixtures and headless GPU, 4K Library opening and page-down"]
fn big_tiles_loading_curve() {
    let base = PathBuf::from(
        std::env::var_os("CARGO_TARGET_DIR").expect("explicit generated test target"),
    )
    .join("measure45-fixtures");
    assert!(
        base.join(".falcon-generated-measure45").is_file() && base.join("summary.json").is_file(),
        "generate the complete camera measurement set first"
    );
    let repeats = std::env::var("FALCON_MEASURE45_REPEATS")
        .ok()
        .map_or(3, |s| s.parse::<usize>().expect("numeric repeats"));
    assert!(repeats > 0);
    support::set_diagnostic_logging(false);
    crate::support::init_writer();
    let gpu = device().expect("headless GPU adapter");
    #[cfg(windows)]
    curve_process();
    println!(
        "CURVE72 parallelism={}",
        std::thread::available_parallelism().map_or(1, |n| n.get())
    );
    for paired in [true, false] {
        let root = base.join(if paired { "paired" } else { "single" });
        for columns in [26, 16, 13, 10, 8, 7, 6, 5, 4, 3, 2] {
            for rep in 1..=repeats {
                curve_run(&gpu, &root, paired, columns, rep);
            }
        }
    }
    curve_source_probe(&base.join("paired"));
}

#[test]
#[ignore = "generated 45 MP camera folder, headless opening, grid and resize measurement"]
fn camera_folder_latency() {
    let base = PathBuf::from(
        std::env::var_os("CARGO_TARGET_DIR").expect("explicit generated test target"),
    )
    .join("measure45-fixtures");
    assert!(
        base.join(".falcon-generated-measure45").is_file(),
        "generate camera measurement files first"
    );
    let focus = std::env::var_os("FALCON_MEASURE45_FOCUS").is_some();
    let repeats = std::env::var("FALCON_MEASURE45_REPEATS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    support::set_diagnostic_logging(false);
    crate::support::init_writer();
    let gpu = device().expect("headless GPU adapter");
    let app = boot(1280., 800.);
    for rep in 0..repeats {
        for paired in [false, true] {
            let root = base.join(if paired { "paired" } else { "single" });
            for (w, h) in [(1920, 1200), (1280, 800)] {
                for scale in [1.5, 1.] {
                    for cell in [CellSize::MEDIUM, CellSize::SMALL, CellSize::LARGE] {
                        if focus && !(w == 1920 && scale == 1.5 && cell == CellSize::MEDIUM) {
                            continue;
                        }
                        run(&app, &gpu, &root, paired, w, h, scale, cell, rep, COUNT, false);
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "generated camera files and headless GPU, scroll and screen memory"]
fn camera_scroll_latency() {
    let base = PathBuf::from(std::env::var_os("CARGO_TARGET_DIR").unwrap()).join("measure45-fixtures");
    assert!(base.join(".falcon-generated-measure45").is_file());
    support::set_diagnostic_logging(false);
    crate::support::init_writer();
    let gpu = device().expect("headless GPU adapter");
    let app = boot(1280., 800.);
    let large_matrix = std::env::var_os("FALCON_MEASURE45_WIDE").is_some();
    let many = large_matrix.then(super::session_benchmark::files);
    let camera = base.join("single");
    let repeats = if large_matrix { 1 } else { 3 };
    let windows = if large_matrix { &[(3440, 1440), (5120, 2160), (6016, 3384)][..] } else { &[(1920, 1200)][..] };
    for rep in 0..repeats {
        for &(width, height) in windows {
            for scale in [1., 1.5] {
                for cell in [CellSize::SMALL, CellSize::MEDIUM, CellSize::LARGE] {
                    if !large_matrix && (scale != 1.5 || cell == CellSize::SMALL) { continue; }
                    run(&app, &gpu, &camera, false, width, height, scale, cell, rep, COUNT, true);
                    if let Some(many) = &many {
                        run(&app, &gpu, &many.0, false, width, height, scale, cell, rep, 5_000, true);
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "generated camera and grid scroll publication measurements"]
fn photo_thumbnail_latency47() {
    let base =
        PathBuf::from(std::env::var_os("CARGO_TARGET_DIR").unwrap()).join("measure45-fixtures");
    assert!(base.join(".falcon-generated-measure45").is_file());
    let root = base.join("single");
    support::set_diagnostic_logging(false);
    crate::support::init_writer();
    let gpu = device().expect("headless GPU adapter");
    let app = boot(1280., 800.);
    app.window()
        .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: 1.5 });
    physical_window(&app, 1920, 1200, 1.5);
    crate::sync_theme_device_scale(&app.global::<ui::Theme>(), 1.5);
    let mode = std::env::var("FALCON_MEASURE47_ONLY").unwrap();
    if mode == "many" {
        let files = super::session_benchmark::files();
        photo_fill(&app, &files.0, 5000, false, true);
    } else if mode == "pool" {
        let ordinary = crate::thumb_pool_workers();
        let full = crate::visible_thumb_workers();
        let mut widths = vec![ordinary, full.div_ceil(2), full];
        widths.dedup();
        if std::env::var_os("FALCON_MEASURE47_REVERSE").is_some() {
            widths.reverse();
        }
        for width in widths {
            let duration = grid(&root, &(0..24).collect::<Vec<_>>(), crate::THUMB_DIM, width);
            println!("CAMERA47 pool workers={width} count=24 wall_ms={duration:.3}");
        }
        let whole = grid(&root, &(0..COUNT).collect::<Vec<_>>(), crate::THUMB_DIM, full);
        println!("CAMERA47 floor workers={full} count={COUNT} wall_ms={whole:.3}");
    } else {
        run(
            &app,
            &gpu,
            &root,
            false,
            1920,
            1200,
            1.5,
            CellSize::MEDIUM,
            0,
            COUNT,
            false,
        );
        run(
            &app,
            &gpu,
            &root,
            false,
            1920,
            1200,
            1.5,
            CellSize::MEDIUM,
            0,
            COUNT,
            true,
        );
        photo_fill(&app, &root, COUNT, false, true);
        photo_fill(&app, &root, COUNT, true, false);
    }
}

//! The draw that returns to the first tile uses its retained pixels.
use super::*;
use falcon_decode::walk::DiskLister;
use std::io::Read;

/// Falsifiers: treat a sharp HighDpi picture as terminal by class, or keep a finished
/// decode entry after a bigger destination has made its pixels soft.
#[test]
fn roll_sharp_zoom_outgrows_the_kept_picture_within_one_class() {
    use falcon_gpu::roll::Tier;
    let Some(gpu) = require_gpu() else { return };
    let up = uploader(&gpu.0);
    let app = boot(2560., 1392.);
    app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: 1.5 });
    let size = slint::PhysicalSize::new(3840, 2088);
    app.window().set_size(size);
    app.window().dispatch_event(slint::platform::WindowEvent::Resized { size: size.to_logical(1.5) });
    crate::sync_theme_device_scale(&app.global::<ui::Theme>(), 1.5);
    let larger = Arc::new(AtomicBool::new(false));
    let reads = Arc::new(AtomicUsize::new(0));
    let (upgrade, decode_count) = (larger.clone(), reads.clone());
    let gear = Gear {
        service: Arc::new(move |drive, gamut, profile| {
            let (upgrade, count) = (upgrade.clone(), decode_count.clone());
            ThumbService::with(
                drive.scheduler(), gamut, profile,
                Arc::new(|_, _| falcon_decode::head::HeadFacts { stored_dims: Some((2400, 1600)), ..Default::default() }),
                Arc::new(|_| false),
                Arc::new(move |_, emit| {
                    count.fetch_add(1, Ordering::SeqCst);
                    let (w, h, colour) = if upgrade.load(Ordering::Acquire) { (1905, 1270, SHARP) } else { (1268, 845, SOFT) };
                    emit(State::Sharp, flat(colour, w, h));
                    Ok(())
                }),
                Arc::new(|_| crate::review_peek::ReviewPeek::Absent),
            )
        }),
        ..real_gear(&up)
    };
    let tree = Tree::new(vec!["generated".into()], 1, None);
    let mut view = view_with(&app, &tree, Some(gear), CellSize::LARGE);
    crate::inspection::wire_roll_size(
        &app, &std::rc::Rc::new(std::cell::Cell::new(Instant::now())), view.sizes.clone(), |_, _, _| {},
    );
    library(&app, true);
    app.invoke_roll_size_wheel(4. * 60., 0., 0.);
    draw_until(&app, &mut view, &gpu, "sharp three-column tile", |v| {
        v.picture().is_some_and(|p| p.instances().first().is_some_and(|i| i.cell[2] == 1268. && i.state == 2))
    });
    assert_eq!(reads.load(Ordering::SeqCst), 1);
    let snapshot = view.snapshot().unwrap();
    let key = snapshot.order.photos[0];
    let two = [1905, 1275];
    let cache_key = crate::roll_thumbs::kept::Key::new(snapshot, key, Tier::HighDpi, two, Gamut::Srgb, 0, &Default::default());
    let kept = view.picture().unwrap().kept.clone();
    let kept_state = kept.lock().unwrap().best(&cache_key, two, false, false).unwrap().1;
    // Exercise the still-resident GPU slot independently of the session-store hit.
    let budget = kept.lock().unwrap().limit;
    kept.lock().unwrap().trim(0);
    kept.lock().unwrap().trim(budget);
    up.hold.store(true, Ordering::Release);
    larger.store(true, Ordering::Release);
    app.invoke_roll_size_wheel(60., 0., 0.);
    draw_until(&app, &mut view, &gpu, "two-column layout", |v| {
        v.picture().is_some_and(|p| p.instances().first().is_some_and(|i| i.cell[2] == 1905.))
    });
    let instance = view.picture().unwrap().instances()[0];
    assert_eq!(instance.tier, Tier::HighDpi as u32);
    assert_eq!((kept_state, instance.state), (State::Soft, 1), "the kept and GPU copies both become soft");
    up.hold.store(false, Ordering::Release);
    draw_until(&app, &mut view, &gpu, "sharp two-column tile", |v| states(v) == [2]);
    assert_eq!(reads.load(Ordering::SeqCst), 2);
    let (_, state, image) = kept.lock().unwrap().best(&cache_key, two, false, false).unwrap();
    assert_eq!((state, image.width), (State::Sharp, 1905));
}

#[test]
fn kept_thumbnail_returns_changes_and_releases() {
    let Some(gpu) = device() else { return };
    let root = std::env::temp_dir().join(format!("falcon-roll-kept-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    struct Directory(PathBuf);
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _directory = Directory(root.clone());
    let n = 450;
    for row in 0..n {
        std::fs::write(root.join(format!("p{row:06}.jpg")), [80u8]).unwrap();
    }
    let app = boot(900.0, 620.0);
    app.set_roll_tile_w(CellSize::MEDIUM.width as f32);
    let up = uploader(&gpu.0);
    let opens = Arc::new(AtomicUsize::new(0));
    let count = opens.clone();
    let gear = Gear {
        service: Arc::new(move |drive, gamut, profile| {
            let (heads, decodes) = (count.clone(), count.clone());
            ThumbService::with(
                drive.scheduler(),
                gamut,
                profile,
                Arc::new(move |path, _| {
                    let _file = std::fs::File::open(path).unwrap();
                    if path.ends_with("p000000.jpg") {
                        heads.fetch_add(1, Ordering::SeqCst);
                    }
                    falcon_decode::head::HeadFacts {
                        date: falcon_decode::head::DateState::KnownAbsent,
                        stored_dims: Some((30, 20)),
                        ..Default::default()
                    }
                }),
                Arc::new(|_| false),
                Arc::new(move |job, emit| {
                    let path = job.shot.jpg.as_ref().unwrap();
                    let mut file = std::fs::File::open(path).unwrap();
                    if path.ends_with("p000000.jpg") {
                        decodes.fetch_add(1, Ordering::SeqCst);
                    }
                    let mut colour = [0];
                    file.read_exact(&mut colour).unwrap();
                    if emit(State::Soft, flat(SOFT, 3, 2)) {
                        emit(State::Sharp, flat([colour[0], 50, 170, 255], 30, 20));
                    }
                    Ok(())
                }),
                Arc::new(|_| crate::review_peek::ReviewPeek::Absent),
            )
        }),
        ..real_gear(&up)
    };
    let mut view = RollView::with(
        &app,
        Box::new(|root, w, h| {
            RollModel::start(Arc::new(DiskLister), root, app_walk_config(), w, h)
        }),
        Some(gear),
    );
    library(&app, true);
    let render = |view: &mut RollView| {
        view.frame(&app, Some(&root));
        flush();
        view.render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
    };
    let sharp = |view: &RollView| {
        let s = states(view);
        !s.is_empty() && s.iter().all(|v| *v == 2)
    };
    let until = |view: &mut RollView, predicate: &dyn Fn(&RollView) -> bool| {
        let start = Instant::now();
        loop {
            render(view);
            if predicate(view) {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "generated Library deadline"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    until(&mut view, &|v| {
        sharp(v)
            && v.session
                .as_ref()
                .and_then(|s| s.shown.as_ref())
                .is_some_and(|s| s.progress == Progress::Finished && s.order.photos.len() == n)
    });
    let first_pixel = |view: &RollView| {
        let p = view.picture().unwrap();
        let c = p.instances()[0].cell;
        pixel(
            &gpu,
            p.target().unwrap(),
            (c[0] + c[2] / 2.0) as u32,
            (c[1] + c[3] / 2.0) as u32,
        )
    };
    let original = first_pixel(&view);
    let first_opens = opens.load(Ordering::SeqCst);
    assert!(first_opens >= 2);
    // The backdrop must get the exact bytes and device rectangle of the landed
    // picture. Substituting the cell for its fitted photo or using a new decode fails.
    {
        let shown = view.session.as_ref().unwrap().shown.as_ref().unwrap();
        let picture = view.picture().unwrap();
        let origin = [11., 19.];
        let sources = picture.visible_pixels(shown, origin);
        let first = sources.first().expect("retained first visible tile");
        assert_eq!(first.key, shown.order.photos[0]);
        let quad = picture.instances()[0];
        assert_eq!(first.photo, [origin[0]+quad.cell[0]+quad.photo[0], origin[1]+quad.cell[1]+quad.photo[1], quad.photo[2], quad.photo[3]]);
        assert_eq!(first.clip, [origin[0]+quad.cell[0], origin[1]+quad.cell[1], quad.cell[2], quad.cell[3]]);
        assert_eq!(first.uv, [0., 0., 1., 1.]);
        assert_eq!(first.pixels.rgba(), [80, 50, 170, 255].repeat(30 * 20));
        assert_eq!(opens.load(Ordering::SeqCst), first_opens);
    }
    for park in [false, true] {
        app.invoke_roll_seek(1.0);
        until(&mut view, &sharp);
        assert!(view.picture().unwrap().states().0.start > n / 2);
        if park {
            library(&app, false);
            view.frame(&app, Some(&root));
            library(&app, true);
        }
        app.invoke_roll_seek(0.0);
        render(&mut view);
        assert_eq!(view.picture().unwrap().states().0.start, 0);
        assert!(sharp(&view));
        assert_eq!(first_pixel(&view), original);
        assert_eq!(opens.load(Ordering::SeqCst), first_opens);
    }
    let showing_size = |v: &RollView, target| {
        let expected = crate::roll_layout::FixedCells::ungrouped(f64::from(app.get_roll_view_w()), target, 1)
            .tile_rect(0).unwrap();
        v.session.as_ref().and_then(|s| s.shown.as_ref()).and_then(|s| s.layout.tile_rect(0))
            .is_some_and(|r| (r.w, r.h) == (expected.w, expected.h))
    };
    app.set_roll_tile_w(CellSize::SMALL.width as f32);
    until(&mut view, &|v| sharp(v) && showing_size(v, CellSize::SMALL));
    let small_opens = opens.load(Ordering::SeqCst);
    assert_eq!(small_opens, first_opens, "a smaller tile uses the existing complete picture");
    app.set_roll_tile_w(CellSize::MEDIUM.width as f32);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        view.frame(&app, Some(&root));
        assert!(Instant::now() < deadline);
        if showing_size(&view, CellSize::MEDIUM) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    render(&mut view);
    assert!(sharp(&view));
    assert_eq!(first_pixel(&view), original);
    assert_eq!(opens.load(Ordering::SeqCst), small_opens);

    std::fs::write(root.join("p000000.jpg"), [220, 1]).unwrap();
    until(&mut view, &|v| {
        opens.load(Ordering::SeqCst) > small_opens && sharp(v) && first_pixel(v) != original
    });
    let replaced = first_pixel(&view);
    assert!(replaced[0] > original[0]);
    let store = view.picture().unwrap().kept.clone();
    let weak = Arc::downgrade(&store);
    store.lock().unwrap().trim(0);
    let before_miss = opens.load(Ordering::SeqCst);
    let shown = view.session.as_ref().unwrap().shown.as_ref().unwrap();
    assert!(view.picture().unwrap().visible_pixels(shown, [0., 0.]).is_empty());
    assert_eq!(opens.load(Ordering::SeqCst), before_miss);
    app.invoke_roll_seek(1.0);
    until(&mut view, &sharp);
    app.invoke_roll_seek(0.0);
    until(&mut view, &sharp);
    assert!(opens.load(Ordering::SeqCst) > before_miss);
    assert_eq!(first_pixel(&view), replaced);
    assert_eq!(store.lock().unwrap().stats(), (0, 0, 0));
    drop(store);
    library(&app, false);
    view.frame(&app, None);
    let start = Instant::now();
    while weak.upgrade().is_some() {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(1));
    }
    eprintln!(
        "KEPT38 real first-photo opens={} after size={} after replacement and eviction={}",
        first_opens,
        small_opens,
        opens.load(Ordering::SeqCst)
    );
}

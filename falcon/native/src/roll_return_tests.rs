//! Offscreen return through the real roll frame and hidden-Library page release.
use super::*;

#[test]
fn released_library_returns_sharp_without_frame_inflation() {
    let Some(gpu) = device() else {
        eprintln!("no GPU adapter: Library return row skipped");
        return;
    };
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["Return".into()], 600, None);
    let (readers, up) = (Readers::new(0), uploader(&gpu.0));
    readers.width.store(4, Ordering::Release);
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::SMALL);
    library(&app, true);
    until(&app, &mut view, 600, true);
    // Repeat within the roll, where the first and last visible rows must both be prepared.
    for seek in [0.0, 0.4] {
        app.invoke_roll_seek(seek);
        draw_until(&app, &mut view, &gpu, "a sharp Library screen", |view| {
            let drawn = states(view);
            drawn.len() >= 8 && drawn.iter().all(|&state| state == 2)
        });
        let (ranks, sharp) = view.picture().unwrap().states();
        assert_eq!(ranks.start == 0, seek == 0.0);

        library(&app, false);
        draw(&app, &mut view, &gpu);
        let picture = view.picture().unwrap();
        picture.test_facts(Default::default());
        assert!(picture.page_bytes() > 0);
        let store = picture.kept.lock().unwrap();
        assert_eq!(store.stats().2, store.bytes, "no copies before the graphics release");
        drop(store);

        view.release_parked(&app, &gpu.0, &gpu.1, 0, usize::MAX, 0, &[]);
        assert_eq!(view.picture().unwrap().page_bytes(), 0);
        // Let the parked worker finish the work the photo view gave it before drawing the return.
        view.picture().unwrap().test_facts(Default::default());
        let picture = view.picture().unwrap();
        let before = picture.frame_inflations;
        let (ordinary, charged, limit) = {
            let store = picture.kept.lock().unwrap();
            (store.bytes, store.stats().2, store.limit)
        };

        library(&app, true);
        draw(&app, &mut view, &gpu);
        let picture = view.picture().unwrap();
        assert_eq!(picture.states(), (ranks, sharp), "the first return frame is sharp");
        // Falsifier: restore packed RAM hits in reserve_view after releasing all the pages.
        assert_eq!(picture.frame_inflations - before, 0, "packed thumbnails expanded by the return frame");
        assert!(charged > ordinary && charged <= limit, "the prepared copies fit the thumbnail budget");
    }
}

#[cfg(windows)]
#[test]
fn windows_memory_hold_gives_back_and_pauses_return_copies() {
    let Some(gpu) = device() else {
        eprintln!("no GPU adapter: Library return hold row skipped");
        return;
    };
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["Return".into()], 600, None);
    let (readers, up) = (Readers::new(0), uploader(&gpu.0));
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::SMALL);
    library(&app, true);
    until(&app, &mut view, 600, true);
    draw_until(&app, &mut view, &gpu, "a sharp Library screen", |view| {
        let drawn = states(view);
        drawn.len() >= 8 && drawn.iter().all(|&state| state == 2)
    });
    let sharp = view.picture().unwrap().states();
    let store_bytes = |view: &RollView| {
        let store = view.picture().unwrap().kept.lock().unwrap();
        (store.bytes, store.stats().2 - store.bytes, store.limit)
    };

    library(&app, false);
    draw(&app, &mut view, &gpu);
    view.release_parked(&app, &gpu.0, &gpu.1, 0, usize::MAX, 0, &[]);
    view.picture().unwrap().test_facts(Default::default());
    let (ordinary, prepared, limit) = store_bytes(&view);
    assert!(prepared > 0);

    view.hold_return_preparation(true);
    assert_eq!(store_bytes(&view), (ordinary, 0, limit), "the hold gives the copies back at once");
    draw(&app, &mut view, &gpu);
    view.picture().unwrap().test_facts(Default::default());
    assert_eq!(store_bytes(&view), (ordinary, 0, limit), "work stays paused during the hold");

    view.hold_return_preparation(false);
    draw(&app, &mut view, &gpu);
    view.picture().unwrap().test_facts(Default::default());
    assert!(store_bytes(&view).1 > 0, "the return can be prepared again once the hold lifts");

    view.hold_return_preparation(true);
    library(&app, true);
    draw(&app, &mut view, &gpu);
    let picture = view.picture().unwrap();
    assert_eq!(picture.states(), sharp, "the first return frame is sharp even under the hold");
    assert!(picture.frame_inflations > 0, "the return unpacks the missing copies during the hold");
}

#[derive(Clone, Copy, Debug)]
enum FarJump {
    Up,
    Home,
    End,
}

fn far_jump(jump: FarJump, check_inflations: bool) {
    let Some(gpu) = device() else {
        eprintln!("no GPU adapter: Library far jump row skipped");
        return;
    };
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["A".into(), "B".into()], 2_000, None);
    let (readers, up) = (Readers::new(0), uploader(&gpu.0));
    readers.width.store(4, Ordering::Release);
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::SMALL);
    library(&app, true);
    until(&app, &mut view, 4_000, true);

    let snapshot = view.snapshot().unwrap().clone();
    let heading = snapshot.layout.heading_rect(1).unwrap().y;
    let height = f64::from(app.get_roll_view_h());
    let range = TOP_PAD + snapshot.layout.height() + end_pad(&app) - height;
    let seek = |pos: f64| app.invoke_roll_seek((pos / range) as f32);
    let away = match jump {
        FarJump::Up => heading + 6.0 * height,
        FarJump::Home | FarJump::End => range / 2.0,
    };
    let go = |view: &mut RollView| match jump {
        FarJump::Up => app.invoke_roll_up_click(),
        FarJump::Home => { view.key(&app, roll_keys::Key::Home); }
        FarJump::End => { view.key(&app, roll_keys::Key::End); }
    };
    let sharp = |view: &mut RollView| {
        let drawn = states(view);
        drawn.len() >= 8 && drawn.iter().all(|&state| state == 2)
    };

    seek(away);
    draw(&app, &mut view, &gpu);
    if matches!(jump, FarJump::Home) {
        let rank = view.picture().unwrap().states().0.start + 1;
        view.overview_move(&app, rank);
    }
    go(&mut view);
    draw_until(&app, &mut view, &gpu, "the jump's sharp destination", sharp);
    let (ranks, pixels) = view.picture().unwrap().states();
    assert!((view.pos(&app) - away).abs() > 3.0 * height, "{jump:?} moves several screens");
    match jump {
        FarJump::Up => {
            assert!((view.pos(&app) - heading).abs() < 1.0);
            seek(heading + 8.0);
        }
        FarJump::Home => view.overview_move(&app, 1),
        FarJump::End => view.overview_move(&app, snapshot.order.photos.len() - 2),
    }
    draw(&app, &mut view, &gpu);
    seek(away);
    draw_until(&app, &mut view, &gpu, "the far-away screen is sharp", sharp);
    let away_ranks = view.picture().unwrap().states().0;
    assert!(ranks.end <= away_ranks.start || away_ranks.end <= ranks.start);
    if check_inflations {
        // The count describes completed preparation. The separate first-frame row can
        // jump as soon as the far screen is ready, even if the preparation is overtaken.
        draw_until(&app, &mut view, &gpu, "the destination's prepared copies", |view| {
            let store = view.picture().unwrap().kept.lock().unwrap();
            let (copies, bytes) = store.return_copy_stats();
            assert!(store.bytes + bytes <= store.limit);
            copies >= pixels.len()
        });
    }
    let before = view.picture().unwrap().frame_inflations;

    go(&mut view);
    draw(&app, &mut view, &gpu);
    let picture = view.picture().unwrap();
    if check_inflations {
        assert_eq!(picture.frame_inflations - before, 0, "{jump:?} packed pictures unpacked in the first frame");
    } else {
        assert_eq!(picture.states(), (ranks, pixels), "{jump:?} first frame shows every picture");
    }
}

#[test]
fn far_up_remembers_heading_when_visible_ranks_stay_the_same() {
    let Some(gpu) = device() else {
        eprintln!("no GPU adapter: Library far Up heading row skipped");
        return;
    };
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["A".into(), "B".into()], 2_000, None);
    let (readers, up) = (Readers::new(0), uploader(&gpu.0));
    let mut view = view_with(&app, &tree, None, CellSize::SMALL);
    library(&app, true);
    until(&app, &mut view, 4_000, true);
    let snapshot = view.snapshot().unwrap().clone();
    let heading = snapshot.layout.heading_rect(1).unwrap().y;
    let drive = crate::read_scheduler::SessionDrive::new(Path::new("R").to_path_buf());
    let mut picture = Picture::new(&gpu.0, drive, &gear(&readers, &up)).unwrap();
    let mut returns = Vec::new();
    let mut render = |pos| {
        let frame = picture_view(&app, pos);
        crate::roll_headings::place(&app, &snapshot, &frame);
        picture.draw(&app, &gpu.0, &gpu.1, &gpu.2, &snapshot, frame, None, None, (Gamut::Srgb, 0), &mut returns);
        picture.states().0
    };

    // Keep the same published order while a small scroll makes Up available.
    let ranks = render(heading);
    assert!(!app.get_roll_up_ready());
    assert_eq!(render(heading + 8.0), ranks);
    assert!(app.get_roll_up_ready());
    render(heading + 6.0 * f64::from(app.get_roll_view_h()));
    assert_eq!(picture.test_jump_target(), Some((heading, true)),
        "scrolling away starts preparation for the heading made available within the same ranks");
}

#[test]
fn far_up_does_not_unpack_in_the_first_frame() {
    far_jump(FarJump::Up, true);
}

#[test]
fn far_home_does_not_unpack_in_the_first_frame() {
    far_jump(FarJump::Home, true);
}

#[test]
fn far_end_does_not_unpack_in_the_first_frame() {
    far_jump(FarJump::End, true);
}

#[test]
fn far_jumps_show_every_picture_in_the_first_frame() {
    for jump in [FarJump::Up, FarJump::Home, FarJump::End] {
        far_jump(jump, false);
    }
}

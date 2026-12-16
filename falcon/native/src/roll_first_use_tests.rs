//! LAG4 (1 December 2026): THE LIBRARY'S FIRST PICTURE MAKES NO RENDERER, AND NOTHING OF ITS PAGE ARRAY EXISTS BEFORE
//! IT (`first_use.rs`; `Picture::new`, `Picture::unshown`, `Picture::draw_rims`). The real view and picture on an
//! offscreen device, generated tiles only. The row installs its own place for what is made ahead
//! (`first_use::install`), as `main` does for the window's thread; without one (every other row) nothing is kept.
use super::*;

/// What the person does: starts Falcon (the work done ahead runs), uses "Show all in photo view" (the Library's list is
/// made out of sight), enters the Library, leaves it and enters it again.
///
/// FALSIFIERS (seen red, 1 December 2026):
/// - `Picture::draw_rims` makes its renderer with `RollRenderer::new(device)` again: "the first picture took the
///   renderer made ahead" fails (it compiled its own, the one made ahead still waits);
/// - `first_use::keep_roll` keeps nothing: "the session's renderer waits for the next visit" fails;
/// - the work done ahead also makes a page array (`PageStore::new` in `Ahead::prepare`): "no block of thumbnail memory
///   exists on the device before the Library is asked for" fails.
#[test]
fn the_librarys_renderer_is_made_ahead_and_shared_by_sessions_and_no_page_array_exists_before_its_first_picture() {
    let Some(gpu) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let app = boot(1600.0, 1000.0);
    let tree = Tree::new(vec!["a".into()], 300, None);
    let (readers, up) = (Readers::new(0), uploader(&gpu.0));
    let installed = crate::first_use::install();
    let ahead = installed.ahead();
    assert!(!ahead.has_roll(), "nothing is prepared before the work done ahead has run");
    // The worker's work, on this thread: no window here, so no drawing pipelines, and no glass, so no list fade.
    let said = ahead.prepare(crate::first_use::Work { pipelines: None, device: gpu.0.clone(), fade: None }, |_| ());
    assert!(said.contains("0 drawing pipelines") && said.contains("the list fade not needed"), "{said}");
    assert!(ahead.has_roll(), "the Library's renderer is made ahead");

    // "Show all in photo view": the list is made with the Library not shown.
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    view.unshown(true);
    let end = Instant::now() + Duration::from_secs(60);
    while view.list().is_none_or(|l| l.order.photos.len() != 300) {
        view.frame(&app, Some(Path::new("R")));
        assert!(Instant::now() < end, "the out-of-sight list never came");
        std::thread::yield_now();
    }
    let parts = view.session.as_ref().and_then(|s| s.picture.as_ref()).expect("the out-of-sight picture").first_use_parts();
    assert_eq!(parts, (0, false), "nothing is drawn out of sight: no page array and no renderer before the Library is asked for");
    assert!(ahead.has_roll(), "and the renderer made ahead still waits");
    // The same said of the whole device (whoever would make it): its memory in use, where the backend reports it.
    let in_use = || {
        gpu.0.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        gpu.0.generate_allocator_report().map(|r| r.total_allocated_bytes)
    };
    let before_entry = in_use();
    assert!(before_entry.is_none_or(|bytes| bytes < 16 << 20), "no block of thumbnail memory exists on the device before the Library is asked for ({before_entry:?} bytes in use)");

    // The person enters the Library: its first picture.
    view.unshown(false);
    library(&app, true);
    draw_until(&app, &mut view, &gpu, "the Library's first picture with its tiles", |v| {
        v.session.as_ref().and_then(|s| s.picture.as_ref()).is_some_and(|p| p.first_use_parts().0 > 0)
    });
    let parts = view.session.as_ref().unwrap().picture.as_ref().unwrap().first_use_parts();
    assert!(parts.1 && !ahead.has_roll(), "the first picture took the renderer made ahead (it compiled none)");
    if let (Some(before), Some(now)) = (before_entry, in_use()) {
        assert!(now > before + (16 << 20), "the page array came with the Library's first picture ({before} then {now} bytes in use)");
    }
    assert!(parts.0 > 0, "the page array is made by the picture that first needs it, not before");

    // They leave, and enter again.
    view.leave(&app);
    assert!(ahead.has_roll(), "the session's renderer waits for the next visit");
    library(&app, true);
    until(&app, &mut view, 300, true);
    draw_until(&app, &mut view, &gpu, "the second visit's picture", |v| {
        v.session.as_ref().and_then(|s| s.picture.as_ref()).is_some_and(|p| p.first_use_parts().0 > 0)
    });
    assert!(!ahead.has_roll(), "the second visit drew with the first one's renderer (it compiled none)");
    view.leave(&app);
    assert!(ahead.has_roll());
}


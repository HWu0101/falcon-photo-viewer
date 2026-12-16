//! LAG4, the reviews' fixes (2 December 2026): the work done ahead of a first use starts only when the first photo is
//! on screen, and nothing is made twice. Each row installs its own place for what is made ahead (`install`), as `main`
//! does for the window's thread.
use super::*;
use crate::test_rig::boot;
use slint::ComponentHandle;
use std::cell::Cell;
use std::rc::Rc;

fn device() -> Option<wgpu::Device> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    let (device, _queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: falcon_gpu::app_device_limits(&adapter.limits()),
        ..Default::default()
    }))
    .ok()?;
    Some(device)
}

/// What the person does: starts Falcon with a photo. The window's first pictures show the start screen while the
/// target is resolved and the folder read, then the photo view while the photo still decodes; then the photo. Each
/// picture asks whether the work may start (a picture having reached the screen is given here: the vendored renderer's
/// count of presents is the window's, `window_render`).
///
/// FALSIFIER (seen red, 2 December 2026): `first_photo_settled` returns `!open_in_flight` alone (a landed folder counts
/// as settled while its photo decodes): "nothing is made while the first photo is not on screen" fails.
#[test]
fn the_work_done_ahead_starts_only_when_the_first_photo_is_on_screen() {
    let Some(device) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let app = boot(1280.0, 800.0);
    let installed = install();
    let ahead = installed.ahead();
    let in_flight = Rc::new(Cell::new(true));
    let probe = in_flight.clone();
    let ready: Rc<dyn Fn(&crate::MainWindow) -> bool> = Rc::new(move |a: &crate::MainWindow| first_photo_settled(a, probe.get()));
    let weak = app.as_weak();
    let picture = || {
        after_picture(&weak, &device, &ready);
        slint::platform::update_timers_and_animations();
    };
    // The launch target is resolved, then its folder read: the start screen is still drawn.
    app.set_empty_state(true);
    for _ in 0..3 {
        picture();
    }
    assert!(!ahead.started(), "nothing starts while the open is on its way");
    // The folder landed; its first photo still decodes and uploads.
    in_flight.set(false);
    app.set_empty_state(false);
    for _ in 0..3 {
        picture();
    }
    assert!(!ahead.started() && !ahead.has_roll(), "nothing is made while the first photo is not on screen");
    // The photo is shown.
    app.set_photo_ready(true);
    picture();
    assert!(ahead.started(), "the work starts after the first picture with the photo on screen");
    let end = Instant::now() + Duration::from_secs(60);
    while !ahead.done() {
        assert!(Instant::now() < end, "the work ends within 60 s");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(ahead.has_roll(), "and it makes the Library's renderer");
}

/// What the person does: opens Settings (the first panel with a list) and the Library before the work done ahead
/// reaches them; and once while the worker is making the thing.
///
/// FALSIFIER (seen red, 2 December 2026): `make_unless_claimed` ignores the claim (both checks): "not made" and
/// "dropped at once" fail.
#[test]
fn a_first_use_before_the_work_done_ahead_makes_each_thing_once_and_one_fade_is_held() {
    let Some(device) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let installed = install();
    let ahead = installed.ahead();
    let (w, h) = crate::glass_backdrop::FADE_TEXTURE;
    // The person's first uses come first: each makes its own, as before, and claims it.
    let fade = take_fade(&device, w, h);
    let roll = take_roll(&device);
    let said = ahead.prepare(Work { pipelines: None, device: device.clone(), fade: Some((w, h)) }, |_| ());
    assert!(said.contains("the list fade not made (its first use came first)"), "{said}");
    assert!(said.contains("the Library's renderer not made (its first use came first)"), "{said}");
    assert!(ahead.fade_texture().is_none(), "one fade texture is held, the panel's: {said}");
    assert!(!ahead.has_roll(), "no second renderer waits: {said}");
    drop((fade, roll));

    // The first use comes while the worker is making the thing: the worker's copy is dropped at once, never kept.
    let slot = Mutex::new(None);
    let claimed = AtomicBool::new(false);
    let out = make_unless_claimed(&slot, &claimed, &device, || {
        claimed.store(true, Ordering::Relaxed);
        make_fade(&device, w, h)
    });
    assert!(matches!(out, Outcome::Dropped(_)), "dropped at once: {}", out.said());
    assert!(lock(&slot).is_none(), "and not kept");
}

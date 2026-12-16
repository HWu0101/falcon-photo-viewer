//! LAG4 (1 December 2026): THE BIG PANELS' LIST FADE EXISTS BEFORE THE FIRST PANEL OPENS (`first_use.rs`,
//! `Backdrop::set_fades`). The real backdrop on an offscreen device. The row installs its own place for what is made
//! ahead (`first_use::install`), as `main` does for the window's thread.
use super::*;
use crate::glass_trial::{materials_for, TrialValues};

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: falcon_gpu::app_device_limits(&adapter.limits()),
        ..Default::default()
    }))
    .ok()
}

/// What the person does: starts Falcon with glass on (the work done ahead runs), then opens Settings, the first panel
/// with a list.
///
/// FALSIFIERS (seen red, 1 December 2026): `first_use::take_fade` makes a new fade whatever waits: "the panel's fade is
/// the one made ahead" fails; `Ahead::prepare` skips the fade: "made ahead" fails.
#[test]
fn the_list_fade_exists_before_the_first_panel_opens_and_a_panel_opened_sooner_makes_its_own() {
    let Some((device, _queue)) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    const SCALE: f32 = 1.5;
    let m = materials_for(&TrialValues::default(), SCALE, [16.0 / 255.0; 3]);
    let kit = GlassKit::new(&device);
    let rows = glass::twoway_radius(m.menu.twoway_sigma_device());
    let (dc, da) = sizes_for((1280.0 / SCALE, 800.0 / SCALE), SCALE, rows);
    let fade = [(Surface::Settings, [40.0f32, 600.0, 800.0, 56.0])];
    let installed = crate::first_use::install();
    let ahead = installed.ahead();

    // A person faster than the work done ahead: the panel's first picture makes the fade itself, as before.
    let sooner = Backdrop::new(kit.clone(), dc, da, &m).expect("a backdrop");
    assert!(sooner.fade_texture().is_none(), "no fade before a panel with a list");
    let made_in_pictures = crate::first_use::list_fades_made_in_a_picture();
    assert!(sooner.set_fades(&fade, SCALE).is_some(), "the window is handed the fade's image at the first panel with a list");
    assert!(sooner.fade_texture().is_some());
    assert!(crate::first_use::list_fades_made_in_a_picture() > made_in_pictures, "and that making is counted");
    drop(sooner);
    // That first use claimed the fade: work done ahead in this session makes none (`first_use/tests.rs`). The second
    // half is a new session, where the work done ahead comes first.
    drop((ahead, installed));
    let installed = crate::first_use::install();
    let ahead = installed.ahead();

    // The work done ahead has run (the worker's work, on this thread).
    assert!(ahead.fade_texture().is_none());
    let said = ahead.prepare(crate::first_use::Work { pipelines: None, device: device.clone(), fade: Some(FADE_TEXTURE) }, |_| ());
    assert!(!said.contains("not needed"), "{said}");
    let made = ahead.fade_texture().expect("the list fade is made ahead");
    assert_eq!((made.width(), made.height()), FADE_TEXTURE);

    let b = Backdrop::new(kit, dc, da, &m).expect("a backdrop");
    assert!(b.set_fades(&[], SCALE).is_none() && b.fade_texture().is_none(), "nothing is handed to the window before a panel with a list");
    assert!(b.set_fades(&fade, SCALE).is_some(), "the window is handed the fade's image at the first panel with a list, as before");
    assert!(b.fade_texture().as_ref() == Some(&made), "the panel's fade is the one made ahead (its first picture made none)");
    assert!(ahead.fade_texture().is_none(), "and it was taken, not copied");
    assert!(b.set_fades(&fade, SCALE).is_none(), "and handed over once");
}

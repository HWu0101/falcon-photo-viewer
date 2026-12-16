//! THE FOLDERS PANEL: WHAT ITS SLIDE DRAWS (`FALCON_LOOK_LAG11_SLIDE=<folder>`, the lag round, 1 and 2 December
//! 2026). It checks nothing and times nothing: it counts. The panel enters with a fade and an 8 px slide over 200 ms;
//! only the slide's offset is rounded to whole screen pixels with the window's scale (`folders_panel.slint`
//! `fppanel`; this lane sets the scale, `win-sf`, which the stage's window leaves at 1). The real window drawn
//! offscreen on the graphics card at 4K, at 125 % and at 150 %, in both looks, the panel over a photo with the rows the
//! REAL panel held on a generated tree of the owner's shape (`rows-unfolded.txt` and its thumbnails in the folder,
//! written by `folders_panel::tests::smooth::measure_a_fold_on_the_owners_shape`). Every frame of the slide, one each
//! 16 ms of the window's clock, from the press to six frames after the slide stopped (it stops in frame 13, 208 ms
//! after the press), is printed with the renderer's layer counters for it (`layer_stats`: drawn / drawn again at rest
//! / resampled).

use super::*;
use falcon_ui::BigGlass;
use slint::{ModelRc, VecModel};
use std::path::Path;
use std::time::Instant;


/// One frame (its time is not printed), with the renderer's layer counters for it: layers drawn into their texture, the ones of those
/// drawn again only because their host came to rest on another part of a pixel, and the layers drawn back resampled
/// because their host was moving (`i_slint_renderer_femtovg::layer_stats`).
fn frame_and_layers(gpu: &Gpu, r: &Rig, change: impl FnOnce()) -> (f64, (u64, u64, u64)) {
    CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
    slint::platform::update_timers_and_animations();
    stage_look_folders::slot(r);
    i_slint_renderer_femtovg::reset_layer_stats();
    let t0 = Instant::now();
    change();
    r.adapter.renderer.render_to_texture(&r.target).expect("render");
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let s = i_slint_renderer_femtovg::layer_stats();
    (t0.elapsed().as_secs_f64() * 1e3, (s.rendered, s.rephased, s.resampled))
}

pub fn run(gpu: &Gpu, data: &Path) {
    let set = stage_look_folders::rows(data, "unfolded");
    for scale in [1.25f32, 1.5] {
    for glass in [true, false] {
        let r = rig(gpu, scale, (3840, 2160));
        let ui = &r.ui;
        ui.global::<BigGlass>().set_blocks(ModelRc::new(VecModel::from(vec![falcon_ui::GlassRect::default(); 293])));
        ui.set_motion_ui(false);
        // The display's scale as the window's own property, as the app sets it before a frame (`window_render.rs`):
        // the panels that stand on whole screen pixels round their place with it.
        ui.set_win_sf(scale);
        ui.set_glass_on(glass);
        ui.set_glass_big(glass);
        ui.set_glass_under(2);
        ui.set_stage_under_on(false);
        ui.set_film_visible(false);
        ui.set_welcome_open(false);
        ui.set_info_open(false);
        ui.set_folders_panel_rows(ModelRc::new(VecModel::from(set.0.clone())));
        ui.set_folders_panel_content_h(set.1);
        ui.set_folders_panel_open(true);
        ui.global::<BigGlass>().set_fp(glass);
        r.adapter.window.dispatch_event(WindowEvent::PointerExited);
        let _ = stage_look_folders::frames(gpu, &r);
        // The open folder's row in view, as the panel brings it.
        let view_h = ui.get_folders_panel_view_h();
        if let Some(open) = set.0.iter().find(|t| t.line.open) {
            ui.set_folders_panel_scroll(-(open.y - (view_h - open.h) / 2.0).min(set.1 - view_h).max(0.0));
        }
        let _ = stage_look_folders::frames(gpu, &r);
        // The slide: one frame each 16 ms from the press; it stops in frame 13.
        ui.set_motion_ui(true);
        ui.set_folders_panel_open(false);
        let _ = stage_look_folders::frames(gpu, &r);
        let mut frames = vec![frame_and_layers(gpu, &r, || ui.set_folders_panel_open(true))];
        frames.extend((1..20).map(|_| frame_and_layers(gpu, &r, || {})));
        let layers = |v: &[(f64, (u64, u64, u64))]| v.iter().map(|f| format!("{}/{}/{}", f.1 .0, f.1 .1, f.1 .2)).collect::<Vec<_>>().join(" ");
        println!(
            "LAG11-SLIDE {scale}, {}, {} rows in the window, layers (drawn / drawn again at rest / resampled): frames 0 to 12: {}; frame 13: {}; frames 14 to 19: {}",
            if glass { "the new glass" } else { "legacy blur" },
            set.0.len(),
            layers(&frames[..13]),
            layers(&frames[13..14]),
            layers(&frames[14..]),
        );
        r.ui.hide().ok();
    }
    }
}

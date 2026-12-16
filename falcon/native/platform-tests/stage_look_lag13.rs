//! THE REVIEW PANEL, THE TOAST AND THE EXPORT SHEET: WHAT THEIR SLIDE DRAWS (`FALCON_LOOK_LAG13_SLIDE=1`, the lag
//! round, 1 and 2 December 2026). It checks nothing and times nothing: it counts. Each surface enters with a fade and an
//! 8 px slide over 200 ms. The real window drawn offscreen on the graphics card at 4K, at 125 % and at 150 % (the
//! window's `win-sf` set as the app's "before rendering" hook sets it), the Review panel over 300 generated photos,
//! the toast with one line, the export sheet's preset list, in both looks. Every frame of the slide, one each 16 ms of
//! the window's clock, from the change to six frames after the slide stopped (it stops in frame 13, 208 ms after the
//! change), is printed with the renderer's layer counters for it (`layer_stats`: drawn / drawn again at rest /
//! resampled).

use super::*;
use falcon_ui::GlassSlot;
use std::time::Instant;


#[derive(Clone, Copy, PartialEq)]
enum Surface {
    Review,
    Toast,
    Export,
}

impl Surface {
    fn name(self) -> &'static str {
        match self {
            Surface::Review => "the Review panel",
            Surface::Toast => "the toast",
            Surface::Export => "the export sheet",
        }
    }
    fn id(self) -> glass_registry::GlassId {
        match self {
            Surface::Review => glass_registry::GlassId::Review,
            Surface::Toast => glass_registry::GlassId::Toast,
            Surface::Export => glass_registry::GlassId::Export,
        }
    }
    fn set(self, ui: &MainWindow, on: bool) {
        match self {
            Surface::Review => ui.set_sel_open(on),
            Surface::Toast => ui.set_toast_show(on),
            Surface::Export => ui.set_export_open(on),
        }
    }
}

/// The surface's glass slot: its exact rectangle this frame, reading a 4 x 4 part of a canvas that holds nothing.
fn slot(r: &Rig, s: Surface) {
    let g = glass_registry::report(&r.ui, s.id()).rect;
    let slot = if g.w > 0.0 && g.h > 0.0 {
        GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 0, clip_y: 0, clip_w: 4, clip_h: 4, x: g.x, y: g.y, w: g.w, h: g.h, gen: 0 }
    } else {
        GlassSlot::default()
    };
    glass_registry::set_slot(&r.ui, s.id(), slot);
}

/// One frame 16 ms of the window's clock after the last, timed, with the renderer's layer counters for it.
fn frame_and_layers(gpu: &Gpu, r: &Rig, s: Surface, feed: &mut stage_look_review::Feed, change: impl FnOnce()) -> (f64, (u64, u64, u64)) {
    CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
    slint::platform::update_timers_and_animations();
    feed.follow(&r.ui);
    slot(r, s);
    i_slint_renderer_femtovg::reset_layer_stats();
    let t0 = Instant::now();
    change();
    r.adapter.renderer.render_to_texture(&r.target).expect("render");
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let st = i_slint_renderer_femtovg::layer_stats();
    (t0.elapsed().as_secs_f64() * 1e3, (st.rendered, st.rephased, st.resampled))
}

/// Five frames a minute apart (every animation ends).
fn settle(gpu: &Gpu, r: &Rig, s: Surface, feed: &mut stage_look_review::Feed) {
    for _ in 0..5 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        feed.follow(&r.ui);
        slot(r, s);
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    }
}

pub fn run(gpu: &Gpu) {
    for scale in [1.25f32, 1.5] {
    for s in [Surface::Review, Surface::Toast, Surface::Export] {
        for glass in [true, false] {
            let r = rig(gpu, scale, (3840, 2160));
            let ui = &r.ui;
            ui.set_win_sf(scale);
            let canvas = picture(64, 64, 9);
            ui.set_glass_canvas(canvas.clone());
            glass_registry::set_canvas(ui, canvas);
            ui.set_motion_ui(false);
            ui.set_glass_on(glass);
            ui.set_glass_big(glass);
            ui.set_glass_under(1);
            ui.set_stage_under_on(false);
            ui.set_film_visible(true);
            ui.set_welcome_open(false);
            ui.set_info_open(false);
            ui.set_count_all(300);
            ui.set_cur_idx(3);
            ui.set_toast_text("Copied 12 photos to the folder".into());
            ui.set_toast_kind(1);
            let mut feed = stage_look_review::Feed::new(ui, (0..300).map(|i| stage_look_review::item(i, 3)).collect());
            r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(1300.0, 900.0) });
            // Open once with motion off, so every element and picture of the surface exists, then closed.
            s.set(ui, true);
            settle(gpu, &r, s, &mut feed);
            ui.set_motion_ui(true);
            let look = if glass { "the new glass" } else { "legacy blur" };
            let layers = |v: &[(f64, (u64, u64, u64))]| v.iter().map(|f| format!("{}/{}/{}", f.1 .0, f.1 .1, f.1 .2)).collect::<Vec<_>>().join(" ");
            s.set(ui, false);
            settle(gpu, &r, s, &mut feed);
            let mut frames = vec![frame_and_layers(gpu, &r, s, &mut feed, || s.set(ui, true))];
            frames.extend((1..20).map(|_| frame_and_layers(gpu, &r, s, &mut feed, || {})));
            println!(
                "LAG13-SLIDE {scale}, {}, {look}, layers (drawn / drawn again at rest / resampled): frames 0 to 12: {}; frame 13: {}; frames 14 to 19: {}",
                s.name(),
                layers(&frames[..13]),
                layers(&frames[13..14]),
                layers(&frames[14..]),
            );
            r.ui.hide().ok();
        }
    }
    }
}

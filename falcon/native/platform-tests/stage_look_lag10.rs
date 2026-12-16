//! SETTINGS, THE EVENTS CENTRE AND THE INFO PANEL: WHAT EACH OPEN AND EACH SETTLE COSTS A PICTURE
//! (`FALCON_LOOK_LAG10_COST=1`; lag round, builder lag10, 1 December 2026; the owner's report, section 4: "Settings is
//! built from nothing on every open; the info panel rebuilds its rows at every photo"). It checks nothing. The real
//! window drawn offscreen on the graphics card at the owner's size (4K at 150 %), in both looks, a photo shown. Each
//! figure is one picture from the change to the graphics card's end of it (the device polled to idle):
//!
//! - a picture in which nothing changed (the floor);
//! - the first picture of each of three opens of Settings, and of its close;
//! - the first picture of the events centre opened over 1, 20 and 200 rows; then one event arriving while it is open,
//!   written as the whole list replaced and as the one row added (the list's two ways);
//! - the info panel's Full view on the next photo with the same 26 kinds of detail, written as the whole list replaced
//!   and as the values written in place.
//!
//! The rig's figures (elements made, interface work) are `../src/panels_kept_tests.rs`, `measure_the_three_panels`.

use super::*;
use falcon_ui::{BigGlass, ExifRow, FloatExifPanel, GlassSlot, NotifRow};
use glass_registry::GlassId;
use slint::{Model, ModelRc, VecModel};
use std::rc::Rc;
use std::time::Instant;

const SCALE: f32 = 1.5;

/// The glass slot of a panel set to the rectangle the panel reports, as the app's planner does each frame.
fn slots(r: &Rig) {
    for id in [GlassId::Settings, GlassId::Events, GlassId::Info] {
        let g = glass_registry::report(&r.ui, id).rect;
        let s = if g.w > 0.0 && g.h > 0.0 {
            GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, clip_x: 0, clip_y: 0, clip_w: 4, clip_h: 4, x: g.x, y: g.y, w: g.w, h: g.h, gen: 0 }
        } else {
            GlassSlot::default()
        };
        glass_registry::set_slot(&r.ui, id, s);
    }
}

fn frame_ms(gpu: &Gpu, r: &Rig, change: impl FnOnce()) -> f64 {
    CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
    slint::platform::update_timers_and_animations();
    slots(r);
    let t0 = Instant::now();
    change();
    r.adapter.renderer.render_to_texture(&r.target).expect("render");
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    t0.elapsed().as_secs_f64() * 1e3
}

/// Frames until every animation has ended.
fn settle(gpu: &Gpu, r: &Rig) {
    for _ in 0..4 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        let _ = frame_ms(gpu, r, || {});
    }
}

fn notif_rows(n: usize) -> Vec<NotifRow> {
    (0..n)
        .map(|i| NotifRow {
            text: format!("Copied {} photos to the folder you chose", i + 1).into(),
            kind: (i % 4) as i32,
            when: "2m ago".into(),
            seq: -1,
            jump_to: -1,
            fold_id: -1,
            ..Default::default()
        })
        .collect()
}

fn exif_rows(seed: usize) -> Vec<ExifRow> {
    const KEYS: [&str; 26] = [
        "Camera", "Lens", "Date", "Shutter", "Aperture", "ISO", "Focal length", "Exposure bias", "White balance",
        "Color temp", "Flash", "Metering", "Exposure program", "Exposure mode", "Dimensions", "Orientation", "Color space",
        "Artist", "Copyright", "Software", "Focus mode", "Drive mode", "Image quality", "Serial number", "Lens serial",
        "Files",
    ];
    KEYS.iter().enumerate().map(|(i, k)| ExifRow { k: (*k).into(), v: format!("{} {}", seed * 7 + i, k).into() }).collect()
}

fn list(v: &[f64]) -> String {
    v.iter().map(|t| format!("{t:.2}")).collect::<Vec<_>>().join(" ")
}

pub fn run(gpu: &Gpu) {
    for glass in [true, false] {
        let look = if glass { "the new glass" } else { "legacy blur" };
        let r = rig(gpu, SCALE, (3840, 2160));
        let ui = &r.ui;
        ui.global::<BigGlass>().set_blocks(ModelRc::new(VecModel::from(vec![falcon_ui::GlassRect::default(); 293])));
        ui.set_motion_ui(false);
        ui.set_glass_on(glass);
        ui.set_glass_big(glass);
        ui.set_glass_under(2);
        ui.set_stage_under_on(false);
        ui.set_welcome_open(false);
        ui.set_info_open(false);
        r.adapter.window.dispatch_event(WindowEvent::PointerExited);
        settle(gpu, &r);
        let mut still: Vec<f64> = (0..10).map(|_| frame_ms(gpu, &r, || {})).collect();
        still.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("LAG10-COST {look}: a picture with nothing changed {:.2} ms (median of 10, the worst {:.2})", still[5], still[9]);

        // Settings: three opens.
        for n in 1..=3 {
            let programs = i_slint_renderer_femtovg::femtovg::renderer::WGPURenderer::pipelines_compiled();
            let open = frame_ms(gpu, &r, || ui.set_settings_open(true));
            let programs = i_slint_renderer_femtovg::femtovg::renderer::WGPURenderer::pipelines_compiled() - programs;
            println!("LAG10-COST {look}: Settings open {n}: {programs} graphics programs made in its first picture");
            let next: Vec<f64> = (0..3).map(|_| frame_ms(gpu, &r, || {})).collect();
            settle(gpu, &r);
            let close = frame_ms(gpu, &r, || ui.set_settings_open(false));
            let after: Vec<f64> = (0..3).map(|_| frame_ms(gpu, &r, || {})).collect();
            settle(gpu, &r);
            println!(
                "LAG10-COST {look}: Settings open {n}: the first picture {open:.2} ms, the next three {}; its close {close:.2} ms, the next three {}",
                list(&next),
                list(&after)
            );
        }
        let mut closed: Vec<f64> = (0..10).map(|_| frame_ms(gpu, &r, || {})).collect();
        closed.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("LAG10-COST {look}: after Settings was opened and closed, a picture with nothing changed {:.2} ms (median of 10)", closed[5]);

        // The events centre.
        let model = Rc::new(VecModel::<NotifRow>::default());
        ui.set_notif_model(ModelRc::from(model.clone()));
        for n in [1usize, 20, 200] {
            model.set_vec(notif_rows(n));
            settle(gpu, &r);
            let open = frame_ms(gpu, &r, || ui.set_notif_open(true));
            settle(gpu, &r);
            let mut arrive_reset = Vec::new();
            let mut arrive_one = Vec::new();
            for _ in 0..3 {
                let mut rows = notif_rows(n);
                rows.insert(0, NotifRow { text: "Moved 3 photos to ./Rejected".into(), kind: 1, when: "just now".into(), seq: -1, jump_to: -1, fold_id: -1, ..Default::default() });
                arrive_reset.push(frame_ms(gpu, &r, || model.set_vec(rows.clone())));
                settle(gpu, &r);
                model.set_vec(notif_rows(n));
                settle(gpu, &r);
                arrive_one.push(frame_ms(gpu, &r, || model.insert(0, rows[0].clone())));
                settle(gpu, &r);
                model.remove(0);
                settle(gpu, &r);
            }
            let close = frame_ms(gpu, &r, || ui.set_notif_open(false));
            settle(gpu, &r);
            println!(
                "LAG10-COST {look}: events centre over {n} rows: the first picture of its open {open:.2} ms; one event arriving, the whole list replaced: {}; the one row added: {}; its close {close:.2} ms",
                list(&arrive_reset),
                list(&arrive_one)
            );
        }

        // The info panel's Full view.
        let exif = Rc::new(VecModel::<ExifRow>::from(exif_rows(0)));
        ui.set_exif_rows(ModelRc::from(exif.clone()));
        ui.set_info_min(false);
        ui.set_info_view(2);
        ui.set_info_open(true);
        settle(gpu, &r);
        let (mut reset, mut in_place) = (Vec::new(), Vec::new());
        for step in 1..=4 {
            reset.push(frame_ms(gpu, &r, || exif.set_vec(exif_rows(step))));
            settle(gpu, &r);
            let rows = exif_rows(step + 10);
            in_place.push(frame_ms(gpu, &r, || {
                for (i, row) in rows.into_iter().enumerate() {
                    exif.set_row_data(i, row);
                }
            }));
            settle(gpu, &r);
        }
        let mut info_still: Vec<f64> = (0..10).map(|_| frame_ms(gpu, &r, || {})).collect();
        info_still.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "LAG10-COST {look}: info panel Full view, the next photo's 26 rows: the whole list replaced {}; the values written in place {}; nothing changed {:.2} ms (median of 10); {} rows",
            list(&reset),
            list(&in_place),
            info_still[5],
            exif.row_count()
        );

        // One floating EXIF panel following the photo: the next photo as today (the panel list replaced, the panel made
        // again with a new list of rows), and as the panel kept with its rows written in place.
        ui.set_info_open(false);
        let inner = Rc::new(VecModel::<ExifRow>::from(exif_rows(0)));
        let panel = |name: &str, rows: ModelRc<ExifRow>| FloatExifPanel { name: name.into(), pinned: false, x: 900.0, y: 300.0, rows };
        let floats = Rc::new(VecModel::<FloatExifPanel>::from(vec![panel("photo 0", ModelRc::from(inner.clone()))]));
        ui.set_float_exif(ModelRc::from(floats.clone()));
        settle(gpu, &r);
        let (mut remade, mut kept) = (Vec::new(), Vec::new());
        for step in 1..=4 {
            let fresh = ModelRc::new(VecModel::from(exif_rows(step)));
            remade.push(frame_ms(gpu, &r, || floats.set_vec(vec![panel(&format!("photo {step}"), fresh)])));
            settle(gpu, &r);
            floats.set_vec(vec![panel("photo 0", ModelRc::from(inner.clone()))]);
            settle(gpu, &r);
            let rows = exif_rows(step + 10);
            kept.push(frame_ms(gpu, &r, || {
                for (i, row) in rows.into_iter().enumerate() {
                    inner.set_row_data(i, row);
                }
                floats.set_row_data(0, panel(&format!("photo {}", step + 10), ModelRc::from(inner.clone())));
            }));
            settle(gpu, &r);
        }
        println!(
            "LAG10-COST {look}: a floating EXIF panel on the next photo: the panel made again {}; kept, its rows written in place {}",
            list(&remade),
            list(&kept)
        );
        r.ui.hide().ok();
    }
}

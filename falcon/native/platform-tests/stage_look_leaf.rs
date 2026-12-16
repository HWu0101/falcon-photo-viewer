//! LIBFIX (5 December 2026; the owner's answer 7B: the Eco leaf stays on its own when the cache bar hides): pictures
//! only (`FALCON_LOOK_LEAF=<folder>`), for the owner's one picture; it checks nothing. Generated samples only.
//! The real main window in the photo view at the owner's 150 %, 1600 x 900, Eco in effect, Windows' title bar: the
//! cache bar shown with the leaf beside it, then the bar hidden with the leaf alone (`cache-meter-show` off), in the new
//! glass (its soft edge on, by the app's own wiring) and in legacy blur. Each is the title bar's left part, from the
//! window's left edge to 40 real pixels past the meter's cell, its whole height, as raw RGBA
//! (`leaf-<look>-<bar|alone>.rgba`; `.size`: the crop's width and height, then the meter's cell x, y, width, height in
//! it, in real pixels).

use super::stage_look_edge::EdgeRun;
use super::*;
use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

fn crop(px: &[u8], fw: u32, r: (u32, u32, u32, u32)) -> Vec<u8> {
    let mut out = Vec::with_capacity((r.2 * r.3 * 4) as usize);
    for y in r.1..r.1 + r.3 {
        let i = ((y * fw + r.0) * 4) as usize;
        out.extend_from_slice(&px[i..i + (r.2 * 4) as usize]);
    }
    out
}

fn frame(gpu: &Gpu, r: &Rig, st: &State, edge: Option<&EdgeRun>) -> Vec<u8> {
    match edge {
        Some(e) => {
            let _ = r.draw_with(gpu, st, Some((e, true)));
            super::stage_look_c2::settle(gpu, r, e)
        }
        None => r.draw(gpu, st),
    }
}

pub fn run(gpu: &Gpu, edge: &EdgeRun, folder: &Path) {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    let scale = 1.5f32;
    let phys = ((1600.0 * scale) as u32, (900.0 * scale) as u32);
    for glass in [true, false] {
        let look = if glass { "new-glass" } else { "legacy-blur" };
        let r = rig(gpu, scale, phys);
        if glass {
            edge.attach(&r.ui);
        }
        r.ui.set_motion_ui(false);
        r.ui.set_native_window_controls(false);
        r.ui.set_efficiency_leaf(true);
        r.ui.set_cache_len_before(0.35);
        r.ui.set_cache_len_after(0.65);
        r.ui.set_cache_frac_before(1.0);
        r.ui.set_cache_frac_after(0.55);
        r.ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(800.0, 450.0) });
        let st = State { name: "leaf-bar", ..BASE };
        let mut cell = None;
        for (state, shown) in [("bar", true), ("alone", false)] {
            r.ui.set_cache_meter_show(shown);
            let px = frame(gpu, &r, &st, glass.then_some(edge));
            let m = E::find_by_element_type_name(&r.ui, "CacheMeter").next().expect("the meter's cell is mounted");
            let (p, z) = (m.absolute_position(), m.size());
            let here = (p.x * scale, p.y * scale, z.width * scale, z.height * scale);
            let c = *cell.get_or_insert(here);
            let bar = r.ui.get_titlebar_h() * scale;
            let rect = (0u32, 0u32, (c.0 + c.2 + 40.0 * scale).ceil() as u32, bar.ceil() as u32);
            let name = format!("leaf-{look}-{state}");
            std::fs::write(folder.join(format!("{name}.rgba")), crop(&px, phys.0, rect)).expect("a picture");
            let size = format!("{} {} {} {} {} {}", rect.2, rect.3, here.0, here.1, here.2, here.3);
            std::fs::write(folder.join(format!("{name}.size")), &size).expect("its size");
            println!("LEAF {name}: {size}");
        }
        r.ui.hide().ok();
        i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
        i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
    }
}

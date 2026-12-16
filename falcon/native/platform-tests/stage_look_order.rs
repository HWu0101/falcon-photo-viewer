//! B3 (18 November 2026): the photo counter's order icon and the Sort menu's order rows, pictures only
//! (`FALCON_LOOK_ORDER=<folder>`). The REAL main window drawn offscreen by the patched renderer in the photo view of a
//! Library list, the counter's order 0, 1 and 2: the title bar alone, then the Sort menu open
//! under the counter: the new glass at 100 % and 150 %, legacy blur at 100 %.
//! Each frame is written to the folder as raw RGBA (`<name>.rgba`, with `<name>.size`: the device width and height,
//! then the counter chip's box and the open menu's box (0 0 0 0 when none), in device pixels: x, y, w, h). It checks
//! nothing; the frames with the order 0 are compared byte for byte with the same lane's frames of the build before the
//! change. Generated pictures only.

use super::stage_look_edge::EdgeRun;
use super::*;
use falcon_ui::LibraryCounter;
use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

fn device_box(e: Option<E>, scale: f32) -> [f32; 4] {
    e.map_or([0.0; 4], |e| {
        let (p, s) = (e.absolute_position(), e.size());
        [(p.x * scale).round(), (p.y * scale).round(), (s.width * scale).round(), (s.height * scale).round()]
    })
}

fn sheet(gpu: &Gpu, look: &str, scale: f32, glass: bool, folder: &Path) {
    let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
    let r = rig(gpu, scale, phys);
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
    if glass {
        edge.attach(&r.ui);
    }
    r.ui.set_library_view(false);
    r.ui.set_library_list(true);
    let state = State { name: "order", ..BASE };
    let frame = |name: &str, menu: Option<&str>| {
        let pixels = if glass {
            let _ = r.draw_with(gpu, &state, Some((&edge, true)));
            super::stage_look_c2::settle(gpu, &r, &edge)
        } else {
            r.draw(gpu, &state)
        };
        let chip = device_box(E::find_by_element_type_name(&r.ui, "HudChip").next(), scale);
        // `menu` is an element's id, or a part of a named instance (`"<instance id> / <part id>"`: the Sort menu's panel
        // inside its `MenuPanel`).
        let menu = device_box(
            menu.and_then(|id| match id.split_once(" / ") {
                Some((instance, part)) => {
                    E::find_by_element_id(&r.ui, instance).next().and_then(|m| m.query_descendants().match_id(part).find_first())
                }
                None => E::find_by_element_id(&r.ui, id).next(),
            }),
            scale,
        );
        let name = format!("{name}-{look}");
        std::fs::write(folder.join(format!("{name}.rgba")), &pixels).expect("a frame");
        let mut size = format!("{} {}", phys.0, phys.1);
        for v in chip.iter().chain(menu.iter()) {
            size += &format!(" {v}");
        }
        std::fs::write(folder.join(format!("{name}.size")), size).expect("its size");
        println!("ORDER {name}: glass-on {}, order-in-use {}", r.ui.get_glass_on(), r.ui.get_order_in_use());
    };
    for order in [0, 1, 2] {
        r.ui.set_list_counter(LibraryCounter {
            order,
            text: "123/4567".into(),
            widest_a: "0000/4567".into(),
            widest_b: "8888/4567".into(),
        });
        r.ui.set_sort_open(false);
        frame(&format!("titlebar-o{order}"), None);
        // The menu hangs under the chip as the chip's click hangs it (`action("sort", chip x, bar height)`).
        let x = E::find_by_element_type_name(&r.ui, "HudChip").next().expect("the counter").absolute_position().x;
        r.ui.invoke_toolbar_action("sort".into(), x, 44.0);
        frame(&format!("menu-o{order}"), Some("MainWindow::sortmenu / MenuPanel::panel"));
    }
    r.ui.set_sort_open(false);
    // 2 December 2026 (drift item 9): the Sort menu in the Library's Folder view over several folders, the order rows
    // first.
    // The counter's place in the photo view (the menu hangs under it there and in the Library alike).
    let x = E::find_by_element_type_name(&r.ui, "HudChip").next().expect("the counter").absolute_position().x;
    r.ui.set_library_view(true);
    r.ui.set_roll_counter(LibraryCounter { order: 1, text: "123/4567".into(), widest_a: "0000/4567".into(), widest_b: "8888/4567".into() });
    r.ui.set_sort_open(false);
    r.ui.invoke_toolbar_action("sort".into(), x, 44.0);
    frame("library-menu-o1", Some("MainWindow::sortmenu / MenuPanel::panel"));
    r.ui.set_sort_open(false);
    r.ui.set_library_view(false);
    r.ui.hide().ok();
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
}

pub fn run(gpu: &Gpu, folder: &Path) {
    std::fs::create_dir_all(folder).expect("the pictures' folder");
    for (look, scale, glass) in
        [("new-glass-100", 1.0f32, true), ("new-glass-150", 1.5, true), ("legacy-blur-100", 1.0, false)]
    {
        sheet(gpu, look, scale, glass, folder);
    }
}

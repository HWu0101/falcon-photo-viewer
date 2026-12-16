//! Fix round, job 3 (24 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-FX-3-settings-reopens-where-it-was-left.md`):
//! SETTINGS REOPENS WHERE IT WAS LEFT, IN ITS FIRST DRAWN FRAME (`FALCON_LOOK_SETMEMORY=<folder>`). The owner (24
//! November 2026): "I found it annoying to need to scroll down every time when I opened settings to find the dev
//! section, so a location and expand state memory could be helpful [...] so that I can resume at the last location in
//! settings after I left it [...] and such memory clears when falcon is closed".
//!
//! The REAL main window drawn offscreen by the patched renderer at 150 %, 1200 x 900 app px, legacy blur, motion off
//! (the panel's own fade lands at once, so a frame shows only where its column stands), generated pictures only.
//! Settings is opened, its Advanced fold opened, its column scrolled by the wheel until that fold's header stands near
//! the top, and the pointer moved away; the settled frame is the place it was LEFT at (`setmem-left.rgba`). Settings is
//! closed (frames drawn), then opened again, and ONE frame is drawn after what the event loop runs before a redraw
//! (`setmem-first.rgba`). Checked, byte for byte, from the first row under the title bar down (the title bar is not
//! Settings: in the first frame of ANY open of Settings, the base's too, a square at its left end, device px 6 to 59 at
//! 150 %, is still in its own transition; measured, 24 November 2026):
//!
//! 1. THE METHOD HOLDS: a fresh window's first frame of Settings is its settled frame (`setmem-top.rgba`), so a first
//!    frame that equals a settled one shows a column that did not move after it was drawn.
//! 2. THE REOPENED WINDOW'S FIRST FRAME IS THE FRAME IT WAS LEFT AT: the same card at the same place, the fold open, no
//!    frame at the top and no glide from it; and it settles to that frame.
//! 3. A NEW WINDOW (a fresh start of Falcon) draws Settings at the top with its folds closed: its first frame is the
//!    first window's frame at the top.
//! 4. A LINK'S LANDING IS A PLACE LEFT TOO (the main session for the owner, 24 November 2026, `ANSWER-FX3.md`: "Where
//!    Settings was left is whatever was on screen when it closed, including a link's landing at the Mode card"): the
//!    guide's Custom link opens Settings at the Mode card (`setmem-guide.rgba`); closed with no scroll and opened again
//!    with no card asked for, the first frame is that frame.
//!
//! The rig rows (the place kept as a card and an offset in it, the clamp, a link that asks for a card, nothing saved)
//! are `../src/settings_memory_tests.rs`.
//!
//! FALSIFIER (run red, on the job's base, where every open starts at the top): "the reopened window's first frame is
//! not the frame it was left at".

use i_slint_backend_testing::ElementHandle as E;
use std::path::Path;

use super::*;

const SCALE: f32 = 1.5;
const PHYS: (u32, u32) = (1800, 1350);

/// A window with a folder of photos, legacy blur, motion off, nothing open, before its first frame.
fn window(gpu: &Gpu) -> Rig {
    let r = rig(gpu, SCALE, PHYS);
    let ui = &r.ui;
    ui.set_motion_ui(false);
    ui.set_stage_under_on(false);
    ui.set_glass_on(false);
    ui.set_welcome_open(false);
    ui.set_info_open(false);
    ui.set_img_aspect(1.5);
    ui.set_zoom(1.0);
    ui.set_native_toolbar_inset(38.0);
    r
}

fn render(gpu: &Gpu, r: &Rig) -> Vec<u8> {
    r.adapter.renderer.render_to_texture(&r.target).expect("render");
    read_rgba(gpu, &r.target)
}

/// What the event loop runs before a redraw, one frame of the production timer (16 ms) on.
fn tick() {
    CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
    slint::platform::update_timers_and_animations();
}

/// Frames a minute apart until every animation has ended; the last one.
fn settle(gpu: &Gpu, r: &Rig) -> Vec<u8> {
    let mut px = Vec::new();
    for _ in 0..3 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        px = render(gpu, r);
    }
    px
}

/// The pointer away from Settings and its section list (no row is hovered, no list opens).
fn away(r: &Rig) {
    r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(1150.0, 860.0) });
}

/// Settings opened, one frame drawn after what runs before a redraw: the first frame.
fn open_first(gpu: &Gpu, r: &Rig) -> Vec<u8> {
    r.ui.set_settings_open(true);
    tick();
    render(gpu, r)
}

/// An element's window rectangle (logical px), when it is mounted and not clipped away.
fn at(r: &Rig, id: &str) -> Option<(f32, f32, f32, f32)> {
    let e = E::find_by_element_id(&r.ui, id).next()?;
    let (p, s) = (e.absolute_position(), e.size());
    Some((p.x, p.y, s.width, s.height))
}

/// The first device row under the title bar: the frames are compared from there down.
fn under_bar(r: &Rig) -> u32 {
    (r.ui.get_content_top() * SCALE).ceil() as u32
}

/// The two frames are the same from row `y0` down.
fn same(a: &[u8], b: &[u8], y0: u32) -> bool {
    let at = (y0 * PHYS.0 * 4) as usize;
    a[at..] == b[at..]
}

/// How many pixels differ from row `y0` down, and the device rectangle (x0, y0, x1, y1) that holds them.
fn differing(a: &[u8], b: &[u8], y0: u32) -> String {
    let (mut n, mut r) = (0usize, (u32::MAX, u32::MAX, 0u32, 0u32));
    for (i, (x, y)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate().skip((y0 * PHYS.0) as usize) {
        if x != y {
            let (px, py) = (i as u32 % PHYS.0, i as u32 / PHYS.0);
            n += 1;
            r = (r.0.min(px), r.1.min(py), r.2.max(px), r.3.max(py));
        }
    }
    if n == 0 { "0".into() } else { format!("{n} in {r:?}") }
}

pub fn run(gpu: &Gpu, out: &Path) -> Vec<String> {
    std::fs::create_dir_all(out).expect("the folder");
    let mut failures = Vec::new();
    let mut check = |ok: bool, what: String| {
        if !ok {
            failures.push(what);
        }
    };

    // ── 1. A fresh window: Settings' first frame is its settled frame, at the top.
    let r = window(gpu);
    away(&r);
    let _ = settle(gpu, &r);
    let top_first = open_first(gpu, &r);
    let top = settle(gpu, &r);
    std::fs::write(out.join("setmem-top.rgba"), &top).expect("write");
    std::fs::write(out.join("setmem-top-first.rgba"), &top_first).expect("write");
    let y0 = under_bar(&r);
    check(same(&top_first, &top, y0), format!("a fresh window's first frame of Settings is not its settled frame ({} pixels differ)", differing(&top_first, &top, y0)));

    // ── The person opens the Advanced fold and wheels down until its header stands near the top; the pointer leaves.
    r.ui.set_dev_advanced_open(true);
    let _ = settle(gpu, &r);
    let flick = at(&r, "MainWindow::setflick").expect("Settings' scroll area");
    let (fx, fy) = (flick.0 + flick.2 / 2.0, flick.1 + flick.3 / 2.0);
    for _ in 0..12 {
        match at(&r, "MainWindow::devadvancedhead") {
            Some(h) if h.1 >= flick.1 && h.1 < flick.1 + 120.0 => break,
            h => {
                let dy = h.map_or(-600.0, |h| -(h.1 - flick.1 - 60.0)).clamp(-600.0, 600.0);
                r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(fx, fy) });
                r.adapter.window.dispatch_event(WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(fx, fy), delta_x: 0.0, delta_y: dy });
                let _ = settle(gpu, &r);
            }
        }
    }
    let head = at(&r, "MainWindow::devadvancedhead");
    check(head.is_some_and(|h| h.1 >= flick.1 && h.1 < flick.1 + 120.0), format!("premise: the Advanced fold's header near the top of Settings ({head:?}, the scroll area {flick:?})"));
    away(&r);
    let left = settle(gpu, &r);
    std::fs::write(out.join("setmem-left.rgba"), &left).expect("write");
    check(!same(&left, &top, y0), "premise: the place left is not the top".into());

    // ── 2. Closed, then opened again: the first frame is the frame it was left at, and it stays.
    r.ui.set_settings_open(false);
    let _ = settle(gpu, &r);
    let first = open_first(gpu, &r);
    std::fs::write(out.join("setmem-first.rgba"), &first).expect("write");
    check(same(&first, &left, y0), format!("the reopened window's first frame is not the frame it was left at ({} pixels differ; from the top's: {})", differing(&first, &left, y0), differing(&first, &top, y0)));
    let again = settle(gpu, &r);
    check(same(&again, &left, y0), format!("the reopened window does not settle at the frame it was left at ({} pixels differ)", differing(&again, &left, y0)));
    drop(r);

    // ── 3. A new window (a fresh start of Falcon): at the top, the folds closed, from its first frame.
    let n = window(gpu);
    away(&n);
    let _ = settle(gpu, &n);
    let fresh = open_first(gpu, &n);
    check(same(&fresh, &top, y0), format!("a new window's first frame of Settings is not the top with the folds closed ({} pixels differ)", differing(&fresh, &top, y0)));

    // ── 4. The guide's Custom link lands at the Mode card; closed with no scroll, the next open (the toolbar's button)
    //       draws the Mode card at the same place in its first frame.
    n.ui.set_settings_open(false);
    n.ui.set_mode(3);
    n.ui.set_welcome_open(true);
    let _ = settle(gpu, &n);
    let link = at(&n, "MainWindow::wccustomlink").expect("the guide's Custom link");
    let p = slint::LogicalPosition::new(link.0 + 20.0, link.1 + link.3 / 2.0);
    let left_button = slint::platform::PointerEventButton::Left;
    n.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: p });
    n.adapter.window.dispatch_event(WindowEvent::PointerPressed { position: p, button: left_button });
    n.adapter.window.dispatch_event(WindowEvent::PointerReleased { position: p, button: left_button });
    away(&n);
    let guide = settle(gpu, &n);
    let (flick, mode) = (at(&n, "MainWindow::setflick"), at(&n, "MainWindow::modecard"));
    check(
        n.ui.get_settings_open() && flick.zip(mode).is_some_and(|(f, m)| (m.1 - f.1).abs() <= 1.0),
        format!("premise: the link opened Settings at the Mode card ({mode:?} in {flick:?})"),
    );
    std::fs::write(out.join("setmem-guide.rgba"), &guide).expect("write");
    n.ui.set_settings_open(false);
    let _ = settle(gpu, &n);
    let first = open_first(gpu, &n);
    check(same(&first, &guide, y0), format!("closed on the link's landing, the next open's first frame is not the Mode card where it was ({} pixels differ)", differing(&first, &guide, y0)));
    failures
}

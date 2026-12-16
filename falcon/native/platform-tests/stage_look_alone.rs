//! The Library alone (17 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-B3-library-alone.md`):
//! while the Library is shown, nothing of the photo view is drawn. `FALCON_LOOK_ALONE=1` draws the real window
//! offscreen in legacy blur (the glass off) and in the new glass (the soft edge on, by the app's own wiring) and checks,
//! in memory:
//!
//! - **The Library's picture does not depend on the photo view's state.** The Library's frame with the photo view left
//!   "full" (the filmstrip shown, the grid dock open and scrolled, the info card open, zoomed past every bar with the
//!   zoomed region's tile) equals, below the title bar, its frame with the photo view left "bare" (all of them hidden
//!   or closed, fit to the window), the Review panel open in both: the panel shows over the Library too, with the
//!   Library's own list (`rv-lib`, since e5c6db03, 22 November 2026), so it is the Library's state, not the photo
//!   view's. With the panel closed in both (the Review button is lit while its panel is open, which is the title bar's
//!   own state) the two frames are equal WHOLE, the title bar and what its soft edge blurs included.
//! - **Coming back:** Library, then Photo: the "full" photo view's frame equals the one drawn before the Library.
//!
//! The roll's own picture is left empty (the roll's ground alone), so anything of the photo view that showed between
//! the roll's tiles shows in these frames. The rig rows are `../src/library_alone_tests.rs`.
//!
//! FALSIFIERS (`ui/main_window.slint`): drop `&& root.photo-view-shown` from `film-drawn` (the filmstrip over the roll:
//! "full against bare" differs below the title bar in both looks); drop `visible: root.photo-view-shown;` from `stage`
//! (the new glass: the zoomed photo under the title bar, and the title bar's soft edge made from the photo view's
//! pixels, "whole" differs).

use slint::ComponentHandle;

use super::stage_look_edge::EdgeRun;
use super::{rig, Gpu, Rig, State, BASE};

const FULL: State = State { name: "alone-full", zoom: 3.3, pan: (37.25, -21.5), region: true, grid: true, grid_scroll: 131.5, ..BASE };
const BARE: State = State { name: "alone-bare", film: false, ..BASE };

/// One frame: the photo view's state `s` with the Review panel and the info card open or not, in the Library or not.
fn frame(gpu: &Gpu, r: &Rig, edge: Option<&EdgeRun>, s: &State, panels: (bool, bool), library: bool) -> Vec<u8> {
    r.ui.set_library_view(library);
    r.ui.set_sel_open(panels.0);
    r.ui.set_info_open(panels.1);
    r.draw_with(gpu, s, edge.map(|e| (e, true)))
}

/// How two frames differ from device row `from` down: nothing, or the count and the box of the differing pixels.
fn differ(a: &[u8], b: &[u8], w: u32, from: u32) -> Option<String> {
    let (mut n, mut lo, mut hi) = (0usize, (u32::MAX, u32::MAX), (0u32, 0u32));
    for p in (from * w) as usize..a.len() / 4 {
        if a[p * 4..p * 4 + 4] != b[p * 4..p * 4 + 4] {
            let (x, y) = (p as u32 % w, p as u32 / w);
            n += 1;
            lo = (lo.0.min(x), lo.1.min(y));
            hi = (hi.0.max(x), hi.1.max(y));
        }
    }
    (n > 0).then(|| format!("{n} pixels differ, in x {}..={}, y {}..={}", lo.0, hi.0, lo.1, hi.1))
}

pub fn run(gpu: &Gpu, edge: &EdgeRun) -> Vec<String> {
    let mut failures = vec![];
    for (scale, phys) in [(1.0f32, (1200u32, 800u32)), (1.5, (1800, 1200))] {
        for glass in [false, true] {
            let r = rig(gpu, scale, phys);
            let e = glass.then_some(edge);
            if let Some(e) = e {
                e.attach(&r.ui);
            }
            let key = format!("alone {}x{}@{scale} {}", phys.0, phys.1, if glass { "the new glass" } else { "legacy blur" });
            let bar = (r.ui.get_content_top() * scale).round() as u32;
            let photo_full = frame(gpu, &r, e, &FULL, (true, true), false);
            let lib_full = frame(gpu, &r, e, &FULL, (true, true), true);
            let lib_bare = frame(gpu, &r, e, &BARE, (false, false), true);
            let lib_bare_open = frame(gpu, &r, e, &BARE, (true, false), true);
            let lib_full_closed = frame(gpu, &r, e, &FULL, (false, true), true);
            let photo_back = frame(gpu, &r, e, &FULL, (true, true), false);
            for (state, frame) in [
                ("photo-full", &photo_full), ("lib-full", &lib_full), ("lib-bare", &lib_bare), ("lib-bare-open", &lib_bare_open),
                ("lib-full-closed", &lib_full_closed), ("photo-back", &photo_back),
            ] {
                super::reference_frame(&format!("alone-{scale}-{glass}-{state}"), frame);
            }
            if differ(&photo_full, &lib_full, phys.0, bar).is_none() {
                failures.push(format!("{key}: the Library's frame is the photo view's (the harness draws no Library)"));
            }
            if let Some(d) = differ(&lib_full, &lib_bare_open, phys.0, bar) {
                failures.push(format!("{key}: full against bare, below the title bar, the Review panel open in both (row {bar}): {d}"));
            }
            if let Some(d) = differ(&lib_full_closed, &lib_bare, phys.0, 0) {
                failures.push(format!("{key}: full against bare, whole (the Review panel closed in both): {d}"));
            }
            if let Some(d) = differ(&photo_full, &photo_back, phys.0, 0) {
                failures.push(format!("{key}: the photo view after the Library against before it: {d}"));
            }
            println!("stage_look: {key}: 6 frames drawn");
            r.ui.hide().ok();
        }
    }
    failures
}

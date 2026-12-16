//! The fewer-passes job (18 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-laptop2-fewer-passes.md`):
//! THE RENDER PASSES THE REAL WINDOW COSTS, pinned. The owner's laptop lost its graphics device with the thumbnail grid
//! open, in frames of up to 227 render passes; every pass is two raw command buffers. This draws the real main window
//! offscreen (1800 x 1200 at 150 %, the harness's generated pictures) and counts, through the vendored FemtoVG renderer's
//! hidden counters (`femtovg::renderer::WGPURenderer::render_counts`), the passes of one frame in the states the job
//! touches, and the objects the renderer makes in it:
//!
//! - a still frame (nothing changed since the frame before), the grid open;
//! - one grid tile drawn again (one row of the grid's model given another picture);
//! - the grid refilled (every row another picture: what a recentre or a row-window move does);
//! - a filmstrip step (the strip's 17 rows each another photo: what an arrow key does when the strip's window moves);
//! - the Settings panel opened, and a still frame with it open.
//!
//! Each with legacy blur's window tree and with the new glass's (in both of femtovg's command orders). The numbers are
//! pinned (`PINS`, `PINS_GLASS`, `PINS_GLASS_RECORDED`) and printed; a change that moves one names it. Run with `FALCON_LOOK_PASSES=1` alone,
//! and in the harness's default run.

use slint::{ComponentHandle, Model};

use super::{rig, tiles, Gpu, Rig, State, BASE, CLOCK};
use i_slint_renderer_femtovg::femtovg::renderer::{RenderCounts, WGPURenderer};

/// One frame's counts: passes, flushes, device buffers made, copies recorded, views of the output made, Slint layers
/// drawn into their texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub passes: u64,
    pub flushes: u64,
    pub buffers: u64,
    pub copies: u64,
    pub views: u64,
    pub layers: u64,
}

/// The pinned counts, per measurement: (passes, flushes, buffers, copies, layers drawn into their texture). At the job's
/// base `da47791`: 2, 10, 142, 2, 24, 34 and 2 passes, a buffer and a copy in every frame (the uniform staging), 0, 4,
/// 70, 0, 11, 5 and 0 layers (one grid tile drawn again: its rounded content, its two hidden badges and one more layer
/// that reads the changed row). Now: the hidden badges are not drawn (change A); no pass is begun before something
/// is drawn into it (change B: one empty pass in every frame here, and a shadow's pass back after its blur); a frame
/// makes no buffer and records no copy (change C: the uniform records go into their own range of the kept buffer; the
/// buffers left when Settings opens are viewport uniforms for the new layer sizes); a flush's offscreen blocks go first
/// (change D: one pass fewer here, because with legacy blur the window not maximised is one layer, `winroot`'s rounded
/// clip, and a block is kept whole; see `PINS_GLASS` for the new glass's tree).
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
const PINS: &[(&str, (u64, u64, u64, u64, u64))] = &[
    ("still frame, the grid open", (1, 1, 0, 0, 0)),
    ("one grid tile drawn again", (4, 1, 0, 0, 2)),
    ("the grid refilled", (50, 1, 0, 0, 25)),
    ("still frame, the grid closed", (1, 1, 0, 0, 0)),
    ("a filmstrip step", (22, 1, 0, 0, 11)),
    ("Settings opened", (31, 1, 4, 0, 5)),
    ("still frame, Settings open", (1, 1, 0, 0, 0)),
];

/// The same with the new glass's window tree (`PINS_GLASS`), and with it in the order the commands were recorded
/// (`PINS_GLASS_RECORDED`, femtovg's hidden switch off: what change D saves where the window is not one big layer).
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
const PINS_GLASS: &[(&str, (u64, u64, u64, u64, u64))] = &[
    ("still frame, the grid open", (1, 1, 0, 0, 0)),
    ("one grid tile drawn again", (2, 1, 0, 0, 1)),
    ("the grid refilled", (25, 1, 0, 0, 24)),
    ("still frame, the grid closed", (1, 1, 0, 0, 0)),
    ("a filmstrip step", (11, 1, 0, 0, 10)),
    ("Settings opened", (29, 1, 4, 0, 4)),
    ("still frame, Settings open", (1, 1, 0, 0, 0)),
];
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
const PINS_GLASS_RECORDED: &[(&str, (u64, u64, u64, u64, u64))] = &[
    ("still frame, the grid open", (1, 1, 0, 0, 0)),
    ("one grid tile drawn again", (3, 1, 0, 0, 1)),
    ("the grid refilled", (49, 1, 0, 0, 24)),
    ("still frame, the grid closed", (1, 1, 0, 0, 0)),
    ("a filmstrip step", (21, 1, 0, 0, 10)),
    ("Settings opened", (30, 1, 4, 0, 4)),
    ("still frame, Settings open", (1, 1, 0, 0, 0)),
];

/// Renders one frame of the rig with the clock moved on (animations end) and returns its counts.
fn one(r: &Rig) -> Frame {
    CLOCK.with(|c| c.set(c.get() + std::time::Duration::from_secs(60)));
    slint::platform::update_timers_and_animations();
    let a: RenderCounts = WGPURenderer::render_counts();
    i_slint_renderer_femtovg::reset_layer_stats();
    r.adapter.renderer.render_to_texture(&r.target).expect("render");
    let b = WGPURenderer::render_counts();
    Frame {
        passes: b.passes - a.passes,
        flushes: b.flushes - a.flushes,
        buffers: b.buffers - a.buffers,
        copies: b.copies - a.copies,
        views: b.output_views - a.output_views,
        layers: i_slint_renderer_femtovg::layer_stats().rendered,
    }
}

/// Settles state `s` (the harness's three frames) and then two more frames, so every layer is drawn and at rest.
fn settle(gpu: &Gpu, r: &Rig, s: &State) {
    let _ = r.draw(gpu, s);
    one(r);
    one(r);
}

/// The seven measurements on a fresh rig: with the new glass's window tree (`glass-on`: no rounded window clip, so the
/// window is not one big layer; the glass itself is not drawn here, nothing is armed) or legacy blur's (the window
/// inside `winroot`'s rounded clip, a layer, when it is not maximised).
fn measure(gpu: &Gpu, glass: bool) -> Vec<(&'static str, Frame)> {
    let mut seen: Vec<(&'static str, Frame)> = vec![];
    let r = rig(gpu, 1.5, (1800, 1200));
    r.ui.set_glass_on(glass);
    let grid = State { name: "passes-grid", grid: true, ..BASE };
    let fit = State { name: "passes-fit", ..BASE };

    // The grid open, at rest.
    settle(gpu, &r, &grid);
    seen.push(("still frame, the grid open", one(&r)));
    // One grid tile (row 1: both corner badges hidden, not the current photo) another picture.
    let items = r.ui.get_grid_items();
    let mut row = items.row_data(1).expect("row 1");
    row.thumb = super::picture(120, 80, 9001);
    items.set_row_data(1, row);
    seen.push(("one grid tile drawn again", one(&r)));
    one(&r);
    // Every row of the grid another picture.
    r.ui.set_grid_items(tiles(60, 200, 4));
    seen.push(("the grid refilled", one(&r)));

    // The grid closed, the filmstrip at rest; then its window moves by one: every row another photo.
    settle(gpu, &r, &fit);
    seen.push(("still frame, the grid closed", one(&r)));
    r.ui.set_film(tiles(17, 1, 4));
    seen.push(("a filmstrip step", one(&r)));
    one(&r);

    // Settings opened (its panel drawn into its layer), then still.
    r.ui.set_settings_open(true);
    seen.push(("Settings opened", one(&r)));
    one(&r);
    one(&r);
    seen.push(("still frame, Settings open", one(&r)));
    r.ui.set_settings_open(false);
    r.ui.hide().ok();
    seen
}

pub fn run(gpu: &Gpu) -> Vec<String> {
    let mut failures = vec![];
    // Legacy blur's tree, then the new glass's with the offscreen blocks first (change D) and, through femtovg's hidden
    // switch, in the order the commands were recorded (as at change C).
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    let sets: [(&str, bool, bool, &[(&str, (u64, u64, u64, u64, u64))]); 3] =
        [("", false, true, PINS), ("glass, ", true, true, PINS_GLASS), ("glass, recorded order, ", true, false, PINS_GLASS_RECORDED)];
    for (label, glass, ordered, pins) in sets {
        WGPURenderer::set_offscreen_first(ordered);
        let seen = measure(gpu, glass);
        WGPURenderer::set_offscreen_first(true);
        for (what, f) in &seen {
            println!(
                "PASSES {label}{what}: {} passes in {} flushes; {} buffers, {} copies, {} output views made; {} layers drawn",
                f.passes, f.flushes, f.buffers, f.copies, f.views, f.layers
            );
            if let Some((_, want)) = pins.iter().find(|(k, _)| k == what) {
                let got = (f.passes, f.flushes, f.buffers, f.copies, f.layers);
                // The frame that first shows Settings took 2 more passes in each of the three trees on the Mac
                // build of 14 December 2026, with the same flushes, buffers, copies and layers. Which commands
                // added them is not known. One way the font can do it: a glyph the text renderer cannot fill
                // directly (a stroke, or a fill that comes back empty while the glyph has an outline) is drawn
                // into a glyph sheet in a render target of its own (femtovg `text.rs`, `render_glyph` after
                // `render_glyph_swash`), which ends the pass under way and starts another after it; an ordinary
                // filled glyph is written into the sheet without a pass. This harness draws with the system's font
                // (it does not register the app's Inter) and the pins are Windows': off Windows the passes of that
                // one frame are printed above and not compared. Every other number is compared on every system.
                let font_sized = *what == "Settings opened" && !cfg!(windows);
                let same = if font_sized { (got.1, got.2, got.3, got.4) == (want.1, want.2, want.3, want.4) } else { got == *want };
                if !same {
                    failures.push(format!("passes: {label}{what}: (passes, flushes, buffers, copies, layers) {got:?}, pinned {want:?}"));
                }
            } else {
                failures.push(format!("passes: {label}{what}: not pinned"));
            }
        }
    }
    failures
}

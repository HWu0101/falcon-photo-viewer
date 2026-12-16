//! A3c (15 November 2026): THE SOFT EDGE WIRED INTO THE WINDOW. Where the photo or the grid's tiles pass under a
//! bar they fade through an eased blur and an eased shade (`falcon_gpu::soft_edge`, step A3a) instead of meeting a
//! hard band: under the title bar, under the filmstrip's band, and at the grid's side. Plan:
//! `memory_archive/rounds/2026-11-15_library_build/PLAN-A3.md` (sections 2, 3.3 to 3.5, 6 and the rulings of 8);
//! brief `BRIEF-A3c-wiring.md` there.
//!
//! - **When.** One derived condition, never a setting (`glass_trial::Glass::edge_condition`): the Look setting is on
//!   the new glass, the real backdrop is working (not its fallback, the frame can be read), the window is not hosted
//!   under the Mac's separate title bar (on Windows and on a Mac whose title bar is inside the window alike), and the
//!   window's bars are on screen (not fullscreen, or still fading out of it or in again: A3e row 1). It is
//!   `stage-under-on` in `main_window.slint`. Off, nothing here exists in the frame and the window is today's byte
//!   for byte (the stage clipped, the bars solid).
//! - **The top and bottom bands, from ONE marker** (3.3; the paint order in ruling 7: stage, dock, the bands,
//!   filmstrip, edge overlays, title bar). One texture, [`EdgeGpu::canvas_texture`], registered with the real
//!   backdrop's hook (`glass_backdrop`), holds both bands: the title bar's at its top, the filmstrip's below it.
//!   Two `Image`s show them, drawn one after the other straight after the grid dock. The first makes the renderer
//!   flush what Slint has drawn (the photo, the grid's tiles, the side band); the second reads only the frame's
//!   bottom rows, where nothing has been drawn since that flush, so the renderer does not flush again (one flush
//!   serves both; each band is copied and drawn in its own submit, as the hook requires).
//! - **The grid's side edge** blurs only the photo under the dock: before the frame, its picture is composed from
//!   the photo's own texture (`falcon_gpu::soft_edge::scene`, as the scene-fed glass reads the photo), blurred into
//!   its own texture, and shown as an ordinary `Image` over the stage and under the dock's tiles. No flush. It runs
//!   the whole window's height, so the top and bottom bands blur the side-faded photo where they cross it
//!   (`RECON-A3.md` 1.2 G: "the top or bottom fade lies over the side-faded photo and the tiles").
//! - **The edge that comes up with the filmstrip's show handle** (A3d; fed this way since the review of the new look,
//!   `RULINGS-NEWLOOK.md` Fix 1) is drawn like the side band: from the photo's own texture (Compare's halves, and the
//!   side band's image where the two meet), into its own texture, before the frame, and shown in the stage straight
//!   after the photo, so the stage's controls (the pills, the info and RAW panels, Compare's borders and labels) sit
//!   sharp above it. It covers the photo area only (the stage's width): where the grid reaches the window's bottom its
//!   tiles end in a sharp cut, as they do at rest. Read from the frame, it lay over those controls.
//! - **The tone** (3.4): each band's mean colour comes back from the pass a frame later ([`EdgeGpu::collect`]),
//!   becomes the tone ([`soft_edge::tone_of_mean`]: the hue kept, HSL lightness 12 %), and the tone the bands are
//!   drawn with eases towards it ([`ease`]), so a change of photo never makes it jump. Before the first read-back
//!   the bands use [`START_TONE`].
//!
//! The same file is compiled into `platform-tests/stage_look.rs` (`#[path]`), which draws the real main window
//! offscreen with this code as its hook, so the proof runs the app's own wiring. It therefore uses nothing of
//! `falcon-native` but `falcon_ui`, `falcon_gpu`, Slint and the vendored renderer.


use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use falcon_gpu::soft_edge::near::NearMean;
use falcon_gpu::soft_edge::scene::{GroundRamp, SceneComposer, SceneOverlay, ScenePhoto, SceneSource};
use falcon_gpu::soft_edge::c2::{self as c2gpu, C2Overlay, C2Params, C2Row};
use falcon_gpu::soft_edge::{self, C2Compose, Curve, EdgeBand, EdgePart, EdgeSide, EdgeSource, EdgeTarget, SoftEdgeRenderer, Work};
use falcon_ui as ui;
use i_slint_renderer_femtovg::backdrop::BackdropRequest;
use slint::wgpu_29::wgpu;
use slint::ComponentHandle;

// ── The look's numbers (PLAN-A3.md section 2) ────────────────────────────────────────────────────────────
/// The title bar's band: 55 logical px over the whole width (their pick "B · The long tail for both", M6 at 55).
pub(crate) const TOP_LEN: f32 = 55.0;
/// The filmstrip's band: 108 logical px over the whole width (their own frame, 5l).
pub(crate) const FILM_LEN: f32 = 108.0;
/// The grid's side edge runs from the window's left to this far past the grid's TILES' right edge (PLAN-A3 section
/// 9, ruling 1: the owner's chosen sketch `1198:6` ends it 16 px past the tiles, L = 400 for tiles ending at 384 in a
/// 392 px dock; "dock width + 16" was a slip). The tiles' edge is read from the window (`grid-tiles-right`, the
/// tiles' own arithmetic), so the edge follows a change of the dock's inner margin.
pub(crate) const SIDE_PAST: f32 = 16.0;
/// Every band's Gaussian sigma at its edge, logical px (a Figma blur of 80), and the tone's opacity there.
pub(crate) const SIGMA: f32 = 40.0;
pub(crate) const SHADE: f32 = 0.75;
/// The side edge's blur, `1198:6`'s shape: full strength until `T2` logical px before the end, then `g(x, 2.5)`. PLAN-A3 writes it
/// 85.04; this is the value the sketches were drawn with (`RECON-A3.md` 1.2 F: chosen so 2.0 px of blur is left
/// 16.5 px from the end).
pub(crate) const T2: f32 = 85.0366;
pub(crate) const PLATEAU: Curve = Curve::Plateau { t: T2, p: 2.5 };
/// A3d (PLAN-A3 section 2's last row; section 10, ruling 4; SE7 B): THE EDGE THAT COMES UP WITH A SHOW HANDLE, in the
/// band slot that is free while its section is hidden (the bottom slot with the filmstrip hidden, the side slot with
/// the grid closed): 170 logical px deep, blur `13 * u^3`, shade `0.50 * u^3` (the only numbers ever drawn for it,
/// `RECON-A3.md` 1.2 H; both show handles bring it: section 6, default 2). The window eases it in and out with the
/// handle's own reveal (the band image's opacity), in place of today's black gradient.
pub(crate) const SHOW_LEN: f32 = 170.0;
pub(crate) const SHOW_SIGMA: f32 = 13.0;
pub(crate) const SHOW_SHADE: f32 = 0.50;
/// The tone the bands start with, before the first mean comes back: a neutral grey at the rule's HSL lightness
/// of 12 % (the tone of every grey, so of the window's own background and the stage).
pub(crate) const START_TONE: [f32; 3] = [0.12, 0.12, 0.12];
/// How long the tone takes to reach a new photo's tone (to within 5 %: three time constants). The app's
/// standard medium transition (`Theme.anim-med`). A default of this step's builder: the plan says "eased over a
/// photo change so it never jumps" and gives no duration.
pub(crate) const TONE_EASE: Duration = Duration::from_millis(200);
/// The longest step one frame eases by (a frame after a long idle must not jump to the new tone).
pub(crate) const TONE_STEP_MAX: Duration = Duration::from_millis(50);
/// A tone within this of its target (encoded, per channel) has arrived: no more frames are asked for it.
pub(crate) const TONE_SETTLED: f32 = 0.25 / 255.0;
/// The canvases' format (as the glass canvas: what Slint shows, straight alpha; every band texel is opaque).
pub(crate) const CANVAS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Fix 5 of the new look's review (RULINGS-NEWLOOK): how long a show edge's textures are kept after it was last drawn
/// while it can come up again (the grid closed for the left one, the filmstrip hidden for the bottom one): its canvas,
/// its composed picture and its pass's work textures (about 46 MB at 4K and 150 % for the left one). Two seconds: the
/// handle's reveal takes 0.2 s each way, and a pointer that passes the edge again (on its way to the left pill and
/// back, or sweeping along the bottom) does so within a second or two, so it reuses them; a pointer that has moved on
/// frees them at the first frame two seconds later (a window that draws no frame keeps them until its next one). Time,
/// not a count of frames: the window draws frames only when something changes, so a count would mean anything from a
/// quarter of a second (a grid scrolling at 120 Hz) to minutes. The photo's own views and uploads go at once, as before
/// (RULINGS-A3 row 3); everything goes at once when the edge cannot come up (the soft edge off, fullscreen, the section
/// shown).
pub(crate) const KEEP_WORK: Duration = Duration::from_secs(2);

/// The filmstrip band's curve, for its blur and its shade over its 108 px: the long tail, `u^3`, as the title bar's
/// band (the owner, 22 November 2026: "I prefer the long tail for filmstrip edge").
pub(crate) const FILM_CURVE: Curve = Curve::Cubic;

/// SOFTEDGE (5 December 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-SOFTEDGE-the-soft-edge-in-the-glass-
/// steps.md`): HOW MUCH WORK THE EDGE TAKES, the glass quality's step as the soft edge draws it
/// (`glass_trial::edge_work`; [`EdgeGpu::set_work`]). The owner, 5 December 2026: "for the soft edge, include it if it
/// has similar performance gains in the ladder"; priced in `agent_scratch/softedge/PRICE-SOFTEDGE.md`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum EdgeWork {
    /// The edge as built: every band, pass and number as before.
    #[default]
    Full,
    /// The same edge with less work: the title bar's and the filmstrip's bands drawn together, from ONE hand-over of
    /// the frame (the title bar's marker copies both bars' parts of the frame; the filmstrip's marker then has nothing
    /// left to draw), in one set of passes; every pass at [`Work::EFFICIENT`] (the pyramid's coarser levels a little
    /// earlier, shorter kernels, the B-spline as two bilinear reads); C2's brightness measured on a half-size picture.
    Efficient,
}

impl EdgeWork {
    /// The passes' work at this step.
    pub(crate) fn work(self) -> Work {
        match self {
            EdgeWork::Full => Work::FULL,
            EdgeWork::Efficient => Work::EFFICIENT,
        }
    }

    /// The bands each marker draws in a frame where both bars are drawn by markers (`l.marker` of both): at Full each
    /// its own; at Efficient the title bar's marker both, the filmstrip's none (its picture is already in the canvas).
    /// The frame's hand-overs are the markers that draw a band.
    pub(crate) fn marker_bands(self, l: &Layout, marker: Band) -> Vec<Band> {
        let both = l.marker(Band::Top) && l.rect(Band::Top).is_some() && l.marker(Band::Bottom) && l.rect(Band::Bottom).is_some();
        match (self, marker) {
            (EdgeWork::Efficient, Band::Top) if both => vec![Band::Top, Band::Bottom],
            (EdgeWork::Efficient, Band::Bottom) if both => Vec::new(),
            _ => vec![marker],
        }
    }
}

/// What the last [`EdgeGpu::reads`] accepted: one band; both bars (the title bar's marker at Efficient); or a marker whose
/// band an earlier marker of this frame already drew.
#[derive(Clone, Copy, Debug)]
enum Pending {
    One(Band, EdgeBand, [u32; 4]),
    Both([(Band, EdgeBand, [u32; 4]); 2]),
    Drawn,
}

// B4 (`BRIEF-B4-soft-edge-at-fit-and-panel-gap.md`, part 2; `BRIEF-B4-fade-out-whole-bar.md`): THE BARS WITH NO PHOTO
// UNDER THEM. The owner: "it might be better to show the same soft falloff when there's no image behind components like
// the title bar, grid and filmstrip, so the looks does not change and the whole interface stays immersive always"; their
// pick, "I prefer option C", and on the filmstrip and the grid too ("yes", 21 November 2026). What a band blurs where no
// photo lies under its bar is the window's GROUND there: the bar's own ground (the window's background) over the stage's
// colour at `1 - smoothstep(d / D)`, `d` the distance from the window's edge and `D` the bar's own depth (the title bar's
// height, the filmstrip's slot, the grid panel's width): one smooth fall over the whole bar, whole at the window's edge
// and nothing at and past the bar's own edge ([`Layout::ramps`]). The bands' passes, curves, lengths and darkening are
// their own; the tone keeps the photo's colour where no photo lies under a band (see [`ToneScene`]).

/// The three bands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Band {
    Top = 0,
    Bottom = 1,
    Side = 2,
}

pub(crate) const BANDS: [Band; 3] = [Band::Top, Band::Bottom, Band::Side];

/// The rows (device px) a fade of `len` logical px changes at `scale`: those whose centre lies before `len`.
pub(crate) fn rows_for(len: f32, scale: f32) -> u32 {
    let b = EdgeBand {
        rect: [0, 0, 1, 1 << 20],
        from: EdgeSide::Top,
        length: len,
        scale,
        sigma_edge: 0.0,
        blur: Curve::Cubic,
        shade_edge: 0.0,
        shade: Curve::Cubic,
        tone: [0.0; 3],
    };
    b.changed_rows().max(0) as u32
}

/// Where the bands lie in this frame (device px of the window's frame).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Layout {
    pub frame: (u32, u32),
    pub scale: f32,
    /// The title bar's band's rows.
    pub top: u32,
    /// The filmstrip's band's rows (its place in the canvas is kept while the strip is hidden).
    pub film_rows: u32,
    /// The filmstrip is shown: the bottom band is drawn. Hidden: a sharp cut at the window's edge.
    pub bottom: bool,
    /// The grid dock is open: the side band's columns and its length (logical px).
    pub side: Option<(u32, f32)>,
    /// A3d: the show handle's edge's rows (or columns) at this scale, and whether it is up in the bottom slot (the
    /// filmstrip hidden, its handle revealed) and in the side slot (the grid closed, its handle revealed).
    pub show_rows: u32,
    pub show_bottom: bool,
    pub show_side: bool,
    /// Fix 1 of the new look's review: the stage's left edge (device px: the grid dock's width while it is open, else
    /// 0). The bottom show edge covers the photo area only, from here to the window's right edge.
    pub stage_x: u32,
    /// B4, the bars' ground ramps: each bar's own depth, logical px, where it meets the stage: the title bar's height (`titlebar-h`), the
    /// filmstrip's slot (`film-band`) and the grid panel's width (the stage's left edge, `stage-x`). [`layout`] sets the
    /// panel's from its `stage_left`; [`Layout::bars`] the other two (0 until set: no ramp there).
    pub depths: [f32; 3],
}

/// The bands for a frame of `frame` device px at `scale`: the filmstrip shown or not, and, when the dock is open,
/// where the grid's tiles end (logical px from the window's left edge). The side edge's end is written here only.
/// A3d: `show` = the bottom and the left show handle revealed; each brings its edge only into a free slot (the
/// filmstrip's band and the grid's side band win theirs). `stage_left`: the stage's left edge (logical px), where the
/// bottom show edge starts.
pub(crate) fn layout(frame: (u32, u32), scale: f32, film_shown: bool, tiles_right: Option<f32>, show: (bool, bool), stage_left: f32) -> Layout {
    let top = rows_for(TOP_LEN, scale).min(frame.1);
    let film_rows = rows_for(FILM_LEN, scale).min(frame.1);
    let side = tiles_right.filter(|r| *r > 0.0).map(|r| {
        let l = r + SIDE_PAST;
        (rows_for(l, scale).min(frame.0), l)
    });
    let show_rows = rows_for(SHOW_LEN, scale);
    let (show_bottom, show_side) = (show.0 && !film_shown, show.1 && side.is_none());
    let stage_x = ((stage_left.max(0.0) * scale).round() as u32).min(frame.0);
    let depths = [0.0, 0.0, stage_left.max(0.0)];
    Layout { frame, scale, top, film_rows, bottom: film_shown, side, show_rows, show_bottom, show_side, stage_x, depths }
}

impl Layout {
    /// B4: the title bar's height and the filmstrip's slot (logical px), as the window gives them.
    pub(crate) fn bars(mut self, title_bar: f32, film_band: f32) -> Self {
        self.depths[0] = title_bar.max(0.0);
        self.depths[1] = film_band.max(0.0);
        self
    }

    /// The marker canvas the two bands need: the window's width, both bands' rows (Fix 1 of the new look's review: the
    /// bottom show edge has its own canvas, so this is the title bar's band and the filmstrip's again).
    pub(crate) fn canvas_need(&self) -> (u32, u32) {
        (self.frame.0.max(1), (self.top + self.film_rows).max(1))
    }

    /// The band is drawn by the marker (read from the frame): the title bar's band and the filmstrip's. The show
    /// handles' edges are drawn before the frame from the photo, like the grid's side band.
    pub(crate) fn marker(&self, b: Band) -> bool {
        b == Band::Top || (b == Band::Bottom && !self.is_show(b))
    }

    /// A band's rectangle in the frame.
    pub(crate) fn rect(&self, b: Band) -> Option<[u32; 4]> {
        let (w, h) = self.frame;
        match b {
            Band::Top => (self.top > 0 && w > 0).then_some([0, 0, w, self.top]),
            Band::Bottom if self.bottom => (self.film_rows > 0 && w > 0).then(|| [0, h - self.film_rows, w, self.film_rows]),
            // Fix 1 of the new look's review (RULINGS-NEWLOOK): the photo area only, the stage's width; where the grid
            // reaches the window's bottom its tiles end in a sharp cut, as at rest.
            Band::Bottom => {
                let r = self.show_rows.min(h);
                let x = self.stage_x.min(w);
                (self.show_bottom && r > 0 && w > x).then(|| [x, h - r, w - x, r])
            }
            Band::Side if self.side.is_some() => self.side.filter(|(c, _)| *c > 0 && h > 0).map(|(c, _)| [0, 0, c, h]),
            Band::Side => {
                let c = self.show_rows.min(w);
                (self.show_side && c > 0 && h > 0).then_some([0, 0, c, h])
            }
        }
    }

    /// A3d: the band in this slot is the show handle's edge (not the filmstrip's band, not the grid's side band).
    pub(crate) fn is_show(&self, b: Band) -> bool {
        match b {
            Band::Top => false,
            Band::Bottom => !self.bottom && self.show_bottom,
            Band::Side => self.side.is_none() && self.show_side,
        }
    }

    /// A band's part of its canvas (`source-clip`): the top and bottom bands share the marker canvas, the
    /// title bar's at its top and the filmstrip's below it; the side band fills its own canvas from (0, 0), and so
    /// does the bottom show edge (Fix 1).
    pub(crate) fn clip(&self, b: Band) -> Option<[i32; 4]> {
        let r = self.rect(b)?;
        Some(match b {
            Band::Top => [0, 0, r[2] as i32, r[3] as i32],
            Band::Bottom if self.is_show(b) => [0, 0, r[2] as i32, r[3] as i32],
            Band::Bottom => [0, self.top as i32, r[2] as i32, r[3] as i32],
            Band::Side => [0, 0, r[2] as i32, r[3] as i32],
        })
    }

    /// The band's definition with `tone`.
    pub(crate) fn band(&self, b: Band, tone: [f32; 3]) -> Option<EdgeBand> {
        let rect = self.rect(b)?;
        let s = self.scale;
        if self.is_show(b) {
            let from = if b == Band::Bottom { EdgeSide::Bottom } else { EdgeSide::Left };
            return Some(EdgeBand {
                rect,
                from,
                length: SHOW_LEN,
                scale: s,
                sigma_edge: SHOW_SIGMA,
                blur: Curve::Cubic,
                shade_edge: SHOW_SHADE,
                shade: Curve::Cubic,
                tone,
            });
        }
        Some(match b {
            Band::Top => EdgeBand {
                rect,
                from: EdgeSide::Top,
                length: TOP_LEN,
                scale: s,
                sigma_edge: SIGMA,
                blur: Curve::Cubic,
                shade_edge: SHADE,
                shade: Curve::Cubic,
                tone,
            },
            Band::Bottom => {
                EdgeBand { rect, from: EdgeSide::Bottom, length: FILM_LEN, scale: s, sigma_edge: SIGMA, blur: FILM_CURVE, shade_edge: SHADE, shade: FILM_CURVE, tone }
            }
            Band::Side => {
                let (_, l) = self.side?;
                EdgeBand {
                    rect,
                    from: EdgeSide::Left,
                    length: l,
                    scale: s,
                    sigma_edge: SIGMA,
                    blur: PLATEAU,
                    shade_edge: SHADE,
                    shade: Curve::Smoothstep,
                    tone,
                }
            }
        })
    }

    /// Where Slint draws a band: its part of its canvas, and its rectangle in window logical px (the device
    /// rectangle divided by the scale, so the `Image` lands 1:1 on the band's own pixels).
    /// A7 batch 2 (C2; the architect's ruling 2): the overlay's rows while the title bar's band is drawn: from the
    /// title bar's bottom (the rows whose centre is past 44 logical px) to 103 px, the frame's whole width (device px);
    /// its texture holds exactly that, so its part of it is (0, 0, w, h).
    pub(crate) fn c2_rect(&self) -> Option<[u32; 4]> {
        self.rect(Band::Top)?;
        let (split, end) = (rows_for(c2gpu::BAR, self.scale), rows_for(c2gpu::L1, self.scale));
        Some([0, split, self.frame.0, end.saturating_sub(split)])
    }

    /// The overlay's slot: its texture's part and its rectangle in window logical px.
    pub(crate) fn c2_place(&self) -> Option<([i32; 4], [f32; 4])> {
        let r = self.c2_rect()?;
        let s = self.scale;
        Some(([0, 0, r[2] as i32, r[3] as i32], [r[0] as f32 / s, r[1] as f32 / s, r[2] as f32 / s, r[3] as f32 / s]))
    }

    /// B4: each bar's ground ramp (the title bar's, the filmstrip's while it is shown, the grid's while the dock is open):
    /// from the window's edge (whole) to the bar's own depth (nothing), `1 - smoothstep(d / D)` (= [`Curve::Smoothstep`]
    /// from 0 to `D`, the smoothstep being symmetric).
    pub(crate) fn ramps(&self) -> [GroundRamp; 3] {
        let whole = |on: bool, depth: f32| {
            if on && depth > 0.0 {
                GroundRamp { on: true, from: 0.0, len: depth, curve: Some(Curve::Smoothstep) }
            } else {
                GroundRamp::default()
            }
        };
        let side = self.side.is_some_and(|(c, _)| c > 0);
        [whole(self.top > 0, self.depths[0]), whole(self.bottom && self.film_rows > 0, self.depths[1]), whole(side, self.depths[2])]
    }

    pub(crate) fn place(&self, b: Band) -> Option<([i32; 4], [f32; 4])> {
        let r = self.rect(b)?;
        let s = self.scale;
        Some((self.clip(b)?, [r[0] as f32 / s, r[1] as f32 / s, r[2] as f32 / s, r[3] as f32 / s]))
    }
}

/// A band's slot for the window (`edge-top`, `edge-bottom`, `edge-side`); off when the band is not drawn.
pub(crate) fn slot(place: Option<([i32; 4], [f32; 4])>) -> ui::GlassSlot {
    match place {
        Some((c, r)) => ui::GlassSlot {
            on: true,
            fx: r[0],
            fy: r[1],
            fw: r[2],
            fh: r[3],
            clip_x: c[0],
            clip_y: c[1],
            clip_w: c[2],
            clip_h: c[3],
            x: r[0],
            y: r[1],
            w: r[2],
            h: r[3],
            gen: 0,
        },
        None => ui::GlassSlot::default(),
    }
}

/// Publishes the bands' slots (all off for `None`): the title bar's (`edge-top`), the filmstrip's (`edge-bottom`), the
/// side band's (`edge-side`) and, Fix 1, the bottom show edge's (`edge-show`, its own canvas, drawn in the stage). An
/// unchanged value marks nothing dirty.
pub(crate) fn publish(app: &ui::MainWindow, l: Option<&Layout>) {
    let place = |b: Band| l.and_then(|l| l.place(b));
    let show = l.is_some_and(|l| l.is_show(Band::Bottom));
    let set = |cur: ui::GlassSlot, new: ui::GlassSlot, f: &dyn Fn(ui::GlassSlot)| {
        if cur != new {
            f(new);
        }
    };
    set(app.get_edge_top(), slot(place(Band::Top)), &|s| app.set_edge_top(s));
    set(app.get_edge_bottom(), slot(place(Band::Bottom).filter(|_| !show)), &|s| app.set_edge_bottom(s));
    set(app.get_edge_show(), slot(place(Band::Bottom).filter(|_| show)), &|s| app.set_edge_show(s));
    set(app.get_edge_side(), slot(place(Band::Side)), &|s| app.set_edge_side(s));
    // A7 batch 2: C2's overlay under the stage's controls (its own texture, `edge-c2-canvas`).
    set(app.get_edge_c2(), slot(l.and_then(|l| l.c2_place())), &|s| app.set_edge_c2(s));
    publish_ground(app, l);
}

thread_local! {
    /// B4: the ground ramps' images last given to the window, and what they were made for (made again only when that
    /// changes, so a frame where nothing changed sets nothing).
    static GROUND_IMAGES: std::cell::RefCell<Option<(GroundKey, slint::Image, slint::Image)>> = const { std::cell::RefCell::new(None) };
}

/// What the ground ramps' images are made from: the frame's height in rows of each ramp, the scale, the ramps, the
/// bar's ground colour.
type GroundKey = (u32, u32, u32, [GroundRamp; 3], [u8; 4]);

/// B4: one bar's ramp as the window draws it: a column of `rows` texels (from the window's edge at texel 0 when `from_top`,
/// else at the last texel), each the bar's ground `c` at the ramp's opacity at that row's centre (8 bits).
pub(crate) fn ramp_image(r: &GroundRamp, rows: u32, scale: f32, from_top: bool, c: [u8; 4]) -> slint::Image {
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, rows.max(1));
    for (i, px) in buf.make_mut_slice().iter_mut().enumerate() {
        let k = if from_top { i as u32 } else { rows - 1 - i as u32 };
        let a = (r.at((f64::from(k) + 0.5) / f64::from(scale)) * 255.0).round() as u8;
        *px = slint::Rgba8Pixel { r: c[0], g: c[1], b: c[2], a };
    }
    slint::Image::from_rgba8(buf)
}

/// B4: the window's ground under the bars: `edge-ground` (on while the soft edge draws its bands) and the title bar's and
/// the filmstrip's ramps (`edge-gtop`, `edge-gbottom`, 1:1 on their device rows over the frame's
/// width; the grid's ramp lies under the side band's image, which is drawn from its own picture). Nothing is set that
/// has not changed.
fn publish_ground(app: &ui::MainWindow, l: Option<&Layout>) {
    if app.get_edge_ground() != l.is_some() {
        app.set_edge_ground(l.is_some());
    }
    let (top, bottom) = match l {
        Some(l) => {
            let (w, h, s) = (l.frame.0 as f32 / l.scale, l.frame.1 as f32 / l.scale, l.scale);
            let r = l.ramps();
            let top = r[0].on.then(|| [0.0, 0.0, w, l.top as f32 / s]);
            let bottom = r[1].on.then(|| [0.0, h - l.film_rows as f32 / s, w, l.film_rows as f32 / s]);
            (top, bottom)
        }
        None => (None, None),
    };
    let slot_of = |r: Option<[f32; 4]>| match r {
        Some(r) => ui::GlassSlot { on: true, fx: r[0], fy: r[1], fw: r[2], fh: r[3], clip_x: 0, clip_y: 0, clip_w: 1, clip_h: 1, x: r[0], y: r[1], w: r[2], h: r[3], gen: 0 },
        None => ui::GlassSlot::default(),
    };
    let (st, sb) = (slot_of(top), slot_of(bottom));
    if app.get_edge_gtop() != st {
        app.set_edge_gtop(st);
    }
    if app.get_edge_gbottom() != sb {
        app.set_edge_gbottom(sb);
    }
    let Some(l) = l else { return };
    let b = app.global::<ui::Theme>().get_base();
    let c = [b.red(), b.green(), b.blue(), 255];
    let key: GroundKey = (l.top, l.film_rows, l.scale.to_bits(), l.ramps(), c);
    GROUND_IMAGES.with(|g| {
        let mut g = g.borrow_mut();
        if g.as_ref().is_some_and(|(k, _, _)| *k == key) {
            return;
        }
        let r = l.ramps();
        let (t, bt) = (ramp_image(&r[0], l.top, l.scale, true, c), ramp_image(&r[1], l.film_rows, l.scale, false, c));
        app.set_edge_gtop_image(t.clone());
        app.set_edge_gbottom_image(bt.clone());
        *g = Some((key, t, bt));
    });
}

/// The frame's layout as the window shows it now: its size and scale, the filmstrip's band (while the strip is drawn,
/// also fading out of fullscreen or in again: `film-drawn`), where the grid's tiles end while the dock is open (the
/// stage's left edge is the dock's right edge). A3d: and whether either show
/// handle is up (`show-edge-bottom`, `show-edge-side`: its reveal under way), which brings its edge into a free slot.
pub(crate) fn layout_of(app: &ui::MainWindow) -> Layout {
    let size = app.window().size();
    let scale = app.window().scale_factor();
    let tiles = (app.get_stage_x() > 0.0).then(|| app.get_grid_tiles_right());
    let show = (app.get_show_edge_bottom(), app.get_show_edge_side());
    layout((size.width, size.height), scale, app.get_film_drawn(), tiles, show, app.get_stage_x()).bars(app.get_titlebar_h(), app.get_film_band())
}

// ── The tone ─────────────────────────────────────────────────────────────────────────────────────────────
/// One band's tone: the one it is drawn with now, and the one it eases towards (the last mean's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tone {
    pub cur: [f32; 3],
    pub target: [f32; 3],
}

impl Default for Tone {
    fn default() -> Self {
        Tone { cur: START_TONE, target: START_TONE }
    }
}

impl Tone {
    pub(crate) fn settled(&self) -> bool {
        self.cur.iter().zip(&self.target).all(|(a, b)| (a - b).abs() <= TONE_SETTLED)
    }
}

/// The tone after `dt` of easing from `cur` towards `target`: an exponential approach with a time constant of a
/// third of [`TONE_EASE`], over at most [`TONE_STEP_MAX`] per call, so no frame jumps, whatever came before it;
/// it lands exactly on the target once within [`TONE_SETTLED`].
pub(crate) fn ease(cur: [f32; 3], target: [f32; 3], dt: Duration) -> [f32; 3] {
    let dt = dt.min(TONE_STEP_MAX).as_secs_f32();
    let k = 1.0 - (-dt / (TONE_EASE.as_secs_f32() / 3.0)).exp();
    let mut out = [0.0; 3];
    for i in 0..3 {
        let v = cur[i] + (target[i] - cur[i]) * k;
        out[i] = if (target[i] - v).abs() <= TONE_SETTLED { target[i] } else { v };
    }
    out
}

// ── A picture as the keys compare it ───────────────────────────────────────────────────────────────────────
/// A picture in the side band's and the show edge's keys ([`SidePhoto`], so [`SideScene`] and [`ShowScene`]), compared
/// by IDENTITY, never by pixels. Slint's own `Image` equality (`ImageInner::eq`, i-slint-core 1.17) has no arm for a GPU
/// texture or an empty picture, so a photo on the GPU (the app's photos and zoom tiles, `render_upload::import_texture`) never
/// equals itself and two empty pictures never equal each other: a key holding one misses in every frame. Those two
/// keys hold everything their pictures are drawn from (the pictures, rectangles, clip, the theme's two colours, the
/// band with its tone), so by identity they are exact. Here a picture on the GPU equals
/// one holding the same `wgpu::Texture` (the scene glass's rule, `glass_trial::PhotoId::Gpu`), two pictures with no
/// pixels are equal (nothing is drawn from either), and a CPU picture compares as Slint compares it (its pixel
/// buffer, by pointer). Identity stands for content because no photo's or tile's texture is written after the window
/// is given it: every upload makes a new texture (`falcon_gpu::stage` keeps only source textures; an output is never
/// reused). The keys hold the picture itself, not only its identity (as `PhotoId` does), because the side band and
/// the show edge are drawn from it (`EdgeGpu::view_of`). [`UnderKey`] does NOT use it: that key holds only a few window
/// properties beside its pictures, not everything drawn under the bands, and only its missing in every frame keeps
/// the bands' tone following the rest (see its comment).
#[derive(Clone, Debug, Default)]
pub(crate) struct Picture(pub slint::Image);

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        Self::same(&self.0, &other.0)
    }
}

impl Picture {
    pub(crate) fn same(a: &slint::Image, b: &slint::Image) -> bool {
        let empty = |i: &slint::Image| i.size().width == 0 || i.size().height == 0;
        match (a.to_wgpu_29_texture(), b.to_wgpu_29_texture()) {
            (Some(a), Some(b)) => a == b,
            (Some(_), None) | (None, Some(_)) => false,
            (None, None) => (empty(a) && empty(b)) || a == b,
        }
    }
}

// ── What lies under the bands, read from the window ───────────────────────────────────────────────────────
/// What lies under the title bar's and the filmstrip's bands, as far as a few window properties say (A3e, RULINGS-A3
/// row 4): the frame's size and scale, the photo (or Compare's two halves) and its region tile with where they are
/// drawn, the grid's scroll and the dock's width, and whether the filmstrip is drawn.
///
/// IN THE APP THIS KEY DIFFERS IN EVERY FRAME. Its pictures are compared with Slint's own `==`, and the app's photos and
/// zoom tiles are GPU textures (outside Compare its four Compare pictures are empty), whose Slint equality is always
/// false. Each drawn frame therefore asks for a read-back slot. With one free, the marker bands copy their means.
/// A cached side band or show edge copies its mean when drawn anew, newly shown, or owed from a full ring. The
/// tick polls for outstanding maps and asks for one frame when it frees a slot for an owed copy. This keeps the
/// tone following what this key does NOT hold: the Library's roll (one texture drawn in place; its scroll is not
/// here), a thumbnail that lands under the title bar, a change of theme (the stage's colour under the bands), the
/// loading scrim, and anything else drawn under the bands without a change of these properties. Comparing its
/// pictures by identity ([`Picture`], as the side band's and the show edge's keys do) is therefore NOT a fix by itself:
/// the key would hold still while those change and the tone would stay behind (the main session's ruling, 18 November
/// 2026; a key that holds everything, or a read-back that needs no key, is for the soft edge's larger job). The
/// offscreen harness draws CPU pictures, which do compare equal, so its rows `polls`, `rest_polls` and `kept` show a rest
/// without a read-back that the app does not have; its row `textured` pins what the app does.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct UnderKey {
    size: (u32, u32),
    scale: f32,
    /// The photo, its region tile, Compare's two photos and their tiles, compared with Slint's own `==` (in the app never
    /// equal: see above).
    images: [slint::Image; 6],
    /// Where they are drawn, the region tiles' parts, Compare's zoom, pan and aspects, the grid's scroll, the dock.
    geometry: [f32; 31],
    /// The region tiles shown, Compare, the filmstrip drawn, the stage under the bars, A3d: either show handle's edge up;
    /// and the stage's photo not drawn at all (an empty folder: `stage.photo-gone`, while `photo` still holds the earlier
    /// picture), so the bands' tone leaves the earlier photo's when the folder empties, also for a picture that compares
    /// equal.
    flags: [bool; 9],
}

/// The window's [`UnderKey`] now.
pub(crate) fn under_key(app: &ui::MainWindow) -> UnderKey {
    let size = app.window().size();
    UnderKey {
        size: (size.width, size.height),
        scale: app.window().scale_factor(),
        images: [app.get_photo(), app.get_region_photo(), app.get_photo_a(), app.get_region_photo_a(), app.get_photo_b(), app.get_region_photo_b()],
        geometry: [
            app.get_img_x(),
            app.get_img_y(),
            app.get_img_w(),
            app.get_img_h(),
            app.get_region_u0(),
            app.get_region_v0(),
            app.get_region_u1(),
            app.get_region_v1(),
            app.get_region_a_u0(),
            app.get_region_a_v0(),
            app.get_region_a_u1(),
            app.get_region_a_v1(),
            app.get_region_b_u0(),
            app.get_region_b_v0(),
            app.get_region_b_u1(),
            app.get_region_b_v1(),
            app.get_zoom(),
            app.get_cmp_pan_fx(),
            app.get_cmp_pan_fy(),
            app.get_cmp_display_aspect_a(),
            app.get_cmp_display_aspect_b(),
            app.get_grid_vp_y(),
            app.get_grid_win_y(),
            app.get_stage_x(),
            app.get_stage_w(),
            app.get_stage_h(),
            app.get_content_top(),
            app.get_grid_tiles_right(),
            app.get_cmp_a_x(),
            app.get_cmp_a_y(),
            app.get_film_band(),
        ],
        flags: [
            app.get_region_active(),
            app.get_compare(),
            app.get_region_a_active(),
            app.get_region_b_active(),
            app.get_film_drawn(),
            app.get_stage_under(),
            app.get_show_edge_bottom(),
            app.get_show_edge_side(),
            app.get_empty_state() && !app.get_scanning(),
        ],
    }
}

// ── The side band's picture, read from the window ──────────────────────────────────────────────────────
/// The photo (or A/B Compare's half A) under the dock as the stage draws it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SidePhoto {
    /// Compared by identity ([`Picture`]).
    pub image: Picture,
    /// Its own pixels' rectangle, frame device px.
    pub rect: [f32; 4],
    pub region: Option<(Picture, [f32; 4])>,
    /// Drawn only inside this (frame device px).
    pub clip: [f32; 4],
}

/// What the side band blurs.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SideScene {
    pub photo: Option<SidePhoto>,
    pub base: [f32; 3],
    pub stage: [f32; 3],
    pub stage_rect: [f32; 4],
    /// B4: the bars' ground ramps, the scale and the frame's height (device px).
    pub ramps: [GroundRamp; 3],
    pub scale: f32,
    pub frame_h: f32,
}

/// The rectangle Slint draws with `image-fit: contain` (see `i_slint_core::graphics::fit`).
pub(crate) fn contain(b: [f32; 4], px: (u32, u32)) -> [f32; 4] {
    let (pw, ph) = (px.0 as f32, px.1 as f32);
    if pw <= 0.0 || ph <= 0.0 || b[2] <= 0.0 || b[3] <= 0.0 {
        return b;
    }
    let ratio = (b[2] / pw).min(b[3] / ph);
    let (w, h) = (pw * ratio, ph * ratio);
    [b[0] + (b[2] - w) / 2.0, b[1] + (b[3] - h) / 2.0, w, h]
}

/// The zoomed stage fills its source rectangle at every resolution. Fit contains the texture.
pub(crate) fn photo_rect(registered: bool, bounds: [f32; 4], pixels: (u32, u32)) -> [f32; 4] {
    if registered { bounds } else { contain(bounds, pixels) }
}

fn colour(c: slint::Color) -> [f32; 3] {
    [c.red(), c.green(), c.blue()].map(|v| f32::from(v) / 255.0)
}

/// The side band's picture as the window draws it now: the window's background, the viewing area in the stage's
/// colour, and the photo with its zoomed region tile, or in A/B Compare half A's photo carried under the dock
/// (`cmpaunder`: its column, from the window's left edge to the half's right edge). A3e (RULINGS-A3 row 2): half A's
/// photo is read from the very properties the `cmp` block draws it with (`cmp-hw`, `cmp-a-x`, `cmp-a-y`, `cmp-a-w`,
/// `cmp-a-h` of `main_window.slint`), never worked out a second time here.
pub(crate) fn side_scene(app: &ui::MainWindow, l: &Layout) -> SideScene {
    let s = app.window().scale_factor();
    let size = app.window().size();
    let (ox, oy) = (app.get_stage_x(), app.get_content_top());
    let (sw, sh) = (app.get_stage_w(), app.get_stage_h());
    let theme = app.global::<ui::Theme>();
    let dev = |r: [f32; 4]| [r[0] * s, r[1] * s, r[2] * s, r[3] * s];
    let px = |img: &slint::Image| (img.size().width, img.size().height);
    let window = [0.0, 0.0, size.width as f32, size.height as f32];
    let photo = if app.get_compare() {
        let img = app.get_photo_a();
        let (hw, hh) = (app.get_cmp_hw(), app.get_cmp_hh());
        let (iw, ih) = (app.get_cmp_a_w(), app.get_cmp_a_h());
        (app.get_cmp_display_aspect_a() > 0.0 && hw > 0.0 && hh > 0.0 && iw > 0.0 && ih > 0.0 && img.size().width > 0).then(|| {
            let (ix, iy) = (ox + app.get_cmp_a_x(), oy + app.get_cmp_a_y());
            let region = app.get_region_a_active().then(|| {
                let (u0, v0, u1, v1) = (app.get_region_a_u0(), app.get_region_a_v0(), app.get_region_a_u1(), app.get_region_a_v1());
                (Picture(app.get_region_photo_a()), dev([ix + u0 * iw, iy + v0 * ih, (u1 - u0) * iw, (v1 - v0) * ih]))
            });
            SidePhoto { rect: photo_rect(app.get_cmp_registered_a(), dev([ix, iy, iw, ih]), px(&img)), image: Picture(img), region, clip: [0.0, 0.0, (ox + hw) * s, size.height as f32] }
        })
    } else {
        let img = app.get_photo();
        (img.size().width > 0 && img.size().height > 0).then(|| {
            let (ix, iy, iw, ih) = (ox + app.get_img_x(), oy + app.get_img_y(), app.get_img_w(), app.get_img_h());
            let region = app.get_region_active().then(|| {
                let (u0, v0, u1, v1) = (app.get_region_u0(), app.get_region_v0(), app.get_region_u1(), app.get_region_v1());
                (Picture(app.get_region_photo()), dev([ix + u0 * iw, iy + v0 * ih, (u1 - u0) * iw, (v1 - v0) * ih]))
            });
            SidePhoto { rect: photo_rect(app.get_photo_registered(), dev([ix, iy, iw, ih]), px(&img)), image: Picture(img), region, clip: window }
        })
    };
    let stage = colour(theme.get_stage());
    let base = colour(theme.get_base());
    SideScene { photo, base, stage, stage_rect: dev([ox, oy, sw, sh]), ramps: l.ramps(), scale: s, frame_h: size.height as f32 }
}

/// Fix 1 of the new look's review (RULINGS-NEWLOOK, finding 1): what the bottom show edge blurs. It is drawn in the
/// stage straight after the photo (and the side band) and before the stage's controls, so it never covers the pills,
/// the info and RAW panels or Compare's borders and labels; its picture is therefore the photo's own, as the side
/// band's is, with no flush of the frame.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ShowScene {
    /// The photo, or A/B Compare's half A (as the side band's picture has it).
    pub photo: Option<SidePhoto>,
    /// A/B Compare's half B.
    pub photo_b: Option<SidePhoto>,
    pub base: [f32; 3],
    pub stage: [f32; 3],
    pub stage_rect: [f32; 4],
    /// B4: as [`SideScene`]'s.
    pub ramps: [GroundRamp; 3],
    pub scale: f32,
    pub frame_h: f32,
    /// The side band's image lies over the stage there (the window draws it before the show edge), at this opacity:
    /// where the two meet, the show edge blurs what the side band shows, so no line runs along the side band's end.
    pub side_alpha: Option<f32>,
}

/// The bottom show edge's picture as the window draws it now. `side`: the side band is drawn in this frame. Half B's
/// photo and region tile are read from the very properties the `cmp` block draws them with (`cmp-b-left`, `cmp-b-x`,
/// `cmp-b-y`, `cmp-b-w`, `cmp-b-h`), never worked out a second time here (half A's rule, A3e row 2).
pub(crate) fn show_scene(app: &ui::MainWindow, side: bool, l: &Layout) -> ShowScene {
    let SideScene { photo, base, stage, stage_rect, ramps, scale, frame_h } = side_scene(app, l);
    let s = app.window().scale_factor();
    let size = app.window().size();
    let (ox, oy) = (app.get_stage_x(), app.get_content_top());
    let dev = |r: [f32; 4]| [r[0] * s, r[1] * s, r[2] * s, r[3] * s];
    let photo_b = if app.get_compare() {
        let img = app.get_photo_b();
        let (hw, hh) = (app.get_cmp_hw(), app.get_cmp_hh());
        let (iw, ih) = (app.get_cmp_b_w(), app.get_cmp_b_h());
        (app.get_cmp_display_aspect_b() > 0.0 && hw > 0.0 && hh > 0.0 && iw > 0.0 && ih > 0.0 && img.size().width > 0).then(|| {
            let left = ox + app.get_cmp_b_left();
            let (ix, iy) = (left + app.get_cmp_b_x(), oy + app.get_cmp_b_y());
            let region = app.get_region_b_active().then(|| {
                let (u0, v0, u1, v1) = (app.get_region_b_u0(), app.get_region_b_v0(), app.get_region_b_u1(), app.get_region_b_v1());
                (Picture(app.get_region_photo_b()), dev([ix + u0 * iw, iy + v0 * ih, (u1 - u0) * iw, (v1 - v0) * ih]))
            });
            let px = (img.size().width, img.size().height);
            // From half B's left edge to the window's right (B's right side is the window's edge).
            let clip = [left * s, 0.0, (size.width as f32 - left * s).max(0.0), size.height as f32];
            SidePhoto { rect: photo_rect(app.get_cmp_registered_b(), dev([ix, iy, iw, ih]), px), image: Picture(img), region, clip }
        })
    } else {
        None
    };
    ShowScene { photo, photo_b, base, stage, stage_rect, ramps, scale, frame_h, side_alpha: side.then(|| app.get_edge_side_alpha()) }
}

// ── B4: the tone where no photo lies under a band ─────────────────────────────────────────────────────────────
/// B4 (19 November 2026): THE PHOTO THE STAGE SHOWS, for the bands' tone (the owner: "the tiny bit of
/// color it already sampled from the photo"). A band's tone is its mean colour with the lightness forced
/// ([`soft_edge::tone_of_mean`]); its mean is read from what it blurs. Where part of a band shows only the window's ground
/// (no photo, no grid tile under it), that part's share of the mean is taken instead from the part of the photo nearest
/// the bar ([`tone_geometry`]): with no photo under a band its tone is the nearest part's, with the photo under all of it
/// the tone is exactly as before, and between the two it moves continuously, so zooming in moves it little and it eases
/// as before. In A/B Compare the two halves are the photos (each inside its own column, as the stage draws it), and a
/// band's nearest part is one mean of both halves' strips (the main session's answer, 20 November 2026: "Compare's bars
/// are the same bars"), or the one half's where only one has a photo. None in the Library and with no photo
/// (there the tone is the mean as before; with nothing but the ground, today's neutral grey).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToneScene {
    /// The photo, or Compare's half A and half B.
    pub photos: Vec<TonePhoto>,
    /// The bar's ground and the stage's colour (encoded RGB).
    pub base: [f32; 3],
    pub stage: [f32; 3],
}

/// One photo the tone reads: its picture, its own pixels' rectangle (frame device px, `contain` placed, as the stage draws
/// it), its pixels, and where it is drawn (frame device px: the window, or a Compare half's column).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TonePhoto {
    pub image: Picture,
    pub rect: [f32; 4],
    pub px: (u32, u32),
    pub clip: [f32; 4],
}

/// The most photos a [`ToneScene`] holds (A/B Compare's two halves).
pub(crate) const TONE_PHOTOS: usize = 2;

/// The window's [`ToneScene`] now: the photos as the side band's and the show edge's pictures place them.
pub(crate) fn tone_scene(app: &ui::MainWindow, l: &Layout) -> Option<ToneScene> {
    if !app.get_photo_view_shown() || app.get_empty_state() {
        return None;
    }
    let tp = |p: &SidePhoto| {
        let px = (p.image.0.size().width, p.image.0.size().height);
        (px.0 > 0 && px.1 > 0).then(|| TonePhoto { image: p.image.clone(), rect: p.rect, px, clip: p.clip })
    };
    let sc = show_scene(app, false, l);
    let photos: Vec<TonePhoto> = sc.photo.iter().chain(sc.photo_b.iter()).filter_map(tp).collect();
    if photos.is_empty() {
        return None;
    }
    let stage = colour(app.global::<ui::Theme>().get_stage());
    let base = colour(app.global::<ui::Theme>().get_base());
    Some(ToneScene { photos, base, stage })
}

/// One band's correction of its mean: the share `u` of its area that shows only the ground, the ground's mean colour
/// there, and the weight of each photo's strip in the nearest part's mean (its area, device px squared; 0 for a photo
/// with no strip for this band). The tone's mean is `mean + u * (nearest - ground)`.
pub(crate) type Fix = (f32, [f32; 3], [f32; TONE_PHOTOS]);
/// The strip of a photo nearest a bar: its rectangle in the photo's texture coordinates and its size in texels.
pub(crate) type Strip = falcon_gpu::soft_edge::near::Strip;

/// B4: the corrections and, per photo, the strips for this frame's bands (the title bar's, the bottom slot's, the side
/// slot's), from the geometry alone. The ground a band blurs is the window's ground (the stage's colour with the bars'
/// ramps over it, to the 8 bits the window draws them in) wherever neither a photo (inside its column) nor, for the
/// title bar's and the filmstrip's bands, the side band's image (the dock's column) lies over it.
pub(crate) fn tone_geometry(l: &Layout, t: &ToneScene) -> ([Option<Fix>; 3], [[Option<Strip>; 3]; TONE_PHOTOS]) {
    let (fw, fh, s) = (l.frame.0 as f32, l.frame.1 as f32, l.scale);
    let ramps = l.ramps();
    let q = |f: f64| ((f * 255.0).round() / 255.0) as f32;
    let over = |a0: f32, a1: f32, b0: f32, b1: f32| (a1.min(b1) - a0.max(b0)).max(0.0);
    let mut fixes = [None; 3];
    let mut strips = [[None; 3]; TONE_PHOTOS];
    // Each photo as drawn: its rectangle inside its column (the halves never overlap).
    let drawn: Vec<[f32; 4]> = t
        .photos
        .iter()
        .map(|p| {
            let (x0, x1) = (p.rect[0].max(p.clip[0]), (p.rect[0] + p.rect[2]).min(p.clip[0] + p.clip[2]));
            let (y0, y1) = (p.rect[1].max(p.clip[1]), (p.rect[1] + p.rect[3]).min(p.clip[1] + p.clip[3]));
            [x0, y0, x1, y1]
        })
        .collect();
    for (k, b) in BANDS.into_iter().enumerate() {
        let Some(r) = l.rect(b) else { continue };
        let (rx0, ry0, rx1, ry1) = (r[0] as f32, r[1] as f32, (r[0] + r[2]) as f32, (r[1] + r[3]) as f32);
        let sx = match (b, l.rect(Band::Side)) {
            (Band::Top | Band::Bottom, Some(sr)) if l.side.is_some() => sr[2] as f32,
            _ => 0.0,
        };
        let gx0 = rx0.max(sx);
        // The ground's share and sum: per row, the ground's columns less the photos'; the ramps' product is separable
        // (the bars' rows, the grid's columns).
        let col_keep = |x: f32| 1.0 - q(ramps[2].at((f64::from(x) + 0.5) / f64::from(s)));
        let mut b_all = 0.0f32;
        let mut b_ph = vec![0.0f32; drawn.len()];
        let mut x = gx0.floor();
        while x < rx1 {
            let ck = col_keep(x);
            b_all += over(x, x + 1.0, gx0, rx1) * ck;
            for (i, d) in drawn.iter().enumerate() {
                b_ph[i] += over(x, x + 1.0, gx0.max(d[0]), rx1.min(d[2])) * ck;
            }
            x += 1.0;
        }
        let ph_w: Vec<f32> = drawn.iter().map(|d| over(gx0, rx1, d[0], d[2])).collect();
        let (mut area, mut keep_sum) = (0.0f32, 0.0f32);
        for y in ry0 as u32..ry1 as u32 {
            let yf = y as f32;
            let d = (f64::from(yf) + 0.5) / f64::from(s);
            let a = (1.0 - q(ramps[0].at(d))) * (1.0 - q(ramps[1].at(f64::from(fh) / f64::from(s) - d)));
            let (mut cov_w, mut cov_b) = (0.0f32, 0.0f32);
            for (i, dr) in drawn.iter().enumerate() {
                let cy = over(yf, yf + 1.0, dr[1], dr[3]);
                cov_w += cy * ph_w[i];
                cov_b += cy * b_ph[i];
            }
            area += (rx1 - gx0) - cov_w;
            keep_sum += a * (b_all - cov_b);
        }
        // The strip of each photo nearest this bar, inside its column and the window (and, for the title bar's and the
        // filmstrip's, right of the dock's column), as deep as the band is long.
        let len = match b {
            Band::Top => TOP_LEN,
            Band::Bottom if l.is_show(b) => SHOW_LEN,
            Band::Bottom => FILM_LEN,
            Band::Side if l.is_show(b) => SHOW_LEN,
            Band::Side => l.side.map_or(0.0, |(_, len)| len),
        } * s;
        let mut weights = [0.0f32; TONE_PHOTOS];
        for (i, p) in t.photos.iter().enumerate().take(TONE_PHOTOS) {
            let dr = drawn[i];
            let (x0, x1, y0, y1) = match b {
                Band::Top => {
                    let y0 = dr[1].max(0.0);
                    (dr[0].max(sx).max(0.0), dr[2].min(fw), y0, (y0 + len).min(dr[3]).min(fh))
                }
                Band::Bottom => {
                    let y1 = dr[3].min(fh);
                    (dr[0].max(sx).max(0.0), dr[2].min(fw), (y1 - len).max(dr[1]).max(0.0), y1)
                }
                Band::Side => {
                    let x0 = dr[0].max(0.0);
                    (x0, (x0 + len).min(dr[2]).min(fw), dr[1].max(0.0), dr[3].min(fh))
                }
            };
            if x1 - x0 >= 1.0 && y1 - y0 >= 1.0 && p.rect[2] > 0.0 && p.rect[3] > 0.0 {
                let uv = [(x0 - p.rect[0]) / p.rect[2], (y0 - p.rect[1]) / p.rect[3], (x1 - p.rect[0]) / p.rect[2], (y1 - p.rect[1]) / p.rect[3]];
                strips[i][k] = Some((uv, ((x1 - x0) * p.px.0 as f32 / p.rect[2], (y1 - y0) * p.px.1 as f32 / p.rect[3])));
                weights[i] = (x1 - x0) * (y1 - y0);
            }
        }
        let total = (r[2] * r[3]) as f32;
        if area >= 0.5 && total > 0.0 && weights.iter().any(|w| *w > 0.0) {
            let k_mean = keep_sum / area;
            let g = [0, 1, 2].map(|c| t.stage[c] + (t.base[c] - t.stage[c]) * (1.0 - k_mean));
            fixes[k] = Some((area / total, g, weights));
        }
    }
    (fixes, strips)
}

/// The glass log (18 November 2026, item 6): WHY THE SIDE BAND WAS DRAWN AGAIN. The fields of its key (the picture
/// it blurs and the band) in which `scene` and `band` differ from the key it was last drawn with, by a short name
/// each; `no-key` when there is none (its first draw, or the key was let go: a new canvas, the band away, a picture
/// let go). Measuring only: it decides nothing.
pub(crate) fn side_key_misses(old: Option<&(SideScene, EdgeBand)>, scene: &SideScene, band: &EdgeBand) -> Vec<&'static str> {
    let Some((s, b)) = old else { return vec!["no-key"] };
    let mut why = Vec::new();
    match (&s.photo, &scene.photo) {
        (Some(a), Some(c)) => {
            for (name, differs) in [
                ("photo.image", a.image != c.image),
                ("photo.rect", a.rect != c.rect),
                ("photo.region", a.region != c.region),
                ("photo.clip", a.clip != c.clip),
            ] {
                if differs {
                    why.push(name);
                }
            }
        }
        (None, None) => {}
        _ => why.push("photo"),
    }
    for (name, differs) in [
        ("base", s.base != scene.base),
        ("stage", s.stage != scene.stage),
        ("stage_rect", s.stage_rect != scene.stage_rect),
        ("ramps", s.ramps != scene.ramps),
        ("band.rect", b.rect != band.rect),
        ("band.from", b.from != band.from),
        ("band.length", b.length != band.length),
        ("band.scale", b.scale != band.scale),
        ("band.sigma_edge", b.sigma_edge != band.sigma_edge),
        ("band.blur", b.blur != band.blur),
        ("band.shade_edge", b.shade_edge != band.shade_edge),
        ("band.shade", b.shade != band.shade),
        ("band.tone", b.tone != band.tone),
    ] {
        if differs {
            why.push(name);
        }
    }
    why
}

// ── The GPU side ─────────────────────────────────────────────────────────────────────────────────────────
struct Tex {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
}

fn make(device: &wgpu::Device, label: &str, size: (u32, u32), format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> Tex {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size.0.max(1), height: size.1.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    Tex { tex, view }
}

/// Makes `slot` at least `need` (rounded up to 64 px each way, never smaller than before) in `format`. True when
/// a new texture was made.
fn ensure(slot: &mut Option<Tex>, device: &wgpu::Device, label: &str, need: (u32, u32), format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> bool {
    if slot.as_ref().is_some_and(|t| t.tex.format() == format && t.tex.width() >= need.0 && t.tex.height() >= need.1) {
        return false;
    }
    let (ow, oh) = slot.as_ref().filter(|t| t.tex.format() == format).map_or((0, 0), |t| (t.tex.width(), t.tex.height()));
    let round = |v: u32| v.div_ceil(64) * 64;
    *slot = Some(make(device, label, (round(need.0).max(ow), round(need.1).max(oh)), format, usage));
    true
}

const FREE: u8 = 0;
const RECORDING: u8 = 1;
const MAPPING: u8 = 2;
const MAPPED: u8 = 3;
const FAILED: u8 = 4;
/// The means' read-back ring. A measurement deferred by a full ring is retried once a slot frees.
const READ_SLOTS: usize = 4;
/// Each band's mean at its own offset in a slot (a texture-to-buffer copy's offset alignment is kept easily).
const MEAN_STRIDE: u64 = 256;
/// B4: where each photo's three strips' means lie after the bands' (64 bytes apart: three `Rgba32Float` texels).
const NEAR_STRIDE: u64 = 64;

/// B4: what the strips' pass last read: the photos and, per photo, its three strips.
type NearKey = (Vec<Picture>, [[Option<Strip>; 3]; TONE_PHOTOS]);
/// One read-back slot's values: the bands' means, C2's residual, and per band each photo's strip's mean.
type ReadBack = (Vec<[f32; 4]>, f32, Vec<[[f32; 4]; TONE_PHOTOS]>);

struct ReadSlot {
    buf: wgpu::Buffer,
    state: Arc<AtomicU8>,
    /// The three bands' means, C2's residual (A7 batch 2), and (B4) the strips' means of the photo nearest each bar.
    wrote: [bool; 5],
    /// B4: each band's correction of its mean in the frame its mean was copied in ([`tone_geometry`]).
    fix: [Option<Fix>; 3],
    /// The frame (`EdgeGpu::frame_no`) whose means it holds.
    frame: u64,
}

/// What the window must be given after [`EdgeGpu::begin_frame`]: the bands' canvas when it is a new texture, and the
/// side band's canvas when it is a new texture (`Some(Some(_))`) or was let go (`Some(None)`: the window's image is
/// cleared, so the window does not keep it alive either).
#[derive(Default)]
pub(crate) struct Changed {
    pub canvas: Option<wgpu::Texture>,
    pub side: Option<Option<wgpu::Texture>>,
    /// Fix 1: the bottom show edge's canvas, likewise.
    pub show: Option<Option<wgpu::Texture>>,
    /// A7 batch 2: C2's overlay texture, likewise.
    pub c2: Option<Option<wgpu::Texture>>,
}

/// What the edge holds for the side band (the offscreen proof counts it, RULINGS-A3 row 3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SideHeld {
    /// Views of photos' and region tiles' own textures.
    pub views: usize,
    /// Uploaded CPU pictures.
    pub pics: usize,
    /// The last drawn picture's key (it holds the photo's and the tile's `Image`s).
    pub key: bool,
    /// The side band's canvas and composed picture.
    pub textures: usize,
    /// The side pass's own work textures (bytes).
    pub work_bytes: u64,
    /// Fix 5: the bottom show edge's canvas and composed picture, and its pass's work textures (bytes).
    pub show_textures: usize,
    pub show_work_bytes: u64,
}

/// What the edge did in one frame, for the log and the fallbacks.
#[derive(Clone, Debug, Default)]
pub(crate) struct EdgeFrame {
    /// Bands drawn (top and bottom by the marker, side before the frame: drawn or kept from an earlier frame).
    pub drawn: [bool; 3],
    /// The side band was drawn again this frame (its picture or tone changed).
    pub side_redrawn: bool,
    /// The bottom show edge was drawn again this frame.
    pub show_redrawn: bool,
    /// Each band's read rectangle (the frame copy for top and bottom, the composed picture for the side).
    pub reads: [Option<[u32; 4]>; 3],
    /// Main-thread time of the side band's composition, blur and submit (µs).
    pub side_us: f32,
    /// Fix 1: the same for the bottom show edge, when it was drawn again this frame (µs; 0 otherwise).
    pub show_us: f32,
    /// A marker or the side band failed: (why, structural).
    pub failed: Vec<(String, bool)>,
    /// The glass log (18 November 2026): C2's overlay pass and its measure's six passes ran this frame (so their
    /// timestamps, when given, were written), and why the side band was drawn again (with `EdgeGpu::explain` only).
    pub c2_overlay_drawn: bool,
    pub c2_measured: bool,
    pub side_miss: Vec<&'static str>,
    /// SOFTEDGE: both bars were drawn by the title bar's marker this frame (Efficient), and the last marker drew nothing
    /// of its own (its band was drawn by an earlier marker: no pass ran, so no timestamp was written).
    pub merged: bool,
    pub last_marker_empty: bool,
}

/// The soft edge's GPU objects, built when the edge can turn on, kept while the glass is on.
pub(crate) struct EdgeGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// The pass for the top and bottom bands, and a second one for the side band: each keeps atlases as large as
    /// the largest call it has seen in each direction, so one pass for both would keep the window's width by its
    /// height (the side band is narrow and tall, the others wide and short): 66 MB at 3840 x 2160 measured, against
    /// the two shapes' own.
    renderer: SoftEdgeRenderer,
    side_renderer: SoftEdgeRenderer,
    /// Fix 1 of the new look's review: the bottom show edge's pass (a band as wide as the window and 170 px deep: its
    /// own atlases, for the reason above), its canvas and its composed picture.
    show_renderer: SoftEdgeRenderer,
    composer: SceneComposer,
    canvas: Option<Tex>,
    side_canvas: Option<Tex>,
    side_src: Option<Tex>,
    show_canvas: Option<Tex>,
    show_src: Option<Tex>,
    copy: Option<Tex>,
    /// Counters bumped when the marker canvas, the side canvas or the show edge's canvas is a new texture (the window
    /// must be given the new `Image`; the hook must register the new marker).
    pub canvas_gen: u64,
    pub side_gen: u64,
    pub show_gen: u64,
    /// Bumped whenever the side canvas's pixels change (drawn again, made again or let go): the bottom show edge, whose
    /// picture holds the side band's image where the two meet, is drawn again then.
    side_ver: u64,
    show_key: Option<(ShowScene, EdgeBand, u64)>,
    /// Fix 5: since when the side band and the bottom show edge have not been drawn (None while drawn).
    side_idle: Option<Instant>,
    show_idle: Option<Instant>,
    /// Fix 5: texture allocations made for the side band and for the show edge (its canvas, its picture, its pass's
    /// work textures; one count per texture or growth), for the offscreen proof.
    pub allocs: [u64; 2],
    layout: Option<Layout>,
    pub tones: [Tone; 3],
    last_ease: Option<Instant>,
    pending: Option<Pending>,
    slots: Vec<ReadSlot>,
    open: Option<usize>,
    /// This frame wanted a slot and found all four busy. The first tick to free one consumes the wake-up.
    ring_full: bool,
    /// A visible band's mean could not be copied when its picture was drawn.
    owed: [bool; 3],
    readback_lost: bool,
    /// A3e (RULINGS-A3 row 4): what lay under the bands at the last read-back of the means.
    read_key: Option<UnderKey>,
    /// Frames whose means were read back, and device polls the edge made itself (the offscreen proof counts them).
    pub reads: u64,
    pub polls: u64,
    /// A3e (RULINGS-A3 row 6): frames begun, each band drawn in the last frame, and for a band that was not drawn in
    /// the frame before it came back, the frame it came back in: the first mean read back from that frame on is its
    /// tone at once (no ease from a tone of another photo); while a band stays shown its tone eases between photos.
    frame_no: u64,
    drawn_last: [bool; 3],
    fresh_since: [Option<u64>; 3],
    side_key: Option<(SideScene, EdgeBand)>,
    /// CPU pictures uploaded for the side band (the stand-in while a photo loads, a GIF's frame, the tests'), and
    /// views of the photos' and region tiles' own textures. A3e (RULINGS-A3 row 3): only those the side band's
    /// current picture is drawn from are held, and none while the side band is not drawn, so no photo or tile
    /// outlives the app's own caches through the edge.
    pics: Vec<(slint::Image, Tex)>,
    views: Vec<(wgpu::Texture, wgpu::TextureView)>,
    pub frame: EdgeFrame,
    /// The offscreen proof only (`platform-tests/stage_look.rs`): each band's frame copy, as the band read it, is
    /// also copied into a buffer the proof maps after the frame (its CPU reference reads exactly that picture).
    pub capture: bool,
    pub captured: Vec<(Band, [u32; 4], wgpu::Buffer, u32)>,
    /// Tests only (the review's window check, W2): the next side band or show edge pass records a GPU validation error
    /// (a copy past its canvas's edge), as a pass that cannot be drawn on some device would. Never set by the app.
    pub fail_next_pass: bool,
    /// A7 batch 2 (C2): the bar's weight w (its passes and the shown w the band's compose pass reads), the overlay's
    /// texture (from the title bar's bottom to 103 px, drawn before each frame from last frame's w and the tone), its
    /// generation, this frame's ease step, and the residual |target - w| last read back (a w still easing asks for
    /// frames, as a tone does).
    c2: C2Row,
    c2_overlay: Option<Tex>,
    pub c2_gen: u64,
    c2_k: f32,
    pub c2_resid: f32,
    /// Tests only: draw the edge exactly as before C2 (no weight measured, the compose pass without it, no overlay;
    /// the caller hides the overlay's slot), to compare with today's.
    pub c2_off: bool,
    /// B4: the photo the stage shows (`Dark`, `Fade` and `Whole`; [`set_tone_scene`](Self::set_tone_scene)), this frame's
    /// corrections of the bands' means, the strips' pass and what it last read (it runs only when that changes), and how
    /// many times it ran (the offscreen proof counts them: none on a frame where nothing changed).
    tone: Option<ToneScene>,
    fix_now: [Option<Fix>; 3],
    near: [NearMean; TONE_PHOTOS],
    near_key: Option<NearKey>,
    /// Each photo's pass ran this many times (the offscreen proof counts them).
    pub near_passes: u64,
    /// The glass log (18 November 2026): say why the side band is drawn again (`EdgeFrame::side_miss`); set only while
    /// the log's detail is on (Diagnostic logging), so nothing is compared otherwise.
    pub explain: bool,
    /// SOFTEDGE: the glass quality's step as the edge draws it ([`set_work`](Self::set_work)).
    work: EdgeWork,
}

impl EdgeGpu {
    /// Everything the edge draws with: the pass's pipelines and the side band's composer (compiled now, so no
    /// frame pays for them) and the read-back ring. The canvases are made on the first frame that needs them.
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> EdgeGpu {
        let mut renderer = SoftEdgeRenderer::new(device);
        renderer.prepare(CANVAS_FORMAT);
        let mut side_renderer = SoftEdgeRenderer::new(device);
        side_renderer.prepare(CANVAS_FORMAT);
        let mut show_renderer = SoftEdgeRenderer::new(device);
        show_renderer.prepare(CANVAS_FORMAT);
        let mut composer = SceneComposer::new(device);
        composer.prepare(CANVAS_FORMAT);
        let slots = (0..READ_SLOTS)
            .map(|_| ReadSlot {
                buf: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("falcon-soft-edge-means-read"),
                    size: MEAN_STRIDE * 5, // A7 batch 2: + C2's residual; B4: + the strips' means
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                state: Arc::new(AtomicU8::new(FREE)),
                wrote: [false; 5],
                fix: [None; 3],
                frame: 0,
            })
            .collect();
        let mut c2 = C2Row::new(device);
        c2.prepare(CANVAS_FORMAT);
        c2.reset(queue, 0.0);
        EdgeGpu {
            device: device.clone(),
            queue: queue.clone(),
            renderer,
            side_renderer,
            show_renderer,
            composer,
            canvas: None,
            side_canvas: None,
            side_src: None,
            show_canvas: None,
            show_src: None,
            copy: None,
            canvas_gen: 0,
            side_gen: 0,
            show_gen: 0,
            side_ver: 0,
            show_key: None,
            side_idle: None,
            show_idle: None,
            allocs: [0; 2],
            layout: None,
            tones: [Tone::default(); 3],
            last_ease: None,
            pending: None,
            slots,
            open: None,
            ring_full: false,
            owed: [false; 3],
            readback_lost: false,
            read_key: None,
            reads: 0,
            polls: 0,
            frame_no: 0,
            drawn_last: [false; 3],
            fresh_since: [None; 3],
            side_key: None,
            pics: Vec::new(),
            views: Vec::new(),
            frame: EdgeFrame::default(),
            capture: false,
            captured: Vec::new(),
            fail_next_pass: false,
            c2,
            c2_overlay: None,
            c2_gen: 0,
            c2_k: 1.0,
            c2_resid: 0.0,
            c2_off: false,
            explain: false,
            tone: None,
            fix_now: [None; 3],
            near: [NearMean::new(device), NearMean::new(device)],
            near_key: None,
            near_passes: 0,
            work: EdgeWork::Full,
        }
    }

    /// SOFTEDGE: the work the edge takes from the next frame (the glass quality's step): every pass's work, C2's measure,
    /// and whether one marker draws both bars. The side band and the show edge are drawn again at the new work.
    pub(crate) fn set_work(&mut self, work: EdgeWork) {
        if self.work == work {
            return;
        }
        self.work = work;
        for r in [&mut self.renderer, &mut self.side_renderer, &mut self.show_renderer] {
            r.set_work(work.work());
        }
        self.c2.set_half(work == EdgeWork::Efficient);
        self.side_key = None;
        self.show_key = None;
    }
    /// The glass log (18 November 2026): GPU timestamps for C2's passes this frame (`C2Row::set_stamps`: the measure at
    /// `.1`, `.1 + 1`, the overlay at `.1 + 2`, `.1 + 3`); None writes none. Set before every frame's
    /// [`begin_frame`](Self::begin_frame), so no frame writes into another frame's set.
    pub(crate) fn set_c2_stamps(&mut self, stamps: Option<(wgpu::QuerySet, u32)>) {
        self.c2.set_stamps(stamps);
    }

    /// The glass log: GPU timestamps for the composer's pass (the side band's or the show edge's picture), `.1` and
    /// `.1 + 1`; None writes none. The caller sets them just before a draw and takes them away after it.
    pub(crate) fn set_compose_stamps(&mut self, stamps: Option<(wgpu::QuerySet, u32)>) {
        self.composer.set_stamps(stamps);
    }

    /// A7 batch 2 (C2): the bar's measure at this frame's scale over this frame's width.
    fn c2_params(&self, l: &Layout) -> C2Params {
        C2Params { scale: l.scale, frame_w: l.frame.0, k: self.c2_k }
    }

    /// [`new`](Self::new) inside a validation scope (the review's window check, W2): a device on which any of the
    /// edge's pipelines cannot be made gives an error here, once, and no edge at all, instead of pipelines that
    /// fail every frame later.
    pub(crate) fn try_new(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<EdgeGpu, String> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let e = EdgeGpu::new(device, queue);
        match poll_ready(scope.pop()).flatten() {
            None => Ok(e),
            Some(err) => Err(format!("the soft edge's passes cannot be made on this device: {err}")),
        }
    }

    /// W2: a pass that will not be submitted does not leave this frame's read-back of its band waiting for a copy
    /// that never runs.
    fn abandon(&mut self, b: Band) {
        if let Some(i) = self.open {
            self.slots[i].wrote[b as usize] = false;
        }
    }

    fn submit(&self, command: wgpu::CommandBuffer) {
        falcon_gpu::submits::note(); // the glass log's submit count
        self.queue.submit([command]);
    }

    /// W2: the pass recorded into `enc` is submitted only when nothing in it raised a validation error (`scope`, pushed
    /// before it was recorded): a command buffer recorded with an error is dropped, never handed to the queue, and the
    /// band's read-back of this frame is let go. Err(why) otherwise.
    fn submit_checked(&mut self, scope: wgpu::ErrorScopeGuard, recorded: Result<wgpu::CommandBuffer, String>, b: Band, what: &str) -> Result<(), String> {
        let err = poll_ready(scope.pop()).flatten();
        match (recorded, err) {
            (Ok(cb), None) => {
                self.submit(cb);
                Ok(())
            }
            (r, err) => {
                self.abandon(b);
                Err(match (r, err) {
                    (_, Some(e)) => format!("a GPU error drawing {what}: {e}"),
                    (Err(why), None) => why,
                    (Ok(_), None) => unreachable!(),
                })
            }
        }
    }

    /// The marker texture (the top and bottom bands), once made.
    pub(crate) fn canvas_texture(&self) -> Option<&wgpu::Texture> {
        self.canvas.as_ref().map(|t| &t.tex)
    }

    /// The side band's composed picture (what it blurs), once made (the offscreen proof reads it).
    #[expect(dead_code, reason = "read only by the picture lane: falcon-platform-tests compiles this file into its stage_look rows")]
    pub(crate) fn side_source_texture(&self) -> Option<&wgpu::Texture> {
        self.side_src.as_ref().map(|t| &t.tex)
    }

    /// The pass's own textures' graphics memory (bytes).
    #[expect(dead_code, reason = "read only by the picture lane: falcon-platform-tests compiles this file into its stage_look rows")]
    pub(crate) fn pass_bytes(&self) -> u64 {
        self.renderer.texture_bytes() + self.side_renderer.texture_bytes() + self.show_renderer.texture_bytes()
    }

    /// The side band's texture, once made.
    pub(crate) fn side_texture(&self) -> Option<&wgpu::Texture> {
        self.side_canvas.as_ref().map(|t| &t.tex)
    }

    /// Fix 1: the bottom show edge's texture, and its composed picture (what it blurs), once made.
    pub(crate) fn show_texture(&self) -> Option<&wgpu::Texture> {
        self.show_canvas.as_ref().map(|t| &t.tex)
    }

    #[expect(dead_code, reason = "read only by the picture lane: falcon-platform-tests compiles this file into its stage_look rows")]
    pub(crate) fn show_source_texture(&self) -> Option<&wgpu::Texture> {
        self.show_src.as_ref().map(|t| &t.tex)
    }

    #[expect(dead_code, reason = "read only by the picture lane: falcon-platform-tests compiles this file into its stage_look rows")]
    pub(crate) fn layout(&self) -> Option<Layout> {
        self.layout
    }

    fn ease_elapsed(&self, now: Instant) -> Duration {
        self.last_ease.map_or(Duration::ZERO, |t| now.saturating_duration_since(t))
    }

    /// Graphics memory the edge holds now (bytes): its canvases, the frame copy, the composed picture and the
    /// pass's atlases are not counted here (the pass keeps its own; see the proof's measure).
    #[expect(dead_code, reason = "read only by the picture lane: falcon-platform-tests compiles this file into its stage_look rows")]
    pub(crate) fn texture_bytes(&self) -> u64 {
        [&self.canvas, &self.side_canvas, &self.side_src, &self.show_canvas, &self.show_src, &self.copy]
            .iter()
            .filter_map(|t| t.as_ref())
            .map(|t| u64::from(t.tex.width()) * u64::from(t.tex.height()) * 4)
            .sum()
    }

    /// B4: the photo the stage shows this frame ([`tone_scene`]), set before [`begin_frame`](Self::begin_frame).
    pub(crate) fn set_tone_scene(&mut self, t: Option<ToneScene>) {
        self.tone = t;
    }

    /// B4, in [`begin`](Self::begin): this frame's corrections, and the strips' means drawn again when a photo or a strip
    /// changed (one pass a photo, in one submit; read back with the bands' means).
    fn tone_frame(&mut self, l: &Layout) {
        let Some(t) = self.tone.clone() else {
            self.fix_now = [None; 3];
            self.near_key = None;
            return;
        };
        let (fix, strips) = tone_geometry(l, &t);
        self.fix_now = fix;
        if strips.iter().flatten().all(Option::is_none) {
            self.fix_now = [None; 3];
            self.near_key = None;
            return;
        }
        let key = (t.photos.iter().map(|p| p.image.clone()).collect::<Vec<_>>(), strips);
        if self.near_key.as_ref() == Some(&key) {
            return;
        }
        self.near_key = None;
        let mut views = Vec::new();
        for p in t.photos.iter().take(TONE_PHOTOS) {
            match self.view_of(&p.image.0) {
                Ok(v) => views.push(v),
                // A photo that cannot be read leaves the tone as the mean says.
                Err(_) => {
                    self.fix_now = [None; 3];
                    return;
                }
            }
        }
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut enc = falcon_gpu::submits::encoder(&self.device, &wgpu::CommandEncoderDescriptor { label: Some("soft-edge-near") });
        let mut ok = true;
        for (i, v) in views.iter().enumerate() {
            ok &= self.near[i].encode(&self.queue, &mut enc, v, &strips[i]).is_ok();
        }
        self.submit(enc.finish());
        let err = poll_ready(scope.pop()).flatten();
        if ok && err.is_none() {
            self.near_key = Some(key);
            self.near_passes += views.len() as u64;
        } else {
            // A strip that cannot be read leaves the tone as the mean says (never the edge off for it).
            self.fix_now = [None; 3];
        }
    }

    /// Before Slint renders a frame: its layout (None = the edge is off this frame), the tones eased to `now`,
    /// the marker canvas made or grown to hold both bands, and a read-back slot opened for the means if available. A frame with no
    /// side band (the grid closed, fullscreen, the edge off) lets go of everything the side band held. `under`: what
    /// lies under the bands ([`under_key`]); [`wants_read`](Self::wants_read) decides when to look for a free slot.
    /// Returns what the window must be given.
    pub(crate) fn begin_frame(&mut self, layout: Option<Layout>, under: Option<UnderKey>, now: Instant) -> Changed {
        let (cg, sg, wg, c2g) = (self.canvas_gen, self.side_gen, self.show_gen, self.c2_gen);
        self.begin(layout, under, now);
        Changed {
            canvas: (self.canvas_gen != cg).then(|| self.canvas_texture().cloned()).flatten(),
            side: (self.side_gen != sg).then(|| self.side_texture().cloned()),
            show: (self.show_gen != wg).then(|| self.show_texture().cloned()),
            c2: (self.c2_gen != c2g).then(|| self.c2_overlay.as_ref().map(|t| t.tex.clone())),
        }
    }

    /// A7 batch 2 (C2): the overlay's texture (the tests read it back).
    #[expect(dead_code, reason = "read only by the picture lane: falcon-platform-tests compiles this file into its stage_look rows")]
    pub(crate) fn c2_overlay_texture(&self) -> Option<&wgpu::Texture> {
        self.c2_overlay.as_ref().map(|t| &t.tex)
    }

    /// A7 batch 2 (C2): the bar's weight (the tests read the shown w and the target back).
    #[expect(dead_code, reason = "read only by the picture lane: falcon-platform-tests compiles this file into its stage_look rows")]
    pub(crate) fn c2_row(&self) -> &C2Row {
        &self.c2
    }

    /// Tests only: the bar's weight's passes, to time them.
    #[expect(dead_code, reason = "read only by the picture lane: falcon-platform-tests compiles this file into its stage_look rows")]
    pub(crate) fn c2_row_mut(&mut self) -> &mut C2Row {
        &mut self.c2
    }

    /// A7 batch 2 (C2), before the frame: the band's compose reads last frame's w; the overlay from the title bar's
    /// bottom to 103 px is drawn from that same w and the title bar's tone now (its own submit), so the band and the
    /// overlay agree and no seam shows at the split. Off (the edge off, the band not drawn): the overlay let go.
    fn c2_begin(&mut self, l: Option<&Layout>) {
        let Some((l, r)) = l.filter(|_| !self.c2_off).and_then(|l| l.c2_rect().map(|r| (l, r))) else {
            self.renderer.set_c2(None);
            self.c2_resid = 0.0;
            if self.c2_overlay.take().is_some() {
                self.c2_gen += 1;
            }
            return;
        };
        let p = self.c2_params(l);
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        if ensure(&mut self.c2_overlay, &self.device, "falcon-soft-edge-c2-overlay", (r[2], r[3].max(1)), CANVAS_FORMAT, usage) {
            self.c2_gen += 1;
        }
        self.renderer.set_c2(Some(C2Compose { view: self.c2.shown_view().clone(), scale: l.scale, split_rows: r[1], cells: p.cells() }));
        let ov = C2Overlay { first_row: r[1], rows: r[3], shade_edge: SHADE, length: TOP_LEN, tone: self.tones[Band::Top as usize].cur };
        // The glass log: the overlay's pass runs only for a band of at least one row (`C2Row::encode_overlay`).
        self.frame.c2_overlay_drawn = ov.rows > 0;
        let tex = self.c2_overlay.as_ref().expect("made above").tex.clone();
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut enc = falcon_gpu::submits::encoder(&self.device, &wgpu::CommandEncoderDescriptor { label: Some("soft-edge-c2-overlay") });
        let rec = self.c2.encode_overlay(&self.queue, &mut enc, &tex, &p, &ov);
        self.submit(enc.finish());
        let err = poll_ready(scope.pop()).flatten();
        if let Err(e) = rec {
            self.fail(format!("C2's overlay: {e:#}"), false);
        } else if let Some(e) = err {
            self.fail(format!("C2's overlay: a GPU error: {e}"), false);
        }
    }

    /// Keeps only the views and uploads of the photos and tiles the side band's and the show edge's current pictures
    /// are drawn from (RULINGS-A3 row 3: none outlives the app's own caches through the edge).
    fn keep_used_pictures(&mut self) {
        let mut used: Vec<slint::Image> = Vec::new();
        let photos = self.side_key.iter().flat_map(|(s, _)| s.photo.iter()).chain(self.show_key.iter().flat_map(|(s, _, _)| s.photo.iter().chain(s.photo_b.iter())));
        for p in photos {
            used.push(p.image.0.clone());
            if let Some((r, _)) = &p.region {
                used.push(r.0.clone());
            }
        }
        if let Some(t) = self.tone.as_ref().filter(|_| self.near_key.is_some()) {
            used.extend(t.photos.iter().map(|p| p.image.0.clone()));
        }
        let used_tex: Vec<wgpu::Texture> = used.iter().filter_map(|i| i.to_wgpu_29_texture()).collect();
        self.views.retain(|(t, _)| used_tex.contains(t));
        self.pics.retain(|(k, _)| used.contains(k));
    }

    /// Lets go of everything the side band holds: the photos' and tiles' views and uploads (those the show edge's
    /// picture still uses stay), the last picture's key, its canvas and composed picture, and its pass's work textures
    /// (made again when it is next drawn).
    fn release_side(&mut self) {
        self.side_key = None;
        self.keep_used_pictures();
        self.side_src = None;
        if self.side_canvas.take().is_some() {
            self.side_gen += 1;
            self.side_ver += 1;
        }
        self.side_renderer.release_work();
    }

    /// Fix 1: the same for the bottom show edge.
    fn release_show(&mut self) {
        self.show_key = None;
        self.keep_used_pictures();
        self.show_src = None;
        if self.show_canvas.take().is_some() {
            self.show_gen += 1;
        }
        self.show_renderer.release_work();
    }

    /// What the edge holds for the side band now.
    #[expect(dead_code, reason = "read only by the picture lane: falcon-platform-tests compiles this file into its stage_look rows")]
    pub(crate) fn side_held(&self) -> SideHeld {
        SideHeld {
            views: self.views.len(),
            pics: self.pics.len(),
            key: self.side_key.is_some(),
            textures: usize::from(self.side_canvas.is_some()) + usize::from(self.side_src.is_some()),
            work_bytes: self.side_renderer.work_bytes(),
            show_textures: usize::from(self.show_canvas.is_some()) + usize::from(self.show_src.is_some()),
            show_work_bytes: self.show_renderer.work_bytes(),
        }
    }

    /// Look for a slot when a measurement is owed, a band has returned, a tone is easing, or the content has changed.
    /// With the app's GPU photos [`UnderKey`] differs every frame. The caller uses the same decision for its timestamps.
    pub(crate) fn wants_read(&self, under: &UnderKey) -> bool {
        self.owed.contains(&true) || self.easing() || self.fresh_since.iter().any(Option::is_some) || self.read_key.as_ref() != Some(under)
    }

    fn begin(&mut self, layout: Option<Layout>, under: Option<UnderKey>, now: Instant) {
        self.frame = EdgeFrame::default();
        self.frame_no += 1;
        self.ring_full = false;
        for b in BANDS {
            let drawn_now = layout.and_then(|l| l.rect(b)).is_some();
            if !drawn_now {
                self.owed[b as usize] = false;
                self.fresh_since[b as usize] = None;
            } else if !self.drawn_last[b as usize] && self.fresh_since[b as usize].is_none() {
                self.fresh_since[b as usize] = Some(self.frame_no);
            }
        }
        self.pending = None;
        self.layout = layout;
        let dt = self.ease_elapsed(now);
        self.last_ease = Some(now);
        for t in &mut self.tones {
            t.cur = ease(t.cur, t.target, dt);
        }
        // A7 batch 2 (C2): w eases with the tone's time constant; a title bar band that has just come back takes its
        // first measure at once (as its tone does).
        let step = dt.min(TONE_STEP_MAX).as_secs_f32();
        self.c2_k = if self.fresh_since[Band::Top as usize].is_some() { 1.0 } else { 1.0 - (-step / (TONE_EASE.as_secs_f32() / 3.0)).exp() };
        // Fix 5 of the review: a band not drawn lets go of the photo it was drawn from at once; its own textures are kept
        // for `KEEP_WORK` while its show handle can bring it back, and let go at once when it cannot.
        if layout.and_then(|l| l.rect(Band::Side)).is_some() {
            self.side_idle = None;
        } else {
            self.side_key = None;
            self.keep_used_pictures();
            let can_come_up = layout.is_some_and(|l| l.side.is_none());
            let since = *self.side_idle.get_or_insert(now);
            if !can_come_up || now.saturating_duration_since(since) >= KEEP_WORK {
                self.release_side();
            }
        }
        let show_rect = layout.filter(|l| l.is_show(Band::Bottom)).and_then(|l| l.rect(Band::Bottom));
        if show_rect.is_some() {
            self.show_idle = None;
        } else {
            self.show_key = None;
            self.keep_used_pictures();
            let can_come_up = layout.is_some_and(|l| !l.bottom);
            let since = *self.show_idle.get_or_insert(now);
            if !can_come_up || now.saturating_duration_since(since) >= KEEP_WORK {
                self.release_show();
            }
        }
        let Some(l) = layout else {
            self.c2_begin(None);
            self.fix_now = [None; 3];
            self.near_key = None;
            return;
        };
        self.tone_frame(&l);
        // COPY_SRC: the offscreen proof reads the bands back.
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        if ensure(&mut self.canvas, &self.device, "falcon-soft-edge-canvas", l.canvas_need(), CANVAS_FORMAT, usage) {
            self.canvas_gen += 1;
        }
        if let Some(r) = l.rect(Band::Side) {
            if ensure(&mut self.side_canvas, &self.device, "falcon-soft-edge-side", (r[2], r[3]), CANVAS_FORMAT, usage) {
                self.allocs[0] += 1;
                self.side_gen += 1;
                self.side_ver += 1;
                self.side_key = None;
            }
        }
        if let Some(r) = show_rect {
            if ensure(&mut self.show_canvas, &self.device, "falcon-soft-edge-show", (r[2], r[3]), CANVAS_FORMAT, usage) {
                self.allocs[1] += 1;
                self.show_gen += 1;
                self.show_key = None;
            }
        }
        self.c2_begin(Some(&l));
        let want = under.as_ref().is_some_and(|u| self.wants_read(u));
        if want && self.open.is_none() && !self.readback_lost {
            if let Some(i) = self.slots.iter().position(|s| s.state.load(Ordering::Acquire) == FREE) {
                self.slots[i].state.store(RECORDING, Ordering::Release);
                self.slots[i].wrote = [false; 5];
                self.slots[i].fix = [None; 3];
                self.slots[i].frame = self.frame_no;
                self.open = Some(i);
                self.read_key = under;
                self.reads += 1;
            } else {
                self.ring_full = true;
            }
        }
    }

    fn fail(&mut self, why: String, structural: bool) {
        self.frame.failed.push((why, structural));
    }

    /// `at`: the band's texel in its renderer's means texture (its place in that encode's bands: 0 when it was drawn alone).
    fn copy_mean(&mut self, enc: &mut wgpu::CommandEncoder, b: Band, at: u32) {
        let Some(i) = self.open else {
            if self.ring_full {
                self.owed[b as usize] = true;
            }
            return;
        };
        let show = b == Band::Bottom && self.layout.is_some_and(|l| l.is_show(b));
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: if b == Band::Side {
                    self.side_renderer.means_texture()
                } else if show {
                    self.show_renderer.means_texture()
                } else {
                    self.renderer.means_texture()
                },
                mip_level: 0,
                origin: wgpu::Origin3d { x: at, y: 0, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.slots[i].buf,
                layout: wgpu::TexelCopyBufferLayout { offset: b as u64 * MEAN_STRIDE, bytes_per_row: None, rows_per_image: None },
            },
            wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        );
        self.slots[i].wrote[b as usize] = true;
        self.owed[b as usize] = false;
        self.copy_near(enc, i, b);
    }

    /// B4: the band's correction, and the strips' means beside it (once a slot), for the tone.
    fn copy_near(&mut self, enc: &mut wgpu::CommandEncoder, i: usize, b: Band) {
        self.slots[i].fix[b as usize] = self.fix_now[b as usize];
        if self.fix_now[b as usize].is_some() && self.near_key.is_some() && !self.slots[i].wrote[4] {
            for (k, n) in self.near.iter().enumerate() {
                enc.copy_texture_to_buffer(
                    n.texture().as_image_copy(),
                    wgpu::TexelCopyBufferInfo {
                        buffer: &self.slots[i].buf,
                        layout: wgpu::TexelCopyBufferLayout { offset: 4 * MEAN_STRIDE + NEAR_STRIDE * k as u64, bytes_per_row: None, rows_per_image: None },
                    },
                    wgpu::Extent3d { width: 3, height: 1, depth_or_array_layers: 1 },
                );
            }
            self.slots[i].wrote[4] = true;
        }
    }

    /// The renderer reached one of the two band images (`req.marker` is [`canvas_texture`](Self::canvas_texture)):
    /// which band it is (by its part of the canvas), and the part of the frame it reads. None = not drawn this
    /// frame (with the reason in this frame's record).
    pub(crate) fn reads(&mut self, req: &BackdropRequest<'_>) -> Option<[f32; 4]> {
        self.pending = None;
        let Some(l) = self.layout else {
            self.fail("a band image was drawn in a frame with the edge off".into(), false);
            return None;
        };
        let Some(b) = [Band::Top, Band::Bottom].into_iter().find(|b| l.marker(*b) && l.clip(*b) == Some(req.source_clip)) else {
            self.fail(format!("a band image showed {:?}, which no band holds", req.source_clip), false);
            return None;
        };
        if req.in_layer {
            self.fail("a band lies inside a Slint layer (it would go stale)".into(), true);
            return None;
        }
        let frame = (req.target.width(), req.target.height());
        let rect = l.rect(b)?;
        let off = |a: f32, b: u32| (a - b as f32).abs() > 0.5;
        if frame != l.frame || off(req.rect[0], rect[0]) || off(req.rect[1], rect[1]) || off(req.rect[2], rect[2]) || off(req.rect[3], rect[3]) {
            self.fail(format!("Slint drew a band at {:?} in a {frame:?} frame, not at {rect:?} in {:?}", req.rect, l.frame), false);
            return None;
        }
        // SOFTEDGE: at Efficient the filmstrip's band was drawn by the title bar's marker in this frame. This marker reads
        // only its own rectangle (nothing has been drawn there since that marker's flush, so the renderer does not flush
        // again) and draws nothing.
        if self.work.marker_bands(&l, b).is_empty() && self.frame.merged {
            self.pending = Some(Pending::Drawn);
            return Some(rect.map(|v| v as f32));
        }
        let work = self.work.work();
        let accepted = |e: &mut EdgeGpu, b: Band| -> Option<(Band, EdgeBand, [u32; 4])> {
            let band = l.band(b, e.tones[b as usize].cur)?;
            match soft_edge::band_read_rect_with(&band, frame, &work) {
                Ok(Some(r)) => Some((b, band, r)),
                Ok(None) => None,
                Err(err) => {
                    e.fail(format!("{err:#}"), false);
                    None
                }
            }
        };
        let mine = accepted(self, b)?;
        // SOFTEDGE: at Efficient the title bar's marker draws the filmstrip's band too, from the same hand-over: it reads
        // both parts of the frame (the renderer flushes for anything drawn in either).
        if self.work.marker_bands(&l, b).len() == 2 {
            if let Some(other) = accepted(self, Band::Bottom) {
                let (r0, r1) = (mine.2, other.2);
                let (x0, y0) = (r0[0].min(r1[0]), r0[1].min(r1[1]));
                let (x1, y1) = ((r0[0] + r0[2]).max(r1[0] + r1[2]), (r0[1] + r0[3]).max(r1[1] + r1[3]));
                self.pending = Some(Pending::Both([mine, other]));
                return Some([x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32]);
            }
        }
        self.pending = Some(Pending::One(mine.0, mine.1, mine.2));
        Some(mine.2.map(|v| v as f32))
    }

    /// Records the band (at Efficient, both bars) the last [`reads`](Self::reads) accepted: each band's part of the frame
    /// copied (one under the other in the copy), the bands drawn into their parts of the canvas in one encode, their
    /// means copied for the read-back. A marker whose band was already drawn this frame records nothing (an empty
    /// command buffer: the renderer still shows its image). `stamp`: the GPU timestamps' set and the first of two
    /// indices.
    pub(crate) fn encode(&mut self, req: &BackdropRequest<'_>, stamp: Option<(&wgpu::QuerySet, u32)>) -> Result<wgpu::CommandBuffer, String> {
        let pending = self.pending.take().ok_or("no band was accepted")?;
        self.frame.last_marker_empty = false;
        let bands: Vec<(Band, EdgeBand, [u32; 4])> = match pending {
            Pending::One(b, band, read) => vec![(b, band, read)],
            Pending::Both(two) => two.to_vec(),
            Pending::Drawn => {
                self.frame.last_marker_empty = true;
                let enc = falcon_gpu::submits::encoder(&self.device, &wgpu::CommandEncoderDescriptor { label: Some("soft-edge-band-drawn") });
                return Ok(enc.finish());
            }
        };
        let l = self.layout.ok_or("no layout")?;
        if self.canvas.as_ref().is_none_or(|c| &c.tex != req.marker) {
            return Err("the band image shows another texture than this frame's canvas".into());
        }
        if req.target.sample_count() != 1 || req.target.dimension() != wgpu::TextureDimension::D2 {
            return Err(format!("the frame cannot be copied (sample count {}, {:?})", req.target.sample_count(), req.target.dimension()));
        }
        // Each band's part of the frame, one under the other in the copy (texel (0, y) holds the part's top-left corner).
        let mut at_y = 0u32;
        let places: Vec<u32> = bands
            .iter()
            .map(|(_, _, r)| {
                let y = at_y;
                at_y += r[3];
                y
            })
            .collect();
        let need = (bands.iter().map(|(_, _, r)| r[2]).max().unwrap_or(1), at_y.max(1));
        let format = req.target.format().remove_srgb_suffix();
        // COPY_SRC: the offscreen proof reads the copy back (`capture`).
        ensure(&mut self.copy, &self.device, "falcon-soft-edge-frame-copy", need, format, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC);
        let mut enc = falcon_gpu::submits::encoder(&self.device, &wgpu::CommandEncoderDescriptor { label: Some("soft-edge-band") });
        let copy = self.copy.as_ref().expect("made above");
        for ((b, _, read), y) in bands.iter().zip(&places) {
            enc.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo { texture: req.target, mip_level: 0, origin: wgpu::Origin3d { x: read[0], y: read[1], z: 0 }, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyTextureInfo { texture: &copy.tex, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: *y, z: 0 }, aspect: wgpu::TextureAspect::All },
                wgpu::Extent3d { width: read[2], height: read[3], depth_or_array_layers: 1 },
            );
            if self.capture {
                let row = (read[2] * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
                let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("falcon-soft-edge-capture"),
                    size: u64::from(row) * u64::from(read[3]),
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                });
                enc.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo { texture: &copy.tex, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: *y, z: 0 }, aspect: wgpu::TextureAspect::All },
                    wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
                    wgpu::Extent3d { width: read[2], height: read[3], depth_or_array_layers: 1 },
                );
                self.captured.push((*b, *read, buf, row));
            }
        }
        let canvas = self.canvas.as_ref().expect("checked above");
        let parts: Vec<EdgePart> = bands
            .iter()
            .zip(&places)
            .map(|((b, band, read), y)| {
                let canvas_y = l.clip(*b).map_or(0, |c| c[1]);
                EdgePart { band: *band, frame_rect: *read, texel: [0, *y], origin: [0, band.rect[1] as i32 - canvas_y] }
            })
            .collect();
        let tgt = EdgeTarget { view: &canvas.view, format: CANVAS_FORMAT, size: (canvas.tex.width(), canvas.tex.height()), origin: [0, 0] };
        self.renderer
            .encode_parts(&self.queue, &mut enc, &copy.view, (copy.tex.width(), copy.tex.height()), &parts, &tgt, stamp)
            .map_err(|e| format!("{e:#}"))?;
        // A7 batch 2 (C2): the bar's measure from this same copy, after the compose (which read last frame's w). The title
        // bar's part is always the copy's first (texel (0, 0)).
        if let Some(read) = bands.iter().find(|(b, _, _)| *b == Band::Top).map(|(_, _, r)| *r) {
            if l.c2_rect().is_some() && !self.c2_off {
                let p = self.c2_params(&l);
                let src_r = [read[0] as i32, read[1] as i32, read[2] as i32, read[3] as i32];
                self.c2.encode(&self.queue, &mut enc, &copy.view, src_r, &p).map_err(|e| format!("C2: {e:#}"))?;
                self.frame.c2_measured = true;
                if let Some(i) = self.open {
                    enc.copy_texture_to_buffer(
                        self.c2.resid_texture().as_image_copy(),
                        wgpu::TexelCopyBufferInfo {
                            buffer: &self.slots[i].buf,
                            layout: wgpu::TexelCopyBufferLayout { offset: 3 * MEAN_STRIDE, bytes_per_row: None, rows_per_image: None },
                        },
                        wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                    );
                    self.slots[i].wrote[3] = true;
                }
            }
        }
        for (k, (b, _, read)) in bands.iter().enumerate() {
            self.copy_mean(&mut enc, *b, k as u32);
            self.frame.drawn[*b as usize] = true;
            self.frame.reads[*b as usize] = Some(*read);
        }
        self.frame.merged |= bands.len() == 2;
        Ok(enc.finish())
    }

    fn view_of(&mut self, img: &slint::Image) -> Result<wgpu::TextureView, String> {
        if let Some(t) = img.to_wgpu_29_texture() {
            if let Some((_, v)) = self.views.iter().find(|(k, _)| *k == t) {
                return Ok(v.clone());
            }
            let v = t.create_view(&Default::default());
            self.views.push((t, v.clone()));
            return Ok(v);
        }
        if let Some((_, t)) = self.pics.iter().find(|(k, _)| k == img) {
            return Ok(t.view.clone());
        }
        let px = img.to_rgba8().ok_or("a picture with no pixels")?;
        let (w, h) = (px.width(), px.height());
        let limit = self.device.limits().max_texture_dimension_2d;
        if w == 0 || h == 0 || w > limit || h > limit {
            return Err(format!("a {w}x{h} picture this device cannot hold"));
        }
        let t = make(&self.device, "falcon-soft-edge-picture", (w, h), wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &t.tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            px.as_bytes(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let v = t.view.clone();
        self.pics.push((img.clone(), t));
        Ok(v)
    }

    /// Before Slint renders: the side band drawn into its own texture from `scene` (when the dock is open and
    /// its picture or tone changed since it was last drawn), and submitted. Ok(true) when drawn now.
    pub(crate) fn draw_side(&mut self, scene: &SideScene, stamp: Option<(&wgpu::QuerySet, u32)>) -> Result<bool, String> {
        let t0 = (self.explain || stamp.is_some()).then(Instant::now);
        let Some(l) = self.layout else { return Ok(false) };
        let Some(band) = l.band(Band::Side, self.tones[Band::Side as usize].cur) else { return Ok(false) };
        let read = soft_edge::band_read_rect_with(&band, l.frame, &self.work.work()).map_err(|e| format!("{e:#}"))?.ok_or("the side band reads nothing")?;
        self.frame.drawn[Band::Side as usize] = true;
        self.frame.reads[Band::Side as usize] = Some(read);
        if self.explain && !self.side_key.as_ref().is_some_and(|(s, b)| s == scene && *b == band) {
            self.frame.side_miss = side_key_misses(self.side_key.as_ref(), scene, &band);
        }
        if self.side_key.as_ref().is_some_and(|(s, b)| s == scene && *b == band) {
            // The last blur left its mean on the GPU. Both a returning band and an owed read can use it directly.
            if self.open.is_some() && (self.fresh_since[Band::Side as usize].is_some() || self.owed[Band::Side as usize]) {
                let mut enc = falcon_gpu::submits::encoder(&self.device, &wgpu::CommandEncoderDescriptor { label: Some("soft-edge-side-mean") });
                self.copy_mean(&mut enc, Band::Side, 0);
                self.submit(enc.finish());
            }
            return Ok(false);
        }
        // COPY_SRC: the offscreen proof reads the bands back.
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        if ensure(&mut self.side_src, &self.device, "falcon-soft-edge-side-picture", (read[2], read[3]), CANVAS_FORMAT, usage) {
            self.allocs[0] += 1;
        }
        let work_before = self.side_renderer.work_bytes();
        let photo = match &scene.photo {
            Some(p) => {
                let view = self.view_of(&p.image.0)?;
                let region = match &p.region {
                    Some((img, r)) => Some((self.view_of(&img.0)?, *r)),
                    None => None,
                };
                Some((view, p.rect, region, p.clip))
            }
            None => None,
        };
        let src = SceneSource {
            photo: photo.as_ref().map(|(v, rect, region, clip)| ScenePhoto {
                view: v,
                rect: *rect,
                region: region.as_ref().map(|(rv, rr)| (rv, *rr)),
                clip: *clip,
            }),
            photo_b: None,
            overlay: None,
            base: scene.base,
            stage: scene.stage,
            stage_rect: scene.stage_rect,
            ramps: scene.ramps,
            scale: scene.scale,
            frame_h: scene.frame_h,
        };
        // W2 (the review's window check): recorded inside a validation scope and submitted only when clean.
        self.side_key = None;
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut enc = falcon_gpu::submits::encoder(&self.device, &wgpu::CommandEncoderDescriptor { label: Some("soft-edge-side") });
        let recorded = (|| -> Result<(), String> {
            let pic = self.side_src.as_ref().expect("made above");
            let canvas = self.side_canvas.as_ref().ok_or("no side canvas")?;
            self.composer
                .encode(&self.queue, &mut enc, &src, &pic.view, CANVAS_FORMAT, (pic.tex.width(), pic.tex.height()), read)
                .map_err(|e| format!("{e:#}"))?;
            let esrc = EdgeSource { view: &pic.view, size: (pic.tex.width(), pic.tex.height()), frame_rect: read };
            let tgt = EdgeTarget { view: &canvas.view, format: CANVAS_FORMAT, size: (canvas.tex.width(), canvas.tex.height()), origin: [0, 0] };
            self.side_renderer.encode(&self.queue, &mut enc, &esrc, &[band], &tgt, stamp).map_err(|e| format!("{e:#}"))?;
            if std::mem::take(&mut self.fail_next_pass) {
                enc.copy_texture_to_texture(canvas.tex.as_image_copy(), canvas.tex.as_image_copy(), wgpu::Extent3d { width: canvas.tex.width() + 1, height: 1, depth_or_array_layers: 1 });
            }
            Ok(())
        })();
        if recorded.is_ok() {
            self.copy_mean(&mut enc, Band::Side, 0);
        }
        if self.side_renderer.work_bytes() > work_before {
            self.allocs[0] += 1;
        }
        self.submit_checked(scope, recorded.map(|_| enc.finish()), Band::Side, "the side band")?;
        self.side_key = Some((scene.clone(), band));
        // Only what this picture (and the show edge's) is drawn from is held (RULINGS-A3 row 3).
        self.keep_used_pictures();
        self.side_ver += 1;
        self.frame.side_redrawn = true;
        self.frame.side_us = t0.map_or(0.0, |t| t.elapsed().as_secs_f32() * 1e6);
        Ok(true)
    }

    /// Fix 1 of the new look's review: before Slint renders, the bottom show edge drawn into its own texture from
    /// `scene` (the photo's own texture, Compare's halves, and the side band's image where the two meet), when its
    /// picture, its tone or the side band's image changed since it was last drawn; submitted. The window shows it in
    /// the stage straight after the photo, before the stage's controls. Ok(true) when drawn now.
    pub(crate) fn draw_show(&mut self, scene: &ShowScene, stamp: Option<(&wgpu::QuerySet, u32)>) -> Result<bool, String> {
        let t0 = (self.explain || stamp.is_some()).then(Instant::now);
        let Some(l) = self.layout else { return Ok(false) };
        if !l.is_show(Band::Bottom) {
            return Ok(false);
        }
        let Some(band) = l.band(Band::Bottom, self.tones[Band::Bottom as usize].cur) else { return Ok(false) };
        let read = soft_edge::band_read_rect_with(&band, l.frame, &self.work.work()).map_err(|e| format!("{e:#}"))?.ok_or("the show edge reads nothing")?;
        self.frame.drawn[Band::Bottom as usize] = true;
        self.frame.reads[Band::Bottom as usize] = Some(read);
        // The side band's image is part of the picture only where it is drawn in this frame.
        let side_drawn = l.rect(Band::Side).is_some() && self.side_canvas.is_some();
        let ver = if side_drawn && scene.side_alpha.is_some() { self.side_ver } else { 0 };
        if self.show_key.as_ref().is_some_and(|(s, b, v)| s == scene && *b == band && *v == ver) {
            // Like the side band, the show edge can reuse its last blur's mean.
            if self.open.is_some() && (self.fresh_since[Band::Bottom as usize].is_some() || self.owed[Band::Bottom as usize]) {
                let mut enc = falcon_gpu::submits::encoder(&self.device, &wgpu::CommandEncoderDescriptor { label: Some("soft-edge-show-mean") });
                self.copy_mean(&mut enc, Band::Bottom, 0);
                self.submit(enc.finish());
            }
            return Ok(false);
        }
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        if ensure(&mut self.show_src, &self.device, "falcon-soft-edge-show-picture", (read[2], read[3]), CANVAS_FORMAT, usage) {
            self.allocs[1] += 1;
        }
        let work_before = self.show_renderer.work_bytes();
        let mut photos: [Option<Drawn>; 2] = [None, None];
        for (slot, p) in photos.iter_mut().zip([&scene.photo, &scene.photo_b]) {
            if let Some(p) = p {
                let view = self.view_of(&p.image.0)?;
                let region = match &p.region {
                    Some((img, r)) => Some((self.view_of(&img.0)?, *r)),
                    None => None,
                };
                *slot = Some((view, p.rect, region, p.clip));
            }
        }
        let side_view = self.side_canvas.as_ref().filter(|_| ver != 0).map(|t| t.view.clone());
        let side_rect = l.rect(Band::Side).unwrap_or([0; 4]);
        let src = SceneSource {
            photo: scene_photo(&photos[0]),
            photo_b: scene_photo(&photos[1]),
            overlay: side_view.as_ref().zip(scene.side_alpha).map(|(v, a)| SceneOverlay { view: v, rect: side_rect, alpha: a }),
            base: scene.base,
            stage: scene.stage,
            stage_rect: scene.stage_rect,
            ramps: scene.ramps,
            scale: scene.scale,
            frame_h: scene.frame_h,
        };
        // W2 (the review's window check): recorded inside a validation scope and submitted only when clean.
        self.show_key = None;
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut enc = falcon_gpu::submits::encoder(&self.device, &wgpu::CommandEncoderDescriptor { label: Some("soft-edge-show") });
        let recorded = (|| -> Result<(), String> {
            let pic = self.show_src.as_ref().expect("made above");
            let canvas = self.show_canvas.as_ref().ok_or("no show edge canvas")?;
            self.composer
                .encode(&self.queue, &mut enc, &src, &pic.view, CANVAS_FORMAT, (pic.tex.width(), pic.tex.height()), read)
                .map_err(|e| format!("{e:#}"))?;
            let esrc = EdgeSource { view: &pic.view, size: (pic.tex.width(), pic.tex.height()), frame_rect: read };
            // The canvas's texel (0, 0) is the band's top-left corner in the frame.
            let tgt = EdgeTarget { view: &canvas.view, format: CANVAS_FORMAT, size: (canvas.tex.width(), canvas.tex.height()), origin: [band.rect[0] as i32, band.rect[1] as i32] };
            self.show_renderer.encode(&self.queue, &mut enc, &esrc, &[band], &tgt, stamp).map_err(|e| format!("{e:#}"))?;
            if std::mem::take(&mut self.fail_next_pass) {
                enc.copy_texture_to_texture(canvas.tex.as_image_copy(), canvas.tex.as_image_copy(), wgpu::Extent3d { width: canvas.tex.width() + 1, height: 1, depth_or_array_layers: 1 });
            }
            Ok(())
        })();
        if recorded.is_ok() {
            self.copy_mean(&mut enc, Band::Bottom, 0);
        }
        if self.show_renderer.work_bytes() > work_before {
            self.allocs[1] += 1;
        }
        self.submit_checked(scope, recorded.map(|_| enc.finish()), Band::Bottom, "the show handle's edge")?;
        // Only what this picture (and the side band's) is drawn from is held (RULINGS-A3 row 3).
        self.show_key = Some((scene.clone(), band, ver));
        self.keep_used_pictures();
        self.frame.show_redrawn = true;
        self.frame.show_us = t0.map_or(0.0, |t| t.elapsed().as_secs_f32() * 1e6);
        Ok(true)
    }

    /// After Slint rendered: the means copied this frame go to be read back (never waited for).
    pub(crate) fn end_frame(&mut self) {
        self.drawn_last = self.frame.drawn;
        let Some(i) = self.open.take() else { return };
        let s = &mut self.slots[i];
        if !s.wrote.iter().any(|w| *w) {
            s.state.store(FREE, Ordering::Release);
            return;
        }
        s.state.store(MAPPING, Ordering::Release);
        let st = s.state.clone();
        s.buf.slice(..).map_async(wgpu::MapMode::Read, move |r| st.store(if r.is_ok() { MAPPED } else { FAILED }, Ordering::Release));
    }

    /// Reads completed means without waiting. True when a tone needs another frame or the first slot frees for
    /// a deferred measurement. A read-back completes in any device poll and in the renderer's own submits.
    /// `polled`: the caller polled the device in this tick already (the GPU
    /// timestamps' read-back, opened on the same frames), so the edge does not poll again (A3e, RULINGS-A3 row 4).
    pub(crate) fn collect(&mut self, polled: bool) -> bool {
        if self.slots.iter().any(|s| s.state.load(Ordering::Acquire) == FAILED) {
            // A lost device: the slot can never be mapped again. The tones stay as they are.
            self.readback_lost = true;
            return false;
        }
        if !polled && self.slots.iter().any(|s| s.state.load(Ordering::Acquire) == MAPPING) {
            let _ = self.device.poll(wgpu::PollType::Poll);
            self.polls += 1;
        }
        let mut moved = false;
        for i in 0..self.slots.len() {
            if self.slots[i].state.load(Ordering::Acquire) != MAPPED {
                continue;
            }
            let (means, resid, near): ReadBack = {
                let v = self.slots[i].buf.slice(..).get_mapped_range();
                let at = 3 * MEAN_STRIDE as usize;
                let nat = 4 * MEAN_STRIDE as usize;
                (
                    (0..3)
                        .map(|b| {
                            let at = b * MEAN_STRIDE as usize;
                            f32x4(&v[at..at + 16])
                        })
                        .collect(),
                    f32::from_le_bytes([v[at], v[at + 1], v[at + 2], v[at + 3]]),
                    (0..3)
                        .map(|b| [0, 1].map(|k: usize| {
                            let at = nat + NEAR_STRIDE as usize * k + 16 * b;
                            f32x4(&v[at..at + 16])
                        }))
                        .collect(),
                )
            };
            // A7 batch 2 (C2; the architect's ruling 3): a w still on its way keeps frames coming.
            if self.slots[i].wrote[3] && resid.is_finite() {
                let was = self.c2_resid > c2gpu::SNAP;
                self.c2_resid = resid;
                if self.c2_resid > c2gpu::SNAP {
                    moved = true;
                    if !was {
                        self.last_ease = Some(Instant::now());
                    }
                }
            }
            self.slots[i].buf.unmap();
            let frame = self.slots[i].frame;
            for (b, m) in means.iter().enumerate() {
                if self.slots[i].wrote[b] && m[0].is_finite() && m[1].is_finite() && m[2].is_finite() {
                    let target = soft_edge::tone_of_mean(corrected([m[0], m[1], m[2]], self.slots[i].fix[b].filter(|_| self.slots[i].wrote[4]), near[b]));
                    match self.fresh_since[b] {
                        // A band that came back: its first mean from then on is its tone at once (RULINGS-A3 row 6).
                        Some(since) if frame >= since => {
                            self.tones[b] = Tone { cur: target, target };
                            self.fresh_since[b] = None;
                            moved = true;
                            continue;
                        }
                        // A mean from before it came back: not its picture now.
                        Some(_) => continue,
                        None => {}
                    }
                    let was_settled = self.tones[b].settled();
                    self.tones[b].target = target;
                    if !self.tones[b].settled() {
                        moved = true;
                        if was_settled {
                            // The ease starts now, not at the last frame drawn (which may be long ago).
                            self.last_ease = Some(Instant::now());
                        }
                    }
                }
            }
            self.slots[i].state.store(FREE, Ordering::Release);
            if std::mem::take(&mut self.ring_full) && self.owed.contains(&true) {
                moved = true;
            }
        }
        moved
    }

    /// The means' read-back slots not free now (recording, waiting to be mapped, or mapped and not read yet): the
    /// offscreen proof checks none is left waiting after a failed pass (the review's window check, W2 and W3).
    #[expect(dead_code, reason = "read only by the picture lane: falcon-platform-tests compiles this file into its stage_look rows")]
    pub(crate) fn reads_in_flight(&self) -> usize {
        self.slots.iter().filter(|s| s.state.load(Ordering::Acquire) != FREE).count()
    }

    /// A tone is still on its way: the caller asks for another frame.
    pub(crate) fn easing(&self) -> bool {
        self.tones.iter().any(|t| !t.settled()) || self.c2_resid > c2gpu::SNAP
    }
}

/// B4: a band's mean with the ground's share taken from the part of the photo nearest its bar, as [`tone_geometry`]
/// measured it: `near` holds each photo's strip's mean (alpha 1 when read), combined by the strips' areas (the fix's
/// weights: one mean over Compare's two halves); the mean as read without a correction or with no strip read.
pub(crate) fn corrected(m: [f32; 3], fix: Option<Fix>, near: [[f32; 4]; TONE_PHOTOS]) -> [f32; 3] {
    let Some((u, g, w)) = fix else { return m };
    let (mut n, mut wsum) = ([0.0f32; 3], 0.0f32);
    for (k, s) in near.iter().enumerate() {
        if w[k] > 0.0 && s[3] > 0.5 && s.iter().all(|v| v.is_finite()) {
            for c in 0..3 {
                n[c] += w[k] * s[c];
            }
            wsum += w[k];
        }
    }
    if wsum <= 0.0 {
        return m;
    }
    [0, 1, 2].map(|c| (m[c] + u * (n[c] / wsum - g[c])).clamp(0.0, 1.0))
}

/// A photo as [`EdgeGpu::draw_show`] holds it for its picture: its view, rectangle, region tile and clip.
type Drawn = (wgpu::TextureView, [f32; 4], Option<(wgpu::TextureView, [f32; 4])>, [f32; 4]);

fn scene_photo(p: &Option<Drawn>) -> Option<ScenePhoto<'_>> {
    p.as_ref().map(|(v, rect, region, clip)| ScenePhoto { view: v, rect: *rect, region: region.as_ref().map(|(rv, rr)| (rv, *rr)), clip: *clip })
}

/// A future's value if it is ready now (a validation scope's answer is: wgpu checks on the calling thread).
fn poll_ready<F: std::future::Future>(fut: F) -> Option<F::Output> {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(fut).poll(&mut cx) {
        std::task::Poll::Ready(v) => Some(v),
        std::task::Poll::Pending => None,
    }
}

/// Four little-endian `f32`s from 16 bytes (no alignment assumed).
fn f32x4(b: &[u8]) -> [f32; 4] {
    [0, 1, 2, 3].map(|i| f32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]))
}

impl EdgeGpu {
    /// The offscreen proof's cost run only: the side band and the bottom show edge are drawn again in the next frame,
    /// as if their pictures changed.
    #[expect(dead_code, reason = "read only by the picture lane: falcon-platform-tests compiles this file into its stage_look rows")]
    pub(crate) fn invalidate_side(&mut self) {
        self.side_key = None;
        self.show_key = None;
    }
}

//! A10 (16 November 2026; `PLAN-A10-render-quality.md`, the rendering round): THE SHAPES' EVIDENCE SET, the pieces of
//! the window drawn by Falcon's patched renderer at 100, 125, 150, 175 and 200 %, each beside its EXACT REFERENCE: the
//! same fixture drawn 8 times larger by the same renderer and averaged over each 8 x 8 block (area coverage, the way a
//! letter is drawn; the renderer's own fringe at 8 times the size is a sixteenth of a real pixel). The fixture holds the
//! hunt's number tests (a flat edge a fraction into a row, a 60 and a 20 px circle), rounded rectangles with and without
//! a border (an opaque one of the fill's colour, a see-through one, four radii), the app's controls (the switch on and
//! off, a flag and a reject badge, a button's wash, a scroll bar's thumb, a block's corner), every menu row icon and the
//! title bar's icons at three sub-pixel places, and a filmstrip, grid and Review tile on the glass side over a flat
//! backdrop with a panel's corner (its shadow cannot be drawn exactly 8 times larger: femtovg caps a shadow's blur, so
//! that piece's difference is its shadow's spread, not its edge). Generated pictures only.
//!
//! `FALCON_LOOK_SHAPES=<folder>` writes, per scale, the app's picture and the reference (raw RGBA, `app-<s>.rgba`,
//! `ref-<s>.rgba`, `size-<s>.txt`), the real photo menu over a generated picture (`menu-<s>.rgba`), the glass's corner
//! with its line (`glass-<s>.rgba`, `glassref-<s>.rgba`), and `metrics.tsv`; it prints the numbers. It checks what holds
//! at every step of the round: at rest the Review, filmstrip and grid tiles' slot is the backdrop (A9's item 1; the
//! Review tile closes the gap of the A9 report). `FALCON_LOOK_SHAPES_EXPECT=<step>` adds the finish lines of the steps
//! up to it (`r1`: the flat edge reads its coverage within 0.02, a circle's largest error at most 0.08 above 100 %; `r2`:
//! every rounded rectangle and both switches within 0.03 of exact, the on switch exactly as wide; `r3`: every icon within
//! 0.08 of exact at its three sub-pixel places, the speed icon within 0.05 px of its exact centre, and a path that changes
//! every frame makes no more masks after its first ten frames; `r4`: the row icons' fitting; `r5`: text and icons inside a
//! layer, a panel's, a menu's and a tile's, are the pixels of the same drawn directly, at an even place, an odd one and
//! half a pixel, `layers`; `rest`: a path that stops moving is drawn by its mask with no repaint asked from outside,
//! and a window at rest asks for no frame, `rest_frame`; `hair`: a hairline's ink, across and upright, and the panels'
//! minus mark, begins and ends where its slot does, `hairline_length`). `FALCON_LOOK_SHAPES_ONLY=layers`, `glass`,
//! `rest` or `hair` runs that part alone. Three rows run ONLY alone, each failing if the old path comes back:
//! `FALCON_LOOK_SHAPES_ONLY=shadow` (`shadow_falloff`: a shadow falls off as the Gaussian its blur asks for), `icon`
//! (`about_icon`: the About dialog's icon is its picture reduced by area) and `rect` (`rect_edges`: a plain
//! rectangle's edge lies where it is placed). The reference is drawn by the path route in overlapping
//! tiles (`reference`). It also prints the photo menu's first frame and a steady frame, masks beside the path route.
//! The falsifier of `r3`: `item_renderer.set_exact_paths(&self.exact_paths)` removed from the vendored renderer's `lib.rs`.

use super::*;
use falcon_gpu::glass::{self, CurveShape, FrostCurve, GlassKit, GlassParams, GlassRenderer, GlassShape, HoverLook, Softness, Strength, Tint};
use falcon_ui::GlassSlot;
use super::glass_registry::{self, GlassId};
use i_slint_backend_testing::ElementHandle as E;
use i_slint_renderer_femtovg::backdrop::{self, BackdropHook, BackdropRequest};
use std::fmt::Write as _;
use std::path::Path;

mod fx {
    slint::slint! {
        import { Theme } from "../ui/theme.slint";
        import { ToggleTrack, OptionChip } from "../ui/settings.slint";
        import { IconBtn } from "../ui/controls.slint";
        import { BarThumb } from "../ui/widgets.slint";
        import { CullBadge, TileBadge, FilmThumb, SelTile } from "../ui/filmstrip.slint";
        import { MenuItem } from "../ui/menu.slint";
        import { GridThumb } from "../ui/grid.slint";
        import { GlassPanel } from "../ui/panels.slint";
        import { MenuGlyph, AsteriskGlyph, SpeedGlyph, FolderGlyph, BellGlyph, CompareGlyph, CloseGlyph, MinimiseGlyph,
                 MaximiseGlyph, RestoreGlyph, PinGlyph, FlagGlyph, ArchiveGlyph, AaHairline, MinimizeIcon } from "../ui/glyphs.slint";
        export { Theme }

        // A10, the hairline's length: the app's hairline across and upright, and the panels' minus mark (its 11 x 1.5
        // slot at x 8, y 13 of its 28 px button), white on black, every one `d` app px from a whole place both ways.
        export component Hair inherits Window {
            in property <length> d;
            background: #000000;
            AaHairline { x: 10px + root.d; y: 10px + root.d; width: 40px; height: 1px; tint: #ffffff; }
            AaHairline { x: 60px + root.d; y: 6px + root.d; width: 1px; height: 20px; vertical: true; tint: #ffffff; }
            Rectangle { x: 70px + root.d; y: -3px + root.d; width: 28px; height: 28px; MinimizeIcon { box: 28px; tint: #ffffff; } }
        }

        // `shadow_falloff`: a white rounded rectangle on white with the app's shadow blur
        // (12 px, `Theme.shadow-blur`) in full black and no offset, so a pixel outside the shape reads the shadow alone.
        export component Shadow inherits Window {
            in property <length> sw: 60px;
            in property <length> sh: 60px;
            background: #ffffff;
            Rectangle { x: 45px; y: 45px; width: root.sw; height: root.sh; border-radius: 8px; background: #ffffff;
                drop-shadow-blur: 12px; drop-shadow-color: #000000; }
        }

        // `rect_edges`: plain rectangles (no radius, no border), white on black: two 1 px
        // lines one app px apart in height (the hunt's test) and a 20 px block, each `d` app px from a whole place.
        export component Rects inherits Window {
            in property <length> d;
            background: #000000;
            Rectangle { x: 10px; y: 10px + root.d; width: 40px; height: 1px; background: #ffffff; }
            Rectangle { x: 60px; y: 11px + root.d; width: 40px; height: 1px; background: #ffffff; }
            Rectangle { x: 110px + root.d; y: 6px + root.d; width: 20px; height: 20px; background: #ffffff; }
        }

        component TitleIcons inherits Rectangle {
            in property <int> ph;
            property <length> d: root.ph * 1px / (3 * Theme.device-scale);
            SpeedGlyph { x: 0px + root.d; y: 0px; tint: #f7f7f7; }
            AsteriskGlyph { x: 26px + root.d; y: 0px; tint: #f7f7f7; }
            FolderGlyph { x: 52px + root.d; y: 0px; tint: #f7f7f7; }
            BellGlyph { x: 78px + root.d; y: 0px; tint: #f7f7f7; }
            CompareGlyph { x: 104px + root.d; y: 0px; tint: #f7f7f7; }
            CloseGlyph { x: 130px + root.d; y: 0px; tint: #f7f7f7; }
            MinimiseGlyph { x: 156px + root.d; y: 0px; tint: #f7f7f7; }
            MaximiseGlyph { x: 182px + root.d; y: 0px; tint: #f7f7f7; }
            RestoreGlyph { x: 208px + root.d; y: 0px; tint: #f7f7f7; }
            PinGlyph { x: 234px + root.d; y: 0px; tint: #f7f7f7; }
            FlagGlyph { x: 260px + root.d; y: 0px; width: 16px; height: 16px; tint: #f7f7f7; }
            FlagGlyph { x: 286px + root.d; y: 0px; width: 16px; height: 16px; tint: #3f8cff; fill-tint: #3f8cff; filled: true; }
            ArchiveGlyph { x: 312px + root.d; y: 0px; width: 16px; height: 16px; tint: #f7f7f7; }
            FlagGlyph { x: 338px + root.d; y: 0px; width: 14px; height: 14px; tint: #f7f7f7; fill-tint: #f7f7f7; filled: true; }
            FlagGlyph { x: 364px + root.d; y: 0px; width: 13px; height: 13px; tint: #f7f7f7; fill-tint: #f7f7f7; filled: true; }
        }

        // A10 R4: a path that a fitting would change (a long upright stroke off the pixel grid, a square corner).
        component FitPair inherits Rectangle {
            in property <float> miter;
            width: 16px; height: 16px;
            Path {
                x: 0.3px; y: 0px; width: 15px; height: 15px; viewbox-width: 14; viewbox-height: 14;
                stroke: #f7f7f7; stroke-width: 1px; stroke-line-cap: round; stroke-line-join: round;
                stroke-miter-limit: root.miter;
                commands: "M 3.2 2 L 3.2 12 L 11 12";
            }
        }

        component MenuIcons inherits Rectangle {
            in property <int> ph;
            property <length> d: root.ph * 1px / (3 * Theme.device-scale);
            for i in 23 : MenuGlyph { x: i * 22px + root.d; y: 0px; kind: i + 1; tint: #f7f7f7; }
            MenuGlyph { x: 23 * 22px + root.d; y: 0px; kind: 3; filled: true; tint: #3f8cff; }
            MenuGlyph { x: 24 * 22px + root.d; y: 0px; kind: 4; filled: true; tint: #e5484d; }
        }

        // A10 R3: a path whose shape and sub-pixel place change every frame (the cache must stay bounded).
        export component Anim inherits Window {
            in property <float> t;
            background: #1c1c1c;
            Path {
                x: 10px + Math.mod(root.t * 0.37, 3) * 1px; y: 10px; width: 24px; height: 24px;
                viewbox-width: 16; viewbox-height: 16;
                stroke: #f7f7f7; stroke-width: 1.4px; stroke-line-cap: round; stroke-line-join: round;
                commands: "M 2 2 L " + (6 + Math.mod(root.t, 8)) + " 12 L 14 2";
            }
        }

        // A10, the rest frame: one path drawn directly and the same inside a layer (a clip with a radius, as a panel's),
        // both slid by `dx` and then left alone.
        component RestMark inherits Path {
            width: 24px; height: 24px;
            viewbox-width: 16; viewbox-height: 16;
            stroke: #f7f7f7; stroke-width: 1.4px; stroke-line-cap: round; stroke-line-join: round;
            commands: "M 2 2 L 8 12 L 14 2";
        }
        export component Rest inherits Window {
            in property <length> dx;
            background: #1c1c1c;
            RestMark { x: 10px + root.dx; y: 10px; }
            Rectangle {
                x: 50px; y: 6px; width: 40px; height: 32px; clip: true; border-radius: 6px;
                RestMark { x: 4px + root.dx; y: 4px; }
            }
        }

        // A10 R5 ("layers" 2): the same text and icons inside a host that is a LAYER (a clip with a radius: a panel, a menu,
        // a tile) and drawn directly (`host` false, no layer), over the same ground.
        component LayerLines inherits Rectangle {
            width: 190px; height: 66px;
            Text { x: 12px; y: 10px; text: "Hill wimp 1/250 s 0123"; color: Theme.text; font-size: Theme.font-md; }
            Text { x: 12px; y: 36px; text: "ISO 6400  f/2.8"; color: Theme.text-dim; font-size: Theme.font-sm; }
            AsteriskGlyph { x: 160px; y: 8px; tint: #f7f7f7; }
            CloseGlyph { x: 160px; y: 36px; width: 16px; height: 16px; tint: #f7f7f7; }
        }
        component LayerRows inherits Rectangle {
            width: 190px; height: 66px;
            MenuItem { x: 3px; y: 3px; width: 184px; text: "Rotate right 0123"; icon: 1; shortcut: "R"; }
            MenuItem { x: 3px; y: 33px; width: 184px; text: "Flag Hill wimp"; icon: 3; }
        }
        component LayerPiece inherits Rectangle {
            in property <int> kind;     // 0 a panel's lines, 1 a menu's rows, 2 a tile's badges
            in property <bool> host;
            in property <image> thumb;
            width: root.kind == 2 ? 120px : 190px; height: root.kind == 2 ? 80px : 66px;
            if root.host && root.kind == 0 : GlassPanel { width: 100%; height: 100%; LayerLines { x: 0px; y: 0px; } }
            if !root.host && root.kind == 0 : Rectangle { background: Theme.base; LayerLines { x: 0px; y: 0px; } }
            if root.host && root.kind == 1 : GlassPanel { width: 100%; height: 100%; LayerRows { x: 0px; y: 0px; } }
            if !root.host && root.kind == 1 : Rectangle { background: Theme.base; LayerRows { x: 0px; y: 0px; } }
            if root.host && root.kind == 2 : GridThumb {
                width: 100%; height: 100%; glass-side: true;
                item: { thumb: root.thumb, valid: true, idx: 3, badge: "JPG", number: "123", flag: true };
            }
            // the flag badge and the number where `GridThumb` puts them, over the thumbnail's one colour
            if !root.host && root.kind == 2 : Rectangle {
                background: #7a9cc6;
                Rectangle {
                    x: parent.width - 18px - 4px; y: 4px; width: 18px; height: 18px; border-radius: Theme.radius-xs;
                    background: Theme.accent; border-width: 1px; border-color: Theme.accent;
                    FlagGlyph { tint: Theme.text; fill-tint: Theme.text; filled: true; width: 14px; height: 14px; x: 2px; y: 2px; }
                }
                TileBadge { x: parent.width - self.width - 4px; y: parent.height - self.height - 4px; text: "123"; }
            }
        }
        export component Layers inherits Window {
            in property <image> thumb;
            in property <length> d;     // every piece's offset, both ways
            background: #2a2a2a;
            for k in 3 : LayerPiece { x: 20px + root.d; y: 20px + k * 86px + root.d; kind: k; host: true; thumb: root.thumb; }
            for k in 3 : LayerPiece { x: 260px + root.d; y: 20px + k * 86px + root.d; kind: k; host: false; thumb: root.thumb; }
        }

        export component Shapes inherits Window {
            in property <image> thumb;
            in property <length> ox;
            in property <length> oy;
            background: #1c1c1c;
            Rectangle {
                x: -root.ox; y: -root.oy; width: 720px; height: 560px;
                // the analytic band, on black
                Rectangle { x: 0px; y: 0px; width: 720px; height: 130px; background: #000000; }
                Rectangle { x: 10px; y: 10.5px; width: 40px; height: 20px; border-radius: 8px; background: #ffffff; }
                Rectangle { x: 60px; y: 10.333333px; width: 40px; height: 20px; border-radius: 8px; background: #ffffff; }
                Rectangle { x: 110px; y: 10px; width: 60px; height: 60px; border-radius: 30px; background: #ffffff; }
                Rectangle { x: 180px; y: 10px; width: 20px; height: 20px; border-radius: 10px; background: #ffffff; }
                Rectangle { x: 215px; y: 10px; width: 60px; height: 40px; border-radius: 8px; background: #ffffff; }
                Rectangle { x: 285px; y: 10px; width: 60px; height: 40px; border-radius: 8px; background: #3f8cff; border-width: 1px; border-color: #3f8cff; }
                Rectangle { x: 355px; y: 5px; width: 70px; height: 50px; background: #808080; }
                Rectangle { x: 360px; y: 10px; width: 60px; height: 40px; border-radius: 8px; background: #0000008c; border-width: 1px; border-color: #ffffff1a; }
                Rectangle {
                    x: 435px; y: 10px; width: 60px; height: 40px; background: #ffffff; border-width: 2px; border-color: #e5484d;
                    border-top-left-radius: 4px; border-top-right-radius: 12px; border-bottom-right-radius: 8px; border-bottom-left-radius: 0px;
                }
                // the app's controls
                ToggleTrack { x: 10px; y: 150px; on: true; }
                ToggleTrack { x: 70px; y: 150px; on: false; }
                CullBadge { x: 130px; y: 154px; flag: true; }
                CullBadge { x: 160px; y: 154px; reject: true; }
                IconBtn { x: 190px; y: 149px; width: 28px; height: 28px; active: true; AsteriskGlyph { x: 6px; y: 6px; } }
                BarThumb { x: 235px; y: 140px; width: 6px; height: 40px; solid-rest: #8a8a8a; solid-hot: #b0b0b0; }
                Rectangle { x: 260px; y: 140px; width: 120px; height: 60px; border-radius: Theme.radius; background: Theme.block; }
                // the menu rows' icons (14 px) and the title bar's icons (16, 14, 13 px), each row at a third of a real pixel
                // further right
                MenuIcons { x: 10px; y: 222px; ph: 0; }
                MenuIcons { x: 10px; y: 244px; ph: 1; }
                MenuIcons { x: 10px; y: 266px; ph: 2; }
                TitleIcons { x: 10px; y: 300px; ph: 0; }
                TitleIcons { x: 10px; y: 326px; ph: 1; }
                TitleIcons { x: 10px; y: 352px; ph: 2; }
                // R4: the row icons where the menus put them (the icon column at x 13, the rows on whole pixels)
                MenuIcons { x: 13px; y: 380px; ph: 0; }
                // R4: one path with the row icons' signal (a miter limit on its round joins) and without it
                FitPair { x: 450px; y: 310px; miter: -2; }
                FitPair { x: 482px; y: 310px; miter: 4; }
                // the tiles on the glass side over a flat backdrop, and a panel's corner
                Rectangle { x: 0px; y: 400px; width: 720px; height: 160px; background: #2a2a2a; }
                FilmThumb { x: 10px; y: 420px; width: 120px; height: 80px; thumb: root.thumb; valid: true; glass-side: true; badge: ""; number: ""; }
                GridThumb { x: 150px; y: 420px; width: 120px; height: 80px; glass-side: true; item: { thumb: root.thumb, valid: true, idx: 3, badge: "JPG" }; }
                SelTile { x: 290px; y: 420px; width: 150px; glass-side: true; cur-idx: -1; item: { thumb: root.thumb, valid: true, idx: 5 }; }
                FilmThumb { x: 460px; y: 420px; width: 120px; height: 80px; thumb: root.thumb; valid: true; glass-side: true; is-current: true; badge: ""; number: ""; }
                GlassPanel { x: 600px; y: 415px; width: 110px; height: 130px; }
            }
        }
    }
}

/// The fixture's size (app px) and its pieces measured against the reference: (name, x, y, w, h) in app px.
const FIX: (f32, f32) = (720.0, 560.0);
const PIECES: &[(&str, f32, f32, f32, f32)] = &[
    ("flat-edge", 8.0, 8.0, 44.0, 24.0),
    ("flat-control", 58.0, 8.0, 44.0, 24.0),
    ("circle60", 108.0, 8.0, 64.0, 64.0),
    ("circle20", 178.0, 8.0, 24.0, 24.0),
    ("rrect", 213.0, 8.0, 64.0, 44.0),
    ("rrect-border", 283.0, 8.0, 64.0, 44.0),
    ("rrect-seethrough", 358.0, 8.0, 64.0, 44.0),
    ("rrect-radii", 433.0, 8.0, 64.0, 44.0),
    ("switch-on", 8.0, 148.0, 50.0, 30.0),
    ("switch-off", 68.0, 148.0, 50.0, 30.0),
    ("badge-flag", 128.0, 152.0, 22.0, 22.0),
    ("badge-reject", 158.0, 152.0, 22.0, 22.0),
    ("button-wash", 188.0, 147.0, 32.0, 32.0),
    ("bar-thumb", 233.0, 138.0, 10.0, 44.0),
    ("block-corner", 258.0, 138.0, 40.0, 40.0),
    ("tile-film-corner", 6.0, 416.0, 30.0, 30.0),
    ("tile-grid-corner", 146.0, 474.0, 30.0, 30.0), // its bottom-left corner (its badge's words are at the top left)
    ("tile-review-corner", 286.0, 416.0, 30.0, 30.0),
    ("tile-current-corner", 456.0, 416.0, 30.0, 30.0),
    ("panel-corner", 596.0, 411.0, 30.0, 30.0),
];
const SS: u32 = 8;
const REF_TILE: u32 = 4096;
/// The part of a reference tile, on each side, that is drawn and not read (a multiple of `SS`).
const REF_MARGIN: u32 = 128;
pub const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];

struct Pic {
    w: u32,
    h: u32,
    px: Vec<u8>,
}

impl Pic {
    fn at(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.w + x) * 4) as usize;
        [self.px[i], self.px[i + 1], self.px[i + 2], self.px[i + 3]]
    }
}

fn thumb() -> Image {
    let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(60, 40);
    for p in b.make_mut_slice() {
        *p = Rgba8Pixel { r: 0x7a, g: 0x9c, b: 0xc6, a: 255 };
    }
    Image::from_rgba8(b)
}

/// The fixture drawn at `scale` (physical `w` x `h`), panned by (ox, oy) app px.
fn draw(gpu: &Gpu, scale: f32, device_scale: f32, phys: (u32, u32), pan: (f32, f32)) -> Pic {
    let renderer = FemtoVGWGPURenderer::new(gpu.instance.clone(), gpu.device.clone(), gpu.queue.clone()).expect("renderer");
    let adapter = Rc::new_cyclic(|weak: &Weak<Headless>| {
        let weak: Weak<dyn WindowAdapter> = weak.clone();
        Headless { window: slint::Window::new(weak), renderer, size: Cell::new(slint::PhysicalSize::new(phys.0, phys.1)) }
    });
    NEXT.with(|n| *n.borrow_mut() = Some(adapter.clone()));
    let ui = fx::Shapes::new().expect("the fixture");
    adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(phys.0 as f32 / scale, phys.1 as f32 / scale) });
    // the drawings and the whole-pixel rules of the TARGET scale (the reference is the same geometry, 8 times larger)
    ui.global::<fx::Theme>().set_device_scale(device_scale);
    ui.set_thumb(thumb());
    ui.set_ox(pan.0);
    ui.set_oy(pan.1);
    ui.show().expect("show");
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: phys.0, height: phys.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut px = Vec::new();
    for _ in 0..3 {
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
        slint::platform::update_timers_and_animations();
        adapter.renderer.render_to_texture(&target).expect("render");
        px = read_rgba(gpu, &target);
    }
    ui.hide().ok();
    Pic { w: phys.0, h: phys.1, px }
}

/// The exact reference at `scale`: the fixture drawn at 8 x `scale` in tiles of 4096 device px, each 8 x 8 block averaged.
/// Drawn by the path route (the masks of R3 switched off): at 100 % a 14 px icon is 112 px here, small enough for a mask,
/// and a reference must not be made by the thing it measures. The tiles overlap by [`REF_MARGIN`] on every side and only
/// a tile's middle is read: the path route skips a stroked path whose centre line lies wholly outside the target, so the
/// half line that reaches in from beyond a tile's edge would be missing (measured: the rotate arrow's last row at 200 %).
fn reference(gpu: &Gpu, scale: f32, w: u32, h: u32) -> Pic {
    i_slint_renderer_femtovg::set_exact_paths(false);
    let mut acc = vec![0u32; (w * h * 4) as usize];
    let big = scale * SS as f32;
    let step = REF_TILE - 2 * REF_MARGIN;
    let (nx, ny) = ((w * SS).div_ceil(step), (h * SS).div_ceil(step));
    for ty in 0..ny {
        for tx in 0..nx {
            let pan = ((tx * step) as f32 - REF_MARGIN as f32, (ty * step) as f32 - REF_MARGIN as f32);
            let p = draw(gpu, big, scale, (REF_TILE, REF_TILE), (pan.0 / big, pan.1 / big));
            for y in 0..step {
                let gy = ty * step + y;
                if gy >= h * SS {
                    break;
                }
                let row = ((y + REF_MARGIN) * REF_TILE * 4) as usize;
                let oy = (gy / SS) * w;
                for x in 0..step {
                    let gx = tx * step + x;
                    if gx >= w * SS {
                        break;
                    }
                    let i = row + ((x + REF_MARGIN) * 4) as usize;
                    let o = ((oy + gx / SS) * 4) as usize;
                    acc[o] += u32::from(p.px[i]);
                    acc[o + 1] += u32::from(p.px[i + 1]);
                    acc[o + 2] += u32::from(p.px[i + 2]);
                    acc[o + 3] += u32::from(p.px[i + 3]);
                }
            }
        }
    }
    i_slint_renderer_femtovg::set_exact_paths(true);
    let n = SS * SS;
    Pic { w, h, px: acc.iter().map(|&v| ((v + n / 2) / n) as u8).collect() }
}

/// (largest error, mean error over the reference's edge pixels) in a rectangle (app px), of 1 (one channel's full range).
fn errors(a: &Pic, r: &Pic, s: f32, rect: (f32, f32, f32, f32)) -> (f64, f64, usize) {
    let (x0, y0) = ((rect.0 * s).floor() as u32, (rect.1 * s).floor() as u32);
    let (x1, y1) = (((rect.0 + rect.2) * s).ceil() as u32, ((rect.1 + rect.3) * s).ceil() as u32);
    let (mut max, mut sum, mut n) = (0f64, 0f64, 0usize);
    for y in y0.max(1)..y1.min(a.h - 1) {
        for x in x0.max(1)..x1.min(a.w - 1) {
            let (pa, pr) = (a.at(x, y), r.at(x, y));
            let e = (0..3).map(|c| (f64::from(pa[c]) - f64::from(pr[c])).abs()).fold(0.0, f64::max) / 255.0;
            max = max.max(e);
            let flat = [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)].iter().all(|&(u, v)| {
                let q = r.at(u, v);
                (0..3).all(|c| (i32::from(q[c]) - i32::from(pr[c])).abs() <= 3)
            });
            if !flat {
                sum += e;
                n += 1;
            }
        }
    }
    (max, if n > 0 { sum / n as f64 } else { 0.0 }, n)
}

/// The flat edge's first row (the fill's coverage, white on black): the app's and the reference's mean over the flat top.
fn flat_row(a: &Pic, r: &Pic, s: f32, x: f32, y: f32) -> (f64, f64) {
    let row = (y * s).floor() as u32;
    let (x0, x1) = (((x + 10.0) * s).ceil() as u32, ((x + 30.0) * s).floor() as u32);
    let m = |p: &Pic| (x0..x1).map(|c| f64::from(p.at(c, row)[0])).sum::<f64>() / f64::from(x1 - x0) / 255.0;
    (m(a), m(r))
}

/// The on switch's width along its middle row, in real pixels: the sum of each pixel's coverage of the track against the
/// fixture's ground (the channel that shows it most; the white thumb counts as covered).
fn switch_width(p: &Pic, s: f32, accent: [u8; 3]) -> f64 {
    let y = ((150.0 + 13.0) * s) as u32;
    let bg = 0x1c as f64;
    (((8.0) * s) as u32..((60.0) * s) as u32)
        .map(|x| {
            let q = p.at(x, y);
            (0..3).map(|c| ((f64::from(q[c]) - bg) / (f64::from(accent[c]) - bg)).clamp(0.0, 1.0)).fold(0.0, f64::max)
        })
        .sum()
}

/// An icon's ink centroid (device px, relative to its box's top-left), white or coloured ink on the fixture's ground.
fn centroid(p: &Pic, s: f32, bx: f32, by: f32, size: f32) -> (f64, f64) {
    let (x0, y0) = ((bx * s).floor() as u32, (by * s).floor() as u32);
    let n = (size * s).ceil() as u32 + 2;
    let (mut sx, mut sy, mut sw) = (0f64, 0f64, 0f64);
    for y in y0..y0 + n {
        for x in x0..x0 + n {
            let a = ((f64::from(p.at(x, y)[0]) - 28.0) / (247.0 - 28.0)).clamp(0.0, 1.0);
            sx += a * (f64::from(x) + 0.5);
            sy += a * (f64::from(y) + 0.5);
            sw += a;
        }
    }
    (sx / sw - f64::from(bx * s), sy / sw - f64::from(by * s))
}

pub fn run(gpu: &Gpu, out: &Path) -> Vec<String> {
    std::fs::create_dir_all(out).expect("out");
    let expect = std::env::var("FALCON_LOOK_SHAPES_EXPECT").unwrap_or_default();
    let mut failures = vec![];
    let mut tsv = String::from("scale\tpiece\tmax\tmean\tedge_px\n");
    let mut report = String::new();
    // `FALCON_LOOK_SHAPES_ONLY=layers` or `glass`: that part alone (a quicker run while working on it).
    let only = std::env::var("FALCON_LOOK_SHAPES_ONLY").unwrap_or_default();
    if only == "layers" {
        layers(gpu, out, &mut report, &mut failures, expect.contains("r5"));
        layers_window(gpu, out, &mut report);
        std::fs::write(out.join("report.txt"), &report).expect("report");
        return failures;
    }
    if only == "rest" {
        rest_frame(gpu, &mut report, &mut failures, expect.contains("rest"));
        std::fs::write(out.join("report.txt"), &report).expect("report");
        return failures;
    }
    if only == "hair" {
        hairline_length(gpu, &mut report, &mut failures, expect.contains("hair"));
        std::fs::write(out.join("report.txt"), &report).expect("report");
        return failures;
    }
    // The shadow's, the About icon's and the plain rectangles' rows, each alone (not part of the whole set).
    if only == "shadow" {
        shadow_falloff(gpu, &mut report, &mut failures);
        std::fs::write(out.join("report.txt"), &report).expect("report");
        return failures;
    }
    if only == "rect" {
        rect_edges(gpu, &mut report, &mut failures);
        std::fs::write(out.join("report.txt"), &report).expect("report");
        return failures;
    }
    if only == "icon" {
        about_icon(gpu, out, &mut report, &mut failures);
        std::fs::write(out.join("report.txt"), &report).expect("report");
        return failures;
    }
    if only == "glass" {
        glass_line(gpu, out, &mut report);
        glass_edges(gpu, &mut report, &mut failures, expect.contains("r6"));
        std::fs::write(out.join("report.txt"), &report).expect("report");
        return failures;
    }
    for &s in &SCALES {
        let (w, h) = ((FIX.0 * s).round() as u32, (FIX.1 * s).round() as u32);
        let app = draw(gpu, s, s, (w, h), (0.0, 0.0));
        let r = reference(gpu, s, w, h);
        std::fs::write(out.join(format!("app-{s}.rgba")), &app.px).expect("app");
        std::fs::write(out.join(format!("ref-{s}.rgba")), &r.px).expect("ref");
        std::fs::write(out.join(format!("size-{s}.txt")), format!("{w} {h}")).expect("size");
        for &(name, x, y, pw, ph) in PIECES {
            let (max, mean, n) = errors(&app, &r, s, (x, y, pw, ph));
            let _ = writeln!(tsv, "{s}\t{name}\t{max:.3}\t{mean:.3}\t{n}");
        }
        // the menu rows' icons and the title bar's icons, each at its three places
        let mut icon_max = 0f64;
        let mut icon_worst = String::new();
        for ph in 0..3 {
            let d = ph as f32 / (3.0 * s);
            for i in 0..25 {
                let (max, mean, _) = errors(&app, &r, s, (10.0 + i as f32 * 22.0 + d - 1.0, 222.0 + 22.0 * ph as f32 - 1.0, 16.0, 16.0));
                // Since R4 the row icons are fitted to the pixel grid where they are drawn, which the reference (the path
                // route) is not: only the two that are not fitted (the sparkle, 11, and the star, 21) are held to it; the
                // fitted ones have their own rows below (`r4`).
                if i == 10 || i == 20 {
                    if max > icon_max {
                        icon_worst = format!("menu{}-p{ph}", i + 1);
                    }
                    icon_max = icon_max.max(max);
                }
                let _ = writeln!(tsv, "{s}\tmenu{}-p{ph}\t{max:.3}\t{mean:.3}\t", i + 1);
            }
            for i in 0..15 {
                let (max, mean, _) = errors(&app, &r, s, (10.0 + i as f32 * 26.0 + d - 1.0, 300.0 + 26.0 * ph as f32 - 1.0, 18.0, 18.0));
                if max > icon_max {
                    icon_worst = format!("title{i}-p{ph}");
                }
                icon_max = icon_max.max(max);
                let _ = writeln!(tsv, "{s}\ttitle{i}-p{ph}\t{max:.3}\t{mean:.3}\t");
            }
        }
        let (fa, fr) = flat_row(&app, &r, s, 10.0, 10.5);
        let (ca, cr) = flat_row(&app, &r, s, 60.0, 10.333_333);
        let circle = errors(&app, &r, s, (108.0, 8.0, 64.0, 64.0)).0;
        let small = errors(&app, &r, s, (178.0, 8.0, 24.0, 24.0)).0;
        let rr = ["rrect", "rrect-border", "rrect-seethrough", "rrect-radii"]
            .iter()
            .map(|n| {
                let p = PIECES.iter().find(|p| p.0 == *n).expect("piece");
                errors(&app, &r, s, (p.1, p.2, p.3, p.4)).0
            })
            .fold(0.0, f64::max);
        let (sw_a, sw_r) = (switch_width(&app, s, [0x3f, 0x8c, 0xff]), switch_width(&r, s, [0x3f, 0x8c, 0xff]));
        let notch = errors(&app, &r, s, (8.0, 148.0, 50.0, 30.0)).0;
        let mut speed = (0f64, 0f64);
        for ph in 0..3 {
            let d = ph as f32 / (3.0 * s);
            let (a, b) = (centroid(&app, s, 10.0 + d, 300.0 + 26.0 * ph as f32, 16.0), centroid(&r, s, 10.0 + d, 300.0 + 26.0 * ph as f32, 16.0));
            speed.0 = speed.0.max((a.0 - b.0).abs());
            speed.1 = speed.1.max((a.1 - b.1).abs());
        }
        let line = format!(
            "SHAPES @{s}: flat edge row {fa:.3} (exact {fr:.3}), control {ca:.3} (exact {cr:.3}); circle 60 largest error {circle:.3}, circle 20 {small:.3}; rounded rectangles {rr:.3}; the on switch {sw_a:.2} real px wide (exact {sw_r:.2}), its largest error {notch:.3}; icons' largest error {icon_max:.3} ({icon_worst}); the speed icon off its exact centre by {:.3} / {:.3} px\n",
            speed.0, speed.1
        );
        print!("{line}");
        report += &line;
        let _ = writeln!(tsv, "{s}\tSUM\tflat {fa:.4} {fr:.4} control {ca:.4} {cr:.4} circle {circle:.4} small {small:.4} rrect {rr:.4} switch {sw_a:.3} {sw_r:.3} notch {notch:.4} icons {icon_max:.4} speed {:.4} {:.4}", speed.0, speed.1);
        // At every step: the tiles' slot at rest is the backdrop (the four sides' middle, inside the 2 px slot).
        let bg = [0x2a, 0x2a, 0x2a];
        let slot = (s * 1.0).max(1.0); // the slot's middle, real px in from the tile's edge
        let mut worst = 0i32;
        for (what, tx, ty, tw, th) in [("film", 10.0, 420.0, 120.0, 80.0), ("grid", 150.0, 420.0, 120.0, 80.0), ("review", 290.0, 420.0, 150.0, 100.0)] {
            let mids = [(tx * s + slot, (ty + th / 2.0) * s), ((tx + tw) * s - slot, (ty + th / 2.0) * s), ((tx + tw / 2.0) * s, ty * s + slot), ((tx + tw / 2.0) * s, (ty + th) * s - slot)];
            for (mx, my) in mids {
                let p = app.at(mx as u32, my as u32);
                let d = (0..3).map(|c| (i32::from(p[c]) - bg[c]).abs()).max().unwrap_or(0);
                worst = worst.max(d);
                if d > 2 {
                    failures.push(format!("shapes @{s}: the {what} tile's slot is not the backdrop at ({mx:.0}, {my:.0}): {p:?}"));
                }
            }
        }
        let _ = writeln!(report, "SHAPES @{s}: the film, grid and Review tiles' slot against the backdrop within {worst} of 255");
        println!("SHAPES @{s}: the film, grid and Review tiles' slot against the backdrop within {worst} of 255");
        // R2's finish line: every rounded rectangle (with and without a border, see-through, four radii) within 0.03 of
        // exact; the on switch as wide as exact (within 0.05 px) with no notch (its largest error within 0.03).
        if expect.contains("r2") {
            for n in ["rrect", "rrect-border", "rrect-seethrough", "rrect-radii", "switch-on", "switch-off"] {
                let p = PIECES.iter().find(|p| p.0 == n).expect("piece");
                let e = errors(&app, &r, s, (p.1, p.2, p.3, p.4)).0;
                if e > 0.03 {
                    failures.push(format!("shapes @{s}: {n}'s largest error {e:.3} (at most 0.03)"));
                }
            }
            if (sw_a - sw_r).abs() > 0.05 {
                failures.push(format!("shapes @{s}: the on switch is {sw_a:.2} real px wide, exact {sw_r:.2}"));
            }
        }
        // R4's rows (the row icons' fitting, `exact_paths.rs` `fit`), at every scale:
        // - a long straight stroke is CRISP ACROSS and keeps its weight, wherever the icon sits: across the flag's pole
        //   (kind 3, a 0.875 px line) and down through the minimise icon's three level strokes (kind 23, a 1.0 px line),
        //   at the three sub-pixel places and at the menus' own place, each stroke's run of inked pixels is as short as
        //   a line of that width can be, the same on both sides, and sums to the line's width;
        // - a path WITHOUT the signal is drawn as R3 draws it (within 0.08 of the reference), the one WITH it is fitted
        //   (it differs from the other), and on the path route (the reference) the signal changes nothing.
        // Falsifiers: `FIT_MITER` changed in `exact_paths.rs` (the crisp rows and "is fitted" go red); `fit` called
        // without the test of the signal in `itemrenderer.rs` ("without the signal" goes red).
        if expect.contains("r4") {
            let ink = |p: [u8; 4]| ((f64::from(p[0]) - 28.0) / (247.0 - 28.0)).clamp(0.0, 1.0);
            let mut crisp = |what: &str, vals: Vec<f64>, w: f64, runs_expected: usize| {
                let mut runs: Vec<Vec<f64>> = vec![];
                let mut cur: Vec<f64> = vec![];
                for v in vals {
                    if v > 0.02 {
                        cur.push(v);
                    } else if !cur.is_empty() {
                        runs.push(std::mem::take(&mut cur));
                    }
                }
                if !cur.is_empty() {
                    runs.push(cur);
                }
                let shortest = if ((w + 0.25).floor() as i64) % 2 == 1 { if w <= 1.02 { 1 } else { 3 } } else { 2 };
                let ok = runs.len() == runs_expected
                    && runs.iter().all(|r| r.len() == shortest && (r[0] - r[r.len() - 1]).abs() <= 0.04 && (r.iter().sum::<f64>() - w).abs() <= 0.06);
                if !ok {
                    failures.push(format!("shapes @{s}: {what}: not crisp across for a {w:.3} px line: {runs:.2?}"));
                }
            };
            let places: Vec<(f32, f32)> = (0..3).map(|ph| (10.0 + ph as f32 / (3.0 * s), 222.0 + 22.0 * ph as f32)).chain([(13.0, 380.0)]).collect();
            for (pi, &(px, py)) in places.iter().enumerate() {
                // the flag's pole, below its pennant (10 app px down its box)
                let (bx, by) = ((px + 2.0 * 22.0) * s, py * s);
                let row = (by + 10.0 * s).floor() as u32;
                let vals = (bx.floor() as u32..(bx + 14.0 * s).ceil() as u32).map(|x| ink(app.at(x, row))).collect();
                crisp(&format!("the flag's pole at place {pi}"), vals, 0.875 * f64::from(s), 1);
                // the minimise icon's top edge, its line and its bottom edge, down its middle column
                let (bx, by) = ((px + 22.0 * 22.0) * s, py * s);
                let col = (bx + 7.0 * s).floor() as u32;
                let vals = (by.floor() as u32..(by + 14.0 * s).ceil() as u32).map(|y| ink(app.at(col, y))).collect();
                crisp(&format!("the minimise icon's level strokes at place {pi}"), vals, f64::from(s), 3);
            }
            let (with, without) = ((449.0, 309.0, 18.0, 18.0), (481.0, 309.0, 18.0, 18.0));
            let plain = errors(&app, &r, s, without).0;
            if plain > 0.08 {
                failures.push(format!("shapes @{s}: a path without the row icons' signal is {plain:.3} from exact (at most 0.08)"));
            }
            let dx = (32.0 * s).round() as u32;
            let (x0, y0, n) = ((with.0 * s) as u32, (with.1 * s) as u32, (18.0 * s) as u32);
            let (mut moved, mut route) = (0i32, 0i32);
            for y in y0..y0 + n {
                for x in x0..x0 + n {
                    moved = moved.max((i32::from(app.at(x, y)[0]) - i32::from(app.at(x + dx, y)[0])).abs());
                    route = route.max((i32::from(r.at(x, y)[0]) - i32::from(r.at(x + dx, y)[0])).abs());
                }
            }
            if moved < 26 {
                failures.push(format!("shapes @{s}: the path with the row icons' signal is not fitted (it differs from the plain one by {moved} of 255)"));
            }
            if route > 1 {
                failures.push(format!("shapes @{s}: on the path route the row icons' signal changes the picture by {route} of 255"));
            }
            let _ = writeln!(report, "SHAPES R4 @{s}: a path without the signal {plain:.3} from exact; with it, differs by {moved} of 255; on the path route the signal changes {route} of 255");
        }
        // R3's finish line: every icon within 0.08 of exact at its three sub-pixel places; the speed icon centred within
        // 0.05 px of its exact place.
        if expect.contains("r3") {
            if icon_max > 0.08 {
                failures.push(format!("shapes @{s}: an icon's largest error {icon_max:.3} (at most 0.08)"));
            }
            if speed.0 > 0.05 || speed.1 > 0.05 {
                failures.push(format!("shapes @{s}: the speed icon is {:.3} / {:.3} px off its exact centre (at most 0.05)", speed.0, speed.1));
            }
        }
        if expect.contains("r1") && s > 1.0 {
            if (fa - fr).abs() > 0.02 {
                failures.push(format!("shapes @{s}: the flat edge reads {fa:.3}, exact {fr:.3}"));
            }
            if circle > 0.08 {
                failures.push(format!("shapes @{s}: the circle's largest error {circle:.3} (at most 0.08)"));
            }
        }
    }
    menu(gpu, out);
    glass_line(gpu, out, &mut report);
    glass_edges(gpu, &mut report, &mut failures, expect.contains("r6"));
    layers(gpu, out, &mut report, &mut failures, expect.contains("r5"));
    layers_window(gpu, out, &mut report);
    animated(gpu, &mut report, &mut failures, expect.contains("r3"));
    rest_frame(gpu, &mut report, &mut failures, expect.contains("rest"));
    hairline_length(gpu, &mut report, &mut failures, expect.contains("hair"));
    menu_timing(gpu, &mut report);
    std::fs::write(out.join("metrics.tsv"), &tsv).expect("tsv");
    std::fs::write(out.join("report.txt"), &report).expect("report");
    failures
}

// ── The real photo menu over a generated picture, in the menus' glass (drawn by a hook, the app's numbers) ────────────
fn menu_params(scale: f32) -> GlassParams {
    GlassParams {
        scale,
        depth: 11.0,
        strength: Strength::Strong,
        frost: glass::Frost::TwoWay,
        softness: Softness::Soft,
        twoway_sigma: 2.7,
        curve: FrostCurve { floor: 0.1, width: 2.0, shape: CurveShape::Early },
        tint: Tint::Glass,
        prism: false,
        shadow: true,
        light: 0.5,
        sheen: false,
        repeat: 1,
        tint_rgb: [0.062_745_1; 3],
        tint_floor: 0.3,
        shadow_a: 0.18,
        hover_look: HoverLook::Snap { tint: 0.45 },
        ceiling: 0.331_858_4,
        transmission: 0.15,
        contrast: 7.0,
        ..Default::default()
    }
}

#[derive(Clone, Copy)]
struct Tile {
    shape: GlassShape,
    lay: glass::ShapeLayout,
    p: GlassParams,
}

struct MenuRun {
    gr: GlassRenderer,
    tile: Option<Tile>,
}

struct Hook(Rc<RefCell<MenuRun>>);

fn moved(t: &Tile, req: &BackdropRequest<'_>) -> GlassShape {
    let (dx, dy) = ((req.rect[0] - t.lay.canvas_org[0] as f32).round(), (req.rect[1] - t.lay.canvas_org[1] as f32).round());
    GlassShape { x: t.shape.x + dx, y: t.shape.y + dy, ..t.shape }
}

impl BackdropHook for Hook {
    fn reads(&mut self, req: &BackdropRequest<'_>) -> Option<[f32; 4]> {
        let r = self.0.borrow();
        let t = r.tile?;
        if t.lay.canvas.map(|v| v as i32) != req.source_clip {
            return None;
        }
        let rd = glass::backdrop_read(&moved(&t, req), &t.p, (req.target.width(), req.target.height()))?;
        Some([rd.x as f32, rd.y as f32, rd.w as f32, rd.h as f32])
    }
    fn encode(&mut self, req: &BackdropRequest<'_>) -> Option<wgpu::CommandBuffer> {
        let mut r = self.0.borrow_mut();
        let t = r.tile?;
        if t.lay.canvas.map(|v| v as i32) != req.source_clip {
            return None;
        }
        let mut enc = req.device.create_command_encoder(&Default::default());
        r.gr.encode_backdrop(req.queue, &mut enc, req.target, &moved(&t, req), [t.lay.canvas[0], t.lay.canvas[1]], &t.p, None).ok()?;
        Some(enc.finish())
    }
}

fn menu(gpu: &Gpu, out: &Path) {
    let kit = GlassKit::new(&gpu.device);
    let mut gr = GlassRenderer::with_kit(kit, 2048, 2048).expect("glass");
    gr.set_atlas_size(2048, 2048);
    let canvas = gr.canvas_texture().clone();
    let run = Rc::new(RefCell::new(MenuRun { gr, tile: None }));
    for &s in &SCALES {
        let p = menu_params(s);
        {
            let mut r = run.borrow_mut();
            r.gr.prepare(&p);
            r.gr.prepare_backdrop(wgpu::TextureFormat::Rgba8Unorm);
            r.gr.prepare_backdrop_binds(&p);
        }
        backdrop::set_backdrop_hook(vec![canvas.clone()], Box::new(Hook(run.clone())));
        let phys = ((1200.0 * s) as u32, (1000.0 * s) as u32);
        let r = rig(gpu, s, phys);
        r.ui.set_glass_on(true);
        let img = Image::try_from(canvas.clone()).expect("canvas");
        r.ui.set_glass_canvas(img.clone());
        glass_registry::set_canvas(&r.ui, img);
        r.ui.set_info_open(false);
        crate::photo_menu::set_facts(&r.ui, |m| {
            m.header = "sample_0042.jpg".into();
            m.has_finished = true;
            m.has_raw = true;
            m.copy_fmt_label = "Copy JPG".into();
        });
        r.ui.set_reveal_verb("Reveal in File Explorer".into());
        crate::photo_menu::set_facts(&r.ui, |m| m.flag = true);
        let _ = r.draw(gpu, &State { name: "shapes-menu", ..BASE });
        let rows = glass::twoway_radius(p.twoway_sigma_device());
        let before = |ui: &MainWindow| {
            let g = glass_registry::report(ui, GlassId::PhotoMenu).rect;
            if g.w <= 0.0 {
                return;
            }
            let radius = ui.global::<Theme>().get_radius();
            let shape = GlassShape { x: g.x * s, y: g.y * s, w: g.w * s, h: g.h * s, radius: radius * s };
            let lay = glass::place(&shape, s, [0.0, 0.0], [0, 0], rows);
            let t = Tile { shape, lay, p };
            run.borrow_mut().tile = Some(t);
            glass_registry::set_slot(ui, GlassId::PhotoMenu, GlassSlot {
                on: true,
                fx: g.x,
                fy: g.y,
                fw: g.w,
                fh: g.h,
                clip_x: lay.canvas[0] as i32,
                clip_y: lay.canvas[1] as i32,
                clip_w: lay.canvas[2] as i32,
                clip_h: lay.canvas[3] as i32,
                x: lay.canvas_org[0] as f32 / s,
                y: lay.canvas_org[1] as f32 / s,
                w: lay.canvas[2] as f32 / s,
                h: lay.canvas[3] as f32 / s,
                gen: 0,
            });
        };
        r.ui.set_ctx_x(480.0);
        r.ui.set_ctx_y(40.0);
        crate::photo_menu::show(&r.ui, false);
        r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(100.0, 600.0) });
        let mut px = Vec::new();
        for _ in 0..6 {
            CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
            slint::platform::update_timers_and_animations();
            before(&r.ui);
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            px = read_rgba(gpu, &r.target);
        }
        let g = glass_registry::report(&r.ui, GlassId::PhotoMenu).rect;
        let m = 16.0;
        let rect = [((g.x - m) * s).floor() as u32, ((g.y - m) * s).floor() as u32, ((g.w + 2.0 * m) * s).ceil() as u32, ((g.h + 2.0 * m) * s).ceil() as u32];
        let rect = [rect[0], rect[1], rect[2].min(phys.0 - rect[0]), rect[3].min(phys.1 - rect[1])];
        let mut crop = Vec::with_capacity((rect[2] * rect[3] * 4) as usize);
        for y in rect[1]..rect[1] + rect[3] {
            let i = ((y * phys.0 + rect[0]) * 4) as usize;
            crop.extend_from_slice(&px[i..i + (rect[2] * 4) as usize]);
        }
        let mut icons = String::new();
        for e in E::find_by_element_type_name(&r.ui, "MenuGlyph") {
            let (p, z) = (e.absolute_position(), e.size());
            if z.width >= 1.0 {
                let _ = write!(icons, "{:.2},{:.2};", p.x * s - rect[0] as f32, p.y * s - rect[1] as f32);
            }
        }
        std::fs::write(out.join(format!("menu-{s}.rgba")), &crop).expect("menu");
        std::fs::write(out.join(format!("menu-{s}.txt")), format!("{} {}\n{icons}\n", rect[2], rect[3])).expect("menu size");
        r.ui.set_ctx_open(false);
        r.ui.hide().ok();
        run.borrow_mut().tile = None;
        backdrop::clear_backdrop_hook();
    }
}

// -- R4: every list-like menu, whole, in the menus' glass, at 150 % (`FALCON_LOOK_MENUS=<folder>`) ----------------------
/// Writes `<name>.rgba` and `<name>.txt` (the crop's size) for the photo menu, the Review tile's menu, the Sort menu and
/// the Language list, each open over the picture named by `FALCON_LOOK_MENUS_PHOTO` (a generated picture
/// without it), for the sheet that shows the row icons of every list-like menu. Evidence only: it checks nothing.
pub fn menus(gpu: &Gpu, out: &Path) {
    std::fs::create_dir_all(out).expect("out");
    let s = 1.5f32;
    let photo = std::env::var_os("FALCON_LOOK_MENUS_PHOTO").map(|p| Image::load_from_path(Path::new(&p)).expect("the picture decodes"));
    let kit = GlassKit::new(&gpu.device);
    let mut gr = GlassRenderer::with_kit(kit, 2048, 2048).expect("glass");
    gr.set_atlas_size(2048, 2048);
    let canvas = gr.canvas_texture().clone();
    let run = Rc::new(RefCell::new(MenuRun { gr, tile: None }));
    let p = menu_params(s);
    for name in ["photo", "review", "sort", "language"] {
        {
            let mut r = run.borrow_mut();
            r.gr.prepare(&p);
            r.gr.prepare_backdrop(wgpu::TextureFormat::Rgba8Unorm);
            r.gr.prepare_backdrop_binds(&p);
        }
        backdrop::set_backdrop_hook(vec![canvas.clone()], Box::new(Hook(run.clone())));
        let phys = ((1200.0 * s) as u32, (1000.0 * s) as u32);
        let r = rig(gpu, s, phys);
        r.ui.set_glass_on(true);
        let img = Image::try_from(canvas.clone()).expect("canvas");
        r.ui.set_glass_canvas(img.clone());
        glass_registry::set_canvas(&r.ui, img);
        r.ui.set_info_open(false);
        crate::photo_menu::set_facts(&r.ui, |m| {
            m.header = "sample_0042.jpg".into();
            m.has_finished = true;
            m.has_raw = true;
            m.copy_fmt_label = "Copy JPG".into();
        });
        r.ui.set_reveal_verb("Reveal in File Explorer".into());
        crate::photo_menu::set_facts(&r.ui, |m| m.flag = true);
        let _ = r.draw(gpu, &State { name: "shapes-menus", ..BASE });
        if let Some(ph) = &photo {
            r.ui.set_photo(ph.clone());
        }
        // The menu's host on the glass registry.
        let id = match name {
            "photo" => GlassId::PhotoMenu,
            "review" => GlassId::TileMenu,
            "sort" => GlassId::SortMenu,
            _ => GlassId::LanguageList,
        };
        let geo = |ui: &MainWindow| glass_registry::report(ui, id).rect;
        let rows = glass::twoway_radius(p.twoway_sigma_device());
        let before = |ui: &MainWindow| {
            let g = geo(ui);
            if g.w <= 0.0 {
                return;
            }
            let radius = ui.global::<Theme>().get_radius();
            let shape = GlassShape { x: g.x * s, y: g.y * s, w: g.w * s, h: g.h * s, radius: radius * s };
            let lay = glass::place(&shape, s, [0.0, 0.0], [0, 0], rows);
            run.borrow_mut().tile = Some(Tile { shape, lay, p });
            let slot = GlassSlot {
                on: true,
                fx: g.x,
                fy: g.y,
                fw: g.w,
                fh: g.h,
                clip_x: lay.canvas[0] as i32,
                clip_y: lay.canvas[1] as i32,
                clip_w: lay.canvas[2] as i32,
                clip_h: lay.canvas[3] as i32,
                x: lay.canvas_org[0] as f32 / s,
                y: lay.canvas_org[1] as f32 / s,
                w: lay.canvas[2] as f32 / s,
                h: lay.canvas[3] as f32 / s,
                gen: 0,
            };
            glass_registry::set_slot(ui, id, slot);
        };
        match name {
            "photo" => {
                r.ui.set_ctx_x(480.0);
                r.ui.set_ctx_y(40.0);
                crate::photo_menu::show(&r.ui, false);
            }
            "review" => {
                r.ui.set_sel_ctx_x(480.0);
                r.ui.set_sel_ctx_y(40.0);
                crate::photo_menu::show(&r.ui, true);
            }
            "sort" => r.ui.set_sort_open(true),
            _ => {
                let names: Vec<slint::SharedString> = ["System default", "English", "Deutsch", "Fran\u{e7}ais"].iter().map(|n| (*n).into()).collect();
                r.ui.set_language_options(slint::ModelRc::new(slint::VecModel::from(names)));
                r.ui.set_settings_open(true);
                r.ui.set_language_menu_open(true);
            }
        }
        r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(100.0, 900.0) });
        let mut px = Vec::new();
        for _ in 0..6 {
            CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
            slint::platform::update_timers_and_animations();
            before(&r.ui);
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            px = read_rgba(gpu, &r.target);
        }
        let g = geo(&r.ui);
        println!("MENUS {name}: the menu at {:.1}, {:.1}, {:.1} x {:.1} app px", g.x, g.y, g.w, g.h);
        let m = 16.0;
        let rect = [((g.x - m) * s).floor().max(0.0) as u32, ((g.y - m) * s).floor().max(0.0) as u32, ((g.w + 2.0 * m) * s).ceil() as u32, ((g.h + 2.0 * m) * s).ceil() as u32];
        let rect = [rect[0], rect[1], rect[2].min(phys.0 - rect[0]), rect[3].min(phys.1 - rect[1])];
        let mut crop = Vec::with_capacity((rect[2] * rect[3] * 4) as usize);
        for y in rect[1]..rect[1] + rect[3] {
            let i = ((y * phys.0 + rect[0]) * 4) as usize;
            crop.extend_from_slice(&px[i..i + (rect[2] * 4) as usize]);
        }
        let mut icons = String::new();
        for e in E::find_by_element_type_name(&r.ui, "MenuGlyph") {
            let (p, z) = (e.absolute_position(), e.size());
            if z.width >= 1.0 {
                let _ = write!(icons, "{:.2},{:.2};", p.x * s - rect[0] as f32, p.y * s - rect[1] as f32);
            }
        }
        std::fs::write(out.join(format!("{name}.rgba")), &crop).expect("menu");
        std::fs::write(out.join(format!("{name}.txt")), format!("{} {}\n{icons}\n", rect[2], rect[3])).expect("menu size");
        r.ui.hide().ok();
        run.borrow_mut().tile = None;
        backdrop::clear_backdrop_hook();
    }
}

// ── The glass's corner with its 1 px line, drawn by falcon-gpu over a flat picture, and its 8 times larger reference ──
fn glass_shot(gpu: &Gpu, s: f32) -> Pic {
    // the hunt's shape: app (7, 7, 101, 60), corner 12
    glass_shot_of(gpu, s, (7.0, 7.0, 101.0, 60.0), None)
}

/// One glass shape (`rect`, app px; corner 12) over a flat source at `s`: its box of 120 x 80 app px from the stage's
/// origin, premultiplied. `lift`: the shape held fully under the pointer in the LIFT look with its line at that white
/// (0 = no line), nothing else of the glass changed.
fn glass_shot_of(gpu: &Gpu, s: f32, rect: (f32, f32, f32, f32), lift: Option<f32>) -> Pic {
    let (sw, sh) = ((160.0 * s).ceil() as u32, (110.0 * s).ceil() as u32);
    let flat = vec![[0x4d_u8, 0x4d, 0x4d, 255]; (sw * sh) as usize].concat();
    let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: sw, height: sh, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &flat,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(sw * 4), rows_per_image: Some(sh) },
        wgpu::Extent3d { width: sw, height: sh, depth_or_array_layers: 1 },
    );
    let view = tex.create_view(&Default::default());
    let src = glass::GlassSource { photo: &view, photo_rect: [0.0, 0.0, sw as f32, sh as f32], region: None, outside: [0.04; 3], scrim: [0.0; 4] };
    let shapes = [GlassShape { x: rect.0 * s, y: rect.1 * s, w: rect.2 * s, h: rect.3 * s, radius: 12.0 * s }];
    let cs = glass::canvas_size_for(&shapes, s, 8192);
    let mut r = GlassRenderer::new(&gpu.device, cs.0, cs.1).expect("renderer");
    let mut p = GlassParams { scale: s, frost: glass::Frost::None, tint: Tint::Fixed, curve: FrostCurve::UNIFORM, sheen: false, shadow: false, ..Default::default() };
    if let Some(stroke) = lift {
        p.hover_look = HoverLook::Lift { stroke, shadow: 0.0 };
        p.hover[0] = 1.0;
    }
    let tiles = r.render(&gpu.queue, &src, &shapes, &p).expect("render");
    let all = read_rgba(gpu, r.canvas_texture());
    let t = tiles[0];
    // the shape's own box, from its stage origin (device px), straight alpha premultiplied for the averaging
    let (bw, bh) = ((120.0 * s).ceil() as u32, (80.0 * s).ceil() as u32);
    let mut px = Vec::with_capacity((bw * bh * 4) as usize);
    for y in 0..bh {
        for x in 0..bw {
            let cx = t.canvas[0] as i64 + i64::from(x) - t.stage_origin[0] as i64;
            let cy = t.canvas[1] as i64 + i64::from(y) - t.stage_origin[1] as i64;
            let inside = cx >= t.canvas[0] as i64 && cy >= t.canvas[1] as i64 && cx < (t.canvas[0] + t.canvas[2]) as i64 && cy < (t.canvas[1] + t.canvas[3]) as i64;
            let q = if inside {
                let i = ((cy as u32 * cs.0 + cx as u32) * 4) as usize;
                [all[i], all[i + 1], all[i + 2], all[i + 3]]
            } else {
                [0; 4]
            };
            let a = u32::from(q[3]);
            px.extend_from_slice(&[(u32::from(q[0]) * a / 255) as u8, (u32::from(q[1]) * a / 255) as u8, (u32::from(q[2]) * a / 255) as u8, q[3]]);
        }
    }
    Pic { w: bw, h: bh, px }
}

fn glass_line(gpu: &Gpu, out: &Path, report: &mut String) {
    for &s in &SCALES {
        let a = glass_shot(gpu, s);
        let big = glass_shot(gpu, s * SS as f32);
        let mut acc = vec![0u32; (a.w * a.h * 4) as usize];
        for y in 0..a.h * SS {
            for x in 0..a.w * SS {
                if x >= big.w || y >= big.h {
                    continue;
                }
                let q = big.at(x, y);
                let o = (((y / SS) * a.w + x / SS) * 4) as usize;
                for c in 0..4 {
                    acc[o + c] += u32::from(q[c]);
                }
            }
        }
        let n = SS * SS;
        let r = Pic { w: a.w, h: a.h, px: acc.iter().map(|&v| ((v + n / 2) / n) as u8).collect() };
        let (max, mean, _) = errors(&a, &r, s, (0.0, 0.0, 120.0, 80.0));
        let line = format!("SHAPES @{s}: the glass's corner and its line, largest error {max:.3}, mean on its edges {mean:.3}\n");
        print!("{line}");
        *report += &line;
        std::fs::write(out.join(format!("glass-{s}.rgba")), &a.px).expect("glass");
        std::fs::write(out.join(format!("glassref-{s}.rgba")), &r.px).expect("glass ref");
        std::fs::write(out.join(format!("glass-{s}.txt")), format!("{} {}", a.w, a.h)).expect("glass size");
    }
}

// ── R5 ("layers" 2): text and icons inside a layer against the same things drawn directly ─────────────────────────────

/// The hosts of [`fx::Layers`]: (name, the piece's y, its size, the parts read (x, y, w, h) inside it), app px. The parts
/// hold the text and the icons and keep clear of the host's rounded corners and of its edge.
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
const LAYER_HOSTS: &[(&str, f32, (f32, f32), &[(f32, f32, f32, f32)])] = &[
    ("a panel's lines", 20.0, (190.0, 66.0), &[(10.0, 6.0, 170.0, 54.0)]),
    ("a menu's rows", 106.0, (190.0, 66.0), &[(12.0, 4.0, 174.0, 58.0)]),
    ("a tile's badges", 192.0, (120.0, 80.0), &[(92.0, 4.0, 22.0, 20.0), (70.0, 58.0, 44.0, 18.0)]),
];
/// Where the pieces sit, as an offset of every piece both ways (app px): on whole real pixels at every scale; an odd
/// place (a quarter, a half or three quarters of a real pixel at 125, 150 and 175 %); half an app pixel (a half real
/// pixel at 100 %).
const LAYER_PLACES: &[(&str, f32)] = &[("even", 0.0), ("odd", 1.0), ("half", 0.5)];
/// The directly drawn twin stands this far right of its host: a whole number of real pixels at every scale.
const LAYER_TWIN_DX: f32 = 240.0;

/// The layers' fixture at `s`, drawn at each of [`LAYER_PLACES`] in turn in ONE window: from the second place on, each
/// host has a cached layer drawn for another part of a pixel and nothing in it has changed.
fn layers_shots(gpu: &Gpu, s: f32) -> Vec<Pic> {
    let phys = ((500.0 * s).ceil() as u32, (300.0 * s).ceil() as u32);
    let renderer = FemtoVGWGPURenderer::new(gpu.instance.clone(), gpu.device.clone(), gpu.queue.clone()).expect("renderer");
    let adapter = Rc::new_cyclic(|weak: &Weak<Headless>| {
        let weak: Weak<dyn WindowAdapter> = weak.clone();
        Headless { window: slint::Window::new(weak), renderer, size: Cell::new(slint::PhysicalSize::new(phys.0, phys.1)) }
    });
    NEXT.with(|n| *n.borrow_mut() = Some(adapter.clone()));
    let ui = fx::Layers::new().expect("the layers' fixture");
    adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: s });
    adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(phys.0 as f32 / s, phys.1 as f32 / s) });
    ui.global::<fx::Theme>().set_device_scale(s);
    ui.set_thumb(thumb());
    ui.show().expect("show");
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: phys.0, height: phys.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut pics = vec![];
    for &(_, d) in LAYER_PLACES {
        ui.set_d(d);
        let mut px = Vec::new();
        for _ in 0..3 {
            CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
            slint::platform::update_timers_and_animations();
            adapter.renderer.render_to_texture(&target).expect("render");
            px = read_rgba(gpu, &target);
        }
        pics.push(Pic { w: phys.0, h: phys.1, px });
    }
    ui.hide().ok();
    pics
}

/// R5's pixel test and finish line: at every scale and place, the text and icons inside each host are the pixels of the
/// same things drawn directly. Per host it prints the largest difference (of 255) and how many pixels differ by more
/// than 2; with `check`, any pixel that differs by more than 1 fails (1 of 255: a layer is blended once more), and so
/// does a scale between 100 and 200 % at which no layer was drawn again for its host's new place. Each place is drawn
/// three frames: in the first the hosts have just moved (their layers go back resampled, as while anything moves), in
/// the second they are at rest and are drawn again, and the last is read.
/// Falsifier: `layer_place` in the vendored renderer's `itemrenderer.rs` answers `None` (every layer drawn from its own
/// origin and resampled, as upstream does).
fn layers(gpu: &Gpu, out: &Path, report: &mut String, failures: &mut Vec<String>, check: bool) {
    for &s in &SCALES {
        i_slint_renderer_femtovg::reset_layer_stats();
        let pics = layers_shots(gpu, s);
        let moved = i_slint_renderer_femtovg::layer_stats();
        let line = format!("SHAPES R5 @{s}: {} layers drawn over the three places (three frames each), {} of them again for a host at rest on another part of a pixel; {} times a layer went back resampled in the frame of a move
", moved.rendered, moved.rephased, moved.resampled);
        print!("{line}");
        *report += &line;
        if check && s > 1.0 && s < 2.0 && moved.rephased == 0 {
            failures.push(format!("layers @{s}: no layer was drawn again after its host moved by a part of a pixel"));
        }
        for (&(place, d), p) in LAYER_PLACES.iter().zip(&pics) {
            std::fs::write(out.join(format!("layers-{s}-{place}.rgba")), &p.px).expect("layers");
            std::fs::write(out.join(format!("layers-{s}.txt")), format!("{} {}", p.w, p.h)).expect("layers size");
            let dx = (LAYER_TWIN_DX * s).round() as u32;
            let mut cells = vec![];
            for &(host, y, _, parts) in LAYER_HOSTS {
                let (mut max, mut n) = (0i32, 0usize);
                for &(px, py, pw, ph) in parts {
                    let (x0, y0) = (((20.0 + d + px) * s).ceil() as u32, ((y + d + py) * s).ceil() as u32);
                    let (x1, y1) = (((20.0 + d + px + pw) * s).floor() as u32, ((y + d + py + ph) * s).floor() as u32);
                    for yy in y0..y1 {
                        for xx in x0..x1 {
                            let (a, b) = (p.at(xx, yy), p.at(xx + dx, yy));
                            let e = (0..3).map(|c| (i32::from(a[c]) - i32::from(b[c])).abs()).max().unwrap_or(0);
                            max = max.max(e);
                            n += usize::from(e > 2);
                        }
                    }
                }
                cells.push(format!("{host} {max} ({n} px)"));
                if check && max > 1 {
                    failures.push(format!("layers @{s}, {place} place: {host} in their layer differ from the same drawn directly by {max} of 255 ({n} pixels by more than 2)"));
                }
            }
            let line = format!("SHAPES R5 @{s}, {place} place: in a layer against drawn directly, largest difference of 255 (pixels over 2): {}\n", cells.join("; "));
            print!("{line}");
            *report += &line;
        }
    }
}

/// R5 in the real main window (Glass off), each thing drawn as upstream draws layers (`set_aligned_layers(false)`,
/// BEFORE) and on whole pixels (AFTER):
/// - the photo menu opened at an odd place (481, 41) and the filmstrip moved by half an app pixel, at 150 and 125 %:
///   the frames (`layers-menu-<s>-before.rgba` ...), how many pixels differ, and how many of the text's and icons'
///   pixels are at full ink (within 10 % of the text white), a count that resampling lowers;
/// - what a moving host costs at 150 %: the filmstrip scrolled by a part of a pixel per frame, the Settings panel
///   and the info panel opened and closed, the photo menu opened, the grid scrolled the same way: per frame the wall time (render and GPU
///   completion), median and largest of each run, the median of five runs; and how many layers were drawn again.
fn layers_window(gpu: &Gpu, out: &Path, report: &mut String) {
    use i_slint_renderer_femtovg::{layer_stats, reset_layer_stats, set_aligned_layers};
    let mut say = |line: String| {
        print!("{line}");
        *report += &line;
    };
    for &s in &[1.5f32, 1.25] {
        let phys = ((1200.0 * s) as u32, (800.0 * s) as u32);
        let r = rig(gpu, s, phys);
        r.ui.set_info_open(false);
        crate::photo_menu::set_facts(&r.ui, |m| {
            m.header = "sample_0042.jpg".into();
            m.has_finished = true;
            m.has_raw = true;
        });
        r.ui.set_ctx_x(481.0);
        r.ui.set_ctx_y(41.0);
        crate::photo_menu::show(&r.ui, false);
        r.ui.set_film_offset_px(phys.0 as f32 / s / 2.0 - 4.0 * 128.0 - 60.0 + 0.5);
        let st = State { name: "layers-window", ..BASE };
        set_aligned_layers(false);
        let before = r.draw(gpu, &st);
        set_aligned_layers(true);
        // (twice three frames: a layer inside a layer comes to rest a frame after the one round it)
        let _ = r.draw(gpu, &st);
        let after = r.draw(gpu, &st);
        std::fs::write(out.join(format!("layers-window-{s}-before.rgba")), &before).expect("before");
        std::fs::write(out.join(format!("layers-window-{s}-after.rgba")), &after).expect("after");
        std::fs::write(out.join(format!("layers-window-{s}.txt")), format!("{} {}", phys.0, phys.1)).expect("size");
        let g = glass_registry::report(&r.ui, GlassId::PhotoMenu).rect;
        let film = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&r.ui, "FilmThumb").next().map(|e| e.absolute_position().y).unwrap_or(0.0);
        for (what, x0, y0, x1, y1) in [("the photo menu", g.x, g.y, g.x + g.w, g.y + g.h), ("the filmstrip's tiles", 0.0, film, phys.0 as f32 / s, film + 80.0)] {
            let (x0, y0, x1, y1) = ((x0 * s).ceil() as u32, (y0 * s).ceil() as u32, ((x1 * s) as u32).min(phys.0), ((y1 * s) as u32).min(phys.1));
            let (mut differ, mut max, mut full_b, mut full_a) = (0usize, 0i32, 0usize, 0usize);
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = ((y * phys.0 + x) * 4) as usize;
                    let e = (0..3).map(|c| (i32::from(before[i + c]) - i32::from(after[i + c])).abs()).max().unwrap_or(0);
                    differ += usize::from(e > 2);
                    max = max.max(e);
                    full_b += usize::from(before[i..i + 3].iter().all(|&v| v >= 222));
                    full_a += usize::from(after[i..i + 3].iter().all(|&v| v >= 222));
                }
            }
            say(format!("SHAPES R5 window @{s}: {what} at ({x0}, {y0}) to ({x1}, {y1}) real px: {differ} pixels differ (largest {max} of 255); pixels at full ink before {full_b}, after {full_a}\n"));
        }
        r.ui.hide().ok();
    }
    // What a moving host costs.
    let s = 1.5f32;
    let phys = ((1200.0 * s) as u32, (800.0 * s) as u32);
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    let mut rows: Vec<(&str, [f64; 2], [f64; 2], [u64; 2], [u64; 2], u64)> = vec![];
    for (ci, case) in ["the filmstrip scrolling", "Settings opening and closing", "the info panel opening and closing", "the photo menu opening", "the grid scrolling"].into_iter().enumerate() {
        let (mut med, mut top, mut drawn, mut again, mut soft) = ([0f64; 2], [0f64; 2], [0u64; 2], [0u64; 2], 0u64);
        for (mi, on) in [false, true].into_iter().enumerate() {
            set_aligned_layers(on);
            let (mut meds, mut tops) = (vec![], vec![]);
            for _ in 0..5 {
                let r = rig(gpu, s, phys);
                r.ui.set_info_open(false);
                let _ = r.draw(gpu, &State { name: "layers-cost", grid: ci == 4, ..BASE });
                reset_layer_stats();
                let mut t = vec![];
                let base = phys.0 as f32 / s / 2.0 - 4.0 * 128.0 - 60.0;
                for f in 0..60 {
                    match ci {
                        0 => r.ui.set_film_offset_px(base - f as f32 * 2.3),
                        1 if f == 0 => r.ui.set_settings_open(true),
                        1 if f == 30 => r.ui.set_settings_open(false),
                        2 if f == 0 => r.ui.set_info_open(true),
                        2 if f == 30 => r.ui.set_info_open(false),
                        3 if f == 0 => {
                            r.ui.set_ctx_x(481.0);
                            r.ui.set_ctx_y(41.0);
                            crate::photo_menu::show(&r.ui, false);
                        }
                        4 => r.ui.set_grid_vp_y(-(f as f32) * 2.3),
                        _ => {}
                    }
                    CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
                    slint::platform::update_timers_and_animations();
                    let t0 = std::time::Instant::now();
                    r.adapter.renderer.render_to_texture(&r.target).expect("render");
                    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
                    t.push(t0.elapsed().as_secs_f64() * 1000.0);
                }
                let st = layer_stats();
                drawn[mi] = st.rendered;
                again[mi] = st.rephased;
                soft = st.resampled;
                t.sort_by(f64::total_cmp);
                meds.push(t[t.len() / 2]);
                tops.push(t[t.len() - 1]);
                r.ui.hide().ok();
            }
            meds.sort_by(f64::total_cmp);
            tops.sort_by(f64::total_cmp);
            med[mi] = meds[2];
            top[mi] = tops[2];
        }
        rows.push((case, med, top, drawn, again, soft));
    }
    set_aligned_layers(true);
    for (case, med, top, drawn, again, soft) in rows {
        say(format!(
            "SHAPES R5 cost @1.5, 60 frames (the window 1800 x 1200): {case}: a frame's median / largest {:.2} / {:.2} ms before, {:.2} / {:.2} ms after; layers drawn {} before, {} after ({} of them for a host at rest on a new part of a pixel; {} times a moving host's layer went back resampled)\n",
            med[0], top[0], med[1], top[1], drawn[0], drawn[1], again[1], soft
        ));
    }
}

// ── R6 ("glass-edges" 1): the glass's inner line alone ────────────────────────────────────────────────────────────────

/// The shape of [`glass_edges`], app px: its left and bottom edges fall on half a real pixel at 150 % (a quarter or
/// three quarters at 125 and 175 %) and its top and right edges on whole ones, so each pair of sides with the same
/// light (left and top, right and bottom) has one edge on a whole pixel and one on a part of a pixel.
const EDGE_RECT: (f32, f32, f32, f32) = (7.0, 8.0, 101.0, 59.0);
/// The line's white in the two shots of [`glass_edges`] (the LIFT look's own line, drawn where the line at rest is).
const EDGE_LINE: f32 = 0.4;

/// The line's share of each pixel of the shape's box at `sc` (0 = no line, 1 = the pixel wholly in the line): the
/// glass drawn with the line at [`EDGE_LINE`] less the glass drawn with no line, over what a pixel wholly in the line
/// gains (the lit edge, the body and the coverage are the same in both and drop out).
fn glass_line_share(gpu: &Gpu, sc: f32) -> (Vec<f64>, u32, u32) {
    let (none, with) = (glass_shot_of(gpu, sc, EDGE_RECT, Some(0.0)), glass_shot_of(gpu, sc, EDGE_RECT, Some(EDGE_LINE)));
    let mid = none.at(((EDGE_RECT.0 + EDGE_RECT.2 / 2.0) * sc) as u32, ((EDGE_RECT.1 + EDGE_RECT.3 / 2.0) * sc) as u32);
    let full = f64::from(EDGE_LINE) * (255.0 - f64::from(mid[0]));
    let share = (0..none.w * none.h).map(|i| (f64::from(with.px[(i * 4) as usize]) - f64::from(none.px[(i * 4) as usize])) / full).collect();
    (share, none.w, none.h)
}

/// R6's pixel test and finish line. Per scale: the line's WEIGHT across each straight side at its middle (the sum of
/// the line's share over the pixels across the edge, in real px: a line of 1 app px weighs the scale), and the largest
/// difference of the line's share, anywhere in the shape (its corners first), from the exact share (the same two
/// shots 8 times larger, each 8 x 8 block averaged). With `check`: every side weighs the scale within 0.06 real px
/// (so the two sides of each pair weigh the same), and no pixel is further than 0.15 from exact (a hard inner side
/// leaves pixels half a line off).
/// Falsifier: the line's inner side cut hard again in `glass.wgsl` (`inner` set to 0 where the pixel's centre is in
/// the line and 1 where it is not).
fn glass_edges(gpu: &Gpu, report: &mut String, failures: &mut Vec<String>, check: bool) {
    for &s in &SCALES {
        let (app, w, h) = glass_line_share(gpu, s);
        let (big, bw, bh) = glass_line_share(gpu, s * SS as f32);
        let mut exact = vec![0f64; (w * h) as usize];
        for y in 0..(h * SS).min(bh) {
            for x in 0..(w * SS).min(bw) {
                exact[((y / SS) * w + x / SS) as usize] += big[(y * bw + x) as usize] / f64::from(SS * SS);
            }
        }
        let (x0, y0, x1, y1) = (EDGE_RECT.0 * s, EDGE_RECT.1 * s, (EDGE_RECT.0 + EDGE_RECT.2) * s, (EDGE_RECT.1 + EDGE_RECT.3) * s);
        let (mx, my) = (((x0 + x1) / 2.0) as u32, ((y0 + y1) / 2.0) as u32);
        let reach = (4.0 * s).ceil() as u32;
        let at = |v: &[f64], x: u32, y: u32| v[(y * w + x) as usize];
        let weights = |v: &[f64]| -> [f64; 4] {
            [
                (x0 as u32 - 1..x0 as u32 + reach).map(|x| at(v, x, my)).sum(),
                (y0 as u32 - 1..y0 as u32 + reach).map(|y| at(v, mx, y)).sum(),
                (x1.ceil() as u32 - reach..x1.ceil() as u32 + 1).map(|x| at(v, x, my)).sum(),
                (y1.ceil() as u32 - reach..y1.ceil() as u32 + 1).map(|y| at(v, mx, y)).sum(),
            ]
        };
        let (wa, we) = (weights(&app), weights(&exact));
        let step = app.iter().zip(&exact).map(|(a, e)| (a - e).abs()).fold(0.0, f64::max);
        let line = format!(
            "SHAPES R6 @{s}: the glass's inner line, its weight in real px across the left / top / right / bottom side {:.2} / {:.2} / {:.2} / {:.2} (exact {:.2} / {:.2} / {:.2} / {:.2}); the line's share of a pixel, largest difference from exact {step:.3}\n",
            wa[0], wa[1], wa[2], wa[3], we[0], we[1], we[2], we[3]
        );
        print!("{line}");
        *report += &line;
        if check {
            for (side, v) in ["left", "top", "right", "bottom"].iter().zip(wa) {
                if (v - f64::from(s)).abs() > 0.06 {
                    failures.push(format!("glass @{s}: the inner line weighs {v:.2} real px across the {side} side ({s:.2} is a line of 1 app px)"));
                }
            }
            if step > 0.15 {
                failures.push(format!("glass @{s}: the inner line's share of a pixel is {step:.3} from exact (at most 0.15: a hard inner side)"));
            }
        }
    }
}

// ── R3: a path that changes every frame, and the photo menu's first open and steady frame ───────────────────────────
fn animated(gpu: &Gpu, report: &mut String, failures: &mut Vec<String>, check: bool) {
    let s = 1.5f32;
    let phys = (90u32, 90u32);
    let renderer = FemtoVGWGPURenderer::new(gpu.instance.clone(), gpu.device.clone(), gpu.queue.clone()).expect("renderer");
    let adapter = Rc::new_cyclic(|weak: &Weak<Headless>| {
        let weak: Weak<dyn WindowAdapter> = weak.clone();
        Headless { window: slint::Window::new(weak), renderer, size: Cell::new(slint::PhysicalSize::new(phys.0, phys.1)) }
    });
    NEXT.with(|n| *n.borrow_mut() = Some(adapter.clone()));
    let ui = fx::Anim::new().expect("anim");
    adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: s });
    adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(phys.0 as f32 / s, phys.1 as f32 / s) });
    ui.show().expect("show");
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: phys.0, height: phys.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    i_slint_renderer_femtovg::reset_exact_paths_stats();
    let mut times = vec![];
    let mut after_ten = None;
    for f in 0..120 {
        ui.set_t(f as f32);
        CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
        slint::platform::update_timers_and_animations();
        let t0 = std::time::Instant::now();
        adapter.renderer.render_to_texture(&target).expect("render");
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
        if f == 9 {
            after_ten = Some(i_slint_renderer_femtovg::exact_paths_stats());
        }
    }
    let end = i_slint_renderer_femtovg::exact_paths_stats();
    let ten = after_ten.expect("ten frames");
    times.sort_by(f64::total_cmp);
    let line = format!(
        "SHAPES R3 @1.5: a path changing every frame, 120 frames: masks rasterised {} ({} in the first 10), drawn as masks {}, sent to the path route {}; the atlas holds {} masks in {} page(s); frame time median {:.3} ms, largest {:.3} ms\n",
        end.rasterised, ten.rasterised, end.drawn, end.fallbacks, end.entries, end.pages, times[times.len() / 2], times[times.len() - 1]
    );
    print!("{line}");
    *report += &line;
    if check && (end.rasterised > ten.rasterised + 2 || end.entries > 16) {
        failures.push(format!("shapes: a path changing every frame kept rasterising ({} masks, {} in the first 10 frames; {} held)", end.rasterised, ten.rasterised, end.entries));
    }
    ui.hide().ok();
}

// ── The rest frame: a shape that stops moving is drawn by its mask with no repaint asked from outside ────────────────

/// A10, the rest frame (`exact_paths.rs`, the streak rule; `itemrenderer.rs`, `draw_path`). At 150 %, a path drawn
/// directly and the same path inside a layer are slid through five sub-pixel places, one a frame, and then left alone:
/// from then on a frame is drawn only when one has been asked for (`Headless::request_redraw`), as the app's event loop
/// does. It prints how many frames followed the last move, which route drew the paths in the last of them
/// (`exact_paths_stats`), how far that frame is from the same window drawn at rest from the start, and how many frames
/// were asked for over an idle stretch of 60 ticks after it; then the same counts for the real main window after its
/// filmstrip is scrolled by parts of a pixel. With `check` (expect word `rest`): the last frame draws both paths by their
/// masks and none by the path route, it equals the window drawn at rest byte for byte, and no frame is asked for while
/// idle (both windows).
/// Falsifier: the request in `draw_path` (`itemrenderer.rs`, the `streak_fell_back` branch) removed: no frame follows the
/// last move, so the last frame has the paths on the path route and differs from the window drawn at rest.
fn rest_frame(gpu: &Gpu, report: &mut String, failures: &mut Vec<String>, check: bool) {
    use i_slint_renderer_femtovg::{exact_paths_stats, reset_exact_paths_stats, ExactPathsStats};
    let mut say = |line: String| {
        print!("{line}");
        *report += &line;
    };
    let s = 1.5f32;
    let phys = (150u32, 66u32);
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: phys.0, height: phys.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let open = |dx: f32| {
        let renderer = FemtoVGWGPURenderer::new(gpu.instance.clone(), gpu.device.clone(), gpu.queue.clone()).expect("renderer");
        let adapter = Rc::new_cyclic(|weak: &Weak<Headless>| {
            let weak: Weak<dyn WindowAdapter> = weak.clone();
            Headless { window: slint::Window::new(weak), renderer, size: Cell::new(slint::PhysicalSize::new(phys.0, phys.1)) }
        });
        NEXT.with(|n| *n.borrow_mut() = Some(adapter.clone()));
        let ui = fx::Rest::new().expect("rest");
        adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: s });
        adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(phys.0 as f32 / s, phys.1 as f32 / s) });
        ui.set_dx(dx);
        ui.show().expect("show");
        (adapter, ui)
    };
    let tick = || {
        CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
        slint::platform::update_timers_and_animations();
    };
    // One frame; what asks for a frame from its start on is counted afresh.
    let render = |adapter: &Headless, tex: &wgpu::Texture| -> ExactPathsStats {
        REDRAWS.with(|r| r.set(0));
        reset_exact_paths_stats();
        adapter.renderer.render_to_texture(tex).expect("render");
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        exact_paths_stats()
    };
    // Left alone: a frame each time one was asked for (at most ten), then the idle stretch. (frames, idle asks, last stats)
    let settle = |adapter: &Headless, tex: &wgpu::Texture, mut last: ExactPathsStats| -> (u32, u32, ExactPathsStats) {
        let mut after = 0;
        loop {
            tick();
            if REDRAWS.with(Cell::get) == 0 || after >= 10 {
                break;
            }
            last = render(adapter, tex);
            after += 1;
        }
        REDRAWS.with(|r| r.set(0));
        let mut idle = 0;
        for _ in 0..60 {
            tick();
            idle += REDRAWS.with(|r| r.replace(0));
        }
        (after, idle, last)
    };
    let step = 0.37f32;
    let (adapter, ui) = open(0.0);
    let mut last = ExactPathsStats::default();
    for f in 0..5 {
        ui.set_dx(f as f32 * step);
        tick();
        last = render(&adapter, &target);
    }
    let (after, idle, last) = settle(&adapter, &target, last);
    let moved = read_rgba(gpu, &target);
    ui.hide().ok();
    drop((ui, adapter));
    let (adapter, ui) = open(4.0 * step);
    tick();
    let _ = render(&adapter, &target);
    let still = read_rgba(gpu, &target);
    ui.hide().ok();
    drop((ui, adapter));
    let (differ, max) = moved.chunks(4).zip(still.chunks(4)).fold((0usize, 0i32), |(n, m), (a, b)| {
        let e = (0..4).map(|c| (i32::from(a[c]) - i32::from(b[c])).abs()).max().unwrap_or(0);
        (n + usize::from(e > 0), m.max(e))
    });
    say(format!(
        "SHAPES REST @1.5: two paths (one in a layer) slid through 5 sub-pixel places, then left alone: {after} frame(s) followed the last move; in the last frame {} drawn by masks, {} sent to the path route; against the window drawn at rest {differ} pixels differ (largest {max} of 255); frames asked for over 60 idle ticks after: {idle}\n",
        last.drawn, last.fallbacks
    ));
    if check {
        if last.fallbacks > 0 || last.drawn < 2 {
            failures.push(format!("rest: the last frame after the move drew {} path(s) by masks and sent {} to the path route (both by masks expected)", last.drawn, last.fallbacks));
        }
        if differ > 0 {
            failures.push(format!("rest: the last frame after the move differs from the window drawn at rest at {differ} pixels (largest {max} of 255)"));
        }
        if idle > 0 {
            failures.push(format!("rest: the window at rest asked for {idle} frame(s) over 60 idle ticks"));
        }
    }
    // The real main window: the filmstrip scrolled by parts of a pixel for five frames, then left alone.
    let phys = ((1200.0 * s) as u32, (800.0 * s) as u32);
    let r = rig(gpu, s, phys);
    r.ui.set_info_open(false);
    let _ = r.draw(gpu, &State { name: "rest-window", ..BASE });
    let base = phys.0 as f32 / s / 2.0 - 4.0 * 128.0 - 60.0;
    let mut last = ExactPathsStats::default();
    for f in 0..5 {
        r.ui.set_film_offset_px(base - f as f32 * 2.3);
        tick();
        last = render(&r.adapter, &r.target);
    }
    let (after, idle, last) = settle(&r.adapter, &r.target, last);
    r.ui.hide().ok();
    say(format!(
        "SHAPES REST @1.5: the main window (1800 x 1200), the filmstrip scrolled by 2.3 app px a frame for 5 frames, then left alone: {after} frame(s) followed the last move; in the last frame {} paths drawn by masks, {} sent to the path route; frames asked for over 60 idle ticks after: {idle}\n",
        last.drawn, last.fallbacks
    ));
    if check && idle > 0 {
        failures.push(format!("rest: the main window at rest asked for {idle} frame(s) over 60 idle ticks"));
    }
}

/// A window of `phys` real pixels for a small fixture: the adapter the next window made is given, and its target.
fn small_window(gpu: &Gpu, phys: (u32, u32)) -> (Rc<Headless>, wgpu::Texture) {
    let renderer = FemtoVGWGPURenderer::new(gpu.instance.clone(), gpu.device.clone(), gpu.queue.clone()).expect("renderer");
    let adapter = Rc::new_cyclic(|weak: &Weak<Headless>| {
        let weak: Weak<dyn WindowAdapter> = weak.clone();
        Headless { window: slint::Window::new(weak), renderer, size: Cell::new(slint::PhysicalSize::new(phys.0, phys.1)) }
    });
    NEXT.with(|n| *n.borrow_mut() = Some(adapter.clone()));
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: phys.0, height: phys.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    (adapter, target)
}

/// The scale and size given to a [`small_window`]'s window (after its component is made).
fn small_scale(adapter: &Headless, s: f32, phys: (u32, u32)) {
    adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: s });
    adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(phys.0 as f32 / s, phys.1 as f32 / s) });
}

/// One frame of a [`small_window`], read back.
fn small_frame(gpu: &Gpu, adapter: &Headless, target: &wgpu::Texture, phys: (u32, u32)) -> Pic {
    CLOCK.with(|c| c.set(c.get() + Duration::from_secs(1)));
    slint::platform::update_timers_and_animations();
    adapter.renderer.render_to_texture(target).expect("render");
    Pic { w: phys.0, h: phys.1, px: read_rgba(gpu, target) }
}

/// The shadow the design asks for, as alpha 0 .. 1 per real pixel of a `w` x `h` picture: the rounded rectangle's
/// coverage (4 x 4 points a pixel) blurred by the Gaussian of `sigma` real px (taps out to 5 sigma), computed here.
fn gaussian_shadow(w: usize, h: usize, rect: (f32, f32, f32, f32), radius: f32, sigma: f32) -> Vec<f32> {
    let (x0, y0, x1, y1) = (rect.0, rect.1, rect.0 + rect.2, rect.1 + rect.3);
    let inside = |x: f32, y: f32| -> bool {
        if x < x0 || x > x1 || y < y0 || y > y1 {
            return false;
        }
        let cx = x.clamp(x0 + radius, x1 - radius);
        let cy = y.clamp(y0 + radius, y1 - radius);
        (x - cx).powi(2) + (y - cy).powi(2) <= radius * radius
    };
    let mut cov = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut n = 0;
            for j in 0..4 {
                for i in 0..4 {
                    n += u32::from(inside(x as f32 + (i as f32 + 0.5) / 4.0, y as f32 + (j as f32 + 0.5) / 4.0));
                }
            }
            cov[y * w + x] = n as f32 / 16.0;
        }
    }
    let r = (5.0 * sigma).ceil() as i64;
    let k: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = k.iter().sum();
    let pass = |src: &[f32], dx: i64, dy: i64| -> Vec<f32> {
        let mut out = vec![0f32; w * h];
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                let mut a = 0f32;
                for (t, kv) in k.iter().enumerate() {
                    let (sx, sy) = (x + (t as i64 - r) * dx, y + (t as i64 - r) * dy);
                    if sx >= 0 && sy >= 0 && sx < w as i64 && sy < h as i64 {
                        a += kv * src[sy as usize * w + sx as usize];
                    }
                }
                out[y as usize * w + x as usize] = a / sum;
            }
        }
        out
    };
    pass(&pass(&cov, 1, 0), 0, 1)
}

/// `FALCON_LOOK_SHAPES_ONLY=shadow`: A SHADOW FALLS OFF AS ITS BLUR ASKS. `fx::Shadow`: a white 60 x 60 rounded
/// rectangle on white with a 12 px blur in full black, so every pixel outside the shape reads the shadow's alpha.
/// Beside it the shadow the design asks for ([`gaussian_shadow`]: sigma = blur / 2, as CSS and Slint define a blur).
/// Per scale: the alpha at 0, 3, 6, 9, 12, 15 and 18 app px out from the middle of the right side, drawn and asked
/// for; the largest difference over every pixel outside the shape; where the shadow ends (the first pixel out from
/// the side under half a level); and how far out the 5 % contour lies along the corner's diagonal as a share of its
/// distance from the side (a contour that follows the corner reads the same as the design's; a squarish one reads
/// more). The largest difference must be under 0.015 (4 levels of 255); 17 November 2026: 1 to 2 levels at every
/// scale, the shadow ending 15.3 to 16.5 app px out, the corner's contour 0.85.
/// FALSIFIER (run): femtovg's blur filter back on upstream's cut bell (`wgpu.rs`, `gaussian_blur_filter`: the sigma
/// `sigma.min(8.)`; `shader.wgsl`, `renderFilteredImage`: `ceil(1.5 * sigma)` taps, at most 12) and the shadow's
/// texture back on upstream's room (`itemrenderer.rs`, `draw_box_shadow`: `pad` = the blur): 16 to 43 levels, the
/// shadow ending 5.5 to 8.8 app px out.
fn shadow_falloff(gpu: &Gpu, report: &mut String, failures: &mut Vec<String>) {
    let mut say = |line: String| {
        print!("{line}");
        *report += &line;
    };
    for &s in &SCALES {
        let phys = ((150.0 * s).ceil() as u32, (150.0 * s).ceil() as u32);
        let (adapter, target) = small_window(gpu, phys);
        let ui = fx::Shadow::new().expect("shadow");
        small_scale(&adapter, s, phys);
        ui.show().expect("show");
        let p = small_frame(gpu, &adapter, &target, phys);
        ui.hide().ok();
        let (w, h) = (p.w as usize, p.h as usize);
        let want = gaussian_shadow(w, h, (45.0 * s, 45.0 * s, 60.0 * s, 60.0 * s), 8.0 * s, 6.0 * s);
        let got = |x: usize, y: usize| 1.0 - f32::from(p.at(x as u32, y as u32)[0]) / 255.0;
        let outside = |x: usize, y: usize| {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            fx < 45.0 * s - 1.0 || fx > 105.0 * s + 1.0 || fy < 45.0 * s - 1.0 || fy > 105.0 * s + 1.0
        };
        let mut worst = 0f32;
        for y in 0..h {
            for x in 0..w {
                if outside(x, y) {
                    worst = worst.max((got(x, y) - want[y * w + x]).abs());
                }
            }
        }
        let yc = (75.0 * s) as usize;
        let side = (105.0 * s).ceil() as usize;
        let prof = |f: &dyn Fn(usize, usize) -> f32| -> String {
            [0.0f32, 3.0, 6.0, 9.0, 12.0, 15.0, 18.0].iter().map(|d| format!("{:.1}", 100.0 * f(side + (d * s).round() as usize, yc))).collect::<Vec<_>>().join(" ")
        };
        let wanted = |x: usize, y: usize| want[y * w + x];
        let ends = |f: &dyn Fn(usize, usize) -> f32| -> f32 { (side..w).find(|&x| f(x, yc) < 0.5 / 255.0).map_or(f32::NAN, |x| (x - side) as f32 / s) };
        // Bilinear, at a place in real px (pixel centres at .5).
        let sample = |f: &dyn Fn(usize, usize) -> f32, x: f32, y: f32| -> f32 {
            let (fx, fy) = (x - 0.5, y - 0.5);
            let (ix, iy) = (fx.floor() as usize, fy.floor() as usize);
            let (tx, ty) = (fx - ix as f32, fy - iy as f32);
            f(ix, iy) * (1.0 - tx) * (1.0 - ty) + f(ix + 1, iy) * tx * (1.0 - ty) + f(ix, iy + 1) * (1.0 - tx) * ty + f(ix + 1, iy + 1) * tx * ty
        };
        // How far out from the shape's outline alpha falls to 5 %, along (dx, dy) from (x, y), in real px.
        let reach = |f: &dyn Fn(usize, usize) -> f32, x: f32, y: f32, dx: f32, dy: f32| -> f32 {
            let mut t = 0.0f32;
            while t < 40.0 * s && sample(f, x + dx * t, y + dy * t) > 0.05 {
                t += 0.05;
            }
            t
        };
        let q = std::f32::consts::FRAC_1_SQRT_2;
        // The outline's point on the bottom-right corner's diagonal: the arc's centre plus the radius along it.
        let (ax, ay) = ((105.0 - 8.0 + 8.0 * q) * s, (105.0 - 8.0 + 8.0 * q) * s);
        let ratio = |f: &dyn Fn(usize, usize) -> f32| -> (f32, f32) {
            let (c, sd) = (reach(f, ax, ay, q, q), reach(f, 105.0 * s, 75.0 * s, 1.0, 0.0));
            (c / s, c / sd)
        };
        let (gc, gr) = ratio(&got);
        let (wc, wr) = ratio(&wanted);
        say(format!(
            "SHAPES SHADOW @{s}: alpha % at 0 3 6 9 12 15 18 app px from the side: {} (asked for: {}); ends {:.1} app px out (asked for {:.1}); largest difference {:.3} ({:.0} levels); the 5 % contour on the corner's diagonal {:.2} app px out, {:.2} of the side's (asked for {:.2}, {:.2})
",
            prof(&got),
            prof(&wanted),
            ends(&got),
            ends(&wanted),
            worst,
            worst * 255.0,
            gc,
            gr,
            wc,
            wr
        ));
        if worst > 0.015 {
            failures.push(format!("shadow @{s}: {worst:.3} from the Gaussian its blur asks for (under 0.015)"));
        }
    }
}

/// `FALCON_LOOK_SHAPES_ONLY=icon`: THE ABOUT DIALOG'S APP ICON IS THE 256 PX PICTURE REDUCED BY ITS AREA. The real
/// window with About open (Glass off: the card is a plain sheet), at every scale, its icon set as the app sets it
/// (`falcon_ui::sync_about_icon`, which the app calls from `sync_device_scale`). The reference is computed here, apart
/// from the thing measured: each real pixel of the icon's rectangle (the element's, wherever it lies) is the mean of
/// the part of the 256 px picture it covers, alpha premultiplied, over the card's own colour read beside the icon.
/// Printed: the largest and the mean difference over the icon's pixels (levels of 255, the worst channel) and how
/// many pixels are more than 8 levels off. The largest difference must be under 6 levels; 17 November 2026: 1.2 to
/// 1.4 levels at every scale. The frames are written to `out` (`about-<percent>.rgba`, with the icon's rectangle in
/// `about-<percent>.txt`).
/// FALSIFIER (run): the card's icon back on the drawing engine's own shrink of the 256 px picture (about.slint,
/// `about-icon`: `source: @image-url("../assets/icons/app-256.png")`): 48.6 to 73.5 levels.
fn about_icon(gpu: &Gpu, out: &Path, report: &mut String, failures: &mut Vec<String>) {
    let mut say = |line: String| {
        print!("{line}");
        *report += &line;
    };
    for &s in &SCALES {
        let pct = (s * 100.0).round() as u32;
        let phys = ((1200.0 * s).round() as u32, (800.0 * s).round() as u32);
        {
            let r = rig(gpu, s, phys);
            let src_image = r.ui.get_about_icon_source();
            let src = src_image.to_rgba8().expect("the icon's pixels");
            let (sw, sh) = (src.width() as usize, src.height() as usize);
            falcon_ui::sync_about_icon(&r.ui);
            r.ui.set_about_open(true);
            let mut px = vec![];
            for _ in 0..4 {
                CLOCK.with(|c| c.set(c.get() + Duration::from_secs(1)));
                px = r.draw(gpu, &State { name: "about-icon", ..BASE });
            }
            let e = E::find_by_element_id(&r.ui, "AboutCard::about-icon").next().expect("the About icon");
            let (at, size) = (e.absolute_position(), e.size());
            r.ui.hide().ok();
            let pic = Pic { w: phys.0, h: phys.1, px };
            // The icon's rectangle in real pixels, and the card's colour 6 app px left of it.
            let sf = f64::from(s);
            let (x0, y0, w, h) = (f64::from(at.x) * sf, f64::from(at.y) * sf, f64::from(size.width) * sf, f64::from(size.height) * sf);
            let bg = pic.at((x0 - 6.0 * sf) as u32, (y0 + h / 2.0) as u32);
            let texels = src.as_slice();
            // One real pixel of the reference: the mean of the part of the picture it covers, over the card's colour.
            let want = |ix: u32, iy: u32| -> [f64; 3] {
                let (mut acc, full) = ([0f64; 4], (sw as f64 / w) * (sh as f64 / h));
                let span = |lo: f64, org: f64, len: f64, n: usize| -> (f64, f64) {
                    (((lo.max(org) - org) / len * n as f64).max(0.0), (((lo + 1.0).min(org + len) - org) / len * n as f64).min(n as f64))
                };
                let ((u0, u1), (v0, v1)) = (span(f64::from(ix), x0, w, sw), span(f64::from(iy), y0, h, sh));
                if u1 > u0 && v1 > v0 {
                    for v in (v0.floor() as usize)..(v1.ceil() as usize).min(sh) {
                        let wy = ((v + 1) as f64).min(v1) - (v as f64).max(v0);
                        for u in (u0.floor() as usize)..(u1.ceil() as usize).min(sw) {
                            let wx = ((u + 1) as f64).min(u1) - (u as f64).max(u0);
                            let t = texels[v * sw + u];
                            let (k, a) = (wx * wy / full, f64::from(t.a) / 255.0);
                            acc[0] += k * a * f64::from(t.r);
                            acc[1] += k * a * f64::from(t.g);
                            acc[2] += k * a * f64::from(t.b);
                            acc[3] += k * a;
                        }
                    }
                }
                std::array::from_fn(|c| acc[c] + f64::from(bg[c]) * (1.0 - acc[3]))
            };
            let (mut worst, mut sum, mut n, mut over) = (0f64, 0f64, 0usize, 0usize);
            for iy in y0.floor() as u32..(y0 + h).ceil() as u32 {
                for ix in x0.floor() as u32..(x0 + w).ceil() as u32 {
                    let (g, wnt) = (pic.at(ix, iy), want(ix, iy));
                    let d = (0..3).map(|c| (f64::from(g[c]) - wnt[c]).abs()).fold(0.0, f64::max);
                    worst = worst.max(d);
                    sum += d;
                    n += 1;
                    over += usize::from(d > 8.0);
                }
            }
            say(format!(
                "SHAPES ICON @{s}: the icon at {x0:.2}, {y0:.2}, {w:.2} x {h:.2} real px (the 256 px picture shrunk {:.2} times): largest difference {worst:.1} levels, mean {:.2}, {over} of {n} pixels more than 8 levels off\n",
                sw as f64 / w,
                sum / n as f64
            ));
            if worst > 6.0 {
                failures.push(format!("icon @{s}: {worst:.1} levels from the picture reduced by its area (under 6)"));
            }
            std::fs::write(out.join(format!("about-{pct}.rgba")), &pic.px).expect("the frame");
            std::fs::write(out.join(format!("about-{pct}.txt")), format!("{} {} {x0} {y0} {w} {h}\n", phys.0, phys.1)).expect("the places");
        }
        // THE ICON IS NEVER EMPTY: the same window with `about-icon` NEVER SET (no `sync_about_icon`, as if the app's
        // call were lost). The card then draws `about-icon-source`, the 256 px picture shrunk by the drawing engine
        // (main_window.slint, `about-card`, `icon:`). Counted: the pixels of the icon's rectangle more than 24 levels
        // from the card's colour beside it; at least a quarter of them must be (17 November 2026: 41.2 % at every scale).
        // FALSIFIER (run): the card's `icon:` back to `root.about-icon` alone: 0 % at every scale.
        {
            let r = rig(gpu, s, phys);
            r.ui.set_about_open(true);
            let mut px = vec![];
            for _ in 0..4 {
                CLOCK.with(|c| c.set(c.get() + Duration::from_secs(1)));
                px = r.draw(gpu, &State { name: "about-icon-unset", ..BASE });
            }
            let e = E::find_by_element_id(&r.ui, "AboutCard::about-icon").next().expect("the About icon");
            let (at, size) = (e.absolute_position(), e.size());
            r.ui.hide().ok();
            let pic = Pic { w: phys.0, h: phys.1, px };
            let (x0, y0, w, h) = ((at.x * s).round() as u32, (at.y * s).round() as u32, (size.width * s).round() as u32, (size.height * s).round() as u32);
            let bg = pic.at(x0 - (6.0 * s) as u32, y0 + h / 2);
            let inked = (y0..y0 + h)
                .flat_map(|iy| (x0..x0 + w).map(move |ix| (ix, iy)))
                .filter(|&(ix, iy)| {
                    let g = pic.at(ix, iy);
                    (0..3).any(|c| g[c].abs_diff(bg[c]) > 24)
                })
                .count();
            let share = inked as f64 / f64::from(w * h) * 100.0;
            say(format!("SHAPES ICON UNSET @{s}: with `about-icon` never set, {share:.1} % of the icon's {w} x {h} real px are drawn\n"));
            if share < 25.0 {
                failures.push(format!("icon unset @{s}: {share:.1} % of the icon's place drawn with `about-icon` never set (at least 25 %)"));
            }
        }
    }
}

/// `FALCON_LOOK_SHAPES_ONLY=rect`: A PLAIN RECTANGLE'S EDGE IS DRAWN WHERE IT LIES. `fx::Rects`: two 1 px lines at y 10
/// and y 11 and a 20 px block, white on black, at every scale, at a whole place and 0.37 app px from it. Read in real
/// pixels: each line's thickness (its ink summed down a column through its middle; it should be the scale) and the
/// block's width (summed along a row through its middle; 20 x the scale) with its left edge (the first pixel read plus
/// the uncovered shares up to the middle) against the slot's. The renderer draws a plain colour by its exact coverage
/// (the route of bordered rectangles, `Canvas::fill_rounded_rect_exact` with radius 0): every thickness and the block's
/// width and edge must be within 0.02 real px; 17 November 2026: within 0.01 at every scale and place.
/// FALSIFIER (run): `draw_rectangle` (the vendored renderer's `itemrenderer.rs`) without its exact route, upstream's fill
/// with no anti-aliasing: the two lines 2 and 1 real px thick at 125 %, 1 and 2 at 150 %, 2 and 2 at 175 %, edges up
/// to 0.50 real px off their slot.
fn rect_edges(gpu: &Gpu, report: &mut String, failures: &mut Vec<String>) {
    let mut say = |line: String| {
        print!("{line}");
        *report += &line;
    };
    for &s in &SCALES {
        for d in [0.0f32, 0.37] {
            let phys = ((140.0 * s).ceil() as u32, (34.0 * s).ceil() as u32);
            let (adapter, target) = small_window(gpu, phys);
            let ui = fx::Rects::new().expect("rects");
            small_scale(&adapter, s, phys);
            ui.set_d(d);
            ui.show().expect("show");
            let p = small_frame(gpu, &adapter, &target, phys);
            ui.hide().ok();
            let ink = |x: u32, y: u32| f64::from(p.at(x, y)[0]) / 255.0;
            let thick = |xm: f32, y: f32| -> f64 { let x = (xm * s) as u32; ((((y - 3.0) * s) as u32)..(((y + 4.0) * s) as u32)).map(|r| ink(x, r)).sum() };
            let (a, b) = (thick(30.0, 10.0 + d), thick(80.0, 11.0 + d));
            let ym = ((16.0 + d) * s) as u32;
            let (lo, mid, hi) = (((107.0 + d) * s) as u32, ((120.0 + d) * s) as u32, ((133.0 + d) * s) as u32);
            let width: f64 = (lo..hi).map(|x| ink(x, ym)).sum();
            let begin = f64::from(lo) + (lo..mid).map(|x| 1.0 - ink(x, ym)).sum::<f64>();
            let (sf, slot) = (f64::from(s), f64::from((110.0 + d) * s));
            say(format!(
                "SHAPES RECT @{s} place {d}: the 1 px lines {a:.2} and {b:.2} real px thick for {sf:.2}; the 20 px block {width:.2} wide for {:.2}, its left edge at {begin:.2} for {slot:.2} ({:+.2})
",
                20.0 * sf,
                begin - slot
            ));
            if (a - sf).abs() > 0.02 || (b - sf).abs() > 0.02 || (width - 20.0 * sf).abs() > 0.02 || (begin - slot).abs() > 0.02 {
                failures.push(format!("rect @{s} place {d}: lines {a:.3} and {b:.3} for {sf:.3}, block {width:.3} for {:.3}, edge {:+.3} (each within 0.02)", 20.0 * sf, begin - slot));
            }
        }
    }
}

/// A10, the hairline's length (`hair`): the app's hairline across (a 40 x 1 slot) and upright (1 x 20), and the panels'
/// minus mark (11 x 1.5), white on black, at every scale, at a whole place and 0.37 app px from it both ways. Along each
/// line's long axis the ink's begin and end are read from its coverage, in real pixels: each pixel's ink summed across
/// the line, as a share of the line's middle; the begin is the first pixel read plus the uncovered shares up to the
/// middle, the end the last pixel read less those from the middle on. The finish line: both ends within 0.05 real px
/// of the slot's, and the middle as heavy as the weight (within 0.05). Falsifier: `AaHairline`'s horizontal child
/// (glyphs.slint) given back its old over-hang, `x: -root.weight / 2` and `width: parent.width + root.weight`: the
/// hairline across and the minus mark read their ink weight / 2 x the scale past each end of their slots.
fn hairline_length(gpu: &Gpu, report: &mut String, failures: &mut Vec<String>, check: bool) {
    let mut say = |line: String| {
        print!("{line}");
        *report += &line;
    };
    // (what, the slot at place 0: x, y, w, h in app px, upright, weight in app px), as `fx::Hair` mounts them
    let lines: [(&str, f32, f32, f32, f32, bool, f32); 3] = [
        ("the hairline across", 10.0, 10.0, 40.0, 1.0, false, 1.0),
        ("the hairline upright", 60.0, 6.0, 1.0, 20.0, true, 1.0),
        ("the minus mark", 78.0, 10.0, 11.0, 1.5, false, 1.5),
    ];
    let mut worst = 0f64;
    for &s in &SCALES {
        for d in [0.0f32, 0.37] {
            let phys = ((110.0 * s).ceil() as u32, (32.0 * s).ceil() as u32);
            let renderer = FemtoVGWGPURenderer::new(gpu.instance.clone(), gpu.device.clone(), gpu.queue.clone()).expect("renderer");
            let adapter = Rc::new_cyclic(|weak: &Weak<Headless>| {
                let weak: Weak<dyn WindowAdapter> = weak.clone();
                Headless { window: slint::Window::new(weak), renderer, size: Cell::new(slint::PhysicalSize::new(phys.0, phys.1)) }
            });
            NEXT.with(|n| *n.borrow_mut() = Some(adapter.clone()));
            let ui = fx::Hair::new().expect("hair");
            adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: s });
            adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(phys.0 as f32 / s, phys.1 as f32 / s) });
            ui.set_d(d);
            ui.show().expect("show");
            let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: phys.0, height: phys.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            CLOCK.with(|c| c.set(c.get() + Duration::from_secs(1)));
            slint::platform::update_timers_and_animations();
            adapter.renderer.render_to_texture(&target).expect("render");
            let p = Pic { w: phys.0, h: phys.1, px: read_rgba(gpu, &target) };
            ui.hide().ok();
            drop((ui, adapter));
            for &(what, x, y, w, h, up, weight) in &lines {
                let (x, y) = (x + d, y + d);
                let (l0, l1, c0, c1) = if up { (y, y + h, x, x + w) } else { (x, x + w, y, y + h) };
                let (lo, hi) = (((l0 - 3.0) * s).floor() as u32, ((l1 + 3.0) * s).ceil() as u32);
                let (co, ch) = (((c0 - 2.0) * s).floor() as u32, ((c1 + 2.0) * s).ceil() as u32);
                let cov = |i: u32| -> f64 { (co..ch).map(|c| f64::from(if up { p.at(c, i) } else { p.at(i, c) }[0]) / 255.0).sum() };
                let mid = ((l0 + l1) / 2.0 * s) as u32;
                let full = cov(mid);
                let b = f64::from(lo) + (lo..mid).map(|i| 1.0 - cov(i) / full).sum::<f64>();
                let e = f64::from(hi) - (mid..hi).map(|i| 1.0 - cov(i) / full).sum::<f64>();
                let (sb, se, wt) = (f64::from(l0 * s), f64::from(l1 * s), f64::from(weight * s));
                let (db, de) = (b - sb, e - se);
                worst = worst.max(db.abs()).max(de.abs());
                say(format!(
                    "SHAPES HAIR @{s} place {d}: {what}: slot {sb:.2} .. {se:.2}, ink {b:.2} .. {e:.2} real px (begin {db:+.3}, end {de:+.3}; {:.2} long for {:.2}); {full:.3} heavy for {wt:.3}\n",
                    e - b,
                    se - sb
                ));
                if check && (db.abs() > 0.05 || de.abs() > 0.05 || (full - wt).abs() > 0.05) {
                    failures.push(format!(
                        "hair @{s} place {d}: {what}'s ink {b:.3} .. {e:.3} for the slot {sb:.3} .. {se:.3}, {full:.3} heavy for {wt:.3} (each within 0.05)"
                    ));
                }
            }
        }
    }
    say(format!("SHAPES HAIR: the ends' largest distance from their slot's, {worst:.3} real px\n"));
}

/// The photo menu's first frame after it opens (its masks made then) and a steady frame, with the masks and with the path
/// route (`set_exact_paths(false)`), at 150 %: render and GPU completion, wall time; per run the first frame and the median of 40 steady frames, then the median of five runs each.
fn menu_timing(gpu: &Gpu, report: &mut String) {
    let s = 1.5f32;
    let mut out = vec![];
    for exact in [false, true] {
        i_slint_renderer_femtovg::set_exact_paths(exact);
        let (mut first, mut steady) = (vec![], vec![]);
        for _ in 0..5 {
            let r = rig(gpu, s, ((1200.0 * s) as u32, (1000.0 * s) as u32));
            r.ui.set_info_open(false);
            crate::photo_menu::set_facts(&r.ui, |m| {
                m.header = "sample_0042.jpg".into();
                m.has_finished = true;
                m.has_raw = true;
            });
            let _ = r.draw(gpu, &State { name: "shapes-menu-timing", ..BASE });
            r.ui.set_ctx_x(480.0);
            r.ui.set_ctx_y(40.0);
            crate::photo_menu::show(&r.ui, false);
            let mut t = vec![];
            for _ in 0..43 {
                CLOCK.with(|c| c.set(c.get() + Duration::from_secs(1)));
                slint::platform::update_timers_and_animations();
                let t0 = std::time::Instant::now();
                r.adapter.renderer.render_to_texture(&r.target).expect("render");
                let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
                t.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
            first.push(t[0]);
            let mut st = t[3..].to_vec();
            st.sort_by(f64::total_cmp);
            steady.push(st[st.len() / 2]);
            r.ui.hide().ok();
        }
        first.sort_by(f64::total_cmp);
        steady.sort_by(f64::total_cmp);
        out.push((exact, first[2], steady[2]));
    }
    i_slint_renderer_femtovg::set_exact_paths(true);
    let line = format!(
        "SHAPES R3 @1.5: the photo menu, first frame after it opens / a steady frame (the window 1800 x 1500): path route {:.2} / {:.2} ms, masks {:.2} / {:.2} ms\n",
        out[0].1, out[0].2, out[1].1, out[1].2
    );
    print!("{line}");
    *report += &line;
}

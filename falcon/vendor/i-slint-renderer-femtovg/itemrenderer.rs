// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

// cSpell: ignore blitting
use std::cell::{Cell, RefCell};
use std::pin::Pin;
use std::rc::Rc;

use euclid::approxeq::ApproxEq;
use femtovg::Transform2D;
use i_slint_core::graphics::boxshadowcache::BoxShadowCache;
use i_slint_core::graphics::euclid::num::Zero;
use i_slint_core::graphics::euclid::{self};
use i_slint_core::graphics::rendering_metrics_collector::RenderingMetrics;
use i_slint_core::graphics::{IntRect, Point, Size};
use i_slint_core::item_rendering::{
    CachedRenderingData, ItemCache, ItemRenderer, LayerRenderer, RenderBorderRectangle,
    RenderImage, RenderRectangle, RenderText,
};
use i_slint_core::items::{
    self, Clip, FillRule, ImageRendering, ImageTiling, ItemRc, Layer, Opacity, RenderingResult,
};
use i_slint_core::lengths::{
    LogicalBorderRadius, LogicalLength, LogicalPoint, LogicalRect, LogicalSize, LogicalVector,
    RectLengths, ScaleFactor, logical_size_from_api,
};
use i_slint_core::textlayout::sharedparley::{self, GlyphRenderer, fontique, parley};
use i_slint_core::{Brush, Color, ImageInner, SharedString};

use crate::images::TextureImporter;

use super::PhysicalSize;
use super::images::{Texture, TextureCacheKey};
use super::{PhysicalBorderRadius, PhysicalLength, PhysicalPoint, PhysicalRect, font_cache};

type FemtovgBoxShadowCache<R> = BoxShadowCache<ItemGraphicsCacheEntry<R>>;

pub use femtovg::Canvas;
pub type CanvasRc<R> = Rc<RefCell<Canvas<R>>>;

pub enum ItemGraphicsCacheEntry<R: femtovg::Renderer + TextureImporter> {
    Texture(Rc<Texture<R>>),
    ColorizedImage {
        // This original image Rc is kept here to keep the image in the shared image cache, so that
        // changes to the colorization brush will not require re-uploading the image.
        _original_image: Rc<Texture<R>>,
        colorized_image: Rc<Texture<R>>,
    },
    /// Falcon patch (`shadow_masks.rs`): a shadow's texture and the geometry it was made for, so that the same
    /// element's shadow made again with that geometry is known to be changing its colour.
    Shadow {
        image: Rc<Texture<R>>,
        shape: crate::shadow_masks::Shape,
    },
}

impl<R: femtovg::Renderer + TextureImporter> Clone for ItemGraphicsCacheEntry<R> {
    fn clone(&self) -> Self {
        match self {
            Self::Texture(arg0) => Self::Texture(arg0.clone()),
            Self::ColorizedImage { _original_image, colorized_image } => Self::ColorizedImage {
                _original_image: _original_image.clone(),
                colorized_image: colorized_image.clone(),
            },
            Self::Shadow { image, shape } => Self::Shadow { image: image.clone(), shape: *shape },
        }
    }
}

impl<R: femtovg::Renderer + TextureImporter> ItemGraphicsCacheEntry<R> {
    fn as_texture(&self) -> &Rc<Texture<R>> {
        match self {
            ItemGraphicsCacheEntry::Texture(image) => image,
            ItemGraphicsCacheEntry::ColorizedImage { colorized_image, .. } => colorized_image,
            ItemGraphicsCacheEntry::Shadow { image, .. } => image,
        }
    }
    fn is_colorized_image(&self) -> bool {
        matches!(self, ItemGraphicsCacheEntry::ColorizedImage { .. })
    }
}

pub(super) type ItemGraphicsCache<R> = ItemCache<Option<ItemGraphicsCacheEntry<R>>>;
/// Falcon (A10, R5): a layer's picture and the part of a real pixel it was drawn for. A layer is the texture a clip
/// with a radius, an opacity or a cached `Layer` draws its children into. `phase` is where the layer's first texel
/// begins inside the pixel grid of the target the layer is drawn back into (0 <= phase < 1 each way): the children
/// are drawn that far into the texture, so the texture goes back from a whole pixel, one texel on one pixel, and
/// nothing in it is resampled (text and icons in a panel, a menu or a tile are the pixels drawn directly). `None`:
/// under a rotation or a scale, or with [`set_aligned_layers`] off, the layer is drawn from its own origin and
/// resampled when drawn back, as upstream does. `seen` is the phase the layer's host had at the last frame that drew
/// it back (shared with the cache's copy): `layer_for_here` tells a host that is moving from one that has come to rest.
/// `unsettled`: the texture holds a layer inside it that was drawn back resampled (its host was moving in frame
/// `frame`), or a path that R3's streak rule sent to the path route, so it is drawn again in the next frame.
pub struct LayerImage<R: femtovg::Renderer + TextureImporter> {
    texture: Rc<Texture<R>>,
    phase: Option<(f32, f32)>,
    seen: Rc<Cell<Option<(f32, f32)>>>,
    unsettled: bool,
    frame: u64,
}

impl<R: femtovg::Renderer + TextureImporter> Clone for LayerImage<R> {
    fn clone(&self) -> Self {
        Self { texture: self.texture.clone(), phase: self.phase, seen: self.seen.clone(), unsettled: self.unsettled, frame: self.frame }
    }
}

pub(super) type LayerCache<R> = ItemCache<Option<(PhysicalPoint, LayerImage<R>)>>;

/// Two phases nearer than this (of a real pixel) are one: a layer drawn for one is drawn back for the other.
const LAYER_PHASE_EPS: f32 = 1. / 256.;

thread_local! {
    static ALIGNED_LAYERS: Cell<bool> = const { Cell::new(true) };
    static LAYER_FRAME: Cell<u64> = const { Cell::new(0) };
    static LAYER_STATS: Cell<LayerStats> = const { Cell::new(LayerStats { rendered: 0, rephased: 0, resampled: 0 }) };
    /// Falcon patch (FALCON-CHANGES.md, 18 November 2026, the laptop log): the frames a moving path asked for.
    static PATH_REDRAWS: Cell<u64> = const { Cell::new(0) };
}

/// Falcon patch (FALCON-CHANGES.md, 18 November 2026, the laptop log): how many times a path drawn by the path route
/// asked for one more frame (at most once a frame), on this thread, since it started; with `layer_stats().resampled`
/// (a moving layer asks the same way), the glass log's "why each frame was asked for".
pub fn path_redraws() -> u64 {
    PATH_REDRAWS.with(Cell::get)
}

/// Counters for Falcon's tests: layers drawn into their texture; how many of those were drawn again only because
/// their host had come to rest on another part of a pixel; and how many times a layer was drawn back resampled
/// because its host was moving.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayerStats {
    pub rendered: u64,
    pub rephased: u64,
    pub resampled: u64,
}

/// Falcon: whether layers are drawn on the target's whole pixels (on by default). For Falcon's tests (timings beside
/// upstream's way, the falsifier); the app never turns it off.
pub fn set_aligned_layers(on: bool) {
    ALIGNED_LAYERS.with(|a| a.set(on));
}

/// Falcon: the counters since the last [`reset_layer_stats`].
pub fn layer_stats() -> LayerStats {
    LAYER_STATS.with(Cell::get)
}

/// Falcon: zeroes the counters.
pub fn reset_layer_stats() {
    LAYER_STATS.with(|s| s.set(LayerStats::default()));
}

/// Where a layer is drawn (see [`LayerImage`]): its phase, and the translation its children are drawn under.
struct LayerPlace {
    phase: (f32, f32),
    shift: (f32, f32),
}

fn same_layer_phase(a: Option<(f32, f32)>, b: Option<(f32, f32)>) -> bool {
    let near = |a: f32, b: f32| {
        let d = (a - b).abs();
        d.min(1. - d) < LAYER_PHASE_EPS
    };
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => near(a.0, b.0) && near(a.1, b.1),
        _ => false,
    }
}

const KAPPA90: f32 = 0.55228;

/// Falcon (FALCON-CHANGES.md, 22 November 2026, "a shadow outside its shape only"): the `drop-shadow-spread` values
/// (logical px) that ask for a drop shadow drawn only outside its element's rounded rectangle. Private signals, as R4's
/// miter limit: femtovg draws no spread, so the values mean nothing else here (Falcon's `SlotShade`,
/// `native/ui/filmstrip.slint`, is the one element that sets them). `OUTSIDE_ONLY_SPREAD`: nothing drawn at the
/// shape's edge, so the shadow's edge pixels keep 1 - the shape's coverage of it (an anti-aliased hole).
pub const OUTSIDE_ONLY_SPREAD: f32 = -1.0 / 64.0;
/// `OUTSIDE_ONLY_OPAQUE_EDGE_SPREAD`: an opaque frame is drawn at the shape's edge, laid over the shadow with its
/// coverage, so the shadow lies whole under every pixel the shape covers only in part and under none it covers wholly
/// (a hole half a pixel inside the edge, not anti-aliased): what a drop shadow under an opaque element shows at its
/// smoothed edge.
pub const OUTSIDE_ONLY_OPAQUE_EDGE_SPREAD: f32 = -1.0 / 32.0;

#[derive(Clone)]
struct State {
    scissor: LogicalRect,
    global_alpha: f32,
    current_render_target: femtovg::RenderTarget,
}

pub struct GLItemRenderer<'a, R: femtovg::Renderer + TextureImporter> {
    graphics_cache: &'a ItemGraphicsCache<R>,
    layer_cache: &'a LayerCache<R>,
    // Falcon patch (27 November 2026): the window's kept layer textures (`layer_pool`).
    layer_pool: &'a crate::layer_pool::LayerPoolRc<R>,
    texture_cache: &'a RefCell<super::images::TextureCache<R>>,
    // Falcon patch (1 December 2026): the window's run-time pictures on the card, shared and kept (`picture_cache`).
    picture_cache: &'a RefCell<crate::picture_cache::PictureCache<R>>,
    // Falcon patch (1 December 2026): the window's kept shadow masks (`shadow_masks.rs`).
    shadow_masks: &'a RefCell<crate::shadow_masks::ShadowMasks<R>>,
    box_shadow_cache: FemtovgBoxShadowCache<R>,
    /// Falcon (A10, R5): the texture of a layer that is being drawn again for a new phase (`layer_for_here`).
    layer_spare: Option<Rc<Texture<R>>>,
    /// Falcon (A10, R5): this frame drew a moving host's layer back resampled and has asked for one more frame.
    layers_moving: bool,
    /// Falcon (A10, R5): a layer drawn back resampled, or a path sent to the path route by R3's streak rule, since the
    /// enclosing layer's drawing began (`LayerImage::unsettled`).
    layer_unsettled: bool,
    /// Falcon (A10, R3): this frame sent a path to the path route by the streak rule (`exact_paths.rs`) and has asked for
    /// one more frame, in which a path that has come to rest is drawn by its mask.
    paths_moving: bool,
    /// Falcon (A10, R5): this frame's number.
    layer_frame: u64,
    canvas: CanvasRc<R>,
    // Textures from layering or tiling that were scheduled for rendering where we can't delete the femtovg::ImageId yet
    // because that can only happen after calling `flush`. Otherwise femtovg ends up processing
    // `set_render_target` commands with image ids that have been deleted.
    textures_to_delete_after_flush: RefCell<Vec<Rc<super::images::Texture<R>>>>,
    window: &'a i_slint_core::api::Window,
    scale_factor: ScaleFactor,
    text_layout_cache: &'a sharedparley::TextLayoutCache,
    /// track the state manually since femtovg don't have accessor for its state
    state: Vec<State>,
    metrics: RenderingMetrics,
    /// Falcon (A10, R3): the renderer's masks for small solid paths (`None`: every path takes the path route).
    exact_paths: Option<&'a RefCell<super::exact_paths::ExactPaths>>,
    /// Falcon patch: the frame for the backdrop hook (device, queue, frame texture), and the
    /// flush-and-submit (see `lib.rs`).
    #[cfg(feature = "unstable-wgpu-29")]
    mid_frame: Option<(&'a MidTarget<'a>, &'a MidSubmit<'a>)>,
}

/// Falcon patch: see `GLItemRenderer::mid_frame`.
#[cfg(feature = "unstable-wgpu-29")]
pub(super) type MidTarget<'b> = dyn Fn() -> Option<(wgpu_29::Device, wgpu_29::Queue, wgpu_29::Texture)> + 'b;
/// Flushes (when asked) and submits; returns the main-thread time of the flush and of the submit, in µs.
#[cfg(feature = "unstable-wgpu-29")]
pub(super) type MidSubmit<'b> = dyn Fn(bool, Option<wgpu_29::CommandBuffer>) -> (f32, f32) + 'b;

fn rect_with_radius_to_path(
    rect: PhysicalRect,
    border_radius: PhysicalBorderRadius,
) -> femtovg::Path {
    let mut path = femtovg::Path::new();
    push_rect_with_radius(&mut path, rect, border_radius);
    path
}

/// Falcon (FALCON-CHANGES.md, 22 November 2026): upstream's `rect_with_radius_to_path` as a subpath added to `path`
/// (the outside-only shadow adds the element's shape to its texture's rectangle as a hole).
fn push_rect_with_radius(path: &mut femtovg::Path, rect: PhysicalRect, border_radius: PhysicalBorderRadius) {
    let x = rect.origin.x;
    let y = rect.origin.y;
    let width = rect.size.width;
    let height = rect.size.height;
    if let Some(border_radius) = border_radius.as_uniform() {
        // If we're drawing a circle, use directly connected bezier curves instead of
        // ones with intermediate LineTo verbs, as `rounded_rect` creates, to avoid
        // rendering artifacts due to those edges.
        if width.approx_eq(&height) && (border_radius * 2.).approx_eq(&width) {
            path.circle(x + border_radius, y + border_radius, border_radius);
        } else {
            path.rounded_rect(x, y, width, height, border_radius);
        }
    } else {
        path.rounded_rect_varying(
            x,
            y,
            width,
            height,
            border_radius.top_left,
            border_radius.top_right,
            border_radius.bottom_right,
            border_radius.bottom_left,
        );
    }
}

fn rect_to_path(r: PhysicalRect) -> femtovg::Path {
    rect_with_radius_to_path(r, PhysicalBorderRadius::default())
}

fn adjust_rect_and_border_for_inner_drawing(
    rect: &mut PhysicalRect,
    border_width: &mut PhysicalLength,
) {
    // If the border width exceeds the width, just fill the rectangle.
    *border_width = border_width.min(rect.width_length() / 2.);
    // adjust the size so that the border is drawn within the geometry

    rect.origin += PhysicalSize::from_lengths(*border_width / 2., *border_width / 2.);
    rect.size -= PhysicalSize::from_lengths(*border_width, *border_width);
}

fn path_bounding_box<R: femtovg::Renderer>(
    canvas: &CanvasRc<R>,
    path: &femtovg::Path,
) -> euclid::default::Box2D<f32> {
    // `canvas.path_bbox()` applies the current transform. However we're not interested in that, since
    // we operate in item local coordinates with the `path` parameter as well as the resulting
    // paint.
    let mut canvas = canvas.borrow_mut();
    canvas.save();
    canvas.reset_transform();
    let bounding_box = canvas.path_bbox(path);
    canvas.restore();
    euclid::default::Box2D::new(
        [bounding_box.minx, bounding_box.miny].into(),
        [bounding_box.maxx, bounding_box.maxy].into(),
    )
}

// Return a femtovg::Path (in physical pixels) that represents the clip_rect, radius and border_width (all logical!)
fn clip_path_for_rect_alike_item(
    clip_rect: LogicalRect,
    mut radius: LogicalBorderRadius,
    mut border_width: LogicalLength,
    scale_factor: ScaleFactor,
) -> femtovg::Path {
    // Femtovg renders evenly 50% inside and 50% outside of the border width. The
    // adjust_rect_and_border_for_inner_drawing adjusts the rect so that for drawing it
    // would be entirely an *inner* border. However for clipping we want the rect that's
    // entirely inside, hence the doubling of the width and consequently radius adjustment.
    radius -= LogicalBorderRadius::new_uniform(border_width.get() * KAPPA90);
    border_width *= 2.;

    // Convert from logical to physical pixels
    let mut border_width = border_width * scale_factor;
    let radius = radius * scale_factor;
    let mut clip_rect = clip_rect * scale_factor;

    adjust_rect_and_border_for_inner_drawing(&mut clip_rect, &mut border_width);

    rect_with_radius_to_path(clip_rect, radius)
}

impl<'a, R: femtovg::Renderer + TextureImporter> GLItemRenderer<'a, R> {
    pub fn global_alpha_transparent(&self) -> bool {
        self.state.last().unwrap().global_alpha == 0.0
    }

    pub fn metrics(&self) -> RenderingMetrics {
        self.metrics.clone()
    }
}

impl<'a, R: femtovg::Renderer + TextureImporter> ItemRenderer for GLItemRenderer<'a, R> {
    fn draw_rectangle(
        &mut self,
        rect: Pin<&dyn RenderRectangle>,
        _: &ItemRc,
        size: LogicalSize,
        _cache: &CachedRenderingData,
    ) {
        let geometry = PhysicalRect::from(size * self.scale_factor);
        if geometry.is_empty() {
            return;
        }
        if self.global_alpha_transparent() {
            return;
        }
        // Falcon (FALCON-CHANGES.md, "Plain rectangles by their exact coverage"): a plain colour goes the exact
        // route a bordered or rounded rectangle takes (`Canvas::fill_rounded_rect_exact`, radius 0), so an edge that
        // lies inside a real pixel gives that pixel the share the rectangle covers. Upstream fills it without
        // anti-aliasing (a pixel is in when its centre is), so such an edge snaps to the next whole pixel and a 1 px
        // line is one or two real pixels thick by where it lies. A gradient, or a transform the exact route does not
        // draw, goes on below as upstream's.
        if let Brush::SolidColor(fill) = rect.background() {
            if fill.alpha() == 0
                || self.canvas.borrow_mut().fill_rounded_rect_exact(
                    geometry.origin.x,
                    geometry.origin.y,
                    geometry.width(),
                    geometry.height(),
                    [0.; 4],
                    0.,
                    to_femtovg_color(&fill),
                    femtovg::Color::rgba(0, 0, 0, 0),
                )
            {
                return;
            }
        }
        // TODO: cache path in item to avoid re-tesselation
        let path = rect_to_path(geometry);
        let paint = match self.brush_to_paint(rect.background(), &path) {
            Some(paint) => paint,
            None => return,
        }
        // Since we're filling a straight rectangle with either color or gradient, save
        // the extra stroke triangle strip around the edges
        .with_anti_alias(false);
        self.canvas.borrow_mut().fill_path(&path, &paint);
    }

    fn draw_border_rectangle(
        &mut self,
        rect: Pin<&dyn RenderBorderRectangle>,
        _: &ItemRc,
        size: LogicalSize,
        _: &CachedRenderingData,
    ) {
        let mut geometry = PhysicalRect::from(size * self.scale_factor);
        if geometry.is_empty() {
            return;
        }
        if self.global_alpha_transparent() {
            return;
        }

        // Falcon (A10, R2, 16 November 2026): a rectangle whose background and border are plain colours (or transparent)
        // is ONE quad whose coverage femtovg computes exactly per pixel from the rounded rectangle's distance (Falcon's
        // femtovg patch `Canvas::fill_rounded_rect_exact`): no flattened arcs, and no seam between a fill and an opaque
        // border of its colour (the path route below insets the outline by half the border and draws fill and stroke
        // on it: a switch's track was 67.5 real pixels wide for 69 at 150 %, with a notch at each round end). The border
        // is the CSS one, as below. A gradient, or a transform other than a translation with a uniform scale, takes the
        // path route as before. See FALCON-CHANGES.md.
        {
            let solid = |b: &Brush| match b {
                Brush::SolidColor(c) => Some(*c),
                _ if b.is_transparent() => Some(Color::from_argb_u8(0, 0, 0, 0)),
                _ => None,
            };
            if let (Some(fill), Some(border)) = (solid(&rect.background()), solid(&rect.border_color())) {
                if fill.alpha() == 0 && border.alpha() == 0 {
                    return;
                }
                let bw = if border.alpha() == 0 { 0. } else { (rect.border_width() * self.scale_factor).get() };
                let r = rect.border_radius() * self.scale_factor;
                let radii = [r.top_left, r.top_right, r.bottom_right, r.bottom_left];
                if self.canvas.borrow_mut().fill_rounded_rect_exact(
                    geometry.origin.x,
                    geometry.origin.y,
                    geometry.width(),
                    geometry.height(),
                    radii,
                    bw,
                    to_femtovg_color(&fill),
                    to_femtovg_color(&border),
                ) {
                    return;
                }
            }
        }

        let border_color = rect.border_color();
        let opaque_border = border_color.is_opaque();
        let mut border_width = if border_color.is_transparent() {
            PhysicalLength::new(0.)
        } else {
            rect.border_width() * self.scale_factor
        };

        // Radius of rounded rect if we were to just fill the rectangle, without a border.
        let mut fill_radius = rect.border_radius() * self.scale_factor;

        // FemtoVG's border radius on stroke is in the middle of the border. But we want it to be the radius of the rectangle itself.
        // This is incorrect if fill_radius < border_width/2, but this can't be fixed. Better to have a radius a bit too big than no radius at all
        fill_radius = fill_radius.outer(border_width / 2. + PhysicalLength::new(1.));
        let stroke_border_radius = fill_radius.inner(border_width / 2.);

        // In case of a transparent border, we want the background to cover the whole rectangle, which is
        // not how femtovg's stroke works. So fill the background separately in the else branch if the
        // border is not opaque.
        let (mut background_path, mut maybe_border_path) = if opaque_border {
            // In CSS the border is entirely towards the inside of the boundary
            // geometry, while in femtovg the line with for a stroke is 50% in-
            // and 50% outwards. We choose the CSS model, so the inner rectangle
            // is adjusted accordingly.
            adjust_rect_and_border_for_inner_drawing(&mut geometry, &mut border_width);

            (rect_with_radius_to_path(geometry, stroke_border_radius), None)
        } else {
            let background_path = rect_with_radius_to_path(geometry, fill_radius);

            // In CSS the border is entirely towards the inside of the boundary
            // geometry, while in femtovg the line with for a stroke is 50% in-
            // and 50% outwards. We choose the CSS model, so the inner rectangle
            // is adjusted accordingly.
            adjust_rect_and_border_for_inner_drawing(&mut geometry, &mut border_width);

            let border_path = rect_with_radius_to_path(geometry, stroke_border_radius);

            (background_path, Some(border_path))
        };

        let fill_paint = self.brush_to_paint(rect.background(), &background_path);

        let border_paint = self
            .brush_to_paint(
                rect.border_color(),
                maybe_border_path.as_ref().unwrap_or(&background_path),
            )
            .map(|mut paint| {
                paint.set_line_width(border_width.get());
                paint
            });

        let mut canvas = self.canvas.borrow_mut();
        if let Some(paint) = fill_paint {
            canvas.fill_path(&background_path, &paint);
        }
        if let Some(border_paint) = border_paint {
            canvas.stroke_path(
                maybe_border_path.as_mut().unwrap_or(&mut background_path),
                &border_paint,
            );
        }
    }

    fn draw_window_background(
        &mut self,
        rect: Pin<&dyn RenderRectangle>,
        _self_rc: &ItemRc,
        _size: LogicalSize,
        _cache: &CachedRenderingData,
    ) {
        // register a dependency for the partial renderer's dirty tracker. The actual rendering is done earlier in SkiaRenderer.
        let _ = rect.background();
    }

    fn draw_image(
        &mut self,
        image: Pin<&dyn RenderImage>,
        item_rc: &ItemRc,
        size: LogicalSize,
        _cache: &CachedRenderingData,
    ) {
        self.draw_image_impl(item_rc, image, size);
    }

    fn draw_text(
        &mut self,
        text: Pin<&dyn RenderText>,
        self_rc: &ItemRc,
        size: LogicalSize,
        _cache: &CachedRenderingData,
    ) {
        if self.global_alpha_transparent() {
            return;
        }

        sharedparley::draw_text(self, text, Some(self_rc), size, Some(self.text_layout_cache));
    }

    fn draw_text_input(
        &mut self,
        text_input: Pin<&items::TextInput>,
        self_rc: &ItemRc,
        size: LogicalSize,
    ) {
        if self.global_alpha_transparent() {
            return;
        }

        sharedparley::draw_text_input(self, text_input, self_rc, size, None);
    }

    fn draw_path(&mut self, path: Pin<&items::Path>, item_rc: &ItemRc, size: LogicalSize) {
        if self.global_alpha_transparent() {
            return;
        }

        let (offset, path_events) = match path.fitted_path_events(item_rc) {
            Some(offset_and_events) => offset_and_events,
            None => return,
        };

        let mut femtovg_path = femtovg::Path::new();

        // femtovg does not read a contour's direction to know which side of it is filled: it is told, per contour, whether
        // it is a solid or a hole, and it puts the anti-alias rim on the side that follows from that.
        // Falcon (A10, R3, 17 November 2026; FALCON-CHANGES.md): the path's LARGEST contour is a solid whichever way it was
        // drawn, and each other contour is a solid if it runs the same way and a hole if it runs the other way. (Upstream
        // called every contour of one fixed direction a hole, so a shape drawn clockwise, alone, was filled as a hole:
        // its rim lay outside it, a whole rim's width too big on every side. Its sum also left out the closing edge.)
        let mut areas: Vec<f32> = Vec::new();
        {
            let (mut area, mut prev) = (0f32, Point::default());
            for e in path_events.iter() {
                match e {
                    lyon_path::Event::Begin { at } => {
                        area = 0.;
                        prev = at;
                    }
                    lyon_path::Event::Line { to, .. }
                    | lyon_path::Event::Quadratic { to, .. }
                    | lyon_path::Event::Cubic { to, .. } => {
                        area += (to.x - prev.x) * (to.y + prev.y);
                        prev = to;
                    }
                    lyon_path::Event::End { first, .. } => {
                        area += (first.x - prev.x) * (first.y + prev.y);
                        areas.push(area);
                    }
                }
            }
        }
        let largest = areas.iter().copied().fold(0f32, |m, a| if a.abs() > m.abs() { a } else { m });

        use femtovg::Solidity;

        let sf = self.scale_factor.get();
        let mut contour = 0usize;
        for x in path_events.iter() {
            match x {
                lyon_path::Event::Begin { at } => {
                    femtovg_path.move_to(at.x * sf, at.y * sf);
                }
                lyon_path::Event::Line { from: _, to } => {
                    femtovg_path.line_to(to.x * sf, to.y * sf);
                }
                lyon_path::Event::Quadratic { from: _, ctrl, to } => {
                    femtovg_path.quad_to(ctrl.x * sf, ctrl.y * sf, to.x * sf, to.y * sf);
                }
                lyon_path::Event::Cubic { from: _, ctrl1, ctrl2, to } => {
                    femtovg_path.bezier_to(ctrl1.x * sf, ctrl1.y * sf, ctrl2.x * sf, ctrl2.y * sf, to.x * sf, to.y * sf);
                }
                lyon_path::Event::End { last: _, first: _, close } => {
                    let same_way = areas.get(contour).is_none_or(|a| a * largest >= 0.);
                    femtovg_path.solidity(if same_way { Solidity::Solid } else { Solidity::Hole });
                    contour += 1;
                    if close {
                        femtovg_path.close()
                    }
                }
            }
        }

        let anti_alias = path.anti_alias();

        let fill_paint = self.brush_to_paint(path.fill(), &femtovg_path).map(|mut fill_paint| {
            fill_paint.set_fill_rule(match path.fill_rule() {
                FillRule::Evenodd => femtovg::FillRule::EvenOdd,
                FillRule::Nonzero | _ => femtovg::FillRule::NonZero,
            });
            fill_paint.set_anti_alias(anti_alias);
            fill_paint
        });

        let border_paint = self.brush_to_paint(path.stroke(), &femtovg_path).map(|mut paint| {
            paint.set_line_width((path.stroke_width() * self.scale_factor).get());
            paint.set_line_cap(match path.stroke_line_cap() {
                items::LineCap::Round => femtovg::LineCap::Round,
                items::LineCap::Square => femtovg::LineCap::Square,
                items::LineCap::Butt | _ => femtovg::LineCap::Butt,
            });
            paint.set_line_join(match path.stroke_line_join() {
                items::LineJoin::Round => femtovg::LineJoin::Round,
                items::LineJoin::Bevel => femtovg::LineJoin::Bevel,
                items::LineJoin::Miter | _ => femtovg::LineJoin::Miter,
            });
            paint.set_miter_limit(path.stroke_miter_limit());
            paint.set_anti_alias(anti_alias);
            paint
        });

        // Falcon (A10, R3, 16 November 2026): a small path in plain colours is drawn as masks, as letters are (see
        // `exact_paths.rs`); anything that module does not draw (a gradient, `anti-alias: false`, a transform other than
        // a translation, a path bigger than its limit, one that changes every frame) takes the path route below.
        if let Some(store) = self.exact_paths
            && anti_alias
        {
            use super::exact_paths::Part;
            use femtovg::zeno::{self, Command, Vector};
            let plain = |b: &Brush| matches!(b, Brush::SolidColor(_));
            let (fill_b, stroke_b) = (path.fill(), path.stroke());
            if plain(&fill_b) && plain(&stroke_b) {
                let sf = self.scale_factor.get();
                let (ox, oy) = (offset.x * sf, offset.y * sf);
                let v = |p: Point| Vector::new(p.x * sf + ox, p.y * sf + oy);
                let mut cmds = Vec::new();
                for e in path_events.iter() {
                    match e {
                        lyon_path::Event::Begin { at } => cmds.push(Command::MoveTo(v(at))),
                        lyon_path::Event::Line { to, .. } => cmds.push(Command::LineTo(v(to))),
                        lyon_path::Event::Quadratic { ctrl, to, .. } => cmds.push(Command::QuadTo(v(ctrl), v(to))),
                        lyon_path::Event::Cubic { ctrl1, ctrl2, to, .. } => cmds.push(Command::CurveTo(v(ctrl1), v(ctrl2), v(to))),
                        lyon_path::Event::End { close, .. } => {
                            if close {
                                cmds.push(Command::Close)
                            }
                        }
                    }
                }
                let color = |b: &Brush| match b {
                    Brush::SolidColor(c) if c.alpha() > 0 => Some(to_femtovg_color(c)),
                    _ => None,
                };
                let mut parts = Vec::new();
                if let Some(color) = color(&fill_b) {
                    parts.push(Part::Fill { color, even_odd: matches!(path.fill_rule(), FillRule::Evenodd) });
                }
                if let Some(color) = color(&stroke_b) {
                    let width = (path.stroke_width() * self.scale_factor).get();
                    if width > 0.0 {
                        parts.push(Part::Stroke {
                            color,
                            width,
                            cap: match path.stroke_line_cap() {
                                items::LineCap::Round => zeno::Cap::Round,
                                items::LineCap::Square => zeno::Cap::Square,
                                _ => zeno::Cap::Butt,
                            },
                            join: match path.stroke_line_join() {
                                items::LineJoin::Round => zeno::Join::Round,
                                items::LineJoin::Bevel => zeno::Join::Bevel,
                                _ => zeno::Join::Miter,
                            },
                            miter: path.stroke_miter_limit(),
                        });
                    }
                }
                if parts.is_empty() {
                    return;
                }
                // A row icon asks to be fitted to the pixel grid (`exact_paths::FIT_MITER`: a miter limit on round joins).
                let fitting = (matches!(path.stroke_line_join(), items::LineJoin::Round)
                    && path.stroke_miter_limit() == super::exact_paths::FIT_MITER)
                    .then(|| super::exact_paths::Fit {
                        width: (path.stroke_width() * self.scale_factor).get(),
                        scale: sf,
                        centre: (size.width * sf / 2., size.height * sf / 2.),
                    });
                let item = path.get_ref() as *const items::Path as usize;
                let mut store = store.borrow_mut();
                if store.draw(&mut self.canvas.borrow_mut(), item, &cmds, &parts, fitting) {
                    return;
                }
                // Sent to the path route by the streak rule: once a frame, one more frame is asked for, and the layer
                // being drawn (if any) is drawn again then, so a path that has come to rest is drawn by its mask
                // without waiting for something else to repaint. (The winit backend clears its pending flag before
                // rendering, so a request made during a frame holds.)
                if store.streak_fell_back() {
                    self.layer_unsettled = true;
                    if !self.paths_moving {
                        self.paths_moving = true;
                        // Falcon patch: settling the path or layer is Falcon demand for the next frame.
                        let _caller = crate::frame_trace::caller(self.window, crate::frame_trace::Cause::Falcon);
                        self.window.request_redraw();
                        PATH_REDRAWS.with(|c| c.set(c.get() + 1)); // Falcon patch (the laptop log): counted
                    }
                }
            }
        }

        self.canvas.borrow_mut().save_with(|canvas| {
            // Falcon (A2, 15 November 2026): `offset` is the fit's half-stroke in LOGICAL px, but the path's points
            // above are already in physical px, so the offset is scaled too (it was applied unscaled: 0.7 screen px
            // at every scale instead of 0.7 x the scale). See FALCON-CHANGES.md.
            canvas.translate(offset.x * self.scale_factor.get(), offset.y * self.scale_factor.get());
            if let Some(fill_paint) = &fill_paint {
                canvas.fill_path(&femtovg_path, fill_paint);
            }
            if let Some(border_paint) = &border_paint {
                canvas.stroke_path(&femtovg_path, border_paint);
            }
        })
    }

    /// Draws a rectangular shadow shape, which is usually placed underneath another rectangular shape
    /// with an offset (the drop-shadow-offset-x/y). The algorithm follows the HTML Canvas spec 4.12.5.1.18:
    ///  * Create a new image to cache the shadow rendering
    ///  * Fill the image with transparent "black"
    ///  * Draw the (rounded) rectangle at shadow offset_x/offset_y
    ///  * Blur the image
    ///  * Fill the image with the shadow color and SourceIn as composition mode
    ///  * Draw the shadow image
    fn draw_box_shadow(
        &mut self,
        box_shadow: Pin<&items::BoxShadow>,
        item_rc: &ItemRc,
        _size: LogicalSize,
    ) {
        if box_shadow.color().alpha() == 0
            || (box_shadow.blur() == LogicalLength::zero()
                && box_shadow.offset_x() == LogicalLength::zero()
                && box_shadow.offset_y() == LogicalLength::zero())
        {
            return;
        }
        // TODO: implement inset shadows and spread for femtovg. Until then, skip rendering inset
        // shadows entirely (otherwise they'd render incorrectly as a drop shadow). Spread is
        // silently ignored.
        if box_shadow.inset() {
            return;
        }

        let cache_entry = self.box_shadow_cache.get_box_shadow(
            item_rc,
            self.graphics_cache,
            box_shadow,
            self.scale_factor,
            |shadow_options| {
                let blur = shadow_options.blur;
                let width = shadow_options.width;
                let height = shadow_options.height;
                let radius = shadow_options.radius;
                // Falcon (FALCON-CHANGES.md, "a shadow's whole fall"): `pad`, the room round the shape, is 1.5 times
                // the blur (3 sigma, where femtovg's blur filter ends), so the fall is not cut; upstream's is the blur.
                let pad = blur * 1.5;

                let shadow_rect = PhysicalRect::new(
                    PhysicalPoint::default(),
                    PhysicalSize::from_lengths(width + pad * 2., height + pad * 2.),
                );

                let shadow_image_width = shadow_rect.width().ceil() as u32;
                let shadow_image_height = shadow_rect.height().ceil() as u32;

                // Falcon patch (FALCON-CHANGES.md, 1 December 2026, `shadow_masks.rs`): the blurred shape before its
                // colour is kept per geometry. A shadow whose mask is kept copies it and lays its colour over the
                // copy (upstream's own last step, below); a mask is made and kept when this element's shadow is made
                // again with the same geometry (its colour is changing). Any other shadow goes upstream's way.
                let shape = crate::shadow_masks::Shape::of(shadow_options);
                let entry = |image| Some(ItemGraphicsCacheEntry::Shadow { image, shape });
                let masks_on = crate::shadow_masks::on();
                let mask_bytes = crate::shadow_masks::bytes(shadow_image_width, shadow_image_height);
                let frame = self.layer_frame;
                let kept_mask =
                    if masks_on { self.shadow_masks.borrow_mut().get(&shape, &self.canvas, frame) } else { None };
                let keeps_mask = kept_mask.is_none()
                    && masks_on
                    && crate::shadow_masks::fits(mask_bytes)
                    && self.shadow_masks.borrow().room_for(mask_bytes, frame)
                    && self
                        .graphics_cache
                        .with_entry(item_rc, |old| match old {
                            Some(ItemGraphicsCacheEntry::Shadow { shape: before, .. }) if *before == shape => Some(()),
                            _ => None,
                        })
                        .is_some();
                if let Some(mask) = kept_mask {
                    let shadow_image =
                        Texture::for_layer(&self.canvas, self.layer_pool, shadow_image_width, shadow_image_height)?;
                    crate::shadow_masks::count_coloured();
                    self.canvas.borrow_mut().save();
                    let size = (shadow_image_width, shadow_image_height);
                    self.colour_shadow_from_mask(&mask, &shadow_image, size, shadow_rect, box_shadow.color());
                    return entry(shadow_image);
                }

                let shadow_image = Texture::new_empty_on_gpu(
                    &self.canvas,
                    shadow_image_width,
                    shadow_image_height,
                )?;
                crate::shadow_masks::count_blurred();

                {
                    let mut canvas = self.canvas.borrow_mut();
                    canvas.save();

                    canvas.set_render_target(shadow_image.as_render_target());

                    canvas.reset();

                    canvas.clear_rect(
                        0,
                        0,
                        shadow_rect.width().ceil() as u32,
                        shadow_rect.height().ceil() as u32,
                        femtovg::Color::rgba(0, 0, 0, 0),
                    );

                    let shadow_path = rect_with_radius_to_path(
                        PhysicalRect::new(
                            PhysicalPoint::from_lengths(pad, pad),
                            PhysicalSize::from_lengths(width, height),
                        ),
                        radius,
                    );
                    canvas.fill_path(
                        &shadow_path,
                        &femtovg::Paint::color(femtovg::Color::rgb(255, 255, 255)),
                    );
                }

                let shadow_image = if blur.get() > 0. {
                    let blurred_image = shadow_image
                        .filter(femtovg::ImageFilter::GaussianBlur { sigma: blur.get() / 2. });

                    self.canvas.borrow_mut().set_render_target(blurred_image.as_render_target());

                    self.textures_to_delete_after_flush.borrow_mut().push(shadow_image);

                    blurred_image
                } else {
                    shadow_image
                };

                // Falcon patch (`shadow_masks.rs`): this element's shadow is changing its colour: what is drawn so
                // far is kept as the geometry's mask, and the colour goes over a copy of it.
                if keeps_mask
                    && let Some(coloured) =
                        Texture::for_layer(&self.canvas, self.layer_pool, shadow_image_width, shadow_image_height)
                {
                    let gone = self.shadow_masks.borrow_mut().insert(shape, shadow_image.clone(), mask_bytes, frame);
                    self.textures_to_delete_after_flush.borrow_mut().extend(gone);
                    let size = (shadow_image_width, shadow_image_height);
                    self.colour_shadow_from_mask(&shadow_image, &coloured, size, shadow_rect, box_shadow.color());
                    return entry(coloured);
                }

                {
                    let mut canvas = self.canvas.borrow_mut();

                    canvas.global_composite_operation(femtovg::CompositeOperation::SourceIn);

                    let mut shadow_image_rect = femtovg::Path::new();
                    shadow_image_rect.rect(0., 0., shadow_rect.width(), shadow_rect.height());
                    canvas.fill_path(
                        &shadow_image_rect,
                        &femtovg::Paint::color(to_femtovg_color(&box_shadow.color())),
                    );

                    canvas.restore();

                    canvas.set_render_target(self.current_render_target());
                }

                entry(shadow_image)
            },
        );

        let shadow_image = match &cache_entry {
            Some(cached_shadow_image) => cached_shadow_image.as_texture(),
            None => return, // Zero width or height shadow
        };

        let shadow_image_size = match shadow_image.size() {
            Some(size) => size,
            None => return,
        };

        // On the paint for the box shadow, we don't need anti-aliasing on the fringes,
        // since we are just blitting a texture. This saves a triangle strip for the stroke.
        let shadow_image_paint = shadow_image.as_paint().with_anti_alias(false);
        // Falcon (outside-only shadow, below): its fill keeps the paint's anti-aliasing for the hole's edge; made here,
        // as `as_paint` reads the canvas.
        let spread = box_shadow.spread().get();
        let outside_paint = (spread == OUTSIDE_ONLY_SPREAD).then(|| shadow_image.as_paint());
        let opaque_edge = spread == OUTSIDE_ONLY_OPAQUE_EDGE_SPREAD;

        let mut shadow_image_rect = femtovg::Path::new();
        shadow_image_rect.rect(
            0.,
            0.,
            shadow_image_size.width as f32,
            shadow_image_size.height as f32,
        );

        self.canvas.borrow_mut().save_with(|canvas| {
            let blur = box_shadow.blur() * self.scale_factor;
            // Falcon: the texture's room round the shape, as above.
            let pad = blur * 1.5;
            let offset = LogicalPoint::from_lengths(box_shadow.offset_x(), box_shadow.offset_y())
                * self.scale_factor;
            canvas.translate(offset.x - pad.get(), offset.y - pad.get());
            // Falcon (FALCON-CHANGES.md, 22 November 2026, "a shadow outside its shape only"): a shadow whose spread is
            // exactly `OUTSIDE_ONLY_SPREAD` or `OUTSIDE_ONLY_OPAQUE_EDGE_SPREAD` (femtovg ignores spread otherwise) is
            // drawn only outside the element's own rounded rectangle, so it reaches the rounded corner: the texture fills
            // its rectangle with the shape as a hole (see the two constants for the hole's edge). Curves are flattened
            // as finely as at 125 % and up (R1) for this fill at every scale, then the canvas's tolerance is put back.
            if outside_paint.is_some() || opaque_edge {
                // The hole: the shape itself, or (an opaque edge) the shape half a pixel in, its radii half a pixel less.
                let inset = if opaque_edge { 0.5 } else { 0.0 };
                let size = _size * self.scale_factor;
                let mut radius = box_shadow.logical_border_radius() * self.scale_factor;
                for r in [&mut radius.top_left, &mut radius.top_right, &mut radius.bottom_right, &mut radius.bottom_left] {
                    *r = (*r - inset).max(0.0);
                }
                let mut outside = shadow_image_rect.clone();
                push_rect_with_radius(
                    &mut outside,
                    PhysicalRect::new(
                        PhysicalPoint::new(pad.get() - offset.x + inset, pad.get() - offset.y + inset),
                        PhysicalSize::new((size.width - 2.0 * inset).max(0.0), (size.height - 2.0 * inset).max(0.0)),
                    ),
                    radius,
                );
                outside.solidity(femtovg::Solidity::Hole);
                let fine = self.scale_factor.get() <= 1.0;
                if fine {
                    canvas.set_path_antialias(1.0, crate::PATH_TESS_TOL);
                }
                // The opaque edge's hole is not anti-aliased (a pixel is in while its centre is): the frame drawn
                // over it smooths the edge.
                canvas.fill_path(&outside, outside_paint.as_ref().unwrap_or(&shadow_image_paint));
                if fine {
                    // What `Canvas::set_size` set for a scale of 1 (`lib.rs` changes it only above 1).
                    canvas.set_path_antialias(1.0, 0.25);
                }
                return;
            }
            canvas.fill_path(&shadow_image_rect, &shadow_image_paint);
        });
    }

    fn visit_opacity(
        &mut self,
        opacity_item: Pin<&Opacity>,
        item_rc: &ItemRc,
        _size: LogicalSize,
    ) -> RenderingResult {
        let opacity = opacity_item.opacity();
        // Falcon patch (FALCON-CHANGES.md, 18 November 2026, fewer passes): an element at opacity EXACTLY 0 (the value
        // after its animation; an ended animation lands on its target exactly) is not drawn at all: no layer, no draw,
        // its children not visited. Before, one with children was drawn into its own texture and blended at alpha 0
        // (two render passes for nothing; four of a grid tile's six), and one without at global alpha 0; either leaves
        // the target as it was. Its cached layer, if any, is released, as for an element that needs no layer: drawn
        // again from its current content when it shows (a hidden badge keeps no texture and stencil meanwhile).
        if opacity == 0.0 {
            self.layer_cache.release(item_rc);
            return RenderingResult::ContinueRenderingWithoutChildren;
        }
        if Opacity::need_layer(item_rc, opacity) {
            self.render_and_blend_layer(opacity, item_rc)
        } else {
            self.apply_opacity(opacity);
            self.layer_cache.release(item_rc);
            RenderingResult::ContinueRenderingChildren
        }
    }

    fn visit_layer(
        &mut self,
        layer_item: Pin<&Layer>,
        self_rc: &ItemRc,
        _size: LogicalSize,
    ) -> RenderingResult {
        if layer_item.cache_rendering_hint() {
            self.render_and_blend_layer(1.0, self_rc)
        } else {
            self.layer_cache.release(self_rc);
            RenderingResult::ContinueRenderingChildren
        }
    }

    fn visit_clip(
        &mut self,
        clip_item: Pin<&Clip>,
        item_rc: &ItemRc,
        size: LogicalSize,
    ) -> RenderingResult {
        if !clip_item.clip() {
            return RenderingResult::ContinueRenderingChildren;
        }

        // Note: This is correct, combine_clip and get_current_clip operate on logical coordinates.
        let geometry = LogicalRect::from(size);

        // Falcon (22 November 2026, the title bar's frame cost; FALCON-CHANGES.md): an enabled clip whose own logical
        // width or height is zero (or less) admits no pixel, under any transform, so its children are not visited.
        // Slint hides an element (`visible: false`) by standing it in a clip of no area; upstream then built that
        // clip's path, asked the canvas for its bounds (a path flatten), intersected the scissor to nothing and
        // visited every child under it, on every frame, for every hidden element (about 0.04 ms each in a debug
        // build). Nothing a child does while visited under an empty scissor is needed: it draws nothing (a child's
        // own layer or opacity group is blended through the empty scissor too); a cached layer's entry is kept valid
        // by its property tracker, not by a visit, so it is drawn again from its current content when it shows; the
        // clip's own size and `clip` are read above, so the frame in which the clip has area (or a hidden element
        // shows: its clip turns off) is asked for and visits the children as before; and no backdrop marker is
        // reached inside it (none was drawn). One difference, in no element of Falcon's (a visibility clip never
        // grows, it turns off): a cached layer whose content changed while its clip had no area is drawn on the clip's
        // first frame with area instead of while hidden, so in a clip that grows from zero it settles with the growth
        // (a layer drawn while an animation runs is drawn resampled, then exactly, `layer_for_here`). The renderer
        // row `a_clip_with_no_area_skips_its_children_and_opens_exactly` (platform-tests/backdrop.rs) holds this.
        if geometry.is_empty() {
            crate::hidden_clips::skipped();
            self.layer_cache.release(item_rc);
            return RenderingResult::ContinueRenderingWithoutChildren;
        }

        // If clipping is enabled but the clip element is outside the visible range, then we don't
        // need to bother doing anything, not even rendering the children.
        if !self.get_current_clip().intersects(&geometry) {
            return RenderingResult::ContinueRenderingWithoutChildren;
        }

        let radius = clip_item.logical_border_radius();
        let border_width = clip_item.border_width();

        if !radius.is_zero() {
            if let Some((layer_origin, layer_image)) = self.layer_for_here(item_rc)
                && let Some(layer_image_size) = layer_image.texture.size()
            {
                // Falcon (A10, R5): the texture begins `phase` before the layer's origin, on a whole pixel.
                let layer_origin = layer_image.drawn_from(layer_origin);
                let layer_image_width = layer_image_size.width as f32;
                let layer_image_height = layer_image_size.height as f32;
                let layer_image_paint = femtovg::Paint::image(
                    layer_image.texture.id(),
                    layer_origin.x,
                    layer_origin.y,
                    layer_image_width,
                    layer_image_height,
                    0.0,
                    1.0,
                );

                let layer_path = clip_path_for_rect_alike_item(
                    geometry,
                    radius,
                    border_width,
                    self.scale_factor,
                );

                self.canvas.borrow_mut().save_with(|canvas| {
                    // The layer_path can be bigger than the layer image (e.g. when the children occupy
                    // a smaller region than the clip), so clip to avoid the image paint extending past
                    // the image bounds.
                    canvas.intersect_scissor(
                        layer_origin.x,
                        layer_origin.y,
                        layer_image_width,
                        layer_image_height,
                    );
                    canvas.fill_path(&layer_path, &layer_image_paint);
                });
            }

            RenderingResult::ContinueRenderingWithoutChildren
        } else {
            self.layer_cache.release(item_rc);
            self.combine_clip(geometry, radius, border_width);
            RenderingResult::ContinueRenderingChildren
        }
    }

    fn combine_clip(
        &mut self,
        clip_rect: LogicalRect,
        radius: LogicalBorderRadius,
        border_width: LogicalLength,
    ) -> bool {
        let clip = &mut self.state.last_mut().unwrap().scissor;
        let clip_region_valid = match clip.intersection(&clip_rect) {
            Some(r) => {
                *clip = r;
                true
            }
            None => {
                *clip = LogicalRect::default();
                false
            }
        };

        // Falcon (22 November 2026): counted for the renderer rows (`hidden_clips`): a path and a bounds query for a
        // rectangle with no area clip nothing.
        if clip_rect.is_empty() {
            crate::hidden_clips::empty_path();
        }
        let clip_path =
            clip_path_for_rect_alike_item(clip_rect, radius, border_width, self.scale_factor);

        let clip_path_bounds = path_bounding_box(&self.canvas, &clip_path);

        self.canvas.borrow_mut().intersect_scissor(
            clip_path_bounds.min.x,
            clip_path_bounds.min.y,
            clip_path_bounds.width(),
            clip_path_bounds.height(),
        );

        // femtovg only supports rectangular clipping. Non-rectangular clips must be handled via `apply_clip`,
        // which can render children into a layer.
        debug_assert!(radius.is_zero());

        clip_region_valid
    }

    fn get_current_clip(&self) -> LogicalRect {
        self.state.last().unwrap().scissor
    }

    fn save_state(&mut self) {
        self.canvas.borrow_mut().save();
        self.state.push(self.state.last().unwrap().clone());
    }

    fn restore_state(&mut self) {
        self.state.pop();
        self.canvas.borrow_mut().restore();
    }

    fn scale_factor(&self) -> f32 {
        self.scale_factor.get()
    }

    fn draw_cached_pixmap(
        &mut self,
        item_rc: &ItemRc,
        update_fn: &dyn Fn(&mut dyn FnMut(u32, u32, &[u8])),
    ) {
        let canvas = &self.canvas;

        let cache_entry = self.graphics_cache.get_or_update_cache_entry(item_rc, || {
            let mut cached_image = None;
            update_fn(&mut |width: u32, height: u32, data: &[u8]| {
                use rgb::FromSlice;
                let img = imgref::Img::new(data.as_rgba(), width as usize, height as usize);
                if let Ok(image_id) =
                    canvas.borrow_mut().create_image(img, femtovg::ImageFlags::PREMULTIPLIED)
                {
                    cached_image =
                        Some(ItemGraphicsCacheEntry::Texture(Texture::adopt(canvas, image_id)))
                };
            });
            cached_image
        });
        let image_id = match cache_entry {
            Some(ItemGraphicsCacheEntry::Texture(texture)) => texture.id,
            Some(ItemGraphicsCacheEntry::ColorizedImage { .. } | ItemGraphicsCacheEntry::Shadow { .. }) => unreachable!(),
            None => return,
        };
        let mut canvas = self.canvas.borrow_mut();

        let image_info = canvas.image_info(image_id).unwrap();
        let (width, height) = (image_info.width() as f32, image_info.height() as f32);
        let fill_paint = femtovg::Paint::image(image_id, 0., 0., width, height, 0.0, 1.0);
        let mut path = femtovg::Path::new();
        path.rect(0., 0., width, height);
        canvas.fill_path(&path, &fill_paint);
    }

    fn draw_string(&mut self, string: &str, color: Color) {
        sharedparley::draw_text(
            self,
            std::pin::pin!((SharedString::from(string), Brush::from(color))),
            None,
            logical_size_from_api(self.window.size().to_logical(self.scale_factor())),
            None,
        );
    }

    fn draw_image_direct(&mut self, image: i_slint_core::graphics::Image) {
        let target_size = LogicalSize::from_untyped(image.size().cast()) * self.scale_factor;
        if target_size.is_empty() {
            return;
        }

        let image_inner: &ImageInner = (&image).into();

        let target_size_for_scalable_source = image_inner.is_svg().then(|| target_size.cast());

        // Falcon patch (FALCON-CHANGES.md, 1 December 2026): a run-time picture takes the window's shared texture
        // (`picture_cache.rs`); any other image goes upstream's way.
        let shared = self.picture_cache.borrow_mut().texture(
            image_inner,
            &self.canvas,
            Default::default(),
            Default::default(),
        );
        let Some(cached_image) = shared.unwrap_or_else(|| TextureCacheKey::new(
            image_inner,
            target_size_for_scalable_source,
            Default::default(),
            Default::default(),
        )
        .and_then(|cache_key| {
            self.texture_cache.borrow_mut().lookup_image_in_cache_or_create(cache_key, || {
                Texture::new_from_image(
                    image_inner,
                    &self.canvas,
                    target_size_for_scalable_source,
                    Default::default(),
                    Default::default(),
                )
            })
        })
        .or_else(|| {
            Texture::new_from_image(
                image_inner,
                &self.canvas,
                target_size_for_scalable_source,
                Default::default(),
                Default::default(),
            )
        })) else {
            return;
        };

        let image_id = cached_image.id;
        let image_size = cached_image.size().unwrap_or_default().cast();

        let (source_width, source_height) = (image_size.width, image_size.height);

        let fill_paint =
            femtovg::Paint::image(image_id, 0., 0., image_size.width, image_size.height, 0.0, 1.0)
                // We preserve the rectangular shape of the image, so there's no need to apply anti-aliasing
                // at the edges
                .with_anti_alias(false);

        let mut path = femtovg::Path::new();
        path.rect(0., 0., source_width, source_height);

        self.canvas.borrow_mut().save_with(|canvas| {
            canvas.fill_path(&path, &fill_paint);
        })
    }

    fn window(&self) -> &i_slint_core::window::WindowInner {
        i_slint_core::window::WindowInner::from_pub(self.window)
    }

    fn as_any(&mut self) -> Option<&mut dyn std::any::Any> {
        None
    }

    fn translate(&mut self, distance: LogicalVector) {
        let physical_distance = distance * self.scale_factor;
        self.canvas.borrow_mut().translate(physical_distance.x, physical_distance.y);
        let clip = &mut self.state.last_mut().unwrap().scissor;
        *clip = clip.translate(-distance)
    }

    fn rotate(&mut self, angle_in_degrees: f32) {
        let angle_in_radians = angle_in_degrees.to_radians();
        self.canvas.borrow_mut().rotate(angle_in_radians);
        let clip = &mut self.state.last_mut().unwrap().scissor;
        // Compute the bounding box of the rotated rectangle
        let (sin, cos) = (-angle_in_radians).sin_cos();
        let rotate_point = |p: LogicalPoint| (p.x * cos - p.y * sin, p.x * sin + p.y * cos);
        let corners = [
            rotate_point(clip.origin),
            rotate_point(clip.origin + euclid::vec2(clip.width(), 0.)),
            rotate_point(clip.origin + euclid::vec2(0., clip.height())),
            rotate_point(clip.origin + clip.size),
        ];
        let origin: LogicalPoint = (
            corners.iter().fold(f32::MAX, |a, b| b.0.min(a)),
            corners.iter().fold(f32::MAX, |a, b| b.1.min(a)),
        )
            .into();
        let end: LogicalPoint = (
            corners.iter().fold(f32::MIN, |a, b| b.0.max(a)),
            corners.iter().fold(f32::MIN, |a, b| b.1.max(a)),
        )
            .into();
        *clip = LogicalRect::new(origin, (end - origin).into());
    }

    fn scale(&mut self, x_factor: f32, y_factor: f32) {
        self.canvas.borrow_mut().scale(x_factor, y_factor);
        let clip = &mut self.state.last_mut().unwrap().scissor;
        clip.origin.x /= x_factor;
        clip.origin.y /= y_factor;
        clip.size.width /= x_factor;
        clip.size.height /= y_factor;
    }

    fn apply_opacity(&mut self, opacity: f32) {
        let state = &mut self.state.last_mut().unwrap().global_alpha;
        *state *= opacity;
        self.canvas.borrow_mut().set_global_alpha(*state);
    }
}

#[derive(Clone)]
pub enum GlyphBrush {
    Fill(femtovg::Paint),
    Stroke(femtovg::Paint),
}

impl<'a, R: femtovg::Renderer + TextureImporter> GlyphRenderer for GLItemRenderer<'a, R> {
    type PlatformBrush = GlyphBrush;

    fn platform_text_fill_brush(
        &mut self,
        brush: Brush,
        size: LogicalSize,
    ) -> Option<Self::PlatformBrush> {
        let text_path = rect_to_path((size * self.scale_factor).into());
        self.brush_to_paint(brush, &text_path).map(GlyphBrush::Fill)
    }

    fn platform_brush_for_color(
        &mut self,
        color: &i_slint_core::Color,
    ) -> Option<Self::PlatformBrush> {
        if color.alpha() == 0 {
            None
        } else {
            Some(GlyphBrush::Fill(femtovg::Paint::color(to_femtovg_color(color))))
        }
    }

    fn platform_text_stroke_brush(
        &mut self,
        stroke_brush: Brush,
        physical_stroke_width: f32,
        size: LogicalSize,
    ) -> Option<Self::PlatformBrush> {
        let text_path = rect_to_path((size * self.scale_factor).into());
        match self.brush_to_paint(stroke_brush.clone(), &text_path) {
            Some(mut paint) => {
                paint.set_line_width(physical_stroke_width);
                Some(GlyphBrush::Stroke(paint))
            }
            None => None,
        }
    }

    fn draw_glyph_run(
        &mut self,
        font: &parley::FontData,
        font_size: PhysicalLength,
        normalized_coords: &[i16],
        _synthesis: &fontique::Synthesis,
        mut brush: Self::PlatformBrush,
        y_offset: sharedparley::PhysicalLength,
        glyphs_it: &mut dyn Iterator<Item = parley::layout::Glyph>,
    ) {
        let font_id = font_cache::FONT_CACHE.with(|cache| cache.borrow_mut().font(font));

        let glyphs_it = glyphs_it.map(|glyph| femtovg::PositionedGlyph {
            x: glyph.x,
            y: glyph.y + y_offset.get(),
            glyph_id: glyph.id as u16,
        });

        let mut canvas = self.canvas.borrow_mut();

        // When rendering text, the canvas needs to be aligned to the pixel grid.
        Self::align_canvas_during(&mut *canvas, |canvas| match &mut brush {
            GlyphBrush::Fill(paint) => {
                paint.set_font_size(font_size.get());
                canvas.fill_glyph_run(font_id, normalized_coords, glyphs_it, paint).unwrap();
            }
            GlyphBrush::Stroke(paint) => {
                paint.set_font_size(font_size.get());
                canvas.stroke_glyph_run(font_id, normalized_coords, glyphs_it, paint).unwrap();
            }
        })
    }

    fn fill_rectangle(
        &mut self,
        physical_rect: sharedparley::PhysicalRect,
        brush: Self::PlatformBrush,
    ) {
        let paint = match brush {
            GlyphBrush::Fill(paint) => paint,
            GlyphBrush::Stroke(paint) => paint,
        };

        let mut path = femtovg::Path::new();
        path.rect(
            physical_rect.min_x(),
            physical_rect.min_y(),
            physical_rect.width(),
            physical_rect.height(),
        );

        // When rendering text we align to the pixel grid, so do the same for underlines,
        // selection, etc.
        Self::align_canvas_during(&mut *self.canvas.borrow_mut(), |canvas| {
            canvas.fill_path(&path, &paint)
        });
    }
}

impl<'a, R: femtovg::Renderer + TextureImporter> LayerRenderer<'a> for GLItemRenderer<'a, R> {
    type LayerTarget = Rc<Texture<R>>;
    type Image = LayerImage<R>;

    fn layer_cache(&self) -> &'a ItemCache<Option<(PhysicalPoint, Self::Image)>> {
        self.layer_cache
    }

    fn create_layer_target(
        &mut self,
        item_rc: &ItemRc,
        physical_size: euclid::Size2D<f32, i_slint_core::lengths::PhysicalPx>,
    ) -> Option<Self::LayerTarget> {
        let mut size = physical_size.ceil().try_cast::<u32>()?;
        if size.width == 0 || size.height == 0 {
            return None;
        }
        // Falcon (A10, R5): one more texel each way, for the part of a pixel the children are drawn into the
        // texture by (`render_into_layer`).
        if self.layer_place(PhysicalPoint::default()).is_some() {
            size.width += 1;
            size.height += 1;
        }

        // Reuse the previously cached layer texture if its size matches: the
        // cache entry holds the only other reference, so once we return from
        // the outer `get_or_update_cache_entry` that ref is dropped. Falcon (A10, R5): or the texture of
        // the entry `layer_for_here` has just released, to draw the layer again for its new phase.
        let reused = self
            .layer_cache
            .with_entry(item_rc, |cache_entry| match cache_entry {
                Some((_, image)) if image.texture.size() == Some(size.to_untyped()) => {
                    let cloned = image.texture.clone();
                    debug_assert_eq!(Rc::strong_count(&cloned), 2);
                    Some(cloned)
                }
                _ => None,
            })
            .or_else(|| self.layer_spare.take().filter(|t| t.size() == Some(size.to_untyped())));

        reused.or_else(|| {
            *self.metrics.layers_created.as_mut().unwrap() += 1;
            // Falcon patch (27 November 2026): a texture of exactly this size that a layer let go, else a new one
            // (`layer_pool`); it goes back to the pool when this layer lets go of it.
            Texture::for_layer(&self.canvas, self.layer_pool, size.width, size.height)
        })
    }

    fn render_into_layer(
        &mut self,
        layer_image: Self::LayerTarget,
        item_rc: &ItemRc,
        bounding_rect: LogicalRect,
    ) -> Self::Image {
        let render_target = layer_image.as_render_target();
        let size = layer_image.size().unwrap_or_default();
        let previous_render_target = self.current_render_target();
        let physical_origin = bounding_rect.origin.cast() * self.scale_factor;
        // Falcon (A10, R5): read from the transform the layer will be drawn back under, before the canvas is reset.
        let place = self.layer_place(physical_origin);
        let shift = place.as_ref().map_or((-physical_origin.x, -physical_origin.y), |p| p.shift);
        LAYER_STATS.with(|s| {
            let mut v = s.get();
            v.rendered += 1;
            s.set(v);
        });

        self.save_state();
        *self.state.last_mut().unwrap() = State {
            scissor: bounding_rect,
            global_alpha: 1.,
            current_render_target: render_target,
        };

        {
            let mut canvas = self.canvas.borrow_mut();
            canvas.set_render_target(render_target);
            canvas.reset();
            canvas.clear_rect(0, 0, size.width, size.height, femtovg::Color::rgba(0, 0, 0, 0));
            canvas.translate(shift.0, shift.1);
        }

        let window_adapter = self.window().window_adapter();
        let outer_unsettled = std::mem::replace(&mut self.layer_unsettled, false);
        i_slint_core::item_rendering::render_item_children(
            self,
            item_rc.item_tree(),
            item_rc.index() as isize,
            &window_adapter,
        );
        // A layer inside this one that went back resampled is in this texture, and in every texture round it.
        let unsettled = std::mem::replace(&mut self.layer_unsettled, outer_unsettled);
        self.layer_unsettled |= unsettled;

        self.canvas.borrow_mut().set_render_target(previous_render_target);
        self.restore_state();

        let phase = place.map(|p| p.phase);
        LayerImage { texture: layer_image, phase, seen: Rc::new(Cell::new(phase)), unsettled, frame: self.layer_frame }
    }
}

impl<R: femtovg::Renderer + TextureImporter> LayerImage<R> {
    /// Where the texture is drawn back from, for a layer whose origin is `origin`.
    fn drawn_from(&self, origin: PhysicalPoint) -> PhysicalPoint {
        match self.phase {
            Some((fx, fy)) => PhysicalPoint::new(origin.x - fx, origin.y - fy),
            None => origin,
        }
    }
}

impl<'a, R: femtovg::Renderer + TextureImporter> GLItemRenderer<'a, R> {
    /// Falcon patch (`shadow_masks.rs`): `coloured` becomes a shadow's texture from its geometry's `mask` (the blurred
    /// shape in white): the mask copied texel for texel, then `colour` laid over the copy by the step upstream lays it
    /// over the blurred shape with, so the texture holds what upstream's holds. The caller has saved the canvas's
    /// state; it is restored here and the frame's render target put back.
    fn colour_shadow_from_mask(
        &self,
        mask: &Rc<Texture<R>>,
        coloured: &Rc<Texture<R>>,
        size: (u32, u32),
        shadow_rect: PhysicalRect,
        colour: Color,
    ) {
        // Made first: `as_paint` reads the canvas.
        let mask_paint = mask.as_paint().with_anti_alias(false);
        let mut canvas = self.canvas.borrow_mut();
        canvas.set_render_target(coloured.as_render_target());
        canvas.reset();
        // The whole texture is written (a kept layer texture holds what its last user drew).
        canvas.global_composite_operation(femtovg::CompositeOperation::Copy);
        let mut whole = femtovg::Path::new();
        whole.rect(0., 0., size.0 as f32, size.1 as f32);
        canvas.fill_path(&whole, &mask_paint);

        canvas.global_composite_operation(femtovg::CompositeOperation::SourceIn);
        let mut shadow_image_rect = femtovg::Path::new();
        shadow_image_rect.rect(0., 0., shadow_rect.width(), shadow_rect.height());
        canvas.fill_path(&shadow_image_rect, &femtovg::Paint::color(to_femtovg_color(&colour)));

        canvas.restore();
        canvas.set_render_target(self.current_render_target());
    }

    pub(super) fn new(
        canvas: &CanvasRc<R>,
        graphics_cache: &'a ItemGraphicsCache<R>,
        layer_cache: &'a LayerCache<R>,
        layer_pool: &'a crate::layer_pool::LayerPoolRc<R>,
        texture_cache: &'a RefCell<super::images::TextureCache<R>>,
        picture_cache: &'a RefCell<crate::picture_cache::PictureCache<R>>,
        shadow_masks: &'a RefCell<crate::shadow_masks::ShadowMasks<R>>,
        text_layout_cache: &'a sharedparley::TextLayoutCache,
        window: &'a i_slint_core::api::Window,
        width: u32,
        height: u32,
    ) -> Self {
        let scale_factor = ScaleFactor::new(window.scale_factor());
        Self {
            graphics_cache,
            layer_cache,
            layer_pool,
            texture_cache,
            picture_cache,
            shadow_masks,
            box_shadow_cache: Default::default(),
            layer_spare: None,
            layers_moving: false,
            layer_unsettled: false,
            paths_moving: false,
            layer_frame: LAYER_FRAME.with(|f| {
                f.set(f.get() + 1);
                f.get()
            }),
            canvas: canvas.clone(),
            textures_to_delete_after_flush: Default::default(),
            window,
            scale_factor,
            text_layout_cache,
            state: vec![State {
                scissor: LogicalRect::new(
                    LogicalPoint::default(),
                    PhysicalSize::new(width as f32, height as f32) / scale_factor,
                ),
                global_alpha: 1.,
                current_render_target: femtovg::RenderTarget::Screen,
            }],
            metrics: RenderingMetrics { layers_created: Some(0), ..Default::default() },
            exact_paths: None,
            #[cfg(feature = "unstable-wgpu-29")]
            mid_frame: None,
        }
    }

    /// Falcon (A10, R5): where a layer whose origin is `physical_origin` under the current transform is drawn, so
    /// that its texture begins on a whole pixel of the current target (the screen, or the layer it lies in, itself
    /// on whole pixels). `None` under a rotation or a scale, and with [`set_aligned_layers`] off. The children's
    /// translation is the current one less a whole number of pixels, so every sum inside the layer ends on the
    /// fraction it has when drawn directly.
    fn layer_place(&self, physical_origin: PhysicalPoint) -> Option<LayerPlace> {
        if !ALIGNED_LAYERS.with(Cell::get) {
            return None;
        }
        let [a, b, c, d, x, y] = self.canvas.borrow().transform().0;
        if !(a.approx_eq(&1.) && b.approx_eq(&0.) && c.approx_eq(&0.) && d.approx_eq(&1.)) {
            return None;
        }
        // (the phase, the whole pixel the texture begins on)
        let split = |v: f32| {
            let n = v.floor();
            let f = v - n;
            if f > 1. - LAYER_PHASE_EPS {
                (0., n + 1.)
            } else if f < LAYER_PHASE_EPS {
                (0., n)
            } else {
                (f, n)
            }
        };
        let ((fx, nx), (fy, ny)) = (split(x + physical_origin.x), split(y + physical_origin.y));
        Some(LayerPlace { phase: (fx, fy), shift: (x - nx, y - ny) })
    }

    /// Falcon (A10, R5): the layer of `item_rc` for where it is drawn now. The cache knows what the children read,
    /// not where their host is, so a cached layer may have been drawn for another part of a pixel:
    /// - a host that is MOVING (its phase is not the one of the last frame: a list scrolling, a panel dragged) gets
    ///   its cached layer back as it is, resampled as upstream does (drawing every tile of a scrolling grid again
    ///   in every frame cost four times the frame, measured), and one more frame is asked for;
    /// - a host that has come to REST (the phase of the last frame) has its layer drawn again for that place, into
    ///   the same texture. So one frame after anything stops, it is on whole pixels.
    /// A cached layer that holds a resampled layer of an earlier frame (`unsettled`) is drawn again too, so the
    /// layer inside it gets its turn.
    fn layer_for_here(&mut self, item_rc: &ItemRc) -> Option<(PhysicalPoint, LayerImage<R>)> {
        let (origin, image) = i_slint_core::item_rendering::render_layer(self, item_rc)?;
        let now = self.layer_place(origin).map(|p| p.phase);
        let stale_inside = image.unsettled && image.frame != self.layer_frame;
        if same_layer_phase(image.phase, now) && !stale_inside {
            image.seen.set(now);
            return Some((origin, image));
        }
        if !same_layer_phase(image.seen.get(), now) {
            image.seen.set(now);
            self.layer_unsettled = true;
            if !self.layers_moving {
                self.layers_moving = true;
                // Falcon patch: settling the layer is Falcon demand for the next frame.
                let _caller = crate::frame_trace::caller(self.window, crate::frame_trace::Cause::Falcon);
                self.window.request_redraw();
            }
            LAYER_STATS.with(|s| {
                let mut v = s.get();
                v.resampled += 1;
                s.set(v);
            });
            return Some((origin, image));
        }
        self.layer_spare = Some(image.texture);
        self.layer_cache.release(item_rc);
        LAYER_STATS.with(|s| {
            let mut v = s.get();
            v.rephased += 1;
            s.set(v);
        });
        let again = i_slint_core::item_rendering::render_layer(self, item_rc);
        self.layer_spare = None;
        again
    }

    /// Falcon (A10, R3): see `exact_paths`.
    pub(super) fn set_exact_paths(&mut self, store: &'a RefCell<super::exact_paths::ExactPaths>) {
        self.exact_paths = Some(store);
    }

    /// Falcon patch: see `mid_frame`.
    #[cfg(feature = "unstable-wgpu-29")]
    pub(super) fn set_mid_frame(&mut self, target: &'a MidTarget<'a>, submit: &'a MidSubmit<'a>) {
        self.mid_frame = Some((target, submit));
    }

    /// Falcon patch: if `item` is a registered backdrop marker, let the hook render the marker's
    /// texture from the frame beneath it. The renderer flushes what has been drawn so far only when
    /// something drawn since the last flush lies in the part of the frame the hook reads (so the two
    /// pills, or panels side by side, cost one flush), and submits the flush and the hook's commands
    /// together. Returns true when the image must NOT be drawn: a registered marker whose picture was
    /// not made in this frame (the hook declined, the frame cannot be read, it lies in a layer) would
    /// show its texture's old contents, possibly another surface's. Otherwise the caller draws the
    /// image as usual.
    #[cfg(feature = "unstable-wgpu-29")]
    fn backdrop_marker(&mut self, item_rc: &ItemRc, item: Pin<&dyn RenderImage>, size: LogicalSize) -> bool {
        if !crate::backdrop::armed() {
            return false;
        }
        let Some((mid_target, mid_submit)) = self.mid_frame else { return false };
        let image = item.source();
        let image_inner: &ImageInner = (&image).into();
        let ImageInner::WGPUTexture(i_slint_core::graphics::WGPUTexture::WGPU29Texture(marker)) =
            image_inner
        else {
            return false;
        };
        if !crate::backdrop::is_marker(marker) || self.global_alpha_transparent() {
            return false;
        }
        let started = crate::backdrop::marker_time();

        // The item's rectangle and the clip, in device pixels of the current render target.
        let transform = self.canvas.borrow().transform();
        let bounds = |r: PhysicalRect| -> [f32; 4] {
            let corners = [
                transform.transform_point(r.min_x(), r.min_y()),
                transform.transform_point(r.max_x(), r.min_y()),
                transform.transform_point(r.min_x(), r.max_y()),
                transform.transform_point(r.max_x(), r.max_y()),
            ];
            let x0 = corners.iter().fold(f32::MAX, |a, c| a.min(c.0));
            let y0 = corners.iter().fold(f32::MAX, |a, c| a.min(c.1));
            let x1 = corners.iter().fold(f32::MIN, |a, c| a.max(c.0));
            let y1 = corners.iter().fold(f32::MIN, |a, c| a.max(c.1));
            [x0, y0, x1 - x0, y1 - y0]
        };
        let rect = bounds(PhysicalRect::from(size * self.scale_factor));
        let clip = bounds(self.state.last().unwrap().scissor * self.scale_factor);
        // `map_to_window` takes a point in the PARENT's coordinates, so the item's own origin.
        let window_origin = item_rc.map_to_window(item_rc.geometry().origin) * self.scale_factor;
        let source_clip = item.source_clip().unwrap_or(IntRect::from_size(image.size().cast()));
        let source_clip =
            [source_clip.origin.x, source_clip.origin.y, source_clip.size.width, source_clip.size.height];
        let alpha = self.state.last().unwrap().global_alpha;
        let in_layer = self.current_render_target() != femtovg::RenderTarget::Screen;
        let mut stat = crate::backdrop::MarkerStat { source_clip, in_layer, ..Default::default() };

        let Some((device, queue, target)) = mid_target() else {
            stat.micros = crate::backdrop::micros_since(started);
            crate::backdrop::record(stat);
            return true;
        };
        let request = crate::backdrop::BackdropRequest {
            device: &device,
            queue: &queue,
            target: &target,
            marker,
            rect,
            clip,
            window_origin: [window_origin.x, window_origin.y],
            source_clip,
            in_layer,
            alpha,
        };
        // A marker in a layer is never flushed for (femtovg starts every flush on the screen, and
        // Slint caches the layer): the hook is told, and is expected to decline.
        if let Some(read) = crate::backdrop::reads(&request).filter(|_| !in_layer) {
            let flush = self
                .canvas
                .borrow()
                .pending_bounds()
                .is_some_and(|drawn| crate::backdrop::overlaps(drawn, read));
            let build = crate::backdrop::marker_time();
            let extra = crate::backdrop::encode(&request);
            stat.build_micros = crate::backdrop::micros_since(build);
            stat.flushed = flush;
            stat.encoded = extra.is_some();
            (stat.flush_micros, stat.submit_micros) = mid_submit(flush, extra);
        }
        stat.micros = crate::backdrop::micros_since(started);
        crate::backdrop::record(stat);
        !stat.encoded
    }

    // In some cases (e.g. when rendering text), the canvas needs to be aligned to the pixel grid.
    // Otherwise, even with nearest-neighbor scaling, the glyphs can have strange artifacts, as
    // the nearest-neighbor algorithm is unstable if the pixel coordinate is at exactly 0.5px,
    // which is very noticeable with text.
    //
    // Note that this will currently only align the canvas if it is not rotated and not scaled.
    fn align_canvas_during<Result>(
        canvas: &mut Canvas<R>,
        fun: impl FnOnce(&mut Canvas<R>) -> Result,
    ) -> Result {
        let original_transform = canvas.transform();
        let [a, b, c, d, x, y] = original_transform.0;

        let is_translate_only =
            a.approx_eq(&1.) && b.approx_eq(&0.) && c.approx_eq(&0.) && d.approx_eq(&1.);
        if !is_translate_only {
            return fun(canvas);
        }

        let floored_transform =
            Transform2D::new(a.round(), b.round(), c.round(), d.round(), x.round(), y.round());
        canvas.reset_transform();
        canvas.set_transform(&floored_transform);

        let result = fun(canvas);

        canvas.reset_transform();
        canvas.set_transform(&original_transform);
        result
    }

    fn render_and_blend_layer(&mut self, alpha_tint: f32, item_rc: &ItemRc) -> RenderingResult {
        if let Some((layer_origin, layer_image)) = self.layer_for_here(item_rc)
            && let Some(layer_size) = layer_image.texture.size()
        {
            // Falcon (A10, R5): the texture begins `phase` before the layer's origin, on a whole pixel.
            let layer_origin = layer_image.drawn_from(layer_origin);
            let mut layer_path = femtovg::Path::new();
            // On the paint for the layer, we don't need anti-aliasing on the fringes,
            // since we are just blitting a texture. This saves a triangle strip for the stroke.
            let layer_image_paint =
                layer_image.texture.as_paint_with_alpha(alpha_tint).with_anti_alias(false);

            self.canvas.borrow_mut().save_with(|canvas| {
                canvas.translate(layer_origin.x, layer_origin.y);
                layer_path.rect(0., 0., layer_size.width as _, layer_size.height as _);
                canvas.fill_path(&layer_path, &layer_image_paint);
            });
        }
        RenderingResult::ContinueRenderingWithoutChildren
    }

    fn colorize_image(
        &self,
        original_cache_entry: ItemGraphicsCacheEntry<R>,
        colorize_brush: Brush,
        scaling: ImageRendering,
        tiling: (ImageTiling, ImageTiling),
    ) -> ItemGraphicsCacheEntry<R> {
        if colorize_brush.is_transparent() {
            return original_cache_entry;
        };
        let original_image = original_cache_entry.as_texture();

        let image_size = match original_image.size() {
            Some(size) => size,
            None => return original_cache_entry,
        };

        let scaling_flags = super::images::base_image_flags(scaling, tiling);

        let image_id = original_image.id;
        let colorized_image = self
            .canvas
            .borrow_mut()
            .create_image_empty(
                image_size.width as usize,
                image_size.height as usize,
                femtovg::PixelFormat::Rgba8,
                femtovg::ImageFlags::PREMULTIPLIED | scaling_flags,
            )
            .expect("internal error allocating temporary texture for image colorization");

        let image_size: Size = image_size.cast();

        let mut image_rect = femtovg::Path::new();
        image_rect.rect(0., 0., image_size.width, image_size.height);

        // We fill the entire image, there is no need to apply anti-aliasing around the edges
        let brush_paint = match self.brush_to_paint(colorize_brush, &image_rect) {
            Some(paint) => paint.with_anti_alias(false),
            None => return original_cache_entry,
        };

        self.canvas.borrow_mut().save_with(|canvas| {
            canvas.reset();
            canvas.scale(1., -1.); // Image are rendered upside down
            canvas.translate(0., -image_size.height);
            canvas.set_render_target(femtovg::RenderTarget::Image(colorized_image));

            canvas.global_composite_operation(femtovg::CompositeOperation::Copy);
            canvas.fill_path(
                &image_rect,
                &femtovg::Paint::image(
                    image_id,
                    0.,
                    0.,
                    image_size.width,
                    image_size.height,
                    0.,
                    1.0,
                ),
            );

            canvas.global_composite_operation(femtovg::CompositeOperation::SourceIn);
            canvas.fill_path(&image_rect, &brush_paint);

            canvas.set_render_target(self.current_render_target());
        });

        ItemGraphicsCacheEntry::ColorizedImage {
            _original_image: original_image.clone(),
            colorized_image: Texture::adopt(&self.canvas, colorized_image),
        }
    }

    fn draw_image_impl(
        &mut self,
        item_rc: &ItemRc,
        item: Pin<&dyn RenderImage>,
        size: LogicalSize,
    ) {
        if size.width <= 0. || size.height <= 0. {
            return;
        }

        // Falcon patch: the backdrop hook (backdrop.rs).
        #[cfg(feature = "unstable-wgpu-29")]
        if self.backdrop_marker(item_rc, item, size) {
            return;
        }

        let cached_image = loop {
            let image_cache_entry = self.graphics_cache.get_or_update_cache_entry(item_rc, || {
                let image = item.source();
                let image_inner: &ImageInner = (&image).into();
                let tiling = item.tiling();

                let target_size_for_scalable_source = if image_inner.is_svg() {
                    let image_size = image.size().cast::<f32>();
                    if image_size.is_empty() {
                        return None;
                    }
                    let t = item.target_size() * self.scale_factor;
                    let fit = i_slint_core::graphics::fit(
                        item.image_fit(),
                        t,
                        IntRect::from_size(image_size.cast()),
                        self.scale_factor,
                        Default::default(), // We only care about the size, so alignments don't matter
                        tiling,
                    );
                    Some(euclid::size2(
                        (image_size.width * fit.source_to_target_x) as u32,
                        (image_size.height * fit.source_to_target_y) as u32,
                    ))
                } else {
                    None
                };

                let image_rendering = item.rendering();

                // Falcon patch (FALCON-CHANGES.md, 1 December 2026): a run-time picture (pixels in memory, to which
                // Slint gives no cache key) takes the window's ONE texture for that pixel buffer, shared by every
                // element that shows it and kept a while after the last let go (`picture_cache.rs`). Upstream made a
                // texture for each element (the `or_else` below). Any other image goes upstream's way.
                let shared = self.picture_cache.borrow_mut().texture(
                    image_inner,
                    &self.canvas,
                    image_rendering,
                    tiling,
                );
                shared.unwrap_or_else(|| TextureCacheKey::new(
                    image_inner,
                    target_size_for_scalable_source,
                    image_rendering,
                    tiling,
                )
                .and_then(|cache_key| {
                    self.texture_cache.borrow_mut().lookup_image_in_cache_or_create(
                        cache_key,
                        || {
                            Texture::new_from_image(
                                image_inner,
                                &self.canvas,
                                target_size_for_scalable_source,
                                image_rendering,
                                tiling,
                            )
                        },
                    )
                })
                .or_else(|| {
                    Texture::new_from_image(
                        image_inner,
                        &self.canvas,
                        target_size_for_scalable_source,
                        image_rendering,
                        tiling,
                    )
                }))
                .map(ItemGraphicsCacheEntry::Texture)
                .map(|cache_entry| {
                    self.colorize_image(cache_entry, item.colorize(), image_rendering, tiling)
                })
            });

            // Check if the image in the cache is loaded. If not, don't draw any image and we'll return
            // later when the callback from load_html_image has issued a repaint
            let cached_image = match image_cache_entry {
                Some(entry) if entry.as_texture().size().is_some() => entry,
                _ => {
                    return;
                }
            };

            // It's possible that our item cache contains an image but it's not colorized yet because it was only
            // placed there via the `image_size` function (which doesn't colorize). So we may have to invalidate our
            // item cache and try again.
            if !cached_image.is_colorized_image() && !item.colorize().is_transparent() {
                self.graphics_cache.release(item_rc);
                continue;
            }

            break cached_image.as_texture().clone();
        };

        let image = item.source();
        let image_id = cached_image.id;
        let orig_size = image.size().cast::<f32>();
        let buf_size = cached_image.size().unwrap_or_default().cast::<f32>();
        let source_clip_rect = item.source_clip().unwrap_or(IntRect::from_size(orig_size.cast()));

        let image_inner: &ImageInner = (&image).into();
        let fits = if let ImageInner::NineSlice(nine) = image_inner {
            i_slint_core::graphics::fit9slice(
                image.size(),
                nine.1,
                size * self.scale_factor,
                self.scale_factor,
                item.alignment(),
                item.tiling(),
            )
            .collect::<Vec<_>>()
        } else {
            vec![i_slint_core::graphics::fit(
                item.image_fit(),
                size * self.scale_factor,
                source_clip_rect,
                self.scale_factor,
                item.alignment(),
                item.tiling(),
            )]
        };

        let scale_w = buf_size.width / orig_size.width;
        let scale_h = buf_size.height / orig_size.height;

        for fit in fits {
            let (image_id, origin, texture_size) =
                if fit.tiled.is_some() && fit.clip_rect.size.cast() != orig_size {
                    let scaling_flags = match item.rendering() {
                        ImageRendering::Pixelated => femtovg::ImageFlags::NEAREST,
                        ImageRendering::Smooth | _ => femtovg::ImageFlags::empty(),
                    };
                    let texture_size = euclid::size2(
                        scale_w * fit.clip_rect.width() as f32,
                        scale_h * fit.clip_rect.height() as f32,
                    );

                    let clipped_image = self
                        .canvas
                        .borrow_mut()
                        .create_image_empty(
                            texture_size.width as usize,
                            texture_size.height as usize,
                            femtovg::PixelFormat::Rgba8,
                            femtovg::ImageFlags::PREMULTIPLIED
                                | femtovg::ImageFlags::REPEAT_X
                                | femtovg::ImageFlags::REPEAT_Y
                                | scaling_flags,
                        )
                        .expect("internal error allocating temporary texture for image tiling");

                    let mut image_rect = femtovg::Path::new();
                    image_rect.rect(0., 0., texture_size.width, texture_size.height);
                    self.canvas.borrow_mut().save_with(|canvas| {
                        canvas.reset();
                        canvas.scale(1., -1.); // Image are rendered upside down
                        canvas.translate(0., -scale_h * (fit.clip_rect.height() as f32));
                        canvas.set_render_target(femtovg::RenderTarget::Image(clipped_image));
                        canvas.global_composite_operation(femtovg::CompositeOperation::Copy);
                        canvas.fill_path(
                            &image_rect,
                            &femtovg::Paint::image(
                                image_id,
                                -scale_w * fit.clip_rect.origin.x as f32,
                                -scale_h * fit.clip_rect.origin.y as f32,
                                buf_size.cast().width,
                                buf_size.cast().height,
                                0.,
                                1.0,
                            ),
                        );
                        canvas.set_render_target(self.current_render_target());
                    });
                    self.textures_to_delete_after_flush
                        .borrow_mut()
                        .push(Texture::adopt(&self.canvas, clipped_image));
                    (clipped_image, Default::default(), texture_size)
                } else {
                    (image_id, fit.clip_rect.origin.cast::<f32>(), buf_size)
                };
            let tiled = fit.tiled.unwrap_or_default();
            let fill_paint = femtovg::Paint::image(
                image_id,
                -origin.x - tiled.x as f32,
                -origin.y - tiled.y as f32,
                texture_size.width,
                texture_size.height,
                0.0,
                1.0,
            )
            .with_anti_alias(fit.source_to_target_x != 1. || fit.source_to_target_y != 0.);

            let mut path = femtovg::Path::new();
            path.rect(
                0.,
                0.,
                scale_w * fit.size.width / fit.source_to_target_x,
                scale_h * fit.size.height / fit.source_to_target_y,
            );

            self.canvas.borrow_mut().save_with(|canvas| {
                canvas.translate(fit.offset.x, fit.offset.y);
                canvas.scale(fit.source_to_target_x / scale_w, fit.source_to_target_y / scale_h);
                canvas.fill_path(&path, &fill_paint);
            })
        }
    }

    fn brush_to_paint(&self, brush: Brush, path: &femtovg::Path) -> Option<femtovg::Paint> {
        if brush.is_transparent() {
            return None;
        }
        Some(match brush {
            Brush::SolidColor(color) => femtovg::Paint::color(to_femtovg_color(&color)),
            Brush::LinearGradient(gradient) => {
                let path_bounds = path_bounding_box(&self.canvas, path);

                let path_width = path_bounds.width();
                let path_height = path_bounds.height();

                let (start, end) = i_slint_core::graphics::line_for_angle(
                    gradient.angle(),
                    [path_width, path_height].into(),
                );

                let mut stops: Vec<_> = gradient
                    .stops()
                    .map(|stop| (stop.position, to_femtovg_color(&stop.color)))
                    .collect();

                // Add an extra stop at 1.0 with the same color as the last stop
                if let Some(last_stop) = stops.last().cloned()
                    && last_stop.0 != 1.0
                {
                    stops.push((1.0, last_stop.1));
                }

                femtovg::Paint::linear_gradient_stops(start.x, start.y, end.x, end.y, stops)
            }
            Brush::RadialGradient(gradient) => {
                let path_bounds = path_bounding_box(&self.canvas, path);

                let path_width = path_bounds.width();
                let path_height = path_bounds.height();

                let (cx, cy) = gradient.center_or_default_scaled(
                    path_width,
                    path_height,
                    self.scale_factor.get(),
                );
                let radius = gradient.radius_or_default_scaled(
                    path_width,
                    path_height,
                    self.scale_factor.get(),
                );

                let mut stops: Vec<_> = gradient
                    .stops()
                    .map(|stop| (stop.position, to_femtovg_color(&stop.color)))
                    .collect();

                // Add an extra stop at 1.0 with the same color as the last stop
                if let Some(last_stop) = stops.last().cloned()
                    && last_stop.0 != 1.0
                {
                    stops.push((1.0, last_stop.1));
                }

                femtovg::Paint::radial_gradient_stops(cx, cy, 0., radius, stops)
            }
            Brush::ConicGradient(gradient) => {
                let path_bounds = path_bounding_box(&self.canvas, path);

                let path_width = path_bounds.width();
                let path_height = path_bounds.height();

                let (cx, cy) = gradient.center_or_default_scaled(
                    path_width,
                    path_height,
                    self.scale_factor.get(),
                );

                let stops: Vec<_> = gradient
                    .stops()
                    .map(|stop| (stop.position, to_femtovg_color(&stop.color)))
                    .collect();

                femtovg::Paint::conic_gradient_stops(cx, cy, stops)
            }
            _ => return None,
        })
    }

    fn current_render_target(&self) -> femtovg::RenderTarget {
        self.state.last().unwrap().current_render_target
    }
}

pub fn to_femtovg_color(col: &Color) -> femtovg::Color {
    femtovg::Color::rgba(col.red(), col.green(), col.blue(), col.alpha())
}

//! THE DRAWING LIBRARY'S PIPELINES THE INTERFACE REACHES (LAG4, 1 December 2026): the list `first_use` prepares once
//! the first photo is on screen (`first_use::after_picture`), so that the first picture of a menu, a panel, a dialog or the Library does not
//! compile one. It is the list MEASURED by the first-use lane (`platform-tests/stage_look_firstuse.rs`, both looks, 4K
//! at 150 %), not every key the library could make: the lane walks every menu, big panel, dialog, hover, the Library
//! and a front page, and fails when a surface compiles a pipeline after this list was prepared. A NEW KIND OF DRAW IN
//! THE INTERFACE (another blend, a first even-odd fill, a layer drawn another way) makes that lane red: add its key here.
//! WHICH SURFACE FIRST MEETS A STROKE OR A CONCAVE SHAPE VARIES FROM RUN TO RUN (it depends on the moment a picture of
//! a motion is drawn at: in 13 walks the folder menu or Settings met the stroke, a front page closing or the Folders
//! panel the concave fill, and twice the Library met one drawn straight onto the window's picture), so both kinds are
//! listed for both targets.
//! ONE KEY IS FROM THE SOURCE, NOT A WALK (2 December 2026, after the rebase onto the kept shadow shapes): a kept
//! shadow's shape is copied into its coloured texture with the `Copy` blend (`i-slint-renderer-femtovg`
//! `itemrenderer.rs`, the colour laid "source in" after it), a rectangle filled without its anti-aliased rim; the lane
//! has not walked that build.
//!
//! No part of the app besides `first_use` reads this; the lane includes the file by path.
use i_slint_renderer_femtovg::femtovg::renderer::{WarmDraw as D, WarmKey, WarmTarget as T};
use i_slint_renderer_femtovg::femtovg::CompositeOperation as Op;

const fn key(draw: D, target: T, blend: Op) -> WarmKey {
    WarmKey { draw, target, blend }
}

/// The window's first picture compiles about half of these itself (it needs them); the rest are what a first menu,
/// Settings, the export sheet, a front page and a clipped layer need.
pub(crate) const PIPELINES: [WarmKey; 22] = [
    // Onto the window's own picture: layers and images composed, text, strokes, the clear.
    key(D::List, T::Screen, Op::SourceOver),
    key(D::Strip, T::Screen, Op::SourceOver),
    key(D::Clear, T::Screen, Op::SourceOver),
    // Into a layer or a shadow's texture.
    key(D::List, T::Image, Op::SourceOver),
    key(D::Strip, T::Image, Op::SourceOver),
    key(D::Clear, T::Image, Op::SourceOver),
    // A layer clipped to a rounded shape (the clip's mask is drawn "source in").
    key(D::List, T::Image, Op::SourceIn),
    key(D::Strip, T::Image, Op::SourceIn),
    // A kept shadow's shape copied into its coloured texture (the colour then goes "source in", above).
    key(D::List, T::Image, Op::Copy),
    // A blur's first pass (a shadow).
    key(D::List, T::BlurPass, Op::SourceOver),
    // A stroke through the stencil (a path that crosses itself: Settings' and the export sheet's icons).
    key(D::StrokeBase, T::Image, Op::SourceOver),
    key(D::StrokeRim, T::Image, Op::SourceOver),
    key(D::StrokeReset, T::Image, Op::SourceOver),
    // A concave shape's fill (an icon's path, a card's cut corner).
    key(D::FillStencil, T::Image, Op::SourceOver),
    key(D::FillRim { even_odd: false }, T::Image, Op::SourceOver),
    key(D::FillCover { even_odd: false }, T::Image, Op::SourceOver),
    // The same two kinds drawn straight onto the window's picture (seen in the Library, in some runs only).
    key(D::StrokeBase, T::Screen, Op::SourceOver),
    key(D::StrokeRim, T::Screen, Op::SourceOver),
    key(D::StrokeReset, T::Screen, Op::SourceOver),
    key(D::FillStencil, T::Screen, Op::SourceOver),
    key(D::FillRim { even_odd: false }, T::Screen, Op::SourceOver),
    key(D::FillCover { even_odd: false }, T::Screen, Op::SourceOver),
];

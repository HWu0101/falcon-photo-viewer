//! THE GLASS OF THE TITLE BAR'S SMALL PIECES in "Glass pills" (Settings, DEVELOPER, "Title bar"; the owner, 24 November
//! 2026: 'For "The glass of the small pieces in Glass pills", I previously chosen C but now I want to swap to D(flat and
//! quiet: no bend, a quarter of the lit edge, no shadow)'). Every piece of the bar's grouped surface (`ShapeRow`, planned
//! with the corner pills' glass, `Material::Pills`) takes four values of its own, the numbers the picked card "d" was
//! drawn with: no bend (each piece's rim 0.01 px deep with no refraction; a rim of depth 0 would mean the params' own
//! 11 px), the frost's and the tint's easing band 4 px from the edge (the corner pills' is 2 x 11 = 22 px), the lit edge a
//! quarter of "Full" (`glass::LIGHTS`: "Full" 1.0, the corner pills' "Half" 0.5; it also sets the 1 px inner line's
//! strength), and no shadow. The look under the pointer, the frost, the darkening and the text windows stay the corner
//! pills'. Applied by `ShapeRow::apply_title_bar`; compiled into the picture lane too (`platform-tests/stage_look.rs`), so
//! the pictures draw these same numbers.

use falcon_gpu::glass::{GlassParams, ShapeRim, MAX_SHAPES};

/// No bend: a rim too thin to bend anything, with no refraction.
pub(crate) const RIM: ShapeRim = ShapeRim { depth: 0.01, refraction: 0.0 };
/// The frost's and the tint's easing band from the edge, logical px.
pub(crate) const BAND: f32 = 4.0;
/// The lit edge (and the 1 px inner line), as a share of "Full".
pub(crate) const LIGHT: f32 = 0.25;

/// The bar's glass on its planned tile: `params` as the corner pills' material left them, `pieces` the tile's shapes.
pub(crate) fn quiet(params: &mut GlassParams, pieces: usize) {
    params.curve.width = BAND / params.depth;
    params.light = LIGHT;
    params.shadow = false;
    for rim in &mut params.rims[..pieces.min(MAX_SHAPES)] {
        *rim = RIM;
    }
}

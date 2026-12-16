use super::{DSurface, Materials, Surface, Tile};
use crate::ui;
use falcon_gpu::glass::{GlassShape, MeasureWindow, ShapeTint, MAX_SHAPES};

/// One paint layer's live pieces and the body rectangle enclosing them, in window logical pixels.
/// The enclosing rectangle reserves one ordinary tile and is never drawn as a body itself.
pub(crate) struct ShapeRow {
    pieces: Vec<ui::GlassPiece>,
    bounds: [f32; 4],
}

impl ShapeRow {
    pub(crate) fn from_pieces(pieces: impl IntoIterator<Item = ui::GlassPiece>) -> Option<Self> {
        let mut live = Vec::new();
        let mut left = f32::INFINITY;
        let mut top = f32::INFINITY;
        let mut right = f32::NEG_INFINITY;
        let mut bottom = f32::NEG_INFINITY;
        for piece in pieces {
            let r = &piece.rect;
            if r.w <= 0.0 || r.h <= 0.0 || piece.fade <= 0.0 {
                continue;
            }
            // An unsupported row must fall back as a whole. Never show the first `MAX_SHAPES` in glass
            // while the layout thinks its entire row was drawn.
            if live.len() == MAX_SHAPES {
                return None;
            }
            left = left.min(r.x);
            top = top.min(r.y);
            right = right.max(r.x + r.w);
            bottom = bottom.max(r.y + r.h);
            live.push(piece);
        }
        if live.is_empty() {
            return None;
        }
        Some(Self { pieces: live, bounds: [left, top, right - left, bottom - top] })
    }

    /// Whether the title bar's grouped row joins a frame that has `others` surfaces already: the row is one more surface
    /// of the same draw, so it joins while that draw has room for it (`MAX_SHAPES` surfaces in all, 32).
    pub(crate) fn fits_beside(others: usize) -> bool {
        others < MAX_SHAPES
    }

    pub(crate) fn surface(&self) -> DSurface {
        DSurface { surf: Surface::ShapeRow, rect: self.bounds, radius: 0.0, hover: 0.0, backing: None, hole: None, light: None }
    }

    /// The title bar's row (the app's one row): `apply`, then the glass of the bar's small pieces (`bar_glass`).
    pub(crate) fn apply_title_bar(&self, tile: &mut Tile, scale: f32, materials: &Materials) {
        self.apply(tile, scale, materials);
        super::bar_glass::quiet(&mut tile.params, self.pieces.len());
    }

    pub(crate) fn apply(&self, tile: &mut Tile, scale: f32, materials: &Materials) {
        debug_assert_eq!(tile.surf, Surface::ShapeRow);
        tile.pieces = self.pieces.iter().enumerate().map(|(i, piece)| {
            tile.params.hover[i] = piece.hover.clamp(0.0, 1.0);
            tile.params.fade[i] = piece.fade.clamp(0.0, 1.0);
            tile.params.rims[i] = materials.pill_rim;
            if piece.measure_width > 0.0 && piece.measure_height > 0.0 {
                tile.params.windows[i] = Some(MeasureWindow {
                    width: piece.measure_width,
                    height: piece.measure_height,
                    center_y: piece.measure_center_y,
                });
            }
            let tint = piece.tint;
            if tint.alpha() != 0 {
                tile.params.tints[i] = Some(ShapeTint {
                    rgb: [tint.red(), tint.green(), tint.blue()].map(|v| f32::from(v) / 255.0),
                    amount: f32::from(tint.alpha()) / 255.0,
                });
            }
            let r = &piece.rect;
            GlassShape { x: r.x * scale, y: r.y * scale, w: r.w * scale, h: r.h * scale, radius: piece.radius * scale }
        }).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_row_limit_counts_only_drawn_pieces_and_declines_an_overfull_row() {
        let piece = ui::GlassPiece {
            rect: ui::GlassRect { x: 2.0, y: 4.0, w: 26.0, h: 20.0 },
            fade: 1.0,
            ..Default::default()
        };
        let live = vec![piece.clone(); MAX_SHAPES];
        let hidden = ui::GlassPiece { fade: 0.0, ..piece.clone() };
        let row = ShapeRow::from_pieces(live.iter().cloned().chain([hidden.clone()])).unwrap();
        assert_eq!(row.surface().rect, [2.0, 4.0, 26.0, 20.0]);
        assert_eq!(row.pieces.len(), MAX_SHAPES);
        assert!(ShapeRow::from_pieces(live.into_iter().chain([piece])).is_none());
        assert!(ShapeRow::from_pieces([hidden]).is_none());
    }

    /// The title bar's grouped glass stays in beside up to 31 other surfaces (32 in the draw; the owner, 3 December
    /// 2026: "increase it to a impossible number like 32"), and is left out only when the draw is full.
    /// FALSIFIER: the rule's old count (`others < 16`) leaves it out beside 16.
    #[test]
    fn the_title_bar_row_joins_beside_up_to_31_other_surfaces() {
        for others in [0, 15, 16, 17, 31] {
            assert!(ShapeRow::fits_beside(others), "beside {others} other surfaces the row is drawn");
        }
        assert!(!ShapeRow::fits_beside(32), "a full draw leaves the row to its flat fallback");
    }
}

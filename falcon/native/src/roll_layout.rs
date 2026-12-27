//! The roll's only cell arithmetic. All positions are f64; rendering converts only viewport-relative
//! rectangles to f32. The layout fits whole device-pixel cells between the two side edges: on the left the tiles' own
//! gap, on the right the Library's scroll bar and its inset.
use std::{ops::Range, sync::Arc};

pub(crate) const GAP: f64 = 4.0;
/// The Library's scroll bar (`rollbar`, ui/roll.slint, which these mirror): its width, which it never exceeds (its
/// track and thumb, the soft look's rim included, stay inside it), and its inset from the roll's right edge: 4 px, its
/// centre line 8 px in, half in the window's 8 px resize zone (the zone has a hole where the bar is,
/// `roll_bar_hole.rs`); 0 px, on the window's edge, with Settings, DEVELOPER, "Library scroll bar at the window's edge".
/// The right edge keeps the bar's inset and width clear of tiles and no more (no gap between the bar and the tiles, as
/// before); the left edge keeps only the tiles' gap. The owner, 27 November 2026: "also this black boarder on library
/// view is too big, reduce it to minimal, and only keep slightly wider boarder on the right edge so that it can fit the
/// scroll bar in, and the small (about the spacing between photo tiles) spacing on the left edge"; and "no you do not
/// need to keep that much spacing for the resizing edge - if your theory is true why windows explorer does not keep a
/// huge spacing? at least the center of the scroll bar can sit on the edge of the 8px"; and for the edge: "is sitting
/// right on the edge possible? if possible implement that as an option toggleable in dev settings".
pub(crate) const BAR_W: f64 = 8.0;
pub(crate) const BAR_INSET: f64 = 4.0;
pub(crate) const BAR_INSET_EDGE: f64 = 0.0;
/// A heading's line over its slice (ui/roll_heading.slint, `RollHeading`): its name's 16 px box at the top and the
/// space under it, `UNDER_TEXT`. The owner's pick of 28 November 2026 ("C", after "the titles in the library view is
/// now too tight on the left and maybe also in the bottom, so redo the spacing to adapt to the smaller right-left
/// spacing of library view" and "the problem is that the spacing above it is much bigger than left and bottom"): 12 px
/// under the text, 20 px above it (`BETWEEN_SLICES - HEADING`), the text 16 px from the window's left edge (Slint).
const HEADING: f64 = 28.0;
const BETWEEN_SLICES: f64 = 48.0;
/// The space under a heading's text: the heading's 28 px less its name's 16 px box.
const UNDER_TEXT: f64 = HEADING - 16.0;
/// The space above and under a folder's heading in an expanded group: 8 px each (the owner, 27 November 2026: "closer
/// together (... same spacing above and beneath the text, and that spacing is smaller than standard titles)").
const PART_SPACE: f64 = 8.0;
/// A folder's heading in an expanded group draws its text (the detail's 15 px box, ui/roll_heading.slint) so that
/// `PART_SPACE` is left under it in its line: 5 px down from the line's top.
const PART_DROP: f64 = HEADING - PART_SPACE - 15.0;
/// The year's heading over the month cards (Months): its name's 16 px box and 16 px under it to the cards, 32 px (the
/// owner, 28 November 2026, of the space between the year and the month cards: "16px").
const MONTHS_HEADING: f64 = 32.0;
/// Over a roll with no headings (Years, a roll not cut into groups): the space above its first row, so that row keeps
/// its 18 px under the title bar's lower edge when the roll keeps 6 px above its first heading (`roll_view::TOP_PAD`;
/// the owner's pick "C" moved only the first HEADING, 28 November 2026).
const BARE_TOP: f64 = 12.0;
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CellSize {
    pub(crate) width: f64,
    pub(crate) height: f64,
}
impl CellSize {
    /// Interpolate whole-pixel heights between presets. Larger targets keep Large's ratio so
    /// the fitted cell rounds its device-pixel height only once.
    pub(crate) fn from_width(width: f64) -> Self {
        let width = width.clamp(Self::SMALL.width, Self::MAX_WIDTH);
        let height = if width > Self::LARGE.width {
            width * Self::LARGE.height / Self::LARGE.width
        } else {
            let (a, b) = if width <= Self::MEDIUM.width {
                (Self::SMALL, Self::MEDIUM)
            } else {
                (Self::MEDIUM, Self::LARGE)
            };
            (a.height + (width - a.width) * (b.height - a.height) / (b.width - a.width)).round()
        };
        Self { width, height }
    }
    pub(crate) const SMALL: Self = Self {
        width: 94.0,
        height: 62.0,
    };
    pub(crate) const MEDIUM: Self = Self {
        width: 190.0,
        height: 126.0,
    };
    pub(crate) const LARGE: Self = Self {
        width: 357.0,
        height: 239.0,
    };
    /// The largest remembered target in logical pixels. Wider windows can spread this range.
    pub(crate) const MAX_WIDTH: f64 = 4096.0;
}
/// The window publishes logical lengths. Choose columns and snap the shared cell in device pixels. `bar_inset`: the
/// scroll bar's inset from the right edge (`BAR_INSET`, or `BAR_INSET_EDGE` with Settings, DEVELOPER, "Library scroll
/// bar at the window's edge" on); a change of it reflows the roll as a resize does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Viewport {
    pub width: f64,
    pub scale: f64,
    pub bar_inset: f64,
}
impl Viewport {
    /// A roll `width` logical px wide at `scale`, its scroll bar at its usual inset.
    pub(crate) const fn at(width: f64, scale: f64) -> Self { Self { width, scale, bar_inset: BAR_INSET } }
}
impl From<f64> for Viewport {
    fn from(width: f64) -> Self { Self::at(width, 1.0) }
}

struct Columns {
    count: usize,
    base_thumbnail: bool,
    left: f64,
    gap: f64,
    size: CellSize,
}
/// Device pixels shared by the layout, hit testing and the wheel. `span` includes one gap
/// so the cell pitch is simply span / count, including for a single column. The tiles start one gap in from the left
/// edge (`gap`) and end at least `right` in from the right edge: the scroll bar's inset and width, rounded up to whole
/// device pixels so no tile ever lies under it.
#[derive(Clone, Copy)]
struct ColumnGrid {
    span: f64,
    gap: f64,
}
impl ColumnGrid {
    fn new(view: Viewport, logical_gap: f64) -> Self {
        let window = (view.width * view.scale).round().max(1.);
        let gap = (logical_gap * view.scale).round();
        let right = ((view.bar_inset + BAR_W) * view.scale).ceil();
        let span = (window - gap - right).max(1.) + gap;
        Self { span, gap }
    }
    fn width(self, count: usize) -> f64 {
        (self.span / count as f64).floor() - self.gap
    }
    fn nearest(self, desired: f64) -> usize {
        let n = (self.span / (desired + self.gap).max(1.)).floor().max(1.) as usize;
        if (self.width(n + 1) - desired).abs() < (self.width(n) - desired).abs() { n + 1 } else { n }
    }
}

/// The owner: "on an ultrawide the 2nd method steps in and make the tiles bigger
/// to make sure there aren't too many columns."
const MOST_COLUMNS: [usize; 3] = [26, 16, 10];
const TARGETS: [f64; 3] = [CellSize::SMALL.width, CellSize::MEDIUM.width, CellSize::LARGE.width];

pub(crate) struct PhotoColumns {
    grid: ColumnGrid,
    counts: [usize; 3],
    /// Each nominal target's corresponding device width. Only an adjusted preset moves.
    anchors: [f64; 3],
    /// Device pixels per logical target pixel beyond Large.
    zoom_scale: f64,
}
impl PhotoColumns {
    fn new(grid: ColumnGrid, scale: f64) -> Self {
        let nominal = TARGETS.map(|w| w * scale);
        let nearest = nominal.map(|w| grid.nearest(w));
        // floor(span/n) - gap <= limit exactly when n > span/(floor(limit) + gap + 1).
        let limit = crate::roll_thumbs::shared_thumb_limit(scale).floor();
        let covered = (grid.span / (limit + grid.gap + 1.)).floor() as usize + 1;
        let medium = nearest[1].min(MOST_COLUMNS[1]).max(covered).max(2);
        let counts = [
            nearest[0].min(MOST_COLUMNS[0]).max(medium + 1),
            medium,
            nearest[2].min(MOST_COLUMNS[2]).min(medium - 1),
        ];
        let anchors = std::array::from_fn(|i| if nearest[i] == counts[i] { nominal[i] } else { grid.width(counts[i]) });
        // Beyond Large, keep a logical width offset from its anchor. Spread that range on
        // unusually wide windows so that even there the two-column width is reachable.
        let zoom_scale = scale.max((grid.width(2) - anchors[2]) / (CellSize::MAX_WIDTH - TARGETS[2]));
        Self { grid, counts, anchors, zoom_scale }
    }
    fn map(value: f64, from: [f64; 3], to: [f64; 3]) -> f64 {
        let i = usize::from(value > from[1]);
        let t = ((value - from[i]) / (from[i + 1] - from[i])).clamp(0., 1.);
        to[i] + t * (to[i + 1] - to[i])
    }
    fn target_at(&self, width: f64) -> f64 {
        if width > self.anchors[2] {
            (TARGETS[2] + (width - self.anchors[2]) / self.zoom_scale).min(CellSize::MAX_WIDTH)
        } else {
            Self::map(width, self.anchors, TARGETS)
        }
    }
    pub(crate) fn count(&self, target: f64) -> usize {
        if let Some(i) = TARGETS.iter().position(|&w| w == target) { return self.counts[i]; }
        if target > TARGETS[2] {
            let width = self.anchors[2] + (target - TARGETS[2]) * self.zoom_scale;
            self.grid.nearest(width).clamp(self.counts[2].min(2), self.counts[2])
        } else {
            self.grid.nearest(Self::map(target, TARGETS, self.anchors)).clamp(self.counts[2], self.counts[0])
        }
    }
    pub(crate) fn switch_value(&self, target: f64) -> f64 {
        if target > TARGETS[2] { return target; }
        let count = self.count(target);
        self.counts.iter().position(|&n| n == count).map_or(target, |i| TARGETS[i])
    }
    pub(crate) fn step(&self, target: f64, notches: i32) -> Option<f64> {
        let current = self.count(target);
        let fewest = self.counts[2].min(2);
        let next = current.saturating_add_signed(-(notches as i64) as isize).clamp(fewest, self.counts[0]);
        if next == current { return None; }
        // The two boundaries are midpoints between the neighbouring *fitted widths*.
        // Convert both to remembered target space, since a capped preset stretches its band.
        let tile = self.grid.width(next);
        let lower = if next == self.counts[0] { TARGETS[0] } else {
            self.target_at((tile + self.grid.width(next + 1)) / 2.)
        };
        // End the Large band's target at its preset so the switch lights when we step to it.
        // At the two-column end, use the fitted width as the band's open end.
        let upper = if next == self.counts[2] { TARGETS[2] } else {
            let edge = if next == fewest { tile } else { (tile + self.grid.width(next - 1)) / 2. };
            self.target_at(edge)
        };
        let target = if next < self.counts[2] { lower.max(TARGETS[2]) } else { lower };
        Some((target + upper) / 2.)
    }
}
impl Viewport {
    pub(crate) fn photo_columns(self) -> PhotoColumns {
        PhotoColumns::new(ColumnGrid::new(self, GAP), self.scale)
    }
    fn columns(self, target: CellSize, rows: Rows) -> Columns {
        let scale = self.scale;
        assert!(self.width.is_finite() && self.width > 0.0 && scale.is_finite() && scale > 0.0);
        let grid = ColumnGrid::new(self, rows.gap());
        let (count, base_thumbnail) = match rows {
            Rows::Photos { .. } => {
                let photos = PhotoColumns::new(grid, scale);
                let count = photos.count(target.width);
                (count, count >= photos.counts[1])
            }
            Rows::Months | Rows::Years => (grid.nearest(target.width * scale), false),
        };
        let width = grid.width(count).max(1.);
        let height = (width * target.height / target.width).round().max(1.);
        // The left edge is exactly one gap; the few device pixels a row of whole-pixel tiles leaves over go to the right.
        Columns { count, base_thumbnail, left: grid.gap / scale, gap: grid.gap / scale,
            size: CellSize { width: width / scale, height: height / scale } }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rect {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) w: f64,
    pub(crate) h: f64,
}
#[derive(Clone, Copy, Debug)]
pub(crate) enum Arrow {
    Left,
    Right,
    Up,
    Down,
}
#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub(crate) ranks: Range<usize>,
    pub(crate) rect: Rect,
}
pub(crate) trait RollLayout: Send + Sync {
    fn tile_rect(&self, rank: usize) -> Option<Rect>;
    fn tile_at(&self, x: f64, y: f64) -> Option<usize>;
    fn rows_in(&self, y: Range<f64>) -> Vec<Row>;
    fn headings_in(&self, y: Range<f64>) -> Vec<usize>;
    fn heading_rect(&self, slice: usize) -> Option<Rect>;
    fn height(&self) -> f64;
    fn step(&self, rank: usize, arrow: Arrow) -> Option<usize>;
}

#[derive(Clone, Debug)]
pub(crate) enum CutLayout {
    Cells(FixedCells),
    Months(MonthCards),
    Years(YearCards),
}
#[cfg(test)]
impl CutLayout {
    pub(crate) fn measure_heap(&self) -> usize { (match self { Self::Cells(c) => c.bands.capacity(), Self::Months(c) => c.0.bands.capacity(), Self::Years(c) => c.0.bands.capacity() }) * std::mem::size_of::<Band>() }
}
impl CutLayout {
    /// Reflow the displayed groups immediately without copying their records or order.
    pub(crate) fn resized(&self, viewport: Viewport, target: CellSize) -> Option<Self> {
        match self {
            Self::Cells(c) => c.resized(viewport, target).map(Self::Cells),
            Self::Months(c) => c.0.resized(viewport, MonthCards::SIZE).map(|c| Self::Months(MonthCards(c))),
            Self::Years(c) => c.0.resized(viewport, YearCards::SIZE).map(|c| Self::Years(YearCards(c))),
        }
    }
    fn cells(&self) -> &FixedCells {
        match self { Self::Cells(c) => c, Self::Months(c) => &c.0, Self::Years(c) => &c.0 }
    }
    pub(crate) fn sizing(&self) -> (Viewport, CellSize) {
        let c = self.cells();
        (c.viewport, c.target)
    }
    /// Sample the physical span from first to last row. A heading or a card's
    /// caption takes real space, but never gets a preview of its own. The two
    /// binary searches use the same band index as drawing and skip empty bands.
    pub(crate) fn jump_rows(&self, tier: usize) -> Vec<(usize, Row)> {
        let c = self.cells();
        let count = c.bands.last().map_or(0, |b| b.preceding_rows + b.rows);
        if count == 0 || tier < 2 { return vec![]; }
        let row = |i: usize| {
            let band = c.bands.partition_point(|b| b.preceding_rows + b.rows <= i);
            let b = &c.bands[band];
            (band, c.row(b, i - b.preceding_rows))
        };
        let n = count.min(tier.min(64));
        let first = row(0).1.rect.y;
        let span = row(count - 1).1.rect.y - first;
        let mut next = 0;
        (0..n).map(|i| {
            let y = first + span * i as f64 / (n - 1).max(1) as f64;
            let b = &c.bands[c.bands.partition_point(|b| c.tiles_y(b) <= y).saturating_sub(1)];
            let within = ((y - c.tiles_y(b)) / c.row_pitch).round() as usize;
            // Reserve one row for every remaining stop. Short rolls show
            // every row, including when a gap is wider than a photo.
            let index = (b.preceding_rows + within.min(b.rows)).clamp(next, count - (n - i));
            next = index + 1;
            row(index)
        }).collect()
    }
    pub(crate) fn base_thumbnail_size(&self) -> bool {
        matches!(self, Self::Cells(c) if c.base_thumbnail)
    }
    fn layout(&self) -> &dyn RollLayout {
        match self { Self::Cells(c) => c, Self::Months(c) => c, Self::Years(c) => c }
    }
}
impl RollLayout for CutLayout {
    fn tile_rect(&self, rank: usize) -> Option<Rect> { self.layout().tile_rect(rank) }
    fn tile_at(&self, x: f64, y: f64) -> Option<usize> { self.layout().tile_at(x, y) }
    fn rows_in(&self, y: Range<f64>) -> Vec<Row> { self.layout().rows_in(y) }
    fn headings_in(&self, y: Range<f64>) -> Vec<usize> { self.layout().headings_in(y) }
    fn heading_rect(&self, group: usize) -> Option<Rect> { self.layout().heading_rect(group) }
    fn height(&self) -> f64 { self.layout().height() }
    fn step(&self, rank: usize, arrow: Arrow) -> Option<usize> { self.layout().step(rank, arrow) }
}
#[derive(Clone, Debug)]
struct Band {
    ranks: Range<usize>,
    rows: usize,
    preceding_rows: usize,
    preceding_nonempty: usize,
    index: usize,
    /// The space above this band's heading and above every heading before it, summed (above the first only
    /// `BARE_TOP` over a roll with no headings).
    lead: f64,
}
#[derive(Clone, Copy, Debug)]
enum Rows {
    Photos { headings: bool },
    Months,
    Years,
}
impl Rows {
    fn gap(self) -> f64 { match self { Self::Photos {..} => GAP, _ => 8.0 } }
    fn heading(self) -> f64 {
        match self { Self::Photos {headings: true} => HEADING, Self::Months => MONTHS_HEADING, _ => 0.0 }
    }
    /// The space above the first band: none over a heading, `BARE_TOP` where there is none.
    fn top(self) -> f64 { if self.heading() == 0.0 { BARE_TOP } else { 0.0 } }
    fn after_band(self) -> f64 {
        match self { Self::Photos {..} => BETWEEN_SLICES - HEADING, _ => 38.0 }
    }
    fn after_row(self, gap: f64) -> f64 {
        match self { Self::Photos {..} => gap, Self::Months => 64.0, Self::Years => 38.0 }
    }
    fn after_last(self) -> f64 {
        match self { Self::Photos {..} => 0.0, Self::Months => 30.0, Self::Years => 31.0 }
    }
}
#[derive(Clone, Debug)]
pub(crate) struct FixedCells {
    size: CellSize,
    columns: usize,
    base_thumbnail: bool,
    left: f64,
    viewport: Viewport,
    target: CellSize,
    bands: Arc<Vec<Band>>,
    total: usize,
    rows: Rows,
    across_gap: f64,
    row_pitch: f64,
}
impl FixedCells {
    pub(crate) fn new(width: impl Into<Viewport>, size: CellSize, slices: &[Range<usize>]) -> Self {
        Self::grouped(width.into(), size, slices, Rows::Photos { headings: true })
    }
    /// As [`new`](Self::new), with the slices that are a FOLDER OF AN EXPANDED GROUP named (`part[i]`: slice `i` is
    /// one). Such a heading stands closer: the space above its text is the space under it, `PART_SPACE` (8 px),
    /// counted from the tiles above it, or from the text of its group's own heading when that stands just above (whose
    /// line keeps `UNDER_TEXT`, 12 px, under its text). Every other heading keeps the standard space above it
    /// (`BETWEEN_SLICES - HEADING`: 20 px).
    pub(crate) fn with_parts(width: impl Into<Viewport>, size: CellSize, slices: &[Range<usize>], part: &[bool]) -> Self {
        let rows = Rows::Photos { headings: true };
        let mut lead = 0.0;
        let leads = slices.iter().enumerate().map(|(i, ranks)| {
            if i > 0 {
                lead += if !part.get(i).copied().unwrap_or(false) { rows.after_band() }
                    // The band above ends under its tiles, or, with no tiles (the group's own heading), `UNDER_TEXT` under its text.
                    else if slices[i - 1].is_empty() { PART_SPACE - UNDER_TEXT - PART_DROP }
                    else { PART_SPACE - PART_DROP };
            }
            (ranks.clone(), lead)
        }).collect::<Vec<_>>();
        Self::laid(width.into(), size, leads.into_iter(), rows)
    }
    pub(crate) fn ungrouped(width: impl Into<Viewport>, size: CellSize, count: usize) -> Self {
        Self::grouped(width.into(), size, std::slice::from_ref(&(0..count)), Rows::Photos { headings: false })
    }
    /// Every heading after the first with the standard space above it.
    fn grouped(viewport: Viewport, target: CellSize, slices: &[Range<usize>], rows: Rows) -> Self {
        Self::laid(viewport, target, slices.iter().enumerate().map(|(i, ranks)| (ranks.clone(), i as f64 * rows.after_band())), rows)
    }
    /// `groups`: each slice's ranks and its band's `lead`.
    fn laid(viewport: Viewport, target: CellSize, groups: impl ExactSizeIterator<Item=(Range<usize>, f64)>, rows: Rows) -> Self {
        let Columns { count: columns, left, size, gap, base_thumbnail } = viewport.columns(target, rows);
        let bands = Self::index(groups.map(|(ranks, lead)| (ranks, lead + rows.top())), columns);
        let total = bands.last().map_or(0, |b| b.ranks.end);
        Self { size, columns, left, viewport, target, bands, total, rows, base_thumbnail, across_gap: gap, row_pitch: size.height + rows.after_row(gap) }
    }
    /// Group membership and row counts are independent of each row's physical pixel height.
    fn index(groups: impl ExactSizeIterator<Item=(Range<usize>, f64)>, columns: usize) -> Arc<Vec<Band>> {
        let mut bands = Vec::with_capacity(groups.len());
        let (mut total, mut preceding_rows, mut preceding_nonempty) = (0, 0, 0);
        for (index, (ranks, lead)) in groups.enumerate() {
            assert_eq!(ranks.start, total, "contiguous ranks");
            let rows = ranks.len().div_ceil(columns);
            total = ranks.end;
            bands.push(Band {ranks, rows, preceding_rows, preceding_nonempty, index, lead});
            preceding_rows += rows;
            preceding_nonempty += usize::from(rows != 0);
        }
        Arc::new(bands)
    }
    fn resized(&self, viewport: Viewport, target: CellSize) -> Option<Self> {
        if viewport == self.viewport && target == self.target { return None; }
        let Columns { count: columns, left, size, gap, base_thumbnail } = viewport.columns(target, self.rows);
        let bands = if columns == self.columns { self.bands.clone() } else {
            Self::index(self.bands.iter().map(|b| (b.ranks.clone(), b.lead)), columns)
        };
        Some(Self { size, columns, left, viewport, target, bands, base_thumbnail, across_gap: gap,
            row_pitch: size.height + self.rows.after_row(gap), total: self.total, rows: self.rows })
    }
    fn heading_y(&self, b: &Band) -> f64 {
        b.preceding_rows as f64 * self.row_pitch + b.index as f64 * self.rows.heading() + b.lead
            - b.preceding_nonempty as f64 * self.rows.after_row(self.across_gap)
    }
    fn tiles_y(&self, b: &Band) -> f64 { self.heading_y(b) + self.rows.heading() }
    fn bottom(&self, b: &Band) -> f64 {
        self.tiles_y(b) + if b.rows == 0 { 0.0 } else { b.rows as f64 * self.row_pitch - self.rows.after_row(self.across_gap) }
    }
    fn band(&self, rank: usize) -> Option<usize> {
        if rank >= self.total {
            return None;
        }
        let i = self.bands.partition_point(|b| b.ranks.end <= rank);
        (i < self.bands.len()).then_some(i)
    }
    fn row(&self, b: &Band, row: usize) -> Row {
        let start = b.ranks.start + row * self.columns;
        let end = (start + self.columns).min(b.ranks.end);
        Row {
            ranks: start..end,
            rect: Rect {
                x: self.left,
                y: self.tiles_y(b) + row as f64 * self.row_pitch,
                w: (end - start) as f64 * (self.size.width + self.across_gap) - self.across_gap,
                h: self.size.height,
            },
        }
    }
}
impl RollLayout for FixedCells {
    fn tile_rect(&self, rank: usize) -> Option<Rect> {
        let b = &self.bands[self.band(rank)?];
        let n = rank - b.ranks.start;
        Some(Rect {
            x: self.left + (n % self.columns) as f64 * (self.size.width + self.across_gap),
            y: self.tiles_y(b) + (n / self.columns) as f64 * self.row_pitch,
            w: self.size.width,
            h: self.size.height,
        })
    }
    fn tile_at(&self, x: f64, y: f64) -> Option<usize> {
        if !x.is_finite() || !y.is_finite() || x < self.left {
            return None;
        }
        let i = self.bands.partition_point(|b| self.bottom(b) <= y);
        let b = self.bands.get(i)?;
        if y < self.tiles_y(b) {
            return None;
        }
        let col = ((x - self.left) / (self.size.width + self.across_gap)).floor() as usize;
        if col >= self.columns {
            return None;
        }
        let row = ((y - self.tiles_y(b)) / self.row_pitch).floor() as usize;
        let rank = b.ranks.start + row * self.columns + col;
        if rank >= b.ranks.end {
            return None;
        }
        let r = self.tile_rect(rank)?;
        (x < r.x + r.w && y < r.y + r.h).then_some(rank)
    }
    fn rows_in(&self, y: Range<f64>) -> Vec<Row> {
        let mut out = Vec::new();
        let start = self.bands.partition_point(|b| self.bottom(b) <= y.start);
        for b in self.bands[start..].iter().take_while(|b| self.tiles_y(b) < y.end) {
            let first = ((y.start - self.tiles_y(b)).max(0.0) / self.row_pitch).floor() as usize;
            let end = (((y.end - self.tiles_y(b)).max(0.0) / self.row_pitch).ceil() as usize)
                .min(b.rows);
            for n in first..end {
                let row = self.row(b, n);
                if row.rect.y + row.rect.h > y.start {
                    out.push(row)
                }
            }
        }
        out
    }
    fn headings_in(&self, y: Range<f64>) -> Vec<usize> {
        if self.rows.heading() == 0.0 { return Vec::new(); }
        let first = self
            .bands
            .partition_point(|b| self.heading_y(b) + HEADING <= y.start);
        (first..self.bands.len())
            .take_while(|&i| self.heading_y(&self.bands[i]) < y.end)
            .collect()
    }
    fn heading_rect(&self, slice: usize) -> Option<Rect> {
        if self.rows.heading() == 0.0 { return None; }
        self.bands.get(slice).map(|b| Rect {
            x: self.left,
            y: self.heading_y(b),
            // the tiles' row: from the first tile's left edge to the last column's right edge (as `tile_rect` places it)
            w: self.left + (self.columns - 1) as f64 * (self.size.width + self.across_gap) + self.size.width - self.left,
            h: HEADING,
        })
    }
    fn height(&self) -> f64 {
        self.bands.last().map_or(0., |b| self.bottom(b) + self.rows.after_last())
    }
    fn step(&self, rank: usize, arrow: Arrow) -> Option<usize> {
        let i = self.band(rank)?;
        let b = &self.bands[i];
        let n = rank - b.ranks.start;
        let col = n % self.columns;
        let row = n / self.columns;
        match arrow {
            Arrow::Left => Some(rank.saturating_sub(1)),
            Arrow::Right => Some((rank + 1).min(self.total - 1)),
            Arrow::Up if row > 0 => Some(rank - self.columns),
            Arrow::Down if row + 1 < b.rows => Some((rank + self.columns).min(b.ranks.end - 1)),
            Arrow::Up => self.bands[..i]
                .iter()
                .rev()
                .find(|b| !b.ranks.is_empty())
                .map(|b| (b.ranks.start + (b.rows - 1) * self.columns + col).min(b.ranks.end - 1))
                .or(Some(rank)),
            Arrow::Down => self.bands[i + 1..]
                .iter()
                .find(|b| !b.ranks.is_empty())
                .map(|b| (b.ranks.start + col).min(b.ranks.end - 1))
                .or(Some(rank)),
        }
    }
}

/// Item ranks are calendar-group indices, rather than the photos inside those groups.
/// Shared row arithmetic keeps cards and cells on the same hit/range/key seam.
#[derive(Clone, Debug)]
pub(crate) struct MonthCards(FixedCells);
#[derive(Clone, Debug)]
pub(crate) struct YearCards(FixedCells);

impl MonthCards {
    pub(crate) const SIZE: CellSize = CellSize { width: 388.0, height: 258.0 };
    /// Each range contains month-card indices for one year. New years always start a row.
    pub(crate) fn new(width: impl Into<Viewport>, years: &[Range<usize>]) -> Self {
        Self(FixedCells::grouped(width.into(), Self::SIZE, years, Rows::Months))
    }
}
impl YearCards {
    pub(crate) const SIZE: CellSize = CellSize { width: 784.0, height: 396.0 };
    pub(crate) fn new(width: impl Into<Viewport>, count: usize) -> Self {
        let ranks = 0..count;
        Self(FixedCells::grouped(width.into(), Self::SIZE, if count == 0 { &[] } else { std::slice::from_ref(&ranks) }, Rows::Years))
    }
}
macro_rules! card_layout {
    ($kind:ty) => {
        impl RollLayout for $kind {
            fn tile_rect(&self, rank: usize) -> Option<Rect> { self.0.tile_rect(rank) }
            fn tile_at(&self, x: f64, y: f64) -> Option<usize> { self.0.tile_at(x, y) }
            fn rows_in(&self, y: Range<f64>) -> Vec<Row> { self.0.rows_in(y) }
            fn headings_in(&self, y: Range<f64>) -> Vec<usize> { self.0.headings_in(y) }
            fn heading_rect(&self, group: usize) -> Option<Rect> { self.0.heading_rect(group) }
            fn height(&self) -> f64 { self.0.height() }
            fn step(&self, rank: usize, arrow: Arrow) -> Option<usize> { self.0.step(rank, arrow) }
        }
    };
}
card_layout!(MonthCards);
card_layout!(YearCards);

#[cfg(test)]
mod tests {
    use super::*;
    /// Falsifiers: leave a fixed-width card centred in spare space or lose the label clearance.
    #[test]
    fn timeline_cards_fill_the_width_under_their_headings() {
        for (width, (months, month_side, mw, mh), (years, year_side, yw, yh)) in [
            // the left edge is the cards' 8 px gap; the right edge the scroll bar's 12 px and the leftover
            (1280., (3, 8., 414., 275.), (2, 8., 626., 316.)),
            (1440., (4, 8., 349., 232.), (2, 8., 706., 357.)),
            (1600., (4, 8., 389., 259.), (2, 8., 786., 397.)),
            (1920., (5, 8., 373., 248.), (3, 8., 628., 317.)),
            (2560., (6, 8., 416., 277.), (3, 8., 841., 425.)),
        ] {
            let m = MonthCards::new(width, &[0..12, 12..15]);
            let y = YearCards::new(width, 10);
            assert_eq!((m.0.columns, m.0.left), (months, month_side));
            assert_eq!((y.0.columns, y.0.left), (years, year_side));
            assert_eq!(m.tile_rect(0), Some(Rect { x: month_side, y: 32.0, w: mw, h: mh }));
            // Years has no headings: its first row 12 px down (`BARE_TOP`), 18 px under the title bar with `TOP_PAD`
            assert_eq!(y.tile_rect(0), Some(Rect { x: year_side, y: 12.0, w: yw, h: yh }));
            assert_eq!(m.tile_rect(months).unwrap().y - m.tile_rect(0).unwrap().y, mh + 64.0);
            assert_eq!(y.tile_rect(years).unwrap().y, 12.0 + yh + 38.0);
            let last = m.tile_rect(11).unwrap();
            let heading = m.heading_rect(1).unwrap();
            assert_eq!(heading.y - (last.y + last.h), 38.0);
            // the year's heading: its name's 16 px box at its top, then 16 px to the cards (the owner, 28 November
            // 2026: "16px"); its rectangle is the standard 28 px line, so 4 px of the 16 lie under it
            assert_eq!(m.tile_rect(12).unwrap().y - (heading.y + 16.0), 16.0);
            assert_eq!(m.tile_rect(12).unwrap().y - (heading.y + heading.h), 4.0);
            assert_eq!(m.tile_rect(12).unwrap().x, month_side);
            assert_eq!(m.headings_in(heading.y..heading.y + 1.0), [1]);
            assert!(m.tile_at(heading.x, heading.y).is_none());
            assert!(y.headings_in(0.0..y.height()).is_empty());
            assert!(y.heading_rect(0).is_none());
            assert_eq!(m.height(), m.tile_rect(14).unwrap().y + mh + 30.0);
            assert_eq!(y.height(), y.tile_rect(9).unwrap().y + yh + 31.0);
        }
        assert_eq!(YearCards::new(1600.0, 0).height(), 0.0);
        assert_eq!(MonthCards::new(1600.0, &[]).height(), 0.0);
    }
    /// Falsifiers: do absolute arithmetic as f32, include labels/gaps in hits,
    /// report photo ranks in card rows, or let Up/Down skip a year boundary.
    #[test]
    fn timeline_cards_seam_three_hundred_thousand_items() {
        let month = MonthCards::new(1600.0, &[0..11, 11..300_000]);
        let year = YearCards::new(1920.0, 300_000);
        for layout in [&month as &dyn RollLayout, &year as &dyn RollLayout] {
            for rank in 0..300_000 {
                let r = layout.tile_rect(rank).unwrap();
                assert_eq!(layout.tile_at(r.x + 1.0, r.y + 1.0), Some(rank));
                assert_eq!(layout.tile_at(r.x + r.w + 1.0, r.y + 1.0), None);
                assert_eq!(layout.tile_at(r.x + 1.0, r.y + r.h + 1.0), None);
                assert!(layout.rows_in(r.y + 0.25..r.y + 0.5).iter().any(|row| row.ranks.contains(&rank)));
                assert_eq!(r.y.fract(), 0.0);
            }
            assert!(layout.tile_rect(300_000).is_none());
            assert_eq!(layout.step(0, Arrow::Left), Some(0));
            assert_eq!(layout.step(299_999, Arrow::Right), Some(299_999));
            assert_eq!(layout.step(0, Arrow::Up), Some(0));
        }
        assert_eq!(month.step(9, Arrow::Down), Some(12));
        assert_eq!(month.step(10, Arrow::Down), Some(13));
        assert_eq!(month.step(11, Arrow::Up), Some(8));
        assert_eq!(month.step(13, Arrow::Up), Some(10));
        assert_eq!(month.step(10, Arrow::Right), Some(11));
        assert_eq!(month.step(11, Arrow::Left), Some(10));
    }
    #[test]
    fn same_column_resizes_share_the_group_index() {
        let cells = FixedCells::new(1280., CellSize::MEDIUM, &[0..3, 3..3, 3..300_000]);
        let same = cells.resized(1285.0.into(), CellSize::MEDIUM).unwrap();
        let rebuilt = FixedCells::new(1285., CellSize::MEDIUM, &[0..3, 3..3, 3..300_000]);
        assert!(Arc::ptr_eq(&cells.bands, &same.bands));
        assert_eq!(same.tile_rect(299_999), rebuilt.tile_rect(299_999));
        let changed = same.resized(1600.0.into(), CellSize::MEDIUM).unwrap();
        assert_ne!(changed.columns, same.columns);
        assert!(!Arc::ptr_eq(&same.bands, &changed.bands));
    }
    #[test]
    fn roll_presets_on_a_4k_display_at_150_percent() {
        let view = Viewport::at(2560., 1.5);
        let sizes = [CellSize::SMALL, CellSize::MEDIUM, CellSize::LARGE].map(|target| {
            let layout = FixedCells::ungrouped(view, target, 3000);
            (layout.columns, layout.size.width * view.scale)
        });
        assert_eq!(sizes, [(26, 141.), (13, 288.), (7, 540.)]);
    }

    #[test]
    fn roll_tiles_beyond_large_keep_its_shape() {
        let width = 900.;
        let target = CellSize::from_width(width);
        assert_eq!(target.width, width);
        let view = Viewport::at(2560., 1.5);
        let layout = FixedCells::ungrouped(view, target, 100);
        let tile = layout.tile_rect(0).unwrap();
        assert_eq!(tile.h * view.scale, (tile.w * view.scale * CellSize::LARGE.height / CellSize::LARGE.width).round());
    }

    #[test]
    fn approved_wide_screen_photo_columns_and_widths() {
        // The design table rounds the logical width for display; drawing snaps down to a whole
        // device pixel so all cells fit between the two side edges (27 November 2026: the left edge one
        // gap, the right edge the scroll bar's 12 px; at 960 px Small fits one column more).
        for (width, scale, counts, rounded, fitted) in [
            (1707., 1.5, [17,9,5], [95.,184.,335.], [143.,276.,502.]),
            (2560., 1., [26,13,7], [94.,192.,360.], [94.,192.,360.]),
            (3440., 1., [26,16,9], [127.,210.,376.], [127.,210.,376.]),
            (5120., 1., [26,18,10], [192.,279.,506.], [192.,279.,506.]),
            (3413., 1.5, [26,17,9], [127.,196.,373.], [190.,294.,560.]),
            (3008., 2., [26,15,8], [111.,196.,371.], [222.,391.,741.]),
            (1920., 1., [19,10,5], [96.,186.,377.], [96.,186.,377.]),
            (1920., 2., [19,10,5], [96.,187.,378.], [192.,373.,755.]),
            (960., 1., [10,5,3], [90.,185.,312.], [90.,185.,312.]),
        ] {
            let view = Viewport::at(width, scale);
            for (i, target) in [CellSize::SMALL, CellSize::MEDIUM, CellSize::LARGE].into_iter().enumerate() {
                let layout = FixedCells::ungrouped(view, target, 3000);
                assert_eq!(layout.columns, counts[i], "{view:?} {target:?}");
                assert!((layout.size.width - rounded[i]).abs() <= 1.);
                assert_eq!((layout.size.width * scale).round(), fitted[i]);
                assert_eq!(layout.base_thumbnail, i <= 1);
            }
        }
    }

    #[test]
    fn every_wheel_column_is_reachable_and_lights_the_matching_size_only() {
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            for width in 560..=6100 {
                let view = Viewport::at(f64::from(width), scale);
                let p = view.photo_columns();
                let [small, medium, large] = p.counts;
                let fewest = large.min(2);
                assert!(small > medium && medium > large);
                let biggest = if large > 2 { CellSize::MAX_WIDTH } else { TARGETS[2] };
                for (start, dir, end) in [(TARGETS[0], 1, fewest), (biggest, -1, small)] {
                    let mut target = start;
                    let mut current = p.count(target);
                    loop {
                        let lit = TARGETS.iter().position(|&w| w == p.switch_value(target));
                        assert_eq!(lit, p.counts.iter().position(|&n| n == current));
                        let next = p.step(target, dir);
                        if current == end { assert!(next.is_none()); break; }
                        target = f64::from(next.unwrap() as f32); // as in the stored setting
                        current = (current as i32 - dir) as usize;
                        assert_eq!(p.count(target), current, "{view:?} {target}");
                    }
                }
            }
        }
        // The two smaller raw counts also coincide on narrower windows.
        for width in 120..560 {
            let columns = Viewport::from(width as f64).photo_columns();
            let [small, medium, large] = columns.counts;
            assert!(small > medium && medium > large);
            assert_eq!(columns.step(TARGETS[2], 1).is_none(), large <= 2);
        }
    }
    /// An exhaustive independent comparison against every plausible column count catches
    /// choosing the nearest count instead of the nearest actual tile width. The left edge is exactly one gap; the
    /// right edge keeps the scroll bar's inset and width clear and takes the leftover (fewer device pixels than columns).
    #[test]
    fn the_roll_keeps_its_side_pads_clear_of_tiles() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            for target in [CellSize::SMALL, CellSize::from_width(179.), CellSize::MEDIUM, CellSize::LARGE] {
                for width in 560..=2560 {
                    let viewport = Viewport::at(f64::from(width), scale);
                    let layout = FixedCells::ungrouped(viewport, target, 1000);
                    let first = layout.tile_rect(0).unwrap();
                    let last = layout.tile_rect(layout.columns - 1).unwrap();
                    let window = (viewport.width * scale).round();
                    let gap = (GAP * scale).round();
                    let pad = ((viewport.bar_inset + BAR_W) * scale).ceil();
                    let available = window - gap - pad;
                    let left = (first.x * scale).round();
                    let right = window - ((last.x + last.w) * scale).round();
                    assert!(left == gap && right >= pad);
                    assert!(right - pad < layout.columns as f64);
                    let pixels = (first.w * scale).round();
                    assert!((first.w * scale - pixels).abs() < 1e-8);
                    assert!((first.h * scale - (pixels * target.height / target.width).round()).abs() < 1e-8);
                    let columns = viewport.photo_columns();
                    let desired = PhotoColumns::map(target.width, TARGETS, columns.anchors);
                    let error = (pixels - desired).abs();
                    for n in 1..=64 {
                        let candidate = ((available - f64::from(n-1) * gap) / f64::from(n)).floor();
                        assert!(error <= (candidate - desired).abs());
                    }
                    let next = layout.tile_rect(1).unwrap();
                    assert!(((next.x-first.x-first.w)*scale-gap).abs() < 1e-8);
                    assert_eq!((next.w, next.h), (first.w, first.h));
                    assert_eq!(layout.tile_at(last.x + last.w / 2., last.y + last.h / 2.), Some(layout.columns-1));
                }
            }
        }
    }
    /// Falsifiers: do cell arithmetic as f32; move the left edge off the tiles' gap; include gaps in hit testing.
    #[test]
    fn b3_layout_seam_agrees_for_three_hundred_thousand_tiles() {
        let layout = FixedCells::new(1080.0, CellSize::LARGE, &[0..123, 123..123, 123..300000]);
        assert_eq!(layout.columns, 3);
        assert_eq!(layout.left, GAP);
        assert!(layout.height() > 17_000_000.0);
        for i in 0..300000 {
            let r = layout.tile_rect(i).unwrap();
            assert_eq!(layout.tile_at(r.x + r.w / 2.0, r.y + r.h / 2.0), Some(i));
            assert_eq!(layout.tile_at(r.x + r.w + 1.0, r.y + 1.0), None);
            if i < 299999 {
                assert_eq!(
                    layout.step(layout.step(i, Arrow::Right).unwrap(), Arrow::Left),
                    Some(i)
                );
            }
            let rows = layout.rows_in(r.y + 0.25..r.y + 0.5);
            assert!(rows.iter().any(|row| row.ranks.contains(&i)));
            assert_eq!((r.y + 0.25) - r.y, 0.25);
        }
        assert_eq!(layout.step(122, Arrow::Down), Some(125));
        assert_eq!(layout.step(125, Arrow::Up), Some(122));
        let a = layout.tile_rect(299997).unwrap();
        let b = layout.tile_rect(299994).unwrap();
        assert_eq!(a.y - b.y, 240.0);
        let custom = FixedCells::new(
            Viewport::at(960., 1.25),
            CellSize {
                width: 357.0,
                height: 239.25,
            },
            std::slice::from_ref(&(0..300000)),
        );
        let delta = custom.tile_rect(299997).unwrap().y - custom.tile_rect(299994).unwrap().y;
        assert!((delta - 212.8).abs() < 1e-8);
        assert_eq!(layout.headings_in(0.0..24.0), vec![0]);
    }
}

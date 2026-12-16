//! THE REVIEW PANEL'S ROWS ARE A WINDOW: the ONE writer of the panel's list, for both of its producers (the photo
//! view's `review_selection::step_selection` over the open folder, and the Library's `roll_review.rs` over the roll).
//!
//! The owner met the cost of building every row (the fourteenth test build, 23 November 2026): "in test build 14
//! scrolling through the review panel drops frames/lags badly. it was a massive png folder with 1000+ picks". A list
//! of 1279 photos was 1279 tiles of about 30 elements each, all of them walked for every frame drawn. A list can hold
//! tens of thousands of photos, so only the rows near the panel's view are in the model:
//!
//! - **Where every row stands** ([`Lay`]): the list's rows, two tiles a row, and each row's place in the scrolled
//!   content. The photo view's list is one run of equal pitch ([`Lay::one_run`]); the Library's Folder view starts a
//!   new row at each folder and draws a rule between two folders' rows, so its rows are of unequal pitch. The list's
//!   whole height ([`Lay::content_h`]) is the scroller's extent, given to the window as a number: it is not the height
//!   of the rows that happen to be built.
//! - **Which rows are real** ([`Lay::window`]): the rows the view cuts and [`MARGIN_ROWS`] more above and below.
//! - **Where the jump list's entries really stand** ([`Lay::jump_places`]): what an equal pitch of two photos a row
//!   leaves out for each sampled row, which the panel adds to its `row × pitch` and `2 × row` (none for one run).
//! - **The window moves by its ends** ([`Rows::write`]): rows are removed and added at the model's two ends, so a row
//!   that stays keeps its elements (a pointer resting on its tile, a press held on it, a drag to Compare in flight).
//!   A window that shares no row with the one before it is set whole. Two spacers stand for the rows above and
//!   below, so every real row is where the whole list would have it.
//! - **Only a changed row is written again** (a tile's signature, the source's own type): a picture that lands or a
//!   mark that changes rewrites its own row and leaves the others' elements alone.
//! - **What each producer keeps for itself.** The list, what a tile shows and its signature are the source's, handed
//!   in as two functions of a list place. The photo view decides when its tiles are compared again (its rebuild key)
//!   and keeps its tiles through a drag to Compare; the Library binds its window's photos to their listing, asks its
//!   picture service for them and retries a scroll request. Those live in the producers and say why there.
//!
//! This file needs only the interface crate and Slint: `platform-tests/stage_look_review.rs` compiles it too and draws
//! the panel through it. Its rows are `review_rows_tests.rs` (mounted from `main.rs`, as `soft_edge_wire.rs`'s are: a
//! test module mounted here would be compiled into the picture lane as well).

use falcon_ui::{FilmItem, MainWindow, SelTileRow};
use slint::Model;

/// The Review grid's inner width in logical px: the panel's 500 less its body's 20 px padding on each side.
pub(crate) const SEL_GRID_W: f32 = 500.0 - 2.0 * 20.0;
/// `gridcol`'s side padding and its column gutter (review_panel.slint: a 9 px halo on each flank, two of them between
/// the columns).
pub(crate) const SEL_GRID_PAD_X: f32 = 9.0;
pub(crate) const SEL_COL_GAP: f32 = 18.0;
/// `gridcol`'s top padding: where row 0's tiles start in the scrolled content.
pub(crate) const SEL_GRID_PAD_TOP: f32 = 7.0;
/// `gridcol`'s bottom padding, and the gap between two rows (`gridcol.spacing`). The two pads are one gap, so a list
/// of one run is exactly `rows × pitch` high.
pub(crate) const SEL_GRID_PAD_BOT: f32 = 11.0;
pub(crate) const SEL_ROW_GAP: f32 = 18.0;
/// One Review tile's height: its picture (3:2: `SelTile`'s `imgslot` is `width * 2 / 3`, and a tile is
/// (460 − 2×9 − 18) / 2 = 212 px wide), `Theme.space-1` under it and the 20 px caption row.
pub(crate) const SEL_TILE_H: f32 = (SEL_GRID_W - 2.0 * SEL_GRID_PAD_X - SEL_COL_GAP) / 2.0 * (2.0 / 3.0) + 4.0 + 20.0;
/// From one row's tiles to the next row's: 165.33 + 18 = 183.33 px. These numbers restate the panel's Slint geometry;
/// `the_writers_geometry_is_what_the_panel_lays_out` (`review_rows_tests.rs`) compares them with the panel as laid out.
pub(crate) const SEL_ROW_PITCH: f32 = SEL_TILE_H + SEL_ROW_GAP;

/// Rows kept real above and below the panel's view (two rows, four tiles each side): their pictures are asked for
/// before a wheel scroll shows them, and a row that just left the view keeps its elements.
pub(crate) const MARGIN_ROWS: usize = 2;
/// The panel's grid has two columns.
pub(crate) const COLUMNS: usize = 2;
/// Rows kept real before the panel's height is known (the first frame after it opens).
const UNSOLVED_ROWS: usize = 8;
/// The folder line is the panel's own rule (`HRule`), one logical pixel high.
const LINE_H: f32 = 1.0;

/// THE LIST'S ROWS AND WHERE EACH STANDS. `groups`: each run of the list that starts a new row, as (its first place in
/// the list, its first row); one run when no line is drawn (the photo view's list; the Library's Timeline, Months and
/// Years, a list of one folder), one per heading of the roll that has a photo in the list in the Library's Folder view.
/// A row that starts a run after the first has a rule above it with `room` px above and below the rule, so it stands
/// `extra` px lower than an equal pitch puts it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Lay {
    groups: Vec<(usize, usize)>,
    len: usize,
    rows: usize,
    room: f32,
}

impl Lay {
    /// `starts`: the list places that start a new row, ascending; the first is 0 (none for an empty list).
    pub(crate) fn new(len: usize, starts: &[usize], room: f32) -> Self {
        let mut groups = Vec::with_capacity(starts.len());
        let mut rows = 0;
        for (i, &place) in starts.iter().enumerate() {
            groups.push((place, rows));
            rows += (starts.get(i + 1).copied().unwrap_or(len) - place).div_ceil(COLUMNS);
        }
        if groups.is_empty() && len > 0 {
            groups.push((0, 0));
            rows = len.div_ceil(COLUMNS);
        }
        // A rule never stands closer to a row than the middle of the gap that is there anyway.
        Self { groups, len, rows, room: room.max((SEL_ROW_GAP - LINE_H) / 2.0) }
    }
    /// A list of `len` photos in one run: no line, every row one pitch under the one before it.
    pub(crate) fn one_run(len: usize) -> Self {
        Self::new(len, &[0], 0.0)
    }
    /// How many photos the list holds.
    pub(crate) fn len(&self) -> usize {
        self.len
    }
    pub(crate) fn rows(&self) -> usize {
        self.rows
    }
    /// How much lower a row stands for each line above it: the rule and its room, less the gap that is there anyway.
    pub(crate) fn extra(&self) -> f32 {
        2.0 * self.room + LINE_H - SEL_ROW_GAP
    }
    /// The run a row is in.
    fn group_of_row(&self, row: usize) -> usize {
        self.groups.partition_point(|g| g.1 <= row).saturating_sub(1)
    }
    /// A row starts a run after the first: a line stands above it.
    pub(crate) fn line(&self, row: usize) -> bool {
        let g = self.group_of_row(row);
        g > 0 && self.groups[g].1 == row
    }
    /// A row's places in the list: its first and how many (one or two).
    pub(crate) fn places(&self, row: usize) -> (usize, usize) {
        let g = self.group_of_row(row);
        let (place, first) = self.groups[g];
        let end = self.groups.get(g + 1).map_or(self.len, |n| n.0);
        let at = place + (row - first) * COLUMNS;
        (at, (end - at).min(COLUMNS))
    }
    /// The row and the column of a list place.
    pub(crate) fn row_of(&self, place: usize) -> (usize, usize) {
        let g = self.groups.partition_point(|g| g.0 <= place).saturating_sub(1);
        let (first, row) = self.groups[g];
        (row + (place - first) / COLUMNS, (place - first) % COLUMNS)
    }
    /// Where a row's tiles start in the scrolled content.
    pub(crate) fn tile_top(&self, row: usize) -> f32 {
        SEL_GRID_PAD_TOP + row as f32 * SEL_ROW_PITCH + self.group_of_row(row) as f32 * self.extra()
    }
    /// Where the rule above a row stands in the scrolled content (a row with [`Self::line`]).
    pub(crate) fn line_y(&self, row: usize) -> f32 {
        self.tile_top(row) - self.room - LINE_H
    }
    /// Where a row's share of the content starts: `row × pitch` in one run, with a line's room counted to the row
    /// under the line.
    fn band(&self, row: usize) -> f32 {
        if row >= self.rows {
            return self.content_h(); // the two pads are one gap: the content ends where a next row's share would start
        }
        self.tile_top(row) - SEL_GRID_PAD_TOP - if self.line(row) { self.extra() } else { 0.0 }
    }
    /// The list's whole height (its two pads, the tiles and their gaps, and the lines' room): the panel's scroller's
    /// extent.
    pub(crate) fn content_h(&self) -> f32 {
        if self.rows == 0 {
            return SEL_GRID_PAD_TOP + SEL_GRID_PAD_BOT;
        }
        self.tile_top(self.rows - 1) + SEL_TILE_H + SEL_GRID_PAD_BOT
    }
    /// How far the panel can scroll.
    pub(crate) fn max_scroll(&self, view_h: f32) -> f32 {
        if self.rows == 0 { 0.0 } else { (self.content_h() - view_h).max(0.0) }
    }
    /// The first row whose share of the content ends below `y`.
    pub(crate) fn row_at(&self, y: f32) -> usize {
        let (mut lo, mut hi) = (0, self.rows);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.band(mid + 1) <= y { lo = mid + 1 } else { hi = mid }
        }
        lo
    }
    /// The rows the panel's view needs, scrolled by `scroll` px in a view `view_h` px high: the first real row and
    /// how many (the rows the view cuts and [`MARGIN_ROWS`] each side). Before the view's height is known: the
    /// list's first rows.
    pub(crate) fn window(&self, scroll: f32, view_h: f32) -> (usize, usize) {
        if self.rows == 0 {
            return (0, 0);
        }
        if view_h <= 0.0 {
            return (0, self.rows.min(UNSOLVED_ROWS));
        }
        let last = self.rows - 1;
        let first = self.row_at(scroll).saturating_sub(MARGIN_ROWS).min(last);
        // The last row that starts above the view's bottom edge.
        let (mut lo, mut hi) = (0, self.rows);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.band(mid) < scroll + view_h { lo = mid + 1 } else { hi = mid }
        }
        let end = (lo.max(1) - 1 + MARGIN_ROWS).min(last);
        (first, end.max(first) - first + 1)
    }
    /// The scroll that puts `row` in the middle of the view, as a `viewport-y` (negative: scrolled down), kept inside
    /// the list's ends: the panel's opening scroll (the owner's ruling for the grid dock, 18 July 2026, which the
    /// panel follows: "Dock re-open → RECENTER on the current shot (not restore-last-scroll)").
    pub(crate) fn recenter(&self, row: usize, view_h: f32) -> f32 {
        if self.rows == 0 {
            return 0.0;
        }
        -(self.tile_top(row) - (view_h - SEL_TILE_H) / 2.0).clamp(0.0, self.max_scroll(view_h))
    }
    /// The scroll that JUST shows `row`, as a `viewport-y`, or `None` when its tiles are in view already. The row
    /// counts with its share of the grid's padding, so a tile brought in from above sits under the 7 px top pad and
    /// one brought in from below keeps the 11 px under it, like the first and last rows at rest. The pin's follow.
    pub(crate) fn reveal(&self, row: usize, vp_y: f32, view_h: f32) -> Option<f32> {
        if self.rows == 0 || view_h <= 0.0 {
            return None;
        }
        let scroll = (-vp_y).max(0.0);
        let top = self.tile_top(row) - SEL_GRID_PAD_TOP;
        let bottom = top + SEL_ROW_PITCH;
        let target = if top < scroll {
            top
        } else if bottom > scroll + view_h {
            bottom - view_h
        } else {
            return None;
        };
        let target = target.clamp(0.0, self.max_scroll(view_h));
        ((target - scroll).abs() > 0.01).then_some(-target)
    }
    /// How many folder lines the list has.
    pub(crate) fn lines(&self) -> usize {
        self.groups.len().saturating_sub(1)
    }
    /// THE JUMP LIST'S PLACES (the panel's `jump-lines`, `jump-singles`, `jump-from-lines`): for each sampled row
    /// (`picks`, sampled for `basis` rows), the folder lines and the one-photo rows above it, and the folder lines above
    /// the first row of its entry's stretch, as the panel finds that row (`jr-from` in review_panel.slint: row t is entry
    /// round(t × (m − 1) / (basis − 1))'s, or entry t when every row is an entry). A row's share of the content starts at
    /// `row × pitch + lines × extra` ([`Self::band`]) and its first photo is the list's place `2 × row − singles`
    /// ([`Self::places`]), so a list of one run gives zeros and the panel's numbers are its equal pitch's.
    pub(crate) fn jump_places(&self, picks: &[usize], basis: usize) -> JumpPlaces {
        // The lines above a row: the runs after the first that start before it.
        let lines = |row: usize| self.groups.partition_point(|g| g.1 < row).saturating_sub(1) as i32;
        // The one-photo rows above a row: the runs before its own whose photo count is odd (only a run's last row can
        // hold one photo), counted once for the whole list.
        let mut odd = Vec::with_capacity(self.groups.len() + 1);
        odd.push(0i32);
        for (g, &(place, _)) in self.groups.iter().enumerate() {
            let end = self.groups.get(g + 1).map_or(self.len, |n| n.0);
            odd.push(odd[g] + ((end - place) % COLUMNS) as i32);
        }
        let singles = |row: usize| odd[self.group_of_row(row.min(self.rows.saturating_sub(1)))];
        let m = picks.len();
        let basis = if basis > 1 { basis } else { self.rows };
        let start = |k: usize| -> usize {
            if self.rows <= m || k == 0 { k.min(self.rows) } else { ((2 * k - 1) * (basis - 1)).div_ceil(2 * (m - 1)) }
        };
        JumpPlaces {
            lines: picks.iter().map(|&r| lines(r)).collect(),
            singles: picks.iter().map(|&r| singles(r)).collect(),
            from_lines: (0..m).map(|k| lines(start(k))).collect(),
        }
    }
    /// The spacers that stand for the rows above `first` and from `end` on (0 px: no spacer). The grid's 18 px
    /// spacing joins a spacer to its neighbour.
    fn spacers(&self, first: usize, end: usize) -> (f32, f32) {
        let top = if first == 0 { 0.0 } else {
            self.tile_top(first) - if self.line(first) { self.extra() } else { 0.0 } - SEL_GRID_PAD_TOP - SEL_ROW_GAP
        };
        let bottom = if end >= self.rows { 0.0 } else {
            self.content_h() - SEL_GRID_PAD_BOT - (self.tile_top(end - 1) + SEL_TILE_H) - SEL_ROW_GAP
        };
        (top.max(0.0), bottom.max(0.0))
    }
}

/// What an equal pitch of two photos a row leaves out for each of the jump list's entries ([`Lay::jump_places`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct JumpPlaces {
    /// The folder lines above each entry's row.
    pub(crate) lines: Vec<i32>,
    /// The one-photo rows above each entry's row.
    pub(crate) singles: Vec<i32>,
    /// The folder lines above the first row of each entry's stretch.
    pub(crate) from_lines: Vec<i32>,
}

/// The window as one write left it: the first real row and how many, the two spacers, how many rows that stayed
/// were written again, and whether a row that was real was taken out of the model (its tiles are gone: a tile that
/// goes away under the pointer never says its hover ended, so the producer clears its hovered tile if it was one of
/// them).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Window {
    pub(crate) first: usize,
    pub(crate) count: usize,
    pub(crate) pad_top: f32,
    pub(crate) pad_bot: f32,
    pub(crate) written: usize,
    pub(crate) removed: bool,
}

/// How one write treats the rows that are in the model already.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kept {
    /// Each is compared with its tiles' signatures now and written again where one changed.
    Compare,
    /// They are left as they are (the producer's inputs did not move since they were written).
    Leave,
    /// They are left as they are AND none is taken out: the window only grows to hold the rows wanted too. For a
    /// press that holds the pointer on a tile (the photo view's drag to Compare: a destroyed tile ends the drag).
    Hold,
}

/// THE WRITER'S MEMORY: the window as it stands in the model (`S`: the source's signature of one tile, everything of
/// the tile that can change while the list is the same).
pub(crate) struct Rows<S> {
    first: usize,
    sigs: Vec<[Option<S>; 2]>,
    /// How many rows that stayed were written again, in all (the rows that count).
    #[cfg(test)]
    pub(crate) writes: usize,
}

impl<S> Default for Rows<S> {
    fn default() -> Self {
        Self { first: 0, sigs: Vec::new(), #[cfg(test)] writes: 0 }
    }
}

impl<S: Clone + PartialEq> Rows<S> {
    /// The first real row and how many rows are real.
    pub(crate) fn window(&self) -> (usize, usize) {
        (self.first, self.sigs.len())
    }
    /// The signatures of the real rows' tiles, in the list's order.
    pub(crate) fn tiles(&self) -> impl Iterator<Item = &S> {
        self.sigs.iter().flatten().flatten()
    }
    /// Forgets what the model holds: the next write sets every real row anew (the list is another one: a tile's
    /// place may be another photo's).
    pub(crate) fn forget(&mut self) {
        self.first = 0;
        self.sigs = Vec::new();
    }
    /// Empties the model and forgets it (the panel closed, the list ended).
    pub(crate) fn release(&mut self, model: &slint::VecModel<SelTileRow>) {
        self.forget();
        if model.row_count() > 0 {
            model.set_vec(Vec::new());
        }
    }
    /// One row of the list: its tiles and their signatures. `sig(place, line)`: the tile at a list place (`line`:
    /// the row this tile starts has a folder line above it), `None` when the source has none there; `item`: what the
    /// tile shows.
    pub(crate) fn row(lay: &Lay, r: usize, sig: &dyn Fn(usize, bool) -> Option<S>, item: &dyn Fn(usize, &S) -> FilmItem) -> (SelTileRow, [Option<S>; 2]) {
        let (place, n) = lay.places(r);
        let sigs = [sig(place, lay.line(r)), if n > 1 { sig(place + 1, false) } else { None }];
        let a = sigs[0].as_ref().map(|s| item(place, s)).unwrap_or_default();
        let b = sigs[1].as_ref().map(|s| item(place + 1, s));
        (SelTileRow { a, has_b: b.is_some(), b: b.unwrap_or_default() }, sigs)
    }
    /// THE ONE WRITE: moves the model's window to the rows `want` (the first and how many: [`Lay::window`]) by
    /// removing and adding rows at its ends, so a row that stays keeps its elements; a window that shares no row
    /// with the one in the model, or a model this writer did not leave as it is, is set whole. Then, with
    /// [`Kept::Compare`], each row that stayed is written again where a tile's signature changed.
    pub(crate) fn write(&mut self, model: &slint::VecModel<SelTileRow>, lay: &Lay, want: (usize, usize), kept: Kept,
        sig: &dyn Fn(usize, bool) -> Option<S>, item: &dyn Fn(usize, &S) -> FilmItem) -> Window {
        let row = |r: usize| Self::row(lay, r, sig, item);
        let (old_first, old_end) = (self.first, self.first + self.sigs.len());
        let whole = self.sigs.len() != model.row_count();
        let (mut first, mut end) = (want.0, want.0 + want.1);
        if kept == Kept::Hold && !whole && old_end > old_first && end > first {
            (first, end) = (first.min(old_first), end.max(old_end));
        }
        let mut removed = false;
        let (stay_from, stay_to) = (first.max(old_first), end.min(old_end));
        if whole || first >= old_end || end <= old_first {
            removed = model.row_count() > 0;
            let (rows, sigs): (Vec<_>, Vec<_>) = (first..end).map(row).unzip();
            // An empty model is left alone when nothing is wanted: writing it would tell every reader it changed.
            if removed || !rows.is_empty() {
                model.set_vec(rows);
            }
            self.sigs = sigs;
            self.first = first;
            return self.done(lay, first, end, 0, removed);
        }
        for _ in old_first..first.min(old_end) { model.remove(0); self.sigs.remove(0); removed = true; }
        for _ in end.max(old_first)..old_end { model.remove(model.row_count() - 1); self.sigs.pop(); removed = true; }
        for r in (first..old_first).rev() { let (data, sig) = row(r); model.insert(0, data); self.sigs.insert(0, sig); }
        for r in old_end.max(first)..end { let (data, sig) = row(r); model.push(data); self.sigs.push(sig); }
        self.first = first;
        // The lighter rewrite: a row that stayed and whose tiles' inputs changed is written again; the others are left.
        let mut written = 0;
        if kept == Kept::Compare {
            for r in stay_from..stay_to {
                let (data, now) = row(r);
                let was = &mut self.sigs[r - first];
                if *was != now {
                    model.set_row_data(r - first, data);
                    *was = now;
                    written += 1;
                }
            }
        }
        self.done(lay, first, end, written, removed)
    }
    fn done(&mut self, lay: &Lay, first: usize, end: usize, written: usize, removed: bool) -> Window {
        #[cfg(test)]
        { self.writes += written; }
        let (pad_top, pad_bot) = if end > first { lay.spacers(first, end) } else { (0.0, 0.0) };
        Window { first, count: end - first, pad_top, pad_bot, written, removed }
    }
}

/// Which of the panel's two sources a publication is for: each has its own family of window properties, which the
/// panel's `rv-*` properties choose between by the view shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// The photo view's list over the open folder (`sel-*`).
    Folder,
    /// The Library's list over the roll (`lib-sel-*`).
    Library,
}

impl Source {
    /// Gives the window the list's size: its rows and its whole height (the scroller's extent). Unchanged values are
    /// not written.
    pub(crate) fn publish_list(self, app: &MainWindow, lay: &Lay) {
        let (rows, height) = (lay.rows() as i32, lay.content_h());
        match self {
            Source::Folder => {
                if app.get_sel_row_count() != rows { app.set_sel_row_count(rows); }
                if app.get_sel_content_h() != height { app.set_sel_content_h(height); }
            }
            Source::Library => {
                if app.get_lib_sel_row_count() != rows { app.set_lib_sel_row_count(rows); }
                if app.get_lib_sel_content_h() != height { app.set_lib_sel_content_h(height); }
            }
        }
    }
    /// Gives the window the real rows' place: the first of them and the two spacers. Unchanged values are not written.
    pub(crate) fn publish_window(self, app: &MainWindow, w: &Window) {
        let first = w.first as i32;
        match self {
            Source::Folder => {
                if app.get_sel_first_row() != first { app.set_sel_first_row(first); }
                if app.get_sel_pad_top() != w.pad_top { app.set_sel_pad_top(w.pad_top); }
                if app.get_sel_pad_bot() != w.pad_bot { app.set_sel_pad_bot(w.pad_bot); }
            }
            Source::Library => {
                if app.get_lib_sel_first_row() != first { app.set_lib_sel_first_row(first); }
                if app.get_lib_sel_pad_top() != w.pad_top { app.set_lib_sel_pad_top(w.pad_top); }
                if app.get_lib_sel_pad_bot() != w.pad_bot { app.set_lib_sel_pad_bot(w.pad_bot); }
            }
        }
    }
    /// 2C (the owner, 24 November 2026): THE FOLDER'S TOOLTIP GOES WITH ITS TILE. The window holds the tooltip of the tile
    /// whose folder name the pointer rests on (`rv-tip-idx`, its `item.idx`; of the Library's panel when `rv-tip-lib`). A
    /// tile taken out of the model under the pointer never says its hover ended, and a tile written again with another
    /// `idx` keeps its hover: after a write that took rows out or wrote rows again, the tooltip is taken down
    /// (`rv-tip-drop`) when no tile of this source's window is its tile now. `idx`: the window's tiles' `item.idx`.
    pub(crate) fn keep_caption_tip(self, app: &MainWindow, w: &Window, mut idx: impl Iterator<Item = usize>) {
        let tip = app.get_rv_tip_idx();
        if tip < 0 || app.get_rv_tip_lib() != (self == Source::Library) || !(w.removed || w.written > 0) {
            return;
        }
        if !idx.any(|i| i as i32 == tip) {
            app.invoke_rv_tip_drop();
        }
    }
    /// The panel's scroller as this source's producer reads it: its place (`viewport-y`, negative: scrolled down)
    /// and its height (0 before the panel is laid out).
    pub(crate) fn view(self, app: &MainWindow) -> (f32, f32) {
        match self {
            Source::Folder => (app.get_sel_vp_y(), app.get_sel_vp_h()),
            Source::Library => (app.get_lib_sel_vp_y(), app.get_lib_sel_vp_h()),
        }
    }
    /// Asks the panel's scroller for `vp_y` through this source's channel (the value, then the nonce that says
    /// "apply it now": a request for the same place as the last one must still reach a scroller that was made anew
    /// at 0). The scroller takes it in the same frame, whatever rows that frame replaces: its extent is the list's
    /// own height, not the height of the rows that happen to be built.
    pub(crate) fn scroll_to(self, app: &MainWindow, vp_y: f32) {
        match self {
            Source::Folder => {
                app.set_sel_scroll_y(vp_y);
                app.set_sel_scroll_seq(app.get_sel_scroll_seq().wrapping_add(1));
            }
            Source::Library => {
                app.set_lib_sel_scroll_y(vp_y);
                app.set_lib_sel_scroll_seq(app.get_lib_sel_scroll_seq().wrapping_add(1));
            }
        }
    }
}

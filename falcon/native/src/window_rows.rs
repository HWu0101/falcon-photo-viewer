//! A WINDOW OF A LONG LIST, MOVED BY ITS ENDS (LAG7, 2 December 2026). A surface that holds in the window only the rows
//! near its view, a run of its list from one place to another, writes them through [`Rows::write`]. Slint 1.17
//! destroys and makes again every element of a `for` when its model is replaced (`VecModel::set_vec`), and with them
//! their hover, their animations and their place in the renderer's caches. So when the view moves, the rows that left
//! the run are removed at its ends and the rows that entered are added there: a row that stays keeps its element and
//! is not touched. A row that stays is written in place only when what it draws changed (its signature `S`), and its
//! signature is worked out only when the surface says it may have changed (`stale`). The run is set whole only when the
//! new one shares no row with the old (a jump), or the model is not as this writer left it.
//!
//! Who uses it: the front page's cards (`front_page_view.rs`). Three lists have writers of their own, for what they
//! carry: the Review panel's rows move the same way with two tiles a row and spacers (`review_rows.rs`,
//! `Rows::write`); the filmstrip's and the grid's tiles move the same way and keep a tile for its photo only
//! (`tile_rows.rs`); the events centre and the info panels write by key (`model_rows.rs`).
//!
//! The recorder for late pictures counts what it does: `list_rebuilds` for a run set whole over rows it held,
//! `list_rows` for the rows made.

use std::ops::Range;

use slint::{Model, VecModel};

/// What one [`Rows::write`] did to the model: rows made, rows written in place, rows dropped, and whether the run was
/// set whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Moved {
    pub(crate) made: usize,
    pub(crate) written: usize,
    pub(crate) dropped: usize,
    pub(crate) whole: bool,
}

/// THE WRITER'S MEMORY: the run of the list the model holds, by its first place, and each row's signature.
pub(crate) struct Rows<S> {
    first: usize,
    sigs: Vec<S>,
}

impl<S> Default for Rows<S> {
    fn default() -> Self {
        Self { first: 0, sigs: Vec::new() }
    }
}

impl<S: PartialEq> Rows<S> {
    /// The run of the list the model holds.
    pub(crate) fn range(&self) -> Range<usize> {
        self.first..self.first + self.sigs.len()
    }

    /// Forgets what the model holds: the next write sets the run whole.
    pub(crate) fn forget(&mut self) {
        self.first = 0;
        self.sigs.clear();
    }

    /// THE ONE WRITE: brings the model to the run `want` of the list. `stale(i)`: whether the row at list place `i`, if
    /// it stays, may draw something else now (a staying row that is not stale is left as it is, its signature not
    /// worked out again); `sig(i)`: what the row at `i` draws; `row(i, sig)`: its row for the model.
    pub(crate) fn write<T: Clone + 'static>(
        &mut self,
        model: &VecModel<T>,
        want: Range<usize>,
        mut stale: impl FnMut(usize) -> bool,
        mut sig: impl FnMut(usize) -> S,
        mut row: impl FnMut(usize, &S) -> T,
    ) -> Moved {
        let old = self.range();
        let mut done = Moved::default();
        if self.sigs.len() != model.row_count() || want.start >= old.end || want.end <= old.start {
            done.dropped = model.row_count();
            done.made = want.len();
            done.whole = true;
            let (rows, sigs): (Vec<T>, Vec<S>) = want
                .clone()
                .map(|i| {
                    let s = sig(i);
                    (row(i, &s), s)
                })
                .unzip();
            // An empty model is left alone when nothing is wanted: writing it would tell every reader it changed.
            if done.dropped > 0 || done.made > 0 {
                if done.dropped > 0 {
                    crate::late_frames::count!("list_rebuilds"); // the recorder for late pictures: a run made again whole
                }
                crate::late_frames::count!("list_rows", done.made);
                model.set_vec(rows);
            }
            self.first = want.start;
            self.sigs = sigs;
            return done;
        }
        // The rows that left, at the top and at the bottom.
        let top = want.start.saturating_sub(old.start);
        for _ in 0..top {
            model.remove(0);
        }
        self.sigs.drain(..top);
        let bottom = old.end.saturating_sub(want.end);
        for _ in 0..bottom {
            model.remove(model.row_count() - 1);
        }
        self.sigs.truncate(self.sigs.len() - bottom);
        done.dropped = top + bottom;
        // The rows that entered, at the top (the nearest first, each inserted above the last) and at the bottom.
        let mut above = Vec::with_capacity(old.start.saturating_sub(want.start));
        for i in (want.start..old.start).rev() {
            let s = sig(i);
            model.insert(0, row(i, &s));
            above.push(s);
        }
        above.reverse();
        done.made += above.len();
        self.sigs.splice(0..0, above);
        for i in old.end..want.end {
            let s = sig(i);
            model.push(row(i, &s));
            self.sigs.push(s);
            done.made += 1;
        }
        self.first = want.start;
        // The rows that stayed: written in place where what they draw changed.
        for i in want.start.max(old.start)..want.end.min(old.end) {
            if !stale(i) {
                continue;
            }
            let s = sig(i);
            let k = i - want.start;
            if self.sigs[k] != s {
                model.set_row_data(k, row(i, &s));
                self.sigs[k] = s;
                done.written += 1;
            }
        }
        if done.made > 0 {
            crate::late_frames::count!("list_rows", done.made);
        }
        done
    }
}

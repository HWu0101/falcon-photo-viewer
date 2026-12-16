//! The row of bars of the Sort menu's folder overview (`FolderOverview`, ui/folder_parts.slint): where each bar
//! stands, which marks and names it shows, and the window's `sort-overview-*` lists written from them. It knows the
//! window and nothing of the overview's data, so the picture lane (`platform-tests/stage_look_overview.rs`) draws its
//! sheet with this same code.
//!
//! - [`layout`]: one bar a folder, as long as its share of the photos, on whole screen pixels. With many folders the
//!   gap between bars shrinks from the drawn 4 px towards 1 px and no bar is narrower than 2 px (the others give up
//!   the width in proportion).
//! - [`under`]: the bar under the pointer (in a gap, the nearer bar's edge).
//! - [`write`]: the heading, the bars with their marks (thinned to one a screen pixel) and the names that have room.
//! - [`write_line`]: the line's three numbers.

use crate::ui;
use slint::{ModelRc, VecModel};

/// The gap between two bars as the owner's picked frame draws it, and the least it shrinks to, app px.
const GAP: f32 = 4.0;
const MIN_GAP: f32 = 1.0;
/// With many folders the gaps together take at most this share of the row.
const GAP_SHARE: f32 = 0.25;
/// No bar is drawn narrower than this, app px.
const MIN_BAR: f32 = 2.0;
/// Under the bars: a folder's count stands this far after its name, and two folders' names this far apart at least.
const NAME_TO_COUNT: f32 = 5.0;
const NAME_TO_NAME: f32 = 8.0;
/// A mark's width in the overview's bars (`FolderOverview`: `mark-width`), app px.
const MARK: f32 = 2.0;

/// One folder of the row: its name, its photos and its marked photos (the place in the folder, whether a reject).
pub(crate) struct Folder<'a> {
    pub(crate) name: &'a str,
    pub(crate) photos: usize,
    pub(crate) marks: &'a [(usize, bool)],
}

/// The bar under `x` (app px in the bars' row) and the place along it, 0 at its left edge and 1 at its right.
/// In a gap: the nearer bar's edge. Left of the first bar or right of the last: that bar's end.
pub(crate) fn under(bars: &[(f32, f32)], x: f32) -> Option<(usize, f32)> {
    if bars.is_empty() || !x.is_finite() {
        return None;
    }
    let next = bars.partition_point(|b| b.0 <= x);
    if next == 0 {
        return Some((0, 0.0));
    }
    let (left, width) = bars[next - 1];
    if x < left + width || next == bars.len() {
        return Some((next - 1, ((x - left) / width.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0)));
    }
    if x - (left + width) < bars[next].0 - x {
        Some((next - 1, 1.0))
    } else {
        Some((next, 0.0))
    }
}

/// Each bar's left edge and width in a row `room` app px wide, for folders of `counts` photos, on a display of `scale`.
pub(crate) fn layout(counts: &[usize], room: f32, scale: f32) -> Vec<(f32, f32)> {
    let n = counts.len();
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    // In whole screen pixels from here.
    let row = (room * scale).round().max(0.0) as i64;
    if n == 0 || row == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![(0.0, row as f32 / scale)];
    }
    let gaps = (n - 1) as i64;
    let px = |v: f32| (v * scale).round().max(1.0) as i64;
    let wanted = (GAP_SHARE * room / gaps as f32).clamp(MIN_GAP, GAP);
    // The drawn gap and the least bar where they fit; then the least gap; then one screen pixel each; then no gap.
    let (gap, least) = [(px(wanted), px(MIN_BAR)), (px(MIN_GAP), px(MIN_BAR)), (1, 1), (0, 0)]
        .into_iter()
        .find(|(gap, least)| n as i64 * least + gaps * gap <= row)
        .unwrap_or((0, 0));
    let free = (row - gaps * gap) as f64;
    // Each bar its share of the photos; a bar under the least takes the least and the others share what is left.
    let mut widths = vec![0f64; n];
    let mut fixed = vec![false; n];
    loop {
        let photos: f64 = counts.iter().zip(&fixed).filter(|(_, f)| !**f).map(|(c, _)| (*c).max(1) as f64).sum();
        let left = free - fixed.iter().filter(|f| **f).count() as f64 * least as f64;
        let mut again = false;
        for i in 0..n {
            if fixed[i] {
                continue;
            }
            widths[i] = left * counts[i].max(1) as f64 / photos;
            if widths[i] < least as f64 {
                fixed[i] = true;
                widths[i] = least as f64;
                again = true;
            }
        }
        if !again {
            break;
        }
    }
    // Whole pixels by rounding the running edge: the widths add up to the row and none falls under the least.
    let mut out = Vec::with_capacity(n);
    let (mut run, mut at) = (0f64, 0i64);
    for (i, w) in widths.iter().enumerate() {
        run += w;
        let end = if i + 1 == n { free.round() as i64 } else { run.round() as i64 };
        let start = at + i as i64 * gap;
        out.push((start as f32 / scale, (end - at).max(0) as f32 / scale));
        at = end;
    }
    out
}

/// A bar's marks at their places, thinned to one a screen pixel (where two fall on one, the later one shows, as the
/// bar draws them).
pub(crate) fn marks(folder: &Folder, width: f32, scale: f32) -> Vec<ui::FolderMark> {
    let travel = ((width - MARK) * scale).max(1.0);
    let mut out: Vec<ui::FolderMark> = Vec::new();
    let mut last = None;
    for &(place, reject) in folder.marks {
        let at = place as f32 / folder.photos.max(1) as f32;
        let pixel = (at * travel).round() as i64;
        let mark = ui::FolderMark { at, reject };
        if last == Some(pixel) {
            *out.last_mut().unwrap() = mark;
        } else {
            out.push(mark);
        }
        last = Some(pixel);
    }
    out
}

/// The names under the bars: each at its bar's left edge (kept inside the row), from the left, leaving out a name
/// that would stand closer than `NAME_TO_NAME` to the one before it. `measure`: a text's width at the names' font.
pub(crate) fn labels(folders: &[Folder], bars: &[(f32, f32)], room: f32, measure: impl Fn(&str) -> f32) -> Vec<ui::OverviewLabel> {
    let mut out = Vec::new();
    let mut free_from = 0f32;
    for (folder, &(left, _)) in folders.iter().zip(bars) {
        // A name starts at its bar or left of it, never right: one that cannot start here is passed without measuring.
        if left < free_from {
            continue;
        }
        let count = folder.photos.to_string();
        let width = measure(folder.name) + NAME_TO_COUNT + measure(&count);
        let x = left.min(room - width);
        if x < free_from {
            continue;
        }
        out.push(ui::OverviewLabel { x, name: folder.name.into(), count: count.into() });
        free_from = x + width + NAME_TO_NAME;
    }
    out
}

/// The window's heading, bars and names for these folders in a row `room` wide. Returns each bar's left edge and
/// width. `measure`: a text's width at the names' font. One folder has no name under its bar.
pub(crate) fn write(app: &ui::MainWindow, heading: &str, total: usize, folders: &[Folder], room: f32, scale: f32, measure: impl Fn(&str) -> f32) -> Vec<(f32, f32)> {
    let counts: Vec<usize> = folders.iter().map(|f| f.photos).collect();
    let bars = layout(&counts, room, scale);
    let rows: Vec<ui::OverviewBar> = folders
        .iter()
        .zip(&bars)
        .map(|(folder, &(x, w))| ui::OverviewBar {
            name: folder.name.into(),
            photos: folder.photos as i32,
            x,
            w,
            marks: ModelRc::new(VecModel::from(marks(folder, w, scale))),
        })
        .collect();
    let names = if folders.len() > 1 { labels(folders, &bars, room, measure) } else { Vec::new() };
    app.set_sort_overview_heading(heading.into());
    app.set_sort_overview_total(total as i32);
    app.set_sort_overview_bars(ModelRc::new(VecModel::from(rows)));
    app.set_sort_overview_labels(ModelRc::new(VecModel::from(names)));
    bars
}

/// The window's lists emptied and its line gone.
pub(crate) fn clear(app: &ui::MainWindow) {
    app.set_sort_overview_heading(Default::default());
    app.set_sort_overview_total(0);
    app.set_sort_overview_bars(Default::default());
    app.set_sort_overview_labels(Default::default());
    app.set_sort_overview_line_bar(-1);
}

/// The line: at the photo `local` (from 0) of the bar `bar`, a folder of `photos`; `None`: no line.
pub(crate) fn write_line(app: &ui::MainWindow, place: Option<(usize, usize, usize)>) {
    let Some((bar, local, photos)) = place else {
        app.set_sort_overview_line_bar(-1);
        return;
    };
    app.set_sort_overview_line_bar(bar as i32);
    app.set_sort_overview_line_at(local as f32 / photos.max(1) as f32);
    app.set_sort_overview_line_n(local as i32 + 1);
}

//! The Sort menu's folder overview as the window draws it (`FolderOverview`, ui/folder_parts.slint): the bridge from
//! the overview's data (`sort_overview.rs`: `feed`, `line`, `seek`) to the window's `sort-overview-*` properties.
//! Where the bars stand and what the window's lists hold is `row.rs`.
//!
//! - [`publish`]: each frame while the Sort menu is open. The bars, their marks and the names under them are rebuilt
//!   only when the data's `Rc` changes (or the row's width or the display's scale); a step or a drag writes the
//!   line's three numbers and nothing else. With the menu closed it does nothing, after emptying the window's lists
//!   once.
//! - [`wire`]: the pointer. The window sends the pointer's x in the bars' row and the phase; [`Panel::under`] finds
//!   the bar under it (in a gap, the nearer bar's edge) and the data's `seek` gets the bar and the fraction. The line
//!   is written again in the same call, so it follows the pointer without waiting for the next frame.

use super::row::{self, Folder};
use super::{feed, line, seek, OverviewFeed, Phase};
use crate::{MainWindow, Shared};
use slint::ComponentHandle;
use std::rc::Rc;

/// What the window was last given.
#[derive(Default)]
pub(crate) struct Panel {
    feed: Option<Rc<OverviewFeed>>,
    room: f32,
    scale: f32,
    /// Each bar's left edge and width in the row, app px.
    bars: Vec<(f32, f32)>,
}

/// The data's folders as the row takes them.
fn folders(feed: &OverviewFeed) -> Vec<Folder<'_>> {
    feed.bars.iter().map(|b| Folder { name: &b.name, photos: b.photos, marks: &b.marks }).collect()
}

pub(crate) fn write_line(app: &MainWindow, feed: &OverviewFeed, place: Option<(usize, usize)>) {
    row::write_line(app, place.filter(|p| p.0 < feed.bars.len()).map(|(bar, local)| (bar, local, feed.bars[bar].photos)));
}

impl Panel {
    /// The bar under `x` (app px in the bars' row) and the place along it: `row::under`.
    pub(crate) fn under(&self, x: f32) -> Option<(usize, f32)> {
        row::under(&self.bars, x)
    }

    /// The menu is closed (or shows no overview): the window's lists are emptied once, then nothing.
    pub(crate) fn close(&mut self, app: &MainWindow) {
        if self.feed.take().is_some() {
            self.bars.clear();
            row::clear(app);
        }
    }

    /// The bars, their marks and the names under them, written only when `now` is another `Rc` than the last one
    /// given, or the row's width or the display's scale changed. True when they were written.
    pub(crate) fn give(&mut self, app: &MainWindow, now: &Rc<OverviewFeed>) -> bool {
        let (room, scale) = (app.get_sort_overview_room(), app.window().scale_factor());
        if self.feed.as_ref().is_some_and(|f| Rc::ptr_eq(f, now)) && self.room == room && self.scale == scale {
            return false;
        }
        self.bars = row::write(app, &now.heading, now.total, &folders(now), room, scale, |words| crate::title_row::measure(app, words));
        self.feed = Some(now.clone());
        self.room = room;
        self.scale = scale;
        true
    }
}

/// Each frame: see the head of this file.
pub(crate) fn publish(app: &MainWindow, shared: &Shared) {
    let mut panel = shared.library.overview_panel.borrow_mut();
    if !app.get_sort_open() || !app.get_sort_overview_shown() {
        panel.close(app);
        return;
    }
    let Some(now) = feed(app, shared) else { return };
    panel.give(app, &now);
    drop(panel);
    write_line(app, &now, line(app, shared));
}

/// The pointer on the bars' row: `sort-overview-seek(x, phase)`, phase 0 a press on a bar, 1 a press on the line,
/// 2 a move while held, 3 the release.
pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    let (weak, shared) = (app.as_weak(), shared.clone());
    app.on_sort_overview_seek(move |x, phase| {
        let Some(app) = weak.upgrade() else { return };
        let phase = match phase {
            0 => Phase::Press,
            1 => Phase::Grab,
            2 => Phase::Drag,
            _ => Phase::Release,
        };
        let under = shared.library.overview_panel.borrow().under(x);
        let Some((bar, fraction)) = under else { return };
        seek(&app, &shared, bar, fraction, phase);
        let feed = shared.library.overview_panel.borrow().feed.clone();
        if let Some(feed) = feed {
            write_line(&app, &feed, line(&app, &shared));
        }
    });
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;

//! Data behind the Sort menu in either view. Ranks and places are zero based.
//! The line is read separately so stepping never rebuilds the bars.
//! `panel.rs` draws it: the window's `FolderOverview` is fed from `feed` and `line`, and its pointer calls `seek`.
mod cache;
mod feed;
mod panel;
mod row;
pub(crate) use panel::{publish, wire, Panel};
use crate::{library_open, Frame, MainWindow, Shared};
use cache::Cache;
pub(crate) use feed::OverviewFeed;
use std::path::Path;
use std::rc::Rc;

/// Input phases for both Sort menus. A click is a press and release at the same place.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    Press,
    Grab,
    Drag,
    Release,
}

#[derive(Default)]
pub(crate) struct State {
    cache: Option<Cache>,
    target: Option<usize>,
    asked: Option<usize>,
    // Pointer fraction minus the line fraction at grab. Bars share a horizontal coordinate.
    grab_offset: Option<f64>,
    release_navigation: Option<crate::navigation::NavigationStamp>,
    dragging: bool,
}

impl State {
    /// Drop the menu cache on dismissal. Only a still-held pointer cancels its worker.
    fn while_open(&mut self, open: bool, refresh: impl FnOnce(&mut Self)) -> (bool, Option<usize>) {
        if open {
            refresh(self);
            (false, None)
        } else {
            let closing = std::mem::take(self);
            (
                closing.dragging,
                closing.target.filter(|_| !closing.dragging),
            )
        }
    }
    fn refresh(&mut self, frame: &Frame<'_>) {
        let cache = self.cache.get_or_insert_with(Cache::default);
        let old_order = cache.order.clone();
        let shared = frame.shared;
        if frame.app.get_library_mounted() {
            cache.roll(&shared.library.roll.borrow());
        } else if let Some(open) = library_open::session().filter(|s| {
            s.borrow().installed_session().is_some() && library_open::library_installed()
        }) {
            cache.opened(&open.borrow(), &shared.photos.review);
        } else {
            let root = shared.folder_opening.memory.open_folder.borrow();
            cache.plain(
                root.as_deref().unwrap_or(Path::new("")),
                &shared.photos.review,
            );
        }
        if !cache.order.same(&old_order) {
            if self.dragging {
                if let Some(open) = library_open::session() {
                    let mut open = open.borrow_mut();
                    open.cancel_overview();
                    open.overview_dragging = false;
                }
            }
            self.target = None;
            self.asked = None;
            self.grab_offset = None;
            self.dragging = false;
            self.release_navigation = None;
        }
    }

    fn bank(&mut self, bar: usize, fraction: f32, phase: Phase, shown: Option<usize>) {
        if matches!(phase, Phase::Press | Phase::Grab) {
            self.dragging = true;
            self.target = None;
            self.asked = None;
            self.grab_offset = None;
            self.release_navigation = None;
        } else if !self.dragging {
            return;
        }
        let feed = &self.cache.as_ref().expect("open menu").feed;
        if phase == Phase::Grab {
            if let Some((b, local)) = shown
                .and_then(|rank| feed.place(rank))
                .filter(|p| p.0 == bar)
            {
                self.grab_offset =
                    Some(f64::from(fraction) - local as f64 / feed.bars[b].photos as f64);
                self.asked = shown;
            }
            return;
        }
        if phase == Phase::Release {
            self.dragging = false;
        }
        let rank = if let Some(offset) = self.grab_offset {
            feed.bars
                .get(bar)
                .filter(|_| fraction.is_finite())
                .and_then(|b| {
                    let local = ((f64::from(fraction) - offset) * b.photos as f64).round() as usize;
                    feed.rank_at(bar, local.min(b.photos - 1))
                })
        } else {
            feed.rank(bar, fraction)
        };
        if rank.is_some() && self.asked != rank {
            self.asked = rank;
            self.target = rank;
        }
    }

    fn line_rank(&self, shown: Option<usize>, waiting: Option<usize>) -> Option<usize> {
        if self.dragging || self.target.is_some() {
            self.asked.or(shown)
        } else {
            waiting.or(shown)
        }
    }

    pub(crate) fn refuse_target(&mut self) {
        self.target = None;
        self.asked = None;
        self.dragging = false;
    }

    pub(crate) fn dragging(&self) -> bool {
        self.dragging
    }
}

fn current(frame: &Frame<'_>) -> Option<usize> {
    let shared = frame.shared;
    if frame.app.get_library_mounted() {
        return shared.library.roll.borrow().overview_rank(frame.app);
    }
    let local = *shared.photos.current.borrow();
    if library_open::library_installed() {
        let session = library_open::session()?;
        let open = session.borrow();
        return open
            .position(open.photo(shared.photos.review.id_at(local)?)?)
            .map(|p| p.rank);
    }
    Some(local)
}

/// Read the current bars while Sort is open. The same Rc survives ordinary steps.
pub(crate) fn feed(app: &MainWindow, shared: &Shared) -> Option<Rc<OverviewFeed>> {
    if !app.get_sort_open() {
        return None;
    }
    let mut state = shared.library.overview.borrow_mut();
    state.refresh(&Frame { app, shared });
    Some(state.cache.as_ref()?.feed.clone())
}

/// Follow the pointer through release and its pending landing, then the shown photo or roll outline.
pub(crate) fn line(app: &MainWindow, shared: &Shared) -> Option<(usize, usize)> {
    let feed = feed(app, shared)?;
    let waiting = photo_session(app).and_then(|open| open.borrow().pending_overview_rank());
    feed.place(
        shared
            .library
            .overview
            .borrow()
            .line_rank(current(&Frame { app, shared }), waiting)?,
    )
}

fn photo_session(app: &MainWindow) -> Option<Rc<std::cell::RefCell<library_open::OpenSession>>> {
    library_open::session()
        .filter(|_| !app.get_library_mounted() && library_open::library_installed())
}

/// Pass the zero-based bar under the pointer and its horizontal fraction (0 left, 1 right).
/// On pointer down pass Grab for a hit on the line, Press for a hit on the bar background.
/// On movement pass Drag with the bar and fraction now under the pointer, including across bars.
/// On pointer up pass Release with the final bar and fraction. Each tick consumes the newest place.
pub(crate) fn seek(app: &MainWindow, shared: &Shared, bar: usize, fraction: f32, phase: Phase) {
    if !app.get_sort_open() {
        return;
    }
    shared
        .navigation_input_stamp()
        .set(std::time::Instant::now());
    let frame = Frame { app, shared };
    let opened = photo_session(app);
    let mut state = shared.library.overview.borrow_mut();
    if state.cache.is_none() || matches!(phase, Phase::Press | Phase::Grab) {
        state.refresh(&frame);
    }
    let shown = if phase == Phase::Grab {
        let waiting = opened
            .as_ref()
            .and_then(|open| open.borrow().pending_overview_rank());
        state.line_rank(current(&frame), waiting)
    } else {
        None
    };
    if matches!(phase, Phase::Press | Phase::Grab) {
        if let Some(open) = &opened {
            open.borrow_mut().cancel_overview();
        }
    } else if !state.dragging {
        return;
    }
    state.bank(bar, fraction, phase, shown);
    if state.target.is_some() && !app.get_library_mounted() && shared.comparison.compare.get()
        && !shared.compare_navigation_allowed()
    {
        state.refuse_target();
        shared.refuse_compare_navigation();
        return;
    }
    if phase == Phase::Release {
        let stamp = shared.navigation.overview_navigation_stamp();
        state.release_navigation = Some(stamp);
        if let Some(open) = opened {
            let mut open = open.borrow_mut();
            if state.target.is_some() || open.overview_waiting() {
                open.release_overview(
                    shared.photos.review.id_at(*shared.photos.current.borrow()),
                    stamp,
                );
            }
        }
    }
}

/// Only an overview-requested landing keeps this menu's pointer grab.
pub(crate) fn landing_menu(app: &MainWindow, overview: bool) {
    if !overview {
        app.set_sort_open(false);
    }
}

pub(crate) fn local_photo(shot: &falcon_decode::Shot) -> bool {
    !shot.cloud_placeholder
}

/// Prime the usual jump, then make the overview's Compare move whole even in a single stretch.
pub(crate) fn jump_photo(app: &MainWindow, comparison: &crate::comparison::State,
    navigation: &crate::navigation::State, current: &std::cell::RefCell<usize>, slot: usize, half: Option<i32>,
) {
    (navigation.prime_jump())(slot);
    if let Some(half) = half {
        crate::comparison::commit_move(app, &comparison.cmp_a_idx, &comparison.cmp_b_idx, half, slot, &mut current.borrow_mut());
    }
}

pub(crate) fn tick(frame: &Frame<'_>) {
    let shared = frame.shared;
    let mut state = shared.library.overview.borrow_mut();
    let menu_open = frame.app.get_sort_open();
    if !menu_open && state.cache.is_none() {
        return;
    }
    // Release and click-away can both arrive between frames. Consume that last banked
    // position once, provided the same list and navigation are still on screen.
    let released = !state.dragging && state.target.is_some();
    let stamp = released.then(|| shared.navigation.overview_navigation_stamp());
    let banked_release = released
        && state.release_navigation == stamp
        && state
            .cache
            .as_ref()
            .is_some_and(|c| c.order.is_current(frame));
    let (cancel, final_rank) = state.while_open(menu_open, |s| s.refresh(frame));
    let opened = photo_session(frame.app);
    if cancel {
        if let Some(open) = library_open::session() {
            let mut open = open.borrow_mut();
            open.cancel_overview();
            open.overview_dragging = false;
        }
        return;
    }
    let dragging = state.dragging;
    if let Some(open) = &opened {
        let mut open = open.borrow_mut();
        open.overview_dragging = dragging;
        if open.waiting_for_picture(
            shared.render.cells.shown.borrow().map(|(idx, _, _)| idx),
            !frame.app.get_grid_open() && !frame.app.get_compare(),
        ) {
            return;
        }
        if let Some(stamp) = stamp {
            let photo = shared
                .photos
                .review
                .id_at(*shared.photos.current.borrow())
                .and_then(|id| open.photo(id));
            if !open.check_release(photo.filter(|_| banked_release), stamp) {
                state.target = None;
                return;
            }
        }
    } else if released && !banked_release {
        state.target = None;
        return;
    }
    let rank = if menu_open {
        state.target.take()
    } else {
        final_rank
    };
    drop(state);
    let Some(rank) = rank else { return };
    let blocked = frame.app.get_browse_blocked();
    if blocked && !(released && opened.is_some()) {
        return;
    }
    if frame.app.get_library_mounted() {
        shared
            .library
            .roll
            .borrow_mut()
            .overview_move(frame.app, rank);
        return;
    }
    if !shared.compare_navigation_allowed() {
        shared.library.overview.borrow_mut().refuse_target();
        if let Some(open) = &opened { open.borrow_mut().cancel_overview(); }
        shared.refuse_compare_navigation();
        return;
    }
    let index = shared.photos.review.index();
    let comparison = &shared.comparison;
    let half = comparison.overview_half(frame.app);
    let local = if let Some(open) = &opened {
        let other = half.and_then(|half| index.id_at(comparison.half_index(1 - half)));
        open.borrow_mut().overview_jump(rank, &index, other)
    } else {
        Some(rank)
    };
    if let Some(local) = local.filter(|_| !blocked) {
        let shots = shared
            .photos
            .shots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if local == *shared.photos.current.borrow() && half.is_none_or(|half| comparison.half_index(half) == local) {
            // Choosing this real photo cancels an earlier step beyond a partially opened edge.
            frame.app.set_opening_wait_dir(0);
        } else if shots.get(local).is_some_and(local_photo)
            && !shared.photos.meta.cloud_tagged.borrow().contains(&local)
        {
            jump_photo(frame.app, comparison, &shared.navigation, &shared.photos.current, local, half);
            shared.follow_filmstrip();
        }
    }
}

#[cfg(test)]
mod tests;

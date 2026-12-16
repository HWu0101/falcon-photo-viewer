//! Window state for the start screen and the title menu. Disk replies always arrive on the tick.
//!
//! THE CARDS AS DRAWN: each row carries the front page's card at two thirds (`card`, made by
//! `front_page_view::card_row`), its size only; where each stands is the start screen's `pinned-card-places`, laid out
//! by `front_page_view::pinned_layout` for the screen's width ([`State::place`], on the tick and before each frame), so
//! a new layout moves no card's row. Before each frame ([`State::before_render`]) the cards in view, by their places
//! under the rows' top that the screen reports (`pinned-rows-y`) and the screen's scroll place, are reported through
//! `pinned-folders-viewport(first, count)`, which the tick hands to the feeder (covers are made only for those).
use super::{is_pinned, Store};
use crate::{
    folder_facts::{FolderFacts, Own},
    front_page::{Block, Card, Feeder, Kind, Slot},
    front_page_view::{self as view, Look, Rect},
    ui,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc::{Receiver, TryRecvError},
};

fn integer(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}
fn kind(k: Kind) -> i32 {
    match k {
        Kind::None => 0,
        Kind::Raw => 1,
        Kind::Finished => 2,
        Kind::Both => 3,
        Kind::OnlyFolders => 4,
        Kind::NothingViewable => 5,
    }
}
fn own(k: Own) -> i32 {
    match k {
        Own::Ordinary => 0,
        Own::Picks => 1,
        Own::Rejected => 2,
        Own::Export => 3,
    }
}

fn model<T: Clone + 'static>(rows: impl Iterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows.collect::<Vec<_>>()))
}

fn block(b: &Block) -> ui::FolderCardBlock {
    ui::FolderCardBlock {
        name: b.name.as_str().into(),
        path: b.path.to_string_lossy().as_ref().into(),
        own: own(b.own),
        cloud: b.cloud,
        counted: b.counted,
        photos: integer(b.photos),
        folders: integer(b.folders),
        kind: kind(b.kind),
        cells: model(b.cells.iter().copied().map(kind)),
        more: integer(b.more),
    }
}

fn cover(slot: &Option<Slot>, visible: bool) -> ui::FolderCardCover {
    let mut thumb = slint::Image::default();
    let state = match slot {
        None => 0,
        Some(Slot::Picture(p)) => {
            if visible {
                if let Some(pixels) = p.pixels() {
                    thumb = slint::Image::from_rgba8(pixels);
                }
            }
            1
        }
        Some(Slot::CloudOnly) => 2,
        Some(Slot::Failed) => 3,
        Some(Slot::NoPhoto) => 4,
    };
    ui::FolderCardCover { state, thumb }
}

/// The room for marks on a pinned card's marks bar (one a 2 px place of real pixels, as the front page's cards).
fn mark_slots(app: &ui::MainWindow) -> usize {
    (view::PIN_W * app.window().scale_factor() / 2.0).ceil().max(1.0) as usize
}

fn card(c: &Card, visible: bool, slots: usize) -> ui::PinnedFolderCard {
    let covers: Vec<ui::FolderCardCover> = c.covers.iter().map(|s| cover(s, visible)).collect();
    // The card as drawn uses the same images: a cover's picture is made once, only while the card is in view.
    let look = view::pinned_look(c);
    let size = Rect::new(0.0, 0.0, view::PIN_W, view::pinned_card_height(look));
    let drawn = view::card_row(c, size, look, view::PIN_SCALE, (view::pinned_bar(look), -1.0), slots, |s, _| {
        covers.get(s).map(|cover| cover.thumb.clone()).unwrap_or_default()
    });
    let mut result = ui::PinnedFolderCard {
        name: c.name.as_str().into(),
        path: c.path.to_string_lossy().as_ref().into(),
        own: own(c.own),
        cloud: c.cloud,
        availability_known: c.availability_known,
        available: c.available(),
        counted: c.counted,
        photos: integer(c.photos),
        folders: integer(c.folders),
        kind: kind(c.kind),
        covers: ModelRc::new(VecModel::from(covers)),
        blocks: model(c.blocks.iter().map(block)),
        card: drawn,
        ..Default::default()
    };
    if let Some(m) = &c.marks {
        result.marks_known = true;
        result.picks = integer(m.picks);
        result.rejects = integer(m.rejects);
        result.marks = model(m.positions.iter().map(|m| ui::FolderMark {
            at: m.at,
            reject: m.reject,
        }));
    }
    result
}

fn edit_rows(
    rows: &VecModel<ui::PinnedFolderCard>,
    mut previous: Vec<PathBuf>,
    cards: &[Card],
    drawn: &Range<usize>,
    changed: &mut BTreeSet<usize>,
    slots: usize,
) {
    let wanted: HashSet<_> = cards.iter().map(|c| &c.path).collect();
    for i in (0..previous.len()).rev() {
        if !wanted.contains(&previous[i]) {
            rows.remove(i);
            previous.remove(i);
        }
    }
    for (i, c) in cards.iter().enumerate() {
        if previous.get(i) == Some(&c.path) {
            continue;
        }
        // A pin appends and an unpin preserves order. A fresh list can also include edits from
        // another window, including a folder it removed and pinned again in a different place.
        let old_row = previous[i..].iter().position(|p| p == &c.path).map(|offset| {
            let at = i + offset;
            let row = rows.row_data(at).expect("the model follows the previous paths");
            rows.remove(at);
            previous.remove(at);
            row
        });
        let needs_update = changed.remove(&i);
        rows.insert(i, old_row.filter(|_| !needs_update).unwrap_or_else(|| card(c, drawn.contains(&i), slots)));
        previous.insert(i, c.path.clone());
    }
}

#[derive(Default)]
pub(crate) struct State {
    store: Option<Store>,
    reply: Option<Receiver<Vec<PathBuf>>>,
    paths: Vec<PathBuf>,
    paths_revision: u64,
    /// The folder the title bar's row is on, as of the last tick: when it changes the pins are read again.
    open: Option<PathBuf>,
    /// The folder of the title bar's folder menu (`row-menu-path`), whose pin row says whether it is pinned.
    menu_folder: Option<PathBuf>,
    menu: bool,
    shown: bool,
    feeder: Option<Feeder>,
    rows: Rc<VecModel<ui::PinnedFolderCard>>,
    viewport: Rc<Cell<(usize, usize)>>,
    writing: bool,
    /// The drives' notice last seen (`roll_volumes::pin_notice`).
    volume_notice: u64,
    drawn: Range<usize>,
    activation: Rc<Cell<bool>>,
    /// The cards' places as laid out last (`pinned-card-places`), the looks and the width they were laid out for, and
    /// the cards in view reported last.
    places: Rc<VecModel<ui::FrontRect>>,
    laid: Option<(f32, Vec<Look>)>,
    layout: view::PinnedLayout,
    reported: Option<(i32, i32)>,
}

impl State {
    pub(crate) fn activation_notifier(&self) -> impl Fn() + 'static {
        let activation = self.activation.clone();
        move || activation.set(true)
    }

    pub(crate) fn new(store: Option<Store>) -> Self {
        Self {
            volume_notice: crate::roll_volumes::pin_notice(),
            store,
            ..Self::default()
        }
    }

    pub(crate) fn pin(&mut self, folder: PathBuf) {
        self.writing = true;
        self.reply = self.store.as_ref().map(|s| s.pin(folder));
    }
    fn unpin(&mut self, folder: PathBuf) {
        self.writing = true;
        self.reply = self.store.as_ref().map(|s| s.unpin(folder));
    }
    /// Current pinned order for the panel's start-screen list.
    pub(crate) fn paths(&self) -> &[PathBuf] { &self.paths }

    pub(crate) fn paths_revision(&self) -> u64 { self.paths_revision }

    /// The panel owns this reply, so refreshing its field never consumes a pending pin or unpin.
    pub(crate) fn fresh_paths(&self) -> Option<Receiver<Vec<PathBuf>>> {
        self.store.as_ref().map(Store::list)
    }

    fn refresh(&mut self) {
        self.writing = false;
        self.reply = self.store.as_ref().map(Store::list);
    }

    pub(crate) fn pending(&self) -> bool {
        self.reply.is_some() || self.feeder.as_ref().is_some_and(Feeder::pending)
    }

    /// The title bar's folder menu is about `folder` now: its pin row says at once whether the pins last read hold it
    /// (`row-menu-pinned`), so the row's words never show another folder's; true when it is another folder.
    fn follow_menu(&mut self, app: &ui::MainWindow, folder: Option<PathBuf>) -> bool {
        if self.menu_folder == folder {
            return false;
        }
        app.set_row_menu_pinned(folder.as_deref().is_some_and(|p| is_pinned(&self.paths, p)));
        self.menu_folder = folder;
        true
    }

    /// Drain the start screen's work and hand the same window activation to the front page. `open`: the folder the
    /// title bar's row is on; when it is another one the pins are read again. The folder menu's pin row is about the
    /// menu's folder (`row-menu-path`; the owner, 2 December 2026: the rows act on "the folder where the menu is
    /// opened from").
    pub(crate) fn tick(
        &mut self,
        app: &ui::MainWindow,
        facts: &FolderFacts,
        shown: bool,
        open: Option<&Path>,
    ) -> bool {
        let activated = self.activation.replace(false);
        if activated { facts.window_returned(); }
        // A drive or card plugged in or pulled out (the Windows device message, the Mac's mount observer).
        let volumes_changed = {
            let notice = crate::roll_volumes::pin_notice();
            notice != std::mem::replace(&mut self.volume_notice, notice)
        };
        let still_shown = shown && self.shown;
        let menu = app.get_row_menu_open();
        let moved = self.open.as_deref() != open;
        if moved {
            self.open = open.map(Path::to_owned);
        }
        let menu_moved = self.follow_menu(app, menu_folder(app));
        if (moved && open.is_some()) || (menu_moved && self.menu_folder.is_some()) || (menu && !self.menu) || (shown && !self.shown) {
            self.refresh();
        }
        self.menu = menu;
        if self.shown != shown {
            self.shown = shown;
            app.set_start_screen_shown(shown);
            if shown {
                app.set_pinned_folder_cards(self.rows.clone().into());
                app.set_pinned_card_places(self.places.clone().into());
                app.set_pinned_scroll_y(0.0);
            } else {
                self.feeder = None; // drops every live ticket before any more work is admitted
                self.rows.set_vec(Vec::new());
                self.drawn = 0..0;
                self.viewport.set((0, 0));
            }
            self.laid = None;
            self.reported = None;
        }
        if moved || self.reply.is_some() {
            app.set_row_menu_pin_known(false);
        }
        let mut refreshed = false;
        let mut previous_rows = None;
        if let Some(reply) = &self.reply {
            match reply.try_recv() {
                Ok(paths) => {
                    refreshed = true;
                    let previous = std::mem::replace(&mut self.paths, paths);
                    if previous != self.paths { self.paths_revision = self.paths_revision.wrapping_add(1); }
                    if shown && (self.feeder.is_none() || previous != self.paths) {
                        previous_rows = Some(if let Some(feeder) = &mut self.feeder {
                            feeder.replace_pins(self.paths.clone());
                            previous
                        } else {
                            self.feeder = Some(Feeder::pinned(facts, self.paths.clone()));
                            Vec::new()
                        });
                    }
                    self.reply = None;
                }
                Err(TryRecvError::Disconnected) if self.writing => self.refresh(),
                Err(TryRecvError::Disconnected) => self.reply = None,
                Err(TryRecvError::Empty) => (),
            }
        }
        if refreshed {
            app.set_row_menu_pin_known(self.menu_folder.is_some());
            app.set_row_menu_pinned(self.menu_folder.as_deref().is_some_and(|p| is_pinned(&self.paths, p)));
        }
        let slots = mark_slots(app);
        if let Some(feeder) = &mut self.feeder {
            if still_shown && previous_rows.is_none() {
                if activated && !feeder.pending() {
                    feeder.refresh_pins();
                } else if volumes_changed {
                    feeder.recheck_pins();
                }
            }
            let len = self.paths.len();
            let (first, count) = self.viewport.get();
            let next = first.min(len)..first.saturating_add(count).min(len);
            let mut changed = BTreeSet::new();
            if previous_rows.is_some() || next != self.drawn {
                if let Some(previous) = &previous_rows {
                    // Compare visibility by path. Deleting a row can shift the index of a card
                    // that has stayed in view throughout the edit.
                    let drawn: HashSet<_> = previous[self.drawn.clone()].iter().collect();
                    changed.extend(self.paths.iter().enumerate().filter_map(|(i, path)| {
                        (drawn.contains(path) != next.contains(&i)).then_some(i)
                    }));
                } else {
                    changed.extend(self.drawn.clone().filter(|i| !next.contains(i)));
                    changed.extend(next.clone().filter(|i| !self.drawn.contains(i)));
                }
                feeder.set_on_screen(&self.paths[next.clone()]);
                self.drawn = next;
            }
            feeder.tick_changed(|i| {
                changed.insert(i);
            });
            let cards = &feeder.model().cards;
            if let Some(previous) = previous_rows {
                edit_rows(&self.rows, previous, cards, &self.drawn, &mut changed, slots);
            }
            for i in changed {
                self.rows.set_row_data(i, card(&cards[i], self.drawn.contains(&i), slots));
            }
        }
        self.place(app);
        activated
    }

    /// Lays the cards out again when their looks or the screen's width changed: each card's place, the "+"'s (and its
    /// dashed outline when its size changes) and the rows' height. Nothing while the screen is hidden.
    fn place(&mut self, app: &ui::MainWindow) {
        if !self.shown {
            if self.laid.take().is_some() || self.places.row_count() > 0 {
                self.places.set_vec(Vec::new());
                self.layout = view::PinnedLayout::default();
                app.set_pinned_rows_h(0.0);
            }
            return;
        }
        let looks: Vec<Look> = self.feeder.as_ref().map(|f| f.model().cards.iter().map(view::pinned_look).collect()).unwrap_or_default();
        let width = app.get_stage_w();
        if self.laid.as_ref().is_some_and(|(w, l)| *w == width && *l == looks) {
            return;
        }
        let next = view::pinned_layout(width, &looks);
        if next.cards.len() != self.places.row_count() {
            self.places.set_vec(next.cards.iter().map(|r| r.ui()).collect::<Vec<_>>());
        } else {
            for (i, r) in next.cards.iter().enumerate() {
                if self.layout.cards.get(i) != Some(r) {
                    self.places.set_row_data(i, r.ui());
                }
            }
        }
        if (next.plus.w, next.plus.h) != (self.layout.plus.w, self.layout.plus.h) || app.get_pinned_plus_dashes().is_empty() {
            app.set_pinned_plus_dashes(view::plus_dashes(next.plus.w, next.plus.h).into());
        }
        app.set_pinned_plus_at(next.plus.ui());
        app.set_pinned_rows_h(next.rows_h);
        self.layout = next;
        self.laid = Some((width, looks));
    }

    /// Before each frame is drawn: lays the cards out for this frame's width and reports the cards in view (by their
    /// places under the rows' top and the scroll place) when they changed. One check while the screen is hidden. (A
    /// scroll place past the screen's end, after a pin left or the window grew, is brought back by the scroll area
    /// itself, its in-bound change handler; `start_screen_tests::a_scroll_place_past_the_end_comes_back`.)
    pub(crate) fn before_render(&mut self, app: &ui::MainWindow) {
        if !self.shown {
            return;
        }
        self.place(app);
        let view_h = app.get_stage_h();
        let scroll = -app.get_pinned_scroll_y();
        let top = app.get_pinned_rows_y();
        let seen = |r: &Rect| top + r.y + r.h > scroll && top + r.y < scroll + view_h;
        let first = self.layout.cards.iter().position(seen);
        let last = self.layout.cards.iter().rposition(seen);
        let report = match (first, last) {
            (Some(a), Some(z)) => (integer(a), integer(z + 1 - a)),
            _ => (0, 0),
        };
        if self.reported != Some(report) {
            self.reported = Some(report);
            app.invoke_pinned_folders_viewport(report.0, report.1);
        }
    }
}

/// The folder of the title bar's folder menu (`row-menu-path`; none before a menu was first opened).
fn menu_folder(app: &ui::MainWindow) -> Option<PathBuf> {
    let path = app.get_row_menu_path();
    (!path.is_empty()).then(|| PathBuf::from(path.as_str()))
}

pub(crate) fn wire(app: &ui::MainWindow, state: &Rc<RefCell<State>>, open: Rc<dyn Fn(PathBuf)>) {
    let pins = state.clone();
    app.on_pin_folder(move |path| {
        let _t = crate::late_frames::callback("pin");
        if !path.is_empty() {
            pins.borrow_mut().pin(PathBuf::from(path.as_str()));
        }
    });
    let pins = state.clone();
    app.on_unpin_folder(move |path| {
        let _t = crate::late_frames::callback("unpin");
        if !path.is_empty() {
            pins.borrow_mut().unpin(PathBuf::from(path.as_str()));
        }
    });
    app.on_open_pinned_folder(move |path| {
        let _t = crate::late_frames::callback("open_pinned_folder");
        if !path.is_empty() {
            open(PathBuf::from(path.as_str()));
        }
    });
    // A folder menu opening (the window's press on a "›", which set `row-menu-path` first): the pin row's words are the
    // menu's folder's in the press's own picture, from the pins last read, and the pins are read again.
    let pins = state.clone();
    let aw = app.as_weak();
    app.on_refresh_row_menu_pin(move || {
        let _t = crate::late_frames::callback("pin_refresh");
        let Some(app) = aw.upgrade() else { return };
        let mut state = pins.borrow_mut();
        state.follow_menu(&app, menu_folder(&app));
        state.menu = true;
        state.refresh();
    });
    // Layout may report its viewport in response to a model notification during the tick.
    let viewport = state.borrow().viewport.clone();
    app.on_pinned_folders_viewport(move |first, count| {
        viewport.set((first.max(0) as usize, count.max(0) as usize));
    });
}

#[cfg(test)]
#[path = "start_screen_tests.rs"]
mod start_screen_tests;

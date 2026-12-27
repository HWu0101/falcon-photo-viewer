//! BACK AND FORWARD: the places a person has been (register NV2 "4 · HISTORY", NV3, NV4; the owner, 14 and 15 November
//! 2026, and 2 December 2026: built as decided, the control's Back taking the front page's own Back arrow's job).
//!
//! - A PLACE is what the window shows, named by its folder and its view: an ordinary photo list or a combined list
//!   rooted at that folder (even when both show the same photo), a front page of folder
//!   cards (its folder), or the Library on a folder (its folder, Folder or Timeline, and in Timeline its level). With
//!   it the place keeps where the person was in it: the photo shown, the front page's scroll place. An explicitly
//!   opened empty folder has a place on the side of the Photo | Library switch that shows, even without a list.
//! - THE CHAIN ([`FrontNav`]): every place in the order visited, and which one is shown. It is filled by LOOKING at the
//!   window once a tick ([`look_at_window`], the frame tick, just before the front page's own tick), never by each way of
//!   getting somewhere, so every way counts the same: a click on a folder in the title bar's row or its menus, the
//!   Folders panel, a drop, a front page card, "Show all in photo view" and "Show all in library", the Photo | Library
//!   switch and the Library button, a photo opened from the Library, the Library on a folder above, the Library's
//!   Folder | Timeline switch and its levels. A new place drops every place ahead of the shown one (Forward is gone
//!   after a new step from the middle, as in a browser). Stepping through photos changes only the photo the shown
//!   place keeps: the arrow keys never make a step and never clear the chain (NV4, 3a).
//! - BACK AND FORWARD ([`FrontNav::go`]): the window goes to the place before or after the shown one by the plainest
//!   way that reaches it (`folder_opening::wire_front`); the next place seen is taken as that place (`going`), so
//!   Back after Back walks the chain. The place comes back AS IT WAS: its photo, and a front page at its scroll place
//!   (its page kept, `front_page_view`'s KEPT FOR BACK): only a scroll a landing of that very request accepts is handed
//!   to the page ([`State::land`]). While the Library shows, what lies under it (the photo view or the front page,
//!   [`State::under`]) is shown again by the title bar's switch only when it IS that place (the photo it kept; a front
//!   page is then put back at its scroll place); else that place is opened exactly and the photo view shown once it has
//!   landed ([`Trip::photo_view`]), never the photo that happened to be under the Library.
//! - A FOLDER THAT IS GONE (the owner, 3 December 2026, message 780: "Back opens that place, shows that the folder is
//!   gone, and you press Back again"): a place whose folder was deleted or went away while the person was elsewhere is
//!   still opened, on that folder ([`open_target`]), and shows what Falcon shows for a folder it cannot read: on the
//!   photo side the empty view "Couldn't read this folder"; a Library place, the Library on that folder with the outline
//!   folder with an x and the same words (`roll_view::root_unreadable`; the owner, message 786). It stays in the chain;
//!   the next Back goes on to the place before it. A missing photo opens the visited folder
//!   normally, for both ordinary and combined lists. The landing replaces just that entry,
//!   even if the folder appears identical to the one the person left.
//! - While an open is on its way nothing is looked at: the window then still shows the place being left.
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use i_slint_core::properties::PropertyTracker;

/// The most places the chain keeps (the oldest go first). A place is a few paths; a kept front page holds its cards.
pub(crate) const MOST: usize = 100;

/// What a place shows of its folder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum View {
    /// The photo view of just this folder.
    Photo,
    /// The photo view of a list that includes this folder's descendants.
    Combined,
    /// The folder's front page of folder cards.
    Front,
    /// The Library on the folder: Timeline or Folder, and Timeline's level (0 in Folder).
    Library { timeline: bool, level: i32 },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Place {
    pub(crate) folder: PathBuf,
    pub(crate) view: View,
    /// The photo shown (the photo view), kept as the person steps through photos.
    pub(crate) photo: Option<PathBuf>,
    /// The front page's scroll place (px down from its top, `front-enter`'s number).
    pub(crate) scroll: f32,
}

impl Place {
    pub(crate) fn photo(folder: &Path, photo: Option<&Path>) -> Self {
        Self { folder: folder.to_owned(), view: View::Photo, photo: photo.map(Path::to_owned), scroll: 0.0 }
    }
    pub(crate) fn front(folder: &Path, scroll: f32) -> Self {
        Self { folder: folder.to_owned(), view: View::Front, photo: None, scroll }
    }
    pub(crate) fn library(folder: &Path, timeline: bool, level: i32) -> Self {
        let level = if timeline { level } else { 0 };
        Self { folder: folder.to_owned(), view: View::Library { timeline, level }, photo: None, scroll: 0.0 }
    }
    /// The same place: its folder and its view (where in it the person was is not part of it).
    fn same(&self, other: &Place) -> bool {
        self.view == other.view && self.folder == other.folder
    }
    /// A combined visit requires both its own root and the exact photo. A single folder can return
    /// as a front page or empty if its contents changed. The Library settles after its order arrives.
    fn reached_by(&self, seen: &Place) -> bool {
        if self.view == View::Combined || seen.view == View::Combined {
            return self.shown_by(seen);
        }
        let library = |v: View| matches!(v, View::Library { .. });
        (self.folder == seen.folder && library(self.view) == library(seen.view))
            || (self.view == View::Photo && seen.view == View::Photo && self.photo.is_some() && self.photo == seen.photo)
    }
    /// What the switch would show (`under`, the photo side under the Library) is this place as it was left: its folder
    /// and view, and in the photo view the photo it kept.
    pub(crate) fn shown_by(&self, under: &Place) -> bool {
        self.same(under) && self.photo == under.photo
    }
    /// Its name in the tooltip ("Back to 2026"): its folder's own name.
    pub(crate) fn name(&self) -> Cow<'_, str> {
        crate::identity::folder_own_name(&self.folder)
    }
}

/// The chain of places, the oldest first, and the one shown.
#[derive(Clone, Default)]
pub(crate) struct FrontNav {
    places: Vec<Place>,
    at: usize,
    /// The place a Back or Forward is on its way to.
    going: Option<usize>,
    /// The requested photo has landed. The old list remains visible during a same-folder reopen,
    /// so seeing that photo alone cannot distinguish an arrival from a tick while it is still opening.
    photo_landed: bool,
}

impl FrontNav {
    /// What the window shows now. True when the chain or the place shown changed (its tooltips and buttons then
    /// change); where the person is inside the shown place is kept without a change.
    pub(crate) fn see(&mut self, now: Place) -> bool {
        if self.places.is_empty() {
            self.places.push(now);
            self.at = 0;
            self.going = None;
            return true;
        }
        // A fresh ordinary open can resolve to the very folder we left.
        let reached = self.going.filter(|&i| self.places.get(i).is_some_and(|p| p.reached_by(&now)));
        let reopened = std::mem::take(&mut self.photo_landed) && now.photo.is_some()
            && reached.is_some_and(|i| self.places[i].photo == now.photo);
        if !reopened && self.places[self.at].same(&now) {
            let place = &mut self.places[self.at];
            place.photo = now.photo;
            place.scroll = now.scroll;
            return false;
        }
        if reached.is_some() && matches!(now.view, View::Library { .. }) && crate::roll_open::above_order_pending(&now.folder) {
            // The higher folder is already named, but the roll has yet to apply the trip's saved mode and level.
            // Keep the trip pending so that the settled view takes its place in the chain and Forward survives.
            return false;
        }
        self.going = None;
        match reached {
            Some(i) => {
                self.places[i] = now;
                self.at = i;
            }
            None => {
                self.places.truncate(self.at + 1);
                self.places.push(now);
                if self.places.len() > MOST {
                    self.places.remove(0);
                }
                self.at = self.places.len() - 1;
            }
        }
        true
    }

    /// The place Back (`forward` false) or Forward goes to, marked as the one on its way.
    pub(crate) fn go(&mut self, forward: bool) -> Option<Place> {
        let i = if forward { self.at + 1 } else { self.at.checked_sub(1)? };
        let place = self.places.get(i)?.clone();
        self.going = Some(i);
        self.photo_landed = false;
        Some(place)
    }

    /// The place shown now.
    pub(crate) fn here(&self) -> Option<&Place> {
        self.places.get(self.at)
    }

    pub(crate) fn can_back(&self) -> bool {
        self.at > 0
    }

    pub(crate) fn can_forward(&self) -> bool {
        self.at + 1 < self.places.len()
    }

    /// Where Back goes ("" for nowhere).
    pub(crate) fn label(&self) -> Cow<'_, str> {
        self.at.checked_sub(1).and_then(|i| self.places.get(i)).map_or("".into(), Place::name)
    }

    /// Where Forward goes ("" for nowhere).
    pub(crate) fn forward_label(&self) -> Cow<'_, str> {
        self.places.get(self.at + 1).map_or("".into(), Place::name)
    }

    /// The folders of the front pages in the chain, the oldest first (the front page keeps those pages for Back and
    /// Forward).
    pub(crate) fn folders(&self) -> impl Iterator<Item = &Path> {
        self.places.iter().filter(|p| p.view == View::Front).map(|p| p.folder.as_path())
    }

}

/// What a Back or Forward carries into its open: a front page's scroll place to put the page back at, whether the
/// photo view is shown once the open has landed (asked while the Library shows: an ordinary open leaves the Library
/// shown, on the folder opened), and the place's folder (opened even when it is gone: [`open_target`]).
#[derive(Clone, Default)]
pub(crate) struct Trip {
    pub(crate) restore: Option<f32>,
    pub(crate) photo_view: bool,
    pub(crate) folder: Option<PathBuf>,
    /// A combined visit whose saved file was missing. Only this open may replace that history entry.
    pub(crate) combined_index: Option<usize>,
    /// The worker found the ordinary visit's folder but its photo was gone.
    pub(crate) missing_photo: bool,
}

/// THE TARGET OF AN OPEN (`folder_opening`'s open worker, off the interface thread): the folder and the photo to
/// select, as any open resolves them (`resolve_existing_target`). A Back or Forward (`trip` with its place's folder)
/// whose target is gone because THE PLACE'S FOLDER is gone opens that folder anyway: its listing then fails, and the
/// window shows the empty view of a folder that cannot be read (the owner's message 780). Only a
/// history request may fall back to the saved folder when the file itself is gone.
pub(crate) fn open_target(path: &Path, trip: Option<&mut Trip>) -> std::io::Result<(PathBuf, Option<String>)> {
    let gone = |e: &std::io::Error| matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory);
    crate::support::resolve_existing_target(path).or_else(|error| {
        let Some(trip) = trip.filter(|_| gone(&error)) else { return Err(error) };
        let Some(folder) = trip.folder.as_deref() else { return Err(error) };
        match std::fs::metadata(folder) {
            Ok(meta) if meta.is_dir() && path.parent() == Some(folder) => {
                trip.missing_photo = true;
                Ok((std::path::absolute(folder)?, None))
            }
            Err(e) if gone(&e) => Ok((std::path::absolute(folder)?, None)),
            _ => Err(error),
        }
    })
}

/// What the tick does after its look ([`look_at_window`]), once nothing of the tick is borrowed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Next {
    /// The photo view shown: a Back or Forward asked while the Library showed has landed.
    PhotoView,
}

struct EmptyOpen {
    folder: PathBuf,
    /// Track the view properties only while an empty folder is open. At rest there is no place to build or compare.
    view: Pin<Box<PropertyTracker>>,
}

/// Window-owned state. Only a landing of the request that asked can hand its scroll place to the page.
#[derive(Default)]
pub(crate) struct State {
    pub(crate) history: FrontNav,
    pending: Option<(u64, f32)>,
    restored: Option<f32>,
    /// The request whose landing shows the photo view ([`Trip::photo_view`]), and that landing, once it came.
    photo_view: Option<u64>,
    show_photo_view: bool,
    /// Only the requested photo's own landing can confirm a return within the same folder.
    photo_return: Option<u64>,
    folder_return: Option<(u64, usize)>,
    folder_landed: Option<usize>,
    /// The photo side's place as the last look saw it: what the title bar's switch shows while the Library is up.
    pub(crate) under: Option<Place>,
    /// A successful explicit empty open has a place in history without an open photo list, page or roll.
    empty_open: Option<EmptyOpen>,
}

impl State {
    /// Keep the destination on the replacement itself. A refused, cancelled or superseded
    /// request cannot consume Forward when that same folder is opened later by hand.
    pub(super) fn defer_combined(state: &std::rc::Rc<std::cell::RefCell<Self>>, root: &Path, photo_view: bool)
        -> (impl FnOnce() + use<>, Trip) {
        let state = state.clone();
        let index = state.borrow_mut().history.going.take();
        let trip = Trip { photo_view, folder: Some(root.to_owned()), combined_index: index, ..Trip::default() };
        (move || state.borrow_mut().history.going = index, trip)
    }

    pub(crate) fn supersede(&mut self) {
        self.pending = None;
        self.photo_view = None;
        self.photo_return = None;
        self.folder_return = None;
        self.folder_landed = None;
        self.history.photo_landed = false;
    }

    /// Stay and a failed replacement have no destination. A newer Back or
    /// Forward, in contrast, already set its own destination before supersede.
    pub(super) fn cancel_open(&mut self) {
        self.supersede();
        self.history.going = None;
    }

    /// The chain and what waits, emptied (the tests: a chain that no longer holds a kept page).
    #[cfg(test)]
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn resolved(&mut self, id: u64, trip: Trip) {
        let replacement = if trip.missing_photo { self.history.going.take() } else { trip.combined_index };
        self.folder_return = replacement.map(|i| (id, i));
        self.pending = trip.restore.map(|scroll| (id, scroll));
        self.photo_view = trip.photo_view.then_some(id);
        self.photo_return = self.history.going.and_then(|i| self.history.places.get(i))
            .filter(|to| to.photo.is_some() && trip.folder.as_ref() == Some(&to.folder))
            .map(|_| id);
    }

    pub(crate) fn land(&mut self, id: u64, front_page: bool) {
        if let Some((_, i)) = self.folder_return.take_if(|(request, _)| *request == id) {
            self.folder_landed = Some(i);
        }
        if self.photo_return.take_if(|request| *request == id).is_some() {
            self.history.photo_landed = !front_page;
        }
        if self.photo_view.take_if(|request| *request == id).is_some() {
            self.show_photo_view = true;
        }
        if let Some((_, scroll)) = self.pending.take_if(|(request, _)| *request == id) {
            self.restored = Some(scroll).filter(|_| front_page);
        } else if !front_page {
            self.restored = None;
        }
    }

    /// Rereading the same empty folder keeps its place. A passive listing alone cannot introduce an empty visit.
    pub(super) fn remember_empty(&mut self, folder: &Path, empty: bool, explicit: bool) {
        if empty && explicit {
            self.empty_open = Some(EmptyOpen { folder: folder.to_owned(), view: Box::pin(PropertyTracker::default()) });
        } else if !empty || self.empty_folder() != Some(folder) {
            self.empty_open = None;
        }
    }

    pub(super) fn empty_folder(&self) -> Option<&Path> {
        self.empty_open.as_ref().map(|empty| empty.folder.as_path())
    }

    pub(super) fn shows_under(&self, to: &Place) -> bool {
        if let Some(under) = &self.under {
            return to.shown_by(under);
        }
        to.view == View::Photo && to.photo.is_none() && self.empty_folder() == Some(&to.folder)
    }

    fn empty_place(&self, app: &crate::ui::MainWindow) -> Option<Place> {
        let empty = self.empty_open.as_ref()?;
        let watch = empty.view.as_ref();
        if !watch.is_dirty() { return None; }
        let folder = empty.folder.as_path();
        if self.history.going.and_then(|i| self.history.places.get(i))
            .is_some_and(|to| to.folder == folder && matches!(to.view, View::Library { .. }))
            && app.get_library_mounted() {
            // This Library has no roll to pick up the requested mode and level.
            crate::roll_view::apply_cut_for(app, folder);
        }
        let view = watch.evaluate_as_dependency_root(|| {
            if !app.get_library_mounted() { return View::Photo; }
            let timeline = app.get_roll_timeline();
            View::Library { timeline, level: if timeline { app.get_roll_timeline_level() } else { 0 } }
        });
        Some(Place { folder: folder.to_owned(), view, photo: None, scroll: 0.0 })
    }

    /// The interface takes this once when it installs the returned page's scrollable content.
    pub(crate) fn take_restored_scroll(&mut self) -> Option<f32> {
        self.restored.take()
    }

    /// The front page under the Library is the place Back or Forward asked for: shown again by the switch, it is put
    /// back at the place's scroll (the page's tick takes it as it takes a returned page's, `front_page_view::tick`).
    pub(crate) fn restore_shown(&mut self, scroll: f32) {
        self.pending = None;
        self.restored = Some(scroll);
    }
}

/// The place the window shows, from what it shows: the Library (`library`: its folder), else the photo side
/// ([`photo_side`]). `None` when there is no open list, page or roll. A successful empty landing is kept separately.
pub(crate) fn place_now(
    app: &crate::ui::MainWindow, open: Option<&Path>, library: Option<&Path>, whole: bool, photo: Option<&Path>,
) -> Option<Place> {
    if app.get_library_mounted() {
        return library.map(|f| Place::library(f, app.get_roll_timeline(), app.get_roll_timeline_level()));
    }
    photo_side(app, open, library, whole, photo)
}

/// The photo side's place (shown, or under the Library): a front page (its folder accepted: the window's
/// `front-page-open` is that while the photo side shows) or the photo view of the open folder's list (`open`; `library`
/// instead while the photo view holds a list the Library opened, `whole`).
pub(crate) fn photo_side(
    app: &crate::ui::MainWindow, open: Option<&Path>, library: Option<&Path>, whole: bool, photo: Option<&Path>,
) -> Option<Place> {
    let open = open?;
    if !app.get_front_page_folder().is_empty() {
        return Some(Place::front(open, -app.get_front_scroll_y()));
    }
    if whole {
        return Some(Place { folder: library?.to_owned(), view: View::Combined, photo: photo.map(Path::to_owned), scroll: 0.0 });
    }
    Some(Place::photo(open, photo))
}

/// Once a tick, before the title bar's row is decided and the front page's own tick: what the window shows goes into
/// the chain, and the title bar's control is told when the chain changed; `under` is the photo side's place (what the
/// switch shows while the Library is up). Nothing is looked at while an open is on its way (`in_flight`). Returns what
/// the caller does once nothing of the tick is borrowed: the photo view shown, once a Back or Forward asked while the
/// Library showed has landed.
pub(crate) fn look_at_window(
    app: &crate::ui::MainWindow, state: &std::cell::RefCell<State>, in_flight: bool, now: Option<Place>, under: Option<Place>,
) -> Option<Next> {
    let changed = {
        let mut state = state.borrow_mut();
        state.under = under;
        if in_flight {
            return None;
        }
        if std::mem::take(&mut state.show_photo_view) && app.get_library_mounted() {
            return Some(Next::PhotoView);
        }
        let now = now.or_else(|| state.empty_place(app));
        if let Some(i) = state.folder_landed.take() {
            // The same folder may still be on screen throughout a reopen. Wait for this
            // request's actual landing. An unreadable root has no live folder or page.
            let place = state.history.places.get_mut(i)?;
            *place = now.unwrap_or_else(|| Place::photo(&place.folder, None));
            state.history.at = i;
            true
        } else {
            state.history.see(now?)
        }
    };
    if changed {
        publish(app, &state.borrow().history);
    }
    None
}

/// The title bar's control (always shown): its two halves usable, and where each goes (the tooltips).
pub(crate) fn publish(app: &crate::ui::MainWindow, history: &FrontNav) {
    app.set_nav_back_on(history.can_back());
    app.set_nav_forward_on(history.can_forward());
    app.set_nav_back_label(history.label().as_ref().into());
    app.set_nav_forward_label(history.forward_label().as_ref().into());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(f: &str, p: &str) -> Place {
        Place::photo(Path::new(f), Some(&Path::new(f).join(p)))
    }

    /// A CHAIN OF THREE PLACES, BACK, BACK, FORWARD, and a new step from the middle drops what was ahead.
    /// FALSIFIER: `see` without its `truncate` (Forward would still lead to the dropped place).
    #[test]
    fn front_nav_a_chain_of_three_back_back_forward_then_a_new_step_drops_forward() {
        let mut nav = FrontNav::default();
        assert!(nav.see(Place::front(Path::new("2026"), 17.25)));
        assert!(!nav.can_back() && !nav.can_forward(), "nothing came before: both halves dimmed");
        nav.see(Place::front(Path::new("2026/event"), -2.5));
        nav.see(photo("2026/event/a", "1.jpg"));
        assert!(nav.can_back() && !nav.can_forward());
        assert_eq!(nav.label(), "event");
        // Stepping through photos: the same place, its photo kept.
        assert!(!nav.see(photo("2026/event/a", "2.jpg")));
        let back = nav.go(false).unwrap();
        assert_eq!(back, Place::front(Path::new("2026/event"), -2.5));
        nav.see(back);
        assert_eq!((nav.label().as_ref(), nav.forward_label().as_ref()), ("2026", "a"));
        let back = nav.go(false).unwrap();
        assert_eq!(back.scroll, 17.25);
        nav.see(back);
        assert!(!nav.can_back() && nav.can_forward());
        let fwd = nav.go(true).unwrap();
        nav.see(fwd);
        assert!(nav.can_back() && nav.can_forward());
        let fwd = nav.go(true).unwrap();
        assert_eq!(fwd.photo.as_deref(), Some(Path::new("2026/event/a/2.jpg")), "Forward returns to the photo left");
        nav.see(fwd);
        assert!(!nav.can_forward());
        let back = nav.go(false).unwrap();
        nav.see(back);
        nav.see(Place::library(Path::new("2026/event"), false, 3));
        assert!(!nav.can_forward(), "a new step from the middle: nothing ahead");
        assert_eq!(nav.label(), "event");
    }

    /// The Library's levels and its Folder | Timeline switch are places; a Back whose place is reached in another list
    /// (the photo it kept) is taken as that place. FALSIFIER: `reached_by` as `same` alone.
    #[test]
    fn front_nav_levels_are_places_and_a_photo_reached_in_its_own_folder_is_the_place() {
        let mut nav = FrontNav::default();
        nav.see(Place::library(Path::new("y"), true, 1));
        nav.see(Place::library(Path::new("y"), true, 3));
        assert!(nav.can_back());
        assert_eq!(Place::library(Path::new("y"), false, 3), Place::library(Path::new("y"), false, 0), "Folder has no level");
        let mut nav = FrontNav::default();
        nav.see(photo("y", "a/1.jpg"));
        nav.see(photo("z", "2.jpg"));
        nav.go(false);
        nav.see(photo("y/a", "1.jpg"));
        assert!(!nav.can_back() && nav.can_forward(), "Back reached its photo: {:?}", nav.here());
    }

    #[test]
    fn front_nav_only_an_accepted_request_restores_a_scroll() {
        let mut state = State::default();
        state.resolved(1, Trip { restore: Some(8.5), ..Trip::default() });
        state.land(0, false);
        state.land(1, true);
        assert_eq!(state.take_restored_scroll(), Some(8.5), "another request's landing leaves it waiting");
        assert_eq!(state.take_restored_scroll(), None);
        state.resolved(3, Trip { restore: Some(80.), ..Trip::default() });
        state.supersede();
        state.land(3, true);
        assert_eq!(state.take_restored_scroll(), None, "a superseded open restores nothing");
        state.resolved(4, Trip::default());
        state.land(4, true);
        assert_eq!(state.take_restored_scroll(), None);
    }
}

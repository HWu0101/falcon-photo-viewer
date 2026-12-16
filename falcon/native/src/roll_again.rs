//! A FRESH WALK OF THE SAME ROLL THAT KEEPS THE PERSON'S PLACE. The Library's export (`library_export.rs`) uses it
//! when the current walk cannot take in the result, for example when a folder it already holds gains files. The
//! roll's session ends and a new one walks the same top folder. The new walk numbers its folders anew, so it
//! carries the person’s place by photo identity (folder path and name, or folder identity and name):
//!
//! - **The place** (the owner's standing rule, "keep the person's place"): the photo the roll was anchored on (the
//!   outlined photo while its tile is in view, else the first tile in view: `RollSnapshot::anchor_for`, the roll's own
//!   anchor) stands at the same distance below the roll's upper edge at every new snapshot once its folder has arrived
//!   (`roll_stand::again`); while its folder has not arrived the roll stays where it is. The person's own move drops it,
//!   as it drops every target.
//! - **The outline**: the outlined photo, found again when its folder arrives (the anchor itself when it is the outlined
//!   photo).
//! - **The choice**: the window keeps its selection through the walk. When the walk finishes, it can establish
//!   which of the previously shown selections were removed. Unread or filtered photos keep their choice.
//!
//! What is carried belongs to the walked folder: a new session of another folder (one opened between the end of the
//! old session and the start of the new) drops it. If its drive is away, the empty
//! Library keeps the carry until it can show the returning folder in the requested order.
use super::*;
use crate::{head_service::PhotoKey, library_open::ReturnPoint};

/// What [`RollView::walk_again`] carries from the ended session to the new one.
pub(super) struct Again {
    /// The folder walked again (the ended session's top folder).
    root: Rc<Path>,
    /// The anchor's photo and its distance below the roll's upper edge.
    place: Option<(ReturnPoint, f64)>,
    /// The outlined photo when it is not the anchor.
    outline: Option<ReturnPoint>,
    /// The outlined photo is the anchor.
    aimed: bool,
    choice: Vec<choice::Photo>,
    volume_refresh: bool,
}

/// What a new session still waits to find of the old one ([`Session::again`]).
#[derive(Default)]
pub(super) struct Pending {
    outline: Option<ReturnPoint>,
    choice: Vec<choice::Photo>,
    volume_refresh: bool,
    // A return walk with failed listings can show part of the choice. Keep the
    // missing identities for the next drive check unless the person edits the choice.
    restored_revision: Option<u64>,
}

impl Again {
    fn capture(s: &mut Session, shown: &Arc<RollSnapshot>, top: f64, view: f64,
        monitor: Option<&crate::roll_volumes::Monitor>, volume_refresh: bool) -> Self {
        let point = |photo: PhotoKey| Some(ReturnPoint { snapshot: shown.clone(), photo, rank: *shown.order.ranks.get(&photo)? });
        let outlined = s.current.photo(shown);
        let mut anchor = shown.anchor_for(top, view - BAR_REACH, outlined, None);
        let top_gone = monitor.is_some_and(|m| m.top_excluded());
        if let Some(report) = monitor.filter(|_| !top_gone).and_then(|m| m.availability()) {
            let survives = |photo: PhotoKey| !report.unavailable.values().any(|ids| ids.binary_search(&photo.folder).is_ok());
            if let Some(lost) = anchor.filter(|a| !survives(a.photo)) {
                anchor = shown.layout.rows_in(top..top + view - BAR_REACH).iter()
                    .flat_map(|row| shown.photo_range(row.ranks.clone()))
                    .map(|rank| shown.order.photos[rank]).find(|&photo| survives(photo))
                    .and_then(|photo| Some(crate::roll_model::Anchor { photo, offset: shown.photo_rect(photo)?.y - top }));
                if anchor.is_none() {
                    let at = shown.order.ranks[&lost.photo];
                    anchor = shown.order.photos[at..].iter().chain(shown.order.photos[..at].iter().rev())
                        .copied().find(|&photo| survives(photo))
                        .map(|photo| crate::roll_model::Anchor { photo, offset: lost.offset });
                }
            }
        }
        // If the drive drops again before the returning walk finishes, its target,
        // separate outline or selection may still be waiting for their folders.
        let interrupted = volume_refresh && (shown.progress == Progress::Walking
            || (s.again.volume_refresh && shown.failed_folders > 0));
        let pending_place = if interrupted {
            std::mem::replace(&mut s.target, Target::Free).into_again_place(shown)
        } else { None };
        let waiting_for_aim = pending_place.is_some() && s.current == Current::Aimed;
        let place = pending_place.or_else(|| anchor.and_then(|a| Some((point(a.photo)?, a.offset))));
        let pending_outline = if interrupted { s.again.outline.take() } else { None };
        let aimed = pending_outline.is_none() && place.as_ref().is_some_and(|(p, _)| {
            waiting_for_aim || (Arc::ptr_eq(&p.snapshot, shown) && Some(p.photo) == outlined)
        });
        Self {
            root: s.root.clone(),
            place,
            outline: pending_outline.or_else(|| outlined.filter(|_| !aimed).and_then(point)),
            aimed,
            choice: if interrupted && !s.again.choice.is_empty()
                && s.again.restored_revision.is_none_or(|rev| rev == s.choice.revision()) {
                std::mem::take(&mut s.again.choice)
            } else { s.choice.photos() },
            volume_refresh,
        }
    }
}

impl RollView {
    /// Walk the same folder again. A walk made while the top folder is excluded has no
    /// place of its own: keep the original carry until a walk can actually list that folder.
    pub(crate) fn walk_again(&mut self, app: &MainWindow) {
        self.restart_walk(app, false);
    }

    pub(super) fn restart_walk(&mut self, app: &MainWindow, volume_refresh: bool) {
        #[cfg(test)]
        WALKS_AGAIN.with(|n| n.set(n.get() + 1));
        let top = self.pos(app) - TOP_PAD;
        let Some(s) = self.session.as_mut() else { return };
        let again = if let Some(mut held) = self.again.take() {
            held.volume_refresh |= volume_refresh;
            held
        } else {
            let Some(shown) = s.shown.clone() else { return };
            Again::capture(s, &shown, top, f64::from(app.get_roll_view_h()), self.monitor.as_ref(), volume_refresh)
        };
        crate::support::log_event("library: the roll's folder is walked again (its place kept)");
        // Mount identities outlive the walk's folder numbers. In particular an absent
        // tree has no new rows that could tell a fresh monitor which card to await.
        let monitor = self.monitor.take();
        self.end_session(app, volume_refresh);
        self.monitor = monitor;
        self.again = Some(again);
    }
}

impl Again {
    /// The first usable snapshot of the returning folder takes the old place, outline and choice.
    pub(super) fn apply(self, s: &mut Session) {
        if self.root != s.root {
            crate::support::log_event("library: a fresh walk's place, outline and choice dropped (the new roll is of another folder)");
            return;
        }
        if let Some((point, offset)) = self.place {
            s.target = roll_stand::again(point, offset, self.volume_refresh);
            s.restand = true;
            if self.aimed {
                s.current = crate::roll_keys::Current::Aimed;
            }
        }
        s.again = Pending { outline: self.outline, choice: self.choice, volume_refresh: self.volume_refresh, restored_revision: None };
    }
}

impl Session {
    /// A second disconnect can leave the returning walk empty before its drive notice arrives.
    pub(super) fn abandon_empty_return(&mut self) {
        if self.again.volume_refresh && self.shown.as_ref().is_none_or(|s| s.order.photos.is_empty()) {
            self.again = Pending::default();
            self.target = Target::Top;
            self.current = Current::First;
        }
    }

    /// A row's stand-in for a walk still running: the choice is let go and held as a fresh walk holds it until its walk
    /// has finished.
    #[cfg(test)]
    pub(super) fn hold_choice_for_rows(&mut self) {
        self.again.choice = self.choice.photos();
        self.choice.clear();
    }
    /// A fresh walk's choice is still to be chosen again (the Review panel's Selected tab stays meanwhile).
    pub(super) fn choice_pending(&self) -> bool {
        !self.again.choice.is_empty() && self.again.restored_revision.is_none()
    }
    /// At each new snapshot of a fresh walk: the outlined photo once its folder has arrived (or not, when it has left
    /// the roll), and the choice once the walk has finished.
    pub(super) fn settle_again(&mut self, snapshot: &RollSnapshot) {
        let failed_return = self.again.volume_refresh && snapshot.failed_folders > 0;
        if let Some(point) = &self.again.outline {
            match roll_stand::find_again(point, snapshot) {
                Some(Some(photo)) => {
                    self.current = crate::roll_keys::Current::Photo(photo);
                    self.again.outline = None;
                }
                Some(None) if !failed_return => self.again.outline = None,
                _ => {}
            }
        }
        if self.choice.is_shared() {
            if self.choice_pending() && snapshot.progress == Progress::Finished {
                self.choice.finish_shared_walk(snapshot, &std::mem::take(&mut self.again.choice), self.again.volume_refresh);
            }
        } else if self.choice_pending() && snapshot.progress != Progress::Walking {
            let count = self.choice.restore(snapshot, &self.again.choice);
            if failed_return && count < self.again.choice.len() {
                self.again.restored_revision = Some(self.choice.revision());
            } else {
                self.again.choice = Vec::new();
            }
        }
    }
}

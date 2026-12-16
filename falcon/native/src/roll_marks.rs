//! MARKING IN THE ROLL (stage 5, part A): the roll's side of a mark, as the photo view on one folder marks a photo
//! (THE REFERENCE: its grid tile `GridThumb`, its keys, its Undo). The action and its history are
//! `library_marks.rs`; nothing here writes review data except through it. Only while the Library is shown.
//!
//! - **The keys** ([`mark_key`]): the key ladder hands the Library's plain printable keys to `key-typed`, and
//!   `main.rs`'s printable-key handler, after the reference's own binding lookup, held-key rule
//!   (`support::key_repeat_ignored`) and gates, calls this for the five mark actions (the rating keys, the flag, the
//!   reject and the unmark keys) and nothing else. With a selection they act on the chosen photos by the reference's
//!   bulk rules (`roll_choice::group_mark`); without one they mark the roll's CURRENT photo (the blue outline), as the
//!   reference's keys mark its current photo; the rating key's same-key-clear setting is read through the reference's
//!   `support::same_key_clear_target`. On Months and Years (cards, no tiles) they do nothing and say nothing (P14).
//!   When the outlined tile is not wholly in view (between the upper and the lower padding), the key brings it into
//!   view as an arrow key does and does NOT mark; the next press marks (P15: the reference never marks a photo the
//!   person is not looking at).
//! - **The corner badges** ([`wire`]): the hover overlay (`roll.slint`) draws `GridThumb`'s two corner badges on the
//!   hovered tile; a click on one (press and release on the same badge of the same photo, as the grid's badge needs
//!   both on itself) says which (`roll-mark-badge`) and marks the PRESSED tile's photo, captured at the press, without
//!   moving the outline and without opening it (the reference's badge takes the click over the tile's jump).
//! - **The badge in the next frame** ([`RollView::marked`]): from the receipts, the same writes the roll makes
//!   for a photo view edit (`RollView::wire_review`): the folder record's marks byte, the opening engine's revised
//!   marks and the picture's ONE instance (`Picture::edit_marks`, a partial redraw: no re-layout, no new order), and
//!   the order worker is told (its prepared Timeline covers follow the marks). In Rating sort the photo keeps its
//!   place until the next sort or listing refresh, as after a photo view edit.
//! - **Undo's place** ([`RollView::focus`]): Undo or Redo of ONE photo's mark moves the outline to it and the roll
//!   just enough to show it, as an arrow key does (P4); on Months and Years the outline moves and nothing else.
use super::*;
use crate::{
    head_service::PhotoKey,
    identity::FolderIx,
    library_marks::{self, Marked},
    library_saving::LibraryMark,
    review_store::Review,
    roll_model::MarkSelection,
};
use slint::ComponentHandle;
use std::cell::RefCell;

/// What a key, corner badge or menu asks for. The Mac Library bar supplies the direction it displayed
/// and clears silently when there is nothing to clear. Keys and tile menus keep their toggle rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(target_os = "macos", test)), expect(dead_code, reason = "only the Mac menu bar constructs the Bar variants"))]
pub(crate) enum Ask {
    /// A rating key (0 clears).
    Rate(i32),
    Flag,
    Reject,
    Unmark,
    BarFlag(bool),
    BarReject(bool),
    BarClearRating,
    BarUnmark,
}

impl Ask {
    /// The reference's five mark actions, by their keymap names; any other action is not a mark.
    pub(crate) fn of_action(action: &str) -> Option<Self> {
        Some(match action {
            "rate0" => Self::Rate(0),
            "rate1" => Self::Rate(1),
            "rate2" => Self::Rate(2),
            "rate3" => Self::Rate(3),
            "rate4" => Self::Rate(4),
            "rate5" => Self::Rate(5),
            "flag" => Self::Flag,
            "reject" => Self::Reject,
            "unflag" => Self::Unmark,
            _ => return None,
        })
    }
    /// The marks for a photo whose roll bits are `bits` (the reference toggles from what the photo shows), and the
    /// photo view's verb family for the action.
    pub(crate) fn marks(self, bits: u8, same_key_clear: bool) -> (Vec<LibraryMark>, &'static str) {
        match self {
            // `on_key_typed`'s rating arm: the pressed key, or 0 by the same-key-clear rule; "rate0" sets 0.
            Self::Rate(0) | Self::BarClearRating => (vec![LibraryMark::Rating(0)], "Rating"),
            Self::Rate(n) => (vec![LibraryMark::Rating(crate::support::same_key_clear_target(n, i32::from(bits & 7), same_key_clear))], "Rating"),
            Self::Flag => (vec![LibraryMark::Flag(bits & 8 == 0)], "Flag"),
            Self::Reject => (vec![LibraryMark::Reject(bits & 16 == 0)], "Reject"),
            Self::BarFlag(set) => (vec![LibraryMark::Flag(set)], "Flag"),
            Self::BarReject(set) => (vec![LibraryMark::Reject(set)], "Reject"),
            Self::Unmark | Self::BarUnmark => (vec![LibraryMark::Flag(false), LibraryMark::Reject(false)], "Clear"),
        }
    }
}

impl RollView {
    /// The shown snapshot (the one the picture is drawn from, kept while the roll is parked).
    pub(crate) fn shown_snapshot(&self) -> Option<Arc<RollSnapshot>> {
        self.session.as_ref()?.shown.clone()
    }
    /// Show all can install the photo list without ever drawing the Library. Use the list the
    /// opening engine kept in that case, even after the temporary unshown walk ends. A pending
    /// open already has a source, but its photos are not on screen until the window is accepted.
    fn mark_snapshot(&self) -> Option<Arc<RollSnapshot>> {
        self.shown_snapshot().or_else(|| {
            if !crate::library_open::library_installed() { return None; }
            let session = crate::library_open::session()?;
            let open = session.try_borrow().ok()?;
            open.installed_session()?;
            open.held_list()
        })
    }
    /// The snapshot's folder of a review folder (`None`: not in the roll).
    pub(crate) fn locate(&self, folder: FolderIx) -> Option<u32> {
        self.session.as_ref()?.model.review_folder(folder).map(|(ix, _)| ix)
    }
    /// A photo of the shown snapshot by its folder and name.
    pub(crate) fn locate_photo(&self, folder: FolderIx, name: &str) -> Option<(Arc<RollSnapshot>, PhotoKey)> {
        let snapshot = self.shown_snapshot()?;
        let ix = self.locate(folder)?;
        let row = snapshot.folders.get(&ix)?.record.named_row(name)?;
        Some((snapshot, PhotoKey { folder: ix, row }))
    }
    /// The photo a mark key or a turn key acts on: the outlined photo of the shown snapshot, when its tile is wholly in
    /// view. Not in view: the roll is brought to it, just enough (P15), and there is nothing to mark or turn. Months and
    /// Years: nothing (P14).
    pub(super) fn key_target(&mut self, app: &MainWindow) -> Option<MarkSelection> {
        let (snapshot, rank, in_view) = self.outline(app)?;
        if !in_view {
            self.moved_to(app, &snapshot, rank);
            return None;
        }
        let photo = snapshot.file_photos().nth(rank)?;
        Some(photo.for_mark())
    }
    /// The outlined photo whether or not its tile is in view, for an act that changes nothing in the photo (Copy: the
    /// owner, 13 December 2026, "for Ctrl+C, copy at once (option B)"). The roll is not moved. Months and Years: nothing.
    pub(super) fn outlined_target(&self, app: &MainWindow) -> Option<MarkSelection> {
        let (snapshot, rank, _) = self.outline(app)?;
        let photo = snapshot.file_photos().nth(rank)?;
        Some(photo.for_mark())
    }
    /// The outlined photo of the shown snapshot (never on the cards of Months and Years) by its rank, and whether its
    /// tile is wholly in view, between the upper and the lower padding ([`Self::key_target`]'s test). Reads only.
    pub(super) fn outline(&self, app: &MainWindow) -> Option<(Arc<RollSnapshot>, usize, bool)> {
        let s = self.session.as_ref()?;
        let snapshot = s.shown.clone()?;
        if snapshot.cards() {
            return None;
        }
        let rank = s.current.rank(&snapshot)?;
        let key = snapshot.order.photos[rank];
        let end = crate::roll_view::end_pad(app);
        let total = TOP_PAD + snapshot.layout.height() + end;
        let tile = snapshot.photo_rect(key)?;
        let in_view = roll_keys::just_enough(tile, self.pos(app), f64::from(app.get_roll_view_h()), total, end).is_none();
        Some((snapshot, rank, in_view))
    }
    /// The photo a corner badge acts on: the hovered tile's (never a card's).
    fn badge_target(&self, app: &MainWindow) -> Option<MarkSelection> {
        let snapshot = self.shown_snapshot().filter(|s| !s.cards())?;
        let key = self.hover.photo(app)?;
        let rank = *snapshot.order.ranks.get(&key)?;
        let photo = snapshot.file_photos().nth(rank)?;
        Some(photo.for_mark())
    }
    /// THE RECEIPTS' BADGES: each changed photo's marks byte in its folder record (the shown snapshot's and the
    /// model's newest, when they differ), the opening engine's revised marks, the picture's one instance, and the
    /// hover overlay's badges when it is the hovered photo. One frame is asked for; nothing is laid out again.
    pub(crate) fn marked(&mut self, app: &MainWindow, marked: &Marked) {
        #[cfg(any(target_os = "macos", test))]
        super::menu_bar::marks_changed(); // the menu bar works the chosen photos' facts out again (`roll_menubar.rs`)
        let changed = &marked.changed;
        let hovered = self.hover.photo(app);
        let Some(s) = self.session.as_mut() else { return };
        // The order worker's own records hear of the batch too, once per folder (R57 R12): its Timeline covers are
        // prepared from them (a cover now rejected is replaced when another photo of its month or year qualifies).
        let mut worker: Vec<(u32, Vec<(u32, u8)>)> = Vec::new();

        let mut count_edits = std::collections::BTreeMap::<_, Vec<_>>::new();
        for &(key, _, after, _) in changed {
            let Some(node) = marked.source().folders().get(&key.folder) else { continue };
            let bits = library_marks::badge_bits(after);
            let name = node.record.name(key.row as usize);
            node.record.edit_marks(name, bits);
            if let Some((ix, record)) = s.model.review_folder(node.record.folder) {
                if !std::ptr::eq(record, node.record.as_ref()) {
                    record.edit_marks(name, bits);
                }
                if let Some(row) = record.named_row(name) {
                    count_edits.entry((ix, record.listing_read)).or_default().push((row, bits));
                }
                if let Some(open) = crate::library_open::session() {
                    open.borrow().edit_revised_marks(ix, record, name, bits);
                }
                if let Some(row) = record.named_row(name) {
                    match worker.iter_mut().find(|(f, _)| *f == ix) {
                        Some((_, rows)) => rows.push((row, bits)),
                        None => worker.push((ix, vec![(row, bits)])),
                    }
                }
            }
            if let (Some(picture), Some(shown)) = (&mut s.picture, &s.shown) {
                if let Some(row) = shown.folders.get(&key.folder).filter(|n| n.record.folder == node.record.folder).and_then(|n| n.record.named_row(name)) {
                    picture.edit_marks(shown, PhotoKey { folder: key.folder, row }, bits);
                }
            }
            if hovered.is_some_and(|h| h.folder == key.folder && s.shown.as_ref().and_then(|shown| shown.folders.get(&h.folder))
                .is_some_and(|n| n.record.folder == node.record.folder && n.record.named_row(name) == Some(h.row))) {
                publish_hover_marks(app, bits);
            }
        }
        for (ix, rows) in worker {
            s.model.marks(ix, rows);
        }

        for ((ix, listing), values) in count_edits { s.model.local_review(&mut s.shown, ix, listing, crate::roll_model::REVIEW_MARKS, values); }
        if app.get_library_mounted() && !changed.is_empty() {
            app.window().request_redraw();
        }
    }
    /// P4: the outline goes to `key` and the roll moves just enough to show it, as an arrow key does; on Months and
    /// Years the outline moves and nothing else.
    pub(crate) fn focus(&mut self, app: &MainWindow, key: PhotoKey) {
        let Some(s) = self.session.as_mut() else { return };
        let Some(snapshot) = s.shown.clone() else { return };
        let Some(&rank) = snapshot.order.ranks.get(&key) else { return };
        s.current = roll_keys::Current::Photo(key);
        if snapshot.cards() {
            self.hover_current(app, self.hover.photo(app));
            if app.get_library_mounted() { app.window().request_redraw(); }
            return;
        }
        self.moved_to(app, &snapshot, rank);
    }
    /// The hovered tile's marks for the overlay's badges (`roll-hover-flag`, `-reject`, `-rating`).
    pub(super) fn hover_marks(&self, app: &MainWindow, snapshot: &RollSnapshot, photo: PhotoKey) {
        if let Some(node) = snapshot.folders.get(&photo.folder) {
            publish_hover_marks(app, node.record.marks(photo.row as usize));
        }
    }
}

fn publish_hover_marks(app: &MainWindow, bits: u8) {
    let (rating, flag, reject) = (i32::from(bits & 7), bits & 8 != 0, bits & 16 != 0);
    if app.get_roll_hover_rating() != rating { app.set_roll_hover_rating(rating); }
    if app.get_roll_hover_flag() != flag { app.set_roll_hover_flag(flag); }
    if app.get_roll_hover_reject() != reject { app.set_roll_hover_reject(reject); }
}

/// One marking action on one photo of the roll: through the manager (the roll's borrow released while it runs), the
/// badges from the receipts, the record in the one line of history, and P6's notice for a refused folder.
/// `same_key_clear`: a rating's same-key-clear rule (the keys and badges pass the person's setting; a star of the photo
/// menu's row passes true, as the reference's row does). The photo menu on a roll tile marks one photo here too
/// (`roll_menu.rs`), with the tile it captured bound to its listing.
pub(super) fn act(app: &MainWindow, roll: &Rc<RefCell<RollView>>, selection: &MarkSelection, ask: Ask, same_key_clear: bool,
    notices: &RefCell<Vec<NotifEntry>>) -> Option<Marked> {
    let photo = selection.photos().next()?;
    let bits = photo.node().record.marks(photo.key().row as usize);
    act_from(app, roll, selection, bits, ask, same_key_clear, notices)
}

/// [`act`] for a caller that already holds the value the person is looking at (`shown`: the marks byte a toggle starts
/// from). The photo menu on a roll tile passes the value its populate published (Codex review 61, C2): that value is
/// read through the saving manager when the tile's badge data is not read yet, where the record's own byte still
/// says 0, and a toggle from that 0 did the opposite of what the menu showed.
pub(super) fn act_from(app: &MainWindow, roll: &Rc<RefCell<RollView>>, selection: &MarkSelection, shown: u8, ask: Ask,
    same_key_clear: bool, notices: &RefCell<Vec<NotifEntry>>) -> Option<Marked> {
    let (marks, verb) = ask.marks(shown, same_key_clear);
    let marked = library_marks::apply(selection, &marks)?;
    roll.borrow_mut().marked(app, &marked);
    library_marks::record(&marked, verb, false);
    if let Some(words) = library_marks::refused_words(&marked.refused) {
        notices.borrow_mut().push(NotifEntry::warn(words, std::time::Instant::now()));
    }
    Some(marked)
}

/// A mark key in the Library (`main.rs`, the printable-key handler, after its binding lookup and gates).
pub(crate) fn mark_key(app: &MainWindow, roll: &Rc<RefCell<RollView>>, ask: Ask, notices: &RefCell<Vec<NotifEntry>>) -> Option<Marked> {
    // With a selection the key acts on the chosen photos, the reference's bulk rules (`roll_choice::group_mark`), asked
    // as `Asker::of_keys`: with the Review panel open over the Library, on Months and Years too (the owner, 24 November
    // 2026: "All"); with it closed, nothing there (an empty group).
    let asker = super::choice::Asker::of_keys(app);
    let group = roll.try_borrow_mut().ok()?.group_target(app, asker);
    if let Some(selection) = group {
        return super::choice::group_mark(app, roll, selection, ask, asker, notices);
    }
    let target = roll.try_borrow_mut().ok()?.key_target(app);
    act(app, roll, &target?, ask, app.get_same_key_clear(), notices)
}

/// Wires the hover overlay's corner badges (`roll-mark-badge`: 1 the flag badge, 2 the reject badge), once, where
/// the roll is made.
pub(crate) fn wire(app: &MainWindow, roll: &Rc<RefCell<RollView>>, notices: Rc<RefCell<Vec<NotifEntry>>>) {
    ROLL.with(|r| *r.borrow_mut() = Rc::downgrade(roll)); // part B: the photo view's handlers reach the roll here
    let (aw, roll) = (app.as_weak(), roll.clone());
    // R57 R2: the press captures the pressed tile (bound to the snapshot it was pressed on) with the badge's kind and the
    // photo's folder and review name; the release marks it only when the same kind's badge of the same photo is under
    // the pointer. Any other release, and a cancel, drop the capture.
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    let pressed: RefCell<Option<(i32, MarkSelection, (FolderIx, String))>> = RefCell::new(None);
    app.on_roll_mark_badge(move |which| {
        let Some(app) = aw.upgrade() else { return };
        let target = roll.try_borrow().ok().and_then(|view| view.badge_target(&app));
        if which < 0 {
            *pressed.borrow_mut() = target.and_then(|t| badge_photo(&t).map(|who| (-which, t, who)));
            return;
        }
        let Some((kind, selection, who)) = pressed.borrow_mut().take() else { return };
        let ask = match which { 1 => Ask::Flag, 2 => Ask::Reject, _ => return };
        if kind != which || target.as_ref().and_then(badge_photo).as_ref() != Some(&who) { return; }
        act(&app, &roll, &selection, ask, app.get_same_key_clear(), &notices);
    });
}

/// Who a corner badge's tile is: its folder and its review name.
fn badge_photo(selection: &MarkSelection) -> Option<(FolderIx, String)> {
    let photo = selection.photos().next()?;
    let record = &photo.node().record;
    Some((record.folder, record.name(photo.key().row as usize).to_owned()))
}

impl RollView {
    /// A photo's short name and its values as the roll's record has them now (the pinned last-action row).
    pub(crate) fn photo_now(&self, folder: FolderIx, name: &str) -> Option<(String, Review)> {
        let (snapshot, key) = self.locate_photo(folder, name)?;
        let node = snapshot.folders.get(&key.folder)?;
        let bits = node.record.marks(key.row as usize);
        Some((node.record.shot(&node.path, key.row as usize).seq_stem(), review_of(bits)))
    }
}

/// The values a roll marks byte stands for.
pub(crate) fn review_of(bits: u8) -> Review {
    let mark = if bits & 8 != 0 { crate::MARK_FLAG } else if bits & 16 != 0 { crate::MARK_REJECT } else { 0 };
    Review { rating: i32::from(bits & 7), mark }
}

/// What one Undo or Redo of a Library action did, for `main.rs` to show as the reference shows its own.
pub(crate) struct StepShown {
    pub(crate) seq: u64,
    pub(crate) group: bool,
    pub(crate) verb: &'static str,
    /// Photos put back, of `total` (the photos of folders that refused are in neither: P6's notice says them).
    pub(crate) applied: usize,
    pub(crate) total: usize,
    /// The record's first photo when it is in the roll: its folder, name, values now and key (P4).
    pub(crate) first: Option<(FolderIx, String, Review, PhotoKey)>,
    /// Whether a photo that changed is the photo on the photo view's stage (`mark_step`'s `stage`): its controls are
    /// published again from the store, as the reference's grouped Undo does (`touched_current`).
    pub(crate) touched_current: bool,
}

/// Undo (`back`) or Redo of the newest Library action on the shown or installed list. The manager writes, the badges
/// follow from the receipts, P6's notice for a folder that refused. With neither list left the action cannot be reached and
/// is dropped (every photo "no longer in the Library"), so it never stands in front of older history. `stage`: the
/// photo on the photo view's stage by its folder and name, while the photo view is shown.
pub(crate) fn mark_step(app: &MainWindow, roll: &Rc<RefCell<RollView>>, back: bool, notices: &RefCell<Vec<NotifEntry>>,
    stage: Option<(FolderIx, &str)>) -> Option<StepShown> {
    let Some(snapshot) = roll.try_borrow().ok()?.mark_snapshot() else {
        // Keep the step while an installed list is temporarily unavailable.
        if crate::library_open::library_installed() { return None; }
        let act = library_marks::drop_newest(back)?;
        return Some(StepShown { seq: act.seq, group: act.group, verb: act.verb, applied: 0, total: act.edits.len(), first: None,
            touched_current: false });
    };
    let locate = |folder: FolderIx| roll.try_borrow().ok().and_then(|v| v.locate(folder));
    let stepped = match library_marks::step(back, &snapshot, &locate) {
        Ok(stepped) => stepped,
        Err(library_marks::StepUnavailable::Empty) => return None,
        Err(library_marks::StepUnavailable::RevealEnded) => {
            let words = crate::i18n::tr("Those photos are no longer in this folder");
            notices.borrow_mut().push(NotifEntry::info(words, std::time::Instant::now()));
            return None;
        }
    };
    if let Ok(mut view) = roll.try_borrow_mut() {
        view.marked(app, &stepped.marked);
    }
    // A turn's step: the photo view's copy of the turns follows, once the roll's borrow is released (`roll_turns.rs`).
    super::turns::shown(&stepped.marked);
    let refused = if stepped.verb == library_marks::TURN_VERB {
        library_marks::refused_turn_words(&stepped.marked.refused)
    } else {
        library_marks::refused_words(&stepped.marked.refused)
    };
    if let Some(words) = refused {
        notices.borrow_mut().push(NotifEntry::warn(words, std::time::Instant::now()));
    }
    let first = stepped.first.and_then(|key| {
        let node = stepped.marked.source().folders().get(&key.folder)?;
        let now = review_of(node.record.marks(key.row as usize));
        Some((node.record.folder, node.record.name(key.row as usize).to_owned(), now, key))
    });
    let touched_current = stage.is_some_and(|(folder, name)| stepped.marked.changed_keys().any(|key| {
        stepped.marked.source().folders().get(&key.folder).is_some_and(|n| n.record.folder == folder && n.record.name(key.row as usize) == name)
    }));
    let total = stepped.total - stepped.refused_photos;
    Some(StepShown { seq: stepped.seq, group: stepped.group, verb: stepped.verb, applied: total - stepped.gone, total, first,
        touched_current })
}

/// Where a photo stands in the photo view's list (`None`: not in it). One pass, only for an Undo or Redo.
pub(crate) fn list_position(shots: &std::sync::Mutex<crate::identity::LiveList>, folder: FolderIx, name: &str) -> Option<usize> {
    let list = shots.lock().unwrap_or_else(|e| e.into_inner());
    let index = list.index().clone();
    list.iter().enumerate().position(|(i, shot)| shot.name == name && index.folder_at(i) == Some(folder))
}

#[cfg(test)]
impl RollView {
    /// The session's picture, to hand it a receipt directly (the rows).
    pub(crate) fn picture_mut(&mut self) -> Option<&mut Picture> {
        self.session.as_mut()?.picture.as_mut()
    }
}

// ── STAGE 5, PART B: THE PHOTO VIEW ON A LIST OF SEVERAL FOLDERS ─────────────────────────────────────────────────
// Its star, flag, reject and unmark handlers (`photo_marks.rs`: `on_set_rating`, `set_mark_bit`, `on_sel_set_rating`,
// `apply_mark_idx`, `bulk_apply`) keep their gates, their target and their feedback, and hand the WRITE to
// [`photo_view_mark`]: each photo to its own folder, through the same manager and the same history as the roll. The
// manager's mirror puts the values into the photo view's store (`library_persistence::bind`), so the stage, the strip,
// the grid and the Review panel follow as for an ordinary edit. Its turns bind here too and go through the same
// manager (`roll_turns.rs`, `photo_view_turn`); file actions and sorting stay held (`write_gate`). Its stars reach their
// sidecars through the same manager when the sidecar switch is on; the switch itself is never held: it asks its
// catch-up over the list's folders (`xmp_catch_up.rs`).

thread_local! {
    /// The window's roll (set where it is wired): the photo view's handlers are made before it.
    static ROLL: RefCell<std::rc::Weak<RefCell<RollView>>> = const { RefCell::new(std::rc::Weak::new()) };
}

/// The marks that give a photo the marks byte `new` (the reference's `newm_of` answer), and the verb family.
pub(crate) fn marks_for(new: u8) -> (Vec<LibraryMark>, &'static str) {
    if new & crate::MARK_FLAG != 0 {
        (vec![LibraryMark::Flag(true)], "Flag")
    } else if new & crate::MARK_REJECT != 0 {
        (vec![LibraryMark::Reject(true)], "Reject")
    } else {
        (vec![LibraryMark::Flag(false), LibraryMark::Reject(false)], "Clear")
    }
}

/// The window's roll, for the photo view's handlers (`None` before it is wired).
pub(super) fn window_roll() -> Option<Rc<RefCell<RollView>>> {
    ROLL.with(|r| r.borrow().upgrade())
}

/// THE BINDER of the photo view on a list of several folders: the photos at `positions` of its list as ONE selection,
/// each found in the shown or installed list by its folder and name. When one is absent from it, the whole action is
/// rebound to the reconciled member listing (`OpenSession::member_marks`), so every receipt uses one origin. Its marks
/// ([`photo_view_mark`]) and its turns (`roll_turns.rs`, `photo_view_turn`) bind here. The list's lock is released
/// before the caller runs the manager: its mirror takes the same lock. `None`: neither list is available.
pub(super) fn bind_positions(roll: &Rc<RefCell<RollView>>, shots: &std::sync::Mutex<crate::identity::LiveList>,
    store: &crate::review_store::ReviewStore, positions: &[usize]) -> Option<MarkSelection> {
    let view = roll.try_borrow().ok()?;
    let snapshot = view.mark_snapshot()?;
    let index = store.index();
    let list = shots.lock().unwrap_or_else(|e| e.into_inner());
    let targets = || positions.iter().filter_map(|&p| {
        Some((p, index.folder_at(p)?, list.get(p)?.name.as_str()))
    });
    let mut selection = snapshot.marks_by_name(positions.len());
    for (_, owner, name) in targets() {
        if view.locate(owner).and_then(|ix| selection.push_named(ix, owner, name, false)).is_none() {
            if let Some(session) = crate::library_open::session() {
                let session = session.borrow();
                if let Some(mut members) = session.member_marks(positions.len()) {
                    // A revealed owner can be outside the parked roll. Rebind the whole action
                    // to the installed window, including any targets from the original roll.
                    for (pos, owner, name) in targets() {
                        if let Some(key) = index.id_at(pos).and_then(|id| session.photo(id)) {
                            members.push_named(key.folder, owner, name, true);
                        }
                    }
                    return Some(members);
                }
            }
        }
    }
    Some(selection)
}

/// One marking action of the photo view on a list of several folders: the photos at `positions` of its list, bound by
/// [`bind_positions`], marked through the manager as ONE action (one Undo), their roll badges from the receipts, P6's
/// notice for a refused folder. `None`: no roll or no manager.
pub(crate) fn photo_view_mark(app: &MainWindow, shots: &std::sync::Mutex<crate::identity::LiveList>,
    store: &crate::review_store::ReviewStore, positions: &[usize], marks: &[LibraryMark], verb: &'static str,
    group: bool, notices: &RefCell<Vec<NotifEntry>>) -> Option<Marked> {
    let roll = window_roll()?;
    let selection = bind_positions(&roll, shots, store, positions)?;
    let marked = library_marks::apply(&selection, marks)?;
    if let Ok(mut view) = roll.try_borrow_mut() {
        view.marked(app, &marked);
    }
    // The action's own kind (R57 R13): a bulk action is a group whatever its size, a single-photo handler is not.
    library_marks::record(&marked, verb, group);
    if let Some(words) = library_marks::refused_words(&marked.refused) {
        notices.borrow_mut().push(NotifEntry::warn(words, std::time::Instant::now()));
    }
    Some(marked)
}

/// A star on the photo view on a list of several folders: the photo's controls (`on_set_rating`, `shown` true) or a
/// tile's (`on_sel_set_rating`, `shown` when the tile is the photo on stage). The write is [`photo_view_mark`]'s; the
/// controls then show what the photo's store holds NOW, so a refused folder (its review data unreadable) keeps showing
/// the saved stars, never the requested ones. Whether anything changed.
pub(crate) fn photo_view_rate(app: &MainWindow, shots: &std::sync::Mutex<crate::identity::LiveList>,
    store: &crate::review_store::ReviewStore, pos: usize, n: i32, shown: bool, notices: &RefCell<Vec<NotifEntry>>) -> bool {
    let changed = photo_view_mark(app, shots, store, &[pos], &[LibraryMark::Rating(n)], "Rating", false, notices)
        .is_some_and(|m| !m.changed.is_empty());
    if shown {
        app.set_rating(store.rating_at(pos));
    }
    changed
}

/// The write of an ordinary star or mark Undo or Redo on a list of several folders
/// (`ReviewCommands::step_marks_through`, R57 R9): each photo at its place in the list gets its recorded values back
/// through the manager, in its own folder (found as [`photo_view_mark`] finds it), the roll's badges follow from the
/// receipts, P6's notice says a refused folder once. Nothing is recorded: the step is the photo view's own entry, and its
/// mirror goes to the photo view's history.
pub(crate) fn photo_view_write(app: &MainWindow, shots: &std::sync::Mutex<crate::identity::LiveList>,
    store: &crate::review_store::ReviewStore, targets: &[(usize, Review)], notices: &RefCell<Vec<NotifEntry>>) {
    let Some(roll) = ROLL.with(|r| r.borrow().upgrade()) else { return };
    let mut groups: Vec<(Review, Vec<usize>)> = Vec::new();
    for &(pos, to) in targets {
        if let Some((_, positions)) = groups.iter_mut().find(|(value, _)| *value == to) {
            positions.push(pos);
        } else {
            groups.push((to, vec![pos]));
        }
    }
    let mut refused: Vec<std::sync::Arc<std::path::PathBuf>> = Vec::new();
    for (to, positions) in groups {
        let Some(selection) = bind_positions(&roll, shots, store, &positions) else { return };
        let marks = [LibraryMark::Rating(to.rating), LibraryMark::Flag(to.mark & crate::MARK_FLAG != 0),
            LibraryMark::Reject(to.mark & crate::MARK_REJECT != 0)];
        let Some(marked) = library_marks::apply(&selection, &marks) else { return };
        if let Ok(mut view) = roll.try_borrow_mut() {
            view.marked(app, &marked);
        }
        for path in &marked.refused {
            if !refused.contains(path) { refused.push(path.clone()); }
        }
    }
    if let Some(words) = library_marks::refused_words(&refused) {
        notices.borrow_mut().push(NotifEntry::warn(words, std::time::Instant::now()));
    }
}

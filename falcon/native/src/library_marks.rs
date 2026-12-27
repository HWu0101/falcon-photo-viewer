//! MARKING FROM THE LIBRARY (stage 5, part A; the owner's LQ11 A, "one Undo brings all back"): one marking action and
//! its place in the app's ONE line of history. No drawing here; the roll's side is `roll_marks.rs`, the photo view's
//! is in `main.rs` (its star, flag and reject handlers on a list of several folders).
//!
//! - **An action uses one bound selection** ([`apply`]): every mark goes through the editing manager
//!   (`library_persistence::sessions()`, `LibrarySaving::mark_many`), with tiles bound to ONE roll listing (the one the
//!   roll draws, or keeps while parked). One key is a list of one. An action may apply several `LibraryMark`s in turn
//!   to the same keys (Unmark is `Flag(false)` then `Reject(false)`); the receipts are merged per photo (the first
//!   `before`, the last `after`), so it stays ONE action with ONE Undo. The borrow of the manager is released before
//!   the caller touches the view.
//! - **The record** ([`record`]): a changed action takes a stamp off the app's one act counter (`main.rs`,
//!   `next_act_seq`, the counter the photo view's history and its delete and move records use), so Ctrl+Z orders it
//!   against them by stamp. Each photo is kept by its folder and its name (the app's review identity), never by a roll
//!   rank or a key, which belong to one snapshot. A new action clears both redo branches (this one and the photo
//!   view's), as a new act clears the redo branch in the photo view.
//! - **Turns** ([`turn`]): each eligible bound photo changes its own folder's pending quarter turns. The editing
//!   session journal publishes the new value and the action records one history stamp for the whole selection.
//! - **Undo and Redo** ([`step`]): the newest record is restored through the same mark or turn writer (grouped by the value each
//!   photo goes back to), and its mirror (the values just before) goes onto the other side under the same stamp, as
//!   `ReviewCommands::step` does. A photo whose folder has left the roll, or whose name is no longer in it, is "no
//!   longer in the Library". If a new photo list in the same Library omits a marked neighbour, its action stays on
//!   its stack until the folder is reachable again. A folder whose review file cannot be read refuses and is said (P6's words).
//! - **Redo's validity**: the redo side is good only while no new act has been made since the last step (the act
//!   counter has not moved); a new act anywhere ends it, read lazily, so no other writer has to know of it.
use crate::{
    head_service::PhotoKey,
    identity::{FolderIx, ShotId},
    library_saving::{LibraryMark, Turn, Turned},
    review_store::Review,
    roll_model::{MarkSelection, RollSnapshot, MarkOrigin},
    support::{UndoEntry, UndoRedo},
    MARK_FLAG, MARK_REJECT,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::{Rc, Weak},
    sync::Arc,
};

/// One photo of a recorded action: who it is (its folder and its name) and the values Undo or Redo puts back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Edit {
    pub(crate) folder: FolderIx,
    pub(crate) name: String,
    /// The id at recording or handover (only for the pinned last-action sentence's `UndoEntry`).
    pub(crate) id: ShotId,
    restore: Restore,
    revealed_from: Option<FolderIx>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Restore {
    Marks(Review),
    Turn(u8),
}

/// One Library action on marks or pending quarter turns.
#[derive(Clone, Debug)]
pub(crate) struct Act {
    pub(crate) seq: u64,
    pub(crate) edits: Vec<Edit>,
    /// The photo view's bulk verb family ("Rating", "Flag", "Reject", "Clear"), for the counted sentences.
    pub(crate) verb: &'static str,
    /// Made on several photos at once (a selection): its Undo says a counted sentence and moves nothing.
    pub(crate) group: bool,
}

#[derive(Default)]
struct History {
    undo: Vec<Act>,
    redo: Vec<Act>,
    /// Library turns now on the folder's stacks, by stamp. Only the folder holds the
    /// restore values. Remember the owner and size so a partial group cannot transfer.
    folder_turns: HashMap<u64, (FolderIx, usize)>,
    /// The act counter when the redo side was last written; another value means a new act was made since.
    redo_at: u64,
    act_seq: Weak<Cell<u64>>,
    photo_history: Weak<RefCell<UndoRedo>>,
}

thread_local! {
    static HISTORY: RefCell<History> = RefCell::new(History::default());
}

/// The held notice for Ctrl+Z or Ctrl+Y whose newest act is a delete or a move of the photo view's (P5):
/// `roll_events`'s, under its once-per-visit rule (`main.rs` takes the engine's events in one place,
/// `roll_events_tests`).
pub(crate) use crate::roll_events::say_held;

/// The same cap as the photo view's stack (`support::push_undo`).
const CAP: usize = 500;

/// Once, where the photo view's history and the act counter are made (`main.rs`).
pub(crate) fn bind(act_seq: &Rc<Cell<u64>>, photo_history: &Rc<RefCell<UndoRedo>>) {
    HISTORY.with(|h| {
        let mut h = h.borrow_mut();
        *h = History { act_seq: Rc::downgrade(act_seq), photo_history: Rc::downgrade(photo_history), ..History::default() };
    });
}

fn counter() -> u64 {
    HISTORY.with(|h| h.borrow().act_seq.upgrade().map_or(0, |c| c.get()))
}

/// What one pass over the manager did.
pub(crate) struct Marked {
    /// Both badge writes and history read their identities from the origin of these receipts.
    source: Arc<dyn MarkOrigin>,
    receipts: MarkReceipts,
}

#[derive(Default)]
pub(crate) struct MarkReceipts {
    /// Each photo that changed, in the order of the keys: its key in the snapshot, its values before and after.
    pub(crate) changed: Vec<(PhotoKey, Review, Review, ShotId)>,
    /// Separate from badge writes. The session journal already publishes these to the review index.
    pub(crate) turned: Vec<(PhotoKey, Turned)>,
    /// The folders that refused (their review file cannot be read), each once: their paths.
    pub(crate) refused: Vec<Arc<PathBuf>>,
    /// How many displayed photos the editing sessions already know have gone.
    pub(crate) missing: usize,
}

impl Marked {
    fn empty(source: &Arc<dyn MarkOrigin>) -> Self {
        Self { source: source.clone(), receipts: MarkReceipts::default() }
    }

    pub(crate) fn source(&self) -> &dyn MarkOrigin {
        self.source.as_ref()
    }

    pub(crate) fn changed_keys(&self) -> impl Iterator<Item = PhotoKey> + '_ {
        self.changed.iter().map(|c| c.0).chain(self.turned.iter().map(|c| c.0))
    }

    fn restores(&self) -> impl Iterator<Item = (PhotoKey, ShotId, Restore)> + '_ {
        self.changed.iter().map(|&(key, before, _, id)| (key, id, Restore::Marks(before)))
            .chain(self.turned.iter().map(|&(key, e)| (key, e.id, Restore::Turn(e.before))))
    }
}

// Callers may inspect the receipts, but cannot replace their rows or their origin.
impl std::ops::Deref for Marked {
    type Target = MarkReceipts;
    fn deref(&self) -> &Self::Target { &self.receipts }
}

impl MarkReceipts {
    fn merge_changes(&mut self, other: Self) {
        let mut at: HashMap<PhotoKey, usize> = self.changed.iter().enumerate().map(|(i, c)| (c.0, i)).collect();
        for (key, before, after, id) in other.changed {
            match at.get(&key) {
                Some(&i) => self.changed[i].2 = after,
                None => {
                    at.insert(key, self.changed.len());
                    self.changed.push((key, before, after, id));
                }
            }
        }
        for path in other.refused {
            if !self.refused.contains(&path) { self.refused.push(path); }
        }
        self.turned.extend(other.turned);
    }
}

/// The marks byte the roll's record and picture keep for a photo (rating in the low three bits, 8 flag, 16 reject).
pub(crate) fn badge_bits(review: Review) -> u8 {
    review.rating.clamp(0, 5) as u8
        | if review.mark & MARK_FLAG != 0 { 8 } else { 0 }
        | if review.mark & MARK_REJECT != 0 { 16 } else { 0 }
}

/// Apply every mark to the same shown selection. Worker publication does not gate a mark.
pub(crate) fn apply(selection: &MarkSelection, marks: &[LibraryMark]) -> Option<Marked> {
    let saving = crate::library_persistence::sessions()?;
    let mut all = Marked::empty(selection.source());
    for &mark in marks {
        let batch = saving.borrow_mut().mark_many(selection, mark);
        let pass = MarkReceipts {
            changed: batch.changed.into_iter().map(|(key, e)| (key, e.before, e.after, e.id)).collect(),
            refused: batch.refused.keys().filter_map(|ix| selection.source().folders().get(ix).map(|n| n.path.clone())).collect(),
            missing: batch.missing.len(),
            turned: Vec::new(),
        };
        all.receipts.missing = all.missing.max(pass.missing);
        all.receipts.merge_changes(pass);
    }
    Some(all)
}

fn apply_turn(selection: &MarkSelection, turn: Turn) -> Option<Marked> {
    let saving = crate::library_persistence::sessions()?;
    let batch = saving.borrow_mut().turn_many(selection, turn);
    let mut result = Marked::empty(selection.source());
    result.receipts.turned = batch.changed;
    result.receipts.refused = batch.refused.keys().map(|ix| selection.source().folders()[ix].path.clone()).collect();
    result.receipts.missing = batch.missing.len();
    Some(result)
}

/// The verb family a turn is recorded under: the photo view's own for a rotation ("Rotation restored", "Rotation
/// reverted on N photos").
pub(crate) const TURN_VERB: &str = "Rotation";

/// Turn eligible bound photos together, ONE action and one history stamp. Positive is clockwise. Its callers (the
/// roll's keys and menus, and the photo view on a list of several folders: `roll_turns.rs`) keep their animated-GIF
/// and download checks before binding the eligible members.
pub(crate) fn turn(selection: &MarkSelection, quarter_turns: i32, group: bool) -> Option<Marked> {
    let result = apply_turn(selection, Turn::By(quarter_turns))?;
    record(&result, TURN_VERB, group);
    Some(result)
}

/// Read the folder and name from the receipt's own listing. An unchanged action leaves no Undo step.
pub(crate) fn record(marked: &Marked, verb: &'static str, group: bool) -> Option<u64> {
    if marked.changed.is_empty() && marked.turned.is_empty() {
        return None;
    }
    let edits: Vec<Edit> = marked.restores().filter_map(|(key, id, restore)| {
        let node = marked.source.folders().get(&key.folder)?;
        let revealed_from = match restore {
            Restore::Marks(_) => marked.source.revealed_from(key.folder),
            Restore::Turn(_) => None,
        };
        Some(Edit { folder: node.record.folder, name: node.record.name(key.row as usize).to_owned(), id, restore, revealed_from })
    }).collect();
    HISTORY.with(|h| {
        let mut h = h.borrow_mut();
        let counter = h.act_seq.upgrade()?;
        let seq = crate::next_act_seq(&counter);
        h.redo.clear();
        if let Some(photo) = h.photo_history.upgrade() {
            photo.borrow_mut().redo.clear(); // a fresh edit invalidates the redo branch, in the one line
        }
        h.undo.push(Act { seq, edits, verb, group });
        if h.undo.len() > CAP {
            h.undo.remove(0);
        }
        Some(seq)
    })
}

/// The stamp of the marking or turning action Ctrl+Z would take back from the Library's side (`None`: none). The
/// Library's newest delete or move is `library_file_ops::undo_top`'s; `transfers::library_top` orders the two.
pub(crate) fn undo_top() -> Option<u64> {
    HISTORY.with(|h| h.borrow().undo.last().map(|a| a.seq))
}

/// The stamp of the action Ctrl+Y would re-apply from the Library's side; `None` when there is none or a new act was
/// made since the last step (the redo side is then dropped).
pub(crate) fn redo_top() -> Option<u64> {
    let now = counter();
    HISTORY.with(|h| {
        let mut h = h.borrow_mut();
        if h.redo_at != now {
            h.redo.clear();
            h.redo_at = now;
        }
        h.redo.last().map(|a| a.seq)
    })
}

/// The newest action's first edit and the action itself, for the pinned last-action row (`None`: none).
pub(crate) fn newest() -> Option<Act> {
    HISTORY.with(|h| h.borrow().undo.last().cloned())
}

/// What a step back or forward did.
pub(crate) struct Stepped {
    pub(crate) seq: u64,
    pub(crate) marked: Marked,
    /// The photos the record named.
    pub(crate) total: usize,
    /// Of them, how many could not be found in the roll ("no longer in the Library").
    pub(crate) gone: usize,
    /// Of them, how many lie in folders that refused.
    pub(crate) refused_photos: usize,
    pub(crate) verb: &'static str,
    pub(crate) group: bool,
    /// The key in `snapshot` of the record's first photo, when it is in the roll (P4: the outline goes there).
    pub(crate) first: Option<PhotoKey>,
}

/// The mark writes that restore one photo's rating and flags.
fn marks_to(to: Review) -> Vec<LibraryMark> {
    let mark = if to.mark & MARK_FLAG != 0 {
        vec![LibraryMark::Flag(true)]
    } else if to.mark & MARK_REJECT != 0 {
        vec![LibraryMark::Reject(true)]
    } else {
        vec![LibraryMark::Flag(false), LibraryMark::Reject(false)]
    };
    std::iter::once(LibraryMark::Rating(to.rating)).chain(mark).collect()
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum StepUnavailable { Empty, RevealEnded }

/// Undo or Redo by the recorded owner and name. The model supplies a folder-number hint;
/// the shown snapshot verifies its owner and makes the bound restore groups.
pub(crate) fn step(back: bool, snapshot: &RollSnapshot, locate: &dyn Fn(FolderIx) -> Option<u32>) -> Result<Stepped, StepUnavailable> {
    // Validated before either direction writes its mirror (R57 R10): `redo_top` drops a redo branch a new act made
    // stale, so an Undo cannot stamp an abandoned branch current again.
    let redo_live = redo_top().is_some();
    if !back && !redo_live {
        return Err(StepUnavailable::Empty);
    }
    let act = HISTORY.with(|h| {
        let mut h = h.borrow_mut();
        if back { h.undo.pop() } else { h.redo.pop() }
    }).ok_or(StepUnavailable::Empty)?;
    let total = act.edits.len();
    let mut origin = snapshot.marks_by_name(0);
    let mut member_owners = HashMap::new();
    if act.edits.iter().any(|e| locate(e.folder).and_then(|ix| snapshot.folders.get(&ix))
        .is_none_or(|n| n.record.folder != e.folder || n.record.named_row(&e.name).is_none())) {
        if let Some(members) = crate::library_open::session().and_then(|s| s.borrow().member_marks(0)) {
            member_owners.extend(members.source().folders().values().map(|n| (n.record.folder, n.ix)));
            origin = members;
        }
    }
    // Each photo's key now, grouped by the value to restore.
    let mut groups: Vec<(Restore, MarkSelection)> = Vec::new();
    let mut found: Vec<(PhotoKey, &Edit)> = Vec::with_capacity(total);
    for edit in &act.edits {
        let ix = member_owners.get(&edit.folder).copied().or_else(|| locate(edit.folder));
        let Some(ix) = ix.filter(|ix| origin.source().folders().get(ix).is_some_and(|n| n.record.folder == edit.folder)) else {
            if edit.revealed_from.is_some_and(|root| snapshot.folders.get(&0).is_some_and(|n| n.record.folder == root)) {
                // The reveal ended. Retry the entire action once its owner is reachable again.
                HISTORY.with(|h| {
                    let mut h = h.borrow_mut();
                    if back { h.undo.push(act) } else { h.redo.push(act) }
                });
                return Err(StepUnavailable::RevealEnded);
            }
            continue;
        };
        let key = match groups.iter_mut().find(|(value, _)| *value == edit.restore) {
            Some((_, group)) => group.push_named(ix, edit.folder, &edit.name, false),
            None => {
                let mut group = MarkSelection::from_origin(origin.source().clone(), 1);
                let key = group.push_named(ix, edit.folder, &edit.name, false);
                if key.is_some() { groups.push((edit.restore, group)); }
                key
            }
        };
        if let Some(key) = key {
            found.push((key, edit));
        }
    }
    let mut marked = Marked::empty(origin.source());
    for (value, group) in &groups {
        let pass = match *value {
            Restore::Marks(to) => apply(group, &marks_to(to)),
            Restore::Turn(to) => apply_turn(group, Turn::To(to)),
        };
        if let Some(pass) = pass {
            // The restore groups are disjoint. Count a shown name the editing session
            // already knows is gone once, even when its restore takes several marks.
            marked.receipts.missing += pass.missing;
            marked.receipts.merge_changes(pass.receipts);
        }
    }
    let gone = total - found.len() + marked.missing;
    let refused_photos = found.iter().filter(|(key, _)| {
        origin.source().folders().get(&key.folder).is_some_and(|n| marked.refused.contains(&n.path))
    }).count();
    // The mirror: what each changed photo was just before this step, under the same stamp.
    let by_key: HashMap<PhotoKey, &Edit> = found.iter().map(|&(k, e)| (k, e)).collect();
    let mirror: Vec<Edit> = marked.restores().filter_map(|(key, id, restore)| {
        let edit = by_key.get(&key)?;
        Some(Edit { folder: edit.folder, name: edit.name.clone(), id, restore, revealed_from: edit.revealed_from })
    }).collect();
    let first = act.edits.first().and_then(|e| found.iter().find(|(_, f)| std::ptr::eq(*f, e)).map(|(k, _)| *k));
    let now = counter();
    HISTORY.with(|h| {
        let mut h = h.borrow_mut();
        if !mirror.is_empty() {
            let mirrored = Act { seq: act.seq, edits: mirror, verb: act.verb, group: act.group };
            if back { h.redo.push(mirrored) } else { h.undo.push(mirrored) }
        }
        h.redo_at = now;
    });
    Ok(Stepped { seq: act.seq, marked, total, gone, refused_photos, verb: act.verb, group: act.group, first })
}

/// A baked or discarded turn invalidates its entire group on both sides, as in the photo view.
pub(crate) fn forget_turns(folder: FolderIx, names: &HashSet<String>) {
    let keep = |a: &Act| !a.edits.iter().any(|e| matches!(e.restore, Restore::Turn(_)) && e.folder == folder && names.contains(&e.name));
    HISTORY.with(|h| {
        let mut h = h.borrow_mut();
        h.undo.retain(keep);
        h.redo.retain(keep);
    });
}

/// The newest record taken off without writing (no roll is left to find its photos in). `None`: none.
pub(crate) fn drop_newest(back: bool) -> Option<Act> {
    let redo_live = redo_top().is_some(); // a stale redo branch goes first, as in `step`
    if !back && !redo_live {
        return None;
    }
    HISTORY.with(|h| {
        let mut h = h.borrow_mut();
        if back { h.undo.pop() } else { h.redo.pop() }
    })
}

/// An action can use the ordinary writer only when every member has a live photo id there.
/// The last-action sentence uses the editing session's own ids and never writes.
fn photo_entry(act: &Act, id: impl Fn(&Edit) -> Option<ShotId>) -> Option<UndoEntry> {
    let first = act.edits.first()?;
    Some(match (first.restore, act.group) {
        (Restore::Marks(v), false) => UndoEntry::Cull { id: id(first)?, rating: v.rating, mark: v.mark },
        (Restore::Turn(delta), false) => UndoEntry::Rot { id: id(first)?, name: first.name.clone(), delta },
        (Restore::Marks(_), true) => UndoEntry::Bulk { edits: act.edits.iter().map(|e| match e.restore {
            Restore::Marks(v) => Some((id(e)?, v.rating, v.mark)), _ => None,
        }).collect::<Option<_>>()?, verb: act.verb },
        (Restore::Turn(_), true) => UndoEntry::BulkRot { turns: act.edits.iter().map(|e| match e.restore {
            Restore::Turn(t) => Some((e.name.clone(), id(e)?, t)), _ => None,
        }).collect::<Option<_>>()? },
    })
}

/// Back from a combined list can leave no Library snapshot. Move complete actions for the
/// returning folder to the ordinary writer while the landing still knows which photos stayed.
/// Never reuse a Library editing id or split a group between two histories.
pub(crate) fn return_to_folder(photo: &mut UndoRedo, shots: &[falcon_decode::Shot], landing: &crate::identity::LandingVerdict) {
    crate::photo_open::prune_history(photo, landing);
    if redo_top().is_none() && undo_top().is_none() { return; } // also retires an abandoned Redo branch
    let ids = landing.now();
    let stayed: HashMap<_, _> = shots.iter().enumerate().filter_map(|(pos, shot)| {
        let id = ids.id_at(pos)?;
        landing.landed_same(id).then_some(((ids.folder_at(pos)?, shot.name.as_str()), id))
    }).collect();
    let transfer = |source: &mut Vec<Act>, target: &mut Vec<crate::support::Act>, back: bool, turns: &mut HashMap<u64, (FolderIx, usize)>| {
        source.retain(|act| {
            let Some(entry) = photo_entry(act, |e| stayed.get(&(e.folder, e.name.as_str())).copied()) else { return true };
            if matches!(entry, UndoEntry::Rot { .. } | UndoEntry::BulkRot { .. }) {
                turns.insert(act.seq, (act.edits[0].folder, act.edits.len()));
            }
            let at = target.partition_point(|a| if back { a.seq < act.seq } else { a.seq > act.seq });
            target.insert(at, crate::support::Act { seq: act.seq, entry });
            false
        });
        target.drain(..target.len().saturating_sub(CAP));
    };
    HISTORY.with(|h| {
        let History { undo, redo, folder_turns, .. } = &mut *h.borrow_mut();
        transfer(undo, &mut photo.undo, true, folder_turns);
        transfer(redo, &mut photo.redo, false, folder_turns);
    });
}

fn library_turn(entry: &UndoEntry, folder: FolderIx, count: usize, shots: &[falcon_decode::Shot],
    landing: &crate::identity::LandingVerdict) -> Option<(Vec<Edit>, bool)> {
    let ids = landing.now();
    let edit = |name: &str, id: ShotId, delta| {
        let pos = ids.position_of(id)?;
        (landing.landed_same(id) && ids.folder_at(pos)? == folder && shots.get(pos)?.name == name)
            .then(|| Edit { folder, name: name.to_owned(), id, restore: Restore::Turn(delta), revealed_from: None })
    };
    match entry {
        UndoEntry::Rot { name, id, delta } if count == 1 => Some((vec![edit(name, *id, *delta)?], false)),
        UndoEntry::BulkRot { turns } if turns.len() == count =>
            Some((turns.iter().map(|(name, id, delta)| edit(name, *id, *delta)).collect::<Option<_>>()?, true)),
        _ => None,
    }
}

/// After the carry and any returned photos, keep provenance only for surviving steps.
/// On Forward to several folders, ordinary turns stay held. Only turns originally made
/// through the Library go back to it, with the current values from either stack.
pub(crate) fn finish_landing(photo: &mut UndoRedo, shots: &[falcon_decode::Shot], landing: &crate::identity::LandingVerdict) {
    if HISTORY.with(|h| h.borrow().folder_turns.is_empty()) { return; }
    if !crate::library_open::marks_through_library() {
        HISTORY.with(|h| h.borrow_mut().folder_turns.retain(|seq, _|
            photo.undo.binary_search_by_key(seq, |a| a.seq).is_ok()
                || photo.redo.binary_search_by(|a| seq.cmp(&a.seq)).is_ok()));
        return;
    }
    let _ = redo_top(); // retire a stale branch before inserting any live Redo
    HISTORY.with(|h| {
        let History { undo, redo, folder_turns, .. } = &mut *h.borrow_mut();
        let transfer = |source: &mut Vec<crate::support::Act>, target: &mut Vec<Act>, back: bool| {
            source.retain(|act| {
                let Some(&(folder, count)) = folder_turns.get(&act.seq) else { return true };
                let Some((edits, group)) = library_turn(&act.entry, folder, count, shots, landing) else { return true };
                let at = target.partition_point(|a| if back { a.seq < act.seq } else { a.seq > act.seq });
                target.insert(at, Act { seq: act.seq, edits, verb: TURN_VERB, group });
                false
            });
            target.drain(..target.len().saturating_sub(CAP));
        };
        transfer(&mut photo.undo, undo, true);
        transfer(&mut photo.redo, redo, false);
        folder_turns.clear();
    });
}

/// The pinned last-action row's sentence for the newest Library action (`support::last_act_sentence`'s own words):
/// `subject` is its first photo's short name, `now` that photo's values as they are.
pub(crate) fn last_act_sentence(act: &Act, subject: &str, now: Review) -> String {
    let Some(entry) = photo_entry(act, |e| Some(e.id)) else { return String::new() };
    crate::support::last_act_sentence(&entry, subject, now.rating, now.mark)
}

// ── THE WORDS (P6, P11) ──

fn folder_name(path: &std::path::Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// P6: a marking action that some folders refused (their review file cannot be read). The amber warning, once per
/// action. `None`: none refused.
pub(crate) fn refused_words(refused: &[Arc<PathBuf>]) -> Option<String> {
    match refused {
        [] => None,
        [one] => Some(tr_format!("Not marked — {folder}'s review data couldn't be read", folder = folder_name(one))),
        many => Some(tr_plural!(many.len(),
            "Not marked in {n} folder — their review data couldn't be read",
            "Not marked in {n} folders — their review data couldn't be read")),
    }
}

/// P6's warning for a turn that some folders refused (a rare case with no words in the photo view, where one folder
/// cannot refuse that way): the marks' sentence with the turn's verb, "Not rotated — NAME's review data couldn't be
/// read", "Not rotated in N folders — …".
pub(crate) fn refused_turn_words(refused: &[Arc<PathBuf>]) -> Option<String> {
    match refused {
        [] => None,
        [one] => Some(tr_format!("Not rotated — {folder}'s review data couldn't be read", folder = folder_name(one))),
        many => Some(tr_plural!(many.len(),
            "Not rotated in {n} folder — their review data couldn't be read",
            "Not rotated in {n} folders — their review data couldn't be read")),
    }
}

/// P11: a group Undo or Redo's counted sentence: the photo view's own while every photo was reached, else with the
/// photos no longer in the Library counted.
pub(crate) fn group_sentence(verb: &str, action: &str, applied: usize, total: usize) -> String {
    if applied == total {
        return crate::support::bulk_edit_sentence(verb, action, applied, total);
    }
    let missing = total - applied;
    match (verb, action) {
        ("Clear", "re-applied") => tr_plural!(total,
            "Clear re-applied on {applied} of {n} photos ({missing} no longer in the Library)",
            "Clear re-applied on {applied} of {n} photos ({missing} no longer in the Library)",
            applied = applied, missing = missing),
        ("Clear", "reverted") => tr_plural!(total,
            "Clear reverted on {applied} of {n} photos ({missing} no longer in the Library)",
            "Clear reverted on {applied} of {n} photos ({missing} no longer in the Library)",
            applied = applied, missing = missing),
        ("Flag", "re-applied") => tr_plural!(total,
            "Flag re-applied on {applied} of {n} photos ({missing} no longer in the Library)",
            "Flag re-applied on {applied} of {n} photos ({missing} no longer in the Library)",
            applied = applied, missing = missing),
        ("Flag", "reverted") => tr_plural!(total,
            "Flag reverted on {applied} of {n} photos ({missing} no longer in the Library)",
            "Flag reverted on {applied} of {n} photos ({missing} no longer in the Library)",
            applied = applied, missing = missing),
        ("Rating", "re-applied") => tr_plural!(total,
            "Rating re-applied on {applied} of {n} photos ({missing} no longer in the Library)",
            "Rating re-applied on {applied} of {n} photos ({missing} no longer in the Library)",
            applied = applied, missing = missing),
        ("Rating", "reverted") => tr_plural!(total,
            "Rating reverted on {applied} of {n} photos ({missing} no longer in the Library)",
            "Rating reverted on {applied} of {n} photos ({missing} no longer in the Library)",
            applied = applied, missing = missing),
        ("Reject", "re-applied") => tr_plural!(total,
            "Reject re-applied on {applied} of {n} photos ({missing} no longer in the Library)",
            "Reject re-applied on {applied} of {n} photos ({missing} no longer in the Library)",
            applied = applied, missing = missing),
        ("Reject", "reverted") => tr_plural!(total,
            "Reject reverted on {applied} of {n} photos ({missing} no longer in the Library)",
            "Reject reverted on {applied} of {n} photos ({missing} no longer in the Library)",
            applied = applied, missing = missing),
        ("Rotation", "re-applied") => tr_plural!(total,
            "Rotation re-applied on {applied} of {n} photos ({missing} no longer in the Library)",
            "Rotation re-applied on {applied} of {n} photos ({missing} no longer in the Library)",
            applied = applied, missing = missing),
        ("Rotation", "reverted") => tr_plural!(total,
            "Rotation reverted on {applied} of {n} photos ({missing} no longer in the Library)",
            "Rotation reverted on {applied} of {n} photos ({missing} no longer in the Library)",
            applied = applied, missing = missing),
        _ => group_sentence_english(verb, action, applied, total),
    }
}

/// Technical logs use English even when the notice is translated.
pub(crate) fn group_sentence_english(verb: &str, action: &str, applied: usize, total: usize) -> String {
    if applied == total {
        crate::support::bulk_edit_sentence_english(verb, action, applied, total)
    } else {
        format!("{verb} {action} on {applied} of {total} photos ({} no longer in the Library)", total - applied)
    }
}

#[cfg(test)]
#[path = "library_marks_tests.rs"]
mod tests;

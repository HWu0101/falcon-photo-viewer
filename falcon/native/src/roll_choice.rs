//! The Library's projection of the window's selection, with the Library's own range anchor.
//! `RollView` translates gestures into selection changes. The picture reads the projected bits for its rims.
//!
//! - **Identity** ([`Choice`]): [`Selection`] holds each photo's folder and review name. The projection uses one bit
//!   per photo in each selected folder and keeps the record those bits address. [`Choice::sync`] rebuilds it by
//!   identity when the selection or snapshot changes. A photo omitted by the shown order keeps its shared identity.
//! - **The gestures** follow the reference's rules read from the same places: a Ctrl-click toggles one photo and it
//!   becomes the anchor, also on a deselect (`SelectSet::toggle`); a Shift-click replaces the set with the run from the
//!   origin to the clicked photo in the roll's order, a Ctrl+Shift-click adds it; the origin is the anchor, else the
//!   outlined photo, else the clicked photo alone (`support::range_span`, [`run`]), and a run with no anchor adopts the
//!   outlined photo as its anchor (`SelectSet::adopt_origin`); Ctrl+A takes every photo in the roll at that moment and
//!   anchors on the first (`SelectSet::select_all`); a clear empties it and drops the anchor (`SelectSet::clear`).
//! - **Cost**: the projection uses a bit per record row in a folder that has a chosen photo (45,000 rows fit in
//!   under 6 KB). Ctrl-click updates one photo. Ctrl+A and a whole-roll range set the addressed bits and identities.
use crate::{
    head_service::PhotoKey,
    identity::FolderIx,
    library_record::FolderRecord,
    roll_model::{MarkSelection, RollSnapshot},
};
use std::{collections::HashMap, ops::RangeInclusive, sync::Arc};
use crate::one_selection::{Photos, Selection};

/// A photo by who it is: its folder and its name there (the app's review identity).
pub(crate) use crate::one_selection::Photo;

/// One folder's chosen photos: bits over the rows of the record they were made against.
#[derive(Clone)]
struct Chosen {
    record: Arc<FolderRecord>,
    bits: Vec<u64>,
    count: usize,
}

impl Chosen {
    fn new(record: Arc<FolderRecord>) -> Self {
        let words = record.len().div_ceil(64);
        Self { record, bits: vec![0; words], count: 0 }
    }
    fn get(&self, row: usize) -> bool {
        self.bits.get(row / 64).is_some_and(|w| w & (1 << (row % 64)) != 0)
    }
    fn set(&mut self, row: usize, on: bool) -> bool {
        let Some(word) = self.bits.get_mut(row / 64) else { return false };
        let bit = 1u64 << (row % 64);
        let was = *word & bit != 0;
        if was != on {
            if on { *word |= bit; self.count += 1; } else { *word &= !bit; self.count -= 1; }
        }
        was != on
    }
    fn rows(&self) -> impl Iterator<Item = usize> + '_ {
        self.bits.iter().enumerate().flat_map(|(i, &w)| {
            let mut w = w;
            std::iter::from_fn(move || {
                if w == 0 { return None; }
                let b = w.trailing_zeros() as usize;
                w &= w - 1;
                Some(i * 64 + b)
            })
        })
    }
}

/// The roll's chosen photos (the reference's `SelectSet`, held by identity).
#[derive(Clone, Default)]
pub(crate) struct Choice {
    folders: HashMap<FolderIx, Chosen>,
    /// The last Ctrl-clicked photo, or the origin a run adopted, or Ctrl+A's first: the origin of the next run.
    anchor: Option<Photo>,
    /// Moves on every change (the picture's rims and the ask-first question's capture read it), also on a sync to a newer
    /// snapshot.
    revision: u64,
    /// Moves on every change the person makes, never on a sync (an unshared choice's [`Choice::touched`]).
    touched: u64,
    /// The snapshot content last synced to (its address; `sync` is a pointer compare when nothing changed).
    synced: usize,
    selection: Option<Rc<Selection>>,
    shared_revision: u64,
    cleared: u64,
}

/// The reference's Shift-range origin rule (`support::range_span`) over the roll's order, where every photo of the
/// order is displayed: positions are ranks. The origin is the anchor if it is in the order, else the outlined photo if
/// it is, else the clicked photo alone; the run is every rank between the origin and the clicked one.
pub(crate) fn run(len: usize, anchor: Option<usize>, current: Option<usize>, target: usize) -> Option<RangeInclusive<usize>> {
    if target >= len {
        return None; // the reference: a target that is not displayed yields nothing
    }
    let shown = |r: Option<usize>| r.filter(|&r| r < len);
    let origin = shown(anchor).or(shown(current)).unwrap_or(target);
    Some(origin.min(target)..=origin.max(target))
}

impl Choice {
    pub(super) fn connected(selection: Option<Rc<Selection>>) -> Self {
        Self { selection, ..Self::default() }
    }

    pub(super) fn is_shared(&self) -> bool { self.selection.is_some() }

    pub(super) fn finish_shared_walk(&self, snapshot: &RollSnapshot, shown_before: &[Photo], volume_refresh: bool) {
        let Some(selection) = &self.selection else { return };
        let mut gone = shown_before.iter().filter(|(folder, name)| {
            match owner_node(snapshot, *folder) {
                Some(node) => node.record.state == crate::library_record::FolderState::Complete
                    && node.record.named_row(name).is_none(),
                None => !volume_refresh && snapshot.failed_folders == 0,
            }
        }).peekable();
        if gone.peek().is_some() {
            selection.follow(|photos| for (folder, name) in gone { photos.remove(*folder, name); });
        }
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.folders.values().all(|c| c.count == 0)
    }
    /// How many photos are chosen (every folder's).
    pub(crate) fn len(&self) -> usize {
        self.folders.values().map(|c| c.count).sum()
    }
    #[cfg(test)]
    pub(crate) fn anchor(&self) -> Option<&Photo> {
        self.anchor.as_ref()
    }
    fn bump(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
    /// A change the person made: [`Choice::bump`], and [`Choice::touched`] moves.
    fn touch(&mut self) {
        self.touched = self.touched.wrapping_add(1);
        self.bump();
    }
    /// How many changes the person has made to the chosen photos: the window's selection's count where the roll shares it
    /// (`Selection::touched`: every edit and clear, wherever made, but Falcon's own keeping in step with a newer listing),
    /// else the roll's own. It moves also for a change that ends with the same photos chosen. "Select new / edited" keeps
    /// it at its press and compares it when its answer arrives (`roll_select_new.rs`).
    pub(crate) fn touched(&self) -> u64 {
        self.selection.as_ref().map_or(self.touched, |selection| selection.touched.get())
    }

    /// Project the shared selection onto this snapshot's display order. Standalone choices used by headless fixtures
    /// carry their own bits by name when a folder record is replaced.
    pub(crate) fn sync(&mut self, snapshot: &RollSnapshot) {
        let at = Arc::as_ptr(&snapshot.content) as usize;
        if let Some(selection) = self.selection.clone() {
            if self.synced == at && self.shared_revision == selection.revision.get() { return; }
            if self.cleared != selection.cleared.get() {
                self.anchor = None;
                self.cleared = selection.cleared.get();
            }
            if self.synced != at {
                // A fresh, complete record can establish a departure. An absent folder or a row
                // omitted from the displayed order cannot: its chosen photos are just out of view.
                let gone = self.folders.iter().flat_map(|(&folder, old)| {
                    let complete = owner_node(snapshot, folder).filter(|node| {
                        node.record.state == crate::library_record::FolderState::Complete
                            && node.record.listing_read != old.record.listing_read
                    });
                    old.rows().filter_map(move |row| {
                        let name = old.record.name(row);
                        complete.filter(|node| node.record.named_row(name).is_none())?;
                        Some((folder, name))
                    })
                }).collect::<Vec<_>>();
                if !gone.is_empty() {
                    selection.follow(|photos| for (folder, name) in gone { photos.remove(folder, name); });
                }
            }
            self.folders.clear();
            for (folder, names) in selection.photos.borrow().folders() {
                let Some(node) = owner_node(snapshot, folder) else { continue };
                for name in names {
                    let Some(row) = node.record.named_row(name) else { continue };
                    let key = PhotoKey { folder: node.ix, row };
                    if snapshot.order.ranks.contains_key(&key) {
                        if let Some((chosen, row)) = self.chosen_mut(snapshot, key) { chosen.set(row, true); }
                    }
                }
            }
            self.synced = at;
            self.shared_revision = selection.revision.get();
            self.bump();
            return;
        }
        if at == self.synced || self.folders.is_empty() {
            self.synced = at;
            return;
        }
        self.synced = at;
        let mut changed = false;
        for node in snapshot.folders.values() {
            let Some(chosen) = self.folders.get_mut(&node.record.folder) else { continue };
            if Arc::ptr_eq(&chosen.record, &node.record) {
                continue;
            }
            let mut fresh = Chosen::new(node.record.clone());
            for row in chosen.rows() {
                if let Some(new) = node.record.named_row(chosen.record.name(row)) {
                    fresh.set(new as usize, true);
                }
            }
            changed |= fresh.count != chosen.count || fresh.bits != chosen.bits;
            *chosen = fresh;
        }
        if changed {
            self.bump();
        }
    }

    /// Whether the photo of `key` (a key of `snapshot`) is chosen. Its folder's bits when they belong to the
    /// snapshot's record; otherwise (not synced yet) by its name in the record the bits belong to.
    pub(crate) fn contains(&self, snapshot: &RollSnapshot, key: PhotoKey) -> bool {
        let Some(node) = snapshot.folders.get(&key.folder) else { return false };
        let Some(chosen) = self.folders.get(&node.record.folder) else { return false };
        if Arc::ptr_eq(&chosen.record, &node.record) {
            chosen.get(key.row as usize)
        } else {
            chosen.record.named_row(node.record.name(key.row as usize)).is_some_and(|r| chosen.get(r as usize))
        }
    }

    fn chosen_mut(&mut self, snapshot: &RollSnapshot, key: PhotoKey) -> Option<(&mut Chosen, usize)> {
        let node = snapshot.folders.get(&key.folder)?;
        let fresh = || Chosen::new(node.record.clone());
        let chosen = self.folders.entry(node.record.folder).or_insert_with(fresh);
        if !Arc::ptr_eq(&chosen.record, &node.record) {
            // Not synced to this snapshot yet: remap this folder now (the same rule as `sync`).
            let mut remapped = Chosen::new(node.record.clone());
            for row in chosen.rows() {
                if let Some(new) = node.record.named_row(chosen.record.name(row)) { remapped.set(new as usize, true); }
            }
            *chosen = remapped;
        }
        Some((chosen, key.row as usize))
    }

    fn photo(snapshot: &RollSnapshot, key: PhotoKey) -> Option<Photo> {
        let node = snapshot.folders.get(&key.folder)?;
        Some((node.record.folder, node.record.name(key.row as usize).into()))
    }

    /// The anchor's rank in `snapshot` (`None`: no anchor, or its photo is not in the roll's order).
    fn anchor_rank(&self, snapshot: &RollSnapshot) -> Option<usize> {
        let (folder, name) = self.anchor.as_ref()?;
        let node = owner_node(snapshot, *folder).or_else(|| {
            self.selection.is_none().then(|| snapshot.folders.values().find(|n| n.record.folder == *folder)).flatten()
        })?;
        let row = node.record.named_row(name)?;
        snapshot.order.ranks.get(&PhotoKey { folder: node.ix, row }).copied()
    }

    /// Ctrl-click: toggles one photo, which becomes the anchor either way (`SelectSet::toggle`). The answer: chosen now.
    pub(crate) fn toggle(&mut self, snapshot: &RollSnapshot, key: PhotoKey) -> bool {
        self.sync_shared(snapshot);
        let Some((chosen, row)) = self.chosen_mut(snapshot, key) else { return false };
        let now = !chosen.get(row);
        chosen.set(row, now);
        self.anchor = Self::photo(snapshot, key);
        let photo = self.anchor.clone();
        self.edit_shared(|photos| if let Some(photo) = photo {
            if now { photos.insert(photo); } else { photos.remove(photo.0, &photo.1); }
        });
        self.touch();
        now
    }

    /// Shift-click (`add` false: replaces the set) and Ctrl+Shift-click (`add` true: adds to it): the run from the
    /// origin ([`run`]) to the photo at `target` in the roll's order. The anchor does not move; with no anchor the run
    /// adopts the outlined photo (`current`) as one (`SelectSet::adopt_origin`). The answer: how many are chosen.
    pub(crate) fn range(&mut self, snapshot: &RollSnapshot, current: Option<usize>, target: usize, add: bool) -> usize {
        self.sync_shared(snapshot);
        let photos = &snapshot.order.photos;
        let Some(span) = run(photos.len(), self.anchor_rank(snapshot), current, target) else { return self.len() };
        if !add {
            self.folders.clear();
        }
        self.set_ranks(snapshot, span.clone());
        self.share_range(snapshot, photos[span].iter().copied(), add);
        if self.anchor.is_none() {
            if let Some(c) = current.filter(|&c| c < photos.len()) {
                self.anchor = Self::photo(snapshot, photos[c]);
            }
        }
        self.touch();
        self.len()
    }

    fn sync_shared(&mut self, snapshot: &RollSnapshot) {
        if self.selection.is_some() { self.sync(snapshot); }
    }

    fn edit_shared(&mut self, edit: impl FnOnce(&mut Photos)) {
        if let Some(selection) = &self.selection {
            selection.edit(edit);
            self.shared_revision = selection.revision.get();
        }
    }

    fn share_range(&mut self, snapshot: &RollSnapshot, keys: impl Iterator<Item = PhotoKey>, add: bool) {
        self.edit_shared(|photos| {
            if !add { *photos = Photos::default(); }
            photos.extend(keys.filter_map(|key| Self::photo(snapshot, key)));
        });
    }

    /// Sets every photo of the ranks `span`, one folder lookup per run of the same folder.
    fn set_ranks(&mut self, snapshot: &RollSnapshot, span: RangeInclusive<usize>) {
        let mut last: Option<(u32, FolderIx)> = None;
        for &key in &snapshot.order.photos[span] {
            let fx = match last {
                Some((ix, fx)) if ix == key.folder => fx,
                _ => {
                    let Some((chosen, _)) = self.chosen_mut(snapshot, key) else { continue };
                    let fx = chosen.record.folder;
                    last = Some((key.folder, fx));
                    fx
                }
            };
            if let Some(chosen) = self.folders.get_mut(&fx) {
                chosen.set(key.row as usize, true);
            }
        }
    }

    /// Ctrl+A: every photo in the roll's order at this moment; the anchor on the first (`SelectSet::select_all`). The
    /// answer: how many are chosen (0: an empty roll, nothing done, as the reference's no-op on nothing displayed).
    pub(crate) fn select_all(&mut self, snapshot: &RollSnapshot) -> usize {
        self.sync_shared(snapshot);
        let photos = &snapshot.order.photos;
        if photos.is_empty() {
            return 0;
        }
        self.folders.clear();
        self.set_ranks(snapshot, 0..=photos.len() - 1);
        self.share_range(snapshot, photos.iter().copied(), false);
        self.anchor = Self::photo(snapshot, photos[0]);
        self.touch();
        self.len()
    }

    /// Ctrl+A with the Review panel open over the Library: the panel's LIST (ranks of `snapshot`'s order, ascending) becomes
    /// the set, the anchor on its first (`SelectSet::select_all` over the panel's displayed feed). An empty list: nothing.
    pub(crate) fn select_ranks(&mut self, snapshot: &RollSnapshot, list: &[usize]) -> usize {
        self.sync_shared(snapshot);
        let Some(&first) = list.first() else { return 0 };
        self.folders.clear();
        for &rank in list {
            if let Some((chosen, row)) = self.chosen_mut(snapshot, snapshot.order.photos[rank]) { chosen.set(row, true); }
        }
        self.share_range(snapshot, list.iter().map(|&rank| snapshot.order.photos[rank]), false);
        self.anchor = Self::photo(snapshot, snapshot.order.photos[first]);
        self.touch();
        self.len()
    }

    /// [`Choice::range`] over a LIST of the roll's ranks, ascending (the Review panel's own order over the Library, as the
    /// reference's panel walks its displayed feed): the run from the origin to the list's place `target`; the origin is
    /// the anchor if it is on the list, else the outlined photo (`current`, a rank) if it is, else the clicked photo
    /// alone ([`run`] over the list's places). A run with no anchor adopts the outlined photo when it is on the list.
    pub(crate) fn range_in(&mut self, snapshot: &RollSnapshot, list: &[usize], current: Option<usize>, target: usize, add: bool) -> usize {
        self.sync_shared(snapshot);
        let place = |rank: Option<usize>| rank.and_then(|r| list.binary_search(&r).ok());
        let Some(span) = run(list.len(), place(self.anchor_rank(snapshot)), place(current), target) else { return self.len() };
        if !add {
            self.folders.clear();
        }
        for &rank in &list[span.clone()] {
            if let Some((chosen, row)) = self.chosen_mut(snapshot, snapshot.order.photos[rank]) { chosen.set(row, true); }
        }
        self.share_range(snapshot, list[span].iter().map(|&rank| snapshot.order.photos[rank]), add);
        if self.anchor.is_none() {
            if let Some(c) = current.filter(|&c| place(Some(c)).is_some()) {
                self.anchor = Self::photo(snapshot, snapshot.order.photos[c]);
            }
        }
        self.touch();
        self.len()
    }

    /// "Select new / edited" over the Library (`roll_select_new.rs`): the set becomes the photos of `keys` (keys of
    /// `snapshot`'s order, in its order), the anchor on the first, as the photo view's row sets its selection
    /// (`SelectSet::select_all` over its list): the earlier set is replaced. The answer: how many are chosen.
    pub(crate) fn replace(&mut self, snapshot: &RollSnapshot, keys: &[PhotoKey]) -> usize {
        self.sync_shared(snapshot);
        let Some(&first) = keys.first() else { return self.len() };
        self.folders.clear();
        for &key in keys {
            if let Some((chosen, row)) = self.chosen_mut(snapshot, key) { chosen.set(row, true); }
        }
        self.share_range(snapshot, keys.iter().copied(), false);
        self.anchor = Self::photo(snapshot, first);
        self.touch();
        self.len()
    }

    /// Empties the set and drops the anchor (`SelectSet::clear`). The answer: how many were dropped.
    pub(crate) fn clear(&mut self) -> usize {
        let n = self.len();
        self.folders.clear();
        self.anchor = None;
        if n > 0 {
            self.touch();
        }
        n
    }

    /// The chosen photos of `snapshot`'s order, in the roll's order (a group mark's keys). Chosen photos of a folder
    /// that is not in the snapshot are not here: a person never marks what the roll does not show.
    pub(crate) fn keys(&self, snapshot: &RollSnapshot) -> Vec<PhotoKey> {
        let mut ranked: Vec<(usize, PhotoKey)> = Vec::with_capacity(self.len());
        let mut add = |node: &crate::roll_model::Node| {
            let Some(chosen) = self.folders.get(&node.record.folder) else { return };
            let same = Arc::ptr_eq(&chosen.record, &node.record);
            for row in chosen.rows() {
                let row = if same { row as u32 } else {
                    match node.record.named_row(chosen.record.name(row)) { Some(r) => r, None => continue }
                };
                let key = PhotoKey { folder: node.ix, row };
                if let Some(&rank) = snapshot.order.ranks.get(&key) {
                    ranked.push((rank, key));
                }
            }
        };
        if self.is_shared() {
            self.folders.keys().filter_map(|&folder| owner_node(snapshot, folder)).for_each(&mut add);
        } else {
            snapshot.folders.values().for_each(add);
        }
        ranked.sort_unstable_by_key(|&(rank, _)| rank);
        ranked.into_iter().map(|(_, key)| key).collect()
    }

    /// The chosen photos' ranks in `snapshot`'s order, ascending: the Review panel's Selected list in the Library
    /// (`roll_review.rs`). As [`Choice::keys`]: one hash lookup a chosen photo and a sort, so the cost follows the
    /// selection, not the Library.
    pub(crate) fn ranks(&self, snapshot: &RollSnapshot) -> Vec<usize> {
        self.keys(snapshot).iter().map(|key| snapshot.order.ranks[key]).collect()
    }

    /// Every chosen photo by who it is (the Restore offer's and the ask-first question's capture).
    pub(crate) fn photos(&self) -> Vec<Photo> {
        let mut out = Vec::with_capacity(self.len());
        for chosen in self.folders.values() {
            for row in chosen.rows() {
                out.push((chosen.record.folder, chosen.record.name(row).into()));
            }
        }
        out
    }

    /// The Restore pill (`SelectSet::restore_keys_in`): the set becomes the captured photos that are in `snapshot`'s
    /// order now, the anchor dropped. The answer: how many came back.
    pub(crate) fn restore(&mut self, snapshot: &RollSnapshot, photos: &[Photo]) -> usize {
        self.folders.clear();
        self.anchor = None;
        for &key in landing(snapshot, photos).keys() {
            if let Some((chosen, row)) = self.chosen_mut(snapshot, key) {
                chosen.set(row, true);
            }
        }
        self.touch();
        self.len()
    }
}

fn owner_node(snapshot: &RollSnapshot, folder: FolderIx) -> Option<&crate::roll_model::Node> {
    let node = snapshot.folders.get(snapshot.owner_folders.get(&folder)?)?;
    (node.record.folder == folder).then_some(node)
}

/// Where captured photos stand in `snapshot`'s order now (each by its own folder and name; a photo not in the roll is
/// not here): the Restore's dry run and the ask-first question's targets.
pub(crate) fn landing(snapshot: &RollSnapshot, photos: &[Photo]) -> MarkSelection {
    let nodes: HashMap<FolderIx, &crate::roll_model::Node> = snapshot.folders.values().map(|n| (n.record.folder, n)).collect();
    let mut selection = snapshot.marks_by_name(photos.len());
    for (folder, name) in photos {
        if let Some(node) = nodes.get(folder) {
            selection.push_named(node.ix, *folder, name, true);
        }
    }
    selection
}

// ══ THE ROLL'S SIDE: the gestures, the group marks, the question and the Restore pill ══════════════════════════════
//
// - **The gestures** ([`RollView::choose_at`], [`RollView::choose_all`], [`RollView::choose_none`]): a Ctrl, Shift or
//   Ctrl+Shift click on a tile (`roll_open.rs`, a release on the tile the press went down on), Ctrl+A and Ctrl+D (the
//   key ladder's Library arm), Escape after the popups and a pending question ([`escape`], the key ladder's
//   `library-escape`), and a
//   plain click on the roll's empty space (`roll_open.rs`). Refused as the reference's classifier refuses
//   (`sel-gesture-kind`: a dialog, a photo opening), and on Months and Years, which have no tiles, unless the Review
//   panel is open (below, "Who asks"): a person never changes what they cannot see (the main session's D4). A clear of
//   three or more says "Selection cleared (N)" with the Restore pill, as the reference's one clearing body
//   (`selection_clear_offers_restore`).
// - **Who asks** ([`Asker`]): the roll, a tile of the Review panel over the Library, or the open panel.
//   - The roll: its own gestures (the clicks on its tiles and its empty space), Escape, and the keys while the panel is
//     closed. Nothing on Months and Years.
//   - A panel tile (its Ctrl and Shift clicks, `roll_review.rs`, and its menu's rows, `roll_menu.rs`): a panel tile IS
//     seen on Months and Years, so everything on it works there as on Days (the owner, 24 November 2026: "4B"): its
//     gestures, Select / Deselect, Select all, Clear selection and its Restore, the group marks, the group rating and
//     its question's [Yes], the plural Reveal.
//   - The open panel ([`Asker::of_keys`], decided where the key or the window callback arrives): Ctrl+A (the panel's
//     list), Ctrl+D, the mark keys, and the panel's × beside "Selected" and a click on its empty space (both
//     `roll-clear-selection`, as Ctrl+D) while the panel is shown over the Library. The panel shows the selection they
//     change, so they work on Months and Years as on Days (the owner, 24 November 2026, asked about exactly these:
//     "All"). Escape still keeps the selection with the panel open, as on Days and in the photo view.
//   The question and the Restore pill remember who asked ([`LibraryAsk`], [`LibraryRestore`]), so [Yes] and Restore
//   work on Months and Years for what a panel tile or the open panel asked, never for the roll.
// - **A mark key with a selection** ([`group_mark`], from `roll_marks::mark_key`): the reference's bulk rules on the
//   chosen photos, read from the same functions: the flag and reject direction from the whole group
//   (`support::bulk_mark_sets`), Unmark clears both, ONE action and ONE Undo (`library_marks::apply` +
//   `record(.., group: true)`), the counted sentence (`bulk_done_sentence`) or the no-change one (`bulk_no_change`);
//   a rating key ASKS FIRST (`bulk_rate_target`, `bulk_rate_inert`, `bulk_rate_ask`) unless the developer switch
//   "direct bulk rating" is on. The question is the reference's own card and flag (`show_ask_toast`, `arm_bulk_ask`);
//   its subject is captured here by identity ([`LibraryAsk`]) and [`ask_yes`] applies it while the Library shows the
//   same roll and the same selection, as `bulk_ask_verdict` decides for the photo view.
// - **The Restore pill** ([`restore_pill`]): the reference's pill and words over the roll's capture, by identity;
//   retired when the roll ends ([`RollView::leave`]) or the photo view offers its own ([`drop_restore`]).
use super::RollView;
use crate::{library_marks, library_saving::LibraryMark, support, tick::NotifEntry, ui::MainWindow};
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc};

/// The marker in a `support::BulkAsk`'s `dir` that says the question is the Library's (a folder's path never starts
/// with a NUL). Its `generation` is the [`LibraryAsk`]'s serial.
pub(crate) const LIBRARY_ASK: &str = "\u{0}library";

/// `show_transient_toast`'s shape: the card's words, `ms` long.
pub(crate) type Say = Box<dyn Fn(&MainWindow, &str, i32)>;
/// `show_ask_toast`'s shape: the question's words.
pub(crate) type AskCard = Box<dyn Fn(&MainWindow, &str)>;

/// How the roll speaks, through the photo view's own raisers (`main.rs`).
pub(crate) struct Voice {
    /// `show_transient_toast` (the card, `ms` long).
    pub(crate) say: Say,
    /// `show_ask_toast` (the question's card, its own linger).
    pub(crate) ask: AskCard,
}

/// Who asks for the roll's selection (see the section's entry "Who asks").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asker {
    /// The roll's own gestures, and the Library's keys with the Review panel closed: nothing on Months and Years, which
    /// have no tiles (D4).
    Roll,
    /// A tile of the Review panel over the Library (its gestures and its menu's rows): on every cut (the owner's 4B).
    PanelTile,
    /// The Library's keys (Ctrl+A, Ctrl+D, the mark keys) and the panel's own clears (its × beside "Selected", a click
    /// on its empty space) while the Review panel is open over the Library: on every cut, as the panel shows the
    /// selection they change (the owner, 24 November 2026: "All"). Decided where the key or the callback arrives
    /// ([`Asker::of_keys`]).
    OpenPanel,
}

impl Asker {
    /// Whether this asker sees what it would choose in `snapshot` (the roll's tiles, or the panel's).
    pub(crate) fn sees(self, snapshot: &RollSnapshot) -> bool {
        self != Asker::Roll || !snapshot.cards()
    }
    /// Who asks for a key of the Library or a window callback shared by those keys and the panel's clears
    /// (`roll-select-all`, `roll-clear-selection`, `roll_marks::mark_key`): the open panel while the Review panel is
    /// shown over the Library (open, not immersive: the condition [`RollView::choose_all_for`] takes the panel's list
    /// on), else the roll.
    pub(crate) fn of_keys(app: &MainWindow) -> Asker {
        if panel_shown(app) { Asker::OpenPanel } else { Asker::Roll }
    }
}

/// The Review panel is shown over the Library: open and not immersive.
fn panel_shown(app: &MainWindow) -> bool {
    app.get_sel_open() && !app.get_immersive()
}

/// The ask-first question's subject: the photos it names, by identity, what makes them still the same photos, and who
/// asked.
struct LibraryAsk {
    serial: u64,
    photos: Vec<Photo>,
    revision: u64,
    roll: usize,
    asker: Asker,
}

/// The Restore pill's capture, and who cleared the selection.
struct LibraryRestore {
    photos: Vec<Photo>,
    all: Option<Photos>,
    roll: usize,
    asker: Asker,
}

thread_local! {
    static VOICE: RefCell<Option<Rc<Voice>>> = const { RefCell::new(None) };
    static ASK: RefCell<Option<LibraryAsk>> = const { RefCell::new(None) };
    static SERIAL: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static RESTORE: RefCell<Option<LibraryRestore>> = const { RefCell::new(None) };
    static NOTE: RefCell<Option<Rc<AskCard>>> = const { RefCell::new(None) };
}

/// The roll's voice, once, where it is wired (`main.rs`).
pub(crate) fn set_voice(voice: Voice) {
    VOICE.with(|v| *v.borrow_mut() = Some(Rc::new(voice)));
}
/// The roll's way into the bell's list only, once, where it is wired (`library_bridge.rs`:
/// `operation_notices::note_in_list`).
pub(crate) fn set_note(note: AskCard) {
    NOTE.with(|n| *n.borrow_mut() = Some(Rc::new(note)));
}
/// A sentence into the bell's list only, with no card ([`set_note`]): the card on screen stays.
pub(super) fn note(app: &MainWindow, text: &str) {
    if let Some(n) = NOTE.with(|n| n.borrow().clone()) { n(app, text); }
}
pub(super) fn say(app: &MainWindow, text: &str) {
    say_for(app, text, 5_000);
}
pub(super) fn say_for(app: &MainWindow, text: &str, ms: i32) {
    if let Some(v) = VOICE.with(|v| v.borrow().clone()) { (v.say)(app, text, ms); }
}

/// Escape on the bare Library (`library-escape`, the key ladder's Library arm past its full-view exit; and the photo
/// view's `escape-pressed` while the Library is shown): the photo view's ladder on the roll, one press each: the open
/// popup closes, else a pending question is a silent No (`main.rs`, `escape_popups_then_ask`), else the roll's
/// selection ends (three or more with the Restore pill). Never the hidden photo view's selection.
pub(crate) fn escape(app: &MainWindow, roll: &Rc<RefCell<RollView>>) {
    // The Review panel's large preview over the Library goes first and alone, as the photo view's Escape hides its
    // card before anything else (`EscRoute::HidePreview`); it stays away until the pointer moves on.
    if app.get_sel_preview_shown() && app.get_lib_hover_preview_live() {
        if let Ok(mut view) = roll.try_borrow_mut() { view.review_preview_escape(); }
        return;
    }
    if crate::escape_popups_then_ask(app) {
        return;
    }
    // With the Review panel open the selection stays, as in the photo view (its `esc_clears_selection`).
    if !support::esc_clears_selection(false, false, app.get_sel_open()) {
        return;
    }
    if let Ok(mut view) = roll.try_borrow_mut() {
        view.choose_none_for(app, Asker::Roll); // the panel is closed here: the roll asks
    }
}

/// R57 R6: the surface the person has just left (the Library when `library_left`, else the photo view) takes its
/// standing rating question and its Restore pill with it, the card and its buttons together, as the window's tick sees
/// `library-mounted` change (the title bar's Photo / Library switch, a photo opened from the roll, whichever way). The
/// shared selection stays. Each surface owns its offer. An awaited answer of the Library's "Select new / edited" will
/// not be applied once the Library is left, and says so when it ends (`roll_select_new.rs`).
pub(crate) fn surface_left(app: &MainWindow, library_left: bool) {
    if library_left { super::select_new::left(); }
    // The photo menu on a roll tile goes with the Library (`roll_menu.rs`): it never acts on a roll photo from the
    // photo view.
    if library_left && crate::photo_menu::opened(app).is_some_and(|(s, _)| s.library()) {
        if app.get_ctx_open() { app.set_ctx_open(false); }
        if app.get_sel_ctx_open() { app.set_sel_ctx_open(false); } // the Review tile's menu over the Library
    }
    let mut retired = false;
    if app.get_toast_bulk_ask() && support::bulk_ask_matches(|ask| (ask.dir == LIBRARY_ASK) == library_left) {
        let _ = support::clear_bulk_ask(app);
        if library_left { ASK.with(|a| a.borrow_mut().take()); }
        retired = true;
    }
    if app.get_toast_restore() && RESTORE.with(|r| r.borrow().is_some()) == library_left {
        if library_left { drop_restore(); }
        app.set_toast_restore(false);
        retired = true;
    }
    if retired {
        app.invoke_dismiss_toast(); // the × path: the card goes with its buttons
    }
}

/// The photo view offered its own Restore (`Shared::offer_restore`): the roll's capture is no longer the pill's.
pub(crate) fn drop_restore() {
    RESTORE.with(|r| r.borrow_mut().take());
}

impl RollView {
    /// The roll's choice (`None`: no roll).
    pub(crate) fn choice(&self) -> Option<&Choice> {
        self.session.as_ref().map(|s| &s.choice)
    }
    /// The snapshot a gesture acts on: the shown one, while no dialog is up and no photo is opening, and while `asker`
    /// sees what it chooses (the roll: tiles, not the cards of Months and Years; a panel tile: always).
    pub(super) fn choosing(&mut self, app: &MainWindow, asker: Asker) -> Option<Arc<RollSnapshot>> {
        if app.get_modal_open() || app.get_opening_photo() {
            return None;
        }
        let s = self.session.as_mut()?;
        let snapshot = s.shown.clone().filter(|s| asker.sees(s))?;
        s.choice.sync(&snapshot);
        Some(snapshot)
    }
    /// A Ctrl (toggle), Shift (run, replacing) or Ctrl+Shift (run, adding) click on the tile at `item` of `snapshot`.
    pub(crate) fn choose_at(&mut self, app: &MainWindow, snapshot: &Arc<RollSnapshot>, item: usize, ctrl: bool, shift: bool) {
        let Some(shown) = self.choosing(app, Asker::Roll) else { return };
        if !Arc::ptr_eq(&shown, snapshot) || !(ctrl || shift) { return; }
        let Some(key) = shown.photo_for_item(item) else { return };
        let Some(&rank) = shown.order.ranks.get(&key) else { return };
        let s = self.session.as_mut().expect("choosing has a session");
        let current = s.current.rank(&shown);
        if ctrl && !shift {
            s.choice.toggle(&shown, key);
        } else {
            s.choice.range(&shown, current, rank, ctrl);
        }
        self.chosen_changed(app);
    }
    /// Ctrl+A (`roll-select-all`): every photo in the roll at this moment (the main session's D2 a), or the panel's
    /// list while the Review panel is open; asked as [`Asker::of_keys`] (with the panel open, on Months and Years too).
    pub(crate) fn choose_all(&mut self, app: &MainWindow) {
        self.choose_all_for(app, Asker::of_keys(app));
    }
    /// Select all, asked by `asker` (Ctrl+A: [`Asker::of_keys`]; the roll tile's menu: the roll; the panel tile's menu:
    /// the panel tile).
    pub(crate) fn choose_all_for(&mut self, app: &MainWindow, asker: Asker) {
        let Some(shown) = self.choosing(app, asker) else { return };
        // With the Review panel open over the Library, Ctrl+A takes the panel's list, as the reference's
        // `select-all-displayed` takes its panel's (`roll_review.rs`); an empty list: nothing, as the reference.
        let panel = panel_shown(app).then(|| self.review_list().map(<[usize]>::to_vec)).flatten();
        let s = self.session.as_mut().expect("choosing has a session");
        let n = match panel {
            Some(list) => s.choice.select_ranks(&shown, &list),
            None => s.choice.select_all(&shown),
        };
        if n > 0 {
            self.chosen_changed(app);
        }
    }
    /// `roll-clear-selection` (Ctrl+D, the Review panel's × beside "Selected", a click on the panel's empty space): the
    /// selection ends, three or more say so with Restore; asked as [`Asker::of_keys`] (with the panel open, on Months
    /// and Years too). Escape and a click on the roll's empty space ask as the roll ([`escape`], `roll_open.rs`).
    pub(crate) fn choose_none(&mut self, app: &MainWindow) {
        self.choose_none_for(app, Asker::of_keys(app));
    }
    /// Clear selection, asked by `asker` (its Restore remembers who: [`restore_pill`]).
    pub(crate) fn choose_none_for(&mut self, app: &MainWindow, asker: Asker) {
        if self.choosing(app, asker).is_none() { return; }
        let roll = self.cancelled;
        let s = self.session.as_mut().expect("choosing has a session");
        if s.choice.selection.as_ref().map_or_else(|| s.choice.is_empty(), |selection| selection.photos.borrow().is_empty()) { return; }
        let photos = s.choice.photos();
        let all = s.choice.selection.as_ref().map(|selection| selection.clear());
        let local = s.choice.clear();
        let n = all.as_ref().map_or(local, Photos::len);
        if let Some(shown) = s.shown.as_ref() { s.choice.sync_shared(shown); }
        self.chosen_changed(app);
        if support::selection_clear_offers_restore(n, true) {
            say_for(app, &support::selection_cleared_toast(n), 10_000); // `Shared::offer_restore`'s linger
            // After the card: raising a card takes the pill down (`show_transient_toast`), as `Shared::offer_restore` does.
            app.set_toast_restore(true);
            RESTORE.with(|r| *r.borrow_mut() = Some(LibraryRestore { photos, all, roll, asker }));
        }
    }
    /// "SELECT NEW / EDITED" LANDS (`roll_select_new.rs`): the chosen photos become `keys` (keys of the shown list, in its
    /// order), asked by `asker`, as the photo view's row sets its selection (`review_selection.rs`, `select-new-edited`):
    /// the earlier choice is replaced; when three or more of it are dropped, `words` come with its Restore pill
    /// (`Shared::offer_restore`'s rule and 10 s linger), else `words` alone for the row's 6.5 s. With `quiet` (another
    /// card is on screen) `words` go into the bell's list only ([`note`]): no card and no Restore pill, and the card on
    /// screen keeps what it holds and acts on (a Restore card there keeps its own saved selection; the rating question's
    /// [Yes] still rates the photos it captured). `false`: nothing can be chosen now
    /// (a dialog, a photo opening, or the asker does not see the shown list), and nothing is said.
    pub(super) fn choose_these(&mut self, app: &MainWindow, asker: Asker, keys: &[crate::head_service::PhotoKey], words: &str, quiet: bool) -> bool {
        let Some(shown) = self.choosing(app, asker) else { return false };
        let roll = self.cancelled;
        let s = self.session.as_mut().expect("choosing has a session");
        // The earlier choice, and how much of it the new one keeps (the photo view's `lost`, over the whole selection).
        let photos = s.choice.photos();
        let all = s.choice.selection.as_ref().map(|selection| selection.photos.borrow().clone());
        let before = all.as_ref().map_or(photos.len(), Photos::len);
        let kept = keys.iter().filter(|&&key| s.choice.contains(&shown, key)).count();
        let was = s.choice.revision();
        s.choice.replace(&shown, keys);
        let now = s.choice.revision();
        self.chosen_changed(app);
        let lost = before.saturating_sub(kept);
        if quiet {
            // The rating question on screen keeps acting on the photos it captured: this change is not the person's, so
            // its [Yes] does not take it for a moved selection (`ask_yes`'s `revision` term).
            ASK.with(|a| if let Some(ask) = a.borrow_mut().as_mut().filter(|ask| ask.roll == roll && ask.revision == was) {
                ask.revision = now;
            });
            note(app, words);
        } else if support::selection_clear_offers_restore(lost, true) {
            say_for(app, words, 10_000);
            // After the card: raising a card takes the pill down (`show_transient_toast`).
            app.set_toast_restore(true);
            RESTORE.with(|r| *r.borrow_mut() = Some(LibraryRestore { photos, all, roll, asker }));
        } else {
            say_for(app, words, 6_500);
        }
        true
    }
    /// After the choice changed: the hovered tile's fact for the overlay, and a frame (the picture's rims).
    pub(crate) fn chosen_changed(&mut self, app: &MainWindow) {
        self.hover_chosen(app);
        if app.get_library_mounted() { app.window().request_redraw(); }
    }
    /// `roll-hover-chosen`: the hovered tile's photo is chosen (the overlay leaves out its white frame and its dark
    /// lift there, as `GridThumb` does on a selected tile).
    pub(crate) fn hover_chosen(&self, app: &MainWindow) {
        let on = self.hover.photo(app).is_some_and(|key| self.session.as_ref().is_some_and(|s| {
            s.shown.as_deref().is_some_and(|shown| !shown.cards() && s.choice.contains(shown, key))
        }));
        if app.get_roll_hover_chosen() != on { app.set_roll_hover_chosen(on); }
    }
    /// The group a mark key or a counted row acts on: the chosen photos of the shown snapshot, while there are any
    /// (`None`: the key marks the outlined photo, as without a selection), and while `asker` sees them: the roll's keys
    /// with the Review panel closed mark nothing on the cards of Months and Years (P14 and D4: an empty group); a panel
    /// tile's rows (4B) and the keys with the panel open ("All") mark them there too.
    pub(super) fn group_target(&mut self, app: &MainWindow, asker: Asker) -> Option<MarkSelection> {
        let s = self.session.as_mut()?;
        let snapshot = s.shown.clone()?;
        s.choice.sync(&snapshot);
        if s.choice.is_empty() { return None; }
        if !asker.sees(&snapshot) { return Some(snapshot.marks_by_name(0)); }
        let _ = app;
        Some(snapshot.chosen_marks(&s.choice))
    }
    /// The Restore pill's capture is retired with the roll it was about.
    pub(super) fn retire_restore(&self, app: &MainWindow) {
        let roll = self.cancelled;
        let stale = RESTORE.with(|r| r.borrow().as_ref().is_some_and(|c| c.roll == roll));
        if stale {
            drop_restore();
            if app.get_toast_restore() { app.set_toast_restore(false); }
        }
    }
}

/// The roll bits of a photo as the reference's review byte (flag / reject) and rating: what its tile SHOWS. Only the
/// rows read it (the measuring row's floor); a decision reads the saved values ([`group_values`]).
#[cfg(test)]
fn reference_marks<'a>(photos: impl Iterator<Item = crate::roll_model::MarkPhoto<'a>>) -> (Vec<u8>, Vec<i32>) {
    photos.map(|photo| {
        let bits = photo.node().record.marks(photo.key().row as usize);
        let r = super::marks::review_of(bits);
        (r.mark, r.rating)
    }).unzip()
}

/// The chosen photos' values for the group's direction, its "nothing to change" answer and its rating question (R57 R5,
/// R61 A1), each as (flag or reject, stars): what each photo's folder holds in its own review data, through the saving
/// manager as the mark itself reads and changes it ([`crate::library_saving::LibrarySaving::values_many`]), NEVER what its
/// tile shows. A tile's badge is not the saved value: a folder's badges are read once a walk and only when one of its
/// tiles came into view, a read writes only the photos its review file names, and a page of 128 badge bytes exists as
/// soon as ONE of its photos was read or edited, so "shows no mark" says nothing about a photo. Only a photo whose
/// folder refuses (its review data cannot be read: the mark is refused too, and P6's notice says so), or whose session
/// knows it has gone, counts as its tile shows it.
pub(super) fn group_values(selection: &MarkSelection) -> (Vec<u8>, Vec<i32>) {
    let saved = crate::library_persistence::sessions().map(|s| s.borrow_mut().values_many(selection)).unwrap_or_default();
    selection.photos().enumerate().map(|(i, photo)| {
        let r = saved.get(i).copied().flatten()
            .unwrap_or_else(|| super::marks::review_of(photo.node().record.marks(photo.key().row as usize)));
        (r.mark, r.rating)
    }).unzip()
}

/// One group action on the chosen photos: through the manager, the badges, ONE record, the sentence.
pub(crate) fn group_act(app: &MainWindow, roll: &Rc<RefCell<RollView>>, selection: &MarkSelection,
    marks: &[LibraryMark], verb: &'static str, word: &str, rating: Option<i32>, quiet_if_empty: bool,
    notices: &RefCell<Vec<NotifEntry>>) -> Option<library_marks::Marked> {
    let total = selection.keys().len();
    let marked = library_marks::apply(selection, marks)?;
    if let Ok(mut view) = roll.try_borrow_mut() {
        view.marked(app, &marked);
    }
    library_marks::record(&marked, verb, true);
    if let Some(words) = library_marks::refused_words(&marked.refused) {
        notices.borrow_mut().push(NotifEntry::warn(words, std::time::Instant::now()));
    }
    let applied = marked.changed.len();
    if applied == 0 && (quiet_if_empty || !marked.refused.is_empty()) {
        // The bar's empty clears are silent. Refused folders always get their own notice above,
        // never an "already ..." sentence claiming they hold the mark.
        return Some(marked);
    }
    let sentence = match (applied, rating) {
        (0, _) => support::bulk_no_change(word, total),
        (n, Some(stars)) => support::bulk_rate_done(n, stars),
        (n, None) => support::bulk_done_sentence(word, n),
    };
    say(app, &sentence);
    Some(marked)
}

/// A mark key with a selection (`roll_marks::mark_key`, asked as [`Asker::of_keys`]): the reference's bulk rules on the
/// chosen photos; a rating's question remembers `asker`.
pub(crate) fn group_mark(app: &MainWindow, roll: &Rc<RefCell<RollView>>, selection: MarkSelection,
    ask: super::MarkAsk, asker: Asker, notices: &RefCell<Vec<NotifEntry>>) -> Option<library_marks::Marked> {
    group_mark_with(app, roll, selection, ask, app.get_same_key_clear(), support::BulkArmSource::Keys, asker, notices)
}

/// [`group_mark`] with the rating's re-press rule, the question's source and who asked given: the keys pass the person's
/// same-key-clear setting, `Keys` and their asker ([`Asker::of_keys`]); the photo menu's star row passes true and
/// `Actions`, as the reference's `bulk-rate-ask` does, and the menu's asker (`roll_menu.rs`). The question remembers who
/// asked ([`ask_yes`]).
pub(crate) fn group_mark_with(app: &MainWindow, roll: &Rc<RefCell<RollView>>, selection: MarkSelection,
    ask: super::MarkAsk, same_key_clear: bool, via: support::BulkArmSource, asker: Asker, notices: &RefCell<Vec<NotifEntry>>)
    -> Option<library_marks::Marked> {
    use super::MarkAsk;
    let keys = selection.keys();
    if keys.is_empty() {
        return None; // Months and Years, or every chosen photo has left the roll's order
    }
    // Only toggles and ratings need to read the group before applying the action. A bar press
    // already carries the direction its title promised, even if the saved values arrived since.
    let toggle = |bit| {
        let (marks, _) = group_values(&selection);
        support::bulk_mark_sets(&(0..keys.len()).collect::<Vec<_>>(), &marks, bit)
    };
    match ask {
        MarkAsk::Flag | MarkAsk::BarFlag(_) => {
            let sets = if let MarkAsk::BarFlag(set) = ask { set } else { toggle(crate::MARK_FLAG) };
            group_act(app, roll, &selection, &[LibraryMark::Flag(sets)], "Flag",
                if sets { "Flagged" } else { "Unflagged" }, None, false, notices)
        }
        MarkAsk::Reject | MarkAsk::BarReject(_) => {
            let sets = if let MarkAsk::BarReject(set) = ask { set } else { toggle(crate::MARK_REJECT) };
            group_act(app, roll, &selection, &[LibraryMark::Reject(sets)], "Reject",
                if sets { "Rejected" } else { "Un-rejected" }, None, false, notices)
        }
        MarkAsk::Unmark | MarkAsk::BarUnmark => group_act(app, roll, &selection, &[LibraryMark::Flag(false), LibraryMark::Reject(false)],
            "Clear", "Unmarked", None, ask == MarkAsk::BarUnmark, notices),
        MarkAsk::Rate(_) | MarkAsk::BarClearRating => {
            // `bulk_rate_request`: the direction from the whole group and the person's same-key-clear setting.
            let pressed = if let MarkAsk::Rate(n) = ask { n } else { 0 };
            let (_, rv) = group_values(&selection);
            let all: Vec<usize> = (0..keys.len()).collect();
            let uniform = support::uniform_rating(&all, &rv);
            let target = support::bulk_rate_target(pressed, uniform, same_key_clear);
            if let Some(msg) = support::bulk_rate_inert(keys.len(), target, uniform) {
                if ask != MarkAsk::BarClearRating { say(app, &msg); }
                return None;
            }
            if app.get_direct_bulk_rating() {
                let _ = support::clear_bulk_ask(app); // the developer switch applies; it does not report
                return group_act(app, roll, &selection, &[LibraryMark::Rating(target)], "Rating", "", Some(target),
                    ask == MarkAsk::BarClearRating, notices);
            }
            let voice = VOICE.with(|v| v.borrow().clone())?;
            // The reference's write order: the card first (it tears down any earlier question), the capture second.
            (voice.ask)(app, &support::bulk_rate_ask(keys.len(), target));
            let serial = SERIAL.with(|s| { s.set(s.get().wrapping_add(1)); s.get() });
            let (photos, revision, roll_id) = {
                let view = roll.borrow();
                let choice = view.choice()?;
                let photos = selection.photos().map(|p| {
                    let record = &p.node().record;
                    (record.folder, record.name(p.key().row as usize).into())
                }).collect();
                (photos, choice.revision(), view.cancelled)
            };
            ASK.with(|a| *a.borrow_mut() = Some(LibraryAsk { serial, photos, revision, roll: roll_id, asker }));
            support::arm_bulk_ask(app, support::BulkAsk {
                stars: target, targets: vec![0; keys.len()], select_gen: revision, generation: serial,
                dir: LIBRARY_ASK.to_owned(), via,
            });
            None
        }
    }
}

/// [Yes] on the Library's question (`photo_marks.rs`, `on_bulk_rate_yes`, when the capture's `dir` is [`LIBRARY_ASK`]): the
/// reference's verdict (`bulk_ask_verdict`) on the roll: not armed (the Library not shown, no selection, or Months or
/// Years for a question the roll's keys asked with the Review panel closed; a question a panel tile asked, 4B, or a key
/// with the panel open, "All", stays armed there) says the reference's "Not applied" sentence; a subject that moved on
/// (another selection, another roll)
/// says `bulk_ask_stale`; otherwise the captured photos get the rating, ONE action.
pub(crate) fn ask_yes(app: &MainWindow, roll: &Rc<RefCell<RollView>>, ask: &support::BulkAsk, notices: &RefCell<Vec<NotifEntry>>) {
    let Some(capture) = ASK.with(|a| a.borrow_mut().take()).filter(|c| c.serial == ask.generation) else { return };
    let (armed, current, snapshot) = {
        let Ok(view) = roll.try_borrow() else { return };
        let snapshot = view.session.as_ref().and_then(|s| s.shown.clone());
        let armed = app.get_library_mounted() && snapshot.as_ref().is_some_and(|s| capture.asker.sees(s))
            && view.choice().is_some_and(|c| !c.is_empty());
        let current = view.cancelled == capture.roll && view.choice().is_some_and(|c| c.revision() == capture.revision);
        (armed, current, snapshot)
    };
    if !armed {
        say(app, crate::i18n::tr("Not applied — bulk editing is no longer armed"));
        return;
    }
    let Some(snapshot) = snapshot.filter(|_| current) else {
        say(app, &support::bulk_ask_stale());
        return;
    };
    let selection = landing(&snapshot, &capture.photos);
    if selection.keys().is_empty() {
        say(app, &support::bulk_no_change("", 0));
        return;
    }
    group_act(app, roll, &selection, &[LibraryMark::Rating(ask.stars)], "Rating", "", Some(ask.stars), false, notices);
}

/// The Restore pill (`review_selection.rs`, `on_restore_selection`, first): `true` when the pill was the roll's offer. It
/// restores on what the clearing asker sees (a clear by a panel tile's row, 4B, or by Ctrl+D or the panel's own clears
/// with the panel open, "All", restores on Months and Years too). The
/// reference's checks and words: a capture about another roll says "That selection belonged to another folder", one
/// whose photos are all gone says "Those photos are no longer in this folder", else the set comes back and says how
/// many ("Selection restored (N)", or "(N of M - the rest …)").
pub(crate) fn restore_pill(app: &MainWindow, roll: &Rc<RefCell<RollView>>) -> bool {
    let Some(capture) = RESTORE.with(|r| r.borrow_mut().take()) else { return false };
    app.invoke_dismiss_toast();
    let Ok(mut view) = roll.try_borrow_mut() else { return true };
    let snapshot = view.session.as_ref().and_then(|s| s.shown.clone()).filter(|s| capture.asker.sees(s));
    let Some(snapshot) = snapshot.filter(|_| view.cancelled == capture.roll) else {
        app.set_toast_restore(false);
        say(app, crate::i18n::tr("That selection belonged to another folder"));
        return true;
    };
    let total = capture.all.as_ref().map_or(capture.photos.len(), Photos::len);
    let mut all = capture.all;
    if let Some(photos) = &mut all {
        for (folder, name) in &capture.photos {
            let exists = owner_node(&snapshot, *folder).is_some_and(|node| {
                node.record.named_row(name).is_some() || node.record.state != crate::library_record::FolderState::Complete
            });
            if !exists { photos.remove(*folder, name); }
        }
    }
    let available = all.as_ref().map_or_else(|| landing(&snapshot, &capture.photos).keys().len(), Photos::len);
    if available == 0 {
        app.set_toast_restore(false);
        say(app, crate::i18n::tr("Those photos are no longer in this folder"));
        return true;
    }
    let applied = view.session.as_mut().map_or(0, |s| {
        if let Some(photos) = all {
            s.choice.anchor = None;
            s.choice.selection.as_ref().expect("the selection was shared when cleared").edit(|current| *current = photos);
            s.choice.sync(&snapshot);
            available
        } else {
            s.choice.restore(&snapshot, &capture.photos)
        }
    });
    view.chosen_changed(app);
    drop(view);
    say(app, &support::selection_restored_toast(applied, total));
    true
}

/// The reference's review byte of a roll photo (the measuring row's direction input, as `group_mark` builds it).
#[cfg(test)]
pub(crate) fn test_mark(photo: crate::roll_model::MarkPhoto<'_>) -> u8 {
    reference_marks(std::iter::once(photo)).0[0]
}

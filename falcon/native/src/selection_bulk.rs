//! The multi-selection and what it acts on: `SelectSet`, ranges and jump rows, the displayed order, the bulk ask and its
//! verdict, the labels and sentences of the bulk rows, the photo menu's header and the Out panel (its targets and
//! export list), the delete ask's words, and the toast timings and selection hints.
use super::*;
use crate::one_selection::{Photo, Photos, Selection};
use std::{cell::{Cell, OnceCell, RefCell}, rc::Rc};

// ---------------- the transient SELECTION working set (v0.8.129, the selection round) ----------------

/// v0.8.129 (spec 2.5 R-A) -- THE MULTI-SELECT WORKING SET, and why it is NOT a mark bit.
///
/// The round's first design stored "selected" as `MARK_SELECT = 0b100` inside the per-shot `marks`
/// vector (the bit really is free). The verify pass killed it: [`apply_selection`] REBUILDS every
/// mark byte from the booleans in the folder JSON, and it runs inside `apply_scan` -- which re-enters
/// on EVERY post-op rescan (delete, move-rejects, undo-move, recover, and every sort pick). The bit
/// would have been wiped mid-cull, violating the ruled lifetime ("survives within the folder"), and
/// five independent mark-writer families (flag / reject / unmark / undo / redo / delete-confirm)
/// would have clobbered it besides.
///
/// So the set lives OUTSIDE the marks, with a small API that is its ONLY writer. The flag/reject/
/// rating/undo machinery cannot touch it BY CONSTRUCTION -- which is the whole point: the nine-site
/// bit-preserving-closure repair the design doc specified is not needed and is not done.
///
/// This is the photo list's projection of the window's selection plus its own range anchor.
/// A same-folder relisting carries its visible selection by file basenames. Selection changes
/// invalidate `select_gen`, independently of the generation that persists review marks.
#[derive(Default)]
pub(crate) struct SelectSet {
    set: RefCell<HashSet<usize>>,
    anchor: Cell<Option<usize>>,
    scope: Option<PhotoScope>,
}

type NamePositions = HashMap<crate::identity::FolderIx, HashMap<Box<str>, usize>>;

struct PhotoScope {
    selection: Rc<Selection>,
    generation: Rc<Cell<u64>>,
    shots: Arc<Vec<Shot>>,
    index: Arc<crate::identity::ShotIndex>,
    positions: OnceCell<NamePositions>,
    seen: Cell<u64>,
    cleared: Cell<u64>,
}

impl PhotoScope {
    fn photo(&self, i: usize) -> Option<Photo> {
        Some((self.index.folder_at(i)?, self.shots.get(i)?.name.as_str().into()))
    }

    fn positions(&self) -> &NamePositions {
        self.positions.get_or_init(|| {
            let mut names = NamePositions::new();
            for (i, shot) in self.shots.iter().enumerate() {
                if let Some(folder) = self.index.folder_at(i) {
                    names.entry(folder).or_default().insert(shot.name.as_str().into(), i);
                }
            }
            names
        })
    }

    fn project(&self, photos: &Photos) -> HashSet<usize> {
        if photos.is_empty() { return HashSet::new(); }
        if let crate::identity::ListFolders::One(folder) = self.index.folders() {
            let Some(names) = photos.in_folder(folder) else { return HashSet::new() };
            let Some(positions) = self.positions().get(&folder) else { return HashSet::new() };
            return names.iter().filter_map(|name| positions.get(name.as_ref()).copied()).collect();
        }
        let positions = self.positions();
        photos.folders().flat_map(|(folder, names)| {
            let here = positions.get(&folder);
            names.iter().filter_map(move |name| here?.get(name.as_ref()).copied())
        }).collect()
    }
}

pub(crate) struct SelectionCapture {
    pub(crate) photos: Photos,
    pub(crate) local: Vec<(Photo, SelKey)>,
}

impl SelectionCapture {
    pub(crate) fn len(&self) -> usize { self.photos.len() }
    pub(crate) fn is_empty(&self) -> bool { self.photos.is_empty() }
}

impl SelectSet {
    pub(crate) fn land(
        &mut self, selection: Rc<Selection>, generation: Rc<Cell<u64>>, shots: Arc<Vec<Shot>>,
        index: Arc<crate::identity::ShotIndex>,
    ) {
        self.anchor.set(None);
        let scope = PhotoScope {
            seen: Cell::new(selection.revision.get()), cleared: Cell::new(selection.cleared.get()),
            selection, generation, shots, index, positions: OnceCell::new(),
        };
        *self.set.get_mut() = scope.project(&scope.selection.photos.borrow());
        self.scope = Some(scope);
    }

    pub(crate) fn sync(&self) -> bool {
        let Some(scope) = &self.scope else { return false };
        let revision = scope.selection.revision.get();
        if scope.seen.get() == revision { return false; }
        if scope.cleared.replace(scope.selection.cleared.get()) != scope.selection.cleared.get() {
            self.anchor.set(None);
        }
        *self.set.borrow_mut() = scope.project(&scope.selection.photos.borrow());
        scope.seen.set(revision);
        scope.generation.set(scope.generation.get().wrapping_add(1));
        true
    }

    fn edit(&self, f: impl FnOnce(&PhotoScope, &mut Photos)) {
        if let Some(scope) = &self.scope {
            scope.selection.edit(|photos| f(scope, photos));
            scope.seen.set(scope.selection.revision.get());
        }
    }

    pub(crate) fn capture(&self) -> SelectionCapture {
        self.sync();
        match &self.scope {
            Some(scope) => SelectionCapture {
                photos: scope.selection.photos.borrow().clone(),
                local: self.set.borrow().iter().filter_map(|&i| {
                    let photo = scope.photo(i)?;
                    let key = SelKey { folder: photo.0, files: shot_basenames(&scope.shots[i]) };
                    Some((photo, key))
                }).collect(),
            },
            None => SelectionCapture { photos: Photos::default(), local: Vec::new() },
        }
    }

    pub(crate) fn remap_capture(&self, mut capture: SelectionCapture) -> Photos {
        let Some(scope) = &self.scope else { return capture.photos };
        let local = capture.local.into_iter().map(|(photo, key)| {
            capture.photos.remove(photo.0, &photo.1);
            key
        }).collect::<Vec<_>>();
        capture.photos.extend(carried_places(&local, &scope.shots, &scope.index.folders())
            .into_iter().filter_map(|i| scope.photo(i)));
        capture.photos
    }

    pub(crate) fn remap_member(&self, folder: crate::identity::FolderIx, shots: &[Shot]) {
        self.sync();
        let Some(scope) = &self.scope else { return };
        let chosen = self.set.borrow().iter().copied().filter(|&i| scope.index.folder_at(i) == Some(folder))
            .map(|i| &scope.shots[i]).collect::<Vec<_>>();
        if chosen.is_empty() { return; }
        let keys = chosen.iter().map(|shot| SelKey { folder, files: shot_basenames(shot) }).collect::<Vec<_>>();
        let kept = carried_places(&keys, shots, &crate::identity::ListFolders::One(folder));
        scope.selection.edit(|photos| {
            for shot in chosen { photos.remove(folder, &shot.name); }
            photos.extend(kept.into_iter().map(|i| (folder, shots[i].name.as_str().into())));
        });
    }

    pub(crate) fn restore_selection(&mut self, photos: Photos) -> usize {
        let n = photos.len();
        self.anchor.set(None);
        if let Some(scope) = &self.scope {
            scope.selection.edit(|current| *current = photos);
            self.sync();
        }
        n
    }

    pub(crate) fn len(&self) -> usize {
        self.sync();
        self.set.borrow().len()
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub(crate) fn contains(&self, i: usize) -> bool {
        self.sync();
        self.set.borrow().contains(&i)
    }
    /// A window move retains the origin of a later Shift-click by the identity of that photo.
    pub(crate) fn restore_anchor(&mut self, anchor: Option<usize>) { self.anchor.set(anchor); }
    pub(crate) fn anchor(&self) -> Option<usize> {
        self.sync();
        self.anchor.get()
    }
    /// Ctrl/Cmd+click: toggle ONE index. It becomes the anchor either way (the ruled gesture table:
    /// "toggle ... it becomes the anchor") -- including on a DESELECT, so a range started from a
    /// photo you just unselected still ranges from where you clicked.
    pub(crate) fn toggle(&mut self, i: usize) -> bool {
        self.sync();
        let set = self.set.get_mut();
        let now = if set.remove(&i) {
            false
        } else {
            set.insert(i);
            true
        };
        self.anchor.set(Some(i));
        self.edit(|scope, photos| if let Some(photo) = scope.photo(i) {
            if now { photos.insert(photo); } else { photos.remove(photo.0, &photo.1); }
        });
        now
    }
    /// Shift+click: REPLACE the set with the origin->`target` span in DISPLAYED order. The anchor
    /// deliberately does NOT move, so a second Shift+click re-ranges from the same origin (the
    /// standard file-manager grammar).
    ///
    /// v0.8.135 (W12): `current` is the photograph on the stage — the origin a START-END range uses
    /// when no anchor exists (see [`range_span`]).
    pub(crate) fn set_range(&mut self, order: &[usize], current: Option<usize>, target: usize) -> usize {
        let span = range_span(order, self.anchor(), current, target);
        self.replace(&span);
        self.adopt_origin(order, current);
        self.len()
    }
    /// Ctrl+Shift+click: ADD the span without clearing. Anchor unchanged, same reason as above.
    pub(crate) fn add_range(&mut self, order: &[usize], current: Option<usize>, target: usize) -> usize {
        let span = range_span(order, self.anchor(), current, target);
        self.set.get_mut().extend(span.iter().copied());
        self.edit(|scope, photos| photos.extend(span.iter().filter_map(|&i| scope.photo(i))));
        self.adopt_origin(order, current);
        self.len()
    }
    /// v0.8.135 (W12): a START-END range RECORDS the photograph it started from.
    ///
    /// Without this the anchor would still be `None` after the range, and the ruling's second half —
    /// "after any range, the anchor persists for additive ranges" — would hold only by the accident
    /// that a range does not navigate, so `current` happened to still be the origin. Browse away
    /// between the two clicks and a Ctrl+Shift+click would have extended from the NEW current photo
    /// instead of from where the range began. Adopting only when there is no anchor is what keeps
    /// the file-manager rule intact: an anchor set by a Ctrl+click is never overwritten by a range.
    fn adopt_origin(&mut self, order: &[usize], current: Option<usize>) {
        if self.anchor.get().is_none() {
            if let Some(c) = current {
                if order.contains(&c) {
                    self.anchor.set(Some(c));
                }
            }
        }
    }
    /// Ctrl+A: select every DISPLAYED photo. The anchor moves to the FIRST displayed index so a
    /// following Shift+click ranges from the top of what was just selected rather than from a stale
    /// click that may no longer be displayed.
    pub(crate) fn select_all(&mut self, order: &[usize]) -> usize {
        self.sync();
        self.replace(order);
        self.anchor.set(order.first().copied());
        self.len()
    }

    fn replace(&mut self, order: &[usize]) {
        *self.set.get_mut() = order.iter().copied().collect();
        self.edit(|scope, photos| {
            *photos = Photos::default();
            photos.extend(order.iter().filter_map(|&i| scope.photo(i)));
        });
    }

    /// Clear + anchor reset. Returns how many were dropped (the recovery toast's N).
    pub(crate) fn clear(&mut self) -> usize {
        let n = if let Some(scope) = &self.scope {
            let n = scope.selection.clear().len();
            scope.seen.set(scope.selection.revision.get());
            scope.cleared.set(scope.selection.cleared.get());
            n
        } else { self.set.get_mut().len() };
        self.set.get_mut().clear();
        self.anchor.set(None);
        n
    }
    /// v0.8.131 (F-P10) — THE CARRIED KEY IS THE PHOTOGRAPH'S FILES, NOT ITS DISPLAY NAME.
    ///
    /// `Shot.name` is DERIVED and unstable across a rescan, in two shapes the audit found:
    ///   (a) multiplicity collapse — `S.JPG` + `S.TIF` scan as shots "S.jpg"/"S.tif"; delete the
    ///       JPG and the survivor rescans as bare "S", so the carried "S.tif" matched nothing and
    ///       a surviving photograph silently left the selection;
    ///   (b) worse — disambiguation suffixes MIGRATE: delete `A.tif` from {A.tif, "A.tif (2)"} and
    ///       the survivor rescans AS "A.tif", so a carried name that addressed the DELETED shot now
    ///       matches a DIFFERENT photograph, which a bulk delete or rating would then act on.
    ///
    /// File basenames are the stable atoms: they are exactly what delete and copy act on, they
    /// partition across shots, and they cannot migrate. One entry PER PHOTO — so the entry count
    /// stays the restore toast's honest denominator — each entry the sorted basenames of that
    /// shot's {jpg, raw}. BYTE-EXACT, never case-folded: folding is how a name key mis-identifies
    /// on a case-sensitive volume, and byte-exactness fails toward pruning, which is the safe way
    /// to be wrong. No stat, no size, no mtime — an identity, not a fingerprint.
    ///
    /// RESIDUAL, stated rather than hidden: a file deleted and REPLACED by a different photograph
    /// under the same basename between two rescans still mis-matches. No name-based key can see
    /// that, and this one at least confines it to a real file name the user chose to reuse.
    ///
    /// Arm-3 `Unsupported` files are deliberately excluded — they are dropped from the shot's own
    /// file list, so they are not what a delete or a copy would act on either.
    ///
    /// Each key says its photo's FOLDER too ([`SelKey`]): a basename is a file's name inside one
    /// folder, and the same name in another folder of the list is another file.
    #[cfg(test)]
    pub(crate) fn keys_in(&self, shots: &[Shot], folders: &crate::identity::ListFolders) -> Vec<SelKey> {
        self.sync();
        let mut v: Vec<SelKey> = self.set.borrow().iter()
            .filter_map(|&i| Some(SelKey { folder: folders.at(i)?, files: shot_basenames(shots.get(i)?) }))
            .collect();
        v.sort();
        v
    }
    /// [`SelectSet::keys_in`] for a list that is one folder's: the basenames alone.
    #[cfg(test)]
    pub(crate) fn keys(&self, shots: &[Shot]) -> Vec<Vec<String>> {
        self.keys_in(shots, &crate::identity::ListFolders::One(crate::identity::FolderIx::of(""))).into_iter().map(|key| key.files).collect()
    }
    /// Rebuild the set from [`SelectSet::keys`] against the shots list that is now live. A shot
    /// re-selects iff it holds AT LEAST ONE carried basename — the match is a function because
    /// basenames partition across shots. "Any" rather than "all" is load-bearing in both
    /// directions: a pair that lost its JPG survives (which is the same photograph), while "all"
    /// would have pruned it. Returns how many PHOTOS landed.
    ///
    /// A carried basename counts only for a photo of ITS folder (`folders` says each photo's): the
    /// "any basename" rule is unchanged inside a folder, and never reaches across two.
    #[cfg(test)]
    pub(crate) fn restore_keys_in(&mut self, keys: &[SelKey], shots: &[Shot], folders: &crate::identity::ListFolders) -> usize {
        self.select_all(&carried_places(keys, shots, folders));
        self.anchor.set(None);
        self.len()
    }
    /// [`SelectSet::restore_keys_in`] for a list that is one folder's.
    #[cfg(test)]
    pub(crate) fn restore_keys(&mut self, keys: &[Vec<String>], shots: &[Shot]) -> usize {
        let folder = crate::identity::FolderIx::of("");
        let keys: Vec<SelKey> = keys.iter().map(|files| SelKey { folder, files: files.clone() }).collect();
        self.restore_keys_in(&keys, shots, &crate::identity::ListFolders::One(folder))
    }
    /// The selected indices in folder order -- for the bulk walkers (wave 2) and the tests.
    pub(crate) fn indices_sorted(&self) -> Vec<usize> {
        self.sync();
        let mut v: Vec<usize> = self.set.borrow().iter().copied().collect();
        v.sort_unstable();
        v
    }
}

/// One photo of a carried selection (or the photo of a pinned panel): its folder, and the
/// basenames of its files there ([`shot_basenames`]). Ordered by folder, then by files, so a
/// carried list has one order.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SelKey {
    pub(crate) folder: crate::identity::FolderIx,
    pub(crate) files: Vec<String>,
}

/// Where the photos of carried `keys` stand in `shots` now: every photo that holds AT LEAST ONE
/// carried basename of its own folder. The one matching rule of every basename carry: what a
/// restore re-selects, and what a dry run counts before it touches anything.
pub(crate) fn carried_places(keys: &[SelKey], shots: &[Shot], folders: &crate::identity::ListFolders) -> Vec<usize> {
    if keys.is_empty() {
        return Vec::new();
    }
    let want: HashSet<(crate::identity::FolderIx, &str)> = keys.iter().flat_map(|key| key.files.iter().map(|file| (key.folder, file.as_str()))).collect();
    shots.iter().enumerate()
        .filter(|(i, s)| folders.at(*i).is_some_and(|folder| shot_basenames(s).iter().any(|n| want.contains(&(folder, n.as_str())))))
        .map(|(i, _)| i)
        .collect()
}

/// One shot's constituent FILE basenames — {jpg, raw}, sorted, byte-exact. The atoms every
/// name-keyed carry in this app is built from (see [`SelectSet::keys_in`]).
pub(crate) fn shot_basenames(s: &Shot) -> Vec<String> {
    let mut v: Vec<String> = [s.jpg.as_ref(), s.raw.as_ref()]
        .into_iter()
        .flatten()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    v.sort();
    v
}

/// v0.8.131 (F-P4): is a stashed selection still OFFERABLE? The delete-Recover template: an offer
/// that names a folder may only be taken while that folder is the one on screen. `stash_dir` is
/// captured from the SCAN domain (`last_scanned_dir`), never `cur_dir` — a folder whose scan found
/// no photographs leaves `cur_dir` pointing at it while the scan domain still names the folder the
/// selection actually came from, and the stash belongs to the photographs.
///
/// Pure → the pill's retirement and the handler's refusal are the same sentence.
pub(crate) fn restore_offer_live(stash_dir: &str, scanned_dir: &str) -> bool {
    !stash_dir.is_empty() && stash_dir == scanned_dir
}

/// v0.8.129: the Shift-range span, as ONE pure expression shared by set_range/add_range.
///
/// `order` is the DISPLAYED sequence of the surface the click arrived on (the whole folder for the
/// filmstrip / grid dock / stage; the filtered feed for the Selection panel -- see
/// [`displayed_order`]).
///
/// v0.8.135 (W12, OWNER RULING) — **START-END: WITH NO ANCHOR, THE RANGE STARTS AT THE PHOTOGRAPH
/// YOU ARE LOOKING AT.** v0.8.129 degraded a no-anchor Shift+click to the ONE clicked photo, on the
/// reasoning that a stale anchor must never silently select a folder. That guard is right and it
/// stays — but it also made the commonest form of the gesture do nothing visible: a photographer
/// browses to the start of a run, Shift+clicks the end, and got a single photograph, because the
/// only thing that had ever set an anchor was a Ctrl+click he had no reason to make. The owner
/// ruled the standard start-end convention: no anchor -> range from the CURRENT photo.
///
/// The origin is therefore a three-step fallback, and every step is a DISPLAYED position:
///   1. the anchor, if it is on screen  (the file-manager grammar: a range re-ranges from its origin)
///   2. else the current photo, if it is on screen  (start-end)
///   3. else the clicked photo alone  (the v0.8.129 guard, untouched — a range that cannot find
///      either origin selects one photograph, never a folder)
///      And the target's own degradation is unchanged: a target that is not displayed yields EMPTY, so a
///      range can never reach off screen.
pub(crate) fn range_span(
    order: &[usize],
    anchor: Option<usize>,
    current: Option<usize>,
    target: usize,
) -> Vec<usize> {
    let Some(ti) = order.iter().position(|&x| x == target) else {
        return Vec::new();
    };
    let pos = |v: Option<usize>| v.and_then(|a| order.iter().position(|&x| x == a));
    let ai = pos(anchor).or_else(|| pos(current)).unwrap_or(ti);
    let (lo, hi) = if ai <= ti { (ai, ti) } else { (ti, ai) };
    order[lo..=hi].to_vec()
}

/// 2026-10-29 (owner, the jump lists round) — THE REVIEW JUMP LIST'S ENTRIES: `n` panel rows
/// sampled evenly over `rows` (entry i is row round(i·(rows − 1)/(n − 1)), so the first and the last
/// row are always there), or every row when there are no more rows than entries. `n` is the tier
/// the list's Slint side publishes from the scroll bar's real height (12, 17, 25, 40 or 64). Integer
/// arithmetic, rounding halves up, so the result never depends on float rounding.
pub(crate) fn jump_rows(rows: usize, n: usize) -> Vec<usize> {
    if rows == 0 || n == 0 {
        return Vec::new();
    }
    if rows <= n {
        return (0..rows).collect();
    }
    if n == 1 {
        return vec![0];
    }
    (0..n).map(|i| (2 * i * (rows - 1) + (n - 1)) / (2 * (n - 1))).collect()
}

/// Codex review R1 (the jump lists round) — THE REVIEW PANEL'S CONTENT KEY: an FNV-1a fold (the
/// `wm_raster_sig` constants) over the folder generation and the photos the panel holds, in order,
/// never their pictures, folded to the `int` Slint keeps (`review-rows-key`). A jump made in the
/// jump list is remembered only while it is unchanged (`jr-held` in main_window.slint), so a filter
/// or a new folder lets go of it even with the same number of rows, and a thumbnail landing keeps it.
pub(crate) fn review_rows_key(gen: u64, order: &[usize]) -> i32 {
    let mut hash = 0xcbf29ce484222325u64; // FNV-1a offset basis
    for v in std::iter::once(gen).chain(order.iter().map(|&i| i as u64)) {
        hash = (hash ^ v).wrapping_mul(0x100000001b3);
    }
    (hash ^ (hash >> 32)) as i32
}

/// 2026-10-29 (owner, testing rc.2: "Re-sample after bigger changes") — THE JUMP LIST'S ROWS WHEN THE
/// PANEL'S ROW COUNT CHANGES A LITTLE. `prev` was sampled for `basis_rows` rows. While the count stays
/// within one entry's spacing of that, the same rows are kept, the last moved to the new last row,
/// so a new pick does not re-sample the whole list (its photos stay, and stay loaded). `None` means
/// sample afresh: the tier changed, either count has no more rows than entries (then every row is an
/// entry), the count has moved by a spacing or more, or the kept rows would no longer rise.
pub(crate) fn jump_rows_kept(prev: &[usize], basis_rows: usize, rows: usize, n: usize) -> Option<Vec<usize>> {
    if n < 2 || prev.len() != n || rows <= n || basis_rows <= n {
        return None;
    }
    let spacing = ((basis_rows - 1) as f64 / (n - 1) as f64).max(1.0);
    if (rows as f64 - basis_rows as f64).abs() >= spacing {
        return None;
    }
    let mut kept = prev.to_vec();
    kept[n - 1] = rows - 1;
    (kept[0] == 0 && kept.windows(2).all(|p| p[0] < p[1])).then_some(kept)
}


/// v0.8.129: the DISPLAYED sequence -- the Selection panel's tile feed as a list of indices.
///
/// Byte-for-byte the `matches` closure `review_selection::step_selection` builds its grid from (`sel_mode_ok` AND the
/// rating-VALUE term), so a Shift-range and a Ctrl+A inside the panel can never disagree with what
/// the panel is showing. The strip / dock / stage pass the whole folder instead, because that is
/// what THEY display -- the filter has no surface there.
pub(crate) fn displayed_order(
    len: usize,
    filt: i32,
    ratingf: i32,
    ratings: &[i32],
    marks: &[u8],
    rotated: &dyn Fn(usize) -> bool,
    selected: &dyn Fn(usize) -> bool,
) -> Vec<usize> {
    (0..len)
        .filter(|&i| {
            let r = ratings.get(i).copied().unwrap_or(0);
            let mk = marks.get(i).copied().unwrap_or(0);
            sel_mode_ok(filt, r, mk, rotated(i), selected(i)) && (ratingf < 0 || r == ratingf)
        })
        .collect()
}

/// v0.8.129 (spec 2.5 R-E / addendum A-4): where the VIEW goes when the selection empties while the
/// hidden "Selected" category (mode 5) is lit. `None` = nothing to do (we were not on mode 5).
/// A remembered category outside 0..=4 (including a nonsensical 5) degrades to Reviewed.
pub(crate) fn sel_exit_mode(filter_mode: i32, remembered: i32) -> Option<i32> {
    if filter_mode != 5 {
        return None;
    }
    Some(if (0..=4).contains(&remembered) { remembered } else { 0 })
}

/// v0.8.129 (owner ruling Q12+N2): a clear offers [Restore] only when the USER did it and it cost
/// three or more photos -- "avoid the toast appearing too frequently when the user deselects".
/// A folder swap and the consumption of a restore are not user clears.
pub(crate) const SEL_RECOVERY_MIN: usize = 3;
pub(crate) fn selection_clear_offers_restore(n: usize, user_initiated: bool) -> bool {
    user_initiated && n >= SEL_RECOVERY_MIN
}

/// The recovery toast's sentence, and the one the [Restore] pill answers with. Composed here so
/// the count never becomes an int->string concat in Slint (which the engine has no operator for).
pub(crate) fn selection_cleared_toast(n: usize) -> String {
    tr_format!("Selection cleared ({n})", n = n)
}
pub(crate) fn selection_restored_toast(applied: usize, total: usize) -> String {
    if applied == total {
        tr_format!("Selection restored ({applied})", applied = applied)
    } else {
        tr_format!(
            "Selection restored ({applied} of {total} - the rest are no longer in this folder)",
            applied = applied,
            total = total
        )
    }
}

/// The primary selection modifier as the USER sees it -- "Ctrl+" on Windows, the Command glyph on
/// macOS, from the one platform string table. Used by the empty-state hint and any copy that names
/// the gesture.
pub(crate) fn sel_toggle_chord() -> String {
    // Language packs (round 2): the gesture's name is one message; the modifier is a key name.
    tr_format!("{modifier}click", modifier = crate::platform::PLATFORM.mod_ctrl)
}
/// v0.8.169 (item 5, OWNER RULING): the context menus' "Select" keycap — **both** selection
/// modifiers, slash-separated ("Ctrl / Shift"; "⌘ / ⇧" on the Mac arm).
///
/// It is a chip about a GESTURE FAMILY rather than about one key, and that is deliberate: the row
/// it sits on performs the Ctrl arm of [`crate::ui::MainWindow`]'s `sel-gesture-kind` (toggle this
/// photograph in or out), while Shift+click is the range arm the same classifier owns. The owner
/// asked for both because both are how a selection gets built, and a user reading the menu is
/// looking for the gesture, not for a key that reproduces exactly this row.
///
/// Composed from the SAME two platform fields `pretty_key` transforms bindings with, minus their
/// trailing `+` — so the words can never drift from `sel_toggle_chord` above (which names the very
/// same Ctrl modifier to the Review panel's empty state) or from the Settings keycaps.
pub(crate) fn sel_gesture_chord_display() -> String {
    let p = &crate::platform::PLATFORM;
    format!(
        "{} / {}",
        p.mod_ctrl.trim_end_matches('+'),
        p.mod_shift.trim_end_matches('+')
    )
}
/// The mode-5 empty state's hint. (Mode 5 unmounts its own chip at count 0 and the A-4 fallback
/// leaves the category in the same event, so this is a belt: it must still say something true.)
pub(crate) fn sel_hint_selected_text() -> String {
    tr_format!("{gesture} photos on the filmstrip or grid to build a selection.", gesture = sel_toggle_chord())
}
/// The context menus' counted "Clear selection" row (L20 -- a state-derived title, composed in Rust
/// per the ctx-rank-mode precedent: a counted entry is never re-derived UI-side).
pub(crate) fn clear_selection_label(n: usize) -> String {
    if n == 0 {
        i18n::tr("Clear selection").to_string()
    } else {
        tr_format!("Clear selection ({n})", n = n)
    }
}
/// The hidden category chip's whole label ("Selected: 12") -- one string, so the chip needs no
/// concat and the rig can pin its WIDEST state by setting this property directly (ledger L5).
pub(crate) fn selected_chip_label(n: usize) -> String {
    tr_format!("Selected: {n}", n = n)
}

// ── v0.8.130 (W2-1, design section 6): THE OUTPUT ROW'S ADAPTING COLUMN ────────────────────
// The Review panel's first output column follows the ACTIVE CATEGORY; the Rejects and Rotations
// columns keep their fixed semantics (the standing 07-21 ruling). Every one of these is a pure
// function of the filter mode, so the whole matrix is one table test and the UI composes nothing.
//
// M8 "DISPLAYED" SEMANTICS, implemented here for the first time: the target set is the panel's
// own filtered feed -- `displayed_order`, i.e. `sel_mode_ok` AND the active digit chip -- so the
// button can never act on a photograph the user cannot see. On mode 5 with a digit chip lit that
// means selected∩rating, and the confirm names THAT count (owner ruling Q10's consequence).

/// Does the adapting column act at all in this mode? Rejects (2) is the one category where it
/// does not: copying rejects to ./Picks is not a thing the app offers, and the standing ruling
/// keeps the Rejects column the only route for them. The buttons then say so and are disabled
/// (L15: disabled-with-an-honest-label over a lit control that can only no-op).
pub(crate) fn out_col1_targets(filt: i32) -> bool {
    filt != 2
}
/// The column HEADING. [VD] The design table names only the two button labels; a column headed
/// "Picks" over a button reading "Copy selected" would be the L20 defect the buttons themselves
/// are being fixed for, so the caption adapts with them.
pub(crate) fn out_col1_title(filt: i32) -> &'static str {
    match filt {
        1 => i18n::tr("Picks"),
        2 => i18n::tr("Rejects"),
        3 => i18n::tr("Rated"),
        5 => i18n::tr("Selected"),
        _ => i18n::tr("Displayed"),
    }
}
/// The two button labels. SHORT by contract (ledger L5/H16): `ActionBtn` has no clip and no
/// content-derived min-width in a stretch-1 column, so counts live in the CONFIRM, never here.
/// The widest state is "Export displayed" / "Nothing to export".
pub(crate) fn out_col1_label(filt: i32, web: bool) -> &'static str {
    match (filt, web) {
        (5, false) => i18n::tr("Copy selected"),
        (5, true) => i18n::tr("Export selected"),
        (1, false) => i18n::tr("Copy picks"),
        (1, true) => i18n::tr("Export picks"),
        (3, false) => i18n::tr("Copy rated"),
        (3, true) => i18n::tr("Export rated"),
        // The disabled Rejects state SAYS what it is, in the label, where the user is looking --
        // the design's "nothing to copy here" caption without a new row to lay out.
        (2, false) => i18n::tr("Nothing to copy"),
        (2, true) => i18n::tr("Nothing to export"),
        (_, false) => i18n::tr("Copy displayed"),
        (_, true) => i18n::tr("Export displayed"),
    }
}
/// The set the sentences below NAME, shared by the confirm title and body (and the web sheet's
/// sentences) so they cannot drift.
///
/// Language packs (round 2): this used to return the English noun, count-agreed ("selected photo" /
/// "selected photos"), which five composers spliced into their sentences. A spliced noun cannot be
/// translated (another language inflects it, or orders the sentence differently), so each sentence
/// is now one whole message per set, counted where it holds the number, and this answers only WHICH
/// set. English output is unchanged.
#[derive(Clone, Copy)]
pub(crate) enum OutSet {
    Selected,
    Picks,
    Rated,
    Rejects,
    Displayed,
}
pub(crate) fn out_set_noun(filt: i32) -> OutSet {
    match filt {
        5 => OutSet::Selected,
        1 => OutSet::Picks,
        3 => OutSet::Rated,
        2 => OutSet::Rejects,
        _ => OutSet::Displayed,
    }
}
/// v0.8.131 (F-P7 / J20): the WEB sheet's noun-led sentence, beside its big count. NUMBERLESS by
/// design — the count sits next to it in `display-md`, and a second number in the sentence is the
/// disagreement this fix exists to remove. The sheet was never retargeted when the panel button
/// was: it read `count-picks` while the button enabled on `count-out-col1` and the handler exported
/// the DISPLAYED set, so a zero-flag folder with 12 selected photos opened a sheet showing 0 with a
/// permanently disabled Export, and 40 picks + 3 selected said 40 and exported 3.
pub(crate) fn out_web_sentence(filt: i32, n: usize) -> String {
    // Language packs (round 2): numberless, so the count chooses between two whole messages
    // (`n == 1`, the precedent for a counted phrase that holds no number).
    let s = match (out_set_noun(filt), n == 1) {
        (OutSet::Selected, true) => i18n::tr("selected photo → export copies → export folder"),
        (OutSet::Selected, false) => i18n::tr("selected photos → export copies → export folder"),
        (OutSet::Picks, true) => i18n::tr("pick → export copies → export folder"),
        (OutSet::Picks, false) => i18n::tr("picks → export copies → export folder"),
        (OutSet::Rated, true) => i18n::tr("rated photo → export copies → export folder"),
        (OutSet::Rated, false) => i18n::tr("rated photos → export copies → export folder"),
        (OutSet::Rejects, true) => i18n::tr("reject → export copies → export folder"),
        (OutSet::Rejects, false) => i18n::tr("rejects → export copies → export folder"),
        (OutSet::Displayed, true) => i18n::tr("displayed photo → export copies → export folder"),
        (OutSet::Displayed, false) => i18n::tr("displayed photos → export copies → export folder"),
    };
    s.to_string()
}

/// The web sheet's DESCRIPTION line — set-aware for the same reason. "every flagged pick" was true
/// of a button that no longer exists.
///
/// v1.0.0-rc EXPORT FORMAT tail (§R-B B-Y) — **AND IT NAMES THE CONTAINER, BECAUSE THIS IS THE
/// SURFACE EVERY ROUTINE EXPORT PASSES THROUGH.** The whole format story — the row, the two stops,
/// the conversion sentence — lives in the preset EDITOR, which a photographer who saved a preset
/// once may never open again; the day-to-day path is "pick a preset → Export", and this line was
/// its only sentence. It already carried the COLOUR conversion for exactly this reason (v0.8.105 /
/// W6 duplicated that fact onto the list surface); the FORMAT conversion — the round's own subject
/// — was left in the editor. `fmt` is the SELECTED PRESET's format: clicking a row in the list runs
/// `apply-preset`, which writes `out-format`, and the export dispatcher reads that same property.
pub(crate) fn out_web_description(filt: i32, n: usize, fmt: falcon_decode::WebFormat) -> String {
    // Language packs (round 2): numberless, one whole message per set and count form; the format
    // name ("JPG" / "PNG") is a value.
    let format = fmt.noun();
    match (out_set_noun(filt), n == 1) {
        (OutSet::Selected, true) => tr_format!("Pick a preset below — Export renders the selected photo with it into the shoot's ./export folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Selected, false) => tr_format!("Pick a preset below — Export renders the selected photos with it into the shoot's ./export folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Picks, true) => tr_format!("Pick a preset below — Export renders the pick with it into the shoot's ./export folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Picks, false) => tr_format!("Pick a preset below — Export renders the picks with it into the shoot's ./export folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Rated, true) => tr_format!("Pick a preset below — Export renders the rated photo with it into the shoot's ./export folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Rated, false) => tr_format!("Pick a preset below — Export renders the rated photos with it into the shoot's ./export folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Rejects, true) => tr_format!("Pick a preset below — Export renders the reject with it into the shoot's ./export folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Rejects, false) => tr_format!("Pick a preset below — Export renders the rejects with it into the shoot's ./export folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Displayed, true) => tr_format!("Pick a preset below — Export renders the displayed photo with it into the shoot's ./export folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Displayed, false) => tr_format!("Pick a preset below — Export renders the displayed photos with it into the shoot's ./export folder, converted to {format} and sRGB for web & social.", format = format),
    }
}

/// The progress card's title and the op toast, which both named "picks" on every category.
///
/// v0.8.134 (R3) — THE SUPERSESSION, RECORDED WHERE IT BINDS. The selection round's exec spec
/// (SELECTION_EXEC_SPEC_2026-08-02.md §2.3) put the literal "Exporting picks for web" on the
/// terminology migration's PROTECT list — must not change. F-P7 (v0.8.131) superseded that entry
/// by DESIGN, not by accident: the whole op-title family became noun-aware, because the sheet led
/// with `count-picks` while the button enabled on `count-out-col1` and the handler exported the
/// DISPLAYED set. "picks" is now one of six nouns this composer can emit, and a future terminology
/// sweep must not re-pin the old literal here. The spec's line carries the same note.
pub(crate) fn out_web_progress_title(filt: i32, n: usize) -> String {
    // Language packs (round 2): one counted message per set.
    match out_set_noun(filt) {
        OutSet::Selected => tr_plural!(n, "Exporting {n} selected photo", "Exporting {n} selected photos"),
        OutSet::Picks => tr_plural!(n, "Exporting {n} pick", "Exporting {n} picks"),
        OutSet::Rated => tr_plural!(n, "Exporting {n} rated photo", "Exporting {n} rated photos"),
        OutSet::Rejects => tr_plural!(n, "Exporting {n} reject", "Exporting {n} rejects"),
        OutSet::Displayed => tr_plural!(n, "Exporting {n} displayed photo", "Exporting {n} displayed photos"),
    }
}

/// The progress card's title while Copy picks runs (the owner, 6 December 2026: "when doing copy picks there's no
/// progress bar like export, add it"): Export's title above word for word, with Copy picks' own verb ("Copy picks",
/// "Copying picks…", "Copied …") in place of Export's. The photo view's and the Library's Copy picks.
pub(crate) fn out_copy_progress_title(filt: i32, n: usize) -> String {
    match out_set_noun(filt) {
        OutSet::Selected => tr_plural!(n, "Copying {n} selected photo", "Copying {n} selected photos"),
        OutSet::Picks => tr_plural!(n, "Copying {n} pick", "Copying {n} picks"),
        OutSet::Rated => tr_plural!(n, "Copying {n} rated photo", "Copying {n} rated photos"),
        OutSet::Rejects => tr_plural!(n, "Copying {n} reject", "Copying {n} rejects"),
        OutSet::Displayed => tr_plural!(n, "Copying {n} displayed photo", "Copying {n} displayed photos"),
    }
}

/// The COMPLETION sentence's head. Architect default [VD]: noun-aware, naming the set the run
/// actually walked. (Its tail is composed at the call site: v0.8.143 (D2) it reads already there /
/// RAW-only / unsupported / need attention / FAILED — "existed" became "already there", the copy
/// path's own words for the same fact, and the stranded-placeholder clause is new.)
pub(crate) fn out_web_done_head(filt: i32, ok: usize) -> String {
    // Language packs (round 2): one counted message per set.
    match out_set_noun(filt) {
        OutSet::Selected => tr_plural!(ok, "Exported {n} selected photo → ./export", "Exported {n} selected photos → ./export"),
        OutSet::Picks => tr_plural!(ok, "Exported {n} pick → ./export", "Exported {n} picks → ./export"),
        OutSet::Rated => tr_plural!(ok, "Exported {n} rated photo → ./export", "Exported {n} rated photos → ./export"),
        OutSet::Rejects => tr_plural!(ok, "Exported {n} reject → ./export", "Exported {n} rejects → ./export"),
        OutSet::Displayed => tr_plural!(ok, "Exported {n} displayed photo → ./export", "Exported {n} displayed photos → ./export"),
    }
}

/// The kind-1 confirm's headline, beside the big count (the `empty_confirm_title` pattern).
pub(crate) fn out_confirm_title(filt: i32, n: usize) -> String {
    // Language packs (round 2): numberless (the count stands beside it), so the count chooses
    // between two whole messages. "./Picks" is the folder's name and stays as it is.
    let s = match (out_set_noun(filt), n == 1) {
        (OutSet::Selected, true) => i18n::tr("selected photo → copy to ./Picks"),
        (OutSet::Selected, false) => i18n::tr("selected photos → copy to ./Picks"),
        (OutSet::Picks, true) => i18n::tr("pick → copy to ./Picks"),
        (OutSet::Picks, false) => i18n::tr("picks → copy to ./Picks"),
        (OutSet::Rated, true) => i18n::tr("rated photo → copy to ./Picks"),
        (OutSet::Rated, false) => i18n::tr("rated photos → copy to ./Picks"),
        (OutSet::Rejects, true) => i18n::tr("reject → copy to ./Picks"),
        (OutSet::Rejects, false) => i18n::tr("rejects → copy to ./Picks"),
        (OutSet::Displayed, true) => i18n::tr("displayed photo → copy to ./Picks"),
        (OutSet::Displayed, false) => i18n::tr("displayed photos → copy to ./Picks"),
    };
    s.to_string()
}
/// The kind-1 confirm's BODY -- counted, and it names the destination. `content` is the live
/// copy-content choice (0 both / 1 RAW only / 2 JPG only) the dialog's own Seg writes.
pub(crate) fn out_confirm_body(filt: i32, n: usize, content: i32) -> String {
    // ── v0.8.194 HOTFIX (§1F, OWNER ORDER 08-18: "fix the export dialog too") ────────────────────
    // WORDING ONLY, and verified as such before editing: the op's own per-shot selection is
    // `CopyContent::JpgOnly => s.jpg.as_ref()` (`copy_files_of` in export_words.rs, which `export_marked` in file_transfer.rs uses) — the
    // FINISHED-IMAGE slot, which `falcon_decode::Shot` documents as "JPG/PNG/TIFF, or an
    // unsupported standalone image". There is no extension test anywhere on that path, so this
    // choice has ALWAYS copied a PNG folder's PNGs; only the sentence said otherwise. Same defect
    // the owner reported in the §33 list, on the surface that commits the act.
    //
    // Language packs (round 2): one whole counted message per set and copy-content choice — the
    // noun, "of each" (plural only) and the closing skip sentence all move with them. "Picks" is the
    // folder's name and stays as it is.
    match (out_set_noun(filt), CopyContent::from_i32(content)) {
        (OutSet::Selected, CopyContent::RawOnly) => tr_plural!(n, "Copy {n} selected photo to the Picks subfolder — just the RAW. Existing files are skipped. Shots with no RAW are skipped.", "Copy {n} selected photos to the Picks subfolder — just the RAW of each. Existing files are skipped. Shots with no RAW are skipped."),
        (OutSet::Selected, CopyContent::JpgOnly) => tr_plural!(n, "Copy {n} selected photo to the Picks subfolder — just the image. Existing files are skipped. Shots with no image file are skipped.", "Copy {n} selected photos to the Picks subfolder — just the image of each. Existing files are skipped. Shots with no image file are skipped."),
        (OutSet::Selected, CopyContent::Both) => tr_plural!(n, "Copy {n} selected photo to the Picks subfolder — the RAW + image. Existing files are skipped.", "Copy {n} selected photos to the Picks subfolder — the RAW + image of each. Existing files are skipped."),
        (OutSet::Picks, CopyContent::RawOnly) => tr_plural!(n, "Copy {n} pick to the Picks subfolder — just the RAW. Existing files are skipped. Shots with no RAW are skipped.", "Copy {n} picks to the Picks subfolder — just the RAW of each. Existing files are skipped. Shots with no RAW are skipped."),
        (OutSet::Picks, CopyContent::JpgOnly) => tr_plural!(n, "Copy {n} pick to the Picks subfolder — just the image. Existing files are skipped. Shots with no image file are skipped.", "Copy {n} picks to the Picks subfolder — just the image of each. Existing files are skipped. Shots with no image file are skipped."),
        (OutSet::Picks, CopyContent::Both) => tr_plural!(n, "Copy {n} pick to the Picks subfolder — the RAW + image. Existing files are skipped.", "Copy {n} picks to the Picks subfolder — the RAW + image of each. Existing files are skipped."),
        (OutSet::Rated, CopyContent::RawOnly) => tr_plural!(n, "Copy {n} rated photo to the Picks subfolder — just the RAW. Existing files are skipped. Shots with no RAW are skipped.", "Copy {n} rated photos to the Picks subfolder — just the RAW of each. Existing files are skipped. Shots with no RAW are skipped."),
        (OutSet::Rated, CopyContent::JpgOnly) => tr_plural!(n, "Copy {n} rated photo to the Picks subfolder — just the image. Existing files are skipped. Shots with no image file are skipped.", "Copy {n} rated photos to the Picks subfolder — just the image of each. Existing files are skipped. Shots with no image file are skipped."),
        (OutSet::Rated, CopyContent::Both) => tr_plural!(n, "Copy {n} rated photo to the Picks subfolder — the RAW + image. Existing files are skipped.", "Copy {n} rated photos to the Picks subfolder — the RAW + image of each. Existing files are skipped."),
        (OutSet::Rejects, CopyContent::RawOnly) => tr_plural!(n, "Copy {n} reject to the Picks subfolder — just the RAW. Existing files are skipped. Shots with no RAW are skipped.", "Copy {n} rejects to the Picks subfolder — just the RAW of each. Existing files are skipped. Shots with no RAW are skipped."),
        (OutSet::Rejects, CopyContent::JpgOnly) => tr_plural!(n, "Copy {n} reject to the Picks subfolder — just the image. Existing files are skipped. Shots with no image file are skipped.", "Copy {n} rejects to the Picks subfolder — just the image of each. Existing files are skipped. Shots with no image file are skipped."),
        (OutSet::Rejects, CopyContent::Both) => tr_plural!(n, "Copy {n} reject to the Picks subfolder — the RAW + image. Existing files are skipped.", "Copy {n} rejects to the Picks subfolder — the RAW + image of each. Existing files are skipped."),
        (OutSet::Displayed, CopyContent::RawOnly) => tr_plural!(n, "Copy {n} displayed photo to the Picks subfolder — just the RAW. Existing files are skipped. Shots with no RAW are skipped.", "Copy {n} displayed photos to the Picks subfolder — just the RAW of each. Existing files are skipped. Shots with no RAW are skipped."),
        (OutSet::Displayed, CopyContent::JpgOnly) => tr_plural!(n, "Copy {n} displayed photo to the Picks subfolder — just the image. Existing files are skipped. Shots with no image file are skipped.", "Copy {n} displayed photos to the Picks subfolder — just the image of each. Existing files are skipped. Shots with no image file are skipped."),
        (OutSet::Displayed, CopyContent::Both) => tr_plural!(n, "Copy {n} displayed photo to the Picks subfolder — the RAW + image. Existing files are skipped.", "Copy {n} displayed photos to the Picks subfolder — the RAW + image of each. Existing files are skipped."),
    }
}

// ── v0.8.132 (OQ1, owner-ruled 08-03): THE REJECTED-PHOTOGRAPHS TOGGLE ─────────────────
//
// The adapting column keeps DISPLAYED semantics on every category (the M8 ruling), and a Reviewed,
// a Rated or a Rotated view legitimately holds photographs the photographer has already REJECTED.
// v0.8.131 copied them into ./Picks without a word; silently dropping them would have been the
// opposite lie. So the confirm and the sheet ASK -- one warning-yellow row, mount-gated on there
// being any to ask about -- and everything below is the one place that answers.
//
// THE F-P7 LESSON, GENERALIZED: the published counts (the confirm headline, its body, the two copy
// advisories, the sheet's sentence and BOTH buttons' enablement) and BOTH handlers' index vectors
// come out of ONE call. A second expression of "which photographs does this act on" anywhere in the
// pair is precisely the bug that fix wave existed to close.

/// The EFFECTIVE target set, and the number the toggle's own sentence names.
///
/// `order` is the displayed feed. The count is measured over that feed BEFORE any exclusion --
/// turning the toggle OFF must never unmount the row that turns it back ON -- and the Vec returned
/// when the toggle is on IS the feed (moved, not cloned: no second walk, no second predicate).
pub(crate) fn out_effective_targets(
    order: Vec<usize>,
    marks: &[u8],
    include_rejects: bool,
) -> (Vec<usize>, usize) {
    let rejected = |i: usize| marks.get(i).copied().unwrap_or(0) & MARK_REJECT != 0;
    let n_rej = order.iter().filter(|&&i| rejected(i)).count();
    if include_rejects || n_rej == 0 {
        return (order, n_rej);
    }
    (order.into_iter().filter(|&i| !rejected(i)).collect(), n_rej)
}

/// [VD -- owner-confirmed 08-03] Which way the toggle STARTS, per category.
///
/// ON only on the hidden Selected category (mode 5): there the photographer named every member by
/// hand, and dropping one of them over a mark he set an hour ago would contradict the gesture he
/// just made. On every other category -- Reviewed, Picks, Rated, Rotated -- membership is a QUERY
/// RESULT he did not enumerate, and a rejected frame arriving in ./Picks is the surprise; the
/// default excludes it and the row says how many that was. Picks (mode 1) is deliberately not
/// special-cased: a photograph carrying BOTH marks is exactly the ambiguous case the row exists to
/// put in front of the user rather than resolve behind him.
pub(crate) fn include_rejects_default(filt: i32) -> bool {
    filt == 5
}

/// Which value the PUBLISHED counts are measured under.
///
/// While neither surface is open there is no toggle on screen to read, so the counts -- and the
/// panel buttons' enablement they drive -- must speak for the state the next open will start in.
/// Anything else lets a flip made inside a dialog the user CANCELLED go on governing a button he
/// can still see, and lets the number move under him between pressing that button and reading the
/// confirm: the exact disagreement class F-P7 closed. Paired with the reset-on-open write (L18,
/// the `changed` arms in main_window.slint), the value is therefore STABLE ACROSS THE OPEN -- the
/// dialog never mounts on one number and settles on another a frame later.
pub(crate) fn include_rejects_effective(open: bool, toggle: bool, filt: i32) -> bool {
    if open {
        toggle
    } else {
        include_rejects_default(filt)
    }
}

/// The toggle row's sentence, count-composed here for the standing reason: the Slint engine has no
/// int+string concatenation, and a counted label re-derived UI-side is the divergence class this
/// file keeps closing.
pub(crate) fn include_rejects_label(n: usize) -> String {
    tr_plural!(n, "Include {n} rejected photo?", "Include {n} rejected photos?")
}

/// ── queue 36 (sheet 2.2d, OWNER-RULED 2026-09-06): THE RAW-ONLY PICK — **THE ONE PREDICATE** ────
///
/// A RAW-only pick is a shot whose PICTURE is a RAW: no decodable finished file (`!has_jpg`) and a
/// RAW file to read an embedded preview out of (`raw.is_some()`). Both terms are load-bearing.
///
/// * `!has_jpg`, never `jpg.is_none()` — the 09-03 rule (ledger L42). A PASSENGER (a RAW carrying
///   an undecodable same-stem sibling) is `jpg: Some(..)` with `has_jpg == false`, and its picture
///   IS the RAW, so it is a RAW-only pick for every purpose this predicate serves. Reading `jpg`
///   would ask the FILES question where a PICTURE question is meant; that exact substitution is
///   what shipped a passenger's soft file through the export in the round before this one.
/// * `raw.is_some()` because the opt-in this predicate gates ships THE RAW'S OWN EMBEDDED PREVIEW.
///   A shot with no RAW has no preview to ship and stays a skip whatever the toggle says.
///   `mint_finished`'s sole-source-undecodable arm produces exactly that state (`Unsupported`, no
///   RAW) and [`export_web_run`] catches it one arm earlier — but the predicate has to be true on
///   its own terms rather than because a caller happens to ask something else first.
///
/// **THREE CONSUMERS, ONE RULE** (ledger L28): the tick counts the row's number with it, the run
/// decides each shot with it, and the pre-run collision scan decides membership with it. That is
/// the only way the number in the label, the denominator in the overwrite modal and the files that
/// actually land can be about the same photographs — see [`web_collision_scan`]'s own note, where
/// the same class already cost an inflated `M` once.
pub(crate) fn raw_only_pick(s: &Shot) -> bool {
    !s.has_jpg && s.raw.is_some()
}

/// The collision preflight and worker share the same source selection. Finished pairs are
/// unchanged; only RAW-only shots can use the per-run preview/develop choice.
pub(crate) fn web_exports_a_picture(s: &Shot, policy: RawExportPolicy) -> bool {
    web_pixel_source(s, policy).is_some()
}

/// The RAW-only row's sentence, count-composed here for [`include_rejects_label`]'s own reason: the
/// Slint engine has no int+string concatenation, and a counted label re-derived UI-side is the
/// divergence class this file keeps closing. Same shape as the rejects row's because it is the same
/// question in a different noun — the owner's ruling was "similar to the export with rejected image
/// case", and that similarity is meant to be visible in the sheet, not just in the code.
pub(crate) fn include_raw_only_label(n: usize) -> String {
    tr_plural!(n, "Include {n} RAW-only photo?", "Include {n} RAW-only photos?")
}

/// The caption UNDER that row — the limitation, stated where the decision is made.
///
/// The owner: *"exporting the embedded preview is not a bug, it is designed that way, but it would
/// be helpful to let the user know this limitation"*. So the sentence says exactly what the file
/// will be (**the camera's own preview**, deliberately never "developed" — RAW development at
/// export is queue item 28 and this round is the honest interim), and the one consequence a
/// photographer can act on: some cameras embed a small preview, and the export never upscales, so
/// a 1 616 px Sony preview lands at 1 616 px under a 2 048 px preset.
///
/// A `const` rather than a composer because it takes no arguments: it is published from the tick
/// beside the counted label so that every worded string on this sheet comes from one place.
/// Language packs (round 2): marked here, translated where the tick publishes it.
pub(crate) const RAW_ONLY_CAPTION: &str = tr_noop!("Uses each camera's built-in preview, not a developed RAW. Some cameras embed a small one, and it is never upscaled.");

// ── v0.8.130 (W2-2, spec R-B): BULK ACTIONS OVER THE SELECTION ─────────────────────────────

/// THE BULK GATE — one predicate, every invoker.
///
/// v0.8.130 shipped this as `bulk_keys_allowed(sel_open, immersive, compare, count)` under the
/// owner's ruling N1: a bare `p` over a photograph looks identical whether it means one photograph
/// or twelve, so the keyboard's plural needed the Review panel on screen as its disclosure.
/// v0.8.133 split a second predicate off it for the EXPLICIT surfaces (the EXIF cull row, the two
/// context menus), which carry their own disclosure — a white glow on every control that would act
/// plurally and a counted, DIRECTED label beside it — and therefore never needed the panel.
///
/// v0.8.135 (W1) — **THE OWNER SUPERSEDED N1 AND THE SPLIT COLLAPSED INTO THIS ONE.** His second
/// feel-test found the panel term backwards in practice: the Selected chip is on screen, the
/// selection rims are on the tiles and the filmstrip, and P / X / U / the digits / Del still acted
/// on ONE photograph because a panel he had already read and closed was shut. So the keyboard joins
/// this predicate: the arms go plural whenever a selection EXISTS. `bulk_keys_allowed` is gone
/// rather than parked — a predicate that states a rule the owner has revoked is a false sentence
/// living in the code, and its rows moved onto this function (never deleted, moved) with the panel
/// row flipped and saying why.
///
/// The two dormancy terms are NOT dropped, and they are the whole reason this is a named function.
/// In compare a lingering selection would turn a keystroke or a visible control into a write over
/// photographs displayed in NEITHER half — precisely the v0.8.126 RED class (addendum A-3). In
/// immersive the Review panel and the EXIF panel are both unmounted, and the immersive cull card
/// must stay single-photo by construction (addendum A-2). An empty set arms nothing.
///
/// When this answers false the keys fall through to today's single-photo behaviour SILENTLY — that
/// is not a refusal, so it gets no toast. It does get a LINE: `main.rs`'s `bulk_armed` wrapper logs
/// the three terms (rate-limited) on the false branch, because "a live Selected chip above a gate
/// that says no" was un-diagnosable from the outside exactly once.
///
/// Modelled on `delete_key_allowed`: pure, three inputs, one table test.
pub(crate) fn bulk_actions_allowed(count: usize, compare: bool, immersive: bool) -> bool {
    !compare && !immersive && count > 0
}

/// v0.8.134 (F-7): THE `[Yes]` RE-VALIDATION SELECTOR, as production's own function.
///
/// v0.8.133 shipped this as four lines inside `on_bulk_rate_yes` and a *hand copy of those four
/// lines* inside the test that claimed to pin them — so the named falsifier ("make the selector
/// ignore `ask.via`") could be applied to the shipped code without reddening anything. One
/// function, consumed at `[Yes]` and asserted by the row, is what makes that falsifier real.
///
/// v0.8.135 (W1): with the split collapsed, BOTH sources re-validate against the one gate — and the
/// arm is written as a union rather than two identical arms, so the seam is a single visible line to
/// re-split at rather than a duplicated policy. `via` is kept for two reasons the wave named: the
/// ask still records WHO raised it (a refusal line that cannot say whether a keystroke or a menu row
/// asked is the un-diagnosable class again), and `[Yes]` must never re-derive the gate inline — the
/// v0.8.133 shape where a keyboard ask died at `[Yes]` on a panel term it never depended on is
/// exactly what one shared selector prevents.
pub(crate) fn bulk_ask_armed(via: BulkArmSource, immersive: bool, compare: bool, count: usize) -> bool {
    match via {
        BulkArmSource::Keys | BulkArmSource::Actions => bulk_actions_allowed(count, compare, immersive),
    }
}

/// WHO raised a pending ask — the provenance `[Yes]` re-validates with and the refusal line names.
/// v0.8.135 (W1): both variants now answer [`bulk_actions_allowed`]; the distinction is the record
/// of which surface asked, and the seam a future re-divergence lands on (see [`bulk_ask_armed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum BulkArmSource {
    /// The keyboard digits — and, since v0.9.64, the mac menu bar's Rate rows, which are those
    /// digits' twins (same key hint, same re-press-clears setting, same single-photo body when the
    /// gate says no).
    #[default]
    Keys,
    /// The EXIF cull row and the context menus' star rows.
    Actions,
}

/// v0.8.132 (J16 (e)): THE SEVEN POPUP FLAGS, AS ONE NAMED PREDICATE.
///
/// `modal_open` is NOT this question and never was: it misses ctx-open, sel-ctx-open, sort-open
/// and notif-open -- every one of which the Esc cascade itself closes in the very
/// next statements. So the cascade read a seven-term `||` chain inline, on entry, and the day an
/// eighth popup arrives there is nothing to update and nothing that goes red. Named, it gets a row
/// per flag, and an eighth popup missing from it is a failing test rather than a selection
/// destroyed by an Esc the user aimed at a menu.
///
/// The flags now: Settings, the speed popup, the two photo menus, the Sort menu, the title bar's folder row's menu
/// and the list behind its "…", the notifications panel and the Folders panel (nine).
#[allow(clippy::too_many_arguments)] // one named flag a popup, each with its row in the table test
pub(crate) fn any_popup_open(
    settings: bool,
    loading: bool,
    ctx: bool,
    sel_ctx: bool,
    sort: bool,
    row_menu: bool,
    row_list: bool,
    notif: bool,
    folders_panel: bool,
) -> bool {
    settings || loading || ctx || sel_ctx || sort || row_menu || row_list || notif || folders_panel
}

/// v0.8.132 (J16 (e)): ...and the arm those flags gate -- does THIS Esc clear the selection?
///
/// Only on the bare browse view. Not while a popup was open: closing that popup is what Esc was
/// FOR, and the question can wait one more press. Not in compare (addendum A-2 -- compare is not a
/// panel flag, so without this term an Esc there would destroy a set whose tiles the user cannot
/// even see, the v0.8.126 class). Not with the Review panel open: the nested x is right in front of
/// him, so Esc stays panel work (owner ruling Q6/Q11). Immersive never reaches this arm at all --
/// the handler returns above it -- which is why immersive is not a term.
pub(crate) fn esc_clears_selection(popups_were_open: bool, compare: bool, sel_open: bool) -> bool {
    !popups_were_open && !compare && !sel_open
}

/// v0.8.132 (OQ2 (a) -- owner-ruled 08-03, pinned by test): WHAT "the selection" MEANS TO A BULK
/// ACTION.
///
/// Two readings of the word have coexisted since v0.8.130, and only one of them is right for each
/// surface. The Review panel's output BUTTONS act on the DISPLAYED feed (M8 -- `displayed_order`,
/// i.e. selection n the lit digit chip), because their labels name a column the user is looking at.
/// The bulk KEYS and the counted context rows act on the WHOLE selection, digit chip or not,
/// because a key pressed over a selection follows the selection. The owner ruled (a): bulk keeps
/// the whole set.
///
/// That pair is defensible but it is exactly the kind of pair that drifts silently, so it gets a
/// NAME and a row of its own. Every bulk invoker resolves its targets here -- the ctx rows, the
/// keyboard P/X/U, the digit ask, the plural delete -- so there is one expression to change and one
/// test that reddens when somebody changes it.
pub(crate) fn bulk_targets(sel: &SelectSet) -> Vec<usize> {
    sel.indices_sorted()
}

/// R-B's UNIFORM-STATE RULE. If EVERY selected photo already carries `bit`, the key CLEARS it on
/// all of them; otherwise it SETS it on all. That mirrors the single-photo toggle's mental model
/// and is predictable in a way "toggle each independently" is not. An EMPTY set sets (vacuously
/// "not all carry it" would be true, which would be a lie) -- callers gate on count > 0 anyway.
pub(crate) fn bulk_mark_sets(indices: &[usize], marks: &[u8], bit: u8) -> bool {
    if indices.is_empty() {
        return true;
    }
    !indices.iter().all(|&i| marks.get(i).copied().unwrap_or(0) & bit != 0)
}

/// v0.9.64 (the mac menu-bar plurality ruling): "12 photos" / "1 photo" — the counted noun phrase,
/// with ONE plural rule for the whole bulk family. `noun` is the word in the SURFACE's own casing:
/// the in-app menus are sentence case ("photo"), the mac menu bar is title case by AppKit
/// convention ("Photo"). That casing is the only thing separating the three composers below, and
/// having it be the only thing is the point — a fourth surface adds a noun, never a plural rule.
///
/// Language packs (round 2): every shown sentence that used this phrase is now one whole counted
/// message (the menu bar's rows in `menubar_model`, `bulk_menubar_mark_title`), so the old
/// `menubar_photo_count` is gone. What is left is the English fallback for a verb outside the ids
/// `bulk_counted`'s callers pass.
fn counted_noun(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

/// The DIRECTED, counted sentence every bulk mark surface says, in that surface's own shape. An
/// empty `noun` drops the noun entirely (the 70 px pill has no room for it). The direction — which
/// of the two verbs — comes from `sets`, i.e. from [`bulk_mark_sets`], and it comes from there for
/// every surface, which is what stops any one of them promising the opposite of what it does (L20).
fn bulk_counted(set_verb: &str, clear_verb: &str, n: usize, sets: bool, noun: &str) -> String {
    let verb = if sets { set_verb } else { clear_verb };
    if noun.is_empty() {
        format!("{verb} {n}")
    } else {
        format!("{verb} {}", counted_noun(n, noun))
    }
}

// v0.8.163 (§7 item 3, OWNER RULING): `bulk_mark_label` — the "Flag 12 photos" / "Unflag 12
// photos" menu form — IS DELETED. "when multiple images are selected, the context menu should say
// rate [n], flag [n], reject [n]": the owner's format is the bare count, which is exactly what
// `bulk_btn_label` below has composed since v0.8.133, so the two menu rows that used the long form
// now call THAT and there is one counted mark label in the app instead of two. Its differential
// test row (the assert_ne proving the button form was not the menu form) goes with it — the two
// forms it distinguished are one form now, and an assert that a function differs from a deleted
// one is the vacuous class L28 names.

/// v0.9.64 (the mac menu-bar plurality ruling): the SAME sentence one row higher up — "Flag 12
/// Photos" / "Unflag 12 Photos". The owner ruled the menu-bar Photo rows plural with "counted,
/// direction-stating titles in the context menus' established grammar", and this is that grammar
/// with the platform's capitalisation: same verbs, same count, same `sets` bit out of the same
/// predicate. A bare "Flag 12" over a set the row would UNFLAG is precisely what the direction
/// half exists to prevent, and a menu bar is the surface with no tile rims beside it to read the
/// group's state from.
pub(crate) fn bulk_menubar_mark_title(set_verb: &str, clear_verb: &str, n: usize, sets: bool) -> String {
    // Language packs (round 2): each verb with its counted noun is one whole message. As in
    // `bulk_btn_label`, the verbs are the callers' fixed English ids and only pick the message; a
    // verb outside that set keeps the composed English.
    let verb = if sets { set_verb } else { clear_verb };
    match verb {
        "Flag" => tr_plural!(n, "Flag {n} Photo", "Flag {n} Photos"),
        "Unflag" => tr_plural!(n, "Unflag {n} Photo", "Unflag {n} Photos"),
        "Reject" => tr_plural!(n, "Reject {n} Photo", "Reject {n} Photos"),
        "Un-reject" => tr_plural!(n, "Un-reject {n} Photo", "Un-reject {n} Photos"),
        _ => bulk_counted(set_verb, clear_verb, n, sets, "Photo"),
    }
}

/// v0.8.133 (the visual wave, C.4 i): the same title on a BUTTON rather than a menu row — counted
/// and directed, without the noun a 70px pill has no room for. "Flag 12" / "Unflag 12".
///
/// The direction is the load-bearing half, not the count. A bare "Flag 4" over a set that is already
/// entirely flagged states the OPPOSITE of what the press does (ledger L20), and this row is the one
/// bulk surface that is on screen with no tile grid beside it to read the group's state from. It
/// takes the same `sets` bit `bulk_mark_sets` gives the menu rows, so the button, the menu entry and
/// the write are one predicate seen three times.
pub(crate) fn bulk_btn_label(set_verb: &str, clear_verb: &str, n: usize, sets: bool) -> String {
    // Language packs (round 2): each verb with its count is one whole message. The verbs are the
    // callers' fixed English ids ("Flag"/"Unflag", "Reject"/"Un-reject"), never displayed text, so
    // they only pick the message; a verb outside that set keeps the composed English.
    let verb = if sets { set_verb } else { clear_verb };
    match verb {
        "Flag" => tr_format!("Flag {n}", n = n),
        "Unflag" => tr_format!("Unflag {n}", n = n),
        "Reject" => tr_format!("Reject {n}", n = n),
        "Un-reject" => tr_format!("Un-reject {n}", n = n),
        _ => bulk_counted(set_verb, clear_verb, n, sets, ""),
    }
}

/// v0.8.163 (§7 item 3 [VD]): the plural UNMARK row's label. Its two siblings are direction-derived
/// (flag ⇄ unflag), which is why they ride `bulk_btn_label`; clearing both marks has no opposite —
/// `BulkOp::Clear` always clears — so the verb is constant and only the count moves. Same bare-count
/// shape as the rest of the plural menu, composed here because Slint cannot concatenate an int.
pub(crate) fn bulk_unmark_label(n: usize) -> String {
    tr_format!("Unmark {n}", n = n)
}

/// v0.8.163 (§7 item 3, OWNER RULING): the rating row's label, both context menus. "the rating text
/// shouldn't be faded out as it is still functional" — in the plural state the stars beside this
/// label ask about the whole selection, so the label names the command and the count; single-target
/// it stays the caption it has always been. ONE function so the two menus cannot word it apart, and
/// so the "when is it plural" question is answered in the same place as the header's
/// (`ctx_menu_header` — same call site, same two inputs).
pub(crate) fn ctx_rate_label(plural: bool, n: usize) -> String {
    if plural {
        tr_format!("Rate {n}", n = n)
    } else {
        i18n::tr("Rating").to_string()
    }
}
/// What a bulk operation SAYS it did, forward direction. Deliberately NOT `bulk_edit_sentence`:
/// that one's "of N" clause means "the rest are no longer in this folder", and here a shorter
/// applied count means "the rest already carried it" — a true number with a false explanation is
/// worse than no explanation.
///
/// Language packs (round 2): `word` is the caller's fixed English id ("Flagged", "Unmarked", …),
/// never displayed text, so it only picks the whole counted message; an unknown word keeps the
/// composed English. [`bulk_done_sentence_english`] is the same sentence for the log line.
pub(crate) fn bulk_done_sentence(word: &str, n: usize) -> String {
    match word {
        "Flagged" => tr_plural!(n, "Flagged {n} photo", "Flagged {n} photos"),
        "Unflagged" => tr_plural!(n, "Unflagged {n} photo", "Unflagged {n} photos"),
        "Rejected" => tr_plural!(n, "Rejected {n} photo", "Rejected {n} photos"),
        "Un-rejected" => tr_plural!(n, "Un-rejected {n} photo", "Un-rejected {n} photos"),
        "Unmarked" => tr_plural!(n, "Unmarked {n} photo", "Unmarked {n} photos"),
        "Rotated" => tr_plural!(n, "Rotated {n} photo", "Rotated {n} photos"),
        _ => bulk_done_sentence_english(word, n),
    }
}
/// The English sentence of [`bulk_done_sentence`], for logs (logs stay English).
pub(crate) fn bulk_done_sentence_english(word: &str, n: usize) -> String {
    format!("{word} {n} photo{}", if n == 1 { "" } else { "s" })
}
/// v0.8.131 (F-P1 rule 5): what a bulk op says when it changed NOTHING. Silence taught the user
/// that the key might not have worked; a count and a state say it did exactly what it could.
///
/// Language packs (round 2): one whole counted message per `word` id, as above.
pub(crate) fn bulk_no_change(word: &str, n: usize) -> String {
    if n == 0 {
        return i18n::tr("Nothing to change — none of those photos are still in this folder").to_string();
    }
    match word {
        "" => tr_plural!(n, "No change — {n} photo already had that rating", "No change — {n} photos already had that rating"),
        "Flagged" => tr_plural!(n, "No change — {n} photo already flagged", "No change — {n} photos already flagged"),
        "Unflagged" => tr_plural!(n, "No change — {n} photo already unflagged", "No change — {n} photos already unflagged"),
        "Rejected" => tr_plural!(n, "No change — {n} photo already rejected", "No change — {n} photos already rejected"),
        "Un-rejected" => tr_plural!(n, "No change — {n} photo already un-rejected", "No change — {n} photos already un-rejected"),
        "Unmarked" => tr_plural!(n, "No change — {n} photo already unmarked", "No change — {n} photos already unmarked"),
        _ => {
            let noun = if n == 1 { "photo" } else { "photos" };
            format!("No change — {n} {noun} already {}", word.to_lowercase())
        }
    }
}
pub(crate) fn bulk_rate_done(n: usize, stars: i32) -> String {
    if stars <= 0 {
        tr_plural!(n, "Cleared the rating on {n} photo", "Cleared the rating on {n} photos")
    } else {
        tr_plural!(n, "Rated {n} photo {stars}★", "Rated {n} photos {stars}★", stars = stars)
    }
}
/// The English sentence of [`bulk_rate_done`], for logs (logs stay English).
pub(crate) fn bulk_rate_done_english(n: usize, stars: i32) -> String {
    let noun = if n == 1 { "photo" } else { "photos" };
    if stars <= 0 {
        format!("Cleared the rating on {n} {noun}")
    } else {
        format!("Rated {n} {noun} {stars}★")
    }
}

// ─── v0.8.131 (F-P5): THE ASK'S SUBJECT ────────────────────────────────────────────────────────
// v0.8.130's ask stored the STARS and nothing else, and [Yes] re-read the LIVE selection. The toast
// is non-modal and the selection is fully mutable for the ~15 s it stands, so "Rate 3 photos 5★?"
// → Ctrl+A → Yes rated five hundred photographs under a question that named three: a confirmed
// write the confirmation did not describe, which is the v0.8.126 RED class exactly.
//
// So the ask CAPTURES its subject — the target indices, and the three identities that decide
// whether those indices still mean the same photographs — and [Yes] applies the captured set or
// nothing at all. Indices, NOT names: `ScanDone` bumps `select_gen` unconditionally, so any rescan
// invalidates the capture through the identity check before a name could ever be re-matched (and
// names would re-import the F-P10 instability this round is removing).

/// The captured subject of a pending ask-first bulk rating.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct BulkAsk {
    /// The rating to apply — already RESOLVED through [`bulk_rate_target`], so the direction is
    /// frozen at ask time and [Yes] never re-derives it from a selection that has since moved.
    pub(crate) stars: i32,
    pub(crate) targets: Vec<usize>,
    pub(crate) select_gen: u64,
    pub(crate) generation: u64,
    pub(crate) dir: String,
    /// v0.8.133 (the visual wave, ruling 5): WHICH predicate armed this question. With the split
    /// there are two, and they disagree on exactly one term — the Review panel. A rating asked from
    /// the EXIF cull row with the panel shut is legitimately armed; re-asking `bulk_keys_allowed`
    /// at `[Yes]` would refuse it with "no longer armed" while the flag/reject buttons beside it
    /// went through, because those ride a different door. The capture is what makes the answer use
    /// the same gate the question did.
    pub(crate) via: BulkArmSource,
}

thread_local! {
    /// The live capture. Thread-local because every teardown path — including free functions like
    /// `show_transient_toast` and the tick's own raiser, which hold no handle to main's Rc graph —
    /// must be able to clear it. All of them run on the UI thread; nothing else may touch it.
    static BULK_ASK: RefCell<Option<BulkAsk>> = const { RefCell::new(None) };
}

/// Arm the ask. THE WRITE ORDER IS LOAD-BEARING: the caller raises the toast FIRST and calls this
/// SECOND, because raising one tears down any previous ask — capture-then-raise would wipe the
/// capture it had just made, leaving [Yes] armed over an empty subject.
///
/// v1.0.0-rc (queue item 30, §1.A): the raiser is `show_ask_toast` now, not `show_transient_toast`
/// — same card write, the question's own 20 s linger — and the order is unchanged, for the same
/// reason: both raisers call [`clear_bulk_ask`] before they write the card.
pub(crate) fn arm_bulk_ask(a: &MainWindow, ask: BulkAsk) {
    BULK_ASK.with(|c| *c.borrow_mut() = Some(ask));
    a.set_toast_bulk_ask(true);
}

/// v0.8.131 (F-P5 rule 3 / JV2): THE ONE TEARDOWN. Ledger L18 says every dismissal path of a
/// staged surface shares one verb semantic; v0.8.130's comment CLAIMED that and was false in two
/// directions (Esc never reached the toast at all, and nothing cleared the pending value). Every
/// path that is not [Yes] now calls this: a newer toast, the tick's raiser, the tick's timeout, the
/// dismiss ×, the bell, Clear-all, the explicit [No], the Esc arm, and the direct-toggle arm.
///
/// v1.0.0-rc (queue item 30, §1.C — owner ruling 2.3a): **AND IT REPORTS WHAT IT CLEARED.** The two
/// DISPLACEMENT raisers — `show_transient_toast` and the tick's logged raise — name the question
/// they killed on a second line of their own card, and the count and the stars in that sentence can
/// only come from the capture this call takes. It hands the capture back rather than a bool so that
/// stays ONE call with one owner (L39): a bool plus a second read would be a second look at a
/// thread-local the first look has already emptied.
///
/// Every DISMISSAL discards the value with `let _ =`, and that is the silent No spelled out in
/// code: the ×, Esc, [No], the bell and Clear-all end the question without a word about it (L18 —
/// one verb for every dismissal), which is exactly what the owner's ruling leaves untouched.
pub(crate) fn clear_bulk_ask(a: &MainWindow) -> Option<BulkAsk> {
    a.set_toast_bulk_ask(false);
    // 2026-10-26 (round 2a): …and the speed panel's mode question rides the same teardown, so every
    // raise and every dismissal that ends the rating question also ends it (a stale [Switch to …]
    // can never act). It has no captured subject beyond the card's own properties.
    a.set_toast_mode_ask(0);
    BULK_ASK.with(|c| c.borrow_mut().take())
}

/// Whether a captured question stands and `is_ours` says it is the asking surface's (R57 R6: a question belongs to the
/// surface it was raised on).
pub(crate) fn bulk_ask_matches(is_ours: impl Fn(&BulkAsk) -> bool) -> bool {
    BULK_ASK.with(|c| c.borrow().as_ref().is_some_and(is_ours))
}

/// Take the capture (leaving none behind) — [Yes]'s only door to it.
pub(crate) fn take_bulk_ask() -> Option<BulkAsk> {
    BULK_ASK.with(|c| c.borrow_mut().take())
}

/// Is a capture still ABOUT the same photographs? The plural-delete identity precedent: the
/// selection's generation, the folder's generation, and the folder itself. Pure → table-tested.
pub(crate) fn bulk_ask_current(ask: &BulkAsk, select_gen: u64, generation: u64, dir: &str) -> bool {
    ask.select_gen == select_gen && ask.generation == generation && ask.dir == dir
}

/// What [Yes] does, as a decidable object rather than three `if`s inside a closure.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum AskVerdict {
    /// Apply the CAPTURED targets.
    Apply,
    /// The surface that offers bulk is gone (panel closed, compare, immersive, empty selection) —
    /// the toast card outlives all four, so [Yes] must mirror the handler's own gate (L21/L26).
    NotArmed,
    /// The indices no longer mean the photographs the question named.
    MovedOn,
}

/// [Yes]'s whole decision. Pure → the four rig rows F-P5 names are a table, and the falsifier for
/// each term is one deleted line.
pub(crate) fn bulk_ask_verdict(
    ask: &BulkAsk,
    armed: bool,
    select_gen: u64,
    generation: u64,
    dir: &str,
) -> AskVerdict {
    if !armed {
        return AskVerdict::NotArmed;
    }
    if !bulk_ask_current(ask, select_gen, generation, dir) {
        return AskVerdict::MovedOn;
    }
    AskVerdict::Apply
}

/// Test-only reader for the capture (the differential rows assert the flag AND the value).
#[cfg(test)]
pub(crate) fn peek_bulk_ask() -> Option<BulkAsk> {
    BULK_ASK.with(|c| c.borrow().clone())
}

// ─── v0.8.131 (F-P6): THE DIRECTION OF A BULK RATING ───────────────────────────────────────────

/// The rating a bulk press should APPLY. v0.8.130 read the direction off ONE tile: a ★3 click on a
/// tile already rated 3 asked "Clear the rating on 12 photos?" while the same click on its
/// neighbour asked "Rate 12 photos 3★?" — the deciding input was one photograph's state, which is
/// meaningless for a group, and with Direct bulk rating on it was a silent inverted write.
///
/// The direction now comes from the SELECTION's uniform state, which is the same rule
/// `bulk_mark_sets` applies to flags and rejects:
///   * `pressed == 0` is a CLEAR by name, always;
///   * every target already at `pressed`, and re-press-clears is on ⇒ CLEAR (the group re-press);
///   * anything else ⇒ SET (never invent a clear from a mixed spread).
///
/// `uniform` is `None` for a mixed spread, an empty set, or any target whose rating cannot be read
/// — a missing index must fail toward SET, because the alternative is a clear nobody asked for.
/// Table-tested; called in exactly one place (`bulk_rate_request`), so the two invokers — the tile
/// stars and the keyboard digit — cannot disagree about it.
pub(crate) fn bulk_rate_target(pressed: i32, uniform: Option<i32>, re_press_clears: bool) -> i32 {
    if pressed <= 0 {
        return 0;
    }
    if re_press_clears && uniform == Some(pressed) {
        return 0;
    }
    pressed
}

/// The selection's uniform rating, or `None` when the spread is mixed / empty / unreadable.
pub(crate) fn uniform_rating(targets: &[usize], ratings: &[i32]) -> Option<i32> {
    let first = *ratings.get(*targets.first()?)?;
    for &i in targets.iter().skip(1) {
        if *ratings.get(i)? != first {
            return None;
        }
    }
    Some(first)
}

/// An operation that would change NOTHING never asks a question (L15's spirit: a marquee action in
/// its no-op state says so rather than staging a confirm whose Yes does nothing). Returns the
/// sentence to say, or `None` when there is real work to do.
pub(crate) fn bulk_rate_inert(n: usize, target: i32, uniform: Option<i32>) -> Option<String> {
    if uniform != Some(target) {
        return None;
    }
    Some(if target <= 0 {
        tr_plural!(n, "Nothing to clear on this {n} photo", "Nothing to clear on these {n} photos")
    } else {
        tr_plural!(n, "All {n} photo are already {target}★", "All {n} photos are already {target}★", target = target)
    })
}

/// [Yes] arriving after the selection moved on. It states the outcome and claims NO cause: the app
/// cannot know whether the user re-selected, a rescan landed, or the folder changed underneath.
pub(crate) fn bulk_ask_stale() -> String {
    i18n::tr("Not applied — the selection moved on").to_string()
}

// v0.8.133 (the visual wave, C-2): `bulk_rate_label` is GONE, and with it the `ctx-bulk-rate-label`
// property and its producer. It composed "Rate 12 photos…" for a menu row that was never declared —
// bound NOWHERE since v0.8.130 — so OQ3's kept-plumbing note was preserving a fallback for a control
// that did not exist. What replaced it is better than either option the record weighed: both context
// menus now carry the RATING STAR ROW itself, so the direction is not named in a label at all, it is
// shown by which stars are filled, and the press goes through the same ask the keyboard raises.
/// "Delete 12 photos…" — the ellipsis is the confirm dialog.
///
/// R27 (Delete round): the ellipsis promises a dialog, so it stays only where one opens.
pub(crate) fn bulk_delete_label(n: usize, asks: bool) -> String {
    if asks {
        tr_plural!(n, "Delete {n} photo…", "Delete {n} photos…")
    } else {
        tr_plural!(n, "Delete {n} photo", "Delete {n} photos")
    }
}
/// v1.0.0-rc (queue item 27, sheet 2.1 B2 b): the plural ROTATE rows' label — "Rotate 12 right".
///
/// The bare-count grammar of [`bulk_btn_label`], which is what every counted row in these two menus
/// wears. The DIRECTION word is this row's own rather than derived: a mark row's verb comes from
/// [`bulk_mark_sets`] because a mark is a toggle and the set's state decides which way a press goes;
/// a quarter-turn right is a quarter-turn right whatever the set already carries.
pub(crate) fn bulk_rotate_label(n: usize, cw: bool) -> String {
    if cw {
        tr_format!("Rotate {n} right", n = n)
    } else {
        tr_format!("Rotate {n} left", n = n)
    }
}

/// v1.0.0-rc (queue item 27, sheet 2.1 B2 b, OWNER RULING): what a rotated batch SAYS, including
/// what it could not turn — *"one Undo for the batch and a note for skipped animated GIFs"*.
///
/// The playback lane has no rotation, so an animated GIF in the set is skipped; and the bounded
/// probe has a THIRD answer (a truncated file, a sharing violation), which is not the same news and
/// does not blame the format. 5 October 2026 (Part 1, F2): a FOURTH — a GIF that is still only in
/// the cloud, which a batch must not open to probe (opening it downloads it; the amended cloud rule:
/// batch work never downloads cloud-only files). Its clause says how to fix it: open the photo,
/// which downloads that one file. The clauses are counts, joined after one em-dash, because the
/// sentence lands in a 5 000 ms result row beside every other bulk sentence this app speaks.
///
/// `turned == 0` says "Nothing rotated" rather than "Rotated 0 photos": a count of zero is not a
/// report of work, and the clause after it is the whole of the news.
///
/// Language packs (round 2): the head and each clause are whole counted messages; the clauses are
/// joined to the head (and to each other) by messages of their own, so a pack can punctuate them.
pub(crate) fn bulk_rotate_sentence(turned: usize, cw: bool, animated: usize, unreadable: usize, cloud: usize) -> String {
    let head = if turned == 0 {
        i18n::tr("Nothing rotated").to_string()
    } else if cw {
        tr_plural!(turned, "Rotated {n} photo right", "Rotated {n} photos right")
    } else {
        tr_plural!(turned, "Rotated {n} photo left", "Rotated {n} photos left")
    };
    let clauses = [
        (animated > 0).then(|| tr_plural!(animated, "{n} animated GIF skipped", "{n} animated GIFs skipped")),
        (unreadable > 0).then(|| tr_plural!(unreadable, "{n} GIF couldn't be checked", "{n} GIFs couldn't be checked")),
        (cloud > 0).then(|| {
            tr_plural!(
                cloud,
                "{n} cloud-only GIF skipped (open it first to download it from the cloud)",
                "{n} cloud-only GIFs skipped (open them first to download them from the cloud)"
            )
        }),
    ];
    let Some(clauses) = clauses
        .into_iter()
        .flatten()
        .reduce(|a, b| tr_format!("{skipped}, {unchecked}", skipped = a, unchecked = b))
    else {
        return head;
    };
    tr_format!("{rotated} — {gifs}", rotated = head, gifs = clauses)
}

/// The English sentence of [`bulk_rotate_sentence`], for the bulk-rotate log line (logs stay English).
pub(crate) fn bulk_rotate_sentence_english(turned: usize, cw: bool, animated: usize, unreadable: usize, cloud: usize) -> String {
    let head = if turned == 0 {
        "Nothing rotated".to_string()
    } else {
        format!(
            "Rotated {turned} photo{} {}",
            if turned == 1 { "" } else { "s" },
            if cw { "right" } else { "left" }
        )
    };
    let mut clauses: Vec<String> = Vec::new();
    if animated > 0 {
        clauses.push(format!("{animated} animated GIF{} skipped", if animated == 1 { "" } else { "s" }));
    }
    if unreadable > 0 {
        clauses.push(format!(
            "{unreadable} GIF{} couldn't be checked",
            if unreadable == 1 { "" } else { "s" }
        ));
    }
    if cloud > 0 {
        clauses.push(format!("{cloud} cloud-only GIF{} skipped", if cloud == 1 { "" } else { "s" }));
    }
    if clauses.is_empty() {
        head
    } else {
        format!("{head} — {}", clauses.join(", "))
    }
}

/// v1.0.0-rc (queue item 27, sheet 2.1 B3 b, OWNER RULING): the plural REVEAL row's label —
/// "Reveal 12 in Explorer" / "… in Finder".
///
/// Composed from [`crate::platform::PLATFORM`]`.file_manager` and never from a literal, because the
/// single row's `reveal_verb` is the same application named a different way and the two must not be
/// able to drift (a row asserts `reveal_verb == format!("Reveal in {file_manager}")`).
pub(crate) fn reveal_label(n: usize) -> String {
    tr_format!(
        "Reveal {n} in {file_manager}",
        n = n,
        file_manager = i18n::tr(crate::platform::PLATFORM.file_manager)
    )
}

/// v1.0.0-rc (queue item 27, sheet 2.1 B3 b): WHICH files a counted reveal highlights — ONE per
/// shot, `jpg` else `raw`, in selection order.
///
/// That is the single row's own rule (`on_reveal_shot`: `shot.jpg.as_ref().or(shot.raw.as_ref())`)
/// applied over the set, so the plural row and the single one point at the same file for the same
/// photograph. A shot with nothing on disk contributes nothing rather than a placeholder: the
/// `filter_map` is the same stale-index discipline the bulk copy door keeps.
pub(crate) fn reveal_paths(shots: &[&Shot]) -> Vec<PathBuf> {
    shots.iter().filter_map(|s| s.jpg.as_ref().or(s.raw.as_ref()).cloned()).collect()
}

/// The ask-first toast's question. Digit 0 is a CLEAR, and says so rather than claiming to
/// "rate 0 stars".
pub(crate) fn bulk_rate_ask(n: usize, stars: i32) -> String {
    if stars <= 0 {
        tr_plural!(n, "Clear rating on {n} photo?", "Clear rating on {n} photos?")
    } else {
        tr_plural!(n, "Rate all {n} photo {stars}★?", "Rate all {n} photos {stars}★?", stars = stars)
    }
}

/// v1.0.0-rc (queue item 30, §1.C — OWNER RULING 2.3a): **THE QUESTION WAS CANCELLED, AND NOTHING
/// HAPPENED.**
///
/// The owner: *"if another message displaces it before you answer, today it silently counts as
/// 'No'; the change makes a plain notice say the question was cancelled, so you know nothing
/// happened."* So this is a NOTIFICATION, not a second question — no verb the user can act on, and
/// the only two facts it carries are the ones the capture held: how many photographs, and whether
/// the press was a rating or a clear. It names neither the message that displaced it (the reader
/// can see that sentence directly above) nor a way back (there is none — pressing the digit again
/// is the way back, and it is the gesture the user already knows).
///
/// One composer for all three states (L28), because "Clear-rating" and the singular are exactly the
/// two places a second copy would drift.
pub(crate) fn ask_cancelled_line(n: usize, stars: i32) -> String {
    // Language packs (round 2): one whole counted message per question kind.
    if stars <= 0 {
        tr_plural!(n, "Clear-rating question cancelled — the photo is unchanged", "Clear-rating question cancelled — the {n} photos are unchanged")
    } else {
        tr_plural!(n, "Rating question cancelled — the photo is unchanged", "Rating question cancelled — the {n} photos are unchanged")
    }
}

/// The displacing card's whole text: the raiser's own sentence, and — only when this raise KILLED a
/// live question — [`ask_cancelled_line`] under it, on a second line of the same `Text`
/// (`wrap: word-wrap` honours the newline and the card's height is content-driven, so it grows by
/// exactly one line and only in this state).
///
/// A function rather than a `format!` at each of the two displacement sites: they are the whole
/// population (`operation_notices::show_transient_toast` and `operation_notices::step_notifs`), and a
/// sentence written out twice is one edit away from two sentences.
///
/// Language packs (round 2): two whole messages on two lines; the newline stays the layout's, not a
/// pack's (a translated sentence joined by a pack could drop it and merge the lines).
pub(crate) fn toast_with_ask_notice(text: &str, killed: Option<&BulkAsk>) -> String {
    match killed {
        Some(k) => format!("{text}\n{}", ask_cancelled_line(k.targets.len(), k.stars)),
        None => text.to_string(),
    }
}

/// v1.0.0-rc (queue item 30, §1.E — OWNER RULING 2.3c): **IS A SHARPER FRAME STILL OWED FOR THE
/// SHOT ON STAGE?**
///
/// The focus badge's fourth claim state rides this, and it is deliberately NOT `!detail-live`.
/// `detail-live` answers "is the full-res frame what you are looking at", and there are two live
/// states where the answer is no for ever: a PLAYING animated GIF owns the stage and never enters
/// the detail cache, and a recognised-but-undecodable source shows a placeholder no decode will
/// replace. A badge built on `!detail-live` would read "Loading…" over both of them until the
/// photographer navigated away — ledger L15, a word that never resolves.
///
/// So every term is a reason the wait is NOT real: `scrubbing` (the browse is on the fast tier on
/// purpose), `gif_active`, `unsupported`, `cached` (it is already here) and `failed` (a latched
/// failure has its own word and its own retry card). Pure, so the six single-term flips are a table
/// and each term's falsifier is one deleted `!`.
pub(crate) fn detail_pending(
    scrubbing: bool,
    gif_active: bool,
    unsupported: bool,
    cached: bool,
    failed: bool,
) -> bool {
    !scrubbing && !gif_active && !unsupported && !cached && !failed
}
/// The plural delete confirm's headline (kind 6's title slot) and body. The body names the file
/// magnitude, which is the number that actually leaves the folder: a RAW+JPG pick is two files.
pub(crate) fn bulk_delete_title(n: usize) -> String {
    tr_plural!(n, "Delete {n} photo?", "Delete {n} photos?")
}
/// Language packs (round 2): the first sentence counts photographs (the counted message) and files
/// (two whole messages, picked by English's rule `n == 1` — the `one_other` rule); the sidecar note
/// is its own counted message; and the closing sentence joins them in one message, so a pack can
/// place the note. English is unchanged, the "1 file go" included.
pub(crate) fn bulk_delete_body(shots: usize, files: usize, sidecars: usize) -> String {
    let bin = crate::platform::bin_noun();
    let head = if files == 1 {
        tr_plural!(shots, "{n} selected photo — {files} file go to the {bin}.", "{n} selected photos — {files} file go to the {bin}.", files = files, bin = bin)
    } else {
        tr_plural!(shots, "{n} selected photo — {files} files go to the {bin}.", "{n} selected photos — {files} files go to the {bin}.", files = files, bin = bin)
    };
    let note = match sidecars {
        0 => String::new(),
        k => tr_plural!(k, " (one XMP sidecar goes too)", " ({n} XMP sidecars go too)"),
    };
    tr_format!(
        "{photos_and_files}{sidecar_note} Recoverable from there, and Recover restores the whole batch.",
        photos_and_files = head,
        sidecar_note = note
    )
}

/// What a delete's dialog says, and it comes from the same [`DeleteRoute`] the job then runs (R22).
pub(crate) struct DeleteWords {
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) confirm: String,
}

/// R28: the plural dialog's words. On the bin route they're the ones above, and true. On a drive with no
/// bin and for photos only in the cloud they say so, because the photos won't come back.
pub(crate) fn bulk_delete_words(route: &DeleteRoute, shots: usize, files: usize, sidecars: usize) -> DeleteWords {
    let note = match sidecars {
        0 => String::new(),
        k => tr_plural!(k, " (one XMP sidecar goes too)", " ({n} XMP sidecars go too)"),
    };
    match route {
        DeleteRoute::Bin { .. } => DeleteWords {
            title: bulk_delete_title(shots),
            body: bulk_delete_body(shots, files, sidecars),
            confirm: crate::i18n::tr(crate::platform::PLATFORM.move_to_trash).to_string(),
        },
        DeleteRoute::NoBin => DeleteWords {
            title: crate::platform::no_bin_title_many(shots),
            body: crate::platform::no_bin_body_many(shots, files, &note),
            confirm: crate::platform::no_bin_confirm(),
        },
        DeleteRoute::CloudOnly(cloud) if cloud.len() >= shots => DeleteWords {
            title: crate::platform::cloud_only_title_many(shots),
            body: format!("{}{note}", crate::platform::cloud_only_body_many(shots)),
            confirm: crate::platform::cloud_only_confirm(),
        },
        // R24: some are only in the cloud, and the rest go to the bin.
        DeleteRoute::CloudOnly(cloud) => DeleteWords {
            title: bulk_delete_title(shots),
            body: format!("{}{note}", crate::platform::cloud_only_body_mixed(cloud.len(), shots)),
            confirm: crate::i18n::tr("Delete").to_string(),
        },
    }
}
/// v0.8.155 (D2, owner ruling 2): the notification toast's longest linger, in WALL-CLOCK
/// milliseconds. The ruling is "10 s linger (was 30)" — 30 being the 1800-frame undoable/recover
/// rung at 16 ms/tick. This is both the top rung of `step_notifs`' ladder and the clamp
/// `show_transient_toast` applies to whatever a caller passes, so there is one number and one place
/// to change it (L29: a clock constant that appears in two loops is one drifted copy from a bug).
pub(crate) const TOAST_MS_MAX: i32 = 10_000;
/// R29 (owner chose B, "about 3 s", tune by clicking): a clean delete's card. It asks for no attention: the
/// next photo is the confirmation, and this names the one that went and offers the way back.
pub(crate) const CLEAN_DELETE_CARD_MS: i32 = 3_000;
/// R36: a clean Recover's short card, for a person who has moved on, as long as the other plain notices.
pub(crate) const RECOVERED_CARD_MS: i32 = 5_000;
/// v1.0.0-rc (queue item 30, §1.A — OWNER RULING 2.3a): **A QUESTION'S OWN LINGER**, in the same
/// wall-clock milliseconds. [`TOAST_MS_MAX`] is the cap for NOTICES — v0.8.155's ruling 2 is about
/// how long the app should keep TELLING you something — and the ask-first bulk rating is not a
/// notice: it is a question about N photographs that the person reading it paces. At 10 s it shared
/// its clock with "Path copied" and self-answered No while a photographer was still counting the
/// selection. The ruled exception is 20 s, and `show_ask_toast` is the one raiser that sets it,
/// deliberately WITHOUT the clamp its sibling applies (one number, one place — L29).
pub(crate) const ASK_MS: i32 = 20_000;
/// v1.0.0-rc (queue item 30, §1.D — OWNER RULING 2.3b): how long a rate-limited REFUSAL toast waits
/// before it will repeat itself.
///
/// COUNTED, not remembered: it was FIVE hand-written `1500`s in `main.rs` — the cull key's gate,
/// the compare 1:1 refusal, the both-halves-pinned navigation refusal, the close-request deferral
/// and the delete-key-in-compare refusal, gone since Del works in Compare (R5) — and item 30 adds a
/// caller in the wheel's advance (`navigation.rs`). The ruling is "the same brief toast the other refusal shows", so the sameness
/// has to be a fact of the code and not a coincidence of literals that happen to agree (L29: a clock
/// constant appearing in more than one loop is one drifted copy away from a bug). All of them read this.
///
/// The `Duration::from_millis(1500)` that survives in `main.rs` is NOT one of these: it is the
/// `FALCON_DEBUG_SETTINGS` hook's one-shot open delay, a different clock with one caller.
pub(crate) const REFUSAL_TOAST_GAP_MS: u64 = 1_500;
/// v1.0.0-rc (queue item 30, §1.D — owner ruling 2.3b): the wheel's own refusal sentence. It is the
/// cull key's, with the GESTURE'S verb: that one says "press again" because a key was pressed, and
/// a notch is scrolled. Said only where a load really is pending — the C7 wait bar refused because
/// the next photo has nothing to show yet (L30).
pub(crate) const WHEEL_WAIT_TOAST: &str = tr_noop!("Still loading — scroll again when the next photo appears");
/// v0.8.119 (design-sweep Y60): the five Selection-panel empty-state hints.
pub(crate) struct SelectionHints {
    pub(crate) picks: String,
    pub(crate) rejects: String,
    pub(crate) rated: String,
    pub(crate) rotated: String,
    pub(crate) any: String,
}

/// The rating keys as ONE phrase. The five rate actions are independently rebindable, so the
/// shipped "1–5" is only true while they are contiguous defaults; anything else is spelled out.
/// Unbound rate actions drop out entirely (never the `pretty_key("")` em-dash placeholder, which
/// would read as a key you could press). Pure.
fn rating_keys_phrase(map: &HashMap<String, String>) -> Option<String> {
    let keys: Vec<String> = (1..=5)
        .map(|i| menu_shortcut(map, &format!("rate{i}")))
        .filter(|k| !k.is_empty())
        .collect();
    if keys.is_empty() {
        return None;
    }
    if keys.len() == 5 && keys == ["1", "2", "3", "4", "5"] {
        return Some("1–5".to_string()); // the default run, in the app's own shorthand
    }
    Some(keys.join(" "))
}

/// Compose the Selection empty-state hints from the LIVE keymap. Pure (unit-tested) — the panel
/// used to ship fixed "Press P / X / R / 1–5" strings while all four actions are rebindable, so the
/// one surface whose job is to teach the empty state taught the wrong key to anyone who remapped.
/// An unbound action loses the "Press <key>" frame and states the action instead, so the sentence
/// is still useful (and still true) when there is no key to name.
pub(crate) fn selection_empty_hints(map: &HashMap<String, String>) -> SelectionHints {
    let flag = menu_shortcut(map, "flag");
    let reject = menu_shortcut(map, "reject");
    let rot = menu_shortcut(map, "rotcw");
    let rates = rating_keys_phrase(map);
    // Language packs (round 2): each hint is one whole message; the key names are values.
    let picks = if flag.is_empty() {
        i18n::tr("Flag a keeper while browsing (bind a key in Settings → Controls).").to_string()
    } else {
        tr_format!("Press {key} on a photo to flag a keeper.", key = flag)
    };
    let rejects = if reject.is_empty() {
        i18n::tr("Reject a photo while browsing (bind a key in Settings → Controls).").to_string()
    } else {
        tr_format!("Press {key} to reject a photo.", key = reject)
    };
    let rated = match &rates {
        Some(r) => tr_format!("Press {keys} while browsing to rate.", keys = r),
        None => i18n::tr("Rate a photo while browsing (bind the rating keys in Settings → Controls).")
            .to_string(),
    };
    let rotated = if rot.is_empty() {
        i18n::tr("Rotate a photo while browsing (bind a key in Settings → Controls).").to_string()
    } else {
        tr_format!("Press {key} on a photo to rotate it.", key = rot)
    };
    // The catch-all line lists whatever IS bound, in the panel's own "key = action" shorthand —
    // one whole message for each combination of bound actions (language packs, round 2: the
    // comma list is never assembled from pieces).
    let any = match (!flag.is_empty(), !reject.is_empty(), &rates) {
        (true, true, Some(r)) => tr_format!(
            "While browsing: {flag} = flag, {reject} = reject, {rate} = rate.",
            flag = flag,
            reject = reject,
            rate = r
        ),
        (true, true, None) => {
            tr_format!("While browsing: {flag} = flag, {reject} = reject.", flag = flag, reject = reject)
        }
        (true, false, Some(r)) => tr_format!("While browsing: {flag} = flag, {rate} = rate.", flag = flag, rate = r),
        (false, true, Some(r)) => {
            tr_format!("While browsing: {reject} = reject, {rate} = rate.", reject = reject, rate = r)
        }
        (true, false, None) => tr_format!("While browsing: {flag} = flag.", flag = flag),
        (false, true, None) => tr_format!("While browsing: {reject} = reject.", reject = reject),
        (false, false, Some(r)) => tr_format!("While browsing: {rate} = rate.", rate = r),
        (false, false, None) => {
            i18n::tr("Flag, reject or rate a photo while browsing — bind the keys in Settings → Controls.")
                .to_string()
        }
    };
    SelectionHints { picks, rejects, rated, rotated, any }
}


/// v0.8.181 (pre-merge review) — **THE EXPORT'S TARGET LIST, IN ONE PLACE.**
///
/// `on_export_web` composes its index vector out of two rules: the adapting column acts at all only
/// outside Rejects ([`out_col1_targets`]), and what it acts ON is the displayed feed minus the
/// rejects the toggle excludes ([`out_effective_targets`]). The watermark PREVIEW is supposed to
/// sample the first photograph that batch will process, and it was walking raw index order for
/// `MARK_FLAG` instead — a rule the exporter stopped using at v0.8.130. On any category other than
/// Picks, and on Picks whenever the displayed feed is not raw order, the preview was tuned on a
/// photograph the export never touches; the mark's size is a fraction of the output long edge and
/// its position is fractional, so a mark tuned on the wrong aspect lands somewhere else on the
/// real ones.
///
/// One helper, two callers, so the pair cannot drift again — the F-P7 lesson, applied to the third
/// consumer nobody had counted.
pub(crate) fn out_export_target_list(
    filt: i32,
    order: Vec<usize>,
    marks: &[u8],
    include_rejects: bool,
) -> Vec<usize> {
    let feed = if out_col1_targets(filt) { order } else { Vec::new() };
    out_effective_targets(feed, marks, include_rejects).0
}

/// v0.8.158 (B1a, OWNER RULING Q31) — **THE CONTEXT MENU'S SUBJECT LINE.**
///
/// "when the menu targets multiple images the header reads **\[n\] images**" (the ruling, verbatim
/// form: literal digit + the word). `bulk_scoped` is the SAME predicate the menu's star row and its
/// counted bulk rows arm on — `bulk_actions_allowed` AND the clicked photo being in the selection —
/// so the header can never say "3 images" over a menu whose verbs act on one, or name one file over
/// a menu whose verbs act on three. Composed in Rust because Slint has no int+string concatenation,
/// which is the same reason every other counted row in these two menus is published rather than
/// derived UI-side.
///
/// The singular arm is the FILENAME, not a count: a menu targeting one photograph names it. An
/// empty name (an out-of-range target, the empty state) yields an empty header, which the menu
/// renders as a blank 32px row rather than a lie — the same honest-blank grammar the EXIF panel's
/// header uses on a folder swap.
pub(crate) fn ctx_menu_header(n_selected: usize, bulk_scoped: bool, name: &str) -> String {
    if bulk_scoped && n_selected > 1 {
        tr_plural!(n_selected, "{n} image", "{n} images")
    } else {
        name.to_string()
    }
}

#[cfg(test)]
#[path = "selection_bulk_tests.rs"]
mod tests;

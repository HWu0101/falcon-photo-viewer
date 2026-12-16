//! A windowed photo list prepared from the Library's displayed order.
//! Whole folders take precedence over the 4,000-entry neighbour target. Preparation owns no UI
//! state and reads saved review data without conversion or writes. Its session feeds the existing
//! photo-list landing through explicit Library context; clicks and window controls are separate.
use crate::{
    head_service::PhotoKey,
    identity::FolderIx,
    review_peek::{self, PeekWhy, ReviewPeek, ReviewSource},
    roll_model::{Cut, Node, RollSnapshot},
    support::{self, FolderAttrs, ListingStamps, ManifestRec, ReviewLoad, ReviewUnreadable, Sel},
};
use falcon_decode::Shot;
use std::{collections::{BTreeMap, HashSet}, ops::Range, path::PathBuf, sync::Arc};

pub(crate) const WINDOW_TARGET: usize = 4_000;

/// The ranks a photo list holds: one stretch, or, for a Compare of two chosen photos further apart than one stretch
/// (`Source::two_stretches`), the ranks from the lower half's stretch's start to the higher one's end with the ranks
/// between the two stretches (the second part) that the list does not hold.
pub(crate) type Held = (Range<usize>, Option<Range<usize>>);

/// The rank ranges a held list is made of, in order (the second empty for one stretch).
fn parts((range, gap): &Held) -> [Range<usize>; 2] {
    match gap {
        Some(gap) => [range.start..gap.start, gap.end..range.end],
        None => [range.clone(), range.end..range.end],
    }
}

/// Widen a held list to take in `rank`: past either end as one stretch widens, or into the gap from its nearer side
/// (the gap closes when nothing is left of it).
fn take_in((range, gap): &mut Held, rank: usize) {
    range.start = range.start.min(rank);
    range.end = range.end.max(rank + 1);
    if let Some(between) = gap.as_mut() {
        if between.contains(&rank) {
            if rank - between.start < between.end - rank { between.start = rank + 1 } else { between.end = rank }
        }
        if between.start >= between.end { *gap = None; }
    }
}

/// The ONE rank-window rule. Timeline keeps a centred rank range. Folder mode closes the range
/// over every included rank of every folder touched by a centred soft-target span. Looking up selected folders' record keys avoids a whole-order
/// scan for a small window. Missing keys stay excluded by the displayed order/filter.
#[cfg(test)]
pub(crate) fn rank_window(snapshot: &RollSnapshot, anchor: usize, target: usize) -> Option<Range<usize>> {
    rank_window_in(snapshot.cut,&snapshot.order.photos,&snapshot.order.ranks,&snapshot.folders,anchor,target)
}
fn rank_window_in(cut: Cut, photos: &[PhotoKey], ranks: &std::collections::HashMap<PhotoKey,usize>,
    folders: &BTreeMap<u32,Node>, anchor:usize, target:usize) -> Option<Range<usize>> {
    let n = photos.len();
    if anchor >= n { return None; }
    let target = target.max(1).min(n);
    // Centre the desired span before closing whole folders. Starting with an oversized folder
    // and stopping at its size would never bring in its neighbour as navigation neared an edge.
    let start = anchor.saturating_sub(target / 2).min(n - target);
    let mut range = start..start + target;
    if cut != Cut::Folder { return Some(range); }
    let mut visited = HashSet::new();
    let mut pending: Vec<_> = photos[range.clone()].iter().map(|key| key.folder).collect();
    while let Some(folder) = pending.pop() {
        if !visited.insert(folder) { continue; }
        let node = folders.get(&folder)?;
        let before = range.clone();
        for row in 0..node.record.len() {
            #[cfg(test)] RANGE_WORK.with(|v| v.set(v.get() + 1));
            if let Some(&rank) = ranks.get(&PhotoKey { folder, row: row as u32 }) {
                range.start = range.start.min(rank);
                range.end = range.end.max(rank + 1);
            }
        }
        for rank in (range.start..before.start).chain(before.end..range.end) {
            pending.push(photos[rank].folder);
        }
    }
    Some(range)
}

/// All read-side state of one included folder, not only the compact record's mark bits.
pub(crate) struct PreparedFolder {
    pub(crate) owner: FolderIx,
    pub(crate) dir: PathBuf,
    pub(crate) photos: BTreeMap<String, Sel>,
    pub(crate) rotations: BTreeMap<String, u8>,
    pub(crate) attrs: FolderAttrs,
    pub(crate) had_file: bool,
    pub(crate) from_ledger: bool,
    pub(crate) review_load: ReviewLoad,
    pub(crate) manifest: Option<BTreeMap<String, ManifestRec>>,
    pub(crate) identity: Option<support::FolderId>,
    pub(crate) delete_asks: bool,
    pub(crate) stamps: ListingStamps,
}
impl PreparedFolder {
    fn from_peek(node: &Node, peek: ReviewPeek) -> Self {
        let mut value = Self {
            owner: node.record.folder, dir: (*node.path).clone(), photos: BTreeMap::new(),
            rotations: BTreeMap::new(), attrs: FolderAttrs::default(), had_file: false,
            from_ledger: false, review_load: ReviewLoad::Absent, manifest: None,
            identity: None, delete_asks: true, stamps: ListingStamps::new(),
        };
        match peek {
            ReviewPeek::Absent => {}
            ReviewPeek::Known { snapshot, source, .. } => {
                value.photos = snapshot.photos;
                value.rotations = snapshot.rotations;
                value.attrs = snapshot.attrs;
                value.had_file = source != ReviewSource::Ledger;
                value.from_ledger = source == ReviewSource::Ledger;
                value.review_load = ReviewLoad::Loaded;
            }
            ReviewPeek::Unknown(why) => {
                value.had_file = true;
                value.review_load = ReviewLoad::Unresolved(match why {
                    PeekWhy::TooLarge => ReviewUnreadable::TooLarge,
                    PeekWhy::Damaged => ReviewUnreadable::Damaged,
                    _ => ReviewUnreadable::ReadError,
                });
            }
        }
        value
    }
    fn read(node: &Node) -> Self {
        let cloud_dir = falcon_decode::file_is_cloud_placeholder(&node.path);
        let peek = if cloud_dir {
            // Already resident unsaved bytes remain usable; do not probe children of a recalled directory.
            support::unsaved_review_bytes(&node.path)
                .and_then(|bytes| support::parse_selection(&bytes).ok())
                .map(|file| ReviewPeek::Known { snapshot: file.into(), source: ReviewSource::Ledger, stamp: None })
                .unwrap_or(ReviewPeek::Unknown(PeekWhy::CloudOnly))
        } else { review_peek::review_peek(&node.path) };
        let mut value = Self::from_peek(node, peek);
        // The review loader checks its own file gates, including the unsaved ledger first.
        // The manifest is a separate read and must pass its own cloud gate.
        value.had_file = cloud_dir || [support::SELECTION_FILE, support::LEGACY_SELECTION_FILE]
            .iter().any(|name| node.path.join(name).exists());
        value.manifest = export_record(&node.path, cloud_dir);
        if !cloud_dir {
            value.identity = support::folder_identity(&node.path);
            value.delete_asks = support::delete_asks(&node.path);
        }
        value
    }
}

/// A FOLDER'S RECORD OF WHAT FALCON EXPORTED INTO IT (`falcon_export.json`), as the Library reads it: for the photo view
/// of a photo opened from the Library (its "Select new / edited") and for the Library's own "Select new / edited"
/// (`roll_select_new.rs`). `cloud_dir`: the folder is only in the cloud. A folder or a record only in the cloud has none,
/// and is never downloaded; so has a folder Falcon never exported into, or a record that cannot be read.
pub(crate) fn export_record(dir: &std::path::Path, cloud_dir: bool) -> Option<std::collections::BTreeMap<String, support::ManifestRec>> {
    if cloud_dir || falcon_decode::file_is_cloud_placeholder(&dir.join(support::EXPORT_MANIFEST_FILE)) {
        return None;
    }
    support::read_export_manifest(dir).map(|m| m.files)
}

/// One owned list, in roll order, with its actual owners and exact file stamps. Folder review maps
/// remain whole so the landing can retain moved-out entries and merge newer live values on acceptance.
pub(crate) struct PreparedWindow {
    /// Original displayed snapshot; working ranks after a member refresh belong to source.
    #[cfg_attr(not(test), expect(dead_code, reason = "read only by the tests"))]
    pub(crate) snapshot: Arc<RollSnapshot>,
    source: Arc<source::Source>,
    /// The ranks from the list's first photo to its last; `gap`, the ranks between them it does not hold (the two
    /// halves' stretches of a Compare further apart than one stretch, `Held`).
    pub(crate) range: Range<usize>,
    pub(crate) gap: Option<Range<usize>>,
    pub(crate) target: PhotoKey,
    pub(crate) keys: Vec<PhotoKey>,
    pub(crate) shots: Vec<Shot>,
    pub(crate) owners: Vec<FolderIx>,
    pub(crate) ratings: Vec<i32>,
    pub(crate) marks: Vec<u8>,
    pub(crate) stamps: ListingStamps,
    pub(crate) folders: BTreeMap<u32, PreparedFolder>,
    reread_replacements: [Option<(PhotoKey, PhotoKey)>; 2],
}

fn slot_at(range: &Range<usize>, gap: Option<&Range<usize>>, rank: usize) -> Option<usize> {
    if !range.contains(&rank) || gap.is_some_and(|g| g.contains(&rank)) { return None; }
    Some(rank - range.start - gap.filter(|g| g.end <= rank).map_or(0, Range::len))
}

impl PreparedWindow {
    pub(crate) fn rank_at(&self, slot: usize) -> usize {
        let rank = self.range.start + slot;
        rank + self.gap.as_ref().filter(|g| g.start <= rank).map_or(0, Range::len)
    }
}

#[cfg(test)]
fn prepare_with(snapshot: Arc<RollSnapshot>, rank: usize, cancelled: &dyn Fn() -> bool,
    read_folder: impl Fn(&Node) -> PreparedFolder) -> Option<PreparedWindow> {
    if cancelled() { return None; }
    let range = rank_window(&snapshot, rank, WINDOW_TARGET)?;
    prepare_range(source::Source::new(snapshot), (range, None), rank, cancelled, read_folder)
}
fn prepare_range(source: Arc<source::Source>, held: Held, rank: usize, cancelled: &dyn Fn() -> bool,
    read_folder: impl Fn(&Node) -> PreparedFolder) -> Option<PreparedWindow> {
    source.prepare_runs();
    let target = source.photos()[rank];
    let parts = parts(&held);
    let len = parts.iter().map(Range::len).sum();
    let (range, gap) = held;
    let mut result = PreparedWindow {
        snapshot: source.original.clone(), source: source.clone(), range, gap, target,
        keys: Vec::with_capacity(len), shots: Vec::with_capacity(len),
        owners: Vec::with_capacity(len), ratings: Vec::with_capacity(len),
        marks: Vec::with_capacity(len), stamps: ListingStamps::new(), folders: BTreeMap::new(), reread_replacements: [None; 2],
    };
    for &key in parts.into_iter().flat_map(|part| &source.photos()[part]) {
        if cancelled() { return None; }
        let node = source.folders().get(&key.folder)?;
        let folder = result.folders.entry(key.folder).or_insert_with(|| {
            let mut folder = read_folder(node);
            folder.stamps.include_picture_files(&node.record.picture_files);
            result.stamps.include_picture_files(&node.record.picture_files);
            folder
        });
        let mut shot = node.record.shot(&node.path, key.row as usize);
        shot.id = result.shots.len();
        let (jpg, raw) = node.record.file_stamps(key.row as usize);
        for (path, stamp) in [(shot.jpg.as_ref(), jpg), (shot.raw.as_ref(), raw)] {
            if let (Some(path), Some(stamp)) = (path, stamp) { result.stamps.insert(path.clone(), stamp); folder.stamps.insert(path.clone(), stamp); }
        }
        let saved = folder.photos.get(&shot.name).copied().unwrap_or_default();
        result.ratings.push(i32::from(saved.rating.min(5)));
        result.marks.push(if saved.reject { support::MARK_REJECT } else if saved.flag { support::MARK_FLAG } else { 0 });
        result.owners.push(node.record.folder);
        result.keys.push(key);
        result.shots.push(shot);
    }
    Some(result)
}

#[cfg(test)]
thread_local! { static RANGE_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
mod source;
mod refresh;
pub(crate) use refresh::{read_member_scan, MemberListing};
mod write_gate;
pub(crate) use write_gate::{WriteAction, install_context, library_installed, marks_through_library, permit, permit_index, permit_list, recording_allowed, seam, shown_span};
mod landing;
pub(crate) use landing::*;
mod session;
#[allow(unused_imports)] // Position/return/event types are exposed for the separate interface step.
pub(crate) use session::{ListFolders, OpenSession, ReadyWindow, Ticket, WindowEvent, ReturnPoint, Position, WINDOW_MARGIN};
#[cfg(test)]
pub(crate) use session::test_busy;
#[cfg(test)]
pub(crate) use write_gate::set_seam;

#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_merge_layer;

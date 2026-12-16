//! WHETHER A PUBLISHED LIST'S FIRST PHOTO IS ITS REAL FIRST PHOTO: no folder still to be read, and no date or star still
//! to come, can put another photo before it. "Show all in photo view" opens the photo view at that photo and never at
//! one that a later read moves (`roll_open.rs`; the owner, 1 December 2026: "no, get the real sorting first, if it is
//! not sorted by name or an already cached sort, otherwise show first photo immediately").
//!
//! - **Timeline** (all photos, days, months, years): every photo of the tree can be the earliest, so the whole walk
//!   and every date (`DateProgress::complete`; dates the capture date cache already holds count as read).
//! - **Folder by folder and merged**: the decision is about the group that holds photo 1 (groups before it can hold no
//!   photo: an empty merged group, a folder the walk could not look into; they are folders that sort before it, so the
//!   rule below requires them read, and one that cannot be read holds the decision until the walk ends). That group's
//!   run (`folder.rs`, `runs`: a single folder, or a folder merged with everything under it) must be read whole, every
//!   folder that comes before it in the depth-first order of runs must be read with all the folders inside it found,
//!   and every folder above it must have all the folders inside it found (an unread one could sort first). With
//!   folders ordered by their earliest or latest date, the order of folders beside each other needs the dates of
//!   everything under them: the whole walk (and every date, where that date is the date taken: no photo's date left
//!   unread, `DateProgress::unread`), except where the group is the Library folder's own photos, which always come
//!   first.
//! - **Inside that group**: name, date modified, date created, size and type come with the listing; date taken needs
//!   the group's dates (`Slice::dates_settled`: the group is in its real capture order; dates the capture date cache
//!   held at the listing are there at once); rating needs the stars, which this decides for every folder at once
//!   (`CountState` past `Counting`: the walk has ended and every folder's review data is read).
use super::*;
use crate::{library_record::FolderState, support::SortMethod};

/// Whose dates the first photo waits on ([`RollSnapshot::dates_the_first_photo_waits_on`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum DatesAwaited {
    #[default]
    Nothing,
    /// The photos of these folders.
    Folders(std::collections::BTreeSet<u32>),
    Every,
}
impl DatesAwaited {
    pub(crate) fn covers(&self, folder: u32) -> bool {
        match self {
            Self::Nothing => false,
            Self::Folders(folders) => folders.contains(&folder),
            Self::Every => true,
        }
    }
}

impl RollSnapshot {
    /// Folder and row numbers are meaningful within one walk. Its root identity survives all publications.
    pub(crate) fn same_walk(&self, other: &Self) -> bool {
        self.folders.get(&0).zip(other.folders.get(&0)).is_some_and(|(a, b)| Arc::ptr_eq(&a.path, &b.path))
    }

    /// Called for snapshots of the same walk. Count-only updates can keep the same picture revision.
    pub(crate) fn same_publication(&self, other: &Self) -> bool {
        self.revision == other.revision && self.review_counts.source_revision == other.review_counts.source_revision
            && self.progress == other.progress && self.date_progress == other.date_progress
    }

    /// True when [`RollSnapshot::order`]'s first photo is the list's real first photo (see the module's text).
    pub(crate) fn first_photo_decided(&self) -> bool {
        let whole = matches!(self.progress, Progress::Finished | Progress::StoppedNotAnswering);
        if self.cut != Cut::Folder {
            return whole && self.date_progress.complete && !self.order.photos.is_empty();
        }
        let Some(first) = self.order.slices.iter().find(|slice| slice.ranks.contains(&0)) else { return false };
        let keys = match self.folder_sort.0 {
            SortMethod::Taken => first.dates_settled,
            SortMethod::Rating => self.review_counts.state != CountState::Counting,
            _ => true,
        };
        if !keys {
            return false;
        }
        if whole {
            return first.root == 0 && !first.merged
                || !self.folder_order.uses_capture(self.folder_sort.0) || self.date_progress.unread == 0;
        }
        if self.folder_order.method != FolderOrderMethod::Name && first.root != 0 {
            return false;
        }
        self.read_before(first)
    }

    /// The photos whose dates [`RollSnapshot::first_photo_decided`] still waits on, by the same rule: every photo's on
    /// the Timeline, and where folders beside each other go by their dates; else, by date taken, the first group's
    /// folders until its dates are settled: every part of its run (`folder.rs`, `build_folder`: a merged group's part
    /// is settled only when the whole group is, its Picks and exports too; Codex review 130). A "Show all in photo
    /// view" waiting for its first photo marks these reads as awaited (`roll_thumbs.rs`, `queue_dates`): the person
    /// waits on them, so they are not work ahead.
    pub(crate) fn dates_the_first_photo_waits_on(&self) -> DatesAwaited {
        if self.cut != Cut::Folder {
            return DatesAwaited::Every;
        }
        let first = self.order.slices.iter().find(|slice| slice.ranks.contains(&0));
        if self.folder_order.uses_capture(self.folder_sort.0) && !first.is_some_and(|f| f.root == 0 && !f.merged) {
            return DatesAwaited::Every;
        }
        match first {
            Some(first) if self.folder_sort.0 == SortMethod::Taken && !first.dates_settled => DatesAwaited::Folders(
                self.order.slices.iter().filter(|part| part.root == first.root).flat_map(|part| part.folders.iter().copied())
                    .collect()),
            _ => DatesAwaited::Nothing,
        }
    }

    /// The list will not change any more from this walk: the walk has ended and, where its order goes by the date
    /// taken, every date it needs is read. Folder by folder: no photo's date left unread (`DateProgress::unread`; what
    /// the date pass reads, the roll's or the unshown picture worker's, and dates the capture date cache gave at the
    /// listing). Rating also waits for review counts. Days, Months, Years and All photos use
    /// `DateProgress::complete`, including capture-date placement when applicable.
    pub(crate) fn list_final(&self) -> bool {
        if !matches!(self.progress, Progress::Finished | Progress::StoppedNotAnswering) {
            return false;
        }
        if self.cut != Cut::Folder {
            return self.date_progress.complete;
        }
        let by_capture = self.folder_sort.0 == SortMethod::Taken || self.folder_order.uses_capture(self.folder_sort.0);
        (!by_capture || self.date_progress.unread == 0)
            && (self.folder_sort.0 != SortMethod::Rating || self.review_counts.state != CountState::Counting)
    }

    /// No folder still to be found or read stands before the first group, or inside its run.
    fn read_before(&self, first: &Slice) -> bool {
        let mut found: HashMap<u32, usize> = HashMap::new();
        for node in self.folders.values() {
            if let Some(parent) = node.parent { *found.entry(parent).or_default() += 1; }
        }
        let chain = |ix: u32| {
            let mut chain = vec![ix];
            while let Some(parent) = self.folders.get(chain.last().unwrap()).and_then(|n| n.parent) { chain.push(parent); }
            chain.reverse();
            chain
        };
        let to_first = chain(first.root);
        self.folders.values().all(|node| {
            let unread = node.record.state != FolderState::Complete;
            let unfound = found.get(&node.ix).copied().unwrap_or(0) < node.children;
            if !unread && !unfound {
                return true;
            }
            let to_node = chain(node.ix);
            let common = to_first.iter().zip(&to_node).take_while(|(a, b)| a == b).count();
            match (common == to_node.len(), common == to_first.len()) {
                // The first group's own folder: read; with its run merged, every folder inside it found too.
                (true, true) => !(unread || first.merged && unfound),
                // Above it: a folder not found yet could sort before the branch the first group is on.
                (true, false) => false,
                // Inside it: part of the first group's run only when the run is merged.
                (false, true) => !first.merged,
                // Beside it: it matters when its branch comes first where the two branches part.
                (false, false) => {
                    let (here, there) = (&self.folders[&to_node[common]], &self.folders[&to_first[common]]);
                    let order = folder::natural_path_cmp(&here.path, &there.path);
                    !(if self.folder_order.descending { order.is_gt() } else { order.is_lt() })
                }
            }
        })
    }
}

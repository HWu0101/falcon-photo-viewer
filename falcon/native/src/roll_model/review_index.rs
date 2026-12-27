//! Persistent, counted rank ranges. The worker builds the index in the roll's photo order.
//! Both worker and displayed edits copy only the path to one 64-photo leaf. A window skips
//! entire subtrees by the requested tab and rating, including when its first row is near the end.
use super::{FilePhoto, RollOrder, RollSnapshot};
#[cfg(test)]
use super::Cut;
use std::{borrow::Cow, ops::Range, sync::Arc};

const LEAF: usize = 64;
const DIGITS: usize = 6;
const MODES: usize = 6;
pub(super) const MARKS: u8 = 31;
pub(super) const TURNS: u8 = 3 << 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum ReviewFilter {
    All,
    Reviewed,
    Picks,
    Rejects,
    Rated,
    Rotated,
}

impl ReviewFilter {
    const EACH: [Self; MODES] = [
        Self::All,
        Self::Reviewed,
        Self::Picks,
        Self::Rejects,
        Self::Rated,
        Self::Rotated,
    ];
    fn includes(self, bits: u8) -> bool {
        match self {
            Self::All => bits != 0,
            Self::Reviewed => bits & MARKS != 0,
            Self::Picks => bits & 8 != 0,
            Self::Rejects => bits & 16 != 0,
            Self::Rated => bits & 7 != 0,
            Self::Rotated => bits & TURNS != 0,
        }
    }
}

#[derive(Clone)]
enum Children {
    Leaf([u8; LEAF]),
    Split([Option<Arc<Branch>>; 2]),
}

#[derive(Clone)]
struct Branch {
    counts: [[u32; DIGITS]; MODES],
    children: Children,
}

impl Branch {
    fn new(width: usize) -> Self {
        let children = if width == LEAF {
            Children::Leaf([0; LEAF])
        } else {
            Children::Split([None, None])
        };
        Self {
            counts: [[0; DIGITS]; MODES],
            children,
        }
    }
    fn count(&self, filter: ReviewFilter, digit: Option<u8>) -> usize {
        let counts = &self.counts[filter as usize];
        match digit {
            Some(digit) => counts.get(digit as usize).copied().unwrap_or(0) as usize,
            None => counts.iter().map(|&n| n as usize).sum(),
        }
    }
    fn update(
        slot: &mut Option<Arc<Self>>,
        width: usize,
        rank: usize,
        mask: u8,
        value: u8,
    ) -> (u8, u8) {
        if slot.is_none() && value & mask == 0 {
            return (0, 0);
        }
        let node = Arc::make_mut(slot.get_or_insert_with(|| Arc::new(Self::new(width))));
        let (old, new) = match &mut node.children {
            Children::Leaf(rows) => {
                let old = rows[rank];
                rows[rank] = old & !mask | value & mask;
                (old, rows[rank])
            }
            Children::Split(children) => {
                let half = width / 2;
                Self::update(&mut children[rank / half], half, rank % half, mask, value)
            }
        };
        if old != new {
            for filter in ReviewFilter::EACH {
                let counts = &mut node.counts[filter as usize];
                counts[(old & 7) as usize] -= u32::from(filter.includes(old));
                counts[(new & 7) as usize] += u32::from(filter.includes(new));
            }
            if new == 0 && node.count(ReviewFilter::All, None) == 0 {
                *slot = None;
            }
        }
        (old, new)
    }

    fn visit(
        &self,
        ranks: Range<usize>,
        filter: ReviewFilter,
        digit: Option<u8>,
        skip: &mut usize,
        take: &mut usize,
        emit: &mut impl FnMut(usize, u8),
    ) {
        let len = self.count(filter, digit);
        if *take == 0 || len <= *skip {
            *skip = skip.saturating_sub(len);
            return;
        }
        match &self.children {
            Children::Leaf(rows) => {
                for (i, &bits) in rows.iter().enumerate() {
                    if !filter.includes(bits) || digit.is_some_and(|d| bits & 7 != d) {
                        continue;
                    }
                    if *skip != 0 {
                        *skip -= 1;
                        continue;
                    }
                    emit(ranks.start + i, bits);
                    *take -= 1;
                    if *take == 0 {
                        break;
                    }
                }
            }
            Children::Split(children) => {
                let half = ranks.len() / 2;
                for (i, child) in children.iter().enumerate() {
                    if let Some(child) = child {
                        let start = ranks.start + i * half;
                        child.visit(start..start + half, filter, digit, skip, take, emit);
                    }
                }
            }
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct ReviewList {
    root: Option<Arc<Branch>>,
    width: usize,
    pub(super) sequence: u64,
    pub(crate) worker_revision: u64,
    pub(super) retire: std::sync::Weak<std::sync::mpsc::Sender<super::Command>>,
}
impl ReviewList {
    pub(super) fn for_order(order: &RollOrder) -> Self {
        Self {
            root: None,
            sequence: 0,
            worker_revision: 0,
            retire: Default::default(),
            width: order.photos.len().max(LEAF).next_power_of_two(),
        }
    }
    pub(super) fn edit(&mut self, rank: usize, mask: u8, bits: u8) {
        if rank < self.width {
            Branch::update(&mut self.root, self.width, rank, mask, bits);
        }
    }
    pub(crate) fn len(&self, mode: ReviewFilter, digit: Option<u8>) -> usize {
        self.root.as_ref().map_or(0, |root| root.count(mode, digit))
    }
    /// One photo's marks (`MARKS`: the stars in the low three bits, 8 the flag, 16 the reject) and pending turns
    /// (`TURNS`) by its rank; 0 for a photo with neither. No row is bound: the Review panel reads a whole selection's
    /// stars through it (`roll_review.rs`).
    pub(crate) fn value(&self, mut rank: usize) -> u8 {
        if rank >= self.width {
            return 0;
        }
        let mut width = self.width;
        let mut node = self.root.as_deref();
        while let Some(branch) = node {
            match &branch.children {
                Children::Leaf(rows) => return rows[rank],
                Children::Split(children) => {
                    width /= 2;
                    node = children[rank / width].as_deref();
                    rank %= width;
                }
            }
        }
        0
    }
    #[cfg(test)]
    pub(super) fn allocated_bytes(&self) -> usize {
        fn count(slot: &Option<Arc<Branch>>) -> usize {
            slot.as_ref().map_or(0, |node| {
                1 + match &node.children {
                    Children::Split(children) => children.iter().map(count).sum(),
                    Children::Leaf(_) => 0,
                }
            })
        }
        std::mem::size_of::<Self>()
            + count(&self.root) * (std::mem::size_of::<Branch>() + 2 * std::mem::size_of::<usize>())
    }
}

/// An owned panel tile pins the listing that supplied its coordinates. Rebind by owner and
/// member name before using it with a later displayed publication.
struct RowOrigin {
    snapshot: Option<Arc<RollSnapshot>>,
    worker: Option<Arc<std::sync::mpsc::Sender<super::Command>>>,
}
impl RowOrigin {
    fn new(shown: &Arc<RollSnapshot>) -> Arc<Self> {
        Arc::new(Self {
            snapshot: Some(shown.clone()),
            worker: shown.review_list.retire.upgrade(),
        })
    }
}
impl std::ops::Deref for RowOrigin {
    type Target = RollSnapshot;
    fn deref(&self) -> &Self::Target {
        self.snapshot.as_deref().unwrap()
    }
}
impl Drop for RowOrigin {
    fn drop(&mut self) {
        // A panel can retain a tile after the order changes or the walk ends. Its last old
        // order then belongs on that walk's existing retirement worker, even after cancellation.
        if let (Some(shown), Some(worker)) = (self.snapshot.take(), self.worker.take()) {
            if Arc::strong_count(&shown) == 1 {
                let _ = worker.send(super::Command::Retire(shown));
            }
        }
    }
}
#[derive(Clone)]
pub(crate) struct ReviewRow {
    origin: Arc<RowOrigin>,
    pub(crate) rank: usize,
    pub(crate) marks: u8,
    pub(crate) turns: u8,
}
impl ReviewRow {
    fn new(origin: &Arc<RowOrigin>, rank: usize, bits: u8) -> Self {
        Self {
            origin: origin.clone(),
            rank,
            marks: bits & MARKS,
            turns: (bits & TURNS) >> 5,
        }
    }
    pub(crate) fn photo(&self) -> FilePhoto<'_> {
        self.origin.file_photos().nth(self.rank).unwrap()
    }
    pub(crate) fn source_snapshot(&self) -> &RollSnapshot {
        &self.origin
    }
    pub(crate) fn folder_name(&self) -> Cow<'_, str> {
        let key = self.origin.order.photos[self.rank];
        crate::identity::folder_own_name(&self.origin.folders[&key.folder].path)
    }
    #[cfg(test)]
    pub(crate) fn slice(&self) -> Option<usize> {
        (self.origin.cut == Cut::Folder)
            .then(|| {
                self.origin
                    .order
                    .folder_slices
                    .get(&self.photo().key().folder)
                    .copied()
            })
            .flatten()
    }
    pub(crate) fn rebind<'a>(&self, shown: &'a RollSnapshot) -> Option<FilePhoto<'a>> {
        self.photo().rebind(shown)
    }
    /// Repeated visible-picture polls need only the bound photo and its current pending turn.
    pub(crate) fn picture_target<'a>(&self, shown: &'a RollSnapshot) -> Option<(FilePhoto<'a>, u8)> {
        let photo = self.rebind(shown)?;
        let turns = shown.pending_turn(photo.key())?;
        Some((photo, turns))
    }
}

impl RollSnapshot {
    /// Pending manual quarter turns in this exact publication, shared by the roll and Review
    /// pictures. A photo outside the published order has no rank; unread review data yields zero.
    pub(crate) fn pending_turn(&self, key: super::PhotoKey) -> Option<u8> {
        let rank = *self.order.ranks.get(&key)?;
        Some((self.review_list.value(rank) & TURNS) >> 5)
    }

    /// Bind any shown photo, including an unmarked selection. Unread review data contributes zero.
    pub(crate) fn review_row(self: &Arc<Self>, rank: usize) -> Option<ReviewRow> {
        self.order.photos.get(rank)?;
        Some(ReviewRow::new(
            &RowOrigin::new(self),
            rank,
            self.review_list.value(rank),
        ))
    }
    /// Start and end are positions in this filtered tab. Only rows in the window are materialized.
    pub(crate) fn review_window(
        self: &Arc<Self>,
        mode: ReviewFilter,
        digit: Option<u8>,
        range: Range<usize>,
    ) -> Vec<ReviewRow> {
        let mut skip = range.start;
        let mut take = range
            .len()
            .min(self.review_list.len(mode, digit).saturating_sub(skip));
        let mut rows = Vec::with_capacity(take);
        if take == 0 {
            return rows;
        }
        let origin = RowOrigin::new(self);
        if let Some(root) = &self.review_list.root {
            root.visit(
                0..self.review_list.width,
                mode,
                digit,
                &mut skip,
                &mut take,
                &mut |rank, bits| rows.push(ReviewRow::new(&origin, rank, bits)),
            );
        }
        rows
    }
}

/// Both edit origins carry the listing used to read the row. A worker/install race is
/// resolved by owner and name, including when the folder was reread before this message arrived.
pub(super) struct LocalReview {
    pub(super) ix: u32,
    pub(super) record: Arc<super::FolderRecord>,
    pub(super) mask: u8,
    pub(super) rows: Vec<(u32, u8)>,
    pub(super) sequence: u64,
}

fn next_revision() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}
impl LocalReview {
    pub(super) fn row_in(&self, record: &super::FolderRecord, old: u32) -> Option<u32> {
        if self.record.folder != record.folder || old as usize >= self.record.len() {
            return None;
        }
        if record.listing_read == self.record.listing_read {
            Some(old)
        } else {
            record.named_row(self.record.name(old as usize))
        }
    }
    pub(super) fn patch(&self, snapshot: &mut Arc<RollSnapshot>) {
        let Some(node) = snapshot.folders.get(&self.ix) else {
            return;
        };
        if node.record.folder != self.record.folder
            || snapshot
                .review_counts
                .not_counted
                .binary_search(&self.ix)
                .is_ok()
        {
            return;
        }
        let record = node.record.clone();
        // Layout, uncounted-folder IDs, ranked content and previous index pages are all shared.
        let shown = Arc::make_mut(snapshot);
        for &(old, value) in &self.rows {
            let Some(row) = self.row_in(&record, old) else {
                continue;
            };
            if let Some(&rank) = shown.order.ranks.get(&super::PhotoKey {
                folder: self.ix,
                row,
            }) {
                shown.review_list.edit(rank, self.mask, value);
            }
        }
        shown.review_list.sequence = self.sequence;
        shown.review_counts.source_revision = next_revision();
        shown.review_counts.picks = shown.review_list.len(ReviewFilter::Picks, None);
        shown.review_counts.rejects = shown.review_list.len(ReviewFilter::Rejects, None);
    }
}
impl super::Core {
    pub(super) fn index_for(&mut self, order: &RollOrder) -> ReviewList {
        if !self.indexed_order.ptr_eq(&Arc::downgrade(&order.photos)) {
            let mut list = ReviewList::for_order(order);
            for (&folder, rows) in &self.counts {
                rows.visit(|row, bits| {
                    if let Some(&rank) = order.ranks.get(&super::PhotoKey { folder, row }) {
                        list.edit(rank, MARKS | TURNS, bits);
                    }
                });
            }
            list.retire = self.review_index.retire.clone();
            self.review_index = list;
            self.indexed_order = Arc::downgrade(&order.photos);
            self.review_dirty.clear();
        } else {
            for key in self.review_dirty.drain() {
                if let Some(&rank) = order.ranks.get(&key) {
                    let bits = self.counts[&key.folder].visible_bits(key.row);
                    self.review_index.edit(rank, MARKS | TURNS, bits);
                }
            }
        }
        self.review_revision = next_revision();
        self.review_index.sequence = self.local_sequence;
        self.review_index.worker_revision = self.revision;
        self.review_index.clone()
    }
}
impl super::RollModel {
    /// Patch both the displayed cut (possibly waiting for a switch) and the model's last
    /// delivered cut before returning to the event loop. The acknowledged worker publication
    /// then replaces them in the usual way without a newer walk having to finish first.
    pub(crate) fn local_review(
        &mut self,
        shown: &mut Option<Arc<RollSnapshot>>,
        ix: u32,
        listing: u64,
        mask: u8,
        rows: Vec<(u32, u8)>,
    ) {
        if rows.is_empty() {
            return;
        }
        let source = self
            .review_arrivals
            .get(&ix)
            .or_else(|| self.current.as_ref()?.folders.get(&ix).map(|n| &n.record));
        let Some(record) = source.filter(|r| r.listing_read == listing) else {
            return;
        };
        self.local_sequence += 1;
        let edit = LocalReview {
            ix,
            record: record.clone(),
            mask,
            rows,
            sequence: self.local_sequence,
        };
        let same = self
            .current
            .as_ref()
            .zip(shown.as_ref())
            .is_some_and(|(a, b)| Arc::ptr_eq(a, b));
        if let Some(current) = &mut self.current {
            edit.patch(current);
        }
        if same {
            shown.clone_from(&self.current);
        } else if let Some(shown) = shown {
            edit.patch(shown);
        }
        self.send(super::Command::LocalReview(edit));
    }
}

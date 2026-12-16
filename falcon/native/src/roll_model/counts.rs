//! Review counts for the visible cut and helper filter. Pages replace only the changed folder's
//! sparse rows. Marks and pending turns feed both totals and the rank index.
use super::{Core, FolderRecord, FolderState, Progress};
use std::{collections::HashMap, sync::Arc};
use super::review_index::{MARKS, TURNS};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CountState {
    #[default]
    Counting,
    Exact,
    Partial,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReviewCounts {
    /// Count publication revision, including totals-only changes that leave the picture intact.
    pub(crate) source_revision: u64,
    pub(crate) picks: usize,
    pub(crate) rejects: usize,
    pub(crate) state: CountState,
    /// Keys into this publication's folders. Counts exclude these folders entirely.
    pub(crate) not_counted: Arc<[u32]>,
}

#[derive(Debug)]
pub(crate) struct ReviewPage {
    pub(crate) folder: u32,
    pub(crate) listing: u64,
    pub(crate) revision: u64,
    /// Low five bits hold stars, flag and reject; bits 5–6 hold pending quarter turns.
    /// None means that local review data could not be read, Some(empty) means known zero.
    pub(crate) rows: Option<Vec<(u32, u8)>>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Totals {
    picks: usize,
    rejects: usize,
}

impl Totals {
    fn replace(&mut self, before: u8, after: u8) {
        self.picks = self.picks - usize::from(before & 8 != 0) + usize::from(after & 8 != 0);
        self.rejects = self.rejects - usize::from(before & 16 != 0) + usize::from(after & 16 != 0);
    }
}

#[derive(Default)]
pub(super) struct FolderCount {
    known: Option<bool>,
    rows: HashMap<u32, u8>,
    // Marks and turns are acknowledged independently. A later page may confirm just one.
    edits: HashMap<u32, Pending>,
    all: Totals,
    visible: Totals,
}

#[derive(Default)]
struct Pending {
    marks: Option<(u64, u8)>,
    turns: Option<(u64, u8)>,
}
impl Pending {
    fn merge(&mut self, revision: u64, disk: u8) -> u8 {
        let mut merged = disk;
        for (field, mask) in [(&mut self.marks, MARKS), (&mut self.turns, TURNS)] {
            if let Some((at, value)) = *field {
                if at <= revision && disk & mask == value { *field = None; }
                else { merged = merged & !mask | value; }
            }
        }
        merged
    }
}
impl FolderCount {
    pub(super) fn bits(&self, row: u32) -> u8 { self.rows.get(&row).copied().unwrap_or(0) }

    #[cfg(test)]
    pub(super) fn allocated_row_bytes(&self) -> usize {
        self.rows.capacity() * (std::mem::size_of::<(u32, u8)>() + 1)
    }
    fn set(&mut self, record: &FolderRecord, row: u32, bits: u8) {
        let before = if bits == 0 { self.rows.remove(&row) } else { self.rows.insert(row, bits) }.unwrap_or(0);
        self.all.replace(before, bits);
        if !record.hidden_system(row as usize) { self.visible.replace(before, bits); }
    }
    pub(super) fn edit(&mut self, record: &FolderRecord, revision: u64, row: u32, mask: u8, value: u8) {
        if row as usize >= record.len() { return; }
        let pending = self.edits.entry(row).or_default();
        let field = if mask == TURNS { &mut pending.turns } else { &mut pending.marks };
        *field = Some((revision, value & mask));
        self.set(record, row, self.bits(row) & !mask | value & mask);
    }
    pub(super) fn page(&mut self, record: &FolderRecord, page: &ReviewPage) {
        self.known = Some(page.rows.is_some());
        let Some(values) = &page.rows else { return };
        self.rows.clear();
        self.all = Totals::default();
        self.visible = Totals::default();
        for &(row, bits) in values {
            if (row as usize) < record.len() && bits != 0 { self.set(record, row, bits); }
        }
        let edits = std::mem::take(&mut self.edits);
        for (row, mut fields) in edits {
            let bits = fields.merge(page.revision, self.bits(row));
            if fields.marks.is_some() || fields.turns.is_some() {
                self.set(record, row, bits);
                self.edits.insert(row, fields);
            }
        }
    }
    pub(super) fn relist(&mut self, old: &FolderRecord, new: &FolderRecord) {
        let edits = std::mem::take(&mut self.edits);
        *self = Self::default();
        if old.folder != new.folder { return; }
        for (old_row, fields) in edits {
            if let Some(row) = new.named_row(old.name(old_row as usize)) {
                if let Some((at, bits)) = fields.marks { self.edit(new, at, row, MARKS, bits); }
                if let Some((at, bits)) = fields.turns { self.edit(new, at, row, TURNS, bits); }
            }
        }
    }
    pub(super) fn visit(&self, mut emit: impl FnMut(u32, u8)) {
        if self.known != Some(false) {
            for (&row, &bits) in &self.rows { emit(row, bits); }
        }
    }
    pub(super) fn visible_bits(&self, row: u32) -> u8 {
        if self.known == Some(false) { 0 } else { self.bits(row) }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Contribution {
    None,
    Unknown,
    Counted { totals: Totals, pending: bool },
}

#[derive(Default)]
pub(super) struct Aggregate {
    totals: Totals,
    unknown: std::collections::BTreeSet<u32>,
    pending: usize,
}

impl Core {
    pub(super) fn recount_reviews(&mut self) {
        self.count_total = Aggregate::default();
        for ix in self.nodes.keys().copied().collect::<Vec<_>>() {
            self.replace_contribution(ix, Contribution::None);
        }
    }

    pub(super) fn contribution(&self, ix: u32) -> Contribution {
        let Some(n) = self.nodes.get(&ix).filter(|n| self.included(n)) else {
            return Contribution::None;
        };
        match n.record.state {
            FolderState::Passed(_) => Contribution::None,
            FolderState::Complete => {
                let count = self.counts.get(&ix);
                let known = count.and_then(|c| c.known);
                if known == Some(false) { return Contribution::Unknown; }
                Contribution::Counted {
                    totals: count.map_or(Totals::default(), |c| if self.hide_helpers { c.visible } else { c.all }),
                    pending: known.is_none(),
                }
            }
            _ => Contribution::Unknown,
        }
    }
    pub(super) fn replace_contribution(&mut self, ix: u32, before: Contribution) {
        let after = self.contribution(ix);
        let a = &mut self.count_total;
        match before {
            Contribution::Counted { totals: n, pending } => {
                a.totals.picks -= n.picks;
                a.totals.rejects -= n.rejects;
                a.pending -= usize::from(pending);
            }
            Contribution::Unknown => {
                a.unknown.remove(&ix);
            }
            Contribution::None => {}
        }
        match after {
            Contribution::Counted { totals: n, pending } => {
                a.totals.picks += n.picks;
                a.totals.rejects += n.rejects;
                a.pending += usize::from(pending);
            }
            Contribution::Unknown => {
                a.unknown.insert(ix);
            }
            Contribution::None => {}
        }
    }
    pub(super) fn review_counts(&self) -> ReviewCounts {
        let a = &self.count_total;
        let state = if self.progress == Progress::Walking || a.pending != 0 {
            CountState::Counting
        } else if self.progress == Progress::Finished && a.unknown.is_empty() {
            CountState::Exact
        } else {
            CountState::Partial
        };
        ReviewCounts {
            picks: a.totals.picks,
            rejects: a.totals.rejects,
            state,
            source_revision: self.review_revision,
            not_counted: a.unknown.iter().copied().collect(),
        }
    }
}

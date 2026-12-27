//! Reconcile ordinary review data on return or an explicit retry after a failed read.
use crate::folder_table::FolderRow;
use crate::review_peek::{self, CountStamp, ReviewPeek, ReviewSnapshot};
use crate::review_store::ReviewStore;
use crate::{support, RotState, Shot};
use std::{path::Path, sync::Arc};

#[derive(Clone, Default)]
struct Base {
    snapshot: Arc<ReviewSnapshot>,
    stamp: Option<CountStamp>,
    // On a fresh visit that adopted a failed/queued save there is no disk baseline.
    // The adopted bytes stay authoritative until the writer acknowledges them.
    from_ledger: bool,
}

#[derive(Default)]
pub(crate) struct PhotoReview {
    disk: Base,
    // Match the worker's last successful ticket even if several saves were queued together.
    submitted: Vec<(u64, Arc<ReviewSnapshot>)>,
}

impl PhotoReview {
    pub(crate) fn opened(
        &mut self,
        snapshot: ReviewSnapshot,
        stamp: Option<CountStamp>,
        from_ledger: bool,
    ) {
        self.opened_with(Arc::new(snapshot), stamp, from_ledger);
    }

    /// [`PhotoReview::opened`] with the snapshot shared: a landing keeps the same object as the row's baseline.
    pub(crate) fn opened_with(
        &mut self,
        snapshot: Arc<ReviewSnapshot>,
        stamp: Option<CountStamp>,
        from_ledger: bool,
    ) {
        self.disk = Base {
            snapshot,
            stamp: if from_ledger { None } else { stamp },
            from_ledger,
        };
        self.submitted.clear();
    }

    pub(crate) fn submitted(&mut self, ticket: u64, snapshot: Arc<ReviewSnapshot>) {
        self.submitted.push((ticket, snapshot));
    }

    pub(crate) fn acknowledge_writes(&mut self, dir: &Path) {
        if self.submitted.is_empty() {
            return;
        }
        let Some(writes) = support::review_writes(dir) else {
            self.submitted.clear();
            return;
        };
        if let Some((written, stamp)) = writes.written {
            if let Some(i) = self
                .submitted
                .iter()
                .position(|(ticket, _)| *ticket == written)
            {
                let (_, snapshot) = self.submitted.remove(i);
                self.disk = Base {
                    snapshot,
                    stamp,
                    from_ledger: false,
                };
            }
            self.submitted.retain(|(ticket, _)| *ticket > written);
        }
        if !writes.pending {
            self.submitted.clear();
        }
    }

    fn base(&mut self, dir: &Path) -> Base {
        self.acknowledge_writes(dir);
        self.disk.clone()
    }
}

/// The worker can list photos with the visit's last review data if its new read is deferred.
pub(crate) struct ReturnCheck {
    base: Base,
    had_file: bool,
    load: support::ReviewLoad,
}

impl ReturnCheck {
    pub(crate) fn for_row(row: &FolderRow, dir: &Path) -> Self {
        Self {
            base: row.photo_review.borrow_mut().base(dir),
            had_file: row.had_file.get(),
            load: row.review_load.get(),
        }
    }

    pub(crate) fn read(self, dir: &Path) -> support::ListingReview {
        self.read_checked(dir, false)
    }

    /// Only a deliberate reopen can accept that the person moved the unreadable
    /// file aside. Still require a safe folder and check both names twice.
    pub(crate) fn retry_open(self, dir: &Path) -> support::ListingReview {
        self.read_checked(dir, true)
    }

    fn read_checked(self, dir: &Path, reopen: bool) -> support::ListingReview {
        self.base.read(dir, reopen).unwrap_or_else(|_| support::ListingReview {
            snapshot: self.base.snapshot.as_ref().clone(),
            origin: Origin::Other,
            had_file: self.had_file,
            load: self.load,
            from_ledger: self.base.from_ledger,
        })
    }
}

#[derive(Default)]
pub(crate) enum Origin {
    #[default]
    Other,
    Open(Option<CountStamp>),
    Returned(Change),
}

impl Origin {
    pub(crate) fn stamp(&self) -> Option<CountStamp> {
        match self {
            Self::Open(stamp) => *stamp,
            _ => None,
        }
    }
}

pub(crate) struct Change {
    before: Base,
    disk: ReviewSnapshot,
    stamp: CountStamp,
}

impl Base {
    /// The listing worker checks the actual target on both sides of a bounded, local-only
    /// read. Neither legacy conversion nor corrupt-file preservation belongs to a return.
    fn read(&self, dir: &Path, reopen: bool) -> Result<support::ListingReview, review_peek::PeekWhy> {
        let stamp = review_peek::return_stamp(dir)?;
        let had_file = stamp != CountStamp::Absent;
        let from_ledger = support::review_final_status(dir)
            == Some(support::ReviewSaveStatus::Pending)
            || (self.from_ledger && support::unsaved_review_bytes(dir).is_some());
        let (snapshot, origin) = if from_ledger || self.stamp == Some(stamp) {
            (self.snapshot.as_ref().clone(), Origin::Other)
        } else {
            let snapshot = match stamp {
                // A replacement can briefly remove both names. Only a fresh open accepts
                // that as deletion of a file this visit had previously read.
                CountStamp::Absent if !self.from_ledger && !reopen => return Err(review_peek::PeekWhy::ReadError),
                CountStamp::Absent => ReviewSnapshot::default(),
                CountStamp::File(..) => {
                    let peek = review_peek::writable_disk_peek(dir)?;
                    if peek.count_stamp() != Some(stamp) {
                        return Err(review_peek::PeekWhy::ReadError);
                    }
                    let ReviewPeek::Known { snapshot, .. } = peek else {
                        return Err(review_peek::PeekWhy::ReadError);
                    };
                    snapshot
                }
            };
            if review_peek::return_stamp(dir)? != stamp {
                return Err(review_peek::PeekWhy::ReadError);
            }
            let change = Change {
                before: self.clone(),
                disk: snapshot.clone(),
                stamp,
            };
            (snapshot, Origin::Returned(change))
        };
        let load = if had_file || from_ledger {
            support::ReviewLoad::Loaded
        } else {
            support::ReviewLoad::Absent
        };
        Ok(support::ListingReview {
            snapshot,
            origin,
            had_file,
            load,
            from_ledger,
        })
    }
}

impl Change {
    /// Run on the interface thread just before the other frame consumers. Local values are
    /// taken here so edits and Undo during the listing participate in the same merge.
    pub(crate) fn land(
        self,
        row: &FolderRow,
        shots: &[Shot],
        store: &ReviewStore,
        rot: &RotState,
    ) -> bool {
        self.merge(row, shots, store, |turns| rot.load_rotations(&turns, shots))
    }

    /// A changed listing still has to flush the old list and carry its values by name.
    /// Save the merged turns with those names, but keep the old positions' display turns
    /// until the landing has compared them with the new ones for reusing prepared pictures.
    pub(crate) fn before_swap(self, row: &FolderRow, shots: &[Shot], store: &ReviewStore) {
        self.merge(row, shots, store, |turns| row.rotations.install(turns.into_iter().collect()));
    }

    fn merge(
        self,
        row: &FolderRow,
        shots: &[Shot],
        store: &ReviewStore,
        install_turns: impl FnOnce(std::collections::BTreeMap<String, u8>),
    ) -> bool {
        let mut tracked = row.photo_review.borrow_mut();
        let current = tracked.base(Path::new(&row.spelling));
        if !Arc::ptr_eq(&self.before.snapshot, &current.snapshot)
            || support::review_final_status(Path::new(&row.spelling))
                == Some(support::ReviewSaveStatus::Pending)
        {
            return false;
        }
        let mut disk = self.disk;
        // Use the same representation as opening and saving the folder (including hand-edited files).
        let (disk_ratings, disk_marks) = support::apply_selection(&disk.photos, shots);
        let mut photos = support::selection_map(shots, &disk_ratings, &disk_marks);
        photos.append(&mut support::selection_leftover(disk.photos, shots));
        disk.photos = photos;
        disk.rotations.retain(|_, turn| {
            *turn &= 3;
            *turn != 0
        });
        let present = self.stamp != CountStamp::Absent;
        let load = if present {
            support::ReviewLoad::Loaded
        } else {
            support::ReviewLoad::Absent
        };
        if disk == *current.snapshot && row.review_load.get() == load {
            // A queued save adopted during an open can finish before its row is installed.
            // Confirm its bytes without publishing the window's own values as new edits.
            if current.from_ledger {
                *row.baseline.borrow_mut() =
                    support::selection_dirty_json_on_ui(&disk.photos, &disk.rotations, &disk.attrs).into();
                tracked.disk.from_ledger = false;
            }
            row.had_file.set(present);
            tracked.disk.stamp = Some(self.stamp);
            return false;
        }
        let index = store.index();
        let (photos, rotations) = support::RowView {
            row,
            shots,
            folders: index.folders(),
            ratings: &store.ratings(),
            marks: &store.marks(),
            xmp_sync: false,
        }
        .entries();
        let local = ReviewSnapshot {
            photos,
            rotations,
            attrs: row.attrs.borrow().clone(),
        };
        let merged = crate::review_session::merge_returned_review(local, &current.snapshot, &disk);
        let (ratings, marks) = support::apply_selection(&merged.photos, shots);
        // Outside stars do not enqueue sidecars. Keep any outstanding local star's journal entry.
        {
            let previous = store.ratings();
            let mut journal = row.xmp_journal.borrow_mut();
            for (i, shot) in shots.iter().enumerate() {
                if previous[i] != ratings[i] {
                    journal.insert(shot.name.clone(), ratings[i] as u8);
                }
            }
        }
        *row.baseline.borrow_mut() =
            support::selection_dirty_json_on_ui(&disk.photos, &disk.rotations, &disk.attrs).into();
        *row.leftovers.borrow_mut() = support::selection_leftover(merged.photos, shots);
        *row.attrs.borrow_mut() = merged.attrs;
        install_turns(merged.rotations);
        row.had_file.set(present);
        row.review_load.set(load);
        support::note_review_load(Path::new(&row.spelling), load);
        store.install(index, ratings, marks);
        tracked.disk = Base {
            snapshot: Arc::new(disk),
            stamp: Some(self.stamp),
            from_ledger: false,
        };
        true
    }
}

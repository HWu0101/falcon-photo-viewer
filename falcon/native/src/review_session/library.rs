use super::*;
use crate::review_peek::{writable_peek, PeekWhy};
use crate::support::ReviewUnreadable;

fn read(dir: &Path) -> Result<FileRead, PeekWhy> {
    let peek = writable_peek(dir).inspect_err(|why| {
        let reason = match why {
            PeekWhy::TooLarge => ReviewUnreadable::TooLarge,
            PeekWhy::Damaged => ReviewUnreadable::Damaged,
            _ => ReviewUnreadable::ReadError,
        };
        support::note_review_load(dir, ReviewLoad::Unresolved(reason));
    })?;
    let result = match peek {
        ReviewPeek::Absent => FileRead {
            snapshot: ReviewSnapshot {
                photos: BTreeMap::new(),
                rotations: BTreeMap::new(),
                attrs: FolderAttrs::default(),
            },
            stamp: None,
            load: ReviewLoad::Absent,
            had_file: false,
            from_ledger: false,
        },
        ReviewPeek::Known {
            snapshot,
            source,
            stamp,
        } => FileRead {
            snapshot,
            stamp,
            load: ReviewLoad::Loaded,
            had_file: true,
            from_ledger: source == ReviewSource::Ledger,
        },
        ReviewPeek::Unknown(_) => unreachable!("writable_peek returns the refusal as an error"),
    };
    support::note_review_load(dir, result.load);
    Ok(result)
}

impl FolderSession {
    pub(crate) fn read_library_snapshot(dir: &Path) -> Result<ReviewSnapshot, PeekWhy> {
        Ok(read(dir)?.snapshot)
    }

    /// A first mark reads through the non-mutating door, even in a never-opened folder.
    pub(crate) fn begin_library(
        table: &Rc<FolderTable>,
        dir: &Path,
        list: &[Shot],
        store: &ReviewStore,
    ) -> Result<Self, PeekWhy> {
        let spelling = dir.to_str().ok_or(PeekWhy::NotSafeDir)?;
        let first = read(dir)?;
        let session =
            Self::begin(table, spelling, ReviewPeek::Absent).ok_or(PeekWhy::NotSafeDir)?;
        let stamp = first.stamp;
        let base = session.take(list, store, first, &Patches::default(), false);
        *session.held.borrow_mut() = Held::Writable(Writable {
            base,
            stamp,
            sent: None,
        });
        session.row.rotations.manage(session.folder());
        Ok(session)
    }

    pub(crate) fn pending_turns(&self) -> Option<Arc<crate::roll_model::managed_turns::TurnChanges>> { self.row.rotations.changes() }

    pub(crate) fn turn(&self, name: &str) -> u8 {
        self.row.rotations.borrow().get(name).copied().unwrap_or(0) & 3
    }

    pub(crate) fn set_turn(&self, name: &str, turns: u8) {
        self.row.rotations.set(name, turns);
    }

    pub(crate) fn library_snapshot(&self, list: &[Shot], store: &ReviewStore) -> ReviewSnapshot {
        let Entries {
            photos,
            turns: rotations,
        } = self.entries(list, store);
        ReviewSnapshot {
            photos,
            rotations,
            attrs: self.row.attrs.borrow().clone(),
        }
    }

    /// The roll can publish a new listing of this folder, including added or reordered photos.
    /// Reinstall the complete live state onto the replacement positions; preserve the baseline.
    pub(crate) fn relist_library(
        &self,
        old: &[Shot],
        new: &[Shot],
        ids: Arc<identity::ShotIndex>,
        store: &ReviewStore,
    ) {
        let photos = self.entries(old, store).photos;
        let (ratings, marks) = support::apply_selection(&photos, new);
        *self.row.leftovers.borrow_mut() = support::selection_leftover(photos, new);
        store.install(ids, ratings, marks);
    }

    /// Recheck the disk target and any writer ticket even when the file still has its old stamp.
    /// A refused read leaves the store, baseline and all unsaved edits intact.
    pub(crate) fn refresh_library(
        &self,
        list: &[Shot],
        store: &ReviewStore,
    ) -> Result<(), PeekWhy> {
        let mut held = self.held.borrow_mut();
        let Held::Writable(writable) = &mut *held else {
            unreachable!("Library acquisition loads its row")
        };
        let read = read(self.dir())?;
        if read.snapshot.photos == writable.base.photos
            && read.snapshot.rotations == writable.base.turns
            && read.snapshot.attrs == *self.row.attrs.borrow()
        {
            writable.stamp = read.stamp;
            self.row.had_file.set(read.had_file);
            return Ok(());
        }
        let patches = review_patches(&self.entries(list, store), &writable.base.photos, &writable.base.turns, &read.snapshot);
        writable.stamp = read.stamp;
        writable.base = self.take(list, store, read, &patches, false);
        Ok(())
    }

    /// Library sidecars travel with the submitted folder snapshot on the writer. Remember what was submitted so that a
    /// delayed write or its failure never becomes a second writer's baseline.
    pub(crate) fn save_library(
        &self,
        list: &[Shot],
        store: &ReviewStore,
        reason: SaveReason<'_>,
        owes_rating_batch: bool,
        enqueue: impl Fn(&Path, Vec<u8>) -> std::io::Result<()>,
    ) -> Result<RowSaved, PeekWhy> {
        self.refresh_library(list, store)?;
        // A rescue can already have saved these exact review bytes. The next normal
        // submission still owes its rating intentions and their matching snapshot.
        if owes_rating_batch { self.row.baseline.borrow_mut().clear(); }
        let mut sent = None;
        let result = self.with_view(list, store, false, |view| {
            support::save_row_with_entries(reason, view, enqueue, |photos, turns| {
                sent = Some(Entries { photos, turns });
            })
        });
        if matches!(result, RowSaved::Written | RowSaved::Unchanged) {
            self.row.rotations.submitted();
            self.row.touched.set(false);
            if let Some(sent) = sent {
                let mut held = self.held.borrow_mut();
                let Held::Writable(w) = &mut *held else {
                    unreachable!("Library acquisition loads its row")
                };
                // Later edits are relative to this submitted snapshot. Otherwise a clear back
                // to an initial zero can disappear when another writer changes a different row.
                w.base = sent;
                w.stamp = None;
            }
        }
        Ok(result)
    }
}

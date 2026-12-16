use super::{Node, PhotoKey, RollModel, RollSnapshot, SnapshotContent};
use crate::identity::FolderIx;
use std::sync::{Arc, Mutex, Weak};

/// The worker publishes under the same lock that a file submission consults. Taking the
/// pending frame for display keeps its content identity current. Ending the walk retires it.
#[derive(Default)]
pub(super) struct Publications {
    pub(super) pending: Option<Arc<RollSnapshot>>,
    current: Weak<SnapshotContent>,
    closed: bool,
}

impl Publications {
    pub(super) fn publish(&mut self, snapshot: Arc<RollSnapshot>) {
        if !self.closed {
            self.current = Arc::downgrade(&snapshot.content);
            self.pending = Some(snapshot);
        }
    }

    pub(super) fn close(&mut self) {
        self.closed = true;
        self.current = Weak::new();
    }
}

/// A photo borrowed from the listing that supplied it. File and mark entries accept
/// this origin; neither can attach saved folder/row numbers to another listing.
#[derive(Clone, Copy)]
pub(crate) struct FilePhoto<'a> {
    content: &'a Arc<SnapshotContent>,
    key: PhotoKey,
}

impl FilePhoto<'_> {
    pub(crate) fn key(&self) -> PhotoKey {
        self.key
    }

    pub(crate) fn node(&self) -> &Node {
        &self.content.folders[&self.key.folder]
    }

    /// Resolve this displayed photo in a later roll publication. Folder numbers are
    /// hints local to one walk. An absent or reused hint cannot identify another owner.
    pub(crate) fn rebind<'a>(self, shown: &'a RollSnapshot) -> Option<FilePhoto<'a>> {
        if Arc::ptr_eq(self.content, &shown.content) {
            return Some(FilePhoto { content: &shown.content, key: self.key });
        }
        let origin = self.node();
        let node = shown.folders.get(&self.key.folder)?;
        if node.record.folder != origin.record.folder {
            return None;
        }
        let row = if node.record.listing_read == origin.record.listing_read {
            self.key.row
        } else {
            node.record.named_row(origin.record.name(self.key.row as usize))?
        };
        let key = PhotoKey { folder: self.key.folder, row };
        shown.order.ranks.contains_key(&key).then_some(FilePhoto { content: &shown.content, key })
    }

    pub(crate) fn for_mark(self) -> MarkSelection {
        MarkSelection { source: self.content.clone(), keys: vec![self.key] }
    }
}

/// Only the folder records and membership of the listing that supplied the mark.
pub(crate) trait MarkOrigin {
    fn folders(&self) -> &std::collections::BTreeMap<u32, Node>;
    fn accepts(&self, key: PhotoKey, displayed_only: bool) -> bool;
    /// The Library whose reveal brought this folder into the photo list.
    fn revealed_from(&self, _folder: u32) -> Option<FolderIx> { None }
}

impl MarkOrigin for SnapshotContent {
    fn folders(&self) -> &std::collections::BTreeMap<u32, Node> { &self.folders }
    fn accepts(&self, key: PhotoKey, displayed_only: bool) -> bool {
        !displayed_only || self.order.ranks.contains_key(&key)
    }
}

pub(crate) struct MarkPhoto<'a> {
    node: &'a Node,
    key: PhotoKey,
}

impl MarkPhoto<'_> {
    pub(crate) fn node(&self) -> &Node { self.node }
    pub(crate) fn key(&self) -> PhotoKey { self.key }
}

/// Marking pins the rows' origin. It does not consult the file worker's publication
/// slot: a key pressed on a frame still on screen belongs to that frame.
#[derive(Clone)]
pub(crate) struct MarkSelection {
    source: Arc<dyn MarkOrigin>,
    keys: Vec<PhotoKey>,
}

impl MarkSelection {
    pub(crate) fn from_origin(source: Arc<dyn MarkOrigin>, capacity: usize) -> Self {
        Self { source, keys: Vec::with_capacity(capacity) }
    }

    pub(crate) fn source(&self) -> &Arc<dyn MarkOrigin> {
        &self.source
    }

    pub(crate) fn keys(&self) -> &[PhotoKey] {
        &self.keys
    }

    pub(crate) fn photos(&self) -> impl ExactSizeIterator<Item = MarkPhoto<'_>> {
        self.keys.iter().map(|&key| MarkPhoto { node: &self.source.folders()[&key.folder], key })
    }

    /// Keep only the photos `keep` answers yes for, in their order, in the same listing (a turn's selection leaves out
    /// the photos the animated-GIF check refuses).
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(MarkPhoto<'_>) -> bool) {
        let source = self.source.clone();
        self.keys.retain(|&key| keep(MarkPhoto { node: &source.folders()[&key.folder], key }));
    }

    /// Look up an identity in this selection's own listing. A model lookup can supply
    /// the folder number as a hint; it cannot substitute a different owner.
    pub(crate) fn push_named(&mut self, ix: u32, owner: FolderIx, name: &str, displayed_only: bool) -> Option<PhotoKey> {
        let node = self.source.folders().get(&ix).filter(|n| n.record.folder == owner)?;
        let key = PhotoKey { folder: ix, row: node.record.named_row(name)? };
        if !self.source.accepts(key, displayed_only) {
            return None;
        }
        self.keys.push(key);
        Some(key)
    }
}

impl RollSnapshot {
    pub(crate) fn marks_by_name(&self, capacity: usize) -> MarkSelection {
        MarkSelection { source: self.content.clone(), keys: Vec::with_capacity(capacity) }
    }

    /// Choice resolves its record-bound bits in this exact listing, in display order.
    /// Take ownership of that existing vector without walking the selection again.
    pub(crate) fn chosen_marks(&self, choice: &crate::roll_view::choice::Choice) -> MarkSelection {
        MarkSelection { source: self.content.clone(), keys: choice.keys(self) }
    }

    /// Iterate the displayed photo order, or use `nth` for a tile's photo rank.
    pub(crate) fn file_photos(
        &self,
    ) -> impl ExactSizeIterator<Item = FilePhoto<'_>> + DoubleEndedIterator {
        self.order.photos.iter().map(|&key| FilePhoto {
            content: &self.content,
            key,
        })
    }
}

#[derive(Clone)]
pub(crate) struct SelectionPublication {
    live: Weak<Mutex<Publications>>,
    source: Weak<SnapshotContent>,
    pub(crate) selected: usize,
}

impl SelectionPublication {
    pub(crate) fn is_current(&self) -> bool {
        self.live.upgrade().is_some_and(|live| {
            let live = live.lock().unwrap_or_else(|e| e.into_inner());
            !live.closed && live.current.ptr_eq(&self.source)
        })
    }

    pub(crate) fn matches(&self, shown: &RollSnapshot) -> bool {
        self.source.ptr_eq(&Arc::downgrade(&shown.content))
    }
}

/// One origin for all rows. The snapshot pins the exact folder record for each row until
/// the worker finishes. The smaller publication check can outlive it in a Delete dialog.
pub(crate) struct FileSelection {
    snapshot: Arc<RollSnapshot>,
    keys: Vec<PhotoKey>,
    publication: SelectionPublication,
}

/// The folders included by one displayed publication, including folders with no tiles.
pub(crate) struct FileScope {
    snapshot: Arc<RollSnapshot>,
    publication: SelectionPublication,
}

impl FileScope {
    pub(crate) fn into_parts(self) -> (Arc<RollSnapshot>, SelectionPublication) {
        (self.snapshot, self.publication)
    }
    fn capture(live: &Arc<Mutex<Publications>>, shown: &Arc<RollSnapshot>) -> Self {
        Self {
            snapshot: shown.clone(),
            publication: SelectionPublication {
                live: Arc::downgrade(live),
                source: Arc::downgrade(&shown.content),
                selected: shown.included_folders.len(),
            },
        }
    }
}

impl FileSelection {
    pub(crate) fn snapshot(&self) -> &RollSnapshot {
        &self.snapshot
    }
    pub(crate) fn keys(&self) -> &[PhotoKey] {
        &self.keys
    }
    pub(crate) fn publication(&self) -> &SelectionPublication {
        &self.publication
    }

    fn capture<'a>(
        live: &Arc<Mutex<Publications>>,
        shown: &Arc<RollSnapshot>,
        photos: impl IntoIterator<Item = FilePhoto<'a>>,
    ) -> Self {
        let mut same_publication = true;
        let keys: Vec<_> = photos
            .into_iter()
            .map(|photo| {
                same_publication &= Arc::ptr_eq(photo.content, &shown.content);
                photo.key
            })
            .collect();
        let publication = SelectionPublication {
            live: if same_publication {
                Arc::downgrade(live)
            } else {
                Weak::new()
            },
            source: Arc::downgrade(&shown.content),
            selected: keys.len(),
        };
        Self {
            snapshot: shown.clone(),
            keys,
            publication,
        }
    }
}

#[cfg(test)]
impl RollSnapshot {
    /// A generated marking fixture in folder/row order; no walker or interface required.
    pub(crate) fn mark_fixture(folders: std::collections::BTreeMap<u32, Node>) -> Self {
        let mut snapshot = super::Core::new(960.0, super::CellSize::MEDIUM).build();
        let keys: Vec<_> = folders.iter().flat_map(|(&folder, node)| {
            (0..node.record.len() as u32).map(move |row| PhotoKey { folder, row })
        }).collect();
        snapshot.order.owners = Arc::new(keys.iter().map(|k| folders[&k.folder].record.folder).collect());
        snapshot.order.ranks = Arc::new(keys.iter().enumerate().map(|(i, &k)| (k, i)).collect());
        snapshot.order.photos = Arc::new(keys);
        snapshot.included_folders = folders.keys().copied().collect();
        snapshot.folders = folders;
        snapshot
    }

    pub(crate) fn fixture_photo(&self, key: PhotoKey) -> FilePhoto<'_> {
        self.file_photos().nth(self.order.ranks[&key]).unwrap()
    }

    pub(crate) fn fixture_marks(&self, keys: &[PhotoKey]) -> MarkSelection {
        let mut selection = self.marks_by_name(keys.len());
        for &key in keys {
            let photo = self.fixture_photo(key);
            let record = &photo.node().record;
            selection.push_named(key.folder, record.folder, record.name(key.row as usize), true).unwrap();
        }
        selection
    }
}

/// Drives the production publication slot for file-worker fixtures with synthetic listings.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct FixturePublications(Arc<Mutex<Publications>>);

#[cfg(test)]
impl FixturePublications {
    pub(crate) fn scope(&self, shown: &Arc<RollSnapshot>) -> FileScope {
        self.publish(shown);
        FileScope::capture(&self.0, shown)
    }
    pub(crate) fn publish(&self, snapshot: &Arc<RollSnapshot>) {
        self.0.lock().unwrap().publish(snapshot.clone());
    }

    pub(crate) fn select<'a>(
        &self,
        shown: &Arc<RollSnapshot>,
        photos: impl IntoIterator<Item = FilePhoto<'a>>,
    ) -> FileSelection {
        self.publish(shown);
        FileSelection::capture(&self.0, shown, photos)
    }
}

impl RollModel {
    /// The Library's Apply and Discard count over this (`library_rotations.rs`, through `RollView::file_scope`).
    pub(crate) fn file_scope(&self, shown: &Arc<RollSnapshot>) -> FileScope {
        FileScope::capture(&self.latest, shown)
    }
    /// Capture at selection time using tiles from the displayed publication (the Library's export,
    /// `RollView::file_selection_of`). A mixed selection or a subsequent publication refuses the entire
    /// file-action submission.
    pub(crate) fn file_selection<'a>(
        &self,
        shown: &Arc<RollSnapshot>,
        photos: impl IntoIterator<Item = FilePhoto<'a>>,
    ) -> FileSelection {
        FileSelection::capture(&self.latest, shown, photos)
    }
}

//! The window's transient selection. A review name identifies a photo inside its own folder.
//! The photo list and Library project these identities onto the places they can act on.

use crate::identity::FolderIx;
use std::{cell::{Cell, RefCell}, collections::{HashMap, HashSet}};

pub(crate) type Photo = (FolderIx, Box<str>);

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Photos(HashMap<FolderIx, HashSet<Box<str>>>);

impl Photos {
    pub(crate) fn len(&self) -> usize { self.0.values().map(HashSet::len).sum() }
    pub(crate) fn is_empty(&self) -> bool { self.0.is_empty() }

    pub(crate) fn folders(&self) -> impl Iterator<Item = (FolderIx, &HashSet<Box<str>>)> {
        self.0.iter().map(|(&folder, names)| (folder, names))
    }

    pub(crate) fn in_folder(&self, folder: FolderIx) -> Option<&HashSet<Box<str>>> {
        self.0.get(&folder)
    }

    pub(crate) fn insert(&mut self, (folder, name): Photo) {
        self.0.entry(folder).or_default().insert(name);
    }

    pub(crate) fn remove(&mut self, folder: FolderIx, name: &str) {
        if let Some(names) = self.0.get_mut(&folder) {
            names.remove(name);
            if names.is_empty() { self.0.remove(&folder); }
        }
    }

    pub(crate) fn extend(&mut self, photos: impl IntoIterator<Item = Photo>) {
        for photo in photos { self.insert(photo); }
    }
}

#[derive(Default)]
pub(crate) struct Selection {
    pub(crate) photos: RefCell<Photos>,
    /// Moves on every change, also on one Falcon makes to keep the selection in step with a newer listing ([`Selection::follow`]).
    pub(crate) revision: Cell<u64>,
    pub(crate) cleared: Cell<u64>,
    /// Moves on every change but those of [`Selection::follow`]: an edit or a clear, a person's doing (also one that ends
    /// with the same photos chosen, such as a Ctrl-click that adds a photo and one that removes it again). The Library's
    /// "Select new / edited" compares it with its press (`roll_select_new.rs`).
    pub(crate) touched: Cell<u64>,
}

impl Selection {
    pub(crate) fn edit(&self, edit: impl FnOnce(&mut Photos)) {
        edit(&mut self.photos.borrow_mut());
        self.revision.set(self.revision.get().wrapping_add(1));
        self.touched.set(self.touched.get().wrapping_add(1));
    }

    /// An edit Falcon makes to keep the selection in step with a newer listing (a chosen photo its folder's fresh, complete
    /// listing no longer has): [`Selection::touched`] stays.
    pub(crate) fn follow(&self, edit: impl FnOnce(&mut Photos)) {
        edit(&mut self.photos.borrow_mut());
        self.revision.set(self.revision.get().wrapping_add(1));
    }

    pub(crate) fn clear(&self) -> Photos {
        let photos = self.photos.take();
        self.revision.set(self.revision.get().wrapping_add(1));
        self.cleared.set(self.cleared.get().wrapping_add(1));
        self.touched.set(self.touched.get().wrapping_add(1));
        photos
    }
}

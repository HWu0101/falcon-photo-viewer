//! Data for the front page of folder cards. All filesystem work belongs to folder_facts.
use crate::folder_facts::{Counts, Cover, CoverSize, Folder, Marks, Own, Pixels};
use std::{collections::HashMap, path::PathBuf, sync::Weak};

mod feeder;
pub use feeder::Feeder;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    None,
    Raw,
    Finished,
    Both,
    OnlyFolders,
    NothingViewable,
}

impl Kind {
    /// None is reserved for a row whose counts have not arrived (including unreadable rows).
    pub(crate) fn from_counts(counts: Option<&Counts>) -> Self {
        let Some(counts) = counts else { return Self::None };
        match (counts.with_raw > 0, counts.finished_only > 0) {
            (true, true) => Self::Both,
            (true, false) => Self::Raw,
            (false, true) => Self::Finished,
            _ if counts.folders + counts.own_folders > 0 => Self::OnlyFolders,
            _ => Self::NothingViewable,
        }
    }
}

pub struct Page {
    pub folder: PathBuf,
    pub name: String,
    pub folders: usize,
    pub own_folders: usize,
    pub cards: Vec<Card>,
}

pub struct Card {
    pub name: String,
    pub path: PathBuf,
    pub own: Own,
    pub readable: bool,
    /// Pinned paths have a name before the worker checks whether they can be read.
    pub availability_known: bool,
    /// This list skips the directory's contents. Only an explicit open may fetch its names.
    pub cloud: bool,
    /// The last count found at least one own photo and every own photo was online-only.
    pub photos_all_online_only: bool,
    pub counted: bool,
    pub photos: usize,
    pub folders: usize,
    pub kind: Kind,
    /// Unknown review data stays None. An absent review file gives Some with zero marks.
    pub marks: Option<Marks>,
    pub covers: [Option<Slot>; 3],
    pub blocks: Vec<Block>,
}

pub struct Block {
    pub name: String,
    pub path: PathBuf,
    pub own: Own,
    /// This list skips the directory's contents. Only an explicit open may fetch its names.
    pub cloud: bool,
    /// The last count found at least one own photo and every own photo was online-only.
    pub photos_all_online_only: bool,
    pub counted: bool,
    pub photos: usize,
    pub folders: usize,
    pub kind: Kind,
    pub cells: Vec<Kind>,
    pub more: usize,
}

pub enum Slot {
    Picture(Picture),
    CloudOnly,
    Failed,
    NoPhoto,
}

/// Visible cards pin their display pixels. An off-screen card can still use the
/// service's kept picture, but cannot keep an evicted folder's pixels alive.
pub struct Picture {
    kept: Weak<Pixels>,
    visible: Option<Pixels>,
    sharp_tried: bool,
}

impl Picture {
    pub fn pixels(&self) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
        self.visible.clone().or_else(|| self.kept.upgrade().map(|p| (*p).clone()))
    }
}

impl Slot {
    pub(crate) fn show(&mut self, visible: bool) {
        if let Self::Picture(p) = self {
            p.visible = if visible { p.pixels() } else { None };
        }
    }

    /// A picture the Folders panel's store holds (`folder_thumbs.rs`): the row keeps only this weak link, so the
    /// store's one limit counts it, and it draws for as long as the store holds it.
    pub(crate) fn kept(link: Weak<Pixels>) -> Self {
        Self::Picture(Picture { kept: link, visible: None, sharp_tried: false })
    }

    pub(crate) fn from_cover(result: Cover, kept: Weak<Pixels>, visible: bool, size: CoverSize) -> Self {
        match result {
            Cover::Picture(p) => Self::Picture(Picture {
                kept,
                visible: visible.then_some(p),
                sharp_tried: size == CoverSize::Card,
            }),
            Cover::CloudOnly => Self::CloudOnly,
            Cover::Failed => Self::Failed,
            Cover::NoPhoto => Self::NoPhoto,
        }
    }

    fn replace(slot: &mut Option<Self>, mut next: Self) -> bool {
        let same = match (&*slot, &mut next) {
            (Some(Self::Picture(old)), Self::Picture(new)) => {
                let old_pixels = old.pixels();
                let new_pixels = new.pixels();
                let address = |pixels: &Option<Pixels>| pixels.as_ref().map(|p| p.as_bytes().as_ptr());
                let same = address(&old_pixels) == address(&new_pixels);
                if same {
                    new.sharp_tried |= old.sharp_tried;
                }
                same
            }
            (Some(old), new) => std::mem::discriminant(old) == std::mem::discriminant(new),
            (None, _) => false,
        };
        *slot = Some(next);
        !same
    }
}

impl Page {
    fn new(folder: PathBuf) -> Self {
        let name = folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned();
        Self { folder, name, folders: 0, own_folders: 0, cards: Vec::new() }
    }

    fn names(&mut self, rows: &[Folder]) {
        self.own_folders = rows.iter().filter(|row| row.own != Own::Ordinary).count();
        self.folders = rows.len() - self.own_folders;
        self.cards = rows.iter().map(Card::new).collect();
    }
}

impl Card {
    /// True once the service has confirmed the folder can be read on this visit.
    pub fn available(&self) -> bool { self.availability_known && self.readable }

    fn show_covers(&mut self, visible: bool) {
        for slot in self.covers.iter_mut().flatten() {
            slot.show(visible);
        }
    }

    fn new(row: &Folder) -> Self {
        Self {
            name: row.name.clone(),
            path: row.path.clone(),
            own: row.own,
            readable: row.readable,
            availability_known: true,
            cloud: row.cloud,
            photos_all_online_only: false,
            counted: false,
            photos: 0,
            folders: 0,
            kind: Kind::from_counts(None),
            marks: None,
            covers: Default::default(),
            blocks: Vec::new(),
        }
    }

    fn counts(&mut self, counts: &Counts) -> bool {
        let previous = (self.counted, self.photos, self.folders, self.kind, self.photos_all_online_only);
        self.counted = true;
        self.photos_all_online_only = counts.photos_all_online_only();
        self.photos = counts.photos;
        self.folders = counts.folders + counts.own_folders;
        self.kind = Kind::from_counts(Some(counts));
        if self.blocks.len() == counts.children.len()
            && self.blocks.iter().zip(counts.children.iter()).all(|(block, row)| {
                block.path == row.path && block.name == row.name && block.own == row.own && block.cloud == row.cloud
            })
        {
            return previous != (self.counted, self.photos, self.folders, self.kind, self.photos_all_online_only);
        }
        // Counted again (a page asked again, a pin): a block already shown keeps what it shows until its own facts
        // arrive again; a folder gone leaves, a new one starts uncounted.
        let mut shown: HashMap<PathBuf, Block> = std::mem::take(&mut self.blocks).into_iter().map(|b| (b.path.clone(), b)).collect();
        self.blocks = counts
            .children
            .iter()
            .map(|row| match shown.remove(&row.path) {
                Some(b) => Block { name: row.name.clone(), own: row.own, cloud: row.cloud, ..b },
                None => Block::new(row),
            })
            .collect();
        true
    }
}

impl Block {
    fn new(row: &Folder) -> Self {
        Self {
            name: row.name.clone(),
            path: row.path.clone(),
            own: row.own,
            cloud: row.cloud,
            photos_all_online_only: false,
            counted: false,
            photos: 0,
            folders: 0,
            kind: Kind::from_counts(None),
            cells: Vec::new(),
            more: 0,
        }
    }

    fn counts(&mut self, counts: &Counts) -> bool {
        let previous = (self.counted, self.photos, self.folders, self.kind, self.cells.len(), self.more, self.photos_all_online_only);
        self.counted = true;
        self.photos_all_online_only = counts.photos_all_online_only();
        self.photos = counts.photos;
        self.folders = counts.folders + counts.own_folders;
        self.kind = Kind::from_counts(Some(counts));
        if self.kind == Kind::OnlyFolders {
            let shown = if self.folders > 4 { 3 } else { self.folders };
            // Counted again with as many small folders: they keep their kinds until those are read again.
            if self.cells.len() != shown {
                self.cells = vec![Kind::from_counts(None); shown];
            }
            self.more = self.folders - shown;
        } else {
            self.cells.clear();
            self.more = 0;
        }
        previous != (self.counted, self.photos, self.folders, self.kind, self.cells.len(), self.more, self.photos_all_online_only)
    }
}

#[cfg(test)]
mod model_tests;

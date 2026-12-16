//! The Folders panel's drawing order and row data. All paths are full filesystem paths.
//! Only the feeder talks to folder_facts. Building or moving the outline does no I/O.
use crate::folder_facts::{Counts, Folder, Marks, Own};
pub use crate::front_page::{Kind as PhotoKind, Slot};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

mod feeder;
pub use feeder::{Feeder, Seed};
#[cfg(test)]
pub(crate) use feeder::hold_unfolds;
pub(crate) use feeder::Reveal;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    OwnFolder,
    Button,
}

pub struct Row {
    pub level: usize,
    /// The reveal button sits one indentation step to the left of level zero.
    pub outside: bool,
    pub kind: Kind,
    pub name: String,
    /// A button carries the full path of the folder whose neighbours it reveals.
    pub path: PathBuf,
    pub own: Own,
    pub readable: bool,
    /// This list skips the directory's contents. Only an explicit open may fetch its names.
    pub cloud: bool,
    /// The count found at least one own photo and every own photo was online-only.
    pub photos_all_online_only: bool,
    pub open: bool,
    /// The open folder's row, or the row of a folder on the way down to it, while the person has folded it (its
    /// folders inside are not drawn, the open folder's row among them).
    pub folded: bool,
    pub on_path: bool,
    /// The folders inside are drawn under the row: the open folder and the folders on the way down unless folded,
    /// any other folder once the person unfolded it.
    pub expanded: bool,
    /// What the outline asks of the row, readable or not (`expanded` is this for a folder that can be read).
    unfolded: bool,
    /// The row is the open folder's or stands among its parent's listed folders (a folder beside or inside another):
    /// it takes the thumbnail's shape at once. A folder above the open folder never does (a name-only row). So no
    /// fact that arrives later changes a row's height.
    pub listed: bool,
    pub counted: bool,
    pub photos: usize,
    pub folders: usize,
    pub kind_of_photos: PhotoKind,
    pub marks: Option<Marks>,
    pub cover: Option<Slot>,
}

impl Row {
    fn new(path: &Path) -> Self {
        Self {
            level: 0,
            outside: false,
            kind: Kind::Folder,
            name: path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(),
            path: path.into(),
            own: Own::Ordinary,
            readable: true,
            cloud: false,
            photos_all_online_only: false,
            open: false,
            folded: false,
            on_path: false,
            expanded: false,
            unfolded: false,
            listed: false,
            counted: false,
            photos: 0,
            folders: 0,
            kind_of_photos: PhotoKind::None,
            marks: None,
            cover: None,
        }
    }

    /// A folder's row made again (the panel shown again, a folder back in the tree): with the thumbnail the panel
    /// kept for it (`folder_thumbs.rs`), so it shows at once; its count and its listing's cover follow as for any row.
    fn kept(path: &Path) -> Self {
        let mut row = Self::new(path);
        row.cover = crate::folder_thumbs::link(path).map(Slot::kept);
        row
    }

    fn named(&mut self, folder: &Folder) {
        self.name.clone_from(&folder.name);
        self.cloud = folder.cloud;
        self.own = folder.own;
        self.kind = if folder.own == Own::Ordinary { Kind::Folder } else { Kind::OwnFolder };
        if folder.readable {
            self.readable = true;
            self.expanded = self.unfolded;
        } else {
            self.unreadable();
        }
    }

    fn unreadable(&mut self) {
        self.readable = false;
        self.expanded = false;
        self.counted = false;
        self.photos_all_online_only = false;
        self.photos = 0;
        self.folders = 0;
        self.kind_of_photos = PhotoKind::None;
        self.marks = None;
        self.cover = None;
    }

    fn counts(&mut self, counts: &Counts) {
        self.counted = true;
        self.photos_all_online_only = counts.photos_all_online_only();
        self.photos = counts.photos;
        self.folders = counts.folders + counts.own_folders;
        self.kind_of_photos = PhotoKind::from_counts(Some(counts));
    }
}

enum RevealedGroup {
    AtRest,
    WithinTop,
    // This parent gets a row once its own neighbours are shown.
    Holder,
}

struct Outline {
    // The highest parent in scope. It can be a hidden holder.
    top: PathBuf,
    open: PathBuf,
    volume_root: Option<PathBuf>,
    // Parents whose full set of children was revealed, including the open folder's parent.
    spread: HashMap<PathBuf, RevealedGroup>,
    // What the person folded or unfolded by its arrow (the owner, 1 December 2026: "every folder should show the
    // fold/expand on hover [...] clicking on it only does folding/unfolding, and does not change the current viewing
    // folder"): true, the folder's inside is drawn; false, it is not. A folder without an entry follows the tree: the
    // open folder and the folders on the way down to it show their inside, every other folder is folded. Kept while
    // this tree lives (through another open folder, a reveal, the search); a folder that becomes the open one, and
    // the folders above it, lose a fold (the open folder's row always shows, unfolded).
    hand: HashMap<PathBuf, bool>,
}

impl Outline {
    fn new(top: PathBuf, open: PathBuf) -> Self {
        let mut outline = Self { top, open: PathBuf::new(), volume_root: None, spread: HashMap::new(), hand: HashMap::new() };
        outline.set_open(open);
        outline
    }

    fn set_open(&mut self, open: PathBuf) {
        // When jumping outside this tree, start at the new parent (at the root, the folder itself).
        let parent = open.parent().unwrap_or(&open);
        if !parent.starts_with(&self.top) {
            self.top = parent.to_owned();
        }
        self.volume_root = self.volume_root.take().filter(|root| open.starts_with(root));
        self.spread.retain(|p, _| open.starts_with(p) && p.starts_with(&self.top));
        self.spread.entry(parent.to_owned()).or_insert(RevealedGroup::AtRest);
        self.hand.retain(|path, unfolded| *unfolded || !open.starts_with(path));
        self.open = open;
    }

    /// The open folder, or a folder on the way down to it from the top.
    fn on_way(&self, path: &Path) -> bool {
        self.open.starts_with(path) && path.starts_with(&self.top)
    }

    /// Whether a folder's inside is drawn: what the person chose by its arrow, else the tree's own rule.
    fn unfolded(&self, path: &Path) -> bool {
        self.hand.get(path).copied().unwrap_or_else(|| self.on_way(path))
    }

    /// Whether the folders inside `path` have rows of their own under it: its LEVEL is listed. It is the one question
    /// the drawing asks ([`drawing_order`], [`child`]), and the one `Feeder::set_open` asks before another folder
    /// becomes the open one, so what stays drawn is decided by what was drawn. A fold is apart from it
    /// ([`Outline::unfolded`]): a folded folder's level is still listed, its rows kept out of the drawing.
    /// - The open folder: always (the folders inside it).
    /// - A folder on the way down to it: once its level is in `spread` (the open folder's parent, a level the button
    ///   revealed, a level `Feeder::set_open` kept). Until then only the path through it is drawn, whatever its arrow
    ///   was pressed for: folding and unfolding it lists nothing.
    /// - Any other folder: once the person unfolded it by its arrow (it has a hand entry; false: folded again).
    fn lists(&self, path: &Path) -> bool {
        if self.on_way(path) {
            path == self.open || self.spread.contains_key(path)
        } else {
            self.hand.contains_key(path)
        }
    }

    /// The arrow's press: the folder's inside from drawn to not drawn, or back. Returns the new state.
    fn toggle(&mut self, path: &Path) -> bool {
        let now = !self.unfolded(path);
        self.hand.insert(path.to_owned(), now);
        now
    }

    fn button(&self) -> Option<&Path> {
        self.open
            .ancestors()
            .skip(1)
            .take_while(|p| self.volume_root.as_deref().is_none_or(|root| p.starts_with(root) && *p != root))
            .find(|p| p.parent().is_some_and(|parent| !self.spread.contains_key(parent)))
    }

    fn is_holder(&self, path: &Path) -> bool {
        matches!(self.spread.get(path), Some(RevealedGroup::Holder))
    }

    fn limit_to_volume(&mut self, root: &Path) -> bool {
        if self.open.starts_with(root) {
            let changed = self.volume_root.as_deref() != Some(root) || !self.top.starts_with(root);
            self.volume_root = Some(root.to_owned());
            if !self.top.starts_with(root) {
                self.top = root.to_owned();
            }
            self.spread.retain(|p, _| p.starts_with(root));
            return changed;
        }
        false
    }

    fn reveal(&mut self) -> bool {
        let Some(parent) = self.button().and_then(Path::parent) else { return false };
        let parent = parent.to_owned();
        let group = if parent.starts_with(&self.top) {
            RevealedGroup::WithinTop
        } else {
            self.top.clone_from(&parent);
            RevealedGroup::Holder
        };
        self.spread.insert(parent, group);
        true
    }
}

#[derive(Default)]
struct Tree {
    // Each array is in the service's natural name order. Ancestors need only a single path
    // component until the person reveals that level.
    children: HashMap<PathBuf, Arc<[Folder]>>,
    rows: Vec<Row>,
    positions: HashMap<PathBuf, usize>,
    // The rows a fold keeps out of the drawing (the folders inside a folded folder, to any depth), kept with their
    // facts (counts, marks) so they come back as they were and the facts that arrive meanwhile are not lost.
    parked: HashMap<PathBuf, Row>,
}

enum Entry<'a> {
    Branch(&'a Path),
    Child(&'a Folder),
    Button { path: &'a Path, outside: bool },
}

/// A listed folder's row and, where the person unfolded it, the folders inside it one level deeper, to any depth.
/// `all`: also the inside of a folder the person folded again (the rows a fold keeps out of the drawing). These
/// folders are never on the way down to the open folder, so their level is listed once they have a hand entry
/// ([`Outline::lists`]) and drawn while it is true.
fn child<'a>(
    lines: &mut Vec<(usize, Entry<'a>)>,
    outline: &'a Outline,
    names: &'a HashMap<PathBuf, Arc<[Folder]>>,
    level: usize,
    folder: &'a Folder,
    all: bool,
) {
    lines.push((level, Entry::Child(folder)));
    let wish = outline.hand.get(&folder.path).copied();
    if wish == Some(true) || (all && wish.is_some()) {
        for inside in names.get(&folder.path).map_or(&[][..], |rows| rows.as_ref()) {
            child(lines, outline, names, level + 1, inside, all);
        }
    }
}

/// Draw the path down to the open folder in one pass. Right-hand siblings and the reveal
/// button follow the entire subtree, so emit them on the way back up. A folder on the way that the person folded
/// ends the pass: nothing inside it is drawn (the open folder's row included), and it keeps its own reveal button.
/// `all`: the drawing as if nothing were folded (every row a fold keeps out of it too).
fn drawing_order<'a>(
    outline: &'a Outline,
    names: &'a HashMap<PathBuf, Arc<[Folder]>>,
    all: bool,
) -> Vec<(usize, Entry<'a>)> {
    let mut chain: Vec<_> = outline.open.ancestors().take_while(|p| p.starts_with(&outline.top)).collect();
    chain.reverse();
    let button = outline.button();
    let mut lines = Vec::new();
    let mut tails = Vec::new();
    let mut level = 0;
    let mut has_neighbours = false;
    for (i, &path) in chain.iter().enumerate() {
        // Keep the children's levels while the holder's neighbours are unknown or absent.
        let shown = !outline.is_holder(path) || has_neighbours || path == outline.open;
        if shown {
            lines.push((level, Entry::Branch(path)));
        }
        let child_level = level + usize::from(shown);
        let inside = all || !shown || outline.unfolded(path);
        let children = names
            .get(path)
            .filter(|_| inside && outline.lists(path))
            .map_or(&[][..], |rows| rows.as_ref());
        let (before, after) = if let Some(&next) = chain.get(i + 1) {
            let name = next.file_name().unwrap_or(next.as_os_str()).to_string_lossy();
            match children.binary_search_by(|r| {
                crate::support::natural_name_cmp(&r.name, &name).then_with(|| r.path.as_path().cmp(next))
            }) {
                Ok(i) => (&children[..i], &children[i + 1..]),
                Err(i) => children.split_at(i),
            }
        } else {
            (children, &[][..])
        };
        for r in before {
            child(&mut lines, outline, names, child_level, r, all);
        }
        let button_row = button.filter(|&p| p == path).map(|path| {
            // At rest with the open folder directly under the top, the button reveals outside it.
            let outside = !shown || (path == outline.top && outline.open.parent() == Some(path));
            (level, Entry::Button { path, outside })
        });
        tails.push((child_level, after, button_row));
        level = child_level;
        has_neighbours = !before.is_empty() || !after.is_empty();
        if !inside {
            break;
        }
    }
    for (child_level, after, button) in tails.into_iter().rev() {
        for r in after {
            child(&mut lines, outline, names, child_level, r, all);
        }
        lines.extend(button);
    }
    lines
}

impl Tree {
    fn rebuild(&mut self, outline: &Outline) {
        let mut old: HashMap<_, _> = self
            .rows
            .drain(..)
            .filter(|r| r.kind != Kind::Button)
            .map(|r| (r.path.clone(), r))
            .chain(self.parked.drain())
            .collect();
        self.positions.clear();
        for (level, entry) in drawing_order(outline, &self.children, false) {
            let (path, branch) = match entry {
                Entry::Branch(p) => (p, true),
                Entry::Child(f) => (f.path.as_path(), false),
                Entry::Button { path, outside } => {
                    let mut button = Row::new(path);
                    button.level = level;
                    button.outside = outside;
                    button.kind = Kind::Button;
                    self.rows.push(button);
                    continue;
                }
            };
            let mut row = old.remove(path).unwrap_or_else(|| {
                let mut row = Row::kept(path);
                if let Entry::Child(folder) = entry {
                    row.named(folder);
                }
                row
            });
            row.level = level;
            row.open = path == outline.open;
            row.on_path = branch && !row.open;
            row.listed = !branch || row.open;
            row.unfolded = if branch { outline.unfolded(path) } else { outline.hand.get(path) == Some(&true) };
            row.folded = branch && !row.unfolded;
            row.expanded = row.unfolded && row.readable;
            self.positions.insert(path.to_owned(), self.rows.len());
            self.rows.push(row);
        }
        // Only a fold keeps a row out of the drawing.
        if outline.hand.values().any(|unfolded| !unfolded) {
            for (_, entry) in drawing_order(outline, &self.children, true) {
                let path = match entry {
                    Entry::Branch(p) => p,
                    Entry::Child(f) => f.path.as_path(),
                    Entry::Button { .. } => continue,
                };
                if self.positions.contains_key(path) {
                    continue;
                }
                let mut row = old.remove(path).unwrap_or_else(|| {
                    let mut row = Row::kept(path);
                    if let Entry::Child(folder) = entry {
                        row.named(folder);
                    }
                    row
                });
                row.open = path == outline.open;
                self.parked.insert(path.to_owned(), row);
            }
        }
    }

    /// A drawn row, or a folded-away one (its facts are kept for when it is drawn again).
    fn row_mut(&mut self, path: &Path) -> Option<&mut Row> {
        match self.positions.get(path) {
            Some(&i) => Some(&mut self.rows[i]),
            None => self.parked.get_mut(path),
        }
    }

    fn names(&mut self, outline: &Outline, parent: PathBuf, rows: Arc<[Folder]>) {
        self.children.insert(parent, rows.clone());
        self.rebuild(outline);
        for folder in rows.iter() {
            if let Some(row) = self.row_mut(&folder.path) {
                row.named(folder);
            }
        }
    }
}

#[cfg(test)]
mod model_tests;

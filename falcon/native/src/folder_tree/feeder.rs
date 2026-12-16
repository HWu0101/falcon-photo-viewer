use super::{Outline, RevealedGroup, Row, Slot, Tree};
use crate::folder_facts::{Fact, Folder, FolderFacts, Purpose, Received, Request, Ticket, COVER_WINDOW};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

/// The panel and the open Library list consume the same names, even if the panel closes first.
#[derive(Clone)]
pub(crate) struct Reveal {
    pub(crate) branch: PathBuf,
    pub(crate) was_holder: bool,
    names: std::rc::Rc<std::cell::RefCell<RevealNames>>,
}

enum RevealNames {
    Waiting(Box<Ticket>),
    Listed(ListedReveal),
}

#[derive(Clone)]
pub(crate) struct ListedReveal {
    pub(crate) rows: Result<Arc<[Folder]>, PathBuf>,
    root: Option<PathBuf>,
}

impl Reveal {
    pub(crate) fn listed(&self) -> Option<ListedReveal> {
        let mut names = self.names.borrow_mut();
        if let RevealNames::Waiting(ticket) = &mut *names {
            let rows = ticket.drain().into_iter().find_map(|answer| match answer.fact {
                Fact::Names(rows) => Some(Ok(rows)),
                Fact::Unreadable(path) => Some(Err(path)),
                _ => None,
            });
            if rows.is_none() && ticket.pending() { return None; }
            *names = RevealNames::Listed(ListedReveal {
                rows: rows.unwrap_or_else(|| Err(self.branch.clone())),
                root: ticket.volume_root.clone(),
            });
        }
        match &*names {
            RevealNames::Listed(result) => Some(result.clone()),
            RevealNames::Waiting(_) => None,
        }
    }
}

struct Family {
    purpose: Purpose,
    folder: PathBuf,
    named: bool,
    reusing: bool,
    ticket: Ticket,
}

impl Family {
    fn new(service: &FolderFacts, purpose: Purpose, folder: &Path, cover: bool) -> Self {
        let mut request = Request::new(purpose, folder.to_owned());
        request.covers = u8::from(cover);
        let mut ticket = service.request(request);
        if cover {
            ticket.keep_cover_sources();
            // The panel keeps thumbnails (`folder_thumbs`): the cover worker makes a larger kept picture that size.
            ticket.fit_covers();
        }
        Self { purpose, folder: folder.to_owned(), named: false, reusing: false, ticket }
    }

    fn neighbours(service: &FolderFacts, outline: &Outline) -> Self {
        let root = outline.open.parent().is_none() || outline.volume_root.as_ref() == Some(&outline.open);
        Self::new(service, if root { Purpose::One } else { Purpose::Beside }, &outline.open, true)
    }

    fn contains(&self, path: &Path) -> bool {
        match self.purpose {
            Purpose::Beside => path.parent() == self.folder.parent(),
            Purpose::Inside => path.parent() == Some(&self.folder),
            Purpose::One => path == self.folder,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Lookup {
    Beside(PathBuf),
    One(PathBuf),
}

impl Lookup {
    fn path(&self) -> &Path {
        match self {
            Self::Beside(p) | Self::One(p) => p,
        }
    }

    fn request(&self) -> Request {
        let purpose = match self {
            Self::Beside(_) => Purpose::Beside,
            Self::One(_) => Purpose::One,
        };
        Request::new(purpose, self.path().to_owned())
    }
}

#[cfg(test)]
thread_local! {
    /// A slow drive, for a row: the listings of unfolded folders stay unread while this is on.
    static HOLD_UNFOLDS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A row holds back the answers of the arrows' listings (a folder whose names take long to read), and lets them go.
#[cfg(test)]
pub(crate) fn hold_unfolds(on: bool) {
    HOLD_UNFOLDS.with(|hold| hold.set(on));
}

/// What the feeder changed in its rows since the panel last asked ([`Feeder::take_changes`]).
#[derive(Default)]
pub struct Changes {
    /// Rows came, went, moved, were named or changed what they are (a folder that cannot be read any more): every
    /// row's place is worked out again.
    pub layout: bool,
    /// The person pressed something since this was last asked (another folder opened, a fold, the button "Show
    /// folders next to …"), or the button's level arrived (the answer to that press): [`Changes::late`] is false.
    pressed: bool,
    /// The folders a fact named (a count, marks, a picture), in the order the facts arrived, a folder once for each
    /// fact: such a fact changes its own row's drawing and no other row, so only that row is drawn again.
    pub facts: Vec<PathBuf>,
}

impl Changes {
    /// Whether the rows changed only through answers that arrived BY THEMSELVES: the folders of an arrow's unfold,
    /// the folders beside or inside the open folder, a folder above it. Not so when the person pressed something,
    /// and not so when the button's level arrived (it pushes the list down as it always did). The panel holds the
    /// rows in view where they are only for such a change (`folders_panel.rs`, `TreePanel::settle`).
    pub fn late(&self) -> bool {
        self.layout && !self.pressed
    }
}

/// THE NAMES A CLOSED PANEL KEEPS OF ITS TREE ([`Feeder::seed`]), so that the panel opened again on the same folder
/// has its rows in its first picture ([`Feeder::open_seeded`]): the folders beside the open folder, the folders
/// inside it, and the rows above them as they were named. Names only. No count, no marks and no picture are kept
/// here (a row's thumbnail is the panel's store's, `folder_thumbs.rs`): they are asked again as for a tree opened the
/// first time, and so are the names, whose answers replace these.
pub struct Seed {
    volume_root: Option<PathBuf>,
    beside: Option<Arc<[Folder]>>,
    inside: Option<Arc<[Folder]>>,
    above: Vec<Folder>,
}

/// Own while the panel is open. A reveal shared with the Library can outlive the panel.
pub struct Feeder {
    service: FolderFacts,
    outline: Outline,
    tree: Tree,
    beside: Family,
    inside: Family,
    reveals: Vec<Reveal>,
    /// The folders the person unfolded by their arrows whose folders inside are being listed (names only, in the
    /// background); folding one again drops its listing.
    unfolds: Vec<(PathBuf, Ticket)>,
    looked_up: HashSet<Lookup>,
    lookup: Option<(Lookup, Ticket)>,
    visible_details: Option<(Arc<[Folder]>, Ticket)>,
    restores: Vec<(PathBuf, Ticket)>,
    cover_generation: u64,
    viewport: Vec<PathBuf>,
    on_screen: Vec<PathBuf>,
    visible: HashSet<PathBuf>,
    retry_on_return: HashSet<PathBuf>,
    layout_changed: bool,
    changes: Changes,
}

impl Feeder {
    pub fn open(service: &FolderFacts, top: PathBuf, folder: PathBuf) -> Self {
        let outline = Outline::new(top, folder);
        crate::folder_thumbs::enter(&outline.top);
        let beside = Family::neighbours(service, &outline);
        let inside = Family::new(service, Purpose::Inside, &outline.open, false);
        let mut tree = Tree::default();
        tree.rebuild(&outline);
        Self {
            service: service.clone(),
            outline,
            tree,
            beside,
            inside,
            reveals: Vec::new(),
            unfolds: Vec::new(),
            looked_up: HashSet::new(),
            lookup: None,
            visible_details: None,
            restores: Vec::new(),
            cover_generation: service.cover_generation(),
            viewport: Vec::new(),
            on_screen: Vec::new(),
            visible: HashSet::new(),
            retry_on_return: HashSet::new(),
            layout_changed: true,
            changes: Changes::default(),
        }
    }

    /// What the panel keeps of this tree when it closes ([`Seed`]); none before the folders beside the open folder
    /// and the folders inside it have been listed (a tree that was still arriving is opened again as a new one).
    pub fn seed(&self) -> Option<Seed> {
        if !self.beside.named || !self.inside.named {
            return None;
        }
        let open = &self.outline.open;
        Some(Seed {
            volume_root: self.outline.volume_root.clone(),
            beside: open.parent().and_then(|parent| self.tree.children.get(parent)).cloned(),
            inside: self.tree.children.get(open).cloned(),
            above: self
                .tree
                .rows
                .iter()
                .filter(|r| r.on_path || r.open)
                .map(|r| Folder { name: r.name.clone(), path: r.path.clone(), own: r.own, readable: r.readable, cloud: r.cloud })
                .collect(),
        })
    }

    /// [`Feeder::open`] for a panel opened again on the folder it was closed on: the tree starts with the names the
    /// closed panel kept, so its rows stand where they stood at rest before any answer has arrived (the tree as the
    /// panel shows it at rest: what the person folded, unfolded or revealed by the button is forgotten at a close, as
    /// before). Every request goes out as for a new tree, and the names that arrive replace the kept ones; the rows'
    /// counts, marks and pictures arrive as for any tree.
    pub fn open_seeded(service: &FolderFacts, top: PathBuf, folder: PathBuf, seed: Seed) -> Self {
        let mut feeder = Self::open(service, top, folder);
        if let Some(root) = &seed.volume_root {
            feeder.outline.limit_to_volume(root);
        }
        let open = feeder.outline.open.clone();
        if let (Some(parent), Some(rows)) = (open.parent(), seed.beside) {
            feeder.tree.children.insert(parent.to_owned(), rows);
        }
        if let Some(rows) = seed.inside {
            feeder.tree.children.insert(open, rows);
        }
        feeder.tree.rebuild(&feeder.outline);
        for folder in &seed.above {
            feeder.name(folder);
        }
        feeder
    }

    /// A row gives the feeder one answer about one folder, as a tick takes it from the service (which a row cannot
    /// time).
    #[cfg(test)]
    pub(crate) fn give(&mut self, fact: Fact) {
        let changed = self.fact(Received { fact, kept: std::sync::Weak::new(), cover_size: Default::default() });
        self.changes.layout |= changed;
    }

    /// What changed in the rows since this was last asked: the ticks' answers, and what a press changed since the
    /// last tick (a fold, a reveal, another open folder), so the panel can answer a press in the press's own picture
    /// without the next tick working the same change out again.
    pub fn take_changes(&mut self) -> Changes {
        let mut changes = std::mem::take(&mut self.changes);
        if std::mem::take(&mut self.layout_changed) {
            changes.layout = true;
            changes.pressed = true;
        }
        changes
    }

    pub fn model(&self) -> &[Row] {
        &self.tree.rows
    }

    /// Where a folder's row stands in [`Feeder::model`] (none: it has no drawn row).
    pub fn index_of(&self, path: &Path) -> Option<usize> {
        self.tree.positions.get(path).copied()
    }

    /// Search includes the parent of the folder the next reveal names, up to this volume's root.
    pub(crate) fn reach(&self) -> &Path {
        self.reveal_folder().and_then(Path::parent).unwrap_or(&self.outline.top)
    }

    pub(crate) fn reveal_folder(&self) -> Option<&Path> { self.outline.button() }

    /// On a Mac a lexical ancestor can be above the mount. The names replies establish that boundary.
    pub(crate) fn reach_known(&self) -> bool {
        !cfg!(unix) || (self.beside.named && self.reveals.is_empty() && self.lookup.is_none() && self.next_lookup().is_none())
    }

    pub(crate) fn can_widen(&self) -> bool {
        self.reach_known() && self.reveal_folder().is_some() && self.reach().parent().is_some()
            && self.outline.volume_root.as_deref() != Some(self.reach())
    }

    pub(crate) fn reveal_next(&mut self) -> bool {
        let Some(branch) = self.outline.button().map(Path::to_owned) else { return false };
        self.outline.reveal();
        crate::folder_thumbs::enter(&self.outline.top);
        let lookup = Lookup::Beside(branch.clone());
        let ticket = self.service.names_only(lookup.request());
        self.looked_up.insert(lookup);
        self.reveals.push(Reveal {
            was_holder: self.outline.is_holder(&branch),
            branch,
            names: std::rc::Rc::new(std::cell::RefCell::new(RevealNames::Waiting(Box::new(ticket)))),
        });
        self.tree.rebuild(&self.outline);
        self.layout_changed = true;
        true
    }

    /// The panel's spread on the path out of the Library, after an explicit reveal there.
    /// Keep the Library's subtree intact and wrap it in each shown family, innermost first.
    pub(crate) fn shown_branches<'a>(&'a self, library: &'a Path) -> Vec<(&'a Path, &'a Path)> {
        use crate::row_menu::same_folder;
        if self.outline.spread.values().all(|g| matches!(g, RevealedGroup::AtRest)) {
            return Vec::new();
        }
        let mut levels = Vec::new();
        let mut pressed = false;
        for branch in library.ancestors() {
            let Some(parent) = branch.parent() else { break };
            if let Some((shown, group)) = self.outline.spread.iter().find(|(p, _)| same_folder(p, parent)) {
                levels.push((branch, shown.as_path()));
                pressed |= !matches!(group, RevealedGroup::AtRest);
            }
        }
        if pressed { levels } else { Vec::new() }
    }

    pub(crate) fn shared_reveal(&self, branch: &Path, parent: &Path) -> Reveal {
        let was_holder = self.outline.spread.iter().any(|(p, group)|
            matches!(group, RevealedGroup::Holder) && crate::row_menu::same_folder(p, branch));
        if let Some(reveal) = self.reveals.iter().find(|r| r.branch.parent() == Some(parent)) {
            return Reveal { branch: branch.to_owned(), was_holder, names: reveal.names.clone() };
        }
        let names = if let Some(rows) = self.tree.children.get(parent) {
            RevealNames::Listed(ListedReveal { rows: Ok(rows.clone()), root: self.outline.volume_root.clone() })
        } else {
            // The initial neighbours can still be arriving when the person presses and
            // immediately closes the panel. This names ticket lives with the photo list.
            RevealNames::Waiting(Box::new(self.service.names_only(Request::new(Purpose::Beside, branch.to_owned()))))
        };
        Reveal { branch: branch.to_owned(), was_holder, names: std::rc::Rc::new(std::cell::RefCell::new(names)) }
    }

    /// The rows a fold keeps out of the tree (the folders inside a folded folder): still the tree's folders.
    pub fn parked(&self) -> impl Iterator<Item = &Row> {
        self.tree.parked.values()
    }

    /// Folds a drawn folder's row, or unfolds it (the folders inside it leave the tree or stand under it). Only the
    /// tree changes: the open folder, the families' tickets and the reveals stay as they are. The open folder's
    /// inside is the `inside` family's and a folder's on the way down is the path itself; any other folder's inside is
    /// listed here on demand (names only, in the background, again at each unfold so a changed folder is seen), and
    /// its rows' counts, marks and pictures follow as for every row in view (`visible_upper`, `missing_pictures`). A
    /// folder that cannot be read, is only in the cloud or is one of Falcon's own has no arrow and does not fold.
    pub fn toggle_fold(&mut self, path: &Path) {
        let Some(row) = self.tree.positions.get(path).map(|&i| &self.tree.rows[i]) else { return };
        if row.kind != super::Kind::Folder || !row.readable || row.cloud {
            return;
        }
        let listed_here = !self.outline.on_way(path);
        let unfolded = self.outline.toggle(path);
        self.unfolds.retain(|(folder, _)| folder != path);
        if unfolded && listed_here {
            let ticket = self.service.names_only(Request::new(Purpose::Inside, path.to_owned()));
            self.unfolds.push((path.to_owned(), ticket));
        }
        self.tree.rebuild(&self.outline);
        self.layout_changed = true;
    }

    /// The listings of the folders the person unfolded: each answer puts the folders inside under their row.
    fn unfolded_names(&mut self) -> bool {
        #[cfg(test)]
        if HOLD_UNFOLDS.with(std::cell::Cell::get) {
            return false;
        }
        let mut changed = false;
        let mut waiting = std::mem::take(&mut self.unfolds);
        waiting.retain_mut(|(path, ticket)| {
            for answer in ticket.drain() {
                match answer.fact {
                    Fact::Names(rows) => self.tree.names(&self.outline, path.clone(), rows),
                    Fact::Unreadable(folder) => {
                        self.tree.children.remove(&folder);
                        self.tree.rebuild(&self.outline);
                        if let Some(row) = self.tree.row_mut(&folder) {
                            row.unreadable();
                        }
                    }
                    _ => continue,
                }
                changed = true;
            }
            ticket.pending()
        });
        self.unfolds = waiting;
        changed
    }

    pub fn set_open(&mut self, folder: PathBuf) {
        if self.outline.open == folder {
            return;
        }
        // The same folder in the service's own spelling (`TreePanel::respell`) keeps its fold; another folder opens
        // unfolded.
        let folded = self.outline.hand.get(&self.outline.open) == Some(&false)
            && crate::row_menu::same_folder(&self.outline.open, &folder);
        // OPENING A FOLDER CHANGES NO LEVEL ABOVE IT. The rule is read from WHAT WAS DRAWN, by the question the
        // drawing itself asks (`Outline::lists`: do this folder's folders have rows of their own?), asked of the
        // outline as it stands BEFORE the open, for every folder above the new open folder:
        // - a level that was listed stays listed, as a level at rest: the folder that was open, a level the button
        //   revealed, a folder the person unfolded by its arrow (also one folded again since: the open clears the
        //   folds above the new open folder, and its folders come back as they were);
        // - a level that was not listed stays so: where only the path through a folder was drawn, only the path is
        //   drawn afterwards, also when the person folded and unfolded that folder (its arrow listed nothing), and the
        //   button "Show folders next to …" names the level it named until it is pressed.
        // It does not matter how the folder is opened while this tree is kept: a click on its row, or a folder a fold
        // keeps out of the drawing opened by the search or a front page (it has no drawn row; its levels are asked
        // the same way). The open adds only what it needs itself: the new open folder's own folders, the folders
        // beside it and the path to it (`Outline::set_open`).
        let kept: Vec<PathBuf> = folder
            .ancestors()
            .skip(1)
            .take_while(|p| p.starts_with(&self.outline.top))
            .filter(|p| self.outline.lists(p))
            .map(Path::to_owned)
            .collect();
        self.outline.set_open(folder);
        for path in kept {
            self.outline.spread.entry(path).or_insert(super::RevealedGroup::AtRest);
        }
        crate::folder_thumbs::enter(&self.outline.top);
        if folded {
            self.outline.hand.insert(self.outline.open.clone(), false);
        }
        if let Some(root) = self.outline.volume_root.clone() {
            self.outline.limit_to_volume(&root);
        }
        if self.beside.purpose == Purpose::Beside && self.beside.contains(&self.outline.open) {
            let mut request = Request::new(Purpose::Beside, self.outline.open.clone());
            request.covers = 1;
            self.beside.ticket.replace_keeping_sources(request);
            self.beside.folder.clone_from(&self.outline.open);
            self.beside.named = false;
            self.beside.reusing = true;
        } else {
            self.beside = Family::neighbours(&self.service, &self.outline);
        }
        for (_, ticket) in &mut self.restores { ticket.retire_visible_cover(); }
        self.inside = Family::new(&self.service, Purpose::Inside, &self.outline.open, false);
        self.lookup = None;
        self.looked_up
            .retain(|k| self.outline.open.starts_with(k.path()) && k.path().starts_with(&self.outline.top));
        self.tree
            .children
            .retain(|parent, _| {
                *parent == self.outline.open
                    || self.outline.spread.contains_key(parent)
                    || self.outline.hand.contains_key(parent)
            });
        self.tree.rebuild(&self.outline);
        if self.visible_details.as_ref().is_some_and(|(rows, _)| {
            !rows.iter().any(|r| {
                self.tree.positions.contains_key(&r.path)
                    && !self.beside.contains(&r.path)
                    && !self.inside.contains(&r.path)
            })
        }) {
            self.visible_details = None;
        }
        self.prioritise_view();
        self.layout_changed = true;
    }

    /// Full folder paths in viewport order. A row's picture stays when it leaves the view (the owner, 1 December
    /// 2026: "thumbnails should not take up too much space so keep them"): the panel's store holds it
    /// (`folder_thumbs.rs`), so scrolling back shows it at once and starts no cover job. Only the work for rows that
    /// left (their offers, their running jobs) is dropped.
    pub fn set_on_screen(&mut self, paths: &[PathBuf]) {
        if self.viewport == paths {
            return;
        }
        let mut visible = HashSet::with_capacity(paths.len());
        self.viewport = paths.iter().filter(|p| visible.insert((*p).clone())).cloned().collect();
        for path in self.visible.symmetric_difference(&visible) {
            if let Some(slot) = self.tree.row_mut(path).and_then(|r| r.cover.as_ref()) {
                if visible.contains(path) && matches!(slot, Slot::Failed | Slot::CloudOnly) {
                    self.retry_on_return.insert(path.clone());
                }
            }
        }
        for (path, ticket) in &mut self.restores {
            if !visible.contains(path) { ticket.retire_visible_cover(); }
        }
        self.retry_on_return.retain(|path| visible.contains(path));
        self.visible = visible;
        self.prioritise_view();
    }

    /// Something covers the tree (the search's list): its rows are no longer rows in view for the folder facts
    /// service (`turn`, rule 1). Their work is kept, and in its order; [`Self::set_on_screen`] tells the rows in view
    /// again when the tree shows.
    pub fn hidden(&mut self) {
        if self.viewport.is_empty() {
            return;
        }
        self.viewport.clear();
        self.beside.ticket.hide_view();
        self.inside.ticket.hide_view();
    }

    fn prioritise_view(&mut self) {
        self.on_screen.clone_from(&self.viewport);
        self.inside.ticket.collect_visible_covers(&self.visible);
        if let Some((_, ticket)) = &mut self.visible_details {
            let visible = self.visible.iter().filter(|p| !self.inside.contains(p) && !self.beside.contains(p))
                .cloned().collect();
            ticket.collect_visible_covers(&visible);
        }
        if let Some(&open) = self.tree.positions.get(&self.outline.open) {
            self.on_screen.sort_by_key(|p| self.tree.positions.get(p).map_or(usize::MAX, |&i| i.abs_diff(open)));
        }
        self.beside.ticket.reprioritise(&self.on_screen);
        self.inside.ticket.reprioritise(&self.on_screen);
    }

    // An exact name lookup gives drawn ancestors their own-folder and availability flags
    // until their neighbours are revealed. The hidden top only supplies the button label.
    fn next_lookup(&self) -> Option<Lookup> {
        for path in self.outline.open.ancestors().skip(1).take_while(|p| p.starts_with(&self.outline.top)) {
            if path == self.outline.top && self.outline.is_holder(path) {
                break;
            }
            let lookup = if let Some(parent) = path.parent().filter(|p| self.outline.spread.contains_key(*p))
            {
                if self.tree.children.contains_key(parent) {
                    continue;
                }
                Lookup::Beside(path.to_owned())
            } else {
                Lookup::One(path.to_owned())
            };
            if !self.looked_up.contains(&lookup) {
                return Some(lookup);
            }
        }
        None
    }

    fn visible_upper(&self) -> impl Iterator<Item = &Row> {
        self.on_screen.iter().filter_map(|p| self.tree.positions.get(p).map(|&i| &self.tree.rows[i])).filter(
            |row| {
                row.readable
                    && !row.counted
                    && !self.beside.contains(&row.path)
                    && !self.inside.contains(&row.path)
                    && row.path.parent().is_some_and(|parent| {
                        // A revealed level's folders, and the folders inside a folder the person unfolded.
                        (self.outline.spread.contains_key(parent) || self.outline.hand.get(parent) == Some(&true))
                            && self.tree.children.contains_key(parent)
                    })
            },
        )
    }

    fn missing_pictures(&self) -> impl Iterator<Item = &PathBuf> {
        self.on_screen.iter().filter(|path| {
            if self.restores.iter().any(|(p, _)| p == *path) { return false; }
            let Some(&i) = self.tree.positions.get(*path) else { return false };
            let row = &self.tree.rows[i];
            if !row.readable { return false; }
            let upper = self.visible_details.as_ref().map(|(_, ticket)| ticket);
            if self.beside.ticket.has_offer(path) || self.inside.ticket.has_offer(path)
                || upper.is_some_and(|t| t.has_offer(path)) { return true; }
            if self.inside.ticket.preparing_cover(path) || upper.is_some_and(|t| t.preparing_cover(path)) { return false; }
            if row.own != super::Own::Ordinary || row.photos == 0 { return false; }
            match &row.cover {
                Some(Slot::Picture(pic)) => pic.pixels().is_none() && !crate::folder_thumbs::has(path),
                // A sibling may still be between its count and its first cover offer.
                None => !self.beside.contains(path) || !self.beside.ticket.pending(),
                Some(Slot::Failed | Slot::CloudOnly) => self.retry_on_return.contains(*path),
                _ => false,
            }
        })
    }

    pub fn pending(&self) -> bool {
        self.layout_changed || self.cover_generation != self.service.cover_generation()
            || self.beside.ticket.pending()
            || self.inside.ticket.pending()
            || !self.reveals.is_empty()
            || !self.unfolds.is_empty()
            || self.lookup.is_some()
            || self.next_lookup().is_some()
            || self.visible_details.is_some()
            || self.visible_upper().next().is_some()
            || !self.restores.is_empty()
            || self.missing_pictures().next().is_some()
    }

    /// The service's answers taken into the rows. Returns whether anything changed; WHAT changed is kept for the panel
    /// ([`Feeder::take_changes`]). In this function and the ones it calls, `changed` means the LAYOUT changed; a fact
    /// about one folder is noted by [`Feeder::fact`].
    pub fn tick(&mut self) -> bool {
        // The rows in view are the last the store's limit takes.
        crate::folder_thumbs::touch(&self.on_screen);
        let named = self.changes.facts.len();
        // A press since the last tick (`set_open`, `toggle_fold`, `reveal_next`).
        let pressed = std::mem::take(&mut self.layout_changed);
        let mut changed = pressed;
        let mut revealed = false;
        let generation = self.service.cover_generation();
        if self.cover_generation != generation {
            self.cover_generation = generation;
            self.retry_on_return.extend(self.on_screen.iter().cloned());
        }
        let names_seen = self.beside.named;
        let visible_first = self.visible_upper().next().is_some()
            || !self.restores.is_empty() || self.missing_pictures().next().is_some()
            || self
                .on_screen
                .iter()
                .filter_map(|p| self.tree.positions.get(p))
                .map(|&i| &self.tree.rows[i])
                .any(|r| {
                    r.readable
                        && ((self.beside.ticket.pending()
                            && self.beside.contains(&r.path)
                            && (!r.counted || r.cover.is_none()))
                            || (self.inside.ticket.pending() && self.inside.contains(&r.path) && !r.counted))
                });
        // Let the interface see Names and report the viewport before admitting any listing.
        // Visible counts can proceed even if covers admitted in an earlier viewport are parked.
        let allow = |p: &Path| names_seen && (!visible_first || self.visible.contains(p));
        // Visible offers from all families use one distance-ordered window below. Leave the
        // ordinary sibling background pass enough credits once the visible work has settled.
        let background = if visible_first { 0 } else { COVER_WINDOW - self.restores.len() };
        let beside = self.beside.ticket.drain_with_cover_window(
            allow, if visible_first { usize::MAX } else { 3 }, background, |r| r,
        );
        let inside = self.inside.ticket.drain_with_cover_window(
            |p| self.inside.named && allow(p), if visible_first { usize::MAX } else { 3 }, 0, |r| r,
        );
        for result in beside {
            changed |= self.family_fact(true, result);
        }
        for result in inside {
            changed |= self.family_fact(false, result);
        }
        self.reveals.retain(|reveal| {
            let Some(listed) = reveal.listed() else { return true };
            if let Some(root) = listed.root { self.outline.limit_to_volume(&root); }
            match (listed.rows, reveal.branch.parent()) {
                (Ok(rows), Some(parent)) if self.outline.spread.contains_key(parent) => {
                    self.tree.names(&self.outline, parent.to_owned(), rows);
                }
                (Err(path), _) => {
                    if let Some(row) = self.tree.row_mut(&path) { row.unreadable(); }
                }
                _ => self.tree.rebuild(&self.outline),
            }
            changed = true;
            revealed = true;
            false
        });
        changed |= self.unfolded_names();
        changed |= self.ancestor_names();
        changed |= self.ancestor_details();
        changed |= self.restore_picture();
        self.changes.layout |= changed;
        self.changes.pressed |= pressed || revealed;
        changed || self.changes.facts.len() > named
    }

    fn family_fact(&mut self, beside: bool, result: Received) -> bool {
        let family = if beside { &mut self.beside } else { &mut self.inside };
        if !family.named {
            family.named = true;
            if let Some(root) = &family.ticket.volume_root {
                self.outline.limit_to_volume(root);
            }
            if let Fact::Unreadable(parent) = &result.fact {
                self.tree.children.remove(parent);
                self.tree.rebuild(&self.outline);
                if family.purpose == Purpose::Beside {
                    // Even when the parent denies enumeration, an exact lookup may supply the open row.
                    self.beside = Family::new(&self.service, Purpose::One, &self.outline.open, true);
                }
                self.detail(result);
                return true;
            }
        }
        if let Fact::Names(rows) = result.fact {
            match family.purpose {
                Purpose::One => {
                    self.tree.rebuild(&self.outline);
                    if let Some(folder) = rows.first() {
                        self.name(folder);
                    }
                }
                Purpose::Beside
                    if rows.is_empty() && family.ticket.volume_root.as_ref() == Some(&self.outline.open) =>
                {
                    // On macOS a mounted drive can have a lexical parent but no neighbours.
                    self.beside = Family::neighbours(&self.service, &self.outline);
                    self.tree.rebuild(&self.outline);
                }
                Purpose::Beside => {
                    if family.reusing {
                        family.ticket.reuse_completed(|folder, restorable| {
                            let path = &folder.path;
                            path != &self.outline.open
                                && !self.visible.contains(path)
                                && self.tree.positions.get(path).is_some_and(|&i| {
                                    let row = &self.tree.rows[i];
                                    row.readable
                                        && row.counted
                                        && row.cover.as_ref().is_some_and(|slot| match slot {
                                            Slot::Picture(picture) => {
                                                restorable || picture.pixels().is_some() || crate::folder_thumbs::has(path)
                                            }
                                            _ => true,
                                        })
                                })
                        });
                        family.reusing = false;
                    }
                    let parent = family.folder.parent().expect("Beside below a root");
                    self.tree.names(&self.outline, parent.to_owned(), rows.clone());
                    if !rows.iter().any(|r| r.path == self.outline.open) {
                        if let Some(row) = self.tree.row_mut(&self.outline.open) {
                            row.unreadable();
                        }
                    }
                }
                Purpose::Inside => self.tree.names(&self.outline, family.folder.clone(), rows),
            }
            return true;
        }
        self.fact(result)
    }

    fn name(&mut self, folder: &Folder) {
        if let Some(row) = self.tree.row_mut(&folder.path) {
            row.named(folder);
        }
    }

    /// One answer about one folder written to its row ([`Feeder::detail`]), and what it changed noted for the panel.
    /// A count, marks or a picture change that folder's own row's drawing and nothing else (a row's shape and height
    /// never follow from them: `folders_panel::shape`), so the folder is noted in [`Changes::facts`] and the layout
    /// stands. A folder that cannot be read any more changes what its row is. Returns whether the LAYOUT changed.
    fn fact(&mut self, result: Received) -> bool {
        let named = match &result.fact {
            Fact::Counts { folder, .. } | Fact::Marks { folder, .. } | Fact::Cover { folder, .. } => Some(folder.clone()),
            _ => None,
        };
        let changed = self.detail(result);
        match named {
            Some(folder) => {
                if changed {
                    self.changes.facts.push(folder);
                }
                false
            }
            None => changed,
        }
    }

    fn detail(&mut self, result: Received) -> bool {
        match result.fact {
            Fact::Unreadable(p) => {
                // A folder that cannot be read any more keeps no thumbnail.
                crate::folder_thumbs::forget(&p);
                let Some(row) = self.tree.row_mut(&p) else { return false };
                row.unreadable();
            }
            Fact::Counts { folder, counts } => {
                let Some(row) = self.tree.row_mut(&folder).filter(|r| r.readable) else { return false };
                if counts.photos > 0 && matches!(row.cover, Some(Slot::NoPhoto)) {
                    row.cover = None;
                }
                if counts.photos == 0 && matches!(row.cover, Some(Slot::Picture(_))) {
                    row.cover = None;
                    crate::folder_thumbs::forget(&folder);
                }
                row.counts(&counts);
                row.marks = None;
            }
            Fact::Marks { folder, marks } => {
                let Some(row) = self.tree.row_mut(&folder).filter(|r| r.readable) else { return false };
                row.marks = Some(marks);
            }
            Fact::Cover { folder, result: cover, .. } => {
                let Some(row) = self.tree.row_mut(&folder).filter(|r| r.readable) else { return false };
                // The panel's store holds the picture, in view or not and past the row, and the row a link to it; the
                // picture before it stays drawn until this one arrives.
                row.cover = Some(match cover {
                    crate::folder_facts::Cover::Picture(pixels) => Slot::kept(crate::folder_thumbs::put(&folder, pixels)),
                    other => {
                        crate::folder_thumbs::forget(&folder);
                        Slot::from_cover(other, std::sync::Weak::new(), false, result.cover_size)
                    }
                });
            }
            Fact::Names(_) | Fact::Entry(_) | Fact::PinMarksUnavailable(_) => return false,
        }
        true
    }

    fn ancestor_names(&mut self) -> bool {
        let mut changed = false;
        if let Some((lookup, mut ticket)) = self.lookup.take() {
            for answer in ticket.drain() {
                let boundary_changed =
                    ticket.volume_root.as_ref().is_some_and(|root| self.outline.limit_to_volume(root));
                match (answer.fact, &lookup) {
                    (Fact::Names(rows), Lookup::Beside(path)) => {
                        if let Some(parent) = path.parent().filter(|p| p.starts_with(&self.outline.top)) {
                            self.tree.names(&self.outline, parent.to_owned(), rows);
                        } else {
                            self.tree.rebuild(&self.outline);
                        }
                    }
                    (Fact::Names(rows), Lookup::One(_)) => {
                        if boundary_changed {
                            self.tree.rebuild(&self.outline);
                        }
                        if let Some(folder) = rows.first() {
                            self.name(folder);
                        }
                    }
                    (Fact::Unreadable(p), _) => {
                        if let Some(row) = self.tree.row_mut(&p) {
                            row.unreadable();
                        }
                    }
                    _ => {}
                }
                changed = true;
            }
            if ticket.pending() {
                self.lookup = Some((lookup, ticket));
                return changed;
            }
            self.looked_up.insert(lookup);
        }
        if self.beside.named {
            if let Some(lookup) = self.next_lookup() {
                let ticket = self.service.names_only(lookup.request());
                self.lookup = Some((lookup, ticket));
            }
        }
        changed
    }

    fn ancestor_details(&mut self) -> bool {
        let mut changed = false;
        if let Some((rows, mut ticket)) = self.visible_details.take() {
            for result in ticket.drain_with_cover_window(|_| true, usize::MAX, 0, |r| r) {
                let path = match &result.fact {
                    Fact::Counts { folder, .. } | Fact::Marks { folder, .. } | Fact::Cover { folder, .. } | Fact::Unreadable(folder) => {
                        folder
                    }
                    _ => continue,
                };
                if !self.beside.contains(path) && !self.inside.contains(path) {
                    changed |= self.fact(result);
                }
            }
            if ticket.pending() {
                self.visible_details = Some((rows, ticket));
                return changed;
            }
        }
        let rows: Arc<[Folder]> = self
            .visible_upper()
            .take(3)
            .map(|r| Folder {
                name: r.name.clone(),
                path: r.path.clone(),
                own: r.own,
                readable: r.readable,
                cloud: r.cloud,
            })
            .collect();
        if !rows.is_empty() {
            let ticket = self.service.listed_rows(rows.clone(), true);
            self.visible_details = Some((rows, ticket));
        }
        changed
    }

    fn restore_picture(&mut self) -> bool {
        let mut changed = false;
        let mut active = std::mem::take(&mut self.restores);
        active.retain_mut(|(path, ticket)| {
            for result in ticket.drain_rows(|_| true, 1, |r| r) {
                changed |= self.fact(result);
            }
            if ticket.pending() { return true; }
            self.beside.ticket.finish_visible_cover(path, ticket);
            false
        });
        self.restores = active;
        // Siblings and visible children/revealed rows share the tree's eight admission credits.
        // A cancelled row retains its credit until the worker has acknowledged its cancellation.
        let room = COVER_WINDOW - self.beside.ticket.covers_in_flight() - self.restores.len();
        let paths: Vec<_> = self.missing_pictures().take(room).cloned().collect();
        for path in paths {
            let retry = self.retry_on_return.remove(&path);
            let ticket = self.beside.ticket.visible_cover(&path, true)
                .or_else(|| self.inside.ticket.visible_cover(&path, false))
                .or_else(|| self.visible_details.as_mut()?.1.visible_cover(&path, false))
                .or_else(|| {
                    if retry { return None; }
                    self.beside.ticket.restore_visible_cover(&path)
                })
                .unwrap_or_else(|| self.service.listed_cover(path.clone()));
            self.restores.push((path, ticket));
        }
        changed
    }
}

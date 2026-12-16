//! Folder-name search owned by one opening of the Folders panel.
mod details;
mod form;
mod matching;
mod walk;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};

use crate::folder_facts::{Cover, Marks};
use crate::folder_facts::{Folder, FolderFacts, Own, ProbeResult, SearchProbe};
use crate::pinned_folders::screen::State as Pins;
use crate::pinned_folders::PinRule;
use crate::row_menu::same_folder;
use details::Details;
pub(crate) use form::canonical_path;
use matching::{whole_path, Index, Snapshot};
use walk::{folder_key, Arrival, NamesWalk};

#[derive(Clone)]
struct Root {
    path: PathBuf,
    recursive: bool,
}

impl Root {
    fn subtree(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            recursive: true,
        }
    }

    fn includes(&self, key: &Path) -> bool {
        key == self.path || (self.recursive && key.starts_with(&self.path))
    }
}

/// One folder as discovered, before the viewport asks for marks and a thumbnail.
#[derive(Clone)]
struct Item {
    folder: Folder,
    away: bool,
    counts: Option<(usize, usize, bool)>,
}

impl Item {
    fn named(path: PathBuf) -> Self {
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        Self {
            folder: Folder {
                name,
                path,
                readable: false,
                cloud: false,
                own: Own::Ordinary,
            },
            away: false,
            counts: None,
        }
    }

    fn from_probe(path: PathBuf, result: ProbeResult) -> Self {
        match result {
            ProbeResult::Found(folder) => Self {
                away: !folder.readable && !folder.cloud,
                folder,
                counts: None,
            },
            _ => Self {
                away: true,
                ..Self::named(path)
            },
        }
    }

    fn from_walk(row: walk::Folder) -> Self {
        use falcon_decode::dir_class::Tags;
        let mut item = Self::named(row.path);
        item.folder.own = if row.tags.contains(Tags::PICKS) {
            Own::Picks
        } else if row.tags.contains(Tags::REJECTED) && item.folder.name.eq_ignore_ascii_case("Rejected") {
            Own::Rejected
        } else if row.tags.contains(Tags::EXPORT) {
            Own::Export
        } else {
            Own::Ordinary
        };
        match row.state {
            walk::State::Complete {
                photos,
                subfolders,
                all_online_only,
            } => {
                item.folder.readable = true;
                item.counts = Some((photos, subfolders, all_online_only));
            }
            walk::State::InTheCloud => item.folder.cloud = true,
            walk::State::NotAnswering => item.away = true,
            walk::State::Unavailable | walk::State::Passed => (),
        }
        item
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum View {
    Tree,
    Pinned,
    Results { still_looking: bool },
    NothingFound { text: String },
}

/// The rows on screen can still belong to the previous edit while its replacement is pending.
#[derive(Default)]
enum Displayed {
    #[default]
    Empty,
    Pins,
    Matches(Arc<Snapshot>),
    Pasted(Item),
}

/// Plain row data. Emphasis is a half-open range of original name characters.
#[allow(dead_code, reason = "Data consumed by the separate panel interface build")]
pub(crate) struct ResultRow {
    pub(crate) folder: Folder,
    pub(crate) parent: String,
    pub(crate) emphasis: Option<Range<usize>>,
    pub(crate) is_open: bool,
    pub(crate) not_connected: bool,
    pub(crate) photos: Option<usize>,
    pub(crate) folders: Option<usize>,
    pub(crate) photos_all_online_only: bool,
    pub(crate) marks: Option<Marks>,
    pub(crate) cover: Option<Cover>,
    /// The folder is one of the pinned folders (its row's pin button shows the pinned state).
    pub(crate) pinned: bool,
}

/// Roots are few (the tree's reach plus the pins). Only the matching worker keeps the full catalogue.
#[derive(Default)]
pub(crate) struct Search {
    pub(crate) active: bool,
    pub(crate) text: String,
    started: bool,
    returned: bool,
    refresh_pins: bool,
    pin_reply: Option<mpsc::Receiver<Vec<PathBuf>>>,
    pins: Vec<PathBuf>,
    pin_rule: PinRule,
    seen_pins: Option<u64>,
    viewport_dirty: bool,
    open: Option<PathBuf>,
    reach: Option<PathBuf>,
    awaiting_reach: bool,
    checked: HashSet<PathBuf>,
    // The drives' notice last seen (`roll_volumes::pin_notice`); None before the first tick.
    volume_notice: Option<u64>,
    entries: HashMap<PathBuf, Item>,
    probes: Vec<SearchProbe>,
    walk: Option<NamesWalk>,
    queued: HashSet<PathBuf>,
    scope: Vec<Root>,
    walking: usize,
    index: Option<Index>,
    changed_query: bool,
    displayed: Displayed,
    awaiting_first_list: bool,
    highlighted: Option<usize>,
    keep_highlight: Option<PathBuf>,
    paste: Option<PathBuf>,
    paste_request: Option<SearchProbe>,
    paste_needed: bool,
    details: Option<Details>,
    visible: Range<usize>,
}

impl Search {
    #[cfg(test)]
    pub(crate) fn walk_started_for_test(&self) -> bool {
        self.walk.is_some()
    }

    pub(crate) fn window_returned(&mut self) {
        self.returned = true;
    }

    pub(crate) fn activate(&mut self) {
        if self.active {
            return;
        }
        self.active = true;
        self.started = true;
        self.refresh_pins = true;
        self.changed_query = true;
        if self.shows_pins() {
            self.select_first();
        }
    }

    fn clear_catalogue(&mut self) {
        self.walk = None;
        self.index = None;
        self.walking = 0;
        self.queued.clear();
        self.checked.clear();
        self.probes.clear();
        self.entries.clear();
        self.viewport_dirty = true;
        if !self.awaiting_first_list && matches!(self.displayed, Displayed::Matches(_)) {
            self.displayed = Displayed::Empty;
        }
        self.changed_query = true;
    }

    pub(crate) fn rest(&mut self) {
        self.active = false;
        if self.text.trim().is_empty() && self.open.is_some() {
            self.remember(None);
            self.hide_details();
        }
    }

    pub(crate) fn edit(&mut self, text: String) {
        if !self.started {
            self.activate();
        }
        if text == self.text {
            return;
        }
        if self.shows_pins() {
            self.displayed = Displayed::Pins;
        }
        self.paste = whole_path(&text);
        self.paste_request = None;
        self.paste_needed = self.paste.is_some();
        self.text = text;
        self.changed_query = true;
        self.awaiting_first_list = !self.text.trim().is_empty();
        if !self.awaiting_first_list {
            self.displayed = Displayed::Empty;
            self.remember(None);
            self.select_first();
            self.viewport_dirty = true;
        }
    }

    pub(crate) fn cancel(&mut self) {
        self.active = false;
        self.text.clear();
        self.paste = None;
        self.paste_request = None;
        self.paste_needed = false;
        self.changed_query = self.index.is_some();
        self.displayed = Displayed::Empty;
        self.awaiting_first_list = false;
        self.remember(None);
        self.hide_details();
        self.select_first();
    }

    pub(crate) fn started(&self) -> bool {
        self.started
    }

    fn hide_details(&mut self) {
        self.visible = 0..0;
        if let Some(d) = self.details.as_mut() {
            d.set_visible([]);
        }
    }

    fn shows_pins(&self) -> bool {
        self.text.trim().is_empty() && (self.active || self.open.is_none())
    }

    pub(crate) fn view(&self) -> View {
        if self.text.trim().is_empty() {
            return if self.shows_pins() { View::Pinned } else { View::Tree };
        }
        let still_looking = if self.paste.is_some() {
            self.paste_needed || self.paste_request.as_ref().is_some_and(SearchProbe::pending)
        } else {
            self.looking()
        };
        if self.total() == 0 && !still_looking {
            View::NothingFound {
                text: self.text.clone(),
            }
        } else {
            View::Results { still_looking }
        }
    }

    fn looking(&self) -> bool {
        self.changed_query
            || self.refresh_pins
            || self.pin_reply.is_some()
            || self.awaiting_reach
            || self.probes.iter().any(SearchProbe::pending)
            || self.walking != 0
            || self.index.as_ref().is_some_and(Index::pending)
    }

    pub(crate) fn pending(&self) -> bool {
        (self.started && self.looking())
            || self.probes.iter().any(SearchProbe::pending)
            || self.paste_needed
            || self.paste_request.as_ref().is_some_and(SearchProbe::pending)
            || self.details.as_ref().is_some_and(Details::pending)
    }

    /// The rows the list holds. With nothing typed they are the pinned folders: the list "Pinned" while the field is
    /// active or no folder is open, and under the tree otherwise (the panel's pinned list; [`View::Tree`]).
    fn displayed(&self) -> &Displayed {
        if self.text.trim().is_empty() {
            &Displayed::Pins
        } else {
            &self.displayed
        }
    }

    fn publish(&mut self, list: Displayed) {
        if std::mem::take(&mut self.awaiting_first_list) {
            self.keep_highlight = None;
        }
        self.displayed = list;
        self.viewport_dirty = true;
    }

    pub(crate) fn total(&self) -> usize {
        match self.displayed() {
            Displayed::Empty => 0,
            Displayed::Pins => self.pins.len(),
            Displayed::Matches(hits) => hits.len(),
            Displayed::Pasted(_) => 1,
        }
    }

    fn item(&self, index: usize) -> Option<(Item, Option<Range<usize>>)> {
        match self.displayed() {
            Displayed::Empty => None,
            Displayed::Pins => {
                let path = self.pins.get(index)?;
                let item = self
                    .entries
                    .get(&folder_key(path))
                    .cloned()
                    .unwrap_or_else(|| Item::named(path.clone()));
                Some((item, None))
            }
            Displayed::Pasted(item) => (index == 0).then(|| (item.clone(), None)),
            Displayed::Matches(hits) => {
                let hit = hits.get(index)?;
                Some(((*hit.item).clone(), Some(hit.emphasis.clone())))
            }
        }
    }

    fn remember(&mut self, index: Option<usize>) {
        self.highlighted = index;
        self.keep_highlight = index.and_then(|i| self.item(i)).map(|(item, _)| item.folder.path);
    }

    fn select_first(&mut self) {
        let existing = self.keep_highlight.as_deref().and_then(|p| match self.displayed() {
            Displayed::Empty => None,
            Displayed::Pins => self.pin_rule.position(&self.pins, p),
            Displayed::Pasted(item) => same_folder(&item.folder.path, p).then_some(0),
            Displayed::Matches(hits) => hits.position(p),
        });
        self.remember(existing.or_else(|| (self.total() > 0).then_some(0)));
    }

    pub(crate) fn highlighted(&self) -> Option<usize> {
        self.highlighted
    }

    pub(crate) fn step(&mut self, delta: isize) {
        if self.total() == 0 {
            return;
        }
        let next = self
            .highlighted
            .unwrap_or(0)
            .saturating_add_signed(delta)
            .min(self.total() - 1);
        self.remember(Some(next));
    }

    pub(crate) fn choose(&mut self, index: Option<usize>) -> Option<PathBuf> {
        use falcon_decode::dir_class::can_open_cloud_folder;
        if index.is_none() && self.awaiting_first_list {
            return None;
        }
        let (item, _) = self.item(index.or(self.highlighted)?)?;
        let unreadable = self
            .details
            .as_ref()
            .and_then(|d| d.get(&item.folder.path))
            .is_some_and(|f| f.failed);
        if item.away
            || !(item.folder.readable || item.folder.cloud && can_open_cloud_folder(crate::folder_opening::open_platform()))
            || unreadable
            || self.open.as_deref().is_some_and(|p| same_folder(p, &item.folder.path))
        {
            return None;
        }
        self.cancel();
        Some(item.folder.path)
    }

    /// The open folder, told ahead of the next tick by a panel that makes its tree in a press's own handler
    /// (`folders_panel::opened`): from here [`Search::view`] says that the tree shows, as it does after a tick with
    /// this folder. The tick's own scope follows as always ([`Search::set_scope`]).
    pub(crate) fn open_on(&mut self, open: &Path) {
        if self.open.as_deref() != Some(open) {
            self.viewport_dirty = true;
            self.open = Some(open.to_owned());
            self.changed_query = self.started;
        }
    }

    fn set_scope(&mut self, open: Option<&Path>, reach: Option<&Path>) {
        let reach_changed = !self.awaiting_reach && self.reach.as_deref() != reach;
        if reach_changed {
            if let (Some(old), Some(new)) = (self.reach.as_deref(), reach) {
                if !walk::contains(old, new) && !walk::contains(new, old) {
                    self.clear_catalogue();
                }
            }
            self.reach = reach.map(Path::to_owned);
        }
        if reach_changed || self.open.as_deref() != open {
            self.viewport_dirty = true;
            self.open = open.map(Path::to_owned);
            self.changed_query = self.started;
        }
    }

    /// Both matching and traversal take their scope here. A nonrecursive root can match only itself.
    fn roots(&self) -> Vec<Root> {
        const SEARCH_INSIDE_PINS: bool = true;
        self.reach
            .iter()
            .map(|p| Root::subtree(p.clone()))
            .chain(self.pins.iter().map(|p| Root {
                path: p.clone(),
                recursive: SEARCH_INSIDE_PINS,
            }))
            .collect()
    }

    fn update_pins(&mut self, paths: &[PathBuf]) {
        if self.pins != paths {
            self.viewport_dirty = true;
            self.pins = paths.to_vec();
            self.changed_query = self.started;
            self.select_first();
        }
    }

    /// A DRIVE OR CARD PLUGGED IN OR PULLED OUT (the owner, 1 December 2026: a pinned folder first seen as "not
    /// connected" in the Folders panel stayed so after its drive came back, until the panel was opened again): the
    /// same signal the start screen's pinned cards recheck on (`roll_volumes::pin_notice`: the Windows device message,
    /// the Mac's mount observer). Each root was probed once (`checked`); on the signal the pinned folders are probed
    /// again, so a row turns connected or "not connected" while the panel shows, keeping its old answer until the new
    /// one arrives. A started search drops its catalogue as a return to the window does, so a drive that came back is
    /// walked again.
    fn volumes_changed(&mut self) {
        let notice = crate::roll_volumes::pin_notice();
        if self.volume_notice.replace(notice).is_some_and(|seen| seen != notice) {
            if self.started {
                self.clear_catalogue();
            } else {
                for pin in &self.pins {
                    self.checked.remove(&folder_key(pin));
                }
                self.viewport_dirty = true;
            }
        }
    }

    fn check_roots(&mut self, facts: &FolderFacts) {
        let mut new = Vec::new();
        let pins = if self.started {
            &self.pins[..]
        } else {
            self.pins
                .get(self.visible.start..self.visible.end.min(self.pins.len()))
                .unwrap_or_default()
        };
        for path in self.reach.iter().filter(|_| self.started).chain(pins) {
            if self.checked.insert(folder_key(path)) {
                new.push(path.clone());
            }
        }
        if !new.is_empty() {
            self.probes.push(facts.search_probe(new));
        }
    }

    fn collect_roots(&mut self) -> Vec<Item> {
        let mut rows = Vec::new();
        for probe in &mut self.probes {
            for (path, result) in probe.drain() {
                let item = Item::from_probe(path.clone(), result);
                self.entries.insert(folder_key(&path), item.clone());
                rows.push(item);
            }
        }
        self.probes.retain(SearchProbe::pending);
        rows
    }

    fn walk_roots(&mut self) {
        let Some(walk) = self.walk.as_ref() else { return };
        for root in &self.scope {
            if !root.recursive {
                continue;
            }
            let path = &root.path;
            let key = folder_key(path);
            if self
                .entries
                .get(&key)
                .is_some_and(|i| i.folder.readable && !i.folder.cloud)
                && self.queued.insert(key)
                && walk.add(path.clone(), self.open.as_deref().and_then(Path::parent))
            {
                self.walking += 1;
            }
        }
    }

    fn collect_walk(&mut self, rows: &mut Vec<Item>) {
        let Some(walk) = &self.walk else { return };
        // Bound UI work even when a fast drive has already delivered the entire catalogue.
        for _ in 0..256 {
            match walk.try_recv() {
                Ok(Arrival::Row(row)) => rows.push(Item::from_walk(row)),
                Ok(Arrival::FinishedRoot) => self.walking -= 1,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.walking = 0;
                    break;
                }
            }
        }
    }

    fn tick_paste(&mut self, facts: &FolderFacts) {
        if std::mem::take(&mut self.paste_needed) {
            self.paste_request = self.paste.clone().map(|p| facts.paste_probe(p));
        }
        let Some(probe) = &mut self.paste_request else { return };
        let answer = probe.drain().into_iter().next(); // A whole path has exactly one probe.
        if !probe.pending() {
            self.paste_request = None;
        }
        if let Some((path, result)) = answer {
            self.publish(match result {
                ProbeResult::Missing => Displayed::Empty,
                result => Displayed::Pasted(Item::from_probe(path, result)),
            });
        }
    }

    pub(crate) fn tick(&mut self, facts: &FolderFacts, open: Option<&Path>, reach: Option<&Path>, pins: Option<&Pins>) {
        self.awaiting_reach = self.started && open.is_some() && reach.is_none();
        self.set_scope(open, reach);

        if let Some(pins) = pins {
            if self.seen_pins != Some(pins.paths_revision()) {
                self.seen_pins = Some(pins.paths_revision());
                self.update_pins(pins.paths());
            }
        }
        if std::mem::take(&mut self.refresh_pins) {
            if self.returned {
                self.clear_catalogue();
                self.paste_needed = self.paste.is_some();
                self.paste_request = None;
                if !self.awaiting_first_list && matches!(self.displayed, Displayed::Pasted(_)) {
                    self.displayed = Displayed::Empty;
                }
            }
            self.returned = false;

            if let Some(pins) = pins {
                self.update_pins(pins.paths());
            }
            self.pin_reply = pins.and_then(Pins::fresh_paths);
        }
        if let Some(reply) = &self.pin_reply {
            match reply.try_recv() {
                Ok(paths) => {
                    self.pin_reply = None;
                    self.update_pins(&paths);
                }
                Err(mpsc::TryRecvError::Disconnected) => self.pin_reply = None,
                Err(mpsc::TryRecvError::Empty) => (),
            }
        }
        self.volumes_changed();
        self.check_roots(facts);
        let mut rows = self.collect_roots();
        self.viewport_dirty |= !rows.is_empty();
        if self.started {
            if self.index.is_none() {
                self.index = Some(Index::new());
                self.walk = Some(NamesWalk::new());
                rows = self.entries.values().cloned().collect();
            }
            if self.changed_query {
                self.scope = self.roots();
            }
            if self.changed_query || !rows.is_empty() {
                self.walk_roots();
            }
            self.collect_walk(&mut rows);
            let roots = self.changed_query.then(|| self.scope.clone());
            let index = self.index.as_mut().expect("started search has a catalogue");
            if let Some(roots) = roots {
                index.configure(
                    if self.paste.is_some() { "" } else { &self.text },
                    self.open.as_deref(),
                    roots,
                );
                self.changed_query = false;
            }
            if !rows.is_empty() {
                index.add(rows);
            }
            if let Some(hits) = index.poll() {
                if self.paste.is_none() && !self.text.trim().is_empty() {
                    self.publish(Displayed::Matches(hits));
                }
            }
            self.tick_paste(facts);
        }
        if self.viewport_dirty {
            self.select_first();
            if !self.visible.is_empty() {
                self.update_visible(facts);
            }
            self.viewport_dirty = false;
        }
        if let Some(details) = &mut self.details {
            details.tick();
        }
    }

    fn update_visible(&mut self, facts: &FolderFacts) {
        let end = self.visible.end.min(self.total());
        let rows: Vec<_> = (self.visible.start..end)
            .filter_map(|i| self.item(i))
            .map(|(i, _)| i.folder)
            .collect();
        self.details
            .get_or_insert_with(|| Details::new(facts))
            .set_visible(rows);
    }

    pub(crate) fn rows(&mut self, facts: &FolderFacts, range: Range<usize>) -> Vec<ResultRow> {
        if self.visible != range || self.viewport_dirty {
            self.visible = range.clone();
            self.update_visible(facts);
        }
        (range.start..range.end.min(self.total()))
            .filter_map(|index| {
                let (item, emphasis) = self.item(index)?;
                let mut folder = item.folder;
                let parent = folder
                    .path
                    .parent()
                    .map_or_else(String::new, |p| p.display().to_string());
                let is_open = self.open.as_deref().is_some_and(|p| same_folder(p, &folder.path));
                let facts = self.details.as_ref().and_then(|d| d.get(&folder.path));
                let photos = facts.as_ref().and_then(|f| f.photos).or(item.counts.map(|c| c.0));
                let folders = facts.as_ref().and_then(|f| f.folders).or(item.counts.map(|c| c.1));
                let photos_all_online_only = facts
                    .as_ref()
                    .filter(|f| f.photos.is_some())
                    .map_or_else(|| item.counts.is_some_and(|c| c.2), |f| f.photos_all_online_only);
                let failed = facts.as_ref().is_some_and(|f| f.failed);
                let pinned = self.pin_rule.position(&self.pins, &folder.path).is_some();
                let not_connected = item.away
                    || (failed
                        && (matches!(self.displayed(), Displayed::Pasted(_))
                            || pinned));
                folder.readable &= !failed;
                let (marks, cover) = facts.map_or((None, None), |f| (f.marks, f.cover));
                Some(ResultRow {
                    folder,
                    parent,
                    is_open,
                    emphasis,
                    not_connected,
                    marks,
                    cover,
                    pinned,
                    photos,
                    folders,
                    photos_all_online_only,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn settle(search: &mut Search, facts: &FolderFacts) {
        let until = Instant::now() + Duration::from_secs(12);
        loop {
            search.tick(facts, None, None, None);
            if !search.pending() {
                return;
            }
            assert!(Instant::now() < until, "generated folder search did not settle");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    // FALSIFIER: compare the stored path bytes under the Mac rule.
    #[test]
    fn search_marks_the_pinned_accent_spelling_using_the_platform_rule() {
        let facts = FolderFacts::for_test();
        let root = Path::new("generated");
        let mut search = Search::default();
        search.edit("caf".into());
        search.tick(&facts, None, None, None);
        let index = search.index.as_mut().unwrap();
        index.configure("caf", None, vec![Root::subtree(root)]);
        let [separate, plain, different_case] =
            ["Cafe\u{301}", "Cafe", "CAF\u{C9}"].map(|name| root.join(name));
        index.add([&separate, &plain, &different_case].map(|path| Item::named(path.clone())).into());
        settle(&mut search, &facts);
        search.pins = vec![root.join("Caf\u{E9}")];
        for (rule, expected) in [(PinRule::Windows, &different_case), (PinRule::Mac, &separate)] {
            search.pin_rule = rule;
            let rows = search.rows(&facts, 0..3);
            assert_eq!(rows.len(), 3);
            assert_eq!(
                rows.iter().filter(|row| row.pinned).map(|row| &row.folder.path).collect::<Vec<_>>(),
                [expected],
            );
        }
    }

    // FALSIFIER: compare the stored path bytes when finding the pin's place under the Mac rule.
    #[test]
    fn the_pinned_list_keeps_the_highlight_when_the_accent_spelling_changes() {
        let mut search = Search {
            pins: vec!["generated/First".into(), "generated/Caf\u{E9}".into()],
            ..Search::default()
        };
        for (rule, expected) in [(PinRule::Windows, 0), (PinRule::Mac, 1)] {
            search.pin_rule = rule;
            search.keep_highlight = Some("generated/Cafe\u{301}".into());
            search.select_first();
            assert_eq!(search.highlighted(), Some(expected));
        }
    }

    #[cfg(windows)]
    #[test]
    fn typed_cloud_folder_waits_for_confirmation() {
        let scratch = crate::folder_opening::cloud_fixture();
        let path = scratch.root.join("shown");
        let facts = FolderFacts::for_test();
        let mut search = Search::default();
        search.edit(path.display().to_string());
        settle(&mut search, &facts);
        let row = search.rows(&facts, 0..1).pop().unwrap();
        assert!(row.folder.cloud && !row.folder.readable);
        assert_eq!(falcon_decode::walk::guard_entries_under(&scratch.root), 0);
        assert_eq!(search.choose(None), Some(path));
    }

    fn cloud_result() -> (Search, PathBuf) {
        let facts = FolderFacts::for_test();
        let root = PathBuf::from("generated");
        let path = root.join("cloud");
        let mut search = Search::default();
        search.edit("cloud".into());
        search.tick(&facts, None, None, None);
        let index = search.index.as_mut().unwrap();
        index.configure("cloud", None, vec![Root::subtree(root)]);
        index.add(vec![Item::from_walk(walk::Folder {
            path: path.clone(),
            tags: Default::default(),
            state: walk::State::InTheCloud,
        })]);
        settle(&mut search, &facts);
        let row = search.rows(&facts, 0..1).pop().unwrap();
        assert_eq!(row.folder.path, path);
        assert!(row.folder.cloud && !row.folder.readable);
        (search, path)
    }

    #[test]
    fn disabled_cloud_folder_keeps_the_search_open() {
        let (mut search, _) = cloud_result();
        crate::folder_opening::OPEN_PLATFORM.set(falcon_decode::dir_class::Platform::OtherUnix);
        assert!(search.choose(Some(0)).is_none());
        assert!(search.choose(None).is_none());
        assert_eq!(search.text, "cloud");
    }

    #[test]
    fn cloud_folder_click_opens_the_search_result() {
        let (mut search, path) = cloud_result();
        assert_eq!(search.choose(Some(0)), Some(path));
    }

    #[test]
    fn cloud_folder_enter_opens_the_search_result() {
        let (mut search, path) = cloud_result();
        assert_eq!(search.choose(None), Some(path));
    }

    #[test]
    fn arriving_names_keep_the_keyboard_path_and_only_finished_walks_can_report_nothing_found() {
        let root = PathBuf::from("generated");
        let mut search = Search::default();
        let facts = FolderFacts::for_test();
        search.activate();
        search.edit("test".into());
        search.tick(&facts, None, None, None);
        let index = search.index.as_mut().unwrap();
        index.configure("test", None, vec![Root::subtree(root.clone())]);
        index.add(["test2", "test3"].map(|n| Item::named(root.join(n))).into());
        settle(&mut search, &facts);
        search.step(1);
        assert_eq!(search.highlighted(), Some(1));
        search
            .index
            .as_mut()
            .unwrap()
            .add(vec![Item::named(root.join("test1"))]);
        settle(&mut search, &facts);
        assert_eq!(search.highlighted(), Some(2));
        assert_eq!(search.item(2).unwrap().0.folder.path, root.join("test3"));

        search.edit("absent".into());
        search.walking = 1; // A root has been admitted but has not posted FinishedRoot.
        search.tick(&facts, None, None, None);
        assert_eq!(search.view(), View::Results { still_looking: true });
        search.walking = 0;
        settle(&mut search, &facts);
        assert_eq!(search.view(), View::NothingFound { text: "absent".into() });
        search.edit("test".into());
        search
            .index
            .as_mut()
            .unwrap()
            .configure("test", None, vec![Root::subtree(root)]);
        search.changed_query = false;
        settle(&mut search, &facts);
        assert_eq!(search.highlighted(), Some(0));
    }
}

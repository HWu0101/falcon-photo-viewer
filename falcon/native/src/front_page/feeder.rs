use super::{Card, Kind, Page, Slot};
use crate::folder_facts::{Cover, CoverSize, Fact, Folder, FolderFacts, Marks, Own, Purpose, Received, Request, Ticket};
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

/// Three listings per batch. Off-screen cards also cap the first-cover pipeline at three.
const BATCH: usize = 3;
const SHARP_AFTER: Duration = Duration::from_secs(1);

struct Branch {
    block: Option<usize>,
    rows: Arc<[Folder]>,
    next: usize,
    end: usize,
}

struct Batch {
    ticket: Ticket,
    card: usize,
    block: Option<usize>,
    rows: Arc<[Folder]>,
    start: usize,
}

pub struct Feeder {
    service: FolderFacts,
    cards: Ticket,
    pinned: bool,
    /// The cards on the page are known already (`reopen`): the next names carry them across by path, and fresh facts
    /// overwrite them in place.
    carry: bool,
    page: Page,
    positions: HashMap<PathBuf, usize>,
    on_screen: Vec<PathBuf>,
    visible_since: HashMap<PathBuf, Instant>,
    follow_up: Option<(usize, CoverSize, Ticket)>,
    // A cursor over names from Counts for each unfinished parent, indexed by card.
    branches: Vec<VecDeque<Branch>>,
    ready: BTreeSet<usize>,
    active: Option<Batch>,
}

impl Feeder {
    pub fn open(service: &FolderFacts, folder: PathBuf) -> Self {
        let cards = service.request(Request { covers: 3, ..Request::new(Purpose::Inside, folder.clone()) });
        Self::from_ticket(service, folder, cards, false)
    }

    pub fn pinned(service: &FolderFacts, paths: Vec<PathBuf>) -> Self {
        Self::from_ticket(service, PathBuf::new(), service.pinned(paths), true)
    }

    pub(crate) fn replace_pins(&mut self, paths: Vec<PathBuf>) {
        self.cards.replace_pinned_keeping_sources(paths, |path, restorable| {
            let Some(&i) = self.positions.get(path) else { return false };
            let card = &self.page.cards[i];
            card.available()
                && card.counted
                && card.covers.iter().all(|slot| match slot {
                    None => false,
                    Some(Slot::Picture(_)) => restorable,
                    Some(_) => true,
                })
                && !self.ready.contains(&i)
                && self.active.as_ref().is_none_or(|batch| batch.card != i)
        });
        self.cards.reprioritise(&self.on_screen);
        // Their card indices belong to the old order. Incomplete cards can resume from fresh facts.
        self.active = None;
        self.branches.clear();
        self.ready.clear();
        self.follow_up = None;
    }

    pub(crate) fn recheck_pins(&mut self) {
        self.cards.recheck_pins();
    }

    pub(crate) fn refresh_pins(&mut self) {
        self.cards.refresh_pin_details();
    }

    /// Asks again for the same folder on Back or activation: the cards keep what
    /// they show until the new facts replace them in place, a folder gone leaves, a new folder's card appears. Folders
    /// that did not change answer from the service's keep without a listing.
    pub(crate) fn reopen(&mut self) {
        let mut cards = self.service.request(Request { covers: 3, ..Request::new(Purpose::Inside, self.page.folder.clone()) });
        cards.keep_cover_sources();
        self.cards = cards;
        self.carry = true;
        self.cards.reprioritise(&self.on_screen);
        // Their work belongs to the old request; the new one starts it again from fresh facts.
        self.active = None;
        self.branches.clear();
        self.ready.clear();
        self.follow_up = None;
    }

    fn from_ticket(service: &FolderFacts, folder: PathBuf, mut cards: Ticket, pinned: bool) -> Self {
        cards.keep_cover_sources();
        Self {
            service: service.clone(),
            cards,
            pinned,
            carry: false,
            page: Page::new(folder),
            positions: HashMap::new(),
            on_screen: Vec::new(),
            visible_since: HashMap::new(),
            follow_up: None,
            branches: Vec::new(),
            ready: BTreeSet::new(),
            active: None,
        }
    }

    /// Full card paths, in viewport order. May be called before the first Names arrives.
    pub fn set_on_screen(&mut self, paths: &[PathBuf]) {
        if self.on_screen == paths {
            return;
        }
        self.on_screen = paths.to_vec();
        let now = Instant::now();
        let next: HashMap<_, _> = paths
            .iter()
            .map(|path| (path.clone(), self.visible_since.get(path).copied().unwrap_or(now)))
            .collect();
        for path in self.visible_since.keys().filter(|p| !next.contains_key(*p)) {
            if let Some(&i) = self.positions.get(path) {
                self.page.cards[i].show_covers(false);
            }
        }
        for path in next.keys().filter(|p| !self.visible_since.contains_key(*p)) {
            if let Some(&i) = self.positions.get(path) {
                self.page.cards[i].show_covers(true);
            }
        }
        self.visible_since = next;
        if self
            .follow_up
            .as_ref()
            .is_some_and(|(i, _, _)| !self.visible_since.contains_key(&self.page.cards[*i].path))
        {
            self.follow_up = None;
        }
        self.cards.reprioritise(paths);
    }

    pub fn model(&self) -> &Page {
        &self.page
    }

    #[cfg(test)]
    pub(crate) fn ticket_id(&self) -> crate::folder_facts::TicketId {
        self.cards.id()
    }

    pub fn pending(&self) -> bool {
        self.cards.pending()
            || self.active.is_some()
            || !self.ready.is_empty()
            || self.follow_up.is_some()
            || self.next_covers(None).is_some()
    }

    fn visible_complete(&self) -> bool {
        self.on_screen.iter().filter_map(|p| self.positions.get(p)).all(|&i| {
            let card = &self.page.cards[i];
            (card.availability_known && !card.readable)
                || self.cards.pin_probe_is_slow(&card.path)
                || (card.counted
                    && card.covers.iter().all(|s| match s {
                        None => false,
                        Some(Slot::Picture(p)) => p.visible.is_some(),
                        Some(_) => true,
                    })
                    && !self.ready.contains(&i)
                    && self.active.as_ref().is_none_or(|b| b.card != i))
        })
    }

    pub fn tick(&mut self) -> bool {
        self.tick_changed(|_| ())
    }

    /// Also identify rows changed in place, so an interface model need only replace those rows.
    pub(crate) fn tick_changed(&mut self, mut notify: impl FnMut(usize)) -> bool {
        let mut changed = false;
        // Return the first Names to the surface before admitting any row. It can now tell
        // us which part of the naturally ordered list it is drawing.
        let known = !self.cards.names_pending() && !self.page.cards.is_empty();
        let background = self.visible_complete();
        let outstanding = if background { BATCH } else { usize::MAX };
        let answers = self.cards.drain_rows(
            |path| known && (background || self.visible_since.contains_key(path)),
            outstanding,
            |r| r,
        );
        for answer in answers {
            changed |= self.card_fact(answer, &mut notify);
        }
        if let Some(mut batch) = self.active.take() {
            for answer in batch.ticket.drain() {
                if self.descendant_fact(&batch, answer.fact) {
                    changed = true;
                    notify(batch.card);
                }
            }
            if batch.ticket.pending() {
                self.active = Some(batch);
            }
        }
        if self.active.is_none() {
            let next = self
                .on_screen
                .iter()
                .filter_map(|p| self.positions.get(p))
                .find(|i| self.ready.contains(i))
                .copied()
                .or_else(|| self.visible_complete().then(|| self.ready.first().copied()).flatten());
            if let Some(i) = next {
                self.start_batch(i);
            }
        }
        self.follow_up_covers(&mut notify) || changed
    }

    /// Without a clock this also counts the dwell as pending, so the tick stays awake.
    fn next_covers(&self, now: Option<Instant>) -> Option<(usize, CoverSize, [bool; 3])> {
        let mut sharp = None;
        for path in &self.on_screen {
            let Some(&i) = self.positions.get(path) else { continue };
            let card = &self.page.cards[i];
            if (self.pinned && !card.available()) || card.covers.iter().any(Option::is_none) {
                continue;
            }
            let missing = std::array::from_fn(
                |j| matches!(&card.covers[j], Some(Slot::Picture(p)) if p.visible.is_none()),
            );
            if missing.contains(&true) {
                return Some((i, CoverSize::Thumbnail, missing));
            }
            if sharp.is_some()
                || now.is_some_and(|now| now.duration_since(self.visible_since[path]) < SHARP_AFTER)
            {
                continue;
            }
            let slots =
                std::array::from_fn(|j| matches!(&card.covers[j], Some(Slot::Picture(p)) if !p.sharp_tried));
            if slots.contains(&true) {
                sharp = Some((i, CoverSize::Card, slots));
            }
        }
        sharp
    }

    fn follow_up_covers(&mut self, notify: &mut impl FnMut(usize)) -> bool {
        let mut changed = false;
        if let Some((i, size, ticket)) = &mut self.follow_up {
            for answer in ticket.drain_rows(|_| true, 0, |r| r) {
                if let Fact::Cover { slot, result, .. } = answer.fact {
                    let slot = &mut self.page.cards[*i].covers[usize::from(slot)];
                    if *size == CoverSize::Card && !matches!(result, Cover::Picture(_)) {
                        // The first picture is still readable after a failed refinement.
                        if let Some(Slot::Picture(p)) = slot {
                            p.sharp_tried = true;
                        }
                    } else {
                        *slot = Some(Slot::from_cover(result, answer.kept, true, answer.cover_size));
                        notify(*i);
                        changed = true;
                    }
                }
            }
            if ticket.pending() {
                return changed;
            }
            self.follow_up = None;
        }
        if let Some((i, size, slots)) = self.next_covers(Some(Instant::now())) {
            if let Some(ticket) = self.cards.further_covers(&self.page.cards[i].path, slots, size) {
                self.follow_up = Some((i, size, ticket));
            }
        }
        changed
    }

    fn card_fact(&mut self, answer: Received, notify: &mut impl FnMut(usize)) -> bool {
        match answer.fact {
            Fact::Names(rows) => {
                let had_cards = !self.page.cards.is_empty();
                if self.pinned || self.carry {
                    // The cards shown already move to their new places by path, keeping what they show.
                    let pinned = self.pinned;
                    let mut previous: HashMap<_, _> = std::mem::take(&mut self.page.cards)
                        .into_iter()
                        .map(|card| (card.path.clone(), card))
                        .collect();
                    self.page.cards = rows.iter().map(|row| match previous.remove(&row.path) {
                        // A page's own folder row is current: its name, kind and where it is.
                        Some(card) if !pinned => Card { name: row.name.clone(), own: row.own, readable: row.readable, cloud: row.cloud, ..card },
                        Some(card) => card,
                        None if pinned => Card { availability_known: false, ..Card::new(row) },
                        None => Card::new(row),
                    }).collect();
                    self.page.own_folders = self.page.cards.iter().filter(|card| card.own != Own::Ordinary).count();
                    self.page.folders = self.page.cards.len() - self.page.own_folders;
                } else {
                    self.page.names(&rows);
                }
                self.positions = rows.iter().enumerate().map(|(i, r)| (r.path.clone(), i)).collect();
                self.branches.resize_with(rows.len(), VecDeque::new);
                had_cards || !rows.is_empty()
            }
            Fact::Entry(row) => {
                let i = self.positions[&row.path];
                let card = &mut self.page.cards[i];
                if card.availability_known && card.readable == row.readable && card.cloud == row.cloud
                    && card.name == row.name && card.own == row.own
                {
                    return false;
                }
                let was_own = usize::from(card.own != Own::Ordinary);
                let is_own = usize::from(row.own != Own::Ordinary);
                self.page.own_folders = self.page.own_folders - was_own + is_own;
                self.page.folders = self.page.folders + was_own - is_own;
                card.availability_known = true;
                card.readable = row.readable;
                card.cloud = row.cloud;
                card.name = row.name;
                card.own = row.own;
                if !row.readable {
                    self.stop_pinned_work(i);
                }
                notify(i);
                true
            }
            Fact::Unreadable(path) => {
                let Some(&i) = self.positions.get(&path) else { return false };
                let card = &mut self.page.cards[i];
                if self.pinned && card.availability_known && !card.readable {
                    return false;
                }
                card.availability_known = true;
                card.readable = false;
                if self.pinned {
                    self.stop_pinned_work(i);
                }
                notify(i);
                true
            }
            Fact::Counts { folder, counts } => {
                let i = self.positions[&folder];
                let changed = self.page.cards[i].counts(&counts);
                if changed {
                    notify(i);
                }
                let end = counts.children.len();
                self.branch(i, None, counts.children, end);
                changed
            }
            Fact::Marks { folder, marks } => self.card_marks(&folder, Some(marks), notify),
            Fact::PinMarksUnavailable(folder) => self.card_marks(&folder, None, notify),
            Fact::Cover { folder, slot, result } => {
                let visible = self.visible_since.contains_key(&folder);
                let i = self.positions[&folder];
                let next = Slot::from_cover(result, answer.kept, visible, answer.cover_size);
                let changed = Slot::replace(&mut self.page.cards[i].covers[usize::from(slot)], next);
                if changed {
                    notify(i);
                }
                changed
            }
        }
    }

    fn card_marks(&mut self, folder: &std::path::Path, marks: Option<Marks>, notify: &mut impl FnMut(usize)) -> bool {
        let i = self.positions[folder];
        let current = &mut self.page.cards[i].marks;
        if *current == marks {
            return false;
        }
        *current = marks;
        notify(i);
        true
    }

    fn stop_pinned_work(&mut self, i: usize) {
        self.branches[i].clear();
        self.ready.remove(&i);
        if self.active.as_ref().is_some_and(|batch| batch.card == i) {
            self.active = None;
        }
        if self.follow_up.as_ref().is_some_and(|(row, _, _)| *row == i) {
            self.follow_up = None;
        }
    }

    fn branch(&mut self, card: usize, block: Option<usize>, rows: Arc<[Folder]>, end: usize) {
        if end != 0 {
            let rows = if end < rows.len() { Arc::from(&rows[..end]) } else { rows };
            let branches = &mut self.branches[card];
            // Finish the cells from this batch before asking for more blocks.
            let pos = branches.len() - usize::from(branches.back().is_some_and(|b| b.block.is_none()));
            branches.insert(pos, Branch { block, rows, next: 0, end });
            self.ready.insert(card);
        }
    }

    fn start_batch(&mut self, card: usize) {
        let branches = &mut self.branches[card];
        let branch = branches.front_mut().expect("ready card has children");
        let start = branch.next;
        let end = (start + BATCH).min(branch.end);
        let rows: Arc<[Folder]> = branch.rows[start..end].into();
        // The cells of a card in view are rows a person looks at; the cells of a card that is not, are not.
        let on_screen = self.visible_since.contains_key(&self.page.cards[card].path);
        let ticket = self.service.inside_listed(rows.clone(), on_screen);
        self.active = Some(Batch { ticket, card, block: branch.block, rows, start });
        branch.next = end;
        if end == branch.end {
            branches.pop_front();
        }
        if branches.is_empty() {
            self.ready.remove(&card);
        }
    }

    fn descendant_fact(&mut self, batch: &Batch, fact: Fact) -> bool {
        let Fact::Counts { folder, counts } = fact else { return false };
        let index = batch.start + batch.rows.iter().position(|r| r.path == folder).expect("listed child");
        let card = &mut self.page.cards[batch.card];
        match batch.block {
            None => {
                let block = &mut card.blocks[index];
                let changed = block.counts(&counts);
                let end = block.cells.len();
                self.branch(batch.card, Some(index), counts.children, end);
                changed
            }
            Some(b) => {
                let kind = Kind::from_counts(Some(&counts));
                std::mem::replace(&mut card.blocks[b].cells[index], kind) != kind
            }
        }
    }
}

//! One date order, with calendar boundaries for every Timeline level. No file or platform reads.
use super::*;
use crate::support::SortMethod;
use crate::wall_clock::{calendar_date, CalendarDate};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Cut {
    #[default]
    Folder,
    Timeline(TimelineLevel),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TimelineLevel { AllPhotos, Days, Months, Years }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DateProgress {
    pub(crate) total: usize,
    pub(crate) read: usize,
    pub(crate) cloud: usize,
    pub(crate) unread: usize,
    pub(crate) complete: bool,
    pub(crate) putting_in_order: bool,
}
impl DateProgress {
    /// Called from each cut's existing record traversal, never a second Folder photo scan.
    pub(super) fn count_one(&mut self, record: &FolderRecord, row: usize) {
        self.count_slot(record.date(row), record.picture_cloud(row));
    }
    pub(super) fn count_slot(&mut self, date: DateSlot, cloud: bool) {
        self.total += 1;
        if cloud {
            self.cloud += 1;
        } else if date == DateSlot::Unread { self.unread += 1; }
        else { self.read += 1; }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TileDateState { Photo, FileDate, Cloud }

/// Rank coordinates travel with their immutable source order, never with a bare revision number.
pub(super) struct ViewUpdate {
    cut: Cut,
    order: Arc<Vec<PhotoKey>>,
    groups: Option<Arc<TimelineIndex>>,
    ranks: Range<usize>,
    resting: bool,
}
pub(super) struct DateView {
    source: Arc<Vec<PhotoKey>>,
    ranks: Range<usize>,
    photos: Vec<PhotoKey>,
    resting: bool,
    targets: Vec<PhotoKey>,
    settled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CalendarGroup {
    Day(CalendarDate),
    Month(i64, u8),
    Year(i64),
}
#[derive(Clone, Debug)]
pub(crate) struct TimelineGroup {
    pub(crate) calendar: CalendarGroup,
    pub(crate) ranks: Range<usize>,
    pub(crate) span: (i64, i64),
    /// Prepared once on the order worker: one month picture, up to three year pictures.
    pub(crate) covers: Vec<PhotoKey>,
    pub(crate) only_cloud: bool,
    /// Distinct contributing record folders for card review demand; Days use day_folders.
    pub(crate) folders: Vec<u32>,
}
#[derive(Clone, Default)]
pub(crate) struct CalendarGroups {
    pub(crate) groups: Vec<TimelineGroup>,
    /// Constant-time rank -> group, paired with RollOrder's photo -> rank map.
    rank_groups: Vec<usize>,
}
impl CalendarGroups {
    fn flip(&mut self, photos: usize) {
        self.groups.reverse();
        for (number, group) in self.groups.iter_mut().enumerate() {
            group.ranks = photos - group.ranks.end..photos - group.ranks.start;
            self.rank_groups[group.ranks.clone()].fill(number);
        }
    }
    fn push(&mut self, calendar: CalendarGroup, rank: usize, time: i64) {
        if self.groups.last().is_none_or(|g| g.calendar != calendar) {
            self.groups.push(TimelineGroup { calendar, ranks: rank..rank, span: (time, time), covers: Vec::new(), only_cloud: false, folders: Vec::new() });
        }
        let group = self.groups.last_mut().unwrap();
        group.ranks.end = rank + 1;
        group.span = (group.span.0.min(time), group.span.1.max(time));
        self.rank_groups.push(self.groups.len() - 1);
    }
    pub(crate) fn group_at(&self, rank: usize) -> Option<usize> { self.rank_groups.get(rank).copied() }
}
#[derive(Clone)]
pub(crate) struct TimelineIndex {
    // Equal-second bursts alone need an exception to a plain reversal.
    equal_seconds: Vec<Range<usize>>,
    sort: (SortMethod, bool),
    pub(crate) days: CalendarGroups,
    /// Built alongside each day on the worker; headings never visit the day's photo ranks.
    pub(crate) day_folders: Vec<DayFolders>,
    pub(crate) months: CalendarGroups,
    pub(crate) years: CalendarGroups,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DayFolders {
    pub(crate) count: usize,
    pub(crate) single: Option<u32>,
    pub(crate) all_phone: bool,
}
#[cfg(test)]
std::thread_local! {
    pub(crate) static DAY_SUMMARY_ROWS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
impl DayFolders {
    fn include(&mut self, folder: u32, phone: bool, seen: &mut HashSet<u32>) {
        #[cfg(test)] DAY_SUMMARY_ROWS.with(|n| n.set(n.get() + 1));
        if seen.insert(folder) {
            self.count += 1;
            self.single = (self.count == 1).then_some(folder);
            self.all_phone &= phone;
        }
    }
}

/// A phone's folder is a folder whose own name the rough placement's parser reads as a month
/// (the shape a phone's import gives). Keep this interpretation in one place for the owner.
fn phone_folder(path: &std::path::Path) -> bool {
    path.file_name().is_some_and(|name|
        falcon_decode::date_placement::folder_month(&name.to_string_lossy()).is_some())
}
impl TimelineIndex {
    pub(crate) fn sort(&self) -> (SortMethod, bool) {
        self.sort
    }
    /// All photos has no headings, but date demand still covers the whole days on screen.
    pub(crate) fn at_level(&self, level: TimelineLevel) -> &CalendarGroups {
        match level {
            TimelineLevel::AllPhotos | TimelineLevel::Days => &self.days,
            TimelineLevel::Months => &self.months,
            TimelineLevel::Years => &self.years,
        }
    }
}

impl RollSnapshot {
    pub(crate) fn reads_timeline_dates(&self) -> bool {
        matches!(self.cut, Cut::Timeline(_))
            && self.order.timeline.as_ref().is_none_or(|index| index.sort().0 == SortMethod::Taken)
    }
    pub(super) fn view_update(&self, ranks: Range<usize>, resting: bool) -> ViewUpdate {
        ViewUpdate { cut: self.cut, order: self.order.photos.clone(), groups: self.order.timeline.clone(), ranks, resting }
    }
    /// The input is a photo-rank range, including the photo ranks of the visible card groups.
    pub(crate) fn date_range(&self, ranks: Range<usize>) -> Range<usize> {
        expanded_range(&self.order, self.cut, ranks)
    }
    pub(crate) fn tile_date_state(&self, photo: PhotoKey) -> Option<TileDateState> {
        let r = &self.folders.get(&photo.folder)?.record;
        let row = photo.row as usize;
        if row >= r.len() { return None; }
        Some(if r.picture_cloud(row) { TileDateState::Cloud }
            else if self.reads_timeline_dates() && r.date(row) == DateSlot::KnownAbsent { TileDateState::FileDate }
            else { TileDateState::Photo })
    }
    /// Counts and time spans are exposed only once every included local photo has been read.
    pub(crate) fn group_detail(&self, group: usize) -> Option<(usize, (i64, i64))> {
        if !self.date_progress.complete { return None; }
        let Cut::Timeline(level) = self.cut else { return None };
        let g = self.order.timeline.as_ref()?.at_level(level).groups.get(group)?;
        Some((g.ranks.len(), g.span))
    }
}

/// Reverse chronological seconds while retaining folder/name order within each burst.
/// `start` is the first global rank, for reversing just one calendar group's slice.
fn reverse_seconds<T>(values: &mut [T], start: usize, bursts: &[Range<usize>]) {
    let end = start + values.len();
    values.reverse();
    let first = bursts.partition_point(|r| r.end <= start);
    for burst in bursts[first..].iter().take_while(|r| r.start < end) {
        values[end - burst.end..end - burst.start].reverse();
    }
}

fn flip_order(order: &mut RollOrder) {
    let index = Arc::make_mut(order.timeline.as_mut().unwrap());
    let length = order.photos.len();
    reverse_seconds(Arc::make_mut(&mut order.photos).as_mut_slice(), 0, &index.equal_seconds);
    reverse_seconds(Arc::make_mut(&mut order.owners).as_mut_slice(), 0, &index.equal_seconds);
    index.equal_seconds.reverse();
    for range in &mut index.equal_seconds { *range = length - range.end..length - range.start; }
    for groups in [&mut index.days, &mut index.months, &mut index.years] { groups.flip(length); }
    index.day_folders.reverse();
    let (method, descending) = index.sort();
    index.sort = (method, !descending);
    order.ranks = Arc::new(order.photos.iter().enumerate().map(|(rank, photo)| (*photo, rank)).collect());
}

fn group_covers(nodes: &BTreeMap<u32, Node>, photos: &[PhotoKey], ranks: &Range<usize>,
    bursts: &[Range<usize>], sort: (SortMethod, bool), count: usize) -> (Vec<PhotoKey>, bool) {
    let slice = &photos[ranks.clone()];
    // The cover selector still uses flags, stars, then earliest capture time. Where two
    // capture times tie, its final rank tie must be independent of the displayed direction.
    if sort.1 && sort.0 != SortMethod::Taken {
        let mut chronological = slice.to_vec();
        reverse_seconds(&mut chronological, ranks.start, bursts);
        covers::select(nodes, &chronological, count)
    } else {
        covers::select(nodes, slice, count)
    }
}

/// A detached list has its own frozen membership. All four levels share this same photo order.
pub(crate) fn retained_timeline_order(nodes: &BTreeMap<u32, Node>, ranks: &HashMap<PhotoKey, usize>,
    sort: (SortMethod, bool), level: TimelineLevel) -> RollOrder {
    let mut core = Core::new(1.0, CellSize::MEDIUM);
    core.cut = Cut::Timeline(level);
    core.nodes = nodes.clone();
    core.set_timeline_sort(sort);
    core.timeline_order(|key| ranks.contains_key(&key))
}

fn expanded_range(order: &RollOrder, cut: Cut, ranks: Range<usize>) -> Range<usize> {
    let end = ranks.end.min(order.photos.len());
    let start = ranks.start.min(end);
    if start == end { return start..end; }
    let Cut::Timeline(level) = cut else { return start..end };
    let Some(index) = &order.timeline else { return start..end };
    let groups = index.at_level(level);
    let a = groups.group_at(start).unwrap();
    let b = groups.group_at(end - 1).unwrap();
    groups.groups[a].ranks.start..groups.groups[b].ranks.end
}

impl Core {
    pub(super) fn set_timeline_sort(&mut self, sort: (SortMethod, bool)) -> bool {
        if self.timeline_sort == sort || !matches!(sort.0, SortMethod::Taken | SortMethod::Modified | SortMethod::Created) {
            return false;
        }
        if self.timeline_sort.0 != sort.0 {
            // Two quick method picks can coalesce before the worker publishes either.
            // In that case the final method must start with the current listing/date facts.
            self.timeline_dirty = true;
            self.date_view = None;
            self.timeline_complete = false;
            self.timeline_had_unread = false;
            self.first_view_settled = false;
        }
        self.timeline_sort = sort;
        true
    }
    pub(super) fn set_date_view(&mut self, input: ViewUpdate) -> bool {
        let Cut::Timeline(level) = self.cut else { return false };
        if self.timeline_sort.0 != SortMethod::Taken { return false; }
        if input.cut != self.cut || self.timeline_cache.as_ref()
            .is_none_or(|(_, order)| !Arc::ptr_eq(&input.order, &order.photos)) { return false; }
        let end = input.ranks.end.min(input.order.len());
        let ranks = input.ranks.start.min(end)..end;
        if self.date_view.as_ref().is_some_and(|v| Arc::ptr_eq(&v.source, &input.order)
            && v.ranks == ranks && v.resting == input.resting) { return false; }
        let mut photos = input.order[ranks.clone()].to_vec();
        photos.sort_unstable();
        // A new source order may have moved these same photos. This is still the same rest.
        if let Some(view) = &mut self.date_view {
            if view.photos == photos && view.resting == input.resting && view.settled {
                view.source = input.order;
                view.ranks = ranks;
                return false;
            }
        }
        let groups = input.groups.as_ref().unwrap().at_level(level);
        let mut targets = if ranks.is_empty() { Vec::new() } else {
            let first = &groups.groups[groups.group_at(ranks.start).unwrap()];
            let last = &groups.groups[groups.group_at(ranks.end - 1).unwrap()];
            input.order[first.ranks.start..last.ranks.end].to_vec()
        };
        targets.sort_unstable();
        if let Some(view) = &mut self.date_view {
            if view.photos == photos && view.resting == input.resting && view.targets == targets {
                view.source = input.order;
                view.ranks = ranks;
                return false;
            }
        }
        self.date_view = Some(DateView { source: input.order, ranks, photos, resting: input.resting, targets, settled: false });
        true
    }

    pub(super) fn date_counts(&self) -> DateProgress {
        let mut counts = DateProgress::default();
        for n in self.nodes.values().filter(|n| self.included(n)) {
            for row in 0..n.record.len() {
                if self.hide_helpers && n.record.hidden_system(row) { continue; }
                counts.count_one(&n.record, row);
            }
        }
        counts.complete = self.nodes.values().filter(|n| self.included(n)).all(|n| n.placement_ready) && matches!(self.progress, Progress::Finished | Progress::StoppedNotAnswering) && counts.unread == 0;
        counts
    }

    fn refresh_timeline(&mut self) {
        self.timeline_cache = Some((self.generation, self.timeline_order(|_| true)));
        self.timeline_dirty = false;
        self.cover_dirty.clear();
        self.order_builds += 1;
    }
    /// Marks do not move photos or settle date work. Refresh only the affected calendar groups,
    /// retaining photo/rank identity and giving consumers a fresh immutable TimelineIndex.
    fn refresh_covers(&mut self) {
        if self.cover_dirty.is_empty() { return; }
        let Some((_, order)) = self.timeline_cache.as_mut() else { return; };
        let index = Arc::make_mut(order.timeline.as_mut().unwrap());
        let mut months = HashSet::new();
        let mut years = HashSet::new();
        for photo in self.cover_dirty.drain() {
            if let Some(&rank) = order.ranks.get(&photo) {
                months.extend(index.months.group_at(rank));
                years.extend(index.years.group_at(rank));
            }
        }
        for (groups, touched, count) in [(&mut index.months, months, 1), (&mut index.years, years, 3)] {
            for group in touched {
                let g = &mut groups.groups[group];
                (g.covers, g.only_cloud) = group_covers(&self.nodes, &order.photos, &g.ranks,
                    &index.equal_seconds, self.timeline_sort, count);
            }
        }
    }
    fn timeline_order(&mut self, include: impl Fn(PhotoKey) -> bool) -> RollOrder {
        let (method, descending) = self.timeline_sort;
        let mut folders = Vec::new();
        for (_, members) in self.folder_groups() {
            for exports in [false, true] {
                let mut slice: Vec<_> = members.iter().map(|ix| &self.nodes[ix])
                    .filter(|n| self.included(n) && n.record.tags.contains(Tags::EXPORT) == exports).collect();
                slice.sort_by(|a, b| crate::support::natural_name_cmp(
                    &a.path.to_string_lossy(), &b.path.to_string_lossy()).then_with(|| a.path.cmp(&b.path)));
                folders.extend(slice);
            }
        }
        let mut keys = Vec::with_capacity(folders.iter().map(|n| n.record.len()).sum());
        for node in &folders {
            // The listing supplies natural-name order with original rows breaking ties.
            for row in node.record.ordered_rows(true) {
                if (self.hide_helpers && node.record.hidden_system(row))
                    || !include(PhotoKey { folder: node.ix, row: row as u32 }) { continue; }
                let time = match method {
                    SortMethod::Modified => node.record.primary_modified(row).map_or(0, crate::wall_clock::epoch),
                    SortMethod::Created => node.record.created(row).map_or(0, crate::wall_clock::epoch),
                    _ if node.record.picture_cloud(row) => node.fallback[row],
                    _ => node.record.date_key(row, node.fallback[row]),
                };
                // We visit folders and names in their final tie order. Their single ordinal
                // keeps the sortable key smaller and remains ascending in either direction.
                keys.push((if descending { !time } else { time }, keys.len(),
                    PhotoKey { folder: node.ix, row: row as u32 }));
            }
        }
        keys.sort_unstable_by_key(|v| *v);
        let mut timeline = TimelineIndex { sort: self.timeline_sort, equal_seconds: Vec::new(),
            days: CalendarGroups::default(), day_folders: Vec::new(),
            months: CalendarGroups::default(), years: CalendarGroups::default() };
        let phone_folders: HashSet<_> = folders.iter().filter(|node| phone_folder(&node.path)).map(|node| node.ix).collect();
        let mut day_folders = HashSet::new();
        let mut month_folders = HashSet::new();
        let mut year_folders = HashSet::new();
        let mut photos = Vec::with_capacity(keys.len());
        let mut owners = Vec::with_capacity(keys.len());
        let mut previous = None;
        let mut second_start = 0;
        for (rank, (sort_time, _, photo)) in keys.into_iter().enumerate() {
            let second = if descending { !sort_time } else { sort_time };
            if previous != Some(second) {
                if rank - second_start > 1 { timeline.equal_seconds.push(second_start..rank); }
                second_start = rank;
                previous = Some(second);
            }
            // File order and its stable bursts use elapsed UTC seconds. Only a heading uses
            // local time: the repeated hour at the end of daylight saving is two distinct hours.
            let time = if method == SortMethod::Taken { second } else { self.clock.local_seconds(second) };
            let c = calendar_date(time);
            timeline.days.push(CalendarGroup::Day(c), rank, time);
            if timeline.day_folders.len() != timeline.days.groups.len() {
                timeline.day_folders.push(DayFolders { all_phone: true, ..Default::default() });
                day_folders.clear();
            }
            timeline.day_folders.last_mut().unwrap().include(photo.folder, phone_folders.contains(&photo.folder), &mut day_folders);
            timeline.months.push(CalendarGroup::Month(c.year, c.month), rank, time);
            timeline.years.push(CalendarGroup::Year(c.year), rank, time);
            for (groups, seen) in [(&mut timeline.months, &mut month_folders), (&mut timeline.years, &mut year_folders)] {
                let group = groups.groups.last_mut().unwrap();
                if group.ranks.start == rank { seen.clear(); }
                if seen.insert(photo.folder) { group.folders.push(photo.folder); }
            }
            photos.push(photo);
            owners.push(self.nodes[&photo.folder].record.folder);
        }
        if photos.len() - second_start > 1 { timeline.equal_seconds.push(second_start..photos.len()); }
        for (groups, count) in [(&mut timeline.months, 1), (&mut timeline.years, 3)] {
            for group in &mut groups.groups {
                (group.covers, group.only_cloud) = group_covers(&self.nodes, &photos, &group.ranks,
                    &timeline.equal_seconds, self.timeline_sort, count);
            }
        }
        let ranks = photos.iter().enumerate().map(|(rank, photo)| (*photo, rank)).collect();
        RollOrder { multiple_photo_folders: multiple_photo_folders(&photos), photos: Arc::new(photos), owners: Arc::new(owners), ranks: Arc::new(ranks),
            slices: Vec::new(), folder_slices: Arc::default(), timeline: Some(Arc::new(timeline)) }
    }

    pub(super) fn build_timeline(&mut self, level: TimelineLevel) -> RollSnapshot {
        let refreshed = self.timeline_dirty || self.timeline_cache.is_none();
        if refreshed { self.refresh_timeline(); }
        let counts = if self.timeline_sort.0 == SortMethod::Taken {
            self.settle_date_progress(refreshed)
        } else {
            DateProgress { complete: true, total: self.timeline_cache.as_ref().unwrap().1.photos.len(), ..DateProgress::default() }
        };
        // A flip preserves the seconds and ties the person is looking at. Incremental reads
        // still enter the order only at their normal settle point. If it landed in this same
        // batch, settle_date_progress already built the chosen direction, so no flip is due.
        let order = &mut self.timeline_cache.as_mut().unwrap().1;
        if order.timeline.as_ref().unwrap().sort() != self.timeline_sort {
            flip_order(order);
            self.order_builds += 1;
        }
        self.refresh_covers();
        self.timeline_snapshot(level, counts)
    }

    fn settle_date_progress(&mut self, refreshed: bool) -> DateProgress {
        let mut counts = self.date_counts();
        self.timeline_had_unread |= counts.unread != 0;
        let mut view_settled = false;
        let placement_ready = self.nodes.values().filter(|n| self.included(n)).all(|n| n.placement_ready);
        if let Some(view) = &mut self.date_view {
            if placement_ready && view.resting && !view.settled && !view.targets.is_empty() && view.targets.iter().all(|key| {
                self.nodes.get(&key.folder).is_none_or(|n| n.record.picture_cloud(key.row as usize)
                    || n.record.date(key.row as usize) != DateSlot::Unread)
            }) {
                view.settled = true;
                view_settled = true;
                self.first_view_settled = true;
            }
        }
        let whole_settled = counts.complete && !self.timeline_complete;
        let new_dates = self.timeline_cache.as_ref().is_some_and(|(generation, _)| *generation != self.generation);
        if self.timeline_had_unread && (view_settled || whole_settled) && new_dates {
            // A completed read or an unchanged generation cannot spend another sort on a rest.
            // A view and the whole pass ending in one batch share their one rebuild.
            if !refreshed { self.refresh_timeline(); }
            self.timeline_reorders += 1;
        }
        self.timeline_complete = counts.complete;
        counts.putting_in_order = self.timeline_had_unread && !self.first_view_settled && !counts.complete;
        counts
    }

    fn timeline_snapshot(&mut self, level: TimelineLevel, counts: DateProgress) -> RollSnapshot {
        let order = self.timeline_cache.as_ref().unwrap().1.clone();
        let layout = match level {
            TimelineLevel::AllPhotos => CutLayout::Cells(FixedCells::ungrouped(self.width, self.size, order.photos.len())),
            TimelineLevel::Days => CutLayout::Cells(FixedCells::new(self.width, self.size,
                &order.timeline.as_ref().unwrap().days.groups.iter().map(|g| g.ranks.clone()).collect::<Vec<_>>())),
            TimelineLevel::Months => {
                let index = order.timeline.as_ref().unwrap();
                let years: Vec<_> = index.years.groups.iter().map(|year| {
                    let first = index.months.group_at(year.ranks.start).unwrap();
                    let last = index.months.group_at(year.ranks.end - 1).unwrap();
                    first..last + 1
                }).collect();
                CutLayout::Months(MonthCards::new(self.width, &years))
            },
            TimelineLevel::Years => CutLayout::Years(YearCards::new(self.width,
                order.timeline.as_ref().unwrap().years.groups.len())),
        };
        self.revision += 1;
        RollSnapshot {
            review_list: self.index_for(&order),
            review_counts: self.review_counts(),
            revision: self.revision, layout,
            content: Arc::new(SnapshotContent {
                cut: self.cut, merge_layer: self.merge_layer, folder_sort: self.folder_sort, folder_order: self.folder_order, helper_exclusions: self.helper_exclusions(),
                date_progress: counts, order, folders: self.nodes.clone(), owner_folders: self.owner_folders.clone(),
                progress: self.progress, failed_folders: self.failed_folders(), date_reorders: self.timeline_reorders,
                included_folders: self.included_folders(), order_builds: self.order_builds, expanded: self.expanded.clone(),
                retained_adoptions: self.retained_adoptions(),
            }),
        }
    }
}

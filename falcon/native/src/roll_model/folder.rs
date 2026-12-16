//! Folder runs: a depth-first prefix of single folders followed by merged subtrees.
use super::*;
use crate::support::{PhotoSortKey, SortMethod, photo_sort_key, systemtime_epoch};
use std::{cmp::Ordering, num::NonZeroU8};

/// The first merged layer below the roll root. Layer 1 merges the whole root; layer 2
/// merges each direct child. None leaves every folder separate. Zero is not a layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MergeLayer(pub(crate) Option<NonZeroU8>);
impl Default for MergeLayer {
    fn default() -> Self { Self(NonZeroU8::new(2)) }
}

struct Run {
    root: u32,
    merged: bool,
    complete: bool,
    members: Vec<u32>,
    /// The members in a Picks folder of this run (the Picks folders themselves too): its Picks group, less exports.
    in_picks: HashSet<u32>,
    place: Arc<[Arc<str>]>,
}

impl RollOrder {
    /// The runs still contain exactly the same photos in the same within-run order.
    /// Move their contiguous ranges and repair the two reverse indices in linear time.
    fn relocate_folder_slices(&mut self, runs: &[Run]) -> bool {
        let mut current = self.slices.iter().map(|s| s.root).peekable();
        for run in runs {
            // A run's groups (its own, Picks, Exports) share a root. Empty runs can lack a slice.
            while current.next_if_eq(&run.root).is_some() {}
        }
        if current.peek().is_none() { return false; }

        let mut by_run: HashMap<_, _> = self.slices.drain(..).map(|s| ((s.root, s.category), s)).collect();
        let mut photos = Vec::with_capacity(self.photos.len());
        let mut owners = Vec::with_capacity(self.owners.len());
        for run in runs {
            for category in Category::ALL {
                let Some(mut slice) = by_run.remove(&(run.root, category)) else { continue };
                let start = photos.len();
                photos.extend_from_slice(&self.photos[slice.ranks.clone()]);
                owners.extend_from_slice(&self.owners[slice.ranks.clone()]);
                slice.ranks = start..photos.len();
                self.slices.push(slice);
            }
        }
        debug_assert!(by_run.is_empty());
        debug_assert_eq!(photos.len(), self.photos.len());
        self.ranks = Arc::new(photos.iter().enumerate().map(|(i, &key)| (key, i)).collect());
        self.photos = Arc::new(photos);
        self.owners = Arc::new(owners);
        self.folder_slices = Arc::new(self.slices.iter().enumerate().flat_map(|(i, slice)|
            slice.folders.iter().map(move |&folder| (folder, i))).collect());
        true
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FolderOrderMethod {
    Earliest,
    Latest,
    #[default]
    #[serde(other)]
    Name,
}

impl FolderOrderMethod {
    pub(crate) fn from_i32(value: i32) -> Self {
        match value { 1 => Self::Earliest, 2 => Self::Latest, _ => Self::Name }
    }
    pub(crate) fn as_i32(self) -> i32 {
        match self { Self::Name => 0, Self::Earliest => 1, Self::Latest => 2 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct FolderOrder {
    pub(crate) method: FolderOrderMethod,
    pub(crate) descending: bool,
}

impl FolderOrder {
    pub(crate) fn uses_capture(self, photo: SortMethod) -> bool {
        self.method != FolderOrderMethod::Name && date_basis(photo) == SortMethod::Taken
    }

    pub(crate) fn needs_photo_facts(self, photo: SortMethod) -> bool {
        self.uses_capture(photo) || matches!(photo, SortMethod::Taken | SortMethod::Rating)
    }

    fn compare_dates(self, a: Option<&i64>, b: Option<&i64>) -> Ordering {
        match (a, b) {
            (Some(a), Some(b)) if self.descending => b.cmp(a),
            (Some(a), Some(b)) => a.cmp(b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
    }
}

pub(super) fn date_basis(photo: SortMethod) -> SortMethod {
    match photo {
        SortMethod::Modified | SortMethod::Created => photo,
        _ => SortMethod::Taken,
    }
}

/// The subtree date includes every settled contribution. The sibling key also preserves the
/// parent's displayed place across take-ins. An explicit resort can use the full dates again.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct SubtreeDate {
    full: i64,
    sibling_key: Option<i64>,
}

#[derive(Clone, Default)]
pub(super) struct AdoptedDates {
    roots: HashMap<u32, AdoptedSubtree>,
    members: HashMap<u32, u32>,
    listings_changed: bool,
}

#[derive(Clone)]
struct AdoptedSubtree {
    members: Vec<u32>,
    expected: usize,
    settled: bool,
    keep_parent_place: bool,
}

impl AdoptedDates {
    pub(super) fn begin(&mut self, root: u32) {
        self.roots.insert(root, AdoptedSubtree {
            members: Vec::new(),
            expected: 1,
            settled: false,
            keep_parent_place: true,
        });
    }

    /// Whether every adopted subtree's dates are in (the diagnostic settle line, `settle_log.rs`).
    pub(super) fn all_settled(&self) -> bool {
        self.roots.values().all(|subtree| subtree.settled)
    }

    /// Descendants share the root's date settlement. A later adoption starts its own group.
    pub(super) fn root_of(&self, node: &Node) -> Option<u32> {
        if self.roots.contains_key(&node.ix) { Some(node.ix) }
        else { node.parent.and_then(|parent| self.members.get(&parent).copied()) }
    }

    pub(super) fn install(&mut self, root: u32, node: &Node) {
        let subtree = self.roots.get_mut(&root).unwrap();
        if self.members.insert(node.ix, root).is_none() {
            subtree.members.push(node.ix);
            subtree.expected += node.children;
        }
        subtree.settled = false;
        self.listings_changed = true;
    }

    pub(super) fn resort(&mut self) {
        for subtree in self.roots.values_mut().filter(|subtree| subtree.settled) {
            subtree.keep_parent_place = false;
        }
    }

    pub(super) fn filter_changed(&mut self) {
        self.resort();
        for subtree in self.roots.values_mut() {
            subtree.settled = false;
        }
    }

    fn pending(&self, ix: u32) -> bool {
        self.members.get(&ix).is_some_and(|root| !self.roots[root].settled)
    }

    fn keeps_parent_place(&self, ix: u32) -> bool {
        self.roots.get(&ix).is_some_and(|subtree| subtree.keep_parent_place)
    }

    fn keeps_photo_place(&self, key: PhotoKey, settled: &HashSet<u32>) -> bool {
        self.members.get(&key.folder).is_none_or(|root| !settled.contains(root))
    }
}

/// The date settlement of one published Folder order. The photo view uses it when
/// rebuilding against the same listings or against its own newer member scans.
#[derive(Clone)]
pub(crate) struct RetainedAdoptions {
    dates: Arc<AdoptedDates>,
    initial_dates_settled: bool,
}

impl RetainedAdoptions {
    pub(crate) fn contains(&self, ix: u32) -> bool {
        self.dates.members.contains_key(&ix)
    }

    pub(crate) fn reordered(&self, order: FolderOrder, next_order: FolderOrder, sort: PhotoSort, next_sort: PhotoSort) -> Self {
        let mut next = self.clone();
        if order != next_order || date_basis(sort.0) != date_basis(next_sort.0) {
            Arc::make_mut(&mut next.dates).resort();
        }
        next
    }
}

pub(crate) struct RetainedFolderOrder<'a> {
    pub(crate) snapshot: &'a RollSnapshot,
    pub(crate) expanded: &'a Arc<Expanded>,
    pub(crate) adoptions: Option<&'a RetainedAdoptions>,
    /// The previous order when the list keeps its photo sort and merge layer.
    pub(crate) previous: Option<&'a RollOrder>,
}

/// Stable photo ties inside a merged group always keep natural folder order.
pub(super) fn natural_path_cmp(a: &std::path::Path, b: &std::path::Path) -> Ordering {
    crate::support::natural_name_cmp(&a.to_string_lossy(), &b.to_string_lossy()).then_with(|| a.cmp(b))
}

/// Each folder's place in the Library's folder order when every folder stands apart: depth first, a folder before the
/// folders inside it, siblings as `Core::sorted_children` puts them (the owner, 3 December 2026: "always follow my
/// folders' order, like the rest of the Library"). A group's folders stand in this order.
fn folder_walk(children: &HashMap<u32, Vec<u32>>, roots: &[u32]) -> HashMap<u32, usize> {
    let mut walk = HashMap::with_capacity(children.values().map(Vec::len).sum::<usize>() + roots.len());
    let mut pending: Vec<u32> = roots.iter().rev().copied().collect();
    while let Some(ix) = pending.pop() {
        walk.insert(ix, walk.len());
        pending.extend(children.get(&ix).into_iter().flatten().rev());
    }
    walk
}

fn walk_place(walk: &HashMap<u32, usize>, folder: u32) -> usize { walk.get(&folder).copied().unwrap_or(usize::MAX) }

impl RollOrder {
    /// A change of the folders' order keeps the combined groups (`relocate_folder_slices`); their folders take their
    /// new places here. Only a group whose folders move gets a new list. True when one did.
    fn reorder_parts(&mut self, walk: &HashMap<u32, usize>) -> bool {
        let mut moved = false;
        for slice in self.slices.iter_mut().filter(|s| s.parts.len() > 1) {
            if !slice.parts.is_sorted_by_key(|p| walk_place(walk, p.folder)) {
                let mut parts = slice.parts.to_vec();
                parts.sort_by_key(|p| walk_place(walk, p.folder));
                slice.parts = parts.into();
                moved = true;
            }
        }
        moved
    }
}

/// Most nested default runs combine a shoot with one child. Both inputs are already
/// in stable Name order; merge once, taking the earlier folder on equal names.
fn merge_names(keys: &[(PhotoSortKey<'_>, PhotoKey, FolderIx)], split: usize,
    photos: &mut Vec<PhotoKey>, owners: &mut Vec<FolderIx>) {
    let (mut left, mut right) = keys.split_at(split);
    while let (Some(a), Some(b)) = (left.first(), right.first()) {
        let item = if a.0.compare(&b.0, false).is_gt() {
            right = &right[1..];
            b
        } else {
            left = &left[1..];
            a
        };
        photos.push(item.1);
        owners.push(item.2);
    }
    for item in left.iter().chain(right) {
        photos.push(item.1);
        owners.push(item.2);
    }
}

impl Core {
    fn folder_name(&self, ix: u32) -> Arc<str> {
        let path = &self.nodes[&ix].path;
        Arc::from(path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().as_ref())
    }

    /// Walk numbers are assigned to children only after their parent has been listed.
    /// A reverse pass folds each finished subtree into its parent exactly once.
    fn subtree_dates(&self, initial_settled: bool, visible: &impl Fn(&Node, usize) -> bool) -> HashMap<u32, SubtreeDate> {
        let earliest = self.folder_order.method == FolderOrderMethod::Earliest;
        let combine = |a: i64, b: i64| if earliest { a.min(b) } else { a.max(b) };
        let fold = |date: &mut SubtreeDate, next: SubtreeDate| {
            date.full = combine(date.full, next.full);
            if let Some(next) = next.sibling_key {
                date.sibling_key = Some(date.sibling_key.map_or(next, |old| combine(old, next)));
            }
        };
        let basis = date_basis(self.folder_sort.0);
        let mut dates = HashMap::with_capacity(self.nodes.len());
        for (&ix, n) in self.nodes.iter().rev() {
            let mut own = None;
            if self.included(n) && !self.adopted_dates.pending(ix) {
                let record = &n.record;
                let capture = initial_settled || n.dates_at_listing || self.adopted_dates.members.contains_key(&ix);
                for row in 0..record.len() {
                    if !visible(n, row) { continue; }
                    let time = match basis {
                        SortMethod::Modified => record.primary_modified(row).map(crate::wall_clock::epoch),
                        SortMethod::Created => record.created(row).map(crate::wall_clock::epoch),
                        _ => match record.date(row) {
                            DateSlot::Known(t) if capture && self.appended_dates.get(&ix).is_none_or(|start| row < *start) => Some(t),
                            _ => record.modified(row).map(|_| n.fallback[row]),
                        },
                    };
                    if let Some(t) = time { own = Some(own.map_or(t, |old| combine(old, t))); }
                }
            }
            if let Some(t) = own {
                let own = SubtreeDate { full: t, sibling_key: Some(t) };
                dates.entry(ix).and_modify(|date| fold(date, own)).or_insert(own);
            }
            if let Some(mut date) = dates.get(&ix).copied() {
                if let Some(parent) = n.parent {
                    if self.adopted_dates.keeps_parent_place(ix) { date.sibling_key = None; }
                    dates.entry(parent).and_modify(|old| fold(old, date)).or_insert(date);
                }
            }
        }
        dates
    }

    /// THE LIBRARY'S FOLDER ORDER: each folder's children, and the top folders, in the folders' order setting (by name,
    /// earliest or latest photo; ascending or descending). The runs follow it, and so do a group's folders (`walk`).
    fn sorted_children(&self) -> (HashMap<u32, Vec<u32>>, Vec<u32>) {
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut roots = Vec::new();
        for (&ix, node) in &self.nodes {
            if let Some(parent) = node.parent { children.entry(parent).or_default().push(ix); }
            else { roots.push(ix); }
        }
        for siblings in children.values_mut().chain(std::iter::once(&mut roots)) {
            let by_name = |a: &u32, b: &u32| natural_path_cmp(&self.nodes[a].path, &self.nodes[b].path);
            if self.folder_order.method == FolderOrderMethod::Name {
                if self.folder_order.descending { siblings.sort_by(|a, b| by_name(b, a)); }
                else { siblings.sort_by(by_name); }
            } else {
                let date = |ix: &u32| self.folder_dates.get(ix).and_then(|date| date.sibling_key.as_ref());
                siblings.sort_by(|a, b| self.folder_order.compare_dates(date(a), date(b))
                    .then_with(|| by_name(a, b)));
            }
        }
        (children, roots)
    }

    fn runs(&self, children: &HashMap<u32, Vec<u32>>, roots: Vec<u32>) -> Vec<Run> {
        let group_depth = self.merge_layer.0.map(|d| usize::from(d.get()) - 1);
        let mut pending: Vec<_> = roots.into_iter().rev().map(|ix| (ix, Vec::<Arc<str>>::new())).collect();
        let mut runs = Vec::new();
        while let Some((root, place)) = pending.pop() {
            // A Picks folder that heads its own run (no merged run above holds it: the merge layer leaves its parent
            // apart, or it is the Library's own folder) keeps its copies and their exports together at every layer.
            // Inside a merged run it is that run's: one Exports group per shoot (the owner, 27 November 2026).
            let root_picks = self.nodes[&root].record.tags.contains(Tags::PICKS);
            let merged = root_picks || group_depth == Some(place.len());
            let mut members = vec![root];
            let mut in_picks = HashSet::new();
            if root_picks { in_picks.insert(root); }
            let mut complete = true;
            if merged {
                let mut descendants: Vec<_> = children.get(&root).into_iter().flatten().rev().map(|&ix| (ix, root_picks)).collect();
                let mut expected_children = self.nodes[&root].children;
                while let Some((ix, above)) = descendants.pop() {
                    let picks = above || self.nodes[&ix].record.tags.contains(Tags::PICKS);
                    if picks { in_picks.insert(ix); }
                    members.push(ix);
                    expected_children += self.nodes[&ix].children;
                    descendants.extend(children.get(&ix).into_iter().flatten().rev().map(|&c| (c, picks)));
                }
                complete = expected_children == members.len() - 1;
                // Retain the legacy record/state order inside a merged slice.
                members.sort_unstable();
            } else if let Some(subs) = children.get(&root) {
                for &ix in subs.iter().rev() {
                    let mut below = place.clone();
                    below.push(self.folder_name(ix));
                    pending.push((ix, below));
                }
            }
            runs.push(Run { root, merged, complete, members, in_picks, place: place.into() });
        }
        runs
    }

    /// The folder that holds a run's groups for the floating heading's bold part and the start of their folders'
    /// paths: the run's own folder, or the folder above it when the run's own folder is itself a Picks or an export
    /// folder (Picks or an export folder the merge layer leaves apart). `None`: no folder of the roll is above it (the
    /// Library opened on a Picks folder).
    fn holder(&self, run: &Run) -> Option<u32> {
        let node = &self.nodes[&run.root];
        if node.record.tags.contains(Tags::PICKS) || node.record.tags.contains(Tags::EXPORT) {
            node.parent.filter(|p| self.nodes.contains_key(p))
        } else {
            Some(run.root)
        }
    }

    /// Which of `run`'s groups the folder `ix` gives its photos to: an export folder (its own record) to Exports,
    /// wherever it lies; a folder in a Picks folder to Picks; any other to the run's own group.
    fn category(&self, run: &Run, ix: u32) -> Category {
        if self.nodes[&ix].record.tags.contains(Tags::EXPORT) { Category::Exports }
        else if run.in_picks.contains(&ix) { Category::Picks }
        else { Category::Own }
    }

    /// The folder `ix`'s path from the folder `from`, with slashes: "/" for `from` itself, "/ day1",
    /// "/ Picks / export".
    fn part_path(&self, from: u32, ix: u32) -> Arc<str> {
        let (base, path) = (&self.nodes[&from].path, &self.nodes[&ix].path);
        let names: Vec<_> = path.strip_prefix(base.as_path()).map(|rel| rel.iter().map(|n| n.to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        if names.is_empty() { Arc::from("/") } else { Arc::from(format!("/ {}", names.join(" / "))) }
    }

    /// A group's folders that give it photos (`given`: each folder, its photos and their span, no path yet), in the
    /// Library's folder order (`walk`), each with its path from `from`. Made only when the order is built again; a
    /// date's arrival updates the spans, and a change of the folders' order moves them (`RollOrder::reorder_parts`).
    fn parts(&self, from: u32, given: Vec<Part>, walk: &HashMap<u32, usize>) -> Arc<[Part]> {
        #[cfg(test)]
        super::tests_chips::CHIP_FOLDERS.with(|v| v.set(v.get() + given.len()));
        let mut parts: Vec<_> = given.into_iter().map(|p| Part { path: self.part_path(from, p.folder), ..p }).collect();
        if parts.len() > 1 { parts.sort_by_key(|p| walk_place(walk, p.folder)); }
        parts.into()
    }

    pub(super) fn retained_adoptions(&self) -> Option<RetainedAdoptions> {
        (!self.adopted_dates.roots.is_empty()).then(|| RetainedAdoptions {
            dates: self.adopted_dates.clone(),
            initial_dates_settled: self.initial_dates_settled,
        })
    }

    pub(super) fn build_folder(&mut self, visible: impl Fn(PhotoKey) -> bool, retained: Option<RetainedFolderOrder<'_>>) -> RollSnapshot {
        #[cfg(test)]
        count_model_rows(self.nodes.values().map(|n| n.record.len()).sum());
        let sort = self.folder_sort;
        let before_settled = self.settled.len();
        let hide_helpers = self.hide_helpers;
        let row_visible = |n: &Node, row| (!hide_helpers || !n.record.hidden_system(row))
            && visible(PhotoKey { folder: n.ix, row: row as u32 });
        let dates_read = |n: &Node| n.dates_at_listing || (0..n.record.len()).all(|row|
            !row_visible(n, row) || n.record.picture_cloud(row) || n.record.date(row) != DateSlot::Unread);
        // Discovery and adopted subtrees keep their existing settlement. An append
        // to an already settled folder spends one reorder on its new rows alone.
        let members_changed = std::mem::take(&mut self.members_changed);
        let mut settled_appends = HashMap::new();
        self.appended_dates.retain(|&ix, start| {
            let n = &self.nodes[&ix];
            let waiting = (*start..n.record.len()).any(|row| row_visible(n, row) && !n.record.picture_cloud(row)
                && n.record.date(row) == DateSlot::Unread);
            if !waiting { settled_appends.insert(ix, *start); }
            waiting
        });
        let append_settled = !settled_appends.is_empty();
        // Discovery presents one provisional file-time order until its last date answer.
        // A later listing joins its own subtree's settlement and cannot reopen discovery's.
        let initial_settled = self.initial_dates_settled || (self.folder_order.uses_capture(sort.0)
            && matches!(self.progress, Progress::Finished | Progress::StoppedNotAnswering)
            && self.nodes.values().filter(|n| self.included(n) && !self.adopted_dates.members.contains_key(&n.ix))
                .all(&dates_read));
        let mut settled_adoptions = HashSet::new();
        if retained.is_none() {
            settled_adoptions.extend(self.adopted_dates.roots.iter().filter(|(_, subtree)|
                !subtree.settled && subtree.members.len() == subtree.expected && subtree.members.iter()
                    .map(|ix| &self.nodes[ix]).filter(|n| self.included(n)).all(&dates_read))
                .map(|(&root, _)| root));
        }
        let adoption_settled = !settled_adoptions.is_empty();
        let adoption_installed = retained.is_none() && self.adopted_dates.listings_changed;
        if adoption_installed || adoption_settled {
            let dates = Arc::make_mut(&mut self.adopted_dates);
            for root in &settled_adoptions {
                dates.roots.get_mut(root).unwrap().settled = true;
            }
            dates.listings_changed = false;
        }
        if self.order_dirty || self.siblings_dirty || members_changed || self.initial_dates_settled != initial_settled
            || (append_settled && self.folder_order.uses_capture(sort.0))
            || adoption_settled || adoption_installed {
            let dates = if self.folder_order.method == FolderOrderMethod::Name { HashMap::new() }
                else { self.subtree_dates(initial_settled, &row_visible) };
            self.siblings_dirty = self.siblings_dirty || (!self.order_dirty && dates != self.folder_dates);
            self.folder_dates = dates;
            self.initial_dates_settled = initial_settled;
        }
        let (children, roots) = self.sorted_children();
        let runs = self.runs(&children, roots.clone());
        let dates_settled_now = sort.0 == SortMethod::Taken && (adoption_settled || append_settled);
        let take_in_only = !self.order_dirty && (adoption_installed || members_changed || dates_settled_now);
        let mut runs_settled_now = HashSet::new();
        // Each run spends at most one reorder on its dates. A loose folder's own listing
        // is complete independent of which of its descendants have arrived.
        for run in &runs {
            if self.settled.contains(&run.root) || (!run.merged && sort.0 != SortMethod::Taken) { continue; }
            let mut included = run.members.iter().map(|ix| &self.nodes[ix]).filter(|n| self.included(n)).peekable();
            if run.complete && included.peek().is_some() && included.all(|n| (0..n.record.len()).all(|i| {
                !visible(PhotoKey { folder: n.ix, row: i as u32 }) || (self.hide_helpers && n.record.hidden_system(i))
                    || n.record.date(i) != DateSlot::Unread || n.record.picture_cloud(i)
            })) {
                self.settled.insert(run.root);
                if take_in_only && sort.0 == SortMethod::Taken { runs_settled_now.insert(run.root); }
            }
        }
        let rebuild = self.order_dirty || adoption_installed || members_changed || dates_settled_now || self.cached_order.is_none()
            || (sort.0 == SortMethod::Taken && self.settled.len() != before_settled);
        let siblings_only = !rebuild && self.siblings_dirty;
        // Where the groups' folders stand: only when the order is built or the folders' order moves.
        let walk = if rebuild || siblings_only { folder_walk(&children, &roots) } else { HashMap::new() };
        if siblings_only {
            let order = self.cached_order.as_mut().unwrap();
            if order.relocate_folder_slices(&runs) { self.order_builds += 1; }
            // An expanded group's cut follows its folders' new places.
            if order.reorder_parts(&walk) { self.shown_cache = None; }
        }
        self.siblings_dirty = false;
        let old_order = self.cached_order.as_ref().filter(|_| take_in_only);
        let old_slices: HashMap<_, _> = old_order.into_iter().flat_map(|o| &o.slices)
            .map(|s| ((s.root, s.category), s.ranks.clone())).collect();
        let retained_places = retained.filter(|_| sort.0 == SortMethod::Taken).and_then(|basis| {
            let (_, previous) = basis.adoptions.zip(basis.previous)?;
            let unchanged: HashSet<_> = self.nodes.iter().filter_map(|(&ix, node)| {
                let original = basis.snapshot.folders.get(&ix)?;
                Arc::ptr_eq(&original.record, &node.record).then_some(ix)
            }).collect();
            Some((previous, unchanged))
        });
        let capacity = if rebuild && !self.hide_helpers {
            self.nodes.values().filter(|n| self.included(n)).map(|n| n.record.len()).sum()
        } else { 0 };
        let mut photos = Vec::with_capacity(capacity);
        let mut owners = Vec::with_capacity(capacity);
        let mut slices = Vec::new();
        // A pure pick keeps the previous spans, states, chips and counts. When the final
        // date answer caused the move, recompute the metadata against the new slice order.
        let (runs, mut date_progress) = if siblings_only && self.folder_generation == self.generation {
            (Vec::new(), self.folder_date_progress)
        } else {
            (runs, DateProgress::default())
        };
        for run in runs {
            let settled = self.settled.contains(&run.root);
            let holder = self.holder(&run);
            let root_picks = self.nodes[&run.root].record.tags.contains(Tags::PICKS);
            for category in Category::ALL {
                let folders: Vec<_> = run.members.iter().copied().filter(|&ix| {
                    self.included(&self.nodes[&ix]) && self.category(&run, ix) == category
                }).collect();
                // Successful empty single folders have no run. Preserve the existing state-bearing
                // slices for folders the walker could not inspect, and empty merged groups.
                if folders.is_empty() || (!run.merged && folders.iter().all(|ix| {
                    self.nodes[ix].record.len() == 0 && self.nodes[ix].record.state == FolderState::Complete
                })) { continue; }
                let start = photos.len();
                let mut keys = Vec::new();
                let mut contributors = Vec::new();
                let mut span: Option<(i64, i64)> = None;
                let mut dates_settled = true;
                // Feed the stable photo sort in its tie order (folder, scan position).
                // Keep the slice's existing membership/state order for its other consumers.
                let mut ordered_folders = folders.clone();
                if rebuild && ordered_folders.len() > 1 {
                    ordered_folders.sort_by(|a, b| natural_path_cmp(&self.nodes[a].path, &self.nodes[b].path));
                }
                // A retained member rescan can give old physical row slots a new scan order;
                // use that scan as the input to a stable sort. Live records share the listing's
                // prepared Name order. Filtering it preserves every equal-key tie.
                let natural_runs = rebuild && sort == (SortMethod::Name, false)
                    && ordered_folders.iter().all(|ix| !self.nodes[ix].record.has_scan_permutation());
                let direct_names = natural_runs && ordered_folders.iter()
                    .filter(|&&ix| self.nodes[&ix].record.len() != 0).take(2).count() <= 1;
                let mut first_end = 0;
                // Each folder that gives the group photos: its photos and their span (the group's `parts`).
                let mut given = Vec::new();
                for ix in ordered_folders {
                    let n = &self.nodes[&ix];
                    let folder_capture = settled && !self.adopted_dates.pending(ix);
                    let mut contributes = false;
                    let (mut count, mut own_span) = (0, None);
                    for row in n.record.ordered_rows(natural_runs) {
                        let key = PhotoKey { folder: ix, row: row as u32 };
                        if (self.hide_helpers && n.record.hidden_system(row)) || !visible(key) { continue; }
                        count += 1;
                        let slot = n.record.date(row);
                        let cloud = n.record.picture_cloud(row);
                        date_progress.count_slot(slot, cloud);
                        let date = match slot { DateSlot::Known(t) => Some(t), _ => None };
                        dates_settled &= slot != DateSlot::Unread || cloud;
                        if let Some(t) = date {
                            span = Some(span.map_or((t,t), |(a,b)| (a.min(t),b.max(t))));
                            own_span = Some(own_span.map_or((t,t), |(a,b): (i64, i64)| (a.min(t),b.max(t))));
                        }
                        if direct_names {
                            contributes = true;
                            photos.push(key);
                            owners.push(n.record.folder);
                        } else if rebuild {
                            contributes = true;
                            let record = &n.record;
                            let use_capture = folder_capture && self.appended_dates.get(&ix).is_none_or(|start| row < *start);
                            let order_key = photo_sort_key(sort.0, || record.name(row), || {
                                if run.merged && run.members.len() > 1 {
                                    if use_capture { date.unwrap_or_else(|| n.absent_time(row)) } else { n.fallback[row] }
                                } else {
                                    let file_time = || record.primary_modified(row).map_or(0, systemtime_epoch);
                                    if use_capture { date.unwrap_or_else(file_time) } else { file_time() }
                                }
                            }, || (record.primary_modified(row), record.created(row), record.primary_size(row)),
                            || record.badge_label(row), || record.marks(row) & 7);
                            keys.push((order_key, key, record.folder));
                        }
                    }
                    if contributes {
                        contributors.push(ix);
                        if contributors.len() == 1 { first_end = keys.len(); }
                    }
                    if count != 0 { given.push(Part { folder: ix, path: Arc::from(""), photos: count, span: own_span }); }
                }
                // The folders' paths start at the run's own folder for its own group, at the holder for Picks and Exports.
                let from = if category == Category::Own { run.root } else { holder.unwrap_or(run.root) };
                let parts: Arc<[Part]> = if rebuild { self.parts(from, given, &walk) } else { given.into() };
                // The photo view's dividers name a group by its place: Picks inside a shoot reads "Picks" there.
                let place = if category == Category::Picks && !root_picks {
                    run.place.iter().cloned().chain(std::iter::once(Arc::from("Picks"))).collect()
                } else { run.place.clone() };
                #[cfg(test)]
                super::tests_merge_layer::PHOTO_SORT_KEYS.with(|count| count.set(count.get() + keys.len()));
                if natural_runs && contributors.len() == 2 {
                    merge_names(&keys, first_end, &mut photos, &mut owners);
                } else {
                    if !natural_runs || contributors.len() > 1 { keys.sort_by(|a, b| a.0.compare(&b.0, sort.1)); }
                    for (_, key, owner) in keys {
                        owners.push(owner);
                        photos.push(key);
                    }
                }
                // Use the normal sort to find slots for arriving photos and those that just
                // settled. The other photos keep their displayed order, including an order
                // kept across an earlier change in a merged run's Date taken fallback.
                let previous_slice = old_order.filter(|_| !runs_settled_now.contains(&run.root))
                    .zip(old_slices.get(&(run.root, category)));
                if let Some((old, old_ranks)) = previous_slice {
                    let keep = |key: PhotoKey| self.adopted_dates.keeps_photo_place(key, &settled_adoptions)
                        && settled_appends.get(&key.folder).is_none_or(|&start| (key.row as usize) < start);
                    let mut previous = old.photos[old_ranks.clone()].iter().copied().filter(|&key| keep(key));
                    for (key, owner) in photos[start..].iter_mut().zip(&mut owners[start..]) {
                        if keep(*key) && old.ranks.contains_key(key) {
                            *key = previous.next().expect("a take-in keeps all previous slice members");
                            *owner = self.nodes[&key.folder].record.folder;
                        }
                    }
                    debug_assert!(previous.next().is_none());
                }
                if let Some((previous, unchanged)) = &retained_places {
                    // The retained rebuild can have different members. Keep only unchanged
                    // rows that actually landed in this slice, in their published photo order.
                    let keep = |key: &PhotoKey| unchanged.contains(&key.folder) && previous.ranks.contains_key(key);
                    let kept = photos[start..].iter().copied().filter(keep);
                    if !kept.clone().map(|key| previous.ranks[&key]).is_sorted() {
                        let mut ordered: Vec<_> = kept.collect();
                        ordered.sort_unstable_by_key(|key| previous.ranks[key]);
                        for ((key, owner), prior) in photos[start..].iter_mut().zip(&mut owners[start..])
                            .filter(|(key, _)| keep(key)).zip(ordered)
                        {
                            *key = prior;
                            *owner = self.nodes[&prior.folder].record.folder;
                        }
                    }
                }
                let states = folders.iter().map(|ix| (*ix,self.nodes[ix].record.state)).collect();
                slices.push(Slice { root: run.root, name: self.folder_name(run.root), merged: run.merged,
                    place, category, holder: holder.map(|h| self.folder_name(h)), parts, shape: Shape::Combined,
                    ranks: start..photos.len(), folders, date_span: span,
                    dates_settled: dates_settled && (!run.merged || settled), states });
            }
        }
        let order = if rebuild {
            self.order_builds += 1;
            let ranks = photos.iter().enumerate().map(|(i,k)| (*k,i)).collect();
            let folder_slices = Arc::new(slices.iter().enumerate().flat_map(|(i, slice)|
                slice.folders.iter().map(move |&folder| (folder, i))).collect());
            RollOrder { multiple_photo_folders: multiple_photo_folders(&photos), photos: Arc::new(photos), owners: Arc::new(owners), ranks: Arc::new(ranks), slices, folder_slices, timeline: None }
        } else {
            let mut order = self.cached_order.take().unwrap();
            for (old,new) in order.slices.iter_mut().zip(slices) {
                old.date_span = new.date_span;
                old.dates_settled = new.dates_settled;
                old.states = new.states;
                // The same folders give the same photos; their dates can have arrived. Paths are kept.
                if old.parts.len() > 1 {
                    let now: HashMap<u32, Option<(i64, i64)>> = new.parts.iter().map(|p| (p.folder, p.span)).collect();
                    if old.parts.iter().any(|p| now.get(&p.folder).is_some_and(|span| *span != p.span)) {
                        old.parts = old.parts.iter().map(|p| Part { span: now.get(&p.folder).copied().unwrap_or(p.span), ..p.clone() }).collect();
                    }
                } else if let (Some(part), Some(new)) = (old.parts.first(), new.parts.first()) {
                    if part.span != new.span { old.parts = Arc::from([Part { span: new.span, ..part.clone() }]); }
                }
            }
            order
        };
        self.order_dirty = false;
        self.cached_order = Some(order.clone());
        let order = self.shown_order(order);
        self.folder_generation = self.generation;
        let layout = FixedCells::with_parts(self.width, self.size, &order.slices.iter().map(|s| s.ranks.clone()).collect::<Vec<_>>(),
            &order.slices.iter().map(|s| matches!(s.shape, Shape::Folder { .. })).collect::<Vec<_>>());
        date_progress.complete = self.nodes.values().filter(|n| self.included(n)).all(|n| n.placement_ready)
            && matches!(self.progress, Progress::Finished | Progress::StoppedNotAnswering) && date_progress.unread == 0;
        self.folder_date_progress = date_progress;
        self.revision += 1;
        RollSnapshot {
            review_list: self.index_for(&order),
            review_counts: self.review_counts(),
            revision: self.revision, layout: CutLayout::Cells(layout),
            content: Arc::new(SnapshotContent {
                order, cut: self.cut, merge_layer: self.merge_layer, folder_sort: self.folder_sort, folder_order: self.folder_order,
                helper_exclusions: self.helper_exclusions(), date_progress, folders: self.nodes.clone(),
                owner_folders: self.owner_folders.clone(),
                progress: self.progress, failed_folders: self.failed_folders(), date_reorders: if sort.0 == SortMethod::Taken { self.settled.len() } else { 0 },
                included_folders: self.included_folders(), order_builds: self.order_builds, expanded: self.expanded.clone(),
                retained_adoptions: self.retained_adoptions(),
            }),
        }
    }
}

/// The last displayed cut of the combined order: kept while the combined photos (the same `Arc`) and the open groups
/// are the same, so a date's arrival in an expanded roll moves no photo and leaves the review index as it is.
pub(super) struct ShownCache {
    combined: Arc<Vec<PhotoKey>>,
    open: Vec<usize>,
    /// Each open group's folders' photo counts, in its parts' order.
    sizes: Vec<Vec<usize>>,
    photos: Arc<Vec<PhotoKey>>,
    owners: Arc<Vec<FolderIx>>,
    ranks: Arc<HashMap<PhotoKey, usize>>,
}

#[cfg(test)]
thread_local! {
    /// How many times an expanded group's photos were put in their folders' order (a counting row).
    pub(super) static SHOWN_CUTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Core {
    /// THE DISPLAYED CUT (the owner, 27 November 2026: "give the user the option to expand them into individual folders
    /// if there's more than one"). Each expanded group of more than one folder becomes its heading (`Shape::Open`, no
    /// tiles, its total) and one slice per folder (`Shape::Folder`) in its parts' order, each folder's photos in the
    /// order the combined group had them: a stable split of the group's own range, so nothing is walked, read or
    /// sorted, and every other slice keeps its range. Linear in the expanded groups' photos, once per change of the
    /// combined order or of the open groups (`ShownCache`).
    fn shown_order(&mut self, combined: RollOrder) -> RollOrder {
        let open: Vec<usize> = if self.expanded.is_empty() { Vec::new() } else {
            combined.slices.iter().enumerate().filter(|(_, s)| s.parts.len() > 1
                && self.nodes.get(&s.root).is_some_and(|n| self.expanded.contains(&n.path, s.category))).map(|(i, _)| i).collect()
        };
        if open.is_empty() {
            self.shown_cache = None;
            return combined;
        }
        if !self.shown_cache.as_ref().is_some_and(|c| Arc::ptr_eq(&c.combined, &combined.photos) && c.open == open) {
            #[cfg(test)]
            SHOWN_CUTS.with(|n| n.set(n.get() + 1));
            let mut photos = (*combined.photos).clone();
            let mut owners = (*combined.owners).clone();
            let mut ranks = (*combined.ranks).clone();
            let mut sizes = Vec::with_capacity(open.len());
            for &i in &open {
                let s = &combined.slices[i];
                let at: HashMap<u32, usize> = s.parts.iter().enumerate().map(|(j, p)| (p.folder, j)).collect();
                let mut folders: Vec<Vec<usize>> = vec![Vec::new(); s.parts.len()];
                for rank in s.ranks.clone() {
                    // Every photo's folder is one of the group's parts (both come from the same visible rows).
                    folders[at.get(&combined.photos[rank].folder).copied().unwrap_or(0)].push(rank);
                }
                sizes.push(folders.iter().map(Vec::len).collect());
                for (to, from) in s.ranks.clone().zip(folders.into_iter().flatten()) {
                    photos[to] = combined.photos[from];
                    owners[to] = combined.owners[from];
                    ranks.insert(photos[to], to);
                }
            }
            self.shown_cache = Some(ShownCache { combined: combined.photos.clone(), open: open.clone(), sizes,
                photos: Arc::new(photos), owners: Arc::new(owners), ranks: Arc::new(ranks) });
        }
        let cache = self.shown_cache.as_ref().expect("made above");
        let mut slices = Vec::with_capacity(combined.slices.len() + open.iter().map(|&i| combined.slices[i].parts.len()).sum::<usize>());
        let mut next = open.iter().zip(&cache.sizes).peekable();
        for (i, s) in combined.slices.into_iter().enumerate() {
            let Some((_, sizes)) = next.next_if(|&(&o, _)| o == i) else {
                slices.push(s);
                continue;
            };
            let group = slices.len();
            let mut at = s.ranks.start;
            // Folders of the group that give no photos (still being read, say) stay with its heading.
            let quiet = s.folders.iter().copied().filter(|f| !s.parts.iter().any(|p| p.folder == *f)).collect();
            slices.push(Slice { ranks: at..at, folders: quiet, states: Vec::new(), shape: Shape::Open { photos: s.ranks.len() }, ..s.clone() });
            for (part, (p, &size)) in s.parts.iter().zip(sizes).enumerate() {
                slices.push(Slice { ranks: at..at + size, folders: vec![p.folder], date_span: p.span,
                    states: s.states.iter().filter(|(f, _)| *f == p.folder).cloned().collect(),
                    shape: Shape::Folder { group, part }, ..s.clone() });
                at += size;
            }
        }
        let folder_slices = Arc::new(slices.iter().enumerate().flat_map(|(i, slice)|
            slice.folders.iter().map(move |&folder| (folder, i))).collect());
        RollOrder { multiple_photo_folders: combined.multiple_photo_folders, photos: cache.photos.clone(), owners: cache.owners.clone(),
            ranks: cache.ranks.clone(), slices, folder_slices, timeline: None }
    }
}

/// The retained photo list can have different members from the live roll. Its worker uses the
/// same run builder over those records and keeps only the keys present in its working list, cut with the same expanded
/// groups as the roll it came from.
pub(crate) fn retained_order(nodes: &BTreeMap<u32, Node>, visible: impl Fn(PhotoKey) -> bool, layer: MergeLayer, sort: PhotoSort,
    folder_order: FolderOrder, basis: RetainedFolderOrder<'_>) -> RollOrder {
    let mut core = Core::new(1.0, CellSize::MEDIUM);
    core.nodes = nodes.clone();
    core.expanded = basis.expanded.clone();
    core.merge_layer = layer;
    core.folder_sort = sort;
    core.folder_order = folder_order;
    core.progress = basis.snapshot.progress;
    if let Some(adoptions) = basis.adoptions {
        core.adopted_dates = adoptions.dates.clone();
        core.initial_dates_settled = adoptions.initial_dates_settled;
        if let Some(previous) = basis.previous {
            core.settled.extend(previous.slices.iter().filter(|slice| slice.dates_settled).map(|slice| slice.root));
        }
    }
    Arc::unwrap_or_clone(core.build_folder(visible, Some(basis)).content).order
}

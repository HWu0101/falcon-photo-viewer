//! Worker-built Library order and layout. The interface installs a bounded number of prepared
//! records, interning one folder spelling and adopting its buffers, then receives immutable snapshots.
//! RollView supplies the view behind the Library developer flag; tests inject the directory lister.
use crate::{
    head_service::PhotoKey,
    identity::FolderIx,
    library_record::{DateSlot, FolderRecord, FolderState},
    roll_layout::{CellSize, CutLayout, FixedCells, MonthCards, YearCards, Rect, RollLayout, Viewport},
    wall_clock::WallClock,
};
use falcon_decode::{
    dir_class::Tags,
    walk::{self, FolderResult, Lister, WalkConfig, WalkControl, WalkEnd},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    thread,
};

#[cfg(test)]
use std::time::Duration;

pub(crate) type PhotoSort = (crate::support::SortMethod, bool);
mod file_selection;
use file_selection::Publications;
pub(crate) use file_selection::{FilePhoto, FileScope, FileSelection, MarkOrigin, MarkPhoto, MarkSelection, SelectionPublication};
#[cfg(test)]
pub(crate) use file_selection::FixturePublications;
mod timeline;
mod covers;
#[cfg(test)]
pub(crate) use timeline::DAY_SUMMARY_ROWS;
mod folder;
mod settle_log;
mod first_photo;
pub(crate) use first_photo::DatesAwaited;
mod counts;
mod close_rotations;
pub(crate) use close_rotations::CloseRotations;
pub(crate) mod arrivals;
mod take_in;
pub(crate) use take_in::TakeIn;
mod review_index;
pub(crate) mod managed_turns;
#[allow(unused_imports)] // Interfaces consume these entries when the Review panel is mounted.
pub(crate) use review_index::{ReviewFilter, ReviewList, ReviewRow};
use review_index::{LocalReview, MARKS};
pub(crate) const REVIEW_MARKS: u8 = MARKS;
pub(crate) const REVIEW_TURNS: u8 = review_index::TURNS;
#[cfg(test)]
mod review_index_tests;
#[cfg(test)]
mod counts_tests;
#[allow(unused_imports)] // The title bar consumes CountState with the backend entry.
pub(crate) use counts::{CountState, ReviewCounts, ReviewPage};
#[cfg(test)]
mod measurement;
pub(crate) use folder::{FolderOrder, FolderOrderMethod, MergeLayer, RetainedAdoptions, RetainedFolderOrder, retained_order};
#[allow(unused_imports)] // Public engine types are consumed by the upcoming interface caller.
pub(crate) use timeline::{retained_timeline_order, CalendarGroup, CalendarGroups, Cut, TimelineIndex, TimelineLevel, DateProgress, TileDateState};

pub(crate) const INSTALL_PER_FRAME: usize = 4;
#[cfg(test)]
thread_local! { static MODEL_ROWS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
#[cfg(test)]
thread_local! {
    pub(crate) static HOLD_WALK_END: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(crate) static HELD_WALK_END: std::cell::Cell<Option<Progress>> = const { std::cell::Cell::new(None) };
}
#[cfg(test)]
fn count_model_rows(n: usize) {
    MODEL_ROWS.with(|v| v.set(v.get() + n));
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Progress {
    Walking,
    Finished,
    StoppedNotAnswering,
    Cancelled,
}
struct Prepared {
    ix: u32,
    parent: Option<u32>,
    path: Arc<PathBuf>,
    children: usize,
    record: FolderRecord<()>,
    number_plan: Arc<falcon_decode::TileNumberPlan>,
}
impl Prepared {
    fn from_walk(result: FolderResult, remember_paths: bool) -> (Self, Vec<(usize, PathBuf)>) {
        let FolderResult {
            ix,
            parent,
            path,
            tags,
            state,
            ..
        } = result;
        let mut primary_paths = Vec::new();
        let (record, children, number_plan) = match state {
            walk::FolderState::Complete(folder) => {
                let plan = crate::support::plan_from_shots(&folder.scan.shots);
                let record = FolderRecord::prepare(tags, &folder.scan);
                if remember_paths {
                    primary_paths = folder.scan.shots.into_iter().enumerate().filter_map(|(row, shot)| {
                        let primary = shot.jpg.filter(|_| shot.has_jpg).or(shot.raw)?;
                        // DiskLister supplies entries in this directory. An injected listing can
                        // use another parent; compact records always resolve the leaf under path.
                        let primary = if primary.parent().map(|p| p.as_os_str()) == Some(path.as_os_str()) {
                            primary
                        } else {
                            path.join(primary.file_name().unwrap_or(primary.as_os_str()))
                        };
                        Some((row, primary))
                    }).collect();
                }
                (record, folder.subfolders, Arc::new(plan))
            }
            state => {
                let state = match state {
                    walk::FolderState::InTheCloud => FolderState::InTheCloud,
                    walk::FolderState::NotLookedInto => FolderState::NotLookedInto,
                    walk::FolderState::NotAnswering => FolderState::NotAnswering,
                    walk::FolderState::Failed(e) => FolderState::Failed(e),
                    walk::FolderState::Passed(k) => FolderState::Passed(k),
                    walk::FolderState::Complete(_) => unreachable!(),
                };
                (FolderRecord::empty((), tags, state), 0, Arc::default())
            }
        };
        (Self {
            ix: ix.try_into().expect("folder count fits u32"),
            parent: parent.map(|p| p as u32),
            path: Arc::new(path),
            children,
            record,
            number_plan,
        }, primary_paths)
    }
    fn adopt(self) -> Node {
        let folder = FolderIx::of(self.path.to_string_lossy().as_ref());
        self.with_owner(folder)
    }

    fn with_owner(self, folder: FolderIx) -> Node {
        Node {
            ix: self.ix,
            parent: self.parent,
            path: self.path,
            children: self.children,
            record: Arc::new(self.record.adopt(folder)),
            number_plan: self.number_plan,
            fallback: Arc::from([]),
            month_fallback: Arc::new(HashMap::new()), dates_at_listing: false, placement_ready: false,
        }
    }
}
#[derive(Clone)]
pub(crate) struct Node {
    pub(crate) ix: u32,
    pub(crate) parent: Option<u32>,
    pub(crate) path: Arc<PathBuf>,
    pub(crate) children: usize,
    pub(crate) record: Arc<FolderRecord>,
    /// The grid's per-folder number choice, made once on the walk worker, shared by snapshots.
    pub(crate) number_plan: Arc<falcon_decode::TileNumberPlan>,
    pub(crate) fallback: Arc<[i64]>,
    month_fallback: Arc<HashMap<u32, i64>>,
    placement_ready: bool,
    /// Capture dates already available when this listing arrived can order it on its first frame.
    dates_at_listing: bool,
}
impl Node {
    #[cfg(test)]
    pub(crate) fn saving_fixture(ix: u32, path: PathBuf, shots: &[falcon_decode::Shot]) -> Self {
        let folder = FolderIx::of(path.to_str().unwrap());
        let record = FolderRecord::from_shots(folder, Tags::NONE, shots, |_| None);
        Self { ix, parent: None, path: Arc::new(path), children: 0, record: Arc::new(record),
            number_plan: Arc::default(), fallback: Arc::from([]), month_fallback: Arc::default(),
            placement_ready: false, dates_at_listing: false }
    }

    pub(crate) fn record_listing_date_readiness(&mut self) {
        self.dates_at_listing = (0..self.record.len()).all(|row|
            self.record.picture_cloud(row) || self.record.date(row) != DateSlot::Unread);
    }
    /// Folder's merged order and cover selection retain the local photo's provisional month bound.
    pub(crate) fn absent_time(&self, row: usize) -> i64 {
        if self.record.date(row) == DateSlot::KnownAbsent && !self.record.picture_cloud(row) {
            if let Some(&time) = self.month_fallback.get(&(row as u32)) { return time; }
        }
        self.fallback[row]
    }
    pub(crate) fn date_key(&self, row: usize) -> i64 {
        self.record.date_key(row, self.absent_time(row))
    }
}
mod reveal;
pub(crate) use reveal::{RevealTree, revealed_snapshot, read_revealed_dates};

/// One completed pure-placement folder. Exact samples arrive through the ordinary Dates command.
#[derive(Default)]
pub(crate) struct PlacementFolder {
    pub(crate) folder: u32,
    pub(crate) estimates: Vec<(u32, i64, bool)>,
    pub(crate) month_bounds: Vec<(u32, i64)>,
}
enum Arrival {
    Folder(Prepared),
    Adopted(Prepared),
    Members(arrivals::Members),
    Progress(Progress),
}
enum Command {
    Install(Node),
    Adopt(Node),
    Members(arrivals::Members),
    Dates(Vec<(PhotoKey, DateSlot, u8)>),
    Placement(Vec<PlacementFolder>),
    ReviewPage(ReviewPage),
    #[cfg(test)] CountEdits(u32, u64, Vec<(u32, u8)>),
    LocalReview(LocalReview),
    ManagerTurn(FolderIx, String, u8),
    BeforeWalk(HashMap<FolderIx, HashMap<String, u8>>),
    ManagerTurns(u32, Arc<managed_turns::TurnChanges>),
    Marks(u32, Vec<(u32, u8)>),
    Layout(Viewport, CellSize),
    Filter(bool),
    MergeLayer(MergeLayer),
    Expanded(Arc<Expanded>),
    FolderSort(PhotoSort),
    FolderOrder(FolderOrder),
    TimelineSort(PhotoSort),
    ShareOrder(mpsc::Sender<Arc<RollSnapshot>>),
    Cut(Cut),
    View(timeline::ViewUpdate),
    Progress(Progress),
    Retire(Arc<RollSnapshot>),
    #[cfg(test)] Measure(crate::roll_measure::Memory, mpsc::Sender<crate::roll_measure::Memory>),
}
/// Which of a shoot's groups a Folder slice is (the owner, 27 November 2026: "if one does not care about paths, then
/// why keep the slash at all? just naming it's category would give enough information"). A run gives its groups in
/// this order: its own photos, its Picks (the full-size copies, in a Picks folder at any depth), its Exports (every
/// folder with a Falcon export record, its own and those inside Picks, as ONE group).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Category {
    Own,
    Picks,
    Exports,
}
impl Category {
    pub(crate) const ALL: [Self; 3] = [Self::Own, Self::Picks, Self::Exports];
    fn bit(self) -> u8 { 1 << self as u8 }
}

/// One folder that gives a group photos: the hint's count, the tooltip's line and, expanded, its own heading.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Part {
    pub(crate) folder: u32,
    /// Its path from the folder that holds the group, with slashes: "/" for that folder itself, "/ day1",
    /// "/ Picks / export" (the owner, 27 November 2026: "in the expanded view the path does matter so the slash should
    /// stay").
    pub(crate) path: Arc<str>,
    pub(crate) photos: usize,
    pub(crate) span: Option<(i64, i64)>,
}

/// How a group stands in the roll: combined (one heading, its photos mixed), or expanded into its folders (the owner,
/// 27 November 2026: "give the user the option to expand them into individual folders if there's more than one"):
/// the group's own heading stays on top with no tiles of its own (`Open`, its total), then one slice per folder
/// (`Folder`: `group` is the `Open` slice's index, `part` the folder's place in `parts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    Combined,
    Open { photos: usize },
    Folder { group: usize, part: usize },
}

/// The groups the person has expanded, by the full path of the group's folder and the group's category. Kept by the
/// interface while Falcon runs (`roll_groups`), never saved (the owner's pick, 27 November 2026: "Until Falcon
/// closes"); each roll's worker gets a copy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Expanded(HashMap<PathBuf, u8>);
impl Expanded {
    pub(crate) fn contains(&self, folder: &std::path::Path, category: Category) -> bool {
        self.0.get(folder).is_some_and(|bits| bits & category.bit() != 0)
    }
    /// Expands a combined group, or combines an expanded one.
    pub(crate) fn toggle(&mut self, folder: &std::path::Path, category: Category) {
        let bits = self.0.entry(folder.to_path_buf()).or_default();
        *bits ^= category.bit();
        if *bits == 0 { self.0.remove(folder); }
    }
    pub(crate) fn is_empty(&self) -> bool { self.0.is_empty() }
}

#[derive(Clone, Debug)]
#[cfg_attr(test, derive(PartialEq))]
pub(crate) struct Slice {
    pub(crate) root: u32,
    pub(crate) name: Arc<str>,
    /// True when a folder shares its run with its descendants (`first_photo.rs` reads which folders the first group's
    /// run holds).
    pub(crate) merged: bool,
    /// Root-relative folder names, excluding the roll root itself; ready for headings/notices.
    pub(crate) place: Arc<[Arc<str>]>,
    /// Which of its run's groups this is.
    pub(crate) category: Category,
    /// The name of the folder that holds the group (the shoot): the floating heading's bold part for Picks and
    /// Exports. `None` when no folder of the roll holds it (Picks opened as the Library's own folder).
    pub(crate) holder: Option<Arc<str>>,
    /// The group's folders that give it photos, in the Library's folder order (the folders' order setting; a folder
    /// before the folders inside it). Shared by the slices of an expanded group.
    pub(crate) parts: Arc<[Part]>,
    pub(crate) shape: Shape,
    pub(crate) ranks: Range<usize>,
    pub(crate) folders: Vec<u32>,
    pub(crate) date_span: Option<(i64, i64)>,
    pub(crate) dates_settled: bool,
    /// Keep failed/cloud/permission states distinct. The frontend supplies their wording.
    pub(crate) states: Vec<(u32, FolderState)>,
}
#[derive(Clone)]
pub(crate) struct RollOrder {
    /// True when visible photos belong to at least two folders, including inside one merged run.
    pub(crate) multiple_photo_folders: bool,
    pub(crate) photos: Arc<Vec<PhotoKey>>,
    pub(crate) owners: Arc<Vec<FolderIx>>,
    pub(crate) ranks: Arc<HashMap<PhotoKey, usize>>,
    pub(crate) slices: Vec<Slice>,
    /// The worker's folder-to-slice ownership; one lookup supplies a hovered photo's folder heading.
    pub(crate) folder_slices: Arc<HashMap<u32, usize>>,
    pub(crate) timeline: Option<Arc<TimelineIndex>>,
}
/// The OFF-to-ON difference of the helper filter, independent of its current setting.
/// Photos are record rows (RAW+JPEG pairs count once); folders need not contain photos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HelperExclusions {
    pub(crate) folders: usize,
    pub(crate) photos: usize,
}
impl HelperExclusions {
    fn for_record(record: &FolderRecord) -> Self {
        let tags = record.tags;
        // Count only folders the option could remove. Picks has its own subtotal for Folder.
        if !included_folder_kind(tags, Cut::Folder) {
            return Self::default();
        }
        let folders = usize::from(is_helper_folder(tags));
        let photos = if folders != 0 { record.len() }
            else { (0..record.len()).filter(|&row| record.hidden_system(row)).count() };
        Self { folders, photos }
    }
}

fn is_helper_folder(tags: Tags) -> bool {
    [Tags::HELPER, Tags::SYSTEM, Tags::HIDDEN].iter().any(|t| tags.contains(*t))
}

fn picks_in_cut(cut: Cut) -> bool {
    cut == Cut::Folder
}

/// Folder shows the full-size Picks copies in their own group. Timeline keeps the originals and
/// Falcon exports at their dates. Rejected and unrecorded folders inside Picks stay out.
fn included_folder_kind(tags: Tags, cut: Cut) -> bool {
    if tags.contains(Tags::REJECTED) {
        false
    } else if tags.contains(Tags::PICKS) {
        picks_in_cut(cut)
    } else {
        !tags.contains(Tags::FALCON_OWN) || tags.contains(Tags::EXPORT)
    }
}
#[derive(Clone)]
pub(crate) struct RollSnapshot {
    pub(crate) revision: u64,
    pub(crate) layout: CutLayout,
    pub(crate) content: Arc<SnapshotContent>,
    pub(crate) review_counts: ReviewCounts,
    pub(crate) review_list: ReviewList,
}
/// A resize changes pixel geometry and its presentation revision only. Orders, folder records
/// and the inclusion map stay shared even while the worker is publishing another walk.
#[derive(Clone)]
pub(crate) struct SnapshotContent {
    pub(crate) order: RollOrder,
    pub(crate) cut: Cut,
    pub(crate) merge_layer: MergeLayer,
    pub(crate) folder_sort: PhotoSort,
    pub(crate) folder_order: FolderOrder,
    pub(crate) date_progress: DateProgress,
    pub(crate) folders: BTreeMap<u32, Node>,
    pub(crate) owner_folders: Arc<HashMap<FolderIx, u32>>,
    pub(crate) progress: Progress,
    /// Worker-counted folder failures; reading progress on the interface never scans the tree.
    pub(crate) failed_folders: usize,
    /// Accumulated on the model worker as folders arrive; `progress` says when discovery ends.
    pub(crate) helper_exclusions: HelperExclusions,
    /// Folder: merged runs that completed their date reorder. Timeline: resting-view/whole-read reorders. Read by the
    /// diagnostic settle line (`settle_log.rs`) and the tests.
    pub(crate) date_reorders: usize,
    pub(crate) included_folders: HashSet<u32>,
    #[cfg_attr(not(test), expect(dead_code, reason = "read only by the tests"))]
    pub(crate) order_builds: usize,
    /// The expanded groups this order was cut with (the opening worker cuts a retained list the same way).
    pub(crate) expanded: Arc<Expanded>,
    /// The folder order's take-in facts, held by the photo view with the records it can sort again.
    pub(crate) retained_adoptions: Option<RetainedAdoptions>,
}
impl std::ops::Deref for RollSnapshot {
    type Target = SnapshotContent;
    fn deref(&self) -> &SnapshotContent { &self.content }
}
#[cfg(test)]
impl std::ops::DerefMut for RollSnapshot {
    fn deref_mut(&mut self) -> &mut SnapshotContent { Arc::make_mut(&mut self.content) }
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Anchor {
    pub(crate) photo: PhotoKey,
    pub(crate) offset: f64,
}
impl RollSnapshot {
    pub(crate) fn anchor(&self, scroll: f64, view_height: f64) -> Option<Anchor> {
        self.anchor_for(scroll, view_height, None, None)
    }
    /// Pointer position is in the viewport. An outlined photo wins while visible; otherwise use
    /// the first complete tile. The caller carries this photo across switches until it leaves view.
    pub(crate) fn anchor_for(&self, scroll: f64, view_height: f64,
        outlined: Option<PhotoKey>, pointer: Option<(f64, f64)>) -> Option<Anchor> {
        let visible = |rank: usize| self.layout.tile_rect(rank)
            .is_some_and(|r| r.y < scroll + view_height && r.y + r.h > scroll);
        let pointed = pointer.and_then(|(x, y)| self.layout.tile_at(x, scroll + y));
        let outlined = outlined.and_then(|p| self.item_for(p).filter(|&r| visible(r)).map(|r| (p, r)));
        let rows = self.layout.rows_in(scroll..scroll + view_height);
        let first = rows.iter().find(|r| r.rect.y >= scroll && r.rect.y + r.rect.h <= scroll + view_height)
            .or_else(|| rows.first()).map(|r| r.ranks.start);
        let rank = pointed.or(outlined.map(|(_, r)| r)).or(first)?;
        Some(Anchor {
            // Keep the actual anchor photo while its card remains in view. Replacing it
            // with that card's first photo would lose the person's place on the way down.
            photo: outlined.filter(|(_, r)| *r == rank).map(|(p, _)| p).or_else(|| self.photo_for_item(rank))?,
            offset: self.layout.tile_rect(rank)?.y - scroll,
        })
    }
    /// Constant-time reverse lookup from a photo to its calendar group.
    pub(crate) fn group_for(&self, photo: PhotoKey) -> Option<usize> {
        let Cut::Timeline(level) = self.cut else { return None };
        self.order.timeline.as_ref()?.at_level(level).group_at(*self.order.ranks.get(&photo)?)
    }
    #[cfg(test)]
    pub(crate) fn restore(&self, anchor: Anchor, view_height: f64) -> Option<f64> {
        Some(
            (self.photo_rect(anchor.photo)?.y - anchor.offset)
                .clamp(0.0, (self.layout.height() - view_height).max(0.0)),
        )
    }
    pub(crate) fn cards(&self) -> bool {
        matches!(self.cut, Cut::Timeline(TimelineLevel::Months | TimelineLevel::Years))
    }
    pub(crate) fn card_groups(&self) -> Option<&CalendarGroups> {
        let Cut::Timeline(level @ (TimelineLevel::Months | TimelineLevel::Years)) = self.cut else { return None };
        Some(self.order.timeline.as_ref()?.at_level(level))
    }
    pub(crate) fn item_for(&self, photo: PhotoKey) -> Option<usize> {
        if self.cards() { self.group_for(photo) } else { self.order.ranks.get(&photo).copied() }
    }
    pub(crate) fn item_count(&self) -> usize {
        match self.cut {
            Cut::Timeline(level @ (TimelineLevel::Months | TimelineLevel::Years)) =>
                self.order.timeline.as_ref().map_or(0, |index| index.at_level(level).groups.len()),
            _ => self.order.photos.len(),
        }
    }
    pub(crate) fn photo_for_item(&self, item: usize) -> Option<PhotoKey> {
        self.order.photos.get(self.photo_range(item..item.checked_add(1)?).start).copied()
    }
    pub(crate) fn photo_rect(&self, photo: PhotoKey) -> Option<Rect> {
        self.layout.tile_rect(self.item_for(photo)?)
    }
    /// Visible rows use item ranks; date work and photo opening always use photo ranks.
    pub(crate) fn photo_range(&self, items: Range<usize>) -> Range<usize> {
        let end = items.end.min(self.item_count());
        let start = items.start.min(end);
        if let Cut::Timeline(level @ (TimelineLevel::Months | TimelineLevel::Years)) = self.cut {
            let Some(index) = self.order.timeline.as_ref() else { return 0..0 };
            let groups = &index.at_level(level).groups;
            let a = groups.get(start).map_or(self.order.photos.len(), |g| g.ranks.start);
            let b = if start == end { a } else { groups[end - 1].ranks.end };
            a..b
        } else { start..end }
    }
}
pub(crate) type SharedOrder = mpsc::Receiver<Arc<RollSnapshot>>;

pub(crate) fn multiple_photo_folders(photos: &[PhotoKey]) -> bool {
    photos.first().is_some_and(|first| photos.iter().any(|p| p.folder != first.folder))
}

struct Core {
    share_order: Option<mpsc::Sender<Arc<RollSnapshot>>>,
    nodes: BTreeMap<u32, Node>,
    counts: HashMap<u32, counts::FolderCount>,
    review_index: ReviewList,
    indexed_order: std::sync::Weak<Vec<PhotoKey>>,
    owner_folders: Arc<HashMap<FolderIx, u32>>,
    early_turns: HashMap<FolderIx, HashMap<String, u8>>,
    review_dirty: HashSet<PhotoKey>,
    review_revision: u64,
    local_sequence: u64,
    count_total: counts::Aggregate,
    count_changed: bool,
    badge_changed: bool,
    helper_exclusions: HelperExclusions,
    picks_helper_exclusions: HelperExclusions,
    width: Viewport,
    size: CellSize,
    hide_helpers: bool,
    merge_layer: MergeLayer,
    folder_sort: PhotoSort,
    folder_order: FolderOrder,
    folder_dates: HashMap<u32, folder::SubtreeDate>,
    initial_dates_settled: bool,
    /// First appended row still using a provisional date in each physical folder.
    appended_dates: HashMap<u32, usize>,
    members_changed: bool,
    adopted_dates: Arc<folder::AdoptedDates>,
    siblings_dirty: bool,
    folder_date_progress: DateProgress,
    timeline_sort: PhotoSort,
    clock: WallClock,
    settled: HashSet<u32>,
    revision: u64,
    progress: Progress,
    /// The Folder order with every group combined. The displayed order is cut from it (`folder::shown_order`).
    cached_order: Option<RollOrder>,
    expanded: Arc<Expanded>,
    /// The last displayed cut of `cached_order`, reused while neither it nor the open groups changed.
    shown_cache: Option<folder::ShownCache>,
    order_dirty: bool,
    order_builds: usize,
    cut: Cut,
    generation: u64,
    folder_generation: u64,
    timeline_cache: Option<(u64, RollOrder)>,
    timeline_dirty: bool,
    cover_dirty: HashSet<PhotoKey>,
    date_view: Option<timeline::DateView>,
    timeline_had_unread: bool,
    timeline_complete: bool,
    first_view_settled: bool,
    timeline_reorders: usize,
    /// The diagnostic `library: order settled` line's watch (`settle_log.rs`).
    settle_watch: settle_log::SettleWatch,
    /// Tests: where the settle line goes instead of the log; `Some` also turns the watch on.
    #[cfg(test)]
    settle_lines: Option<Vec<String>>,
}
impl Core {
    fn new(width: impl Into<Viewport>, size: CellSize) -> Self {
        let width = width.into();
        Self {
            share_order: None,
            nodes: BTreeMap::new(),
            counts: HashMap::new(), review_index: Default::default(), indexed_order: Default::default(), owner_folders: Default::default(), early_turns: Default::default(), review_dirty: Default::default(), review_revision: 0, local_sequence: 0, count_total: Default::default(), count_changed: false, badge_changed: false,
            helper_exclusions: HelperExclusions::default(),
            picks_helper_exclusions: HelperExclusions::default(),
            width,
            size,
            hide_helpers: false,
            merge_layer: MergeLayer::default(),
            folder_sort: (crate::support::SortMethod::Name, false),
            folder_order: FolderOrder::default(),
            folder_dates: HashMap::new(),
            initial_dates_settled: false,
            appended_dates: HashMap::new(),
            members_changed: false,
            adopted_dates: Arc::default(),
            siblings_dirty: false,
            folder_date_progress: DateProgress::default(),
            timeline_sort: (crate::support::SortMethod::Taken, false),
            clock: WallClock::default(),
            settled: HashSet::new(),
            revision: 0,
            progress: Progress::Walking,
            cached_order: None,
            expanded: Arc::default(),
            shown_cache: None,
            order_dirty: true,
            order_builds: 0,
            cut: Cut::Folder, generation: 0, folder_generation: 0, timeline_cache: None,
            timeline_dirty: true, cover_dirty: HashSet::new(), date_view: None, timeline_had_unread: false,
            timeline_complete: false, first_view_settled: false, timeline_reorders: 0,
            settle_watch: settle_log::SettleWatch::Unknown,
            #[cfg(test)]
            settle_lines: None,
        }
    }
    fn install(&mut self, node: Node) {
        self.install_listing(node, false);
    }

    fn install_listing(&mut self, mut node: Node, extending: bool) {
        #[cfg(test)]
        count_model_rows(node.record.len());
        self.generation += 1;
        self.timeline_dirty = true;
        let adopted = self.adopted_dates.root_of(&node);
        let existing = self.nodes.contains_key(&node.ix);
        if !extending {
            if let Some(root) = adopted {
                Arc::make_mut(&mut self.adopted_dates).install(root, &node);
            } else {
                self.initial_dates_settled = false;
            }
        }
        if extending && self.folder_sort.0 == crate::support::SortMethod::Taken {
            self.members_changed = true;
        } else {
            self.order_dirty |= existing || adopted.is_none();
        }
        node.fallback = (0..node.record.len())
            .map(|i| node.record.modified(i).map_or(0, |t| self.clock.secs(t)))
            .collect();
        node.record_listing_date_readiness();
        node.placement_ready |= node.dates_at_listing;
        // Count once per listing. Keep the Picks subtotal for cuts that include those copies.
        let added = HelperExclusions::for_record(&node.record);
        let is_picks = node.record.tags.contains(Tags::PICKS);
        let ix = node.ix;
        let before = self.contribution(ix);
        Arc::make_mut(&mut self.owner_folders).insert(node.record.folder, ix);
        if let Some(old) = self.nodes.insert(node.ix, node) {
            if let Some(count) = self.counts.get_mut(&ix) {
                count.relist(&old.record, &self.nodes[&ix].record);
            }
            let removed = HelperExclusions::for_record(&old.record);
            let counts = self.helper_exclusion_slot(old.record.tags.contains(Tags::PICKS));
            counts.folders -= removed.folders;
            counts.photos -= removed.photos;
        }
        self.replace_contribution(ix, before);
        let counts = self.helper_exclusion_slot(is_picks);
        counts.folders += added.folders;
        counts.photos += added.photos;
        if let Some(early) = self.early_turns.remove(&self.nodes[&ix].record.folder) {
            self.manager_turns(ix, early.iter());
        }
    }
    fn manager_turns<'a>(&mut self, ix: u32, changes: impl Iterator<Item=(&'a String, &'a u8)>) {
        let Some(node) = self.nodes.get(&ix) else { return };
        let rows: Vec<_> = changes.filter_map(|(name, &value)| Some((node.record.named_row(name)?, (value & 3) << 5))).collect();
        if !rows.is_empty() {
            self.apply(Command::LocalReview(LocalReview { ix, record: node.record.clone(), mask: review_index::TURNS,
                rows, sequence: self.local_sequence }));
        }
    }
    fn apply(&mut self, command: Command) -> bool {
        match command {
            #[cfg(test)] Command::Measure(mut m, reply) => { self.measure(&mut m); let _ = reply.send(m); return false; }
            Command::Install(n) => self.install(n),
            Command::Members(members) => {
                let Some(node) = self.nodes.get(&members.ix) else { return false };
                let extended = members.extend(node);
                if extended.record.len() > node.record.len() {
                    self.appended_dates.entry(node.ix).or_insert(node.record.len());
                }
                self.install_listing(extended, true);
            }
            Command::Adopt(n) => {
                if self.nodes.contains_key(&n.ix) || self.owner_folders.contains_key(&n.record.folder) {
                    return false;
                }
                let Some(parent) = n.parent.and_then(|ix| self.nodes.get_mut(&ix)) else { return false };
                if parent.ix >= n.ix || parent.record.state != FolderState::Complete { return false; }
                parent.children += 1;
                Arc::make_mut(&mut self.adopted_dates).begin(n.ix);
                self.install(n);
            }
            Command::Dates(values) => {
                self.generation += u64::from(!values.is_empty());
                // Clone a snapshot-held record at most once per folder, never once per answer.
                let mut grouped: BTreeMap<u32, Vec<_>> = BTreeMap::new();
                for (key, date, shape) in values {
                    grouped
                        .entry(key.folder)
                        .or_default()
                        .push((key.row, date, shape));
                }
                for (ix, values) in grouped {
                    if let Some(n) = self.nodes.get_mut(&ix) {
                        let record = Arc::make_mut(&mut n.record);
                        for (row, date, shape) in values {
                            if (row as usize) < record.len() {
                                record.set_date(row as usize, date);
                                record.set_aspect(row as usize, shape);
                            }
                        }
                    }
                }
            }
            Command::Placement(folders) => {
                let (mut changed, mut bounded) = (false, false);
                self.generation += u64::from(!folders.is_empty());
                for placed in folders {
                    if let Some(n) = self.nodes.get_mut(&placed.folder) {
                        let record = Arc::make_mut(&mut n.record);
                        for (row, time, unsure) in placed.estimates {
                            let row = row as usize;
                            if row < record.len() && record.date(row) == DateSlot::Unread && !record.picture_cloud(row) {
                                record.set_estimate(row, time, unsure);
                                changed = true;
                            }
                        }
                        let bounds = Arc::make_mut(&mut n.month_fallback);
                        for (row, time) in placed.month_bounds {
                            if (row as usize) < record.len() && !record.picture_cloud(row as usize)
                                && matches!(record.date(row as usize), DateSlot::Unread | DateSlot::KnownAbsent) {
                                bounded |= bounds.insert(row, time) != Some(time);
                            }
                        }
                        n.placement_ready = true;
                    }
                }
                // Initial placement records are D4(c)'s record arrival. Publish their first
                // keys once; individual sample/quiet Dates commands still never dirty the order.
                self.timeline_dirty |= changed && self.timeline_sort.0 == crate::support::SortMethod::Taken;
                self.order_dirty |= bounded && self.folder_sort.0 == crate::support::SortMethod::Taken;
            }
            #[cfg(test)]
            Command::CountEdits(ix, listing, rows) => {
                let Some(n) = self.nodes.get(&ix).filter(|n| n.record.listing_read == listing) else { return false };
                return self.apply(Command::LocalReview(LocalReview { ix, record: n.record.clone(), mask: MARKS, rows, sequence: self.local_sequence }));
            }
            Command::BeforeWalk(early) => {
                for (owner, rows) in early {
                    if let Some(&ix) = self.owner_folders.get(&owner).filter(|&&ix| self.nodes[&ix].record.folder == owner) {
                        self.manager_turns(ix, rows.iter());
                    } else { self.early_turns.entry(owner).or_default().extend(rows); }
                }
                return false;
            }
            Command::ManagerTurn(owner, name, value) => {
                if let Some(&ix) = self.owner_folders.get(&owner) {
                    if self.nodes[&ix].record.folder == owner {
                        self.manager_turns(ix, std::iter::once((&name, &value)));
                    }
                }
                return false;
            }
            Command::ManagerTurns(ix, changes) => {
                self.manager_turns(ix, changes.latest().iter().map(|(&k, v)| (k, v)));
                return false;
            }
            Command::LocalReview(edit) => {
                self.local_sequence = edit.sequence;
                self.count_changed = true;
                let Some(n) = self.nodes.get(&edit.ix).filter(|n| n.record.folder == edit.record.folder) else { return false };
                let before = self.contribution(edit.ix);
                let count = self.counts.entry(edit.ix).or_default();
                for &(old, value) in &edit.rows {
                    if let Some(row) = edit.row_in(&n.record, old) {
                        count.edit(&n.record, self.revision + 1, row, edit.mask, value);
                        self.review_dirty.insert(PhotoKey { folder: edit.ix, row });
                    }
                }
                self.replace_contribution(edit.ix, before);
                return false;
            }
            Command::ReviewPage(page) => {
                let ix = page.folder;
                let Some(n) = self.nodes.get(&ix).filter(|n| n.record.listing_read == page.listing) else { return false };
                let before = self.contribution(ix);
                let count = self.counts.entry(ix).or_default();
                count.visit(|row, _| { self.review_dirty.insert(PhotoKey { folder: ix, row }); });
                count.page(&n.record, &page);
                count.visit(|row, _| { self.review_dirty.insert(PhotoKey { folder: ix, row }); });
                self.replace_contribution(ix, before);
                self.count_changed = true;
                let Some(values) = page.rows else { return false };
                // Shared mark bytes can change without changing the file membership. Only
                // re-publish the order if stars affect that order or this cut's cover.
                let mask = if self.cut != Cut::Folder { 31 } else if self.folder_sort.0 == crate::support::SortMethod::Rating { 7 } else { 0 };
                let rebuild = mask != 0 && values.iter().any(|&(row, bits)| {
                    let record = &self.nodes[&ix].record;
                    (row as usize) < record.len() && record.marks(row as usize) & mask != bits & mask
                });
                let values = values.into_iter().map(|(row, bits)| (row, bits & MARKS)).collect();
                self.apply(Command::Marks(ix, values));
                return rebuild;
            }
            Command::Marks(ix, values) => {
                if let Some(n) = self.nodes.get(&ix) {
                    let record = &n.record;
                    for (row, marks) in values {
                        if (row as usize) < record.len() {
                            let before = record.marks(row as usize);
                            record.set_marks(row as usize, marks);
                            let after = record.marks(row as usize);
                            self.badge_changed |= before != after;
                            if self.folder_sort.0 == crate::support::SortMethod::Rating
                                && before & 7 != after & 7 {
                                self.order_dirty = true;
                            }
                            // Local edits already updated the shared mark byte before this command.
                            // Always invalidate its prepared cover, even when that byte is equal.
                            if self.timeline_cache.is_some() {
                                self.cover_dirty.insert(PhotoKey { folder: ix, row });
                            }
                        }
                    }
                }
            }
            Command::Layout(w, s) => {
                if !w.width.is_finite() || w.width <= 0.0 || !w.scale.is_finite() || w.scale <= 0.0 { return false; }
                self.width = w;
                self.size = s;
                // The caller reflows its displayed snapshot immediately. Use these dimensions
                // the next time content changes without rebuilding the same order for a resize.
                return false;
            }
            Command::Filter(v) => {
                self.timeline_dirty |= self.hide_helpers != v;
                self.generation += u64::from(self.hide_helpers != v);
                self.order_dirty |= self.hide_helpers != v;
                if self.hide_helpers != v {
                    self.hide_helpers = v;
                    self.initial_dates_settled = false;
                    Arc::make_mut(&mut self.adopted_dates).filter_changed();
                    self.recount_reviews();
                }
            }
            Command::ShareOrder(reply) => {
                self.share_order = Some(reply);
                return false;
            }
            Command::TimelineSort(sort) => return self.set_timeline_sort(sort) && self.cut != Cut::Folder,
            Command::FolderOrder(order) => {
                if self.folder_order == order { return false; }
                self.folder_order = order;
                Arc::make_mut(&mut self.adopted_dates).resort();
                self.siblings_dirty = true;
                return self.cut == Cut::Folder;
            }
            Command::FolderSort(sort) => {
                if self.folder_sort == sort { return false; }
                if folder::date_basis(self.folder_sort.0) != folder::date_basis(sort.0) {
                    Arc::make_mut(&mut self.adopted_dates).resort();
                }
                self.folder_sort = sort;
                self.order_dirty = true;
                self.settled.clear();
                return self.cut == Cut::Folder;
            }
            Command::MergeLayer(layer) => {
                if self.merge_layer == layer { return false; }
                self.merge_layer = layer;
                self.order_dirty = true;
                self.settled.clear();
            }
            // Expanding or combining a group cuts the combined order again: nothing is walked, read or sorted.
            Command::Expanded(expanded) => {
                if self.expanded == expanded { return false; }
                self.expanded = expanded;
                return self.cut == Cut::Folder;
            }
            Command::Cut(cut) => {
                self.timeline_dirty |= self.timeline_sort.0 == crate::support::SortMethod::Taken && self.cut != cut && self.timeline_cache.as_ref().is_some_and(|(g, _)| *g != self.generation);
                if self.cut != cut { self.date_view = None; }
                let picks_changed = picks_in_cut(self.cut) != picks_in_cut(cut);
                self.cut = cut;
                if picks_changed { self.recount_reviews(); }
                if cut == Cut::Folder && self.folder_generation != self.generation { self.order_dirty = true; }
            }
            Command::View(view) => return self.set_date_view(view),
            Command::Progress(p) => self.progress = p,
            Command::Retire(old) => {
                drop(old);
                return false;
            }
        }
        true
    }
    fn root_of(&self, mut ix: u32, top: u32) -> u32 {
        while let Some(p) = self.nodes.get(&ix).and_then(|n| n.parent) {
            if p == top {
                break;
            }
            ix = p;
        }
        ix
    }
    /// Which folders of the current cut can contribute photos and counts.
    fn included(&self, n: &Node) -> bool {
        let tags = n.record.tags;
        included_folder_kind(tags, self.cut) && (!self.hide_helpers || !is_helper_folder(tags))
    }
    fn helper_exclusion_slot(&mut self, picks: bool) -> &mut HelperExclusions {
        if picks { &mut self.picks_helper_exclusions } else { &mut self.helper_exclusions }
    }
    fn helper_exclusions(&self) -> HelperExclusions {
        let mut counts = self.helper_exclusions;
        if picks_in_cut(self.cut) {
            counts.folders += self.picks_helper_exclusions.folders;
            counts.photos += self.picks_helper_exclusions.photos;
        }
        counts
    }
    /// Legacy top-level sections for Timeline's equal-date ties, independent of Folder merge layer.
    fn folder_groups(&self) -> Vec<(u32, Vec<u32>)> {
        let Some((&top, _)) = self.nodes.first_key_value() else { return Vec::new() };
        let mut groups: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for &ix in self.nodes.keys() {
            groups.entry(self.root_of(ix, top)).or_default().push(ix);
        }
        let mut roots: Vec<_> = groups.keys().copied().collect();
        roots.sort_by(|a, b| {
            (*a != top)
                .cmp(&(*b != top))
                .then_with(|| crate::support::natural_name_cmp(
                    &self.nodes[a].path.file_name().unwrap_or_default().to_string_lossy(),
                    &self.nodes[b].path.file_name().unwrap_or_default().to_string_lossy(),
                ).then_with(|| self.nodes[a].path.cmp(&self.nodes[b].path)))
        });
        roots.into_iter().map(|root| (root, groups.remove(&root).unwrap())).collect()
    }
    fn failed_folders(&self) -> usize {
        self.nodes.values().filter(|n| self.included(n) && matches!(n.record.state, FolderState::Failed(_) | FolderState::NotAnswering)).count()
    }
    fn included_folders(&self) -> HashSet<u32> {
        self.nodes.iter().filter(|(_, n)| self.included(n)).map(|(ix, _)| *ix).collect()
    }
    fn build(&mut self) -> RollSnapshot {
        let shown = if let Cut::Timeline(level) = self.cut { self.build_timeline(level) } else { self.build_folder(|_| true, None) };
        self.watch_settling(&shown);
        shown
    }
}

/// A session owns its channels: replacing it cannot deliver an old walk or snapshot to the new one.
/// Dropping/cancelling stops the walk and disconnects the model worker; a blocked OS listing follows
/// the walk's existing abandonment rules. No interface thread joins a worker.
pub(crate) struct RollModel {
    pub(crate) volume_feed: Option<crate::roll_volumes::FolderFeed>,
    pub(crate) new_marks: arrivals::NewMarks,
    control: WalkControl,
    arrivals: mpsc::Receiver<Arrival>,
    take_ins: Option<take_in::RequestPort>,
    commands: Option<Arc<mpsc::Sender<Command>>>,
    latest: Arc<Mutex<Publications>>,
    current: Option<Arc<RollSnapshot>>,
    worker_picture_revision: u64,
    manager_sink: Option<Arc<managed_turns::Sink>>,
    close_count_work: Arc<close_rotations::CountWork>,
    local_sequence: u64,
    viewport: Viewport,
    target_size: CellSize,
    layout_changed: bool,
    review_folders: HashMap<FolderIx, u32>,
    // An arrival is addressable even before the worker publishes its first snapshot.
    review_arrivals: HashMap<u32, Arc<FolderRecord>>,
    review_waiting: std::collections::VecDeque<u32>,
    pub(crate) installed: usize,
    pub(crate) drive: Option<crate::read_scheduler::SessionDrive>,
}
fn send_arrival(tx: &mpsc::Sender<Arrival>, value: Arrival, control: &WalkControl) -> bool {
    !control.cancelled() && tx.send(value).is_ok()
}
impl RollModel {
    pub(crate) fn current_snapshot(&self) -> Option<&Arc<RollSnapshot>> { self.current.as_ref() }

    #[cfg(test)]
    pub(crate) fn start<L: Lister>(
        lister: Arc<L>,
        root: PathBuf,
        config: WalkConfig,
        width: impl Into<Viewport>,
        size: CellSize,
    ) -> std::io::Result<Self> {
        Self::start_inner(lister, root, config, width.into(), size, None)
    }
    /// Production entry; injected starts remain disk-free.
    pub(crate) fn start_cached<L: Lister>(lister: Arc<L>, root: PathBuf, config: WalkConfig,
        width: impl Into<Viewport>, size: CellSize) -> std::io::Result<Self> {
        let drive = crate::read_scheduler::SessionDrive::remembering(root.clone(), crate::support::date_cache_placement::limits());
        Self::start_inner(lister, root, config, width.into(), size, Some(drive))
    }
    fn start_inner<L: Lister>(lister: Arc<L>, root: PathBuf, mut config: WalkConfig,
        width: Viewport, size: CellSize, drive: Option<crate::read_scheduler::SessionDrive>) -> std::io::Result<Self> {
        // Owner: an export is identified by its manifest, never by the folder name alone.
        config
            .own_names
            .retain(|name| !name.eq_ignore_ascii_case(crate::support::EXPORT_SUBFOLDER));
        let control = WalkControl::new();
        let (tx, arrivals) = mpsc::channel();
        let (take_ins, walk_service) = take_in::WalkService::connect(control.clone(), tx);
        let (commands, rx) = mpsc::channel();
        let commands = Arc::new(commands);
        let retire = Arc::downgrade(&commands);
        let latest = Arc::new(Mutex::new(Publications::default()));
        let out = latest.clone();
        let close_count_work = Arc::new(close_rotations::CountWork::default());
        let worker_count_work = close_count_work.clone();
        thread::Builder::new()
            .name("falcon-roll-model".into())
            .spawn(move || {
                let mut core = Core::new(width, size);
                core.settle_watch = settle_log::SettleWatch::at_roll_start(core.settle_logging());
                core.review_index.retire = retire;
                let mut published = None;
                while let Ok(first) = rx.recv() {
                    let mut count_work = usize::from(close_rotations::CountWork::affects(&first));
                    let mut dirty = core.apply(first);
                    for command in rx.try_iter().take(63) {
                        count_work += usize::from(close_rotations::CountWork::affects(&command));
                        dirty |= core.apply(command);
                    }
                    let counts_changed = std::mem::take(&mut core.count_changed);
                    let badge_changed = std::mem::take(&mut core.badge_changed);
                    let next = if dirty {
                        Some(core.build())
                    } else if counts_changed {
                        published.as_deref().map(|old: &RollSnapshot| {
                            core.revision += 1;
                            let review_list = core.index_for(&old.order);
                            RollSnapshot {
                                // A subtotal wakes the publication reader, not the tile painter.
                                revision: if badge_changed { core.revision } else { old.revision },
                                review_counts: core.review_counts(), review_list,
                                ..old.clone()
                            }
                        })
                    } else { None };
                    if let Some(next) = next {
                        let snapshot = Arc::new(next);
                        published = Some(snapshot.clone());
                        out.lock().unwrap_or_else(|e| e.into_inner()).publish(snapshot);
                    }
                    worker_count_work.published(count_work);
                    if let Some(reply) = core.share_order.take() {
                        if let Some(snapshot) = &published { let _ = reply.send(snapshot.clone()); }
                    }
                }
            })?;
        if let Some(drive) = &drive { drive.start_cache()?; }
        let walk_guard = drive.as_ref().and_then(|d| d.cache()).map(|c| c.producer());
        let walk_drive = drive.clone();
        thread::Builder::new()
            .name("falcon-roll-walk".into())
            .spawn(move || {
                let _walk_guard = walk_guard;
                walk_service.run(lister, root, config, walk_drive);
            })?;
        let sender = commands.clone();
        let manager_count_work = close_count_work.clone();
        let sink = managed_turns::listen(move |owner, name, turns| {
            manager_count_work.send(&sender, Command::ManagerTurn(owner, name, turns));
        });
        Ok(Self {
            volume_feed: None, manager_sink: Some(sink), control, new_marks: Default::default(),
            arrivals,
            take_ins: Some(take_ins),
            commands: Some(commands),
            latest,
            current: None, worker_picture_revision: 0, close_count_work, local_sequence: 0, viewport: width, target_size: size, layout_changed: false,
            review_folders: HashMap::new(), review_arrivals: HashMap::new(), review_waiting: Default::default(),
            installed: 0,
            drive,
        })
    }
    /// Only path interning, buffer adoption and one channel send per record. No row iteration.
    pub(crate) fn install_ready(&mut self, limit: usize) -> usize {
        // UI settings are copied without taking the worker evidence lock; a change does no IO.
        if let Some(capture) = self.drive.as_ref().and_then(|d| d.capture()) {
            capture.limits(crate::support::date_cache_placement::limits());
        }
        let mut n = 0;
        if self.control.cancelled() {
            return n;
        }
        for _ in 0..limit {
            let (record, adopted) = match self.arrivals.try_recv() {
                Ok(Arrival::Folder(record)) => (record, false),
                Ok(Arrival::Adopted(record)) => (record, true),
                Ok(Arrival::Members(members)) => {
                    self.send(Command::Members(members));
                    n += 1;
                    continue;
                }
                Ok(Arrival::Progress(p)) => {
                    if let Some(feed) = &self.volume_feed { feed.listed(); }
                    #[cfg(test)]
                    if HOLD_WALK_END.get() && p != Progress::Walking {
                        HELD_WALK_END.set(Some(p));
                        continue;
                    }
                    self.send(Command::Progress(p));
                    continue;
                }
                Err(_) => break,
            };
            let node = record.adopt();
            self.review_folders.insert(node.record.folder, node.ix);
            if let Some(feed) = &self.volume_feed {
                let boundary = node.record.state == FolderState::Passed(falcon_decode::dir_class::DirKind::OtherVolume);
                feed.folder(node.ix, node.parent.filter(|_| !boundary), node.path.clone());
            }
            if node.record.len() != 0 {
                self.review_arrivals.insert(node.ix, node.record.clone());
                self.review_waiting.push_back(node.ix);
            }
            let held = crate::library_persistence::sessions().and_then(|saving| saving.borrow().pending_turns(node.record.folder));
            let ix = node.ix;
            self.send(if adopted { Command::Adopt(node) } else { Command::Install(node) });
            if let Some(held) = held { self.send(Command::ManagerTurns(ix, held)); }
            n += 1;
            self.installed += 1;
        }
        n
    }
    #[cfg(test)]
    pub(crate) fn release_walk_end(&self) {
        HOLD_WALK_END.set(false);
        self.send(Command::Progress(HELD_WALK_END.take().unwrap()));
    }
    pub(crate) fn review_folder(&self, folder: FolderIx) -> Option<(u32, &FolderRecord)> {
        let ix = *self.review_folders.get(&folder)?;
        let record = self.review_arrivals.get(&ix).or_else(|| self.current.as_ref()?.folders.get(&ix).map(|node| &node.record))?;
        Some((ix, record))
    }
    fn send(&self, command: Command) {
        if let Some(tx) = &self.commands {
            self.close_count_work.send(tx, command);
        }
    }
    pub(crate) fn dates(&self, values: Vec<(PhotoKey, DateSlot, u8)>) {
        if !values.is_empty() { self.send(Command::Dates(values)); }
    }
    pub(crate) fn placements(&self, values: Vec<PlacementFolder>) {
        if !values.is_empty() { self.send(Command::Placement(values)); }
    }
    pub(crate) fn early_turns(&self, turns: HashMap<FolderIx, HashMap<String, u8>>) {
        if !turns.is_empty() { self.send(Command::BeforeWalk(turns)); }
    }
    pub(crate) fn review_page(&self, page: ReviewPage) { self.send(Command::ReviewPage(page)); }
    pub(crate) fn marks(&self, folder: u32, values: Vec<(u32, u8)>) {
        self.send(Command::Marks(folder, values));
    }
    pub(crate) fn layout(&mut self, width: impl Into<Viewport>, size: CellSize) {
        let viewport = width.into();
        if !viewport.width.is_finite() || viewport.width <= 0. || !viewport.scale.is_finite() || viewport.scale <= 0. { return; }
        if (viewport, size) == (self.viewport, self.target_size) { return; }
        self.viewport = viewport;
        self.target_size = size;
        self.layout_changed = true;
        self.send(Command::Layout(viewport, size));
    }
    /// Bind ranks to the snapshot actually displayed. The worker rejects another cut or an order
    /// replaced since that snapshot, and compares photo identities after its own reorders. Send a
    /// fresh view when displaying a new snapshot; identical views and Folder views publish nothing.
    /// `resting` follows the person's gesture, not an anchor restoration performed by the model.
    pub(crate) fn view(&self, snapshot: &RollSnapshot, ranks: Range<usize>, resting: bool) {
        self.send(Command::View(snapshot.view_update(ranks, resting)));
    }
    pub(crate) fn cut(&self, cut: Cut) { self.send(Command::Cut(cut)); }
    /// The order worker uses the records already held for this walk.
    pub(crate) fn timeline_sort(&self, sort: PhotoSort) { self.send(Command::TimelineSort(sort)); }
    pub(crate) fn folder_sort(&self, sort: PhotoSort) { self.send(Command::FolderSort(sort)); }
    pub(crate) fn folder_order(&self, order: FolderOrder) { self.send(Command::FolderOrder(order)); }
    pub(crate) fn merge_layer(&self, layer: MergeLayer) {
        self.send(Command::MergeLayer(layer));
    }
    /// The groups the person has expanded (`roll_groups`): the worker cuts its combined order again.
    pub(crate) fn expanded(&self, expanded: Arc<Expanded>) {
        self.send(Command::Expanded(expanded));
    }
    /// The opening worker can use the same publication while the roll is parked.
    pub(crate) fn share_order(&self) -> SharedOrder {
        let (tx, rx) = mpsc::channel();
        self.send(Command::ShareOrder(tx));
        rx
    }
    pub(crate) fn filter(&self, hide_helpers: bool) {
        self.send(Command::Filter(hide_helpers));
    }
    /// Keep the current snapshot owned here; its predecessor is retired on the worker, not dropped
    /// on a frame that would otherwise free hundreds of thousands of entries. Caller borrows it.
    pub(crate) fn snapshot(&mut self) -> Option<&Arc<RollSnapshot>> {
        let next = self.latest.lock().unwrap_or_else(|e| e.into_inner()).pending.take();
        // A worker result prepared before an on-screen edit cannot take that edit back.
        // Retire even a skipped, large publication on the model worker.
        let next = next.and_then(|next| {
            if next.review_list.sequence >= self.local_sequence { Some(next) }
            else { self.send(Command::Retire(next)); None }
        });
        if let Some(next) = &next {
            while let Some(&ix) = self.review_waiting.front() {
                if !next.folders.contains_key(&ix) { break; }
                self.review_arrivals.remove(&ix);
                self.review_waiting.pop_front();
            }
        }
        if next.is_some() || self.layout_changed {
            let source = next.as_ref().or(self.current.as_ref())?;
            let previous = self.current.as_ref().map_or(0, |s| s.revision);
            // Display-side resizes and worker publications share the picture revision.
            // A counts-only publication keeps the previously displayed geometry and pixels.
            let changed = self.layout_changed || source.revision != self.worker_picture_revision;
            let revision = if changed { source.revision.max(previous + 1) } else { previous };
            if next.is_some() { self.worker_picture_revision = source.revision; }
            let layout = source.layout.resized(self.viewport, self.target_size);
            let displayed = if revision == source.revision && layout.is_none() {
                source.clone()
            } else {
                Arc::new(RollSnapshot { revision, layout: layout.unwrap_or_else(|| source.layout.clone()), ..(**source).clone() })
            };
            if let Some(old) = self.current.replace(displayed) { self.send(Command::Retire(old)); }
            self.layout_changed = false;
        }
        self.current.as_ref()
    }
    pub(crate) fn cancel(&mut self) {
        self.latest.lock().unwrap_or_else(|e| e.into_inner()).close();
        self.control.cancel();
        self.take_ins.take();
        if let Some(cache) = self.drive.as_ref().and_then(|d| d.cache()) { cache.finish(); }
        if let Some(old) = self.current.take() {
            self.send(Command::Retire(old));
        }
        self.manager_sink.take();
        self.commands.take();
    }
}
impl Drop for RollModel {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "roll_model/tests_legacy.rs"]
mod tests_legacy;
#[cfg(test)]
#[path = "roll_model/tests_merge_layer.rs"]
mod tests_merge_layer;
#[cfg(test)]
#[path = "roll_model/tests_chips.rs"]
mod tests_chips;
#[cfg(test)]
#[path = "roll_model/tests_helper_exclusions.rs"]
mod tests_helper_exclusions;
#[cfg(test)]
#[path = "roll_model/tests_picks.rs"]
mod tests_picks;
#[cfg(test)]
#[path = "roll_model/tests_groups.rs"]
mod tests_groups;
#[cfg(test)]
#[path = "roll_model/tests_covers.rs"]
mod tests_covers;

#[cfg(test)]
#[path = "roll_model/card_picture_fixture.rs"]
pub(crate) mod card_picture_fixture;

#[cfg(test)]
pub(crate) use tests_merge_layer::reorder_for_review_test;

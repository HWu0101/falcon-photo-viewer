//! One pinned Library selection, one recipe and one answer to each pre-scan.
//! Both destinations use the photo view's encoder and publication ledger.
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "built ahead of the Library's interface")
)]

use super::*;
use crate::{
    identity::FolderIx,
    raw_export::{self, web_pixel_source, ExportProgress, RawExportPolicy, WebPixelSource},
    review_peek::{self, PeekWhy, ReviewPeek},
    support::{
        export_web_folder_with_decoder, web_collision_scan, web_deliverable_name,
        web_orientation_sidecar, web_read_file, web_record_is_cloud, RunGuard, WebCollide,
        WebDownloads, WebExportBatch, WebFolderFailure, WebItemFailure, WebItemOutcome, WebRun,
        EXPORT_SUBFOLDER,
    },
};
use falcon_decode::{Shot, Watermark, WebFormat};
use std::collections::{BTreeSet, HashSet};

mod root_export;
use root_export::RootExport;

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExportDestination {
    EachFolder,
    Root,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ExportCloud {
    #[default]
    Skip,
    /// Authorizes only the photo files, sidecars and records counted in this prepared run.
    Download,
}

/// The caller resolves the preset and applies the include-rejected choice to the pinned
/// selection. Every file in the selection uses these same rendering settings.
pub(crate) struct ExportRecipe {
    pub(crate) long: u32,
    pub(crate) quality: u8,
    pub(crate) watermark: Option<Watermark>,
    pub(crate) auto_orient: bool,
    pub(crate) suffix: Option<String>,
    pub(crate) format: WebFormat,
    pub(crate) raw_policy: RawExportPolicy,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ExportNumbers {
    pub(crate) collisions: usize,
    pub(crate) deliverables: usize,
    pub(crate) cloud_only: usize,
    /// Subset of cloud_only that the shared engine can download with consent.
    pub(crate) downloads: usize,
}

struct Group {
    dir: PathBuf,
    folder: FolderIx,
    first_rank: usize,
    shots: Vec<Shot>,
    marks: Vec<u8>,
    counts: ExportNumbers,
    downloads: WebDownloads,
    live_turns: Option<HashMap<String, u8>>,
}

pub(crate) struct ExportPlan {
    selection: FileSelection,
    root: Arc<PathBuf>,
    groups: Vec<Group>,
    shared: Option<RootExport>,
    recipe: ExportRecipe,
    is_cloud: fn(&Path) -> bool,
}

pub(crate) struct ExportReady {
    plan: ExportPlan,
    collide: WebCollide,
}

/// Runs on a count worker. The shared destination reads its local record for ownership.
/// Neither count reads photos or downloads files.
pub(crate) fn prepare_export(
    selection: FileSelection,
    recipe: ExportRecipe,
    destination: ExportDestination,
) -> Result<ExportPlan, SubmitError> {
    prepare_with(
        selection,
        recipe,
        destination,
        falcon_decode::file_is_cloud_placeholder,
    )
}

/// The injected probe is carried through the cloud count and the export worker.
#[cfg(test)]
pub(crate) fn prepare_export_with_cloud(
    selection: FileSelection,
    recipe: ExportRecipe,
    destination: ExportDestination,
    is_cloud: fn(&Path) -> bool,
) -> Result<ExportPlan, SubmitError> {
    prepare_with(selection, recipe, destination, is_cloud)
}

fn prepare_with(
    selection: FileSelection,
    recipe: ExportRecipe,
    destination: ExportDestination,
    is_cloud: fn(&Path) -> bool,
) -> Result<ExportPlan, SubmitError> {
    check_publication(selection.publication())?;
    let snapshot = selection.snapshot();
    let root = root(snapshot).cloned().ok_or(SubmitError::MissingRoot)?;
    let mut selected = BTreeMap::<_, BTreeSet<_>>::new();
    for key in selection.keys() {
        if !snapshot.included_folders.contains(&key.folder)
            || snapshot
                .folders
                .get(&key.folder)
                .is_none_or(|n| (key.row as usize) >= n.record.len())
        {
            return Err(SubmitError::OutsideScope);
        }
        selected
            .entry(key.folder)
            .or_default()
            .insert(key.row as usize);
    }
    let mut groups = Vec::with_capacity(selected.len());
    let mut shown = Vec::new();
    for (ix, rows) in selected {
        let node = &snapshot.folders[&ix];
        let dir = node.path.as_ref().clone();
        let mut first_rank = usize::MAX;
        let shots: Vec<_> = rows
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let key = PhotoKey {
                    folder: ix,
                    row: row as u32,
                };
                let rank = snapshot.order.ranks[&key];
                first_rank = first_rank.min(rank);
                if destination == ExportDestination::Root {
                    shown.push((rank, groups.len(), index));
                }
                node.record.shot(&dir, row)
            })
            .collect();
        let marks = vec![1; shots.len()];
        let (collisions, deliverables) =
            if destination == ExportDestination::EachFolder && scan_safe(&root, &dir) {
                web_collision_scan(
                    &dir,
                    &shots,
                    &marks,
                    1,
                    recipe.suffix.as_deref(),
                    recipe.format,
                    recipe.raw_policy,
                )
            } else {
                (0, 0)
            };
        groups.push(Group {
            dir,
            folder: node.record.folder,
            first_rank,
            shots,
            marks,
            counts: ExportNumbers {
                collisions,
                deliverables,
                ..Default::default()
            },
            downloads: WebDownloads::default(),
            live_turns: None,
        });
    }
    let shared = (destination == ExportDestination::Root)
        .then(|| RootExport::prepare(&root, &mut groups, shown, &recipe, is_cloud));
    Ok(ExportPlan {
        selection,
        root,
        groups,
        shared,
        recipe,
        is_cloud,
    })
}

fn scan_safe(root: &Path, dir: &Path) -> bool {
    local_dir(root, dir)
        && match std::fs::symlink_metadata(dir.join(EXPORT_SUBFOLDER)) {
            Ok(m) => {
                m.is_dir()
                    && !m.file_type().is_symlink()
                    && !falcon_decode::metadata_is_cloud_placeholder(&m)
            }
            Err(e) => e.kind() == io::ErrorKind::NotFound,
        }
}

impl ExportPlan {
    /// Each-folder numbers are keyed by source folder. A shared run has one destination entry.
    pub(crate) fn folders(&self) -> impl Iterator<Item = (&Path, ExportNumbers)> {
        let shared = self.shared.as_ref();
        let groups = if shared.is_some() {
            &[]
        } else {
            self.groups.as_slice()
        };
        shared
            .into_iter()
            .map(move |run| (run.destination.as_path(), self.numbers()))
            .chain(groups.iter().map(|g| (g.dir.as_path(), g.counts)))
    }

    pub(crate) fn numbers(&self) -> ExportNumbers {
        let mut total = ExportNumbers::default();
        for g in &self.groups {
            let n = g.counts;
            total.collisions += n.collisions;
            total.deliverables += n.deliverables;
            total.cloud_only += n.cloud_only;
            total.downloads += n.downloads;
        }
        total
    }

    /// Counts after the collision answer, as in the photo view. The caller asks about
    /// `downloads`, then submits this very plan with Skip or Download.
    pub(crate) fn scan_cloud(mut self, collide: WebCollide) -> Result<ExportReady, SubmitError> {
        check_publication(self.selection.publication())?;
        if let Some(shared) = &self.shared {
            shared.scan_cloud(
                &self.root,
                &mut self.groups,
                &self.recipe,
                self.is_cloud,
                collide,
            );
            return Ok(ExportReady {
                plan: self,
                collide,
            });
        }
        for g in &mut self.groups {
            if !scan_safe(&self.root, &g.dir) {
                continue;
            }
            let outdir = g.dir.join(EXPORT_SUBFOLDER);
            let Ok(record_cloud) = web_record_is_cloud(&outdir, self.is_cloud) else {
                continue;
            };
            for index in 0..g.shots.len() {
                g.count_cloud(index, &self.recipe, self.is_cloud, record_cloud, |shot| {
                    collide != WebCollide::Overwrite
                        && std::fs::metadata(outdir.join(web_deliverable_name(
                            &shot.name,
                            self.recipe.suffix.as_deref(),
                            self.recipe.format,
                        )))
                        .is_ok()
                });
            }
        }
        Ok(ExportReady {
            plan: self,
            collide,
        })
    }
}

impl Group {
    fn count_cloud(
        &mut self,
        index: usize,
        recipe: &ExportRecipe,
        is_cloud: fn(&Path) -> bool,
        record_cloud: bool,
        keeps_existing: impl FnOnce(&Shot) -> bool,
    ) {
        let shot = &self.shots[index];
        let Some(source) = web_pixel_source(shot, recipe.raw_policy) else {
            return;
        };
        let Some(read) = web_read_file(shot, source) else {
            return;
        };
        let photo_cloud = is_cloud(read);
        let sidecar = recipe
            .auto_orient
            .then(|| web_orientation_sidecar(shot, source))
            .flatten()
            .filter(|p| is_cloud(p));
        if (!photo_cloud && sidecar.is_none() && !record_cloud) || keeps_existing(shot) {
            return;
        }
        self.counts.cloud_only += 1;
        if photo_cloud && source == WebPixelSource::DevelopedRaw {
            return; // Developing RAW cannot download the RAW itself.
        }
        if photo_cloud {
            self.downloads.sources.insert(index, read.to_owned());
        }
        if let Some(sidecar) = sidecar {
            self.downloads.sidecars.insert(sidecar);
        }
        self.downloads.record |= record_cloud;
        self.counts.downloads += 1;
    }
}

impl ExportReady {
    pub(crate) fn numbers(&self) -> ExportNumbers {
        self.plan.numbers()
    }

    pub(crate) fn folders(&self) -> impl Iterator<Item = (&Path, ExportNumbers)> {
        self.plan.folders()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ExportCounts {
    pub(crate) exported: usize,
    pub(crate) skipped_existing: usize,
    pub(crate) skipped_cloud: usize,
    pub(crate) skipped_raw_only: usize,
    pub(crate) failed: usize,
    pub(crate) cancelled: usize,
}

impl ExportCounts {
    pub(crate) fn total(&self) -> usize {
        self.exported
            + self.skipped_existing
            + self.skipped_cloud
            + self.skipped_raw_only
            + self.failed
            + self.cancelled
    }

    fn add(&mut self, other: Self) {
        self.exported += other.exported;
        self.skipped_existing += other.skipped_existing;
        self.skipped_cloud += other.skipped_cloud;
        self.skipped_raw_only += other.skipped_raw_only;
        self.failed += other.failed;
        self.cancelled += other.cancelled;
    }
}

#[derive(Debug)]
pub(crate) enum ExportFolderFailure {
    WriterBarrier,
    SavedTurns(PeekWhy),
    Destination(WebFolderFailure),
}

#[derive(Debug)]
pub(crate) struct ExportFolderResult {
    pub(crate) destination: PathBuf,
    pub(crate) counts: ExportCounts,
    pub(crate) item_failures: BTreeMap<WebItemFailure, usize>,
    /// Applies to all photos this group could not start.
    pub(crate) folder_failure: Option<ExportFolderFailure>,
    pub(crate) manifest_failed: bool,
    /// The destination folder is there after the run (it received or already held this group's files, or a folder of
    /// that name stands there): what the result's "Show" may open (`library_export::finished`). Asked on the worker.
    pub(crate) destination_held: bool,
    added_files: bool,
}

impl ExportFolderResult {
    fn new(destination: PathBuf) -> Self {
        Self {
            destination,
            counts: ExportCounts::default(),
            item_failures: BTreeMap::new(),
            folder_failure: None,
            manifest_failed: false,
            destination_held: false,
            added_files: false,
        }
    }

    fn record(&mut self, outcome: WebItemOutcome) {
        match outcome {
            WebItemOutcome::Exported { replaced } => {
                self.counts.exported += 1;
                self.added_files |= !replaced;
            }
            WebItemOutcome::Existing => self.counts.skipped_existing += 1,
            WebItemOutcome::CloudOnly => self.counts.skipped_cloud += 1,
            WebItemOutcome::RawOnly => self.counts.skipped_raw_only += 1,
            WebItemOutcome::Failed(why) => {
                self.counts.failed += 1;
                *self.item_failures.entry(why).or_default() += 1;
            }
        }
    }

    fn refuse(&mut self, why: ExportFolderFailure, count: usize, progress: &ExportProgress) {
        // A deferred destination failure can follow pre-decode skips. Refuse the whole group
        // but only advance progress for photos the worker has not counted yet.
        let remaining = count - self.counts.total();
        self.folder_failure = Some(why);
        self.counts = ExportCounts { failed: count, ..Default::default() };
        self.item_failures.clear();
        progress.done.fetch_add(remaining, Ordering::Relaxed);
    }
}

#[derive(Debug, Default)]
struct DestinationChange {
    created: bool,
    wrote_files: bool,
    added_files: bool,
    added_record: bool,
}

/// The listing work still needed in the Library that issued this run.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ExportTakeIn {
    Unchanged,
    Folders(Vec<PathBuf>),
    Walk,
}

#[derive(Debug)]
pub(crate) struct ExportResult {
    pub(crate) outputs: Option<crate::roll_model::arrivals::OwnOutputs>,
    pub(crate) stamp: u64,
    pub(crate) folders: BTreeMap<PathBuf, ExportFolderResult>,
    pub(crate) totals: ExportCounts,
    /// Destinations that received photos, in source display order for the result notice.
    pub(crate) destinations: Vec<PathBuf>,
    /// Cancel, quit or an interrupted worker left part of the selection unfinished.
    pub(crate) interrupted: bool,
    root: Arc<PathBuf>,
    changes: BTreeMap<PathBuf, DestinationChange>,
}

impl ExportResult {
    /// Only the issuing walk can accept this result. The actual writes, directory
    /// creation and first record in each destination decide whether it needs a listing.
    pub(crate) fn take_in_for(&self, live: &RollSnapshot) -> ExportTakeIn {
        if !root(live).is_some_and(|r| Arc::ptr_eq(&self.root, r)) {
            return ExportTakeIn::Unchanged;
        }
        let held: HashSet<_> = live.folders.values().map(|n| n.path.as_path()).collect();
        let mut folders = Vec::new();
        for (path, change) in &self.changes {
            let listed = held.contains(path.as_path());
            if change.created {
                if listed {
                    return ExportTakeIn::Walk;
                }
                folders.push(path.clone());
            } else if change.added_files || change.added_record || (change.wrote_files && !listed) {
                return ExportTakeIn::Walk;
            }
        }
        if folders.is_empty() {
            ExportTakeIn::Unchanged
        } else {
            ExportTakeIn::Folders(folders)
        }
    }
}

fn manifest_missing(record: &Path) -> bool {
    std::fs::symlink_metadata(record).is_err_and(|err| err.kind() == io::ErrorKind::NotFound)
}

fn manifest_added(record: &Path, missing: bool, saved: bool) -> bool {
    missing && saved && std::fs::symlink_metadata(record).is_ok_and(|m| m.is_file())
}

impl FileActions {
    /// Recheck the publication at the final press, then hold the ordinary file-action lease.
    /// The returned stamp matches the eventual typed result.
    pub(crate) fn export_selection(
        &self,
        ready: ExportReady,
        cloud: ExportCloud,
    ) -> Result<u64, SubmitError> {
        self.start_export(ready, cloud, raw_export::decode_web_pixels)
    }

    fn start_export(
        &self,
        mut ready: ExportReady,
        cloud: ExportCloud,
        decode: impl Fn(
                &Shot,
                falcon_decode::Keep,
                raw_export::WebPixelSource,
                &ExportProgress,
            ) -> raw_export::WebDecodedPixels
            + Send
            + 'static,
    ) -> Result<u64, SubmitError> {
        check_publication(ready.plan.selection.publication())?;
        if !self.queue.quiet() || self.busy.swap(true, Ordering::SeqCst) {
            return Err(SubmitError::Busy);
        }
        let guard = support::FlagGuard(self.busy.clone());
        let groups = &ready.plan.groups;
        let shared = ready.plan.shared.as_ref();
        let destinations = shared.map(|run| run.destination.clone()).into_iter()
            .chain(groups.iter().filter(|_| shared.is_none()).map(|g| g.dir.join(EXPORT_SUBFOLDER)));
        let outputs = crate::roll_model::arrivals::OwnOutputs::claim(destinations.clone());
        let dirs = flush_rating_folders(groups.iter().map(|g| g.dir.clone()).chain(destinations));
        // A held editing session is window-thread-owned. Freeze its values at the press after
        // submitting ratings. The worker resolves the per-folder turn map after the barrier,
        // reading saved turns there only for folders without a held copy.
        capture_live_turns(&mut ready.plan.groups);
        let progress = self.export_progress.clone();
        self.cancel.store(false, Ordering::SeqCst);
        progress.cancel.store(false, Ordering::Relaxed);
        progress.done.store(0, Ordering::Relaxed);
        progress.total.store(
            ready.plan.groups.iter().map(|g| g.shots.len()).sum(),
            Ordering::Relaxed,
        );
        progress.set_status("", "");
        progress.copying.store(false, Ordering::Relaxed);
        progress.running.store(true, Ordering::Relaxed);
        let run_guard = RunGuard(progress.clone());
        let stamp = crate::next_act_seq(&self.clock);
        let (quit, writer_ready, finished) = (
            self.cancel.clone(),
            self.writer_ready.clone(),
            self.finished.clone(),
        );
        std::thread::Builder::new()
            .name("library-export".into())
            .spawn(move || {
                let mut result = run_export(
                    ready,
                    cloud,
                    stamp,
                    dirs,
                    &writer_ready,
                    &quit,
                    &progress,
                    run_guard,
                    decode,
                );
                let mut finished = finished.lock().unwrap_or_else(|e| e.into_inner());
                drop(guard);
                result.outputs = Some(outputs);
                finished.exports.push_back(result);
            })
            .map_err(|_| SubmitError::WorkerUnavailable)?;
        Ok(stamp)
    }

    pub(crate) fn export_progress(&self) -> &ExportProgress {
        &self.export_progress
    }

    pub(crate) fn take_export_result(&self) -> Option<ExportResult> {
        self.finished
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .exports
            .pop_front()
    }
}

fn capture_live_turns(groups: &mut [Group]) {
    let saving = crate::library_persistence::sessions();
    let saving = saving.as_ref().map(|s| s.borrow());
    let photo = crate::library_persistence::photo_turns();
    for g in groups {
        if saving.as_ref().is_some_and(|s| s.contains(&g.dir)) {
            let saving = saving.as_ref().unwrap();
            g.live_turns = Some(
                g.shots
                    .iter()
                    .filter_map(|shot| {
                        saving
                            .turn_of(g.folder, &shot.name)
                            .filter(|&turn| turn != 0)
                            .map(|turn| (shot.name.clone(), turn))
                    })
                    .collect(),
            );
        } else if let Some((_, turns)) = photo.as_ref().filter(|(folder, _)| *folder == g.folder) {
            g.live_turns = Some(
                turns
                    .iter()
                    .map(|(name, &turn)| (name.clone(), turn))
                    .collect(),
            );
        }
    }
}

fn turns_for(group: &mut Group) -> Result<HashMap<String, u8>, PeekWhy> {
    if let Some(turns) = group.live_turns.take() {
        return Ok(turns);
    }
    match review_peek::review_peek(&group.dir) {
        ReviewPeek::Absent => Ok(HashMap::new()),
        ReviewPeek::Known { snapshot, .. } => Ok(snapshot.rotations.into_iter().collect()),
        ReviewPeek::Unknown(why) => Err(why),
    }
}

impl ExportRecipe {
    fn web_run<'a>(
        &'a self,
        dir: &'a Path,
        shots: &'a [Shot],
        marks: &'a [u8],
        deltas: &'a HashMap<String, u8>,
        collide: WebCollide,
        is_cloud: fn(&Path) -> bool,
    ) -> WebRun<'a> {
        WebRun {
            dir,
            shots,
            marks,
            filt: 0,
            want: 1,
            long: self.long,
            quality: self.quality,
            wm: self.watermark.as_ref(),
            auto_orient: self.auto_orient,
            deltas,
            suffix: self.suffix.as_deref(),
            fmt: self.format,
            raw_policy: self.raw_policy,
            collide,
            cloud_ok: HashSet::new(),
            is_cloud,
        }
    }
}

fn run_export(
    ready: ExportReady,
    cloud: ExportCloud,
    stamp: u64,
    dirs: Vec<PathBuf>,
    writer_ready: &WriterReady,
    quit: &AtomicBool,
    progress: &ExportProgress,
    run_guard: RunGuard,
    decode: impl Fn(
        &Shot,
        falcon_decode::Keep,
        raw_export::WebPixelSource,
        &ExportProgress,
    ) -> raw_export::WebDecodedPixels,
) -> ExportResult {
    let ExportReady {
        plan:
            ExportPlan {
                root,
                mut groups,
                shared,
                recipe,
                is_cloud,
                ..
            },
        collide,
    } = ready;
    let mut folders: BTreeMap<_, _> = groups
        .iter()
        .map(|g| {
            let destination = shared.as_ref().map_or_else(
                || g.dir.join(EXPORT_SUBFOLDER),
                |run| run.destination.clone(),
            );
            (g.dir.clone(), ExportFolderResult::new(destination))
        })
        .collect();
    let mut changes: BTreeMap<_, DestinationChange> = folders
        .values()
        .map(|report| (report.destination.clone(), DestinationChange::default()))
        .collect();
    let stopping = || progress.cancel.load(Ordering::Relaxed) || quit.load(Ordering::SeqCst);
    let interrupted = catch_unwind(AssertUnwindSafe(|| {
        let _run = run_guard;
        let writer_done = !stopping() && writer_ready(dirs);
        if let Some(shared) = &shared {
            shared.run(
                &root,
                &mut groups,
                &mut folders,
                changes.get_mut(&shared.destination).unwrap(),
                &recipe,
                cloud,
                collide,
                is_cloud,
                writer_done,
                quit,
                progress,
                &decode,
            );
            return;
        }
        for group in &mut groups {
            if stopping() {
                break;
            }
            let report = folders.get_mut(&group.dir).unwrap();
            let count = group.shots.len();
            if !writer_done {
                report.refuse(ExportFolderFailure::WriterBarrier, count, progress);
                continue;
            }
            if !local_dir(&root, &group.dir) {
                report.refuse(
                    ExportFolderFailure::Destination(WebFolderFailure::Unsafe),
                    count,
                    progress,
                );
                continue;
            }
            let deltas = match turns_for(group) {
                Ok(deltas) => deltas,
                Err(why) => {
                    report.refuse(ExportFolderFailure::SavedTurns(why), count, progress);
                    continue;
                }
            };
            if stopping() {
                break;
            }
            let none = WebDownloads::default();
            let downloads = match cloud {
                ExportCloud::Skip => &none,
                ExportCloud::Download => &group.downloads,
            };
            let run = recipe.web_run(
                &group.dir,
                &group.shots,
                &group.marks,
                &deltas,
                collide,
                is_cloud,
            );
            let record = report.destination.join(support::EXPORT_MANIFEST_FILE);
            let missing = manifest_missing(&record);
            let change = changes.get_mut(&report.destination).unwrap();
            let batch = WebExportBatch {
                root: &root,
                quit,
                downloads,
                shared: None,
                created_folder: &mut change.created,
                on_item: &mut |_, outcome| report.record(outcome),
            };
            match export_web_folder_with_decoder(run, progress, &decode, Some(batch)) {
                Ok(done) => {
                    report.manifest_failed = !done.manifest_saved;
                    change.added_record = manifest_added(&record, missing, done.manifest_saved);
                }
                Err(why) => report.refuse(ExportFolderFailure::Destination(why), count, progress),
            }
        }
    }))
    .is_err();
    let mut totals = ExportCounts::default();
    let mut destinations = Vec::new();
    let mut group_order: Vec<_> = groups.iter().collect();
    group_order.sort_unstable_by_key(|g| g.first_rank);
    for group in group_order {
        let report = folders.get_mut(&group.dir).unwrap();
        report.counts.cancelled = group.shots.len() - report.counts.total();
        report.destination_held = report.counts.exported > 0 || report.counts.skipped_existing > 0 || report.destination.is_dir();
        if report.counts.exported > 0 {
            let change = changes.get_mut(&report.destination).unwrap();
            change.wrote_files = true;
            change.added_files |= report.added_files;
            report.manifest_failed |= progress.manifest_pending(&report.destination);
            if shared.is_none() || destinations.is_empty() {
                destinations.push(report.destination.clone());
            }
        }
        totals.add(report.counts);
    }
    ExportResult {
        outputs: None,
        stamp,
        folders,
        totals,
        destinations,
        root,
        interrupted: interrupted || totals.cancelled > 0,
        changes,
    }
}

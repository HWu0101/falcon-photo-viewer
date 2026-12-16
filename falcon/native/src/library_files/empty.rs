//! Empty operates on all regular files immediately inside the counted Rejected directories.
//! The plan owns the identities. A later listing can never supply files to an accepted plan.
use super::*;
use crate::roll_model::FileScope;
use delete::{DeleteIssue, Identity};
use falcon_decode::walk::limits;
use std::{
    fs,
    sync::{atomic::AtomicUsize, mpsc},
};

#[derive(Default, Debug)]
pub(crate) struct EmptyNumbers {
    pub(crate) files: usize,
    pub(crate) bytes: u64,
    pub(crate) cloud: usize,
    pub(crate) bin: usize,
    pub(crate) for_good: usize,
    pub(crate) drive_asks: bool,
}

struct Group {
    numbers: EmptyNumbers,
    files: BTreeMap<PathBuf, Identity>,
}

fn for_good(drive_asks: bool, id: Identity) -> bool {
    support::HAS_FOR_GOOD_ROUTE && (drive_asks || id.cloud)
}

fn inspect(root: &Path, dir: &Path, io: &dyn DeleteIo) -> Option<Group> {
    if !worker::local_dir(root, dir) {
        return None;
    }
    let rejected = dir.join("Rejected");
    let mut group = Group {
        numbers: EmptyNumbers::default(),
        files: BTreeMap::new(),
    };
    match fs::symlink_metadata(&rejected) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Some(group),
        Ok(m) if !m.is_dir() => return Some(group),
        Ok(_) if worker::local_dir(root, &rejected) => {}
        _ => return None,
    }
    for entry in fs::read_dir(rejected).ok()? {
        let entry = entry.ok()?;
        if entry.file_type().ok()?.is_file() {
            let path = entry.path();
            let id = io.empty_identity(&path).ok()?;
            group.files.insert(path, id);
        }
    }
    if !group.files.is_empty() {
        let numbers = &mut group.numbers;
        numbers.drive_asks = io.drive_asks(dir);
        numbers.files = group.files.len();
        for &id in group.files.values() {
            numbers.bytes = numbers.bytes.checked_add(id.stamp.0)?;
            numbers.cloud += usize::from(id.cloud);
            numbers.for_good += usize::from(for_good(numbers.drive_asks, id));
        }
        numbers.bin = numbers.files - numbers.for_good;
    }
    Some(group)
}

struct Probe(Arc<AtomicUsize>);
impl Drop for Probe {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Leave at most the walker's abandoned-listing allowance blocked in filesystem calls,
/// across repeated counts on this manager. An incomplete or late listing is never actionable.
fn inspect_with_deadline(
    root: Arc<PathBuf>,
    dir: PathBuf,
    io: Arc<dyn DeleteIo>,
    active: &Arc<AtomicUsize>,
    timeout: Duration,
) -> Option<Group> {
    active
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            (n < limits::ABANDONED_CAP).then_some(n + 1)
        })
        .ok()?;
    let probe = Probe(active.clone());
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("library-empty-list".into())
        .spawn(move || {
            let found = inspect(&root, &dir, io.as_ref());
            drop(probe);
            let _ = tx.send(found);
        })
        .ok()?;
    rx.recv_timeout(timeout).ok().flatten()
}

pub(crate) struct EmptyRejectedPlan {
    root: Arc<PathBuf>,
    /// A Move after counting starts keeps its Undo, including during confirmation.
    moves_through: u64,
    publication: SelectionPublication,
    issuer: std::sync::Weak<Mutex<Finished>>,
    numbers: BTreeMap<PathBuf, EmptyNumbers>,
    groups: BTreeMap<PathBuf, BTreeMap<PathBuf, Identity>>,
    not_counted: Vec<PathBuf>,
    confirmed: bool,
}
impl EmptyRejectedPlan {
    pub(crate) fn folders(&self) -> &BTreeMap<PathBuf, EmptyNumbers> {
        &self.numbers
    }
    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's file controls (copy, move, delete, empty Rejected) consume it (header of library_files.rs)"))]
    pub(crate) fn not_counted(&self) -> &[PathBuf] {
        &self.not_counted
    }
    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's file controls (copy, move, delete, empty Rejected) consume it (header of library_files.rs)"))]
    pub(crate) fn asks(&self) -> bool {
        true
    }
    #[expect(dead_code, reason = "built ahead of the Library's interface: the Library's file controls (copy, move, delete, empty Rejected) consume it (header of library_files.rs)")]
    pub(crate) fn applies_to(&self, shown: &RollSnapshot) -> bool {
        self.publication.is_current() && self.publication.matches(shown)
    }
    /// Call only on acceptance. The predicate can retain only rows of this exact plan.
    #[must_use]
    pub(crate) fn after_confirmation(
        mut self,
        mut ticked: impl FnMut(&Path, &EmptyNumbers) -> bool,
    ) -> Self {
        self.numbers.retain(|dir, numbers| ticked(dir, numbers));
        self.groups.retain(|dir, _| self.numbers.contains_key(dir));
        self.confirmed = true;
        self
    }
}

#[derive(Default)]
pub(crate) struct EmptyFolderResult {
    /// All bin departures, including those counted again in bin_without_receipt.
    pub(crate) bin: usize,
    pub(crate) bin_without_receipt: usize,
    pub(crate) for_good: usize,
    pub(crate) changed: usize,
    pub(crate) refused: usize,
    pub(crate) cancelled: usize,
}

pub(crate) struct EmptyRejectedResult {
    root: Arc<PathBuf>,
    moves_through: u64,
    reread: Vec<PathBuf>,
    pub(crate) folders: BTreeMap<PathBuf, EmptyFolderResult>,
    pub(crate) writer_unconfirmed: bool,
    pub(crate) interrupted: bool,
}
impl EmptyRejectedResult {
    /// The top folder of the roll the run was started over.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }
    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's file controls (copy, move, delete, empty Rejected) consume it (header of library_files.rs)"))]
    pub(crate) fn rereads_for(&self, live: &RollSnapshot) -> &[PathBuf] {
        if root(live).is_some_and(|r| Arc::ptr_eq(r, &self.root)) {
            &self.reread
        } else {
            &[]
        }
    }
}

impl FileActions {
    pub(crate) fn prepare_empty_rejected(
        &self,
        scope: FileScope,
    ) -> Result<mpsc::Receiver<EmptyRejectedPlan>, SubmitError> {
        self.count_empty(scope, limits::LISTING_ALLOWED)
    }
    pub(super) fn count_empty(
        &self,
        scope: FileScope,
        timeout: Duration,
    ) -> Result<mpsc::Receiver<EmptyRejectedPlan>, SubmitError> {
        let (snapshot, publication) = scope.into_parts();
        check_publication(&publication)?;
        let root = root(&snapshot).cloned().ok_or(SubmitError::MissingRoot)?;
        let mut plan = EmptyRejectedPlan {
            root,
            moves_through: self.clock.get(),
            publication,
            issuer: Arc::downgrade(&self.finished),
            numbers: Default::default(),
            groups: Default::default(),
            not_counted: Vec::new(),
            confirmed: false,
        };
        let (io, active) = (self.delete_io.clone(), self.empty_probes.clone());
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("library-empty-count".into())
            .spawn(move || {
                for ix in &snapshot.included_folders {
                    let dir = snapshot.folders[ix].path.as_ref();
                    match inspect_with_deadline(
                        plan.root.clone(),
                        dir.clone(),
                        io.clone(),
                        &active,
                        timeout,
                    ) {
                        Some(group) if !group.files.is_empty() => {
                            plan.groups.insert(dir.clone(), group.files);
                            plan.numbers.insert(dir.clone(), group.numbers);
                        }
                        Some(_) => {}
                        None => plan.not_counted.push(dir.clone()),
                    }
                }
                plan.not_counted.sort_unstable();
                let _ = tx.send(plan);
            })
            .map_err(|_| SubmitError::WorkerUnavailable)?;
        Ok(rx)
    }

    /// Submit after showing the counted list and obtaining its checked rows.
    pub(crate) fn empty_rejected(&self, plan: EmptyRejectedPlan) -> Result<(), SubmitError> {
        if !plan.issuer.ptr_eq(&Arc::downgrade(&self.finished)) {
            return Err(SubmitError::OutsideScope);
        }
        check_publication(&plan.publication)?;
        if !plan.confirmed {
            return Err(SubmitError::ConfirmationRequired);
        }
        if !self.queue.quiet() || self.busy.swap(true, Ordering::SeqCst) {
            return Err(SubmitError::Busy);
        }
        let guard = support::FlagGuard(self.busy.clone());
        self.cancel.store(false, Ordering::SeqCst);
        let (io, cancel) = (self.delete_io.clone(), self.cancel.clone());
        let (finished, writer_ready) = (self.finished.clone(), self.writer_ready.clone());
        let dirs = flush_rating_folders(plan.groups.keys().map(|dir| dir.join("Rejected")));
        std::thread::Builder::new()
            .name("library-empty".into())
            .spawn(move || {
                let _guard = guard;
                let mut result = EmptyRejectedResult {
                    root: plan.root.clone(),
                    moves_through: plan.moves_through,
                    reread: Vec::new(),
                    folders: Default::default(),
                    writer_unconfirmed: !writer_ready(dirs),
                    interrupted: false,
                };
                for (dir, files) in plan.groups {
                    let mut row = EmptyFolderResult::default();
                    if result.writer_unconfirmed {
                        row.refused = files.len();
                    } else if result.interrupted || cancel.load(Ordering::Relaxed) {
                        row.cancelled = files.len();
                    } else {
                        let drive_asks = plan.numbers[&dir].drive_asks;
                        let ran = catch_unwind(AssertUnwindSafe(|| {
                            run_folder(
                                &plan.root,
                                &dir,
                                drive_asks,
                                &files,
                                io.as_ref(),
                                &cancel,
                                &mut row,
                            )
                        }));
                        if ran.is_err() {
                            result.interrupted = true;
                            row.cancelled += files.len()
                                - (row.bin
                                    + row.for_good
                                    + row.changed
                                    + row.refused
                                    + row.cancelled);
                        }
                    }
                    if row.bin + row.for_good > 0 {
                        result.reread.push(dir.clone());
                    }
                    result.folders.insert(dir, row);
                }
                let mut state = finished.lock().unwrap_or_else(|e| e.into_inner());
                state.history.retain(|&stamp, record| {
                    if stamp > result.moves_through { return true; }
                    record.parts.retain(|part| {
                        result
                            .folders
                            .get(&part.dir)
                            .is_none_or(|r| r.bin + r.for_good == 0)
                    });
                    !record.parts.is_empty()
                });
                drop(_guard);
                state.empty_reports.push_back(result);
            })
            .map_err(|_| SubmitError::WorkerUnavailable)?;
        Ok(())
    }
    /// Drain every completion, even after navigation, to retire photo-view Move offers.
    pub(crate) fn take_empty_rejected_result(&self) -> Option<EmptyRejectedResult> {
        let result = self
            .finished
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .empty_reports
            .pop_front()?;
        for dir in &result.reread {
            (self.retire_photo_moves)(dir, result.moves_through);
        }
        Some(result)
    }
}

fn run_folder(
    root: &Path,
    dir: &Path,
    drive_asks: bool,
    files: &BTreeMap<PathBuf, Identity>,
    io: &dyn DeleteIo,
    cancel: &AtomicBool,
    row: &mut EmptyFolderResult,
) {
    let rejected = dir.join("Rejected");
    if !worker::local_dir(root, &rejected) || io.drive_asks(dir) != drive_asks {
        row.refused = files.len();
        return;
    }
    let check = |path: &Path| -> Result<(), DeleteIssue> {
        if !worker::local_dir(root, &rejected) {
            return Err(DeleteIssue::Refused);
        }
        let current = io.empty_identity(path)?;
        if files.get(path) != Some(&current) {
            return Err(DeleteIssue::Changed);
        }
        Ok(())
    };
    let verify = |p: &Path| !cancel.load(Ordering::Relaxed) && check(p).is_ok();
    let mut sent = std::collections::HashSet::new();
    let bin: Vec<_> = files
        .iter()
        .filter(|(_, id)| !for_good(drive_asks, **id))
        .map(|(p, _)| p.clone())
        .collect();
    if !bin.is_empty() {
        io.recycle_each(&bin, &verify, &mut |original, receipt| {
            if files
                .get(&original)
                .is_some_and(|id| !for_good(drive_asks, *id))
                && !support::still_present(&original)
                && sent.insert(original)
            {
                row.bin += 1;
                row.bin_without_receipt += usize::from(receipt.is_none());
            }
        });
    }
    for (path, &id) in files {
        if sent.contains(path) {
            continue;
        }
        if cancel.load(Ordering::Relaxed) {
            row.cancelled += 1;
            continue;
        }
        match check(path) {
            Ok(()) if for_good(drive_asks, id) && fs::remove_file(path).is_ok() => {
                row.for_good += 1
            }
            Err(DeleteIssue::Changed | DeleteIssue::Missing) => row.changed += 1,
            _ => row.refused += 1,
        }
    }
}

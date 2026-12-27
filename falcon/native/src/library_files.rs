//! File actions on tiles bound to one live Library publication. The photo view
//! and the Library share the file queue, busy flag, quit latch and action clock.

use crate::{
    file_queue::FileQueue,
    head_service::PhotoKey,
    roll_model::{FileSelection, RollSnapshot, SelectionPublication},
    support::{self, CopyContent},
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, VecDeque},
    io,
    panic::{catch_unwind, AssertUnwindSafe},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, SystemTime},
};

#[cfg(test)]
mod tests;
mod worker;
pub(crate) mod delete;
mod delete_disk;
pub(crate) mod empty;
pub(crate) mod export;
pub(crate) use worker::local_dir;
pub(crate) use delete::DeleteJob;
#[cfg(test)]
use delete::DeletePlan;
use delete::{DeleteIo, DeleteResult};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PicksDestination {
    EachFolder,
    Root,
}

#[derive(Clone, Copy)]
enum Operation {
    Copy(PicksDestination, CopyContent),
    Move,
}
impl Operation {
    fn destination(self, root: &Path, source: &Path) -> PathBuf {
        match self {
            Self::Copy(PicksDestination::Root, _) => root.join(support::PICKS_SUBFOLDER),
            Self::Copy(PicksDestination::EachFolder, _) => source.join(support::PICKS_SUBFOLDER),
            Self::Move => source.join("Rejected"),
        }
    }
}

fn selected_folders(selection: &FileSelection) -> impl Iterator<Item = &Path> {
    let snapshot = selection.snapshot();
    let mut seen = std::collections::HashSet::new();
    selection.keys().iter().filter_map(move |key| {
        if seen.contains(&key.folder) || !snapshot.included_folders.contains(&key.folder) {
            return None;
        }
        let node = snapshot.folders.get(&key.folder)?;
        if key.row as usize >= node.record.len() {
            return None;
        }
        seen.insert(key.folder);
        Some(node.path.as_path())
    })
}

/// Freeze the folders a worker will touch and submit only their unsent rating changes.
fn flush_rating_folders(dirs: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut dirs: Vec<_> = dirs.into_iter().collect();
    dirs.sort_unstable();
    dirs.dedup();
    crate::library_persistence::flush_ratings(&dirs);
    dirs
}

type WriterReady = Arc<dyn Fn(Vec<PathBuf>) -> bool + Send + Sync>;

/// Counts of individual photo files. Sidecar counts are separate. Missing keys have no path.
#[derive(Default, Debug)]
pub(crate) struct FolderResult {
    pub(crate) completed: usize,
    /// All successful file transfers, including sidecars. For Undo the pairs point back home.
    pub(crate) pairs: Vec<(PathBuf, PathBuf)>,
    pub(crate) already_there: usize,
    pub(crate) refused: usize,
    pub(crate) cloud: usize,
    pub(crate) cancelled: usize,
    /// Copy found no requested content, or Move kept a local file beside its unavailable partner.
    pub(crate) skipped: usize,
    pub(crate) side_completed: usize,
    pub(crate) side_refused: usize,
    pub(crate) side_cancelled: usize,
    pub(crate) side_cloud: usize,
    pub(crate) manifest_failed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResultKind {
    Copy(PicksDestination),
    Move,
    Undo,
}

pub(crate) struct FileResult {
    pub(crate) outputs: Option<crate::roll_model::arrivals::OwnOutputs>,
    pub(crate) kind: ResultKind,
    pub(crate) folders: BTreeMap<PathBuf, FolderResult>,
    pub(crate) missing_keys: usize,
    pub(crate) barrier_refused: bool,
    /// The worker unwound. Counts and pairs describe work observed before the interruption.
    pub(crate) interrupted: bool,
    /// One request per changed source folder. Consume only against the issuing walk.
    reread: Vec<PathBuf>,
    pub(crate) stamp: Option<u64>,
    root: Arc<PathBuf>,
}
impl FileResult {
    fn new(root: Arc<PathBuf>, kind: ResultKind) -> Self {
        Self {
            kind,
            outputs: None,
            root,
            folders: BTreeMap::new(),
            missing_keys: 0,
            barrier_refused: false,
            interrupted: false,
            reread: Vec::new(),
            stamp: None,
        }
    }

    /// The top folder of the roll the run was started over.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: no screen lists one shown folder again; the Library asks a fresh walk (library_file_ops.rs)"))]
    pub(crate) fn rereads_for(&self, live: &RollSnapshot) -> &[PathBuf] {
        if root(live).is_some_and(|r| Arc::ptr_eq(&self.root, r)) {
            &self.reread
        } else {
            &[]
        }
    }

    fn finish_move(&mut self, parts: &[Part]) {
        self.reread.extend(
            parts.iter()
                .filter(|p| {
                    self.folders
                        .get(&p.dir)
                        .is_some_and(|r| !r.pairs.is_empty())
                })
                .map(|p| p.dir.clone()),
        );
    }
}

fn root(s: &RollSnapshot) -> Option<&Arc<PathBuf>> {
    s.folders
        .get(&0)
        .filter(|node| node.parent.is_none())
        .map(|node| &node.path)
}

type Stamp = (u64, SystemTime);

#[derive(Clone)]
struct Moved {
    from: PathBuf,
    to: PathBuf,
    stamp: Option<Stamp>,
    side: bool,
    /// A sidecar's original photo. Keep the sidecar in Rejected when that photo cannot return.
    photo: PathBuf,
    /// Established at the successful return of the photo. It survives a refused sidecar retry.
    returned_photo: Option<Stamp>,
}
#[derive(Clone)]
struct Part {
    folder: u32,
    dir: PathBuf,
    files: Vec<Moved>,
}

struct MoveRecord {
    root: Arc<PathBuf>,
    parts: Vec<Part>,
}

/// One record the engine holds ([`FileActions::held`]).
pub(crate) struct Held {
    pub(crate) stamp: u64,
    /// The top folder of the roll the act was started over.
    pub(crate) root: Arc<PathBuf>,
    /// It can be taken back now (a delete being recovered cannot).
    pub(crate) ready: bool,
}
fn folders_in_scope<'a>(
    live: &RollSnapshot,
    issued_root: &Path,
    mut owners: impl Iterator<Item = (u32, &'a Path)>,
) -> bool {
    root(live).is_some_and(|r| r.as_path() == issued_root) && owners.all(|(folder, dir)| {
        let contains = |ix| live.folders.get(&ix).is_some_and(|n| n.path.as_path() == dir);
        (live.included_folders.contains(&folder) && contains(folder))
            || live.included_folders.iter().copied().any(contains)
    })
}

impl MoveRecord {
    fn in_scope(&self, live: &RollSnapshot) -> bool {
        folders_in_scope(live, &self.root, self.parts.iter().map(|p| (p.folder, p.dir.as_path())))
    }
}

#[derive(Default)]
struct Finished {
    empty_reports: VecDeque<empty::EmptyRejectedResult>,
    delete_reports: VecDeque<DeleteResult>,
    deleted: BTreeMap<u64, delete::Deleted>,
    reports: VecDeque<FileResult>,
    history: BTreeMap<u64, MoveRecord>,
    exports: VecDeque<export::ExportResult>,
}
pub(crate) struct FileActions {
    empty_probes: Arc<std::sync::atomic::AtomicUsize>,
    retire_photo_moves: RetirePhotoMoves,
    queue: FileQueue,
    delete_io: Arc<dyn DeleteIo>,
    writer_ready: WriterReady,
    busy: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    clock: Rc<Cell<u64>>,
    export_progress: Arc<crate::raw_export::ExportProgress>,
    #[cfg(test)]
    after_group: Arc<dyn Fn(usize) + Send + Sync>,
    #[cfg(test)]
    after_moved_file: Arc<dyn Fn() + Send + Sync>,
    finished: Arc<Mutex<Finished>>,
}
thread_local! {
    static ACTIONS: RefCell<Weak<FileActions>> = const { RefCell::new(Weak::new()) };
}
type RetirePhotoMoves = Rc<dyn Fn(&Path, u64)>;
pub(crate) fn install(
    queue: FileQueue,
    busy: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    clock: Rc<Cell<u64>>,
    export_progress: Arc<crate::raw_export::ExportProgress>,
    retire_photo_moves: RetirePhotoMoves,
) -> Rc<FileActions> {
    install_over(queue, busy, cancel, clock, export_progress, retire_photo_moves, Arc::new(delete::Disk))
}

/// FOR THE ROWS OF THE LIBRARY'S INTERFACE (`library_file_ops_tests.rs`): the actions over a STAND-IN bin, the folder
/// `bin` beside the generated tree `root`, so a row's delete or empty never reaches the real Recycle Bin and nothing
/// is deleted for good. A file "sent to the bin" is renamed into `bin` under a number; Recover renames it back.
#[cfg(test)]
pub(crate) fn install_with_bin_folder(busy: Arc<AtomicBool>, root: PathBuf, bin: PathBuf) -> Rc<FileActions> {
    install_with_bin_folder_on(busy, Rc::default(), root, bin)
}

/// [`install_with_bin_folder`] on the act clock `clock`: the app's ONE clock, which the Library's marks take their
/// stamps off too (`library_marks::bind`), so a row can order a delete or a move against a star as Ctrl+Z does. A row
/// keeps a delete on its way for as long as the file `hold` stands in `bin`: the job waits there before it sends its
/// first file (30 seconds at most, so a row that fails cannot leave a worker waiting). A row that ended took `bin`
/// away: a delete of its still waiting or running then sends nothing more.
#[cfg(test)]
pub(crate) fn install_with_bin_folder_on(busy: Arc<AtomicBool>, clock: Rc<Cell<u64>>, root: PathBuf, bin: PathBuf) -> Rc<FileActions> {
    struct FolderBin {
        root: PathBuf,
        bin: PathBuf,
        next: std::sync::atomic::AtomicUsize,
    }
    impl DeleteIo for FolderBin {
        fn drive_asks(&self, _: &Path) -> bool {
            false
        }
        fn recycle_each(&self, paths: &[PathBuf], verify: &(dyn Fn(&Path) -> bool + Sync), record: &mut dyn FnMut(PathBuf, Option<PathBuf>)) {
            let end = std::time::Instant::now() + Duration::from_secs(30);
            while self.bin.join("hold").exists() && std::time::Instant::now() < end {
                std::thread::sleep(Duration::from_millis(2));
            }
            for original in paths {
                assert!(original.starts_with(&self.root), "only the row's generated files");
                if !verify(original) {
                    continue;
                }
                let held = self.bin.join(self.next.fetch_add(1, Ordering::Relaxed).to_string());
                if let Err(refused) = std::fs::rename(original, &held) {
                    // A row that ended took its bin folder away: its delete, still waiting or running, sends no more.
                    assert!(!self.bin.is_dir(), "the stand-in bin takes {}: {refused}", original.display());
                    return;
                }
                record(original.clone(), Some(held));
            }
        }
        fn restore(&self, original: &Path, locator: &Path) -> delete_disk::RestoreStatus {
            assert_eq!(locator.parent(), Some(self.bin.as_path()));
            if original.exists() {
                return delete_disk::RestoreStatus::Occupied;
            }
            if !locator.exists() {
                return delete_disk::RestoreStatus::Missing;
            }
            std::fs::rename(locator, original).unwrap();
            delete_disk::RestoreStatus::Returned
        }
    }
    let io = Arc::new(FolderBin { root, bin, next: Default::default() });
    install_over(crate::file_queue::FileQueue::new(), busy, Arc::default(), clock, Arc::default(), Rc::new(|_, _| {}), io)
}

fn install_over(
    queue: FileQueue,
    busy: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    clock: Rc<Cell<u64>>,
    export_progress: Arc<crate::raw_export::ExportProgress>,
    retire_photo_moves: RetirePhotoMoves,
    delete_io: Arc<dyn DeleteIo>,
) -> Rc<FileActions> {
    let actions = Rc::new(FileActions {
        empty_probes: Default::default(),
        retire_photo_moves,
        queue,
        delete_io,
        busy,
        cancel,
        clock,
        export_progress,
        writer_ready: Arc::new(|dirs| support::writer_confirmed_for(dirs, Duration::from_secs(10))),
        #[cfg(test)]
        after_group: Arc::new(|_| {}),
        #[cfg(test)]
        after_moved_file: Arc::new(|| {}),
        finished: Default::default(),
    });
    ACTIONS.with(|a| *a.borrow_mut() = Rc::downgrade(&actions));
    actions
}
pub(crate) fn actions() -> Option<Rc<FileActions>> {
    ACTIONS.with(|a| a.borrow().upgrade())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SubmitError {
    /// The list changed. Nothing was queued, counted or transferred for these choices.
    ListChanged { selected: usize },
    /// This Delete plan required the person's confirmation before submission.
    ConfirmationRequired,
    Busy,
    MissingRoot,
    OutsideScope,
    WorkerUnavailable,
}

fn check_publication(publication: &SelectionPublication) -> Result<(), SubmitError> {
    if publication.is_current() {
        Ok(())
    } else {
        Err(SubmitError::ListChanged { selected: publication.selected })
    }
}

impl FileActions {
    /// Copy the bound selection only if its publication is live at this press.
    pub(crate) fn copy_picks(
        &self,
        selection: FileSelection,
        dest: PicksDestination,
        content: CopyContent,
    ) -> Result<(), SubmitError> {
        self.start(selection, Operation::Copy(dest, content))
    }

    /// Move a live selection. A partial result, including after an interruption, offers
    /// one Undo for exactly the files that moved.
    pub(crate) fn move_rejected(
        &self,
        selection: FileSelection,
    ) -> Result<(), SubmitError> {
        self.start(selection, Operation::Move)
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's file controls (copy, move, delete, empty Rejected) consume it (header of library_files.rs)"))]
    pub(crate) fn offer(&self, snapshot: &RollSnapshot) -> Option<u64> {
        if self.busy.load(Ordering::SeqCst) {
            return None;
        }
        self.finished
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .history
            .iter()
            .rev()
            .find(|(_, record)| record.in_scope(snapshot))
            .map(|(&stamp, _)| stamp)
    }

    /// Queue the recorded files in scope. On interruption the result reports the returns
    /// already made, and the same stamp offers any files still outstanding.
    #[cfg_attr(not(test), expect(dead_code, reason = "the engine's rows take a move back over a live roll; the Library's notice takes it back from the record alone (undo_move_held)"))]
    pub(crate) fn undo_move(
        &self,
        snapshot: Arc<RollSnapshot>,
        stamp: u64,
    ) -> Result<(), SubmitError> {
        if self.busy.load(Ordering::SeqCst) {
            return Err(SubmitError::Busy);
        }
        root(&snapshot).ok_or(SubmitError::MissingRoot)?;
        let state = self.finished.lock().unwrap_or_else(|e| e.into_inner());
        if !state.history.get(&stamp).is_some_and(|r| r.in_scope(&snapshot)) {
            return Err(SubmitError::OutsideScope);
        }
        drop(state);
        self.undo_move_held(stamp)
    }

    /// Queue the move recorded under `stamp` back, from the record alone: its top folder and its folders are the
    /// record's, so no roll needs to be shown or walked to the end (the Library's notice, `library_file_ops.rs`, offers
    /// it while the Library covers the move and presses it at any time of a walk). `OutsideScope`: no such record.
    pub(crate) fn undo_move_held(&self, stamp: u64) -> Result<(), SubmitError> {
        if self.busy.load(Ordering::SeqCst) {
            return Err(SubmitError::Busy);
        }
        let mut state = self.finished.lock().unwrap_or_else(|e| e.into_inner());
        let record = state.history.remove(&stamp).ok_or(SubmitError::OutsideScope)?;
        drop(state);
        let root = record.root.clone();
        if self.queue.quiet() {
            self.cancel.store(false, Ordering::SeqCst);
        }
        let dirs = flush_rating_folders(record.parts.iter().flat_map(|p| [p.dir.clone(), p.dir.join("Rejected")]));
        self.queue.push_library_undo(UndoJob {
            dirs,
            seq: stamp,
            root,
            record,
            #[cfg(test)]
            after_moved_file: self.after_moved_file.clone(),
            writer_ready: self.writer_ready.clone(),
            finished: self.finished.clone(),
            cancel: self.cancel.clone(),
        });
        Ok(())
    }

    /// The stamps of the moves `live` can still undo, oldest first: the Library offers a notice's Undo by its own
    /// stamp (`library_file_ops::offers`).
    pub(crate) fn move_stamps(&self, live: &RollSnapshot) -> Vec<u64> {
        let state = self.finished.lock().unwrap_or_else(|e| e.into_inner());
        state.history.iter().filter(|(_, record)| record.in_scope(live)).map(|(&stamp, _)| stamp).collect()
    }

    /// Every record the engine still holds, moves and deletes, whatever the roll shows: its stamp, its top folder, and
    /// whether it can be taken back now (a delete being recovered cannot). A notice's act is retired only when its
    /// stamp has left this list (`library_file_ops::offered`).
    pub(crate) fn held(&self) -> Vec<Held> {
        let state = self.finished.lock().unwrap_or_else(|e| e.into_inner());
        let moves = state.history.iter().map(|(&stamp, record)| Held { stamp, root: record.root.clone(), ready: true });
        let mut held: Vec<Held> = moves.chain(delete::held(&state)).collect();
        held.sort_unstable_by_key(|h| h.stamp);
        held
    }

    pub(crate) fn take_result(&self) -> Option<FileResult> {
        self.finished
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reports
            .pop_front()
    }

    /// The newest stamp handed out by the app's one act clock. Read straight after `move_rejected` or `delete` accepted
    /// a press, it is that act's own stamp: each takes exactly one, on this thread, as the last thing it reads of the
    /// clock (`library_file_ops::answered` notes the act as on its way under it, for Ctrl+Z).
    pub(crate) fn newest_stamp(&self) -> u64 {
        self.clock.get()
    }

    /// No file operation runs and no job waits in the file queue. Read BEFORE the results are taken, a true answer
    /// means every act accepted so far has its result ready to take: a move's busy flag falls under the results' lock
    /// just before its result is pushed, and the queue reads quiet only after a job has pushed its own.
    pub(crate) fn idle(&self) -> bool {
        !self.busy.load(Ordering::SeqCst) && self.queue.quiet()
    }

    fn start(
        &self,
        selection: FileSelection,
        op: Operation,
    ) -> Result<(), SubmitError> {
        check_publication(selection.publication())?;
        let root = root(selection.snapshot()).cloned().ok_or(SubmitError::MissingRoot)?;
        if !self.queue.quiet() || self.busy.swap(true, Ordering::SeqCst) {
            return Err(SubmitError::Busy);
        }
        let guard = support::FlagGuard(self.busy.clone());
        let destinations: Vec<_> = selected_folders(&selection).map(|dir| op.destination(&root, dir)).collect();
        let dirs = flush_rating_folders(selected_folders(&selection).map(Path::to_owned).chain(destinations.iter().cloned()));
        let outputs = crate::roll_model::arrivals::OwnOutputs::claim(destinations);
        let stamp = matches!(op, Operation::Move).then(|| crate::next_act_seq(&self.clock));
        self.cancel.store(false, Ordering::SeqCst);
        // Copy picks shows the progress card, as Export does (the owner, 6 December 2026): at 0 of its photos at once,
        // each photo counted by the worker (`worker::transfer`), the card ended by the run's guard as Export's.
        let progress = matches!(op, Operation::Copy(..)).then(|| {
            self.export_progress.begin_copy(selection.keys().len());
            support::RunGuard(self.export_progress.clone())
        });
        let writer_ready = self.writer_ready.clone();
        let (finished, cancel) = (self.finished.clone(), self.cancel.clone());
        #[cfg(test)]
        let after_group = self.after_group.clone();
        #[cfg(test)]
        let after_moved_file = self.after_moved_file.clone();
        std::thread::Builder::new()
            .name("library-files".into())
            .spawn(move || {
                let _guard = guard;
                let counted = progress.as_ref().map(|run| &*run.0);
                let kind = match op {
                    Operation::Copy(dest, _) => ResultKind::Copy(dest),
                    Operation::Move => ResultKind::Move,
                };
                let mut result = FileResult::new(root.clone(), kind);
                result.outputs = Some(outputs);
                let mut parts = Vec::<Part>::new();
                #[cfg(test)]
                let after_group = after_group.as_ref();
                #[cfg(not(test))]
                let after_group = &|_: usize| {};
                let run = || {
                    if !writer_ready(dirs) {
                        result.barrier_refused = true;
                        return;
                    }
                    worker::transfer(
                        &selection,
                        op,
                        &root,
                        &cancel,
                        &mut result,
                        counted,
                        after_group,
                        |node, file| {
                            if parts.last().is_none_or(|p| p.folder != node.ix) {
                                parts.push(Part {
                                    folder: node.ix,
                                    dir: node.path.as_ref().clone(),
                                    files: Vec::new(),
                                });
                            }
                            parts.last_mut().unwrap().files.push(file);
                            #[cfg(test)]
                            after_moved_file();
                        },
                    );
                };
                if matches!(op, Operation::Move) {
                    result.interrupted = catch_unwind(AssertUnwindSafe(run)).is_err();
                    result.finish_move(&parts);
                } else {
                    run();
                }
                let mut state = finished.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(seq) = stamp.filter(|_| !parts.is_empty()) {
                    state.history.insert(seq, MoveRecord { root, parts });
                    result.stamp = Some(seq);
                }
                drop(progress); // Copy picks' card ends before the busy flag falls and the result is taken
                drop(_guard);
                state.reports.push_back(result);
            })
            .map_err(|_| SubmitError::WorkerUnavailable)?;
        Ok(())
    }
}

pub(crate) struct UndoJob {
    dirs: Vec<PathBuf>,
    pub(crate) seq: u64,
    pub(crate) root: Arc<PathBuf>,
    record: MoveRecord,
    #[cfg(test)]
    after_moved_file: Arc<dyn Fn() + Send + Sync>,
    writer_ready: WriterReady,
    cancel: Arc<AtomicBool>,
    finished: Arc<Mutex<Finished>>,
}
impl UndoJob {
    pub(crate) fn run(self) {
        let mut result = FileResult::new(self.root.clone(), ResultKind::Undo);
        let mut parts = self.record.parts;
        let mut returned = HashMap::new();
        result.interrupted = catch_unwind(AssertUnwindSafe(|| {
            if !(self.writer_ready)(self.dirs) {
                result.barrier_refused = true;
            } else {
                worker::restore(
                    &mut parts,
                    &self.root,
                    &self.cancel,
                    &mut result,
                    &mut returned,
                    #[cfg(test)]
                    self.after_moved_file.as_ref(),
                );
            }
        }))
        .is_err();
        result.finish_move(&parts);
        // A stop can fall between returning a photo and visiting its sidecar.
        if result.interrupted && !returned.is_empty() {
            for part in &mut parts {
                for file in part.files.iter_mut().filter(|f| f.side) {
                    if let Some(stamp) = returned.get(&file.photo) {
                        file.returned_photo = *stamp;
                    }
                }
            }
        }
        parts.retain(|p| !p.files.is_empty());
        let mut state = self.finished.lock().unwrap_or_else(|e| e.into_inner());
        if !parts.is_empty() {
            state.history.insert(
                self.seq,
                MoveRecord {
                    root: self.root,
                    parts,
                },
            );
            result.stamp = Some(self.seq);
        }
        state.reports.push_back(result);
    }
}

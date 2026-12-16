//! Per-run RAW export policy and progress. No rendering settings or image cache live here.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use crate::support::{write_local_web_manifest, write_web_manifest, ManifestOutcome, ManifestRec};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RawExportPolicy {
    #[default]
    Skip,
    CameraPreview,
    Develop,
}

impl RawExportPolicy {
    pub(crate) fn from_index(index: i32) -> Self {
        match index {
            1 => Self::CameraPreview,
            2 => Self::Develop,
            _ => Self::Skip,
        }
    }
}

// Keep the existing preview/finished export regressions unchanged. Production callers capture the
// explicit three-way policy; no persisted boolean can silently acquire the Develop meaning.
#[cfg(test)]
impl From<bool> for RawExportPolicy {
    fn from(include: bool) -> Self {
        if include {
            Self::CameraPreview
        } else {
            Self::Skip
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WebPixelSource {
    Finished,
    CameraPreview,
    DevelopedRaw,
}

pub(crate) fn web_pixel_source(
    shot: &falcon_decode::Shot,
    policy: RawExportPolicy,
) -> Option<WebPixelSource> {
    if shot.is_unsupported() {
        None
    } else if shot.has_jpg {
        // The owner's RAW-only scope is independent of the viewer's RAW toggle.
        Some(WebPixelSource::Finished)
    } else if shot.raw.is_some() {
        match policy {
            RawExportPolicy::Skip => None,
            RawExportPolicy::CameraPreview => Some(WebPixelSource::CameraPreview),
            RawExportPolicy::Develop => Some(WebPixelSource::DevelopedRaw),
        }
    } else {
        None
    }
}

/// Language packs (round 2): marked here, translated where the tick publishes it.
pub(crate) const RAW_DEVELOP_CAPTION: &str =
    tr_noop!("Uses Falcon’s RAW development; colours may differ from the camera preview.");

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ExportStatus {
    pub(crate) filename: String,
    pub(crate) phase: &'static str,
}

/// Coalesce retries by destination filename, preserving the manifest merge's order semantics.
/// Repeated failed writes cannot accumulate another full batch of duplicate records in memory.
#[derive(Default)]
struct PendingManifest {
    outcomes: BTreeMap<String, (ManifestOutcome, Option<ManifestRec>)>,
    sources: BTreeMap<String, PathBuf>,
    dirty: bool,
    library_access: Option<(PathBuf, bool)>,
}

impl PendingManifest {
    fn record(&mut self, name: String, outcome: ManifestOutcome, rec: Option<ManifestRec>) {
        self.dirty = true;
        if outcome == ManifestOutcome::Failed {
            self.sources.remove(&name);
        }
        match outcome {
            ManifestOutcome::Ok | ManifestOutcome::Failed => {
                self.outcomes.insert(name, (outcome, rec));
            }
            // A web Skip never certifies new bytes. In particular it cannot erase a successful
            // prior run whose manifest write is still awaiting retry.
            ManifestOutcome::Skip | ManifestOutcome::Attention => {}
        }
    }

    fn flush(&self, dir: &std::path::Path) -> bool {
        if !self.dirty {
            return true;
        }
        let records: Vec<_> = self
            .outcomes
            .iter()
            .map(|(name, (outcome, rec))| (name.clone(), *outcome, *rec))
            .collect();
        if let Some((root, download)) = &self.library_access {
            write_local_web_manifest(root, dir, &records, &self.sources, *download)
        } else {
            write_web_manifest(dir, &records, &self.sources)
        }
    }
}

#[derive(Default)]
pub(crate) struct CompletedWebExports {
    dir: Option<PathBuf>,
    pending: std::collections::BTreeMap<PathBuf, PendingManifest>,
    closed: bool,
}

impl CompletedWebExports {
    pub(crate) fn is_closed(&self) -> bool {
        self.closed
    }

    pub(crate) fn record(&mut self, name: String, rec: Option<ManifestRec>) {
        self.record_with_source(name, rec, None);
    }

    pub(crate) fn record_with_source(
        &mut self,
        name: String,
        rec: Option<ManifestRec>,
        source: Option<&Path>,
    ) {
        if let Some(dir) = self.dir.as_ref() {
            if let Some(batch) = self.pending.get_mut(dir) {
                // Keep ownership beside the successful rename, including on a shutdown flush.
                if let Some(source) = source {
                    batch.sources.insert(name.clone(), source.to_owned());
                } else {
                    batch.sources.remove(&name);
                }
                batch.record(name, ManifestOutcome::Ok, rec);
            }
        }
    }
}

/// The card's file line, plus Copy picks' files being copied right now (`ExportProgress::begin_file`), oldest first,
/// each told apart by its turn number (folders copied at once can hold files of the same name).
#[derive(Default)]
struct CardLine {
    line: ExportStatus,
    in_hand: Vec<(u64, String)>,
    /// The turn the line names, while that file is being copied.
    shown: Option<u64>,
    next_turn: u64,
}

/// One file of Copy picks being copied (`ExportProgress::begin_file`); its drop ends the file's turn.
pub(crate) struct FileTurn<'a> {
    progress: &'a ExportProgress,
    turn: u64,
}

impl Drop for FileTurn<'_> {
    fn drop(&mut self) {
        self.progress.end_file(self.turn);
    }
}

#[cfg(test)]
type FileInHandHook = Box<dyn Fn(&str) + Send + Sync>;
#[cfg(test)]
type BeforePublishHook = Box<dyn FnOnce(&ExportProgress) + Send>;

/// The UI reads status and changes Cancel without taking the publication lock. That lock covers
/// only destination publication + its completed-record append, never RAW decode or encoding.
#[derive(Default)]
pub(crate) struct ExportProgress {
    pub(crate) running: AtomicBool,
    /// The run on the card is Copy picks (the photo view's `transfers::copy_picks`, the Library's
    /// `library_files::FileActions::copy_picks`): the same card, fed by its counts, without Export's Cancel and phase
    /// line (Copy picks has no stop and no phase). Each run's start sets it; `transfers::publish_export_progress` shows it.
    pub(crate) copying: AtomicBool,
    pub(crate) cancel: AtomicBool,
    pub(crate) done: AtomicUsize,
    pub(crate) total: AtomicUsize,
    status: Mutex<CardLine>,
    completed: Mutex<CompletedWebExports>,
    #[cfg(test)]
    pub(crate) before_publish: Mutex<Option<BeforePublishHook>>,
    /// Every file name the card was given, in order, as `set_status` received it (tests only).
    #[cfg(test)]
    pub(crate) names_given: Mutex<Vec<String>>,
    /// Called by the Library's Copy picks with each file's name once the card names it and before its copy is done
    /// (tests only).
    #[cfg(test)]
    pub(crate) file_in_hand: std::sync::OnceLock<FileInHandHook>,
}

impl ExportProgress {
    /// Copy picks starts, on the window thread before its worker: the card shows it at 0 of `total` photos (no file name,
    /// no phase). Its worker names each file as it copies it (the photo view's `set_status`; the Library's `begin_file`,
    /// no phase) and clears the name at the end, counts each photo done (`ExportItemDone`) and holds a `RunGuard`, which
    /// ends the card as Export's ends. Export's own cancel flag and records are not touched.
    pub(crate) fn begin_copy(&self, total: usize) {
        self.done.store(0, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
        self.set_status("", "");
        self.copying.store(true, Ordering::Relaxed);
        self.running.store(true, Ordering::Relaxed);
    }

    #[cfg(test)]
    fn record_name_given(&self, filename: &str) {
        if !filename.is_empty() {
            self.names_given.lock().unwrap_or_else(|e| e.into_inner()).push(filename.into());
        }
    }

    fn lock_status(&self) -> MutexGuard<'_, CardLine> {
        self.status.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn set_status(&self, filename: &str, phase: &'static str) {
        #[cfg(test)]
        self.record_name_given(filename);
        let mut s = self.lock_status();
        s.line = ExportStatus {
            filename: filename.into(),
            phase,
        };
        s.shown = None;
    }

    /// The Library's Copy picks starts copying a file (several at once into each folder's own Picks): the line names it
    /// until another file starts, as `set_status` does. When the file the line names ends while others are still being
    /// copied, the line names the most recently started of those; when none is, the line keeps its name, as between
    /// Export's files.
    pub(crate) fn begin_file(&self, filename: &str) -> FileTurn<'_> {
        #[cfg(test)]
        self.record_name_given(filename);
        let mut s = self.lock_status();
        let turn = s.next_turn;
        s.next_turn += 1;
        s.in_hand.push((turn, filename.into()));
        s.line = ExportStatus {
            filename: filename.into(),
            phase: "",
        };
        s.shown = Some(turn);
        FileTurn {
            progress: self,
            turn,
        }
    }

    fn end_file(&self, turn: u64) {
        let mut s = self.lock_status();
        if let Some(ix) = s.in_hand.iter().position(|(t, _)| *t == turn) {
            s.in_hand.remove(ix);
        }
        if s.shown != Some(turn) {
            return;
        }
        match s.in_hand.last() {
            Some((next, name)) => {
                let (next, name) = (*next, name.clone());
                #[cfg(test)]
                self.record_name_given(&name);
                s.line.filename = name;
                s.shown = Some(next);
            }
            None => s.shown = None,
        }
    }

    pub(crate) fn status(&self) -> ExportStatus {
        self.lock_status().line.clone()
    }

    pub(crate) fn begin_manifest(&self, dir: PathBuf, library_access: Option<(&Path, bool)>) -> bool {
        let mut completed = self.lock_publication();
        if library_access.is_some() && self.cancel.load(Ordering::Relaxed) {
            return false;
        }
        // Preserve failed writes from earlier runs, including runs in another folder.
        let batch = completed.pending.entry(dir.clone()).or_default();
        batch.library_access = library_access.map(|(root, download)| (root.to_owned(), download));
        completed.dir = Some(dir);
        completed.closed = false;
        true
    }

    pub(crate) fn lock_publication(&self) -> MutexGuard<'_, CompletedWebExports> {
        self.completed.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn manifest_pending(&self, dir: &Path) -> bool {
        self.lock_publication().pending.get(dir).is_some_and(|batch| batch.dirty)
    }

    #[cfg(test)]
    pub(crate) fn run_before_publish_hook(&self) {
        let hook = self.before_publish.lock().unwrap().take();
        if let Some(hook) = hook {
            hook(self);
        }
    }

    pub(crate) fn finish_manifest(
        &self,
        records: &[(String, ManifestOutcome, Option<ManifestRec>)],
    ) -> bool {
        let mut completed = self.lock_publication();
        let mut saved = true;
        if !completed.closed {
            if let Some(dir) = completed.dir.clone() {
                if let Some(batch) = completed.pending.get_mut(&dir) {
                    for (name, outcome, rec) in records {
                        batch.record(name.clone(), *outcome, *rec);
                    }
                    saved = batch.flush(&dir);
                    if saved {
                        completed.pending.remove(&dir);
                    }
                }
            }
            // Closing publication and persisting records are separate facts. A transient sharing
            // or rename failure retains the pending outcomes for a later run or shutdown retry.
            completed.closed = true;
        } else if let Some(dir) = &completed.dir {
            saved = !completed.pending.contains_key(dir);
        }
        saved
    }

    /// Called after the event loop has exited, on every exit route. The cancel flag plus the same
    /// publication lock linearizes this snapshot against a completed rename. A slow RAW can remain
    /// in the decoder beyond the Mac ten-second boundary, but cannot publish after this flush.
    /// Pending names are coalesced with O(log N) updates; there are no per-file manifest rewrites.
    pub(crate) fn stop_and_flush_completed(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        let mut completed = self.lock_publication();
        completed.closed = true;
        completed.pending.retain(|dir, batch| !batch.flush(dir));
    }
}

/// Every normal outcome (including skip/failure) completes one counted item. Cancellation in the
/// current item explicitly disarms this guard, so N/N means the last item really finished.
pub(crate) struct ExportItemDone<'a> {
    progress: &'a ExportProgress,
    completed: bool,
}

impl<'a> ExportItemDone<'a> {
    pub(crate) fn new(progress: &'a ExportProgress) -> Self {
        Self {
            progress,
            completed: true,
        }
    }
    pub(crate) fn cancelled(&mut self) {
        self.completed = false;
    }
}

impl Drop for ExportItemDone<'_> {
    fn drop(&mut self) {
        if self.completed && !std::thread::panicking() {
            self.progress.done.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[derive(Debug)]
pub(crate) enum WebPixelError {
    Cancelled,
    Failed(String),
}

pub(crate) type WebDecodedPixels = Result<(falcon_decode::Pixels, u32, u32), WebPixelError>;

pub(crate) fn decode_web_pixels(
    shot: &falcon_decode::Shot,
    keep: falcon_decode::Keep,
    source: WebPixelSource,
    progress: &ExportProgress,
) -> WebDecodedPixels {
    if source == WebPixelSource::DevelopedRaw {
        falcon_decode::develop_raw_pixels_for_export(shot, keep, || {
            progress.cancel.load(Ordering::Relaxed)
        })
        .map_err(|e| {
            if e.is::<falcon_decode::RawExportCancelled>() {
                WebPixelError::Cancelled
            } else {
                WebPixelError::Failed(e.to_string())
            }
        })
    } else {
        falcon_decode::decode_full_pixels(shot, keep)
            .map_err(|e| WebPixelError::Failed(e.to_string()))
    }
}

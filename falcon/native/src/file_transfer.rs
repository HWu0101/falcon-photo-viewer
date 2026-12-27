//! Copy, move and export on disk: the `.part` claims and their recovery, the export manifest, `export_marked`, moving
//! rejected photos and undoing it, emptying Rejected, side files (XMP) that travel with a photo, the web export run and
//! its collision and cloud scans, and the result clauses.
use super::*;

// ─── v0.8.128 (A1.3, ported from the branch's v0.9.61 / round-4 audit C2): THE IN-PROGRESS MARKER ─
// `claim_new` gives the copy an atomic no-overwrite RESERVATION and nothing else: the bytes then
// stream straight into the reserved file, so a quit / crash / power cut mid-file leaves a TRUNCATED
// file at the deliverable's own name — and the next run's `claim_new` fails `AlreadyExists` and
// reports it "skip (exists)". The truncation is then invisible for ever, which is the corruption
// masking this protocol closes.
//
// The shape (identical for copy and for the cross-volume move fallback):
//   1. `claim_new(final)`  — still the reservation, still never overwrites anything.
//   2. write the bytes to a sibling `<final>.part`.
//   3. `rename(<final>.part, final)` — which REPLACES, on Windows as on Unix (std has no
//      no-replace rename; MoveFileExW carries MOVEFILE_REPLACE_EXISTING). That is sound here for
//      exactly one reason: the only thing the rename can ever land on is the 0-byte placeholder WE
//      claimed in step 1, so the never-overwrite contract this function documents is preserved.
// The `.part` sibling doubles as the in-progress marker: a `<final>` with a `<final>.part` beside
// it is the fingerprint of a run that died between steps 1 and 3.

/// v0.8.128 (A1.4): the web export's instance-unique `.part` counter (the [`write_atomic`] pattern —
/// pid + counter, so two Falcons exporting one folder never share a temp name). The COPY path's
/// marker is deliberately NOT unique: there it doubles as the crash fingerprint the next run reads.
static WEB_PART_CTR: AtomicU64 = AtomicU64::new(0);

/// The sibling in-progress marker for a destination: `<final>.part` (deterministic BECAUSE it is a
/// marker — a unique name per run could not be recognised by the next one).
pub(crate) fn part_marker(to: &Path) -> PathBuf {
    let mut s = to.as_os_str().to_os_string();
    s.push(".part");
    PathBuf::from(s)
}

/// What to do about a destination that already exists when we tried to claim it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DestVerdict {
    /// A complete, matching deliverable is already there — the ordinary re-run skip.
    Skip,
    /// Something we must NOT quietly skip: a size mismatch we have NO record of (the pre-fix
    /// truncation class, including files truncated by builds before this protocol existed), a
    /// zero-byte deliverable, or a `.part` still being written by another live instance. Loud log
    /// + a counted "needs attention".
    Attention,
    /// v0.8.131 (F-P9): the size does not match the source, and the destination manifest tells us
    /// WHY it doesn't. This is the app's own headline workflow — copy to ./Picks, edit there,
    /// re-copy — and v0.8.130 reported it as a truncation warning in error styling. Neither half is
    /// an error and neither is silent: both are counted, both are logged, and the manifest is left
    /// exactly as it was so "Select new / edited" still finds the file.
    ///
    /// `dest_changed`: the live destination differs from what Falcon recorded writing — something
    /// changed it since. NEVER the word "edited": intent is unobservable, and a user who has
    /// never opened the file would be told they edited it.
    /// `!dest_changed`: the destination is exactly as Falcon left it, so the mismatch is
    /// SOURCE-side — the original has changed since the copy.
    Diverged { dest_changed: bool },
}

/// The disposition after the caller's narrow stale-empty recovery attempt. A remaining
/// marker blocks this run; this predicate never authorizes rewriting an existing file.
/// `part_present` means any marker entry exists; `dest_len`/`src_len` = the two stats, `None` when unreadable.
///
/// A missing stat can only ever produce `Skip`: this predicate ACCUSES a file of being truncated,
/// and it may only do that from evidence. Pure → unit-tested on any platform.
pub(crate) fn dest_verdict(
    part_present: bool,
    dest_len: Option<u64>,
    src_len: Option<u64>,
    // v0.8.131 (F-P9): what the DESTINATION manifest says Falcon left at this name (`None` = no
    // record, which is exactly v0.8.130's world — and its behaviour, verbatim).
    rec: Option<ManifestRec>,
) -> DestVerdict {
    match part_present {
        true => DestVerdict::Attention,
        // v0.8.131 (F-P9): the fourth verdict is decided INSIDE this branch, never as a post-hoc
        // filter over the result — a fresh `.part` must keep its Attention untouched.
        false => match (dest_len, src_len) {
            (Some(d), Some(s)) if d != s => match rec {
                // A file we never recorded writing: we cannot tell an edit from a truncation, and
                // the truncation reading is the one that must not be silenced (v0.8.128's class).
                None => DestVerdict::Attention,
                // Zero bytes is the one bad state Falcon's OWN dead run can leave at a FINAL name
                // (claim, then die). Always Attention, whatever the record says.
                Some(_) if d == 0 => DestVerdict::Attention,
                Some(r) => DestVerdict::Diverged { dest_changed: d != r.size },
            },
            _ => DestVerdict::Skip,
        },
    }
}

/// Detect any remaining filesystem entry (including a broken symlink).
/// An unreadable entry also fails closed; this operation has not claimed it.
fn part_exists(p: &Path) -> bool {
    // Do not follow symlinks: a dangling marker is still somebody else's entry.
    // An unreadable directory is not permission to create/overwrite it either.
    std::fs::symlink_metadata(p).map_or_else(
        |e| e.kind() != std::io::ErrorKind::NotFound, |_| true)
}

// Keep the established interrupted-copy timeout, narrowed to an empty regular claim.
// This is a heuristic, NOT proof that an old marker belongs to a dead writer: a live
// copy stalled for over a minute can still race recovery (the historical trade-off).
const PART_STALE_SECS: u64 = 60;

pub(super) fn part_recovery_due(modified: Option<std::time::SystemTime>, now: std::time::SystemTime) -> bool {
    modified.and_then(|t| now.duration_since(t).ok())
        .is_some_and(|age| age >= std::time::Duration::from_secs(PART_STALE_SECS))
}

fn is_empty_part_claim(to: &Path) -> bool {
    std::fs::symlink_metadata(to).is_ok_and(|m| m.file_type().is_file() && m.len() == 0)
}

/// Attempt the shared export/Undo recovery before claim_new. True means refuse this
/// attempt and keep the old manifest record, including when cleanup only partly succeeds.
/// Never open/truncate a marker: unlinking even a hard/symbolic link preserves its target.
pub(super) fn part_blocks_claim(src: &Path, to: &Path) -> bool {
    let part = part_marker(to);
    let metadata = match std::fs::symlink_metadata(&part) {
        Ok(m) => m,
        Err(e) => return e.kind() != std::io::ErrorKind::NotFound,
    };
    if !(metadata.is_file() || metadata.file_type().is_symlink())
        || !part_recovery_due(metadata.modified().ok(), std::time::SystemTime::now())
        || !is_empty_part_claim(to)
        || !std::fs::metadata(src).is_ok_and(|m| m.is_file())
    {
        return true;
    }
    if let Err(e) = std::fs::remove_file(&part) {
        log_event(&format!("file recovery: could not unlink {} ({e}); destination left untouched", part.display()));
        return true;
    }
    // A writer might have finished since the first stat. Recheck after unlink before
    // removing the claim. This narrows the race; it is not a cross-process lock.
    if !is_empty_part_claim(to) {
        log_event(&format!("file recovery: destination changed {}; left untouched", to.display()));
        return true;
    }
    if let Err(e) = remove_empty_claim_retry(to) {
        log_event(&format!("file recovery: could not remove empty claim {} ({e})", to.display()));
        return true;
    }
    log_event(&format!("file recovery: retrying interrupted output {}", to.display()));
    // Removal is not ownership. The caller must still claim_new, then create_new the marker.
    false
}

/// `rename` with a bounded retry: on Windows a freshly-written file can still be held for a beat by
/// Defender / OneDrive / an indexer (ERROR_SHARING_VIOLATION 32, ERROR_ACCESS_DENIED 5), and a
/// deliverable must not be lost to a scanner's read lock. Four tries over ~350 ms, then the error.
fn rename_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut last = std::fs::rename(from, to);
    for i in 0..3 {
        if last.is_ok() {
            return last;
        }
        std::thread::sleep(std::time::Duration::from_millis(50 * (1 << i)));
        last = std::fs::rename(from, to);
    }
    last
}

/// `remove_file` for recovery's empty claim, with `rename_retry`'s bounded retry (four tries over
/// ~350 ms; 2026-09-28 review Y2, accepted 27 October). The marker is already unlinked, so a claim
/// held for a beat by a scanner or sync client would otherwise stay as a marker-less empty file that
/// `dest_verdict` reports as Attention on every later run. Each retry first rechecks that the claim is
/// still an empty regular file, so the wider window never removes a file that gained bytes or was
/// replaced.
///
/// FALSIFIERS: back to one `remove_file` and `refinement_recovery_retries_a_briefly_held_empty_claim`
/// reddens; drop the recheck and the "gains bytes" row of
/// `refinement_recovery_claim_removal_gives_up_safely` reddens.
fn remove_empty_claim_retry(to: &Path) -> std::io::Result<()> {
    let mut last = std::fs::remove_file(to);
    for i in 0..3 {
        if last.is_ok() {
            return last;
        }
        std::thread::sleep(std::time::Duration::from_millis(50 * (1 << i)));
        if !is_empty_part_claim(to) {
            return last;
        }
        last = std::fs::remove_file(to);
    }
    last
}

/// Copy `src`'s bytes through the `.part` marker onto the placeholder the caller has ALREADY
/// claimed at `to` (its handle dropped — the reservation stays on disk as a 0-byte file, and the
/// rename below is what replaces it). Failures clear only a marker created by this call.
/// A pre-existing marker is never opened for writing or deleted.
pub(super) fn copy_via_part(src: &Path, to: &Path) -> std::io::Result<()> {
    let part = part_marker(to);
    let mut inp = std::fs::File::open(src)?;
    // Errors before this exclusive claim succeeds own no marker to clean up.
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(&part)?;
    // 1.0.15: the shared durable flush (`falcon_decode::file_io::sync_file`), so Copy picks, the
    // cross-drive Move and Undo of a move work on a Mac network share, which refuses the full
    // sync (errno 45) — the failure #7 fixed for the review file. Windows is unchanged.
    let copied = std::io::copy(&mut inp, &mut out).and_then(|_| falcon_decode::file_io::sync_file(&out));
    drop(out);
    let result = copied.and_then(|_| rename_retry(&part, to));
    if result.is_err() { let _ = std::fs::remove_file(&part); }
    result
}

/// A MOVE of one file: the same-volume `rename` first (atomic, and it replaces our own placeholder
/// — no window in which a partial file wears the deliverable's name, so no marker is needed), then
/// the cross-volume fallback, which copies through the marker like every other copy before removing
/// the source. `claimed` is the placeholder handle, dropped up front.
fn move_via_part(src: &Path, to: &Path, claimed: std::fs::File) -> std::io::Result<()> {
    drop(claimed);
    let Err(rename_error) = std::fs::rename(src, to) else { return Ok(()) };
    // A rename can move a placeholder without reading it. A copy would download
    // it, and neither Move nor Undo has permission for that. Recheck at fallback.
    if falcon_decode::metadata_is_cloud_placeholder(&std::fs::metadata(src)?) {
        return Err(rename_error);
    }
    // Cross-device (or a transient refusal). Make sure the placeholder is still ours — a failed
    // rename may or may not have consumed it — then copy, then drop the original.
    match claim_new(to) {
        Ok(f) => drop(f),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {} // our own placeholder survived
        Err(e) => return Err(e),
    }
    copy_via_part(src, to)?;
    std::fs::remove_file(src)
}

// ─── v0.8.130 (W2-4, spec R-C): THE EXPORT MANIFEST ────────────────────────────────────────
// Falcon's copy/export wrote image bytes and NOTHING else, so an opened ./Picks folder was
// indistinguishable from any other folder and "select the ones I edited since" could not be
// answered at all. `falcon_export.json` is the marker AND the record: per DESTINATION FILE name
// (a RAW+JPG pick is two entries; a web export is its generated `<stem>.<ext>`), the size and mtime
// the file had when Falcon put it there.
//
// DESTINATION-SCOPED, DELIBERATELY: ./Picks and ./export only. ./Rejected NEVER gets one -- the
// Empty-to-Bin op recycles every top-level FILE in that folder, so a manifest there would be
// recycled by it, would permanently arm the Empty button's `count-bin > 0` enablement, and would
// corrupt the count its confirm dialog leads with. The writer is opt-in per call and the move
// path does not opt in (falsifier: `move_run_leaves_no_manifest`).
//
// H11 MULTI-INSTANCE: the merge is read-modify-write in-process, so two Falcons exporting into
// one folder are last-write-wins. Accepted: the loser's entries are re-created by its next run,
// and the worst outcome is that a file classifies as New once.
pub(crate) const EXPORT_MANIFEST_FILE: &str = "falcon_export.json";
/// Same reasoning as [`SELECTION_MAX_BYTES`]: `read_to_string` sizes its buffer from the file
/// length, so an absurd file must be refused BEFORE the read. Over the cap = treated as absent,
/// and the bytes on disk are never renamed, preserved-aside or overwritten.
pub(crate) const EXPORT_MANIFEST_MAX_BYTES: u64 = 16 * 1024 * 1024;

/// The caller owns the exclusive final-name reservation and releases it on failure.
pub(crate) fn transfer_claimed(src: &Path, to: &Path, claimed: std::fs::File, moving: bool) -> std::io::Result<()> {
    if moving {
        move_via_part(src, to, claimed)
    } else {
        drop(claimed);
        copy_via_part(src, to)
    }
}

/// One destination file, as Falcon left it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct ManifestRec {
    pub(crate) size: u64,
    /// Whole seconds since the UNIX epoch. Seconds, not nanos: filesystem timestamp granularity
    /// differs between volumes and a sub-second wobble must never read as "the user edited this".
    ///
    /// v0.8.131 (F-P9 rule 4): `None` when the stat had no readable mtime — it used to be written
    /// as `0`, i.e. 1 January 1970, which is a DATE, and any consumer comparing timestamps would
    /// have read that sentinel as a real one. Serde-skipped when absent, so old files load and new
    /// files stay small.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mtime: Option<i64>,
}

/// What one file of one run did, from the manifest's point of view.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ManifestOutcome {
    /// Written by us just now -> record the DESTINATION's stat.
    Ok,
    /// Already there and verified complete -> carry the prior entry forward; if there is none,
    /// adopt the destination's current stat (a Skip is a verified completed copy, and the copy
    /// path always writes fresh bytes, so its mtime IS the copy time).
    Skip,
    /// Something we refused to touch (size mismatch, a live sibling's `.part`), or an existing
    /// output left intact by a failed replacement. Never certify new bytes: preserve the prior entry.
    Attention,
    /// The destination is gone or was never written -> REMOVE the entry, so a later re-copy
    /// classifies as New rather than as silently unchanged.
    Failed,
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
pub(crate) struct ExportManifest {
    #[serde(rename = "_comment", default, skip_serializing_if = "String::is_empty")]
    pub(crate) comment: String,
    #[serde(default = "manifest_version")]
    pub(crate) version: u32,
    #[serde(default)]
    pub(crate) falcon: String,
    #[serde(default)]
    pub(crate) updated: i64,
    #[serde(default)]
    pub(crate) files: BTreeMap<String, ManifestRec>,
    /// Root-relative source file per output of a shared Library Picks or export folder.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) sources: BTreeMap<String, PathBuf>,
}
pub(crate) fn manifest_version() -> u32 {
    1
}
fn manifest_comment() -> String {
    "Falcon export record. One entry per file Falcon put in this folder, with the size and \
     modification time it had at that moment - this is what \"Select new / edited\" compares \
     against. Safe to delete: the folder then simply stops being recognised."
        .to_string()
}

/// Whole seconds since the UNIX epoch, or 0 when the clock is before it.
pub(crate) fn unix_secs(t: std::time::SystemTime) -> i64 {
    t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}
/// One stat of one file as a manifest record. `None` = unreadable/absent.
pub(crate) fn stat_rec(p: &Path) -> Option<ManifestRec> {
    let m = std::fs::metadata(p).ok()?;
    // v0.8.131 (F-P9 rule 4): an unreadable mtime is ABSENT, never the epoch.
    Some(ManifestRec { size: m.len(), mtime: m.modified().map(unix_secs).ok() })
}

/// The per-verdict merge, as ONE pure function over the prior map and this run's records.
/// Table-tested; the four arms are the whole of R-C's record rules.
pub(crate) fn merge_manifest(
    prev: &mut BTreeMap<String, ManifestRec>,
    runs: &[(String, ManifestOutcome, Option<ManifestRec>)],
) {
    for (name, outcome, rec) in runs {
        match outcome {
            ManifestOutcome::Ok => match rec {
                Some(r) => {
                    prev.insert(name.clone(), *r);
                }
                // v0.8.131 (J13): fresh bytes we could not stat. KEEPING the prior entry would
                // certify the PREVIOUS file's size for the new one — the next "Select new /
                // edited" would then compare the user's freshly written file against a stranger's
                // stat. Removing it costs one "New" classification and cannot mislead.
                None => {
                    prev.remove(name);
                }
            },
            ManifestOutcome::Skip => {
                if !prev.contains_key(name) {
                    if let Some(r) = rec {
                        prev.insert(name.clone(), *r);
                    }
                }
            }
            ManifestOutcome::Attention => {}
            ManifestOutcome::Failed => {
                prev.remove(name);
            }
        }
    }
}

/// A failed write says nothing new about a destination that survived it. Preserve its prior
/// record without adopting its current stat (which could be a user's edit). Only a confirmed
/// missing destination justifies removing the record; an inaccessible path is not proof of loss.
fn failed_web_manifest_outcome(destination: &Path) -> ManifestOutcome {
    if destination.try_exists().unwrap_or(true) {
        ManifestOutcome::Attention
    } else {
        ManifestOutcome::Failed
    }
}

/// Read `<dir>/falcon_export.json`. SIDE-EFFECT FREE — genuinely, unlike `peek_selection`, whose
/// name this used to borrow (v0.8.131, J12: the review-data conversion runs inside that one): a corrupt or
/// over-cap file is treated as absent and LEFT ON DISK exactly as it is -- nothing here renames,
/// preserves-aside or overwrites, because this runs on every folder open.
pub(crate) fn read_export_manifest(dir: &Path) -> Option<ExportManifest> {
    let path = dir.join(EXPORT_MANIFEST_FILE);
    if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) > EXPORT_MANIFEST_MAX_BYTES {
        log_event(&format!(
            "export-manifest: {} exceeds the {EXPORT_MANIFEST_MAX_BYTES}-byte cap - treated as absent (file left untouched)",
            path.display()
        ));
        return None;
    }
    let txt = std::fs::read_to_string(&path).ok()?;
    match serde_json::from_str::<ExportManifest>(&txt) {
        Ok(m) => Some(m),
        Err(e) => {
            log_event(&format!(
                "export-manifest: unreadable {} ({e}) - treated as absent (file left untouched)",
                path.display()
            ));
            None
        }
    }
}

/// Merge this run's records into `<dest>/falcon_export.json` and write it ATOMICALLY.
///
/// `write_atomic` and NEVER the `.part` marker protocol: a crash-left `falcon_export.json.part`
/// would be reaped by nothing (the reaper only knows `.falcontmp`). The publication ledger
/// includes completed renames even when a run unwinds or is stopped during shutdown.
pub(crate) fn write_export_manifest(
    dest: &Path,
    runs: &[(String, ManifestOutcome, Option<ManifestRec>)],
) -> bool {
    write_web_manifest(dest, runs, &BTreeMap::new())
}

pub(crate) fn write_web_manifest(
    dest: &Path,
    runs: &[(String, ManifestOutcome, Option<ManifestRec>)],
    sources: &BTreeMap<String, PathBuf>,
) -> bool {
    merge_web_manifest(
        dest,
        runs,
        sources,
        read_export_manifest(dest).unwrap_or_default(),
    )
}

/// Reports an online-only record separately from a path we cannot safely use as a record.
pub(crate) fn web_record_is_cloud(dest: &Path, is_cloud: impl Fn(&Path) -> bool) -> Result<bool, WebFolderFailure> {
    let path = dest.join(EXPORT_MANIFEST_FILE);
    match std::fs::symlink_metadata(&path) {
        Ok(m) if m.is_file() && !m.file_type().is_symlink() => {
            Ok(falcon_decode::metadata_is_cloud_placeholder(&m) || is_cloud(&path))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        _ => Err(WebFolderFailure::UnsafeRecord),
    }
}

pub(crate) fn read_library_web_manifest(dest: &Path, download: bool) -> std::io::Result<ExportManifest> {
    use std::io::{ErrorKind, Read};
    let cloud = web_record_is_cloud(dest, falcon_decode::file_is_cloud_placeholder)
        .map_err(|_| ErrorKind::InvalidData)?;
    if cloud && !download {
        return Err(ErrorKind::InvalidData.into());
    }
    let path = dest.join(EXPORT_MANIFEST_FILE);
    let opened = if cloud {
        std::fs::File::open(&path)
    } else {
        crate::review_peek::open_local(&path)
    };
    match opened {
        Ok(file) => {
            let mut bytes = Vec::new();
            file.take(EXPORT_MANIFEST_MAX_BYTES + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > EXPORT_MANIFEST_MAX_BYTES {
                Ok(ExportManifest::default())
            } else {
                Ok(serde_json::from_slice(&bytes).unwrap_or_default())
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(ExportManifest::default()),
        Err(e) => Err(e),
    }
}

pub(crate) fn write_local_web_manifest(
    root: &Path,
    dest: &Path,
    runs: &[(String, ManifestOutcome, Option<ManifestRec>)],
    sources: &BTreeMap<String, PathBuf>,
    download: bool,
) -> bool {
    if !crate::library_files::local_dir(root, dest) {
        return false;
    }
    let Ok(prior) = read_library_web_manifest(dest, download) else {
        return false;
    };
    merge_web_manifest(dest, runs, sources, prior)
}

fn merge_web_manifest(
    dest: &Path,
    runs: &[(String, ManifestOutcome, Option<ManifestRec>)],
    new_sources: &BTreeMap<String, PathBuf>,
    prior: ExportManifest,
) -> bool {
    let mut files = prior.files;
    let mut sources = prior.sources;
    for (name, outcome, _) in runs {
        if matches!(outcome, ManifestOutcome::Ok | ManifestOutcome::Failed) {
            sources.remove(name);
        }
    }
    merge_manifest(&mut files, runs);
    sources.extend(new_sources.iter().map(|(name, source)| (name.clone(), source.clone())));
    // Prune only confirmed missing destinations. Access errors must not erase surviving outputs'
    // provenance after a failed overwrite; they do not establish that the file has left the folder.
    files.retain(|name, _| dest.join(name).try_exists().unwrap_or(true));
    sources.retain(|name, _| files.contains_key(name));
    save_export_manifest(dest, files, sources)
}

pub(crate) fn save_export_manifest(dest: &Path, files: BTreeMap<String, ManifestRec>, sources: BTreeMap<String, PathBuf>) -> bool {
    let n = files.len();
    let m = ExportManifest {
        comment: manifest_comment(),
        version: manifest_version(),
        falcon: env!("CARGO_PKG_VERSION").to_string(),
        updated: unix_secs(std::time::SystemTime::now()),
        files,
        sources,
    };
    let path = dest.join(EXPORT_MANIFEST_FILE);
    match serde_json::to_vec_pretty(&m) {
        Ok(bytes) => match write_atomic(&path, &bytes) {
            Ok(()) => {
                log_event(&format!("export-manifest: wrote {n} entry/entries → {}", path.display()));
                true
            }
            Err(e) => {
                log_event(&format!("export-manifest: WRITE FAILED {} ({e})", path.display()));
                false
            }
        },
        Err(e) => {
            log_event(&format!("export-manifest: serialize FAILED for {} ({e})", path.display()));
            false
        }
    }
}

/// What the manifest says about one shot in an output folder.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ExportVerdict {
    /// At least one of this shot's files is in no manifest entry -- Falcon never put it here, so
    /// something else did (a Photoshop export, a hand copy). This is "Select new".
    New,
    /// Every file is known and at least one differs from its record by size or mtime.
    Edited,
    Unchanged,
}

/// Pure classifier. `files` = this shot's destination-file names paired with their LIVE stat
/// (`None` = unreadable, which is never evidence of an edit).
///
/// A-8 HONESTY: this compares the STORED destination stat against the LIVE destination stat and
/// nothing else -- never against a source file. Cloud-sync clients (OneDrive, iCloud) rewrite
/// mtimes of their own accord, so "Edited" means "edited by size/date", which is what the menu row
/// and the tester doc say. No heuristic patching.
pub(crate) fn export_verdict(
    manifest: &BTreeMap<String, ManifestRec>,
    files: &[(String, Option<ManifestRec>)],
) -> ExportVerdict {
    if files.is_empty() {
        return ExportVerdict::Unchanged;
    }
    let mut edited = false;
    for (name, live) in files {
        match manifest.get(name) {
            None => return ExportVerdict::New,
            Some(rec) => {
                if let Some(l) = live {
                    if l != rec {
                        edited = true;
                    }
                }
            }
        }
    }
    if edited {
        ExportVerdict::Edited
    } else {
        ExportVerdict::Unchanged
    }
}

/// The destination-file NAMES a shot occupies in an output folder (its JPG and/or its RAW). The
/// shots list is image-only by construction, which is why Falcon's own sidecars, the review-data
/// JSON and the manifest itself can never classify as New: they are not shots.
pub(crate) fn shot_dest_names(s: &Shot) -> Vec<(String, Option<ManifestRec>)> {
    [s.jpg.as_ref(), s.raw.as_ref()]
        .into_iter()
        .flatten()
        .filter_map(|p| p.file_name().map(|f| (f.to_string_lossy().into_owned(), stat_rec(p))))
        .collect()
}

/// The counted sentence the "Select new / edited" row reports with.
pub(crate) fn select_new_edited_toast(new: usize, edited: usize) -> String {
    match (new, edited) {
        (0, 0) => i18n::tr("Nothing new or edited in this folder").to_string(),
        (n, 0) => tr_format!("Selected {new} new", new = n),
        (0, e) => tr_format!("Selected {edited} edited (by size/date)", edited = e),
        (n, e) => tr_format!("Selected {new} new + {edited} edited (by size/date)", new = n, edited = e),
    }
}

/// v0.8.131 (J13): what the folder's export record IS, in the three states the menu row must tell
/// apart. `Unreadable` is a file that exists but did not parse (or is over the byte cap) — the user
/// can act on that (it is recoverable), and calling it "no Falcon export here" was a false claim.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum ManifestState {
    Ok,
    Absent,
    Unreadable,
}

/// The context-menu row's WHOLE label, published from `on_ctx_populate` like every other counted
/// or state-derived menu field. In a folder Falcon never exported into, the row is disabled AND
/// says why -- a greyed row with no explanation is the L15 defect this codebase keeps closing.
///
/// v0.8.131 (F-P2 rule 1) — SHORTENED, because the menu could not hold it. "Select new / edited -
/// no Falcon export here" is 43 characters against a text budget of about 25 at the menu's width,
/// and `MenuItem` sets no elide: the label simply ran off the glass. The honesty the long form
/// carried is not lost — "(by size/date)" already lands in `select_new_edited_toast`, on both
/// edited arms, where it describes the classification that just ran. What a greyed row must do is
/// NAME ITS COMMAND and say why it is grey, in that order, which all three forms now do.
///
/// Rejected on purpose: a "…"-suffixed form (an ellipsis promises a dialog in this menu's grammar)
/// and any reason-only form (a row that does not name its command).
pub(crate) fn select_new_edited_label(state: ManifestState) -> String {
    match state {
        ManifestState::Ok => i18n::tr("Select new / edited").to_string(),
        ManifestState::Absent => i18n::tr("Select new / edited (no record)").to_string(),
        ManifestState::Unreadable => i18n::tr("Select new / edited (unreadable)").to_string(),
    }
}

/// Copy or move every file of the shots whose mark matches `want` into `<dir>/<subfolder>`.
/// Returns (files_ok, files_skipped, files_failed, no_content, needs_attention, (differ_from_the
/// -original, source-changed), moved_pairs) — the two v0.8.131 (F-P9) counts are NON-ERROR.
/// NEVER overwrites an existing destination (atomic create-new claim → skips + logs), so a re-run is
/// safe and a cull can't clobber earlier work. A move falls back to copy+delete when the destination
/// is on another volume (`rename` fails cross-device). Every file operation is logged to falcon.log
/// — this is a file-mutating ("vulnerable") feature, so the log is the audit trail if anything goes
/// wrong on a test machine.
///
/// v0.8.128 (A1.3): bytes now land through the `.part` marker protocol (see [`part_marker`]) and the
/// loop polls `cancel` between FILES, so a quit can stop the batch at a whole-file boundary instead
/// of being torn off mid-write by the exit timeout. An already-present destination is no longer
/// unconditionally "skip (exists)": [`dest_verdict`] separates a genuine re-run from interrupted
/// leftovers and from a size mismatch, and the last of those is the line that makes a truncated file
/// — from this build or from any build before it — visible instead of permanently masked.
///
/// WINDOWS NOTE: nothing on this trunk raises `cancel` today (there is no ⌘Q), so the polled arm is
/// inert here and the parameter exists so the two trunks share ONE body. The marker protocol and
/// `dest_verdict` are fully live on Windows — the truncation class they close is a power-cut /
/// force-kill class, not a mac one.
/// v0.8.134 (F-8): THE TWO F-P9 DIVERGENCE CLAUSES, single-sourced.
///
/// F-P9's rule is that a divergence is COUNTED AND LOGGED and is not an error — the app's own
/// headline workflow (copy to ./Picks, edit there, re-copy) lands there, and v0.8.131 stopped
/// calling it a truncation warning in red. Nothing pinned the "counted" half against the sentence
/// the user reads: the two counters came out of `export_marked` in a tuple and the clauses were
/// composed by two hand-written `format!`s in two worker closures, which no test could reach. The
/// copy site's own comment already worried about the pair drifting; here they cannot.
///
/// Neither clause says "edited": intent is unobservable, and a size that differs is all we know.
///
/// Language packs (round 2): each ` · ` clause of the op-result sentences is one counted message
/// that carries its own separator, so a pack can punctuate the list its own way. English keeps one
/// form for every count (the two forms are equal).
pub(crate) fn divergence_clauses(dv_dest: usize, dv_src: usize) -> String {
    format!(
        "{}{}",
        if dv_dest > 0 {
            tr_plural!(
                dv_dest,
                " · {n} differ from the originals — left untouched (see log)",
                " · {n} differ from the originals — left untouched (see log)"
            )
        } else {
            String::new()
        },
        if dv_src > 0 {
            tr_plural!(
                dv_src,
                " · {n} already there (the original has changed since)",
                " · {n} already there (the original has changed since)"
            )
        } else {
            String::new()
        }
    )
}

/// Language packs (round 2): the op results' other shared ` · ` clauses — one counted message
/// each, separator included, empty for a zero count (the callers' old `if n > 0` arms).
pub(crate) fn clause_already_there(n: usize) -> String {
    if n == 0 { String::new() } else { tr_plural!(n, " · {n} already there", " · {n} already there") }
}
pub(crate) fn clause_skipped(n: usize) -> String {
    if n == 0 { String::new() } else { tr_plural!(n, " · {n} skipped", " · {n} skipped") }
}
pub(crate) fn clause_need_attention(n: usize) -> String {
    if n == 0 {
        String::new()
    } else {
        tr_plural!(n, " · {n} need attention (see log)", " · {n} need attention (see log)")
    }
}
pub(crate) fn clause_failed(n: usize) -> String {
    if n == 0 { String::new() } else { tr_plural!(n, " · {n} FAILED (see log)", " · {n} FAILED (see log)") }
}

/// 2026-10-28 (the cloud-only round, owner answer 11): a file made online-only after the user's
/// answer (during a long export or Apply rotations) is skipped, not downloaded, and the result says
/// so. The owner's sentence, joined to the result line as its last clause.
pub(crate) fn clause_cloud_now(n: usize) -> String {
    if n == 0 {
        String::new()
    } else {
        tr_plural!(
            n,
            " · {n} file was skipped because it is only in the cloud now.",
            " · {n} files were skipped because they are only in the cloud now."
        )
    }
}
/// The move result's head, which the pinned last-action row also speaks: "Moved 12 file(s) →
/// ./Rejected" (English keeps "file(s)" for every count).
pub(crate) fn moved_to_rejected_text(n: usize) -> String {
    tr_plural!(n, "Moved {n} file(s) → ./Rejected", "Moved {n} file(s) → ./Rejected")
}

// ─── Fix round 1 (1 November, CS-26, owner: "Carry the side files"): THE SIDE FILES TRAVEL ─────
// Apply rotations keeps a RAW's (or a HEIC's, PNG's, TIFF's, WebP's) turn in its XMP sidecar, and
// XMP sync keeps the stars there. Copy picks and Move rejected used to take only the photo files,
// so ./Picks showed those photos unturned and Move left `IMG.xmp` behind in the shoot folder. Each
// copied or moved file now takes its own sidecar along, through the photos' own steps.

/// THE XMP SIDECAR THAT BELONGS TO ONE TRANSFERRED FILE of `s`: the RAW slot takes the basename
/// form (`IMG_1.CR3` → `IMG_1.xmp`), the finished slot the full-name form (`IMG_1.JPG` →
/// `IMG_1.JPG.xmp`) — exactly the names read, Apply, XMP sync and Delete use (`sidecar_path_for`).
/// Decided by the SLOT, never by the extension (L42). Another program's `IMG_1.CR3.xmp`, or an
/// `IMG_1.xmp` beside a JPEG-only photo, is never Falcon's and never travels.
pub(crate) fn side_file_of(s: &Shot, src: &Path) -> PathBuf {
    falcon_decode::sidecar_path_for(src, s.raw.as_deref() == Some(src))
}

/// What happened to one transferred file's sidecar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SideCarry {
    /// The file has none (most photos).
    NoneThere,
    Carried,
    /// A byte-identical copy was already at the destination (two same-stem RAWs share one) — log only.
    AlreadyThere,
    /// It could not be carried, or a different one already sits at the destination (left untouched).
    /// Counted into the result line's sidecar clause.
    NotCarried,
}

/// True when both files can be read (each within the 4 MB sidecar read cap, `XMP_READ_CAP`) and
/// hold the same bytes. Over the cap or unreadable counts as different.
pub(crate) fn side_files_identical(a: &Path, b: &Path) -> bool {
    const CAP: u64 = 4 * 1024 * 1024;
    let read = |p: &Path| -> Option<Vec<u8>> {
        let mut v = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(std::fs::File::open(p).ok()?, CAP + 1), &mut v).ok()?;
        (v.len() as u64 <= CAP).then_some(v)
    };
    matches!((read(a), read(b)), (Some(x), Some(y)) if x == y)
}

/// Carry the sidecar `src_sc` into `dest`, through the photos' own steps: the interrupted-copy
/// recovery (`part_blocks_claim`), an exclusive claim (`claim_new`, never overwriting), then `.part`
/// and rename (or the move's rename). Called only right after its own file was copied or moved in
/// this run — never for a re-copy that skips a photo already there (fix round 1 plan) — and with no
/// cancel poll in between: the sidecar belongs to its file's step. A carried MOVE returns its pair
/// for the Undo record.
fn carry_side_file(src_sc: &Path, dest: &Path, move_files: bool) -> (SideCarry, Option<(PathBuf, PathBuf)>) {
    let verb = if move_files { "move" } else { "copy" };
    match std::fs::symlink_metadata(src_sc) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (SideCarry::NoneThere, None),
        Err(e) => {
            log_event(&format!("export: side file NOT carried {} ({e})", src_sc.display()));
            return (SideCarry::NotCarried, None);
        }
        Ok(m) if !m.file_type().is_file() => {
            log_event(&format!("export: side file NOT carried {} — not a regular file", src_sc.display()));
            return (SideCarry::NotCarried, None);
        }
        Ok(_) => {}
    }
    let Some(name) = src_sc.file_name() else { return (SideCarry::NoneThere, None) };
    let to_sc = dest.join(name);
    if part_blocks_claim(src_sc, &to_sc) {
        log_event(&format!(
            "export: side file NOT carried {} — temporary destination needs attention; output not replaced",
            to_sc.display()
        ));
        return (SideCarry::NotCarried, None);
    }
    match claim_new(&to_sc) {
        Ok(claimed) => {
            let res = if move_files {
                move_via_part(src_sc, &to_sc, claimed)
            } else {
                drop(claimed); // the reservation stays on disk; the marker's rename replaces it
                copy_via_part(src_sc, &to_sc)
            };
            match res {
                Ok(()) => {
                    log_event(&format!("export: {verb} side file {} → {}", src_sc.display(), to_sc.display()));
                    let pair = move_files.then(|| (src_sc.to_path_buf(), to_sc));
                    (SideCarry::Carried, pair)
                }
                Err(e) => {
                    // Only our own reservation is ours to remove (as for the photos).
                    let _ = std::fs::remove_file(&to_sc);
                    log_event(&format!("export: side file NOT carried {} → {} ({e})", src_sc.display(), to_sc.display()));
                    (SideCarry::NotCarried, None)
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if !move_files && side_files_identical(src_sc, &to_sc) {
                log_event(&format!("export: side file already there (identical) {}", to_sc.display()));
                (SideCarry::AlreadyThere, None)
            } else {
                log_event(&format!(
                    "export: side file NOT carried {} — a different file is already at {}; left untouched, nothing was overwritten",
                    src_sc.display(),
                    to_sc.display()
                ));
                (SideCarry::NotCarried, None)
            }
        }
        Err(e) => {
            log_event(&format!("export: side file NOT carried — cannot claim {} ({e})", to_sc.display()));
            (SideCarry::NotCarried, None)
        }
    }
}

/// Undo move tells a sidecar pair from a photo pair by its name: a sidecar's identity IS its name in
/// Falcon (`sidecar_path_for` is pure name arithmetic), and no photo file is `.xmp` (neither the RAW
/// list nor the finished-image formats contain it; `no_photo_extension_is_a_side_file` pins that).
pub(crate) fn is_side_file(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xmp"))
}

/// Which result line a sidecar clause joins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SideVerb {
    Copied,
    Moved,
    Restored,
}

/// The owner's clause (1 November, "XMP sidecar"): sidecars that did not travel, one counted message
/// per result line, separator included; empty for zero. Not an error colour on its own: the photos
/// themselves arrived, like "need attention".
pub(crate) fn clause_side_files(n: usize, verb: SideVerb) -> String {
    if n == 0 {
        return String::new();
    }
    match verb {
        SideVerb::Copied => tr_plural!(n, " · {n} XMP sidecar not copied (see log)", " · {n} XMP sidecars not copied (see log)"),
        SideVerb::Moved => tr_plural!(n, " · {n} XMP sidecar not moved (see log)", " · {n} XMP sidecars not moved (see log)"),
        SideVerb::Restored => {
            tr_plural!(n, " · {n} XMP sidecar not restored (see log)", " · {n} XMP sidecars not restored (see log)")
        }
    }
}

/// v1.0.0-rc (queue item 27, sheet 2.2b, OWNER RULING) — **the copy sentence's clause for a delivered
/// file this PC cannot open.**
///
/// 2.2b: *"(a) keep copying it, named honestly in the manifest, as recommended — and add a notification
/// that tells the user when it happens (that one or more of the copied files are a format this PC
/// cannot open)."* The copy did what was asked, so this is not an error and carries no error styling —
/// it is one more ` · ` clause on a sentence that already has five.
///
/// **THE "a Mac or phone can" TAIL IS HEIC-ONLY** because it is true of HEIC and of nothing else in the
/// set: an AVIF is not a phone format, and sending a photographer to a device that also cannot open the
/// file would be worse than saying nothing. Two or more formats have no shared noun, so the clause
/// states the count and stops; a count with NO nameable format (the sniffed-unsupported case, where
/// `finished_file_format` has no honest word — `UNSUP` is a log token, not a format) takes the same
/// generic shape, which is why it has a singular arm the ruled table never shows.
///
/// **THE MACHINE IN THE PLATFORM'S WORD** (7 December 2026): "this PC" on Windows, "this Mac" on a Mac,
/// one whole message per platform, as `platform::mode_performance_line` names the machine. The HEIC
/// form is Windows' alone: it counts a HEIC only on a Windows computer without the HEVC/HEIF Image
/// Extension, because a Mac decodes every HEIC through Image I/O (`falcon_decode`'s
/// `heic_scan_kind_here` is `Heic` on macOS), so a Mac never counts one and that form keeps its words.
/// The shipping wrapper hands in the platform; [`unopenable_clause_for`] takes it, so both platforms'
/// words run in the tests on either computer.
pub(crate) fn unopenable_clause(n: usize, fmts: &std::collections::BTreeSet<String>) -> String {
    unopenable_clause_for(cfg!(target_os = "macos"), n, fmts)
}

/// [`unopenable_clause`] with the platform as an argument: `mac` names the machine "this Mac".
pub(crate) fn unopenable_clause_for(mac: bool, n: usize, fmts: &std::collections::BTreeSet<String>) -> String {
    if n == 0 {
        return String::new();
    }
    // Language packs (round 2): whole counted clauses (separator included), the format a value.
    if fmts.len() == 1 {
        let f = fmts.iter().next().expect("len() == 1");
        return if f == "HEIC" {
            tr_plural!(
                n,
                " · {n} {format} file this PC can't open — a Mac or phone can",
                " · {n} {format} files this PC can't open — a Mac or phone can",
                format = f
            )
        } else if mac {
            tr_plural!(n, " · {n} {format} file this Mac can't open", " · {n} {format} files this Mac can't open", format = f)
        } else {
            tr_plural!(n, " · {n} {format} file this PC can't open", " · {n} {format} files this PC can't open", format = f)
        };
    }
    if mac {
        tr_plural!(n, " · {n} file in a format this Mac can't open", " · {n} files in formats this Mac can't open")
    } else {
        tr_plural!(n, " · {n} file in a format this PC can't open", " · {n} files in formats this PC can't open")
    }
}

/// v1.0.0-rc (queue item 27, sheet 2.2b): [`export_marked`]'s return, as the `type` definition clippy
/// asks for — `(ok, skipped, failed, no_content, attention, (diverged_dest, diverged_src),
/// (unopenable, unopenable_formats), ops)`.
///
/// A TUPLE, not a struct, and the alias is what makes that affordable: this round adds the seventh
/// element (2.2b's "one or more of the copied files are a format this PC cannot open"), and a struct
/// would have rewritten all twelve call sites — six of which already spell `..` — to buy nothing the
/// round needs. What the tuple DID buy was a `clippy::type_complexity` warning; it was already firing
/// on the seven-element form before this change, and the alias retires it rather than carrying it,
/// which is why the tree's span count falls by one this round.
///
/// The unopenable pair sits WITH the other counted pair rather than after `ops`, because `ops` is the
/// one element that is not a tally.
///
/// Fix round 1 (1 November, CS-26): `(side_carried, side_not)` joins before `ops` — XMP sidecars
/// carried and not carried. The other counts stay counts of photo files; a carried MOVE sidecar's
/// pair follows its photo's pair in `ops`.
pub(crate) type ExportTally = (
    usize,
    usize,
    usize,
    usize,
    usize,
    (usize, usize),
    (usize, std::collections::BTreeSet<String>),
    (usize, usize),
    Vec<(PathBuf, PathBuf)>,
);

pub(crate) fn export_marked(
    dir: &Path,
    shots: &[Shot],
    marks: &[u8],
    want: u8,
    subfolder: &str,
    move_files: bool,
    content: CopyContent,
    cancel: &AtomicBool,
    // v0.8.130 (W2-4, spec R-C): write `falcon_export.json` into the destination at the batch
    // tail? TRUE for the ./Picks copy; FALSE for the move to ./Rejected, whose Empty-to-Bin op
    // would recycle the manifest, permanently arm its own enablement and corrupt its count. An
    // explicit parameter rather than an inferred one, so the exclusion is a decision at the call
    // site and a falsifier can assert it.
    manifest: bool,
) -> ExportTally {
    export_marked_counted(dir, shots, marks, want, subfolder, move_files, content, cancel, manifest, None)
}

/// [`export_marked`], counting each marked photo done on `progress` when one is given (the photo view's Copy picks: its
/// progress card, `ExportProgress::begin_copy`). One count per photo, whatever became of its files.
#[allow(clippy::too_many_arguments)]
pub(crate) fn export_marked_counted(
    dir: &Path,
    shots: &[Shot],
    marks: &[u8],
    want: u8,
    subfolder: &str,
    move_files: bool,
    content: CopyContent,
    cancel: &AtomicBool,
    manifest: bool,
    progress: Option<&ExportProgress>,
) -> ExportTally {
    let verb = if move_files { "move" } else { "copy" };
    let dest = dir.join(subfolder);
    if let Err(e) = std::fs::create_dir_all(&dest) {
        log_event(&format!("export: cannot create {} ({e})", dest.display()));
        return (0, 0, 1, 0, 0, (0, 0), (0, std::collections::BTreeSet::new()), (0, 0), Vec::new());
    }
    if !is_safe_dir(&dest) {
        log_event(&format!("export: refusing — {} is not a real directory (symlink/junction?)", dest.display()));
        return (0, 0, 1, 0, 0, (0, 0), (0, std::collections::BTreeSet::new()), (0, 0), Vec::new());
    }
    log_event(&format!("export: {verb} marked photos → {}", dest.display()));
    // v0.8.131 (F-P9): the DESTINATION's own record, read ONCE, before the loop. It is
    // side-effect-free and `None` on a folder Falcon never exported into — which is precisely
    // v0.8.130's world, so a first-ever copy behaves exactly as it did.
    let dest_manifest = read_export_manifest(&dest);
    // `no_content` = flagged picks that had NO file matching the chosen content (e.g. RAW-only
    // export of a JPG-only capture) — surfaced in the banner so the drop isn't silent (H9).
    let (mut ok, mut skipped, mut failed, mut no_content) = (0usize, 0usize, 0usize, 0usize);
    let mut attention = 0usize;
    // v0.8.131 (F-P9): the two NON-ERROR divergences. `diverged_dest` = the deliverable is not what
    // Falcon wrote (the edit-in-./Picks workflow); `diverged_src` = it is exactly what Falcon
    // wrote, so the ORIGINAL is what changed.
    let (mut diverged_dest, mut diverged_src) = (0usize, 0usize);
    // v1.0.0-rc (queue item 27, sheet 2.2b, OWNER RULING): how many DELIVERED files this PC cannot
    // decode, and what they can honestly be called. THE FACT IS `s.jpg` WITH `!s.has_jpg` — never the
    // kind and never the extension (L42) — because those are exactly the two states `mint_finished`
    // produces for an undecodable finished slot: the PASSENGER (a RAW carrying an undecodable same-stem
    // sibling) and the SOLE-SOURCE unsupported file. Counted on the `Ok` arm only: a re-run that SKIPS
    // an already-present file was told the first time, and a copy that FAILED delivered nothing to be
    // unable to open.
    let (mut unopenable, mut unopenable_fmts) = (0usize, std::collections::BTreeSet::<String>::new());
    // Fix round 1 (1 November, CS-26): XMP sidecars carried with their files, and not carried.
    let (mut side_carried, mut side_not) = (0usize, 0usize);
    // Successful (src → dest) pairs — the MOVE caller keeps these so a mis-reject can be UNDONE (#11).
    let mut ops: Vec<(PathBuf, PathBuf)> = Vec::new();
    // v0.8.128 (A1.3): what the batch did NOT get to, for the one honest cancellation line. A user
    // who quits mid-copy and relaunches to a half-filled ./Picks currently has nothing anywhere
    // that says why.
    let mut cancelled = false;
    let mut first_unfinished: Option<PathBuf> = None;
    let mut unfinished = 0usize;
    // v0.8.130 (W2-4): this run's per-DESTINATION-FILE records. Gathered on both paths (it is a
    // push per file) but consumed only when `manifest` is set -- one shape, one tail, one gate.
    let mut mrecs: Vec<(String, ManifestOutcome, Option<ManifestRec>)> = Vec::new();
    for (i, s) in shots.iter().enumerate() {
        if marks.get(i).copied().unwrap_or(0) & want == 0 {
            continue;
        }
        // The progress card's count: this photo is done at the end of its turn, however it ends.
        let _done = progress.map(ExportItemDone::new);
        // Select which file(s) of this capture to hand off, per the output-triad choice — the same
        // choice the confirm's download count makes (fix round 2, `CS-27`).
        let files: Vec<&PathBuf> = copy_files_of(s, content);
        if files.is_empty() {
            no_content += 1;
            continue;
        }
        for src in files {
            let Some(fname) = src.file_name() else { continue };
            let to = dest.join(fname);
            let fname_s = fname.to_string_lossy().into_owned(); // v0.8.130 (W2-4): the manifest key
            // Don't copy a file onto itself.
            if to == *src {
                continue;
            }
            // v0.8.128 (A1.3): the safe boundary is BETWEEN files. Polled here rather than per shot
            // so a RAW+JPG pair's second file is not started after the quit either. Fix round 1
            // (1 November): every exit raises it now, on both platforms; a file's own XMP sidecar
            // is carried inside that file's step below, never across this poll.
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                unfinished += 1;
                if first_unfinished.is_none() {
                    first_unfinished = Some(to.clone());
                }
                continue;
            }
            // The progress card's file line (Copy picks): the file in hand, named as Export names the file it works on.
            if let Some(p) = progress {
                p.set_status(&fname_s, "");
            }
            // Atomically claim the destination — never overwrites, no exists()-then-write race.
            if part_blocks_claim(src, &to) {
                attention += 1;
                mrecs.push((fname_s, ManifestOutcome::Attention, None));
                log_event(&format!("export: NEEDS ATTENTION {} — temporary destination needs attention; output not replaced", to.display()));
                continue;
            }
            let claimed = match claim_new(&to) {
                Ok(f) => Some(f),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                Err(e) => {
                    log_event(&format!("export: FAILED claim {} ({e})", to.display()));
                    failed += 1;
                    // v0.8.131 (J13): `Failed` REMOVES the manifest entry — it means "the
                    // destination is gone, so a later re-copy must classify as New". A claim can
                    // also fail with the file sitting right there (a permission fault, a lock), and
                    // dropping the record then would forget a deliverable that still exists. Only
                    // a destination we can SEE is absent earns the removal; otherwise leave the
                    // record exactly as it was.
                    let outcome = if to.exists() { ManifestOutcome::Attention } else { ManifestOutcome::Failed };
                    mrecs.push((fname_s, outcome, None));
                    continue;
                }
            };
            if claimed.is_none() {
                let part = part_marker(&to);
                let dest_len = std::fs::metadata(&to).ok().map(|m| m.len());
                let src_len = std::fs::metadata(src).ok().map(|m| m.len());
                // v0.8.131 (F-P9): the destination manifest, read ONCE before the loop, tells the
                // verdict what Falcon itself left at this name.
                let rec = dest_manifest.as_ref().and_then(|m| m.files.get(fname_s.as_str()).copied());
                match dest_verdict(part_exists(&part), dest_len, src_len, rec) {
                    DestVerdict::Skip => {
                        log_event(&format!("export: skip (exists) {}", to.display()));
                        skipped += 1;
                        // R-C: a Skip is a VERIFIED completed copy (dest_verdict just matched its
                        // size against the source), so if the manifest has forgotten it we may
                        // adopt the destination's current stat -- the copy path always writes
                        // fresh bytes and never same-volume-renames, so that mtime IS the copy
                        // time. The merge prefers any prior entry.
                        mrecs.push((fname_s, ManifestOutcome::Skip, stat_rec(&to)));
                        continue;
                    }
                    DestVerdict::Attention => {
                        // THE LINE THAT UNMASKS THE TRUNCATION. Never "skip (exists)".
                        log_event(&format!(
                            "export: NEEDS ATTENTION {} — an existing file is {} bytes but the source {} is {} bytes{}; \
                             left untouched, nothing was overwritten",
                            to.display(),
                            dest_len.map_or("?".to_string(), |n| n.to_string()),
                            src.display(),
                            src_len.map_or("?".to_string(), |n| n.to_string()),
                            if part.exists() { " and a .part marker is beside it (a copy may be in flight)" } else { "" }
                        ));
                        attention += 1;
                        mrecs.push((fname_s, ManifestOutcome::Attention, None)); // never certify a known-bad file
                        continue;
                    }
                    // v0.8.131 (F-P9): COUNTED, LOGGED, and not an error. The headline workflow —
                    // copy to ./Picks, edit there, re-copy — lands here, and v0.8.130 called it a
                    // truncation warning in error styling. THE ANTI-MASKING RULE: both arms still
                    // write the loud per-file line, and neither pushes a manifest record (an `Ok`
                    // push would re-certify the changed file as Unchanged and silently un-select
                    // the user's own edits from "Select new / edited").
                    DestVerdict::Diverged { dest_changed } => {
                        log_event(&format!(
                            "export: {} {} — the existing file is {} bytes; Falcon wrote {} bytes{}; the source {} is {} bytes; left untouched, nothing was overwritten",
                            if dest_changed { "DIFFERS FROM THE ORIGINAL" } else { "SOURCE CHANGED" },
                            to.display(),
                            dest_len.map_or("?".to_string(), |n| n.to_string()),
                            rec.map_or("?".to_string(), |r| r.size.to_string()),
                            rec.and_then(|r| r.mtime).map_or(String::new(), |t| format!(" on {t} (unix)")),
                            src.display(),
                            src_len.map_or("?".to_string(), |n| n.to_string()),
                        ));
                        if dest_changed {
                            diverged_dest += 1;
                        } else {
                            diverged_src += 1;
                        }
                        mrecs.push((fname_s, ManifestOutcome::Attention, None)); // leave the record EXACTLY as it was
                        continue;
                    }

                }
            }
            let Some(claimed) = claimed else { continue };
            let res = transfer_claimed(src, &to, claimed, move_files);
            match res {
                Ok(_) => {
                    ok += 1;
                    ops.push((src.clone(), to.clone()));
                    // v1.0.0-rc (item 27, sheet 2.2b): this file travelled, and the user cannot open it
                    // here. `finished_file_format` is the L26-walked noun — HEIC when the bytes said
                    // so, the extension for an AVIF/TGA, and NONE when the bytes named something this
                    // build has no decoder for (there is no honest word for that, and `UNSUP` is a log
                    // column token). A file with no noun is still COUNTED; only the clause's wording
                    // changes, which is why `unopenable_clause` has a generic arm.
                    if !s.has_jpg && s.jpg.as_ref() == Some(src) {
                        unopenable += 1;
                        let fmt = s.finished_file_format();
                        if let Some(f) = &fmt {
                            unopenable_fmts.insert(f.clone());
                        }
                        log_event(&format!(
                            "export: copied {fname_s} as-is — {}, which this PC cannot decode",
                            fmt.as_deref().unwrap_or("an unsupported format")
                        ));
                    }
                    // R-C: stat the DESTINATION, here, after the rename-to-final -- the success
                    // point. Statting the source instead would record a number the classifier
                    // later compares against the wrong file (H9).
                    mrecs.push((fname_s, ManifestOutcome::Ok, stat_rec(&to)));
                    log_event(&format!("export: {verb} {} → {}", src.display(), to.display()));
                    // Fix round 1 (1 November, CS-26): this file's own XMP sidecar goes with it, here,
                    // with no cancel poll in between. Never counted into `ok`, never in the manifest;
                    // a moved one's pair follows its photo's pair, for Undo.
                    let (carry, pair) = carry_side_file(&side_file_of(s, src), &dest, move_files);
                    match carry {
                        SideCarry::Carried => side_carried += 1,
                        SideCarry::NotCarried => side_not += 1,
                        SideCarry::NoneThere | SideCarry::AlreadyThere => {}
                    }
                    if let Some(pair) = pair {
                        ops.push(pair);
                    }
                }
                Err(e) => {
                    // Only our final reservation is ours to remove. copy_via_part
                    // cleans up a marker only after it exclusively created that marker.
                    let _ = std::fs::remove_file(&to);
                    if e.kind() == std::io::ErrorKind::AlreadyExists {
                        attention += 1;
                        mrecs.push((fname_s, ManifestOutcome::Attention, None));
                    } else {
                        failed += 1;
                        mrecs.push((fname_s, ManifestOutcome::Failed, None));
                    }
                    log_event(&format!("export: could not {verb} {} → {} ({e})", src.display(), to.display()));
                }
            }
        }
    }
    log_event(&format!(
        "export: done — {ok} {verb}d, {skipped} skipped, {failed} failed, {no_content} no-content, {attention} need attention, \
         {side_carried} side file(s) carried, {side_not} not carried"
    ));
    if cancelled {
        // The next-launch-no-explanation hole: ONE line naming what stopped and where it stopped.
        log_event(&format!(
            "export: CANCELLED at a file boundary — {ok} {verb}d before the quit, {unfinished} file(s) not started, first unfinished destination {}",
            first_unfinished.as_ref().map_or_else(|| "<none>".to_string(), |p| p.display().to_string())
        ));
    }
    // v0.8.130 (W2-4): the batch tail runs unconditionally, cancelled or not -- the merge then
    // covers exactly what landed, which is the honest partial. An empty run writes nothing at all
    // (no empty manifest is minted in a folder this call did not touch).
    if manifest && !mrecs.is_empty() {
        write_export_manifest(&dest, &mrecs);
    }
    // The copy has ended: no file in hand, so the card's file line is empty.
    if let Some(p) = progress {
        p.set_status("", "");
    }
    (ok, skipped, failed, no_content, attention, (diverged_dest, diverged_src), (unopenable, unopenable_fmts), (side_carried, side_not), ops)
}


type MoveStamp = (u64, std::time::SystemTime);

// A placeholder has the same listing stamp as a local file. Never open either.
fn move_stamp(path: &Path) -> std::io::Result<Option<MoveStamp>> {
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.is_file() {
        return Ok(None);
    }
    Ok(Some((meta.len(), meta.modified()?)))
}

enum MoveMember {
    Photo(String),
    // A sidecar can outlast its photo in Rejected. Keep the identity established at
    // the successful return, never a fresh guess from a name on the next attempt.
    Side { photo: PathBuf, returned: Option<MoveStamp> },
}

/// Captured by the move worker while it still has the original shot names. Keyed by the
/// original path, with the same length and modification-time check as Library Undo.
#[derive(Default)]
pub(crate) struct MoveTracking(HashMap<PathBuf, (Option<MoveStamp>, MoveMember)>);

impl MoveTracking {
    pub(crate) fn capture(shots: &[Shot], pairs: &[(PathBuf, PathBuf)]) -> Self {
        let mut files = HashMap::with_capacity(pairs.len());
        for (i, (from, to)) in pairs.iter().enumerate() {
            let member = if is_side_file(from) {
                // export_marked records a sidecar immediately after its own file. The
                // RAW and finished file can share a stem, even when one fails to return.
                let Some((photo, _)) = i.checked_sub(1).and_then(|at| pairs.get(at)) else { continue };
                if ![true, false].iter().any(|&raw| falcon_decode::sidecar_path_for(photo, raw) == *from) {
                    continue;
                }
                MoveMember::Side { photo: photo.clone(), returned: None }
            } else {
                MoveMember::Photo(String::new())
            };
            files.insert(from.clone(), (move_stamp(to).ok().flatten(), member));
        }
        for shot in shots {
            for path in [&shot.raw, &shot.jpg].into_iter().flatten() {
                if let Some((_, MoveMember::Photo(name))) = files.get_mut(path) {
                    name.clone_from(&shot.name);
                }
            }
        }
        Self(files)
    }

    pub(crate) fn pending_names(&self) -> HashSet<&str> {
        self.0.values().filter_map(|(_, member)| match member {
            MoveMember::Photo(name) => Some(name.as_str()),
            MoveMember::Side { .. } => None,
        }).collect()
    }

    pub(crate) fn pending(&self, path: &Path) -> bool {
        self.0.contains_key(path)
    }
}

#[cfg(test)]
pub(crate) fn undo_moves(moves: &[(PathBuf, PathBuf)]) -> (usize, usize, usize, usize) {
    restore_moves(moves, &mut MoveTracking::capture(&[], moves), &mut HashMap::new())
}

/// Move a recorded set of (original → moved-to) pairs BACK to their originals — the in-app Undo for
/// "Move rejected" (#11). Reverses each move: `to` (in ./Rejected) → `from` (the folder). Never
/// overwrites a reclaimed original (atomic create-new claim), falls back to copy+delete for local files,
/// and logs every step. Only temporary failures and collisions stay on the retry. A sidecar can return only
/// alongside its own restored photo, including when the sidecar itself needs a retry.
///
/// v0.8.128 (WAVE B ADDENDUM B4-b): the cross-volume fallback goes through [`move_via_part`] like
/// every other move in this file. It used to be a bare `copy(to, from)` streaming bytes straight
/// into the reclaimed original's own name — the exact truncation class A1.3 closed for export: a
/// quit, a crash or a power cut mid-copy left a SHORT file wearing the original photograph's name,
/// back in the user's folder, indistinguishable from the real thing. Through the marker the bytes
/// land in `<from>.part` and only a completed, fsynced file is renamed onto our own placeholder.
///
/// Fix round 1 (1 November, CS-26): the record also holds the XMP sidecars the move carried. Photo
/// files are restored first, then the sidecars, so a sidecar never comes back before its photo. The
/// three counts stay counts of photo files; the fourth is the sidecars not restored.
pub(crate) fn restore_moves(
    moves: &[(PathBuf, PathBuf)], tracking: &mut MoveTracking, lost: &mut HashMap<PathBuf, String>,
) -> (usize, usize, usize, usize) {
    let (mut ok, mut skipped, mut failed, mut side_not) = (0usize, 0usize, 0usize, 0usize);
    let (sides, photos): (Vec<_>, Vec<_>) = moves.iter().partition(|(from, _)| is_side_file(from));
    log_event(&format!("undo-move: restoring {} file(s) and {} side file(s)", photos.len(), sides.len()));
    let mut returned = HashMap::new();
    for (from, to) in photos.into_iter().rev() {
        let expected = tracking.0.get(from).and_then(|(stamp, _)| *stamp);
        match undo_one_move(from, to, expected) {
            UndoStep::Restored => {
                ok += 1;
                tracking.0.remove(from);
                if !sides.is_empty() {
                    // A local copy can change mtime. A temporarily unreadable
                    // rename can still be verified against the original stamp.
                    returned.insert(from, move_stamp(from).ok().flatten().or(expected));
                }
            }
            reason @ (UndoStep::Gone | UndoStep::Changed) => {
                if matches!(reason, UndoStep::Gone) { skipped += 1 } else { failed += 1 }
                if let Some((_, MoveMember::Photo(name))) = tracking.0.remove(from) {
                    lost.insert(from.clone(), name);
                }
            }
            UndoStep::Exists => skipped += 1,
            UndoStep::Failed => failed += 1,
        }
    }
    for (from, to) in sides.into_iter().rev() {
        let Some((expected, MoveMember::Side { photo, returned: stamp })) = tracking.0.get_mut(from) else {
            side_not += 1;
            continue;
        };
        if let Some(current) = returned.get(&*photo) {
            *stamp = *current;
        }
        let step = if lost.contains_key(photo) {
            UndoStep::Gone
        } else if stamp.is_none() {
            // The photo is waiting for its name or a lock. Don't keep a
            // missing or replaced sidecar even if its photo can still return.
            verify_move(to, *expected).err().unwrap_or(UndoStep::Exists)
        } else if let Err(reason) = verify_move(photo, *stamp) {
            reason
        } else {
            undo_one_move(from, to, *expected)
        };
        match step {
            UndoStep::Restored => { tracking.0.remove(from); }
            UndoStep::Gone | UndoStep::Changed => {
                tracking.0.remove(from);
                side_not += 1;
            }
            UndoStep::Exists | UndoStep::Failed => side_not += 1,
        }
    }
    log_event(&format!(
        "undo-move: done — {ok} restored, {skipped} skipped, {failed} failed, {side_not} side file(s) not restored"
    ));
    (ok, skipped, failed, side_not)
}

/// One pair's outcome in [`restore_moves`].
enum UndoStep {
    Restored,
    /// The ./Rejected copy is gone.
    Gone,
    /// Not the recorded file, or no original stamp to prove its identity.
    Changed,
    /// The original name is taken again (never clobbered).
    Exists,
    Failed,
}

/// Only a definitive absence or identity failure retires the file. A temporary
/// inability to read metadata must leave the original stamp available to retry.
fn verify_move(path: &Path, expected: Option<MoveStamp>) -> Result<(), UndoStep> {
    match move_stamp(path) {
        Ok(Some(actual)) if Some(actual) == expected => Ok(()),
        Ok(_) => {
            log_event(&format!("undo-move: cannot verify moved file {}", path.display()));
            Err(UndoStep::Changed)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            log_event(&format!("undo-move: file gone (skipped) {}", path.display()));
            Err(UndoStep::Gone)
        }
        Err(e) => {
            log_event(&format!("undo-move: cannot check {} ({e})", path.display()));
            Err(UndoStep::Failed)
        }
    }
}

/// Move one recorded file back (`to` → `from`).
fn undo_one_move(from: &Path, to: &Path, expected: Option<MoveStamp>) -> UndoStep {
    if let Err(reason) = verify_move(to, expected) {
        return reason;
    }
    // Claim the ORIGINAL path atomically — never clobber a file that reappeared there since.
    // The handle is handed to `move_via_part`, which owns it from here (it drops it up front:
    // the reservation stays on disk as the 0-byte file the rename replaces).
    if part_blocks_claim(to, from) {
        log_event(&format!("undo-move: temporary destination needs attention; output not replaced {}", from.display()));
        return UndoStep::Failed;
    }
    let claimed = match claim_new(from) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            log_event(&format!("undo-move: original exists (skipped) {}", from.display()));
            return UndoStep::Exists;
        }
        Err(e) => {
            log_event(&format!("undo-move: cannot claim {} ({e})", from.display()));
            return UndoStep::Failed;
        }
    };
    match move_via_part(to, from, claimed) {
        Ok(_) => {
            log_event(&format!("undo-move: {} → {}", to.display(), from.display()));
            UndoStep::Restored
        }
        Err(e) => {
            let _ = std::fs::remove_file(from); // drop the empty placeholder we claimed
            log_event(&format!("undo-move: FAILED {} → {} ({e})", to.display(), from.display()));
            UndoStep::Failed
        }
    }
}

/// W3d: how many top-level FILES does `<dir>/Rejected` hold? Drives the Empty button's enabled
/// state (error-prevention H5: red only when it will do something). One read_dir pass, on a thread
/// of its own (`delete_recover::RejectedCounter`), asked for on panel-open / op-finish /
/// folder-change — never per-tick. On the interface thread only in the tick the Empty confirm opens
/// (`RejectedCounter::read_now`): the confirm's number is never older than its opening.
///
/// v0.8.119 (design-sweep Y45): returns the COUNT, not a bool. It used to stop at the first file,
/// which is why the Empty-to-Bin confirm was the app's only destructive dialog with no magnitude —
/// there was no number to show. Counting costs nothing extra here (the same single pass, the same
/// call sites) and the enabled state is `> 0`, i.e. behaviourally identical to the old predicate.
#[track_caller] // the tripwire names the line that asked (`ui_thread::forbid`)
pub(crate) fn rejected_file_count(dir: &Path) -> usize {
    let _on_ui = crate::ui_thread::forbid("listing the Rejected folder");
    std::fs::read_dir(dir.join("Rejected"))
        .map(|rd| rd.flatten().filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false)).count())
        .unwrap_or(0)
}

/// The regular files at the top level of `<dir>/Rejected` (it leaves any sub-directories alone), or the
/// result to report when there's nothing to do. Shared by both of Empty's calls.
fn rejected_files_to_empty(dir: &Path) -> Result<(PathBuf, Vec<PathBuf>), (usize, usize, String)> {
    let rejected = dir.join("Rejected");
    if !is_safe_dir(&rejected) {
        return Err((0, 0, i18n::tr("Nothing to empty — no ./Rejected folder.").to_string()));
    }
    let mut paths: Vec<PathBuf> = Vec::new();
    match std::fs::read_dir(&rejected) {
        Ok(rd) => {
            for entry in rd.flatten() {
                let p = entry.path();
                if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    paths.push(p);
                }
            }
        }
        Err(e) => {
            log_event(&format!("empty-rejected: cannot read {} ({e})", rejected.display()));
            return Err((0, 1, tr_format!("Couldn't read ./Rejected ({error})", error = e)));
        }
    }
    if paths.is_empty() {
        return Err((0, 0, i18n::tr("./Rejected is already empty.").to_string()));
    }
    Ok((rejected, paths))
}

/// Send every FILE directly inside `<dir>/Rejected` to the OS Recycle Bin (#24) — the "archive now,
/// discard later" tail of the cull. Recoverable (Recycle Bin, not a hard delete). Only touches regular
/// files at the top level (leaves any sub-directories alone); logs every step. Returns (recycled, failed).
/// On a drive with no bin, Falcon's dialog has said so and [`empty_rejected_for_good`] runs instead (R23).
pub(crate) fn empty_rejected_to_bin(dir: &Path) -> (usize, usize, String) {
    let (rejected, paths) = match rejected_files_to_empty(dir) {
        Ok(found) => found,
        Err(done) => return done,
    };
    log_event(&format!("empty-rejected: sending {} file(s) from {} to the Recycle Bin", paths.len(), rejected.display()));
    let err = match trash::delete_all(&paths) {
        Ok(()) => None,
        Err(e) => Some(e.to_string()),
    };
    // v0.8.131 (F-P11 rule 8): the identical (0, N) lie, on the app's LARGEST batch — and this one
    // runs off-thread, so the re-stat is free. A folder of 300 rejects with one locked file used to
    // report that nothing at all had been emptied.
    let (gone, fail) = reconcile_recycled(&paths, still_present);
    let ok = gone.len();
    match &err {
        None if fail == 0 => log_event(&format!("empty-rejected: recycled {ok} file(s)")),
        None => log_event(&format!(
            "empty-rejected: the OS reported success but {fail} of {} file(s) are still there",
            paths.len()
        )),
        Some(e) => log_event(&format!(
            "empty-rejected: Recycle Bin op FAILED ({e}) — re-stat says {ok} of {} file(s) did reach the bin",
            paths.len()
        )),
    }
    let msg = if fail == 0 && err.is_none() {
        crate::platform::empty_rejected_toast_text(ok)
    } else if ok == 0 {
        // Language packs (round 2): the `trash` crate's error text is a value, never a message.
        match err {
            Some(e) => tr_format!("Couldn't empty ./Rejected — {error}", error = e),
            None => i18n::tr("Couldn't empty ./Rejected — the files are still there").to_string(),
        }
    } else {
        crate::platform::partial_recycle_toast_text(ok, paths.len(), fail)
    };
    (ok, fail, msg)
}

/// R23 (Delete round): Empty ./Rejected on a drive with no Recycle Bin. Falcon's dialog has said it's for
/// good, and this makes that true whatever Windows would have done with the crate's call. A file that
/// refuses stays, the rest go, and the re-stat says which. Same shape as [`empty_rejected_to_bin`].
pub(crate) fn empty_rejected_for_good(dir: &Path) -> (usize, usize, String) {
    let (rejected, paths) = match rejected_files_to_empty(dir) {
        Ok(found) => found,
        Err(done) => return done,
    };
    log_event(&format!("empty-rejected: deleting {} file(s) from {} for good", paths.len(), rejected.display()));
    for p in &paths {
        if let Err(e) = std::fs::remove_file(p) {
            log_event(&format!("empty-rejected: couldn't delete {} ({e})", file_name_lossy(p)));
        }
    }
    let (gone, fail) = reconcile_recycled(&paths, still_present);
    let ok = gone.len();
    log_event(&format!("empty-rejected: {ok} file(s) deleted for good, {fail} still there"));
    let msg = if fail == 0 {
        crate::platform::empty_for_good_toast_text(ok)
    } else if ok == 0 {
        i18n::tr("Couldn't empty ./Rejected — the files are still there").to_string()
    } else {
        crate::platform::partial_for_good_toast_text(ok, paths.len(), fail)
    };
    (ok, fail, msg)
}

/// Clears `ExportProgress::running` on drop — so a panic mid-export (a corrupt image in a codec) can't
/// leave `running` stuck true and later mis-show the progress card during an unrelated op.
pub(crate) struct RunGuard(pub(crate) Arc<ExportProgress>);
impl Drop for RunGuard {
    fn drop(&mut self) {
        // Normal completion already closed the ledger. Unwinding still preserves files that
        // landed before a codec panic, rather than dropping their records at the next run.
        if std::thread::panicking() { self.0.stop_and_flush_completed(); }
        self.0.running.store(false, Ordering::Relaxed);
    }
}

/// v0.8.132 (J16): ONE predicate for "does this run touch shot `i`". The progress DENOMINATOR and
/// the loop GATE below were the same expression written out twice -- the shape that made the
/// v0.8.130 retarget able to desync the bar from the walk it measures, which is why `want` had to
/// be threaded to BOTH of them by hand. Written once, it cannot be retargeted by halves.
///
/// `export_marked` (the COPY path) spells the same gate out once and only once -- it has no
/// precount to disagree with -- so it is deliberately left alone rather than churned.
#[inline]
pub(crate) fn web_export_targets(marks: &[u8], want: u8, i: usize) -> bool {
    marks.get(i).copied().unwrap_or(0) & want != 0
}

/// ── v0.8.187 (W1, owner design D24): WHAT THE USER CHOSE ABOUT COLLIDING FILES ──────────────────
///
/// The ./export export's skip rule is "a file of this name exists, so leave it alone". That is a
/// deliberate no-overwrite contract AND, since the deliverable's name has never carried anything
/// about how it was rendered, the reason a re-export after a preset change silently kept the OLD
/// files and reported "N already there". The owner's answer is not a fingerprint: it is to make the
/// choice VISIBLE (this enum) and the NAME distinguishable (the sheet's suffix toggle).
///
/// `NotAsked` is the no-collision path and the only one that can reach a run without a modal — its
/// completion sentence keeps the shipped wording, because nothing was asked and nothing was chosen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WebCollide {
    /// No colliding deliverable was found before the run, so no question was put. (A collision that
    /// appears DURING the run — another instance, a sync client — still takes the skip arm, and is
    /// reported in the shipped "already there" words: the user did not choose it.)
    NotAsked,
    /// "Skip existing" — the shipped behaviour, now stated as a decision.
    Skip,
    /// "Overwrite" — render, then atomically replace (`.part` + rename; see the run's own note).
    Overwrite,
}

/// v0.8.187 (W1 ii) — THE PRE-RUN COLLISION SCAN.
///
/// `(collisions, deliverables)` for the modal's "N of M already exist". It runs BEFORE any decode,
/// which is the whole point: a modal that appeared after the first render would be asking about a
/// run that had already started writing.
///
/// It shares the run's own two predicates rather than restating them — `web_export_targets` for
/// membership and [`web_deliverable_name`] for the name — so the number the user is shown and the
/// number the run acts on are the same walk asked twice.
///
/// `deliverables` counts only shots the run would actually WRITE: a RAW-only pick and an
/// undecodable source are skipped before the destination is ever touched, so counting them in "M"
/// would inflate the denominator with files that can never collide. A ZERO-BYTE destination is not
/// counted as a collision either — it is a dead run's placeholder, which the run reports as
/// NEEDS ATTENTION rather than as a deliverable that is already there.
///
/// v1.0.0-rc EXPORT FORMAT (F2) — **THE FORMAT IS PART OF THE QUESTION.** A `.png` deliverable
/// collides only with a `.png` of the same name: a stem may legitimately hold both renderings, and
/// a scan that ignored the extension would raise the overwrite modal about files this run is not
/// going to touch. It arrives here through [`web_deliverable_name`] rather than as a rule of its
/// own, which is what keeps the modal's number and the run's behaviour the same walk asked twice.
///
/// v1.0.0-rc EXPORT FORMAT (F5): the membership predicate reads `!s.has_jpg`, the run's own skip.
/// A PASSENGER (a RAW carrying an undecodable same-stem sibling) has `jpg: Some(..)` with
/// `has_jpg == false`, so the old `s.jpg.is_none()` counted it as a deliverable the run then
/// skipped — an M the user was shown that the run would never write.
///
/// v1.0.0-rc queue 36 (§1.C): …AND `include_raw_only` MOVES THAT PREDICATE WITH THE RUN'S ARM. The
/// sheet's RAW-only toggle turns a whole bucket of shots from skips into deliverables, so a scan
/// that did not read it would answer the modal's question about a different run: OFF it would be
/// the F5 inflation again in reverse (the modal silent about `<stem>.jpg` files the ON run is
/// about to replace), ON it would count deliverables that will never be written. It is the same
/// [`raw_only_pick`] the run's arm asks, which is what keeps "the same walk asked twice" true.
pub(crate) fn web_collision_scan(
    dir: &Path,
    shots: &[Shot],
    marks: &[u8],
    want: u8,
    suffix: Option<&str>,
    fmt: falcon_decode::WebFormat,
    raw_policy: impl Into<RawExportPolicy>,
) -> (usize, usize) {
    let raw_policy = raw_policy.into();
    // ── v0.8.187 (X3): DIRECTORY-LISTING FAST PATH — THIS RUNS ON THE UI THREAD ───────────────
    //
    // The first draft asked `metadata()` per deliverable, which is N round-trips to the filesystem
    // between the user's click and the first pixel on screen. On a LOCAL ./export that is microseconds
    // and nobody would notice; on a network share or a cold cloud-backed folder — which is exactly
    // where a photographer exports a 300-pick batch — it is a per-file latency the window sits dead
    // through, with no progress card up yet because the run has not started. A directory
    // enumeration supplies exact-name matches together, and `DirEntry::metadata()` is
    // FREE on Windows (the size rides in the enumeration's own `WIN32_FIND_DATA`; on Unix it is one
    // `lstat` per entry, still inside a single directory walk).
    //
    // THE ZERO-BYTE RULE IS PRESERVED, which is why the set holds sizes rather than bare names: a
    // 0-byte destination is a dead run's placeholder, not a deliverable, and the run reports it as
    // NEEDS ATTENTION rather than as something already there.
    //
    // Exact names and ordinary absent ASCII names need no per-deliverable stat. Case variants
    // and Unicode ambiguity do: the actual destination filesystem decides whether those names
    // alias. This preserves the cheap common path without assuming all Mac volumes behave alike.
    // A ./export that does not exist yet enumerates to nothing — no collisions, which is right.
    let outdir = dir.join(EXPORT_SUBFOLDER);
    let mut present = WebCollisionNames::default();
    if let Ok(rd) = std::fs::read_dir(&outdir) {
        for e in rd.flatten() {
            // Only NON-EMPTY entries are collisions. An unreadable entry is skipped rather than
            // guessed at: the run asks the destination itself and will answer for it.
            if matches!(e.metadata(), Ok(m) if m.is_file() && m.len() > 0) {
                present.insert(e.file_name().to_string_lossy().into_owned());
            }
        }
    }
    let (mut hit, mut deliverables) = (0usize, 0usize);
    for (i, s) in shots.iter().enumerate() {
        // queue 36: the run's own two skips, in the run's own ORDER — `is_unsupported` first (the
        // narrower question, per the export-format tail's A-R1), then the SAME `web_exports_a_picture`
        // the run's arm asks. The reorder is behaviour-neutral and it is deliberate: an `Unsupported`
        // shot can only be minted with no RAW beside it, so `raw_only_pick` is false for one either
        // way, and asking in the same order as the run is what stops the two drifting.
        if !web_export_targets(marks, want, i)
            || s.is_unsupported()
            || !web_exports_a_picture(s, raw_policy)
        {
            continue;
        }
        deliverables += 1;
        let name = web_deliverable_name(&s.name, suffix, fmt);
        if present.contains(&name, || {
            matches!(std::fs::metadata(outdir.join(&name)), Ok(m) if m.is_file() && m.len() > 0)
        }) {
            hit += 1;
        }
    }
    (hit, deliverables)
}

/// 2026-10-28 (the cloud-only round, owner answer 9) — **THE PHOTOS THIS EXPORT WILL DOWNLOAD**, counted
/// fresh after Export is pressed and after the "already exist" answer, so the number is exactly the
/// files the run will read: it walks the run's own skips in the run's own order — not a target, an
/// undecodable source, a RAW-only photo the policy skips, a RAW the policy DEVELOPS (RAW export
/// refuses a cloud-only RAW itself and never downloads it), a deliverable already there that the
/// answer keeps — and asks `is_cloud` (metadata only) about the one file the run reads: the
/// finished file of a pair, the RAW for a camera preview. One file per photo, so photos and files
/// are the same count here. The deliverable is looked up only for a cloud file, so a local folder
/// pays one metadata call per target and nothing more. Returns the photos' indices: the user's
/// "Download and export" agrees to exactly these (`WebRun::cloud_ok`).
///
/// FALSIFIER (L28): ask about the scan's tag or the pair's RAW instead of the read file and the pair
/// row of `web_cloud_scan_counts_exactly_what_the_run_reads` reddens; drop the `collide` term and its
/// existing-deliverable row reddens; count the developed RAW and its policy row reddens.
pub(crate) fn web_cloud_scan(
    dir: &Path,
    shots: &[Shot],
    marks: &[u8],
    want: u8,
    suffix: Option<&str>,
    fmt: falcon_decode::WebFormat,
    raw_policy: impl Into<RawExportPolicy>,
    collide: WebCollide,
    is_cloud: impl Fn(&Path) -> bool,
) -> Vec<usize> {
    web_cloud_candidates(dir, shots, marks, want, suffix, fmt, raw_policy.into(), collide, false, is_cloud)
        .filter_map(|(index, read)| read.map(|_| index))
        .collect()
}

/// The Library also reports online-only developed RAWs, which cannot be agreed to download.
pub(crate) fn web_cloud_candidates<'a>(
    dir: &'a Path,
    shots: &'a [Shot],
    marks: &'a [u8],
    want: u8,
    suffix: Option<&'a str>,
    fmt: falcon_decode::WebFormat,
    raw_policy: RawExportPolicy,
    collide: WebCollide,
    report_developed: bool,
    is_cloud: impl Fn(&Path) -> bool + 'a,
) -> impl Iterator<Item = (usize, Option<&'a Path>)> + 'a {
    let outdir = dir.join(EXPORT_SUBFOLDER);
    shots.iter().enumerate().filter_map(move |(i, s)| {
        if !web_export_targets(marks, want, i) || s.is_unsupported() {
            return None;
        }
        let source = web_pixel_source(s, raw_policy)?;
        if !report_developed && source == WebPixelSource::DevelopedRaw {
            return None;
        }
        let read = web_read_file(s, source)?;
        if !is_cloud(read) {
            return None;
        }
        if collide != WebCollide::Overwrite && std::fs::metadata(outdir.join(web_deliverable_name(&s.name, suffix, fmt))).is_ok() {
            return None; // the run keeps what is there and never reads the source
        }
        Some((i, (source != WebPixelSource::DevelopedRaw).then_some(read)))
    })
}

/// The photo file a web export reads for `source`: the finished file, or the RAW (its embedded
/// preview for a camera preview, the RAW itself for a developed RAW). Shared by the count and the
/// run, so the two cannot disagree. The count leaves a developed RAW out ([`web_cloud_scan`]: RAW
/// export never downloads); R2 (Codex's review, 29 October): the run's last look asks about it like
/// any other, so one freed up during the run is reported as only in the cloud now, not as a failed
/// export.
pub(crate) fn web_read_file(s: &Shot, source: WebPixelSource) -> Option<&Path> {
    match source {
        WebPixelSource::Finished => s.jpg.as_deref(),
        WebPixelSource::CameraPreview | WebPixelSource::DevelopedRaw => s.raw.as_deref(),
    }
}

pub(crate) fn web_orientation_sidecar(s: &Shot, source: WebPixelSource) -> Option<PathBuf> {
    let read = web_read_file(s, source)?;
    Some(falcon_decode::sidecar_path_for(read, source != WebPixelSource::Finished))
}

/// 2026-10-28 (the cloud-only round, owner answer 9) — the export sheet's watermark preview samples
/// the first photo to export whose file is on this device (asked fresh, stopping at the first), else
/// the photo on screen (which viewing may download). Opening the sheet must not download the first
/// target before the export has asked anything.
///
/// FALSIFIER (L28): return `targets[0]` (the old pick) and the cloud-first row reddens.
#[must_use]
pub(crate) fn wm_sample_index(targets: &[usize], current: usize, is_cloud_at: impl Fn(usize) -> bool) -> usize {
    targets.iter().copied().find(|&i| !is_cloud_at(i)).unwrap_or(current)
}

/// A listing supplies exact matches cheaply, but the OS name is not a filesystem case policy:
/// macOS volumes may be case-sensitive or insensitive, as may individual Windows directories.
/// Use folding only to find candidates and resolve them through the actual destination lookup.
/// Unicode spelling/case equivalence varies too, so non-ASCII misses use that lookup rather than
/// pretending Rust's lowercase operation implements the volume's normalization rules.
#[derive(Default)]
pub(crate) struct WebCollisionNames {
    exact: std::collections::HashSet<String>,
    folded: std::collections::HashSet<String>,
    has_non_ascii: bool,
}

impl WebCollisionNames {
    pub(crate) fn insert(&mut self, name: String) {
        self.has_non_ascii |= !name.is_ascii();
        self.folded.insert(name.to_lowercase());
        self.exact.insert(name);
    }

    pub(crate) fn contains(&self, name: &str, lookup: impl FnOnce() -> bool) -> bool {
        if self.exact.contains(name) {
            return true;
        }
        if self.folded.contains(&name.to_lowercase())
            || (!self.exact.is_empty() && (self.has_non_ascii || !name.is_ascii()))
        {
            return lookup();
        }
        false
    }
}

/// v0.8.187 (W1 ii): the collision modal's HEADLINE WORDS, beside its big warn-coloured count.
///
/// The confirm family's grammar is "a standalone number, then a static label" (no int→string concat
/// in Slint), so this is the label half and the number stands beside it (both told to the confirm
/// dialog together, `confirm_dialog::State::tell_collide`). The verb agrees with
/// the COUNT, not the total — "1 of 30 already exists", "12 of 30 already exist" — which is the one
/// thing a hand-written Slint ternary over two ints could not have got right.
pub(crate) fn web_collide_title(n: usize, total: usize) -> String {
    // Language packs (round 2): two counts in one phrase. The total is the counted message's own
    // number; the collision count (shown beside it, not in it) chooses between two whole messages
    // (`n == 1`, as batch 3's two-count sentences do).
    if n == 1 {
        tr_plural!(
            total,
            "of {n} file this export would write already exists in ./export",
            "of {n} files this export would write already exists in ./export"
        )
    } else {
        tr_plural!(
            total,
            "of {n} file this export would write already exist in ./export",
            "of {n} files this export would write already exist in ./export"
        )
    }
}

/// v1.0.0-rc queue 36 (§1.D): the PER-FILE log line's camera-preview suffix.
///
/// Pure, and a composer rather than an inline literal for [`web_done_collision_clause`]'s own
/// reason: it is a user-facing string on the round's owner-veto list, and a string on that list
/// needs one place to read it and one row to pin it. The log is where a photographer answers
/// "which of these files is the soft one" — the completion sentence carries only the count — so
/// the suffix rides the line that names the path.
///
/// FALSIFIER (L28): change the wording here and `the_raw_only_row_composes_its_own_strings`
/// reddens with the new text; delete the call in [`export_web_run`] and the run's own log line
/// stops naming the deliverables the user opted into, which no row can see — which is why the
/// call site is one expression away from this doc rather than a duplicate literal.
pub(crate) fn web_preview_log_suffix(from_camera_preview: bool) -> &'static str {
    if from_camera_preview {
        " [camera preview]"
    } else {
        ""
    }
}

/// v1.0.0-rc PNG EXPORT (queue item 35, Q10): WHAT THE DELIVERABLE'S PIXELS ARE, for the per-file
/// export log line -- the layout the encoder actually wrote (`RGB8`, `RGBA8`, `RGB16`, `RGBA16`),
/// and for a 16-bit file its exact size in bytes beside the rounded KB the line already carried.
///
/// The exact byte count rides on the 16-bit files only because that is where it stops being a
/// pedantry: a Full-size 16-bit deliverable is a quarter of a gigabyte, and "256000 KB" is not a
/// number anyone reads. `sixteen_bit` is DERIVED from the layout rather than passed beside it, so
/// the two can never disagree (the D-V3 class). No toast, no bell: the sheet says nothing about
/// depth (sheet 2.2c, 0.4 (a)) and this is the field report.
pub(crate) fn web_pixels_log_suffix(layout: &str, bytes: u64) -> String {
    if layout.ends_with("16") {
        format!(" [{layout}, {bytes} bytes]")
    } else {
        format!(" [{layout}]")
    }
}

/// v0.8.187 (W1 iii): the completion sentence's collision clause — the half that REPORTS THE
/// CHOICE. Pure so the three states are pinned by a test rather than read off a lucky run.
///
/// The wording splits on whether the user was actually asked. "N already there" is a statement
/// about the folder; "N skipped (your choice)" is a statement about a decision the user made thirty
/// seconds ago, and reading the first after choosing the second is what makes a completion toast
/// feel like it did not hear you.
pub(crate) fn web_done_collision_clause(choice: WebCollide, skipped: usize, overwritten: usize) -> String {
    match choice {
        // v0.8.187 (X11): the head count is `ok + overwritten`, so a bare "N overwritten" reads as
        // a SECOND, disjoint tally beside it -- "Exported 30 · 12 overwritten" invites the
        // arithmetic 30 + 12. "including" says what is true: the replacements are part of the
        // number in front of it.
        // Language packs (round 2): each clause one counted message, separator included.
        WebCollide::Overwrite if overwritten > 0 => tr_plural!(
            overwritten,
            " · including {n} replaced (your choice)",
            " · including {n} replaced (your choice)"
        ),
        WebCollide::Skip if skipped > 0 => {
            tr_plural!(skipped, " · {n} skipped (your choice)", " · {n} skipped (your choice)")
        }
        _ => clause_already_there(skipped),
    }
}

/// Resize + (optionally) watermark every flagged shot into `<dir>/export` as a web-sized deliverable
/// — the "prepare picks for social media" path. A `watermark.png` in the folder, if present, is
/// stamped bottom-right. CPU-heavy (full decode + Lanczos per image), so callers run it off the
/// UI thread. Never overwrites; logs every step. Reports live progress + honours cancel (#18).
/// Returns a one-line summary for the UI.
///
/// v0.8.100 (A1): every file this writes is CONVERTED to sRGB and SAYS SO IN ITS OWN CONTAINER —
/// see [`falcon_decode::export_color_action`] for the policy and why the sibling
/// `Selected`/`Rejected` targets (which COPY originals, via `export_marked`) must not do this. The
/// JPEG stop embeds the sRGB ICC profile in an APP2 segment; the PNG stop writes the `sRGB` chunk
/// (v1.0.0-rc F1), which is the same statement in the spelling each format has for it.
///
/// v1.0.0-rc EXPORT FORMAT (F6): THIS DOC BLOCK, AND THE `#[allow]` BELOW IT, WERE ORPHANED. They
/// sat above `web_export_targets` three items down — a 3-argument predicate that neither needs the
/// allow nor is described by a word of this text — so `export_web_run` had no doc, carried the
/// `too_many_arguments` warning the allow was written for, and the two sentences this round makes
/// false ("a web-sized JPEG", "an embedded sRGB ICC profile") were attached to the wrong function
/// while being wrong. Re-attached and corrected in one move.
///
/// v1.0.0-rc EXPORT FORMAT (F2/F5): THE FORMAT.
///
/// `fmt` decides the DELIVERABLE'S CONTAINER and nothing else about the walk: it is threaded to
/// [`web_deliverable_name`] (so the name, the existence check and the manifest key agree) and to
/// [`falcon_decode::export_web_image`] (so the bytes match the name), and it is the noun the log
/// lines print. Everything else — the `.part` + rename discipline, the collision arms, the
/// counters, the completion sentence — is format-blind by construction.
///
/// The `#[allow]` is not new debt: the signature already carried thirteen parameters before this
/// round, and the lint has been firing on it since. It is stated here rather than left to the
/// warning list because this round is the one that adds a parameter, and the round's own gate
/// requires the changed lines to be clippy-clean.
///
/// RAW-only policy is immutable for the run. Develop reads real sensor pixels and never falls
/// back to a camera preview; both non-Skip choices share the existing output/overwrite pipeline.
///
/// 2026-10-28 (the cloud-only round): the tests' door — it agrees to download nothing. The app's export
/// goes through [`export_web_run_downloading`] with the photos the user agreed to.
#[cfg(test)]
pub(crate) fn export_web_run(
    dir: &Path,
    shots: &[Shot],
    marks: &[u8],
    // v0.8.131 (F-P7): the CATEGORY this run was launched from, so its completion sentence names
    // the set it walked rather than "picks" on every one of them.
    filt: i32,
    // v0.8.130 (W2-1): the mark bit this run exports. It was MARK_FLAG hardcoded in TWO places --
    // the progress precount and the loop gate -- so retargeting the button meant threading a
    // parameter to BOTH or the progress denominator would count a different set than the loop
    // walks. Callers that export an explicit set synthesize an index-parallel vec of 1s and pass
    // `want = 1` (the `export_marked` precedent).
    want: u8,
    long: u32,
    quality: u8,
    wm: Option<falcon_decode::Watermark>,
    // v0.8.0: bake the DISPLAY rotation into the exported pixels so the deliverable matches the
    // screen. `auto_orient` = the live setting at spawn; `deltas` = a snapshot of the manual-turns
    // map (by shot name; empty in stage 1a). The base is read HERE, worker-side (lazy rule).
    auto_orient: bool,
    deltas: &HashMap<String, u8>,
    // -- v0.8.187 (W1 i, owner design D24): THE FILENAME SUFFIX ----------------------------------
    // `Some(preset)` => the deliverable is `<stem>_<preset>.<ext>`. It is the whole answer to the M1
    // finding: two renders of one photograph under two presets used to want the SAME filename, so
    // the second was skipped as "already there" with no way to tell the files apart. Composed only
    // through `web_deliverable_name`, which sanitizes -- the second belt for a preset name saved by
    // a build before the input validation existed.
    suffix: Option<&str>,
    // -- v1.0.0-rc EXPORT FORMAT (F2): THE DELIVERABLE'S CONTAINER --------------------------------
    // `Jpeg` is the shipped behaviour and the default everywhere it is read from (an old
    // settings.json, an old preset, an out-of-range Seg index), so this parameter can only ever
    // CHANGE what happens when the user has actually chosen the other stop.
    fmt: falcon_decode::WebFormat,
    // -- RAW-only source policy, captured per run ---------------------------------------------
    // Read off the sheet at the instant the run is parked or launched, with `fmt` and the rest of
    // the recipe -- never live, so a flip made while a 300-file batch is running cannot change what
    // the batch is doing halfway through.
    raw_policy: impl Into<RawExportPolicy>,
    // -- v0.8.187 (W1 ii): WHAT THE USER CHOSE about deliverables that already exist -------------
    // Decided BEFORE this call, from a modal raised on `web_collision_scan`'s numbers. `NotAsked`
    // and `Skip` are byte-identical in behaviour (the shipped no-overwrite contract); they differ
    // only in the completion sentence, because one of them is a decision.
    collide: WebCollide,
    progress: &ExportProgress,
) -> (String, bool) {
    export_web_run_downloading(
        dir, shots, marks, filt, want, long, quality, wm, auto_orient, deltas, suffix, fmt, raw_policy,
        collide, HashSet::new(), progress,
    )
}

/// [`export_web_run`] with the photos the user agreed to download (`agreed`, from
/// [`web_cloud_scan`] and the "Download and export" answer). Any other file found only in the cloud
/// just before its read is skipped and reported (owner answer 11); `export_web_run` agrees to none.
pub(crate) fn export_web_run_downloading(
    dir: &Path,
    shots: &[Shot],
    marks: &[u8],
    filt: i32,
    want: u8,
    long: u32,
    quality: u8,
    wm: Option<falcon_decode::Watermark>,
    auto_orient: bool,
    deltas: &HashMap<String, u8>,
    suffix: Option<&str>,
    fmt: falcon_decode::WebFormat,
    raw_policy: impl Into<RawExportPolicy>,
    collide: WebCollide,
    agreed: HashSet<usize>,
    progress: &ExportProgress,
) -> (String, bool) {
    export_web_run_with_decoder(WebRun {
        dir, shots, marks, filt, want, long, quality, wm: wm.as_ref(), auto_orient, deltas, suffix, fmt,
        raw_policy: raw_policy.into(), collide, cloud_ok: agreed, is_cloud: falcon_decode::file_is_cloud_placeholder,
    }, progress, decode_web_pixels)
}

/// Immutable per-run recipe; the caller captures every choice before its collision question.
pub(crate) struct WebRun<'a> {
    pub(crate) dir: &'a Path,
    pub(crate) shots: &'a [Shot],
    pub(crate) marks: &'a [u8],
    pub(crate) filt: i32,
    pub(crate) want: u8,
    pub(crate) long: u32,
    pub(crate) quality: u8,
    pub(crate) wm: Option<&'a falcon_decode::Watermark>,
    pub(crate) auto_orient: bool,
    pub(crate) deltas: &'a HashMap<String, u8>,
    pub(crate) suffix: Option<&'a str>,
    pub(crate) fmt: falcon_decode::WebFormat,
    pub(crate) raw_policy: RawExportPolicy,
    pub(crate) collide: WebCollide,
    /// 2026-10-28 (the cloud-only round): the photos the user agreed to download, and the
    /// metadata-only probe asked just before each read (`falcon_decode::file_is_cloud_placeholder`).
    pub(crate) cloud_ok: HashSet<usize>,
    pub(crate) is_cloud: fn(&Path) -> bool,
}

pub(crate) fn export_web_run_with_decoder(
    run: WebRun<'_>,
    progress: &ExportProgress,
    decode: impl Fn(&Shot, falcon_decode::Keep, WebPixelSource, &ExportProgress) -> WebDecodedPixels,
) -> (String, bool) {
    match export_web_folder_with_decoder(run, progress, decode, None) {
        Ok(result) => (result.summary, result.failed),
        Err(WebFolderFailure::Create(e)) => (
            tr_format!("Export failed: can't create ./export ({error})", error = e), true
        ),
        Err(_) => (i18n::tr("Export failed: ./export is not a real folder").into(), true),
    }
}

#[derive(Clone, Debug)]
pub(crate) enum WebFolderFailure {
    Create(String),
    Unsafe,
    UnsafeRecord,
}

fn create_library_web_destination(
    root: &Path,
    dir: &Path,
    outdir: &Path,
    is_cloud: fn(&Path) -> bool,
) -> Result<bool, WebFolderFailure> {
    if !crate::library_files::local_dir(root, dir) {
        return Err(WebFolderFailure::Unsafe);
    }
    let created = match std::fs::create_dir(outdir) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && is_safe_dir(outdir) => false,
        Err(e) => {
            log_event(&format!("web-export: cannot create {} ({e})", outdir.display()));
            return Err(WebFolderFailure::Create(e.to_string()));
        }
    };
    if !is_safe_dir(outdir) || !crate::library_files::local_dir(root, outdir) {
        return Err(WebFolderFailure::Unsafe);
    }
    if web_record_is_cloud(outdir, is_cloud)? {
        return Err(WebFolderFailure::UnsafeRecord);
    }
    Ok(created)
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum WebItemFailure {
    Unsupported,
    EmptyDestination,
    DestinationChanged,
    Claim(String),
    Write(String),
    DecodeOrEncode(String),
}

pub(crate) enum WebItemOutcome {
    Exported { replaced: bool },
    Existing,
    CloudOnly,
    RawOnly,
    Failed(WebItemFailure),
}

/// Only paths seen online-only in the count can be opened under the Download answer.
#[derive(Default)]
pub(crate) struct WebDownloads {
    pub(crate) sources: HashMap<usize, PathBuf>,
    pub(crate) sidecars: HashSet<PathBuf>,
    pub(crate) record: bool,
}

/// A shared-folder target has its final name and the ownership evidence from the collision scan.
pub(crate) struct WebRootTarget {
    pub(crate) name: String,
    pub(crate) source: PathBuf,
    pub(crate) existing: Option<(u64, std::time::SystemTime)>,
}

impl WebRootTarget {
    pub(crate) fn stamp(meta: &std::fs::Metadata) -> Option<(u64, std::time::SystemTime)> {
        if !meta.is_file() {
            return None;
        }
        Some((meta.len(), meta.modified().ok()?))
    }

    fn matches(&self, meta: &std::fs::Metadata) -> bool {
        self.existing.is_some() && Self::stamp(meta) == self.existing
    }
}

pub(crate) struct WebRootItem<'a> {
    pub(crate) shot: &'a Shot,
    pub(crate) target: Option<&'a WebRootTarget>,
    pub(crate) turn: u8,
}

/// A Library batch shares the encoder and publisher with the photo view. Progress already covers
/// the entire selection. A shared export folder supplies the pre-scanned name and turn per photo.
pub(crate) struct WebExportBatch<'a> {
    pub(crate) root: &'a Path,
    pub(crate) quit: &'a AtomicBool,
    pub(crate) downloads: &'a WebDownloads,
    pub(crate) shared: Option<&'a [WebRootItem<'a>]>,
    pub(crate) created_folder: &'a mut bool,
    pub(crate) on_item: &'a mut dyn FnMut(usize, WebItemOutcome),
}

pub(crate) struct WebFolderRunResult {
    summary: String,
    failed: bool,
    pub(crate) manifest_saved: bool,
}

pub(crate) fn export_web_folder_with_decoder(
    run: WebRun<'_>,
    progress: &ExportProgress,
    decode: impl Fn(&Shot, falcon_decode::Keep, WebPixelSource, &ExportProgress) -> WebDecodedPixels,
    batch: Option<WebExportBatch<'_>>,
) -> Result<WebFolderRunResult, WebFolderFailure> {
    let WebRun { dir, shots, marks, filt, want, long, quality, wm, auto_orient, deltas,
        suffix, fmt, raw_policy, collide, cloud_ok, is_cloud } = run;
    let outdir = dir.join(EXPORT_SUBFOLDER);
    let root = batch.as_ref().map(|batch| batch.root);
    let quit = batch.as_ref().map(|batch| batch.quit);
    let downloads = batch.as_ref().map(|batch| batch.downloads);
    let shared = batch.as_ref().and_then(|batch| batch.shared);
    let (mut on_item, mut created_folder) = match batch {
        Some(batch) => (Some(batch.on_item), Some(batch.created_folder)),
        None => (None, None),
    };
    let shared_root = root.filter(|_| shared.is_some());
    let may_download = |index, path: &Path| match downloads {
        Some(agreed) => agreed.sources.get(&index).is_some_and(|source| source == path),
        None => cloud_ok.contains(&index),
    };
    let stopping = || {
        progress.cancel.load(Ordering::Relaxed) || quit.is_some_and(|quit| quit.load(Ordering::SeqCst))
    };
    let mut outdir_ready = false;
    let mut record_blocked = false;
    let mut root_sources = BTreeMap::new();
    let record_download = downloads.is_some_and(|d| d.record);
    if let Some(root) = root {
        if !crate::library_files::local_dir(root, dir) {
            return Err(WebFolderFailure::Unsafe);
        }
        match std::fs::symlink_metadata(&outdir) {
            Ok(_) if is_safe_dir(&outdir) && crate::library_files::local_dir(root, &outdir) => {
                outdir_ready = true;
                let cloud = web_record_is_cloud(&outdir, is_cloud)?;
                record_blocked = cloud && !record_download;
                if !record_blocked && (cloud || shared.is_some()) {
                    // Before publishing, check that the record can be merged and still owns any
                    // target that the Library counted as an existing export of this photo.
                    root_sources = read_library_web_manifest(&outdir, record_download)
                        .map_err(|_| WebFolderFailure::UnsafeRecord)?.sources;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err(WebFolderFailure::Unsafe),
        }
    } else {
        if let Err(e) = std::fs::create_dir_all(&outdir) {
            log_event(&format!("web-export: cannot create {} ({e})", outdir.display()));
            return Err(WebFolderFailure::Create(e.to_string()));
        }
        if !is_safe_dir(&outdir) {
            log_event(&format!("web-export: refusing — {} is not a real directory (symlink/junction?)", outdir.display()));
            return Err(WebFolderFailure::Unsafe);
        }
        outdir_ready = true;
    }
    log_event(&format!(
        // v1.0.0-rc EXPORT FORMAT (F2/F6): the FORMAT leads, because it decides what the next term
        // means -- `q82` is a JPEG setting and says nothing about a PNG, whose encode takes no
        // quality at all. The colour clause names the tag each container actually carries (an
        // embedded ICC profile in the JPEG's APP2, the `sRGB` chunk in the PNG) rather than
        // claiming one for both.
        //
        // v1.0.0-rc tail (§R-B B-R1): the PNG arm said "lossless" here. That word is a claim about
        // the FILE, which this pipeline did not honour then and does since queue item 35 -- the PNG
        // stop asks the decoders for `Keep::ALL`, so a transparent or 16-bit source reaches the
        // encoder whole -- except a HEIC, whose OS decoder flattens first on Windows and drops
        // depth on macOS (`falcon_decode::heic_keep_note` says which, and the run logs it once).
        // The slot still gets the fact that belongs in it, which is that there is no
        // quality tier to print; what the run WROTE is named per file, on the per-file line, where
        // it can be true per file (`web_pixels_log_suffix`).
        "web-export: {} {long} px {} sRGB ({}) → {}{}{}{} [RAW-only: {raw_policy:?}]",
        fmt.noun(),
        match fmt {
            falcon_decode::WebFormat::Jpeg => format!("q{quality}"),
            falcon_decode::WebFormat::Png => "no quality tier".to_string(),
        },
        match fmt {
            falcon_decode::WebFormat::Jpeg => "ICC embedded",
            falcon_decode::WebFormat::Png => "sRGB chunk",
        },
        outdir.display(),
        if wm.is_some() { " (+watermark)" } else { "" },
        // v0.8.187 (W1): the two facts that decide what lands on disk, in the line a field report
        // reads first. The suffix is printed SANITIZED -- the name the files actually get.
        match suffix {
            Some(sx) => format!(" [suffix _{}]", sanitize_name_component(sx)),
            None => String::new(),
        },
        match collide {
            WebCollide::Overwrite => " [OVERWRITE existing]",
            WebCollide::Skip => " [skip existing (user choice)]",
            WebCollide::NotAsked => "",
        }
    ));
    // Total = every flagged shot we'll step over (done ticks up for each, processed or skipped).
    if root.is_none() {
        let total = (0..shots.len()).filter(|&i| web_export_targets(marks, want, i)).count();
        progress.total.store(total, Ordering::Relaxed);
        progress.done.store(0, Ordering::Relaxed);
    }
    let (mut ok, mut skipped, mut failed, mut raw_only) = (0usize, 0usize, 0usize, 0usize);
    let mut unsupported = 0usize;
    // queue 36: deliverables rendered from a RAW's own embedded preview, counted APART from `ok`
    // and `overwritten` for the reason the whole round exists -- the user opted in to a limitation
    // and the sentence has to say how many files it actually reached. It is not a disjoint tally
    // beside the head count (the X11 lesson): these files ARE part of `ok + overwritten`, and the
    // clause says "from", which reads as a breakdown rather than an addition.
    let mut from_preview = 0usize;
    let mut from_raw = 0usize;
    // v0.8.187 (W1 ii): deliverables REPLACED at the user's explicit instruction, counted apart
    // from `ok` so the completion sentence can report the choice rather than merely the total.
    let mut overwritten = 0usize;
    let overwrite = collide == WebCollide::Overwrite;
    // v0.8.143 (D2): the ZERO-BYTE-destination count, kept apart from `skipped`. A dead run's
    // placeholder is not a deliverable "already there" — see the arm below, and the toast clause at
    // the foot which mirrors the copy path's.
    let mut attention = 0usize;
    // 2026-10-28 (the cloud-only round, owner answer 11): files made online-only after the answer.
    let mut cloud_now = 0usize;
    let mut cancelled = false;
    // v0.8.130 (W2-4): the web side had NO per-file gathering at all -- this is created plumbing,
    // keyed on the GENERATED deliverable name (`<stem>.<ext>`), which is what a re-opened ./export
    // folder's shots are actually called.
    let mut mrecs: Vec<(String, ManifestOutcome, Option<ManifestRec>)> = Vec::new();
    let mut record_outcome = |name: &str, outcome, rec| {
        if shared.is_none() {
            mrecs.push((name.to_owned(), outcome, rec));
        }
    };
    if !progress.begin_manifest(outdir.clone(), root.map(|p| (p, record_download))) {
        return Ok(WebFolderRunResult { summary: String::new(), failed: false, manifest_saved: true });
    }
    // v1.0.0-rc PNG EXPORT (queue item 35, Q7 (i)): the HEIC residue is said ONCE a run, not once a
    // file -- a card of iPhone HEICs would otherwise write the same sentence three hundred times.
    let mut heic_noted = false;
    for i in 0..shared.map_or(shots.len(), <[_]>::len) {
        let root_item = shared.map(|items| &items[i]);
        if root_item.is_none() && !web_export_targets(marks, want, i) {
            continue;
        }
        let s = root_item.map_or_else(|| &shots[i], |item| item.shot);
        // Poll cancel between shots — stops promptly without leaving a half-written file (the poll sits
        // ABOVE the shot's `.part` name, and every exit below removes that file, so a stop here is always clean).
        if stopping() {
            cancelled = true;
            log_event("web-export: cancelled by user");
            break;
        }
        let mut report = |outcome| {
            if let Some(on_item) = &mut on_item {
                on_item(i, outcome);
            }
        };
        // A completed item includes skips/failures; an unfinished cancelled item is not N/N.
        let mut item_done = ExportItemDone::new(progress);
        // A recognised-but-undecodable source (AVIF/JXL/…, or HEIC off Windows) can't be re-encoded to
        // a deliverable in ANY format. Skip it as a KNOWN case, not a decode "failure" (which would
        // wrongly flag the whole export as errored). WebP/PNG/TIFF/HEIC are decodable, so they
        // export normally below.
        //
        // v1.0.0-rc EXPORT FORMAT tail (§R-A A-R1) — **THIS ARM ASKS FIRST, AND THE ORDER IS THE
        // WHOLE OF IT.** `mint_finished` is the ONE producer of `(kind, has_jpg)` and its
        // undecodable arm is `(SrcKind::Unsupported, false)`, so `Unsupported` IMPLIES `!has_jpg`.
        // With F5's RAW-only test above this one, this arm was therefore UNREACHABLE: a SOLE-SOURCE
        // undecodable file — AVIF/JXL bytes under a `.jpg` name, or an iPhone HEIC on a Windows box
        // with no HEVC Image Extension — was counted `raw_only`, and the toast told the user to
        // "edit from ./Picks first" about a file that has no RAW anywhere and nothing in ./Picks.
        // The narrower question is asked first. A PASSENGER is untouched by the order: the RAW is
        // its picture, so `mint_finished` gives it `kind == Jpeg`, never `Unsupported`, and it
        // still lands in the RAW-only arm below — which is the owner's default for that bucket.
        //
        // Open-time check (2 November): a pick nobody has viewed carries only its name, so its bytes
        // decide these arms here. Not a file made online-only since the answer: the last look below
        // reports that one, and opening it here would download it.
        let checked = if s.jpg.as_deref().is_some_and(|p| !may_download(i, p) && is_cloud(p)) {
            std::borrow::Cow::Borrowed(s)
        } else {
            falcon_decode::shot_by_bytes(s)
        };
        let s: &Shot = &checked;
        if s.is_unsupported() {
            unsupported += 1;
            report(WebItemOutcome::Failed(WebItemFailure::Unsupported));
            log_event(&format!("web-export: skip (unsupported format) {}", s.name));
            continue;
        }
        // RAW+finished pairs always use the finished image. Only a RAW-only shot (including a
        // passenger) can enter the camera-preview or developed-RAW arm chosen for this run.
        let Some(pixel_source) = web_pixel_source(s, raw_policy) else {
            raw_only += 1;
            report(WebItemOutcome::RawOnly);
            log_event(&format!("web-export: skip (RAW-only, no finished file) {}", s.name));
            continue;
        };
        let from_camera_preview = pixel_source == WebPixelSource::CameraPreview;
        let developed_raw = pixel_source == WebPixelSource::DevelopedRaw;
        let filename = if pixel_source == WebPixelSource::Finished { s.jpg.as_deref() } else { s.raw.as_deref() }
            .and_then(|path| path.file_name()).map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| s.name.clone());
        // Language packs (round 2): the phase stays an English id here; the tick translates it.
        progress.set_status(&filename, if developed_raw { tr_noop!("Developing RAW…") } else { tr_noop!("Encoding…") });
        // The record key always matches the written filename. The shared-folder count already
        // applied the source-folder name to the ordinary deliverable name where needed.
        let target = root_item.and_then(|item| item.target);
        if root_item.is_some() && target.is_none() {
            failed += 1;
            report(WebItemOutcome::Failed(WebItemFailure::DestinationChanged));
            continue;
        }
        let web_name = target.map_or_else(
            || web_deliverable_name(&s.name, suffix, fmt),
            |t| t.name.clone(),
        );
        let to = outdir.join(&web_name);
        // Existing deliverable → skip BEFORE the expensive decode (the claim below stays the
        // authoritative no-overwrite reservation; this is just the cheap fast path).
        //
        // v0.8.128 (A1.4): …except a ZERO-BYTE one, which is not a deliverable at all — it is the
        // placeholder of a run that died between its claim and its rename (or, before this build,
        // a truncated write). Saying "skip (exists)" over that is the same masking the copy path's
        // `dest_verdict` closes; here the whole file is generated from the source, so an empty
        // destination is decidable on its own with no source to compare against.
        // v0.8.187 (W1 ii): under OVERWRITE the destination's state decides nothing -- the user has
        // already answered the question this block asks. Both arms below are the SKIP contract, and
        // that includes the zero-byte one: a run told to replace what is there replaces a dead
        // run's placeholder too, which is the very thing the ATTENTION arm asks the user to do by
        // hand. `replacing` is remembered because the write path below must not treat an existing
        // file as its own reservation (see the claim note).
        let destination = if let Some(target) = target {
            let meta = std::fs::symlink_metadata(&to);
            if let Ok(m) = &meta {
                if record_blocked && (overwrite || !target.matches(m)) {
                    cloud_now += 1;
                    report(WebItemOutcome::CloudOnly);
                    continue;
                }
                let owns = root_sources.get(&web_name) == Some(&target.source);
                if !target.matches(m) || (!owns && !record_blocked) {
                    failed += 1;
                    report(WebItemOutcome::Failed(WebItemFailure::DestinationChanged));
                    continue;
                }
            }
            meta
        } else {
            std::fs::metadata(&to)
        };
        let replacing = overwrite && destination.is_ok();
        match destination {
            _ if overwrite => {}
            Ok(m) if m.len() == 0 => {
                log_event(&format!(
                    "web-export: NEEDS ATTENTION {} exists but is EMPTY — a previous run died before it finished; delete it to re-export",
                    to.display()
                ));
                // v0.8.143 (D2): …AND THE TOAST SAYS SO TOO. This arm shouted NEEDS ATTENTION into
                // the log, pushed `ManifestOutcome::Attention`, and then counted the file as
                // `skipped` — so the only sentence the user actually reads folded it into
                // "· N existed", which is precisely the "the destination is fine, nothing to do
                // here" reading this arm exists to refuse. The copy path has done this right since
                // v0.8.128 (`DestVerdict::Attention` has its own counter and its own clause); this
                // is the same count, on the other path.
                attention += 1;
                report(WebItemOutcome::Failed(WebItemFailure::EmptyDestination));
                record_outcome(&web_name, ManifestOutcome::Attention, None);
                continue;
            }
            Ok(_) => {
                skipped += 1;
                report(WebItemOutcome::Existing);
                log_event(&format!("web-export: skip (exists) {}", to.display()));
                // v0.8.131 (J13): carry-forward ONLY. The copy path may fresh-adopt on a Skip
                // because `dest_verdict` has just matched the destination's size against its
                // source; here the deliverable is GENERATED (resized, watermarked, re-encoded), so
                // no such evidence exists and adopting would certify a file we never wrote.
                record_outcome(&web_name, ManifestOutcome::Skip, None);
                continue;
            }
            Err(_) => {}
        }
        // 2026-10-28 (the cloud-only round, owner answer 11): THE LAST LOOK BEFORE THE FIRST READ. The
        // user agreed to download the photos counted when Export was pressed (`cloud_ok`); a file
        // made online-only since (Free up space during a long run) is skipped, not downloaded, and
        // the result says so. One metadata call per file, here on the worker. A developed RAW is
        // never agreed (the count leaves it out: RAW export never downloads), so a cloud-only one is
        // skipped here, before RAW export's own refusal would report it as a failure (R2).
        let source_needs_consent = || {
            web_read_file(s, pixel_source).is_some_and(|p| !may_download(i, p) && is_cloud(p))
        };
        if source_needs_consent() {
            cloud_now += 1;
            report(WebItemOutcome::CloudOnly);
            log_event(&format!("web-export: skip (only in the cloud now, not agreed to download) {}", s.name));
            continue;
        }
        let sidecar_needs_consent = || {
            downloads.is_some_and(|agreed| {
                auto_orient && web_orientation_sidecar(s, pixel_source)
                    .is_some_and(|path| !agreed.sidecars.contains(&path) && is_cloud(&path))
            })
        };
        if record_blocked || sidecar_needs_consent() {
            cloud_now += 1;
            report(WebItemOutcome::CloudOnly);
            continue;
        }
        if !outdir_ready {
            // All skips that can be decided before decode have been checked. Make the Library
            // destination now so a creation failure refuses it before any photo is decoded.
            if stopping() {
                item_done.cancelled();
                cancelled = true;
                break;
            }
            let root = root.expect("only the Library defers directory creation");
            match create_library_web_destination(root, dir, &outdir, is_cloud) {
                Ok(created) => {
                    *created_folder.as_deref_mut().expect("only the Library tracks creation") = created;
                }
                Err(why) => {
                    // The caller counts this item with the rest of the refused destination.
                    item_done.cancelled();
                    if stopping() {
                        cancelled = true;
                        break;
                    }
                    return Err(why);
                }
            }
            outdir_ready = true;
            // Creating the directory may have taken time on the source drive.
            if source_needs_consent() || sidecar_needs_consent() {
                cloud_now += 1;
                report(WebItemOutcome::CloudOnly);
                continue;
            }
        }
        // v0.8.100 (A1 / design-sweep O13): the deliverable's SOURCE gamut, read from the file's own
        // embedded profile — the same reader the stage's CM pass uses. export_web_image converts it to
        // sRGB and tags the deliverable; a wide-gamut source (in-camera Adobe RGB, iPhone Display-P3)
        // no longer ships raw numbers to a destination that universally assumes sRGB. Read here,
        // worker-side, per shot (the lazy rule) — a folder can mix source gamuts freely.
        let src_gamut = if developed_raw { Ok(falcon_color::Gamut::Srgb) } else { falcon_decode::try_shot_source_gamut(s) };
        // v1.0.0-rc PNG EXPORT (queue item 35, Q7 (i)): THE ONE THING THE PNG STOP CANNOT KEEP.
        // A HEIC is decoded by an OS codec on both platforms, and on Windows that codec's converter
        // target has already flattened alpha and depth before Falcon owns a byte. Said once a run,
        // and only for the stop where it can bite -- the JPG stop composites over white by ruling
        // (sheet 2.2c, 0.2), so nothing is lost there to report. The sentence itself belongs to
        // `falcon-decode`, which knows which platform's codec it is (ledger L26).
        if fmt == falcon_decode::WebFormat::Png
            && s.kind == falcon_decode::SrcKind::Heic
            && !heic_noted
        {
            heic_noted = true;
            log_event(falcon_decode::heic_keep_note());
        }
        // v1.0.0-rc PNG EXPORT (queue item 35): the `.part` name is chosen BEFORE the encode,
        // because the encoder now writes into it. The name is the instance-unique, suffix-aware one
        // the write has always used, so two Falcons exporting the same folder still cannot share a
        // temp; only the moment it is composed moved. The consequence worth stating: a shot whose
        // final name is then lost to the CLAIM race below has already been decoded and written, and
        // its `.part` is removed in the `else` arm. That race is the rare one -- the cheap
        // pre-decode existence check above catches the ordinary "already there".
        let part_n = WEB_PART_CTR.fetch_add(1, Ordering::Relaxed);
        let tmp = outdir.join(format!("{web_name}.{}.{part_n}.part", std::process::id()));
        // Only the PNG stop keeps (queue item 35, Q3): the JPG stop asks for `Keep::NONE`, under
        // which every decoder runs the flattening statements it ran before the round.
        let keep = falcon_decode::Keep::for_web(fmt);
        if stopping() {
            item_done.cancelled();
            cancelled = true;
            break;
        }
        let decoded = src_gamut.map_err(|e| WebPixelError::Failed(e.to_string()))
            .and_then(|src| {
                if src != falcon_color::Gamut::Srgb {
                    log_event(&format!("web-export: {} is {} → converting to sRGB", s.name, src.display_name()));
                }
                decode(s, keep, pixel_source, progress).map(|pixels| (pixels, src))
            });
        if decoded.is_ok() && !stopping() && sidecar_needs_consent() {
            cloud_now += 1;
            report(WebItemOutcome::CloudOnly);
            continue;
        }
        let res = decoded.and_then(|((px, w, h), src_gamut)| {
            if stopping() { return Err(WebPixelError::Cancelled); }
            progress.set_status(&filename, tr_noop!("Encoding…"));
            // v0.8.0: rotate the decoded pixels upright before the resize+watermark+encode, so the
            // deliverable matches the screen (auto-off skips the EXIF read entirely).
            let base = if auto_orient {
                note_orientation(falcon_decode::read_orientation(s, developed_raw))
            } else {
                0
            };
            let turn = root_item.map_or_else(
                || deltas.get(&s.name).copied().unwrap_or(0),
                |item| item.turn,
            );
            let turns = compose_turns(true, base, turn);
            let (px, w, h) = falcon_decode::rotate_pixels(px, w, h, turns);
            // Read the layout BEFORE the buffer is moved into the exporter. Nothing downstream can
            // change it: the resize, the sRGB convert and the stamp all preserve channel count and
            // depth, and the opaque-alpha drop already happened inside `decode_full_pixels`.
            let layout = px.layout();
            let spec = falcon_decode::WebSpec {
                long,
                quality,
                wm,
                src: src_gamut,
                fmt,
            };
            if shared_root.is_some_and(|root| !crate::library_files::local_dir(root, &outdir)) {
                return Err(WebPixelError::Failed("unsafe export destination".into()));
            }
            falcon_decode::export_web_file(px, w, h, &spec, &tmp)
                .map(|n| (n, layout)).map_err(|e| WebPixelError::Failed(e.to_string()))
        });
        match res {
            Ok((nbytes, layout)) => {
                #[cfg(test)]
                progress.run_before_publish_hook();
                // The shutdown snapshot uses the same lock. Cancel itself is only an atomic store;
                // it never waits for this short claim/rename section on the UI thread.
                let mut completed = progress.lock_publication();
                let safe = shared_root.is_none_or(|root| crate::library_files::local_dir(root, &outdir));
                if completed.is_closed() || stopping() {
                    if safe {
                        let _ = std::fs::remove_file(&tmp);
                    }
                    item_done.cancelled();
                    cancelled = true;
                    break;
                }
                if let Some(target) = target {
                    // Overwrite is permission to replace the counted file. If it has changed,
                    // or a foreign file appeared at a fresh name, preserve it and report refusal.
                    if !safe
                        || (replacing && !std::fs::symlink_metadata(&to).is_ok_and(|m| target.matches(&m)))
                    {
                        if safe {
                            let _ = std::fs::remove_file(&tmp);
                        }
                        failed += 1;
                        report(WebItemOutcome::Failed(WebItemFailure::DestinationChanged));
                        continue;
                    }
                }
                // N24: write the full bytes to a `.part` sibling, then RENAME onto the final name.
                // A kill/close mid-write leaves only a `.part` (clearly not a deliverable, and it
                // doesn't block a re-export) — never a truncated deliverable that also blocks
                // re-export as "exists".
                //
                // v0.8.128 (A1.4 — THE COMMENT THAT WAS WRONG): the old note here claimed "Windows'
                // rename fails if the destination exists, so the old create_new no-overwrite claim
                // is preserved". It does not. `std::fs::rename` is MoveFileExW with
                // MOVEFILE_REPLACE_EXISTING on Windows and `rename(2)` on Unix; both REPLACE, and
                // std offers no no-replace form. So the documented no-overwrite guarantee was not
                // being kept by anything, and the `Err(_) if to.exists()` arm below it — written to
                // catch that non-existent failure — was dead code.
                //
                // The guarantee is kept the way the copy path keeps it (A1.3): CLAIM the final name
                // first (`claim_new`, atomic create-new), then rename onto OUR OWN 0-byte
                // placeholder, which is the only thing the replace can ever land on. The claim is
                // also the honest home for the collision arm — an `AlreadyExists` here is a real,
                // reachable race with another instance between the cheap pre-decode check and now.
                // The `.part` name is INSTANCE-UNIQUE (`write_atomic`'s pattern) so two Falcons
                // exporting the same folder cannot write one another's temp.
                // v0.8.187 (W1 ii) -- THE ATOMIC REPLACE, AND WHY THERE IS NOTHING TO CLAIM.
                //
                // The claim below exists to RESERVE a free name (atomic create-new) so the rename
                // only ever lands on our own 0-byte placeholder. When the user has chosen to
                // OVERWRITE an existing deliverable there is nothing to reserve -- the name is
                // already taken, by the very file being replaced -- and `claim_new` would answer
                // `AlreadyExists`, i.e. the skip the choice just overruled. The replace is the
                // rename itself: `std::fs::rename` is `MoveFileExW` with MOVEFILE_REPLACE_EXISTING
                // on Windows and `rename(2)` on Unix (ledger L32 -- the probe this file's own
                // v0.8.128 A1.4 note records, correcting the older "Windows' rename fails if the
                // destination exists" belief). Both REPLACE atomically, so a reader of the
                // deliverable sees either the whole old file or the whole new one and never a torn
                // write, and a kill mid-write leaves only the `.part` with the ORIGINAL intact.
                let claimed = if replacing {
                    None
                } else {
                    match claim_new(&to) {
                    Ok(f) => Some(f),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        if target.is_some() {
                            let _ = std::fs::remove_file(&tmp);
                            failed += 1;
                            report(WebItemOutcome::Failed(WebItemFailure::DestinationChanged));
                            continue;
                        }
                        skipped += 1;
                        report(WebItemOutcome::Existing);
                        log_event(&format!("web-export: skip (exists) {}", to.display()));
                        // v0.8.131 (J13): carry-forward ONLY. The copy path may fresh-adopt on a Skip
                // because `dest_verdict` has just matched the destination's size against its
                // source; here the deliverable is GENERATED (resized, watermarked, re-encoded), so
                // no such evidence exists and adopting would certify a file we never wrote.
                record_outcome(&web_name, ManifestOutcome::Skip, None);
                        None
                    }
                    Err(e) => {
                        failed += 1;
                        if root.is_some() { report(WebItemOutcome::Failed(WebItemFailure::Claim(e.to_string()))); }
                        log_event(&format!("web-export: FAILED claim {} ({e})", to.display()));
                        record_outcome(&web_name, failed_web_manifest_outcome(&to), None);
                        None
                    }
                    }
                };
                if replacing || claimed.is_some() {
                    drop(claimed); // the reservation stays as a 0-byte file; the rename replaces it
                    match rename_retry(&tmp, &to) {
                        Ok(_) => {
                            if replacing {
                                overwritten += 1;
                            } else {
                                ok += 1;
                            }
                            // queue 36: …and the field report says WHICH deliverables were
                            // rendered from a camera preview, per file. The completion sentence
                            // carries the count; the log is where a photographer answers "which
                            // one of these is the soft file", and a suffix on the line that names
                            // the path is the only place that question has an answer.
                            if from_camera_preview {
                                from_preview += 1;
                            }
                            if developed_raw { from_raw += 1; }
                            let rec = stat_rec(&to);
                            if let Some(target) = target {
                                completed.record_with_source(web_name.clone(), rec, Some(&target.source));
                            } else {
                                completed.record(web_name.clone(), rec);
                            }
                            report(WebItemOutcome::Exported { replaced: replacing });
                            record_outcome(&web_name, ManifestOutcome::Ok, rec);
                            log_event(&format!(
                                "web-export: {} {} ({} KB){}{}",
                                if replacing { "REPLACED" } else { "wrote" },
                                to.display(),
                                nbytes / 1024,
                                web_pixels_log_suffix(layout, nbytes),
                                if developed_raw { " [developed RAW]" } else { web_preview_log_suffix(from_camera_preview) }
                            ));
                        }
                        Err(e) => {
                            let _ = std::fs::remove_file(&tmp);
                            // Drop OUR OWN placeholder, or the next run reads it as an existing
                            // deliverable and refuses to re-export the shot for ever. NEVER on the
                            // replacing path: there is no placeholder of ours there, only the
                            // user's existing file -- which the failed rename left whole, and which
                            // deleting would turn a failed re-export into data loss.
                            if !replacing {
                                let _ = std::fs::remove_file(&to);
                            }
                            failed += 1;
                            if root.is_some() { report(WebItemOutcome::Failed(WebItemFailure::Write(e.to_string()))); }
                            record_outcome(&web_name, failed_web_manifest_outcome(&to), None);
                            log_event(&format!("web-export: write FAILED {} ({e})", to.display()));
                        }
                    }
                } else {
                    // The final name could not be claimed -- skipped, or the claim itself failed.
                    // The deliverable is already written to its `.part` (queue item 35 moved the
                    // encode there), so drop it rather than leave an orphan beside the folder the
                    // photographer is looking at.
                    let _ = std::fs::remove_file(&tmp);
                }
            }
            Err(WebPixelError::Cancelled) => {
                let _ = std::fs::remove_file(&tmp);
                item_done.cancelled();
                cancelled = true;
                break;
            }
            Err(WebPixelError::Failed(e)) => {
                // Cancellation wins over a codec returning an error at the same checkpoint.
                if stopping() {
                    let _ = std::fs::remove_file(&tmp);
                    item_done.cancelled();
                    cancelled = true;
                    break;
                }
                // The decode or the encode failed; whatever the encoder had written to the `.part`
                // is a partial file that must not survive the run.
                let _ = std::fs::remove_file(&tmp);
                failed += 1;
                if root.is_some() { report(WebItemOutcome::Failed(WebItemFailure::DecodeOrEncode(e.clone()))); }
                record_outcome(&web_name, failed_web_manifest_outcome(&to), None);
                log_event(&format!("web-export: decode/encode FAILED {} ({e})", s.name));
            }
        }
    }
    log_event(&format!(
        "web-export: {} ({}) — {ok} written, {overwritten} overwritten, {skipped} skipped, {attention} need attention, {failed} failed, {raw_only} RAW-only skipped, {from_preview} from camera previews, {from_raw} developed from RAW, {unsupported} unsupported skipped, {cloud_now} only in the cloud now",
        if cancelled { "cancelled" } else { "done" },
        fmt.noun()
    ));
    // v0.8.130 (W2-4): ./export is a manifest destination like ./Picks (and unlike ./Rejected). A
    // CANCELLED run still writes: the merge then names exactly the files that landed.
    // Shared-folder writes append their ownership to the ledger at publication. A run with only
    // skips has no changes to save there, including when its record is online-only.
    let manifest_saved = progress.finish_manifest(
        if shared.is_none() && outdir_ready && !record_blocked { &mrecs } else { &[] },
    );
    if root.is_some() {
        return Ok(WebFolderRunResult { summary: String::new(), failed: failed > 0, manifest_saved });
    }
    // Language packs (round 2): the completion sentence is a counted head plus counted ` · `
    // clauses, each one whole message with its separator (the copy result's shape). The log line
    // above keeps its own English.
    let summary = if cancelled {
        format!(
            "{}{}{}",
            tr_plural!(
                ok + overwritten,
                "Export cancelled — {n} written before stopping",
                "Export cancelled — {n} written before stopping"
            ),
            if failed > 0 { tr_plural!(failed, " · {n} failed", " · {n} failed") } else { String::new() },
            clause_cloud_now(cloud_now)
        )
    } else {
        format!(
            // v0.8.131 (F-P7): noun-aware. `filt` is the category the run was launched from.
            "{}{}{}{}{}{}{}{}{}",
            out_web_done_head(filt, ok + overwritten),
            // v0.8.143 (D2): "already there" rather than "existed" — the copy path's own words for
            // the same fact, so the two toasts a user sees minutes apart stop being two dialects.
            // v0.8.187 (W1 iii): ...and when the user was ASKED, the sentence reports the choice
            // instead. One composer, three states -- see `web_done_collision_clause`.
            web_done_collision_clause(collide, skipped, overwritten),
            // queue 36 (§1.C/§1.D): THE OPT-IN'S OWN BUCKET, beside the clause that reports the
            // other decision this sheet let the user make. It sits BEFORE the RAW-only skip clause
            // because the two are the same bucket answered two ways, and the positive one belongs
            // next to the head count it is a breakdown of (ledger L30: the sentence names what
            // HAPPENED — "from camera previews" — never "exported" alone, which would leave the
            // limitation the user opted into visible nowhere after the run).
            if from_preview > 0 {
                tr_plural!(from_preview, " · {n} from camera previews", " · {n} from camera previews")
            } else {
                String::new()
            },
            if from_raw > 0 {
                tr_plural!(from_raw, " · {n} developed from RAW", " · {n} developed from RAW")
            } else {
                String::new()
            },
            if raw_only > 0 {
                tr_plural!(
                    raw_only,
                    " · {n} RAW-only skipped (edit from ./Picks first)",
                    " · {n} RAW-only skipped (edit from ./Picks first)"
                )
            } else {
                String::new()
            },
            if unsupported > 0 {
                tr_plural!(unsupported, " · {n} unsupported skipped", " · {n} unsupported skipped")
            } else {
                String::new()
            },
            // v0.8.143 (D2): the stranded-placeholder clause, word for word the copy path's
            // (main.rs's `att` clause) — it is not a failure, nothing was touched, and it sends the
            // reader to the log where the file is named.
            clause_need_attention(attention),
            clause_failed(failed),
            clause_cloud_now(cloud_now)
        )
    };
    Ok(WebFolderRunResult { summary, failed: failed > 0, manifest_saved })
}

#[cfg(test)]
#[path = "file_transfer_tests.rs"]
mod tests;

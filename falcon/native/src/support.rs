//! The `support` module: types and helpers shared by the workers, the tick and `fn main`, and the parent of its topic
//! files. Each topic is a child module in its own file beside this one (`frame_payloads.rs`, `settings_file.rs`,
//! `durable_writer.rs` and the others; its tests in `<topic>_tests.rs`, mounted from it), mounted here with `#[path]` and
//! re-exported by glob (`pub(crate) use <topic>::*`), so `support::<name>` reaches each topic's crate-visible items. The
//! Library's date-cache files (`date_cache_*.rs`) are mounted here as modules of their own, not re-exported.
//!
//! What stays in this file: the result of a worker's file operation (`OpSeverity`, `OpResult`, `OpGuard`, `FlagGuard`),
//! the `Gpu` pair, `config_dir`, `write_atomic`, the photo view's Date taken cache (`falcon.cache` versions 1 and 2: its
//! classifier, read, write and timed removal), and the writer thread's handle (`WRITER`). It also re-exports
//! `raw_export`'s `ExportProgress` and `RawExportPolicy`.
use crate::*;
pub(crate) use crate::raw_export::{ExportProgress, RawExportPolicy};
use crate::raw_export::{decode_web_pixels, web_pixel_source, ExportItemDone, WebDecodedPixels, WebPixelError, WebPixelSource};

pub(crate) type Gpu = (wgpu::Device, wgpu::Queue);

#[path = "frame_payloads.rs"]
mod frame_payloads;
pub(crate) use frame_payloads::*;

/// v0.8.134 (F-2): THE OP-RESULT SLOT'S SEVERITY, replacing the bare `err: bool` it carried.
///
/// The drain mapped that bool `err ? 3 : 1` — error, or SUCCESS — and had no third answer to give.
/// So the legacy-conversion refusal notice ("This folder's review data is locked by another
/// program — Falcon is reading it in place…") was queued with `err = false` and rendered in the
/// events centre in SUCCESS GREEN, beside every finished copy, as though a conversion had just
/// completed. It is a WARNING: nothing was lost, and nothing succeeded either. A severity with a
/// third value is the only shape in which that line can say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpSeverity {
    Success,
    Warn,
    Error,
    /// Delete round, R48 (owner, 11 November 2026: "2 B just make sure the notification is still there even
    /// though the bell doesn't light up"): a success with nothing else to say, from Move rejected and Undo
    /// move only. It renders as a success, card and row as ever, and it doesn't light the bell.
    Clean,
}
impl OpSeverity {
    /// The `NotifEntry.kind` this renders as (0 info / 1 success / 2 warn / 3 error).
    pub(crate) fn notif_kind(self) -> i32 {
        match self {
            OpSeverity::Success | OpSeverity::Clean => 1,
            OpSeverity::Warn => 2,
            OpSeverity::Error => 3,
        }
    }
    /// R48: Move rejected's and Undo move's severity. A failed photo is an error, as `from_err` says. With none,
    /// a result whose sentence says nothing more (`said`: what its clauses count, skipped files, side files left,
    /// manifest divergences, files needing attention) is clean. Anything said is a plain success that still
    /// lights the bell, as today.
    pub(crate) fn of_result(fail: usize, said: usize) -> Self {
        match (fail, said) {
            (0, 0) => OpSeverity::Clean,
            (0, _) => OpSeverity::Success,
            _ => OpSeverity::Error,
        }
    }
    /// The old two-valued call shape, kept for the file ops whose only question really is "did
    /// anything fail" — they gain nothing from a third value and their call sites stay one term.
    pub(crate) fn from_err(err: bool) -> Self {
        if err {
            OpSeverity::Error
        } else {
            OpSeverity::Success
        }
    }
}

/// What a worker (or the folder-open read) hands the events-centre drain: the message, its
/// severity, and the result-folder kind (`-1` = no folder to reveal).
// The optional source folder is captured with long-running web results, before any folder switch.
pub(crate) type OpResult = (String, OpSeverity, i32, Option<String>);

/// Panic-safe reset for a worker-threaded cull file op (copy/move/export). Constructed at the
/// top of each op's worker thread; on drop — whether the op returned normally OR the thread
/// unwound on a panic deep in the decode/resize/export path — it guarantees the shared busy flag
/// is cleared (so file ops aren't permanently locked) and, if the worker died before writing its
/// result, surfaces a failure banner. Without this a panic leaves `sel_busy` true forever.
pub(crate) struct OpGuard {
    pub(crate) busy: Arc<AtomicBool>,
    pub(crate) slot: Arc<Mutex<Option<OpResult>>>,
    pub(crate) kind: i32, // result-folder kind 0 Selected / 1 Rejected / 2 Web
    pub(crate) origin: Option<String>,
}
impl Drop for OpGuard {
    fn drop(&mut self) {
        // Poison-tolerant (recover the guard) — the OLD `if let Ok` silently DROPPED the failure banner
        // if the slot mutex was poisoned (a worker panicked while holding it), which is the exact case
        // OpGuard exists to surface. Recovering the guard keeps the "operation failed" banner on screen.
        let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if s.is_none() {
            *s = Some((i18n::tr("Operation failed — the worker crashed mid-run (see log)").to_string(), OpSeverity::Error, self.kind, self.origin.clone()));
        }
        drop(s);
        self.busy.store(false, Ordering::SeqCst);
    }
}

/// Fix round 1 (1 November): lowers its flag when dropped, so a flag raised for one worker's run
/// comes down however the worker ends: finished, failed, stopped for quit, or panicked. Apply
/// rotations holds one for `applying_rotations` (the sort picks' Apply-only switch), bound AFTER
/// its `OpGuard` so it drops first: the flag is down before `sel_busy` lets another Apply raise it.
pub(crate) struct FlagGuard(pub(crate) Arc<AtomicBool>);
impl Drop for FlagGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[path = "gpu_upload.rs"]
mod gpu_upload;
pub(crate) use gpu_upload::*;

#[path = "export_words.rs"]
mod export_words;
pub(crate) use export_words::*;

#[path = "rotation_state.rs"]
mod rotation_state;
pub(crate) use rotation_state::*;

#[path = "display_colour_profiles.rs"]
mod display_colour_profiles;
pub(crate) use display_colour_profiles::*;

#[path = "settings_file.rs"]
mod settings_file;
pub(crate) use settings_file::*;

#[path = "photo_details_model.rs"]
mod photo_details_model;
pub(crate) use photo_details_model::*;

#[path = "sort_order.rs"]
mod sort_order;
pub(crate) use sort_order::*;

#[path = "landing_navigation.rs"]
mod landing_navigation;
pub(crate) use landing_navigation::*;

#[path = "gpu_bench.rs"]
mod gpu_bench;
pub(crate) use gpu_bench::*;

#[path = "window_geometry.rs"]
mod window_geometry;
pub(crate) use window_geometry::*;

/// Per-OS config directory for settings, pinned folders and the open-folders registry. Windows: `%LOCALAPPDATA%\Falcon`;
/// macOS: `~/Library/Application Support/Falcon`; Linux: `$XDG_CONFIG_HOME/Falcon`
/// (else `~/.config/Falcon`). Returns None only if the platform env vars are unset.
pub(crate) fn config_dir() -> Option<PathBuf> {
    if let Some(profile) = crate::mac_experiment::profile_dir() { return Some(profile); }
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Falcon"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join("Library/Application Support/Falcon"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
            .map(|p| p.join("Falcon"))
    }
}
/// Write a unique sibling temp, synchronize it, then atomically replace the target.
/// macOS SMB uses ordinary fsync only when full sync is unsupported; see `file_io`.
/// v0.8.36 hardened this:
/// the old path did `fs::write` + rename with NO fsync AND a FIXED `.tmp` name, so a power-cut after the
/// rename but before the OS flushed could leave a zero-byte/truncated file where a session's ratings
/// lived, and a crash between write and rename left a stable `<name>.tmp` as junk in the shoot folder.
/// The temp name (`<name>.<pid>.<counter>.falcontmp`) is unique across instances AND across concurrent
/// same-target writes, so two writers never fight over one temp; a crash-left temp is reaped by
/// [`reap_stale_temps`] at folder-load time (throttled — never per-write on the hot path).
/// This is the writer worker's disk sink AND the synchronous fallback.
///
/// v0.8.151 (F3) — WHAT THIS PARAGRAPH USED TO CLAIM, AND WHAT IS ACTUALLY TRUE. It said "on the UI
/// thread, saves go through the background writer (`enqueue_write`) so the fsync never blocks
/// culling", and `logic.md` §4.12 said "**fsync never runs on the UI thread**". Both were false:
/// the open-folders heartbeat reached `write_open_folders` → here, from the tick, every 25 s for as
/// long as a folder was open — measured at `total=24.2ms fsync=22.6ms` on a cold disk. The
/// heartbeat now names itself ([`RegistryCaller::Heartbeat`]) and its payload goes to the writer
/// thread, so the claim is true of the 60 Hz path.
///
/// v0.8.153 (skeptic A / O1): the FOLDER-OPEN write went to the writer thread too, and for an
/// ORDERING reason rather than a cost one — see [`registry_fsync_inline`]'s `FolderOpen` arm. What is
/// left on the UI thread, deliberately and by name, is now exactly ONE write: the shutdown tail's
/// UNREGISTER, which must be inline because it runs after the writer barrier has already drained the
/// queue. Everything a browse touches — settings, the selection JSON, review data, XMP ratings —
/// goes through `enqueue_write` / `enqueue_review_data` / `enqueue_xmp_rating` and pays no fsync on
/// the caller at all.
pub(crate) fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    falcon_decode::file_io::write_atomic(path, data)
}

// ─── Date taken sort: `falcon.cache`, the capture dates of a folder that has settled on that order ──
// Owner: "once someone settles on one order it usually stays for that folder for very long time",
// and "saving dates in falcon's own folder is not a good idea". So it sits beside the photos, visible,
// numbers only. It is created only where the person chose Date taken in a folder of at least
// 2,000 photos, and it is only ever a cache: a wrong, stale, damaged or foreign file costs a
// re-read. Rows supply a sort key and nothing else; they never touch names, ratings, pairing or
// landing.
//
// Legacy v1/v2, little-endian. Header, 32 bytes: magic, u32 version, u32 row count, u64 fnv1a64 of the body. Body:
// rows of 24 bytes, sorted by hash: u64 fnv1a64 of the primary file's name, i64 modified time in
// nanoseconds since 1970 (the memo compares `SystemTime` exactly), i64 capture date in the sort's
// seconds, `i64::MIN` for "read, no date". 16,775 photos are 402,632 bytes.
//
// Version 2 (14 November 2026, the date-read fix). The reader that wrote version 1 found no date for
// an iPhone HEIC whose Exif item lies past 64 KiB (about a third of a real phone library) or a JPEG
// whose Exif segment ends past it, and stored "read, no date" for them; nothing would ever read those
// files again, as their modified time does not change. So a version 1 file keeps its DATED rows,
// which were right, and its "no date" rows count as not read: those photos alone are read again, and
// the file is rewritten as version 2 by the ordinary rule (rewritten only for rows actually read; a
// photo that again has no date becomes a version 2 "no date" row, so it is read once, not on every
// open). A version 1 file with no "no date" row is right as it stands and is left as it is. A version
// 2 file is trusted in full. Existing v3 files are read and merged by date_cache_taken, retaining
// their flags and every row not newly read; ordinary legacy-only output stays v2. An older Falcon
// meeting a version 2 file finds the version wrong, reads the folder again and writes version 1:
// that costs it one read and nothing else. The format of a row is the same in both versions.

#[path = "date_cache_taken.rs"]
mod date_cache_taken;
#[path = "date_cache_format.rs"]
pub(crate) mod date_cache_format;
#[path = "date_cache_read.rs"]
pub(crate) mod date_cache_read;
#[path = "date_cache_write.rs"]
pub(crate) mod date_cache_write;
#[path = "date_cache_capture.rs"]
pub(crate) mod date_cache_capture;
#[path = "date_cache_lifecycle.rs"]
pub(crate) mod date_cache_lifecycle;

#[path = "date_cache_placement.rs"]
pub(crate) mod date_cache_placement;

pub(crate) const DATE_CACHE_NAME: &str = "falcon.cache";
/// Owner: "2,000 is fine". Decides only whether a file is CREATED: at several threads a read of this
/// many takes about a second, so below it the read costs less than the file. An existing file stays
/// in use however small the folder gets.
pub(crate) const DATE_CACHE_MIN_PHOTOS: usize = 2_000;
/// Versions 1 and 2: about 700,000 photos. Version 3 has its own 40 MiB cap in `date_cache_format`.
const DATE_CACHE_MAX_BYTES: u64 = 16 * 1024 * 1024;
const DATE_CACHE_MAGIC: &[u8; 16] = b"FalconDateCache\n";
const DATE_CACHE_VERSION: u32 = 2;
/// The version before the date-read fix: its dated rows are trusted, its "no date" rows are not.
const DATE_CACHE_VERSION_1: u32 = 1;
const DATE_CACHE_HEADER: usize = 32;
const DATE_CACHE_ROW: usize = 24;
const DATE_CACHE_NO_DATE: i64 = i64::MIN;

/// What is at `folder/falcon.cache`, by the one classifier every read, write and removal asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DateCacheState {
    /// Nothing there.
    Absent,
    /// A local file of a sane size that starts with Falcon's own header. Its body may still be damaged.
    Ours,
    /// Anything else, or any doubt: not a safe folder, a link, a folder, a cloud-only file, the wrong
    /// size or header, an error. It is never opened further, replaced or removed.
    LeaveAlone,
}

/// The classifier. In this order, and a cloud-only file is settled before anything opens it, because
/// opening would download it. The probe is injected for tests: no test can make a real placeholder.
fn classify_date_cache_with(dir: &Path, is_cloud: impl Fn(&std::fs::Metadata) -> bool) -> DateCacheState {
    use std::io::Read;
    if !is_safe_dir(dir) {
        return DateCacheState::LeaveAlone;
    }
    let file = dir.join(DATE_CACHE_NAME);
    let meta = match std::fs::symlink_metadata(&file) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return DateCacheState::Absent,
        Err(_) => return DateCacheState::LeaveAlone,
    };
    if !meta.file_type().is_file() || is_cloud(&meta) {
        return DateCacheState::LeaveAlone;
    }
    if meta.len() < DATE_CACHE_HEADER as u64 || meta.len() > date_cache_format::MAX_BYTES {
        return DateCacheState::LeaveAlone;
    }
    // Only v3 has the larger allowance. Check the version in the same header read, after the
    // cloud guard; older/unknown versions retain the existing 16 MiB classification limit.
    let mut header = [0u8; 20];
    match std::fs::File::open(&file).and_then(|mut f| f.read_exact(&mut header)) {
        Ok(()) if &header[..DATE_CACHE_MAGIC.len()] == DATE_CACHE_MAGIC => {
            let version = u32::from_le_bytes(header[16..20].try_into().expect("four bytes"));
            if meta.len() <= date_cache_format::max_bytes(version) { DateCacheState::Ours }
            else { DateCacheState::LeaveAlone }
        }
        _ => DateCacheState::LeaveAlone,
    }
}

pub(crate) fn classify_date_cache(dir: &Path) -> DateCacheState {
    classify_date_cache_with(dir, falcon_decode::metadata_is_cloud_placeholder)
}

/// PURE: a read's write decision. An absent file is created at the limit, also when nothing new was
/// read, so going back to Date taken after a removal recreates it, but never empty. Falcon's own file
/// is rewritten only for rows actually read: an unchanged folder writes nothing, so a synced folder
/// doesn't upload it again. Anything else is left alone.
fn date_cache_should_write(state: DateCacheState, photos: usize, read_new: usize, rows: usize, write_allowed: bool) -> bool {
    if !write_allowed || rows == 0 {
        return false;
    }
    match state {
        DateCacheState::Absent => photos >= DATE_CACHE_MIN_PHOTOS,
        DateCacheState::Ours => read_new > 0,
        DateCacheState::LeaveAlone => false,
    }
}

fn date_cache_name_hash(path: &Path) -> Option<u64> {
    Some(fnv1a64(path.file_name()?.to_string_lossy().as_bytes()))
}

/// Full precision, because the memo compares `SystemTime` exactly. A time before 1970 or too far ahead
/// has no row, and that photo is read each session.
fn date_cache_nanos(t: std::time::SystemTime) -> Option<i64> {
    i64::try_from(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos()).ok()
}

fn encode_date_cache(rows: &[TakenRow]) -> Vec<u8> {
    let mut body: Vec<(u64, i64, i64)> = rows.iter().filter_map(|r| {
        Some((date_cache_name_hash(&r.path)?, date_cache_nanos(r.modified?)?, r.date.unwrap_or(DATE_CACHE_NO_DATE)))
    }).collect();
    body.sort_unstable();
    let mut bytes = Vec::with_capacity(DATE_CACHE_HEADER + body.len() * DATE_CACHE_ROW);
    for (hash, modified, date) in &body {
        bytes.extend_from_slice(&hash.to_le_bytes());
        bytes.extend_from_slice(&modified.to_le_bytes());
        bytes.extend_from_slice(&date.to_le_bytes());
    }
    let checksum = fnv1a64(&bytes);
    let mut out = Vec::with_capacity(DATE_CACHE_HEADER + bytes.len());
    out.extend_from_slice(DATE_CACHE_MAGIC);
    out.extend_from_slice(&DATE_CACHE_VERSION.to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&checksum.to_le_bytes());
    out.extend_from_slice(&bytes);
    out
}

/// The rows of a valid file, sorted by hash.
struct DateCacheRows(Vec<(u64, i64, i64)>);

impl DateCacheRows {
    /// The row for this file name at exactly this modified time. `Some(None)` is "read, no date". A
    /// hash collision would also need an identical modified time, and could only misplace one photo.
    fn date_of(&self, path: &Path, modified: std::time::SystemTime) -> Option<Option<i64>> {
        let (hash, nanos) = (date_cache_name_hash(path)?, date_cache_nanos(modified)?);
        let first = self.0.partition_point(|r| r.0 < hash);
        self.0[first..].iter().take_while(|r| r.0 == hash).find(|r| r.1 == nanos)
            .map(|r| (r.2 != DATE_CACHE_NO_DATE).then_some(r.2))
    }
}

/// All of length, magic, version and checksum must hold. Otherwise the file counts as no rows, and it
/// is rewritten after the read. A version 1 file's "no date" rows are dropped here, so those photos
/// count as not read (see the format note above).
fn decode_date_cache(bytes: &[u8]) -> Option<DateCacheRows> {
    let header = bytes.get(..DATE_CACHE_HEADER)?;
    let u32_at = |at: usize| Some(u32::from_le_bytes(header.get(at..at + 4)?.try_into().ok()?));
    if &header[..DATE_CACHE_MAGIC.len()] != DATE_CACHE_MAGIC {
        return None;
    }
    let version = u32_at(16)?;
    if version != DATE_CACHE_VERSION && version != DATE_CACHE_VERSION_1 {
        return None;
    }
    let count = u32_at(20)? as usize;
    let body = &bytes[DATE_CACHE_HEADER..];
    if body.len() != count.checked_mul(DATE_CACHE_ROW)? || u64::from_le_bytes(header[24..32].try_into().ok()?) != fnv1a64(body) {
        return None;
    }
    let field = |row: &[u8], at: usize| -> [u8; 8] { row[at..at + 8].try_into().expect("eight bytes") };
    // Dropping rows keeps the order, so the rows stay sorted by hash for `date_of`.
    Some(DateCacheRows(body.chunks_exact(DATE_CACHE_ROW).map(|row| {
        (u64::from_le_bytes(field(row, 0)), i64::from_le_bytes(field(row, 8)), i64::from_le_bytes(field(row, 16)))
    }).filter(|row| version != DATE_CACHE_VERSION_1 || row.2 != DATE_CACHE_NO_DATE).collect()))
}

/// Worker only. Classified first, so a cloud-only file is never opened. Retain the version
/// for the Date taken writer: ordinary legacy files stay v2, shared v3 files stay v3.
fn load_date_cache_bytes_with(dir: &Path, is_cloud: impl Fn(&std::fs::Metadata) -> bool) -> Option<Vec<u8>> {
    use std::io::Read;
    if classify_date_cache_with(dir, is_cloud) != DateCacheState::Ours {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(dir.join(DATE_CACHE_NAME)).ok()?.take(date_cache_format::MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// Date taken lists this folder only. Keep the legacy lookup shape, selecting just v3's direct
/// children; decode_date_cache remains the v1/v2 primitive used by the shared codec.
fn load_date_cache_with(dir: &Path, is_cloud: impl Fn(&std::fs::Metadata) -> bool) -> Option<DateCacheRows> {
    let cache = date_cache_format::decode(&load_date_cache_bytes_with(dir, is_cloud)?)?;
    let own_folder = fnv1a64(b"");
    Some(DateCacheRows(cache.rows.into_iter().filter(|r| r.folder == own_folder)
        .map(|r| (r.key, r.modified, r.date.unwrap_or(DATE_CACHE_NO_DATE))).collect()))
}

fn load_date_cache(dir: &Path) -> Option<DateCacheRows> {
    load_date_cache_with(dir, falcon_decode::metadata_is_cloud_placeholder)
}

/// The writer's arm for a cache write. The same classifier guards it, because `write_atomic` renames
/// over its target, so someone else's `falcon.cache` is never overwritten. A failure is a log line
/// with no folder name, never a notice: a folder Falcon can't write to just reads again next session.
fn write_date_cache_with(dir: &Path, data: &[u8], is_cloud: impl Fn(&std::fs::Metadata) -> bool, write: impl FnOnce(&Path, &[u8]) -> std::io::Result<()>) -> bool {
    if classify_date_cache_with(dir, is_cloud) == DateCacheState::LeaveAlone {
        log_event("date read: left a falcon.cache that isn't Falcon's own, or is only in the cloud, alone");
        return false;
    }
    let written = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| write(&dir.join(DATE_CACHE_NAME), data)))
        .unwrap_or_else(|_| Err(std::io::Error::other("cache write panicked")));
    if let Err(e) = &written {
        log_event(&format!("date read: couldn't write falcon.cache ({})", e.kind()));
    }
    written.is_ok()
}

fn write_date_cache(dir: &Path, data: &[u8]) -> bool {
    write_date_cache_with(dir, data, falcon_decode::metadata_is_cloud_placeholder, write_atomic)
}

/// Raw write submission retained for the existing safety/FIFO fixtures. The live Date taken
/// pass submits its merge request through date_cache_taken instead.
/// Refused while the folder's removal is pending or Falcon is closing, under the lock the removals are
/// sent under, so a write can't land after the removal it would undo. Returns whether it was sent.
#[cfg(test)]
fn send_date_cache_write(dir: &Path, data: Vec<u8>) -> bool {
    let pending = DATE_CACHE_PENDING.lock().unwrap_or_else(|e| e.into_inner());
    if pending.refuses_write(dir) {
        log_event("date read: falcon.cache not written, its removal is pending or Falcon is closing");
        return false;
    }
    let msg = WriteMsg::DateCacheWrite { dir: dir.to_path_buf(), data };
    match WRITER.get() {
        Some(h) => {
            if let Err(std::sync::mpsc::SendError(WriteMsg::DateCacheWrite { dir, data })) = h.tx.send(msg) {
                write_date_cache(&dir, &data);
            }
        }
        None => {
            let WriteMsg::DateCacheWrite { dir, data } = msg else { unreachable!() };
            write_date_cache(&dir, &data);
        }
    }
    true
}

// ─── Date taken sort: removing `falcon.cache` ──────────────────────────────────────────────────
// Owner: "yes delete it after 20 seconds or when the user closes Falcon", and "it is the cache not any
// real photos". THE HARD RULE: the only thing ever deleted here is Falcon's own `falcon.cache`, never a
// photo or any other file. There is one delete door, and it can't be pointed at anything else.

/// THE ONE DELETE DOOR. It takes a folder, never a file, and joins the constant name. No listing, no
/// pattern, no name from a caller. Only Falcon's own file gets past the classifier: anything else, or
/// any doubt, stays. A failure is one log line, with no notice and no retry.
fn remove_own_date_cache_with(dir: &Path, is_cloud: impl Fn(&std::fs::Metadata) -> bool) -> bool {
    if classify_date_cache_with(dir, is_cloud) != DateCacheState::Ours {
        return false;
    }
    match std::fs::remove_file(dir.join(DATE_CACHE_NAME)) {
        Ok(()) => true,
        Err(e) => {
            log_event(&format!("date read: couldn't remove falcon.cache ({})", e.kind()));
            false
        }
    }
}

fn remove_own_date_cache(dir: &Path) -> bool {
    remove_own_date_cache_with(dir, falcon_decode::metadata_is_cloud_placeholder)
}

/// Owner: going back to the default order removes the file 20 seconds later, so a slip of the menu
/// costs nothing.
const DATE_CACHE_REMOVAL_DELAY: Duration = Duration::from_secs(20);

/// PURE: only the default order removes the file: a person moving to Rating and back to Date taken
/// should stay instant. Keyed on the pick, never on "opened in Name order", because Name can appear
/// without the person asking (list eviction, the setting at 0, an unreadable review file).
/// This chooses the request only; the writer checks the current tree flag before its delete door.
pub(crate) fn date_cache_removal_wanted(method: SortMethod, desc: bool) -> bool {
    method == SortMethod::Name && !desc
}

/// Folders waiting for their removal. Memory only, and never cleared by a folder change, so it fires
/// even after the person has moved on. A crash loses it and leaves the file, numbers only and reusable.
#[derive(Default)]
struct DateCachePending {
    due: HashMap<PathBuf, Instant>,
    closing: bool,
}

impl DateCachePending {
    fn schedule(&mut self, dir: &Path, now: Instant) {
        self.due.insert(dir.to_path_buf(), now + DATE_CACHE_REMOVAL_DELAY);
    }

    fn cancel(&mut self, dir: &Path) {
        self.due.remove(dir);
    }

    /// Each folder comes out once.
    fn take_due(&mut self, now: Instant) -> Vec<PathBuf> {
        let ready: Vec<PathBuf> = self.due.iter().filter(|(_, at)| **at <= now).map(|(d, _)| d.clone()).collect();
        for d in &ready {
            self.due.remove(d);
        }
        ready
    }

    fn refuses_write(&self, dir: &Path) -> bool {
        self.closing || self.due.contains_key(dir)
    }

    /// Falcon is closing: everything still waiting goes now, and no more cache writes.
    fn close(&mut self) -> Vec<PathBuf> {
        self.closing = true;
        self.due.drain().map(|(d, _)| d).collect()
    }
}

static DATE_CACHE_PENDING: std::sync::LazyLock<Mutex<DateCachePending>> = std::sync::LazyLock::new(|| Mutex::new(DateCachePending::default()));

pub(crate) fn schedule_date_cache_removal(dir: &Path) {
    DATE_CACHE_PENDING.lock().unwrap_or_else(|e| e.into_inner()).schedule(dir, Instant::now());
}

pub(crate) fn cancel_date_cache_removal(dir: &Path) {
    DATE_CACHE_PENDING.lock().unwrap_or_else(|e| e.into_inner()).cancel(dir);
}

fn send_date_cache_removals(dirs: Vec<PathBuf>) {
    send_date_cache_removals_to(dirs, None);
}

/// A Library merge already on the writer FIFO puts its removals immediately after its successful
/// writes, before the next request can rewrite a source. Both routes reach the same removal arm.
fn send_date_cache_removals_to(dirs: Vec<PathBuf>, followups: Option<&mut std::collections::VecDeque<WriteMsg>>) {
    send_date_cache_removals_kind(dirs, followups, false);
}

/// Name/close requests preserve tree files; successful Library merges may remove their sources.
/// Selection runs on the FIFO immediately before the unchanged delete door, not at the UI pick.
fn send_date_cache_removals_kind(dirs: Vec<PathBuf>, mut followups: Option<&mut std::collections::VecDeque<WriteMsg>>, preserve_tree: bool) {
    for dir in dirs {
        let msg = WriteMsg::DateCacheRemove { dir, preserve_tree };
        if let Some(queue) = followups.as_mut() { queue.push_back(msg); continue; }
        match WRITER.get() {
            Some(h) => {
                if let Err(std::sync::mpsc::SendError(WriteMsg::DateCacheRemove { dir, preserve_tree })) = h.tx.send(msg) {
                    if !preserve_tree || date_cache_taken::removal_wanted(&dir) { remove_own_date_cache(&dir); }
                }
            }
            None => {
                let WriteMsg::DateCacheRemove { dir, preserve_tree } = msg else { unreachable!() };
                if !preserve_tree || date_cache_taken::removal_wanted(&dir) { remove_own_date_cache(&dir); }
            }
        }
    }
}

/// The tick's check, each tick. The writer thread does the removal, after any write queued before it.
pub(crate) fn send_due_date_cache_removals(now: Instant) {
    let mut pending = DATE_CACHE_PENDING.lock().unwrap_or_else(|e| e.into_inner());
    if !pending.due.is_empty() {
        send_date_cache_removals_kind(pending.take_due(now), None, true);
    }
}

/// `ShutdownStep::RemoveDateCaches`: no tick runs here (on the Mac's system quit the tick is already
/// stopped), and the writer barrier that follows makes the removals happen before the process exits.
pub(crate) fn close_date_cache_removals() {
    let mut pending = DATE_CACHE_PENDING.lock().unwrap_or_else(|e| e.into_inner());
    let remaining = pending.close();
    send_date_cache_removals_kind(remaining, None, true);
}

#[path = "process_life.rs"]
mod process_life;
pub(crate) use process_life::*;

#[path = "durable_writer.rs"]
mod durable_writer;
pub(crate) use durable_writer::*;

struct WriterHandle {
    tx: std::sync::mpsc::Sender<WriteMsg>,
    fails: Arc<Mutex<Vec<String>>>, // write give-ups the tick drains into the events centre
}
static WRITER: std::sync::OnceLock<WriterHandle> = std::sync::OnceLock::new();

#[path = "decode_stats.rs"]
mod decode_stats;
pub(crate) use decode_stats::*;

#[path = "fast_prefetch.rs"]
mod fast_prefetch;
pub(crate) use fast_prefetch::*;

#[path = "power_modes.rs"]
mod power_modes;
pub(crate) use power_modes::*;

#[path = "publish_gate.rs"]
mod publish_gate;
pub(crate) use publish_gate::*;

#[path = "review_file.rs"]
mod review_file;
pub(crate) use review_file::*;

#[path = "selection_bulk.rs"]
mod selection_bulk;
pub(crate) use selection_bulk::*;

#[path = "file_transfer.rs"]
mod file_transfer;
pub(crate) use file_transfer::*;

#[path = "delete_bin.rs"]
mod delete_bin;
pub(crate) use delete_bin::*;

#[path = "undo_history.rs"]
mod undo_history;
pub(crate) use undo_history::*;

#[path = "display_colour_detect.rs"]
mod display_colour_detect;
pub(crate) use display_colour_detect::*;

#[cfg(target_os = "macos")]
#[path = "mac_window.rs"]
mod mac_window;
#[cfg(target_os = "macos")]
pub(crate) use mac_window::*;

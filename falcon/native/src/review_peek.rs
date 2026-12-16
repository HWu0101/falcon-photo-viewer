//! Read saved review state without migration, warnings, logging or writer bookkeeping.
//! The Library thumbnail and photo-opening workers use this without starting a writable visit.

use crate::support::{
    self, FolderAttrs, Sel, SelectionFile, LEGACY_SELECTION_FILE, SELECTION_FILE,
    SELECTION_MAX_BYTES,
};
use std::{
    collections::BTreeMap,
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read},
    path::Path,
    sync::Arc,
    time::SystemTime,
};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ReviewSnapshot {
    pub(crate) photos: BTreeMap<String, Sel>,
    pub(crate) rotations: BTreeMap<String, u8>,
    pub(crate) attrs: FolderAttrs,
}

impl From<SelectionFile> for ReviewSnapshot {
    fn from(f: SelectionFile) -> Self {
        Self {
            photos: f.photos,
            rotations: f.rotations,
            attrs: FolderAttrs {
                sort: f.sort,
                resume_shot: f.resume_shot,
                panel_min: support::pack_panel_min(f.info_min, f.raw_min, f.info_view),
            },
        }
    }
}

/// Validate the writer's actual disk target before giving priority to newer in-process bytes.
/// A display peek may use an old file when the new one is damaged. An edit must refuse that
/// case: the writer would replace the damaged new file. Nothing is converted or set aside.
pub(crate) fn writable_peek(dir: &Path) -> Result<ReviewPeek, PeekWhy> {
    let was_pending = support::unsaved_review_bytes(dir).is_some();
    let disk = writable_disk_peek(dir)?;
    if let Some(bytes) = support::unsaved_review_bytes(dir) {
        if bytes.len() > SELECTION_MAX_BYTES as usize { return Err(PeekWhy::TooLarge); }
        let snapshot = support::parse_selection(&bytes).map_err(|_| PeekWhy::Damaged)?.into();
        return Ok(ReviewPeek::Known { snapshot, source: ReviewSource::Ledger, stamp: None });
    }
    // A pending save finished during the read. Read its actual replacement (and any
    // intervening external changes) instead of using bytes from the old file handle.
    if was_pending { writable_disk_peek(dir) } else { Ok(disk) }
}

pub(crate) fn writable_disk_peek(dir: &Path) -> Result<ReviewPeek, PeekWhy> {
    let (new, old) = pair(dir)?;
    let read = |meta, name, source| read_one(&dir.join(name), meta, source,
        &falcon_decode::metadata_is_cloud_placeholder, &open_local);
    let disk = match (new.as_ref(), old.as_ref()) {
        (Some(n), _) if n.len() > 0 || falcon_decode::metadata_is_cloud_placeholder(n) =>
            read(n, SELECTION_FILE, ReviewSource::New),
        (_, Some(o)) => read(o, LEGACY_SELECTION_FILE, ReviewSource::Legacy),
        _ => ReviewPeek::Absent,
    };
    if let ReviewPeek::Unknown(why) = disk { return Err(why); }
    Ok(disk)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FileStamp {
    pub(crate) len: u64,
    pub(crate) modified: SystemTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReviewSource {
    Ledger,
    New,
    Legacy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PeekWhy {
    NotSafeDir,
    NotRegular,
    CloudOnly,
    TooLarge,
    Damaged,
    ReadError,
    Ambiguous,
}

#[derive(Debug, PartialEq)]
pub(crate) enum ReviewPeek {
    Absent,
    Unknown(PeekWhy),
    Known {
        snapshot: ReviewSnapshot,
        source: ReviewSource,
        stamp: Option<FileStamp>,
    },
}

#[cfg(test)]
thread_local! { pub(crate) static DIRECT_PEEKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

pub(crate) fn review_peek(dir: &Path) -> ReviewPeek {
    #[cfg(test)]
    DIRECT_PEEKS.with(|count| count.set(count.get() + 1));
    review_peek_with(
        dir,
        falcon_decode::metadata_is_cloud_placeholder,
        support::unsaved_review_bytes,
    )
}

pub(crate) fn review_peek_with(
    dir: &Path,
    is_cloud: impl Fn(&Metadata) -> bool,
    unsaved: impl Fn(&Path) -> Option<Arc<[u8]>>,
) -> ReviewPeek {
    peek_with_open(dir, is_cloud, unsaved, open_local)
}

fn file_meta(path: &Path, stat: &impl Fn(&Path) -> io::Result<Metadata>) -> Result<Option<Metadata>, PeekWhy> {
    match stat(path) {
        Ok(m) if m.is_file() && !m.file_type().is_symlink() => Ok(Some(m)),
        Ok(_) => Err(PeekWhy::NotRegular),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(PeekWhy::ReadError),
    }
}

fn pair(dir: &Path) -> Result<(Option<Metadata>, Option<Metadata>), PeekWhy> {
    pair_with(dir, &|p| fs::symlink_metadata(p), &falcon_decode::metadata_is_cloud_placeholder)
}

/// The folder's own metadata first (a real folder, not a link, not cloud-only), and only then the metadata of its two
/// review file names. `stat` reads a path's own metadata (the rows count what is asked).
fn pair_with(
    dir: &Path,
    stat: &impl Fn(&Path) -> io::Result<Metadata>,
    is_cloud: &impl Fn(&Metadata) -> bool,
) -> Result<(Option<Metadata>, Option<Metadata>), PeekWhy> {
    let parent = stat(dir).map_err(|_| PeekWhy::NotSafeDir)?;
    if !parent.is_dir() || parent.file_type().is_symlink() {
        return Err(PeekWhy::NotSafeDir);
    }
    if is_cloud(&parent) {
        return Err(PeekWhy::CloudOnly);
    }
    Ok((
        file_meta(&dir.join(SELECTION_FILE), stat)?,
        file_meta(&dir.join(LEGACY_SELECTION_FILE), stat)?,
    ))
}

/// THE LIBRARY'S ORDER READ OF A FOLDER (`roll_open::read_order`'s worker, on a thread that refuses the Mac's dataless
/// files): whether the folder has review data, and, when `read`, the sort its review state keeps. The verdict comes
/// from the guarded metadata path ([`pair_with`]): the folder itself before either review file's name is asked. Then,
/// as [`review_peek`] chooses: bytes still queued for the folder, else its file. A review file the choice would need
/// that is cloud-only is not readable now, as a folder that cannot be read: `Err`, and nothing is opened. A local file
/// that is damaged keeps no sort.
pub(crate) fn order_peek(dir: &Path, read: bool) -> Result<(bool, Option<String>), PeekWhy> {
    order_peek_with(
        dir,
        read,
        &|p| fs::symlink_metadata(p),
        &falcon_decode::metadata_is_cloud_placeholder,
        &support::unsaved_review_bytes,
        &open_local,
    )
}

fn order_peek_with<R: Read>(
    dir: &Path,
    read: bool,
    stat: &impl Fn(&Path) -> io::Result<Metadata>,
    is_cloud: &impl Fn(&Metadata) -> bool,
    unsaved: &impl Fn(&Path) -> Option<Arc<[u8]>>,
    open: &impl Fn(&Path) -> io::Result<R>,
) -> Result<(bool, Option<String>), PeekWhy> {
    let (new, old) = pair_with(dir, stat, is_cloud)?;
    let journal = new.is_some() || old.is_some();
    if !read {
        return Ok((journal, None));
    }
    if let Some(bytes) = unsaved(dir) {
        // As `review_peek`: queued bytes over the bound give nothing; bytes that do not parse fall through to the disk.
        if bytes.len() > SELECTION_MAX_BYTES as usize {
            return Ok((journal, None));
        }
        if let Ok(f) = support::parse_selection(&bytes) {
            return Ok((journal, ReviewSnapshot::from(f).attrs.sort));
        }
    }
    match choose(dir, &new, &old, is_cloud, open) {
        ReviewPeek::Known { snapshot, .. } => Ok((journal, snapshot.attrs.sort)),
        ReviewPeek::Unknown(PeekWhy::CloudOnly | PeekWhy::Ambiguous) => Err(PeekWhy::CloudOnly),
        _ => Ok((journal, None)),
    }
}

fn stamp(m: &Metadata) -> Result<FileStamp, PeekWhy> {
    Ok(FileStamp {
        len: m.len(),
        modified: m.modified().map_err(|_| PeekWhy::ReadError)?,
    })
}

pub(crate) fn written_stamp(target: &Path, temp: &Path) -> Option<CountStamp> {
    let source = if target.ends_with(SELECTION_FILE) { ReviewSource::New } else { ReviewSource::Legacy };
    Some(CountStamp::File(source, stamp(&fs::metadata(temp).ok()?).ok()?))
}

/// A zero-length target on return may be in the middle of an outside write.
/// Only missing names prove the folder has no review file.
pub(crate) fn return_stamp(dir: &Path) -> Result<CountStamp, PeekWhy> {
    let (new, old) = pair(dir)?;
    let (source, meta) = match (new, old) {
        (None, None) => return Ok(CountStamp::Absent),
        (Some(n), _) if n.len() != 0 => (ReviewSource::New, n),
        (None, Some(o)) if o.len() != 0 => (ReviewSource::Legacy, o),
        _ => return Err(PeekWhy::Damaged),
    };
    if falcon_decode::metadata_is_cloud_placeholder(&meta) { return Err(PeekWhy::CloudOnly); }
    Ok(CountStamp::File(source, stamp(&meta)?))
}

/// Metadata-only fast path. None means UNVERIFIED, never proof that a file is absent/unchanged.
/// In particular, two nonempty names need parsing to choose the winner. The session must peek
/// again (or use the normal open) when this returns None; never adopt on `None == None`.
#[cfg(test)]
pub(crate) fn review_stamp(dir: &Path) -> Option<FileStamp> {
    if dir.as_os_str().is_empty() {
        return None;
    }
    let (new, old) = pair(dir).ok()?;
    let m = match (&new, &old) {
        (Some(n), Some(o)) if n.len() == 0 => o,
        (Some(_), Some(_)) => return None,
        (Some(n), None) => n,
        (None, Some(o)) => o,
        (None, None) => return None,
    };
    if m.len() == 0
        || m.len() > SELECTION_MAX_BYTES
        || falcon_decode::metadata_is_cloud_placeholder(m)
    {
        return None;
    }
    stamp(m).ok()
}

/// The absence or single local review file that supplied an accepted page. A ledger
/// or unreadable result always needs the ordinary reader on return.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CountStamp {
    Absent,
    File(ReviewSource, FileStamp),
}

impl ReviewPeek {
    pub(crate) fn count_stamp(&self) -> Option<CountStamp> {
        match self {
            Self::Absent => Some(CountStamp::Absent),
            Self::Known { source, stamp: Some(stamp), .. } => Some(CountStamp::File(*source, *stamp)),
            _ => None,
        }
    }
}

/// Metadata only. Two competing nonempty review files must be resolved by parsing.
pub(crate) fn count_stamp(dir: &Path) -> Option<CountStamp> {
    let (new, old) = pair(dir).ok()?;
    let source = match (&new, &old) {
        (None, None) => return Some(CountStamp::Absent),
        (None, Some(m)) => (ReviewSource::Legacy, m),
        (Some(m), None) => (ReviewSource::New, m),
        (Some(n), Some(m)) if n.len() == 0 && !falcon_decode::metadata_is_cloud_placeholder(n) => (ReviewSource::Legacy, m),
        _ => return None,
    };
    if falcon_decode::metadata_is_cloud_placeholder(source.1) { return None; }
    if source.1.len() == 0 { return Some(CountStamp::Absent); }
    Some(CountStamp::File(source.0, stamp(source.1).ok()?))
}

pub(crate) fn open_local(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Open the reparse point itself, not its destination, if replaced since the stat.
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let f = options.open(path)?;
    let m = f.metadata()?;
    if !m.is_file() || m.file_type().is_symlink() || falcon_decode::metadata_is_cloud_placeholder(&m) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular review file",
        ));
    }
    Ok(f)
}

/// Bounds the input buffer even when a file grows after its metadata was read.
fn bounded_bytes(reader: impl Read) -> Result<Vec<u8>, PeekWhy> {
    let limit = SELECTION_MAX_BYTES as usize + 1;
    let mut reader = reader.take(limit as u64);
    let mut bytes = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let n = reader.read(&mut chunk).map_err(|_| PeekWhy::ReadError)?;
        if n == 0 {
            break;
        }
        let required = bytes.len() + n;
        if required > bytes.capacity() {
            let capacity = required.max(bytes.capacity().saturating_mul(2)).min(limit);
            bytes.reserve_exact(capacity - bytes.len());
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
    if bytes.len() > SELECTION_MAX_BYTES as usize {
        Err(PeekWhy::TooLarge)
    } else {
        Ok(bytes)
    }
}

fn read_one<R: Read>(
    path: &Path,
    meta: &Metadata,
    source: ReviewSource,
    is_cloud: &impl Fn(&Metadata) -> bool,
    open: &impl Fn(&Path) -> io::Result<R>,
) -> ReviewPeek {
    // Cloud refusal precedes even the empty-file case and, crucially, the open.
    if is_cloud(meta) {
        return ReviewPeek::Unknown(PeekWhy::CloudOnly);
    }
    if meta.len() == 0 {
        return ReviewPeek::Absent;
    }
    if meta.len() > SELECTION_MAX_BYTES {
        return ReviewPeek::Unknown(PeekWhy::TooLarge);
    }
    let result = (|| {
        let stamp = stamp(meta)?;
        let bytes = bounded_bytes(open(path).map_err(|_| PeekWhy::ReadError)?)?;
        if bytes.is_empty() {
            return Ok(ReviewPeek::Absent);
        }
        // The on-disk door validates UTF-8 before parsing; queued bytes use the parser directly.
        std::str::from_utf8(&bytes).map_err(|_| PeekWhy::Damaged)?;
        let snapshot = support::parse_selection(&bytes)
            .map_err(|_| PeekWhy::Damaged)?
            .into();
        Ok(ReviewPeek::Known {
            snapshot,
            source,
            stamp: Some(stamp),
        })
    })();
    result.unwrap_or_else(ReviewPeek::Unknown)
}

fn peek_with_open<R: Read>(
    dir: &Path,
    is_cloud: impl Fn(&Metadata) -> bool,
    unsaved: impl Fn(&Path) -> Option<Arc<[u8]>>,
    open: impl Fn(&Path) -> io::Result<R>,
) -> ReviewPeek {
    if dir.as_os_str().is_empty() {
        return ReviewPeek::Absent;
    }
    if let Some(bytes) = unsaved(dir) {
        // The writer's bytes are already in memory. Do not parse an oversized injected record.
        if bytes.len() > SELECTION_MAX_BYTES as usize {
            return ReviewPeek::Unknown(PeekWhy::TooLarge);
        }
        if let Ok(f) = support::parse_selection(&bytes) {
            return ReviewPeek::Known {
                snapshot: f.into(),
                source: ReviewSource::Ledger,
                stamp: None,
            };
        }
    }
    let (new, old) = match pair(dir) {
        Ok(p) => p,
        Err(e) => return ReviewPeek::Unknown(e),
    };
    choose(dir, &new, &old, &is_cloud, &open)
}

/// Which of the folder's two review files gives its state, from their metadata (`pair`), and that file read.
fn choose<R: Read>(
    dir: &Path,
    new: &Option<Metadata>,
    old: &Option<Metadata>,
    is_cloud: &impl Fn(&Metadata) -> bool,
    open: &impl Fn(&Path) -> io::Result<R>,
) -> ReviewPeek {
    let read = |m, name, source| read_one(&dir.join(name), m, source, is_cloud, open);
    match (new, old) {
        (None, None) => ReviewPeek::Absent,
        (Some(n), None) => read(n, SELECTION_FILE, ReviewSource::New),
        (None, Some(o)) => read(o, LEGACY_SELECTION_FILE, ReviewSource::Legacy),
        (Some(n), Some(o)) if n.len() == 0 => read(o, LEGACY_SELECTION_FILE, ReviewSource::Legacy),
        (Some(n), Some(o)) => {
            let new = read(n, SELECTION_FILE, ReviewSource::New);
            // A valid new file wins whether the legacy bytes are identical or different.
            // No need to open the legacy file (which could be cloud-only) to decide that.
            if matches!(new, ReviewPeek::Known { .. }) {
                return new;
            }
            if new == ReviewPeek::Unknown(PeekWhy::CloudOnly) {
                return ReviewPeek::Unknown(PeekWhy::Ambiguous);
            }
            let old = read(o, LEGACY_SELECTION_FILE, ReviewSource::Legacy);
            if matches!(old, ReviewPeek::Known { .. }) {
                return old;
            }
            if old == ReviewPeek::Unknown(PeekWhy::CloudOnly) {
                return ReviewPeek::Unknown(PeekWhy::Ambiguous);
            }
            new
        }
    }
}

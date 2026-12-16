//! What the disk is asked about folders: a folder's own listing, the folders inside a folder, one exact entry.
//!
//! THE FOLDERS INSIDE A FOLDER ([`list_children`], [`children`]; the lag round, 1 December 2026). Their names come
//! from ONE listing of the parent (or, where that is less, from one exact lookup a folder: [`by_name`]). What a row
//! needs beyond its name (may the folder be listed; is it an export folder) is asked of the folder itself the first
//! time: four questions ([`ask`]). After that the folder is asked ONE question, its own entry ([`Seen`]), and the
//! kept answers are used again while that entry says nothing changed. Before, every answer asked four or five
//! questions of every folder, every time (1000 folders: 4008 the first time and 5007 the second; now 4008 and 1004).
//!
//! - WHY ONE QUESTION AND NOT NONE: the parent's listing also gives each folder a time, but on NTFS that time is a
//!   copy the file system brings up to date late (measured: a file made inside a folder does not move the time the
//!   parent's listing shows until a handle to the folder has been closed). Only the folder's own entry is true now.
//! - ONLY A SETTLED ANSWER IS USED AGAIN: the folder could be listed, and its time was at least [`SETTLED`] old when
//!   it was asked (a change in the same tick of a coarse clock would leave the time as it was). A folder that could
//!   not be listed is asked everything again every time, as before.
//! - THE EXPORT RECORD is taken from the kept answer only where a folder's time moves when a file is made in it
//!   ([`keeps_folder_times`]: NTFS, ReFS, APFS, HFS+). Elsewhere (FAT and exFAT cards leave a folder's time alone)
//!   it is asked every time: two questions a folder.
//! - NOTHING NEW IS ASKED OF A CLOUD FOLDER OR A LINK: one that the listing shows as either is named from its entry
//!   and never asked, as before; a kept answer is only ever of a folder that could be listed.
use super::{keep, stats, Folder, Own, ProbeResult, Purpose};
use falcon_decode::{
    dir_class::{classify_dir, tags_after_listing, ClassContext, DirKind, Platform, Tags},
    walk::{DiskLister, Lister},
    FolderCatalogue, SubDir,
};
use std::sync::Arc;
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// The directory enumerations made by the workers of the queue this thread works for (`turn::Tally`).
#[cfg(test)]
pub(super) static LISTINGS: super::turn::Counter = super::turn::Counter(|tally| &tally.listings);

/// One enumeration of a directory is about to be made.
fn enumerating() {
    #[cfg(test)]
    LISTINGS.add();
    stats::listing();
    stats::asked();
}

pub(super) fn read_catalogue(path: &Path, cancelled: &impl Fn() -> bool) -> io::Result<FolderCatalogue> {
    enumerating();
    FolderCatalogue::read(path, cancelled)
}

pub(super) fn label(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

pub(super) fn local_dir(path: &Path) -> io::Result<fs::Metadata> {
    stats::asked();
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || meta.is_symlink() || falcon_decode::metadata_is_cloud_placeholder(&meta) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(meta)
}

// Probe from the root down. A metadata lookup *inside* a dataless directory can itself
// require that directory's contents. Never reach below the first unavailable component.
pub(super) fn local_path(path: &Path) -> io::Result<fs::Metadata> {
    let ancestors: Vec<_> = path.ancestors().skip(1).collect();
    for ancestor in ancestors.into_iter().rev() {
        // Preserve an already chosen spelling (including macOS's /var alias). Only the final
        // entry is itself being offered for a listing. Its links remain named but unexpanded.
        stats::asked();
        let meta = fs::metadata(ancestor)?;
        if !meta.is_dir() || falcon_decode::metadata_is_cloud_placeholder(&meta) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    local_dir(path)
}

/// A folder's time has to be this old when the folder is asked for its answers to be used again: the coarsest clock
/// a file system here keeps a folder's time on (FAT's two seconds), as the walk's own stamp rule
/// (`falcon_decode::walk::Lister::listing_stamp`).
const SETTLED: Duration = Duration::from_secs(2);

/// What a folder's own entry said when its answers were learned, asked of the folder itself ([`local_dir`]). A file
/// made or removed in the folder moves `modified`; a cloud attribute and a permission are in `attributes` (Unix:
/// the mode, and `changed` moves with either); another folder under the same name has another `identity`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Seen {
    modified: SystemTime,
    /// Windows: when it was made. Unix: the device and the file's number.
    identity: (u64, u64),
    /// Windows: the attributes. Unix: the mode; macOS: and the flags.
    attributes: (u32, u32),
    /// Unix: when the entry itself last changed.
    changed: (i64, i64),
}

impl Seen {
    fn of(meta: &fs::Metadata) -> Option<Self> {
        let modified = meta.modified().ok()?;
        #[cfg(windows)]
        let (identity, attributes, changed) = {
            use std::os::windows::fs::MetadataExt;
            ((meta.creation_time(), 0), (meta.file_attributes(), 0), (0, 0))
        };
        #[cfg(unix)]
        let (identity, attributes, changed) = {
            use std::os::unix::fs::MetadataExt;
            #[cfg(target_os = "macos")]
            let flags = std::os::macos::fs::MetadataExt::st_flags(meta);
            #[cfg(not(target_os = "macos"))]
            let flags = 0;
            ((meta.dev(), meta.ino()), (meta.mode(), flags), (meta.ctime(), meta.ctime_nsec()))
        };
        #[cfg(not(any(windows, unix)))]
        let (identity, attributes, changed) = ((0, 0), (0, 0), (0, 0));
        Some(Self { modified, identity, attributes, changed })
    }
}

/// Whether the folder holds an export record: one question of a folder that may be listed, never the record's bytes.
fn has_export_record(folder: &Path) -> bool {
    stats::asked();
    fs::symlink_metadata(folder.join(crate::support::EXPORT_MANIFEST_FILE)).is_ok_and(|meta| meta.is_file())
}

fn own(tags: Tags, export_record: bool) -> Own {
    let tags = tags_after_listing(tags, export_record);
    if tags.contains(Tags::PICKS) {
        Own::Picks
    } else if tags.contains(Tags::REJECTED) {
        Own::Rejected
    } else if tags.contains(Tags::EXPORT) {
        Own::Export
    } else {
        Own::Ordinary
    }
}

/// The folder's row, asked of the folder itself, and what its entry said when the answers may be used again.
///
/// `enter`: the folder may be asked at all (never one that can recall on access, never a link). `kept`: the row
/// its last settled answers made and what its entry said then. `keeps_times`: [`keeps_folder_times`] of its parent.
fn ask(
    path: PathBuf,
    tags: Tags,
    enter: bool,
    kept: Option<(&Seen, &Folder)>,
    keeps_times: &mut dyn FnMut() -> bool,
) -> (Folder, Option<Seen>) {
    let asked_at = SystemTime::now();
    // The folder's own entry: the one question a folder is always asked. Recall attributes are checked here,
    // before any directory handle is opened.
    let entry = if enter { local_dir(&path).ok() } else { None };
    let seen = entry.as_ref().and_then(Seen::of);
    if let (Some((then, kept)), Some(now)) = (kept, &seen) {
        if then == now {
            let folder = if keeps_times() {
                kept.clone()
            } else {
                // The folder's time would not show a new export record here: that one question is asked.
                Folder { own: own(tags, has_export_record(&path)), ..kept.clone() }
            };
            return (folder, seen);
        }
    }
    // Export has no reserved name. An exact marker metadata lookup needs no second enumeration
    // and never opens the manifest. Never even probe below a directory that can recall on access.
    let readable = entry.is_some() && can_open(&path);
    let own = own(tags, readable && has_export_record(&path));
    let settled = seen.filter(|seen| readable && asked_at.duration_since(seen.modified).is_ok_and(|age| age >= SETTLED));
    (Folder { name: label(&path), path, own, readable, cloud: false }, settled)
}

fn row(path: PathBuf, tags: Tags, enter: bool) -> Folder {
    ask(path, tags, enter, None, &mut || false).0
}

// A child can disclose its name and attributes in its parent while denying enumeration.
// Ask for listing permission without reading a single entry. A marker's ACL cannot answer
// that question. The caller has checked the folder's own entry ([`local_dir`]) for recall attributes.
fn can_open(path: &Path) -> bool {
    let mut options = fs::OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_LIST_DIRECTORY,
        };
        options.access_mode(FILE_LIST_DIRECTORY.0).custom_flags(
            (FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_NO_RECALL | FILE_FLAG_OPEN_REPARSE_POINT).0,
        );
    }
    #[cfg(not(windows))]
    options.read(true);
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW);
    }
    // The open, and the question to its handle.
    stats::asked();
    stats::asked();
    options
        .open(path)
        .and_then(|file| file.metadata())
        .is_ok_and(|m| m.is_dir() && !m.is_symlink() && !falcon_decode::metadata_is_cloud_placeholder(&m))
}

fn child(ctx: &ClassContext<'_>, entry: &SubDir) -> Folder {
    let class = classify_dir(entry, ctx);
    // This is a single directory, not a recursive walk across volumes. Links never supply
    // a listing; a directory with recall flags must not even supply a marker probe.
    let cloud = class.kind == DirKind::InTheCloud;
    let mut folder = row(ctx.parent.join(&entry.name), class.tags, !cloud && class.kind != DirKind::Link);
    folder.cloud = cloud;
    folder
}

fn context<'a>(parent: &'a Path, home: Option<&'a Path>) -> ClassContext<'a> {
    let root = DiskLister.root(parent);
    ClassContext {
        parent,
        home,
        platform: Platform::HERE,
        parent_dev: root.dev,
        parent_is_volume_root: root.volume_root,
        parent_tags: Tags::NONE,
        own_names: &[crate::support::PICKS_SUBFOLDER, "Rejected"],
    }
}

/// Recheck the directory immediately before a Library reveal lists its entries.
pub(crate) fn revealed_tags(path: &Path, parent_tags: Tags, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Tags> {
    local_path(path).ok()?;
    let parent = path.parent()?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut ctx = context(parent, home.as_deref());
    ctx.parent_tags = parent_tags;
    let entry = DiskLister.entry(parent, path.file_name()?, cancelled).ok()??;
    let class = classify_dir(&entry, &ctx);
    falcon_decode::dir_class::walk_enters(class).then_some(class.tags)
}

/// Whether a folder's time moves when a file is made in it, on the file system `folder` is on: NTFS and ReFS, APFS
/// and HFS+. One question a folder, asked once a session.
fn keeps_folder_times(folder: &Path) -> bool {
    static KNOWN: std::sync::Mutex<Option<HashMap<PathBuf, bool>>> = std::sync::Mutex::new(None);
    if let Some(known) = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|known| known.get(folder)) {
        return *known;
    }
    stats::asked();
    let keeps = file_system_keeps_folder_times(folder);
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(folder.to_owned(), keeps);
    keeps
}

#[cfg(windows)]
fn file_system_keeps_folder_times(folder: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::PCWSTR,
        Win32::Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW},
    };
    let mut path: Vec<u16> = folder.as_os_str().encode_wide().collect();
    if path.contains(&0) {
        return false;
    }
    path.push(0);
    let mut volume = [0u16; 512];
    let mut name = [0u16; 32];
    // SAFETY: both paths are NUL-terminated and every buffer lives until its call returns.
    let named = unsafe {
        GetVolumePathNameW(PCWSTR(path.as_ptr()), &mut volume).is_ok()
            && GetVolumeInformationW(PCWSTR(volume.as_ptr()), None, None, None, None, Some(&mut name)).is_ok()
    };
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    named && ["NTFS", "ReFS"].iter().any(|known| known.encode_utf16().eq(name[..end].iter().copied()))
}

#[cfg(target_os = "macos")]
fn file_system_keeps_folder_times(folder: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_bytes()) else { return false };
    let mut volume = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the path is NUL-terminated and `statfs` fills the whole struct when it answers 0.
    let volume = unsafe {
        if libc::statfs(path.as_ptr(), volume.as_mut_ptr()) != 0 {
            return false;
        }
        volume.assume_init()
    };
    let name: Vec<u8> = volume.f_fstypename.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    matches!(name.as_slice(), b"apfs" | b"hfs")
}

#[cfg(not(any(windows, target_os = "macos")))]
fn file_system_keeps_folder_times(_: &Path) -> bool {
    false
}

/// One of a folder's sub-folders, as the caller learned of it.
pub(super) enum Listed {
    /// From a listing of the parent. A Unix listing gives a name and a type; the entry itself is asked here.
    Sub(SubDir),
    /// From an exact lookup of the entry.
    Exact(SubDir),
    /// It was a sub-folder before and has no entry now: named, and not to be listed.
    Gone(PathBuf),
}

/// Whether a folder's sub-folders are looked up one by one by name instead of by one listing of the folder: when
/// they are few, or the folder holds many more photos than sub-folders (an event folder of 2000 photos and two
/// sub-folders is not read whole for the two). `photos`: the folder's own photos, when they were counted.
fn by_name(children: usize, photos: Option<usize>) -> bool {
    children <= 8 || photos.is_some_and(|photos| children * 4 <= photos)
}

/// The folders inside `parent` now (the module's top). `modified`: the parent's own time, from the lookup the
/// caller already made. `photos`: [`by_name`].
pub(super) fn list_children(
    parent: &Path,
    modified: Option<SystemTime>,
    photos: Option<usize>,
    keep: &keep::Keep,
    cancelled: &(impl Fn() -> bool + Sync),
) -> io::Result<Arc<[Folder]>> {
    // A change *inside* a child (an export record, hydration or access) need not change the parent's stamp, and
    // a parent with the stamp it had holds the folders it held: each is looked up without enumerating the parent.
    let known = keep
        .children(parent)
        .filter(|known| modified.is_some() && known.parent_modified == modified && by_name(known.rows.len(), photos));
    let listed = match known {
        Some(known) => {
            let mut listed = Vec::with_capacity(known.rows.len());
            for old in known.rows.iter() {
                if cancelled() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                stats::asked();
                let entry = old.path.file_name().and_then(|name| DiskLister.entry(parent, name, cancelled).ok().flatten());
                listed.push(entry.map_or_else(|| Listed::Gone(old.path.clone()), Listed::Exact));
            }
            listed
        }
        None => {
            enumerating();
            FolderCatalogue::read_subdirs(parent, cancelled)?.into_iter().map(Listed::Sub).collect()
        }
    };
    children(parent, modified, listed, keep, cancelled)
}

/// The rows of `listed`, in the order a person reads names, each from its kept answers when the folder's own entry
/// says nothing changed and asked otherwise ([`ask`]); what was learned is kept for the next time.
pub(super) fn children(
    parent: &Path,
    modified: Option<SystemTime>,
    listed: Vec<Listed>,
    keep: &keep::Keep,
    cancelled: &(impl Fn() -> bool + Sync),
) -> io::Result<Arc<[Folder]>> {
    let known = keep.children(parent);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let ctx = context(parent, home.as_deref());
    // Asked only when a kept answer can be used.
    let mut keeps_times = None;
    let mut rows = Vec::with_capacity(listed.len());
    let mut settled = Vec::new();
    for entry in listed {
        if cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let entry = match entry {
            Listed::Gone(path) => {
                rows.push(row(path, Tags::NONE, false));
                continue;
            }
            Listed::Exact(entry) => entry,
            // On Unix the listing has just d_type. The same exact lookup as the walk supplies macOS
            // dataless flags and the device before the folder is asked anything.
            #[cfg(unix)]
            Listed::Sub(named) => {
                stats::asked();
                match DiskLister.entry(parent, &named.name, cancelled) {
                    // Unix readdir cannot distinguish a link to a file from a link to a directory.
                    // A directory link gets a name but is never enumerated. A file link is not a folder.
                    Ok(Some(e)) if e.link && !fs::metadata(parent.join(&e.name)).is_ok_and(|m| m.is_dir()) => continue,
                    Ok(Some(entry)) => entry,
                    _ => {
                        rows.push(row(parent.join(&named.name), Tags::NONE, false));
                        continue;
                    }
                }
            }
            #[cfg(not(unix))]
            Listed::Sub(entry) => entry,
        };
        let class = classify_dir(&entry, &ctx);
        // This is a single directory, not a recursive walk across volumes. Links never supply
        // a listing; a directory with recall flags must not even supply a marker probe.
        let cloud = class.kind == DirKind::InTheCloud;
        let path = parent.join(&entry.name);
        let kept = known.as_ref().and_then(|known| known.settled.get(&path).map(|(seen, at)| (seen, &known.rows[*at])));
        let (mut folder, seen) = ask(path, class.tags, !cloud && class.kind != DirKind::Link, kept, &mut || {
            *keeps_times.get_or_insert_with(|| keeps_folder_times(parent))
        });
        folder.cloud = cloud;
        if let Some(seen) = seen {
            settled.push((folder.path.clone(), seen));
        }
        rows.push(folder);
    }
    rows.sort_by(|a, b| crate::support::natural_name_cmp(&a.name, &b.name).then_with(|| a.path.cmp(&b.path)));
    let rows: Arc<[Folder]> = match &known {
        Some(known) if *known.rows == *rows => known.rows.clone(),
        _ => rows.into(),
    };
    let place: HashMap<&Path, usize> = rows.iter().enumerate().map(|(at, row)| (row.path.as_path(), at)).collect();
    let settled = settled.into_iter().filter_map(|(path, seen)| place.get(path.as_path()).map(|&at| (path, (seen, at)))).collect();
    keep.store_children(parent, keep::Children { rows: rows.clone(), parent_modified: modified, settled });
    Ok(rows)
}

/// Exact metadata/permission check shared by a One request and the named pins.
pub(super) fn one(folder: &Path, cancelled: &(dyn Fn() -> bool + Sync)) -> Folder {
    if let Some((parent, name)) = folder.parent().zip(folder.file_name()) {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        match local_path(parent).and_then(|_| {
            stats::asked();
            DiskLister.entry(parent, name, cancelled)
        }) {
            Ok(Some(entry)) => child(&context(parent, home.as_deref()), &entry),
            _ => row(folder.to_owned(), Tags::NONE, false),
        }
    } else {
        row(folder.to_owned(), Tags::NONE, true)
    }
}

/// Resolve the final entry only after checking its ancestors for recall. A file directs the
/// person to its containing folder. A filesystem root that cannot answer is unavailable.
pub(super) fn pasted(path: &Path, cancelled: &(dyn Fn() -> bool + Sync)) -> ProbeResult {
    fn failure(error: io::Error, root: bool) -> ProbeResult {
        if !root && matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory | io::ErrorKind::InvalidInput) {
            ProbeResult::Missing
        } else {
            ProbeResult::Unavailable
        }
    }
    if !path.is_absolute() { return ProbeResult::Missing; }
    let path = path.to_owned();
    let ancestors: Vec<_> = path.ancestors().skip(1).collect();
    for ancestor in ancestors.into_iter().rev() {
        if cancelled() {
            return ProbeResult::Unavailable;
        }
        let meta = match fs::metadata(ancestor) {
            Ok(meta) => meta,
            Err(error) => return failure(error, ancestor.parent().is_none()),
        };
        if !meta.is_dir() {
            return ProbeResult::Missing;
        }
        if falcon_decode::metadata_is_cloud_placeholder(&meta) {
            return ProbeResult::Unavailable;
        }
    }
    if cancelled() {
        return ProbeResult::Unavailable;
    }
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(error) => return failure(error, path.parent().is_none()),
    };
    let file_link = meta.is_symlink() && fs::metadata(&path).is_ok_and(|m| m.is_file());
    if !file_link && (meta.is_dir() || meta.is_symlink()) {
        ProbeResult::Found(one(&path, cancelled))
    } else if let Some(parent) = path.parent() {
        ProbeResult::Found(one(parent, cancelled))
    } else {
        ProbeResult::Missing
    }
}

/// The folder a names request lists (the folder itself, or the one it is in); none for one exact entry.
pub(super) fn listed_parent(purpose: Purpose, folder: &Path) -> Option<PathBuf> {
    let folder = std::path::absolute(folder).ok()?;
    match purpose {
        Purpose::Beside => folder.parent().map(Path::to_owned),
        Purpose::Inside => Some(folder),
        Purpose::One => None,
    }
}

/// `shared`: the folder the requests answered together have listed, with its rows. Requests that waited together
/// for the same folder are answered from one listing (`worker::run_names`).
pub(super) fn names(
    purpose: Purpose,
    folder: &Path,
    cancelled: impl Fn() -> bool + Sync,
    keep: &keep::Keep,
    volume_root: &mut Option<PathBuf>,
    shared: &mut Option<(PathBuf, Arc<[Folder]>)>,
) -> Result<std::sync::Arc<[Folder]>, PathBuf> {
    let folder = std::path::absolute(folder).map_err(|_| folder.to_owned())?;
    let parent = match purpose {
        Purpose::Beside if folder.parent().is_none() => {
            *volume_root = Some(folder);
            return Ok([].into());
        }
        Purpose::Beside => folder.parent().ok_or_else(|| folder.clone())?,
        Purpose::Inside => &folder,
        Purpose::One => {
            let single = one(&folder, &cancelled);
            if single.readable && DiskLister.root(&single.path).volume_root {
                *volume_root = Some(single.path.clone());
            }
            return Ok([single].into());
        }
    };
    if let Some((_, rows)) = shared.as_ref().filter(|(listed, _)| listed == parent) {
        // The request this one waited with has just asked all of this (`worker::run_names`).
        if purpose == Purpose::Beside && DiskLister.root(&folder).volume_root {
            *volume_root = Some(folder.clone());
            return Ok([].into());
        }
        if DiskLister.root(parent).volume_root {
            *volume_root = Some(parent.to_owned());
        }
        return Ok(rows.clone());
    }
    local_path(parent)
        .and_then(|meta| {
            if purpose == Purpose::Beside && DiskLister.root(&folder).volume_root {
                *volume_root = Some(folder.clone());
                return Ok([].into());
            }
            if DiskLister.root(parent).volume_root {
                *volume_root = Some(parent.to_owned());
            }
            let rows = list_children(parent, meta.modified().ok(), keep.photos(parent), keep, &cancelled)?;
            *shared = Some((parent.to_owned(), rows.clone()));
            Ok(rows)
        })
        .map_err(|_| parent.to_owned())
}

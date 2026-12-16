//! Per-file recycle results for the Library worker. A successful call can lack a receipt.
//! Only the platform that supplied a locator may interpret it for Recover.
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(super) enum RestoreStatus {
    Returned,
    Missing,
    Occupied,
    Refused,
}

#[cfg(windows)]
#[path = "delete_disk/windows.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "delete_disk/mac.rs"]
mod platform;

pub(super) fn recycle_each(
    paths: &[PathBuf],
    verify: &(dyn Fn(&Path) -> bool + Sync),
    record: &mut dyn FnMut(PathBuf, Option<PathBuf>),
) {
    #[cfg(any(windows, target_os = "macos"))]
    platform::recycle_each(paths, verify, record);
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (paths, verify, record);
}

pub(super) fn restore(original: &Path, locator: &Path) -> RestoreStatus {
    #[cfg(any(windows, target_os = "macos"))]
    {
        platform::restore(original, locator)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (original, locator);
        RestoreStatus::Refused
    }
}

// ── The Mac's Recover decisions, pure so they compile and run on every host; `delete_disk/mac.rs` asks the
// disk and calls them. ──

/// Darwin's `ENOTEMPTY` (`<sys/errno.h>`): the exclusive rename's answer when a folder holds the original
/// place. A literal, because `libc` is linked on the Mac only; `delete_disk/mac.rs` checks it against libc.
#[cfg(any(target_os = "macos", test))]
pub(super) const DARWIN_ENOTEMPTY: i32 = 66;

/// On every Mac volume, accept any regular file at the recorded Trash path, even if the
/// Trash reused the name. A missing parent can mean the volume is unavailable.
#[cfg(any(target_os = "macos", test))]
pub(super) fn check_trash_entry(
    is_file: Result<bool, std::io::ErrorKind>,
    parent_exists: impl FnOnce() -> bool,
) -> Result<(), RestoreStatus> {
    match is_file {
        Ok(true) => Ok(()),
        Ok(false) => Err(RestoreStatus::Missing),
        Err(std::io::ErrorKind::NotFound) if parent_exists() => Err(RestoreStatus::Missing),
        Err(_) => Err(RestoreStatus::Refused),
    }
}

/// The move back to the original place. The exclusive rename is tried first: `exclusive` runs `renamex_np` with
/// `RENAME_EXCL`, which never replaces, and gives its `errno` when it fails. Only a volume without it
/// (exFAT, FAT, NFS, SMB answer "not supported") falls back to a plain rename, as the photo view does there
/// (`atomic_restore_rename`, by the same `map_renamex_errno`), here only after `original_free` said the
/// original place is free, since a plain rename replaces what is there: taken is `Occupied`, no answer
/// (`None`) `Refused`. The other answers: "already exists" (`EEXIST`, or `ENOTEMPTY` for a folder there) is
/// `Occupied`, any other error `Refused`.
#[cfg(any(target_os = "macos", test))]
pub(super) fn move_back(
    exclusive: impl FnOnce() -> Result<(), i32>,
    original_free: impl FnOnce() -> Option<bool>,
    plain: impl FnOnce() -> bool,
) -> RestoreStatus {
    use crate::support::{map_renamex_errno, RenamexFailure};
    let Err(errno) = exclusive() else { return RestoreStatus::Returned };
    if errno == DARWIN_ENOTEMPTY {
        return RestoreStatus::Occupied;
    }
    match map_renamex_errno(errno) {
        RenamexFailure::Occupied => RestoreStatus::Occupied,
        RenamexFailure::Unsupported => match original_free() {
            Some(true) if plain() => RestoreStatus::Returned,
            Some(false) => RestoreStatus::Occupied,
            _ => RestoreStatus::Refused,
        },
        RenamexFailure::Other(_) => RestoreStatus::Refused,
    }
}

#[cfg(test)]
#[path = "delete_disk_tests.rs"]
mod tests;

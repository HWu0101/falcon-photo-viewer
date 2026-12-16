use super::{check_trash_entry, move_back, RestoreStatus, DARWIN_ENOTEMPTY};
use objc2::rc::{autoreleasepool, Retained};
use objc2_foundation::{NSFileManager, NSString, NSURL};
use std::{
    ffi::CString,
    fs, io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

// `move_back` reads the exclusive rename's errno as Darwin's numbers.
const _: () = assert!(libc::ENOTEMPTY == DARWIN_ENOTEMPTY);

pub(super) fn recycle_each(
    paths: &[PathBuf],
    verify: &(dyn Fn(&Path) -> bool + Sync),
    record: &mut dyn FnMut(PathBuf, Option<PathBuf>),
) {
    autoreleasepool(|_| {
        let manager = unsafe { NSFileManager::defaultManager() };
        for path in paths {
            // Never turn an unrepresentable source into a different NSString path.
            let Some(name) = path.to_str() else { continue };
            let url = unsafe { NSURL::fileURLWithPath(&NSString::from_str(name)) };
            let Ok(metadata) = fs::symlink_metadata(path) else {
                continue;
            };
            if !metadata.is_file() || !verify(path) {
                continue;
            }
            let mut result: Option<Retained<NSURL>> = None;
            if unsafe { manager.trashItemAtURL_resultingItemURL_error(&url, Some(&mut result)) }
                .is_ok()
            {
                let locator = result
                    .and_then(|u| unsafe { u.path() })
                    .map(|location| PathBuf::from(location.to_string()));
                record(path.clone(), locator);
            }
        }
    })
}

pub(super) fn restore(original: &Path, trashed: &Path) -> RestoreStatus {
    if let Err(status) = check_trash_entry(
        fs::symlink_metadata(trashed).map(|m| m.is_file()).map_err(|e| e.kind()),
        || trashed.parent().is_some_and(Path::is_dir),
    ) {
        return status;
    }
    let (Ok(from), Ok(to)) = (
        CString::new(trashed.as_os_str().as_bytes()),
        CString::new(original.as_os_str().as_bytes()),
    ) else {
        return RestoreStatus::Refused;
    };
    // RENAME_EXCL gives the no-replace guarantee at the move itself; `move_back` decides what each
    // answer leads to, the plain rename on a volume without it included.
    move_back(
        || {
            if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error().raw_os_error().unwrap_or(0))
            }
        },
        || match fs::symlink_metadata(original) {
            Ok(_) => Some(false),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Some(true),
            Err(_) => None,
        },
        || fs::rename(trashed, original).is_ok(),
    )
}

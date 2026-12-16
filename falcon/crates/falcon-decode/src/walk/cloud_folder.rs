//! The one exception to refusing materialization is confined to collecting directory entries.
//! Apple WWDC21 FileProvider and TN3150 describe listing a dataless folder without fetching
//! its files. Compile-checked only. On a Mac try an evicted iCloud folder, check its photos
//! stay online-only and its cloud child unlisted, then try offline (message, no hang).

use super::{dir_class, io, Path, Platform};
use crate::FolderCatalogue;

// xnu bsd/sys/resource.h. The pinned libc lacks these bindings.
pub(super) const OFF: i32 = 1;
const ON: i32 = 2;

#[cfg(target_os = "macos")]
mod mac {
    use std::io;
    const IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES: i32 = 3;
    const IOPOL_SCOPE_THREAD: i32 = 1;
    extern "C" {
        fn getiopolicy_np(iotype: i32, scope: i32) -> i32;
        fn setiopolicy_np(iotype: i32, scope: i32, policy: i32) -> i32;
    }

    pub(super) fn get_policy() -> io::Result<i32> {
        // SAFETY: scalar constants querying only this thread.
        let policy = unsafe { getiopolicy_np(IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES, IOPOL_SCOPE_THREAD) };
        if policy < 0 { Err(io::Error::last_os_error()) } else { Ok(policy) }
    }

    pub(crate) fn set_policy(policy: i32) -> io::Result<()> {
        // SAFETY: only this thread, with OFF, ON or the value returned for this thread.
        let status = unsafe { setiopolicy_np(IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES, IOPOL_SCOPE_THREAD, policy) };
        if status == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }
}

#[cfg(target_os = "macos")]
use mac::get_policy;
#[cfg(target_os = "macos")]
pub(super) use mac::set_policy;
#[cfg(not(target_os = "macos"))]
fn get_policy() -> io::Result<i32> { Ok(0) }
#[cfg(not(target_os = "macos"))]
pub(super) fn set_policy(_: i32) -> io::Result<()> { Ok(()) }

// Kept on the stack of the synchronous read. A restore failure must not hand entries to a
// child reader. Drop also restores the saved policy if the read unwinds.
fn with_names<T>(
    get: impl FnOnce() -> io::Result<i32>,
    set: impl Fn(i32) -> io::Result<()>,
    read: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    struct Restore<'a, F: Fn(i32) -> io::Result<()>> {
        previous: i32,
        set: F,
        restored: &'a mut io::Result<()>,
    }
    impl<F: Fn(i32) -> io::Result<()>> Drop for Restore<'_, F> {
        fn drop(&mut self) {
            *self.restored = (self.set)(self.previous);
        }
    }

    let previous = get()?;
    let mut restored = Ok(());
    set(ON)?;
    let result = {
        let _restore = Restore { previous, set, restored: &mut restored };
        read()
    };
    restored?;
    result
}

#[cfg(any(test, feature = "cloud-test-probe"))]
static ENTERED: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());

#[cfg(any(test, feature = "cloud-test-probe"))]
pub fn guard_entries_under(root: &Path) -> usize {
    // Include background threads, but only this test's generated tree.
    ENTERED.lock().unwrap().iter().filter(|p| p.starts_with(root)).count()
}

impl FolderCatalogue {
    /// Called once by the person's scan worker, before any review or marker lookup. None keeps
    /// the normal streamed listing in its usual place (including every Windows production open).
    /// Windows tests exercise the same boundary on generated OFFLINE folders with a no-op policy.
    #[track_caller]
    pub fn read_cloud_open(platform: Platform, dir: &Path, cancelled: impl Fn() -> bool) -> Option<io::Result<Self>> {
        if !cfg!(any(target_os = "macos", test, feature = "cloud-test-probe"))
            || !dir_class::can_open_cloud_folder(platform)
            || !crate::file_is_cloud_placeholder(dir)
        {
            return None;
        }
        let _on_ui = crate::ui_thread::forbid("listing a folder");
        Some(Self::collect_open(dir, cancelled, get_policy, set_policy))
    }

    fn collect_open(
        dir: &Path, cancelled: impl Fn() -> bool,
        get: impl FnOnce() -> io::Result<i32>, set: impl Fn(i32) -> io::Result<()>,
    ) -> io::Result<Self> {
        crate::scan_io::check_cancelled(&cancelled)?;
        let start = std::time::Instant::now();
        let listing = with_names(get, set, || {
            #[cfg(any(test, feature = "cloud-test-probe"))]
            ENTERED.lock().unwrap().push(dir.to_owned());
            let mut listing = Vec::new();
            for entry in std::fs::read_dir(dir)? {
                crate::scan_io::check_cancelled(&cancelled)?;
                listing.push(entry?);
            }
            Ok(listing)
        })?;
        // file_type, metadata and all photo work start only after the guard has gone.
        Self::from_entries(dir, start, cancelled, listing.into_iter().map(Ok))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[test]
    fn names_restore_the_saved_policy_on_success_error_and_unwind() {
        for saved in [0, OFF, ON] {
            for outcome in ["success", "error", "unwind"] {
                let calls = RefCell::new(Vec::new());
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    with_names(
                        || { calls.borrow_mut().push(("get", saved)); Ok(saved) },
                        |value| { calls.borrow_mut().push(("set", value)); Ok(()) },
                        || {
                            calls.borrow_mut().push(("list", ON));
                            match outcome {
                                "error" => Err(io::ErrorKind::Interrupted.into()),
                                "unwind" => panic!("listing unwound"),
                                _ => Ok(()),
                            }
                        },
                    )
                }));
                assert_eq!(result.is_err(), outcome == "unwind");
                if let Ok(read) = result { assert_eq!(read.is_err(), outcome == "error"); }
                assert_eq!(*calls.borrow(), [("get", saved), ("set", ON), ("list", ON), ("set", saved)]);
            }
        }
    }

    #[test]
    fn only_the_opened_directory_entries_run_with_downloads_enabled() {
        let tree = super::super::tests::Scratch::new();
        let root = &tree.0;
        for name in ["marker", "photo.xmp", "photo.jpg"] {
            std::fs::write(root.join(name), []).unwrap();
        }
        std::fs::create_dir(root.join("child")).unwrap();

        let policy = Cell::new(OFF);
        let events = RefCell::new(Vec::new());
        // The real cancellation checks run on each directory entry, then before each child
        // file_type/metadata lookup, and once after the last lookup.
        let catalogue = FolderCatalogue::collect_open(root, || {
            events.borrow_mut().push(if policy.get() == ON { "entry" } else { "outside" });
            false
        }, || Ok(policy.get()), |value| {
            policy.set(value);
            events.borrow_mut().push(if value == ON { "allow" } else { "restore" });
            Ok(())
        }).unwrap();
        assert_eq!(guard_entries_under(root), 1);
        assert_eq!(catalogue.listed_files().filter(|(_, m)| m.is_some()).count(), 3);
        assert_eq!(catalogue.subdirs().len(), 1);
        let after = |what| {
            assert_eq!(policy.get(), OFF);
            events.borrow_mut().push(what);
        };
        after("marker");
        std::fs::symlink_metadata(root.join("marker")).unwrap();
        after("sidecar");
        std::fs::read(root.join("photo.xmp")).unwrap();
        after("photo");
        std::fs::read(root.join("photo.jpg")).unwrap();
        after("subfolder");
        assert_eq!(std::fs::read_dir(root.join("child")).unwrap().count(), 0);
        assert_eq!(*events.borrow(), ["outside", "allow", "entry", "entry", "entry", "entry", "restore",
            "outside", "outside", "outside", "outside", "outside", "marker", "sidecar", "photo", "subfolder"]);
    }
}

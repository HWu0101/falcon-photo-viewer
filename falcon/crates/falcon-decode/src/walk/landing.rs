//! The short, entry-only look below a folder whose own photo scan is empty.
use super::{ClassContext, DirKind, DiskLister, Lister, Path, PathBuf, RootFacts, SubDir, WalkConfig};
use crate::{dir_class, FolderCatalogue};
use std::io;
use std::time::{Duration, Instant};

const MAX_FOLDERS: usize = 64;
const LOOK_TIME: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderLanding {
    Photos,
    FrontPage,
    NoPhotos,
}

impl FolderCatalogue {
    /// Called after the ordinary scan, on its worker. The root is never enumerated again.
    pub fn landing(
        self,
        has_photos: bool,
        config: impl FnOnce() -> WalkConfig,
        cancelled: impl Fn() -> bool + Send + Sync + 'static,
    ) -> FolderLanding {
        if has_photos {
            return FolderLanding::Photos;
        }
        if self.subdirs.is_empty() {
            return FolderLanding::NoPhotos;
        }
        if cancelled() {
            return FolderLanding::FrontPage;
        }

        // A stalled filesystem call cannot be interrupted. Bound the wait on the scan worker,
        // and allow at most one outstanding look, even across superseded opens.
        use std::sync::{Condvar, Mutex};
        static SLOT: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
        let deadline = Instant::now() + LOOK_TIME;
        let busy = SLOT.0.lock().unwrap_or_else(|e| e.into_inner());
        let (mut busy, _) = SLOT
            .1
            .wait_timeout_while(busy, deadline.saturating_duration_since(Instant::now()), |busy| {
                *busy && !cancelled()
            })
            .unwrap_or_else(|e| e.into_inner());
        if *busy || cancelled() || Instant::now() >= deadline {
            return FolderLanding::FrontPage;
        }
        *busy = true;
        drop(busy);
        // The closure owns the permit even if spawning it fails. The waiting scan does
        // not hold the permit: a filesystem call that outlives the deadline keeps it.
        struct Permit;
        impl Drop for Permit {
            fn drop(&mut self) {
                *SLOT.0.lock().unwrap_or_else(|e| e.into_inner()) = false;
                SLOT.1.notify_one();
            }
        }
        let permit = Permit;
        let config = config();
        let dir = self.dir;
        let children = self.subdirs;
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let worker = std::thread::Builder::new()
            .name("falcon-folder-look".into())
            .spawn(move || {
                let result = if super::refuse_cloud_downloads_on_this_thread() {
                    look(
                        &dir,
                        children,
                        &config,
                        MAX_FOLDERS,
                        &|| cancelled() || Instant::now() >= deadline,
                        &mut DiskLister::look,
                    )
                } else {
                    FolderLanding::FrontPage
                };
                drop(permit);
                let _ = tx.send(result);
            });
        if worker.is_err() {
            return FolderLanding::FrontPage;
        }
        rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or(FolderLanding::FrontPage)
    }
}

impl DiskLister {
    /// The normal walk's directory-entry iterator. No regular file is statted or opened.
    pub(super) fn look(dir: &Path, expired: &(dyn Fn() -> bool + Sync)) -> io::Result<(Vec<SubDir>, bool)> {
        FolderCatalogue::visit_entries(dir, expired, |entry| {
            let leaf = entry.file_name();
            let path = Path::new(&leaf);
            !leaf.to_str().is_some_and(crate::is_appledouble_sidecar)
                && path
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(crate::photo_extension)
        })
    }
}

pub(super) fn look(
    root: &Path,
    children: Vec<SubDir>,
    config: &WalkConfig,
    mut remaining: usize,
    expired: &(dyn Fn() -> bool + Sync),
    list: &mut impl FnMut(&Path, &(dyn Fn() -> bool + Sync)) -> io::Result<(Vec<SubDir>, bool)>,
) -> FolderLanding {
    use FolderLanding::{FrontPage, NoPhotos};
    if expired() {
        return FrontPage;
    }
    let own: Vec<_> = config.own_names.iter().map(String::as_str).collect();
    let root_tags = dir_class::falcon_folder_tags(root.file_name().and_then(|s| s.to_str()).unwrap_or(""), &own);
    // Depth first. Keep each listing's iterator so a wide tree need not allocate a path per sibling.
    let mut stack = vec![(
        PathBuf::from(root),
        DiskLister.root(root),
        root_tags,
        children.into_iter(),
    )];
    while let Some((dir, facts, tags, entries)) = stack.last_mut() {
        if expired() {
            return FrontPage;
        }
        let Some(sub) = entries.next() else {
            stack.pop();
            continue;
        };
        // The ordinary catalogue deliberately omits Unix lstat. Ask the walk's exact-entry
        // lister before classification, including at the first level (device and dataless bits).
        #[cfg(unix)]
        let sub = match DiskLister.entry(dir, &sub.name, expired) {
            Ok(Some(sub)) => sub,
            Ok(None) => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return FrontPage,
        };
        let class = dir_class::classify_dir(
            &sub,
            &ClassContext {
                platform: config.platform,
                parent: dir,
                parent_dev: facts.dev,
                parent_tags: *tags,
                parent_is_volume_root: facts.volume_root,
                home: config.home.as_deref(),
                own_names: &own,
            },
        );
        if class.kind == DirKind::InTheCloud {
            return FrontPage;
        }
        if !dir_class::walk_enters(class) {
            continue;
        }
        if remaining == 0 {
            return FrontPage;
        }
        remaining -= 1;
        let child = dir.join(sub.name);
        let facts = RootFacts {
            dev: sub.dev.or(facts.dev),
            volume_root: false,
        };
        match list(&child, expired) {
            Ok((_, true)) => return FrontPage,
            Ok((children, false)) => stack.push((child, facts, class.tags, children.into_iter())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return FrontPage,
        }
    }
    NoPhotos
}

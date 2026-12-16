use super::*;
use crate::{
    file_queue::delete_members,
    library_record::{FileFacts, FolderRecord},
    roll_model::Node,
};
use delete_disk::RestoreStatus;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    sync::mpsc,
};
mod job;
pub(crate) use job::DeleteJob;
pub(super) use job::{held, Deleted};

pub(super) trait DeleteIo: Send + Sync {
    fn empty_identity(&self, path: &Path) -> Result<Identity, DeleteIssue> {
        Identity::read(path)
    }
    fn drive_asks(&self, dir: &Path) -> bool {
        support::delete_asks(dir)
    }
    /// Report each successful bin call before proceeding to the next file. A successful
    /// call may yield no locator. The worker checks whether the original actually left.
    fn recycle_each(
        &self,
        paths: &[PathBuf],
        verify: &(dyn Fn(&Path) -> bool + Sync),
        record: &mut dyn FnMut(PathBuf, Option<PathBuf>),
    ) {
        delete_disk::recycle_each(paths, verify, record)
    }
    fn restore(&self, original: &Path, locator: &Path) -> RestoreStatus {
        delete_disk::restore(original, locator)
    }
}
pub(super) struct Disk;
impl DeleteIo for Disk {}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tally {
    pub(crate) photos: usize,
    pub(crate) files: usize,
}
#[derive(Default, Debug)]
pub(crate) struct DeleteNumbers {
    pub(crate) bin: Tally,
    pub(crate) for_good: Tally,
    /// Photos that cannot be included in this confirmation.
    pub(crate) changed: usize,
    pub(crate) missing: usize,
    pub(crate) refused: usize,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DeleteIssue {
    Missing,
    Changed,
    Refused,
}

#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) struct Identity {
    pub(super) stamp: Stamp,
    pub(super) cloud: bool,
}
impl Identity {
    fn read(path: &Path) -> Result<Self, DeleteIssue> {
        let meta = fs::symlink_metadata(path).map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                DeleteIssue::Missing
            } else {
                DeleteIssue::Refused
            }
        })?;
        if !meta.is_file() {
            return Err(DeleteIssue::Refused);
        }
        let facts = FileFacts::of(&meta);
        Ok(Self {
            stamp: (facts.len, facts.modified.ok_or(DeleteIssue::Refused)?),
            cloud: facts.cloud,
        })
    }
}
struct Member {
    image: PathBuf,
    identity: Identity,
    side: PathBuf,
    side_identity: Option<Identity>,
}
struct Photo {
    key: PhotoKey,
    members: Vec<Member>,
    for_good: bool,
}
impl Photo {
    fn files(&self) -> impl Iterator<Item = (&Path, Identity, &Member)> {
        self.members.iter().flat_map(|m| {
            std::iter::once((m.image.as_path(), m.identity, m))
                .chain(m.side_identity.map(|id| (m.side.as_path(), id, m)))
        })
    }
    fn capture(node: &Node, key: PhotoKey, drive_asks: bool) -> Result<Self, DeleteIssue> {
        let row = key.row as usize;
        let shot = node.record.shot(&node.path, row);
        let stamps = node.record.file_stamps(row);
        let mut members = Vec::new();
        for (raw, image, side) in delete_members(&shot) {
            if image.parent() != Some(node.path.as_path()) || side.parent() != image.parent() {
                return Err(DeleteIssue::Refused);
            }
            let identity = Identity::read(image)?;
            let expected = (if raw { stamps.1 } else { stamps.0 }).ok_or(DeleteIssue::Refused)?;
            if identity.stamp != expected {
                return Err(DeleteIssue::Changed);
            }
            let side_identity = match Identity::read(&side) {
                Ok(id) => Some(id),
                Err(DeleteIssue::Missing) => None,
                Err(err) => return Err(err),
            };
            members.push(Member {
                image: image.to_owned(),
                identity,
                side,
                side_identity,
            });
        }
        if members.is_empty() {
            return Err(DeleteIssue::Missing);
        }
        let for_good =
            support::HAS_FOR_GOOD_ROUTE && (drive_asks || members.iter().any(|m| m.identity.cloud));
        Ok(Self {
            key,
            members,
            for_good,
        })
    }
    /// A newly written sidecar changes the confirmed file set too. A second confirmation can
    /// include it. Nothing is opened, including a cloud-only image.
    fn check(&self) -> Result<(), DeleteIssue> {
        for m in &self.members {
            if Identity::read(&m.image)? != m.identity {
                return Err(DeleteIssue::Changed);
            }
            match (m.side_identity, Identity::read(&m.side)) {
                (None, Err(DeleteIssue::Missing)) => {}
                (Some(old), Ok(now)) if old == now => {}
                (_, Err(e)) => return Err(e),
                _ => return Err(DeleteIssue::Changed),
            }
        }
        Ok(())
    }
}
struct Group {
    ix: u32,
    dir: PathBuf,
    listing: Arc<FolderRecord>,
    drive_asks: bool,
    photos: Vec<Photo>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Confirmation {
    Immediate,
    Required,
    Accepted,
}

/// One counted file set. Only this plan can acknowledge its own confirmation.
pub(crate) struct DeletePlan {
    confirmation: Confirmation,
    publication: SelectionPublication,
    root: Arc<PathBuf>,
    issuer: std::sync::Weak<Mutex<Finished>>,
    groups: Vec<Group>,
    pub(crate) folders: BTreeMap<PathBuf, DeleteNumbers>,
    pub(crate) issues: Vec<(PhotoKey, DeleteIssue)>,
    pub(crate) missing_keys: usize,
}
impl DeletePlan {
    /// Ask if any selected folder's drive asks or any counted photo would go for good.
    pub(crate) fn asks(&self) -> bool {
        self.confirmation != Confirmation::Immediate
    }

    /// Submit this returned plan only after the person accepts the dialog for these counts.
    #[must_use]
    pub(crate) fn after_confirmation(mut self) -> Self {
        if self.asks() {
            self.confirmation = Confirmation::Accepted;
        }
        self
    }

    /// The displayed folder records and rows must still be the very ones counted, including
    /// when the worker has already published a replacement for the displayed frame.
    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's file controls (copy, move, delete, empty Rejected) consume it (header of library_files.rs)"))]
    pub(crate) fn applies_to(&self, live: &RollSnapshot) -> bool {
        self.publication.matches(live) && self.publication.is_current()
    }
    fn prepare(&mut self, selection: &FileSelection, io: &dyn DeleteIo) {
        let snapshot = selection.snapshot();
        let unique: BTreeSet<_> = selection.keys().iter().copied().collect();
        let mut rows = BTreeMap::<u32, Vec<PhotoKey>>::new();
        for key in unique {
            if snapshot.included_folders.contains(&key.folder)
                && snapshot.folders.contains_key(&key.folder)
            {
                rows.entry(key.folder).or_default().push(key);
            } else {
                self.issues.push((key, DeleteIssue::Missing));
                self.missing_keys += 1;
            }
        }
        for (ix, keys) in rows {
            let node = &snapshot.folders[&ix];
            let dir = node.path.as_ref().clone();
            let drive_asks = io.drive_asks(&dir);
            let local = worker::local_dir(&self.root, &dir);
            let mut photos = Vec::new();
            let counts = self.folders.entry(dir.clone()).or_default();
            for key in keys {
                let photo = if key.row as usize >= node.record.len() {
                    Err(DeleteIssue::Missing)
                } else if !local {
                    Err(
                        if matches!(fs::symlink_metadata(&dir), Err(e) if e.kind() == io::ErrorKind::NotFound)
                        {
                            DeleteIssue::Missing
                        } else {
                            DeleteIssue::Refused
                        },
                    )
                } else {
                    Photo::capture(node, key, drive_asks)
                };
                match photo {
                    Ok(photo) => {
                        let tally = if photo.for_good {
                            &mut counts.for_good
                        } else {
                            &mut counts.bin
                        };
                        tally.photos += 1;
                        tally.files += photo.files().count();
                        photos.push(photo);
                    }
                    Err(reason) => {
                        match reason {
                            DeleteIssue::Missing => counts.missing += 1,
                            DeleteIssue::Changed => counts.changed += 1,
                            DeleteIssue::Refused => counts.refused += 1,
                        }
                        self.issues.push((key, reason));
                    }
                }
            }
            if drive_asks || counts.for_good.photos > 0 {
                self.confirmation = Confirmation::Required;
            }
            self.groups.push(Group {
                ix,
                dir,
                listing: node.record.clone(),
                drive_asks,
                photos,
            });
        }
    }
}

#[derive(Default, Debug)]
pub(crate) struct DeleteFolderResult {
    /// File totals include sidecars. A photo counts when all of its image members left.
    pub(crate) bin: Tally,
    /// Subset of `bin.files` with no Recover locator. Restore these by hand from the bin.
    pub(crate) bin_without_receipt: usize,
    pub(crate) for_good: Tally,
    pub(crate) refused: usize,
    pub(crate) missing: usize,
    pub(crate) cancelled: usize,
    pub(crate) returned: usize,
    pub(crate) occupied: usize,
    pub(crate) not_in_bin: usize,
    pub(crate) route_changed: bool,
}
pub(crate) struct DeleteResult {
    root: Arc<PathBuf>,
    reread: Vec<PathBuf>,
    departed: Vec<(PhotoKey, Arc<FolderRecord>)>,
    pub(crate) folders: BTreeMap<PathBuf, DeleteFolderResult>,
    pub(crate) stamp: Option<u64>,
    pub(crate) recovering: bool,
    pub(crate) excluded: Vec<(PhotoKey, DeleteIssue)>,
    /// The dialog counts, including each known folder's excluded photos. Empty for Recover.
    pub(crate) shown: BTreeMap<PathBuf, DeleteNumbers>,
    pub(crate) writer_unconfirmed: bool,
    pub(crate) interrupted: bool,
}
impl DeleteResult {
    fn new(root: Arc<PathBuf>, recovering: bool) -> Self {
        Self {
            root,
            recovering,
            folders: Default::default(),
            reread: Vec::new(),
            departed: Vec::new(),
            stamp: None,
            excluded: Vec::new(),
            shown: Default::default(),
            writer_unconfirmed: false,
            interrupted: false,
        }
    }
    /// The top folder of the roll the run was started over.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }
    pub(crate) fn departed_names(&self) -> impl Iterator<Item = (crate::identity::FolderIx, &str)> {
        self.departed.iter().map(|(key, record)| (record.folder, record.name(key.row as usize)))
    }
    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's file controls (copy, move, delete, empty Rejected) consume it (header of library_files.rs)"))]
    pub(crate) fn rereads_for(&self, live: &RollSnapshot) -> &[PathBuf] {
        if root(live).is_some_and(|r| Arc::ptr_eq(r, &self.root)) {
            &self.reread
        } else {
            &[]
        }
    }
    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's file controls (copy, move, delete, empty Rejected) consume it (header of library_files.rs)"))]
    pub(crate) fn left_keys_for(&self, live: &RollSnapshot) -> Vec<PhotoKey> {
        if root(live).is_none_or(|r| !Arc::ptr_eq(r, &self.root)) {
            return Vec::new();
        }
        self.departed
            .iter()
            .filter_map(|(key, listing)| {
                live.folders
                    .get(&key.folder)
                    .filter(|n| Arc::ptr_eq(&n.record, listing))
                    .map(|_| *key)
            })
            .collect()
    }
}

impl FileActions {
    /// Refuse a stale selection before counting. Poll the receiver for the count without
    /// probing a drive on the window thread.
    pub(crate) fn prepare_delete(
        &self,
        selection: FileSelection,
    ) -> Result<mpsc::Receiver<DeletePlan>, SubmitError> {
        check_publication(selection.publication())?;
        let root = root(selection.snapshot()).cloned().ok_or(SubmitError::MissingRoot)?;
        let dirs = flush_rating_folders(selected_folders(&selection).map(Path::to_owned));
        let mut plan = DeletePlan {
            confirmation: Confirmation::Immediate,
            publication: selection.publication().clone(),
            root,
            issuer: Arc::downgrade(&self.finished),
            groups: Vec::new(),
            folders: Default::default(),
            issues: Vec::new(),
            missing_keys: 0,
        };
        let io = self.delete_io.clone();
        let barrier = self.writer_ready.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("library-delete-count".into())
            .spawn(move || {
                let _ = barrier(dirs);
                plan.prepare(&selection, io.as_ref());
                let _ = tx.send(plan);
            })
            .map_err(|_| SubmitError::WorkerUnavailable)?;
        Ok(rx)
    }
}

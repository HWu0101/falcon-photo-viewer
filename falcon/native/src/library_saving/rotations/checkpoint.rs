//! A local, exclusive hold lasts from the first possible image write through the one
//! confirmed review-writer barrier. A process restart must not repeat an uncertain write.
use super::*;
use std::io::Write;

pub(super) struct Checkpoint {
    path: PathBuf,
    owner: Vec<u8>,
}

impl LibrarySaving {
    /// A later normal save can complete a previously refused checkpoint. Leave the
    /// per-photo holds in place until the owning session is clean and its writer succeeded.
    pub(in crate::library_saving) fn release_saved_rotations(&self) {
        self.rotation_releases.borrow_mut().retain(|dir, names| {
            let dirty = self
                .by_path
                .get(dir)
                .is_some_and(|ix| self.dirty.contains(ix));
            if dirty || support::review_final_status(dir) != Some(ReviewSaveStatus::Saved) {
                return true;
            }
            let disk = match crate::review_peek::writable_disk_peek(dir) {
                Ok(ReviewPeek::Known { snapshot, .. }) => snapshot.rotations,
                Ok(ReviewPeek::Absent) => BTreeMap::new(),
                _ => return true,
            };
            names.retain(|name, expected| {
                disk.get(name).copied().unwrap_or_default() != *expected
                    || Checkpoint::new(self.rotation_recovery.as_deref(), dir, name)
                        .and_then(|hold| hold.retire())
                        .is_err()
            });
            !names.is_empty()
        });
    }
}

impl Checkpoint {
    pub(super) fn new(root: Option<&Path>, dir: &Path, name: &str) -> io::Result<Self> {
        let root = root.ok_or(io::ErrorKind::NotFound)?;
        let owner = serde_json::to_vec(&(dir, name))?;
        Ok(Self {
            path: root.join(format!("{:016x}", support::fnv1a64(&owner))),
            owner,
        })
    }

    /// A hash collision can only refuse work. Retirement verifies the exact stored identity.
    pub(super) fn arm(&self) -> io::Result<()> {
        fs::create_dir_all(self.path.parent().unwrap())?;
        let mut file = File::options()
            .write(true)
            .create_new(true)
            .open(&self.path)?;
        file.write_all(&self.owner)?;
        falcon_decode::file_io::sync_file(&file)
    }

    pub(super) fn retire(&self) -> io::Result<()> {
        match fs::read(&self.path) {
            Ok(bytes) if bytes == self.owner => fs::remove_file(&self.path),
            Ok(_) => Err(io::ErrorKind::InvalidData.into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
}

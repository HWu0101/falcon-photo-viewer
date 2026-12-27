//! Apply or discard the turns in a counted Library publication. Paths and deltas are bound
//! at the question. Only folders in that question can be selected for the answer.
use super::*;
use crate::{
    identity::ReviewKey,
    library_files::SubmitError,
    library_record::FolderState,
    review_peek::{open_local, writable_peek, ReviewPeek},
    roll_model::{FileScope, SelectionPublication},
};
use falcon_decode::{JpegRotationTarget, RotApplyPlan};
use std::{
    cell::RefCell,
    fs::{self, File},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, SystemTime},
};

mod checkpoint;
mod photo_view;
#[cfg(test)]
pub(crate) fn generated_checkpoint_root(saving: &mut LibrarySaving, dir: PathBuf) {
    saving.rotation_recovery = Some(dir);
}
mod job;
pub(crate) use job::{Action, RotationJob, RotationResult};

#[derive(Default)]
pub(crate) struct RotationNumbers {
    pub(crate) photos: usize,
    pub(crate) file_patches: usize,
    pub(crate) sidecars: usize,
    /// JPEG output cannot be inspected locally. Its route will be resolved after agreement.
    pub(crate) unknown_targets: usize,
    pub(crate) online_only: usize,
    pub(crate) missing: usize,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum FolderIssue {
    Waiting,
    Unreadable(PeekWhy),
    Listing(FolderState),
}

type Stamp = (u64, SystemTime);

/// Only the JPEG original is patched. Both times and both listing boundaries fit in
/// one entry per patched path, even if the person applies to the same photo repeatedly.
#[derive(Clone, Default)]
pub(crate) struct JpegWrites(Arc<std::sync::Mutex<HashMap<PathBuf, Written>>>);

struct Written {
    original: Stamp,
    current: Stamp,
    first: u64,
    last: u64,
}

impl JpegWrites {
    pub(crate) fn apply_photo(&self, plan: &RotApplyPlan) -> falcon_decode::RotApplyReport {
        let report = falcon_decode::apply_rotation(plan);
        self.remember(plan, &report);
        report
    }

    fn remember(&self, plan: &RotApplyPlan, report: &falcon_decode::RotApplyReport) {
        let (Some(path), Some(patch)) = (&plan.finished, report.jpeg_write) else {
            return;
        };
        note_own_write(path, patch.before, patch.after);
        let mut entries = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let order = crate::library_record::next_listing_read();
        if let Some(previous) = entries.get_mut(path) {
            if previous.current == patch.before {
                previous.current = patch.after;
                previous.last = order;
                return;
            }
        }
        entries.insert(path.clone(), Written {
            original: patch.before,
            current: patch.after,
            first: order,
            last: order,
        });
    }

    fn accepts(&self, path: &Path, listing: u64, listed: Option<Stamp>, observed: Stamp) -> bool {
        let Some(listed) = listed else { return true };
        let entries = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let Some(write) = entries.get(path) else {
            return observed == listed;
        };
        if listing > write.last {
            return observed == listed;
        }
        // Old listings must see exactly the last write. A change between the walk and
        // the first patch cannot become authorised just because Falcon later wrote here.
        observed == write.current
            && (listed == write.original || listed == write.current || listing > write.first)
    }
}

/// WHAT FALCON ITSELF WRITES, IT KNOWS (lag8 fix 4, 2 December 2026). A sort pick orders the list from the
/// folder's last listing (`resort`), and an Apply patches a JPEG and gives it a new modified time, so a
/// "Date modified" pick right after it would put that photo where the listing had it. Every JPEG write of
/// Falcon's (the folder's Apply and the Library's, both through [`JpegWrites::apply_photo`]) is noted here
/// from the write's own stamps, no disk call; an order reads a listed stamp through [`OwnWrites::stamp`].
/// Only the order reads it: the listing's stamps stay what was listed, so the next listing still finds
/// the photo changed (its prepared pictures are made again, as before). Each photo keeps every stamp its
/// writes passed through, so a listing taken between two writes is known too. Memory only, for the session:
/// one entry per photo Falcon has written, a few dozen bytes each.
#[derive(Clone, Default, Debug)]
pub(crate) struct OwnWrites(HashMap<PathBuf, (Vec<Stamp>, Stamp)>);

static OWN_WRITES: std::sync::LazyLock<std::sync::Mutex<OwnWrites>> = std::sync::LazyLock::new(Default::default);

pub(crate) fn note_own_write(path: &Path, before: Stamp, after: Stamp) {
    let mut own = OWN_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let (passed, current) = own.0.entry(path.to_path_buf()).or_insert_with(|| (Vec::new(), before));
    if *current != before {
        // Another program wrote between Falcon's writes: what came before it is not Falcon's to vouch for.
        passed.clear();
    }
    passed.push(before);
    *current = after;
}

/// Falcon's writes of the photos in `dir`, for an order to read on its worker.
pub(crate) fn own_writes_in(dir: &Path) -> OwnWrites {
    let own = OWN_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    OwnWrites(own.0.iter().filter(|(p, _)| p.parent() == Some(dir)).map(|(p, w)| (p.clone(), w.clone())).collect())
}

impl OwnWrites {
    /// The stamp a listing would read now: Falcon's last write when `listed` is a stamp from before it.
    pub(crate) fn stamp(&self, path: &Path, listed: Option<Stamp>) -> Option<Stamp> {
        match (self.0.get(path), listed) {
            (Some((passed, current)), Some(listed)) if passed.contains(&listed) => Some(*current),
            _ => listed,
        }
    }
}

fn stamp(path: &Path) -> Option<Stamp> {
    let m = fs::symlink_metadata(path).ok()?;
    if !m.is_file() {
        return None;
    }
    Some((m.len(), m.modified().ok()?))
}

struct Photo {
    key: ReviewKey,
    plan: RotApplyPlan,
    /// Both members must still be the counted files before either is written.
    stamps: Vec<(PathBuf, Stamp)>,
}

struct Group {
    node: Node,
    numbers: RotationNumbers,
    photos: Vec<Photo>,
    cloud: HashSet<PathBuf>,
}

pub(crate) struct RotationPlan {
    publication: SelectionPublication,
    /// Edits during the off-thread count invalidate an Auto-orient decision.
    revision: u64,
    groups: Vec<Group>,
    /// The walk's state when the count was taken: the Library's question is asked only over a finished walk.
    pub(crate) progress: crate::roll_model::Progress,
    pub(crate) issues: BTreeMap<PathBuf, FolderIssue>,
}

impl RotationPlan {
    pub(crate) fn review_current(&self, saving: &LibrarySaving) -> bool {
        self.publication.is_current() && self.revision == saving.generation() && !saving.rotation_running
    }

    /// The same photos as Apply, with the actual source kinds and pair membership from the
    /// counted listing. A replaced file must not supply a new base for an older review entry.
    pub(crate) fn review_photos(&self) -> impl Iterator<Item = (&ReviewKey, Shot, u8, [bool; 2])> {
        self.groups.iter().flat_map(|group| {
            let node = &group.node;
            group.photos.iter().map(move |p| {
                let row = node.record.named_row(&p.key.name).expect("counted by name");
                // A write needs both members. A preview can still check the member
                // being shown if the partner is unavailable.
                let (finished, raw) = node.record.file_stamps(row as usize);
                let current = |path: &Path, listed: Option<Stamp>| {
                    let Some(now) = stamp(path) else { return false };
                    match p.stamps.iter().find(|(counted, _)| counted == path) {
                        Some((_, was)) => *was == now,
                        None => listed == Some(now),
                    }
                };
                let listed = [
                    p.plan.finished.as_ref().is_some_and(|f| current(f, finished)),
                    p.plan.raw.as_ref().is_some_and(|r| current(r, raw)),
                ];
                (&p.key, node.record.shot(&node.path, row as usize), p.plan.delta, listed)
            })
        })
    }

    /// Commit only the review edits, with the same folder ownership as a Library turn. Check
    /// every journal before changing any. The usual dirty-folder save owns persistence. This
    /// decision starts neither an Apply job nor a sidecar write.
    pub(crate) fn adjust_review(
        &self,
        saving: &mut LibrarySaving,
        changes: &HashMap<ReviewKey, u8>,
    ) -> bool {
        if !self.review_current(saving) { return false; }
        for group in &self.groups {
            if support::review_data_unresolved(&group.node.path) { return false; }
            let Ok(live) = saving.acquire(&group.node) else { return false };
            if live.session.refresh_library(&live.shots, &live.store).is_err()
                || group.photos.iter().any(|p| live.session.turn(&p.key.name) != p.plan.delta)
            {
                return false;
            }
        }
        for (key, &turn) in changes {
            saving.live[&key.folder].session.set_turn(&key.name, turn);
            saving.dirty.insert(key.folder);
        }
        if !changes.is_empty() { saving.bump(); }
        true
    }

    pub(crate) fn folders(&self) -> impl Iterator<Item = (&Path, &RotationNumbers)> {
        self.groups
            .iter()
            .map(|g| (g.node.path.as_path(), &g.numbers))
    }

    /// Choosing a subset cannot introduce an uncounted folder or file.
    #[cfg_attr(not(test), expect(dead_code, reason = "no caller: the Library's question applies or discards every counted folder (`library_rotations.rs`); a choice of folders is not built"))]
    pub(crate) fn select(
        mut self,
        mut include: impl FnMut(&Path, &RotationNumbers) -> bool,
    ) -> Self {
        self.groups.retain(|g| include(&g.node.path, &g.numbers));
        self
    }
}

pub(crate) type Cloud = dyn Fn(&Path) -> bool + Send + Sync;
/// Whether a file is still only in the cloud (the platform's placeholder check in the app; a row's own in its tests).
pub(crate) type CloudCheck = Arc<Cloud>;

/// Count the cloud reads before performing any image-content read. A cloud sidecar can
/// hide whether an original is needed, so include that original if it too is online-only.
fn reads(plan: &RotApplyPlan, cloud: &Cloud) -> (HashSet<PathBuf>, Option<u8>) {
    let mut paths = HashSet::new();
    let mut finished_orientation = None;
    for (source, raw) in [
        (plan.finished.as_deref(), false),
        (plan.raw.as_deref(), true),
    ] {
        let Some(source) = source else { continue };
        let side = falcon_decode::sidecar_path_for(source, raw);
        let orientation = if cloud(&side) {
            paths.insert(side);
            None
        } else {
            open_local(&side)
                .ok()
                .and_then(falcon_decode::sidecar_orientation_from)
        };
        if !raw {
            finished_orientation = orientation;
        }
        if (orientation.is_none() || (!raw && plan.finished_is_jpeg)) && cloud(source) {
            paths.insert(source.to_owned());
        }
    }
    (paths, finished_orientation)
}

impl Group {
    fn count(
        node: &Node,
        turns: BTreeMap<String, u8>,
        cloud: &Cloud,
        writes: &JpegWrites,
        listed: impl Fn(u32) -> bool,
    ) -> Self {
        let mut g = Self {
            node: node.clone(),
            numbers: Default::default(),
            photos: Vec::new(),
            cloud: HashSet::new(),
        };
        for (name, turns) in turns {
            let delta = turns & 3;
            if delta == 0 {
                continue;
            }
            let Some(row) = node.record.named_row(&name) else {
                continue;
            };
            if !listed(row) {
                continue;
            }
            g.numbers.photos += 1;
            let shot = node.record.shot(&node.path, row as usize);
            let jpeg = shot.has_jpg && shot.is_jpeg_source();
            let plan = RotApplyPlan {
                finished: shot.jpg.filter(|_| shot.has_jpg),
                finished_is_jpeg: jpeg,
                raw: shot.raw,
                base_turns: 0,
                delta,
            };
            let (finished_stamp, raw_stamp) = node.record.file_stamps(row as usize);
            let mut stamps = Vec::new();
            let mut changed = false;
            for (path, listed) in [
                (plan.finished.as_ref(), finished_stamp),
                (plan.raw.as_ref(), raw_stamp),
            ] {
                let Some(path) = path else { continue };
                let Some(observed) = stamp(path) else {
                    changed = true;
                    break;
                };
                if path.parent() != Some(node.path.as_path())
                    || !writes.accepts(path, node.record.listing_read, listed, observed)
                {
                    changed = true;
                    break;
                }
                stamps.push((path.clone(), observed));
            }
            if changed || stamps.is_empty() {
                g.numbers.missing += 1;
                // Discard still owns this photo's review entry even if its file has left.
                stamps.clear();
            } else {
                let (online, sidecar) = reads(&plan, cloud);
                if let Some(path) = &plan.finished {
                    if jpeg {
                        let side = falcon_decode::sidecar_path_for(path, false);
                        let route = if online.contains(path) || online.contains(&side) {
                            None
                        } else {
                            open_local(path).ok().and_then(|file| {
                                falcon_decode::preview_jpeg_rotation(path, file, sidecar, delta)
                                    .ok()
                            })
                        };
                        match route.map(|(_, target)| target) {
                            Some(JpegRotationTarget::File) => g.numbers.file_patches += 1,
                            Some(JpegRotationTarget::Sidecar) => g.numbers.sidecars += 1,
                            Some(JpegRotationTarget::AlreadyTarget) => {}
                            None => g.numbers.unknown_targets += 1,
                        }
                    } else {
                        g.numbers.sidecars += 1;
                    }
                }
                g.numbers.sidecars += usize::from(plan.raw.is_some());
                g.cloud.extend(online);
            }
            g.photos.push(Photo {
                key: ReviewKey::new(node.record.folder, &name),
                plan,
                stamps,
            });
        }
        g.numbers.online_only = g.cloud.len();
        g
    }
}

fn current(publication: &SelectionPublication) -> Result<(), SubmitError> {
    publication
        .is_current()
        .then_some(())
        .ok_or(SubmitError::ListChanged {
            selected: publication.selected,
        })
}

/// The count with the platform's placeholder check (the app counts through [`prepare_with`] with the Library window's).
#[cfg(test)]
pub(crate) fn prepare(
    saving: &LibrarySaving,
    scope: FileScope,
) -> Result<mpsc::Receiver<RotationPlan>, SubmitError> {
    prepare_with(
        saving,
        scope,
        Arc::new(falcon_decode::file_is_cloud_placeholder),
    )
}

pub(crate) fn prepare_with(
    saving: &LibrarySaving,
    scope: FileScope,
    cloud: Arc<Cloud>,
) -> Result<mpsc::Receiver<RotationPlan>, SubmitError> {
    let (snapshot, publication) = scope.into_parts();
    current(&publication)?;
    saving.release_saved_rotations();
    let mut held: HashMap<_, _> = crate::library_persistence::photo_turns()
        .into_iter()
        .collect();
    for &ix in &snapshot.included_folders {
        let folder = snapshot.folders[&ix].record.folder;
        if let Some(row) = saving.table.row_of(folder) {
            held.insert(folder, row.turns_snapshot());
        }
    }
    let (tx, rx) = mpsc::channel();
    let writes = saving.jpeg_writes.clone();
    let revision = saving.generation();
    std::thread::Builder::new()
        .name("library-rotation-count".into())
        .spawn(move || {
            let mut plan = RotationPlan {
                publication,
                revision,
                groups: Vec::new(),
                progress: snapshot.progress,
                issues: BTreeMap::new(),
            };
            for (&ix, node) in &snapshot.folders {
                if !snapshot.included_folders.contains(&ix) {
                    continue;
                }
                let turns = if support::review_data_unresolved(&node.path) {
                    Err(FolderIssue::Waiting)
                } else if node.record.state != FolderState::Complete {
                    Err(FolderIssue::Listing(node.record.state))
                } else {
                    writable_peek(&node.path)
                        .map_err(FolderIssue::Unreadable)
                        .map(|peek| {
                            held.remove(&node.record.folder)
                                .unwrap_or_else(|| match peek {
                                    ReviewPeek::Known { snapshot, .. } => snapshot.rotations,
                                    _ => BTreeMap::new(),
                                })
                        })
                };
                match turns {
                    Ok(turns) if !turns.is_empty() => {
                        let group = Group::count(node, turns, cloud.as_ref(), &writes, |row| {
                            snapshot
                                .order
                                .ranks
                                .contains_key(&PhotoKey { folder: ix, row })
                        });
                        if group.numbers.photos > 0 {
                            plan.groups.push(group);
                        }
                    }
                    Ok(_) => {}
                    Err(why) => {
                        plan.issues.insert(node.path.as_ref().clone(), why);
                    }
                }
            }
            let _ = tx.send(plan);
        })
        .map_err(|_| SubmitError::WorkerUnavailable)?;
    Ok(rx)
}

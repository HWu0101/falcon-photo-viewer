use super::*;
use crate::{
    library_record::FileFacts,
    raw_export::{ExportItemDone, ExportProgress},
    roll_model::Node,
};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ffi::OsString,
    fs,
    io::ErrorKind,
    sync::atomic::AtomicUsize,
};

fn metadata(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
fn stamp(m: &fs::Metadata) -> Option<Stamp> {
    Some((m.len(), m.modified().ok()?))
}
fn is_cloud(m: &fs::Metadata) -> bool {
    FileFacts::of(m).cloud
}

/// The source hierarchy already exists. Never follow a replaced directory link, enter a
/// placeholder, or recreate a disappeared source folder as a side effect of making the output.
pub(crate) fn local_dir(root: &Path, dir: &Path) -> bool {
    let Ok(relative) = dir.strip_prefix(root) else {
        return false;
    };
    let check = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !is_cloud(&m));
    let mut path = root.to_owned();
    check(root)
        && relative.components().all(|part| {
            let std::path::Component::Normal(name) = part else {
                return false;
            };
            path.push(name);
            check(&path)
        })
}
fn output_dir(dir: &Path) -> io::Result<()> {
    match fs::create_dir(dir) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            let m = fs::symlink_metadata(dir)?;
            if m.is_dir() && !is_cloud(&m) {
                Ok(())
            } else {
                Err(e)
            }
        }
        other => other,
    }
}

struct Manifest {
    data: support::ExportManifest,
    dirty: bool,
    prior: Option<Stamp>,
    /// Directory names only, never photo bytes. Complementary extensions can become one
    /// capture at scan time even when no literal destination filename would collide.
    occupants: HashMap<OsString, HashSet<OsString>>,
    // For an existing root copy, retry the same suffix even if an earlier name became free.
    destinations: HashMap<PathBuf, String>,
}
impl Manifest {
    fn open(dir: &Path, common_output: bool) -> io::Result<Self> {
        let path = dir.join(support::EXPORT_MANIFEST_FILE);
        let entry = metadata(&path)?;
        let prior = entry
            .as_ref()
            .map(|m| stamp(m).ok_or(ErrorKind::InvalidData))
            .transpose()?;
        let data = match entry {
            None => support::ExportManifest::default(),
            Some(m)
                if m.is_file()
                    && !is_cloud(&m)
                    && m.len() <= support::EXPORT_MANIFEST_MAX_BYTES =>
            {
                support::read_export_manifest(dir)
                    .filter(|m| m.version == support::manifest_version() && !m.falcon.is_empty())
                    .ok_or(ErrorKind::InvalidData)?
            }
            Some(_) => return Err(ErrorKind::InvalidData.into()),
        };
        let mut occupants = HashMap::<OsString, HashSet<OsString>>::new();
        if common_output {
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                let name = entry.file_name();
                let file = Path::new(&name);
                if file
                    .extension()
                    .and_then(|x| x.to_str())
                    .is_some_and(falcon_decode::photo_extension)
                    && !entry.file_type()?.is_dir()
                {
                    if let Some(stem) = file.file_stem() {
                        occupants.entry(stem.to_owned()).or_default().insert(name);
                    }
                }
            }
        }
        let destinations = data
            .sources
            .iter()
            .map(|(name, origin)| (origin.clone(), name.clone()))
            .collect();
        Ok(Self {
            data,
            dirty: false,
            prior,
            occupants,
            destinations,
        })
    }
    fn foreign_stem(&self, target: &Path, family: &[Member<'_>], root: &Path) -> bool {
        target
            .file_stem()
            .and_then(|stem| self.occupants.get(stem))
            .is_some_and(|names| {
                names.iter().any(|name| {
                    let origin = name.to_str().and_then(|n| self.data.sources.get(n));
                    !origin.is_some_and(|p| {
                        family
                            .iter()
                            .any(|m| m.src.strip_prefix(root) == Ok(p.as_path()))
                    })
                })
            })
    }
    fn record(&mut self, dest: &Path, origin: Option<&Path>) -> bool {
        let Some(name) = dest.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        if origin.is_some() {
            if let Some(stem) = dest.file_stem() {
                self.occupants
                    .entry(stem.to_owned())
                    .or_default()
                    .insert(OsString::from(name));
            }
        }
        let Some(stat) = support::stat_rec(dest) else {
            return false;
        };
        self.data.files.insert(name.to_owned(), stat);
        if let Some(origin) = origin {
            self.data.sources.insert(name.to_owned(), origin.to_owned());
            self.destinations.insert(origin.to_owned(), name.to_owned());
        } else {
            self.data.sources.remove(name);
        }
        self.dirty = true;
        true
    }
    fn save(self, dir: &Path) -> bool {
        if !self.dirty {
            return true;
        }
        let path = dir.join(support::EXPORT_MANIFEST_FILE);
        let created = if let Some(expected) = self.prior {
            if !matches!(metadata(&path), Ok(Some(m)) if m.is_file() && !is_cloud(&m) && stamp(&m) == Some(expected))
            {
                return false;
            }
            false
        } else {
            // A different writer or an unrelated file may have arrived during the copies.
            // Reserve a new manifest exactly as we reserve a new photo destination.
            if support::claim_new(&path).is_err() {
                return false;
            }
            true
        };
        let written = support::save_export_manifest(dir, self.data.files, self.data.sources);
        if !written
            && created
            && matches!(metadata(&path), Ok(Some(m)) if m.is_file() && m.len() == 0)
        {
            let _ = fs::remove_file(path);
        }
        written
    }
}

pub(super) fn renamed(src: &Path, suffix: &std::ffi::OsStr) -> OsString {
    let mut name = src.file_stem().unwrap_or_default().to_owned();
    name.push(suffix);
    if let Some(ext) = src.extension() {
        name.push(".");
        name.push(ext);
    }
    name
}
pub(super) fn prior_suffix(src: &Path, name: &str) -> Option<OsString> {
    let dest = Path::new(name);
    if dest.file_name()? != dest.as_os_str() || dest.extension() != src.extension() {
        return None;
    }
    Some(
        dest.file_stem()?
            .to_str()?
            .strip_prefix(src.file_stem()?.to_str()?)?
            .into(),
    )
}

pub(super) fn folder_suffix(name: &std::ffi::OsStr, index: usize) -> OsString {
    let mut suffix = OsString::from(" (");
    suffix.push(name);
    suffix.push(")");
    if index > 1 {
        suffix.push(format!(" {index}"));
    }
    suffix
}

struct Member<'a> {
    src: &'a Path,
    raw: bool,
    expected: Option<Stamp>,
    listed_cloud: bool,
}

/// Choose one suffix for both slots and both sidecar naming conventions. Unknown occupied
/// names have no source identity, even when their bytes have exactly the expected length.
fn root_suffix(
    members: &[Member<'_>],
    origin: &Path,
    dest: &Path,
    root: &Path,
    manifest: &Manifest,
) -> io::Result<OsString> {
    let same = |file: &Member<'_>, name: &std::ffi::OsStr| {
        let source = file.src.strip_prefix(root).ok();
        name.to_str()
            .and_then(|n| manifest.data.sources.get(n))
            .map(PathBuf::as_path)
            .is_some_and(|p| Some(p) == source)
    };
    let available = |suffix: &std::ffi::OsStr| -> io::Result<bool> {
        for file in members {
            let name = renamed(file.src, suffix);
            let target = dest.join(&name);
            if manifest.foreign_stem(&target, members, root) {
                return Ok(false);
            }
            if same(file, &name) {
                continue;
            }
            let side = falcon_decode::sidecar_path_for(&target, file.raw);
            if metadata(&target)?.is_some()
                || metadata(&support::part_marker(&target))?.is_some()
                || metadata(&side)?.is_some()
                || metadata(&support::part_marker(&side))?.is_some()
            {
                return Ok(false);
            }
        }
        Ok(true)
    };
    for file in members {
        if let Ok(rel) = file.src.strip_prefix(root) {
            if let Some(suffix) = manifest
                .destinations
                .get(rel)
                .and_then(|name| prior_suffix(file.src, name))
            {
                // This family already has a delivered member. A later conflicting occupant
                // refuses at its exclusive claim; do not split the pair or make another copy.
                return Ok(suffix);
            }
        }
    }
    let plain = OsString::new();
    if available(&plain)? {
        return Ok(plain);
    }
    let folder = origin.file_name().ok_or(ErrorKind::InvalidInput)?;
    for index in 1..=usize::MAX {
        let suffix = folder_suffix(folder, index);
        if available(&suffix)? {
            return Ok(suffix);
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Done,
    Exists,
    Refused,
    Cloud,
    Absent,
}
fn check_source(src: &Path, expected: Option<Stamp>) -> Result<(), Outcome> {
    let current = match metadata(src) {
        Ok(None) => return Err(Outcome::Absent),
        Ok(Some(m)) if is_cloud(&m) => return Err(Outcome::Cloud),
        Ok(Some(m)) if m.is_file() => m,
        _ => return Err(Outcome::Refused),
    };
    if expected.is_some() && stamp(&current) != expected {
        return Err(Outcome::Refused);
    }
    Ok(())
}

impl Member<'_> {
    fn check_listing(&self, dir: &Path) -> Result<(), Outcome> {
        if self.listed_cloud {
            Err(Outcome::Cloud)
        } else if self.expected.is_none() || self.src.parent() != Some(dir) {
            Err(Outcome::Refused)
        } else {
            Ok(())
        }
    }
}

// Check both sources before moving either image or its sidecar. The listing can be
// stale, so use metadata only and keep transfer_one's check at each actual move.
fn pair_ready(dir: &Path, members: &[&Member<'_>], result: &mut FolderResult) -> bool {
    let mut ready = 0;
    for member in members {
        match member.check_listing(dir).and_then(|_| check_source(member.src, member.expected)) {
            Ok(()) => ready += 1,
            Err(Outcome::Cloud) => result.cloud += 1,
            Err(_) => result.refused += 1,
        }
    }
    if ready == members.len() {
        return true;
    }
    result.skipped += ready;
    false
}

fn transfer_one(src: &Path, dest: &Path, moving: bool, expected: Option<Stamp>) -> Outcome {
    if let Err(outcome) = check_source(src, expected) {
        return outcome;
    }
    if !matches!(metadata(&support::part_marker(dest)), Ok(None)) {
        return Outcome::Refused;
    }
    let claimed = match support::claim_new(dest) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return Outcome::Exists,
        Err(_) => return Outcome::Refused,
    };
    if support::transfer_claimed(src, dest, claimed, moving).is_ok() {
        Outcome::Done
    } else {
        let _ = fs::remove_file(dest);
        Outcome::Refused
    }
}
fn moved(src: &Path, dest: &Path, photo: &Path, side: bool) -> Moved {
    Moved {
        from: src.to_owned(),
        to: dest.to_owned(),
        stamp: fs::symlink_metadata(dest).ok().and_then(|m| stamp(&m)),
        side,
        photo: photo.to_owned(),
        returned_photo: None,
    }
}

struct Group<'a> {
    node: &'a Node,
    rows: Vec<usize>,
    dest: PathBuf,
}
fn group_files(
    group: &Group<'_>,
    root: &Path,
    op: Operation,
    cancel: &AtomicBool,
    manifest: &mut Option<Manifest>,
    result: &mut FolderResult,
    progress: Option<&ExportProgress>,
    mut record_move: impl FnMut(Moved),
) {
    let moving = matches!(op, Operation::Move);
    let shared = matches!(op, Operation::Copy(PicksDestination::Root, _));
    let content = match op {
        Operation::Copy(_, content) => content,
        _ => CopyContent::Both,
    };
    let dir = group.node.path.as_path();
    let common_output = !moving && group.dest.parent() == Some(root);
    let record = &group.node.record;
    let mut ready = None;
    for &row in &group.rows {
        // The progress card's count (Copy picks): this photo is done at the end of its turn, however it ends.
        let _done = progress.map(ExportItemDone::new);
        let shot = record.shot(dir, row);
        let stamps = record.file_stamps(row);
        let cloud = record.file_cloud(row);
        let family: Vec<_> = support::copy_files_of(&shot, CopyContent::Both)
            .into_iter()
            .map(|src| {
                let raw = shot.raw.as_ref() == Some(src);
                Member {
                    src,
                    raw,
                    expected: if raw { stamps.1 } else { stamps.0 },
                    listed_cloud: if raw { cloud.1 } else { cloud.0 },
                }
            })
            .collect();
        let members: Vec<_> = family
            .iter()
            .filter(|m| match content {
                CopyContent::Both => true,
                CopyContent::RawOnly => m.raw,
                CopyContent::JpgOnly => !m.raw,
            })
            .collect();
        if members.is_empty() {
            result.skipped += 1;
            continue;
        }
        if cancel.load(Ordering::Relaxed) {
            result.cancelled += members.len();
            continue;
        }
        if dir == group.dest {
            result.already_there += members.len();
            continue;
        }
        if !*ready.get_or_insert_with(|| {
            local_dir(root, dir)
                && group
                    .dest
                    .parent()
                    .is_some_and(|parent| local_dir(root, parent))
                && output_dir(&group.dest).is_ok()
                && (moving || manifest.is_some() || {
                    *manifest = Manifest::open(&group.dest, common_output).ok();
                    manifest.is_some()
                })
        }) {
            result.refused += members.len();
            continue;
        }
        if moving && members.len() > 1 && !pair_ready(dir, &members, result) {
            continue;
        }
        let suffix = if shared {
            match root_suffix(&family, dir, &group.dest, root, manifest.as_ref().unwrap()) {
                Ok(s) => s,
                Err(_) => {
                    result.refused += members.len();
                    continue;
                }
            }
        } else {
            OsString::new()
        };
        for member in members {
            if cancel.load(Ordering::Relaxed) {
                result.cancelled += 1;
                continue;
            }
            if let Err(outcome) = member.check_listing(dir) {
                if outcome == Outcome::Cloud {
                    result.cloud += 1;
                } else {
                    result.refused += 1;
                }
                continue;
            }
            let name = renamed(member.src, &suffix);
            let target = group.dest.join(&name);
            if common_output {
                let book = manifest.as_ref().unwrap();
                let known = name
                    .to_str()
                    .and_then(|n| book.data.sources.get(n))
                    .is_some_and(|p| member.src.strip_prefix(root) == Ok(p.as_path()));
                if !known && book.foreign_stem(&target, &family, root) {
                    result.refused += 1;
                    continue;
                }
            }
            // The progress card's file line (Copy picks): the file in hand, named as Export names the file it works on.
            // Its turn ends with this file's loop pass (its side file included), so with folders copied at once the line
            // never goes on naming a finished file while another is in hand.
            let _turn = progress
                .zip(member.src.file_name())
                .map(|(p, file)| p.begin_file(&file.to_string_lossy()));
            // Tests hold the file here, named on the card and its copy not yet done.
            #[cfg(test)]
            if let (Some(p), Some(file)) = (progress, member.src.file_name()) {
                if let Some(hook) = p.file_in_hand.get() {
                    hook(&file.to_string_lossy());
                }
            }
            let outcome = transfer_one(member.src, &target, moving, member.expected);
            match outcome {
                Outcome::Cloud => {
                    result.cloud += 1;
                    continue;
                }
                Outcome::Exists if !moving => {
                    let data = manifest.as_ref().unwrap();
                    let n = name.to_str().unwrap_or("");
                    let belongs = match data.data.sources.get(n) {
                        Some(p) => member.src.strip_prefix(root) == Ok(p.as_path()),
                        None => !shared,
                    };
                    let target_meta = metadata(&target)
                        .ok()
                        .flatten()
                        .filter(|m| m.is_file() && !is_cloud(m));
                    if belongs
                        && target_meta.is_some_and(|m| {
                            matches!(
                                support::dest_verdict(
                                    false,
                                    Some(m.len()),
                                    member.expected.map(|s| s.0),
                                    data.data.files.get(n).copied()
                                ),
                                support::DestVerdict::Skip
                            )
                        })
                    {
                        result.already_there += 1;
                    } else {
                        result.refused += 1;
                    }
                    continue;
                }
                Outcome::Done => {
                    result.completed += 1;
                    result.pairs.push((member.src.to_owned(), target.clone()));
                }
                _ => {
                    result.refused += 1;
                    continue;
                }
            }
            if moving {
                record_move(moved(member.src, &target, member.src, false));
            } else {
                let origin = common_output.then(|| member.src.strip_prefix(root).unwrap());
                if !manifest.as_mut().unwrap().record(&target, origin) {
                    result.manifest_failed = true;
                }
            }
            let side = falcon_decode::sidecar_path_for(member.src, member.raw);
            let to_side = falcon_decode::sidecar_path_for(&target, member.raw);
            match transfer_one(&side, &to_side, moving, None) {
                Outcome::Absent => {}
                Outcome::Done => {
                    result.side_completed += 1;
                    result.pairs.push((side.clone(), to_side.clone()));
                    if moving {
                        record_move(moved(&side, &to_side, member.src, true));
                    }
                }
                Outcome::Cloud => result.side_cloud += 1,
                Outcome::Exists
                    if !moving
                        && [&side, &to_side].into_iter().all(
                            |p| matches!(metadata(p), Ok(Some(m)) if m.is_file() && !is_cloud(&m)),
                        )
                        && support::side_files_identical(&side, &to_side) => {}
                _ => result.side_refused += 1,
            }
        }
    }
}

pub(super) fn transfer(
    selection: &FileSelection,
    op: Operation,
    root: &Path,
    cancel: &AtomicBool,
    report: &mut FileResult,
    // Copy picks' progress card (`ExportProgress::begin_copy`): each photo of the selection counted done here.
    progress: Option<&ExportProgress>,
    after_group: &(dyn Fn(usize) + Sync),
    mut record_move: impl FnMut(&Node, Moved),
) {
    let snapshot = selection.snapshot();
    let mut rows = BTreeMap::<u32, BTreeSet<usize>>::new();
    for key in selection.keys() {
        if snapshot.folders.get(&key.folder).is_some_and(|n| {
            n.record.len() > key.row as usize && snapshot.included_folders.contains(&key.folder)
        }) {
            rows.entry(key.folder).or_default().insert(key.row as usize);
        } else {
            report.missing_keys += 1;
        }
    }
    if let Some(progress) = progress {
        // The photos there are to copy (the press counted the selection's keys).
        progress.total.store(rows.values().map(BTreeSet::len).sum(), Ordering::Relaxed);
    }
    let groups: Vec<_> = rows
        .into_iter()
        .map(|(folder, rows)| {
            let node = &snapshot.folders[&folder];
            let dest = op.destination(root, &node.path);
            Group {
                node,
                rows: rows.into_iter().collect(),
                dest,
            }
        })
        .collect();
    if matches!(op, Operation::Copy(PicksDestination::EachFolder, _)) {
        let next = AtomicUsize::new(0);
        let results = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..groups.len().min(4) {
                scope.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(g) = groups.get(i) else { break };
                    let (mut result, mut manifest) = (FolderResult::default(), None);
                    group_files(g, root, op, cancel, &mut manifest, &mut result, progress, |_| {});
                    if let Some(m) = manifest {
                        result.manifest_failed |= !m.save(&g.dest);
                    }
                    results
                        .lock()
                        .unwrap()
                        .push((g.node.path.as_ref().clone(), result));
                    after_group(i);
                });
            }
        });
        report.folders.extend(results.into_inner().unwrap());
    } else {
        let mut manifest = None;
        for (i, g) in groups.iter().enumerate() {
            let dir = g.node.path.as_ref().clone();
            let result = report.folders.entry(dir).or_default();
            group_files(g, root, op, cancel, &mut manifest, result, progress, |file| {
                record_move(g.node, file);
            });
            after_group(i);
        }
        if let Some(m) = manifest {
            if !m.save(&root.join(support::PICKS_SUBFOLDER)) {
                for result in report.folders.values_mut().filter(|r| r.completed > 0) {
                    result.manifest_failed = true;
                }
            }
        }
    }
    // The copy has ended: no file in hand, so the card's file line is empty.
    if let Some(progress) = progress {
        progress.set_status("", "");
    }
}

pub(super) fn restore(
    parts: &mut [Part],
    root: &Path,
    cancel: &AtomicBool,
    report: &mut FileResult,
    returned: &mut HashMap<PathBuf, Option<Stamp>>,
    #[cfg(test)] after_moved_file: &(dyn Fn() + Sync),
) {
    for part in parts {
        returned.clear();
        let r = report.folders.entry(part.dir.clone()).or_default();
        let dirs_ok = local_dir(root, &part.dir.join("Rejected"));
        part.files.sort_by_key(|f| f.side);
        // extract_if removes each success before yielding it. If the worker unwinds,
        // refused and unvisited entries are still owned by the caller's record.
        let restored = part.files.extract_if(.., |f| {
            if f.side {
                if let Some(stamp) = returned.get(&f.photo) {
                    f.returned_photo = *stamp;
                }
            }
            let accompanying_photo = || {
                !f.side || f.returned_photo.is_some_and(|expected| {
                    matches!(
                        metadata(&f.photo),
                        Ok(Some(m)) if m.is_file() && !is_cloud(&m) && stamp(&m) == Some(expected)
                    )
                })
            };

            let outcome = if cancel.load(Ordering::Relaxed) {
                if !f.side {
                    r.cancelled += 1;
                } else {
                    r.side_cancelled += 1;
                }
                return false;
            } else if !dirs_ok || f.stamp.is_none() || !accompanying_photo() {
                Outcome::Refused
            } else {
                transfer_one(&f.to, &f.from, true, f.stamp)
            };
            match (outcome, f.side) {
                (Outcome::Done, false) => r.completed += 1,
                (Outcome::Done, true) => r.side_completed += 1,
                (Outcome::Cloud, false) => r.cloud += 1,
                (Outcome::Cloud, true) => r.side_cloud += 1,
                (_, false) => r.refused += 1,
                (_, true) => r.side_refused += 1,
            }
            if outcome == Outcome::Done {
                r.pairs.push((f.to.clone(), f.from.clone()));
            }
            if outcome == Outcome::Done && !f.side {
                let photo_stamp = fs::symlink_metadata(&f.from).ok().and_then(|m| stamp(&m));
                returned.insert(f.from.clone(), photo_stamp);
            }
            outcome == Outcome::Done
        });
        for _ in restored {
            #[cfg(test)]
            after_moved_file();
        }
    }
}

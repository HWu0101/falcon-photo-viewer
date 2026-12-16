//! Naming and per-source accounting for one shared Library export folder.

use super::*;
use crate::{
    identity::primary_path,
    library_files::worker::{folder_suffix, prior_suffix, renamed},
    support::{read_library_web_manifest, WebCollisionNames, WebRootItem, WebRootTarget},
};
use std::{ffi::OsStr, fs};

pub(super) struct RootExport {
    pub(super) destination: PathBuf,
    photos: Vec<RootPhoto>,
}

struct RootPhoto {
    group: usize,
    index: usize,
    target: Option<WebRootTarget>,
}

impl RootExport {
    pub(super) fn prepare(
        root: &Path,
        groups: &mut [Group],
        mut shown: Vec<(usize, usize, usize)>,
        recipe: &ExportRecipe,
        is_cloud: fn(&Path) -> bool,
    ) -> Self {
        let destination = root.join(EXPORT_SUBFOLDER);
        let safe = scan_safe(root, root);
        let mut names = RootNames::new(&destination, safe, is_cloud);
        let local: Vec<_> = groups
            .iter()
            .map(|g| safe && local_dir(root, &g.dir))
            .collect();
        shown.sort_unstable();
        let photos = shown
            .into_iter()
            .map(|(_, group, index)| {
                let g = &mut groups[group];
                let shot = &g.shots[index];
                let target = if local[group] && web_pixel_source(shot, recipe.raw_policy).is_some()
                {
                    let base =
                        web_deliverable_name(&shot.name, recipe.suffix.as_deref(), recipe.format);
                    primary_path(shot).and_then(|source| {
                        let relative = source.strip_prefix(root).ok()?;
                        if source.parent() != Some(g.dir.as_path()) {
                            return None;
                        }
                        names.reserve(&base, relative, g.dir.file_name())
                    })
                } else {
                    None
                };
                g.counts.deliverables += usize::from(target.is_some());
                if target
                    .as_ref()
                    .is_some_and(|t| t.existing.is_some_and(|(len, _)| len > 0))
                {
                    g.counts.collisions += 1;
                }
                RootPhoto {
                    group,
                    index,
                    target,
                }
            })
            .collect();
        Self {
            destination,
            photos,
        }
    }

    pub(super) fn scan_cloud(
        &self,
        root: &Path,
        groups: &mut [Group],
        recipe: &ExportRecipe,
        is_cloud: fn(&Path) -> bool,
        collide: WebCollide,
    ) {
        if !scan_safe(root, root) {
            return;
        }
        let Ok(record_cloud) = web_record_is_cloud(&self.destination, is_cloud) else {
            return;
        };
        let local: Vec<_> = groups.iter().map(|g| local_dir(root, &g.dir)).collect();
        for photo in &self.photos {
            let Some(target) = &photo.target else {
                continue;
            };
            if !local[photo.group] {
                continue;
            }
            groups[photo.group].count_cloud(photo.index, recipe, is_cloud, record_cloud, |_| {
                collide != WebCollide::Overwrite
                    && target.existing.is_some()
                    && fs::symlink_metadata(self.destination.join(&target.name))
                        .is_ok_and(|m| m.is_file())
            });
        }
    }

    pub(super) fn run(
        &self,
        root: &Path,
        groups: &mut [Group],
        reports: &mut BTreeMap<PathBuf, ExportFolderResult>,
        change: &mut DestinationChange,
        recipe: &ExportRecipe,
        cloud: ExportCloud,
        collide: WebCollide,
        is_cloud: fn(&Path) -> bool,
        writer_done: bool,
        quit: &AtomicBool,
        progress: &ExportProgress,
        decode: impl Fn(
            &Shot,
            falcon_decode::Keep,
            WebPixelSource,
            &ExportProgress,
        ) -> raw_export::WebDecodedPixels,
    ) {
        let stopping = || progress.cancel.load(Ordering::Relaxed) || quit.load(Ordering::SeqCst);
        let mut turns = Vec::with_capacity(groups.len());
        let mut downloads = WebDownloads::default();
        for group in groups.iter_mut() {
            if stopping() {
                return;
            }
            let checked = if !writer_done {
                Err(ExportFolderFailure::WriterBarrier)
            } else if !local_dir(root, &group.dir) {
                Err(ExportFolderFailure::Destination(WebFolderFailure::Unsafe))
            } else {
                turns_for(group).map_err(ExportFolderFailure::SavedTurns)
            };
            match checked {
                Ok(deltas) => {
                    turns.push(Some(deltas));
                    if cloud == ExportCloud::Download {
                        downloads.sidecars.extend(group.downloads.sidecars.drain());
                        downloads.record |= group.downloads.record;
                    }
                }
                Err(why) => {
                    reports
                        .get_mut(&group.dir)
                        .unwrap()
                        .refuse(why, group.shots.len(), progress);
                    turns.push(None);
                }
            }
        }

        // Keep the actual write order in the same displayed order used to assign the names.
        let mut items = Vec::with_capacity(self.photos.len());
        let mut owners = Vec::with_capacity(self.photos.len());
        for photo in &self.photos {
            let Some(deltas) = &turns[photo.group] else {
                continue;
            };
            let g = &groups[photo.group];
            let shot = &g.shots[photo.index];
            if cloud == ExportCloud::Download {
                if let Some(path) = g.downloads.sources.get(&photo.index) {
                    downloads.sources.insert(items.len(), path.clone());
                }
            }
            items.push(WebRootItem {
                shot,
                target: photo.target.as_ref(),
                turn: deltas.get(&shot.name).copied().unwrap_or(0),
            });
            owners.push(&g.dir);
        }
        if items.is_empty() || stopping() {
            return;
        }

        let record = self.destination.join(support::EXPORT_MANIFEST_FILE);
        let missing = manifest_missing(&record);
        let no_turns = HashMap::new();
        let run = recipe.web_run(root, &[], &[], &no_turns, collide, is_cloud);
        let batch = WebExportBatch {
            root,
            quit,
            downloads: &downloads,
            shared: Some(&items),
            created_folder: &mut change.created,
            on_item: &mut |index, outcome| reports.get_mut(owners[index]).unwrap().record(outcome),
        };
        match export_web_folder_with_decoder(run, progress, decode, Some(batch)) {
            Ok(done) => {
                for report in reports.values_mut() {
                    report.manifest_failed = !done.manifest_saved;
                }
                change.added_record = manifest_added(&record, missing, done.manifest_saved);
            }
            Err(why) => {
                // The destination can fail after skips, before any photo is decoded.
                for (group, turns) in groups.iter().zip(&turns) {
                    if turns.is_some() {
                        reports.get_mut(&group.dir).unwrap().refuse(
                            ExportFolderFailure::Destination(why.clone()),
                            group.shots.len(),
                            progress,
                        );
                    }
                }
            }
        }
    }
}

struct RootNames<'a> {
    dir: &'a Path,
    prior_names: HashMap<PathBuf, Vec<String>>,
    occupied: WebCollisionNames,
    reserved: HashSet<String>,
}

impl<'a> RootNames<'a> {
    fn new(dir: &'a Path, safe: bool, is_cloud: fn(&Path) -> bool) -> Self {
        let mut prior_names = HashMap::<PathBuf, Vec<String>>::new();
        let mut occupied = WebCollisionNames::default();
        if safe {
            if matches!(web_record_is_cloud(dir, is_cloud), Ok(false)) {
                if let Ok(record) = read_library_web_manifest(dir, false) {
                    for (name, source) in record.sources {
                        if record.files.contains_key(&name) {
                            prior_names.entry(source).or_default().push(name);
                        }
                    }
                }
            }
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    occupied.insert(entry.file_name().to_string_lossy().into_owned());
                }
            }
        }
        Self {
            dir,
            prior_names,
            occupied,
            reserved: HashSet::new(),
        }
    }

    fn reserve(
        &mut self,
        base: &str,
        source: &Path,
        folder: Option<&OsStr>,
    ) -> Option<WebRootTarget> {
        // An earlier recorded name has priority over an unused bare name, even if the order
        // changed since that export. Match this exact name family so PNGs and other presets
        // keep independent names for the same source photo.
        let prior = self
            .prior_names
            .get(source)
            .into_iter()
            .flatten()
            .find_map(|name| {
                let suffix = prior_suffix(Path::new(base), name)?;
                if !suffix.is_empty() {
                    let tag = folder_suffix(folder?, 1);
                    let rest = suffix.to_str()?.strip_prefix(tag.to_str()?)?;
                    if !rest.is_empty()
                        && rest
                            .strip_prefix(' ')
                            .and_then(|n| n.parse::<usize>().ok())
                            .is_none_or(|n| n < 2)
                    {
                        return None;
                    }
                }
                if self.reserved.contains(&name.to_lowercase()) {
                    return None;
                }
                let meta = fs::symlink_metadata(self.dir.join(name)).ok()?;
                Some((name.clone(), Some(WebRootTarget::stamp(&meta)?)))
            });
        let (name, existing) = if let Some(prior) = prior {
            prior
        } else if self.available(base)? {
            (base.to_owned(), None)
        } else {
            let folder = folder?;
            let mut index = 1usize;
            loop {
                let name = renamed(Path::new(base), &folder_suffix(folder, index))
                    .to_string_lossy()
                    .into_owned();
                if self.available(&name)? {
                    break (name, None);
                }
                index = index.checked_add(1)?;
            }
        };
        self.reserved.insert(name.to_lowercase());
        Some(WebRootTarget {
            name,
            source: source.to_owned(),
            existing,
        })
    }

    fn available(&self, name: &str) -> Option<bool> {
        if self.reserved.contains(&name.to_lowercase()) {
            return Some(false);
        }
        let mut accessible = true;
        let occupied =
            self.occupied
                .contains(name, || match fs::symlink_metadata(self.dir.join(name)) {
                    Ok(_) => true,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => false,
                    Err(_) => {
                        accessible = false;
                        false
                    }
                });
        accessible.then_some(!occupied)
    }
}

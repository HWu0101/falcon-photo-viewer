//! A reveal adds one level of siblings around the retained Library order. The Library's
//! own snapshot remains its return address. New folders have independent, immutable row slots.
use super::*;

use crate::{
    folder_facts::Folder,
    roll_model::{FolderOrder, MergeLayer, PhotoSort},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::OnceLock,
};

pub(in crate::library_open) struct Family {
    pub branch: PathBuf,
    pub was_holder: bool,
    pub rows: Arc<[Folder]>,
    pub registry: Arc<std::sync::Mutex<crate::identity::Folders>>,
    pub hide_helpers: bool,
}

// Match the panel's component comparison, including a differently capitalized Windows open.
fn panel_path(path: &Path) -> std::borrow::Cow<'_, Path> {
    #[cfg(windows)]
    {
        PathBuf::from(path.to_string_lossy().to_lowercase()).into()
    }
    #[cfg(not(windows))]
    {
        path.into()
    }
}

struct FolderRun {
    id: usize,
    place: Arc<[Arc<str>]>,
}

pub(super) struct Growth {
    base: Arc<Source>,
    additions: Vec<Arc<Source>>,
    // Innermost reveal first. Each level lists just the panel's direct children.
    levels: Vec<Arc<[PathBuf]>>,
    heading_root: Option<PathBuf>,
    runs: HashMap<u32, FolderRun>,
}

impl Growth {
    pub(super) fn overview_root(&self) -> &Path {
        self.heading_root.as_deref().unwrap_or_else(|| self.base.original.folders[&0].path.as_path())
    }
}

impl Source {
    pub(in crate::library_open) fn prepare_order(&self, layer: MergeLayer, sort: Option<PhotoSort>,
        folder_order: FolderOrder, shared: Option<Arc<RollSnapshot>>, cancelled: &dyn Fn() -> bool) -> Arc<Self> {
        match &self.growth {
            Some(growth) => growth.reordered(layer, sort, folder_order, shared, cancelled),
            None => self.reordered(layer, sort, folder_order, shared),
        }
    }

    pub(in crate::library_open) fn grown(
        self: &Arc<Self>,
        family: Family,
        control: &falcon_decode::walk::WalkControl,
    ) -> Arc<Self> {
        let Some(parent) = family.branch.parent() else { return self.clone() };
        if family.rows.len() < 2 {
            return self.clone();
        }
        let mut growth = self.growth.as_ref().map_or_else(
            || Growth { base: self.clone(), additions: Vec::new(), levels: Vec::new(), heading_root: None, runs: HashMap::new() },
            |previous| previous.with_sources(),
        );
        let paths: Arc<[PathBuf]> = family.rows.iter().map(|r| r.path.clone()).collect();
        let Some(branch) = paths.iter().find(|p| crate::row_menu::same_folder(p, &family.branch)).cloned()
        else {
            return self.clone();
        };
        let depth = family.branch.components().count();
        let at = growth.levels.partition_point(|level| level[0].components().count() > depth);
        growth.levels.insert(at, paths);

        let known: HashSet<_> = self.folders().values().map(|n| panel_path(&n.path)).collect();
        let parent_tags = self.node(parent).map_or(falcon_decode::dir_class::Tags::NONE, |n| n.record.tags);
        // Keep parent-before-child walk numbers for subtree ordering. The original walk
        // grows from zero; revealed trees occupy a separate consecutive range.
        let mut first = self.folders().last_key_value().map_or(0, |(&ix, _)| ix + 1).max(1 << 31);
        for row in family.rows.iter() {
            if control.cancelled() { return self.clone(); }
            let holder = crate::row_menu::same_folder(&row.path, &branch);
            if !row.readable || row.cloud || known.contains(&panel_path(&row.path)) || (holder && !family.was_holder) {
                continue;
            }
            let tree = crate::roll_model::RevealTree { first, registry: &family.registry,
                cut: self.original.cut, parent_tags, control };
            let nodes = tree.read(&row.path, holder);
            if control.cancelled() { return self.clone(); }
            let Some(last) = nodes.iter().map(|n| n.ix).max() else { continue };
            first = last + 1;
            let layer = growth.layer_at(&row.path, self.layer);
            growth.additions.push(Source::new(crate::roll_model::revealed_snapshot(
                nodes, layer, self.photo_sort(), self.folder_order, self.original.cut, family.hide_helpers, &|| control.cancelled(),
            )));
        }
        growth.compose()
    }
}

impl Growth {
    /// Keep the merge boundary at the chosen depth even when another reveal goes a level up.
    fn layer_at(&self, root: &Path, layer: MergeLayer) -> MergeLayer {
        let depth = self.base.original.folders[&0].path.components().count();
        MergeLayer(layer.0.map(|n| {
            let relative = (depth + usize::from(n.get())).saturating_sub(root.components().count());
            std::num::NonZeroU8::new(relative.clamp(1, u8::MAX.into()) as u8).unwrap()
        }))
    }

    fn with_sources(&self) -> Self {
        Self {
            base: self.base.clone(),
            additions: self.additions.clone(),
            levels: self.levels.clone(),
            heading_root: None,
            runs: HashMap::new(),
        }
    }

    pub(super) fn reordered(
        &self,
        layer: MergeLayer,
        sort: Option<PhotoSort>,
        folder_order: FolderOrder,
        shared: Option<Arc<RollSnapshot>>,
        cancelled: &dyn Fn() -> bool,
    ) -> Arc<Source> {
        let mut next = self.with_sources();
        next.base = self.base.reordered(layer, sort, folder_order, shared);
        for source in &mut next.additions {
            let root = &source.original.folders.first_key_value().unwrap().1.path;
            let local_layer = self.layer_at(root, layer);
            if source.layer != local_layer || source.folder_order != folder_order || sort.is_some() {
                let mut folders = source.folders().clone();
                if crate::roll_model::read_revealed_dates(&mut folders, |node, row| source.ranks().contains_key(&PhotoKey { folder: node.ix, row: row as u32 }),
                    sort.unwrap_or(source.photo_sort()), folder_order, cancelled) {
                    // Retain revised row slots, marks and the exact membership of the working list.
                    let (photos, ranks) = source.revision.as_ref().map_or_else(
                        || (source.order().photos.clone(), source.order().ranks.clone()),
                        |r| (r.photos.clone(), r.ranks.clone()));
                    *source = Arc::new(Source { growth: None, original: source.original.clone(),
                        revision: Some(Revision { multiple: source.multiple(), photos, ranks, folders }),
                        ordered: source.ordered.clone(), layer: source.layer, folder_order: source.folder_order,
                        folder_sort: source.folder_sort, adoptions: source.adoptions.clone(), runs: source.runs.clone() });
                }
                if cancelled() { break; }
                *source = source.reordered(local_layer, sort, folder_order, None);
            }
        }
        next.compose()
    }

    pub(super) fn followed(&self, snapshot: Arc<RollSnapshot>, joining: bool) -> Arc<Source> {
        let mut next = self.with_sources();
        next.base = self.base.followed(snapshot, joining);
        next.compose()
    }

    pub(super) fn revised(&self, update: &Update) -> Arc<Source> {
        let mut next = self.with_sources();
        if let Some(source) = next
            .additions
            .iter_mut()
            .chain(std::iter::once(&mut next.base))
            .find(|s| s.node(&update.dir).is_some())
        {
            *source = source.revised(update);
        }
        next.compose()
    }

    pub(super) fn run(&self, folder: u32) -> Option<(usize, &Arc<[Arc<str>]>)> {
        self.runs.get(&folder).map(|run| (run.id, &run.place))
    }

    pub(super) fn photo_sort(&self) -> PhotoSort {
        self.base.photo_sort()
    }

    fn compose(mut self) -> Arc<Source> {
        let mut photos: Vec<PhotoKey> = Vec::new();
        let mut folders = BTreeMap::new();
        let mut inner_runs = HashMap::new();
        let external: HashSet<_> =
            self.additions.iter().flat_map(|s| s.folders().values().map(|n| n.record.folder)).collect();
        let mut owners = HashSet::new();
        for (part, source) in std::iter::once(&self.base).chain(&self.additions).enumerate() {
            source.prepare_runs();
            for (&ix, node) in source.folders() {
                // A later publication may discover a sibling that the panel already listed.
                // Retain the revealed keys for that owner until this browsing session ends.
                if part == 0 && external.contains(&node.record.folder) {
                    continue;
                }
                if !owners.insert(node.record.folder) {
                    continue;
                }
                let inner = (source.original.cut == Cut::Folder).then(|| source.run(ix)).flatten();
                inner_runs.insert(ix, (part, inner.map(|(id, _)| id), inner.map(|(_, place)| place.clone())));
                folders.insert(ix, node.clone());
            }
            photos.extend(
                source
                    .photos()
                    .iter()
                    .filter(|p| inner_runs.get(&p.folder).is_some_and(|(i, _, _)| *i == part)),
            );
        }
        let member_paths: Vec<_> = folders.iter().map(|(&ix, n)| (ix, panel_path(&n.path))).collect();
        let mut memberships: HashMap<u32, Vec<Option<usize>>> = HashMap::new();
        for level in &self.levels {
            let paths: HashMap<_, usize> =
                level.iter().enumerate().map(|(i, p)| (panel_path(p), i)).collect();
            let groups: HashMap<u32, usize> = member_paths
                .iter()
                .filter_map(|(ix, path)| Some((*ix, path.ancestors().find_map(|p| paths.get(p).copied())?)))
                .collect();
            // A level with only one photo-bearing branch cannot create a new boundary.
            // In particular an empty neighbour must not regroup an interleaved Timeline.
            let mut shown = photos.iter().filter_map(|p| groups.get(&p.folder));
            let spreads = shown.next().is_some_and(|first| shown.any(|group| group != first));
            for &ix in folders.keys() {
                memberships.entry(ix).or_default().push(groups.get(&ix).copied().filter(|_| spreads));
            }
            if !spreads { continue; }
            if let Some(parent) = level.first().and_then(|p| p.parent()).filter(|p|
                panel_path(&self.base.original.folders[&0].path).starts_with(panel_path(p).as_ref())) {
                self.heading_root = Some(parent.to_owned());
            }
            let mut blocks = vec![Vec::new(); level.len()];
            let mut rest = Vec::with_capacity(photos.len());
            let mut insert = None;
            for key in photos {
                if let Some(&group) = groups.get(&key.folder) {
                    insert.get_or_insert(rest.len());
                    blocks[group].push(key);
                } else {
                    rest.push(key);
                }
            }
            let tail = rest.split_off(insert.unwrap_or(rest.len()));
            rest.extend(blocks.into_iter().flatten());
            rest.extend(tail);
            photos = rest;
        }
        drop(member_paths);
        let mut ids = HashMap::new();
        for (ix, (part, inner, place)) in inner_runs {
            let scope = memberships.remove(&ix).unwrap_or_default();
            let branches = scope.iter().zip(&self.levels).filter_map(|(i, paths)| i.map(|i| &paths[i]));
            let base_root = self.base.original.folders[&0].path.as_path();
            let root = if part == 0 { base_root } else {
                self.additions[part - 1].original.folders.first_key_value().unwrap().1.path.as_path()
            };
            let mut destination = place.iter().flat_map(|names| names.iter())
                .fold(root.to_owned(), |p, n| p.join(n.as_ref()));
            let mut top = if destination.starts_with(base_root) {
                base_root
            } else {
                destination.parent().unwrap_or(&destination)
            }
            .to_owned();
            for branch in branches {
                if panel_path(branch).starts_with(panel_path(&destination).as_ref()) {
                    destination.clone_from(branch);
                }
                if let Some(parent) = branch.parent() {
                    if panel_path(&top).starts_with(panel_path(parent).as_ref()) {
                        top = parent.to_owned();
                    }
                }
            }
            let names: Arc<[Arc<str>]> = destination
                .iter()
                .skip(top.iter().count())
                .map(|name| Arc::from(name.to_string_lossy().as_ref()))
                .collect();
            let names = if names.is_empty() {
                Arc::from([Arc::from(
                    destination.file_name().unwrap_or(destination.as_os_str()).to_string_lossy().as_ref(),
                )])
            } else {
                names
            };
            let id = ids.len();
            let run = *ids.entry((part, inner, scope)).or_insert(id);
            self.runs.insert(ix, FolderRun { id: run, place: names });
        }
        let ranks = photos.iter().enumerate().map(|(i, &key)| (key, i)).collect();
        let revision = Revision {
            multiple: crate::roll_model::multiple_photo_folders(&photos),
            photos: Arc::new(photos),
            ranks: Arc::new(ranks),
            folders,
        };
        Arc::new(Source {
            original: self.base.original.clone(),
            revision: Some(revision),
            ordered: None,
            folder_sort: self.base.folder_sort,
            layer: self.base.layer,
            folder_order: self.base.folder_order,
            adoptions: None,
            runs: Arc::new(OnceLock::new()),
            growth: Some(self),
        })
    }
}

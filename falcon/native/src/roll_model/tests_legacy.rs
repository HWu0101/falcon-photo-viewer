//! Frozen ce6586d Folder builder, used to check the original chronological order of merged runs.
//! Only method naming/visibility and new field initializers were adapted for the test API.
use super::*;
impl Core {
    pub(super) fn legacy_build(&mut self) -> RollSnapshot {
        if let Cut::Timeline(level) = self.cut { return self.build_timeline(level); }
        #[cfg(test)]
        count_model_rows(self.nodes.values().map(|n| n.record.len()).sum());
        let before_settled = self.settled.len();
        let groups = self.folder_groups();
        // Settle all groups before choosing whether the order needs rebuilding.
        for (root, members) in &groups {
            let root = *root;
            let complete = root == 0 || members.iter().map(|ix| self.nodes[ix].children).sum::<usize>() == members.len() - 1;
            let included: Vec<_> = members.iter().map(|ix| &self.nodes[ix]).filter(|n| self.included(n)).collect();
            if complete && !included.is_empty() && included.iter().all(|n| (0..n.record.len()).all(|i| {
                n.record.date(i) != DateSlot::Unread || { let (j, r) = n.record.file_cloud(i); j && r }
            })) { self.settled.insert(root); }
        }
        let rebuild = self.order_dirty || self.cached_order.is_none() || self.settled.len() != before_settled;
        // Compare folder names once, not again for each equal-second pair in a burst.
        let mut folder_order: Vec<_> = self.nodes.keys().copied().collect();
        folder_order.sort_by(|a, b| crate::support::natural_name_cmp(
            &self.nodes[a].path.to_string_lossy(), &self.nodes[b].path.to_string_lossy(),
        ).then_with(|| self.nodes[a].path.cmp(&self.nodes[b].path)));
        let folder_order: HashMap<_, _> = folder_order.into_iter().enumerate().map(|(rank, ix)| (ix, rank)).collect();
        let mut photos = Vec::new();
        let mut owners = Vec::new();
        let mut slices = Vec::new();
        for (root, members) in groups {
            let settled = self.settled.contains(&root);
            for exports in [false, true] {
                let folders: Vec<_> = members
                    .iter()
                    .copied()
                    .filter(|ix| {
                        self.included(&self.nodes[ix])
                            && self.nodes[ix].record.tags.contains(Tags::EXPORT) == exports
                    })
                    .collect();
                if folders.is_empty()
                    || (root == 0
                        && folders.iter().all(|ix| {
                            self.nodes[ix].record.len() == 0
                                && self.nodes[ix].record.state == FolderState::Complete
                        }))
                {
                    continue;
                }
                let start = photos.len();
                let mut keys = Vec::new();
                let mut span: Option<(i64, i64)> = None;
                for &ix in &folders {
                    let n = &self.nodes[&ix];
                    for row in 0..n.record.len() {
                        if self.hide_helpers && n.record.hidden_system(row) {
                            continue;
                        }
                        let date = match n.record.date(row) {
                            DateSlot::Known(t) => Some(t),
                            _ => None,
                        };
                        if let Some(t) = date {
                            span = Some(span.map_or((t, t), |(a, b)| (a.min(t), b.max(t))));
                        }
                        let time = if settled {
                            date.unwrap_or(n.absent_time(row))
                        } else {
                            n.fallback[row]
                        };
                        if rebuild { keys.push((
                            time,
                            folder_order[&ix],
                            PhotoKey {
                                folder: ix,
                                row: row as u32,
                            },
                        )); }
                    }
                }
                keys.sort_unstable_by_key(|k| *k);
                for (_, _, key) in keys {
                    owners.push(self.nodes[&key.folder].record.folder);
                    photos.push(key);
                }
                let root_node = &self.nodes[&root];
                let name: Arc<str> = Arc::from(
                    root_node
                        .path
                        .file_name()
                        .unwrap_or(root_node.path.as_os_str())
                        .to_string_lossy()
                        .as_ref(),
                );
                let states = folders
                    .iter()
                    .map(|ix| (*ix, self.nodes[ix].record.state))
                    .collect();
                slices.push(Slice {
                    root,
                    name,
                    merged: root != 0, place: Arc::from([]),
                    category: if exports { Category::Exports } else { Category::Own }, holder: None, parts: Arc::from([]),
                    shape: Shape::Combined,
                    ranks: start..photos.len(),
                    folders,
                    date_span: span,
                    dates_settled: settled,
                    states,
                });
            }
        }
        let order = if rebuild {
            self.order_builds += 1;
            let ranks = photos.iter().enumerate().map(|(i, k)| (*k, i)).collect();
            let folder_slices = Arc::new(slices.iter().enumerate().flat_map(|(i, slice)|
                slice.folders.iter().map(move |&folder| (folder, i))).collect());
            RollOrder { multiple_photo_folders: multiple_photo_folders(&photos), photos: Arc::new(photos), owners: Arc::new(owners), ranks: Arc::new(ranks), slices, folder_slices, timeline: None }
        } else {
            let mut order = self.cached_order.as_ref().unwrap().clone();
            for (old, new) in order.slices.iter_mut().zip(slices) {
                old.date_span = new.date_span;
                old.dates_settled = new.dates_settled;
                old.states = new.states;
            }
            order
        };
        self.order_dirty = false;
        self.cached_order = Some(order.clone());
        self.folder_generation = self.generation;
        let layout = FixedCells::new(
            self.width,
            self.size,
            &order.slices.iter().map(|s| s.ranks.clone()).collect::<Vec<_>>(),
        );
        self.revision += 1;
        RollSnapshot {
            revision: self.revision, layout: CutLayout::Cells(layout),
            review_counts: Default::default(), review_list: Default::default(),
            content: Arc::new(SnapshotContent {
                folder_sort: (crate::support::SortMethod::Name, false), folder_order: self.folder_order,
                order, cut: self.cut, merge_layer: self.merge_layer,
                helper_exclusions: self.helper_exclusions(), date_progress: DateProgress::default(), folders: self.nodes.clone(),
                owner_folders: self.owner_folders.clone(),
                progress: self.progress, failed_folders: self.failed_folders(), date_reorders: self.settled.len(),
                included_folders: self.included_folders(), order_builds: self.order_builds, expanded: self.expanded.clone(),
                retained_adoptions: None,
            }),
        }
    }
}

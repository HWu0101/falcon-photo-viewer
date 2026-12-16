//! Folder discovery and photo ordering for a neighbouring shoot added from the Folders panel.
use super::*;
use crate::read_scheduler::{ReadClass, ReadWake, SessionDrive};
use std::path::Path;

/// A neighbour uses the normal Library walk, including its cloud, link and timeout rules.
pub(crate) struct RevealTree<'a> {
    pub(crate) first: u32,
    pub(crate) registry: &'a Mutex<crate::identity::Folders>,
    pub(crate) cut: Cut,
    pub(crate) parent_tags: Tags,
    pub(crate) control: &'a WalkControl,
}
impl RevealTree<'_> {
    pub(crate) fn read(&self, path: &Path, holder: bool) -> Vec<Node> {
        let Some(tags) = crate::folder_facts::revealed_tags(path, self.parent_tags, &|| self.control.cancelled())
        else {
            return Vec::new();
        };
        let mut nodes = Vec::new();
        let drive = SessionDrive::new(path.to_owned());
        let scheduler = drive.scheduler();
        let mut control = self.control.clone();
        control.share_listing_slots(scheduler.listing_slots());
        let mut cache = crate::support::date_cache_read::Reader::new(scheduler);
        let cancelled = || self.control.cancelled();
        cache.ancestors(path, &cancelled);
        let mut receive = |result: FolderResult| {
            if holder && result.parent.is_some() {
                return;
            }
            let (mut prepared, paths) = Prepared::from_walk(result, true);
            if prepared.record.state == FolderState::Complete {
                cache.folder_paths(&prepared.path, &mut prepared.record, &paths, &cancelled);
            }
            prepared.ix += self.first;
            prepared.parent = prepared.parent.map(|p| p + self.first);
            let owner = self.registry.lock().unwrap().intern(&prepared.path.to_string_lossy());
            let node = prepared.with_owner(owner);
            if node.record.len() != 0 && included_folder_kind(node.record.tags, self.cut) {
                if let crate::review_peek::ReviewPeek::Known { snapshot, .. } =
                    crate::review_peek::review_peek(&node.path)
                {
                    for (name, saved) in snapshot.photos {
                        if let Some(row) = node.record.named_row(&name) {
                            node.record.set_marks(
                                row as usize,
                                saved.rating.min(5) | (u8::from(saved.flag) << 3) | (u8::from(saved.reject) << 4),
                            );
                        }
                    }
                }
            }
            nodes.push(node);
        };
        // A higher holder's children already belong to the previously shown families.
        let lister = Arc::new(RevealLister {
            holder: holder.then(|| path.to_owned()),
        });
        let config = crate::roll_view::app_walk_config();
        let end = walk::walk_classified(lister.clone(), path, tags, &config, &control, &mut receive, &|_| {});
        take_in::finish(lister, end, &config, &control, receive);
        nodes
    }
}
struct RevealLister {
    holder: Option<PathBuf>,
}
impl Lister for RevealLister {
    fn should_list(&self, path: &Path) -> bool {
        self.holder.as_deref().is_none_or(|p| p == path)
    }
    fn list(
        &self,
        path: &Path,
        markers: &[&str],
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> std::io::Result<falcon_decode::WalkListing> {
        // Recheck the directory itself when the walker reaches it. A provider may have
        // freed it since its parent was listed.
        walk::DiskLister.stamp(path)?;
        walk::DiskLister.list(path, markers, cancelled)
    }
    fn root(&self, path: &Path) -> walk::RootFacts {
        walk::DiskLister.root(path)
    }
}

/// Resolve only the local dates needed by this explicit order. A revealed shoot has no live
/// roll of its own to deliver quiet reads later. Use the Library head service for the photo
/// and its RAW partner, including both listing and fresh cloud checks. A cached answer is final.
pub(crate) fn read_revealed_dates(
    nodes: &mut BTreeMap<u32, Node>,
    visible: impl Fn(&Node, usize) -> bool,
    sort: PhotoSort,
    folder_order: FolderOrder,
    cancelled: &dyn Fn() -> bool,
) -> bool {
    if sort.0 != crate::support::SortMethod::Taken && !folder_order.uses_capture(sort.0) {
        return false;
    }
    let mut service = None;
    let mut changed = false;
    for node in nodes.values_mut() {
        for start in (0..node.record.len()).step_by(256) {
            if cancelled() {
                return changed;
            }
            let rows = (start..(start + 256).min(node.record.len())).filter(|&row| {
                !node.record.picture_cloud(row) && node.record.date(row) == DateSlot::Unread && visible(node, row)
            });
            let mut rows = rows.peekable();
            if rows.peek().is_none() {
                continue;
            }
            let heads = service.get_or_insert_with(|| {
                let mut heads = crate::head_service::HeadService::on(
                    SessionDrive::new((*node.path).clone()).scheduler(),
                    true,
                    Arc::new(falcon_decode::head::read_file_facts),
                    Arc::new(falcon_decode::file_is_cloud_placeholder),
                );
                let worker = std::thread::current();
                let wake = ReadWake::default();
                wake.bind(Arc::new(move || worker.unpark()));
                heads.wake_with(wake);
                heads
            });
            for row in rows {
                let key = PhotoKey {
                    folder: node.ix,
                    row: row as u32,
                };
                heads.request(key, ReadClass::Date, &node.record, &node.path, node.ix);
            }
            while !heads.idle() {
                if cancelled() {
                    heads.cancel();
                    return changed;
                }
                heads.drain_facts(&mut |key, date, shape, _| {
                    let record = Arc::make_mut(&mut node.record);
                    record.set_date(key.row as usize, date);
                    record.set_aspect(key.row as usize, shape);
                    changed = true;
                });
                if !heads.idle() {
                    std::thread::park_timeout(std::time::Duration::from_millis(20));
                }
            }
        }
        node.record_listing_date_readiness();
    }
    changed
}

/// Each newly revealed shoot gets the same cut and sort as the tree the person opened.
pub(crate) fn revealed_snapshot(
    nodes: Vec<Node>,
    layer: MergeLayer,
    sort: PhotoSort,
    order: FolderOrder,
    cut: Cut,
    hide_helpers: bool,
    cancelled: &dyn Fn() -> bool,
) -> Arc<RollSnapshot> {
    let mut core = Core::new(1.0, CellSize::MEDIUM);
    core.cut = cut;
    core.merge_layer = layer;
    core.folder_sort = sort;
    core.folder_order = order;
    if matches!(cut, Cut::Timeline(_)) {
        core.set_timeline_sort(sort);
    }
    core.hide_helpers = hide_helpers;
    core.progress = Progress::Finished;
    let mut nodes: BTreeMap<_, _> = nodes.into_iter().map(|n| (n.ix, n)).collect();
    read_revealed_dates(
        &mut nodes,
        |n, row| core.included(n) && !(hide_helpers && n.record.hidden_system(row)),
        sort,
        order,
        cancelled,
    );
    for node in nodes.into_values() {
        core.install(node);
    }
    Arc::new(core.build())
}

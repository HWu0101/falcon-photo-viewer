//! A retained displayed order plus worker-side listing revisions. Photo keys keep their original
//! row slots: deleting a file removes its rank, and recovering it reuses that slot. The original
//! roll snapshot supplies its own return ranks. A matching Timeline, Date taken or Rating publication replaces that snapshot;
//! ranks from a member folder's separate listing revision are never paired with it.
use super::*;
use crate::{identity::{ShotId,ShotIndex}, library_record::{FolderRecord,FileFacts}};
use crate::roll_model::{RetainedAdoptions, RetainedFolderOrder};
use std::collections::HashMap;
use std::sync::OnceLock;

#[path = "reveal.rs"]
mod reveal;
pub(super) use reveal::Family;

pub(super) struct Source {
    growth: Option<reveal::Growth>,
    pub(super) original: Arc<RollSnapshot>,
    revision: Option<Revision>,
    // Working run boundaries and ranks after an order pick. The original remains the return point.
    ordered: Option<Arc<crate::roll_model::RollOrder>>,
    folder_sort: crate::roll_model::PhotoSort,
    pub(super) folder_order: crate::roll_model::FolderOrder,
    pub(super) layer: crate::roll_model::MergeLayer,
    adoptions: Option<RetainedAdoptions>,
    // Built only by preparation on the opening worker. Listing revisions retain the original
    // run membership: their changed ranks must never be read against the old slice ranges.
    runs: Arc<OnceLock<HashMap<u32, usize>>>,
}
struct Revision { multiple: bool, photos: Arc<Vec<PhotoKey>>, ranks: Arc<HashMap<PhotoKey,usize>>, folders: BTreeMap<u32,Node> }
pub(super) struct Update {
    pub(super) dir: PathBuf,
    pub(super) shots: Arc<Vec<Shot>>,
    pub(super) stamps: ListingStamps,
    pub(super) member_listing: Option<Box<MemberListing>>,
    /// Some means the ordinary one-folder landing has already happened synchronously.
    pub(super) installed: Option<Arc<ShotIndex>>,
    pub(super) current: Option<String>,
    pub(super) anchor: Option<PhotoKey>,
    pub(super) departed: Vec<ShotId>,
    pub(super) reread: bool,
    pub(super) compared_other: Option<PhotoKey>,
}
impl Source {
    pub(super) fn new(original: Arc<RollSnapshot>) -> Arc<Self> {
        Arc::new(Self {growth:None,layer:original.merge_layer,folder_order:original.folder_order,folder_sort:original.folder_sort,
            adoptions:original.retained_adoptions.clone(),original,revision:None,ordered:None,runs:Arc::new(OnceLock::new())})
    }
    pub(super) fn overview_root(&self) -> &std::path::Path {
        self.growth.as_ref().map_or_else(|| self.original.folders[&0].path.as_path(), |g| g.overview_root())
    }
    fn order(&self) -> &crate::roll_model::RollOrder {
        self.ordered.as_deref().unwrap_or(&self.original.order)
    }
    pub(super) fn photo_sort(&self) -> crate::roll_model::PhotoSort {
        self.growth.as_ref().map_or_else(|| self.order().timeline.as_ref().map_or(self.folder_sort, |t| t.sort()), |g| g.photo_sort())
    }
    pub(super) fn multiple(&self) -> bool {
        self.revision.as_ref().map_or(self.order().multiple_photo_folders, |r| r.multiple)
    }

    /// Take the roll worker's order when both views have the same records and visible membership.
    /// A list with a newer member scan or an older walk keeps its own photos and row slots.
    pub(super) fn reordered(&self, layer: crate::roll_model::MergeLayer, sort: Option<crate::roll_model::PhotoSort>, folder_order: crate::roll_model::FolderOrder, shared: Option<Arc<RollSnapshot>>) -> Arc<Self> {
        let folder_sort = if self.original.cut == Cut::Folder { sort.unwrap_or(self.folder_sort) } else { self.folder_sort };
        let timeline_sort = self.order().timeline.as_ref().map(|t| sort.unwrap_or(t.sort()));
        let shared = shared.filter(|s| self.revision.is_none() && s.merge_layer == layer && s.folder_order == folder_order && s.folder_sort == folder_sort && s.cut == self.original.cut
            && s.expanded == self.original.expanded
            && s.order.timeline.as_ref().map(|t| t.sort()) == timeline_sort
            && s.order.photos.len() == self.photos().len() && s.folders.len() == self.folders().len()
            && s.folders.iter().all(|(ix, n)| self.folders().get(ix).is_some_and(|old| Arc::ptr_eq(&n.record, &old.record))));
        let adoptions = if let Some(shared) = &shared {
            shared.retained_adoptions.clone()
        } else {
            self.adoptions.as_ref().map(|facts| facts.reordered(self.folder_order, folder_order, self.folder_sort, folder_sort))
        };
        let order = if let Some(s) = shared {
            s.order.clone()
        } else if self.original.cut == Cut::Folder {
            crate::roll_model::retained_order(self.folders(), |key| self.ranks().contains_key(&key), layer, folder_sort, folder_order,
                RetainedFolderOrder { snapshot: &self.original, expanded: &self.original.expanded, adoptions: adoptions.as_ref(),
                    previous: (self.layer == layer && self.folder_sort == folder_sort).then(|| self.order()) })
        } else if let (Cut::Timeline(level), Some(sort)) = (self.original.cut, timeline_sort.filter(|_| sort.is_some())) {
            crate::roll_model::retained_timeline_order(self.folders(), self.ranks(), sort, level)
        } else {
            self.order().clone()
        };
        // Member scans keep their working records. Timeline keeps its working ranks as well.
        let revision = self.revision.as_ref().map(|r| {
            let (photos, ranks) = if self.original.cut == Cut::Folder || sort.is_some() {
                (order.photos.clone(), order.ranks.clone())
            } else { (r.photos.clone(), r.ranks.clone()) };
            Revision { multiple: r.multiple, photos, ranks, folders: r.folders.clone() }
        });
        Arc::new(Self {growth:None, original: self.original.clone(), ordered: Some(Arc::new(order)), layer, folder_sort, folder_order, adoptions,
            revision, runs: Arc::new(OnceLock::new()) })
    }
    /// Follow a newer publication of the same walk. A passive member rescan owns its file
    /// listing until the next walk. Do not bring deleted files back or lose newly created ones.
    pub(super) fn followed(&self, snapshot: Arc<RollSnapshot>, joining: bool) -> Arc<Self> {
        if let Some(growth) = &self.growth { return growth.followed(snapshot, joining); }
        let mut ordered = None;
        let adoptions = snapshot.retained_adoptions.clone();
        let revision = self.revision.as_ref().map(|working| {
            let mut folders = snapshot.folders.clone();
            let mut changed = HashSet::new();
            for (&ix, node) in &working.folders {
                if self.original.folders.get(&ix).is_some_and(|n| !Arc::ptr_eq(&node.record, &n.record)) {
                    changed.insert(ix);
                    let mut revised = node.clone();
                    if let Some(live) = snapshot.folders.get(&ix) { revised.children = live.children; }
                    if self.photo_sort().0 == support::SortMethod::Taken || self.folder_order.uses_capture(self.photo_sort().0) {
                        if let Some(live) = snapshot.folders.get(&ix) {
                            let changes: Vec<_> = node.record.scan_rows().filter_map(|row| {
                                if node.record.date(row) != crate::library_record::DateSlot::Unread { return None; }
                                let source = live.record.named_row(node.record.name(row))? as usize;
                                let date = live.record.date(source);
                                (date != crate::library_record::DateSlot::Unread && node.record.file_stamps(row) == live.record.file_stamps(source))
                                    .then_some((row,date))
                            }).collect();
                            if !changes.is_empty() {
                                let record = Arc::make_mut(&mut revised.record);
                                for (row,date) in changes { record.set_date(row,date); }
                            }
                        }
                    }
                    folders.insert(ix, revised);
                }
            }
            if snapshot.cut == Cut::Folder {
                // A member reread owns that folder's surviving slots. Until the original walk
                // finishes, every other folder receives its membership from the walk itself.
                let visible = |key: PhotoKey| if joining && !changed.contains(&key.folder) {
                    snapshot.order.ranks.contains_key(&key)
                } else {
                    working.ranks.contains_key(&key) || (!changed.contains(&key.folder)
                        && adoptions.as_ref().is_some_and(|facts| facts.contains(key.folder))
                        && snapshot.order.ranks.contains_key(&key))
                };
                let next = crate::roll_model::retained_order(&folders, visible, self.layer, self.folder_sort, self.folder_order,
                    RetainedFolderOrder { snapshot: &snapshot, expanded: &self.original.expanded,
                        adoptions: adoptions.as_ref(), previous: Some(&snapshot.order) });
                let view = Revision { multiple: next.multiple_photo_folders, photos: next.photos.clone(), ranks: next.ranks.clone(), folders };
                ordered = Some(Arc::new(next));
                return view;
            }
            let mut photos: Vec<_> = snapshot.order.photos.iter().copied()
                .filter(|p| !changed.contains(&p.folder) || working.ranks.contains_key(p))
                .collect();
            // A newly scanned file has no date rank in this walk. Keep it beside its nearest
            // surviving predecessor from the member listing until the roll discovers it.
            let mut extras: HashMap<Option<PhotoKey>, Vec<PhotoKey>> = HashMap::new();
            let mut previous = None;
            for &key in working.photos.iter() {
                if snapshot.order.ranks.contains_key(&key) {
                    previous = Some(key);
                } else if changed.contains(&key.folder) && !self.original.order.ranks.contains_key(&key) {
                    extras.entry(previous).or_default().push(key);
                }
            }
            if !extras.is_empty() {
                let mut merged = extras.remove(&None).unwrap_or_default();
                for key in photos {
                    merged.push(key);
                    if let Some(more) = extras.remove(&Some(key)) { merged.extend(more); }
                }
                photos = merged;
            }
            let ranks = photos.iter().enumerate().map(|(rank, &key)| (key, rank)).collect();
            Revision { multiple: crate::roll_model::multiple_photo_folders(&photos),
                photos: Arc::new(photos), ranks: Arc::new(ranks), folders }
        });
        let source = Arc::new(Self {growth:None, original: snapshot, revision, ordered, folder_order: self.folder_order, folder_sort: self.folder_sort, layer: self.layer, adoptions,
            runs: Arc::new(OnceLock::new()) });
        source.prepare_runs();
        source
    }
    /// Worker-only: one folder-to-run index for this exact retained snapshot, shared by its
    /// listing revisions. A run's groups (its own, Picks, Exports) remain distinct even when they share a run root; the
    /// folders of an expanded group stay one run (its heading's slice), so the photo view's dividers are as combined.
    pub(super) fn prepare_runs(&self) {
        if self.growth.is_some() { return; }
        self.runs.get_or_init(|| self.order().slices.iter().enumerate()
            .flat_map(|(run,slice)| {
                let run = match slice.shape { crate::roll_model::Shape::Folder { group, .. } => group, _ => run };
                slice.folders.iter().map(move |&folder| (folder,run))
            }).collect());
    }
    /// Navigation does only a hash lookup and borrows the worker-built place. Timeline has no
    /// Folder runs, so its folder events carry no run transition and an empty place.
    pub(super) fn run(&self, folder: u32) -> Option<(usize, &Arc<[Arc<str>]>)> {
        if let Some(growth) = &self.growth { return growth.run(folder); }
        let run = *self.runs.get()?.get(&folder)?;
        Some((run, &self.order().slices[run].place))
    }
    /// Compare full working ranks, including the predecessor outside the installed window.
    pub(super) fn divider_name(&self, photo: PhotoKey) -> Option<&str> {
        if self.original.cut != Cut::Folder { return None; }
        let rank = *self.ranks().get(&photo)?;
        let previous = *self.photos().get(rank.checked_sub(1)?)?;
        let (run, place) = self.run(photo.folder)?;
        if self.run(previous.folder).map(|(run, _)| run) == Some(run) { return None; }
        Some(place.last().map_or_else(|| &*self.order().slices[run].name, |name| &**name))
    }
    pub(super) fn notice_cut(&self) -> Cut {
        if self.growth.is_some() { Cut::Folder } else { self.original.cut }
    }
    pub(super) fn photos(&self) -> &[PhotoKey] { self.revision.as_ref().map_or(&self.order().photos,|r|&r.photos) }
    pub(super) fn ranks(&self) -> &HashMap<PhotoKey,usize> { self.revision.as_ref().map_or(&self.order().ranks,|r|&r.ranks) }
    pub(super) fn folders(&self) -> &BTreeMap<u32,Node> { self.revision.as_ref().map_or(&self.original.folders,|r|&r.folders) }
    /// The current one-owner list can have its own member revision, including new rows.
    /// Keep its marks fresh for the next explicit Rating sort, without changing ranks now.
    pub(super) fn edit_revised_marks(&self, ix: u32, live: &FolderRecord, name: &str, marks: u8) {
        if let Some(record) = self.revision.as_ref().and_then(|r|r.folders.get(&ix)).map(|n|n.record.as_ref()) {
            if !std::ptr::eq(record,live) { record.edit_marks(name, marks); }
        }
    }
    pub(super) fn node(&self, dir: &std::path::Path) -> Option<&Node> { self.folders().values().find(|n|n.path.as_path()==dir) }
    /// Prefer the usual window around the clicked photo. When necessary centre the same
    /// bounded span between the pair, still closing over whole folders in Folder mode. A pair further apart than that
    /// gets each photo's own stretch ([`Source::two_stretches`]).
    pub(super) fn open_range(&self, rank: usize, partner: Option<PhotoKey>) -> Option<Held> {
        let range = self.rank_window(rank)?;
        if let Some(&other) = partner.and_then(|key| self.ranks().get(&key)) {
            if !range.contains(&other) {
                if rank.abs_diff(other) >= WINDOW_TARGET { return self.two_stretches(rank, other); }
                // Round up so both ends fit even when the pair uses the entire even-sized span.
                return Some((self.rank_window(rank.max(other) - rank.abs_diff(other) / 2)?, None));
            }
        }
        Some((range, None))
    }
    /// A step while a Compare opened from two chosen photos is on (`OpenSession::pair`): the stretch holds both halves'
    /// photos, and the room left over is split between the two ends, the larger share beside the stepped photo, so
    /// either half can step on outward. A pair that does not fit in one stretch gets each photo's own stretch
    /// ([`Source::two_stretches`]), so neither half ever loses its photo.
    pub(super) fn pair_range(&self, rank: usize, other: Option<PhotoKey>) -> Option<Held> {
        let Some(&other) = other.and_then(|key| self.ranks().get(&key)) else { return Some((self.rank_window(rank)?, None)) };
        let (low, high) = (rank.min(other), rank.max(other));
        let span = high - low + 1;
        if span >= WINDOW_TARGET { return self.two_stretches(rank, other); }
        let spare = WINDOW_TARGET - span;
        let before = if rank == low { spare - spare / 2 } else { spare / 2 };
        // `rank_window` centres its stretch on the anchor: this one starts it `before` places ahead of the pair.
        let anchor = (low.saturating_sub(before) + WINDOW_TARGET / 2).min(self.photos().len().saturating_sub(1));
        Some((self.rank_window(anchor)?, None))
    }
    /// Each half's own stretch, as `rank_window` makes one around a photo (whole folders in Folder mode): the ranks from
    /// the lower stretch's start to the higher one's end, and the ranks between the two that the list does not hold.
    /// Two stretches that meet or overlap (whole folders can make them) are one, with no gap.
    fn two_stretches(&self, rank: usize, other: usize) -> Option<Held> {
        let (a, b) = (self.rank_window(rank)?, self.rank_window(other)?);
        let (low, high) = if a.start <= b.start { (a, b) } else { (b, a) };
        if high.start <= low.end { return Some((low.start..low.end.max(high.end), None)); }
        Some((low.start..high.end, Some(low.end..high.start)))
    }
    pub(super) fn rank_window(&self, rank:usize) -> Option<Range<usize>> {
        super::rank_window_in(self.original.cut,self.photos(),self.ranks(),self.folders(),rank,WINDOW_TARGET)
    }

    /// Follow the installed order, trying a missing half's own stretch before the ordinary fallback.
    pub(super) fn compared_after_listing(
        &self, old: &Source, held: &Held, current: PhotoKey, other: PhotoKey,
    ) -> Option<[Option<PhotoKey>; 2]> {
        let a = *old.ranks().get(&current)?;
        let b = *old.ranks().get(&other)?;
        let present = |key| self.ranks().contains_key(&key);
        let mut next = [present(current).then_some(current), present(other).then_some(other)];
        if next.iter().all(Option::is_some) { return None; }
        let parts = super::parts(held);
        for side in if a <= b { [0, 1] } else { [1, 0] } {
            if next[side].is_some() { continue; }
            let at = [a, b][side];
            let survives = |rank| old.photos().get(rank).copied()
                .filter(|key| Some(*key) != next[1 - side] && present(*key));
            let own = parts.iter().find(|span| span.contains(&at)).and_then(|span| {
                (at..span.end).find_map(survives).or_else(|| (span.start..at).rev().find_map(survives))
            });
            next[side] = own.or_else(|| {
                parts.iter().find_map(|span| (at.max(span.start)..span.end).find_map(survives))
                    .or_else(|| parts.iter().rev().find_map(|span| (span.start..at.min(span.end)).rev().find_map(survives)))
            });
        }
        Some(next)
    }
    /// Only runs on the opening worker. Rebuild the changed compact folder and the source's rank
    /// index after a real listing change; ordinary navigation keeps reusing the existing index.
    pub(super) fn revised(&self, update: &Update) -> Arc<Self> {
        if let Some(growth) = &self.growth { return growth.revised(update); }
        self.prepare_runs();
        let node=self.node(&update.dir).expect("reconciliation is restricted to a source member");
        let ix=node.ix;
        let mut rows=node.record.shots(&node.path);
        let old_created: HashMap<_,_> = if update.member_listing.is_none() {
            rows.iter().take(node.record.len()).enumerate().filter_map(|(i,s)|
                Some((s.jpg.as_ref().or(s.raw.as_ref())?.clone(), node.record.created(i)?))).collect()
        } else { HashMap::new() };
        let mut by_name: HashMap<_,_>=rows.iter().enumerate().map(|(i,s)|(s.name.clone(),i)).collect();
        let mut incoming=Vec::with_capacity(update.shots.len());
        let mut cloud=HashMap::new();
        for shot in update.shots.iter() {
            let row=if let Some(&row)=by_name.get(&shot.name) { rows[row]=shot.clone();row } else {
                let row=rows.len();by_name.insert(shot.name.clone(),row);rows.push(shot.clone());row
            };
            let key=PhotoKey {folder:ix,row:row as u32};
            // A row omitted by the displayed filter stays omitted. Previously removed rows and new
            // arrivals remain eligible, so Recover and ordinary rescans do not lose their photos.
            let filtered=self.original.folders.get(&ix).is_some_and(|n|row<n.record.len())
                && !self.original.order.ranks.contains_key(&key);
            if !filtered { incoming.push(key); }
            if update.member_listing.is_none() {
                for path in shot.jpg.iter().chain(&shot.raw) { cloud.insert(path.clone(),shot.cloud_placeholder); }
            }
        }
        let mut record=FolderRecord::from_listing(node.record.folder,node.record.tags,&rows,|path| {
            if let Some(listing) = &update.member_listing {
                listing.metadata.get(path).map(|m| (FileFacts::of(m),m.created().ok()))
            } else {
                update.stamps.get(path).map(|&(len,modified)| (FileFacts {len,modified:Some(modified),
                    cloud:cloud.get(path).copied().unwrap_or(false),hidden_system:false},old_created.get(path).copied()))
            }
        });
        record.picture_files = update.stamps.picture_files().clone();
        let mut badges = vec![None; rows.len()];
        if let Some(listing) = &update.member_listing {
            let order = listing.scan_rows.iter().filter_map(|(name, badge)| {
                let &row = by_name.get(name)?;
                badges[row] = Some(*badge);
                Some(row as u32)
            }).collect();
            record.set_scan_order(order);
        } else {
            // Synthetic/legacy notifications carry no scanner permutation.
            let mut order = incoming.clone();
            order.sort_by(|a,b| record.name(a.row as usize).cmp(record.name(b.row as usize)));
            record.set_scan_order(order.iter().map(|p|p.row).collect());
        }
        for (row, badge) in badges.into_iter().enumerate() {
            if row < node.record.len() {
                record.copy_marks(row,&node.record,row,badge);
            } else if let Some(badge)=badge { record.set_marks(row,badge); }
        }
        for row in 0..node.record.len() {
            if record.file_stamps(row)==node.record.file_stamps(row) {
                record.set_date(row,node.record.date(row));record.set_aspect(row,node.record.aspect(row));
            }
        }
        let present: HashSet<_>=incoming.iter().copied().collect();
        let mut replacement=if update.installed.is_some() { incoming } else {
            let mut keys:Vec<_>=self.photos().iter().copied().filter(|k|k.folder==ix && present.contains(k)).collect();
            let known:HashSet<_>=keys.iter().copied().collect();keys.extend(incoming.into_iter().filter(|k|!known.contains(k)));keys
        }.into_iter();
        let last=self.photos().iter().rposition(|k|k.folder==ix);
        let mut photos=Vec::with_capacity(self.photos().len()+update.shots.len());
        for (rank,&key) in self.photos().iter().enumerate() {
            if key.folder==ix { if let Some(key)=replacement.next() {photos.push(key);} }
            else { photos.push(key); }
            if Some(rank)==last { photos.extend(replacement.by_ref()); }
        }
        if last.is_none() { photos.extend(replacement); }
        let ranks: HashMap<_, _> = photos.iter().enumerate().map(|(rank, &key)| (key, rank)).collect();
        let mut folders=self.folders().clone();
        let n = folders.get_mut(&ix).unwrap();
        let mut clock = crate::wall_clock::WallClock::default();
        n.fallback = (0..record.len()).map(|row| record.modified(row).map_or(0, |t| clock.secs(t))).collect();
        n.record = Arc::new(record);
        n.record_listing_date_readiness();
        let multiple = crate::roll_model::multiple_photo_folders(&photos);
        let mut ordered = self.ordered.clone();
        let reordered = update.member_listing.as_ref().and_then(|_| match self.original.cut {
            Cut::Folder => Some(crate::roll_model::retained_order(&folders, |key| ranks.contains_key(&key), self.layer, self.folder_sort, self.folder_order,
                RetainedFolderOrder { snapshot: &self.original, expanded: &self.original.expanded,
                    adoptions: self.adoptions.as_ref(), previous: Some(self.order()) })),
            Cut::Timeline(level) => self.order().timeline.as_ref().map(|timeline| timeline.sort())
                .filter(|(method,_)| *method != support::SortMethod::Taken)
                .map(|sort| crate::roll_model::retained_timeline_order(&folders,&ranks,sort,level)),
        });
        let (photos, ranks) = if let Some(order) = reordered {
            let keys = (order.photos.clone(),order.ranks.clone());
            ordered = Some(Arc::new(order));
            keys
        } else { (Arc::new(photos),Arc::new(ranks)) };
        let source = Arc::new(Self {growth:None, original:self.original.clone(), folder_order:self.folder_order, folder_sort:self.folder_sort, layer:self.layer, ordered,
            adoptions:self.adoptions.clone(),revision:Some(Revision {multiple, photos,ranks,folders}),runs:Arc::new(OnceLock::new()) });
        // An immediately installed one-owner update can skip window preparation entirely.
        source.prepare_runs();
        source
    }
    pub(super) fn installed_keys(&self, update:&Update) -> HashMap<ShotId,PhotoKey> {
        let Some(ids)=&update.installed else {return HashMap::new()};
        let node=self.node(&update.dir).unwrap();
        let names:HashMap<_,_>=(0..node.record.len()).map(|row|(node.record.name(row),PhotoKey {folder:node.ix,row:row as u32})).collect();
        update.shots.iter().enumerate().filter_map(|(i,s)|Some((ids.id_at(i)?,*names.get(s.name.as_str())?))).collect()
    }
    pub(super) fn anchor(&self, update:&Update, old:&Source) -> Option<usize> {
        if let Some(name)=&update.current {
            let node=self.node(&update.dir)?;
            if let Some(row)=(0..node.record.len()).find(|&row|node.record.name(row)==name) {
                if let Some(rank)=self.ranks().get(&PhotoKey {folder:node.ix,row:row as u32}) {return Some(*rank);}
            }
        }
        update.anchor.and_then(|key|self.ranks().get(&key).copied()).or_else(|| {
            (!self.photos().is_empty()).then(||update.anchor.and_then(|key|old.ranks().get(&key)).copied().unwrap_or(0).min(self.photos().len()-1))
        })
    }
}

impl crate::roll_model::MarkOrigin for Source {
    fn folders(&self) -> &BTreeMap<u32, Node> { self.folders() }

    fn revealed_from(&self, folder: u32) -> Option<FolderIx> {
        if self.original.folders.contains_key(&folder) { return None; }
        Some(self.original.folders.get(&0)?.record.folder)
    }

    // Removed member rows retain a slot for later recovery. Only a current rank is a target.
    fn accepts(&self, key: PhotoKey, _: bool) -> bool { self.ranks().contains_key(&key) }
}

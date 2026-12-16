//! The typed Library arm of the existing photo-list landing. No second apply_scan implementation.
use super::*;
use crate::{folder_table::{FolderRow, FolderTable}, identity::{ShotId, ShotIndex}, support::ScanDone};
use std::{cell::RefCell, collections::HashMap, rc::{Rc, Weak}};

thread_local! {
    static OPEN: RefCell<Weak<RefCell<OpenSession>>> = const { RefCell::new(Weak::new()) };
}
/// Main owns the session. The entry-point registry is weak so it cannot extend application lifetime.
pub(crate) fn bind(session: &Rc<RefCell<OpenSession>>) { OPEN.with(|s| *s.borrow_mut() = Rc::downgrade(session)); }
pub(crate) fn session() -> Option<Rc<RefCell<OpenSession>>> { OPEN.with(|s| s.borrow().upgrade()) }
pub(crate) fn open_at_rank(snapshot: Arc<RollSnapshot>, rank: usize) -> std::io::Result<bool> {
    let Some(session) = session() else { return Ok(false) };
    let result = session.borrow_mut().open_with_partner(snapshot, rank, crate::roll_open::compare_partner()); result
}
#[cfg(test)]
pub(crate) fn open_at_photo(snapshot: Arc<RollSnapshot>, photo: PhotoKey) -> std::io::Result<bool> {
    let Some(session) = session() else { return Ok(false) };
    let result = session.borrow_mut().open_at_photo(snapshot, photo); result
}
/// The roll's list the opening engine holds now (`None`: no list, or the engine is in use this moment).
#[cfg(test)]
pub(crate) fn held_list() -> Option<Arc<RollSnapshot>> {
    session()?.try_borrow().ok()?.held_list()
}
/// The Resume button's photo that the installed Library list does not hold (`navigation.rs`, `on_resume_jump`): found
/// in the Library's whole order by its folder and name and brought in the far way (`OpenSession::resume_jump`). The
/// installed place when the list holds it after all; `None` otherwise (on its way, or not in the order: nothing).
/// `press`: the photo current at the press and the navigation stamp then (a later move supersedes the request).
pub(crate) fn resume_far(folder: FolderIx, name: &str, index: &ShotIndex,
    press: (Option<ShotId>, crate::navigation::NavigationStamp)) -> Option<usize> {
    if !super::library_installed() { return None; }
    let session = session()?;
    let found = session.borrow_mut().resume_jump(folder, name, index, press);
    found
}
pub(crate) fn active_photo_sort() -> Option<crate::roll_model::PhotoSort> {
    if !super::library_installed() { return None; }
    session()?.borrow().photo_sort()
}
pub(crate) fn installed_id(index: usize) -> Option<ShotId> {
    super::write_gate::film_index()?.id_at(index)
}
pub(crate) fn return_point(id: ShotId) -> Option<ReturnPoint> {
    let session = session()?; let s = session.borrow(); s.return_point(s.photo(id)?)
}
/// Visit the boundaries among the real photos in this filmstrip rebuild.
pub(crate) fn film_dividers(tiles: Range<usize>, mut fill: impl FnMut(usize, &str)) {
    let Some(index) = super::write_gate::film_index() else { return };
    let Some(session) = session() else { return };
    let session = session.borrow();
    for tile in tiles {
        if let Some(name) = index.id_at(tile).and_then(|id| session.divider_name(id)) {
            fill(tile, name);
        }
    }
}
/// A committed step passed the installed list's last photo. A Library window must also end
/// at the last rank of the settled source order; a folder opened outside the Library ends at its last photo.
pub(crate) fn note_list_step(app: &crate::MainWindow, next: crate::review_pin::Next) {
    if !next.past_last || crate::photo_open::pending_edges(app).1 { return; }
    let Some(session) = session() else { return };
    let index = super::write_gate::film_index();
    session.borrow_mut().note_forward_edge(next.to, index.as_deref());
}

pub(crate) fn take_events() -> Vec<WindowEvent> { session().map_or_else(Vec::new, |s|s.borrow_mut().take_events()) }
/// Test-only entry for interface rows to exercise the real event queue and its drain.
#[cfg(test)]
pub(crate) fn inject_event(event: WindowEvent) {
    if let Some(s) = session() { s.borrow_mut().push_event(event); }
}
pub(crate) fn close() { if let Some(s) = session() { s.borrow_mut().close(); } }

/// Only passive scans of an installed multi-owner window are deferred. An ordinary editable
/// one-folder scan keeps its immediate landing, then reports the accepted list to ordinary_landed.
pub(crate) fn reconcile_scan(done:ScanDone,current:Option<ShotId>,departed:&[ShotId],other:Option<ShotId>) -> Result<ScanDone,()> {
    if !super::write_gate::multiple_owners() { return Ok(done); }
    reconcile_member(done, current, departed, other)
}
/// Hand a completed member scan to the retained order without replacing the visible window.
pub(crate) fn reconcile_member(done: ScanDone, current: Option<ShotId>, departed: &[ShotId], other: Option<ShotId>) -> Result<ScanDone, ()> {
    if done.library.is_some() || done.id!=0 || done.scan_err {return Ok(done);}
    let Some(session)=session() else {return Ok(done)};
    let mut session=session.borrow_mut();
    if session.member(&done.dir).is_none() {return Ok(done);}
    let anchor=current.and_then(|id|session.photo(id));
    let compared_other=other.and_then(|id|session.photo(id));
    let mut stamps = done.stamps.unwrap_or_default();
    stamps.reject_changes(&done.changed_sources);
    session.reconcile(super::source::Update {dir:done.dir,shots:Arc::new(done.shots),stamps, member_listing:done.member_listing,
        installed:None,current:None,anchor,departed:departed.to_vec(),reread:done.reread_moves.is_some(),compared_other});
    Err(())
}
pub(crate) fn member(dir:&std::path::Path) -> Option<Node> {
    if !super::library_installed() {return None;}
    session().and_then(|s|s.borrow().member(dir))
}
/// The installed Library list's folders as a person can step through the list (`OpenSession::list_folders`); `None`
/// with no Library list installed, or the engine in use this moment.
pub(crate) fn list_folders() -> Option<ListFolders> {
    if !super::library_installed() {return None;}
    session()?.try_borrow().ok()?.list_folders()
}
/// Called after the ordinary one-folder path has installed its final current photo and live index.
/// The worker revises source ranks before another recenter can run; no list is reconstructed here.
pub(crate) fn ordinary_landed(dir:PathBuf,shots:Arc<Vec<Shot>>,index:Arc<ShotIndex>,current:usize,stamps:ListingStamps,member_listing:Option<Box<MemberListing>>) {
    let Some(session)=session() else {return};let mut session=session.borrow_mut();
    if session.member(&dir).is_none() {return;}
    let anchor=index.id_at(current).and_then(|id|session.photo(id));
    let name=shots.get(current).map(|s|s.name.clone());
    session.reconcile(super::source::Update {dir,shots,stamps,member_listing,installed:Some(index),current:name,anchor,
        departed:Vec::new(),reread:false,compared_other:None});
}

impl ReadyWindow {
    /// Move the ONE prepared list into the shared landing payload. `library` is the origin; the
    /// scan-only id/partial fields are inert for this arm and never choose its behavior.
    pub(crate) fn into_scan(mut self) -> ScanDone {
        let key = self.prepared.keys[self.start];
        let folder = &self.prepared.folders[&key.folder];
        let mut extra = folder.photos.clone();
        for (shot, &owner) in self.prepared.shots.iter().zip(&self.prepared.owners) {
            if owner == folder.owner { extra.remove(&shot.name); }
        }
        ScanDone {
            ahead: Default::default(), review_origin: Default::default(), changed_sources: HashSet::new(), stamps: Some(std::mem::take(&mut self.prepared.stamps)),
            partial: false, pending_edges: (false, false), source_order: Vec::new(), id: 0,
            dir: folder.dir.clone(), shots: std::mem::take(&mut self.prepared.shots),
            ratings: std::mem::take(&mut self.prepared.ratings), marks: std::mem::take(&mut self.prepared.marks),
            start: self.start, land: None, land_by_photo: None, extra,
            rotations: folder.rotations.clone(), attrs: folder.attrs.clone(), had_file: folder.had_file,
            from_ledger: folder.from_ledger, identity: folder.identity, manifest: folder.manifest.clone(),
            sort: self.prepared.source.photo_sort(),
            front_page: false, scan_err: false, scan_denied: false, unlisted_target: None, review_load: folder.review_load,
            taken_pass: None, delete_asks: Some(folder.delete_asks), reread_moves: None, member_listing: None, library: Some(Box::new(self)),
        }
    }
}

/// Aggregate only the currently installed rows, before any of them is replaced. This is the old
/// half of the real picture-cache carry, not a comparison against the entire Library source.
pub(crate) fn previous_stamps(folders: &FolderTable, index: &ShotIndex) -> ListingStamps {
    let owners: HashSet<_> = (0..index.len()).filter_map(|i|index.folder_at(i)).collect();
    let mut stamps = ListingStamps::new();
    for owner in owners {
        if let Some(row) = folders.row_of(owner) {
            if let Some(values) = row.listing_stamps.borrow().as_ref() { stamps.extend(values.iter().map(|(p,s)|(p.clone(),*s))); stamps.include_picture_files(values.picture_files()); }
        }
    }
    stamps
}

/// Prepare real rows and merge values that remained live while the worker read. No callback or
/// filesystem operation runs here. Every owner gets its own map, even when names are identical.
pub(crate) fn stage_rows(ready: &mut ReadyWindow, done: &mut ScanDone, folders: &FolderTable,
    old: &[Shot], ids: &ShotIndex, ratings: &[i32], marks: &[u8]) -> Rc<FolderRow> {
    let mut live: HashMap<FolderIx, BTreeMap<String, Sel>> = HashMap::new();
    for (i, shot) in old.iter().enumerate() {
        if let Some(owner) = ids.folder_at(i) {
            let mark = marks.get(i).copied().unwrap_or(0);
            live.entry(owner).or_default().insert(shot.name.clone(), Sel {
                rating: ratings.get(i).copied().unwrap_or(0).clamp(0,5) as u8,
                flag: mark & support::MARK_FLAG != 0, reject: mark & support::MARK_REJECT != 0,
            });
        }
    }
    for folder in ready.prepared.folders.values_mut() {
        if let Some(current) = live.get(&folder.owner) {
            let row = folders.row_of(folder.owner).expect("a live owner has a row");
            folder.photos.extend(row.leftovers.borrow().iter().map(|(n,v)|(n.clone(),*v)));
            folder.photos.extend(current.iter().map(|(n,v)|(n.clone(),*v)));
            folder.rotations = row.turns_snapshot();
            folder.attrs = crate::folder_table::landed_attrs(true, row.attrs.borrow().clone(), folder.attrs.clone());
            folder.had_file |= row.had_file.get();
            folder.review_load = row.review_load.get();
        }
        // A worker can have read before the last roll edit. Take the session after the
        // ordinary live carry so stale values from either source cannot shadow that edit.
        if let Some((snapshot, load, present, pending)) = crate::library_persistence::landing_review(&folder.dir) {
            folder.photos = snapshot.photos;
            folder.rotations = snapshot.rotations;
            folder.attrs = snapshot.attrs;
            folder.from_ledger = pending;
            folder.had_file = present;
            folder.review_load = load;
        }
        let row = folders.keep_beside(&folder.dir.to_string_lossy());
        debug_assert_eq!(row.folder, folder.owner);
        row.folder.note_physical(folder.identity);
    }
    for (i, shot) in done.shots.iter().enumerate() {
        let key = ready.prepared.keys[i];
        let folder = ready.prepared.folders.get_mut(&key.folder).unwrap();
        let saved = folder.photos.remove(&shot.name).unwrap_or_default();
        done.ratings[i] = i32::from(saved.rating.min(5));
        done.marks[i] = if saved.reject {support::MARK_REJECT} else if saved.flag {support::MARK_FLAG} else {0};
    }
    let folder = &ready.prepared.folders[&ready.prepared.keys[done.start].folder];
    done.extra = folder.photos.clone(); done.rotations = folder.rotations.clone(); done.attrs = folder.attrs.clone();
    done.had_file = folder.had_file; done.review_load = folder.review_load;
    folders.row_of(folder.owner).unwrap()
}

/// Called in the same installation stretch as list/index/review. Prepared maps now contain only
/// leftovers; live per-photo values have already been projected into the single list's vectors.
pub(crate) fn install_rows(ready: &mut ReadyWindow, folders: &FolderTable) {
    for folder in ready.prepared.folders.values_mut() {
        let row = folders.row_of(folder.owner).expect("prepared row");
        *row.leftovers.borrow_mut() = std::mem::take(&mut folder.photos);
        *row.rotations.borrow_mut() = std::mem::take(&mut folder.rotations).into_iter().collect();
        *row.attrs.borrow_mut() = std::mem::take(&mut folder.attrs);
        row.had_file.set(folder.had_file); row.review_load.set(folder.review_load); row.drive_asks.set(folder.delete_asks);
        *row.export_manifest.borrow_mut() = folder.manifest.take();
        *row.listing_stamps.borrow_mut() = Some(std::mem::take(&mut folder.stamps));
        if folder.from_ledger { row.baseline.borrow_mut().clear(); }
        let _ = support::note_review_load(&folder.dir, folder.review_load);
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::{identity::LiveList, photo_open::RescanCarry, *};
    use std::time::{Duration, Instant, UNIX_EPOCH};
    fn wait(session: &mut OpenSession, current: Option<PhotoKey>) -> ReadyWindow {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(value) = session.poll(current) { return value; }
            assert!(Instant::now() < end, "prepared landing never arrived");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    /// Falsifier: have previous_stamps return an empty map. IDs still survive, but the actual
    /// fast/sharp/thumbnail/metadata carry then loses the current photo's prepared pictures.
    /// Additional falsifier: omit carry_landing's applying guard; an active Apply must refuse carry.
    #[test]
    fn the_real_library_landing_keeps_ids_pictures_view_and_live_review_values() {
        check_carried_landing(false);
    }

    /// Falsifiers: land on the opening click, keep the original neighbours or counter,
    /// drop live pictures/edits, or leave the installed list's owner table behind.
    #[test]
    fn a_timeline_reorder_carries_the_current_photo_through_the_real_landing() {
        check_carried_landing(true);
    }

    fn check_carried_landing(timeline: bool) {
        assert!(!crate::photo_open::carry_landing(true,false,true),"Library never carries pictures while Apply writes originals");
        assert!(crate::photo_open::carry_landing(true,false,false));
        let base = super::super::tests::snapshot(vec![1_500; 6]);
        let cut = if timeline { Cut::Timeline(crate::roll_model::TimelineLevel::Days) } else { Cut::Folder };
        let mut source = super::super::tests::reordered(&base, (*base.order.photos).clone(), cut);
        for node in Arc::get_mut(&mut source).unwrap().folders.values_mut() {
            let shots = node.record.shots(&node.path);
            node.record = Arc::new(crate::library_record::FolderRecord::from_shots(node.record.folder,
                falcon_decode::dir_class::Tags::NONE, &shots, |_|Some(crate::library_record::FileFacts {
                    len:4, modified:Some(UNIX_EPOCH + Duration::from_secs(1_000)), cloud:false, hidden_system:false,
                })));
        }
        let mut session = OpenSession::with_reader(Arc::new(||{}), Arc::new(|node| {
            PreparedFolder::from_peek(node, ReviewPeek::Known {
                snapshot: crate::review_peek::ReviewSnapshot { photos: BTreeMap::new(),
                    rotations: BTreeMap::from([("p001200".into(), (node.ix % 3 + 1) as u8)]), attrs:FolderAttrs::default() },
                source: ReviewSource::New, stamp:None,
            })
        }));
        let folders = Rc::new(FolderTable::new());
        let review = crate::review_store::ReviewStore::new(folders.clone());
        let mut live = LiveList::new(Arc::new(Vec::new()), Arc::new(ShotIndex::default()));
        let (fast, detail, film, roi) = (FastTier::new(), DetailTier::new(), Film::new(), RoiZoom::new());
        let rot = RotState::in_table(true, folders.clone());
        let meta = crate::meta::PerShotMeta::new(0);
        let l2 = RefCell::new(L2Store::new(1 << 30, 16 << 30));
        let undo = RefCell::new(UndoRedo::default());
        let all = source;
        let source = if timeline {
            super::super::tests::reordered(&all, all.order.photos[..8_400].to_vec(), cut)
        } else { all.clone() };
        session.open_at_rank(source.clone(), 2_000).unwrap();
        let first = wait(&mut session, None);
        let list_address = first.prepared.shots.as_ptr();
        let mut done = first.into_scan();
        assert_eq!(done.shots.as_ptr(), list_address, "the prepared list moves, it is not copied");
        let mut context = done.library.take().unwrap();
        let (old, old_ids) = live.snapshot();
        let row = stage_rows(&mut context, &mut done, &folders, &old, &old_ids, &[], &[]);
        let landing = folders.land_list((&old,&old_ids), &done.shots, &context.prepared.owners);
        let list = Arc::new(done.shots);
        install_rows(&mut context, &folders); folders.prepare_window(&context.prepared.owners);
        live.install(list.clone(), landing.index.clone()); folders.open(&row);
        review.install(landing.index.clone(), done.ratings, done.marks);
        let _ = rot.on_folder_swap(&done.rotations, &list); rot.load_window_rotations(&list,&landing.index);
        assert!(session.accepted(&context,&landing.index));
        meta.on_folder_swap(1,list.len(),&list);
        let old_rank = if timeline { 2_700 } else { 4_200 };
        let key = source.order.photos[old_rank];
        let before = old_rank - context.prepared.range.start;
        let id = landing.index.id_at(before).unwrap();
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1,1);
        pixels.make_mut_bytes().copy_from_slice(&[15,80,190,255]);
        let picture = slint::Image::from_rgba8(pixels);
        fast.cache.borrow_mut().insert(before,tick::FastEntry {rendition: Default::default(),img:picture.clone(),w:1,h:1,blur:Arc::from([3;4]),bw:1,bh:1,dim:2048,turns:rot.delta_of(before)});
        detail.cache.borrow_mut().insert(before,(picture.clone(),1,1)); detail.order.borrow_mut().push_back(before);
        film.thumbs.borrow_mut().insert(before,(picture.clone(),7));
        roi.src.borrow_mut().insert(before,(6000,4000));
        meta.shot_gamut.borrow_mut().insert(before,Gamut::DisplayP3);
        let newest = super::super::tests::reordered(&all, all.order.photos.iter().rev().copied().collect(), cut);
        if timeline {
            assert_eq!(session.counter(Some(id)).text.as_str(), "2701/8400");
            session.follow_order(&newest, key);
        } else { session.navigate(key); }
        let second = wait(&mut session,Some(key));
        assert!(second.prepared.range.start > context.prepared.range.start);
        if timeline {
            assert_eq!(second.prepared.keys[second.start - 1], source.order.photos[old_rank + 1]);
            assert_eq!(second.prepared.keys[second.start + 1], source.order.photos[old_rank - 1]);
        }
        // The person edits while preparation is in flight/ready. Acceptance must keep that live value.
        review.edit(id,&|was|crate::review_store::Review {rating:5,..was});
        let mut done = second.into_scan(); let mut context = done.library.take().unwrap();
        let (old, old_ids) = live.snapshot();
        let previous = previous_stamps(&folders,&old_ids);
        let row = stage_rows(&mut context,&mut done,&folders,&old,&old_ids,&review.ratings(),&review.marks());
        let landing = folders.land_list((&old,&old_ids),&done.shots,&context.prepared.owners);
        assert_eq!(landing.index.id_at(done.start),Some(id),"the current photograph keeps its real ID");
        assert_eq!(done.ratings[done.start],5,"live edits outrank the prepared read");
        let carry = RescanCarry::take_with(&landing.verdict,(&old,&done.shots),(&previous,done.stamps.as_ref().unwrap()),done.start,
            (&fast,&detail,&film,&roi),&l2,&rot,&undo,(&meta,1));
        let kept = carry.keep_view(2.5,(11.0,17.0),before,crate::photo_open::CompareLanding::Off,&[]).unwrap();
        assert_eq!(kept.view_for_test(),(2.5,(11.0,17.0),None));
        let at = done.start; let list = Arc::new(done.shots);
        install_rows(&mut context,&folders); folders.prepare_window(&context.prepared.owners);
        live.install(list.clone(),landing.index.clone()); folders.open(&row); review.install(landing.index.clone(),done.ratings,done.marks);
        drop_developed_caches(&fast.cache,&detail,&roi,&l2); fast.on_folder_swap(); detail.on_folder_swap(); film.on_folder_swap(); roi.on_folder_swap();
        meta.on_folder_swap(2,list.len(),&list);
        let _ = rot.on_folder_swap(&done.rotations,&list); rot.load_window_rotations(&list,&landing.index);
        carry.restore((&fast,&detail,&film,&roi),&l2,&rot,&undo,(&meta,2));
        assert!(fast.cache.borrow().get(&at).is_some_and(|e|e.img==picture),"the actual fast picture survives");
        assert!(detail.cache.borrow().get(&at).is_some_and(|e|e.0==picture),"the actual sharp picture survives");
        assert!(film.thumbs.borrow().get(&at).is_some_and(|e|e.0==picture),"the actual thumbnail survives");
        assert_eq!(roi.src.borrow().get(&at),Some(&(6000,4000)));
        assert_eq!(meta.shot_gamut.borrow().get(&at),Some(&Gamut::DisplayP3));
        assert!(session.accepted(&context,&landing.index));
        assert_eq!(session.photo(id),Some(key));
        if timeline {
            assert_eq!(session.counter(Some(id)).text.as_str(), "6300/9000");
            let point = session.return_point(key).unwrap();
            assert!(Arc::ptr_eq(&point.snapshot, &newest));
            assert_eq!(point.snapshot.order.photos[point.rank], key);
            super::install_context(true, list.clone(), landing.index.clone());
            let saved = support::save_row(support::SaveReason::Rescue, &support::RowView {
                row: &row, shots: &list, folders: landing.index.folders(), ratings: &review.ratings(),
                marks: &review.marks(), xmp_sync: false,
            }, |_, _| panic!("an installed multi-owner Timeline window reached the writer"));
            assert_eq!(saved, support::RowSaved::Held);
        } else { assert_eq!(session.return_point(key).unwrap().rank, old_rank); }
        assert_eq!(rot.delta_of(at),(key.folder % 3 + 1) as u8,"turns come from this photo's owner, not the anchor row");
    }
}

//! Phase 2.2: the opening engine follows real worker-built merge-layer snapshots.
use super::*;
use crate::{identity::ShotIndex, library_record::DateSlot, roll_layout::CellSize,
    roll_model::{MergeLayer, Progress, RollModel}};
use falcon_decode::{dir_class::Platform, walk::{Lister, RootFacts, WalkConfig, WalkLimits},
    FolderScan, SrcKind, SubDir, WalkListing};
use std::{cell::RefCell, io, num::NonZeroU8, path::Path, rc::Rc, time::{Duration, Instant}};

// Unsorted directory listing; folder ids are deliberately not used as expected run identities.
const DIRS: [&str; 8] = ["R", "R/shoot2", "R/shoot2/camera", "R/shoot2/camera/card2",
    "R/shoot2/camera/card10", "R/shoot2/phone", "R/shoot10", "R/shoot2/delivered"];
const CHILDREN: [&[&str]; 8] = [&["shoot10", "shoot2"], &["phone", "delivered", "camera"],
    &["card10", "card2"], &[], &[], &[], &[], &[]];
const TIMES: [i64; 8] = [40, 50, 30, 10, 15, 12, 60, 5];
fn dir_ix(path: &Path) -> usize { DIRS.iter().position(|s| Path::new(s) == path).unwrap() }
fn layer(depth: Option<u8>) -> MergeLayer { MergeLayer(depth.map(|d| NonZeroU8::new(d).unwrap())) }
fn shot(path: &Path, row: usize, count: usize) -> Shot {
    let name = format!("p{}", count - row);
    Shot { id: row, name: name.clone(), has_raw: true, has_jpg: true,
        raw: Some(path.join(format!("{name}.cr3"))), jpg: Some(path.join(format!("{name}.jpg"))),
        kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None }
}
struct Tree(usize);
impl Lister for Tree {
    fn root(&self, _: &Path) -> RootFacts { RootFacts::default() }
    fn list(&self, path: &Path, _: &[&str], _: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        let ix = dir_ix(path);
        Ok(WalkListing {
            scan: FolderScan { shots: (0..self.0).map(|r| shot(path,r,self.0)).collect(),
                metadata: BTreeMap::new(), appledouble: 0, enumerate_ms: 0, headers_ms: 0,
                finish_ms: 0, header_reads: 0, readers: 1, changed_sources: HashSet::new() },
            subdirs: CHILDREN[ix].iter().map(|name| SubDir { name: (*name).into(), link: false,
                attrs: 0, st_flags: 0, dev: None }).collect(), markers: vec![ix == 7],
        })
    }
}
fn wait_snapshot(model: &mut RollModel, test: impl Fn(&RollSnapshot) -> bool) -> Arc<RollSnapshot> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        model.install_ready(16);
        if let Some(s) = model.snapshot().filter(|s| test(s)) { return s.clone(); }
        assert!(Instant::now() < deadline, "generated merge-layer snapshot did not arrive");
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn snapshots(count: usize) -> Vec<(Option<u8>, Arc<RollSnapshot>)> {
    let mut model = RollModel::start(Arc::new(Tree(count)), "R".into(), WalkConfig {
        limits: WalkLimits::default(), platform: Platform::Windows, home: None, own_names: vec![],
        export_manifest: "falcon_export.json".into(),
    }, 960.0, CellSize::MEDIUM).unwrap();
    let first = wait_snapshot(&mut model, |s| s.progress == Progress::Finished && s.order.photos.len() == 8 * count);
    model.dates(first.folders.iter().flat_map(|(&folder,n)| {
        (0..n.record.len()).map(move |row| (PhotoKey { folder, row: row as u32 },
            DateSlot::Known(TIMES[dir_ix(&n.path)] + 10 * row as i64), 0))
    }).collect());
    let _ = wait_snapshot(&mut model, |s| s.order.slices.iter().all(|r| r.dates_settled));
    let mut result = Vec::new();
    for depth in [Some(1), Some(2), Some(3), None] {
        model.merge_layer(layer(depth));
        result.push((depth, wait_snapshot(&mut model, |s| s.merge_layer == layer(depth))));
    }
    model.cancel();
    result
}
fn session() -> OpenSession {
    OpenSession::with_reader(Arc::new(|| {}), Arc::new(|n| PreparedFolder::from_peek(n, ReviewPeek::Absent)))
}
fn wait(session: &mut OpenSession, current: Option<PhotoKey>) -> ReadyWindow {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(ready) = session.poll(current) { return ready; }
        assert!(Instant::now() < deadline, "opening window did not arrive");
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn accept(session: &mut OpenSession, ready: &ReadyWindow) -> ShotIndex {
    let ids = ShotIndex::first(ready.prepared.keys.len()).owned_each(ready.prepared.owners.clone());
    assert!(session.accepted(ready, &ids));
    ids
}
// Explicit expected places for this generated hierarchy, independent of slice/rank lookup.
fn expected_run(depth: Option<u8>, folder: usize) -> (&'static str, bool) {
    let places = match depth {
        Some(1) => [""; 8],
        Some(2) => ["", "shoot2", "shoot2", "shoot2", "shoot2", "shoot2", "shoot10", "shoot2"],
        Some(3) => ["", "shoot2", "shoot2/camera", "shoot2/camera", "shoot2/camera", "shoot2/phone", "shoot10", "shoot2/delivered"],
        None => ["", "shoot2", "shoot2/camera", "shoot2/camera/card2", "shoot2/camera/card10", "shoot2/phone", "shoot10", "shoot2/delivered"],
        _ => unreachable!(),
    };
    (places[folder], folder == 7)
}
fn place_names(place: &str) -> Arc<[Arc<str>]> {
    if place.is_empty() { Arc::from([]) } else { place.split('/').map(Arc::from).collect() }
}
fn expected_event(s: &RollSnapshot, depth: Option<u8>, before: PhotoKey, after: PhotoKey) -> WindowEvent {
    let node = &s.folders[&after.folder];
    let prev = expected_run(depth, dir_ix(&s.folders[&before.folder].path));
    let next = expected_run(depth, dir_ix(&node.path));
    WindowEvent::FolderEntered { folder: node.record.folder, path: (*node.path).clone(),
        cut: s.cut, top: Arc::new("R".into()),
        entered_run: prev != next, place: place_names(next.0) }
}

mod notice_rows {
    use super::*;
    use crate::{roll_events, ui::MainWindow};
    use std::cell::Cell;

    struct Notice {
        app: MainWindow,
        open: Rc<RefCell<OpenSession>>,
        snapshot: Arc<RollSnapshot>,
        left: Cell<i32>,
    }

    impl Notice {
        fn new(depth: Option<u8>) -> Self {
            let app = crate::test_rig::bare();
            let (_, snapshot) = snapshots(1).into_iter().find(|(d, _)| *d == depth).unwrap();
            let open = Rc::new(RefCell::new(session()));
            bind(&open);
            assert!(open_at_rank(snapshot.clone(), 0).unwrap());
            let ready = wait(&mut open.borrow_mut(), None);
            accept(&mut open.borrow_mut(), &ready);
            Self { app, open, snapshot, left: Cell::new(0) }
        }

        fn step(&self, dir: &str) {
            let folder = self.snapshot.folders.values().find(|n| n.path.as_path() == Path::new(dir)).unwrap().ix;
            self.open.borrow_mut().navigate(PhotoKey { folder, row: 0 });
        }

        fn tick(&self) -> Vec<String> {
            roll_events::tick(&self.app, take_events(), &Cell::new(false), &self.left);
            roll_events::SHOWN.with(|s| std::mem::take(&mut *s.borrow_mut()))
        }
    }

    #[test]
    fn opening_is_quiet() {
        let n = Notice::new(None);
        assert!(n.tick().is_empty());
        assert_eq!(n.left.get(), 0);
    }

    #[test]
    fn each_crossing_shows_the_place() {
        let n = Notice::new(None);
        for _ in 0..2 {
            n.step(DIRS[3]);
            assert_eq!(n.tick(), ["Now in shoot2 › camera › card2"]);
            assert_eq!(n.app.get_toast_text().as_str(), "Now in shoot2 › camera › card2");
            assert_eq!(n.left.get(), 5_000);
            n.step(DIRS[6]);
            assert_eq!(n.tick(), ["Now in shoot10"]);
        }
    }

    #[test]
    fn another_folder_in_the_same_run_is_quiet() {
        let n = Notice::new(Some(2));
        n.step(DIRS[3]);
        n.tick();
        n.step(DIRS[5]);
        assert!(n.tick().is_empty());
    }

    #[test]
    fn two_crossings_show_one_notice_for_the_last() {
        let n = Notice::new(None);
        n.step(DIRS[4]);
        n.step(DIRS[6]);
        assert_eq!(n.tick(), ["Now in shoot10"]);
    }

    #[test]
    fn timeline_is_quiet_even_with_a_run_change() {
        let n = Notice::new(None);
        inject_event(WindowEvent::FolderEntered {
            folder: FolderIx::of("R/A"), path: "R/A".into(), place: place_names("A"), entered_run: true,
            cut: Cut::Timeline(crate::roll_model::TimelineLevel::Days), top: Arc::new("R".into()),
        });
        assert!(n.tick().is_empty());
    }

    #[test]
    fn an_empty_place_uses_the_top_name() {
        let n = Notice::new(None);
        n.step(DIRS[3]);
        n.step(DIRS[0]);
        assert_eq!(n.tick(), ["Now in R"]);
    }

    #[test]
    fn a_whole_tree_export_run_also_uses_the_top_name() {
        let n = Notice::new(Some(1));
        n.step(DIRS[7]);
        assert_eq!(n.tick(), ["Now in R"]);
    }
}

/// Falsifier: emit FolderEntered only when entered_run changes, suppressing transitions inside
/// a merged group. The real queue must retain every folder step, its run flag and ordered place.
#[test]
fn each_merge_layer_emits_every_folder_transition_with_its_run_and_place() {
    let mut session = session();
    for (depth,s) in snapshots(2) {
        session.open_at_rank(s.clone(),0).unwrap();
        let ready = wait(&mut session,None);
        accept(&mut session,&ready);
        assert_eq!(session.take_events(), vec![WindowEvent::WindowMoved { range: 0..16, photo: s.order.photos[0] }],
            "initial entry is not a transition from another folder");
        let mut previous = s.order.photos[0];
        // Forward, then back: a repeated folder visit must produce another event, not deduplicate.
        for &photo in s.order.photos.iter().skip(1).chain(s.order.photos.iter().rev()) {
            session.navigate(photo);
            let expected = if photo.folder != previous.folder { vec![expected_event(&s,depth,previous,photo)] } else { vec![] };
            let events = session.take_events();
            assert_eq!(events,expected,"depth={depth:?}, {previous:?} -> {photo:?}");
            if let Some(WindowEvent::FolderEntered { place, .. }) = events.first() {
                let run = s.order.slices.iter().find(|r| r.folders.contains(&photo.folder)).unwrap();
                assert!(Arc::ptr_eq(place,&run.place), "event shares the worker-built names");
            }
            session.navigate(photo);
            assert!(session.take_events().is_empty(), "a stationary folder produces no transition");
            previous = photo;
        }
        // A new row in an existing member has no original rank. Its run still belongs to the
        // retained snapshot; revised ranks cannot be compared against the original slice ranges.
        let node = s.folders.values().find(|n| n.path.as_path() == Path::new(DIRS[4])).unwrap();
        let mut shots = node.record.shots(&node.path);
        shots.push(shot(&node.path,0,999));
        assert!(session.reconcile(source::Update { member_listing:None, dir: (*node.path).clone(), shots: Arc::new(shots),
            stamps: ListingStamps::new(), installed: None, current: None, anchor: Some(previous), departed: Vec::new(), reread: false, compared_other: None }));
        let revised = wait(&mut session,Some(previous));
        accept(&mut session,&revised);
        session.take_events();
        let added = PhotoKey { folder: node.ix, row: 2 };
        session.navigate(added);
        assert_eq!(session.take_events(),vec![expected_event(&s,depth,previous,added)]);
    }
    // The interface can now inject both kinds into the engine queue, then use the actual drain.
    let shared = Rc::new(RefCell::new(session));
    bind(&shared);
    let events = [WindowEvent::FolderEntered { folder: FolderIx::of("R/A"), path: "R/A".into(),
        cut: Cut::Folder, top: Arc::new("R".into()),
        entered_run: true, place: place_names("A") },
        WindowEvent::WindowMoved { range: 3..7, photo: PhotoKey { folder: 3, row: 2 } }];
    for event in &events { inject_event(event.clone()); }
    assert_eq!(take_events(),events);
    assert!(take_events().is_empty());
}

/// Falsifier: return the centred target-sized span before Folder closure in rank_window_in.
/// Both separate-folder runs and interleaved merged groups must keep every touched folder whole.
#[test]
fn each_merge_layer_window_keeps_whole_folders_in_snapshot_order() {
    for (depth,s) in snapshots(1_200) {
        std::thread::spawn(move || {
            let anchors = [0, 1_199, 3_999, 4_000, 4_800, 8_399, 9_599];
            for anchor in anchors {
                let range = rank_window(&s,anchor,WINDOW_TARGET).unwrap();
                assert!(range.contains(&anchor));
                let prepared = prepare_with(s.clone(),anchor,&||false,|n| PreparedFolder::from_peek(n,ReviewPeek::Absent)).unwrap();
                assert_eq!(prepared.keys,s.order.photos[range.clone()],"{depth:?} anchor={anchor}");
                assert_eq!(prepared.target,s.order.photos[anchor]);
                let included: HashSet<_> = prepared.keys.iter().map(|k|k.folder).collect();
                for (rank,key) in s.order.photos.iter().enumerate() {
                    if included.contains(&key.folder) { assert!(range.contains(&rank),"split folder at {rank}: {depth:?}, {range:?}"); }
                }
                for run in s.order.slices.iter().filter(|r| !r.merged) {
                    if range.start < run.ranks.end && run.ranks.start < range.end {
                        assert!(range.start <= run.ranks.start && range.end >= run.ranks.end, "split single-folder run");
                    }
                }
            }
        }).join().unwrap();
    }
}

/// Falsifier: return rank zero in return_point rather than the displayed snapshot's reverse map.
/// A real accepted window and a recenter must report the shown photo's full-roll rank in every order.
#[test]
fn each_merge_layer_position_and_return_follow_the_accepted_photo() {
    for (depth,s) in snapshots(1_200) {
        let mut session = session();
        session.open_at_rank(s.clone(),0).unwrap();
        let mut ready = wait(&mut session,None);
        for turn in 0..2 {
            let ids = accept(&mut session,&ready);
            for (i,&photo) in ready.prepared.keys.iter().enumerate() {
                let mapped = session.photo(ids.id_at(i).unwrap()).unwrap();
                assert_eq!(mapped,photo);
                let rank = ready.prepared.range.start + i;
                assert_eq!(session.position(mapped),Some(Position { rank, total: 9_600 }),"{depth:?}");
                let back = session.return_point(mapped).unwrap();
                assert_eq!((back.photo,back.rank),(photo,rank),"{depth:?}");
                assert!(Arc::ptr_eq(&back.snapshot,&s));
                assert_eq!(back.snapshot.order.photos[back.rank],photo);
            }
            if turn == 1 || ready.prepared.range.end == s.order.photos.len() { break; }
            let shown = *ready.prepared.keys.last().unwrap();
            session.navigate(shown);
            ready = wait(&mut session,Some(shown));
            assert_eq!(ready.prepared.keys[ready.start],shown,"recentring keeps the displayed photo");
        }
    }
}

// The rows use generated records and the production tile builder; no window opens.
struct DividerRows {
    session: Rc<RefCell<OpenSession>>,
    shots: Arc<Vec<Shot>>,
    keys: Vec<PhotoKey>,
}
impl DividerRows {
    fn open(snapshot: Arc<RollSnapshot>, rank: usize) -> Self {
        let mut open = session();
        open.open_at_rank(snapshot, rank).unwrap();
        let ready = wait(&mut open, None);
        let ids = accept(&mut open, &ready);
        let shots = Arc::new(ready.prepared.shots);
        install_context(true, shots.clone(), Arc::new(ids));
        let session = Rc::new(RefCell::new(open));
        bind(&session);
        Self { session, shots, keys: ready.prepared.keys }
    }
    fn move_to_end(&mut self) {
        let photo = *self.keys.last().unwrap();
        let mut open = self.session.borrow_mut();
        open.navigate(photo);
        let ready = wait(&mut open, Some(photo));
        let ids = accept(&mut open, &ready);
        self.shots = Arc::new(ready.prepared.shots);
        self.keys = ready.prepared.keys;
        install_context(true, self.shots.clone(), Arc::new(ids));
    }
    fn row(&self, idx: usize) -> crate::FilmItem {
        crate::filmstrip::filmstrip_items(idx as i64, 1, self.shots.len(), 0..self.shots.len(), (false, false),
            |idx| crate::folder_grid::make_film_item(&self.shots[idx], idx, 0,
                slint::Image::default(), false, 0, 0, 0, &Default::default(), false, false, false))
            .pop().unwrap()
    }
}
impl Drop for DividerRows {
    fn drop(&mut self) {
        install_context(false, Arc::new(Vec::new()), Arc::new(ShotIndex::default()));
    }
}
fn divider_expect(item: crate::FilmItem, name: Option<&str>) {
    assert_eq!(item.divider_before, name.is_some());
    assert_eq!(item.divider_name.as_str(), name.unwrap_or(""));
}

#[test]
fn b3_divider_a_two_merged_shoots() {
    let (_, s) = snapshots(2).into_iter().find(|(d, _)| *d == Some(2)).unwrap();
    let photos = s.order.photos.iter().copied().filter(|key| {
        matches!(expected_run(Some(2), dir_ix(&s.folders[&key.folder].path)), ("shoot2" | "shoot10", false))
    }).collect();
    let s = super::tests::reordered(&s, photos, Cut::Folder);
    let rows = DividerRows::open(s.clone(), 0);
    let boundary = rows.keys.iter().position(|k| dir_ix(&s.folders[&k.folder].path) == 6).unwrap();
    for i in 0..rows.keys.len() {
        divider_expect(rows.row(i), (i == boundary).then_some("shoot10"));
    }
}

#[test]
fn b3_divider_b_each_folder_and_cards() {
    let (_, s) = snapshots(2).into_iter().find(|(d, _)| d.is_none()).unwrap();
    let rows = DividerRows::open(s.clone(), 0);
    let mut boundaries = Vec::new();
    for (i, key) in rows.keys.iter().enumerate() {
        let name = s.folders[&key.folder].path.file_name().unwrap().to_str().unwrap();
        let boundary = i > 0 && rows.keys[i - 1].folder != key.folder;
        divider_expect(rows.row(i), boundary.then_some(name));
        if boundary { boundaries.push(name); }
    }
    assert!(boundaries.contains(&"card2") && boundaries.contains(&"card10"));
    drop(rows);
    // Place the top folder after another run to exercise its empty-place name.
    let mut photos = s.order.photos.as_ref().clone();
    photos.rotate_left(2);
    let s = super::tests::reordered(&s, photos, Cut::Folder);
    let rows = DividerRows::open(s, 0);
    divider_expect(rows.row(rows.keys.len() - 2), Some("R"));
}

#[test]
fn b3_divider_c_first_visible_tile_and_moving_window() {
    let (_, s) = snapshots(2).into_iter().find(|(d, _)| *d == Some(2)).unwrap();
    let rows = DividerRows::open(s.clone(), 0);
    divider_expect(rows.row(1), None);
    let boundary = rows.keys.iter().position(|key| dir_ix(&s.folders[&key.folder].path) == 6).unwrap();
    // Each call is the first tile of a visible part; no previous tile is consulted.
    divider_expect(rows.row(boundary), Some("shoot10"));
    drop(rows);
    let (_, s) = snapshots(1_200).into_iter().find(|(d, _)| d.is_none()).unwrap();
    let mut rows = DividerRows::open(s.clone(), 0);
    rows.move_to_end();
    let start = s.order.ranks[&rows.keys[0]];
    assert!(start > 0, "the accepted window moves beyond the full list's start");
    let name = s.folders[&rows.keys[0].folder].path.file_name().unwrap().to_str().unwrap();
    divider_expect(rows.row(0), Some(name));
    drop(rows);
    divider_revision_rebuild();
}

fn divider_revision_rebuild() {
    let s = super::tests::snapshot(vec![5_000, 5_000]);
    let mut rows = DividerRows::open(s.clone(), 7_500);
    assert_eq!(rows.shots.len(), 5_000);
    let node = &s.folders[&rows.keys[0].folder];
    let expected = node.path.file_name().unwrap().to_str().unwrap();
    divider_expect(rows.row(0), Some(expected));
    let mut shots = rows.shots.as_ref().clone();
    shots.insert(0, shot(&node.path, 0, 99_999));
    rows.shots = Arc::new(shots);
    let index = Arc::new(ShotIndex::first(rows.shots.len()).owned_by(node.record.folder));
    install_context(true, rows.shots.clone(), index.clone());
    let changed = Rc::new(std::cell::Cell::new(false));
    let signal = changed.clone();
    rows.session.borrow_mut().on_source_revised(Rc::new(move |_| signal.set(true)));
    // The ordinary list keeps Library context, but its new identity has no source key yet.
    divider_expect(rows.row(0), None);
    ordinary_landed((*node.path).clone(), rows.shots.clone(), index, 0, ListingStamps::new(), None);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !changed.get() {
        let _ = rows.session.borrow_mut().poll(None);
        assert!(Instant::now() < deadline, "source revision invalidates the filmstrip");
        std::thread::sleep(Duration::from_millis(1));
    }
    divider_expect(rows.row(0), Some(expected));
}

#[test]
fn b3_divider_d_ordinary_list_defaults() {
    let (_, s) = snapshots(2).into_iter().find(|(d, _)| d.is_none()).unwrap();
    let rows = DividerRows::open(s, 0);
    install_context(false, rows.shots.clone(), Arc::new(ShotIndex::first(rows.shots.len())));
    film_dividers(0..rows.shots.len(), |_, _| panic!("an ordinary list has no dividers"));
    for i in 0..rows.keys.len() { divider_expect(rows.row(i), None); }
    divider_expect(crate::FilmItem::default(), None);
    divider_expect(crate::photo_open::pending_tile(-1, 2, (true, true)), None);
}

#[test]
fn b3_divider_e_timeline_defaults() {
    let (_, s) = snapshots(2).into_iter().find(|(d, _)| d.is_none()).unwrap();
    let s = super::tests::reordered(&s, s.order.photos.as_ref().clone(),
        Cut::Timeline(crate::roll_model::TimelineLevel::AllPhotos));
    let rows = DividerRows::open(s, 0);
    for i in 0..rows.keys.len() { divider_expect(rows.row(i), None); }
}


/// Falsifier: Read the installed window's owners instead of the whole source.
#[test]
fn counter_order_a_photo_uses_the_whole_list_for_its_order() {
    let app = crate::test_rig::bare();
    assert_eq!(app.get_order_in_use(), 0);
    for (tree, order) in [(super::tests::snapshot(vec![0, 3]), 0),
        (super::tests::snapshot(vec![4_500, 100]), 2),
        (snapshots(1).pop().unwrap().1, 1)] {
        let _rows = DividerRows::open(tree, 0);
        app.set_library_list(true);
        crate::counter_order::publish_list(&app, super::write_gate::film_index().unwrap().id_at(0));
        assert_eq!(app.get_order_in_use(), order);
    }
}

/// Falsifier: Use the loaded window's length in the counter.
#[test]
fn counter_order_c_list_counter_uses_a_global_rank() {
    let app = crate::test_rig::bare();
    app.set_library_list(true);
    let rows = DividerRows::open(super::tests::snapshot(vec![1_500; 6]), 8_100);
    let id = super::write_gate::film_index().unwrap().id_at(rows.keys.len() - 1);
    crate::counter_order::publish_list(&app, id);
    assert_eq!(app.get_hud_pos().as_str(), "9000/9000");
    assert_eq!(app.get_hud_pos_widest_a().as_str(), "0000/9000");
}

/// Falsifier: Leave the installed window in its old order when its bounds match.
#[test]
fn counter_order_d_switch_keeps_the_photo_and_replaces_neighbours_dividers_and_notice_runs() {
    let mut cases = snapshots(3);
    let each = cases.pop().unwrap().1;
    let merged = cases.into_iter().find(|(d, _)| *d == Some(2)).unwrap().1;
    let rank = merged.order.photos.iter().enumerate().find_map(|(rank,key)|
        (each.order.ranks[key] != rank && merged.folders[&key.folder].path.as_path() == Path::new(DIRS[3])).then_some(rank)).unwrap();
    let photo = merged.order.photos[rank];
    assert_ne!(each.order.ranks[&photo], rank);
    let mut open = session();
    open.open_at_rank(merged, rank).unwrap();
    let first = wait(&mut open, None);
    accept(&mut open, &first);
    open.switch_order(layer(None), photo, None);
    let next = wait(&mut open, Some(photo));
    assert!(next.ticket.moving);
    assert_eq!(next.prepared.keys[next.start], photo);
    assert_eq!(next.prepared.keys, *each.order.photos);
    let ids = accept(&mut open, &next);
    assert_eq!(open.position(photo).unwrap().rank, each.order.ranks[&photo]);
    for (i, &key) in each.order.photos.iter().enumerate().skip(1) {
        assert_eq!(open.divider_name(ids.id_at(i).unwrap()).is_some(), each.order.photos[i-1].folder != key.folder);
    }
    open.take_events();
    let next_folder = each.order.photos.iter().copied().find(|k|
        each.folders[&k.folder].path.as_path() == Path::new(DIRS[4])).unwrap();
    open.navigate(next_folder);
    assert_eq!(open.take_events(), vec![expected_event(&each, None, photo, next_folder)]);
}


/// Falsifier: Turn a pending click into an automatic move when its order changes.
#[test]
fn counter_order_f_a_click_lands_in_the_chosen_order_even_while_the_roll_changes() {
    let merged = snapshots(2).into_iter().find(|(d, _)| *d == Some(2)).unwrap().1;
    let mut open = session();
    let rank = 5;
    let photo = merged.order.photos[rank];
    for click_first in [true, false] {
        if click_first { open.open_at_rank(merged.clone(), rank).unwrap(); }
        open.prefer_order(layer(None));
        if click_first {
            let target = open.order_target(None).expect("the pending click has a photo");
            open.switch_order(layer(None), target, None);
        } else {
            open.open_at_rank(merged.clone(), rank).unwrap();
        }
        let ready = wait(&mut open, None);
        assert!(!ready.ticket.moving, "the click takes the person to the photo view");
        assert_eq!(ready.prepared.keys[ready.start], photo);
        assert_eq!(ready.prepared.source.layer, layer(None));
        accept(&mut open, &ready);
    }
}

/// A sort pick goes through the real opening worker even when the whole list fits the
/// same installed window. The selection and its return point keep their photo identity.
#[test]
fn retained_folder_list_sort_picks_keep_photo_and_replace_equal_window_bounds() {
    use crate::support::SortMethod;
    let (_, snapshot) = snapshots(3).into_iter().find(|(depth,_)| *depth == Some(1)).unwrap();
    let original = snapshot.order.photos.clone();
    let anchor = original[2];
    let mut open = session();
    open.open_at_photo(snapshot.clone(),anchor).unwrap();
    let first = wait(&mut open,None);
    let ids = accept(&mut open,&first);
    assert_eq!(open.photo(ids.id_at(first.start).unwrap()),Some(anchor));
    let mut previous = first.prepared.keys.clone();
    for desc in [false,true] {
        let mut expected = Vec::new();
        for slice in &snapshot.order.slices {
            let mut keys = original[slice.ranks.clone()].to_vec();
            keys.sort_by(|a,b| {
                let (na,nb) = (&snapshot.folders[&a.folder],&snapshot.folders[&b.folder]);
                let DateSlot::Known(ta) = na.record.date(a.row as usize) else { unreachable!() };
                let DateSlot::Known(tb) = nb.record.date(b.row as usize) else { unreachable!() };
                (if desc { tb.cmp(&ta) } else { ta.cmp(&tb) })
                    .then_with(|| crate::support::natural_name_cmp(&na.path.to_string_lossy(),&nb.path.to_string_lossy()))
                    .then(a.row.cmp(&b.row))
            });
            expected.extend(keys);
        }
        open.switch_sort(snapshot.merge_layer,Some((SortMethod::Taken,desc)),anchor,None);
        let ready = wait(&mut open,Some(anchor));
        assert_eq!(ready.prepared.range,first.prepared.range);
        assert_eq!(ready.prepared.keys,expected);
        assert_ne!(ready.prepared.keys,previous);
        assert_eq!(ready.prepared.keys[ready.start],anchor);
        let ids = accept(&mut open,&ready);
        assert_eq!(open.photo(ids.id_at(ready.start).unwrap()),Some(anchor));
        assert_eq!(open.position(anchor).unwrap().rank,ready.start);
        assert_eq!(open.return_point(anchor).unwrap().rank,snapshot.order.ranks[&anchor]);
        previous = ready.prepared.keys;
    }
}

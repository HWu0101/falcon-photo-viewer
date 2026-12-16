use super::*;
use crate::library_record::FileFacts;
use falcon_decode::{FolderScan, Shot, SrcKind, SubDir, WalkListing, dir_class::Platform, walk::RootFacts};
use std::{io, num::NonZeroU8, path::Path, sync::atomic::{AtomicUsize, Ordering}, time::{Instant, UNIX_EPOCH}};

fn layer(depth: Option<u8>) -> MergeLayer { MergeLayer(depth.map(|d| NonZeroU8::new(d).unwrap())) }
fn key(folder: u32, row: u32) -> PhotoKey { PhotoKey { folder, row } }
fn make_shot(path: &Path, name: &str, row: usize) -> Shot {
    Shot { id: row, name: name.into(), has_raw: true, has_jpg: true,
        raw: Some(path.join(format!("{name}.cr3"))), jpg: Some(path.join(format!("{name}.jpg"))),
        kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None }
}
fn node(ix: u32, parent: Option<u32>, path: &str, names: &[&str], times: &[i64], children: usize, tags: Tags, known: bool) -> Node {
    let shots: Vec<_> = names.iter().enumerate().map(|(row,name)| make_shot(Path::new(path),name,row)).collect();
    let mut record = FolderRecord::from_shots(FolderIx::of(path),tags,&shots,|p| {
        let row = shots.iter().position(|s| s.jpg.as_deref() == Some(p) || s.raw.as_deref() == Some(p)).unwrap();
        Some(FileFacts { len: 1, modified: Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000 + times[row] as u64)),
            cloud: false, hidden_system: names[row].starts_with("hidden") })
    });
    if known { for (row,&time) in times.iter().enumerate() { record.set_date(row,DateSlot::Known(time)); } }
    Node { ix, parent, path: Arc::new(path.into()), children, record: Arc::new(record), number_plan: Arc::default(), fallback: Arc::from([]),
        month_fallback: Arc::new(HashMap::new()), dates_at_listing: false, placement_ready: true }
}
fn tree(known: bool) -> Core {
    let mut c = Core::new(400.0,CellSize::SMALL);
    for n in [
        node(0,None,"R",&["B","A"],&[10,20],2,Tags::NONE,known),
        node(1,Some(0),"R/shoot10",&["p0"],&[50],0,Tags::NONE,known),
        node(2,Some(0),"R/shoot2",&["p0"],&[40],2,Tags::NONE,known),
        node(3,Some(2),"R/shoot2/camera",&["p0"],&[30],2,Tags::NONE,known),
        node(4,Some(3),"R/shoot2/camera/card10",&["p10","p2"],&[5,25],0,Tags::NONE,known),
        node(5,Some(3),"R/shoot2/camera/card2",&["p0"],&[15],0,Tags::NONE,known),
        node(6,Some(2),"R/shoot2/phone",&["p0"],&[10],0,Tags::NONE,known),
    ] { c.install(n); }
    c
}
fn run_photos(s: &RollSnapshot) -> Vec<Vec<PhotoKey>> {
    s.order.slices.iter().map(|r| s.order.photos[r.ranks.clone()].to_vec()).collect()
}

/// Falsifier: use depth == layer instead of depth == layer - 1 in runs().
#[test]
fn merge_layer_hierarchy_runs_names_and_places() {
    let cases = [
        (Some(1),vec![(0,true)],vec![vec![key(0,1),key(0,0),key(2,0),key(3,0),key(5,0),key(6,0),key(1,0),key(4,1),key(4,0)]]),
        (Some(2),vec![(0,false),(2,true),(1,true)],vec![vec![key(0,1),key(0,0)],vec![key(2,0),key(3,0),key(5,0),key(6,0),key(4,1),key(4,0)],vec![key(1,0)]]),
        (Some(3),vec![(0,false),(2,false),(3,true),(6,true),(1,false)],vec![vec![key(0,1),key(0,0)],vec![key(2,0)],vec![key(3,0),key(5,0),key(4,1),key(4,0)],vec![key(6,0)],vec![key(1,0)]]),
        (None,vec![(0,false),(2,false),(3,false),(5,false),(4,false),(6,false),(1,false)],vec![vec![key(0,1),key(0,0)],vec![key(2,0)],vec![key(3,0)],vec![key(5,0)],vec![key(4,1),key(4,0)],vec![key(6,0)],vec![key(1,0)]]),
    ];
    let places: [&[&str];7] = [&[],&["shoot10"],&["shoot2"],&["shoot2","camera"],&["shoot2","camera","card10"],&["shoot2","camera","card2"],&["shoot2","phone"]];
    for (depth,runs,photos) in cases {
        let mut c=tree(true);c.apply(Command::MergeLayer(layer(depth)));let s=c.build();
        assert_eq!(s.merge_layer,layer(depth));
        assert_eq!(s.order.slices.iter().map(|r|(r.root,r.merged)).collect::<Vec<_>>(),runs,"{depth:?}");
        assert_eq!(run_photos(&s),photos,"{depth:?}");
        for run in &s.order.slices {
            assert_eq!(run.place.iter().map(|n|n.as_ref()).collect::<Vec<_>>(),places[run.root as usize]);
            assert_eq!(run.name.as_ref(),s.folders[&run.root].path.file_name().unwrap().to_str().unwrap());
        }
    }
    // A layer deeper than this tree leaves all folders separate. Empty ancestors add no run.
    let mut c=tree(true);c.apply(Command::MergeLayer(layer(Some(9))));let deep=c.build();
    c.apply(Command::MergeLayer(layer(None)));assert_eq!(run_photos(&c.build()),run_photos(&deep));
    let mut c=Core::new(400.0,CellSize::SMALL);
    c.install(node(0,None,"R",&[],&[],1,Tags::NONE,true));
    c.install(node(1,Some(0),"R/shoot",&[],&[],1,Tags::NONE,true));
    c.install(node(2,Some(1),"R/shoot/card",&["p"],&[1],0,Tags::NONE,true));
    c.apply(Command::MergeLayer(layer(None)));
    assert_eq!(c.build().order.slices.iter().map(|s|s.root).collect::<Vec<_>>(),[2]);
}

/// Falsifier: reverse the time keys of merged runs in build_folder().
#[test]
fn merge_layer_taken_matches_legacy_date_order() {
    let mut new=tree(false);let mut old=tree(false);
    new.apply(Command::FolderSort((crate::support::SortMethod::Taken, false)));
    for c in [&mut new,&mut old] {
        c.install(node(7,Some(2),"R/shoot2/delivered",&["p"],&[2],0,Tags::EXPORT.with(Tags::FALCON_OWN),false));
        c.nodes.get_mut(&2).unwrap().children+=3;
        // Rejected is excluded by both builders. Picks has its own group in the current builder.
        c.install(node(8,Some(2),"R/shoot2/Rejected",&["p"],&[3],0,Tags::FALCON_OWN.with(Tags::REJECTED),false));
        c.install(node(9,Some(2),"R/shoot2/helper",&["hidden1","p"],&[4,6],0,Tags::HELPER,false));
    }
    for stage in 0..4 {
        for c in [&mut new,&mut old] {
            if stage==1 { c.apply(Command::Dates(vec![(key(4,0),DateSlot::Known(99),0)])); }
            if stage==2 {
                let dates=c.nodes.iter().flat_map(|(&ix,n)|(0..n.record.len()).map(move|r|(key(ix,r as u32),DateSlot::Known(100-ix as i64-r as i64),0))).collect();
                c.apply(Command::Dates(dates));
            }
            if stage==3 { c.apply(Command::Filter(true)); }
        }
        let a=new.build();let b=old.legacy_build();
        assert_eq!(a.merge_layer,MergeLayer::default());
        assert_eq!(a.revision,b.revision);assert_eq!(a.cut,b.cut);assert_eq!(a.progress,b.progress);
        assert_eq!(a.failed_folders,b.failed_folders);assert_eq!(a.included_folders,b.included_folders);
        assert_eq!(a.order_builds,b.order_builds);assert_eq!(a.date_reorders,b.date_reorders);
        assert_eq!(a.order.slices.len(),b.order.slices.len());
        // Folder now publishes date counts for a pending Timeline pick. Count the reference
        // order's local fixture photos independently, including the hidden-file stage.
        let read = b.order.photos.iter().filter(|p| b.folders[&p.folder].record.date(p.row as usize) != DateSlot::Unread).count();
        assert_eq!((a.date_progress.total, a.date_progress.read, a.date_progress.unread),
            (b.order.photos.len(), read, b.order.photos.len() - read));
        assert_eq!(a.date_progress.cloud, 0);
        assert_eq!(format!("{:?}",a.layout),format!("{:?}",b.layout));
        assert!(a.order.timeline.is_none() && b.order.timeline.is_none());
        assert_eq!(a.folders.keys().collect::<Vec<_>>(),b.folders.keys().collect::<Vec<_>>());
        for (&ix,n) in &a.folders {
            let r=&b.folders[&ix];
            assert_eq!((n.ix,n.parent,n.children,&n.path,&n.fallback,&n.month_fallback,n.placement_ready),
                (r.ix,r.parent,r.children,&r.path,&r.fallback,&r.month_fallback,r.placement_ready));
            assert_eq!((n.record.len(),n.record.folder,n.record.tags,n.record.state),(r.record.len(),r.record.folder,r.record.tags,r.record.state));
            for row in 0..n.record.len() { assert_eq!(n.record.name(row),r.record.name(row));assert_eq!(n.record.date(row),r.record.date(row)); }
        }
        for (x,y) in a.order.slices.iter().zip(&b.order.slices) {
            assert_eq!((x.root,&x.name,x.category,&x.ranks,&x.folders,x.date_span,&x.states),
                (y.root,&y.name,y.category,&y.ranks,&y.folders,y.date_span,&y.states));
            if x.root!=0 {
                assert_eq!(x.dates_settled,y.dates_settled);
                assert_eq!(&a.order.photos[x.ranks.clone()],&b.order.photos[y.ranks.clone()]);
                assert_eq!(&a.order.owners[x.ranks.clone()],&b.order.owners[y.ranks.clone()]);
                for photo in &a.order.photos[x.ranks.clone()] { assert_eq!(a.order.ranks[photo],b.order.ranks[photo]); }
            }
        }
        assert_eq!(&a.order.photos[..2], &b.order.photos[..2], "loose root photos follow Date taken too");
    }
}

/// Falsifier: use lexical names instead of natural_name_cmp in name_order().
#[test]
fn merge_layer_loose_photos_pairs_and_stable_photo_view_name_comparison() {
    let mut c=Core::new(400.0,CellSize::SMALL);
    c.install(node(0,None,"R",&["p10","p2","P2"],&[1,2,3],1,Tags::NONE,true));
    c.install(node(1,Some(0),"R/card",&["p0"],&[0],0,Tags::NONE,true));
    c.apply(Command::MergeLayer(layer(None)));let s=c.build();
    let mut photo_view:Vec<_>=(0..3).map(|r|s.folders[&0].record.shot(Path::new("R"),r)).collect();
    crate::support::sort_shots(&mut photo_view,crate::support::SortMethod::Name,false,&BTreeMap::new());
    assert_eq!(&s.order.photos[..3],&[key(0,1),key(0,2),key(0,0)]);
    assert_eq!(s.order.photos.len(),4,"each RAW+JPEG pair remains one PhotoKey");
    assert_eq!(s.order.photos[3],key(1,0),"loose root photos precede descendants");
    assert_eq!(s.order.photos[..3].iter().map(|k|s.folders[&0].record.name(k.row as usize)).collect::<Vec<_>>(),photo_view.iter().map(|s|s.name.as_str()).collect::<Vec<_>>());
    for photo in s.order.photos.iter() { let shot=s.folders[&photo.folder].record.shot(&s.folders[&photo.folder].path,photo.row as usize);assert!(shot.has_raw && shot.has_jpg); }
}

/// A Date taken run settles once, whether merged or loose. Other sorts retain their ranks.
#[test]
fn merge_layer_date_batches_only_reorder_taken() {
    use crate::support::SortMethod;
    for method in [SortMethod::Taken, SortMethod::Name] {
        for depth in [Some(1), Some(2), Some(3), None] {
            let mut c = tree(false);
            c.apply(Command::MergeLayer(layer(depth)));
            c.apply(Command::FolderSort((method, false)));
            let first = c.build();
            c.apply(Command::Dates(vec![(key(4,0),DateSlot::Known(-100),0)]));
            let partial = c.build();
            assert!(Arc::ptr_eq(&first.order.photos, &partial.order.photos));
            let dates = c.nodes.iter().flat_map(|(&ix,n)| (0..n.record.len()).map(move |r|
                (key(ix,r as u32), DateSlot::Known(100-ix as i64-r as i64), 0))).collect();
            c.apply(Command::Dates(dates));
            let finished = c.build();
            if method == SortMethod::Taken {
                assert_eq!(finished.date_reorders, first.order.slices.len());
                assert_eq!(finished.order_builds, first.order_builds + 1);
                assert_ne!(finished.order.photos, first.order.photos);
            } else {
                assert!(Arc::ptr_eq(&first.order.ranks, &finished.order.ranks));
            }
            assert_eq!(c.build().order_builds, finished.order_builds);
        }
    }
}

/// Falsifier: pass only the first slice's range to FixedCells::new in build_folder().
#[test]
fn merge_layer_layout_has_one_heading_per_run() {
    for depth in [Some(1),Some(2),Some(3),None] {
        let mut c=tree(true);c.apply(Command::MergeLayer(layer(depth)));let s=c.build();
        assert_eq!(s.layout.headings_in(0.0..s.layout.height()),(0..s.order.slices.len()).collect::<Vec<_>>());
        for (ix,run) in s.order.slices.iter().enumerate() {
            let heading=s.layout.heading_rect(ix).unwrap();
            assert!(heading.y+heading.h<=s.layout.tile_rect(run.ranks.start).unwrap().y);
        }
        assert!(s.layout.heading_rect(s.order.slices.len()).is_none());
    }
}

/// Falsifier: make folder_groups() return separate name-ordered folders when MergeLayer is None.
#[test]
fn merge_layer_timeline_keeps_its_own_order_across_folder_choices() {
    let mut c=tree(true);
    c.install(node(7,Some(2),"R/shoot2/000export",&["p"],&[1],0,Tags::EXPORT.with(Tags::FALCON_OWN),true));
    c.nodes.get_mut(&2).unwrap().children+=1;
    for n in c.nodes.values_mut() { let record=Arc::make_mut(&mut n.record);for row in 0..record.len() {record.set_date(row,DateSlot::Known(1));} }
    c.apply(Command::Cut(Cut::Timeline(TimelineLevel::AllPhotos)));let first=c.build();
    let mut current=first.order.photos.clone();
    for depth in [Some(1),Some(3),None,Some(2)] {
        c.apply(Command::MergeLayer(layer(depth)));let same=c.build();
        assert!(Arc::ptr_eq(&same.order.photos,&current));
        // Also force a fresh Timeline build; a cached old order alone would not pin the contract.
        c.timeline_dirty=true;let fresh=c.build();assert_eq!(fresh.order.photos,first.order.photos);
        current=fresh.order.photos.clone();
    }
}

struct CountedTree(AtomicUsize);
impl Lister for CountedTree {
    fn root(&self,_:&Path)->RootFacts {RootFacts::default()}
    fn list(&self,path:&Path,_:&[&str],_:&(dyn Fn()->bool+Sync))->io::Result<WalkListing> {
        self.0.fetch_add(1,Ordering::SeqCst);
        let root=path==Path::new("R");
        Ok(WalkListing {scan:FolderScan {shots:(0..30).map(|i|make_shot(path,&format!("p{}",30-i),i)).collect(),
            metadata:BTreeMap::new(),appledouble:0,enumerate_ms:0,headers_ms:0,finish_ms:0,header_reads:0,readers:1,changed_sources:HashSet::new()},
            subdirs:if root {vec![SubDir {name:"card".into(),link:false,attrs:0,st_flags:0,dev:None}]} else {vec![]},markers:vec![false]})
    }
}
fn wait(model:&mut RollModel,predicate:impl Fn(&RollSnapshot)->bool)->Arc<RollSnapshot> {
    let deadline=Instant::now()+Duration::from_secs(15);
    loop {
        model.install_ready(4);
        if let Some(s)=model.snapshot().filter(|s|predicate(s)) {return s.clone();}
        assert!(Instant::now()<deadline,"worker publication deadline");thread::sleep(Duration::from_millis(1));
    }
}

/// Falsifier: ignore Command::MergeLayer instead of invalidating the Folder order.
#[test]
fn merge_layer_worker_switch_publishes_once_reads_nothing_and_keeps_photo_anchor() {
    let lister=Arc::new(CountedTree(AtomicUsize::new(0)));
    let mut m=RollModel::start(lister.clone(),"R".into(),WalkConfig {platform:Platform::Windows,home:None,
        own_names:vec![],export_manifest:"falcon_export.json".into(),limits:falcon_decode::walk::WalkLimits::default()},400.0,CellSize::SMALL).unwrap();
    let first=wait(&mut m,|s|s.progress==Progress::Finished);let reads=lister.0.load(Ordering::SeqCst);
    let anchor=first.anchor(first.layout.tile_rect(15).unwrap().y+0.25,80.0).unwrap();
    let mut previous=first;
    for depth in [None,Some(1),Some(3),Some(2)] {
        MODEL_ROWS.with(|v|v.set(0));m.merge_layer(layer(depth));
        let next=wait(&mut m,|s|s.merge_layer==layer(depth));
        assert_eq!(next.revision,previous.revision+1,"one snapshot for the changed value");
        assert_eq!(MODEL_ROWS.with(|v|v.get()),0,"no row work on the calling thread");
        assert_eq!(lister.0.load(Ordering::SeqCst),reads,"no further directory or header read");
        assert_eq!(m.installed,2);
        let scroll=next.restore(anchor,80.0).unwrap();
        assert_eq!(next.layout.tile_rect(next.order.ranks[&anchor.photo]).unwrap().y-scroll,anchor.offset);
        assert_eq!(next.order.photos[next.order.ranks[&anchor.photo]],anchor.photo);
        m.merge_layer(layer(depth));
        // Ask the worker for its actual last publication after the no-op command.
        // An unchanged viewport no longer creates a publication to use as a barrier.
        let barrier=m.share_order().recv_timeout(Duration::from_secs(15)).expect("worker publication barrier");
        assert_eq!(barrier.revision,next.revision,"same value publishes no extra snapshot");
        assert_eq!(barrier.order_builds,next.order_builds);
        previous=barrier;
    }
    m.cancel();
}

/// The interface has one heading for every run, in run order, at each merge layer.
/// The existing tree gives loose photos to the root, both shoots and the camera,
/// with two card folders under the camera and a phone beside it. Nothing draws.
///
/// Keeping only merged slices in roll_headings::place drops the single-folder headings.
#[test]
fn merge_layer_interface_has_one_heading_per_run() {
    use slint::Model;

    let app = crate::test_rig::bare();
    app.set_library_view(true);
    let cases: &[(Option<u8>, &[&str])] = &[
        (None, &["R", "shoot2", "camera", "card2", "card10", "phone", "shoot10"]),
        (Some(2), &["R", "shoot2", "shoot10"]),
        (Some(3), &["R", "shoot2", "camera", "phone", "shoot10"]),
    ];
    for &(depth, expected) in cases {
        crate::roll_headings::clear(&app);
        let mut core = tree(true);
        core.apply(Command::MergeLayer(layer(depth)));
        let snapshot = core.build();
        assert_eq!(snapshot.order.slices.len(), expected.len(), "{depth:?}: the tree's runs");
        let view = crate::roll_picture::View {
            pos: crate::roll_view::TOP_PAD,
            width: 400.0,
            height: snapshot.layout.height() + 1.0,
            reach: 0.0,
            scale: 1.0,
        };
        crate::roll_headings::place(&app, &snapshot, &view);
        let heads = app.get_roll_heads();
        let tops = app.get_roll_head_tops();
        assert_eq!(heads.row_count(), expected.len(), "{depth:?}: one interface heading per run");
        assert_eq!(tops.row_count(), expected.len(), "{depth:?}: one position per heading");
        assert_eq!(
            heads.iter().map(|head| head.name.to_string()).collect::<Vec<_>>(),
            expected,
            "{depth:?}: the interface names each run in order",
        );
        for (ix, run) in snapshot.order.slices.iter().enumerate() {
            let heading = snapshot.layout.heading_rect(ix).expect("each run has a heading rectangle");
            let tile = snapshot.layout.tile_rect(run.ranks.start).expect("each run has a first tile");
            assert_eq!(tops.row_data(ix), Some(heading.y.round() as i32), "{depth:?}: heading {ix} is at its run");
            assert_eq!(heading.y + heading.h, tile.y, "{depth:?}: heading {ix} ends at its run's first tile");
        }
    }
    crate::roll_headings::clear(&app);
}

/// The same generated listing enters both production builders. Keep the assertions in numeric
/// scan positions so a disagreement reports the method, direction and rows only.
#[test]
fn folder_sort_matches_photo_view_all_seven_methods_and_both_directions() {
    use crate::support::{self, SortMethod, TakenRow};
    use std::fs::{self, FileTimes};
    use std::io::Write;
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }
    let nonce = std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("falcon-order-{}-{nonce}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let _temp = Temp(dir.clone());
    let png: &[u8] = &[137,80,78,71,13,10,26,10,0,0,0,13,73,72,68,82,0,0,0,1,0,0,0,1,8,2,0,0,0,144,119,83,222,0,0,0,12,73,68,65,84,120,156,99,96,100,98,6,0,0,14,0,7,215,111,228,120,0,0,0,0,73,69,78,68,174,66,96,130];
    let jpeg = falcon_decode::encode_jpeg_rgb(&[2,4,6], 1, 1, 90).unwrap();
    let time = |n: u64| UNIX_EPOCH + Duration::from_secs(1_700_000_000 + n);
    for (i,n) in [2,10,1,12,3,11].into_iter().enumerate() {
        let extension = if i % 3 == 0 { "jpg" } else { "png" };
        let path = dir.join(n.to_string()).with_extension(extension);
        let mut file = fs::File::create(path).unwrap();
        file.write_all(if extension == "jpg" { &jpeg } else { png }).unwrap();
        file.write_all(&[0][..i % 2]).unwrap();
        let times = FileTimes::new().set_modified(time(((5-i) % 3) as u64));
        #[cfg(windows)]
        let times = { use std::os::windows::fs::FileTimesExt; times.set_created(time((i % 2) as u64)) };
        file.set_times(times).unwrap();
    }
    let scan = falcon_decode::scan_folder_with_metadata(&dir).unwrap();
    let shots = scan.shots.clone();
    let metadata = scan.metadata.clone();
    assert_eq!(shots.len(),6);
    let dir_text = dir.to_str().unwrap();
    let mut n = node(0,None,dir_text,&[],&[],0,Tags::NONE,false);
    let mut record = FolderRecord::from_scan(n.record.folder,Tags::NONE,&scan);
    let mut saved = BTreeMap::new();
    let mut dates = Vec::new();
    for (i,shot) in shots.iter().enumerate() {
        let rating = [4,1,4,3,1,0][i];
        record.set_marks(i,rating);
        saved.insert(shot.name.clone(),support::Sel { rating,..Default::default() });
        let date = [None,Some(1_700_000_003),Some(1_700_000_001),None,Some(1_700_000_003),None][i];
        record.set_date(i,date.map_or(DateSlot::KnownAbsent,DateSlot::Known));
        let path = shot.jpg.clone().unwrap();
        dates.push(TakenRow { modified:metadata[&path].modified().ok(),path,date });
    }
    support::merge_taken_rows(dates);
    n.record = Arc::new(record);
    let mut c = Core::new(400.0,CellSize::MEDIUM);
    c.install(n);
    let scan_positions: HashMap<_,_> = shots.iter().enumerate().map(|(i,s)|(s.name.as_str(),i as u32)).collect();
    for method in [SortMethod::Name,SortMethod::Taken,SortMethod::Modified,SortMethod::Created,
        SortMethod::Size,SortMethod::Kind,SortMethod::Rating] {
        for desc in [false,true] {
            let mut expected=shots.clone();
            support::sort_scanned_shots(&mut expected,method,desc,&saved,&metadata);
            c.apply(Command::FolderSort((method,desc)));
            let actual=c.build();
            assert_eq!(actual.order.photos.iter().map(|k|k.row).collect::<Vec<_>>(),
                expected.iter().map(|s|scan_positions[s.name.as_str()]).collect::<Vec<_>>(),"{method:?} descending={desc}");
        }
    }
}

#[test]
fn merged_folder_sort_keeps_folder_and_scan_ties_in_both_directions() {
    use crate::support::SortMethod;
    let mut c = tree(false);
    c.apply(Command::MergeLayer(layer(Some(1))));
    for (&ix,n) in &c.nodes {
        for row in 0..n.record.len() { n.record.set_marks(row, u8::from(ix == 3)); }
    }
    c.apply(Command::FolderSort((SortMethod::Rating,false)));
    let mut expected=c.nodes.keys().copied().collect::<Vec<_>>();
    expected.sort_by(|a,b| crate::support::natural_name_cmp(&c.nodes[a].path.to_string_lossy(),&c.nodes[b].path.to_string_lossy()));
    let tied=expected.iter().filter(|&&f|f!=3).flat_map(|&f|(0..c.nodes[&f].record.len()).map(move|r|key(f,r as u32))).collect::<Vec<_>>();
    let ascending = c.build();
    assert_eq!(&ascending.order.photos[..tied.len()], &tied);
    assert_eq!(ascending.order.photos.last(),Some(&key(3,0)));
    c.apply(Command::FolderSort((SortMethod::Rating,true)));
    let descending=c.build();
    assert_eq!(descending.order.photos.first(),Some(&key(3,0)));
    assert_eq!(&descending.order.photos[1..], &tied);
}

#[test]
fn merged_name_runs_share_the_ordinary_order_and_keep_the_earlier_folder_on_ties() {
    use crate::support::{sort_scanned_shots, SortMethod};
    let mut core = Core::new(800.0, CellSize::MEDIUM);
    let names = |numbers: &[u8]| numbers.iter().map(u8::to_string).collect::<Vec<_>>();
    let left = names(&[10, 2, 3]);
    let right = names(&[11, 2, 4]);
    let a = PathBuf::from(0.to_string()).join(1.to_string());
    let b = a.join(2.to_string());
    core.install(node(0, None, "0", &[], &[], 1, Tags::NONE, false));
    core.install(node(1, Some(0), a.to_str().unwrap(), &left.iter().map(String::as_str).collect::<Vec<_>>(),
        &[0; 3], 1, Tags::NONE, false));
    let mut ordinary = core.nodes[&1].record.shots(&a);
    sort_scanned_shots(&mut ordinary, SortMethod::Name, false, &Default::default(), &Default::default());
    let single = core.build();
    assert_eq!(*single.order.photos, ordinary.iter().map(|shot|
        key(1, left.iter().position(|name| name == &shot.name).unwrap() as u32)).collect::<Vec<_>>());
    core.install(node(2, Some(1), b.to_str().unwrap(), &right.iter().map(String::as_str).collect::<Vec<_>>(),
        &[0; 3], 0, Tags::NONE, false));
    assert_eq!(*core.build().order.photos, [key(1,1),key(2,1),key(1,2),key(2,2),key(1,0),key(2,0)]);
    core.apply(Command::FolderSort((SortMethod::Name, true)));
    assert_eq!(*core.build().order.photos, [key(2,0),key(1,0),key(2,2),key(1,2),key(1,1),key(2,1)]);
}

fn folder_roots(s: &RollSnapshot) -> Vec<u32> {
    s.order.slices.iter().map(|slice| slice.root).collect()
}

thread_local! {
    pub(super) static PHOTO_SORT_KEYS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[test]
fn folder_order_moves_cached_slices_without_sorting_their_photos_again() {
    use crate::support::SortMethod;
    fn compare_full_build(c: &mut Core, cached: &RollSnapshot) {
        c.order_dirty = true;
        let full = c.build();
        assert!(PHOTO_SORT_KEYS.with(|count| count.get()) > 0, "reference sorted photos");
        assert!(cached.order.photos == full.order.photos && cached.order.owners == full.order.owners);
        assert!(cached.order.ranks == full.order.ranks && cached.order.folder_slices == full.order.folder_slices);
        assert!(cached.order.slices == full.order.slices, "slice bounds, states, dates and chips");
        assert_eq!(cached.date_progress, full.date_progress);
    }

    let mut c = tree(false);
    c.nodes.get_mut(&2).unwrap().children += 1;
    c.install(node(7, Some(2), "R/shoot2/out", &["p"], &[70], 0, Tags::EXPORT.with(Tags::FALCON_OWN), false));
    c.install(node(8, Some(0), "R/empty", &[], &[], 0, Tags::NONE, false));
    c.nodes.get_mut(&0).unwrap().children += 1;
    c.apply(Command::FolderSort((SortMethod::Size, false)));
    let initial = c.build();
    c.apply(Command::FolderOrder(FolderOrder { method: FolderOrderMethod::Name, descending: true }));
    PHOTO_SORT_KEYS.with(|count| count.set(0));
    let picked = c.build();
    assert_eq!(PHOTO_SORT_KEYS.with(|count| count.get()), 0);
    assert_ne!(folder_roots(&picked), folder_roots(&initial));
    compare_full_build(&mut c, &picked);

    c.apply(Command::FolderOrder(FolderOrder { method: FolderOrderMethod::Earliest, descending: false }));
    c.apply(Command::Progress(Progress::Finished));
    let provisional = c.build();
    let dates = c.nodes.iter().flat_map(|(&ix, n)| (0..n.record.len()).map(move |row|
        (key(ix, row as u32), DateSlot::Known(i64::from(ix)), 128))).collect();
    c.apply(Command::Dates(dates));
    PHOTO_SORT_KEYS.with(|count| count.set(0));
    let settled = c.build();
    assert_eq!(PHOTO_SORT_KEYS.with(|count| count.get()), 0);
    assert_ne!(folder_roots(&settled), folder_roots(&provisional));
    assert!(settled.date_progress.complete && settled.date_progress.unread == 0);
    compare_full_build(&mut c, &settled);

    // Coalescing a photo sort with the sibling pick must take the full path.
    c.apply(Command::FolderOrder(FolderOrder::default()));
    c.apply(Command::FolderSort((SortMethod::Name, true)));
    PHOTO_SORT_KEYS.with(|count| count.set(0));
    let changed = c.build();
    assert!(PHOTO_SORT_KEYS.with(|count| count.get()) > 0);
    compare_full_build(&mut c, &changed);
}

#[test]
fn folder_order_uses_subtree_extrema_in_both_layers_and_keeps_empty_groups_last() {
    use FolderOrderMethod::{Earliest, Latest, Name};
    let mut c = Core::new(400.0, CellSize::SMALL);
    // The two names give day, month, year. The earlier folder has the later last photo,
    // in a child. Its duplicate photo names must retain their natural folder tie order.
    for n in [
        node(0, None, "R", &[], &[], 5, Tags::NONE, true),
        node(1, Some(0), "R/01122026", &["p"], &[31], 0, Tags::NONE, true),
        node(2, Some(0), "R/02112026", &["p"], &[2], 1, Tags::NONE, true),
        node(3, Some(2), "R/02112026/sub", &["p"], &[50], 0, Tags::NONE, true),
        node(4, Some(0), "R/empty10", &[], &[], 0, Tags::NONE, true),
        node(5, Some(0), "R/empty2", &[], &[], 0, Tags::NONE, true),
        node(6, Some(0), "R/tie", &["p"], &[31], 0, Tags::NONE, true),
    ] { c.install(n); }
    let default = c.build();
    assert_eq!(default.folder_order, FolderOrder { method: Name, descending: false });
    assert_eq!(folder_roots(&default), [1, 2, 5, 4, 6]);
    for (method, descending, roots) in [
        (Earliest, false, [2, 1, 6, 5, 4]), (Earliest, true, [1, 6, 2, 5, 4]),
        (Latest, false, [1, 6, 2, 5, 4]), (Latest, true, [2, 1, 6, 5, 4]),
        (Name, true, [6, 4, 5, 2, 1]),
    ] {
        c.apply(Command::FolderOrder(FolderOrder { method, descending }));
        let s = c.build();
        assert_eq!(folder_roots(&s), roots);
        let group = &s.order.slices[s.order.folder_slices[&2]];
        assert_eq!(s.order.photos[group.ranks.clone()], [key(2, 0), key(3, 0)]);
    }
    c.apply(Command::FolderOrder(FolderOrder { method: Earliest, descending: false }));
    c.apply(Command::MergeLayer(layer(None)));
    assert_eq!(folder_roots(&c.build()), [2, 3, 1, 6]);
    c.apply(Command::FolderOrder(FolderOrder { method: Latest, descending: false }));
    let s = c.build();
    assert_eq!(folder_roots(&s), [1, 6, 2, 3]);
    // A member missing from a retained list must also be missing from its group's date.
    let mut ranks = (*s.order.ranks).clone();
    ranks.remove(&key(3, 0));
    let retained = retained_order(&s.folders, |key| ranks.contains_key(&key), MergeLayer::default(), s.folder_sort,
        s.folder_order, RetainedFolderOrder { snapshot: &s, expanded: &Arc::default(), adoptions: None, previous: None });
    assert_eq!(*retained.photos, [key(2, 0), key(1, 0), key(6, 0)]);
    c.nodes.get_mut(&2).unwrap().children += 1;
    c.install(node(7, Some(2), "R/02112026/z", &["p"], &[1], 0, Tags::NONE, true));
    c.apply(Command::FolderOrder(FolderOrder { method: Earliest, descending: false }));
    assert_eq!(folder_roots(&c.build()), [2, 7, 3, 1, 6]);
}

#[test]
fn folder_order_waits_for_discovery_and_all_visible_local_dates_then_restores_the_anchor() {
    let mut c = Core::new(240.0, CellSize::SMALL);
    c.install(node(0, None, "R", &[], &[], 3, Tags::NONE, false));
    for ix in 1..=3 {
        c.install(node(ix, Some(0), &format!("R/{ix}"), &["p"], &[i64::from(ix)], 0, Tags::NONE, false));
    }
    c.apply(Command::FolderOrder(FolderOrder { method: FolderOrderMethod::Earliest, descending: false }));
    let first = c.build();
    assert_eq!(folder_roots(&first), [1, 2, 3]);
    let current = key(1, 0);
    let start = first.photo_rect(current).unwrap().y;
    let anchor = first.anchor_for(start, 1.0, Some(current), None).unwrap();
    assert_eq!(anchor.photo, current);
    c.apply(Command::Dates(vec![(key(3, 0), DateSlot::Known(5), 0)]));
    let partial = c.build();
    assert!(Arc::ptr_eq(&first.order.ranks, &partial.order.ranks));
    c.apply(Command::Progress(Progress::Finished));
    let walked = c.build();
    assert!(Arc::ptr_eq(&first.order.ranks, &walked.order.ranks));
    c.apply(Command::Dates(vec![(key(1, 0), DateSlot::Known(25), 0), (key(2, 0), DateSlot::Known(15), 0)]));
    let settled = c.build();
    assert_eq!(settled.order_builds, first.order_builds + 1);
    assert_eq!(folder_roots(&settled), [3, 2, 1]);
    let restored = settled.restore(anchor, 1.0).unwrap();
    assert_eq!(settled.photo_rect(current).unwrap().y - restored, anchor.offset);
    assert!(Arc::ptr_eq(&settled.order.ranks, &c.build().order.ranks));
}

#[test]
fn folder_order_uses_the_selected_photo_date_and_listed_fallbacks() {
    use crate::support::SortMethod::{Created, Kind, Modified, Name, Rating, Size, Taken};
    let mut c = Core::new(400.0, CellSize::SMALL);
    c.install(node(0, None, "R", &[], &[], 3, Tags::NONE, true));
    let base = 1_700_000_000;
    c.clock.seed_day_offset(base, 0);
    // The third capture date is absent. Its listing's modification time is 20.
    for (ix, modified, created, taken) in [(1, 30, 30, Some(10)), (2, 10, 20, Some(30)), (3, 20, 10, None)] {
        let mut n = node(ix, Some(0), &format!("R/{ix}"), &["p"], &[1], 0, Tags::NONE, false);
        let shots = [make_shot(&n.path, "p", 0)];
        let stamp = |delta| UNIX_EPOCH + Duration::from_secs((base + delta) as u64);
        let mut record = FolderRecord::from_listing(n.record.folder, Tags::NONE, &shots, |_| {
            Some((FileFacts { len: 1, modified: Some(stamp(modified)), cloud: false, hidden_system: false }, Some(stamp(created))))
        });
        record.set_date(0, taken.map_or(DateSlot::KnownAbsent, |delta| DateSlot::Known(base + delta)));
        n.record = Arc::new(record);
        c.install(n);
    }
    c.apply(Command::FolderOrder(FolderOrder { method: FolderOrderMethod::Latest, descending: false }));
    // Warm listings use capture dates even before discovery ends. Photo direction is independent.
    for method in [Name, Modified, Created, Taken, Size, Kind, Rating] {
        c.apply(Command::FolderSort((method, true)));
        let expected = match method { Modified => [2, 3, 1], Created => [3, 2, 1], _ => [1, 3, 2] };
        assert_eq!(folder_roots(&c.build()), expected);
    }
}

pub(crate) fn reorder_for_review_test() {
    let mut core = tree(false);
    core.build();
    core.apply(Command::FolderSort((crate::support::SortMethod::Size, true)));
    core.build();
}

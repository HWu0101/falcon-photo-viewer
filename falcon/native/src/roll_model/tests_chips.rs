use super::*;
use crate::library_record::FileFacts;
use falcon_decode::{dir_class::Platform, walk::RootFacts, FolderScan, Shot, SrcKind, SubDir, WalkListing};
use std::{io, num::NonZeroU8, path::Path, time::{Instant, UNIX_EPOCH}};

thread_local! { pub(super) static CHIP_FOLDERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

fn layer(depth: Option<u8>) -> MergeLayer { MergeLayer(depth.map(|d| NonZeroU8::new(d).unwrap())) }
fn shot(path: &Path, row: usize) -> Shot {
    Shot { id: row, name: format!("p{row}"), has_raw: true, has_jpg: true,
        raw: Some(path.join(format!("p{row}.cr3"))), jpg: Some(path.join(format!("p{row}.jpg"))),
        kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None }
}
fn node(ix: u32, parent: Option<u32>, path: &str, count: usize, children: usize, tags: Tags, hidden: bool) -> Node {
    let shots: Vec<_> = (0..count).map(|r| shot(Path::new(path), r)).collect();
    let mut record = FolderRecord::from_shots(FolderIx::of(path), tags, &shots, |_| Some(FileFacts {
        len: 1, modified: Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000)), cloud: false, hidden_system: hidden,
    }));
    for row in 0..count { record.set_date(row, DateSlot::Known((row * 37 % count) as i64 * 2000 + ix as i64)); }
    Node { ix, parent, path: Arc::new(path.into()), children, record: Arc::new(record), number_plan: Arc::default(), fallback: Arc::from([]),
        month_fallback: Arc::new(HashMap::new()), dates_at_listing: false, placement_ready: true }
}
/// The group's folders (its `parts`) by their paths: the hint's count, its tooltip, its expanded headings.
fn names(slice: &Slice) -> Vec<&str> { slice.parts.iter().map(|p| p.path.as_ref()).collect() }
fn nested() -> Core {
    let mut c = Core::new(400.0, CellSize::SMALL);
    c.merge_layer = layer(Some(1));
    for n in [
        node(0,None,"R",1,4,Tags::NONE,false),
        node(1,Some(0),"R/camera10",0,2,Tags::NONE,false),
        node(2,Some(1),"R/camera10/card1",1,0,Tags::NONE,false),
        node(3,Some(1),"R/camera10/card2",1,0,Tags::NONE,false),
        node(4,Some(0),"R/camera2",1,1,Tags::NONE,false),
        node(5,Some(4),"R/camera2/card",1,0,Tags::NONE,false),
        node(6,Some(0),"R/phone",1,0,Tags::NONE,false),
        node(7,Some(0),"R/empty",0,0,Tags::NONE,false),
    ] { c.install(n); }
    c
}

/// A group's folders (until 27 November 2026 its name chips, one per direct subfolder): every folder that gives it
/// photos, at any depth, the group's own folder as "/", by path from it, in the Library's folder order: by name (the
/// default), natural then plain spelling, a folder before the folders inside it.
/// Falsifier: reverse the order in Core::parts.
#[test]
fn chips_nested_cards_count_with_cameras_in_natural_then_plain_name_order() {
    let mut c = nested();
    let s = c.build();
    assert_eq!(names(&s.order.slices[0]), ["/", "/ camera2", "/ camera2 / card", "/ camera10 / card1", "/ camera10 / card2", "/ phone"]);
    // Equal natural names use plain spelling, independently of unordered folder-map discovery.
    c.nodes.get_mut(&6).unwrap().path = Arc::new("R/CAMERA2".into());
    c.order_dirty = true;
    assert_eq!(names(&c.build().order.slices[0]), ["/", "/ CAMERA2", "/ camera2", "/ camera2 / card", "/ camera10 / card1", "/ camera10 / card2"]);
    // A manifest export gives its photos only to the run's Exports group.
    c.install(node(8,Some(7),"R/empty/delivered",1,0,Tags::EXPORT.with(Tags::FALCON_OWN),false));
    c.nodes.get_mut(&7).unwrap().children = 1;
    let s = c.build();
    assert_eq!(names(&s.order.slices[0]), ["/", "/ CAMERA2", "/ camera2", "/ camera2 / card", "/ camera10 / card1", "/ camera10 / card2"]);
    assert_eq!(s.order.slices[1].category, Category::Exports);
    assert_eq!(names(&s.order.slices[1]), ["/ empty / delivered"]);
}

/// Falsifier: use record.len() > 0 instead of surviving keys to identify contributors.
#[test]
fn chips_filtered_out_photos_give_none_and_return_when_filter_is_off() {
    let mut c = Core::new(400.0, CellSize::SMALL);
    c.merge_layer = layer(Some(1));
    for n in [node(0,None,"R",1,2,Tags::NONE,false),
        node(1,Some(0),"R/hidden",2,0,Tags::NONE,true),
        node(2,Some(0),"R/helper",2,0,Tags::HELPER,false)] { c.install(n); }
    assert_eq!(names(&c.build().order.slices[0]), ["/", "/ helper", "/ hidden"]);
    c.apply(Command::Filter(true));
    let hidden = c.build();
    assert_eq!(hidden.order.photos.len(), 1);
    assert_eq!(names(&hidden.order.slices[0]), ["/"], "one folder: no hint");
    c.apply(Command::Filter(false));
    assert_eq!(names(&c.build().order.slices[0]), ["/", "/ helper", "/ hidden"]);
}

/// A merged group whose photos all lie in its own folder is one folder: no hint.
/// Falsifier: count the run's folders with no photos among its parts.
#[test]
fn chips_loose_top_photos_give_no_chip() {
    let mut c = Core::new(400.0, CellSize::SMALL);
    c.merge_layer = layer(Some(1));
    c.install(node(0,None,"R",3,1,Tags::NONE,false));
    c.install(node(1,Some(0),"R/empty",0,0,Tags::NONE,false));
    let s = c.build();
    assert_eq!(s.order.photos.len(), 3);
    assert!(s.order.slices[0].merged);
    assert_eq!(names(&s.order.slices[0]), ["/"]);
    assert_eq!(crate::roll_headings::hint_words(&s.order.slices[0]), "");
}

/// Falsifier: give each single-folder run a chip containing its own name.
#[test]
fn chips_unmerged_runs_have_none_under_every_layer() {
    for depth in [Some(2),Some(3),None] {
        let mut c = nested();
        c.apply(Command::MergeLayer(layer(depth)));
        let s = c.build();
        let singles: Vec<_> = s.order.slices.iter().filter(|s| !s.merged).collect();
        assert!(!singles.is_empty());
        assert!(singles.iter().all(|s| s.parts.len() <= 1 && crate::roll_headings::hint_words(s).is_empty()));
    }
}

struct WideTree;
impl Lister for WideTree {
    fn root(&self, _: &Path) -> RootFacts { RootFacts::default() }
    fn list(&self, path: &Path, _: &[&str], _: &(dyn Fn()->bool+Sync)) -> io::Result<WalkListing> {
        let root = path == Path::new("R");
        Ok(WalkListing {
            scan: FolderScan { shots: if root { vec![] } else { vec![shot(path,0)] },
                metadata: BTreeMap::new(), appledouble: 0, enumerate_ms: 0, headers_ms: 0, finish_ms: 0,
                header_reads: 0, readers: 1, changed_sources: HashSet::new() },
            subdirs: if root { (0..2000).rev().map(|i| SubDir { name: format!("camera{i}").into(), link: false,
                attrs: 0, st_flags: 0, dev: None }).collect() } else { vec![] }, markers: vec![false],
        })
    }
}
fn wait(model: &mut RollModel, predicate: impl Fn(&RollSnapshot)->bool) -> Arc<RollSnapshot> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        model.install_ready(INSTALL_PER_FRAME);
        if let Some(s) = model.snapshot().filter(|s| predicate(s)) { return s.clone(); }
        assert!(Instant::now() < deadline, "worker publication deadline");
        thread::sleep(Duration::from_millis(1));
    }
}

/// Falsifier: bypass the worker's Core::parts call and publish the folders with no paths.
#[test]
fn chips_two_thousand_folders_are_complete_on_worker_and_shared_on_caller() {
    CHIP_FOLDERS.with(|v| v.set(0));
    let mut model = RollModel::start(Arc::new(WideTree), "R".into(), WalkConfig {
        platform: Platform::Windows, home: None, own_names: vec![], export_manifest: "falcon_export.json".into(),
        limits: falcon_decode::walk::WalkLimits::default(),
    }, 400.0, CellSize::SMALL).unwrap();
    model.merge_layer(layer(Some(1)));
    let first = wait(&mut model, |s| s.progress == Progress::Finished && s.merge_layer == layer(Some(1)));
    assert_eq!(model.installed, 2001);
    assert_eq!(first.order.photos.len(), 2000);
    let chips = first.order.slices[0].parts.clone();
    assert_eq!(chips.len(), 2000, "the worker publishes the whole list of folders");
    for (i, part) in chips.iter().enumerate() { assert_eq!(part.path.as_ref(), format!("/ camera{i}")); }
    assert!(Arc::ptr_eq(&chips, &first.order.slices[0].parts));
    model.layout(600.0, CellSize::SMALL);
    let resized = wait(&mut model, |s| s.revision > first.revision);
    assert!(Arc::ptr_eq(&chips, &resized.order.slices[0].parts), "metadata/layout retains the folders' storage");
    assert_eq!(CHIP_FOLDERS.with(|v| v.get()), 0, "install, setters, snapshot and cloning never build chips on caller");
    model.cancel();
}

fn timing_nodes() -> Vec<Node> {
    // Exactly 2,000 folders including root, 150 logical RAW+JPEG pairs each. Two levels below
    // root exercise all requested merge depths; times overlap across folders and names are unpadded.
    let mut nodes = vec![node(0,None,"R",150,19,Tags::NONE,false)];
    for ix in 1..=19 {
        nodes.push(node(ix,Some(0),&format!("R/shoot{ix}"),150,0,Tags::NONE,false));
    }
    for ix in 20..2000 {
        let parent = 1 + (ix - 20) % 19;
        nodes[parent as usize].children += 1;
        nodes.push(node(ix,Some(parent),&format!("R/shoot{parent}/card{ix}"),150,0,Tags::NONE,false));
    }
    nodes
}

/// Measurement, not a wall-clock assertion. Run explicitly with --ignored --nocapture.
#[test]
#[ignore = "prescribed 300k-record worker timing comparison"]
fn chips_merge_layers_300k_records_2000_folders_worker_timing() {
    let nodes = timing_nodes();
    assert_eq!(nodes.len(), 2000);
    assert_eq!(nodes.iter().map(|n| n.record.len()).sum::<usize>(), 300_000);
    thread::Builder::new().name("falcon-order-timing".into()).spawn(move || {
        let modes = [Some(2),Some(1),Some(2),Some(3),None]; // index 0 is frozen legacy
        let mut samples: [Vec<f64>;5] = std::array::from_fn(|_| Vec::new());
        for round in 0..5 {
            for offset in 0..5 {
                let mode = (offset + round) % 5;
                let mut core = Core::new(1200.0, CellSize::SMALL);
                core.merge_layer = layer(modes[mode]);
                for n in &nodes { core.install(n.clone()); }
                // Warm this identical input, allocator and ordering path outside the measured interval.
                let warm = if mode == 0 { core.legacy_build() } else { core.build() };
                assert_eq!(warm.order.photos.len(), 300_000);
                core.order_dirty = true;
                let start = Instant::now();
                let snapshot = if mode == 0 { core.legacy_build() } else { core.build() };
                let ms = start.elapsed().as_secs_f64() * 1000.0;
                assert_eq!(snapshot.order.photos.len(), 300_000);
                println!("ORDER21B sample round={round} mode={mode} ms={ms:.3} runs={} chips={}",
                    snapshot.order.slices.len(), snapshot.order.slices.iter().map(|s| s.parts.len()).sum::<usize>());
                samples[mode].push(ms);
                std::hint::black_box(snapshot);
            }
        }
        for (mode, mut values) in samples.into_iter().enumerate() {
            values.sort_by(f64::total_cmp);
            println!("ORDER21B summary mode={mode} min_ms={:.3} median_ms={:.3} max_ms={:.3}",values[0],values[2],values[4]);
        }
    }).unwrap().join().unwrap();
}

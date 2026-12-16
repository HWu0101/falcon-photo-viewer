use super::*;
use crate::library_record::FileFacts;
use falcon_decode::{dir_class::Platform, walk::RootFacts, FolderScan, Shot, SrcKind, SubDir, WalkListing};
use std::{io, num::NonZeroU8, path::Path, time::{Instant, UNIX_EPOCH}};

fn shot(path: &Path, row: usize) -> Shot {
    Shot { id: row, name: format!("p{row}"), has_raw: true, has_jpg: true,
        raw: Some(path.join(format!("p{row}.cr3"))), jpg: Some(path.join(format!("p{row}.jpg"))),
        kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None }
}
pub(super) fn node(ix: u32, parent: Option<u32>, path: &str, children: usize, tags: Tags, hidden: &[bool]) -> Node {
    let shots: Vec<_> = (0..hidden.len()).map(|r| shot(Path::new(path), r)).collect();
    let mut record = FolderRecord::from_shots(FolderIx::of(path), tags, &shots, |p| {
        let row: usize = p.file_stem().unwrap().to_str().unwrap()[1..].parse().unwrap();
        Some(FileFacts { len: 1, modified: Some(UNIX_EPOCH), cloud: false, hidden_system: hidden[row] })
    });
    for row in 0..hidden.len() { record.set_date(row, DateSlot::Known(row as i64)); }
    Node { ix, parent, path: Arc::new(path.into()), children, record: Arc::new(record), number_plan: Arc::default(),
        fallback: Arc::from([]), month_fallback: Arc::new(HashMap::new()), dates_at_listing: false, placement_ready: true }
}
fn counts(folders: usize, photos: usize) -> HelperExclusions { HelperExclusions { folders, photos } }
fn assert_difference(c: &mut Core) {
    c.apply(Command::Filter(false));
    let off = c.build();
    c.apply(Command::Filter(true));
    let on = c.build();
    assert_eq!(off.helper_exclusions, counts(
        off.included_folders.difference(&on.included_folders).count(),
        off.order.photos.iter().filter(|key| !on.order.ranks.contains_key(key)).count(),
    ), "worker count equals the actual OFF-to-ON difference");
    assert_eq!(on.helper_exclusions, off.helper_exclusions, "independent of current filter");
    assert_eq!(off.order.photos.len() - on.order.photos.len(), off.helper_exclusions.photos);
}

/// Falsifier: initialize Core::helper_exclusions with one folder instead of zero.
#[test]
fn helper_exclusions_ordinary_tree_is_zero() {
    let mut c = Core::new(400.0, CellSize::SMALL);
    c.install(node(0, None, "R", 1, Tags::NONE, &[false]));
    c.install(node(1, Some(0), "R/camera", 0, Tags::NONE, &[false, false]));
    c.apply(Command::Progress(Progress::Finished));
    assert_eq!(c.build().helper_exclusions, counts(0, 0));
    assert_difference(&mut c);
}

/// Falsifier: count zero hidden rows in HelperExclusions::for_record's untagged-folder arm.
#[test]
fn helper_exclusions_grow_with_helper_and_three_hidden_photos() {
    let mut c = Core::new(400.0, CellSize::SMALL);
    c.install(node(0, None, "R", 2, Tags::NONE, &[false]));
    let first = c.build();
    assert_eq!(first.helper_exclusions, counts(0, 0));
    assert_eq!(first.progress, Progress::Walking);
    c.install(node(1, Some(0), "R/CaptureOne", 0, Tags::HELPER, &[false, true]));
    let helper = c.build();
    assert_eq!(helper.helper_exclusions, counts(1, 2), "hidden photo inside helper counted once");
    c.install(node(2, Some(0), "R/camera", 0, Tags::NONE, &[true, true, true, false]));
    let discovered = c.build();
    assert_eq!(discovered.helper_exclusions, counts(1, 5), "three hidden pairs are three photos");
    assert_eq!(discovered.progress, Progress::Walking);
    c.apply(Command::Progress(Progress::Finished));
    let finished = c.build();
    assert_eq!(finished.helper_exclusions, discovered.helper_exclusions);
    assert_eq!(finished.progress, Progress::Finished);
    assert_eq!(first.helper_exclusions, counts(0, 0), "earlier snapshots stay immutable");
    assert_eq!(helper.helper_exclusions, counts(1, 2));
    assert_difference(&mut c);
}

/// Falsifier: omit Tags::SYSTEM from HelperExclusions::for_record's folder predicate.
#[test]
fn helper_exclusions_equal_filter_difference_in_every_cut_and_merge_layer() {
    let mut c = Core::new(400.0, CellSize::SMALL);
    for n in [
        node(0,None,"R",6,Tags::NONE,&[false,true]),
        node(1,Some(0),"R/CaptureOne",1,Tags::HELPER,&[false,true]),
        node(2,Some(1),"R/CaptureOne/cache",0,Tags::HELPER.with(Tags::HIDDEN),&[false,false,true]),
        node(3,Some(0),"R/system",0,Tags::SYSTEM,&[]),
        node(4,Some(0),"R/hidden",0,Tags::HIDDEN,&[false]),
        node(5,Some(0),"R/camera",0,Tags::NONE,&[false]),
        node(6,Some(0),"R/Picks",0,Tags::FALCON_OWN.with(Tags::PICKS).with(Tags::HIDDEN),&[true,false]),
        node(7,Some(0),"R/delivered",0,Tags::FALCON_OWN.with(Tags::EXPORT),&[false,true]),
    ] { c.install(n); }
    c.apply(Command::Progress(Progress::Finished));
    for depth in [Some(1),Some(2),Some(3),None] {
        c.apply(Command::MergeLayer(MergeLayer(depth.map(|d| NonZeroU8::new(d).unwrap()))));
        for cut in [Cut::Folder, Cut::Timeline(TimelineLevel::Days),
            Cut::Timeline(TimelineLevel::Months), Cut::Timeline(TimelineLevel::Years)] {
            c.apply(Command::Cut(cut));
            assert_difference(&mut c);
            let expected = if cut == Cut::Folder { counts(5, 10) } else { counts(4, 8) };
            assert_eq!(c.build().helper_exclusions, expected, "Picks counts only in Folder, and empty tagged folders count");
        }
    }
}

/// A hidden Picks folder counts in Folder. Rejected and visible exports add nothing to the notice.
#[test]
fn helper_exclusions_walk_counts_hidden_picks_and_skips_rejected_and_visible_exports() {
    struct Generated;
    impl Lister for Generated {
        fn root(&self, _: &Path) -> RootFacts { RootFacts::default() }
        fn list(&self, path: &Path, markers: &[&str], _: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
            let root = path == Path::new("R");
            Ok(WalkListing {
                scan: FolderScan { shots: if root { vec![] } else { vec![shot(path, 0), shot(path, 1)] },
                    metadata: BTreeMap::new(), appledouble: 0, enumerate_ms: 0, headers_ms: 0,
                    finish_ms: 0, header_reads: 0, readers: 1, changed_sources: HashSet::new() },
                subdirs: if root { ["Picks", "Rejected", "delivered"].iter().map(|name| SubDir {
                    name: (*name).into(), link: false, attrs: if *name == "delivered" { 0 } else { 6 },
                    st_flags: 0, dev: None,
                }).collect() } else { vec![] },
                markers: markers.iter().map(|_| path.ends_with("delivered")).collect(),
            })
        }
    }
    let mut model = RollModel::start(Arc::new(Generated), "R".into(), WalkConfig {
        limits: walk::WalkLimits::default(), platform: Platform::Windows, home: None,
        own_names: vec!["Picks".into(), "Rejected".into(), "export".into()],
        export_manifest: "falcon_export.json".into(),
    }, 400.0, CellSize::SMALL).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < deadline, "generated walk finishes");
        model.install_ready(1);
        if let Some(s) = model.snapshot() {
            if s.progress == Progress::Finished {
                assert_eq!(s.helper_exclusions, counts(1, 2), "the hidden Picks folder and its two pairs");
                assert_eq!(s.order.photos.len(), 4, "two Picks copies and two exports");
                assert!(s.order.slices.iter().any(|s| s.category != Category::Exports && s.name.as_ref() == "Picks"));
                assert!(s.order.slices.iter().any(|s| s.category == Category::Exports && s.name.as_ref() == "delivered"));
                break;
            }
        }
        thread::yield_now();
    }
}

/// Falsifier: return zero for all EXPORT records in HelperExclusions::for_record.
#[test]
fn helper_exclusions_count_filtered_export_folders_and_photos() {
    let mut c = Core::new(400.0, CellSize::SMALL);
    c.install(node(0,None,"R",4,Tags::NONE,&[false]));
    let export = Tags::FALCON_OWN.with(Tags::EXPORT);
    c.install(node(1,Some(0),"R/hidden-export",0,export.with(Tags::HIDDEN),&[false,true]));
    c.install(node(2,Some(0),"R/system-export",0,export.with(Tags::SYSTEM),&[false]));
    c.install(node(3,Some(0),"R/helper-export",0,export.with(Tags::HELPER),&[false]));
    c.install(node(4,Some(0),"R/visible-export",0,export,&[false,true]));
    assert_eq!(c.build().helper_exclusions, counts(3, 5));
    assert_difference(&mut c);
    c.apply(Command::Cut(Cut::Timeline(TimelineLevel::Days)));
    assert_difference(&mut c);
}

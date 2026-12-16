use super::*;
use crate::{library_record::{FileFacts, FolderRecord}, roll_layout::CellSize,
    roll_model::{Progress, RollModel, TimelineLevel}, review_peek::ReviewSnapshot};
use falcon_decode::{dir_class::{Platform, Tags}, walk::{Lister, RootFacts, WalkConfig, WalkLimits},
    FolderScan, SrcKind, SubDir, WalkListing};
use std::{io, path::Path, sync::atomic::{AtomicUsize, Ordering}, time::{Duration, Instant, UNIX_EPOCH}};

pub(crate) fn rebuild_folder_photos(snapshot: Arc<RollSnapshot>) -> Vec<PhotoKey> {
    let source = source::Source::new(snapshot);
    source.reordered(source.layer, None, source.folder_order, None).photos().to_vec()
}

pub(crate) fn follow_folder_photos_after_member_scan(
    before: Arc<RollSnapshot>, after: Arc<RollSnapshot>, dir: &Path,
) -> Vec<PhotoKey> {
    let source = source::Source::new(before);
    let node = source.node(dir).unwrap();
    let scan = read_member_scan(node, None, &[], 0, false, falcon_decode::scan_folder_with_metadata).unwrap();
    let revised = source.revised(&source::Update {
        dir: scan.dir,
        shots: Arc::new(scan.shots),
        stamps: scan.stamps.unwrap(),
        member_listing: scan.member_listing,
        installed: None,
        current: None,
        anchor: None,
        departed: Vec::new(),
        reread: false,
        compared_other: None,
    });
    revised.followed(after, false).photos().to_vec()
}

struct Tree(Vec<usize>);
impl Lister for Tree {
    fn root(&self, _: &Path) -> RootFacts { RootFacts::default() }
    fn list(&self, path: &Path, _: &[&str], _: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        let name = path.file_name().unwrap().to_string_lossy();
        let top = name == "R";
        let n = if top { 0 } else { self.0[name[1..].parse::<usize>().unwrap()] };
        Ok(WalkListing {
            scan: FolderScan { shots: (0..n).map(|row| Shot {
                id: row, name: format!("p{row:06}"), has_raw: false, has_jpg: true, raw: None,
                jpg: Some(path.join(format!("p{row:06}.jpg"))), kind: SrcKind::Jpeg,
                cloud_placeholder: false, sniffed: None,
            }).collect(), metadata: BTreeMap::new(), appledouble: 0, enumerate_ms: 0, headers_ms: 0,
                finish_ms: 0, header_reads: 0, readers: 1, changed_sources: HashSet::new() },
            subdirs: if top { (0..self.0.len()).map(|i| SubDir { name: format!("s{i:04}").into(),
                link: false, attrs: 0, st_flags: 0, dev: None }).collect() } else { Vec::new() },
            markers: vec![false],
        })
    }
}
pub(crate) fn snapshot(counts: Vec<usize>) -> Arc<RollSnapshot> {
    snapshot_in("R".into(), counts)
}

pub(crate) fn snapshot_in(root: PathBuf, counts: Vec<usize>) -> Arc<RollSnapshot> {
    let total: usize = counts.iter().sum();
    let mut model = RollModel::start(Arc::new(Tree(counts)), root, WalkConfig {
        limits: WalkLimits::default(), platform: Platform::Windows, home: None, own_names: Vec::new(),
        export_manifest: "falcon_export.json".into(),
    }, 960.0, CellSize::MEDIUM).unwrap();
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        model.install_ready(16);
        if let Some(s) = model.snapshot().filter(|s| s.progress == Progress::Finished && s.order.photos.len() == total) {
            return s.clone();
        }
        assert!(Instant::now() < end, "generated roll did not finish");
        std::thread::yield_now();
    }
}
pub(super) fn reordered(s: &RollSnapshot, photos: Vec<PhotoKey>, cut: Cut) -> Arc<RollSnapshot> {
    let mut order = s.order.clone();
    order.owners = Arc::new(photos.iter().map(|k| s.folders[&k.folder].record.folder).collect());
    order.ranks = Arc::new(photos.iter().enumerate().map(|(i,k)| (*k,i)).collect());
    order.photos = Arc::new(photos);
    Arc::new(RollSnapshot {
        revision: s.revision, layout: s.layout.clone(),
        review_counts: Default::default(), review_list: Default::default(),
            content: Arc::new(crate::roll_model::SnapshotContent {
                folder_sort: (crate::support::SortMethod::Name, false), folder_order: s.folder_order,
            merge_layer: s.merge_layer, order, cut,
            helper_exclusions: s.helper_exclusions, date_progress: s.date_progress, folders: s.folders.clone(),
            owner_folders: s.owner_folders.clone(),
            progress: s.progress, failed_folders: s.failed_folders, date_reorders: s.date_reorders,
            included_folders: s.included_folders.clone(), order_builds: s.order_builds, expanded: Default::default(),
            retained_adoptions: s.retained_adoptions.clone(),
        }),
    })
}

/// Falsifier: return a centred target-sized range before Folder closure. Oversized/interleaved
/// owners are then cut in half. Filtered-out record keys must never return through the closure.
#[test]
fn whole_folders_override_the_soft_target_and_close_interleaved_owners() {
    let s = snapshot(vec![5_000, 1]);
    assert_eq!(rank_window(&s, 100, WINDOW_TARGET), Some(0..5_000));
    assert_eq!(rank_window(&s, 4_999, WINDOW_TARGET), Some(0..5_001), "near the oversized folder edge, include the next folder");
    let small = snapshot(vec![2, 2, 2]);
    let folders: Vec<_> = small.order.photos.iter().map(|k|k.folder).collect::<HashSet<_>>().into_iter().collect();
    let photos: Vec<_> = (0..2).flat_map(|row| folders.iter().map(move |&folder|PhotoKey {folder,row})).collect();
    let mixed = reordered(&small, photos.clone(), Cut::Folder);
    assert_eq!(rank_window(&mixed, 0, 1), Some(0..6), "contiguous whole-folder closure includes all interleaved owners");
    let filtered = reordered(&small, vec![photos[0], photos[1], photos[4]], Cut::Folder);
    assert_eq!(rank_window(&filtered, 0, 1), Some(0..1), "excluded row of the clicked folder stays excluded");
    let timeline = reordered(&small, photos, Cut::Timeline(TimelineLevel::AllPhotos));
    assert_eq!(rank_window(&timeline, 2, 2), Some(1..3), "Timeline uses the same rule without folder widening");
}

/// Falsifier: prepare every rank instead of the returned range. The real record reconstruction
/// counter then reaches 300,000 instead of the actual window; owner reads must be bounded too.
#[test]
fn a_300000_photo_source_prepares_only_its_actual_window() {
    let s = snapshot(vec![500; 600]);
    let (built, worked, read, window) = std::thread::spawn(move || {
        crate::library_record::SHOT_BUILDS.with(|n| n.set(0));
        RANGE_WORK.with(|n| n.set(0));
        let calls = AtomicUsize::new(0);
        let p = prepare_with(s, 150_250, &||false, |node| {
            calls.fetch_add(1, Ordering::Relaxed);
            PreparedFolder::from_peek(node, ReviewPeek::Absent)
        }).unwrap();
        (crate::library_record::SHOT_BUILDS.with(|n|n.get()), RANGE_WORK.with(|n|n.get()), calls.load(Ordering::Relaxed), p)
    }).join().unwrap();
    assert_eq!(window.range.len(), 4_500, "whole 500-photo folders round the centred soft target upward");
    assert_eq!(window.shots.len(), window.range.len());
    assert_eq!(built, window.shots.len(), "reconstruct exactly the window's rows, once each");
    assert_eq!(worked, window.range.len(), "range closure visits selected folders, not the tree");
    assert_eq!(read, 9, "read state only for the nine included folders");
    for (i, key) in window.keys.iter().enumerate() {
        assert_eq!(window.owners[i], window.snapshot.folders[&key.folder].record.folder);
        assert_eq!(window.shots[i].id, i);
        assert_eq!(*key, window.snapshot.order.photos[window.range.start + i]);
    }
}

/// Falsifier: discard rotations from a known review peek. Prepared data must retain full review
/// state (including ledger origin and attrs), actual owners with equal names, and exact file stamps.
#[test]
fn prepared_review_state_and_stamps_follow_each_photos_true_owner() {
    let original = snapshot(vec![2, 2]);
    let mut s = reordered(&original, original.order.photos.iter().rev().copied().collect(), Cut::Folder);
    let mutable = Arc::get_mut(&mut s).unwrap();
    for node in mutable.folders.values_mut() {
        let shots = node.record.shots(&node.path);
        node.record = Arc::new(FolderRecord::from_shots(node.record.folder, Tags::NONE, &shots, |_|Some(FileFacts {
            len: 73, modified: Some(UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789)), cloud: false, hidden_system: false,
        })));
    }
    let prepared = prepare_with(s.clone(), 0, &||false, |node| PreparedFolder::from_peek(node, ReviewPeek::Known {
        snapshot: ReviewSnapshot { photos: BTreeMap::from([("p000000".into(), Sel {rating:node.ix as u8, flag:true, reject:false})]),
            rotations: BTreeMap::from([("p000000".into(), 2)]),
            attrs: FolderAttrs { sort:Some("name.desc".into()), resume_shot:Some("p000001".into()), panel_min:None } },
        source: ReviewSource::Ledger, stamp:None,
    })).unwrap();
    assert_eq!(prepared.shots.len(), 4);
    for folder in prepared.folders.values() {
        assert!(folder.from_ledger);
        assert_eq!(folder.review_load, ReviewLoad::Loaded);
        assert_eq!(folder.rotations.get("p000000"), Some(&2), "saved turns survive preparation");
        assert_eq!(folder.attrs.sort.as_deref(), Some("name.desc"));
        assert_eq!(folder.attrs.resume_shot.as_deref(), Some("p000001"));
    }
    for (i, shot) in prepared.shots.iter().enumerate() {
        let key = prepared.keys[i];
        assert_eq!(prepared.owners[i], s.folders[&key.folder].record.folder);
        assert_eq!(prepared.ratings[i], if key.row == 0 {key.folder as i32} else {0});
        assert_eq!(prepared.marks[i], if key.row == 0 {support::MARK_FLAG} else {0});
        assert_eq!(prepared.stamps[shot.jpg.as_ref().unwrap()], (73, UNIX_EPOCH + Duration::new(1_700_000_000,123_456_789)));
    }
    assert!(prepare_with(s, 0, &||true, |_|panic!("cancelled preparation must not read")).is_none());
}

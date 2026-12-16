use super::*;
use crate::library_record::FileFacts;
use falcon_decode::{Shot, SrcKind};
use std::time::UNIX_EPOCH;

fn key(folder: u32, row: u32) -> PhotoKey { PhotoKey { folder, row } }
fn node(ix: u32, rows: &[(i64, u8, bool)]) -> Node {
    let path = PathBuf::from(format!("R/{ix}"));
    let shots: Vec<_> = rows.iter().enumerate().map(|(row, _)| Shot {
        id: row, name: format!("p{row:06}"), has_raw: false, has_jpg: true, raw: None,
        jpg: Some(path.join(format!("p{row:06}.jpg"))), kind: SrcKind::Jpeg,
        cloud_placeholder: false, sniffed: None,
    }).collect();
    let mut record = FolderRecord::from_shots(FolderIx::of(path.to_str().unwrap()), Tags::NONE, &shots, |p| {
        let row: usize = p.file_stem().unwrap().to_str().unwrap()[1..].parse().unwrap();
        Some(FileFacts { len: 1, modified: Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
            cloud: rows[row].2, hidden_system: false })
    });
    for (row, &(time, marks, _)) in rows.iter().enumerate() {
        record.set_date(row, DateSlot::Known(time));
        record.set_marks(row, marks);
    }
    Node { ix, parent: None, path: Arc::new(path), children: 0, record: Arc::new(record),
        number_plan: Arc::default(), fallback: Arc::from([]), month_fallback: Arc::new(HashMap::new()), dates_at_listing: false, placement_ready: true }
}
fn timeline(c: &mut Core, level: TimelineLevel) -> RollSnapshot {
    c.apply(Command::Cut(Cut::Timeline(level)));
    c.build()
}
fn covers(c: &Core, count: usize) -> Vec<PhotoKey> {
    let n = &c.nodes[&0];
    let photos: Vec<_> = (0..n.record.len()).map(|row| key(0, row as u32)).collect();
    super::covers::select(&c.nodes, &photos, count).0
}

/// Falsifiers: put stars before flags, use earliest before rating, reverse date ties, or choose
/// just the first photo in timeline order. All four classes must share the same one selector.
#[test]
fn b43_covers_classes_ratings_dates_and_stable_ties() {
    let mut c = Core::new(1600.0, CellSize::MEDIUM);
    c.install(node(0, &[
        (0, 0, false), (1, 5, false), (2, 8, false), (3, 8 | 1, false),
        (8, 8 | 5, false), (7, 8 | 5, false), (7, 8 | 5, false),
    ]));
    assert_eq!(covers(&c, 7), [5, 6, 4, 3, 2, 1, 0].map(|row| key(0, row)));
    let s = timeline(&mut c, TimelineLevel::Months);
    let index = s.order.timeline.as_ref().unwrap();
    assert_eq!(index.months.groups[0].covers, [key(0, 5)]);
    assert_eq!(index.years.groups[0].covers, [key(0, 5), key(0, 6), key(0, 4)]);
}

/// Falsifiers: compare row rather than time inside a class, or ignore rating in either starred
/// class. Feed later photos first so the selector itself must establish the complete ordering.
#[test]
fn b43_covers_ties_within_every_class() {
    for flag in [0, 8] {
        for rating in [0, 3] {
            let mut c = Core::new(1600.0, CellSize::MEDIUM);
            c.install(node(0, &[(9, flag | rating, false), (4, flag | rating, false),
                (4, flag | rating, false)]));
            assert_eq!(covers(&c, 3), [key(0, 1), key(0, 2), key(0, 0)]);
        }
        let mut c = Core::new(1600.0, CellSize::MEDIUM);
        c.install(node(0, &[(0, flag | 1, false), (9, flag | 5, false), (4, flag | 3, false)]));
        assert_eq!(covers(&c, 3), [key(0, 1), key(0, 2), key(0, 0)]);
    }
}

/// Falsifiers: let a rejected high rating outrank a local unmarked photo; read a cloud source;
/// require three covers; or remove the explicit all-rejected fallback.
#[test]
fn b43_covers_reject_cloud_and_fewer_than_three() {
    let mut c = Core::new(1600.0, CellSize::MEDIUM);
    c.install(node(0, &[(0, 16 | 8 | 5, false), (1, 0, false), (2, 8 | 5, true)]));
    assert_eq!(covers(&c, 3), [key(0, 1)]);
    c.install(node(0, &[(0, 16, false), (1, 16, false), (2, 16, true)]));
    assert_eq!(covers(&c, 3), [key(0, 0), key(0, 1)]);
    c.install(node(0, &[(0, 8 | 5, true), (1, 0, true)]));
    let s = timeline(&mut c, TimelineLevel::Years);
    let g = &s.order.timeline.as_ref().unwrap().years.groups[0];
    assert!(g.covers.is_empty());
    assert!(g.only_cloud);
}

/// Falsifiers: only peek the initial cover's folder, repeat folders for every photo, or use
/// a group's first local photo to decide whether the entire card is cloud-only.
#[test]
fn b43_covers_group_folder_demand_is_distinct_and_includes_noncover_folders() {
    let mut c = Core::new(1600.0, CellSize::MEDIUM);
    // Both folders contribute to the same actual month, including by the cloud photos' file dates.
    c.install(node(0, &[(1_700_000_000, 8 | 5, false), (1_700_000_002, 0, false)]));
    c.install(node(1, &[(1, 0, true), (3, 0, true)]));
    let s = timeline(&mut c, TimelineLevel::Months);
    let index = s.order.timeline.as_ref().unwrap();
    for g in [&index.months.groups[0], &index.years.groups[0]] {
        assert_eq!(g.folders, [0, 1]);
        assert!(!g.only_cloud);
        assert!(!g.covers.is_empty());
    }
}

/// Falsifiers: fail to invalidate on a mark command because the shared byte was already edited;
/// sort dates again on a mark; replace the original snapshot's cover; or refresh every frame.
#[test]
fn b43_covers_marks_refresh_while_shown_without_reordering_or_mutating_old_covers() {
    let mut c = Core::new(1600.0, CellSize::MEDIUM);
    c.install(node(0, &[(0, 0, false), (1, 0, false), (2, 0, false)]));
    let first = timeline(&mut c, TimelineLevel::Months);
    let old = first.order.timeline.as_ref().unwrap();
    assert_eq!(old.months.groups[0].covers, [key(0, 0)]);
    let row = c.nodes[&0].record.edit_marks("p000002", 8 | 5).unwrap();
    c.apply(Command::Marks(0, vec![(row, 8 | 5)]));
    let edited = c.build();
    assert_eq!(edited.order_builds, first.order_builds);
    assert!(Arc::ptr_eq(&first.order.photos, &edited.order.photos));
    assert!(Arc::ptr_eq(&first.order.ranks, &edited.order.ranks));
    let fresh = edited.order.timeline.as_ref().unwrap();
    assert!(!Arc::ptr_eq(old, fresh));
    assert_eq!(fresh.months.groups[0].covers, [key(0, 2)]);
    assert_eq!(fresh.years.groups[0].covers, [key(0, 2), key(0, 0), key(0, 1)]);
    assert_eq!(old.months.groups[0].covers, [key(0, 0)]);
    let unchanged = c.build();
    assert!(Arc::ptr_eq(fresh, unchanged.order.timeline.as_ref().unwrap()));
}

/// Falsifier: update covers from every quiet date result instead of rebuilding with date order.
#[test]
fn b43_covers_follow_date_rebuilds_and_group_boundaries() {
    let mut c = Core::new(1600.0, CellSize::MEDIUM);
    c.install(node(0, &[(0, 0, false), (1, 0, false)]));
    let first = timeline(&mut c, TimelineLevel::Months);
    c.apply(Command::Dates(vec![(key(0, 1), DateSlot::Known(-1), 0)]));
    let quiet = c.build();
    assert!(Arc::ptr_eq(first.order.timeline.as_ref().unwrap(), quiet.order.timeline.as_ref().unwrap()));
    c.apply(Command::Cut(Cut::Timeline(TimelineLevel::Years)));
    let next = c.build();
    let index = next.order.timeline.as_ref().unwrap();
    assert_eq!(index.years.groups.len(), 2);
    assert_eq!(index.years.groups[0].covers, [key(0, 1)]);
    assert_eq!(index.years.groups[1].covers, [key(0, 0)]);
}

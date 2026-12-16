use super::tests_helper_exclusions::node;
use super::*;
use std::{hint::black_box, time::Instant};

fn page(core: &mut Core, ix: u32, rows: Option<Vec<(u32, u8)>>) {
    core.apply(Command::ReviewPage(ReviewPage {
        folder: ix,
        listing: core.nodes[&ix].record.listing_read,
        revision: core.revision,
        rows,
    }));
}

// The reference tab classifier is independent of the counted rank tree. Compare every clipped
// window, including its tail, against a plain sweep in the current roll order.
fn verify(shown: &Arc<RollSnapshot>, expected: &HashMap<PhotoKey, u8>) {
    use ReviewFilter::*;
    for (filter, mode) in [
        (All, -1),
        (Reviewed, 0),
        (Picks, 1),
        (Rejects, 2),
        (Rated, 3),
        (Rotated, 4),
    ] {
        for digit in [None, Some(0), Some(1), Some(2), Some(3), Some(4), Some(5)] {
            let mut wanted = Vec::new();
            for (rank, key) in shown.order.photos.iter().enumerate() {
                let bits = expected.get(key).copied().unwrap_or(0);
                let flags = (u8::from(bits & 8 != 0) * crate::MARK_FLAG)
                    | (u8::from(bits & 16 != 0) * crate::MARK_REJECT);
                let passes = if filter == All {
                    bits != 0
                } else {
                    crate::support::sel_mode_ok(
                        mode,
                        (bits & 7) as i32,
                        flags,
                        bits >> 5 != 0,
                        false,
                    )
                };
                if passes && digit.is_none_or(|d| d == bits & 7) {
                    wanted.push((rank, *key, bits & 31, bits >> 5));
                }
            }
            assert_eq!(shown.review_list.len(filter, digit), wanted.len());
            for start in 0..wanted.len() + 2 {
                let rows = shown.review_window(filter, digit, start..start + 2);
                let got: Vec<_> = rows
                    .iter()
                    .map(|r| (r.rank, r.photo().key(), r.marks, r.turns))
                    .collect();
                assert_eq!(
                    got,
                    wanted
                        .iter()
                        .skip(start)
                        .take(2)
                        .copied()
                        .collect::<Vec<_>>()
                );
                for row in rows {
                    let photo = row.photo();
                    assert!(
                        row.folder_name()
                            == photo.node().path.file_name().unwrap().to_string_lossy()
                    );
                    assert_eq!(
                        row.slice(),
                        (shown.cut == Cut::Folder)
                            .then(|| shown.order.folder_slices[&photo.key().folder])
                    );
                }
            }
        }
    }
    assert_eq!(
        shown.review_counts.picks,
        shown.review_list.len(Picks, None)
    );
    assert_eq!(
        shown.review_counts.rejects,
        shown.review_list.len(Rejects, None)
    );
}

#[test]
fn review_list62_all_tabs_follow_roll_order_and_scope() {
    // Removing order invalidation, the helper filter or the per-folder page replacement breaks a sweep.
    let mut c = Core::new(500., CellSize::SMALL);
    let mut expected = HashMap::new();
    let key = |folder, row| PhotoKey { folder, row };
    for (ix, parent, tags) in [
        (0, None, Tags::NONE),
        (1, Some(0), Tags::HELPER),
        (2, Some(0), Tags::NONE),
    ] {
        c.install(node(
            ix,
            parent,
            &ix.to_string(),
            usize::from(ix == 0) * 2,
            tags,
            &[false, false, true],
        ));
    }
    verify(&Arc::new(c.build()), &expected);
    c.apply(Command::Progress(Progress::Finished));
    for (ix, data) in [
        (0, [4 | 8 | 32, 16, 32]),
        (1, [64, 8, 5]),
        (2, [2, 0, 3 | 96]),
    ] {
        let rows: Vec<_> = data
            .into_iter()
            .enumerate()
            .map(|(i, v)| (i as u32, v))
            .collect();
        expected.extend(rows.iter().map(|&(r, b)| (key(ix, r), b)));
        page(&mut c, ix, Some(rows));
        verify(&Arc::new(c.build()), &expected);
    }
    let original = Arc::new(c.build());
    let tile = original
        .review_row(original.order.ranks[&key(0, 0)])
        .unwrap();
    let other = original
        .review_row(original.order.ranks[&key(1, 0)])
        .unwrap();
    assert!(tile.photo().node().record.name(0) == other.photo().node().record.name(0));
    assert_ne!(
        tile.photo().node().record.folder,
        other.photo().node().record.folder
    );
    for cmd in [
        Command::FolderSort((crate::support::SortMethod::Name, true)),
        Command::Filter(true),
        Command::Cut(Cut::Timeline(TimelineLevel::AllPhotos)),
        Command::Filter(false),
    ] {
        c.apply(cmd);
        verify(&Arc::new(c.build()), &expected);
    }
    page(&mut c, 1, None);
    expected.retain(|k, _| k.folder != 1);
    let partial = Arc::new(c.build());
    verify(&partial, &expected);
    assert!(partial.review_counts.not_counted.contains(&1));
    page(&mut c, 0, Some(vec![(1, 1 | 8)]));
    expected.retain(|k, _| k.folder != 0);
    expected.insert(key(0, 1), 1 | 8);
    verify(&Arc::new(c.build()), &expected);

    let old = c.nodes[&0].clone();
    let shots = old.record.shots(&old.path);
    c.install(Node::saving_fixture(
        0,
        old.path.as_ref().clone(),
        &shots[1..],
    ));
    expected.retain(|k, _| k.folder != 0);
    let replaced = Arc::new(c.build());
    verify(&replaced, &expected);
    assert!(tile.rebind(&replaced).is_none());
    assert!(other.rebind(&replaced).is_some());
    assert_eq!(tile.photo().for_mark().keys(), [key(0, 0)]);
    assert_eq!((tile.marks, tile.turns), (12, 1));
    // The remaining same-named photo in the other folder never receives the stale mark.
    assert_ne!(
        other.photo().for_mark().source().folders()[&1].record.folder,
        tile.photo().node().record.folder
    );
    c.install(Node::saving_fixture(
        2,
        c.nodes[&2].path.as_ref().clone(),
        &[],
    ));
    expected.retain(|k, _| k.folder != 2);
    verify(&Arc::new(c.build()), &expected);
}

#[test]
fn review_list62_patches_both_local_edit_routes_before_worker_publication() {
    // Omitting the synchronous point patch leaves the shown page unchanged until the worker answers.
    let mut c = Core::new(500., CellSize::SMALL);
    c.install(node(0, None, &0.to_string(), 0, Tags::NONE, &[false; 3]));
    let record = c.nodes[&0].record.clone();
    let key = PhotoKey { folder: 0, row: 1 };
    page(&mut c, 0, Some(vec![(1, 96)]));
    let mut shown = Arc::new(c.build());
    let before = shown.clone();
    let mut expected = HashMap::from([(key, 96)]);
    for (mask, value) in [(31, 2 | 8), (96, 0), (31, 16), (31, 0)] {
        let local = LocalReview {
            ix: 0,
            record: record.clone(),
            mask,
            rows: vec![(1, value)],
            sequence: 1,
        };
        local.patch(&mut shown);
        let bits = expected[&key] & !mask | value;
        expected.insert(key, bits);
        verify(&shown, &expected);
        c.apply(Command::LocalReview(local));
        verify(&Arc::new(c.build()), &expected);
    }
    assert_eq!(before.review_list.len(ReviewFilter::Rotated, None), 1);
    assert_eq!(shown.review_list.len(ReviewFilter::All, None), 0);
}

#[test]
#[ignore = "generated 45,000 and 200,000 photo review-list comparisons"]
fn review_list62_measure() {
    for (photos, folders) in [(45_000, 82), (200_000, 400)] {
        let mut core = Core::new(960., CellSize::SMALL);
        let mut pages = Vec::new();
        let mut offset = 0;
        for ix in 0..folders {
            let n = (photos - offset) / (folders - ix);
            core.install(node(
                ix as u32,
                None,
                &ix.to_string(),
                0,
                Tags::NONE,
                &vec![false; n],
            ));
            let rows: Vec<_> = (0..n)
                .filter_map(|r| {
                    let j = r + offset;
                    let bits = match j % 10 {
                        0 => 8 | (j % 6) as u8,
                        1 => 16,
                        2 => 32,
                        _ => return None,
                    };
                    Some((r as u32, bits))
                })
                .collect();
            pages.push(rows);
            offset += n;
        }
        core.apply(Command::Progress(Progress::Finished));
        let initial = Arc::new(core.build());
        let start = Instant::now();
        for (ix, rows) in pages.into_iter().enumerate() {
            page(&mut core, ix as u32, Some(rows));
        }
        let page_fold_us = start.elapsed().as_micros();
        let start = Instant::now();
        let indexed = core.index_for(&initial.order);
        let index_us = start.elapsed().as_micros();
        let shown = Arc::new(RollSnapshot {
            review_list: indexed,
            ..(*initial).clone()
        });
        let expected = shown.review_list.len(ReviewFilter::All, None);
        let start = Instant::now();
        let demand: Vec<_> = shown
            .order
            .photos
            .iter()
            .enumerate()
            .filter_map(|(rank, key)| {
                let bits = core.counts.get(&key.folder)?.bits(key.row);
                (bits != 0).then_some((rank, bits))
            })
            .collect();
        let demand_us = start.elapsed().as_micros();
        assert_eq!(demand.len(), expected);
        let start = Instant::now();
        let whole = shown.review_window(ReviewFilter::All, None, 0..expected);
        let whole_us = start.elapsed().as_micros();
        assert_eq!(whole.len(), expected);
        let start = Instant::now();
        let mut window_bytes = 0;
        for n in 0..1000 {
            let start = (n * 7919) % (expected - 24);
            let rows = shown.review_window(ReviewFilter::All, None, start..start + 24);
            window_bytes = rows.capacity() * size_of::<ReviewRow>();
            black_box(rows);
        }
        let window_ns = start.elapsed().as_nanos() / 1000;
        let start = Instant::now();
        let mut list = shown.review_list.clone();
        for n in 0..1000 {
            let retained = list.clone();
            list.edit(n * 7919 % photos, 31, (n % 6) as u8 | 8);
            black_box(retained);
        }
        let edit_ns = start.elapsed().as_nanos() / 1000;
        let mut displayed = shown.clone();
        let origin = shown.folders[&0].record.clone();
        let start = Instant::now();
        for n in 0..1000 {
            let retained = displayed.clone();
            LocalReview {
                ix: 0,
                record: origin.clone(),
                sequence: n as u64,
                mask: 31,
                rows: vec![((n % origin.len()) as u32, (n % 6) as u8 | 8)],
            }
            .patch(&mut displayed);
            black_box(retained);
        }
        let shown_edit_ns = start.elapsed().as_nanos() / 1000;
        let index_bytes = shown.review_list.allocated_bytes();
        let whole_bytes = whole.capacity() * size_of::<ReviewRow>();
        let worker_rows_bytes: usize = core.counts.values().map(|f| f.allocated_row_bytes()).sum();
        println!("BENCH62R1 photos={photos} folders={folders} listed={expected} page_fold_us={page_fold_us} index_us={index_us} demand_us={demand_us} whole_us={whole_us} window_ns={window_ns} edit_ns={edit_ns} shown_edit_ns={shown_edit_ns} index_bytes={index_bytes} worker_rows_bytes={worker_rows_bytes} whole_bytes={whole_bytes} window_bytes={window_bytes}");
    }
}

#[test]
fn review_list62_photo_turn_before_first_walk_survives_older_page() {
    // Losing the photo-view change before its owner has a model record reintroduces the
    // already-cleared disk turn and omits the fresh turn on the neighbouring photo.
    let mut core = Core::new(500., CellSize::SMALL);
    let node = node(0, None, &0.to_string(), 0, Tags::NONE, &[false; 2]);
    let owner = node.record.folder;
    let changes = [(node.record.name(0).to_owned(), 0), (node.record.name(1).to_owned(), 2)].into();
    core.apply(Command::BeforeWalk([(owner, changes)].into()));
    core.install(node);
    page(&mut core, 0, Some(vec![(0, 32)]));
    let shown = Arc::new(core.build());
    let rows = shown.review_window(ReviewFilter::Rotated, None, 0..2);
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].photo().key().row, rows[0].turns), (1, 2));
    for (row, expected) in [(0, 0), (1, 2)] {
        let key = PhotoKey { folder: 0, row };
        let request = crate::roll_thumbs::kept::Key::new(&shown, key, falcon_gpu::roll::Tier::Medium,
            [64, 64], falcon_color::Gamut::Srgb, 0, &Default::default());
        assert_eq!(request.change.turns, expected);
    }
}

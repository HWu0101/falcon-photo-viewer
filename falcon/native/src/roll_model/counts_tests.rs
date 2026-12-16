//! Generated review data only. The drive test uses a reader that panics on any photo open.
use super::*;
use crate::review_peek::{self, ReviewPeek};
use crate::roll_thumbs::ThumbService;
use crate::support::Sel;
use falcon_decode::{Shot, SrcKind};
use std::path::Path;
use std::time::{Duration, Instant};

fn page(core: &Core, ix: u32, rows: Option<Vec<(u32, u8)>>) -> Command {
    Command::ReviewPage(ReviewPage {
        folder: ix,
        listing: core.nodes[&ix].record.listing_read,
        revision: core.revision,
        rows,
    })
}

#[test]
fn review_counts58_scope_edits_and_external_folder_replacement() {
    use super::tests_helper_exclusions::node;
    let mut core = Core::new(500., CellSize::SMALL);
    core.install(node(0, None, &0.to_string(), 1, Tags::NONE, &[false, true]));
    core.install(node(1, Some(0), &1.to_string(), 0, Tags::HELPER, &[false]));
    assert_eq!(core.build().review_counts.state, CountState::Counting);
    core.apply(Command::Progress(Progress::Finished));
    let listing = core.nodes[&0].record.listing_read;
    core.apply(Command::CountEdits(0, listing, vec![(0, 16)]));
    core.apply(page(&core, 0, Some(vec![(0, 8), (1, 8)])));
    core.apply(page(&core, 1, Some(vec![(0, 8)])));
    let initial = core.build();
    assert_eq!(
        (
            initial.review_counts.picks,
            initial.review_counts.rejects,
            initial.review_counts.state
        ),
        (2, 1, CountState::Exact)
    );
    core.apply(Command::Filter(true));
    core.apply(Command::Cut(Cut::Timeline(TimelineLevel::Months)));
    let filtered = core.build();
    assert_eq!(
        (filtered.review_counts.picks, filtered.review_counts.rejects),
        (0, 1)
    );
    let stale = page(&core, 0, Some(vec![(0, 16)]));
    core.apply(Command::CountEdits(0, listing, vec![(0, 8)]));
    core.apply(stale);
    assert_eq!(core.build().review_counts.picks, 1);
    core.apply(page(&core, 0, Some(vec![(0, 8)])));
    core.apply(page(&core, 0, Some(Vec::new())));
    let clear = core.build().review_counts.clone();
    assert_eq!(
        (clear.picks, clear.rejects, clear.state),
        (0, 0, CountState::Exact)
    );
    core.apply(page(&core, 1, None));
    assert_eq!(core.build().review_counts.state, CountState::Exact);
    core.apply(Command::Filter(false));
    let partial = core.build().review_counts.clone();
    assert_eq!(
        (partial.state, partial.not_counted.as_ref()),
        (CountState::Partial, &[1][..])
    );
    assert_eq!(initial.review_counts.picks, 2);
}

#[test]
fn addendum58_o4_unconfirmed_count_survives_refresh_and_row_replacement() {
    use super::tests_helper_exclusions::node;
    let mut core = Core::new(500., CellSize::SMALL);
    let mut folder = node(0, None, &0.to_string(), 0, Tags::NONE, &[false, false]);
    let shots = folder.record.shots(&folder.path);
    let listing = folder.record.listing_read;
    core.install(folder.clone());
    core.apply(Command::Progress(Progress::Finished));
    core.apply(page(&core, 0, Some(vec![])));
    core.apply(Command::CountEdits(0, listing, vec![(1, 8)]));
    core.build();
    core.apply(page(&core, 0, Some(vec![])));
    assert_eq!(core.build().review_counts.picks, 1);

    // The preceding row disappears. The unsaved pick belongs to the surviving name.
    folder.record = Arc::new(FolderRecord::from_shots(
        folder.record.folder, Tags::NONE, &shots[1..], |_| None,
    ));
    core.install(folder);
    let pending = core.build().review_counts;
    assert_eq!((pending.picks, pending.state), (1, CountState::Counting));
    core.apply(page(&core, 0, Some(vec![(0, 16)])));
    let refreshed = core.build().review_counts;
    assert_eq!((refreshed.picks, refreshed.rejects), (1, 0));
    core.apply(page(&core, 0, Some(vec![(0, 8)])));
    core.apply(page(&core, 0, Some(vec![(0, 16)])));
    let external = core.build().review_counts;
    assert_eq!((external.picks, external.rejects), (0, 1));
}

#[test]
fn review_counts58_unreadable_walk_members_are_named_without_io() {
    use super::tests_helper_exclusions::node;
    let mut core = Core::new(500., CellSize::SMALL);
    for (ix, state) in [
        FolderState::InTheCloud,
        FolderState::NotAnswering,
        FolderState::Failed(std::io::ErrorKind::PermissionDenied),
        FolderState::NotLookedInto,
    ]
    .into_iter()
    .enumerate()
    {
        let mut member = node(ix as u32, None, &ix.to_string(), 0, Tags::NONE, &[]);
        Arc::make_mut(&mut member.record).state = state;
        core.install(member);
    }
    core.apply(Command::Progress(Progress::StoppedNotAnswering));
    let snapshot = core.build();
    assert_eq!(snapshot.review_counts.state, CountState::Partial);
    assert_eq!(snapshot.review_counts.not_counted.as_ref(), [0, 1, 2, 3]);
    let mut service = reader(
        Arc::new(|_| panic!("unlisted folder opened")),
        Arc::new(|_| false),
    );
    service.count_scope(&snapshot);
    assert!(service.drain_reviews().is_empty());
}

struct Temp(std::path::PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "falcon-counts-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn generated(core: &mut Core, parent: &Path, ix: u32, size: usize, start: usize) -> (usize, usize) {
    generated_reviews(core, parent, ix, size, start, false)
}

fn generated_reviews(
    core: &mut Core,
    parent: &Path,
    ix: u32,
    size: usize,
    start: usize,
    with_turns: bool,
) -> (usize, usize) {
    let dir = parent.join(ix.to_string());
    std::fs::create_dir(&dir).unwrap();
    let mut saved = BTreeMap::new();
    let mut rotations = BTreeMap::new();
    let (mut picks, mut rejects) = (0, 0);
    let shots: Vec<_> = (0..size)
        .map(|row| {
            let name = format!("{row:05}");
            let number = start + row;
            let (flag, reject) = (number.is_multiple_of(10), number % 10 == 1);
            if flag || reject {
                saved.insert(
                    name.clone(),
                    Sel {
                        flag,
                        reject,
                        rating: 0,
                    },
                );
            }
            picks += usize::from(flag);
            rejects += usize::from(reject);
            let paired = number % 100 != 99;
            if with_turns && number % 10 == 2 {
                rotations.insert(name.clone(), (number / 10 % 3 + 1) as u8);
            }
            Shot {
                id: row,
                has_raw: paired,
                has_jpg: true,
                raw: paired.then(|| dir.join(&name).with_extension("nef")),
                jpg: Some(dir.join(&name).with_extension("jpg")),
                name,
                kind: SrcKind::Jpeg,
                cloud_placeholder: false,
                sniffed: None,
            }
        })
        .collect();
    saved.insert(
        size.to_string(),
        Sel {
            flag: true,
            reject: false,
            rating: 0,
        },
    );
    std::fs::write(
        dir.join(crate::support::SELECTION_FILE),
        serde_json::to_vec(&serde_json::json!({ "photos": saved, "rotations": rotations })).unwrap(),
    )
    .unwrap();
    core.install(Node::saving_fixture(ix, dir, &shots));
    (picks, rejects)
}
fn reader(
    peek: Arc<dyn Fn(&Path) -> ReviewPeek + Send + Sync>,
    cloud: Arc<dyn Fn(&Path) -> bool + Send + Sync>,
) -> ThumbService {
    ThumbService::with(
        crate::read_scheduler::DriveScheduler::new(
            crate::support::volume::VolumeKind::InternalSsd,
            2,
            2,
        ),
        falcon_color::Gamut::Srgb,
        0,
        Arc::new(|_, _| panic!("photo header opened")),
        cloud,
        Arc::new(|_, _| panic!("photo opened")),
        peek,
    )
}
fn settle(service: &mut ThumbService, core: &mut Core, count: usize) {
    let started = Instant::now();
    let mut got = 0;
    while got < count {
        assert!(started.elapsed() < Duration::from_secs(30));
        for p in service.drain_reviews() {
            core.apply(Command::ReviewPage(p));
            got += 1;
        }
        std::thread::yield_now();
    }
}
#[test]
fn review_counts58_offscreen_ordinary_order_first_pass() {
    let temp = Temp::new();
    let mut core = Core::new(500., CellSize::SMALL);
    generated(&mut core, &temp.0, 0, 10, 0);
    generated(&mut core, &temp.0, 1, 10, 10);
    generated(&mut core, &temp.0, 2, 0, 20);
    std::fs::remove_file(core.nodes[&2].path.join(crate::support::SELECTION_FILE)).unwrap();
    core.apply(Command::Progress(Progress::Finished));
    let first = core.build();
    let online = core.nodes[&1].path.clone();
    let mut service = reader(
        Arc::new(review_peek::review_peek),
        Arc::new(move |p| p == online.as_path()),
    );
    service.count_scope(&first);
    settle(&mut service, &mut core, 3);
    let snap = core.build();
    assert_eq!(
        (
            snap.review_counts.picks,
            snap.review_counts.rejects,
            snap.review_counts.state
        ),
        (1, 1, CountState::Partial)
    );
    assert_eq!(snap.review_counts.not_counted.as_ref(), [1]);
    let file = core.nodes[&0].path.join(crate::support::SELECTION_FILE);
    std::fs::write(&file, b"?").unwrap();
    service.refresh_review(&snap, 0, true);
    settle(&mut service, &mut core, 1);
    assert_eq!(core.build().review_counts.not_counted.as_ref(), [0, 1]);
    std::fs::remove_file(&file).unwrap();
    service.refresh_review(&core.build(), 0, false);
    settle(&mut service, &mut core, 1);
    let zero = core.build();
    assert_eq!(
        (
            zero.review_counts.picks,
            zero.review_counts.rejects,
            &zero.review_counts.not_counted[..]
        ),
        (0, 0, &[1][..])
    );
}

#[test]
#[ignore = "generated 45,000-photo cost comparison"]
fn review_counts58_measure() {
    let temp = Temp::new();
    let mut core = Core::new(960., CellSize::SMALL);
    let mut photos = 0;
    let mut expected = (0, 0);
    for ix in 0..82 {
        let size = if ix == 0 {
            5000
        } else {
            (45000 - photos) / (82 - ix as usize)
        };
        let (p, r) = generated_reviews(&mut core, &temp.0, ix, size, photos, true);
        expected.0 += p;
        expected.1 += r;
        photos += size;
    }
    assert_eq!(photos, 45000);
    core.apply(Command::Progress(Progress::Finished));
    let now = Instant::now();
    let first = core.build();
    let first_us = now.elapsed().as_micros();
    assert_eq!(first.review_counts.state, CountState::Counting);
    let mut service = reader(Arc::new(review_peek::review_peek), Arc::new(|_| false));
    let now = Instant::now();
    service.count_scope(&first);
    settle(&mut service, &mut core, 82);
    let exact = core.build();
    let shared_us = now.elapsed().as_micros();
    assert_eq!(
        (exact.review_counts.picks, exact.review_counts.rejects),
        expected
    );
    let expected_close = CloseRotations::Counted {
        pending_photos: 4500,
        state: CountState::Exact,
        unavailable_folders: 0,
    };
    assert_eq!(CloseRotations::from_snapshot(&exact), expected_close);
    let reads = 100_000;
    let now = Instant::now();
    for _ in 0..reads {
        std::hint::black_box(CloseRotations::from_snapshot(std::hint::black_box(&exact)));
    }
    let close_read_ns = now.elapsed().as_nanos() / reads;
    let tile_keys: Vec<_> = (0..256)
        .map(|i| exact.order.photos[i * exact.order.photos.len() / 256])
        .collect();
    let tile_repeats = 100;
    let now = Instant::now();
    for _ in 0..tile_repeats {
        for &key in &tile_keys {
            std::hint::black_box(exact.pending_turn(std::hint::black_box(key)));
        }
    }
    let tile_256_ns = now.elapsed().as_nanos() / tile_repeats;
    let now = Instant::now();
    service.count_scope(&exact);
    let warm = core.review_counts();
    let shared_warm_us = now.elapsed().as_micros();
    assert_eq!((warm.picks, warm.rejects), expected);

    // A parallel index of counts still needs a stamp for both possible review files.
    // Time building that index from scratch and validating it on the next visit.
    let mut cache = HashMap::new();
    let ready: Vec<_> = core
        .nodes
        .iter()
        .map(|(&folder, node)| {
            let rows =
                crate::roll_thumbs::review_rows(&node.record, review_peek::review_peek(&node.path));
            (
                node,
                ReviewPage {
                    folder,
                    listing: node.record.listing_read,
                    revision: 0,
                    rows,
                },
            )
        })
        .collect();
    let start_fold = Instant::now();
    let folded: Vec<_> = ready
        .iter()
        .map(|(node, page)| {
            let mut count = super::counts::FolderCount::default();
            count.page(&node.record, page);
            count
        })
        .collect();
    std::hint::black_box(&folded);
    let fold_us = start_fold.elapsed().as_micros();
    let mut repeat = [0; 2];
    let mut cached = [0; 2];
    let mut turns_walk = [0; 2];
    for pass in 0..2 {
        let now = Instant::now();
        let mut totals = (0, 0);
        for n in core.nodes.values() {
            let rows =
                crate::roll_thumbs::review_rows(&n.record, review_peek::review_peek(&n.path))
                    .unwrap();
            for (_, bits) in rows {
                totals.0 += usize::from(bits & 8 != 0);
                totals.1 += usize::from(bits & 16 != 0);
            }
        }
        repeat[pass] = now.elapsed().as_micros();
        assert_eq!(totals, expected);
        let now = Instant::now();
        let turns: usize = core.nodes.values().map(|n| {
            crate::roll_thumbs::review_rows(&n.record, review_peek::review_peek(&n.path))
                .unwrap().iter().filter(|(_, bits)| bits & REVIEW_TURNS != 0).count()
        }).sum();
        turns_walk[pass] = now.elapsed().as_micros();
        assert_eq!(turns, 4500);
        let now = Instant::now();
        let mut totals = (0, 0);
        for (&ix, n) in &core.nodes {
            let stamp = review_peek::count_stamp(&n.path).unwrap();
            let (_, p, r) = *cache.entry(ix).or_insert_with(|| {
                let rows =
                    crate::roll_thumbs::review_rows(&n.record, review_peek::review_peek(&n.path))
                        .unwrap();
                (
                    stamp,
                    rows.iter().filter(|(_, b)| b & 8 != 0).count(),
                    rows.iter().filter(|(_, b)| b & 16 != 0).count(),
                )
            });
            assert_eq!(cache[&ix].0, stamp);
            totals.0 += p;
            totals.1 += r;
        }
        cached[pass] = now.elapsed().as_micros();
        assert_eq!(totals, expected);
    }
    let node = &core.nodes[&0];
    let (owner, name) = (node.record.folder, node.record.name(2).to_owned());
    let now = Instant::now();
    core.apply(Command::ManagerTurn(owner, name, 0));
    let changed = RollSnapshot {
        review_list: core.index_for(&exact.order),
        review_counts: core.review_counts(),
        ..exact
    };
    let close_update_ns = now.elapsed().as_nanos();
    assert_eq!(CloseRotations::from_snapshot(&changed), CloseRotations::Counted {
        pending_photos: 4499, state: CountState::Exact, unavailable_folders: 0,
    });
    println!("BENCH58 photos=45000 pairs=44550 folders=82 largest=5000 first_us={first_us} shared_us={shared_us} shared_warm_us={shared_warm_us} fold_us={fold_us} walk_us={} walk_warm_us={} cached_us={} cached_warm_us={}", repeat[0], repeat[1], cached[0], cached[1]);
    println!("BENCH59 photos=45000 folders=82 turns=4500 shared_us={shared_us} close_read_ns={close_read_ns} close_update_ns={close_update_ns} turns_walk_us={} turns_walk_warm_us={} tile_repeats={tile_repeats} tile_256_ns={tile_256_ns}", turns_walk[0], turns_walk[1]);
}

#[test]
fn review_counts58_reread_supersedes_completed_and_inflight_pages() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    let temp = Temp::new();
    let mut core = Core::new(500., CellSize::SMALL);
    generated(&mut core, &temp.0, 0, 10, 0);
    core.apply(Command::Progress(Progress::Finished));
    let (entered, start) = mpsc::channel();
    let (release, hold) = mpsc::channel();
    let hold = std::sync::Mutex::new(hold);
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let mut service = reader(
        Arc::new(move |p| {
            let old = review_peek::review_peek(p);
            if count.fetch_add(1, Ordering::SeqCst) == 1 {
                entered.send(()).unwrap();
                hold.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap();
            }
            old
        }),
        Arc::new(|_| false),
    );
    service.count_scope(&core.build());
    settle(&mut service, &mut core, 1);
    assert_eq!(core.review_counts().state, CountState::Exact);
    let path = core.nodes[&0].path.clone();
    let shots = core.nodes[&0].record.shots(&path);
    core.install(Node::saving_fixture(0, (*path).clone(), &shots));
    let next = core.build();
    assert_eq!(next.review_counts.state, CountState::Counting);
    service.count_scope(&next);
    start.recv_timeout(Duration::from_secs(10)).unwrap();
    std::fs::remove_file(path.join(crate::support::SELECTION_FILE)).unwrap();
    core.install(Node::saving_fixture(0, (*path).clone(), &shots));
    service.count_scope(&core.build());
    release.send(()).unwrap();
    settle(&mut service, &mut core, 1);
    let counts = core.review_counts();
    assert_eq!(
        (counts.picks, counts.rejects, counts.state),
        (0, 0, CountState::Exact)
    );
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

// Dropping the rotation map from the shared review read loses the turned-only member and
// the independent turn on the rated member. No photo or header reader participates.
#[test]
fn review_list62_saved_turns_share_the_review_page() {
    use crate::review_peek::{ReviewSnapshot, ReviewSource};
    let node = super::tests_helper_exclusions::node(0, None, &0.to_string(), 0, Tags::NONE, &[false; 3]);
    let name = |row| node.record.name(row).to_owned();
    let peek = ReviewPeek::Known {
        snapshot: ReviewSnapshot {
            photos: [(name(0), Sel { rating: 4, flag: true, reject: false }), (name(2), Sel { rating: 0, flag: true, reject: true })].into(),
            rotations: [(name(0), 1), (name(1), 3)].into(),
            attrs: Default::default(),
        },
        source: ReviewSource::Ledger,
        stamp: None,
    };
    let mut rows = crate::roll_thumbs::review_rows(&node.record, peek).unwrap();
    rows.sort_unstable();
    assert_eq!(rows, [(0, 4 | 8 | 32), (1, 3 << 5), (2, 16)]);
}


// Remove the manager journal subscription: the turn-only photo and its clear disappear
// until a save. An already-started disk read must be unable to restore the cleared turn.
#[test]
fn review_list62_unsaved_manager_turn_and_clear_survive_stale_pages() {
    let temp = Temp::new();
    let mut core = Core::new(500., CellSize::SMALL);
    generated(&mut core, &temp.0, 0, 4, 0);
    core.apply(Command::Progress(Progress::Finished));
    let disk = crate::roll_thumbs::review_rows(&core.nodes[&0].record, review_peek::review_peek(&core.nodes[&0].path)).unwrap();
    core.apply(page(&core, 0, Some(disk.clone())));
    let shown = Arc::new(core.build());
    let photo = shown.file_photos().nth(2).unwrap();
    let name = photo.node().record.name(photo.key().row as usize).to_owned();
    let owner = photo.node().record.folder;
    let mut manager = crate::library_saving::LibrarySaving::new(Default::default(), |_| {}, |_,_,_| {});
    manager.resolve(photo).unwrap();
    let row = manager.held_turn_row(owner).unwrap();
    let (send, edits) = mpsc::channel();
    let _connection = managed_turns::listen(move |folder, name, value| { send.send(Command::ManagerTurn(folder, name, value)).unwrap(); });
    let turned_batch = manager.turn_many(&photo.for_mark(), crate::library_saving::Turn::By(2));
    assert_eq!(turned_batch.changed.len(), 1);
    core.apply(edits.try_recv().unwrap());
    core.apply(page(&core, 0, Some(disk.clone())));
    let turned = Arc::new(core.build());
    assert_eq!(turned.review_window(ReviewFilter::Rotated, None, 0..1)[0].turns, 2);
    assert_eq!(roll_tile_turn(&turned, photo.key()), 2);
    let held = manager.pending_turns(owner).unwrap();
    let mut restarted = Core::new(500., CellSize::SMALL);
    restarted.install(core.nodes[&0].clone());
    restarted.apply(Command::ManagerTurns(0, held));
    assert_eq!(restarted.build().review_list.len(ReviewFilter::Rotated, None), 1);
    let mut old = disk;
    old.push((photo.key().row, 2 << 5));
    let stale = page(&core, 0, Some(old));
    row.rotations.borrow_mut().remove(&name);
    core.apply(edits.try_recv().unwrap());
    core.apply(stale);
    let cleared = core.build();
    assert_eq!(cleared.review_list.len(ReviewFilter::Rotated, None), 0);
    assert_eq!(roll_tile_turn(&cleared, photo.key()), 0);
    assert_eq!(turned.review_list.len(ReviewFilter::Rotated, None), 1);
}

fn roll_tile_turn(shown: &RollSnapshot, key: PhotoKey) -> u32 {
    crate::roll_thumbs::kept::Key::new(shown, key, falcon_gpu::roll::Tier::Medium,
        [64, 64], falcon_color::Gamut::Srgb, 0, &Default::default()).change.turns
}

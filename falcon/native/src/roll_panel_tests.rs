//! Generated pictures for the Library Review panel. Real service entries run headlessly.
use super::*;
use crate::roll_model::{Node, ReviewRow};
use crate::roll_panel::{PanelImage, PanelPictures};
use crate::roll_thumbs::kept;
use std::path::PathBuf;

const TILE: [u32; 2] = [318, 212];
const JUMP: [u32; 2] = [90, 60];
const OUTPUT: (Gamut, u64) = (Gamut::Srgb, 0);

fn listing(dir: &Path, ids: &[usize]) -> Arc<RollSnapshot> {
    let shots: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(id, number)| {
            let name = number.to_string();
            Shot {
                id,
                raw: None,
                has_raw: false,
                has_jpg: true,
                jpg: Some(dir.join(&name).with_extension("jpg")),
                name,
                kind: SrcKind::Jpeg,
                cloud_placeholder: false,
                sniffed: None,
            }
        })
        .collect();
    Arc::new(RollSnapshot::mark_fixture(
        [(0, Node::saving_fixture(0, dir.into(), &shots))].into(),
    ))
}

fn rows(shown: &Arc<RollSnapshot>, ranks: impl IntoIterator<Item = usize>) -> Vec<ReviewRow> {
    ranks
        .into_iter()
        .map(|rank| shown.review_row(rank).unwrap())
        .collect()
}

fn drive() -> DriveScheduler {
    DriveScheduler::new(VolumeKind::InternalSsd, 1, 1)
}

fn store() -> kept::Shared {
    Arc::new(Mutex::new(kept::Store::new(64 << 20)))
}

#[track_caller]
fn settled<T>(mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(value) = f() {
            return value;
        }
        assert!(Instant::now() < deadline, "panel picture did not settle");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn pixels_of(image: &PanelImage) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
    if let PanelImage::Ready(image) = image {
        image.to_rgba8()
    } else {
        None
    }
}

fn tile_states(
    service: &mut PanelPictures,
    shown: &Arc<RollSnapshot>,
    targets: &[ReviewRow],
) -> Vec<PanelImage> {
    service.tiles(shown, targets, TILE, OUTPUT, &Default::default())
}

fn hold_drive(
    drive: &DriveScheduler,
) -> (
    crate::read_scheduler::ReadScheduler<(), ()>,
    std::sync::mpsc::Sender<()>,
) {
    use crate::read_scheduler::{ReadClass, ReadScheduler};
    let (entered, started) = std::sync::mpsc::channel();
    let (release, waiting) = std::sync::mpsc::channel();
    let waiting = Mutex::new(waiting);
    let (done, _rx) = std::sync::mpsc::channel();
    let blocker = ReadScheduler::on(
        drive.clone(),
        move |_: &()| {
            entered.send(()).unwrap();
            let _ = waiting.lock().unwrap().recv_timeout(Duration::from_secs(10));
        },
        |_| false,
        done,
    );
    blocker.submit((), ReadClass::Clicked, 0, 0, vec![]);
    started.recv_timeout(Duration::from_secs(10)).unwrap();
    (blocker, release)
}

#[test]
fn jump_and_window_keep_each_others_requests_and_images() {
    // Keep the Picture entry checked without constructing the renderer in a headless test.
    let _picture_entry = Picture::panel_jump_thumbs;
    let drive = drive();
    let (_blocker, release) = hold_drive(&drive);
    let shown = listing(Path::new("62"), &[0, 1]);
    let window = rows(&shown, [0]);
    let jump = rows(&shown, [1]);
    let changes = Default::default();
    let entered = Arc::new(Mutex::new([0; 2]));
    let count = entered.clone();
    let mut panel = PanelPictures::with_reader(
        drive,
        Arc::new(Mutex::new(kept::Store::new(0))),
        Arc::new(|| {}),
        Arc::new(|_| false),
        Arc::new(move |shot, _, _, _, _| {
            let photo: usize = shot.name.parse().unwrap();
            count.lock().unwrap()[photo] += 1;
            Ok(flat(SHARP, 6, 4))
        }),
    );
    tile_states(&mut panel, &shown, &window);
    panel.jump_tiles(&shown, &jump, JUMP, OUTPUT, &changes);
    release.send(()).unwrap();
    settled(|| (*entered.lock().unwrap() == [1, 1]).then_some(()));
    settled(|| pixels_of(&tile_states(&mut panel, &shown, &window)[0]));
    settled(|| pixels_of(&panel.jump_tiles(&shown, &jump, JUMP, OUTPUT, &changes)[0]));
    assert!(pixels_of(&tile_states(&mut panel, &shown, &window)[0]).is_some());
    assert!(pixels_of(&panel.jump_tiles(&shown, &jump, JUMP, OUTPUT, &changes)[0]).is_some());
    assert_eq!(*entered.lock().unwrap(), [1, 1]);
}

#[test]
fn roll_jump_yields_to_review_and_withdraws_only_its_own_reads() {
    let drive = drive();
    let (_blocker, release) = hold_drive(&drive);
    let shown = listing(Path::new("62"), &[0, 1, 2, 3]);
    let changes = Default::default();
    let entered = Arc::new(Mutex::new(Vec::new()));
    let order = entered.clone();
    let mut panel = PanelPictures::with_reader(
        drive,
        store(),
        Arc::new(|| {}),
        Arc::new(|_| false),
        Arc::new(move |shot, _, _, _, _| {
            order.lock().unwrap().push(shot.name.parse::<u8>().unwrap());
            Ok(flat(SHARP, 6, 4))
        }),
    );
    panel.roll_jump_tiles(&shown, &rows(&shown, [0, 1]), JUMP, OUTPUT, &changes);
    panel.jump_tiles(&shown, &rows(&shown, [2]), JUMP, OUTPUT, &changes);
    tile_states(&mut panel, &shown, &rows(&shown, [3]));
    panel.roll_jump_tiles(&shown, &[], JUMP, OUTPUT, &changes);
    let roll = rows(&shown, [1]);
    panel.roll_jump_tiles(&shown, &roll, JUMP, OUTPUT, &changes);
    release.send(()).unwrap();
    settled(|| pixels_of(&panel.roll_jump_tiles(&shown, &roll, JUMP, OUTPUT, &changes)[0]));
    assert_eq!(*entered.lock().unwrap(), [3, 2, 1]);
}

#[test]
fn jump_reads_yield_to_all_queued_window_reads_and_keep_row_order() {
    let drive = drive();
    let (_blocker, release) = hold_drive(&drive);
    let shown = listing(Path::new("62"), &[0, 1, 2, 3]);
    let jump = rows(&shown, [0, 1]);
    let window = rows(&shown, [3, 2]);
    let changes = Default::default();
    let entered = Arc::new(Mutex::new(Vec::new()));
    let order = entered.clone();
    let mut panel = PanelPictures::with_reader(
        drive,
        store(),
        Arc::new(|| {}),
        Arc::new(|_| false),
        Arc::new(move |shot, _, _, _, _| {
            order.lock().unwrap().push(shot.name.parse::<u8>().unwrap());
            Ok(flat(SHARP, 6, 4))
        }),
    );
    panel.jump_tiles(&shown, &jump, JUMP, OUTPUT, &changes);
    panel.jump_tiles(&shown, &rows(&shown, [1, 0]), JUMP, OUTPUT, &changes);
    tile_states(&mut panel, &shown, &window);
    release.send(()).unwrap();
    settled(|| (entered.lock().unwrap().len() == 4).then_some(()));
    assert_eq!(*entered.lock().unwrap(), [3, 2, 1, 0]);
}

#[test]
fn empty_jump_demand_releases_images_and_withdraws_queued_reads() {
    use crate::read_scheduler::{ReadClass, ReadScheduler};
    let drive = drive();
    let shown = listing(Path::new("62"), &[0, 1, 2]);
    let window = rows(&shown, [0]);
    let ready_jump = rows(&shown, [1]);
    let both_jump = rows(&shown, [1, 2]);
    let changes = Default::default();
    let gated = Arc::new(Mutex::new(Vec::new()));
    let seen = gated.clone();
    let mut panel = PanelPictures::with_reader(
        drive.clone(),
        Arc::new(Mutex::new(kept::Store::new(0))),
        Arc::new(|| {}),
        Arc::new(move |path| {
            let photo: u8 = path.file_stem().unwrap().to_str().unwrap().parse().unwrap();
            seen.lock().unwrap().push(photo);
            false
        }),
        Arc::new(|_, _, _, _, _| Ok(flat(SHARP, 6, 4))),
    );
    settled(|| pixels_of(&tile_states(&mut panel, &shown, &window)[0]));
    settled(|| pixels_of(&panel.jump_tiles(&shown, &ready_jump, JUMP, OUTPUT, &changes)[0]));
    let (_blocker, release) = hold_drive(&drive);
    let jump = panel.jump_tiles(&shown, &both_jump, JUMP, OUTPUT, &changes);
    assert!(pixels_of(&jump[0]).is_some());
    assert!(matches!(jump[1], PanelImage::Pending));
    assert!(panel.jump_tiles(&shown, &[], JUMP, OUTPUT, &changes).is_empty());
    assert!(pixels_of(&tile_states(&mut panel, &shown, &window)[0]).is_some());
    assert!(matches!(
        panel.jump_tiles(&shown, &ready_jump, JUMP, OUTPUT, &changes)[0],
        PanelImage::Pending
    ));

    let (done, finished) = std::sync::mpsc::channel();
    let fence = ReadScheduler::on(drive, |_: &()| (), |_| false, done);
    fence.submit_priority((), ReadClass::Rest, u64::MAX, 0, 0, vec![]);
    release.send(()).unwrap();
    finished.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(*gated.lock().unwrap(), [0, 1, 1]);
}

#[test]
fn jump_cloud_photos_are_terminal_without_a_read() {
    use crate::library_record::{FileFacts, FolderRecord};
    let original = listing(Path::new("62"), &[0, 1]);
    let mut node = original.folders[&0].clone();
    let shots = node.record.shots(&node.path);
    node.record = Arc::new(FolderRecord::from_shots(
        node.record.folder,
        node.record.tags,
        &shots,
        |path| {
            Some(FileFacts {
                len: 1,
                modified: None,
                cloud: path.file_stem().and_then(|stem| stem.to_str()) == Some("0"),
                hidden_system: false,
            })
        },
    ));
    assert!(node.record.picture_cloud(0));
    assert!(!node.record.picture_cloud(1));
    let shown = Arc::new(RollSnapshot::mark_fixture([(0, node)].into()));
    let jump = rows(&shown, [0, 1]);
    let changes = Default::default();
    let entered = Arc::new(AtomicUsize::new(0));
    let count = entered.clone();
    let mut panel = PanelPictures::with_reader(
        drive(),
        store(),
        Arc::new(|| {}),
        Arc::new(|path| path.file_stem().and_then(|stem| stem.to_str()) == Some("1")),
        Arc::new(move |_, _, _, _, _| {
            count.fetch_add(1, Ordering::Relaxed);
            Ok(flat(SHARP, 6, 4))
        }),
    );
    let answer = panel.jump_tiles(&shown, &jump, JUMP, OUTPUT, &changes);
    assert!(matches!(answer[0], PanelImage::CloudOnly));
    let roll = panel.roll_jump_tiles(&shown, &jump, JUMP, OUTPUT, &changes);
    assert!(matches!(roll[0], PanelImage::CloudOnly));
    settled(|| {
        let roll = panel.roll_jump_tiles(&shown, &jump, JUMP, OUTPUT, &changes);
        matches!(roll[1], PanelImage::CloudOnly).then_some(())
    });
    settled(|| {
        let answer = panel.jump_tiles(&shown, &jump, JUMP, OUTPUT, &changes);
        matches!(answer[1], PanelImage::CloudOnly).then_some(())
    });
    assert_eq!(entered.load(Ordering::Relaxed), 0);
}

#[test]
fn jump_uses_ready_window_pixels_without_a_second_read() {
    let shown = listing(Path::new("62"), &[0]);
    let targets = rows(&shown, [0]);
    let changes = Default::default();
    let entered = Arc::new(AtomicUsize::new(0));
    let count = entered.clone();
    let mut panel = PanelPictures::with_reader(
        drive(),
        store(),
        Arc::new(|| {}),
        Arc::new(|_| false),
        Arc::new(move |_, [w, h], _, _, _| {
            count.fetch_add(1, Ordering::Relaxed);
            Ok(flat(SHARP, w, h))
        }),
    );
    let window = settled(|| pixels_of(&tile_states(&mut panel, &shown, &targets)[0]));
    let jump = settled(|| {
        pixels_of(&panel.jump_tiles(&shown, &targets, JUMP, OUTPUT, &changes)[0])
    });
    assert!(jump.as_bytes() == window.as_bytes());
    assert_eq!(entered.load(Ordering::Relaxed), 1);
}

#[test]
fn jump_and_window_route_same_photo_results_to_their_own_requests() {
    let drive = drive();
    let (_blocker, release) = hold_drive(&drive);
    let shown = listing(Path::new("62"), &[0]);
    let targets = rows(&shown, [0]);
    let changes = Default::default();
    let entered = Arc::new(Mutex::new(Vec::new()));
    let sizes = entered.clone();
    let mut panel = PanelPictures::with_reader(
        drive,
        Arc::new(Mutex::new(kept::Store::new(0))),
        Arc::new(|| {}),
        Arc::new(|_| false),
        Arc::new(move |_, px, _, _, _| {
            sizes.lock().unwrap().push(px);
            // The shared decoder can return a frame larger than the jump destination.
            let [w, h] = if px == JUMP { px.map(|side| side * 2) } else { px };
            Ok(flat(SHARP, w, h))
        }),
    );
    panel.jump_tiles(&shown, &targets, JUMP, OUTPUT, &changes);
    tile_states(&mut panel, &shown, &targets);
    release.send(()).unwrap();
    settled(|| (entered.lock().unwrap().len() == 2).then_some(()));
    let jump = settled(|| {
        pixels_of(&panel.jump_tiles(&shown, &targets, JUMP, OUTPUT, &changes)[0])
    });
    let window = pixels_of(&tile_states(&mut panel, &shown, &targets)[0]).unwrap();
    assert_eq!([jump.width(), jump.height()], JUMP);
    assert_eq!([window.width(), window.height()], TILE);
    assert_eq!(*entered.lock().unwrap(), [TILE, JUMP]);
}

/// Removing the scheduler's live cloud gate enters the injected pixel reader for the
/// online-only row. Treating decoder failure as a pending tile leaves the last row spinning.
#[test]
fn review62_tile_cloud_and_failure_are_terminal_without_a_cloud_open() {
    let shown = listing(Path::new("62"), &[0, 1, 2]);
    let targets = rows(&shown, 0..3);
    let entered = Arc::new(Mutex::new(Vec::new()));
    let counted = entered.clone();
    let mut panel = PanelPictures::with_reader(
        drive(),
        store(),
        Arc::new(|| {}),
        Arc::new(|p| p.file_stem().and_then(|v| v.to_str()) == Some("1")),
        Arc::new(move |shot, _, _, _, _| {
            let n = shot.name.parse::<usize>().unwrap();
            counted.lock().unwrap().push(n);
            if n == 2 {
                return Err("generated failure".into());
            }
            Ok(flat(SHARP, 6, 4))
        }),
    );
    settled(|| {
        let result = tile_states(&mut panel, &shown, &targets);
        (pixels_of(&result[0]).is_some()
            && matches!(result[1], PanelImage::CloudOnly)
            && matches!(result[2], PanelImage::Failed))
        .then_some(())
    });
    let mut opens = entered.lock().unwrap().clone();
    opens.sort_unstable();
    assert_eq!(opens, [0, 2]);
}

/// Omitting per-demand cancellation opens the departed, still queued second request.
/// Dropping the binding check at the next publication paints a reused row with another photo.
#[test]
fn review62_tile_departure_cancels_the_queue_and_rebinds_only_the_same_owner_and_name() {
    let dir = Path::new("62");
    let old = listing(dir, &[4, 5, 6]);
    let changed = listing(dir, &[6, 7, 4]);
    let gone = listing(Path::new("63"), &[6, 7, 4]);
    let targets = rows(&old, 0..3);
    let (started, start) = std::sync::mpsc::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let wait = Mutex::new(wait);
    let reads = Arc::new(Mutex::new(Vec::new()));
    let seen = reads.clone();
    let mut panel = PanelPictures::with_reader(
        drive(),
        store(),
        Arc::new(|| {}),
        Arc::new(|_| false),
        Arc::new(move |shot, _, _, _, _| {
            let n: u8 = shot.name.parse().unwrap();
            seen.lock().unwrap().push(n);
            if n == 4 {
                let _ = started.send(());
                wait.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap();
            }
            Ok(flat([n, 7, 8, 255], 6, 4))
        }),
    );
    tile_states(&mut panel, &old, &targets);
    start.recv_timeout(Duration::from_secs(10)).unwrap();
    tile_states(&mut panel, &changed, &targets[2..]);
    release.send(()).unwrap();
    let pixel = settled(|| pixels_of(&tile_states(&mut panel, &changed, &targets[2..])[0]));
    assert_eq!(&pixel.as_bytes()[..4], &[6, 7, 8, 255]);
    assert_eq!(*reads.lock().unwrap(), [4, 6]);
    assert!(pixels_of(&tile_states(&mut panel, &gone, &targets[2..])[0]).is_none());
    assert!(tile_states(&mut panel, &gone, &[]).is_empty());
}

/// Ignoring the lossless display copy causes a second decode. Reusing a copy across
/// display profiles gives the second request the first output's colour.
#[test]
fn review62_tile_uses_exact_kept_pixels_and_invalidates_the_output() {
    use falcon_decode::roll_thumb::packed::Packed;
    use falcon_gpu::roll::Tier;
    let shown = listing(Path::new("62"), &[3]);
    let targets = rows(&shown, [0]);
    let kept = store();
    let changes = Default::default();
    let pixels = flat([73, 17, 38, 255], 36, 24);
    let key = kept::Key::new(
        &shown,
        targets[0].photo().key(),
        Tier::Medium,
        TILE,
        OUTPUT.0,
        OUTPUT.1,
        &changes,
    );
    kept.lock().unwrap().insert(
        key,
        State::Sharp,
        kept::Image::from(Packed::new(&pixels)),
        true,
        None,
        None,
    );
    let entered = Arc::new(AtomicUsize::new(0));
    let called = entered.clone();
    let mut panel = PanelPictures::with_reader(
        drive(),
        kept,
        Arc::new(|| {}),
        Arc::new(|_| false),
        Arc::new(move |_, _, _, _, _| {
            called.fetch_add(1, Ordering::Relaxed);
            Ok(flat(SHARP, 6, 4))
        }),
    );
    let warm = settled(|| pixels_of(&panel.tiles(&shown, &targets, TILE, OUTPUT, &changes)[0]));
    assert!(warm.as_bytes() == pixels.rgba);
    assert_eq!(entered.load(Ordering::Relaxed), 0);
    let other =
        settled(|| pixels_of(&panel.tiles(&shown, &targets, TILE, (Gamut::Srgb, 1), &changes)[0]));
    assert_eq!(&other.as_bytes()[..4], &SHARP);
    assert_eq!(entered.load(Ordering::Relaxed), 1);
}

/// A listing can already know a file is online-only. Looking up the warm copy first
/// would paint it as local, even with no read scheduled.
#[test]
fn review62_tile_listed_cloud_wins_over_a_prepared_copy() {
    use crate::library_record::{FileFacts, FolderRecord};
    use falcon_decode::roll_thumb::packed::Packed;
    use falcon_gpu::roll::Tier;
    let original = listing(Path::new("62"), &[3]);
    let mut node = original.folders[&0].clone();
    let shots = node.record.shots(&node.path);
    node.record = Arc::new(FolderRecord::from_shots(
        node.record.folder,
        node.record.tags,
        &shots,
        |_| {
            Some(FileFacts {
                len: 1,
                modified: None,
                cloud: true,
                hidden_system: false,
            })
        },
    ));
    assert!(node.record.picture_cloud(0));
    let shown = Arc::new(RollSnapshot::mark_fixture([(0, node)].into()));
    let targets = rows(&shown, [0]);
    let storage = store();
    let changes = Default::default();
    let key = kept::Key::new(
        &shown,
        targets[0].photo().key(),
        Tier::Medium,
        TILE,
        OUTPUT.0,
        OUTPUT.1,
        &changes,
    );
    storage.lock().unwrap().insert(
        key,
        State::Sharp,
        kept::Image::from(Packed::new(&flat(SHARP, 32, 20))),
        true,
        None,
        None,
    );
    let entered = Arc::new(AtomicUsize::new(0));
    let count = entered.clone();
    let mut panel = PanelPictures::with_reader(
        drive(),
        storage,
        Arc::new(|| {}),
        Arc::new(|_| false),
        Arc::new(move |_, _, _, _, _| {
            count.fetch_add(1, Ordering::Relaxed);
            Err("listed cloud decode entered".into())
        }),
    );
    assert!(matches!(
        tile_states(&mut panel, &shown, &targets)[0],
        PanelImage::CloudOnly
    ));
    assert_eq!(entered.load(Ordering::Relaxed), 0);
}

/// At width one, queuing the entire roll class before the panel class leaves the
/// first panel tile behind a scroll backlog. Round-robin across the two visible
/// clients preserves the panel's supplied centre-out order on a seek-limited drive.
#[test]
fn review62_scrolling_and_visible_panel_both_get_drive_slots() {
    use crate::read_scheduler::{ReadClass, ReadScheduler};
    let shared = DriveScheduler::new(VolumeKind::SpinningDisk, 1, 1);
    let log = Arc::new(Mutex::new(Vec::new()));
    let (started, wait_start) = std::sync::mpsc::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let wait = Mutex::new(wait);
    let (done, _receiver) = std::sync::mpsc::channel();
    let roll_log = log.clone();
    let roll = ReadScheduler::on(
        shared.clone(),
        move |number: &usize| {
            if *number == 0 {
                started.send(()).unwrap();
                wait.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(8))
                    .unwrap();
            } else {
                roll_log.lock().unwrap().push((false, *number));
            }
        },
        |_| false,
        done,
    );
    roll.submit(0, ReadClass::Clicked, 0, 0, vec![]);
    wait_start.recv_timeout(Duration::from_secs(8)).unwrap();
    let panel_log = log.clone();
    let mut panel = PanelPictures::with_reader(
        shared,
        store(),
        Arc::new(|| {}),
        Arc::new(|_| false),
        Arc::new(move |shot, _, _, _, _| {
            panel_log
                .lock()
                .unwrap()
                .push((true, shot.name.parse().unwrap()));
            Ok(flat(SHARP, 8, 6))
        }),
    );
    for row in 1..=8 {
        roll.submit(row, ReadClass::Tile, 0, row as u32, vec![]);
    }
    let shown = listing(Path::new("62"), &[0, 1, 2, 3]);
    let targets = rows(&shown, [1, 2, 0, 3]);
    tile_states(&mut panel, &shown, &targets);
    release.send(()).unwrap();
    settled(|| (log.lock().unwrap().len() == 12).then_some(()));
    let log = log.lock().unwrap();
    let panel_order: Vec<_> = log
        .iter()
        .filter_map(|&(panel, n)| panel.then_some(n))
        .collect();
    assert_eq!(panel_order, [1, 2, 0, 3]);
    for pair in log[..8].chunks_exact(2) {
        assert_ne!(pair[0].0, pair[1].0, "both visible clients must progress");
    }
}

fn turned_listing(files: &SampleDirectory) -> (RollModel, Arc<RollSnapshot>) {
    let photos = falcon_decode::scan_folder(&files.0).unwrap();
    let rotations: std::collections::BTreeMap<_, _> = [(photos[0].name.clone(), 1)].into();
    std::fs::write(files.0.join(crate::support::SELECTION_FILE),
        serde_json::to_vec(&serde_json::json!({ "photos": {}, "rotations": rotations })).unwrap()).unwrap();
    let mut model = RollModel::start(
        Arc::new(falcon_decode::walk::DiskLister),
        files.0.clone(),
        app_walk_config(),
        900.0,
        CellSize::MEDIUM,
    )
    .unwrap();
    let initial = settled(|| {
        model.install_ready(4);
        model
            .snapshot()
            .filter(|s| s.order.photos.len() == 1)
            .cloned()
    });
    let key = initial.order.photos[0];
    model.review_page(crate::roll_model::ReviewPage {
        folder: key.folder,
        listing: initial.folders[&key.folder].record.listing_read,
        revision: 0,
        rows: crate::roll_thumbs::review_rows(&initial.folders[&key.folder].record,
            crate::review_peek::review_peek(&files.0)),
    });
    let shown = settled(|| {
        model
            .snapshot()
            .filter(|s| s.review_row(0).is_some_and(|r| r.turns == 1))
            .cloned()
    });
    (model, shown)
}

/// The two producers independently read the same generated local picture. Using source
/// colour directly, applying the pending turn twice, or decoding a differently sized tier
/// changes the exact bytes. The roll service is the reference, including its colour conversion.
#[test]
fn review62_cold_tile_matches_roll_colour_and_pending_turn_pixel_for_pixel() {
    use crate::roll_thumbs::{Demand, ViewRequest};
    use falcon_gpu::{
        roll::Tier,
        roll_pages::{PageSpec, SlotAllocator},
    };
    let files = SampleDirectory::new(1);
    let (_model, shown) = turned_listing(&files);
    let key = shown.order.photos[0];
    let output = (Gamut::DisplayP3, 1);
    // On a fresh visit the review page already knows the turn and the photo view has
    // never invalidated this tile. Both producers must take it from that same listing.
    let changes: kept::Changes = Default::default();
    let shared = drive();
    let mut roll = ThumbService::new(shared.clone(), output.0, output.1);
    roll.changed(&shown, changes.clone());
    let mut slots = SlotAllocator::new(1);
    let tier = Tier::Large;
    // Review's fixed thumbnail stop is the comparison size. Ask the roll for a tile
    // large enough to make that same stop so this row checks colour and turns.
    let reference_size = [tier.side(); 2];
    roll.request_pictures(
        &shown,
        &mut slots,
        ViewRequest {
            visible: 0..1,
            device_size: reference_size,
            pages: PageSpec {
                tier,
                side: tier.side(),
                layers: 1,
                budget_bytes: 1 << 20,
            },
            output: output.0,
            colour_key: output.1,
        },
        &[Demand {
            key,
            rank: 0,
            visible: true,
            size: reference_size,
            tier,
        }],
    );
    let reference = settled(|| {
        let mut frame = None;
        roll.drain(&slots, |r| {
            if r.state == State::Sharp {
                frame = r.frame;
            }
        });
        frame
    });
    let mut panel = PanelPictures::new(shared, store(), Default::default(), Arc::new(|| {}));
    let targets = rows(&shown, [0]);
    let pixels = settled(|| {
        pixels_of(&panel.tiles(&shown, &targets, TILE, output, &changes)[0])
            .filter(|p| p.width().max(p.height()) == reference.w.max(reference.h))
    });
    assert_eq!(
        (pixels.width(), pixels.height()),
        (reference.w, reference.h)
    );
    assert!(pixels.height() > pixels.width());
    assert!(
        pixels.as_bytes() == reference.rgba,
        "panel and roll display bytes differ"
    );
}

#[test]
fn turns59_library_undo_and_photo_view_reach_the_roll_key_and_review_row() {
    use crate::{folder_table::FolderTable, identity::{LiveList, ShotIndex}, review_store::ReviewStore};
    use crate::library_saving::rotations::{self, Action};
    use std::{cell::{Cell, RefCell}, rc::Rc};

    let files = SampleDirectory::new(1);
    let (mut model, shown) = turned_listing(&files);
    let key = shown.order.photos[0];
    let check = |snapshot: &Arc<RollSnapshot>, expected: u8| {
        let request = kept::Key::new(snapshot, key, falcon_gpu::roll::Tier::Large,
            TILE, OUTPUT.0, OUTPUT.1, &Default::default());
        assert_eq!(request.change.turns, u32::from(expected));
        assert_eq!(snapshot.review_row(0).unwrap().turns, expected);
    };
    check(&shown, 1);
    let folders = Rc::new(FolderTable::new());
    let ids = Arc::new(ShotIndex::first(0));
    let store = Rc::new(ReviewStore::new(folders.clone()));
    store.install(ids.clone(), vec![], vec![]);
    let list = Arc::new(Mutex::new(LiveList::new(Arc::new(vec![]), ids)));
    let seq = Rc::new(Cell::new(0));
    let history = Rc::new(RefCell::new(Default::default()));
    let sessions = crate::library_persistence::bind(Default::default(), folders, list, store, Rc::new(|| {}));
    rotations::generated_checkpoint_root(&mut sessions.borrow_mut(), files.0.join("checkpoints"));
    crate::library_marks::bind(&seq, &history);
    let selection = shown.file_photos().next().unwrap().for_mark();
    assert_eq!(crate::library_marks::turn(&selection, 1, false).unwrap().turned.len(), 1);
    let published = |model: &mut RollModel, value| settled(|| model.snapshot()
        .filter(|s| s.pending_turn(key) == Some(value)).cloned());
    let turned = published(&mut model, 2);
    check(&turned, 2);
    let owner = turned.folders[&key.folder].record.folder;
    assert!(crate::library_marks::step(true, &turned, &|f| (f == owner).then_some(key.folder)).is_ok());
    let undone = published(&mut model, 1);
    check(&undone, 1);

    let run = |model: &RollModel, shown: &Arc<RollSnapshot>, action| {
        let plan = rotations::prepare(&sessions.borrow(), model.file_scope(shown)).unwrap()
            .recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(plan.folders().map(|(_, n)| n.photos).sum::<usize>(), 1);
        let mut job = plan.run(&sessions, action, Arc::default()).unwrap();
        let result = settled(|| job.poll());
        assert_eq!(result.completed.len(), 1);
        assert!(result.writer_confirmed && result.save_failures.is_empty());
    };
    run(&model, &undone, Action::Apply { download_counted: false });
    let applied = published(&mut model, 0);
    check(&applied, 0);
    let turn_again = |snapshot: &Arc<RollSnapshot>| {
        let selection = snapshot.file_photos().next().unwrap().for_mark();
        assert_eq!(crate::library_marks::turn(&selection, 1, false).unwrap().turned.len(), 1);
    };
    turn_again(&applied);
    let turned = published(&mut model, 1);
    check(&turned, 1);
    run(&model, &turned, Action::Discard);
    let discarded = published(&mut model, 0);
    check(&discarded, 0);
    turn_again(&discarded);
    let before_photo = published(&mut model, 1);

    // The photo-view change patches the shown and model-held index before the worker replies.
    let node = &before_photo.folders[&key.folder];
    let listing = node.record.listing_read;
    let photos = node.record.shots(&node.path);
    let rot = crate::support::RotState::new(true);
    rot.load_rotations(&[(photos[0].name.clone(), 1)].into(), &photos);
    let (_, value) = rot.rotate(&rot.key(&photos[0].name), 0, -1);
    let mut local = Some(before_photo);
    model.local_review(&mut local, key.folder, listing, crate::roll_model::REVIEW_TURNS, vec![(key.row, value << 5)]);
    check(local.as_ref().unwrap(), 0);
    check(&published(&mut model, 0), 0);
}

struct SampleDirectory(PathBuf);
impl SampleDirectory {
    fn new(total: usize) -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("falcon-review62-{}-{stamp}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let fixture = Self(dir);
        let (w, h) = (1152_u16, 768_u16);
        let rgb: Vec<u8> = (0..h)
            .flat_map(|y| {
                (0..w).flat_map(move |x| [(x / 5) as u8, (y / 3) as u8, ((x ^ y) / 4) as u8])
            })
            .collect();
        let mut bytes = Vec::new();
        jpeg_encoder::Encoder::new(&mut bytes, 88)
            .encode(&rgb, w, h, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        for n in 0..total {
            std::fs::write(fixture.0.join(n.to_string()).with_extension("jpg"), &bytes).unwrap();
        }
        fixture
    }
}
impl Drop for SampleDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn median_time(us: &mut [u128]) -> u128 {
    us.sort_unstable();
    us[us.len() / 2]
}

#[path = "roll_panel_measurements.rs"]
mod measurements;
#[path = "roll_panel_hover_tests.rs"]
mod hover;

/// A blocked physical drive cannot delay pixels the roll has already retained.
/// Moving the RAM lookup inside a drive job prevents this request from completing.
#[test]
fn review62_warm_tile_is_available_while_the_drive_is_blocked() {
    use crate::read_scheduler::{ReadClass, ReadScheduler};
    use falcon_decode::roll_thumb::packed::Packed;
    use falcon_gpu::roll::Tier;
    let shared = drive();
    let (release, waiting) = std::sync::mpsc::channel();
    let waiting = Mutex::new(waiting);
    let (entered, started) = std::sync::mpsc::channel();
    let (done, _rx) = std::sync::mpsc::channel();
    let blocker = ReadScheduler::on(
        shared.clone(),
        move |_: &u8| {
            entered.send(()).unwrap();
            let _ = waiting
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10));
        },
        |_| false,
        done,
    );
    blocker.submit(1, ReadClass::Clicked, 0, 0, vec![]);
    started.recv_timeout(Duration::from_secs(5)).unwrap();

    let shown = listing(Path::new("62"), &[8]);
    let targets = rows(&shown, [0]);
    let storage = store();
    let key = kept::Key::new(
        &shown,
        targets[0].photo().key(),
        Tier::Medium,
        TILE,
        OUTPUT.0,
        OUTPUT.1,
        &Default::default(),
    );
    let local = flat([41, 72, 19, 255], 24, 16);
    storage.lock().unwrap().insert(
        key,
        State::Sharp,
        kept::Image::from(Packed::new(&local)),
        true,
        None,
        None,
    );
    let mut panel = PanelPictures::with_reader(
        shared,
        storage,
        Arc::new(|| {}),
        Arc::new(|_| false),
        Arc::new(|_, _, _, _, _| panic!("warm tile reached the file reader")),
    );
    let deadline = Instant::now() + Duration::from_secs(2);
    let image = loop {
        let image = pixels_of(&tile_states(&mut panel, &shown, &targets)[0]);
        if image.is_some() || Instant::now() >= deadline {
            break image;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let _ = release.send(());
    assert!(
        image.is_some_and(|image| image.as_bytes() == local.rgba),
        "retained pixels waited for the drive"
    );
}

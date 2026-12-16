use super::{config, first_finished_snapshot};
use crate::{
    file_queue::FileQueue,
    head_service::PhotoKey,
    library_files::{self, FileActions, PicksDestination, SubmitError},
    roll_layout::CellSize,
    roll_model::{Command, RollModel, RollSnapshot},
    support::{CopyContent, PICKS_SUBFOLDER},
};
use falcon_decode::walk::DiskLister;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

struct Generated(PathBuf);

impl Generated {
    fn new() -> Self {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "falcon-publication-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let tree = Self(root);
        for folder in 0..=3 {
            let dir = tree.dir(folder);
            if folder != 0 {
                fs::create_dir(&dir).unwrap();
            }
            let count = match folder {
                0 => 1,
                1 => 0,
                _ => 3,
            };
            for row in 0..count {
                let file = fs::File::create(tree.photo(folder, row)).unwrap();
                let mut png = png::Encoder::new(file, 1, 1);
                png.set_color(png::ColorType::Rgb);
                png.write_header()
                    .unwrap()
                    .write_image_data(&[folder, row, 42])
                    .unwrap();
            }
        }
        tree
    }

    fn dir(&self, folder: u8) -> PathBuf {
        if folder == 0 {
            self.0.clone()
        } else {
            self.0.join(folder.to_string())
        }
    }

    fn photo(&self, folder: u8, row: u8) -> PathBuf {
        self.dir(folder).join(row.to_string()).with_extension("png")
    }
}

impl Drop for Generated {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn walk(dir: &Path) -> (RollModel, Arc<RollSnapshot>) {
    let mut model = RollModel::start(
        Arc::new(DiskLister),
        dir.to_owned(),
        config(),
        640.0,
        CellSize::MEDIUM,
    )
    .unwrap();
    let snapshot = first_finished_snapshot(&mut model);
    (model, snapshot)
}

fn path_at(snapshot: &RollSnapshot, key: PhotoKey) -> PathBuf {
    let node = &snapshot.folders[&key.folder];
    node.record.shot(&node.path, key.row as usize).jpg.unwrap()
}

fn key_at(snapshot: &RollSnapshot, path: &Path) -> PhotoKey {
    snapshot
        .order
        .photos
        .iter()
        .copied()
        .find(|&k| path_at(snapshot, k) == path)
        .unwrap()
}

fn actions() -> std::rc::Rc<FileActions> {
    library_files::install(
        FileQueue::new(),
        Default::default(),
        Default::default(),
        Default::default(),
        Default::default(),
        std::rc::Rc::new(|_, _| {}),
    )
}

#[derive(Clone, Copy)]
enum Shift {
    Row,
    Folder,
}

#[derive(Clone, Copy)]
enum Action {
    Copy,
    Move,
    DeleteCount,
}

fn shifted(shift: Shift, action: Action) {
    let tree = Generated::new();
    let (mut model, first) = walk(&tree.0);
    let unaffected = tree.photo(0, 0);
    let selected = tree.photo(2, 1);
    let keys = [key_at(&first, &unaffected), key_at(&first, &selected)];
    let changed_folder = keys[1].folder;
    let capture = || {
        model.file_selection(
            &first,
            first.file_photos().filter(|p| keys.contains(&p.key())),
        )
    };
    let selection = capture();
    let actions = actions();
    let plan = if matches!(action, Action::DeleteCount) {
        let plan = actions
            .prepare_delete(capture())
            .unwrap()
            .recv_timeout(Duration::from_secs(30))
            .unwrap();
        assert!(plan.applies_to(&first));
        assert_eq!(
            plan.folders
                .values()
                .map(|n| n.bin.photos + n.for_good.photos)
                .sum::<usize>(),
            2
        );
        Some(plan)
    } else {
        None
    };
    let (live, wrong) = match shift {
        Shift::Row => {
            fs::remove_file(tree.photo(2, 0)).unwrap();
            // Read that directory from disk, then install just its new record on the original worker.
            let (_reader, reread) = walk(&tree.dir(2));
            let mut node = first.folders[&changed_folder].clone();
            node.record = reread.folders[&0].record.clone();
            node.number_plan = reread.folders[&0].number_plan.clone();
            model.send(Command::Install(node));
            model
                .share_order()
                .recv_timeout(Duration::from_secs(30))
                .unwrap();
            let second = model.snapshot().unwrap().clone();
            assert!(Arc::ptr_eq(
                &first.folders[&0].record,
                &second.folders[&0].record
            ));
            (second, tree.photo(2, 2))
        }
        Shift::Folder => {
            fs::remove_dir(tree.dir(1)).unwrap();
            let (new_model, second) = walk(&tree.0);
            model = new_model;
            assert_ne!(key_at(&second, &selected).folder, changed_folder);
            (second, tree.photo(3, 1))
        }
    };
    assert!(path_at(&live, keys[0]) == unaffected);
    assert!(path_at(&live, keys[1]) == wrong);
    if let Some(plan) = plan {
        assert!(!plan.applies_to(&live));
    }
    let originals = [&unaffected, &selected, &wrong].map(|path| (path, fs::read(path).unwrap()));
    let submission = match action {
        Action::Copy => {
            actions.copy_picks(selection, PicksDestination::EachFolder, CopyContent::Both)
        }
        Action::Move => actions.move_rejected(selection),
        Action::DeleteCount => actions.prepare_delete(selection).map(|rx| {
            let plan = rx.recv_timeout(Duration::from_secs(30)).unwrap();
            assert_eq!(
                plan.folders
                    .values()
                    .map(|n| n.bin.photos + n.for_good.photos)
                    .sum::<usize>(),
                0,
                "stale delete count"
            );
        }),
    };
    if submission.is_ok() && !matches!(action, Action::DeleteCount) {
        let completed = wait_transfer(&actions);
        assert_eq!(completed, 0, "files transferred from stale selection");
    }
    assert_eq!(
        submission,
        Err(SubmitError::ListChanged {
            selected: keys.len()
        })
    );
    for (path, bytes) in originals {
        assert!(fs::read(path).is_ok_and(|current| current == bytes));
        assert!(!path.parent().unwrap().join(PICKS_SUBFOLDER).exists());
    }
    drop(model);
}

fn wait_transfer(actions: &FileActions) -> usize {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(done) = actions.take_result() {
            return done.folders.values().map(|f| f.completed).sum();
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn row_shift_refuses_copy() {
    shifted(Shift::Row, Action::Copy);
}
#[test]
fn row_shift_refuses_move() {
    shifted(Shift::Row, Action::Move);
}
#[test]
fn row_shift_refuses_delete_count() {
    shifted(Shift::Row, Action::DeleteCount);
}
#[test]
fn folder_shift_refuses_copy() {
    shifted(Shift::Folder, Action::Copy);
}
#[test]
fn folder_shift_refuses_move() {
    shifted(Shift::Folder, Action::Move);
}
#[test]
fn folder_shift_refuses_delete_count() {
    shifted(Shift::Folder, Action::DeleteCount);
}

#[test]
fn undisplayed_sort_refuses_earlier_selection() {
    let tree = Generated::new();
    let (model, first) = walk(&tree.0);
    let selection = model.file_selection(&first, first.file_photos().take(2));
    model.folder_sort((first.folder_sort.0, !first.folder_sort.1));
    let published = model
        .share_order()
        .recv_timeout(Duration::from_secs(30))
        .unwrap();
    assert!(!Arc::ptr_eq(&first.content, &published.content));
    assert!(Arc::ptr_eq(
        &first.folders[&0].record,
        &published.folders[&0].record
    ));
    // The worker has published, while the interface still displays first.
    let result = actions().prepare_delete(selection).map(|_| ());
    assert_eq!(result, Err(SubmitError::ListChanged { selected: 2 }));
}

#[test]
fn mixed_publications_refuse_even_with_unchanged_folder_records() {
    let tree = Generated::new();
    let (mut model, first) = walk(&tree.0);
    let older = first.file_photos().next().unwrap();
    model.folder_sort((first.folder_sort.0, !first.folder_sort.1));
    model
        .share_order()
        .recv_timeout(Duration::from_secs(30))
        .unwrap();
    let live = model.snapshot().unwrap().clone();
    let current = live.file_photos().find(|p| p.key() != older.key()).unwrap();
    for k in [older.key(), current.key()] {
        assert!(Arc::ptr_eq(
            &first.folders[&k.folder].record,
            &live.folders[&k.folder].record
        ));
    }
    let selection = model.file_selection(&live, [older, current]);
    let result = actions().prepare_delete(selection).map(|_| ());
    assert_eq!(result, Err(SubmitError::ListChanged { selected: 2 }));
}

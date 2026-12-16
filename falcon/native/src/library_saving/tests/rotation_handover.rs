use super::*;
use crate::{
    library_open::{self, OpenSession, WindowEvent, WriteAction},
    library_persistence as persistence,
    library_saving::rotations::{self, Action},
    roll_model::{FixturePublications, RollSnapshot},
    support::{RotState, RowView},
};

/// The JPEGs start one quarter turn from upright, with no decoded photo-view base yet.
/// The RAWs start upright and receive their new orientations in their sidecars.
fn generated_shots(node: &Node) -> Vec<Shot> {
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1, 0, 34];
    jpeg.extend_from_slice(b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0");
    jpeg.extend_from_slice(&[6, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xd9]);
    let mut shots = node.record.shots(&node.path);
    for (i, shot) in shots.iter_mut().enumerate() {
        let stem = node.path.join(&shot.name);
        shot.has_jpg = i != 1;
        shot.has_raw = i != 0;
        shot.kind = if shot.has_jpg { falcon_decode::SrcKind::Jpeg } else { falcon_decode::SrcKind::Unsupported };
        shot.jpg = shot.has_jpg.then(|| stem.with_extension("jpg"));
        shot.raw = shot.has_raw.then(|| stem.with_extension("dng"));
        if let Some(path) = &shot.jpg { fs::write(path, &jpeg).unwrap(); }
        if let Some(path) = &shot.raw { fs::write(path, []).unwrap(); }
    }
    shots
}

fn save_photo(table: &FolderTable, shots: &[Shot], store: &ReviewStore) {
    let row = table.row();
    let index = store.index();
    let view = RowView { row: &row, shots, folders: index.folders(),
        ratings: &store.ratings(), marks: &store.marks(), xmp_sync: false };
    support::save_row(SaveReason::Quitting, &view, |dir, bytes| {
        fs::write(support::review_write_target(dir), bytes)
    });
}

fn handback(land_during_job: bool) {
    let tree = Tree::new(&std::env::temp_dir(), &[3, 0]);
    let shots = Arc::new(generated_shots(tree.node(0)));
    let node = Node::saving_fixture(0, tree.dir(0).to_owned(), &shots);
    let shown = Arc::new(RollSnapshot::mark_fixture([(0, node.clone())].into()));
    let publications = FixturePublications::default();

    let table = Rc::new(FolderTable::new());
    let row = table.land_open(node.path.to_str().unwrap(), false);
    let index = Arc::new(ShotIndex::first(shots.len()).owned_by(row.folder));
    let store = Rc::new(ReviewStore::new(table.clone()));
    store.install(index.clone(), vec![0; 3], vec![0; 3]);
    let list = Arc::new(Mutex::new(identity::LiveList::new(shots.clone(), index.clone())));
    let saving = persistence::bind(Rc::new(Cell::new(0)), table.clone(), list.clone(), store.clone(), Rc::new(|| {}));
    saving.borrow_mut().rotation_recovery = Some(tree.root.join("recovery"));
    let rot = Rc::new(RotState::in_table(true, table.clone()));
    persistence::track_photo_turns(&rot);
    let open = Rc::new(RefCell::new(OpenSession::new(Arc::new(|| {}))));
    library_open::bind(&open);

    for (i, shot) in shots.iter().enumerate() {
        rot.rotate(&rot.key(&shot.name), i, 1);
    }
    save_photo(&table, &shots, &store);
    if land_during_job {
        // The parked view is elsewhere when the Library acquires the target folder.
        table.land_open(tree.dir(1).to_str().unwrap(), false);
        rot.clear_indexed();
        let empty = Arc::new(ShotIndex::default());
        list.lock().unwrap().install(Arc::new(Vec::new()), empty.clone());
        store.install(empty, Vec::new(), Vec::new());
    }
    let plan = rotations::prepare(&saving.borrow(), publications.scope(&shown)).unwrap().recv().unwrap();
    let totals = plan.folders().next().unwrap().1;
    assert_eq!((totals.photos, totals.file_patches, totals.sidecars), (3, 2, 2));
    let mut job = plan.run(&saving, Action::Apply { download_counted: false }, Arc::default()).unwrap();
    if land_during_job {
        let (retained, ..) = persistence::landing_review(tree.dir(0)).unwrap();
        assert_eq!(retained.rotations.len(), 3);
        let landed = table.land_open(node.path.to_str().unwrap(), false);
        list.lock().unwrap().install(shots.clone(), index.clone());
        store.install(index.clone(), vec![0; 3], vec![0; 3]);
        persistence::arm_photo(landed, shots.clone(), index.clone(), &store,
            retained.attrs, retained.rotations.clone());
        rot.load_rotations(&retained.rotations, &shots);
    } else {
        // The same backend hand-back used by the return edge. The held job defers it.
        persistence::resume_photo(&row, &shots, &store);
    }
    let held = !library_open::permit(WriteAction::Rotation);
    let notice = library_open::take_events().into_iter().any(|e|
        matches!(e, WindowEvent::WriteHeld { action: WriteAction::Rotation }));
    let until = std::time::Instant::now() + Duration::from_secs(20);
    let result = loop {
        if let Some(done) = job.poll() { break done; }
        assert!(std::time::Instant::now() < until);
        std::thread::yield_now();
    };
    assert_eq!(result.completed.len(), 3);
    assert!(result.writer_confirmed && result.save_failures.is_empty());
    assert!(library_open::permit(WriteAction::Rotation));
    // Exercise the next normal save and the same plans and worker as the one-folder Apply.
    if land_during_job {
        store.edit(index.id_at(0).unwrap(), &|mut review| {
            review.rating = 1;
            review
        }).unwrap();
    }
    persistence::flush(persistence::Flush::Tick, false, tree.dir(0), true, || {
        save_photo(&table, &shots, &store)
    });
    let saved_turns = tree.saved(0).rotations.len();
    for (_, _, plan) in support::rotation_apply_plans(&rot, &shots) {
        assert!(falcon_decode::apply_rotation(&plan).ok);
    }
    let mut jpeg_orientations = Vec::new();
    let mut raw_orientations = Vec::new();
    for shot in shots.iter() {
        if let Some(path) = &shot.jpg {
            let tag = fs::read(path).unwrap()[30];
            jpeg_orientations.push((tag, falcon_decode::sidecar_orientation(path, false)));
        }
        if let Some(path) = &shot.raw {
            raw_orientations.push(falcon_decode::sidecar_orientation(path, true));
        }
    }
    assert_eq!((saved_turns, jpeg_orientations.as_slice(), raw_orientations.as_slice()),
        (0, [(3, None); 2].as_slice(), [Some(6); 2].as_slice()), "ordinary save clears turns and every file turned once");
    assert!(table.row().turns_snapshot().is_empty());
    assert!(!saving.borrow().contains(tree.dir(0)));
    assert!(held && notice, "one-folder rotation commands publish the existing held notice");
}

#[test]
fn finding1_return_to_parked_view_during_apply() { handback(false); }

#[test]
fn finding1_open_folder_during_apply() { handback(true); }

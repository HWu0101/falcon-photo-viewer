//! Member changes and live edits while the same Library walk is still supplying the photo view.
use super::*;
use crate::{file_queue, folder_table::FolderTable, identity::LiveList, library_open, support};
use std::fs;

struct Generated(PathBuf);
impl Generated {
    fn new() -> Self {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("falcon-104-member-{}-{unique}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let jpg = falcon_decode::encode_jpeg_rgb(&[80; 8 * 8 * 3], 8, 8, 90).unwrap();
        for folder in ["a", "later/b"] {
            let dir = root.join(folder);
            fs::create_dir_all(&dir).unwrap();
            for i in 0..2 { fs::write(dir.join(format!("p{i:06}.jpg")), &jpg).unwrap(); }
        }
        Self(root)
    }

    fn tree(&self) -> Arc<Deep> {
        Deep::with(&self.0, 2, &[("", false, &["a", "later"], false),
            ("a", true, &[], false), ("later", false, &["b"], false), ("later/b", true, &[], false)], Some("later/b"))
    }
}
impl Drop for Generated {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

// Replace just the operating system's Recycle Bin with a rename inside this row's generated folder.
impl file_queue::FileIo for Generated {
    fn barrier(&self, _: &Path) {}
    fn recycle(&self, paths: &[PathBuf]) -> file_queue::Recycled {
        assert_eq!(paths, &[self.0.join("a/p000000.jpg")]);
        fs::rename(&paths[0], self.0.join("removed.jpg")).unwrap();
        file_queue::Recycled { files: paths.to_vec(), confirmed: true,
            #[cfg(target_os = "macos")] trash_paths: Vec::new() }
    }
}

/// Falsifier: a revised source admits only its existing ranks and take-in folders.
#[test]
fn delete_on_the_open_photo_keeps_later_folders_and_their_same_named_photos() {
    let generated = Generated::new();
    let root = &generated.0;
    let tree = generated.tree();
    let app = boot(1600.0, 900.0);
    app.set_roll_merge_by_time(false);
    let (view, real, memory) = real_rig(&app, &tree);
    front_page(&app, &memory, root);
    app.invoke_show_all_in_photo_view();
    app_ticks_until(&app, &view, &real, Some(root), "the one-owner window", || real.landings.get() != 0);
    let deleted = real.current.get().unwrap();
    let survivor = real.window.borrow()[1];
    let node = library_open::member(&root.join("a")).unwrap();
    let shots = Arc::new(node.record.shots(&node.path));
    let ids = Arc::new(ShotIndex::first(shots.len()).owned_by(node.record.folder));
    let live = Arc::new(Mutex::new(LiveList::new(shots.clone(), ids.clone())));
    let stash: Rc<RefCell<Option<file_queue::TakeOut>>> = Default::default();
    let captured = stash.clone();
    crate::delete_recover::wire_delete_key(&app, live, Rc::new(|| 0), Rc::new(|| false),
        Default::default(), Rc::new(|| panic!("an empty selection is singular")), stash.clone(),
        Rc::new(move |_, list, at| {
            let shot = list[at].clone();
            captured.replace(Some(file_queue::TakeOut {
                dir: shot.jpg.as_ref().unwrap().parent().unwrap().display().to_string(), gen: 1,
                route: support::DeleteRoute::Bin { asks: false }, name: shot.name.clone(),
                photos: 0, targets: vec![(at, shot)],
            }));
        }));
    app.invoke_delete_key();
    let press = stash.take().expect("the Delete callback took the displayed photo");
    let job = file_queue::press_delete(&Default::default(), &Default::default(), 1, press, &ids, vec![]).unwrap();
    assert!(matches!(file_queue::run_job(job, &generated), file_queue::FileDone::Delete { fail: 0, .. }));
    let scan = library_open::read_member_scan(&node, None, &[], 0, false, falcon_decode::scan_folder_with_metadata).unwrap();
    assert_eq!(scan.shots.len(), 1);
    assert_eq!(scan.shots[0].name, "p000001");
    let kept = Arc::new(scan.shots);
    let kept_ids = Arc::new(ShotIndex::next(&mut Default::default(), (&shots, &ids), &kept).owned_by(node.record.folder));
    real.current.set(Some(survivor));
    real.window.replace(vec![survivor]);
    library_open::install_context(true, kept.clone(), kept_ids.clone());
    library_open::ordinary_landed(scan.dir, kept, kept_ids, 0, scan.stamps.unwrap(), scan.member_listing);
    app_ticks_until(&app, &view, &real, Some(root), "the accepted member reread", || real.total() == 1);
    tree.open();
    app_ticks_until(&app, &view, &real, Some(root), "the final walk in the engine", || {
        library_open::held_list().is_some_and(|s| s.progress == Progress::Finished) || !roll_open::pending()
    });
    assert_eq!(real.total(), 3, "the member and both late photos survive");
    assert_eq!(real.current.get(), Some(survivor));
    let final_list = latest(&view).unwrap();
    let places: Vec<_> = real.window.borrow().iter().map(|k| place(&final_list, *k)).collect();
    assert_eq!(places, [("a".into(),1),("b".into(),0),("b".into(),1)]);
    assert!(real.opening.borrow().position(deleted).is_none());
}

struct EditedWindow {
    folders: Rc<FolderTable>,
    review: Rc<crate::review_store::ReviewStore>,
    rot: Rc<crate::RotState>,
    live: LiveList,
    selected: support::SelectSet,
}
impl EditedWindow {
    fn new() -> Self {
        let folders = Rc::new(FolderTable::new());
        Self { review: Rc::new(crate::review_store::ReviewStore::new(folders.clone())),
            rot: Rc::new(crate::RotState::in_table(true, folders.clone())), folders,
            live: LiveList::new(Default::default(), Default::default()), selected: Default::default() }
    }

    fn land(&mut self, ready: library_open::ReadyWindow, real: &Real) -> usize {
        let mut done = ready.into_scan();
        let mut context = done.library.take().unwrap();
        let (old, old_ids) = self.live.snapshot();
        let selected = self.selected.keys_in(&old, &old_ids.folders());
        let row = library_open::stage_rows(&mut context, &mut done, &self.folders, &old, &old_ids,
            &self.review.ratings(), &self.review.marks());
        let landing = self.folders.land_list((&old, &old_ids), &done.shots, &context.prepared.owners);
        let list = Arc::new(done.shots);
        library_open::install_rows(&mut context, &self.folders);
        self.folders.prepare_window(&context.prepared.owners);
        self.folders.open(&row);
        self.selected.restore_keys_in(&selected, &list, &landing.index.folders());
        self.live.install(list.clone(), landing.index.clone());
        self.review.install(landing.index.clone(), done.ratings, done.marks);
        let _ = self.rot.on_folder_swap(&done.rotations, &list);
        self.rot.load_window_rotations(&list, &landing.index);
        assert!(real.opening.borrow_mut().accepted(&context, &landing.index));
        library_open::install_context(true, list, landing.index);
        real.current.set(Some(context.prepared.keys[done.start]));
        real.window.replace(context.prepared.keys.clone());
        done.start
    }
}

/// The UI may accept a prepared order after an edit. The two same-named photos keep distinct review data.
#[test]
fn an_open_photos_stars_turn_and_selection_survive_its_joining_window() {
    let generated = Generated::new();
    let root = &generated.0;
    let tree = generated.tree();
    let app = boot(1600.0, 900.0);
    let (view, real, memory) = real_rig(&app, &tree);
    app.set_roll_merge_by_time(false);
    let mut window = EditedWindow::new();
    front_page(&app, &memory, root);
    app.invoke_show_all_in_photo_view();
    let take_ready = || {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            tick(&app, &view, Some(root));
            let mut opening = real.opening.borrow_mut();
            if let Some(key) = real.current.get() { view.borrow_mut().follow_parked_order(&app, &mut opening, key); }
            if let Some(ready) = opening.poll(real.current.get()) { break ready; }
            assert!(Instant::now() < until, "a replacement window reaches its new neighbours");
            std::thread::yield_now();
        }
    };
    let first = take_ready();
    let ticket = first.ticket;
    let index = window.land(first, &real);
    roll_open::landed(&app.as_weak(), ticket);
    let key = real.current.get().unwrap();
    assert_eq!(window.live[index].jpg.as_deref(), Some(root.join("a/p000000.jpg").as_path()));
    let id = window.review.id_at(index).unwrap();
    tree.open();
    let second = take_ready(); // the worker already read state before the person edits
    let cmds = crate::review_store::ReviewCommands::new(window.review.clone(), Default::default(),
        Default::default(), Default::default());
    app.on_set_rating(move |n| { assert!(cmds.set_rating(id, n).unwrap().changed); });
    let rot = window.rot.clone();
    let name = window.live[index].name.clone();
    app.on_rotate_shot(move |at, dir| {
        assert_eq!(at, -1);
        rot.rotate(&rot.key(&name), index, dir);
    });
    app.invoke_set_rating(4);
    app.invoke_rotate_shot(-1, 1);
    window.selected.toggle(index);
    let (one, ids) = window.live.snapshot();
    let row = window.folders.row();
    let save = support::save_row(support::SaveReason::Rescue, &support::RowView { row: &row, shots: &one,
        folders: ids.folders(), ratings: &window.review.ratings(), marks: &window.review.marks(), xmp_sync: false },
        |dir, bytes| fs::write(dir.join(support::SELECTION_FILE), bytes));
    assert_eq!(save, support::RowSaved::Written);
    let at = window.land(second, &real);
    assert_eq!(real.current.get(), Some(key));
    assert_eq!(window.review.id_at(at), Some(id));
    let other = window.live.iter().position(|s| s.jpg.as_deref() == Some(root.join("later/b/p000000.jpg").as_path())).unwrap();
    assert_eq!((window.review.rating_at(at), window.rot.delta_of(at), window.selected.contains(at)), (4, 1, true));
    assert_eq!((window.review.rating_at(other), window.rot.delta_of(other), window.selected.contains(other)), (0, 0, false));
    for (folder, expected) in [("a", (4, 1)), ("later/b", (0, 0))] {
        let node = library_open::member(&root.join(folder)).unwrap();
        let reopened = library_open::read_member_scan(&node, None, &[], 0, false, falcon_decode::scan_folder_with_metadata).unwrap();
        assert_eq!((reopened.ratings[0], reopened.rotations.get("p000000").copied().unwrap_or(0)), expected);
    }
}


//! The handoff between the real folder landing and the Library's drawing and gesture state.

use super::*;
use falcon_decode::{walk::{Lister, RootFacts}, SubDir, WalkListing};

struct GeneratedTree {
    root: PathBuf,
    omit_first: Arc<AtomicBool>,
}

impl Lister for GeneratedTree {
    fn root(&self, _: &Path) -> RootFacts { RootFacts::default() }

    fn list(&self, path: &Path, _: &[&str], _: &(dyn Fn() -> bool + Sync)) -> std::io::Result<WalkListing> {
        let mut scan = falcon_decode::scan_folder_with_metadata(path)?;
        let subdirs = if path == self.root {
            if self.omit_first.load(Ordering::Relaxed) { scan.shots.remove(0); }
            vec![SubDir { name: "child".into(), link: false, attrs: 0, st_flags: 0, dev: None }]
        } else { Vec::new() };
        Ok(WalkListing { scan, subdirs, markers: vec![false] })
    }
}

fn setup(tag: &str) -> (Rig, PathBuf) {
    let (rig, dir, _) = setup_with_omission(tag);
    (rig, dir)
}

fn setup_with_omission(tag: &str) -> (Rig, PathBuf, Arc<AtomicBool>) {
    let dir = generated_folder_for(tag, 12);
    let child = dir.join("child");
    std::fs::create_dir_all(&child).unwrap();
    for i in 0..18 {
        std::fs::write(child.join(format!("IMG_{i:05}.jpg")), [1u8; 32]).unwrap();
    }
    let omit_first = Arc::new(AtomicBool::new(false));
    let tree = Arc::new(GeneratedTree { root: dir.clone(), omit_first: omit_first.clone() });
    let rig = Rig::with_roll(|app, roll| {
        crate::test_rig::folder(app, 12);
        *roll = roll_view::RollView::with(app, Box::new(move |root, width, size| {
            crate::roll_model::RollModel::start(tree.clone(), root, crate::roll_view::app_walk_config(), width, size)
        }), None);
    });
    (rig.actions.apply_scan)(open_scan(&dir, 1));
    (rig, dir, omit_first)
}

fn frame(rig: &Rig, dir: &Path) {
    rig.roll.borrow_mut().frame(&rig.app, Some(dir));
    crate::test_rig::flush_tree();
}

fn show_library(rig: &Rig, dir: &Path) -> Arc<crate::roll_model::RollSnapshot> {
    show_library_count(rig, dir, 30)
}

fn show_library_count(rig: &Rig, dir: &Path, count: usize) -> Arc<crate::roll_model::RollSnapshot> {
    rig.app.set_library_view(true);
    crate::test_rig::flush_tree();
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        frame(rig, dir);
        if let Some(snapshot) = rig.roll.borrow().list().filter(|s| {
            s.progress == crate::roll_model::Progress::Finished && s.order.photos.len() == count
        }) {
            return snapshot;
        }
        assert!(Instant::now() < end, "the generated roll did not arrive");
        std::thread::yield_now();
    }
}

fn show_photo(rig: &Rig, dir: &Path) {
    rig.app.set_library_view(false);
    frame(rig, dir);
}

fn chosen(rig: &Rig, snapshot: &crate::roll_model::RollSnapshot) -> Vec<crate::head_service::PhotoKey> {
    let roll = rig.roll.borrow();
    let choice = roll.choice().unwrap();
    snapshot.order.photos.iter().copied().filter(|&key| choice.contains(snapshot, key)).collect()
}

fn root_keys(snapshot: &crate::roll_model::RollSnapshot) -> Vec<crate::head_service::PhotoKey> {
    snapshot.order.photos.iter().copied().filter(|k| snapshot.folders[&k.folder].parent.is_none()).collect()
}

fn choose(rig: &Rig, s: &Arc<crate::roll_model::RollSnapshot>, key: crate::head_service::PhotoKey) {
    rig.roll.borrow_mut().choose_at(&rig.app, s, s.item_for(key).unwrap(), true, false);
}

#[test]
fn photo_choice_draws_the_library_rim_and_survives_the_return() {
    let (rig, dir) = setup("one_selection_photo_rim");
    rig.select.select_set.borrow_mut().toggle(0);
    let snapshot = show_library(&rig, &dir);
    assert_eq!(chosen(&rig, &snapshot), [root_keys(&snapshot)[0]], "the Library rim on the same photo");
    show_photo(&rig, &dir);
    assert_eq!(rig.select.select_set.borrow().indices_sorted(), [0]);
}

#[test]
fn library_choice_reaches_photo_view_and_uses_the_folder_as_part_of_identity() {
    let (rig, dir) = setup("one_selection_duplicate");
    let snapshot = show_library(&rig, &dir);
    let root = root_keys(&snapshot)[0];
    let child = snapshot.order.photos.iter().copied().find(|key| key.folder != root.folder && key.row == root.row).unwrap();
    choose(&rig, &snapshot, child);
    show_photo(&rig, &dir);
    assert!(rig.select.select_set.borrow().is_empty(), "the other folder's same name is distinct");
    let snapshot = show_library(&rig, &dir);
    choose(&rig, &snapshot, root);
    show_photo(&rig, &dir);
    assert_eq!(rig.select.select_set.borrow().indices_sorted(), [0], "the root photo is chosen");
}

#[test]
fn a_photo_action_reaches_twelve_and_keeps_the_other_eighteen_chosen() {
    let (rig, dir) = setup("one_selection_scope");
    let snapshot = show_library(&rig, &dir);
    rig.roll.borrow_mut().choose_all(&rig.app);
    assert_eq!(chosen(&rig, &snapshot).len(), 30);
    show_photo(&rig, &dir);
    let targets = support::bulk_targets(&rig.select.select_set.borrow());
    assert_eq!(targets, (0..12).collect::<Vec<_>>(), "bulk actions receive exactly the open folder's photos");
    for &i in &targets {
        let id = rig.review.id_at(i).unwrap();
        rig.review.edit(id, &|before| review_store::Review { rating: 5, ..before }).unwrap();
    }
    assert_eq!(rig.review.ratings().iter().filter(|&&stars| stars == 5).count(), 12);
    let snapshot = show_library(&rig, &dir);
    assert_eq!(chosen(&rig, &snapshot).len(), 30);
    show_photo(&rig, &dir);
    // The optimistic list a Photo delete lands. The Library still has its older snapshot.
    let old = rig.list();
    let remove = targets.iter().map(|&i| (i, old[i].clone())).collect::<Vec<_>>();
    let row = rig.folders.row();
    let after = support::take_out_scan(&old, &remove, dir.clone(), row.listing_stamps.borrow().as_ref(),
        row.attrs.borrow().clone(), row.had_file.get(), None,
        support::AppliedScan { sort: (support::SortMethod::Name, false), review_load: row.review_load.get() });
    (rig.actions.apply_scan)(after);
    assert!(rig.select.select_set.borrow().is_empty());
    let snapshot = show_library(&rig, &dir);
    let roots = root_keys(&snapshot);
    let remaining = chosen(&rig, &snapshot);
    assert_eq!(remaining.len(), 18);
    assert!(remaining.iter().all(|key| !roots.contains(key)));
}

#[test]
fn a_library_tile_landing_keeps_the_photos_chosen() {
    let (rig, dir) = setup("one_selection_tile");
    let snapshot = show_library(&rig, &dir);
    let key = root_keys(&snapshot)[0];
    choose(&rig, &snapshot, key);
    let mut open = rig.library_opening.borrow_mut();
    *open = library_open::OpenSession::for_counter_test();
    open.open_at_rank(snapshot.clone(), snapshot.order.ranks[&key]).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    let ready = loop {
        if let Some(ready) = open.poll_with_hold(None, false) { break ready; }
        assert!(Instant::now() < end, "the tile did not land");
        std::thread::yield_now();
    };
    drop(open);
    (rig.actions.apply_scan)(ready.into_scan());
    assert_eq!(rig.select.select_set.borrow().indices_sorted(), [*rig.current.borrow()], "the opened photo stays chosen");
}

#[test]
fn clears_restores_and_replacements_cross_the_view_boundary() {
    let (rig, dir) = setup("one_selection_gestures");
    let snapshot = show_library(&rig, &dir);
    rig.roll.borrow_mut().choose_all(&rig.app);
    rig.roll.borrow_mut().choose_none(&rig.app);
    assert!(chosen(&rig, &snapshot).is_empty());
    assert!(rig.select.select_set.borrow().is_empty());
    assert!(roll_view::choice::restore_pill(&rig.app, &rig.roll));
    assert_eq!(chosen(&rig, &snapshot).len(), 30);
    show_photo(&rig, &dir);
    let (count, restore) = rig.select.clear_working_selection().expect("the photo view clears the selection");
    assert_eq!(count, 30);
    let snapshot = show_library(&rig, &dir);
    assert!(chosen(&rig, &snapshot).is_empty(), "a clear also removes the off-list photos");
    show_photo(&rig, &dir);
    assert_eq!(rig.select.restore_working_selection(restore), 30);
    let snapshot = show_library(&rig, &dir);
    assert_eq!(chosen(&rig, &snapshot).len(), 30, "Restore brings back the whole selection");
    show_photo(&rig, &dir);
    rig.select.select_set.borrow_mut().select_all(&[0, 1]);
    let snapshot = show_library(&rig, &dir);
    assert_eq!(chosen(&rig, &snapshot), root_keys(&snapshot)[..2]);
    let child = snapshot.order.photos.iter().copied().find(|k| !root_keys(&snapshot).contains(k)).unwrap();
    choose(&rig, &snapshot, child);
    assert_eq!(chosen(&rig, &snapshot).len(), 3, "adding in the Library keeps the Photo choices");
    rig.roll.borrow_mut().choose_at(&rig.app, &snapshot, snapshot.item_for(child).unwrap(), false, true);
    show_photo(&rig, &dir);
    assert!(rig.select.select_set.borrow().is_empty(), "a Library Shift range replaces the Photo choices");
    let snapshot = show_library(&rig, &dir);
    assert_eq!(chosen(&rig, &snapshot), [child]);
    let roots = root_keys(&snapshot);
    for key in snapshot.order.photos.iter().copied().filter(|key| *key != child && !roots.contains(key)).take(2) {
        choose(&rig, &snapshot, key);
    }
    show_photo(&rig, &dir);
    assert!(rig.select.select_set.borrow().is_empty());
    let (count, restore) = rig.select.clear_working_selection().expect("Ctrl+D clears even with no local choices");
    assert_eq!(count, 3);
    assert_eq!(rig.select.restore_working_selection(restore), 3);
    let snapshot = show_library(&rig, &dir);
    assert_eq!(chosen(&rig, &snapshot).len(), 3);
    rig.roll.borrow_mut().choose_all(&rig.app);
    show_photo(&rig, &dir);
    assert_eq!(rig.select.select_set.borrow().len(), 12, "a Library replacement reaches Photo view");
}

#[test]
fn a_completed_library_rewalk_drops_only_the_removed_photo() {
    let (rig, dir, omit) = setup_with_omission("one_selection_rewalk");
    show_library(&rig, &dir);
    rig.roll.borrow_mut().choose_all(&rig.app);
    omit.store(true, Ordering::Relaxed);
    rig.roll.borrow_mut().walk_again(&rig.app);
    let snapshot = show_library_count(&rig, &dir, 29);
    assert_eq!(chosen(&rig, &snapshot).len(), 29);
    omit.store(false, Ordering::Relaxed);
    rig.roll.borrow_mut().walk_again(&rig.app);
    let snapshot = show_library(&rig, &dir);
    assert_eq!(chosen(&rig, &snapshot).len(), 29, "a returned photo is no longer selected after its removal");
}

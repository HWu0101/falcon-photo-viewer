use super::*;
use crate::{
    folder_facts::FolderFacts,
    folder_tree::Feeder,
    review_pin,
    roll_layout::CellSize,
    roll_model::{Progress, RollModel},
};
use falcon_decode::{
    dir_class::Platform,
    walk::{DiskLister, WalkConfig, WalkLimits},
};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

struct Fixture {
    open: OpenSession,
    tree: Feeder,
    dir: PathBuf,
    index: Arc<ShotIndex>,
    folders: crate::folder_table::FolderTable,
    shots: Vec<Shot>,
    ratings: Vec<i32>,
    marks: Vec<u8>,
    selection: crate::support::SelectSet,
    keys: Vec<PhotoKey>,
    at: usize,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).unwrap();
    }
}

impl Fixture {
    fn new(layer: MergeLayer) -> Self {
        Self::from_cut(layer, Cut::Folder)
    }

    fn from_cut(layer: MergeLayer, cut: Cut) -> Self {
        Self::with_files(layer, cut, &[
            ("Day2/A2", "c"), ("Day2/B/sub", "c"), ("Day2/B/sub/child", "b"),
            ("Day2/C10", "a"), ("Day10", "second"),
        ])
    }

    fn at_root() -> Self {
        Self::with_files(MergeLayer::default(), Cut::Folder, &[
            ("Day2/A2", "a"), ("Day2/B", "b1"), ("Day2/B", "b2"), ("Day2/C10", "c"), ("Day10", "d"),
        ])
    }

    fn with_files(layer: MergeLayer, cut: Cut, files: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "falcon-reveal-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let base = dir.join("Day2/B");
        for &(folder, name) in files {
            fs::create_dir_all(dir.join(folder)).unwrap();
            let file = fs::File::create(dir.join(folder).join(format!("{name}.jpg"))).unwrap();
            // Distinct, repeatable timestamps for the interleaved Timeline row.
            let stamp = Duration::from_secs(1_700_000_000 + u64::from(name.as_bytes()[0]));
            file.set_modified(std::time::UNIX_EPOCH + stamp).unwrap();
        }
        fs::create_dir_all(dir.join("Day2/A2")).unwrap();
        fs::write(dir.join("Day2/A2").join(support::SELECTION_FILE), br#"{"photos":{"c":{"rating":2}}}"#)
            .unwrap();
        let mut roll = RollModel::start(
            Arc::new(DiskLister),
            base.clone(),
            WalkConfig {
                limits: WalkLimits::default(),
                platform: Platform::HERE,
                home: None,
                own_names: Vec::new(),
                export_manifest: "falcon_export.json".into(),
            },
            960.0,
            CellSize::MEDIUM,
        )
        .unwrap();
        roll.cut(cut);
        roll.merge_layer(layer);
        roll.timeline_sort((support::SortMethod::Modified, false));
        roll.folder_sort((support::SortMethod::Name, false));
        let total = files.iter().filter(|(p, _)| Path::new(p).starts_with("Day2/B")).count();
        let timeout = Instant::now() + Duration::from_secs(15);
        let snapshot = loop {
            roll.install_ready(16);
            if let Some(s) = roll
                .snapshot()
                .filter(|s| s.cut == cut && s.merge_layer == layer && s.progress == Progress::Finished && s.order.photos.len() == total)
            {
                break s.clone();
            }
            assert!(Instant::now() < timeout);
            std::thread::yield_now();
        };
        let facts = FolderFacts::for_test();
        let tree = Feeder::open(&facts, dir.join("Day2"), base.join("sub"));
        let mut open = OpenSession::new(Arc::new(|| {}));
        open.prefer_order(layer);
        open.open_at_rank(snapshot, 1).unwrap();
        let mut f = Self {
            open,
            tree,
            dir,
            index: Arc::default(),
            keys: Vec::new(),
            at: 0,
            folders: crate::folder_table::FolderTable::new(),
            shots: Vec::new(),
            ratings: Vec::new(),
            marks: Vec::new(),
            selection: Default::default(),
        };
        f.settle(None);
        f
    }

    fn settle(&mut self, current: Option<PhotoKey>) {
        let timeout = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(ready) = self.open.poll(current) {
                self.land(ready);
                return;
            }
            assert!(Instant::now() < timeout, "grown window did not arrive");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn land(&mut self, ready: ReadyWindow) {
        let selected = self.selection.keys_in(&self.shots, &self.index.folders());
        let mut done = ready.into_scan();
        let mut ready = done.library.take().unwrap();
        let row = stage_rows(
            &mut ready,
            &mut done,
            &self.folders,
            &self.shots,
            &self.index,
            &self.ratings,
            &self.marks,
        );
        let landing =
            self.folders.land_list((&self.shots, &self.index), &done.shots, &ready.prepared.owners);
        install_rows(&mut ready, &self.folders);
        self.folders.prepare_window(&ready.prepared.owners);
        self.folders.open(&row);
        self.index = landing.index;
        self.selection.restore_keys_in(&selected, &done.shots, &self.index.folders());
        self.shots = done.shots;
        self.ratings = done.ratings;
        self.marks = done.marks;
        assert!(self.open.accepted(&ready, &self.index));
        self.keys = ready.prepared.keys;
        self.at = ready.start;
        self.open.take_events();
    }

    fn finish_changes(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !self.open.reveals.is_empty() || self.open.pending.is_some() {
            if let Some(ready) = self.open.poll(Some(self.keys[self.at])) {
                self.land(ready);
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
    }

    fn panel(&mut self, app: &crate::MainWindow, facts: &FolderFacts, focus: &Path, press: bool) {
        let open = Rc::new(std::cell::RefCell::new(std::mem::replace(
            &mut self.open, OpenSession::for_counter_test(),
        )));
        crate::library_open::bind(&open);
        crate::library_open::install_context(true, Arc::new(self.shots.clone()), self.index.clone());
        // The folder service finishes its listings, lookups and cover pictures on background threads
        // (`Feeder::pending`). It is a test's own service (`FolderFacts::for_test`): the app's
        // (`FolderFacts::new`) lets its quiet reads wait behind every foreground read of the process, so
        // in the whole suite it waited behind the other rows' reads and eleven rows of this module gave
        // up, though each passed alone. The limit only bounds a real hang.
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            crate::folders_panel::tick(app, facts, Some(focus));
            if !crate::folders_panel::pending() { break; }
            assert!(Instant::now() < deadline, "panel names did not settle");
            std::thread::sleep(Duration::from_millis(1));
        }
        if press { app.invoke_folders_panel_reveal(); }
        std::mem::swap(&mut self.open, &mut open.borrow_mut());
    }

    fn reveal(&mut self) {
        assert!(self.tree.reveal_next());
        self.open.reveal_shown(&self.tree, false);
    }

    fn step(&mut self, delta: i64) -> Vec<WindowEvent> {
        let next = review_pin::next_photo(self.keys.len(), self.at, delta, None);
        self.at = next.to;
        self.open.navigate(self.keys[self.at]);
        if next.past_last {
            self.open.note_forward_edge(self.at, Some(&self.index));
        }
        self.open.take_events()
    }

    fn folder(&self) -> &Path {
        &self.open.source.as_ref().unwrap().folders()[&self.keys[self.at].folder].path
    }
    fn grow(&mut self) {
        let photo = self.keys[self.at];
        self.reveal();
        self.settle(Some(photo));
    }
}

fn entered(events: &[WindowEvent], name: &str) -> bool {
    events.iter().any(|e| {
        matches!(e, WindowEvent::FolderEntered { cut: Cut::Folder, entered_run: true, place, .. }
        if place.last().is_some_and(|last| last.as_ref() == name))
    })
}

// Disabling the reveal's session change leaves both arrows at the original edge.
#[test]
fn reveal_forward_enters_next_with_notice() {
    let mut f = Fixture::new(MergeLayer::default());
    f.at = 1;
    f.open.navigate(f.keys[f.at]);
    f.grow();
    assert!(entered(&f.step(1), "C10"));
    assert!(f.folder().ends_with("C10"));
}

#[test]
fn reveal_backward_enters_previous_with_notice() {
    let mut f = Fixture::new(MergeLayer::default());
    f.at = 0;
    f.open.navigate(f.keys[f.at]);
    f.grow();
    assert!(entered(&f.step(-1), "A2"));
    assert!(f.folder().ends_with("A2"));
}

#[test]
fn no_reveal_keeps_original_end() {
    let mut f = Fixture::new(MergeLayer::default());
    f.at = 1;
    let photo = f.keys[f.at];
    assert_eq!(f.step(1), [WindowEvent::EndOfList]);
    assert_eq!(f.keys[f.at], photo);
}

#[test]
fn reveal_still_listing_is_quiet() {
    let mut f = Fixture::new(MergeLayer::default());
    f.at = 1;
    f.reveal();
    assert!(f.step(1).is_empty(), "names and listings remain pending");
    // Names may be ready, but even a completed worker reply awaits the normal landing.
    let key = f.keys[f.at];
    let deadline = Instant::now() + Duration::from_secs(10);
    while !f.open.reveals.is_empty() {
        f.open.poll_reveal(Some(key));
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(f.step(1).is_empty(), "worker change is pending");
}

#[test]
fn only_the_last_revealed_folder_signals_the_end() {
    let mut f = Fixture::new(MergeLayer::default());
    f.at = 1;
    f.grow();
    assert!(entered(&f.step(1), "C10"));
    assert_eq!(f.step(1), [WindowEvent::EndOfList]);
}

#[test]
fn reveal_keeps_the_photo_and_updates_the_counter() {
    let mut f = Fixture::new(MergeLayer::default());
    let current = f.keys[f.at];
    let rank = f.at;
    let id = f.index.id_at(rank);
    f.selection.select_all(&[rank]);
    f.ratings[rank] = 5;
    f.marks[rank] = support::MARK_FLAG;
    f.grow();
    assert_eq!(f.index.id_at(f.at), id);
    assert!(f.selection.contains(f.at));
    assert_eq!((f.ratings[f.at], f.marks[f.at]), (5, support::MARK_FLAG));
    assert_eq!(f.keys[f.at], current);
    assert_eq!(f.open.counter(f.index.id_at(f.at)).text.as_str(), format!("{}/4", rank + 2));
    assert_eq!(f.ratings[0], 2, "the same name in the revealed folder has its own rating");
}

#[test]
fn a_second_reveal_grows_again() {
    let mut f = Fixture::new(MergeLayer::default());
    f.grow();
    f.grow();
    assert_eq!(f.keys.len(), 5);
    f.at = 4;
    assert!(f.folder().ends_with("Day10"));
}

#[test]
fn reveal_keeps_the_selected_merge_layer_inside_the_old_branch() {
    for layer in [MergeLayer(None), MergeLayer::default()] {
        let mut f = Fixture::new(layer);
        f.grow();
        let source = f.open.source.as_ref().unwrap();
        let names: Vec<_> =
            f.keys.iter().map(|k| source.folders()[&k.folder].record.name(k.row as usize)).collect();
        let inner = if layer.0.is_some() { ["b", "c"] } else { ["c", "b"] };
        assert_eq!(names, ["c", inner[0], inner[1], "a"]);
    }
}

#[test]
fn revealing_the_panel_for_an_ordinary_folder_keeps_its_list() {
    let mut f = Fixture::new(MergeLayer::default());
    f.open.close();
    f.reveal();
    assert!(f.open.reveals.is_empty());
    assert!(!f.open.active());
    let step = review_pin::next_photo(2, 1, 1, None);
    assert_eq!(step.to, 1);
    f.open.note_forward_edge(step.to, None);
    // The list did not grow: the step stays on its last photo and asks for the end notice (pick "3b").
    assert_eq!(f.open.take_events(), [WindowEvent::EndOfList]);
}

#[test]
fn a_timeline_reveal_preserves_its_inner_order_and_only_announces_the_outer_boundary() {
    let mut f =
        Fixture::from_cut(MergeLayer::default(), Cut::Timeline(crate::roll_model::TimelineLevel::AllPhotos));
    let before = f.keys.clone();
    f.grow();
    assert_eq!(f.keys[1..3], before);
    f.at = 1;
    f.open.navigate(f.keys[f.at]);
    f.open.take_events();
    assert!(!f.step(1).iter().any(|e| matches!(e, WindowEvent::FolderEntered { entered_run: true, .. })));
    assert!(entered(&f.step(1), "C10"));
    assert!(f.open.divider_name(f.index.id_at(f.at).unwrap()).is_none());
}

#[test]
fn the_panel_button_finishes_growing_the_installed_list_after_the_panel_closes() {
    let mut f = Fixture::new(MergeLayer::default());
    let current = f.keys[f.at];
    let open =
        Rc::new(std::cell::RefCell::new(std::mem::replace(&mut f.open, OpenSession::for_counter_test())));
    crate::library_open::bind(&open);
    crate::library_open::install_context(true, Arc::new(f.shots.clone()), f.index.clone());
    let app = crate::test_rig::bare();
    let facts = FolderFacts::for_test();
    crate::folders_panel::wire(&app);
    app.set_folders_panel_open(true);
    crate::folders_panel::tick(&app, &facts, Some(&f.dir.join("Day2/B/sub")));
    app.invoke_folders_panel_reveal();
    app.set_folders_panel_open(false);
    crate::folders_panel::tick(&app, &facts, None);
    crate::library_open::install_context(false, Arc::default(), Arc::default());
    std::mem::swap(&mut f.open, &mut open.borrow_mut());
    f.settle(Some(current));
    assert_eq!(f.keys.len(), 4);
    assert_eq!(f.keys[f.at], current);
}

fn panel_rig() -> (crate::MainWindow, FolderFacts) {
    let app = crate::test_rig::bare();
    crate::folders_panel::wire(&app);
    app.set_folders_panel_open(true);
    (app, FolderFacts::for_test())
}

#[test]
fn ancestor_name_compares_the_scope_after_a_panel_reveal() {
    let mut f = Fixture::new(MergeLayer::default());
    f.grow();
    let open = Rc::new(std::cell::RefCell::new(std::mem::replace(&mut f.open, OpenSession::for_counter_test())));
    crate::library_open::bind(&open);
    crate::library_open::install_context(true, Arc::new(f.shots.clone()), f.index.clone());
    assert!(!crate::roll_open::already_connected(&f.dir.join("Day2/B")));
    assert_eq!(open.borrow().scope_root(), Some(f.dir.join("Day2").as_path()));
    assert!(!crate::roll_open::already_connected(&f.dir.join("Day2")));
    crate::library_open::install_context(false, Arc::default(), Arc::default());
}

#[test]
fn shown_levels_include_the_neighbours_already_beside_the_library_root() {
    let mut f = Fixture::at_root();
    let (app, facts) = panel_rig();
    let root = f.dir.join("Day2/B");
    f.panel(&app, &facts, &root, false);
    f.finish_changes();
    assert_eq!(f.step(1), [WindowEvent::EndOfList]);
    f.panel(&app, &facts, &root, true);
    f.finish_changes();
    assert!(entered(&f.step(1), "C10"), "forward from the Library root");
    assert!(entered(&f.step(1), "Day10"), "the panel's outer level follows C10");
    f.step(-1);
    f.step(-1);
    f.step(-1);
    assert!(entered(&f.step(-1), "A2"), "back from the Library root");
}

fn press_inside_library(cut: Cut) {
    let mut f = Fixture::with_files(MergeLayer(std::num::NonZeroU8::new(1)), cut, &[
        ("Day2/B/x/child", "a"), ("Day2/B/x/child", "c"), ("Day2/B/z", "b"),
    ]);
    f.at = 2;
    f.open.navigate(f.keys[f.at]);
    f.open.take_events();
    assert!(f.folder().ends_with("x/child"));
    assert_ne!(f.keys[1].folder, f.keys[2].folder);
    let (app, facts) = panel_rig();
    let focus = f.dir.join("Day2/B/x/child");
    let before = f.keys.clone();
    let counter = f.open.counter(f.index.id_at(f.at)).text;
    f.panel(&app, &facts, &focus, true);
    assert!(f.open.reveals.is_empty() && f.open.pending.is_none());
    assert!(f.open.take_events().is_empty(), "an inside press is quiet");
    f.finish_changes();
    assert_eq!(f.keys, before, "the Library keeps its interleaved order");
    assert_eq!(f.open.counter(f.index.id_at(f.at)).text, counter);
    assert!(!f.step(-1).iter().any(|e| matches!(e,
        WindowEvent::FolderEntered { cut: Cut::Folder, entered_run: true, .. })));
}

#[test]
fn shown_levels_inside_the_library_preserve_timeline() {
    press_inside_library(Cut::Timeline(crate::roll_model::TimelineLevel::AllPhotos));
}

#[test]
fn shown_levels_inside_the_library_preserve_a_merged_list() {
    press_inside_library(Cut::Folder);
}

fn reopen_with_panel(press_in_grid: bool) {
    let mut f = Fixture::new(MergeLayer::default());
    let source = f.open.source.as_ref().unwrap().original.clone();
    let (app, facts) = panel_rig();
    let root = f.dir.join("Day2/B");
    let focus = root.join("sub");
    if !press_in_grid {
        f.panel(&app, &facts, &focus, true);
        f.finish_changes();
        assert_eq!(f.keys.len(), 4);
    }
    app.set_library_view(true);
    // The grid focuses its Library root. It retains the levels shared with the photo view.
    f.panel(&app, &facts, &root, press_in_grid);
    assert_eq!(source.order.photos.len(), 2);
    let first = source.order.photos.iter().position(|k| source.folders[&k.folder].path.ends_with("B/sub")).unwrap();
    f.open.open_at_rank(source.clone(), first).unwrap();
    f.settle(None);
    app.set_library_view(false);
    let opened = f.folder().to_owned();
    f.panel(&app, &facts, &opened, false);
    f.finish_changes();
    let library = source.order.photos.as_slice();
    assert_eq!(&f.keys[1..3], library);
    assert_eq!(f.keys.len(), if press_in_grid { 5 } else { 4 }, "the reopened list takes exactly the shown levels");
    let last = source.order.photos[1];
    f.at = f.keys.iter().position(|&k| k == last).unwrap();
    f.open.navigate(last);
    f.open.take_events();
    assert!(entered(&f.step(1), "C10"), "the reopened list crosses the shown boundary");

    app.set_library_view(true);
    app.set_folders_panel_open(false);
    f.panel(&app, &facts, &root, false);
    f.open.open_at_rank(source.clone(), 1).unwrap();
    f.settle(None);
    app.set_library_view(false);
    f.panel(&app, &facts, &focus, false);
    f.finish_changes();
    assert_eq!(f.keys, *source.order.photos, "with the panel closed a new list starts with the Library alone");
    app.set_folders_panel_open(true);
    f.panel(&app, &facts, &focus, false);
    f.finish_changes();
    assert_eq!(f.keys, *source.order.photos, "a fresh panel has no pressed levels");
}

#[test]
fn shown_levels_survive_a_grid_round_trip() {
    reopen_with_panel(false);
}

#[test]
fn shown_levels_pressed_over_the_grid_reach_the_next_photo() {
    reopen_with_panel(true);
}

// A panel fold on crossing a folder boundary must not rebuild the photo list.
fn walk_across_fold(f: &mut Fixture, delta: i64, inner: &str, outer: &str) {
    let (app, facts) = panel_rig();
    let root = f.folder().to_owned();
    f.panel(&app, &facts, &root, true);
    f.finish_changes();
    let keys = f.keys.clone();
    assert_eq!(keys.len(), 5);
    let serial = f.open.serial;
    // On the return the inner folder is hidden by the fold, so the panel starts fresh.
    for (direction, name) in [(delta, inner), (delta, outer), (-delta, inner), (delta, outer)] {
        assert!(entered(&f.step(direction), name));
        let photo = f.keys[f.at];
        let counter = f.open.counter(f.index.id_at(f.at)).text;
        assert_eq!(counter.as_str(), format!("{}/5", f.at + 1));
        let focus = f.folder().to_owned();
        f.panel(&app, &facts, &focus, false);
        assert!(f.open.reveals.is_empty(), "the list requested names again");
        f.finish_changes();
        assert_eq!(f.keys, keys, "an automatic fold changed the walk");
        assert_eq!(f.keys[f.at], photo);
        assert_eq!(f.open.counter(f.index.id_at(f.at)).text, counter);
        assert_eq!(f.open.serial, serial, "the crossing started a list worker request");
    }
}

#[test]
fn shown_levels_retrace_the_walk_after_stepping_into_the_next_outer_folder() {
    let mut f = Fixture::at_root();
    walk_across_fold(&mut f, 1, "C10", "Day10");
}

#[test]
fn shown_levels_retrace_the_walk_after_stepping_into_the_previous_outer_folder() {
    let mut f = Fixture::with_files(MergeLayer::default(), Cut::Folder, &[
        ("Day1", "d"), ("Day2/A2", "a"), ("Day2/B", "b1"), ("Day2/B", "b2"), ("Day2/C10", "c"),
    ]);
    f.step(-1); // the first Library photo
    walk_across_fold(&mut f, -1, "A2", "Day1");
}

fn close_and_reopen_panel(on_neighbour: bool) {
    let mut f = Fixture::at_root();
    let (app, facts) = panel_rig();
    let root = f.folder().to_owned();
    f.panel(&app, &facts, &root, true);
    f.finish_changes();
    assert_eq!(f.keys.len(), 5);
    if on_neighbour {
        assert!(entered(&f.step(1), "C10"));
    }
    let focus = f.folder().to_owned();
    f.panel(&app, &facts, &focus, false);
    let keys = f.keys.clone();
    let photo = f.keys[f.at];
    let counter = f.open.counter(f.index.id_at(f.at)).text;
    let serial = f.open.serial;
    for show in [false, true] {
        app.set_folders_panel_open(show);
        f.panel(&app, &facts, &focus, false);
        f.finish_changes();
        assert_eq!(f.keys, keys);
        assert_eq!(f.keys[f.at], photo);
        assert_eq!(f.open.counter(f.index.id_at(f.at)).text, counter);
        assert_eq!(f.open.serial, serial);
    }
}

#[test]
fn shown_levels_survive_a_fresh_panel_on_a_library_photo() {
    close_and_reopen_panel(false);
}

#[test]
fn shown_levels_survive_a_fresh_panel_on_an_exterior_photo() {
    close_and_reopen_panel(true);
}

// Without guarding the whole history entry, the absent neighbour's flag is lost
// from Undo, even though the Library photo in the same action can still be reached.
#[test]
fn shown_levels_hold_a_mark_undo_after_the_photo_list_is_replaced() {
    use crate::{identity::LiveList, library_marks, library_saving::LibraryMark, review_store::ReviewStore};
    use std::{cell::{Cell, RefCell}, sync::Mutex};

    let mut f = Fixture::with_files(MergeLayer::default(), Cut::Folder, &[
        ("Day2/B", "same"), ("Day2/B", "other"), ("Day2/C10", "same"),
    ]);
    let (app, facts) = panel_rig();
    let root = f.folder().to_owned();
    let snapshot = f.open.source.as_ref().unwrap().original.clone();
    f.panel(&app, &facts, &root, true);
    f.finish_changes();
    let folders = Rc::new(crate::folder_table::FolderTable::new());
    folders.land_open(root.to_str().unwrap(), false);
    let store = Rc::new(ReviewStore::new(folders.clone()));
    store.install(f.index.clone(), f.ratings.clone(), f.marks.clone());
    let live = LiveList::new(Arc::new(f.shots.clone()), f.index.clone());
    let saving = crate::library_persistence::bind(Rc::default(), folders, Arc::new(Mutex::new(live)), store, Rc::new(|| {}));
    let seq = Rc::new(Cell::new(0));
    let history = Rc::new(RefCell::default());
    library_marks::bind(&seq, &history);

    let mut selected = f.open.member_marks(2).unwrap();
    for (i, key) in f.keys.iter().enumerate().filter(|(i, _)| f.shots[*i].name == "same") {
        selected.push_named(key.folder, f.index.folder_at(i).unwrap(), "same", true).unwrap();
    }
    assert_eq!(selected.keys().len(), 2);
    let marked = library_marks::apply(&selected, &[LibraryMark::Flag(true)]).unwrap();
    let stamp = library_marks::record(&marked, "Flag", true).unwrap();
    let values = || saving.borrow_mut().values_many(&selected).into_iter()
        .map(|value| value.unwrap().mark).collect::<Vec<_>>();

    app.set_library_view(true);
    app.set_folders_panel_open(false);
    f.panel(&app, &facts, &root, false);
    f.open.open_at_rank(snapshot.clone(), 1).unwrap();
    f.settle(None);
    app.set_library_view(false);
    app.set_folders_panel_open(true);
    f.panel(&app, &facts, &root, false);
    f.finish_changes();
    assert_eq!(f.keys.len(), 2);
    let locate = |owner| (snapshot.folders[&0].record.folder == owner).then_some(0);
    let session = Rc::new(RefCell::new(std::mem::replace(&mut f.open, OpenSession::for_counter_test())));
    crate::library_open::bind(&session);
    assert_eq!(library_marks::step(true, &snapshot, &locate).err(), Some(library_marks::StepUnavailable::RevealEnded));
    assert_eq!(library_marks::undo_top(), Some(stamp), "an absent folder must not use up Undo");
    assert_eq!(library_marks::redo_top(), None);
    assert_eq!(values(), [support::MARK_FLAG; 2]);
    std::mem::swap(&mut f.open, &mut session.borrow_mut());

    f.panel(&app, &facts, &root, true);
    f.finish_changes();
    std::mem::swap(&mut f.open, &mut session.borrow_mut());
    crate::library_open::bind(&session);
    let undone = library_marks::step(true, &snapshot, &locate).unwrap();
    assert_eq!((undone.seq, undone.marked.changed.len()), (stamp, 2));
    assert_eq!(values(), [0; 2]);
    let redone = library_marks::step(false, &snapshot, &locate).unwrap();
    assert_eq!((redone.seq, redone.marked.changed.len()), (stamp, 2));
    assert_eq!(values(), [support::MARK_FLAG; 2]);
}

#[test]
fn shown_levels_finish_an_in_flight_reveal_after_a_panel_reset() {
    let mut f = Fixture::at_root();
    let (app, facts) = panel_rig();
    let root = f.dir.join("Day2/B");
    f.panel(&app, &facts, &root, true);
    let first = f.keys[0];
    assert!(!f.open.reveals.is_empty());
    app.set_folders_panel_open(false);
    f.panel(&app, &facts, &root, false);
    app.set_folders_panel_open(true);
    f.panel(&app, &facts, &root, false);
    f.step(-1);
    f.finish_changes();
    assert_eq!(f.keys[f.at], first);
    assert_eq!(f.keys.len(), 5);
    assert!(entered(&f.step(-1), "A2"));
}

#[test]
fn overview_grown_uses_outer_top_and_every_physical_folder() {
    let mut f = Fixture::new(MergeLayer(None));
    f.grow();
    let feed = f.open.overview_feed(&Default::default());
    assert_eq!(feed.heading, "Day2");
    assert_eq!(feed.total, f.keys.len());
    let names: Vec<_> = feed.bars.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["A2", "sub", "child", "C10"]);
    for bar in &feed.bars {
        assert_eq!(feed.rank(feed.place(bar.first_rank).unwrap().0, 1.), Some(bar.first_rank + bar.photos - 1));
    }
}

#[test]
fn overview_passive_member_reread_can_be_staged_but_a_file_job_keeps_its_hold() {
    use crate::file_queue::{Acceptance, Listed, Reread, ask_on_return};
    use std::cell::{Cell, RefCell};
    let f = Fixture::new(MergeLayer(None));
    let folder = f.folder().to_owned();
    let node = f.open.member(&folder).unwrap();
    for file_job in [false, true] {
        let read = RefCell::new(Reread::default());
        if file_job { read.borrow_mut().want(folder.clone(), true); }
        assert!(ask_on_return(&Cell::new(Some(false)), Some(true), folder.to_str().unwrap(), &read));
        let mut read = read.borrow_mut();
        let ticket = read.start(1, 0).unwrap();
        let done = read_member_scan(&node, None, &[], 0, false, falcon_decode::scan_folder_with_metadata).unwrap();
        *ticket.arrived.lock().unwrap() = Some(Listed { result: Ok(done), cloud_flipped: true, warn: None, took: Duration::ZERO });
        assert!(matches!(read.accept(1, 0, None, false, || true), Acceptance::Nothing));
        assert_eq!(read.waiting_return_member(), (!file_job).then_some(folder.as_path()));
    }
}

/// Falsifiers: list only the shoot root, flatten the camera folders, or lose their durable owners.
#[test]
fn browsing_into_a_neighbour_with_only_nested_photos_obeys_the_same_merge_layer() {
    for layer in [MergeLayer(None), MergeLayer(std::num::NonZeroU8::new(1)), MergeLayer::default()] {
        let mut f = Fixture::with_files(layer, Cut::Folder, &[
            ("Day2/B/sub", "a"), ("Day2/B/sub", "b"),
            ("Day2/C10/camera1", "y"), ("Day2/C10/camera1/deeper", "x"), ("Day2/C10/camera2", "w"),
        ]);
        f.grow();
        let mut names = Vec::new();
        let mut entered_places = Vec::new();
        for _ in 0..3 {
            for event in f.step(1) {
                if let WindowEvent::FolderEntered { entered_run: true, place, .. } = event {
                    entered_places.push(place.last().unwrap().to_string());
                }
            }
            names.push(f.shots[f.at].name.clone());
            assert_eq!(f.index.folder_at(f.at), Some(crate::identity::FolderIx::of(&f.folder().to_string_lossy())));
        }
        let (order, notices): (&[&str], &[&str]) = match layer.0.map(|l| l.get()) {
            Some(1) => (&["w", "x", "y"], &["C10"]),
            Some(2) => (&["x", "y", "w"], &["camera1", "camera2"]),
            _ => (&["y", "x", "w"], &["camera1", "deeper", "camera2"]),
        };
        assert_eq!(names, order);
        assert_eq!(entered_places, notices);
        assert_eq!(f.step(1), [WindowEvent::EndOfList]);
    }
}

/// Timeline keeps one date order inside the added shoot. Switching it to Date taken uses
/// remembered captures and resolves the remaining local photo, even across camera folders.
#[test]
fn a_revealed_timeline_shoot_orders_both_cameras_by_the_selected_date() {
    use crate::support::date_cache_format::{self, Cache, ReadRow};
    let mut f = Fixture::with_files(MergeLayer::default(), Cut::Timeline(crate::roll_model::TimelineLevel::Days), &[
        ("Day2/B/sub", "a"), ("Day2/B/sub", "b"),
        ("Day2/C10/camera1", "z"), ("Day2/C10/camera2", "c"),
    ]);
    let dir = f.dir.join("Day2/C10/camera1");
    let stamp = fs::metadata(dir.join("z.jpg")).unwrap().modified().unwrap();
    let saved = ReadRow::from_read(Path::new("z.jpg"), stamp, Some(10), 0).unwrap();
    assert!(date_cache_format::write(&dir, &Cache { flags: 0, rows: vec![saved] }));
    f.grow();
    assert!(entered(&f.step(1), "C10"));
    assert_eq!(f.shots[f.at].name, "c");
    assert!(!f.step(1).iter().any(|event| matches!(event, WindowEvent::FolderEntered { entered_run: true, .. })));
    assert_eq!(f.shots[f.at].name, "z");
    let current = f.keys[f.at];
    f.open.switch_sort(MergeLayer::default(), Some((support::SortMethod::Taken, false)), current, None);
    f.settle(Some(current));
    assert_eq!(f.shots[f.at].name, "z");
    f.step(1);
    assert_eq!(f.shots[f.at].name, "c", "capture 10 sorts ahead of the other camera's file time");
    let key = f.keys[f.at];
    let member = &f.open.source.as_ref().unwrap().folders()[&key.folder];
    assert_ne!(member.record.date(key.row as usize), crate::library_record::DateSlot::Unread);
}

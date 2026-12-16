//! Choosing several tiles in the roll (`roll_choice.rs`, `roll_frames.rs`; stage 5, the second job, part A): the real
//! pointer and key ladder on roll tiles, the folders' own review data through the real manager, the one Undo, the
//! reference's sentences, and the band in the picture. A child module of `roll_view_tests.rs` (its window and
//! helpers). The roll walks REAL generated folders in the temp folder (the manager reads and writes their review
//! files); every folder holds photos of the same names. `main.rs`'s closures (the printable-key handler, Escape, the
//! [Yes] and Restore pills) are not installed by the rig: the rows call the same entries and source rows pin the arms.
//! Each row names the edit that makes it fail.
use super::*;
use super::open::{click, hold, in_window, mouse};
use crate::{
    library_marks, roll_open,
    roll_keys::Current,
    roll_view::{choice::{self, Choice}, MarkAsk},
    support::TestWriter,
    tick::NotifEntry,
};
use std::{cell::RefCell, fs, path::PathBuf};

/// Real folders under one root: `shoots` folders of `per` photos (`p000000`, ...).
struct Real {
    root: PathBuf,
    shoots: Vec<String>,
    per: usize,
    /// What the listing says of the photos besides their JPGs (a row sets it in the rig's `prepare`).
    kinds: std::sync::Mutex<Kinds>,
}

/// The listing's photos: each a RAW + JPG pair (the RAW `name.ARW`) when `pairs`, and those named in `cloud` only in the
/// cloud (copy rows, `roll_copy_select_tests.rs`).
#[derive(Default)]
struct Kinds {
    pairs: bool,
    cloud: Vec<String>,
}
impl Real {
    fn new(shoots: &[String], per: usize) -> Arc<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("falcon-b5pick-{}-{stamp}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        for s in shoots {
            fs::create_dir_all(root.join(s)).unwrap();
        }
        Arc::new(Self { root, shoots: shoots.to_vec(), per, kinds: Default::default() })
    }
    fn saved(&self, shoot: &str) -> Option<crate::review_peek::ReviewSnapshot> {
        let bytes = fs::read(crate::support::review_write_target(&self.root.join(shoot))).ok()?;
        Some(crate::support::parse_selection(&bytes).unwrap().into())
    }
    fn scan(path: &Path, names: impl Iterator<Item = String>, kinds: &Kinds) -> FolderScan {
        FolderScan {
            shots: names.enumerate().map(|(i, name)| Shot {
                id: i, jpg: Some(path.join(format!("{name}.jpg"))), has_raw: kinds.pairs, has_jpg: true,
                raw: kinds.pairs.then(|| path.join(format!("{name}.ARW"))), kind: SrcKind::Jpeg,
                cloud_placeholder: kinds.cloud.contains(&name), sniffed: None, name,
            }).collect(),
            appledouble: 0, metadata: BTreeMap::new(), enumerate_ms: 0, headers_ms: 0, finish_ms: 0,
            header_reads: 0, readers: 1, changed_sources: HashSet::new(),
        }
    }
}
impl Drop for Real {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
impl Lister for Real {
    fn root(&self, _: &Path) -> RootFacts {
        RootFacts::default()
    }
    fn list(&self, path: &Path, _: &[&str], _: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        let top = path == self.root.as_path();
        let shots = if top { 0 } else { self.per };
        Ok(WalkListing {
            scan: Real::scan(path, (0..shots).map(|i| format!("p{i:06}")), &self.kinds.lock().unwrap()),
            subdirs: if top {
                self.shoots.iter().map(|n| SubDir { name: n.as_str().into(), link: false, attrs: 0, st_flags: 0, dev: None }).collect()
            } else { Vec::new() },
            markers: vec![false],
        })
    }
}

type View = Rc<RefCell<RollView>>;
type Asked = Rc<RefCell<Vec<usize>>>;

/// The window's pieces as `main.rs` wires them for choosing: the manager, the act counter and the history, the roll
/// with its click, keys, hover and badges, Ctrl+A and Ctrl+D, the roll's voice (recorded), the printable-key
/// handler's Library arm, and Ctrl+Z / Ctrl+Y.
struct Rig {
    app: ui::MainWindow,
    tree: Arc<Real>,
    view: View,
    asked: Asked,
    said: Rc<RefCell<Vec<String>>>,
    notices: Rc<RefCell<Vec<NotifEntry>>>,
    writer: TestWriter,
    _saving: Rc<RefCell<crate::library_saving::LibrarySaving>>,
    _keep: (Rc<Cell<u64>>, Rc<RefCell<crate::support::UndoRedo>>),
}
impl Rig {
    fn new(shoots: &[&str], per: usize) -> Self {
        Self::over(&shoots.iter().map(|s| s.to_string()).collect::<Vec<_>>(), per, 1280.0, 800.0)
    }
    fn over(shoots: &[String], per: usize, w: f32, h: f32) -> Self {
        Self::over_with(shoots, per, w, h, None, &|_| {})
    }
    /// The same with the picture's gear (`None`: a roll without pictures, as most rows use) and a step run on the
    /// made folders before the roll starts (a row that needs real files writes them there).
    fn over_with(shoots: &[String], per: usize, w: f32, h: f32, gear: Option<Gear>, prepare: &dyn Fn(&Real)) -> Self {
        let app = boot(w, h);
        let tree = Real::new(shoots, per);
        prepare(&tree);
        let table = Rc::new(crate::folder_table::FolderTable::new());
        table.land_open("X:/elsewhere", false);
        let store = Rc::new(crate::review_store::ReviewStore::new(table.clone()));
        store.install(Arc::new(crate::identity::ShotIndex::first(0)), Vec::new(), Vec::new());
        let list = Arc::new(Mutex::new(crate::identity::LiveList::new(Arc::new(Vec::new()), Arc::new(crate::identity::ShotIndex::first(0)))));
        let shots = list.clone();
        let saving = crate::library_persistence::bind(Rc::new(Cell::new(0)), table, list, store.clone(), Rc::new(|| {}));
        let keep = (Rc::new(Cell::new(0)), Rc::new(RefCell::new(crate::support::UndoRedo::default())));
        library_marks::bind(&keep.0, &keep.1);
        let t = tree.clone();
        let view: View = Rc::new(RefCell::new(RollView::with(&app, Box::new(move |root, w, s| RollModel::start(t.clone(), root, app_walk_config(), w, s)), gear)));
        let asked = Asked::default();
        let a = asked.clone();
        let open = roll_open::wire(&app, &view, Box::new(move |_, rank| { a.borrow_mut().push(rank); Ok(true) }));
        crate::roll_keys::wire(&app, &view, open);
        crate::roll_view::wire_hover(&app, &view);
        RollView::wire_timeline(&app, &view);
        let notices = Rc::new(RefCell::new(Vec::new()));
        crate::roll_view::wire_marks(&app, &view, notices.clone());
        // `main.rs`: the voice (here recorded; the ask raiser tears down an earlier question first, as
        // `show_ask_toast`), Ctrl+A and Ctrl+D.
        let said = Rc::new(RefCell::new(Vec::new()));
        let (s1, s2) = (said.clone(), said.clone());
        choice::set_voice(choice::Voice {
            say: Box::new(move |a, t, _| { let _ = crate::support::clear_bulk_ask(a); s1.borrow_mut().push(t.to_owned()) }),
            ask: Box::new(move |a, t| { let _ = crate::support::clear_bulk_ask(a); s2.borrow_mut().push(t.to_owned()) }),
        });
        let (aw, r) = (app.as_weak(), view.clone());
        app.on_roll_select_all(move || { if let (Some(a), Ok(mut v)) = (aw.upgrade(), r.try_borrow_mut()) { v.choose_all(&a); } });
        let (aw, r) = (app.as_weak(), view.clone());
        app.on_roll_clear_selection(move || { if let (Some(a), Ok(mut v)) = (aw.upgrade(), r.try_borrow_mut()) { v.choose_none(&a); } });
        let (aw, r) = (app.as_weak(), view.clone());
        app.on_library_escape(move || { if let Some(a) = aw.upgrade() { choice::escape(&a, &r); } });
        let (aw, v, n) = (app.as_weak(), view.clone(), notices.clone());
        app.on_key_typed(move |text, repeat| {
            let Some(app) = aw.upgrade() else { return };
            let Some(&(action, _, _)) = crate::ACTIONS.iter().find(|(_, _, d)| *d == text.as_str()) else { return };
            if crate::support::key_repeat_ignored(action, repeat) { return; }
            if app.get_library_mounted() {
                if let Some(ask) = MarkAsk::of_action(action) {
                    crate::roll_view::mark_key(&app, &v, ask, &n);
                }
            }
        });
        for back in [true, false] {
            let (aw, v, n, s, st) = (app.as_weak(), view.clone(), notices.clone(), shots.clone(), store.clone());
            let step = move || {
                let Some(app) = aw.upgrade() else { return };
                crate::transfers::library_undo_shown(&app, back, &v, &s, &n, &Cell::new(false), &Cell::new(0), "", &|_, _| {}, &st, 0);
            };
            if back { app.on_undo(step) } else { app.on_redo(step) }
        }
        library(&app, true);
        let rig = Self { app, tree, view, asked, said, notices, writer: TestWriter::new(), _saving: saving, _keep: keep };
        rig.until(shoots.len() * per);
        rig
    }
    fn frame(&self) {
        self.view.borrow_mut().frame(&self.app, Some(self.tree.root.as_path()));
        flush();
    }
    /// The roll's tick step `n` times, as the window's timer runs it between a person's events.
    fn frames(&self, n: usize) {
        for _ in 0..n { self.frame(); }
    }
    fn until(&self, photos: usize) {
        let end = Instant::now() + Duration::from_secs(120);
        loop {
            self.frame();
            if self.view.borrow_mut().snapshot().is_some_and(|s| s.order.photos.len() == photos && s.progress == Progress::Finished) {
                self.frame();
                return;
            }
            assert!(Instant::now() < end, "the roll never reached {photos} photos");
            std::thread::yield_now();
        }
    }
    fn shown(&self) -> Arc<RollSnapshot> {
        self.view.borrow().shown_snapshot().expect("a shown snapshot")
    }
    fn bits(&self, rank: usize) -> u8 {
        let s = self.shown();
        let key = s.order.photos[rank];
        s.folders[&key.folder].record.marks(key.row as usize)
    }
    fn rank_of(&self, shoot: &str, row: u32) -> usize {
        let s = self.shown();
        let ix = *s.folders.iter().find(|(_, n)| n.path.ends_with(shoot)).expect("the folder").0;
        s.order.ranks[&PhotoKey { folder: ix, row }]
    }
    fn outline(&self, rank: usize) {
        let photo = self.shown().order.photos[rank];
        self.view.borrow_mut().session.as_mut().unwrap().current = Current::Photo(photo);
    }
    fn current(&self) -> Option<usize> {
        let v = self.view.borrow();
        let s = v.session.as_ref()?;
        s.current.rank(s.shown.as_ref()?)
    }
    /// The chosen photos' ranks in the shown snapshot, in order.
    fn chosen(&self) -> Vec<usize> {
        let s = self.shown();
        let v = self.view.borrow();
        let c = v.choice().expect("a roll");
        (0..s.order.photos.len()).filter(|&r| c.contains(&s, s.order.photos[r])).collect()
    }
    fn key(&self, text: &str) {
        self.app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.into() });
        self.app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text: text.into() });
        flush();
    }
    fn ctrl(&self, letter: &str) {
        hold(&self.app, slint::platform::Key::Control, true);
        self.key(letter);
        hold(&self.app, slint::platform::Key::Control, false);
        flush();
    }
    /// A click on the middle of the tile of `rank` with Ctrl and/or Shift held (the real pointer and key ladder).
    fn click_with(&self, rank: usize, ctrl: bool, shift: bool) {
        if ctrl { hold(&self.app, slint::platform::Key::Control, true); }
        if shift { hold(&self.app, slint::platform::Key::Shift, true); }
        click(&self.app, self.middle(rank));
        if shift { hold(&self.app, slint::platform::Key::Shift, false); }
        if ctrl { hold(&self.app, slint::platform::Key::Control, false); }
        flush();
    }
    fn save(&self) {
        crate::library_persistence::sessions().unwrap().borrow_mut().flush_all(|dir, bytes| self.writer.enqueue(dir, bytes));
        self.writer.run(0);
    }
    fn at(&self, rank: usize, dx: f64, dy: f64) -> (f32, f32) {
        let t = self.shown().layout.tile_rect(rank).expect("a tile");
        in_window(&self.app, &self.view, t.x + dx, t.y + dy)
    }
    fn middle(&self, rank: usize) -> (f32, f32) {
        let t = self.shown().layout.tile_rect(rank).expect("a tile");
        self.at(rank, t.w / 2.0, t.h / 2.0)
    }
    fn last_said(&self) -> String {
        self.said.borrow().last().cloned().unwrap_or_default()
    }
}
impl Drop for Rig {
    fn drop(&mut self) {
        library(&self.app, false);
        self.view.borrow_mut().frame(&self.app, None);
    }
}

/// THE RANGE RULE IS THE REFERENCE'S: `choice::run` gives the same span as `support::range_span` over a displayed order
/// that is the whole roll (anchor first, else the current photo, else the clicked one alone; a target outside nothing).
///
/// FALSIFIER: `roll_choice.rs`, `run`: take the current photo before the anchor.
#[test]
fn the_roll_s_run_is_the_reference_s_range_span() {
    let order: Vec<usize> = (0..12).collect();
    for anchor in [None, Some(2), Some(9), Some(40)] {
        for current in [None, Some(0), Some(7), Some(50)] {
            for target in [0, 5, 11, 12] {
                let reference = crate::support::range_span(&order, anchor, current, target);
                let roll: Vec<usize> = choice::run(12, anchor, current, target).map(|r| r.collect()).unwrap_or_default();
                assert_eq!(roll, reference, "anchor {anchor:?}, current {current:?}, target {target}");
            }
        }
    }
}

/// THE CLICKS, through the real pointer: Ctrl-click toggles a tile (and back), Shift-click runs from that anchor to the
/// clicked tile in the roll's order across folders, whole folders between included (D1), replacing the set; Ctrl+Shift
/// adds a run; a run with no anchor starts at the outlined photo and adopts it; the outline never moves, nothing opens,
/// and a plain click still opens; a Ctrl press then a plain release opens nothing; the hovered chosen tile says so to
/// the overlay (`roll-hover-chosen`).
///
/// FALSIFIERS: roll.slint, `rollpointer`: drop the `tile-choose` line (nothing is chosen); `roll_choice.rs`, `range`:
/// drop the `if !add` clear (Shift adds), or the adopt-origin block (the second run starts at the clicked tile);
/// `roll_open.rs`: open on a release whose press was not plain (the Ctrl press then plain release opens).
#[test]
fn ctrl_and_shift_clicks_choose_tiles_by_the_reference_s_rules_across_folders() {
    let rig = Rig::new(&["a", "b", "c"], 4);
    rig.outline(1);
    let (a1, b0, c2) = (rig.rank_of("a", 1), rig.rank_of("b", 0), rig.rank_of("c", 2));
    rig.click_with(a1, true, false);
    assert_eq!(rig.chosen(), vec![a1], "Ctrl-click chose one tile");
    assert!(rig.app.get_roll_hover_chosen(), "the overlay knows the hovered tile is chosen");
    rig.click_with(c2, false, true);
    assert_eq!(rig.chosen(), (a1..=c2).collect::<Vec<_>>(), "Shift-click: the run from the anchor, all of b between");
    assert!(rig.chosen().contains(&b0));
    rig.click_with(b0, false, true);
    assert_eq!(rig.chosen(), (a1..=b0).collect::<Vec<_>>(), "a second run re-ranges from the same anchor, replacing");
    rig.click_with(a1, true, false);
    assert!(!rig.chosen().contains(&a1), "Ctrl-click again un-chooses");
    assert_eq!(rig.current(), Some(1), "the outline never moves");
    assert!(rig.asked.borrow().is_empty(), "nothing opened");
    // Ctrl+Shift adds a run from the anchor (the last Ctrl-clicked photo, a1).
    let before = rig.chosen();
    rig.click_with(c2, true, true);
    let mut want: Vec<usize> = before.into_iter().chain(a1..=c2).collect();
    want.sort_unstable();
    want.dedup();
    assert_eq!(rig.chosen(), want, "Ctrl+Shift adds the run");
    // A run with no anchor: from the outlined photo, which it adopts.
    rig.ctrl("d");
    rig.outline(rig.rank_of("b", 1));
    let (from, to) = (rig.rank_of("b", 1), rig.rank_of("c", 1));
    rig.click_with(to, false, true);
    assert_eq!(rig.chosen(), (from..=to).collect::<Vec<_>>(), "no anchor: the run starts at the outline");
    rig.outline(0);
    rig.click_with(rig.rank_of("c", 3), false, true);
    assert_eq!(rig.chosen(), (from..=rig.rank_of("c", 3)).collect::<Vec<_>>(), "the run adopted its origin as anchor");
    // A Ctrl press with a plain release opens nothing; a plain click opens.
    hold(&rig.app, slint::platform::Key::Control, true);
    let m = rig.middle(a1);
    mouse(&rig.app, m.0, m.1, Some(true));
    hold(&rig.app, slint::platform::Key::Control, false);
    mouse(&rig.app, m.0, m.1, Some(false));
    assert!(rig.asked.borrow().is_empty(), "a Ctrl press with a plain release opens nothing");
    click(&rig.app, m);
    assert_eq!(rig.asked.borrow().as_slice(), [a1], "a plain click still opens the photo");
}

/// THE WAYS A SELECTION ENDS: Ctrl+A takes every photo in the roll (the anchor on the first); Ctrl+D ends it and, for
/// three or more, says "Selection cleared (N)" with the Restore pill, which brings them back ("Selection restored (N)");
/// a click on the roll's empty space ends it; Escape (the Library's arm, `RollView::choose_none`) ends it; under a
/// dialog nothing is chosen; a clear of fewer than three says nothing.
///
/// FALSIFIERS: main_window.slint, the Library arm: drop the Ctrl+A line (nothing chosen) or the Ctrl+D line (it stays);
/// `roll_choice.rs`, `choose_none`: drop the Restore block (no sentence, no pill); `roll_open.rs`: drop the empty-space
/// branch (the empty click leaves the selection); `choosing`: drop the `modal_open` test (a Ctrl-click under a dialog
/// chooses).
#[test]
fn ctrl_a_ctrl_d_the_empty_space_and_escape_end_a_selection_as_the_reference() {
    let rig = Rig::new(&["a", "b"], 5);
    rig.ctrl("a");
    assert_eq!(rig.chosen(), (0..10).collect::<Vec<_>>(), "Ctrl+A: every photo in the roll");
    let first = rig.shown().order.photos[0];
    let first_name = rig.shown().folders[&first.folder].record.name(first.row as usize).to_owned();
    assert_eq!(rig.view.borrow().choice().unwrap().anchor().map(|a| a.1.to_string()), Some(first_name), "anchor on the first");
    rig.ctrl("d");
    assert!(rig.chosen().is_empty(), "Ctrl+D ended it");
    assert_eq!(rig.last_said(), "Selection cleared (10)");
    assert!(rig.app.get_toast_restore(), "the Restore pill");
    assert!(choice::restore_pill(&rig.app, &rig.view), "the pill is the roll's");
    assert_eq!(rig.chosen().len(), 10, "Restore brought them back");
    assert_eq!(rig.last_said(), "Selection restored (10)");
    // The empty space: the padding above the first row (a press and a release, plain, on no tile).
    let t = rig.shown().layout.tile_rect(0).unwrap();
    let empty = in_window(&rig.app, &rig.view, t.x + 4.0, t.y - 10.0);
    click(&rig.app, empty);
    assert!(rig.chosen().is_empty(), "a click on the empty space ended it");
    // Escape's Library arm.
    rig.click_with(0, true, false);
    rig.click_with(1, true, false);
    let n = rig.said.borrow().len();
    rig.view.borrow_mut().choose_none(&rig.app);
    assert!(rig.chosen().is_empty());
    assert_eq!(rig.said.borrow().len(), n, "a clear of two says nothing (fewer than three)");
    // Under a dialog nothing is chosen.
    rig.app.set_settings_open(true);
    flush();
    assert!(rig.app.get_modal_open());
    let shown = rig.shown();
    rig.view.borrow_mut().choose_at(&rig.app, &shown, 2, true, false);
    assert!(rig.chosen().is_empty(), "no choosing under a dialog");
    rig.app.set_settings_open(false);
}

/// IDENTITY: a chosen photo is its folder and its name. Two folders hold photos of the same names: choosing a's
/// p000001 and pressing P flags it in a's review file only. A sort change (a new snapshot, other ranks) keeps the same
/// photos chosen. A folder whose record is read again (one photo more, so every row moves) is remapped by name inside
/// that folder: the same photo stays chosen, the other folder's same-named photo never is.
///
/// FALSIFIERS: `roll_choice.rs`, `sync`: drop the remap (the row index is kept: another photo is chosen);
/// `contains`: look the bits up by the snapshot folder's number instead of its `FolderIx`.
#[test]
fn a_chosen_photo_is_its_folder_and_name_never_the_same_name_in_another_folder() {
    let rig = Rig::new(&["a", "b"], 4);
    let (a1, b1) = (rig.rank_of("a", 1), rig.rank_of("b", 1));
    rig.click_with(a1, true, false);
    rig.key("p");
    rig.save();
    assert!(rig.tree.saved("a").unwrap().photos["p000001"].flag, "flagged in its own folder");
    assert!(rig.tree.saved("b").is_none(), "the same-named photo of b untouched");
    assert_eq!(rig.bits(b1), 0);
    // A sort change: by name, descending (a new snapshot whose ranks differ).
    rig.app.set_roll_folder_sort_desc(true);
    rig.view.borrow_mut().sort_photos(&rig.app, (crate::support::SortMethod::Name, true), false);
    let end = Instant::now() + Duration::from_secs(30);
    while rig.rank_of("a", 1) == a1 {
        rig.frame();
        assert!(Instant::now() < end, "the sort never landed");
    }
    assert_eq!(rig.chosen(), vec![rig.rank_of("a", 1)], "the same photo is chosen in the new order");
    // A re-read record of folder a: one photo more at the front, every row moves by one.
    let shown = rig.shown();
    let (&ix, node) = shown.folders.iter().find(|(_, n)| n.path.ends_with("a")).unwrap();
    let names = std::iter::once("a00000".to_string()).chain((0..4).map(|i| format!("p{i:06}")));
    let fresh = crate::library_record::FolderRecord::from_scan(node.record.folder, node.record.tags, &Real::scan(&node.path, names, &Kinds::default()));
    let mut content = (*shown.content).clone();
    content.folders.get_mut(&ix).unwrap().record = Arc::new(fresh);
    let moved = RollSnapshot { revision: shown.revision + 1, review_counts: shown.review_counts.clone(), review_list: shown.review_list.clone(), layout: shown.layout.clone(), content: Arc::new(content) };
    let mut c: Choice = rig.view.borrow().choice().unwrap().clone();
    c.sync(&moved);
    assert!(c.contains(&moved, PhotoKey { folder: ix, row: 2 }), "p000001 is row 2 now, and still chosen");
    assert!(!c.contains(&moved, PhotoKey { folder: ix, row: 1 }), "row 1 (p000000 now) is not");
    let bix = *moved.folders.iter().find(|(_, n)| n.path.ends_with("b")).unwrap().0;
    assert!((0..4).all(|row| !c.contains(&moved, PhotoKey { folder: bix, row })), "b's same names never chosen");
}

/// A MARK KEY WITH A SELECTION: P flags every chosen photo, in each one's own folder, as ONE action with the counted
/// sentence; P again (all flagged) unflags all (the group's direction, `bulk_mark_sets`); X rejects all; U unmarks all
/// (both marks); one Ctrl+Z takes the whole group back; a press that changes nothing says the no-change sentence; a
/// corner badge on a chosen tile marks that tile only; the outline's photo, not chosen, is never marked.
///
/// FALSIFIERS: `roll_marks.rs`, `mark_key`: drop the group branch (only the outlined photo marks); `roll_choice.rs`,
/// `group_mark`: `sets` always true (P never unflags); `group_act`: `record(.., group: false)` (the group's Undo is a
/// single-photo one) or drop the record (Ctrl+Z does nothing).
#[test]
fn a_mark_key_with_a_selection_marks_every_chosen_photo_as_one_action_with_one_undo() {
    let rig = Rig::new(&["a", "b"], 4);
    rig.outline(0);
    let picks = [rig.rank_of("a", 2), rig.rank_of("b", 0), rig.rank_of("b", 3)];
    for &r in &picks { rig.click_with(r, true, false); }
    rig.key("p");
    assert!(picks.iter().all(|&r| rig.bits(r) == 8), "all flagged");
    assert_eq!(rig.bits(0), 0, "the outlined photo (not chosen) is untouched");
    assert_eq!(rig.last_said(), "Flagged 3 photos");
    rig.save();
    assert!(rig.tree.saved("a").unwrap().photos["p000002"].flag && rig.tree.saved("b").unwrap().photos["p000003"].flag);
    rig.key("p");
    assert!(picks.iter().all(|&r| rig.bits(r) == 0), "all were flagged: P unflags all");
    assert_eq!(rig.last_said(), "Unflagged 3 photos");
    rig.key("x");
    assert!(picks.iter().all(|&r| rig.bits(r) == 16));
    assert_eq!(rig.last_said(), "Rejected 3 photos");
    rig.key("u");
    assert!(picks.iter().all(|&r| rig.bits(r) == 0));
    assert_eq!(rig.last_said(), "Unmarked 3 photos");
    rig.key("u");
    assert_eq!(rig.last_said(), "No change — 3 photos already unmarked");
    rig.ctrl("z");
    assert!(picks.iter().all(|&r| rig.bits(r) == 16), "ONE Undo put the three rejects back");
    // A corner badge on a chosen tile marks that tile only.
    let r = picks[1];
    let w = rig.shown().layout.tile_rect(r).unwrap().w;
    mouse(&rig.app, rig.middle(r).0, rig.middle(r).1, None);
    click(&rig.app, rig.at(r, w - 4.0 - 9.0, 4.0 + 9.0));
    assert_eq!((rig.bits(picks[0]), rig.bits(r), rig.bits(picks[2])), (16, 0, 16), "the badge un-rejected its own tile only");
}

/// A RATING KEY WITH A SELECTION ASKS FIRST: "Rate all 3 photos 3★?" on the reference's card, armed with a capture the
/// Library owns; [Yes] (`ask_yes`) rates the captured photos as one action ("Rated 3 photos 3★"); a selection changed
/// before [Yes] says the reference's stale sentence and rates nothing; a press that would change nothing says so and
/// asks nothing; the developer switch "direct bulk rating" rates at once.
///
/// FALSIFIERS: `roll_choice.rs`, `group_mark`: drop the `arm_bulk_ask` (no question armed); `ask_yes`: drop the
/// `revision` term (a moved selection is rated anyway); `bulk_rate_inert` branch dropped (a no-change press asks).
#[test]
fn a_rating_key_with_a_selection_asks_first_and_yes_rates_the_captured_photos() {
    let rig = Rig::new(&["a", "b"], 3);
    let picks = [rig.rank_of("a", 0), rig.rank_of("b", 2), rig.rank_of("a", 2)];
    for &r in &picks { rig.click_with(r, true, false); }
    rig.key("3");
    assert_eq!(rig.last_said(), "Rate all 3 photos 3★?");
    assert!(rig.app.get_toast_bulk_ask(), "the question is armed");
    assert!(picks.iter().all(|&r| rig.bits(r) & 7 == 0), "nothing rated before Yes");
    let ask = crate::support::take_bulk_ask().expect("the capture");
    assert_eq!(ask.dir, choice::LIBRARY_ASK);
    choice::ask_yes(&rig.app, &rig.view, &ask, &rig.notices);
    assert!(picks.iter().all(|&r| rig.bits(r) & 7 == 3), "Yes rated the three");
    assert_eq!(rig.last_said(), "Rated 3 photos 3★");
    rig.app.set_same_key_clear(false);
    rig.key("3");
    assert_eq!(rig.last_said(), crate::support::bulk_rate_inert(3, 3, Some(3)).unwrap(), "nothing to change: no question");
    // A question, then the selection changes: [Yes] says the stale sentence.
    rig.key("5");
    let ask = crate::support::take_bulk_ask().expect("a capture");
    rig.click_with(rig.rank_of("b", 0), true, false);
    choice::ask_yes(&rig.app, &rig.view, &ask, &rig.notices);
    assert_eq!(rig.last_said(), crate::support::bulk_ask_stale());
    assert!(picks.iter().all(|&r| rig.bits(r) & 7 == 3), "nothing rated");
    rig.app.set_direct_bulk_rating(true);
    rig.key("1");
    assert!(picks.iter().chain([rig.rank_of("b", 0)].iter()).all(|&r| rig.bits(r) & 7 == 1), "direct: rated at once");
    assert_eq!(rig.last_said(), "Rated 4 photos 1★");
}

/// R57 R8, AN ENTIRELY REFUSED GROUP: every chosen photo lies in a folder whose review data cannot be read; P (a real
/// key) marks nothing, P6's notice names the folder, and the reference's "No change — N photos already flagged" is NOT
/// said (it would claim the refused photos are flagged).
///
/// FALSIFIER: `roll_choice.rs`, `group_act`: drop the refused-and-nothing-changed return (the false sentence is said).
#[test]
fn an_entirely_refused_group_mark_says_no_already_sentence() {
    let rig = Rig::new(&["a", "b"], 3);
    fs::write(rig.tree.root.join("b").join(crate::support::SELECTION_FILE), b"{").unwrap();
    let picks = [rig.rank_of("b", 0), rig.rank_of("b", 2)];
    for &r in &picks { rig.click_with(r, true, false); }
    let n = rig.said.borrow().len();
    rig.key("p");
    assert!(picks.iter().all(|&r| rig.bits(r) & 8 == 0), "nothing flagged");
    assert_eq!(rig.said.borrow().len(), n, "no sentence: {:?}", rig.said.borrow().last());
    let notices = rig.notices.borrow();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].text.as_str(), "Not marked — b's review data couldn't be read");
}

/// R57 R6 (Codex's review 57): THE QUESTION AND THE RESTORE PILL BELONG TO THEIR SURFACE. On the Library: Ctrl+D over
/// three chosen tiles raises the roll's Restore pill; the title bar's Photo switch (and the window's edge step,
/// `surface_left`, as the tick calls it) retires the pill and its capture, so Restore can no longer change the parked
/// roll. A rating question raised on the roll is retired the same way, and the parked selection itself stays (D5). A
/// question raised in the photo view is retired on the way into the Library, and the Library's own is left alone there.
///
/// FALSIFIER: `roll_choice.rs`, `surface_left`: return at once (BASE: both offers stay live on the other surface).
#[test]
fn the_question_and_the_restore_pill_go_with_the_surface_they_were_raised_on() {
    let rig = Rig::new(&["a", "b"], 3);
    let switch = |to: &str| { rig.app.invoke_toolbar_action(to.into(), 0.0, 0.0); flush(); };
    for r in [0, 2, 4] { rig.click_with(r, true, false); }
    rig.ctrl("d");
    assert!(rig.app.get_toast_restore(), "the roll's Restore pill");
    switch("photo-view");
    assert!(!rig.app.get_library_mounted());
    choice::surface_left(&rig.app, true);
    assert!(!rig.app.get_toast_restore(), "the pill went with the Library");
    assert!(!choice::restore_pill(&rig.app, &rig.view), "and its capture: Restore cannot change the parked roll");
    switch("library");
    choice::surface_left(&rig.app, false);
    assert!(rig.chosen().is_empty(), "nothing came back");
    for r in [1, 3, 5] { rig.click_with(r, true, false); }
    rig.key("4");
    assert!(rig.app.get_toast_bulk_ask(), "the roll's question");
    switch("photo-view");
    choice::surface_left(&rig.app, true);
    assert!(!rig.app.get_toast_bulk_ask() && crate::support::take_bulk_ask().is_none(), "the question went with the Library");
    switch("library");
    choice::surface_left(&rig.app, false);
    assert_eq!(rig.chosen(), vec![1, 3, 5], "the parked selection itself stays (D5)");
    assert!(rig.chosen().iter().all(|&r| rig.bits(r) & 7 == 0), "nothing was rated");
    // A question raised in the photo view goes on the way into the Library; the Library's own stays there.
    switch("photo-view");
    crate::support::arm_bulk_ask(&rig.app, crate::support::BulkAsk { stars: 2, targets: vec![0], select_gen: 0, generation: 9,
        dir: "X:/photo".into(), via: crate::support::BulkArmSource::Keys });
    switch("library");
    choice::surface_left(&rig.app, false);
    assert!(!rig.app.get_toast_bulk_ask(), "the photo view's question went with the photo view");
    rig.key("4");
    choice::surface_left(&rig.app, false);
    assert!(rig.app.get_toast_bulk_ask(), "the Library's own question is not touched by the photo view's edge");
}

/// R57 R5 (Codex's review 57): AN UNREAD BADGE IS NOT A SAVED ZERO. Folder b's review file holds 3 stars on p000001,
/// whose tile lies far below the view (its badge page is not read, so the tile shows no stars); Ctrl+A, then 0 with the
/// developer switch "direct bulk rating" on: the saved stars are cleared (the group's values come from b's local review
/// data, as the mark itself reads it), never "nothing to change". Real keys through Slint's dispatcher.
///
/// FALSIFIER: `roll_choice.rs`, `group_mark`: decide from `reference_marks` (the display bytes) again (BASE: "No change"
/// and the old rating stays saved).
#[test]
fn an_unread_badge_is_not_a_saved_zero_for_a_group_s_rating() {
    let rig = Rig::over(&["a".to_string(), "b".to_string()], 300, 1280.0, 800.0);
    fs::write(rig.tree.root.join("b").join(crate::support::SELECTION_FILE), r#"{"photos":{"p000001":{"rating":3}}}"#).unwrap();
    let rank = rig.rank_of("b", 1);
    assert_eq!(rig.bits(rank), 0, "b's badges are not read: its tile shows no stars");
    rig.app.set_direct_bulk_rating(true);
    rig.ctrl("a");
    rig.key("0");
    assert_eq!(rig.last_said(), crate::support::bulk_rate_done(1, 0), "one photo had stars: they are cleared");
    rig.save();
    assert!(rig.tree.saved("b").unwrap().photos.get("p000001").is_none_or(|p| p.rating == 0), "and cleared in b's review file");
}

/// R61 A1's measurement (ignored; `--ignored --nocapture`, `R61-MEASURE`; it replaces R57 R5's): the group's values on
/// 45018 chosen photos in 82 folders (the owner's library's shape), in two libraries (every photo rated in its
/// folder's review file, R57's shape; one photo in twenty rated, the likelier one) and from two starts (no badge read;
/// every folder's badges read, handed to the model's `marks`, where a read page's rows end). Rounds: cold (no editing
/// session open), warm, and after a group flag (every badge byte a local edit). A round says the built way's time
/// (`group_values`), the display bytes alone as the floor (BASE before R57: wrong), and how many editing sessions
/// are open after the built way ran.
#[test]
#[ignore]
fn measure_the_group_values_on_45000_chosen_photos_in_82_folders() {
    let shoots: Vec<String> = (0..82).map(|i| format!("event{i:02}")).collect();
    for (library, every) in [("every photo rated", 1usize), ("one photo in twenty rated", 20)] {
        for read_first in [false, true] {
            let rig = Rig::over(&shoots, 549, 1280.0, 800.0);
            let body: String = (0..549).step_by(every).map(|i| format!("\"p{i:06}\":{{\"rating\":1}}")).collect::<Vec<_>>().join(",");
            for s in &shoots {
                fs::write(rig.tree.root.join(s).join(crate::support::SELECTION_FILE), format!("{{\"photos\":{{{body}}}}}")).unwrap();
            }
            if read_first {
                let snapshot = rig.shown();
                let folders: Vec<u32> = snapshot.folders.iter().filter(|(_, n)| n.record.len() > 0).map(|(&ix, _)| ix).collect();
                for &ix in &folders {
                    rig.view.borrow().session.as_ref().unwrap().model.marks(ix, (0..549u32).step_by(every).map(|r| (r, 1)).collect());
                }
                let end = Instant::now() + Duration::from_secs(120);
                while !folders.iter().all(|ix| snapshot.folders[ix].record.marks(0) == 1) {
                    rig.frame();
                    assert!(Instant::now() < end, "the reads never arrived");
                }
            }
            rig.view.borrow_mut().choose_all(&rig.app);
            for round in ["cold", "warm", "after a group flag"] {
                let snapshot = rig.shown();
                let keys = snapshot.chosen_marks(rig.view.borrow().choice().unwrap());
                let t0 = Instant::now();
                let floor: Vec<u8> = keys.photos().map(choice::test_mark).collect();
                let t1 = Instant::now();
                let (_, rated) = choice::group_values(&keys);
                let t2 = Instant::now();
                let open = crate::library_persistence::sessions().unwrap().borrow().open_sessions();
                let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1e3;
                println!("R61-MEASURE {library}, {}: {round}: built way {:.2} ms ({} of {} rated), display bytes {:.2} ms, {open} sessions open after",
                    if read_first { "badges read" } else { "no badge read" }, ms(t1, t2), rated.iter().filter(|&&r| r == 1).count(), rated.len(), ms(t0, t1));
                drop(floor);
                if round == "warm" {
                    let marked = library_marks::apply(&keys, &[crate::library_saving::LibraryMark::Flag(true)]).unwrap();
                    rig.view.borrow_mut().marked(&rig.app, &marked);
                }
            }
        }
    }
}

/// The R61 A1 rows' rig: folder a fills the view (300 photos), folder b lies below it. b's review file holds a flag and
/// 3 stars on p000001; its neighbour p000002 (the same 128-photo badge page) holds nothing. Nothing of b has been read
/// for its badges, so b's tiles show no mark. "Direct bulk rating" is on (the developer switch: a rating applies).
fn a_flagged_and_starred_photo_below_the_view() -> Rig {
    let rig = Rig::over(&["a".to_string(), "b".to_string()], 300, 1280.0, 800.0);
    fs::write(rig.tree.root.join("b").join(crate::support::SELECTION_FILE), r#"{"photos":{"p000001":{"rating":3,"flag":true}}}"#).unwrap();
    rig.frames(3);
    assert_eq!((rig.bits(rig.rank_of("b", 1)), rig.bits(rig.rank_of("b", 2))), (0, 0), "b's badges are not read: its tiles show no mark");
    rig.app.set_direct_bulk_rating(true);
    rig
}

/// R61 A1 (Codex's review 61): A GROUP CLEAR AFTER A GROUP FLAG LEAVES NO STARS SAVED. The review's steps with real keys
/// through Slint's dispatcher and the roll's tick step between them: Ctrl+A, the Flag key (a mixed group: everything
/// is flagged; the photo that was flagged already gets no receipt, its neighbour's receipt makes their shared badge
/// page), then 0: the saved 3 stars are cleared, in the sentence and in b's review file, and the flag stays.
///
/// FALSIFIER: `roll_choice.rs`, `group_values`: take the display byte of a photo whose badge page exists (BASE:
/// "Nothing to clear on these 600 photos", and the 3 stars stay saved).
#[test]
fn a_group_clear_after_a_group_flag_clears_the_saved_stars_the_flag_left_unshown() {
    let rig = a_flagged_and_starred_photo_below_the_view();
    rig.ctrl("a");
    rig.frames(2);
    rig.key("p");
    rig.frames(2);
    assert_eq!(rig.last_said(), crate::support::bulk_done_sentence("Flagged", 599), "a mixed group: the 599 unflagged photos are flagged");
    assert_eq!((rig.bits(rig.rank_of("b", 1)), rig.bits(rig.rank_of("b", 2))), (0, 8),
        "the neighbour's receipt made their badge page; the photo flagged before still shows nothing");
    rig.key("0");
    rig.frames(2);
    assert_eq!(rig.last_said(), crate::support::bulk_rate_done(1, 0), "one photo had stars: they are cleared");
    rig.save();
    let saved = rig.tree.saved("b").unwrap();
    assert_eq!((saved.photos["p000001"].rating, saved.photos["p000001"].flag), (0, true), "cleared in b's review file; its flag stays");
}

/// R61 A1, THE SAME PAGE STATE FOR THE FLAG'S DIRECTION: after the group flag of the row above every chosen photo is
/// flagged (one of them from before, unshown), so the Flag key again unflags all 600, the photo flagged before included.
///
/// FALSIFIER: as the row above (BASE reads the unshown photo as unflagged, takes the group for mixed, flags again and
/// says "No change — 600 photos already flagged").
#[test]
fn a_second_group_flag_unflags_the_photo_whose_saved_flag_is_unshown() {
    let rig = a_flagged_and_starred_photo_below_the_view();
    rig.ctrl("a");
    rig.frames(2);
    rig.key("p");
    rig.frames(2);
    rig.key("p");
    rig.frames(2);
    assert_eq!(rig.last_said(), crate::support::bulk_done_sentence("Unflagged", 600), "all 600 were flagged: the key unflags them");
    rig.save();
    assert!(rig.tree.saved("b").is_none_or(|b| b.photos.values().all(|p| !p.flag)), "no flag is left in b's review file");
}

/// R61 A1, EVERY STATE OF A BADGE: the group's values (`group_values`: the direction, the "nothing to change" answer, the
/// rating question) are the folder's own saved ones whatever its tile shows. The states, each made as the app makes it
/// (real keys on the outlined tile for the edits; a badge read's arrival handed to the model's `marks`, where the rows
/// of a read page end (`Command::ReviewPage`), since this rig has no picture to ask for one):
///
/// | photo | saved | its badge page | its own byte | shown |
/// |---|---|---|---|---|
/// | b p000130 | 2 stars | absent | none | nothing |
/// | b p000001 | flag, 3 stars | made by its neighbour's edit | never written | nothing |
/// | b p000002 | flag (the edit) | made by its own edit | a local edit | the flag |
/// | a p000003 | reject, 1 star | filled by a read | read | reject, 1 star |
/// | a p000004 | 4 stars, saved after the read | filled by a read | never written | nothing |
/// | a p000005 | 5 stars (the edit) | filled | a local edit | 5 stars |
/// | a p000006 | nothing (flagged, then unflagged) | filled | a local edit to nothing | nothing |
/// | c p000000 | unreadable | made by a read | read (a flag) | the flag |
///
/// A folder whose review data cannot be read (c) refuses the mark too: its photos count as they are shown, as before.
/// Then the real 0 key on all of them clears the five that hold stars and says so.
///
/// FALSIFIER: as the rows above (BASE: b p000001 and a p000004 read as unmarked).
#[test]
fn a_group_s_values_are_the_saved_ones_in_every_state_of_a_badge() {
    use crate::{MARK_FLAG, MARK_REJECT};
    let rig = Rig::over(&["a".to_string(), "b".to_string(), "c".to_string()], 140, 1280.0, 800.0);
    let file = |shoot: &str, body: &str| fs::write(rig.tree.root.join(shoot).join(crate::support::SELECTION_FILE), body).unwrap();
    file("a", r#"{"photos":{"p000003":{"rating":1,"reject":true}}}"#);
    file("b", r#"{"photos":{"p000001":{"rating":3,"flag":true},"p000130":{"rating":2}}}"#);
    let folder = |shoot: &str| rig.shown().order.photos[rig.rank_of(shoot, 0)].folder;
    let read = |shoot: &str, values: Vec<(u32, u8)>| {
        let (ix, rank) = (folder(shoot), rig.rank_of(shoot, values[0].0));
        let want = values[0].1;
        rig.view.borrow().session.as_ref().unwrap().model.marks(ix, values);
        let end = Instant::now() + Duration::from_secs(20);
        while rig.bits(rank) != want {
            rig.frame();
            assert!(Instant::now() < end, "the read never arrived");
            std::thread::yield_now();
        }
    };
    // a's and c's badge reads arrive (a tile of theirs came into view); a's file gets one more photo afterwards.
    read("a", vec![(3, 1 | 16)]);
    read("c", vec![(0, 8)]);
    file("a", r#"{"photos":{"p000003":{"rating":1,"reject":true},"p000004":{"rating":4}}}"#);
    file("c", "{");
    // The edits, each a real key on the outlined tile (a tile out of view is first brought into view, P15).
    let press = |shoot: &str, row: u32, key: &str| {
        rig.outline(rig.rank_of(shoot, row));
        rig.key(key);
        rig.frames(2);
    };
    let edit = |shoot: &str, row: u32, key: &str, bits: u8| {
        let rank = rig.rank_of(shoot, row);
        press(shoot, row, key);
        if rig.bits(rank) != bits { press(shoot, row, key); }
        assert_eq!(rig.bits(rank), bits, "{shoot} row {row}: the key {key} marked it");
    };
    edit("a", 5, "5", 5);
    edit("a", 6, "p", 8);
    edit("a", 6, "p", 0);
    edit("b", 2, "p", 8);
    assert!(rig.notices.borrow().is_empty(), "no folder refused so far");
    let shown: Vec<u8> = [("b", 130), ("b", 1), ("a", 4), ("a", 6)].iter().map(|&(s, r)| rig.bits(rig.rank_of(s, r))).collect();
    assert_eq!(shown, [0, 0, 0, 0], "the tiles that show nothing");
    rig.ctrl("a");
    rig.frames(2);
    let snapshot = rig.shown();
    let keys = snapshot.chosen_marks(rig.view.borrow().choice().unwrap());
    let (marks, ratings) = choice::group_values(&keys);
    let at = |shoot: &str, row: u32| {
        let key = PhotoKey { folder: folder(shoot), row };
        let i = keys.keys().iter().position(|k| *k == key).expect("chosen");
        (marks[i], ratings[i])
    };
    assert_eq!(at("b", 130), (0, 2), "an absent page: the saved stars");
    assert_eq!(at("b", 1), (MARK_FLAG, 3), "a page its neighbour's edit made: the saved flag and stars, not a zero");
    assert_eq!(at("b", 2), (MARK_FLAG, 0), "its own edit");
    assert_eq!(at("a", 3), (MARK_REJECT, 1), "a read badge");
    assert_eq!(at("a", 4), (0, 4), "saved after the read: the saved stars");
    assert_eq!(at("a", 5), (0, 5), "its own edit");
    assert_eq!(at("a", 6), (0, 0), "its own edit back to nothing");
    assert_eq!(at("c", 0), (MARK_FLAG, 0), "a folder that refuses: as it is shown");
    assert_eq!(at("c", 1), (0, 0));
    assert_eq!(at("b", 0), (0, 0), "an unmarked photo");
    rig.app.set_direct_bulk_rating(true);
    rig.key("0");
    rig.frames(2);
    assert_eq!(rig.last_said(), crate::support::bulk_rate_done(5, 0), "the five photos that hold stars are cleared");
    assert_eq!(rig.notices.borrow().len(), 1, "c refused, said once (P6)");
    rig.save();
    assert!(rig.tree.saved("b").unwrap().photos.values().all(|p| p.rating == 0), "b's stars are cleared in its review file");
    assert!(rig.tree.saved("a").unwrap().photos.values().all(|p| p.rating == 0), "and a's");
}

/// MONTHS AND YEARS HAVE NO CHOOSING (D4): with Months shown, Ctrl+A, Ctrl+D and the mark keys do nothing and say
/// nothing; the selection made on tiles is kept, and back on tiles it is there.
///
/// FALSIFIERS: `roll_choice.rs`, `Asker::sees`: answer `true` for the roll too (Ctrl+A and Ctrl+D act on Months);
/// `group_target`: drop the `!asker.sees` branch (a mark key marks the chosen photos unseen).
#[test]
fn months_and_years_choose_nothing_and_keep_the_selection() {
    let rig = Rig::new(&["a", "b"], 3);
    rig.click_with(1, true, false);
    rig.click_with(4, true, false);
    let n = rig.said.borrow().len();
    rig.app.invoke_roll_pick_timeline(true);
    rig.app.invoke_roll_pick_level(2);
    let end = Instant::now() + Duration::from_secs(30);
    while !rig.view.borrow().shown_snapshot().is_some_and(|s| s.cards()) {
        rig.frame();
        assert!(Instant::now() < end, "Months never showed");
    }
    rig.ctrl("a");
    rig.ctrl("d");
    rig.key("p");
    assert_eq!(rig.said.borrow().len(), n, "nothing said");
    assert_eq!(rig.view.borrow().choice().unwrap().len(), 2, "kept");
    rig.app.invoke_roll_pick_level(0);
    let end = Instant::now() + Duration::from_secs(30);
    while rig.view.borrow().shown_snapshot().is_some_and(|s| s.cards()) {
        rig.frame();
        assert!(Instant::now() < end, "the tiles never came back");
    }
    assert_eq!(rig.chosen().len(), 2, "back on tiles the two are chosen");
    let s = rig.shown();
    assert!(rig.chosen().iter().all(|&r| rig.bits(r) & 8 == 0), "and were never flagged");
    drop(s);
}

/// R57 R3, THE REAL ESCAPE (Codex's review 57): Escape pressed on the bare Library, through Slint's key dispatcher (the
/// key ladder's Library arm, then `library-escape`, wired as `main.rs` wires it), takes the agreed ladder one press at a
/// time: an open panel closes and nothing else; then a standing rating question is cancelled (its capture gone, so
/// [Yes] can no longer rate) and the selection stays; then the roll's selection ends with the reference's sentence; a
/// mark key after that marks no group.
///
/// FALSIFIER: `ui/main_window.slint`, the Escape arm's Library branch: drop its `root.library-escape()` (the key is
/// consumed there and never reaches Rust: the question stays armed and the selection stays, as at `BASE`).
#[test]
fn a_real_escape_on_the_library_closes_a_panel_then_cancels_the_question_then_ends_the_roll_s_selection() {
    let rig = Rig::new(&["a", "b"], 3);
    let esc: slint::SharedString = slint::platform::Key::Escape.into();
    let picks = [rig.rank_of("a", 0), rig.rank_of("b", 1), rig.rank_of("a", 2), rig.rank_of("b", 2)];
    for &r in &picks { rig.click_with(r, true, false); }
    assert_eq!(rig.chosen().len(), 4);
    rig.app.set_notif_open(true);
    flush();
    rig.key(&esc);
    assert!(!rig.app.get_notif_open(), "the first Escape closed the open panel");
    assert_eq!(rig.chosen().len(), 4, "and did nothing else");
    rig.key("3");
    assert!(rig.app.get_toast_bulk_ask(), "the question stands");
    rig.key(&esc);
    assert!(!rig.app.get_toast_bulk_ask(), "the second Escape cancelled the question");
    assert!(crate::support::take_bulk_ask().is_none(), "its capture is gone: [Yes] can no longer act");
    assert_eq!(rig.chosen().len(), 4, "the selection stays for the next press");
    assert!(picks.iter().all(|&r| rig.bits(r) & 7 == 0), "nothing was rated");
    rig.key(&esc);
    assert!(rig.chosen().is_empty(), "the third Escape ended the roll's selection");
    assert_eq!(rig.last_said(), "Selection cleared (4)");
    rig.key("x");
    assert!(picks.iter().filter(|&&r| rig.bits(r) & 16 != 0).count() <= 1, "X after it rejects no group (the outlined photo at most)");
}

/// Draws while the animation clock moves on (Slint's mock clock, 20 ms a frame) until `done`: the drawing callback
/// alone, so the shown snapshot stays the one the row chose on (a background publication enters only at a tick).
fn fade_until(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, gpu: &Gpu, what: &str, done: impl Fn(&RollView) -> bool) {
    for _ in 0..60 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(20));
        view.borrow_mut().render(app, Some((&gpu.0, &gpu.1, &gpu.2)));
        if done(&view.borrow()) { return; }
    }
    panic!("never: {what}");
}

/// THE BAND IN THE PICTURE (`roll_frames.rs`, the roll's pass): a chosen tile's instance carries `GridThumb`'s rim
/// (`border-select` at `border-select-w`, glow `glow-select`) once its fade ends; hovered, `border-select-hi-w` and
/// `glow-select-hi` at once; the current photo's accent line fades out while the rim shows on it; Ctrl held over an
/// unchosen tile shows the rest rim (the ghost), Shift held shows it on the current tile (the origin preview). The
/// glow lies in the gap beside the tile and never on the neighbour's picture (its pixels are the same as before). The
/// selection never lays the roll out again: the snapshot, its revision and its layout are the same ones.
///
/// FALSIFIERS: `roll_frames.rs`, `look`: drop the hover arm (2 px never shows) or the `ctrl && hot` term of `sel_vis`
/// (no ghost); `roll_picture.rs`, `draw_rims`: drop the `filter(.. sel_vis())` on `current` (the accent line stays);
/// `falcon_gpu::roll::with_glows`: return the instances alone (no glow in the gap); `roll.wgsl`, `fs_halo`: drop the inside-cell discard
/// and draw the halos after the tiles (the neighbour's pixels change).
#[test]
fn a_chosen_tile_draws_the_reference_s_rim_and_its_glow_lies_only_in_the_gaps() {
    use slint::ComponentHandle;
    let Some(gpu) = require_gpu() else { return };
    let app = boot(1280., 800.);
    let tree = Tree::new(vec!["Event".into()], 12, None);
    let (readers, up) = (Readers::new(1), uploader(&gpu.0));
    let view = Rc::new(RefCell::new(view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM)));
    crate::roll_view::wire_hover(&app, &view);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 12, true);
    let first = view.borrow().shown_snapshot().unwrap().order.photos[0];
    view.borrow_mut().session.as_mut().unwrap().current = Current::Photo(first);
    // Settled: a draw with nothing new to draw (the thumbnails have landed, the outline's fade has ended).
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        crate::roll_picture::PICTURE_WORK.with(|n| n.set(0));
        draw(&app, &mut view.borrow_mut(), &gpu);
        if crate::roll_picture::PICTURE_WORK.with(|n| n.get()) == 0 { break; }
        assert!(Instant::now() < end, "the picture never settled");
        std::thread::sleep(Duration::from_millis(5));
    }
    let theme = app.global::<crate::ui::Theme>();
    let (w1, w2) = (theme.get_border_select_w(), theme.get_border_select_hi_w());
    let (g1, g2) = (f32::from(theme.get_glow_select().alpha()) / 255.0, f32::from(theme.get_glow_select_hi().alpha()) / 255.0);
    let snapshot = view.borrow().shown_snapshot().unwrap();
    let inst = |i: usize| view.borrow().picture().unwrap().instances()[i];
    let (c1, c2) = (inst(1).cell, inst(2).cell);
    let tex = || view.borrow().picture().unwrap().target().unwrap().clone();
    // The gap right of tile 1 (its vertical middle), and a point inside tile 2 near its left edge.
    let gap = ((c1[0] + c1[2] + 1.0) as u32, (c1[1] + c1[3] / 2.0) as u32);
    let neighbour = ((c2[0] + 3.0) as u32, (c2[1] + c2[3] / 2.0) as u32);
    let (gap_before, neighbour_before) = (pixel(&gpu, &tex(), gap.0, gap.1), pixel(&gpu, &tex(), neighbour.0, neighbour.1));
    assert_eq!(gap_before[3], 0, "the gap is clear before");
    // Choose tile 1 (Ctrl-click's entry), not hovered: the rim fades in.
    view.borrow_mut().choose_at(&app, &snapshot, 1, true, false);
    let revision = snapshot.revision;
    fade_until(&app, &view, &gpu, "the rim's fade ends", |v| v.picture().unwrap().instances()[1].edge[1] == 1.0);
    assert_eq!(inst(1).edge, [w1, 1.0, g1, 0.0], "rest: border-select-w, presence, glow-select");
    assert_eq!(inst(1).band, crate::roll_picture::frames::Tokens::theme(&app).rim, "border-select");
    assert!(Arc::ptr_eq(&snapshot, &view.borrow().shown_snapshot().unwrap()) && snapshot.revision == revision,
        "choosing made no snapshot: nothing laid out again");
    let g = pixel(&gpu, &tex(), gap.0, gap.1);
    assert!(g[3] > 0 && g[0] == 255 && g[1] == 255 && g[2] == 255, "white glow in the gap: {g:?}");
    assert_eq!(pixel(&gpu, &tex(), neighbour.0, neighbour.1), neighbour_before, "the neighbour's picture untouched");
    // Hovered: the hover escalation at once.
    let pos = view.borrow().pos(&app);
    let cell = snapshot.layout.tile_rect(1).unwrap();
    app.invoke_roll_hover_changed(true, (cell.x + 20.0) as f32, (cell.y - (pos - TOP_PAD) + 20.0) as f32);
    view.borrow_mut().render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
    assert_eq!(inst(1).edge, [w2, 1.0, g2, 0.0], "hovered: border-select-hi-w and glow-select-hi, at once");
    // The ghost: Ctrl held over the unchosen tile 3.
    let cell3 = snapshot.layout.tile_rect(3).unwrap();
    app.invoke_roll_hover_changed(true, (cell3.x + 20.0) as f32, (cell3.y - (pos - TOP_PAD) + 20.0) as f32);
    app.set_ctrl_held(true);
    view.borrow_mut().render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
    assert_eq!(inst(3).edge, [w1, 1.0, g1, 0.0], "Ctrl over an unchosen tile: the rest rim");
    app.set_ctrl_held(false);
    app.invoke_roll_hover_changed(false, 0.0, 0.0);
    fade_until(&app, &view, &gpu, "the ghost fades", |v| v.picture().unwrap().instances()[3].edge[1] == 0.0);
    // The origin preview: Shift held shows the rim on the current tile (tile 0).
    app.set_shift_held(true);
    fade_until(&app, &view, &gpu, "the preview", |v| v.picture().unwrap().instances()[0].edge[1] == 1.0);
    app.set_shift_held(false);
    // The current photo chosen: its accent line yields.
    view.borrow_mut().session.as_mut().unwrap().current = Current::Photo(snapshot.order.photos[1]);
    fade_until(&app, &view, &gpu, "the accent line fades out", |v| v.picture().unwrap().instances()[1].outline_opacity == 0.0);
    assert_eq!(inst(1).edge[1], 1.0, "the rim stays on the current chosen tile");
    library(&app, false);
    view.borrow_mut().frame(&app, None);
}

/// E2, MEASURED (ignored: run by hand with `--ignored --nocapture`): the owner's year folder in numbers, 82 generated
/// folders holding 45018 photos (549 each), every one chosen by Ctrl+A, then one flag on all of them through the same
/// steps `group_mark` takes on the interface thread: the keys of the chosen photos, the group's direction, the
/// manager's apply, the history record, the badges' update (the records' bytes and the picture's instances). Three
/// rounds (flag, unflag, flag), each step's time printed (`B5PICK-MEASURE`).
#[test]
#[ignore]
fn measure_a_mark_on_45000_chosen_photos_in_82_folders() {
    let shoots: Vec<String> = (0..82).map(|i| format!("event{i:02}")).collect();
    let rig = Rig::over(&shoots, 549, 1280.0, 800.0);
    let t = Instant::now();
    rig.view.borrow_mut().choose_all(&rig.app);
    let all = t.elapsed();
    println!("B5PICK-MEASURE ctrl+a: {:.2} ms for {} photos", all.as_secs_f64() * 1e3, rig.view.borrow().choice().unwrap().len());
    for round in 0..3 {
        let snapshot = rig.shown();
        let t0 = Instant::now();
        let keys = snapshot.chosen_marks(rig.view.borrow().choice().unwrap());
        let t1 = Instant::now();
        let marks: Vec<u8> = keys.photos().map(choice::test_mark).collect();
        let idx: Vec<usize> = (0..keys.keys().len()).collect();
        let sets = crate::support::bulk_mark_sets(&idx, &marks, crate::MARK_FLAG);
        let t2 = Instant::now();
        let marked = library_marks::apply(&keys, &[crate::library_saving::LibraryMark::Flag(sets)]).unwrap();
        let t3 = Instant::now();
        library_marks::record(&marked, "Flag", true);
        let t4 = Instant::now();
        rig.view.borrow_mut().marked(&rig.app, &marked);
        let t5 = Instant::now();
        let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1e3;
        println!("B5PICK-MEASURE round {round}: {} changed; keys {:.2} ms, direction {:.2} ms, apply {:.2} ms, record {:.2} ms, badges {:.2} ms, whole {:.2} ms",
            marked.changed.len(), ms(t0, t1), ms(t1, t2), ms(t2, t3), ms(t3, t4), ms(t4, t5), ms(t0, t5));
    }
}

/// PART C, THE REJECTED TILE'S FRAME IN THE PICTURE: a reject arriving on a tile gives its instance `GridThumb`'s soft
/// red frame (`danger-soft` over the reference's ground: `Theme.block` with legacy blur, `Theme.tile-side` with the new
/// glass; `border-identity-w`; no glow) once the fade ends; on the current photo the accent line wins and no red band is
/// drawn; on a chosen rejected tile the rim wins.
///
/// FALSIFIERS: `roll_frames.rs`, `look`: drop the reject arm (no band) or its `!f.current` term (red under the accent
/// line); `Tokens::theme`: `reject` as the bare `danger-soft` (not over the ground: the colour differs).
#[test]
fn a_rejected_tile_draws_the_reference_s_soft_red_frame_where_the_grid_does() {
    use slint::ComponentHandle;
    let Some(gpu) = require_gpu() else { return };
    let app = boot(1280., 800.);
    app.set_glass_on(false);
    let tree = Tree::new(vec!["Event".into()], 12, None);
    let (readers, up) = (Readers::new(1), uploader(&gpu.0));
    let view = Rc::new(RefCell::new(view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM)));
    crate::roll_view::wire_hover(&app, &view);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 12, true);
    let snapshot = view.borrow().shown_snapshot().unwrap();
    view.borrow_mut().session.as_mut().unwrap().current = Current::Photo(snapshot.order.photos[0]);
    draw(&app, &mut view.borrow_mut(), &gpu);
    let inst = |i: usize| view.borrow().picture().unwrap().instances()[i];
    let theme = app.global::<crate::ui::Theme>();
    let identity_w = theme.get_border_identity_w();
    let expected = |ground: slint::Color| {
        let (c, g) = (theme.get_danger_soft(), ground);
        let a = f32::from(c.alpha()) / 255.0;
        let mix = |x: u8, y: u8| (f32::from(x) * a + f32::from(y) * (1.0 - a)) / 255.0;
        [mix(c.red(), g.red()), mix(c.green(), g.green()), mix(c.blue(), g.blue()), 1.0]
    };
    // Tiles 0 (current), 1 and 2 rejected; tile 2 chosen as well.
    for rank in [0usize, 1, 2] {
        let key = snapshot.order.photos[rank];
        view.borrow().session.as_ref().unwrap().model.marks(key.folder, vec![(key.row, 16)]);
    }
    view.borrow_mut().choose_at(&app, &snapshot, 2, true, false);
    fade_until(&app, &view, &gpu, "the red frame's fade ends", |v| v.picture().unwrap().instances()[1].edge[1] == 1.0
        && v.picture().unwrap().instances()[1].marks == 16);
    let band = inst(1).band;
    let want = expected(theme.get_block());
    assert!(band.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-4), "danger-soft over Theme.block: {band:?} {want:?}");
    assert_eq!(inst(1).edge, [identity_w, 1.0, 0.0, 0.0], "border-identity-w, no glow");
    assert_eq!(inst(0).edge[1], 0.0, "the current photo: the accent line wins, no red band");
    assert_eq!(inst(0).outline_opacity, 1.0);
    assert_eq!(inst(2).band, crate::roll_picture::frames::Tokens::theme(&app).rim, "chosen and rejected: the rim wins");
    // The new glass: the ground is the slot's tile-side fill (see-through).
    app.set_glass_on(true);
    let tokens = crate::roll_picture::frames::Tokens::theme(&app);
    let side = theme.get_tile_side();
    assert!((tokens.reject[3] - (f32::from(theme.get_danger_soft().alpha()) / 255.0 + f32::from(side.alpha()) / 255.0 * (1.0 - f32::from(theme.get_danger_soft().alpha()) / 255.0))).abs() < 1e-4,
        "over tile-side: its alpha composes");
    library(&app, false);
    view.borrow_mut().frame(&app, None);
}

/// A REJECTED TILE AT REST KEEPS ITS BADGE (the main session's check on the pictures, 22 November 2026): through the
/// real pass and the app's own badge page (`roll_badges::make`), a rejected tile at rest shows the reject badge's red
/// (`Theme.danger`) in its corner AND the soft red frame at its edge; a chosen rejected tile shows the badge and the rim,
/// with its glow's halo drawn in the same frame.
///
/// FALSIFIER: `roll_picture.rs`, the full build: clear `marks` on a tile that carries a band (the badge goes).
#[test]
fn a_rejected_tile_at_rest_keeps_its_reject_badge_inside_the_frame() {
    use slint::ComponentHandle;
    let Some(gpu) = require_gpu() else { return };
    let app = boot(1280., 800.);
    app.set_glass_on(false);
    let tree = Tree::new(vec!["Event".into()], 12, None);
    let (readers, up) = (Readers::new(1), uploader(&gpu.0));
    let view = Rc::new(RefCell::new(view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM)));
    crate::roll_view::wire_hover(&app, &view);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 12, true);
    let snapshot = view.borrow().shown_snapshot().unwrap();
    view.borrow_mut().session.as_mut().unwrap().current = Current::Photo(snapshot.order.photos[0]);
    draw(&app, &mut view.borrow_mut(), &gpu);
    for rank in [1usize, 2] {
        let key = snapshot.order.photos[rank];
        view.borrow().session.as_ref().unwrap().model.marks(key.folder, vec![(key.row, 16)]);
    }
    view.borrow_mut().choose_at(&app, &snapshot, 2, true, false);
    fade_until(&app, &view, &gpu, "both bands at rest", |v| {
        let i = v.picture().unwrap().instances();
        i[1].edge[1] == 1.0 && i[2].edge[1] == 1.0
    });
    // The marks arrive through the model at a tick: draw (tick and frame) until the records hold them, then twice more.
    let record = |rank: usize| {
        let s = view.borrow().shown_snapshot().unwrap();
        let key = s.order.photos[rank];
        s.folders[&key.folder].record.marks(key.row as usize)
    };
    let end = Instant::now() + Duration::from_secs(10);
    while record(1) != 16 || record(2) != 16 {
        draw(&app, &mut view.borrow_mut(), &gpu);
        assert!(Instant::now() < end, "the marks never reached the records");
    }
    for _ in 0..2 { draw(&app, &mut view.borrow_mut(), &gpu); }
    let theme = app.global::<crate::ui::Theme>();
    let danger = theme.get_danger();
    let tokens = crate::roll_picture::frames::Tokens::theme(&app);
    let v = view.borrow();
    let picture = v.picture().unwrap();
    let tex = picture.target().unwrap();
    for (rank, band) in [(1usize, tokens.reject), (2, tokens.rim)] {
        let cell = picture.instances()[rank].cell;
        // The reject badge's square (18 px, 4 px in from the top right): its face is `Theme.danger` round the glyph.
        let square = pixels(&gpu, tex, (cell[0] + cell[2] - 22.) as u32, (cell[1] + 4.) as u32, 18, 18);
        let red = square.iter().filter(|p| **p == [danger.red(), danger.green(), danger.blue(), 255]).count();
        assert!(red >= 100, "tile {rank}: the reject badge's red in its corner ({red} of 324 pixels)");
        let edge = pixel(&gpu, tex, cell[0] as u32, (cell[1] + cell[3] / 2.) as u32);
        let want = band.map(|c| (c * 255.).round() as u8);
        assert!(edge.iter().take(3).zip(want).all(|(a, b)| a.abs_diff(b) <= 1), "tile {rank}: its band at the edge: {edge:?} {want:?}");
    }
    drop(v);
    library(&app, false);
    view.borrow_mut().frame(&app, None);
}

// Stage 5, part 1c: the photo menu on a roll tile, on this rig.
#[path = "roll_menu_tests.rs"]
mod menu_rows;
// The Mac's menu bar, a trackpad pinch and a photo opened from Finder while the Library is shown, on this rig.
#[path = "roll_menubar_tests.rs"]
mod menubar_rows;
// The rows of the view of one photo pressed while the Library is shown (the owner, 7 December 2026: they open the
// photo in the photo view and are done there), on this rig.
#[path = "roll_view_rows_tests.rs"]
mod view_rows_rows;
